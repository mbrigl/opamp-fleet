//! The list of revoked certificates the Server hands a host marked as a Gateway, and the Gateway
//! reads (SEC-admission-bootstrap-ca-optional §34, CLT-modes-and-gateway-bounds §14): where it is
//! served and the shape of its JSON body. The Server writes the body and the Gateway parses it, so
//! both ends name the same types (DEV-client-server-own-repositories §3).
//!
//! The body is `{"certificates":[{"issuer":…,"serial":…},…]}`: each certificate by the SHA-256 of
//! its issuer's DER-encoded name and its serial in lowercase hex ([`hivevm_pki::read::id`]). The
//! fields are written in this order, which the `ETag` the Server derives from the body depends on.

use serde::{Deserialize, Serialize};

/// Where the Server serves the list, on its Agent plane.
pub const PATH: &str = "/v1/gateway/revocations";

/// The list's body.
#[derive(Debug, Serialize, Deserialize)]
pub struct ListBody {
    /// The revoked certificates.
    pub certificates: Vec<Entry>,
}

/// One revoked certificate.
#[derive(Debug, Serialize, Deserialize)]
pub struct Entry {
    /// The SHA-256 of the issuer's DER-encoded name, in hex.
    pub issuer: String,
    /// The serial, in lowercase hex without leading zeros.
    pub serial: String,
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

    /// The fixed list names both fixed certificates by their issuer and serial, and the list of a
    /// later release reads as the same (DEV-client-server-own-repositories §15 and §16).
    /// Verifies: CLT-modes-and-gateway-bounds
    #[test]
    fn the_fixed_list_names_both_fixed_certificates() {
        let names: Vec<(String, String)> = [
            include_str!("../examples/host-certificate.pem"),
            include_str!("../examples/hostless-certificate.pem"),
        ]
        .into_iter()
        .map(|pem| {
            let der = der_of(pem);
            hivevm_pki::read::id(&hivevm_pki::read::certificate(&der).expect("parses"))
        })
        .collect();
        for text in [
            include_str!("../examples/revocation-list.json"),
            include_str!("../examples/revocation-list-of-a-later-release.json"),
        ] {
            let body: ListBody = serde_json::from_str(text).expect("a list");
            let listed: Vec<(String, String)> = body
                .certificates
                .into_iter()
                .map(|entry| (entry.issuer, entry.serial))
                .collect();
            assert_eq!(listed, names);
        }
    }
}
