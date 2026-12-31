//! Saving a material. Unknown or damaged values fall back to the defaults, so a
//! list written by another version never blocks the profile.
use super::*;
use crate::{download::Selection, profile::materials::Record, source::CHARSETS, vault};
use serde_json::{Value, json};

fn one<T: Copy>(items: &[T], name: impl Fn(T) -> &'static str, v: &Value) -> Option<T> {
    let v = v.as_str()?;
    items.iter().copied().find(|x| name(*x) == v)
}
fn language(v: &Value) -> Option<&'static str> {
    one(&LANGUAGES, |x| x, v).or_else(|| (v == "Авто").then_some("Авто"))
}
fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_owned()
}
fn path(v: &Value) -> Option<PathBuf> {
    v.as_str().map(PathBuf::from).filter(|p| p.is_absolute())
}
impl Material {
    pub fn encode(&self) -> String {
        let kept = if self.picks.info.is_some() {
            Kept::of(&self.picks)
        } else {
            self.kept.clone()
        };
        json!({
            "kind": self.kind as u8,
            "title": self.title, "author": self.author, "site": self.site,
            "duration": self.duration, "name": self.name, "access": self.access,
            "folder": self.folder, "source": self.source, "silent": self.silent,
            "picks": [kept.kind, kept.video, kept.audio, kept.caption, kept.ext],
            "conversion": [self.conversion.container, self.conversion.mode,
                self.conversion.fallback, self.conversion.audio],
            "speech": [self.speech.engine, self.speech.model, self.speech.unit, self.speech.threads],
            "language": self.language, "track": self.track, "text": self.text_format.label(),
            "from": self.from, "to": self.to, "style": self.style,
            "translate_title": self.translate_title,
            "format": self.format.label(), "charset": self.charset,
            "redone": self.redone, "print": self.print,
            "want": self.want, "faults": self.faults, "saved": self.saved,
            "made": self.made.iter().map(|m| m.as_ref().map(|m| json!([m.job, m.path, m.note])))
                .collect::<Vec<_>>(),
        })
        .to_string()
    }
    pub fn decode(record: Record, prefs: &Preferences) -> Option<Self> {
        let v: Value = serde_json::from_str(&record.data).ok()?;
        let kind = [Kind::Link, Kind::Media, Kind::Doc]
            .get(v["kind"].as_u64()? as usize)
            .copied()?;
        let mut m = Self::new(kind, prefs);
        m.id = record.id;
        m.created = record.created;
        m.link = record
            .link
            .as_deref()
            .and_then(vault::link::open)
            .map(|s| s.expose().to_owned());
        m.cover = record
            .cover
            .as_deref()
            .and_then(crate::download::decode_cover);
        m.title = text(&v["title"]);
        m.author = text(&v["author"]);
        m.site = text(&v["site"]);
        m.access = text(&v["access"]);
        m.name = text(&v["name"]);
        m.duration = v["duration"].as_u64();
        m.folder = path(&v["folder"]);
        m.source = path(&v["source"]);
        m.silent = v["silent"] == true;
        let picks = &v["picks"];
        m.kept = Kept {
            kind: picks[0].as_u64().unwrap_or(0).min(4) as usize,
            video: text(&picks[1]),
            audio: picks[2]
                .as_array()
                .map(|a| a.iter().map(text).collect())
                .unwrap_or_default(),
            caption: picks[3][0]
                .as_str()
                .map(|code| (code.to_owned(), picks[3][1] == true)),
            ext: text(&picks[4]),
        };
        m.picks = Selection::default();
        let c = &v["conversion"];
        if let (Some(container), Some(mode), Some(fallback), Some(audio)) = (
            one(&convert::CONTAINERS, |x| x, &c[0]),
            one(&convert::MODES, |x| x, &c[1]),
            one(&convert::FALLBACKS, |x| x, &c[2]),
            one(&convert::AUDIO, |x| x, &c[3]),
        ) {
            let settings = convert::Settings {
                container,
                mode,
                fallback,
                audio,
            };
            if settings.validate().is_ok() {
                m.conversion = settings;
            }
        }
        let s = &v["speech"];
        if let (Some(engine), Some(model), Some(unit)) = (
            one(&speech::ENGINES, |x| x, &s[0]),
            one(&speech::MODELS, |x| x, &s[1]),
            one(&speech::UNITS, |x| x, &s[2]),
        ) {
            m.speech = speech::Settings {
                engine,
                model,
                unit,
                threads: speech::THREADS
                    .into_iter()
                    .find(|n| u64::from(*n) == s[3].as_u64().unwrap_or(8))
                    .unwrap_or(8),
            };
        }
        m.language = language(&v["language"]).unwrap_or(m.language);
        m.track = v["track"].as_u64().map(|n| n as usize);
        m.text_format = one(&Format::ALL, Format::label, &v["text"]).unwrap_or(m.text_format);
        m.format = one(&Format::ALL, Format::label, &v["format"]).unwrap_or(m.format);
        m.from = language(&v["from"]).unwrap_or(m.from);
        m.to = one(&LANGUAGES, |x| x, &v["to"]).unwrap_or(m.to);
        m.style = one(&STYLES, |x| x, &v["style"]).unwrap_or(m.style);
        m.translate_title = v["translate_title"].as_bool().unwrap_or(m.translate_title);
        m.charset = one(&CHARSETS, |x| x, &v["charset"]).unwrap_or(m.charset);
        m.redone = v["redone"].as_i64().unwrap_or(0);
        m.print = serde_json::from_value(v["print"].clone()).ok();
        for i in 0..3 {
            m.want[i] = v["want"][i] == true;
            m.faults[i] = v["faults"][i].as_str().map(str::to_owned);
            m.made[i] = path(&v["made"][i][1]).map(|path| Made {
                job: v["made"][i][0].as_i64().unwrap_or(0),
                path,
                note: text(&v["made"][i][2]),
            });
        }
        m.saved = v["saved"][0]
            .as_u64()
            .zip(v["saved"][1].as_u64())
            .map(|(a, b)| (a as usize, b as usize));
        Some(m)
    }
}
