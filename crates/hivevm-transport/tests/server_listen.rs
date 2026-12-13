//! The listener a server serves its router on (DEV-ten-crates-drivers-apart §6): the bound on
//! connection setup, the client-certificate rules, what the handshake carries into a request, and
//! the pace floors on request bodies and responses. The tests that drive a WebSocket through
//! `hivevm-opamp-connect`'s endpoint on this listener are in `hivevm-opamp-connect`'s tests, under
//! their names (DEV-ten-crates-drivers-apart §28).

use std::net::SocketAddr;
use std::time::Duration;

use axum::extract::ConnectInfo;
use axum::routing::get;
use axum::{Extension, Router};
use hivevm_tls::Identity;
use hivevm_transport::server::listen::{ClientAuth, Handle, Listener, PeerCertificate, ServerTls};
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
            // timed: the poll's own pace while the listener takes or ends its connections.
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
    hivevm_tls::install_ring_provider();
    let tls = ServerTls {
        ml_dsa_identity: None,
        identity: pki.issue("localhost"),
        client_auth,
    }
    .rustls_config(true)
    .expect("server config");
    let (listener, port) = bind();
    spawn(Listener::new(listener, Handle::new()).with_tls(tls));
    port
}

fn client(pki: &Pki, identity: Option<&Identity>) -> reqwest::Client {
    hivevm_tls::install_ring_provider();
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
/// Verifies: DEV-ten-crates-drivers-apart, SEC-tls13-bounded-input-capped-waits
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
    hivevm_tls::install_ring_provider();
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
    hivevm_tls::install_ring_provider();
    let tls = ServerTls {
        ml_dsa_identity: None,
        identity: pki.issue("localhost"),
        client_auth: ClientAuth::None,
    }
    .rustls_config(true)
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
        Some(hivevm_transport::server::listen::H2_MAX_CONCURRENT_STREAMS)
    );
}

/// A plain listener puts the peer's address into the request, and no certificate.
#[tokio::test]
async fn a_plain_listener_carries_the_peer_and_no_certificate() {
    hivevm_tls::install_ring_provider();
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
/// Verifies: DEV-ten-crates-drivers-apart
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
/// Verifies: DEV-ten-crates-drivers-apart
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
    .rustls_config(true)
    .expect_err("no key");
    assert_eq!(error.to_string(), "the TLS key");
    assert!(
        std::error::Error::source(&error).is_some(),
        "the PEM's error is the source"
    );
}

/// A build without ML-DSA-65 refuses an ML-DSA identity before anything listens, with the text
/// naming the feature it needs (SEC-agent-plane-ml-dsa-chains §3); the capability is passed as
/// absent, as a default build's `hivevm-tls` answers (DEV-post-quantum-in-tls-pki §5). Without an
/// ML-DSA identity the listener serves as before.
/// Verifies: SEC-agent-plane-ml-dsa-chains, DEV-post-quantum-in-tls-pki
#[test]
fn without_ml_dsa_65_an_ml_dsa_identity_names_the_feature() {
    let pki = Pki::new();
    let error = ServerTls {
        identity: pki.issue("localhost"),
        client_auth: ClientAuth::None,
        ml_dsa_identity: Some(pki.issue("localhost")),
    }
    .rustls_config(false)
    .expect_err("no ML-DSA without ML-DSA-65")
    .to_string();
    assert_eq!(
        error,
        "the ML-DSA TLS certificate needs a build with the feature `post-quantum`"
    );
    ServerTls {
        identity: pki.issue("localhost"),
        client_auth: ClientAuth::None,
        ml_dsa_identity: None,
    }
    .rustls_config(false)
    .expect("a listener without an ML-DSA identity");
}

