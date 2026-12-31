//! The proof an enrolment request carries (CLT-modes-and-gateway-bounds): the bootstrap certificate
//! it enrols with, and a signature made with that certificate's key over the new key. The Server
//! reads which bootstrap certificate a request rests on from the proof, so a request holds over any
//! hop — a Gateway in between included (CLT-modes-and-gateway-bounds).
//!
//! It has the renewal proof's shape (CLT-modes-and-gateway-bounds §18): a requested SAN URI,
//! [`URI_PREFIX`] and the base64url (no padding) of [`encode`]'s bytes, with a statement of its own
//! so that neither proof can stand for the other.

pub use crate::renewal::{decode, encode};

/// The SAN URI prefix of a bootstrap proof.
pub const URI_PREFIX: &str = "urn:opamp-fleet:bootstrap:v1:";

/// What the bootstrap key signs: a fixed prefix and the SHA-256 of the new key's
/// SubjectPublicKeyInfo, in lowercase hex.
#[must_use]
pub fn statement(new_key_sha256: &[u8]) -> Vec<u8> {
    crate::renewal::statement_of("opamp-fleet-bootstrap-v1", new_key_sha256)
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

    /// The proof of the fixed request `pem`, decoded: the certificate it rests on and the
    /// signature over the new key, which this checks against `statement`.
    fn the_proof_of(
        pem: &str,
        kind: crate::csr::Proof,
        statement: fn(&[u8]) -> Vec<u8>,
    ) -> Vec<u8> {
        use base64::Engine as _;
        use sha2::Digest as _;
        use x509_parser::prelude::FromDer as _;
        let request = hivevm_pki::csr::der(pem.as_bytes()).expect("one request");
        let encoded = crate::csr::proof(&request, kind)
            .expect("reads")
            .expect("a proof");
        let content = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(encoded)
            .expect("base64url");
        let (certificate, signature) = decode(&content).expect("decodes");
        let (_, csr) =
            x509_parser::certification_request::X509CertificationRequest::from_der(&request)
                .expect("parses");
        let new_key = sha2::Sha256::digest(csr.certification_request_info.subject_pki.raw);
        let parsed = hivevm_pki::read::certificate(certificate).expect("a certificate");
        hivevm_pki::read::verify(parsed.public_key(), &statement(&new_key), signature)
            .expect("the proof's signature verifies");
        certificate.to_vec()
    }

    /// The fixed enrolment request rests on the fixed hostless certificate, and its key signed the
    /// request's new key under the bootstrap statement (DEV-client-server-own-repositories §16).
    /// Verifies: CLT-modes-and-gateway-bounds
    #[test]
    fn the_fixed_enrolment_request_proves_its_bootstrap_certificate() {
        assert_eq!(
            the_proof_of(
                include_str!("../examples/bootstrap-request.pem"),
                crate::csr::Proof::Bootstrap,
                statement
            ),
            der_of(include_str!("../examples/hostless-certificate.pem"))
        );
    }

    /// Verifies: CLT-modes-and-gateway-bounds, SEC-admission-bootstrap-ca-optional
    #[test]
    fn a_proof_round_trips_and_a_torn_one_does_not_parse() {
        let content = encode(b"cert", b"sig");
        assert_eq!(decode(&content), Some((&b"cert"[..], &b"sig"[..])));
        assert_eq!(decode(&content[..6]), None);
        assert_eq!(
            statement(&[0xab]),
            b"opamp-fleet-bootstrap-v1\nab\n".to_vec()
        );
    }

    /// The bootstrap proof's statement is not the renewal proof's, for the same key: a signature
    /// over one never verifies as the other.
    /// Verifies: CLT-modes-and-gateway-bounds
    #[test]
    fn its_statement_differs_from_the_renewal_proofs() {
        let key = [0x01, 0xfe];
        assert_ne!(statement(&key), crate::renewal::statement(&key));
        assert_ne!(URI_PREFIX, crate::renewal::URI_PREFIX);
        assert!(!URI_PREFIX.starts_with(crate::renewal::URI_PREFIX));
    }
}
