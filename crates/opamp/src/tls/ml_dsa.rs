//! ML-DSA-65 in the TLS provider (SEC-agent-plane-ml-dsa-chains §1, §3): a signature
//! verification algorithm mapped to the codepoint `0x0905`, beside `ring`'s, and a key provider
//! that loads an ML-DSA-65 key in the PKCS#8 `seed` form and hands every other key to `ring`.
//!
//! Everything here goes through rustls' public traits, so `ring` stays the provider and no C
//! enters the build. ML-DSA is the pure variant with an empty context; a signature is hedged with
//! randomness from `ring`'s system random source. A key is ML-DSA-65 alone: a public key, a
//! signature or a private key of ML-DSA-44 or ML-DSA-87 is refused, not read.

use std::sync::{Arc, LazyLock};

use ml_dsa::signature::rand_core::{TryCryptoRng, TryRng};
use ml_dsa::{EncodedVerifyingKey, MlDsa65, Seed};
use ring::rand::SecureRandom as _;
use rustls::crypto::{KeyProvider, WebPkiSupportedAlgorithms};
use rustls::pki_types::{
    alg_id, AlgorithmIdentifier, InvalidSignature, PrivateKeyDer, SignatureVerificationAlgorithm,
    SubjectPublicKeyInfoDer,
};
use rustls::sign::{Signer, SigningKey};
use rustls::{SignatureAlgorithm, SignatureScheme};
use zeroize::Zeroize as _;

/// The length of an ML-DSA-65 public key (FIPS 204, Table 2).
pub const PUBLIC_KEY_LEN: usize = 1952;

/// The length of an ML-DSA-65 signature (FIPS 204, Table 2).
pub const SIGNATURE_LEN: usize = 3309;

/// What a PKCS#8 file of an ML-DSA-65 key in the `seed` form holds before its seed: the version
/// 0, the algorithm identifier of RFC 9881 with absent parameters, and the `[0]` tag of a
/// 32-byte seed inside the private key's octet string.
const SEED_PKCS8_PREFIX: [u8; 22] = [
    0x30, 0x34, 0x02, 0x01, 0x00, 0x30, 0x0b, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04,
    0x03, 0x12, 0x04, 0x22, 0x80, 0x20,
];

/// The DER of an ML-DSA-65 SubjectPublicKeyInfo before its key: a SEQUENCE of the algorithm
/// identifier and a BIT STRING of 1 952 bytes with no unused bits.
const SPKI_PREFIX: [u8; 22] = [
    0x30, 0x82, 0x07, 0xb2, 0x30, 0x0b, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x03,
    0x12, 0x03, 0x82, 0x07, 0xa1, 0x00,
];

/// Whether `signature` is an ML-DSA-65 signature over `message` by the public key `public_key`,
/// in the pure variant with an empty context. A key or a signature of another length, ML-DSA-44's
/// or ML-DSA-87's among them, does not verify.
#[must_use]
pub fn verifies(public_key: &[u8], message: &[u8], signature: &[u8]) -> bool {
    let Ok(encoded) = EncodedVerifyingKey::<MlDsa65>::try_from(public_key) else {
        return false;
    };
    let key = ml_dsa::VerifyingKey::<MlDsa65>::decode(&encoded);
    ml_dsa::Signature::<MlDsa65>::try_from(signature)
        .is_ok_and(|signature| key.verify_with_context(message, b"", &signature))
}

/// The issuer of the certificate `der`, as the DER of its name, outer SEQUENCE included: the form
/// in which a ClientHello names a CA in `certificate_authorities`. `None` when `der` is not a
/// certificate this reader can walk.
#[cfg(feature = "server")]
#[must_use]
pub(crate) fn issuer_of(der: &[u8]) -> Option<Vec<u8>> {
    let rest = from_issuer(der)?;
    let (_, after) = element(rest, 0x30)?; // issuer
    Some(rest[..rest.len() - after.len()].to_vec())
}

