//! Gateway Mode (CLT-modes-and-gateway-bounds): the Client at a network boundary.
//!
//! It is an OpAMP **server** downstream and an OpAMP **client** upstream, and it folds many
//! downstream connections onto a small pool of upstream ones. What it does *not* do is as
//! load-bearing as what it does: it forwards messages unchanged, holds no admission policy of its
//! own — the one admission refusal beyond its handshake is a certificate its Server revoked
//! ([`revocations`]); beyond admission it refuses a report for another host's Agent
//! ([`registry`]), anything but one plain-HTTP enrolment request from an enrolling peer
//! ([`Members`]), a download the Server did not offer to the requesting host through this
//! Gateway ([`cache`]), and what a host sends past its rate limit, answered as the Server would
//! answer it ([`rate`]) — forwards no `Authorization`, and
//! never speaks in an Agent's name, not even to say the goodbye a vanished Agent did not send.
//!
//! The pieces: this module serves the downstream endpoint on both transports (a downstream Client
//! picks its transport by URL scheme, so serving only one would silently exclude half of them),
//! [`pool`] holds the upstream connections, [`registry`] routes replies back by `instance_uid`, and
//! [`cache`] holds the uploaded artifacts the Gateway relays offers of and serves them on the
//! download route to the hosts they were offered to (PKG-signed-packages-and-delivery), [`floors`]
//! hands those hosts the floors it fetched (PKG-versions-high-water-mark-floor), and [`rate`]
//! counts what each downstream host sends against a bucket of its own
//! (CLT-modes-and-gateway-bounds). The endpoint's communication is
//! `hivevm_opamp_connect::server`'s, the one the Server sits on too
//! (DEV-communication-libraries-count-senders); what is the Gateway's is the [`Forwarding`] handler
//! behind it.

pub mod cache;
pub mod floors;
pub mod policy;
pub mod pool;
pub mod rate;
pub mod registry;
pub mod revocations;
pub mod store;

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use crate::observability::telemetry::{
    CertificateEnds, CertificateRole, GatewayCounts, OpenConnection, Refusal,
};
use axum::http::{header, StatusCode};
use hivevm_opamp::proto::{AgentToServer, ServerToAgent};
use hivevm_opamp::uid::InstanceUid;
use hivevm_opamp_connect::server::{
    Closing, Handler, Outbound, Rejection, Reply, RequestInfo, Settings, Transport, Unreadable,
};
use hivevm_pki::read::Ca;
use hivevm_tls::Identity;
use hivevm_transport::server::listen::{
    ClientAuth, Handle, Listener, PeerCertificate, ServerTls, HEADER_READ_TIMEOUT,
};
use tokio::sync::{mpsc, oneshot};
use tracing::{debug, info, warn};

use crate::config::{ClientConfig, GatewayTlsConfig};
use crate::shutdown::Shutdown;
use pool::Pool;
use registry::Registry;
use revocations::{
    RevocationList, Verdict, REVOCATION_FIRST_WAIT, REVOCATION_MAX_AGE, REVOCATION_REFRESH,
};

/// How long the downstream endpoint has to drain in-flight exchanges once shutdown is requested,
/// before connections are dropped. One [`EXCHANGE_TIMEOUT`] plus a little, so an exchange already
/// waiting on the Server is not cut short by the stop it did not cause.
const DRAIN_GRACE: std::time::Duration = std::time::Duration::from_secs(35);

/// How long a plain-HTTP peer waits for its reply to come back through the pool. Beyond this the
/// exchange fails and the peer retries, which is what its transport already does on any error.
const EXCHANGE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// The Gateway's handler behind the downstream endpoint: what arrives goes upstream, what the
/// Server says comes back down.
struct Forwarding {
    pool: Pool,
    registry: Arc<Registry>,
    /// The most distinct Agents one downstream connection may carry (CLT-modes-and-gateway-bounds):
    /// past it a report for a *new* Agent is dropped, so a single peer cannot grow the routing
    /// state without bound.
    max_agents: usize,
    /// What the Server revoked, which this Gateway refuses (CLT-modes-and-gateway-bounds §14).
    revocations: RevocationList,
    /// Tells a member from an enrolling peer (CLT-modes-and-gateway-bounds §11).
    members: Members,
    /// The version of the revocation list the bindings were last held against
    /// (CLT-modes-and-gateway-bounds §17), so an unchanged list is not asked about every host
    /// again.
    list_checked: std::sync::atomic::AtomicU64,
    /// The downstream hosts' buckets, which the download route counts in too
    /// (CLT-modes-and-gateway-bounds).
    rate: Arc<rate::HostRate>,
    /// Where this Gateway counts its connections and refusals
    /// (CLT-client-measures): the process's totals, or a test's own.
    counts: &'static GatewayCounts,
}

/// What tells a downstream member from an **enrolling peer** (CLT-modes-and-gateway-bounds §11).
/// Without `bootstrap_ca_file` the handshake trusts the client CA alone, so every peer that passed
/// it is a member. With it, a member is a peer whose certificate a CA of `client_ca_file` issued
/// directly — named as its issuer and signed with its key, as the Server tells the two apart — and
/// any other peer that passed the handshake chains to the bootstrap CA alone: it is enrolling.
#[derive(Clone, Default)]
pub struct Members {
    /// The CAs of `client_ca_file`, while a bootstrap CA is trusted too.
    client_cas: Option<Arc<Vec<Ca>>>,
}

impl Members {
    /// Whether the peer presenting `certificate` (DER, verified by the handshake) is enrolling.
    #[must_use]
    pub fn enrolling(&self, certificate: &[u8]) -> bool {
        let Some(cas) = &self.client_cas else {
            return false;
        };
        // One the handshake verified always parses; one that does not is no member.
        let Ok((_, parsed)) = x509_parser::parse_x509_certificate(certificate) else {
            return true;
        };
        !cas.iter().any(|ca| ca.issued(&parsed))
    }
}

/// Why a plain-HTTP report of an enrolling peer is not forwarded, or `None` when it is the one
/// thing an enrolling peer sends (CLT-modes-and-gateway-bounds §24): its identity, its sequence
/// number and capabilities, and a certificate signing request carrying a bootstrap proof
/// (CLT-modes-and-gateway-bounds §20) — nothing a member reports, no description, health, effective
/// configuration, configuration status, package statuses, components, connection-settings status,
/// flags, goodbye or custom message — whose proof embeds, byte for byte, the certificate
/// `presented` the peer presented in the handshake, so that a peer spends no other certificate's
/// share at the Server. The Gateway does not check the proof's signature: the Server does.
fn not_an_enrolment(report: &AgentToServer, presented: &[u8]) -> Option<&'static str> {
    use hivevm_opamp::proto::{
        CertificateRequest, ConnectionSettingsRequest, OpAmpConnectionSettingsRequest,
    };
    let Some(csr) = report
        .connection_settings_request
        .as_ref()
        .and_then(|request| request.opamp.as_ref())
        .and_then(|opamp| opamp.certificate_request.as_ref())
    else {
        return Some("an enrolling peer sends a certificate signing request and nothing else");
    };
    let only = AgentToServer {
        instance_uid: report.instance_uid.clone(),
        sequence_num: report.sequence_num,
        capabilities: report.capabilities,
        connection_settings_request: Some(ConnectionSettingsRequest {
            opamp: Some(OpAmpConnectionSettingsRequest {
                certificate_request: Some(CertificateRequest {
                    csr: csr.csr.clone(),
                }),
            }),
        }),
        ..AgentToServer::default()
    };
    if *report != only {
        return Some("an enrolling peer sends a certificate signing request and nothing else");
    }
    // Read as the Server reads it: one PEM block, nothing around it, and no renewal proof beside
    // the bootstrap proof (CLT-modes-and-gateway-bounds §21).
    let read = hivevm_pki::csr::der(&csr.csr)
        .map(|der| fleet_protocol::csr::proof(&der, fleet_protocol::csr::Proof::Bootstrap));
    let encoded = match read {
        Ok(Ok(Some(encoded))) => encoded,
        Ok(Err(fleet_protocol::csr::ProofError::BothProofs)) => {
            return Some("an enrolling peer's certificate signing request carries both proofs");
        }
        _ => {
            return Some(
                "an enrolling peer's certificate signing request carries no bootstrap proof",
            );
        }
    };
    let content = {
        use base64::Engine as _;
        base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(encoded)
    };
    match content
        .ok()
        .as_deref()
        .and_then(fleet_protocol::bootstrap_proof::decode)
    {
        Some((certificate, _)) if certificate == presented => None,
        _ => Some("an enrolling peer's bootstrap proof does not name the certificate it presented"),
    }
}

/// The time bounds a Gateway runs with: the constants, unless a test drives them short.
#[derive(Debug, Clone, Copy)]
pub struct Timings {
    /// How long a downstream connection may take to its first request, and an HTTP/1 request to
    /// its headers.
    pub header_read_timeout: std::time::Duration,
    pub revocation_refresh: std::time::Duration,
    pub revocation_max_age: std::time::Duration,
    pub floors_refresh: std::time::Duration,
}

impl Default for Timings {
    fn default() -> Self {
        Timings {
            header_read_timeout: HEADER_READ_TIMEOUT,
            revocation_refresh: REVOCATION_REFRESH,
            revocation_max_age: REVOCATION_MAX_AGE,
            floors_refresh: crate::packages::floors::REFRESH,
        }
    }
}

/// Serves the downstream endpoint until `shutdown` fires.
///
/// Mutual TLS is per hop (CLT-modes-and-gateway-bounds §11): the downstream hop serves TLS 1.3 from
/// `[gateway.tls]`, and every downstream peer must present a certificate that chains to its
/// `client_ca_file`, or to its `bootstrap_ca_file` where one is named — the access-control boundary
/// of the hop. Downstream Agents travel upstream under this Gateway's own member certificate, so
/// `client_ca_file` must be the fleet's client CA and never a bootstrap CA; a peer of the bootstrap
/// CA may only relay an enrolment request.
///
/// # Errors
/// Returns an error when the configured address cannot be bound — at startup, so a taken port is
/// loud rather than a Gateway that quietly carries nobody — or when the TLS material cannot be
/// read.
pub async fn run(config: Arc<ClientConfig>, shutdown: Shutdown) -> Result<(), String> {
    let Some(gateway) = &config.gateway else {
        return Ok(());
    };
    let listen = gateway.listen;
    let listener = std::net::TcpListener::bind(listen)
        .map_err(|e| format!("cannot bind the gateway endpoint {listen}: {e}"))?;
    run_on(config, listener, shutdown).await
}

/// Serves the downstream endpoint on a listener that is already bound, until `shutdown` fires —
/// what [`run`] does once it has bound the configured address. A caller that picks the port itself
/// binds first and hands the listener over, so the port cannot be taken in between.
///
/// # Errors
/// Returns an error when the listener cannot be used or the TLS material cannot be read.
pub async fn run_on(
    config: Arc<ClientConfig>,
    listener: std::net::TcpListener,
    shutdown: Shutdown,
) -> Result<(), String> {
    run_on_timed(config, listener, shutdown, Timings::default()).await
}

/// [`run_on`] with every time bound stated — what a test drives short.
///
/// # Errors
/// As [`run_on`].
pub async fn run_on_timed(
    config: Arc<ClientConfig>,
    listener: std::net::TcpListener,
    shutdown: Shutdown,
    timings: Timings,
) -> Result<(), String> {
    let header_read_timeout = timings.header_read_timeout;
    let Some(gateway) = &config.gateway else {
        return Ok(());
    };
    let listen = listener
        .local_addr()
        .map_err(|e| format!("cannot read the gateway endpoint's address: {e}"))?;
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("cannot prepare the gateway endpoint {listen}: {e}"))?;
    // Mutual TLS 1.3 and nothing less (CLT-modes-and-gateway-bounds); the load refused a Gateway
    // without it.
    let tls = gateway
        .tls
        .as_ref()
        .ok_or("[gateway.tls] is required — a Gateway admits Agents over mutual TLS only")?;
    let (server_tls, members) = server_tls(tls, &crate::observability::telemetry::CERTIFICATES)?;
    let cache = cache::PackageCache::open(config.clone(), shutdown.clone()).await?;
    let registry = Arc::new(Registry::new(
        cache.clone(),
        &crate::observability::telemetry::GATEWAY,
    ));
    let revocations = RevocationList::new(timings.revocation_max_age);
    // Its first peers are not refused for want of a list, nor kept waiting for a Server that does
    // not answer (CLT-modes-and-gateway-bounds §14).
    let _ = tokio::time::timeout(
        REVOCATION_FIRST_WAIT,
        revocations::update(&revocations, &config),
    )
    .await;
    tokio::spawn(revocations::refresh(
        revocations.clone(),
        config.clone(),
        shutdown.clone(),
        timings.revocation_refresh,
    ));
    tokio::spawn(write_reports(cache.clone(), shutdown.clone()));
    // The floors, fetched when the Gateway starts and once an hour, and handed down as last
    // fetched (PKG-versions-high-water-mark-floor §16).
    // Both routes, each from its own fetch (SEC-post-quantum-hybrid §27).
    let (relayed, pairs) = (floors::Relayed::default(), floors::Relayed::pairs());
    tokio::spawn(floors::refresh(
        vec![relayed.clone(), pairs.clone()],
        config.clone(),
        shutdown.clone(),
        timings.floors_refresh,
    ));
    let floors = Arc::new(floors::Downstream {
        relayed,
        pairs,
        revocations: revocations.clone(),
        members: members.clone(),
    });
    let bindings = cache.clone();
    let rate = Arc::new(rate::HostRate::new(gateway.rate_limit));
    // Its cache's size and bound are reported from now on (CLT-client-measures), and
    // so are its totals (CLT-client-measures). The cache first: an export that
    // carries the totals carries the cache too.
    let counts = &crate::observability::telemetry::GATEWAY;
    counts.watch_cache(&cache);
    counts.arm();
    let downloads = Arc::new(cache::Downloads {
        cache,
        revocations: revocations.clone(),
        members: members.clone(),
        rate: rate.clone(),
        counts,
    });
    let handler = Arc::new(Forwarding {
        pool: Pool::new(config.clone(), registry.clone()),
        registry,
        max_agents: gateway.max_carried_agents,
        revocations,
        members,
        list_checked: std::sync::atomic::AtomicU64::new(u64::MAX),
        rate,
        counts,
    });
    // What the first list names ends now; what a later one names, when it comes
    // (CLT-modes-and-gateway-bounds §17).
    let mut changes = handler.revocations.subscribe();
    changes.mark_unchanged();
    handler.end_certificates(cache::now()).await;
    tokio::spawn(keep_bindings(handler.clone(), changes, shutdown.clone()));
    // The receive and send limits the Baseline requires, enforced per hop; beside the OpAMP
    // endpoint, the download route the Agents behind this Gateway resolve their offers against
    // (CLT-modes-and-gateway-bounds §15), and the floors they hold them to
    // (PKG-versions-high-water-mark-floor §16).
    let app =
        hivevm_opamp_connect::server::router(handler, Settings::new(config.max_message_size_bytes))
            .merge(cache::router(downloads))
            .merge(floors::router(floors));

    let upstream_cap = gateway.upstream_connections;
    let max_connections = gateway.max_connections;
    let config = server_tls
        .rustls_config(hivevm_tls::ml_dsa::available())
        .map_err(|e| crate::error::with_causes(&e))
        .map_err(|e| format!("the gateway endpoint: {e}"))?;
    let handle = Handle::new();
    // Past the cap a peer is answered `503` with a spread `Retry-After` rather than closed on, so
    // that a site comes back spread out; the refusal is logged and counted. Past the budget of
    // answered connections a peer is closed on accept, before its handshake, and named by its
    // address alone (CLT-modes-and-gateway-bounds §33, §35, §36).
    let downstream = Listener::new(listener, handle.clone())
        .with_tls(config)
        .with_header_read_timeout(header_read_timeout)
        .with_max_connections(max_connections)
        .answering_past_the_cap(move |peer, certificate| {
            let host = certificate
                .and_then(|certificate| cache::speaker_of(certificate.as_ref()))
                .unwrap_or_else(|| "unknown".to_string());
            let peer = peer.map_or_else(|| "unknown".to_string(), |peer| peer.to_string());
            counts.refused(Refusal::ConnectionCap);
            warn!(
                %host,
                %peer,
                max_connections,
                "refusing a downstream connection past [gateway] max_connections"
            );
        });
    info!(%listen, upstream_cap, max_connections, "gateway listening over mutual TLS");
    // The listener drains rather than drops: on shutdown in-flight exchanges finish, up to the
    // grace, instead of every downstream connection being torn down mid-message.
    let mut shutdown = shutdown;
    tokio::spawn(async move {
        shutdown.requested().await;
        handle.graceful_shutdown(Some(DRAIN_GRACE));
    });
    let served = downstream
        .serve(app)
        .await
        .map_err(|e| format!("the gateway endpoint stopped: {e}"));
    bindings.write_reports().await;
    served
}

