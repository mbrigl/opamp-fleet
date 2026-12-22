//! The tombstone an uninstall fills (PKG-uninstall-explicit-until-put-back §8 and §9): the
//! installed program, its kept previous version and the kind's `data` root, moved out of the
//! Supervisor's directory into a fresh tombstone beside it. The tombstone is filled under a name no
//! gathering of tombstones takes ([`crate::config::BURYING`]) and renamed to its tombstone name
//! last, so an apply of the Supervisor set that gathers tombstones meanwhile purges none half
//! filled. What moves is moved as it is: a link goes as a link, and what it points to stays.

use std::io;
use std::path::{Path, PathBuf};

/// Moves each existing `(path, name)` of `items`, beneath the Supervisor directory
/// `supervisor_dir`, into a fresh tombstone beside that directory under `name`, and answers the
/// tombstone's path once it carries its tombstone name. A path that does not exist is passed
/// over. A move that fails still names the tombstone, with what it holds, so a purge or the next
/// start deletes it, and answers the failure.
///
/// # Errors
/// Returns an error when the Supervisors' root cannot be opened, the tombstone cannot be made,
/// or a path cannot be moved.
pub(crate) fn fill_tombstone(
    supervisor_dir: &Path,
    items: &[(PathBuf, &str)],
) -> io::Result<PathBuf> {
    let (Some(root), Some(supervisor)) = (
        supervisor_dir.parent(),
        supervisor_dir.file_name().and_then(|name| name.to_str()),
    ) else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} names no Supervisor directory", supervisor_dir.display()),
        ));
    };
    platform::fill(root, supervisor, items)
}

/// Whether the Supervisor directory `supervisor_dir` holds no program and no `data` root: what an
/// uninstall that ended leaves. Any entry of `program/` counts as a program, except what a staging
/// leaves there, which no uninstall moves: a single program under the staged extension, and a
/// tree's staging directory. An entry that cannot be read counts as held. It reads the disk, so
/// it runs off the asynchronous threads.
pub(crate) fn uninstalled(supervisor_dir: &Path) -> bool {
    let data = supervisor_dir.join(crate::supervisor::host::DATA_DIR);
    let data_gone =
        matches!(std::fs::symlink_metadata(data), Err(e) if e.kind() == io::ErrorKind::NotFound);
    let program_gone = match std::fs::read_dir(supervisor_dir.join(crate::config::PROGRAM_DIR)) {
        Ok(mut entries) => {
            entries.all(|entry| entry.is_ok_and(|entry| staged(Path::new(&entry.file_name()))))
        }
        Err(e) => e.kind() == io::ErrorKind::NotFound,
    };
    data_gone && program_gone
}

/// Whether `name`, an entry of `program/`, is what a staging leaves there
/// (PKG-signed-packages-and-delivery).
fn staged(name: &Path) -> bool {
    name == Path::new(crate::config::STAGING_DIR)
        || name
            .extension()
            .is_some_and(|extension| extension == crate::config::STAGED_EXTENSION)
}

#[cfg(unix)]
mod platform {
    use std::ffi::CString;
    use std::io;
    use std::os::fd::AsRawFd as _;
    use std::os::unix::ffi::OsStrExt as _;
    use std::path::{Path, PathBuf};

    use crate::platform::storage::handle;
    use hivevm_nofollow::at;

