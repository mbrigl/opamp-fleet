//! The TLS 1.3 of every end of a connection, and every HTTPS client, named by nothing of any
//! product that uses them.
//!
//! This crate turns material into what rustls takes, and opens no file. Which CA to trust and
//! which certificate to present is the application's policy, so the application reads the files
//! and hands the bytes here. Where a file is meant, the application wraps the error with its path.
//!
//! - The root holds the provider, the TLS 1.3 builders, the PEM readers, the root store and
//!   [`Identity`].
//! - `client`, only in a build with the feature `client`, holds `ClientTls`, `Timeouts` and the
//!   HTTPS client builder.
//! - `ml_dsa` answers in every build whether the provider verifies and loads ML-DSA-65, and reads
//!   the issuer of a certificate; only a build with `post-quantum` holds ML-DSA-65 in the provider,
//!   on the key of `hivevm-pki`, and `x25519_mlkem768` the hybrid key exchange.
//!   [`offers_x25519mlkem768`] answers whether the provider offers it.

// DEV-communication-libraries-count-senders §3, DEV-communication-libraries-count-senders §10,
// DEV-libraries-packaged-before-published §9; SEC-post-quantum-hybrid; SEC-post-quantum-hybrid;
// SEC-post-quantum-hybrid §4.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![forbid(unsafe_code)]

use std::sync::Arc;

use rustls::crypto::CryptoProvider;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::SupportedProtocolVersion;
use zeroize::Zeroizing;

#[cfg(feature = "client")]
#[cfg_attr(docsrs, doc(cfg(feature = "client")))]
pub mod client;
pub mod ml_dsa;
#[cfg(feature = "post-quantum")]
mod x25519_mlkem768;

/// The one protocol version either side speaks.
// specification Q-3.
pub const PROTOCOL_VERSIONS: &[&SupportedProtocolVersion] = &[&rustls::version::TLS13];

/// Whether [`provider`] offers the hybrid key exchange X25519MLKEM768: `true` only with
/// `post-quantum`. Whether it verifies and loads ML-DSA-65 is [`ml_dsa::available`].
// SEC-post-quantum-hybrid §4.
#[must_use]
pub const fn offers_x25519mlkem768() -> bool {
    cfg!(feature = "post-quantum")
}

/// The ring provider with the three TLS 1.3 suites and nothing else. A provider without a TLS 1.2
/// suite cannot negotiate TLS 1.2, whoever builds the configuration from it.
///
/// The suites with a 256-bit key come first, AES-256-GCM before ChaCha20-Poly1305, and AES-128-GCM
/// last, in every build: a 256-bit key keeps a 128-bit margin against Grover's search. Moving
/// AES-128-GCM up is not a harmless tidy-up.
///
/// With the `post-quantum` feature its key exchange groups start with `X25519MLKEM768`, before
/// ring's X25519, P-256 and P-384, which stay for a classical peer. A server offers no P-384, so it
/// takes its configuration from [`server_builder`]. The provider also verifies ML-DSA-65
/// under `0x0905` beside `ring`'s algorithms, and loads an ML-DSA-65 key in the PKCS#8 `seed` form,
/// handing every other key to `ring`.
// DEV-communication-libraries-count-senders; SEC-tls13-transports-bounded §6;
// SEC-post-quantum-hybrid
// §11; SEC-post-quantum-hybrid §32.
#[must_use]
pub fn provider() -> CryptoProvider {
    use rustls::crypto::ring::cipher_suite::{
        TLS13_AES_128_GCM_SHA256, TLS13_AES_256_GCM_SHA384, TLS13_CHACHA20_POLY1305_SHA256,
    };
    #[cfg_attr(not(feature = "post-quantum"), allow(unused_mut))]
    let mut provider = CryptoProvider {
        cipher_suites: vec![
            TLS13_AES_256_GCM_SHA384,
            TLS13_CHACHA20_POLY1305_SHA256,
            TLS13_AES_128_GCM_SHA256,
        ],
        ..ring()
    };
    #[cfg(feature = "post-quantum")]
    {
        provider
            .kx_groups
            .insert(0, x25519_mlkem768::X25519MLKEM768);
        provider.signature_verification_algorithms = ml_dsa::algorithms();
        provider.key_provider = ml_dsa::KEYS;
    }
    provider
}

