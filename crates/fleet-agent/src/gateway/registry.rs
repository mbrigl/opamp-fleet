//! Where a `ServerToAgent` goes on its way down (CLT-modes-and-gateway-bounds §13).
//!
//! The Gateway routes by `instance_uid`, for the host it is bound to (CLT-modes-and-gateway-bounds
//! §13). Upward that needs no lookup — a report leaves on its own Agent's connection, once its
//! `instance_uid` is bound to the host that sent it. Downward it does: the pool's reader tasks see
//! replies for every Agent the Gateway carries, and each has to reach the downstream connection
//! that Agent is actually on, which is always one of its bound host's.
//!
//! Two shapes of downstream connection, because there are two transports. A WebSocket peer holds a
//! channel open for as long as it is connected; a plain-HTTP peer is a single exchange waiting for
//! exactly one reply. Both are registered here, and a reply for an `instance_uid` nobody claims is
//! dropped with a log line rather than broadcast.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use hivevm_opamp::proto::ServerToAgent;
use hivevm_opamp::uid::InstanceUid;
use tokio::sync::mpsc::error::TrySendError;
use tokio::sync::{mpsc, oneshot, Notify};
use tracing::{debug, warn};

use crate::gateway::cache::{Begun, PackageCache};
use crate::gateway::policy::End;
use crate::observability::telemetry::{GatewayCounts, Refusal};

/// A WebSocket peer's way down: its queue, and the cut that ends its connection once the queue is
/// full (CLT-modes-and-gateway-bounds §34).
#[derive(Clone)]
pub struct Socket {
    pub sink: mpsc::Sender<ServerToAgent>,
    pub cut: Cut,
}

/// Ends a downstream connection from outside it, once, whatever it is doing meanwhile.
#[derive(Clone, Default)]
pub struct Cut(Arc<(AtomicBool, Notify)>);

impl Cut {
    /// Cuts the connection; `true` only for the call that did.
    pub fn cut(&self) -> bool {
        let first = !self.0 .0.swap(true, Ordering::AcqRel);
        if first {
            self.0 .1.notify_waiters();
        }
        first
    }

    /// Whether the connection is cut.
    pub fn is_cut(&self) -> bool {
        self.0 .0.load(Ordering::Acquire)
    }

    /// Resolves once the connection is cut.
    pub async fn cut_off(&self) {
        loop {
            let notified = self.0 .1.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.is_cut() {
                return;
            }
            notified.await;
        }
    }
}

/// Who is waiting for an Agent's replies, and the host its certificate names.
struct Route {
    downstream: Downstream,
    /// The host the downstream connection's certificate names (`urn:opamp-fleet:host:<id>`), the
    /// one an offer relayed over it is recorded for (CLT-modes-and-gateway-bounds §15).
    host: Option<String>,
}

/// Who is waiting for an Agent's replies.
enum Downstream {
    /// A WebSocket peer: everything for this Agent goes down this channel until it disconnects,
    /// or until its queue is full. The host its certificate speaks as names it then.
    Socket(Socket, String),
    /// A plain-HTTP peer mid-exchange: one reply, then gone. The number tells this exchange from
    /// a later one for the same Agent.
    Exchange(oneshot::Sender<ServerToAgent>, u64),
}

/// How often a report asks again while its host's moved end is being written.
const ASKS: u32 = 3;

pub struct Registry {
    routes: Mutex<HashMap<InstanceUid, Route>>,
    /// The number the next plain-HTTP exchange is registered under.
    exchanges: AtomicU64,
    /// What sees every offer on its way down (PKG-signed-packages-and-delivery §41).
    cache: Arc<PackageCache>,
    /// Where a peer cut for its full queue is counted
    /// (CLT-modes-and-gateway-bounds §35).
    counts: &'static GatewayCounts,
}

impl Registry {
    pub fn new(cache: Arc<PackageCache>, counts: &'static GatewayCounts) -> Self {
        Registry {
            routes: Mutex::new(HashMap::new()),
            exchanges: AtomicU64::new(0),
            cache,
            counts,
        }
    }

    /// The package cache, which holds the bindings and logs the Gateway's refusals.
    pub fn cache(&self) -> &Arc<PackageCache> {
        &self.cache
    }

