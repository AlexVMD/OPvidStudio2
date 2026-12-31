//! Only public URLs and opaque format IDs cross the presentation boundary.
#[cfg(test)]
mod headless;
mod meter;
pub(crate) mod mux;
mod quality;
pub(crate) mod runner;
mod selection;
#[cfg(test)]
#[path = "download/tests/server.rs"]
mod server;
#[cfg(all(test, feature = "desktop"))]
mod tests;
mod transfer;
#[cfg(feature = "desktop")]
mod ui;
use opvid2::export::Control;
pub use selection::Selection;
use serde_json::Value;
use std::{
    fmt,
    path::{Path, PathBuf},
    sync::Arc,
};
pub use transfer::{progress, stage};
#[cfg(feature = "desktop")]
pub(crate) use ui::{
    Event, Youtube, account_error, decode_cover, fetch_cover, has_firefox, modified, reveal,
};
use url::Url;

type Result<T> = std::result::Result<T, &'static str>;
const BAD_URL: &str = "Вставьте ссылку на один ролик с адресом https:// или http://.";
const STALE: &str = "Состав потоков изменился. Проверьте ссылку и выберите дорожки заново.";
const INVALID: &str = "Источник не вернул доступных потоков. Проверьте ссылку и доступ.";
const CANCEL: &str = "Загрузка отменена.";
const LOGIN: &str = "Источник требует входа. Проверьте доступ к YouTube в настройках.";
pub const BROWSERS: [&str; 4] = ["Chrome", "Edge", "Firefox", "Brave"];
pub const MODES: [&str; 4] = ["Без cookies", "Автоматически", "Браузер", "Файл cookies"];
pub const OUTPUTS: [&str; 5] = [
    "Видео со звуком",
    "Видео без звука",
    "Только аудио",
    "Субтитры",
    "Обложка",
];
pub const AUDIO: [&str; 7] = ["mp3", "m4a", "opus", "aac", "ogg", "flac", "wav"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Access {
    pub mode: &'static str,
    pub browser: &'static str,
    pub file: Option<PathBuf>,
}
impl Default for Access {
    fn default() -> Self {
        Self {
            mode: MODES[0],
            browser: BROWSERS[0],
            file: None,
        }
    }
}
/// Parsed source address. The original URL may contain a private signature.
#[derive(Clone)]
pub struct Link {
    url: Url,
    youtube: bool,
}
impl fmt::Debug for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Link")
            .field("youtube", &self.youtube)
            .finish_non_exhaustive()
    }
}
impl Link {
    pub fn is_youtube(&self) -> bool {
        self.youtube
    }

