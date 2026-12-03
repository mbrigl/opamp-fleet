//! The floor on the pace of every request body and every WebSocket message (SEC-tls13-bounded-input-capped-waits §18).
//!
//! Nothing a listener serves has a deadline: a large upload over a slow link and a long-lived
//! session are both legitimate. What is not is a body or a message that has begun and then stalls
//! or trickles, holding its connection for as long as the peer likes. So once one has begun it must
//! deliver [`MIN_PACE_BYTES`] within every [`PACE_WINDOW`], or it is cut off: a body is answered
//! `408`, a WebSocket message closes its connection with `1008`. A connection with nothing in flight
//! is left alone.
//!
//! A message is judged by its data frames, read as they arrive (DEV-six-crates-tokio-axum-socket2 §5): a Ping between
//! two fragments of a message is not progress on it, and a peer that only pings has no message in
//! flight.
//!
//! What a listener writes is held to the same floor (SEC-writes-held-to-pace-floor §1): while bytes
//! wait for the peer, it must take [`MIN_PACE_BYTES`] within every [`PACE_WINDOW`], or the
//! connection ends ([`Writes`]).

use std::collections::{HashMap, HashSet};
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
pub(crate) struct Pace {
    pub(crate) window: Duration,
    pub(crate) min_bytes: u64,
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
pub(crate) struct Progress {
    /// A data message has begun and its final frame has not yet arrived whole.
    in_flight: bool,
    /// Payload bytes of data frames, in total.
    data_bytes: u64,
    /// Data messages completed, in total.
    completed: u64,
}

/// A WebSocket's stream, read through: it follows the frame headers as the bytes arrive and
/// records the progress of data messages, leaving the bytes themselves to the WebSocket library.
pub(crate) struct FrameMeter<S> {
    inner: S,
    parser: Parser,
}

impl<S> FrameMeter<S> {
    pub(crate) fn new(inner: S) -> Self {
        FrameMeter {
            inner,
            parser: Parser::default(),
        }
    }

