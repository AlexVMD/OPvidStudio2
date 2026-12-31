//! Consent and installer hand-off. A queued decision only lives in this
//! process and belongs to the exact release the user reviewed.
use super::*;
use crate::{Area, Outcome};

const SKIP: &str = "updates.skip";

pub(super) fn skipped(profile: &Path, id: &str) -> bool {
    store::read(&profile.join(SKIP)).is_ok_and(|value| value == id.as_bytes())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Phase {
    #[default]
    Hidden,
    Review,
    Confirm,
    Queued,
    Preparing,
    Ready,
}

#[derive(Debug, Clone)]
pub enum Decision {
    Review,
    Later,
    Skip,
    Accept,
    Confirm,
    Cancel,
    CloseNow,
    Prepared(Arc<Control>, Result<()>),
}

#[derive(Default)]
pub(crate) struct Application {
    offer: Option<release::Offer>,
    pub(super) deferred: Option<String>,
    skipped: bool,
    prepared: bool,
    pub phase: Phase,
    pub problem: Option<&'static str>,
    pub closing: Option<iced::window::Id>,
}

pub(crate) struct Details<'a> {
    pub offline: bool,
    pub version: &'a str,
    pub bytes: u64,
    pub notes: &'a str,
    pub reset: bool,
}

impl Application {
    pub(super) fn replace(&mut self, offer: Option<release::Offer>, skipped: bool) {
        *self = Self {
            offer,
            skipped,
            deferred: self.deferred.take(),
            ..Self::default()
        };
        if self.advertise() && self.offer.as_ref().map(|o| &o.id) != self.deferred.as_ref() {
            self.phase = Phase::Review;
        }
    }
    pub fn details(&self) -> Option<Details<'_>> {
        let offer = self.offer.as_ref()?;
        Some(Details {
            offline: offer.offline,
            version: &offer.version,
            bytes: offer.bytes,
            notes: if crate::i18n::english() {
                &offer.notes_en
            } else {
                &offer.notes
            },
            reset: offer.reset,
        })
    }
    pub fn advertise(&self) -> bool {
        self.offer.is_some() && !self.skipped
    }
    pub fn pending(&self) -> bool {
        matches!(self.phase, Phase::Queued | Phase::Preparing | Phase::Ready)
    }
    pub fn waiting(&self) -> bool {
        matches!(self.phase, Phase::Queued | Phase::Ready)
    }
}

impl App {
    fn user_dialog_open(&self) -> bool {
        self.choosing
            || self.session.mcp.picking
            || self.work.help
            || self.work.dialog.is_some()
            || self.diagnostics.confirm
            || self.work.dragging
    }

    pub(crate) fn release_dialog(&self) -> bool {
        self.close_after_write.is_none()
            && (self.updates.app.closing.is_some()
                || (matches!(
                    self.updates.app.phase,
                    Phase::Review | Phase::Confirm | Phase::Preparing
                ) && !self.user_dialog_open()))
    }

    pub(crate) fn release_blocked(&self) -> bool {
        let s = &self.session;
        self.unfinished()
            || self.work.active.is_some()
            || !self.work.queue.is_empty()
            || !self.work.leaving.is_empty()
            || self.work.items.iter().any(|m| m.checking.is_some())
            || self.user_dialog_open()
            || self.diagnostics.running
            || s.mcp.loading
            || s.apis.iter().any(|a| a.busy.is_some())
            || self.youtube.checking.is_some()
            || s.refresh.running()
    }

