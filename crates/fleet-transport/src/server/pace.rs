//! The floor on the pace of every request body and every WebSocket message (SEC-tls13-bounded-input-capped-waits §18).
//!
//! Nothing a listener serves has a deadline: a large upload over a slow link and a long-lived
//! session are both legitimate. What is not is a body or a message that has begun and then stalls
//! or trickles, holding its connection for as long as the peer likes. So once one has begun it must
//! deliver [`MIN_PACE_BYTES`] within every [`PACE_WINDOW`], or it is cut off: a body is answered
//! `408`, a WebSocket message closes its connection with `1008`. A connection with nothing in flight
//! is left alone.
//!
//! A message is judged by its data frames, read as they arrive (DEV-nine-crates-transport-apart §5): a Ping between
//! two fragments of a message is not progress on it, and a peer that only pings has no message in
//! flight.
//!
//! What a listener writes is held to the same floor (SEC-writes-held-to-pace-floor §1): while bytes
//! wait for the peer, it must take [`MIN_PACE_BYTES`] within every [`PACE_WINDOW`], or the
//! connection ends ([`Writes`]).

use std::collections::HashMap;
use std::future::Future as _;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::task::{Context, Poll};
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::extract::Request;
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use futures_util::task::AtomicWaker;
use futures_util::StreamExt as _;
use hyper::body::{Frame, SizeHint};
use rustls::pki_types::CertificateDer;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::time::Instant;
use tracing::warn;

use super::listen::{StalledWrite, WriteCut};

/// The window a body or a message must make progress within.
pub const PACE_WINDOW: Duration = Duration::from_secs(60);

/// What it must deliver in each window: 64 KiB, about a kilobyte a second.
pub const MIN_PACE_BYTES: u64 = 64 * 1024;

/// The floor one listener holds its bodies and messages to, attached to every request it serves.
#[derive(Clone, Copy, Debug)]
#[doc(hidden)]
pub struct Pace {
    pub window: Duration,
    pub min_bytes: u64,
}

/// Holds every request body to its listener's floor, and answers one that fell below it `408`.
/// Whatever the handler made of the cut-off body — an extractor's refusal, a removed staging file —
/// is replaced by that answer.
pub(crate) async fn bodies(request: Request, next: Next) -> Response {
    let Some(pace) = request.extensions().get::<Pace>().copied() else {
        return next.run(request).await;
    };
    let stalled = Arc::new(AtomicBool::new(false));
    let request = request.map(|body| paced(body, pace, stalled.clone()));
    let response = next.run(request).await;
    if stalled.load(Ordering::Acquire) {
        return (
            StatusCode::REQUEST_TIMEOUT,
            format!(
                "the request body fell below {} bytes in {} s",
                pace.min_bytes,
                pace.window.as_secs()
            ),
        )
            .into_response();
    }
    response
}

/// `body`, ending in an error once a window passes with less than the floor delivered. The first
/// window starts here, when the headers have ended.
fn paced(body: Body, pace: Pace, stalled: Arc<AtomicBool>) -> Body {
    struct State {
        data: axum::body::BodyDataStream,
        pace: Pace,
        window_end: tokio::time::Instant,
        in_window: u64,
        stalled: Arc<AtomicBool>,
        done: bool,
    }
    let state = State {
        data: body.into_data_stream(),
        pace,
        window_end: tokio::time::Instant::now() + pace.window,
        in_window: 0,
        stalled,
        done: false,
    };
    Body::from_stream(futures_util::stream::unfold(
        state,
        |mut state| async move {
            if state.done {
                return None;
            }
            // A handler that took longer than a window before this read is not the peer's delay: the
            // peer is judged from here.
            let now = tokio::time::Instant::now();
            if now >= state.window_end {
                state.window_end = now + state.pace.window;
                state.in_window = 0;
            }
            loop {
                match tokio::time::timeout_at(state.window_end, state.data.next()).await {
                    Ok(Some(Ok(chunk))) => {
                        state.in_window += chunk.len() as u64;
                        return Some((Ok::<Bytes, std::io::Error>(chunk), state));
                    }
                    Ok(Some(Err(e))) => {
                        state.done = true;
                        return Some((Err(std::io::Error::other(e)), state));
                    }
                    Ok(None) => return None,
                    Err(_) if state.in_window < state.pace.min_bytes => {
                        state.stalled.store(true, Ordering::Release);
                        state.done = true;
                        return Some((
                            Err(std::io::Error::new(
                                std::io::ErrorKind::TimedOut,
                                "the request body fell below its pace",
                            )),
                            state,
                        ));
                    }
                    Err(_) => {
                        state.window_end = tokio::time::Instant::now() + state.pace.window;
                        state.in_window = 0;
                    }
                }
            }
        },
    ))
}

/// What the frame reader has learned of one socket's data messages.
#[derive(Default, Debug, Clone, Copy)]
#[doc(hidden)]
pub struct Progress {
    /// A data message has begun and its final frame has not yet arrived whole.
    in_flight: bool,
    /// Payload bytes of data frames, in total.
    data_bytes: u64,
    /// Data messages completed, in total.
    completed: u64,
}

/// A WebSocket's stream, read through: it follows the frame headers as the bytes arrive and
/// records the progress of data messages, leaving the bytes themselves to the WebSocket library.
#[doc(hidden)]
pub struct FrameMeter<S> {
    inner: S,
    parser: Parser,
}

impl<S> FrameMeter<S> {
    #[doc(hidden)]
    pub fn new(inner: S) -> Self {
        FrameMeter {
            inner,
            parser: Parser::default(),
        }
    }

    #[doc(hidden)]
    pub fn progress(&self) -> Progress {
        self.parser.progress
    }
}

/// Where the reader is in the frame sequence (RFC 6455 §5.2).
#[derive(Default)]
struct Parser {
    progress: Progress,
    header: [u8; 14],
    have: usize,
    need: usize,
    payload_left: u64,
    data: bool,
    fin: bool,
    message_open: bool,
}

impl Parser {
    fn feed(&mut self, mut bytes: &[u8]) {
        while !bytes.is_empty() {
            if self.payload_left > 0 {
                let taken = self.payload_left.min(bytes.len() as u64);
                if self.data {
                    self.progress.data_bytes += taken;
                }
                self.payload_left -= taken;
                bytes = &bytes[usize::try_from(taken).unwrap_or(bytes.len())..];
                if self.payload_left == 0 {
                    self.frame_done();
                }
                continue;
            }
            self.header[self.have] = bytes[0];
            self.have += 1;
            bytes = &bytes[1..];
            if self.have == 1 {
                // Opcodes below 8 are data and continuation frames; a message begins with the
                // first byte of its first one.
                if self.header[0] & 0x08 == 0 && !self.message_open {
                    self.message_open = true;
                    self.progress.in_flight = true;
                }
                continue;
            }
            if self.have == 2 {
                let extended = match self.header[1] & 0x7F {
                    126 => 2,
                    127 => 8,
                    _ => 0,
                };
                let mask = if self.header[1] & 0x80 == 0 { 0 } else { 4 };
                self.need = 2 + extended + mask;
            }
            if self.have == self.need {
                self.payload_left = match self.header[1] & 0x7F {
                    126 => u64::from(u16::from_be_bytes([self.header[2], self.header[3]])),
                    127 => u64::from_be_bytes(self.header[2..10].try_into().unwrap_or([0; 8])),
                    short => u64::from(short),
                };
                self.data = self.header[0] & 0x08 == 0;
                self.fin = self.header[0] & 0x80 != 0;
                self.have = 0;
                if self.payload_left == 0 {
                    self.frame_done();
                }
            }
        }
    }

