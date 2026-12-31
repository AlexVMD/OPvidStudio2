//! Choose streams once per inspected link. Keep the original streams for transfer verification.
use super::{Catalog, Stream, Value, field};
use std::cmp::Reverse;
use std::collections::BTreeMap;
#[cfg(test)]
mod tests;

// Only built-in labels can be localized. Never translate extractor-provided voice names.
type Translate = fn(&'static str) -> String;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Metrics {
    pub(super) resolution: u64,
    fps: u32,
    hdr: bool,
    quality: i32,
    codec: u8,
    direct: bool,
    video_rate: u32,
    aac: bool,
    audio_rate: u32,
    channels: u32,
    sample_rate: u32,
    drc: bool,
}

fn number(v: &Value, key: &str) -> u32 {
    v[key].as_f64().unwrap_or_default().round() as u32
}
impl Metrics {
    pub(super) fn parse(v: &Value) -> Self {
        let height = v["height"].as_u64().unwrap_or(0);
        let width = v["width"].as_u64().unwrap_or(0);
        let codec = field(v, "vcodec").to_ascii_lowercase();
        let ac = field(v, "acodec").to_ascii_lowercase();
        let abr = number(v, "abr");
        let total = number(v, "tbr");
        let vbr = number(v, "vbr");
        Self {
            resolution: if width > 0 { height.min(width) } else { height },
            fps: number(v, "fps"),
            hdr: matches!(
                field(v, "dynamic_range").to_ascii_uppercase().as_str(),
                "HDR" | "HDR10" | "HDR10+" | "HDR12" | "HLG" | "DV" | "DOLBY VISION"
            ),
            quality: (v["quality"].as_f64().unwrap_or(-1.0) * 100.0).round() as i32,
            codec: match codec.split('.').next().unwrap_or_default() {
                "av01" | "av1" => 4,
                "vp09" | "vp9" => 3,
                "hevc" | "hev1" | "hvc1" | "h265" => 2,
                "avc1" | "avc" | "h264" => 1,
                _ => 0,
            },
            // A playlist's advertised bandwidth can include audio and peak overhead.
            direct: !field(v, "protocol").starts_with("m3u8"),
            video_rate: if vbr > 0 {
                vbr
            } else {
                total.saturating_sub(abr)
            },
            audio_rate: if abr == 0 && v["vcodec"] == "none" {
                total
            } else {
                abr
            },
            aac: matches!(ac.split('.').next(), Some("aac" | "mp4a"))
                || (ac.is_empty() && matches!(field(v, "ext").as_str(), "m4a" | "aac")),
            channels: number(v, "audio_channels"),
            sample_rate: number(v, "asr"),
            drc: field(v, "format_note").to_ascii_lowercase().contains("drc"),
        }
    }
    fn video(&self) -> impl Ord + use<> {
        (
            self.fps,
            self.hdr,
            self.quality,
            self.codec,
            self.direct,
            self.video_rate,
        )
    }
    fn audio(&self) -> impl Ord + use<> {
        (
            !self.drc,
            self.quality,
            self.channels,
            self.audio_rate,
            self.sample_rate,
        )
    }
}

impl Stream {
    pub(super) fn resolution_label(&self) -> String {
        match self.metrics.resolution {
            4320 => "4320p · 8K".into(),
            2160 => "2160p · 4K Ultra HD".into(),
            1440 => "1440p · QHD".into(),
            1080 => "1080p · Full HD".into(),
            720 => "720p · HD".into(),
            0 => "Авто".into(),
            n => format!("{n}p"),
        }
    }

