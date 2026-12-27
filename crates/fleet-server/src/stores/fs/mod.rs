//! The filesystem adapters of the Server's stores (DEV-ports-and-adapters), the one data directory
//! they share (SRV-state-stores-contract-pair), and the moves every one of them makes: a directory
//! only its owner can enter, a file only its owner can read, replaced in one step, so a crash
//! mid-write leaves the old document rather than half a new one.
//!
//! The layout under `data_dir` is fixed (PKG-versions-high-water-mark-floor §23), and no other is
//! read: a file or directory it does not name fails startup naming the path.

mod agents;
mod audit;
mod blobs;
mod bootstrap;
mod configs;
mod deployments;
mod enrolment;
mod enrolment_token;
mod floors;
mod lock;
mod packages;
mod revocation;

pub use agents::FsAgentStore;
pub use audit::{
    check_checkpoints as check_audit_checkpoints, files_in as audit_files,
    last_checkpoint as last_audit_checkpoint, read_lines as audit_lines, tail_in as audit_tail,
    verify_in as verify_audit, FsAuditStore,
};
pub use blobs::FsBlobStore;
pub use bootstrap::FsBootstrapStore;
pub use configs::FsConfigBackend;
pub use deployments::FsDeploymentBackend;
pub use enrolment::FsEnrolmentStore;
pub use enrolment_token::FsEnrolmentTokenStore;
pub use floors::FsFloorStore;
pub use lock::{DataDirLock, LOCK};
pub use packages::FsPackageBackend;
pub use revocation::FsLedgerStore;

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// One Configuration per file, its retained revisions inside
/// (PKG-versions-high-water-mark-floor §23).
pub const CONFIGURATIONS: &str = "configurations";
/// One Deployment per file.
pub const DEPLOYMENTS: &str = "deployments";
/// One Package per file: its identity and entries, no bytes.
pub const PACKAGES: &str = "packages";
/// The artifacts, each named by its SHA-256.
pub const BLOBS: &str = "blobs";
/// One Agent record per file.
pub const AGENTS: &str = "agents";
/// One Host per file.
pub const HOSTS: &str = "hosts";
/// The certificate register: one file per certificate the Server signed.
pub const CERTIFICATES: &str = "certificates";
/// The bootstrap certificates the Server issued, with their PKCS#12 files.
pub const BOOTSTRAP: &str = "bootstrap";
/// The audit record's files.
pub const AUDIT: &str = "audit";
/// The revocation list.
pub const REVOCATIONS: &str = "revocations.json";
/// The enrolment window, its pending requests and the rejected keys.
pub const ENROLMENT: &str = "enrolment.json";
/// The floor of each Agent type (PKG-versions-high-water-mark-floor §15).
pub const PACKAGE_FLOORS: &str = "package-floors.json";

/// The enrolment tokens (SEC-enrolment-bootstrap-or-token §13).
pub const ENROLMENT_TOKENS: &str = "enrolment-tokens.json";

/// Every file the layout names.
const FILES: [&str; 4] = [REVOCATIONS, ENROLMENT, PACKAGE_FLOORS, ENROLMENT_TOKENS];

/// Every directory the layout names, in the order the table of
/// PKG-versions-high-water-mark-floor §23 lists them.
pub const DIRECTORIES: [&str; 9] = [
    CONFIGURATIONS,
    DEPLOYMENTS,
    PACKAGES,
    BLOBS,
    AGENTS,
    HOSTS,
    CERTIFICATES,
    BOOTSTRAP,
    AUDIT,
];

