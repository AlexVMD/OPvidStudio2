pub(crate) mod mcp;
#[cfg(feature = "qa")]
mod qa;
#[cfg(test)]
pub(crate) mod tests;
use crate::{session::Page, work::Work, *};
use iced::futures::{channel::oneshot, executor::ThreadPool};
use std::sync::LazyLock;

use iced::{Size, Subscription, Task, window};
use std::{path::PathBuf, sync::Arc};

pub fn run() -> iced::Result {
    if updates::bootstrap() {
        return Ok(());
    }
    iced::daemon(App::boot, App::update, view::window)
        .title(|a: &App, id| {
            if a.main_window != Some(id) {
                i18n::tr("OPvid, консоль")
            } else {
                a.title()
            }
        })
        .theme(|_: &App, _| view::theme())
        .default_font(view::FONT)
        .subscription(App::events)
        .run()
}

#[derive(Debug, Clone)]
pub(crate) enum Message {
    Language(i18n::Language),
    PrepareModel(Local),
    Work(work::Event),
    Updates(updates::Event),
    Diagnostics(diagnostics::Event),
    Mcp(mcp::Event),
    #[cfg(windows)]
    McpRequest(crate::mcp::host::Event),
    #[cfg(windows)]
    McpReturned,
    #[cfg(windows)]
    McpActivity(i64, Option<(String, u8, bool)>, bool),
    #[cfg(windows)]
    McpCancel(i64),
    Models(models::Event),
    Api(api::Event),
    Catalog(catalog::Event),
    Escape,
    /// The same press of Escape has already closed a list of values.
    ListClosed,
    Prepared(i64, Result<Option<Arc<session::Prepared>>, &'static str>),
    Download(download::Event),
    Progress(i64, usize, usize),
    SpeechAsset(i64, models::Progress),
    Account(account::Action),
    Resized(Size),
    Initialized(Result<Arc<profile::Initial>, &'static str>),
    Session(Action),
    Saved(i64, Result<PathBuf, String>),
    Close(window::Id),
}

// Slow filesystem calls must not occupy Iced's executor or create a thread per drop.
pub(crate) async fn io_job<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, &'static str> {
    static IO: LazyLock<std::io::Result<ThreadPool>> = LazyLock::new(|| pool(2, "opvid-io-"));
    background(&IO, work).await
}
/// Link and file checks may wait for the network, they do not hold up the queue.
pub(crate) async fn probe_job<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, &'static str> {
    static IO: LazyLock<std::io::Result<ThreadPool>> = LazyLock::new(|| pool(4, "opvid-probe-"));
    background(&IO, work).await
}
fn pool(size: usize, name: &str) -> std::io::Result<ThreadPool> {
    ThreadPool::builder()
        .pool_size(size)
        .name_prefix(name)
        .create()
}
async fn background<T: Send + 'static>(
    pool: &std::io::Result<ThreadPool>,
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, &'static str> {
    let pool = pool
        .as_ref()
        .map_err(|_| "Не удалось запустить файловую операцию.")?;
    let (send, receive) = oneshot::channel();
    pool.spawn_ok(async move {
        if !send.is_canceled() {
            let _ = send.send(work());
        }
    });
    receive.await.map_err(|_| "Файловая операция прервана.")
}

pub(crate) struct App {
    pub(crate) language: i18n::Language,
    #[cfg(windows)]
    pub(crate) host_root: Option<PathBuf>,
    #[cfg(windows)]
    pub(crate) remote: Option<crate::mcp::host::Work>,
    pub(crate) work: Work,
    pub(crate) youtube: download::Youtube,
    pub(crate) diagnostics: diagnostics::State,
    pub(crate) viewport: Size,
    pub(crate) list_closed: bool,
    pub(crate) main_window: Option<window::Id>,
    pub(crate) updates: updates::State,
    pub(crate) initializing: bool,
    pub(crate) session: Session,
    /// A system dialog is open.
    pub(crate) choosing: bool,
    /// Shown on the open settings page.
    pub(crate) error: Option<&'static str>,
    pub(crate) custom: String,
    pub(crate) close_after_write: Option<window::Id>,
}

