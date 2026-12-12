//! A client certificate read with `x509-parser`: the adapter the Server's admission and a
//! Gateway's downstream admission read a peer's certificate through, so both take and name one
//! alike. In a build with `post-quantum` a CA's signature and a proof's signature verify with
//! ML-DSA-65 too, and a certificate of ML-DSA-44 or ML-DSA-87 is not taken
//! (SEC-agent-plane-ml-dsa-chains §1, §14).

use x509_parser::prelude::{FromDer as _, SubjectPublicKeyInfo, X509Certificate};

use super::{name_hash, normalize_serial, MAX_SERIAL_OCTETS};

/// What a certificate's serial past [`MAX_SERIAL_OCTETS`] is refused with.
pub const SERIAL_TOO_LONG: &str = "the certificate's serial is longer than 20 octets";

/// The certificate `der`, when it parses and its serial is at most 20 octets. A longer serial —
/// only a foreign CA could issue one — could not be named by the register or a Gateway's list, so
/// the certificate is not taken (RFC 5280 4.1.2.2, Q-2).
///
/// In a build with `post-quantum`, a certificate whose key or signature is ML-DSA-44 or ML-DSA-87
/// is not taken either (SEC-agent-plane-ml-dsa-chains §1).
///
/// # Errors
/// Returns why the certificate is not taken.
pub fn certificate(der: &[u8]) -> Result<X509Certificate<'_>, String> {
    let (_, certificate) = X509Certificate::from_der(der)
        .map_err(|e| format!("the certificate does not parse: {e}"))?;
    if certificate.raw_serial().len() > MAX_SERIAL_OCTETS {
        return Err(SERIAL_TOO_LONG.to_string());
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
/// ML-DSA-65. What the key of a renewal proof's certificate signs is checked this way
/// (CLT-modes-and-gateway §18, SEC-agent-plane-ml-dsa-chains §14).
///
/// # Errors
/// Returns why it does not: a key of another algorithm, ML-DSA-44's and ML-DSA-87's named, or a
/// signature that does not verify.
pub fn verify(
    spki: &SubjectPublicKeyInfo<'_>,
    message: &[u8],
    signature: &[u8],
) -> Result<(), String> {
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
        _ => return Err(format!("a key of the algorithm {key_oid} is not taken")),
    };
    sig::UnparsedPublicKey::new(algorithm, spki.subject_public_key.data.as_ref())
        .verify(message, signature)
        .map_err(|_| "the signature does not verify".to_string())
}

/// A certificate's issuer and serial as the Server's register and revocation list name it: the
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
    pub fn of(der: &[u8]) -> Result<Ca, String> {
        let (_, certificate) = X509Certificate::from_der(der).map_err(|e| e.to_string())?;
        Ok(Ca {
            subject: certificate.subject().as_raw().to_vec(),
            name: certificate.subject().to_string(),
            key: certificate.public_key().raw.to_vec(),
        })
    }

    /// Whether this CA issued `certificate` directly: named as its issuer and signed with its key.
    /// A certificate from an intermediate below it is not, whatever the intermediate is named. In
    /// a build with `post-quantum` an ML-DSA-65 CA's signature verifies too, over a certificate
    /// signed with ML-DSA-65 and absent parameters (SEC-agent-plane-ml-dsa-chains §10).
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
        assert_eq!(refused, SERIAL_TOO_LONG);
    }

    /// A CA issued what it signed under its own name, and not what another key signed under it.
    /// Verifies: CLT-modes-and-gateway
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
