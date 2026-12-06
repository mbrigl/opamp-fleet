//! A host or CA key, classical or ML-DSA-65: read from and written to PEM, its public key and
//! fingerprint, and a signature with it (SEC-agent-plane-ml-dsa-chains §1, §3, §13). A classical
//! key is `rcgen`'s; an ML-DSA-65 key is [`super::ml_dsa::MlDsaKey`], only in a build with
//! `post-quantum`.

use sha2::{Digest as _, Sha256};
use zeroize::Zeroizing;

/// A host or CA key.
#[derive(Debug)]
pub enum Key {
    /// A classical key, as `rcgen` reads and signs it; boxed, as an ML-DSA key is.
    Classical(Box<rcgen::KeyPair>),
    /// An ML-DSA-65 key in the PKCS#8 `seed` form.
    #[cfg(feature = "post-quantum")]
    MlDsa65(super::ml_dsa::MlDsaKey),
}

impl Key {
    /// A fresh ML-DSA-65 key from the system's secure random source.
    ///
    /// # Errors
    /// Returns an error when the system has no secure random source.
    #[cfg(feature = "post-quantum")]
    pub fn generate_ml_dsa_65() -> Result<Self, String> {
        super::ml_dsa::MlDsaKey::generate().map(Key::MlDsa65)
    }

    /// The private key `pem`, PKCS#8 PEM. In a build with `post-quantum` an ML-DSA key is read as
    /// ML-DSA-65 in the `seed` form, and every other key by `rcgen`. A decoded copy is wiped when
    /// it is dropped; what `rcgen` and `ring` keep of a classical key is theirs
    /// (SEC-secrets-wiped-client-copies-locked).
    ///
    /// # Errors
    /// Returns why the key is not read: an ML-DSA key of ML-DSA-44 or ML-DSA-87 names its set.
    pub fn from_pem(pem: &str) -> Result<Self, String> {
        #[cfg(feature = "post-quantum")]
        if let Some(key) = ml_dsa_of(pem) {
            return key.map(Key::MlDsa65);
        }
        rcgen::KeyPair::from_pem(pem)
            .map(|key| Key::Classical(Box::new(key)))
            .map_err(|e| format!("the key does not parse: {e}"))
    }

    /// The private key as PKCS#8 PEM, in a buffer wiped on drop.
    ///
    /// # Errors
    /// Returns an error when the key cannot be encoded.
    pub fn to_pem(&self) -> Result<Zeroizing<String>, String> {
        match self {
            Key::Classical(key) => Ok(Zeroizing::new(key.serialize_pem())),
            #[cfg(feature = "post-quantum")]
            Key::MlDsa65(key) => key.to_pkcs8_pem(),
        }
    }

    /// The public key as a SubjectPublicKeyInfo (DER): what a request carries and what a renewal
    /// proof's statement hashes.
    ///
    /// # Errors
    /// Returns an error when the key cannot be encoded.
    pub fn spki(&self) -> Result<Vec<u8>, String> {
        match self {
            Key::Classical(key) => {
                use rcgen::PublicKeyData as _;
                Ok(key.subject_public_key_info())
            }
            #[cfg(feature = "post-quantum")]
            Key::MlDsa65(key) => key.spki(),
        }
    }

    /// The key's fingerprint: the SHA-256 of its public key, the content of the
    /// SubjectPublicKeyInfo's bit string, in lowercase hex. The Client logs it and the pending
    /// queue lists it, whichever kind the key is (SEC-agent-plane-ml-dsa-chains §13).
    #[must_use]
    pub fn fingerprint(&self) -> String {
        let public_key = match self {
            Key::Classical(key) => key.public_key_raw().to_vec(),
            #[cfg(feature = "post-quantum")]
            Key::MlDsa65(key) => key.public_key(),
        };
        hex::encode(Sha256::digest(public_key))
    }

    /// A signature over `message`: the classical key's algorithm, or ML-DSA-65 in the pure variant
    /// with an empty context, hedged.
    ///
    /// # Errors
    /// Returns an error when the key cannot sign.
    pub fn sign(&self, message: &[u8]) -> Result<Vec<u8>, String> {
        match self {
            Key::Classical(key) => {
                use rcgen::SigningKey as _;
                key.sign(message)
                    .map_err(|e| format!("cannot sign with the key: {e}"))
            }
            #[cfg(feature = "post-quantum")]
            Key::MlDsa65(key) => key.sign(message),
        }
    }
}