/// Until `shutdown` fires: ends the bindings of hosts whose certificates ended whenever the
/// revocation list changes and once an hour (CLT-modes-and-gateway-bounds §17), and once an hour,
/// while the bindings' store cannot be read, says so again (clause 16).
async fn keep_bindings(
    forwarding: Arc<Forwarding>,
    mut changes: tokio::sync::watch::Receiver<u64>,
    mut shutdown: Shutdown,
) {
    let every = std::time::Duration::from_secs(3600);
    let mut tick = tokio::time::interval_at(tokio::time::Instant::now() + every, every);
    loop {
        let hourly = tokio::select! {
            _ = tick.tick() => {
                let cache = forwarding.registry.cache();
                if let Some(why) = cache.unreadable() {
                    cache::log_unreadable(why, &cache.store_path());
                }
                true
            }
            changed = changes.changed() => {
                if changed.is_err() {
                    return;
                }
                false
            }
            () = shutdown.requested() => return,
        };
        forwarding.end_bindings(cache::now(), hourly).await;
    }
}

/// Writes the order of the bindings' reports once a minute until `shutdown` fires
/// (CLT-modes-and-gateway-bounds §16); the Gateway writes it once more when its endpoint has
/// drained.
async fn write_reports(cache: Arc<cache::PackageCache>, mut shutdown: Shutdown) {
    let every = std::time::Duration::from_secs(60);
    let mut tick = tokio::time::interval_at(tokio::time::Instant::now() + every, every);
    loop {
        tokio::select! {
            _ = tick.tick() => cache.write_reports().await,
            () = shutdown.requested() => return,
        }
    }
}

/// The material the downstream endpoint serves with (CLT-modes-and-gateway-bounds §11), and what
/// tells its members from its enrolling peers: a client certificate that chains to `client_ca_file`
/// — or, where `bootstrap_ca_file` names one, to that bootstrap CA — is **mandatory** in the
/// handshake. A CA in both files could not be told apart, so it fails startup naming both keys. The
/// end of the certificate it serves is kept in `ends` (CLT-client-measures §26, §27).
fn server_tls(
    tls: &GatewayTlsConfig,
    ends: &CertificateEnds,
) -> Result<(ServerTls, Members), String> {
    let ca_file = tls
        .client_ca_file
        .as_ref()
        .ok_or("[gateway.tls] client_ca_file is required")?;
    let mut ca_pem = crate::connection::tls::certificates_file(ca_file)?;
    let mut members = Members::default();
    if let Some(bootstrap_file) = &tls.bootstrap_ca_file {
        let bootstrap_pem = crate::connection::tls::certificates_file(bootstrap_file)?;
        let client_cas = cas_of(ca_file, &ca_pem)?;
        let bootstrap_cas = cas_of(bootstrap_file, &bootstrap_pem)?;
        if let Some(Ca { name, .. }) = bootstrap_cas
            .iter()
            .find(|ca| client_cas.iter().any(|other| other.subject == ca.subject))
        {
            return Err(format!(
                "[gateway.tls] client_ca_file {} and bootstrap_ca_file {} both hold the CA {name} — \
                 a bootstrap certificate must be told apart from a member's",
                ca_file.display(),
                bootstrap_file.display()
            ));
        }
        if !ca_pem.ends_with(b"\n") {
            ca_pem.push(b'\n');
        }
        ca_pem.extend_from_slice(&bootstrap_pem);
        members.client_cas = Some(Arc::new(client_cas));
    }
    let cert_pem = crate::connection::tls::certificates_file(&tls.cert_file)?;
    crate::connection::csr::keep_end(ends, CertificateRole::Gateway, &cert_pem);
    Ok((
        ServerTls {
            ml_dsa_identity: None,
            identity: Identity {
                cert_pem,
                key_pem: crate::connection::tls::key_file(&tls.key_file)?,
            },
            client_auth: ClientAuth::Required { ca_pem },
        },
        members,
    ))
}

/// Each CA certificate of a PEM file.
fn cas_of(path: &std::path::Path, pem: &[u8]) -> Result<Vec<Ca>, String> {
    hivevm_tls::certificates(pem)
        .map_err(|e| crate::error::with_causes(&e))
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?
        .iter()
        .map(|der| {
            Ca::of(der.as_ref())
                .map_err(|e| crate::error::with_causes(&e))
                .map_err(|e| format!("cannot parse {}: {e}", path.display()))
        })
        .collect()
}

/// One downstream connection: a socket, or one plain-HTTP exchange.
struct Downstream {
    transport: Transport,
    peer: String,
    /// Where the registry routes this socket's replies; `None` on plain HTTP, whose one reply
    /// comes back through a `oneshot` instead.
    replies: Option<registry::Socket>,
    /// Every Agent this peer turned out to carry, so all of them are released when it goes. A set,
    /// not a list: membership is checked per report, and the cap bounds how large it grows.
    carried: HashSet<InstanceUid>,
    /// Why the socket was ended from this side, for its close frame (CLT-modes-and-gateway-bounds
    /// §14).
    ended: Arc<Mutex<Option<&'static str>>>,
    /// The certificate it was admitted with, which every report is judged by again.
    certificate: Vec<u8>,
    /// The host that certificate names, which the offers relayed over it are recorded for
    /// (CLT-modes-and-gateway-bounds §15).
    host: Option<String>,
    /// The host that certificate speaks as, which the `instance_uid`s it reports for are bound to
    /// (CLT-modes-and-gateway-bounds §15): the one it names, else the one the Server derives for
    /// it.
    speaker: String,
    /// Where that certificate ends, which its reports move the host's kept end to
    /// (CLT-modes-and-gateway-bounds §16).
    end: policy::End,
    /// The certificate chains to the bootstrap CA alone (CLT-modes-and-gateway-bounds §11): this
    /// peer may relay one enrolment request and nothing else, and binds nothing.
    enrolling: bool,
    /// The bucket every message of this connection takes its token from
    /// (CLT-modes-and-gateway-bounds §27): the host it speaks as, or an enrolling peer's address.
    bucket: rate::Key,
    /// Counts this connection as open until it drops, whichever side ends it
    /// (CLT-client-measures §17). `None` only for a connection a test builds by
    /// hand.
    _open: Option<OpenConnection>,
}

/// Releases a plain-HTTP exchange's route when the exchange ends, unless its reply took it.
struct Abandon<'a> {
    registry: &'a Registry,
    uid: InstanceUid,
    exchange: u64,
}

impl Drop for Abandon<'_> {
    fn drop(&mut self) {
        self.registry.abandon(self.uid, self.exchange);
    }
}

/// Releases an enrolling peer's place on the upstream connections when its exchange ends.
struct Release<'a> {
    pool: &'a Pool,
    uid: InstanceUid,
}

impl Drop for Release<'_> {
    fn drop(&mut self) {
        self.pool.release([self.uid]);
    }
}

/// The close reason of a socket whose queue was full (CLT-modes-and-gateway-bounds §34).
const SLOW_READER: &str = "the peer reads too slowly";

/// What the Server says about the Agents a socket carries, routed back to it by the registry —
/// until the revocation list no longer admits the certificate the socket was opened with.
struct Replies {
    replies: mpsc::Receiver<ServerToAgent>,
    revocations: RevocationList,
    changes: tokio::sync::watch::Receiver<u64>,
    certificate: Vec<u8>,
    ended: Arc<Mutex<Option<&'static str>>>,
    /// Cut by the registry once the queue is full (CLT-modes-and-gateway-bounds §34).
    cut: registry::Cut,
}

impl Outbound for Replies {
    type Item = ServerToAgent;

    async fn next(&mut self) -> Option<ServerToAgent> {
        // A list that is no longer kept ends nothing more, and replies go on.
        let mut listening = true;
        loop {
            // Before anything queued: a full queue is what cut it.
            if self.cut.is_cut() {
                *self.ended.lock().expect("ended lock") = Some(SLOW_READER);
                return None;
            }
            tokio::select! {
                () = self.cut.cut_off() => {}
                reply = self.replies.recv() => return reply,
                changed = self.changes.changed(), if listening => {
                    if changed.is_err() {
                        listening = false;
                        continue;
                    }
                    if let Some(reason) = self.revocations.verdict(&self.certificate).reason() {
                        info!(reason, "ending a downstream session");
                        *self.ended.lock().expect("ended lock") = Some(reason);
                        return None;
                    }
                }
            }
        }
    }

    async fn cut(&mut self) {
        self.cut.cut_off().await;
    }
}

impl Handler for Forwarding {
    type Connection = Downstream;
    type Outbound = Replies;

    fn on_connecting(
        &self,
        request: &RequestInfo<'_>,
    ) -> Result<(Downstream, Option<Replies>), Rejection> {
        // No Agent is carried while the bindings' store cannot be read; an enrolling peer's one
        // plain-HTTP request binds nothing, so the exchange is let through to be judged
        // (CLT-modes-and-gateway-bounds §16).
        if request.transport == Transport::WebSocket && self.registry.cache().unreadable().is_some()
        {
            return Err(Rejection {
                status: StatusCode::SERVICE_UNAVAILABLE,
                headers: Vec::new(),
                message: cache::STORE_UNREADABLE.to_string(),
            });
        }
        // The one admission refusal beyond the handshake, and it is the Server's
        // (CLT-modes-and-gateway-bounds §14).
        let certificate = request
            .extensions
            .get::<PeerCertificate>()
            .and_then(|peer| peer.0.as_ref())
            .map(|cert| cert.as_ref().to_vec())
            .unwrap_or_default();
        match self.revocations.verdict(&certificate) {
            Verdict::Admit => {}
            Verdict::Revoked => {
                self.counts.refused(Refusal::Revoked);
                return Err(Rejection {
                    status: StatusCode::UNAUTHORIZED,
                    headers: Vec::new(),
                    message: "this certificate is revoked".to_string(),
                });
            }
            Verdict::Stale => {
                return Err(Rejection {
                    status: StatusCode::SERVICE_UNAVAILABLE,
                    headers: vec![(header::RETRY_AFTER, header::HeaderValue::from_static("30"))],
                    message: "the Gateway holds no current revocation list".to_string(),
                })
            }
        }
        // A certificate the revocation list could judge can be read, so this refuses nothing the
        // handshake and the list admitted; it only gives the binding its host
        // (CLT-modes-and-gateway-bounds §15).
        let (Some(speaker), Some(end)) =
            (cache::speaker_of(&certificate), cache::end_of(&certificate))
        else {
            return Err(Rejection {
                status: StatusCode::UNAUTHORIZED,
                headers: Vec::new(),
                message: "this certificate cannot be read".to_string(),
            });
        };
        // An `Authorization` the peer sends is ignored, never refused, and nothing is forwarded in
        // its place (CLT-modes-and-gateway-bounds §11).
        let peer = request
            .peer
            .map_or_else(|| "unknown".to_string(), |peer| peer.to_string());
        let enrolling = self.members.enrolling(&certificate);
        let bucket = rate::Key::of(enrolling, &speaker, request.peer);
        if enrolling && request.transport == Transport::WebSocket {
            let why = "an enrolment through a Gateway is a plain-HTTP exchange";
            self.counts.refused(Refusal::Enrolment);
            self.registry
                .cache()
                .log_enrolment_refusal(&speaker, &peer, why);
            return Err(Rejection {
                status: StatusCode::FORBIDDEN,
                headers: Vec::new(),
                message: why.to_string(),
            });
        }
        let ended = Arc::new(Mutex::new(None));
        let (replies, outbound) = match request.transport {
            Transport::WebSocket => {
                debug!(%peer, "a downstream client connected");
                let (tx, rx) = mpsc::channel::<ServerToAgent>(64);
                let mut changes = self.revocations.subscribe();
                changes.mark_unchanged();
                let cut = registry::Cut::default();
                (
                    Some(registry::Socket {
                        sink: tx,
                        cut: cut.clone(),
                    }),
                    Some(Replies {
                        replies: rx,
                        revocations: self.revocations.clone(),
                        changes,
                        certificate: certificate.clone(),
                        ended: ended.clone(),
                        cut,
                    }),
                )
            }
            Transport::Http => (None, None),
        };
        Ok((
            Downstream {
                transport: request.transport,
                peer,
                replies,
                carried: HashSet::new(),
                ended,
                // An enrolling peer is offered nothing, so nothing is recorded for its host.
                host: (!enrolling).then(|| cache::host_of(&certificate)).flatten(),
                speaker,
                end,
                certificate,
                enrolling,
                bucket,
                _open: Some(self.counts.opened()),
            },
            outbound,
        ))
    }

    fn closing(&self, downstream: &Downstream) -> Option<Closing> {
        (*downstream.ended.lock().expect("ended lock")).map(Closing::policy)
    }

    async fn on_message(&self, downstream: &mut Downstream, report: AgentToServer) -> Reply {
        // Before anything else — before a CSR is read, an `instance_uid` bound, the package cache
        // touched or anything forwarded — the host's token (CLT-modes-and-gateway-bounds §28). Past
        // the limit it is answered as the Server answers, and a WebSocket stays open (clause 30).
        if !self.rate.admit(&downstream.bucket) {
            self.counts.refused(Refusal::RateLimit);
            return Reply::Send(rate::unavailable(&report.instance_uid));
        }
        match downstream.transport {
            Transport::WebSocket => self.forward_from_socket(downstream, report).await,
            Transport::Http if downstream.enrolling => {
                self.forward_enrolment(downstream, report).await
            }
            Transport::Http if self.registry.cache().unreadable().is_some() => Reply::Refuse(
                StatusCode::SERVICE_UNAVAILABLE,
                cache::STORE_UNREADABLE.to_string(),
            ),
            Transport::Http => self.forward_exchange(downstream, report).await,
        }
    }

    fn on_outbound(&self, _: &mut Downstream, reply: ServerToAgent) -> Vec<ServerToAgent> {
        vec![reply]
    }

