//! ML-DSA-65 of FIPS 204: the keys, requests and certificates of the Agent plane
//! (SEC-agent-plane-ml-dsa-chains §1 to §5), and the public key a package or floor pair is
//! verified with (PKG-signatures-hybrid-ml-dsa §1, §3).
//!
//! What a product asks of every build stands here in every build, with the same signature
//! (DEV-post-quantum-in-tls-pki §4):
//!
//! - [`available`] answers whether the build carries ML-DSA-65;
//! - [`PublicKey`] is an ML-DSA-65 public key read from its bytes or its hex form;
//! - [`verifies`] tells whether a signature verifies against such a key;
//! - [`MlDsaKey`] is an ML-DSA-65 signing key, which the Server's TLS identity reads through
//!   [`crate::key::Key`];
//! - [`names_ml_dsa_65`] tells the algorithm identifier of ML-DSA-65 apart.
//!
//! Without `post-quantum` the answer is "absent", reading a key of the right length fails saying
//! the build carries no ML-DSA-65, no signing key can be made, and no signature verifies. The code
//! that links `ml-dsa` and `x509-cert` stands only in a build with `post-quantum`, and the module
//! re-exports it: the signing key's operations, requests read and built, and with `issue` as well
//! the ML-DSA-65 `Authority` and `Leaf`.

#[cfg(feature = "post-quantum")]
mod linked;
#[cfg(feature = "post-quantum")]
pub use linked::*;

/// The length of an ML-DSA-65 public key (FIPS 204, Table 2).
pub const PUBLIC_KEY_LEN: usize = 1952;

/// The length of an ML-DSA-65 signature (FIPS 204, Table 2).
pub const SIGNATURE_LEN: usize = 3309;

// The sizes above are FIPS 204's, held to `ml-dsa`'s own encodings at compile time.
#[cfg(feature = "post-quantum")]
const _: () = assert!(size_of::<ml_dsa::EncodedVerifyingKey<ml_dsa::MlDsa65>>() == PUBLIC_KEY_LEN);
#[cfg(feature = "post-quantum")]
const _: () = assert!(size_of::<ml_dsa::EncodedSignature<ml_dsa::MlDsa65>>() == SIGNATURE_LEN);

/// The dotted identifier of ML-DSA-65 (RFC 9881).
pub const ID_ML_DSA_65: &str = "2.16.840.1.101.3.4.3.18";

/// Whether the algorithm identifier `oid`, in dotted form, names ML-DSA-65, and nothing else: no
/// error is built for another parameter set. It compares names alone, in every build; a product
/// asks it only where [`available`] answers that the build carries ML-DSA-65
/// (DEV-post-quantum-in-tls-pki §5).
#[must_use]
pub fn names_ml_dsa_65(oid: &str) -> bool {
    oid == ID_ML_DSA_65
}

/// What reading or making an ML-DSA-65 key answers in a build without `post-quantum`.
#[cfg(not(feature = "post-quantum"))]
pub(crate) const ABSENT: &str =
    "this build carries no ML-DSA-65: it is built without the post-quantum \
                          feature";

/// Whether this build carries ML-DSA-65: `true` only with `post-quantum`
/// (DEV-post-quantum-in-tls-pki §4). A product passes this answer to each check that differs
/// with it.
#[must_use]
pub const fn available() -> bool {
    cfg!(feature = "post-quantum")
}

/// An ML-DSA-65 public key, decoded once (PKG-signatures-hybrid-ml-dsa §5 and §6). Without
/// `post-quantum` no value of it exists: [`PublicKey::from_bytes`] fails.
#[derive(Clone)]
pub struct PublicKey(Decoded);

/// The decoded key, boxed: it is a few kilobytes.
#[cfg(feature = "post-quantum")]
type Decoded = Box<ml_dsa::VerifyingKey<ml_dsa::MlDsa65>>;

/// A build without `post-quantum` decodes no key: no value of this type exists.
#[cfg(not(feature = "post-quantum"))]
#[derive(Clone)]
enum Decoded {}

impl PublicKey {
    /// Decodes the hex form of the raw encoding, as `verification_key_ml_dsa` takes it.
    ///
    /// # Errors
    /// Returns what is wrong with it: not hex, not the 1 952 bytes of an ML-DSA-65 key, or a build
    /// that carries no ML-DSA-65.
    pub fn from_hex(text: &str) -> Result<Self, String> {
        let bytes = hex::decode(text.trim()).map_err(|e| format!("not valid hex: {e}"))?;
        Self::from_bytes(&bytes)
    }