    fn frame_done(&mut self) {
        if self.data && self.fin {
            self.message_open = false;
            self.progress.in_flight = false;
            self.progress.completed += 1;
        }
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for FrameMeter<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let before = buf.filled().len();
        let polled = Pin::new(&mut self.inner).poll_read(cx, buf);
        let this = &mut *self;
        this.parser.feed(&buf.filled()[before..]);
        polled
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for FrameMeter<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

/// The WebSocket half of the floor, judged once per window. A message in flight at two checks in
/// a row, with no message completed between them and less than the floor of data read, has fallen
/// below it. A message that begins just before a check is therefore given at least one whole
/// window.
#[doc(hidden)]
pub struct Messages {
    pace: Pace,
    at_check: Progress,
}

impl Messages {
    #[doc(hidden)]
    pub fn new(pace: Pace) -> Self {
        Messages {
            pace,
            at_check: Progress::default(),
        }
    }

    #[doc(hidden)]
    pub fn window(&self) -> Duration {
        self.pace.window
    }

    /// One window passed, and `now` is what the reader has seen. `true` when a message in flight
    /// has fallen below the floor.
    #[doc(hidden)]
    pub fn check(&mut self, now: Progress) -> bool {
        let behind = now.in_flight
            && self.at_check.in_flight
            && now.completed == self.at_check.completed
            && now.data_bytes - self.at_check.data_bytes < self.pace.min_bytes;
        self.at_check = now;
        behind
    }

    /// The loop was busy past a check and read nothing meanwhile, so the peer's bytes waited on this
    /// side: the next window is the peer's to make, from here.
    #[doc(hidden)]
    pub fn rebase(&mut self, now: Progress) {
        self.at_check = Progress {
            in_flight: false,
            ..now
        };
    }
}

/// The bytes of one connection that wait for its peer, judged against the floor
/// (SEC-writes-held-to-pace-floor §1, §2). The listener's stream wrapper judges them from outside
/// hyper's poll: a body hyper does not poll cannot judge itself.
///
/// Two things wait for a peer:
/// - the socket: a write of the connection the socket did not take, which is where an HTTP/1.1
///   response and a WebSocket's messages and close frames wait;
/// - each response body: a frame it yielded that hyper has not yet taken, which is where a frame
///   held for HTTP/2 flow control waits;
/// - an HTTP/2 stream's tail: what h2 still queues for a stream whose body has ended, behind a
///   window the peer keeps shut, until the stream's last frame is written ([`H2Meter`]).
///
/// Each has windows of its own. A window's clock runs only while bytes wait for the peer: it
/// pauses while the socket takes what it is offered, and while a body waits on its own source.
/// One window below the floor cuts the whole connection.
#[doc(hidden)]
pub struct Writes {
    pace: Pace,
    peer: Option<SocketAddr>,
    certificate: OnceLock<CertificateDer<'static>>,
    told: Option<WriteCut>,
    /// The connection serves a WebSocket session now, not responses.
    upgraded: AtomicBool,
    /// The task that polls the connection, woken when a body's clock starts, so the stream wrapper
    /// times it.
    waker: AtomicWaker,
    /// Some window awaits a judgement, or the connection is cut. The stream wrapper reads this
    /// before it takes the lock. A connection where nothing waits costs it no more than this load.
    attention: AtomicBool,
    state: Mutex<WritesState>,
}

#[derive(Default)]
struct WritesState {
    /// The connection fell below the floor; every later read and write fails.
    cut: bool,
    socket: Window,
    bodies: HashMap<u64, BodyWait>,
    next_body: u64,
    /// The HTTP/2 streams whose response has begun and whose last frame is not yet written.
    streams: HashMap<u32, StreamWait>,
}

/// What one HTTP/2 stream holds, once its response has begun.
#[derive(Default)]
struct StreamWait {
    /// The peer's flow control holds the stream: its window, or the connection's, is spent.
    blocked: bool,
    /// Its clock runs while the stream is blocked and some stream is a tail. It counts the DATA
    /// bytes written to the stream.
    window: Window,
}

impl WritesState {
    fn attention(&self, pace: Pace) -> bool {
        self.cut
            || self.socket.unjudged(pace)
            || self.bodies.values().any(|body| body.window.unjudged(pace))
            || self
                .streams
                .values()
                .any(|stream| stream.window.unjudged(pace))
    }

    /// Runs or pauses each stream's clock to what is open and blocked now; `true` when one started.
    ///
    /// Every body is counted from before its stream's response begins, so while more streams are
    /// open than bodies are live, some stream is a tail: its body has ended while h2 still queues
    /// its frames. Which one neither hyper nor h2 tells. A blocked stream whose body is live
    /// waits either for the peer, and its body's window judges that too, or on its own source,
    /// with the peer's window spent all the same. So while a tail is open, every blocked stream
    /// is judged on its own DATA: a stranded tail fails its own window, whatever the peer takes
    /// of the others. As many starved streams as bodies have waited on their source a whole window
    /// are borne ([`Writes::judge`]): each may be such a body's, with nothing of it waiting.
    fn retail(&mut self, now: Instant) -> bool {
        let tails = self.streams.len() > self.bodies.len();
        let mut started = false;
        for stream in self.streams.values_mut() {
            if tails && stream.blocked {
                started |= stream.window.run(now);
            } else {
                stream.window.pause(now);
            }
        }
        started
    }
}

/// One window of the floor, measured in the time bytes waited for the peer.
#[derive(Default)]
struct Window {
    /// The time the window ran before its clock last started.
    elapsed: Duration,
    /// When its clock last started; `None` while it is paused.
    running: Option<Instant>,
    /// What the peer took within it.
    taken: u64,
}

impl Window {
    /// Bytes wait for the peer from `now`. A window that begins here counts what the peer takes
    /// from here: what it took before anything waited is not the first window's.
    fn run(&mut self, now: Instant) -> bool {
        if self.running.is_some() {
            return false;
        }
        if self.elapsed.is_zero() {
            self.taken = 0;
        }
        self.running = Some(now);
        true
    }

    /// Nothing waits for the peer from `now`, or what waits waits on its source.
    fn pause(&mut self, now: Instant) {
        if let Some(since) = self.running.take() {
            self.elapsed += now.saturating_duration_since(since);
        }
    }

    /// Its clock runs, or it paused once a whole window had run: either way it awaits a judgement.
    fn unjudged(&self, pace: Pace) -> bool {
        self.running.is_some() || self.overdue(pace)
    }

    /// It paused after its clock had run a whole window, before anything judged it.
    fn overdue(&self, pace: Pace) -> bool {
        self.running.is_none() && self.elapsed >= pace.window
    }

    /// When the window ends, if its clock runs.
    fn due(&self, pace: Pace) -> Option<Instant> {
        self.running
            .map(|since| since + pace.window.saturating_sub(self.elapsed))
    }

    /// Judges the window once its clock has run a whole window by `now`: `false` when the peer
    /// took less than the floor in it. A window that paused after its clock had run a whole window
    /// is judged too, not when its clock next runs. A judged window is followed by the next, its
    /// clock running only if it ran.
    fn judge(&mut self, now: Instant, pace: Pace) -> bool {
        let ran = self
            .running
            .map_or(Duration::ZERO, |since| now.saturating_duration_since(since));
        if self.elapsed + ran < pace.window {
            return true;
        }
        if self.taken < pace.min_bytes {
            return false;
        }
        self.next(now);
        true
    }

    /// Begins the next window at `now`, its clock running only if it ran.
    fn next(&mut self, now: Instant) {
        *self = Window {
            elapsed: Duration::ZERO,
            running: self.running.map(|_| now),
            taken: 0,
        };
    }
}

/// What one response body holds.
#[derive(Default)]
struct BodyWait {
    window: Window,
    /// The bytes of the frame it yielded last, until hyper asks for the next.
    held: u64,
    /// Since when it waits on its own source, with nothing of it waiting for the peer.
    on_source: Option<Instant>,
}

/// What a response body's poll came to.
enum Polled {
    /// A data frame of these bytes, now held by hyper.
    Data(u64),
    /// Its source has nothing yet.
    Source,
}

impl Writes {
    pub(crate) fn new(pace: Pace, peer: Option<SocketAddr>, told: Option<WriteCut>) -> Self {
        Writes {
            pace,
            peer,
            certificate: OnceLock::new(),
            told,
            upgraded: AtomicBool::new(false),
            waker: AtomicWaker::new(),
            attention: AtomicBool::new(false),
            state: Mutex::default(),
        }
    }

    /// The certificate the peer presented, once the handshake is done.
    pub(crate) fn presented(&self, certificate: Option<&CertificateDer<'static>>) {
        if let Some(certificate) = certificate {
            let _ = self.certificate.set(certificate.clone());
        }
    }

    /// The connection was upgraded: what waits from here is a WebSocket session's.
    #[doc(hidden)]
    pub fn upgraded(&self) {
        self.upgraded.store(true, Ordering::Release);
    }

    /// Changes the state and keeps [`Writes::attention`] true to it.
    fn change<T>(&self, change: impl FnOnce(&mut WritesState) -> T) -> T {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let changed = change(&mut state);
        self.attention
            .store(state.attention(self.pace), Ordering::Release);
        changed
    }

    /// What one write to the socket came to: bytes it took, or bytes that wait.
    pub(crate) fn wrote(&self, written: &Poll<std::io::Result<usize>>) {
        match written {
            Poll::Ready(Ok(taken)) => self.change(|state| {
                state.socket.taken += *taken as u64;
                state.socket.pause(Instant::now());
            }),
            Poll::Pending => self.blocked(),
            Poll::Ready(Err(_)) => {}
        }
    }

    fn blocked(&self) {
        self.change(|state| state.socket.run(Instant::now()));
    }

    fn body(&self) -> u64 {
        self.change(|state| {
            let id = state.next_body;
            state.next_body += 1;
            state.bodies.insert(id, BodyWait::default());
            state.retail(Instant::now());
            id
        })
    }

    /// Hyper asked body `id` for its next frame, and this is what it got: what the body held
    /// before is taken. A frame starts the body's clock, and a wait on its source pauses it.
    fn polled(&self, id: u64, polled: &Polled) {
        let started = self.change(|state| {
            let Some(body) = state.bodies.get_mut(&id) else {
                return false;
            };
            body.window.taken += std::mem::take(&mut body.held);
            let now = Instant::now();
            match *polled {
                Polled::Data(bytes) => {
                    body.held = bytes;
                    body.on_source = None;
                    bytes > 0 && body.window.run(now)
                }
                Polled::Source => {
                    body.on_source.get_or_insert(now);
                    body.window.pause(now);
                    false
                }
            }
        });
        if started {
            self.waker.wake();
        }
    }

    /// Body `id` has ended: nothing of it waits any more in the body. What h2 still queues of it is
    /// its stream's tail.
    fn ended(&self, id: u64) {
        let started =
            self.change(|state| state.bodies.remove(&id).is_some() && state.retail(Instant::now()));
        if started {
            self.waker.wake();
        }
    }

    /// What the connection's HTTP/2 frames told ([`H2Told`]). A stream whose clock starts wakes
    /// the connection's task, so it is timed.
    fn framed(&self, told: &H2Told) {
        let started = self.change(|state| {
            for &id in &told.opened {
                state.streams.entry(id).or_default();
            }
            for &(id, bytes) in &told.data {
                if let Some(stream) = state.streams.get_mut(&id) {
                    stream.window.taken += bytes;
                }
            }
            for &(id, blocked) in &told.blocked {
                if let Some(stream) = state.streams.get_mut(&id) {
                    stream.blocked = blocked;
                }
            }
            for id in &told.closed {
                state.streams.remove(id);
            }
            state.retail(Instant::now())
        });
        if started {
            self.waker.wake();
        }
    }

    /// Judges every window whose clock has run out by `now`. `Err` once the connection fell below
    /// the floor; else when the next window ends, if a clock runs.
    fn judge(&self, now: Instant) -> Result<Option<Instant>, ()> {
        let pace = self.pace;
        let judged = self.change(|state| {
            if state.cut {
                return Err(false);
            }
            let mut kept = state.socket.judge(now, pace);
            for body in state.bodies.values_mut() {
                kept &= body.window.judge(now, pace);
            }
            // A blocked stream that starved may be one whose body has waited on its own source
            // all the while, with nothing queued. A body that yielded a frame in that time would
            // have held it for the spent window, and its bytes waited for the peer. So a starved
            // stream cuts the connection only when more starved than bodies have waited on their
            // source a whole window: then one of them held bytes that waited for the peer.
            let mut starved = 0usize;
            for stream in state.streams.values_mut() {
                if !stream.window.judge(now, pace) {
                    starved += 1;
                    stream.window.next(now);
                }
            }
            let idle = state
                .bodies
                .values()
                .filter(|body| {
                    body.on_source
                        .is_some_and(|since| since + pace.window <= now)
                })
                .count();
            kept &= starved <= idle;
            if !kept {
                state.cut = true;
                return Err(true);
            }
            Ok(std::iter::once(state.socket.due(pace))
                .chain(state.bodies.values().map(|body| body.window.due(pace)))
                .chain(state.streams.values().map(|stream| stream.window.due(pace)))
                .flatten()
                .min())
        });
        judged.map_err(|first| {
            if first {
                self.tell();
            }
        })
    }

    /// Logs the cut and tells the application (SEC-writes-held-to-pace-floor §5).
    fn tell(&self) {
        let write = if self.upgraded.load(Ordering::Acquire) {
            StalledWrite::WebSocket
        } else {
            StalledWrite::Response
        };
        warn!(
            peer = ?self.peer,
            write = write.as_str(),
            "cutting the connection: a write fell below its pace"
        );
        if let Some(told) = &self.told {
            told(self.peer, self.certificate.get(), write);
        }
    }

    /// Times the connection's windows on the task that polls it, and fails once it fell below
    /// the floor. The stream wrapper calls it on every poll: a stalled body is never polled, but
    /// the connection is, by its own timer if by nothing else.
    pub(crate) fn watch(
        &self,
        timer: &mut Option<Pin<Box<tokio::time::Sleep>>>,
        cx: &mut Context<'_>,
    ) -> std::io::Result<()> {
        self.waker.register(cx.waker());
        // The timer is kept while nothing waits, to be reset rather than allocated anew each time
        // a write waits. Left unpolled, it wakes the task once at most, for a check that finds
        // nothing.
        if !self.attention.load(Ordering::Acquire) {
            return Ok(());
        }
        let mut at = Instant::now();
        loop {
            let due = self.judge(at).map_err(|()| {
                std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "the peer took what was written to it below its pace",
                )
            })?;
            let Some(due) = due else {
                return Ok(());
            };
            let sleep = timer.get_or_insert_with(|| Box::pin(tokio::time::sleep_until(due)));
            if sleep.deadline() != due {
                sleep.as_mut().reset(due);
            }
            if sleep.as_mut().poll(cx).is_pending() {
                return Ok(());
            }
            // Judged at its end at the earliest, so each turn ends a window and the loop ends.
            at = Instant::now().max(due);
        }
    }
}

/// The preface an HTTP/2 client opens with (RFC 9113 §3.4).
const H2_PREFACE: &[u8; 24] = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n";

/// A served connection's plaintext, read and written through: on an HTTP/2 connection it follows
/// the frame headers, and the peer's flow-control windows as h2 keeps them. It tells the
/// connection's [`Writes`] which streams' responses are open, which of them the peer's windows
/// hold, and how many DATA bytes each was written (SEC-writes-held-to-pace-floor §1). The bytes
/// themselves are hyper's.
///
/// After a response body ends, h2 may still queue its last frames. A peer that lowers its stream
/// window by a SETTINGS frame strands them there, with nothing waiting on the socket and no body
/// left to measure. Neither hyper nor h2 tells when a stream's queue has drained. Its last frame
/// on the wire does, so the floor reads it there.
///
/// Over TLS it sits above the TLS stream, where the frames are plain. A connection that does not
/// open with the HTTP/2 preface is passed through untouched.
pub(crate) struct H2Meter<S> {
    inner: S,
    writes: Option<Arc<Writes>>,
    /// How much of the preface has arrived; `None` once the connection is known not to be HTTP/2.
    preface: Option<usize>,
    read: H2Frames,
    written: H2Frames,
    flow: H2Flow,
}

impl<S> H2Meter<S> {
    pub(crate) fn new(inner: S, writes: Option<Arc<Writes>>) -> Self {
        H2Meter {
            inner,
            preface: writes.as_ref().map(|_| 0),
            writes,
            read: H2Frames {
                peers: true,
                ..H2Frames::default()
            },
            written: H2Frames::default(),
            flow: H2Flow::default(),
        }
    }

