//! The paced WebSocket upgrade, behind the `server` feature: the part of a WebSocket server that
//! knows no protocol.
//!
//! A route upgrades in three steps:
//!
//! 1. [`Upgrade::check`] checks the request as RFC 6455 §4.2.1 asks, and that the connection can
//!    be taken over. It answers a request that fails with the response to send.
//! 2. The application decides whether it accepts the connection, from [`Upgrade::headers`] and
//!    [`Upgrade::extensions`]. It refuses by answering with a response of its own.
//! 3. [`Upgrade::accept`] answers `101`, takes the connection over through hyper and runs the
//!    application's session with a [`Socket`] on it. A session served by
//!    [`listen`](super::listen) is one of its listener's, which a drain closes and a shutdown
//!    waits for.
//!
//! The [`Socket`] reads its frames through a reader that follows the frame headers as they arrive,
//! and holds every data message to the listener's floor on its pace: it asks the session to close
//! with `1008` when one falls below it, and with `1001` when the listener's drain reaches the
//! session. Its writes are held to the listener's write floor. Its [`close`](Socket::close) sends a
//! close frame and then reads what the peer still sends, within [`CLOSE_DRAIN_TIME`] and
//! [`CLOSE_DRAIN_BYTES`].

// DEV-communication-libraries-count-senders §4, DEV-communication-libraries-count-senders §11.

// SEC-tls13-transports-bounded §24; SEC-tls13-transports-bounded §31.

use std::future::Future;
use std::time::Duration;

