//! A mutual TLS 1.3 handshake over pure ML-DSA-65 chains between two `opamp` ends, in a build
//! with `post-quantum` (SEC-agent-plane-ml-dsa-chains §1, §3, §9, §10): the tracer bullet of the
//! certificates of H20. The ML-DSA certificates are built with `x509-cert` and `ml-dsa`, which
//! proves the builder before anything depends on it; the classical ones with `rcgen`.

use std::str::FromStr as _;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ml_dsa::signature::Keypair as _;
use ml_dsa::MlDsa65;
use opamp::server::listen::{ClientAuth, ServerTls};
use opamp::tls::Identity;
use ring::rand::SecureRandom as _;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::WebPkiServerVerifier;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{
    ClientConfig, ClientConnection, DigitallySignedStruct, DistinguishedName, ServerConnection,
    SignatureScheme,
};
use x509_cert::builder::profile::BuilderProfile;
use x509_cert::builder::{Builder as _, CertificateBuilder};
use x509_cert::der::asn1::Ia5String;
use x509_cert::der::oid::db::rfc5280::{ID_KP_CLIENT_AUTH, ID_KP_SERVER_AUTH};
use x509_cert::der::pem::LineEnding;
use x509_cert::der::EncodePem as _;
use x509_cert::ext::pkix::name::GeneralName;
use x509_cert::ext::pkix::{BasicConstraints, ExtendedKeyUsage, SubjectAltName};
use x509_cert::ext::{Extension, ToExtension as _};
use x509_cert::name::Name;
use x509_cert::serial_number::SerialNumber;
use x509_cert::spki::{SubjectPublicKeyInfoOwned, SubjectPublicKeyInfoRef};
use x509_cert::time::Validity;
use x509_cert::TbsCertificate;

/// What a certificate is for, which decides its extensions.
#[derive(Clone, Copy)]
enum Role {
    Ca,
    Server,
    Client,
}

/// A profile of exactly the extensions a fleet certificate of `role` carries.
struct Profile {
    issuer: Name,
    subject: Name,
    role: Role,
}

impl BuilderProfile for Profile {
    fn get_issuer(&self, _subject: &Name) -> Name {
        self.issuer.clone()
    }

    fn get_subject(&self) -> Name {
        self.subject.clone()
    }

    fn build_extensions(
        &self,
        _spk: SubjectPublicKeyInfoRef<'_>,
        _issuer_spk: SubjectPublicKeyInfoRef<'_>,
        tbs: &TbsCertificate,
    ) -> x509_cert::builder::Result<Vec<Extension>> {
        let subject = tbs.subject();
        let mut extensions = Vec::new();
        let constraints = BasicConstraints {
            ca: matches!(self.role, Role::Ca),
            path_len_constraint: matches!(self.role, Role::Ca).then_some(0),
        };
        extensions.push(constraints.to_extension(subject, &extensions)?);
        let usage = match self.role {
            Role::Ca => return Ok(extensions),
            Role::Server => ID_KP_SERVER_AUTH,
            Role::Client => ID_KP_CLIENT_AUTH,
        };
        extensions.push(ExtendedKeyUsage(vec![usage]).to_extension(subject, &extensions)?);
        if matches!(self.role, Role::Server) {
            let name = GeneralName::DnsName(Ia5String::new("localhost").expect("a name"));
            extensions.push(SubjectAltName(vec![name]).to_extension(subject, &extensions)?);
        }
        Ok(extensions)
    }
}

/// A fresh ML-DSA-65 key from a random seed.
fn ml_dsa_key() -> ml_dsa::SigningKey<MlDsa65> {
    let mut seed = [0u8; 32];
    ring::rand::SystemRandom::new()
        .fill(&mut seed)
        .expect("a seed");
    ml_dsa::SigningKey::<MlDsa65>::from_seed(&seed.into())
}

/// `key` as PKCS#8 in the `seed` form, in PEM.
fn key_pem(key: &ml_dsa::SigningKey<MlDsa65>) -> Vec<u8> {
    use ml_dsa::pkcs8::EncodePrivateKey as _;
    let der = key.to_pkcs8_der().expect("PKCS#8");
    x509_cert::der::pem::encode_string("PRIVATE KEY", LineEnding::LF, der.as_bytes())
        .expect("PEM")
        .into_bytes()
}

/// An ML-DSA-65 CA: its certificate, its key and its name.
struct MlDsaCa {
    cert_pem: Vec<u8>,
    key: ml_dsa::SigningKey<MlDsa65>,
    name: Name,
}

impl MlDsaCa {
    fn new(common_name: &str) -> Self {
        let key = ml_dsa_key();
        let name = Name::from_str(&format!("CN={common_name}")).expect("a name");
        let cert = build(&key, &key, name.clone(), name.clone(), Role::Ca);
        Self {
            cert_pem: cert,
            key,
            name,
        }
    }

