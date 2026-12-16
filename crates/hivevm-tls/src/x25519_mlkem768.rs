//! The hybrid key exchange X25519MLKEM768 of RFC 10024, as a key exchange group rustls takes beside
//! the `ring` provider's own.
//!
//! ML-KEM-768 comes from `libcrux-ml-kem`, X25519 from the `ring` provider's group, so the X25519
//! half is checked as every classical handshake checks it. RFC 10024 puts ML-KEM first in both
//! shares and in the secret, unlike the other hybrid groups.

// SEC-post-quantum-hybrid.

use libcrux_ml_kem::mlkem768;
use ring::rand::{SecureRandom, SystemRandom};
use rustls::crypto::ring::kx_group::X25519;
use rustls::crypto::{ActiveKeyExchange, CompletedKeyExchange, SharedSecret, SupportedKxGroup};
use rustls::ffdhe_groups::FfdheGroup;
use rustls::{Error, NamedGroup, PeerMisbehaved, ProtocolVersion};
use zeroize::{Zeroize, Zeroizing};

/// The ML-KEM-768 encapsulation key, the first part of the client's share.
const ENCAPSULATION_KEY_LEN: usize = 1184;
/// The ML-KEM-768 ciphertext, the first part of the server's share.
const CIPHERTEXT_LEN: usize = 1088;
/// An X25519 share, the second part of either share.
const X25519_LEN: usize = 32;
/// ML-KEM's shared secret and X25519's, one after the other.
const SECRET_LEN: usize = 64;
/// An ML-KEM-768 private key as FIPS 203 encodes it.
const PRIVATE_KEY_LEN: usize = 2400;

/// X25519MLKEM768, codepoint `0x11EC`, for TLS 1.3 alone.
// SEC-post-quantum-hybrid §7.
pub(crate) static X25519MLKEM768: &dyn SupportedKxGroup = &X25519MlKem768;

#[derive(Debug)]
struct X25519MlKem768;

/// What a malformed share fails with; rustls answers it with `illegal_parameter`.
// SEC-post-quantum-hybrid §9.
fn invalid_share() -> Error {
    Error::PeerMisbehaved(PeerMisbehaved::InvalidKeyShare)
}

/// `N` bytes from the system's random source, as `ring` draws every other key of a handshake, in a
/// buffer wiped when it is dropped.
// SEC-post-quantum-hybrid §10.
fn random<const N: usize>() -> Result<Zeroizing<[u8; N]>, Error> {
    let mut bytes = Zeroizing::new([0u8; N]);
    SystemRandom::new()
        .fill(bytes.as_mut())
        .map_err(|_| Error::FailedToGetRandomBytes)?;
    Ok(bytes)
}

/// ML-KEM's secret, then X25519's, in a buffer allocated once so no copy is left behind a
/// reallocation. `SharedSecret` wipes it when it is dropped.
// SEC-post-quantum-hybrid §8.
fn secret(ml_kem: &[u8], x25519: &[u8]) -> SharedSecret {
    let mut both = Vec::with_capacity(SECRET_LEN);
    both.extend_from_slice(ml_kem);
    both.extend_from_slice(x25519);
    SharedSecret::from(both)
}

/// The client's half from a key generation seed `d ‖ z`: an ML-KEM-768 key pair and an X25519
/// key pair; the share is the encapsulation key, then the X25519 share.
fn start_from(
    seed: &Zeroizing<[u8; libcrux_ml_kem::KEY_GENERATION_SEED_SIZE]>,
) -> Result<Box<Active>, Error> {
    let classical = X25519.start()?;
    let (private_key, public_key) = mlkem768::generate_key_pair(**seed).into_parts();
    let mut share = Vec::with_capacity(ENCAPSULATION_KEY_LEN + X25519_LEN);
    share.extend_from_slice(public_key.as_slice());
    share.extend_from_slice(classical.pub_key());
    // The key is copied into its wiped buffer where the box already holds it, so no move of the
    // buffer leaves a copy behind; the array libcrux returned is wiped after.
    let mut active = Box::new(Active {
        classical,
        private_key: Zeroizing::new([0; PRIVATE_KEY_LEN]),
        share,
    });
    active.private_key.copy_from_slice(private_key.as_slice());
    let mut raw: [u8; PRIVATE_KEY_LEN] = private_key.into();
    raw.zeroize();
    Ok(active)
}

