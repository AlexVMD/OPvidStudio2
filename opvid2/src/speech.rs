//! Offline media inspection, audio preparation and speech recognition.
mod process;
mod selection;
mod tiny;
pub(crate) use tiny::PACK_ERROR;
pub(crate) fn missing_language_pack(cfg: Settings, language: &str) -> Option<crate::models::Id> {
    if !cfg.is_tinyasr() {
        return None;
    }
    let i = crate::LANGUAGES.iter().position(|s| *s == language)?;
    let id = tiny::pack(crate::CODES[i]).ok()?;
    (id != crate::models::Id::TinyAsr && !id.ready_at(&runtime().join("models"))).then_some(id)
}
use opvid2::{
    document::{Document, Format, time},
    export::Control,
    source::{Kind, Source},
};
use process::{command, run};
pub(crate) use selection::WHISPER;
pub use selection::{MODELS, model_id, model_summary, recommended};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fmt,
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};
pub type Result<T> = std::result::Result<T, &'static str>;
const INVALID: &str = "Не удалось прочитать потоки. Проверьте медиафайл и установку ffprobe.";
const CHANGED: &str = "Исходник изменился. Откройте его заново.";
const NO_SPEECH: &str = "Речь не обнаружена. Проверьте дорожку и язык.";
const BAD_RESULT: &str = "Не удалось прочитать текст или таймкоды распознавания.";
const CANCEL: &str = "Транскрибация отменена.";
const VAD: &str = "ggml-silero-v6.2.0.bin";
pub const ENGINES: [&str; 2] = ["CPU", "CUDA"];
pub const UNITS: [&str; 2] = ["Фразы", "Слова"];
pub const THREADS: [u32; 6] = [1, 2, 4, 8, 12, 16];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub engine: &'static str,
    pub model: &'static str,
    pub unit: &'static str,
    pub threads: u32,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            engine: "CPU",
            model: "small",
            unit: "Фразы",
            threads: 8,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub stream: u32,
    pub settings: Settings,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    pub index: u32,
    pub language: String,
    pub codec: String,
    pub channels: u32,
    pub title: String,
    pub default: bool,
}
pub(crate) fn spoken_language(code: &str) -> Option<&'static str> {
    let tags = [
        "rus", "eng", "ukr", "deu", "fra", "spa", "ita", "por", "pol", "tur", "jpn",
    ];
    crate::CODES
        .iter()
        .zip(tags)
        .position(|(a, b)| code.eq_ignore_ascii_case(a) || code.eq_ignore_ascii_case(b))
        .map(|i| crate::LANGUAGES[i])
}
impl Track {
    pub fn spoken_language(&self) -> Option<&'static str> {
        spoken_language(&self.language)
    }
}
impl fmt::Display for Track {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use crate::i18n::tr;
        let language = match self.spoken_language() {
            Some(name) => tr(name),
            None if self.language == "без метки" => tr("без метки"),
            None => self.language.clone(),
        };
        let codec = if self.codec == "аудио" {
            tr("аудио")
        } else {
            self.codec.clone()
        };
        write!(
            f,
            "{} {}, {}, {}, {} {}",
            tr("Поток"),
            self.index,
            language,
            codec,
            self.channels,
            tr("кан.")
        )?;
        if !self.title.is_empty() {
            write!(f, ", {}", self.title)?;
        }
        Ok(())
    }
}
#[derive(Debug, Clone)]
pub struct Media {
    pub kind: Kind,
    pub duration: Option<u64>,
    pub tracks: Vec<Track>,
    pub fingerprint: [u8; 32],
    pub installed: Installed,
}
impl Media {
    pub fn preferred(&self, language: &str) -> Option<&Track> {
        self.tracks
            .iter()
            .find(|t| t.spoken_language() == Some(language))
            .or_else(|| self.tracks.iter().find(|t| t.default))
            .or_else(|| self.tracks.first())
    }
}
#[derive(Debug, Clone, Default)]
pub struct Installed {
    pub engines: Vec<&'static str>,
    pub models: Vec<&'static str>,
    pub vad: bool,
    pub ffmpeg: bool,
}
impl Installed {
    pub fn scan() -> Self {
        let root = runtime();
        let managed = root == app_dir().join("speech");
        use crate::models::Id;
        Self {
            engines: ENGINES
                .into_iter()
                .filter(|v| engine_path(&root, v).is_file())
                .collect(),
            models: MODELS
                .into_iter()
                .filter(|v| {
                    if model_id(v) == Some(Id::TinyAsr) {
                        Id::TinyAsr.ready_at(&root.join("models"))
                    } else if !managed {
                        model_path(&root, v).is_file()
                    } else {
                        model_id(v).is_some_and(Id::usable)
                    }
                })
                .collect(),
            vad: if managed {
                Id::Silero.usable()
            } else {
                root.join("models").join(VAD).is_file()
            },
            ffmpeg: utility("ffmpeg.exe").is_some(),
        }
    }
    /// Missing built-in weights are fetched by the worker after the user starts a job.
    pub(crate) fn blocking_problem(&self, cfg: Settings) -> Option<&'static str> {
        if !self.ffmpeg {
            Some("Не найден FFmpeg. Укажите папку через OPVID2_FFMPEG_DIR.")
        } else if cfg.is_tinyasr() && cfg.engine != "CPU" {
            Some("TinyASR работает только на CPU.")
        } else if !cfg.is_tinyasr() && !self.engines.contains(&cfg.engine) {
            Some("Движок не найден. Проверьте выбор CPU или CUDA и установку whisper.cpp.")
        } else if model_id(cfg.model).is_none() {
            Some("Неизвестная модель речи. Выберите модель из списка.")
        } else if self.missing(cfg).is_some()
            && std::env::var_os("OPVID2_SPEECH_DIR").is_some_and(|p| Path::new(&p).is_absolute())
        {
            Some("Во внешней папке OPVID2_SPEECH_DIR нет нужных моделей. Проверьте её содержимое.")
        } else {
            None
        }
    }
    pub fn problem(&self, cfg: Settings) -> Option<&'static str> {
        self.blocking_problem(cfg).or_else(|| match self.missing(cfg) {
            Some(crate::models::Id::TinyAsr) => Some("Не установлен основной пакет TinyASR. Проверьте разрешение на установку моделей."),
            Some(crate::models::Id::Silero) => Some("Silero VAD не установлен. Проверьте разрешение на установку моделей."),
            Some(_) => Some("Выбранная модель Whisper не установлена. Проверьте разрешение на установку моделей."),
            None => None,
        })
    }
    pub(crate) fn missing(&self, cfg: Settings) -> Option<crate::models::Id> {
        if !self.models.contains(&cfg.model) {
            model_id(cfg.model)
        } else if !cfg.is_tinyasr() && !self.vad {
            Some(crate::models::Id::Silero)
        } else {
            None
        }
    }
}