    /// The connection's writes it tells, if any.
    #[cfg(test)]
    pub(crate) fn writes(&self) -> Option<&Arc<Writes>> {
        self.writes.as_ref()
    }

    /// The stream it reads and writes through.
    #[cfg(test)]
    pub(crate) fn get_ref(&self) -> &S {
        &self.inner
    }

    /// The connection speaks HTTP/2: the peer sent the whole preface.
    fn http2(&self) -> bool {
        self.preface == Some(H2_PREFACE.len())
    }

    fn read(&mut self, mut bytes: &[u8]) {
        let Some(have) = self.preface else {
            return;
        };
        if have < H2_PREFACE.len() {
            let take = (H2_PREFACE.len() - have).min(bytes.len());
            if bytes[..take] != H2_PREFACE[have..have + take] {
                self.preface = None;
                return;
            }
            self.preface = Some(have + take);
            bytes = &bytes[take..];
        }
        self.read.feed(bytes);
        self.tell();
    }

    fn wrote(&mut self, bytes: &[u8]) {
        if self.http2() {
            self.written.feed(bytes);
            self.tell();
        }
    }

    fn wrote_vectored(&mut self, bufs: &[io::IoSlice<'_>], mut taken: usize) {
        for buf in bufs {
            if taken == 0 {
                break;
            }
            let part = taken.min(buf.len());
            self.wrote(&buf[..part]);
            taken -= part;
        }
    }

    fn tell(&mut self) {
        let Some(writes) = &self.writes else {
            return;
        };
        let told = self
            .flow
            .apply(&mut self.read.events, &mut self.written.events);
        if !told.is_empty() {
            writes.framed(&told);
        }
    }
}

/// What a run of frame bytes told, since it was last taken.
#[derive(Default)]
struct H2Events {
    /// The peer's: streams its HEADERS began. Ours: streams whose HEADERS began a response that
    /// goes on.
    opened: Vec<u32>,
    /// Ours: streams that ended by a frame with END_STREAM, or by RST_STREAM. The peer's: streams
    /// it reset.
    closed: Vec<u32>,
    /// Ours: the payload bytes of DATA frames, by stream, in the order they were written.
    data: Vec<(u32, u64)>,
    /// The peer's: the increments of its WINDOW_UPDATE frames, by stream; stream 0 is the
    /// connection.
    updates: Vec<(u32, u32)>,
    /// The peer's: the SETTINGS_INITIAL_WINDOW_SIZE it set last.
    initial: Option<u32>,
}

/// Where a reader is in a sequence of HTTP/2 frames (RFC 9113 §4.1).
#[derive(Default)]
struct H2Frames {
    header: [u8; 9],
    have: usize,
    payload_left: u64,
    /// The type of the frame being read.
    kind: u8,
    /// The stream of the frame being read.
    stream: u32,
    /// The stream the frame being read ends, once its payload has passed.
    ends: Option<u32>,
    /// One field of the frame being read: a setting of SETTINGS, or the increment of a
    /// WINDOW_UPDATE, as far as it has arrived.
    field: [u8; 6],
    field_have: usize,
    /// The frames are the peer's: its END_STREAM ends only its own half of a stream, while the
    /// response goes on, so only a RST_STREAM ends one. Its SETTINGS and WINDOW_UPDATE frames set
    /// the windows of what is written to it.
    peers: bool,
    events: H2Events,
}

impl H2Frames {
    const DATA: u8 = 0x0;
    const HEADERS: u8 = 0x1;
    const RST_STREAM: u8 = 0x3;
    const SETTINGS: u8 = 0x4;
    const WINDOW_UPDATE: u8 = 0x8;
    const END_STREAM: u8 = 0x1;
    const ACK: u8 = 0x1;
    const SETTINGS_INITIAL_WINDOW_SIZE: u16 = 0x4;