/// Opens the data directory (SRV-state-stores-contract-pair): creates it and every directory of the
/// layout owner-only — `blobs/` only with the filesystem blob store, `filesystem_blobs`: beside a
/// bucket it is the place artifacts are copied from, never written to
/// (SRV-state-stores-contract-pair §19) — and refuses one that holds anything the layout does not
/// name. What lies inside each directory is its store's to check, when the store opens.
///
/// # Errors
/// Returns an error naming the path when a directory cannot be created, or when the data
/// directory holds a file or directory the layout does not name.
pub fn open_data_dir(root: &Path, filesystem_blobs: bool) -> Result<(), String> {
    private_dir(root)?;
    check_layout(root)?;
    for dir in DIRECTORIES {
        if dir == BLOBS && !filesystem_blobs {
            continue;
        }
        private_dir(&root.join(dir))?;
    }
    Ok(())
}

/// Refuses a data directory that holds anything the layout does not name, and creates nothing.
///
/// # Errors
/// Returns an error naming the path of the first entry the layout does not name.
pub fn check_layout(root: &Path) -> Result<(), String> {
    for (name, path) in entries(root)? {
        let known = if DIRECTORIES.contains(&name.as_str()) {
            path.is_dir()
        } else {
            (FILES.contains(&name.as_str()) || name == LOCK) && path.is_file()
        };
        if !known {
            return Err(unknown(&path));
        }
    }
    Ok(())
}

/// Whether `root` holds nothing but the file its lock is taken on, which is no record
/// (SRV-one-server-per-data-dir §2). A directory that is missing is empty.
///
/// # Errors
/// Returns an error when the directory cannot be read.
pub fn is_empty(root: &Path) -> Result<bool, String> {
    let failed = |e| format!("cannot read {}: {e}", root.display());
    let listed = match std::fs::read_dir(root) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(true),
        listed => listed.map_err(failed)?,
    };
    for entry in listed {
        if entry.map_err(failed)?.file_name() != LOCK {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Opens the data directory of a Server whose records live in PostgreSQL and whose blobs are files
/// (SRV-state-stores-contract-pair §1): it holds `blobs/`, and nothing else but `server.lock` and
/// `audit/`, the record of files kept before the record moved into the database, which stays as its
/// archive and is not created. A path of the filesystem layout fails naming it and `server-ha
/// migrate-to-postgres` — those records would otherwise be silently left behind.
///
/// # Errors
/// Returns an error naming the path when a directory cannot be created, or when the data
/// directory holds a record of the filesystem store or anything else.
pub fn open_data_dir_beside_database(root: &Path) -> Result<(), String> {
    private_dir(root)?;
    for (name, path) in entries(root)? {
        if (name == AUDIT || name == BLOBS) && path.is_dir() || name == LOCK && path.is_file() {
            continue;
        }
        if DIRECTORIES.contains(&name.as_str()) || FILES.contains(&name.as_str()) {
            return Err(format!(
                "{} is a record of the filesystem store, and [database] store = \"postgres\" — \
                 copy the records into the database with `server-ha migrate-to-postgres --from \
                 <data_dir> --data-dir <new>` and start the Server on the new data_dir",
                path.display()
            ));
        }
        return Err(unknown(&path));
    }
    private_dir(&root.join(BLOBS))
}

thread_local! {
    /// Set on a thread while it reads a data directory in place ([`reading_only`]).
    static READ_ONLY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `read` with this thread's filesystem adapters reading in place and changing nothing: a
/// missing directory is read as empty rather than created, no mode is set, a temporary file a crash
/// left is passed over rather than removed, and every write fails. What `server-ha
/// migrate-to-postgres` reads the old `data_dir` with, so that nothing in it changes and no record
/// is copied elsewhere to be read (SRV-state-stores-contract-pair §27).
pub fn reading_only<T>(read: impl FnOnce() -> T) -> T {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            READ_ONLY.with(|flag| flag.set(self.0));
        }
    }
    let _restore = Restore(READ_ONLY.with(|flag| flag.replace(true)));
    read()
}

fn read_only() -> bool {
    READ_ONLY.with(std::cell::Cell::get)
}

/// The refusal of a write while a data directory is read in place.
fn written_while_reading(path: &Path) -> String {
    format!(
        "{} would be written while the data directory is only read",
        path.display()
    )
}

/// The refusal for a path the layout does not name (PKG-versions-high-water-mark-floor §23).
/// Skipping it would open a store that merely looks complete.
pub fn unknown(path: &Path) -> String {
    format!(
        "{} is not part of the data directory's layout — this Server reads no other; move it \
         aside, or run this program's command `migrate` for a layout an older Server wrote",
        path.display()
    )
}

/// The entries of `dir` by name, sorted. A temporary file a crash left behind beside a document
/// ([`replace`]) is removed rather than listed: the rename that would have made it the document
/// never happened, so the document is the one before it. A name that is not UTF-8 is refused.
///
/// # Errors
/// Returns an error when the directory cannot be read, or an entry has a name that is not UTF-8.
pub(crate) fn entries(dir: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let mut found = Vec::new();
    let listed = match std::fs::read_dir(dir) {
        // Read in place, a directory a Server's start would create holds nothing yet.
        Err(e) if read_only() && e.kind() == std::io::ErrorKind::NotFound => return Ok(found),
        listed => listed.map_err(|e| format!("cannot read {}: {e}", dir.display()))?,
    };
    for entry in listed {
        let path = entry
            .map_err(|e| format!("cannot read {}: {e}", dir.display()))?
            .path();
        let Some(name) = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_string)
        else {
            return Err(unknown(&path));
        };
        if name.ends_with(".tmp") && path.is_file() {
            if read_only() {
                continue;
            }
            std::fs::remove_file(&path)
                .map_err(|e| format!("cannot remove {}: {e}", path.display()))?;
            continue;
        }
        found.push((name, path));
    }
    found.sort();
    Ok(found)
}

