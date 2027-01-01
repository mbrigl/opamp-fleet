//! Turning a verified artifact into a runnable program on disk.
//!
//! The Client installs programs in two quite different ways: a Managed Process is replaced by a
//! Supervisor that outlives it (PKG-signed-packages-and-delivery), and the Client's own binary is
//! staged beside the running version and reached by a restart (CLT-self-update-one-lifecycle).
//! Those two lifecycles are genuinely different and stay where they are — `supervisor::process`
//! owns the first, [`crate::packages::update`] the second.
//!
//! What they share is the step in the middle, and they shared it by writing it twice: unpack the
//! artifact — raw bytes or an archive holding the program (PKG-signed-packages-and-delivery) — to a
//! path, make the result executable, and cope with the kernel refusing to exec a file that was
//! written moments ago. That is what lives here, so each rule is stated once.

use std::path::Path;
use std::time::Duration;

use tracing::info;

/// How many times an exec that failed with [`is_text_file_busy`] is worth retrying.
///
/// The window is a fork racing an exec, so it closes in microseconds; ten tries at
/// [`BUSY_DELAY`] is half a second of patience for a condition that normally clears on the first
/// retry, and still bounded enough that a genuinely stuck file fails rather than hangs.
pub const BUSY_RETRIES: u32 = 10;

/// How long to wait between the retries [`BUSY_RETRIES`] allows.
pub const BUSY_DELAY: Duration = Duration::from_millis(50);

/// `ETXTBSY`: the file cannot be executed because someone holds it open for writing.
///
/// Both callers hit this for the same reason, and it is not a fault of the artifact. A binary
/// written moments ago cannot be exec'd while any process still holds it open for writing —
/// including a child another thread of this Client forked for its own spawn, which inherits the
/// descriptor until it execs. It is transient, so both callers retry briefly rather than condemning
/// a binary that is perfectly good.
///
/// Unix-only as a condition: Windows fails a write to a running image instead, at a different point
/// and with a different remedy, so there is nothing to detect here.
pub fn is_text_file_busy(error: &std::io::Error) -> bool {
    #[cfg(unix)]
    {
        error.raw_os_error() == Some(libc::ETXTBSY)
    }
    #[cfg(not(unix))]
    {
        let _ = error;
        false
    }
}

/// Makes `path` executable.
///
/// Whatever put the bytes there, the mode is ours to set: a downloaded artifact carries the
/// download's permissions, a written one the process umask, and an unpacked one whatever the person
/// who built the archive happened to have. None of those is a decision about whether this program
/// may run.
///
/// A no-op off Unix, where executability is not a file mode.
///
/// # Errors
/// Returns an error when the mode cannot be set.
pub fn make_executable(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("cannot make {} executable: {e}", path.display()))?;
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(())
}

/// What the Client says of an encrypted archive opened without a key: the setting an operator
/// fixes, `[packages] archive_key` (PKG-signed-packages-and-delivery). The operator tool words it
/// alike, in its own code: the words are no contract between them.
const ARCHIVE_KEY_REQUIRED: &str =
    "the archive is encrypted; set [packages] archive_key in supervisor.toml";

/// What the Client says of an archive the key does not open, or a damaged one.
const ARCHIVE_KEY_WRONG: &str =
    "cannot open the archive — [packages] archive_key is wrong, or the archive is damaged";

/// What the Client says when an artifact is not unpacked: the archive's own words, but where the
/// key is at fault, which names the setting an operator fixes, `[packages] archive_key`
/// (PKG-signed-packages-and-delivery, DEV-libraries-packaged-before-published §4).
pub fn unpack_error(error: hivevm_archive::ArchiveError) -> String {
    use hivevm_archive::ArchiveError;
    match error {
        ArchiveError::KeyRequired => ARCHIVE_KEY_REQUIRED.to_string(),
        ArchiveError::WrongKey => ARCHIVE_KEY_WRONG.to_string(),
        ArchiveError::EncryptedZipMember(name) => format!(
            "the archive holds an encrypted member ({name:?}) — an encrypted artifact is a .7z with \
             [packages] archive_key, not a zip"
        ),
        other => crate::error::with_causes(&other),
    }
}

/// Writes the program held by `artifact` to `dest` and makes it executable.
///
/// The artifact is the program itself or an archive holding it under `member`
/// (PKG-signed-packages-and-delivery), decided by the leading bytes rather than by a file name.
/// `dest` is overwritten if it exists; its parent directory must already be there.
///
/// This writes one file and nothing else — no staging, no rename, no rollback. Where the bytes end
/// up and what is done with them afterwards is the caller's, because that is exactly where the two
/// install lifecycles differ.
///
/// # Errors
/// Returns an error when the artifact cannot be read, is an archive without `member`, cannot be
/// written to `dest`, or cannot be made executable.
pub fn write_program(
    artifact: &Path,
    dest: &Path,
    member: &str,
    archive_key: Option<&str>,
) -> Result<(), String> {
    let mut out =
        std::fs::File::create(dest).map_err(|e| format!("cannot write {}: {e}", dest.display()))?;

    match hivevm_archive::detect(artifact).map_err(unpack_error)? {
        hivevm_archive::Kind::Raw => {
            let mut source = std::fs::File::open(artifact)
                .map_err(|e| format!("cannot read {}: {e}", artifact.display()))?;
            std::io::copy(&mut source, &mut out)
                .map_err(|e| format!("cannot write {}: {e}", dest.display()))?;
        }
        hivevm_archive::Kind::TarGz | hivevm_archive::Kind::SevenZ | hivevm_archive::Kind::Zip => {
            let written = hivevm_archive::extract(artifact, member, &mut out, archive_key)
                .map_err(unpack_error)?;
            info!(archive = %artifact.display(), member = %member, bytes = written, "unpacked the program from the archive");
        }
    }
    // The handle has to go before the mode is set and before anyone execs what was written.
    drop(out);

    make_executable(dest)
}

#[cfg(test)]
mod tests {
    use super::unpack_error;
    use hivevm_archive::ArchiveError;

    /// An archive opened without its key, and one the key does not open, are said in the words
    /// of today.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn an_archive_it_cannot_open_is_said_in_the_words_of_today() {
        assert_eq!(
            unpack_error(hivevm_archive::ArchiveError::KeyRequired),
            "the archive is encrypted; set [packages] archive_key in supervisor.toml"
        );
        assert_eq!(
            unpack_error(hivevm_archive::ArchiveError::WrongKey),
            "cannot open the archive — [packages] archive_key is wrong, or the archive is damaged"
        );
    }

    // The library names no setting; the Client's message names the one an operator fixes.
    #[test]
    fn a_key_fault_names_the_archive_key_setting() {
        for error in [
            ArchiveError::KeyRequired,
            ArchiveError::WrongKey,
            ArchiveError::EncryptedZipMember("bin/app".into()),
        ] {
            let message = unpack_error(error);
            assert!(message.contains("[packages] archive_key"), "{message}");
        }
        let other = ArchiveError::Refused("a member climbs out".into());
        let text = other.to_string();
        assert_eq!(unpack_error(other), text);
    }
}
