//! ML-DSA-65 of FIPS 204: the keys, requests and certificates of the Agent plane
//! (SEC-agent-plane-ml-dsa-chains §1 to §5), and the public key a package or floor pair is
//! verified with (PKG-signatures-hybrid-ml-dsa §1, §3).
//!
//! The whole module stands in every build, with the same signatures
//! (DEV-post-quantum-in-tls-pki §4):
//!
//! - [`available`] answers whether the build carries ML-DSA-65;
//! - [`PublicKey`] is an ML-DSA-65 public key read from its bytes or its hex form;
//! - [`verifies`] and [`verify`] tell whether a signature verifies against such a key;
//! - [`MlDsaKey`] is an ML-DSA-65 signing key, made fresh, derived from its 32-byte seed, or read
//!   through [`crate::key::Key`], as the Server's TLS identity reads it;
//! - [`names_ml_dsa_65`] and [`is_ml_dsa_65`] tell the algorithm identifier of ML-DSA-65 apart;
//! - [`request`] reads an ML-DSA-65 request and [`build_request`] builds one;
//! - with `issue` as well, an ML-DSA-65 [`Authority`] issues a [`Leaf`];
//! - [`Subject`] and [`AltName`] are the names they take, and [`certificate_pem`] and
//!   [`request_pem`] give the PEM of what they build.
//!
//! Without `post-quantum` the answer is "absent", and every operation that needs ML-DSA-65 fails
//! saying the build carries no ML-DSA-65: reading a key of the right length, making a signing key,
//! reading or building a request, and the PEM of what is built. No signature verifies, and as no
//! signing key is ever made, no `Authority` is either. The code that links `ml-dsa` and
//! `x509-cert` stands only in a build with `post-quantum`, in the module `linked`.

#[cfg(feature = "post-quantum")]
mod linked;
mod names;

pub use names::{AltName, Subject};

/// The length of an ML-DSA-65 public key (FIPS 204, Table 2).
pub const PUBLIC_KEY_LEN: usize = 1952;

/// The length of an ML-DSA-65 signature (FIPS 204, Table 2).
pub const SIGNATURE_LEN: usize = 3309;

/// The length of the seed an ML-DSA-65 key is derived from, FIPS 204's `ξ`.
pub const SEED_LEN: usize = 32;

// The sizes above are FIPS 204's, held to `ml-dsa`'s own encodings at compile time.
#[cfg(feature = "post-quantum")]
const _: () = assert!(size_of::<ml_dsa::EncodedVerifyingKey<ml_dsa::MlDsa65>>() == PUBLIC_KEY_LEN);
#[cfg(feature = "post-quantum")]
const _: () = assert!(size_of::<ml_dsa::EncodedSignature<ml_dsa::MlDsa65>>() == SIGNATURE_LEN);
#[cfg(feature = "post-quantum")]
const _: () = assert!(size_of::<ml_dsa::Seed>() == SEED_LEN);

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

/// The dotted identifiers of RFC 9881 and the parameter set each names.
const PARAMETER_SETS: [(&str, &str); 3] = [
    ("2.16.840.1.101.3.4.3.17", "ML-DSA-44"),
    (ID_ML_DSA_65, "ML-DSA-65"),
    ("2.16.840.1.101.3.4.3.19", "ML-DSA-87"),
];

/// The one parameter set taken (SEC-agent-plane-ml-dsa-chains §1).
const ML_DSA_65: &str = "ML-DSA-65";

