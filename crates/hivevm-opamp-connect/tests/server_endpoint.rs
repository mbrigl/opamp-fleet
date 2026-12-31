//! The endpoint's contract, against a handler that does the least it can: it echoes each report's
//! `instance_uid`, refuses what it is told to, pushes whatever its outbound channel carries, and
//! cuts a connection when told to.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::http::StatusCode;
use futures_util::{SinkExt, StreamExt};
use hivevm_opamp::frame;
use hivevm_opamp::proto::{AgentToServer, ServerToAgent};
use hivevm_opamp_connect::server::{
    Handler, Outbound, Rejection, Reply, RequestInfo, Settings, Transport, Transports, Unreadable,
};
use prost::Message as _;
use tokio::sync::{mpsc, watch, Notify};
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::Message;

const LIMIT: usize = 4096;

struct Pushes {
    items: mpsc::Receiver<ServerToAgent>,
    /// The test's cut. It ends only a send or a close frame that waits for the peer: an idle
    /// session keeps taking pushes, so the cut meets the next send that waits, and a message is
    /// always in flight when it lands.
    cut: watch::Receiver<bool>,
    /// Told each time the session waits for the cut, which it does only while a send waits.
    waiting: Arc<Notify>,
}

/// Resolves once the test cuts the connection; never, while it holds the sender and has not.
async fn cut_off(cut: &mut watch::Receiver<bool>) {
    if cut.wait_for(|cut| *cut).await.is_err() {
        std::future::pending::<()>().await;
    }
}

impl Outbound for Pushes {
    type Item = ServerToAgent;

    async fn next(&mut self) -> Option<ServerToAgent> {
        self.items.recv().await
    }

    /// The session asks for the cut only once a send waits for the peer: `send_or_cut` polls the
    /// send first, in a `biased` select, so a send that goes through at once is never raced
    /// against the cut. The cut test relies on that order; without it, this would be told for a
    /// send that was about to go through. A send pending once is not proof that the peer's
    /// buffers are full: the test decides that a waiting send ends on a cut.
    async fn cut(&mut self) {
        self.waiting.notify_one();
        cut_off(&mut self.cut).await;
    }
}

#[derive(Default)]
struct Echo {
    /// Hands each WebSocket connection's push sender to the test.
    pushers: Mutex<Vec<mpsc::Sender<ServerToAgent>>>,
    /// Hands each WebSocket connection's cut to the test.
    cutters: Mutex<Vec<watch::Sender<bool>>>,
    /// Told when a session waits for its cut: a send of it waits for the peer.
    waiting: Arc<Notify>,
    closed: Mutex<Vec<Transport>>,
    /// What the endpoint reported as not put on the wire.
    unsent: Mutex<Vec<ServerToAgent>>,
}

struct Conn {
    transport: Transport,
}

impl Handler for Echo {
    type Connection = Conn;
    type Outbound = Pushes;

    fn on_connecting(
        &self,
        request: &RequestInfo<'_>,
    ) -> Result<(Conn, Option<Pushes>), Rejection> {
        if request.headers.contains_key("x-refuse") {
            return Err(Rejection {
                status: StatusCode::UNAUTHORIZED,
                headers: vec![(
                    axum::http::header::WWW_AUTHENTICATE,
                    axum::http::HeaderValue::from_static("Bearer"),
                )],
                message: "refused".to_string(),
            });
        }
        let outbound = (request.transport == Transport::WebSocket).then(|| {
            let (tx, items) = mpsc::channel(4);
            self.pushers.lock().unwrap().push(tx);
            let (cutter, cut) = watch::channel(false);
            self.cutters.lock().unwrap().push(cutter);
            Pushes {
                items,
                cut,
                waiting: self.waiting.clone(),
            }
        });
        Ok((
            Conn {
                transport: request.transport,
            },
            outbound,
        ))
    }

    async fn on_message(&self, _: &mut Conn, message: AgentToServer) -> Reply {
        if message.sequence_num == 99 {
            return Reply::Refuse(StatusCode::BAD_GATEWAY, "no upstream".to_string());
        }
        if message.sequence_num == 7 {
            return Reply::Nothing;
        }
        if message.sequence_num == 50 {
            // A reply past the limit, which the endpoint never puts on the wire.
            return Reply::Send(ServerToAgent {
                instance_uid: message.instance_uid,
                error_response: Some(hivevm_opamp::proto::ServerErrorResponse {
                    error_message: "x".repeat(LIMIT),
                    ..Default::default()
                }),
                ..Default::default()
            });
        }
        Reply::Send(ServerToAgent {
            instance_uid: message.instance_uid,
            ..Default::default()
        })
    }

