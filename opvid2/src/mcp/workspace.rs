//! Flat, local, user-approved working directories. Keep handles alive during the
//! operation so Windows won't allow replacement between validation and use.
use std::{
    cell::RefCell,
    fs::{self, File},
    path::{Component, Path, PathBuf},
};

const FOLDER: &str = "Выберите локальную рабочую папку без ссылок, отдельно от профиля OPvid.";
const FILE: &str = "Нужен обычный файл в разрешённой папке без ссылок и вложенных путей.";
const EXISTS: &str = "Результат уже существует или недоступен. Укажите новое имя.";

pub struct Workspace {
    root: PathBuf,
    others: Vec<Workspace>,
    guards: RefCell<Vec<File>>,
}

#[cfg(windows)]
fn pin(path: &Path, dir: bool) -> Result<File, &'static str> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::*;
    let mut opts = File::options();
    opts.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS);
    if dir {
        opts.access_mode(FILE_READ_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE);
    } else {
        opts.read(true).share_mode(FILE_SHARE_READ);
    }
    let file = opts.open(path).map_err(|_| FILE)?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is owned and the output buffer is valid for this call.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0
        || info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0) != dir
        || (!dir && info.nNumberOfLinks != 1)
    {
        return Err(FILE);
    }
    Ok(file)
}

#[cfg(unix)]
fn pin(path: &Path, dir: bool) -> Result<File, &'static str> {
    use std::os::unix::fs::MetadataExt;
    let m = fs::symlink_metadata(path).map_err(|_| FILE)?;
    if !(dir && m.is_dir() || !dir && m.is_file() && m.nlink() == 1) {
        return Err(FILE);
    }
    File::open(path).map_err(|_| FILE)
}

impl Workspace {
    pub fn open(path: &Path) -> Result<Self, &'static str> {
        if !path.is_absolute()
            || path.parent().is_none()
            || path.components().any(|c| c == Component::ParentDir)
        {
            return Err(FOLDER);
        }
        #[cfg(windows)]
        {
            use std::path::Prefix;
            use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
            let Some(Component::Prefix(prefix)) = path.components().next() else {
                return Err(FOLDER);
            };
            let (Prefix::Disk(letter) | Prefix::VerbatimDisk(letter)) = prefix.kind() else {
                return Err(FOLDER);
            };
            let drive = [letter as u16, b':' as u16, b'\\' as u16, 0];
            // SAFETY: drive is an absolute, null-terminated wide drive root.
            if !matches!(unsafe { GetDriveTypeW(drive.as_ptr()) }, 2 | 3 | 6) {
                return Err(FOLDER);
            }
        }
        let mut guards = Vec::new();
        let mut part = PathBuf::new();
        for c in path.components() {
            part.push(c);
            if matches!(c, Component::Normal(_)) {
                guards.push(pin(&part, true).map_err(|_| FOLDER)?);
            }
        }
        let root = path.canonicalize().map_err(|_| FOLDER)?;
        if let Ok(profile) =
            crate::profile::Profile::directory().and_then(|p| p.canonicalize().map_err(|_| FOLDER))
            && root.starts_with(profile)
        {
            return Err(FOLDER);
        }
        if root
            == crate::speech::app_dir()
                .canonicalize()
                .map_err(|_| FOLDER)?
        {
            return Err(FOLDER);
        }
        Ok(Self {
            root: path.to_owned(),
            others: Vec::new(),
            guards: RefCell::new(guards),
        })
    }
    pub(crate) fn approved(g: &super::Grants, slot: usize) -> Result<Self, &'static str> {
        if !g.has_folders() {
            return Err(FOLDER);
        }
        let Some(dirs) = &g.studio else {
            return Self::open(g.folder.as_deref().ok_or(FOLDER)?);
        };
        let mut primary = Self::open(&dirs[slot])?;
        for dir in dirs {
            if dir != &primary.root && !primary.others.iter().any(|w| &w.root == dir) {
                primary.others.push(Self::open(dir)?);
            }
        }
        Ok(primary)
    }
    fn all(&self) -> impl Iterator<Item = &Self> {
        std::iter::once(self).chain(self.others.iter())
    }
    pub(super) fn folder_for(&self, path: &Path) -> Result<&Self, &'static str> {
        self.all()
            .find(|w| Some(w.root.as_path()) == path.parent())
            .ok_or(FOLDER)
    }
    fn locate(&self, name: &str) -> Result<&Self, &'static str> {
        Self::validate_name(name)?;
        let mut found = None;
        for w in self.all() {
            if w.root.join(name).try_exists().map_err(|_| FILE)? && found.replace(w).is_some() {
                return Err(
                    "В разных папках OPvid есть файлы с таким именем. Выберите уникальное имя.",
                );
            }
        }
        found.ok_or(FILE)
    }
    pub(super) fn validate_name(name: &str) -> Result<(), &'static str> {
        if name.is_empty()
            || name.len() > 240
            || name.trim() != name
            || name.starts_with('.')
            || name.ends_with('.')
            || name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
            || name.chars().any(char::is_control)
        {
            return Err(FILE);
        }
        let stem = name
            .split('.')
            .next()
            .unwrap_or_default()
            .trim_end()
            .to_ascii_uppercase();
        if matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        ) || ["COM", "LPT"].iter().any(|p| {
            stem.strip_prefix(p).is_some_and(|s| {
                s.chars().count() == 1
                    && s.contains(|c: char| c.is_ascii_digit() || "¹²³".contains(c))
            })
        }) {
            return Err(FILE);
        }
        Ok(())
    }
    fn path(&self, name: &str) -> Result<PathBuf, &'static str> {
        Self::validate_name(name)?;
        Ok(self.root.join(name))
    }
    pub fn input(&self, name: &str) -> Result<PathBuf, &'static str> {
        let path = self.path(name)?;
        if crate::source::Kind::of(&path).is_none() {
            return Err(FILE);
        }
        self.locate(name)?.artifact(name)
    }
    pub(super) fn published(&self, name: &str) -> Result<PathBuf, &'static str> {
        self.locate(name)?.artifact(name)
    }
    pub(super) fn artifact(&self, name: &str) -> Result<PathBuf, &'static str> {
        let path = self.path(name)?;
        let file = pin(&path, false)?;
        if path.canonicalize().map_err(|_| FILE)?.parent()
            != Some(&self.root.canonicalize().map_err(|_| FOLDER)?)
        {
            return Err(FILE);
        }
        self.guards.borrow_mut().push(file);
        Ok(path)
    }
    pub fn output(&self, name: &str) -> Result<PathBuf, &'static str> {
        let path = self.path(name)?;
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(path),
            _ => Err(EXISTS),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn flat_directory_rejects_aliases_links_and_clobbering() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("текст.txt"), "data").unwrap();
        fs::hard_link(root.join("текст.txt"), root.join("alias.txt")).unwrap();
        let ws = Workspace::open(root).unwrap();
        for bad in [
            "../a.txt",
            "C:out.txt",
            "\\\\share\\x",
            "file.txt:ads",
            "nul.txt",
            "COM1.srt",
            "a/b",
            "a\\b",
            "x.",
            " .txt",
            ".hidden",
            "LPT².txt",
        ] {
            assert!(ws.output(bad).is_err(), "{bad}");
        }
        assert!(ws.input("alias.txt").is_err());
        assert!(ws.output("текст.txt").is_err());
        fs::remove_file(root.join("alias.txt")).unwrap();
        assert!(ws.input("текст.txt").is_ok());
        assert!(ws.output("экспорт 1.vtt").is_ok());
    }
}
