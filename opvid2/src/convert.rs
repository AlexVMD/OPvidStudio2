//! Conversion of a completed OPvid download. The input is always read-only.
use crate::{download::runner::run, speech::utility};
use opvid2::export::Control;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Duration, SystemTime},
};

pub const CONTAINERS: [&str; 3] = ["Исходный", "MP4", "MKV"];
pub const MODES: [&str; 3] = ["Без перекодирования", "По необходимости", "Всегда"];
pub const FALLBACKS: [&str; 3] = ["MKV без потерь", "Перекодировать MP4", "Остановить"];
pub const AUDIO: [&str; 3] = ["Совместимая", "Максимальное качество", "AAC"];

type Result<T> = std::result::Result<T, &'static str>;
const INVALID: &str = "Проверьте настройки конвертации.";
const INPUT: &str = "Нужен скачанный файл MP4 или MKV с видеодорожкой.";
const CHANGED: &str = "Скачанный файл изменился. Проверьте исходник.";
const VERIFY: &str =
    "После конвертации изменились дорожки, их параметры или длительность. Исходник сохранён.";
const FAILED: &str = "FFmpeg не смог преобразовать видео. Исходник сохранён.";
const TOOLS: &str = "Для конвертации нужны FFmpeg и ffprobe.";
const EXISTS: &str = "Файл уже существует. Выберите другое имя.";
const DISK: &str = "Проверьте доступ к папке и свободное место.";
const CANCEL: &str = "Конвертация отменена.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub container: &'static str,
    pub mode: &'static str,
    pub fallback: &'static str,
    pub audio: &'static str,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            container: CONTAINERS[1],
            mode: MODES[1],
            fallback: FALLBACKS[1],
            audio: AUDIO[0],
        }
    }
}