/// Whether the key the certificate `der` certifies is an ML-DSA-65 key, by the algorithm
/// identifier of its SubjectPublicKeyInfo: what makes a CA of a trust file an ML-DSA anchor.
#[cfg(feature = "client")]
#[must_use]
fn certifies_ml_dsa_65(der: &[u8]) -> bool {
    let algorithm = || {
        let (_, rest) = element(from_issuer(der)?, 0x30)?; // issuer
        let (_, rest) = element(rest, 0x30)?; // validity
        let (_, rest) = element(rest, 0x30)?; // subject
        let (spki, _) = element(rest, 0x30)?;
        let (algorithm, _) = element(spki, 0x30)?;
        Some(algorithm)
    };
    algorithm() == Some(alg_id::ML_DSA_65.as_ref())
}

/// The fields of the certificate `der`'s TBSCertificate from its issuer on.
fn from_issuer(der: &[u8]) -> Option<&[u8]> {
    let (certificate, _) = element(der, 0x30)?;
    let (tbs, _) = element(certificate, 0x30)?;
    let mut rest = tbs;
    // `[0] EXPLICIT Version`, absent in a version 1 certificate.
    if rest.first() == Some(&0xa0) {
        rest = element(rest, 0xa0)?.1;
    }
    let (_, rest) = element(rest, 0x02)?; // serialNumber
    let (_, rest) = element(rest, 0x30)?; // signature
    Some(rest)
}

/// The content of the DER element at the start of `input` when its tag is `tag`, and what follows
/// it. A length is read in up to four octets.
fn element(input: &[u8], tag: u8) -> Option<(&[u8], &[u8])> {
    let (&found, rest) = input.split_first()?;
    if found != tag {
        return None;
    }
    let (&first, rest) = rest.split_first()?;
    let (length, rest) = if first < 0x80 {
        (usize::from(first), rest)
    } else {
        let octets = usize::from(first & 0x7f);
        if octets == 0 || octets > 4 || rest.len() < octets {
            return None;
        }
        let length = rest[..octets]
            .iter()
            .fold(0usize, |length, &octet| (length << 8) | usize::from(octet));
        (length, &rest[octets..])
    };
    (rest.len() >= length).then(|| rest.split_at(length))
}

/// ML-DSA-65 as webpki and rustls verify it: a certificate's signature and a CertificateVerify.
#[derive(Debug)]
struct MlDsa65Verification;

impl SignatureVerificationAlgorithm for MlDsa65Verification {
    fn verify_signature(
        &self,
        public_key: &[u8],
        message: &[u8],
        signature: &[u8],
    ) -> Result<(), InvalidSignature> {
        verifies(public_key, message, signature)
            .then_some(())
            .ok_or(InvalidSignature)
    }

    fn public_key_alg_id(&self) -> AlgorithmIdentifier {
        alg_id::ML_DSA_65
    }

    fn signature_alg_id(&self) -> AlgorithmIdentifier {
        alg_id::ML_DSA_65
    }
}

/// The verification algorithm of ML-DSA-65, as the provider holds it beside `ring`'s.
pub static ML_DSA_65: &dyn SignatureVerificationAlgorithm = &MlDsa65Verification;

/// The one algorithm `0x0905` maps to.
static ML_DSA_65_ALONE: &[&dyn SignatureVerificationAlgorithm] = &[&MlDsa65Verification];

/// `ring`'s algorithms, then ML-DSA-65.
static ALL: LazyLock<Vec<&'static dyn SignatureVerificationAlgorithm>> = LazyLock::new(|| {
    let mut all = rustls::crypto::ring::default_provider()
        .signature_verification_algorithms
        .all
        .to_vec();
    all.push(ML_DSA_65);
    all
});

/// `ring`'s schemes, then `0x0905`, last: the classical schemes keep the order a peer has seen.
static MAPPING: LazyLock<
    Vec<(
        SignatureScheme,
        &'static [&'static dyn SignatureVerificationAlgorithm],
    )>,
