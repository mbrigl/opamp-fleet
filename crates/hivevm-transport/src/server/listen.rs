//! The listener a server is served on: TLS from the material the application hands it, the bounds
//! on connection setup, and what the handshake learned carried into every request.
//!
//! Every other limit an endpoint enforces starts at a request. A peer that completes the TCP
//! connection, sends a request line and falls silent reaches none of them, and would hold a task and
//! hyper's read buffer for as long as it likes. hyper defaults its HTTP/1 `header_read_timeout` to
//! 30 seconds, but the default is inert while no `Timer` is installed: `axum::serve` installs none,
//! and `axum_server` 0.9 installs one but turns the timeout off. Configuring the timeout without a
//! timer is worse: hyper panics. So [`Listener::serve`] sets both itself, resting on no
//! dependency's default, and every listener it builds goes through it.
//!
//! The bound is on **connection setup**, not on a request. A WebSocket session is long-lived and a
//! package download is as large as its artifact; a request timeout would break exactly those and
//! leave the slow peer untouched.

// DEV-ten-crates-drivers-apart.

use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use tokio::time::Instant;

use axum::extract::ConnectInfo;
use axum::{Extension, Router};
use axum_server::accept::Accept;
use axum_server::tls_rustls::{RustlsAcceptor, RustlsConfig};
use axum_server::Server;
use hyper_util::rt::{TokioIo, TokioTimer};
use rustls::pki_types::CertificateDer;
use rustls::server::WebPkiClientVerifier;
use rustls::ServerConfig;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;

use super::pace::{self, H2Meter, Pace, WriteFloor, Writes, MIN_PACE_BYTES, PACE_WINDOW};
use crate::loopback::is_loopback_literal;
use hivevm_tls::{
    certificates, private_key, provider, root_store, server_builder, Identity, PemError,
};

/// How long a connection may take to its first request, and an HTTP/1 request to its request line
/// and headers: hyper's own default, with the timer that makes it take effect. It bounds nothing
/// after a request is dispatched: not a WebSocket session, not a download.
pub const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(30);

/// The connections a listener holds at once unless the application states another cap
/// ([`Listener::with_max_connections`]).
pub const DEFAULT_MAX_CONNECTIONS: usize = 10_000;

/// The HTTP/2 streams one connection may have open at once.
// SEC-tls13-bounded-input-capped-waits.
pub const H2_MAX_CONCURRENT_STREAMS: u32 = 100;

/// How often an HTTP/2 connection is pinged.
// SEC-tls13-bounded-input-capped-waits.
pub const H2_KEEP_ALIVE_INTERVAL: Duration = Duration::from_secs(30);

/// How long a ping may go unanswered before the HTTP/2 connection is dropped.
// SEC-tls13-bounded-input-capped-waits.
pub const H2_KEEP_ALIVE_TIMEOUT: Duration = Duration::from_secs(20);

/// How long the TLS handshake may take before the connection is dropped — `axum_server`'s default,
/// stated so that every listener visibly has one.
pub const TLS_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

/// The connections past its cap a listener answers at once, when it answers them
/// ([`Listener::answering_past_the_cap`]). One past this budget is closed on accept, before any TLS
/// handshake.
// CLT-gateway-bounds-answered-downstreams §5.
pub const MAX_ANSWERED_PAST_THE_CAP: usize = 64;

/// Shuts listeners down. One handle may drain several; how long a drain may take is the caller's to
/// state.
///
/// It is `axum_server`'s handle plus what that one cannot reach: the WebSocket sessions, which
/// outlive the HTTP connection they were upgraded from and so are not counted by its drain. A
/// shutdown tells them at once, and the same deadline bounds them.
// DEV-ten-crates-drivers-apart §6; SEC-tls13-bounded-input-capped-waits §17.
#[derive(Clone, Debug)]
pub struct Handle {
    server: axum_server::Handle<SocketAddr>,
    /// `None` while serving; once shutting down, the deadline — `None` for a drain without one.
    shutdown: Arc<tokio::sync::watch::Sender<Option<Option<Instant>>>>,
    /// Until when the WebSocket sessions are told to close, each at an instant of its own drawn
    /// over the window; `None` tells them all at once.
    spread: Arc<std::sync::Mutex<Option<Instant>>>,
}

/// What a spread drain leaves after its window for the last sessions' close frames, before what is
/// still open is cut.
pub const SPREAD_GRACE: Duration = Duration::from_secs(2);

impl Default for Handle {
    fn default() -> Self {
        Self::new()
    }
}

impl Handle {
    /// A handle for listeners that have not started yet.
    #[must_use]
    pub fn new() -> Self {
        Handle {
            server: axum_server::Handle::new(),
            shutdown: Arc::new(tokio::sync::watch::channel(None).0),
            spread: Arc::default(),
        }
    }

    /// Stops accepting, and gives what is open `duration` to end — every connection still serving a
    /// request, and every WebSocket session, which is told to close now. `None` waits for as long
    /// as they take. Whatever is open at the deadline is cut before `serve` returns.
    pub fn graceful_shutdown(&self, duration: Option<Duration>) {
        self.shutdown
            .send_replace(Some(duration.map(|d| Instant::now() + d)));
        self.server.graceful_shutdown(duration);
    }

    /// Stops accepting at once and tells each WebSocket session to close at an instant drawn
    /// uniformly over `over`, so the peers come back spread rather than all at once; what is still
    /// open [`SPREAD_GRACE`] after the window is cut. A window of zero tells them all at once.
    // SRV-peer-is-host-or-certificate §3.
    pub fn drain_spread(&self, over: Duration) {
        *self.spread.lock().expect("spread lock") =
            (!over.is_zero()).then(|| Instant::now() + over);
        self.graceful_shutdown(Some(over + SPREAD_GRACE));
    }

    /// Stops accepting and cuts everything open at once.
    pub fn shutdown(&self) {
        self.shutdown.send_replace(Some(Some(Instant::now())));
        self.server.shutdown();
    }

    /// The HTTP connections currently open; upgraded WebSocket sessions are not among them.
    #[must_use]
    pub fn connection_count(&self) -> usize {
        self.server.connection_count()
    }

    /// The address the listener is bound to, once it serves; `None` if it ended first.
    pub async fn listening(&self) -> Option<SocketAddr> {
        self.server.listening().await
    }
}

/// The WebSocket sessions one listener has upgraded to: the signal that tells them to close, and
/// their tasks, so a shutdown can wait for them and cut what outlives its deadline.
#[derive(Clone)]
pub(crate) struct Sessions {
    shutdown: tokio::sync::watch::Receiver<Option<Option<Instant>>>,
    spread: Arc<std::sync::Mutex<Option<Instant>>>,
    /// This session's instant to close in a spread drain, drawn once: the loop that waits for it
    /// asks again after every message, and a draw each time would put it off for as long as the
    /// peer keeps sending.
    turn: Option<Instant>,
    tasks: Arc<std::sync::Mutex<tokio::task::JoinSet<()>>>,
}

impl Sessions {
    /// Runs one session as a task of this listener's.
    pub(crate) fn spawn(&self, session: impl Future<Output = ()> + Send + 'static) {
        let mut tasks = self.tasks.lock().expect("sessions lock");
        // Ended sessions are reaped here, so a long-lived listener holds no record of them.
        while tasks.try_join_next().is_some() {}
        tasks.spawn(session);
    }

    /// Resolves once the listener is shutting down and this session's turn to close has come: at
    /// once, or at an instant drawn over the window of a spread drain.
    pub(crate) async fn closing(&mut self) {
        let _ = self.shutdown.wait_for(Option::is_some).await;
        let turn = *self.turn.get_or_insert_with(|| {
            let now = Instant::now();
            let until = *self.spread.lock().expect("spread lock");
            until.map_or(now, |until| {
                let window = until.saturating_duration_since(now);
                let nanos = u64::try_from(window.as_nanos()).unwrap_or(u64::MAX);
                now + Duration::from_nanos(crate::random::below(nanos))
            })
        });
        tokio::time::sleep_until(turn).await;
    }
}

/// Whether a peer has to present a client certificate, and the CA it is verified against.
#[derive(Clone, Debug)]
pub enum ClientAuth {
    /// Server-authenticated TLS only.
    None,
    /// A certificate the peer offers must verify, but the handshake succeeds without one. The
    /// application decides per route whether to require it, through [`PeerCertificate`]. A
    /// listener that also serves a route reached without a certificate needs this.
    Optional { ca_pem: Vec<u8> },
    /// The handshake fails without a certificate that verifies. For a listener that speaks only
    /// OpAMP, where the CA is an access-control boundary.
    Required { ca_pem: Vec<u8> },
}

