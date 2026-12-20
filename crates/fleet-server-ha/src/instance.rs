//! A Server instance on PostgreSQL
//! (SRV-peer-is-host-or-certificate §1–§3, §9 and §10):
//! the lease it holds while it serves, the planes it opens only while it
//! holds one, and the changes of other instances it takes up.
//!
//! An instance takes its lease before it opens a listener of the planes it opens, and renews it
//! while it serves (SRV-peer-is-host-or-certificate §1). It measures the lease from the moment it
//! sent the last renewal the database confirmed, on a clock that counts a suspend ([`Elapsed`]), so
//! it deems it lapsed no later than the database and every other instance do. It reads that clock
//! before each answer ([`Proof`]). Once it cannot prove one, it ends every session it carries and
//! closes the listeners it opens (clause 3); it never serves on a lease it cannot prove, because
//! it could not learn of a revocation. When the database answers again it takes a new lease under
//! a new instance id and binds the same addresses again. On the filesystem
//! store there is one Server, no lease, and the planes are served until the Server stops.

use crate::domain::lease::{Held, Proof};
use std::collections::{BTreeSet, HashSet};
use std::future::Future;
use std::net::{SocketAddr, TcpListener};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use hivevm_opamp::uid::InstanceUid;
use hivevm_transport::server::listen::{Handle, WriteCut};
use rustls::ServerConfig;
use tokio::sync::watch;
use tracing::{debug, error, info, warn};

use crate::clock::Elapsed;
use crate::config::{LeaseTimes, OpenPlanes};
use crate::domain::changed::Changed;
use crate::fleet::AppState;
use crate::fleet::PlaneName;
use crate::stores::postgres::Database;
use crate::stores::postgres::Terms;
use crate::stores::postgres::{Heard, Notice};

/// How long an instance waits before it tries again to take a lease, or to bind a listener, after
/// it could not.
const RETRY: Duration = Duration::from_secs(1);

/// How often the lease's clock is read while the instance waits: after a suspend, the longest it
/// takes the instance to close its listeners, besides the check before each answer.
const CHECKED_EVERY: Duration = Duration::from_millis(100);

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

/// The lease of a running instance, renewed in the background until it is released.
///
/// The renewal runs on a thread and a runtime of its own, so a Server whose own threads wait on a
/// database that does not answer still notices the deadline on time.
pub struct Lease {
    database: Arc<Database>,
    held: watch::Receiver<Option<String>>,
    /// The revocation list's version each renewal read, `None` before the first.
    list_versions: watch::Receiver<Option<u64>>,
    /// How many times a renewal, or a new lease, removed a lease that had lapsed.
    takeovers: watch::Receiver<u64>,
    proof: Proof,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
}

impl Lease {
    /// Takes a lease on `database` for `host` on `terms` and renews it every `times.renew` in the
    /// background, measured on [`Elapsed::monotonic`]; each new lease after a lost one is taken on
    /// the same terms.
    ///
    /// # Errors
    /// Returns an error when the first lease cannot be taken in time: the database does not
    /// answer, or this instance may not share the database with the instances on it.
    pub fn take(
        database: Arc<Database>,
        times: LeaseTimes,
        host: &str,
        terms: Terms,
    ) -> Result<Self, String> {
        let instance_id = crate::stores::postgres::new_instance_id()?;
        Self::take_as(
            database,
            times,
            host,
            instance_id,
            Elapsed::monotonic(),
            terms,
        )
    }

    /// [`take`](Self::take) under `instance_id`, the one the instance made at startup and its log
    /// names already, measured on `clock`.
    ///
    /// # Errors
    /// As [`take`](Self::take).
    pub fn take_as(
        database: Arc<Database>,
        times: LeaseTimes,
        host: &str,
        instance_id: String,
        clock: Elapsed,
        terms: Terms,
    ) -> Result<Self, String> {
        let taken = take_in_time(&database, &clock, times, host, instance_id, None, &terms)?;
        info!(instance_id = %taken.instance_id, "took a lease");
        let proof = Proof::until(clock.clone(), taken.sent.saturating_add(times.lapse));
        let proving = proof.clone();
        let (held, watched) = watch::channel(Some(taken.instance_id.clone()));
        let (versions, list_versions) = watch::channel(None);
        let (taking, takeovers) = watch::channel(0);
        let (stop, stopped) = tokio::sync::oneshot::channel();
        let renewing = database.clone();
        let host = host.to_string();
        std::thread::Builder::new()
            .name("lease".to_string())
            .spawn(move || {
                match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => runtime.block_on(async move {
                        let lease = Renewing {
                            database: renewing,
                            clock,
                            times,
                            host,
                            terms,
                            held,
                            proof: proving,
                            versions,
                            takeovers: taking,
                        };
                        tokio::select! {
                            () = renew(&lease, taken) => {}
                            _ = stopped => {}
                        }
                        lease.proof.lost();
                    }),
                    Err(e) => error!(error = %e, "cannot start the lease's runtime"),
                }
            })
            .map_err(|e| format!("cannot start the lease's thread: {e}"))?;
        Ok(Lease {
            database,
            held: watched,
            list_versions,
            takeovers,
            proof,
            stop: Some(stop),
        })
    }

    /// Whether the lease is held by its clock now, for each answer to check
    /// ([`Proof`]).
    #[must_use]
    pub fn proof(&self) -> Proof {
        self.proof.clone()
    }

    /// The lease as the planes see it. It ends, and the planes with it, once the instance can
    /// hold none until it is started again.
    #[must_use]
    pub fn held(&self) -> Held {
        self.held.clone()
    }

    /// The revocation list's version as each renewal reads it
    /// (SRV-peer-is-host-or-certificate §10),
    /// for [`follow`] to compare with the one the instance holds.
    #[must_use]
    pub fn list_versions(&self) -> watch::Receiver<Option<u64>> {
        self.list_versions.clone()
    }

    /// Changes each time this instance removes a lease that lapsed, its own lost one included,
    /// after it took its first: when the staging objects of that lease's uploads are deleted
    /// (SRV-state-stores-contract-pair §16).
    #[must_use]
    pub fn takeovers(&self) -> watch::Receiver<u64> {
        self.takeovers.clone()
    }

    /// Runs `cleanup` each time [`takeovers`](Self::takeovers) changes, off the async threads, as a
    /// cleanup's calls block: on the bucket, the deletion of the staging objects the removed
    /// leases left (SRV-state-stores-contract-pair §16). A cleanup that fails is logged; the next takeover, or the
    /// next start, tries again.
    pub fn on_each_takeover(
        &self,
        cleanup: impl Fn() -> Result<usize, String> + Clone + Send + 'static,
    ) {
        let mut takeovers = self.takeovers();
        tokio::spawn(async move {
            while takeovers.changed().await.is_ok() {
                let cleanup = cleanup.clone();
                let ran = tokio::task::spawn_blocking(cleanup)
                    .await
                    .unwrap_or_else(|e| Err(e.to_string()));
                if let Err(e) = ran {
                    warn!(error = %e, "could not delete the staging objects of a lapsed lease");
                }
            }
        });
    }

    /// Stops renewing and releases the lease, at an orderly shutdown.
    pub async fn release(mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        let Some(instance_id) = self.held.borrow().clone() else {
            return;
        };
        let database = self.database.clone();
        let id = instance_id.clone();
        match tokio::task::spawn_blocking(move || database.release_lease(&id)).await {
            Ok(Ok(())) => info!(instance_id = %instance_id, "released the lease"),
            Ok(Err(e)) => warn!(
                instance_id = %instance_id,
                error = %e,
                "could not release the lease; it lapses by itself"
            ),
            Err(e) => warn!(instance_id = %instance_id, error = %e, "could not release the lease"),
        }
    }
}

