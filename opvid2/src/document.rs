//! A validated snapshot, independent of the file and of the preview length.
mod subtitles;
pub mod translation;
use crate::source::{Kind, LIMIT, Preview, Source};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{self, Read, Write},
};
use subtitles::Cue;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Format {
    Text,
    TimedText,
    Srt,
    Vtt,
}

impl std::fmt::Display for Format {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

impl Format {
    pub fn of(input: &Source) -> Option<Self> {
        match input.kind {
            Kind::Text => Some(Self::Text),
            Kind::Subtitles
                if input
                    .path
                    .extension()
                    .is_some_and(|s| s.eq_ignore_ascii_case("srt")) =>
            {
                Some(Self::Srt)
            }
            Kind::Subtitles => Some(Self::Vtt),
            _ => None,
        }
    }
    pub fn extension(self) -> &'static str {
        match self {
            Self::Text | Self::TimedText => "txt",
            Self::Srt => "srt",
            Self::Vtt => "vtt",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Text => "TXT",
            Self::TimedText => "TXT с метками",
            Self::Srt => "SRT",
            Self::Vtt => "VTT",
        }
    }
    pub const ALL: [Self; 4] = [Self::Srt, Self::Vtt, Self::Text, Self::TimedText];
}

#[derive(Debug)]
pub struct Document {
    fingerprint: [u8; 32],
    source: Format,
    original: String,
    cues: Vec<Cue>,
    keep_ids: bool,
    newline: &'static str,
    duration: u64,
}

impl Document {
    pub fn read(input: &Source, charset: &str) -> Result<Self, String> {
        Self::read_checked(input, charset, None)
    }

    pub fn read_checked(
        input: &Source,
        charset: &str,
        expected: Option<[u8; 32]>,
    ) -> Result<Self, String> {
        let decode = |data: &Preview| -> Result<String, String> {
            if expected.is_some_and(|hash| <[u8; 32]>::from(Sha256::digest(&data.raw)) != hash) {
                return Err("Результат изменён.".into());
            }
            data.decode(charset).map_err(String::from)
        };
        let format = Format::of(input).ok_or("Нужен документ или файл субтитров.")?;
        let preview = input.preview.as_ref().ok_or("Нет исходного текста.")?;
        let text = if preview.clipped {
            let changed = "Файл изменился. Откройте его заново.";
            let failure = "Не удалось прочитать весь документ. Проверьте доступ к файлу.";
            let mut file = File::open(&input.path).map_err(|_| failure)?;
            let unchanged = |file: &File| {
                file.metadata().is_ok_and(|m| {
                    m.is_file() && m.len() == input.bytes && m.modified().ok() == input.modified
                })
            };
            if !unchanged(&file) {
                return Err(changed.into());
            }
            let mut raw = Vec::new();
            raw.try_reserve_exact(
                usize::try_from(input.bytes).map_err(|_| "Слишком большой файл.")?,
            )
            .map_err(|_| "Недостаточно памяти для документа.")?;
            (&mut file)
                .take(input.bytes)
                .read_to_end(&mut raw)
                .map_err(|_| failure)?;
            if raw.len() as u64 != input.bytes
                || !unchanged(&file)
                || !raw.starts_with(&preview.raw)
            {
                return Err(changed.into());
            }
            decode(&Preview {
                raw,
                clipped: false,
            })?
        } else {
            decode(preview)?
        };
        Self::parse(text, format)
    }

    pub fn parse(original: String, source: Format) -> Result<Self, String> {
        if original.trim().is_empty() {
            return Err("В документе нет текста.".into());
        }
        let cues = match source {
            Format::Text => Vec::new(),
            Format::Srt | Format::Vtt => subtitles::parse(&original, source)?,
            Format::TimedText => return Err("TXT с метками доступен только при экспорте.".into()),
        };
        Ok(Self {
            fingerprint: Sha256::digest(original.as_bytes()).into(),
            source,
            duration: cues.iter().map(|cue| cue.end).max().unwrap_or(0),
            newline: if original.contains("\r\n") {
                "\r\n"
            } else {
                "\n"
            },
            keep_ids: source != Format::Vtt || subtitles::numeric_ids(&cues),
            original,
            cues,
        })
    }

    pub fn fingerprint(&self) -> [u8; 32] {
        self.fingerprint
    }

    pub fn format(&self) -> Format {
        self.source
    }
    pub fn count(&self) -> usize {
        self.cues.len()
    }
    pub fn duration_ms(&self) -> u64 {
        self.duration
    }

    /// Readable phrases with their start time. Text files are split by lines.
    pub fn phrases(&self) -> Vec<(Option<u64>, String)> {
        if self.source != Format::Text {
            return self
                .cues
                .iter()
                .map(|cue| {
                    (
                        Some(cue.start),
                        subtitles::readable(&self.original[cue.body.clone()]),
                    )
                })
                .collect();
        }
        self.original
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(|line| match subtitles::marked(line) {
                Some((time, rest)) => (Some(time), rest.to_owned()),
                None => (None, line.to_owned()),
            })
            .collect()
    }

    pub fn renumbers(&self, format: Format) -> bool {
        format == Format::Srt && !self.keep_ids
    }

    pub fn write(&self, format: Format, mut out: impl Write) -> io::Result<()> {
        if self.source == format {
            return out.write_all(self.original.as_bytes());
        }
        if self.source == Format::Text {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "В тексте нет временных меток.",
            ));
        }
        subtitles::convert(self, format, &mut out)
    }

    /// Use the same renderer for the UI and for the full export, stopping on the
    /// first write beyond the preview instead of formatting the entire document.
    pub fn preview(&self, format: Format) -> io::Result<(String, bool)> {
        let mut bytes = vec![0u8; LIMIT];
        let mut dst = bytes.as_mut_slice();
        let clipped = match self.write(format, &mut dst) {
            Ok(()) => false,
            Err(err) if err.kind() == io::ErrorKind::WriteZero => true,
            Err(err) => return Err(err),
        };
        let len = LIMIT - dst.len();
        let valid = std::str::from_utf8(&bytes[..len]).map_or_else(|e| e.valid_up_to(), str::len);
        bytes.truncate(valid);
        Ok((String::from_utf8(bytes).expect("validated UTF-8"), clipped))
    }
}

pub fn time(ms: u64) -> String {
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}
