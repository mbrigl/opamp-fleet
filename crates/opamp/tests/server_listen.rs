//! The listener an OpAMP endpoint is served on (DEV-six-crates-tokio-axum-socket2): the bound on connection setup, the
//! client-certificate rules, and what the handshake carries into a request.

use std::net::SocketAddr;
use std::time::Duration;

use axum::extract::ConnectInfo;
use axum::routing::get;
use axum::{Extension, Router};
use opamp::server::listen::{ClientAuth, Handle, Listener, PeerCertificate, ServerTls};
use opamp::tls::Identity;
use rcgen::{CertificateParams, IsCa, Issuer, KeyPair};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// A throwaway CA that issues the server's and the clients' certificates.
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

/// Answers with what the listener put into the request.
fn router() -> Router {
    Router::new().route(
        "/",
        get(
            |Extension(peer): Extension<PeerCertificate>,
             ConnectInfo(addr): ConnectInfo<SocketAddr>| async move {
                format!("certificate={} peer={}", peer.present(), addr.ip())
            },
        ),
    )
}

fn spawn(listener: Listener) {
    tokio::spawn(async move { listener.serve(router()).await.expect("serve") });
}

/// Waits, within seconds, until `handle`'s listener holds exactly `count` connections open.
async fn open_connections(handle: &Handle, count: usize) {
    tokio::time::timeout(Duration::from_secs(10), async {
        while handle.connection_count() != count {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("the listener never held {count} connections"));
}

fn bind() -> (std::net::TcpListener, u16) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    (listener, port)
}

/// A TLS listener on an ephemeral port, with `client_auth`, and the port it is on.
fn spawn_tls(pki: &Pki, client_auth: ClientAuth) -> u16 {
    opamp::tls::install_ring_provider();
    let tls = ServerTls {
        ml_dsa_identity: None,
        identity: pki.issue("localhost"),
        client_auth,
    }
    .rustls_config()
    .expect("server config");
    let (listener, port) = bind();
    spawn(Listener::new(listener, Handle::new()).with_tls(tls));
    port
}

fn client(pki: &Pki, identity: Option<&Identity>) -> reqwest::Client {
    opamp::tls::install_ring_provider();
    let mut builder = reqwest::Client::builder()
        .use_rustls_tls()
        .tls_certs_only([reqwest::Certificate::from_pem(pki.ca_pem.as_bytes()).expect("ca")]);
    if let Some(identity) = identity {
        let mut pem = identity.key_pem.clone();
        pem.extend_from_slice(&identity.cert_pem);
        builder = builder.identity(reqwest::Identity::from_pem(&pem).expect("identity"));
    }
    builder.build().expect("client")
}

async fn get_text(client: &reqwest::Client, port: u16) -> reqwest::Result<String> {
    client
        .get(format!("https://localhost:{port}/"))
        .send()
        .await?
        .error_for_status()?
        .text()
        .await
}

/// A peer that sends a request line and then falls silent is hung up on, rather than holding the
/// connection for as long as it likes.
/// Verifies: DEV-six-crates-tokio-axum-socket2, SEC-tls13-bounded-input-capped-waits
#[tokio::test]
async fn a_connection_that_never_finishes_its_headers_is_hung_up_on() {
    let bound = Duration::from_secs(1);
    let (listener, port) = bind();
    spawn(Listener::new(listener, Handle::new()).with_header_read_timeout(bound));

    let mut socket = TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("connect");
    socket
        .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\n")
        .await
        .expect("write a partial request");
    let mut buffer = Vec::new();
    let closed = tokio::time::timeout(bound * 8, socket.read_to_end(&mut buffer)).await;
    assert!(closed.is_ok(), "the listener left a silent connection open");
}

/// A peer that connects and sends nothing at all is hung up on, and its place under the cap is
/// freed: with a cap of one, a request after it is served. hyper's reading of the first bytes,
/// which tells HTTP/1 from HTTP/2, has no timer of its own, and the header-read bound starts only
/// after it.
/// Verifies: SEC-tls13-bounded-input-capped-waits, Q-2
#[tokio::test]
async fn a_peer_silent_before_its_first_request_is_hung_up_on() {
    opamp::tls::install_ring_provider();
    // timed: the bound is what the test decides; the wait below gives it eight times over.
    let bound = Duration::from_secs(1);
    let (listener, port) = bind();
    let handle = Handle::new();
    spawn(
        Listener::new(listener, handle.clone())
            .with_header_read_timeout(bound)
            .with_max_connections(1),
    );

    let mut socket = TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("connect");
    // The listener counts a connection from its accept, so a completed connect was counted; the
    // count is not read while the bound runs, which a loaded host could outlast.
    let mut buffer = Vec::new();
    let closed = tokio::time::timeout(bound * 8, socket.read_to_end(&mut buffer)).await;
    assert!(closed.is_ok(), "the listener left a silent connection open");
    open_connections(&handle, 0).await;
    let text = reqwest::get(format!("http://127.0.0.1:{port}/"))
        .await
        .expect("the place under the cap is free again")
        .text()
        .await
        .expect("text");
    assert_eq!(text, "certificate=false peer=127.0.0.1");
}

/// The same holds after a completed TLS handshake: a peer that then sends nothing is hung up on,
/// and the listener holds no connection after it.
/// Verifies: SEC-tls13-bounded-input-capped-waits
#[tokio::test]
async fn a_peer_silent_after_the_tls_handshake_is_hung_up_on() {
    use rustls::pki_types::pem::PemObject as _;
    use rustls::pki_types::{CertificateDer, ServerName};

    // timed: the bound is what the test decides; the wait below gives it eight times over.
    let bound = Duration::from_secs(1);
    let pki = Pki::new();
    opamp::tls::install_ring_provider();
    let tls = ServerTls {
        ml_dsa_identity: None,
        identity: pki.issue("localhost"),
        client_auth: ClientAuth::None,
    }
    .rustls_config()
    .expect("server config");
    let (listener, port) = bind();
    let handle = Handle::new();
    spawn(
        Listener::new(listener, handle.clone())
            .with_tls(tls)
            .with_header_read_timeout(bound),
    );

    let ca = CertificateDer::from_pem_slice(pki.ca_pem.as_bytes()).expect("ca");
    let client = tokio::task::spawn_blocking(move || {
        use std::io::Read as _;
        let mut roots = rustls::RootCertStore::empty();
        roots.add(ca).expect("root");
        let config = rustls::ClientConfig::builder()
            .with_root_certificates(roots)
            .with_no_client_auth();
        let name = ServerName::try_from("localhost").expect("name");
        let mut tls =
            rustls::ClientConnection::new(std::sync::Arc::new(config), name).expect("client");
        let mut socket = std::net::TcpStream::connect(("127.0.0.1", port)).expect("connect");
        socket
            .set_read_timeout(Some(bound * 8))
            .expect("read timeout");
        while tls.is_handshaking() {
            tls.complete_io(&mut socket).expect("handshake");
        }
        // Silent from here on: the listener has to end the connection, not the peer.
        let mut stream = rustls::Stream::new(&mut tls, &mut socket);
        let mut buffer = [0_u8; 64];
        match stream.read(&mut buffer) {
            Ok(0) => true,
            Err(e) => !matches!(
                e.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
            ),
            Ok(_) => false,
        }
    });
    // Counted from its accept, before the handshake; the count is read once the cut is seen.
    let closed = client.await.expect("the client");
    assert!(closed, "the listener left a silent TLS connection open");
    open_connections(&handle, 0).await;
}

/// A WebSocket session keeps the place of the cap its connection took for as long as it lives: at
/// a cap of one, the next peer is closed on accept while the session is open, and is served once
/// the session has ended.
/// Verifies: SEC-tls13-bounded-input-capped-waits, Q-2
#[tokio::test]
async fn a_websocket_session_holds_its_place_of_the_cap() {
    let (listener, port) = bind();
    let router = opamp::server::router(
        std::sync::Arc::new(Silent),
        opamp::server::Settings::new(1 << 20),
    );
    let listener = Listener::new(listener, Handle::new()).with_max_connections(1);
    tokio::spawn(async move { listener.serve(router).await.expect("serve") });

    let mut session = websocket(port).await;
    // The session loop runs once it answers a ping: the upgrade is done, and the connection's
    // place has passed from the HTTP connection to the session.
    // A masked Ping: its payload `ping` is sent XOR the masking key, as a client must send it.
    let key = [1u8, 2, 3, 4];
    let mut ping = vec![0x89, 0x80 | 4];
    ping.extend_from_slice(&key);
    ping.extend(b"ping".iter().zip(key).map(|(byte, mask)| byte ^ mask));
    session.write_all(&ping).await.expect("ping");
    let mut pong = [0u8; 6];
    tokio::time::timeout(Duration::from_secs(5), session.read_exact(&mut pong))
        .await
        .expect("no pong in time")
        .expect("pong");
    assert_eq!(&pong[..2], &[0x8A, 4], "no pong");
    assert_eq!(&pong[2..], b"ping", "not this ping's pong");
    let mut next = TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("connect");
    let mut buffer = Vec::new();
    let closed = tokio::time::timeout(Duration::from_secs(5), next.read_to_end(&mut buffer)).await;
    assert!(
        closed.is_ok(),
        "a peer past the cap was held while a session filled it"
    );

    drop(session);
    let served = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if upgrades(port).await {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    assert!(
        served.is_ok(),
        "the ended session kept its place of the cap"
    );
}

/// Whether a raw connection to the OpAMP endpoint is upgraded to a WebSocket.
async fn upgrades(port: u16) -> bool {
    let Ok(mut socket) = TcpStream::connect(("127.0.0.1", port)).await else {
        return false;
    };
    let request = b"GET /v1/opamp HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\n\
                    Connection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
                    Sec-WebSocket-Version: 13\r\n\r\n";
    if socket.write_all(request).await.is_err() {
        return false;
    }
    let mut buffer = vec![0u8; 1024];
    match socket.read(&mut buffer).await {
        Ok(read) => buffer[..read].starts_with(b"HTTP/1.1 101"),
        Err(_) => false,
    }
}

/// An HTTP/2 peer is told it may have 100 streams open at once: the listener's own SETTINGS frame
/// carries `SETTINGS_MAX_CONCURRENT_STREAMS` (RFC 9113, section 6.5.2) at that value. The frames
/// are written by hand, since the workspace has no HTTP/2 client.
/// Verifies: SEC-tls13-bounded-input-capped-waits, Q-2
#[tokio::test]
async fn an_http2_peer_is_offered_a_hundred_streams_at_most() {
    const SETTINGS: u8 = 0x4;
    const ACK: u8 = 0x1;
    const MAX_CONCURRENT_STREAMS: u16 = 0x3;

    let (listener, port) = bind();
    spawn(Listener::new(listener, Handle::new()));
    let mut socket = TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("connect");
    socket
        .write_all(b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n")
        .await
        .expect("preface");
    // The client's own SETTINGS frame, empty: a length of 0, its type, no flags, stream 0.
    socket
        .write_all(&[0, 0, 0, SETTINGS, 0, 0, 0, 0, 0])
        .await
        .expect("settings");
    let offered = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let mut header = [0u8; 9];
            socket.read_exact(&mut header).await.expect("frame header");
            let length =
                usize::from(header[0]) << 16 | usize::from(header[1]) << 8 | usize::from(header[2]);
            let mut payload = vec![0u8; length];
            socket
                .read_exact(&mut payload)
                .await
                .expect("frame payload");
            if header[3] != SETTINGS || header[4] & ACK != 0 {
                continue;
            }
            break payload.as_chunks::<6>().0.iter().find_map(|setting| {
                (u16::from_be_bytes([setting[0], setting[1]]) == MAX_CONCURRENT_STREAMS)
                    .then(|| u32::from_be_bytes([setting[2], setting[3], setting[4], setting[5]]))
            });
        }
    })
    .await
    .expect("the listener sent no SETTINGS frame");
    assert_eq!(offered, Some(100));
    assert_eq!(
        offered,
        Some(opamp::server::listen::H2_MAX_CONCURRENT_STREAMS)
    );
}

