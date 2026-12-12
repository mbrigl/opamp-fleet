//! A mutual TLS 1.3 handshake over pure ML-DSA-65 chains between two `hivevm-opamp` ends, in the one
//! test build, whose `hivevm-tls` carries ML-DSA-65 (SEC-agent-plane-ml-dsa-chains §1, §3, §9,
//! §10, DEV-post-quantum-in-tls-pki §6): the tracer bullet of the
//! certificates of H20. The ML-DSA certificates are built with `x509-cert` and `ml-dsa`, which
//! proves the builder before anything depends on it; the classical ones with `rcgen`.

use std::sync::{Arc, Mutex};

use hivevm_tls::Identity;
use hivevm_transport::server::listen::{ClientAuth, ServerTls};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::WebPkiServerVerifier;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{
    ClientConfig, ClientConnection, DigitallySignedStruct, DistinguishedName, ServerConnection,
    SignatureScheme,
};

#[path = "support/ml_dsa_pki.rs"]
mod ml_dsa_pki;
use ml_dsa_pki::{ClassicalCa, MlDsaCa, Role};

/// Both PKIs and a listener that holds a classical and an ML-DSA identity, and verifies client
/// certificates of either CA.
struct Fleet {
    classical: ClassicalCa,
    server_ml_dsa: MlDsaCa,
    client_ml_dsa: MlDsaCa,
    classical_server: Identity,
    ml_dsa_server: Identity,
    tls: ServerTls,
}

impl Fleet {
    fn new() -> Self {
        let classical = ClassicalCa::new();
        let server_ml_dsa = MlDsaCa::new("server-ca-ml-dsa");
        let client_ml_dsa = MlDsaCa::new("client-ca-ml-dsa");
        let classical_server = classical.issue("localhost");
        let ml_dsa_server = server_ml_dsa.issue("localhost", Role::Server);
        let mut client_cas = classical.cert_pem.clone().into_bytes();
        client_cas.extend_from_slice(&client_ml_dsa.cert_pem);
        let tls = ServerTls {
            identity: classical_server.clone(),
            client_auth: ClientAuth::Required { ca_pem: client_cas },
            ml_dsa_identity: Some(ml_dsa_server.clone()),
        };
        Self {
            classical,
            server_ml_dsa,
            client_ml_dsa,
            classical_server,
            ml_dsa_server,
            tls,
        }
    }

    fn server(&self) -> ServerConnection {
        ServerConnection::new(
            self.tls
                .rustls_config(true)
                .expect("a server configuration"),
        )
        .expect("a server connection")
    }
}

/// A server verifier that trusts `roots`, names them in `certificate_authorities` when `hint`,
/// and records the scheme of the server's CertificateVerify.
#[derive(Debug)]
struct Recording {
    inner: Arc<WebPkiServerVerifier>,
    hints: Option<Vec<DistinguishedName>>,
    schemes: Mutex<Vec<SignatureScheme>>,
}

impl Recording {
    fn new(roots_pem: &[u8], provider: Arc<rustls::crypto::CryptoProvider>, hint: bool) -> Self {
        let roots = hivevm_tls::root_store(roots_pem).expect("roots");
        let hints = hint.then(|| roots.subjects());
        let inner = WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider)
            .build()
            .expect("a verifier");
        Self {
            inner,
            hints,
            schemes: Mutex::new(Vec::new()),
        }
    }
}

impl ServerCertVerifier for Recording {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        self.inner
            .verify_server_cert(end_entity, intermediates, server_name, ocsp_response, now)
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.inner.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.schemes.lock().expect("lock").push(dss.scheme);
        self.inner.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.inner.supported_verify_schemes()
    }

    fn root_hint_subjects(&self) -> Option<&[DistinguishedName]> {
        self.hints.as_deref()
    }
}

/// A client configuration of `provider` that verifies the server with `verifier` and presents
/// `identity`.
fn client_config(
    provider: Arc<rustls::crypto::CryptoProvider>,
    verifier: Arc<Recording>,
    identity: &Identity,
) -> Arc<ClientConfig> {
    let chain = hivevm_tls::certificates(&identity.cert_pem).expect("a chain");
    let key = hivevm_tls::private_key(&identity.key_pem).expect("a key");
    Arc::new(
        ClientConfig::builder_with_provider(provider)
            .with_protocol_versions(hivevm_tls::PROTOCOL_VERSIONS)
            .expect("TLS 1.3")
            .dangerous()
            .with_custom_certificate_verifier(verifier)
            .with_client_auth_cert(chain, key)
            .expect("a client identity"),
    )
}