    /// A certificate of `role` for a key of its own, and that key, signed by this CA.
    fn issue(&self, common_name: &str, role: Role) -> Identity {
        let key = ml_dsa_key();
        let subject = Name::from_str(&format!("CN={common_name}")).expect("a name");
        let cert_pem = build(&key, &self.key, self.name.clone(), subject, role);
        Identity {
            cert_pem,
            key_pem: key_pem(&key).into(),
        }
    }
}

/// The certificate of `subject_key`'s public key, issued by `issuer` and signed with
/// `issuer_key`, in PEM.
fn build(
    subject_key: &ml_dsa::SigningKey<MlDsa65>,
    issuer_key: &ml_dsa::SigningKey<MlDsa65>,
    issuer: Name,
    subject: Name,
    role: Role,
) -> Vec<u8> {
    let spki = SubjectPublicKeyInfoOwned::from_key(&subject_key.verifying_key()).expect("SPKI");
    let mut serial = [0u8; 16];
    ring::rand::SystemRandom::new()
        .fill(&mut serial)
        .expect("a serial");
    serial[0] &= 0x7f;
    serial[0] |= 0x01;
    let builder = CertificateBuilder::new(
        Profile {
            issuer,
            subject,
            role,
        },
        SerialNumber::new(&serial).expect("a serial"),
        Validity::from_now(Duration::from_secs(3600)).expect("a validity"),
        spki,
    )
    .expect("a builder");
    builder
        .build::<_, ml_dsa::Signature<MlDsa65>>(issuer_key)
        .expect("a certificate")
        .to_pem(LineEnding::LF)
        .expect("PEM")
        .into_bytes()
}

/// A classical CA of `rcgen`, and identities it issues.
struct ClassicalCa {
    cert_pem: String,
    key_pem: String,
}

impl ClassicalCa {
    fn new() -> Self {
        let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("a key");
        let mut params =
            rcgen::CertificateParams::new(vec!["classical-ca".to_string()]).expect("params");
        params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        let cert = params.self_signed(&key).expect("a CA");
        Self {
            cert_pem: cert.pem(),
            key_pem: key.serialize_pem(),
        }
    }

    fn issue(&self, name: &str) -> Identity {
        let ca_key = rcgen::KeyPair::from_pem(&self.key_pem).expect("the CA key");
        let issuer = rcgen::Issuer::from_ca_cert_pem(&self.cert_pem, ca_key).expect("an issuer");
        let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("a key");
        let cert = rcgen::CertificateParams::new(vec![name.to_string()])
            .expect("params")
            .signed_by(&key, &issuer)
            .expect("a certificate");
        Identity {
            cert_pem: cert.pem().into_bytes(),
            key_pem: key.serialize_pem().into_bytes().into(),
        }
    }
}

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
        ServerConnection::new(self.tls.rustls_config().expect("a server configuration"))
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
        let roots = opamp::tls::root_store(roots_pem).expect("roots");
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
    let chain = opamp::tls::certificates(&identity.cert_pem).expect("a chain");
    let key = opamp::tls::private_key(&identity.key_pem).expect("a key");
    Arc::new(
        ClientConfig::builder_with_provider(provider)
            .with_protocol_versions(opamp::tls::PROTOCOL_VERSIONS)
            .expect("TLS 1.3")
            .dangerous()
            .with_custom_certificate_verifier(verifier)
            .with_client_auth_cert(chain, key)
            .expect("a client identity"),
    )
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
    opamp::tls::certificates(&identity.cert_pem).expect("a chain")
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
    let provider = Arc::new(opamp::tls::provider());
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
    let provider = Arc::new(opamp::tls::provider());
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
    let classical = Arc::new(rustls::crypto::CryptoProvider {
        cipher_suites: vec![rustls::crypto::ring::cipher_suite::TLS13_AES_128_GCM_SHA256],
        ..rustls::crypto::ring::default_provider()
    });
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
    let classical = Arc::new(rustls::crypto::CryptoProvider {
        cipher_suites: vec![rustls::crypto::ring::cipher_suite::TLS13_AES_128_GCM_SHA256],
        ..rustls::crypto::ring::default_provider()
    });
    let mut roots = fleet.classical.cert_pem.clone().into_bytes();
    roots.extend_from_slice(&fleet.server_ml_dsa.cert_pem);
    let verifier = Arc::new(Recording::new(&roots, classical.clone(), true));
    assert!(verifier
        .hints
        .as_ref()
        .expect("hints")
        .iter()
        .any(|name| name.as_ref()
            == opamp::tls::root_store(&fleet.server_ml_dsa.cert_pem)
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
    let provider = Arc::new(opamp::tls::provider());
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
