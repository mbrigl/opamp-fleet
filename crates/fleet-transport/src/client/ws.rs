//! The opening of a WebSocket, within its bounds, and the watch on a silent one, behind the
//! `client` feature (API-silent-websocket-is-ended, DEV-nine-crates-transport-apart §29).
//!
//! [`open`] resolves the endpoint's name within one bound and tries its addresses in turn, each
//! within the same bound; it is the one way this crate opens a WebSocket. [`Silence`] holds when a
//! silent WebSocket is pinged and when it is ended; the caller derives it from its protocol's
//! interval. [`Liveness`] reads a WebSocket within those bounds: it says when to ping and when the
//! connection has been silent too long, and the caller pings and ends it in its own way.

use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use futures_util::{Stream, StreamExt as _};
use tokio::net::TcpStream;
use tokio::time::Instant;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderMap;
use tokio_tungstenite::tungstenite::Error as WsError;
use tokio_tungstenite::{client_async_tls_with_config, MaybeTlsStream, WebSocketStream};

pub use tokio_tungstenite::Connector;

/// One open WebSocket to a server.
pub type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// How long a connection may stay silent: a WebSocket ping goes out once nothing has arrived for
/// `ping_after`, and the connection ends once nothing has arrived for `end_after`
/// (API-silent-websocket-is-ended).
///
/// `ping_after` is meant to be the shorter of the two; nothing enforces it. Where it is not, the
/// ping goes out at `ping_after` and the end follows at once, since the end bound has passed by
/// then and the pong is given nothing more.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Silence {
    pub ping_after: Duration,
    pub end_after: Duration,
}

impl Silence {
    /// When the silence is next acted on, with something last heard at `heard` and the ping asked
    /// for since at `pinged`, if one was: without a ping, the moment to ask for one; with one, the
    /// end, which gives the pong the rest of the interval from when [`Liveness`] asked for the
    /// ping, so a loop that was busy reading nothing does not take its own delay for the peer's
    /// silence.
    fn next(&self, heard: Instant, pinged: Option<Instant>) -> Instant {
        match pinged {
            None => heard + self.ping_after,
            Some(pinged) => (heard + self.end_after)
                .max(pinged + self.end_after.saturating_sub(self.ping_after)),
        }
    }
}

/// What [`Liveness::next`] found: something the stream yielded, or what the silence asks for.
#[derive(Debug)]
#[non_exhaustive]
pub enum Live<T> {
    /// The stream yielded this, or ended with `None`. Anything that arrives is a sign of life, a
    /// pong as much as a message.
    Arrived(Option<T>),
    /// Nothing arrived for the ping bound: the caller sends a WebSocket ping now.
    Ping,
    /// Nothing arrived for the end bound, not even the pong to the ping: the caller ends the
    /// connection. A peer that does not answer a ping would not read a close frame either.
    Silent,
}

/// The watch on one WebSocket's silence, from the moment it opened
/// (API-silent-websocket-is-ended): the caller reads the socket through [`next`](Self::next),
/// which tells it when to ping and when to end the connection.
///
/// The caller sends the ping and ends the connection itself, so that each does it on its own
/// terms: a driver that holds the whole socket sends the ping on it, one that splits the socket
/// hands the ping to its writer. A ping counts as sent when `next` asks for it.
#[derive(Debug)]
pub struct Liveness {
    silence: Silence,
    heard: Instant,
    pinged: Option<Instant>,
}

impl Liveness {
    /// The watch on a connection that opened now, with the bounds `silence`.
    #[must_use]
    pub fn new(silence: Silence) -> Self {
        Liveness {
            silence,
            heard: Instant::now(),
            pinged: None,
        }
    }

    /// The bounds this watch holds the connection to.
    #[must_use]
    pub fn silence(&self) -> Silence {
        self.silence
    }

