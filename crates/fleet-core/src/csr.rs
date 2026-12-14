//! The proofs a certificate signing request carries (CLT-modes-and-gateway-bounds §18, §20 and
//! §21), read through the strict decode and the requested URIs of `hivevm_pki::csr`, on the Server
//! and on a Gateway alike.

use hivevm_pki::csr::requested_uri;

/// The two proofs a certificate signing request may carry: a renewal's
/// (CLT-modes-and-gateway-bounds §18) and an enrolment's (clause 20).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Proof {
    Renewal,
    Bootstrap,
}

impl Proof {
    fn prefix(self) -> &'static str {
        match self {
            Proof::Renewal => crate::renewal::URI_PREFIX,
            Proof::Bootstrap => crate::bootstrap_proof::URI_PREFIX,
        }
    }

    fn other(self) -> Self {
        match self {
            Proof::Renewal => Proof::Bootstrap,
            Proof::Bootstrap => Proof::Renewal,
        }
    }
}

/// What a request that carries both proofs is answered (CLT-modes-and-gateway-bounds §21).
pub const BOTH_PROOFS: &str =
    "the certificate signing request carries both a renewal proof and a bootstrap proof";

/// The encoded `proof` a certificate signing request (DER, from [`hivevm_pki::csr::der`]) carries,
/// or `None` when it carries none: the one reader of a proof, on the Server and on a Gateway
/// alike. Nothing is verified.
///
/// # Errors
/// Returns an error when the request does not parse, and [`BOTH_PROOFS`] when it carries the
/// other proof beside this one.
pub fn proof(csr_der: &[u8], proof: Proof) -> Result<Option<String>, String> {
    let Some(encoded) =
        requested_uri(csr_der, proof.prefix()).map_err(|e| crate::error::pki(&e))?
    else {
        return Ok(None);
    };
    if requested_uri(csr_der, proof.other().prefix())
        .map_err(|e| crate::error::pki(&e))?
        .is_some()
    {
        return Err(BOTH_PROOFS.to_string());
    }
    Ok(Some(encoded))
}

#[cfg(test)]
mod tests {
    use hivevm_pki::csr::der;

    use super::*;
    use crate::bootstrap_proof::URI_PREFIX;

    fn csr(uri: &str) -> String {
        let key = rcgen::KeyPair::generate().expect("key");
        let mut params = rcgen::CertificateParams::new(vec!["edge".to_string()]).expect("params");
        params
            .subject_alt_names
            .push(rcgen::SanType::URI(uri.try_into().expect("uri")));
        params
            .serialize_request(&key)
            .expect("csr")
            .pem()
            .expect("pem")
    }

    /// A request's SAN URI is found by its prefix, and a request without one has none.
    /// Verifies: CLT-modes-and-gateway-bounds
    #[test]
    fn a_requested_uri_is_found_by_its_prefix() {
        let csr = der(csr(&format!("{URI_PREFIX}abc")).as_bytes()).expect("one block");
        assert_eq!(
            requested_uri(&csr, URI_PREFIX).ok(),
            Some(Some("abc".to_string()))
        );
        assert_eq!(
            requested_uri(&csr, crate::renewal::URI_PREFIX).ok(),
            Some(None)
        );
        assert!(requested_uri(b"not der", URI_PREFIX).is_err());
    }

    /// A proof is read by its kind, a request without it has none, and a request that carries
    /// both proofs is refused whichever is asked for (CLT-modes-and-gateway-bounds §21).
    /// Verifies: CLT-modes-and-gateway-bounds
    #[test]
    fn a_request_with_both_proofs_is_refused_whichever_is_read() {
        let renewal = format!("{}renewed", crate::renewal::URI_PREFIX);
        let bootstrap = format!("{URI_PREFIX}enrolled");
        let request = |uris: &[&str]| {
            let key = rcgen::KeyPair::generate().expect("key");
            let mut params =
                rcgen::CertificateParams::new(vec!["edge".to_string()]).expect("params");
            for uri in uris {
                params
                    .subject_alt_names
                    .push(rcgen::SanType::URI((*uri).try_into().expect("uri")));
            }
            let pem = params
                .serialize_request(&key)
                .expect("csr")
                .pem()
                .expect("pem");
            der(pem.as_bytes()).expect("one block")
        };
        let read = |uris: &[&str], kind| proof(&request(uris), kind);
        let found = |text: &str| Ok(Some(text.to_string()));
        assert_eq!(read(&[], Proof::Renewal), Ok(None));
        assert_eq!(read(&[], Proof::Bootstrap), Ok(None));
        assert_eq!(read(&[&renewal], Proof::Renewal), found("renewed"));
        assert_eq!(read(&[&renewal], Proof::Bootstrap), Ok(None));
        assert_eq!(read(&[&bootstrap], Proof::Bootstrap), found("enrolled"));
        assert_eq!(read(&[&bootstrap], Proof::Renewal), Ok(None));
        for kind in [Proof::Renewal, Proof::Bootstrap] {
            assert_eq!(
                read(&[&renewal, &bootstrap], kind),
                Err(BOTH_PROOFS.to_string())
            );
            assert_eq!(
                read(&[&bootstrap, &renewal], kind),
                Err(BOTH_PROOFS.to_string())
            );
        }
        assert!(proof(b"not der", Proof::Bootstrap).is_err());
    }
}