    pub(super) fn release_event(&mut self, decision: Decision) -> Task<Message> {
        let state = &mut self.updates;
        let app = &mut state.app;
        // The installer must not start underneath a close confirmation.
        // Background completion still needs to release the worker token.
        if let Some(id) = app.closing {
            match decision {
                Decision::Later => {
                    app.closing = None;
                    return Task::none();
                }
                Decision::CloseNow => {
                    app.closing = None;
                    if !state.busy {
                        app.phase = Phase::Hidden;
                    }
                    return self.close(id);
                }
                Decision::Prepared(..) => {}
                _ => return Task::none(),
            }
        }
        if let Decision::Prepared(token, result) = decision {
            if app.phase != Phase::Preparing
                || !state.token.as_ref().is_some_and(|t| Arc::ptr_eq(t, &token))
            {
                return Task::none();
            }
            state.busy = false;
            state.token = None;
            state.progress = None;
            let result = if token.cancelled() { Err(STOP) } else { result };
            match result {
                Ok(()) => {
                    app.phase = Phase::Ready;
                    app.prepared = true;
                    state.status = "Установщик проверен.".into();
                }
                Err(e) => {
                    let canceled = e == STOP;
                    state.status = e.into();
                    state.error = !canceled;
                    app.problem = (!canceled).then_some(e);
                    app.phase = if canceled {
                        Phase::Hidden
                    } else {
                        Phase::Review
                    };
                    self.session.engine.log.record(
                        Area::Install,
                        if canceled {
                            Outcome::Cancelled
                        } else {
                            Outcome::Failed
                        },
                        None,
                    );
                }
            }
            return Task::none();
        }
        let Some(offer) = app.offer.as_ref() else {
            return Task::none();
        };
        if self.close_after_write.is_some() || state.busy {
            return Task::none();
        }
        match decision {
            Decision::Review
                if app.phase == Phase::Hidden && self.session.page == Page::Updates =>
            {
                app.phase = Phase::Review;
            }
            Decision::Later if matches!(app.phase, Phase::Review | Phase::Confirm) => {
                app.deferred = Some(offer.id.clone());
                app.phase = Phase::Hidden;
            }
            Decision::Skip if app.phase == Phase::Review => {
                if self
                    .session
                    .engine
                    .profile
                    .as_ref()
                    .is_some_and(|p| store::atomic(&p.root, SKIP, offer.id.as_bytes()).is_ok())
                {
                    app.skipped = true;
                    app.phase = Phase::Hidden;
                    app.problem = None;
                } else {
                    app.problem = Some("Не удалось сохранить выбор. Проверьте доступ к профилю.");
                }
            }
            Decision::Accept if app.phase == Phase::Review => {
                app.problem = None;
                app.phase = if offer.reset {
                    Phase::Confirm
                } else {
                    Phase::Queued
                };
            }
            Decision::Confirm if app.phase == Phase::Confirm && offer.reset => {
                app.phase = Phase::Queued;
            }
            Decision::Cancel if app.waiting() => {
                app.phase = Phase::Hidden;
                state.status = STOP.into();
                state.error = false;
            }
            _ => {}
        }
        Task::none()
    }

