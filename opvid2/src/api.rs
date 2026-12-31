//! Interactive API settings. Key material is never put into a job or a profile row.
use crate::{
    App, Message, Page, io_job, openai,
    provider::{Config, Provider, Service},
    vault::{self, Secret},
};
use iced::Task;
use opvid2::export::Control;
use std::{path::Path, sync::Arc};

type Result<T> = std::result::Result<T, &'static str>;
#[derive(Debug, Clone)]
pub enum Event {
    Login,
    Input(Secret),
    Save,
    Replace,
    Delete,
    ConfirmDelete,
    Discard,
    Models,
    Check,
    Cancel,
    Finished(Service, Result<Reply>),
    Search(String),
    Model(String),
}
#[derive(Debug, Clone)]
pub enum Reply {
    Models(Vec<String>),
    Validated(Secret, Vec<String>),
    Checked(String, String),
}
#[derive(Default, PartialEq, Eq)]
pub enum Confirm {
    #[default]
    None,
    /// The field for a new key is open.
    Replace,
    Delete,
}
#[derive(Default)]
pub struct State {
    pub input: Secret,
    pub search: String,
    pub revision: Option<String>,
    pub unreadable: bool,
    pub confirm: Confirm,
    pub note: Option<&'static str>,
    pub models: Vec<String>,
    pub busy: Option<Arc<Control>>,
    checked: Option<(String, String)>,
}
impl State {
    pub fn read(root: &Path, service: Service) -> Self {
        let mut s = Self::default();
        if root.is_absolute() {
            s.reload(root, service);
        }
        s
    }
    fn reload(&mut self, root: &Path, service: Service) {
        let current = vault::revision(root, service);
        self.unreadable = current.is_err();
        self.revision = current.ok().flatten();
        self.checked = None;
        if !service.public_catalog() {
            self.models.clear();
        }
        self.search.clear();
        self.input = Secret::default();
        self.confirm = Confirm::None;
    }
    pub fn exists(&self) -> bool {
        self.unreadable || self.revision.is_some()
    }
    pub fn cancel(&self) {
        if let Some(token) = &self.busy {
            token.cancel();
        }
    }
    pub fn leave(&mut self) {
        self.cancel();
        self.search.clear();
        self.input = Secret::default();
        self.confirm = Confirm::None;
        self.note = None;
    }
    pub fn verified(&self, c: &Config) -> bool {
        self.revision.is_some()
            && self
                .checked
                .as_ref()
                .is_some_and(|(id, m)| self.revision.as_ref() == Some(id) && m == &c.model)
    }
    pub fn ready(&self, c: &Config) -> bool {
        match &c.provider {
            Provider::Codex | Provider::Local(_) => false,
            Provider::Api(service, id) => {
                !id.is_empty()
                    && self.revision.as_ref() == Some(id)
                    && (*service != Service::Qwen || crate::qwen::available())
                    && openai::supported(*service, &c.model)
                    && (self.models.is_empty() || self.models.contains(&c.model))
            }
        }
    }
    pub fn install(&mut self, list: Vec<String>, cfg: &Config) {
        if !list.contains(&cfg.model) {
            self.checked = None;
        }
        self.models = list;
    }
    pub fn listed(&self, c: &Config) -> bool {
        (self.models.is_empty() || self.models.contains(&c.model))
            && c.model
                .to_ascii_lowercase()
                .contains(&self.search.trim().to_ascii_lowercase())
    }
}

