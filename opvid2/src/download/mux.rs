//! Assemble the editing MP4 in the download staging directory. Actual codecs
//! come from the downloaded files, not yt-dlp extensions or format IDs.
use super::{
    Request, Result, field,
    runner::{FFMPEG, run},
};
use crate::{convert, speech::utility};
use opvid2::export::Control;
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    process::Command,
};

const INPUT: &str = "Не удалось прочитать выбранные потоки. Проверьте качество и звуковую дорожку.";
const OUTPUT: &str =
    "Проверка MP4 не пройдена. Дорожка отсутствует, повреждена или обрывается раньше времени.";
const MUX: &str =
    "Не удалось собрать MP4 для монтажа. Проверьте выбранные дорожки и свободное место.";

fn probe(path: &Path, token: &Control) -> Result<Value> {
    let mut cmd = Command::new(utility("ffprobe.exe").ok_or(FFMPEG)?);
    cmd.args(["-v","error","-protocol_whitelist","file","-show_entries",
        "format=format_name,duration,start_time:stream=codec_type,codec_name,width,height,pix_fmt,channels,duration,nb_frames,start_time:stream_tags=language:stream_disposition=attached_pic",
        "-of","json","-i"]).arg(path);
    let data = run(cmd, token, 120, INPUT, &|_| {})?;
    serde_json::from_slice(&data).map_err(|_| INPUT)
}

fn seconds(v: &Value) -> Option<f64> {
    v.as_str()?.parse::<f64>().ok().filter(|n| n.is_finite())
}

fn track<'a>(info: &'a Value, kind: &str) -> Result<&'a Value> {
    info["streams"]
        .as_array()
        .and_then(|list| list.iter().find(|s| s["codec_type"] == kind))
        .ok_or(INPUT)
}

fn lang<'a>(source: &'a Value, selected: &'a str) -> Result<&'a str> {
    let tag = source["tags"]["language"].as_str().unwrap_or("");
    if let (Some(actual), Some(chosen)) = (
        crate::speech::spoken_language(tag),
        crate::speech::spoken_language(selected.split('-').next().unwrap_or_default()),
    ) && actual != chosen
    {
        return Err("Язык скачанного звука не совпадает с выбранной озвучкой.");
    }
    Ok([selected, tag]
        .into_iter()
        .filter_map(|s| convert::mp4_language(s.split('-').next()?))
        .find(|s| *s != "und")
        .unwrap_or("und"))
}

struct Expected {
    video: String,
    width: u64,
    height: u64,
    duration: Option<f64>,
    audio: Vec<(u64, String)>,
}

impl Expected {
    fn verify(&self, result: &Value) -> Result<()> {
        let streams = result["streams"].as_array().ok_or(OUTPUT)?;
        if !result["format"]["format_name"]
            .as_str()
            .is_some_and(|v| v.split(',').any(|s| s == "mp4"))
            || streams.len() != self.audio.len() + 1
        {
            return Err(OUTPUT);
        }
        let video = &streams[0];
        let duration = seconds(&video["duration"])
            .filter(|v| *v > 0.)
            .ok_or(OUTPUT)?;
        if video["codec_type"] != "video"
            || video["codec_name"] != self.video
            || video["width"] != self.width
            || video["height"] != self.height
            || self.duration.is_some_and(|d| (duration - d).abs() > 2.0)
        {
            return Err(OUTPUT);
        }
        for (audio, (channels, language)) in streams[1..].iter().zip(&self.audio) {
            let length = seconds(&audio["duration"])
                .filter(|n| *n > 0.)
                .ok_or(OUTPUT)?;
            let offset = seconds(&audio["start_time"]).unwrap_or_default()
                - seconds(&video["start_time"]).unwrap_or_default();
            if audio["codec_type"] != "audio"
                || audio["codec_name"] != "aac"
                || audio["channels"] != *channels
                || (language != "und" && audio["tags"]["language"] != *language)
                || (length - duration).abs() > 2.0
                || offset.abs() > 1.0
            {
                return Err(OUTPUT);
            }
        }
        Ok(())
    }
}

/// Reads every packet and decodes every soundtrack. Avoid an expensive second
/// full-resolution video decode when the picture is passed through unchanged.
pub(crate) fn check_audio(file: &Path, token: &Control) -> Result<()> {
    check_audio_progress(file, token, 0., &|_| {})
}
fn check_audio_progress(
    file: &Path,
    token: &Control,
    duration: f64,
    progress: &impl Fn(usize),
) -> Result<()> {
    let mut check = Command::new(utility("ffmpeg.exe").ok_or(FFMPEG)?);
    check
        .args([
            "-nostdin",
            "-v",
            "error",
            "-xerror",
            "-protocol_whitelist",
            "file",
            "-i",
        ])
        .arg(file)
        .args([
            "-map",
            "0:v:0",
            "-map",
            "0:a",
            "-c:v",
            "copy",
            "-c:a",
            "pcm_s16le",
            "-f",
            "null",
            "-",
        ]);
    check.args(["-progress", "pipe:1", "-nostats"]);
    run(check, token, 21600, OUTPUT, |line| {
        if let Some(p) =
            super::meter::timestamp(&line, duration, super::meter::CHECK, super::meter::HASH - 1)
        {
            progress(p);
        }
    })?;
    Ok(())
}

