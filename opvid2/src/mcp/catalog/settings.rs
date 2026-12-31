use super::{BAD, Preferences, Value, json, schema};
use crate::{CODES, LANGUAGES, document::Format, speech};

const FORMATS: [(&str, Format); 4] = [
    ("txt", Format::Text),
    ("timed", Format::TimedText),
    ("srt", Format::Srt),
    ("vtt", Format::Vtt),
];
const ENGINES: [(&str, &str); 2] = [("cpu", "CPU"), ("cuda", "CUDA")];
const UNITS: [(&str, &str); 2] = [("phrases", "Фразы"), ("words", "Слова")];
const FIELDS: [&str; 8] = [
    "video_language",
    "audio_language",
    "target",
    "format",
    "engine",
    "model",
    "unit",
    "threads",
];

pub(super) fn fields(output: bool) -> Value {
    let spoken: Vec<_> = CODES.into_iter().chain(["auto"]).collect();
    let mut object = schema(
        json!({
            "video_language":{"type":"string","enum":spoken},
            "audio_language":{"type":"string","enum":spoken},
            "target":{"type":"string","enum":CODES},
            "format":{"type":"string","enum":FORMATS.map(|(key,_)|key)},
            "engine":{"type":"string","enum":ENGINES.map(|(key,_)|key)},
            "model":{"type":"string","enum":speech::MODELS},
            "unit":{"type":"string","enum":UNITS.map(|(key,_)|key)},
            "threads":{"type":"integer","enum":speech::THREADS}
        }),
        if output { &FIELDS } else { &[] },
    );
    if !output {
        object["minProperties"] = json!(1);
    }
    object
}

fn encode<T: Eq>(options: &[(&'static str, T)], value: T) -> Result<&'static str, &'static str> {
    options
        .iter()
        .find(|(_, v)| *v == value)
        .map(|(k, _)| *k)
        .ok_or(BAD)
}
fn decode<T: Copy>(options: &[(&str, T)], value: &Value) -> Result<T, &'static str> {
    let code = value.as_str().ok_or(BAD)?;
    options
        .iter()
        .find(|(k, _)| *k == code)
        .map(|(_, v)| *v)
        .ok_or(BAD)
}
fn code(language: &str, auto: bool) -> Result<&'static str, &'static str> {
    if auto && language == "Авто" {
        return Ok("auto");
    }
    LANGUAGES
        .iter()
        .position(|&l| l == language)
        .map(|i| CODES[i])
        .ok_or(BAD)
}
fn language(v: &Value, auto: bool) -> Result<&'static str, &'static str> {
    let key = v.as_str().ok_or(BAD)?;
    if auto && key == "auto" {
        return Ok("Авто");
    }
    CODES
        .iter()
        .position(|&c| c == key)
        .map(|i| LANGUAGES[i])
        .ok_or(BAD)
}

pub(super) fn read(p: &Preferences) -> Result<Value, &'static str> {
    let s = p.speech;
    if !speech::MODELS.contains(&s.model) || !speech::THREADS.contains(&s.threads) {
        return Err(BAD);
    }
    Ok(json!({
        "video_language":code(p.video, true)?,
        "audio_language":code(p.audio, true)?,
        "target":code(p.target, false)?,
        "format":encode(&FORMATS, p.format)?,
        "engine":encode(&ENGINES, s.engine)?,
        "model":s.model,
        "unit":encode(&UNITS, s.unit)?,
        "threads":s.threads
    }))
}

pub(super) fn patch(p: &Preferences, args: &Value) -> Result<Preferences, &'static str> {
    let changes = args.as_object().filter(|v| !v.is_empty()).ok_or(BAD)?;
    let mut next = p.clone();
    for (key, v) in changes {
        match key.as_str() {
            "video_language" => next.video = language(v, true)?,
            "audio_language" => next.audio = language(v, true)?,
            "target" => next.target = language(v, false)?,
            "format" => next.format = decode(&FORMATS, v)?,
            "engine" => next.speech.engine = decode(&ENGINES, v)?,
            "unit" => next.speech.unit = decode(&UNITS, v)?,
            "model" => {
                let model = v.as_str().ok_or(BAD)?;
                next.speech.model = speech::MODELS
                    .into_iter()
                    .find(|&s| s == model)
                    .ok_or(BAD)?;
            }
            "threads" => {
                let n = v.as_u64().ok_or(BAD)?;
                next.speech.threads = speech::THREADS
                    .into_iter()
                    .find(|&t| u64::from(t) == n)
                    .ok_or(BAD)?;
            }
            _ => return Err(BAD),
        }
    }
    next.speech
        .validate_engine(changes.contains_key("engine"))?;
    Ok(next)
}
