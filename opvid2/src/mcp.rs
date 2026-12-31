//! Shared policy and operation dispatcher. Discovery never opens the queue.
mod catalog;
#[cfg(all(windows, feature = "desktop"))]
pub(crate) mod host;
pub mod jobs;
mod media;
mod operations;
#[cfg(windows)]
mod pipe;
mod workspace;
pub use operations::{Spec, execute, execute_with_progress, schema, specs};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Read, Write},
    path::Path,
};
pub use workspace::Workspace;

const FILE: &str = "mcp.json";
const LIMIT: u64 = 4096;

#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Permissions {
    pub enabled: bool,
    pub diagnostics: bool,
    #[serde(default)]
    pub grants: Grants,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Grants {
    pub folder: Option<std::path::PathBuf>,
    /// Approved Studio locations in Preferences order. A later change of
    /// preferences must not silently grant the client access to new folders.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub studio: Option<[std::path::PathBuf; 4]>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub youtube_access: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub instruction: bool,
    pub inspect: bool,
    pub read_results: bool,
    pub export: bool,
    pub convert: bool,
    pub transcribe: bool,
    pub translate: bool,
    pub download: bool,
    pub network: bool,
    pub cloud: bool,
    pub max_chars: u32,
    pub models: bool,
    pub catalogs: bool,
    pub install: bool,
    pub remove: bool,
    pub settings: bool,
    pub modify: bool,
}

impl Permissions {
    /// Derive effective grants on each request. A stored flag alone is insufficient.
    pub fn effective(&self) -> Grants {
        if !self.enabled {
            return Grants::default();
        }
        let mut g = self.grants.clone();
        if g.folder.is_some() == g.studio.is_some() {
            g.inspect = false;
            g.export = false;
            g.convert = false;
            g.transcribe = false;
            g.translate = false;
            g.download = false;
        }
        g.install &= g.network && g.models;
        g.catalogs &= g.network && g.models;
        g.remove &= g.models;
        g.modify &= g.settings;
        g.download &= g.network;
        g.youtube_access &= g.download && g.studio.is_some();
        g.instruction &= g.translate && g.studio.is_some();
        g.read_results &= g.export || g.transcribe || g.translate || g.download;
        g.cloud &= g.network && g.translate && (1..=50000).contains(&g.max_chars);
        g
    }
}
impl Grants {
    pub fn has_folders(&self) -> bool {
        self.folder.is_some() != self.studio.is_some()
    }
    #[cfg(feature = "desktop")]
    pub(crate) fn studio_paths(
        prefs: &crate::profile::Preferences,
    ) -> Option<[std::path::PathBuf; 4]> {
        let mut dirs = prefs.folders.clone();
        for path in &mut dirs {
            if path.is_none() {
                *path = Some(crate::profile::downloads_folder()?);
            }
        }
        Some(dirs.map(Option::unwrap))
    }
    pub fn files(&self) -> bool {
        self.inspect
            || self.export
            || self.convert
            || self.transcribe
            || self.translate
            || self.download
    }
}

impl Permissions {
    pub fn load(root: &Path) -> io::Result<Self> {
        let path = root.join(FILE);
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e),
            Ok(m) if !m.is_file() || m.len() > LIMIT => {
                return Err(io::ErrorKind::InvalidData.into());
            }
            Ok(_) => {}
        }
        let mut bytes = Vec::new();
        fs::File::open(path)?
            .take(LIMIT + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > LIMIT {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(serde_json::from_slice(&bytes)?)
    }

    /// Only the local settings page writes this file. Replace it in one step
    /// so a reader sees a complete policy even when two processes overlap.
    pub fn save(&self, root: &Path) -> io::Result<()> {
        let mut temp = tempfile::NamedTempFile::new_in(root)?;
        let bytes = serde_json::to_vec_pretty(self)?;
        if bytes.len() as u64 > LIMIT {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        temp.write_all(&bytes)?;
        temp.as_file().sync_all()?;
        temp.persist(root.join(FILE)).map_err(|e| e.error)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_policy_is_off_and_invalid_or_unrecognized_policy_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert_eq!(Permissions::load(root).unwrap(), Permissions::default());
        for invalid in [
            r#"{"enabled":true}"#,
            r#"{"enabled":true,"diagnostics":true,"cloud":true}"#,
            r#"{"enabled":true,"enabled":false,"diagnostics":true}"#,
            &format!(
                r#"{{"enabled":true,"diagnostics":true}}{}"#,
                " ".repeat(4096)
            ),
        ] {
            fs::write(root.join(FILE), invalid).unwrap();
            assert!(Permissions::load(root).is_err());
        }
        Permissions::default().save(root).unwrap();
        assert_eq!(Permissions::load(root).unwrap(), Permissions::default());
    }
}