/// A client that offers TLS 1.2 alone never completes the handshake: the listener speaks TLS 1.3
/// and nothing older. The client holds every suite of ring, those of TLS 1.2 among them, so the
/// refusal is the listener's.
/// Verifies: DEV-ten-crates-drivers-apart, SEC-tls13-bounded-input-capped-waits, CLT-modes-and-gateway, Q-3
#[tokio::test]
async fn a_client_offering_only_tls_1_2_is_refused() {
    let pki = Pki::new();
    let port = spawn_tls(&pki, ClientAuth::None);
    let mut roots = rustls::RootCertStore::empty();
    for cert in hivevm_tls::certificates(pki.ca_pem.as_bytes()).expect("ca") {
        roots.add(cert).expect("anchor");
    }
    let old = rustls::ClientConfig::builder_with_provider(std::sync::Arc::new(
        rustls::crypto::CryptoProvider {
            cipher_suites: rustls::crypto::ring::ALL_CIPHER_SUITES.to_vec(),
            ..hivevm_tls::provider()
        },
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
    hivevm_tls::install_ring_provider();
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
    hivevm_tls::install_ring_provider();
    let tls = ServerTls {
        ml_dsa_identity: None,
        identity: pki.issue("localhost"),
        client_auth: ClientAuth::None,
    }
    .rustls_config(true)
    .expect("server config");
    let (listener, port) = bind();
    spawn(
        Listener::new(listener, Handle::new())
            .with_tls(tls)
            .with_max_new_connections_per_sec(1),
    );
    let ca = pki.ca_pem.clone();
    let connect = move || {
        let mut config = hivevm_tls::client_builder()
            .with_root_certificates(hivevm_tls::root_store(ca.as_bytes()).expect("roots"))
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
    hivevm_tls::install_ring_provider();
    let tls = ServerTls {
        ml_dsa_identity: None,
        identity: pki.issue("localhost"),
        client_auth: ClientAuth::None,
    }
    .rustls_config(true)
    .expect("server config");
    let (listener, port) = bind();
    spawn(
        Listener::new(listener, Handle::new())
            .with_tls(tls)
            .with_max_new_connections_per_sec(1),
    );
    let ca = pki.ca_pem.clone();
    let connect = move |preface: bool| {
        let mut config = hivevm_tls::client_builder()
            .with_root_certificates(hivevm_tls::root_store(ca.as_bytes()).expect("roots"))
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
/// Verifies: SEC-tls13-bounded-input-capped-waits, DEV-ten-crates-drivers-apart, Q-1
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
    assert!(
        matches!(
            error,
            hivevm_transport::server::listen::ServeError::Plaintext { .. }
        ),
        "{error}"
    );
    assert!(error.to_string().contains("without TLS"), "{error}");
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
    for _ in 0..hivevm_transport::server::listen::MAX_ANSWERED_PAST_THE_CAP {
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

/// A short floor, so the tests below take milliseconds rather than minutes.
const WINDOW: Duration = Duration::from_millis(300);
const FLOOR: u64 = 1024;

/// A plain listener held to the short floor, answering `/echo` with the length of the body it
/// read.
fn spawn_paced() -> u16 {
    spawn_paced_over(WINDOW)
}

/// [`spawn_paced`], its floor measured over `window`.
fn spawn_paced_over(window: Duration) -> u16 {
    let (listener, port) = bind();
    let router = Router::new().route(
        "/echo",
        axum::routing::post(|body: axum::body::Bytes| async move { body.len().to_string() }),
    );
    let listener = Listener::new(listener, Handle::new()).with_pace(window, FLOOR);
    tokio::spawn(async move { listener.serve(router).await.expect("serve") });
    port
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
            // timed: the peer's own pace, a byte four times a window, which the floor judges.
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
        // timed: the peer's own pace, four chunks a window, which the floor judges.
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
            hivevm_transport::server::listen::StalledWrite,
        )>,
    >,
>;

/// `/large` answers [`LARGE`] bytes at once; `/slice` answers half a [`SLICE`] at once; `/source`
/// answers a little, waits on its source for three windows, and answers a little more; `/drip`
/// answers many small chunks, each after a wait on its source.
fn writing_router() -> Router {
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

fn spawn_writing_on((listener, port): (std::net::TcpListener, u16), window: Duration) -> Writing {
    let handle = Handle::new();
    let (listener, told) = held_to_the_write_floor(listener, handle.clone(), window);
    tokio::spawn(listener.serve(writing_router()));
    Writing { port, handle, told }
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
    assert_eq!(
        told[0].2,
        hivevm_transport::server::listen::StalledWrite::Response
    );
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
    assert_eq!(
        told[0].2,
        hivevm_transport::server::listen::StalledWrite::Response
    );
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
    assert_eq!(
        told[0].2,
        hivevm_transport::server::listen::StalledWrite::Response
    );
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
    assert_eq!(
        told[0].2,
        hivevm_transport::server::listen::StalledWrite::Response
    );
}
