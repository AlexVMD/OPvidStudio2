//! Local inputs. No UI, networking or writing to the source.
use encoding_rs::{DecoderResult, Encoding, UTF_8, UTF_16BE, UTF_16LE, WINDOWS_1251};
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

pub const LIMIT: usize = 65_536;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Video,
    Audio,
    Text,
    Subtitles,
}

pub const TYPES: &[(Kind, &str, &[&str])] = &[
    (
        Kind::Video,
        "Видео",
        &["mp4", "mkv", "webm", "mov", "avi", "m4v", "mpeg", "mpg"],
    ),
    (
        Kind::Audio,
        "Аудио",
        &["mp3", "m4a", "wav", "flac", "ogg", "aac", "opus"],
    ),
    (
        Kind::Text,
        "Текст",
        &[
            "txt", "md", "log", "csv", "json", "xml", "yml", "yaml", "ini",
        ],
    ),
    (Kind::Subtitles, "Субтитры", &["srt", "vtt"]),
];

impl Kind {
    pub fn of(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        TYPES
            .iter()
            .find(|(_, _, exts)| exts.contains(&ext.as_str()))
            .map(|item| item.0)
    }

    pub fn is_document(self) -> bool {
        matches!(self, Self::Text | Self::Subtitles)
    }
}

#[derive(Debug, Clone)]
pub struct Source {
    pub path: PathBuf,
    pub kind: Kind,
    pub bytes: u64,
    pub modified: Option<std::time::SystemTime>,
    pub preview: Option<Preview>,
}

#[derive(Debug, Clone)]
pub struct Preview {
    pub raw: Vec<u8>,
    pub clipped: bool,
}

pub const CHARSETS: [&str; 5] = ["Авто", "UTF-8", "Windows-1251", "UTF-16 LE", "UTF-16 BE"];

impl Preview {
    pub fn decode(&self, choice: &str) -> Result<String, &'static str> {
        let bom = Encoding::for_bom(&self.raw);
        let encoding = match choice {
            "Авто" => bom.map_or(UTF_8, |b| b.0),
            "UTF-8" => UTF_8,
            "Windows-1251" => WINDOWS_1251,
            "UTF-16 LE" => UTF_16LE,
            "UTF-16 BE" => UTF_16BE,
            _ => return Err("Выберите кодировку."),
        };
        let start = match bom {
            Some((found, n)) if found == encoding => n,
            Some(_) => return Err("Кодировка не совпадает с меткой файла. Выберите «Авто»."),
            None => 0,
        };
        let bytes = &self.raw[start..];
        let mut decoder = encoding.new_decoder_without_bom_handling();
        let mut text = String::new();
        let capacity = decoder
            .max_utf8_buffer_length_without_replacement(bytes.len())
            .ok_or("Слишком большой документ.")?;
        text.try_reserve_exact(capacity)
            .map_err(|_| "Недостаточно памяти для документа.")?;
        // A truncated prefix may end in the middle of a character.
        let (status, _) =
            decoder.decode_to_string_without_replacement(bytes, &mut text, !self.clipped);
        if status != DecoderResult::InputEmpty || text.contains('\0') {
            return Err("Не удалось прочитать текст. Проверьте кодировку файла.");
        }
        if text.trim().is_empty() && !self.clipped {
            return Err("В документе нет текста.");
        }
        Ok(text)
    }
}

