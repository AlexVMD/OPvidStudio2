//! Offline translation modes and the CPU worker for CTranslate2.
use opvid2::export::Control;
use sentencepiece_rs::SentencePieceProcessor;
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::mpsc::{self, RecvTimeoutError},
    thread,
    time::{Duration, Instant},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum Local {
    Argos,
    Nllb,
    GemmaE4b,
    Gemma26b,
}
impl Local {
    pub const ALL: [Self; 4] = [Self::Argos, Self::Nllb, Self::GemmaE4b, Self::Gemma26b];
    pub fn gemma(self) -> bool {
        matches!(self, Self::GemmaE4b | Self::Gemma26b)
    }
    pub fn key(self) -> &'static str {
        match self {
            Self::Argos => "argos",
            Self::Nllb => "nllb-600m",
            Self::GemmaE4b => "gemma4-e4b-q4_0",
            Self::Gemma26b => "gemma4-26b-a4b-q4_0",
        }
    }
    pub fn parse(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.key() == key)
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Argos => "Argos",
            Self::Nllb => "NLLB-200",
            Self::GemmaE4b => "Gemma 4 E4B",
            Self::Gemma26b => "Gemma 4 26B A4B",
        }
    }
    pub fn model(self) -> &'static str {
        match self {
            Self::Argos => "Argos 1.9",
            Self::Nllb => "NLLB-200, 600M",
            Self::GemmaE4b | Self::Gemma26b => self.label(),
        }
    }
    pub fn missing(self) -> &'static str {
        match self {
            Self::Argos => "Не найден движок Argos или языковые пакеты. Проверьте установку.",
            Self::GemmaE4b | Self::Gemma26b => {
                "Для Gemma нужны файл модели Q4_0 и движок llama.cpp с CUDA."
            }
            Self::Nllb => "Для NLLB нужны тестовая сборка, модель 600M и адаптер CTranslate2.",
        }
    }
    pub fn direction(self) -> &'static str {
        match self {
            Self::Argos => "Для Argos выберите перевод с русского на английский или обратно.",
            Self::GemmaE4b | Self::Gemma26b => "Для Gemma выберите два разных языка из списка.",
            Self::Nllb => "Для NLLB выберите два разных языка из списка.",
        }
    }
    pub fn supports(self, from: &str, to: &str) -> bool {
        match self {
            Self::Argos => pair(from, to).is_some(),
            Self::Nllb | Self::GemmaE4b | Self::Gemma26b => {
                from != to && language(from).is_some() && language(to).is_some()
            }
        }
    }
    pub fn installed(self) -> bool {
        if self == Self::Nllb && !cfg!(debug_assertions) {
            return false;
        }
        if self.gemma() {
            return crate::gemma::installed(self);
        }
        let Ok(dir) = engine_dir() else {
            return false;
        };
        if !["ct2-bridge.exe", "ctranslate2.dll", "libiomp5md.dll"]
            .iter()
            .all(|f| dir.join(f).is_file())
        {
            return false;
        }
        crate::models::Id::for_local(self).usable()
    }
}
fn language(name: &str) -> Option<&'static str> {
    let index = crate::LANGUAGES.iter().position(|l| *l == name)?;
    Some(match crate::CODES[index] {
        "ru" => "rus_Cyrl",
        "en" => "eng_Latn",
        "uk" => "ukr_Cyrl",
        "de" => "deu_Latn",
        "fr" => "fra_Latn",
        "es" => "spa_Latn",
        "it" => "ita_Latn",
        "pt" => "por_Latn",
        "pl" => "pol_Latn",
        "tr" => "tur_Latn",
        "ja" => "jpn_Jpan",
        _ => return None,
    })
}
const MISSING: &str = "Не удалось загрузить локальный переводчик. Проверьте модель и адаптер.";
const BAD: &str = "Локальный переводчик не смог перевести фрагмент полностью. Попробуйте разделить длинный текст.";
const STOP: &str = "Локальный перевод отменён.";
type Result<T> = std::result::Result<T, &'static str>;
fn pair(from: &str, to: &str) -> Option<&'static str> {
    match (from, to) {
        ("Английский", "Русский") => Some("translate-en_ru-1_9"),
        ("Русский", "Английский") => Some("translate-ru_en-1_9"),
        _ => None,
    }
}
pub(crate) fn bin_dir() -> Result<PathBuf> {
    Ok(crate::speech::app_dir())
}
fn engine_dir() -> Result<PathBuf> {
    crate::updates::folder("ct2").map_or_else(root, Ok)
}
fn root() -> Result<PathBuf> {
    Ok(bin_dir()?.join("tools/argos"))
}
fn nllb_dir() -> Result<PathBuf> {
    // The research weights are never resolved from a release installation.
    if !cfg!(debug_assertions) {
        return Err(Local::Nllb.missing());
    }
    Ok(bin_dir()?.parent().ok_or(MISSING)?.join("qa11/nllb"))
}
struct Process(Child);
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
pub struct Engine {
    tokenizer: SentencePieceProcessor,
    _process: Process,
    send: mpsc::Sender<String>,
    responses: mpsc::Receiver<String>,
}

