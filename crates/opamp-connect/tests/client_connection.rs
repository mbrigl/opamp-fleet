//! One upstream connection built from its description (DEV-ten-crates-drivers-apart): the client's
//! TLS, credential and transport against the server's listener, through the probe and through a
//! full run.

use std::sync::Arc;
use std::time::Duration;

use axum::http::{header, StatusCode};
use axum::routing::post;
use fleet_tls::client::{ClientTls, Timeouts};
use fleet_tls::Identity;
use fleet_transport::server::listen::{ClientAuth, Handle, Listener, PeerCertificate, ServerTls};
use futures_util::{SinkExt, StreamExt};
use opamp::client::{AfterReply, Ended, ReportSink, Session, StopSignal};
use opamp::frame;
use opamp::proto::{AgentToServer, ServerToAgent};
use opamp_connect::client::Connection;
use opamp_connect::server::{Handler, NoOutbound, Rejection, Reply, RequestInfo, Settings};
use rcgen::{CertificateParams, IsCa, Issuer, KeyPair};
use tokio_tungstenite::tungstenite::http::HeaderMap;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::Message;

#[path = "../../fleet-transport/src/client/connect_proxy.rs"]
mod connect_proxy;
#[path = "support/ml_dsa_pki.rs"]
mod ml_dsa_pki;
use connect_proxy::{Answer, RecordingProxy};
use ml_dsa_pki::{ClassicalCa, MlDsaCa, Role};

struct Pki {
    ca_pem: String,
    ca_key_pem: String,
}

impl Pki {
    fn new() -> Self {
        let key = KeyPair::generate().expect("ca key");
        let mut params = CertificateParams::new(vec!["opamp-test-ca".to_string()]).expect("params");
        params.is_ca = IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        let cert = params.self_signed(&key).expect("ca");
        Pki {
            ca_pem: cert.pem(),
            ca_key_pem: key.serialize_pem(),
        }
    }

    fn issue(&self, name: &str) -> Identity {
        let ca_key = KeyPair::from_pem(&self.ca_key_pem).expect("ca key");
        let issuer = Issuer::from_ca_cert_pem(&self.ca_pem, ca_key).expect("issuer");
        let key = KeyPair::generate().expect("key");
        let params = CertificateParams::new(vec![name.to_string()]).expect("params");
        let cert = params.signed_by(&key, &issuer).expect("signed");
        Identity {
            cert_pem: cert.pem().into_bytes(),
            key_pem: key.serialize_pem().into_bytes().into(),
        }
    }
}

/// Admits a connection that brings the credential and a client certificate, and answers every
/// report with its own `instance_uid`.
struct Gate;

impl Handler for Gate {
    type Connection = ();
    type Outbound = NoOutbound;

    fn on_connecting(
        &self,
        request: &RequestInfo<'_>,
    ) -> Result<((), Option<NoOutbound>), Rejection> {
        let certificate = request
            .extensions
            .get::<PeerCertificate>()
            .is_some_and(PeerCertificate::present);
        let credential = request
            .headers
            .get(header::AUTHORIZATION)
            .is_some_and(|value| value == "Bearer secret");
        if certificate && credential {
            Ok(((), None))
        } else {
            Err(Rejection {
                status: StatusCode::UNAUTHORIZED,
                headers: Vec::new(),
                message: "refused".to_string(),
            })
        }
    }

    async fn on_message(&self, _: &mut (), message: AgentToServer) -> Reply {
        Reply::Send(ServerToAgent {
            instance_uid: message.instance_uid,
            ..Default::default()
        })
    }

    fn on_outbound(&self, _: &mut (), item: std::convert::Infallible) -> Vec<ServerToAgent> {
        match item {}
    }
}

/// The endpoint over TLS with an optional client certificate, plus a route that redirects.
fn serve(pki: &Pki) -> u16 {
    serve_tls(ServerTls {
        ml_dsa_identity: None,
        identity: pki.issue("localhost"),
        client_auth: ClientAuth::Optional {
            ca_pem: pki.ca_pem.clone().into_bytes(),
        },
    })
}

/// The endpoint over `tls`, plus a route that redirects.
fn serve_tls(tls: ServerTls) -> u16 {
    fleet_tls::install_ring_provider();
    let tls = tls.rustls_config().expect("server config");
    let router = opamp_connect::server::router(Arc::new(Gate), Settings::new(4096)).route(
        "/moved",
        post(|| async {
            (
                StatusCode::TEMPORARY_REDIRECT,
                [(header::LOCATION, "/v1/opamp")],
            )
        }),
    );
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    tokio::spawn(
        Listener::new(listener, Handle::new())
            .with_tls(tls)
            .serve(router),
    );
    port
}