pub fn open(path: PathBuf) -> Result<Source, &'static str> {
    let kind = Kind::of(&path)
        .ok_or("Формат не поддерживается. Выберите видео, аудио, текст или субтитры.")?;
    let file = File::open(&path)
        .map_err(|_| "Не удалось открыть файл. Проверьте путь и права доступа.")?;
    let info = file
        .metadata()
        .map_err(|_| "Не удалось получить сведения о файле.")?;
    if !info.is_file() || info.len() == 0 {
        return Err("Выберите непустой файл.");
    }
    let preview = if kind.is_document() {
        let mut raw = Vec::new();
        file.take(LIMIT as u64 + 1)
            .read_to_end(&mut raw)
            .map_err(|_| "Не удалось прочитать документ.")?;
        let clipped = raw.len() > LIMIT;
        raw.truncate(LIMIT);
        Some(Preview { raw, clipped })
    } else {
        None
    };
    Ok(Source {
        path,
        kind,
        bytes: info.len(),
        modified: info.modified().ok(),
        preview,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn preview(data: &[u8]) -> Preview {
        Preview {
            raw: data.to_vec(),
            clipped: false,
        }
    }

    #[test]
    fn accepts_logs_with_terminal_escapes_without_executing_them() {
        let log = "\x1b[32mУспех\x1b[0m";
        assert_eq!(preview(log.as_bytes()).decode("Авто").unwrap(), log);
    }

    #[test]
    fn routes_every_filter_and_rejects_disguised_files() {
        let groups = [
            (Kind::Video, "mp4 mkv webm mov avi m4v mpeg mpg"),
            (Kind::Audio, "mp3 m4a wav flac ogg aac opus"),
            (Kind::Text, "txt md log csv json xml yml yaml ini"),
            (Kind::Subtitles, "srt vtt"),
        ];
        let mut count = 0;
        for (kind, extensions) in groups {
            for ext in extensions.split_whitespace() {
                let name = format!("Мой фильм.01.{}", ext.to_uppercase());
                assert_eq!(Kind::of(Path::new(&name)), Some(kind));
                count += 1;
            }
        }
        assert_eq!(TYPES.iter().map(|item| item.2.len()).sum::<usize>(), count);
        for name in ["film.mp4.exe", "Без расширения", ".mp4", "clip."] {
            assert_eq!(Kind::of(Path::new(name)), None);
        }
    }

    #[test]
    fn encodings_roundtrip_without_replacement() {
        let value = "Привет\r\nМосква";
        let (legacy, _, _) = WINDOWS_1251.encode(value);
        assert!(preview(&legacy).decode("Авто").is_err());
        assert_eq!(preview(&legacy).decode("Windows-1251").unwrap(), value);
        for (choice, le) in [("UTF-16 LE", true), ("UTF-16 BE", false)] {
            let bytes: Vec<u8> = value
                .encode_utf16()
                .flat_map(|c| if le { c.to_le_bytes() } else { c.to_be_bytes() })
                .collect();
            assert_eq!(preview(&bytes).decode(choice).unwrap(), value);
            let bom = if le { [255, 254] } else { [254, 255] };
            assert_eq!(
                preview(&[bom.as_slice(), &bytes].concat())
                    .decode("Авто")
                    .unwrap(),
                value
            );
        }
        assert_eq!(
            preview(format!("\u{feff}{value}").as_bytes())
                .decode("Авто")
                .unwrap(),
            value
        );
        for bad in [b"bad\xff".as_slice(), b"\0", b" \r\n", b"\xf0\x9f"] {
            assert!(preview(bad).decode("Авто").is_err());
        }
    }

    #[test]
    fn read_only_and_bounded() {
        let dir = std::env::temp_dir().join(format!("opvid2-read-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("Проверка.1.SRT");
        assert!(open(path.clone()).is_err());
        std::fs::write(&path, []).unwrap();
        assert!(open(path.clone()).is_err());
        let data = "a".repeat(LIMIT - 1) + "я!";
        std::fs::write(&path, &data).unwrap();
        let input = open(path.clone()).unwrap();
        let part = input.preview.unwrap();
        assert!(part.clipped);
        assert_eq!(part.raw.len(), LIMIT);
        assert_eq!(part.decode("Авто").unwrap().len(), LIMIT - 1);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), data);
        let media = dir.join("проверка.MP4");
        std::fs::rename(&path, &media).unwrap();
        assert!(open(media.clone()).unwrap().preview.is_none());
        std::fs::remove_file(media).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
}