/// The files `<stem>.json` in `dir`, as `(stem, path)`, sorted; anything else in it fails.
///
/// # Errors
/// Returns an error naming the path of anything that is not such a file.
pub fn json_files(dir: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    entries(dir)?
        .into_iter()
        .map(|(name, path)| match name.strip_suffix(".json") {
            Some(stem) if !stem.is_empty() && path.is_file() => Ok((stem.to_string(), path)),
            _ => Err(unknown(&path)),
        })
        .collect()
}

/// Removes a file, and is content when it is not there.
pub(crate) fn remove_file(path: &Path) -> Result<(), String> {
    if read_only() {
        return Err(written_while_reading(path));
    }
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("cannot delete {}: {e}", path.display()))
        }
        _ => Ok(()),
    }
}

/// The refusal for a file whose name disagrees with what it holds
/// (PKG-versions-high-water-mark-floor §23): a write would land somewhere else, so it is named
/// rather than silently corrected.
pub(crate) fn misnamed(path: &Path, holds: &str) -> String {
    format!(
        "{} does not match the {holds} it holds — rename the file or fix it",
        path.display()
    )
}

/// Creates `dir` if it is missing and, on Unix, restricts it to its owner (`0700`) — whatever it
/// holds may carry credentials, and other local users on the Server host have no business there.
pub fn private_dir(dir: &Path) -> Result<(), String> {
    if read_only() {
        // Read in place: what is missing is read as empty, and no mode is changed.
        return Ok(());
    }
    hivevm_nofollow::create_private_dir(dir, hivevm_nofollow::Existing::Narrow).map_err(|e| match e
    {
        hivevm_nofollow::PrivateDirError::Restrict { error, .. } => {
            format!("cannot restrict {}: {error}", dir.display())
        }
        e => format!("cannot create {}: {}", dir.display(), e.into_io()),
    })
}

/// Replaces `path` with `bytes` by writing `<path>.tmp` beside it, owner-only (`0600`) on Unix, and
/// renaming it into place (SRV-state-stores-contract-pair §1). The mode is set in the open call
/// rather than after the write, so the content is never briefly readable by another local user, and
/// the rename carries the mode with it.
pub fn replace(path: &Path, bytes: &[u8]) -> Result<(), String> {
    write_temp(path, bytes, false)?;
    rename_into_place(&temp_of(path), path)
}