    /// The next item of `stream`, or the ping or the end its silence asks for, whichever comes
    /// first. What has arrived is taken before the silence is judged. Cancel-safe as far as
    /// `stream.next()` is.
    pub async fn next<St: Stream + Unpin>(&mut self, stream: &mut St) -> Live<St::Item> {
        let quiet_until = self.silence.next(self.heard, self.pinged);
        tokio::select! {
            biased;
            item = stream.next() => {
                self.heard = Instant::now();
                self.pinged = None;
                Live::Arrived(item)
            }
            () = tokio::time::sleep_until(quiet_until) => {
                if self.pinged.is_some() {
                    Live::Silent
                } else {
                    self.pinged = Some(Instant::now());
                    Live::Ping
                }
            }
        }
    }
}

/// One attempt to open a WebSocket to `endpoint`, sending `headers` with the upgrade request,
/// taking `connector` for `wss://`, and capping each message at `max_message_size`. The
/// endpoint's name is resolved within `bound`, and its addresses are tried in turn, each within
/// `bound` too, so an endpoint that accepts and never answers is a failed attempt rather than a
/// wait without end, and one dead address does not hide the next
/// (API-silent-websocket-is-ended §3). With `local`, every connection is opened from it.
///
/// # Errors
/// Returns why the socket could not be opened.
pub async fn open(
    endpoint: &str,
    headers: &HeaderMap,
    connector: Option<Connector>,
    max_message_size: usize,
    bound: Duration,
    local: Option<IpAddr>,
) -> Result<Socket, Connect> {
    let (_, host, port) = target(endpoint, headers)?;
    let addresses =
        match tokio::time::timeout(bound, tokio::net::lookup_host((host.as_str(), port))).await {
            Ok(Ok(addresses)) => addresses.collect(),
            Ok(Err(e)) => return Err(Connect::Refused(WsError::Io(e))),
            Err(_) => {
                return Err(timed_out(format!(
                    "{host} did not resolve within {} ms",
                    bound.as_millis()
                )))
            }
        };
    open_each(
        endpoint,
        headers,
        connector.as_ref(),
        max_message_size,
        bound,
        local,
        addresses,
    )
    .await
}

/// Opens a WebSocket to the first of `addresses`, in their order, that one is opened to within
/// `bound`, the TCP connection, the TLS handshake and the upgrade together. The TLS server name
/// and the `Host` header are the endpoint's name. An address not reached, by its bound or by an
/// error of the connection, the TLS handshake or the I/O, gives way to the next. An address that
/// answered the upgrade, with an HTTP refusal or with anything that is not a WebSocket, ends the
/// attempt with that answer, as does any other error. With `local`, only the addresses of its
/// family are tried, each from it.
async fn open_each(
    endpoint: &str,
    headers: &HeaderMap,
    connector: Option<&Connector>,
    max_message_size: usize,
    bound: Duration,
    local: Option<IpAddr>,
    addresses: Vec<SocketAddr>,
) -> Result<Socket, Connect> {
    let mut last = None;
    for remote in addresses
        .into_iter()
        .filter(|remote| local.is_none_or(|local| remote.is_ipv4() == local.is_ipv4()))
    {
        let attempt = async {
            let (request, _, _) = target(endpoint, headers)?;
            let stream = stream_to(remote, local)
                .await
                .map_err(|e| Connect::Refused(WsError::Io(e)))?;
            client_async_tls_with_config(
                request,
                stream,
                Some(crate::websocket::websocket_config(max_message_size)),
                connector.cloned(),
            )
            .await
            .map(|(socket, _)| socket)
            .map_err(Connect::Refused)
        };
        match tokio::time::timeout(bound, attempt).await {
            Ok(Ok(socket)) => return Ok(socket),
            // Not reached: the connection, the TLS handshake or the I/O failed.
            Ok(Err(Connect::Refused(WsError::Io(e)))) => {
                last = Some(Connect::Refused(WsError::Io(std::io::Error::new(
                    e.kind(),
                    format!("{remote}: {e}"),
                ))));
            }
            Ok(Err(e @ Connect::Refused(WsError::Tls(_)))) => last = Some(e),
            // Reached: something answered the upgrade, and its answer is the attempt's.
            Ok(Err(answered)) => return Err(answered),
            Err(_) => {
                last = Some(timed_out(format!(
                    "nothing arrived from {remote} within {} ms of opening the connection",
                    bound.as_millis()
                )));
            }
        }
    }
    Err(last.unwrap_or_else(|| {
        Connect::Refused(WsError::Io(std::io::Error::new(
            std::io::ErrorKind::AddrNotAvailable,
            format!("no address of {endpoint} to connect to"),
        )))
    }))
}

