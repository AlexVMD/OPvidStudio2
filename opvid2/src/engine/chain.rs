use super::*;
use crate::{convert, flow::Recipe, speech};

#[derive(Debug, Clone)]
pub struct Prepared {
    pub(crate) snapshot: Snapshot,
    description: Option<String>,
    next: Option<Arc<Recipe>>,
    pub(crate) input: Input,
}

fn unique(
    source: &Path,
    dir: Option<&Path>,
    suffix: &str,
    ext: &str,
) -> Result<PathBuf, &'static str> {
    let base = dir
        .or_else(|| source.parent())
        .ok_or("Нет папки для результата.")?;
    let stem = source
        .file_stem()
        .and_then(|v| v.to_str())
        .ok_or("Проверьте имя файла.")?;
    available_path(base, &format!("{stem}.{suffix}"), ext)
}
fn code(language: &str) -> &'static str {
    crate::LANGUAGES
        .iter()
        .position(|v| *v == language)
        .map(|i| crate::CODES[i])
        .unwrap_or("auto")
}
pub(crate) fn prepare(
    db: &Profile,
    job: Job,
    token: &Control,
) -> Result<Option<Arc<Prepared>>, &'static str> {
    let mut r = Arc::unwrap_or_clone(job.next.ok_or("Нет следующих этапов.")?);
    let (hash, detected) = db
        .result_info(job.id)
        .map_err(|_| "Нет контрольной суммы результата.")?;
    let path = job.snapshot.destination;
    let source = Arc::new(
        opvid2::source::open(path.clone())
            .map_err(|_| "Не удаётся открыть предыдущий результат.")?,
    );
    let mut snapshot = Snapshot {
        source: path.clone(),
        destination: PathBuf::new(),
        fingerprint: hash,
        format: r.format,
        language: r.language,
        target: r.target,
        charset: "UTF-8",
        speech: None,
        translation: None,
    };
    if r.conversion.is_some() || r.speech.is_some() {
        let guard = Arc::new(speech::open_locked(&source)?);
        let media = speech::inspect(&source, token)?;
        if media.fingerprint != hash {
            return Err("Медиафайл изменился. Откройте его отдельно.");
        }
        if let Some(settings) = r.conversion.take()
            && let Some(plan) = convert::plan(&path, settings, token)?
        {
            snapshot.destination = unique(&path, None, "видео", plan.ext)?;
            // Non-speech rows in the existing history schema require an explicit language.
            snapshot.language = job.snapshot.language;
            return Ok(Some(Arc::new(Prepared {
                snapshot,
                description: Some(plan.label.clone()),
                next: r.remaining(),
                input: Input::Conversion(guard, Arc::new(plan)),
            })));
        }
        if let Some(settings) = r.speech.take() {
            let track = match r.track.take() {
                Some(i) => media.tracks.get(i as usize),
                None => media.preferred(r.language),
            }
            .ok_or("В результате нет выбранной аудиодорожки.")?;
            let choice = speech::Selection {
                settings,
                stream: track.index,
            };
            snapshot.speech = Some(choice);
            snapshot.destination = unique(
                &path,
                r.transcript.as_deref(),
                &format!("речь.{}", code(r.language)),
                r.format.extension(),
            )?;
            let input = Input::Media(source, choice, r.language);
            return Ok(Some(Arc::new(Prepared {
                snapshot,
                description: None,
                next: r.remaining(),
                input,
            })));
        }
        return Ok(None);
    }
    let config = r.translation.ok_or("Нет настроек перевода.")?;
    if r.language == "Авто" {
        snapshot.language =
            detected.ok_or("Язык не определён. Откройте результат и укажите язык.")?;
    }
    if snapshot.language == r.target {
        return Err("Язык речи совпал с языком перевода. Расшифровка сохранена.");
    }
    if let Some(kind) = config.engine()
        && !kind.supports(snapshot.language, r.target)
    {
        return Err(kind.direction());
    }
    let doc = Document::read_checked(&source, "UTF-8", Some(hash))
        .map_err(|_| "Текст изменился или недоступен. Проверьте файл.")?;
    snapshot.format = doc.format();
    snapshot.fingerprint = doc.fingerprint();
    snapshot.destination = unique(
        &path,
        r.translated.as_deref(),
        code(r.target),
        snapshot.format.extension(),
    )?;
    snapshot.translation = Some(config);
    Ok(Some(Arc::new(Prepared {
        snapshot,
        description: None,
        next: None,
        input: Input::Document(Arc::new(doc)),
    })))
}

