//! The paced WebSocket upgrade on a plain axum router served on the listener
//! (DEV-communication-libraries-count-senders §11): a route of its own upgrades through it, with no
//! protocol on top, and its sessions are held to the listener's floor and closed by its drain.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use hivevm_transport::server::listen::{Handle, Listener};
use hivevm_transport::server::upgrade::{Received, Upgrade};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;

// The tests run on real time: the session is served by the listener over TCP and hyper, and a
// paused clock would jump the floor's windows and the drain whenever every task waits on a socket,
// not on the peer's pace.

/// A short floor, so the tests take milliseconds rather than minutes.
// timed: the floor's window the listener holds, far longer than a step on a loaded machine.
const WINDOW: Duration = Duration::from_millis(300);
const FLOOR: u64 = 1024;

/// How long a step may take before only a defect explains it.
// timed: a deadline only a defect reaches.
const DEFECT: Duration = Duration::from_secs(10);

/// Upgrades through the paced upgrade and echoes every binary message. A request with an
/// `x-refuse` header is refused between the checks and the answer, with `403` and a
/// `Retry-After`. Counts the sessions that started.
async fn echo(started: Arc<AtomicUsize>, request: Request) -> Response {
    let upgrade = match Upgrade::check(request) {
        Ok(upgrade) => upgrade,
        Err(refusal) => return refusal,
    };
    if upgrade.headers().contains_key("x-refuse") {
        return (
            StatusCode::FORBIDDEN,
            [("retry-after", "7"), ("x-why", "refused by the route")],
            "not you",
        )
            .into_response();
    }
    upgrade.accept(1 << 20, move |socket| async move {
        let Some(mut socket) = socket else { return };
        started.fetch_add(1, Ordering::SeqCst);
        while let Some(received) = socket.next().await {
            match received {
                Received::Message(Message::Binary(data)) => {
                    if socket.send(Message::Binary(data)).await.is_err() {
                        return;
                    }
                }
                Received::Message(Message::Close(_)) | Received::Failed(_) => return,
                Received::Closing(frame) => {
                    socket.close(Some(frame), std::future::pending()).await;
                    return;
                }
                _ => {}
            }
        }
    })
}

/// A plain listener held to the short floor, serving [`echo`] on `/ws`: its port, its handle, the
/// count of started sessions and the task that serves it.
fn spawn() -> (
    u16,
    Handle,
    Arc<AtomicUsize>,
    tokio::task::JoinHandle<Result<(), hivevm_transport::server::listen::ServeError>>,
) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let started = Arc::new(AtomicUsize::new(0));
    let router = Router::new().route(
        "/ws",
        get({
            let started = started.clone();
            move |request: Request| echo(started.clone(), request)
        }),
    );
    let handle = Handle::new();
    let listener = Listener::new(listener, handle.clone()).with_pace(WINDOW, FLOOR);
    let serving = tokio::spawn(async move { listener.serve(router).await });
    (port, handle, started, serving)
}

/// Sends an upgrade request for `/ws` with `extra` header lines, and gives back the connection and
/// the head of the answer.
async fn upgrade(port: u16, extra: &str) -> (TcpStream, String) {
    let mut socket = TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("connect");
    let request = format!(
        "GET /ws HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\n\
         Connection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
         Sec-WebSocket-Version: 13\r\n{extra}\r\n"
    );
    socket.write_all(request.as_bytes()).await.expect("upgrade");
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        tokio::time::timeout(DEFECT, socket.read_exact(&mut byte))
            .await
            .expect("an answer in time")
            .expect("the answer");
        head.push(byte[0]);
    }
    (socket, String::from_utf8_lossy(&head).to_lowercase())
}

/// Upgrades a raw connection on `/ws`.
async fn websocket(port: u16) -> TcpStream {
    let (socket, head) = upgrade(port, "").await;
    assert!(head.starts_with("http/1.1 101"), "no upgrade: {head}");
    socket
}

/// What the peer heard from the session within a time, pongs aside.
#[derive(Debug, PartialEq, Eq)]
enum Heard {
    /// A close frame with this code.
    Close(u16),
    /// A binary message with this payload.
    Binary(Vec<u8>),
    /// The connection ended without a close frame.
    Ended,
    /// Nothing but pongs, and the connection is still open.
    Nothing,
}

/// The next close frame or binary message from `reader`, skipping the pongs before it, within
/// `within`.
async fn heard<R: AsyncReadExt + Unpin>(reader: &mut R, within: Duration) -> Heard {
    tokio::time::timeout(within, async {
        let mut head = [0u8; 2];
        loop {
            if reader.read_exact(&mut head).await.is_err() {
                return Heard::Ended;
            }
            let mut payload = vec![0u8; usize::from(head[1] & 0x7F)];
            if reader.read_exact(&mut payload).await.is_err() {
                return Heard::Ended;
            }
            match head[0] {
                0x88 if payload.len() >= 2 => {
                    return Heard::Close(u16::from_be_bytes([payload[0], payload[1]]));
                }
                0x82 => return Heard::Binary(payload),
                _ => {}
            }
        }
    })
    .await
    .unwrap_or(Heard::Nothing)
}

