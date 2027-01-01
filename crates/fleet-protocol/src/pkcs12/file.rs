//! The bootstrap PKCS#12 file (SEC-enrolment-bootstrap-or-token §4 and §26), sealed and
//! opened by the codec of `hivevm-pki` under this project's rules: [`ITERATIONS`] for the
//! encryption and the MAC, and [`MAX_FILE_BYTES`] as the most a file holds
//! (DEV-libraries-packaged-before-published §4). The codec holds every file to the family of clause
//! 4
//! before
//! anything is decrypted.

use hivevm_pki::pkcs12::Identity;

use super::{ALIAS, ITERATIONS, MAX_FILE_BYTES};

/// Why a bootstrap file is not sealed (DEV-libraries-packaged-before-published §11).
#[derive(Debug, thiserror::Error)]
pub enum SealError {
    /// `hivevm-pki` cannot read the certificate or the key, or cannot write the file.
    #[error(transparent)]
    Pki(#[from] hivevm_pki::Error),
}

/// Why a bootstrap file does not open (DEV-libraries-packaged-before-published §11): the kinds of
/// `hivevm-pki`'s codec.
#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    /// The MAC does not verify under the password: the password is wrong, or the file was changed.
    #[error("the password does not open it")]
    WrongPassword,
    /// The file, or its private key, does not parse. `what` says which; the parser's error is the
    /// [`source`](std::error::Error::source).
    #[error("{what}")]
    Unreadable {
        /// What does not parse.
        what: &'static str,
        /// The parser's error.
        #[source]
        error: Box<dyn std::error::Error + Send + Sync>,
    },
    /// Anything else — too large, no MAC, an unsupported scheme, not one key with its certificate.
    /// It carries what is wrong, which the message is.
    #[error("{0}")]
    Invalid(String),
}

impl From<hivevm_pki::pkcs12::OpenError> for OpenError {
    fn from(error: hivevm_pki::pkcs12::OpenError) -> Self {
        use hivevm_pki::pkcs12::OpenError as Pki;
        match error {
            Pki::WrongPassword => OpenError::WrongPassword,
            Pki::Unreadable { what, error } => OpenError::Unreadable { what, error },
            Pki::Invalid(why) => OpenError::Invalid(why),
        }
    }
}

/// The bootstrap file of a certificate and its key, both DER — the key PKCS#8 — under `password`,
/// at [`ITERATIONS`].
///
/// # Errors
/// Returns an error when the certificate or the key cannot be read, or the file cannot be written.
pub fn seal(
    certificate_der: &[u8],
    private_key_der: &[u8],
    password: &str,
) -> Result<Vec<u8>, SealError> {
    Ok(hivevm_pki::pkcs12::seal(
        certificate_der,
        private_key_der,
        ALIAS,
        password,
        ITERATIONS,
    )?)
}

/// The certificate and key in the bootstrap file `bytes`, under `password`
/// (SEC-enrolment-bootstrap-or-token §26). A file over [`MAX_FILE_BYTES`] is refused
/// before it is parsed.
///
/// # Errors
/// [`OpenError::WrongPassword`] when the MAC fails, and [`OpenError::Invalid`] for everything else
/// the codec refuses.
pub fn open(bytes: &[u8], password: &str) -> Result<Identity, OpenError> {
    Ok(hivevm_pki::pkcs12::open(bytes, password, MAX_FILE_BYTES)?)
}

#[cfg(test)]
mod tests {
    use der::Decode as _;
    use p12_keystore::{
        Certificate, KeyStore, KeyStoreEntry, MacAlgorithm, PrivateKey, PrivateKeyChain,
    };
    use zeroize::Zeroizing;

    use super::*;

    fn pair(name: &str) -> (Vec<u8>, Vec<u8>) {
        let key = rcgen::KeyPair::generate().expect("key");
        let certificate = rcgen::CertificateParams::new(vec![name.to_string()])
            .expect("params")
            .self_signed(&key)
            .expect("certificate");
        (certificate.der().to_vec(), key.serialize_der())
    }

    const PASSWORD: &str = "correct horse battery";

    /// Verifies: SEC-enrolment-bootstrap-or-token
    #[test]
    fn a_sealed_file_opens_under_its_password_to_exactly_the_certificate_and_its_key() {
        let (certificate, key) = pair("bootstrap");
        let file = seal(&certificate, &key, PASSWORD).expect("sealed");
        let opened = open(&file, PASSWORD).expect("opened");
        assert_eq!(opened.certificate_der, certificate);
        assert_eq!(*opened.private_key_der, key);
        assert!(matches!(
            open(&file, "a wrong password"),
            Err(OpenError::WrongPassword)
        ));
        assert!(
            !format!("{opened:?}").contains(&format!("{:?}", &key[..8])),
            "Debug names no key"
        );
    }

    /// A file the code before this crate held sealed, the fixed `bootstrap.p12`, opens here; and a
    /// file sealed here opens through the call the code before made, `hivevm-pki`'s `open` within
    /// [`MAX_FILE_BYTES`], to the same certificate and key, so a file written by either opens in
    /// the other (SEC-enrolment-bootstrap-or-token §26).
    /// Verifies: SEC-enrolment-bootstrap-or-token
    #[test]
    fn a_file_sealed_here_opens_as_the_code_before_opened_one() {
        let password = "the example's password";
        let example = open(include_bytes!("../../examples/bootstrap.p12"), password)
            .expect("the fixed file opens");
        let sealed =
            seal(&example.certificate_der, &example.private_key_der, password).expect("seal");
        let reopened =
            hivevm_pki::pkcs12::open(&sealed, password, MAX_FILE_BYTES).expect("it opens");
        assert_eq!(reopened.certificate_der, example.certificate_der);
        assert_eq!(*reopened.private_key_der, *example.private_key_der);
    }

