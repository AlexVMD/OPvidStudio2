use super::*;
#[cfg(feature = "desktop")]
use package::Proof;
use package::{BASE, IDS, Item, KEY};
#[cfg(feature = "desktop")]
use std::process::Command;
use std::sync::OnceLock;

struct Runtime {
    base: PathBuf,
    items: Vec<Item>,
    issue: bool,
}
static LIVE: OnceLock<Runtime> = OnceLock::new();

/// Freeze the tool snapshot for a separate host, without running the desktop
/// launcher, probing an executable, or modifying the update store.
pub fn initialize_components() {
    LIVE.get_or_init(|| {
        let base = crate::speech::app_dir();
        let (items, issue) = component_set(&base.join(store::FOLDER), KEY);
        Runtime { base, items, issue }
    });
}

pub(super) fn component_set(root: &Path, key: Option<&str>) -> (Vec<Item>, bool) {
    let Ok(state) = store::load(root) else {
        return (vec![], true);
    };
    let token = Control::default();
    for (index, proofs) in std::iter::once(&state.current)
        .chain(state.previous.as_ref())
        .enumerate()
    {
        if let Ok(mut items) = store::resolve(root, proofs, key, &token)
            && compatible(&items)
        {
            // Validate the entire atomic group, but never advertise a desktop
            // executable as the running server or override its installation root.
            items.retain(|item| item.package.id != "app");
            return (items, index != 0);
        }
    }
    (vec![], true)
}

fn active() -> Option<&'static Runtime> {
    #[cfg(not(feature = "desktop"))]
    initialize_components();
    LIVE.get()
}

pub fn issue() -> bool {
    active().is_some_and(|s| s.issue)
}
// speech::app_dir calls this during initialization. A plain, nonblocking
// get lets it fall back to the directory of the host executable.
pub fn base() -> Option<PathBuf> {
    LIVE.get().map(|s| s.base.clone())
}
#[cfg(feature = "desktop")]
pub(super) fn running() -> Vec<Proof> {
    LIVE.get().map_or_else(Vec::new, |s| {
        s.items.iter().map(|i| i.proof.clone()).collect()
    })
}
/// Version from the verified update slot. None means no active override.
pub fn version(id: &str) -> Option<String> {
    active()?
        .items
        .iter()
        .find(|item| item.package.id == id)
        .map(|item| item.package.version.clone())
}
pub fn folder(id: &str) -> Option<PathBuf> {
    let s = active()?;
    let item = s.items.iter().find(|i| i.package.id == id)?;
    Some(item.slot(&s.base.join(store::FOLDER)))
}
#[cfg(feature = "desktop")]
fn parent_base(dir: &Path) -> Option<&Path> {
    let parent = dir.parent()?;
    let slot = dir.file_name()?.to_str()?;
    if !parent.ends_with(store::FOLDER)
        || slot.len() != 64
        || !slot.bytes().all(|c| c.is_ascii_hexdigit())
    {
        return None;
    }
    parent.parent()
}
pub(super) fn newer(a: &str, b: &str) -> bool {
    match (semver::Version::parse(a), semver::Version::parse(b)) {
        (Ok(a), Ok(b)) => a.cmp_precedence(&b).is_gt(),
        _ => false,
    }
}
fn compatible(items: &[Item]) -> bool {
    items.iter().all(|item| {
        let p = &item.package;
        IDS.iter()
            .position(|id| *id == p.id)
            .is_some_and(|i| !newer(BASE[i], &p.version))
    })
}
// Run before Iced creates a window or opens the user's SQLite profile.
// A child lives in a content-addressed slot. It must never launch another child.
#[cfg(feature = "desktop")]
pub(crate) fn bootstrap() -> bool {
    let arg = std::env::args_os().nth(1);
    super::release::startup(arg.as_deref());
    if arg.as_deref() == Some(std::ffi::OsStr::new("--opvid-update-probe")) {
        let valid = std::env::args_os().nth(2).is_some_and(|v| v == BASE[0])
            && std::env::args_os()
                .nth(3)
                .is_none_or(|v| v == KEY.unwrap_or_default())
            && super::release::probe()
            && rusqlite::Connection::open_in_memory()
                .and_then(|db| crate::Profile::initialize(db, None))
                .is_ok();
        std::process::exit(if valid { 0 } else { 1 })
    }
    let dir = crate::speech::app_dir();
    let parent = parent_base(&dir);
    let base = parent.unwrap_or(&dir).to_owned();
    let root = base.join(store::FOLDER);
    let mut issue = arg.as_deref() == Some(std::ffi::OsStr::new("--safe-start"));
    let token = Control::default();
    if !issue {
        if let Ok(state) = store::load(&root) {
            for proofs in std::iter::once(&state.current).chain(state.previous.as_ref()) {
                if let Ok(items) = store::resolve(&root, proofs, KEY, &token)
                    && compatible(&items)
                {
                    let app = items.iter().find(|i| i.package.id == "app");
                    if parent.is_some() {
                        if app.is_some_and(|i| i.slot(&root) == dir && i.package.version == BASE[0])
                        {
                            let _ = LIVE.set(Runtime { base, items, issue });
                            return false;
                        }
                        return true;
                    }
                    if let Some(next) = app {
                        let path = next.slot(&root).join("opvid2.exe");
                        if Command::new(path)
                            .args(std::env::args_os().skip(1))
                            .spawn()
                            .is_ok()
                        {
                            return true;
                        }
                    } else {
                        let _ = LIVE.set(Runtime { base, items, issue });
                        return false;
                    }
                }
                issue = true;
            }
        } else {
            issue = true
        }
    }
    if parent.is_some() {
        return true;
    }
    let _ = LIVE.set(Runtime {
        base,
        items: vec![],
        issue,
    });
    false
}