    /// Decodes the raw encoding of FIPS 204 (`pkEncode`).
    ///
    /// # Errors
    /// Returns an error when `bytes` is not 1 952 bytes long, and one saying the build carries no
    /// ML-DSA-65 in a build without `post-quantum`. With it, every encoding of that length is a
    /// key.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() != PUBLIC_KEY_LEN {
            return Err(format!(
                "an ML-DSA-65 public key is {PUBLIC_KEY_LEN} bytes ({} hex characters), not {}",
                PUBLIC_KEY_LEN * 2,
                bytes.len()
            ));
        }
        #[cfg(feature = "post-quantum")]
        {
            // The length is checked above, so this conversion does not fail; its error stays
            // mapped rather than unwrapped, as the crate takes no panic on input.
            let encoded = ml_dsa::EncodedVerifyingKey::<ml_dsa::MlDsa65>::try_from(bytes)
                .map_err(|_| format!("an ML-DSA-65 public key is {PUBLIC_KEY_LEN} bytes"))?;
            Ok(Self(Box::new(ml_dsa::VerifyingKey::decode(&encoded))))
        }
        #[cfg(not(feature = "post-quantum"))]
        Err(ABSENT.to_string())
    }

    /// The raw encoding, as [`from_bytes`](Self::from_bytes) reads it.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        #[cfg(feature = "post-quantum")]
        return self.0.encode().to_vec();
        #[cfg(not(feature = "post-quantum"))]
        match self.0 {}
    }

    /// Whether `signature` is an ML-DSA-65 signature over `message` by this key: the pure variant
    /// with an empty context string (PKG-signatures-hybrid-ml-dsa §1).
    #[must_use]
    pub fn verifies(&self, message: &[u8], signature: &[u8]) -> bool {
        #[cfg(feature = "post-quantum")]
        return linked::signed_by(&self.0, message, signature);
        #[cfg(not(feature = "post-quantum"))]
        {
            let _ = (message, signature);
            match self.0 {}
        }
    }
}

/// The key is public, and nearly 2 KB of hex says nothing in a log line.
impl std::fmt::Debug for PublicKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PublicKey(..)")
    }
}

/// An ML-DSA-65 signing key. Its seed and its expanded key are wiped when it is dropped:
/// `ml-dsa` is built with `zeroize` (SEC-secrets-wiped-client-copies-locked). Without
/// `post-quantum` no value of it exists: [`MlDsaKey::generate`] and [`MlDsaKey::from_pkcs8_der`]
/// fail saying the build carries no ML-DSA-65.
pub struct MlDsaKey(Signing);

/// The signing key, boxed: it is a few kilobytes.
#[cfg(feature = "post-quantum")]
type Signing = Box<ml_dsa::SigningKey<ml_dsa::MlDsa65>>;

/// A build without `post-quantum` holds no signing key: no value of this type exists.
#[cfg(not(feature = "post-quantum"))]
enum Signing {}

/// The key is a secret, so a `Debug` never prints it.
impl std::fmt::Debug for MlDsaKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MlDsaKey").finish_non_exhaustive()
    }
}

/// The operations of a signing key in a build without `post-quantum`, with the signatures a build
/// with it has (DEV-post-quantum-in-tls-pki §4): a key is never made, so the rest never runs.
#[cfg(not(feature = "post-quantum"))]
impl MlDsaKey {
    /// A fresh key; fails, as the build carries no ML-DSA-65.
    ///
    /// # Errors
    /// Returns that the build carries no ML-DSA-65.
    pub fn generate() -> Result<Self, String> {
        Err(ABSENT.to_string())
    }

    /// The key a PKCS#8 document (DER) holds; fails, as the build carries no ML-DSA-65.
    ///
    /// # Errors
    /// Returns that the build carries no ML-DSA-65.
    pub fn from_pkcs8_der(der: &[u8]) -> Result<Self, String> {
        let _ = der;
        Err(ABSENT.to_string())
    }

    /// The key as PKCS#8 PEM in the `seed` form.
    ///
    /// # Errors
    /// Never returns: no key exists.
    pub fn to_pkcs8_pem(&self) -> Result<zeroize::Zeroizing<String>, String> {
        match self.0 {}
    }

    /// The public key, FIPS 204's 1 952 bytes.
    #[must_use]
    pub fn public_key(&self) -> Vec<u8> {
        match self.0 {}
    }

    /// The public key as a SubjectPublicKeyInfo (DER).
    ///
    /// # Errors
    /// Never returns: no key exists.
    pub fn spki(&self) -> Result<Vec<u8>, String> {
        match self.0 {}
    }

    /// An ML-DSA-65 signature over `message`.
    ///
    /// # Errors
    /// Never returns: no key exists.
    pub fn sign(&self, message: &[u8]) -> Result<Vec<u8>, String> {
        let _ = message;
        match self.0 {}
    }
}