/// A masked Ping carrying the most a control frame may: 125 bytes.
fn full_ping() -> Vec<u8> {
    let mut ping = vec![0x89, 0x80 | 125, 1, 2, 3, 4];
    ping.extend(std::iter::repeat_n(5u8, 125));
    ping
}

/// A message that has begun and trickles below the floor closes its session with `1008`.
/// Verifies: SEC-tls13-transports-bounded, DEV-communication-libraries-count-senders
#[tokio::test]
async fn a_message_that_trickles_on_a_paced_upgrade_closes_with_1008() {
    let (port, _handle, _started, _serving) = spawn();
    let socket = websocket(port).await;
    let (mut reader, mut writer) = socket.into_split();
    // A masked binary frame announcing 5000 bytes, then its payload a byte a quarter window.
    writer
        .write_all(&[0x82, 0xFE, 0x13, 0x88, 1, 2, 3, 4])
        .await
        .expect("frame header");
    tokio::spawn(async move {
        for _ in 0..200 {
            if writer.write_all(b"x").await.is_err() {
                return;
            }
            // timed: the trickle itself, a byte a quarter window, far below the floor.
            tokio::time::sleep(WINDOW / 4).await;
        }
    });
    assert_eq!(heard(&mut reader, WINDOW * 10).await, Heard::Close(1008));
}

/// A peer that only pings has no message in flight, and its session stays open: after six
/// windows of pings it has heard nothing but pongs, and a message it then sends is echoed.
/// Verifies: SEC-tls13-transports-bounded, DEV-communication-libraries-count-senders
#[tokio::test]
async fn a_peer_that_only_pings_on_a_paced_upgrade_stays_open() {
    let (port, _handle, _started, _serving) = spawn();
    let socket = websocket(port).await;
    let (mut reader, mut writer) = socket.into_split();
    let (stop, mut stopped) = tokio::sync::oneshot::channel::<()>();
    let pinging = tokio::spawn(async move {
        loop {
            writer.write_all(&full_ping()).await.expect("a ping");
            tokio::select! {
                _ = &mut stopped => return writer,
                // timed: a ping a quarter window, so pings cross every check.
                () = tokio::time::sleep(WINDOW / 4) => {}
            }
        }
    });
    assert_eq!(
        heard(&mut reader, WINDOW * 6).await,
        Heard::Nothing,
        "a peer that only pings heard something but pongs"
    );
    stop.send(()).expect("the pings stop");
    let mut writer = pinging.await.expect("the pings");
    // A masked binary message of two bytes, `hi`, with a zero mask.
    writer
        .write_all(&[0x82, 0x82, 0, 0, 0, 0, b'h', b'i'])
        .await
        .expect("a message");
    assert_eq!(
        heard(&mut reader, DEFECT).await,
        Heard::Binary(b"hi".to_vec()),
        "the session is still open and echoes"
    );
}

/// A drain reaches the session: it closes with `1001` by the drain's deadline, and the listener's
/// `serve` returns.
/// Verifies: SEC-tls13-transports-bounded, DEV-communication-libraries-count-senders
#[tokio::test]
async fn a_drain_closes_a_session_of_a_paced_upgrade_by_its_deadline() {
    let (port, handle, started, serving) = spawn();
    let socket = websocket(port).await;
    let (mut reader, _writer) = socket.into_split();
    // timed: the drain's deadline, which the close must come before.
    let drain = Duration::from_secs(2);
    let since = std::time::Instant::now();
    handle.graceful_shutdown(Some(drain));
    assert_eq!(heard(&mut reader, drain).await, Heard::Close(1001));
    assert!(since.elapsed() < drain, "closed by the drain's deadline");
    tokio::time::timeout(DEFECT, serving)
        .await
        .expect("serve returns")
        .expect("the serve task")
        .expect("serve");
    assert_eq!(started.load(Ordering::SeqCst), 1, "the session had started");
}

/// The route refuses between the checks and the answer: the peer gets the route's status and
/// headers, and no session starts.
/// Verifies: DEV-communication-libraries-count-senders
#[tokio::test]
async fn a_refusal_between_the_checks_and_the_answer_is_the_routes_and_starts_no_session() {
    let (port, _handle, started, _serving) = spawn();
    let (_socket, head) = upgrade(port, "x-refuse: yes\r\n").await;
    assert!(
        head.starts_with("http/1.1 403"),
        "the route's status: {head}"
    );
    assert!(
        head.contains("retry-after: 7\r\n"),
        "its Retry-After: {head}"
    );
    assert!(
        head.contains("x-why: refused by the route\r\n"),
        "its header: {head}"
    );
    // The session would have started at once on the upgraded connection; the answer is a refusal,
    // so no task was given the connection.
    let (_accepted, head) = upgrade(port, "").await;
    assert!(
        head.starts_with("http/1.1 101"),
        "the next is accepted: {head}"
    );
    tokio::time::timeout(DEFECT, async {
        while started.load(Ordering::SeqCst) == 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the accepted session starts");
    assert_eq!(
        started.load(Ordering::SeqCst),
        1,
        "only the accepted connection started a session"
    );
}
