//! A durable MCP job wraps one or more IDs in the owner's media queue.
//! This mailbox is separate from profile.sqlite3: a status reader never
//! acquires the queue or performs recovery of another process's media jobs.
mod schema;
mod tracker;
mod worker;
pub(super) use schema::{extend, is_control, long};
pub(super) use tracker::Tracker;
pub use worker::worker;

use super::{
    Grants, Spec, Workspace,
    operations::{self, Request},
};
use crate::profile::Profile;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read},
    path::Path,
    time::{Duration, Instant},
};

const DB: &str = "Не удалось открыть или записать журнал заданий MCP.";
const HIDDEN: &str = "Задание недоступно в текущем профиле или права изменились.";
const INVALID: &str = "Проверьте параметры управления заданием.";
const MISSING: &str = "Результат отсутствует, изменён или недоступен.";
const BUSY: &str = "Работа ещё выполняется.";
const CANCEL: &str = "Операция остановлена.";
type Result<T> = std::result::Result<T, &'static str>;

trait Safe<T> {
    fn safe(self) -> Result<T>;
}
impl<T, E> Safe<T> for std::result::Result<T, E> {
    fn safe(self) -> Result<T> {
        self.map_err(|_| DB)
    }
}

fn database(root: &Path) -> Result<Connection> {
    let path = root.join("mcp-jobs.sqlite3");
    if fs::symlink_metadata(&path).is_ok_and(|m| !m.is_file()) {
        return Err(DB);
    }
    let db = Connection::open(path).safe()?;
    db.busy_timeout(Duration::from_secs(3)).safe()?;
    db.execute_batch(
        "
        PRAGMA trusted_schema=OFF;
        CREATE TABLE IF NOT EXISTS tasks (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            idem BLOB UNIQUE,
            request TEXT NOT NULL,
            state TEXT NOT NULL DEFAULT 'queued',
            stage TEXT NOT NULL DEFAULT 'queued',
            progress INTEGER NOT NULL DEFAULT 0,
            stop INTEGER NOT NULL DEFAULT 0,
            checkpoint INTEGER,
            binding BLOB,
            error TEXT,
            created TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            updated TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
        );
        CREATE INDEX IF NOT EXISTS runnable ON tasks(state,id);
        CREATE TABLE IF NOT EXISTS cloud_pins (
            job INTEGER PRIMARY KEY,
            destination BLOB NOT NULL
        );
        CREATE TABLE IF NOT EXISTS artifacts (
            job INTEGER NOT NULL, engine INTEGER NOT NULL,
            name TEXT NOT NULL, bytes INTEGER NOT NULL, sha256 TEXT NOT NULL,
            PRIMARY KEY(job,engine)
        );",
    )
    .safe()?;
    Ok(db)
}

pub fn can_read_results() -> bool {
    Profile::directory()
        .and_then(|root| operations::policy(&root))
        .is_ok_and(|(g, _)| g.read_results)
}
pub fn enabled() -> bool {
    Profile::directory()
        .and_then(|root| operations::policy(&root))
        .is_ok_and(|(g, _)| schema::available(&g))
}

struct Row {
    id: i64,
    request: Request,
    state: String,
    stage: String,
    progress: i64,
    stop: bool,
    error: Option<String>,
    created: String,
    updated: String,
    checkpoint: Option<i64>,
}
const SELECT: &str =
    "SELECT id,request,state,stage,progress,stop,error,created,updated,checkpoint FROM tasks";
impl Row {
    fn read(r: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        let request = serde_json::from_str(&r.get::<_, String>(1)?)
            .map_err(|_| rusqlite::Error::InvalidQuery)?;
        Ok(Self {
            id: r.get(0)?,
            request,
            state: r.get(2)?,
            stage: r.get(3)?,
            progress: r.get(4)?,
            stop: r.get(5)?,
            error: r.get(6)?,
            created: r.get(7)?,
            updated: r.get(8)?,
            checkpoint: r.get(9)?,
        })
    }
    fn load(db: &Connection, id: i64) -> Result<Self> {
        db.query_row(&format!("{SELECT} WHERE id=?"), [id], Self::read)
            .optional()
            .safe()?
            .ok_or(HIDDEN)
    }
    fn visible(&self, root: &Path) -> bool {
        long(&self.request.name) && self.request.validate(root).is_ok()
    }
    fn active(&self) -> bool {
        matches!(self.state.as_str(), "queued" | "running")
    }
    fn resumable(&self) -> bool {
        matches!(self.state.as_str(), "failed" | "cancelled" | "interrupted")
            && !(self.request.args["cloud"] == true && self.checkpoint.is_some())
    }
    fn status(&self) -> Value {
        let mut value = json!({"job_id":self.id,"operation":self.request.name,"status":self.state,
            "stage":self.stage,"progress":self.progress,"cancel_requested":self.stop&&self.active(),
            "resumable":self.resumable(),"created":self.created,"updated":self.updated});
        if let Some(e) = &self.error {
            value["error"] = json!(e)
        }
        value
    }
}

