use super::*;
use crate::speech::utility;
use runner::{DISK, FFMPEG, run};
use sha2::{Digest, Sha256};
use std::{fs, io::Read, process::Command};
const FAIL: &str = "Загрузка не завершена. Проверьте доступ или заново получите список форматов.";
const VERIFY: &str = "Формат, разрешение или дорожки не совпали с выбором. Файл не сохранён.";
const EXISTS: &str = "Файл уже существует. Выберите другое имя.";

#[test]
fn browser_loss_after_inspection_retries_in_a_clean_directory() {
    let link = Link::parse("https://youtu.be/jNQXAC9IVRw").unwrap();
    let access = Access {
        mode: MODES[2],
        ..Default::default()
    };
    let catalog = Arc::new(
        Catalog::parse(
            link,
            access,
            br#"{"id":"v","formats":[{"format_id":"one","ext":"mp4"}]}"#,
        )
        .unwrap(),
    );
    let request = Selection::new(catalog.clone()).request().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let mut calls = vec![];
    let path = request
        .fetch_with(folder.path(), &Control::default(), |dir, a| {
            calls.push(a.mode);
            if a.mode == MODES[2] {
                fs::write(dir.join("partial"), b"sample").unwrap();
                return Err(runner::diagnostic(b"Failed to decrypt with DPAPI", FAIL));
            }
            assert!(!dir.join("partial").exists());
            Ok(dir.to_owned())
        })
        .unwrap();
    assert_ne!(path, folder.path());
    assert_eq!(calls, [MODES[2], MODES[0]]);
    assert!(catalog.fallback.get().is_some());
}

