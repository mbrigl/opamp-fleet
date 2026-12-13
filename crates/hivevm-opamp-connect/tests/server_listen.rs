//! `hivevm-opamp-connect`'s endpoint on the listener of `hivevm-transport`
//! (DEV-ten-crates-drivers-apart §6): the WebSocket sessions under the cap and in a drain, and the
//! pace floors on WebSocket messages and writes. The tests that reach only plain routes are in
//! `hivevm-transport`'s tests, under their names (DEV-ten-crates-drivers-apart §28).

use std::net::SocketAddr;
use std::time::Duration;

use axum::routing::get;
use axum::Router;
use hivevm_tls::Identity;
use hivevm_transport::server::listen::{ClientAuth, Handle, Listener, ServerTls};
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

fn bind() -> (std::net::TcpListener, u16) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    (listener, port)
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

/// A WebSocket session keeps the place of the cap its connection took for as long as it lives: at
/// a cap of one, the next peer is closed on accept while the session is open, and is served once
/// the session has ended.
/// Verifies: SEC-tls13-bounded-input-capped-waits, Q-2
#[tokio::test]
async fn a_websocket_session_holds_its_place_of_the_cap() {
    let (listener, port) = bind();
    let router = hivevm_opamp_connect::server::router(
        std::sync::Arc::new(Silent),
        hivevm_opamp_connect::server::Settings::new(1 << 20),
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
        .merge(hivevm_opamp_connect::server::router(
            std::sync::Arc::new(Silent),
            hivevm_opamp_connect::server::Settings::new(1 << 20),
        ));
    let listener = Listener::new(listener, Handle::new()).with_pace(window, FLOOR);
    tokio::spawn(async move { listener.serve(router).await.expect("serve") });
    port
}

/// An OpAMP handler that answers nothing and pushes nothing.
struct Silent;

struct Never;

impl hivevm_opamp_connect::server::Outbound for Never {
    type Item = ();
    async fn next(&mut self) -> Option<()> {
        std::future::pending().await
    }
}

impl hivevm_opamp_connect::server::Handler for Silent {
    type Connection = ();
    type Outbound = Never;

    fn on_connecting(
        &self,
        _request: &hivevm_opamp_connect::server::RequestInfo<'_>,
    ) -> Result<((), Option<Never>), hivevm_opamp_connect::server::Rejection> {
        Ok(((), None))
    }

    async fn on_message(
        &self,
        _connection: &mut (),
        _message: hivevm_opamp::proto::AgentToServer,
    ) -> hivevm_opamp_connect::server::Reply {
        hivevm_opamp_connect::server::Reply::Nothing
    }

    fn on_outbound(
        &self,
        _connection: &mut (),
        _item: (),
    ) -> Vec<hivevm_opamp::proto::ServerToAgent> {
        Vec::new()
    }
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
/// Verifies: SEC-tls13-bounded-input-capped-waits, DEV-ten-crates-drivers-apart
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
/// Verifies: DEV-ten-crates-drivers-apart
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

impl hivevm_opamp_connect::server::Handler for Stuck {
    type Connection = ();
    type Outbound = Never;

    fn on_connecting(
        &self,
        _request: &hivevm_opamp_connect::server::RequestInfo<'_>,
    ) -> Result<((), Option<Never>), hivevm_opamp_connect::server::Rejection> {
        Ok(((), None))
    }

    async fn on_message(
        &self,
        _connection: &mut (),
        _message: hivevm_opamp::proto::AgentToServer,
    ) -> hivevm_opamp_connect::server::Reply {
        let _flag = CutFlag(self.0.clone());
        self.1.store(true, std::sync::atomic::Ordering::SeqCst);
        std::future::pending().await
    }

    fn on_outbound(
        &self,
        _connection: &mut (),
        _item: (),
    ) -> Vec<hivevm_opamp::proto::ServerToAgent> {
        Vec::new()
    }
}

/// A WebSocket session outlives the HTTP connection it was upgraded from, so the drain must reach
/// it separately: one stuck in its handler is cut at the drain's deadline, and `serve` returns only
/// once it is — whatever follows a listener's shutdown sees no session still at work.
///
/// Verifies: SEC-tls13-bounded-input-capped-waits, DEV-ten-crates-drivers-apart
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_drain_cuts_a_stuck_websocket_session_at_its_deadline() {
    use futures_util::SinkExt;

    let cut = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let entered = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (listener, port) = bind();
    let router = hivevm_opamp_connect::server::router(
        std::sync::Arc::new(Stuck(cut.clone(), entered.clone())),
        hivevm_opamp_connect::server::Settings::new(1 << 20),
    );
    let handle = Handle::new();
    let serving = tokio::spawn(Listener::new(listener, handle.clone()).serve(router));

    let (mut socket, _) =
        tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}/v1/opamp"))
            .await
            .expect("connect");
    let report = hivevm_opamp::frame::encode_within(
        &hivevm_opamp::proto::AgentToServer {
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
    let router = hivevm_opamp_connect::server::router(
        std::sync::Arc::new(Silent),
        hivevm_opamp_connect::server::Settings::new(1 << 20),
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
            let report = hivevm_opamp::frame::encode_within(
                &hivevm_opamp::proto::AgentToServer {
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
        last < window * 2 + hivevm_transport::server::listen::SPREAD_GRACE,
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
        window + hivevm_transport::server::listen::SPREAD_GRACE + Duration::from_secs(2),
        serving,
    )
    .await
    .expect("serve returns after the window and its grace")
    .expect("the serve task")
    .expect("serve");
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

impl hivevm_opamp_connect::server::Outbound for Waits {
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

impl hivevm_opamp_connect::server::Handler for Loud {
    type Connection = ();
    type Outbound = Waits;

    fn on_connecting(
        &self,
        _request: &hivevm_opamp_connect::server::RequestInfo<'_>,
    ) -> Result<((), Option<Waits>), hivevm_opamp_connect::server::Rejection> {
        Ok(((), Some(Waits(self.waited.clone()))))
    }

    async fn on_message(
        &self,
        _connection: &mut (),
        message: hivevm_opamp::proto::AgentToServer,
    ) -> hivevm_opamp_connect::server::Reply {
        hivevm_opamp_connect::server::Reply::Send(hivevm_opamp::proto::ServerToAgent {
            instance_uid: message.instance_uid,
            error_response: Some(hivevm_opamp::proto::ServerErrorResponse {
                error_message: "x".repeat(LOUD_REPLY),
                ..Default::default()
            }),
            ..Default::default()
        })
    }

    fn on_outbound(
        &self,
        _connection: &mut (),
        _item: (),
    ) -> Vec<hivevm_opamp::proto::ServerToAgent> {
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
        .merge(hivevm_opamp_connect::server::router(
            loud,
            hivevm_opamp_connect::server::Settings::new(1 << 20),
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
    serving: tokio::task::JoinHandle<Result<(), hivevm_transport::server::listen::ServeError>>,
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

/// A masked binary frame carrying one framed report.
fn report_frame(uid: u8) -> Vec<u8> {
    let report = hivevm_opamp::frame::encode_within(
        &hivevm_opamp::proto::AgentToServer {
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
    assert_eq!(
        told[0].2,
        hivevm_transport::server::listen::StalledWrite::WebSocket
    );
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
    assert_eq!(
        told[0].2,
        hivevm_transport::server::listen::StalledWrite::WebSocket
    );
}

/// Each cut is told to the application with the peer's address and the certificate it presented,
/// and with what fell below the floor: a response, or a WebSocket send.
/// Verifies: SEC-writes-held-to-pace-floor, Q-2
#[tokio::test]
async fn each_cut_is_told_to_the_application_with_the_peer() {
    use futures_util::SinkExt;

    hivevm_tls::install_ring_provider();
    let pki = Pki::new();
    let tls = ServerTls {
        ml_dsa_identity: None,
        identity: pki.issue("localhost"),
        client_auth: ClientAuth::Optional {
            ca_pem: pki.ca_pem.clone().into_bytes(),
        },
    }
    .rustls_config(true)
    .expect("server config");
    let (listener, port) = bind();
    let (listener, told) = held_to_the_write_floor(listener, Handle::new(), WRITE_WINDOW);
    let loud = std::sync::Arc::new(Loud::default());
    tokio::spawn(listener.with_tls(tls).serve(writing_router(loud.clone())));
    let agent = pki.issue("agent");
    let presented = hivevm_tls::first_certificate(&agent.cert_pem)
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
        assert_eq!(
            *write,
            hivevm_transport::server::listen::StalledWrite::Response
        );
    }
    drop(response);

    // A WebSocket session whose replies its peer does not read.
    let roots = hivevm_tls::root_store(pki.ca_pem.as_bytes()).expect("roots");
    let config = hivevm_tls::client_builder()
        .with_root_certificates(roots)
        .with_client_auth_cert(
            hivevm_tls::certificates(&agent.cert_pem).expect("chain"),
            hivevm_tls::private_key(&agent.key_pem).expect("key"),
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
            let report = hivevm_opamp::frame::encode_within(
                &hivevm_opamp::proto::AgentToServer {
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
    assert_eq!(
        *write,
        hivevm_transport::server::listen::StalledWrite::WebSocket
    );
}