/// [`replace`], and durable: the content reaches the disk before the rename makes it the document,
/// and on Unix the rename reaches it before this returns, so a power loss leaves the old document
/// or the new one, never an empty file or a revocation lost after it was answered. For a record
/// that answers a security decision (SRV-state-stores-contract-pair §1).
pub fn replace_owner_only(path: &Path, bytes: &[u8]) -> Result<(), String> {
    write_temp(path, bytes, true)?;
    rename_into_place(&temp_of(path), path)?;
    sync_dir_of(path)
}

/// Writes `<path>.tmp` owner-only, synced to disk when `durable`.
fn write_temp(path: &Path, bytes: &[u8], durable: bool) -> Result<(), String> {
    use std::io::Write as _;
    let temp = temp_of(path);
    let mut file = create_owner_only(&temp)?;
    file.write_all(bytes)
        .and_then(|()| if durable { file.sync_all() } else { Ok(()) })
        .map_err(|e| format!("cannot write {}: {e}", temp.display()))
}

/// Creates (or truncates) `path` for writing, owner-only (`0600`) on Unix.
///
/// # Errors
/// Returns an error naming the path when it cannot be created.
pub fn create_owner_only(path: &Path) -> Result<std::fs::File, String> {
    if read_only() {
        return Err(written_while_reading(path));
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    options
        .open(path)
        .map_err(|e| format!("cannot write {}: {e}", path.display()))
}

/// Makes a rename into `path`'s directory durable by syncing the directory itself.
#[cfg(unix)]
fn sync_dir_of(path: &Path) -> Result<(), String> {
    let dir = match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir,
        _ => Path::new("."),
    };
    std::fs::File::open(dir)
        .and_then(|dir| dir.sync_all())
        .map_err(|e| format!("cannot persist {}: {e}", path.display()))
}

/// Windows opens no directory as a file to sync, so the rename is left to the filesystem.
#[cfg(not(unix))]
fn sync_dir_of(_path: &Path) -> Result<(), String> {
    Ok(())
}

fn temp_of(path: &Path) -> PathBuf {
    let mut temp = OsString::from(path.as_os_str());
    temp.push(".tmp");
    PathBuf::from(temp)
}

fn rename_into_place(temp: &Path, path: &Path) -> Result<(), String> {
    if read_only() {
        return Err(written_while_reading(path));
    }
    std::fs::rename(temp, path).map_err(|e| format!("cannot persist {}: {e}", path.display()))
}

#[cfg(any(test, feature = "testing"))]
pub mod testing {
    //! The failure the "fails part-way" tests inject into a filesystem adapter.

    use std::path::Path;

    /// Makes every write of the document `path` fail: a directory stands where its temporary
    /// file goes ([`replace`](super::replace)). [`mend`] takes it away.
    pub fn refuse(path: &Path) {
        std::fs::create_dir(super::temp_of(path)).expect("stand in the way of the write");
    }