pub fn stage(p: usize) -> &'static str {
    match p {
        0 => "Подключение и загрузка",
        1..=meter::TRANSFER => "Скачивание",
        meter::MUX..=94 => "Сборка файла",
        95..=98 => "Проверка файла",
        99 => "Сохранение",
        _ => "Файл сохранён",
    }
}
pub fn progress(p: usize) -> String {
    format!("{}   {p}%", stage(p))
}
fn asset(dir: &Path, stem: &str) -> Result<PathBuf> {
    let mut candidates = vec![];
    for entry in fs::read_dir(dir).map_err(|_| DISK)? {
        let entry = entry.map_err(|_| DISK)?;
        let path = entry.path();
        if path.file_stem().is_some_and(|s| s == stem)
            && path.extension().and_then(|s| s.to_str()).is_some_and(|s| {
                matches!(
                    s,
                    "webm"
                        | "mp4"
                        | "mkv"
                        | "m4a"
                        | "opus"
                        | "mp3"
                        | "aac"
                        | "wav"
                        | "ogg"
                        | "flac"
                        | "mov"
                        | "ts"
                        | "m4v"
                        | "m4s"
                )
            })
            && entry.file_type().is_ok_and(|f| f.is_file())
        {
            candidates.push(path)
        }
    }
    if candidates.len() != 1 {
        return Err(STALE);
    }
    Ok(candidates.remove(0))
}
impl Request {
    pub(super) fn verify_ids(&self, raw: &[u8]) -> Result<()> {
        let streams = self.streams();
        let mut seen = std::collections::HashSet::new();
        for line in raw
            .split(|&c| c == b'\n')
            .filter_map(|l| l.strip_prefix(b"OPVID_ID "))
        {
            let v: Value = serde_json::from_slice(line).map_err(|_| STALE)?;
            if v["id"] != self.catalog.id {
                return Err(STALE);
            }
            if !streams.is_empty() && !streams.iter().any(|s| s.matches(&v)) {
                return Err(STALE);
            }
            seen.insert(field(&v, "format_id"));
        }
        if seen.is_empty() || streams.iter().any(|s| !seen.contains(&s.id)) {
            return Err(STALE);
        }
        Ok(())
    }
    fn fetch(&self, dir: &Path, token: &Control, progress: &impl Fn(usize)) -> Result<PathBuf> {
        self.fetch_with(dir, token, |folder, access| {
            self.fetch_once(folder, access, token, progress)
                .map_err(|error| runner::source_error(&self.catalog.link, error))
        })
    }
    fn fetch_with(
        &self,
        dir: &Path,
        token: &Control,
        mut attempt: impl FnMut(&Path, &Access) -> Result<PathBuf>,
    ) -> Result<PathBuf> {
        let catalog = &self.catalog;
        if let Some(&reason) = catalog.fallback.get() {
            return attempt(dir, &Access::default()).map_err(|e| runner::public_error(reason, e));
        }
        match attempt(dir, &catalog.access) {
            Err(reason)
                if catalog.link.youtube
                    && catalog.access.mode == MODES[2]
                    && runner::unavailable(reason) =>
            {
                if token.cancelled() {
                    return Err(CANCEL);
                }
                // Keep partial browser files out of the anonymous attempt.
                let fresh = dir.join("public");
                fs::create_dir(&fresh).map_err(|_| DISK)?;
                let _ = catalog.fallback.set(reason);
                attempt(&fresh, &Access::default()).map_err(|e| runner::public_error(reason, e))
            }
            other => other,
        }
    }
    fn fetch_once(
        &self,
        dir: &Path,
        access: &Access,
        token: &Control,
        progress: &impl Fn(usize),
    ) -> Result<PathBuf> {
        let working = tempfile::tempdir().map_err(|_| DISK)?;
        let mut cmd = runner::command(&self.catalog.link, access, working.path())?;
        cmd.arg("-P").arg(dir).args([
            "--no-simulate",
            "--newline",
            "--progress",
            "--progress-delta",
            "0.4",
            "--progress-template",
            meter::TEMPLATE,
            "--print",
            "before_dl:OPVID_ID %(.{id,format_id,language,format_note,height})j",
        ]);
        let streams = self.streams();
        if let Some(sub) = &self.sub {
            cmd.args([
                "--skip-download",
                if sub.auto {
                    "--write-auto-subs"
                } else {
                    "--write-subs"
                },
                "--sub-langs",
                &format!("^{}$", sub.code),
                "--sub-format",
                "srt/vtt/ttml",
                "--convert-subs",
                self.ext,
                "-o",
                "asset.%(ext)s",
            ]);
        } else if self.kind == OUTPUTS[4] {
            cmd.args([
                "--skip-download",
                "--write-thumbnail",
                "--convert-thumbnails",
                "jpg",
                "-o",
                "asset.%(ext)s",
            ]);
        } else {
            if streams.is_empty() {
                return Err(STALE);
            }
            let formats = streams
                .iter()
                .map(|s| s.id.as_str())
                .collect::<Vec<_>>()
                .join(",");
            cmd.args(["-f", &formats, "-o", "asset.%(format_id)s.%(ext)s"]);
        }
        cmd.args(["--", self.catalog.link.url.as_str()]);
        let mut meter = meter::Meter::new(&streams);
        let raw = run(cmd, token, 86400, FAIL, |line| {
            if let Some(p) = meter.update(&line) {
                progress(p);
            }
        })?;
        self.verify_ids(&raw)?;
        if let Some(sub) = &self.sub {
            return Ok(dir.join(format!("asset.{}.{}", sub.code, self.ext)));
        }
        if self.kind == OUTPUTS[4] {
            return Ok(dir.join("asset.jpg"));
        }
        progress(meter::MUX);
        let files = streams
            .iter()
            .map(|s| asset(dir, &format!("asset.{}", s.id)))
            .collect::<Result<Vec<_>>>()?;
        if self.editing_mp4 {
            return mux::assemble(self, &files, dir, token, progress);
        }
        let mut ff = Command::new(utility("ffmpeg.exe").ok_or(FFMPEG)?);
        ff.current_dir(dir)
            .args(["-nostdin", "-hide_banner", "-v", "error", "-xerror", "-n"]);
        for file in files {
            ff.args(["-protocol_whitelist", "file", "-i"]).arg(file);
        }
        if self.video.is_some() {
            ff.args(["-map", "0:v:0", "-c:v", "copy"]);
        }
        for a in &self.audio {
            let i = streams.iter().position(|s| s.id == a.id).ok_or(STALE)?;
            ff.args(["-map", &format!("{i}:a:0")]);
        }
        if self.kind == OUTPUTS[2] {
            let codec = match self.ext {
                "mp3" => "libmp3lame",
                "m4a" | "aac" => "aac",
                "opus" => "libopus",
                "ogg" => "libvorbis",
                "flac" => "flac",
                "wav" => "pcm_s16le",
                _ => return Err(VERIFY),
            };
            ff.args(["-vn", "-c:a", codec]);
            if matches!(self.ext, "mp3" | "m4a" | "aac" | "opus") {
                ff.args(["-b:a", "192k"]);
            }
        } else {
            ff.args(["-c:a", "copy"]);
        }
        let path = dir.join(format!("ready.{}", self.ext));
        ff.args(["-progress", "pipe:1", "-nostats", "-map_metadata:g", "-1"])
            .arg(&path);
        run(
            ff,
            token,
            21600,
            "FFmpeg не смог собрать выбранные потоки. Проверьте формат и доступность звука.",
            |line| {
                if let Some(p) = meter::timestamp(
                    &line,
                    self.catalog.duration as f64,
                    meter::MUX,
                    meter::CHECK - 1,
                ) {
                    progress(p);
                }
            },
        )?;
        Ok(path)
    }
    pub(super) fn verify(&self, path: &Path, token: &Control) -> Result<()> {
        if !fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_file() && m.len() > 0) {
            return Err(VERIFY);
        }
        if self.sub.is_some() {
            let input = opvid2::source::open(path.to_path_buf()).map_err(|_| VERIFY)?;
            let doc = opvid2::document::Document::read(&input, "UTF-8").map_err(|_| VERIFY)?;
            if doc.count() == 0 {
                return Err(VERIFY);
            }
            return Ok(());
        }
        let mut ff = Command::new(utility("ffprobe.exe").ok_or(FFMPEG)?);
        ff.args([
            "-v",
            "error",
            "-protocol_whitelist",
            "file",
            "-show_entries",
            "stream=codec_type,codec_name,width,height:stream_tags=language",
            "-of",
            "json",
            "-i",
        ])
        .arg(path);
        let raw = run(ff, token, 60, VERIFY, &|_| {})?;
        let v: Value = serde_json::from_slice(&raw).map_err(|_| VERIFY)?;
        let streams = v["streams"].as_array().ok_or(VERIFY)?;
        let video: Vec<_> = streams
            .iter()
            .filter(|v| v["codec_type"] == "video")
            .collect();
        let audio: Vec<_> = streams
            .iter()
            .filter(|v| v["codec_type"] == "audio")
            .collect();
        if self.kind == OUTPUTS[4] {
            return if video.len() == 1 && video[0]["codec_name"] == "mjpeg" && audio.is_empty() {
                Ok(())
            } else {
                Err(VERIFY)
            };
        }
        if video.len() != usize::from(self.video.is_some()) || audio.len() != self.audio.len() {
            return Err(VERIFY);
        }
        if let Some(expected) = &self.video
            && !expected.matches_dimensions(&video[0])
        {
            return Err(VERIFY);
        }
        for (track, src) in audio.iter().zip(&self.audio) {
            let actual = field(&track["tags"], "language");
            if let (Some(a), Some(b)) = (
                crate::speech::spoken_language(&actual),
                crate::speech::spoken_language(src.lang.split('-').next().unwrap_or("")),
            ) && a != b
            {
                return Err(VERIFY);
            }
        }
        Ok(())
    }
    pub fn execute(
        &self,
        dest: &Path,
        token: &Control,
        progress: impl Fn(usize),
        checkpoint: impl FnOnce([u8; 32]) -> Result<()>,
    ) -> Result<PathBuf> {
        if !dest
            .extension()
            .is_some_and(|v| v.eq_ignore_ascii_case(self.ext))
        {
            return Err(VERIFY);
        }
        if dest.try_exists().map_err(|_| DISK)? {
            return Err(EXISTS);
        }
        if utility("ffmpeg.exe").is_none() || utility("ffprobe.exe").is_none() {
            return Err(FFMPEG);
        }
        let stage = tempfile::Builder::new()
            .prefix(".opvid-")
            .tempdir_in(dest.parent().ok_or(DISK)?)
            .map_err(|_| DISK)?;
        // Suppress repeats and regressions on retries, including access fallback.
        let last = std::cell::Cell::new(0);
        progress(0);
        let advance = |n: usize| {
            if n > last.get() {
                last.set(n);
                progress(n);
            }
        };
        let file = self.fetch(stage.path(), token, &advance)?;
        advance(meter::CHECK);
        self.verify(&file, token)?;
        let mut input = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&file)
            .map_err(|_| DISK)?;
        let size = input.metadata().map_err(|_| DISK)?.len().max(1);
        let mut read = 0_u64;
        advance(meter::HASH);
        let mut hash = Sha256::new();
        let mut buf = vec![0; 1024 * 1024];
        loop {
            if token.cancelled() {
                return Err(CANCEL);
            }
            let n = input.read(&mut buf).map_err(|_| DISK)?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
            read += n as u64;
            advance(meter::HASH + (read.saturating_mul(2) / size).min(1) as usize);
        }
        advance(99);
        input.sync_all().map_err(|_| DISK)?;
        drop(input);
        let tmp = tempfile::TempPath::try_from_path(file).map_err(|_| DISK)?;
        token.begin_publish().map_err(|_| CANCEL)?;
        checkpoint(hash.finalize().into())?;
        tmp.persist_noclobber(dest).map_err(|e| {
            if e.error.kind() == std::io::ErrorKind::AlreadyExists {
                EXISTS
            } else {
                DISK
            }
        })?;
        advance(100);
        Ok(dest.to_owned())
    }
}
