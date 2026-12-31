//! Stage beside the destination. The destination name appears only after sync,
//! and is never replaced, even if another writer creates it during export.
use crate::document::{Document, Format};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU8, Ordering},
};
use tempfile::NamedTempFile;

const WRITING: u8 = 0;
const CANCELLED: u8 = 1;
const PUBLISHING: u8 = 2;

#[derive(Debug, Default)]
pub struct Control(AtomicU8);

impl Control {
    pub fn cancel(&self) -> bool {
        self.0
            .compare_exchange(WRITING, CANCELLED, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }
    pub fn cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire) == CANCELLED
    }
    pub fn begin_publish(&self) -> io::Result<()> {
        self.0
            .compare_exchange(WRITING, PUBLISHING, Ordering::AcqRel, Ordering::Acquire)
            .map(|_| ())
            .map_err(|_| io::Error::other("Экспорт отменён."))
    }
}

pub fn suggested_name(source: &Path, format: Format) -> String {
    let stem = source.file_stem().unwrap_or_default().to_string_lossy();
    let suffix = if format == Format::TimedText {
        "таймкоды"
    } else {
        "экспорт"
    };
    format!("{stem}.{suffix}.{}", format.extension())
}

pub fn save(doc: &Document, format: Format, path: &Path, control: &Control) -> io::Result<PathBuf> {
    save_checked(doc, format, path, control, |_| Ok(()))
}

pub fn destination(path: &Path, format: Format) -> io::Result<PathBuf> {
    let mut dest = path.to_owned();
    if dest.extension().is_none() {
        dest.set_extension(format.extension());
    }
    if !dest
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case(format.extension()))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("Выберите имя с расширением .{}.", format.extension()),
        ));
    }
    Ok(dest)
}

pub fn save_checked(
    doc: &Document,
    format: Format,
    path: &Path,
    control: &Control,
    checkpoint: impl FnOnce([u8; 32]) -> io::Result<()>,
) -> io::Result<PathBuf> {
    let dest = destination(path, format)?;
    store_checked(
        &dest,
        control,
        |out| doc.write(format, out),
        File::sync_all,
        checkpoint,
    )?;
    Ok(dest)
}

struct Cancellable<'a> {
    hasher: &'a mut Sha256,
    file: &'a mut File,
    control: &'a Control,
}

impl Write for Cancellable<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.control.cancelled() {
            return Err(io::Error::other("Экспорт отменён."));
        }
        let n = self.file.write(&bytes[..bytes.len().min(64 * 1024)])?;
        self.hasher.update(&bytes[..n]);
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

#[cfg(test)]
fn store(
    dest: &Path,
    control: &Control,
    render: impl FnOnce(&mut dyn Write) -> io::Result<()>,
    sync: impl FnOnce(&File) -> io::Result<()>,
) -> io::Result<()> {
    store_checked(dest, control, render, sync, |_| Ok(()))
}

fn store_checked(
    dest: &Path,
    control: &Control,
    render: impl FnOnce(&mut dyn Write) -> io::Result<()>,
    sync: impl FnOnce(&File) -> io::Result<()>,
    checkpoint: impl FnOnce([u8; 32]) -> io::Result<()>,
) -> io::Result<()> {
    if control.cancelled() {
        return Err(io::Error::other("Экспорт отменён."));
    }
    let parent = dest
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temp = NamedTempFile::new_in(parent)?;
    let mut hasher = Sha256::new();
    {
        let mut out = BufWriter::with_capacity(
            64 * 1024,
            Cancellable {
                hasher: &mut hasher,
                file: temp.as_file_mut(),
                control,
            },
        );
        render(&mut out)?;
        out.flush()?;
    }
    if control.cancelled() {
        return Err(io::Error::other("Экспорт отменён."));
    }
    sync(temp.as_file())?;
    control.begin_publish()?;
    checkpoint(hasher.finalize().into())?;
    temp.persist_noclobber(dest).map_err(|err| err.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn skip_sync_if_cancelled_after_flush() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.txt");
        let key = Control::default();
        let result = store(
            &path,
            &key,
            |out| {
                out.write_all(b"data")?;
                out.flush()?;
                assert!(key.cancel());
                Ok(())
            },
            |_| panic!("sync after cancellation"),
        );
        assert!(result.is_err());
        assert!(!path.exists());
    }

    #[test]
    fn existing_source_and_new_competitor_survive() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Мой текст.txt");
        fs::write(&path, "исходник").unwrap();
        let doc = Document::parse("замена".into(), Format::Text).unwrap();
        assert!(save(&doc, Format::Text, &path, &Control::default()).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "исходник");
        let other = dir.path().join("результат.txt");
        let err = store(
            &other,
            &Control::default(),
            |w| w.write_all(b"new"),
            |_| fs::write(&other, "чужой файл"),
        )
        .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(&other).unwrap(), "чужой файл");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    #[test]
    fn cancellation_during_write_or_before_commit_cleans_up() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.txt");
        let key = Control::default();
        assert!(
            store(
                &path,
                &key,
                |out| {
                    out.write_all(&vec![1; 80_000])?;
                    assert!(key.cancel());
                    out.write_all(&vec![2; 90_000])
                },
                File::sync_all
            )
            .is_err()
        );
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
        let key = Control::default();
        assert!(
            store(
                &path,
                &key,
                |out| out.write_all(b"complete"),
                |file| {
                    file.sync_all()?;
                    assert!(key.cancel());
                    Ok(())
                }
            )
            .is_err()
        );
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn failed_write_or_sync_never_publishes_and_can_be_retried() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("отчёт.01.txt");
        let disk_full = || io::Error::from(io::ErrorKind::StorageFull);
        let err = store(
            &path,
            &Control::default(),
            |out| {
                out.write_all(&vec![42; 131_072])?;
                Err(disk_full())
            },
            File::sync_all,
        )
        .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::StorageFull);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
        assert!(
            store(
                &path,
                &Control::default(),
                |out| out.write_all(b"x"),
                |_| Err(disk_full())
            )
            .is_err()
        );
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
        let doc = Document::parse("Тест".repeat(20_000), Format::Text).unwrap();
        let token = Control::default();
        save(&doc, Format::Text, &path, &token).unwrap();
        assert!(!token.cancel());
        assert_eq!(fs::read_to_string(path).unwrap(), "Тест".repeat(20_000));
    }

    #[test]
    fn output_extension_and_missing_directory() {
        let dir = tempfile::tempdir().unwrap();
        let doc = Document::parse("abc".into(), Format::Text).unwrap();
        let write = |s: &str| save(&doc, Format::Text, &dir.path().join(s), &Control::default());
        assert!(write("unsafe.json").is_err());
        assert!(write("missing/file.txt").is_err());
        assert_eq!(write("document").unwrap(), dir.path().join("document.txt"));
        assert_eq!(
            suggested_name(Path::new("Лето.en.srt"), Format::TimedText),
            "Лето.en.таймкоды.txt"
        );
    }
}