/// The provider of a classical stack: rustls' stock ring provider with one suite and the groups
/// X25519, P-256 and P-384 in that order, which knows no ML-DSA. rustls 0.23.48 deprecates that provider for lacking post-quantum algorithms. That lack
/// is what this peer stands for, and no public part of `hivevm_tls` builds a provider without
/// ML-DSA in a build with `post-quantum`.
#[allow(deprecated)]
fn classical() -> Arc<rustls::crypto::CryptoProvider> {
    use rustls::crypto::ring::kx_group::{SECP256R1, SECP384R1, X25519};
    Arc::new(rustls::crypto::CryptoProvider {
        cipher_suites: vec![rustls::crypto::ring::cipher_suite::TLS13_AES_128_GCM_SHA256],
        kx_groups: vec![X25519, SECP256R1, SECP384R1],
        ..rustls::crypto::ring::default_provider()
    })
}

/// Runs the handshake between `client` and `server` in memory, to its end or its failure.
fn handshake(client: &mut ClientConnection, server: &mut ServerConnection) -> Result<(), String> {
    for _ in 0..16 {
        let mut flight = Vec::new();
        while client.wants_write() {
            client.write_tls(&mut flight).expect("write");
        }
        let mut reader = flight.as_slice();
        while !reader.is_empty() {
            server.read_tls(&mut reader).expect("read");
            server
                .process_new_packets()
                .map_err(|e| format!("server: {e}"))?;
        }
        let mut flight = Vec::new();
        while server.wants_write() {
            server.write_tls(&mut flight).expect("write");
        }
        let mut reader = flight.as_slice();
        while !reader.is_empty() {
            client.read_tls(&mut reader).expect("read");
            client
                .process_new_packets()
                .map_err(|e| format!("client: {e}"))?;
        }
        if !client.is_handshaking() && !server.is_handshaking() {
            return Ok(());
        }
    }
    Err("the handshake did not end".to_string())
}

fn chain(identity: &Identity) -> Vec<CertificateDer<'static>> {
    hivevm_tls::certificates(&identity.cert_pem).expect("a chain")
}

fn connect(fleet: &Fleet, config: Arc<ClientConfig>) -> (ClientConnection, ServerConnection) {
    let mut client =
        ClientConnection::new(config, ServerName::try_from("localhost").expect("a name"))
            .expect("a client connection");
    let mut server = fleet.server();
    handshake(&mut client, &mut server).expect("the handshake succeeds");
    (client, server)
}

/// A client that names the ML-DSA server CA and holds an ML-DSA client identity is shown the
/// ML-DSA chain, and presents its own: both CertificateVerify messages are ML-DSA-65 and both
/// chains are the ML-DSA ones.
/// Verifies: SEC-agent-plane-ml-dsa-chains
#[test]
fn both_ends_authenticate_over_ml_dsa_65_chains() {
    let fleet = Fleet::new();
    let provider = Arc::new(hivevm_tls::provider());
    let verifier = Arc::new(Recording::new(
        &fleet.server_ml_dsa.cert_pem,
        provider.clone(),
        true,
    ));
    let identity = fleet.client_ml_dsa.issue("host-ml-dsa", Role::Client);
    let (client, server) = connect(&fleet, client_config(provider, verifier.clone(), &identity));

    assert_eq!(
        client.peer_certificates().expect("the server's chain"),
        chain(&fleet.ml_dsa_server).as_slice()
    );
    assert_eq!(
        *verifier.schemes.lock().expect("lock"),
        [SignatureScheme::ML_DSA_65],
        "the server's CertificateVerify"
    );
    // The listener verified the client's CertificateVerify with the key of this certificate,
    // an ML-DSA-65 key, which signs nothing but 0x0905.
    assert_eq!(
        server.peer_certificates().expect("the client's chain"),
        chain(&identity).as_slice()
    );
}

