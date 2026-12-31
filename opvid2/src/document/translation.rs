//! Translation replaces only the byte ranges of visible text. All formatting,
//! identifiers and timing information stay in the original document.
use super::{Document, Format};
use std::ops::Range;

const MAX_CHARS: usize = 3_000;
const MAX_PARTS: usize = 40;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Limits {
    pub chars: usize,
    pub parts: usize,
}

impl Limits {
    pub const COMPACT: Self = Self {
        chars: MAX_CHARS,
        parts: MAX_PARTS,
    };
    pub const STANDARD: Self = Self {
        chars: 8_000,
        parts: 100,
    };
    pub const LARGE: Self = Self {
        chars: 12_000,
        parts: 150,
    };
}

#[derive(Debug)]
pub struct Plan {
    pub blocks: Vec<Vec<String>>,
    ranges: Vec<Range<usize>>,
    source: Format,
    fingerprint: [u8; 32],
}

impl Plan {
    pub fn new(doc: &Document) -> Result<Self, String> {
        Self::with_limits(doc, Limits::COMPACT)
    }

    pub(crate) fn with_limits(doc: &Document, limits: Limits) -> Result<Self, String> {
        let mut plan = Self {
            blocks: Vec::new(),
            ranges: Vec::new(),
            source: doc.format(),
            fingerprint: doc.fingerprint(),
        };
        let mut parts = Vec::new();
        if doc.source == Format::Text {
            plan.collect(&doc.original, 0, limits, &mut parts);
        } else {
            for cue in &doc.cues {
                plan.collect(
                    &doc.original[cue.body.clone()],
                    cue.body.start,
                    limits,
                    &mut parts,
                );
            }
        }
        if parts.is_empty() {
            return Err("В документе нет текста для перевода.".into());
        }
        plan.blocks = group(doc, &plan.ranges, parts, limits);
        Ok(plan)
    }

    fn collect(&mut self, text: &str, offset: usize, limits: Limits, parts: &mut Vec<String>) {
        let mut begin = 0;
        let mut at = 0;
        while at < text.len() {
            let tail = &text[at..];
            let skip = protected(tail);
            if skip == 0 {
                at += tail.chars().next().unwrap().len_utf8();
                continue;
            }
            self.add(&text[begin..at], offset + begin, limits, parts);
            at += skip;
            begin = at;
        }
        self.add(&text[begin..], offset + begin, limits, parts);
    }

    fn add(&mut self, mut text: &str, mut offset: usize, limits: Limits, parts: &mut Vec<String>) {
        while !text.is_empty() {
            let end = split_at(text, limits.chars);
            let chunk = &text[..end];
            let trimmed = chunk.trim_start();
            let part = trimmed.trim_end();
            if part.chars().any(char::is_alphanumeric) {
                let start = offset + (chunk.len() - trimmed.len());
                self.ranges.push(start..start + part.len());
                parts.push(part.to_owned());
            }
            text = &text[end..];
            offset += end;
        }
    }

    /// Finished phrases in the order of `Document::phrases`. `None` is not translated yet.
    pub fn phrases(&self, doc: &Document, translated: &[Vec<String>]) -> Vec<Option<String>> {
        let ready: Vec<&String> = translated.iter().flatten().collect();
        let mut part = 0;
        let mut one = |area: Range<usize>| -> Option<String> {
            let mut text = String::new();
            let mut from = area.start;
            let mut complete = true;
            while let Some(range) = self.ranges.get(part).filter(|r| r.start < area.end) {
                text.push_str(&doc.original[from..range.start]);
                match ready.get(part) {
                    Some(value) => text.push_str(value),
                    None => complete = false,
                }
                from = range.end;
                part += 1;
            }
            text.push_str(&doc.original[from..area.end]);
            (complete && part <= ready.len()).then_some(text)
        };
        if doc.source != Format::Text {
            return doc
                .cues
                .iter()
                .map(|cue| one(cue.body.clone()).map(|s| super::subtitles::readable(&s)))
                .collect();
        }
        let mut rows = Vec::new();
        let mut at = 0;
        for line in doc.original.split_inclusive('\n') {
            let area = at..at + line.len();
            at = area.end;
            let value = one(area);
            if !line.trim().is_empty() {
                rows.push(value.map(|v| {
                    let v = v.trim();
                    super::subtitles::marked(v)
                        .map_or(v, |(_, rest)| rest)
                        .to_owned()
                }));
            }
        }
        rows
    }