    /// An unreadable report is dropped, never answered: the Gateway invents nothing
    /// (CLT-modes-and-gateway-bounds). A plain-HTTP exchange still needs a response, and it says
    /// why. It takes the host's token as the Server counts one (SEC-tls13-transports-bounded §43);
    /// past the limit it is answered as the Server answers it, naming no Agent, and not logged one
    /// by one (CLT-modes-and-gateway-bounds §30).
    fn on_unreadable(&self, downstream: &mut Downstream, error: &Unreadable) -> Reply {
        if !self.rate.admit(&downstream.bucket) {
            self.counts.refused(Refusal::RateLimit);
            return Reply::Send(rate::unavailable(&[]));
        }
        warn!(peer = %downstream.peer, %error, "dropping an unreadable downstream report");
        match downstream.transport {
            Transport::WebSocket => Reply::Nothing,
            Transport::Http => Reply::Refuse(StatusCode::BAD_REQUEST, "unreadable report".into()),
        }
    }

    /// The peer is gone. Its Agents stop being routable here — and nothing is said upstream on
    /// their behalf, because they said nothing (CLT-modes-and-gateway-bounds §10).
    fn on_closed(&self, downstream: Downstream) {
        if let Some(replies) = &downstream.replies {
            let count = downstream.carried.len();
            self.registry
                .detach_all(downstream.carried.iter().copied(), &replies.sink);
            self.pool.release(downstream.carried);
            debug!(peer = %downstream.peer, agents = count, "a downstream client disconnected");
        }
    }
}

impl Forwarding {
    /// Ends the bindings of every host whose kept certificate end has passed by `now`, or whose
    /// certificate the revocation list held names, with their routes, current offers and places
    /// upstream, as a binding that makes room goes (CLT-modes-and-gateway-bounds §7 and §17), and
    /// writes their removals.
    async fn end_certificates(&self, now: i64) {
        self.end_bindings(now, true).await;
    }

    /// [`Forwarding::end_certificates`], asking the revocation list about every host's end only
    /// when `every`, or when the list changed since it was last asked: an ended end is found by
    /// its order, a revoked one only by asking.
    async fn end_bindings(&self, now: i64, every: bool) {
        let version = self.revocations.version();
        let changed = self
            .list_checked
            .swap(version, std::sync::atomic::Ordering::Relaxed)
            != version;
        let revoked = |end: &policy::End| self.revocations.lists(&end.issuer, &end.serial);
        let (ended, ticket) = self.registry.end_certificates(
            now,
            (every || changed).then_some(&revoked as &dyn Fn(&policy::End) -> bool),
        );
        // An `instance_uid` bound anew since keeps the place its new route stands on.
        self.pool.release(ended);
        if let Some(ticket) = ticket {
            if !cache::PackageCache::written(ticket).await {
                warn!(
                    "cannot write the removal of ended bindings; they end again at the next start"
                );
            }
        }
    }

    /// A socket's report goes upstream; whatever the Server answers comes back through the
    /// registry, so nothing is replied here.
    async fn forward_from_socket(
        &self,
        downstream: &mut Downstream,
        report: AgentToServer,
    ) -> Reply {
        let peer = &downstream.peer;
        // A session the list no longer admits is being closed; what it still sends goes nowhere.
        if self.revocations.verdict(&downstream.certificate) != Verdict::Admit {
            return Reply::Nothing;
        }
        let Some(uid) = InstanceUid::from_wire(&report.instance_uid) else {
            warn!(%peer, "dropping a downstream report with a malformed instance_uid");
            return Reply::Nothing;
        };
        let carried = downstream.carried.contains(&uid);
        // Bound the routing state one connection can create: past the cap a report for a new
        // Agent is dropped, while the Agents already carried keep being served.
        if !carried && downstream.carried.len() >= self.max_agents {
            warn!(
                %peer, agent = %uid, cap = self.max_agents,
                "a downstream connection reached its Agent cap; dropping a report for a new Agent"
            );
            return Reply::Nothing;
        }
        // Forwarded only for an `instance_uid` bound to the host that sent it; the binding logs
        // a refusal (CLT-modes-and-gateway-bounds §13).
        let Some(replies) = &downstream.replies else {
            return Reply::Nothing;
        };
        let (attached, evicted) = self
            .registry
            .attach(
                uid,
                replies.clone(),
                downstream.host.clone(),
                &downstream.speaker,
                &downstream.end,
            )
            .await;
        // A binding that made room for this one takes its Agent's place upstream along.
        self.pool.release(evicted);
        if !attached {
            self.counts.refused(Refusal::ForeignAgent);
            return Reply::Nothing;
        }
        if !carried {
            downstream.carried.insert(uid);
            info!(agent = %uid, %peer, "carrying an Agent");
        }
        if let Err(e) = self.pool.forward(uid, &report).await {
            warn!(agent = %uid, error = %e, "cannot forward a report upstream");
        }
        Reply::Nothing
    }

    /// An enrolling peer's one report (CLT-modes-and-gateway-bounds §13 and §24): forwarded only
    /// when it is an enrolment request and nothing else, binding nothing, its exchange its route
    /// for its one reply. Any other report is answered `403` and logged.
    async fn forward_enrolment(&self, downstream: &Downstream, report: AgentToServer) -> Reply {
        let refuse = |why: &str| {
            self.counts.refused(Refusal::Enrolment);
            self.registry
                .cache()
                .log_enrolment_refusal(&downstream.speaker, &downstream.peer, why);
            Reply::Refuse(StatusCode::FORBIDDEN, why.to_string())
        };
        if self.revocations.verdict(&downstream.certificate) != Verdict::Admit {
            self.counts.refused(Refusal::Revoked);
            return Reply::Refuse(
                StatusCode::UNAUTHORIZED,
                "this certificate is revoked".into(),
            );
        }
        let Some(uid) = InstanceUid::from_wire(&report.instance_uid) else {
            return Reply::Refuse(
                StatusCode::BAD_REQUEST,
                "instance_uid must be 16 bytes".into(),
            );
        };
        if let Some(why) = not_an_enrolment(&report, &downstream.certificate) {
            return refuse(why);
        }
        let (reply_tx, reply_rx) = oneshot::channel();
        let Some(exchange) = self.registry.expect_enrolment(uid, reply_tx) else {
            return refuse("this instance_uid is not this host's to report for");
        };
        // However the exchange ends, its route goes first and then its place upstream: an
        // enrolling peer is carried for one reply.
        let _place = Release {
            pool: &self.pool,
            uid,
        };
        let _route = Abandon {
            registry: &self.registry,
            uid,
            exchange,
        };
        if let Err(e) = self.pool.forward(uid, &report).await {
            warn!(agent = %uid, error = %e, "cannot forward an enrolment request upstream");
            return Reply::Refuse(StatusCode::BAD_GATEWAY, "cannot reach the Server".into());
        }
        match tokio::time::timeout(EXCHANGE_TIMEOUT, reply_rx).await {
            Ok(Ok(reply)) => Reply::Send(reply),
            _ => Reply::Refuse(
                StatusCode::GATEWAY_TIMEOUT,
                "no reply from the Server".into(),
            ),
        }
    }

    /// The plain-HTTP half: one report in, one reply out, with the pool in between.
    async fn forward_exchange(&self, downstream: &Downstream, report: AgentToServer) -> Reply {
        let Some(uid) = InstanceUid::from_wire(&report.instance_uid) else {
            return Reply::Refuse(
                StatusCode::BAD_REQUEST,
                "instance_uid must be 16 bytes".into(),
            );
        };
        let (reply_tx, reply_rx) = oneshot::channel();
        // Forwarded only for an `instance_uid` bound to the host that sent it; the binding logs
        // a refusal (CLT-modes-and-gateway-bounds §13). A binding that made room for it takes its
        // Agent's place upstream along: no socket going releases a plain-HTTP Agent's.
        let (exchange, evicted) = self
            .registry
            .expect_once(
                uid,
                reply_tx,
                downstream.host.clone(),
                &downstream.speaker,
                &downstream.end,
            )
            .await;
        self.pool.release(evicted);
        let Some(exchange) = exchange else {
            self.counts.refused(Refusal::ForeignAgent);
            return Reply::Refuse(
                StatusCode::FORBIDDEN,
                "this instance_uid is not this host's to report for".into(),
            );
        };
        // However the exchange ends — no reply in time, no Server, or the peer gone — its route
        // goes with it.
        let _route = Abandon {
            registry: &self.registry,
            uid,
            exchange,
        };
        if let Err(e) = self.pool.forward(uid, &report).await {
            warn!(agent = %uid, error = %e, "cannot forward a report upstream");
            return Reply::Refuse(StatusCode::BAD_GATEWAY, "cannot reach the Server".into());
        }
        match tokio::time::timeout(EXCHANGE_TIMEOUT, reply_rx).await {
            Ok(Ok(reply)) => Reply::Send(reply),
            _ => {
                debug!(agent = %uid, "no reply came back for a forwarded report");
                Reply::Refuse(
                    StatusCode::GATEWAY_TIMEOUT,
                    "no reply from the Server".into(),
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The DER of the PEM certificate `pem`.
    fn example_der(pem: &str) -> Vec<u8> {
        hivevm_tls::certificates(pem.as_bytes()).expect("one certificate")[0].to_vec()
    }

    /// The fixed bootstrap request is an enrolment of the fixed bootstrap certificate, and of no
    /// other; the certificate naming a host speaks as it, and the one naming none as the derived
    /// host of the example (DEV-libraries-packaged-before-published §16).
    /// Verifies: DEV-libraries-packaged-before-published, CLT-modes-and-gateway-bounds
    #[test]
    fn the_fixed_requests_and_certificates_are_read_as_their_examples() {
        let uid = InstanceUid::default();
        let hostless = example_der(include_str!(
            "../../../fleet-protocol/examples/hostless-certificate.pem"
        ));
        let named = example_der(include_str!(
            "../../../fleet-protocol/examples/host-certificate.pem"
        ));
        let bootstrap = include_bytes!("../../../fleet-protocol/examples/bootstrap-request.pem");
        assert_eq!(
            not_an_enrolment(&enrolment(uid, bootstrap.to_vec()), &hostless),
            None
        );
        assert!(not_an_enrolment(&enrolment(uid, bootstrap.to_vec()), &named).is_some());
        let renewal = include_bytes!("../../../fleet-protocol/examples/renewal-request.pem");
        assert!(not_an_enrolment(&enrolment(uid, renewal.to_vec()), &named).is_some());

        let host = include_str!("../../../fleet-protocol/examples/host.txt");
        assert_eq!(cache::host_of(&named).as_deref(), Some(host));
        assert_eq!(cache::speaker_of(&named).as_deref(), Some(host));
        assert_eq!(cache::host_of(&hostless), None);
        assert_eq!(
            cache::speaker_of(&hostless).as_deref(),
            Some(include_str!(
                "../../../fleet-protocol/examples/derived-host.txt"
            ))
        );
    }

    /// A Server that takes every report and answers none.
    async fn silent_upstream() -> std::net::SocketAddr {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(async move {
                    use futures_util::StreamExt;
                    if let Ok(mut socket) = tokio_tungstenite::accept_async(stream).await {
                        while socket.next().await.is_some() {}
                    }
                });
            }
        });
        addr
    }

    /// A certificate that names no host: each one a host of its own.
    fn certificate() -> Vec<u8> {
        let key = rcgen::KeyPair::generate().expect("key");
        rcgen::CertificateParams::new(vec!["edge".into()])
            .expect("params")
            .self_signed(&key)
            .expect("cert")
            .der()
            .to_vec()
    }

    /// A certificate that names `host`, as one the Server issues does.
    fn certificate_naming(host: &str) -> Vec<u8> {
        let key = rcgen::KeyPair::generate().expect("key");
        let mut params = rcgen::CertificateParams::new(Vec::<String>::new()).expect("params");
        params.subject_alt_names.push(rcgen::SanType::URI(
            format!("urn:opamp-fleet:host:{host}")
                .try_into()
                .expect("uri"),
        ));
        params.self_signed(&key).expect("cert").der().to_vec()
    }

    /// A Gateway's handler in front of a silent upstream, with a fresh, empty revocation list.
    async fn forwarding(state: &std::path::Path) -> Forwarding {
        forwarding_to(state, silent_upstream().await).await
    }

    /// A Gateway's handler in front of the upstream at `server`, with a fresh, empty revocation
    /// list.
    async fn forwarding_to(state: &std::path::Path, server: std::net::SocketAddr) -> Forwarding {
        forwarding_with(state, server, "").await
    }

    /// [`forwarding_to`], with `top` added to the top level of the Client's configuration.
    async fn forwarding_with(
        state: &std::path::Path,
        server: std::net::SocketAddr,
        top: &str,
    ) -> Forwarding {
        forwarding_keyed(state, server, top, "").await
    }

    /// [`forwarding_with`], with `gateway_keys` added to the `[gateway]` section.
    async fn forwarding_keyed(
        state: &std::path::Path,
        server: std::net::SocketAddr,
        top: &str,
        gateway_keys: &str,
    ) -> Forwarding {
        hivevm_tls::install_ring_provider();
        let config: Arc<ClientConfig> = Arc::new(
            toml::from_str(&format!(
                "endpoint = \"ws://{server}/v1/opamp\"\nstate_dir = {:?}\n{top}\
                 [gateway]\nlisten = \"127.0.0.1:9\"\nmax_carried_agents = 3\n{gateway_keys}",
                state.display().to_string()
            ))
            .expect("config"),
        );
        let (stop, shutdown) = crate::shutdown::shutdown_channel();
        std::mem::forget(stop);
        let cache = cache::PackageCache::open(config.clone(), shutdown)
            .await
            .expect("cache");
        let counts = own_counts();
        let registry = Arc::new(Registry::new(cache, counts));
        let revocations = RevocationList::new(REVOCATION_MAX_AGE);
        revocations.replace(HashSet::new(), None);
        Forwarding {
            pool: Pool::new(config, registry.clone()),
            registry,
            max_agents: 10,
            revocations,
            members: Members::default(),
            list_checked: std::sync::atomic::AtomicU64::new(u64::MAX),
            rate: Arc::new(rate::HostRate::new(Default::default())),
            counts,
        }
    }

    /// Totals of the test's own, so what one test counts is not another's
    /// (CLT-client-measures).
    fn own_counts() -> &'static GatewayCounts {
        Box::leak(Box::new(GatewayCounts::new()))
    }

    fn downstream(
        transport: Transport,
        replies: Option<mpsc::Sender<ServerToAgent>>,
        certificate: Vec<u8>,
    ) -> Downstream {
        Downstream {
            transport,
            peer: "test".to_string(),
            replies: replies.map(|sink| registry::Socket {
                sink,
                cut: registry::Cut::default(),
            }),
            carried: HashSet::new(),
            ended: Arc::default(),
            host: cache::host_of(&certificate),
            speaker: cache::speaker_of(&certificate).expect("a readable certificate"),
            end: cache::end_of(&certificate).expect("a readable certificate"),
            bucket: rate::Key::Host(cache::speaker_of(&certificate).expect("readable")),
            certificate,
            enrolling: false,
            _open: None,
        }
    }

    fn report(uid: InstanceUid) -> AgentToServer {
        AgentToServer {
            instance_uid: uid.as_bytes().to_vec(),
            ..Default::default()
        }
    }