/// ring's provider with its key exchange groups in the order X25519, P-256, P-384, whatever order
/// the rustls release prefers.
///
/// rustls 0.23.48 deprecates `rustls::crypto::ring::default_provider`, because ring has no
/// post-quantum algorithm, and offers P-384 first. The groups, the suites and the key loader
/// (`rustls::crypto::ring::sign::any_supported_type`) are public. ring's signature verification
/// algorithms and its random source are not. So this takes the rest from the deprecated function,
/// rather than copying rustls' private table and naming `ring` in every build.
/// The `post-quantum` feature adds what ring lacks on top of this provider.
// SEC-post-quantum-hybrid §11.
#[allow(deprecated)]
pub(crate) fn ring() -> CryptoProvider {
    use rustls::crypto::ring::kx_group::{SECP256R1, SECP384R1, X25519};
    CryptoProvider {
        kx_groups: vec![X25519, SECP256R1, SECP384R1],
        ..rustls::crypto::ring::default_provider()
    }
}

/// Installs [`provider`] as the process-wide rustls provider — ring, never a system library, with
/// the hybrid key exchange of `libcrux-ml-kem` in front of ring's groups in a build with
/// `post-quantum` — once; later calls are no-ops. A binary calls it at startup, before anything
/// builds a TLS client. reqwest's `rustls-no-provider` feature refuses to build a client without a
/// process provider, which is the guarantee that keeps aws-lc-rs and its cmake out of the build;
/// and since reqwest builds its own configuration from this provider, it speaks TLS 1.3 alone too.
// SEC-tls13-transports-bounded; SEC-post-quantum-hybrid.
pub fn install_ring_provider() {
    if CryptoProvider::get_default().is_none() {
        // A concurrent second install can still lose the race; losing to the same provider is fine.
        let _ = provider().install_default();
    }
}

/// A server configuration builder pinned to [`provider`] without P-384, and to
/// [`PROTOCOL_VERSIONS`].
///
/// A rustls server takes P-384 before X25519 since 0.23.49, whatever the client prefers. That costs
/// a client without the hybrid a HelloRetryRequest, and the server six times the time. A client
/// keeps P-384, for a server that takes nothing else.
// SEC-post-quantum-hybrid §11.
#[must_use]
pub fn server_builder() -> rustls::ConfigBuilder<rustls::ServerConfig, rustls::WantsVerifier> {
    let mut provider = provider();
    provider
        .kx_groups
        .retain(|group| group.name() != rustls::NamedGroup::secp384r1);
    rustls::ServerConfig::builder_with_provider(Arc::new(provider))
        .with_protocol_versions(PROTOCOL_VERSIONS)
        .expect("the ring provider supports TLS 1.3")
}

/// A client configuration builder pinned to [`provider`] and [`PROTOCOL_VERSIONS`].
#[must_use]
pub fn client_builder() -> rustls::ConfigBuilder<rustls::ClientConfig, rustls::WantsVerifier> {
    rustls::ClientConfig::builder_with_provider(Arc::new(provider()))
        .with_protocol_versions(PROTOCOL_VERSIONS)
        .expect("the ring provider supports TLS 1.3")
}