fn connection(endpoint: String, pki: &Pki, identity: Option<Identity>) -> Connection {
    described(
        endpoint,
        ClientTls {
            ca_pem: Some(pki.ca_pem.clone().into_bytes()),
            identity,
            exempt: false,
        },
    )
}

/// A connection to `endpoint` with the credential the gate asks for and `tls`.
fn described(endpoint: String, tls: ClientTls) -> Connection {
    Connection {
        endpoint,
        authorization: Some(opamp_connect::client::connection::Zeroizing::new(
            "Bearer secret".to_string(),
        )),
        tls,
        max_message_size: 4096,
        heartbeat: None,
        poll: Duration::from_millis(50),
        proxy: None,
    }
}

fn report() -> Option<AgentToServer> {
    Some(AgentToServer {
        instance_uid: vec![7; 16],
        sequence_num: 1,
        ..Default::default()
    })
}

/// The probe proves a connection over either transport with the trust, the identity and the
/// credential the description names — and fails without the identity the server asks for.
/// Verifies: DEV-ten-crates-drivers-apart
#[tokio::test]
async fn the_probe_connects_with_the_described_material_on_both_transports() {
    let pki = Pki::new();
    let port = serve(&pki);
    for scheme in ["wss", "https"] {
        let endpoint = format!("{scheme}://localhost:{port}/v1/opamp");
        let with = connection(endpoint.clone(), &pki, Some(pki.issue("agent")));
        opamp_connect::client::connection::probe(&with, report)
            .await
            .unwrap_or_else(|e| panic!("{scheme}: {e}"));
        let without = connection(endpoint, &pki, None);
        assert!(
            opamp_connect::client::connection::probe(&without, report)
                .await
                .is_err(),
            "{scheme}: a connection without the client certificate was admitted"
        );
    }
}

/// `connection` through `proxy`.
fn through(mut connection: Connection, proxy: &RecordingProxy) -> Connection {
    connection.proxy = Some(fleet_transport::proxy::Proxy::parse(&proxy.url()).expect("proxy"));
    connection
}

/// Through a proxy, a WebSocket asks it for the endpoint's host as written and its port, and the
/// Server admits the client by its certificate as on a direct connection; the trust the
/// description names decides the TLS, so a server of another CA is refused
/// (CLT-proxy-tunnel-in-fleet-transport §5).
/// Verifies: CLT-proxy-tunnel-in-fleet-transport
#[tokio::test]
async fn through_the_proxy_the_server_admits_the_client_by_its_certificate() {
    let pki = Pki::new();
    let port = serve(&pki);
    let proxy = RecordingProxy::start(Answer::Tunnel).await;
    let endpoint = format!("wss://localhost:{port}/v1/opamp");
    let with = through(
        connection(endpoint.clone(), &pki, Some(pki.issue("agent"))),
        &proxy,
    );
    opamp_connect::client::connection::probe(&with, report)
        .await
        .expect("admitted through the proxy");
    assert_eq!(proxy.targets(), [format!("localhost:{port}")]);
    let without = through(connection(endpoint.clone(), &pki, None), &proxy);
    assert!(
        opamp_connect::client::connection::probe(&without, report)
            .await
            .is_err(),
        "a connection without the client certificate was admitted"
    );
    let other = Pki::new();
    let untrusted = through(
        connection(endpoint, &other, Some(other.issue("agent"))),
        &proxy,
    );
    let error = opamp_connect::client::connection::probe(&untrusted, report)
        .await
        .expect_err("a server of another CA was trusted");
    assert!(error.contains("certificate"), "{error}");
    assert_eq!(proxy.targets().len(), 3, "every attempt went through it");
}

/// A proxy that refuses the tunnel fails the probe with its reason: a 407 says it demands
/// credentials (CLT-proxy-tunnel-in-fleet-transport §5).
/// Verifies: CLT-proxy-tunnel-in-fleet-transport
#[tokio::test]
async fn a_proxy_that_demands_credentials_fails_the_probe_saying_so() {
    let pki = Pki::new();
    let port = serve(&pki);
    let proxy = RecordingProxy::start(Answer::Raw(
        b"HTTP/1.1 407 Proxy Authentication Required\r\n\r\n".to_vec(),
    ))
    .await;
    let refused = through(
        connection(
            format!("wss://localhost:{port}/v1/opamp"),
            &pki,
            Some(pki.issue("agent")),
        ),
        &proxy,
    );
    let error = opamp_connect::client::connection::probe(&refused, report)
        .await
        .expect_err("refused by the proxy");
    assert!(error.contains("demands credentials"), "{error}");
}