    fn feed(&mut self, mut bytes: &[u8]) {
        while !bytes.is_empty() {
            if self.payload_left > 0 {
                let taken = usize::try_from(self.payload_left)
                    .unwrap_or(usize::MAX)
                    .min(bytes.len());
                let (part, rest) = bytes.split_at(taken);
                self.payload(part);
                self.payload_left -= taken as u64;
                bytes = rest;
                if self.payload_left == 0 {
                    self.frame_done();
                }
                continue;
            }
            let take = (self.header.len() - self.have).min(bytes.len());
            self.header[self.have..self.have + take].copy_from_slice(&bytes[..take]);
            self.have += take;
            bytes = &bytes[take..];
            if self.have == self.header.len() {
                self.have = 0;
                self.frame_begun();
            }
        }
    }

    fn frame_begun(&mut self) {
        let [l0, l1, l2, kind, flags, s0, s1, s2, s3] = self.header;
        self.payload_left = u64::from(u32::from_be_bytes([0, l0, l1, l2]));
        let stream = u32::from_be_bytes([s0 & 0x7F, s1, s2, s3]);
        let ends = flags & Self::END_STREAM != 0;
        self.kind = kind;
        self.stream = stream;
        self.field_have = 0;
        self.ends = None;
        match kind {
            Self::RST_STREAM => self.ends = Some(stream),
            // A SETTINGS frame that acknowledges carries none; skip what it carries anyway.
            Self::SETTINGS if flags & Self::ACK != 0 => self.kind = u8::MAX,
            Self::HEADERS if self.peers => self.events.opened.push(stream),
            _ if self.peers => {}
            Self::DATA | Self::HEADERS if ends => self.ends = Some(stream),
            Self::HEADERS => self.events.opened.push(stream),
            _ => {}
        }
        if self.payload_left == 0 {
            self.frame_done();
        }
    }