fn artifacts(db: &Connection, id: i64) -> Result<Vec<Value>> {
    let mut stmt = db
        .prepare("SELECT name,bytes,sha256 FROM artifacts WHERE job=? ORDER BY engine")
        .safe()?;
    let mut rows = stmt.query([id]).safe()?;
    let mut files = vec![];
    while let Some(row) = rows.next().safe()? {
        let name: String = row.get(0).safe()?;
        Workspace::validate_name(&name)?;
        let bytes: i64 = row.get(1).safe()?;
        let sha256: String = row.get(2).safe()?;
        let kind = name.rsplit_once('.').ok_or(MISSING)?.1.to_ascii_lowercase();
        files.push(
            json!({"uri":format!("opvid://jobs/{id}/artifacts/{}",files.len()),
            "kind":kind,"name":name,"bytes":bytes,"sha256":sha256}),
        );
    }
    Ok(files)
}

/// Read at most 4 MiB for verification, then return a bounded UTF-8 prefix.
/// Only a committed document from this job can be read, never an input file.
pub fn excerpt(id: i64, index: usize) -> std::result::Result<String, String> {
    let root = Profile::directory()?;
    let (g, _) = operations::policy(&root)?;
    if !g.read_results {
        return Err(HIDDEN.into());
    }
    let ws = Workspace::approved(&g, 0)?;
    let db = database(&root)?;
    let row = Row::load(&db, id)?;
    if !row.visible(&root) {
        return Err(HIDDEN.into());
    }
    let list = artifacts(&db, id)?;
    let file = list.get(index).ok_or(MISSING)?;
    if !matches!(file["kind"].as_str(), Some("txt" | "srt" | "vtt")) {
        return Err(MISSING.into());
    }
    let path = ws.published(file["name"].as_str().ok_or(MISSING)?)?;
    const MAX: u64 = 4 * 1024 * 1024;
    let mut bytes = vec![];
    fs::File::open(path)
        .and_then(|f| f.take(MAX + 1).read_to_end(&mut bytes))
        .map_err(|_| MISSING)?;
    if bytes.len() as u64 > MAX
        || file["bytes"] != bytes.len()
        || file["sha256"] != format!("{:x}", Sha256::digest(&bytes))
    {
        return Err(MISSING.into());
    }
    let mut text = String::from_utf8(bytes).map_err(|_| MISSING)?;
    text.truncate(text.floor_char_boundary(32 * 1024));
    if !row.visible(&root) {
        return Err(HIDDEN.into());
    }
    if !can_read_results() {
        return Err(HIDDEN.into());
    }
    Ok(text)
}

fn destination(prefs: &crate::profile::Preferences) -> [u8; 32] {
    let c = prefs.translator();
    Sha256::digest(
        json!([c.provider.tag(), c.model, c.style, c.shared, c.effort.key()]).to_string(),
    )
    .into()
}

pub(super) fn submit(
    root: &Path,
    mut req: Request,
    key: Option<&str>,
) -> std::result::Result<Value, String> {
    if let Some(key) = key
        && (key.trim().is_empty() || key.chars().any(char::is_control))
    {
        return Err(INVALID.into());
    }
    for field in ["input", "output"] {
        if let Some(name) = req.args[field].as_str() {
            Workspace::validate_name(name)?
        }
    }
    if let Some(url) = req.args["url"].as_str() {
        req.args["url"] = json!(super::media::canonical_url(url)?);
    }
    let key = key.map(|s| Sha256::digest(s.as_bytes()).to_vec());
    let payload = serde_json::to_string(&req).safe()?;
    let mut db = database(root)?;
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .safe()?;
    let existing = tx
        .query_row("SELECT id,request FROM tasks WHERE idem=?", [&key], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        })
        .optional()
        .safe()?;
    let id = if let Some((id, saved)) = existing {
        if payload != saved {
            return Err("Ключ уже связан с другими параметрами или разрешениями.".into());
        }
        id
    } else {
        let pending: i64 = tx
            .query_row("SELECT count(*) FROM tasks WHERE state='queued'", [], |r| {
                r.get(0)
            })
            .safe()?;
        if pending >= 100 {
            return Err("Очередь MCP заполнена.".into());
        }
        tx.execute(
            "INSERT INTO tasks(idem,request) VALUES (?,?)",
            params![key, payload],
        )
        .safe()?;
        let id = tx.last_insert_rowid();
        // Bind only a new job. An idempotent retry still returns the original
        // record even if the account or model has since changed.
        if req.args["cloud"] == true {
            let prefs = Profile::saved_preferences(root)
                .map_err(|_| "Сначала сохраните настройки облачного перевода в OPvid.")?;
            tx.execute(
                "INSERT INTO cloud_pins(job,destination) VALUES (?,?)",
                params![id, destination(&prefs).as_slice()],
            )
            .safe()?;
        }
        id
    };
    let row = Row::load(&tx, id)?;
    tx.commit().safe()?;
    if row.active() {
        worker::wake(root, &db)?;
        return Ok(Row::load(&db, id)?.status());
    }
    Ok(row.status())
}

