//! Stable release channel. The pinned publisher signs the entire release, including
//! component proofs. The local fixture transport is selected at compile time only.
use super::{
    package::{self, Asset, BAD, Signed},
    *,
};
use semver::Version;
use serde::Deserialize;
use std::{
    fs::{self, File},
    process::Command,
};
mod install;
#[cfg(test)]
mod tests;
pub(super) use install::{launch, previous_error, probe, startup};

const IO: &str = "Не удалось сохранить обновление. Проверьте место и доступ к папке OPvid.";
const CHANGED: &str = "Набор версий изменился. Повторите проверку.";
const LAST: &str = "updates.release";
const TTL: u64 = 4 * 3600;

#[derive(Clone, Debug)]
pub(super) struct Offer {
    pub version: String,
    pub notes: String,
    pub notes_en: String,
    pub bytes: u64,
    pub digest: String,
    pub reset: bool,
    pub id: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Release {
    product: String,
    channel: String,
    sequence: u64,
    version: String,
    minimum: String,
    expires: u64,
    ru: String,
    en: String,
    reset: bool,
    setup: Asset,
    components: Vec<Signed>,
}
pub(super) fn github(address: &str) -> bool {
    let Some(s) = address
        .strip_prefix("https://github.com/")
        .and_then(|s| s.strip_suffix("/releases/latest/download/opvid-stable.json"))
    else {
        return false;
    };
    let parts: Vec<_> = s.split('/').collect();
    parts.len() == 2
        && parts.iter().all(|p| {
            !matches!(*p, "" | "." | "..")
                && p.len() <= 100
                && p.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b))
        })
}
pub(super) fn enabled() -> bool {
    URL.is_some_and(|s| s == "local-test" || github(s))
}
fn stable(s: &str) -> Result<Version> {
    Version::parse(s)
        .ok()
        .filter(|v| v.pre.is_empty() && v.build.is_empty() && s.len() <= 48)
        .ok_or(BAD)
}
fn parse(bytes: &[u8], key: Option<&str>) -> Result<Release> {
    let signed: Signed = serde_json::from_slice(bytes).map_err(|_| BAD)?;
    package::authenticate(&signed, key)?;
    let release: Release = serde_json::from_str(&signed.payload).map_err(|_| BAD)?;
    let f = &release.setup;
    if release.product != "opvid2-windows-x64"
        || release.channel != "stable"
        || release.sequence == 0
        || stable(&release.minimum)? > stable(&release.version)?
        || [&release.ru, &release.en].iter().any(|s| {
            s.trim().is_empty()
                || s.chars().count() > 700
                || s.chars().any(|c| c.is_control() && c != '\n')
        })
        || f.name != format!("OPvid-Studio-{}-Setup.exe", release.version)
        || f.size == 0
        || f.size > 512 * 1024 * 1024
        || f.sha256.len() != 64
        || !f
            .sha256
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    {
        return Err(BAD);
    }
    Ok(release)
}
fn validate(raw: &[u8], prior: Option<&[u8]>, key: Option<&str>) -> Result<(Release, Vec<Item>)> {
    let data = parse(raw, key)?;
    if data.expires <= package::now() {
        return Err("Срок действия каталога истёк. Повторите проверку.");
    }
    if let Some(before) = prior {
        let last = parse(before, key)?;
        if data.sequence < last.sequence
            || (last.sequence == data.sequence && before != raw)
            || runtime::newer(&last.version, &data.version)
        {
            return Err(CHANGED);
        }
    }
    if runtime::newer(&data.minimum, BASE[0]) {
        return Err("Установите новую версию OPvid вручную.");
    }
    let items = if data.components.is_empty() {
        vec![]
    } else {
        package::catalog(&serde_json::to_vec(&data.components).map_err(|_| BAD)?, key)?
    };
    if items
        .iter()
        .any(|i| i.package.id == "app" || stable(&i.package.version).is_err())
    {
        return Err(BAD);
    }
    Ok((data, items))
}
fn prior(dir: &Path) -> Result<Option<Vec<u8>>> {
    let f = dir.join(LAST);
    if f.try_exists().map_err(|_| IO)? {
        store::read(&f).map(Some)
    } else {
        Ok(None)
    }
}
fn offer(data: Release) -> Option<Offer> {
    runtime::newer(&data.version, BASE[0]).then(|| Offer {
        id: format!("stable-{}", data.version),
        version: data.version,
        bytes: data.setup.size,
        digest: data.setup.sha256,
        notes: data.ru,
        notes_en: data.en,
        reset: data.reset,
    })
}
pub(super) fn inspect(
    dir: &Path,
    manual: bool,
    token: &Control,
) -> Result<(Option<Offer>, Vec<Item>)> {
    let old = prior(dir)?;
    let now = package::now();
    let recent = store::read(&dir.join("updates.cache"))
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
        .and_then(|s| s.parse::<u64>().ok())
        .and_then(|v| now.checked_sub(v))
        .is_some_and(|n| n < TTL);
    if !manual
        && recent
        && let Some(bytes) = &old
        && let Ok((data, items)) = validate(bytes, None, KEY)
    {
        return Ok((offer(data), items));
    }
    let raw = match URL {
        Some("local-test") => store::read(&root().join("feed/opvid-stable.json"))?,
        Some(url) if github(url) => network::catalog(url, token)?,
        _ => return Err(BAD),
    };
    check(token)?;
    let (data, items) = validate(&raw, old.as_deref(), KEY)?;
    store::atomic(dir, LAST, &raw)?;
    store::atomic(dir, "updates.cache", now.to_string().as_bytes())?;
    Ok((offer(data), items))
}
fn locked(root: &Path) -> Result<File> {
    if !root.exists() {
        fs::create_dir(root).map_err(|_| IO)?
    }
    if !store::plain(root, true) {
        return Err(IO);
    }
    let lock = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join("update.lock"))
        .map_err(|_| IO)?;
    lock.try_lock()
        .map_err(|_| "В другом окне уже выполняется обновление.")?;
    Ok(lock)
}
pub(super) fn prepare(
    offer: &Offer,
    dir: &Path,
    token: &Control,
    mut notify: impl FnMut(u64, u64),
) -> Result<()> {
    check(token)?;
    let root = root();
    let _lock = locked(&root)?;
    let raw = prior(dir)?.ok_or(CHANGED)?;
    let (data, _) = validate(&raw, None, KEY)?;
    let asset = &data.setup;
    if data.version != offer.version
        || data.reset != offer.reset
        || asset.sha256 != offer.digest
        || data.en != offer.notes_en
        || data.ru != offer.notes
        || asset.size != offer.bytes
        || !runtime::newer(&data.version, BASE[0])
    {
        return Err(CHANGED);
    }
    if crate::models::available().is_some_and(|n| n < asset.size + 80 * 1024 * 1024) {
        return Err("Недостаточно места для обновления.");
    }
    let tmp = tempfile::tempdir_in(&root).map_err(|_| IO)?;
    let dest = tmp.path().join("Setup.exe");
    let mut progress = |n| notify(n, asset.size);
    match URL {
        Some("local-test") => store::copy_local(
            &root.join("feed").join(&asset.name),
            &dest,
            asset.size,
            token,
            progress,
        )?,
        Some(url) if github(url) => {
            let url = url
                .strip_suffix("opvid-stable.json")
                .ok_or(BAD)?
                .to_string()
                + &asset.name;
            store::get(&url, &dest, asset.size, token, &mut progress)?
        }
        _ => return Err(BAD),
    }
    store::verify(&dest, asset.size, &asset.sha256, token)?;
    check(token)?;
    fs::rename(&dest, root.join("Setup.exe")).map_err(|_| IO)?;
    store::atomic(&root, "pending.json", &raw)
}