impl Engine {
    pub fn start(kind: Local, from: &str, to: &str, control: &Control) -> Result<Self> {
        if !kind.supports(from, to) {
            return Err(kind.direction());
        }
        if control.cancelled() {
            return Err(STOP);
        }
        let dir = engine_dir()?;
        let mut cmd = Command::new(dir.join("ct2-bridge.exe"));
        let tokenizer_path = match kind {
            Local::Argos => {
                if !kind.installed() {
                    return Err(kind.missing());
                }
                let model = root()?.join(pair(from, to).ok_or(kind.direction())?);
                cmd.arg(model.join("model"));
                model.join("sentencepiece.model")
            }
            Local::GemmaE4b | Local::Gemma26b => return Err(MISSING),
            Local::Nllb => {
                if !kind.installed() {
                    return Err(kind.missing());
                }
                let model = nllb_dir()?;
                cmd.arg(&model)
                    .arg(language(from).ok_or(kind.direction())?)
                    .arg(language(to).ok_or(kind.direction())?);
                model.join("sentencepiece.bpe.model")
            }
        };
        let tokenizer = SentencePieceProcessor::open(tokenizer_path).map_err(|_| kind.missing())?;
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        if control.cancelled() {
            return Err(STOP);
        }
        let mut process = Process(
            cmd.current_dir(&dir)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|_| MISSING)?,
        );
        let mut input = process.0.stdin.take().ok_or(MISSING)?;
        let mut output = BufReader::new(process.0.stdout.take().ok_or(MISSING)?);
        let (send, requests) = mpsc::channel::<String>();
        let (answers, responses) = mpsc::channel();
        thread::Builder::new()
            .name("ct2-io".into())
            .spawn(move || {
                for request in requests {
                    if writeln!(input, "{request}")
                        .and_then(|_| input.flush())
                        .is_err()
                    {
                        break;
                    }
                    let mut response = String::new();
                    if output
                        .by_ref()
                        .take(1024 * 1024 + 1)
                        .read_line(&mut response)
                        .is_err()
                        || !response.ends_with('\n')
                    {
                        break;
                    }
                    response.pop();
                    if answers.send(response).is_err() {
                        break;
                    }
                }
            })
            .map_err(|_| MISSING)?;
        Ok(Self {
            tokenizer,
            _process: process,
            send,
            responses,
        })
    }
    fn text(&self, text: &str, token: &Control) -> Result<String> {
        if token.cancelled() {
            return Err(STOP);
        }
        let pieces = self.tokenizer.encode(text).map_err(|_| BAD)?;
        if pieces.len() > 180 {
            let cut = split(text).ok_or(BAD)?;
            let (a, b) = text.split_at(cut);
            return Ok(format!(
                "{} {}",
                self.text(a.trim_end(), token)?,
                self.text(b.trim_start(), token)?
            ));
        }
        if pieces.is_empty()
            || pieces
                .iter()
                .any(|s| s.is_empty() || s.chars().any(|c| c.is_control() || c == ' '))
        {
            return Err(BAD);
        }
        self.send.send(pieces.join(" ")).map_err(|_| BAD)?;
        let start = Instant::now();
        loop {
            if token.cancelled() {
                return Err(STOP);
            }
            match self.responses.recv_timeout(Duration::from_millis(50)) {
                Ok(s) => {
                    let pieces: Vec<_> = s.split(' ').collect();
                    let decoded = self.tokenizer.decode(&pieces).map_err(|_| BAD)?;
                    if decoded.trim().is_empty() || decoded.contains('�') {
                        return Err(BAD);
                    }
                    return Ok(decoded.trim().to_owned());
                }
                Err(RecvTimeoutError::Timeout) if start.elapsed() < Duration::from_secs(90) => {
                    continue;
                }
                _ => return Err(BAD),
            }
        }
    }
    pub fn block(&self, block: &[String], token: &Control) -> Result<Vec<String>> {
        block.iter().map(|s| self.text(s, token)).collect()
    }
}
fn split(text: &str) -> Option<usize> {
    let middle = text.len() / 2;
    text.match_indices(char::is_whitespace)
        .map(|(i, _)| i)
        .filter(|&i| i > 0 && i + 1 < text.len())
        .min_by_key(|&i| {
            let sentence = text[..i].ends_with(['.', '?', '!', '…']);
            i.abs_diff(middle) + if sentence { 0 } else { middle / 2 }
        })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nllb_covers_distinct_known_languages_only() {
        let codes: std::collections::HashSet<_> = crate::LANGUAGES
            .into_iter()
            .map(|name| language(name).unwrap())
            .collect();
        assert_eq!(codes.len(), 11);
        for source in crate::LANGUAGES {
            for target in crate::LANGUAGES {
                assert_eq!(Local::Nllb.supports(source, target), source != target);
            }
            assert!(!Local::Nllb.supports("Авто", source));
            assert!(!Local::Nllb.supports(source, "unknown"));
        }
    }
    #[test]
    fn boundaries_and_cancellation() {
        assert_eq!(split("слово"), None);
        assert_eq!(split("Первое. Второе"), Some("Первое.".len()));
        let token = Control::default();
        assert!(matches!(
            Engine::start(Local::Argos,"Испанский", "Русский", &token),
            Err(e) if e==Local::Argos.direction()
        ));
        token.cancel();
        assert!(matches!(
            Engine::start(Local::Argos, "Русский", "Английский", &token),
            Err(STOP)
        ));
    }
    #[test]
    #[ignore = "Нужны подготовленные локальные модели Argos"]
    fn native_argos() {
        measure(Local::Argos)
    }
    #[test]
    #[ignore = "Исследовательская модель NLLB-200, CC BY-NC 4.0"]
    fn native_nllb() {
        measure(Local::Nllb)
    }
    fn measure(kind: Local) {
        for (from, to, lines) in [
            (
                "Английский",
                "Русский",
                [
                    "Good morning!",
                    "The first train arrives at noon.",
                    "The window is open.",
                ],
            ),
            (
                "Русский",
                "Английский",
                [
                    "Доброе утро!",
                    "Первый поезд прибывает в полдень.",
                    "Окно открыто.",
                ],
            ),
        ] {
            let token = Control::default();
            let start = Instant::now();
            let engine = Engine::start(kind, from, to, &token).unwrap();
            let input = lines.map(str::to_owned);
            let result = engine.block(&input, &token).unwrap();
            let first = start.elapsed();
            let warm = Instant::now();
            let repeated = engine.block(&input, &token).unwrap();
            eprintln!(
                "{kind:?} · {from} → {to}: {first:?}, повтор {:?}, {result:?}",
                warm.elapsed()
            );
            assert_eq!(result, repeated);
            let train = if to == "Русский" {
                "поезд"
            } else {
                "train"
            };
            assert!(result[1].to_lowercase().contains(train));
            token.cancel();
            assert_eq!(engine.block(&input, &token), Err(STOP));
        }
    }
}