/// The server's half with the encapsulation randomness `m`: it checks the encapsulation key as
/// FIPS 203 asks, encapsulates to it, and completes X25519 against the client's X25519 share.
fn start_and_complete_from(
    client_share: &[u8],
    m: &Zeroizing<[u8; libcrux_ml_kem::ENCAPS_SEED_SIZE]>,
) -> Result<CompletedKeyExchange, Error> {
    if client_share.len() != ENCAPSULATION_KEY_LEN + X25519_LEN {
        return Err(invalid_share());
    }
    let (encapsulation_key, x25519_share) = client_share.split_at(ENCAPSULATION_KEY_LEN);
    let encapsulation_key =
        mlkem768::MlKem768PublicKey::try_from(encapsulation_key).map_err(|_| invalid_share())?;
    if !mlkem768::validate_public_key(&encapsulation_key) {
        return Err(invalid_share());
    }
    let classical = X25519.start_and_complete(x25519_share)?;
    let (ciphertext, ml_kem) = mlkem768::encapsulate(&encapsulation_key, **m);
    let ml_kem = Zeroizing::new(ml_kem);
    let mut share = Vec::with_capacity(CIPHERTEXT_LEN + X25519_LEN);
    share.extend_from_slice(ciphertext.as_slice());
    share.extend_from_slice(&classical.pub_key);
    Ok(CompletedKeyExchange {
        group: NamedGroup::X25519MLKEM768,
        pub_key: share,
        secret: secret(ml_kem.as_ref(), classical.secret.secret_bytes()),
    })
}

impl SupportedKxGroup for X25519MlKem768 {
    /// The client's half, from a seed of the system's random source.
    fn start(&self) -> Result<Box<dyn ActiveKeyExchange>, Error> {
        Ok(start_from(&random()?)?)
    }

    /// The server's half, with randomness from the system's random source.
    fn start_and_complete(&self, client_share: &[u8]) -> Result<CompletedKeyExchange, Error> {
        start_and_complete_from(client_share, &random()?)
    }

    fn ffdhe_group(&self) -> Option<FfdheGroup<'static>> {
        None
    }

    fn name(&self) -> NamedGroup {
        NamedGroup::X25519MLKEM768
    }

    fn usable_for_version(&self, version: ProtocolVersion) -> bool {
        version == ProtocolVersion::TLSv1_3
    }
}

/// A client's key exchange in progress: its X25519 half, its ML-KEM private key, and its share.
struct Active {
    classical: Box<dyn ActiveKeyExchange>,
    private_key: Zeroizing<[u8; PRIVATE_KEY_LEN]>,
    share: Vec<u8>,
}

impl ActiveKeyExchange for Active {
    /// The server took the hybrid: decapsulate its ciphertext and complete X25519 against its
    /// X25519 share.
    fn complete(self: Box<Self>, server_share: &[u8]) -> Result<SharedSecret, Error> {
        if server_share.len() != CIPHERTEXT_LEN + X25519_LEN {
            return Err(invalid_share());
        }
        let (ciphertext, x25519_share) = server_share.split_at(CIPHERTEXT_LEN);
        let ciphertext =
            mlkem768::MlKem768Ciphertext::try_from(ciphertext).map_err(|_| invalid_share())?;
        let private_key = mlkem768::MlKem768PrivateKey::from(&*self.private_key);
        let ml_kem = Zeroizing::new(mlkem768::decapsulate(&private_key, &ciphertext));
        let mut raw: [u8; PRIVATE_KEY_LEN] = private_key.into();
        raw.zeroize();
        let classical = self.classical.complete(x25519_share)?;
        Ok(secret(ml_kem.as_ref(), classical.secret_bytes()))
    }

    /// The plain X25519 share sent beside the hybrid one, so a classical server takes it without a
    /// HelloRetryRequest.
    // SEC-post-quantum-hybrid §11.
    fn hybrid_component(&self) -> Option<(NamedGroup, &[u8])> {
        Some((self.classical.group(), self.classical.pub_key()))
    }

    /// The server took the plain X25519 share.
    fn complete_hybrid_component(
        self: Box<Self>,
        server_share: &[u8],
    ) -> Result<SharedSecret, Error> {
        self.classical.complete(server_share)
    }

    fn pub_key(&self) -> &[u8] {
        &self.share
    }

