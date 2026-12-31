//! UI language is independent of the document language and persisted model IDs.
//! Only UI labels cross this boundary. Never pass documents, prompts or file names.
#[cfg(feature = "desktop")]
use std::{borrow::Cow, collections::HashMap, path::Path, sync::LazyLock};
#[cfg(all(feature = "desktop", not(test)))]
static ENGLISH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
#[cfg(all(feature = "desktop", test))]
thread_local! { static ENGLISH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }

#[cfg(feature = "desktop")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    System,
    Russian,
    English,
}
#[cfg(feature = "desktop")]
impl Language {
    fn resolve(self, lang_id: u16) -> bool {
        match self {
            Self::System => lang_id & 0x3ff != 0x19,
            Self::Russian => false,
            Self::English => true,
        }
    }
    pub fn activate(self) {
        #[cfg(windows)]
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetUserDefaultUILanguage() -> u16;
        }
        // SAFETY: this Windows API takes no arguments and returns a LANGID.
        #[cfg(windows)]
        let id = unsafe { GetUserDefaultUILanguage() };
        #[cfg(not(windows))]
        let id = 0x409;
        #[cfg(not(test))]
        ENGLISH.store(self.resolve(id), std::sync::atomic::Ordering::Relaxed);
        #[cfg(test)]
        ENGLISH.set(self.resolve(id));
    }
    pub fn read(root: &Path) -> Self {
        match std::fs::read_to_string(root.join("ui-language"))
            .as_deref()
            .map(str::trim)
        {
            Ok("en") => Self::English,
            Ok("ru") => Self::Russian,
            _ => Self::System,
        }
    }
    pub fn save(self, root: &Path) -> std::io::Result<()> {
        use std::io::Write;
        let mut tmp = tempfile::NamedTempFile::new_in(root)?;
        tmp.write_all(match self {
            Self::English => b"en",
            Self::Russian => b"ru",
            Self::System => b"auto",
        })?;
        tmp.persist(root.join("ui-language"))?;
        Ok(())
    }
}
pub fn english() -> bool {
    #[cfg(not(feature = "desktop"))]
    {
        false
    }
    #[cfg(all(feature = "desktop", not(test)))]
    {
        ENGLISH.load(std::sync::atomic::Ordering::Relaxed)
    }
    #[cfg(all(feature = "desktop", test))]
    {
        ENGLISH.get()
    }
}

#[cfg(feature = "desktop")]
struct Catalog {
    labels: HashMap<String, String>,
    patterns: Vec<(Vec<String>, Vec<String>)>,
}
#[cfg(feature = "desktop")]
fn parts(s: &str) -> Vec<String> {
    let mut rest = s;
    let mut out = Vec::new();
    while let Some((before, after)) = rest.split_once('{') {
        let Some((_, tail)) = after.split_once('}') else {
            break;
        };
        out.push(before.to_owned());
        rest = tail;
    }
    out.push(rest.to_owned());
    out
}

#[cfg(feature = "desktop")]
static CATALOG: LazyLock<Catalog> = LazyLock::new(|| {
    let mut labels = HashMap::new();
    let mut patterns = Vec::new();
    for row in include_str!("i18n/core.tsv")
        .lines()
        .chain(include_str!("i18n/ui.tsv").lines())
    {
        let Some((ru, en)) = row.split_once('\t') else {
            continue;
        };
        let ru = ru.replace("\\n", "\n");
        let en = en.replace("\\n", "\n");
        if ru.contains('{') {
            let (src, dst) = (parts(&ru), parts(&en));
            if src.len() == dst.len() && src.len() > 1 && src.iter().any(|a| !a.is_empty()) {
                patterns.push((src, dst));
            }
        } else {
            labels.insert(ru, en);
        }
    }
    // A specific sentence must win over a short pattern such as "{} из {}".
    patterns
        .sort_by_cached_key(|(a, _)| std::cmp::Reverse(a.iter().map(String::len).sum::<usize>()));
    Catalog { labels, patterns }
});