/// Whether the algorithm identifier `oid`, in dotted form, names ML-DSA-65: `Ok(false)` for an
/// algorithm that is no ML-DSA at all. It compares names alone, in every build; a product asks it
/// only where [`available`] answers that the build carries ML-DSA-65
/// (DEV-post-quantum-in-tls-pki §5).
///
/// # Errors
/// Returns why `what` is refused when `oid` names ML-DSA-44 or ML-DSA-87, naming the set.
pub fn is_ml_dsa_65(oid: &str, what: &str) -> Result<bool, String> {
    match PARAMETER_SETS.iter().find(|(id, _)| *id == oid) {
        None => Ok(false),
        Some((_, set)) if *set == ML_DSA_65 => Ok(true),
        Some((_, set)) => Err(format!("{what} is {set}; only {ML_DSA_65} is taken")),
    }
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
/// `post-quantum` no value of it exists: [`MlDsaKey::generate`], [`MlDsaKey::from_seed`] and
/// [`MlDsaKey::from_pkcs8_der`] fail saying the build carries no ML-DSA-65.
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

    /// The key a 32-byte seed derives; fails, as the build carries no ML-DSA-65.
    ///
    /// # Errors
    /// Returns an error when `seed` is not [`SEED_LEN`] bytes long, and else that the build
    /// carries no ML-DSA-65.
    pub fn from_seed(seed: &[u8]) -> Result<Self, String> {
        check_seed(seed)?;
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

/// Refuses a seed that is not [`SEED_LEN`] bytes long, in every build.
fn check_seed(seed: &[u8]) -> Result<(), String> {
    if seed.len() == SEED_LEN {
        Ok(())
    } else {
        Err(format!("a seed is {SEED_LEN} bytes, not {}", seed.len()))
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

/// Whether `signature` is an ML-DSA-65 signature over `message` by the key of the
/// SubjectPublicKeyInfo `spki` (DER), in the pure variant with an empty context.
///
/// # Errors
/// Returns why it is not: a key that is no ML-DSA-65 key, ML-DSA-44's and ML-DSA-87's named, a
/// signature that does not verify, or a build that carries no ML-DSA-65.
pub fn verify(spki: &[u8], message: &[u8], signature: &[u8]) -> Result<(), String> {
    #[cfg(feature = "post-quantum")]
    return linked::verify(spki, message, signature);
    #[cfg(not(feature = "post-quantum"))]
    {
        let _ = (spki, message, signature);
        Err(ABSENT.to_string())
    }
}

/// What an ML-DSA-65 request asks for, its self-signature verified.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// The key it asks to be certified, as a SubjectPublicKeyInfo (DER).
    pub key: Vec<u8>,
    /// The SAN URIs it asks for, in their order.
    pub uris: Vec<String>,
}

/// The ML-DSA request `der`, its self-signature verified with ML-DSA-65, or `Ok(None)` for a
/// request whose key is no ML-DSA key at all, which is the classical reader's.
///
/// # Errors
/// Returns why the request is refused:
/// - it does not parse, or is not in the one DER encoding its content has;
/// - its key or its signature algorithm is ML-DSA-44 or ML-DSA-87, naming the set;
/// - its signature algorithm is not ML-DSA-65 with absent parameters, or its signature does not
///   verify;
/// - the build carries no ML-DSA-65.
pub fn request(der: &[u8]) -> Result<Option<Request>, String> {
    #[cfg(feature = "post-quantum")]
    return linked::request(der);
    #[cfg(not(feature = "post-quantum"))]
    {
        let _ = der;
        Err(ABSENT.to_string())
    }
}

/// A request for `key` naming `subject` and asking for the SAN URIs `uris`, signed with `key`:
/// what a Client sends to move to ML-DSA (SEC-agent-plane-ml-dsa-chains §13). DER.
///
/// # Errors
/// Returns an error when an attribute or a URI cannot be encoded, or the request cannot be encoded
/// or signed. Without `post-quantum` no key exists to call it with.
pub fn build_request(
    key: &MlDsaKey,
    subject: &Subject,
    uris: &[String],
) -> Result<Vec<u8>, String> {
    #[cfg(feature = "post-quantum")]
    return linked::build_request(key, subject, uris);
    #[cfg(not(feature = "post-quantum"))]
    {
        let _ = (subject, uris);
        match key.0 {}
    }
}

/// The certificate `der` as PEM, as an ML-DSA-65 CA's certificates are written.
///
/// # Errors
/// Returns an error when it cannot be encoded, or the build carries no ML-DSA-65.
pub fn certificate_pem(der: &[u8]) -> Result<String, String> {
    #[cfg(feature = "post-quantum")]
    return linked::pem("CERTIFICATE", der)
        .map_err(|e| format!("cannot encode the certificate: {e}"));
    #[cfg(not(feature = "post-quantum"))]
    {
        let _ = der;
        Err(ABSENT.to_string())
    }
}

/// The request `der` as PEM, as a Client sends an ML-DSA-65 request.
///
/// # Errors
/// Returns an error when it cannot be encoded, or the build carries no ML-DSA-65.
pub fn request_pem(der: &[u8]) -> Result<String, String> {
    #[cfg(feature = "post-quantum")]
    return linked::pem("CERTIFICATE REQUEST", der)
        .map_err(|e| format!("cannot encode the request: {e}"));
    #[cfg(not(feature = "post-quantum"))]
    {
        let _ = der;
        Err(ABSENT.to_string())
    }
}

/// A leaf an ML-DSA CA issues.
#[cfg(feature = "issue")]
pub struct Leaf {
    /// What it is for.
    pub role: crate::issue::Role,
    /// Its subject.
    pub subject: Subject,
    /// Its subject alternative names, none for no extension.
    pub names: Vec<AltName>,
    /// The key it certifies, an ML-DSA-65 SubjectPublicKeyInfo (DER).
    pub key: Vec<u8>,
    /// How far its life starts before it is signed; more than [`crate::issue::CLOCK_SKEW`] is
    /// taken as [`crate::issue::CLOCK_SKEW`].
    pub skew: std::time::Duration,
    /// When its life ends.
    pub not_after: std::time::SystemTime,
}

/// An ML-DSA-65 CA: its certificate and its key. Without `post-quantum` no value of it exists, as
/// no ML-DSA-65 key does.
#[cfg(feature = "issue")]
pub struct Authority(Held);

/// The CA's certificate, its subject and its key.
#[cfg(all(feature = "issue", feature = "post-quantum"))]
type Held = linked::Held;

/// A build without `post-quantum` holds no CA: no value of this type exists.
#[cfg(all(feature = "issue", not(feature = "post-quantum")))]
enum Held {}

#[cfg(feature = "issue")]
impl Authority {
    /// The CA of the certificate `der` and its key `key`.
    ///
    /// # Errors
    /// Returns an error when `der` is no certificate or `key` is not its key.
    pub fn new(der: &[u8], key: MlDsaKey) -> Result<Self, String> {
        #[cfg(feature = "post-quantum")]
        return linked::Held::new(der, key).map(Self);
        #[cfg(not(feature = "post-quantum"))]
        {
            let _ = der;
            match key.0 {}
        }
    }

    /// A self-signed CA of `key` named `subject`, whose life starts
    /// [`crate::issue::CLOCK_SKEW`] before it is signed and ends at `not_after`: `CA:TRUE` with a
    /// path length of zero, `keyCertSign` and `cRLSign`, as the operator program makes a classical
    /// CA (SEC-agent-plane-ml-dsa-chains §2).
    ///
    /// # Errors
    /// Returns an error when an attribute cannot be encoded, the system has no secure random
    /// source, or the certificate cannot be built.
    pub fn self_signed(
        key: MlDsaKey,
        subject: &Subject,
        not_after: std::time::SystemTime,
    ) -> Result<Self, String> {
        #[cfg(feature = "post-quantum")]
        return linked::Held::self_signed(key, subject, not_after).map(Self);
        #[cfg(not(feature = "post-quantum"))]
        {
            let _ = (subject, not_after);
            match key.0 {}
        }
    }

    /// The CA's certificate, DER.
    #[must_use]
    pub fn certificate(&self) -> &[u8] {
        #[cfg(feature = "post-quantum")]
        return self.0.certificate();
        #[cfg(not(feature = "post-quantum"))]
        match self.0 {}
    }

    /// The certificate of `leaf`, signed by this CA, DER: `CA:FALSE`, `digitalSignature` alone,
    /// the extended key usage of its role alone, its names in their order, and a random serial of
    /// its own.
    ///
    /// # Errors
    /// Returns an error when the leaf's key is no ML-DSA-65 key, ML-DSA-44's and ML-DSA-87's
    /// named, a name cannot be encoded, the system has no secure random source, or the certificate
    /// cannot be built.
    pub fn issue(&self, leaf: Leaf) -> Result<Vec<u8>, String> {
        #[cfg(feature = "post-quantum")]
        return self.0.issue(leaf);
        #[cfg(not(feature = "post-quantum"))]
        {
            let _ = leaf;
            match self.0 {}
        }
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

    /// Without the feature no signing key is made, fresh, from its 32-byte seed or read from a
    /// PKCS#8 `seed` form, and a key file of ML-DSA-65 is no key at all; the identifier is still told apart by its name.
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
        // A package key from its seed: refused for the build, and a seed of another length is
        // refused by its length, as in a build with the feature. `public_key` and `sign` take a
        // key, and none is made.
        assert_eq!(
            MlDsaKey::from_seed(&[7; SEED_LEN]).expect_err("absent"),
            ABSENT
        );
        assert_eq!(
            MlDsaKey::from_seed(&[7; 31]).expect_err("short"),
            "a seed is 32 bytes, not 31"
        );
        assert!(names_ml_dsa_65(ID_ML_DSA_65));
        assert!(!names_ml_dsa_65("2.16.840.1.101.3.4.3.17"));
    }

    /// Without the feature a request is neither read nor built and no CA is made or issues a
    /// leaf: reading one fails saying the build carries no ML-DSA-65, and so does the key that
    /// building a request or making an `Authority` takes; nothing verifies, and no PEM is given of
    /// what would be built. A classical request is not told apart either.
    /// Verifies: DEV-post-quantum-in-tls-pki
    #[cfg(not(feature = "post-quantum"))]
    #[test]
    fn without_the_feature_no_request_is_read_or_built_and_no_ca_issues() {
        let classical = rcgen::CertificateParams::new(vec!["edge".to_string()])
            .expect("params")
            .serialize_request(&rcgen::KeyPair::generate().expect("key"))
            .expect("csr");
        assert_eq!(request(classical.der()).expect_err("absent"), ABSENT);
        assert_eq!(request(b"not a request").expect_err("absent"), ABSENT);
        assert_eq!(
            verify(&[0; 32], b"a message", &[0; SIGNATURE_LEN]).expect_err("absent"),
            ABSENT
        );
        assert_eq!(certificate_pem(b"der").expect_err("absent"), ABSENT);
        assert_eq!(request_pem(b"der").expect_err("absent"), ABSENT);
        // `build_request`, `Authority::new` and `Authority::self_signed` take a key, and none is
        // made.
        assert_eq!(MlDsaKey::generate().expect_err("absent"), ABSENT);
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
