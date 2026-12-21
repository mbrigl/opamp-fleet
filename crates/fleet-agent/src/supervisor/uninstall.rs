//! The tombstone an uninstall fills (PKG-uninstall-on-explicit-removal §8 and §9): the installed
//! program, its kept previous version and the kind's `data` root, moved out of the Supervisor's
//! directory into a fresh tombstone beside it. The tombstone is filled under a name no gathering
//! of tombstones takes ([`crate::config::BURYING`]) and renamed to its tombstone name last, so
//! an apply of the Supervisor set that gathers tombstones meanwhile purges none half filled. What
//! moves is moved as it is: a link goes as a link, and what it points to stays.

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

/// The name a tombstone is filled under, for its tombstone name `tomb`: the same nonce under
/// [`crate::config::BURYING`].
pub(crate) fn burying_name(tomb: &str) -> String {
    format!(
        "{}{}",
        crate::config::BURYING,
        &tomb[crate::config::TOMBSTONE.len()..]
    )
}

/// The tombstone name of a tombstone filled under `burying`, which [`crate::config::burying_of`]
/// holds for.
pub(crate) fn tombstone_of_burying(burying: &str) -> String {
    format!(
        "{}{}",
        crate::config::TOMBSTONE,
        &burying[crate::config::BURYING.len()..]
    )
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
            let tomb = crate::config::tombstone_name(supervisor);
            let burying = super::burying_name(&tomb);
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

    /// Fills the tombstone by plain paths; a Supervisor directory that is a link, or resolves
    /// outside `root`, is refused.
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
        if let (Ok(root), Ok(resolved)) = (root.canonicalize(), dir.canonicalize()) {
            if !resolved.starts_with(root) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "the resolved path is outside the supervisors directory",
                ));
            }
        }
        let (tomb, burying) = loop {
            let tomb = crate::config::tombstone_name(supervisor);
            let burying = super::burying_name(&tomb);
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