    fn on_outbound(&self, _: &mut Conn, item: ServerToAgent) -> Vec<ServerToAgent> {
        vec![item]
    }

    fn on_unreadable(&self, _: &mut Conn, _: &Unreadable) -> Reply {
        Reply::Send(ServerToAgent {
            instance_uid: b"unreadable".to_vec(),
            ..Default::default()
        })
    }

    fn on_closed(&self, connection: Conn) {
        self.closed.lock().unwrap().push(connection.transport);
    }

    fn on_unsent(&self, message: &ServerToAgent) {
        self.unsent.lock().unwrap().push(message.clone());
    }
}

async fn serve(settings: Settings) -> (SocketAddr, Arc<Echo>) {
    let handler = Arc::new(Echo::default());
    let app = hivevm_opamp_connect::server::router(handler.clone(), settings);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move { axum::serve(listener, app).await });
    (addr, handler)
}

fn report(uid: &[u8], sequence_num: u64) -> AgentToServer {
    AgentToServer {
        instance_uid: uid.to_vec(),
        sequence_num,
        ..Default::default()
    }
}

/// The workspace builds reqwest without a TLS provider of its own (SEC-tls13-transports-bounded);
/// install the one every binary installs, once, even though these exchanges are plaintext.
fn client() -> reqwest::Client {
    hivevm_tls::install_ring_provider();
    reqwest::Client::new()
}

async fn post(addr: SocketAddr, path: &str, body: Vec<u8>) -> reqwest::Response {
    client()
        .post(format!("http://{addr}{path}"))
        .header("Content-Type", "application/x-protobuf")
        .body(body)
        .send()
        .await
        .expect("post")
}

async fn next_reply<S>(socket: &mut S) -> Message
where
    S: StreamExt<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin,
{
    tokio::time::timeout(Duration::from_secs(5), socket.next())
        .await
        .expect("a message in time")
        .expect("an open socket")
        .expect("a message")
}

fn decoded(message: Message) -> ServerToAgent {
    let Message::Binary(data) = message else {
        panic!("expected a binary frame, got {message:?}");
    };
    frame::decode(&data, LIMIT).expect("a framed ServerToAgent")
}

// Verifies: DEV-communication-libraries-count-senders
#[tokio::test]
async fn a_plain_http_exchange_is_answered_by_the_handler() {
    let (addr, handler) = serve(Settings::new(LIMIT)).await;
    let response = post(addr, "/v1/opamp", report(b"agent-a", 1).encode_to_vec()).await;
    assert_eq!(response.status(), 200);
    assert_eq!(response.headers()["content-type"], "application/x-protobuf");
    let length = response.headers()["content-length"].clone();
    let body = response.bytes().await.expect("body");
    assert_eq!(length, body.len().to_string(), "the length is announced");
    let reply = ServerToAgent::decode(body).expect("protobuf");
    assert_eq!(reply.instance_uid, b"agent-a");
    assert_eq!(*handler.closed.lock().unwrap(), [Transport::Http]);
    assert!(
        handler.unsent.lock().unwrap().is_empty(),
        "the reply was sent"
    );
}

/// A reply past the limit is answered `500` and never put on the wire, and the handler is told it
/// was not sent, so what it carried can wait for the next exchange.
// Verifies: SRV-instances-share-one-database
#[tokio::test]
async fn a_plain_http_reply_past_the_limit_is_reported_unsent() {
    let (addr, handler) = serve(Settings::new(LIMIT)).await;
    let response = post(addr, "/v1/opamp", report(b"agent-a", 50).encode_to_vec()).await;
    assert_eq!(response.status(), 500);
    let unsent = handler.unsent.lock().unwrap().clone();
    assert_eq!(unsent.len(), 1, "the oversized reply is reported");
    assert_eq!(unsent[0].instance_uid, b"agent-a");
}