pub(crate) fn app_dir() -> PathBuf {
    if let Some(base) = crate::updates::base() {
        return base;
    }
    let path = std::env::current_exe().expect("running executable");
    let dir = path.parent().unwrap();
    if cfg!(test) && dir.ends_with("deps") {
        dir.parent().unwrap().to_owned()
    } else {
        dir.to_owned()
    }
}
fn runtime() -> PathBuf {
    std::env::var_os("OPVID2_SPEECH_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| app_dir().join("speech"))
}
pub(crate) fn utility(name: &str) -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("OPVID2_FFMPEG_DIR") {
        let p = PathBuf::from(dir).join(name);
        return (p.is_absolute() && p.is_file()).then_some(p);
    }
    if let Some(dir) = crate::updates::folder("ffmpeg") {
        return Some(dir.join(name));
    }
    let base = app_dir();
    let mut dirs = vec![base.join("ffmpeg/bin"), base.join("ffmpeg"), base];
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path).filter(|p| p.is_absolute()));
    }
    dirs.into_iter().map(|d| d.join(name)).find(|p| p.is_file())
}
fn model_path(root: &Path, name: &str) -> PathBuf {
    root.join("models").join(format!("ggml-{name}.bin"))
}
fn engine_path(root: &Path, name: &str) -> PathBuf {
    let key = name.to_ascii_lowercase();
    if root == app_dir().join("speech")
        && std::env::var_os("OPVID2_SPEECH_DIR").is_none_or(|v| !Path::new(&v).is_absolute())
        && let Some(dir) = crate::updates::folder(&key)
    {
        return dir.join("whisper-cli.exe");
    }
    root.join(key).join("whisper-cli.exe")
}

