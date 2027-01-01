//! Keys, certificate signing requests and X.509 certificates: what a certificate is known by, its
//! issuer and serial as a register or a revocation list names it, the bound on its serial, and the
//! lengths of an ML-DSA-65 public key and signature, in every build.
//!
//! This module is the rule. [`read`] reads it from a certificate with `x509-parser` and checks an
//! Ed25519 signature over a raw public key, and `issue`,
//! only in a build with the feature `issue`, holds what every certificate it makes gets: its serial
//! and how far its life starts before it is signed. [`key`] is a host or CA key of either kind, and
//! [`csr`] decodes a request strictly and reads a URI it asks for. [`ml_dsa`] answers in every
//! build whether the build carries ML-DSA-65, and reads and verifies with an ML-DSA-65 public key;
//! only in a build with `post-quantum` does it read ML-DSA-65 requests and build ML-DSA-65
//! certificates with `x509-cert`. `pkcs12`, only in a build with the feature `pkcs12`, seals a
//! certificate and its key in a PKCS#12 file and opens one. `ending`, only in a build with the
//! feature `ending`, says when a certificate counts as ending and reads its end. `pkcs11`, only in
//! a build with the feature `pkcs11`, reaches a key on a PKCS#11 token and fails with its own
//! `TokenError`. Every other failure is an [`Error`].

// DEV-libraries-packaged-before-published §7, DEV-libraries-packaged-before-published §9;
// SEC-admission-bootstrap-ca-optional,
// SEC-enrolment-bootstrap-or-token §17; SEC-post-quantum-hybrid,
// SEC-post-quantum-hybrid §4.

#![forbid(unsafe_code)]

pub mod csr;
#[cfg(feature = "ending")]
pub mod ending;
mod error;
#[cfg(feature = "issue")]
pub mod issue;
pub mod key;
pub mod ml_dsa;
#[cfg(feature = "pkcs11")]
pub mod pkcs11;
#[cfg(feature = "pkcs12")]
pub mod pkcs12;
pub mod read;

use sha2::{Digest as _, Sha256};

pub use error::Error;

/// The most octets a serial has: RFC 5280 4.1.2.2's 20, so a register or a revocation list that
/// names a certificate by its serial is bounded.
// Q-2.
pub const MAX_SERIAL_OCTETS: usize = 20;

/// The most hex digits a serial has: [`MAX_SERIAL_OCTETS`] of them.
pub const MAX_SERIAL_HEX: usize = 2 * MAX_SERIAL_OCTETS;

/// The length of an ML-DSA-65 public key (FIPS 204, Table 2), in every build.
pub const ML_DSA_65_PUBLIC_KEY_LEN: usize = 1952;

/// The length of an ML-DSA-65 signature (FIPS 204, Table 2), in every build.
pub const ML_DSA_65_SIGNATURE_LEN: usize = 3309;

/// The SHA-256 of a DER-encoded name, hex: how a certificate's issuer and a CA's subject are
/// named, so no text form of a name can fail to match.
#[must_use]
pub fn name_hash(der: &[u8]) -> String {
    hex::encode(Sha256::digest(der))
}

/// A serial as lowercase hex without separators or leading zeros: `00:0A:1b` and `a1b` are one
/// serial.
#[must_use]
pub fn normalize_serial(serial: &str) -> String {
    let hex: String = serial
        .chars()
        .filter(|c| !matches!(c, ':' | ' '))
        .map(|c| c.to_ascii_lowercase())
        .collect();
    let trimmed = hex.trim_start_matches('0');
    if trimmed.is_empty() {
        "0".to_string()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Separators, case and leading zeros do not make another serial; zero stays one digit.
    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn a_serial_is_named_one_way() {
        assert_eq!(normalize_serial("00:0A:1b"), "a1b");
        assert_eq!(normalize_serial("a1b"), "a1b");
        assert_eq!(normalize_serial("00 00"), "0");
    }
}