/// Over `https://`, the exchange and the probe go through the proxy as a `CONNECT` tunnel, and the
/// Server admits the client by its certificate inside it; a run over the transport the scheme
/// names does too (CLT-proxy-tunnel-in-fleet-transport §2, §5, §9).
/// Verifies: CLT-proxy-tunnel-in-fleet-transport
#[tokio::test]
async fn over_https_the_exchange_and_the_probe_go_through_the_proxy() {
    let pki = Pki::new();
    let port = serve(&pki);
    let proxy = RecordingProxy::start(Answer::Tunnel).await;
    let endpoint = format!("https://localhost:{port}/v1/opamp");
    let with = through(
        connection(endpoint.clone(), &pki, Some(pki.issue("agent"))),
        &proxy,
    );
    opamp_connect::client::connection::probe(&with, report)
        .await
        .expect("admitted through the proxy");
    let without = through(connection(endpoint, &pki, None), &proxy);
    assert!(
        opamp_connect::client::connection::probe(&without, report)
            .await
            .is_err(),
        "a connection without the client certificate was admitted"
    );
    assert_eq!(
        proxy.targets(),
        [format!("localhost:{port}"), format!("localhost:{port}")],
        "both went through the proxy, for the endpoint's host as written"
    );
}

/// `connection` through `proxy` with Basic of `username` and `password`.
fn through_with_basic(
    mut connection: Connection,
    proxy: &RecordingProxy,
    username: &str,
    password: &str,
) -> Connection {
    connection.proxy = Some(
        fleet_transport::proxy::Proxy::parse(&proxy.url())
            .expect("proxy")
            .with_basic(username, password)
            .expect("a loopback proxy takes Basic"),
    );
    connection
}

/// With Basic, the `CONNECT` of a WebSocket and of an `https://` exchange each carry
/// `Proxy-Authorization: Basic` of the username and the password, and the description's `Debug`
/// shows neither (CLT-proxy-tunnel-in-fleet-transport §5, §7).
/// Verifies: CLT-proxy-tunnel-in-fleet-transport
#[tokio::test]
async fn with_basic_each_connect_carries_the_credential() {
    let pki = Pki::new();
    let port = serve(&pki);
    let proxy = RecordingProxy::start(Answer::Tunnel).await;
    for scheme in ["wss", "https"] {
        let described = through_with_basic(
            connection(
                format!("{scheme}://localhost:{port}/v1/opamp"),
                &pki,
                Some(pki.issue("agent")),
            ),
            &proxy,
            "fleet",
            "s3cret",
        );
        let shown = format!("{described:?}");
        assert!(
            !shown.contains("s3cret") && !shown.contains("ZmxlZXQ6"),
            "{shown}"
        );
        opamp_connect::client::connection::probe(&described, report)
            .await
            .unwrap_or_else(|e| panic!("{scheme}: {e}"));
    }
    let basic = Some("Basic ZmxlZXQ6czNjcmV0".to_string());
    assert_eq!(proxy.authorizations(), [basic.clone(), basic]);
}

/// A proxy that answers 407 to the credential fails the attempt on either transport, saying it
/// refused the credentials (CLT-proxy-tunnel-in-fleet-transport §5, §7).
/// Verifies: CLT-proxy-tunnel-in-fleet-transport
#[tokio::test]
async fn a_proxy_that_refuses_the_credential_fails_the_attempt_saying_so() {
    let pki = Pki::new();
    let port = serve(&pki);
    let proxy = RecordingProxy::start(Answer::Raw(
        b"HTTP/1.1 407 Proxy Authentication Required\r\n\r\n".to_vec(),
    ))
    .await;
    for scheme in ["wss", "https"] {
        let refused = through_with_basic(
            connection(
                format!("{scheme}://localhost:{port}/v1/opamp"),
                &pki,
                Some(pki.issue("agent")),
            ),
            &proxy,
            "fleet",
            "wrong",
        );
        let error = opamp_connect::client::connection::probe(&refused, report)
            .await
            .expect_err("refused by the proxy");
        assert!(
            error.contains("refused the credentials"),
            "{scheme}: {error}"
        );
        assert!(!error.contains("wrong"), "{scheme}: {error}");
    }
}

/// An OpAMP endpoint never legitimately redirects, so the client does not follow one.
/// Verifies: DEV-ten-crates-drivers-apart
#[tokio::test]
async fn a_redirect_is_not_followed() {
    let pki = Pki::new();
    let port = serve(&pki);
    let moved = connection(
        format!("https://localhost:{port}/moved"),
        &pki,
        Some(pki.issue("agent")),
    );
    let error = opamp_connect::client::connection::probe(&moved, report)
        .await
        .expect_err("a redirect is a failure");
    assert!(error.contains("307"), "{error}");
}

