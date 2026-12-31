//! Telegram TinyASR. FFmpeg produces headerless mono PCM, 16 kHz signed LE.
use super::*;
use crate::models::{self, Id, Progress};
use flate2::read::GzDecoder;
use std::io::Seek;
use tinyasr::{Files, Models, Transcription, Word};

const FILE_ERROR: &str = "Не удалось прочитать подготовленную аудиодорожку.";
const MODEL_ERROR: &str = "Ошибка пакета TinyASR. Проверьте файлы в разделе «Локальные модели».";
pub(crate) const PACK_ERROR: &str = "Нет языкового пакета TinyASR. Установите его в разделе «Локальные модели» или разрешите загрузку.";
const LANGUAGE_ERROR: &str =
    "Язык не поддерживается TinyASR. Выберите Whisper или укажите язык речи.";
const SECOND: usize = 32000;

pub(super) fn pack(lang: &str) -> Result<Id> {
    Ok(match lang {
        "ru" | "en" | "uk" => Id::TinyAsr,
        "de" | "fr" => Id::TinyFrDe,
        "es" | "it" | "pt" => Id::TinyLatin,
        "ja" => Id::TinyJa,
        "pl" => Id::TinyPl,
        "tr" => Id::TinyTr,
        _ => return Err(LANGUAGE_ERROR),
    })
}

// Check the exact compressed bytes passed to the in-process decoder, including
// for externally managed speech folders. No uncompressed weights on disk.
fn load(id: Id, index: usize) -> Result<Vec<u8>> {
    let spec = &id.assets()[index].file;
    let mut compressed = Vec::with_capacity(spec.size as usize);
    File::open(runtime().join("models").join(spec.path))
        .and_then(|file| file.take(spec.size + 1).read_to_end(&mut compressed))
        .map_err(|_| MODEL_ERROR)?;
    if compressed.len() as u64 != spec.size
        || format!("{:x}", Sha256::digest(&compressed)) != spec.sha
    {
        return Err(MODEL_ERROR);
    }
    let mut bytes = Vec::new();
    const LIMIT: u64 = 128 * 1024 * 1024;
    GzDecoder::new(&compressed[..])
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| MODEL_ERROR)?;
    if bytes.len() as u64 > LIMIT {
        return Err(MODEL_ERROR);
    }
    Ok(bytes)
}

fn pcm(file: &mut File, buffer: &mut [u8]) -> Result<Vec<f32>> {
    file.read_exact(buffer).map_err(|_| FILE_ERROR)?;
    Ok(buffer
        .chunks_exact(2)
        .map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.)
        .collect())
}

fn detect(
    file: &mut File,
    mut size: u64,
    vad: &[u8],
    threads: usize,
    token: &Control,
) -> Result<&'static str> {
    let mut lid =
        tinyasr::lid::Model::from_bytes(&load(Id::TinyAsr, 2)?).map_err(|_| MODEL_ERROR)?;
    lid.set_vad(vad).map_err(|_| MODEL_ERROR)?;
    lid.set_threads(threads);
    let mut buf = vec![0; SECOND * 30];
    while size >= 1024 {
        if token.cancelled() {
            return Err(CANCEL);
        }
        let n = size.min(buf.len() as u64) as usize;
        let samples = pcm(file, &mut buf[..n])?;
        if let Some((code, _)) = lid.detect(&samples, &[]) {
            file.rewind().map_err(|_| FILE_ERROR)?;
            return crate::CODES
                .into_iter()
                .find(|c| *c == code)
                .ok_or(LANGUAGE_ERROR);
        }
        size -= n as u64;
    }
    Err(NO_SPEECH)
}

type Cue = (u64, u64, String);
fn add(cues: &mut Vec<Cue>, word: Word, duration: u64, phrases: bool) {
    // Some Japanese segments already end in a full stop before the
    // decoder appends its ASCII stop.
    let mut text = word.text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.ends_with("。.") {
        text.pop();
    }
    if text.is_empty() {
        return;
    }
    let start = ((word.start * 1000.).round() as u64).max(cues.last().map_or(0, |c| c.1));
    let end = ((word.end * 1000.).round() as u64)
        .max(start.saturating_add(1))
        .min(duration);
    if let Some((from, to, line)) = cues.last_mut()
        && (end <= start
            || (phrases
                && start - *to < 600
                && end - *from <= 6000
                && !line.ends_with(['.', '?', '!', '。', '？', '！', '…'])
                && line.chars().count() + text.chars().count() + usize::from(!word.join) <= 76))
    {
        if !word.join {
            line.push(' ');
        }
        line.push_str(&text);
        *to = end;
    } else if end > start {
        cues.push((start, end, text));
    }
}

