//! The copy of the current GUI in the update directory owns the handoff.
//! Neither the destination nor the installer path comes from the command line.
use super::*;
use rusqlite::Connection;
use std::{ffi::OsStr, thread};
const ERR: &str = "Не удалось установить обновление. Проверьте свободное место, закройте MCP и повторите попытку.";
const APPLY: &str = "--opvid-apply";
const HELPER: &str = "update-helper.exe";
const RESULT: &str = "updates.result";
const PENDING: &str = "pending.json";

fn exclusive(dir: &Path, name: &str) -> Result<File> {
    let path = dir.join(name);
    if path.exists() && !store::plain(&path, false) {
        return Err(ERR);
    }
    let f = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(|_| ERR)?;
    f.try_lock().map_err(|_| ERR)?;
    Ok(f)
}
fn idle(dir: &Path) -> Result<[File; 2]> {
    Ok([
        exclusive(dir, "mcp-worker.lock")?,
        exclusive(dir, "mcp-execution.lock")?,
    ])
}
const LIBRARY: &str = "vcruntime140.dll";
fn stage_runtime(base: &Path, folder: &Path) -> Result<()> {
    // The updater must not load the installed runtime while Setup replaces it.
    let file = base.join(LIBRARY);
    if !store::plain(&file, false) {
        return Err(ERR);
    }
    let hash = include_str!("../../../installer/runtime.sha256")
        .lines()
        .filter_map(|l| l.split_once("  "))
        .find(|(_, name)| *name == LIBRARY)
        .ok_or(ERR)?
        .0;
    let temp = tempfile::NamedTempFile::new_in(folder).map_err(|_| IO)?;
    let mut source = File::open(file).map_err(|_| IO)?;
    let size = std::io::copy(&mut source, &mut temp.as_file()).map_err(|_| IO)?;
    temp.as_file().sync_all().map_err(|_| IO)?;
    store::verify(temp.path(), size, hash, &Control::default())?;
    temp.persist(folder.join(LIBRARY)).map_err(|_| IO)?;
    Ok(())
}
fn pending(folder: &Path, dir: &Path) -> Result<Release> {
    let raw = store::read(&folder.join(PENDING))?;
    let last = prior(dir)?.ok_or(CHANGED)?;
    if raw != last {
        return Err(CHANGED);
    }
    let data = validate(&raw, None, KEY)?.data;
    if !runtime::newer(&data.version, BASE[0]) {
        return Err(CHANGED);
    }
    Ok(data)
}
pub(in crate::updates) fn launch(dir: &Path) -> Result<()> {
    let folder = root();
    let base = folder.parent().ok_or(ERR)?;
    let _locked = locked(&folder)?;
    let _idle = idle(dir)?;
    let data = pending(&folder, dir)?;
    let exe = std::env::current_exe().map_err(|_| ERR)?;
    if exe != base.join("opvid2.exe")
        || !store::plain(&base.join("unins000.exe"), false)
        || crate::Profile::directory()? != dir
    {
        return Err(ERR);
    }
    if binary_busy(&base.join("opvid2-mcp.exe")) {
        return Err(ERR);
    }
    stage_runtime(base, &folder)?;
    let helper = folder.join(HELPER);
    let tmp = tempfile::NamedTempFile::new_in(&folder).map_err(|_| IO)?;
    let mut source = File::open(exe).map_err(|_| IO)?;
    std::io::copy(&mut source, &mut tmp.as_file()).map_err(|_| IO)?;
    tmp.as_file().sync_all().map_err(|_| IO)?;
    tmp.persist(&helper).map_err(|_| ERR)?;
    Command::new(&helper)
        .arg(APPLY)
        .arg(data.setup.sha256)
        .current_dir(&folder)
        .spawn()
        .map_err(|_| ERR)?;
    Ok(())
}
pub(in crate::updates) fn previous_error(dir: &Path) -> Option<&'static str> {
    let f = dir.join(RESULT);
    if store::read(&f).is_ok_and(|b| b == b"failed") {
        let _ = fs::remove_file(f);
        Some(ERR)
    } else {
        None
    }
}
fn snapshot(dir: &Path) -> Result<tempfile::TempDir> {
    let original = dir.join("profile.sqlite3");
    if !store::plain(&original, false) {
        return Err(ERR);
    }
    let backup = tempfile::Builder::new()
        .prefix(".opvid-check-")
        .tempdir_in(dir)
        .map_err(|_| ERR)?;
    let db = Connection::open_with_flags(&original, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|_| ERR)?;
    let copy = backup.path().join("profile.sqlite3");
    db.execute("VACUUM INTO ?1", [copy.to_str().ok_or(ERR)?])
        .map_err(|_| ERR)?;
    File::options()
        .write(true)
        .open(copy)
        .and_then(|f| f.sync_all())
        .map_err(|_| ERR)?;
    Ok(backup)
}
fn test_copy(path: &Path) -> bool {
    if !store::plain(path, true) || !store::plain(&path.join("profile.sqlite3"), false) {
        return false;
    }
    Connection::open(path.join("profile.sqlite3"))
        .and_then(|db| {
            let valid: String = db.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
            if valid != "ok" {
                return Err(rusqlite::Error::InvalidQuery);
            }
            crate::Profile::initialize(db, None)
        })
        .is_ok()
}
pub(in crate::updates) fn probe() -> bool {
    let Some(path) = std::env::var_os("OPVID2_PROBE_PROFILE").map(PathBuf::from) else {
        return true;
    };
    path.file_name()
        .and_then(OsStr::to_str)
        .is_some_and(|v| v.starts_with(".opvid-check-"))
        && crate::Profile::directory().is_ok_and(|p| path.parent() == Some(p.as_path()))
        && test_copy(&path)
}
fn wait_for_exit(dir: &Path, base: &Path) -> Result<File> {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(30) {
        if let Ok(lock) = exclusive(dir, "profile.lock")
            && !binary_busy(&base.join("opvid2.exe"))
        {
            return Ok(lock);
        }
        thread::sleep(Duration::from_millis(150))
    }
    Err(ERR)
}
fn binary_busy(path: &Path) -> bool {
    if !path.exists() {
        return false;
    }
    let mut opt = File::options();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opt.share_mode(0);
    }
    opt.write(true).open(path).is_err()
}
fn apply(folder: &Path, dir: &Path, base: &Path) -> Result<()> {
    let _profile = wait_for_exit(dir, base)?;
    let _guard = locked(folder)?;
    let _idle = idle(dir)?;
    let data = pending(folder, dir)?;
    if std::env::args_os()
        .nth(2)
        .is_none_or(|s| s != OsStr::new(&data.setup.sha256))
        || binary_busy(&base.join("opvid2-mcp.exe"))
    {
        return Err(ERR);
    }
    let setup = folder.join("Setup.exe");
    let mut opt = File::options();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opt.share_mode(1);
    }
    let _deny_changes = opt.read(true).open(&setup).map_err(|_| ERR)?;
    store::verify(
        &setup,
        data.setup.size,
        &data.setup.sha256,
        &Control::default(),
    )?;
    let copy = snapshot(dir)?;
    let exit = Command::new(&setup)
        .current_dir(folder)
        .env("OPVID2_PROBE_PROFILE", copy.path())
        .args([
            "/OPVIDUPDATE=1",
            "/VERYSILENT",
            "/SUPPRESSMSGBOXES",
            "/NORESTART",
            "/SP-",
        ])
        .arg(format!("/DIR={}", base.to_str().ok_or(ERR)?))
        .status()
        .map_err(|_| ERR)?;
    if !exit.success() {
        return Err(ERR);
    }
    Ok(())
}
pub(in crate::updates) fn startup(arg: Option<&OsStr>) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Some(folder) = exe.parent() else { return };
    if !folder.ends_with(store::FOLDER) || !exe.ends_with(HELPER) {
        if exe.ends_with("opvid2.exe") && arg != Some(OsStr::new("--opvid-update-probe")) {
            let cache = folder.join(store::FOLDER);
            if store::plain(&cache, true)
                && store::plain(&cache.join(HELPER), false)
                && !cache.join(PENDING).exists()
                && let Ok(_guard) = locked(&cache)
            {
                for name in [HELPER, LIBRARY] {
                    let _ = fs::remove_file(cache.join(name));
                }
            }
        }
        return;
    }
    if arg != Some(OsStr::new(APPLY)) || !enabled() || !store::plain(folder, true) {
        std::process::exit(1)
    }
    let Some(base) = folder.parent() else {
        std::process::exit(1)
    };
    let Ok(dir) = crate::Profile::directory() else {
        std::process::exit(1)
    };
    let result = apply(folder, &dir, base);
    if result.is_err() {
        let _ = store::atomic(&dir, RESULT, b"failed");
    } else {
        for f in ["Setup.exe", PENDING] {
            let _ = fs::remove_file(folder.join(f));
        }
        let _ = fs::remove_file(dir.join(COMPONENT_CHECK));
    }
    let mut child = Command::new(base.join("opvid2.exe"));
    child.current_dir(base);
    if result.is_err() {
        child.arg("--updates");
    }
    let _ = child.spawn();
    std::process::exit(i32::from(result.is_err()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preflight_isolated_database_and_failed_migration() {
        let dir = tempfile::tempdir().unwrap();
        let (p, _, _) = crate::Profile::open(dir.path()).unwrap();
        drop(p);
        let original = dir.path().join("profile.sqlite3");
        let before = fs::read(&original).unwrap();
        let backup = snapshot(dir.path()).unwrap();
        assert!(test_copy(backup.path()));
        let db = Connection::open(backup.path().join("profile.sqlite3")).unwrap();
        db.pragma_update(None, "user_version", 999).unwrap();
        drop(db);
        assert!(!test_copy(backup.path()));
        assert_eq!(before, fs::read(original).unwrap());
    }
    #[test]
    fn busy_worker_prevents_update() {
        let dir = tempfile::tempdir().unwrap();
        let lock = exclusive(dir.path(), "mcp-worker.lock").unwrap();
        assert!(idle(dir.path()).is_err());
        drop(lock);
        assert!(idle(dir.path()).is_ok());
    }
}