impl App {
    pub fn api_event(&mut self, event: Event) -> Task<Message> {
        use Event::*;
        let s = &mut self.session;
        if let Finished(service, reply) = event {
            let i = service as usize;
            let idle = s.engine.pending() == 0;
            let state = &mut s.apis[i];
            let Some(token) = state.busy.take() else {
                return Task::none();
            };
            s.inspections = s.inspections.saturating_sub(1);
            if s.page != Page::Api(service) {
                return Task::none();
            }
            if token.cancelled() {
                state.note = Some("Запрос отменён.");
                return Task::none();
            }
            s.engine.log.result(crate::Area::Connection, &reply);
            match reply {
                Ok(Reply::Validated(key, list)) => {
                    let Some(db) = &s.engine.profile else {
                        return Task::none();
                    };
                    if !idle
                        || !(service == Service::DeepSeek
                            || service == Service::Qwen && !state.exists())
                        || vault::revision(&db.root, service).ok().as_ref() != Some(&state.revision)
                    {
                        self.error =
                            Some("Очередь или подключение изменились. Повторите настройку.");
                        return Task::none();
                    }
                    if let Err(e) = vault::save(&db.root, service, &key) {
                        self.error = Some(e);
                        return Task::none();
                    }
                    state.reload(&db.root, service);
                    state.models = list;
                    state.note = Some(if service == Service::Qwen {
                        "Вход выполнен. Выберите модель."
                    } else {
                        "Ключ проверен и сохранён. Выберите модель."
                    });
                    self.bind_key(service);
                }
                Ok(Reply::Models(list)) => {
                    state.install(list, &s.draft.apis[i]);
                    state.note = Some("Список моделей обновлён.");
                }
                Ok(Reply::Checked(id, model))
                    if state.revision.as_ref() == Some(&id) && s.draft.apis[i].model == model =>
                {
                    state.checked = Some((id, model));
                    state.note = Some("Ключ и модель работают.");
                    self.bind_key(service);
                }
                Ok(_) => state.note = None,
                Err(e) => {
                    state.note = None;
                    self.error = Some(e);
                }
            }
            return Task::none();
        }
        let Some(db) = s.engine.profile.as_ref() else {
            return Task::none();
        };
        let Page::Api(service) = s.page else {
            return Task::none();
        };
        let i = service as usize;
        let idle = s.engine.pending() == 0;
        let state = &mut s.apis[i];
        if !db.root.is_absolute() {
            return Task::none();
        }
        if state.busy.is_some() {
            if matches!(event, Cancel) {
                state.cancel();
            }
            return Task::none();
        }
        self.error = None;
        state.note = None;
        let root = &db.root;

        if service == Service::Qwen && matches!(event, Input(_) | Save | Replace) {
            return Task::none();
        }
        match event {
            Login
                if service == Service::Qwen
                    && idle
                    && !state.exists()
                    && state.confirm == Confirm::None =>
            {
                let token = Arc::new(Control::default());
                state.busy = Some(token.clone());
                state.note = Some("Завершите вход в браузере…");
                s.inspections += 1;
                let root = root.clone();
                return Task::perform(
                    io_job(move || {
                        let (session, models) = crate::qwen::login(&root, &token)?;
                        Ok(Reply::Validated(session, models))
                    }),
                    move |r| Message::Api(Finished(service, r.and_then(|v| v))),
                );
            }
            Input(key) if !state.unreadable || service != Service::DeepSeek => {
                state.input = key;
            }
            Replace if state.exists() => state.confirm = Confirm::Replace,
            Save => {
                if state.unreadable && service == Service::DeepSeek {
                    self.error = Some("Сначала удалите нечитаемый ключ DeepSeek.");
                    return Task::none();
                }
                if !idle {
                    self.error = Some("Дождитесь завершения очереди перед заменой ключа.");
                    return Task::none();
                }
                let valid = match state.input.checked() {
                    Ok(v) => v,
                    Err(e) => {
                        self.error = Some(e);
                        return Task::none();
                    }
                };
                // An existing key is only replaced through its own button.
                if state.exists() && state.confirm != Confirm::Replace {
                    state.confirm = Confirm::Replace;
                    return Task::none();
                }
                if service == Service::DeepSeek {
                    let token = Arc::new(Control::default());
                    state.input = Secret::default();
                    state.confirm = Confirm::None;
                    state.busy = Some(token.clone());
                    state.note = Some("Проверяю ключ DeepSeek…");
                    s.inspections += 1;
                    let root = root.clone();
                    return Task::perform(
                        io_job(move || {
                            let client = openai::Client::candidate(&root, service, valid.clone())?;
                            let list = client.models(&token)?;
                            Ok(Reply::Validated(valid, list))
                        }),
                        move |r| Message::Api(Finished(service, r.and_then(|v| v))),
                    );
                }
                match vault::save(root, service, &valid) {
                    Err(e) => self.error = Some(e),
                    Ok(()) => {
                        state.reload(root, service);
                        state.note =
                            Some("Ключ сохранён на этом компьютере. Доступ ещё не проверен.");
                        self.bind_key(service);
                    }
                }
            }
            Discard => {
                state.input = Secret::default();
                state.confirm = Confirm::None;
            }
            Delete if state.exists() => state.confirm = Confirm::Delete,
            ConfirmDelete if state.confirm == Confirm::Delete => {
                if !idle {
                    self.error = Some("Дождитесь завершения очереди перед удалением подключения.");
                    return Task::none();
                }
                let removed = if service == Service::Qwen {
                    s.refresh.stop();
                    crate::qwen::remove(root)
                } else {
                    vault::remove(root, service)
                };
                if let Err(e) = removed {
                    self.error = Some(e);
                    return Task::none();
                }
                state.reload(root, service);
                s.prefs.apis[i].provider = Provider::Api(service, String::new());
                s.draft.apis[i] = s.prefs.apis[i].clone();
                // A removed key cannot come back through "Undo".
                s.before = None;
                if db.apply(&s.prefs).is_err() {
                    self.error =
                        Some("Подключение удалено. Не удалось обновить настройки профиля.");
                }
                state.note = Some(if service == Service::Qwen {
                    "Вход Qwen удалён из OPvid."
                } else {
                    "Ключ удалён."
                });
            }
            Search(query) => state.search = query.chars().take(192).collect(),
            Model(model) if openai::supported(service, &model) => {
                if model != s.draft.apis[i].model {
                    state.checked = None;
                    state.search.clear();
                    let mut prefs = s.prefs.clone();
                    prefs.apis[i].model = model;
                    self.save_prefs(prefs);
                } else {
                    state.search.clear();
                }
            }
            Check | Models if state.input.expose().is_empty() && state.confirm == Confirm::None => {
                let id = state.revision.clone();
                if id.is_none() && (matches!(event, Check) || !service.public_catalog()) {
                    self.error = Some(if service == Service::Qwen {
                        "Сначала войдите в аккаунт Qwen."
                    } else {
                        "Сначала сохраните ключ API."
                    });
                    return Task::none();
                };
                let model = s.draft.apis[i].model.clone();
                let check = matches!(event, Check);
                if check {
                    if !state.listed(&s.draft.apis[i]) {
                        self.error = Some("Выберите модель из полученного списка.");
                        return Task::none();
                    }
                    state.checked = None;
                }
                let token = Arc::new(Control::default());
                state.busy = Some(token.clone());
                s.inspections += 1;
                let root = root.clone();
                return Task::perform(
                    io_job(move || {
                        if !check && service.public_catalog() {
                            return openai::Client::public_models(&root, service, &token)
                                .map(Reply::Models);
                        }
                        let id = id.ok_or("Сначала сохраните ключ API.")?;
                        let client = crate::provider::CloudClient::bound(&root, service, &id)?;
                        if check {
                            crate::translate::probe(&client, &model, &token)?;
                            Ok(Reply::Checked(id, model))
                        } else {
                            client.models(&token).map(Reply::Models)
                        }
                    }),
                    move |r| Message::Api(Finished(service, r.and_then(|v| v))),
                );
            }
            _ => {}
        }
        Task::none()
    }
    /// Tasks refer to the exact saved key, never to the key itself.
    fn bind_key(&mut self, service: Service) {
        let i = service as usize;
        let revision = self.session.apis[i].revision.clone().unwrap_or_default();
        let provider = Provider::Api(service, revision);
        if self.session.prefs.apis[i].provider == provider {
            return;
        }
        let mut prefs = self.session.prefs.clone();
        prefs.apis[i].provider = provider;
        self.save_prefs(prefs);
        self.session.before = None;
    }
    /// Earlier builds kept a key without using it until a separate button was pressed.
    pub(crate) fn adopt_key(&mut self, page: Page) {
        if let Page::Api(service) = page
            && self.session.apis[service as usize].revision.is_some()
            && self.session.prefs.apis[service as usize].provider
                == Provider::Api(service, String::new())
        {
            self.bind_key(service);
        }
    }
}
