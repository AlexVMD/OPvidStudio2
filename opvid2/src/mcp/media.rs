//! Media tools use one idle queue and the same engine as the desktop. A tool
//! response contains safe metadata or artifact basenames, never media contents.
mod remote;
mod run;
mod specs;
use crate::mcp::jobs::Tracker;
mod youtube;
use super::{Grants, Spec, Workspace, schema};
use crate::{
    CODES, LANGUAGES, convert,
    document::{Document, Format, translation::Plan},
    engine::{FileJob, LocalInput, Queue, Ticket},
    export::Control,
    flow::Recipe,
    local::Local,
    profile::Preferences,
    provider::{Config, Provider, STYLES},
    source::{self, Kind},
    speech,
};
use serde_json::{Value, json};
use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
};

type Result<T> = std::result::Result<T, &'static str>;
const INVALID: &str = "Проверьте источник, параметры и расширение результата.";
const DENIED: &str = "Для этой операции нет разрешения.";
const FAILED: &str = "Не удалось выполнить этап. Проверьте файл и установленные компоненты OPvid.";
const DOCUMENT: &str = "Не удалось прочитать документ. Проверьте формат и кодировку.";

pub(super) fn canonical_url(url: &str) -> Result<String> {
    remote::canonical(url)
}

pub(super) fn specs(g: &Grants) -> Vec<Spec> {
    specs::list(g)
}

fn text<'a>(args: &'a Value, key: &str) -> Result<&'a str> {
    args[key].as_str().filter(|s| !s.is_empty()).ok_or(INVALID)
}
fn extension(path: &Path) -> Result<String> {
    path.extension()
        .and_then(|v| v.to_str())
        .map(str::to_ascii_lowercase)
        .ok_or(INVALID)
}
fn language(key: &str) -> Result<&'static str> {
    CODES
        .iter()
        .position(|v| *v == key)
        .map(|i| LANGUAGES[i])
        .ok_or(INVALID)
}
fn code(raw: &str) -> &'static str {
    speech::spoken_language(raw.split('-').next().unwrap_or_default())
        .and_then(|name| LANGUAGES.iter().position(|v| *v == name))
        .map_or("und", |i| CODES[i])
}
fn charset(args: &Value) -> Result<&'static str> {
    let value = args["charset"].as_str().unwrap_or("Авто");
    source::CHARSETS
        .into_iter()
        .find(|v| *v == value)
        .ok_or(INVALID)
}
fn format(args: &Value, output: Option<&Path>) -> Result<Format> {
    let ext = output.map(extension).transpose()?;
    let f = match args["format"].as_str().or(ext.as_deref()).unwrap_or("srt") {
        "txt" => Format::Text,
        "timed" => Format::TimedText,
        "srt" => Format::Srt,
        "vtt" => Format::Vtt,
        _ => return Err(INVALID),
    };
    if ext.as_deref().is_some_and(|v| v != f.extension()) {
        return Err(INVALID);
    }
    Ok(f)
}

// Reject renamed text playlists before invoking ffprobe. Workspace pins the
// input while the queue runs. The conversion and speech engines verify it again.
fn media_guard(path: &Path) -> Result<std::fs::File> {
    let src = source::open(path.to_owned())?;
    if src.kind.is_document() {
        return Err(INVALID);
    }
    let mut guard = speech::open_locked(&src)?;
    let mut b = [0; 12];
    guard.read_exact(&mut b).map_err(|_| INVALID)?;
    let recognized = match extension(path)?.as_str() {
        "mp4" | "mov" | "m4a" | "m4v" => {
            matches!(&b[4..8], b"ftyp" | b"moov" | b"mdat" | b"wide" | b"free")
        }
        "mkv" | "webm" => b.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]),
        "wav" => matches!(&b[..4], b"RIFF" | b"RF64") && &b[8..] == b"WAVE",
        "avi" => b.starts_with(b"RIFF") && &b[8..] == b"AVI ",
        "ogg" | "opus" => b.starts_with(b"OggS"),
        "flac" => b.starts_with(b"fLaC"),
        "mp3" | "aac" => b.starts_with(b"ID3") || (b[0] == 255 && b[1] & 0xe0 == 0xe0),
        "mpg" | "mpeg" => b.starts_with(&[0, 0, 1]),
        _ => false,
    };
    recognized
        .then_some(guard)
        .ok_or("Нужен обычный локальный аудио- или видеофайл.")
}