fn field(v: &Value, fallback: &str) -> String {
    v.as_str()
        .filter(|s| !s.trim().is_empty() && *s != "und")
        .unwrap_or(fallback)
        .chars()
        .filter(|c| !c.is_control())
        .take(42)
        .collect()
}
fn streams(bytes: &[u8]) -> Result<(Kind, Vec<Track>, Option<u64>)> {
    let data: Value = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
    let mut tracks = Vec::new();
    let mut video = false;
    for s in data["streams"].as_array().ok_or(INVALID)? {
        match s["codec_type"].as_str() {
            Some("video") if s["disposition"]["attached_pic"] != 1 => video = true,
            Some("audio") => {
                let tag = &s["tags"];
                tracks.push(Track {
                    index: s["index"]
                        .as_u64()
                        .and_then(|n| n.try_into().ok())
                        .ok_or(INVALID)?,
                    language: field(&tag["language"], "без метки"),
                    title: field(&tag["title"], ""),
                    channels: s["channels"].as_u64().unwrap_or_default() as u32,
                    codec: field(&s["codec_name"], "аудио"),
                    default: s["disposition"]["default"] == 1,
                });
            }
            _ => {}
        }
    }
    if !video && tracks.is_empty() {
        return Err(INVALID);
    }
    let duration = data["format"]["duration"]
        .as_str()
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|s| s.is_finite() && *s > 0.)
        .map(|t| (t * 1000.).round() as u64);
    Ok((
        if video { Kind::Video } else { Kind::Audio },
        tracks,
        duration,
    ))
}

pub(crate) fn open_locked(file: &Source) -> Result<File> {
    let mut opts = File::options();
    opts.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.share_mode(1);
    }
    let f = opts
        .open(&file.path)
        .map_err(|_| "Нет доступа к файлу. Возможно, его ещё записывают.")?;
    let meta = f.metadata().map_err(|_| CHANGED)?;
    if meta.len() != file.bytes || meta.modified().ok() != file.modified {
        return Err(CHANGED);
    }
    Ok(f)
}

/// A small JPEG on stdout. Use the first real video stream, not attached artwork.
#[cfg(feature = "desktop")]
pub(crate) fn first_frame(path: &Path, token: &Control) -> Option<Vec<u8>> {
    if !path.is_absolute() || !path.is_file() || Kind::of(path) != Some(Kind::Video) {
        return None;
    }
    let mut cmd = command(&utility("ffmpeg.exe")?);
    cmd.args(["-nostdin", "-v", "error", "-protocol_whitelist", "file",
              "-threads", "2", "-i"])
        .arg(path)
        .args([
            "-map", "0:V:0", "-frames:v", "1", "-an", "-sn", "-dn",
            "-vf", "scale=320:180:force_original_aspect_ratio=decrease:force_divisible_by=2,pad=320:180:(ow-iw)/2:(oh-ih)/2:color=0x1d1b1a,setsar=1",
            "-threads", "1", "-c:v", "mjpeg", "-q:v", "3", "-f", "image2pipe", "pipe:1",
        ]);
    run(cmd, token, 8, INVALID, |_| {})
        .ok()
        .filter(|bytes| !bytes.is_empty() && bytes.len() <= 512 * 1024)
}

pub fn inspect(file: &Source, token: &Control) -> Result<Media> {
    let mut locked = open_locked(file)?;
    let mut cmd = command(
        &utility("ffprobe.exe")
            .ok_or("Не найден ffprobe. Укажите папку через OPVID2_FFMPEG_DIR.")?,
    );
    cmd.args(["-v","error","-protocol_whitelist","file","-show_entries","stream=index,codec_type,codec_name,channels:stream_tags=language,title:stream_disposition=default,attached_pic:format=duration","-of","json","-i"]).arg(&file.path);
    let json = run(cmd, token, 30, INVALID, |_| {})?;
    let (kind, tracks, duration) = streams(&json)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 1024 * 1024];
    loop {
        if token.cancelled() {
            return Err(CANCEL);
        }
        let n = locked.read(&mut buffer).map_err(|_| CHANGED)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    Ok(Media {
        kind,
        tracks,
        duration,
        fingerprint: hash.finalize().into(),
        installed: Installed::scan(),
    })
}

