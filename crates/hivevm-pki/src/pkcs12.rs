//! A password-protected PKCS#12 file of one private key and the one certificate it belongs to,
//! written and read with `p12-keystore`, and one PEM block written from DER. Behind the `pkcs12`
//! feature.
//!
//! [`seal`] encrypts both with PBES2 (PBKDF2-HMAC-SHA-256, AES-256-CBC) and adds an HMAC-SHA-256
//! MAC, each at the iterations the caller names. [`open`] is bounded: a file over the caller's
//! bound is refused before it is parsed, and `p12-keystore` itself refuses work factors above a
//! million iterations. Before anything is decrypted, the file's structure is held to one family: a
//! MAC of HMAC with SHA-2, and every encryption PBES2 with PBKDF2-HMAC-SHA-2 and AES-CBC — no
//! PBES1, no scrypt, no AES-GCM, no key in the clear. `p12-keystore` would read several of those.

// SEC-enrolment-bootstrap-or-token §4 and §26; DEV-libraries-packaged-before-published §4,
// DEV-libraries-packaged-before-published §7.

use std::fmt;

use der::asn1::{Any, ObjectIdentifier, OctetString};
use der::{Decode as _, Encode as _};
use p12_keystore::{
    Certificate, EncryptionAlgorithm, KeyStore, KeyStoreEntry, MacAlgorithm, Pkcs12Archive,
    PrivateKey, PrivateKeyChain,
};
use pkcs5::pbes2::{EncryptionScheme, Kdf, Pbkdf2Prf};
use zeroize::Zeroizing;

use crate::Error;

/// The file of a certificate and its key, both DER — the key PKCS#8 — under `password`, its
/// encryption and its MAC each at `iterations`. The key and its certificate share `alias` as their
/// friendly name and local key id inside the file.
///
/// # Errors
/// Returns [`Error::Pkcs12Key`] or [`Error::Pkcs12Certificate`] when the key or the certificate
/// cannot be read, and [`Error::Encode`] when the file cannot be written.
pub fn seal(
    certificate_der: &[u8],
    private_key_der: &[u8],
    alias: &str,
    password: &str,
    iterations: u32,
) -> Result<Vec<u8>, Error> {
    let key = PrivateKey::from_der(private_key_der).map_err(|e| Error::Pkcs12Key(Box::new(e)))?;
    let certificate = Certificate::from_der(certificate_der)
        .map_err(|e| Error::Pkcs12Certificate(Box::new(e)))?;
    let mut store = KeyStore::new();
    store.add_entry(
        alias,
        KeyStoreEntry::PrivateKeyChain(PrivateKeyChain::new(alias, key, [certificate])),
    );
    store
        .writer(password)
        .encryption_algorithm(EncryptionAlgorithm::PbeWithHmacSha256AndAes256)
        .encryption_iterations(iterations)
        .mac_algorithm(MacAlgorithm::HmacSha256)
        .mac_iterations(iterations)
        .write()
        .map_err(|e| Error::encode("write the PKCS#12 file", e))
}

/// What a file holds: the certificate and its key, DER, the key PKCS#8 and wiped when it is
/// dropped. Its `Debug` names neither.
// SEC-client-secrets-kept-close.
#[derive(Clone, PartialEq, Eq)]
pub struct Identity {
    pub certificate_der: Vec<u8>,
    pub private_key_der: Zeroizing<Vec<u8>>,
}

impl fmt::Debug for Identity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Identity").finish_non_exhaustive()
    }
}

/// Why a file was not opened.
#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    /// The MAC does not verify under the password: the password is wrong, or the file was changed.
    #[error("the password does not open it")]
    WrongPassword,
    /// The file, or its private key, does not parse. `what` says which, such as "not a PKCS#12
    /// file"; the parser's error is the [`source`](std::error::Error::source).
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

impl OpenError {
    /// The [`OpenError::Unreadable`] of `what`, for `error`.
    fn unreadable(
        what: &'static str,
        error: impl std::error::Error + Send + Sync + 'static,
    ) -> Self {
        Self::Unreadable {
            what,
            error: Box::new(error),
        }
    }
}

