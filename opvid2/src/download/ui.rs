//! Access to YouTube: the source of the session, its check and the page itself.
use super::*;
use crate::{App, Message, desktop::probe_job, session::Page};
use iced::Task;
mod preview;
mod youtube;
pub(crate) use preview::{decode as decode_cover, load as fetch_cover};

#[derive(Clone)]
pub enum Event {
    OpenYoutube,
    Check,
    Checked(Arc<Control>, Result<Arc<Catalog>>),
    Formats,
    Browser(&'static str),
    Mode(&'static str),
    File,
    Chosen(Option<PathBuf>),
    Forget,
}
// Never log cookies paths or data supplied by the source.
impl fmt::Debug for Event {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("YouTube")
    }
}
#[derive(Default)]
pub struct Youtube {
    pub file_modified: Option<String>,
    pub checking: Option<Arc<Control>>,
    /// The material whose link was checked. Without it only the connection was tested.
    subject: Option<i64>,
    pub checked: Option<Result<Arc<Catalog>>>,
}
impl Youtube {
    pub fn stop(&mut self) {
        if let Some(t) = self.checking.take() {
            t.cancel();
        }
    }
    pub fn verified(&self) -> bool {
        self.subject.is_some() && matches!(self.checked, Some(Ok(_)))
    }
}
impl Link {
    pub fn host(&self) -> &str {
        self.url.host_str().unwrap_or_default()
    }
}
impl Catalog {
    pub fn is_youtube(&self) -> bool {
        self.link.youtube
    }
    pub fn cover_url(&self) -> Option<String> {
        preview::url(&self.link)
    }
}
/// A failure that signing in can help with.
pub fn account_error(message: &str) -> bool {
    runner::needs_account(message) || message.contains("Без входа ролик недоступен")
}
/// Firefox keeps its sign-in readable for other programs.
pub fn has_firefox() -> bool {
    std::env::var_os("APPDATA")
        .is_some_and(|v| Path::new(&v).join("Mozilla/Firefox/profiles.ini").is_file())
}
pub fn modified(path: &Path) -> Option<String> {
    let secs = path
        .metadata()
        .ok()?
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    rusqlite::Connection::open_in_memory()
        .ok()?
        .query_row(
            "SELECT strftime('%d.%m.%Y %H:%M',?1,'unixepoch','localtime')",
            [i64::try_from(secs).ok()?],
            |row| row.get(0),
        )
        .ok()
}
/// Select the file in Explorer.
pub fn reveal(path: &Path) {
    if !path.is_absolute() || !path.is_file() {
        return;
    }
    if let Some(win) = std::env::var_os("SystemRoot") {
        let _ = std::process::Command::new(PathBuf::from(win).join("explorer.exe"))
            .arg("/select,")
            .arg(path)
            .spawn();
    }
}
impl App {
    fn youtube_link(&self) -> Option<(i64, Link)> {
        let m = self.work.current()?;
        let link = Link::parse(m.link.as_deref()?).ok()?;
        link.is_youtube().then_some((m.id, link))
    }
    fn set_access(&mut self, access: Access) {
        let changed = access != self.session.prefs.access;
        let mut prefs = self.session.prefs.clone();
        prefs.access = access;
        if !self.save_prefs(prefs) {
            return;
        }
        self.youtube.stop();
        self.youtube.checked = None;
        self.youtube.file_modified = self.session.prefs.access.file.as_deref().and_then(modified);
        if changed {
            self.work.expire_formats();
        }
    }
    pub fn download_event(&mut self, event: Event) -> Task<Message> {
        use Event::*;
        let mut access = self.session.prefs.access.clone();
        match event {
            OpenYoutube => {
                let browser =
                    matches!(access.mode, "Браузер" | "Автоматически").then_some(access.browser);
                let link = self.youtube_link().map(|v| v.1);
                self.error = youtube::open(link.as_ref(), browser).err();
            }
            Check => {
                if let Some(token) = self.youtube.checking.take() {
                    token.cancel();
                    return Task::none();
                }
                let (subject, link) = match self.youtube_link() {
                    Some((id, link)) => (Some(id), link),
                    None => {
                        // Connectivity only. Never send session data to a sample video.
                        access = Access::default();
                        let link = Link::parse("https://www.youtube.com/watch?v=jNQXAC9IVRw")
                            .expect("constant YouTube URL");
                        (None, link)
                    }
                };
                let token = Arc::new(Control::default());
                let done = token.clone();
                self.youtube.subject = subject;
                self.youtube.checked = None;
                self.youtube.checking = Some(token.clone());
                self.error = None;
                self.session.inspections += 1;
                return Task::perform(probe_job(move || link.inspect(access, &token)), move |r| {
                    Message::Download(Checked(done.clone(), r.and_then(|v| v)))
                });
            }
            Checked(token, result) => {
                self.session.inspections = self.session.inspections.saturating_sub(1);
                if self
                    .youtube
                    .checking
                    .as_ref()
                    .is_some_and(|t| Arc::ptr_eq(t, &token))
                {
                    self.youtube.checking = None;
                    self.session.engine.log.result(crate::Area::Link, &result);
                    self.youtube.checked = Some(result);
                }
            }
            Formats => {
                let subject = self.youtube.subject;
                if let (Some(id), Some(Ok(info))) = (subject, self.youtube.checked.take()) {
                    return self.use_catalog(id, info);
                }
            }
            Browser(browser) if BROWSERS.contains(&browser) => {
                access.browser = browser;
                if access.mode != MODES[1] {
                    access.mode = MODES[2];
                }
                access.file = None;
                self.set_access(access);
            }
            Mode(mode) if MODES.contains(&mode) => {
                if mode == MODES[3] && access.file.is_none() {
                    return self.download_event(File);
                }
                access.mode = mode;
                if mode != MODES[3] {
                    access.file = None;
                }
                self.set_access(access);
            }
            Browser(_) | Mode(_) => {}
            File if !self.choosing => {
                self.choosing = true;
                return Task::perform(
                    async {
                        rfd::AsyncFileDialog::new()
                            .set_title(crate::i18n::tr("OPvid · Файл cookies YouTube"))
                            .add_filter("Netscape", &["txt", "cookies"])
                            .pick_file()
                            .await
                            .map(|h| h.path().to_owned())
                    },
                    |v| Message::Download(Chosen(v)),
                );
            }
            File => {}
            Chosen(path) => {
                self.choosing = false;
                // A late dialog must not change the access behind another page.
                if self.session.page == Page::Youtube
                    && let Some(p) = path
                {
                    match runner::validate_file(&p) {
                        Ok(_) => {
                            access.file = Some(p);
                            access.mode = MODES[3];
                            self.set_access(access);
                        }
                        Err(e) => {
                            self.youtube.checked = None;
                            self.error = Some(e);
                        }
                    }
                }
            }
            Forget => self.set_access(Access {
                browser: access.browser,
                ..Default::default()
            }),
        }
        Task::none()
    }
}
