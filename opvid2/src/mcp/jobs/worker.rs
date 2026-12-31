//! The subprocess has no stdio handles inherited from the client. Worker
//! ownership is a kernel file lock, never a PID or a timeout heuristic.
use super::*;
use std::{
    fs::File,
    process::{Command, Stdio},
    thread,
};

const WORKER: &str = "mcp-worker.lock";
const ACTIVE: &str = "mcp-execution.lock";
const START: &str = "Не удалось запустить фоновую обработку. Задание сохранено в очереди.";

fn lock(root: &Path, file: &str) -> Result<Option<File>> {
    let f = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join(file))
        .safe()?;
    match f.try_lock() {
        Ok(()) => Ok(Some(f)),
        Err(fs::TryLockError::WouldBlock) => Ok(None),
        Err(_) => Err(DB),
    }
}

pub(super) fn execution(root: &Path) -> Result<File> {
    lock(root, ACTIVE)?.ok_or(BUSY)
}

// A desktop owner can still be working after the dispatcher went away.
// Hold both locks before declaring a job interrupted. Never replay it here.
fn recover(root: &Path, db: &Connection) -> Result<bool> {
    let Some(_active) = lock(root, ACTIVE)? else {
        return Ok(false);
    };
    db.execute(
        "UPDATE tasks SET state=CASE WHEN stop=1 THEN 'cancelled' ELSE 'interrupted' END,
        updated=CURRENT_TIMESTAMP WHERE state='running'",
        [],
    )
    .safe()?;
    Ok(true)
}

pub(super) fn wake(root: &Path, db: &Connection) -> Result<()> {
    let pending: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM tasks WHERE state IN ('running','queued'))",
            [],
            |r| r.get(0),
        )
        .safe()?;
    if !pending {
        return Ok(());
    }
    let Some(guard) = lock(root, WORKER)? else {
        return Ok(());
    };
    if !recover(root, db)? {
        return Ok(());
    }
    let queued: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM tasks WHERE state='queued')",
            [],
            |r| r.get(0),
        )
        .safe()?;
    if !queued {
        return Ok(());
    }
    let mut cmd = Command::new(std::env::current_exe().map_err(|_| START)?);
    cmd.arg("--worker")
        .env("OPVID2_PROFILE_DIR", root)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    }
    // The subprocess must acquire its own non-inherited lock.
    drop(guard);
    let mut child = cmd.spawn().map_err(|_| START)?;
    let _ = thread::Builder::new()
        .name("mcp-reap".into())
        .spawn(move || {
            let _ = child.wait();
        });
    Ok(())
}

// Distinguish a busy desktop (which can legitimately transcribe for hours)
// from an inaccessible or incompatible profile. Never infer a live owner
// from the existence of profile.lock alone.
fn profile_busy(root: &Path) -> bool {
    File::options()
        .read(true)
        .write(true)
        .open(root.join("profile.lock"))
        .is_ok_and(|f| matches!(f.try_lock(), Err(fs::TryLockError::WouldBlock)))
}

fn run(root: &Path, db: &mut Connection) -> Result<()> {
    let Some(guard) = lock(root, WORKER)? else {
        return Ok(());
    };
    if !recover(root, db)? {
        return Ok(());
    }
    loop {
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .safe()?;
        let row = tx
            .query_row(
                &format!("{SELECT} WHERE state='queued' ORDER BY updated,id LIMIT 1"),
                [],
                Row::read,
            )
            .optional()
            .safe()?;
        let Some(mut row) = row else {
            // A concurrent enqueue can only commit after we release the lock.
            drop(guard);
            tx.commit().safe()?;
            return Ok(());
        };
        let id = row.id;
        tx.execute("UPDATE tasks SET state='running',stage='preparing',updated=CURRENT_TIMESTAMP WHERE id=?",[id]).safe()?;
        tx.commit().safe()?;
        row.request.job = Some(id);
        let mut deadline = Instant::now() + Duration::from_secs(60);
        let reason = loop {
            if !row.visible(root) {
                break HIDDEN;
            }
            let stop: bool = db
                .query_row("SELECT stop FROM tasks WHERE id=?", [id], |r| r.get(0))
                .safe()?;
            if stop {
                break CANCEL;
            }
            match operations::dispatch(root, &row.request) {
                // BUSY is returned before the owner accepts any work. Never
                // repeat a request after a lost or ambiguous completion.
                Err(e) if e == operations::BUSY => {
                    if Instant::now() >= deadline {
                        if !profile_busy(root) {
                            break operations::BUSY;
                        }
                        deadline = Instant::now() + Duration::from_secs(60);
                    }
                    thread::sleep(Duration::from_millis(250));
                }
                _ => {
                    break "Связь с владельцем профиля прервалась. Проверьте результаты перед продолжением.";
                }
            }
        };
        // Tracker::finish normally committed the terminal state at the owner,
        // even if our IPC reply was lost. Don't touch a resubmitted ticket.
        if let Some(_idle) = lock(root, ACTIVE)? {
            db.execute(
                "UPDATE tasks SET state=CASE WHEN stop=1 THEN 'cancelled' ELSE 'interrupted' END,
                error=CASE WHEN stop=1 THEN NULL ELSE ? END,updated=CURRENT_TIMESTAMP WHERE id=? AND state='running'",
                params![reason, id],
            )
            .safe()?;
        }
    }
}

pub fn worker() -> io::Result<()> {
    let root = Profile::directory().map_err(io::Error::other)?;
    if !root.join("mcp-jobs.sqlite3").is_file() {
        return Ok(());
    }
    let mut db = database(&root).map_err(io::Error::other)?;
    run(&root, &mut db).map_err(io::Error::other)
}