    /// A part of the payload of the frame being read.
    fn payload(&mut self, mut part: &[u8]) {
        let width = match self.kind {
            Self::DATA if !self.peers => {
                let bytes = part.len() as u64;
                match self.events.data.last_mut() {
                    Some((stream, data)) if *stream == self.stream => *data += bytes,
                    _ => self.events.data.push((self.stream, bytes)),
                }
                return;
            }
            Self::SETTINGS if self.peers => 6,
            Self::WINDOW_UPDATE if self.peers => 4,
            _ => return,
        };
        while !part.is_empty() {
            let take = (width - self.field_have).min(part.len());
            self.field[self.field_have..self.field_have + take].copy_from_slice(&part[..take]);
            self.field_have += take;
            part = &part[take..];
            if self.field_have == width {
                self.field_have = 0;
                self.field_done();
            }
        }
    }

    fn field_done(&mut self) {
        let [f0, f1, f2, f3, f4, f5] = self.field;
        if self.kind == Self::WINDOW_UPDATE {
            let increment = u32::from_be_bytes([f0 & 0x7F, f1, f2, f3]);
            self.events.updates.push((self.stream, increment));
        } else if u16::from_be_bytes([f0, f1]) == Self::SETTINGS_INITIAL_WINDOW_SIZE {
            self.events.initial = Some(u32::from_be_bytes([f2, f3, f4, f5]));
        }
    }

    fn frame_done(&mut self) {
        if let Some(stream) = self.ends.take() {
            self.events.closed.push(stream);
        }
    }
}

/// The streams of a connection whose windows the meter keeps at most: those h2 lets the peer have
/// open at once.
const H2_STREAMS_KEPT: usize = super::listen::H2_MAX_CONCURRENT_STREAMS as usize;

/// The window RFC 9113 §6.9.2 starts a connection and its streams with.
const H2_DEFAULT_WINDOW: i64 = 65_535;

/// The peer's flow-control windows for what the connection writes to it, kept as h2 keeps them
/// (RFC 9113 §6.9): each stream's starts at the peer's initial window size and moves with every
/// change of that setting, and every window grows by the peer's WINDOW_UPDATE frames and shrinks
/// by the DATA written.
struct H2Flow {
    initial: i64,
    connection: i64,
    /// The highest stream the peer has begun; a HEADERS frame on a stream at or below it is
    /// trailers, or a frame h2 refuses.
    last_begun: u32,
    streams: HashMap<u32, Flow>,
}

impl Default for H2Flow {
    fn default() -> Self {
        H2Flow {
            initial: H2_DEFAULT_WINDOW,
            connection: H2_DEFAULT_WINDOW,
            last_begun: 0,
            streams: HashMap::new(),
        }
    }
}

/// One stream the peer has begun and that has not ended.
struct Flow {
    window: i64,
    /// Its response has begun: what is written to it from here is the floor's.
    responded: bool,
    /// A window holds it: its own, or the connection's.
    blocked: bool,
    /// It was blocked once, so the floor counts its DATA. Before, no clock of its ran, and a
    /// window whose clock starts counts only what the peer takes from then.
    watched: bool,
}

/// What [`Writes`] is told of a connection's HTTP/2 streams.
#[derive(Default, Debug)]
struct H2Told {
    /// Streams whose response began.
    opened: Vec<u32>,
    /// Streams that ended.
    closed: Vec<u32>,
    /// Streams the peer's windows now hold, or no longer hold.
    blocked: Vec<(u32, bool)>,
    /// DATA bytes written to streams that were ever blocked.
    data: Vec<(u32, u64)>,
}

impl H2Told {
    fn is_empty(&self) -> bool {
        self.opened.is_empty()
            && self.closed.is_empty()
            && self.blocked.is_empty()
            && self.data.is_empty()
    }
}

impl H2Flow {
    /// Takes what the frames read and written told, and keeps the windows to it.
    fn apply(&mut self, read: &mut H2Events, written: &mut H2Events) -> H2Told {
        let mut told = H2Told::default();
        if let Some(initial) = read.initial.take() {
            let initial = i64::from(initial);
            let change = initial - self.initial;
            self.initial = initial;
            for flow in self.streams.values_mut() {
                flow.window += change;
            }
        }
        for id in read.opened.drain(..) {
            // h2 refuses a stream past the cap and ignores one past its GOAWAY, and neither is
            // answered: past the cap, the meter keeps no window for them either.
            if id > self.last_begun {
                self.last_begun = id;
                if self.streams.len() >= H2_STREAMS_KEPT {
                    continue;
                }
                self.streams.insert(
                    id,
                    Flow {
                        window: self.initial,
                        responded: false,
                        blocked: false,
                        watched: false,
                    },
                );
            }
        }
        for (id, increment) in read.updates.drain(..) {
            let increment = i64::from(increment);
            if id == 0 {
                self.connection += increment;
            } else if let Some(flow) = self.streams.get_mut(&id) {
                flow.window += increment;
            }
        }
        for id in written.opened.drain(..) {
            if let Some(flow) = self.streams.get_mut(&id) {
                if !flow.responded {
                    flow.responded = true;
                    told.opened.push(id);
                }
            }
        }
        for (id, bytes) in written.data.drain(..) {
            let spent = i64::try_from(bytes).unwrap_or(i64::MAX);
            self.connection -= spent;
            if let Some(flow) = self.streams.get_mut(&id) {
                flow.window -= spent;
                if flow.watched {
                    told.data.push((id, bytes));
                }
            }
        }
        for id in read.closed.drain(..).chain(written.closed.drain(..)) {
            if self.streams.remove(&id).is_some_and(|flow| flow.responded) {
                told.closed.push(id);
            }
        }
        read.data.clear();
        written.updates.clear();
        written.initial = None;
        let starved = self.connection <= 0;
        for (&id, flow) in &mut self.streams {
            let blocked = flow.responded && (starved || flow.window <= 0);
            if blocked != flow.blocked {
                flow.blocked = blocked;
                flow.watched |= blocked;
                told.blocked.push((id, blocked));
            }
        }
        told
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for H2Meter<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let before = buf.filled().len();
        let polled = Pin::new(&mut self.inner).poll_read(cx, buf);
        self.read(&buf.filled()[before..]);
        polled
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for H2Meter<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        let polled = Pin::new(&mut self.inner).poll_write(cx, buf);
        if let Poll::Ready(Ok(taken)) = polled {
            self.wrote(&buf[..taken]);
        }
        polled
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[io::IoSlice<'_>],
    ) -> Poll<std::io::Result<usize>> {
        let polled = Pin::new(&mut self.inner).poll_write_vectored(cx, bufs);
        if let Poll::Ready(Ok(taken)) = polled {
            self.wrote_vectored(bufs, taken);
        }
        polled
    }

    fn is_write_vectored(&self) -> bool {
        self.inner.is_write_vectored()
    }
}

/// A connection's [`Writes`], carried into each of its requests.
#[derive(Clone)]
#[doc(hidden)]
pub struct WriteFloor(pub Arc<Writes>);

/// The largest frame a response body hands hyper at once: a quarter of the floor, so what hyper
/// has taken of a body is known to the floor's measure, and 16 KiB at most, the default frame of
/// HTTP/2.
pub(crate) fn slice_of(pace: Pace) -> usize {
    usize::try_from(pace.min_bytes / 4)
        .unwrap_or(usize::MAX)
        .clamp(1, 16 * 1024)
}

/// Holds every response body to its connection's write floor (SEC-writes-held-to-pace-floor §1).
pub(crate) async fn responses(request: Request, next: Next) -> Response {
    let Some(WriteFloor(writes)) = request.extensions().get::<WriteFloor>().cloned() else {
        return next.run(request).await;
    };
    let slice = slice_of(writes.pace);
    let last_byte_alone = request.version() == axum::http::Version::HTTP_2;
    next.run(request).await.map(|inner| {
        let id = writes.body();
        Body::new(Watched {
            inner,
            rest: Bytes::new(),
            slice,
            last_byte_alone,
            writes,
            id,
        })
    })
}

/// A response body, telling its connection's [`Writes`] what it holds and when hyper takes it.
struct Watched {
    inner: Body,
    /// What is left of the inner body's last frame, handed on a slice at a time.
    rest: Bytes,
    slice: usize,
    /// The last byte of each frame of the inner body goes as a frame of its own, over HTTP/2.
    ///
    /// hyper hands a frame to h2 once the stream's window has room for one byte of it. Then it
    /// asks for the next. So when hyper asks past a frame, the window had room for all frames
    /// before it, and for one byte of it. A frame of one byte was then wholly within the window
    /// when hyper handed it. Without the split, the frame hyper handed last escapes the measure.
    /// That happens once the body ends or waits on its source. Its bytes then wait in h2 for a
    /// window the peer need never open.
    ///
    /// A frame is credited as taken when hyper asks past it, one step early: all but one byte of
    /// it may still wait. So the credit runs at most one slice ahead of the window. It shifts
    /// credit and does not add to it.
    last_byte_alone: bool,
    writes: Arc<Writes>,
    id: u64,
}

impl Drop for Watched {
    fn drop(&mut self) {
        self.writes.ended(self.id);
    }
}

impl hyper::body::Body for Watched {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
        let this = &mut *self;
        let mut data = if this.rest.is_empty() {
            match Pin::new(&mut this.inner).poll_frame(cx) {
                Poll::Pending => {
                    this.writes.polled(this.id, &Polled::Source);
                    return Poll::Pending;
                }
                Poll::Ready(Some(Ok(frame))) => match frame.into_data() {
                    Ok(data) => data,
                    Err(frame) => {
                        // Trailers end the body.
                        this.writes.ended(this.id);
                        return Poll::Ready(Some(Ok(frame)));
                    }
                },
                Poll::Ready(other) => {
                    this.writes.ended(this.id);
                    return Poll::Ready(other);
                }
            }
        } else {
            std::mem::take(&mut this.rest)
        };
        let kept = usize::from(this.last_byte_alone && data.len() > 1);
        let handed = this.slice.min(data.len() - kept);
        if data.len() > handed {
            this.rest = data.split_off(handed);
        }
        this.writes
            .polled(this.id, &Polled::Data(data.len() as u64));
        Poll::Ready(Some(Ok(Frame::data(data))))
    }