    /// Takes away what [`refuse`] put beside `path`.
    pub fn mend(path: &Path) {
        std::fs::remove_dir(super::temp_of(path)).expect("clear the way");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Read in place, a data directory changes in no way: a missing directory is read as empty
    /// and not created, a leftover temporary file stays, and a write fails naming its path;
    /// outside, the same calls repair and write as before
    /// (SRV-state-stores-contract-pair §27).
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn a_data_directory_read_in_place_is_not_written() {
        let dir = tempfile::tempdir().expect("tempdir");
        let missing = dir.path().join("hosts");
        let leftover = dir.path().join("enrolment.json.tmp");
        std::fs::write(&leftover, "{").expect("leftover");
        reading_only(|| {
            private_dir(&missing).expect("nothing to create");
            assert_eq!(entries(&missing).expect("empty"), Vec::new());
            assert_eq!(entries(dir.path()).expect("listed"), Vec::new());
            let target = dir.path().join("revocations.json");
            let err = replace(&target, b"[]").expect_err("no write");
            assert!(err.contains("revocations.json"), "{err}");
            assert!(remove_file(&leftover).is_err());
        });
        assert!(!missing.exists(), "not created");
        assert!(leftover.exists(), "the leftover stays");
        assert!(!dir.path().join("revocations.json.tmp").exists());
        entries(dir.path()).expect("listed");
        assert!(!leftover.exists(), "outside, the leftover is removed");
        private_dir(&missing).expect("created");
        assert!(missing.is_dir());
    }

    /// A Server on an empty `data_dir` lays out every directory of
    /// PKG-versions-high-water-mark-floor §23, each owner-only; a file or directory the layout does
    /// not name fails the open naming its path, and a temporary file a crash left beside a document
    /// is removed instead.
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn the_data_directory_has_one_layout_and_no_other() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().join("fleet-data");
        open_data_dir(&root, true).expect("open an empty data directory");
        for name in DIRECTORIES {
            assert!(root.join(name).is_dir(), "{name} was not created");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                let mode = std::fs::metadata(root.join(name))
                    .expect("meta")
                    .permissions()
                    .mode();
                assert_eq!(mode & 0o777, 0o700, "{name} is not owner-only");
            }
        }
        let bucket = dir.path().join("beside-a-bucket");
        open_data_dir(&bucket, false).expect("open");
        assert!(!bucket.join(BLOBS).exists(), "no blobs/ beside a bucket");
        assert!(bucket.join(AGENTS).is_dir());
        std::fs::create_dir(bucket.join(BLOBS)).expect("an older Server's blobs/");
        open_data_dir(&bucket, false).expect("blobs/ is part of the layout, there to copy from");

        std::fs::write(root.join(REVOCATIONS), "[]").expect("list");
        std::fs::write(root.join("enrolment.json.tmp"), "{").expect("leftover");
        open_data_dir(&root, true).expect("the named files are part of the layout");
        assert!(
            !root.join("enrolment.json.tmp").exists(),
            "the leftover is removed"
        );