/// The one builder of a Client's HTTPS clients follows no redirect either: the answer to the
/// request is the redirect itself, whoever builds the client.
/// Verifies: DEV-ten-crates-drivers-apart
#[tokio::test]
async fn an_https_client_follows_no_redirect() {
    let pki = Pki::new();
    let port = serve(&pki);
    let client = ClientTls {
        ca_pem: Some(pki.ca_pem.clone().into_bytes()),
        identity: Some(pki.issue("agent")),
        exempt: false,
    }
    .https_client(Timeouts::Total(Duration::from_secs(10)))
    .expect("client");
    let response = client
        .post(format!("https://localhost:{port}/moved"))
        .send()
        .await
        .expect("an answer");
    assert_eq!(response.status(), StatusCode::TEMPORARY_REDIRECT);
}

/// One report, then the session ends the run.
#[derive(Default)]
struct Once {
    replies: usize,
}

impl Session for Once {
    fn connected(&mut self) -> Vec<AgentToServer> {
        report().into_iter().collect()
    }
    fn routine(&mut self) -> Vec<AgentToServer> {
        Vec::new()
    }
    fn owed(&mut self) -> Vec<AgentToServer> {
        Vec::new()
    }
    fn on_reply(&mut self, _: &ServerToAgent) -> Option<Duration> {
        self.replies += 1;
        None
    }
    async fn after_reply<S: ReportSink>(&mut self, _: &mut S) -> AfterReply {
        AfterReply::End
    }
    async fn changed(&mut self) {
        std::future::pending::<()>().await;
    }
    fn exchange_failed(&mut self) {}
    async fn stop(&mut self) {}
    fn goodbyes(&mut self) -> Vec<AgentToServer> {
        Vec::new()
    }
}

struct Never;

impl StopSignal for Never {
    fn requested(&mut self) -> impl std::future::Future<Output = ()> + Send {
        std::future::pending()
    }
}

