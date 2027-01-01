//! The password a password file holds: its first line, read within a bound through the reader the
//! program hands in, into a buffer wiped when it is dropped. The program hands in how the file is
//! read, so it reads the file through no link at the directories it names.

// CLT-service-accounts-sysusers-network §11, SEC-enrolment-bootstrap-or-token §29,
// SEC-client-secrets-kept-close, DEV-libraries-packaged-before-published §10 and §11.

use std::path::{Path, PathBuf};

/// The most bytes a password file may hold: a file of more is refused.
pub const MAX_FILE_BYTES: u64 = 4096;

/// Why a password file gives no password. Each names the option that named the file, as `flag`.
#[derive(Debug, thiserror::Error)]
pub enum PasswordError {
    /// The reader could not read the file; its error is the source.
    #[error("{flag}")]
    Read {
        flag: String,
        #[source]
        source: crate::Error,
    },
    /// The file holds more than [`MAX_FILE_BYTES`].
    #[error("{flag} {}: larger than {MAX_FILE_BYTES} bytes", path.display())]
    TooLarge { flag: String, path: PathBuf },
    /// The file is not UTF-8 text.
    #[error("{flag} {}: not UTF-8 text", path.display())]
    NotUtf8 { flag: String, path: PathBuf },
    /// The file's first line is empty.
    #[error("{flag} {}: its first line is empty", path.display())]
    Empty { flag: String, path: PathBuf },
}

/// The password a password file holds: its first line, without its `\n` or `\r\n` and without a
/// leading UTF-8 byte order mark.
/// The file is read once, by `read`, with [`MAX_FILE_BYTES`] as its bound, and left as it is; a
/// file of more is refused here too. `flag` is the option that named it, for the error. The
/// password is held in a buffer wiped when it is dropped.
///
/// # Errors
/// Returns an error naming the flag when `read` fails, the file is too large, or its first line
/// is empty or not UTF-8.
pub fn read_password_file(
    path: &Path,
    flag: &str,
    read: impl FnOnce(&Path, u64) -> Result<zeroize::Zeroizing<Vec<u8>>, crate::Error>,
) -> Result<zeroize::Zeroizing<String>, PasswordError> {
    let bytes = read(path, MAX_FILE_BYTES).map_err(|source| PasswordError::Read {
        flag: flag.to_string(),
        source,
    })?;
    let named = || (flag.to_string(), path.to_path_buf());
    if bytes.len() as u64 > MAX_FILE_BYTES {
        let (flag, path) = named();
        return Err(PasswordError::TooLarge { flag, path });
    }
    let Ok(text) = std::str::from_utf8(&bytes) else {
        let (flag, path) = named();
        return Err(PasswordError::NotUtf8 { flag, path });
    };
    // A byte order mark an editor wrote is no part of the password.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let line = text.split('\n').next().unwrap_or_default();
    let line = line.strip_suffix('\r').unwrap_or(line);
    if line.is_empty() {
        let (flag, path) = named();
        return Err(PasswordError::Empty { flag, path });
    }
    Ok(zeroize::Zeroizing::new(line.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The file at `path`, read whole, as a test reads it.
    fn read(path: &Path, limit: u64) -> Result<zeroize::Zeroizing<Vec<u8>>, crate::Error> {
        crate::read(path, limit)
    }

    /// [`read_password_file`] with the test's reader.
    fn read_password(path: &Path, flag: &str) -> Result<zeroize::Zeroizing<String>, String> {
        read_password_file(path, flag, read).map_err(|e| e.to_string())
    }

    /// The password is the file's first line without its line ending; an empty first line, a
    /// missing file and a file over 4 KiB are refused, naming the flag
    /// (SEC-enrolment-bootstrap-or-token §29).
    /// Verifies: SEC-enrolment-bootstrap-or-token
    #[test]
    fn a_password_file_gives_its_first_line_and_refuses_the_rest() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("pass");
        for (content, expected) in [
            ("secret password\n", "secret password"),
            ("secret password\r\nsecond line\n", "secret password"),
            ("secret password", "secret password"),
        ] {
            std::fs::write(&file, content).expect("write");
            let read = read_password(&file, "--password-file").expect("read");
            assert_eq!(read.as_str(), expected);
        }
        std::fs::write(&file, "\nsecret").expect("write");
        let refused = read_password(&file, "--password-file").expect_err("empty");
        assert!(refused.contains("--password-file"), "{refused}");
        assert!(read_password(&dir.path().join("none"), "--password-file").is_err());
        std::fs::write(&file, "x".repeat(4097)).expect("write");
        assert!(
            read_password(&file, "--password-file").is_err(),
            "over 4 KiB"
        );
    }

    /// A UTF-8 byte order mark before the first line is no part of the password, as
    /// `install.ps1` reads the file with `-Encoding UTF8` (CLT-proxy-tunnel-in-fleet-transport
    /// §10).
    /// Verifies: CLT-proxy-tunnel-in-fleet-transport
    #[test]
    fn a_byte_order_mark_is_no_part_of_the_password() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("pass");
        std::fs::write(&file, "\u{feff}pässwort\r\n").expect("write");
        assert_eq!(
            read_password(&file, "--proxy-password-file")
                .expect("read")
                .as_str(),
            "pässwort"
        );
    }
}