fn timed_out(message: String) -> Connect {
    Connect::Refused(WsError::Io(std::io::Error::new(
        std::io::ErrorKind::TimedOut,
        message,
    )))
}

/// Why [`open`] failed.
#[derive(Debug)]
pub enum Connect {
    /// The endpoint is not a WebSocket URL; trying again will not help.
    InvalidEndpoint(String),
    /// The server could not be reached, or it refused the upgrade.
    Refused(WsError),
}

impl std::fmt::Display for Connect {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Connect::InvalidEndpoint(e) => f.write_str(e),
            Connect::Refused(e) => e.fmt(f),
        }
    }
}

/// The upgrade request to `endpoint` with `headers`, and the host and port it names.
fn target(
    endpoint: &str,
    headers: &HeaderMap,
) -> Result<
    (
        tokio_tungstenite::tungstenite::handshake::client::Request,
        String,
        u16,
    ),
    Connect,
> {
    let mut request = endpoint
        .into_client_request()
        .map_err(|e| Connect::InvalidEndpoint(format!("invalid endpoint {endpoint}: {e}")))?;
    request.headers_mut().extend(headers.clone());
    let uri = request.uri();
    let host = uri
        .host()
        .ok_or_else(|| Connect::InvalidEndpoint(format!("no host in {endpoint}")))?
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_string();
    let port = uri
        .port_u16()
        .unwrap_or(if uri.scheme_str() == Some("wss") {
            443
        } else {
            80
        });
    Ok((request, host, port))
}