/// One choice in the processing form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Container(&'static str),
    Mode(&'static str),
    Fallback(&'static str),
    Audio(&'static str),
}
impl Settings {
    /// Related values follow the change, so the form never holds a contradiction.
    pub fn with(mut self, change: Change) -> Self {
        match change {
            Change::Container(v) => self.container = v,
            Change::Mode(v) => {
                self.mode = v;
                if v == MODES[0] {
                    if self.fallback == FALLBACKS[1] {
                        self.fallback = FALLBACKS[0];
                    }
                    if self.audio == AUDIO[2] {
                        self.audio = AUDIO[0];
                    }
                } else if v == MODES[1] {
                    self.fallback = FALLBACKS[1];
                }
            }
            Change::Fallback(v) => {
                self.fallback = v;
                if v == FALLBACKS[1] && self.mode == MODES[0] {
                    self.mode = MODES[1];
                }
            }
            Change::Audio(v) => {
                self.audio = v;
                if v == AUDIO[2] && self.mode == MODES[0] {
                    self.mode = MODES[1];
                }
            }
        }
        self
    }
}
impl Settings {
    pub(crate) fn lossless() -> Self {
        Self {
            mode: MODES[0],
            fallback: FALLBACKS[0],
            ..Self::default()
        }
    }
    pub(crate) fn editing_mp4(self) -> bool {
        self.container == CONTAINERS[1]
            && self.mode == MODES[1]
            && self.fallback == FALLBACKS[1]
            && matches!(self.audio, "Совместимая" | "AAC")
    }
    pub fn validate(self) -> Result<()> {
        if !CONTAINERS.contains(&self.container)
            || !MODES.contains(&self.mode)
            || !FALLBACKS.contains(&self.fallback)
            || !AUDIO.contains(&self.audio)
        {
            return Err(INVALID);
        }
        if self.mode == MODES[0] && (self.audio == AUDIO[2] || self.fallback == FALLBACKS[1]) {
            return Err(
                "Для преобразования в AAC или перекодирования в MP4 разрешите перекодирование.",
            );
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Stream {
    Video {
        width: u64,
        height: u64,
        pixels: String,
    },
    Audio {
        channels: u64,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Track {
    stream: Stream,
    codec: String,
    language: String,
}

pub(crate) fn copy_mp4_video(codec: &str, pixels: &str) -> bool {
    match codec {
        "h264" => pixels == "yuv420p",
        "av1" | "vp9" | "hevc" => matches!(pixels, "yuv420p" | "yuv420p10le" | "yuv420p12le"),
        _ => false,
    }
}
pub(crate) fn aac_rate(channels: u64) -> String {
    format!("{}k", channels.clamp(1, 6) * 128)
}

impl Track {
    fn mp4_compatible(&self, quality: bool) -> bool {
        match &self.stream {
            Stream::Video { pixels, .. } => copy_mp4_video(&self.codec, pixels),
            Stream::Audio { .. } => {
                self.codec == "aac"
                    || (quality
                        && matches!(
                            self.codec.as_str(),
                            "mp3" | "alac" | "ac3" | "eac3" | "opus"
                        ))
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Media {
    ext: &'static str,
    duration_ms: u64,
    tracks: Vec<Track>,
}

fn parse(raw: &[u8]) -> Result<Media> {
    let data: Value = serde_json::from_slice(raw).map_err(|_| INPUT)?;
    let ext = match data["format"]["format_name"].as_str() {
        Some("matroska,webm" | "matroska") => "mkv",
        Some("mov,mp4,m4a,3gp,3g2,mj2" | "mp4") => "mp4",
        _ => return Err(INPUT),
    };
    let seconds = data["format"]["duration"]
        .as_str()
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|s| s.is_finite() && *s > 0.0)
        .ok_or(INPUT)?;
    let mut tracks = Vec::new();
    let mut video = false;
    for s in data["streams"].as_array().ok_or(INPUT)? {
        let number = |name: &str| s[name].as_u64().filter(|n| *n > 0).ok_or(INPUT);
        let stream = match s["codec_type"].as_str() {
            Some("video") if s["disposition"]["attached_pic"] != 1 => {
                video = true;
                Stream::Video {
                    width: number("width")?,
                    height: number("height")?,
                    pixels: s["pix_fmt"].as_str().ok_or(INPUT)?.to_owned(),
                }
            }
            Some("audio") => Stream::Audio {
                channels: number("channels")?,
            },
            _ => {
                return Err(
                    "Есть дополнительные потоки. Оставьте исходный контейнер, чтобы сохранить их.",
                );
            }
        };
        let tag = s["tags"]["language"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or("und");
        tracks.push(Track {
            stream,
            codec: s["codec_name"].as_str().ok_or(INPUT)?.to_owned(),
            language: tag.to_ascii_lowercase(),
        });
    }
    if !video {
        return Err(INPUT);
    }
    Ok(Media {
        ext,
        duration_ms: (seconds * 1000.).round() as u64,
        tracks,
    })
}

fn probe(path: &Path, token: &Control) -> Result<Media> {
    let mut cmd = Command::new(utility("ffprobe.exe").ok_or(TOOLS)?);
    cmd.args(["-v", "error", "-protocol_whitelist", "file", "-show_entries",
        "format=format_name,duration:stream=codec_type,codec_name,width,height,pix_fmt,channels:stream_tags=language:stream_disposition=attached_pic",
        "-of", "json", "-i"]).arg(path);
    let data = run(cmd, token, 60, INPUT, &|_| {})
        .map_err(|e| if token.cancelled() { CANCEL } else { e })?;
    parse(&data)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Copy,
    H264,
    Aac,
}

#[derive(Debug, Clone)]
pub struct Plan {
    pub ext: &'static str,
    pub label: String,
    pub(crate) path: PathBuf,
    stamp: (u64, SystemTime),
    actions: Vec<Action>,
    expected: Media,
    check_sound: bool,
}

// MP4 stores three-letter language codes. Preserve unfamiliar tags in MKV;
// never discard a language merely to get a successful MP4 mux.
pub(crate) fn mp4_language(tag: &str) -> Option<&str> {
    if tag.len() == 3 && tag.bytes().all(|b| b.is_ascii_lowercase()) {
        return Some(tag);
    }
    let codes: [&str; crate::CODES.len()] = [
        "rus", "eng", "ukr", "deu", "fra", "spa", "ita", "por", "pol", "tur", "jpn",
    ];
    crate::CODES
        .iter()
        .position(|s| *s == tag)
        .map(|i| codes[i])
}

fn decide(
    mut media: Media,
    settings: Settings,
    input: &Path,
    stamp: (u64, SystemTime),
) -> Result<Option<Plan>> {
    settings.validate()?;
    if settings.container == CONTAINERS[0] {
        return Ok(None);
    }
    let always = settings.mode == MODES[2];
    let quality = settings.audio == AUDIO[1];
    let force_aac = settings.audio == AUDIO[2];
    let mut ext = if settings.container == CONTAINERS[1] {
        "mp4"
    } else {
        "mkv"
    };
    let incompatible = media.tracks.iter().any(|t| {
        !(t.mp4_compatible(quality) || force_aac && matches!(t.stream, Stream::Audio { .. }))
            || mp4_language(&t.language).is_none()
    });
    if ext == "mp4" && !always && incompatible {
        match settings.fallback {
            "Остановить" => {
                return Err("Потоки несовместимы с выбранным MP4. Исходник сохранён.");
            }
            "MKV без потерь" => {
                if force_aac
                    && media
                        .tracks
                        .iter()
                        .any(|t| matches!(t.stream, Stream::Audio { .. }) && t.codec != "aac")
                {
                    return Err(
                        "Для MKV без потерь нельзя менять кодек звука. Выберите другой вариант.",
                    );
                }
                ext = "mkv";
            }
            "Перекодировать MP4" => {}
            _ => return Err(INVALID),
        }
    }

    let mut actions = Vec::new();
    for t in &mut media.tracks {
        if ext == "mp4" {
            t.language = mp4_language(&t.language)
                .ok_or("MP4 не сохранит метку языка. Выберите MKV.")?
                .to_owned();
        }
        let incompatible = ext == "mp4" && !t.mp4_compatible(quality);
        let action = match &mut t.stream {
            Stream::Video {
                width,
                height,
                pixels,
            } if always || incompatible => {
                if !width.is_multiple_of(2) || !height.is_multiple_of(2) {
                    return Err(
                        "Для H.264 4:2:0 нужны чётные размеры кадра. Выберите MKV без перекодирования.",
                    );
                }
                *pixels = "yuv420p".into();
                t.codec = "h264".into();
                Action::H264
            }
            Stream::Audio { .. }
                if (always && !quality) || incompatible || (force_aac && t.codec != "aac") =>
            {
                t.codec = "aac".into();
                Action::Aac
            }
            _ => Action::Copy,
        };
        actions.push(action);
    }
    let video = actions.contains(&Action::H264);
    let audio = actions.contains(&Action::Aac);
    if !video
        && !audio
        && ext == media.ext
        && input
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(ext))
    {
        return Ok(None);
    }
    let mode = match (video, audio) {
        (true, true) => "H.264 и AAC",
        (true, false) => "H.264, остальные потоки без изменений",
        (false, true) => "Видео без изменений, звук AAC",
        (false, false) => "Без перекодирования",
    };
    media.ext = ext;
    Ok(Some(Plan {
        ext,
        label: format!("{} · {mode}", ext.to_ascii_uppercase()),
        path: input.to_owned(),
        stamp,
        actions,
        check_sound: settings.editing_mp4()
            && media
                .tracks
                .iter()
                .any(|t| matches!(t.stream, Stream::Audio { .. })),
        expected: media,
    }))
}

fn open_input(path: &Path) -> Result<(File, (u64, SystemTime))> {
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1);
    }
    let file = options.open(path).map_err(|_| INPUT)?;
    let meta = file.metadata().map_err(|_| INPUT)?;
    if !meta.is_file() || meta.len() == 0 {
        return Err(INPUT);
    }
    Ok((file, (meta.len(), meta.modified().map_err(|_| INPUT)?)))
}

pub fn plan(input: &Path, settings: Settings, token: &Control) -> Result<Option<Plan>> {
    settings.validate()?;
    if token.cancelled() {
        return Err(CANCEL);
    }
    if settings.container == CONTAINERS[0] {
        return Ok(None);
    }
    let (_locked, stamp) = open_input(input)?;
    decide(probe(input, token)?, settings, input, stamp)
}

fn ffmpeg(input: &Path, plan: &Plan, stage: &Path, output: &str) -> Result<Command> {
    let mut cmd = Command::new(utility("ffmpeg.exe").ok_or(TOOLS)?);
    cmd.current_dir(stage)
        .args([
            "-nostdin",
            "-hide_banner",
            "-nostats",
            "-loglevel",
            "error",
            "-xerror",
            "-n",
            "-progress",
            "progress.log",
            "-noautorotate",
            "-protocol_whitelist",
            "file",
            "-i",
        ])
        .arg(std::path::absolute(input).map_err(|_| INPUT)?)
        .args(["-map", "0", "-map_chapters", "-1"]);
    for (i, (action, track)) in plan.actions.iter().zip(&plan.expected.tracks).enumerate() {
        cmd.arg(format!("-c:{i}"));
        match action {
            Action::Copy => {
                cmd.arg("copy");
            }
            Action::H264 => {
                cmd.arg("libx264")
                    .arg(format!("-pix_fmt:{i}"))
                    .arg("yuv420p")
                    .arg(format!("-crf:{i}"))
                    .arg("18");
            }
            Action::Aac => {
                let Stream::Audio { channels } = track.stream else {
                    return Err(VERIFY);
                };
                cmd.arg("aac")
                    .arg(format!("-b:{i}"))
                    .arg(aac_rate(channels));
            }
        }
        cmd.arg(format!("-metadata:s:{i}"))
            .arg(format!("language={}", track.language));
    }
    if plan.ext == "mp4" {
        cmd.args(["-movflags", "+faststart"]);
    }
    cmd.arg(output);
    Ok(cmd)
}

// Read a bounded tail, ignoring incomplete progress blocks and negative timestamps.
fn percent(path: &Path, duration_ms: u64) -> Option<usize> {
    let mut file = File::open(path).ok()?;
    let start = file.metadata().ok()?.len().saturating_sub(2048);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut buf = String::new();
    file.take(2048).read_to_string(&mut buf).ok()?;
    let (completed, _) = buf.rsplit_once('\n')?;
    let us = completed
        .lines()
        .rev()
        .find_map(|s| s.strip_prefix("out_time_us=")?.parse::<u64>().ok())?;
    Some(5 + (us.saturating_mul(85) / 1000 / duration_ms.max(1)).min(85) as usize)
}

fn render(
    cmd: Command,
    token: &Control,
    stage: &Path,
    duration_ms: u64,
    progress: &impl Fn(usize),
) -> Result<()> {
    let log = stage.join("progress.log");
    thread::scope(|scope| {
        let worker = thread::Builder::new()
            .spawn_scoped(scope, move || run(cmd, token, 86_400, FAILED, &|_| {}))
            .map_err(|_| FAILED)?;
        let mut last = 5;
        while !worker.is_finished() {
            thread::sleep(Duration::from_millis(150));
            if let Some(n) = percent(&log, duration_ms)
                && n > last
            {
                last = n;
                progress(n);
            }
        }
        let result = worker.join().map_err(|_| FAILED)?;
        if token.cancelled() {
            return Err(CANCEL);
        }
        result.map(|_| ()).map_err(|_| FAILED)
    })
}

fn verify(expected: &Media, actual: &Media) -> Result<()> {
    // Container rounding and audio priming can slightly shift total duration.
    if actual.ext != expected.ext
        || actual.tracks != expected.tracks
        || actual.duration_ms.abs_diff(expected.duration_ms) > 500
    {
        return Err(VERIFY);
    }
    Ok(())
}

fn digest(path: &Path, token: &Control, progress: &impl Fn(usize)) -> Result<[u8; 32]> {
    let mut file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(|_| DISK)?;
    let size = file.metadata().map_err(|_| DISK)?.len();
    if size == 0 {
        return Err(VERIFY);
    }
    let mut hash = Sha256::new();
    let mut buf = vec![0; 1024 * 1024];
    let mut bytes = 0u64;
    let mut last = 94;
    loop {
        if token.cancelled() {
            return Err(CANCEL);
        }
        let n = file.read(&mut buf).map_err(|_| DISK)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
        bytes += n as u64;
        let value = 94 + (bytes.saturating_mul(5) / size).min(5) as usize;
        if value > last {
            progress(value);
            last = value;
        }
    }
    if size != bytes {
        return Err(VERIFY);
    }
    file.sync_all().map_err(|_| DISK)?;
    Ok(hash.finalize().into())
}

pub fn execute(
    input: &Path,
    plan: &Plan,
    dest: &Path,
    token: &Control,
    progress: impl Fn(usize),
    checkpoint: impl FnOnce([u8; 32]) -> Result<()>,
) -> Result<PathBuf> {
    if token.cancelled() {
        return Err(CANCEL);
    }
    if plan.ext != plan.expected.ext
        || !dest
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(plan.ext))
    {
        return Err(VERIFY);
    }
    if dest.try_exists().map_err(|_| DISK)? {
        return Err(EXISTS);
    }
    let (_locked, stamp) = open_input(input)?;
    if input != plan.path || stamp != plan.stamp {
        return Err(CHANGED);
    }
    let stage = tempfile::Builder::new()
        .prefix(".opvid-")
        .tempdir_in(dest.parent().ok_or(DISK)?)
        .map_err(|_| DISK)?;
    let output = format!("result.{}", plan.ext);
    let file = stage.path().join(&output);
    let cmd = ffmpeg(input, plan, stage.path(), &output)?;
    progress(5);
    render(
        cmd,
        token,
        stage.path(),
        plan.expected.duration_ms,
        &progress,
    )?;
    progress(91);
    verify(&plan.expected, &probe(&file, token)?)?;
    if plan.check_sound {
        crate::download::mux::check_audio(&file, token)?;
    }
    progress(94);
    let hash = digest(&file, token, &progress)?;
    let tmp = tempfile::TempPath::try_from_path(file).map_err(|_| DISK)?;
    token.begin_publish().map_err(|_| CANCEL)?;
    checkpoint(hash)?;
    tmp.persist_noclobber(dest).map_err(|e| {
        if e.error.kind() == io::ErrorKind::AlreadyExists {
            EXISTS
        } else {
            DISK
        }
    })?;
    progress(100);
    Ok(dest.to_owned())
}

#[cfg(test)]
mod tests;
