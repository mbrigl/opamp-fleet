//! How a Server serves (SEC-tls13-transports-bounded §20 and §21): the planes it opens, gated by
//! the lease of an instance on stores it shares, the retry of restarts the store did not take, and
//! the instance id its log names.
//!
//! Where an instance holds a lease (SRV-instances-share-one-database §1 and §3), it reads the
//! lease's clock before each answer ([`Proof`]) and, once the lease is lost, cuts every connection
//! and closes the listeners it opened; once it holds a new one, it binds the same addresses again.
//! On the filesystem store there is one Server, no lease, and the planes are served until the
//! Server stops. The lease itself stands in `fleet-server-ha` (SRV-ha-server-own-crate §2).

use std::future::Future;
use std::net::{SocketAddr, TcpListener};
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use hivevm_transport::server::listen::{Handle, WriteCut};
use rustls::ServerConfig;
use tokio::sync::watch;
use tracing::{info, warn};

use crate::domain::lease::{Held, Proof};
use crate::fleet::{AppState, PlaneName};

/// How long an instance waits before it tries again to bind a listener after it could not.
const RETRY: Duration = Duration::from_secs(1);

/// What either plane answers while the lease is not held by its clock.
const NO_LEASE: &str = "this instance holds no lease it can prove; connect again";

/// `router`, answering `503` to every request while `proof` does not hold: a request that reaches
/// an instance after a suspend, before it has closed its listeners, is not served.
pub fn gated(router: Router, proof: Option<Proof>) -> Router {
    let Some(proof) = proof else {
        return router;
    };
    router.layer(axum::middleware::from_fn(
        move |request: axum::extract::Request, next: axum::middleware::Next| {
            let holds = proof.holds();
            async move {
                if holds {
                    next.run(request).await
                } else {
                    axum::response::IntoResponse::into_response((
                        axum::http::StatusCode::SERVICE_UNAVAILABLE,
                        NO_LEASE,
                    ))
                }
            }
        },
    ))
}

/// Every second, tries again the put-backs of restarts whose command was not sent and which the
/// store did not take, each at its own growing interval
/// ([`AppState::retry_restarts`](crate::fleet::AppState::retry_restarts)). On every store, since
/// a file can refuse a write too. Runs until the runtime ends.
pub fn retry_restarts(state: Arc<AppState>) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(RESTARTS_RETRIED_EVERY);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            let state = state.clone();
            if let Err(e) = tokio::task::spawn_blocking(move || state.retry_restarts()).await {
                warn!(error = %e, "could not try again to queue a restart");
            }
        }
    });
}

/// How often [`retry_restarts`] runs.
pub const RESTARTS_RETRIED_EVERY: Duration = Duration::from_secs(1);

/// One plane as the binary builds it (SEC-tls13-transports-bounded §20 and §21): what it
/// serves, the listener it was bound to, its TLS and how many connections it holds at most.
pub struct Plane {
    /// What it serves: on the Agent plane the OpAMP endpoint, the package downloads and the
    /// Gateways' revocation list; on the Operator plane the REST API, its docs, and the UI.
    pub router: Router,
    /// The listener it serves on, bound before any plane serves.
    pub listener: TcpListener,
    /// Its TLS: on the Agent plane with a client certificate required in the handshake.
    pub tls: Arc<ServerConfig>,
    /// The connections it holds at most.
    pub max_connections: usize,
    /// The new connections it takes a second, where it bounds them: the Agent plane does.
    pub max_new_connections_per_sec: Option<u32>,
}

/// The planes an instance opens, as the binary builds them: each one it opens, and none other
/// (SEC-tls13-transports-bounded §20,
/// SRV-instances-share-one-database §22).
pub struct Planes {
    /// The Agent plane, where the instance opens it.
    pub agent: Option<Plane>,
    /// The Operator plane, where the instance opens it.
    pub operator: Option<Plane>,
    /// The enrolment listener, where the instance opens the Agent plane and `[enrolment]
    /// token_listen` names its address (SEC-enrolment-bootstrap-or-token §9).
    pub enrolment: Option<Plane>,
    /// What a stop spreads the closing of the WebSocket sessions over.
    pub drain: Duration,
    /// The state whose audit record each plane tells of a connection it cut below the write
    /// floor, under the plane's own name (SEC-tls13-transports-bounded §31).
    pub state: Arc<AppState>,
    /// The pace window and floor every plane holds, where a test drives them short; the binary
    /// leaves it `None`, and the listener holds its own (SEC-tls13-transports-bounded §27).
    pub pace: Option<(Duration, u64)>,
}

/// A plane [`serve`] opens: what it serves, gated by the lease, and the address it binds again
/// after a lost lease.
struct Opened {
    name: PlaneName,
    router: Router,
    address: SocketAddr,
    tls: Arc<ServerConfig>,
    max_connections: usize,
    max_new_connections_per_sec: Option<u32>,
    pace: Option<(Duration, u64)>,
    stalled: WriteCut,
}