    pub(crate) fn progress(&self) -> Progress {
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
pub(crate) struct Messages {
    pace: Pace,
    at_check: Progress,
}

impl Messages {
    pub(crate) fn new(pace: Pace) -> Self {
        Messages {
            pace,
            at_check: Progress::default(),
        }
    }

    pub(crate) fn window(&self) -> Duration {
        self.pace.window
    }

    /// One window passed, and `now` is what the reader has seen. `true` when a message in flight
    /// has fallen below the floor.
    pub(crate) fn check(&mut self, now: Progress) -> bool {
        let behind = now.in_flight
            && self.at_check.in_flight
            && now.completed == self.at_check.completed
            && now.data_bytes - self.at_check.data_bytes < self.pace.min_bytes;
        self.at_check = now;
        behind
    }

    /// The loop was busy past a check and read nothing meanwhile, so the peer's bytes waited on this
    /// side: the next window is the peer's to make, from here.
    pub(crate) fn rebase(&mut self, now: Progress) {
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
/// - an HTTP/2 stream's tail: what h2 still queues for a stream whose body has ended, until the
///   stream's last frame is written ([`H2Meter`]).
///
/// Each has windows of its own. A window's clock runs only while bytes wait for the peer: it
/// pauses while the socket takes what it is offered, and while a body waits on its own source.
/// One window below the floor cuts the whole connection.
pub(crate) struct Writes {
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
    streams: HashSet<u32>,
    /// The window of the streams' tails: its clock runs while more streams are open than bodies
    /// are live, and it counts the DATA bytes the connection writes.
    tail: Window,
}

impl WritesState {
    fn attention(&self, pace: Pace) -> bool {
        self.cut
            || self.socket.unjudged(pace)
            || self.tail.unjudged(pace)
            || self.bodies.values().any(|body| body.window.unjudged(pace))
    }

    /// Runs or pauses the tails' clock to what is open now; `true` when it started. Every body is
    /// counted from before its stream's response begins, so a stream open beyond the live bodies
    /// is one whose body has ended while h2 still queues its frames.
    fn retail(&mut self, now: Instant) -> bool {
        if self.streams.len() > self.bodies.len() {
            self.tail.run(now)
        } else {
            self.tail.pause(now);
            false
        }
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
        *self = Window {
            elapsed: Duration::ZERO,
            running: self.running.map(|_| now),
            taken: 0,
        };
        true
    }
}

/// What one response body holds.
#[derive(Default)]
struct BodyWait {
    window: Window,
    /// The bytes of the frame it yielded last, until hyper asks for the next.
    held: u64,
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
    pub(crate) fn upgraded(&self) {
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
                    bytes > 0 && body.window.run(now)
                }
                Polled::Source => {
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

    /// What the connection's HTTP/2 frames told: streams whose response began or ended, and DATA
    /// bytes written. A tail whose clock starts wakes the connection's task, so it is timed.
    fn framed(&self, opened: &[u32], closed: &[u32], data: u64) {
        let started = self.change(|state| {
            state.streams.extend(opened);
            for id in closed {
                state.streams.remove(id);
            }
            let started = state.retail(Instant::now());
            state.tail.taken += data;
            started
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
            let mut kept = state.socket.judge(now, pace) & state.tail.judge(now, pace);
            for body in state.bodies.values_mut() {
                kept &= body.window.judge(now, pace);
            }
            if !kept {
                state.cut = true;
                return Err(true);
            }
            Ok([state.socket.due(pace), state.tail.due(pace)]
                .into_iter()
                .chain(state.bodies.values().map(|body| body.window.due(pace)))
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
/// the frame headers and tells the connection's [`Writes`] which streams' responses are open and
/// how many DATA bytes the peer was written (SEC-writes-held-to-pace-floor §1). The bytes themselves
/// are hyper's.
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
        }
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
        // What the peer sends opens no response, and ends one only by a reset.
        let mut closed = std::mem::take(&mut self.read.events.closed);
        self.read.events.opened.clear();
        self.read.events.data = 0;
        let events = &mut self.written.events;
        closed.append(&mut events.closed);
        if events.opened.is_empty() && closed.is_empty() && events.data == 0 {
            return;
        }
        writes.framed(&events.opened, &closed, events.data);
        events.opened.clear();
        events.data = 0;
    }
}

/// What a run of frame bytes told, since it was last taken.
#[derive(Default)]
struct H2Events {
    /// Streams whose HEADERS began a response that goes on.
    opened: Vec<u32>,
    /// Streams that ended: a frame with END_STREAM, or RST_STREAM.
    closed: Vec<u32>,
    /// Payload bytes of DATA frames.
    data: u64,
}

/// Where a reader is in a sequence of HTTP/2 frames (RFC 9113 §4.1).
#[derive(Default)]
struct H2Frames {
    header: [u8; 9],
    have: usize,
    payload_left: u64,
    /// The frame being read is DATA.
    data: bool,
    /// The stream the frame being read ends, once its payload has passed.
    ends: Option<u32>,
    /// The frames are the peer's: its END_STREAM ends only its own half of a stream, while the
    /// response goes on, so only a RST_STREAM ends one.
    peers: bool,
    events: H2Events,
}

impl H2Frames {
    const DATA: u8 = 0x0;
    const HEADERS: u8 = 0x1;
    const RST_STREAM: u8 = 0x3;
    const END_STREAM: u8 = 0x1;

    fn feed(&mut self, mut bytes: &[u8]) {
        while !bytes.is_empty() {
            if self.payload_left > 0 {
                let taken = self.payload_left.min(bytes.len() as u64);
                if self.data {
                    self.events.data += taken;
                }
                self.payload_left -= taken;
                bytes = &bytes[usize::try_from(taken).unwrap_or(bytes.len())..];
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
        self.data = kind == Self::DATA;
        self.ends = None;
        match kind {
            Self::RST_STREAM => self.ends = Some(stream),
            _ if self.peers => {}
            Self::DATA | Self::HEADERS if ends => self.ends = Some(stream),
            Self::HEADERS => self.events.opened.push(stream),
            _ => {}
        }
        if self.payload_left == 0 {
            self.frame_done();
        }
    }

    fn frame_done(&mut self) {
        if let Some(stream) = self.ends.take() {
            self.events.closed.push(stream);
        }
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
pub(crate) struct WriteFloor(pub(crate) Arc<Writes>);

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
    /// bytes written to the peer: a PING's does not.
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
        assert_eq!(open.data, 10, "a PING's payload is no data");

        bytes.extend(frame(H2Frames::DATA, 0x1, 1, &[7; 5]));
        let mut last = framed(&bytes);
        assert_eq!(last.closed, [3, 1]);
        assert_eq!(last.data, 15);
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
    /// RST_STREAM ends a stream for the floor.
    /// Verifies: SEC-writes-held-to-pace-floor, Q-2
    #[test]
    fn a_peers_end_stream_leaves_the_response_open() {
        let mut peer = H2Frames {
            peers: true,
            ..H2Frames::default()
        };
        peer.feed(&frame(H2Frames::HEADERS, 0x5, 1, &[0x82]));
        peer.feed(&frame(H2Frames::DATA, 0x1, 3, &[]));
        assert!(peer.events.opened.is_empty() && peer.events.closed.is_empty());
        peer.feed(&frame(H2Frames::RST_STREAM, 0, 1, &[0, 0, 0, 8]));
        assert_eq!(peer.events.closed, [1]);
    }

    /// A stream whose body has ended while its last frames wait in h2 is held to the floor until
    /// its last frame is written: with no DATA written for a window, the connection is cut. A tail
    /// that drains before the window ends is not.
    /// Verifies: SEC-writes-held-to-pace-floor, Q-2
    #[test]
    fn a_stream_whose_body_ended_is_judged_until_its_last_frame_is_written() {
        let pace = Pace {
            window: Duration::from_secs(60),
            min_bytes: 64 * 1024,
        };
        let stranded = Writes::new(pace, None, None);
        let id = stranded.body();
        stranded.framed(&[1], &[], 1024);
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
        drained.framed(&[1], &[], 0);
        drained.ended(id);
        drained.framed(&[], &[1], 1024);
        assert!(
            matches!(drained.judge(Instant::now() + pace.window), Ok(None)),
            "a drained tail leaves nothing to judge"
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
    /// Verifies: DEV-six-crates-tokio-axum-socket2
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
    /// Verifies: DEV-six-crates-tokio-axum-socket2
    #[test]
    fn pings_alone_put_no_message_in_flight() {
        let ping = full_ping();
        let progress = fed(&[&ping, &ping, &ping]);
        assert!(!progress.in_flight);
        assert_eq!(progress.data_bytes, 0);
    }
}