    /// The key a file opens to is held in a buffer wiped when it is dropped: were it a plain
    /// buffer again, this would not compile.
    /// Verifies: SEC-client-secrets-kept-close
    #[test]
    fn the_key_a_file_opens_to_is_held_in_a_zeroizing_buffer() {
        fn key_of(identity: Identity) -> Zeroizing<Vec<u8>> {
            identity.private_key_der
        }
        let opens: fn(&[u8], &str) -> Result<Identity, OpenError> = open;
        assert!(matches!(
            opens(b"", PASSWORD),
            Err(OpenError::Unreadable { .. })
        ));
        let identity = Identity {
            certificate_der: Vec::new(),
            private_key_der: Zeroizing::new(vec![1, 2, 3]),
        };
        assert_eq!(*key_of(identity), [1, 2, 3]);
    }

    /// The file is the scheme SEC-enrolment-bootstrap-or-token §4 names: PBES2 with AES-256 and a
    /// SHA-256 MAC, at 600 000 iterations.
    /// Verifies: SEC-enrolment-bootstrap-or-token
    #[test]
    fn a_sealed_file_is_pbes2_with_aes_256_and_a_sha_256_mac() {
        let (certificate, key) = pair("bootstrap");
        let file = seal(&certificate, &key, PASSWORD).expect("sealed");
        let pfx = ::pkcs12::pfx::Pfx::from_der(&file).expect("pfx");
        let mac = pfx.mac_data.expect("a MAC");
        assert_eq!(mac.iterations, ITERATIONS as i32);
        assert_eq!(
            mac.mac.algorithm.oid.to_string(),
            "2.16.840.1.101.3.4.2.1",
            "SHA-256"
        );
        let text = format!("{:02x?}", file);
        // The OIDs of PBES2 and of AES-256-CBC, DER-encoded, are in the file.
        let pbes2 = "2a, 86, 48, 86, f7, 0d, 01, 05, 0d";
        let aes256 = "60, 86, 48, 01, 65, 03, 04, 01, 2a";
        assert!(text.contains(pbes2), "PBES2");
        assert!(text.contains(aes256), "AES-256-CBC");
    }

    /// Verifies: SEC-enrolment-bootstrap-or-token
    #[test]
    fn a_file_is_refused_when_large_without_a_mac_or_not_one_key_with_its_certificate() {
        assert!(matches!(
            open(&vec![0u8; MAX_FILE_BYTES as usize + 1], PASSWORD),
            Err(OpenError::Invalid(why)) if why.contains("larger than")
        ));
        assert!(matches!(
            open(b"not der", PASSWORD),
            Err(OpenError::Unreadable {
                what: "not a PKCS#12 file",
                ..
            })
        ));

        let (certificate, key) = pair("bootstrap");
        let (other_certificate, _) = pair("other");
        let mut store = KeyStore::new();
        store.add_entry(
            ALIAS,
            KeyStoreEntry::PrivateKeyChain(PrivateKeyChain::new(
                ALIAS,
                PrivateKey::from_der(&key).expect("key"),
                [Certificate::from_der(&other_certificate).expect("cert")],
            )),
        );
        let mismatched = store
            .writer(PASSWORD)
            .encryption_iterations(1_000)
            .mac_iterations(1_000)
            .write()
            .expect("written");
        assert!(
            matches!(open(&mismatched, PASSWORD), Err(OpenError::Invalid(why)) if why.contains("for its key")),
            "a certificate that is not the key's"
        );

        let mut store = KeyStore::new();
        store.add_entry(
            ALIAS,
            KeyStoreEntry::PrivateKeyChain(PrivateKeyChain::new(
                ALIAS,
                PrivateKey::from_der(&key).expect("key"),
                [
                    Certificate::from_der(&certificate).expect("cert"),
                    Certificate::from_der(&other_certificate).expect("cert"),
                ],
            )),
        );
        let extra = store
            .writer(PASSWORD)
            .encryption_iterations(1_000)
            .mac_iterations(1_000)
            .write()
            .expect("written");
        assert!(
            matches!(open(&extra, PASSWORD), Err(OpenError::Invalid(_))),
            "a second certificate"
        );

        let mut sha1_mac = KeyStore::new();
        sha1_mac.add_entry(
            ALIAS,
            KeyStoreEntry::PrivateKeyChain(PrivateKeyChain::new(
                ALIAS,
                PrivateKey::from_der(&key).expect("key"),
                [Certificate::from_der(&certificate).expect("cert")],
            )),
        );
        let sha1_mac = sha1_mac
            .writer(PASSWORD)
            .mac_algorithm(MacAlgorithm::HmacSha1)
            .encryption_iterations(1_000)
            .mac_iterations(1_000)
            .write()
            .expect("written");
        assert!(
            matches!(open(&sha1_mac, PASSWORD), Err(OpenError::Invalid(why)) if why.contains("SHA-2")),
            "a SHA-1 MAC"
        );

        let mut store = KeyStore::new();
        store.add_entry(
            "ca",
            KeyStoreEntry::Certificate(Certificate::from_der(&certificate).expect("cert")),
        );
        let keyless = store
            .writer(PASSWORD)
            .encryption_iterations(1_000)
            .mac_iterations(1_000)
            .write()
            .expect("written");
        assert!(
            matches!(open(&keyless, PASSWORD), Err(OpenError::Invalid(why)) if why.contains("private keys")),
            "no key"
        );
    }
}