pub fn recognize(
    source: &Source,
    selection: Selection,
    language: &str,
    token: &Control,
    progress: impl Fn(usize),
) -> Result<(Document, Option<&'static str>)> {
    recognize_with_models(source, selection, language, token, progress, None)
}
pub(crate) fn recognize_with_models(
    source: &Source,
    selection: Selection,
    language: &str,
    token: &Control,
    progress: impl Fn(usize),
    install: Option<&dyn Fn(crate::models::Progress)>,
) -> Result<(Document, Option<&'static str>)> {
    let cfg = selection.settings;
    if let Some(issue) = Installed::scan().problem(cfg) {
        return Err(issue);
    }
    let lang = if language == "Авто" {
        "auto"
    } else {
        crate::LANGUAGES
            .iter()
            .position(|s| *s == language)
            .map(|i| crate::CODES[i])
            .ok_or("Неверный язык речи.")?
    };
    let locked = open_locked(source)?;
    let dir = tempfile::Builder::new()
        .prefix("opvid-speech-")
        .tempdir()
        .map_err(|_| "Не удалось создать временную папку для аудио.")?;
    let mut ff = command(&utility("ffmpeg.exe").ok_or("Не найден FFmpeg.")?);
    let (muxer, audio) = if cfg.is_tinyasr() {
        ("s16le", "voice.pcm")
    } else {
        ("wav", "voice.wav")
    };
    ff.current_dir(dir.path())
        .args([
            "-nostdin",
            "-hide_banner",
            "-nostats",
            "-v",
            "info",
            "-xerror",
            "-protocol_whitelist",
            "file",
            "-i",
        ])
        .arg(&source.path)
        .args([
            "-map",
            &format!("0:{}", selection.stream),
            "-vn",
            "-sn",
            "-dn",
            "-map_metadata",
            "-1",
            "-af",
            "aresample=16000:async=1:first_pts=0,silencedetect=noise=-45dB:d=0.45",
            "-ar",
            "16000",
            "-ac",
            "1",
            "-c:a",
            "pcm_s16le",
            "-f",
            muxer,
            audio,
        ]);
    let mut silence = Vec::new();
    let mut begin = None;
    progress(0);
    run(
        ff,
        token,
        7200,
        "FFmpeg не смог извлечь дорожку. Проверьте файл и место на диске.",
        |line| {
            if !line.starts_with("[silencedetect") {
                return;
            }
            let stamp = |tag: &str| {
                line.split_once(tag)?
                    .1
                    .split_whitespace()
                    .next()?
                    .parse::<f64>()
                    .ok()
                    .map(|s| (s * 1000.).round() as u64)
            };
            if let Some(t) = stamp("silence_start:") {
                begin = Some(t);
            }
            if let Some(to) = stamp("silence_end:")
                && let Some(from) = begin.take()
            {
                silence.push((from, to));
            }
        },
    )?;
    drop(locked);
    let size = dir
        .path()
        .join(audio)
        .metadata()
        .map_err(|_| NO_SPEECH)?
        .len();
    if size < 3200 {
        return Err(NO_SPEECH);
    }
    let duration = if cfg.is_tinyasr() {
        size / 32
    } else {
        size.saturating_sub(44) / 32
    };
    if silence
        .first()
        .is_some_and(|&(a, b)| a == 0 && b + 10 >= duration)
    {
        return Err(NO_SPEECH);
    }
    progress(5);
    if cfg.is_tinyasr() {
        return tiny::recognize(&dir.path().join(audio), cfg, lang, token, progress, install);
    }
    let root = runtime();
    let mut cli = command(&engine_path(&root, cfg.engine));
    cli.current_dir(dir.path())
        .arg("-m")
        .arg(model_path(&root, cfg.model))
        .args([
            "-f",
            "voice.wav",
            "-l",
            lang,
            "-t",
            &cfg.threads.to_string(),
            "-bs",
            "1",
            "-bo",
            "1",
            "--vad",
            "-vm",
        ])
        .arg(root.join("models").join(VAD))
        .args(["-vsd", "500", "-vp", "150", "-pp", "-oj", "-of", "result"]);
    if cfg.engine == "CPU" {
        cli.arg("-ng");
    }
    if cfg.unit == "Слова" {
        cli.args(["-ml", "1", "-sow"]);
    }
    let mut gpu = false;
    let mut empty = false;
    run(
        cli,
        token,
        24 * 3600,
        "Whisper не завершил распознавание. Проверьте модель или выберите CPU.",
        |line| {
            if line.contains("using CUDA") && line.contains("backend") {
                gpu = true;
            }
            if line.contains("no speech") || line.contains("No speech") {
                empty = true;
            }
            if let Some((_, v)) = line.split_once("progress =")
                && let Ok(n) = v.trim().trim_end_matches('%').parse::<usize>()
            {
                progress(5 + n.min(100) * 93 / 100);
            }
        },
    )?;
    if cfg.engine == "CUDA" && !gpu {
        return Err(
            "Whisper не смог использовать CUDA. Выберите CPU или проверьте драйвер NVIDIA.",
        );
    }
    if empty {
        return Err(NO_SPEECH);
    }
    let json = fs::read(dir.path().join("result.json")).map_err(|_| BAD_RESULT)?;
    parse_result(&json, &silence, duration)
}

mod timing;
use timing::parse_result;

#[cfg(test)]
mod tests;
