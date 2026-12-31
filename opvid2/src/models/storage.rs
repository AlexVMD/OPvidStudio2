//! Only built-in, pinned filenames are managed. No arbitrary user directory or archive path.
use super::{
    Id, Operation, Phase, Progress,
    catalog::{Asset, FileSpec},
    engines, transfer,
};
use opvid2::export::Control;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{ErrorKind, Read, Seek, Write},
    path::{Path, PathBuf},
};

type Result<T> = std::result::Result<T, &'static str>;
const DISK: &str = "Проверьте свободное место и права на папку моделей.";
const BUSY: &str = "Файлы заняты. Закройте другие операции с этой моделью.";
const INVALID: &str =
    "Размер или SHA-256 не совпадает. Удалите повреждённые файлы и установите модель заново.";
const LINK: &str = "Ссылка или неподходящий тип файла. Изменения запрещены.";
const SPACE: &str = "Недостаточно места для загрузки и установки.";
const STOP: &str = "Операция остановлена. Загруженные данные сохранены.";
const ZIP: &str = "Архив не соответствует списку компонентов.";
const BRIDGE: &str = "Не найден адаптер Argos. Переустановите OPvid.";
const MISSING: &str = "Модель установлена не полностью.";
const BUFFER: usize = 1024 * 1024;

#[derive(Default, Debug, Clone, Copy)]
pub struct Info {
    pub complete: bool,
    pub present: bool,
    pub invalid: bool,
    pub failed: bool,
    pub bytes: u64,
    pub remaining: u64,
    pub engine_remaining: u64,
    pub need: u64,
    pub total: u64,
    // Bytes read across all install phases, including checks and extraction.
    work: u64,
}

pub fn folder(id: Id) -> Result<PathBuf> {
    let base = crate::speech::app_dir();
    Ok(match id {
        Id::Small
        | Id::Base
        | Id::SmallQ5
        | Id::Tiny
        | Id::Medium
        | Id::LargeV3
        | Id::LargeV3Q5
        | Id::LargeV3Turbo
        | Id::LargeV3TurboQ5
        | Id::TinyAsr
        | Id::TinyLatin
        | Id::TinyFrDe
        | Id::TinyPl
        | Id::TinyTr
        | Id::TinyJa
        | Id::Silero => {
            if std::env::var_os("OPVID2_SPEECH_DIR").is_some_and(|v| Path::new(&v).is_absolute()) {
                return Err("Внешняя папка OPVID2_SPEECH_DIR. Управление вручную.");
            }
            base.join("speech/models")
        }
        Id::E4b | Id::MoE => base.join("tools/gemma/models"),
        Id::Argos => base.join("tools/argos"),
        Id::Nllb if cfg!(debug_assertions) => base.parent().ok_or(DISK)?.join("qa11/nllb"),
        Id::Nllb => return Err("Только для исследовательской сборки."),
    })
}

#[cfg(windows)]
fn wide(p: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    p.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}
#[cfg(windows)]
fn free(path: &Path) -> Option<u64> {
    let mut bytes = 0;
    // SAFETY: the input is a terminated Windows path and the output lives through this call.
    unsafe {
        (windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
            wide(path).as_ptr(),
            &mut bytes,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        ) != 0)
            .then_some(bytes)
    }
}
#[cfg(not(windows))]
fn free(_: &Path) -> Option<u64> {
    None
}
pub fn available() -> Option<u64> {
    free(&crate::speech::app_dir())
}

fn redirected(m: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        m.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    m.is_symlink()
}
fn metadata(path: &Path) -> Result<Option<fs::Metadata>> {
    match path.symlink_metadata() {
        Ok(m) if redirected(&m) => Err(LINK),
        Ok(m) => Ok(Some(m)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(_) => Err(DISK),
    }
}
fn directory(path: &Path, create: bool) -> Result<()> {
    if !path.is_absolute() {
        return Err(LINK);
    }
    for dir in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        match metadata(dir)? {
            Some(m) if !m.is_dir() => return Err(LINK),
            Some(_) => {}
            None if !create => return Ok(()),
            None => fs::create_dir(dir).map_err(|_| DISK)?,
        }
    }
    Ok(())
}
fn length(path: &Path) -> Result<Option<u64>> {
    let Some(m) = metadata(path)? else {
        return Ok(None);
    };
    if !m.is_file() {
        return Err(LINK);
    }
    Ok(Some(m.len()))
}

