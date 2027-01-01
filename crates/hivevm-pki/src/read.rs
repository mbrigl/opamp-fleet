//! A client certificate read with `x509-parser`: the reader every admission of a peer's
//! certificate goes through, so each takes and names one alike. In a build with `post-quantum` a
//! CA's signature and a proof's signature verify with ML-DSA-65 too, and a certificate of
//! ML-DSA-44 or ML-DSA-87 is not taken.

// SEC-post-quantum-hybrid §30, §43.

use x509_parser::prelude::{FromDer as _, SubjectPublicKeyInfo, X509Certificate};

use super::{name_hash, normalize_serial, Error, MAX_SERIAL_OCTETS};

/// What a certificate's serial past [`MAX_SERIAL_OCTETS`] is refused with.
pub const SERIAL_TOO_LONG: &str = "the certificate's serial is longer than 20 octets";

/// The certificate `der`, when it parses and its serial is at most 20 octets. A longer serial —
/// only a foreign CA could issue one — could not be named by a register or a revocation list
/// bounded on RFC 5280 4.1.2.2, so the certificate is not taken.
///
/// In a build with `post-quantum`, a certificate whose key or signature is ML-DSA-44 or ML-DSA-87
/// is not taken either.
///
/// # Errors
/// Returns why the certificate is not taken.
// Q-2; SEC-post-quantum-hybrid §30.
pub fn certificate(der: &[u8]) -> Result<X509Certificate<'_>, Error> {
    let (_, certificate) = X509Certificate::from_der(der).map_err(Error::CertificateUnparsed)?;
    if certificate.raw_serial().len() > MAX_SERIAL_OCTETS {
        return Err(Error::SerialTooLong);
    }
    #[cfg(feature = "post-quantum")]
    {
        use super::ml_dsa::is_ml_dsa_65;
        let key = certificate.public_key().algorithm.algorithm.to_id_string();
        is_ml_dsa_65(&key, "the certificate's key")?;
        let signature = certificate.signature_algorithm.algorithm.to_id_string();
        is_ml_dsa_65(&signature, "the certificate's signature")?;
    }
    Ok(certificate)
}

/// Whether `signature` over `message` verifies with the key of `spki`: ECDSA P-256 or P-384 with
/// the matching SHA-2, Ed25519, or RSA PKCS#1 with SHA-256, and in a build with `post-quantum`
/// ML-DSA-65. What the key of a renewal proof's certificate signs is checked this way.
///
/// # Errors
/// Returns why it does not: a key of another algorithm, ML-DSA-44's and ML-DSA-87's named, or a
/// signature that does not verify.
// CLT-modes-and-gateway-bounds §18, SEC-post-quantum-hybrid §43.
pub fn verify(
    spki: &SubjectPublicKeyInfo<'_>,
    message: &[u8],
    signature: &[u8],
) -> Result<(), Error> {
    use ring::signature as sig;
    let key_oid = spki.algorithm.algorithm.to_id_string();
    #[cfg(feature = "post-quantum")]
    if super::ml_dsa::is_ml_dsa_65(&key_oid, "the key")? {
        return super::ml_dsa::verify(spki.raw, message, signature);
    }
    let curve = spki
        .algorithm
        .parameters
        .as_ref()
        .and_then(|p| p.as_oid().ok())
        .map(|oid| oid.to_id_string());
    let algorithm: &dyn sig::VerificationAlgorithm = match (key_oid.as_str(), curve.as_deref()) {
        ("1.2.840.10045.2.1", Some("1.2.840.10045.3.1.7")) => &sig::ECDSA_P256_SHA256_ASN1,
        ("1.2.840.10045.2.1", Some("1.3.132.0.34")) => &sig::ECDSA_P384_SHA384_ASN1,
        ("1.3.101.112", _) => &sig::ED25519,
        ("1.2.840.113549.1.1.1", _) => &sig::RSA_PKCS1_2048_8192_SHA256,
        _ => return Err(Error::KeyAlgorithm(key_oid)),
    };
    sig::UnparsedPublicKey::new(algorithm, spki.subject_public_key.data.as_ref())
        .verify(message, signature)
        .map_err(|_| Error::SignatureInvalid)
}

/// The length of a raw Ed25519 public key (RFC 8032).
pub const ED25519_PUBLIC_KEY_LEN: usize = 32;

/// Whether `signature` is an Ed25519 signature over `message` by the raw public key `public_key`,
/// its 32 bytes (RFC 8032): the one Ed25519 check over a bare key, as a signed package, a signed
/// list or any other statement signed outside a certificate is verified. A key or a signature of
/// another length does not verify.
#[must_use]
pub fn ed25519_verifies(public_key: &[u8], message: &[u8], signature: &[u8]) -> bool {
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, public_key)
        .verify(message, signature)
        .is_ok()
}

/// A certificate's issuer and serial as a register or a revocation list names it: the
/// [`name_hash`] of its issuer, and its serial [normalized](normalize_serial).
#[must_use]
pub fn id(certificate: &X509Certificate<'_>) -> (String, String) {
    (
        name_hash(certificate.issuer().as_raw()),
        normalize_serial(&hex::encode(certificate.raw_serial())),
    )
}

/// One certificate of a CA file, as far as it is read: its subject, raw and as text, and its
/// public key (`SubjectPublicKeyInfo`, DER).
#[derive(Clone, Debug)]
pub struct Ca {
    pub subject: Vec<u8>,
    pub name: String,
    pub key: Vec<u8>,
}

