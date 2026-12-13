//! The password a password file holds, read the way the Client's own setup reads one; the operator
//! tool reads the operator's password files with it too. The program hands in how the file is
//! read, so this module opens no file itself: the Client and the tool read it through no link
//! (CLT-accounts-network-and-sysusers §11).

use std::path::Path;

/// The most bytes a password file may hold: a file of more is refused
/// (CLT-accounts-network-and-sysusers §11).
pub const MAX_FILE_BYTES: u64 = 4096;

/// The password a password file holds: its first line, without its `\n` or `\r\n` and without a
/// leading UTF-8 byte order mark (SEC-bootstrap-certificates-and-enrolment §18).
/// The file is read once, by `read`, with [`MAX_FILE_BYTES`] as its bound, and left as it is; a
/// file of more is refused here too. `flag` is the option that named it, such as the Client's
/// `--bootstrap-password-file`, for the error. The password is held in a buffer wiped when it is
/// dropped (SEC-secrets-wiped-client-copies-locked).
///
/// # Errors
/// Returns an error naming the flag when `read` fails, the file is too large, or its first line
/// is empty or not UTF-8.
pub fn read_password_file<E: std::fmt::Display>(
    path: &Path,
    flag: &str,
    read: impl FnOnce(&Path, u64) -> Result<zeroize::Zeroizing<Vec<u8>>, E>,
) -> Result<zeroize::Zeroizing<String>, String> {
    let bytes = read(path, MAX_FILE_BYTES).map_err(|e| format!("{flag}: {e}"))?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(format!(
            "{flag} {}: larger than {MAX_FILE_BYTES} bytes",
            path.display()
        ));
    }
    let text = std::str::from_utf8(&bytes)
        .map_err(|_| format!("{flag} {}: not UTF-8 text", path.display()))?;
    // A byte order mark an editor wrote is no part of the password.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let line = text.split('\n').next().unwrap_or_default();
    let line = line.strip_suffix('\r').unwrap_or(line);
    if line.is_empty() {
        return Err(format!(
            "{flag} {}: its first line is empty",
            path.display()
        ));
    }
    Ok(zeroize::Zeroizing::new(line.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The file at `path`, read whole, as a test reads it.
    fn read(path: &Path, _limit: u64) -> std::io::Result<zeroize::Zeroizing<Vec<u8>>> {
        std::fs::read(path).map(zeroize::Zeroizing::new)
    }

    /// [`read_password_file`] with the test's reader.
    fn read_password(path: &Path, flag: &str) -> Result<zeroize::Zeroizing<String>, String> {
        read_password_file(path, flag, read)
    }

    /// The password is the file's first line without its line ending; an empty first line, a
    /// missing file and a file over 4 KiB are refused, naming the flag (SEC-bootstrap-certificates-and-enrolment §18).
    /// Verifies: SEC-bootstrap-certificates-and-enrolment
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