/// A lease taken under `instance_id` within its own lapse: one the database answered for later
/// than that is lapsed already, as far as this instance can tell, and is not served on. `own` is
/// the lease this instance lost, if it lost one: a take that removes it logs it as this instance's
/// own lapsed lease, and every other lease it removes as one of an instance that is gone. The
/// lease records `terms`.
pub(crate) fn take_in_time(
    database: &Database,
    clock: &Elapsed,
    times: LeaseTimes,
    host: &str,
    instance_id: String,
    own: Option<&str>,
    terms: &Terms,
) -> Result<Taken, String> {
    let sent = clock.now();
    let taken = database.take_lease_within(instance_id, host, times.lapse, times.lapse, terms)?;
    for removed in &taken.taken_over {
        if own == Some(removed.as_str()) {
            info!(
                instance_id = %taken.instance_id,
                lapsed = %removed,
                "removed this instance's own lapsed lease"
            );
        } else {
            info!(
                instance_id = %taken.instance_id,
                taken_over = %removed,
                "took over the lease of an instance that is gone"
            );
        }
    }
    if clock.now() >= sent.saturating_add(times.lapse) {
        return Err(format!(
            "the lease {} was answered for after it had lapsed",
            taken.instance_id
        ));
    }
    Ok(Taken {
        instance_id: taken.instance_id,
        sent,
        taken_over: taken.taken_over,
        served: taken.served,
    })
}

/// A lease taken: under which instance id, when its request was sent on the lease's clock, the
/// leases it took over, and the planes the live leases serve once it is taken.
pub(crate) struct Taken {
    pub(crate) instance_id: String,
    pub(crate) sent: Duration,
    pub(crate) taken_over: Vec<String>,
    pub(crate) served: OpenPlanes,
}

/// The planes no live lease served when the instance last read them, each warned of once until
/// a live lease serves it again (SRV-peer-is-host-or-certificate §26). Nothing is refused.
#[derive(Default)]
struct Unserved {
    agent: bool,
    operator: bool,
}

impl Unserved {
    /// Takes up the planes the live leases serve, as the lease of `instance_id` read them, and
    /// warns of each plane none serves that it has not warned of since a live lease served it.
    fn heard(&mut self, served: OpenPlanes, instance_id: &str) {
        for ((serves, plane), warned) in served
            .each()
            .into_iter()
            .zip([&mut self.agent, &mut self.operator])
        {
            if serves {
                *warned = false;
            } else if !*warned {
                *warned = true;
                warn!(
                    instance_id = %instance_id,
                    plane,
                    "no live lease serves {plane}: no instance on the database opens it"
                );
            }
        }
    }
}

/// What the lease thread renews with, and what it tells.
struct Renewing {
    database: Arc<Database>,
    clock: Elapsed,
    times: LeaseTimes,
    host: String,
    /// What each lease records, and where the lines its takes write go.
    terms: Terms,
    held: watch::Sender<Option<String>>,
    proof: Proof,
    versions: watch::Sender<Option<u64>>,
    takeovers: watch::Sender<u64>,
}

/// What a wait inside [`renew`] ended with.
enum Waited<T> {
    Done(T),
    Lapsed,
    LockLost,
}

/// Waits for `work` until `deadline` on the lease's clock, and not a moment past the exclusive
/// lock's loss. Both are read every [`CHECKED_EVERY`], since the runtime's timer may not count a
/// suspend: a wait a suspend ran past its deadline ends lapsed within that, whatever it waits for.
async fn until_deadline<T>(
    lease: &Renewing,
    deadline: Duration,
    work: impl std::future::Future<Output = T>,
) -> Waited<T> {
    let watching = async {
        loop {
            if lease.database.lock_lost() {
                return Waited::LockLost;
            }
            if lease.clock.now() >= deadline {
                return Waited::Lapsed;
            }
            tokio::time::sleep(CHECKED_EVERY).await;
        }
    };
    tokio::select! {
        biased;
        waited = watching => waited,
        done = work => Waited::Done(done),
    }
}

/// Sleeps until `at` on the lease's clock, as far as the runtime's timer can tell; a suspend that
/// the timer does not count is caught by [`until_deadline`] around it.
async fn sleep_until(clock: &Elapsed, at: Duration) {
    tokio::time::sleep(at.saturating_sub(clock.now())).await;
}

/// Renews the lease `taken` until it cannot prove it; then takes a new one under a new instance
/// id, and renews that. Ends, and with it what `held` sends, once the exclusive lock of an
/// instance that must be alone is lost, or once a new lease finds a schema that needs a newer
/// Server: such an instance takes it again only when it is started again
/// (SRV-peer-is-host-or-certificate §2).
async fn renew(lease: &Renewing, taken: Taken) {
    let Renewing {
        database,
        clock,
        times,
        host,
        terms,
        held,
        proof,
        versions,
        takeovers,
    } = lease;
    let times = *times;
    let (mut instance_id, mut sent) = (taken.instance_id, taken.sent);
    let mut unserved = Unserved::default();
    unserved.heard(taken.served, &instance_id);
    loop {
        // Held: renewed every `renew`, and lost the moment `lapse` has passed since the last
        // renewal the database confirmed was sent, on the lease's clock, a suspend included. Each
        // attempt is bounded by `renew`, so one connection that hangs costs one attempt, not the
        // lease.
        loop {
            let deadline = sent.saturating_add(times.lapse);
            proof.lapses_at(deadline);
            let next = sent.saturating_add(times.renew).min(deadline);
            let attempt = loop {
                match until_deadline(lease, deadline, sleep_until(clock, next)).await {
                    Waited::Done(()) => {}
                    Waited::Lapsed => break None,
                    Waited::LockLost => return lock_lost(lease, &instance_id),
                }
                let bound = times.renew.min(deadline.saturating_sub(clock.now()));
                let (db, id) = (database.clone(), instance_id.clone());
                let asked = clock.now();
                let renewing =
                    tokio::task::spawn_blocking(move || db.renew_lease(&id, times.lapse, bound));
                match until_deadline(lease, deadline, renewing).await {
                    Waited::Done(Ok(Ok(Some(renewal)))) => break Some((asked, renewal)),
                    Waited::Done(Ok(Ok(None))) | Waited::Lapsed => break None,
                    Waited::LockLost => return lock_lost(lease, &instance_id),
                    Waited::Done(Ok(Err(e))) => {
                        warn!(instance_id = %instance_id, error = %e, "could not renew the lease");
                    }
                    Waited::Done(Err(e)) => {
                        warn!(instance_id = %instance_id, error = %e, "could not renew the lease");
                    }
                }
                // Tried again a second later, until the lease lapses: the last confirmed renewal
                // still decides when that is.
                match until_deadline(lease, deadline, tokio::time::sleep(RETRY)).await {
                    Waited::Done(()) => {}
                    Waited::Lapsed => break None,
                    Waited::LockLost => return lock_lost(lease, &instance_id),
                }
            };
            match attempt {
                Some((asked, renewal)) => {
                    sent = asked;
                    proof.lapses_at(sent.saturating_add(times.lapse));
                    versions.send_replace(Some(renewal.list_version));
                    unserved.heard(renewal.served, &instance_id);
                    match take_over_lapsed(lease, &instance_id, sent).await {
                        Waited::LockLost => return lock_lost(lease, &instance_id),
                        Waited::Done(true) => takeovers.send_modify(|count| *count += 1),
                        Waited::Done(false) | Waited::Lapsed => {}
                    }
                }
                None => break,
            }
        }
        proof.lost();
        error!(
            instance_id = %instance_id,
            "lost the lease: ending every session and closing the listeners until a new lease is \
             held"
        );
        held.send_replace(None);
        // Lost: a new lease under a new instance id, once the database answers in time.
        loop {
            if database.lock_lost() {
                return lock_lost(lease, &instance_id);
            }
            let (db, host, lost, clock, terms) = (
                database.clone(),
                host.clone(),
                instance_id.clone(),
                clock.clone(),
                terms.clone(),
            );
            match tokio::task::spawn_blocking(move || {
                let fresh = crate::stores::postgres::new_instance_id()?;
                take_in_time(&db, &clock, times, &host, fresh, Some(&lost), &terms)
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()))
            {
                Ok(taken) => {
                    info!(
                        instance_id = %taken.instance_id,
                        lost = %instance_id,
                        "took a new lease"
                    );
                    instance_id = taken.instance_id;
                    sent = taken.sent;
                    unserved.heard(taken.served, &instance_id);
                    proof.lapses_at(sent.saturating_add(times.lapse));
                    held.send_replace(Some(instance_id.clone()));
                    if !taken.taken_over.is_empty() {
                        takeovers.send_modify(|count| *count += 1);
                    }
                    break;
                }
                // A schema migrated by a newer Server while this one held no lease, or a live
                // lease that names another audit key: it stops, as at a failed start
                // (SRV-peer-is-host-or-certificate §16,
                // and SEC-audit-records-chained §16).
                Err(e) if database.outdated().is_some() => {
                    error!(
                        lost = %instance_id,
                        error = %e,
                        "a new lease was refused while this instance held none: stopping"
                    );
                    return;
                }
                Err(e) => {
                    warn!(lost = %instance_id, error = %e, "could not take a new lease");
                    tokio::time::sleep(RETRY.max(times.renew / 10)).await;
                }
            }
        }
    }
}