    // Only discard encoding labels. Keep language variants, named narrators and roles.
    fn voice(&self) -> String {
        self.voice_with(str::to_owned)
    }
    fn voice_with(&self, tr: Translate) -> String {
        if self.video {
            return String::new();
        }
        let note = self
            .note
            .split(',')
            .map(str::trim)
            .filter(|s| {
                !matches!(
                    s.to_ascii_lowercase().as_str(),
                    "" | "default"
                        | "low"
                        | "medium"
                        | "high"
                        | "ultralow"
                        | "ultrahigh"
                        | "very low"
                        | "very high"
                        | "drc"
                        | "audio only"
                        | "stereo"
                        | "mono"
                        | "5.1"
                        | "7.1"
                )
            })
            .map(|s| s.trim_end_matches(" (default)"))
            .collect::<Vec<_>>()
            .join(", ");
        role(&self.lang, &note, tr)
    }
    pub(crate) fn same_voice(&self, other: &Self) -> bool {
        self.lang.eq_ignore_ascii_case(&other.lang)
            && self.voice().to_lowercase() == other.voice().to_lowercase()
    }
    // Use native AAC when it is a comparable rendition of the selected voice.
    // Avoid replacing stereo with mono, normal dynamics with DRC, or a good
    // source with the low-bandwidth AAC rendition.
    pub(super) fn editing_audio<'a>(&'a self, catalog: &'a Catalog) -> &'a Self {
        let source = &self.metrics;
        std::iter::once(self)
            .chain(catalog.audio.iter())
            .filter(|s| {
                let m = &s.metrics;
                m.aac
                    && (source.drc || !m.drc)
                    && (m.channels == 0 || m.channels >= source.channels)
                    && (m.sample_rate == 0 || m.sample_rate >= 44100)
                    && (m.audio_rate == 0 || m.audio_rate >= if m.channels == 1 { 64 } else { 96 })
                    && self.same_voice(s)
            })
            .max_by_key(|s| (s.metrics.audio(), s.id == self.id))
            .unwrap_or(self)
    }
    /// Stable selection key used when re-inspecting a previously saved job.
    pub fn audio_label(&self) -> String {
        self.audio_label_with(str::to_owned)
    }
    pub fn display_audio_label(&self) -> String {
        self.audio_label_with(crate::i18n::tr)
    }
    fn audio_label_with(&self, tr: Translate) -> String {
        let mut label = match self.lang.as_str() {
            "" | "und" => tr("Основная дорожка"),
            lang => language(lang, tr),
        };
        let role = self.voice_with(tr);
        if !role.is_empty() {
            label.push_str(", ");
            label.push_str(&role);
        }
        label
    }
}

/// What the note says about a track besides its language: "Русский - dubbed" and
/// "Russian" name the same language again, "Alex original" names a voice.
fn role(lang: &str, note: &str, tr: Translate) -> String {
    let lower = note.to_lowercase();
    let lower = lower.trim_end_matches(" (original)");
    for (end, role) in [
        ("dubbed-auto", "автоматический дубляж"),
        ("auto-dubbed", "автоматический дубляж"),
        ("dubbed", "дубляж"),
        ("dub", "дубляж"),
        ("original", "оригинал"),
        ("audio description", "аудиоописание"),
        ("descriptive", "аудиоописание"),
    ] {
        let Some(rest) = lower.strip_suffix(end) else {
            continue;
        };
        // YouTube separates the name of the language with a dash.
        if rest.is_empty() || rest.ends_with(" - ") || names(lang, rest) {
            return tr(role);
        }
        return note.to_owned();
    }
    if names(lang, lower) {
        String::new()
    } else {
        note.to_owned()
    }
}
/// "english (us)" for "en-US".
fn names(lang: &str, text: &str) -> bool {
    let base = lang.split('-').next().unwrap_or_default();
    let text = text.split(" (").next().unwrap_or_default().trim();
    LANGUAGES
        .iter()
        .any(|(code, english, _)| code.eq_ignore_ascii_case(base) && *english == text)
}
const LANGUAGES: [(&str, &str, &str); 45] = [
    ("ru", "russian", "Русский"),
    ("en", "english", "Английский"),
    ("uk", "ukrainian", "Украинский"),
    ("de", "german", "Немецкий"),
    ("fr", "french", "Французский"),
    ("es", "spanish", "Испанский"),
    ("it", "italian", "Итальянский"),
    ("pt", "portuguese", "Португальский"),
    ("pl", "polish", "Польский"),
    ("tr", "turkish", "Турецкий"),
    ("ja", "japanese", "Японский"),
    ("ar", "arabic", "Арабский"),
    ("az", "azerbaijani", "Азербайджанский"),
    ("be", "belarusian", "Белорусский"),
    ("bg", "bulgarian", "Болгарский"),
    ("bn", "bangla", "Бенгальский"),
    ("cs", "czech", "Чешский"),
    ("da", "danish", "Датский"),
    ("el", "greek", "Греческий"),
    ("fa", "persian", "Персидский"),
    ("fi", "finnish", "Финский"),
    ("fil", "filipino", "Филиппинский"),
    ("he", "hebrew", "Иврит"),
    ("iw", "hebrew", "Иврит"),
    ("hi", "hindi", "Хинди"),
    ("hu", "hungarian", "Венгерский"),
    ("id", "indonesian", "Индонезийский"),
    ("ka", "georgian", "Грузинский"),
    ("kk", "kazakh", "Казахский"),
    ("ko", "korean", "Корейский"),
    ("ml", "malayalam", "Малаялам"),
    ("mr", "marathi", "Маратхи"),
    ("ms", "malay", "Малайский"),
    ("nl", "dutch", "Нидерландский"),
    ("no", "norwegian", "Норвежский"),
    ("pa", "punjabi", "Панджаби"),
    ("ro", "romanian", "Румынский"),
    ("sr", "serbian", "Сербский"),
    ("sv", "swedish", "Шведский"),
    ("ta", "tamil", "Тамильский"),
    ("te", "telugu", "Телугу"),
    ("th", "thai", "Тайский"),
    ("uz", "uzbek", "Узбекский"),
    ("vi", "vietnamese", "Вьетнамский"),
    ("zh", "chinese", "Китайский"),
];
/// "Русский", "Английский (США)", "Китайский (упрощённый)"; an unknown code as it is.
/// The region stays: one video can have both "en" and "en-US".
pub(super) fn language(code: &str, tr: Translate) -> String {
    let (base, region) = code.split_once('-').unwrap_or((code, ""));
    let Some(&(_, _, name)) = LANGUAGES
        .iter()
        .find(|(known, _, _)| known.eq_ignore_ascii_case(base))
    else {
        return code.to_owned();
    };
    let name = tr(name);
    let region = match region.to_ascii_lowercase().as_str() {
        "" => return name,
        "us" => "США",
        "gb" => "Великобритания",
        "br" => "Бразилия",
        "419" => "Латинская Америка",
        "hans" => "упрощённый",
        "hant" => "традиционный",
        "orig" => "исходный",
        _ => return format!("{name} ({code})"),
    };
    format!("{name} ({})", tr(region))
}