    pub fn finish(&self, doc: &Document, translated: &[Vec<String>]) -> Result<Document, String> {
        if doc.format() != self.source || doc.fingerprint() != self.fingerprint {
            return Err("Исходный документ изменился. Начните перевод заново.".into());
        }
        if translated.len() != self.blocks.len() {
            return Err("Количество блоков перевода не совпадает с исходным.".into());
        }
        let mut ranges = self.ranges.iter();
        let mut from = 0;
        let mut result = String::with_capacity(doc.original.len());
        let mismatch = "План перевода не соответствует исходному документу.";
        for (original, answers) in self.blocks.iter().zip(translated) {
            validate(original, answers)?;
            for (before, after) in original.iter().zip(answers) {
                let range = ranges.next().ok_or(mismatch)?;
                if doc.original.get(range.clone()) != Some(before.as_str()) {
                    return Err(mismatch.into());
                }
                result.push_str(&doc.original[from..range.start]);
                result.push_str(after);
                from = range.end;
            }
        }
        if ranges.next().is_some() {
            return Err(mismatch.into());
        }
        result.push_str(&doc.original[from..]);
        Document::parse(result, self.source)
    }
}

/// Check each response before it can be saved as a completed block.
pub fn validate(original: &[String], translated: &[String]) -> Result<(), String> {
    if original.is_empty() || translated.len() != original.len() {
        return Err("Количество фрагментов в ответе не совпадает с исходным.".into());
    }
    for (index, text) in translated.iter().enumerate() {
        if text.is_empty() || text.trim() != text {
            return Err(format!(
                "Фрагмент {} пуст или содержит лишние пробелы по краям.",
                index + 1
            ));
        }
        if text.char_indices().any(|(i, c)| {
            c.is_control()
                || matches!(c, '<' | '>' | '\u{2028}' | '\u{2029}' | '\u{feff}')
                || markup_or_time(&text[i..]) != 0
        }) {
            return Err(format!(
                "Фрагмент {} содержит разметку, время или перенос строки.",
                index + 1
            ));
        }
    }
    Ok(())
}

// Pack consecutive units without moving a single range, cue or markup tag.
// Near capacity prefer a paragraph or a pause, then a complete sentence.
// A short last block never forces an extra request just to improve a boundary.
fn group(
    doc: &Document,
    ranges: &[Range<usize>],
    parts: Vec<String>,
    limits: Limits,
) -> Vec<Vec<String>> {
    let sizes: Vec<_> = parts.iter().map(|s| s.chars().count()).collect();
    // For each suffix, taking the longest possible prefix minimizes the number
    // of requests. Compute these costs in one backward sliding-window pass.
    let mut cost = vec![0usize; sizes.len() + 1];
    let (mut right, mut used) = (sizes.len(), 0);
    for i in (0..sizes.len()).rev() {
        used += sizes[i];
        while right - i > limits.parts || used > limits.chars {
            right -= 1;
            used -= sizes[right];
        }
        cost[i] = 1 + cost[right];
    }
    let mut cuts = Vec::new();
    let mut first = 0;
    while first < parts.len() {
        let mut end = first;
        let mut used = 0;
        let mut best = (0, first);
        while end < parts.len() && end - first < limits.parts && used + sizes[end] <= limits.chars {
            used += sizes[end];
            end += 1;
            if end == parts.len()
                || cost[end] + 1 != cost[first]
                || ((end - first) * 4 < limits.parts * 3 && used * 4 < limits.chars * 3)
            {
                continue;
            }
            let left = ranges[end - 1].end;
            let right = ranges[end].start;
            let paragraph = if doc.source == Format::Text {
                doc.original[left..right].matches('\n').take(2).count() == 2
            } else {
                let next = doc.cues.partition_point(|c| c.body.start <= right);
                next >= 2
                    && doc.cues[next - 2].body.end <= right
                    && doc.cues[next - 1].body.start >= left
                    && doc.cues[next - 1]
                        .start
                        .saturating_sub(doc.cues[next - 2].end)
                        >= 1200
            };
            let rank = if paragraph {
                3
            } else if sentence_end(&parts[end - 1]) {
                2
            } else if parts[end - 1].ends_with([';', ':', '；', '：']) {
                1
            } else {
                0
            };
            best = best.max((rank, end));
        }
        if end < parts.len() && best.0 > 0 {
            end = best.1;
        }
        cuts.push(end - first);
        first = end;
    }
    let mut parts = parts.into_iter();
    cuts.into_iter()
        .map(|count| parts.by_ref().take(count).collect())
        .collect()
}

fn sentence_end(s: &str) -> bool {
    let s = s.trim_end_matches(['"', '\'', '»', '”', '’', ')', ']', '」', '』']);
    if s.ends_with(['!', '?', '…', '。', '！', '？']) {
        return true;
    }
    let Some(prefix) = s.strip_suffix('.') else {
        return false;
    };
    let last = prefix.split_whitespace().next_back().unwrap_or_default();
    if last.chars().count() == 1 && last.starts_with(char::is_uppercase) {
        return false;
    }
    !matches!(
        last.to_lowercase().as_str(),
        "mr" | "mrs"
            | "ms"
            | "dr"
            | "prof"
            | "sr"
            | "jr"
            | "st"
            | "e.g"
            | "i.e"
            | "т.е"
            | "т.д"
            | "г"
            | "ул"
            | "им"
            | "рис"
            | "см"
    )
}