/// The certificate and key in `bytes`, under `password`. A file over `max_bytes` is refused
/// before it is parsed.
///
/// # Errors
/// [`OpenError::WrongPassword`] when the MAC fails, [`OpenError::Unreadable`] for a file or a
/// private key that does not parse, and [`OpenError::Invalid`] for a file over `max_bytes`, one
/// without a MAC, one in a scheme this build does not read, and one that holds anything but exactly
/// one private key with exactly the one certificate whose public key is its own.
// SEC-enrolment-bootstrap-or-token §26.
pub fn open(bytes: &[u8], password: &str, max_bytes: u64) -> Result<Identity, OpenError> {
    let invalid = |why: String| OpenError::Invalid(why);
    if bytes.len() as u64 > max_bytes {
        return Err(invalid(format!("larger than {max_bytes} bytes")));
    }
    let pfx =
        ::pkcs12::pfx::Pfx::from_der(bytes).map_err(|e| OpenError::unreadable(NOT_PKCS12, e))?;
    of_the_family(&pfx)?;
    let archive = Pkcs12Archive::from_pkcs12(bytes, password).map_err(|e| match e {
        p12_keystore::error::Error::MacError(_) => OpenError::WrongPassword,
        other => OpenError::unreadable("cannot be read", other),
    })?;
    let [key] = archive.keys.as_slice() else {
        return Err(invalid(format!(
            "holds {} private keys, not one",
            archive.keys.len()
        )));
    };
    // `p12-keystore` keeps its own copy, which it does not wipe
    // (SEC-client-secrets-kept-close §4).
    let private_key_der = Zeroizing::new(key.key.as_der().to_vec());
    let public = rcgen::KeyPair::try_from(private_key_der.as_slice())
        .map_err(|e| OpenError::unreadable("its private key cannot be read", e))?;
    let matching: Vec<&[u8]> = archive
        .certs
        .iter()
        .map(|bag| bag.cert.as_der())
        .filter(|der| public_key_of(der).is_some_and(|key| key == public.public_key_raw()))
        .collect();
    let ([certificate], 1) = (matching.as_slice(), archive.certs.len()) else {
        return Err(invalid(format!(
            "holds {} certificates, {} of them for its key — not exactly the one",
            archive.certs.len(),
            matching.len()
        )));
    };
    Ok(Identity {
        certificate_der: certificate.to_vec(),
        private_key_der,
    })
}

/// What [`OpenError::Unreadable`] says of bytes that are no PKCS#12 file.
const NOT_PKCS12: &str = "not a PKCS#12 file";

const SHA_2: [ObjectIdentifier; 3] = [
    ObjectIdentifier::new_unwrap("2.16.840.1.101.3.4.2.1"),
    ObjectIdentifier::new_unwrap("2.16.840.1.101.3.4.2.2"),
    ObjectIdentifier::new_unwrap("2.16.840.1.101.3.4.2.3"),
];
const PBES2: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.5.13");
const DATA: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.7.1");
const ENCRYPTED_DATA: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.7.6");