fn outputs(a: &Asset) -> &[FileSpec] {
    if a.members.is_empty() {
        std::slice::from_ref(&a.file)
    } else {
        a.members
    }
}
fn part(root: &Path, a: &Asset) -> PathBuf {
    root.join(format!("{}.part", a.file.path))
}

fn marker(root: &Path, spec: &FileSpec) -> PathBuf {
    root.join(format!("{}.opvid-invalid", spec.path))
}
fn clear_marker(path: &Path) -> Result<()> {
    if length(path)? == Some(0) {
        fs::remove_file(path).map_err(|_| DISK)?;
    }
    Ok(())
}
pub fn inspect_model(id: Id, root: &Path) -> Result<Info> {
    let mut info = inspect(root, id.assets())?;
    if let Some(runtime) = engines::runtime(id, root) {
        let engine = inspect(&runtime.root, runtime.archives)?;
        if id == Id::Argos && length(&root.join("ct2-bridge.exe"))?.is_none() {
            return Err(BRIDGE);
        }
        info.complete &= engine.complete;
        // Installing one Gemma must not make the other appear paused or removable.
        if runtime.shared_with.is_none() {
            info.present |= engine.present;
        }
        if info.present {
            info.invalid |= engine.invalid;
            info.failed |= engine.failed;
        }
        // The confirmation dialog describes how much space removal actually
        // frees. A runtime used by a sibling stays on disk.
        let shared = match runtime.shared_with {
            Some(other) => inspect(root, other.assets())?.present,
            None => false,
        };
        if !shared {
            info.total += engine.total;
            info.bytes += engine.bytes;
        }
        info.remaining += engine.remaining;
        info.engine_remaining = engine.remaining;
        info.need += engine.need;
        info.work += engine.work;
    }
    Ok(info)
}

pub fn inspect(root: &Path, assets: &[Asset]) -> Result<Info> {
    directory(root, false)?;
    let mut info = Info {
        complete: true,
        ..Info::default()
    };
    for a in assets {
        let mut missing = 0;
        for spec in outputs(a) {
            let path = root.join(spec.path);
            if !a.members.is_empty() {
                directory(path.parent().ok_or(LINK)?, false)?;
            }
            info.total += spec.size;
            if let Some(n) = length(&path)? {
                info.bytes += n;
                info.present = true;
                info.invalid |= n != spec.size;
                info.failed |= length(&marker(root, spec))?.is_some();
            } else {
                missing += spec.size;
                info.complete = false;
            }
        }
        let partial = length(&part(root, a))?;
        let n = partial.unwrap_or(0);
        info.present |= partial.is_some();
        info.bytes += n;
        info.invalid |= n > a.file.size;
        if missing > 0 {
            let left = a.file.size.saturating_sub(n);
            info.remaining += left;
            info.need += left + if a.members.is_empty() { 0 } else { missing };
            // The archive is checked once before its members are extracted.
            // A direct file is checked as the output, accounted for below.
            info.work += a.file.size * if a.members.is_empty() { 1 } else { 2 };
        }
    }
    info.work += info.total;
    info.complete &= !info.invalid && !info.failed;
    Ok(info)
}

fn check(token: &Control) -> Result<()> {
    if token.cancelled() { Err(STOP) } else { Ok(()) }
}

fn digest(
    input: &mut impl Read,
    mut output: impl Write,
    spec: &FileSpec,
    token: &Control,
    phase: Phase,
    notify: &mut impl FnMut(Progress),
) -> Result<()> {
    let mut h = Sha256::new();
    let mut buffer = vec![0; BUFFER];
    let mut done = 0;
    loop {
        check(token)?;
        let n = input.read(&mut buffer).map_err(|_| DISK)?;
        if n == 0 {
            break;
        }
        done += n as u64;
        if done > spec.size {
            return Err(INVALID);
        }
        h.update(&buffer[..n]);
        output.write_all(&buffer[..n]).map_err(|_| DISK)?;
        notify(Progress {
            file: spec.path,
            phase,
            done,
            total: spec.size,
        });
    }
    if done != spec.size || format!("{:x}", h.finalize()) != spec.sha {
        return Err(INVALID);
    }
    Ok(())
}
fn verify(
    root: &Path,
    spec: &FileSpec,
    token: &Control,
    notify: &mut impl FnMut(Progress),
) -> Result<()> {
    let mut file = File::open(root.join(spec.path)).map_err(|_| MISSING)?;
    let result = digest(
        &mut file,
        std::io::sink(),
        spec,
        token,
        Phase::Verify,
        notify,
    );
    // Record a failed check without rewriting the user's installed file. A
    // later successful check or explicit removal clears this marker.
    let path = marker(root, spec);
    match result {
        Err(INVALID) => {
            if length(&path)?.is_none() {
                File::create_new(path).map_err(|_| DISK)?;
            }
        }
        Ok(()) => clear_marker(&path)?,
        _ => {}
    }
    result
}