fn inspect(
    args: &Value,
    g: &Grants,
    ws: &Workspace,
    prefs: &Preferences,
    token: &Control,
) -> Result<Value> {
    if args.get("url").is_some() {
        return remote::inspect(args, g, prefs, token);
    }
    let src = source::open(ws.input(text(args, "input")?)?)?;
    if src.kind.is_document() {
        let doc = Document::read(&src, charset(args)?).map_err(|_| DOCUMENT)?;
        return Ok(
            json!({"kind":if src.kind==Kind::Text {"text"}else{"subtitles"},
            "bytes":src.bytes,"cues":doc.count(),"duration_ms":doc.duration_ms()}),
        );
    }
    if args.get("charset").is_some() {
        return Err(INVALID);
    }
    let _guard = media_guard(&src.path)?;
    let media = speech::inspect(&src, token).map_err(|_| FAILED)?;
    let tracks = media
        .tracks
        .iter()
        .take(128)
        .map(|t| json!({"index":t.index,"channels":t.channels,"language":code(&t.language)}))
        .collect::<Vec<_>>();
    let mut result = json!({"kind":if media.kind==Kind::Video{"video"}else{"audio"},"bytes":src.bytes,"tracks":tracks});
    if let Some(ms) = media.duration {
        result["duration_ms"] = json!(ms);
    }
    Ok(result)
}

fn cloud_allowed(g: &Grants) -> bool {
    g.translate && g.cloud && g.network && (1..=50000).contains(&g.max_chars)
}

fn local_translator(args: &Value, from: &str, to: &str) -> Result<Config> {
    let engine = match args["translator"].as_str().unwrap_or("argos") {
        "argos" => Local::Argos,
        "gemma-e4b" => Local::GemmaE4b,
        "gemma-26b" => Local::Gemma26b,
        _ => return Err(DENIED),
    };
    if from == "Авто" {
        if !LANGUAGES
            .iter()
            .any(|language| engine.supports(language, to))
        {
            return Err(engine.direction());
        }
    } else if !engine.supports(from, to) {
        return Err(engine.direction());
    }
    if !engine.installed() {
        return Err("Выбранный локальный переводчик не установлен.");
    }
    Ok(engine.config().clone())
}

// Count the complete decoded snapshot used by the worker, including markup,
// instead of a preview, a file size, or a second read of a mutable pathname.
fn cloud_budget(doc: &Document, limit: u32, config: &Config) -> Result<()> {
    const OVER: &str = "Превышен лимит символов или запросов облачного перевода.";
    if !(1..=50000).contains(&limit) {
        return Err(DENIED);
    }
    let mut original = Vec::new();
    doc.write(doc.format(), &mut original)
        .map_err(|_| DOCUMENT)?;
    if std::str::from_utf8(&original)
        .map_err(|_| DOCUMENT)?
        .chars()
        .count()
        > limit as usize
    {
        return Err(OVER);
    }
    if Plan::with_limits(doc, crate::translate::limits(config))
        .map_err(|_| DOCUMENT)?
        .blocks
        .len()
        > 64
    {
        return Err(OVER);
    }
    Ok(())
}

fn cloud_profile(g: &Grants, prefs: &Preferences) -> Result<Config> {
    if !cloud_allowed(g) {
        return Err(DENIED);
    }
    let cfg = prefs.translator();
    let ready = match &cfg.provider {
        Provider::Codex => crate::codex::valid_model(&cfg.model),
        Provider::Api(service, revision) => {
            !cfg.shared
                && revision.len() == 64
                && revision.bytes().all(|v| v.is_ascii_hexdigit())
                && crate::openai::supported(*service, &cfg.model)
        }
        Provider::Local(_) => false,
    };
    if !ready
        || !(STYLES[..3].contains(&cfg.style)
            || g.instruction && g.studio.is_some() && cfg.style == STYLES[3])
    {
        return Err("Выберите в OPvid облачного переводчика, модель и стандартный стиль.");
    }
    Ok(cfg.clone())
}

