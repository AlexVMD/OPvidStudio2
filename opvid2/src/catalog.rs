//! Read-only discovery at startup for a configured Codex account and on settings pages.
//! This route never calls translation, account login, or key writes.
use crate::{App, Message, Page, api::Confirm, codex, io_job};
use iced::{
    Subscription, Task,
    futures::{Stream, stream},
};
use opvid2::export::Control;
use std::{sync::Arc, time::Duration};

use crate::provider::ModelCatalog as Watch;
type Listing = (Vec<String>, codex::Reasoning);
#[derive(Clone, Debug)]
pub enum Event {
    Tick(Watch),
    Ready(Watch, Arc<Control>, Result<Listing, &'static str>),
}
#[derive(Default)]
pub struct Refresh {
    token: Option<Arc<Control>>,
    pub error: Option<&'static str>,
}
impl Refresh {
    pub fn running(&self) -> bool {
        self.token.is_some()
    }
    pub fn stop(&mut self) {
        if let Some(token) = self.token.take() {
            token.cancel();
        }
        self.error = None;
    }
}
fn ticks(key: &(Watch, u8)) -> impl Stream<Item = Message> + use<> {
    stream::unfold((key.0.clone(), true), |(target, first)| async move {
        if !first {
            futures_timer::Delay::new(Duration::from_secs(60)).await;
        }
        Some((
            Message::Catalog(Event::Tick(target.clone())),
            (target, false),
        ))
    })
}
impl App {
    pub fn catalog_target(&self) -> Option<Watch> {
        let s = &self.session;
        if self.close_after_write.is_some() || !s.engine.profile.as_ref()?.root.is_absolute() {
            return None;
        }
        match s.page {
            Page::Codex => Some(Watch::Codex(s.draft.codex.shared)),
            Page::Task
                if s.prefs.selected == crate::profile::Choice::Codex
                    && (self.work.clip == crate::work::Stage::Translation
                        && self.work.selected.is_some()
                        || !s.prefs.codex.model.is_empty()
                            && s.auth.unchecked(s.prefs.codex.shared)) =>
            {
                Some(Watch::Codex(s.prefs.codex.shared))
            }
            Page::Api(service) if service.public_catalog() => Some(Watch::Api(service, None)),
            Page::Api(service) => Some(Watch::Api(
                service,
                Some(s.apis[service as usize].revision.clone()?),
            )),
            _ => None,
        }
    }
    pub fn catalog_events(&self) -> Subscription<Message> {
        self.catalog_target()
            .map_or_else(Subscription::none, |target| {
                // Navigation cancels in-flight requests. Restart immediately even
                // if the new page is checking the same account as the previous one.
                let scope = match self.session.page {
                    Page::Task => 1,
                    _ => 0,
                };
                Subscription::run_with((target, scope), ticks)
            })
    }
    pub fn catalog_event(&mut self, event: Event) -> Task<Message> {
        let current = self.catalog_target();
        let s = &mut self.session;
        match event {
            Event::Tick(target) => {
                if current.as_ref() != Some(&target) || s.refresh.token.is_some() {
                    return Task::none();
                }
                match target {
                    Watch::Api(service, _) => {
                        let state = &s.apis[service as usize];
                        if state.busy.is_some()
                            || state.confirm != Confirm::None
                            || !state.input.expose().is_empty()
                        {
                            return Task::none();
                        }
                    }
                    Watch::Codex(_) if s.auth.busy.is_some() => return Task::none(),
                    _ => {}
                }
                let root = s.engine.profile.as_ref().unwrap().root.clone();
                let token = Arc::new(Control::default());
                if let Watch::Codex(shared) = target {
                    s.auth.tracking(shared, &token);
                }
                s.refresh.token = Some(token.clone());
                s.inspections += 1;
                let (request, worker) = (target.clone(), token.clone());
                Task::perform(
                    io_job(move || {
                        if worker.cancelled() {
                            return Err("Запрос отменён.");
                        }
                        request.fetch_catalog(&root, &worker)
                    }),
                    move |r| {
                        Message::Catalog(Event::Ready(
                            target.clone(),
                            token.clone(),
                            r.and_then(|v| v),
                        ))
                    },
                )
            }
            Event::Ready(target, token, result) => {
                s.inspections = s.inspections.saturating_sub(1);
                if !s
                    .refresh
                    .token
                    .as_ref()
                    .is_some_and(|active| Arc::ptr_eq(active, &token))
                {
                    return Task::none();
                }
                s.refresh.token = None;
                if token.cancelled() || current.as_ref() != Some(&target) {
                    return Task::none();
                }
                if result.as_ref().is_ok_and(|v| v.0.is_empty()) {
                    s.engine
                        .log
                        .record(crate::Area::Catalog, crate::Outcome::Failed, None);
                } else if result.is_err() || s.refresh.error.is_some() {
                    s.engine.log.result(crate::Area::Catalog, &result);
                }
                if let Watch::Codex(shared) = target {
                    if s.auth.busy.is_some() || s.draft.codex.shared != shared {
                        return Task::none();
                    }
                    match result {
                        Ok((models, reasoning)) if !models.is_empty() => {
                            s.refresh.error = None;
                            s.install_codex(codex::Catalog {
                                shared,
                                models,
                                reasoning,
                            });
                            // The first model of a new account is chosen without the user.
                            if s.draft.codex != s.prefs.codex {
                                let before = s.before.clone();
                                self.save_codex();
                                self.session.before = before;
                            }
                        }
                        other => {
                            let e = other.err().unwrap_or(codex::CATALOG_ERROR);
                            s.refresh.error = Some(e);
                            s.auth.failed(shared, e);
                        }
                    }
                    return Task::none();
                }
                let models = match result {
                    Ok((ids, _)) if !ids.is_empty() => ids,
                    Ok(_) => {
                        s.refresh.error = Some("Сервис вернул пустой каталог.");
                        return Task::none();
                    }
                    Err(e) => {
                        s.refresh.error = Some(e);
                        return Task::none();
                    }
                };
                s.refresh.error = None;
                if let Watch::Api(service, _) = target {
                    let i = service as usize;
                    s.apis[i].install(models, &s.draft.apis[i]);
                }
                Task::none()
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::account::Action as AccountAction;

    fn complete(app: &mut App, result: Result<Vec<String>, &'static str>) {
        let target = app.catalog_target().unwrap();
        let token = Arc::new(Control::default());
        app.session.refresh.token = Some(token.clone());
        app.session.inspections += 1;
        let _ = app.catalog_event(Event::Ready(
            target,
            token,
            result.map(|ids| (ids, Default::default())),
        ));
    }

    #[test]
    fn startup_checks_only_saved_codex_and_stops_after_first_result() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App {
            session: crate::Session::initialized(crate::Profile::open(dir.path()).unwrap()),
            ..Default::default()
        };
        assert_eq!(app.catalog_target(), None);
        app.session.prefs.codex.model = "gpt-6.3-astra".into();
        app.session.draft = app.session.prefs.clone();
        assert_eq!(app.catalog_target(), Some(Watch::Codex(true)));
        complete(&mut app, Ok(vec!["gpt-6.3-astra".into()]));
        assert!(app.session.auth.connected(true));
        assert!(app.catalog_target().is_none());
        // The translation of an open material watches the account again.
        app.work.selected = Some(1);
        app.work.clip = crate::work::Stage::Translation;
        assert_eq!(app.catalog_target(), Some(Watch::Codex(true)));
        complete(&mut app, Err(codex::NO_ACCOUNT));
        assert!(!app.session.auth.connected(true));
        assert!(!app.session.ready(&app.session.prefs.codex));
        assert!(app.session.auth.list(true).is_none());
        assert_eq!(app.session.prefs.codex.model, "gpt-6.3-astra");
    }

    #[test]
    fn automatic_checks_keep_logins_separate_and_reject_late_replies() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App {
            session: crate::Session::initialized(crate::Profile::open(dir.path()).unwrap()),
            ..Default::default()
        };
        app.session.page = Page::Codex;
        complete(&mut app, Ok(vec!["gpt-6.2-sol".into()]));
        // The first model of a new account is chosen without the user.
        assert_eq!(app.session.prefs.codex.model, "gpt-6.2-sol");
        assert!(app.session.before.is_none());
        let delayed = Arc::new(Control::default());
        app.session.refresh.token = Some(delayed.clone());
        app.session.inspections += 1;
        let _ = app.update(Message::Account(AccountAction::Shared(false)));
        assert!(delayed.cancelled());
        assert_eq!(app.session.auth.status(false), "Не проверено");
        complete(&mut app, Ok(vec!["private-model".into()]));
        let _ = app.catalog_event(Event::Ready(
            Watch::Codex(true),
            delayed,
            Err(codex::NO_ACCOUNT),
        ));
        assert_eq!(app.session.auth.status(false), "Подключён");
        assert_eq!(app.session.auth.status(true), "Подключён");
        assert_eq!(app.session.draft.codex.model, "private-model");
        complete(&mut app, Err(codex::NO_ACCOUNT));
        assert_eq!(app.session.auth.status(false), "Нет входа");
        assert!(app.session.auth.connected(true));
        assert!(!app.session.ready(&app.session.draft.codex));
        assert_eq!(app.session.inspections, 0);
    }

    #[test]
    fn verified_login_with_failed_catalog_allows_explicit_manual_id_only() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App {
            session: crate::Session::initialized(crate::Profile::open(dir.path()).unwrap()),
            ..Default::default()
        };
        app.session.page = Page::Codex;
        complete(&mut app, Err(codex::CATALOG_ERROR));
        assert!(app.session.auth.connected(true));
        let _ = app.account(AccountAction::Manual("--help".into()));
        assert!(app.session.prefs.codex.model.is_empty());
        let _ = app.account(AccountAction::Manual("brand-new".into()));
        complete(&mut app, Ok(vec!["old".into()]));
        assert_eq!(app.session.draft.codex.model, "brand-new");
        assert_eq!(app.session.prefs.codex.model, "brand-new");
        assert!(app.session.ready(&app.session.prefs.codex));
        complete(&mut app, Err(codex::NO_ACCOUNT));
        assert!(!app.session.ready(&app.session.prefs.codex));
    }
    #[test]
    fn refreshed_codex_list_keeps_old_choice_and_requires_review_if_removed() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App {
            session: crate::Session::initialized(crate::Profile::open(dir.path()).unwrap()),
            ..Default::default()
        };
        app.session.draft.codex.model = "existing".into();
        app.session.page = Page::Codex;
        let target = app.catalog_target().unwrap();
        for (models, ready) in [
            (vec!["existing".into(), "next-gen".into()], true),
            (vec!["next-gen".into()], false),
        ] {
            let token = Arc::new(Control::default());
            app.session.refresh.token = Some(token.clone());
            app.session.inspections += 1;
            let _ = app.catalog_event(Event::Ready(
                target.clone(),
                token,
                Ok((models, Default::default())),
            ));
            assert_eq!(app.session.draft.codex.model, "existing");
            assert_eq!(app.session.ready(&app.session.draft.codex), ready);
            assert!(
                app.session
                    .auth
                    .catalog
                    .as_ref()
                    .unwrap()
                    .models
                    .iter()
                    .any(|m| m == "next-gen")
            );
        }
    }
    #[test]
    #[ignore = "Запрос списка через установленный Codex CLI без перевода"]
    fn live_codex_discovery() {
        let root = tempfile::tempdir().unwrap();
        let client = codex::Client::new(root.path(), true).unwrap();
        let catalog = client
            .account(codex::Account::Check, &Control::default())
            .unwrap()
            .unwrap();
        assert!(!catalog.models.is_empty());
        eprintln!("Codex — {} моделей", catalog.models.len());
    }
}
