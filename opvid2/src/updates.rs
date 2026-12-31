//! Check is read-only. Applying or reverting always requires a separate confirmation.
#[cfg(feature = "desktop")]
mod network;
pub(crate) mod package;
#[cfg(feature = "desktop")]
mod release;
mod runtime;
mod store;
#[cfg(feature = "desktop")]
mod ui;
#[cfg(feature = "desktop")]
pub(crate) use ui::{Decision, Phase};
#[cfg(test)]
mod tests;
#[cfg(feature = "desktop")]
use crate::{App, Message, Page, io_job};
#[cfg(feature = "desktop")]
use iced::{Subscription, Task};
use opvid2::export::Control;
#[cfg(feature = "desktop")]
use package::{BASE, IDS, Item, KEY, NAMES, URL};
#[cfg(feature = "desktop")]
pub(crate) use runtime::bootstrap;
pub use runtime::{base, folder, initialize_components, issue, version};
use std::path::{Path, PathBuf};
#[cfg(feature = "desktop")]
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, &'static str>;
const STOP: &str = "Операция отменена. Активные версии не изменены.";
#[cfg(feature = "desktop")]
const AUTO: &str = "updates.auto";
fn check(token: &Control) -> Result<()> {
    if token.cancelled() { Err(STOP) } else { Ok(()) }
}
#[cfg(feature = "desktop")]
fn root() -> PathBuf {
    crate::speech::app_dir().join(store::FOLDER)
}
#[cfg(feature = "desktop")]
fn external(id: &str) -> bool {
    match id {
        "cpu" | "cuda" => {
            std::env::var_os("OPVID2_SPEECH_DIR").is_some_and(|s| Path::new(&s).is_absolute())
        }
        "ffmpeg" => std::env::var_os("OPVID2_FFMPEG_DIR").is_some(),
        _ => false,
    }
}

#[cfg(feature = "desktop")]
#[derive(Clone, Debug)]
pub struct Row {
    pub name: &'static str,
    pub installed: String,
    pub available: String,
    pub bytes: u64,
    item: Option<Item>,
}
#[cfg(feature = "desktop")]
#[derive(Default, Clone, Debug)]
pub struct Report {
    snapshot: store::Snapshot,
    rows: Vec<Row>,
    status: String,
    error: bool,
    release: Option<release::Offer>,
    skipped: bool,
    previous_error: Option<&'static str>,
}
#[cfg(feature = "desktop")]
#[derive(Debug, Clone)]
pub enum Event {
    Release(Decision),
    Auto(bool),
    Hourly,
    Check,
    Install(Option<usize>),
    Rollback,
    Cancel,
    Progress(Arc<Control>, u64, u64),
    Done(Arc<Control>, Result<Arc<Report>>),
}
#[cfg(feature = "desktop")]
#[derive(Default)]
pub struct State {
    pub(crate) app: ui::Application,
    pub auto: bool,
    pub rows: Vec<Row>,
    pub busy: bool,
    operation: Option<crate::Area>,
    pub progress: Option<(u64, u64)>,
    pub status: String,
    pub error: bool,
    pub rollback: bool,
    pub restart: bool,
    snapshot: store::Snapshot,
    token: Option<Arc<Control>>,
}
#[cfg(feature = "desktop")]
impl State {
    pub fn stop(&self) {
        if let Some(t) = &self.token {
            t.cancel();
        }
    }
    pub fn partial_check(&self) -> bool {
        self.status.starts_with(network::NOT_PUBLISHED)
            || self
                .rows
                .iter()
                .any(|r| r.available.starts_with("На GitHub ·"))
    }
    pub fn notice(&self) -> bool {
        self.restart || self.new_count() > 0 || runtime::issue()
    }
    pub fn new_count(&self) -> usize {
        self.rows.iter().filter(|r| r.bytes > 0).count() + usize::from(self.app.advertise())
    }
    fn accept(&mut self, r: Report) {
        self.snapshot = r.snapshot;
        self.rollback = self.snapshot.previous.is_some();
        self.restart = self.snapshot.current != runtime::running();
        self.status = r.status;
        self.error = r.error;
        self.rows = r.rows;
        if self.restart && !runtime::issue() {
            let pending: Vec<_> = self
                .snapshot
                .current
                .iter()
                .filter_map(|p| package::validate(p.clone(), KEY, false).ok())
                .collect();
            for (row, id) in self.rows.iter_mut().zip(IDS) {
                let next = pending
                    .iter()
                    .find(|item| item.package.id == id)
                    .map(|item| item.package.version.as_str());
                if next != runtime::version(id).as_deref() {
                    row.available = next.map_or_else(
                        || "Возврат к исходной".into(),
                        |v| format!("Подготовлено · {v}"),
                    );
                }
                row.bytes = 0;
                row.item = None;
            }
        }
    }
    fn selected(&self, which: Option<usize>) -> Vec<Item> {
        self.rows
            .iter()
            .enumerate()
            .filter(|(i, _)| which.is_none_or(|n| *i == n))
            .filter_map(|(_, r)| r.item.clone())
            .collect()
    }
}

