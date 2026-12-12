//! The Agent plane's ML-DSA chains end to end over the real listener
//! (SEC-agent-plane-ml-dsa-chains): a Server with both pairs and both client CAs admits a classical
//! member as before and an ML-DSA member over ML-DSA chains on both sides, refuses a revoked
//! ML-DSA certificate and closes its session, and signs a member's move over the connection. The
//! one test build carries ML-DSA-65 (DEV-post-quantum-in-tls-pki §6).

#[path = "support/ml_dsa.rs"]
mod ml_dsa;

use std::sync::Arc;

use fleet_server::agent_plane::agent_cases::Admission;
use fleet_server::fleet::AppState;
use fleet_server::trust::revocation::Revocations;
use hivevm_opamp::proto::{
    AgentCapabilities, AgentToServer, CertificateRequest, ConnectionSettingsRequest,
    OpAmpConnectionSettingsRequest, ServerToAgent,
};
use hivevm_opamp::uid::InstanceUid;
use hivevm_tls::client::ClientTls;
use hivevm_tls::Identity;
use ml_dsa::MlDsaCa;
use prost::Message as _;
use rcgen::{CertificateParams, IsCa, Issuer, KeyPair};

/// The classical CA, which issues the server certificate and the classical host certificates.
struct Classical {
    cert_pem: String,
    key_pem: String,
}

impl Classical {
    fn new() -> Self {
        let key = KeyPair::generate().expect("key");
        let mut params = CertificateParams::new(Vec::<String>::new()).expect("params");
        params
            .distinguished_name
            .push(rcgen::DnType::CommonName, "Fleet Client CA");
        params.is_ca = IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        Classical {
            cert_pem: params.self_signed(&key).expect("ca").pem(),
            key_pem: key.serialize_pem(),
        }
    }

    /// A leaf for `localhost` and `127.0.0.1` that serves and authenticates a client, naming
    /// `host` where given, and its key.
    fn issue(&self, host: Option<&str>) -> (String, KeyPair) {
        let issuer = Issuer::from_ca_cert_pem(
            &self.cert_pem,
            KeyPair::from_pem(&self.key_pem).expect("key"),
        )
        .expect("issuer");
        let key = KeyPair::generate().expect("key");
        let mut params = CertificateParams::new(vec!["localhost".to_string()]).expect("params");
        params
            .subject_alt_names
            .push(rcgen::SanType::IpAddress([127, 0, 0, 1].into()));
        if let Some(host) = host {
            params.subject_alt_names.push(rcgen::SanType::URI(
                format!("urn:opamp-fleet:host:{host}")
                    .try_into()
                    .expect("uri"),
            ));
        }
        (params.signed_by(&key, &issuer).expect("leaf").pem(), key)
    }
}

/// A Server serving both chains and signing with both client CAs.
struct Served {
    port: u16,
    classical: Classical,
    ml_dsa: MlDsaCa,
    state: Arc<AppState>,
    revocations: Arc<Revocations>,
    client_ca: fleet_server::trust::ca::ClientCa,
    /// The directory the Server's files and data live in, removed when the test ends.
    _dir: tempfile::TempDir,
}

async fn serve() -> Served {
    hivevm_tls::install_ring_provider();
    let dir = tempfile::tempdir().expect("tempdir");
    let at = |name: &str, content: &str| {
        let path = dir.path().join(name);
        std::fs::write(&path, content).expect("write");
        path
    };
    let classical = Classical::new();
    let ml_dsa = MlDsaCa::new("Fleet ML-DSA CA");
    let (server_cert, server_key) = classical.issue(None);
    let ml_dsa_server = ml_dsa.server();
    let tls = toml::from_str::<fleet_server::config::TlsConfig>(&format!(
        "cert_file = {:?}\nkey_file = {:?}\nclient_ca_file = {:?}\n\
         cert_file_ml_dsa = {:?}\nkey_file_ml_dsa = {:?}\n",
        at("server.pem", &server_cert),
        at("server-key.pem", &server_key.serialize_pem()),
        at(
            "client-cas.pem",
            &format!("{}{}", classical.cert_pem, ml_dsa.cert_pem)
        ),
        at("server-ml-dsa.pem", &ml_dsa_server.cert_pem),
        at("server-ml-dsa-key.pem", &ml_dsa_server.key_pem),
    ))
    .expect("[tls]");
    let client_ca_config = toml::from_str::<fleet_server::config::ClientCaConfig>(&format!(
        "cert_file = {:?}\nkey_file = {:?}\ncert_file_ml_dsa = {:?}\nkey_file_ml_dsa = {:?}\n",
        at("client-ca.pem", &classical.cert_pem),
        at("client-ca-key.pem", &classical.key_pem),
        at("client-ca-ml-dsa.pem", &ml_dsa.cert_pem),
        at("client-ca-ml-dsa-key.pem", &ml_dsa.key_pem),
    ))
    .expect("[client_ca]");
    let client_ca = || {
        fleet_server::trust::ca::ClientCa::for_server(&client_ca_config, &tls, None, true)
            .expect("client CA")
    };
    let planes =
        fleet_server::listeners::tls::server_tls(&tls, None, None, true).expect("server material");
    let data_dir = dir.path().join("fleet-configs");
    let revocations = Arc::new(
        Revocations::open(
            Box::new(fleet_server::stores::fs::FsLedgerStore::open(&data_dir).expect("ledger")),
            Arc::new(fleet_server::clock::SystemClock),
            planes.authorities.clone(),
        )
        .expect("revocations"),
    );
    let state = Arc::new(
        AppState::new(data_dir)
            .expect("state")
            .with_client_ca(Some(client_ca()))
            .with_revocations(Some(revocations.clone())),
    );
    let admission = Admission::new(true)
        .with_enrolment(planes.issuers, None)
        .with_revocations(Some(revocations.clone()));
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    tokio::spawn(fleet_server::instance::serve(
        fleet_server::instance::Planes {
            agent: Some(fleet_server::instance::Plane {
                router: fleet_server::agent_app(state.clone(), admission),
                listener,
                tls: planes
                    .agent
                    .rustls_config(true)
                    .expect("the Agent plane's TLS"),
                max_connections: 64,
                max_new_connections_per_sec: None,
            }),
            operator: None,
            enrolment: None,
            drain: std::time::Duration::from_secs(1),
            state: state.clone(),
            pace: None,
        },
        None,
        None,
        std::future::pending(),
    ));
    Served {
        port,
        classical,
        ml_dsa,
        state,
        revocations,
        client_ca: client_ca(),
        _dir: dir,
    }
}