#[derive(Default)]
struct Authorization {
    install_speech: bool,
    profile: Option<Config>,
    custom: Option<(crate::vault::Secret, [u8; 32])>,
    limit: u32,
}
impl Authorization {
    fn resolve(q: &Queue, args: &Value, g: &Grants, p: &Preferences) -> Result<Self> {
        let install_speech = g.transcribe && g.network && g.models && g.install;
        if args["translator"] != "profile" {
            return if args["cloud"] == true {
                Err(DENIED)
            } else {
                Ok(Self {
                    install_speech,
                    ..Self::default()
                })
            };
        }
        if !g.translate || args.get("target").is_none() {
            return Err(DENIED);
        }
        let cfg = p.translator();
        if args["cloud"] == true {
            cloud_profile(g, p)?;
        } else if g.studio.is_none()
            || !cfg.valid_local()
            || !cfg
                .engine()
                .is_some_and(|e| e != Local::Nllb && e.installed())
        {
            return Err(
                "Для облака укажите cloud=true и разрешите облачный перевод. Для локальной модели проверьте установку.",
            );
        }
        let custom = if cfg.style == STYLES[3] {
            if !(g.instruction && g.studio.is_some()) {
                return Err(DENIED);
            }
            Some(
                crate::vault::instruction::load(&q.profile.as_ref().ok_or(DENIED)?.root)?
                    .ok_or("Сохраните свою инструкцию в OPvid.")?,
            )
        } else {
            None
        };
        Ok(Self {
            install_speech,
            profile: Some(cfg.clone()),
            custom,
            limit: g.max_chars,
        })
    }
    fn allows(&self, c: &Config) -> bool {
        match &self.profile {
            Some(profile) => profile == c,
            None => c.valid_local() && c.engine() != Some(Local::Nllb) && c.style != STYLES[3],
        }
    }
    fn revision(&self) -> Option<[u8; 32]> {
        self.custom.as_ref().map(|(_, r)| *r)
    }
    fn translator(&self, args: &Value, from: &str, to: &str) -> Result<Config> {
        match &self.profile {
            Some(c) if from == "Авто" || c.supports(from, to) => Ok(c.clone()),
            Some(_) => Err("Переводчик не поддерживает эту языковую пару."),
            None => local_translator(args, from, to),
        }
    }
}

fn document(
    args: &Value,
    input: PathBuf,
    output: PathBuf,
    auth: &Authorization,
    g: &Grants,
    translate: bool,
) -> Result<FileJob> {
    let fmt = format(args, Some(&output))?;
    let cloud = args["cloud"] == true;
    if cloud && (!translate || !cloud_allowed(g) || args["translator"] != "profile") {
        return Err(DENIED);
    }
    // UTF-8 and UTF-16 need at most four bytes per scalar plus the BOM.
    // Avoid decoding an oversized file before the exact check on the snapshot.
    if cloud && input.metadata().map_err(|_| DOCUMENT)?.len() > 4 * u64::from(g.max_chars) + 3 {
        return Err("Превышен лимит символов облачного перевода.");
    }
    let mut job = FileJob::document(input, output, fmt, charset(args)?).map_err(|_| DOCUMENT)?;
    let LocalInput::Document(doc) = &job.input else {
        return Err(DOCUMENT);
    };
    if doc.format() == Format::Text && fmt != Format::Text {
        return Err("В исходном тексте нет таймкодов. Выберите TXT.");
    }
    if translate {
        job.language = language(text(args, "language")?)?;
        job.target = language(text(args, "target")?)?;
        if job.language == job.target {
            return Err("Выберите разные языки.");
        }
        let translator = auth.translator(args, job.language, job.target)?;
        if cloud {
            cloud_budget(doc, g.max_chars, &translator)?;
        }
        job.translation = Some(translator);
    }
    Ok(job)
}