pub(super) fn assemble(
    req: &Request,
    files: &[PathBuf],
    dir: &Path,
    token: &Control,
    progress: &impl Fn(usize),
) -> Result<PathBuf> {
    let streams = req.streams();
    if streams.len() != files.len()
        || files.is_empty()
        || req.audio.is_empty()
        || req.video.is_none()
    {
        return Err(INPUT);
    }
    let inputs = files
        .iter()
        .map(|p| probe(p, token))
        .collect::<Result<Vec<_>>>()?;
    let v = track(&inputs[0], "video")?;
    let codec = field(v, "codec_name");
    let copy = convert::copy_mp4_video(&codec, &field(v, "pix_fmt"));
    let mut expected = Expected {
        video: if copy { codec } else { "h264".into() },
        width: v["width"].as_u64().ok_or(INPUT)?,
        height: v["height"].as_u64().ok_or(INPUT)?,
        duration: seconds(&v["duration"])
            .or_else(|| seconds(&inputs[0]["format"]["duration"]))
            .filter(|n| *n > 0.),
        audio: vec![],
    };
    if v["disposition"]["attached_pic"] == 1
        || (!copy && (!expected.width.is_multiple_of(2) || !expected.height.is_multiple_of(2)))
    {
        return Err(INPUT);
    }
    let mut cmd = Command::new(utility("ffmpeg.exe").ok_or(FFMPEG)?);
    cmd.args(["-nostdin", "-hide_banner", "-v", "error", "-xerror", "-n"]);
    // Retain encoder delay for normal zero-based streams. Some HLS streams
    // have unrelated absolute timestamps and need FFmpeg's normalization.
    if inputs
        .iter()
        .all(|i| seconds(&i["format"]["start_time"]).is_some_and(|v| v.abs() < 0.1))
    {
        cmd.arg("-copyts");
    }
    for file in files {
        cmd.args(["-noautorotate", "-protocol_whitelist", "file", "-i"])
            .arg(file);
    }
    cmd.args(["-map", "0:v:0"]);
    if copy {
        cmd.args(["-c:v", "copy"]);
    } else {
        cmd.args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-crf", "18"]);
    }
    for (index, a) in req.audio.iter().enumerate() {
        let i = streams.iter().position(|s| s.id == a.id).ok_or(INPUT)?;
        let source = track(&inputs[i], "audio")?;
        let channels = source["channels"]
            .as_u64()
            .filter(|n| *n > 0)
            .ok_or(INPUT)?;
        let language = lang(source, &a.lang)?;
        expected.audio.push((channels, language.to_owned()));
        cmd.args(["-map", &format!("{i}:a:0"), &format!("-c:a:{index}")]);
        if source["codec_name"] == "aac" {
            cmd.arg("copy");
        } else {
            cmd.arg("aac")
                .arg(format!("-b:a:{index}"))
                .arg(convert::aac_rate(channels));
        }
        cmd.arg(format!("-metadata:s:a:{index}"))
            .arg(format!("language={language}"));
        cmd.arg(format!("-disposition:a:{index}"))
            .arg(if index == 0 { "default" } else { "0" });
    }
    let output = dir.join("ready.mp4");
    cmd.args([
        "-map_metadata:g",
        "-1",
        "-map_chapters",
        "-1",
        "-movflags",
        "+faststart",
    ])
    .arg(&output);
    let duration = expected.duration.unwrap_or(req.catalog.duration as f64);
    // With -copyts, out_time_us can stay negative even when all frames were muxed.
    let frames = seconds(&v["nb_frames"]).filter(|count| *count > 0.);
    cmd.args(["-progress", "pipe:1", "-nostats"]);
    run(cmd, token, 86400, MUX, |line| {
        if let Some(p) = super::meter::frame(&line, frames).or_else(|| {
            super::meter::timestamp(&line, duration, super::meter::MUX, super::meter::CHECK - 1)
        }) {
            progress(p);
        }
    })?;
    progress(super::meter::CHECK);
    expected.verify(&probe(&output, token)?)?;
    check_audio_progress(&output, token, duration, progress)?;
    Ok(output)
}

#[cfg(test)]
mod tests;