impl Opened {
    /// Serves this plane on `listener` until `handle` shuts it down.
    async fn serve(&self, listener: TcpListener, handle: Handle) -> Result<(), String> {
        let mut plane = crate::listeners::listen::plane(
            listener,
            Some(self.tls.clone()),
            self.max_connections,
            handle,
        );
        if let Some(rate) = self.max_new_connections_per_sec {
            plane = plane.with_max_new_connections_per_sec(rate);
        }
        if let Some((window, min_bytes)) = self.pace {
            plane = plane.with_pace(window, min_bytes);
        }
        let stalled = self.stalled.clone();
        plane
            .telling_stalled_writes(move |peer, certificate, write| {
                stalled(peer, certificate, write);
            })
            .serve(self.router.clone())
            .await
            .map_err(|e| format!("serving the {} plane: {e}", self.name.audited()))
    }
}

/// Serves the planes the instance opens until `stop` resolves, then drains them over
/// [`Planes::drain`]. Every listener it opens is bound before any serves, and they share one
/// handle, so one stop closes them all
/// (SEC-tls13-transports-bounded §20 and §23).
///
/// With a lease, the planes are open only while it is held: once it is lost, every connection is
/// cut and the listeners of the planes it opens are closed; once a new one is held, the same
/// addresses are bound again, and no other
/// (SRV-instances-share-one-database §1 and §3).
/// Each request on a plane it opens is answered `503` while `proof` does not hold ([`gated`]).
///
/// # Errors
/// Returns an error when a plane cannot be served.
pub async fn serve(
    planes: Planes,
    mut held: Option<Held>,
    proof: Option<Proof>,
    stop: impl Future<Output = ()> + Send + 'static,
) -> Result<(), String> {
    let drain = planes.drain;
    let mut opened = Vec::new();
    let mut bound = Vec::new();
    for (name, plane) in [
        (PlaneName::Agent, planes.agent),
        (PlaneName::Operator, planes.operator),
        (PlaneName::Enrolment, planes.enrolment),
    ] {
        let Some(plane) = plane else { continue };
        opened.push(Opened {
            name,
            router: gated(plane.router, proof.clone()),
            address: plane.listener.local_addr().map_err(|e| e.to_string())?,
            tls: plane.tls,
            max_connections: plane.max_connections,
            max_new_connections_per_sec: plane.max_new_connections_per_sec,
            pace: planes.pace,
            stalled: Arc::new(crate::listeners::listen::stalled_writes(
                planes.state.clone(),
                name,
            )),
        });
        bound.push(plane.listener);
    }
    debug_assert!(
        !opened.is_empty(),
        "the load checks refuse an instance that opens no plane"
    );
    let addresses: Vec<SocketAddr> = opened.iter().map(|plane| plane.address).collect();
    let (stopping, stopped) = watch::channel(false);
    tokio::spawn(async move {
        stop.await;
        stopping.send_replace(true);
    });
    let mut listeners = Some(bound);
    loop {
        if let Some(held) = held.as_mut() {
            let mut stopped = stopped.clone();
            loop {
                if *stopped.borrow() {
                    return Ok(());
                }
                if held.borrow().is_some() {
                    break;
                }
                tokio::select! {
                    changed = held.changed() => if changed.is_err() {
                        return Err(ended_for_good());
                    },
                    _ = stopped.changed() => {}
                }
            }
        }
        let bound = match listeners.take() {
            Some(bound) => bound,
            None => match bind_again(&addresses, stopped.clone()).await {
                Some(bound) => bound,
                None => return Ok(()),
            },
        };
        let handle = Handle::new();
        // The lease the planes are opened under: once it is not the one held, lost or followed by
        // another, every connection is cut, since none of them may outlive the lease it was
        // admitted under.
        let opened_under = held.as_ref().and_then(|held| held.borrow().clone());
        let watching = tokio::spawn({
            let (handle, mut held, mut stopped) = (handle.clone(), held.clone(), stopped.clone());
            async move {
                loop {
                    if *stopped.borrow() {
                        info!(drain = ?drain, "shutting down");
                        crate::listeners::listen::shut_down(&handle, drain);
                        return;
                    }
                    if held
                        .as_ref()
                        .is_some_and(|held| *held.borrow() != opened_under)
                    {
                        handle.shutdown();
                        return;
                    }
                    match held.as_mut() {
                        Some(held) => tokio::select! {
                            changed = held.changed() => if changed.is_err() {
                                handle.shutdown();
                                return;
                            },
                            _ = stopped.changed() => {}
                        },
                        None => {
                            let _ = stopped.changed().await;
                        }
                    }
                }
            }
        });
        let served = futures_util::future::join_all(
            opened
                .iter()
                .zip(bound)
                .map(|(plane, listener)| plane.serve(listener, handle.clone())),
        )
        .await;
        watching.abort();
        served.into_iter().collect::<Result<Vec<()>, String>>()?;
        if *stopped.borrow() {
            return Ok(());
        }
    }
}

