use crate::codex::Effort;
use crate::{
    App, Message,
    codex::{Account, CATALOG_ERROR, Catalog, Client, Config, NO_ACCOUNT, valid_model},
    io_job,
};
use iced::Task;
use opvid2::export::Control;
use std::sync::Arc;

#[derive(Default, Copy, Clone, PartialEq, Eq)]
enum Connection {
    #[default]
    Unknown,
    Connected,
    SignedOut,
    Failed,
}

#[derive(Default)]
pub struct Auth {
    pub busy: Option<Arc<Control>>,
    pub catalog: Option<Catalog>,
    pub note: Option<&'static str>,
    note_mode: bool,
    pending: Option<(bool, Account)>,
    checking: Option<(bool, std::sync::Weak<Control>)>,
    states: [Connection; 2],
    other: Option<Catalog>,
    // A missing model never becomes valid just because the list refreshed.
    // Only a deliberate manual entry and Apply authorize using it this session.
    manual: Option<(bool, String)>,
    approved: Option<(bool, String)>,
}
impl Auth {
    pub fn notice(&self, shared: bool) -> Option<&'static str> {
        self.note.filter(|_| self.note_mode == shared)
    }
    pub fn tracking(&mut self, shared: bool, token: &Arc<Control>) {
        self.checking = Some((shared, Arc::downgrade(token)));
    }
    pub fn status(&self, shared: bool) -> &'static str {
        if let Some((mode, op)) = self.pending
            && mode == shared
        {
            return match op {
                Account::Check => "Проверяю…",
                Account::Login => "Вход…",
                Account::Logout => "Выход…",
            };
        }
        if !self.connected(shared)
            && let Some((mode, token)) = &self.checking
            && *mode == shared
            && token.upgrade().is_some_and(|t| !t.cancelled())
        {
            return "Проверяю…";
        }
        match self.states[shared as usize] {
            Connection::Unknown => "Не проверено",
            Connection::Connected => "Подключён",
            Connection::SignedOut => "Нет входа",
            Connection::Failed => "Нет связи",
        }
    }
    pub fn connected(&self, shared: bool) -> bool {
        self.states[shared as usize] == Connection::Connected
    }
    pub fn unchecked(&self, shared: bool) -> bool {
        self.states[shared as usize] == Connection::Unknown
    }
    pub fn list(&self, shared: bool) -> Option<&Catalog> {
        self.catalog
            .iter()
            .chain(&self.other)
            .find(|c| c.shared == shared)
    }
    pub fn contains(&self, c: &Config) -> bool {
        self.list(c.shared)
            .is_some_and(|v| v.models.contains(&c.model))
    }
    fn matches(id: &Option<(bool, String)>, c: &Config) -> bool {
        id.as_ref()
            .is_some_and(|(shared, model)| *shared == c.shared && *model == c.model)
    }
    pub fn editing(&self, c: &Config) -> bool {
        Self::matches(&self.manual, c)
    }
    pub fn levels(&self, c: &Config) -> Option<&crate::codex::Levels> {
        self.list(c.shared)?.reasoning.get(&c.model)
    }
    pub fn allows(&self, c: &Config, level: Effort) -> bool {
        level == Effort::Auto || self.levels(c).is_some_and(|v| v.supported.contains(&level))
    }
    pub fn ready(&self, c: &Config) -> bool {
        if !valid_model(&c.model) || self.list(c.shared).is_some() && !self.allows(c, c.effort) {
            return false;
        }
        match self.states[c.shared as usize] {
            Connection::Unknown => self.list(c.shared).is_none() || self.contains(c),
            Connection::Connected => self.contains(c) || Self::matches(&self.approved, c),
            Connection::Failed | Connection::SignedOut => false,
        }
    }
    pub fn install(&mut self, c: &mut Config, cat: Catalog) {
        if cat.shared != c.shared {
            return;
        }
        if cat.models.is_empty() {
            self.failed(c.shared, CATALOG_ERROR);
            return;
        }
        self.states[c.shared as usize] = Connection::Connected;
        self.checking = None;
        if self
            .catalog
            .as_ref()
            .is_some_and(|v| v.shared != cat.shared)
        {
            self.other = self.catalog.take();
        }
        if self.other.as_ref().is_some_and(|v| v.shared == cat.shared) {
            self.other = None;
        }
        self.catalog = Some(cat);
        self.note = None;
    }
    fn forget(&mut self, shared: bool) {
        for cache in [&mut self.catalog, &mut self.other] {
            if cache.as_ref().is_some_and(|v| v.shared == shared) {
                *cache = None;
            }
        }
        for id in [&mut self.manual, &mut self.approved] {
            if id.as_ref().is_some_and(|(mode, _)| *mode == shared) {
                *id = None;
            }
        }
    }
    pub fn failed(&mut self, shared: bool, error: &'static str) {
        self.checking = None;
        self.states[shared as usize] = match error {
            NO_ACCOUNT => Connection::SignedOut,
            CATALOG_ERROR => Connection::Connected,
            _ => Connection::Failed,
        };
        if error != CATALOG_ERROR {
            self.forget(shared);
        }
        self.note = Some(error);
        self.note_mode = shared;
    }
    pub fn cancel(&self) {
        if let Some(t) = &self.busy {
            t.cancel();
        }
    }
}