impl Queue {
    pub fn preparing(&self, id: i64) -> bool {
        self.preparing.as_ref().is_some_and(|p| p.0 == id)
    }
    pub fn can_continue(&self, job: &Job) -> bool {
        job.status == Status::Done
            && job.next.is_some()
            && !self.jobs.iter().any(|j| {
                j.parent == Some(job.id)
                    && (j.status.active() || matches!(j.status, Status::Done | Status::Unavailable))
            })
    }
}

pub(crate) struct Preparation {
    db: Arc<Profile>,
    job: Job,
    pub(crate) token: Arc<Control>,
}
pub type PreparedResult = Result<Option<Arc<Prepared>>, &'static str>;
impl Preparation {
    pub(crate) fn execute(self) -> PreparedResult {
        prepare(&self.db, self.job, &self.token)
    }
}
impl Queue {
    pub(crate) fn begin(&mut self, id: i64) -> Option<Preparation> {
        if self.active.is_some() || self.preparing.is_some() {
            return None;
        }
        let job = self.job(id).filter(|job| self.can_continue(job))?.clone();
        let db = self.profile.clone()?;
        let token = Arc::new(Control::default());
        self.log.record(Area::Chain, Outcome::Started, Some(id));
        self.preparing = Some((id, token.clone()));
        self.issues.remove(&id);
        Some(Preparation { db, job, token })
    }
    pub(crate) fn accept(
        &mut self,
        id: i64,
        result: PreparedResult,
        allowed: impl FnOnce(&crate::provider::Config) -> bool,
    ) -> Result<Option<Ticket>, &'static str> {
        // Callers without a verified instruction cannot run a custom style.
        self.accept_instruction(id, result, allowed, None)
    }
    pub(crate) fn accept_instruction(
        &mut self,
        id: i64,
        result: PreparedResult,
        allowed: impl FnOnce(&crate::provider::Config) -> bool,
        instruction: Option<([u8; 32], &str)>,
    ) -> Result<Option<Ticket>, &'static str> {
        if !self.preparing(id) {
            return Err("Подготовка этапа уже завершена.");
        }
        let (_, token) = self.preparing.take().unwrap();
        if token.cancelled() {
            self.log.record(Area::Chain, Outcome::Cancelled, Some(id));
            return Err("Подготовка отменена.");
        }
        let db = self.profile.as_ref().ok_or(PROFILE)?;
        let error = "Не удалось записать следующий этап в историю.";
        let ready = result.and_then(|item| {
            if let Some(item) = item {
                let Prepared {
                    snapshot,
                    description,
                    next,
                    input,
                } = Arc::unwrap_or_clone(item);
                if snapshot.translation.as_ref().is_some_and(|c| !allowed(c)) {
                    return Err(
                        "Подключение изменилось или занято. Проверьте переводчик перед отправкой.",
                    );
                }
                let custom = if snapshot.translation.as_ref()
                    .is_some_and(|c| c.style == crate::provider::STYLES[3])
                {
                    let expected = self.job(id)
                        .and_then(|job| job.next.as_ref())
                        .and_then(|recipe| recipe.instruction_revision);
                    instruction
                        .filter(|(revision, text)| Some(*revision) == expected && !text.trim().is_empty())
                        .map(|(_, text)| text)
                        .ok_or("Инструкция изменилась или недоступна. Откройте результат и проверьте перевод заново.")?
                } else {
                    ""
                };
                let job = db
                    .insert(snapshot, description, Some(id), next)
                    .map_err(|_| error)?;
                Ok(Some((job, input, custom)))
            } else {
                db.clear_next(id).map_err(|_| error)?;
                Ok(None)
            }
        });
        let outcome = match &ready {
            Ok(Some(_)) => Outcome::Done,
            Ok(None) => Outcome::Skipped,
            Err(e) => Outcome::from_error(e),
        };
        self.log.record(Area::Chain, outcome, Some(id));

        match ready {
            Ok(Some((job, input, custom))) => Ok(Some(self.schedule(job, input, custom, true))),
            Ok(None) => {
                if let Some(job) = self.jobs.iter_mut().find(|j| j.id == id) {
                    job.next = None;
                }
                Ok(None)
            }
            Err(e) => {
                self.issues.insert(id, e.into());
                Err(e)
            }
        }
    }
    /// Verify the previous artifact and reauthorize translation before inserting a child.
    pub fn resume(
        &mut self,
        id: i64,
        allowed: impl FnOnce(&crate::provider::Config) -> bool,
    ) -> Result<Option<Ticket>, &'static str> {
        let prep = self
            .begin(id)
            .ok_or("Этап нельзя продолжить или очередь занята.")?;
        self.accept(id, prep.execute(), allowed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::{Config, STYLES};

    #[test]
    fn custom_chain_requires_the_same_desktop_instruction_even_after_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample.en.txt");
        std::fs::write(&path, "Morning").unwrap();
        let revision = [17; 32];
        let text = "Сохрани слово Morning";
        let (db, _, _) = Profile::open(dir.path()).unwrap();
        let mut recipe = Recipe {
            translation: Some(Config {
                model: "fixture-model".into(),
                style: STYLES[3],
                ..Config::default()
            }),
            instruction_revision: None,
            language: "Английский",
            target: "Русский",
            format: crate::Format::Text,
            conversion: None,
            speech: None,
            track: None,
            transcript: None,
            translated: None,
        };
        assert!(
            db.enqueue_download(path.clone(), "TXT".into(), Some(Arc::new(recipe.clone())))
                .is_err()
        );
        recipe.instruction_revision = Some(revision);
        let id = db
            .enqueue_download(path.clone(), "TXT".into(), Some(Arc::new(recipe)))
            .unwrap()
            .id;
        db.mark(id, Status::Running, None).unwrap();
        db.mark(
            id,
            Status::Done,
            Some(crate::profile::file_hash(&path).unwrap()),
        )
        .unwrap();
        drop(db);
        let (mut queue, _) = Queue::open(dir.path()).unwrap();
        assert_eq!(
            queue
                .job(id)
                .unwrap()
                .next
                .as_ref()
                .unwrap()
                .instruction_revision,
            Some(revision)
        );
        // The mode used by a headless client must fail even when access is otherwise approved.
        assert!(queue.resume(id, |_| true).is_err());
        let mut attempt = |rev, value| {
            let prep = queue.begin(id).unwrap().execute();
            queue.accept_instruction(id, prep, |_| true, Some((rev, value)))
        };
        assert!(attempt([18; 32], text).is_err());
        assert!(attempt(revision, "  ").is_err());
        assert!(attempt(revision, text).unwrap().is_some());
        assert_eq!(queue.history().len(), 2);
        let work = queue.queue.front().unwrap();
        assert_eq!(work.translation.as_ref().unwrap().custom, text);
        let db = queue.profile.as_ref().unwrap();
        assert!(!format!("{:?}", db.history().unwrap()).contains(text));
        db.clear_next(id).unwrap();
        assert!(
            db.history()
                .unwrap()
                .iter()
                .find(|job| job.id == id)
                .unwrap()
                .next
                .is_none()
        );
    }
}