/// A plain listener puts the peer's address into the request, and no certificate.
#[tokio::test]
async fn a_plain_listener_carries_the_peer_and_no_certificate() {
    opamp::tls::install_ring_provider();
    let (listener, port) = bind();
    spawn(Listener::new(listener, Handle::new()));
    let text = reqwest::get(format!("http://127.0.0.1:{port}/"))
        .await
        .expect("get")
        .text()
        .await
        .expect("text");
    assert_eq!(text, "certificate=false peer=127.0.0.1");
}

/// With an optional client certificate the handshake succeeds either way, and the request says
/// whether a verified certificate came with it — so the application can require one per route.
/// Verifies: DEV-six-crates-tokio-axum-socket2
#[tokio::test]
async fn an_optional_client_certificate_is_carried_into_the_request() {
    let pki = Pki::new();
    let port = spawn_tls(
        &pki,
        ClientAuth::Optional {
            ca_pem: pki.ca_pem.clone().into_bytes(),
        },
    );
    let with = get_text(&client(&pki, Some(&pki.issue("agent"))), port)
        .await
        .expect("with a certificate");
    assert_eq!(with, "certificate=true peer=127.0.0.1");
    let without = get_text(&client(&pki, None), port)
        .await
        .expect("without a certificate");
    assert_eq!(without, "certificate=false peer=127.0.0.1");
}

/// With a required client certificate, a peer without one never gets past the handshake, and one
/// from another CA neither.
/// Verifies: DEV-six-crates-tokio-axum-socket2
#[tokio::test]
async fn a_required_client_certificate_refuses_the_handshake_without_one() {
    let pki = Pki::new();
    let port = spawn_tls(
        &pki,
        ClientAuth::Required {
            ca_pem: pki.ca_pem.clone().into_bytes(),
        },
    );
    assert!(get_text(&client(&pki, None), port).await.is_err());
    let stranger = Pki::new().issue("agent");
    assert!(get_text(&client(&pki, Some(&stranger)), port)
        .await
        .is_err());
    let with = get_text(&client(&pki, Some(&pki.issue("agent"))), port)
        .await
        .expect("with a certificate");
    assert_eq!(with, "certificate=true peer=127.0.0.1");
}

/// Material that cannot be used is refused before anything listens, naming the part.
#[test]
fn unusable_material_names_the_part() {
    let pki = Pki::new();
    let mut identity = pki.issue("localhost");
    identity.key_pem = b"no key here".to_vec().into();
    let error = ServerTls {
        ml_dsa_identity: None,
        identity,
        client_auth: ClientAuth::None,
    }
    .rustls_config()
    .expect_err("no key");
    assert!(error.starts_with("the TLS key:"), "{error}");
}

/// A build without `post-quantum` refuses an ML-DSA identity before anything listens, naming the
/// feature it needs (SEC-agent-plane-ml-dsa-chains §3).
/// Verifies: SEC-agent-plane-ml-dsa-chains
#[cfg(not(feature = "post-quantum"))]
#[test]
fn an_ml_dsa_identity_without_the_feature_names_the_feature() {
    let pki = Pki::new();
    let error = ServerTls {
        identity: pki.issue("localhost"),
        client_auth: ClientAuth::None,
        ml_dsa_identity: Some(pki.issue("localhost")),
    }
    .rustls_config()
    .expect_err("no ML-DSA without the feature");
    assert!(error.contains("`post-quantum`"), "{error}");
}

