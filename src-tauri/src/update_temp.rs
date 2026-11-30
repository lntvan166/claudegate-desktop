//! The only files the `.deb` update writes: a fresh private directory (0700) holding the
//! downloaded package (0600), removed again once apt is done with it, whatever the outcome.
//! Listed as an allowed writer in `core/tests/no_writes.rs`.

use std::fs::{DirBuilder, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

/// A private directory under `base`, removed with everything in it when dropped.
pub struct PrivateDir(PathBuf);

impl PrivateDir {
    /// Creates `base` if needed, then a new `claudegate-update-<pid>-<nanos>` directory with mode
    /// 0700. Never reuses an existing directory: creating it fails if the name is taken.
    pub fn create(base: &Path) -> Result<Self, String> {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(base)
            .map_err(|e| format!("Could not create {}: {e}", base.display()))?;
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let dir = base.join(format!("claudegate-update-{}-{nanos}", std::process::id()));
        DirBuilder::new()
            .mode(0o700)
            .create(&dir)
            .map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
        Ok(PrivateDir(dir))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// Writes `name` (a plain file name) in the directory, refusing to replace anything, mode 0600.
    pub fn write_new(&self, name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
        if name.contains('/') || name.starts_with('.') {
            return Err(format!("Refusing file name {name:?}."));
        }
        let path = self.0.join(name);
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            .map_err(|e| format!("Could not write {}: {e}", path.display()))?;
        f.write_all(bytes)
            .and_then(|_| f.sync_all())
            .map_err(|e| format!("Could not write {}: {e}", path.display()))?;
        Ok(path)
    }
}

impl Drop for PrivateDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn a_private_dir_is_fresh_0700_and_removed_on_drop() {
        let base = tempfile::tempdir().unwrap();
        let nested = base.path().join("cache/claudegate-desktop");
        let d = PrivateDir::create(&nested).unwrap();
        let p = d.path().to_path_buf();
        assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o700);
        let f = d.write_new("ClaudeGate_0.4.2_amd64.deb", b"x").unwrap();
        assert_eq!(std::fs::metadata(&f).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(d.write_new("ClaudeGate_0.4.2_amd64.deb", b"y").is_err(), "replaced an existing file");
        assert!(d.write_new("../x", b"y").is_err());
        drop(d);
        assert!(!p.exists());
        assert!(nested.exists());
    }
}