#[cfg(feature = "desktop")]
fn offers(root: &Path, token: &Control) -> Result<Vec<Item>> {
    let bytes = match URL {
        Some(url) => network::catalog(url, token)?,
        None => store::read(&root.join("feed/catalog.json"))?,
    };
    package::catalog(&bytes, KEY)
}
#[cfg(feature = "desktop")]
fn inventory(
    base: &Path,
    i: usize,
    online: bool,
    verify: bool,
    token: &Control,
) -> (String, Option<Item>) {
    let id = IDS[i];
    if external(id) {
        return ("Внешняя папка".into(), None);
    }
    if let Some(v) = runtime::version(id) {
        return (v, None);
    }
    match id {
        "app" => (BASE[0].into(), None),
        "yt" | "deno" => {
            let item = package::builtin(id).expect("embedded download component");
            let exe = base.join("download").join(&item.package.files[0].name);
            if !exe.is_file() {
                return ("Отсутствует".into(), online.then_some(item));
            }
            if !verify {
                return ("Установлен".into(), None);
            }
            if store::verified_base(&exe, &item, token) {
                (BASE[i].into(), None)
            } else {
                ("Другая сборка".into(), None)
            }
        }
        "ffmpeg" => {
            let tools = package::required(id)
                .iter()
                .all(|name| crate::speech::utility(name).is_some());
            let packaged = ["", "ffmpeg", "ffmpeg/bin"]
                .iter()
                .any(|dir| base.join(dir).join("ffmpeg.exe").is_file());
            (
                if !tools {
                    "Нет пары"
                } else if packaged {
                    "Сборка 01.06.2022"
                } else {
                    "Из PATH"
                }
                .into(),
                None,
            )
        }
        _ => {
            let (dir, label) = match id {
                "cpu" => ("speech/cpu", "b5907"),
                "cuda" => ("speech/cuda", "b5907"),
                "llama" => ("tools/gemma/b13810", "b13810"),
                _ => ("tools/argos", "4.8.1"),
            };
            (
                if package::required(id)
                    .iter()
                    .all(|n| base.join(dir).join(n).is_file())
                {
                    label
                } else {
                    "Отсутствует"
                }
                .into(),
                None,
            )
        }
    }
}
#[cfg(feature = "desktop")]
fn inspect(online: bool, manual: bool, profile: &Path, token: &Control) -> Result<Report> {
    let base = crate::speech::app_dir();
    let root = root();
    let snapshot = store::load(&root)?;
    let configured = KEY.is_some();
    let mut error = runtime::issue();
    let mut note = if !online {
        "Проверка ещё не запускалась."
    } else if !configured {
        "Каталог выпусков OPvid пока не подключён. Версии yt-dlp и Deno сверяются с GitHub."
    } else {
        "Проверка завершена."
    }
    .to_string();
    let mut candidates = vec![];
    let mut release = None;
    let mut unpublished = false;
    let mut full_scan = online;
    let mut record_scan = false;
    if online && configured {
        let result = if release::enabled() {
            release::inspect(profile, manual, token)
        } else {
            offers(&root, token).map(|items| release::Catalog {
                app: None,
                items,
                offline: false,
                check_components: true,
            })
        };
        match result {
            Ok(catalog) => {
                if !runtime::issue() {
                    release = catalog.app;
                }
                if catalog.offline {
                    error = true;
                    note = "Не удалось связаться с GitHub. Показаны сохранённые сведения об обновлениях.".into();
                }
                full_scan = catalog.check_components;
                record_scan = release::enabled() && full_scan && !error;
                candidates = catalog.items;
            }
            Err(e) => {
                unpublished = e == network::NOT_PUBLISHED;
                error = !unpublished;
                note = e.into()
            }
        }
    }
    check(token)?;
    // The signed channel is authoritative and can be cached or wholly offline.
    // Legacy builds have no release feed and still show informational GitHub tags.
    let upstream = online && (!release::enabled() || unpublished);
    let tags = if upstream {
        network::upstream(token)
    } else {
        [None, None]
    };
    if upstream && tags.iter().any(Option::is_none) {
        note.push_str(" · GitHub ответил не по всем компонентам.");
        error = true;
    }
    if runtime::issue() {
        note = "Запущен резервный набор. Проверьте предыдущую версию перед откатом.".into()
    }
    let mut rows = vec![];
    for (i, &id) in IDS.iter().enumerate() {
        check(token)?;
        let current = runtime::version(id).unwrap_or_else(|| BASE[i].into());
        let offer = candidates
            .iter()
            .find(|p| p.package.id == id && runtime::newer(&p.package.version, &current));
        // A cached timestamp never authorizes replacing an unrecognized executable.
        let (installed, built) = inventory(&base, i, online, full_scan || offer.is_some(), token);
        // Never opt users into optional engines, replace unknown builds, or
        // include a full-installer release in a batch of component updates.
        let optional = matches!(id, "cuda" | "llama" | "ct2") && installed == "Отсутствует";
        let unmanaged = installed == "Другая сборка" || installed == "Из PATH" || external(id);
        let item =
            if optional || unmanaged || runtime::issue() || (id == "app" && release::enabled()) {
                None
            } else {
                offer.cloned().or(built)
            };
        let available = if optional {
            "По запросу".into()
        } else if unmanaged {
            "Вручную".into()
        } else if !online {
            "—".into()
        } else if let Some(p) = &item {
            p.package.version.clone()
        } else if upstream && matches!(id, "yt" | "deno") {
            match &tags[i - 1] {
                None => "GitHub недоступен".to_owned(),
                Some(tag) if tag == &current => "Актуально".into(),
                Some(tag) => format!("На GitHub · {tag}"),
            }
        } else if !configured || unpublished {
            "—".into()
        } else if error {
            "Не проверено".into()
        } else {
            "Нет новых версий".into()
        };
        rows.push(Row {
            name: NAMES[i],
            installed,
            available,
            bytes: item.as_ref().map_or(0, Item::bytes),
            item,
        });
    }
    check(token)?;
    rows.push(Row {
        name: "Qwen Code",
        installed: if crate::qwen::available() {
            "0.34.0"
        } else {
            "Недоступен"
        }
        .into(),
        available: "Версия закреплена".into(),
        bytes: 0,
        item: None,
    });
    let previous_error = release::previous_error(profile);
    check(token)?;
    if record_scan {
        release::components_checked(profile);
    }
    if let Some(previous) = previous_error {
        error = true;
        note = previous.to_owned();
    }
    Ok(Report {
        previous_error,
        skipped: !manual
            && release
                .as_ref()
                .is_some_and(|o| ui::skipped(profile, &o.id)),
        release,
        snapshot,
        rows,
        status: note,
        error,
    })
}