impl Default for App {
    fn default() -> Self {
        Self {
            language: Default::default(),
            work: Default::default(),
            youtube: Default::default(),
            diagnostics: Default::default(),
            viewport: DEFAULT_SIZE,
            list_closed: false,
            main_window: None,
            updates: Default::default(),
            initializing: false,
            #[cfg(not(test))]
            session: Session::default(),
            #[cfg(test)]
            session: Session::initialized(
                Profile::initialize(rusqlite::Connection::open_in_memory().unwrap(), None).unwrap(),
            ),
            choosing: false,
            error: None,
            custom: String::new(),
            close_after_write: None,
            #[cfg(windows)]
            host_root: None,
            #[cfg(windows)]
            remote: None,
        }
    }
}

pub(crate) async fn choose() -> Option<PathBuf> {
    let all: Vec<_> = source::TYPES
        .iter()
        .flat_map(|(_, _, ext)| ext.iter().copied())
        .collect();
    let mut dialog = rfd::AsyncFileDialog::new()
        .set_title(i18n::tr("OPvid · Открыть файл"))
        .add_filter(i18n::tr("Все поддерживаемые форматы"), &all);
    for (_, label, extensions) in source::TYPES {
        dialog = dialog.add_filter(i18n::tr(*label), extensions);
    }
    dialog.pick_file().await.map(|file| file.path().to_owned())
}
pub(crate) async fn choose_folder(start: Option<PathBuf>) -> Option<PathBuf> {
    let mut picker = rfd::AsyncFileDialog::new().set_title(i18n::tr("OPvid · Выберите папку"));
    if let Some(path) = start.filter(|p| p.is_dir()) {
        picker = picker.set_directory(path);
    }
    picker.pick_folder().await.map(|f| f.path().to_owned())
}

const DEFAULT_SIZE: Size = Size::new(1520., 940.);
const MIN_SIZE: Size = Size::new(420., 480.);

fn initial_size() -> Size {
    #[cfg(windows)]
    {
        use windows_sys::Win32::{
            Foundation::RECT,
            UI::{
                HiDpi::GetDpiForSystem,
                WindowsAndMessaging::{SPI_GETWORKAREA, SystemParametersInfoW},
            },
        };
        let mut area = RECT::default();
        // SAFETY: SPI_GETWORKAREA fills only the provided RECT. Both APIs
        // report in the caller's DPI awareness context before the window opens.
        if unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, (&raw mut area).cast(), 0) } != 0 {
            let scale = unsafe { GetDpiForSystem() }.max(96) as f32 / 96.;
            return Size::new(
                ((area.right - area.left) as f32 / scale - 32.)
                    .floor()
                    .clamp(MIN_SIZE.width, DEFAULT_SIZE.width),
                // Iced centers on the full monitor. Reserve room for both non-client borders and the taskbar.
                ((area.bottom - area.top) as f32 / scale - 128.)
                    .floor()
                    .clamp(MIN_SIZE.height, DEFAULT_SIZE.height),
            );
        }
    }
    DEFAULT_SIZE
}

fn shortcut(event: &iced::Event, status: iced::event::Status) -> Option<Message> {
    use iced::keyboard::{
        self,
        key::{Code, Physical},
    };
    let iced::Event::Keyboard(keyboard::Event::KeyPressed {
        physical_key: Physical::Code(code),
        modifiers,
        repeat: false,
        ..
    }) = event
    else {
        return None;
    };
    let free = status == iced::event::Status::Ignored;
    let command = modifiers.command() && !modifiers.alt() && !modifiers.shift();
    let event = match code {
        Code::Escape => return Some(Message::Escape),
        Code::F1 => work::Event::Help,
        // A focused field handles its own paste.
        Code::KeyV if command && free => work::Event::Paste,
        Code::KeyO if command => work::Event::Browse,
        Code::KeyS if command => work::Event::SaveAs,
        Code::KeyF if command => work::Event::FocusSearch,
        Code::KeyB if command => work::Event::Panel,
        Code::Enter | Code::NumpadEnter if command => work::Event::Main,
        _ => return None,
    };
    Some(Message::Work(event))
}
fn dropped(event: &window::Event) -> Option<Message> {
    let event = match event {
        window::Event::FileHovered(_) => work::Event::Hover(true),
        window::Event::FilesHoveredLeft => work::Event::Hover(false),
        window::Event::FileDropped(path) => work::Event::Dropped(path.clone()),
        _ => return None,
    };
    Some(Message::Work(event))
}

/// The bars move towards the real value in small steps.
fn ticks(_: &u8) -> impl iced::futures::Stream<Item = Message> + use<> {
    iced::futures::stream::unfold((), |()| async {
        futures_timer::Delay::new(std::time::Duration::from_millis(50)).await;
        Some((Message::Work(work::Event::Tick), ()))
    })
}

