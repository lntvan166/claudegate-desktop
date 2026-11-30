//! The only files the `.deb` update writes: a fresh private directory (0700) holding the
//! downloaded package (0600), removed again once apt is done with it, whatever the outcome.
//! Listed as an allowed writer in `core/tests/no_writes.rs`.

use std::fs::{DirBuilder, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

/// The first of `candidates` (`deb_update::download_bases`) fit to hold the package: created
/// (0700) if missing, then by `lstat` a real directory, owned by `uid`, not writable by group or
/// others (`deb_update::base_ok`). `Err` when none is.
pub fn checked_base(candidates: &[PathBuf], uid: u32) -> Result<PathBuf, String> {
    let mut why = Vec::new();
    for base in candidates {
        let _ = DirBuilder::new().recursive(true).mode(0o700).create(base);
        match std::fs::symlink_metadata(base) {
            Ok(m) if crate::deb_update::base_ok(m.is_dir(), m.file_type().is_symlink(), m.uid(), m.mode(), uid) => {
                return Ok(base.clone())
            }
            Ok(_) => why.push(format!("{} is not a private folder of yours", base.display())),
            Err(e) => why.push(format!("{}: {e}", base.display())),
        }
    }
    Err(format!("No safe folder to download the update into ({}).", why.join("; ")))
}

/// The user this process runs as.
pub fn uid() -> u32 {
    // SAFETY: getuid has no preconditions and cannot fail.
    unsafe { libc::getuid() }
}

/// A private directory under `base`, removed with everything in it when dropped.
pub struct PrivateDir(PathBuf);

impl PrivateDir {
    /// Creates a new `claudegate-update-<pid>-<nanos>` directory with mode 0700 in `base` (from
    /// `checked_base`). Never reuses an existing directory: creating it fails if the name is taken.
    pub fn create(base: &Path) -> Result<Self, String> {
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
    fn a_missing_base_is_created_private_and_accepted() {
        let t = tempfile::tempdir().unwrap();
        let nested = t.path().join("cache/claudegate-desktop");
        assert_eq!(checked_base(&[nested.clone()], uid()), Ok(nested.clone()));
        assert_eq!(std::fs::metadata(&nested).unwrap().permissions().mode() & 0o777, 0o700);
    }

    #[test]
    fn an_unsafe_runtime_dir_falls_back_to_the_cache() {
        let t = tempfile::tempdir().unwrap();
        let shared = t.path().join("shared");
        std::fs::create_dir(&shared).unwrap();
        std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o777)).unwrap();
        let cache = t.path().join("cache");
        assert_eq!(checked_base(&[shared.clone(), cache.clone()], uid()), Ok(cache.clone()));

        // A symlink to a good directory is refused (lstat), whatever it points at.
        let link = t.path().join("link");
        std::os::unix::fs::symlink(&cache, &link).unwrap();
        assert_eq!(checked_base(&[link.clone(), cache.clone()], uid()), Ok(cache.clone()));

        // A group-writable one too.
        let group = t.path().join("group");
        std::fs::create_dir(&group).unwrap();
        std::fs::set_permissions(&group, std::fs::Permissions::from_mode(0o770)).unwrap();
        assert!(checked_base(std::slice::from_ref(&group), uid()).is_err());
    }

    #[test]
    fn a_base_owned_by_someone_else_or_not_a_folder_is_refused() {
        let t = tempfile::tempdir().unwrap();
        let good = t.path().join("good");
        std::fs::create_dir(&good).unwrap();
        // Owned by "another user" (a uid that is not ours).
        let e = checked_base(std::slice::from_ref(&good), uid().wrapping_add(1)).unwrap_err();
        assert!(e.starts_with("No safe folder"), "{e}");
        let file = t.path().join("file");
        std::fs::write(&file, b"x").unwrap();
        assert!(checked_base(&[file, good.join("x/\0")], uid()).is_err());
        assert!(checked_base(&[], uid()).is_err());
    }

    #[test]
    fn a_private_dir_is_fresh_0700_and_removed_on_drop() {
        let base = tempfile::tempdir().unwrap();
        let nested = checked_base(&[base.path().join("cache/claudegate-desktop")], uid()).unwrap();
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