fn unpack(
    root: &Path,
    file: &mut File,
    a: &Asset,
    token: &Control,
    notify: &mut impl FnMut(Progress),
) -> Result<()> {
    let mut zip = zip::ZipArchive::new(file).map_err(|_| ZIP)?;
    for spec in a.members {
        check(token)?;
        let path = root.join(spec.path);
        if length(&path)?.is_some() {
            continue;
        }
        // Wheel members live in the package directory. Never derive the
        // destination path from the archive or extract the rest of the wheel.
        let mut entry = if a.file.path == engines::WHEEL {
            zip.by_name(&format!("ctranslate2/{}", spec.path))
        } else {
            zip.by_name(spec.path)
        }
        .map_err(|_| ZIP)?;
        if !entry.is_file() || entry.size() != spec.size {
            return Err(ZIP);
        }
        let dir = path.parent().ok_or(LINK)?;
        directory(dir, true)?;
        let mut temp = tempfile::NamedTempFile::new_in(dir).map_err(|_| DISK)?;
        digest(&mut entry, &mut temp, spec, token, Phase::Extract, notify)?;
        temp.as_file().sync_all().map_err(|_| DISK)?;
        check(token)?;
        temp.persist_noclobber(&path).map_err(|_| DISK)?;
        clear_marker(&marker(root, spec))?;
    }
    Ok(())
}

#[cfg(windows)]
fn publish(from: &Path, to: &Path) -> Result<()> {
    // SAFETY: both paths are terminated. Unlike rename, MoveFileW never replaces another file.
    unsafe {
        if windows_sys::Win32::Storage::FileSystem::MoveFileW(
            wide(from).as_ptr(),
            wide(to).as_ptr(),
        ) == 0
        {
            return Err(DISK);
        }
    }
    Ok(())
}
#[cfg(not(windows))]
fn publish(from: &Path, to: &Path) -> Result<()> {
    fs::hard_link(from, to)
        .and_then(|_| fs::remove_file(from))
        .map_err(|_| DISK)
}
fn partial_file(path: &Path) -> Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(true);
    if length(path)?.is_none() {
        options.create_new(true);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(0);
    }
    let file = options.open(path).map_err(|_| DISK)?;
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::*;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: file owns this handle; info is writable for this call.
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0
            || info.nNumberOfLinks != 1
        {
            return Err(LINK);
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if file.metadata().map_err(|_| DISK)?.nlink() != 1 {
            return Err(LINK);
        }
    }
    Ok(file)
}

fn install(
    root: &Path,
    a: &Asset,
    token: &Control,
    notify: &mut impl FnMut(Progress),
) -> Result<()> {
    let mut missing = false;
    for spec in outputs(a) {
        if length(&root.join(spec.path))?.is_some() {
            verify(root, spec, token, notify)?;
        } else {
            missing = true;
        }
    }
    if !missing {
        return Ok(());
    }
    let path = part(root, a);
    let mut file = partial_file(&path)?;
    let total = a.file.size;
    let mut progress = |done| {
        notify(Progress {
            file: a.file.path,
            phase: Phase::Download,
            done,
            total,
        })
    };
    transfer::download(a.url, &mut file, total, token, &mut progress)?;
    file.sync_all().map_err(|_| DISK)?;
    file.rewind().map_err(|_| DISK)?;
    digest(
        &mut file,
        std::io::sink(),
        &a.file,
        token,
        Phase::Verify,
        notify,
    )?;
    check(token)?;
    if a.members.is_empty() {
        drop(file);
        publish(&path, &root.join(a.file.path))?;
        clear_marker(&marker(root, &a.file))?;
    } else {
        unpack(root, &mut file, a, token, notify)?;
        drop(file);
        fs::remove_file(path).map_err(|_| DISK)?;
    }
    Ok(())
}