    /// Blocking inspection. Access settings apply only to recognized YouTube links.
    pub fn inspect(self, access: Access, token: &Control) -> Result<Arc<Catalog>> {
        runner::inspect(self, access, token).map(Arc::new)
    }
    pub fn parse(input: &str) -> Result<Self> {
        let s = input.trim();
        if s.len() > 8192
            || s.contains(['\\', '\r', '\n', '\t', ' '])
            || !s.to_ascii_lowercase().starts_with("https://")
                && !s.to_ascii_lowercase().starts_with("http://")
        {
            return Err(BAD_URL);
        }
        let mut url = Url::parse(s).map_err(|_| BAD_URL)?;
        if !url.username().is_empty() || url.password().is_some() {
            return Err(BAD_URL);
        }
        let host = url.host_str().ok_or(BAD_URL)?;
        let youtube = matches!(
            host,
            "youtube.com"
                | "www.youtube.com"
                | "youtu.be"
                | "m.youtube.com"
                | "music.youtube.com"
                | "www.youtube-nocookie.com"
        );
        if youtube {
            let path = url.path().trim_matches('/');
            let id = if host == "youtu.be" {
                path.to_owned()
            } else if path == "watch" {
                url.query_pairs()
                    .find(|(k, _)| k == "v")
                    .map(|(_, v)| v.into_owned())
                    .ok_or(BAD_URL)?
            } else {
                let (kind, id) = path.split_once('/').ok_or(BAD_URL)?;
                if !matches!(kind, "embed" | "live" | "shorts") {
                    return Err(BAD_URL);
                }
                id.to_owned()
            };
            if id.len() != 11 || !safe_id(&id) {
                return Err(BAD_URL);
            }
            url = Url::parse(&format!("https://www.youtube.com/watch?v={id}"))
                .map_err(|_| BAD_URL)?;
        }
        url.set_fragment(None);
        Ok(Self { url, youtube })
    }
}
fn safe_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 96
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}
fn field(v: &Value, k: &str) -> String {
    v[k].as_str()
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control())
        .take(200)
        .collect()
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stream {
    id: String,
    lang: String,
    note: String,
    height: u64,
    encoded_size: Option<(u64, u64)>,
    video: bool,
    audio: bool,
    ext: String,
    metrics: quality::Metrics,
    bytes: Option<u64>,
}
impl Stream {
    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn language_code(&self) -> &str {
        &self.lang
    }
    pub fn extension(&self) -> &str {
        &self.ext
    }
    pub fn height(&self) -> u64 {
        self.height
    }
    pub fn has_audio(&self) -> bool {
        self.audio
    }
    fn parse(v: &Value) -> Option<Self> {
        let id = field(v, "format_id");
        if !safe_id(&id) || v["has_drm"] == true || v["protocol"] == "mhtml" {
            return None;
        }
        let ext = field(v, "ext");
        let vc = field(v, "vcodec");
        let ac = field(v, "acodec");
        let video = vc != "none" && !AUDIO.contains(&ext.as_str());
        let audio = ac != "none";
        if !video && !audio {
            return None;
        }
        Some(Self {
            id,
            ext,
            video,
            audio,
            lang: field(v, "language"),
            note: field(v, "format_note"),
            height: v["height"].as_u64().unwrap_or(0),
            encoded_size: None,
            metrics: quality::Metrics::parse(v),
            bytes: ["filesize", "filesize_approx"]
                .iter()
                .find_map(|key| v[*key].as_u64().filter(|size| *size > 0)),
        })
    }
    // TikTok sometimes reports the source canvas (576x1024) for a 540p
    // rendition. Keep the original metadata for yt-dlp's before_dl check.
    fn tiktok_size(&mut self, format: &Value) {
        let Some(width) = format["width"].as_u64().filter(|w| (1..=16384).contains(w)) else {
            return;
        };
        let height = self.height;
        if !(1..=16384).contains(&height) {
            return;
        }
        let Some(short) = self
            .id
            .split('_')
            .nth(1)
            .and_then(|s| s.strip_suffix('p'))
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|s| (144..width.min(height)).contains(s))
        else {
            return;
        };
        let scale = |n| (n * short + width.min(height) / 2) / width.min(height);
        self.encoded_size = Some((scale(width), scale(height)));
        self.metrics.resolution = short;
    }
    fn matches_dimensions(&self, stream: &Value) -> bool {
        self.height == 0
            || stream["height"] == self.height
            || self
                .encoded_size
                .is_some_and(|(w, h)| stream["width"] == w && stream["height"] == h)
    }
    fn matches(&self, v: &Value) -> bool {
        self.id == v["format_id"]
            && self.lang == field(v, "language")
            && self.note == field(v, "format_note")
            && self.height == v["height"].as_u64().unwrap_or(0)
    }
}
impl fmt::Display for Stream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.video {
            f.write_str(&self.resolution_label())
        } else {
            f.write_str(&self.display_audio_label())
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Caption {
    code: String,
    auto: bool,
}
impl Caption {
    pub fn code(&self) -> &str {
        &self.code
    }
    pub fn automatic(&self) -> bool {
        self.auto
    }
    pub fn language(&self) -> Option<&'static str> {
        crate::speech::spoken_language(self.code.split('-').next()?)
    }
}
impl fmt::Display for Caption {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&caption_name(&self.code, self.auto))
    }
}
/// "Русский, авторские".
pub fn caption_name(code: &str, auto: bool) -> String {
    caption_label(code, auto, crate::i18n::tr)
}
fn caption_label(code: &str, auto: bool, tr: fn(&'static str) -> String) -> String {
    let name = quality::language(code, tr);
    let kind = if auto {
        "автоматические"
    } else {
        "авторские"
    };
    format!("{name}, {}", tr(kind))
}
/// A recorded job label without its kind and stream numbers: "MP4, 1080p".
pub fn note(label: &str) -> String {
    label
        .split('·')
        .skip(1)
        .map(str::trim)
        .filter(|v| !v.is_empty() && !v.starts_with('#'))
        .collect::<Vec<_>>()
        .join(", ")
}
pub struct Catalog {
    link: Link,
    pub access: Access,
    // The same catalog is shared with the running transfer. Browser access
    // may become unavailable after inspection but before the download starts.
    pub(crate) fallback: std::sync::OnceLock<&'static str>,
    id: String,
    pub title: String,
    pub author: String,
    pub duration: u64,
    pub video: Vec<Stream>,
    pub audio: Vec<Stream>,
    pub subs: Vec<Caption>,
    pub cover: bool,
}
impl fmt::Debug for Catalog {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Catalog")
            .field("video", &self.video.len())
            .field("audio", &self.audio.len())
            .field("subs", &self.subs.len())
            .field("cover", &self.cover)
            .finish_non_exhaustive()
    }
}
impl Catalog {
    #[cfg(test)]
    pub(crate) fn fixture(data: &[u8]) -> Arc<Self> {
        let link = Link::parse("https://example.org/clip").unwrap();
        Arc::new(Self::parse(link, Access::default(), data).unwrap())
    }
    fn parse(link: Link, access: Access, data: &[u8]) -> Result<Self> {
        let v: Value = serde_json::from_slice(data).map_err(|_| INVALID)?;
        if v["is_live"] == true
            || v["entries"].is_array()
            || matches!(v["_type"].as_str(), Some("playlist" | "multi_video"))
        {
            return Err("Нужна ссылка на одну завершённую запись.");
        }
        let id = field(&v, "id");
        if id.is_empty() {
            return Err(INVALID);
        }
        let mut video = vec![];
        let mut audio = vec![];
        let mut seen = std::collections::HashSet::new();
        let tiktok = v["extractor_key"] == "TikTok";
        for raw in v["formats"].as_array().ok_or(INVALID)?.iter().rev() {
            let Some(mut item) = Stream::parse(raw) else {
                continue;
            };
            if tiktok && item.video {
                item.tiktok_size(raw);
            }
            if !seen.insert(item.id.clone()) {
                return Err(INVALID);
            }
            if item.video {
                video.push(item)
            } else {
                audio.push(item)
            }
        }
        // TikTok's standalone "audio" is the original sound asset. It can
        // have a different edit, duration and voiceover than the posted video.
        if tiktok && video.iter().any(|v| v.audio) {
            audio.retain(|a| a.id != "audio");
        }
        let mut subs = vec![];
        for (key, auto) in [("subtitles", false), ("automatic_captions", true)] {
            if let Some(map) = v[key].as_object() {
                for (code, values) in map {
                    if code != "live_chat"
                        && safe_id(code)
                        && values.as_array().is_some_and(|a| {
                            a.iter()
                                .any(|v| matches!(v["ext"].as_str(), Some("srt" | "vtt" | "ttml")))
                        })
                    {
                        subs.push(Caption {
                            code: code.clone(),
                            auto,
                        });
                    }
                }
            }
        }
        subs.sort_by_key(|s| (!s.code.starts_with("ru"), s.auto));
        let c = Self {
            link,
            access,
            fallback: Default::default(),
            id,
            video,
            audio,
            subs,
            cover: v["thumbnail"].is_string()
                || v["thumbnails"].as_array().is_some_and(|a| !a.is_empty()),
            title: field(&v, "title"),
            author: field(&v, "uploader"),
            duration: v["duration"].as_f64().unwrap_or_default() as u64,
        };
        if c.outputs().is_empty() {
            return Err(INVALID);
        }
        Ok(c)
    }
    pub fn outputs(&self) -> Vec<&'static str> {
        let v = !self.video.is_empty();
        let a = !self.audio.is_empty() || self.video.iter().any(|s| s.audio);
        OUTPUTS
            .into_iter()
            .zip([v && a, v, a, !self.subs.is_empty(), self.cover])
            .filter_map(|(k, ok)| ok.then_some(k))
            .collect()
    }
    pub fn tracks(&self, video: Option<&Stream>) -> Vec<Stream> {
        if video.is_some() {
            video
                .filter(|s| s.audio)
                .cloned()
                .into_iter()
                .chain(self.audio.iter().cloned())
                .collect()
        } else if self.audio.is_empty() {
            self.video.iter().filter(|s| s.audio).cloned().collect()
        } else {
            self.audio.clone()
        }
    }
}
#[derive(Clone, Debug)]
pub struct Request {
    catalog: Arc<Catalog>,
    kind: &'static str,
    video: Option<Stream>,
    audio: Vec<Stream>,
    sub: Option<Caption>,
    editing_mp4: bool,
    ext: &'static str,
}
impl Request {
    #[cfg(any(feature = "desktop", test))]
    pub(crate) fn editing_mp4(&self) -> bool {
        self.editing_mp4
    }
    pub fn audio(&self) -> &[Stream] {
        &self.audio
    }
    pub fn video(&self) -> Option<&Stream> {
        self.video.as_ref()
    }
    pub fn extension(&self) -> &'static str {
        self.ext
    }
    pub fn output(&self) -> &'static str {
        self.kind
    }
    pub fn captions(&self) -> Option<opvid2::document::Format> {
        self.sub.as_ref().map(|_| {
            if self.ext == "srt" {
                opvid2::document::Format::Srt
            } else {
                opvid2::document::Format::Vtt
            }
        })
    }
    pub fn label(&self) -> String {
        let ids = self
            .streams()
            .into_iter()
            .map(|s| format!("#{}", s.id))
            .collect::<Vec<_>>()
            .join(" + ");
        let tag = self
            .sub
            .as_ref()
            .map(|c| caption_label(c.code(), c.automatic(), str::to_owned))
            .unwrap_or(ids);
        let mut label = format!("{}  ·  {}", self.kind, self.ext.to_uppercase());
        if let Some(v) = &self.video
            && v.metrics.resolution > 0
        {
            label.push_str(&format!("  ·  {}p", v.metrics.resolution));
        }
        if !tag.is_empty() {
            label.push_str("  ·  ");
            label.push_str(&tag);
        }
        label
    }
    fn streams(&self) -> Vec<&Stream> {
        let mut list: Vec<_> = self.video.iter().collect();
        for a in &self.audio {
            if !list.contains(&a) {
                list.push(a)
            }
        }
        list
    }
    pub fn name(&self) -> String {
        let title: String = self
            .catalog
            .title
            .chars()
            .take(100)
            .map(|c| if "<>:\"/\\|?*".contains(c) { '_' } else { c })
            .collect();
        let title = title.trim_matches([' ', '.']);
        let suffix = self
            .sub
            .as_ref()
            .map(|s| format!(".{}", s.code))
            .unwrap_or_default();
        let base = title
            .split('.')
            .next()
            .unwrap_or_default()
            .to_ascii_uppercase();
        let prefix = if matches!(base.as_str(), "" | "CON" | "AUX" | "NUL" | "PRN")
            || base.starts_with("COM") && base.len() == 4
            || base.starts_with("LPT") && base.len() == 4
        {
            "OPvid-"
        } else {
            ""
        };
        format!("{prefix}{title}{suffix}.{}", self.ext)
    }
}