impl App {
    fn title(&self) -> String {
        if self.session.page == Page::Task {
            match self.work.current() {
                Some(m) if !m.title.is_empty() => format!("{}, OPvid Studio", m.title),
                _ => "OPvid Studio".into(),
            }
        } else {
            format!(
                "{}, OPvid Studio",
                i18n::tr(view::settings::title(self.session.page))
            )
        }
    }
    fn boot() -> (Self, Task<Message>) {
        let language = Profile::directory()
            .map(|dir| i18n::Language::read(&dir))
            .unwrap_or_default();
        language.activate();
        let viewport = initial_size();
        let (id, open) = window::open(window::Settings {
            size: viewport,
            min_size: Some(MIN_SIZE),
            position: window::Position::Centered,
            exit_on_close_request: false,
            icon: view::window_icon(),
            ..Default::default()
        });
        (
            Self {
                language,
                viewport,
                main_window: Some(id),
                initializing: true,
                ..Self::default()
            },
            open.then(|_id| {
                #[cfg(feature = "qa")]
                let hook = window::raw_id::<Message>(_id).then(|raw| {
                    qa::keep_pointer(raw);
                    Task::none()
                });
                let load = Task::perform(io_job(Profile::load), |r| {
                    Message::Initialized(r.and_then(|v| v).map(Arc::new))
                });
                #[cfg(feature = "qa")]
                let load = Task::batch([hook, load]);
                load
            }),
        )
    }

    fn events(&self) -> Subscription<Message> {
        let shortcuts = iced::event::listen_with(|event, status, id| {
            shortcut(&event, status).map(|message| (id, message))
        })
        .with(self.main_window)
        .filter_map(|(main, (id, msg))| (main == Some(id)).then_some(msg));
        let files = window::events()
            .with(self.main_window)
            .filter_map(|(main, (id, event))| match event {
                window::Event::CloseRequested => Some(Message::Close(id)),
                _ if Some(id) != main => None,
                window::Event::Resized(size) => Some(Message::Resized(size)),
                other => dropped(&other),
            });
        Subscription::batch([
            files,
            shortcuts,
            self.catalog_events(),
            self.update_events(),
            if self.work.active.as_ref().is_some_and(|a| a.moving()) {
                Subscription::run_with(0u8, ticks)
            } else {
                Subscription::none()
            },
            #[cfg(windows)]
            self.host_events(),
        ])
    }

    pub(crate) fn remote_busy(&self) -> bool {
        #[cfg(windows)]
        {
            self.remote.is_some()
        }
        #[cfg(not(windows))]
        {
            false
        }
    }
    pub(crate) fn unfinished(&self) -> bool {
        self.remote_busy()
            || self.updates.busy
            || self.diagnostics.saving
            || self.session.mcp.saving
            || self.session.models.busy()
            || self.session.engine.pending() > 0
            || self.session.inspections > 0
            || self.session.auth.busy.is_some()
    }
    pub(crate) fn finish_or_wait(&mut self, task: Task<Message>) -> Task<Message> {
        if !self.unfinished() && self.close_after_write.take().is_some() {
            return iced::exit();
        }
        task
    }

    /// New materials start with these values, the existing ones keep their own.
    pub(crate) fn sync_preferences(&mut self, old: &profile::Preferences) {
        let p = &self.session.prefs;
        if p.translator() != old.translator() {
            let (from, to) = (old.translator().style, p.translator().style);
            for m in &mut self.work.items {
                // Saved blocks belong to the previous translator.
                if m.made[2].is_none() {
                    m.saved = None;
                }
                if m.style == from {
                    m.style = to;
                }
            }
        }
    }