/// Whether the file is of the one family [`open`] reads, read from its structure before anything
/// is decrypted: a MAC — without one anyone could swap the certificate without the password — of
/// HMAC with SHA-2, and every encrypted part PBES2 with PBKDF2-HMAC-SHA-2 and AES-CBC. A key in
/// the clear, and any bag but an encrypted key and a certificate, is refused.
// SEC-enrolment-bootstrap-or-token §4.
fn of_the_family(pfx: &::pkcs12::pfx::Pfx) -> Result<(), OpenError> {
    let der = |e: der::Error| OpenError::unreadable(NOT_PKCS12, e);
    let invalid = OpenError::Invalid;
    let mac = pfx
        .mac_data
        .as_ref()
        .ok_or_else(|| invalid("carries no MAC".to_string()))?;
    if !SHA_2.contains(&mac.mac.algorithm.oid) {
        return Err(invalid(format!(
            "its MAC is not HMAC with SHA-2 ({})",
            mac.mac.algorithm.oid
        )));
    }
    if pfx.auth_safe.content_type != DATA {
        return Err(invalid("its content is not data".to_string()));
    }
    let content = |any: &Any| -> Result<Vec<u8>, OpenError> {
        Ok(OctetString::from_der(&any.to_der().map_err(der)?)
            .map_err(der)?
            .into_bytes()
            .into_vec())
    };
    let safes =
        ::pkcs12::AuthenticatedSafe::from_der(&content(&pfx.auth_safe.content)?).map_err(der)?;
    for safe in safes {
        if safe.content_type == ENCRYPTED_DATA {
            let encrypted = ::pkcs12::cms::encrypted_data::EncryptedData::from_der(
                &safe.content.to_der().map_err(der)?,
            )
            .map_err(der)?;
            let algorithm = &encrypted.enc_content_info.content_enc_alg;
            pbes2_of_the_family(algorithm.oid, algorithm.parameters.as_ref()).map_err(invalid)?;
        } else if safe.content_type == DATA {
            let bags = ::pkcs12::safe_bag::SafeContents::from_der(&content(&safe.content)?)
                .map_err(der)?;
            for bag in bags {
                if bag.bag_id == ::pkcs12::PKCS_12_PKCS8_KEY_BAG_OID {
                    let value = Any::from_der(&bag.bag_value).map_err(der)?;
                    let key =
                        ::pkcs12::pbe_params::EncryptedPrivateKeyInfo::from_der(value.value())
                            .map_err(der)?;
                    let algorithm = &key.encryption_algorithm;
                    pbes2_of_the_family(algorithm.oid, algorithm.parameters.as_ref())
                        .map_err(invalid)?;
                } else if bag.bag_id != ::pkcs12::PKCS_12_CERT_BAG_OID {
                    return Err(invalid(format!(
                        "holds a bag that is neither an encrypted key nor a certificate ({})",
                        bag.bag_id
                    )));
                }
            }
        } else {
            return Err(invalid(format!(
                "holds content of the type {}",
                safe.content_type
            )));
        }
    }
    Ok(())
}

/// Whether an encryption is PBES2 with PBKDF2-HMAC-SHA-2 and AES-CBC.
fn pbes2_of_the_family(oid: ObjectIdentifier, parameters: Option<&Any>) -> Result<(), String> {
    let refused = || {
        format!(
            "is encrypted with a scheme other than PBES2, PBKDF2-HMAC-SHA-2 and AES-CBC ({oid})"
        )
    };
    if oid != PBES2 {
        return Err(refused());
    }
    let parameters = parameters
        .ok_or_else(refused)?
        .to_der()
        .map_err(|_| refused())?;
    let parameters = pkcs5::pbes2::Parameters::from_der(&parameters).map_err(|_| refused())?;
    match (&parameters.kdf, &parameters.encryption) {
        (
            Kdf::Pbkdf2(pbkdf2),
            EncryptionScheme::Aes128Cbc { .. }
            | EncryptionScheme::Aes192Cbc { .. }
            | EncryptionScheme::Aes256Cbc { .. },
        ) if matches!(
            pbkdf2.prf,
            Pbkdf2Prf::HmacWithSha256 | Pbkdf2Prf::HmacWithSha384 | Pbkdf2Prf::HmacWithSha512
        ) =>
        {
            Ok(())
        }
        _ => Err(refused()),
    }
}

/// The public key a certificate certifies, as its bit string carries it.
fn public_key_of(certificate_der: &[u8]) -> Option<Vec<u8>> {
    let (_, certificate) = x509_parser::parse_x509_certificate(certificate_der).ok()?;
    Some(
        certificate
            .tbs_certificate
            .subject_pki
            .subject_public_key
            .data
            .to_vec(),
    )
}