/// Takes over the leases that lapsed, after a renewal sent at `sent`
/// (SRV-peer-is-host-or-certificate §18),
/// closing their audit chains; bounded by half a renewal interval, so a database that
/// does not answer delays the next renewal by no more than that, well inside the lease. Answers
/// whether it took over any.
async fn take_over_lapsed(lease: &Renewing, instance_id: &str, sent: Duration) -> Waited<bool> {
    let deadline = sent.saturating_add(lease.times.lapse);
    let bound = lease.times.renew / 2;
    let (db, id, terms) = (
        lease.database.clone(),
        instance_id.to_string(),
        lease.terms.clone(),
    );
    let taking = tokio::task::spawn_blocking(move || db.take_over_lapsed(&id, bound, &terms));
    match until_deadline(lease, deadline, taking).await {
        Waited::Done(Ok(Ok(taken_over))) => {
            for lapsed in &taken_over {
                info!(
                    instance_id = %instance_id,
                    taken_over = %lapsed,
                    "took over the lease of an instance that is gone"
                );
            }
            return Waited::Done(!taken_over.is_empty());
        }
        Waited::Done(Ok(Err(e))) => {
            warn!(instance_id = %instance_id, error = %e, "could not take over the lapsed leases");
        }
        Waited::Done(Err(e)) => {
            warn!(instance_id = %instance_id, error = %e, "could not take over the lapsed leases");
        }
        Waited::LockLost => return Waited::LockLost,
        Waited::Lapsed => {}
    }
    Waited::Done(false)
}

/// The end of an instance whose exclusive lock is gone: no lease from now on, and the planes end.
fn lock_lost(lease: &Renewing, instance_id: &str) {
    lease.proof.lost();
    error!(
        instance_id = %instance_id,
        "lost the exclusive lock: ending every session, closing the listeners, and serving no more \
         until the Server is started again"
    );
    lease.held.send_replace(None);
}

/// Takes up the changes other instances commit
/// (SRV-peer-is-host-or-certificate §9 and §10):
/// for each one announced, what its kind concerns is read again. A revocation, a
/// Host or a register entry has the ledger read again, and the sessions check themselves against it
/// (SEC-admission-bootstrap-ca-optional §32), and a binding of a Host that changed has the groups of that Host placed
/// again; a Client Agent first arrived over a Gateway's Host has the Gateway's groups placed again
/// (SRV-peer-is-host-or-certificate §8);
/// a floor has the floors read again; an enrolment request or the window has the window
/// and its queue read again, and the connections waiting on them answered; a Configuration, a
/// Deployment or a Package has its store read again
/// (clause 12); an Agent's assignment, labels, restart request or forgetting has its record read
/// again, its connection offered what it was released or sent the restart, its group placed again,
/// or the Agent dropped; an Agent taken by another instance has its holder read again, and is no
/// longer carried here where the row names this instance no more. Every time the listening connection is made, since what
/// was committed before it was not heard, and for a kind this instance does not know, everything is
/// read again, the Agents it holds caught up from one read of their records and one of their
/// holders. What this instance announced itself is never heard: it holds what it committed.
/// What is heard while a read runs is taken up by one read after it, and a read that fails is tried
/// again until one holds. With `renewals`, the ledger is read again at each lease renewal, so a
/// notification that was missed without the connection ending, and a notice that was to follow a
/// commit but was never sent, as when its instance ended between the two, are caught within one
/// renewal
/// (SRV-peer-is-host-or-certificate §9 and §10).
/// The revocation list's version the renewal read is compared with the one
/// held, and a version that moved is logged.
pub fn follow(
    database: &Database,
    state: Arc<AppState>,
    renewals: Option<watch::Receiver<Option<u64>>>,
) -> Following {
    let (heard, hearing) = Hearing::new();
    if let (Some(mut renewals), Some(revocations)) = (renewals, state.revocations().cloned()) {
        let heard = heard.clone();
        tokio::spawn(async move {
            while renewals.changed().await.is_ok() {
                let Some(stored) = *renewals.borrow_and_update() else {
                    continue;
                };
                if revocations.list_version().is_none_or(|held| held < stored) {
                    debug!(
                        stored,
                        "the revocation list's version moved without a notification heard"
                    );
                }
                // The ledger at every renewal: the Hosts and their bindings carry no version, and
                // their notice after a commit may never have been sent.
                heard.hear(&Heard::Notified(Notice::new(Changed::Revocation, "")));
            }
        });
    }
    database.listen(move |what| heard.hear(&what));
    let following = Following::default();
    let counted = following.clone();
    let read = move |due: Due| {
        if due.ledger {
            if let Some(revocations) = state.revocations() {
                revocations.reload_ledger()?;
            }
        }
        if due.floors {
            if let Some(floors) = state.floors() {
                floors.reload()?;
            }
        }
        if due.enrolment {
            if let Some(enrolment) = state.enrolment() {
                enrolment.reload()?;
            }
        }
        // The Configurations before the assignments, so an Agent released a revision another
        // instance saved is offered it from what this one holds.
        state.reload_catalogue(due.configurations, due.deployments, due.packages)?;
        take_up_held(&state, &due)?;
        // Counted once the whole read is done, so a read counted has taken up everything it was
        // due.
        if due.ledger {
            counted.ledger.fetch_add(1, Ordering::SeqCst);
        }
        counted.reads.fetch_add(1, Ordering::SeqCst);
        Ok(())
    };
    tokio::spawn(take_up(hearing, read, RELOAD_RETRY_FIRST, RELOAD_RETRY_MAX));
    following
}

/// Takes up what `due` names of the Agents `state` holds: a catch-up from one read where every
/// Agent is due of any kind, and otherwise the take-ups of the Agents named. Read once the ledger
/// is read again, so a group of a Host is placed under its bindings now.
fn take_up_held(state: &AppState, due: &Due) -> Result<(), String> {
    if due.catches_up() {
        state.catch_up()?;
        // A request another instance announced is that restart, even where a delivery cleared it
        // since: the catch-up drops only the put-backs whose record still queues one.
        if let Some(uids) = due.restarts.named() {
            state.drop_kept_restarts(uids);
        }
        return Ok(());
    }
    if let Some(uids) = due.agents.named() {
        state.take_up_agents(uids)?;
    }
    state.place_hosts_again(&due.hosts);
    if let Some(uids) = due.holders.named() {
        state.release_taken(uids)?;
    }
    if let Some(uids) = due.restarts.named() {
        state.take_up_restarts(uids)?;
    }
    Ok(())
}