use axum::body::Body;
use axum::extract::Request;
use axum::http::{header, request::Parts, Extensions, HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use futures_util::{SinkExt as _, StreamExt as _};
use hyper::upgrade::{OnUpgrade, Upgraded};
use hyper_util::rt::TokioIo;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::protocol::{CloseFrame, Role};
use tokio_tungstenite::tungstenite::{Error as WsError, Message};
use tokio_tungstenite::WebSocketStream;
use tracing::warn;

use super::listen::Sessions;
use super::pace::{FrameMeter, Messages, Pace, WriteFloor};

/// How long [`Socket::close`] reads on after its close frame, waiting for the peer to end its side.
pub const CLOSE_DRAIN_TIME: Duration = Duration::from_secs(1);

/// How many bytes [`Socket::close`] reads on after its close frame, at most.
pub const CLOSE_DRAIN_BYTES: usize = 4 << 20;

/// A WebSocket upgrade request that passed the checks, for the application to accept or refuse.
pub struct Upgrade {
    parts: Parts,
    accept: HeaderValue,
    on_upgrade: OnUpgrade,
}

impl Upgrade {
    /// Checks `request` as an opening handshake (RFC 6455 §4.2.1): a `GET` of HTTP/1.1 with
    /// `Connection: upgrade`, `Upgrade: websocket`, version 13 and a key, on a connection hyper
    /// can hand over.
    ///
    /// # Errors
    /// The response to a request that fails a check: `405` for another method, `400` for a request
    /// that is no upgrade, `426` for one that cannot be taken over.
    // The response is what the route answers, at once; boxing it would cost an allocation per
    // refusal and buy nothing.
    #[allow(clippy::result_large_err)]
    pub fn check(request: Request) -> Result<Self, Response> {
        let refuse = |why: &str| (StatusCode::BAD_REQUEST, why.to_string()).into_response();
        // `get` routes HEAD here too; an upgrade is a GET (RFC 6455 §4.1).
        if request.method() != Method::GET {
            return Err((
                StatusCode::METHOD_NOT_ALLOWED,
                "a WebSocket upgrade is a GET",
            )
                .into_response());
        }
        let (mut parts, _body) = request.into_parts();
        let headers = &parts.headers;
        let has_token = |name: &header::HeaderName, token: &str| {
            headers.get_all(name).iter().any(|value| {
                value.to_str().is_ok_and(|value| {
                    value
                        .split(',')
                        .any(|part| part.trim().eq_ignore_ascii_case(token))
                })
            })
        };
        if parts.version != axum::http::Version::HTTP_11 {
            return Err(refuse("a WebSocket upgrade needs HTTP/1.1"));
        }
        if !has_token(&header::CONNECTION, "upgrade") || !has_token(&header::UPGRADE, "websocket") {
            return Err(refuse("expected a WebSocket upgrade"));
        }
        let version = headers
            .get(header::SEC_WEBSOCKET_VERSION)
            .and_then(|value| value.to_str().ok());
        if version != Some("13") {
            return Err(refuse("the WebSocket version must be 13"));
        }
        let Some(key) = headers.get(header::SEC_WEBSOCKET_KEY) else {
            return Err(refuse("the WebSocket key is missing"));
        };
        let accept = tokio_tungstenite::tungstenite::handshake::derive_accept_key(key.as_bytes());
        let Ok(accept) = HeaderValue::from_str(&accept) else {
            return Err(refuse("the WebSocket key is unusable"));
        };
        let Some(on_upgrade) = parts.extensions.remove::<OnUpgrade>() else {
            return Err((
                StatusCode::UPGRADE_REQUIRED,
                "this connection cannot be upgraded",
            )
                .into_response());
        };
        Ok(Upgrade {
            parts,
            accept,
            on_upgrade,
        })
    }

    /// The headers of the upgrade request, to accept or refuse it by.
    #[must_use]
    pub fn headers(&self) -> &HeaderMap {
        &self.parts.headers
    }

    /// The extensions of the upgrade request: where the listener puts the peer's address and
    /// certificate.
    #[must_use]
    pub fn extensions(&self) -> &Extensions {
        &self.parts.extensions
    }

    /// Accepts the connection: answers `101` and runs `session` once hyper hands the connection
    /// over, with the [`Socket`] on it, each message capped at `max_message_size`. A session on a
    /// listener runs as one of its sessions. `session` is given `None` when the hand-over fails,
    /// so that the application can let go of what it holds for the connection.
    pub fn accept<F, Fut>(self, max_message_size: usize, session: F) -> Response
    where
        F: FnOnce(Option<Socket>) -> Fut + Send + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        let Upgrade {
            parts,
            accept,
            on_upgrade,
        } = self;
        let pace = parts.extensions.get::<Pace>().copied();
        let writes = parts.extensions.get::<WriteFloor>().cloned();
        // A session served by a `Listener` closes when the listener asks it to; one served any
        // other way runs until its peer leaves.
        let sessions = parts.extensions.get::<Sessions>().cloned();
        let task = {
            let sessions = sessions.clone();
            async move {
                let upgraded = match on_upgrade.await {
                    Ok(upgraded) => {
                        // What waits for the peer from here is the session's
                        // (SEC-tls13-transports-bounded §31).
                        if let Some(WriteFloor(writes)) = &writes {
                            writes.upgraded();
                        }
                        upgraded
                    }
                    Err(e) => {
                        warn!(error = %e, "a WebSocket upgrade failed");
                        session(None).await;
                        return;
                    }
                };
                let mut socket =
                    Socket::from_raw_socket(TokioIo::new(upgraded), max_message_size, pace).await;
                socket.drain = sessions.map(Drain);
                session(Some(socket)).await;
            }
        };
        match &sessions {
            Some(listener) => listener.spawn(task),
            None => {
                tokio::spawn(task);
            }
        }
        Response::builder()
            .status(StatusCode::SWITCHING_PROTOCOLS)
            .header(header::CONNECTION, "upgrade")
            .header(header::UPGRADE, "websocket")
            .header(header::SEC_WEBSOCKET_ACCEPT, accept)
            .body(Body::empty())
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
    }
}

/// What [`Socket::next`] read, or what it asks of the session.
#[derive(Debug)]
#[non_exhaustive]
pub enum Received {
    /// A message of the peer. The library answers pings itself.
    Message(Message),
    /// Reading failed: a message past the limit, for one, or a broken connection.
    Failed(WsError),
    /// The session is to close with this frame: `1001` when the listener's drain reaches it,
    /// `1008` when a data message fell below the floor on its pace. It is sent with
    /// [`Socket::close`].
    Closing(CloseFrame),
}

/// The listener's drain, as one session watches it.
pub struct Drain(Sessions);

