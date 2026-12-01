//! The endpoint's contract, against a handler that does the least it can: it echoes each report's
//! `instance_uid`, refuses what it is told to, pushes whatever its outbound channel carries, and
//! cuts a connection when told to.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::http::StatusCode;
use futures_util::{SinkExt, StreamExt};
use opamp::frame;
use opamp::proto::{AgentToServer, ServerToAgent};
use opamp::server::{
    Handler, Outbound, Rejection, Reply, RequestInfo, Settings, Transport, Transports, Unreadable,
};
use prost::Message as _;
use tokio::sync::{mpsc, watch, Notify};
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::Message;

const LIMIT: usize = 4096;

struct Pushes {
    items: mpsc::Receiver<ServerToAgent>,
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

    /// Ends the connection once it is cut, as the Gateway's outbound side does.
    async fn next(&mut self) -> Option<ServerToAgent> {
        tokio::select! {
            item = self.items.recv() => item,
            () = cut_off(&mut self.cut) => None,
        }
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
                error_response: Some(opamp::proto::ServerErrorResponse {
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
    let app = opamp::server::router(handler.clone(), settings);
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

/// The workspace builds reqwest without a TLS provider of its own (SEC-tls13-bounded-input-capped-waits); install the one every
/// binary installs, once, even though these exchanges are plaintext.
fn client() -> reqwest::Client {
    let _ = rustls::crypto::ring::default_provider().install_default();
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

// Verifies: DEV-six-crates-tokio-axum-zeroize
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
// Verifies: SRV-instance-opens-chosen-planes
#[tokio::test]
async fn a_plain_http_reply_past_the_limit_is_reported_unsent() {
    let (addr, handler) = serve(Settings::new(LIMIT)).await;
    let response = post(addr, "/v1/opamp", report(b"agent-a", 50).encode_to_vec()).await;
    assert_eq!(response.status(), 500);
    let unsent = handler.unsent.lock().unwrap().clone();
    assert_eq!(unsent.len(), 1, "the oversized reply is reported");
    assert_eq!(unsent[0].instance_uid, b"agent-a");
}

// Verifies: DEV-six-crates-tokio-axum-zeroize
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

// Verifies: DEV-six-crates-tokio-axum-zeroize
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

// Verifies: DEV-six-crates-tokio-axum-zeroize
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

// Verifies: DEV-six-crates-tokio-axum-zeroize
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
/// Verifies: CLT-gateway-bounds-answered-downstreams, Q-2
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
        error_response: Some(opamp::proto::ServerErrorResponse {
            error_message: "x".repeat(LARGE / 4),
            ..Default::default()
        }),
        ..Default::default()
    };
    // The session takes each push off its queue of four as soon as its send goes through. Once
    // the socket's buffers are full, a send waits for the peer, and only then does the session
    // wait for its cut as well.
    let pushing = async {
        loop {
            pusher
                .send(push.clone())
                .await
                .expect("the session takes pushes");
        }
    };
    tokio::time::timeout(Duration::from_secs(30), async {
        tokio::select! {
            () = pushing => {}
            () = handler.waiting.notified() => {}
        }
    })
    .await
    .expect("the session's send waits for the peer");
    assert!(handler.closed.lock().unwrap().is_empty(), "not closed yet");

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
    .expect("the cut session closes while its peer still reads nothing");
    assert_eq!(*handler.closed.lock().unwrap(), [Transport::WebSocket]);
    let unsent = handler.unsent.lock().unwrap();
    assert_eq!(unsent.len(), 1, "the message in flight is reported unsent");
    assert_eq!(unsent[0].instance_uid, b"pushed");
}

// Verifies: DEV-six-crates-tokio-axum-zeroize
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

// Verifies: DEV-six-crates-tokio-axum-zeroize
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
