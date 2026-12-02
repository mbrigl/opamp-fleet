//! How the planes an instance opens are served (SEC-tls13-bounded-input-capped-waits §15). The listener, its TLS
//! and its bounds on connection setup are `opamp`'s (DEV-six-crates-tokio-axum-socket2); what is the Server's is that the
//! planes it opens share one handle and one idea of shutting down (SEC-tls13-bounded-input-capped-waits §17).

use std::net::{SocketAddr, TcpListener};
use std::sync::Arc;
use std::time::Duration;

use opamp::server::listen::{Handle, Listener, StalledWrite};
use rustls::pki_types::CertificateDer;
use rustls::ServerConfig;

use crate::fleet::AppState;

/// A plane on an already-bound listener, over TLS when `tls` is given, holding at most
/// `max_connections` at once (SEC-tls13-bounded-input-capped-waits). `handle` is shared by every plane the instance
/// opens, so one signal drains them all (SEC-tls13-bounded-input-capped-waits §17).
#[must_use]
pub fn plane(
    listener: TcpListener,
    tls: Option<Arc<ServerConfig>>,
    max_connections: usize,
    handle: Handle,
) -> Listener {
    let plane = Listener::new(listener, handle).with_max_connections(max_connections);
    match tls {
        Some(config) => plane.with_tls(config),
        None => plane,
    }
}

/// A plane an instance opens, by its own name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PlaneName {
    /// The Agent plane.
    Agent,
    /// The Operator plane.
    Operator,
}

impl PlaneName {
    /// `agent` or `operator`, as an entry of the audit record names the plane.
    pub(crate) fn audited(self) -> &'static str {
        match self {
            PlaneName::Agent => "agent",
            PlaneName::Operator => "operator",
        }
    }
}

/// What `plane` tells the Server of each connection its listener cut below the write floor: an
/// entry `write.stalled` in the audit record, naming the plane. It runs on the connection's task,
/// so it hands the entry over and waits for nothing (SEC-writes-held-to-pace-floor §5).
pub(crate) fn stalled_writes(
    state: Arc<AppState>,
    plane: PlaneName,
) -> impl Fn(Option<SocketAddr>, Option<&CertificateDer<'static>>, StalledWrite) + Send + Sync + 'static
{
    move |peer, certificate, write| {
        state.write_stalled(
            plane.audited(),
            peer.map(|peer| peer.ip()),
            certificate
                .and_then(|certificate| crate::ca::facts(certificate.as_ref()).ok())
                .as_ref(),
            write.as_str(),
        );
    }
}

/// Asks the planes the instance opens to stop: none takes a new connection, and the WebSocket sessions are closed
/// spread over `drain`, so their Agents come back to the other instances, or to this one once it is
/// started again, without arriving all at once
/// (SRV-instance-opens-chosen-planes §3).
/// What is still open shortly after the window is cut, and only then does the record
/// flush that follows shutdown (SRV-fleet-record-agents-hosts) run.
///
/// A free function rather than a call at the signal site, so the planes cannot end up with
/// different ideas of what shutting down means.
pub fn shut_down(handle: &Handle, drain: Duration) {
    handle.drain_spread(drain);
}