    /// Ends the bindings of every host whose kept certificate end has passed by `now`, or, when
    /// `revoked` is given, whose certificate it says the revocation list names, and removes their routes under the
    /// same lock a bind takes, so no report binds an ended `instance_uid` anew before its old route
    /// is gone (CLT-modes-and-gateway-bounds §17). Returns what [`PackageCache::end_certificates`]
    /// does.
    pub fn end_certificates(
        &self,
        now: i64,
        revoked: Option<&dyn Fn(&End) -> bool>,
    ) -> (Vec<InstanceUid>, Option<crate::gateway::cache::Ticket>) {
        let mut routes = self.routes.lock().expect("registry lock");
        let (ended, ticket) = self.cache.end_certificates(now, revoked);
        for uid in &ended {
            routes.remove(uid);
        }
        (ended, ticket)
    }

    /// Binds `uid` to `speaker` on its first report and, once the store holds what the binding
    /// relies on (CLT-modes-and-gateway-bounds §16), inserts the route `route` builds — only when
    /// `uid` is then bound to `speaker`. Beside it, the `instance_uid`s whose bindings made room.
    async fn bind_and_route(
        &self,
        uid: InstanceUid,
        speaker: &str,
        end: &End,
        route: impl FnOnce() -> Route,
    ) -> (bool, Vec<InstanceUid>) {
        // A report binds its `instance_uid` to its host, the first one only
        // (CLT-modes-and-gateway-bounds §15); an `instance_uid` with a route here is never the
        // binding that makes room. A report that relies on its host's end while another report's
        // move of it is written asks again once that write is settled, a few times at most.
        let mut asked = 0;
        let (written, evicted) = loop {
            let (begun, evicted) = {
                let routes = self.routes.lock().expect("registry lock");
                self.cache
                    .begin_bind(uid, speaker, end, |uid| routes.contains_key(uid))
            };
            match begun {
                Begun::Refused => return (false, evicted),
                Begun::Bound => break (true, evicted),
                Begun::Writing(ticket) => break (PackageCache::written(ticket).await, evicted),
                Begun::Waiting(mut writes) if asked < ASKS => {
                    asked += 1;
                    if writes.changed().await.is_err() {
                        return (false, evicted);
                    }
                }
                Begun::Waiting(_) => {
                    debug!(agent = %uid, host = %speaker, "not forwarding a report: its host's end is still being written");
                    return (false, evicted);
                }
            }
        };
        let mut routes = self.routes.lock().expect("registry lock");
        if !self.cache.finish_bind(uid, speaker, written) {
            return (false, evicted);
        }
        routes.insert(uid, route());
        (true, evicted)
    }

    /// A WebSocket peer whose certificate speaks as `speaker`, and ends at `end`, claims an Agent,
    /// and gets it only when the Agent's `instance_uid` is bound to `speaker`: then the route is
    /// its, and `false` leaves the route where it was (CLT-modes-and-gateway-bounds §13). Claiming
    /// again from the same host replaces the route: an Agent that reconnects through a second
    /// socket is reachable on the new one. Beside it, the `instance_uid`s whose bindings made room
    /// for this one, whose places upstream the caller releases.
    pub async fn attach(
        &self,
        uid: InstanceUid,
        socket: Socket,
        host: Option<String>,
        speaker: &str,
        end: &End,
    ) -> (bool, Vec<InstanceUid>) {
        self.bind_and_route(uid, speaker, end, || Route {
            downstream: Downstream::Socket(socket, speaker.to_string()),
            host,
        })
        .await
    }

    /// A plain-HTTP peer whose certificate speaks as `speaker`, and ends at `end`, waits for
    /// exactly one reply for this Agent, when the Agent's `instance_uid` is bound to `speaker`
    /// (CLT-modes-and-gateway-bounds §13).
    /// Returns the number that [`Registry::abandon`] takes once the exchange ends without one, and
    /// `None` for an `instance_uid` that is not the host's; beside it, as [`Registry::attach`]
    /// does, the `instance_uid`s whose bindings made room.
    pub async fn expect_once(
        &self,
        uid: InstanceUid,
        reply: oneshot::Sender<ServerToAgent>,
        host: Option<String>,
        speaker: &str,
        end: &End,
    ) -> (Option<u64>, Vec<InstanceUid>) {
        let exchange = self.exchanges.fetch_add(1, Ordering::Relaxed);
        let (bound, evicted) = self
            .bind_and_route(uid, speaker, end, || Route {
                downstream: Downstream::Exchange(reply, exchange),
                host,
            })
            .await;
        (bound.then_some(exchange), evicted)
    }

