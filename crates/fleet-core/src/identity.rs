//! A bootstrap certificate and its key as PEM (SEC-bootstrap-certificates-and-enrolment §15).
//! Every key is held in a buffer wiped when it is dropped
//! (SEC-secrets-wiped-client-copies-locked). A value only, so a core module of the Client
//! may name it (DEV-ports-and-adapters); [`pkcs12`] opens one from a file.

pub mod pkcs12;

/// A bootstrap certificate and its key as PEM, held in memory (SEC-bootstrap-certificates-and-enrolment §15), the key in a
/// buffer wiped when it is dropped (SEC-secrets-wiped-client-copies-locked). Its `Debug` names
/// neither.
#[derive(Clone, PartialEq, Eq)]
pub struct BootstrapIdentity {
    pub cert_pem: Vec<u8>,
    pub key_pem: zeroize::Zeroizing<Vec<u8>>,
}

impl std::fmt::Debug for BootstrapIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BootstrapIdentity").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bootstrap identity's `Debug` names neither the certificate nor the key.
    #[test]
    fn a_bootstrap_identity_debug_names_neither_part() {
        let identity = BootstrapIdentity {
            cert_pem: b"cert".to_vec(),
            key_pem: zeroize::Zeroizing::new(b"key".to_vec()),
        };
        assert_eq!(format!("{identity:?}"), "BootstrapIdentity { .. }");
    }
}