/// A TCP connection to `remote`, from `local` where it names one.
async fn stream_to(remote: SocketAddr, local: Option<IpAddr>) -> std::io::Result<TcpStream> {
    let Some(local) = local else {
        return TcpStream::connect(remote).await;
    };
    let socket = if local.is_ipv4() {
        tokio::net::TcpSocket::new_v4()?
    } else {
        tokio::net::TcpSocket::new_v6()?
    };
    socket.bind(SocketAddr::new(local, 0))?;
    socket.connect(remote).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio_tungstenite::accept_async;
    use tokio_tungstenite::tungstenite::http::StatusCode;

    /// How long a step of a test may take before only a defect explains it.
    const DEFECT: Duration = Duration::from_secs(60);

    /// Awaits `step`, and fails the test naming `what` where it is not done within [`DEFECT`]: a
    /// hang under load fails the test that hung instead of holding the run for hours.
    async fn bounded<F: std::future::Future>(what: &str, step: F) -> F::Output {
        // timed: a deadline only a defect reaches
        tokio::time::timeout(DEFECT, step)
            .await
            .unwrap_or_else(|_| panic!("{what} within {DEFECT:?}"))
    }

    /// A connection opened from a named local address reaches the server from that address
    /// (SRV-instance-opens-chosen-planes §20).
    ///
    /// The named address must differ from the one the system would pick, or the test decides
    /// nothing: it is `127.0.0.7`, a second loopback address. Linux and Windows answer on all of
    /// `127.0.0.0/8`. macOS configures `127.0.0.1` alone, so the test needs `127.0.0.7` as an
    /// alias of `lo0` there: `sudo ifconfig lo0 alias 127.0.0.7 up`. The `client-macos` job of CI
    /// sets it. No portable pair exists: `::1` and `127.0.0.1` are of two families, and a
    /// connection from one never reaches the other.
    /// Verifies: SRV-instance-opens-chosen-planes
    #[tokio::test]
    async fn a_connection_from_a_named_address_reaches_the_server_from_it() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = tokio::spawn(async move {
            let (stream, peer) = listener.accept().await.expect("accept");
            let _socket = accept_async(stream).await.expect("handshake");
            peer
        });
        let local: IpAddr = "127.0.0.7".parse().expect("address");
        let _socket = bounded(
            "the connection",
            open(
                &format!("ws://localhost:{}/v1/opamp", addr.port()),
                &HeaderMap::new(),
                None,
                4096,
                DEFECT,
                Some(local),
            ),
        )
        .await
        .expect("connect from 127.0.0.7; on macOS, `sudo ifconfig lo0 alias 127.0.0.7 up` first");
        let peer = tokio::time::timeout(Duration::from_secs(5), server)
            .await
            .expect("the server accepts in time")
            .expect("the server task");
        assert_eq!(peer.ip(), local, "the server sees the named address");
    }

    /// How soon after its bound a silent connection must have ended: a margin for a loaded test
    /// machine, well short of the bound's own length times ten.
    const WITHIN: Duration = Duration::from_millis(2_500);

    /// The exact window: without a ping the next act is the ping, half an interval after the last
    /// sign of life; with one, the end comes a whole interval after the last sign of life, or the
    /// rest of the interval after the ping when the ping went out late
    /// (API-silent-websocket-is-ended §1).
    /// Verifies: API-silent-websocket-is-ended
    #[test]
    fn the_pong_is_given_the_rest_of_the_interval_from_its_ping() {
        let silence = Silence {
            ping_after: Duration::from_secs(15),
            end_after: Duration::from_secs(30),
        };
        let heard = tokio::time::Instant::now();
        let at = |secs: u64| heard + Duration::from_secs(secs);
        assert_eq!(silence.next(heard, None), at(15), "the ping half-way");
        assert_eq!(
            silence.next(heard, Some(at(15))),
            at(30),
            "a ping in time: one interval"
        );
        assert_eq!(
            silence.next(heard, Some(at(20))),
            at(35),
            "a ping five seconds late: the rest of the interval from it"
        );
        assert_eq!(
            silence.next(heard, Some(at(90))),
            at(105),
            "after a busy minute: fifteen seconds for the pong"
        );
    }

    /// The two ends of one WebSocket over memory: the client's and the server's.
    async fn pair() -> (
        WebSocketStream<tokio::io::DuplexStream>,
        WebSocketStream<tokio::io::DuplexStream>,
    ) {
        use tokio_tungstenite::tungstenite::protocol::Role;
        let (ours, theirs) = tokio::io::duplex(64 * 1024);
        let client = WebSocketStream::from_raw_socket(ours, Role::Client, None).await;
        let server = WebSocketStream::from_raw_socket(theirs, Role::Server, None).await;
        (client, server)
    }

    /// The bounds of the two tests below: a ping after 15 s, the end after 30 s.
    const SILENCE: Silence = Silence {
        // timed: bounds of paused time, which passes only when every task waits.
        ping_after: Duration::from_secs(15),
        // timed: as above.
        end_after: Duration::from_secs(30),
    };

    /// A server that sends nothing and reads nothing, as a frozen one, is pinged once nothing has
    /// arrived for the ping bound, and its connection ends once nothing has arrived for the end
    /// bound. Time is paused, so the bounds pass when every task waits.
    /// Verifies: API-silent-websocket-is-ended
    #[tokio::test(start_paused = true)]
    async fn a_silent_server_is_pinged_at_the_ping_bound_and_ended_at_the_end_bound() {
        use futures_util::SinkExt as _;
        use tokio_tungstenite::tungstenite::Message;

        let (mut client, mut server) = pair().await;
        let opened = Instant::now();
        let mut liveness = Liveness::new(SILENCE);
        let mut pinged = None;
        let ended = loop {
            match liveness.next(&mut client).await {
                Live::Ping => {
                    pinged = Some(opened.elapsed());
                    client
                        .send(Message::Ping(Vec::new().into()))
                        .await
                        .expect("ping");
                }
                Live::Silent => break opened.elapsed(),
                Live::Arrived(item) => panic!("the server sent nothing, yet {item:?} arrived"),
            }
        };
        assert_eq!(pinged, Some(SILENCE.ping_after), "pinged at the ping bound");
        assert_eq!(ended, SILENCE.end_after, "ended at the end bound");
        match bounded("the ping", server.next()).await {
            Some(Ok(Message::Ping(_))) => {}
            other => panic!("the server is sent a ping, not {other:?}"),
        }
    }

    /// A server that sends nothing but answers each ping keeps its connection: its pongs are signs
    /// of life, so the helper pings again at each ping bound and never ends it. Time is paused, so
    /// the five end bounds the test watches pass when every task waits.
    /// Verifies: API-silent-websocket-is-ended
    #[tokio::test(start_paused = true)]
    async fn a_server_that_answers_only_pongs_keeps_the_connection() {
        use futures_util::SinkExt as _;
        use tokio_tungstenite::tungstenite::Message;

        let (mut client, mut server) = pair().await;
        // Reading is what answers the pings; nothing else is ever sent.
        let _answering =
            tokio::spawn(async move { while let Some(Ok(_)) = server.next().await {} });
        let watched = Instant::now() + SILENCE.end_after * 5;
        let mut liveness = Liveness::new(SILENCE);
        let (mut pings, mut pongs) = (0u32, 0u32);
        loop {
            tokio::select! {
                // timed: the stretch the test watches, five end bounds of paused time.
                () = tokio::time::sleep_until(watched) => break,
                live = liveness.next(&mut client) => match live {
                    Live::Ping => {
                        pings += 1;
                        client
                            .send(Message::Ping(Vec::new().into()))
                            .await
                            .expect("ping");
                    }
                    Live::Arrived(Some(Ok(Message::Pong(_)))) => pongs += 1,
                    Live::Silent => panic!("a server that answers its pings was ended"),
                    Live::Arrived(item) => panic!("only pongs arrive, not {item:?}"),
                },
            }
        }
        assert!(pings >= 9, "pinged at each ping bound: {pings}");
        assert!(
            pongs + 1 >= pings,
            "each ping answered: {pings} pings, {pongs} pongs"
        );
    }

    /// An upgrade that is never answered — a TCP connection accepted by a kernel whose process
    /// is frozen — fails once the bound has passed
    /// (API-silent-websocket-is-ended §3).
    /// Verifies: API-silent-websocket-is-ended
    #[tokio::test]
    async fn an_upgrade_that_is_never_answered_fails_within_the_bound() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        let _held = tokio::spawn(async move {
            let (_stream, _) = listener.accept().await.expect("accept");
            std::future::pending::<()>().await;
        });
        let bound = Duration::from_millis(500);
        let endpoint = format!("ws://{addr}/v1/opamp");
        let started = tokio::time::Instant::now();
        let opened = tokio::time::timeout(
            Duration::from_secs(10),
            open(&endpoint, &HeaderMap::new(), None, 4096, bound, None),
        )
        .await
        .expect("the attempt fails within the test's bound");
        assert!(opened.is_err(), "an unanswered upgrade is a failed attempt");
        let failed = started.elapsed();
        assert!(failed >= bound, "not before the bound: {failed:?}");
        assert!(
            failed < bound + WITHIN,
            "once the bound passes, within {WITHIN:?} of it: {failed:?}"
        );
    }

    /// A name whose first address accepts a TCP connection and never answers, as a frozen
    /// process's kernel does, still connects: that address gives way to the next once its own
    /// interval has passed, and the upgrade to the next carries the name, not the address
    /// (API-silent-websocket-is-ended §3).
    /// Verifies: API-silent-websocket-is-ended
    #[tokio::test]
    async fn an_address_not_reached_within_its_interval_gives_way_to_the_next() {
        // The kernel completes the TCP connection into the backlog; nothing ever answers it.
        let silent = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addresses = vec![
            silent.local_addr().expect("addr"),
            listener.local_addr().expect("addr"),
        ];
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.expect("accept");
            let mut host = None;
            // The callback's error type is tungstenite's, large as it is.
            #[allow(clippy::result_large_err)]
            let record = |request: &tokio_tungstenite::tungstenite::handshake::server::Request,
                          response| {
                host = request
                    .headers()
                    .get("host")
                    .and_then(|value| value.to_str().ok())
                    .map(str::to_string);
                Ok(response)
            };
            let socket = tokio_tungstenite::accept_hdr_async(stream, record)
                .await
                .expect("handshake");
            (socket, host)
        });
        let interval = Duration::from_millis(500);
        let endpoint = "ws://fleet.example:4320/v1/opamp";
        let started = tokio::time::Instant::now();
        let opened = tokio::time::timeout(
            Duration::from_secs(10),
            open_each(
                endpoint,
                &HeaderMap::new(),
                None,
                4096,
                interval,
                None,
                addresses,
            ),
        )
        .await
        .expect("the attempt ends within the test's bound");
        let took = started.elapsed();
        assert!(opened.is_ok(), "the second address opens: {opened:?}");
        assert!(
            took >= interval,
            "the first address had its interval: {took:?}"
        );
        assert!(
            took < interval + WITHIN,
            "and the second was tried right after it: {took:?}"
        );
        let (_socket, host) = bounded("the server", server)
            .await
            .expect("the server task");
        assert_eq!(
            host.as_deref(),
            Some("fleet.example:4320"),
            "the name is the host"
        );
    }

    /// Opens with [`open_each`] to two addresses: the first answers the upgrade request with
    /// `answer`, the second is never accepted, so a connection to it waits in its backlog. Gives
    /// back the attempt's outcome and whether the second address was tried.
    async fn first_answers(answer: &'static [u8]) -> (Result<Socket, Connect>, bool) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let answering = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let next = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        next.set_nonblocking(true).expect("non-blocking");
        let addresses = vec![
            answering.local_addr().expect("addr"),
            next.local_addr().expect("addr"),
        ];
        let _answer = tokio::spawn(async move {
            let (mut stream, _) = answering.accept().await.expect("accept");
            let mut request = Vec::new();
            let mut buffer = [0u8; 1024];
            while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                let read = stream.read(&mut buffer).await.expect("read");
                assert!(read > 0, "the request ends before its headers do");
                request.extend_from_slice(&buffer[..read]);
            }
            stream.write_all(answer).await.expect("answer");
            std::future::pending::<()>().await;
        });
        let interval = Duration::from_secs(2);
        let endpoint = format!("ws://{}/v1/opamp", addresses[0]);
        let opened = tokio::time::timeout(
            Duration::from_secs(10),
            open_each(
                &endpoint,
                &HeaderMap::new(),
                None,
                4096,
                interval,
                None,
                addresses,
            ),
        )
        .await
        .expect("the attempt ends within the test's bound");
        let tried = match next.accept() {
            Ok(_) => true,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => false,
            Err(e) => panic!("accept: {e}"),
        };
        (opened, tried)
    }

    /// An HTTP answer to the upgrade is the Server's verdict, not an address that was not
    /// reached: a refusal on the first address ends the attempt as it is, and the next address is
    /// not tried
    /// (API-silent-websocket-is-ended §3).
    /// Verifies: API-silent-websocket-is-ended
    #[tokio::test]
    async fn an_http_answer_on_the_first_address_ends_the_attempt() {
        let (opened, tried) =
            first_answers(b"HTTP/1.1 401 Unauthorized\r\ncontent-length: 0\r\n\r\n").await;
        match opened {
            Err(Connect::Refused(WsError::Http(response))) => {
                assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
            }
            other => panic!("the refusal comes back as it is: {other:?}"),
        }
        assert!(!tried, "the next address was not tried");
    }

    /// An address that answers the upgrade with something that is not HTTP was reached all the
    /// same: its answer ends the attempt, and the next address is not tried
    /// (API-silent-websocket-is-ended §3).
    /// Verifies: API-silent-websocket-is-ended
    #[tokio::test]
    async fn an_answer_that_is_no_http_on_the_first_address_ends_the_attempt() {
        let (opened, tried) = first_answers(b"this is no HTTP at all\r\n\r\n").await;
        match opened {
            Err(Connect::Refused(WsError::Io(_) | WsError::Tls(_))) | Ok(_) => {
                panic!("the garbled answer comes back as it is: {opened:?}")
            }
            Err(_) => {}
        }
        assert!(!tried, "the next address was not tried");
    }

    /// A first address that refuses the connection, as `::1` does to a Server listening on
    /// `127.0.0.1` only, gives way to the next at once
    /// (API-silent-websocket-is-ended §3).
    /// Verifies: API-silent-websocket-is-ended
    #[tokio::test]
    async fn a_first_address_that_refuses_gives_way_to_the_next() {
        // Port 1, where nothing listens, so it refuses at once on every system. No test binds it:
        // a test's port is drawn from the ephemeral range. A port bound and never listened on
        // refuses on Linux, but on macOS a connection to it waits instead.
        let refusing: SocketAddr = "127.0.0.1:1".parse().expect("address");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addresses = vec![refusing, listener.local_addr().expect("addr")];
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.expect("accept");
            accept_async(stream).await.expect("handshake")
        });
        let interval = Duration::from_secs(5);
        let endpoint = format!("ws://{}/v1/opamp", addresses[1]);
        let started = tokio::time::Instant::now();
        let opened = tokio::time::timeout(
            Duration::from_secs(10),
            open_each(
                &endpoint,
                &HeaderMap::new(),
                None,
                4096,
                interval,
                None,
                addresses,
            ),
        )
        .await
        .expect("the attempt ends within the test's bound");
        assert!(opened.is_ok(), "the second address opens: {opened:?}");
        assert!(
            started.elapsed() < interval,
            "without waiting out the first address's interval: {:?}",
            started.elapsed()
        );
        bounded("the server", server)
            .await
            .expect("the server task");
    }

    /// A `wss` endpoint opened to an address carries the endpoint's name as the TLS server name,
    /// so the certificate is checked against the name, not the address
    /// (API-silent-websocket-is-ended §3).
    /// Verifies: API-silent-websocket-is-ended
    #[tokio::test]
    async fn the_tls_server_name_is_the_endpoints_name() {
        fleet_tls::install_ring_provider();
        let key = rcgen::KeyPair::generate().expect("key");
        let cert = rcgen::CertificateParams::new(vec!["fleet.example".to_string()])
            .expect("params")
            .self_signed(&key)
            .expect("certificate");
        let server_config = fleet_tls::server_builder()
            .with_no_client_auth()
            .with_single_cert(
                fleet_tls::certificates(cert.pem().as_bytes()).expect("certificate"),
                fleet_tls::private_key(key.serialize_pem().as_bytes()).expect("key"),
            )
            .expect("server configuration");
        let client_config = fleet_tls::client_builder()
            .with_root_certificates(fleet_tls::root_store(cert.pem().as_bytes()).expect("roots"))
            .with_no_client_auth();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let address = listener.local_addr().expect("addr");
        // A blocking TLS server that completes the upgrade and reports the name the client sent.
        let server = tokio::task::spawn_blocking(move || {
            let (tcp, _) = listener.accept().expect("accept");
            let connection =
                rustls::ServerConnection::new(std::sync::Arc::new(server_config)).expect("tls");
            let socket =
                tokio_tungstenite::tungstenite::accept(rustls::StreamOwned::new(connection, tcp))
                    .expect("handshake");
            socket.get_ref().conn.server_name().map(str::to_string)
        });
        let endpoint = format!("wss://fleet.example:{}/v1/opamp", address.port());
        let connector = Connector::Rustls(std::sync::Arc::new(client_config));
        let opened = tokio::time::timeout(
            Duration::from_secs(10),
            open_each(
                &endpoint,
                &HeaderMap::new(),
                Some(&connector),
                4096,
                Duration::from_secs(5),
                None,
                vec![address],
            ),
        )
        .await
        .expect("the attempt ends within the test's bound");
        assert!(
            opened.is_ok(),
            "the certificate for the name is accepted: {opened:?}"
        );
        let name = bounded("the server", server)
            .await
            .expect("the server task");
        assert_eq!(
            name.as_deref(),
            Some("fleet.example"),
            "the server name is the name"
        );
    }
}