> = LazyLock::new(|| {
    let mut mapping = rustls::crypto::ring::default_provider()
        .signature_verification_algorithms
        .mapping
        .to_vec();
    mapping.push((SignatureScheme::ML_DSA_65, ML_DSA_65_ALONE));
    mapping
});

/// The algorithms the provider verifies: `ring`'s and ML-DSA-65, mapped to `0x0905`.
pub(crate) fn algorithms() -> WebPkiSupportedAlgorithms {
    WebPkiSupportedAlgorithms {
        all: ALL.as_slice(),
        mapping: MAPPING.as_slice(),
    }
}

/// The key provider: an ML-DSA-65 key in the PKCS#8 `seed` form becomes an ML-DSA signing key,
/// and every other key goes to `ring`'s key provider.
#[derive(Debug)]
struct Keys;

impl KeyProvider for Keys {
    fn load_private_key(
        &self,
        key_der: PrivateKeyDer<'static>,
    ) -> Result<Arc<dyn SigningKey>, rustls::Error> {
        if let PrivateKeyDer::Pkcs8(pkcs8) = &key_der {
            if let Some(seed) = seed_of(pkcs8.secret_pkcs8_der()) {
                let key = MlDsaKey::from_seed(seed);
                // The PKCS#8 holds the seed in clear; it goes once the key is expanded
                // (SEC-secrets-wiped-client-copies-locked).
                drop(zeroize::Zeroizing::new(key_der));
                return Ok(Arc::new(key));
            }
        }
        rustls::crypto::ring::default_provider()
            .key_provider
            .load_private_key(key_der)
    }
}

/// The key provider the provider holds.
pub(crate) static KEYS: &dyn KeyProvider = &Keys;

/// The 32-byte seed of a PKCS#8 ML-DSA-65 key in the `seed` form, or `None` for any other key.
fn seed_of(pkcs8: &[u8]) -> Option<&[u8]> {
    pkcs8
        .strip_prefix(SEED_PKCS8_PREFIX.as_slice())
        .filter(|seed| seed.len() == 32)
}

/// An ML-DSA-65 signing key and the DER of its public key. Its seed and its expanded key are
/// wiped when the last signer that holds it is dropped (SEC-secrets-wiped-client-copies-locked).
struct MlDsaKey {
    key: Arc<ml_dsa::SigningKey<MlDsa65>>,
    spki: Vec<u8>,
}

impl MlDsaKey {
    /// The key a 32-byte `seed` expands to. The copy of the seed made here is wiped.
    fn from_seed(seed: &[u8]) -> Self {
        let mut held = Seed::default();
        held.copy_from_slice(seed);
        let key = ml_dsa::SigningKey::<MlDsa65>::from_seed(&held);
        held.zeroize();
        let mut spki = SPKI_PREFIX.to_vec();
        spki.extend_from_slice(&key.expanded_key().verifying_key().encode());
        Self {
            key: Arc::new(key),
            spki,
        }
    }
}

/// The key is a secret, so a `Debug` of a configuration never prints it.
impl std::fmt::Debug for MlDsaKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MlDsaKey").finish_non_exhaustive()
    }
}

impl SigningKey for MlDsaKey {
    fn choose_scheme(&self, offered: &[SignatureScheme]) -> Option<Box<dyn Signer>> {
        offered
            .contains(&SignatureScheme::ML_DSA_65)
            .then(|| Box::new(MlDsaSigner(Arc::clone(&self.key))) as Box<dyn Signer>)
    }

    fn public_key(&self) -> Option<SubjectPublicKeyInfoDer<'_>> {
        Some(SubjectPublicKeyInfoDer::from(self.spki.as_slice()))
    }

    fn algorithm(&self) -> SignatureAlgorithm {
        // ML-DSA has no `SignatureAlgorithm` of TLS 1.2; the low byte of `0x0905` stands for it.
        SignatureAlgorithm::Unknown(0x05)
    }
}