/// A client that offers TLS 1.2 alone never completes the handshake: the listener speaks TLS 1.3
/// and nothing older. The client is built from the full ring provider, which still has its TLS 1.2
/// suites, so the refusal is the listener's.
/// Verifies: DEV-six-crates-tokio-axum-socket2, SEC-tls13-bounded-input-capped-waits, CLT-modes-and-gateway, Q-3
#[tokio::test]
async fn a_client_offering_only_tls_1_2_is_refused() {
    let pki = Pki::new();
    let port = spawn_tls(&pki, ClientAuth::None);
    let mut roots = rustls::RootCertStore::empty();
    for cert in opamp::tls::certificates(pki.ca_pem.as_bytes()).expect("ca") {
        roots.add(cert).expect("anchor");
    }
    let old = rustls::ClientConfig::builder_with_provider(std::sync::Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_protocol_versions(&[&rustls::version::TLS12])
    .expect("tls 1.2")
    .with_root_certificates(roots)
    .with_no_client_auth();
    let connected = tokio_tungstenite::connect_async_tls_with_config(
        format!("wss://localhost:{port}/"),
        None,
        false,
        Some(tokio_tungstenite::Connector::Rustls(std::sync::Arc::new(
            old,
        ))),
    )
    .await;
    let error = connected
        .expect_err("a TLS 1.2 client was accepted")
        .to_string();
    assert!(
        error.contains("version") || error.contains("Version") || error.contains("alert"),
        "{error}"
    );
}

/// A listener at its cap closes the next connection on accept, keeps the ones it holds, and takes
/// a new one once a held one has gone.
/// Verifies: SEC-tls13-bounded-input-capped-waits, Q-2
#[tokio::test]
async fn connections_past_the_cap_are_refused_while_established_ones_keep_working() {
    opamp::tls::install_ring_provider();
    let (listener, port) = bind();
    let handle = Handle::new();
    spawn(Listener::new(listener, handle.clone()).with_max_connections(2));

    let first = TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("first");
    let second = TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("second");
    // The listener has accepted both before the third arrives.
    open_connections(&handle, 2).await;

    let mut third = TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("third");
    let mut buffer = Vec::new();
    let closed = tokio::time::timeout(Duration::from_secs(5), third.read_to_end(&mut buffer)).await;
    assert!(closed.is_ok(), "a connection past the cap was held open");

    // A held connection still answers.
    let mut held = first;
    held.write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .await
        .expect("request");
    let mut answer = Vec::new();
    held.read_to_end(&mut answer).await.expect("answer");
    assert!(
        answer.starts_with(b"HTTP/1.1 200"),
        "{}",
        String::from_utf8_lossy(&answer)
    );
    drop(second);
    open_connections(&handle, 0).await;

    // Both slots are free again, so a new peer is served.
    let text = reqwest::get(format!("http://127.0.0.1:{port}/"))
        .await
        .expect("a freed slot serves")
        .text()
        .await
        .expect("text");
    assert_eq!(text, "certificate=false peer=127.0.0.1");
}

/// Past its rate of new connections a listener answers `503` with a `Retry-After` from 1 to 30
/// seconds and closes the connection: of 30 new connections at a rate of 2, the burst is served
/// and the rest are told when to come back. The exact count is the bucket's own unit test; this
/// one is small enough to fit any listen queue.
/// Verifies: SEC-tls13-bounded-input-capped-waits
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn new_connections_past_the_rate_are_answered_503_with_a_spread_retry_after() {
    let (listener, port) = bind();
    // A rate of two: the thirty connections would have to spread over some fourteen seconds to
    // find the bucket refilled, which only a defect does, not a loaded host.
    spawn(Listener::new(listener, Handle::new()).with_max_new_connections_per_sec(2));
    let attempts = (0..30).map(|_| async move {
        let mut stream = TcpStream::connect(("127.0.0.1", port))
            .await
            .expect("connect");
        stream
            .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n")
            .await
            .expect("request");
        let mut answer = Vec::new();
        // A connection that is served stays open for another request; the first answer is enough.
        let _ = tokio::time::timeout(Duration::from_secs(2), stream.read_to_end(&mut answer)).await;
        String::from_utf8_lossy(&answer).to_string()
    });
    let started = std::time::Instant::now();
    let answers = futures_util::future::join_all(attempts).await;
    let elapsed = started.elapsed();
    let served = answers
        .iter()
        .filter(|a| a.starts_with("HTTP/1.1 200"))
        .count();
    let refused: Vec<&String> = answers
        .iter()
        .filter(|a| a.starts_with("HTTP/1.1 503"))
        .collect();
    assert_eq!(served + refused.len(), 30, "{answers:?}");
    assert!(served >= 2, "{served} served in {elapsed:?}");
    assert!(!refused.is_empty(), "{served} served in {elapsed:?}");
    for answer in refused {
        let lower = answer.to_ascii_lowercase();
        let after: u64 = lower
            .lines()
            .find_map(|line| line.strip_prefix("retry-after: "))
            .unwrap_or_else(|| panic!("no Retry-After: {answer}"))
            .trim()
            .parse()
            .expect("whole seconds");
        assert!((1..=30).contains(&after), "{after}");
        assert!(lower.contains("connection: close"), "{answer}");
    }
}

/// Over TLS, a connection past the rate completes its handshake and is answered `503` with a
/// `Retry-After`, over HTTP/1.1 alone, so its connection closes after the answer; one within the
/// rate is offered HTTP/2 as before.
/// Verifies: SEC-tls13-bounded-input-capped-waits
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tls_connection_past_the_rate_is_answered_503_over_http_1_1() {
    use std::io::{Read as _, Write as _};
    let pki = Pki::new();
    opamp::tls::install_ring_provider();
    let tls = ServerTls {
        ml_dsa_identity: None,
        identity: pki.issue("localhost"),
        client_auth: ClientAuth::None,
    }
    .rustls_config()
    .expect("server config");
    let (listener, port) = bind();
    spawn(
        Listener::new(listener, Handle::new())
            .with_tls(tls)
            .with_max_new_connections_per_sec(1),
    );
    let ca = pki.ca_pem.clone();
    let connect = move || {
        let mut config = opamp::tls::client_builder()
            .with_root_certificates(opamp::tls::root_store(ca.as_bytes()).expect("roots"))
            .with_no_client_auth();
        config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
        let mut tls = rustls::ClientConnection::new(
            std::sync::Arc::new(config),
            "localhost".try_into().expect("name"),
        )
        .expect("client");
        let mut tcp = std::net::TcpStream::connect(("127.0.0.1", port)).expect("connect");
        while tls.is_handshaking() {
            tls.complete_io(&mut tcp).expect("handshake");
        }
        let alpn = tls.alpn_protocol().map(<[u8]>::to_vec);
        let mut stream = rustls::Stream::new(&mut tls, &mut tcp);
        let mut answer = Vec::new();
        if alpn.as_deref() == Some(b"http/1.1".as_slice()) {
            stream
                .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n")
                .expect("request");
            let _ = stream.read_to_end(&mut answer);
        }
        (alpn, String::from_utf8_lossy(&answer).to_string())
    };
    let (first, second) = tokio::task::spawn_blocking(move || (connect(), connect()))
        .await
        .expect("the client's thread");
    assert_eq!(
        first.0.as_deref(),
        Some(b"h2".as_slice()),
        "within the rate"
    );
    assert_eq!(
        second.0.as_deref(),
        Some(b"http/1.1".as_slice()),
        "past the rate"
    );
    assert!(second.1.starts_with("HTTP/1.1 503"), "{}", second.1);
    assert!(
        second.1.to_ascii_lowercase().contains("retry-after: "),
        "{}",
        second.1
    );
}

/// Over TLS, a connection past the rate that sends the HTTP/2 preface anyway, though ALPN chose
/// HTTP/1.1, gets no answer and is closed: it is not served HTTP/2 on a connection that never
/// closes (SEC-tls13-bounded-input-capped-waits §4).
/// Verifies: SEC-tls13-bounded-input-capped-waits
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tls_connection_past_the_rate_that_sends_the_http2_preface_is_closed() {
    use std::io::{Read as _, Write as _};
    let pki = Pki::new();
    opamp::tls::install_ring_provider();
    let tls = ServerTls {
        ml_dsa_identity: None,
        identity: pki.issue("localhost"),
        client_auth: ClientAuth::None,
    }
    .rustls_config()
    .expect("server config");
    let (listener, port) = bind();
    spawn(
        Listener::new(listener, Handle::new())
            .with_tls(tls)
            .with_max_new_connections_per_sec(1),
    );
    let ca = pki.ca_pem.clone();
    let connect = move |preface: bool| {
        let mut config = opamp::tls::client_builder()
            .with_root_certificates(opamp::tls::root_store(ca.as_bytes()).expect("roots"))
            .with_no_client_auth();
        config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
        let mut tls = rustls::ClientConnection::new(
            std::sync::Arc::new(config),
            "localhost".try_into().expect("name"),
        )
        .expect("client");
        let mut tcp = std::net::TcpStream::connect(("127.0.0.1", port)).expect("connect");
        while tls.is_handshaking() {
            tls.complete_io(&mut tcp).expect("handshake");
        }
        let alpn = tls.alpn_protocol().map(<[u8]>::to_vec);
        if !preface {
            return (alpn, None);
        }
        tcp.set_read_timeout(Some(Duration::from_secs(5)))
            .expect("read timeout");
        let mut stream = rustls::Stream::new(&mut tls, &mut tcp);
        // The preface, then an empty SETTINGS frame, as an HTTP/2 client opens.
        stream
            .write_all(b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n\0\0\0\x04\0\0\0\0\0")
            .expect("the preface");
        let mut answer = Vec::new();
        let read = stream.read_to_end(&mut answer);
        (alpn, Some((read.map_err(|e| e.kind()), answer)))
    };
    let (first, second) = tokio::task::spawn_blocking(move || (connect(false), connect(true)))
        .await
        .expect("the client's thread");
    assert_eq!(
        first.0.as_deref(),
        Some(b"h2".as_slice()),
        "within the rate"
    );
    assert_eq!(
        second.0.as_deref(),
        Some(b"http/1.1".as_slice()),
        "past the rate"
    );
    let (read, answer) = second.1.expect("the preface was sent");
    assert!(
        answer.is_empty(),
        "the listener answered the HTTP/2 preface: {answer:?}"
    );
    // A close without TLS's close_notify reads as an unexpected end; a timeout means it stayed
    // open.
    assert!(
        matches!(read, Ok(_) | Err(std::io::ErrorKind::UnexpectedEof)),
        "the connection stayed open: {read:?}"
    );
}

/// A plain connection past the rate that sends the HTTP/2 preface of prior knowledge gets no
/// answer and is closed, as one over TLS (SEC-tls13-bounded-input-capped-waits §4).
/// Verifies: SEC-tls13-bounded-input-capped-waits
#[tokio::test]
async fn a_plain_connection_past_the_rate_that_sends_the_http2_preface_is_closed() {
    let (listener, port) = bind();
    spawn(Listener::new(listener, Handle::new()).with_max_new_connections_per_sec(1));
    // The one new connection of this second.
    let _within = TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("within the rate");
    let preface = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n\0\0\0\x04\0\0\0\0\0";
    assert_eq!(answer_to(port, preface).await, None, "HTTP/2 past the rate");
}

/// A listener without TLS on an address other than the loopback literals is refused before it
/// accepts anything: plaintext is for the loopback alone.
/// Verifies: SEC-tls13-bounded-input-capped-waits, DEV-six-crates-tokio-axum-socket2, Q-1
#[tokio::test]
async fn a_plaintext_listener_off_the_loopback_is_refused() {
    let listener = std::net::TcpListener::bind("0.0.0.0:0").expect("bind");
    let error = tokio::time::timeout(
        Duration::from_secs(5),
        Listener::new(listener, Handle::new()).serve(router()),
    )
    .await
    .expect("serve returns rather than listening")
    .expect_err("a plaintext listener off the loopback was served");
    assert_eq!(
        error.kind(),
        std::io::ErrorKind::PermissionDenied,
        "{error}"
    );
    assert!(error.to_string().contains("without TLS"), "{error}");
}

/// A short floor, so the tests below take milliseconds rather than minutes.
const WINDOW: Duration = Duration::from_millis(300);
const FLOOR: u64 = 1024;

/// A plain listener held to the short floor, answering `/echo` with the length of the body it read
/// and serving the OpAMP endpoint for the WebSocket cases.
fn spawn_paced() -> u16 {
    spawn_paced_over(WINDOW)
}

/// [`spawn_paced`], its floor measured over `window`.
fn spawn_paced_over(window: Duration) -> u16 {
    let (listener, port) = bind();
    let router = Router::new()
        .route(
            "/echo",
            axum::routing::post(|body: axum::body::Bytes| async move { body.len().to_string() }),
        )
        .merge(opamp::server::router(
            std::sync::Arc::new(Silent),
            opamp::server::Settings::new(1 << 20),
        ));
    let listener = Listener::new(listener, Handle::new()).with_pace(window, FLOOR);
    tokio::spawn(async move { listener.serve(router).await.expect("serve") });
    port
}

/// An OpAMP handler that answers nothing and pushes nothing.
struct Silent;

struct Never;

impl opamp::server::Outbound for Never {
    type Item = ();
    async fn next(&mut self) -> Option<()> {
        std::future::pending().await
    }
}

impl opamp::server::Handler for Silent {
    type Connection = ();
    type Outbound = Never;

    fn on_connecting(
        &self,
        _request: &opamp::server::RequestInfo<'_>,
    ) -> Result<((), Option<Never>), opamp::server::Rejection> {
        Ok(((), None))
    }

    async fn on_message(
        &self,
        _connection: &mut (),
        _message: opamp::proto::AgentToServer,
    ) -> opamp::server::Reply {
        opamp::server::Reply::Nothing
    }

    fn on_outbound(&self, _connection: &mut (), _item: ()) -> Vec<opamp::proto::ServerToAgent> {
        Vec::new()
    }
}

/// Sends the headers of a `POST /echo` announcing `length` bytes.
async fn post_headers(port: u16, length: usize) -> TcpStream {
    let mut socket = TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("connect");
    socket
        .write_all(
            format!("POST /echo HTTP/1.1\r\nHost: localhost\r\nContent-Length: {length}\r\n\r\n")
                .as_bytes(),
        )
        .await
        .expect("write the headers");
    socket
}

/// The status line of the response, within a few windows.
async fn status_of(socket: &mut TcpStream) -> String {
    let mut buffer = vec![0u8; 1024];
    let read = tokio::time::timeout(WINDOW * 10, socket.read(&mut buffer))
        .await
        .expect("an answer in time")
        .expect("read");
    String::from_utf8_lossy(&buffer[..read])
        .lines()
        .next()
        .unwrap_or_default()
        .to_string()
}

/// A body announced in the headers and never sent is answered `408`, not waited for.
/// Verifies: SEC-tls13-bounded-input-capped-waits
#[tokio::test]
async fn a_body_that_never_arrives_is_answered_408() {
    let port = spawn_paced();
    let mut socket = post_headers(port, 10_000).await;
    assert!(status_of(&mut socket).await.contains("408"));
}

/// A body that keeps arriving, but below the floor, is answered `408` the same way.
/// Verifies: SEC-tls13-bounded-input-capped-waits, Q-2
#[tokio::test]
async fn a_body_that_trickles_is_answered_408() {
    let port = spawn_paced();
    let socket = post_headers(port, 10_000).await;
    let (mut reader, mut writer) = socket.into_split();
    tokio::spawn(async move {
        // Until the Server hangs up: a write failing is the trickle being cut off.
        while writer.write_all(b"x").await.is_ok() {
            tokio::time::sleep(WINDOW / 4).await;
        }
    });
    let mut buffer = vec![0u8; 1024];
    let read = tokio::time::timeout(WINDOW * 10, reader.read(&mut buffer))
        .await
        .expect("an answer in time")
        .expect("read");
    assert!(String::from_utf8_lossy(&buffer[..read]).starts_with("HTTP/1.1 408"));
}

/// A slow body that keeps above the floor is taken whole, however many windows it spans.
/// Verifies: SEC-tls13-bounded-input-capped-waits
#[tokio::test]
async fn a_slow_body_above_the_floor_is_taken_whole() {
    // Over three one-second windows, chunks of sixteen times the floor four to a window: each
    // window takes far more than the floor whatever the load, so only a pause of a whole window,
    // or a defect in carrying the count from one window to the next, cuts it.
    let window = Duration::from_secs(1);
    let port = spawn_paced_over(window);
    let chunk = vec![b'x'; 16 * FLOOR as usize];
    let chunks = 12;
    let mut socket = post_headers(port, chunk.len() * chunks).await;
    for _ in 0..chunks {
        socket.write_all(&chunk).await.expect("write");
        tokio::time::sleep(window / 4).await;
    }
    let mut buffer = vec![0u8; 1024];
    let read = tokio::time::timeout(window * 10, socket.read(&mut buffer))
        .await
        .expect("an answer in time")
        .expect("read");
    let answer = String::from_utf8_lossy(&buffer[..read]).to_string();
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    assert!(
        answer.ends_with(&(chunk.len() * chunks).to_string()),
        "{answer}"
    );
}

/// Upgrades a raw connection to a WebSocket on the OpAMP endpoint.
async fn websocket(port: u16) -> TcpStream {
    let mut socket = TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("connect");
    socket
        .write_all(
            b"GET /v1/opamp HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\n\
              Connection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
              Sec-WebSocket-Version: 13\r\n\r\n",
        )
        .await
        .expect("upgrade");
    let mut buffer = vec![0u8; 1024];
    let read = socket.read(&mut buffer).await.expect("read");
    assert!(
        String::from_utf8_lossy(&buffer[..read]).starts_with("HTTP/1.1 101"),
        "no upgrade"
    );
    socket
}

/// The close code of the close frame the endpoint sends, if it sends one in time.
async fn close_code(socket: &mut TcpStream, within: Duration) -> Option<u16> {
    let mut frame = [0u8; 4];
    tokio::time::timeout(within, socket.read_exact(&mut frame))
        .await
        .ok()?
        .ok()?;
    (frame[0] == 0x88).then(|| u16::from_be_bytes([frame[2], frame[3]]))
}

/// A WebSocket message that has begun and trickles below the floor closes its connection with
/// `1008`.
/// Verifies: SEC-tls13-bounded-input-capped-waits, Q-2
#[tokio::test]
async fn a_websocket_message_that_trickles_closes_with_1008() {
    let port = spawn_paced();
    let mut socket = websocket(port).await;
    // A masked binary frame announcing 5000 bytes, then its payload a byte at a time.
    socket
        .write_all(&[0x82, 0xFE, 0x13, 0x88, 1, 2, 3, 4])
        .await
        .expect("frame header");
    let (mut reader, mut writer) = socket.split();
    let trickle = async {
        for _ in 0..200 {
            if writer.write_all(b"x").await.is_err() {
                break;
            }
            tokio::time::sleep(WINDOW / 4).await;
        }
    };
    let closed = async {
        let mut frame = [0u8; 4];
        reader.read_exact(&mut frame).await.ok()?;
        (frame[0] == 0x88).then(|| u16::from_be_bytes([frame[2], frame[3]]))
    };
    let code = tokio::select! {
        () = trickle => None,
        code = closed => code,
    };
    assert_eq!(code, Some(1008));
}

/// A WebSocket with nothing in flight is left open, however many windows pass.
/// Verifies: SEC-tls13-bounded-input-capped-waits
#[tokio::test]
async fn an_idle_websocket_stays_open() {
    let port = spawn_paced();
    let mut socket = websocket(port).await;
    assert_eq!(close_code(&mut socket, WINDOW * 6).await, None);
}

/// A masked Ping carrying the most a control frame may: 125 bytes.
fn full_ping() -> Vec<u8> {
    let mut ping = vec![0x89, 0x80 | 125, 1, 2, 3, 4];
    ping.extend(std::iter::repeat_n(5u8, 125));
    ping
}

/// A message whose fragments are interleaved with Pings, which RFC 6455 allows, is judged by its
/// data alone: the Pings are no progress on it, and it closes its connection with `1008`.
/// Verifies: SEC-tls13-bounded-input-capped-waits, DEV-six-crates-tokio-axum-socket2
#[tokio::test]
async fn a_message_kept_open_by_pings_between_its_fragments_closes_with_1008() {
    let port = spawn_paced();
    let socket = websocket(port).await;
    let (mut reader, mut writer) = socket.into_split();
    tokio::spawn(async move {
        // A first fragment of one byte, then a masked empty Ping and a one-byte continuation
        // fragment, over and over — never the final fragment.
        if writer
            .write_all(&[0x02, 0x81, 1, 2, 3, 4, 9])
            .await
            .is_err()
        {
            return;
        }
        // Nine full Pings a quarter window: several times the floor in control frames, which
        // must not count.
        let pings: Vec<u8> = std::iter::repeat_n(full_ping(), 9).flatten().collect();
        loop {
            let more = [0x00, 0x81, 1, 2, 3, 4, 9];
            if writer.write_all(&pings).await.is_err() || writer.write_all(&more).await.is_err() {
                return;
            }
            tokio::time::sleep(WINDOW / 4).await;
        }
    });
    let mut frame = [0u8; 4];
    let closed = tokio::time::timeout(WINDOW * 10, async {
        // Skip the Pongs the endpoint answers with, up to its close frame.
        loop {
            reader.read_exact(&mut frame[..2]).await.ok()?;
            let len = usize::from(frame[1] & 0x7F);
            if frame[0] == 0x88 {
                reader.read_exact(&mut frame[2..4]).await.ok()?;
                return Some(u16::from_be_bytes([frame[2], frame[3]]));
            }
            let mut payload = vec![0u8; len];
            reader.read_exact(&mut payload).await.ok()?;
        }
    })
    .await
    .ok()
    .flatten();
    assert_eq!(closed, Some(1008));
}

/// A peer that only pings has no message in flight, and is left open.
/// Verifies: DEV-six-crates-tokio-axum-socket2
#[tokio::test]
async fn a_websocket_that_only_pings_stays_open() {
    let port = spawn_paced();
    let socket = websocket(port).await;
    let (mut reader, mut writer) = socket.into_split();
    tokio::spawn(async move {
        while writer.write_all(&full_ping()).await.is_ok() {
            tokio::time::sleep(WINDOW / 4).await;
        }
    });
    let deadline = tokio::time::Instant::now() + WINDOW * 6;
    let mut frame = [0u8; 2];
    while tokio::time::Instant::now() < deadline {
        match tokio::time::timeout_at(deadline, reader.read_exact(&mut frame)).await {
            Err(_) => break,
            Ok(Err(e)) => panic!("the connection ended: {e}"),
            Ok(Ok(_)) => {
                assert_ne!(frame[0], 0x88, "a peer that only pings was closed");
                let mut payload = vec![0u8; usize::from(frame[1] & 0x7F)];
                reader.read_exact(&mut payload).await.expect("pong payload");
            }
        }
    }
}

/// An OpAMP handler whose every message never finishes: a session stuck in its handler. The first
/// flag is set when the task holding the message is cut, the second once a message entered it.
struct Stuck(
    std::sync::Arc<std::sync::atomic::AtomicBool>,
    std::sync::Arc<std::sync::atomic::AtomicBool>,
);

/// Sets its flag when dropped — when the task holding it is cut.
struct CutFlag(std::sync::Arc<std::sync::atomic::AtomicBool>);

impl Drop for CutFlag {
    fn drop(&mut self) {
        self.0.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

impl opamp::server::Handler for Stuck {
    type Connection = ();
    type Outbound = Never;

    fn on_connecting(
        &self,
        _request: &opamp::server::RequestInfo<'_>,
    ) -> Result<((), Option<Never>), opamp::server::Rejection> {
        Ok(((), None))
    }

    async fn on_message(
        &self,
        _connection: &mut (),
        _message: opamp::proto::AgentToServer,
    ) -> opamp::server::Reply {
        let _flag = CutFlag(self.0.clone());
        self.1.store(true, std::sync::atomic::Ordering::SeqCst);
        std::future::pending().await
    }

    fn on_outbound(&self, _connection: &mut (), _item: ()) -> Vec<opamp::proto::ServerToAgent> {
        Vec::new()
    }
}

/// A WebSocket session outlives the HTTP connection it was upgraded from, so the drain must reach
/// it separately: one stuck in its handler is cut at the drain's deadline, and `serve` returns only
/// once it is — whatever follows a listener's shutdown sees no session still at work.
///
/// Verifies: SEC-tls13-bounded-input-capped-waits, DEV-six-crates-tokio-axum-socket2
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_drain_cuts_a_stuck_websocket_session_at_its_deadline() {
    use futures_util::SinkExt;

    let cut = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let entered = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (listener, port) = bind();
    let router = opamp::server::router(
        std::sync::Arc::new(Stuck(cut.clone(), entered.clone())),
        opamp::server::Settings::new(1 << 20),
    );
    let handle = Handle::new();
    let serving = tokio::spawn(Listener::new(listener, handle.clone()).serve(router));

    let (mut socket, _) =
        tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}/v1/opamp"))
            .await
            .expect("connect");
    let report = opamp::frame::encode_within(
        &opamp::proto::AgentToServer {
            instance_uid: vec![7; 16],
            ..Default::default()
        },
        1 << 20,
    )
    .expect("encode");
    socket
        .send(tokio_tungstenite::tungstenite::Message::Binary(
            report.into(),
        ))
        .await
        .expect("send");
    // The session enters its handler, and will never come out on its own.
    tokio::time::timeout(Duration::from_secs(10), async {
        while !entered.load(std::sync::atomic::Ordering::SeqCst) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the session entered its handler");
    assert!(!cut.load(std::sync::atomic::Ordering::SeqCst));

    let drain = Duration::from_millis(300);
    let started = std::time::Instant::now();
    handle.graceful_shutdown(Some(drain));
    tokio::time::timeout(Duration::from_secs(5), serving)
        .await
        .expect("serve returns soon after the deadline")
        .expect("the serve task")
        .expect("serve");
    assert!(
        cut.load(std::sync::atomic::Ordering::SeqCst),
        "the stuck session outlived serve"
    );
    assert!(started.elapsed() >= drain, "cut before its deadline");
}

/// A spread drain closes each WebSocket session with `1001` at an instant of its own over the
/// window, so the peers do not all come back at once; a session that keeps sending closes at its
/// instant all the same, and `serve` returns within the window and its grace.
///
/// Verifies: SEC-tls13-bounded-input-capped-waits
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_spread_drain_closes_the_sessions_over_its_window() {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;

    let (listener, port) = bind();
    let router = opamp::server::router(
        std::sync::Arc::new(Silent),
        opamp::server::Settings::new(1 << 20),
    );
    let handle = Handle::new();
    let serving = tokio::spawn(Listener::new(listener, handle.clone()).serve(router));

    let mut sockets = Vec::new();
    for _ in 0..60 {
        let (socket, _) =
            tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}/v1/opamp"))
                .await
                .expect("connect");
        sockets.push(socket);
    }
    let window = Duration::from_secs(2);
    let started = std::time::Instant::now();
    handle.drain_spread(window);
    let closes = sockets
        .into_iter()
        .enumerate()
        .map(|(i, mut socket)| async move {
            let report = opamp::frame::encode_within(
                &opamp::proto::AgentToServer {
                    instance_uid: vec![7; 16],
                    ..Default::default()
                },
                1 << 20,
            )
            .expect("encode");
            loop {
                // The first of them keeps sending, as a busy peer would.
                if i == 0 {
                    let _ = socket.send(Message::Binary(report.clone().into())).await;
                }
                match tokio::time::timeout(Duration::from_millis(50), socket.next()).await {
                    Err(_) => continue,
                    Ok(Some(Ok(Message::Close(Some(frame))))) => {
                        return (u16::from(frame.code), started.elapsed());
                    }
                    Ok(Some(Ok(_))) => continue,
                    Ok(other) => panic!("ended without a close frame: {other:?}"),
                }
            }
        });
    let closed = futures_util::future::join_all(closes).await;
    assert!(closed.iter().all(|(code, _)| *code == 1001), "{closed:?}");
    let first = closed.iter().map(|(_, at)| *at).min().expect("sessions");
    let last = closed.iter().map(|(_, at)| *at).max().expect("sessions");
    // Drawn over the window, the closes end within it and its grace; a bound of twice the window
    // leaves a loaded host its delays and still catches closes drawn over a longer one.
    assert!(
        last < window * 2 + opamp::server::listen::SPREAD_GRACE,
        "{last:?}"
    );
    assert!(
        last - first >= window / 2,
        "the closes were not spread: {first:?} to {last:?}"
    );
    let within_first_tenth = closed.iter().filter(|(_, at)| *at < window / 10).count();
    assert!(
        within_first_tenth < 30,
        "{within_first_tenth} of 60 closed at once"
    );
    tokio::time::timeout(
        window + opamp::server::listen::SPREAD_GRACE + Duration::from_secs(2),
        serving,
    )
    .await
    .expect("serve returns after the window and its grace")
    .expect("the serve task")
    .expect("serve");
}

/// What a plain connection to `port` reads after it sent `request`: `None` when the listener
/// closed it without an answer.
async fn answer_to(port: u16, request: &[u8]) -> Option<Vec<u8>> {
    let mut stream = TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("connect");
    // A listener that closed on accept may refuse the write; the read below sees that close.
    let _ = stream.write_all(request).await;
    let mut answer = Vec::new();
    let read = tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut answer))
        .await
        .expect("the listener left the connection open");
    (read.is_ok() && !answer.is_empty()).then_some(answer)
}

/// A plain listener that answers past its cap does so as the Gateway's does: over HTTP/1.1 alone,
/// so the HTTP/2 preface of prior knowledge is closed on without an answer, and at most
/// `MAX_ANSWERED_PAST_THE_CAP` at once, past which a connection is closed on accept.
/// Verifies: CLT-gateway-bounds-answered-downstreams, Q-2
#[tokio::test]
async fn a_plain_listener_answers_past_its_cap_over_http1_within_its_budget() {
    let (listener, port) = bind();
    let handle = Handle::new();
    spawn(
        Listener::new(listener, handle.clone())
            .with_max_connections(1)
            .answering_past_the_cap(|_, _| {}),
    );
    let _held = TcpStream::connect(("127.0.0.1", port)).await.expect("held");
    open_connections(&handle, 1).await;

    let answer = answer_to(port, b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n")
        .await
        .expect("an answer past the cap");
    assert!(
        answer.starts_with(b"HTTP/1.1 503"),
        "{}",
        String::from_utf8_lossy(&answer)
    );
    let preface = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n\0\0\0\x04\0\0\0\0\0";
    assert_eq!(answer_to(port, preface).await, None, "HTTP/2 past the cap");

    let mut stalled = Vec::new();
    for _ in 0..opamp::server::listen::MAX_ANSWERED_PAST_THE_CAP {
        stalled.push(
            TcpStream::connect(("127.0.0.1", port))
                .await
                .expect("stalled"),
        );
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while answer_to(port, b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n")
        .await
        .is_some()
    {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the budget past the cap never fills"
        );
        // timed: the poll's own pace while the listener takes the stalled connections.
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

// The write floor (SEC-writes-held-to-pace-floor). Each listener below holds its writes to a floor
// that `with_pace` drives short, so a cut takes a window of milliseconds rather than a minute.

/// The window and floor of the write-floor tests, and the frame a body is handed on at most.
const WRITE_WINDOW: Duration = Duration::from_millis(250);
const WRITE_FLOOR: u64 = 64 * 1024;

/// A response far larger than every buffer between the handler and a peer that reads nothing.
const LARGE: usize = 16 << 20;

/// The largest frame a response body hands hyper under [`WRITE_FLOOR`]: a quarter of it.
const SLICE: usize = 16 * 1024;

/// What a listener told of each cut: the peer, the certificate, and what fell below the floor.
type Told = std::sync::Arc<
    std::sync::Mutex<
        Vec<(
            Option<SocketAddr>,
            Option<Vec<u8>>,
            opamp::server::listen::StalledWrite,
        )>,
    >,
>;

/// An OpAMP handler that answers each report with a large reply, and counts its closed sessions.
#[derive(Default)]
struct Loud {
    closed: std::sync::atomic::AtomicUsize,
    /// Set once a session waits for its cut, which it does only while a send or a close frame
    /// waits for the peer.
    waited: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

/// The outbound side of a [`Loud`] session: it sends nothing unasked, and tells when the session
/// races a waiting send against its cut. The cut itself never comes.
struct Waits(std::sync::Arc<std::sync::atomic::AtomicBool>);

impl opamp::server::Outbound for Waits {
    type Item = ();

    async fn next(&mut self) -> Option<()> {
        std::future::pending().await
    }

    async fn cut(&mut self) {
        self.0.store(true, std::sync::atomic::Ordering::SeqCst);
        std::future::pending().await
    }
}

/// The size of each of [`Loud`]'s replies.
const LOUD_REPLY: usize = 256 * 1024;

impl opamp::server::Handler for Loud {
    type Connection = ();
    type Outbound = Waits;

    fn on_connecting(
        &self,
        _request: &opamp::server::RequestInfo<'_>,
    ) -> Result<((), Option<Waits>), opamp::server::Rejection> {
        Ok(((), Some(Waits(self.waited.clone()))))
    }

    async fn on_message(
        &self,
        _connection: &mut (),
        message: opamp::proto::AgentToServer,
    ) -> opamp::server::Reply {
        opamp::server::Reply::Send(opamp::proto::ServerToAgent {
            instance_uid: message.instance_uid,
            error_response: Some(opamp::proto::ServerErrorResponse {
                error_message: "x".repeat(LOUD_REPLY),
                ..Default::default()
            }),
            ..Default::default()
        })
    }

    fn on_outbound(&self, _connection: &mut (), _item: ()) -> Vec<opamp::proto::ServerToAgent> {
        Vec::new()
    }

    fn on_closed(&self, (): ()) {
        self.closed
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// `/large` answers [`LARGE`] bytes at once; `/slice` answers half a [`SLICE`] at once; `/source`
/// answers a little, waits on its source for three windows, and answers a little more; the OpAMP
/// endpoint answers through [`Loud`].
fn writing_router(loud: std::sync::Arc<Loud>) -> Router {
    Router::new()
        .route(
            "/large",
            get(|| async { axum::body::Bytes::from(vec![b'x'; LARGE]) }),
        )
        .route(
            "/slice",
            get(|| async { axum::body::Bytes::from(vec![b's'; SLICE / 2]) }),
        )
        .route(
            "/drip",
            get(|| async {
                // Many chunks of 512 bytes, each after a wait on the source that ends at once: a
                // peer that takes a kilobyte takes two, so every window holds such waits.
                let chunks = futures_util::stream::unfold(0u32, |sent| async move {
                    if sent == 1 << 16 {
                        return None;
                    }
                    tokio::task::yield_now().await;
                    Some((Ok::<_, std::io::Error>(vec![b'd'; 512]), sent + 1))
                });
                axum::body::Body::from_stream(chunks)
            }),
        )
        .route(
            "/source",
            get(|| async {
                let chunks = futures_util::stream::unfold(0u8, |sent| async move {
                    match sent {
                        0 => Some((Ok::<_, std::io::Error>(vec![b'a'; 100]), 1)),
                        1 => {
                            // timed: the source itself is slow, for three windows of the floor.
                            tokio::time::sleep(WRITE_WINDOW * 3).await;
                            Some((Ok(vec![b'b'; 100]), 2))
                        }
                        _ => None,
                    }
                });
                axum::body::Body::from_stream(chunks)
            }),
        )
        .merge(opamp::server::router(
            loud,
            opamp::server::Settings::new(1 << 20),
        ))
}

/// A listener on `listener` whose floor is driven short and whose cuts are recorded.
fn held_to_the_write_floor(
    listener: std::net::TcpListener,
    handle: Handle,
    window: Duration,
) -> (Listener, Told) {
    let told = Told::default();
    let record = told.clone();
    let listener = Listener::new(listener, handle)
        .with_pace(window, WRITE_FLOOR)
        .telling_stalled_writes(move |peer, certificate, write| {
            record.lock().unwrap().push((
                peer,
                certificate.map(|certificate| certificate.to_vec()),
                write,
            ));
        });
    (listener, told)
}

/// A plain listener held to the short write floor.
struct Writing {
    port: u16,
    handle: Handle,
    told: Told,
    loud: std::sync::Arc<Loud>,
    serving: tokio::task::JoinHandle<std::io::Result<()>>,
}

fn spawn_writing() -> Writing {
    spawn_writing_over(WRITE_WINDOW)
}

/// [`spawn_writing`], its floor measured over `window`.
fn spawn_writing_over(window: Duration) -> Writing {
    // The socket's own buffers, as a deployment has them: the listener wakes its writers at the
    // floor (`TCP_NOTSENT_LOWAT`), so what the peer takes reaches the floor's measure.
    spawn_writing_on(bind(), window)
}

/// [`spawn_writing_over`], on a listener whose connections have a send buffer of `bytes`, so a
/// short flood fills it and a write waits at once.
fn spawn_writing_sending(window: Duration, bytes: u32) -> Writing {
    let socket = tokio::net::TcpSocket::new_v4().expect("socket");
    socket.set_send_buffer_size(bytes).expect("send buffer");
    socket
        .bind(SocketAddr::from(([127, 0, 0, 1], 0)))
        .expect("bind");
    // Accepted connections inherit the listening socket's send buffer.
    let listener = socket.listen(64).expect("listen").into_std().expect("std");
    let port = listener.local_addr().expect("addr").port();
    spawn_writing_on((listener, port), window)
}

fn spawn_writing_on((listener, port): (std::net::TcpListener, u16), window: Duration) -> Writing {
    let handle = Handle::new();
    let (listener, told) = held_to_the_write_floor(listener, handle.clone(), window);
    let loud = std::sync::Arc::new(Loud::default());
    let serving = tokio::spawn(listener.serve(writing_router(loud.clone())));
    Writing {
        port,
        handle,
        told,
        loud,
        serving,
    }
}

/// A connection to `port` whose receive buffer is small, so what it does not read backs up into
/// the listener at once.
async fn reluctant(port: u16) -> TcpStream {
    let socket = tokio::net::TcpSocket::new_v4().expect("socket");
    socket.set_recv_buffer_size(4096).expect("receive buffer");
    socket
        .connect(SocketAddr::from(([127, 0, 0, 1], port)))
        .await
        .expect("connect")
}

/// Waits until `done` holds, under a deadline only a defect reaches.
async fn until(what: &str, done: impl Fn() -> bool) {
    tokio::time::timeout(Duration::from_secs(30), async {
        while !done() {
            // timed: the poll's own pace while the listener judges its windows.
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{what}"));
}

/// An HTTP/1.1 peer that asks for a large response and reads none of it is cut: its connection
/// ends, rather than holding the body and hyper's buffer for as long as it stays open.
/// Verifies: SEC-writes-held-to-pace-floor, Q-2
#[tokio::test]
async fn a_response_its_peer_does_not_read_ends_with_its_connection() {
    let writing = spawn_writing();
    let mut socket = reluctant(writing.port).await;
    socket
        .write_all(b"GET /large HTTP/1.1\r\nHost: localhost\r\n\r\n")
        .await
        .expect("request");
    open_connections(&writing.handle, 1).await;
    open_connections(&writing.handle, 0).await;
    let told = writing.told.lock().unwrap();
    assert_eq!(told.len(), 1, "one cut");
    assert_eq!(told[0].2, opamp::server::listen::StalledWrite::Response);
    drop(socket);
}

/// HTTP/2 frames, written by hand: the workspace has no HTTP/2 client.
mod h2 {
    pub const DATA: u8 = 0x0;
    pub const HEADERS: u8 = 0x1;
    pub const SETTINGS: u8 = 0x4;
    pub const PING: u8 = 0x6;
    pub const ACK: u8 = 0x1;
    pub const END_STREAM_AND_HEADERS: u8 = 0x1 | 0x4;
    /// `SETTINGS_INITIAL_WINDOW_SIZE`.
    pub const INITIAL_WINDOW_SIZE: u16 = 0x4;

    pub fn frame(kind: u8, flags: u8, stream: u8, payload: &[u8]) -> Vec<u8> {
        let length = u32::try_from(payload.len()).expect("fits").to_be_bytes();
        let mut frame = vec![
            length[1], length[2], length[3], kind, flags, 0, 0, 0, stream,
        ];
        frame.extend_from_slice(payload);
        frame
    }

    /// The header block of a `GET` of `path`: `GET` and `http` from HPACK's static table, the
    /// path and `:authority` as literals.
    pub fn get(path: &str) -> Vec<u8> {
        let mut block = vec![0x82, 0x86, 0x04, u8::try_from(path.len()).expect("short")];
        block.extend_from_slice(path.as_bytes());
        block.extend_from_slice(&[0x01, 9]);
        block.extend_from_slice(b"localhost");
        block
    }
}

/// An HTTP/2 peer that answers every ping but keeps its stream's flow-control window at zero
/// holds a frame of the response in hyper, which polls the body no further. The listener ends the
/// whole connection all the same.
/// Verifies: SEC-writes-held-to-pace-floor, Q-2
#[tokio::test]
async fn an_http2_stream_whose_window_stays_closed_ends_with_its_connection() {
    let writing = spawn_writing();
    let mut socket = TcpStream::connect(("127.0.0.1", writing.port))
        .await
        .expect("connect");
    let mut opening = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n".to_vec();
    let mut no_window = h2::INITIAL_WINDOW_SIZE.to_be_bytes().to_vec();
    no_window.extend_from_slice(&0u32.to_be_bytes());
    opening.extend(h2::frame(h2::SETTINGS, 0, 0, &no_window));
    opening.extend(h2::frame(
        h2::HEADERS,
        h2::END_STREAM_AND_HEADERS,
        1,
        &h2::get("/large"),
    ));
    socket.write_all(&opening).await.expect("request");

    // Every frame is read, each SETTINGS and PING answered, and no window opened, until the
    // listener ends the connection.
    let mut data = 0usize;
    let ended = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            let mut header = [0u8; 9];
            if socket.read_exact(&mut header).await.is_err() {
                return;
            }
            let length =
                usize::from(header[0]) << 16 | usize::from(header[1]) << 8 | usize::from(header[2]);
            let mut payload = vec![0u8; length];
            if socket.read_exact(&mut payload).await.is_err() {
                return;
            }
            let answer = match header[3] {
                h2::SETTINGS if header[4] & h2::ACK == 0 => {
                    h2::frame(h2::SETTINGS, h2::ACK, 0, &[])
                }
                h2::PING if header[4] & h2::ACK == 0 => h2::frame(h2::PING, h2::ACK, 0, &payload),
                h2::DATA => {
                    data += length;
                    continue;
                }
                _ => continue,
            };
            if socket.write_all(&answer).await.is_err() {
                return;
            }
        }
    })
    .await;
    assert!(ended.is_ok(), "the stalled stream's connection was kept");
    assert_eq!(data, 0, "the window stayed closed");
    let told = writing.told.lock().unwrap();
    assert_eq!(told.len(), 1, "one cut");
    assert_eq!(told[0].2, opamp::server::listen::StalledWrite::Response);
}

/// Reads all of an HTTP/1.1 response to a `GET` of `path` until the connection closes; what it
/// read, headers included.
async fn read_whole(socket: &mut TcpStream, path: &str) -> Vec<u8> {
    socket
        .write_all(
            format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        )
        .await
        .expect("request");
    let mut read = Vec::new();
    let _ = socket.read_to_end(&mut read).await;
    read
}

/// A peer that takes a large response at four times the floor, a little at a time, is not cut over
/// the many windows it spans, with the socket's buffers as the system sizes them. Only where the
/// listener can wake its writers at the floor: elsewhere the system's wake is coarser.
/// Verifies: SEC-writes-held-to-pace-floor, Q-2
#[cfg(any(target_os = "linux", target_os = "android"))]
#[tokio::test]
async fn a_response_its_peer_takes_at_the_floor_is_not_cut() {
    let writing = spawn_writing();
    let mut socket = reluctant(writing.port).await;
    socket
        .write_all(b"GET /large HTTP/1.1\r\nHost: localhost\r\n\r\n")
        .await
        .expect("request");
    // Half the floor eight times a window, for twelve windows: four times the floor, so a pause
    // that overshoots on a loaded host still leaves the floor taken, while far more of the
    // response waits than every buffer on the way holds.
    let mut chunk = vec![0u8; usize::try_from(WRITE_FLOOR / 2).expect("fits")];
    for _ in 0..12 * 8 {
        socket
            .read_exact(&mut chunk)
            .await
            .expect("the response goes on");
        // timed: the peer's own pace, which the floor judges.
        tokio::time::sleep(WRITE_WINDOW / 8).await;
    }
    assert!(writing.told.lock().unwrap().is_empty(), "cut");
    assert_eq!(writing.handle.connection_count(), 1, "the connection ended");
}

/// A response whose body waits on its own source for several windows, with less than the floor
/// written before, is not cut: the window's clock pauses while the body waits on its source, so
/// the floor judges the peer, not the handler.
/// Verifies: SEC-writes-held-to-pace-floor, Q-2
#[tokio::test]
async fn a_response_that_waits_on_its_own_source_is_not_cut() {
    let writing = spawn_writing();
    let mut socket = TcpStream::connect(("127.0.0.1", writing.port))
        .await
        .expect("connect");
    let read = read_whole(&mut socket, "/source").await;
    let read = String::from_utf8_lossy(&read).to_string();
    assert!(read.starts_with("HTTP/1.1 200"), "{read}");
    assert!(read.contains(&"b".repeat(100)), "the body was cut: {read}");
    assert!(writing.told.lock().unwrap().is_empty(), "cut");
}

/// A masked binary frame carrying one framed report.
fn report_frame(uid: u8) -> Vec<u8> {
    let report = opamp::frame::encode_within(
        &opamp::proto::AgentToServer {
            instance_uid: vec![uid; 16],
            ..Default::default()
        },
        1 << 20,
    )
    .expect("encode");
    let mut frame = vec![
        0x82,
        0x80 | u8::try_from(report.len()).expect("short"),
        0,
        0,
        0,
        0,
    ];
    // A zero mask leaves the payload as it is.
    frame.extend_from_slice(&report);
    frame
}

/// A WebSocket peer that sends reports and reads none of the replies is cut once the socket has
/// taken less than the floor of them in a window: its session ends.
/// Verifies: SEC-writes-held-to-pace-floor, Q-2
#[tokio::test]
async fn a_websocket_peer_that_reads_nothing_is_cut_below_the_floor() {
    let writing = spawn_writing();
    let mut socket = reluctant(writing.port).await;
    upgrade_raw(&mut socket).await;
    // Replies far past every buffer on the way.
    for uid in 0..64 {
        socket.write_all(&report_frame(uid)).await.expect("report");
    }
    until("the session was kept", || {
        writing
            .loud
            .closed
            .load(std::sync::atomic::Ordering::SeqCst)
            == 1
    })
    .await;
    let told = writing.told.lock().unwrap();
    assert_eq!(told.len(), 1, "one cut");
    assert_eq!(told[0].2, opamp::server::listen::StalledWrite::WebSocket);
}

/// Upgrades `socket` on the OpAMP endpoint.
async fn upgrade_raw(socket: &mut TcpStream) {
    socket
        .write_all(
            b"GET /v1/opamp HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\n\
              Connection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
              Sec-WebSocket-Version: 13\r\n\r\n",
        )
        .await
        .expect("upgrade");
    let mut answer = Vec::new();
    while !answer.ends_with(b"\r\n\r\n") {
        let mut byte = [0u8; 1];
        socket.read_exact(&mut byte).await.expect("read");
        answer.push(byte[0]);
    }
    assert!(answer.starts_with(b"HTTP/1.1 101"), "no upgrade");
}

/// Pings enough to fill every buffer between the session and a peer that reads none of its pongs,
/// on a listener that wakes its writers at the floor: far less than a window's work. The write floor may
/// already have cut the connection under its pongs; that ends the flood.
async fn flood_pings(socket: &mut TcpStream) {
    let pings: Vec<u8> = std::iter::repeat_n(full_ping(), (512 * 1024) / 131)
        .flatten()
        .collect();
    let _ = socket.write_all(&pings).await;
}

/// A session told to close at a shutdown, whose close frame waits behind pongs its peer never
/// reads, ends below the floor: the drain has no deadline, and `serve` returns all the same. The
/// window is two seconds, so the shutdown reaches the session before the floor could, and the
/// session races its waiting close frame against its cut before it ends.
///
/// Not on Windows: there the system tunes both ends' buffers up while the peer reads nothing, and
/// they took the pongs and the close frame whole, with a fixed send buffer too (CI runs 46736609321
/// and 46744450021). Bytes the kernel holds wait in no write of the listener, so the floor rightly
/// judges nothing. A flood past those buffers, 32 MiB, took longer than a window on a loaded
/// host, so the floor cut the session before its close frame. The WebSocket floor is still
/// decided on Windows by `a_websocket_peer_that_reads_nothing_is_cut_below_the_floor` and
/// `each_cut_is_told_to_the_application_with_the_peer`.
/// Verifies: SEC-writes-held-to-pace-floor, Q-2
#[tokio::test]
#[cfg_attr(
    windows,
    ignore = "Windows tunes its socket buffers up until they hold the pongs and the close frame"
)]
async fn a_close_frame_its_peer_does_not_take_ends_the_session_below_the_floor() {
    // A fixed send buffer, which accepted connections inherit, so the pongs fill it at once.
    let writing = spawn_writing_sending(Duration::from_secs(2), 32 * 1024);
    let mut socket = reluctant(writing.port).await;
    upgrade_raw(&mut socket).await;
    flood_pings(&mut socket).await;
    // timed: the session reads the last pings, and its pongs wait, before the shutdown reaches it.
    tokio::time::sleep(WRITE_WINDOW).await;
    assert!(
        writing.told.lock().unwrap().is_empty(),
        "cut before its close frame was sent"
    );
    writing.handle.graceful_shutdown(None);
    tokio::time::timeout(Duration::from_secs(30), writing.serving)
        .await
        .expect("serve returns: the session ended")
        .expect("the serve task")
        .expect("serve");
    assert!(
        writing
            .loud
            .waited
            .load(std::sync::atomic::Ordering::SeqCst),
        "the close frame never waited for the peer"
    );
    assert_eq!(
        writing
            .loud
            .closed
            .load(std::sync::atomic::Ordering::SeqCst),
        1
    );
    let told = writing.told.lock().unwrap();
    assert_eq!(told.len(), 1, "one cut");
    assert_eq!(told[0].2, opamp::server::listen::StalledWrite::WebSocket);
}

/// Each cut is told to the application with the peer's address and the certificate it presented,
/// and with what fell below the floor: a response, or a WebSocket send.
/// Verifies: SEC-writes-held-to-pace-floor, Q-2
#[tokio::test]
async fn each_cut_is_told_to_the_application_with_the_peer() {
    use futures_util::SinkExt;

    opamp::tls::install_ring_provider();
    let pki = Pki::new();
    let tls = ServerTls {
        ml_dsa_identity: None,
        identity: pki.issue("localhost"),
        client_auth: ClientAuth::Optional {
            ca_pem: pki.ca_pem.clone().into_bytes(),
        },
    }
    .rustls_config()
    .expect("server config");
    let (listener, port) = bind();
    let (listener, told) = held_to_the_write_floor(listener, Handle::new(), WRITE_WINDOW);
    let loud = std::sync::Arc::new(Loud::default());
    tokio::spawn(listener.with_tls(tls).serve(writing_router(loud.clone())));
    let agent = pki.issue("agent");
    let presented = opamp::tls::first_certificate(&agent.cert_pem)
        .expect("certificate")
        .to_vec();

    // A response, over HTTP/1.1, that the peer stops reading after its head.
    let response = client(&pki, Some(&agent))
        .get(format!("https://localhost:{port}/large"))
        .send()
        .await
        .expect("the head arrives");
    until("the response was not cut", || {
        told.lock().unwrap().len() == 1
    })
    .await;
    {
        let told = told.lock().unwrap();
        let (peer, certificate, write) = &told[0];
        assert!(peer.is_some_and(|peer| peer.ip().is_loopback()), "{peer:?}");
        assert_eq!(certificate.as_ref(), Some(&presented));
        assert_eq!(*write, opamp::server::listen::StalledWrite::Response);
    }
    drop(response);

    // A WebSocket session whose replies its peer does not read.
    let roots = opamp::tls::root_store(pki.ca_pem.as_bytes()).expect("roots");
    let config = opamp::tls::client_builder()
        .with_root_certificates(roots)
        .with_client_auth_cert(
            opamp::tls::certificates(&agent.cert_pem).expect("chain"),
            opamp::tls::private_key(&agent.key_pem).expect("key"),
        )
        .expect("client config");
    let tcp = reluctant(port).await;
    let local = tcp.local_addr().expect("local address");
    let (mut socket, _) = tokio_tungstenite::client_async_tls_with_config(
        format!("wss://localhost:{port}/v1/opamp"),
        tcp,
        None,
        Some(tokio_tungstenite::Connector::Rustls(std::sync::Arc::new(
            config,
        ))),
    )
    .await
    .expect("upgrade");
    let sending = async {
        for uid in 0..64u8 {
            let report = opamp::frame::encode_within(
                &opamp::proto::AgentToServer {
                    instance_uid: vec![uid; 16],
                    ..Default::default()
                },
                1 << 20,
            )
            .expect("encode");
            if socket
                .send(tokio_tungstenite::tungstenite::Message::Binary(
                    report.into(),
                ))
                .await
                .is_err()
            {
                break;
            }
        }
        std::future::pending::<()>().await;
    };
    tokio::select! {
        () = sending => {}
        () = until("the session was not cut", || told.lock().unwrap().len() == 2) => {}
    }
    let told = told.lock().unwrap();
    let (peer, certificate, write) = &told[1];
    assert_eq!(*peer, Some(local));
    assert_eq!(certificate.as_ref(), Some(&presented));
    assert_eq!(*write, opamp::server::listen::StalledWrite::WebSocket);
}

/// An HTTP/2 peer on `port` that asks for `path` with its streams' windows at zero, answers every
/// SETTINGS and PING, and opens the stream's window and the connection's by `step` bytes four
/// times a window. It returns the task that reads until the connection ends, and the data bytes
/// it read.
async fn slow_http2_peer(
    port: u16,
    path: &str,
    step: u32,
) -> (
    tokio::task::JoinHandle<()>,
    std::sync::Arc<std::sync::atomic::AtomicUsize>,
) {
    const WINDOW_UPDATE: u8 = 0x8;
    let socket = TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("connect");
    let (mut reader, mut writer) = socket.into_split();
    let mut opening = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n".to_vec();
    let mut no_window = h2::INITIAL_WINDOW_SIZE.to_be_bytes().to_vec();
    no_window.extend_from_slice(&0u32.to_be_bytes());
    opening.extend(h2::frame(h2::SETTINGS, 0, 0, &no_window));
    opening.extend(h2::frame(
        h2::HEADERS,
        h2::END_STREAM_AND_HEADERS,
        1,
        &h2::get(path),
    ));
    writer.write_all(&opening).await.expect("request");

    // The reader hands the answers to SETTINGS and PING to the writer, which also opens the
    // windows.
    let (answers, mut to_send) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
    let data = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let received = data.clone();
    let reading = tokio::spawn(async move {
        loop {
            let mut header = [0u8; 9];
            if reader.read_exact(&mut header).await.is_err() {
                return;
            }
            let length =
                usize::from(header[0]) << 16 | usize::from(header[1]) << 8 | usize::from(header[2]);
            let mut payload = vec![0u8; length];
            if reader.read_exact(&mut payload).await.is_err() {
                return;
            }
            let answer = match header[3] {
                h2::SETTINGS if header[4] & h2::ACK == 0 => {
                    h2::frame(h2::SETTINGS, h2::ACK, 0, &[])
                }
                h2::PING if header[4] & h2::ACK == 0 => h2::frame(h2::PING, h2::ACK, 0, &payload),
                h2::DATA => {
                    received.fetch_add(length, std::sync::atomic::Ordering::SeqCst);
                    continue;
                }
                _ => continue,
            };
            let _ = answers.send(answer);
        }
    });
    tokio::spawn(async move {
        let mut opening = tokio::time::interval(WRITE_WINDOW / 4);
        loop {
            let frame = tokio::select! {
                answer = to_send.recv() => match answer {
                    Some(answer) => answer,
                    None => return,
                },
                // The stream's window and the connection's, so neither closes for good.
                _ = opening.tick() => {
                    let mut both = h2::frame(WINDOW_UPDATE, 0, 1, &step.to_be_bytes());
                    both.extend(h2::frame(WINDOW_UPDATE, 0, 0, &step.to_be_bytes()));
                    both
                }
            };
            if writer.write_all(&frame).await.is_err() {
                return;
            }
        }
    });
    (reading, data)
}

/// A body that waits on its source for a moment before every chunk is still judged by the time it
/// waits for its peer. An HTTP/2 peer that opens its stream's window far below the floor, a
/// kilobyte at a time, is cut, though the body waits on its source in every window.
/// Verifies: SEC-writes-held-to-pace-floor, Q-2
#[tokio::test]
async fn a_body_that_waits_on_its_source_before_each_chunk_is_judged_by_its_peer_time() {
    let writing = spawn_writing();
    // A kilobyte four times a window: a sixteenth of the floor.
    let (reading, data) = slow_http2_peer(writing.port, "/drip", 1024).await;
    tokio::time::timeout(Duration::from_secs(30), reading)
        .await
        .expect("the slow peer's connection was kept")
        .expect("the reader");
    assert!(
        data.load(std::sync::atomic::Ordering::SeqCst) > 0,
        "the peer took nothing: the window never opened"
    );
    let told = writing.told.lock().unwrap();
    assert_eq!(told.len(), 1, "one cut");
    assert_eq!(told[0].2, opamp::server::listen::StalledWrite::Response);
}

/// The last slice of an HTTP/2 body is held to the floor as every slice before it. A body of one
/// slice is that last slice from the start. Its peer opens the stream's window a byte at a time,
/// far below the floor, and its connection is cut. hyper hands a slice to h2 once the window has
/// room for one byte of it, and the body ends there. Unmeasured beyond that, the slice would wait
/// in h2 for a window the peer never opens.
/// Verifies: SEC-writes-held-to-pace-floor, Q-2
#[tokio::test]
async fn the_last_slice_of_an_http2_body_its_peer_opens_a_byte_at_a_time_is_cut() {
    let writing = spawn_writing();
    let (reading, data) = slow_http2_peer(writing.port, "/slice", 1).await;
    tokio::time::timeout(Duration::from_secs(30), reading)
        .await
        .expect("the connection of a slice that waits in h2 was kept")
        .expect("the reader");
    assert!(
        data.load(std::sync::atomic::Ordering::SeqCst) > 0,
        "the peer took nothing: the window never opened"
    );
    let told = writing.told.lock().unwrap();
    assert_eq!(told.len(), 1, "one cut");
    assert_eq!(told[0].2, opamp::server::listen::StalledWrite::Response);
}
