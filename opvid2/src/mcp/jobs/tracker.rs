//! Runs at the actual owner, including inside Iced when a worker forwards
//! the job. The cancellation watcher remains active during blocking I/O.
use super::*;
use crate::{engine::Ticket, export::Control};
use std::{
    cell::Cell,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
};

#[derive(Default)]
struct Stop {
    active: Mutex<Arc<Control>>,
    stopped: AtomicBool,
}
impl Stop {
    fn cancel(&self) {
        self.stopped.store(true, Ordering::Release);
        if let Ok(control) = self.active.lock() {
            control.cancel();
        }
    }
}

pub(in crate::mcp) struct Tracker {
    db: Connection,
    id: i64,
    checkpoint: Option<i64>,
    stages: Vec<&'static str>,
    step: Cell<usize>,
    last: Cell<usize>,
    stop: Arc<Stop>,
    end: mpsc::Sender<()>,
    monitor: Option<thread::JoinHandle<()>>,
    _lease: fs::File,
}

impl Drop for Tracker {
    fn drop(&mut self) {
        let _ = self.end.send(());
        if let Some(m) = self.monitor.take() {
            let _ = m.join();
        }
    }
}

fn stages(req: &Request) -> Vec<&'static str> {
    if req.name != "run_pipeline" {
        return vec!["operation"];
    }
    let mut names = vec![];
    if req.args.get("url").is_some() {
        names.push("download");
    }
    if req.args.get("container").is_some() {
        names.push("convert");
    }
    names.push("transcribe");
    if req.args.get("target").is_some() {
        names.push("translate");
    }
    names
}