/// Why PEM material cannot be read, or a certificate cannot be a trust anchor.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum PemError {
    /// A certificate block is malformed.
    #[error("cannot parse a certificate")]
    Certificate(#[source] rustls::pki_types::pem::Error),
    /// The PEM holds no certificate.
    #[error("no certificates")]
    NoCertificate,
    /// The PEM holds no private key, or a malformed one.
    #[error("cannot parse a private key")]
    PrivateKey(#[source] rustls::pki_types::pem::Error),
    /// A certificate cannot be a trust anchor.
    #[error("cannot trust a certificate")]
    Anchor(#[source] rustls::Error),
}

/// A certificate chain and its private key, as PEM — what one side presents to the other.
#[derive(Clone, PartialEq, Eq)]
pub struct Identity {
    /// The certificate, followed by any intermediates.
    pub cert_pem: Vec<u8>,
    /// The private key of the first certificate, wiped when the identity is dropped.
    // DEV-communication-libraries-count-senders.
    pub key_pem: Zeroizing<Vec<u8>>,
}

impl std::fmt::Debug for Identity {
    /// The key is a secret, so a `Debug` of a connection's material never prints it.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Identity")
            .field("cert_pem", &String::from_utf8_lossy(&self.cert_pem))
            .field("key_pem", &"<redacted>")
            .finish()
    }
}

/// Every certificate of `pem` as the trust anchors of a root store.
///
/// # Errors
/// Returns an error when `pem` holds no certificate, or one that cannot be an anchor.
pub fn root_store(pem: &[u8]) -> Result<rustls::RootCertStore, PemError> {
    let mut roots = rustls::RootCertStore::empty();
    for cert in certificates(pem)? {
        roots.add(cert).map_err(PemError::Anchor)?;
    }
    Ok(roots)
}

/// Every certificate in `pem`, in the order it appears — a chain, or a bundle of trust anchors.
///
/// An empty file is an error rather than an empty chain: a trust bundle that parsed to nothing
/// would configure a TLS stack that trusts nobody, and it would do it silently.
///
/// The PEM reader is `rustls-pki-types`' own (the crate `rustls::pki_types` re-exports), which
/// absorbed `rustls-pemfile` when that was retired (RUSTSEC-2025-0134) — so the parsing stays the
/// one rustls itself uses, without the unmaintained dependency.
///
/// # Errors
/// Returns an error when `pem` holds no certificate or a malformed one.
pub fn certificates(pem: &[u8]) -> Result<Vec<CertificateDer<'static>>, PemError> {
    let certs: Result<Vec<_>, _> = CertificateDer::pem_slice_iter(pem).collect();
    let certs = certs.map_err(PemError::Certificate)?;
    if certs.is_empty() {
        return Err(PemError::NoCertificate);
    }
    Ok(certs)
}

/// The first certificate in `pem`, by the reader of [`certificates`]: what a CA file names as the
/// authority, where a bundle's further certificates are its chain. A block of another label, a key
/// beside the certificate, is passed over.
///
/// # Errors
/// Returns an error when `pem` holds no certificate or a malformed one.
pub fn first_certificate(pem: &[u8]) -> Result<CertificateDer<'static>, PemError> {
    certificates(pem)?
        .into_iter()
        .next()
        .ok_or(PemError::NoCertificate)
}