// Verifies: DEV-communication-libraries-count-senders
#[tokio::test]
async fn plain_http_refusals_and_empty_replies_keep_their_shape() {
    let (addr, _) = serve(Settings::new(LIMIT)).await;
    let refused = post(addr, "/v1/opamp", report(b"a", 99).encode_to_vec()).await;
    assert_eq!(refused.status(), 502);
    assert_eq!(refused.text().await.expect("text"), "no upstream");

    let nothing = post(addr, "/v1/opamp", report(b"a", 7).encode_to_vec()).await;
    assert_eq!(nothing.status(), 200, "an exchange always has a response");
    let reply = ServerToAgent::decode(nothing.bytes().await.expect("body")).expect("protobuf");
    assert_eq!(reply, ServerToAgent::default());

    let unreadable = post(addr, "/v1/opamp", vec![0xff, 0xff, 0xff]).await;
    let reply = ServerToAgent::decode(unreadable.bytes().await.expect("body")).expect("protobuf");
    assert_eq!(reply.instance_uid, b"unreadable");
}

// Verifies: DEV-communication-libraries-count-senders
#[tokio::test]
async fn the_body_rules_are_the_specifications() {
    let (addr, _) = serve(Settings::new(LIMIT)).await;
    let wrong_type = client()
        .post(format!("http://{addr}/v1/opamp"))
        .header("Content-Type", "application/json")
        .body("{}")
        .send()
        .await
        .expect("post");
    assert_eq!(wrong_type.status(), 415);

    let too_big = post(addr, "/v1/opamp", vec![0u8; LIMIT + 1]).await;
    assert_eq!(too_big.status(), 413);

    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    std::io::Write::write_all(&mut gzip, &report(b"zipped", 1).encode_to_vec()).expect("gzip");
    let zipped = client()
        .post(format!("http://{addr}/v1/opamp"))
        .header("Content-Type", "application/x-protobuf")
        .header("Content-Encoding", "gzip")
        .body(gzip.finish().expect("gzip"))
        .send()
        .await
        .expect("post");
    assert_eq!(zipped.status(), 200, "gzip is a MUST");
    let reply = ServerToAgent::decode(zipped.bytes().await.expect("body")).expect("protobuf");
    assert_eq!(reply.instance_uid, b"zipped");
}

// Verifies: DEV-communication-libraries-count-senders
#[tokio::test]
async fn a_refused_connection_gets_the_handlers_status_and_headers() {
    let (addr, _) = serve(Settings::new(LIMIT)).await;
    let refused = client()
        .post(format!("http://{addr}/v1/opamp"))
        .header("Content-Type", "application/x-protobuf")
        .header("x-refuse", "1")
        .body(report(b"a", 1).encode_to_vec())
        .send()
        .await
        .expect("post");
    assert_eq!(refused.status(), 401);
    assert_eq!(refused.headers()["www-authenticate"], "Bearer");
}

