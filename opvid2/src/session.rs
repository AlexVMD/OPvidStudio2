pub use crate::engine::Prepared;
use crate::{
    App, Format, Message,
    convert::Change,
    diagnostics::Area,
    engine::Queue,
    io_job,
    local::Local,
    profile::{Choice, Initial, Preferences},
    provider::{STYLES, Service},
    speech,
    vault::{Secret, instruction},
};
use iced::Task;
use std::path::PathBuf;
#[cfg(test)]
mod tests;

/// The work area or one section of the settings.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    #[default]
    Task,
    Folders,
    Youtube,
    Conversion,
    Speech,
    Codex,
    Api(Service),
    Local(Local),
    Models,
    Updates,
    Diagnostics,
    Mcp,
}
impl Page {
    /// The translator that is in use now has its own page.
    pub fn translator(prefs: &Preferences) -> Self {
        match prefs.selected {
            Choice::Codex => Self::Codex,
            Choice::Api(service) => Self::Api(service),
            Choice::Local(kind) => Self::Local(kind),
        }
    }
    pub fn translation(self) -> bool {
        matches!(self, Self::Codex | Self::Api(_) | Self::Local(_))
    }
}

/// Every choice here is saved at once.
#[derive(Debug, Clone)]
pub enum Action {
    Page(Page),
    Translation,
    Translator(Choice),
    Undo,
    Video(&'static str),
    Audio(&'static str),
    Target(&'static str),
    Style(&'static str),
    Format(Format),
    Model(&'static str),
    Engine(&'static str),
    Unit(&'static str),
    Threads(u32),
    Convert(Change),
    Folder(usize),
    Chosen(usize, Option<PathBuf>),
    Reset(usize),
    FlushInstruction(u64),
    RemoveInstruction,
}

#[derive(Default)]
struct Instruction {
    saved: Secret,
    revision: Option<instruction::Revision>,
    error: Option<&'static str>,
    unreadable: bool,
    dirty: bool,
    edit: u64,
}
impl Instruction {
    fn read(root: &std::path::Path) -> Self {
        if !root.is_absolute() {
            return Self::default();
        }
        match instruction::load(root) {
            Ok(Some((saved, revision))) => Self {
                saved,
                revision: Some(revision),
                ..Self::default()
            },
            Ok(None) => Self::default(),
            Err(error) => Self {
                error: Some(error),
                unreadable: true,
                ..Self::default()
            },
        }
    }
}

pub struct Session {
    pub removed: std::collections::HashSet<i64>,
    instruction: Instruction,
    pub engine: Queue,
    pub(crate) mcp: crate::desktop::mcp::State,
    pub inspections: usize,
    pub auth: crate::account::Auth,
    pub models: crate::models::Manager,
    pub(crate) speech_asset: Option<(i64, crate::models::Progress)>,
    pub local_ready: [bool; Local::ALL.len()],
    pub refresh: crate::catalog::Refresh,
    pub apis: [crate::api::State; Service::ALL.len()],
    pub prefs: Preferences,
    pub draft: Preferences,
    pub page: Page,
    /// Preferences before the open section was changed.
    pub before: Option<Preferences>,
}
impl Default for Session {
    fn default() -> Self {
        Self {
            instruction: Instruction::default(),
            removed: Default::default(),
            engine: Queue::default(),
            mcp: Default::default(),
            inspections: 0,
            auth: Default::default(),
            models: Default::default(),
            speech_asset: None,
            local_ready: [false; Local::ALL.len()],
            refresh: Default::default(),
            apis: Default::default(),
            prefs: Preferences::default(),
            draft: Preferences::default(),
            page: Page::Task,
            before: None,
        }
    }
}
impl Session {
    pub fn instruction(&self) -> &str {
        self.instruction.saved.expose()
    }
    pub fn instruction_error(&self) -> Option<&'static str> {
        self.instruction.error
    }
    pub fn instruction_revision(&self) -> Option<instruction::Revision> {
        if self.instruction.dirty || self.instruction.error.is_some() {
            None
        } else {
            self.instruction.revision
        }
    }
    pub fn save_instruction(&mut self, value: &str) -> Result<(), &'static str> {
        let value = value.trim();
        if value == self.instruction() {
            self.instruction.dirty = false;
            if self.instruction.unreadable
                && let Some(e) = self.instruction.error
            {
                // An unreadable file must only be erased by explicit user action.
                return Err(e);
            }
            self.instruction.error = None;
            return Ok(());
        }
        self.write_instruction(value)
    }
    fn write_instruction(&mut self, value: &str) -> Result<(), &'static str> {
        let saved = self
            .engine
            .profile
            .as_ref()
            .filter(|db| db.root.is_absolute())
            .ok_or("Для сохранения инструкции нужен доступ к профилю Windows.")
            .and_then(|db| instruction::save(&db.root, value));
        match saved {
            Ok(revision) => {
                self.instruction.saved = Secret::from(value);
                self.instruction.revision = revision;
                self.instruction.unreadable = false;
                self.instruction.dirty = false;
                self.instruction.error = None;
                Ok(())
            }
            Err(e) => {
                self.instruction.error = Some(e);
                self.instruction.dirty = true;
                Err(e)
            }
        }
    }
    pub fn ready(&self, c: &crate::provider::Config) -> bool {
        match c.service() {
            None if c.local() => c
                .engine()
                .is_some_and(|k| self.local_ready[k as usize] && c.valid_local()),
            Some(s) => self.apis[s as usize].ready(c),
            None => self.auth.ready(c),
        }
    }
    pub fn initialized((profile, prefs, jobs): Initial) -> Self {
        let removed = profile.removed_results().unwrap_or_default();
        let instruction = Instruction::read(&profile.root);
        let apis = Service::ALL.map(|service| crate::api::State::read(&profile.root, service));
        let (engine, prefs) = Queue::initialize((profile, prefs, jobs));
        Self {
            instruction,
            removed,
            local_ready: Local::ALL.map(Local::installed),
            apis,
            draft: prefs.clone(),
            engine,
            prefs,
            ..Self::default()
        }
    }
    /// The model that is loaded before the first recognition.
    pub(crate) fn asset_label(p: crate::models::Progress) -> String {
        let phase = if p.phase == crate::models::Phase::Download {
            "Скачивание"
        } else {
            "Проверка"
        };
        let label = if p.file == "silero_vad.onnx.gz" {
            "TinyASR, детектор речи"
        } else if p.file == "tinylid.bin.gz" {
            "TinyASR, язык речи"
        } else if p.file.ends_with(".gz") {
            "TinyASR"
        } else if p.is_silero() {
            "Silero VAD"
        } else {
            "Whisper"
        };
        format!("{phase} {label}")
    }
}
impl App {
    pub fn edit_instruction(&mut self, value: impl Into<Secret>) -> Task<Message> {
        let value = value.into();
        self.custom = value.expose().to_owned();
        let state = &mut self.session.instruction;
        if state.error.is_some() && self.error == state.error {
            self.error = None;
        }
        if !state.unreadable {
            state.error = None;
        }
        state.edit = state.edit.wrapping_add(1);
        state.dirty = true;
        let edit = state.edit;
        // The timer carries an edit counter only. A late timer cannot restore old text.
        Task::perform(
            futures_timer::Delay::new(std::time::Duration::from_millis(350)),
            move |_| Message::Session(Action::FlushInstruction(edit)),
        )
    }
    pub fn flush_instruction(&mut self) {
        if self.session.instruction.dirty
            && let Err(e) = self.session.save_instruction(&self.custom)
        {
            self.error = Some(e);
        }
    }
    /// The style for new materials belongs to the selected translator.
    fn default_style(&mut self, style: &'static str) {
        let mut prefs = self.session.prefs.clone();
        if !STYLES.contains(&style) || prefs.translator().fixed_style() {
            return;
        }
        match prefs.selected {
            Choice::Codex => prefs.codex.style = style,
            Choice::Api(service) => prefs.apis[service as usize].style = style,
            Choice::Local(_) => prefs.gemma_style = style,
        }
        self.save_prefs(prefs);
    }
    /// Back to the materials. Unfinished input on the pages is dropped by `update`.
    pub fn leave_settings(&mut self) {
        self.session.page = Page::Task;
        self.session.before = None;
        self.error = None;
    }
    pub fn session_action(&mut self, action: Action) -> Task<Message> {
        let session = &mut self.session;
        let mut prefs = session.prefs.clone();
        match action {
            Action::FlushInstruction(edit) => {
                if edit == session.instruction.edit {
                    self.flush_instruction();
                }
                return Task::none();
            }
            Action::RemoveInstruction => {
                self.error = session.write_instruction("").err();
                if self.error.is_none() {
                    self.custom.clear();
                    self.work.instruction = Default::default();
                    return self.say("Инструкция удалена");
                }
                return Task::none();
            }
            Action::Page(Page::Task) => {
                self.leave_settings();
                return self.read_text(false);
            }
            Action::Page(page) => return self.open_page(page),
            Action::Translation => {
                let page = Page::translator(&prefs);
                return self.open_page(page);
            }
            Action::Translator(choice) => {
                prefs.selected = choice;
                if let Choice::Local(kind) = choice {
                    session.local_ready[kind as usize] = kind.installed();
                }
                if self.save_prefs(prefs) {
                    let page = Page::translator(&self.session.prefs);
                    self.session.page = page;
                    self.adopt_key(page);
                }
                return Task::none();
            }
            Action::Undo => {
                let Some(before) = session.before.take() else {
                    return Task::none();
                };
                let page = session.page;
                if !self.save_prefs(before) {
                    return Task::none();
                }
                self.session.before = None;
                if page.translation() {
                    self.session.page = Page::translator(&self.session.prefs);
                }
                return self.say("Изменения отменены");
            }
            Action::Folder(i) if !self.choosing => {
                self.choosing = true;
                let dir = prefs.folders[i]
                    .clone()
                    .or_else(crate::profile::downloads_folder);
                return Task::perform(crate::desktop::choose_folder(dir), move |p| {
                    Message::Session(Action::Chosen(i, p))
                });
            }
            Action::Folder(_) => return Task::none(),
            Action::Chosen(i, path) => {
                self.choosing = false;
                let Some(path) = path else {
                    return Task::none();
                };
                prefs.folders[i] = Some(path);
            }
            Action::Reset(i) => prefs.folders[i] = None,
            Action::Style(v) => {
                self.default_style(v);
                return Task::none();
            }
            Action::Video(v) => prefs.video = v,
            Action::Audio(v) => prefs.audio = v,
            Action::Target(v) => prefs.target = v,
            Action::Format(v) => prefs.format = v,
            Action::Model(v) => {
                prefs.speech.choose_model(v);
                let engines = speech::Installed::scan().engines;
                if !prefs.speech.is_tinyasr()
                    && !engines.contains(&prefs.speech.engine)
                    && let Some(&engine) = engines.first()
                {
                    prefs.speech.choose_engine(engine);
                }
            }
            Action::Engine(v) => prefs.speech.choose_engine(v),
            Action::Unit(v) => prefs.speech.unit = v,
            Action::Threads(v) => prefs.speech.threads = v,
            Action::Convert(change) => prefs.conversion = prefs.conversion.with(change),
        }
        self.save_prefs(prefs);
        Task::none()
    }
    fn open_page(&mut self, page: Page) -> Task<Message> {
        self.flush_instruction();
        self.adopt_key(page);
        let session = &mut self.session;
        if page != session.page {
            self.error = None;
            session.before = None;
        }
        if session.page == Page::Codex && page != Page::Codex {
            session.auth.cancel();
        }
        if let Page::Local(kind) = page {
            session.local_ready[kind as usize] = kind.installed();
        }
        session.page = page;
        self.work.menu = false;
        self.work.dialog = None;
        self.work.help = false;
        match page {
            Page::Mcp => self.open_mcp(),
            Page::Models | Page::Speech => {
                self.sync_models();
                Task::none()
            }
            Page::Diagnostics => {
                self.diagnostics.tab = Default::default();
                self.diagnostics.extra = 0;
                self.diagnostics_event(crate::diagnostics::Event::Check)
            }
            _ => Task::none(),
        }
    }
    pub(crate) fn start_next(&mut self) -> Task<Message> {
        if self.close_after_write.is_some() {
            return Task::none();
        }
        let Some(work) = self.session.engine.start() else {
            return Task::none();
        };
        let id = work.id();
        let live = work.reports_progress();
        let (tx, rx) = iced::futures::channel::mpsc::unbounded();
        let task = Task::perform(
            io_job(move || {
                work.execute_with_models(
                    |done, total| {
                        let _ = tx.unbounded_send(Message::Progress(id, done, total));
                    },
                    Some(&|p| {
                        let _ = tx.unbounded_send(Message::SpeechAsset(id, p));
                    }),
                )
            }),
            move |r| Message::Saved(id, r.unwrap_or_else(|e| Err(e.into()))),
        );
        if live {
            Task::batch([task, Task::run(rx, std::convert::identity)])
        } else {
            task
        }
    }
    pub fn saved(&mut self, id: i64, result: Result<PathBuf, String>) -> Task<Message> {
        let speech = self
            .session
            .engine
            .active()
            .is_some_and(|w| w.id == id && w.area == Area::Speech);
        let Some(done) = self.session.engine.complete(id, result) else {
            return Task::none();
        };
        if speech {
            self.session.speech_asset = None;
            self.sync_models();
        }
        self.job_done(id, done.status, done.result, done.has_next)
    }
    /// Processing of a downloaded file: the engine checks the file first.
    pub(crate) fn advance(&mut self, id: i64) -> Task<Message> {
        if self.close_after_write.is_some() {
            return Task::none();
        }
        let Some(prep) = self.session.engine.begin(id) else {
            return self.job_continued(id, Err("Обработка файла не началась. Повторите попытку."));
        };
        if let Some(active) = &mut self.work.active {
            active.token = prep.token.clone();
        }
        Task::perform(io_job(move || prep.execute()), move |r| {
            Message::Prepared(id, r.and_then(|v| v))
        })
    }
    pub fn prepared(
        &mut self,
        id: i64,
        result: crate::engine::chain::PreparedResult,
    ) -> Task<Message> {
        let s = &mut self.session;
        if !s.engine.preparing(id) {
            return Task::none();
        }
        let ready = result
            .as_ref()
            .ok()
            .and_then(Option::as_ref)
            .and_then(|p| p.snapshot.translation.as_ref())
            .is_none_or(|c| {
                c.same_access(s.prefs.translator()) && s.ready(c) && s.auth.busy.is_none()
            });
        let instruction = s
            .instruction_revision()
            .map(|rev| (rev, s.instruction.saved.expose()));
        let scheduled = s
            .engine
            .accept_instruction(id, result, |_| ready, instruction);
        self.job_continued(id, scheduled)
    }
}