/// The first private key in `pem`, in any of the encodings rustls accepts (PKCS#8, PKCS#1, SEC1).
///
/// A file with no key in it is an error, not an absence: the `NoItemsFound` case and a malformed
/// key both surface as `Err`, which the path-based callers wrap with what the file was meant to be.
///
/// # Errors
/// Returns an error when `pem` holds no key or a malformed one.
pub fn private_key(pem: &[u8]) -> Result<PrivateKeyDer<'static>, PemError> {
    PrivateKeyDer::from_pem_slice(pem).map_err(PemError::PrivateKey)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A self-signed certificate and its key, generated rather than pasted: a fixture with an
    /// expiry date is a test that starts failing on a date nobody chose.
    fn pair() -> (String, String) {
        let key = rcgen::KeyPair::generate().expect("generate a key");
        let cert = rcgen::CertificateParams::new(vec!["localhost".to_string()])
            .expect("parameters")
            .self_signed(&key)
            .expect("self-sign");
        (cert.pem(), key.serialize_pem())
    }

    /// Verifies: DEV-communication-libraries-count-senders
    #[test]
    fn reads_a_certificate_and_a_key() {
        let (cert_pem, key_pem) = pair();
        assert_eq!(certificates(cert_pem.as_bytes()).expect("certs").len(), 1);
        private_key(key_pem.as_bytes()).expect("a key");
    }

    /// A bundle is several anchors in one file, and all of them have to arrive — a CA file read as
    /// its first certificate alone would silently stop trusting the rest of the fleet's issuers.
    /// Verifies: DEV-communication-libraries-count-senders
    #[test]
    fn reads_every_certificate_of_a_bundle_in_order() {
        let (first, _) = pair();
        let (second, _) = pair();
        let bundle = format!("{first}{second}");
        let certs = certificates(bundle.as_bytes()).expect("certs");
        assert_eq!(certs.len(), 2);
        assert_eq!(certs[0], certificates(first.as_bytes()).expect("first")[0]);
    }

    /// Fail closed: a file with no certificate in it is not an empty trust store.
    /// Verifies: DEV-communication-libraries-count-senders
    #[test]
    fn a_file_holding_no_certificate_is_an_error() {
        assert!(certificates(b"").is_err());
        assert!(certificates(b"not pem at all").is_err());
        let (_, key_pem) = pair();
        assert!(
            certificates(key_pem.as_bytes()).is_err(),
            "a key is not a certificate"
        );
    }

    /// A CA file's authority is its first certificate, wherever a key stands beside it.
    /// Verifies: DEV-communication-libraries-count-senders
    #[test]
    fn the_first_certificate_of_a_file_is_its_first_certificate_block() {
        let (first, key_pem) = pair();
        let (second, _) = pair();
        let want = certificates(first.as_bytes()).expect("first")[0].clone();
        let bundle = format!("{first}{second}");
        assert_eq!(first_certificate(bundle.as_bytes()).expect("first"), want);
        let keyed = format!("{key_pem}{first}{second}");
        assert_eq!(first_certificate(keyed.as_bytes()).expect("first"), want);
        assert!(
            first_certificate(key_pem.as_bytes()).is_err(),
            "a key is not a certificate"
        );
        assert!(first_certificate(b"").is_err());
    }

    #[test]
    fn the_debug_form_of_an_identity_hides_its_key() {
        let (cert_pem, key_pem) = pair();
        let identity = Identity {
            cert_pem: cert_pem.into_bytes(),
            key_pem: Zeroizing::new(key_pem.into_bytes()),
        };
        assert!(!format!("{identity:?}").contains("PRIVATE KEY"));
    }

    /// The key of an identity is held in a buffer wiped when it is dropped: were it a plain buffer
    /// again, this would not compile.
    /// Verifies: DEV-communication-libraries-count-senders
    #[test]
    fn the_key_of_an_identity_is_held_in_a_zeroizing_buffer() {
        fn key_of(identity: Identity) -> Zeroizing<Vec<u8>> {
            identity.key_pem
        }
        let identity = Identity {
            cert_pem: Vec::new(),
            key_pem: Zeroizing::new(vec![1, 2, 3]),
        };
        assert_eq!(*key_of(identity), [1, 2, 3]);
    }

    /// Verifies: DEV-communication-libraries-count-senders, SEC-tls13-transports-bounded
    /// Verifies: SEC-connection-settings-never-plaintext, Q-3
    #[test]
    fn the_provider_offers_tls_1_3_suites_alone() {
        let provider = provider();
        assert_eq!(provider.cipher_suites.len(), 3);
        assert!(provider
            .cipher_suites
            .iter()
            .all(|suite| suite.version() == &rustls::version::TLS13));
    }

    /// The two suites with a 256-bit key come first, AES-256-GCM before ChaCha20-Poly1305, and
    /// AES-128-GCM last — in a build with the feature and without.
    /// Verifies: SEC-tls13-transports-bounded
    #[test]
    fn the_provider_prefers_the_suites_with_256_bit_keys() {
        use rustls::CipherSuite;
        let suites: Vec<CipherSuite> = provider()
            .cipher_suites
            .iter()
            .map(|suite| suite.suite())
            .collect();
        assert_eq!(
            suites,
            [
                CipherSuite::TLS13_AES_256_GCM_SHA384,
                CipherSuite::TLS13_CHACHA20_POLY1305_SHA256,
                CipherSuite::TLS13_AES_128_GCM_SHA256,
            ]
        );
    }

    /// The answers are what the provider does: it offers the hybrid group exactly when
    /// `offers_x25519mlkem768` says so, and maps `0x0905` to an algorithm of ML-DSA-65 exactly
    /// when `ml_dsa::available` says so; both are the feature.
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn the_answers_are_what_the_provider_does() {
        use rustls::pki_types::alg_id;
        let provider = provider();
        let hybrid = provider
            .kx_groups
            .iter()
            .any(|group| group.name() == rustls::NamedGroup::X25519MLKEM768);
        assert_eq!(offers_x25519mlkem768(), hybrid);
        let algorithms = provider.signature_verification_algorithms;
        let ml_dsa = algorithms
            .mapping
            .iter()
            .any(|(scheme, _)| *scheme == rustls::SignatureScheme::ML_DSA_65)
            && algorithms
                .all
                .iter()
                .any(|algorithm| algorithm.public_key_alg_id() == alg_id::ML_DSA_65);
        assert_eq!(ml_dsa::available(), ml_dsa);
        assert_eq!(offers_x25519mlkem768(), cfg!(feature = "post-quantum"));
        assert_eq!(ml_dsa::available(), cfg!(feature = "post-quantum"));
    }

    /// The groups a server of [`server_builder`] offers.
    fn server_groups() -> Vec<rustls::NamedGroup> {
        let builder = server_builder();
        let groups = &builder.crypto_provider().kx_groups;
        groups.iter().map(|group| group.name()).collect()
    }

    /// A default build offers ring's groups alone and no hybrid, and answers so: a client X25519,
    /// P-256 and P-384, a server the first two.
    /// Verifies: SEC-post-quantum-hybrid
    #[cfg(not(feature = "post-quantum"))]
    #[test]
    fn a_default_build_offers_no_hybrid_group() {
        use rustls::NamedGroup;
        assert!(!offers_x25519mlkem768());
        let groups: Vec<NamedGroup> = provider().kx_groups.iter().map(|g| g.name()).collect();
        assert_eq!(
            groups,
            [
                NamedGroup::X25519,
                NamedGroup::secp256r1,
                NamedGroup::secp384r1
            ]
        );
        assert_eq!(server_groups(), [NamedGroup::X25519, NamedGroup::secp256r1]);
    }

    /// A default build verifies no ML-DSA signature and loads no ML-DSA key, and answers so: its
    /// provider maps no `0x0905` and holds no algorithm of ML-DSA-65, and a seed-form ML-DSA-65
    /// key is refused, so no listener can present an ML-DSA identity on it.
    /// Verifies: SEC-post-quantum-hybrid
    #[cfg(not(feature = "post-quantum"))]
    #[test]
    fn a_default_build_verifies_and_loads_no_ml_dsa() {
        use rustls::pki_types::{alg_id, PrivatePkcs8KeyDer};
        assert!(!ml_dsa::available());
        let provider = provider();
        let algorithms = provider.signature_verification_algorithms;
        assert!(algorithms
            .mapping
            .iter()
            .all(|(scheme, _)| *scheme != rustls::SignatureScheme::ML_DSA_65));
        assert!(algorithms
            .all
            .iter()
            .all(|algorithm| algorithm.public_key_alg_id() != alg_id::ML_DSA_65));
        // The PKCS#8 `seed` form of RFC 9881: version 0, ML-DSA-65's identifier, a 32-byte seed.
        let mut pkcs8 = vec![
            0x30, 0x34, 0x02, 0x01, 0x00, 0x30, 0x0b, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65,
            0x03, 0x04, 0x03, 0x12, 0x04, 0x22, 0x80, 0x20,
        ];
        pkcs8.extend_from_slice(&[7; 32]);
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(pkcs8));
        assert!(provider.key_provider.load_private_key(key).is_err());
    }

    /// A build with the feature offers the hybrid first, and ring's groups beside it, a server
    /// without P-384.
    /// Verifies: SEC-post-quantum-hybrid
    #[cfg(feature = "post-quantum")]
    #[test]
    fn a_build_with_the_feature_offers_the_hybrid_first_and_x25519_beside_it() {
        use rustls::NamedGroup;
        let groups: Vec<NamedGroup> = provider().kx_groups.iter().map(|g| g.name()).collect();
        assert_eq!(
            groups,
            [
                NamedGroup::X25519MLKEM768,
                NamedGroup::X25519,
                NamedGroup::secp256r1,
                NamedGroup::secp384r1
            ]
        );
        assert_eq!(
            server_groups(),
            [
                NamedGroup::X25519MLKEM768,
                NamedGroup::X25519,
                NamedGroup::secp256r1
            ]
        );
    }

    /// A key file that holds no key is an error, not an empty identity.
    /// Verifies: DEV-communication-libraries-count-senders
    #[test]
    fn a_file_holding_no_key_is_an_error() {
        assert!(private_key(b"").is_err());
        let (cert_pem, _) = pair();
        assert!(
            private_key(cert_pem.as_bytes()).is_err(),
            "a certificate is not a key"
        );
    }
}