    fn ffdhe_group(&self) -> Option<FfdheGroup<'static>> {
        None
    }

    fn group(&self) -> NamedGroup {
        NamedGroup::X25519MLKEM768
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustls::crypto::ring::kx_group::{SECP256R1, SECP384R1};
    use rustls::crypto::CryptoProvider;
    use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName};
    use rustls::{ClientConnection, HandshakeKind, PeerIncompatible, ServerConnection};
    use std::sync::Arc;

    /// The client's half, run by hand: an ML-KEM key pair of fixed randomness and a `ring` X25519
    /// key pair, its share laid out as RFC 10024 lays it out.
    fn client_half() -> (
        mlkem768::MlKem768KeyPair,
        Box<dyn ActiveKeyExchange>,
        Vec<u8>,
    ) {
        let pair = mlkem768::generate_key_pair([7; 64]);
        let x25519 = X25519.start().expect("x25519");
        let share = [pair.public_key().as_slice(), x25519.pub_key()].concat();
        (pair, x25519, share)
    }

    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn the_server_half_encapsulates_ml_kem_first_and_x25519_second() {
        let (pair, x25519, share) = client_half();
        assert_eq!(share.len(), 1216);
        let server = X25519MLKEM768
            .start_and_complete(&share)
            .expect("server half");
        assert_eq!(server.group, NamedGroup::X25519MLKEM768);
        assert_eq!(u16::from(server.group), 0x11EC);
        assert_eq!(server.pub_key.len(), 1120);
        let (ciphertext, x25519_share) = server.pub_key.split_at(1088);
        let ciphertext = mlkem768::MlKem768Ciphertext::try_from(ciphertext).expect("ciphertext");
        let ml_kem = mlkem768::decapsulate(pair.private_key(), &ciphertext);
        let classical = x25519.complete(x25519_share).expect("x25519");
        let want = [ml_kem.as_slice(), classical.secret_bytes()].concat();
        assert_eq!(server.secret.secret_bytes(), want.as_slice());
        assert_eq!(want.len(), 64);
    }

    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn the_client_half_decapsulates_ml_kem_first_and_x25519_second() {
        let client = X25519MLKEM768.start().expect("client half");
        assert_eq!(client.group(), NamedGroup::X25519MLKEM768);
        let share = client.pub_key().to_vec();
        assert_eq!(share.len(), 1216);
        let (encapsulation_key, x25519_share) = share.split_at(1184);
        assert_eq!(
            client.hybrid_component(),
            Some((NamedGroup::X25519, x25519_share)),
            "the plain X25519 share is the second part of the hybrid one"
        );
        let encapsulation_key =
            mlkem768::MlKem768PublicKey::try_from(encapsulation_key).expect("key");
        let (ciphertext, ml_kem) = mlkem768::encapsulate(&encapsulation_key, [9; 32]);
        let classical = X25519.start_and_complete(x25519_share).expect("x25519");
        let server_share = [ciphertext.as_slice(), classical.pub_key.as_slice()].concat();
        let secret = client.complete(&server_share).expect("client completes");
        let want = [ml_kem.as_slice(), classical.secret.secret_bytes()].concat();
        assert_eq!(secret.secret_bytes(), want.as_slice());
    }

    // Two ML-KEM-768 vectors from a source independent of libcrux: NIST's ACVP vectors for
    // FIPS 203, `gen-val/json-files/ML-KEM-keyGen-FIPS203/internalProjection.json` and
    // `ML-KEM-encapDecap-FIPS203/internalProjection.json` of usnistgov/ACVP-Server at commit
    // `c719d09ba78c`, test case 26 of the ML-KEM-768 group of each. The outputs longer than 32
    // bytes stand as their SHA-256; the encapsulation key, an input, stands whole in its file.

    /// Key generation: the seed `d ‖ z`, and the keys it gives.
    const KEYGEN_D: &str = "662f991d44c84d2580dd89393968ec2ddd33b905195c3596ec5293cd714f78cb";
    const KEYGEN_Z: &str = "c843f5583d31b7593c28859da3a127764d124352b6a7cc5b87d74ffc22894e05";
    const KEYGEN_EK_SHA256: &str =
        "1d36fae0368a910719b0a7f18524d0c4d4bad9f531a6b83d1b61ad2c37e1b165";
    const KEYGEN_DK_SHA256: &str =
        "c9080ab64d442e821563837d4212f611ee0f7cdeca271e7f9623a4c7dd2c5a6a";
    /// Encapsulation: the key, the randomness `m`, and the ciphertext and secret they give.
    const ENCAPS_EK: &str = include_str!("acvp-ml-kem-768-encapsulation-key.hex");
    const ENCAPS_M: &str = "e6fdbf2bfa64beeac0fc8b546bdf79004a222e0aa372258f1f403246603258de";
    const ENCAPS_C_SHA256: &str =
        "bae62bf4f1e6fbdab0942c3fba15d785e21b7eec37d82ed4bfce24baddc91a70";
    const ENCAPS_K: &str = "35ef26ba6059871449db4367b76aac203869e75362f6e6af7864af6e0de22c88";

    fn unhex<const N: usize>(hex: &str) -> [u8; N] {
        let hex = hex.trim();
        let mut bytes = [0; N];
        assert_eq!(hex.len(), 2 * N, "{N} bytes of hex");
        for (i, byte) in bytes.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).expect("hex");
        }
        bytes
    }

    fn sha256(bytes: &[u8]) -> [u8; 32] {
        ring::digest::digest(&ring::digest::SHA256, bytes)
            .as_ref()
            .try_into()
            .expect("32 bytes")
    }

    /// The group's key generation, given the vector's seed, gives the vector's keys, and its
    /// client share starts with that encapsulation key.
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn the_client_half_generates_the_keys_of_an_acvp_vector() {
        let mut seed = Zeroizing::new([0; 64]);
        seed[..32].copy_from_slice(&unhex::<32>(KEYGEN_D));
        seed[32..].copy_from_slice(&unhex::<32>(KEYGEN_Z));
        let client = start_from(&seed).expect("client half");
        assert_eq!(sha256(&client.share[..1184]), unhex(KEYGEN_EK_SHA256));
        assert_eq!(sha256(client.private_key.as_ref()), unhex(KEYGEN_DK_SHA256));
    }

    /// The group's encapsulation, given the vector's key and randomness, gives the vector's
    /// ciphertext first in the server share and the vector's secret first in the hybrid one.
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn the_server_half_encapsulates_as_an_acvp_vector_does() {
        let x25519 = X25519.start().expect("x25519");
        let client_share = [&unhex::<1184>(ENCAPS_EK)[..], x25519.pub_key()].concat();
        let m = Zeroizing::new(unhex::<32>(ENCAPS_M));
        let server = start_and_complete_from(&client_share, &m).expect("server half");
        assert_eq!(sha256(&server.pub_key[..1088]), unhex(ENCAPS_C_SHA256));
        assert_eq!(server.secret.secret_bytes()[..32], unhex::<32>(ENCAPS_K));
    }

    /// A client whose keys match the key generation vector decapsulates what the server half
    /// encapsulated to it to the same secret.
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn the_client_half_of_an_acvp_key_decapsulates_the_server_halfs_secret() {
        let mut seed = Zeroizing::new([0; 64]);
        seed[..32].copy_from_slice(&unhex::<32>(KEYGEN_D));
        seed[32..].copy_from_slice(&unhex::<32>(KEYGEN_Z));
        let client = start_from(&seed).expect("client half");
        let m = Zeroizing::new(unhex::<32>(ENCAPS_M));
        let server = start_and_complete_from(&client.share, &m).expect("server half");
        let secret = client.complete(&server.pub_key).expect("client completes");
        assert_eq!(secret.secret_bytes(), server.secret.secret_bytes());
    }

    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn the_group_is_offered_for_tls_1_3_alone() {
        assert!(X25519MLKEM768.usable_for_version(ProtocolVersion::TLSv1_3));
        assert!(!X25519MLKEM768.usable_for_version(ProtocolVersion::TLSv1_2));
    }

    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn a_share_of_another_length_is_refused_on_either_side() {
        let (_, _, share) = client_half();
        for len in [0, 32, 1184, 1215, 1217] {
            let mut other = share.clone();
            other.resize(len, 1);
            assert!(
                X25519MLKEM768.start_and_complete(&other).is_err(),
                "a client share of {len} bytes"
            );
        }
        for len in [0, 32, 1088, 1119, 1121] {
            let client = X25519MLKEM768.start().expect("client half");
            assert!(
                client.complete(&vec![1; len]).is_err(),
                "a server share of {len} bytes"
            );
        }
    }

    /// An encapsulation key whose coefficients are not reduced modulo q fails the check of
    /// FIPS 203, section 7.2.
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn an_encapsulation_key_that_fails_the_fips_203_check_is_refused() {
        let (_, _, mut share) = client_half();
        share[..384].fill(0xFF);
        assert_eq!(
            X25519MLKEM768.start_and_complete(&share).err(),
            Some(invalid_share())
        );
    }

    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn an_x25519_half_that_yields_the_all_zero_secret_is_refused() {
        let (_, _, mut share) = client_half();
        share[1184..].fill(0);
        assert!(X25519MLKEM768.start_and_complete(&share).is_err());
        let client = X25519MLKEM768.start().expect("client half");
        let (_, _, client_share) = client_half();
        let server = X25519MLKEM768
            .start_and_complete(&client_share)
            .expect("server half");
        let mut server_share = server.pub_key.clone();
        server_share[1088..].fill(0);
        assert!(client.complete(&server_share).is_err());
    }

    /// A server certificate and the client's trust in it.
    fn identity() -> (CertificateDer<'static>, PrivateKeyDer<'static>) {
        let key = rcgen::KeyPair::generate().expect("key");
        let cert = rcgen::CertificateParams::new(vec!["localhost".to_string()])
            .expect("params")
            .self_signed(&key)
            .expect("self-sign");
        (
            cert.der().clone(),
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der())),
        )
    }

    /// What a server of this crate offers: the provider of `server_builder`.
    fn served() -> CryptoProvider {
        CryptoProvider::clone(crate::server_builder().crypto_provider())
    }

    /// `provider` as a build without the feature has it: without the hybrid.
    fn classical(mut provider: CryptoProvider) -> CryptoProvider {
        provider
            .kx_groups
            .retain(|group| group.name() != NamedGroup::X25519MLKEM768);
        provider
    }

    /// `provider` with `kx_groups` in place of its own.
    fn offering(
        kx_groups: &[&'static dyn SupportedKxGroup],
        provider: CryptoProvider,
    ) -> CryptoProvider {
        CryptoProvider {
            kx_groups: kx_groups.to_vec(),
            ..provider
        }
    }

    /// A client and a server of the given providers, the handshake run in memory. `tamper` sees
    /// every flight the server sends before the client reads it.
    fn handshake(
        client: CryptoProvider,
        server: CryptoProvider,
        tamper: impl Fn(&mut Vec<u8>),
    ) -> Result<(ClientConnection, ServerConnection), Error> {
        let (cert, key) = identity();
        let mut roots = rustls::RootCertStore::empty();
        roots.add(cert.clone()).expect("trust");
        let client_config = rustls::ClientConfig::builder_with_provider(Arc::new(client))
            .with_protocol_versions(crate::PROTOCOL_VERSIONS)
            .expect("versions")
            .with_root_certificates(roots)
            .with_no_client_auth();
        let server_config = rustls::ServerConfig::builder_with_provider(Arc::new(server))
            .with_protocol_versions(crate::PROTOCOL_VERSIONS)
            .expect("versions")
            .with_no_client_auth()
            .with_single_cert(vec![cert], key)
            .expect("server config");
        let mut client = ClientConnection::new(
            Arc::new(client_config),
            ServerName::try_from("localhost").expect("name"),
        )
        .expect("client");
        let mut server = ServerConnection::new(Arc::new(server_config)).expect("server");
        while client.is_handshaking() || server.is_handshaking() {
            let mut progressed = false;
            while client.wants_write() {
                let mut flight = Vec::new();
                client.write_tls(&mut flight).expect("client writes");
                server
                    .read_tls(&mut flight.as_slice())
                    .expect("server reads");
                server.process_new_packets()?;
                progressed = true;
            }
            while server.wants_write() {
                let mut flight = Vec::new();
                server.write_tls(&mut flight).expect("server writes");
                tamper(&mut flight);
                client
                    .read_tls(&mut flight.as_slice())
                    .expect("client reads");
                client.process_new_packets()?;
                progressed = true;
            }
            assert!(progressed, "the handshake stalled");
        }
        Ok((client, server))
    }

    fn negotiated(client: &ClientConnection, server: &ServerConnection) -> NamedGroup {
        let group = client
            .negotiated_key_exchange_group()
            .expect("client group")
            .name();
        assert_eq!(
            server
                .negotiated_key_exchange_group()
                .expect("server group")
                .name(),
            group
        );
        group
    }

    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn a_client_and_a_server_with_the_feature_negotiate_the_hybrid() {
        let (client, server) = handshake(crate::provider(), served(), |_| {}).expect("handshake");
        assert_eq!(negotiated(&client, &server), NamedGroup::X25519MLKEM768);
        assert_eq!(client.handshake_kind(), Some(HandshakeKind::Full));
    }

    /// The plain X25519 share beside the hybrid one spares a classical server the
    /// HelloRetryRequest.
    /// Verifies: SEC-post-quantum-hybrid, SEC-server-offers-no-p384
    #[test]
    fn a_client_with_the_feature_and_a_classical_server_negotiate_x25519_without_a_retry() {
        let (client, server) =
            handshake(crate::provider(), classical(served()), |_| {}).expect("handshake");
        assert_eq!(negotiated(&client, &server), NamedGroup::X25519);
        assert_eq!(client.handshake_kind(), Some(HandshakeKind::Full));
        assert_eq!(server.handshake_kind(), Some(HandshakeKind::Full));
    }

    /// Verifies: SEC-post-quantum-hybrid, SEC-server-offers-no-p384
    #[test]
    fn a_classical_client_and_a_server_with_the_feature_negotiate_x25519() {
        let (client, server) =
            handshake(classical(crate::provider()), served(), |_| {}).expect("handshake");
        assert_eq!(negotiated(&client, &server), NamedGroup::X25519);
        assert_eq!(client.handshake_kind(), Some(HandshakeKind::Full));
        assert_eq!(server.handshake_kind(), Some(HandshakeKind::Full));
    }

    /// A client gets the hybrid wherever it lists it.
    /// Verifies: SEC-server-offers-no-p384
    #[test]
    fn a_client_that_lists_the_hybrid_last_still_gets_it() {
        let client = offering(
            &[X25519, SECP256R1, SECP384R1, X25519MLKEM768],
            crate::provider(),
        );
        let (client, server) = handshake(client, served(), |_| {}).expect("handshake");
        assert_eq!(negotiated(&client, &server), NamedGroup::X25519MLKEM768);
    }

    /// Between X25519 and P-256, the client's order decides.
    /// Verifies: SEC-server-offers-no-p384
    #[test]
    fn a_classical_client_gets_the_first_it_lists_of_x25519_and_p256() {
        for (groups, taken) in [
            ([SECP384R1, SECP256R1, X25519], NamedGroup::secp256r1),
            ([SECP384R1, X25519, SECP256R1], NamedGroup::X25519),
        ] {
            let client = offering(&groups, crate::provider());
            let (client, server) = handshake(client, served(), |_| {}).expect("handshake");
            assert_eq!(negotiated(&client, &server), taken);
        }
    }

    /// Verifies: SEC-server-offers-no-p384
    #[test]
    fn a_client_that_offers_p384_alone_is_refused() {
        let client = offering(&[SECP384R1], crate::provider());
        assert_eq!(
            handshake(client, served(), |_| {}).err(),
            Some(PeerIncompatible::NoKxGroupsInCommon.into())
        );
    }

    /// Our client still reaches a foreign server that takes P-384 alone.
    /// Verifies: SEC-server-offers-no-p384
    #[test]
    fn a_client_reaches_a_server_that_offers_p384_alone() {
        let server = offering(&[SECP384R1], crate::provider());
        let (client, server) = handshake(crate::provider(), server, |_| {}).expect("handshake");
        assert_eq!(negotiated(&client, &server), NamedGroup::secp384r1);
    }

    /// A ciphertext changed on the way decapsulates to another secret, so the client cannot read
    /// what the server protected with the right one; a changed X25519 half does the same.
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn a_tampered_server_share_fails_the_handshake() {
        // The server's key share entry: the group, then the length 1 120, then the share.
        let entry = [0x11, 0xEC, 0x04, 0x60];
        for offset in [0, 1087, 1088, 1119] {
            let tampered = std::sync::atomic::AtomicBool::new(false);
            let result = handshake(crate::provider(), served(), |flight| {
                if let Some(at) = flight.windows(4).position(|w| w == entry) {
                    flight[at + 4 + offset] ^= 0x01;
                    tampered.store(true, std::sync::atomic::Ordering::SeqCst);
                }
            });
            assert!(tampered.into_inner(), "the server's share was found");
            assert!(result.is_err(), "a share changed at byte {offset}");
        }
    }
}