impl Drain {
    /// Resolves once the listener is shutting down and this session's turn to close has come, with
    /// the `1001` close to send: the peer reconnects to whatever serves the route next.
    pub async fn reached(&mut self) -> CloseFrame {
        self.0.closing().await;
        CloseFrame {
            code: CloseCode::Away,
            reason: "the server is shutting down".into(),
        }
    }
}

/// The floor on a socket's data messages, and its checks once a window.
struct Floor {
    messages: Messages,
    check: tokio::time::Interval,
}

/// One upgraded WebSocket, its data messages held to the floor on their pace.
///
/// A session reads it with [`next`](Self::next) while it takes messages, and with
/// [`hold`](Self::hold) while it takes none, so that a peer is not judged by bytes that wait on
/// this side.
pub struct Socket<S = TokioIo<Upgraded>> {
    inner: WebSocketStream<FrameMeter<S>>,
    floor: Option<Floor>,
    drain: Option<Drain>,
}

impl<S> Socket<S>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    /// A socket on a stream whose opening handshake is done, each message capped at
    /// `max_message_size`, its data messages held to `pace` where one is given.
    /// [`Upgrade::accept`] builds its sockets with this; a test or a server of its own builds one
    /// on any stream.
    ///
    /// The cap is the transport's own guard: a frame past it is refused by its header, before it
    /// is buffered whole, and arrives as [`Received::Failed`]. The per-frame cap moves with it,
    /// and the socket reads into a buffer of 4 KiB.
    pub async fn from_raw_socket(stream: S, max_message_size: usize, pace: Option<Pace>) -> Self {
        let config = crate::websocket::websocket_config(max_message_size);
        let inner =
            WebSocketStream::from_raw_socket(FrameMeter::new(stream), Role::Server, Some(config))
                .await;
        let floor = pace.map(|pace| {
            let messages = Messages::new(pace);
            let mut check = tokio::time::interval_at(
                tokio::time::Instant::now() + messages.window(),
                messages.window(),
            );
            // Checks a busy loop missed are not made up in a burst: two in a row would judge a
            // message by what arrived in no time at all.
            check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            Floor { messages, check }
        });
        Socket {
            inner,
            floor,
            drain: None,
        }
    }

    /// Takes the listener's drain out of the socket, for a session that closes in a drain only
    /// at a moment of its choosing, such as between two messages. [`next`](Self::next) and
    /// [`hold`](Self::hold) then no longer watch it. `None` for a socket served without a
    /// listener, or one whose drain is taken.
    pub fn take_drain(&mut self) -> Option<Drain> {
        self.drain.take()
    }

    /// The next of: the listener's drain reaching the session, a message read, and a data message
    /// below the floor, in that order. What has arrived is read before a check judges it. `None`
    /// once the peer's side has ended.
    ///
    /// A check the session was too busy to make in time judges nothing: the peer's bytes waited on
    /// this side, and the next window is the peer's to make from here.
    pub async fn next(&mut self) -> Option<Received> {
        loop {
            tokio::select! {
                biased;
                away = next_drain(&mut self.drain) => return Some(Received::Closing(away)),
                incoming = self.inner.next() => {
                    return incoming.map(|incoming| match incoming {
                        Ok(message) => Received::Message(message),
                        Err(e) => Received::Failed(e),
                    });
                }
                scheduled = next_check(&mut self.floor) => {
                    let Some(floor) = self.floor.as_mut() else { continue };
                    let now = self.inner.get_ref().progress();
                    if scheduled.elapsed() > floor.messages.window() / 4 {
                        floor.messages.rebase(now);
                        continue;
                    }
                    if floor.messages.check(now) {
                        warn!("closing the WebSocket: a message fell below its pace");
                        return Some(Received::Closing(CloseFrame {
                            code: CloseCode::Policy,
                            reason: "message below its pace".into(),
                        }));
                    }
                }
            }
        }
    }

    /// Waits while the session reads nothing, and resolves only with the `1001` close when the
    /// listener's drain reaches it. Meanwhile each check of the floor judges nothing: the peer can
    /// make no progress on a socket that is not read.
    pub async fn hold(&mut self) -> CloseFrame {
        loop {
            tokio::select! {
                biased;
                away = next_drain(&mut self.drain) => return away,
                _ = next_check(&mut self.floor) => {
                    if let Some(floor) = self.floor.as_mut() {
                        floor.messages.rebase(self.inner.get_ref().progress());
                    }
                }
            }
        }
    }

    /// Sends one message.
    ///
    /// # Errors
    /// The connection's error; the session treats the connection as gone.
    pub async fn send(&mut self, message: Message) -> Result<(), WsError> {
        self.inner.send(message).await
    }

    /// Sends a close frame, unless `cut` resolves while it waits for the peer: a close frame the
    /// peer does not take ends nothing once the connection is cut. A session that cuts nothing
    /// passes `std::future::pending()`.
    ///
    /// A close that went out is followed by a read of what the peer still sends, which its own
    /// bounds end, not `cut`. The cut that ended the session may be what sent the close. Raced
    /// against the read, that cut would drop the socket at once, and a peer that still sends could
    /// read a reset instead of the close.
    // SEC-tls13-transports-bounded §30.
    pub async fn close(&mut self, frame: Option<CloseFrame>, cut: impl Future<Output = ()>) {
        tokio::select! {
            biased;
            sent = self.inner.send(Message::Close(frame)) => {
                if sent.is_err() {
                    return;
                }
            }
            () = cut => return,
        }
        self.drain_after_close().await;
    }

    /// Answers the peer's close frame, which the library queued when it read it and sends only on a
    /// write, then ends this side as [`close`](Self::close) does. RFC 6455 §5.5.1 has an endpoint
    /// that receives a close send one in response, and a peer waiting for it then reads the answer
    /// rather than the connection's end. Like [`close`](Self::close), the send gives way to `cut`,
    /// and it is bound by [`CLOSE_DRAIN_TIME`] besides, so a peer that does not read holds the
    /// session for at most that and the drain's own bound. On a connection that ended without a
    /// close frame the send fails, and nothing follows it.
    // SEC-tls13-transports-bounded §30.
    pub async fn answer_close(&mut self, cut: impl Future<Output = ()>) {
        tokio::select! {
            biased;
            flushed = tokio::time::timeout(CLOSE_DRAIN_TIME, self.inner.flush()) => {
                if !matches!(flushed, Ok(Ok(()))) {
                    return;
                }
            }
            () = cut => return,
        }
        self.drain_after_close().await;
    }

    /// Ends this side after its close frame, then reads and discards what the peer still sends,
    /// until the peer ends its side, [`CLOSE_DRAIN_BYTES`] have arrived, or [`CLOSE_DRAIN_TIME`]
    /// has passed.
    ///
    /// A socket dropped with unread data in its receive buffer is reset rather than closed, on
    /// Windows at once. The reset can overtake the close frame, which the peer then never reads: a
    /// peer whose oversized message was refused would see a reset instead of `1009`. RFC 6455
    /// §7.1.1 has the server close the TCP connection only after the closing handshake, or after a
    /// time.
    async fn drain_after_close(&mut self) {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        let stream = self.inner.get_mut();
        let drain = async {
            if stream.shutdown().await.is_err() {
                return;
            }
            let mut buffer = vec![0u8; 16 * 1024];
            let mut read = 0usize;
            while read < CLOSE_DRAIN_BYTES {
                match stream.read(&mut buffer).await {
                    Ok(0) | Err(_) => return,
                    Ok(n) => read += n,
                }
            }
        };
        // Past the bound the socket is dropped as it is; the peer has had the time to read the
        // close.
        let _ = tokio::time::timeout(CLOSE_DRAIN_TIME, drain).await;
    }
}

/// Resolves when the listener's drain reaches the session; never, for a socket without one.
async fn next_drain(drain: &mut Option<Drain>) -> CloseFrame {
    match drain {
        Some(drain) => drain.reached().await,
        None => std::future::pending().await,
    }
}

/// The next check of a paced socket, and when it was due; never, for one without a floor.
async fn next_check(floor: &mut Option<Floor>) -> tokio::time::Instant {
    match floor {
        Some(floor) => floor.check.tick().await,
        None => std::future::pending().await,
    }
}