impl Served {
    fn endpoint(&self) -> String {
        format!("https://127.0.0.1:{}/v1/opamp", self.port)
    }

    /// A Client's TLS: trusting `ca_pem`, strict where it holds an ML-DSA CA, presenting
    /// `cert_pem` and `key_pem`.
    fn client_tls(ca_pem: &str, cert_pem: &str, key_pem: &str) -> ClientTls {
        ClientTls {
            ca_pem: Some(ca_pem.as_bytes().to_vec()),
            identity: Some(Identity {
                cert_pem: cert_pem.as_bytes().to_vec(),
                key_pem: key_pem.as_bytes().to_vec().into(),
            }),
            exempt: false,
        }
    }

    fn admitted(&self, uid: &InstanceUid) -> bool {
        self.state
            .snapshot()
            .iter()
            .any(|agent| agent.instance_uid == uid.to_string())
    }
}

fn report(uid: &InstanceUid) -> AgentToServer {
    AgentToServer {
        instance_uid: uid.as_bytes().to_vec(),
        sequence_num: 1,
        capabilities: AgentCapabilities::ReportsStatus as u64,
        ..Default::default()
    }
}

/// Posts `message` over `tls`, answering the status and the reply.
async fn post(
    tls: &ClientTls,
    endpoint: &str,
    message: AgentToServer,
) -> Result<(reqwest::StatusCode, ServerToAgent), String> {
    let client = tls
        .https_client(hivevm_tls::client::Timeouts::Total(
            std::time::Duration::from_secs(10),
        ))
        .expect("client");
    let response = client
        .post(endpoint)
        .header(reqwest::header::CONTENT_TYPE, "application/x-protobuf")
        .body(message.encode_to_vec())
        .send()
        .await
        .map_err(|e| format!("{e:?}"))?;
    let status = response.status();
    let body = response.bytes().await.map_err(|e| e.to_string())?;
    Ok((status, ServerToAgent::decode(body).unwrap_or_default()))
}

/// A classical member is admitted over the classical chain, as before.
/// Verifies: SEC-agent-plane-ml-dsa-chains
#[tokio::test]
async fn a_classical_member_is_admitted_over_the_classical_chain() {
    let served = serve().await;
    let (cert, key) = served.classical.issue(Some("host-c"));
    let tls = Served::client_tls(&served.classical.cert_pem, &cert, &key.serialize_pem());
    let uid = InstanceUid::default();
    let (status, _) = post(&tls, &served.endpoint(), report(&uid))
        .await
        .expect("admitted");
    assert!(status.is_success(), "{status}");
    assert!(served.admitted(&uid));
}

/// A Client with an ML-DSA anchor and an ML-DSA host certificate is admitted as a member over
/// ML-DSA chains on both sides: its strict trust accepts only the ML-DSA chain.
/// Verifies: SEC-agent-plane-ml-dsa-chains
#[tokio::test]
async fn an_ml_dsa_member_is_admitted_over_ml_dsa_chains_on_both_sides() {
    let served = serve().await;
    let host = served.ml_dsa.host("host-m");
    let tls = Served::client_tls(&served.ml_dsa.cert_pem, &host.cert_pem, &host.key_pem);
    let uid = InstanceUid::default();
    let (status, _) = post(&tls, &served.endpoint(), report(&uid))
        .await
        .expect("admitted");
    assert!(status.is_success(), "{status}");
    assert!(served.admitted(&uid));
}

