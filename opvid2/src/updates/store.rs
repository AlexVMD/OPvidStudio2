//! Immutable release directories. Only the last small state-file replacement
//! changes the active group. The running process keeps its original snapshot.
use super::*;
use package::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::Read,
};
#[cfg(feature = "desktop")]
use std::{
    io::Write,
    process::{Command, Stdio},
    time::{Duration, Instant},
};
#[cfg(feature = "desktop")]
use tempfile::NamedTempFile;

const IO: &str = "Не удалось сохранить обновление. Проверьте место и доступ к папке OPvid.";
const INVALID: &str = "Размер или SHA-256 обновления не совпадает. Версии не изменены.";
#[cfg(feature = "desktop")]
const PROBE: &str = "Новый компонент не прошёл пробный запуск. Прежний набор сохранён.";
pub(super) const FOLDER: &str = ".opvid2-updates";
const MAX: u64 = 2 * 1024 * 1024;
#[derive(Default, Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Snapshot {
    pub current: Vec<Proof>,
    pub previous: Option<Vec<Proof>>,
}
pub(super) fn plain(path: &Path, dir: bool) -> bool {
    let Ok(m) = path.symlink_metadata() else {
        return false;
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    if dir { m.is_dir() } else { m.is_file() }
}
pub(super) fn read(path: &Path) -> Result<Vec<u8>> {
    if !plain(path, false) {
        return Err(BAD);
    }
    let mut data = vec![];
    File::open(path)
        .map_err(|_| BAD)?
        .take(MAX + 1)
        .read_to_end(&mut data)
        .map_err(|_| BAD)?;
    if data.len() as u64 > MAX {
        return Err(BAD);
    }
    Ok(data)
}
pub(super) fn load(root: &Path) -> Result<Snapshot> {
    let state = root.join("state.json");
    if !root.try_exists().map_err(|_| IO)? {
        return Ok(Snapshot::default());
    }
    if !plain(root, true) {
        return Err(IO);
    }
    if !state.try_exists().map_err(|_| IO)? {
        return Ok(Snapshot::default());
    }
    serde_json::from_slice(&read(&state)?).map_err(|_| BAD)
}
#[cfg(feature = "desktop")]
pub(super) fn atomic(dir: &Path, name: &str, data: &[u8]) -> Result<()> {
    if data.len() as u64 > MAX {
        return Err(BAD);
    }
    let mut temp = NamedTempFile::new_in(dir).map_err(|_| IO)?;
    temp.write_all(data).map_err(|_| IO)?;
    temp.as_file().sync_all().map_err(|_| IO)?;
    temp.persist(dir.join(name)).map_err(|_| IO)?;
    Ok(())
}
pub(super) fn verify(path: &Path, size: u64, sha: &str, token: &Control) -> Result<()> {
    if !plain(path, false) {
        return Err(INVALID);
    }
    let mut file = File::open(path).map_err(|_| INVALID)?;
    if file.metadata().map_err(|_| IO)?.len() != size {
        return Err(INVALID);
    }
    let mut h = Sha256::new();
    let mut buf = vec![0; 512 * 1024];
    loop {
        check(token)?;
        let n = file.read(&mut buf).map_err(|_| INVALID)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    if format!("{:x}", h.finalize()) != sha {
        return Err(INVALID);
    }
    Ok(())
}
#[cfg(feature = "desktop")]
pub(super) fn verified_base(path: &Path, item: &Item, token: &Control) -> bool {
    let f = &item.package.files[0];
    verify(path, f.size, &f.sha256, token).is_ok()
}
fn verify_dir(dir: &Path, item: &Item, token: &Control) -> Result<()> {
    if !plain(dir, true) || fs::read_dir(dir).map_err(|_| IO)?.count() != item.package.files.len() {
        return Err(INVALID);
    }
    for f in &item.package.files {
        verify(&dir.join(&f.name), f.size, &f.sha256, token)?;
    }
    Ok(())
}
pub(super) fn resolve(
    root: &Path,
    proofs: &[Proof],
    key: Option<&str>,
    token: &Control,
) -> Result<Vec<Item>> {
    let mut result = Vec::new();
    if proofs.len() > IDS.len() {
        return Err(BAD);
    }
    for proof in proofs {
        let item = validate(proof.clone(), key, false)?;
        if result
            .iter()
            .any(|x: &Item| x.package.id == item.package.id)
        {
            return Err(BAD);
        }
        verify_dir(&item.slot(root), &item, token)?;
        result.push(item);
    }
    Ok(result)
}

#[cfg(feature = "desktop")]
fn smoke(dir: &Path, item: &Item, token: &Control) -> Result<()> {
    let p = &item.package;
    for exe in required(&p.id).iter().filter(|s| s.ends_with(".exe")) {
        check(token)?;
        let mut cmd = Command::new(dir.join(exe));
        match p.id.as_str() {
            "app" => {
                cmd.arg("--opvid-update-probe")
                    .arg(&p.version)
                    .arg(KEY.unwrap_or_default());
            }
            "yt" => {
                cmd.args(["--ignore-config", "--no-plugin-dirs", "--version"]);
            }
            "ffmpeg" => {
                cmd.arg("-version");
            }
            "cpu" | "cuda" => {
                cmd.arg("--help");
            }
            "ct2" => {}
            _ => {
                cmd.arg("--version");
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let mut child = cmd
            .current_dir(dir)
            .env("DENO_NO_UPDATE_CHECK", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| PROBE)?;
        let start = Instant::now();
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    let pass = if p.id == "ct2" {
                        status.code() == Some(2)
                    } else {
                        status.success()
                    };
                    if !pass {
                        return Err(PROBE);
                    }
                    break;
                }
                Ok(None) if !token.cancelled() && start.elapsed() < Duration::from_secs(30) => {
                    std::thread::sleep(Duration::from_millis(60))
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    check(token)?;
                    return Err(PROBE);
                }
            }
        }
    }
    Ok(())
}

#[cfg(feature = "desktop")]
pub(super) fn get(
    url: &str,
    dest: &Path,
    size: u64,
    token: &Control,
    notify: &mut dyn FnMut(u64),
) -> Result<()> {
    let mut f = File::options()
        .create_new(true)
        .read(true)
        .write(true)
        .open(dest)
        .map_err(|_| IO)?;
    crate::models::transfer::download(url, &mut f, size, token, notify).map_err(|_| {
        if token.cancelled() {
            STOP
        } else {
            "Загрузка обновления не удалась. Проверьте сеть и свободное место."
        }
    })?;
    f.sync_all().map_err(|_| IO)
}
#[cfg(feature = "desktop")]
pub(super) fn copy_local(
    path: &Path,
    dest: &Path,
    size: u64,
    token: &Control,
    mut notify: impl FnMut(u64),
) -> Result<()> {
    if !plain(path, false) || path.metadata().map_err(|_| IO)?.len() != size {
        return Err(INVALID);
    }
    let mut file = File::open(path).map_err(|_| IO)?.take(size);
    let mut out = File::create_new(dest).map_err(|_| IO)?;
    let mut buf = vec![0; 512 * 1024];
    loop {
        check(token)?;
        let n = file.read(&mut buf).map_err(|_| IO)?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n]).map_err(|_| IO)?;
        notify(size - file.limit());
    }
    out.sync_all().map_err(|_| IO)
}
#[cfg(feature = "desktop")]
fn stage(
    root: &Path,
    item: &Item,
    url: Option<&str>,
    token: &Control,
    notify: &mut dyn FnMut(u64),
) -> Result<()> {
    let slot = item.slot(root);
    if slot.try_exists().map_err(|_| IO)? {
        verify_dir(&slot, item, token)?;
        return smoke(&slot, item, token);
    }
    let temp = tempfile::tempdir_in(root).map_err(|_| IO)?;
    let mut done = 0;
    for asset in &item.package.files {
        check(token)?;
        let dest = temp.path().join(&asset.name);
        match &item.proof {
            Proof::Bundled(id) if id == "deno" => {
                let zip = temp.path().join("deno.zip");
                get(DENO_URL, &zip, ZIP_SIZE, token, notify)?;
                verify(&zip, ZIP_SIZE, ZIP_HASH, token)?;
                {
                    let mut a = zip::ZipArchive::new(File::open(&zip).map_err(|_| IO)?)
                        .map_err(|_| INVALID)?;
                    let mut e = a.by_name("deno.exe").map_err(|_| INVALID)?;
                    if e.size() != asset.size {
                        return Err(INVALID);
                    }
                    let mut out = File::create_new(&dest).map_err(|_| IO)?;
                    let mut buf = vec![0; 512 * 1024];
                    let mut left = asset.size;
                    while left > 0 {
                        check(token)?;
                        let n = e.read(&mut buf).map_err(|_| INVALID)?;
                        if n == 0 || n as u64 > left {
                            return Err(INVALID);
                        }
                        out.write_all(&buf[..n]).map_err(|_| IO)?;
                        left -= n as u64;
                    }
                    out.sync_all().map_err(|_| IO)?;
                }
                fs::remove_file(zip).map_err(|_| IO)?;
            }
            Proof::Bundled(_) => get(YT_URL, &dest, asset.size, token, notify)?,
            Proof::Signed(_) => {
                let relative = format!("blobs/{}", asset.sha256);
                if let Some(address) = url.filter(|u| *u != "local-test") {
                    let relative = if super::release::github(address) {
                        asset.sha256.clone()
                    } else {
                        relative
                    };
                    let asset_url = url::Url::parse(address)
                        .and_then(|u| u.join(&relative))
                        .map_err(|_| BAD)?;
                    get(asset_url.as_str(), &dest, asset.size, token, &mut |n| {
                        notify(done + n)
                    })?
                } else {
                    copy_local(
                        &root.join("feed").join(relative),
                        &dest,
                        asset.size,
                        token,
                        |n| notify(done + n),
                    )?
                }
            }
        }
        done += asset.size;
    }
    verify_dir(temp.path(), item, token)?;
    smoke(temp.path(), item, token)?;
    check(token)?;
    fs::rename(temp.path(), &slot).map_err(|_| IO)?;
    Ok(())
}
#[cfg(feature = "desktop")]
pub(super) fn commit(
    root: &Path,
    snapshot: &Snapshot,
    change: Option<&[Item]>,
    key: Option<&str>,
    url: Option<&str>,
    token: &Control,
    mut progress: impl FnMut(u64, u64),
) -> Result<Snapshot> {
    check(token)?;
    if !root.exists() {
        fs::create_dir(root).map_err(|_| IO)?
    }
    if !plain(root, true) {
        return Err(IO);
    }
    let lock_path = root.join("write.lock");
    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(lock_path)
        .map_err(|_| IO)?;
    lock.try_lock()
        .map_err(|_| "В другом окне уже выполняется обновление.")?;
    if load(root)? != *snapshot {
        return Err("Набор версий изменился. Повторите проверку.");
    }
    let next = if let Some(items) = change {
        if items.len() > IDS.len() || items.is_empty() {
            return Err(BAD);
        }
        let total = items.iter().map(Item::bytes).sum();
        let bytes: u64 = items
            .iter()
            .flat_map(|i| &i.package.files)
            .map(|a| a.size)
            .sum();
        let extra = if items
            .iter()
            .any(|i| matches!(&i.proof,Proof::Bundled(id) if id=="deno"))
        {
            ZIP_SIZE
        } else {
            0
        };
        if crate::models::available().is_some_and(|n| n < bytes + extra) {
            return Err("Недостаточно места для обновления.");
        }
        let mut current = snapshot.current.clone();
        let mut done = 0;
        for proposed in items {
            let item = validate(proposed.proof.clone(), key, true)?;
            let id = &item.package.id;
            if external(id) {
                return Err("Компонент управляется вне OPvid.");
            }
            let index = IDS.iter().position(|entry| entry == id).ok_or(BAD)?;
            let mut minimum = BASE[index].to_owned();
            for entry in &current {
                let previous = validate(entry.clone(), key, false)?;
                if previous.package.id == *id && runtime::newer(&previous.package.version, &minimum)
                {
                    minimum = previous.package.version;
                }
            }
            if matches!(item.proof, Proof::Signed(_))
                && !runtime::newer(&item.package.version, &minimum)
                || runtime::newer(&minimum, &item.package.version)
            {
                return Err("Понижение версии доступно только через откат.");
            }
            check(token)?;
            progress(done, total);
            stage(root, &item, url, token, &mut |n| progress(done + n, total))?;
            done += item.bytes();
            progress(done, total);
            let mut keep = vec![];
            for proof in current {
                if validate(proof.clone(), key, false)?.package.id != item.package.id {
                    keep.push(proof)
                }
            }
            keep.push(item.proof);
            current = keep;
        }
        Snapshot {
            current,
            previous: Some(snapshot.current.clone()),
        }
    } else {
        Snapshot {
            current: snapshot.previous.clone().ok_or(BAD)?,
            previous: None,
        }
    };
    resolve(root, &next.current, key, token)?;
    if let Some(items) = change {
        for item in items {
            validate(item.proof.clone(), key, true)?;
        }
    }
    check(token)?;
    atomic(
        root,
        "state.json",
        &serde_json::to_vec(&next).map_err(|_| IO)?,
    )?;
    // Retire only known, intact slots that just fell out of the rollback set.
    // Never enumerate unrelated directories, or remove the active process's set.
    let running = runtime::running();
    for proof in snapshot.previous.iter().flatten().chain(&snapshot.current) {
        if next.current.contains(proof)
            || next.previous.as_ref().is_some_and(|v| v.contains(proof))
            || running.contains(proof)
        {
            continue;
        }
        if let Ok(old) = validate(proof.clone(), key, false) {
            let dir = old.slot(root);
            if verify_dir(&dir, &old, token).is_ok() {
                for file in old.package.files {
                    let _ = fs::remove_file(dir.join(file.name));
                }
                let _ = fs::remove_dir(dir);
            }
        }
    }
    Ok(next)
}
