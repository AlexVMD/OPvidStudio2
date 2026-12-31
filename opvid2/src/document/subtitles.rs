use super::{Document, Format, time};
use std::{
    io::{self, Write},
    ops::Range,
};

// Source IDs are optional and not necessarily unique. The vector index identifies a cue.
#[derive(Debug)]
pub(super) struct Cue {
    id: Option<String>,
    pub start: u64,
    pub end: u64,
    pub(super) body: Range<usize>,
}

fn timestamp(value: &str, kind: Format) -> Option<u64> {
    let (whole, fraction) = value.split_once(if kind == Format::Srt && value.contains(',') {
        ','
    } else {
        '.'
    })?;
    let mut parts = whole.rsplit(':');
    let sec = parts.next()?;
    let min = parts.next()?;
    let hours = match parts.next() {
        Some(h) => h,
        None if kind == Format::Vtt => "00",
        _ => return None,
    };
    if parts.next().is_some()
        || sec.len() != 2
        || min.len() != 2
        || hours.len() < 2
        || fraction.len() != 3
        || ![hours, min, sec, fraction]
            .iter()
            .all(|p| p.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let s = sec.parse::<u64>().ok()?;
    let m = min.parse::<u64>().ok()?;
    if s >= 60 || m >= 60 {
        return None;
    }
    hours
        .parse::<u64>()
        .ok()?
        .checked_mul(3_600_000)?
        .checked_add(m * 60_000 + s * 1000 + fraction.parse::<u64>().ok()?)
}

fn metadata(first: &str) -> bool {
    matches!(first, "STYLE" | "REGION" | "NOTE")
        || first.starts_with("NOTE ")
        || first.starts_with("NOTE\t")
}

pub(super) fn parse(raw: &str, kind: Format) -> Result<Vec<Cue>, String> {
    let mut cues = Vec::new();
    let mut block_start = None;
    let mut offset = 0;
    let mut first_block = true;
    let vtt = kind == Format::Vtt;
    for (i, part) in raw
        .split_inclusive('\n')
        .chain(std::iter::once(""))
        .enumerate()
    {
        let line = part.trim_end_matches(['\r', '\n']);
        let pos = offset;
        offset += part.len();
        if !line.trim().is_empty() {
            block_start.get_or_insert((pos, i + 1));
            continue;
        }
        let Some((start, number)) = block_start.take() else {
            continue;
        };
        let block = raw[start..pos].trim_end_matches(['\r', '\n']);
        let first = block.lines().next().unwrap_or_default();
        if first_block && vtt {
            if !(first == "WEBVTT" || first.starts_with("WEBVTT ") || first.starts_with("WEBVTT\t"))
                || block.contains("-->")
            {
                return Err(format!(
                    "Строка {number}. Нужен заголовок WEBVTT и пустая строка после него."
                ));
            }
            first_block = false;
            continue;
        }
        if vtt && metadata(first) {
            if block.contains("-->") {
                return Err(format!(
                    "Строка {number}. Отделите служебный блок пустой строкой."
                ));
            }
            continue;
        }
        let (id, rest, row) = if first.contains("-->") {
            (None, block, number)
        } else {
            if !vtt && !first.trim().bytes().all(|b| b.is_ascii_digit()) {
                return Err(format!("Строка {number}. Неверный номер реплики SRT."));
            }
            (
                Some(first.to_owned()),
                block.split_once('\n').map_or("", |p| p.1),
                number + 1,
            )
        };
        let (timing, body) = rest.split_once('\n').unwrap_or((rest, ""));
        let invalid = || {
            format!(
                "Строка {row}. Проверьте временной интервал реплики {}.",
                cues.len() + 1
            )
        };
        let (left, right) = timing.split_once("-->").ok_or_else(invalid)?;
        let start_time = timestamp(left.trim(), kind).ok_or_else(invalid)?;
        let mut tail = right.split_whitespace();
        let end = timestamp(tail.next().ok_or_else(invalid)?, kind).ok_or_else(invalid)?;
        if end <= start_time || tail.any(|v| !v.contains(':') || v.contains("-->")) {
            return Err(invalid());
        }
        if body.trim().is_empty() {
            return Err(format!("Строка {row}. У реплики нет текста."));
        }
        for (n, line) in body.lines().enumerate() {
            if line.contains("-->")
                && (vtt
                    || line
                        .split_once("-->")
                        .is_some_and(|(t, _)| timestamp(t.trim(), kind).is_some()))
            {
                return Err(format!(
                    "Строка {}. Разделите реплики пустой строкой.",
                    row + 1 + n
                ));
            }
        }
        let stop = start + block.len();
        cues.push(Cue {
            id,
            start: start_time,
            end,
            body: stop - body.len()..stop,
        });
    }
    if cues.is_empty() {
        return Err("В файле нет реплик с временными метками.".into());
    }
    Ok(cues)
}

/// One phrase without subtitle tags, line breaks inside it become spaces.
pub(super) fn readable(body: &str) -> String {
    let mut out = Vec::new();
    let _ = write_dialogue(body, Format::Text, &mut out);
    String::from_utf8_lossy(&out)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
/// A line of "TXT with marks": [00:00:01.000 – 00:00:02.000] text
pub(super) fn marked(line: &str) -> Option<(u64, &str)> {
    let (marks, text) = line.strip_prefix('[')?.split_once("] ")?;
    let start = marks.split(['–', '-']).next()?.trim();
    Some((timestamp(start, Format::Vtt)?, text))
}

pub(super) fn numeric_ids(cues: &[Cue]) -> bool {
    let mut ids = std::collections::HashSet::new();
    cues.iter().all(|cue| {
        cue.id.as_deref().is_some_and(|id| {
            id.bytes().all(|b| b.is_ascii_digit()) && ids.insert(id.trim_start_matches('0'))
        })
    })
}

pub(super) fn convert(doc: &Document, format: Format, out: &mut impl Write) -> io::Result<()> {
    let nl = doc.newline;
    if format == Format::Vtt {
        write!(out, "WEBVTT{nl}{nl}")?;
    }
    for (i, cue) in doc.cues.iter().enumerate() {
        let start = time(cue.start);
        let end = time(cue.end);
        match format {
            Format::Vtt | Format::Srt => {
                if i > 0 {
                    out.write_all(nl.as_bytes())?
                }
                match cue.id.as_deref() {
                    Some(id) if format == Format::Vtt || doc.keep_ids => write!(out, "{id}{nl}")?,
                    _ => write!(out, "{}{nl}", i + 1)?,
                }
                if format == Format::Srt {
                    write!(
                        out,
                        "{} --> {}{nl}",
                        start.replace('.', ","),
                        end.replace('.', ",")
                    )?;
                } else {
                    write!(out, "{start} --> {end}{nl}")?;
                }
            }
            Format::TimedText => write!(out, "[{start} – {end}] ")?,
            Format::Text => {}
        }
        let body = &doc.original[cue.body.clone()];
        if format == Format::Vtt {
            out.write_all(body.replace("-->", "--&gt;").as_bytes())?;
        } else if format == Format::Srt {
            let mut any = false;
            let mut line = Vec::new();
            for part in body.lines() {
                line.clear();
                write_dialogue(part, format, &mut line)?;
                if line.iter().all(u8::is_ascii_whitespace) {
                    continue;
                }
                if any {
                    out.write_all(nl.as_bytes())?
                }
                out.write_all(&line)?;
                any = true;
            }
            if !any {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("Реплика {} не содержит текста для SRT.", i + 1),
                ));
            }
        } else {
            write_dialogue(body, format, out)?;
        }
        if i + 1 < doc.cues.len()
            || doc.original.ends_with('\n')
            || matches!(format, Format::Text | Format::TimedText)
        {
            out.write_all(nl.as_bytes())?;
        }
    }
    Ok(())
}