fn conversion(args: &Value, output: Option<&Path>) -> Result<convert::Settings> {
    let ext = output.map(extension).transpose()?;
    let container = args["container"]
        .as_str()
        .or(ext.as_deref())
        .ok_or(INVALID)?;
    if ext.as_deref().is_some_and(|v| v != container) {
        return Err(INVALID);
    }
    let container = match container {
        "mp4" => "MP4",
        "mkv" => "MKV",
        _ => return Err(INVALID),
    };
    let mode = match args["mode"].as_str().unwrap_or("auto") {
        "copy" => 0,
        "auto" => 1,
        "always" => 2,
        _ => return Err(INVALID),
    };
    let settings = convert::Settings {
        container,
        mode: convert::MODES[mode],
        fallback: convert::FALLBACKS[if mode == 0 { 2 } else { 1 }],
        ..Default::default()
    };
    settings.validate()?;
    Ok(settings)
}

fn speech_settings(args: &Value, prefs: &Preferences, fmt: Format) -> Result<speech::Settings> {
    let mut s = prefs.speech;
    if let Some(model) = args["model"].as_str() {
        s.model = speech::MODELS
            .into_iter()
            .find(|m| *m == model)
            .ok_or(INVALID)?;
    }
    if let Some(engine) = args["engine"].as_str() {
        s.engine = match engine {
            "cpu" => "CPU",
            "cuda" => "CUDA",
            _ => return Err(INVALID),
        };
    }
    if let Some(unit) = args["unit"].as_str() {
        s.unit = match unit {
            "phrases" => "Фразы",
            "words" => "Слова",
            _ => return Err(INVALID),
        };
    }
    if fmt == Format::Text {
        s.unit = "Фразы";
    }
    if let Some(n) = args["threads"].as_u64() {
        s.threads = speech::THREADS
            .into_iter()
            .find(|t| u64::from(*t) == n)
            .ok_or(INVALID)?;
    }
    s.validate_engine(args.get("engine").is_some())?;
    Ok(s)
}

fn recognition(
    args: &Value,
    g: &Grants,
    prefs: &Preferences,
    output: &Path,
    remote: bool,
    pipeline: bool,
    auth: &Authorization,
) -> Result<Recipe> {
    if !g.transcribe || (args.get("cloud").is_some() && !pipeline) {
        return Err(DENIED);
    }
    let from = match args["language"].as_str().unwrap_or("auto") {
        "auto" => "Авто",
        v => language(v)?,
    };
    let format = format(args, (!remote).then_some(output))?;
    let speech = speech_settings(args, prefs, format)?;
    let mut target = crate::engine::target_language(from, prefs.target);
    let mut translation = None;
    if args.get("target").is_some() {
        if !pipeline || !g.translate {
            return Err(DENIED);
        }
        target = language(text(args, "target")?)?;
        translation = Some(auth.translator(args, from, target)?);
    } else if (pipeline && !remote) || args.get("translator").is_some() {
        return Err("Для перевода расшифровки укажите target.");
    }
    let mut convert = None;
    if args.get("container").is_some() || args.get("mode").is_some() {
        if !remote || !g.convert || args["kind"] == "audio" {
            return Err(DENIED);
        }
        convert = Some(conversion(args, None)?);
    }
    if remote && args.get("stream").is_some() {
        return Err(INVALID);
    }
    if !remote
        && ["video_id", "audio_id", "kind"]
            .iter()
            .any(|k| args.get(*k).is_some())
    {
        return Err(INVALID);
    }
    let installed = speech::Installed::scan();
    let error = if auth.install_speech {
        installed.blocking_problem(speech)
    } else {
        installed.problem(speech)
    };
    if let Some(error) = error {
        return Err(error);
    }
    if !auth.install_speech && speech::missing_language_pack(speech, from).is_some() {
        return Err(speech::PACK_ERROR);
    }
    // Only the folders explicitly approved in the saved policy.
    Ok(Recipe {
        language: from,
        target,
        format,
        speech: Some(speech),
        conversion: convert,
        translation,
        instruction_revision: auth.revision(),
        track: None,
        transcript: g.studio.as_ref().map(|d| d[2].clone()),
        translated: g.studio.as_ref().map(|d| d[3].clone()),
    })
}