pub(super) fn recognize(
    path: &Path,
    cfg: Settings,
    lang: &'static str,
    token: &Control,
    progress: impl Fn(usize),
    install: Option<&dyn Fn(Progress)>,
) -> Result<(Document, Option<&'static str>)> {
    if token.cancelled() {
        return Err(CANCEL);
    }
    let mut file = File::open(path).map_err(|_| FILE_ERROR)?;
    let size = file.metadata().map_err(|_| FILE_ERROR)?.len();
    if size == 0 || size % 2 != 0 {
        return Err(FILE_ERROR);
    }
    let threads = cfg.threads.clamp(1, 16) as usize;
    let vad = load(Id::TinyAsr, 1)?;
    let code = if lang == "auto" {
        detect(&mut file, size, &vad, threads, token)?
    } else {
        lang
    };
    let id = pack(code)?;
    if id != Id::TinyAsr && !id.ready_at(&runtime().join("models")) {
        models::install_speech_asset(id, token, install.ok_or(PACK_ERROR)?)?;
    }
    if token.cancelled() {
        return Err(CANCEL);
    }
    let mut model = Models::load(Files {
        asr: &load(id, 0)?,
        vad: &vad,
    })
    .map_err(|_| MODEL_ERROR)?;
    model.set_threads(threads);
    let beam = if cfg.model == "tinyasr-fast" { 1 } else { 4 };
    let mut tx = Transcription::new(&model, code, beam).map_err(|_| LANGUAGE_ERROR)?;
    let mut buffer = vec![0; SECOND];
    let mut cues = Vec::new();
    let mut done = 0;
    let mut last = 5;
    while done < size {
        if token.cancelled() {
            return Err(CANCEL);
        }
        let n = (size - done).min(SECOND as u64) as usize;
        tx.push(&pcm(&mut file, &mut buffer[..n])?);
        done += n as u64;
        if done == size {
            tx.finish();
        }
        for group in tx.by_ref() {
            if token.cancelled() {
                return Err(CANCEL);
            }
            for word in group {
                add(&mut cues, word, size / 32, cfg.unit == "Фразы");
            }
        }
        let pct = 6 + (done * 92 / size) as usize;
        if pct != last {
            progress(pct);
            last = pct;
        }
    }
    if token.cancelled() {
        return Err(CANCEL);
    }
    timing::document(cues, spoken_language(code))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn both_modes_share_weights_and_do_not_need_whisper() {
        let mut cfg = Settings {
            engine: "CUDA",
            ..Default::default()
        };
        let installed = Installed {
            engines: vec![],
            models: vec!["tinyasr", "tinyasr-fast"],
            vad: false,
            ffmpeg: true,
        };
        for model in ["tinyasr", "tinyasr-fast"] {
            cfg.choose_model(model);
            assert_eq!(cfg.engine, "CPU");
            assert_eq!(model_id(model), Some(Id::TinyAsr));
            assert_eq!(installed.problem(cfg), None);
        }
        for code in crate::CODES {
            assert!(pack(code).unwrap().tinyasr_pack());
        }
        assert!(pack("unknown").is_err());
    }
    #[test]
    fn japanese_stop_is_preserved_once() {
        let mut cues = Vec::new();
        add(
            &mut cues,
            Word {
                text: "東京。.".into(),
                start: 0.,
                end: 1.,
                join: false,
            },
            1000,
            true,
        );
        assert_eq!(cues[0].2, "東京。");
    }

    #[test]
    fn cues_honor_pauses_joins_and_word_mode() {
        for phrases in [true, false] {
            let mut cues = Vec::new();
            for (text, start, end, join) in [
                ("Раз", 0., 0.4, false),
                ("два", 0.3, 0.7, false),
                ("!", 0.7, 0.8, true),
                ("Три", 0.9, 1., false),
                ("четыре", 2., 2.7, false),
            ] {
                add(
                    &mut cues,
                    Word {
                        text: text.into(),
                        start,
                        end,
                        join,
                    },
                    2500,
                    phrases,
                );
            }
            assert_eq!(cues.len(), if phrases { 3 } else { 5 });
            assert_eq!(cues[0].2, if phrases { "Раз два!" } else { "Раз" });
            assert!(cues.windows(2).all(|w| w[0].1 <= w[1].0));
            assert_eq!(cues.last().unwrap().1, 2500);
            timing::document(cues, None).unwrap();
        }
    }
}