/// [`take_up_held`] for what `heard` calls for as one read, as [`follow`] answers it: for a test
/// of a store [`follow`] does not run on.
#[cfg(test)]
pub(crate) fn take_up_held_for(state: &AppState, heard: &[Heard]) -> Result<(), String> {
    let due = heard
        .iter()
        .map(Due::of)
        .reduce(Due::and)
        .unwrap_or_default();
    take_up_held(state, &due)
}

/// Writes the presence of the Agents this instance carries every `interval`, in one batch under the
/// instance id of the lease it holds, and nothing while it holds none
/// (SRV-fleet-record-agents-hosts §4). A batch that fails is logged, and what
/// it held is written with the next one. A batch written later than its interval after it was
/// due is logged as a warning naming how late it was
/// (SRV-peer-is-host-or-certificate §5).
/// The batches run until they are stopped.
pub fn write_presence(state: Arc<AppState>, held: Held, interval: Duration) -> PresenceBatches {
    let (stop, mut stopped) = tokio::sync::oneshot::channel();
    let task = tokio::spawn(async move {
        let mut tick = tokio::time::interval(interval);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        // The first tick is at once, and nothing has reported yet.
        tick.tick().await;
        loop {
            // When this batch was due: a tick delayed by the batch before it keeps its deadline.
            let due = tokio::select! {
                due = tick.tick() => due,
                _ = &mut stopped => break,
            };
            let Some(holder) = held.borrow().clone() else {
                continue;
            };
            let state = state.clone();
            let written = tokio::task::spawn_blocking(move || state.write_presence(&holder)).await;
            let late = due.elapsed();
            if late > interval {
                warn!(
                    late_ms = u64::try_from(late.as_millis()).unwrap_or(u64::MAX),
                    interval_ms = u64::try_from(interval.as_millis()).unwrap_or(u64::MAX),
                    "a presence batch was written later than its interval after it was due"
                );
            }
            match written {
                Ok(Ok(written)) => debug!(agents = written, "wrote the presence of the agents"),
                Ok(Err(e)) => {
                    warn!(error = %e, "could not write the presence of the agents; the next batch writes it")
                }
                Err(e) => warn!(error = %e, "could not write the presence of the agents"),
            }
        }
    });
    PresenceBatches { stop, task }
}

/// Every `interval`, the lease renewal interval, tries again to take away the marks of the sweeps
/// of this instance that could not take them away when they were done: they refuse uploads of
/// their blobs on every instance until they are gone (SRV-state-stores-contract-pair §14). Runs until the runtime
/// ends.
pub fn retry_unmarks(state: Arc<AppState>, interval: Duration) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(interval);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            let state = state.clone();
            let retried = tokio::task::spawn_blocking(move || {
                if let Some(store) = state.packages() {
                    store.retry_unmarks();
                }
            })
            .await;
            if let Err(e) = retried {
                warn!(error = %e, "could not try again to take away the marks of a sweep");
            }
        }
    });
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

/// The presence batches [`write_presence`] runs.
pub struct PresenceBatches {
    stop: tokio::sync::oneshot::Sender<()>,
    task: tokio::task::JoinHandle<()>,
}

impl PresenceBatches {
    /// Stops the batches, and returns once the one being written, if any, is: the last batch at
    /// shutdown is then written after every other, and no older one commits after it.
    pub async fn stop(self) {
        let _ = self.stop.send(());
        if let Err(e) = self.task.await {
            warn!(error = %e, "the presence batches ended abnormally");
        }
    }
}

/// What [`follow`] has read again so far, for a test to tell what it took up.
#[derive(Clone, Default)]
pub struct Following {
    ledger: Arc<AtomicU64>,
    reads: Arc<AtomicU64>,
}

impl Following {
    /// How many reads again for what was heard have finished, whatever they read: for watching the
    /// take-up, as the tests do.
    #[must_use]
    pub fn reads(&self) -> u64 {
        self.reads.load(Ordering::SeqCst)
    }

    /// How many reads that read the ledger again for what was heard have finished, everything else
    /// they were due included.
    #[must_use]
    pub fn ledger_reads(&self) -> u64 {
        self.ledger.load(Ordering::SeqCst)
    }
}

/// The Agents whose records are read again.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Agents {
    Named(HashSet<InstanceUid>),
    All,
}

impl Agents {
    /// The Agents named, `None` where none is named or every one is.
    fn named(&self) -> Option<&HashSet<InstanceUid>> {
        match self {
            Agents::Named(uids) if !uids.is_empty() => Some(uids),
            _ => None,
        }
    }

    /// The Agent a notification names, every Agent where it names none that reads.
    fn of(id: &str) -> Agents {
        match InstanceUid::parse(id) {
            Some(uid) => Agents::Named(HashSet::from([uid])),
            None => Agents::All,
        }
    }

    fn and(self, other: Agents) -> Agents {
        match (self, other) {
            (Agents::Named(mut uids), Agents::Named(more)) => {
                uids.extend(more);
                Agents::Named(uids)
            }
            _ => Agents::All,
        }
    }
}

impl Default for Agents {
    fn default() -> Self {
        Agents::Named(HashSet::new())
    }
}

/// What is read again for what was heard.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Due {
    ledger: bool,
    floors: bool,
    enrolment: bool,
    configurations: bool,
    deployments: bool,
    packages: bool,
    agents: Agents,
    /// The Agents whose holder is read again, as another instance took them.
    holders: Agents,
    /// The Agents another instance requested a restart of: a put-back kept here is that restart
    /// now.
    restarts: Agents,
    /// The Hosts whose groups are placed again: a binding of the Host changed, or a Client Agent
    /// first arrived over it as a Gateway's. Every group is placed again where any of `agents`,
    /// `holders` and `restarts` is [`Agents::All`] ([`Due::catches_up`]).
    hosts: BTreeSet<String>,
}

impl Due {
    /// Everything: what a missed notification, or one of a kind not known, calls for.
    const EVERYTHING: Due = Due {
        ledger: true,
        floors: true,
        enrolment: true,
        configurations: true,
        deployments: true,
        packages: true,
        agents: Agents::All,
        holders: Agents::All,
        restarts: Agents::All,
        hosts: BTreeSet::new(),
    };

    /// Whether every Agent is due, of any of the kinds an Agent's state is read again for: the
    /// instance then catches up from one read of what it holds
    /// ([`AppState::catch_up`](crate::fleet::AppState::catch_up)), which places every group too.
    fn catches_up(&self) -> bool {
        [&self.agents, &self.holders, &self.restarts]
            .into_iter()
            .any(|agents| *agents == Agents::All)
    }

    /// What `what` calls for: every kind of change is mapped here, and only here.
    fn of(what: &Heard) -> Due {
        let Heard::Notified(notice) = what else {
            return Due::EVERYTHING;
        };
        match notice.change {
            // A notice of a binding names the Host whose binding changed. One that names none, of
            // a Host row written or forgotten, places no group again.
            Changed::Host => Due {
                ledger: true,
                hosts: Self::host(&notice.id),
                ..Due::default()
            },
            Changed::Revocation | Changed::Certificate => Due {
                ledger: true,
                ..Due::default()
            },
            Changed::Arrived => Due {
                hosts: Self::host(&notice.id),
                ..Due::default()
            },
            Changed::Floor => Due {
                floors: true,
                ..Due::default()
            },
            Changed::Enrolment | Changed::Window => Due {
                enrolment: true,
                ..Due::default()
            },
            Changed::Configuration => Due {
                configurations: true,
                ..Due::default()
            },
            Changed::Deployment => Due {
                deployments: true,
                ..Due::default()
            },
            Changed::Package => Due {
                packages: true,
                ..Due::default()
            },
            Changed::Restart => Due {
                agents: Agents::of(&notice.id),
                restarts: Agents::of(&notice.id),
                ..Due::default()
            },
            Changed::Assignment | Changed::Labels | Changed::Forgotten => Due {
                agents: Agents::of(&notice.id),
                ..Due::default()
            },
            Changed::Taken => Due {
                holders: Agents::of(&notice.id),
                ..Due::default()
            },
        }
    }