/// Why [`ServerTls::rustls_config`] cannot build a configuration. Each variant names the part
/// that cannot be used.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ServerTlsError {
    /// The certificate's PEM holds no certificate or a malformed one.
    #[error("the TLS certificate: {0}")]
    Certificate(#[source] PemError),
    /// The key's PEM holds no key or a malformed one.
    #[error("the TLS key: {0}")]
    Key(#[source] PemError),
    /// The client CA's PEM holds no certificate, a malformed one, or one that cannot be an anchor.
    #[error("the client CA: {0}")]
    ClientCa(#[source] PemError),
    /// The verifier of client certificates cannot be built.
    #[error("cannot build the client verifier: {0}")]
    Verifier(#[source] rustls::server::VerifierBuilderError),
    /// rustls refuses the certificate and the key as a pair.
    #[error("cannot use the TLS certificate and key: {0}")]
    Pair(#[source] rustls::Error),
    /// The ML-DSA certificate's PEM holds no certificate or a malformed one.
    #[error("the ML-DSA TLS certificate: {0}")]
    MlDsaCertificate(#[source] PemError),
    /// The issuer of the ML-DSA certificate cannot be read.
    #[error("the ML-DSA TLS certificate: cannot read its issuer")]
    MlDsaIssuer,
    /// The ML-DSA key's PEM holds no key or a malformed one.
    #[error("the ML-DSA TLS key: {0}")]
    MlDsaKey(#[source] PemError),
    /// rustls refuses the ML-DSA certificate and key as a pair.
    #[error("cannot use the ML-DSA TLS certificate and key: {0}")]
    MlDsaPair(#[source] rustls::Error),
    /// An ML-DSA identity is set, and the build serves none.
    #[error("the ML-DSA TLS certificate needs a build with the feature `post-quantum`")]
    MlDsaUnavailable,
}

/// Why [`Listener::serve`] stopped, or did not start.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ServeError {
    /// A listener without TLS on an address that is no loopback literal.
    #[error("refusing to serve {address} without TLS: plaintext is for the loopback alone")]
    Plaintext {
        /// The address the listener is bound to.
        address: SocketAddr,
    },
    /// The I/O error that stopped the listener.
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// What a listener serves TLS with.
#[derive(Clone, Debug)]
pub struct ServerTls {
    /// The certificate chain and key this listener presents.
    pub identity: Identity,
    pub client_auth: ClientAuth,
    /// A second, ML-DSA-65 chain and key, presented instead of `identity` to a peer whose
    /// ClientHello names the CA that issued it in `certificate_authorities` and offers `0x0905`.
    /// Only a build whose `hivevm-tls` verifies and loads ML-DSA-65 serves it; in any other,
    /// setting it fails [`rustls_config`](Self::rustls_config), naming the feature.
    // SEC-agent-plane-ml-dsa-chains §9.
    pub ml_dsa_identity: Option<Identity>,
}

impl ServerTls {
    /// The rustls configuration for this material, with HTTP/2 and HTTP/1.1 offered by ALPN.
    /// `ml_dsa_65` is whether the build serves an ML-DSA-65 identity, as
    /// [`hivevm_tls::ml_dsa::available`] answers; a caller passes that answer.
    ///
    /// # Errors
    /// Returns an error naming the part — certificate, key, or client CA — that cannot be used,
    /// and one naming the feature when `ml_dsa_identity` is set and `ml_dsa_65` is not.
    // DEV-post-quantum-in-tls-pki §5.
    pub fn rustls_config(&self, ml_dsa_65: bool) -> Result<Arc<ServerConfig>, ServerTlsError> {
        let certs = certificates(&self.identity.cert_pem).map_err(ServerTlsError::Certificate)?;
        let key = private_key(&self.identity.key_pem).map_err(ServerTlsError::Key)?;
        let builder = match &self.client_auth {
            ClientAuth::None => server_builder().with_no_client_auth(),
            ClientAuth::Optional { ca_pem } | ClientAuth::Required { ca_pem } => {
                let roots = root_store(ca_pem).map_err(ServerTlsError::ClientCa)?;
                let verifier = WebPkiClientVerifier::builder_with_provider(
                    Arc::new(roots),
                    Arc::new(provider()),
                );
                let verifier = if matches!(self.client_auth, ClientAuth::Optional { .. }) {
                    verifier.allow_unauthenticated()
                } else {
                    verifier
                };
                let verifier = verifier.build().map_err(ServerTlsError::Verifier)?;
                server_builder().with_client_cert_verifier(verifier)
            }
        };
        let mut config = match &self.ml_dsa_identity {
            None => builder
                .with_single_cert(certs, key)
                .map_err(ServerTlsError::Pair)?,
            Some(ml_dsa) if ml_dsa_65 => {
                let provider = provider();
                let classical = rustls::sign::CertifiedKey::from_der(certs, key, &provider)
                    .map_err(ServerTlsError::Pair)?;
                let chooser = ChooseChain::new(classical, ml_dsa, &provider)?;
                builder.with_cert_resolver(Arc::new(chooser))
            }
            Some(_) => return Err(ServerTlsError::MlDsaUnavailable),
        };
        // `RustlsConfig::from_config` leaves ALPN to the caller, unlike the from-PEM constructors,
        // and without it every HTTP/2 client fails the negotiation.
        config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
        // rustls follows the client's order by default, and a Go client puts AES-128-GCM first;
        // the listener's own order puts the suites with a 256-bit key first
        // (SEC-suites-prefer-256-bit-keys §3).
        config.ignore_client_order = true;
        Ok(Arc::new(config))
    }
}

/// The chain a listener with two identities presents: the ML-DSA one to a peer whose ClientHello
/// names the CA that issued it in `certificate_authorities` and offers `0x0905`, the classical one
/// to every other peer. The offered schemes alone never choose the ML-DSA chain, so a stack that
/// offers ML-DSA without holding the ML-DSA anchor still gets a chain it can verify.
// SEC-agent-plane-ml-dsa-chains §9.
#[derive(Debug)]
struct ChooseChain {
    classical: Arc<rustls::sign::CertifiedKey>,
    ml_dsa: Arc<rustls::sign::CertifiedKey>,
    /// The DER of the name of the CA that issued the ML-DSA certificate, as a ClientHello names it.
    ml_dsa_issuer: Vec<u8>,
}

impl ChooseChain {
    /// Both chains, the ML-DSA one read from `ml_dsa` with the key `provider` loads.
    fn new(
        classical: rustls::sign::CertifiedKey,
        ml_dsa: &Identity,
        provider: &rustls::crypto::CryptoProvider,
    ) -> Result<Self, ServerTlsError> {
        let certs = certificates(&ml_dsa.cert_pem).map_err(ServerTlsError::MlDsaCertificate)?;
        let ml_dsa_issuer =
            hivevm_tls::ml_dsa::issuer_of(&certs[0]).ok_or(ServerTlsError::MlDsaIssuer)?;
        let key = private_key(&ml_dsa.key_pem).map_err(ServerTlsError::MlDsaKey)?;
        let ml_dsa = rustls::sign::CertifiedKey::from_der(certs, key, provider)
            .map_err(ServerTlsError::MlDsaPair)?;
        Ok(Self {
            classical: Arc::new(classical),
            ml_dsa: Arc::new(ml_dsa),
            ml_dsa_issuer,
        })
    }
}

impl rustls::server::ResolvesServerCert for ChooseChain {
    fn resolve(
        &self,
        hello: rustls::server::ClientHello<'_>,
    ) -> Option<Arc<rustls::sign::CertifiedKey>> {
        let names_the_ca = hello.certificate_authorities().is_some_and(|authorities| {
            authorities
                .iter()
                .any(|name| name.as_ref() == self.ml_dsa_issuer.as_slice())
        });
        let offers_ml_dsa = hello
            .signature_schemes()
            .contains(&rustls::SignatureScheme::ML_DSA_65);
        Some(Arc::clone(if names_the_ca && offers_ml_dsa {
            &self.ml_dsa
        } else {
            &self.classical
        }))
    }
}

/// What the TLS handshake proved about the peer, in every request on that connection.
///
/// `None` means the peer presented no certificate, or the listener serves no TLS. A certificate
/// that is present has been verified against the client CA: rustls refuses a bad one during the
/// handshake, so this type never carries an unverified certificate. It proves membership of
/// whoever holds the CA's certificates, never which Agent is speaking.
#[derive(Clone, Debug, Default)]
pub struct PeerCertificate(pub Option<CertificateDer<'static>>);

impl PeerCertificate {
    #[must_use]
    pub fn present(&self) -> bool {
        self.0.is_some()
    }
}

/// What a listener that answers a connection past its cap tells the application of each one it
/// refuses: the peer's address, and the certificate it presented when it was answered. One closed
/// past [`MAX_ANSWERED_PAST_THE_CAP`] has presented none ([`Listener::answering_past_the_cap`]).
pub type PastTheCap =
    Arc<dyn Fn(Option<SocketAddr>, Option<&CertificateDer<'static>>) + Send + Sync>;

/// What fell below the write floor of a connection the listener cut.
// SEC-writes-held-to-pace-floor §5.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum StalledWrite {
    /// A response: its body, or what of it the socket did not take.
    Response,
    /// A WebSocket session's send: a message or a close frame.
    WebSocket,
}

impl StalledWrite {
    /// `response` or `websocket`.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            StalledWrite::Response => "response",
            StalledWrite::WebSocket => "websocket",
        }
    }
}

/// What a listener tells the application of each connection it cut because its peer took what was
/// written below the floor: the peer's address, the certificate it presented, and what fell below
/// ([`Listener::telling_stalled_writes`]). It runs on the connection's task and must not block.
pub type WriteCut =
    Arc<dyn Fn(Option<SocketAddr>, Option<&CertificateDer<'static>>, StalledWrite) + Send + Sync>;

/// A bound TCP listener, ready to serve a router.
pub struct Listener {
    listener: std::net::TcpListener,
    handle: Handle,
    tls: Option<Arc<ServerConfig>>,
    header_read_timeout: Duration,
    max_connections: usize,
    pace: (Duration, u64),
    max_new_per_sec: Option<u32>,
    past_the_cap: Option<PastTheCap>,
    write_cut: Option<WriteCut>,
    /// How often an HTTP/2 connection is pinged, and how long a ping may go unanswered:
    /// [`H2_KEEP_ALIVE_INTERVAL`] and [`H2_KEEP_ALIVE_TIMEOUT`], shortened only by a test.
    h2_keep_alive: (Duration, Duration),
}

impl Listener {
    /// A plain listener. `handle` drains it on shutdown, and one handle may drain several.
    #[must_use]
    pub fn new(listener: std::net::TcpListener, handle: Handle) -> Self {
        Listener {
            listener,
            handle,
            tls: None,
            header_read_timeout: HEADER_READ_TIMEOUT,
            pace: (PACE_WINDOW, MIN_PACE_BYTES),
            max_connections: DEFAULT_MAX_CONNECTIONS,
            max_new_per_sec: None,
            past_the_cap: None,
            write_cut: None,
            h2_keep_alive: (H2_KEEP_ALIVE_INTERVAL, H2_KEEP_ALIVE_TIMEOUT),
        }
    }

    /// Replaces [`H2_KEEP_ALIVE_INTERVAL`] and [`H2_KEEP_ALIVE_TIMEOUT`], for a test to drive them
    /// short: the bounds are no setting.
    // SEC-tls13-bounded-input-capped-waits §20.
    #[cfg(test)]
    fn with_h2_keep_alive(mut self, interval: Duration, timeout: Duration) -> Self {
        self.h2_keep_alive = (interval, timeout);
        self
    }

    /// Serves TLS with `config`, usually built by [`ServerTls::rustls_config`].
    ///
    /// The listener chooses the suite by its own order, whatever `config` says, so every TLS
    /// listener prefers the suites with a 256-bit key.
    // SEC-suites-prefer-256-bit-keys §3.
    #[must_use]
    pub fn with_tls(mut self, config: Arc<ServerConfig>) -> Self {
        let mut config = Arc::unwrap_or_clone(config);
        config.ignore_client_order = true;
        self.tls = Some(Arc::new(config));
        self
    }

    /// Replaces [`HEADER_READ_TIMEOUT`], which also bounds the time to a connection's first
    /// request — the seam a test drives, since nothing else makes a 30-second bound observable in
    /// a suite.
    #[must_use]
    pub fn with_header_read_timeout(mut self, timeout: Duration) -> Self {
        self.header_read_timeout = timeout;
        self
    }

    /// Sets the floor on the pace of bodies and messages, and with it the floor on what the
    /// listener writes: `min_bytes` within every `window`, once a body or a message has begun and
    /// while bytes wait for the peer. A listener that is not given one holds [`MIN_PACE_BYTES`]
    /// within every [`PACE_WINDOW`]. Whether the floors are a setting of a product is that
    /// product's rule.
    // SEC-tls13-bounded-input-capped-waits §18, SEC-writes-held-to-pace-floor §1.
    #[must_use]
    pub fn with_pace(mut self, window: Duration, min_bytes: u64) -> Self {
        self.pace = (window, min_bytes);
        self
    }

    /// Caps the connections held at once. A connection past the cap is closed on accept, before any
    /// TLS handshake, and the ones already held keep working.
    // SEC-tls13-bounded-input-capped-waits.
    #[must_use]
    pub fn with_max_connections(mut self, max: usize) -> Self {
        self.max_connections = max;
        self
    }

    /// Answers a connection past the cap instead of closing it on accept, up to
    /// [`MAX_ANSWERED_PAST_THE_CAP`] at once. Such a connection holds a place of that budget from
    /// its accept until it closes, takes no place of the cap and none of the rate of new
    /// connections. It completes its TLS handshake and is served HTTP/1.1 alone, whatever ALPN
    /// chose or the peer sends: its one request is answered `503` with a `Retry-After` of whole
    /// seconds drawn from 1 to 30, and the connection is closed after it. A peer that sends the
    /// HTTP/2 preface instead is closed on without an answer. Past the budget a connection is
    /// closed on accept, before any TLS handshake. `refused` is told of each connection answered,
    /// once its handshake is done, and of each one closed past the budget, on its accept.
    // CLT-gateway-bounds-answered-downstreams §2, §5, §6.
    #[must_use]
    pub fn answering_past_the_cap(
        mut self,
        refused: impl Fn(Option<SocketAddr>, Option<&CertificateDer<'static>>) + Send + Sync + 'static,
    ) -> Self {
        self.past_the_cap = Some(Arc::new(refused));
        self
    }

    /// Tells the application of each connection cut below the write floor: while bytes wait for the
    /// peer, it must take [`MIN_PACE_BYTES`] within every [`PACE_WINDOW`] of waiting. A window
    /// passes only when the peer took that many bytes in it. Its clock runs only while bytes wait,
    /// so a window with nothing left waiting is not judged. The bytes are a response frame hyper
    /// holds, one held for HTTP/2 flow control included, and a WebSocket message or close frame
    /// being sent. A window's clock pauses while a response body waits on its own source. A
    /// connection below the floor ends, every HTTP/2 stream on it included, and a WebSocket session
    /// on it sends no close frame. Every listener holds that floor and logs each cut; `cut` is told
    /// of each with the peer's address, the certificate it presented, and what fell below.
    ///
    /// `cut` runs on the task that polls the connection, inside its read or write. It must not
    /// block and must not wait for anything: an application that records the cut hands it to a
    /// task of its own, and the connection ends without waiting for the record.
    // SEC-writes-held-to-pace-floor §1, §2, §5.
    #[must_use]
    pub fn telling_stalled_writes(
        mut self,
        cut: impl Fn(Option<SocketAddr>, Option<&CertificateDer<'static>>, StalledWrite)
            + Send
            + Sync
            + 'static,
    ) -> Self {
        self.write_cut = Some(Arc::new(cut));
        self
    }

    /// Takes at most `rate` new connections a second. A connection past it is served HTTP/1.1
    /// alone, whatever ALPN chose: its one request is answered `503` with a `Retry-After` of whole
    /// seconds drawn from 1 to 30, so a fleet that comes back at once is spread rather than turned
    /// away together, and the connection is closed after it. A peer that sends the HTTP/2 preface
    /// instead is closed on without an answer. The connections already held keep working. Without
    /// it, a listener takes new connections as fast as they come; a rate of `0` throttles every
    /// one, which an application refuses before it gets here.
    // SEC-tls13-bounded-input-capped-waits §4.
    #[must_use]
    pub fn with_max_new_connections_per_sec(mut self, rate: u32) -> Self {
        self.max_new_per_sec = Some(rate);
        self
    }

    /// Serves `router` until the handle shuts the listener down. Every request carries the peer's
    /// address as `ConnectInfo<SocketAddr>` and the handshake's [`PeerCertificate`].
    ///
    /// # Errors
    /// [`ServeError::Io`] with the I/O error that stopped the listener, and
    /// [`ServeError::Plaintext`] for a listener without TLS on any address but `127.0.0.1` or
    /// `::1`.
    pub async fn serve(self, router: Router) -> Result<(), ServeError> {
        // Plaintext is for the loopback alone (specification Q-1): a listener reachable from the
        // network without TLS is refused before it accepts anything.
        if self.tls.is_none() {
            let address = self.listener.local_addr()?;
            if !is_loopback_literal(&address.ip().to_string()) {
                return Err(ServeError::Plaintext { address });
            }
        }
        // The runtime polls the listener; a blocking one would stall the worker it accepts on.
        self.listener.set_nonblocking(true)?;
        let server = axum_server::from_tcp(self.listener)?.handle(self.handle.server.clone());
        let slots = Slots::new(
            self.max_connections,
            self.pace,
            self.max_new_per_sec,
            self.past_the_cap,
            self.write_cut,
            self.header_read_timeout,
        );
        let pace = slots.pace();
        let sessions = Sessions {
            shutdown: self.handle.shutdown.subscribe(),
            spread: self.handle.spread.clone(),
            turn: None,
            tasks: Arc::default(),
        };
        let router = router
            .layer(axum::middleware::from_fn(pace::bodies))
            .layer(axum::middleware::from_fn(pace::responses))
            .layer(Extension(sessions.clone()));
        let served = match self.tls {
            None => {
                bounded(
                    server.acceptor(Plain(slots)),
                    self.header_read_timeout,
                    self.h2_keep_alive,
                    pace,
                )
                .serve(router.into_make_service())
                .await
            }
            Some(config) => {
                let acceptor = |config: Arc<ServerConfig>| {
                    RustlsAcceptor::new(RustlsConfig::from_config(config))
                        .handshake_timeout(TLS_HANDSHAKE_TIMEOUT)
                };
                // A connection past the rate is offered HTTP/1.1 alone: HTTP/2 has no
                // `Connection: close`, and a pooled HTTP/2 connection would be answered `503` for
                // as long as it lived.
                let mut throttled = (*config).clone();
                throttled.alpn_protocols = vec![b"http/1.1".to_vec()];
                bounded(
                    server.acceptor(Tls {
                        served: acceptor(config),
                        throttled: acceptor(Arc::new(throttled)),
                        slots,
                    }),
                    self.header_read_timeout,
                    self.h2_keep_alive,
                    pace,
                )
                .serve(router.into_make_service())
                .await
            }
        };
        // HTTP has drained. The sessions were told when the shutdown began; what is still open at
        // its deadline is cut here, so nothing a session does outlives `serve`. A listener that
        // stopped for another reason cuts its own sessions at once, and leaves the handle — which
        // other listeners may share — alone.
        let deadline = (*self.handle.shutdown.borrow()).unwrap_or(Some(Instant::now()));
        let mut tasks = std::mem::take(&mut *sessions.tasks.lock().expect("sessions lock"));
        let ended = async { while tasks.join_next().await.is_some() {} };
        match deadline {
            Some(deadline) => {
                let _ = tokio::time::timeout_at(deadline, ended).await;
            }
            None => ended.await,
        }
        tasks.abort_all();
        while tasks.join_next().await.is_some() {}
        Ok(served?)
    }
}

/// The header-read bound, with the timer it needs first: without the timer hyper discards the
/// default, and with the timeout set but no timer it panics. HTTP/2 has no header phase to time, so
/// it is bounded by its streams and its pings instead. Before either, hyper reads the first bytes
/// to tell the two apart with no timer of its own, so a peer that falls silent before its first
/// request, after the TCP connection or the TLS handshake, would hold its slot of the cap for good;
/// the same bound covers the time to the first request.
///
/// An HTTP/2 stream's queue is capped at one slice of `pace`: hyper hands h2 a frame only while
/// less than a slice waits there, so less than two slices wait at most. That queue is what a
/// peer can strand behind a SETTINGS frame that lowers its window, after the body ended; the
/// floor then judges it as the stream's tail ([`H2Meter`]). hyper's default is 400 KiB.
// SEC-tls13-bounded-input-capped-waits; SEC-writes-held-to-pace-floor §1.
fn bounded<A>(
    server: Server<SocketAddr, A>,
    header_read_timeout: Duration,
    (keep_alive_interval, keep_alive_timeout): (Duration, Duration),
    pace: Pace,
) -> Server<SocketAddr, A> {
    let mut server = server.first_request_timeout(header_read_timeout);
    let builder = server.http_builder();
    builder
        .http1()
        .timer(TokioTimer::new())
        .header_read_timeout(header_read_timeout);
    builder
        .http2()
        .timer(TokioTimer::new())
        .max_concurrent_streams(H2_MAX_CONCURRENT_STREAMS)
        .max_send_buf_size(pace::slice_of(pace))
        .keep_alive_interval(keep_alive_interval)
        .keep_alive_timeout(keep_alive_timeout);
    server
}

/// The connections a listener holds, against its cap, and the new ones it takes a second.
#[derive(Clone)]
struct Slots {
    held: Arc<AtomicUsize>,
    max: usize,
    pace: (Duration, u64),
    new: Option<Arc<std::sync::Mutex<Bucket>>>,
    /// Told of a connection past the cap, which is answered rather than closed; `None` closes it.
    past_the_cap: Option<PastTheCap>,
    /// Told of a connection cut below the write floor.
    write_cut: Option<WriteCut>,
    /// The connections answered past the cap, against [`MAX_ANSWERED_PAST_THE_CAP`].
    answered: Arc<AtomicUsize>,
    /// How long an answered connection may take to its one answer.
    answer_within: Duration,
}

/// What a listener does with a connection it accepted.
enum Taken {
    /// Within the cap: it holds a slot until it is dropped.
    Held(Counted),
    /// Past the cap, on a listener that answers it: `503`, then closed. It holds a place of the
    /// answered budget instead of a slot.
    Answered(Counted),
    /// Past the cap, or past the answered budget: closed on accept.
    Full,
}

/// The new connections a listener may still take: `rate` a second, at most `rate` at once.
struct Bucket {
    rate: f64,
    tokens: f64,
    at: Instant,
}

impl Bucket {
    fn new(rate: u32) -> Self {
        Bucket {
            rate: f64::from(rate),
            tokens: f64::from(rate),
            at: Instant::now(),
        }
    }

    /// Whether one more new connection is taken now.
    fn take(&mut self, now: Instant) -> bool {
        let elapsed = now.saturating_duration_since(self.at).as_secs_f64();
        self.tokens = (self.tokens + elapsed * self.rate).min(self.rate);
        self.at = now;
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

impl Slots {
    fn new(
        max: usize,
        pace: (Duration, u64),
        max_new_per_sec: Option<u32>,
        past_the_cap: Option<PastTheCap>,
        write_cut: Option<WriteCut>,
        answer_within: Duration,
    ) -> Self {
        Slots {
            held: Arc::new(AtomicUsize::new(0)),
            max,
            pace,
            new: max_new_per_sec.map(|rate| Arc::new(std::sync::Mutex::new(Bucket::new(rate)))),
            past_the_cap,
            write_cut,
            answered: Arc::new(AtomicUsize::new(0)),
            answer_within,
        }
    }

    /// Whether a new connection is within the rate; always, without one.
    fn within_rate(&self) -> bool {
        self.new.as_ref().is_none_or(|bucket| {
            bucket
                .lock()
                .expect("new connections lock")
                .take(Instant::now())
        })
    }

    /// One slot for `stream`; past the cap, a place of the answered budget, or [`Taken::Full`]
    /// when it is to be closed. One closed past the budget is refused here, on its accept.
    fn take(&self, stream: TcpStream, peer: Option<SocketAddr>) -> Taken {
        if take_one(&self.held, self.max) {
            wake_writers_finely(&stream, self.pace.1);
            let writes = Writes::new(self.pace(), peer, self.write_cut.clone());
            return Taken::Held(Counted {
                stream,
                held: self.held.clone(),
                writes: Some(Arc::new(writes)),
                timer: None,
            });
        }
        if self.past_the_cap.is_none() {
            return Taken::Full;
        }
        if take_one(&self.answered, MAX_ANSWERED_PAST_THE_CAP) {
            return Taken::Answered(Counted {
                stream,
                held: self.answered.clone(),
                writes: None,
                timer: None,
            });
        }
        self.refused(peer, None);
        Taken::Full
    }

    /// Tells the application of a connection past the cap that is being answered.
    fn refused(&self, peer: Option<SocketAddr>, certificate: Option<&CertificateDer<'static>>) {
        if let Some(refused) = &self.past_the_cap {
            refused(peer, certificate);
        }
    }

    /// The floor every connection of this listener is held to.
    fn pace(&self) -> Pace {
        Pace {
            window: self.pace.0,
            min_bytes: self.pace.1,
        }
    }
}

/// Sets `TCP_NOTSENT_LOWAT` to the floor, `MIN_PACE_BYTES` unless a test drives it short. Without
/// it Linux wakes a blocked writer only once a third of the send buffer has drained, which on a
/// fast connection grows to megabytes: coarser than the floor, so a peer that keeps it would be
/// cut. With it a writer is woken once less than half the threshold waits unsent. It bounds what
/// waits unsent, not what is in flight, so the throughput stays. A socket that refuses it is logged
/// and kept, as on every system without the option.
// SEC-writes-held-to-pace-floor §6.
fn wake_writers_finely(stream: &TcpStream, floor: u64) {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        let lowat = u32::try_from(floor).unwrap_or(u32::MAX);
        if let Err(e) = socket2::SockRef::from(stream).set_tcp_notsent_lowat(lowat) {
            tracing::debug!(error = %e, "cannot set TCP_NOTSENT_LOWAT on an accepted connection");
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    let _ = (stream, floor);
}

/// Takes one place of `count` when it holds fewer than `max`.
fn take_one(count: &AtomicUsize, max: usize) -> bool {
    if count.fetch_add(1, Ordering::AcqRel) < max {
        return true;
    }
    count.fetch_sub(1, Ordering::AcqRel);
    false
}

fn full() -> io::Error {
    io::Error::new(
        io::ErrorKind::ConnectionRefused,
        "the listener is at its connection cap",
    )
}

/// A stream that holds one place of its listener until it is dropped: a slot of the cap, or a
/// place of the answered budget past it.
///
/// It also holds a served connection to the write floor. hyper polls the connection's socket
/// whenever its task is woken, and this stream's timer wakes that task at the end of each window,
/// whatever hyper polls of the bodies. Below the floor every read and write fails, and hyper ends
/// the connection with every stream on it.
// SEC-writes-held-to-pace-floor §2.
struct Counted {
    stream: TcpStream,
    held: Arc<AtomicUsize>,
    /// What waits for the peer; `None` on a connection only answered `503`, which has a bound of
    /// its own.
    writes: Option<Arc<Writes>>,
    timer: Option<Pin<Box<tokio::time::Sleep>>>,
}

impl Counted {
    /// The connection's writes, to carry into its requests.
    fn floor(&self) -> Option<WriteFloor> {
        self.writes.clone().map(WriteFloor)
    }

    /// A connection only answered `503`: its writes are not held to the floor.
    fn answered_only(mut self) -> Self {
        self.writes = None;
        self.timer = None;
        self
    }

    /// Judges the windows that have passed, and times the next.
    fn watch(&mut self, cx: &mut Context<'_>) -> io::Result<()> {
        match &self.writes {
            Some(writes) => writes.watch(&mut self.timer, cx),
            None => Ok(()),
        }
    }

    fn wrote(
        &mut self,
        cx: &mut Context<'_>,
        written: Poll<io::Result<usize>>,
    ) -> Poll<io::Result<usize>> {
        let Some(writes) = &self.writes else {
            return written;
        };
        writes.wrote(&written);
        // A write that waits may have opened a window: it is timed from here.
        if written.is_pending() {
            if let Err(e) = self.watch(cx) {
                return Poll::Ready(Err(e));
            }
        }
        written
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        self.held.fetch_sub(1, Ordering::AcqRel);
    }
}

impl AsyncRead for Counted {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if let Err(e) = self.watch(cx) {
            return Poll::Ready(Err(e));
        }
        Pin::new(&mut self.stream).poll_read(cx, buf)
    }
}

impl AsyncWrite for Counted {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        if let Err(e) = self.watch(cx) {
            return Poll::Ready(Err(e));
        }
        let written = Pin::new(&mut self.stream).poll_write(cx, buf);
        self.wrote(cx, written)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        if let Err(e) = self.watch(cx) {
            return Poll::Ready(Err(e));
        }
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        if let Err(e) = self.watch(cx) {
            return Poll::Ready(Err(e));
        }
        let written = Pin::new(&mut self.stream).poll_write_vectored(cx, bufs);
        self.wrote(cx, written)
    }

    fn is_write_vectored(&self) -> bool {
        self.stream.is_write_vectored()
    }
}

/// `503` with a `Retry-After` of whole seconds drawn from 1 to 30, and the connection closed after
/// it.
fn unavailable() -> axum::response::Response {
    use axum::response::IntoResponse as _;
    let seconds = 1 + crate::random::below(30);
    (
        axum::http::StatusCode::SERVICE_UNAVAILABLE,
        [
            (axum::http::header::RETRY_AFTER, seconds.to_string()),
            (axum::http::header::CONNECTION, "close".to_string()),
        ],
    )
        .into_response()
}

/// Serves a connection answered past the cap or past the rate of new connections, within `within`,
/// and returns why it is not served on. It is served HTTP/1.1 alone, whatever ALPN chose: hyper's
/// HTTP/1 connection reads the HTTP/2 preface as an error and closes without an answer. Its one
/// request is answered [`unavailable`], and keep-alive is off, so the connection closes after it
/// whatever the request asked for.
// CLT-gateway-bounds-answered-downstreams §6, SEC-tls13-bounded-input-capped-waits §4.
async fn answer<S>(stream: S, within: Duration) -> io::Error
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let mut http1 = hyper::server::conn::http1::Builder::new();
    http1.keep_alive(false);
    let service = hyper::service::service_fn(|_request| async {
        Ok::<_, std::convert::Infallible>(unavailable())
    });
    let served = http1.serve_connection(TokioIo::new(stream), service);
    let _ = tokio::time::timeout(within, served).await;
    io::Error::new(
        io::ErrorKind::ConnectionRefused,
        "answered `503` past the connection cap or the rate of new connections",
    )
}

/// The per-connection extensions, attached to the router that serves the connection. The router is
/// what `into_make_service` hands an acceptor, and `Router::layer` attaches an extension without a
/// direct dependency on `tower`.
fn with_connection(
    service: Router,
    peer: Option<SocketAddr>,
    certificate: Option<CertificateDer<'static>>,
    pace: Pace,
    floor: Option<WriteFloor>,
) -> Router {
    let mut service = service
        .layer(Extension(PeerCertificate(certificate)))
        .layer(Extension(pace));
    if let Some(floor) = floor {
        service = service.layer(Extension(floor));
    }
    match peer {
        Some(peer) => service.layer(Extension(ConnectInfo(peer))),
        None => service,
    }
}

#[derive(Clone)]
struct Plain(Slots);

impl Accept<TcpStream, Router> for Plain {
    type Stream = H2Meter<Counted>;
    type Service = Router;
    type Future = Pin<Box<dyn Future<Output = io::Result<(Self::Stream, Router)>> + Send>>;

    fn accept(&self, stream: TcpStream, service: Router) -> Self::Future {
        let peer = stream.peer_addr().ok();
        // A connection past the cap takes no place in the rate.
        match self.0.take(stream, peer) {
            Taken::Held(stream) if !self.0.within_rate() => {
                let within = self.0.answer_within;
                let stream = stream.answered_only();
                Box::pin(async move { Err(answer(stream, within).await) })
            }
            Taken::Held(stream) => {
                let pace = self.0.pace();
                let floor = stream.floor();
                let stream = H2Meter::new(stream, floor.clone().map(|WriteFloor(writes)| writes));
                Box::pin(std::future::ready(Ok((
                    stream,
                    with_connection(service, peer, None, pace, floor),
                ))))
            }
            Taken::Answered(stream) => {
                self.0.refused(peer, None);
                let within = self.0.answer_within;
                Box::pin(async move { Err(answer(stream, within).await) })
            }
            Taken::Full => Box::pin(std::future::ready(Err(full()))),
        }
    }
}

#[derive(Clone)]
struct Tls {
    /// What a connection within the rate is served over.
    served: RustlsAcceptor,
    /// What a connection past it is served over: HTTP/1.1 alone.
    throttled: RustlsAcceptor,
    slots: Slots,
}

impl Accept<TcpStream, Router> for Tls {
    type Stream = H2Meter<<RustlsAcceptor as Accept<Counted, ()>>::Stream>;
    type Service = Router;
    type Future = Pin<Box<dyn Future<Output = io::Result<(Self::Stream, Router)>> + Send>>;

    fn accept(&self, stream: TcpStream, service: Router) -> Self::Future {
        let peer = stream.peer_addr().ok();
        // The slot is taken before the handshake: a peer that never completes one still counts,
        // and so does one answered past the cap, against the answered budget.
        let taken = self.slots.take(stream, peer);
        // So is its place in the rate of new connections, unless it is past the cap; one past the
        // rate completes the handshake and is answered `503`, so the peer learns when to come back,
        // and so does one past the cap on a listener that answers it.
        let within = matches!(taken, Taken::Held(_)) && self.slots.within_rate();
        let inner = if within {
            self.served.clone()
        } else {
            self.throttled.clone()
        };
        let pace = self.slots.pace();
        let slots = self.slots.clone();
        Box::pin(async move {
            let (stream, past_the_cap) = match taken {
                Taken::Held(stream) if within => (stream, false),
                Taken::Held(stream) => {
                    let (stream, _) = inner.accept(stream.answered_only(), ()).await?;
                    // Answered here, as past the cap: the server would serve HTTP/2 to a peer
                    // that sends the preface, on a connection that never closes
                    // (SEC-tls13-bounded-input-capped-waits §4).
                    return Err(answer(stream, slots.answer_within).await);
                }
                Taken::Answered(stream) => (stream, true),
                Taken::Full => return Err(full()),
            };
            // The acceptor completes the handshake alone: what it would wrap the service in
            // (`TlsService`, axum-server 0.9) hands the router no extensions of this connection, so
            // it wraps nothing, and the router is the one chosen above.
            let (stream, _) = inner.accept(stream, ()).await?;
            // What is here was verified against the client CA: rustls completed the handshake, and
            // a certificate it could not chain never gets this far.
            let certificate = stream
                .get_ref()
                .1
                .peer_certificates()
                .and_then(|chain| chain.first().cloned());
            let floor = stream.get_ref().0.floor();
            if let Some(WriteFloor(writes)) = &floor {
                writes.presented(certificate.as_ref());
            }
            if past_the_cap {
                slots.refused(peer, certificate.as_ref());
                // Answered here, not by the server: it would serve HTTP/2 to a peer that sends the
                // preface, whatever ALPN chose (CLT-gateway-bounds-answered-downstreams §6).
                return Err(answer(stream, slots.answer_within).await);
            }
            let stream = H2Meter::new(stream, floor.clone().map(|WriteFloor(writes)| writes));
            Ok((
                stream,
                with_connection(service, peer, certificate, pace, floor),
            ))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bucket of 200 a second takes exactly 200 new connections at one instant and refuses the
    /// rest, then takes 10 more after 50 ms: the rate, without the timing of a real listener.
    /// Verifies: SEC-tls13-bounded-input-capped-waits
    #[test]
    fn the_bucket_takes_its_rate_and_refills_at_it() {
        let mut bucket = Bucket::new(200);
        let now = Instant::now();
        let taken = (0..300).filter(|_| bucket.take(now)).count();
        assert_eq!(taken, 200);
        let later = now + Duration::from_millis(50);
        let refilled = (0..300).filter(|_| bucket.take(later)).count();
        assert_eq!(refilled, 10);
        // It never holds more than a second's worth.
        let much_later = later + Duration::from_secs(60);
        assert_eq!((0..300).filter(|_| bucket.take(much_later)).count(), 200);
    }

    /// Each connection a listener holds is woken for writing at the floor: `TCP_NOTSENT_LOWAT`
    /// is set to `MIN_PACE_BYTES`, so the floor sees what the peer takes.
    /// Verifies: SEC-writes-held-to-pace-floor, Q-2
    #[cfg(any(target_os = "linux", target_os = "android"))]
    #[tokio::test]
    async fn a_held_connection_is_woken_for_writing_at_the_floor() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let address = listener.local_addr().expect("address");
        let _client = TcpStream::connect(address).await.expect("connect");
        let (accepted, peer) = listener.accept().await.expect("accept");
        let slots = Slots::new(
            1,
            (PACE_WINDOW, MIN_PACE_BYTES),
            None,
            None,
            None,
            HEADER_READ_TIMEOUT,
        );
        let Taken::Held(counted) = slots.take(accepted, Some(peer)) else {
            panic!("the connection was not held");
        };
        let lowat = socket2::SockRef::from(&counted.stream)
            .tcp_notsent_lowat()
            .expect("read the option");
        assert_eq!(u64::from(lowat), MIN_PACE_BYTES);
    }

    /// A slot of one connection, held to the default floor.
    fn one_slot() -> Slots {
        Slots::new(
            1,
            (PACE_WINDOW, MIN_PACE_BYTES),
            None,
            None,
            None,
            HEADER_READ_TIMEOUT,
        )
    }

    /// The meter of a held connection tells that connection's own writes, the ones its requests
    /// carry as their floor.
    fn metered_to_its_floor<S>(stream: &H2Meter<S>, counted: &Counted) {
        let Some(WriteFloor(floor)) = counted.floor() else {
            panic!("the held connection has no floor");
        };
        let writes = stream.writes().expect("the connection is metered");
        assert!(
            Arc::ptr_eq(writes, &floor),
            "the meter tells other writes than the connection's"
        );
    }

    /// The plain acceptor wraps each connection it holds in the HTTP/2 meter, telling the
    /// connection's own writes, so a tail stranded in h2 is judged on the live path.
    /// Verifies: SEC-writes-held-to-pace-floor, Q-2
    #[tokio::test]
    async fn the_plain_acceptor_meters_each_connection_it_holds() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let address = listener.local_addr().expect("address");
        let _client = TcpStream::connect(address).await.expect("connect");
        let (accepted, _) = listener.accept().await.expect("accept");
        let (stream, _) = Plain(one_slot())
            .accept(accepted, Router::new())
            .await
            .expect("held");
        metered_to_its_floor(&stream, stream.get_ref());
    }

    /// The TLS acceptor wraps each connection it holds in the HTTP/2 meter above TLS, where the
    /// frames are plain, telling the connection's own writes.
    /// Verifies: SEC-writes-held-to-pace-floor, Q-2
    #[tokio::test]
    async fn the_tls_acceptor_meters_each_connection_it_holds() {
        hivevm_tls::install_ring_provider();
        let key = rcgen::KeyPair::generate().expect("key");
        let cert = rcgen::CertificateParams::new(vec!["localhost".to_string()])
            .expect("parameters")
            .self_signed(&key)
            .expect("self-sign");
        let config = ServerTls {
            ml_dsa_identity: None,
            identity: Identity {
                cert_pem: cert.pem().into_bytes(),
                key_pem: key.serialize_pem().into_bytes().into(),
            },
            client_auth: ClientAuth::None,
        }
        .rustls_config(true)
        .expect("server config");
        let acceptor = RustlsAcceptor::new(RustlsConfig::from_config(config));
        let tls = Tls {
            served: acceptor.clone(),
            throttled: acceptor,
            slots: one_slot(),
        };

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let port = listener.local_addr().expect("address").port();
        let roots = root_store(cert.pem().as_bytes()).expect("roots");
        let (done, finished) = std::sync::mpsc::channel::<()>();
        let client = tokio::task::spawn_blocking(move || {
            let mut config = hivevm_tls::client_builder()
                .with_root_certificates(roots)
                .with_no_client_auth();
            config.alpn_protocols = vec![b"h2".to_vec()];
            let mut tls = rustls::ClientConnection::new(
                Arc::new(config),
                "localhost".try_into().expect("name"),
            )
            .expect("client");
            let mut tcp = std::net::TcpStream::connect(("127.0.0.1", port)).expect("connect");
            while tls.is_handshaking() {
                tls.complete_io(&mut tcp).expect("handshake");
            }
            // Held open until the acceptor's side is checked.
            let _ = finished.recv();
        });
        let (accepted, _) = listener.accept().await.expect("accept");
        let (stream, _) = tls.accept(accepted, Router::new()).await.expect("held");
        metered_to_its_floor(&stream, stream.get_ref().get_ref().0);
        drop(done);
        client.await.expect("the client's thread");
    }

    /// An HTTP/2 stream whose peer opened a wide window and then stopped reading queues less than
    /// two slices in h2, not hyper's default of 400 KiB. The connection is served with the builder
    /// of [`bounded`]. The socket is a duplex of fixed size, so what the body hands past it is the
    /// stream's queue alone, on every platform. Paused time advances only once every task waits,
    /// so the body is counted when nothing more can be handed.
    /// Verifies: SEC-writes-held-to-pace-floor, Q-2
    #[tokio::test(start_paused = true)]
    async fn an_http2_stream_whose_peer_stops_reading_queues_about_two_slices() {
        use futures_util::{stream, StreamExt as _};
        use tokio::io::AsyncWriteExt as _;

        const SOCKET: usize = 16 * 1024;
        const CHUNK: usize = 1024;
        let pace = Pace {
            window: PACE_WINDOW,
            min_bytes: MIN_PACE_BYTES,
        };
        let slice = pace::slice_of(pace);
        let (mut peer, served) = tokio::io::duplex(SOCKET);
        // `bind` opens no socket; the builder is the one every listener serves with.
        let mut server = bounded(
            axum_server::bind(SocketAddr::from(([127, 0, 0, 1], 0))),
            HEADER_READ_TIMEOUT,
            (Duration::from_secs(30), Duration::from_secs(20)),
            pace,
        );
        let builder = server.http_builder().clone();
        let pulled = Arc::new(AtomicUsize::new(0));
        let counted = pulled.clone();
        let service = hyper::service::service_fn(move |_| {
            let counted = counted.clone();
            let chunks = stream::iter(0..1024).map(move |_| {
                counted.fetch_add(CHUNK, Ordering::Relaxed);
                Ok::<_, io::Error>(axum::body::Bytes::from(vec![0u8; CHUNK]))
            });
            async move {
                Ok::<_, std::convert::Infallible>(hyper::Response::new(
                    axum::body::Body::from_stream(chunks),
                ))
            }
        });
        tokio::spawn(async move {
            let _ = builder
                .serve_connection(TokioIo::new(served), service)
                .await;
        });

        // The preface, a stream window and a connection window of 16 MiB, and one GET; then the
        // peer reads nothing.
        let mut frames = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n".to_vec();
        frames.extend_from_slice(&[0, 0, 6, 0x4, 0, 0, 0, 0, 0]);
        frames.extend_from_slice(&[0, 0x4, 0x01, 0, 0, 0]);
        frames.extend_from_slice(&[0, 0, 4, 0x8, 0, 0, 0, 0, 0]);
        frames.extend_from_slice(&[0x01, 0, 0, 0]);
        // `:method GET`, `:scheme http`, `:path /` from the static table, and `:authority a`.
        let header_block = [0x82, 0x86, 0x84, 0x41, 1, b'a'];
        frames.extend_from_slice(&[0, 0, header_block.len() as u8, 0x1, 0x5, 0, 0, 0, 1]);
        frames.extend_from_slice(&header_block);
        peer.write_all(&frames).await.expect("write the request");

        // timed: paused time; it returns only once every task waits and nothing more is handed.
        tokio::time::sleep(Duration::from_secs(1)).await;
        let pulled = pulled.load(Ordering::Relaxed);
        assert!(
            pulled > SOCKET,
            "the response did not fill the socket: {pulled} bytes"
        );
        // The socket, less than two slices in the stream's queue, and the chunk hyper 1.13 holds
        // in `PipeToSendStream`: 16 + 2 × 16 + 1 = 49 KiB at the default floor. Measured on Linux
        // with the queue capped at 1, 2, 3 and 4 slices: 33, 49, 65 and 81 KiB. So a cap of one
        // slice passes, and a cap of two fails.
        let bound = SOCKET + 2 * slice + CHUNK;
        assert!(
            pulled < bound,
            "the body handed {pulled} bytes past a full socket, not less than {bound}"
        );
        drop(peer);
    }

    /// A stream that holds a served connection to its write floor, as [`Counted`] does a socket.
    struct Watching<S> {
        inner: S,
        writes: Arc<Writes>,
        timer: Option<Pin<Box<tokio::time::Sleep>>>,
    }

    impl<S: AsyncRead + Unpin> AsyncRead for Watching<S> {
        fn poll_read(
            mut self: Pin<&mut Self>,
            cx: &mut Context<'_>,
            buf: &mut ReadBuf<'_>,
        ) -> Poll<io::Result<()>> {
            let this = &mut *self;
            this.writes.watch(&mut this.timer, cx)?;
            Pin::new(&mut this.inner).poll_read(cx, buf)
        }
    }

    impl<S: AsyncWrite + Unpin> AsyncWrite for Watching<S> {
        fn poll_write(
            mut self: Pin<&mut Self>,
            cx: &mut Context<'_>,
            buf: &[u8],
        ) -> Poll<io::Result<usize>> {
            let this = &mut *self;
            this.writes.watch(&mut this.timer, cx)?;
            Pin::new(&mut this.inner).poll_write(cx, buf)
        }

        fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
            Pin::new(&mut self.inner).poll_flush(cx)
        }

        fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
            Pin::new(&mut self.inner).poll_shutdown(cx)
        }
    }

    /// What came of one HTTP/2 GET served on a duplex socket of 16 KiB.
    struct Served {
        /// The connection ended within three windows of the peer reading again.
        ended: bool,
        /// From the request to the end, or to the read's own deadline.
        lasted: Duration,
        /// What the peer read.
        read: usize,
    }

    const BODY: usize = 40 * 1024;

    /// Serves `router` on one connection over `served`, as a listener does: the builder of
    /// [`bounded`] with its pings stretched past the test, the router's floor layer, and the
    /// connection's [`H2Meter`] and watch.
    fn serve_metered(served: tokio::io::DuplexStream, router: Router, pace: Pace) {
        let never = Duration::from_secs(3600);
        let mut server = bounded(
            axum_server::bind(SocketAddr::from(([127, 0, 0, 1], 0))),
            HEADER_READ_TIMEOUT,
            (never, never),
            pace,
        );
        let builder = server.http_builder().clone();
        let writes = Arc::new(Writes::new(pace, None, None));
        let router = router
            .layer(axum::middleware::from_fn(pace::responses))
            .layer(Extension(WriteFloor(writes.clone())));
        let stream = Watching {
            inner: H2Meter::new(served, Some(writes.clone())),
            writes,
            timer: None,
        };
        tokio::spawn(async move {
            let _ = builder
                .serve_connection(
                    TokioIo::new(stream),
                    hyper_util::service::TowerToHyperService::new(router),
                )
                .await;
        });
    }

    /// Serves one GET of a body of [`BODY`] bytes over HTTP/2, with the builder of [`bounded`],
    /// its pings stretched past the test, and the router's floor layer. The peer opens wide
    /// windows and reads nothing until the body has ended, so its last frames wait in h2's queue.
    /// With `strand`, it then lowers its stream window to zero by a SETTINGS frame. With
    /// `ends_request`, its GET ends by an empty DATA frame instead of its HEADERS, before the
    /// SETTINGS. With `beside`, it also GETs a body of 16 KiB every ten seconds on a second
    /// stream, its first after the first body has ended, and opens that stream's window again past
    /// the SETTINGS. Then it reads all there is, and answers nothing.
    async fn served_h2(strand: bool, ends_request: bool, beside: bool) -> Served {
        use futures_util::{stream, StreamExt as _};
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

        const SOCKET: usize = 16 * 1024;
        const CHUNK: usize = 1024;
        let pace = Pace {
            window: PACE_WINDOW,
            min_bytes: MIN_PACE_BYTES,
        };
        let (mut peer, served) = tokio::io::duplex(SOCKET);
        let router = Router::new()
            .route(
                "/",
                axum::routing::get(|| async {
                    let chunks = stream::iter(0..BODY / CHUNK)
                        .map(|_| Ok::<_, io::Error>(axum::body::Bytes::from(vec![0u8; CHUNK])));
                    axum::body::Body::from_stream(chunks)
                }),
            )
            .route(
                "/slow",
                axum::routing::get(|| async {
                    let chunks = stream::unfold(0u8, |sent| async move {
                        // The source's own pace, 96 KiB a window, begins once the first
                        // stream's body has ended.
                        // timed: paused time; the pace is the source's, not an event to wait on.
                        tokio::time::sleep(Duration::from_secs(10)).await;
                        let chunk = axum::body::Bytes::from(vec![0u8; 16 * 1024]);
                        (sent < 30).then_some((Ok::<_, io::Error>(chunk), sent + 1))
                    });
                    axum::body::Body::from_stream(chunks)
                }),
            );
        serve_metered(served, router, pace);

        // The preface, a stream window and a connection window of 16 MiB, and one GET.
        let mut frames = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n".to_vec();
        frames.extend_from_slice(&[0, 0, 6, 0x4, 0, 0, 0, 0, 0]);
        frames.extend_from_slice(&[0, 0x4, 0x01, 0, 0, 0]);
        frames.extend_from_slice(&[0, 0, 4, 0x8, 0, 0, 0, 0, 0]);
        frames.extend_from_slice(&[0x01, 0, 0, 0]);
        // `:method GET`, `:scheme http`, `:path /` from the static table, and `:authority a`.
        let header_block = [0x82, 0x86, 0x84, 0x41, 1, b'a'];
        let flags = if ends_request { 0x4 } else { 0x5 };
        frames.extend_from_slice(&[0, 0, header_block.len() as u8, 0x1, flags, 0, 0, 0, 1]);
        frames.extend_from_slice(&header_block);
        if beside {
            // `:path /slow` as a literal of the static table's name.
            let header_block = [
                0x82, 0x86, 0x04, 5, b'/', b's', b'l', b'o', b'w', 0x41, 1, b'a',
            ];
            frames.extend_from_slice(&[0, 0, header_block.len() as u8, 0x1, 0x5, 0, 0, 0, 3]);
            frames.extend_from_slice(&header_block);
        }
        let began = Instant::now();
        peer.write_all(&frames).await.expect("write the request");
        // timed: paused time; it returns only once every task waits and the body has ended.
        tokio::time::sleep(Duration::from_secs(1)).await;

        if ends_request {
            peer.write_all(&[0, 0, 0, 0x0, 0x1, 0, 0, 0, 1])
                .await
                .expect("end the request");
        }
        if strand {
            // SETTINGS_INITIAL_WINDOW_SIZE of 0.
            peer.write_all(&[0, 0, 6, 0x4, 0, 0, 0, 0, 0, 0, 0x4, 0, 0, 0, 0])
                .await
                .expect("write the SETTINGS");
        }
        if beside {
            // The second stream's window opened by the 16 MiB the SETTINGS took from it.
            peer.write_all(&[0, 0, 4, 0x8, 0, 0, 0, 0, 3, 0x01, 0, 0, 0])
                .await
                .expect("write the WINDOW_UPDATE");
        }
        // timed: paused time; the server reads what the peer sent while its socket is still full.
        tokio::time::sleep(Duration::from_secs(1)).await;
        let mut read = 0;
        let mut buf = vec![0u8; 64 * 1024];
        let ended = tokio::time::timeout(3 * PACE_WINDOW, async {
            loop {
                match peer.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => read += n,
                }
            }
        })
        .await
        .is_ok();
        Served {
            ended,
            lasted: began.elapsed(),
            read,
        }
    }

    /// The connection was cut a window after the body ended, with part of it stranded.
    fn cut_a_window_after_the_body(served: &Served) {
        assert!(served.ended, "the connection outlived its stranded tail");
        // The tail's window runs from the end of the body, at once in paused time.
        assert!(
            served.lasted >= PACE_WINDOW && served.lasted < PACE_WINDOW + Duration::from_secs(3),
            "the connection was cut after {:?}, not a window after the body ended",
            served.lasted
        );
        assert!(
            served.read < BODY,
            "the peer read the whole body ({} bytes): nothing was stranded",
            served.read
        );
    }

    /// A peer that strands a response's last frames in h2 is cut by the write floor. Its SETTINGS
    /// frame lowers its stream window after the body ended. h2 applies the SETTINGS before it
    /// writes the queue, and the frames wait for a window the peer never opens. Nothing waits on
    /// the socket and no body is left.
    /// Verifies: SEC-writes-held-to-pace-floor, Q-2
    #[tokio::test(start_paused = true)]
    async fn an_http2_peer_that_strands_a_response_behind_a_lowered_window_is_cut() {
        cut_a_window_after_the_body(&served_h2(true, false, false).await);
    }

    /// A peer that ends its own request before it strands the response is cut all the same: its
    /// END_STREAM ends only its half of the stream.
    /// Verifies: SEC-writes-held-to-pace-floor, Q-2
    #[tokio::test(start_paused = true)]
    async fn an_http2_peer_that_ends_its_request_and_strands_the_response_is_cut() {
        cut_a_window_after_the_body(&served_h2(true, true, false).await);
    }

    /// A peer that strands one response is cut, though it takes another on the same connection
    /// above the floor all the while: each stream the peer's windows hold is judged on its own.
    /// Verifies: SEC-writes-held-to-pace-floor, Q-2
    #[tokio::test(start_paused = true)]
    async fn an_http2_peer_that_strands_a_response_while_it_reads_another_is_cut() {
        let served = served_h2(true, false, true).await;
        assert!(
            served.ended,
            "the stream the peer reads kept the stranded one"
        );
        assert!(
            served.read > BODY,
            "the peer read {} bytes: the other stream was not read",
            served.read
        );
        assert!(
            served.lasted < PACE_WINDOW + Duration::from_secs(3),
            "the connection was cut after {:?}, not a window after the body ended",
            served.lasted
        );
    }

    /// A peer that takes the whole response keeps its connection past three windows: with every
    /// stream ended, nothing waits for it.
    /// Verifies: SEC-writes-held-to-pace-floor, Q-2
    #[tokio::test(start_paused = true)]
    async fn an_http2_peer_that_takes_the_whole_response_keeps_its_connection() {
        let served = served_h2(false, true, false).await;
        assert!(served.read >= BODY, "the peer read {} bytes", served.read);
        assert!(
            !served.ended,
            "the connection ended after {:?}",
            served.lasted
        );
    }

    /// h2's own client, not frames written by hand, reads two responses at once, each above the
    /// floor, through stream windows of 16 KiB that block both streams again and again. It keeps
    /// its connection past four windows and takes both bodies whole: the meter's mirror of the
    /// windows holds against the frames an implementation sends.
    /// Verifies: SEC-writes-held-to-pace-floor, Q-2
    #[tokio::test(start_paused = true)]
    async fn a_real_http2_client_reading_above_the_floor_keeps_its_connection() {
        use futures_util::{stream, StreamExt as _};

        const LONG: usize = 320 * 1024;
        const CHUNK: usize = 1024;
        const WINDOW: u32 = 16 * 1024;
        let pace = Pace {
            window: PACE_WINDOW,
            min_bytes: MIN_PACE_BYTES,
        };
        let (client, served) = tokio::io::duplex(16 * 1024);
        let router = Router::new().route(
            "/",
            axum::routing::get(|| async {
                let chunks = stream::iter(0..LONG / CHUNK)
                    .map(|_| Ok::<_, io::Error>(axum::body::Bytes::from(vec![0u8; CHUNK])));
                axum::body::Body::from_stream(chunks)
            }),
        );
        serve_metered(served, router, pace);

        let (send, connection) = h2::client::Builder::new()
            .initial_window_size(WINDOW)
            .handshake::<_, axum::body::Bytes>(client)
            .await
            .expect("handshake");
        let connection = tokio::spawn(connection);
        let began = Instant::now();
        // The slow stream takes 80 KiB a window against a floor of 64 KiB, the fast one 960 KiB.
        let read = |every: Duration| {
            let mut send = send.clone();
            async move {
                send = send.ready().await.expect("ready");
                let request = axum::http::Request::get("http://a/")
                    .body(())
                    .expect("request");
                let (response, _) = send.send_request(request, true).expect("send");
                let mut body = response.await.expect("response").into_body();
                let mut read = 0;
                while let Some(data) = body.data().await {
                    let data = data.expect("the connection stays");
                    read += data.len();
                    body.flow_control()
                        .release_capacity(data.len())
                        .expect("release");
                    // timed: paused time; the reader's own pace, not an event to wait on.
                    tokio::time::sleep(every * data.len() as u32 / WINDOW).await;
                }
                read
            }
        };
        let (slow, fast) =
            tokio::join!(read(Duration::from_secs(12)), read(Duration::from_secs(1)));
        assert_eq!((slow, fast), (LONG, LONG));
        assert!(
            began.elapsed() > 4 * PACE_WINDOW,
            "the slow stream took {:?}, not past four windows",
            began.elapsed()
        );
        drop(send);
        connection
            .await
            .expect("the connection's task")
            .expect("the connection ends cleanly");
    }

    /// A listener built without the seam carries the keep-alive bounds the record states: a ping
    /// every 30 seconds, and 20 seconds for its answer.
    /// Verifies: SEC-tls13-bounded-input-capped-waits, Q-2
    #[test]
    fn a_listener_pings_http2_every_thirty_seconds_and_waits_twenty() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let listener = Listener::new(listener, Handle::new());
        assert_eq!(
            listener.h2_keep_alive,
            (Duration::from_secs(30), Duration::from_secs(20))
        );
    }

    /// An HTTP/2 peer that keeps a stream open and answers no ping is dropped once a ping has gone
    /// unanswered for the keep-alive timeout. The two bounds are driven short; the frames are
    /// written by hand, since a client answers every ping itself.
    /// Verifies: SEC-tls13-bounded-input-capped-waits, Q-2
    #[tokio::test]
    async fn an_http2_peer_that_answers_no_ping_is_dropped() {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

        const HEADERS: u8 = 0x1;
        const SETTINGS: u8 = 0x4;
        const PING: u8 = 0x6;
        const ACK: u8 = 0x1;
        const END_STREAM_AND_HEADERS: u8 = 0x1 | 0x4;
        // timed: the keep-alive interval and timeout the test drives short, not a wait.
        let bound = Duration::from_millis(200);

        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("address").port();
        // A request that is never answered keeps its stream open.
        let router = Router::new().route(
            "/",
            axum::routing::get(std::future::pending::<&'static str>),
        );
        let listener = Listener::new(listener, Handle::new()).with_h2_keep_alive(bound, bound);
        tokio::spawn(async move { listener.serve(router).await.expect("serve") });

        let mut socket = TcpStream::connect(("127.0.0.1", port))
            .await
            .expect("connect");
        let frame = |kind: u8, flags: u8, stream: u8, payload: &[u8]| -> Vec<u8> {
            let length = u32::try_from(payload.len()).expect("fits").to_be_bytes();
            let mut frame = vec![
                length[1], length[2], length[3], kind, flags, 0, 0, 0, stream,
            ];
            frame.extend_from_slice(payload);
            frame
        };
        // HPACK: `GET`, `http` and `/` from the static table, `:authority` as a literal.
        let mut request = vec![0x82, 0x86, 0x84, 0x01, 9];
        request.extend_from_slice(b"localhost");
        let mut opening = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n".to_vec();
        opening.extend(frame(SETTINGS, 0, 0, &[]));
        opening.extend(frame(HEADERS, END_STREAM_AND_HEADERS, 1, &request));
        socket.write_all(&opening).await.expect("request");

        // Every frame is read, its SETTINGS acknowledged, and no PING answered, until the
        // listener ends the connection.
        let mut pinged = false;
        let ended = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let mut header = [0u8; 9];
                if socket.read_exact(&mut header).await.is_err() {
                    return;
                }
                let length = usize::from(header[0]) << 16
                    | usize::from(header[1]) << 8
                    | usize::from(header[2]);
                let mut payload = vec![0u8; length];
                if socket.read_exact(&mut payload).await.is_err() {
                    return;
                }
                if header[3] == SETTINGS && header[4] & ACK == 0 {
                    let _ = socket.write_all(&frame(SETTINGS, ACK, 0, &[])).await;
                }
                pinged |= header[3] == PING && header[4] & ACK == 0;
            }
        })
        .await;
        assert!(pinged, "the listener sent no ping");
        assert!(ended.is_ok(), "a peer that answers no ping was kept");
    }

    /// A listener's configuration for a fresh self-signed certificate, and the PEM of that
    /// certificate for a client to trust.
    fn suite_listener() -> (Arc<ServerConfig>, String) {
        let key = rcgen::KeyPair::generate().expect("key");
        let cert = rcgen::CertificateParams::new(vec!["localhost".to_string()])
            .expect("parameters")
            .self_signed(&key)
            .expect("self-sign");
        let config = ServerTls {
            ml_dsa_identity: None,
            identity: Identity {
                cert_pem: cert.pem().into_bytes(),
                key_pem: key.serialize_pem().into_bytes().into(),
            },
            client_auth: ClientAuth::None,
        }
        .rustls_config(true)
        .expect("server config");
        (config, cert.pem())
    }

    /// A client of this project's provider whose suites are `suites`, in that order, or the
    /// provider's own when `suites` is empty.
    fn suite_client(
        trusted: &str,
        suites: &[rustls::SupportedCipherSuite],
    ) -> Arc<rustls::ClientConfig> {
        let mut provider = hivevm_tls::provider();
        if !suites.is_empty() {
            provider.cipher_suites = suites.to_vec();
        }
        Arc::new(
            rustls::ClientConfig::builder_with_provider(Arc::new(provider))
                .with_protocol_versions(hivevm_tls::PROTOCOL_VERSIONS)
                .expect("TLS 1.3")
                .with_root_certificates(root_store(trusted.as_bytes()).expect("roots"))
                .with_no_client_auth(),
        )
    }

    /// The suite a client and a listener agree on, the handshake run in memory.
    fn negotiated_suite(
        client: Arc<rustls::ClientConfig>,
        server: Arc<ServerConfig>,
    ) -> rustls::CipherSuite {
        let name = rustls::pki_types::ServerName::try_from("localhost").expect("name");
        let mut client = rustls::ClientConnection::new(client, name).expect("client");
        let mut server = rustls::ServerConnection::new(server).expect("server");
        while client.is_handshaking() || server.is_handshaking() {
            let mut progressed = false;
            while client.wants_write() {
                let mut flight = Vec::new();
                client.write_tls(&mut flight).expect("client writes");
                server
                    .read_tls(&mut flight.as_slice())
                    .expect("server reads");
                server.process_new_packets().expect("server accepts");
                progressed = true;
            }
            while server.wants_write() {
                let mut flight = Vec::new();
                server.write_tls(&mut flight).expect("server writes");
                client
                    .read_tls(&mut flight.as_slice())
                    .expect("client reads");
                client.process_new_packets().expect("client accepts");
                progressed = true;
            }
            assert!(progressed, "the handshake stalled");
        }
        let suite = client
            .negotiated_cipher_suite()
            .expect("client suite")
            .suite();
        assert_eq!(
            server
                .negotiated_cipher_suite()
                .expect("server suite")
                .suite(),
            suite
        );
        suite
    }

    /// Verifies: SEC-suites-prefer-256-bit-keys
    #[test]
    fn this_projects_client_and_listener_negotiate_aes_256_gcm() {
        let (server, trusted) = suite_listener();
        assert_eq!(
            negotiated_suite(suite_client(&trusted, &[]), server),
            rustls::CipherSuite::TLS13_AES_256_GCM_SHA384
        );
    }

    /// A client that puts AES-128-GCM first, as Go's `crypto/tls` does on hardware with AES
    /// instructions, still gets AES-256-GCM: the listener chooses by its own order.
    /// Verifies: SEC-suites-prefer-256-bit-keys
    #[test]
    fn a_client_preferring_aes_128_gcm_gets_aes_256_gcm() {
        use rustls::crypto::ring::cipher_suite::{
            TLS13_AES_128_GCM_SHA256, TLS13_AES_256_GCM_SHA384, TLS13_CHACHA20_POLY1305_SHA256,
        };
        let (server, trusted) = suite_listener();
        let client = suite_client(
            &trusted,
            &[
                TLS13_AES_128_GCM_SHA256,
                TLS13_AES_256_GCM_SHA384,
                TLS13_CHACHA20_POLY1305_SHA256,
            ],
        );
        assert_eq!(
            negotiated_suite(client, server),
            rustls::CipherSuite::TLS13_AES_256_GCM_SHA384
        );
    }

    /// Without AES-256-GCM in the offer, the other suite with a 256-bit key comes before
    /// AES-128-GCM, whatever the client's order.
    /// Verifies: SEC-suites-prefer-256-bit-keys
    #[test]
    fn a_client_without_aes_256_gcm_gets_chacha20_poly1305_before_aes_128_gcm() {
        use rustls::crypto::ring::cipher_suite::{
            TLS13_AES_128_GCM_SHA256, TLS13_CHACHA20_POLY1305_SHA256,
        };
        let (server, trusted) = suite_listener();
        let client = suite_client(
            &trusted,
            &[TLS13_AES_128_GCM_SHA256, TLS13_CHACHA20_POLY1305_SHA256],
        );
        assert_eq!(
            negotiated_suite(client, server),
            rustls::CipherSuite::TLS13_CHACHA20_POLY1305_SHA256
        );
    }

    /// The order removes no suite: a peer that offers AES-128-GCM alone still connects.
    /// Verifies: SEC-suites-prefer-256-bit-keys
    #[test]
    fn a_client_offering_aes_128_gcm_alone_still_connects() {
        use rustls::crypto::ring::cipher_suite::TLS13_AES_128_GCM_SHA256;
        let (server, trusted) = suite_listener();
        let client = suite_client(&trusted, &[TLS13_AES_128_GCM_SHA256]);
        assert_eq!(
            negotiated_suite(client, server),
            rustls::CipherSuite::TLS13_AES_128_GCM_SHA256
        );
    }

    /// A TLS listener chooses by its own order whatever configuration it is handed, even one built
    /// elsewhere that follows the client's order: a client in Go's order still gets AES-256-GCM.
    /// Verifies: SEC-suites-prefer-256-bit-keys
    #[tokio::test]
    async fn a_tls_listener_chooses_by_its_own_order_whatever_configuration_it_is_given() {
        use rustls::crypto::ring::cipher_suite::{
            TLS13_AES_128_GCM_SHA256, TLS13_AES_256_GCM_SHA384, TLS13_CHACHA20_POLY1305_SHA256,
        };
        let (config, trusted) = suite_listener();
        let mut config = (*config).clone();
        config.ignore_client_order = false;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let address = listener.local_addr().expect("address");
        tokio::spawn(
            Listener::new(listener, Handle::new())
                .with_tls(Arc::new(config))
                .serve(Router::new()),
        );
        let client = suite_client(
            &trusted,
            &[
                TLS13_AES_128_GCM_SHA256,
                TLS13_AES_256_GCM_SHA384,
                TLS13_CHACHA20_POLY1305_SHA256,
            ],
        );
        let suite = tokio::task::spawn_blocking(move || {
            let name = rustls::pki_types::ServerName::try_from("localhost").expect("name");
            let mut connection = rustls::ClientConnection::new(client, name).expect("client");
            let mut stream = std::net::TcpStream::connect(address).expect("connect");
            while connection.is_handshaking() {
                connection.complete_io(&mut stream).expect("handshake");
            }
            connection.negotiated_cipher_suite().expect("suite").suite()
        })
        .await
        .expect("client task");
        assert_eq!(suite, rustls::CipherSuite::TLS13_AES_256_GCM_SHA384);
    }
}
