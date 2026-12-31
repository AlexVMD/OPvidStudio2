//! Desktop owner. The Iced thread hands the idle queue to a worker and
//! receives the same queue back, including all history and diagnostics.
use super::{
    operations::{BUSY, Request},
    pipe::{self, Reply},
};
use crate::{App, Message, engine::Queue, io_job, local::Local, profile::Preferences};
use iced::{
    Subscription, Task,
    futures::{SinkExt, Stream, channel::mpsc, executor::block_on},
};
use std::{
    path::Path,
    sync::{Arc, Mutex, mpsc::SyncSender},
};

type Ticket = (Request, SyncSender<Reply>);
type State = (Queue, Preferences, Option<(SyncSender<Reply>, Reply)>);
#[derive(Clone)]
pub(crate) struct Event(Arc<Mutex<Option<Ticket>>>);
impl std::fmt::Debug for Event {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MCP request")
    }
}

fn incoming(root: &Path) -> impl Stream<Item = Message> + use<> {
    let (mut tx, rx) = mpsc::channel(1);
    let root = root.to_owned();
    let _ = std::thread::Builder::new()
        .name("opvid-mcp".into())
        .spawn(move || {
            let _ = pipe::serve(&root, |req| {
                if let Err(e) = req.validate(&root) {
                    return Some(Err(e.into()));
                }
                let (reply, wait) = std::sync::mpsc::sync_channel(1);
                let event = Event(Arc::new(Mutex::new(Some((req, reply)))));
                block_on(tx.send(Message::McpRequest(event))).ok()?;
                Some(wait.recv().unwrap_or_else(|_| Err(BUSY.into())))
            });
        });
    rx
}

impl App {
    pub(crate) fn host_events(&self) -> Subscription<Message> {
        self.host_root
            .as_ref()
            .map_or_else(Subscription::none, |root| {
                Subscription::run_with(root.clone(), |p| incoming(p))
            })
    }

    pub(crate) fn dispatch_mcp(&mut self, event: Event) -> Task<Message> {
        let Some((request, reply)) = event.0.lock().ok().and_then(|mut v| v.take()) else {
            return Task::none();
        };
        let s = &mut self.session;
        if self.remote.is_some()
            || self.close_after_write.is_some()
            || self.initializing
            || self.choosing
            || self.work.active.is_some()
            || self.updates.busy
            || self.diagnostics.saving
            || s.engine.pending() != 0
            || s.inspections != 0
            || s.auth.busy.is_some()
            || s.models.busy()
            || s.mcp.saving
            || s.mcp.picking
            || s.mcp.loading
            || s.apis.iter().any(|a| a.busy.is_some())
        {
            let _ = reply.send(Err(BUSY.into()));
            return Task::none();
        }
        let mut engine = std::mem::take(&mut s.engine);
        // Keep the profile reference available to the UI until the worker returns.
        s.engine.profile = engine.profile.clone();
        // The list still shows results of these jobs while the worker owns the queue.
        s.engine.jobs = engine.jobs.clone();
        std::mem::swap(&mut engine.warning, &mut s.engine.warning);
        let work = Arc::new(Mutex::new((engine, s.prefs.clone(), None)));
        let id = request.job;
        self.remote = Some(Work {
            state: work.clone(),
            id,
            stage: "Подготовка",
            percent: 0,
            stopping: false,
            prefs: s.prefs.clone(),
        });
        let job = Task::perform(
            io_job(move || {
                let mut state = work.lock().map_err(|_| BUSY)?;
                let (queue, prefs, output) = &mut *state;
                let result = request.run(queue, prefs).map_err(String::from);
                *output = Some((reply, result));
                Ok::<_, &'static str>(())
            }),
            |_| Message::McpReturned,
        );
        Task::batch([
            job,
            id.map_or_else(Task::none, |i| self.observe_mcp(i, false)),
        ])
    }
    pub(crate) fn observe_mcp(&self, id: i64, cancel: bool) -> Task<Message> {
        let Some(root) = self.host_root.clone() else {
            return Task::none();
        };
        if self.remote.as_ref().is_none_or(|w| w.id != Some(id)) {
            return Task::none();
        }
        Task::perform(
            async move {
                if !cancel {
                    futures_timer::Delay::new(std::time::Duration::from_millis(300)).await;
                }
                io_job(move || super::jobs::observe(&root, id, cancel))
                    .await
                    .ok()
                    .and_then(Result::ok)
            },
            move |result| Message::McpActivity(id, result, cancel),
        )
    }
    pub(crate) fn stop_mcp(&mut self, id: i64) -> Task<Message> {
        let Some(work) = self.remote.as_mut().filter(|w| w.id == Some(id)) else {
            return Task::none();
        };
        work.stopping = true;
        let stop = self.observe_mcp(id, true);
        Task::batch([stop, self.say("Останавливаю внешнюю задачу")])
    }
    pub(crate) fn mcp_activity(
        &mut self,
        id: i64,
        data: Option<(String, u8, bool)>,
        cancel: bool,
    ) -> Task<Message> {
        let Some(work) = self.remote.as_mut().filter(|w| w.id == Some(id)) else {
            return Task::none();
        };
        if let Some((stage, percent, stop)) = data {
            work.percent = work.percent.max(percent);
            work.stopping |= stop;
            work.stage = match stage.as_str() {
                "download" => "Скачивание",
                "convert" => "Конвертация",
                "transcribe" => "Распознавание речи",
                "translate" => "Перевод",
                "export" => "Экспорт",
                "install_model" => "Установка модели",
                "done" => "Готово",
                _ => "Подготовка",
            };
        }
        if cancel {
            Task::none()
        } else {
            self.observe_mcp(id, false)
        }
    }
    pub(crate) fn returned_mcp(&mut self) -> Task<Message> {
        if let Some(work) = self.remote.take() {
            let mut state = work.state.lock().unwrap_or_else(|e| e.into_inner());
            let (engine, prefs, output) = &mut *state;
            let s = &mut self.session;
            if engine.warning.is_none() {
                engine.warning = s.engine.warning
            }
            s.engine = std::mem::take(engine);
            // Preferences changed in the window meanwhile are newer than the copy.
            if work.prefs != *prefs {
                s.draft = prefs.clone();
                s.prefs = prefs.clone();
                s.before = None;
            }
            s.local_ready = Local::ALL.map(Local::installed);
            if let Some((reply, result)) = output.take() {
                let _ = reply.send(result);
            }
        }
        self.adopt_jobs();
        let next = self.pump();
        self.finish_or_wait(next)
    }
}
pub(crate) struct Work {
    state: Arc<Mutex<State>>,
    pub(crate) id: Option<i64>,
    pub(crate) stage: &'static str,
    pub(crate) percent: u8,
    pub(crate) stopping: bool,
    prefs: Preferences,
}