/// What the tracing of one test writes, kept to be read back.
#[derive(Clone, Default)]
struct Written(Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for Written {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("log").extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A proxy that answers the `CONNECT` with a 407 fails the attempt: the driver logs that the
/// proxy demands credentials, and the next attempt waits the next backoff step, the first one
/// here, at least half a second (CLT-proxy-tunnel-in-fleet-transport §6).
/// Verifies: CLT-proxy-tunnel-in-fleet-transport
#[tokio::test]
async fn a_proxy_that_demands_credentials_fails_the_attempt_and_the_next_waits_a_step() {
    let written = Written::default();
    let log = written.clone();
    let _guard = tracing::subscriber::set_default(
        tracing_subscriber::fmt()
            .with_writer(move || log.clone())
            .with_ansi(false)
            .finish(),
    );
    let pki = Pki::new();
    let proxy = RecordingProxy::start(Answer::Raw(
        b"HTTP/1.1 407 Proxy Authentication Required\r\n\r\n".to_vec(),
    ))
    .await;
    let refused = through(
        connection("wss://fleet.example/v1/opamp".to_string(), &pki, None),
        &proxy,
    );
    let (mut once, mut never) = (Once::default(), Never);
    // timed: a deadline only a defect reaches
    tokio::time::timeout(Duration::from_secs(60), async {
        tokio::select! {
            () = proxy.until(2) => {}
            _ = opamp_connect::client::connection::run(&refused, &mut once, &mut never) => {
                panic!("the run ended")
            }
        }
    })
    .await
    .expect("two attempts within the deadline");
    assert_eq!(
        proxy.targets()[..2],
        ["fleet.example:443", "fleet.example:443"]
    );
    let arrivals = proxy.arrivals();
    let between = arrivals[1] - arrivals[0];
    assert!(
        between >= Duration::from_millis(500),
        "the next attempt waited the first step: {between:?}"
    );
    let text = String::from_utf8(written.0.lock().expect("log").clone()).expect("utf-8");
    let line = text
        .lines()
        .find(|line| line.contains("cannot connect"))
        .unwrap_or_else(|| panic!("no failed attempt in {text}"));
    assert!(line.contains("demands credentials"), "{line}");
}

/// `run` picks the transport by scheme and carries a session over it.
/// Verifies: DEV-ten-crates-drivers-apart
#[tokio::test]
async fn a_run_carries_the_session_over_the_transport_the_scheme_names() {
    let pki = Pki::new();
    let port = serve(&pki);
    for scheme in ["wss", "https"] {
        let described = connection(
            format!("{scheme}://localhost:{port}/v1/opamp"),
            &pki,
            Some(pki.issue("agent")),
        );
        let mut session = Once::default();
        let ended = tokio::time::timeout(
            Duration::from_secs(10),
            opamp_connect::client::connection::run(&described, &mut session, &mut Never),
        )
        .await
        .expect("within the bound")
        .expect("run");
        assert_eq!(ended, Ended::End, "{scheme}");
        assert!(
            session.replies >= 1,
            "{scheme}: no reply reached the session"
        );
    }
}

/// A server that speaks TLS 1.2 alone never completes the handshake with this client, on either
/// transport: the client offers TLS 1.3 and nothing older. The server holds every suite of ring,
/// those of TLS 1.2 among them, so the refusal is the client's.
/// Verifies: SEC-tls13-bounded-input-capped-waits, Q-3
#[tokio::test]
async fn a_tls12_only_server_fails_the_handshake() {
    fleet_tls::install_ring_provider();
    let pki = Pki::new();
    let identity = pki.issue("localhost");
    let tls12_capable = rustls::crypto::CryptoProvider {
        cipher_suites: rustls::crypto::ring::ALL_CIPHER_SUITES.to_vec(),
        ..fleet_tls::provider()
    };
    let tls = rustls::ServerConfig::builder_with_provider(Arc::new(tls12_capable))
        .with_protocol_versions(&[&rustls::version::TLS12])
        .expect("tls 1.2")
        .with_no_client_auth()
        .with_single_cert(
            fleet_tls::certificates(&identity.cert_pem).expect("cert"),
            fleet_tls::private_key(&identity.key_pem).expect("key"),
        )
        .expect("server config");
    let router = opamp_connect::server::router(Arc::new(Gate), Settings::new(4096));
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    tokio::spawn(
        Listener::new(listener, Handle::new())
            .with_tls(Arc::new(tls))
            .serve(router),
    );
    for scheme in ["wss", "https"] {
        let described = connection(
            format!("{scheme}://localhost:{port}/v1/opamp"),
            &pki,
            Some(pki.issue("agent")),
        );
        let error = opamp_connect::client::connection::probe(&described, report)
            .await
            .expect_err("a TLS 1.2 server was reached");
        assert!(error.starts_with("cannot reach"), "{scheme}: {error}");
    }
}

/// Answers every report with its own `instance_uid`, whatever its size, on a plain listener.
struct Mirror;

impl Handler for Mirror {
    type Connection = ();
    type Outbound = NoOutbound;

    fn on_connecting(&self, _: &RequestInfo<'_>) -> Result<((), Option<NoOutbound>), Rejection> {
        Ok(((), None))
    }

    async fn on_message(&self, _: &mut (), message: AgentToServer) -> Reply {
        Reply::Send(ServerToAgent {
            instance_uid: message.instance_uid,
            ..Default::default()
        })
    }

    fn on_outbound(&self, _: &mut (), item: std::convert::Infallible) -> Vec<ServerToAgent> {
        match item {}
    }
}

/// Both ends read into a buffer far smaller than the limit; a message many times that buffer, and
/// one just under the limit, still cross the Client's socket and the Server's endpoint whole, in
/// both directions, while one past the limit is still refused.
/// Verifies: SEC-tls13-bounded-input-capped-waits
#[tokio::test]
async fn a_websocket_message_larger_than_the_read_buffer_arrives_whole() {
    const LIMIT: usize = 1 << 20;
    let router = opamp_connect::server::router(Arc::new(Mirror), Settings::new(LIMIT));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move { axum::serve(listener, router).await });

    let mut socket = fleet_transport::client::ws::open(
        &format!("ws://{addr}/v1/opamp"),
        &HeaderMap::new(),
        None,
        LIMIT,
        // timed: the bound of the opening, which only a defect reaches.
        Duration::from_secs(10),
        None,
    )
    .await
    .expect("connect");
    // The framing header and the protobuf tags of the reply take a few bytes of the limit.
    for size in [64 * 1024, LIMIT - 64] {
        let uid: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
        let report = AgentToServer {
            instance_uid: uid.clone(),
            ..Default::default()
        };
        socket
            .send(Message::Binary(
                frame::encode_within(&report, LIMIT).expect("frame").into(),
            ))
            .await
            .expect("send");
        let reply = tokio::time::timeout(Duration::from_secs(10), socket.next())
            .await
            .expect("a reply in time")
            .expect("the socket is open")
            .expect("a message");
        let Message::Binary(data) = reply else {
            panic!("expected a binary message, got {reply:?}");
        };
        let reply: ServerToAgent = frame::decode(&data, LIMIT).expect("a framed ServerToAgent");
        assert_eq!(
            reply.instance_uid, uid,
            "{size} bytes did not come back whole"
        );
    }

    socket
        .send(Message::Binary(vec![0u8; LIMIT + 1].into()))
        .await
        .expect("send");
    let closed = tokio::time::timeout(Duration::from_secs(10), socket.next())
        .await
        .expect("a close in time");
    assert!(
        matches!(&closed, Some(Ok(Message::Close(Some(close)))) if close.code == CloseCode::Size),
        "{closed:?}"
    );
}

/// A classical CA and the two ML-DSA CAs of a fleet: a listener's identities of both kinds, and
/// a Client's trust with or without the ML-DSA anchor.
#[cfg_attr(not(feature = "post-quantum"), allow(dead_code))]
struct Fleet {
    classical: ClassicalCa,
    server_ml_dsa: MlDsaCa,
    client_ml_dsa: MlDsaCa,
}

#[cfg_attr(not(feature = "post-quantum"), allow(dead_code))]
impl Fleet {
    fn new() -> Self {
        Self {
            classical: ClassicalCa::new(),
            server_ml_dsa: MlDsaCa::new("server-ca-ml-dsa"),
            client_ml_dsa: MlDsaCa::new("client-ca-ml-dsa"),
        }
    }

    /// A listener with the classical chain, and the ML-DSA chain too when `ml_dsa`, that verifies
    /// client certificates of the classical and the ML-DSA client CA.
    fn listener(&self, ml_dsa: bool) -> u16 {
        let mut client_cas = self.classical.cert_pem.clone().into_bytes();
        client_cas.extend_from_slice(&self.client_ml_dsa.cert_pem);
        serve_tls(ServerTls {
            identity: self.classical.issue("localhost"),
            client_auth: ClientAuth::Optional { ca_pem: client_cas },
            ml_dsa_identity: ml_dsa.then(|| self.server_ml_dsa.issue("localhost", Role::Server)),
        })
    }

    /// A Client's trust: the classical CA, and the ML-DSA server CA beside it when `anchored`.
    fn trust(&self, anchored: bool, identity: Identity) -> ClientTls {
        let mut ca_pem = self.classical.cert_pem.clone().into_bytes();
        if anchored {
            ca_pem.extend_from_slice(&self.server_ml_dsa.cert_pem);
        }
        ClientTls {
            ca_pem: Some(ca_pem),
            identity: Some(identity),
            exempt: false,
        }
    }

    /// A classical client identity.
    fn host(&self) -> Identity {
        self.classical.issue("host")
    }
}

/// Probes `tls` against `port` on `wss://` and on `https://`, each transport's outcome.
async fn probe_both(port: u16, tls: &ClientTls) -> Vec<(&'static str, Result<(), String>)> {
    let mut outcomes = Vec::new();
    for scheme in ["wss", "https"] {
        let described = described(format!("{scheme}://localhost:{port}/v1/opamp"), tls.clone());
        outcomes.push((
            scheme,
            opamp_connect::client::connection::probe(&described, report).await,
        ));
    }
    outcomes
}

/// A Client with an ML-DSA anchor is shown the ML-DSA chain by a listener that serves both, on
/// either transport, though its file also holds the classical CA.
/// Verifies: SEC-agent-plane-ml-dsa-chains
#[cfg(feature = "post-quantum")]
#[tokio::test]
async fn a_client_with_an_ml_dsa_anchor_takes_the_ml_dsa_chain_on_both_transports() {
    let fleet = Fleet::new();
    let port = fleet.listener(true);
    let tls = fleet.trust(true, fleet.host());
    for (scheme, outcome) in probe_both(port, &tls).await {
        outcome.unwrap_or_else(|e| panic!("{scheme}: {e}"));
    }
    let ml_dsa_issuer = |leaf: &[u8]| {
        use x509_cert::der::Decode as _;
        let leaf = x509_cert::Certificate::from_der(leaf).expect("a certificate");
        leaf.tbs_certificate().issuer() == &fleet.server_ml_dsa.name
    };

    // `wss://`: the chain the rustls configuration of the WebSocket transport is shown.
    let config = tls.rustls_config().expect("a config").expect("built here");
    let leaf = tokio::task::spawn_blocking(move || {
        let name = rustls::pki_types::ServerName::try_from("localhost").expect("a name");
        let mut client = rustls::ClientConnection::new(config, name).expect("a client");
        let mut socket = std::net::TcpStream::connect(("127.0.0.1", port)).expect("connect");
        while client.is_handshaking() {
            client.complete_io(&mut socket).expect("the handshake");
        }
        client.peer_certificates().expect("a chain")[0].to_vec()
    })
    .await
    .expect("the handshake ran");
    assert!(ml_dsa_issuer(&leaf), "wss: the classical chain was shown");

    // `https://`: the chain the HTTPS client is shown.
    let client = tls
        .apply(reqwest::Client::builder().tls_info(true).resolve(
            "localhost",
            std::net::SocketAddr::from(([127, 0, 0, 1], port)),
        ))
        .expect("the trust")
        .build()
        .expect("a client");
    let response = client
        .get(format!("https://localhost:{port}/v1/opamp"))
        .send()
        .await
        .expect("an answer");
    let leaf = response
        .extensions()
        .get::<reqwest::tls::TlsInfo>()
        .and_then(reqwest::tls::TlsInfo::peer_certificate)
        .expect("the server's leaf")
        .to_vec();
    assert!(ml_dsa_issuer(&leaf), "https: the classical chain was shown");
}

/// Through a proxy, the ML-DSA anchor rule decides the TLS as on a direct connection: a Client
/// with the anchor takes the ML-DSA chain of a listener that serves both, and refuses one that
/// serves the classical chain alone (CLT-proxy-tunnel-in-fleet-transport §5).
/// Verifies: CLT-proxy-tunnel-in-fleet-transport, SEC-agent-plane-ml-dsa-chains
#[cfg(feature = "post-quantum")]
#[tokio::test]
async fn through_the_proxy_the_ml_dsa_anchor_rule_decides_as_on_a_direct_connection() {
    let fleet = Fleet::new();
    let proxy = RecordingProxy::start(Answer::Tunnel).await;
    let tls = fleet.trust(true, fleet.host());
    let both = fleet.listener(true);
    let classical = fleet.listener(false);
    let probe = |port: u16| {
        let described = through(
            described(format!("wss://localhost:{port}/v1/opamp"), tls.clone()),
            &proxy,
        );
        async move { opamp_connect::client::connection::probe(&described, report).await }
    };
    probe(both)
        .await
        .expect("the ML-DSA chain is taken through the proxy");
    let error = probe(classical)
        .await
        .expect_err("the classical chain was accepted through the proxy");
    assert!(error.starts_with("cannot reach"), "{error}");
    assert_eq!(
        proxy.targets(),
        [
            format!("localhost:{both}"),
            format!("localhost:{classical}")
        ]
    );
}

/// A Client with an ML-DSA anchor refuses a listener that serves the classical chain alone, on
/// either transport, though its file also holds the classical CA that issued that chain. It
/// offers `0x0905` alone, which a classical key cannot sign, so the handshake ends in an alert.
/// Verifies: SEC-agent-plane-ml-dsa-chains
#[cfg(feature = "post-quantum")]
#[tokio::test]
async fn a_client_with_an_ml_dsa_anchor_refuses_the_classical_chain_on_both_transports() {
    let fleet = Fleet::new();
    let port = fleet.listener(false);
    let tls = fleet.trust(true, fleet.host());
    for (scheme, outcome) in probe_both(port, &tls).await {
        let error = outcome.expect_err("the classical chain was accepted");
        assert!(error.starts_with("cannot reach"), "{scheme}: {error}");
    }
    // The cause, over the address the listener is bound to: `localhost` may resolve to `::1`
    // first, as on macOS, and a refused first address would then be the error reported. The
    // configuration of `wss://` reads the alert itself; reqwest keeps it in its chain of sources.
    let config = tls.rustls_config().expect("a config").expect("built here");
    let error = tokio::task::spawn_blocking(move || {
        let name = rustls::pki_types::ServerName::try_from("localhost").expect("a name");
        let mut client = rustls::ClientConnection::new(config, name).expect("a client");
        let mut socket = std::net::TcpStream::connect(("127.0.0.1", port)).expect("connect");
        loop {
            if let Err(error) = client.complete_io(&mut socket) {
                return error.to_string();
            }
            assert!(client.is_handshaking(), "the classical chain was accepted");
        }
    })
    .await
    .expect("the handshake ran");
    assert!(error.contains("HandshakeFailure"), "wss: {error}");
    let client = tls
        .apply(reqwest::Client::builder().resolve(
            "localhost",
            std::net::SocketAddr::from(([127, 0, 0, 1], port)),
        ))
        .expect("the trust")
        .build()
        .expect("a client");
    let error = client
        .get(format!("https://localhost:{port}/v1/opamp"))
        .send()
        .await
        .expect_err("refused");
    let mut causes = error.to_string();
    let mut source = std::error::Error::source(&error);
    while let Some(cause) = source {
        causes.push_str(&format!(": {cause}"));
        source = cause.source();
    }
    assert!(causes.contains("HandshakeFailure"), "https: {causes}");
}

/// The exempt form of the same trust offers and accepts the classical chain: the form of the
/// Client's own telemetry and of a third-party mirror.
/// Verifies: SEC-agent-plane-ml-dsa-chains
#[cfg(feature = "post-quantum")]
#[tokio::test]
async fn the_exempt_form_of_an_ml_dsa_anchor_accepts_the_classical_chain() {
    let fleet = Fleet::new();
    let port = fleet.listener(false);
    let exempt = ClientTls {
        exempt: true,
        ..fleet.trust(true, fleet.host())
    };
    for (scheme, outcome) in probe_both(port, &exempt).await {
        outcome.unwrap_or_else(|e| panic!("{scheme}: {e}"));
    }
}

/// A Client with an ML-DSA anchor and an ML-DSA identity presents that identity to a listener
/// whose client CAs include the ML-DSA one.
/// Verifies: SEC-agent-plane-ml-dsa-chains
#[cfg(feature = "post-quantum")]
#[tokio::test]
async fn a_client_with_an_ml_dsa_identity_presents_it_on_both_transports() {
    let fleet = Fleet::new();
    // The listener verifies client certificates of the ML-DSA client CA alone, so only the
    // ML-DSA identity passes the gate, which asks for a certificate.
    let port = serve_tls(ServerTls {
        identity: fleet.classical.issue("localhost"),
        client_auth: ClientAuth::Optional {
            ca_pem: fleet.client_ml_dsa.cert_pem.clone(),
        },
        ml_dsa_identity: Some(fleet.server_ml_dsa.issue("localhost", Role::Server)),
    });
    let identity = fleet.client_ml_dsa.issue("host-ml-dsa", Role::Client);
    for (scheme, outcome) in probe_both(port, &fleet.trust(true, identity)).await {
        outcome.unwrap_or_else(|e| panic!("{scheme}: {e}"));
    }
}

/// A Client whose trust holds the classical CA alone connects to a listener with both chains
/// over the classical one, as before ML-DSA: the ML-DSA chain would not verify against its file.
/// Verifies: SEC-agent-plane-ml-dsa-chains
#[cfg(feature = "post-quantum")]
#[tokio::test]
async fn a_client_without_an_ml_dsa_anchor_connects_over_the_classical_chain() {
    let fleet = Fleet::new();
    let port = fleet.listener(true);
    for (scheme, outcome) in probe_both(port, &fleet.trust(false, fleet.host())).await {
        outcome.unwrap_or_else(|e| panic!("{scheme}: {e}"));
    }
}

/// The ClientHello of a Client with an ML-DSA anchor names every ML-DSA CA of its file and not
/// the classical one, and offers `0x0905` alone; its exempt form names none and offers the
/// classical schemes.
/// Verifies: SEC-agent-plane-ml-dsa-chains
#[cfg(feature = "post-quantum")]
#[test]
fn a_client_with_ml_dsa_anchors_names_them_and_offers_0x0905_alone() {
    let fleet = Fleet::new();
    let second = MlDsaCa::new("second-server-ca-ml-dsa");
    let mut tls = fleet.trust(true, fleet.host());
    tls.ca_pem
        .as_mut()
        .expect("a file")
        .extend_from_slice(&second.cert_pem);
    let subjects = |pem: &[u8]| {
        fleet_tls::root_store(pem)
            .expect("a CA")
            .subjects()
            .iter()
            .map(|name| name.as_ref().to_vec())
            .collect::<Vec<_>>()
    };
    let mut named = subjects(&fleet.server_ml_dsa.cert_pem);
    named.extend(subjects(&second.cert_pem));

    let (authorities, schemes) = client_hello(&tls);
    assert_eq!(authorities, Some(named));
    assert_eq!(schemes, [rustls::SignatureScheme::ML_DSA_65]);

    let (authorities, schemes) = client_hello(&ClientTls {
        exempt: true,
        ..tls
    });
    assert_eq!(authorities, None);
    assert!(
        schemes.contains(&rustls::SignatureScheme::ECDSA_NISTP256_SHA256),
        "{schemes:?}"
    );
}

/// The `certificate_authorities`, each name's DER, and the `signature_algorithms` of the
/// ClientHello `tls` sends.
#[cfg(feature = "post-quantum")]
fn client_hello(tls: &ClientTls) -> (Option<Vec<Vec<u8>>>, Vec<rustls::SignatureScheme>) {
    let config = tls.rustls_config().expect("a config").expect("built here");
    let mut client = rustls::ClientConnection::new(
        config,
        rustls::pki_types::ServerName::try_from("localhost").expect("a name"),
    )
    .expect("a client");
    let mut hello = Vec::new();
    client.write_tls(&mut hello).expect("the ClientHello");
    let mut acceptor = rustls::server::Acceptor::default();
    acceptor.read_tls(&mut hello.as_slice()).expect("read");
    let accepted = acceptor
        .accept()
        .map_err(|(e, _)| e)
        .expect("a ClientHello")
        .expect("whole");
    let hello = accepted.client_hello();
    (
        hello
            .certificate_authorities()
            .map(|names| names.iter().map(|name| name.as_ref().to_vec()).collect()),
        hello.signature_schemes().to_vec(),
    )
}

/// A build without the feature trusts an ML-DSA anchor beside the classical CA as a file of CAs,
/// and connects over the classical chain on either transport.
/// Verifies: SEC-agent-plane-ml-dsa-chains
#[cfg(not(feature = "post-quantum"))]
#[tokio::test]
async fn without_the_feature_an_ml_dsa_anchor_leaves_the_classical_chain() {
    let fleet = Fleet::new();
    let port = fleet.listener(false);
    for (scheme, outcome) in probe_both(port, &fleet.trust(true, fleet.host())).await {
        outcome.unwrap_or_else(|e| panic!("{scheme}: {e}"));
    }
}