#[cfg(feature = "desktop")]
fn update_ticks(period: &Duration) -> impl iced::futures::Stream<Item = Message> + use<> {
    iced::futures::stream::unfold(*period, |period| async move {
        futures_timer::Delay::new(period).await;
        Some((Message::Updates(Event::Hourly), period))
    })
}

#[cfg(feature = "desktop")]
impl App {
    fn can_poll_updates(&self) -> bool {
        let s = &self.updates;
        s.auto
            && !s.busy
            && s.app.phase == Phase::Hidden
            && s.app.closing.is_none()
            && !runtime::issue()
            && self.session.engine.profile.is_some()
            && self.close_after_write.is_none()
    }
    pub(crate) fn update_events(&self) -> Subscription<Message> {
        if self.can_poll_updates() {
            Subscription::run_with(Duration::from_secs(3600), update_ticks)
        } else {
            Subscription::none()
        }
    }
    pub(crate) fn init_updates(&mut self) -> Task<Message> {
        let Some(db) = &self.session.engine.profile else {
            return Task::none();
        };
        self.updates.auto = !store::read(&db.root.join(AUTO)).is_ok_and(|bytes| bytes == b"0");
        self.start_updates(None)
    }
    fn start_updates(&mut self, action: Option<Event>) -> Task<Message> {
        let Some(profile) = self
            .session
            .engine
            .profile
            .as_ref()
            .map(|db| db.root.clone())
        else {
            return Task::none();
        };
        let state = &mut self.updates;
        let token = Arc::new(Control::default());
        state.busy = true;
        state.operation = Some(match action {
            Some(Event::Install(_)) => crate::Area::Install,
            Some(Event::Rollback) => crate::Area::Rollback,
            _ => crate::Area::Updates,
        });
        state.token = Some(token.clone());
        state.progress = None;
        state.error = false;
        state.status = match action {
            Some(Event::Rollback) => "Проверяю предыдущие версии…",
            Some(Event::Install(_)) => "Готовлю обновление…",
            _ => "Проверяю компоненты…",
        }
        .into();
        let online = (state.auto && !runtime::issue()) || matches!(action, Some(Event::Check));
        let snapshot = state.snapshot.clone();
        let rows = state.rows.clone();
        let items = if let Some(Event::Install(which)) = &action {
            Some(state.selected(*which))
        } else {
            None
        };
        let done = token.clone();
        let (tx, rx) = iced::futures::channel::mpsc::unbounded();
        let task = Task::perform(
            io_job(move || {
                if matches!(action, None | Some(Event::Check | Event::Hourly)) {
                    return inspect(
                        online,
                        matches!(action, Some(Event::Check)),
                        &profile,
                        &token,
                    )
                    .map(Arc::new);
                }
                let mut last = None;
                let next = store::commit(
                    &root(),
                    &snapshot,
                    items.as_deref(),
                    KEY,
                    URL,
                    &token,
                    |n, total| {
                        let at = Instant::now();
                        if n == total
                            || last
                                .is_none_or(|t| at.duration_since(t) >= Duration::from_millis(100))
                        {
                            let _ = tx.unbounded_send(Message::Updates(Event::Progress(
                                token.clone(),
                                n,
                                total,
                            )));
                            last = Some(at);
                        }
                    },
                )?;
                let mut rows = rows;
                for row in &mut rows {
                    row.bytes = 0;
                    row.item = None;
                    row.available = "—".into();
                }
                let status = if items.is_some() {
                    "Обновление подготовлено."
                } else if next.current == runtime::running() {
                    "Прежний набор сохранён."
                } else {
                    "Откат подготовлен."
                };
                Ok(Arc::new(Report {
                    previous_error: None,
                    release: None,
                    skipped: false,
                    snapshot: next,
                    rows,
                    status: status.into(),
                    error: false,
                }))
            }),
            move |r| Message::Updates(Event::Done(done, r.and_then(|r| r))),
        );
        Task::batch([task, Task::run(rx, std::convert::identity)])
    }
    pub(crate) fn update_event(&mut self, event: Event) -> Task<Message> {
        use Event::*;
        let on_page = self.session.page == Page::Updates;
        let s = &mut self.updates;
        match event {
            Release(decision) => return self.release_event(decision),
            Done(t, r) if s.token.as_ref().is_some_and(|x| Arc::ptr_eq(x, &t)) => {
                s.busy = false;
                s.token = None;
                s.progress = None;
                let area = s.operation.take().unwrap_or(crate::Area::Updates);
                if r.as_ref()
                    .is_ok_and(|report| report.error || runtime::issue())
                {
                    self.session
                        .engine
                        .log
                        .record(area, crate::Outcome::Attention, None);
                } else {
                    self.session.engine.log.result(area, &r);
                }
                match r {
                    Ok(report) => {
                        let mut report = Arc::unwrap_or_clone(report);
                        if area == crate::Area::Updates {
                            s.app.replace(report.release.take(), report.skipped);
                            s.app.problem = report.previous_error;
                        }
                        s.accept(report);
                    }
                    Err(e) => {
                        s.error = e != STOP;
                        s.status = e.into()
                    }
                }
                return self.finish_or_wait(Task::none());
            }
            Progress(t, n, total) if s.token.as_ref().is_some_and(|x| Arc::ptr_eq(x, &t)) => {
                s.progress = Some((n, total));
                if n == total {
                    s.status = if s.app.phase == Phase::Preparing {
                        "Проверяю установщик…"
                    } else {
                        "Проверяю файлы и запуск…"
                    }
                    .into();
                }
            }
            Cancel if s.busy => s.stop(),
            Hourly => {
                if self.can_poll_updates() {
                    return self.start_updates(Some(Hourly));
                }
            }
            _ if !on_page || self.close_after_write.is_some() => {}
            Auto(value) => {
                if let Some(db) = &self.session.engine.profile {
                    if store::atomic(&db.root, AUTO, if value { b"1" } else { b"0" }).is_ok() {
                        s.auto = value
                    } else {
                        s.status = "Не удалось сохранить настройку проверки.".into();
                        s.error = true
                    }
                }
            }
            _ if s.busy || s.app.pending() => {}
            Check if self.session.engine.profile.is_some() => {
                s.app.deferred = None;
                return self.start_updates(Some(Check));
            }
            Install(i) if s.restart || s.selected(i).is_empty() => {}
            Rollback if !s.rollback => {}
            Install(_) | Rollback => {
                if self.release_blocked() {
                    let s = &mut self.updates;
                    s.error = true;
                    s.status = "Дождитесь завершения очереди, загрузок и проверок.".into();
                } else {
                    return self.start_updates(Some(event));
                }
            }
            _ => {}
        }
        Task::none()
    }
}
