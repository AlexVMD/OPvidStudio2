//! Model maintenance runs independently of document selection and the media queue.
mod catalog;
mod engines;
mod storage;
pub(crate) mod transfer;
#[cfg(feature = "desktop")]
use crate::{App, Message, Page, io_job};
use crate::{Local, speech};
pub use catalog::{ALL, Id};
#[cfg(feature = "desktop")]
use iced::Task;
use opvid2::export::Control;
#[cfg(feature = "desktop")]
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
pub use storage::{Info, available};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    Install,
    Verify,
    Remove,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Download,
    Verify,
    Extract,
}
#[derive(Debug, Clone, Copy)]
pub struct Progress {
    pub file: &'static str,
    pub phase: Phase,
    pub done: u64,
    pub total: u64,
}
#[cfg(feature = "desktop")]
#[derive(Debug, Clone)]
pub enum Event {
    Open(bool),
    Back,
    Ask(Id),
    AskInstall(Id),
    Dismiss,
    Start(Id, Operation),
    Cancel,
    Progress(Arc<Control>, Progress),
    Finished(Arc<Control>, Result<(), &'static str>),
}
/// Runs in the media worker. Id::run includes Silero if both files are missing.
pub(crate) fn prepare_speech(
    cfg: speech::Settings,
    token: &Control,
    report: &dyn Fn(Progress),
) -> Result<(), String> {
    let state = speech::Installed::scan();
    if let Some(error) = state.blocking_problem(cfg) {
        return Err(error.into());
    }
    let Some(id) = state.missing(cfg) else {
        return Ok(());
    };
    install_speech_asset(id, token, report).map_err(|error| format!("{} · {error}", id.label()))?;
    if let Some(reason) = speech::Installed::scan().problem(cfg) {
        return Err(format!("{} · {reason}", id.label()));
    }
    Ok(())
}
pub(crate) fn install_speech_asset(
    id: Id,
    token: &Control,
    report: &dyn Fn(Progress),
) -> Result<(), &'static str> {
    if token.cancelled() {
        return Err("Транскрибация отменена.");
    }
    let mut previous = None;
    id.run(Operation::Install, token, &mut |p| {
        let step = (p.file, p.phase, p.percent());
        if previous != Some(step) {
            previous = Some(step);
            report(p);
        }
    })
}
impl Progress {
    pub(crate) fn is_silero(self) -> bool {
        self.file == Id::Silero.assets()[0].file.path
    }
    pub(crate) fn percent(self) -> usize {
        (self.done.saturating_mul(100) / self.total.max(1)).min(100) as usize
    }
}
impl Id {
    pub fn needs_consent(self) -> bool {
        matches!(self, Self::Argos | Self::E4b | Self::MoE)
    }
    pub fn local(self) -> Option<Local> {
        match self {
            Self::Argos => Some(Local::Argos),
            Self::Nllb => Some(Local::Nllb),
            Self::E4b => Some(Local::GemmaE4b),
            Self::MoE => Some(Local::Gemma26b),
            _ => None,
        }
    }
    pub fn for_local(k: Local) -> Self {
        match k {
            Local::Argos => Id::Argos,
            Local::Nllb => Id::Nllb,
            Local::GemmaE4b => Id::E4b,
            Local::Gemma26b => Id::MoE,
        }
    }
    pub fn inspect(self) -> Result<Info, &'static str> {
        storage::inspect_model(self, &storage::folder(self)?)
    }
    pub fn usable(self) -> bool {
        self.inspect().is_ok_and(|i| i.complete)
    }
    /// Blocking operation on pinned files only. The host must confirm removal
    /// and exclude conflicting jobs (see `used_by`) before modifying a model.
    pub fn run(
        self,
        op: Operation,
        token: &Control,
        notify: &mut impl FnMut(Progress),
    ) -> Result<(), &'static str> {
        let folder = storage::folder(self)?;
        let add_vad = op == Operation::Install
            && self.whisper()
            && !storage::inspect(&folder, Self::Silero.assets())?.complete;
        self.run_in(&folder, op, add_vad, token, notify)
    }
    fn run_in(
        self,
        folder: &std::path::Path,
        op: Operation,
        add_vad: bool,
        token: &Control,
        notify: &mut impl FnMut(Progress),
    ) -> Result<(), &'static str> {
        let mut assets = Vec::new();
        if add_vad && op == Operation::Install && self.whisper() {
            assets.extend_from_slice(Self::Silero.assets());
        }
        assets.extend_from_slice(self.assets());
        storage::run_model(self, folder, &assets, op, token, notify)
    }
    fn uses_speech(self, settings: speech::Settings) -> bool {
        if settings.is_tinyasr() {
            return self.tinyasr_pack();
        }
        self == Self::Silero || speech::model_id(settings.model) == Some(self)
    }
    pub(crate) fn tinyasr_pack(self) -> bool {
        matches!(
            self,
            Self::TinyAsr
                | Self::TinyLatin
                | Self::TinyFrDe
                | Self::TinyPl
                | Self::TinyTr
                | Self::TinyJa
        )
    }
    pub(crate) fn ready_at(self, folder: &std::path::Path) -> bool {
        storage::inspect(folder, self.assets()).is_ok_and(|i| i.complete)
    }
    pub fn whisper(self) -> bool {
        speech::WHISPER.iter().any(|&(_, id)| self == id)
    }
    pub fn used_by(self, job: &crate::profile::Job, preparing: bool) -> bool {
        if !job.status.active() && !preparing {
            return false;
        }
        let translation =
            |c: &crate::provider::Config| self.local().is_some_and(|k| c.engine() == Some(k));
        job.snapshot.translation.as_ref().is_some_and(translation)
            || job
                .snapshot
                .speech
                .is_some_and(|s| self.uses_speech(s.settings))
            || job.next.as_ref().is_some_and(|r| {
                r.translation.as_ref().is_some_and(translation)
                    || r.speech.is_some_and(|s| self.uses_speech(s))
            })
    }
}