// Keep a sentence intact if possible, then fall back to a clause, a word
// boundary and, for one unbroken string, a Unicode scalar boundary.
fn split_at(text: &str, limit: usize) -> usize {
    let mut sentence = 0;
    let mut clause = 0;
    let mut space = 0;
    for (count, (i, ch)) in text.char_indices().enumerate() {
        if ch == ' ' {
            space = i;
            if sentence_end(&text[..i]) {
                sentence = i;
            }
            if count > limit / 2 && text[..i].ends_with([';', ':', ',']) {
                clause = i;
            }
        }
        if count == limit {
            return if sentence > 0 {
                sentence
            } else if clause > 0 {
                clause
            } else if space > 0 {
                space
            } else {
                i
            };
        }
        if matches!(ch, '。' | '！' | '？') {
            sentence = i + ch.len_utf8();
        }
    }
    text.len()
}

fn protected(tail: &str) -> usize {
    let ch = tail.chars().next().unwrap();
    if ch.is_control() || ch.is_whitespace() && (ch != ' ' || tail.starts_with("  ")) {
        return ch.len_utf8();
    }
    if ch == '<' {
        let inner = &tail[1..];
        if inner.starts_with(|c: char| c.is_alphanumeric() || matches!(c, '/' | '!' | '?'))
            && let Some(end) = inner.find(['>', '<', '\n', '\r'])
            && inner.as_bytes()[end] == b'>'
        {
            return end + 2;
        }
        return 1;
    }
    if ch == '>' || ch == '\u{feff}' {
        return ch.len_utf8();
    }
    if tail.starts_with("-->") {
        return 3;
    }
    markup_or_time(tail)
}

fn markup_or_time(tail: &str) -> usize {
    if let Some(rest) = tail.strip_prefix('&') {
        let len = rest
            .bytes()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == b'#')
            .count();
        if len != 0 && rest.as_bytes().get(len) == Some(&b';') {
            return len + 2;
        }
    }
    if let Some(rest) = tail.strip_prefix("{\\")
        && let Some(end) = rest.find(['}', '{', '\n', '\r'])
        && rest.as_bytes()[end] == b'}'
    {
        return end + 3;
    }
    if tail.starts_with("\\N") || tail.starts_with("\\n") {
        return 2;
    }
    if let Some(rest) = tail.strip_prefix('[')
        && let Some(end) = rest.find([']', '[', '\n', '\r'])
        && rest.as_bytes()[end] == b']'
        && time_len(rest[..end].trim_start()) > 0
        && rest[..end]
            .chars()
            .all(|c| c.is_ascii_digit() || c.is_whitespace() || ":.,–—->".contains(c))
    {
        return end + 2;
    }
    time_len(tail)
}