#[cfg(test)]
pub fn run(
    root: &Path,
    assets: &[Asset],
    op: Operation,
    token: &Control,
    notify: &mut impl FnMut(Progress),
) -> Result<()> {
    run_bundle(root, assets, None, op, token, notify)
}

pub fn run_model(
    id: Id,
    root: &Path,
    assets: &[Asset],
    op: Operation,
    token: &Control,
    notify: &mut impl FnMut(Progress),
) -> Result<()> {
    run_bundle(root, assets, Some(id), op, token, notify)
}

fn run_bundle(
    root: &Path,
    assets: &[Asset],
    id: Option<Id>,
    op: Operation,
    token: &Control,
    notify: &mut impl FnMut(Progress),
) -> Result<()> {
    check(token)?;
    let runtime = id.and_then(|model| engines::runtime(model, root));
    directory(root, op == Operation::Install)?;
    if op != Operation::Remove
        && id == Some(Id::Argos)
        && runtime.is_some()
        && length(&root.join("ct2-bridge.exe"))?.is_none()
    {
        return Err(BRIDGE);
    }
    if !root.is_dir() {
        return Err(MISSING);
    }
    let lock_path = root.join(".opvid-models.lock");
    length(&lock_path)?;
    let lock = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .map_err(|_| DISK)?;
    lock.try_lock().map_err(|_| BUSY)?;
    // Gemma variants share the same model directory lock. Check for another
    // model only after locking, including paused downloads of that model.
    let mut info = inspect(root, assets)?;
    if let Some(engine) = &runtime {
        let extra = inspect(&engine.root, engine.archives)?;
        info.invalid |= extra.invalid;
        info.need += extra.need;
        info.work += extra.work;
        info.total += extra.total;
    }
    if op != Operation::Remove && info.invalid {
        return Err(INVALID);
    }
    if op == Operation::Install && info.need > free(root).ok_or(DISK)? {
        return Err(SPACE);
    }
    let mut progress = BundleProgress::default();
    let total = if op == Operation::Install {
        info.work
    } else {
        info.total
    };
    let mut report = |p: Progress| {
        // Keep the speech worker's separate model and VAD progress intact.
        notify(if id.is_some_and(Id::needs_consent) {
            progress.advance(p, total)
        } else {
            p
        });
    };
    if op != Operation::Remove
        && let Some(engine) = &runtime
    {
        if op == Operation::Install && engine.shared_with.is_some() && !info.present {
            // Reserve the selected GGUF's normal resume file. If interrupted
            // while fetching CUDA, only this Gemma variant is marked paused.
            partial_file(&part(root, &assets[0]))?;
        }
        directory(&engine.root, op == Operation::Install)?;
        apply(&engine.root, engine.archives, op, token, &mut report)?;
    }
    apply(root, assets, op, token, &mut report)?;
    if op == Operation::Remove
        && let Some(engine) = &runtime
    {
        if let Some(other) = engine.shared_with
            && inspect(root, other.assets())?.present
        {
            return Ok(());
        }
        apply(&engine.root, engine.archives, op, token, &mut report)?;
    }
    Ok(())
}

#[derive(Default)]
struct BundleProgress {
    last: Option<Progress>,
    completed: u64,
}
impl BundleProgress {
    fn advance(&mut self, p: Progress, total: u64) -> Progress {
        if let Some(last) = self.last
            && (last.file != p.file || last.phase != p.phase)
        {
            self.completed += last.total;
        }
        self.last = Some(p);
        Progress {
            done: self.completed + p.done,
            total,
            ..p
        }
    }
}

fn apply(
    root: &Path,
    assets: &[Asset],
    op: Operation,
    token: &Control,
    notify: &mut impl FnMut(Progress),
) -> Result<()> {
    for a in assets {
        check(token)?;
        match op {
            Operation::Verify => {
                for spec in outputs(a) {
                    verify(root, spec, token, notify)?;
                }
            }
            Operation::Install => install(root, a, token, notify)?,
            Operation::Remove => {
                for spec in outputs(a) {
                    clear_marker(&marker(root, spec))?;
                }
                // No recursive deletion: keep all unrelated files and shared runtimes.
                for path in outputs(a)
                    .iter()
                    .map(|s| root.join(s.path))
                    .chain(std::iter::once(part(root, a)))
                {
                    if length(&path)?.is_some() {
                        fs::remove_file(path).map_err(|_| BUSY)?;
                    }
                }
            }
        }
    }
    Ok(())
}