/// A revoked ML-DSA certificate is refused, and an open session it admitted is closed with
/// `revoked`.
/// Verifies: SEC-agent-plane-ml-dsa-chains
/// Verifies: SEC-admission-bootstrap-ca-optional
#[tokio::test]
async fn a_revoked_ml_dsa_certificate_is_refused_and_its_session_closed() {
    use futures_util::{SinkExt as _, StreamExt as _};
    use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
    use tokio_tungstenite::tungstenite::Message as Ws;
    let served = serve().await;
    let host = served.ml_dsa.host("host-r");
    let tls = Served::client_tls(&served.ml_dsa.cert_pem, &host.cert_pem, &host.key_pem);
    let tcp = tokio::net::TcpStream::connect(("127.0.0.1", served.port))
        .await
        .expect("connect");
    let (mut socket, _) = tokio_tungstenite::client_async_tls_with_config(
        served
            .endpoint()
            .replace("https://", "wss://")
            .into_client_request()
            .expect("request"),
        tcp,
        None,
        Some(tokio_tungstenite::Connector::Rustls(
            tls.rustls_config().expect("config").expect("some"),
        )),
    )
    .await
    .expect("admitted");
    let uid = InstanceUid::default();
    let mut frame = vec![0u8];
    report(&uid).encode(&mut frame).expect("encode");
    socket.send(Ws::Binary(frame.into())).await.expect("send");
    let answered = tokio::time::timeout(std::time::Duration::from_secs(5), socket.next())
        .await
        .expect("answered in time");
    assert!(matches!(answered, Some(Ok(Ws::Binary(_)))), "{answered:?}");

    let der = hivevm_tls::certificates(host.cert_pem.as_bytes()).expect("pem");
    let id = fleet_server::trust::ca::cert_id(der[0].as_ref()).expect("id");
    served
        .revocations
        .revoke_certificate("client", &id.serial)
        .expect("revoke");
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    let closed = loop {
        match tokio::time::timeout_at(deadline, socket.next())
            .await
            .expect("closed in time")
        {
            Some(Ok(Ws::Close(Some(frame)))) => break (u16::from(frame.code), frame.reason),
            Some(Ok(_)) => continue,
            other => panic!("closed without a code: {other:?}"),
        }
    };
    assert_eq!(closed.0, 1008);
    assert_eq!(closed.1.as_str(), "revoked");
    let (status, _) = post(&tls, &served.endpoint(), report(&uid))
        .await
        .expect("answered");
    assert_eq!(status, reqwest::StatusCode::UNAUTHORIZED);
}

/// A classical member whose certificate the register roots in an approved enrolment sends a
/// request for an ML-DSA-65 key over its connection, its proof signed with its classical key: the
/// Server signs it with the ML-DSA client CA, and the new certificate admits it over ML-DSA chains.
/// Verifies: SEC-agent-plane-ml-dsa-chains
#[tokio::test]
async fn a_member_moves_to_ml_dsa_over_its_connection() {
    use rcgen::SigningKey as _;
    let served = serve().await;
    let (cert, key) = served.classical.issue(Some("host-move"));
    let der = hivevm_tls::certificates(cert.as_bytes()).expect("pem")[0]
        .as_ref()
        .to_vec();
    // As an approval registers an enrolment: the root of the chain.
    served
        .revocations
        .record(
            fleet_server::trust::ca::facts(&der).expect("facts"),
            &[1; 16],
            None,
        )
        .expect("registered");
    let (csr, new_key) = ml_dsa::renewal_request(&der, |message| key.sign(message).expect("sign"));
    let uid = InstanceUid::default();
    let mut message = report(&uid);
    message.connection_settings_request = Some(ConnectionSettingsRequest {
        opamp: Some(OpAmpConnectionSettingsRequest {
            certificate_request: Some(CertificateRequest {
                csr: csr.into_bytes(),
            }),
        }),
    });
    let tls = Served::client_tls(&served.classical.cert_pem, &cert, &key.serialize_pem());
    let (_, reply) = post(&tls, &served.endpoint(), message)
        .await
        .expect("answered");
    assert!(reply.error_response.is_none(), "{:?}", reply.error_response);
    let issued = String::from_utf8(
        reply
            .connection_settings
            .and_then(|offers| offers.opamp)
            .and_then(|opamp| opamp.certificate)
            .expect("a certificate")
            .cert,
    )
    .expect("PEM");
    let issued_der = hivevm_tls::certificates(issued.as_bytes()).expect("pem")[0]
        .as_ref()
        .to_vec();
    let facts = fleet_server::trust::ca::facts(&issued_der).expect("facts");
    assert_eq!(
        served.client_ca.issuer_kind(&facts.id.issuer),
        Some(fleet_server::trust::signing::KeyKind::MlDsa65)
    );
    assert_eq!(facts.host.as_deref(), Some("host-move"));

    let moved = Served::client_tls(&served.ml_dsa.cert_pem, &issued, &new_key);
    let (status, _) = post(&moved, &served.endpoint(), report(&InstanceUid::default()))
        .await
        .expect("admitted");
    assert!(status.is_success(), "{status}");
}