fn time_len(tail: &str) -> usize {
    let bytes = tail.as_bytes();
    let field = |i: usize| {
        bytes
            .get(i..i + 2)
            .is_some_and(|p| p.iter().all(u8::is_ascii_digit))
    };
    let Some(colon) = bytes.iter().take(10).position(|b| !b.is_ascii_digit()) else {
        return 0;
    };
    if colon == 0 || bytes[colon] != b':' || !field(colon + 1) {
        return 0;
    }
    let mut len = colon + 3;
    if bytes.get(len) == Some(&b':') && field(len + 1) {
        len += 3;
    }
    if matches!(bytes.get(len), Some(b'.' | b','))
        && bytes.get(len + 1).is_some_and(u8::is_ascii_digit)
    {
        len += 1;
        len += bytes[len..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
    }
    len
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str, format: Format) -> Document {
        Document::parse(text.to_owned(), format).unwrap()
    }

    #[test]
    fn vtt_translates_only_visible_parts_and_keeps_metadata_and_duplicate_ids() {
        let original = concat!(
            "WEBVTT - private title\r\n\r\n",
            "STYLE\r\n::cue { color: cyan }\r\n\r\n",
            "REGION\r\nid:private\r\n\r\n",
            "NOTE private\r\nprivate note\r\n\r\n",
            "same-id\r\n00:00.050 --> 00:01.100 position:5% align:start\r\n",
            "  <v Ирина><c.red>Hello</c> &amp; <i>world!</i></v>  \r\n",
            "<00:00.456> Next line\r\n\r\n",
            "same-id\r\n00:01.100 --> 00:03.200\r\nGoodbye"
        );
        let doc = parse(original, Format::Vtt);
        let plan = Plan::new(&doc).unwrap();
        assert_eq!(
            plan.blocks,
            [vec!["Hello", "world!", "Next line", "Goodbye"]]
        );
        let answers = [vec![
            "Привет".into(),
            "мир!".into(),
            "Дальше".into(),
            "Пока".into(),
        ]];
        let out = plan.finish(&doc, &answers).unwrap();
        assert_eq!(
            out.original,
            original
                .replace("Hello", "Привет")
                .replace("world!", "мир!")
                .replace("Next line", "Дальше")
                .replace("Goodbye", "Пока")
        );
        assert_eq!(out.duration_ms(), doc.duration_ms());
        assert_eq!(out.count(), doc.count());
    }

    #[test]
    fn srt_keeps_numbers_formatting_and_blank_lines() {
        let text = "0023\n00:00:01,000 --> 00:00:02,000\n{\\an8}<font color=\"red\">Hello</font>\\NSecond\n\tNew   line\n\n37\n00:00:02,000 --> 00:00:03,123\nEnd\n";
        let doc = parse(text, Format::Srt);
        let plan = Plan::new(&doc).unwrap();
        assert_eq!(plan.blocks, [vec!["Hello", "Second", "New", "line", "End"]]);
        let answers = [vec![
            "А".into(),
            "Б".into(),
            "В".into(),
            "Г".into(),
            "Д".into(),
        ]];
        let out = plan.finish(&doc, &answers).unwrap();
        assert_eq!(
            out.original,
            "0023\n00:00:01,000 --> 00:00:02,000\n{\\an8}<font color=\"red\">А</font>\\NБ\n\tВ   Г\n\n37\n00:00:02,000 --> 00:00:03,123\nД\n"
        );
    }

    #[test]
    fn timed_txt_hides_old_and_new_timestamps_and_preserves_spacing() {
        let text =
            "[00:02:01.010 – 00:02:05.123]  One\tTwo\r\n\r\n  [00:02:06.123] Three  \n[04:23] Four";
        let doc = parse(text, Format::Text);
        let plan = Plan::new(&doc).unwrap();
        assert_eq!(plan.blocks, [vec!["One", "Two", "Three", "Four"]]);
        let out = plan
            .finish(
                &doc,
                &[vec![
                    "Раз".into(),
                    "Два".into(),
                    "Три".into(),
                    "Четыре".into(),
                ]],
            )
            .unwrap();
        assert_eq!(
            out.original,
            "[00:02:01.010 – 00:02:05.123]  Раз\tДва\r\n\r\n  [00:02:06.123] Три  \n[04:23] Четыре"
        );
    }

    #[test]
    fn large_unicode_lines_and_many_cues_fit_both_limits() {
        let mut text = "Предложение. ".to_owned();
        text.push_str(&"界".repeat(9100));
        text.push_str(" ещё слова\n");
        text.push_str(&"Ещё строка\n".repeat(1000));
        let doc = parse(&text, Format::Text);
        let plan = Plan::new(&doc).unwrap();
        assert_eq!(plan.blocks[0][0], "Предложение.");
        assert!(plan.blocks.iter().any(|b| b.len() == MAX_PARTS));
        assert!(
            plan.blocks
                .iter()
                .any(|b| b[0].chars().count() == MAX_CHARS)
        );
        for block in &plan.blocks {
            assert!(block.len() <= MAX_PARTS);
            assert!(block.iter().map(|s| s.chars().count()).sum::<usize>() <= MAX_CHARS);
        }
        assert_eq!(plan.finish(&doc, &plan.blocks).unwrap().original, text);
        assert!(plan.finish(&doc, &plan.blocks[1..]).is_err());
    }

    #[test]
    fn rejects_inserted_structure_missing_extra_and_mismatched_parts() {
        let doc = parse("A\nB", Format::Text);
        let mut plan = Plan::new(&doc).unwrap();
        for bad in [
            "",
            " ",
            " текст",
            "текст ",
            "x\nx",
            "x\rx",
            "x\u{2028}x",
            "x\0",
            "x\t",
            "<i>x</i>",
            "x --> y",
            "[02:03]",
            "00:01:02,500",
            "&lt;",
            "{\\an8}",
            "\\N",
        ] {
            let block = vec![bad.to_owned(), "Б".to_owned()];
            assert!(validate(&plan.blocks[0], &block).is_err(), "{bad:?}");
            assert!(plan.finish(&doc, &[block]).is_err());
        }
        assert!(plan.finish(&doc, &[vec!["one".into()]]).is_err());
        assert!(plan.finish(&doc, &[vec!["one".into(); 3]]).is_err());
        assert!(
            plan.finish(&parse("C\nD", Format::Text), &plan.blocks)
                .is_err()
        );
        plan.blocks[0][0] = "other".into();
        assert!(plan.finish(&doc, &plan.blocks).is_err());
        assert!(Plan::new(&parse("[00:00:00.123] <i></i>", Format::Text)).is_err());
    }
}
