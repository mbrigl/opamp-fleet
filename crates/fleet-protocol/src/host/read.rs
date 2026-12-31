//! The host a certificate names, read with `x509-parser` from a certificate `hivevm_pki::read`
//! took: the adapter the Server's admission and a Gateway's downstream admission read it through,
//! beside the rule in [`super`] (DEV-client-server-own-repositories §9).

use x509_parser::prelude::X509Certificate;

use super::HOST_URI_PREFIX;

/// The host a certificate names (`urn:opamp-fleet:host:<id>`), if it names one: the first SAN URI
/// with [`HOST_URI_PREFIX`].
#[must_use]
pub fn host(certificate: &X509Certificate<'_>) -> Option<String> {
    let san = certificate.subject_alternative_name().ok()??;
    san.value.general_names.iter().find_map(|name| match name {
        x509_parser::extensions::GeneralName::URI(uri) => {
            uri.strip_prefix(HOST_URI_PREFIX).map(str::to_string)
        }
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use hivevm_pki::name_hash;
    use hivevm_pki::read::{certificate, id};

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

    /// The fixed certificate names its host, and the fixed hostless one names none
    /// (DEV-client-server-own-repositories §16).
    /// Verifies: CLT-modes-and-gateway-bounds
    #[test]
    fn the_fixed_certificate_names_the_examples_host() {
        let der = der_of(include_str!("../../examples/host-certificate.pem"));
        let (_, certificate) = x509_parser::parse_x509_certificate(&der).expect("parses");
        assert_eq!(
            host(&certificate).as_deref(),
            Some(include_str!("../../examples/host.txt"))
        );
        let der = der_of(include_str!("../../examples/hostless-certificate.pem"));
        let (_, certificate) = x509_parser::parse_x509_certificate(&der).expect("parses");
        assert_eq!(host(&certificate), None);
    }

    /// The host is the first SAN URI with the prefix; the id is the issuer's hash and the serial
    /// without leading zeros.
    /// Verifies: SEC-enrolment-bootstrap-or-token
    #[test]
    fn a_certificate_is_known_by_its_host_issuer_and_serial() {
        let key = rcgen::KeyPair::generate().expect("key");
        let mut params = rcgen::CertificateParams::new(Vec::<String>::new()).expect("params");
        for uri in [
            "urn:other:x",
            "urn:opamp-fleet:host:edge-01",
            "urn:opamp-fleet:host:b",
        ] {
            params
                .subject_alt_names
                .push(rcgen::SanType::URI(uri.try_into().expect("uri")));
        }
        params.serial_number = Some(rcgen::SerialNumber::from_slice(&[0x00, 0x0a, 0x1b]));
        let der = params.self_signed(&key).expect("cert").der().to_vec();
        let parsed = certificate(&der).expect("taken");
        assert_eq!(host(&parsed).as_deref(), Some("edge-01"));
        let (issuer, serial) = id(&parsed);
        assert_eq!(issuer, name_hash(parsed.issuer().as_raw()));
        assert_eq!(serial, "a1b");
    }
}