/// Why the planes end for good: the instance holds no lease and will take none until it is started
/// again.
fn ended_for_good() -> String {
    "the instance lost its exclusive lock on the database and serves no more; start it again once \
     no other instance holds the database"
        .to_string()
}

/// Binds the addresses of the planes the instance opens again, trying once a second until every
/// one is bound; `None` once stopped.
async fn bind_again(
    addresses: &[SocketAddr],
    stopped: watch::Receiver<bool>,
) -> Option<Vec<TcpListener>> {
    loop {
        if *stopped.borrow() {
            return None;
        }
        match addresses
            .iter()
            .map(TcpListener::bind)
            .collect::<Result<Vec<_>, _>>()
        {
            Ok(bound) => return Some(bound),
            Err(e) => {
                warn!(error = %e, "could not bind the planes again; trying once a second");
                let mut stopped = stopped.clone();
                tokio::select! {
                    () = tokio::time::sleep(RETRY) => {}
                    _ = stopped.changed() => {}
                }
            }
        }
    }
}

/// The instance id the log names
/// (SRV-instances-share-one-database §1):
/// the one the instance makes at startup, once its store is known to be PostgreSQL and
/// before it takes its first lease under it; then the one of each new lease. Between a lost lease
/// and the next it names the lost one, so every line names an instance. A line logged before the
/// configuration is read cannot know the store and names none; on the filesystem store it is
/// never set, and the log is as it was.
///
/// It follows the lease through a task, so an ordinary line logged at the moment the lease changes
/// can still name the id before it; the lines of the lease's own take, loss, release and takeover
/// name their ids as fields of their own and are exact.
#[derive(Clone, Default)]
pub struct LoggedId(Arc<std::sync::RwLock<Option<String>>>);

impl LoggedId {
    /// The instance id the log names now.
    #[must_use]
    pub fn get(&self) -> Option<String> {
        self.0.read().ok().and_then(|id| id.clone())
    }

    /// Names `id` from now on: the instance id made at startup.
    pub fn name(&self, id: String) {
        if let Ok(mut held) = self.0.write() {
            *held = Some(id);
        }
    }

    /// Writes `instance_id=<id> ` into `writer` while an id is named, without copying it.
    fn write_prefix(&self, writer: &mut impl std::fmt::Write) -> std::fmt::Result {
        match self.0.read() {
            Ok(id) => match id.as_deref() {
                Some(id) => write!(writer, "instance_id={id} "),
                None => Ok(()),
            },
            Err(_) => Ok(()),
        }
    }

    /// Names the instance id of each lease `held` sends, from now on and at each change. While the
    /// lease is lost, and once it can be held no more, the last one stays named.
    pub fn follow(&self, mut held: Held) {
        if let Some(id) = held.borrow_and_update().clone() {
            self.name(id);
        }
        let logged = self.clone();
        tokio::spawn(async move {
            while held.changed().await.is_ok() {
                if let Some(id) = held.borrow_and_update().clone() {
                    logged.name(id);
                }
            }
        });
    }
}

/// A log format that begins each line with `instance_id=<id>` while [`LoggedId`] names one, and
/// is `inner` otherwise. A line that names an `instance_id` field of its own, as a lease's take,
/// loss and takeover do, is left as `inner` writes it, so it names each id once.
pub struct NamesInstance<F> {
    inner: F,
    id: LoggedId,
}

impl<F> NamesInstance<F> {
    /// `inner`, its lines naming the instance id `id` holds.
    pub fn new(inner: F, id: LoggedId) -> Self {
        NamesInstance { inner, id }
    }
}