fn basename(path: &Path) -> Result<&str> {
    path.file_name()
        .and_then(|name| name.to_str())
        .ok_or(INVALID)
}

pub(super) fn call(
    name: &str,
    args: &Value,
    g: &Grants,
    ws: &Workspace,
    q: &mut Queue,
    prefs: &Preferences,
    track: Option<&Tracker>,
) -> Result<Value> {
    if q.pending() != 0 {
        return Err("Очередь занята.");
    }
    let token = track.map(Tracker::token).unwrap_or_default();
    if token.cancelled() || track.is_some_and(Tracker::cancelled) {
        return Err(run::CANCEL);
    }
    if name == "inspect_source" && g.inspect {
        return inspect(args, g, ws, prefs, &token);
    }
    // A resumed pipeline can reach an existing child before building any new
    // FileJob. Check every requested operation before that shortcut as well.
    let allowed = match name {
        "transcribe" | "run_pipeline" => g.transcribe,
        "translate" => g.translate,
        "export" => g.export,
        "download" => g.network && g.download,
        "convert" => g.convert,
        _ => false,
    };
    if !allowed
        || args.get("url").is_some() && !(g.network && g.download)
        || args.get("container").is_some() && !g.convert
        || args.get("target").is_some() && !g.translate
        || args["cloud"] == true
            && !((name == "translate" || name == "run_pipeline" && g.studio.is_some())
                && cloud_allowed(g))
    {
        return Err(DENIED);
    }
    Workspace::validate_name(text(args, "output")?)?;
    let input_path = args
        .get("input")
        .map(|_| ws.input(text(args, "input")?))
        .transpose()?;
    let auth = Authorization::resolve(q, args, g, prefs)?;
    let checkpoint = track.and_then(Tracker::checkpoint);
    if let Some(t) = track {
        t.bind(&run::signature(
            name,
            args,
            input_path.as_deref(),
            prefs,
            &token,
            auth.revision(),
        )?)?;
        if let Some(id) = checkpoint
            && let Some(result) = run::recover(q, ws, t, id, args, &token, &auth)?
        {
            return Ok(result);
        }
        if t.cancelled() {
            return Err(run::CANCEL);
        }
    }
    let output = ws.output(text(args, "output")?)?;
    let input = || input_path.ok_or(INVALID);
    let ticket = match name {
        "translate" if g.translate => {
            let job = document(args, input()?, output, &auth, g, true)?;
            q.enqueue_file(
                job,
                None,
                auth.custom.as_ref().map_or("", |(s, _)| s.expose()),
                checkpoint.is_some(),
            )
            .map_err(|_| DOCUMENT)?
        }
        "export" if g.export => {
            let job = document(args, input()?, output, &auth, g, false)?;
            q.enqueue_file(job, None, "", false).map_err(|_| DOCUMENT)?
        }
        "download" if g.network && g.download => {
            let req = remote::request(args, g, &output, false, prefs, &token)?;
            q.enqueue_download(req, output, None).map_err(|_| FAILED)?
        }
        "convert" if g.convert => {
            let settings = conversion(args, Some(&output))?;
            let src = input()?;
            let _guard = media_guard(&src)?;
            q.enqueue_conversion(src, output, settings, &token)
                .map_err(|_| "Не удалось подготовить конвертацию. Проверьте контейнер и кодеки.")?
                .ok_or("Файл уже соответствует настройкам. Новый файл не создан.")?
        }
        "transcribe" | "run_pipeline" if g.transcribe => {
            let pipeline = name == "run_pipeline";
            let remote = args.get("url").is_some();
            if remote && (!pipeline || !g.network || !g.download || args.get("input").is_some()) {
                return Err(DENIED);
            }
            let mut recipe = recognition(args, g, prefs, &output, remote, pipeline, &auth)?;
            if remote {
                let req = remote::request(args, g, &output, true, prefs, &token)?;
                q.enqueue_download(req, output, recipe.remaining())
                    .map_err(|_| FAILED)?
            } else {
                let src = input()?;
                let _guard = media_guard(&src)?;
                let stream = args
                    .get("stream")
                    .map(|v| v.as_u64().and_then(|n| n.try_into().ok()).ok_or(INVALID))
                    .transpose()?;
                let settings = Preferences {
                    audio: recipe.language,
                    video: recipe.language,
                    format: recipe.format,
                    speech: recipe.speech.take().ok_or(INVALID)?,
                    target: recipe.target,
                    ..Default::default()
                };
                let job = FileJob::transcription(src, output, &settings, stream, &token)
                    .map_err(|_| "Не удалось открыть аудиодорожку.")?;
                q.enqueue_file(job, recipe.remaining(), "", false)
                    .map_err(|_| FAILED)?
            }
        }
        _ => return Err(DENIED),
    };
    run::execute(q, ws, track, ticket, &auth)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tinyasr_overrides_only_implicit_cuda() {
        let mut prefs = Preferences::default();
        prefs.speech.engine = "CUDA";
        for model in ["tinyasr", "tinyasr-fast"] {
            let args = serde_json::json!({"model":model});
            let cfg = speech_settings(&args, &prefs, Format::Srt).unwrap();
            assert_eq!(cfg.engine, "CPU");
            let args = serde_json::json!({"model":model,"engine":"cuda"});
            assert!(speech_settings(&args, &prefs, Format::Srt).is_err());
        }
        assert_eq!(prefs.speech.engine, "CUDA");
    }

    #[test]
    fn speech_install_requires_all_four_grants() {
        let root = tempfile::tempdir().unwrap();
        let (q, prefs) = Queue::open(root.path()).unwrap();
        for mask in 0..16 {
            let g = Grants {
                transcribe: mask & 1 != 0,
                network: mask & 2 != 0,
                models: mask & 4 != 0,
                install: mask & 8 != 0,
                ..Default::default()
            };
            let auth = Authorization::resolve(&q, &json!({}), &g, &prefs).unwrap();
            assert_eq!(auth.install_speech, mask == 15);
        }
    }
    #[test]
    #[cfg(windows)]
    fn studio_profile_needs_explicit_cloud_and_instruction_consent() {
        let root = tempfile::tempdir().unwrap();
        let (q, mut prefs) = Queue::open(root.path()).unwrap();
        prefs.codex.model = "gpt-5".into();
        prefs.codex.effort = crate::codex::Effort::High;
        prefs.codex.style = STYLES[3];
        let mut g = Grants {
            studio: Some(std::array::from_fn(|_| root.path().to_owned())),
            translate: true,
            network: true,
            cloud: true,
            max_chars: 3000,
            ..Default::default()
        };
        let args = json!({"translator":"profile","target":"ru","cloud":true});
        let text = "Я".repeat(2658);
        let revision = crate::vault::instruction::save(root.path(), &text).unwrap();
        assert!(Authorization::resolve(&q, &args, &g, &prefs).is_err());
        g.instruction = true;
        let auth = Authorization::resolve(&q, &args, &g, &prefs).unwrap();
        assert_eq!(auth.revision(), revision);
        assert_eq!(auth.custom.as_ref().unwrap().0.expose(), text);
        assert!(auth.allows(&prefs.codex));
        let mut other = prefs.codex.clone();
        other.effort = crate::codex::Effort::Low;
        assert!(!auth.allows(&other));
        let local = json!({"translator":"profile","target":"ru"});
        assert!(Authorization::resolve(&q, &local, &g, &prefs).is_err());
        g.cloud = false;
        assert!(Authorization::resolve(&q, &args, &g, &prefs).is_err());
        g.cloud = true;
        g.studio = None;
        assert!(Authorization::resolve(&q, &args, &g, &prefs).is_err());
    }

    #[test]
    fn cloud_limits_apply_to_full_unicode_source_including_metadata() {
        let doc = Document::parse("Я🌍".into(), Format::Text).unwrap();
        assert!(cloud_budget(&doc, 2, &Config::default()).is_ok());
        assert!(cloud_budget(&doc, 1, &Config::default()).is_err());
        assert!(cloud_budget(&doc, 50001, &Config::default()).is_err());
        let srt = Document::parse(
            "1\n00:00:00,000 --> 00:00:01,000\nHello\n".into(),
            Format::Srt,
        )
        .unwrap();
        assert!(cloud_budget(&srt, 5, &Config::default()).is_err());
        let fragmented = Document::parse("a\n".repeat(2561), Format::Text).unwrap();
        assert!(cloud_budget(&fragmented, 50000, &Config::default()).is_err());
        let large = Config {
            model: "gpt-6.2-sol".into(),
            ..Config::default()
        };
        assert!(cloud_budget(&fragmented, 50000, &large).is_ok());
        let excessive = Document::parse("a\n".repeat(64 * 150 + 1), Format::Text).unwrap();
        assert!(cloud_budget(&excessive, 50000, &large).is_err());
    }

    #[test]
    fn cloud_requires_explicit_permission_and_a_saved_translator() {
        use crate::provider::Service;
        let mut g = Grants {
            network: true,
            translate: true,
            cloud: true,
            max_chars: 100,
            ..Default::default()
        };

        let mut prefs = Preferences::default();
        assert!(cloud_profile(&g, &prefs).is_err());
        prefs.codex.model = "gpt-5".into();
        assert!(cloud_profile(&g, &prefs).is_ok());
        prefs.codex.model = "--help".into();
        assert!(cloud_profile(&g, &prefs).is_err());
        // Only test the policy, without touching a real vault or network.
        for service in [Service::Qwen, Service::OpenAi] {
            prefs.selected = crate::profile::Choice::Api(service);
            prefs.apis[service as usize].provider = Provider::Api(service, "a".repeat(64));
            assert!(cloud_profile(&g, &prefs).is_ok());
        }
        prefs.apis[Service::OpenAi as usize].style = STYLES[3];
        assert!(cloud_profile(&g, &prefs).is_err());
        assert!(cloud_allowed(&g));
        g.network = false;
        assert!(!cloud_allowed(&g));
        g.network = true;
        g.cloud = false;
        assert!(!cloud_allowed(&g));
        assert!(
            local_translator(&json!({"translator":"profile"}), "Русский", "Английский").is_err()
        );
    }

    #[test]
    fn inspect_hides_contents_and_rejects_renamed_playlists() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        std::fs::write(root.join("private.txt"), "Secret").unwrap();
        std::fs::write(root.join("renamed.mp4"), "#EXTM3U\n#EXT-X-VERSION:3\n").unwrap();
        let ws = Workspace::open(root).unwrap();
        let g = Grants {
            inspect: true,
            ..Default::default()
        };
        let result = inspect(
            &json!({"input":"private.txt"}),
            &g,
            &ws,
            &Preferences::default(),
            &Control::default(),
        )
        .unwrap();
        assert_eq!(
            result,
            json!({"kind":"text","bytes":6,"cues":0,"duration_ms":0})
        );
        assert!(media_guard(&root.join("renamed.mp4")).is_err());
        assert!(
            inspect(
                &json!({"url":"https://youtu.be/Abcd_1234-x"}),
                &g,
                &ws,
                &Preferences::default(),
                &Control::default()
            )
            .is_err()
        );
    }

    #[test]
    fn export_produces_only_a_basename_and_does_not_disclose_text() {
        let profile = tempfile::tempdir().unwrap();
        let folder = tempfile::tempdir().unwrap();
        let (mut q, prefs) = Queue::open(profile.path()).unwrap();
        let g = Grants {
            export: true,
            ..Default::default()
        };
        let ws = Workspace::open(folder.path()).unwrap();
        let raw = "1\n00:00:00,000 --> 00:00:01,000\nSecret\n";
        std::fs::write(folder.path().join("input.srt"), raw).unwrap();
        let args = json!({"input":"input.srt","output":"final.vtt"});
        let result = call("export", &args, &g, &ws, &mut q, &prefs, None).unwrap();
        assert_eq!(
            result,
            json!({"job_id":1,"status":"done","artifacts":["final.vtt"]})
        );
        assert!(
            std::fs::read_to_string(folder.path().join("final.vtt"))
                .unwrap()
                .contains("Secret")
        );
        assert!(call("export", &args, &g, &ws, &mut q, &prefs, None).is_err());
    }
}