#[cfg(feature = "desktop")]
fn render(value: &str, depth: u8) -> String {
    if depth == 0
        || value.as_bytes().get(1..3) == Some(b":\\")
        || !value.contains(|c: char| ('А'..='я').contains(&c) || matches!(c, 'ё' | 'Ё'))
    {
        return value.to_owned();
    }
    if let Some(en) = CATALOG.labels.get(value) {
        return en.clone();
    }
    'pattern: for (src, dst) in &CATALOG.patterns {
        let Some(mut rest) = value
            .strip_prefix(&src[0])
            .and_then(|s| s.strip_suffix(src.last().unwrap()))
        else {
            continue;
        };
        let mut values = Vec::new();
        for sep in &src[1..src.len() - 1] {
            let Some((arg, next)) = rest.split_once(sep) else {
                continue 'pattern;
            };
            values.push(arg);
            rest = next;
        }
        values.push(rest);
        let mut out = dst[0].clone();
        for (arg, end) in values.into_iter().zip(&dst[1..]) {
            out.push_str(&render(arg, depth - 1));
            out.push_str(end);
        }
        return out;
    }
    if let Some(sentence) = value.strip_suffix('.') {
        return format!("{}.", render(sentence, depth - 1));
    }
    let trimmed = value.trim();
    if trimmed.len() != value.len() && !trimmed.is_empty() {
        return value.replacen(trimmed, &render(trimmed, depth - 1), 1);
    }
    for sep in [" · ", " → ", ", ", " — ", " / ", ": ", "  ", " "] {
        if value.contains(sep) {
            return value
                .split(sep)
                .map(|s| render(s, depth - 1))
                .collect::<Vec<_>>()
                .join(sep);
        }
    }
    value.to_owned()
}

pub fn tr(value: impl Into<String>) -> String {
    let s = value.into();
    #[cfg(feature = "desktop")]
    if english() {
        return render(&s, 6);
    }
    s
}
#[cfg(feature = "desktop")]
pub fn lower(language: bool, value: &str) -> String {
    if english() && language {
        tr(value)
    } else {
        tr(value).to_lowercase()
    }
}
#[cfg(feature = "desktop")]
pub fn literal(value: &'static str) -> &'static str {
    if english() {
        CATALOG.labels.get(value).map_or(value, String::as_str)
    } else {
        value
    }
}
#[cfg(feature = "desktop")]
pub fn label(value: Cow<'_, str>) -> Cow<'_, str> {
    if !english() || value.is_ascii() {
        value
    } else {
        Cow::Owned(render(&value, 6))
    }
}
#[cfg(all(test, feature = "desktop"))]
mod tests {
    use super::*;
    #[test]
    fn follows_windows_until_overridden() {
        assert!(!Language::System.resolve(0x0419));
        assert!(!Language::System.resolve(0x0819));
        assert!(Language::System.resolve(0x040c));
        assert!(Language::System.resolve(0x0409));
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(Language::read(tmp.path()), Language::System);
        for lang in [Language::English, Language::Russian, Language::System] {
            lang.save(tmp.path()).unwrap();
            assert_eq!(Language::read(tmp.path()), lang);
        }
    }
    #[test]
    fn catalog_handles_dynamic_labels() {
        for row in include_str!("i18n/ui.tsv")
            .lines()
            .chain(include_str!("i18n/core.tsv").lines())
        {
            let (a, b) = row.split_once('\t').expect(row);
            assert!(!b.trim().is_empty(), "{a}");
            assert_eq!(parts(a).len(), parts(b).len(), "{a}");
        }
        Language::English.activate();
        assert_eq!(tr("Переведено 2 из 7 блоков."), "Translated 2 of 7 blocks.");
        assert_eq!(
            tr("Загрузка, 12 КБ из 150 КБ"),
            "Downloading, 12 KB of 150 KB"
        );
        assert_eq!(tr("Сегодня"), "Today");
        assert_eq!(
            tr("ChatGPT через Codex, не подключён."),
            "ChatGPT via Codex, disconnected."
        );
        assert_eq!(
            tr("Сохранится в C:\\Видео\\Текст"),
            "Will save to C:\\Видео\\Текст"
        );
        Language::Russian.activate();
        assert_eq!(tr("Сегодня"), "Сегодня");
    }
}
