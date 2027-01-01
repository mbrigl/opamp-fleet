//! The bootstrap certificate as a password-protected PKCS#12 file
//! (SEC-enrolment-bootstrap-or-token): what the Server writes when an operator issues a bootstrap
//! certificate with a password, and what the Client enrols with.
//!
//! One file holds one private key and the one certificate it belongs to, nothing else — neither the
//! bootstrap CA nor the server CA (SEC-enrolment-bootstrap-or-token §4 and §6). Both are encrypted
//! with PBES2 (PBKDF2-HMAC-SHA-256, AES-256-CBC) and the file carries an HMAC-SHA-256 MAC, each at
//! [`ITERATIONS`].
//!
//! This module is the rule — the name, the bounds, the password — and [`file`](mod@file) writes and
//! reads the file with `p12-keystore`, the one technology here.

pub mod file;

/// The name of the file, wherever it lies: in the Server's download and beside the Client's
/// program (SRV-state-stores-contract-pair §11 and SEC-enrolment-bootstrap-or-token §25).
pub const FILE_NAME: &str = "bootstrap.p12";

/// The largest file the Client reads (SEC-enrolment-bootstrap-or-token §26). A bootstrap
/// certificate and its P-256 key make about 2 KiB.
pub const MAX_FILE_BYTES: u64 = 64 * 1024;

/// The shortest password the Server takes where one is chosen, when a bootstrap certificate is
/// issued (SEC-enrolment-bootstrap-or-token §5). A file issued before opens with the password it
/// was issued under.
pub const MIN_PASSWORD_CHARS: usize = 8;

/// The longest password the Server takes (SEC-enrolment-bootstrap-or-token §5).
pub const MAX_PASSWORD_CHARS: usize = 128;

/// The PBKDF2 iterations of the encryption, and those of the MAC
/// (SEC-enrolment-bootstrap-or-token §4).
pub const ITERATIONS: u32 = 600_000;

/// The friendly name and local key id the key and its certificate share inside the file.
pub const ALIAS: &str = "bootstrap";

/// Why a password is not one the Server takes (DEV-libraries-packaged-before-published §11).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PasswordError {
    /// Fewer than [`MIN_PASSWORD_CHARS`] or more than [`MAX_PASSWORD_CHARS`] characters.
    #[error("password must be {MIN_PASSWORD_CHARS} to {MAX_PASSWORD_CHARS} characters")]
    Length,
    /// A control character.
    #[error("password must not carry a control character")]
    Control,
}

/// Whether `password` is one the Server takes: 8 to 128 characters without a control character.
///
/// # Errors
/// Returns the rule it breaks, whose words are the `400` text.
pub fn check_password(password: &str) -> Result<(), PasswordError> {
    let chars = password.chars().count();
    if !(MIN_PASSWORD_CHARS..=MAX_PASSWORD_CHARS).contains(&chars) {
        return Err(PasswordError::Length);
    }
    if password.chars().any(char::is_control) {
        return Err(PasswordError::Control);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Verifies: SEC-enrolment-bootstrap-or-token
    #[test]
    fn a_password_is_eight_to_128_characters_without_control_characters() {
        let too_short = "seven c";
        assert_eq!(too_short.chars().count(), 7);
        assert_eq!(
            check_password(too_short).map_err(|e| e.to_string()),
            Err("password must be 8 to 128 characters".to_string())
        );
        assert!(check_password("eight ch").is_ok());
        assert!(
            check_password(&"ä".repeat(128)).is_ok(),
            "characters, not bytes"
        );
        assert_eq!(
            check_password(&"a".repeat(129)).map_err(|e| e.to_string()),
            Err("password must be 8 to 128 characters".to_string())
        );
        assert_eq!(
            check_password("eight\tch").map_err(|e| e.to_string()),
            Err("password must not carry a control character".to_string())
        );
    }
}
