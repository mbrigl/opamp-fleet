//! The host a client certificate names, and the host one that names none is taken for.
//!
//! A certificate the Server issues names its host (`urn:opamp-fleet:host:<id>`). One an operator
//! provisioned may name none; the Server gives it a host derived from its issuer and serial when it
//! first renews it (SEC-enrolment-bootstrap-or-token §17), and a Gateway binds its Agents to that
//! same host before the renewal (CLT-modes-and-gateway-bounds §15), so the renewal does not move
//! them. [`read`] reads the host a certificate names, on the Server and on a Gateway alike
//! (DEV-client-server-own-repositories §9).

pub mod read;

use sha2::{Digest as _, Sha256};

/// The SAN URI prefix naming the host a certificate was issued to
/// (SEC-enrolment-bootstrap-or-token §17).
pub const HOST_URI_PREFIX: &str = "urn:opamp-fleet:host:";

/// The host derived from a certificate's issuer — the SHA-256 of its DER-encoded name, lowercase
/// hex — and its serial, normalized to lowercase hex without leading zeros: the first 16 bytes of
/// the SHA-256 of `<issuer>\n<serial>`, in the canonical UUID text form.
#[must_use]
pub fn derived(issuer: &str, serial: &str) -> String {
    let digest = Sha256::digest(format!("{issuer}\n{serial}"));
    let hex = hex::encode(&digest[..16]);
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The DER of the one certificate in the PEM `pem`: the base64 between its armour lines,
    /// decoded here, so no PEM reader but `hivevm-pki`'s reads a request in this crate.
    fn der_of(pem: &str) -> Vec<u8> {
        use base64::Engine as _;
        let body: String = pem
            .lines()
            .filter(|line| !line.starts_with("-----"))
            .collect();
        base64::engine::general_purpose::STANDARD
            .decode(body)
            .expect("one PEM block")
    }

    /// The fixed hostless certificate is taken for the example's derived host
    /// (DEV-client-server-own-repositories §16).
    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn the_fixed_hostless_certificate_is_taken_for_the_examples_host() {
        let der = der_of(include_str!("../examples/hostless-certificate.pem"));
        let certificate = hivevm_pki::read::certificate(&der).expect("parses");
        let (issuer, serial) = hivevm_pki::read::id(&certificate);
        assert_eq!(
            derived(&issuer, &serial),
            include_str!("../examples/derived-host.txt")
        );
    }

    /// The same issuer and serial derive the same host, and either one changed derives another.
    /// Verifies: CLT-modes-and-gateway-bounds
    #[test]
    fn a_host_is_derived_from_issuer_and_serial_alone() {
        let host = derived("ab", "1f");
        assert_eq!(host, derived("ab", "1f"));
        assert_ne!(host, derived("ab", "20"));
        assert_ne!(host, derived("ac", "1f"));
        assert_eq!(host.len(), 36);
        assert_eq!(host.matches('-').count(), 4);
    }
}