/// A client that offers `0x0905` but names no ML-DSA CA is shown the classical chain: the
/// offered schemes alone never choose it.
/// Verifies: SEC-agent-plane-ml-dsa-chains
#[test]
fn offering_0x0905_without_naming_the_ca_is_shown_the_classical_chain() {
    let fleet = Fleet::new();
    let provider = Arc::new(hivevm_tls::provider());
    let mut roots = fleet.classical.cert_pem.clone().into_bytes();
    roots.extend_from_slice(&fleet.server_ml_dsa.cert_pem);
    let verifier = Arc::new(Recording::new(&roots, provider.clone(), false));
    let identity = fleet.classical.issue("host-classical");
    let (client, _) = connect(&fleet, client_config(provider, verifier.clone(), &identity));

    assert_eq!(
        client.peer_certificates().expect("the server's chain"),
        chain(&fleet.classical_server).as_slice()
    );
    assert_ne!(
        *verifier.schemes.lock().expect("lock"),
        [SignatureScheme::ML_DSA_65]
    );
}

/// A classical client, whose provider knows no ML-DSA, is shown the classical chain and connects
/// with its classical certificate as today.
/// Verifies: SEC-agent-plane-ml-dsa-chains
#[test]
fn a_classical_client_connects_as_today() {
    let fleet = Fleet::new();
    let classical = classical();
    let verifier = Arc::new(Recording::new(
        fleet.classical.cert_pem.as_bytes(),
        classical.clone(),
        true,
    ));
    let identity = fleet.classical.issue("host-classical");
    let (client, server) = connect(
        &fleet,
        client_config(classical, verifier.clone(), &identity),
    );

    assert_eq!(
        client.peer_certificates().expect("the server's chain"),
        chain(&fleet.classical_server).as_slice()
    );
    assert_eq!(
        server.peer_certificates().expect("the client's chain"),
        chain(&identity).as_slice()
    );
    assert!(!verifier
        .schemes
        .lock()
        .expect("lock")
        .contains(&SignatureScheme::ML_DSA_65));
}

/// A client that names the ML-DSA server CA but offers no `0x0905`, a classical stack holding
/// this fleet's ML-DSA anchor among its roots, is shown the classical chain: naming the CA alone
/// never chooses the ML-DSA chain either.
/// Verifies: SEC-agent-plane-ml-dsa-chains
#[test]
fn naming_the_ca_without_offering_0x0905_is_shown_the_classical_chain() {
    let fleet = Fleet::new();
    let classical = classical();
    let mut roots = fleet.classical.cert_pem.clone().into_bytes();
    roots.extend_from_slice(&fleet.server_ml_dsa.cert_pem);
    let verifier = Arc::new(Recording::new(&roots, classical.clone(), true));
    assert!(verifier
        .hints
        .as_ref()
        .expect("hints")
        .iter()
        .any(|name| name.as_ref()
            == hivevm_tls::root_store(&fleet.server_ml_dsa.cert_pem)
                .expect("a root")
                .subjects()[0]
                .as_ref()));
    let identity = fleet.classical.issue("host-classical");
    let (client, _) = connect(&fleet, client_config(classical, verifier, &identity));

    assert_eq!(
        client.peer_certificates().expect("the server's chain"),
        chain(&fleet.classical_server).as_slice()
    );
}

/// A client whose ML-DSA certificate was issued by a CA the listener does not trust is refused,
/// though it is signed with ML-DSA-65: the listener's roots decide, not the algorithm.
/// Verifies: SEC-agent-plane-ml-dsa-chains
#[test]
fn an_ml_dsa_client_of_a_foreign_ca_is_refused() {
    let fleet = Fleet::new();
    let provider = Arc::new(hivevm_tls::provider());
    let verifier = Arc::new(Recording::new(
        &fleet.server_ml_dsa.cert_pem,
        provider.clone(),
        true,
    ));
    let foreign = MlDsaCa::new("client-ca-ml-dsa").issue("host-foreign", Role::Client);
    let mut client = ClientConnection::new(
        client_config(provider, verifier, &foreign),
        ServerName::try_from("localhost").expect("a name"),
    )
    .expect("a client connection");
    let mut server = fleet.server();
    let refused = handshake(&mut client, &mut server).expect_err("a foreign CA");
    assert!(refused.starts_with("server:"), "{refused}");
}