/// Signs a CertificateVerify with `0x0905`.
struct MlDsaSigner(Arc<ml_dsa::SigningKey<MlDsa65>>);

impl std::fmt::Debug for MlDsaSigner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MlDsaSigner").finish_non_exhaustive()
    }
}

impl Signer for MlDsaSigner {
    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, rustls::Error> {
        self.0
            .expanded_key()
            .sign_randomized(message, b"", &mut SystemRandom)
            .map(|signature| signature.encode().to_vec())
            .map_err(|_| rustls::Error::General("cannot sign with the ML-DSA-65 key".into()))
    }

    fn scheme(&self) -> SignatureScheme {
        SignatureScheme::ML_DSA_65
    }
}

/// `ring`'s system random source, as the randomness that hedges an ML-DSA signature.
struct SystemRandom;

/// The system random source failed to fill a buffer.
#[derive(Debug)]
struct Unavailable;

impl std::fmt::Display for Unavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the system random source is unavailable")
    }
}

impl std::error::Error for Unavailable {}

impl TryRng for SystemRandom {
    type Error = Unavailable;

    fn try_next_u32(&mut self) -> Result<u32, Self::Error> {
        let mut bytes = [0u8; 4];
        self.try_fill_bytes(&mut bytes)?;
        Ok(u32::from_le_bytes(bytes))
    }

    fn try_next_u64(&mut self) -> Result<u64, Self::Error> {
        let mut bytes = [0u8; 8];
        self.try_fill_bytes(&mut bytes)?;
        Ok(u64::from_le_bytes(bytes))
    }

    fn try_fill_bytes(&mut self, dst: &mut [u8]) -> Result<(), Self::Error> {
        ring::rand::SystemRandom::new()
            .fill(dst)
            .map_err(|_| Unavailable)
    }
}

impl TryCryptoRng for SystemRandom {}