// Only consume known subtitle tags. A comparison such as "2 < 3" is literal text.
fn write_dialogue(mut text: &str, format: Format, out: &mut impl Write) -> io::Result<()> {
    while let Some(p) = text.find(['<', '&']) {
        out.write_all(&text.as_bytes()[..p])?;
        text = &text[p..];
        if let Some(after) = text.strip_prefix('<')
            && let Some(close) = after.find(['>', '<', '\n'])
            && after.as_bytes()[close] == b'>'
        {
            let inner = &after[..close];
            let name = inner
                .trim_start_matches('/')
                .split([' ', '.'])
                .next()
                .unwrap_or("");
            if matches!(
                name,
                "b" | "i" | "u" | "s" | "c" | "v" | "lang" | "ruby" | "rt" | "font"
            ) || timestamp(inner, Format::Vtt).is_some()
            {
                if format == Format::Srt && matches!(name, "b" | "i" | "u" | "s" | "font") {
                    write!(out, "<{inner}>")?;
                } else if name == "v"
                    && !inner.starts_with('/')
                    && let Some((_, speaker)) = inner.split_once(' ')
                {
                    write!(out, "{}: ", speaker.trim())?;
                }
                text = &after[close + 1..];
                continue;
            }
        }
        if let Some((token, value)) = [
            ("&amp;", "&"),
            ("&lt;", "<"),
            ("&gt;", ">"),
            ("&nbsp;", "\u{a0}"),
            ("&lrm;", "\u{200e}"),
            ("&rlm;", "\u{200f}"),
        ]
        .into_iter()
        .find(|(token, _)| text.starts_with(token))
        {
            out.write_all(value.as_bytes())?;
            text = &text[token.len()..];
        } else {
            out.write_all(&text.as_bytes()[..1])?;
            text = &text[1..];
        }
    }
    out.write_all(text.as_bytes())
}