    // Called after processing each event, including queue transitions and MCP replies.
    // Recheck activity again after downloading, before spawning the installer.
    pub(crate) fn advance_release(&mut self) -> Option<Task<Message>> {
        if !self.updates.app.waiting()
            || self.close_after_write.is_some()
            || self.updates.app.closing.is_some()
            || self.release_blocked()
        {
            return None;
        }
        let profile = self.session.engine.profile.as_ref()?.root.clone();
        if self.updates.app.prepared {
            self.flush_instruction();
            let result = if self.custom.trim() != self.session.instruction()
                && self.session.instruction_error().is_some()
            {
                Err("Не удалось сохранить инструкцию. Проверьте доступ к профилю Windows.")
            } else {
                release::launch(&profile)
            };
            self.session.engine.log.result(Area::Install, &result);
            self.updates.app.phase = Phase::Hidden;
            match result {
                Ok(()) => {
                    return Some(
                        self.main_window
                            .map_or_else(iced::exit, |id| self.close(id)),
                    );
                }
                Err(e) => {
                    self.updates.app.problem = Some(e);
                    self.updates.app.phase = Phase::Review;
                    self.updates.status = e.into();
                    self.updates.error = true;
                    return None;
                }
            }
        }
        let state = &mut self.updates;
        let offer = state.app.offer.clone()?;
        state.app.phase = Phase::Preparing;
        state.busy = true;
        state.error = false;
        state.status = "Загружаю установщик…".into();
        state.progress = None;
        let token = Arc::new(Control::default());
        state.token = Some(token.clone());
        let done = token.clone();
        let (send, receive) = iced::futures::channel::mpsc::unbounded();
        let task = Task::perform(
            io_job(move || {
                let mut last = None;
                release::prepare(&offer, &profile, &token, |n, total| {
                    let now = Instant::now();
                    if n == total
                        || last.is_none_or(|t| now.duration_since(t) >= Duration::from_millis(100))
                    {
                        let _ = send.unbounded_send(Message::Updates(Event::Progress(
                            token.clone(),
                            n,
                            total,
                        )));
                        last = Some(now);
                    }
                })
            }),
            move |result| {
                Message::Updates(Event::Release(Decision::Prepared(
                    done,
                    result.and_then(|r| r),
                )))
            },
        );
        Some(Task::batch([
            task,
            Task::run(receive, std::convert::identity),
        ]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        desktop::tests::{Screen, open, send},
        i18n::Language,
    };

    fn offer(reset: bool) -> release::Offer {
        release::Offer {
            offline: false,
            version: "20.4.8".into(),
            id: "stable-20.4.8".into(),
            bytes: 45_000_000,
            notes: "Распознавание ускорено".into(),
            notes_en: "Faster transcription".into(),
            digest: "a".repeat(64),
            reset,
        }
    }
    fn choose(app: &mut App, decision: Decision) {
        send(app, Message::Updates(Event::Release(decision)));
    }

    #[test]
    fn later_silences_only_the_same_release_for_this_session() {
        let temp = tempfile::tempdir().unwrap();
        let mut app = open(temp.path());
        app.updates.app.replace(Some(offer(false)), false);
        choose(&mut app, Decision::Later);
        app.updates.app.replace(Some(offer(false)), false);
        assert!(!app.release_dialog() && app.updates.app.advertise());
        let mut newer = offer(false);
        newer.id = "stable-20.4.9".into();
        newer.version = "20.4.9".into();
        app.updates.app.replace(Some(newer), false);
        assert!(app.release_dialog());
        assert!(!temp.path().join(SKIP).exists());
    }

    #[test]
    fn manual_check_can_reopen_a_deferred_offer_with_auto_off() {
        let temp = tempfile::tempdir().unwrap();
        let mut app = open(temp.path());
        let mut screen = Screen::default();
        let mut saved = offer(false);
        saved.offline = true;
        app.updates.app.replace(Some(saved), false);
        assert!(screen.shows(&app, "Для загрузки нужен интернет"));
        Language::English.activate();
        assert!(screen.shows(&app, "Downloading requires an internet connection"));
        Language::Russian.activate();
        choose(&mut app, Decision::Later);
        app.session.page = Page::Updates;
        assert!(!app.updates.auto);
        // Drop the task before polling it and supply a successful reply.
        let _ = app.update_event(Event::Check);
        let token = app.updates.token.clone().unwrap();
        let report = Report {
            release: Some(offer(false)),
            ..Report::default()
        };
        let _ = app.update_event(Event::Done(token, Ok(Arc::new(report))));
        assert!(app.release_dialog());
        assert!(!screen.shows(&app, "Для загрузки нужен интернет"));
    }

    #[test]
    fn startup_shows_release_in_both_languages_and_skips_one_version_only() {
        let temp = tempfile::tempdir().unwrap();
        let mut app = open(temp.path());
        let mut screen = Screen::default();
        app.updates.app.replace(Some(offer(false)), false);
        assert!(screen.shows(&app, "Доступна новая версия"));
        assert!(screen.shows(&app, "20.4.8"));
        assert!(screen.shows(&app, "45,0 МБ"));
        assert!(screen.shows(&app, "Распознавание ускорено"));
        Language::English.activate();
        assert!(screen.shows(&app, "What’s new"));
        assert!(screen.shows(&app, "45.0 MB"));
        assert!(screen.shows(&app, "Faster transcription"));
        assert!(screen.shows(&app, "Skip this version"));
        Language::Russian.activate();
        send(&mut app, Message::Work(crate::work::Event::Browse));
        assert!(!app.choosing);
        send(&mut app, Message::Escape);
        assert!(!app.release_dialog() && !app.updates.busy);
        assert!(!temp.path().join(SKIP).exists());
        app.session.page = Page::Updates;
        choose(&mut app, Decision::Review);
        choose(&mut app, Decision::Skip);
        assert!(skipped(temp.path(), "stable-20.4.8"));
        assert!(!skipped(temp.path(), "stable-20.4.9"));
        app.updates.app.replace(Some(offer(false)), true);
        assert!(!app.release_dialog() && app.updates.new_count() == 0);
        choose(&mut app, Decision::Review);
        assert!(app.release_dialog());
    }

    #[test]
    fn reset_needs_two_actions_and_waits_for_all_work() {
        let temp = tempfile::tempdir().unwrap();
        let mut app = open(temp.path());
        app.updates.app.replace(Some(offer(true)), false);
        app.session.inspections = 1;
        app.work.queue.push_back(9);
        choose(&mut app, Decision::Confirm);
        assert_eq!(app.updates.app.phase, Phase::Review);
        choose(&mut app, Decision::Accept);
        choose(&mut app, Decision::Accept);
        assert_eq!(app.updates.app.phase, Phase::Confirm);
        choose(&mut app, Decision::Confirm);
        assert!(app.updates.app.waiting() && !app.updates.busy);
        app.session.inspections = 0;
        assert!(app.advance_release().is_none());
        app.work.queue.clear();
        // Drop the unpolled task before any network or installer I/O.
        drop(app.advance_release().unwrap());
        assert_eq!(app.updates.app.phase, Phase::Preparing);
        let token = app.updates.token.as_ref().unwrap().clone();
        let stale = Arc::new(Control::default());
        choose(&mut app, Decision::Prepared(stale, Ok(())));
        assert_eq!(app.updates.app.phase, Phase::Preparing);
        app.session.inspections = 1;
        choose(&mut app, Decision::Prepared(token, Ok(())));
        assert_eq!(app.updates.app.phase, Phase::Ready);
        choose(&mut app, Decision::Cancel);
        app.session.inspections = 0;
        assert!(app.advance_release().is_none());
        assert_eq!(app.updates.app.phase, Phase::Hidden);
    }

    #[test]
    fn close_during_preparation_waits_for_explicit_exit() {
        let temp = tempfile::tempdir().unwrap();
        let mut app = open(temp.path());
        app.updates.app.replace(Some(offer(false)), false);
        let _ = app.update_event(Event::Release(Decision::Accept));
        drop(app.advance_release().unwrap());
        let token = app.updates.token.as_ref().unwrap().clone();
        let id = iced::window::Id::unique();
        send(&mut app, Message::Close(id));
        assert_eq!(app.updates.app.closing, Some(id));
        assert!(!token.cancelled());
        send(&mut app, Message::Escape);
        assert_eq!(app.updates.app.closing, None);
        assert_eq!(app.updates.app.phase, Phase::Preparing);
        send(&mut app, Message::Close(id));
        choose(&mut app, Decision::CloseNow);
        assert!(token.cancelled());
        assert_eq!(app.close_after_write, Some(id));
        choose(&mut app, Decision::Prepared(token, Ok(())));
        assert_eq!(app.updates.app.phase, Phase::Hidden);
        assert!(app.close_after_write.is_none());
    }

    #[test]
    fn updates_page_does_not_report_success_without_a_check() {
        let temp = tempfile::tempdir().unwrap();
        let mut app = open(temp.path());
        app.session.page = Page::Updates;
        let mut screen = Screen::default();
        app.updates.status = "Проверка ещё не запускалась.".into();
        assert!(screen.shows(&app, "Проверка ещё не запускалась."));
        assert!(!screen.shows(&app, "Новых версий нет"));
        app.updates.status = "Не удалось получить сведения об обновлениях.".into();
        app.updates.error = true;
        assert!(screen.shows(&app, "Проверить не удалось"));
        assert!(screen.shows(&app, "Проверить сейчас"));
    }

    #[test]
    fn canceled_download_never_hands_off_an_installer() {
        let temp = tempfile::tempdir().unwrap();
        let mut app = open(temp.path());
        app.updates.app.replace(Some(offer(false)), false);
        let _ = app.update_event(Event::Release(Decision::Accept));
        drop(app.advance_release().unwrap());
        let token = app.updates.token.as_ref().unwrap().clone();
        send(
            &mut app,
            Message::Updates(Event::Progress(token.clone(), 30, 80)),
        );
        assert_eq!(app.updates.progress, Some((30, 80)));
        send(&mut app, Message::Updates(Event::Cancel));
        assert!(token.cancelled());
        choose(&mut app, Decision::Prepared(token, Ok(())));
        assert!(!app.updates.busy && !app.updates.app.prepared);
        assert_eq!(app.updates.app.phase, Phase::Hidden);
    }
}