    /// The Host a notice names, as a set of none where it names none.
    fn host(id: &str) -> BTreeSet<String> {
        std::iter::once(id)
            .filter(|id| !id.is_empty())
            .map(str::to_string)
            .collect()
    }

    fn and(mut self, other: Due) -> Due {
        self.hosts.extend(other.hosts);
        Due {
            ledger: self.ledger || other.ledger,
            floors: self.floors || other.floors,
            enrolment: self.enrolment || other.enrolment,
            configurations: self.configurations || other.configurations,
            deployments: self.deployments || other.deployments,
            packages: self.packages || other.packages,
            agents: self.agents.and(other.agents),
            holders: self.holders.and(other.holders),
            restarts: self.restarts.and(other.restarts),
            hosts: self.hosts,
        }
    }
}

/// What is heard and not yet read, folded into one [`Due`] as each notice is heard: what waits
/// for a read is then bounded by the fleet, however many notices arrive while a read runs (Q-2).
#[derive(Default)]
struct Unread {
    pending: std::sync::Mutex<Pending>,
    /// Wakes the one reader, once something is heard or nothing more can be.
    wake: tokio::sync::Notify,
}

#[derive(Default)]
struct Pending {
    /// Everything heard since the reader last took it, `None` where nothing was.
    due: Option<Due>,
    /// How many [`Hears`] are left: once none is, nothing more can be heard.
    hearers: usize,
}

impl Unread {
    /// What is pending, after a panic under the lock too: the fold under it cannot panic.
    fn pending(&self) -> std::sync::MutexGuard<'_, Pending> {
        self.pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// One end that hears for [`take_up`]: each notice heard is folded at once into what the next
/// read is due.
struct Hears(Arc<Unread>);

impl Hears {
    fn hear(&self, what: &Heard) {
        let due = Due::of(what);
        {
            let mut pending = self.0.pending();
            pending.due = Some(match pending.due.take() {
                Some(held) => held.and(due),
                None => due,
            });
        }
        self.0.wake.notify_one();
    }

    /// What waits for the next read, left where it is: for a test of what is held.
    #[cfg(test)]
    fn held(&self) -> Option<Due> {
        self.0.pending().due.clone()
    }
}

impl Clone for Hears {
    fn clone(&self) -> Self {
        self.0.pending().hearers += 1;
        Hears(self.0.clone())
    }
}

impl Drop for Hears {
    fn drop(&mut self) {
        self.0.pending().hearers -= 1;
        self.0.wake.notify_one();
    }
}

/// The end [`take_up`] reads what is heard from.
struct Hearing(Arc<Unread>);

impl Hearing {
    fn new() -> (Hears, Hearing) {
        let unread = Arc::new(Unread::default());
        unread.pending().hearers = 1;
        (Hears(unread.clone()), Hearing(unread))
    }

    /// Everything heard since it was last taken, `None` where nothing was.
    fn take(&self) -> Option<Due> {
        self.0.pending().due.take()
    }

    /// Waits for what is heard, and takes everything heard by then; `None` once nothing is left
    /// and nothing more can be heard.
    async fn next(&self) -> Option<Due> {
        loop {
            {
                let mut pending = self.0.pending();
                if let Some(due) = pending.due.take() {
                    return Some(due);
                }
                if pending.hearers == 0 {
                    return None;
                }
            }
            // A wake sent since the check is kept for this wait, as there is one reader.
            self.0.wake.notified().await;
        }
    }
}

/// What a closed channel held, heard as [`follow`] hears it: for the tests that hand
/// [`take_up`] a channel whose senders are all dropped.
#[cfg(test)]
impl From<tokio::sync::mpsc::UnboundedReceiver<Heard>> for Hearing {
    fn from(mut channel: tokio::sync::mpsc::UnboundedReceiver<Heard>) -> Self {
        let (hears, hearing) = Hearing::new();
        loop {
            match channel.try_recv() {
                Ok(what) => hears.hear(&what),
                Err(tokio::sync::mpsc::error::TryRecvError::Empty) => {
                    panic!("hand take_up a closed channel: a sender is still held")
                }
                Err(tokio::sync::mpsc::error::TryRecvError::Disconnected) => break,
            }
        }
        hearing
    }
}

/// Answers what is heard with `read`, until nothing more can be heard: everything heard by the
/// time a read starts is answered by that one read, and a read that fails is tried again after
/// `first`, each wait doubled up to `longest`, together with what was heard meanwhile.
async fn take_up<R>(hearing: impl Into<Hearing>, read: R, first: Duration, longest: Duration)
where
    R: Fn(Due) -> Result<(), String> + Clone + Send + 'static,
{
    let hearing = hearing.into();
    // Everything heard by now is answered by the one read.
    while let Some(mut due) = hearing.next().await {
        let mut wait = first;
        loop {
            let (read, reading) = (read.clone(), due.clone());
            let done = tokio::task::spawn_blocking(move || read(reading))
                .await
                .unwrap_or_else(|e| Err(e.to_string()));
            let Err(e) = done else { break };
            warn!(error = %e, "could not read again what other instances committed");
            tokio::time::sleep(wait).await;
            wait = (wait * 2).min(longest);
            // What was heard while waiting is answered by the read tried again.
            if let Some(more) = hearing.take() {
                due = due.and(more);
            }
        }
    }
}

/// The first wait before a failed read is tried again; each next one doubles.
const RELOAD_RETRY_FIRST: Duration = Duration::from_millis(250);

/// The longest wait before a failed read is tried again.
const RELOAD_RETRY_MAX: Duration = Duration::from_secs(10);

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
/// SRV-peer-is-host-or-certificate §22).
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
/// (SRV-peer-is-host-or-certificate §1 and §3).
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
/// (SRV-peer-is-host-or-certificate §1):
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
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use std::collections::{BTreeSet, HashSet};

    use hivevm_opamp::uid::InstanceUid;

    use super::{
        gated, take_up, Agents, Due, Heard, Hearing, LoggedId, NamesInstance, Proof, NO_LEASE,
    };
    use crate::domain::changed::Changed;
    use crate::stores::postgres::Notice;

    /// A request is served while the lease is held by its clock, and answered `503` once the clock
    /// has jumped past its lapse, as after a suspend, though nothing else has noticed yet.
    /// Verifies: SRV-peer-is-host-or-certificate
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

    /// A filesystem store whose presence batch waits at a gate: it says when one has begun, and
    /// ends it once the gate opens.
    struct Gated {
        inner: crate::stores::fs::FsAgentStore,
        begun: tokio::sync::mpsc::UnboundedSender<()>,
        gate: Mutex<std::sync::mpsc::Receiver<()>>,
    }