#[cfg(feature = "desktop")]
pub struct Active {
    pub id: Id,
    pub op: Operation,
    pub token: Arc<Control>,
    pub progress: Option<Progress>,
}
#[cfg(feature = "desktop")]
#[derive(Default)]
pub struct Manager {
    #[cfg(test)]
    sandbox: Option<std::path::PathBuf>,
    pub speech: bool,
    pub back: Page,
    pub free: Option<u64>,
    pub rows: Vec<(Id, Result<Info, &'static str>)>,
    pub confirm: Option<Id>,
    pub confirm_install: Option<Id>,
    pub active: Option<Active>,
    pub notice: Option<(Id, Result<&'static str, &'static str>)>,
}
#[cfg(feature = "desktop")]
impl Manager {
    fn folder(&self, id: Id) -> Result<std::path::PathBuf, &'static str> {
        #[cfg(test)]
        if let Some(root) = &self.sandbox {
            return Ok(if matches!(id, Id::E4b | Id::MoE) {
                root.join("gemma/models")
            } else {
                root.clone()
            });
        }
        storage::folder(id)
    }
    fn scan(&mut self) {
        self.confirm = None;
        self.confirm_install = None;
        self.free = storage::available();
        self.rows = ALL
            .into_iter()
            .filter(|id| cfg!(debug_assertions) || *id != Id::Nllb)
            .map(|id| {
                (
                    id,
                    self.folder(id)
                        .and_then(|dir| storage::inspect_model(id, &dir)),
                )
            })
            .collect();
    }
    pub fn busy(&self) -> bool {
        self.active.is_some()
    }
    pub fn stop(&self) {
        if let Some(active) = &self.active
            && active.op != Operation::Remove
        {
            active.token.cancel();
        }
    }
    fn current(&self, token: &Arc<Control>) -> bool {
        self.active
            .as_ref()
            .is_some_and(|a| Arc::ptr_eq(token, &a.token))
    }
    pub fn add_vad(&self, id: Id) -> bool {
        id.whisper()
            && self
                .rows
                .iter()
                .any(|(k, r)| *k == Id::Silero && r.is_ok_and(|v| !v.complete))
    }
}
#[cfg(feature = "desktop")]
impl App {
    pub fn model_in_use(&self, id: Id) -> bool {
        self.session
            .engine
            .jobs
            .iter()
            .any(|job| id.used_by(job, self.session.engine.preparing(job.id)))
            || self.work.naming()
                && id
                    .local()
                    .is_some_and(|k| self.session.prefs.translator().engine() == Some(k))
    }
    pub(crate) fn sync_models(&mut self) {
        self.session.models.scan();
        self.session.local_ready = Local::ALL.map(Local::installed);
        self.work.installed = speech::Installed::scan();
    }
    pub fn model_event(&mut self, event: Event) -> Task<Message> {
        let on_page = self.session.page == Page::Models;
        match event {
            Event::Progress(token, value) => {
                let state = &mut self.session.models;
                if let Some(a) = &mut state.active
                    && Arc::ptr_eq(&a.token, &token)
                {
                    a.progress = Some(value);
                }
            }
            Event::Finished(token, result) => {
                if !self.session.models.current(&token) {
                    return Task::none();
                }
                let active = self.session.models.active.take().unwrap();
                self.sync_models();
                let area = match active.op {
                    Operation::Install => crate::Area::Models,
                    Operation::Verify => crate::Area::VerifyModel,
                    Operation::Remove => crate::Area::RemoveModel,
                };
                if token.cancelled() && result.is_err() {
                    self.session
                        .engine
                        .log
                        .record(area, crate::Outcome::Cancelled, None);
                } else {
                    self.session.engine.log.result(area, &result);
                }
                let note = match result {
                    Ok(()) => Ok(match active.op {
                        Operation::Install => "Установка завершена. Контрольные суммы совпали.",
                        Operation::Verify => "Проверка SHA-256 пройдена.",
                        Operation::Remove => "Файлы модели удалены.",
                    }),
                    Err(_) if token.cancelled() => Ok(if active.op == Operation::Install {
                        "Загрузка остановлена. Можно продолжить."
                    } else {
                        "Проверка остановлена."
                    }),
                    Err(error) => Err(error),
                };
                self.session.models.notice = Some((active.id, note));
                return self.finish_or_wait(Task::none());
            }
            Event::Open(speech) => {
                if !on_page {
                    self.session.models.back = self.session.page;
                }
                self.session.models.speech = speech;
                self.sync_models();
                return self.session_action(crate::session::Action::Page(Page::Models));
            }
            _ if !on_page => {}
            Event::Back => {
                let target = self.session.models.back;
                return self.session_action(crate::session::Action::Page(target));
            }
            Event::Cancel => self.session.models.stop(),
            Event::Dismiss => {
                self.session.models.confirm = None;
                self.session.models.confirm_install = None;
            }
            Event::Ask(id) | Event::AskInstall(id) => {
                if !self.session.models.busy()
                    && !self.model_in_use(id)
                    && self.session.engine.profile.is_some()
                {
                    let install = matches!(event, Event::AskInstall(_));
                    self.session.models.confirm = (!install).then_some(id);
                    self.session.models.confirm_install =
                        (install && id.needs_consent()).then_some(id);
                    self.session.models.notice = None;
                }
            }
            Event::Start(id, op) => {
                let state = &self.session.models;
                if self.session.engine.profile.is_none()
                    || state.busy()
                    || id.local().is_none() != state.speech
                    || (op == Operation::Remove && state.confirm != Some(id))
                    || (op == Operation::Install
                        && id.needs_consent()
                        && state.confirm_install != Some(id))
                {
                    return Task::none();
                }
                if op != Operation::Verify && self.model_in_use(id) {
                    self.session.models.confirm = None;
                    self.session.models.confirm_install = None;
                    self.session.models.notice =
                        Some((id, Err("Модель занята текущей задачей или очередью.")));
                    return Task::none();
                }
                let Some(info) = state
                    .rows
                    .iter()
                    .find(|(i, _)| *i == id)
                    .and_then(|(_, info)| info.as_ref().ok())
                else {
                    return Task::none();
                };
                if (op == Operation::Verify && !info.complete && !info.failed)
                    || (op == Operation::Remove && !info.present)
                {
                    return Task::none();
                }
                let add_vad = op == Operation::Install && state.add_vad(id);
                let token = Arc::new(Control::default());
                self.session.models.active = Some(Active {
                    id,
                    op,
                    token: token.clone(),
                    progress: None,
                });
                self.session.models.confirm = None;
                self.session.models.confirm_install = None;
                self.session.models.notice = None;
                let (tx, rx) = iced::futures::channel::mpsc::unbounded();
                let done = token.clone();
                let folder = self.session.models.folder(id);
                let task = Task::perform(
                    io_job(move || {
                        let mut last = None;
                        let mut notify = |p: Progress| {
                            let now = Instant::now();
                            if p.done == p.total
                                || last.is_none_or(|t| {
                                    now.duration_since(t) >= Duration::from_millis(100)
                                })
                            {
                                let _ = tx.unbounded_send(Message::Models(Event::Progress(
                                    token.clone(),
                                    p,
                                )));
                                last = Some(now);
                            }
                        };
                        id.run_in(&folder?, op, add_vad, &token, &mut notify)
                    }),
                    move |r| Message::Models(Event::Finished(done, r.and_then(|s| s))),
                );
                return Task::batch([task, Task::run(rx, std::convert::identity)]);
            }
        }
        Task::none()
    }
}
#[cfg(test)]
mod tests;