    /// Fills the tombstone through handles opened beneath `root`, the Supervisors' root: no
    /// component on the way is followed as a link, and the entry moved is renamed, never
    /// followed.
    pub(super) fn fill(
        root: &Path,
        supervisor: &str,
        items: &[(PathBuf, &str)],
    ) -> io::Result<PathBuf> {
        let root_fd = handle::open_beneath(root, root, at::DIRECTORY, None, handle::own())?;
        let (tomb, burying) = loop {
            let tomb = crate::reconfigure::tombstone_name(supervisor);
            let burying = crate::reconfigure::burying_name(&tomb);
            let taken = |name: &str| -> io::Result<bool> {
                match at::lstat(root_fd.as_raw_fd(), &CString::new(name)?) {
                    Ok(_) => Ok(true),
                    Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
                    Err(e) => Err(e.into()),
                }
            };
            if taken(&tomb)? || taken(&burying)? {
                continue;
            }
            at::mkdir(root_fd.as_raw_fd(), &CString::new(burying.as_str())?, 0o700)?;
            break (tomb, burying);
        };
        let burying_c = CString::new(burying.as_str())?;
        let moved = (|| -> io::Result<()> {
            let fill_fd = at::open(root_fd.as_raw_fd(), &burying_c, at::DIRECTORY)?;
            for (path, name) in items {
                let (Some(parent), Some(leaf)) = (path.parent(), path.file_name()) else {
                    continue;
                };
                let parent_fd =
                    match handle::open_beneath(root, parent, at::DIRECTORY, None, handle::own()) {
                        Ok(fd) => fd,
                        Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                        Err(e) => return Err(e),
                    };
                match at::rename(
                    parent_fd.as_raw_fd(),
                    &CString::new(leaf.as_bytes())?,
                    fill_fd.as_raw_fd(),
                    &CString::new(*name)?,
                ) {
                    Ok(()) => {}
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    Err(e) => {
                        return Err(io::Error::new(
                            e.kind(),
                            format!("cannot move {} aside: {e}", path.display()),
                        ))
                    }
                }
            }
            Ok(())
        })();
        at::rename(
            root_fd.as_raw_fd(),
            &burying_c,
            root_fd.as_raw_fd(),
            &CString::new(tomb.as_str())?,
        )?;
        moved.map(|()| root.join(tomb))
    }
}

#[cfg(not(unix))]
mod platform {
    use std::io;
    use std::path::{Path, PathBuf};