    impl crate::domain::agent_store::AgentStore for Gated {
        fn load(
            &self,
        ) -> Result<
            std::collections::HashMap<InstanceUid, crate::domain::agent_store::PersistedAgent>,
            String,
        > {
            self.inner.load()
        }
        fn put(
            &self,
            uid: &InstanceUid,
            record: &crate::domain::agent_store::PersistedAgent,
        ) -> Result<(), String> {
            self.inner.put(uid, record)
        }
        fn set_labels(
            &self,
            uid: &InstanceUid,
            labels: &std::collections::BTreeMap<String, String>,
        ) -> Result<bool, String> {
            self.inner.set_labels(uid, labels)
        }
        fn set_restart_pending(
            &self,
            uid: &InstanceUid,
            pending: bool,
        ) -> Result<Option<bool>, String> {
            self.inner.set_restart_pending(uid, pending)
        }
        fn remove(&self, uid: &InstanceUid) -> Result<(), String> {
            self.inner.remove(uid)
        }
        fn write_presence(
            &self,
            _holder: &str,
            _presence: &[(
                InstanceUid,
                crate::domain::agent_store::Presence,
                Option<u64>,
            )],
        ) -> Result<std::collections::HashMap<InstanceUid, u64>, String> {
            let _ = self.begun.send(());
            self.gate
                .lock()
                .expect("gate lock")
                .recv()
                .map_err(|e| e.to_string())?;
            Ok(std::collections::HashMap::new())
        }
        fn release(
            &self,
            revisions: &[crate::domain::configs::Pinned],
            agents: &[(InstanceUid, crate::domain::agent_store::PersistedAgent)],
        ) -> Result<Vec<InstanceUid>, String> {
            self.inner.release(revisions, agents)
        }
        fn pinning(&self, pin: crate::domain::agent_store::Pin<'_>) -> usize {
            self.inner.pinning(pin)
        }
        fn referenced_revisions(&self, name: &str) -> std::collections::BTreeSet<String> {
            self.inner.referenced_revisions(name)
        }
    }

    /// Stopping the presence batches waits for the one being written, so the last batch at
    /// shutdown commits after it, never before.
    /// Verifies: SRV-fleet-record-agents-hosts
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn stopping_the_presence_batches_waits_for_the_one_being_written() {
        use std::future::Future as _;
        let dir = tempfile::tempdir().expect("tempdir");
        let (begun, mut begins) = tokio::sync::mpsc::unbounded_channel();
        let (open, gate) = std::sync::mpsc::channel();
        let state = Arc::new(
            crate::fleet::AppState::with_stores(
                Box::new(Gated {
                    inner: crate::stores::fs::FsAgentStore::open(dir.path()).expect("agents"),
                    begun,
                    gate: Mutex::new(gate),
                }),
                Box::new(crate::stores::fs::FsConfigBackend::open(dir.path()).expect("configs")),
                Box::new(crate::clock::SystemClock),
            )
            .expect("state"),
        );
        state.process(
            hivevm_opamp::proto::AgentToServer {
                instance_uid: InstanceUid::default().as_bytes().to_vec(),
                sequence_num: 1,
                ..Default::default()
            },
            crate::domain::agent_store::Transport::WebSocket,
            Some(1),
        );
        let (_lease, held) = tokio::sync::watch::channel(Some("holder".to_string()));
        let batches = super::write_presence(state, held, Duration::from_millis(10));
        begins.recv().await.expect("a batch begins");

        let mut stopping = Box::pin(batches.stop());
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(
            stopping.as_mut().poll(&mut cx).is_pending(),
            "stopped while a batch is being written"
        );
        open.send(()).expect("open the gate");
        tokio::time::timeout(Duration::from_secs(5), stopping)
            .await
            .expect("stopped once the batch is written");
    }

    /// A state whose presence batches go through a [`Gated`] store, holding one Agent to write.
    fn gated_state(
        dir: &std::path::Path,
    ) -> (
        Arc<crate::fleet::AppState>,
        tokio::sync::mpsc::UnboundedReceiver<()>,
        std::sync::mpsc::Sender<()>,
    ) {
        let (begun, begins) = tokio::sync::mpsc::unbounded_channel();
        let (open, gate) = std::sync::mpsc::channel();
        let state = Arc::new(
            crate::fleet::AppState::with_stores(
                Box::new(Gated {
                    inner: crate::stores::fs::FsAgentStore::open(dir).expect("agents"),
                    begun,
                    gate: Mutex::new(gate),
                }),
                Box::new(crate::stores::fs::FsConfigBackend::open(dir).expect("configs")),
                Box::new(crate::clock::SystemClock),
            )
            .expect("state"),
        );
        state.process(
            hivevm_opamp::proto::AgentToServer {
                instance_uid: InstanceUid::default().as_bytes().to_vec(),
                sequence_num: 1,
                ..Default::default()
            },
            crate::domain::agent_store::Transport::WebSocket,
            Some(1),
        );
        (state, begins, open)
    }

    /// The lines a plain log writes while `run` runs on this thread.
    async fn logged_while<F: std::future::Future<Output = ()>>(run: F) -> Vec<String> {
        let collected = Collected::default();
        let writer = collected.clone();
        let _guard = tracing::subscriber::set_default(
            tracing_subscriber::fmt()
                .with_writer(move || writer.clone())
                .with_ansi(false)
                .finish(),
        );
        run.await;
        collected.lines()
    }