    /// An enrolling peer's plain-HTTP exchange waits for exactly one reply for `uid`, binding
    /// nothing (CLT-modes-and-gateway-bounds §13): its exchange is its route for that reply alone.
    /// `None` — the report is not forwarded — for an `instance_uid` bound to a host or routed
    /// already, so an enrolling peer never takes another Agent's replies.
    pub fn expect_enrolment(
        &self,
        uid: InstanceUid,
        reply: oneshot::Sender<ServerToAgent>,
    ) -> Option<u64> {
        let mut routes = self.routes.lock().expect("registry lock");
        if routes.contains_key(&uid) || self.cache.is_bound(&uid) {
            return None;
        }
        let exchange = self.exchanges.fetch_add(1, Ordering::Relaxed);
        routes.insert(
            uid,
            Route {
                downstream: Downstream::Exchange(reply, exchange),
                host: None,
            },
        );
        Some(exchange)
    }

    /// Releases the route of a plain-HTTP exchange that ended without its reply, unless a later
    /// exchange or a socket has claimed the Agent since.
    pub fn abandon(&self, uid: InstanceUid, exchange: u64) {
        let mut routes = self.routes.lock().expect("registry lock");
        if matches!(
            routes.get(&uid).map(|route| &route.downstream),
            Some(Downstream::Exchange(_, current)) if *current == exchange
        ) {
            routes.remove(&uid);
        }
    }

    /// Whether anyone downstream is waiting for this Agent's replies.
    pub fn routes(&self, uid: &InstanceUid) -> bool {
        self.routes.lock().expect("registry lock").contains_key(uid)
    }

    /// Releases every Agent a departing WebSocket peer carried, save those another downstream
    /// connection has claimed since.
    ///
    /// Nothing is sent upstream about it: a downstream Client that vanished said no goodbye, and
    /// this Gateway does not say one for it (CLT-modes-and-gateway-bounds §10).
    pub fn detach_all(
        &self,
        uids: impl IntoIterator<Item = InstanceUid>,
        sink: &mpsc::Sender<ServerToAgent>,
    ) {
        let mut routes = self.routes.lock().expect("registry lock");
        for uid in uids {
            if matches!(
                routes.get(&uid).map(|route| &route.downstream),
                Some(Downstream::Socket(own, _)) if own.sink.same_channel(sink)
            ) {
                routes.remove(&uid);
            }
        }
    }

    /// Hands one reply to whoever is waiting for that Agent, once the package cache has seen what
    /// it offers — so an artifact the Agent asks for next is already recorded as offered to its host
    /// (PKG-signed-packages-and-delivery §41 and CLT-modes-and-gateway-bounds §15).
    ///
    /// A WebSocket peer's queue is handed the reply without waiting for room: when it is full, the
    /// peer's connection is cut and the reply dropped, and the caller reads on at once
    /// (CLT-modes-and-gateway-bounds §34, §35).
    pub fn deliver(&self, uid: InstanceUid, reply: ServerToAgent) {
        let route = {
            let mut routes = self.routes.lock().expect("registry lock");
            let host = routes.get(&uid).and_then(|route| route.host.clone());
            let downstream = match routes.get(&uid).map(|route| &route.downstream) {
                Some(Downstream::Exchange(..)) => routes.remove(&uid).map(|route| route.downstream),
                Some(Downstream::Socket(socket, speaker)) => {
                    Some(Downstream::Socket(socket.clone(), speaker.clone()))
                }
                None => None,
            };
            downstream.map(|downstream| (downstream, host))
        };
        let route = route.map(|(downstream, host)| {
            self.cache.observe(uid, host, &reply);
            downstream
        });
        match route {
            Some(Downstream::Socket(socket, speaker)) => {
                if let Err(TrySendError::Full(_)) = socket.sink.try_send(reply) {
                    // Counted once per connection: its other Agents' replies find it cut already.
                    if socket.cut.cut() {
                        self.counts.refused(Refusal::SlowReader);
                        warn!(
                            host = %speaker, agent = %uid,
                            "ending a downstream connection: its queue is full"
                        );
                    }
                }
            }
            Some(Downstream::Exchange(reply_to, _)) => {
                let _ = reply_to.send(reply);
            }
            None => debug!(agent = %uid, "dropping a Server message for an unknown Agent"),
        }
    }
}