    pub(crate) fn update(&mut self, message: Message) -> Task<Message> {
        let closing = matches!(message, Message::Close(_)) || self.close_after_write.is_some();
        if let Message::Close(id) = message
            && self.main_window.is_some_and(|main| id != main)
        {
            return if self.diagnostics.console == Some(id) {
                self.console(false, true)
            } else {
                Task::none()
            };
        }
        let before = self.session.page;
        if matches!(
            message,
            Message::Close(_)
                | Message::Account(
                    account::Action::Check(_)
                        | account::Action::Shared(_)
                        | account::Action::Cancel
                )
                | Message::Api(
                    api::Event::Models
                        | api::Event::Check
                        | api::Event::Save
                        | api::Event::Replace
                        | api::Event::Delete
                )
        ) {
            self.session.refresh.stop();
        }
        let task = self.update_inner(message);
        if self.session.page != before {
            self.diagnostics.confirm = false;
            self.session.models.confirm = None;
            if before == Page::Models {
                self.session.models.confirm_install = None;
            }
            self.session.refresh.stop();
            if let Page::Api(service) = before {
                self.session.apis[service as usize].leave();
            }
            if before == Page::Youtube {
                self.youtube.stop();
            }
        }
        if !closing && let Some(next) = self.advance_release() {
            return Task::batch([task, next]);
        }
        self.finish_or_wait(task)
    }
    fn update_inner(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Initialized(result) => return self.initialized(result),
            Message::Close(id)
                if self.updates.app.pending() && self.close_after_write.is_none() =>
            {
                self.updates.app.closing = Some(id);
                return Task::none();
            }
            Message::Close(id) => return self.close(id),
            Message::Resized(size) => {
                self.viewport = size;
                if !view::single(size) {
                    self.work.list = false;
                }
                return Task::none();
            }
            _ if self.initializing => return Task::none(),
            _ => {}
        }
        // While the window waits for running work only its answers are accepted.
        if self.close_after_write.is_some() && !message.answer() {
            return Task::none();
        }
        if self.release_dialog() {
            // The popup owns keyboard shortcuts. Background answers must keep
            // flowing, especially when an existing task is still completing.
            match &message {
                Message::Escape => {
                    return self.update_event(updates::Event::Release(updates::Decision::Later));
                }
                Message::Work(event)
                    if !event.answer()
                        && !matches!(
                            event,
                            work::Event::Tick
                                | work::Event::Cover(..)
                                | work::Event::Expire(..)
                                | work::Event::Read(..)
                                | work::Event::Opening(..)
                                | work::Event::Picked(..)
                                | work::Event::FolderPicked(..)
                                | work::Event::SourcePicked(..)
                                | work::Event::Pasted(..)
                        ) =>
                {
                    return Task::none();
                }
                _ => {}
            }
        }
        match message {
            Message::Initialized(_) | Message::Close(_) | Message::Resized(_) => Task::none(),
            #[cfg(windows)]
            Message::McpRequest(event) => self.dispatch_mcp(event),
            #[cfg(windows)]
            Message::McpReturned => self.returned_mcp(),
            #[cfg(windows)]
            Message::McpActivity(id, data, cancel) => self.mcp_activity(id, data, cancel),
            #[cfg(windows)]
            Message::McpCancel(id) => self.stop_mcp(id),
            Message::PrepareModel(kind) => {
                let task = self.model_event(models::Event::Open(false));
                let ask = self.model_event(models::Event::AskInstall(models::Id::for_local(kind)));
                Task::batch([task, ask])
            }
            Message::Language(locale) => {
                if self
                    .session
                    .engine
                    .profile
                    .as_ref()
                    .is_some_and(|db| locale.save(&db.root).is_ok())
                {
                    self.language = locale;
                    locale.activate();
                    self.error = None;
                } else {
                    self.error =
                        Some("Не удалось сохранить язык интерфейса. Проверьте доступ к профилю.");
                }
                Task::none()
            }
            Message::Work(event) => self.work_event(event),
            Message::Diagnostics(event) => self.diagnostics_event(event),
            Message::Mcp(event) => self.mcp_event(event),
            Message::Updates(event) => self.update_event(event),
            Message::Models(event) => self.model_event(event),
            Message::Download(event) => self.download_event(event),
            Message::Prepared(id, result) => self.prepared(id, result),
            Message::Session(action) => self.session_action(action),
            Message::Escape if std::mem::take(&mut self.list_closed) => Task::none(),
            Message::Escape => self.escape(),
            Message::ListClosed => {
                self.list_closed = true;
                Task::none()
            }
            Message::Catalog(event) => self.catalog_event(event),
            Message::Api(event) => self.api_event(event),
            Message::Account(action) => self.account(action),
            Message::SpeechAsset(id, p) => {
                self.asset_progress(id, p);
                Task::none()
            }
            Message::Progress(id, done, total) => self.job_progress(id, done, total),
            Message::Saved(id, result) => self.saved(id, result),
        }
    }
    pub(crate) fn close(&mut self, id: window::Id) -> Task<Message> {
        self.flush_instruction();
        self.youtube.stop();
        self.work.stop_checks();
        self.session.auth.cancel();
        self.updates.stop();
        self.session.models.stop();
        for state in &self.session.apis {
            state.cancel();
        }
        if !self.unfinished() {
            return iced::exit();
        }
        self.session.engine.stop_all();
        self.close_after_write = Some(id);
        Task::none()
    }
    fn initialized(
        &mut self,
        result: Result<Arc<profile::Initial>, &'static str>,
    ) -> Task<Message> {
        self.initializing = false;
        match result {
            Ok(initial) => {
                #[cfg(windows)]
                {
                    self.host_root = Some(initial.0.root.clone());
                }
                self.session = Session::initialized(Arc::unwrap_or_clone(initial));
                self.youtube.file_modified = self
                    .session
                    .prefs
                    .access
                    .file
                    .as_deref()
                    .and_then(download::modified);
                self.custom = self.session.instruction().to_owned();
                self.work.instruction = iced::widget::text_editor::Content::with_text(&self.custom);
                self.work.installed = speech::Installed::scan();
                self.load_materials();
            }
            Err(e) => {
                self.session
                    .engine
                    .log
                    .record(Area::Profile, Outcome::from_error(e), None);
                self.session.engine.warning = Some(e);
            }
        }
        let console = if self.session.engine.log.show_console {
            self.console(true, false)
        } else {
            Task::none()
        };
        let updates = self.init_updates();
        let mut args = std::env::args_os().skip(1);
        let start = self.start(args.next(), args.next());
        Task::batch([start, updates, console, self.history_previews(0)])
    }
    /// Command line of shortcuts and tests.
    fn start(
        &mut self,
        flag: Option<std::ffi::OsString>,
        value: Option<std::ffi::OsString>,
    ) -> Task<Message> {
        let first = self.work.items.first().map(|m| m.id);
        let Some(flag) = flag else {
            return first.map_or_else(Task::none, |id| self.select(id));
        };
        let name = flag.to_string_lossy();
        let page = match name.as_ref() {
            "--updates" | "--safe-start" => Page::Updates,
            "--youtube" => Page::Youtube,
            "--conversion" => Page::Conversion,
            "--speech-settings" => Page::Speech,
            "--diagnostics" => Page::Diagnostics,
            "--mcp" => Page::Mcp,
            "--settings" | "--system" => Page::Folders,
            "--codex" => Page::Codex,
            "--openai" => Page::Api(Service::OpenAi),
            "--openrouter" => Page::Api(Service::OpenRouter),
            "--polza" => Page::Api(Service::Polza),
            "--qwen" => Page::Api(Service::Qwen),
            "--deepseek" => Page::Api(Service::DeepSeek),
            "--gemma" => Page::Local(Local::GemmaE4b),
            "--gemma-26b" => Page::Local(Local::Gemma26b),
            "--argos" => Page::Local(Local::Argos),
            "--models" | "--speech-models" => {
                return self.model_event(models::Event::Open(name == "--speech-models"));
            }
            "--link" => {
                return self.add_links(&value.unwrap_or_default().to_string_lossy());
            }
            "--open" => return self.work_event(work::Event::Browse),
            "--translate" => {
                return match value {
                    Some(path) => self.add_file(path.into()),
                    None => self.say("Укажите путь к тексту или субтитрам."),
                };
            }
            "--history" | "--transcription" | "--translation" => {
                return first.map_or_else(Task::none, |id| self.select(id));
            }
            _ => return self.add_file(flag.into()),
        };
        self.session_action(Action::Page(page))
    }
}
impl Message {
    /// The end of work that started before the window was closed.
    fn answer(&self) -> bool {
        match self {
            Self::Saved(..)
            | Self::Prepared(..)
            | Self::Api(api::Event::Finished(..))
            | Self::Catalog(catalog::Event::Ready(..))
            | Self::Account(account::Action::Result(_))
            | Self::Download(download::Event::Checked(..))
            | Self::Models(models::Event::Progress(..) | models::Event::Finished(..))
            | Self::Updates(_)
            | Self::Diagnostics(_)
            | Self::Mcp(_) => true,
            #[cfg(windows)]
            Self::McpRequest(_)
            | Self::McpReturned
            | Self::McpActivity(..)
            | Self::McpCancel(_) => true,
            Self::Work(event) => event.answer(),
            _ => false,
        }
    }
}