        for stray in ["base.json", "labels", "revocation", "fleet-packages"] {
            let path = root.join(stray);
            if stray.ends_with(".json") {
                std::fs::write(&path, "{}").expect("write");
            } else {
                std::fs::create_dir(&path).expect("mkdir");
            }
            let error = open_data_dir(&root, true).expect_err("a stray entry is refused");
            assert!(error.contains(stray), "{error}");
            assert!(error.contains("command `migrate`"), "{error}");
            if path.is_dir() {
                std::fs::remove_dir(&path).expect("clean");
            } else {
                std::fs::remove_file(&path).expect("clean");
            }
        }
        std::fs::remove_dir(root.join(AGENTS)).expect("rmdir");
        std::fs::write(root.join(AGENTS), "").expect("a file where a directory belongs");
        assert!(open_data_dir(&root, true).is_err());
    }

    /// The floors' file is part of the layout (PKG-versions-high-water-mark-floor §23): a
    /// `data_dir` that holds it opens.
    /// Verifies: PKG-versions-high-water-mark-floor
    #[test]
    fn the_floors_file_is_part_of_the_layout() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().join("fleet-data");
        open_data_dir(&root, true).expect("open an empty data directory");
        std::fs::write(root.join(PACKAGE_FLOORS), "{}").expect("floors");
        open_data_dir(&root, true).expect("the floors' file is named by the layout");
    }

    /// The file the lock is taken on is part of both layouts, as a file, and no record: a
    /// directory that holds it alone counts as empty.
    /// Verifies: SRV-one-server-per-data-dir
    #[test]
    fn the_locks_file_is_part_of_the_layout_and_no_record() {
        let dir = tempfile::tempdir().expect("tempdir");
        for (name, beside_database) in [("files", false), ("database", true)] {
            let open = |root: &Path| match beside_database {
                false => open_data_dir(root, true),
                true => open_data_dir_beside_database(root),
            };
            let root = dir.path().join(name);
            assert!(is_empty(&root).expect("missing"));
            std::fs::create_dir(&root).expect("mkdir");
            std::fs::write(root.join(LOCK), "").expect("lock file");
            assert!(is_empty(&root).expect("read"));
            open(&root).expect("the layout names it");
            assert!(!is_empty(&root).expect("read"));
            std::fs::remove_file(root.join(LOCK)).expect("remove");
            std::fs::create_dir(root.join(LOCK)).expect("mkdir");
            let error = open(&root).expect_err("a directory in its place");
            assert!(error.contains(LOCK), "{error}");
        }
    }

    /// With the records in PostgreSQL and the blobs as files, `data_dir` holds `blobs/`, and
    /// `audit/` only where an older Server left it as the archive; a record of the filesystem
    /// store found there fails the open naming it and `server-ha migrate-to-postgres`, and anything
    /// else fails as a stray entry.
    /// Verifies: SRV-state-stores-contract-pair, PKG-versions-high-water-mark-floor
    #[test]
    fn a_data_dir_beside_the_database_holds_the_blobs_alone() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().join("fleet-data");
        open_data_dir_beside_database(&root).expect("an empty data directory");
        let made = || {
            let mut made: Vec<String> = std::fs::read_dir(&root)
                .expect("read")
                .map(|entry| {
                    entry
                        .expect("entry")
                        .file_name()
                        .into_string()
                        .expect("utf-8")
                })
                .collect();
            made.sort();
            made
        };
        assert_eq!(made(), [BLOBS], "no audit/ beside the database");
        std::fs::create_dir(root.join(AUDIT)).expect("an archive");
        open_data_dir_beside_database(&root).expect("the archive is kept");
        assert_eq!(made(), [AUDIT, BLOBS]);

        for record in [
            AGENTS,
            CONFIGURATIONS,
            CERTIFICATES,
            REVOCATIONS,
            ENROLMENT,
            PACKAGE_FLOORS,
        ] {
            let path = root.join(record);
            if record.ends_with(".json") {
                std::fs::write(&path, "{}").expect("write");
            } else {
                std::fs::create_dir(&path).expect("mkdir");
            }
            let error = open_data_dir_beside_database(&root).expect_err("a record in files");
            assert!(error.contains(record), "{error}");
            assert!(error.contains("server-ha migrate-to-postgres"), "{error}");
            if path.is_dir() {
                std::fs::remove_dir(&path).expect("clean");
            } else {
                std::fs::remove_file(&path).expect("clean");
            }
        }
        std::fs::write(root.join("notes.txt"), "x").expect("write");
        let error = open_data_dir_beside_database(&root).expect_err("a stray file");
        assert!(error.contains("notes.txt"), "{error}");
    }

    /// Every record is written owner-only, whether or not the write is synced.
    #[cfg(unix)]
    #[test]
    fn a_plain_replace_is_owner_only_too() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("agent.json");
        replace(&path, b"{}").expect("write");
        let mode = std::fs::metadata(&path).expect("meta").permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    /// A durable replace still replaces: the new content under the old name, nothing left beside
    /// it, and on Unix only the owner may read it. That it reached the disk before a power loss is
    /// not observable from a test.
    #[test]
    fn replace_owner_only_replaces_the_document() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("revocations.json");
        replace_owner_only(&path, b"old").expect("first write");
        replace_owner_only(&path, b"new").expect("replace");
        assert_eq!(std::fs::read(&path).expect("read"), b"new");
        assert!(
            !temp_of(&path).exists(),
            "the temporary file was left behind"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&path)
                .expect("metadata")
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }
}
