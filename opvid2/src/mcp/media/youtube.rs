use super::*;
use crate::download::{Access, Catalog, Link, OUTPUTS, Request, Selection, Stream};

pub(super) fn canonical(s: &str) -> Result<String> {
    const BAD: &str = "Нужна HTTPS-ссылка YouTube на одно видео.";
    let id = [
        "https://www.youtube.com/watch?v=",
        "https://youtube.com/watch?v=",
        "https://m.youtube.com/watch?v=",
        "https://www.youtube.com/live/",
        "https://youtu.be/",
        "https://www.youtube.com/shorts/",
    ]
    .iter()
    .find_map(|prefix| s.strip_prefix(*prefix))
    .ok_or(BAD)?;
    let (id, params) = id.split_at_checked(11).ok_or(BAD)?;
    if !params.is_empty() {
        let separator = if s.contains("/watch?v=") { '&' } else { '?' };
        for part in params.strip_prefix(separator).ok_or(BAD)?.split('&') {
            let (key, value) = part.split_once('=').ok_or(BAD)?;
            if !matches!(key, "si" | "t" | "start" | "feature" | "pp")
                || value.is_empty()
                || !value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'=' | b'%'))
            {
                return Err(BAD);
            }
        }
    }
    if id.len() != 11
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return Err(BAD);
    }
    Ok(format!("https://www.youtube.com/watch?v={id}"))
}
pub(super) fn youtube_link(s: &str) -> Result<Link> {
    Link::parse(&canonical(s)?)
}

fn catalog(args: &Value, g: &Grants, prefs: &Preferences, token: &Control) -> Result<Arc<Catalog>> {
    if !g.network || args.get("input").is_some() {
        return Err(DENIED);
    }
    youtube_link(text(args, "url")?)?
        .inspect(
            if g.youtube_access && g.download && g.studio.is_some() {
                prefs.access.clone()
            } else {
                Access::default()
            },
            token,
        )
        .map_err(|_| "Не удалось проверить доступность видео. Проверьте доступ YouTube в OPvid.")
}
pub(super) fn inspect(
    args: &Value,
    g: &Grants,
    prefs: &Preferences,
    token: &Control,
) -> Result<Value> {
    if args.get("charset").is_some() {
        return Err(INVALID);
    }
    let c = catalog(args, g, prefs, token)?;
    let stream = |s: &Stream, video: bool| {
        let ext = match s.extension() {
            v @ ("mp4" | "webm" | "m4a" | "mkv" | "opus" | "mp3" | "aac" | "ogg" | "flac"
            | "wav") => v,
            _ => "other",
        };
        json!({"id":s.id(),"language":code(s.language_code()),"extension":ext,
            "height":s.height(),"embedded_audio":video && s.has_audio()})
    };
    let mut result = json!({"kind":"youtube","duration_ms":c.duration.saturating_mul(1000),
        "video":c.video.iter().take(128).map(|s|stream(s,true)).collect::<Vec<_>>(),
        "audio":c.audio.iter().take(128).map(|s|stream(s,false)).collect::<Vec<_>>(),
        "captions":c.subs.iter().take(128).map(|s|json!({"code":s.code(),"automatic":s.automatic()})).collect::<Vec<_>>(),
        "cover":c.cover});
    if let Some(req) = Selection::recommended(c).request()
        && req.output() == OUTPUTS[0]
    {
        result["default_video_extension"] = json!(req.extension());
    }
    Ok(result)
}