/// The verifier of a Client whose trust holds ML-DSA-65 CAs
/// (SEC-agent-plane-ml-dsa-chains §11): it names those CAs in `certificate_authorities`, offers
/// `0x0905` alone, and accepts only a chain that ends at one of them and is signed with ML-DSA-65
/// throughout. `None` when `anchors` holds no ML-DSA-65 CA, so the caller trusts them as today.
///
/// # Errors
/// Returns an error when an ML-DSA CA cannot be trusted.
#[cfg(feature = "client")]
pub(crate) fn anchored_verifier(
    anchors: &[rustls::pki_types::CertificateDer<'static>],
) -> Result<Option<Arc<dyn rustls::client::danger::ServerCertVerifier>>, String> {
    let mut roots = rustls::RootCertStore::empty();
    for anchor in anchors.iter().filter(|anchor| certifies_ml_dsa_65(anchor)) {
        roots
            .add(anchor.clone())
            .map_err(|e| format!("cannot trust an ML-DSA certificate: {e}"))?;
    }
    if roots.is_empty() {
        return Ok(None);
    }
    let hints = roots.subjects();
    // ML-DSA-65 alone verifies: a classical signature anywhere in the chain, or in the
    // CertificateVerify, finds no algorithm, and the schemes offered are `0x0905` alone.
    let provider = rustls::crypto::CryptoProvider {
        signature_verification_algorithms: WebPkiSupportedAlgorithms {
            all: ML_DSA_65_ALONE,
            mapping: &[(SignatureScheme::ML_DSA_65, &[&MlDsa65Verification])],
        },
        ..super::provider()
    };
    let inner =
        rustls::client::WebPkiServerVerifier::builder_with_provider(roots.into(), provider.into())
            .build()
            .map_err(|e| format!("cannot verify against the ML-DSA CAs: {e}"))?;
    Ok(Some(Arc::new(Anchored { inner, hints })))
}

/// A webpki verifier over the ML-DSA anchors alone that also names them, which the webpki
/// verifier of rustls does not.
#[cfg(feature = "client")]
#[derive(Debug)]
struct Anchored {
    inner: Arc<rustls::client::WebPkiServerVerifier>,
    hints: Vec<rustls::DistinguishedName>,
}

#[cfg(feature = "client")]
impl rustls::client::danger::ServerCertVerifier for Anchored {
    fn verify_server_cert(
        &self,
        end_entity: &rustls::pki_types::CertificateDer<'_>,
        intermediates: &[rustls::pki_types::CertificateDer<'_>],
        server_name: &rustls::pki_types::ServerName<'_>,
        ocsp_response: &[u8],
        now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        self.inner
            .verify_server_cert(end_entity, intermediates, server_name, ocsp_response, now)
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        self.inner.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        self.inner.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.inner.supported_verify_schemes()
    }

    fn root_hint_subjects(&self) -> Option<&[rustls::DistinguishedName]> {
        Some(&self.hints)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh ML-DSA-65 key from a random seed, and that seed as PKCS#8.
    fn key() -> (ml_dsa::SigningKey<MlDsa65>, Vec<u8>) {
        let mut seed = [0u8; 32];
        ring::rand::SystemRandom::new()
            .fill(&mut seed)
            .expect("seed");
        let mut pkcs8 = SEED_PKCS8_PREFIX.to_vec();
        pkcs8.extend_from_slice(&seed);
        (
            ml_dsa::SigningKey::<MlDsa65>::from_seed(&seed.into()),
            pkcs8,
        )
    }

    fn sign(key: &ml_dsa::SigningKey<MlDsa65>, message: &[u8]) -> Vec<u8> {
        key.expanded_key()
            .sign_randomized(message, b"", &mut SystemRandom)
            .expect("sign")
            .encode()
            .to_vec()
    }

    /// A signature by an ML-DSA-65 key verifies with the provider's algorithm; one flipped bit, a
    /// key of ML-DSA-44's or ML-DSA-87's length and a signature of their lengths do not.
    /// Verifies: SEC-agent-plane-ml-dsa-chains
    #[test]
    fn the_algorithm_verifies_ml_dsa_65_alone() {
        let (key, _) = key();
        let public = key.expanded_key().verifying_key().encode().to_vec();
        assert_eq!(public.len(), PUBLIC_KEY_LEN);
        let signature = sign(&key, b"a message");
        assert_eq!(signature.len(), SIGNATURE_LEN);
        assert!(ML_DSA_65
            .verify_signature(&public, b"a message", &signature)
            .is_ok());
        let mut flipped = signature.clone();
        flipped[100] ^= 0x01;
        assert!(ML_DSA_65
            .verify_signature(&public, b"a message", &flipped)
            .is_err());
        assert!(ML_DSA_65
            .verify_signature(&public, b"another message", &signature)
            .is_err());
        // ML-DSA-44 and ML-DSA-87: 1 312 and 2 592 bytes of key, 2 420 and 4 627 of signature.
        for other_key in [1312, 2592] {
            assert!(ML_DSA_65
                .verify_signature(&vec![0; other_key], b"a message", &signature)
                .is_err());
        }
        for other_signature in [2420, 4627] {
            assert!(ML_DSA_65
                .verify_signature(&public, b"a message", &vec![0; other_signature])
                .is_err());
        }
        assert_eq!(ML_DSA_65.public_key_alg_id(), alg_id::ML_DSA_65);
        assert_eq!(ML_DSA_65.signature_alg_id(), alg_id::ML_DSA_65);
    }

    /// The provider's algorithms keep `ring`'s and add ML-DSA-65 under `0x0905` alone; ML-DSA-44
    /// and ML-DSA-87 have neither an algorithm nor a scheme.
    /// Verifies: SEC-agent-plane-ml-dsa-chains
    #[test]
    fn the_provider_maps_0x0905_to_ml_dsa_65_beside_ring() {
        let ring = rustls::crypto::ring::default_provider().signature_verification_algorithms;
        let ours = algorithms();
        assert_eq!(ours.all.len(), ring.all.len() + 1);
        let schemes: Vec<SignatureScheme> = ours.mapping.iter().map(|(s, _)| *s).collect();
        let ring_schemes: Vec<SignatureScheme> = ring.mapping.iter().map(|(s, _)| *s).collect();
        assert_eq!(schemes[..ring_schemes.len()], ring_schemes[..]);
        assert_eq!(schemes.last(), Some(&SignatureScheme::ML_DSA_65));
        assert!(!schemes.contains(&SignatureScheme::ML_DSA_44));
        assert!(!schemes.contains(&SignatureScheme::ML_DSA_87));
        assert!(!ours
            .all
            .iter()
            .any(|a| a.public_key_alg_id() == alg_id::ML_DSA_44
                || a.public_key_alg_id() == alg_id::ML_DSA_87));
    }

    /// An ML-DSA-65 key in the PKCS#8 `seed` form loads and signs with `0x0905`, and what it
    /// signs verifies under its public key; a classical key still loads through `ring`.
    /// Verifies: SEC-agent-plane-ml-dsa-chains
    #[test]
    fn a_seed_form_key_loads_and_signs_with_0x0905_and_a_classical_key_still_loads() {
        let (key, pkcs8) = key();
        let loaded = KEYS
            .load_private_key(PrivateKeyDer::Pkcs8(pkcs8.into()))
            .expect("an ML-DSA-65 key loads");
        assert!(loaded.choose_scheme(&[SignatureScheme::ED25519]).is_none());
        let signer = loaded
            .choose_scheme(&[SignatureScheme::ED25519, SignatureScheme::ML_DSA_65])
            .expect("0x0905 is offered");
        assert_eq!(signer.scheme(), SignatureScheme::ML_DSA_65);
        let signature = signer.sign(b"a handshake").expect("sign");
        let public = key.expanded_key().verifying_key().encode();
        assert!(verifies(&public, b"a handshake", &signature));
        let spki = loaded.public_key().expect("a public key");
        assert_eq!(&spki.as_ref()[SPKI_PREFIX.len()..], public.as_slice());

        let classical = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("key");
        let loaded = KEYS
            .load_private_key(PrivateKeyDer::Pkcs8(classical.serialize_der().into()))
            .expect("a classical key loads");
        assert_eq!(loaded.algorithm(), SignatureAlgorithm::ECDSA);
    }

    /// A PKCS#8 key that is not ML-DSA-65 in the `seed` form, a truncated seed among them, is no
    /// ML-DSA key and goes to `ring`, which refuses it.
    /// Verifies: SEC-agent-plane-ml-dsa-chains
    #[test]
    fn a_key_not_in_the_seed_form_is_not_read_as_ml_dsa() {
        let (_, pkcs8) = key();
        assert!(seed_of(&pkcs8).is_some());
        assert!(seed_of(&pkcs8[..pkcs8.len() - 1]).is_none());
        let mut longer = pkcs8.clone();
        longer.push(0);
        assert!(seed_of(&longer).is_none());
        assert!(KEYS
            .load_private_key(PrivateKeyDer::Pkcs8(
                pkcs8[..pkcs8.len() - 1].to_vec().into()
            ))
            .is_err());
    }

    /// The signing key the provider holds wipes its seed and its expanded key when it is
    /// dropped: `ml-dsa` is built with `zeroize`, which makes both `ZeroizeOnDrop`.
    /// Verifies: SEC-agent-plane-ml-dsa-chains
    #[test]
    fn a_loaded_key_wipes_its_seed_and_expanded_key_on_drop() {
        fn wiped_on_drop<T: zeroize::ZeroizeOnDrop>(_: &T) {}
        let (key, _) = key();
        wiped_on_drop(&key);
        wiped_on_drop(key.expanded_key());
    }
}