#[derive(Clone, Debug)]
pub enum Action {
    Shared(bool),
    Check(Account),
    Cancel,
    Result(Result<Option<Catalog>, &'static str>),
    Model(String),
    Manual(String),
    Effort(Effort),
}

impl crate::Session {
    pub(crate) fn install_codex(&mut self, cat: Catalog) {
        let c = &mut self.draft.codex;
        if cat.shared == c.shared
            && c.model.is_empty()
            && !self.auth.editing(c)
            && let Some(first) = cat.models.first()
        {
            c.model = first.clone();
            c.effort = self
                .engine
                .profile
                .as_ref()
                .and_then(|p| p.codex_effort(c.shared, first).ok())
                .unwrap_or_default();
        }
        self.auth.install(c, cat);
    }
}

impl App {
    pub fn account(&mut self, action: Action) -> Task<Message> {
        let s = &mut self.session;
        if s.auth.busy.is_some() && !matches!(action, Action::Result(_) | Action::Cancel) {
            return Task::none();
        }
        let Some(profile) = s.engine.profile.clone() else {
            if matches!(action, Action::Result(_)) {
                s.auth.busy = None;
                s.auth.pending = None;
            }
            return Task::none();
        };
        let cfg = &mut s.draft.codex;
        match action {
            Action::Shared(value) => {
                if cfg.shared != value {
                    cfg.shared = value;
                    cfg.effort = if value == s.prefs.codex.shared {
                        s.prefs.codex.effort
                    } else {
                        Effort::Auto
                    };
                    cfg.model = if value == s.prefs.codex.shared {
                        s.prefs.codex.model.clone()
                    } else {
                        String::new()
                    };
                    s.auth.manual = None;
                    s.auth.note = None;
                    self.error = None;
                    self.save_codex();
                }
            }
            Action::Check(op) => {
                if cfg.shared && op != Account::Check {
                    return Task::none();
                }
                if op != Account::Check && s.engine.pending() > 0 {
                    self.error = Some("Дождитесь завершения очереди перед сменой аккаунта.");
                    return Task::none();
                }
                self.error = None;
                let token = Arc::new(Control::default());
                s.auth.busy = Some(token.clone());
                s.auth.pending = Some((cfg.shared, op));
                if op != Account::Check {
                    s.auth.forget(cfg.shared);
                    s.auth.states[cfg.shared as usize] = Connection::Unknown;
                    s.auth.manual = None;
                }
                s.auth.note_mode = cfg.shared;
                s.auth.note = Some(match op {
                    Account::Login => "Завершите вход в браузере…",
                    Account::Logout => "Завершаю сеанс…",
                    Account::Check => "Проверяю вход и каталог моделей…",
                });
                let shared = s.draft.codex.shared;
                let root = profile.root.clone();
                return Task::perform(
                    io_job(move || Client::new(&root, shared)?.account(op, &token)),
                    |r| Message::Account(Action::Result(r.and_then(|v| v))),
                );
            }
            Action::Cancel => s.auth.cancel(),
            Action::Result(result) => {
                let Some(token) = s.auth.busy.take() else {
                    return Task::none();
                };
                let Some((shared, op)) = s.auth.pending.take() else {
                    return Task::none();
                };
                if token.cancelled() && !matches!(result, Ok(None)) {
                    s.auth.note = None;
                    return Task::none();
                }
                s.engine.log.result(crate::Area::Connection, &result);
                match result {
                    Err(e) if shared == cfg.shared => s.auth.failed(shared, e),
                    Ok(None) if !shared && op == Account::Logout => {
                        s.auth.failed(false, NO_ACCOUNT);
                        s.auth.note = (!cfg.shared).then_some("Отдельный сеанс OPvid завершён.");
                        if !cfg.shared {
                            cfg.model.clear();
                            cfg.effort = Effort::Auto;
                        }
                        if !s.prefs.codex.shared {
                            s.prefs.codex.model.clear();
                            s.prefs.codex.effort = Effort::Auto;
                            if profile.apply(&s.prefs).is_err() {
                                self.error = Some("Не удалось сохранить отключение профиля.");
                            }
                        }
                    }
                    Ok(Some(cat)) if cat.shared == shared && cfg.shared == shared => {
                        s.install_codex(cat);
                        self.save_codex();
                    }
                    _ => s.auth.note = None,
                }
            }
            Action::Model(m) => {
                s.auth.manual = None;
                cfg.effort = profile.codex_effort(cfg.shared, &m).unwrap_or_default();
                cfg.model = m;
                self.save_codex();
            }
            Action::Manual(m) => {
                cfg.effort = Effort::Auto;
                cfg.model = m;
                // Typing an ID is a deliberate choice, also when the list does not have it.
                s.auth.manual = Some((cfg.shared, cfg.model.clone()));
                s.auth.approved = s.auth.manual.clone();
                if valid_model(&s.draft.codex.model) {
                    self.save_codex();
                }
            }
            Action::Effort(level) => {
                if s.auth.allows(cfg, level) {
                    cfg.effort = level;
                    self.save_codex();
                }
            }
        }
        Task::none()
    }
    /// The account, model and effort are saved as soon as they change.
    pub(crate) fn save_codex(&mut self) {
        let mut prefs = self.session.prefs.clone();
        prefs.codex = self.session.draft.codex.clone();
        prefs.codex.style = self.session.prefs.codex.style;
        self.save_prefs(prefs);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn effort_is_scoped_to_model_and_login_and_stale_levels_require_review() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App {
            session: crate::Session::initialized(crate::Profile::open(root.path()).unwrap()),
            ..Default::default()
        };
        let catalog = |shared, level| Catalog {
            shared,
            models: vec!["alpha".into(), "beta".into()],
            reasoning: [(
                "alpha".into(),
                crate::codex::Levels {
                    supported: vec![level],
                    default: Some(level),
                },
            )]
            .into(),
        };
        app.session.install_codex(catalog(true, Effort::Ultra));
        let _ = app.account(Action::Effort(Effort::Max));
        assert_eq!(app.session.draft.codex.effort, Effort::Auto);
        let _ = app.account(Action::Effort(Effort::Ultra));
        assert_eq!(app.session.prefs.codex.effort, Effort::Ultra);
        let _ = app.account(Action::Model("beta".into()));
        assert_eq!(app.session.prefs.codex.effort, Effort::Auto);
        let _ = app.account(Action::Model("alpha".into()));
        assert_eq!(app.session.draft.codex.effort, Effort::Ultra);
        let _ = app.account(Action::Shared(false));
        app.session.install_codex(catalog(false, Effort::Max));
        assert_eq!(app.session.draft.codex.effort, Effort::Auto);
        let _ = app.account(Action::Effort(Effort::Max));
        assert_eq!(app.session.prefs.codex.effort, Effort::Max);
        // The other login has the same model with other levels.
        let _ = app.account(Action::Shared(true));
        app.session.install_codex(catalog(true, Effort::Low));
        let _ = app.account(Action::Model("alpha".into()));
        assert_eq!(app.session.draft.codex.effort, Effort::Ultra);
        assert!(!app.session.auth.ready(&app.session.draft.codex));
        let _ = app.account(Action::Effort(Effort::Auto));
        assert!(app.session.auth.ready(&app.session.prefs.codex));
    }
    #[test]
    fn isolated_oauth_updates_only_its_own_account_and_clears_on_logout() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App {
            session: crate::Session::initialized(crate::Profile::open(root.path()).unwrap()),
            ..Default::default()
        };
        app.session.page = crate::Page::Codex;
        let s = &mut app.session;
        s.auth.install(
            &mut s.draft.codex,
            Catalog {
                reasoning: Default::default(),
                shared: true,
                models: vec!["shared".into()],
            },
        );
        let _ = app.account(Action::Shared(false));
        // Inject completion in place of spawning a browser or touching a CLI account.
        app.session.auth.busy = Some(Arc::new(Control::default()));
        app.session.auth.pending = Some((false, Account::Login));
        assert_eq!(app.session.auth.status(false), "Вход…");
        let _ = app.account(Action::Result(Ok(Some(Catalog {
            reasoning: Default::default(),
            shared: false,
            models: vec!["isolated".into()],
        }))));
        assert_eq!(app.session.auth.status(false), "Подключён");
        assert_eq!(app.session.draft.codex.model, "isolated");
        assert_eq!(app.session.prefs.codex.model, "isolated");
        app.session.auth.busy = Some(Arc::new(Control::default()));
        app.session.auth.pending = Some((false, Account::Logout));
        let _ = app.account(Action::Result(Ok(None)));
        assert_eq!(app.session.auth.status(false), "Нет входа");
        assert!(app.session.auth.list(false).is_none());
        assert!(app.session.prefs.codex.model.is_empty());
        assert!(app.session.prefs.translator().model.is_empty());
        assert_eq!(app.session.auth.status(true), "Подключён");
        assert_eq!(app.session.auth.list(true).unwrap().models, ["shared"]);
    }
}