pub(super) fn request(
    args: &Value,
    g: &Grants,
    output: &Path,
    pipeline: bool,
    prefs: &Preferences,
    token: &Control,
) -> Result<Arc<Request>> {
    if !g.network || !g.download {
        return Err(DENIED);
    }
    let ext = extension(output)?;
    let mode = match args["kind"].as_str().unwrap_or("video") {
        "video" => OUTPUTS[0],
        "audio" => OUTPUTS[2],
        "silent" if !pipeline => OUTPUTS[1],
        "subtitles" if !pipeline => OUTPUTS[3],
        "cover" if !pipeline => OUTPUTS[4],
        _ => return Err(INVALID),
    };
    if (args.get("audio_id").is_some() && mode != OUTPUTS[0] && mode != OUTPUTS[2])
        || (args.get("video_id").is_some() && !OUTPUTS[..2].contains(&mode))
        || ((args.get("caption_code").is_some() || args.get("automatic").is_some())
            && mode != OUTPUTS[3])
        || (mode == OUTPUTS[2] && !crate::download::AUDIO.contains(&ext.as_str()))
        || (mode == OUTPUTS[3] && !matches!(ext.as_str(), "srt" | "vtt"))
        || (mode == OUTPUTS[4] && ext != "jpg")
        || (OUTPUTS[..2].contains(&mode) && !matches!(ext.as_str(), "mp4" | "mkv"))
    {
        return Err(INVALID);
    }
    let c = catalog(args, g, prefs, token)?;
    let editing = mode == OUTPUTS[0]
        && ext == "mp4"
        && args.get("mode").is_none()
        && args.get("container").is_none();
    let automatic = editing && args.get("video_id").is_none() && args.get("audio_id").is_none();
    let mut sel = if automatic {
        Selection::recommended(c.clone())
    } else {
        Selection::new(c.clone())
    };
    sel.choose(mode)?;
    const TRACK: &str = "Выбранный поток недоступен.";
    if let Some(id) = args["video_id"].as_str() {
        let v = c.video.iter().find(|v| v.id() == id).ok_or(TRACK)?;
        sel.select_video(v.clone())?;
    }
    if let Some(id) = args["audio_id"].as_str() {
        let track = sel
            .choices()
            .into_iter()
            .find(|v| v.id() == id)
            .ok_or(TRACK)?;
        sel.audio = vec![track];
    } else if mode == OUTPUTS[0] && sel.audio.is_empty() {
        let first = sel.choices().into_iter().next().ok_or(TRACK)?;
        sel.audio.push(first);
    }
    if mode == OUTPUTS[3] {
        let sub = c
            .subs
            .iter()
            .find(|s| {
                args["caption_code"].as_str().is_none_or(|v| v == s.code())
                    && args["automatic"]
                        .as_bool()
                        .is_none_or(|v| v == s.automatic())
            })
            .ok_or(TRACK)?;
        sel.select_caption(sub.clone())?;
    }
    if mode == OUTPUTS[3] || mode == OUTPUTS[2] {
        sel.set_extension(&ext)?;
    }
    let req = sel
        .request_with(editing, editing && args.get("audio_id").is_none())
        .ok_or(TRACK)?;
    if req.extension() != ext {
        return Err("Расширение output не соответствует контейнеру выбранных потоков.");
    }
    Ok(req)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_canonical_youtube_video_ids_reach_the_inspector() {
        assert!(
            youtube_link("https://youtu.be/Abcd_1234-x")
                .unwrap()
                .is_youtube()
        );
        for shared in [
            "https://youtu.be/Abcd_1234-x?si=test&t=12",
            "https://www.youtube.com/watch?v=Abcd_1234-x&t=20s",
        ] {
            assert_eq!(
                canonical(shared).unwrap(),
                "https://www.youtube.com/watch?v=Abcd_1234-x"
            );
        }
        for invalid in [
            "http://youtu.be/Abcd_1234-x",
            "https://youtu.be/Abcd_1234-x#id",
            "https://youtu.be/Abcd_1234-x?si=x&v=aaaaaaaaaaa",
            "https://www.youtube.com/watch?v=Abcd_1234-x&list=x",
            "https://www.youtube.com/watch?v=Abcd_1234-%",
            "https://youtube.com.example.org/watch?v=Abcd_1234-x",
            "https://test@youtu.be/Abcd_1234-x",
            "https://localhost/Abcd_1234-x",
        ] {
            assert!(youtube_link(invalid).is_err());
        }
    }
}