/// `der` as one PEM block under `label`, lines of 64 characters, in buffers wiped when they are
/// dropped and sized up front, so none is grown and left behind.
// SEC-client-secrets-kept-close.
#[must_use]
pub fn pem_block(label: &str, der: &[u8]) -> Zeroizing<String> {
    use base64::Engine as _;
    let body = Zeroizing::new(base64::engine::general_purpose::STANDARD.encode(der));
    let (begin, end) = (
        format!("-----BEGIN {label}-----\n"),
        format!("-----END {label}-----\n"),
    );
    let lines = body.len().div_ceil(64);
    let mut pem = Zeroizing::new(String::with_capacity(
        begin.len() + body.len() + lines + end.len(),
    ));
    pem.push_str(&begin);
    for line in body.as_bytes().chunks(64) {
        pem.push_str(std::str::from_utf8(line).expect("base64 is ASCII"));
        pem.push('\n');
    }
    pem.push_str(&end);
    pem
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSWORD: &str = "correct horse battery";
    const ALIAS: &str = "bootstrap";

    fn pair(name: &str) -> (Vec<u8>, Vec<u8>) {
        let key = rcgen::KeyPair::generate().expect("key");
        let certificate = rcgen::CertificateParams::new(vec![name.to_string()])
            .expect("params")
            .self_signed(&key)
            .expect("certificate");
        (certificate.der().to_vec(), key.serialize_der())
    }

    /// A file sealed at the iterations named opens to its certificate and key under its password
    /// alone; a file over the bound named, a file of another family and a key without its
    /// certificate are `Invalid`.
    /// Verifies: SEC-enrolment-bootstrap-or-token, DEV-libraries-packaged-before-published
    #[test]
    fn a_sealed_file_opens_under_its_password_within_its_bound() {
        let (certificate, key) = pair("bootstrap");
        let file = seal(&certificate, &key, ALIAS, PASSWORD, 1_000).expect("sealed");
        let pfx = ::pkcs12::pfx::Pfx::from_der(&file).expect("pfx");
        assert_eq!(pfx.mac_data.expect("a MAC").iterations, 1_000);
        let opened = open(&file, PASSWORD, 64 * 1024).expect("opened");
        assert_eq!(opened.certificate_der, certificate);
        assert_eq!(*opened.private_key_der, key);
        assert!(matches!(
            open(&file, "a wrong password", 64 * 1024),
            Err(OpenError::WrongPassword)
        ));
        let bound = file.len() as u64 - 1;
        assert!(matches!(
            open(&file, PASSWORD, bound),
            Err(OpenError::Invalid(why)) if why == format!("larger than {bound} bytes")
        ));
        let unparsed = open(b"not der", PASSWORD, 64 * 1024);
        assert!(
            matches!(
                &unparsed,
                Err(OpenError::Unreadable {
                    what: "not a PKCS#12 file",
                    ..
                })
            ),
            "{unparsed:?}"
        );
        let (other, _) = pair("other");
        let mut store = KeyStore::new();
        store.add_entry(
            ALIAS,
            KeyStoreEntry::PrivateKeyChain(PrivateKeyChain::new(
                ALIAS,
                PrivateKey::from_der(&key).expect("key"),
                [Certificate::from_der(&other).expect("cert")],
            )),
        );
        let mismatched = store
            .writer(PASSWORD)
            .encryption_iterations(1_000)
            .mac_iterations(1_000)
            .write()
            .expect("written");
        assert!(matches!(
            open(&mismatched, PASSWORD, 64 * 1024),
            Err(OpenError::Invalid(why)) if why.contains("for its key")
        ));
        assert!(matches!(
            seal(&certificate, b"not a key", ALIAS, PASSWORD, 1_000),
            Err(Error::Pkcs12Key(_))
        ));
    }

    /// A PEM block is the label's frame around the base64 of the DER, 64 characters a line, and
    /// is handed back in a `Zeroizing` buffer, since it frames a key as often as a certificate
    /// (SEC-client-secrets-kept-close §2).
    /// Verifies: SEC-client-secrets-kept-close
    #[test]
    fn a_pem_block_frames_its_der_in_lines_of_64() {
        let der = vec![0xA5_u8; 100];
        let pem: Zeroizing<String> = pem_block("CERTIFICATE", &der);
        let lines: Vec<&str> = pem.lines().collect();
        assert_eq!(lines.first(), Some(&"-----BEGIN CERTIFICATE-----"));
        assert_eq!(lines.last(), Some(&"-----END CERTIFICATE-----"));
        assert!(lines[1..lines.len() - 1].iter().all(|l| l.len() <= 64));
        use base64::Engine as _;
        let body: String = lines[1..lines.len() - 1].concat();
        assert_eq!(
            base64::engine::general_purpose::STANDARD
                .decode(body)
                .expect("b64"),
            der
        );
    }
}
