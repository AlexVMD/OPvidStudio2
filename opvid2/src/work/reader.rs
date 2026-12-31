//! Text and translation of the selected material. Files are read in the
//! background, long ones are shown in parts.
use super::{run::MISSING, *};
use crate::{
    App, Message,
    document::{Document, time},
    io_job, source, translate,
    view::Phrase,
};
use iced::Task;

pub const PART: usize = 2000;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Key(i64, bool, Option<PathBuf>, Option<PathBuf>, &'static str);
#[derive(Default)]
pub struct Reader {
    key: Option<Key>,
    serial: u64,
    pub all: Arc<Vec<Phrase>>,
    pub rows: Arc<Vec<Phrase>>,
    pub error: Option<String>,
    pub loading: bool,
    shown: usize,
}
impl Reader {
    pub(super) fn clear(&mut self) {
        // Ignore any pending read of the previous material.
        *self = Self {
            serial: self.serial + 1,
            ..Default::default()
        };
    }
    pub fn rest(&self) -> usize {
        self.all.len() - self.rows.len()
    }
    pub fn more(&mut self) {
        self.shown += PART;
        self.cut();
    }
    fn cut(&mut self) {
        self.rows = if self.all.len() <= self.shown {
            self.all.clone()
        } else {
            Arc::new(self.all[..self.shown].to_vec())
        };
    }
    /// The whole column, not only the visible part.
    pub fn text(&self, translated: bool) -> String {
        self.all
            .iter()
            .filter_map(|p| {
                if translated {
                    p.translated.as_deref()
                } else {
                    Some(p.text.as_str())
                }
            })
            .collect::<Vec<_>>()
            .join("\r\n")
    }
}
#[derive(Debug)]
pub struct Pages {
    rows: Vec<Phrase>,
    saved: Option<(usize, usize)>,
}
fn stamp(ms: Option<u64>) -> String {
    ms.map(|ms| {
        let full = time(ms);
        let short = full.split([',', '.']).next().unwrap_or_default();
        short.strip_prefix("00:").unwrap_or(short).to_owned()
    })
    .unwrap_or_default()
}
fn open(path: PathBuf, charset: &str) -> Result<Document, String> {
    let file = source::open(path).map_err(|_| MISSING)?;
    Document::read(&file, charset)
}

impl App {
    /// Load the text of the open clip. `fresh` reads the same files again.
    pub(crate) fn read_text(&mut self, fresh: bool) -> Task<Message> {
        let two = self.work.clip == Stage::Translation;
        let Some(m) = self
            .work
            .current()
            .filter(|_| self.work.clip != Stage::Video)
        else {
            self.work.reader.key = None;
            return Task::none();
        };
        let Some(path) = m.text_path().map(Path::to_owned) else {
            self.work.reader.clear();
            return Task::none();
        };
        let translated = m.made[2].as_ref().filter(|_| two).map(|m| m.path.clone());
        let key = Key(
            m.id,
            two,
            Some(path.clone()),
            translated.clone(),
            m.charset(),
        );
        let same = self.work.reader.key.as_ref() == Some(&key);
        if same && !fresh {
            return Task::none();
        }
        let request = (two && translated.is_none() && (m.want[2] || m.saved.is_some()))
            .then(|| self.unfinished_translation(m));
        let root = self
            .session
            .engine
            .profile
            .as_ref()
            .map(|db| db.root.clone())
            .unwrap_or_default();
        let charset = m.charset();
        let reader = &mut self.work.reader;
        reader.serial += 1;
        reader.loading = true;
        if !same {
            reader.all = Arc::default();
            reader.rows = Arc::default();
            reader.error = None;
            reader.shown = PART;
        }
        reader.key = Some(key);
        let serial = reader.serial;
        Task::perform(
            io_job(move || {
                let doc = open(path, charset)?;
                let source = doc.phrases();
                let mut saved = None;
                let target = if let Some(path) = translated {
                    let result = open(path, "Авто")?.phrases();
                    result.into_iter().map(|p| Some(p.1)).collect()
                } else if let Some(request) = request {
                    match translate::saved(&root, &doc, &request) {
                        Ok((rows, done, all)) => {
                            saved = Some((done, all));
                            rows
                        }
                        Err(_) => vec![],
                    }
                } else {
                    vec![]
                };
                let mut target = target.into_iter();
                Ok(Arc::new(Pages {
                    rows: source
                        .into_iter()
                        .map(|(time, text)| Phrase {
                            time: stamp(time),
                            text,
                            translated: target.next().flatten(),
                        })
                        .collect(),
                    saved,
                }))
            }),
            move |r| Message::Work(Event::Read(serial, r.unwrap_or_else(|e| Err(e.to_owned())))),
        )
    }
    /// Saved blocks belong to the exact settings of this translation.
    pub(super) fn unfinished_translation(&self, m: &Material) -> translate::Request {
        let config = m.config(&self.session.prefs);
        translate::Request {
            resume: true,
            custom: if config.style == STYLES[3] {
                self.session.instruction().trim().to_owned()
            } else {
                String::new()
            },
            config,
            from: m.from,
            to: m.to,
        }
    }
    pub(super) fn text_read(&mut self, serial: u64, result: Result<Arc<Pages>, String>) {
        if serial != self.work.reader.serial {
            return;
        }
        let reader = &mut self.work.reader;
        reader.loading = false;
        let saved = match result {
            Ok(pages) => {
                reader.error = None;
                // The same text keeps the selection in the table.
                if *reader.all != pages.rows {
                    reader.all = Arc::new(pages.rows.clone());
                    reader.cut();
                }
                pages.saved
            }
            Err(e) => {
                reader.all = Arc::default();
                reader.rows = Arc::default();
                reader.error = Some(e);
                None
            }
        };
        if let Some(saved) = saved
            && self.work.active.is_none()
            && let Some(id) = self.work.selected
            && let Some(m) = self.work.get_mut(id)
        {
            let next = Some(saved).filter(|s| s.0 > 0 && m.want[2]);
            if m.saved != next {
                m.saved = next;
                self.keep(id);
            }
        }
    }
    /// The size of a new text for its clip: "SRT, 9 214 знаков".
    /// The translation is counted in the same way.
    pub(super) fn count_text(&self, id: i64, stage: Stage) -> Task<Message> {
        let Some(made) = self
            .work
            .get(id)
            .filter(|_| stage != Stage::Video)
            .and_then(|m| m.made[stage as usize].clone())
        else {
            return Task::none();
        };
        let job = made.job;
        Task::perform(
            io_job(move || {
                open(made.path, "Авто").ok().map(|doc| {
                    doc.phrases()
                        .iter()
                        .map(|p| p.1.chars().count())
                        .sum::<usize>()
                })
            }),
            move |n| Message::Work(Event::Counted(id, stage, job, n.ok().flatten())),
        )
    }
}
pub fn letters(n: usize) -> &'static str {
    match (n % 100, n % 10) {
        (11..=14, _) => "знаков",
        (_, 1) => "знак",
        (_, 2..=4) => "знака",
        _ => "знаков",
    }
}