pub fn control(name: &str, args: &Value) -> std::result::Result<Value, String> {
    handle(name, args, |_| true)
}
pub(super) fn handle(
    name: &str,
    args: &Value,
    mut progress: impl FnMut(u64) -> bool,
) -> std::result::Result<Value, String> {
    let root = Profile::directory()?;
    let (g, _) = operations::policy(&root)?;
    let spec = operations::specs(&g)
        .into_iter()
        .find(|s| s.name == name && is_control(name))
        .ok_or(HIDDEN)?;
    if !operations::accepts(&spec.input, args) {
        return Err(INVALID.into());
    }
    let mut db = database(&root)?;
    if !matches!(name, "list_artifacts" | "cancel_job") {
        worker::wake(&root, &db)?;
    }
    if name == "list_jobs" {
        let before = args["before_id"].as_i64().unwrap_or(i64::MAX);
        let limit = args["limit"].as_u64().unwrap_or(50) as usize;
        let mut stmt = db
            .prepare(&format!("{SELECT} WHERE id < ? ORDER BY id DESC"))
            .safe()?;
        let mut jobs = vec![];
        let (_, policy) = operations::policy(&root)?;
        for row in stmt.query_map([before], Row::read).safe()? {
            let row = row.safe()?;
            if row.request.policy == policy && long(&row.request.name) {
                jobs.push(row.status());
            }
            if jobs.len() >= limit {
                break;
            }
        }
        return Ok(json!({"jobs":jobs}));
    }
    let id = args["job_id"].as_i64().ok_or(INVALID)?;
    let mut row = Row::load(&db, id)?;
    if !row.visible(&root) {
        return Err(HIDDEN.into());
    }
    match name {
        "list_artifacts" => return Ok(json!({"job_id":id,"artifacts":artifacts(&db,id)?})),
        "wait_job" => {
            let deadline =
                Instant::now() + Duration::from_millis(args["timeout_ms"].as_u64().unwrap_or(2000));
            loop {
                if !row.visible(&root) {
                    return Err(HIDDEN.into());
                }
                if !progress(row.progress as u64) || !row.active() || Instant::now() >= deadline {
                    break;
                }
                std::thread::sleep(
                    Duration::from_millis(100)
                        .min(deadline.saturating_duration_since(Instant::now())),
                );
                row = Row::load(&db, id)?;
            }
        }
        "cancel_job" => {
            db.execute("UPDATE tasks SET stop=1,state=CASE WHEN state='queued' THEN 'cancelled' ELSE state END,
                updated=CURRENT_TIMESTAMP WHERE id=? AND state IN ('running','queued')",[id]).safe()?;
            row = Row::load(&db, id)?;
        }
        "resume_job" => {
            let tx = db
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .safe()?;
            let saved = Row::load(&tx, id)?;
            if !saved.resumable() {
                return Err("Продолжение недоступно. Завершённые и начатые облачные операции повторно не запускаются.".into());
            }
            tx.execute("UPDATE tasks SET state='queued',stage='queued',progress=0,stop=0,error=NULL,updated=CURRENT_TIMESTAMP WHERE id=?",[id]).safe()?;
            row = Row::load(&tx, id)?;
            tx.commit().safe()?;
            worker::wake(&root, &db)?;
        }
        "job_status" => {}
        _ => return Err(INVALID.into()),
    }
    Ok(row.status())
}

#[cfg(all(windows, feature = "desktop"))]
pub(super) fn observe(root: &Path, id: i64, cancel: bool) -> Result<(String, u8, bool)> {
    let db = database(root)?;
    if cancel {
        db.execute(
            "UPDATE tasks SET stop=1,updated=CURRENT_TIMESTAMP WHERE id=? AND state='running'",
            [id],
        )
        .safe()?;
    }
    let row = Row::load(&db, id)?;
    Ok((row.stage, row.progress as u8, row.stop))
}
