//! The listener an OpAMP endpoint is served on (DEV-six-crates-tokio-axum-zeroize): the bound on connection setup, the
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
/// Verifies: DEV-six-crates-tokio-axum-zeroize, SEC-tls13-bounded-input-capped-waits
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

/// A peer that opens a connection to a TLS listener and never starts its handshake is hung up on
/// at the handshake deadline. The bound on the first request stays at its 30 seconds, so the
/// deadline alone can end the connection within the wait below.
/// Verifies: SEC-tls13-bounded-input-capped-waits, Q-2
#[tokio::test]
async fn a_peer_silent_in_the_tls_handshake_is_hung_up_on() {
    use opamp::server::listen::{HEADER_READ_TIMEOUT, TLS_HANDSHAKE_TIMEOUT};

    // timed: the deadline is the constant the test decides; the wait gives it five seconds more.
    let within = TLS_HANDSHAKE_TIMEOUT + Duration::from_secs(5);
    assert!(
        within < HEADER_READ_TIMEOUT,
        "the first-request bound would end it too"
    );
    let pki = Pki::new();
    opamp::tls::install_ring_provider();
    let tls = ServerTls {
        identity: pki.issue("localhost"),
        client_auth: ClientAuth::None,
    }
    .rustls_config()
    .expect("server config");
    let (listener, port) = bind();
    let handle = Handle::new();
    spawn(Listener::new(listener, handle.clone()).with_tls(tls));

    let mut socket = TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("connect");
    let mut buffer = Vec::new();
    let closed = tokio::time::timeout(within, socket.read_to_end(&mut buffer)).await;
    assert!(closed.is_ok(), "the listener left a silent handshake open");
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

    let session = websocket(port).await;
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
/// Verifies: DEV-six-crates-tokio-axum-zeroize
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
/// Verifies: DEV-six-crates-tokio-axum-zeroize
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
        identity,
        client_auth: ClientAuth::None,
    }
    .rustls_config()
    .expect_err("no key");
    assert!(error.starts_with("the TLS key:"), "{error}");
}

/// A client that offers TLS 1.2 alone never completes the handshake: the listener speaks TLS 1.3
/// and nothing older. The client is built from the full ring provider, which still has its TLS 1.2
/// suites, so the refusal is the listener's.
/// Verifies: DEV-six-crates-tokio-axum-zeroize, SEC-tls13-bounded-input-capped-waits, CLT-modes-and-gateway, Q-3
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
/// Verifies: SEC-tls13-bounded-input-capped-waits, Q-1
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
/// Verifies: SEC-tls13-bounded-input-capped-waits, DEV-six-crates-tokio-axum-zeroize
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
/// Verifies: DEV-six-crates-tokio-axum-zeroize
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
/// Verifies: SEC-tls13-bounded-input-capped-waits, DEV-six-crates-tokio-axum-zeroize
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
