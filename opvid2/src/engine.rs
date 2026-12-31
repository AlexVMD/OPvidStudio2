//! Single-owner queue shared by the desktop and non-graphical hosts.
//! The host grants access before enqueueing work. No RPC or windowing types here.
pub(crate) mod chain;
mod worker;
use crate::{
    diagnostics::{Area, Journal, Outcome},
    document::{Document, Format},
    export::{self, Control},
    flow::Recipe,
    profile::{Initial, Job, Preferences, Profile, Snapshot, Status},
    source::Source,
};
pub use chain::Prepared;
use std::{
    collections::{HashMap, VecDeque},
    io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use worker::Execution;
pub(crate) use worker::{available_path, explain};

#[derive(Debug, Clone)]
pub(crate) enum Input {
    Conversion(Arc<std::fs::File>, Arc<crate::convert::Plan>),
    Download(Arc<crate::download::Request>),
    Document(Arc<Document>),
    Media(
        Arc<opvid2::source::Source>,
        crate::speech::Selection,
        &'static str,
    ),
}

struct Work {
    ticket: Ticket,
    translation: Option<crate::translate::Request>,
    input: Input,
    path: PathBuf,
    format: Format,
}

/// Cancellation remains meaningful after publication starts: stop the next stage.
#[derive(Clone, Debug)]
pub struct Ticket {
    pub id: i64,
    pub(crate) area: Area,
    pub(crate) token: Arc<Control>,
    stop: Arc<AtomicBool>,
}
impl Ticket {
    pub fn cancel(&self) {
        self.stop.store(true, Ordering::Release);
        self.token.cancel();
    }
}
#[derive(Debug)]
pub struct Completion {
    pub id: i64,
    pub status: Status,
    pub result: Result<PathBuf, String>,
    pub has_next: bool,
}
/// An inspected local input. Bytes and settings are captured before queueing.
pub(crate) enum LocalInput {
    Document(Arc<Document>),
    Media(Arc<crate::speech::Media>, crate::speech::Selection),
}
pub struct FileJob {
    pub(crate) source: Arc<Source>,
    pub(crate) input: LocalInput,
    pub destination: PathBuf,
    pub format: Format,
    pub(crate) charset: &'static str,
    pub language: &'static str,
    pub target: &'static str,
    pub translation: Option<crate::provider::Config>,
}
pub fn target_language(language: &str, preferred: &'static str) -> &'static str {
    if language != preferred {
        preferred
    } else if language == "Русский" {
        "Английский"
    } else {
        "Русский"
    }
}

impl FileJob {
    /// Inspect a local video or audio track. The stream ID is the ffprobe index.
    pub fn transcription(
        path: PathBuf,
        destination: PathBuf,
        prefs: &Preferences,
        stream: Option<u32>,
        token: &Control,
    ) -> Result<Self, String> {
        let mut source = crate::source::open(std::path::absolute(path).map_err(explain)?)?;
        if source.kind.is_document() {
            return Err("Выберите аудио или видео.".into());
        }
        let media = crate::speech::inspect(&source, token)?;
        source.kind = media.kind;
        let language = if media.kind == crate::source::Kind::Audio {
            prefs.audio
        } else {
            prefs.video
        };
        let track = match stream {
            Some(index) => media.tracks.iter().find(|t| t.index == index),
            None => media.preferred(language),
        }
        .ok_or("Выбранная аудиодорожка недоступна.")?;
        let choice = crate::speech::Selection {
            stream: track.index,
            settings: prefs.speech,
        };
        Ok(Self {
            source: Arc::new(source),
            input: LocalInput::Media(Arc::new(media), choice),
            destination,
            format: prefs.format,
            charset: "Авто",
            language,
            target: target_language(language, prefs.target),
            translation: None,
        })
    }

    pub fn document(
        path: PathBuf,
        destination: PathBuf,
        format: Format,
        charset: &'static str,
    ) -> Result<Self, String> {
        let source = Arc::new(crate::source::open(
            std::path::absolute(path).map_err(explain)?,
        )?);
        let doc = Document::read(&source, charset)?;
        let language = crate::document_language(&source.path);
        Ok(Self {
            source,
            input: LocalInput::Document(Arc::new(doc)),
            destination,
            format,
            charset,
            language,
            target: target_language(language, "Русский"),
            translation: None,
        })
    }
}

#[derive(Default)]
pub struct Queue {
    pub(crate) profile: Option<Arc<Profile>>,
    pub(crate) jobs: Vec<Job>,
    pub(crate) log: Journal,
    pub(crate) issues: HashMap<i64, String>,
    pub(crate) progress: Option<(i64, usize, usize)>,
    pub(crate) warning: Option<&'static str>,
    queue: VecDeque<Work>,
    active: Option<Ticket>,
    preparing: Option<(i64, Arc<Control>)>,
}
const PROFILE: &str = "Профиль недоступен.";
const HISTORY: &str = "Не удалось добавить задачу в историю. Проверьте доступ к профилю и путь.";

impl Queue {
    pub fn open(dir: &Path) -> Result<(Self, Preferences), &'static str> {
        Profile::open(dir).map(Self::initialize)
    }
    pub fn load() -> Result<(Self, Preferences), &'static str> {
        Profile::load().map(Self::initialize)
    }
    pub(crate) fn initialize((profile, prefs, jobs): Initial) -> (Self, Preferences) {
        (
            Self {
                log: Journal::open(&profile),
                profile: Some(profile),
                jobs,
                ..Default::default()
            },
            prefs,
        )
    }
    pub fn history(&self) -> &[Job] {
        &self.jobs
    }
    pub fn job(&self, id: i64) -> Option<&Job> {
        self.jobs.iter().find(|j| j.id == id)
    }
    pub fn issue(&self, id: i64) -> Option<&str> {
        self.issues.get(&id).map(String::as_str)
    }
    pub fn warning(&self) -> Option<&'static str> {
        self.warning
    }
    pub fn journal(&self) -> &Journal {
        &self.log
    }
    pub fn result_hash(&self, id: i64) -> Option<[u8; 32]> {
        if self.job(id)?.status != Status::Done {
            return None;
        }
        self.profile.as_ref()?.result_info(id).ok().map(|r| r.0)
    }
    pub fn enqueue_file(
        &mut self,
        job: FileJob,
        next: Option<Arc<Recipe>>,
        custom: &str,
        resume: bool,
    ) -> Result<Ticket, String> {
        let FileJob {
            source,
            input,
            destination,
            format,
            charset,
            language,
            target,
            translation,
        } = job;
        let destination = export::destination(&destination, format).map_err(explain)?;
        let (input, fingerprint, speech) = match input {
            LocalInput::Document(doc) => {
                if !source.kind.is_document() || next.is_some() {
                    return Err("Проверьте тип документа и этапы.".into());
                }
                if let Some(c) = &translation
                    && (c.model.trim().is_empty()
                        || language == target
                        || !c.supports(language, target)
                        || c.style == crate::codex::STYLES[3] && custom.trim().is_empty())
                {
                    return Err("Проверьте язык, модель и инструкцию перевода.".into());
                }
                let fingerprint = doc.fingerprint();
                (Input::Document(doc), fingerprint, None)
            }
            LocalInput::Media(info, mut choice) => {
                if source.kind != info.kind
                    || !info.tracks.iter().any(|t| t.index == choice.stream)
                    || translation.is_some()
                {
                    return Err("Проверьте тип медиафайла и звуковую дорожку.".into());
                }
                if format == Format::Text {
                    choice.settings.unit = "Фразы";
                }
                if let Some(e) = info.installed.blocking_problem(choice.settings) {
                    return Err(e.into());
                }
                (
                    Input::Media(source.clone(), choice, language),
                    info.fingerprint,
                    Some(choice),
                )
            }
        };
        let snapshot = Snapshot {
            speech,
            translation,
            source: source.path.clone(),
            destination,
            fingerprint,
            format,
            charset,
            language,
            target,
        };
        let result = self
            .profile
            .as_ref()
            .ok_or(PROFILE)?
            .insert(snapshot, None, None, next);
        let job = self.register(result)?;
        Ok(self.schedule(job, input, custom, resume))
    }
    /// Queue a local conversion only if the selected settings require it.
    pub fn enqueue_conversion(
        &mut self,
        path: PathBuf,
        mut destination: PathBuf,
        settings: crate::convert::Settings,
        token: &Control,
    ) -> Result<Option<Ticket>, String> {
        let path = std::path::absolute(path).map_err(explain)?;
        let source = crate::source::open(path.clone())?;
        if source.kind.is_document() {
            return Err("Выберите видео.".into());
        }
        let guard = crate::speech::open_locked(&source)?;
        let Some(plan) = crate::convert::plan(&path, settings, token)? else {
            return Ok(None);
        };
        if destination.extension().is_none() {
            destination.set_extension(plan.ext);
        }
        if !destination
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case(plan.ext))
        {
            return Err("Выберите расширение итогового контейнера.".into());
        }
        let media = crate::speech::inspect(&source, token)?;
        let snapshot = Snapshot {
            speech: None,
            translation: None,
            source: path,
            destination,
            fingerprint: media.fingerprint,
            format: Format::Text,
            charset: "UTF-8",
            language: "Русский",
            target: "Английский",
        };
        let result = self.profile.as_ref().ok_or(PROFILE)?.insert(
            snapshot,
            Some(plan.label.clone()),
            None,
            None,
        );
        let job = self.register(result)?;
        Ok(Some(self.schedule(
            job,
            Input::Conversion(Arc::new(guard), Arc::new(plan)),
            "",
            false,
        )))
    }
    pub fn enqueue_download(
        &mut self,
        request: Arc<crate::download::Request>,
        mut path: PathBuf,
        next: Option<Arc<Recipe>>,
    ) -> Result<Ticket, String> {
        let ext = request.extension();
        if path.extension().is_none() {
            path.set_extension(ext);
        }
        if !path
            .extension()
            .is_some_and(|v| v.eq_ignore_ascii_case(ext))
        {
            return Err("Оставьте предложенное расширение файла.".into());
        }
        let result =
            self.profile
                .as_ref()
                .ok_or(PROFILE)?
                .enqueue_download(path, request.label(), next);
        let job = self.register(result)?;
        Ok(self.schedule(job, Input::Download(request), "", false))
    }
    fn register(&mut self, job: rusqlite::Result<Job>) -> Result<Job, String> {
        job.map_err(|_| {
            self.log.record(Area::History, Outcome::Failed, None);
            HISTORY.into()
        })
    }
    pub(crate) fn schedule(
        &mut self,
        job: Job,
        input: Input,
        custom: &str,
        resume: bool,
    ) -> Ticket {
        let area = match &input {
            Input::Conversion(..) => Area::Convert,
            Input::Download(_) => Area::Download,
            Input::Media(..) => Area::Speech,
            Input::Document(_) if job.snapshot.translation.is_some() => Area::Translate,
            Input::Document(_) => Area::Export,
        };
        let ticket = Ticket {
            id: job.id,
            area,
            token: Arc::default(),
            stop: Arc::default(),
        };
        self.log.record(area, Outcome::Queued, Some(job.id));
        let work = Work {
            ticket: ticket.clone(),
            input,
            format: job.snapshot.format,
            path: job.snapshot.destination.clone(),
            translation: crate::translate::Request::new(&job.snapshot, custom).map(|mut req| {
                req.resume = job.parent.is_some() || resume;
                req
            }),
        };
        if job.parent.is_some() {
            self.queue.push_front(work)
        } else {
            self.queue.push_back(work)
        }
        self.jobs.insert(0, job);
        ticket
    }
    pub fn pending(&self) -> usize {
        self.queue.len() + usize::from(self.active.is_some() || self.preparing.is_some())
    }
    pub fn progress(&mut self, id: i64, done: usize, total: usize) {
        if self.active.as_ref().is_some_and(|w| w.id == id) {
            self.progress = Some((id, done, total));
        }
    }
    fn status(&mut self, id: i64, status: Status) {
        if let Some(job) = self.jobs.iter_mut().find(|j| j.id == id) {
            job.status = status
        }
    }
    fn finish(&mut self, id: i64, status: Status) {
        self.status(id, status);
        if self
            .profile
            .as_ref()
            .is_none_or(|db| db.mark(id, status, None).is_err())
        {
            self.log.record(Area::History, Outcome::Failed, Some(id));
            self.warning =
                Some("История не обновлена. Проверьте свободное место и перезапустите OPvid.");
        }
    }
    pub fn active(&self) -> Option<&Ticket> {
        self.active.as_ref()
    }
    pub fn cancel(&mut self, id: i64) -> bool {
        if let Some((_, t)) = self.preparing.as_ref().filter(|p| p.0 == id) {
            t.cancel();
        } else if let Some(t) = self.active.as_ref().filter(|t| t.id == id) {
            t.cancel();
        } else if let Some(i) = self.queue.iter().position(|w| w.ticket.id == id)
            && let Some(work) = self.queue.remove(i)
        {
            work.ticket.cancel();
            self.log
                .record(work.ticket.area, Outcome::Cancelled, Some(id));
            self.finish(id, Status::Cancelled);
        } else {
            return false;
        }
        true
    }
    pub fn stop_all(&mut self) {
        if let Some((_, t)) = &self.preparing {
            t.cancel();
        }
        while let Some(w) = self.queue.front() {
            self.cancel(w.ticket.id);
        }
        if let Some(t) = &self.active {
            t.cancel();
        }
    }
    pub(crate) fn start(&mut self) -> Option<Execution> {
        if self.active.is_some() || self.preparing.is_some() {
            return None;
        }
        let db = self.profile.clone()?;
        while let Some(work) = self.queue.pop_front() {
            let id = work.ticket.id;
            if work.ticket.token.cancelled() {
                self.log
                    .record(work.ticket.area, Outcome::Cancelled, Some(id));
                self.finish(id, Status::Cancelled);
                continue;
            }
            self.log
                .record(work.ticket.area, Outcome::Started, Some(id));
            self.active = Some(work.ticket.clone());
            self.status(id, Status::Running);
            return Some(Execution { work, db });
        }
        None
    }
    pub(crate) fn complete(
        &mut self,
        id: i64,
        result: Result<PathBuf, String>,
    ) -> Option<Completion> {
        if self.active.as_ref()?.id != id {
            return None;
        }
        let work = self.active.take()?;
        let status = if result.is_ok() {
            Status::Done
        } else if work.token.cancelled() {
            Status::Cancelled
        } else {
            Status::Failed
        };
        self.progress = None;
        if status == Status::Failed
            && let Err(msg) = &result
        {
            self.issues.insert(id, msg.clone());
        }
        let outcome = match &result {
            Ok(_) => Outcome::Done,
            Err(_) if status == Status::Cancelled => Outcome::Cancelled,
            Err(e) => Outcome::from_error(e),
        };
        self.log.record(work.area, outcome, Some(id));
        self.finish(id, status);

        let has_next = status == Status::Done
            && !work.stop.load(Ordering::Acquire)
            && self.job(id).is_some_and(|job| job.next.is_some());
        Some(Completion {
            id,
            status,
            result,
            has_next,
        })
    }
    /// Blocking driver for a dedicated host worker. A continuation requires an explicit resume.
    pub fn run_next(&mut self, notify: impl Fn(i64, usize, usize)) -> Option<Completion> {
        self.run_next_with_models(notify, None)
    }
    pub(crate) fn run_next_with_models(
        &mut self,
        notify: impl Fn(i64, usize, usize),
        install: Option<&dyn Fn(crate::models::Progress)>,
    ) -> Option<Completion> {
        let task = self.start()?;
        let id = task.id();
        let result = task.execute_with_models(|done, total| notify(id, done, total), install);

        self.complete(id, result)
    }
}