    /// A presence batch written later than its interval after it was due is logged as a warning
    /// naming how late it was.
    /// Verifies: SRV-peer-is-host-or-certificate
    #[tokio::test]
    async fn a_presence_batch_written_late_is_logged_with_how_late() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (state, mut begins, open) = gated_state(dir.path());
        let lines = logged_while(async move {
            let (_lease, held) = tokio::sync::watch::channel(Some("holder".to_string()));
            let batches = super::write_presence(state, held, Duration::from_millis(50));
            tokio::time::timeout(Duration::from_secs(5), begins.recv())
                .await
                .expect("a batch begins in time")
                .expect("a batch begins");
            // The database takes four intervals to write it.
            tokio::time::sleep(Duration::from_millis(200)).await;
            open.send(()).expect("open the gate");
            // Stopping waits for the batch, and its lateness is logged as it ends.
            tokio::time::timeout(Duration::from_secs(5), batches.stop())
                .await
                .expect("stopped in time");
        })
        .await;
        let late = lines
            .iter()
            .find(|line| line.contains("later than its interval after it was due"))
            .unwrap_or_else(|| panic!("no late batch logged: {lines:?}"));
        assert!(late.contains("WARN"), "{late}");
        let late_ms: u64 = late
            .split("late_ms=")
            .nth(1)
            .and_then(|rest| rest.split_whitespace().next())
            .and_then(|value| value.parse().ok())
            .unwrap_or_else(|| panic!("no late_ms in {late}"));
        assert!(late_ms >= 200, "{late}");
    }

    /// A presence batch written within its interval logs no lateness.
    /// Verifies: SRV-peer-is-host-or-certificate
    #[tokio::test]
    async fn a_presence_batch_written_in_time_logs_no_lateness() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (state, mut begins, open) = gated_state(dir.path());
        let lines = logged_while(async move {
            let (_lease, held) = tokio::sync::watch::channel(Some("holder".to_string()));
            let batches = super::write_presence(state, held, Duration::from_millis(500));
            tokio::time::timeout(Duration::from_secs(5), begins.recv())
                .await
                .expect("a batch begins in time")
                .expect("a batch begins");
            open.send(()).expect("open the gate");
            tokio::time::timeout(Duration::from_secs(5), batches.stop())
                .await
                .expect("stopped in time");
        })
        .await;
        assert!(
            !lines
                .iter()
                .any(|line| line.contains("later than its interval")),
            "{lines:?}"
        );
    }

    /// While no live lease serves a plane, the instance warns of it once, naming it; it warns
    /// again only after a live lease served it in between.
    /// Verifies: SRV-peer-is-host-or-certificate
    #[tokio::test]
    async fn a_plane_no_live_lease_serves_is_warned_of_once_until_one_serves_it() {
        use crate::config::OpenPlanes;
        let agent = OpenPlanes {
            agent: true,
            operator: false,
        };
        let warned = |lines: &[String]| {
            lines
                .iter()
                .filter(|line| line.contains("no live lease serves"))
                .cloned()
                .collect::<Vec<_>>()
        };
        let mut unserved = super::Unserved::default();
        let first = logged_while(async {
            unserved.heard(agent, "a");
            unserved.heard(agent, "a");
        })
        .await;
        let first = warned(&first);
        assert_eq!(first.len(), 1, "{first:?}");
        assert!(
            first[0].contains("the Operator plane") && !first[0].contains("the Agent plane"),
            "{first:?}"
        );
        let served = logged_while(async {
            unserved.heard(OpenPlanes::BOTH, "a");
            unserved.heard(OpenPlanes::BOTH, "a");
        })
        .await;
        assert_eq!(warned(&served), Vec::<String>::new());
        let again = logged_while(async {
            unserved.heard(agent, "a");
        })
        .await;
        assert_eq!(warned(&again).len(), 1, "{again:?}");
    }

    /// What the log writes, collected.
    #[derive(Clone, Default)]
    struct Collected(Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for Collected {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().expect("log").extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Collected {
        fn lines(&self) -> Vec<String> {
            String::from_utf8(self.0.lock().expect("log").clone())
                .expect("utf-8")
                .lines()
                .map(str::to_string)
                .collect()
        }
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
    /// (SRV-peer-is-host-or-certificate §1).
    /// Verifies: SRV-peer-is-host-or-certificate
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
    /// Verifies: SRV-peer-is-host-or-certificate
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

    /// What each read was due, in the order of the reads.
    type Reads = Arc<Mutex<Vec<Due>>>;

    /// A reader that fails its first `failing` reads and records what each read was due.
    fn reader(failing: usize) -> (Reads, impl Fn(Due) -> Result<(), String> + Clone) {
        let reads = Arc::new(Mutex::new(Vec::new()));
        let recorded = reads.clone();
        let read = move |due| {
            let mut reads = recorded.lock().expect("reads");
            reads.push(due);
            if reads.len() <= failing {
                Err("the database is away".to_string())
            } else {
                Ok(())
            }
        };
        (reads, read)
    }

    /// What `heard` comes to, read by a reader that never fails.
    async fn reads_for(heard: Vec<Heard>) -> Vec<Due> {
        let (sender, hearing) = tokio::sync::mpsc::unbounded_channel();
        for what in heard {
            sender.send(what).expect("send");
        }
        drop(sender);
        let (reads, read) = reader(0);
        take_up(
            hearing,
            read,
            Duration::from_millis(1),
            Duration::from_millis(4),
        )
        .await;
        let reads = reads.lock().expect("reads").clone();
        reads
    }

    fn notified(change: Changed) -> Heard {
        Heard::Notified(Notice::new(change, "id"))
    }

    /// What is heard before a read starts is answered by one read, and each kind has what it
    /// concerns read again and nothing else
    /// (SRV-peer-is-host-or-certificate §9 and §19).
    /// Verifies: SRV-peer-is-host-or-certificate
    #[tokio::test]
    async fn what_is_heard_at_once_is_answered_by_one_read_of_what_it_concerns() {
        assert_eq!(
            reads_for(vec![
                notified(Changed::Host),
                notified(Changed::Certificate),
                notified(Changed::Revocation)
            ])
            .await,
            vec![Due {
                ledger: true,
                hosts: BTreeSet::from(["id".to_string()]),
                ..Due::default()
            }],
            "a binding of a Host has the ledger read again and the Host's groups placed again"
        );
        assert_eq!(
            reads_for(vec![
                Heard::Notified(Notice::new(Changed::Host, "")),
                Heard::Notified(Notice::new(Changed::Arrived, "g1")),
                Heard::Notified(Notice::new(Changed::Arrived, "g2")),
            ])
            .await,
            vec![Due {
                ledger: true,
                hosts: BTreeSet::from(["g1".to_string(), "g2".to_string()]),
                ..Due::default()
            }],
            "a Host that names none places no group, and an arrival over a Gateway's Host places \
             the Gateway's groups again and reads no ledger"
        );
        assert_eq!(
            reads_for(vec![notified(Changed::Floor)]).await,
            vec![Due {
                floors: true,
                ..Due::default()
            }],
            "a floor calls for no read of the ledger"
        );
        assert_eq!(
            reads_for(vec![
                notified(Changed::Enrolment),
                notified(Changed::Window)
            ])
            .await,
            vec![Due {
                enrolment: true,
                ..Due::default()
            }]
        );
        let (one, two) = (InstanceUid([1; 16]), InstanceUid([2; 16]));
        assert_eq!(
            reads_for(vec![
                Heard::Notified(Notice::new(Changed::Configuration, "collector")),
                Heard::Notified(Notice::new(Changed::Assignment, &one.to_string())),
                Heard::Notified(Notice::new(Changed::Assignment, &two.to_string())),
                Heard::Notified(Notice::new(Changed::Deployment, "stable")),
            ])
            .await,
            vec![Due {
                configurations: true,
                deployments: true,
                agents: Agents::Named(HashSet::from([one, two])),
                ..Due::default()
            }],
            "an assignment has the record of the Agent it names read again"
        );
        assert_eq!(
            reads_for(vec![
                Heard::Notified(Notice::new(Changed::Assignment, &one.to_string())),
                Heard::Notified(Notice::new(Changed::Assignment, "not an instance_uid")),
            ])
            .await,
            vec![Due {
                agents: Agents::All,
                ..Due::default()
            }],
            "an assignment that names no Agent has every record read again"
        );
        assert_eq!(
            reads_for(vec![
                Heard::Notified(Notice::new(Changed::Taken, &one.to_string())),
                Heard::Notified(Notice::new(Changed::Labels, &two.to_string())),
            ])
            .await,
            vec![Due {
                agents: Agents::Named(HashSet::from([two])),
                holders: Agents::Named(HashSet::from([one])),
                ..Due::default()
            }],
            "a take has the holder of the Agent it names read again, and nothing else"
        );
        assert_eq!(
            reads_for(vec![
                Heard::Notified(Notice::new(Changed::Restart, &one.to_string())),
                Heard::Notified(Notice::new(Changed::Labels, &two.to_string())),
            ])
            .await,
            vec![Due {
                agents: Agents::Named(HashSet::from([one, two])),
                restarts: Agents::Named(HashSet::from([one])),
                ..Due::default()
            }],
            "a restart has the record read again, and a put-back kept of it dropped"
        );
        assert_eq!(
            reads_for(vec![
                notified(Changed::Floor),
                notified(Changed::Revocation)
            ])
            .await,
            vec![Due {
                ledger: true,
                floors: true,
                ..Due::default()
            }]
        );
    }

    /// A listening connection made again, and a notification of a kind the instance does not
    /// know, have everything read again
    /// (SRV-peer-is-host-or-certificate §10).
    /// Verifies: SRV-peer-is-host-or-certificate
    #[tokio::test]
    async fn a_missed_or_unknown_notification_has_everything_read_again() {
        assert_eq!(
            reads_for(vec![Heard::Listening]).await,
            vec![Due::EVERYTHING]
        );
        assert_eq!(reads_for(vec![Heard::Unknown]).await, vec![Due::EVERYTHING]);
    }

    /// A read that fails is tried again, each wait longer, until one holds, together with what was
    /// heard meanwhile.
    /// Verifies: SRV-peer-is-host-or-certificate
    #[tokio::test]
    async fn a_read_that_fails_is_tried_again_until_one_holds() {
        let (heard, hearing) = tokio::sync::mpsc::unbounded_channel();
        heard.send(notified(Changed::Host)).expect("send");
        let (reads, read) = reader(3);
        let started = tokio::time::Instant::now();
        let taking = tokio::spawn(take_up(
            hearing,
            read,
            Duration::from_millis(10),
            Duration::from_millis(25),
        ));
        heard.send(notified(Changed::Floor)).expect("send");
        drop(heard);
        taking.await.expect("take up");
        let reads = reads.lock().expect("reads").clone();
        assert_eq!(reads.len(), 4, "three failures, then the read that holds");
        assert_eq!(
            reads.last(),
            Some(&Due {
                ledger: true,
                floors: true,
                hosts: BTreeSet::from(["id".to_string()]),
                ..Due::default()
            }),
            "what was heard while the reads failed is read with them"
        );
        assert!(
            started.elapsed() >= Duration::from_millis(10 + 20 + 25),
            "each wait doubles, up to the longest"
        );
    }

    /// What is heard while a read runs is folded as it is heard: many notifications of one Agent
    /// wait for the next read as that Agent once, and the next read answers everything heard
    /// (SRV-peer-is-host-or-certificate §9).
    /// Verifies: SRV-peer-is-host-or-certificate, Q-2
    #[tokio::test]
    async fn many_notifications_of_one_agent_heard_during_a_read_are_handed_to_the_next_read_once()
    {
        let (hears, hearing) = Hearing::new();
        let (reads, mut starts, release, read) = held_reader(0);
        let taking = tokio::spawn(take_up(
            hearing,
            read,
            Duration::from_millis(1),
            Duration::from_millis(4),
        ));
        hears.hear(&notified(Changed::Floor));
        starts.recv().await.expect("the first read starts");
        let one = InstanceUid([1; 16]);
        for _ in 0..10_000 {
            hears.hear(&Heard::Notified(Notice::new(
                Changed::Assignment,
                &one.to_string(),
            )));
        }
        hears.hear(&notified(Changed::Revocation));
        let due = Due {
            ledger: true,
            agents: Agents::Named(HashSet::from([one])),
            ..Due::default()
        };
        assert_eq!(
            hears.held(),
            Some(due.clone()),
            "what waits while the read runs is the Agent once"
        );
        release.send(()).expect("release");
        starts.recv().await.expect("the next read starts");
        release.send(()).expect("release");
        drop(hears);
        taking.await.expect("take up");
        assert_eq!(
            *reads.lock().expect("reads"),
            vec![
                Due {
                    floors: true,
                    ..Due::default()
                },
                due
            ],
            "the next read is handed the Agent once, with everything else heard"
        );
    }

    /// Says that a held read started.
    type Starts = tokio::sync::mpsc::UnboundedReceiver<()>;

    /// Releases a held read.
    type Release = std::sync::mpsc::Sender<()>;

    /// A reader each read of which is held until it is released: it records what the read was due,
    /// says it started, waits for its release, and fails if it is among the first `failing`.
    fn held_reader(
        failing: usize,
    ) -> (
        Reads,
        Starts,
        Release,
        impl Fn(Due) -> Result<(), String> + Clone,
    ) {
        let (started, starts) = tokio::sync::mpsc::unbounded_channel();
        let (release, released) = std::sync::mpsc::channel::<()>();
        let released = Arc::new(Mutex::new(released));
        let reads: Reads = Arc::new(Mutex::new(Vec::new()));
        let recorded = reads.clone();
        let read = move |due| {
            let count = {
                let mut reads = recorded.lock().expect("reads");
                reads.push(due);
                reads.len()
            };
            started.send(()).expect("started");
            released.lock().expect("released").recv().expect("release");
            if count <= failing {
                Err("the database is away".to_string())
            } else {
                Ok(())
            }
        };
        (reads, starts, release, read)
    }

    /// The reader waits for what is heard and wakes for it, and ends once the last end that hears
    /// is dropped while it waits
    /// (SRV-peer-is-host-or-certificate §9).
    /// Verifies: SRV-peer-is-host-or-certificate
    #[tokio::test]
    async fn the_reader_waits_for_what_is_heard_and_ends_when_nothing_more_can_be() {
        let within = Duration::from_secs(5);
        let (hears, hearing) = Hearing::new();
        let (reads, read) = reader(0);
        let (started, mut starts) = tokio::sync::mpsc::unbounded_channel();
        let read = move |due| {
            let done = read(due);
            started.send(()).expect("started");
            done
        };
        let taking = tokio::spawn(take_up(
            hearing,
            read,
            Duration::from_millis(1),
            Duration::from_millis(4),
        ));
        // The reader runs until it waits, as nothing is heard yet.
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(reads.lock().expect("reads").is_empty(), "nothing is read");
        hears.hear(&notified(Changed::Floor));
        tokio::time::timeout(within, starts.recv())
            .await
            .expect("a read starts once something is heard")
            .expect("started");
        // The reader finishes the read and waits again.
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!taking.is_finished(), "the reader waits while one hears");
        drop(hears);
        tokio::time::timeout(within, taking)
            .await
            .expect("the reader ends once nothing more can be heard")
            .expect("take up");
        assert_eq!(
            *reads.lock().expect("reads"),
            vec![Due {
                floors: true,
                ..Due::default()
            }]
        );
    }

    /// What is heard while a read that fails runs is answered by the read tried again
    /// (SRV-peer-is-host-or-certificate §9).
    /// Verifies: SRV-peer-is-host-or-certificate
    #[tokio::test]
    async fn what_is_heard_while_a_read_fails_is_answered_by_the_read_tried_again() {
        let (hears, hearing) = Hearing::new();
        let (reads, mut starts, release, read) = held_reader(1);
        let taking = tokio::spawn(take_up(
            hearing,
            read,
            Duration::from_millis(1),
            Duration::from_millis(4),
        ));
        hears.hear(&notified(Changed::Host));
        starts.recv().await.expect("the first read starts");
        hears.hear(&notified(Changed::Floor));
        release.send(()).expect("release");
        starts.recv().await.expect("the read is tried again");
        release.send(()).expect("release");
        // A read of its own for what the retry missed is released too, to be seen.
        release.send(()).expect("release");
        drop(hears);
        taking.await.expect("take up");
        let host = Due {
            ledger: true,
            hosts: BTreeSet::from(["id".to_string()]),
            ..Due::default()
        };
        assert_eq!(
            *reads.lock().expect("reads"),
            vec![
                host.clone(),
                Due {
                    floors: true,
                    ..host
                }
            ],
            "the read tried again carries what was heard while the first failed"
        );
    }

    /// A request announced by name in one read with a missed notification drops its kept
    /// put-back though the record no longer queues it, delivered through the other instance
    /// meanwhile: the catch-up keeps such a put-back, and the named request still drops it, so
    /// the Agent is not restarted twice.
    /// Verifies: SRV-peer-is-host-or-certificate
    #[test]
    fn a_request_announced_with_a_missed_notification_drops_a_put_back_its_delivery_left() {
        use crate::domain::agent_store::AgentStore as _;
        use crate::fleet::fixtures::{kept_put_back, queued, with_failing_restarts};
        let (state, failing, stored, _dir) = with_failing_restarts();
        let uid = InstanceUid([0x3a; 16]);
        kept_put_back(&state, &failing, &uid);
        assert_eq!(stored.set_restart_pending(&uid, true), Ok(Some(false)));
        assert_eq!(
            stored.set_restart_pending(&uid, false),
            Ok(Some(true)),
            "requested and delivered through another instance"
        );

        // A take that names no Agent has every holder read again: a catch-up.
        super::take_up_held_for(
            &state,
            &[
                Heard::Notified(Notice::new(Changed::Taken, "")),
                Heard::Notified(Notice::new(Changed::Restart, &uid.to_string())),
            ],
        )
        .expect("taken up");
        assert_eq!(state.retry_restarts(), 0, "nothing is kept");
        assert_eq!(
            queued(&stored, &uid),
            Some(false),
            "no second restart is queued"
        );
    }
}
