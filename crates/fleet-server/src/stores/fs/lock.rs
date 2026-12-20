//! The lock on a data directory (SRV-one-server-per-data-dir): one process at a time writes it, and
//! none copies from it meanwhile. It is the operating system's lock on `server.lock`, which ends
//! with the process that holds it, so the file that stays behind means nothing.

use std::fs::{File, TryLockError};
use std::io::ErrorKind;
use std::path::Path;

/// The file the lock is taken on. It holds nothing and is no record.
pub const LOCK: &str = "server.lock";

/// The lock on one data directory, held until this is dropped or the process ends.
#[derive(Debug)]
#[must_use = "the lock ends when this is dropped"]
pub struct DataDirLock {
    _file: File,
}

impl DataDirLock {
    /// Locks `root` for a process that writes it, creating the directory and `server.lock`,
    /// owner-only, where they are missing. The file is created in place: one renamed into place
    /// would be another file than the one a second process has locked.
    ///
    /// # Errors
    /// Returns an error naming `root` when another process holds it, or when the lock cannot be
    /// taken.
    pub fn exclusive(root: &Path) -> Result<Self, String> {
        super::private_dir(root)?;
        let mut options = File::options();
        options.write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        let file = options
            .open(root.join(LOCK))
            .map_err(|e| cannot_lock(root, &e))?;
        taken(root, file.try_lock())?;
        Ok(Self { _file: file })
    }

    /// Locks `root` for a process that only reads it, beside others that do. It changes nothing
    /// there: a directory without `server.lock` is answered with no lock.
    ///
    /// # Errors
    /// Returns an error naming `root` when a process that writes it holds it, or when the lock
    /// cannot be taken.
    pub fn shared(root: &Path) -> Result<Option<Self>, String> {
        let file = match File::open(root.join(LOCK)) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            opened => opened.map_err(|e| cannot_lock(root, &e))?,
        };
        taken(root, file.try_lock_shared())?;
        Ok(Some(Self { _file: file }))
    }
}

fn taken(root: &Path, tried: Result<(), TryLockError>) -> Result<(), String> {
    tried.map_err(|e| match e {
        TryLockError::WouldBlock => format!(
            "{} is held by another process — stop the Server or the command that uses it first",
            root.display()
        ),
        TryLockError::Error(e) => cannot_lock(root, &e),
    })
}

fn cannot_lock(root: &Path, error: &std::io::Error) -> String {
    format!("cannot lock {} by its {LOCK}: {error}", root.display())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A process that writes excludes every other, readers share, and the file a lock leaves
    /// behind refuses nobody.
    /// Verifies: SRV-one-server-per-data-dir
    #[test]
    fn a_writer_is_alone_and_readers_share() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().join("fleet-data");
        let writer = DataDirLock::exclusive(&root).expect("the first writer");
        for refused in [
            DataDirLock::exclusive(&root).map(Some),
            DataDirLock::shared(&root),
        ] {
            let error = refused.expect_err("a writer holds it");
            assert!(error.contains(&root.display().to_string()), "{error}");
            assert!(error.contains("held by another process"), "{error}");
        }
        drop(writer);
        assert!(root.join(LOCK).is_file(), "the file stays");

        let readers = [
            DataDirLock::shared(&root).expect("a reader"),
            DataDirLock::shared(&root).expect("another"),
        ];
        assert!(readers.iter().all(Option::is_some));
        DataDirLock::exclusive(&root).expect_err("readers hold it");
        drop(readers);
        let _writer = DataDirLock::exclusive(&root).expect("free again");
    }

    /// A reader creates nothing in a directory without `server.lock`.
    /// Verifies: SRV-one-server-per-data-dir
    #[test]
    fn a_reader_creates_no_lock_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert!(DataDirLock::shared(dir.path())
            .expect("nothing to lock")
            .is_none());
        assert_eq!(std::fs::read_dir(dir.path()).expect("read").count(), 0);
    }

    /// `server.lock` is owner-only and empty.
    /// Verifies: SRV-one-server-per-data-dir
    #[cfg(unix)]
    #[test]
    fn the_lock_file_is_owner_only_and_empty() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().expect("tempdir");
        let _lock = DataDirLock::exclusive(dir.path()).expect("lock");
        let meta = std::fs::metadata(dir.path().join(LOCK)).expect("meta");
        assert_eq!(meta.permissions().mode() & 0o777, 0o600);
        assert_eq!(meta.len(), 0);
    }
}
