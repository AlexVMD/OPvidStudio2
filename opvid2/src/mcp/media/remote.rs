//! Only canonical, direct HTTPS permalinks can reach the MCP queue. Match
//! the original bytes before URL parsing can normalize hostnames or dot paths.
use super::*;
use crate::download::{Access, Catalog, Link, OUTPUTS, Request, Selection, Stream};

const BAD: &str = "Нужна прямая HTTPS-ссылка на одно видео с поддерживаемой площадки. Удалите параметры и фрагмент ссылки.";

struct Source {
    kind: &'static str,
    url: String,
}

fn number(s: &str) -> bool {
    !s.starts_with('0') && s.bytes().all(|b| b.is_ascii_digit()) && s.parse::<u64>().is_ok()
}

fn handle(s: &str, max: usize, dot: bool) -> bool {
    !s.is_empty()
        && s.len() <= max
        && !s.starts_with('.')
        && !s.ends_with('.')
        && !s.contains("..")
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || (dot && b == b'.'))
}

fn slug(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn vk_id(s: &str) -> bool {
    let Some(id) = s.strip_prefix("video").or_else(|| s.strip_prefix("clip")) else {
        return false;
    };
    id.split_once('_')
        .is_some_and(|(owner, id)| number(owner.strip_prefix('-').unwrap_or(owner)) && number(id))
}

impl Source {
    fn parse(s: &str) -> Result<Self> {
        if s.len() > 1024 || !s.is_ascii() {
            return Err(BAD);
        }
        let (host, path) = s
            .strip_prefix("https://")
            .and_then(|s| s.split_once('/'))
            .ok_or(BAD)?;
        if matches!(
            host,
            "youtube.com" | "www.youtube.com" | "m.youtube.com" | "youtu.be"
        ) {
            return Ok(Self {
                kind: "youtube",
                url: youtube::canonical(s)?,
            });
        }
        let parts: Vec<_> = path.strip_suffix('/').unwrap_or(path).split('/').collect();
        let (kind, url) = match (host, parts.as_slice()) {
            ("vk.com" | "www.vk.com" | "vkvideo.ru" | "www.vkvideo.ru", [id]) if vk_id(id) => (
                "vk",
                format!("https://{}/{id}", host.strip_prefix("www.").unwrap_or(host)),
            ),
            ("instagram.com" | "www.instagram.com", [section @ ("reel" | "p"), id]) if slug(id) => {
                (
                    "instagram",
                    format!("https://www.instagram.com/{section}/{id}/"),
                )
            }
            ("tiktok.com" | "www.tiktok.com", [user, "video", id])
                if number(id) && user.strip_prefix('@').is_some_and(|s| handle(s, 24, true)) =>
            {
                (
                    "tiktok",
                    format!("https://www.tiktok.com/{user}/video/{id}"),
                )
            }
            ("x.com" | "www.x.com" | "twitter.com" | "www.twitter.com", [user, "status", id])
                if handle(user, 15, false) && number(id) =>
            {
                ("x", format!("https://x.com/{user}/status/{id}"))
            }
            (
                "x.com" | "www.x.com" | "twitter.com" | "www.twitter.com",
                ["i", "web", "status", id],
            ) if number(id) => ("x", format!("https://x.com/i/web/status/{id}")),
            ("rutube.ru" | "www.rutube.ru", ["video", id])
                if id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()) =>
            {
                (
                    "rutube",
                    format!("https://rutube.ru/video/{}/", id.to_ascii_lowercase()),
                )
            }
            ("ok.ru" | "www.ok.ru", ["video", id]) if number(id) => {
                ("ok", format!("https://ok.ru/video/{id}"))
            }
            ("facebook.com" | "www.facebook.com", [user, "videos", id])
                if handle(user, 64, true) && number(id) =>
            {
                (
                    "facebook",
                    format!("https://www.facebook.com/{user}/videos/{id}/"),
                )
            }
            ("clips.twitch.tv", [id]) if slug(id) && *id != "embed" => {
                ("twitch", format!("https://clips.twitch.tv/{id}"))
            }
            ("twitch.tv" | "www.twitch.tv", [user, "clip", id])
                if handle(user, 25, false) && slug(id) && *id != "embed" =>
            {
                ("twitch", format!("https://clips.twitch.tv/{id}"))
            }
            ("dailymotion.com" | "www.dailymotion.com", ["video", id])
                if id.starts_with('x')
                    && id.len() > 1
                    && id.len() <= 32
                    && id.bytes().all(|b| b.is_ascii_alphanumeric()) =>
            {
                (
                    "dailymotion",
                    format!("https://www.dailymotion.com/video/{id}"),
                )
            }
            _ => return Err(BAD),
        };
        Ok(Self { kind, url })
    }

    fn access(&self, g: &Grants, prefs: &Preferences) -> Access {
        if self.kind == "youtube" && g.youtube_access && g.download && g.studio.is_some() {
            prefs.access.clone()
        } else {
            Access::default()
        }
    }
}

