//! The desktop and MCP must resolve the same profile before reading any settings.
//! The unnumbered "OPvid Studio" folder belongs to the original application.
use super::DB_ERROR;
use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};

const CURRENT: &str = "OPvid Studio 2";
const LEGACY: &str = "OPvid2Beta";
const MIGRATION: &str = "Не удалось перенести профиль. Закройте прежнюю версию OPvid и сервер MCP, проверьте доступ к папке и повторите запуск.";

pub(super) fn resolve(
    custom: Option<PathBuf>,
    local: Option<PathBuf>,
) -> Result<PathBuf, &'static str> {
    // Explicit portable profiles and test sandboxes never touch the Windows profile.
    if let Some(path) = custom {
        return path.is_absolute().then_some(path).ok_or(DB_ERROR);
    }
    let base = local.filter(|d| d.is_absolute()).ok_or(DB_ERROR)?;
    let current = base.join(CURRENT);
    if directory(&current)? {
        return Ok(current);
    }
    let legacy = base.join(LEGACY);
    if directory(&legacy)? && migrate(&legacy, &current).is_err() {
        // A concurrent first launch may have completed the same atomic rename.
        if !directory(&current)? || directory(&legacy)? {
            return Err(MIGRATION);
        }
    }
    Ok(current)
}

fn plain(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const REPARSE_POINT: u32 = 0x400;
        meta.file_attributes() & REPARSE_POINT == 0
    }
    #[cfg(not(windows))]
    {
        !meta.is_symlink()
    }
}

fn directory(path: &Path) -> Result<bool, &'static str> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() && plain(&meta) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        _ => Err(DB_ERROR),
    }
}

fn migrate(old: &Path, new: &Path) -> io::Result<()> {
    for name in ["profile.lock", "mcp-worker.lock", "mcp-execution.lock"] {
        let path = old.join(name);
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Ok(m) if plain(&m) && m.is_file() => {}
            _ => return Err(io::ErrorKind::PermissionDenied.into()),
        }
        let file = File::options().read(true).write(true).open(path)?;
        file.try_lock().map_err(io::Error::from)?;
        // Windows refuses a directory rename with open child handles.
        // Close our probe before the rename. A newly opened DB will block it.
    }
    // Keep SQLite sidecars, DPAPI blobs, queue and unknown files together.
    // Never copy individual files, replace an existing profile or fall back
    // to creating an empty database after a failed move.
    if new.try_exists()? {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    fs::rename(old, new)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::Profile;

    fn default_in(root: &Path) -> Result<PathBuf, &'static str> {
        resolve(None, Some(root.to_owned()))
    }

    #[test]
    fn migration_moves_a_whole_profile_only_once() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path();
        let legacy = base.join(LEGACY);
        let current = base.join(CURRENT);
        let original = base.join("OPvid Studio");
        fs::create_dir(&original).unwrap();
        fs::write(original.join("opvid.exe"), b"v1").unwrap();
        assert_eq!(default_in(base).unwrap(), current);
        assert!(!current.exists());
        let (db, mut prefs, _) = Profile::open(&legacy).unwrap();
        prefs.target = "Японский";
        db.apply(&prefs).unwrap();
        drop(db);
        let files = [
            "ui-language",
            "mcp.json",
            "mcp-jobs.sqlite3-wal",
            "unknown.txt",
        ];
        for file in files {
            fs::write(legacy.join(file), file).unwrap();
        }
        #[cfg(windows)]
        crate::vault::instruction::save(&legacy, "local test instruction").unwrap();
        assert_eq!(default_in(base).unwrap(), current);
        assert!(!legacy.exists());
        assert_eq!(default_in(base).unwrap(), current);
        assert_eq!(Profile::open(&current).unwrap().1.target, "Японский");
        for file in files {
            assert_eq!(fs::read_to_string(current.join(file)).unwrap(), file);
        }
        #[cfg(windows)]
        assert_eq!(
            crate::vault::instruction::load(&current)
                .unwrap()
                .unwrap()
                .0
                .expose(),
            "local test instruction"
        );
        assert_eq!(fs::read(original.join("opvid.exe")).unwrap(), b"v1");
    }

    #[test]
    fn explicit_profile_and_existing_destination_are_never_merged() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path();
        let legacy = base.join(LEGACY);
        let current = base.join(CURRENT);
        fs::create_dir(&legacy).unwrap();
        fs::write(legacy.join("ui-language"), "ru").unwrap();
        assert_eq!(resolve(Some(legacy.clone()), None).unwrap(), legacy);
        assert!(resolve(Some("relative".into()), Some(base.to_owned())).is_err());
        assert!(!current.exists());
        fs::write(&current, "unrelated").unwrap();
        assert!(default_in(base).is_err());
        fs::remove_file(&current).unwrap();
        fs::create_dir(&current).unwrap();
        fs::write(current.join("ui-language"), "en").unwrap();
        assert_eq!(default_in(base).unwrap(), current);
        assert_eq!(
            fs::read_to_string(current.join("ui-language")).unwrap(),
            "en"
        );
        assert_eq!(
            fs::read_to_string(legacy.join("ui-language")).unwrap(),
            "ru"
        );
    }

    #[test]
    fn busy_legacy_never_opens_a_blank_profile() {
        for name in ["profile.lock", "mcp-worker.lock", "mcp-execution.lock"] {
            let tmp = tempfile::tempdir().unwrap();
            let base = tmp.path();
            let old = base.join(LEGACY);
            fs::create_dir(&old).unwrap();
            let file = File::create(old.join(name)).unwrap();
            file.try_lock().unwrap();
            assert_eq!(default_in(base), Err(MIGRATION));
            assert!(old.is_dir());
            assert!(!base.join(CURRENT).exists());
            drop(file);
            assert_eq!(default_in(base).unwrap(), base.join(CURRENT));
        }
    }
}