/// The ML-DSA key `pem` holds, or `None` when it holds no PKCS#8 key of an ML-DSA parameter set.
#[cfg(feature = "post-quantum")]
fn ml_dsa_of(pem: &str) -> Option<Result<super::ml_dsa::MlDsaKey, String>> {
    let (label, der) = x509_cert::der::pem::decode_vec(pem.as_bytes()).ok()?;
    let der = Zeroizing::new(der);
    if label != "PRIVATE KEY" {
        return None;
    }
    let info = ml_dsa::pkcs8::PrivateKeyInfoRef::try_from(der.as_slice()).ok()?;
    match super::ml_dsa::is_ml_dsa_65(&info.algorithm.oid.to_string(), "the key") {
        Ok(false) => None,
        Ok(true) => Some(super::ml_dsa::MlDsaKey::from_pkcs8_der(&der)),
        Err(refused) => Some(Err(refused)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A classical key reads back from its PEM, signs what its public key verifies, and is known by
    /// the SHA-256 of its public key, as the Client logs it.
    /// Verifies: SEC-admission-by-client-certificate
    #[test]
    fn a_classical_key_round_trips_and_is_known_by_its_public_key() {
        let generated = rcgen::KeyPair::generate().expect("key");
        let raw = generated.public_key_raw().to_vec();
        let key = Key::from_pem(&generated.serialize_pem()).expect("read");
        assert_eq!(key.fingerprint(), hex::encode(Sha256::digest(&raw)));
        let again = Key::from_pem(&key.to_pem().expect("pem")).expect("read again");
        assert_eq!(again.spki(), key.spki());
        let signature = again.sign(b"a statement").expect("sign");
        let spki = key.spki().expect("spki");
        let (_, spki) =
            <x509_parser::x509::SubjectPublicKeyInfo as x509_parser::prelude::FromDer<_>>::from_der(
                &spki,
            )
            .expect("spki");
        crate::x509::read::verify(&spki, b"a statement", &signature).expect("verifies");
        assert!(Key::from_pem("not a key").is_err());
    }

    /// An ML-DSA-65 key written as PEM and read back signs the same way, is known by the SHA-256
    /// of its public key as a classical key is, and wipes its buffers on drop.
    /// Verifies: SEC-agent-plane-ml-dsa-chains
    #[cfg(feature = "post-quantum")]
    #[test]
    fn an_ml_dsa_key_round_trips_through_pem_and_is_known_by_its_public_key() {
        use x509_parser::prelude::{FromDer as _, SubjectPublicKeyInfo};
        let key = Key::generate_ml_dsa_65().expect("key");
        let pem = key.to_pem().expect("pem");
        assert!(pem.starts_with("-----BEGIN PRIVATE KEY-----"), "{}", *pem);
        let read = Key::from_pem(&pem).expect("read");
        let spki = key.spki().expect("spki");
        assert_eq!(read.spki().expect("spki"), spki);
        for (signer, verifier) in [(&key, &read), (&read, &key)] {
            let signature = signer.sign(b"a statement").expect("sign");
            let spki = verifier.spki().expect("spki");
            crate::x509::ml_dsa::verify(&spki, b"a statement", &signature).expect("verifies");
            assert!(crate::x509::ml_dsa::verify(&spki, b"another", &signature).is_err());
        }
        let (_, info) = SubjectPublicKeyInfo::from_der(&spki).expect("spki");
        let raw = info.subject_public_key.data.to_vec();
        assert_eq!(raw.len(), 1952);
        assert_eq!(read.fingerprint(), hex::encode(Sha256::digest(&raw)));
        assert_eq!(read.fingerprint(), key.fingerprint());
        fn wiped_on_drop<T: zeroize::ZeroizeOnDrop>(_: &T) {}
        let _: &Zeroizing<String> = &pem;
        if let Key::MlDsa65(key) = &read {
            wiped_on_drop(key.inner());
        } else {
            panic!("an ML-DSA key read as classical");
        }
    }

    /// A PKCS#8 key of ML-DSA-44 or ML-DSA-87 is refused, naming its set.
    /// Verifies: SEC-agent-plane-ml-dsa-chains
    #[cfg(feature = "post-quantum")]
    #[test]
    fn an_ml_dsa_44_or_87_key_is_refused_naming_its_set() {
        use ml_dsa::pkcs8::EncodePrivateKey as _;
        let seed = ml_dsa::Seed::default();
        for (der, set) in [
            (
                ml_dsa::SigningKey::<ml_dsa::MlDsa44>::from_seed(&seed).to_pkcs8_der(),
                "ML-DSA-44",
            ),
            (
                ml_dsa::SigningKey::<ml_dsa::MlDsa87>::from_seed(&seed).to_pkcs8_der(),
                "ML-DSA-87",
            ),
        ] {
            let der = der.expect("pkcs8");
            let pem = x509_cert::der::pem::encode_string(
                "PRIVATE KEY",
                x509_cert::der::pem::LineEnding::LF,
                der.as_bytes(),
            )
            .expect("pem");
            let refused = Key::from_pem(&pem).expect_err("refused");
            assert!(refused.contains(set), "{refused}");
        }
    }
}