    fn is_end_stream(&self) -> bool {
        self.rest.is_empty() && self.inner.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        let inner = hyper::body::Body::size_hint(&self.inner);
        let rest = self.rest.len() as u64;
        let mut hint = SizeHint::new();
        hint.set_lower(inner.lower() + rest);
        if let Some(upper) = inner.upper() {
            hint.set_upper(upper + rest);
        }
        hint
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the socket took before any write waited is not credited to the first window: the
    /// floor counts from the first waiting byte. A connection that took megabytes and then stops
    /// taking is cut a window after its writes first wait, not two.
    /// Verifies: SEC-writes-held-to-pace-floor, Q-2
    #[test]
    fn bytes_taken_before_a_write_waits_do_not_count_for_its_first_window() {
        let pace = Pace {
            window: Duration::from_secs(60),
            min_bytes: 64 * 1024,
        };
        let writes = Writes::new(pace, None, None);
        writes.wrote(&Poll::Ready(Ok(8 << 20)));
        writes.wrote(&Poll::Pending);
        let now = Instant::now();
        assert!(
            matches!(writes.judge(now), Ok(Some(_))),
            "the first window runs from the first waiting byte"
        );
        assert_eq!(
            writes.judge(now + pace.window),
            Err(()),
            "the bytes taken before anything waited passed the first window"
        );
    }

    /// A body whose clock has run a whole window, and which then waits on its source before the
    /// connection's task judged the window, is judged on that task's next turn. The timer of the
    /// window's end has woken that task already. Its clock does not have to run again first.
    /// Verifies: SEC-writes-held-to-pace-floor, Q-2
    #[tokio::test]
    async fn a_body_window_paused_after_its_end_is_judged_without_its_clock() {
        let pace = Pace {
            window: Duration::from_millis(50),
            min_bytes: 64 * 1024,
        };
        let writes = Writes::new(pace, None, None);
        let id = writes.body();
        writes.polled(id, &Polled::Data(1024));
        // timed: the body's frame waits for the peer a whole window.
        tokio::time::sleep(pace.window).await;
        writes.polled(id, &Polled::Source);
        let mut cx = Context::from_waker(futures_util::task::noop_waker_ref());
        assert!(
            writes.watch(&mut None, &mut cx).is_err(),
            "the window the peer took a kilobyte in passed"
        );
    }

    /// Feeds `bytes` to a frame reader a byte at a time, as a peer that trickles would take them.
    fn framed(bytes: &[u8]) -> H2Events {
        let mut frames = H2Frames::default();
        for byte in bytes {
            frames.feed(std::slice::from_ref(byte));
        }
        frames.events
    }

    fn frame(kind: u8, flags: u8, stream: u32, payload: &[u8]) -> Vec<u8> {
        let len = u32::try_from(payload.len())
            .expect("a short payload")
            .to_be_bytes();
        let mut frame = vec![len[1], len[2], len[3], kind, flags];
        frame.extend_from_slice(&stream.to_be_bytes());
        frame.extend_from_slice(payload);
        frame
    }

    /// A response opens its stream with HEADERS that do not end it, and its stream ends once the
    /// whole DATA frame with END_STREAM is written, or a RST_STREAM is. Only DATA payload counts as
    /// bytes written to the peer, by stream: a PING's does not.
    /// Verifies: SEC-writes-held-to-pace-floor, Q-2
    #[test]
    fn http2_frames_open_and_end_their_streams() {
        let mut bytes = frame(H2Frames::HEADERS, 0x4, 1, &[0x88]);
        bytes.extend(frame(H2Frames::HEADERS, 0x5, 3, &[0x88]));
        bytes.extend(frame(0x6, 0, 0, &[0; 8]));
        bytes.extend(frame(H2Frames::DATA, 0, 1, &[7; 10]));
        let open = framed(&bytes);
        assert_eq!(open.opened, [1], "HEADERS with END_STREAM open no response");
        assert_eq!(open.closed, [3]);
        assert_eq!(open.data, [(1, 10)], "a PING's payload is no data");

        bytes.extend(frame(H2Frames::DATA, 0x1, 1, &[7; 5]));
        let mut last = framed(&bytes);
        assert_eq!(last.closed, [3, 1]);
        assert_eq!(last.data, [(1, 15)]);
        bytes.truncate(bytes.len() - 1);
        last = framed(&bytes);
        assert_eq!(
            last.closed,
            [3],
            "a stream ends once its last frame is written whole"
        );

        let reset = framed(&frame(H2Frames::RST_STREAM, 0, 5, &[0, 0, 0, 8]));
        assert_eq!(reset.closed, [5]);
    }

    /// The peer's END_STREAM ends only its request: the response goes on, so only the peer's
    /// RST_STREAM ends a stream for the floor. Its HEADERS begin a stream.
    /// Verifies: SEC-writes-held-to-pace-floor, Q-2
    #[test]
    fn a_peers_end_stream_leaves_the_response_open() {
        let mut peer = H2Frames {
            peers: true,
            ..H2Frames::default()
        };
        peer.feed(&frame(H2Frames::HEADERS, 0x5, 1, &[0x82]));
        peer.feed(&frame(H2Frames::DATA, 0x1, 3, &[]));
        assert_eq!(peer.events.opened, [1]);
        assert!(peer.events.closed.is_empty() && peer.events.data.is_empty());
        peer.feed(&frame(H2Frames::RST_STREAM, 0, 1, &[0, 0, 0, 8]));
        assert_eq!(peer.events.closed, [1]);
    }

    /// One side of a connection's frames, and the windows they keep.
    struct Wire {
        peer: H2Frames,
        ours: H2Frames,
        flow: H2Flow,
    }

    impl Wire {
        fn new() -> Self {
            Wire {
                peer: H2Frames {
                    peers: true,
                    ..H2Frames::default()
                },
                ours: H2Frames::default(),
                flow: H2Flow::default(),
            }
        }

        /// The peer sends `bytes` a byte at a time, as a peer that trickles would.
        fn read(&mut self, bytes: &[u8]) -> H2Told {
            for byte in bytes {
                self.peer.feed(std::slice::from_ref(byte));
            }
            self.flow
                .apply(&mut self.peer.events, &mut self.ours.events)
        }

        fn wrote(&mut self, bytes: &[u8]) -> H2Told {
            self.ours.feed(bytes);
            self.flow
                .apply(&mut self.peer.events, &mut self.ours.events)
        }
    }

    fn blocked(told: &H2Told) -> Vec<(u32, bool)> {
        let mut blocked = told.blocked.clone();
        blocked.sort_unstable();
        blocked
    }

    fn setting(id: u16, value: u32) -> Vec<u8> {
        let mut setting = id.to_be_bytes().to_vec();
        setting.extend_from_slice(&value.to_be_bytes());
        setting
    }

    /// The meter keeps the peer's windows as h2 does: a stream's starts at the initial window
    /// size and moves with each change of it, and each window grows by WINDOW_UPDATE and shrinks
    /// by the DATA written. A responding stream is blocked while its window or the connection's is
    /// spent, and once blocked, the DATA written to it is counted for the floor.
    /// Verifies: SEC-writes-held-to-pace-floor, Q-2
    #[test]
    fn the_peers_windows_block_its_streams_as_h2_keeps_them() {
        let mut wire = Wire::new();
        let mut request = frame(H2Frames::HEADERS, 0x5, 1, &[0x82]);
        request.extend(frame(H2Frames::HEADERS, 0x5, 3, &[0x82]));
        assert!(
            wire.read(&request).is_empty(),
            "a request opens no response"
        );
        let mut responses = frame(H2Frames::HEADERS, 0x4, 1, &[0x88]);
        responses.extend(frame(H2Frames::HEADERS, 0x4, 3, &[0x88]));
        assert_eq!(wire.wrote(&responses).opened, [1, 3]);

        let spent = wire.wrote(&frame(H2Frames::DATA, 0, 1, &vec![0; 65_535]));
        assert_eq!(
            blocked(&spent),
            [(1, true), (3, true)],
            "the connection's window is spent"
        );
        assert!(spent.data.is_empty(), "DATA before a stream blocked");

        let update = frame(H2Frames::WINDOW_UPDATE, 0, 0, &100_000u32.to_be_bytes());
        assert_eq!(blocked(&wire.read(&update)), [(3, false)]);

        let lowered = frame(
            H2Frames::SETTINGS,
            0,
            0,
            &setting(H2Frames::SETTINGS_INITIAL_WINDOW_SIZE, 0),
        );
        let mut acknowledged = frame(H2Frames::SETTINGS, H2Frames::ACK, 0, &[]);
        acknowledged.extend(&lowered);
        assert_eq!(blocked(&wire.read(&acknowledged)), [(3, true)]);

        let opened = frame(H2Frames::WINDOW_UPDATE, 0, 3, &10u32.to_be_bytes());
        assert_eq!(blocked(&wire.read(&opened)), [(3, false)]);
        let taken = wire.wrote(&frame(H2Frames::DATA, 0, 3, &[0; 10]));
        assert_eq!(blocked(&taken), [(3, true)]);
        assert_eq!(taken.data, [(3, 10)], "a stream once blocked is counted");

        let raised = frame(
            H2Frames::SETTINGS,
            0,
            0,
            &setting(H2Frames::SETTINGS_INITIAL_WINDOW_SIZE, 100),
        );
        assert_eq!(
            blocked(&wire.read(&raised)),
            [(3, false)],
            "a raised initial window opens the stream it had spent"
        );
        let trailers = frame(H2Frames::HEADERS, 0x5, 3, &[0x82]);
        assert!(
            wire.read(&trailers).is_empty(),
            "trailers begin no stream and leave its window"
        );
        assert_eq!(wire.flow.streams[&3].window, 100);

        let ended = wire.wrote(&frame(H2Frames::DATA, 0x1, 3, &[]));
        assert_eq!(ended.closed, [3]);
        let reset = wire.read(&frame(H2Frames::RST_STREAM, 0, 1, &[0, 0, 0, 8]));
        assert_eq!(reset.closed, [1]);
        assert!(wire.flow.streams.is_empty());
    }

    /// A WINDOW_UPDATE the peer sends before the response begins counts toward the stream's
    /// window, and the meter keeps windows for no more streams than h2 lets the peer have open.
    /// Verifies: SEC-writes-held-to-pace-floor, Q-2
    #[test]
    fn the_meter_keeps_windows_for_the_streams_h2_keeps() {
        let mut wire = Wire::new();
        let mut early = frame(H2Frames::HEADERS, 0x5, 1, &[0x82]);
        early.extend(frame(
            H2Frames::WINDOW_UPDATE,
            0,
            1,
            &1_000u32.to_be_bytes(),
        ));
        let _ = wire.read(&early);
        assert_eq!(wire.flow.streams[&1].window, H2_DEFAULT_WINDOW + 1_000);

        let mut flood = Vec::new();
        for id in 1..=2 * H2_STREAMS_KEPT as u32 {
            flood.extend(frame(H2Frames::HEADERS, 0x5, 2 * id + 1, &[0x82]));
        }
        wire.peer.feed(&flood);
        let _ = wire
            .flow
            .apply(&mut wire.peer.events, &mut wire.ours.events);
        assert_eq!(wire.flow.streams.len(), H2_STREAMS_KEPT);
    }

    fn told(
        opened: &[u32],
        closed: &[u32],
        blocked: &[(u32, bool)],
        data: &[(u32, u64)],
    ) -> H2Told {
        H2Told {
            opened: opened.to_vec(),
            closed: closed.to_vec(),
            blocked: blocked.to_vec(),
            data: data.to_vec(),
        }
    }

    /// A stream whose body has ended while its last frames wait in h2 behind a spent window is held
    /// to the floor until its last frame is written: with no DATA written to it for a window, the
    /// connection is cut. A tail that drains before the window ends is not.
    /// Verifies: SEC-writes-held-to-pace-floor, Q-2
    #[test]
    fn a_stream_whose_body_ended_is_judged_until_its_last_frame_is_written() {
        let pace = Pace {
            window: Duration::from_secs(60),
            min_bytes: 64 * 1024,
        };
        let stranded = Writes::new(pace, None, None);
        let id = stranded.body();
        stranded.framed(&told(&[1], &[], &[(1, true)], &[]));
        assert!(
            matches!(stranded.judge(Instant::now()), Ok(None)),
            "a stream whose body is live is the body's to judge"
        );
        stranded.ended(id);
        let now = Instant::now();
        assert!(
            matches!(stranded.judge(now), Ok(Some(_))),
            "the tail is timed"
        );
        assert_eq!(
            stranded.judge(now + pace.window),
            Err(()),
            "a tail the peer took nothing of for a window passed"
        );

        let drained = Writes::new(pace, None, None);
        let id = drained.body();
        drained.framed(&told(&[1], &[], &[(1, true)], &[]));
        drained.ended(id);
        drained.framed(&told(&[], &[1], &[], &[(1, 1024)]));
        assert!(
            matches!(drained.judge(Instant::now() + pace.window), Ok(None)),
            "a drained tail leaves nothing to judge"
        );
    }

    /// A blocked stream whose body waits on its own source has nothing waiting for the peer: while
    /// a tail drains above the floor beside it, the connection is kept, though that stream is
    /// written nothing for a window.
    /// Verifies: SEC-writes-held-to-pace-floor, Q-2
    #[test]
    fn a_blocked_stream_whose_body_waits_on_its_source_is_borne() {
        let pace = Pace {
            window: Duration::from_secs(60),
            min_bytes: 64 * 1024,
        };
        let writes = Writes::new(pace, None, None);
        let idle = writes.body();
        let tail = writes.body();
        writes.framed(&told(&[1, 3], &[], &[], &[]));
        writes.polled(idle, &Polled::Source);
        writes.ended(tail);
        writes.framed(&told(&[], &[], &[(1, true), (3, true)], &[]));
        writes.framed(&told(&[], &[], &[], &[(3, 64 * 1024)]));
        let now = Instant::now() + pace.window;
        assert!(
            writes.judge(now).is_ok(),
            "the stream waiting on its source was cut"
        );
        writes.framed(&told(&[], &[], &[], &[(3, 64 * 1024)]));
        assert!(
            writes.judge(now + pace.window).is_ok(),
            "the next window was cut"
        );
    }

    /// A peer that strands one stream's tail is cut, however much it takes of another stream:
    /// each blocked stream is judged on its own DATA. A stream the peer's windows do not hold is
    /// not judged, whatever it is written.
    /// Verifies: SEC-writes-held-to-pace-floor, Q-2
    #[test]
    fn a_stranded_tail_is_cut_whatever_the_peer_takes_of_another_stream() {
        let pace = Pace {
            window: Duration::from_secs(60),
            min_bytes: 64 * 1024,
        };
        let writes = Writes::new(pace, None, None);
        let _live = writes.body();
        let tail = writes.body();
        writes.framed(&told(&[1, 3], &[], &[], &[]));
        writes.ended(tail);
        writes.framed(&told(&[], &[], &[(3, true)], &[]));
        let now = Instant::now();
        // The meter passes no DATA of a stream never blocked; were it passed, it would not count.
        writes.framed(&told(&[], &[], &[], &[(1, 1 << 20)]));
        assert_eq!(
            writes.judge(now + pace.window),
            Err(()),
            "the stream the peer reads kept the stranded one"
        );

        let beside_idle = Writes::new(pace, None, None);
        let idle = beside_idle.body();
        let stranded = beside_idle.body();
        beside_idle.framed(&told(&[1, 3], &[], &[], &[]));
        beside_idle.polled(idle, &Polled::Source);
        beside_idle.ended(stranded);
        beside_idle.framed(&told(&[], &[], &[(1, true), (3, true)], &[]));
        assert_eq!(
            beside_idle.judge(Instant::now() + pace.window),
            Err(()),
            "two streams starved, and one body waits on its source"
        );

        let open = Writes::new(pace, None, None);
        let _live = open.body();
        let tail = open.body();
        open.framed(&told(&[1, 3], &[], &[], &[]));
        open.ended(tail);
        assert!(
            matches!(open.judge(Instant::now() + pace.window), Ok(None)),
            "a tail whose window is open waits on nothing but the socket"
        );
    }

    fn fed(frames: &[&[u8]]) -> Progress {
        let mut parser = Parser::default();
        for frame in frames {
            // A byte at a time, as a peer that trickles would send it.
            for byte in *frame {
                parser.feed(std::slice::from_ref(byte));
            }
        }
        parser.progress
    }

    /// A masked Ping carrying the most a control frame may: 125 bytes.
    fn full_ping() -> Vec<u8> {
        let mut ping = vec![0x89, 0x80 | 125, 1, 2, 3, 4];
        ping.extend(std::iter::repeat_n(5u8, 125));
        ping
    }

    /// A message is in flight from the first byte of its first data frame until its final frame
    /// has arrived whole, and only its data counts as progress; control frames between its
    /// fragments change neither.
    /// Verifies: DEV-nine-crates-transport-apart
    #[test]
    fn data_frames_carry_a_message_and_control_frames_do_not() {
        // A masked binary frame without FIN carrying 3 bytes, then a masked Ping with a payload.
        let first: &[u8] = &[0x02, 0x83, 1, 2, 3, 4, 9, 9, 9];
        let ping = full_ping();
        let ping: &[u8] = &ping;
        let progress = fed(&[first, ping]);
        assert!(progress.in_flight);
        assert_eq!(progress.data_bytes, 3, "a Ping's payload is no data");
        assert_eq!(progress.completed, 0);

        // The final continuation frame, with a 16-bit length of 200 bytes.
        let mut last = vec![0x80, 0xFE, 0x00, 0xC8, 1, 2, 3, 4];
        last.extend(std::iter::repeat_n(7u8, 200));
        let progress = fed(&[first, ping, &last]);
        assert!(!progress.in_flight);
        assert_eq!(progress.data_bytes, 203);
        assert_eq!(progress.completed, 1);
    }

    /// A socket that only pings has no message in flight.
    /// Verifies: DEV-nine-crates-transport-apart
    #[test]
    fn pings_alone_put_no_message_in_flight() {
        let ping = full_ping();
        let progress = fed(&[&ping, &ping, &ping]);
        assert!(!progress.in_flight);
        assert_eq!(progress.data_bytes, 0);
    }
}