impl<S, N, F> tracing_subscriber::fmt::FormatEvent<S, N> for NamesInstance<F>
where
    S: tracing::Subscriber + for<'a> tracing_subscriber::registry::LookupSpan<'a>,
    N: for<'w> tracing_subscriber::fmt::FormatFields<'w> + 'static,
    F: tracing_subscriber::fmt::FormatEvent<S, N>,
{
    fn format_event(
        &self,
        ctx: &tracing_subscriber::fmt::FmtContext<'_, S, N>,
        mut writer: tracing_subscriber::fmt::format::Writer<'_>,
        event: &tracing::Event<'_>,
    ) -> std::fmt::Result {
        if event.metadata().fields().field("instance_id").is_none() {
            self.id.write_prefix(&mut writer)?;
        }
        self.inner.format_event(ctx, writer, event)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use super::{gated, LoggedId, NamesInstance, Proof, NO_LEASE};
    use crate::test_support::Collected;

    /// A request is served while the lease is held by its clock, and answered `503` once the clock
    /// has jumped past its lapse, as after a suspend, though nothing else has noticed yet.
    /// Verifies: SRV-instances-share-one-database
    #[tokio::test]
    async fn a_request_is_answered_503_once_the_leases_clock_has_passed_its_lapse() {
        use std::sync::atomic::{AtomicU64, Ordering};
        hivevm_tls::install_ring_provider();
        let suspended = Arc::new(AtomicU64::new(0));
        let monotonic = crate::clock::Elapsed::monotonic();
        let clock = crate::clock::Elapsed::new({
            let suspended = suspended.clone();
            move || monotonic.now() + Duration::from_nanos(suspended.load(Ordering::SeqCst))
        });
        let lapse = Duration::from_secs(30);
        let proof = Proof::until(clock.clone(), clock.now() + lapse);
        let router = gated(
            axum::Router::new().route("/", axum::routing::get(|| async { "served" })),
            Some(proof),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let url = format!("http://{}/", listener.local_addr().expect("address"));
        tokio::spawn(async move { axum::serve(listener, router).await });
        let client = reqwest::Client::new();
        let get = || async {
            let response = tokio::time::timeout(Duration::from_secs(5), client.get(&url).send())
                .await
                .expect("an answer in time")
                .expect("answered");
            let status = response.status();
            (status, response.text().await.expect("body"))
        };
        assert_eq!(get().await, (reqwest::StatusCode::OK, "served".to_string()));
        suspended.store(
            u64::try_from((lapse + Duration::from_secs(1)).as_nanos()).expect("nanoseconds"),
            Ordering::SeqCst,
        );
        assert_eq!(
            get().await,
            (
                reqwest::StatusCode::SERVICE_UNAVAILABLE,
                NO_LEASE.to_string()
            )
        );
    }

    /// The Server's log format over `id`, writing into what it returns.
    fn log(id: &LoggedId) -> (Collected, impl tracing::Subscriber + Send + Sync) {
        let collected = Collected::default();
        let writer = collected.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .without_time()
            .with_writer(move || writer.clone())
            .event_format(NamesInstance::new(
                tracing_subscriber::fmt::format().without_time(),
                id.clone(),
            ))
            .finish();
        (collected, subscriber)
    }

    /// Each line names the instance id of the lease the instance holds, and none while it holds
    /// none; a line that names an instance id of its own names it once, as the lease's take and
    /// takeover do
    /// (SRV-instances-share-one-database §1).
    /// Verifies: SRV-instances-share-one-database
    #[test]
    fn each_line_names_the_instance_id_of_the_lease_held() {
        let id = LoggedId::default();
        let (collected, subscriber) = log(&id);
        tracing::subscriber::with_default(subscriber, || {
            tracing::info!("before the store is known");
            id.name("a1".to_string());
            tracing::info!(agents = 3, "serving");
            tracing::info!(instance_id = "b2", taken_over = "a1", "took over");
            tracing::warn!("between leases");
        });
        let lines = collected.lines();
        assert_eq!(lines.len(), 4, "{lines:?}");
        assert!(!lines[0].contains("instance_id"), "{}", lines[0]);
        assert!(lines[1].starts_with("instance_id=a1 "), "{}", lines[1]);
        assert!(lines[1].contains("serving agents=3"), "{}", lines[1]);
        assert_eq!(lines[2].matches("instance_id").count(), 1, "{}", lines[2]);
        assert!(
            lines[2].contains("instance_id=\"b2\" taken_over=\"a1\""),
            "{}",
            lines[2]
        );
        assert!(lines[3].starts_with("instance_id=a1 "), "{}", lines[3]);
    }

    /// The log follows the lease: the id it holds and each new one, and the last one while the
    /// lease is lost or can be held no more, so every line names an instance.
    /// Verifies: SRV-instances-share-one-database
    #[tokio::test]
    async fn the_logged_id_follows_the_lease() {
        let (held, watched) = tokio::sync::watch::channel(Some("a1".to_string()));
        let id = LoggedId::default();
        id.follow(watched);
        assert_eq!(id.get().as_deref(), Some("a1"));
        let settled = |want: &'static str| {
            let id = id.clone();
            async move {
                for _ in 0..200 {
                    if id.get().as_deref() == Some(want) {
                        return true;
                    }
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                false
            }
        };
        held.send_replace(None);
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(
            id.get().as_deref(),
            Some("a1"),
            "a lost lease names the lost id"
        );
        held.send_replace(Some("b2".to_string()));
        assert!(settled("b2").await, "a new lease names its id");
        drop(held);
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(
            id.get().as_deref(),
            Some("b2"),
            "a lease held no more names the last id"
        );
    }
}