impl Ca {
    /// The CA certificate `der`.
    ///
    /// # Errors
    /// Returns the parser's error; what the file means, and so the wording, is the caller's.
    pub fn of(der: &[u8]) -> Result<Ca, Error> {
        let (_, certificate) = X509Certificate::from_der(der).map_err(Error::CaUnparsed)?;
        Ok(Ca {
            subject: certificate.subject().as_raw().to_vec(),
            name: certificate.subject().to_string(),
            key: certificate.public_key().raw.to_vec(),
        })
    }

    /// Whether this CA issued `certificate` directly: named as its issuer and signed with its key.
    /// A certificate from an intermediate below it is not, whatever the intermediate is named. In a
    /// build with `post-quantum` an ML-DSA-65 CA's signature verifies too, over a certificate
    /// signed with ML-DSA-65 and absent parameters.
    // SEC-post-quantum-hybrid §39.
    #[must_use]
    pub fn issued(&self, certificate: &X509Certificate<'_>) -> bool {
        certificate.issuer().as_raw() == self.subject.as_slice()
            && SubjectPublicKeyInfo::from_der(&self.key).is_ok_and(|(_, key)| {
                #[cfg(feature = "post-quantum")]
                if super::ml_dsa::names_ml_dsa_65(&key.algorithm.algorithm.to_id_string()) {
                    let algorithm = &certificate.signature_algorithm;
                    return super::ml_dsa::names_ml_dsa_65(&algorithm.algorithm.to_id_string())
                        && algorithm.parameters.is_none()
                        && super::ml_dsa::verify(
                            &self.key,
                            certificate.tbs_certificate.as_ref(),
                            &certificate.signature_value.data,
                        )
                        .is_ok();
                }
                certificate.verify_signature(Some(&key)).is_ok()
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_serial(octets: usize) -> Vec<u8> {
        let key = rcgen::KeyPair::generate().expect("key");
        let mut params = rcgen::CertificateParams::new(vec!["edge".to_string()]).expect("params");
        let mut serial = vec![0x11; octets];
        serial[0] = 0x01;
        params.serial_number = Some(rcgen::SerialNumber::from(serial));
        params.self_signed(&key).expect("cert").der().to_vec()
    }

    /// A serial of 20 octets is taken, one of 21 is not.
    /// Verifies: Q-2
    #[test]
    fn a_certificate_with_a_serial_past_twenty_octets_is_not_taken() {
        assert!(certificate(&with_serial(20)).is_ok());
        let refused = certificate(&with_serial(21)).expect_err("21 octets");
        assert_eq!(refused.to_string(), SERIAL_TOO_LONG);
    }

    /// RFC 8032's first test vector verifies: its key, the empty message and its signature; with
    /// one bit of the signature, of the message or of the key flipped, it does not.
    /// Verifies: DEV-libraries-packaged-before-published
    #[test]
    fn an_ed25519_signature_verifies_with_its_key_and_not_with_a_bit_flipped() {
        let key = hex::decode("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a")
            .expect("hex");
        let signature = hex::decode(
            "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e3\
             9701cf9b46bd25bf5f0595bbe24655141438e7a100b",
        )
        .expect("hex");
        assert_eq!(key.len(), ED25519_PUBLIC_KEY_LEN);
        assert!(ed25519_verifies(&key, b"", &signature));
        let mut flipped = signature.clone();
        flipped[0] ^= 0x01;
        assert!(!ed25519_verifies(&key, b"", &flipped));
        assert!(!ed25519_verifies(&key, b"\x00", &signature));
        let mut other = key.clone();
        other[31] ^= 0x01;
        assert!(!ed25519_verifies(&other, b"", &signature));
        assert!(!ed25519_verifies(&key[..31], b"", &signature));
    }

    /// A CA issued what it signed under its own name, and not what another key signed under it.
    /// Verifies: CLT-modes-and-gateway-bounds
    #[test]
    fn a_ca_issued_only_what_it_signed_directly() {
        let ca_key = rcgen::KeyPair::generate().expect("ca key");
        let mut ca_params = rcgen::CertificateParams::new(Vec::<String>::new()).expect("params");
        ca_params
            .distinguished_name
            .push(rcgen::DnType::CommonName, "client ca");
        ca_params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        let ca_cert = ca_params.self_signed(&ca_key).expect("ca");
        let ca = Ca::of(ca_cert.der()).expect("ca");
        let issuer = rcgen::Issuer::new(ca_params.clone(), ca_key);
        let leaf_key = rcgen::KeyPair::generate().expect("leaf key");
        let leaf = rcgen::CertificateParams::new(vec!["edge".to_string()])
            .expect("params")
            .signed_by(&leaf_key, &issuer)
            .expect("leaf");
        assert!(ca.issued(&certificate(leaf.der()).expect("leaf")));
        // The same name, another key.
        let impostor = rcgen::Issuer::new(ca_params, rcgen::KeyPair::generate().expect("key"));
        let forged = rcgen::CertificateParams::new(vec!["edge".to_string()])
            .expect("params")
            .signed_by(&leaf_key, &impostor)
            .expect("forged");
        assert!(!ca.issued(&certificate(forged.der()).expect("forged")));
    }
}