// Verifies: DEV-communication-libraries-count-senders
#[tokio::test]
async fn a_websocket_carries_replies_and_pushes() {
    let (addr, handler) = serve(Settings::new(LIMIT)).await;
    let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/v1/opamp"))
        .await
        .expect("connect");
    socket
        .send(Message::Binary(
            frame::encode_within(&report(b"agent-b", 1), LIMIT)
                .expect("frame")
                .into(),
        ))
        .await
        .expect("send");
    assert_eq!(
        decoded(next_reply(&mut socket).await).instance_uid,
        b"agent-b"
    );

    // A refusal on a WebSocket sends nothing and keeps the connection; the next reply proves it.
    for sequence_num in [99, 7, 2] {
        socket
            .send(Message::Binary(
                frame::encode_within(&report(b"agent-b", sequence_num), LIMIT)
                    .expect("frame")
                    .into(),
            ))
            .await
            .expect("send");
    }
    assert_eq!(
        decoded(next_reply(&mut socket).await).instance_uid,
        b"agent-b"
    );

    // The outbound side reaches the peer without being asked.
    let pusher = handler.pushers.lock().unwrap()[0].clone();
    pusher
        .send(ServerToAgent {
            instance_uid: b"pushed".to_vec(),
            ..Default::default()
        })
        .await
        .expect("push");
    assert_eq!(
        decoded(next_reply(&mut socket).await).instance_uid,
        b"pushed"
    );

    // And when it ends, the connection does.
    drop(pusher);
    handler.pushers.lock().unwrap().clear();
    assert!(matches!(next_reply(&mut socket).await, Message::Close(_)));
    // The close callback runs as the session ends, after the frame the client read.
    tokio::time::timeout(Duration::from_secs(10), async {
        while handler.closed.lock().unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the close callback ran");
    assert_eq!(*handler.closed.lock().unwrap(), [Transport::WebSocket]);
}

/// A session blocked in a send to a peer that reads nothing ends once its outbound side cuts it:
/// the message in flight is reported unsent, and the connection closes.
/// Verifies: CLT-modes-and-gateway-bounds, SEC-tls13-transports-bounded, Q-2
#[tokio::test]
async fn a_send_blocked_on_a_peer_that_reads_nothing_ends_when_the_connection_is_cut() {
    const LARGE: usize = 1 << 20;
    let (addr, handler) = serve(Settings::new(LARGE)).await;
    // The peer connects and then reads nothing at all.
    let (_socket, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/v1/opamp"))
        .await
        .expect("connect");
    let pusher = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Some(pusher) = handler.pushers.lock().unwrap().first() {
                break pusher.clone();
            }
            // timed: the poll's own pace while the endpoint accepts the connection.
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the connection is accepted");
    let push = ServerToAgent {
        instance_uid: b"pushed".to_vec(),
        error_response: Some(hivevm_opamp::proto::ServerErrorResponse {
            error_message: "x".repeat(LARGE / 4),
            ..Default::default()
        }),
        ..Default::default()
    };
    // The session takes each push off its queue of four as soon as its send goes through. Once
    // the socket's buffers are full, a send waits for the peer, and only then does the session
    // wait for its cut as well. A send may wait a moment and still go through, as the system moves
    // bytes on to the peer's buffer; so the pushes go on after the cut, until the session is gone.
    // The cut lands on the first send that waits after it, which then never goes through.
    let pushing = async {
        while pusher.send(push.clone()).await.is_ok() {}
        std::future::pending::<()>().await;
    };
    let cut_and_closed = async {
        handler.waiting.notified().await;
        assert!(handler.closed.lock().unwrap().is_empty(), "not closed yet");
        handler.cutters.lock().unwrap()[0]
            .send(true)
            .expect("the session holds its cut");
        while handler.closed.lock().unwrap().is_empty() {
            // timed: the poll's own pace while the cut session ends.
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(30), async {
        tokio::select! {
            () = pushing => {}
            () = cut_and_closed => {}
        }
    })
    .await
    .expect("the cut session closes while its peer still reads nothing");
    assert_eq!(*handler.closed.lock().unwrap(), [Transport::WebSocket]);
    let unsent = handler.unsent.lock().unwrap();
    assert_eq!(unsent.len(), 1, "the message in flight is reported unsent");
    assert_eq!(unsent[0].instance_uid, b"pushed");
}

/// The close frames the endpoint sends of its own accord.
#[derive(Clone, Copy, Debug)]
enum Close {
    /// `1001`, at a shutdown.
    Away,
    /// `1008`, for a message below its pace.
    Policy,
    /// `1009`, for a message past the limit.
    Size,
}

/// The window of the read floor in the `1008` case: long enough that the peer can time its pings
/// within it.
const POLICY_WINDOW: Duration = Duration::from_secs(2);

/// A connection to `addr` whose receive buffer is small, upgraded on the OpAMP endpoint by hand.
async fn reluctant_websocket(addr: SocketAddr) -> tokio::net::TcpStream {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    let socket = tokio::net::TcpSocket::new_v4().expect("socket");
    socket.set_recv_buffer_size(4096).expect("receive buffer");
    let mut socket = socket.connect(addr).await.expect("connect");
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
    socket
}

/// Pings of `bytes` in all, enough to fill every buffer between the session and a peer that
/// reads none of its pongs: the session's next send waits for the peer.
async fn flood_pings(socket: &mut tokio::net::TcpStream, bytes: usize) {
    use tokio::io::AsyncWriteExt as _;
    // Masked Pings carrying 125 bytes each.
    let mut ping = vec![0x89, 0x80 | 125, 1, 2, 3, 4];
    ping.extend(std::iter::repeat_n(5u8, 125));
    let pings: Vec<u8> = std::iter::repeat_n(ping, bytes / 131).flatten().collect();
    socket.write_all(&pings).await.expect("pings");
}

/// What fills the buffers of a listener whose send buffer is small, in far less than a window of
/// either floor.
const SMALL_FLOOD: usize = 512 * 1024;

/// An endpoint served for one close case.
struct Served {
    addr: SocketAddr,
    handler: Arc<Echo>,
    handle: hivevm_transport::server::listen::Handle,
    /// How many connections the listener cut below the write floor.
    stalled: Arc<Mutex<usize>>,
}

/// Serves [`Echo`] on a listener, its floor over `window` when one is stated, and counts the
/// connections it cut below the write floor.
fn listen(window: Option<Duration>) -> Served {
    let handler = Arc::new(Echo::default());
    // A small send buffer, which accepted connections inherit, so a short flood fills it.
    let socket = tokio::net::TcpSocket::new_v4().expect("socket");
    socket.set_send_buffer_size(32 * 1024).expect("send buffer");
    socket
        .bind(SocketAddr::from(([127, 0, 0, 1], 0)))
        .expect("bind");
    let listener = socket.listen(64).expect("listen").into_std().expect("std");
    let addr = listener.local_addr().expect("addr");
    let handle = hivevm_transport::server::listen::Handle::new();
    let stalled = Arc::new(Mutex::new(0));
    let counted = stalled.clone();
    let mut listener = hivevm_transport::server::listen::Listener::new(listener, handle.clone())
        .telling_stalled_writes(move |_, _, _| *counted.lock().unwrap() += 1);
    if let Some(window) = window {
        listener = listener.with_pace(window, 1024);
    }
    tokio::spawn(listener.serve(hivevm_opamp_connect::server::router(
        handler.clone(),
        Settings::new(LIMIT),
    )));
    Served {
        addr,
        handler,
        handle,
        stalled,
    }
}

/// One close frame the endpoint sends of its own accord waits behind pongs its peer never reads,
/// until the outbound side cuts the connection; then the session ends.
async fn a_blocked_close_ends_when_cut(close: Close) {
    use tokio::io::AsyncWriteExt as _;
    let Served {
        addr,
        handler,
        handle,
        stalled,
    } = match close {
        // A shutdown asks the sessions of a listener to close, and its write floor is the one
        // of the record: a minute, which this case never reaches.
        Close::Away => listen(None),
        // The read floor is the listener's, and its write floor is as short.
        Close::Policy => listen(Some(POLICY_WINDOW)),
        // No listener: neither floor holds.
        Close::Size => {
            let (addr, handler) = serve(Settings::new(LIMIT)).await;
            Served {
                addr,
                handler,
                handle: hivevm_transport::server::listen::Handle::new(),
                stalled: Arc::default(),
            }
        }
    };
    let mut socket = reluctant_websocket(addr).await;
    let upgraded = tokio::time::Instant::now();
    match close {
        Close::Away => {
            // Far more than the listener's receive buffer holds, so the session has read most of
            // it, and its pongs wait, before the shutdown reaches it. Its write floor is a minute.
            flood_pings(&mut socket, 8 << 20).await;
            handle.graceful_shutdown(None);
        }
        Close::Policy => {
            // The first fragment of a message, masked and whole, and no fragment after it: a
            // message in flight that is still in flight at the read floor's second check, two
            // windows on. The pings come half a window before the second check. The write floor
            // counts from the first waiting pong, so it ends the connection a whole window after
            // the pings at the earliest: half a window after the `1008` waits.
            socket
                .write_all(&[0x02, 0x83, 1, 2, 3, 4, 9, 9, 9])
                .await
                .expect("first fragment");
            // timed: the pings are placed between the read floor's two checks.
            tokio::time::sleep_until(upgraded + POLICY_WINDOW * 3 / 2).await;
            flood_pings(&mut socket, SMALL_FLOOD).await;
        }
        Close::Size => {
            // No listener bounds the send buffer here, and no floor ends the session.
            flood_pings(&mut socket, 8 << 20).await;
            // A masked binary frame announcing a megabyte, past the limit.
            socket
                .write_all(&[0x82, 0xFF, 0, 0, 0, 0, 0, 0x10, 0, 0, 1, 2, 3, 4])
                .await
                .expect("frame header");
        }
    }
    tokio::time::timeout(Duration::from_secs(30), handler.waiting.notified())
        .await
        .unwrap_or_else(|_| panic!("{close:?}: the close frame never waited for the peer"));
    assert!(
        handler.closed.lock().unwrap().is_empty(),
        "{close:?}: closed"
    );

    handler.cutters.lock().unwrap()[0]
        .send(true)
        .expect("the session holds its cut");
    tokio::time::timeout(Duration::from_secs(10), async {
        while handler.closed.lock().unwrap().is_empty() {
            // timed: the poll's own pace while the cut session ends.
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{close:?}: the cut session was kept"));
    assert_eq!(
        *stalled.lock().unwrap(),
        0,
        "{close:?}: the write floor ended the session, not the cut"
    );
    drop(socket);
}

/// Each close frame the endpoint sends of its own accord, `1001`, `1008` and `1009`, races the
/// application's cut: one its peer does not take ends nothing once the connection is cut.
///
/// Not on Windows: there the system tunes both ends' buffers up while the peer reads nothing, and
/// in CI run 46851920519 they took the 8 MiB of pongs and the `1001` whole, so the close frame
/// never waited. On Windows the race of a waiting close frame against the cut is then decided by
/// one unit test on an in-memory socket of fixed size:
/// `a_1009_close_at_decode_its_peer_does_not_take_ends_when_the_connection_is_cut`. It decides
/// `close_or_cut`, which all three closes share. The `1001` and `1008` call sites are then not
/// tested on Windows.
/// Verifies: SEC-tls13-transports-bounded, Q-2
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[cfg_attr(
    windows,
    ignore = "Windows tunes its socket buffers up until they hold the pongs and the close frame"
)]
async fn a_close_frame_blocked_on_a_peer_that_reads_nothing_ends_when_the_connection_is_cut() {
    for close in [Close::Away, Close::Policy, Close::Size] {
        a_blocked_close_ends_when_cut(close).await;
    }
}

// Verifies: DEV-communication-libraries-count-senders
#[tokio::test]
async fn an_oversized_websocket_message_is_closed_with_1009() {
    let (addr, _) = serve(Settings::new(LIMIT)).await;
    let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/v1/opamp"))
        .await
        .expect("connect");
    socket
        .send(Message::Binary(vec![0u8; LIMIT * 2].into()))
        .await
        .expect("send");
    let Message::Close(Some(close)) = next_reply(&mut socket).await else {
        panic!("expected a close frame");
    };
    assert_eq!(close.code, CloseCode::Size);
}

/// The endpoint refuses an oversized message by its frame header, so most of the message is still
/// unread when it closes. It closes the connection gracefully all the same: the peer reads the
/// `1009` close and then the end of the stream, not a reset. A socket dropped with unread data is
/// reset, and on Windows the reset discards the close frame the peer has not read yet.
/// Verifies: SEC-tls13-transports-bounded
#[tokio::test]
async fn an_oversized_message_left_unread_is_answered_by_a_graceful_close() {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    let (addr, handler) = serve(Settings::new(LIMIT)).await;
    let (socket, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/v1/opamp"))
        .await
        .expect("connect");
    let mut tcp = socket.into_inner();
    let tokio_tungstenite::MaybeTlsStream::Plain(tcp) = &mut tcp else {
        panic!("a plain connection");
    };
    // One masked binary frame, many times the limit, with a zero mask: its payload goes as it is.
    let payload = 256 * LIMIT;
    let mut message = vec![0x82, 0x80 | 127];
    message.extend_from_slice(&(payload as u64).to_be_bytes());
    message.extend_from_slice(&[0; 4]);
    message.resize(message.len() + payload, 0);
    tcp.write_all(&message).await.expect("the message goes out");
    tcp.shutdown().await.expect("the client ends its side");
    let mut received = Vec::new();
    let read = tokio::time::timeout(Duration::from_secs(10), tcp.read_to_end(&mut received))
        .await
        .expect("the connection ends in time");
    assert!(
        read.is_ok(),
        "the connection ended by {read:?}, after {received:?}"
    );
    // A close frame from the server: unmasked, with the code 1009 first in its payload.
    assert!(
        received.len() >= 4 && received[0] == 0x88 && received[2..4] == 1009u16.to_be_bytes(),
        "expected the 1009 close, got {received:?}"
    );
    tokio::time::timeout(Duration::from_secs(10), async {
        while handler.closed.lock().unwrap().is_empty() {
            // timed: the poll's own pace while the session ends.
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the session ends");
}

// Verifies: DEV-communication-libraries-count-senders
#[tokio::test]
async fn a_websocket_only_endpoint_on_any_path_serves_no_plain_http() {
    let (addr, _) = serve(Settings {
        max_message_size: LIMIT,
        transports: Transports::WebSocketOnly,
        any_path: true,
    })
    .await;
    let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/anything"))
        .await
        .expect("any path upgrades");
    socket
        .send(Message::Binary(
            frame::encode_within(&report(b"c", 1), LIMIT)
                .expect("frame")
                .into(),
        ))
        .await
        .expect("send");
    assert_eq!(decoded(next_reply(&mut socket).await).instance_uid, b"c");

    let post = post(addr, "/v1/opamp", report(b"c", 1).encode_to_vec()).await;
    assert_eq!(post.status(), 405, "no plain-HTTP transport here");
}