    /// An upstream that completes each upgrade and counts it; one that `reads` answers pings (the
    /// library does as it reads) and counts them, one that does not is frozen: its kernel holds
    /// the connection and nothing comes back.
    async fn counting_upstream(
        reads: bool,
    ) -> (
        std::net::SocketAddr,
        Arc<std::sync::atomic::AtomicUsize>,
        Arc<std::sync::atomic::AtomicUsize>,
    ) {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        let (accepts, pings) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let (accepted, pinged) = (accepts.clone(), pings.clone());
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let pinged = pinged.clone();
                let Ok(mut socket) = tokio_tungstenite::accept_async(stream).await else {
                    continue;
                };
                accepted.fetch_add(1, Ordering::SeqCst);
                tokio::spawn(async move {
                    use futures_util::StreamExt;
                    if !reads {
                        std::future::pending::<()>().await;
                    }
                    while let Some(Ok(message)) = socket.next().await {
                        if matches!(message, tokio_tungstenite::tungstenite::Message::Ping(_)) {
                            pinged.fetch_add(1, Ordering::SeqCst);
                        }
                    }
                    drop(socket);
                });
            }
        });
        (addr, accepts, pings)
    }

    /// An upstream connection on which nothing arrives for one heartbeat interval is ended, and
    /// the Agent it carried is placed anew at its next report, on a connection of its own
    /// (SEC-tls13-transports-bounded §34,
    /// 4).
    /// Verifies: SEC-tls13-transports-bounded
    #[tokio::test]
    async fn an_upstream_connection_on_which_nothing_arrives_is_ended_and_its_agents_placed_anew() {
        use std::sync::atomic::Ordering;
        let dir = tempfile::tempdir().expect("tempdir");
        let (server, accepts, _) = counting_upstream(false).await;
        let forwarding = forwarding_with(dir.path(), server, "heartbeat_interval_secs = 1\n").await;
        let uid = InstanceUid::default();
        forwarding
            .pool
            .forward(uid, &report(uid))
            .await
            .expect("forwarded");
        let opened = std::time::Instant::now();
        assert_eq!(accepts.load(Ordering::SeqCst), 1, "one connection");
        let placed_anew = tokio::time::timeout(std::time::Duration::from_secs(20), async {
            loop {
                let _ = forwarding.pool.forward(uid, &report(uid)).await;
                if accepts.load(Ordering::SeqCst) == 2 {
                    return opened.elapsed();
                }
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
        })
        .await
        .expect("the Agent is placed on a new connection once the silent one ended");
        assert!(
            placed_anew >= std::time::Duration::from_secs(1),
            "not before the bound of one heartbeat interval: {placed_anew:?}"
        );
        assert!(
            placed_anew < std::time::Duration::from_secs(1) + POOL_WITHIN,
            "once the bound passes, within {POOL_WITHIN:?} of it: {placed_anew:?}"
        );
    }

    /// How soon after its bound of one second a silent upstream connection must have ended: a
    /// margin for a loaded test machine and the forwards' pace, well short of the bound times ten.
    const POOL_WITHIN: std::time::Duration = std::time::Duration::from_secs(3);

    /// An upstream that accepts the TCP connection and never answers the upgrade fails the
    /// forward once one heartbeat interval has passed, rather than holding it
    /// (SEC-tls13-transports-bounded §36).
    /// Verifies: SEC-tls13-transports-bounded
    #[tokio::test]
    async fn an_upstream_that_never_answers_the_upgrade_fails_the_forward_within_the_bound() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let server = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((stream, _)) = listener.accept().await {
                held.push(stream);
            }
        });
        let dir = tempfile::tempdir().expect("tempdir");
        let forwarding = forwarding_with(dir.path(), server, "heartbeat_interval_secs = 1\n").await;
        let uid = InstanceUid::default();
        let started = std::time::Instant::now();
        let forwarded = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            forwarding.pool.forward(uid, &report(uid)),
        )
        .await
        .expect("the forward ends within the test's bound");
        assert!(
            forwarded.is_err(),
            "an unanswered upgrade fails the forward"
        );
        let failed = started.elapsed();
        assert!(
            failed >= std::time::Duration::from_secs(1),
            "not before the bound: {failed:?}"
        );
        assert!(
            failed < std::time::Duration::from_secs(1) + POOL_WITHIN,
            "once the bound passes, within {POOL_WITHIN:?} of it: {failed:?}"
        );
    }

    /// An upstream connection ended for its silence is closed towards the Server too: its writer,
    /// which may be blocked on a peer that reads nothing, is aborted rather than left holding the
    /// socket (SEC-tls13-transports-bounded §37).
    /// Verifies: SEC-tls13-transports-bounded
    #[tokio::test]
    async fn an_ended_upstream_connection_is_closed_towards_the_server() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let server = listener.local_addr().expect("addr");
        let (thaw, thawed) = oneshot::channel::<()>();
        // Frozen until told to read; then reports whether the connection is gone.
        let closed = tokio::spawn(async move {
            use futures_util::StreamExt;
            let (stream, _) = listener.accept().await.expect("accept");
            let mut socket = tokio_tungstenite::accept_async(stream)
                .await
                .expect("handshake");
            let _ = thawed.await;
            tokio::time::timeout(std::time::Duration::from_secs(5), async {
                loop {
                    match socket.next().await {
                        None | Some(Err(_)) => return,
                        Some(Ok(tokio_tungstenite::tungstenite::Message::Close(_))) => return,
                        Some(Ok(_)) => {}
                    }
                }
            })
            .await
            .is_ok()
        });
        let dir = tempfile::tempdir().expect("tempdir");
        let forwarding = forwarding_with(dir.path(), server, "heartbeat_interval_secs = 1\n").await;
        let uid = InstanceUid::default();
        forwarding
            .pool
            .forward(uid, &report(uid))
            .await
            .expect("forwarded");
        let ended = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while forwarding.pool.live() > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
        })
        .await;
        assert!(ended.is_ok(), "the silent connection ends");
        let _ = thaw.send(());
        assert!(
            closed.await.expect("the server task"),
            "the Server sees the connection closed"
        );
    }

    /// An upstream that answers the pool's pings keeps its connection over several bounds,
    /// though it sends nothing else
    /// (SEC-tls13-transports-bounded §34).
    /// Verifies: SEC-tls13-transports-bounded
    #[tokio::test]
    async fn an_upstream_that_answers_pings_keeps_its_connection() {
        use std::sync::atomic::Ordering;
        let dir = tempfile::tempdir().expect("tempdir");
        let (server, accepts, pings) = counting_upstream(true).await;
        let forwarding = forwarding_with(dir.path(), server, "heartbeat_interval_secs = 1\n").await;
        let uid = InstanceUid::default();
        forwarding
            .pool
            .forward(uid, &report(uid))
            .await
            .expect("forwarded");
        let pinged = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while pings.load(Ordering::SeqCst) < 4 {
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
        })
        .await;
        assert!(pinged.is_ok(), "the pool pings a quiet upstream");
        forwarding
            .pool
            .forward(uid, &report(uid))
            .await
            .expect("forwarded again");
        assert_eq!(
            accepts.load(Ordering::SeqCst),
            1,
            "the connection stood through its pings"
        );
    }

    /// A peer that goes takes its Agents' places on the upstream connections with it, so a peer
    /// coming back under ever new `instance_uid`s grows nothing; an Agent another socket of the
    /// same host carries by then keeps its place and its route.
    /// Verifies: CLT-modes-and-gateway-bounds
    #[tokio::test]
    async fn the_agents_a_departed_peer_carried_are_released_from_the_pool() {
        let dir = tempfile::tempdir().expect("tempdir");
        let forwarding = forwarding(dir.path()).await;
        let host = certificate();
        let (first_tx, _first_rx) = mpsc::channel(64);
        let mut first = downstream(Transport::WebSocket, Some(first_tx), host.clone());
        let uids: Vec<InstanceUid> = (0..3).map(|_| InstanceUid::default()).collect();
        for uid in &uids {
            forwarding
                .forward_from_socket(&mut first, report(*uid))
                .await;
        }
        let (second_tx, _second_rx) = mpsc::channel(64);
        let mut second = downstream(Transport::WebSocket, Some(second_tx), host);
        forwarding
            .forward_from_socket(&mut second, report(uids[0]))
            .await;
        assert_eq!(forwarding.pool.assignments().0.len(), 3);

        forwarding.on_closed(first);

        assert_eq!(
            forwarding.pool.assignments(),
            (HashSet::from([uids[0]]), 1),
            "only the Agent still carried keeps its place"
        );
        assert!(forwarding.registry.routes(&uids[0]), "and its route");
        assert!(!forwarding.registry.routes(&uids[1]));
    }

    /// A plain-HTTP exchange that ends without its reply leaves no route behind.
    /// Verifies: CLT-modes-and-gateway-bounds
    #[tokio::test]
    async fn an_exchange_that_ends_without_its_reply_leaves_no_route() {
        let dir = tempfile::tempdir().expect("tempdir");
        let forwarding = forwarding(dir.path()).await;
        let uid = InstanceUid::default();
        let peer = downstream(Transport::Http, None, certificate());

        let waited = tokio::time::timeout(
            std::time::Duration::from_millis(200),
            forwarding.forward_exchange(&peer, report(uid)),
        )
        .await;

        assert!(waited.is_err(), "the silent upstream sent no reply");
        assert!(!forwarding.registry.routes(&uid), "the route is gone");
    }

    /// A reply for `uid`, as the Server would send one.
    fn reply_for(uid: InstanceUid) -> ServerToAgent {
        ServerToAgent {
            instance_uid: uid.as_bytes().to_vec(),
            ..Default::default()
        }
    }

    /// One plain-HTTP exchange of `peer` for `uid`, answered as the Server would answer it.
    async fn poll(forwarding: &Forwarding, peer: &Downstream, uid: InstanceUid) {
        let answer = async {
            while !forwarding.registry.routes(&uid) {
                tokio::task::yield_now().await;
            }
            forwarding.registry.deliver(uid, reply_for(uid));
        };
        let (reply, ()) = tokio::join!(forwarding.forward_exchange(peer, report(uid)), answer);
        assert!(matches!(reply, Reply::Send(_)), "the exchange was answered");
    }

    /// A removal the Server offers, a package set without the package under a hash of its own,
    /// reaches the Agent as the Server sent it, and leaves no artifact offered to its host
    /// (PKG-uninstall-explicit-until-put-back §5).
    /// Verifies: PKG-uninstall-explicit-until-put-back
    #[tokio::test]
    async fn a_removal_offer_passes_the_gateway_unchanged() {
        let dir = tempfile::tempdir().expect("tempdir");
        let forwarding = forwarding(dir.path()).await;
        let peer = downstream(Transport::Http, None, certificate_naming("h1"));
        let uid = InstanceUid::default();
        let path = "/api/v1/packages/otelcol/1.0.0/file";
        let removal = ServerToAgent {
            packages_available: Some(hivevm_opamp::proto::PackagesAvailable {
                packages: Default::default(),
                all_packages_hash: vec![9; 32],
            }),
            ..reply_for(uid)
        };
        for sent in [offer_for(uid, path), removal.clone()] {
            let answer = async {
                while !forwarding.registry.routes(&uid) {
                    tokio::task::yield_now().await;
                }
                forwarding.registry.deliver(uid, sent.clone());
            };
            let (reply, ()) = tokio::join!(forwarding.forward_exchange(&peer, report(uid)), answer);
            let Reply::Send(relayed) = reply else {
                panic!("the exchange was answered");
            };
            assert_eq!(relayed, sent, "relayed as sent");
        }
        assert!(forwarding.registry.cache().offered_to("h1", path).is_none());
    }

    /// A plain-HTTP peer that polls under ever new `instance_uid`s holds no more places on the
    /// upstream connections than its host holds bindings: the place of an Agent whose binding made
    /// room goes with it, and the Agents still bound keep theirs, on the same connection.
    /// Verifies: CLT-modes-and-gateway-bounds
    #[tokio::test]
    async fn a_polling_peer_under_new_instance_uids_holds_no_more_places_than_bindings() {
        let dir = tempfile::tempdir().expect("tempdir");
        let forwarding = forwarding(dir.path()).await;
        let peer = downstream(Transport::Http, None, certificate());
        let uids: Vec<InstanceUid> = (0..10).map(|_| InstanceUid::default()).collect();
        let mut placed = std::collections::HashMap::new();
        for uid in &uids {
            poll(&forwarding, &peer, *uid).await;
            placed.insert(*uid, forwarding.pool.connection_of(uid).expect("a place"));
        }

        assert_eq!(
            forwarding.pool.assignments(),
            (uids[7..].iter().copied().collect(), 3),
            "max_carried_agents is 3"
        );
        for uid in &uids[7..] {
            poll(&forwarding, &peer, *uid).await;
            assert_eq!(
                forwarding.pool.connection_of(uid),
                Some(placed[uid]),
                "an Agent still bound kept its connection"
            );
        }
    }

    /// A WebSocket peer whose report makes room among its host's bindings frees the place of the
    /// plain-HTTP Agent whose binding went.
    /// Verifies: CLT-modes-and-gateway-bounds
    #[tokio::test]
    async fn a_binding_a_socket_makes_room_with_frees_the_place_of_the_agent_it_displaced() {
        let dir = tempfile::tempdir().expect("tempdir");
        let forwarding = forwarding(dir.path()).await;
        let host = certificate();
        let polled = InstanceUid::default();
        poll(
            &forwarding,
            &downstream(Transport::Http, None, host.clone()),
            polled,
        )
        .await;
        let (tx, _rx) = mpsc::channel(64);
        let mut socket = downstream(Transport::WebSocket, Some(tx), host);
        let carried: Vec<InstanceUid> = (0..3).map(|_| InstanceUid::default()).collect();
        for uid in &carried {
            forwarding
                .forward_from_socket(&mut socket, report(*uid))
                .await;
        }

        assert_eq!(
            socket.carried.len(),
            3,
            "the socket's Agents were all bound"
        );
        assert_eq!(
            forwarding.pool.assignments(),
            (carried.iter().copied().collect(), 3),
            "the displaced Agent's place went with its binding"
        );
    }

    /// A second host reporting for an `instance_uid` bound to the first is not forwarded and takes
    /// no route, over WebSocket and over plain HTTP (`403`): the Server's next reply still reaches
    /// the first host. Two certificates that name no host are two hosts.
    /// Verifies: CLT-modes-and-gateway-bounds
    #[tokio::test]
    async fn a_report_for_another_hosts_instance_uid_is_not_forwarded() {
        let dir = tempfile::tempdir().expect("tempdir");
        let forwarding = forwarding(dir.path()).await;
        let uid = InstanceUid::default();
        let (owner_tx, mut owner_rx) = mpsc::channel(64);
        let mut owner = downstream(Transport::WebSocket, Some(owner_tx), certificate());
        forwarding
            .forward_from_socket(&mut owner, report(uid))
            .await;
        assert!(owner.carried.contains(&uid));

        let (thief_tx, mut thief_rx) = mpsc::channel(64);
        let mut thief = downstream(Transport::WebSocket, Some(thief_tx), certificate());
        forwarding
            .forward_from_socket(&mut thief, report(uid))
            .await;
        assert!(!thief.carried.contains(&uid), "the other host carries it");
        let exchange = downstream(Transport::Http, None, certificate());
        match forwarding.forward_exchange(&exchange, report(uid)).await {
            Reply::Refuse(status, _) => assert_eq!(status, StatusCode::FORBIDDEN),
            _ => panic!("a plain-HTTP report for another host's Agent was not refused"),
        }

        forwarding.registry.deliver(uid, reply_for(uid));
        assert!(
            owner_rx.try_recv().is_ok(),
            "the reply reached the bound host"
        );
        assert!(thief_rx.try_recv().is_err(), "and not the other one");
    }

    /// A host past its `max_carried_agents` brings no further Agent upstream.
    /// Verifies: CLT-modes-and-gateway-bounds
    #[tokio::test]
    async fn a_report_past_the_hosts_bindings_is_not_forwarded() {
        let dir = tempfile::tempdir().expect("tempdir");
        let forwarding = forwarding(dir.path()).await;
        let (tx, _rx) = mpsc::channel(64);
        let mut peer = downstream(Transport::WebSocket, Some(tx), certificate());
        let uids: Vec<InstanceUid> = (0..4).map(|_| InstanceUid::default()).collect();
        for uid in &uids {
            forwarding
                .forward_from_socket(&mut peer, report(*uid))
                .await;
        }
        assert_eq!(peer.carried.len(), 3, "max_carried_agents is 3");
        assert!(!peer.carried.contains(&uids[3]));
        assert!(!forwarding.registry.routes(&uids[3]));
    }

    /// A certificate that names no host and the one its renewal brings, naming the host the Server
    /// derived for it, are one host: its Agents stay bound across the renewal.
    /// Verifies: CLT-modes-and-gateway-bounds
    #[tokio::test]
    async fn a_renewal_naming_the_derived_host_keeps_the_agents_bound() {
        let dir = tempfile::tempdir().expect("tempdir");
        let forwarding = forwarding(dir.path()).await;
        let provisioned = certificate();
        // The host the Server names in the renewal, from the certificate's issuer and serial.
        let (issuer, serial) = revocations::certificate_id(&provisioned).expect("an id");
        let derived = fleet_protocol::host::derived(&issuer, &serial);
        assert_eq!(cache::host_of(&provisioned), None);
        let uid = InstanceUid::default();
        let (before_tx, _before_rx) = mpsc::channel(64);
        let mut before = downstream(Transport::WebSocket, Some(before_tx), provisioned);
        forwarding
            .forward_from_socket(&mut before, report(uid))
            .await;
        assert!(before.carried.contains(&uid));

        let (after_tx, mut after_rx) = mpsc::channel(64);
        let mut after = downstream(
            Transport::WebSocket,
            Some(after_tx),
            certificate_naming(&derived),
        );
        forwarding
            .forward_from_socket(&mut after, report(uid))
            .await;
        assert!(
            after.carried.contains(&uid),
            "the renewed certificate was refused"
        );
        forwarding.registry.deliver(uid, reply_for(uid));
        assert!(after_rx.try_recv().is_ok());
    }

    /// A CSR for a fresh key whose SANs ask for `uri`.
    fn csr_with_uri(uri: &str) -> Vec<u8> {
        csr_with_uris(&[uri])
    }

    /// A CSR for a fresh key whose SANs ask for each of `uris`.
    fn csr_with_uris(uris: &[&str]) -> Vec<u8> {
        let key = rcgen::KeyPair::generate().expect("key");
        let mut params = rcgen::CertificateParams::new(Vec::<String>::new()).expect("params");
        for uri in uris {
            params
                .subject_alt_names
                .push(rcgen::SanType::URI((*uri).try_into().expect("uri")));
        }
        params
            .serialize_request(&key)
            .expect("csr")
            .pem()
            .expect("pem")
            .into_bytes()
    }

    /// A CSR for a fresh key with a bootstrap proof embedding `certificate` (DER). Its signature
    /// is no signature at all: the Gateway does not check it.
    fn proof_of(certificate: &[u8]) -> Vec<u8> {
        csr_with_uri(&bootstrap_uri(certificate))
    }

    /// The SAN URI of a bootstrap proof embedding `certificate` (DER), its signature none at all.
    fn bootstrap_uri(certificate: &[u8]) -> String {
        use base64::Engine as _;
        format!(
            "{}{}",
            fleet_protocol::bootstrap_proof::URI_PREFIX,
            base64::engine::general_purpose::URL_SAFE_NO_PAD
                .encode(fleet_protocol::bootstrap_proof::encode(certificate, b"sig"))
        )
    }

    /// A request with a bootstrap proof is an enrolment only as exactly one PEM block, the rule
    /// the Server reads it by: behind a prefix, beside a second block, or after another request it
    /// is not forwarded.
    /// Verifies: CLT-modes-and-gateway-bounds
    #[test]
    fn an_enrolment_request_is_exactly_one_pem_block() {
        let uid = InstanceUid::default();
        let presented = certificate();
        let proof = || proof_of(&presented);
        let other = csr_with_uri("urn:example:other");
        assert_eq!(not_an_enrolment(&enrolment(uid, proof()), &presented), None);
        for crafted in [
            [b"x".to_vec(), proof()].concat(),
            [b"x".to_vec(), other.clone(), proof()].concat(),
            [proof(), other.clone()].concat(),
            [other, proof()].concat(),
        ] {
            let why = not_an_enrolment(&enrolment(uid, crafted), &presented).expect("forwarded");
            assert!(why.contains("bootstrap proof"), "{why}");
        }
    }

    /// An enrolling peer's request is forwarded only when its bootstrap proof embeds the very
    /// certificate the peer presented: one naming another certificate — one with that
    /// certificate's issuer and serial included — one whose proof does not parse, and one carrying
    /// the presented certificate with a byte changed are answered `403` and reach no route.
    /// Verifies: CLT-modes-and-gateway-bounds
    #[tokio::test]
    async fn an_enrolling_peer_proves_the_certificate_it_presented() {
        let dir = tempfile::tempdir().expect("tempdir");
        let forwarding = forwarding(dir.path()).await;
        // Two certificates of one issuer name and one serial, over keys of their own.
        let twin = || {
            let key = rcgen::KeyPair::generate().expect("key");
            let mut params = rcgen::CertificateParams::new(vec!["edge".into()]).expect("params");
            params.serial_number = Some(rcgen::SerialNumber::from_slice(&[0x2a; 8]));
            params.self_signed(&key).expect("cert").der().to_vec()
        };
        let presented = twin();
        let forged = twin();
        assert_eq!(
            revocations::certificate_id(&forged),
            revocations::certificate_id(&presented)
        );
        let peer = Downstream {
            enrolling: true,
            host: None,
            ..downstream(Transport::Http, None, presented.clone())
        };
        let mut altered = presented.clone();
        let last = altered.len() - 1;
        altered[last] ^= 0x01;
        let uid = InstanceUid::default();
        for csr in [
            proof_of(&certificate()),
            proof_of(&forged),
            proof_of(&altered),
            proof_of(&[presented.as_slice(), b"\0"].concat()),
            csr_with_uri(&format!(
                "{}AAAA",
                fleet_protocol::bootstrap_proof::URI_PREFIX
            )),
        ] {
            match forwarding
                .forward_enrolment(&peer, enrolment(uid, csr))
                .await
            {
                Reply::Refuse(status, why) => {
                    assert_eq!(status, StatusCode::FORBIDDEN, "{why}");
                    assert!(why.contains("the certificate it presented"), "{why}");
                }
                _ => panic!("a proof of another certificate was forwarded"),
            }
            assert!(!forwarding.registry.routes(&uid));
        }
    }

    /// A report of `uid` carrying `csr` and nothing else.
    fn enrolment(uid: InstanceUid, csr: Vec<u8>) -> AgentToServer {
        AgentToServer {
            instance_uid: uid.as_bytes().to_vec(),
            sequence_num: 1,
            capabilities: 1,
            connection_settings_request: Some(hivevm_opamp::proto::ConnectionSettingsRequest {
                opamp: Some(hivevm_opamp::proto::OpAmpConnectionSettingsRequest {
                    certificate_request: Some(hivevm_opamp::proto::CertificateRequest { csr }),
                }),
            }),
            ..Default::default()
        }
    }

    /// An enrolling peer's report is forwarded only when it carries a CSR with a bootstrap proof
    /// and nothing a member reports; any other is answered `403`. The one it forwards binds
    /// nothing: its exchange is its route until it ends, and an `instance_uid` bound to a host is
    /// not an enrolling peer's to report for.
    /// Verifies: CLT-modes-and-gateway-bounds
    #[tokio::test]
    async fn an_enrolling_peer_relays_one_enrolment_request_and_binds_nothing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let forwarding = forwarding(dir.path()).await;
        let presented = certificate();
        let peer = Downstream {
            enrolling: true,
            host: None,
            ..downstream(Transport::Http, None, presented.clone())
        };
        let proof = proof_of(&presented);
        let refused = |reply: Reply| match reply {
            Reply::Refuse(status, why) => {
                assert_eq!(status, StatusCode::FORBIDDEN, "{why}");
                why
            }
            _ => panic!("forwarded"),
        };

        let uid = InstanceUid::default();
        let described = AgentToServer {
            agent_description: Some(hivevm_opamp::proto::AgentDescription::default()),
            ..enrolment(uid, proof.clone())
        };
        let health = AgentToServer {
            health: Some(hivevm_opamp::proto::ComponentHealth::default()),
            ..enrolment(uid, proof.clone())
        };
        let flagged = AgentToServer {
            flags: 1,
            ..enrolment(uid, proof.clone())
        };
        for report in [
            report(uid),
            described,
            health,
            flagged,
            enrolment(uid, csr_with_uri("urn:example:nothing")),
            enrolment(
                uid,
                csr_with_uri(&format!("{}AAAA", fleet_protocol::renewal::URI_PREFIX)),
            ),
        ] {
            let why = refused(forwarding.forward_enrolment(&peer, report).await);
            assert!(why.contains("enrolling peer"), "{why}");
            assert!(!forwarding.registry.routes(&uid));
        }
        // A bootstrap proof of the very certificate presented does not pass with a renewal proof
        // beside it (CLT-modes-and-gateway-bounds §21).
        let renewal = format!("{}AAAA", fleet_protocol::renewal::URI_PREFIX);
        let both = csr_with_uris(&[&bootstrap_uri(&presented), &renewal]);
        let why = refused(
            forwarding
                .forward_enrolment(&peer, enrolment(uid, both))
                .await,
        );
        assert!(why.contains("both proofs"), "{why}");
        assert!(!forwarding.registry.routes(&uid));

        let mut exchange =
            Box::pin(forwarding.forward_enrolment(&peer, enrolment(uid, proof.clone())));
        // The exchange is under way once it is the route and holds its place upstream.
        let upstream = async {
            while !(forwarding.registry.routes(&uid)
                && forwarding.pool.assignments().0.contains(&uid))
            {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        };
        tokio::select! {
            _ = &mut exchange => panic!("the silent upstream answered"),
            reached = tokio::time::timeout(std::time::Duration::from_secs(10), upstream) => {
                reached.expect("its exchange is its route, with a place upstream");
            }
        }
        // Time for an exchange that binds to do so before the check that it does not.
        tokio::select! {
            _ = &mut exchange => panic!("the silent upstream answered"),
            () = tokio::time::sleep(std::time::Duration::from_millis(200)) => {}
        }
        assert!(
            !forwarding.registry.cache().is_bound(&uid),
            "it binds nothing"
        );
        drop(exchange);
        assert!(!forwarding.registry.routes(&uid), "gone with the exchange");
        assert!(
            !forwarding.pool.assignments().0.contains(&uid),
            "and its place upstream"
        );

        // An Agent a member bound is not an enrolling peer's to report for.
        let bound = InstanceUid::default();
        let (tx, _rx) = mpsc::channel(64);
        let mut member = downstream(Transport::WebSocket, Some(tx), certificate());
        forwarding
            .forward_from_socket(&mut member, report(bound))
            .await;
        refused(
            forwarding
                .forward_enrolment(&peer, enrolment(bound, proof))
                .await,
        );
    }

    /// Writes a self-signed CA named `name` into `dir` as `<file>.pem`; returns it.
    fn ca_file(
        dir: &std::path::Path,
        file: &str,
        name: &str,
    ) -> (std::path::PathBuf, rcgen::Issuer<'static, rcgen::KeyPair>) {
        let key = rcgen::KeyPair::generate().expect("key");
        let mut params = rcgen::CertificateParams::new(Vec::<String>::new()).expect("params");
        params
            .distinguished_name
            .push(rcgen::DnType::CommonName, name);
        params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        let cert = params.self_signed(&key).expect("ca");
        let path = dir.join(format!("{file}.pem"));
        std::fs::write(&path, cert.pem()).expect("write");
        (path, rcgen::Issuer::new(params, key))
    }

    /// `[gateway.tls]` with `client_ca_file` and, optionally, `bootstrap_ca_file`.
    fn gateway_tls(
        dir: &std::path::Path,
        client: &std::path::Path,
        bootstrap: Option<&std::path::Path>,
    ) -> GatewayTlsConfig {
        let key = rcgen::KeyPair::generate().expect("key");
        let cert = rcgen::CertificateParams::new(vec!["gateway".to_string()])
            .expect("params")
            .self_signed(&key)
            .expect("cert");
        std::fs::write(dir.join("listener.pem"), cert.pem()).expect("write");
        std::fs::write(dir.join("listener-key.pem"), key.serialize_pem()).expect("write");
        GatewayTlsConfig {
            cert_file: dir.join("listener.pem"),
            key_file: dir.join("listener-key.pem"),
            client_ca_file: Some(client.to_path_buf()),
            bootstrap_ca_file: bootstrap.map(std::path::Path::to_path_buf),
        }
    }

    /// With `bootstrap_ca_file` a peer of the client CA is a member and one of the bootstrap CA is
    /// enrolling; without it every peer is a member, as the handshake admits the client CA's alone.
    /// A CA in both files fails startup naming both keys.
    /// Verifies: CLT-modes-and-gateway-bounds
    #[test]
    fn a_bootstrap_ca_makes_its_peers_enrolling_and_may_not_be_the_client_ca() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (client, client_ca) = ca_file(dir.path(), "client-ca", "fleet client CA");
        let (bootstrap, bootstrap_ca) = ca_file(dir.path(), "bootstrap-ca", "fleet bootstrap CA");
        let leaf = |issuer: &rcgen::Issuer<'static, rcgen::KeyPair>| {
            let key = rcgen::KeyPair::generate().expect("key");
            rcgen::CertificateParams::new(vec!["edge".to_string()])
                .expect("params")
                .signed_by(&key, issuer)
                .expect("signed")
                .der()
                .to_vec()
        };
        let (member, enrolling) = (leaf(&client_ca), leaf(&bootstrap_ca));

        let (_, members) = server_tls(
            &gateway_tls(dir.path(), &client, Some(&bootstrap)),
            &CertificateEnds::new(),
        )
        .expect("serves");
        assert!(!members.enrolling(&member));
        assert!(members.enrolling(&enrolling));
        let (_, without) = server_tls(
            &gateway_tls(dir.path(), &client, None),
            &CertificateEnds::new(),
        )
        .expect("serves");
        assert!(
            !without.enrolling(&enrolling),
            "no bootstrap CA, no enrolling peer"
        );

        let Err(error) = server_tls(
            &gateway_tls(dir.path(), &client, Some(&client)),
            &CertificateEnds::new(),
        ) else {
            panic!("a CA in both files was taken");
        };
        assert!(
            error.contains("client_ca_file") && error.contains("bootstrap_ca_file"),
            "{error}"
        );
    }

    /// The certificate a Gateway serves downstream is measured: loading it keeps its end under the
    /// `gateway` role, and a new one replaces it (CLT-client-measures §26, §27).
    /// Verifies: CLT-client-measures
    #[test]
    fn a_gateway_reports_its_downstream_certificate_end() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (client, _) = ca_file(dir.path(), "client-ca", "fleet client CA");
        let tls = gateway_tls(dir.path(), &client, None);
        let ends = CertificateEnds::new();
        for days in [30, 90] {
            let key = rcgen::KeyPair::generate().expect("key");
            let mut params =
                rcgen::CertificateParams::new(vec!["gateway".to_string()]).expect("params");
            let now = time::OffsetDateTime::now_utc()
                .replace_nanosecond(0)
                .expect("whole");
            params.not_before = now - time::Duration::days(1);
            params.not_after = now + time::Duration::days(days);
            let cert = params.self_signed(&key).expect("cert");
            std::fs::write(&tls.cert_file, cert.pem()).expect("write");
            std::fs::write(&tls.key_file, key.serialize_pem()).expect("write");

            server_tls(&tls, &ends).expect("serves");
            assert_eq!(
                ends.kept(CertificateRole::Gateway).map(|v| v.not_after),
                Some(params.not_after.unix_timestamp()),
                "the end of the certificate valid for {days} days"
            );
        }
        assert_eq!(
            ends.kept(CertificateRole::Client),
            None,
            "the Gateway keeps no client end"
        );
    }

    /// A Server that answers nothing and, as each report arrives, records whether the bindings'
    /// store under `state` names `uid`.
    async fn store_watching_upstream(
        state: std::path::PathBuf,
        uid: InstanceUid,
    ) -> (std::net::SocketAddr, Arc<Mutex<Vec<bool>>>) {
        let seen: Arc<Mutex<Vec<bool>>> = Arc::default();
        let recorded = seen.clone();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let (state, seen) = (state.clone(), recorded.clone());
                tokio::spawn(async move {
                    use futures_util::StreamExt;
                    if let Ok(mut socket) = tokio_tungstenite::accept_async(stream).await {
                        while socket.next().await.is_some() {
                            let store =
                                std::fs::read_to_string(state.join(cache::DIR).join(store::NAME))
                                    .unwrap_or_default();
                            seen.lock()
                                .expect("seen")
                                .push(store.contains(&format!("b {uid} ")));
                        }
                    }
                });
            }
        });
        (addr, seen)
    }

    /// A binding made before a Gateway restarts holds after it: another host's report for the
    /// `instance_uid` is dropped over WebSocket and answered `403` over plain HTTP, and the host
    /// it is bound to is carried again. A binding read at start holds no place upstream until its
    /// Agent reports.
    /// Verifies: CLT-modes-and-gateway-bounds
    #[tokio::test]
    async fn a_binding_outlasts_a_gateway_restart() {
        let dir = tempfile::tempdir().expect("tempdir");
        let uid = InstanceUid::default();
        let owner = certificate();
        {
            let forwarding = forwarding(dir.path()).await;
            let (tx, _rx) = mpsc::channel(64);
            let mut socket = downstream(Transport::WebSocket, Some(tx), owner.clone());
            forwarding
                .forward_from_socket(&mut socket, report(uid))
                .await;
            assert!(socket.carried.contains(&uid));
        }

        let forwarding = forwarding(dir.path()).await;
        assert!(
            forwarding.pool.assignments().0.is_empty(),
            "no place upstream before the Agent reports"
        );
        let (thief_tx, _thief_rx) = mpsc::channel(64);
        let mut thief = downstream(Transport::WebSocket, Some(thief_tx), certificate());
        forwarding
            .forward_from_socket(&mut thief, report(uid))
            .await;
        assert!(!thief.carried.contains(&uid), "another host took it");
        match forwarding
            .forward_exchange(
                &downstream(Transport::Http, None, certificate()),
                report(uid),
            )
            .await
        {
            Reply::Refuse(status, _) => assert_eq!(status, StatusCode::FORBIDDEN),
            _ => panic!("a plain-HTTP report for another host's Agent was not refused"),
        }
        let (owner_tx, _owner_rx) = mpsc::channel(64);
        let mut socket = downstream(Transport::WebSocket, Some(owner_tx), owner);
        forwarding
            .forward_from_socket(&mut socket, report(uid))
            .await;
        assert!(socket.carried.contains(&uid), "its own host is carried");
        assert!(forwarding.registry.routes(&uid));
    }

    /// A report that makes a new binding reaches the Server only once the store holds the binding;
    /// when the store cannot be written it binds nothing, is not forwarded, and takes no route.
    /// Verifies: CLT-modes-and-gateway-bounds
    #[tokio::test]
    async fn a_new_binding_is_stored_before_its_report_is_forwarded() {
        let dir = tempfile::tempdir().expect("tempdir");
        let uid = InstanceUid::default();
        let (server, seen) = store_watching_upstream(dir.path().to_path_buf(), uid).await;
        let forwarding = forwarding_to(dir.path(), server).await;
        let (tx, _rx) = mpsc::channel(64);
        let mut socket = downstream(Transport::WebSocket, Some(tx), certificate());
        forwarding
            .forward_from_socket(&mut socket, report(uid))
            .await;
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while seen.lock().expect("seen").is_empty() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the report reached the Server");
        assert_eq!(*seen.lock().expect("seen"), vec![true]);

        forwarding.registry.cache().refuse_writes();
        let refused = InstanceUid::default();
        forwarding
            .forward_from_socket(&mut socket, report(refused))
            .await;
        assert!(!socket.carried.contains(&refused), "not carried");
        assert!(!forwarding.registry.cache().is_bound(&refused), "not bound");
        assert!(!forwarding.registry.routes(&refused), "no route");
        assert!(
            !forwarding.pool.assignments().0.contains(&refused),
            "not forwarded"
        );
        match forwarding
            .forward_exchange(
                &downstream(Transport::Http, None, certificate()),
                report(refused),
            )
            .await
        {
            Reply::Refuse(status, _) => assert_eq!(status, StatusCode::FORBIDDEN),
            _ => panic!("a report whose binding cannot be stored was forwarded"),
        }
    }

    /// A downstream certificate whose serial is longer than RFC 5280's 20 octets is refused `401`
    /// on both transports, as the Server refuses it on its own `/v1/opamp`; one of 20 octets is
    /// admitted. The list is bounded on 20 octets, so it could not judge the longer one.
    /// Verifies: Q-2, CLT-modes-and-gateway-bounds
    #[tokio::test]
    async fn a_certificate_with_a_serial_past_twenty_octets_is_refused_as_the_server_refuses_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let forwarding = forwarding(dir.path()).await;
        let in_a_year = time::OffsetDateTime::now_utc() + time::Duration::days(365);
        let with_serial = |octets: usize| {
            let mut serial = vec![0x11; octets];
            serial[0] = 0x01;
            certificate_until("long-serial", in_a_year, &serial)
        };
        for transport in [Transport::WebSocket, Transport::Http] {
            assert!(
                connecting(&forwarding, transport, &with_serial(20)).is_ok(),
                "20 octets over {transport:?}"
            );
            match connecting(&forwarding, transport, &with_serial(21)) {
                Err(rejection) => assert_eq!(rejection.status, StatusCode::UNAUTHORIZED),
                Ok(_) => panic!("a 21-octet serial was admitted over {transport:?}"),
            }
        }
        // Nor does it name a host or an end the bindings could take.
        assert!(cache::host_of(&with_serial(21)).is_none());
        assert!(cache::end_of(&with_serial(21)).is_none());
        assert!(cache::speaker_of(&with_serial(21)).is_none());
    }

    /// A downstream connection counts as open from its admission until it drops, on either
    /// transport; a refused one never counts (CLT-client-measures §17).
    /// Verifies: CLT-client-measures
    #[tokio::test]
    async fn a_downstream_connection_is_counted_while_it_is_open() {
        let dir = tempfile::tempdir().expect("tempdir");
        let forwarding = forwarding(dir.path()).await;
        let socket = connecting(&forwarding, Transport::WebSocket, &certificate())
            .unwrap_or_else(|_| panic!("admitted"));
        let exchange = connecting(&forwarding, Transport::Http, &certificate())
            .unwrap_or_else(|_| panic!("admitted"));
        assert_eq!(forwarding.counts.connections(), 2);
        forwarding.on_closed(socket.0);
        assert_eq!(forwarding.counts.connections(), 1);
        drop(exchange);
        assert_eq!(forwarding.counts.connections(), 0);

        let revoked = certificate();
        let id = revocations::certificate_id(&revoked).expect("id");
        forwarding.revocations.replace(HashSet::from([id]), None);
        assert!(connecting(&forwarding, Transport::WebSocket, &revoked).is_err());
        assert_eq!(
            forwarding.counts.connections(),
            0,
            "a refused one never opened"
        );
    }

    /// Each refusal is counted once, under its own reason: past the rate limit, a revoked
    /// certificate, another host's Agent, and an enrolling peer's message that is no enrolment
    /// request (CLT-client-measures §18).
    /// Verifies: CLT-client-measures
    #[tokio::test]
    async fn each_refusal_is_counted_once_by_its_reason() {
        let dir = tempfile::tempdir().expect("tempdir");
        let forwarding = limited(dir.path(), 1).await;
        let counted = |why| forwarding.counts.refusals(why);

        // Past the limit: the second message of a host whose bucket holds one.
        let (tx, _rx) = mpsc::channel(64);
        let mut socket = downstream(Transport::WebSocket, Some(tx), certificate());
        let uid = InstanceUid::default();
        forwarding.on_message(&mut socket, report(uid)).await;
        forwarding.on_message(&mut socket, report(uid)).await;
        assert_eq!(counted(Refusal::RateLimit), 1);

        // Another host's Agent, over a socket and over plain HTTP.
        let (tx, _rx) = mpsc::channel(64);
        let mut thief = downstream(Transport::WebSocket, Some(tx), certificate());
        forwarding
            .forward_from_socket(&mut thief, report(uid))
            .await;
        let exchange = downstream(Transport::Http, None, certificate());
        forwarding.forward_exchange(&exchange, report(uid)).await;
        assert_eq!(counted(Refusal::ForeignAgent), 2);

        // An enrolling peer's report that is no enrolment request.
        let presented = certificate();
        let peer = Downstream {
            enrolling: true,
            host: None,
            ..downstream(Transport::Http, None, presented.clone())
        };
        forwarding.forward_enrolment(&peer, report(uid)).await;
        assert_eq!(counted(Refusal::Enrolment), 1);

        // A revoked certificate, at admission.
        let revoked = certificate();
        let id = revocations::certificate_id(&revoked).expect("id");
        forwarding.revocations.replace(HashSet::from([id]), None);
        assert!(connecting(&forwarding, Transport::Http, &revoked).is_err());
        assert_eq!(counted(Refusal::Revoked), 1);

        assert_eq!(
            [
                Refusal::RateLimit,
                Refusal::Revoked,
                Refusal::ForeignAgent,
                Refusal::Enrolment
            ]
            .map(counted),
            [1, 1, 2, 1],
            "nothing was counted twice"
        );
    }

    /// A request's view as the endpoint hands it to the handler: `certificate` presented, over
    /// `transport`.
    fn connecting(
        forwarding: &Forwarding,
        transport: Transport,
        certificate: &[u8],
    ) -> Result<(Downstream, Option<Replies>), Rejection> {
        let headers = axum::http::HeaderMap::new();
        let mut extensions = axum::http::Extensions::new();
        extensions.insert(PeerCertificate(Some(
            rustls::pki_types::CertificateDer::from(certificate.to_vec()),
        )));
        forwarding.on_connecting(&RequestInfo {
            transport,
            headers: &headers,
            extensions: &extensions,
            peer: None,
        })
    }

    /// Damages the store under `state` in one of the ways that make it unreadable.
    fn damage(state: &std::path::Path, how: &str) {
        let dir = state.join(cache::DIR);
        let path = dir.join(store::NAME);
        std::fs::create_dir_all(&dir).expect("dir");
        let header = "opamp-fleet-gateway-bindings 1\n";
        let write = |contents: &str| {
            hivevm_nofollow::HeldDir::open(&dir)
                .expect("held")
                .write(store::NAME, contents.as_bytes(), 0o600)
                .expect("write");
        };
        match how {
            "an unparsable line before its last" => {
                write(&format!("{header}garbage\nu {}\n", InstanceUid::default()));
            }
            "an unknown version" => write("opamp-fleet-gateway-bindings 2\n"),
            "past its bound" => {
                write(header);
                std::fs::OpenOptions::new()
                    .write(true)
                    .open(&path)
                    .expect("open")
                    .set_len(store::MAX_BYTES + 1)
                    .expect("grow");
            }
            "a directory" => std::fs::create_dir(&path).expect("dir"),
            #[cfg(unix)]
            "a link" => {
                let target = state.join("elsewhere");
                std::fs::write(&target, header).expect("write");
                std::os::unix::fs::symlink(&target, &path).expect("link");
            }
            #[cfg(unix)]
            "not 0600" => {
                use std::os::unix::fs::PermissionsExt as _;
                write(header);
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644))
                    .expect("chmod");
            }
            _ => unreachable!("{how}"),
        }
    }

    /// While the store cannot be read the Gateway carries no downstream Agent: a WebSocket upgrade
    /// and a member's plain-HTTP report are answered `503`, whatever damaged the store, and the
    /// store is left as it was found. An enrolling peer's one request is still relayed upstream,
    /// since it binds nothing.
    /// Verifies: CLT-modes-and-gateway-bounds
    #[tokio::test]
    async fn an_unreadable_store_refuses_every_downstream_agent() {
        let mut ways = vec![
            "an unparsable line before its last",
            "an unknown version",
            "past its bound",
            "a directory",
        ];
        if cfg!(unix) {
            ways.extend(["a link", "not 0600"]);
        }
        for how in ways {
            let dir = tempfile::tempdir().expect("tempdir");
            damage(dir.path(), how);
            let store = dir.path().join(cache::DIR).join(store::NAME);
            let before = std::fs::symlink_metadata(&store).expect("metadata");
            let forwarding = forwarding(dir.path()).await;
            assert!(
                forwarding.registry.cache().unreadable().is_some(),
                "{how} was read"
            );
            let member = certificate();
            match connecting(&forwarding, Transport::WebSocket, &member) {
                Err(rejection) => {
                    assert_eq!(rejection.status, StatusCode::SERVICE_UNAVAILABLE, "{how}");
                }
                Ok(_) => panic!("{how}: a WebSocket upgrade was taken"),
            }
            let Ok((mut exchange, _)) = connecting(&forwarding, Transport::Http, &member) else {
                panic!("{how}: a plain-HTTP exchange was not let through to be judged");
            };
            match forwarding
                .on_message(&mut exchange, report(InstanceUid::default()))
                .await
            {
                Reply::Refuse(status, _) => {
                    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{how}");
                }
                _ => panic!("{how}: a report was forwarded"),
            }

            let presented = certificate();
            let mut enrolling = Downstream {
                enrolling: true,
                host: None,
                ..downstream(Transport::Http, None, presented.clone())
            };
            let uid = InstanceUid::default();
            let request = enrolment(uid, proof_of(&presented));
            let mut relayed = Box::pin(forwarding.on_message(&mut enrolling, request));
            let upstream = async {
                while !forwarding.pool.assignments().0.contains(&uid) {
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                }
            };
            tokio::select! {
                _ = &mut relayed => panic!("{how}: the enrolment was answered at the Gateway"),
                went = tokio::time::timeout(std::time::Duration::from_secs(10), upstream) => {
                    went.unwrap_or_else(|_| panic!("{how}: the enrolment went upstream"));
                }
            }
            // Time for a relay that writes the store to do so before the check that it does not.
            tokio::select! {
                _ = &mut relayed => panic!("{how}: the enrolment was answered at the Gateway"),
                () = tokio::time::sleep(std::time::Duration::from_millis(200)) => {}
            }
            drop(relayed);

            let after = std::fs::symlink_metadata(&store).expect("metadata");
            assert_eq!(
                (after.len(), after.modified().ok()),
                (before.len(), before.modified().ok()),
                "{how}: the store was rewritten"
            );
        }
    }

    /// A last line without its newline is dropped as a write a crash cut off, and the bindings
    /// before it hold: another host's report for one of them is refused.
    /// Verifies: CLT-modes-and-gateway-bounds
    #[tokio::test]
    async fn a_store_cut_off_mid_line_keeps_the_bindings_before_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let owner = certificate();
        let (uid, other) = (InstanceUid::default(), InstanceUid::default());
        let end = cache::end_of(&owner).expect("end");
        let host = cache::speaker_of(&owner).expect("host");
        let held =
            hivevm_nofollow::HeldDir::create(&dir.path().join(cache::DIR), 0o700).expect("dir");
        let lines: Vec<String> = [
            policy::Change::Ends(host.clone(), end),
            policy::Change::Bound(uid, host),
        ]
        .iter()
        .map(|change| store::line(change).expect("line"))
        .collect();
        let contents = format!(
            "opamp-fleet-gateway-bindings 1\n{}\n{}\nb {other} cut-of",
            lines[0], lines[1]
        );
        held.write(store::NAME, contents.as_bytes(), 0o600)
            .expect("write");

        let forwarding = forwarding(dir.path()).await;
        assert!(forwarding.registry.cache().unreadable().is_none());
        assert!(forwarding.registry.cache().is_bound(&uid));
        assert!(!forwarding.registry.cache().is_bound(&other), "dropped");
        match forwarding
            .forward_exchange(
                &downstream(Transport::Http, None, certificate()),
                report(uid),
            )
            .await
        {
            Reply::Refuse(status, _) => assert_eq!(status, StatusCode::FORBIDDEN),
            _ => panic!("another host's report was forwarded"),
        }
    }

    /// A certificate naming `host`, valid until `not_after`, with `serial`.
    fn certificate_until(host: &str, not_after: time::OffsetDateTime, serial: &[u8]) -> Vec<u8> {
        let key = rcgen::KeyPair::generate().expect("key");
        let mut params = rcgen::CertificateParams::new(Vec::<String>::new()).expect("params");
        params.subject_alt_names.push(rcgen::SanType::URI(
            format!("urn:opamp-fleet:host:{host}")
                .try_into()
                .expect("uri"),
        ));
        params.not_before = not_after - time::Duration::days(60);
        params.not_after = not_after;
        params.serial_number = Some(rcgen::SerialNumber::from_slice(serial));
        params.self_signed(&key).expect("cert").der().to_vec()
    }

    /// What the store under `state` reads back to.
    fn stored(state: &std::path::Path) -> policy::Bindings {
        let held = hivevm_nofollow::HeldDir::open(&state.join(cache::DIR)).expect("held");
        policy::Bindings::replay(store::load(&held).expect("load")).expect("replay")
    }

    /// A Server's offer of one artifact to `uid`.
    fn offer_for(uid: InstanceUid, path: &str) -> ServerToAgent {
        ServerToAgent {
            packages_available: Some(hivevm_opamp::proto::PackagesAvailable {
                packages: std::iter::once((
                    "p".to_string(),
                    hivevm_opamp::proto::PackageAvailable {
                        file: Some(hivevm_opamp::proto::DownloadableFile {
                            download_url: path.to_string(),
                            content_hash: vec![7; 32],
                            ..Default::default()
                        }),
                        ..Default::default()
                    },
                ))
                .collect(),
                all_packages_hash: vec![1; 32],
            }),
            ..reply_for(uid)
        }
    }

    /// A host whose certificate the revocation list names loses every binding — a serial with a
    /// leading zero among them, which the list names without it — with its route, its current offer
    /// and its place upstream, in memory and in the store; another host's report then binds the
    /// `instance_uid`. Another host's bindings stay.
    /// Verifies: CLT-modes-and-gateway-bounds
    #[tokio::test]
    async fn a_revoked_hosts_bindings_end_with_their_route_offer_and_place() {
        let dir = tempfile::tempdir().expect("tempdir");
        let forwarding = forwarding(dir.path()).await;
        let in_a_year = time::OffsetDateTime::now_utc() + time::Duration::days(365);
        let owner = certificate_until("revoked-host", in_a_year, &[0x0a, 0x01]);
        let (issuer, serial) = revocations::certificate_id(&owner).expect("id");
        assert_eq!(
            serial, "a01",
            "the list names a serial without its leading zero"
        );

        let (socketed, polled, kept) = (
            InstanceUid::default(),
            InstanceUid::default(),
            InstanceUid::default(),
        );
        let (tx, _rx) = mpsc::channel(64);
        let mut socket = downstream(Transport::WebSocket, Some(tx), owner.clone());
        forwarding
            .forward_from_socket(&mut socket, report(socketed))
            .await;
        poll(
            &forwarding,
            &downstream(Transport::Http, None, owner.clone()),
            polled,
        )
        .await;
        let (other_tx, _other_rx) = mpsc::channel(64);
        let mut other = downstream(
            Transport::WebSocket,
            Some(other_tx),
            certificate_naming("other-host"),
        );
        forwarding
            .forward_from_socket(&mut other, report(kept))
            .await;
        let path = "/api/v1/packages/otelcol/1.0.0/file";
        forwarding
            .registry
            .deliver(socketed, offer_for(socketed, path));
        let cache = forwarding.registry.cache();
        assert!(cache.offered_to("revoked-host", path).is_some());
        assert!(forwarding.pool.assignments().0.contains(&polled));

        forwarding
            .revocations
            .replace(HashSet::from([(issuer, serial)]), None);
        forwarding.end_certificates(cache::now()).await;

        for uid in [socketed, polled] {
            assert!(!cache.is_bound(&uid), "the binding ended");
            assert!(!forwarding.registry.routes(&uid), "its route went");
            assert!(
                !forwarding.pool.assignments().0.contains(&uid),
                "its place upstream went"
            );
            assert_eq!(stored(dir.path()).host_of(&uid), None, "and the store's");
        }
        assert!(
            cache.offered_to("revoked-host", path).is_none(),
            "its offer went"
        );
        assert!(cache.is_bound(&kept), "another host's binding stayed");
        assert!(forwarding.registry.routes(&kept));

        let (next_tx, _next_rx) = mpsc::channel(64);
        let mut next = downstream(
            Transport::WebSocket,
            Some(next_tx),
            certificate_naming("next-host"),
        );
        forwarding
            .forward_from_socket(&mut next, report(socketed))
            .await;
        assert!(next.carried.contains(&socketed), "bound anew");
    }

    /// A host's bindings end once the latest `notAfter` it reported under has passed by the
    /// Gateway's clock, at start too, and not before: a host that reports under a renewed
    /// certificate keeps them past the old one's `notAfter`. A report under a certificate that has
    /// expired binds nothing.
    /// Verifies: CLT-modes-and-gateway-bounds
    #[tokio::test]
    async fn a_hosts_bindings_end_with_the_last_certificate_it_reported_under() {
        let dir = tempfile::tempdir().expect("tempdir");
        let forwarding = forwarding(dir.path()).await;
        let today = time::OffsetDateTime::now_utc();
        let first = certificate_until("renewing-host", today + time::Duration::days(1), &[1]);
        let renewed = certificate_until("renewing-host", today + time::Duration::days(30), &[2]);
        let first_end = cache::end_of(&first).expect("end").not_after;
        let renewed_end = cache::end_of(&renewed).expect("end").not_after;
        let uid = InstanceUid::default();
        let (tx, _rx) = mpsc::channel(64);
        let mut socket = downstream(Transport::WebSocket, Some(tx), first);
        forwarding
            .forward_from_socket(&mut socket, report(uid))
            .await;
        let (tx, _rx) = mpsc::channel(64);
        let mut socket = downstream(Transport::WebSocket, Some(tx), renewed);
        forwarding
            .forward_from_socket(&mut socket, report(uid))
            .await;
        assert!(socket.carried.contains(&uid));

        forwarding.end_certificates(first_end + 1).await;
        let cache = forwarding.registry.cache();
        assert!(
            cache.is_bound(&uid),
            "renewed, so kept past the first notAfter"
        );
        forwarding.end_certificates(renewed_end + 1).await;
        assert!(!cache.is_bound(&uid), "ended with the renewed one");
        assert_eq!(stored(dir.path()).host_of(&uid), None);

        let expired = certificate_until("late-host", today - time::Duration::days(1), &[3]);
        let fresh = InstanceUid::default();
        let (tx, _rx) = mpsc::channel(64);
        let mut socket = downstream(Transport::WebSocket, Some(tx), expired.clone());
        forwarding
            .forward_from_socket(&mut socket, report(fresh))
            .await;
        assert!(!socket.carried.contains(&fresh) && !cache.is_bound(&fresh));
        match forwarding
            .forward_exchange(
                &downstream(Transport::Http, None, expired.clone()),
                report(fresh),
            )
            .await
        {
            Reply::Refuse(status, _) => assert_eq!(status, StatusCode::FORBIDDEN),
            _ => panic!("a report under an expired certificate was forwarded"),
        }

        // A binding whose host's end passed while the Gateway was down ends at start. The removals
        // above may still be compacted after they were answered: the lines appended here would
        // land in the file the rewrite replaces.
        forwarding.registry.cache().settled();
        drop(forwarding);
        let soon = InstanceUid::default();
        let passed = policy::End {
            not_after: cache::now() - 1,
            ..cache::end_of(&expired).expect("end")
        };
        let lines: String = [
            policy::Change::Ends("gone-host".into(), passed),
            policy::Change::Bound(soon, "gone-host".into()),
        ]
        .iter()
        .map(|change| format!("{}\n", store::line(change).expect("line")))
        .collect();
        std::io::Write::write_all(
            &mut std::fs::OpenOptions::new()
                .append(true)
                .open(dir.path().join(cache::DIR).join(store::NAME))
                .expect("open"),
            lines.as_bytes(),
        )
        .expect("append");
        assert_eq!(stored(dir.path()).host_of(&soon), Some("gone-host"));
        let restarted = forwarding_to(dir.path(), silent_upstream().await).await;
        assert!(
            !restarted.registry.cache().is_bound(&soon),
            "ended at start"
        );
        assert_eq!(stored(dir.path()).host_of(&soon), None);
    }

    /// Ending a host's bindings takes their routes with them under the lock a bind takes: once
    /// another host begins to bind the `instance_uid`, the ended host's socket receives none of
    /// the Server's replies, even when that binding cannot be written. The new host's place
    /// upstream is its own.
    /// Verifies: CLT-modes-and-gateway-bounds
    #[tokio::test]
    async fn an_ended_hosts_route_is_gone_before_another_host_binds_its_instance_uid() {
        let dir = tempfile::tempdir().expect("tempdir");
        let forwarding = forwarding(dir.path()).await;
        let in_a_year = time::OffsetDateTime::now_utc() + time::Duration::days(365);
        let owner = certificate_until("ended-host", in_a_year, &[5]);
        let uid = InstanceUid::default();
        let (owner_tx, mut owner_rx) = mpsc::channel(64);
        let mut socket = downstream(Transport::WebSocket, Some(owner_tx), owner.clone());
        forwarding
            .forward_from_socket(&mut socket, report(uid))
            .await;
        assert!(forwarding.registry.routes(&uid));

        let id = revocations::certificate_id(&owner).expect("id");
        forwarding.revocations.replace(HashSet::from([id]), None);
        let revoked = |end: &policy::End| forwarding.revocations.lists(&end.issuer, &end.serial);
        let (ended, _) = forwarding
            .registry
            .end_certificates(cache::now(), Some(&revoked));
        assert_eq!(ended, vec![uid]);
        assert!(!forwarding.registry.routes(&uid), "its route went with it");

        let next = certificate_naming("next-host");
        let (begun, _) = forwarding.registry.cache().begin_bind(
            uid,
            &cache::speaker_of(&next).expect("host"),
            &cache::end_of(&next).expect("end"),
            |_| false,
        );
        assert!(
            matches!(begun, cache::Begun::Writing(_)),
            "bound anew, pending"
        );
        assert!(!forwarding
            .registry
            .cache()
            .finish_bind(uid, "next-host", false));
        forwarding.registry.deliver(uid, reply_for(uid));
        assert!(owner_rx.try_recv().is_err(), "the ended host hears nothing");
    }

    /// Two Agents of a host that reports for the first time arrive together: the second waits
    /// for the store to hold the host's end the first moved, and both are carried. A liveness
    /// test: it holds too where the second report is forwarded at once, without waiting. That
    /// nothing relies on an end the store does not hold is what
    /// `policy::tests::a_moved_end_is_pending_until_written` tests.
    /// Verifies: CLT-modes-and-gateway-bounds
    #[tokio::test]
    async fn a_report_waits_for_its_hosts_end_another_report_is_writing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let forwarding = forwarding(dir.path()).await;
        let host = certificate();
        let [first, second] = [(); 2].map(|()| InstanceUid::default());
        let (tx, _rx) = mpsc::channel(64);
        let mut one = downstream(Transport::WebSocket, Some(tx), host.clone());
        let (tx, _rx) = mpsc::channel(64);
        let mut other = downstream(Transport::WebSocket, Some(tx), host);
        tokio::join!(
            forwarding.forward_from_socket(&mut one, report(first)),
            forwarding.forward_from_socket(&mut other, report(second)),
        );
        assert!(one.carried.contains(&first));
        assert!(
            other.carried.contains(&second),
            "the second waited, then was bound"
        );
        assert_eq!(
            stored(dir.path()).len(),
            2,
            "both bindings are in the store"
        );
    }

    /// A Gateway's handler whose downstream hosts' buckets hold `burst` tokens and gain none while
    /// the test runs.
    async fn limited(state: &std::path::Path, burst: u32) -> Forwarding {
        let mut forwarding = forwarding(state).await;
        forwarding.rate = Arc::new(rate::HostRate::frozen(
            crate::config::GatewayRateLimitConfig {
                messages_per_sec: 1,
                burst,
            },
        ));
        forwarding
    }

    /// The `instance_uid` a refusal past the rate limit answers, or `None` when the report was not
    /// refused so.
    fn throttled(reply: &Reply) -> Option<Vec<u8>> {
        match reply {
            Reply::Send(reply) => reply
                .error_response
                .as_ref()
                .filter(|error| {
                    error.r#type == hivevm_opamp::proto::ServerErrorResponseType::Unavailable as i32
                        && error.error_message.contains("too many messages")
                        && matches!(
                            error.details,
                            Some(hivevm_opamp::proto::server_error_response::Details::RetryInfo(_))
                        )
                })
                .map(|_| reply.instance_uid.clone()),
            _ => None,
        }
    }

    /// A host past its burst is answered `Unavailable` with `RetryInfo` and its own
    /// `instance_uid`, over a WebSocket and over plain HTTP; its report is not forwarded and binds
    /// nothing, and the WebSocket stays open. Another host behind the same Gateway is forwarded
    /// meanwhile.
    /// Verifies: CLT-modes-and-gateway-bounds
    #[tokio::test]
    async fn a_host_past_its_burst_is_answered_unavailable_and_another_is_forwarded() {
        let dir = tempfile::tempdir().expect("tempdir");
        let forwarding = limited(dir.path(), 2).await;

        let (tx, _rx) = mpsc::channel(64);
        let mut socket = downstream(Transport::WebSocket, Some(tx), certificate());
        let [first, second, third] = [(); 3].map(|()| InstanceUid::default());
        for uid in [first, second] {
            let reply = forwarding.on_message(&mut socket, report(uid)).await;
            assert!(matches!(reply, Reply::Nothing), "within the burst");
        }
        for uid in [third, first] {
            let reply = forwarding.on_message(&mut socket, report(uid)).await;
            assert_eq!(throttled(&reply), Some(uid.as_bytes().to_vec()));
        }
        assert!(!socket.carried.contains(&third));
        assert!(!forwarding.registry.routes(&third), "not forwarded");
        assert!(
            !forwarding.registry.cache().is_bound(&third),
            "binds nothing"
        );
        assert!(
            !forwarding.pool.assignments().0.contains(&third),
            "no place upstream"
        );
        assert!(
            forwarding.closing(&socket).is_none(),
            "the socket stays open"
        );
        // An undecodable frame is counted too, as the Server counts it, and names no Agent.
        let unreadable = Unreadable::Body(
            <AgentToServer as prost::Message>::decode(&[0xff][..]).expect_err("garbage"),
        );
        let reply = forwarding.on_unreadable(&mut socket, &unreadable);
        assert_eq!(throttled(&reply), Some(Vec::new()));

        // Over plain HTTP: the same answer, as the body of the exchange.
        let polling = certificate();
        let exchange = || downstream(Transport::Http, None, polling.clone());
        let polled = InstanceUid::default();
        for _ in 0..2 {
            let answer = async {
                while !forwarding.registry.routes(&polled) {
                    tokio::task::yield_now().await;
                }
                forwarding.registry.deliver(polled, reply_for(polled));
            };
            let mut peer = exchange();
            let (reply, ()) =
                tokio::join!(forwarding.on_message(&mut peer, report(polled)), answer);
            assert!(throttled(&reply).is_none(), "within the burst");
        }
        let fresh = InstanceUid::default();
        let reply = forwarding.on_message(&mut exchange(), report(fresh)).await;
        assert_eq!(throttled(&reply), Some(fresh.as_bytes().to_vec()));
        assert!(!forwarding.registry.routes(&fresh));
        assert!(!forwarding.registry.cache().is_bound(&fresh));

        // Another host has a bucket of its own.
        let (tx, _rx) = mpsc::channel(64);
        let mut other = downstream(Transport::WebSocket, Some(tx), certificate());
        let theirs = InstanceUid::default();
        let reply = forwarding.on_message(&mut other, report(theirs)).await;
        assert!(matches!(reply, Reply::Nothing));
        assert!(other.carried.contains(&theirs), "forwarded meanwhile");
        assert!(forwarding.pool.assignments().0.contains(&theirs));
    }

    /// New `instance_uid`s, new connections and a renewed certificate of one host take from the
    /// one bucket of that host.
    /// Verifies: CLT-modes-and-gateway-bounds
    #[tokio::test]
    async fn every_connection_uid_and_renewed_certificate_of_a_host_takes_from_one_bucket() {
        let dir = tempfile::tempdir().expect("tempdir");
        let forwarding = limited(dir.path(), 3).await;
        let provisioned = certificate();
        let (issuer, serial) = revocations::certificate_id(&provisioned).expect("an id");
        let renewed = certificate_naming(&fleet_protocol::host::derived(&issuer, &serial));
        // Each connection keyed as the endpoint keys it when it opens.
        let mut held = Vec::new();
        let mut sockets: Vec<Downstream> = [&provisioned, &provisioned, &renewed, &renewed]
            .into_iter()
            .map(|certificate| {
                let (socket, replies) = connecting(&forwarding, Transport::WebSocket, certificate)
                    .unwrap_or_else(|_| panic!("admitted"));
                held.push(replies);
                socket
            })
            .collect();
        let mut replies = Vec::new();
        for socket in &mut sockets {
            let uid = InstanceUid::default();
            replies.push(throttled(&forwarding.on_message(socket, report(uid)).await));
        }
        assert_eq!(
            replies.iter().filter(|reply| reply.is_none()).count(),
            3,
            "the host's burst, across connections, uids and its renewal"
        );
        assert!(replies[3].is_some(), "the fourth found the bucket empty");
        let (tx, _rx) = mpsc::channel(64);
        let mut other = downstream(Transport::WebSocket, Some(tx), certificate());
        let reply = forwarding
            .on_message(&mut other, report(InstanceUid::default()))
            .await;
        assert!(throttled(&reply).is_none(), "another host");
    }

    /// An enrolling peer is counted by its address, an IPv6 one by its /64, whatever its bootstrap
    /// certificate is; its request past the limit is answered `Unavailable` before its CSR is read,
    /// and is not forwarded.
    /// Verifies: CLT-modes-and-gateway-bounds
    #[tokio::test]
    async fn an_enrolling_peer_is_counted_by_its_address_before_its_request_is_read() {
        let dir = tempfile::tempdir().expect("tempdir");
        let forwarding = limited(dir.path(), 1).await;
        let enrolling = |at: &str| {
            let presented = certificate();
            Downstream {
                enrolling: true,
                host: None,
                bucket: rate::Key::of(true, "", Some(at.parse().expect("addr"))),
                ..downstream(Transport::Http, None, presented)
            }
        };
        let mut first = enrolling("[2001:db8::1]:4000");
        let uid = InstanceUid::default();
        // Not an enrolment, so refused — but its token is taken first.
        let reply = forwarding.on_message(&mut first, report(uid)).await;
        assert!(matches!(reply, Reply::Refuse(StatusCode::FORBIDDEN, _)));

        let mut same_block = enrolling("[2001:db8::ffff:2]:4001");
        let request = enrolment(uid, proof_of(&same_block.certificate));
        let reply = forwarding.on_message(&mut same_block, request).await;
        assert_eq!(throttled(&reply), Some(uid.as_bytes().to_vec()));
        assert!(!forwarding.registry.routes(&uid), "not forwarded");

        let mut elsewhere = enrolling("192.0.2.7:4000");
        let reply = forwarding.on_message(&mut elsewhere, report(uid)).await;
        assert!(
            matches!(reply, Reply::Refuse(StatusCode::FORBIDDEN, _)),
            "another address has its own bucket"
        );
    }

    /// An upstream on one WebSocket that answers every report once and, to the first report of
    /// `flooded`, also sends messages of `size` bytes each, without waiting for the rest, until
    /// `enough` says so. Beside its address, what is notified once the last of them is queued to
    /// be sent.
    async fn flooding_upstream(
        flooded: InstanceUid,
        size: usize,
        enough: impl Fn() -> bool + Send + Sync + 'static,
    ) -> (std::net::SocketAddr, Arc<tokio::sync::Notify>) {
        use futures_util::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::Message;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        let done = Arc::new(tokio::sync::Notify::new());
        let flood_done = done.clone();
        let enough = Arc::new(enough);
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let flood_done = flood_done.clone();
                let enough = enough.clone();
                let Ok(socket) = tokio_tungstenite::accept_async(stream).await else {
                    continue;
                };
                let (mut sink, mut stream) = socket.split();
                let (tx, mut rx) = mpsc::channel::<ServerToAgent>(8);
                tokio::spawn(async move {
                    while let Some(message) = rx.recv().await {
                        let framed =
                            hivevm_opamp::frame::encode_within(&message, 64 << 20).expect("within");
                        if sink.send(Message::Binary(framed.into())).await.is_err() {
                            return;
                        }
                    }
                });
                tokio::spawn(async move {
                    let mut started = false;
                    while let Some(Ok(message)) = stream.next().await {
                        let Message::Binary(data) = message else {
                            continue;
                        };
                        let report: AgentToServer =
                            hivevm_opamp::frame::decode(&data, 64 << 20).expect("a report");
                        if InstanceUid::from_wire(&report.instance_uid) == Some(flooded) && !started
                        {
                            started = true;
                            let (tx, uid) = (tx.clone(), report.instance_uid.clone());
                            let (flood_done, enough) = (flood_done.clone(), enough.clone());
                            tokio::spawn(async move {
                                while !enough() {
                                    let message = ServerToAgent {
                                        instance_uid: uid.clone(),
                                        custom_message: Some(hivevm_opamp::proto::CustomMessage {
                                            capability: "test.flood".to_string(),
                                            r#type: "flood".to_string(),
                                            data: vec![0; size],
                                        }),
                                        ..Default::default()
                                    };
                                    if tx.send(message).await.is_err() {
                                        return;
                                    }
                                }
                                flood_done.notify_one();
                            });
                        }
                        if tx.send(reply_for_wire(report.instance_uid)).await.is_err() {
                            return;
                        }
                    }
                });
            }
        });
        (addr, done)
    }

    /// A reply naming the `instance_uid` a report carried.
    fn reply_for_wire(instance_uid: Vec<u8>) -> ServerToAgent {
        ServerToAgent {
            instance_uid,
            ..Default::default()
        }
    }

    /// The Gateway's endpoint for `forwarding` on plain TCP. Each peer names the host its
    /// certificate would in the `x-test-host` header, which stands for the certificate.
    async fn serving(forwarding: Forwarding) -> std::net::SocketAddr {
        let certificates: Arc<Mutex<std::collections::HashMap<String, Vec<u8>>>> = Arc::default();
        let app =
            hivevm_opamp_connect::server::router(Arc::new(forwarding), Settings::new(64 << 20))
                .layer(axum::middleware::from_fn(
                    move |mut request: axum::extract::Request, next: axum::middleware::Next| {
                        let certificates = certificates.clone();
                        async move {
                            let host = request
                                .headers()
                                .get("x-test-host")
                                .and_then(|value| value.to_str().ok())
                                .unwrap_or("none")
                                .to_string();
                            let certificate = certificates
                                .lock()
                                .expect("certificates")
                                .entry(host.clone())
                                .or_insert_with(|| certificate_naming(&host))
                                .clone();
                            request.extensions_mut().insert(PeerCertificate(Some(
                                rustls::pki_types::CertificateDer::from(certificate),
                            )));
                            next.run(request).await
                        }
                    },
                ));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        addr
    }

    type Peer = tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >;

    /// A downstream WebSocket peer of `host`, connected to the Gateway's endpoint at `gateway`.
    async fn websocket_peer(gateway: std::net::SocketAddr, host: &str) -> Peer {
        use tokio_tungstenite::tungstenite::client::IntoClientRequest;
        let mut request = format!("ws://{gateway}/v1/opamp")
            .into_client_request()
            .expect("request");
        request
            .headers_mut()
            .insert("x-test-host", host.parse().expect("header value"));
        tokio_tungstenite::connect_async(request)
            .await
            .expect("the Gateway admits the peer")
            .0
    }

    /// Sends `uid`'s report over `peer` and waits for a reply to it, passing over the flood, up to
    /// a bound only a lost reply reaches.
    async fn round_trip(peer: &mut Peer, uid: InstanceUid) -> bool {
        use futures_util::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::Message;
        let framed = hivevm_opamp::frame::encode_within(&report(uid), 64 << 20).expect("within");
        peer.send(Message::Binary(framed.into()))
            .await
            .expect("send");
        tokio::time::timeout(std::time::Duration::from_secs(30), async {
            while let Some(Ok(message)) = peer.next().await {
                let Message::Binary(data) = message else {
                    continue;
                };
                let reply: ServerToAgent =
                    hivevm_opamp::frame::decode(&data, 64 << 20).expect("a reply");
                if InstanceUid::from_wire(&reply.instance_uid) == Some(uid)
                    && reply.custom_message.is_none()
                {
                    return true;
                }
            }
            false
        })
        .await
        .unwrap_or(false)
    }

    /// Two Agents share the Gateway's one upstream connection. One downstream peer reads nothing
    /// while the Server floods it; the other keeps receiving its replies. The slow peer's queue
    /// fills: its connection ends, though it still reads nothing, and the refusal is counted
    /// under `slow_reader`. Reconnected, it is carried again.
    ///
    /// The flood ends at the cut, within milliseconds, and a round trip may take 30 s. So "keeps
    /// receiving" means eventually, not promptly: a Gateway that held the other Agents for
    /// seconds before it cut the slow peer would pass, and the quick peer's round trips may all
    /// land after the cut. What the flood sends past the cut is the few messages in flight.
    /// Verifies: CLT-modes-and-gateway-bounds, Q-2
    #[tokio::test]
    async fn a_slow_downstream_is_disconnected_and_the_others_keep_receiving() {
        let (slow_uid, quick_uid) = (InstanceUid::default(), InstanceUid::default());
        // The flood fills the slow peer's socket buffers and its queue of 64, whatever the kernel
        // buffers, and ends with the cut its full queue brings.
        let counted: Arc<std::sync::OnceLock<&'static GatewayCounts>> = Arc::default();
        let cut = counted.clone();
        let (upstream, flooded) = flooding_upstream(slow_uid, 64 << 10, move || {
            cut.get()
                .is_some_and(|counts| counts.refusals(Refusal::SlowReader) > 0)
        })
        .await;
        let dir = tempfile::tempdir().expect("tempdir");
        let forwarding =
            forwarding_keyed(dir.path(), upstream, "", "upstream_connections = 1\n").await;
        let counts = forwarding.counts;
        assert!(counted.set(counts).is_ok(), "set once");
        let gateway = serving(forwarding).await;
        let mut quick = websocket_peer(gateway, "edge-quick").await;
        assert!(round_trip(&mut quick, quick_uid).await);

        // Its one report starts the flood; from then on the slow peer reads nothing.
        let mut slow = websocket_peer(gateway, "edge-slow").await;
        assert!(round_trip(&mut slow, slow_uid).await);
        for _ in 0..5 {
            assert!(
                round_trip(&mut quick, quick_uid).await,
                "the other Agent hears back while the slow peer reads nothing"
            );
        }
        // The flood ends once the full queue has cut the slow peer.
        tokio::time::timeout(std::time::Duration::from_secs(30), flooded.notified())
            .await
            .expect("the slow peer's queue fills and is cut");
        let ended = tokio::time::timeout(std::time::Duration::from_secs(30), async {
            while counts.connections() > 1 {
                // timed: the poll's own pace while the slow peer's cut session ends.
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
        })
        .await;
        assert!(ended.is_ok(), "the slow peer's connection ends unread");
        assert_eq!(counts.refusals(Refusal::SlowReader), 1, "counted once");
        // What the flood sent past the cut goes nowhere: the reply queued behind it comes after it.
        assert!(
            round_trip(&mut quick, quick_uid).await,
            "the other Agent is still carried"
        );

        let mut again = websocket_peer(gateway, "edge-slow").await;
        assert!(
            round_trip(&mut again, slow_uid).await,
            "the reconnected peer is carried again"
        );
        drop(slow);
    }
}