#[derive(Default)]
pub(super) struct Picks {
    video: Vec<Stream>,
    embedded: Vec<Stream>,
    audio: Vec<Stream>,
    standalone: bool,
}

fn resolutions<'a>(streams: impl Iterator<Item = &'a Stream>) -> Vec<Stream> {
    let mut best = BTreeMap::new();
    for s in streams {
        let current = best.entry(Reverse(s.metrics.resolution)).or_insert(s);
        // Equal scores keep the extractor's preferred stream (catalog is best-first).
        if s.metrics.video() > current.metrics.video() {
            *current = s;
        }
    }
    if best.len() > 1 {
        best.remove(&Reverse(0));
    }
    best.into_values().cloned().collect()
}

fn voices<'a>(streams: impl Iterator<Item = &'a Stream>) -> Vec<Stream> {
    let mut positions = std::collections::HashMap::new();
    let mut best: Vec<Stream> = Vec::new();
    for s in streams {
        let key = (s.lang.to_ascii_lowercase(), s.voice().to_lowercase());
        let pos = *positions.entry(key).or_insert(best.len());
        if pos == best.len() {
            best.push(s.clone());
        } else if s.metrics.audio() > best[pos].metrics.audio() {
            best[pos] = s.clone();
        }
    }
    // The same track also comes from another source without its role. It is not
    // a second choice, unless the language has several voices.
    let roles: Vec<_> = best
        .iter()
        .map(|s| (s.lang.to_ascii_lowercase(), s.voice().is_empty()))
        .collect();
    let mut at = 0;
    best.retain(|_| {
        let (lang, bare) = &roles[at];
        at += 1;
        !*bare || roles.iter().filter(|(l, b)| l == lang && !b).count() != 1
    });
    best
}

impl Picks {
    pub(super) fn new(c: &Catalog) -> Self {
        let standalone = !c.audio.is_empty();
        let mut picks = Self {
            video: resolutions(c.video.iter()),
            standalone,
            ..Default::default()
        };
        if standalone {
            picks.audio = voices(c.audio.iter());
            // Some sites expose an additional language only in a combined stream.
            for track in voices(c.video.iter().filter(|s| s.audio && !s.lang.is_empty())) {
                if !picks.audio.iter().any(|a| a.lang == track.lang) {
                    picks.audio.push(track);
                }
            }
        } else {
            picks.embedded = resolutions(c.video.iter().filter(|s| s.audio));
            picks.audio = voices(c.video.iter().filter(|s| s.audio));
        }
        picks
    }
    pub(super) fn videos(&self, with_sound: bool) -> &[Stream] {
        if with_sound && !self.standalone {
            &self.embedded
        } else {
            &self.video
        }
    }
    pub(super) fn tracks(&self, video: Option<&Stream>) -> Vec<Stream> {
        let Some(v) = video.filter(|s| s.audio) else {
            return self.audio.clone();
        };
        // Reuse the selected file's audio instead of downloading another resolution.
        self.audio
            .iter()
            .map(|a| if a.video && a.lang == v.lang { v } else { a })
            .cloned()
            .collect()
    }
}