pub(super) fn canonical(s: &str) -> Result<String> {
    Ok(Source::parse(s)?.url)
}

fn catalog(
    args: &Value,
    g: &Grants,
    prefs: &Preferences,
    token: &Control,
) -> Result<(&'static str, Arc<Catalog>)> {
    if !g.network || args.get("input").is_some() {
        return Err(DENIED);
    }
    let source = Source::parse(text(args, "url")?)?;
    let link = Link::parse(&source.url)?;
    if link.is_youtube() != (source.kind == "youtube") {
        return Err(BAD);
    }
    let catalog = link.inspect(source.access(g, prefs), token).map_err(|_| {
        if token.cancelled() {
            "Проверка видео отменена."
        } else if source.kind == "youtube" {
            "Не удалось проверить доступность видео. Проверьте доступ YouTube в OPvid."
        } else {
            "Не удалось открыть ролик. Нужна одна завершённая запись, доступная без входа. Проверьте ссылку и версию yt-dlp."
        }
    })?;
    Ok((source.kind, catalog))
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
    let (kind, c) = catalog(args, g, prefs, token)?;
    Ok(metadata(kind, c))
}

fn metadata(kind: &str, c: Arc<Catalog>) -> Value {
    let stream = |s: &Stream, video: bool| {
        let ext = match s.extension() {
            v @ ("mp4" | "webm" | "m4a" | "mkv" | "opus" | "mp3" | "aac" | "ogg" | "flac"
            | "wav") => v,
            _ => "other",
        };
        json!({"id":s.id(),"language":code(s.language_code()),"extension":ext,
            "height":s.height(),"embedded_audio":video && s.has_audio()})
    };
    let mut result = json!({"kind":kind,"duration_ms":c.duration.saturating_mul(1000),
        "video":c.video.iter().take(128).map(|s|stream(s,true)).collect::<Vec<_>>(),
        "audio":c.audio.iter().take(128).map(|s|stream(s,false)).collect::<Vec<_>>(),
        "captions":c.subs.iter().take(128).map(|s|json!({"code":s.code(),"automatic":s.automatic()})).collect::<Vec<_>>(),
        "cover":c.cover});
    if let Some(req) = Selection::recommended(c).request()
        && req.output() == OUTPUTS[0]
    {
        result["default_video_extension"] = json!(req.extension());
    }
    result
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
    let (_, c) = catalog(args, g, prefs, token)?;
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

    fn granted() -> Grants {
        Grants {
            inspect: true,
            network: true,
            download: true,
            youtube_access: true,
            studio: Some(Default::default()),
            ..Default::default()
        }
    }

    #[test]
    fn public_permalinks_round_trip_through_jobs_without_youtube_access() {
        let grants = granted();
        let mut prefs = Preferences::default();
        prefs.access.mode = crate::download::MODES[3];
        prefs.access.file = Some("private.txt".into());
        let definition = specs::list(&grants)
            .into_iter()
            .find(|s| s.name == "inspect_source")
            .unwrap()
            .definition();
        let kinds = definition["outputSchema"]["properties"]["kind"]["enum"]
            .as_array()
            .unwrap();
        let fixture = Catalog::fixture(
            br#"{"id":"clip","title":"private title","duration":5,"formats":[{"format_id":"v","height":720,"vcodec":"avc1","acodec":"aac","ext":"mp4"}]}"#,
        );
        for (url, kind) in [
            ("https://vk.com/video-123_456", "vk"),
            ("https://vkvideo.ru/clip-123_456", "vk"),
            ("https://vkvideo.ru/video123_456", "vk"),
            ("https://vk.com/clip123_456", "vk"),
            ("https://instagram.com/reel/Abc_987-x/", "instagram"),
            ("https://www.instagram.com/p/Test_113/", "instagram"),
            ("https://www.tiktok.com/@my.name/video/1234567890", "tiktok"),
            ("https://twitter.com/user_1/status/123", "x"),
            ("https://x.com/i/web/status/123", "x"),
            (
                "https://rutube.ru/video/0123456789abcdef0123456789abcdef/",
                "rutube",
            ),
            ("https://ok.ru/video/124", "ok"),
            ("https://www.facebook.com/user.name/videos/123/", "facebook"),
            ("https://clips.twitch.tv/TwitchSlug-Abc_123", "twitch"),
            (
                "https://www.twitch.tv/user_name/clip/TwitchSlug-Abc_123",
                "twitch",
            ),
            ("https://www.dailymotion.com/video/x8example", "dailymotion"),
        ] {
            let saved = canonical_url(url).unwrap();
            let source = Source::parse(&saved).unwrap();
            assert_eq!(source.url, saved);
            assert_eq!(source.kind, kind);
            assert!(kinds.contains(&json!(kind)));
            let report = metadata(source.kind, fixture.clone());
            assert_eq!(report["kind"], kind);
            assert_eq!(report["video"][0]["embedded_audio"], true);
            assert!(!report.to_string().contains("private title"));
            assert!(!Link::parse(&saved).unwrap().is_youtube());
            assert_eq!(source.access(&grants, &prefs), Access::default());
        }
        assert_eq!(
            canonical_url("https://twitter.com/name/status/123/").unwrap(),
            "https://x.com/name/status/123"
        );
        assert_eq!(
            canonical_url("https://www.twitch.tv/user/clip/ExampleClip").unwrap(),
            "https://clips.twitch.tv/ExampleClip"
        );
    }

    #[test]
    fn youtube_access_still_needs_owner_download_and_studio_grants() {
        let mut prefs = Preferences::default();
        prefs.access.mode = crate::download::MODES[2];
        let source = Source::parse("https://youtu.be/Abcd_1234-x?t=10").unwrap();
        assert_eq!(source.kind, "youtube");
        assert_eq!(source.url, "https://www.youtube.com/watch?v=Abcd_1234-x");
        for mask in 0..8 {
            let grants = Grants {
                youtube_access: mask & 1 != 0,
                download: mask & 2 != 0,
                studio: (mask & 4 != 0).then(Default::default),
                ..granted()
            };
            assert_eq!(source.access(&grants, &prefs) == prefs.access, mask == 7);
        }
    }

    #[test]
    fn private_and_indirect_urls_do_not_enter_the_queue() {
        for url in [
            "http://vk.com/video-123_456",
            "https://vk.com.evil.example/video-123_456",
            "https://user@vk.com/video-123_456",
            "https://vk.com:443/video-123_456",
            "https://vk.com/video-123_456?list=abc",
            "https://vk.com/video-123_456#fragment",
            "https://vk.com/video-123_456//",
            "https://vk.com/video-123_456%2Fother",
            "https://vkvideo.ru/video-123",
            "https://instagram.com/stories/user/123",
            "https://instagram.com/reel/foo/?url=https://example.org",
            "https://instagram.com/p/foo%3Fkey%3Dprivate",
            "https://www.tiktok.com/@../video/123",
            "https://vm.tiktok.com/abc",
            "https://x.com/../status/123",
            "https://x.com/user/status/123/video/1",
            "https://x.com/user/status/123\n",
            "https://rutube.ru/video/abc",
            "https://ok.ru/video/-42",
            "https://www.facebook.com/watch/?v=123",
            "https://facebook.com/./videos/123",
            "https://clips.twitch.tv/embed?clip=secret",
            "https://www.twitch.tv/videos/123",
            "https://dailymotion.com/video/https://example.org",
            "https://example.org/video/123",
            "https://127.0.0.1/video/123",
        ] {
            assert!(canonical_url(url).is_err(), "{url}");
        }
        let args = json!({"url":"https://vk.com/video-123_456"});
        let denied = Grants {
            network: false,
            ..granted()
        };
        let prefs = Preferences::default();
        let control = Control::default();
        assert_eq!(
            catalog(&args, &denied, &prefs, &control).unwrap_err(),
            DENIED
        );
        let read_only = Grants {
            download: false,
            ..granted()
        };
        assert_eq!(
            request(
                &args,
                &read_only,
                Path::new("test.mp4"),
                false,
                &prefs,
                &control
            )
            .err(),
            Some(DENIED)
        );
    }
}