/// Whether `signature` is an ML-DSA-65 signature over `message` by the public key `public_key`,
/// FIPS 204's 1 952 bytes, in the pure variant with an empty context: the raw key rustls and webpki
/// hand `fleet-tls`'s verification algorithm. A key or a signature of another length, ML-DSA-44's
/// or ML-DSA-87's among them, does not verify, and in a build without `post-quantum` nothing does.
///
/// The key is decoded as [`PublicKey`] decodes it, without boxing it, since a TLS handshake asks
/// this once per signature; the signature is checked by the code that `verify` uses for the key
/// of a SubjectPublicKeyInfo, so the entries cannot drift apart.
#[must_use]
pub fn verifies(public_key: &[u8], message: &[u8], signature: &[u8]) -> bool {
    #[cfg(feature = "post-quantum")]
    return ml_dsa::EncodedVerifyingKey::<ml_dsa::MlDsa65>::try_from(public_key).is_ok_and(
        |encoded| {
            linked::signed_by(
                &ml_dsa::VerifyingKey::<ml_dsa::MlDsa65>::decode(&encoded),
                message,
                signature,
            )
        },
    );
    #[cfg(not(feature = "post-quantum"))]
    {
        let _ = (public_key, message, signature);
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The run-time answer is the feature: "absent" without it, "present" with it.
    /// Verifies: DEV-post-quantum-in-tls-pki
    #[test]
    fn the_answer_is_whether_the_build_carries_the_feature() {
        assert_eq!(available(), cfg!(feature = "post-quantum"));
    }

    /// Without the feature a key of the right length, in bytes or hex, is refused saying the build
    /// carries no ML-DSA-65, and no signature verifies; one of another length is refused by it,
    /// as in a build with the feature.
    /// Verifies: DEV-post-quantum-in-tls-pki
    #[cfg(not(feature = "post-quantum"))]
    #[test]
    fn without_the_feature_a_key_is_refused_and_nothing_verifies() {
        assert!(!available());
        let key = [7u8; PUBLIC_KEY_LEN];
        assert_eq!(PublicKey::from_bytes(&key).expect_err("absent"), ABSENT);
        assert_eq!(
            PublicKey::from_hex(&hex::encode(key)).expect_err("absent"),
            ABSENT
        );
        assert!(ABSENT.contains("carries no ML-DSA-65"), "{ABSENT}");
        let short = PublicKey::from_bytes(&key[..32]).expect_err("short");
        assert!(short.contains("1952"), "{short}");
        assert!(PublicKey::from_hex("zz").expect_err("hex").contains("hex"));
        assert!(!verifies(&key, b"a message", &[0; SIGNATURE_LEN]));
    }

    /// Without the feature no signing key is made, fresh or read from a PKCS#8 `seed` form, and
    /// a key file of ML-DSA-65 is no key at all; the identifier is still told apart by its name.
    /// Verifies: DEV-post-quantum-in-tls-pki
    #[cfg(not(feature = "post-quantum"))]
    #[test]
    fn without_the_feature_no_signing_key_is_made() {
        assert_eq!(MlDsaKey::generate().expect_err("absent"), ABSENT);
        // The PKCS#8 `seed` form of RFC 9881: version 0, ML-DSA-65's identifier, a 32-byte seed.
        let mut pkcs8 = vec![
            0x30, 0x34, 0x02, 0x01, 0x00, 0x30, 0x0b, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65,
            0x03, 0x04, 0x03, 0x12, 0x04, 0x22, 0x80, 0x20,
        ];
        pkcs8.extend_from_slice(&[7; 32]);
        assert_eq!(
            MlDsaKey::from_pkcs8_der(&pkcs8).expect_err("absent"),
            ABSENT
        );
        assert!(crate::key::Key::generate_ml_dsa_65().is_err());
        assert!(names_ml_dsa_65(ID_ML_DSA_65));
        assert!(!names_ml_dsa_65("2.16.840.1.101.3.4.3.17"));
    }

    /// With the feature a key reads back from its bytes and its hex form, verifies what its
    /// signing key signed, and refuses a flipped signature.
    /// Verifies: DEV-post-quantum-in-tls-pki, PKG-signatures-hybrid-ml-dsa
    #[cfg(feature = "post-quantum")]
    #[test]
    fn with_the_feature_a_key_reads_back_and_verifies() {
        assert!(available());
        let signing = MlDsaKey::generate().expect("a key");
        let raw = signing.public_key();
        let key = PublicKey::from_bytes(&raw).expect("a public key");
        assert_eq!(key.to_bytes(), raw);
        let from_hex = PublicKey::from_hex(&hex::encode(&raw)).expect("from hex");
        assert_eq!(from_hex.to_bytes(), raw);
        let signature = signing.sign(b"a statement").expect("a signature");
        assert_eq!(signature.len(), SIGNATURE_LEN);
        assert!(key.verifies(b"a statement", &signature));
        let mut flipped = signature.clone();
        flipped[7] ^= 1;
        assert!(!key.verifies(b"a statement", &flipped));
        assert!(!key.verifies(b"another statement", &signature));
    }
}
