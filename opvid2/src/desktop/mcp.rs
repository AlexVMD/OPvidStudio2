use super::{App, Message, Page, Task, io_job};
use crate::mcp::{Grants, Permissions, Workspace};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Tab {
    #[default]
    Files,
    Network,
    Management,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Scope {
    #[default]
    Studio,
    Folder,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Right {
    Inspect,
    ReadResults,
    Export,
    Convert,
    Transcribe,
    Translate,
    Download,
    YoutubeAccess,
    Instruction,
    Network,
    Cloud,
    Models,
    Catalogs,
    Install,
    Remove,
    Settings,
    Modify,
}

impl Right {
    fn uses_folder(self) -> bool {
        matches!(
            self,
            Self::Inspect
                | Self::Export
                | Self::Convert
                | Self::Transcribe
                | Self::Translate
                | Self::Download
        )
    }

    fn available(self, g: &Grants, scope: Scope) -> bool {
        match self {
            Self::Inspect
            | Self::Export
            | Self::Convert
            | Self::Transcribe
            | Self::Translate
            | Self::Download => scope == Scope::Studio || g.folder.is_some(),
            Self::YoutubeAccess => scope == Scope::Studio && g.download,
            Self::Instruction => scope == Scope::Studio && g.translate,
            Self::ReadResults => g.export || g.transcribe || g.translate || g.download,
            Self::Cloud => g.network && g.translate,
            Self::Install | Self::Catalogs => g.models && g.network,
            Self::Remove => g.models,
            Self::Modify => g.settings,
            Self::Network | Self::Models | Self::Settings => true,
        }
    }

    fn set(self, g: &mut Grants, value: bool) {
        match self {
            Self::Inspect => g.inspect = value,
            Self::ReadResults => g.read_results = value,
            Self::Export => g.export = value,
            Self::Convert => g.convert = value,
            Self::Transcribe => g.transcribe = value,
            Self::Translate => g.translate = value,
            Self::Download => {
                g.download = value;
                if value {
                    g.network = true;
                }
            }
            Self::YoutubeAccess => g.youtube_access = value,
            Self::Instruction => g.instruction = value,
            Self::Network => g.network = value,
            Self::Cloud => g.cloud = value,
            Self::Models => g.models = value,
            Self::Install => g.install = value,
            Self::Catalogs => g.catalogs = value,
            Self::Remove => g.remove = value,
            Self::Settings => g.settings = value,
            Self::Modify => g.modify = value,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Event {
    Loaded(Option<Permissions>, bool),
    Enable(bool),
    Diagnostics(bool),
    Tab(Tab),
    Grant(Right, bool),
    Scope(Scope),
    RefreshStudio,
    Limit(String),
    Choose,
    Picked(Result<Option<PathBuf>, ()>),
    ClearFolder,
    Discard,
    Save,
    Saved(Result<(), &'static str>),
    Copy,
}

#[derive(Default)]
pub(crate) struct State {
    pub saved: Option<Permissions>,
    pub draft: Permissions,
    pub loading: bool,
    pub saving: bool,
    pub picking: bool,
    pub tab: Tab,
    pub scope: Scope,
    pub limit: String,
    pub executable: String,
    pub installed: bool,
    pub copied: bool,
    pub notice: Option<Result<&'static str, &'static str>>,
}

impl State {
    pub fn available(&self, right: Right) -> bool {
        self.editable() && self.draft.enabled && right.available(&self.draft.grants, self.scope)
    }

    pub fn editable(&self) -> bool {
        self.saved.is_some() && !self.saving && !self.picking
    }

    pub fn changed(&self) -> bool {
        self.saved
            .as_ref()
            .is_some_and(|saved| saved != &self.draft)
    }

    pub fn invalid_limit(&self) -> bool {
        let g = &self.draft.grants;
        g.cloud && !(1..=50_000).contains(&g.max_chars)
    }

    fn reset_draft(&mut self) {
        self.draft = self.saved.clone().unwrap_or_default();
        self.scope = if self.draft.grants.folder.is_some() {
            Scope::Folder
        } else {
            Scope::Studio
        };
        self.limit = self.draft.grants.max_chars.to_string();
        self.restrict();
        if self.draft.grants.max_chars == 0 {
            self.limit.clear();
        }
        self.notice = None;
    }

    // Revoke dependent rights immediately. Re-enabling a prerequisite
    // must never silently re-grant cloud access or destructive operations.
    fn restrict(&mut self) {
        if !self.draft.enabled {
            self.draft = Permissions::default();
            self.scope = Scope::Studio;
        }
        let mut g = self.draft.effective();
        if !g.files() {
            g.studio = None;
        }
        // A draft can be incomplete while the user enters the limit. The save
        // action stays disabled until the stored policy can enforce that limit.
        g.cloud = self.draft.grants.cloud && Right::Cloud.available(&g, self.scope);
        if !g.cloud {
            g.max_chars = 0;
            self.limit.clear();
        }
        self.draft.grants = g;
    }

    fn change_scope(&mut self, next: Scope, folder: Option<PathBuf>) {
        if self.scope == next && self.draft.grants.folder == folder {
            return;
        }
        self.scope = next;
        // Drop both snapshots before applying a new one so effective() revokes
        // file grants, cloud billing, profile access and result reading together.
        self.draft.grants.folder = None;
        self.draft.grants.studio = None;
        self.restrict();
        self.draft.grants.folder = folder;
        self.notice = None;
    }

    fn snapshot(&mut self, prefs: &crate::profile::Preferences) -> bool {
        if let Some(paths) = Grants::studio_paths(prefs) {
            self.draft.grants.studio = Some(paths);
            self.notice = None;
            true
        } else {
            self.notice = Some(Err(
                "Не удалось определить папки OPvid. Проверьте настройки или выберите отдельную папку.",
            ));
            false
        }
    }
}

impl App {
    pub(crate) fn open_mcp(&mut self) -> Task<Message> {
        let state = &mut self.session.mcp;
        if state.loading || state.saving || state.picking {
            return Task::none();
        }
        let exe = crate::speech::app_dir().join("opvid2-mcp.exe");
        *state = State {
            loading: true,
            executable: exe.display().to_string(),
            ..Default::default()
        };
        let profile = self.session.engine.profile.clone();
        Task::perform(
            io_job(move || {
                let saved = profile
                    .filter(|db| db.root.is_absolute())
                    .and_then(|db| Permissions::load(&db.root).ok());
                (saved, exe.is_file())
            }),
            |result| {
                let (saved, installed) = result.unwrap_or_default();
                Message::Mcp(Event::Loaded(saved, installed))
            },
        )
    }

    pub(super) fn mcp_event(&mut self, event: Event) -> Task<Message> {
        let state = &mut self.session.mcp;
        match event {
            Event::Loaded(saved, installed) if state.loading => {
                state.loading = false;
                state.installed = installed;
                state.saved = saved;
                state.reset_draft();
            }
            Event::Saved(result) if state.saving => {
                state.saving = false;
                state.notice = Some(result.map(|()| {
                    state.saved = Some(state.draft.clone());
                    "Разрешения сохранены."
                }));
            }
            Event::Picked(result) if state.picking => {
                state.picking = false;
                self.choosing = false;
                if self.session.page == Page::Mcp
                    && state.draft.enabled
                    && state.scope == Scope::Folder
                    && self.close_after_write.is_none()
                {
                    match result {
                        Ok(Some(folder)) => state.change_scope(Scope::Folder, Some(folder)),
                        Err(()) => {
                            state.notice = Some(Err(
                                "Выберите локальную папку без ссылок, отдельно от программы и профиля.",
                            ))
                        }
                        Ok(None) => {}
                    }
                }
            }
            _ if self.session.page != Page::Mcp || self.close_after_write.is_some() => {}
            Event::Tab(tab) => state.tab = tab,
            Event::Copy if !state.executable.is_empty() => {
                state.copied = true;
                return iced::clipboard::write(state.executable.clone());
            }
            _ if !state.editable() => {}
            Event::Enable(enabled) => {
                // The switch itself gives no rights and works at once.
                state.draft.enabled = enabled;
                state.restrict();
                state.notice = None;
                return self.mcp_event(Event::Save);
            }
            Event::Diagnostics(allow) if state.draft.enabled => {
                state.draft.diagnostics = allow;
                state.notice = None;
            }
            Event::Scope(next) if state.draft.enabled && next != state.scope => {
                state.change_scope(next, None)
            }
            Event::RefreshStudio
                if state.draft.enabled
                    && state.scope == Scope::Studio
                    && state.draft.grants.studio.is_some() =>
            {
                state.snapshot(&self.session.prefs);
            }
            Event::Grant(right, value) if state.available(right) => {
                if value
                    && right.uses_folder()
                    && state.scope == Scope::Studio
                    && state.draft.grants.studio.is_none()
                    && !state.snapshot(&self.session.prefs)
                {
                    return Task::none();
                }
                right.set(&mut state.draft.grants, value);
                if let (Right::Cloud, true) = (right, value) {
                    state.draft.grants.max_chars = 20_000;
                    state.limit = "20000".into();
                }
                state.restrict();
                state.notice = None;
            }
            Event::Limit(value) if state.draft.grants.cloud => {
                state.limit = if value.len() <= 5 && value.bytes().all(|b| b.is_ascii_digit()) {
                    value
                } else {
                    String::new()
                };
                state.draft.grants.max_chars = state.limit.parse().unwrap_or_default();
                state.notice = None;
            }
            Event::ClearFolder if state.draft.enabled && state.scope == Scope::Folder => {
                state.change_scope(Scope::Folder, None)
            }
            Event::Choose
                if state.draft.enabled && state.scope == Scope::Folder && !self.choosing =>
            {
                state.picking = true;
                self.choosing = true;
                return Task::perform(
                    async move {
                        let dialog = rfd::AsyncFileDialog::new()
                            .set_title(crate::i18n::tr("OPvid · Рабочая папка MCP"));
                        let Some(file) = dialog.pick_folder().await else {
                            return Ok(None);
                        };
                        let path = file.path().to_owned();
                        io_job(move || Workspace::open(&path).is_ok().then_some(path))
                            .await
                            .ok()
                            .flatten()
                            .map(Some)
                            .ok_or(())
                    },
                    |result| Message::Mcp(Event::Picked(result)),
                );
            }
            Event::Discard => state.reset_draft(),
            Event::Save if state.changed() && !state.invalid_limit() => {
                let Some(db) = self
                    .session
                    .engine
                    .profile
                    .as_ref()
                    .filter(|db| db.root.is_absolute())
                else {
                    return Task::none();
                };
                let root = db.root.clone();
                let permissions = state.draft.clone();
                state.saving = true;
                state.notice = None;
                return Task::perform(
                    io_job(move || {
                        // Revocation must still work after a directory has disappeared.
                        let _approved = if permissions.grants.files() {
                            Some(Workspace::approved(&permissions.grants,0).map_err(|_|"Не удалось открыть разрешённые папки. Проверьте, что они существуют на локальном диске, без ссылок и вне профиля OPvid.")?)
                        } else {
                            None
                        };
                        permissions.save(&root).map_err(|_|"Не удалось сохранить разрешения. Проверьте доступ к папке профиля.")
                    }),
                    |result| Message::Mcp(Event::Saved(result.and_then(|value| value))),
                );
            }
            _ => {}
        }
        Task::none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Action, Profile, Session,
        desktop::tests::{Screen, run as drive},
    };

    #[test]
    fn access_switch_works_at_once_and_rights_need_a_confirmation() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut app = App {
            session: Session::initialized(Profile::open(root).unwrap()),
            ..App::default()
        };
        let open = Message::Session(Action::Page(Page::Mcp));
        drive(&mut app, open.clone());
        let off = Permissions::default();
        assert_eq!(app.session.mcp.saved.as_ref(), Some(&off));
        assert!(app.session.mcp.executable.ends_with("opvid2-mcp.exe"));
        drive(&mut app, Message::Mcp(Event::Diagnostics(true)));
        assert_eq!(app.session.mcp.draft, off);
        // The switch gives no rights of its own.
        drive(&mut app, Message::Mcp(Event::Enable(true)));
        let basic = Permissions {
            enabled: true,
            diagnostics: false,
            ..Default::default()
        };
        assert_eq!(Permissions::load(root).unwrap(), basic);
        drive(&mut app, Message::Mcp(Event::Diagnostics(true)));
        assert!(app.session.mcp.changed());
        assert_eq!(Permissions::load(root).unwrap(), basic);
        drive(&mut app, Message::Escape);
        assert_eq!(app.session.page, Page::Task);
        drive(&mut app, open.clone());
        assert_eq!(app.session.mcp.draft, basic);
        drive(&mut app, Message::Mcp(Event::Diagnostics(true)));
        drive(&mut app, Message::Mcp(Event::Save));
        assert!(Permissions::load(root).unwrap().diagnostics);
        drive(&mut app, Message::Escape);
        drive(&mut app, open);
        assert!(app.session.mcp.draft.diagnostics);
        drive(&mut app, Message::Mcp(Event::Enable(false)));
        assert_eq!(Permissions::load(root).unwrap(), off);
        assert!(!app.session.mcp.changed());
    }

    #[test]
    fn file_scopes_and_cloud_limit_are_enforced_before_saving() {
        let profile = tempfile::tempdir().unwrap();
        let folder = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let mut app = App {
            session: Session::initialized(Profile::open(profile.path()).unwrap()),
            ..App::default()
        };
        drive(&mut app, Message::Session(Action::Page(Page::Mcp)));
        let send = |app: &mut App, event| drive(app, Message::Mcp(event));
        let set = |app: &mut App, right, value| send(app, Event::Grant(right, value));
        send(&mut app, Event::Enable(true));
        send(&mut app, Event::Scope(Scope::Folder));
        for right in [
            Right::Inspect,
            Right::Export,
            Right::Convert,
            Right::Transcribe,
            Right::Download,
            Right::Translate,
            Right::Cloud,
            Right::Install,
            Right::Remove,
            Right::Modify,
        ] {
            set(&mut app, right, true);
        }
        assert_eq!(app.session.mcp.draft.grants, Grants::default());
        app.session.mcp.picking = true;
        send(&mut app, Event::Picked(Ok(Some(folder.path().to_owned()))));
        set(&mut app, Right::Download, true);
        assert!(app.session.mcp.draft.grants.network);
        assert!(app.session.mcp.draft.grants.download);
        for right in [
            Right::Inspect,
            Right::Export,
            Right::Convert,
            Right::Transcribe,
            Right::Translate,
            Right::Network,
            Right::Download,
            Right::Cloud,
            Right::Models,
            Right::Catalogs,
            Right::Install,
            Right::Remove,
            Right::Settings,
            Right::Modify,
            Right::YoutubeAccess,
            Right::Instruction,
        ] {
            set(&mut app, right, true);
        }
        assert!(!app.session.mcp.draft.grants.youtube_access);
        assert!(!app.session.mcp.draft.grants.instruction);
        for invalid in ["", "0", "50001", "100000", "12x"] {
            send(&mut app, Event::Limit(invalid.into()));
            assert!(app.session.mcp.invalid_limit());
            send(&mut app, Event::Save);
            assert!(!Permissions::load(profile.path()).unwrap().grants.cloud);
        }
        send(&mut app, Event::Limit("50000".into()));
        send(&mut app, Event::Save);
        let p = Permissions::load(profile.path()).unwrap();
        assert_eq!(p.grants, p.effective());
        assert_eq!(p.grants.max_chars, 50000);
        assert!(
            p.grants.cloud
                && p.grants.download
                && p.grants.install
                && p.grants.remove
                && p.grants.modify
        );
        for (tab, right) in [
            (Tab::Files, "Скачивать по ссылке"),
            (Tab::Network, "Облачные переводчики"),
            (Tab::Management, "Устанавливать модели"),
        ] {
            send(&mut app, Event::Tab(tab));
            assert!(Screen::default().shows(&app, right));
        }
        set(&mut app, Right::Network, false);
        set(&mut app, Right::Network, true);
        let g = &app.session.mcp.draft.grants;
        assert!(!g.cloud && !g.download && !g.catalogs && !g.install && g.max_chars == 0);
        assert!(g.translate && g.remove);
        set(&mut app, Right::Models, false);
        set(&mut app, Right::Settings, false);
        let g = &app.session.mcp.draft.grants;
        assert!(!g.remove && !g.modify);
        send(&mut app, Event::Discard);
        assert_eq!(app.session.mcp.scope, Scope::Folder);
        assert_eq!(app.session.mcp.limit, "50000");
        app.session.mcp.picking = true;
        send(&mut app, Event::Picked(Ok(Some(other.path().to_owned()))));
        let g = &app.session.mcp.draft.grants;
        assert_eq!(g.folder.as_deref(), Some(other.path()));
        assert!(!g.files() && !g.cloud && g.max_chars == 0);
        send(&mut app, Event::Enable(false));
        assert_eq!(app.session.mcp.draft, Permissions::default());
        send(&mut app, Event::Save);
        assert_eq!(
            Permissions::load(profile.path()).unwrap(),
            Permissions::default()
        );
    }

    #[test]
    fn studio_scope_uses_explicit_snapshots_and_never_restores_profile_rights() {
        let profile = tempfile::tempdir().unwrap();
        let work = tempfile::tempdir().unwrap();
        let mut app = App {
            session: Session::initialized(Profile::open(profile.path()).unwrap()),
            ..Default::default()
        };
        let paths: [PathBuf; 4] = std::array::from_fn(|i| {
            let path = work.path().join(i.to_string());
            std::fs::create_dir(&path).unwrap();
            path
        });
        app.session.prefs.folders = paths.clone().map(Some);
        drive(&mut app, Message::Session(Action::Page(Page::Mcp)));
        let send = |app: &mut App, event| drive(app, Message::Mcp(event));
        let set = |app: &mut App, right, value| send(app, Event::Grant(right, value));
        send(&mut app, Event::Enable(true));
        send(&mut app, Event::Tab(Tab::Files));
        assert_eq!(app.session.mcp.scope, Scope::Studio);
        assert!(app.session.mcp.available(Right::Download));
        assert!(!app.session.mcp.available(Right::YoutubeAccess));
        assert!(!app.session.mcp.available(Right::Instruction));
        assert!(app.session.mcp.draft.grants.studio.is_none());
        app.viewport.height = 2000.;
        let download = Screen::default()
            .press(&app, "Скачивать по ссылке")
            .pop()
            .filter(|m| matches!(m, Message::Mcp(Event::Grant(Right::Download, true))))
            .expect("the checkbox must work before granting network separately");
        drive(&mut app, download);
        let g = &app.session.mcp.draft.grants;
        assert!(g.download && g.network && !g.youtube_access && !g.instruction);
        assert_eq!(g.studio.as_ref(), Some(&paths));
        set(&mut app, Right::YoutubeAccess, true);
        set(&mut app, Right::Translate, true);
        set(&mut app, Right::Instruction, true);
        set(&mut app, Right::ReadResults, true);
        send(&mut app, Event::Save);
        let saved = Permissions::load(profile.path()).unwrap();
        assert!(
            saved.grants.youtube_access && saved.grants.instruction && saved.grants.read_results
        );
        let other = work.path().join("new");
        std::fs::create_dir(&other).unwrap();
        app.session.prefs.folders[1] = Some(other.clone());
        set(&mut app, Right::Inspect, true);
        assert_eq!(app.session.mcp.draft.grants.studio.as_ref(), Some(&paths));
        send(&mut app, Event::RefreshStudio);
        assert_eq!(
            app.session.mcp.draft.grants.studio.as_ref().unwrap()[1],
            other
        );
        assert_eq!(Permissions::load(profile.path()).unwrap(), saved);
        send(&mut app, Event::Save);
        assert_eq!(
            Permissions::load(profile.path())
                .unwrap()
                .grants
                .studio
                .unwrap()[1],
            other
        );
        set(&mut app, Right::Network, false);
        set(&mut app, Right::Network, true);
        let g = &app.session.mcp.draft.grants;
        assert!(!g.download && !g.youtube_access && g.translate && g.instruction);
        set(&mut app, Right::Translate, false);
        set(&mut app, Right::Translate, true);
        assert!(!app.session.mcp.draft.grants.instruction);
        send(&mut app, Event::Discard);
        send(&mut app, Event::Scope(Scope::Folder));
        let g = &app.session.mcp.draft.grants;
        assert!(
            !g.files()
                && !g.read_results
                && !g.instruction
                && !g.youtube_access
                && !g.has_folders()
        );
        assert!(!app.session.mcp.available(Right::Download));
        send(&mut app, Event::Scope(Scope::Studio));
        assert!(!app.session.mcp.draft.grants.files());
    }

    #[test]
    fn save_checks_all_studio_paths_and_can_revoke_access_if_a_path_is_gone() {
        let profile = tempfile::tempdir().unwrap();
        let work = tempfile::tempdir().unwrap();
        let mut app = App {
            session: Session::initialized(Profile::open(profile.path()).unwrap()),
            ..Default::default()
        };
        app.session.prefs.folders = std::array::from_fn(|_| Some(work.path().to_owned()));
        app.session.prefs.folders[3] = Some(work.path().join("missing"));
        drive(&mut app, Message::Session(Action::Page(Page::Mcp)));
        let send = |app: &mut App, event| drive(app, Message::Mcp(event));
        send(&mut app, Event::Enable(true));
        send(&mut app, Event::Grant(Right::Inspect, true));
        send(&mut app, Event::Save);
        assert!(matches!(app.session.mcp.notice, Some(Err(_))));
        assert!(!Permissions::load(profile.path()).unwrap().grants.inspect);
        app.session.prefs.folders[3] = Some(work.path().to_owned());
        send(&mut app, Event::RefreshStudio);
        send(&mut app, Event::Save);
        assert!(Permissions::load(profile.path()).unwrap().grants.inspect);
        work.close().unwrap();
        send(&mut app, Event::Grant(Right::Inspect, false));
        assert!(app.session.mcp.draft.grants.studio.is_none());
        send(&mut app, Event::Save);
        assert_eq!(
            Permissions::load(profile.path()).unwrap().grants,
            Grants::default()
        );
    }

    #[test]
    fn unreadable_permissions_do_not_enable_overwriting_access() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut app = App {
            session: Session::initialized(Profile::open(root).unwrap()),
            ..App::default()
        };
        let file = root.join("mcp.json");
        std::fs::write(&file, b"invalid").unwrap();
        drive(&mut app, Message::Session(Action::Page(Page::Mcp)));
        assert!(!app.session.mcp.editable());
        drive(&mut app, Message::Mcp(Event::Enable(true)));
        drive(&mut app, Message::Mcp(Event::Save));
        assert_eq!(std::fs::read(file).unwrap(), b"invalid");
    }
}