    /// Fills the tombstone by plain paths; a Supervisor directory that is a link, resolves
    /// outside `root`, or cannot be resolved, is refused.
    pub(super) fn fill(
        root: &Path,
        supervisor: &str,
        items: &[(PathBuf, &str)],
    ) -> io::Result<PathBuf> {
        let dir = root.join(supervisor);
        if std::fs::symlink_metadata(&dir)?.file_type().is_symlink() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the supervisor's directory is a link",
            ));
        }
        if !dir.canonicalize()?.starts_with(root.canonicalize()?) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the resolved path is outside the supervisors directory",
            ));
        }
        let (tomb, burying) = loop {
            let tomb = crate::reconfigure::tombstone_name(supervisor);
            let burying = crate::reconfigure::burying_name(&tomb);
            if std::fs::symlink_metadata(root.join(&tomb)).is_ok()
                || std::fs::symlink_metadata(root.join(&burying)).is_ok()
            {
                continue;
            }
            std::fs::create_dir(root.join(&burying))?;
            break (tomb, burying);
        };
        let moved = items.iter().try_for_each(|(path, name)| {
            match std::fs::symlink_metadata(path) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
                Err(e) => return Err(e),
                Ok(_) => {}
            }
            std::fs::rename(path, root.join(&burying).join(name)).map_err(|e| {
                io::Error::new(
                    e.kind(),
                    format!("cannot move {} aside: {e}", path.display()),
                )
            })
        });
        std::fs::rename(root.join(&burying), root.join(&tomb))?;
        moved.map(|()| root.join(tomb))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Supervisor directory beneath a fresh root, holding `program/agent` and `data/state`.
    fn supervisor() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().expect("tempdir");
        let supervisor = dir.path().join("supervisors").join("otel");
        std::fs::create_dir_all(supervisor.join("program")).expect("program/");
        std::fs::write(supervisor.join("program").join("agent"), b"agent").expect("agent");
        std::fs::create_dir_all(supervisor.join("data").join("state")).expect("data/");
        (dir, supervisor)
    }

    fn beside(supervisor: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(supervisor.parent().expect("root"))
            .expect("root")
            .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// The fill ends under a tombstone name, holding what was moved, with no name it was
    /// filled under left; what does not exist is passed over (PKG-uninstall-explicit-until-put-back
    /// §9).
    /// Verifies: PKG-uninstall-explicit-until-put-back
    #[test]
    fn a_filled_tombstone_carries_its_tombstone_name_and_what_moved() {
        let (_dir, supervisor) = supervisor();
        let items = [
            (supervisor.join("program").join("agent"), "program"),
            (
                supervisor.join("program").join("agent.rollback"),
                "previous",
            ),
            (supervisor.join("data"), "data"),
        ];
        let tomb = fill_tombstone(&supervisor, &items).expect("filled");
        let name = tomb.file_name().and_then(|n| n.to_str()).expect("name");
        assert_eq!(crate::config::tombstone_of(name), Some("otel"));
        assert!(tomb.join("program").is_file() && tomb.join("data").join("state").is_dir());
        assert!(!tomb.join("previous").exists());
        assert_eq!(
            beside(&supervisor),
            vec![name.to_string(), "otel".to_string()]
        );
        assert!(uninstalled(&supervisor), "nothing of the package is left");
    }

    /// A move that fails still names the tombstone, so it is deleted, and answers the failure;
    /// what it did not move keeps the Supervisor from counting as uninstalled.
    /// Verifies: PKG-uninstall-explicit-until-put-back
    #[test]
    fn a_failed_move_names_the_tombstone_and_leaves_the_supervisor_installed() {
        let (_dir, supervisor) = supervisor();
        let items = [
            (supervisor.join("data"), "slot"),
            // Two directories under one name: the second cannot move onto the first, which is
            // not empty, on any platform; a Windows rename replaces a file with a directory.
            (supervisor.join("program"), "slot"),
        ];
        let error = fill_tombstone(&supervisor, &items).expect_err("the second move fails");
        assert!(error.to_string().contains("cannot move"), "{error}");
        let names = beside(&supervisor);
        assert!(
            names.iter().all(|n| crate::config::burying_of(n).is_none()),
            "no name it was filled under is left: {names:?}"
        );
        assert!(
            names
                .iter()
                .any(|n| crate::config::tombstone_of(n) == Some("otel")),
            "the tombstone carries its name: {names:?}"
        );
        assert!(
            supervisor.join("program").join("agent").is_file(),
            "the program did not move"
        );
        assert!(!uninstalled(&supervisor), "the program is still there");
    }

    /// What a staging left in `program/` when the Client stopped mid-install, a single program
    /// or a tree, is no installed program: the uninstall does not move it, and it holds no
    /// failure after a reap that deleted the rest (PKG-uninstall-explicit-until-put-back §13).
    /// Verifies: PKG-uninstall-explicit-until-put-back
    #[test]
    fn what_a_staging_left_in_program_holds_no_failure() {
        let (_dir, supervisor) = supervisor();
        let program = supervisor.join(crate::config::PROGRAM_DIR);
        let items = [
            (program.join("agent"), "program"),
            (supervisor.join("data"), "data"),
        ];
        fill_tombstone(&supervisor, &items).expect("filled");
        std::fs::write(program.join("agent.staged"), b"staged").expect("a staged program");
        std::fs::create_dir_all(program.join(".staging").join("bin")).expect("a staged tree");
        assert!(
            uninstalled(&supervisor),
            "only a staging's leftovers are left"
        );

        // What an installed package consists of still holds: a kept previous version.
        std::fs::write(program.join("agent.rollback"), b"previous").expect("previous");
        assert!(
            !uninstalled(&supervisor),
            "the previous version is still there"
        );
    }

    /// The shipped code names the program directory by its constant, `config::PROGRAM_DIR`, so
    /// the place it reads is the one the program is installed in.
    #[test]
    fn the_program_directory_is_named_by_its_constant() {
        let source = include_str!("uninstall.rs");
        let shipped = source
            .split("#[cfg(test)]\nmod tests")
            .next()
            .expect("shipped");
        assert!(!shipped.contains("\"program\""), "a literal names it");
        assert!(shipped.contains("PROGRAM_DIR"));
    }

    /// The second service accepts the tombstone an uninstall fills, and removes what a process
    /// account wrote in it (PKG-uninstall-explicit-until-put-back §9): the same check of the
    /// tombstone's name and owner as for a removed Supervisor's.
    /// Verifies: PKG-uninstall-explicit-until-put-back
    #[cfg(unix)]
    #[test]
    fn the_second_service_accepts_an_uninstalls_tombstone() {
        use std::os::unix::fs::PermissionsExt as _;
        let (_dir, supervisor) = supervisor();
        let state = supervisor.join("data").join("state");
        std::fs::set_permissions(&state, std::fs::Permissions::from_mode(0o2770)).expect("chmod");
        std::fs::write(state.join("written"), b"x").expect("written");
        let items = [
            (supervisor.join("program").join("agent"), "program"),
            (supervisor.join("data"), "data"),
        ];
        let tomb = fill_tombstone(&supervisor, &items).expect("filled");
        let shared = crate::platform::storage::handle::shared_for_writing(&tomb).expect("shared");
        assert_eq!(shared, vec![PathBuf::from("data/state")]);
        // SAFETY: getuid(2) cannot fail and touches no memory.
        let uid = unsafe { libc::getuid() };
        crate::supervisor::channel::purge(uid, "otel", &tomb, &shared).expect("accepted");
        assert!(!tomb.join("data").join("state").join("written").exists());
    }
}
