//! A bootstrap identity opened from a bootstrap PKCS#12 file, the way the Client's install opens it
//! (SEC-enrolment-bootstrap-or-token §26). The operator tool's `pki p12-extract` opens a file with
//! the same reader (OPS-operator-program-fleetctl §24).

use std::path::Path;

use zeroize::Zeroizing;

use hivevm_pki::pkcs12::pem_block;

/// Why a bootstrap file does not open as an identity (DEV-libraries-packaged-before-published §11).
#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    /// The MAC does not verify under the password: the password is wrong, or the file was changed.
    #[error("the password does not open it")]
    WrongPassword,
    /// The file at `path` does not open, for the error that is its source.
    #[error("{path}")]
    Named {
        /// The file, as the caller names it.
        path: String,
        /// Why it does not open.
        #[source]
        source: crate::pkcs12::file::OpenError,
    },
}

use super::BootstrapIdentity;

/// The identity in `bytes`, the PKCS#12 file at `path`, under `password`, as PEM in memory
/// (SEC-enrolment-bootstrap-or-token §26). The caller reads the file, through no link the service's
/// account placed and at most [`crate::pkcs12::MAX_FILE_BYTES`] of it
/// (CLT-service-accounts-sysusers-network §11).
///
/// # Errors
/// [`OpenError::WrongPassword`] when the password does not open it, and [`OpenError::Named`]
/// naming the file for everything else, with its cause as the source.
pub fn open(path: &Path, bytes: &[u8], password: &str) -> Result<BootstrapIdentity, OpenError> {
    let opened = crate::pkcs12::file::open(bytes, password).map_err(|e| match e {
        crate::pkcs12::file::OpenError::WrongPassword => OpenError::WrongPassword,
        source => OpenError::Named {
            path: path.display().to_string(),
            source,
        },
    })?;
    let mut cert_pem = pem_block("CERTIFICATE", &opened.certificate_der);
    let mut key_pem = pem_block("PRIVATE KEY", &opened.private_key_der);
    Ok(BootstrapIdentity {
        cert_pem: std::mem::take(&mut *cert_pem).into_bytes(),
        // The buffer moves; nothing is copied.
        key_pem: Zeroizing::new(std::mem::take(&mut *key_pem).into_bytes()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The fixed bootstrap file opens under its password to the example's certificate and to the
    /// key that certificate names (DEV-libraries-packaged-before-published §16).
    /// Verifies: SEC-enrolment-bootstrap-or-token
    #[test]
    fn the_fixed_bootstrap_file_opens_to_the_examples_certificate_and_its_key() {
        let bytes = include_bytes!("../../examples/bootstrap.p12");
        let certificate = include_str!("../../examples/bootstrap-certificate.pem");
        let identity = open(Path::new("bootstrap.p12"), bytes, "the example's password")
            .expect("the example opens");
        assert_eq!(identity.cert_pem, certificate.as_bytes());
        let opened = crate::pkcs12::file::open(bytes, "the example's password").expect("opens");
        assert_eq!(
            pem_block("PRIVATE KEY", &opened.private_key_der).as_bytes(),
            identity.key_pem.as_slice()
        );
        let key = rcgen::KeyPair::try_from(opened.private_key_der.as_slice()).expect("a key");
        let (_, parsed) =
            x509_parser::parse_x509_certificate(&opened.certificate_der).expect("parses");
        assert_eq!(
            key.public_key_raw(),
            &*parsed.public_key().subject_public_key.data,
            "the key is the certificate's"
        );
    }

    /// A sealed bootstrap file opens to its certificate and key as PEM under its password; a
    /// wrong password is `WrongPassword`, and anything else is `Named`, naming the file
    /// (SEC-enrolment-bootstrap-or-token §26).
    /// Verifies: SEC-enrolment-bootstrap-or-token
    #[test]
    fn a_bootstrap_file_opens_under_its_password_alone() {
        let key = rcgen::KeyPair::generate().expect("key");
        let cert = rcgen::CertificateParams::new(vec!["bootstrap".to_string()])
            .expect("params")
            .self_signed(&key)
            .expect("cert");
        let path = Path::new("bootstrap.p12");
        let bytes = crate::pkcs12::file::seal(cert.der(), &key.serialize_der(), "twelve chars")
            .expect("sealed");
        assert!(matches!(
            open(path, &bytes, "not the password"),
            Err(OpenError::WrongPassword)
        ));
        let identity = open(path, &bytes, "twelve chars").expect("opens");
        assert_eq!(
            identity.cert_pem,
            pem_block("CERTIFICATE", cert.der()).as_bytes()
        );
        assert_eq!(
            identity.key_pem.as_slice(),
            pem_block("PRIVATE KEY", &key.serialize_der()).as_bytes()
        );
        match open(path, b"not a PKCS#12 file", "twelve chars") {
            Err(OpenError::Named { path, .. }) => assert_eq!(path, "bootstrap.p12"),
            other => panic!("expected Named, got {other:?}"),
        }
    }
}