impl Tracker {
    pub(in crate::mcp) fn attach(root: &Path, request: &Request) -> Result<Self> {
        let lease = worker::execution(root)?;
        let db = database(root)?;
        let id = request.job.ok_or(HIDDEN)?;
        let row = Row::load(&db, id)?;
        if row.state != "running"
            || row.stop
            || request.policy != row.request.policy
            || request.name != row.request.name
            || request.args != row.request.args
        {
            return Err(HIDDEN);
        }
        let stop = Arc::new(Stop::default());
        let (end, rx) = mpsc::channel();
        let policy = request.policy;
        let root = root.to_owned();
        let observer = stop.clone();
        let reader = database(&root)?;
        let monitor = thread::Builder::new()
            .name("mcp-cancel".into())
            .spawn(move || {
                while let Err(mpsc::RecvTimeoutError::Timeout) =
                    rx.recv_timeout(Duration::from_millis(100))
                {
                    let live = reader
                        .query_row(
                            "SELECT state='running' AND stop=0 FROM tasks WHERE id=?",
                            [id],
                            |r| r.get::<_, bool>(0),
                        )
                        .unwrap_or(false);
                    if !live || !operations::policy(&root).is_ok_and(|(_, hash)| hash == policy) {
                        observer.cancel();
                        break;
                    }
                }
            })
            .safe()?;
        if request.name == "install_model" {
            db.execute("UPDATE tasks SET stage='install_model' WHERE id=?", [id])
                .safe()?;
        }
        Ok(Self {
            db,
            id,
            checkpoint: row.checkpoint,
            stages: stages(request),
            step: Cell::new(0),
            last: Cell::new(0),
            stop,
            end,
            monitor: Some(monitor),
            _lease: lease,
        })
    }
    pub(in crate::mcp) fn token(&self) -> Arc<Control> {
        self.stop
            .active
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
    pub(in crate::mcp) fn cancelled(&self) -> bool {
        self.stop.stopped.load(Ordering::Acquire)
    }
    pub(in crate::mcp) fn watch(&self, control: Arc<Control>) {
        let mut active = self.stop.active.lock().unwrap_or_else(|e| e.into_inner());
        *active = control;
        if self.cancelled() {
            active.cancel();
        }
    }
    pub(in crate::mcp) fn checkpoint(&self) -> Option<i64> {
        self.checkpoint
    }
    pub(in crate::mcp) fn check_destination(
        &self,
        prefs: &crate::profile::Preferences,
    ) -> Result<()> {
        // A queued cloud request from an older server has no pin. Fail closed.
        let matched: bool = self
            .db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM cloud_pins WHERE job=? AND destination=?)",
                params![self.id, destination(prefs).as_slice()],
                |r| r.get(0),
            )
            .safe()?;
        if !matched {
            return Err(
                "Настройки облачного перевода изменились или не были сохранены. Проверьте подключение и модель.",
            );
        }
        Ok(())
    }
    pub(in crate::mcp) fn bind(&self, signature: &[u8]) -> Result<()> {
        let hash = Sha256::digest(signature);
        let n = self
            .db
            .execute(
                "UPDATE tasks SET binding=?1 WHERE id=?2 AND (binding IS NULL OR binding=?1)",
                params![&hash[..], self.id],
            )
            .safe()?;
        if n != 1 {
            return Err("Исходный файл или настройки изменились. Продолжение невозможно.");
        }
        Ok(())
    }
    pub(in crate::mcp) fn start(&self, ticket: &Ticket, stage: &str) -> Result<()> {
        self.watch(ticket.token.clone());
        if self.cancelled() {
            return Err(CANCEL);
        }
        let n = self
            .db
            .execute(
                "UPDATE tasks SET checkpoint=?,stage=?,updated=CURRENT_TIMESTAMP
            WHERE id=? AND state='running' AND stop=0",
                params![ticket.id, stage, self.id],
            )
            .safe()?;
        if n != 1 {
            self.stop.cancel();
            return Err(CANCEL);
        }
        self.step
            .set(self.stages.iter().position(|s| *s == stage).unwrap_or(0));
        self.progress(0, 100);
        Ok(())
    }
    pub(in crate::mcp) fn progress(&self, done: usize, total: usize) {
        if total == 0 {
            return;
        }
        let step = done.min(total).saturating_mul(100) / total;
        let percent = ((100 * self.step.get() + step) / self.stages.len()).min(99);
        if percent > self.last.get() {
            if self.db.execute("UPDATE tasks SET progress=?,updated=CURRENT_TIMESTAMP WHERE id=? AND state='running'",
                params![percent as i64,self.id]).is_err(){self.stop.cancel();}
            self.last.set(percent);
        }
    }
    pub(in crate::mcp) fn published(&self, id: i64, path: &Path, hash: [u8; 32]) -> Result<()> {
        let name = path.file_name().and_then(|n| n.to_str()).ok_or(MISSING)?;
        Workspace::validate_name(name)?;
        let len = i64::try_from(path.metadata().map_err(|_| MISSING)?.len()).safe()?;
        let digest = hash.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let n = self
            .db
            .execute(
                "INSERT INTO artifacts(job,engine,name,bytes,sha256) VALUES(?,?,?,?,?)
            ON CONFLICT(job,engine) DO UPDATE SET name=excluded.name
            WHERE name=excluded.name AND bytes=excluded.bytes AND sha256=excluded.sha256",
                params![self.id, id, name, len, digest],
            )
            .safe()?;
        if n != 1 {
            return Err(MISSING);
        }
        Ok(())
    }
    pub(in crate::mcp) fn finish(&self, result: &Result<Value>) -> Result<()> {
        let error = result.as_ref().err().copied();
        self.db.execute("UPDATE tasks SET
            state=CASE WHEN ?1 IS NULL THEN 'done' WHEN stop=1 OR ?2 THEN 'cancelled' ELSE 'failed' END,
            stage=CASE WHEN ?1 IS NULL THEN 'done' ELSE stage END,
            progress=CASE WHEN ?1 IS NULL THEN 100 ELSE progress END,
            error=CASE WHEN stop=1 OR ?2 THEN NULL ELSE ?1 END,updated=CURRENT_TIMESTAMP WHERE id=?3 AND state='running'",params![error,self.cancelled(),self.id]).safe()?;
        Ok(())
    }
}
