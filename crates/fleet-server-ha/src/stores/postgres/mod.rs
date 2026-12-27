//! The Server's records in one PostgreSQL database (SRV-state-stores-contract-pair): the connection
//! every PostgreSQL adapter shares, the exclusive lock of an instance that must be alone on it, the
//! leases every instance holds, the notifications they share, and the schema the Server applies
//! itself (SRV-instances-share-one-database).
//!
//! The connection is TLS 1.3 on the *ring*-only client of `hivevm_tls`, the database's
//! certificate verified against the public roots or the root `ca_file` names and its host name
//! checked — what libpq calls `verify-full`. Plaintext only to a loopback IP literal, and only when
//! `tls = false` says so. Every setting comes from `[database.postgres]`: the configuration is
//! built field by field, never from a connection string, and `tokio-postgres` reads no `PG*`
//! variable.
//!
//! The ports are synchronous and `tokio-postgres` is not, so the database bridges inside itself as
//! the S3 store does ([`Bridge`]): the pool lives on a runtime of its own, and every call waits on
//! a channel for its work there.

mod agent_page;
mod agents;
mod audit;
mod audit_prune;
mod bootstrap;
mod checkpoint;
mod configs;
mod deployments;
mod enrolment;
mod enrolment_token;
mod floors;
mod import;
mod lease;
mod ledger;
mod notify;
mod packages;
mod schema;

// The interface of the PostgreSQL adapter (SRV-groups-ranked-stores-behind-ports §2): its files
// stay private to the group, and what the crate root and the tests take from them is re-exported
// here.
pub use agents::PgAgentStore;
pub use audit::{archive_in, verify as verify_audit, PgAuditStore, Verified};
pub use audit_prune::{prune, prune_daily, Pruned};
pub use bootstrap::PgBootstrapStore;
pub use checkpoint::Checkpoints;
pub use configs::PgConfigBackend;
pub use deployments::PgDeploymentBackend;
pub use enrolment::PgEnrolmentStore;
pub use enrolment_token::PgEnrolmentTokenStore;
pub use floors::PgFloorStore;
pub use import::{blobs_to_s3, run as import_state, Blobs};
pub use lease::{new_instance_id, Terms};
pub use ledger::PgLedgerStore;
pub use notify::{Heard, Notice};
pub use packages::PgPackageBackend;
pub use schema::{server_version, Migration, MIGRATIONS, UP_TO_0_8_10};

use std::future::Future;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use deadpool_postgres::{Manager, ManagerConfig, Object, Pool, RecyclingMethod, Runtime};
use tokio_postgres::config::SslMode;
use tokio_postgres::NoTls;
use tokio_postgres_rustls::MakeRustlsConnect;

use crate::stores::bridge::Bridge;
use fleet_server::stores::sections::PostgresConfig;

/// How long a connection may take to be made, at startup and while the Server runs.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// How long a call waits for a pooled connection before it fails, as a failed write fails: one
/// call fails fast rather than queueing behind a database that does not answer.
const WAIT_TIMEOUT: Duration = Duration::from_secs(5);

/// How long one call — every round trip of its transaction, the wait for a connection included —
/// may take before it fails. The Server's callers hold their own locks while a record is written
/// (SRV-fleet-record-agents-hosts §4), so a database that stops answering holds them this long at
/// most. The database's own timeouts below end a statement it is still working on; this one ends a
/// call whose database, or the network to it, does not answer at all.
pub(crate) const CALL_TIMEOUT: Duration = Duration::from_secs(15);

/// What a call that writes many records may take beyond [`CALL_TIMEOUT`], per record: a rollout
/// writes every Agent it assigns in one transaction.
pub(crate) const PER_RECORD: Duration = Duration::from_millis(20);

/// What the copy of `server-ha migrate-to-postgres` may take: the whole of an old `data_dir` in one
/// transaction, while no Server runs.
pub(crate) const IMPORT_TIMEOUT: Duration = Duration::from_secs(60 * 60);

/// The database's own bounds, set on every connection: a statement, a wait for a lock, and a
/// transaction left open by a client that went away. A statement of the Server touches a few
/// rows; one that runs longer is stuck.
const SESSION_TIMEOUTS: &str = "-c statement_timeout=10s -c lock_timeout=5s \
                                -c idle_in_transaction_session_timeout=60s";

/// TCP keepalives on every connection, so a database host that is gone — the advisory lock's
/// idle connection included — is noticed within about half a minute rather than never.
const KEEPALIVES_IDLE: Duration = Duration::from_secs(15);
const KEEPALIVES_INTERVAL: Duration = Duration::from_secs(5);
const KEEPALIVES_RETRIES: u32 = 3;

/// How long after its last renewal a sweep's mark of a lease that is not live, or of none, is kept
/// (SRV-state-stores-contract-pair §14). A renewal that answered was stamped by the database at
/// most one call's bound, [`CALL_TIMEOUT`], before its answer; one call to the blob store follows,
/// at most [`LONGEST_CALL`](crate::stores::s3::LONGEST_CALL); [`MARKS_MARGIN`] covers the
/// waits between that call's retries and the clocks of two primaries after a failover.
pub(crate) const MARKS_OUTLIVE: Duration = Duration::from_secs(
    CALL_TIMEOUT.as_secs() + crate::stores::s3::LONGEST_CALL.as_secs() + MARKS_MARGIN.as_secs(),
);

/// What [`MARKS_OUTLIVE`] adds to the time a sweep that renewed a mark may still be deleting.
const MARKS_MARGIN: Duration = Duration::from_secs(15);

/// The name the Server's connections carry in `pg_stat_activity`.
const APPLICATION_NAME: &str = "opamp-fleet-server";

/// Whether an instance must be the only one on its database, and why.
///
/// An instance whose blobs or CA keys are files must be alone
/// (SRV-instances-share-one-database §2):
/// what it keeps on its own disk no other instance can reach.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Exclusive {
    /// Alone, because of the key this names, such as `[blobs] store = "fs"`.
    Alone(String),
    /// One of any number of instances.
    Shared,
}

impl Exclusive {
    /// Whether this instance must be alone.
    #[must_use]
    pub fn alone(&self) -> bool {
        matches!(self, Exclusive::Alone(_))
    }
}

/// One database, reached through a pool.
pub struct Database {
    pool: Pool,
    /// The exclusive lock of an instance that must be alone, held for as long as the instance
    /// runs; none for an instance that shares the database. Once its session has ended, another
    /// Server may hold the database, and this one refuses every call
    /// ([`run_within`](Self::run_within)).
    lock: Option<SessionLock>,
    /// Whether this instance must be alone, and why.
    exclusive: Exclusive,
    /// The connection's settings and TLS, for the connection that listens for notifications.
    pg: tokio_postgres::Config,
    tls: Tls,
    /// Set while the database is dropped, so the connection that listens is not made again.
    closing: Arc<AtomicBool>,
    /// `database <dbname> on <host>:<port>`, what every error names.
    name: String,
    /// What the notifications this instance sends name as their sender: random, one per open
    /// database, so two instances in one process are two origins.
    origin: String,
    /// What one call may take ([`CALL_TIMEOUT`]), in milliseconds; a test may shorten it for the
    /// one call whose answer it means to lose.
    bound: std::sync::atomic::AtomicU64,
    /// How long a sweep waits for the blob store's lock, in milliseconds ([`SWEEP_WAIT`]).
    sweep_wait: std::sync::atomic::AtomicU64,
    /// How many holds on the blob store's lock lost it with their session, and how many of their
    /// sessions ended at all.
    holds_lost: Arc<std::sync::atomic::AtomicUsize>,
    holds_ended: Arc<std::sync::atomic::AtomicUsize>,
    /// The instance id under which this instance's sweeps mark the blobs they delete
    /// (SRV-state-stores-contract-pair §14):
    /// the lease it holds, or the one it is about to take; `None` for a Server that
    /// takes no lease, such as a command.
    sweeps_under: std::sync::Mutex<Option<String>>,
    /// The release this instance is, `MAJOR.MINOR.PATCH`: what its lease records and what the
    /// schema is checked against ([`schema::server_version`], or what a test names).
    release: &'static str,
    /// Set once a lease taken after a lost one found a schema that needs a newer Server: the
    /// refusal, naming both versions, and the instance stops
    /// (SRV-instances-share-one-database §16).
    outdated: std::sync::Mutex<Option<String>>,
    /// The notifications of the calls whose answer was lost, which the listener hands on
    /// ([`notify::Unsure`]).
    unsure: Arc<notify::Unsure>,
    /// What the notices after a commit of its calls go through ([`notify::follow_commit`]).
    afterwards: Arc<notify::Afterwards>,
    /// Dropped last: the connections' tasks run on it.
    bridge: Bridge,
}

/// The TLS of the connection, or none on the loopback.
#[derive(Clone)]
enum Tls {
    Rustls(MakeRustlsConnect),
    Plain,
}

/// How [`Database::open`] opens a database: by default as a Server that shares it, in the
/// role's own schema, its schema brought up to date.
#[derive(Clone, Debug)]
pub struct Opening<'a> {
    /// Whether this instance must be alone, which takes the exclusive lock.
    pub exclusive: Exclusive,
    /// The schema worked in rather than the role's default: what the tests work in, one schema
    /// each, the integration tests of several instances among them.
    pub schema: Option<&'a str>,
    /// The release this instance is, as its lease records it: what the tests of two versions side
    /// by side start each version as.
    #[doc(hidden)]
    pub release: &'static str,
    /// The migrations applied as this release's schema, or `None` to touch nothing: what `server-ha
    /// migrate-to-postgres`, `server-ha blobs-to-s3` and `server-ha audit-verify` connect
    /// for.
    #[doc(hidden)]
    pub migrations: Option<&'static [schema::Migration]>,
    /// What one call may take: what the tests of a database that stops answering shorten.
    #[doc(hidden)]
    pub bound: Duration,
    /// The instance id its first lease is taken under, which its sweeps mark the blobs they delete
    /// under until then (SRV-state-stores-contract-pair §14); `None` for a Server that takes no
    /// lease, such as a command. Each lease it takes sets it anew.
    pub instance_id: Option<String>,
}

impl Default for Opening<'_> {
    fn default() -> Self {
        Opening {
            exclusive: Exclusive::Shared,
            schema: None,
            release: schema::server_version(),
            migrations: Some(schema::MIGRATIONS),
            bound: CALL_TIMEOUT,
            instance_id: None,
        }
    }
}

impl Database {
    /// Connects to the database `config` names as `opening` says: takes the exclusive lock when
    /// this instance must be alone, and brings its schema up to date unless it is to touch
    /// nothing (SRV-state-stores-contract-pair §22–§24).
    ///
    /// # Errors
    /// Returns an error naming the key when the password or CA file cannot be read, naming the host
    /// and the database when it cannot be reached or another instance holds it alone, and naming
    /// both versions when its schema needs a newer Server.
    pub fn open(config: &PostgresConfig, opening: Opening<'_>) -> Result<Arc<Self>, String> {
        let migrations = opening.migrations;
        let database = Self::connect(config, opening)?;
        if let Some(migrations) = migrations {
            let applied = database.apply_schema(migrations)?;
            if !applied.versions.is_empty() {
                tracing::info!(
                    database = %database.name,
                    migrations = ?applied.versions,
                    "applied the Server's schema"
                );
            }
        }
        Ok(Arc::new(database))
    }

    /// Connects, and takes the exclusive lock when `opening` says this instance must be alone.
    fn connect(config: &PostgresConfig, opening: Opening<'_>) -> Result<Self, String> {
        let Opening {
            exclusive,
            schema,
            release,
            migrations: _,
            bound,
            instance_id,
        } = opening;
        let name = format!(
            "database {} on {}:{}",
            config.dbname, config.host, config.port
        );
        let password: zeroize::Zeroizing<String> = fleet_server::trust::sections::read_secret_file(
            "[database.postgres] password_file",
            &config.password_file,
        )?;
        let tls = tls(config)?;
        // `tokio-postgres` copies the password into its own `Config`; the one read is wiped when it
        // is dropped (SEC-client-secrets-kept-close §3 and §4).
        let origin = new_origin()?;
        let mut pg = pg_config(config, &password, schema);
        // Every connection names this instance as the origin of what it announces
        // (`notify::ORIGIN_SETTING`), the listening one included, so its own are passed over.
        let options = format!(
            "{} -c {}={origin}",
            pg.get_options().unwrap_or_default(),
            notify::ORIGIN_SETTING
        );
        pg.options(options);
        let bridge = Bridge::new("records-postgres")?;
        let closing = Arc::new(AtomicBool::new(false));
        let lock = match &exclusive {
            Exclusive::Shared => None,
            Exclusive::Alone(because) => {
                let (lock, held) = bridge
                    .run({
                        let (pg, tls, watched) = (pg.clone(), tls.clone(), name.clone());
                        bounded(bound, async move {
                            let lock = SessionLock::open(
                                &pg,
                                &tls,
                                EXCLUSIVE_LOCK,
                                "",
                                move |held, why| {
                                    if held {
                                        tracing::error!(
                                            database = %watched,
                                            error = %why,
                                            "{}",
                                            lost_lock(&watched)
                                        );
                                    }
                                },
                            )
                            .await?;
                            let held = lock.try_lock().await?;
                            Ok::<_, String>((lock, held))
                        })
                    })
                    .map_err(|e| format!("cannot reach the {name}: {e}"))?;
                if !held {
                    return Err(format!(
                        "another instance holds the {name} alone, and this one must be alone too \
                         because of {because} — one instance per database while either keeps its \
                         blobs or its CA keys as files; stop the other one first"
                    ));
                }
                Some(lock)
            }
        };
        let manager = match tls.clone() {
            Tls::Rustls(tls) => Manager::from_config(
                pg.clone(),
                tls,
                ManagerConfig {
                    recycling_method: RecyclingMethod::Fast,
                },
            ),
            Tls::Plain => Manager::from_config(
                pg.clone(),
                NoTls,
                ManagerConfig {
                    recycling_method: RecyclingMethod::Fast,
                },
            ),
        };
        let pool = Pool::builder(manager)
            .max_size(config.pool_size)
            .runtime(Runtime::Tokio1)
            .wait_timeout(Some(WAIT_TIMEOUT))
            .create_timeout(Some(CONNECT_TIMEOUT))
            .recycle_timeout(Some(CONNECT_TIMEOUT))
            .build()
            .map_err(|e| format!("cannot pool the connections to the {name}: {e}"))?;
        Ok(Database {
            pool,
            lock,
            exclusive,
            pg,
            tls,
            closing,
            name,
            origin,
            bound: std::sync::atomic::AtomicU64::new(
                u64::try_from(bound.as_millis()).unwrap_or(u64::MAX),
            ),
            holds_lost: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            holds_ended: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            sweeps_under: std::sync::Mutex::new(instance_id),
            sweep_wait: std::sync::atomic::AtomicU64::new(
                u64::try_from(SWEEP_WAIT.as_millis()).unwrap_or(u64::MAX),
            ),
            release,
            outdated: std::sync::Mutex::new(None),
            unsure: Arc::default(),
            afterwards: Arc::default(),
            bridge,
        })
    }

    /// What every error of this database names.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The release this instance is, as its lease records it.
    #[must_use]
    pub fn release(&self) -> &'static str {
        self.release
    }

    /// The refusal of a schema that needs a newer Server, once a lease taken after a lost one
    /// found it: the instance serves no more and stops.
    #[must_use]
    pub fn outdated(&self) -> Option<String> {
        self.outdated
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Records that a lease found a schema that needs a newer Server.
    pub(crate) fn set_outdated(&self, refusal: &str) {
        *self
            .outdated
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(refusal.to_string());
    }

    /// Whether this instance must be alone on the database, and why.
    #[must_use]
    pub fn exclusive(&self) -> &Exclusive {
        &self.exclusive
    }

    /// Whether the exclusive lock of an instance that must be alone has been lost: from then on
    /// every call is refused. Never, for an instance that shares the database.
    #[must_use]
    pub fn lock_lost(&self) -> bool {
        self.lock.as_ref().is_some_and(SessionLock::lost)
    }

    /// Applies `migrations` in one transaction (SRV-state-stores-contract-pair §22), once the
    /// schema and the releases of the live leases are checked under the migrations' lock
    /// (SRV-instances-share-one-database §16).
    ///
    /// # Errors
    /// Returns an error naming the database when the schema needs a newer Server, when a live
    /// lease is of a release older than the schema would need once migrated, when this
    /// instance shares the database and another Server holds it alone, or when a statement fails;
    /// the transaction is then rolled back and the database left as it was.
    pub(crate) fn apply_schema(
        &self,
        migrations: &'static [schema::Migration],
    ) -> Result<schema::Applied, String> {
        let ours = self.release;
        let shared = matches!(self.exclusive, Exclusive::Shared);
        self.run(move |pool| async move {
            let mut client = client(&pool).await?;
            let transaction = client.transaction().await.map_err(sql)?;
            // Instances that start together migrate one after the other.
            transaction
                .execute(
                    &format!("SELECT pg_advisory_xact_lock({MIGRATION_LOCK})"),
                    &[],
                )
                .await
                .map_err(sql)?;
            // A Server that holds the database alone checked its schema at its own start and
            // would serve on in the one migrated beside it: a Server of 0.7.1 holds this lock for
            // its whole run. Shared and held to the commit, the lock keeps such a Server from
            // starting meanwhile, and lets instances that share the database pass each other.
            // An instance that must be alone holds it already, on a connection of its own.
            if shared {
                let free: bool = transaction
                    .query_one(
                        &format!("SELECT pg_try_advisory_xact_lock_shared({EXCLUSIVE_LOCK})"),
                        &[],
                    )
                    .await
                    .map_err(sql)?
                    .get(0);
                if !free {
                    return Err(HELD_ALONE_BEFORE_MIGRATING.to_string());
                }
            }
            let applied = schema::apply(&*transaction, migrations, ours).await?;
            transaction.commit().await.map_err(sql)?;
            Ok(applied)
        })
    }

    /// The Server's tables this database already holds, in the schema the Server works in.
    ///
    /// # Errors
    /// Returns an error naming the database when it cannot be asked.
    pub fn server_tables(&self) -> Result<Vec<String>, String> {
        self.run(|pool| async move {
            let client = client(&pool).await?;
            let names: Vec<String> = schema::TABLES.iter().map(ToString::to_string).collect();
            let rows = client
                .query(
                    "SELECT table_name::text FROM information_schema.tables \
                     WHERE table_schema = current_schema() AND table_name = ANY($1) \
                     ORDER BY table_name",
                    &[&names],
                )
                .await
                .map_err(sql)?;
            Ok(rows.iter().map(|row| row.get(0)).collect())
        })
    }

    /// What one call may take.
    fn bound(&self) -> Duration {
        Duration::from_millis(self.bound.load(Ordering::SeqCst))
    }

    /// Bounds every call from now on by `bound`: what a test that means to lose one call's answer
    /// sets for that call alone, and sets back after it.
    #[cfg(test)]
    pub fn bound_calls_by(&self, bound: Duration) {
        self.bound.store(
            u64::try_from(bound.as_millis()).unwrap_or(u64::MAX),
            Ordering::SeqCst,
        );
    }

    /// The connections the pool holds at most, as `[database] pool_size` set them
    /// (SRV-state-stores-contract-pair §24).
    #[must_use]
    pub fn pool_size(&self) -> usize {
        self.pool.status().max_size
    }

    /// Runs `work` on the database's runtime with the pool, and waits for it at most
    /// [`CALL_TIMEOUT`]. Every error names the database.
    ///
    /// # Errors
    /// Whatever `work` answers, named, or that it did not answer in time.
    pub(crate) fn run<T, F>(&self, work: impl FnOnce(Pool) -> F) -> Result<T, String>
    where
        F: Future<Output = Result<T, String>> + Send + 'static,
        T: Send + 'static,
    {
        self.run_within(self.bound(), work)
    }

    /// [`run`](Self::run) for a call that writes `records` records in one transaction: its bound
    /// grows by [`PER_RECORD`] for each.
    ///
    /// # Errors
    /// As [`run`](Self::run).
    pub(crate) fn run_writing<T, F>(
        &self,
        records: usize,
        work: impl FnOnce(Pool) -> F,
    ) -> Result<T, String>
    where
        F: Future<Output = Result<T, String>> + Send + 'static,
        T: Send + 'static,
    {
        let records = u32::try_from(records).unwrap_or(u32::MAX);
        self.run_within(
            self.bound()
                .saturating_add(PER_RECORD.saturating_mul(records)),
            work,
        )
    }

    /// [`run`](Self::run), bounded by `bound`.
    ///
    /// # Errors
    /// As [`run`](Self::run).
    pub(crate) fn run_within<T, F>(
        &self,
        bound: Duration,
        work: impl FnOnce(Pool) -> F,
    ) -> Result<T, String>
    where
        F: Future<Output = Result<T, String>> + Send + 'static,
        T: Send + 'static,
    {
        if self.lock_lost() {
            return Err(lost_lock(&self.name));
        }
        // What the call announced is counted as it is sent: where its answer is lost, it may have
        // committed, and the instance reads again what it names (SRV-instances-share-one-database
        // §10).
        let call = notify::Call::new(self.afterwards.clone());
        let answer = self.bridge.run(notify::sending(
            call.clone(),
            bounded(bound, work(self.pool.clone())),
        ));
        if answer.is_err() {
            let sent = call.take();
            if !sent.is_empty() {
                self.unsure.lost(sent, call.mark());
            }
            // What was to follow its commit is read again at once, and not awaited: no notice of
            // it may come.
            let following = call.take_following();
            if !following.is_empty() {
                self.unsure.reread(following);
            }
        }
        answer.map_err(|e| format!("{}: {e}", self.name))
    }
}

impl Database {
    /// Holds [`BLOB_LOCK`] alone on a connection of its own until the hold is dropped, which
    /// closes the connection: what a sweep, a staging cleanup and `server-ha blobs-to-s3` hold,
    /// waiting up to [`SWEEP_WAIT`] for it. An upload takes it shared in its entry's transaction
    /// instead. The hold's connection runs on this database's runtime, so the lock is let go,
    /// too, once the database is dropped: the caller keeps it for as long as it holds.
    ///
    /// # Errors
    /// Returns an error naming the lock when it is not had within the wait, and naming the
    /// database when it cannot be reached.
    pub fn hold_blobs(&self) -> Result<fleet_server::domain::blobs::BlobHold, String> {
        let wait = Duration::from_millis(self.sweep_wait.load(Ordering::SeqCst));
        self.hold_blobs_within(wait)
    }

    /// Has the sweeps of this instance mark the blobs they delete under `instance_id`: the lease it
    /// takes, set again with each lease it takes.
    pub(crate) fn sweep_under(&self, instance_id: &str) {
        *self
            .sweeps_under
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(instance_id.to_string());
    }

    /// The instance id the sweeps of this instance mark under, if any: the one it was opened with
    /// ([`Opening::instance_id`]) until it takes a lease, then that lease's.
    pub(crate) fn sweeps_under(&self) -> Option<String> {
        self.sweeps_under
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// What the notices after a commit of its calls go through, which a test drops or fails.
    #[cfg(test)]
    pub fn afterwards(&self) -> &notify::Afterwards {
        &self.afterwards
    }

    /// How many holds on the blob store's lock lost it with their session, and how many sessions
    /// of a hold ended at all: what a test waits for.
    #[cfg(test)]
    pub(crate) fn holds_lost(&self) -> (usize, usize) {
        (
            self.holds_lost.load(Ordering::SeqCst),
            self.holds_ended.load(Ordering::SeqCst),
        )
    }

    /// Has every sweep wait `wait` for the blob store's lock rather than [`SWEEP_WAIT`]: what the
    /// tests of a lock held elsewhere wait for.
    #[cfg(test)]
    pub(crate) fn wait_for_sweeps(&self, wait: Duration) {
        self.sweep_wait.store(
            u64::try_from(wait.as_millis()).unwrap_or(u64::MAX),
            Ordering::SeqCst,
        );
    }

    /// [`hold_blobs`](Self::hold_blobs), waiting `wait`.
    pub(crate) fn hold_blobs_within(
        &self,
        wait: Duration,
    ) -> Result<fleet_server::domain::blobs::BlobHold, String> {
        let (pg, tls) = (self.pg.clone(), self.tls.clone());
        let (counted, ended) = (self.holds_lost.clone(), self.holds_ended.clone());
        // The session waits the whole of `wait` for the lock: its `lock_timeout` is `wait`, and its
        // `statement_timeout`, which would end the wait at the pool's 10 seconds first, a little
        // more.
        let millis = wait.as_millis();
        let setup = format!(
            "SET lock_timeout = {millis}; SET statement_timeout = {}",
            millis.saturating_add(5_000)
        );
        let lock = self.run_within(self.bound().saturating_add(wait), move |_pool| async move {
            let lock = SessionLock::open(&pg, &tls, BLOB_LOCK, &setup, move |held, why| {
                if held {
                    counted.fetch_add(1, Ordering::SeqCst);
                    tracing::warn!(
                        error = %why,
                        "the session that held {BLOB_LOCK_NAME} ended while it was held: the \
                         lock is gone, and a sweep of another instance may run beside what \
                         this one does"
                    );
                }
                ended.fetch_add(1, Ordering::SeqCst);
            })
            .await?;
            lock.lock().await.map_err(blob_lock_refused)?;
            Ok(lock)
        })?;
        let lost = lock.lost_flag();
        #[cfg(test)]
        let session = lock.client().clone();
        let hold = fleet_server::domain::blobs::BlobHold::of(
            Box::new(lock),
            lost,
            Some(lease::new_instance_id()?),
        );
        #[cfg(test)]
        let hold = hold.with_settings(self.bridge.run(async move {
            let show = |name: &'static str| {
                let session = &session;
                async move {
                    session
                        .query_one(&format!("SHOW {name}"), &[])
                        .await
                        .map(|row| row.get::<_, String>(0))
                        .map_err(sql)
                }
            };
            Ok::<_, String>((
                show("statement_timeout").await?,
                show("lock_timeout").await?,
            ))
        })?);
        Ok(hold)
    }
}

/// Why the blob store's lock was not had, naming it.
pub(crate) fn blob_lock_refused(error: tokio_postgres::Error) -> String {
    format!(
        "{BLOB_LOCK_NAME} is not to be had — another instance sweeps the blobs or records an \
         upload, or `server-ha blobs-to-s3` runs: {}",
        sql(error)
    )
}

/// A session-level advisory lock on a connection of its own, outside the pool: the one way the
/// Server holds such a lock. It is the exclusive lock of an instance that must be alone
/// (SRV-instances-share-one-database §2), the blob store's lock (SRV-state-stores-contract-pair
/// §14), the audit prune lock (SRV-state-stores-contract-pair §12), or the lock of the audit's
/// signer (SEC-audit-records-chained §11).
///
/// The lock goes with its session, so the session's connection is watched: when it ends while the
/// lock is held, the lock is gone, and [`lost`](Self::lost) says so from then on. A holder that
/// lets go of the lock or drops it unlocks it on its session at once. The next holder then does not
/// wait for the session to end, which a clone of its client can put off.
struct SessionLock {
    /// The key of the lock, as SQL.
    key: &'static str,
    /// The session: what a holder runs the statements on that must run only while it holds.
    client: Arc<tokio_postgres::Client>,
    /// Set while the session holds the lock.
    holding: Arc<AtomicBool>,
    /// Set once the session has ended while it held the lock.
    lost: Arc<AtomicBool>,
    /// The runtime the session runs on, which a drop lets go of the lock on.
    runtime: tokio::runtime::Handle,
}

impl SessionLock {
    /// Opens a session of its own for the lock `key`, holding nothing yet, and runs `setup` on it
    /// first unless it is empty. `on_end` hears when the session ends, whether it held the lock
    /// then, and why it ended. The session runs on the current runtime.
    async fn open(
        pg: &tokio_postgres::Config,
        tls: &Tls,
        key: &'static str,
        setup: &str,
        on_end: impl FnOnce(bool, String) + Send + 'static,
    ) -> Result<Self, String> {
        let (holding, lost) = (
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
        );
        let ended = {
            let (holding, lost) = (holding.clone(), lost.clone());
            move |result: Result<(), tokio_postgres::Error>| {
                let held = holding.swap(false, Ordering::SeqCst);
                if held {
                    lost.store(true, Ordering::SeqCst);
                }
                let why = result
                    .err()
                    .map_or_else(|| "it was closed".to_string(), sql);
                on_end(held, why);
            }
        };
        let client = match tls {
            Tls::Rustls(tls) => {
                let (client, connection) = pg.connect(tls.clone()).await.map_err(sql)?;
                tokio::spawn(async move { ended(connection.await) });
                client
            }
            Tls::Plain => {
                let (client, connection) = pg.connect(NoTls).await.map_err(sql)?;
                tokio::spawn(async move { ended(connection.await) });
                client
            }
        };
        if !setup.is_empty() {
            client.batch_execute(setup).await.map_err(sql)?;
        }
        Ok(SessionLock {
            key,
            client: Arc::new(client),
            holding,
            lost,
            runtime: tokio::runtime::Handle::current(),
        })
    }

    /// Takes the lock where no other session holds it, and answers whether this one holds it.
    async fn try_lock(&self) -> Result<bool, String> {
        let held: bool = self
            .client
            .query_one(&format!("SELECT pg_try_advisory_lock({})", self.key), &[])
            .await
            .map_err(sql)?
            .get(0);
        self.holding.store(held, Ordering::SeqCst);
        Ok(held)
    }

    /// Takes the lock, waiting for as long as the session's `lock_timeout` lets it.
    async fn lock(&self) -> Result<(), tokio_postgres::Error> {
        self.client
            .execute(&format!("SELECT pg_advisory_lock({})", self.key), &[])
            .await?;
        self.holding.store(true, Ordering::SeqCst);
        Ok(())
    }

    /// Lets go of the lock on its session, which stays open; nothing where it holds none.
    async fn unlock(&self) -> Result<(), String> {
        if !self.holding.swap(false, Ordering::SeqCst) {
            return Ok(());
        }
        unlock(&self.client, self.key).await
    }

    /// Whether the session still holds the lock, asked of the database: not once the session has
    /// ended or let go, nor where it does not answer within `bound`.
    async fn holds(&self, bound: Duration) -> bool {
        self.holding.load(Ordering::SeqCst)
            && tokio::time::timeout(bound, self.client.simple_query("SELECT 1"))
                .await
                .is_ok_and(|answer| answer.is_ok())
            && self.holding.load(Ordering::SeqCst)
    }

    /// Whether the session ended while it held the lock: the lock is gone.
    fn lost(&self) -> bool {
        self.lost.load(Ordering::SeqCst)
    }

    /// What [`lost`](Self::lost) reads, for a holder that outlives its borrow of the lock.
    fn lost_flag(&self) -> Arc<AtomicBool> {
        self.lost.clone()
    }

    /// The session the lock is held on.
    fn client(&self) -> &Arc<tokio_postgres::Client> {
        &self.client
    }
}

impl Drop for SessionLock {
    /// Lets go of a lock still held on its session, on its runtime, without waiting. The session
    /// ends once that is done, unless a clone of its client keeps it open; its end loses nothing.
    fn drop(&mut self) {
        if !self.holding.swap(false, Ordering::SeqCst) {
            return;
        }
        let (client, key) = (self.client.clone(), self.key);
        self.runtime.spawn(async move {
            if let Err(e) = unlock(&client, key).await {
                tracing::warn!(
                    error = %e,
                    "an advisory lock ({key}) was not let go; it goes when its session ends"
                );
            }
        });
    }
}

/// Lets go of the lock `key` on `client`'s session.
async fn unlock(client: &tokio_postgres::Client, key: &str) -> Result<(), String> {
    client
        .execute(&format!("SELECT pg_advisory_unlock({key})"), &[])
        .await
        .map(drop)
        .map_err(sql)
}

/// How long a dropped database waits for its exclusive lock to be let go before the runtime its
/// session runs on is shut down, which ends the session and the lock with it.
const RELEASE_WAIT: Duration = Duration::from_secs(2);

impl Drop for Database {
    /// Lets go of the exclusive lock before the database's runtime shuts down, so that the next
    /// instance has it at once rather than once the database has ended the session.
    fn drop(&mut self) {
        self.closing.store(true, Ordering::SeqCst);
        if let Some(lock) = self.lock.take() {
            let (sent, released) = std::sync::mpsc::sync_channel(1);
            self.bridge.spawn(async move {
                let _ = sent.send(lock.unlock().await);
            });
            match released.recv_timeout(RELEASE_WAIT) {
                Ok(Ok(())) => {}
                Ok(Err(e)) => tracing::warn!(
                    database = %self.name,
                    error = %e,
                    "the exclusive lock was not let go; it goes when its session ends"
                ),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => tracing::warn!(
                    database = %self.name,
                    "the exclusive lock was not let go within {RELEASE_WAIT:?}; it goes when its \
                     session ends"
                ),
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => tracing::warn!(
                    database = %self.name,
                    "the exclusive lock was not let go, as the database's runtime stopped first; \
                     it goes when its session ends"
                ),
            }
        }
    }
}

/// The exclusive lock, by the key its schema gives it: the key Servers up to 0.7 hold, so such a
/// Server and an instance that must be alone keep each other out.
pub(crate) const EXCLUSIVE_LOCK: &str =
    "hashtextextended('opamp-fleet-server:' || coalesce(current_schema(), ''), 0)";

/// Why an instance that shares the database neither migrates nor starts while another Server
/// holds it alone (SRV-state-stores-contract-pair §22).
const HELD_ALONE_BEFORE_MIGRATING: &str = "another Server holds the database alone — a Server of \
     0.7.1 or earlier, an instance that keeps its blobs as files ([blobs] store = \"fs\") or a CA \
     key in a file ([client_ca] key_file, [enrolment] bootstrap_ca_key_file), or a `server-ha \
     migrate-to-postgres` or `server-ha blobs-to-s3` still running; stop the instance, or let the \
     command finish, before this one starts, which changed nothing in the database";

/// The lock of the blob store (SRV-state-stores-contract-pair §14), by the key
/// its schema gives it: a sweep or a staging cleanup holds it alone, an upload shared in the
/// transaction that checks its blob and writes its entry, and `server-ha blobs-to-s3` alone for its
/// run.
pub(crate) const BLOB_LOCK: &str =
    "hashtextextended('opamp-fleet-server-blobs:' || coalesce(current_schema(), ''), 0)";

/// The name of [`BLOB_LOCK`] in what an operator reads.
const BLOB_LOCK_NAME: &str = "the blob store's lock (opamp-fleet-server-blobs)";

/// How long a sweep waits for [`BLOB_LOCK`]; an upload waits the session's `lock_timeout`.
pub(crate) const SWEEP_WAIT: Duration = Duration::from_secs(60);

/// The lock a migration of the schema holds for its transaction.
pub(crate) const MIGRATION_LOCK: &str =
    "hashtextextended('opamp-fleet-server-schema:' || coalesce(current_schema(), ''), 0)";

/// Why every call is refused once the lock's connection has ended.
fn lost_lock(name: &str) -> String {
    format!(
        "this Server lost its lock on the {name} — another instance may hold it now (SRV-state-stores-contract-pair \
         §23), so this one writes nothing more; restart it once the database answers"
    )
}

/// `work`, or an error once `bound` has passed without its answer. What it left unfinished is
/// dropped: a transaction not committed is rolled back by the database.
async fn bounded<T>(
    bound: Duration,
    work: impl Future<Output = Result<T, String>>,
) -> Result<T, String> {
    tokio::time::timeout(bound, work).await.unwrap_or_else(|_| {
        Err(format!(
            "no answer within {} ms — the database or the network to it does not answer",
            bound.as_millis()
        ))
    })
}

/// A pooled connection or a transaction on one, whose statements are prepared once per
/// connection and kept: a statement run again is bound and executed in one round trip, not
/// prepared again first.
pub(crate) trait Cached: Sync {
    /// Like `execute`, its statement prepared once per connection.
    fn execute(
        &self,
        sql: &str,
        params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
    ) -> impl Future<Output = Result<u64, tokio_postgres::Error>> + Send;

    /// Like `query`, its statement prepared once per connection.
    fn query(
        &self,
        sql: &str,
        params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
    ) -> impl Future<Output = Result<Vec<tokio_postgres::Row>, tokio_postgres::Error>> + Send;

    /// Like `query_one`, its statement prepared once per connection.
    fn query_one(
        &self,
        sql: &str,
        params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
    ) -> impl Future<Output = Result<tokio_postgres::Row, tokio_postgres::Error>> + Send;

    /// Like `query_opt`, its statement prepared once per connection.
    fn query_opt(
        &self,
        sql: &str,
        params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
    ) -> impl Future<Output = Result<Option<tokio_postgres::Row>, tokio_postgres::Error>> + Send;

    /// Like `batch_execute`: the simple protocol, one round trip, nothing prepared.
    fn batch_execute(
        &self,
        sql: &str,
    ) -> impl Future<Output = Result<(), tokio_postgres::Error>> + Send;
}

/// Implements [`Cached`] for a type of `deadpool_postgres` that has `prepare_cached`.
macro_rules! cached {
    ($type:ty) => {
        impl Cached for $type {
            async fn execute(
                &self,
                sql: &str,
                params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
            ) -> Result<u64, tokio_postgres::Error> {
                let statement = self.prepare_cached(sql).await?;
                deadpool_postgres::GenericClient::execute(self, &statement, params).await
            }
            async fn query(
                &self,
                sql: &str,
                params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
            ) -> Result<Vec<tokio_postgres::Row>, tokio_postgres::Error> {
                let statement = self.prepare_cached(sql).await?;
                deadpool_postgres::GenericClient::query(self, &statement, params).await
            }
            async fn query_one(
                &self,
                sql: &str,
                params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
            ) -> Result<tokio_postgres::Row, tokio_postgres::Error> {
                let statement = self.prepare_cached(sql).await?;
                deadpool_postgres::GenericClient::query_one(self, &statement, params).await
            }
            async fn query_opt(
                &self,
                sql: &str,
                params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
            ) -> Result<Option<tokio_postgres::Row>, tokio_postgres::Error> {
                let statement = self.prepare_cached(sql).await?;
                deadpool_postgres::GenericClient::query_opt(self, &statement, params).await
            }
            async fn batch_execute(&self, sql: &str) -> Result<(), tokio_postgres::Error> {
                deadpool_postgres::GenericClient::batch_execute(self, sql).await
            }
        }
    };
}

cached!(deadpool_postgres::Object);
cached!(deadpool_postgres::Transaction<'_>);

/// Implements [`Cached`] for a connection of `tokio_postgres` outside the pool — one a lock or a
/// migration holds alone — whose statements are prepared each time they run.
macro_rules! uncached {
    ($type:ty) => {
        impl Cached for $type {
            async fn execute(
                &self,
                sql: &str,
                params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
            ) -> Result<u64, tokio_postgres::Error> {
                tokio_postgres::GenericClient::execute(self, sql, params).await
            }
            async fn query(
                &self,
                sql: &str,
                params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
            ) -> Result<Vec<tokio_postgres::Row>, tokio_postgres::Error> {
                tokio_postgres::GenericClient::query(self, sql, params).await
            }
            async fn query_one(
                &self,
                sql: &str,
                params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
            ) -> Result<tokio_postgres::Row, tokio_postgres::Error> {
                tokio_postgres::GenericClient::query_one(self, sql, params).await
            }
            async fn query_opt(
                &self,
                sql: &str,
                params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
            ) -> Result<Option<tokio_postgres::Row>, tokio_postgres::Error> {
                tokio_postgres::GenericClient::query_opt(self, sql, params).await
            }
            async fn batch_execute(&self, sql: &str) -> Result<(), tokio_postgres::Error> {
                tokio_postgres::GenericClient::batch_execute(self, sql).await
            }
        }
    };
}

uncached!(tokio_postgres::Client);
uncached!(tokio_postgres::Transaction<'_>);

/// A pooled connection, or why there is none: a database lost while the Server runs fails the
/// calls that need it (SRV-state-stores-contract-pair §24).
///
/// # Errors
/// Returns an error when no connection can be had within the pool's timeouts.
pub(crate) async fn client(pool: &Pool) -> Result<Object, String> {
    pool.get()
        .await
        .map_err(|e| format!("cannot reach the database: {e}"))
}

/// A transaction on `client` that reads one committed state of the database and writes nothing, a
/// read-only `REPEATABLE READ` one: the statements of a read in it see no commit made between them,
/// such as an Agent's row without its presence, or a Package's entry without the Package. Every
/// read of several statements that must agree is read in one.
pub(crate) async fn snapshot(
    client: &mut Object,
) -> Result<deadpool_postgres::Transaction<'_>, String> {
    client
        .build_transaction()
        .isolation_level(tokio_postgres::IsolationLevel::RepeatableRead)
        .read_only(true)
        .start()
        .await
        .map_err(sql)
}

/// [`client`] for a creation of an Agent's record, which waits for a pooled connection up to the
/// bound of its whole call, [`CALL_TIMEOUT`], rather than [`WAIT_TIMEOUT`]: a new Agent is not
/// answered `Unavailable` while the calls of a connecting fleet hold every connection for a few
/// seconds (SRV-state-stores-contract-pair §24).
pub(crate) async fn creating_client(pool: &Pool) -> Result<Object, String> {
    let mut timeouts = pool.timeouts();
    timeouts.wait = Some(CALL_TIMEOUT);
    pool.timeout_get(&timeouts)
        .await
        .map_err(|e| format!("cannot reach the database: {e}"))
}

/// A database error as text: the server's own message where it sent one.
pub(crate) fn sql(error: tokio_postgres::Error) -> String {
    match error.as_db_error() {
        // The detail names the row a constraint refused, such as the key two rows share.
        Some(db) => match db.detail() {
            Some(detail) => format!(
                "{}: {} ({}): {detail}",
                db.severity(),
                db.message(),
                db.code().code()
            ),
            None => format!("{}: {} ({})", db.severity(), db.message(), db.code().code()),
        },
        None => match std::error::Error::source(&error) {
            Some(source) => format!("{error}: {source}"),
            None => error.to_string(),
        },
    }
}

/// A fresh origin for the notifications of one open database: 16 random bytes, hex.
fn new_origin() -> Result<String, String> {
    let mut bytes = [0u8; 16];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut bytes)
        .map_err(|_| "no randomness for the origin of the notifications".to_string())?;
    Ok(hex::encode(bytes))
}

/// The connection's settings, every one from `[database.postgres]`
/// (SRV-state-stores-contract-pair §24) — nothing from the environment, and nothing from a
/// connection string. `schema`, when named, is the only schema the connection sees.
fn pg_config(
    config: &PostgresConfig,
    password: &str,
    schema: Option<&str>,
) -> tokio_postgres::Config {
    let mut pg = tokio_postgres::Config::new();
    pg.host(&config.host)
        .port(config.port)
        .dbname(&config.dbname)
        .user(&config.user)
        .password(password)
        .application_name(APPLICATION_NAME)
        .connect_timeout(CONNECT_TIMEOUT)
        .keepalives(true)
        .keepalives_idle(KEEPALIVES_IDLE)
        .keepalives_interval(KEEPALIVES_INTERVAL)
        .keepalives_retries(KEEPALIVES_RETRIES)
        .ssl_mode(if config.tls {
            SslMode::Require
        } else {
            SslMode::Disable
        });
    match schema {
        Some(schema) => pg.options(format!("{SESSION_TIMEOUTS} -c search_path={schema}")),
        None => pg.options(SESSION_TIMEOUTS),
    };
    pg
}

/// The TLS client of SRV-state-stores-contract-pair §24: TLS 1.3 on *ring* alone, the database's
/// certificate verified against the public roots, or against the roots of `ca_file` alone when it
/// names one, and its host name checked by rustls. `None` — plaintext — only where `tls = false`,
/// which the configuration allows on a loopback IP literal alone.
fn tls(config: &PostgresConfig) -> Result<Tls, String> {
    if !config.tls {
        return Ok(Tls::Plain);
    }
    let roots = match &config.ca_file {
        Some(path) => ca_roots(path)?,
        None => rustls::RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        },
    };
    let client = hivevm_tls::client_builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(Tls::Rustls(MakeRustlsConnect::new(client)))
}

/// The roots of `[database.postgres] ca_file`.
fn ca_roots(path: &Path) -> Result<rustls::RootCertStore, String> {
    let named = |e: String| format!("[database.postgres] ca_file {}: {e}", path.display());
    let pem = std::fs::read(path).map_err(|e| named(e.to_string()))?;
    let mut roots = rustls::RootCertStore::empty();
    for certificate in hivevm_tls::certificates(&pem)
        .map_err(|e| fleet_server::trust::error::with_causes(&e))
        .map_err(|e| named(e.to_string()))?
    {
        roots.add(certificate).map_err(|e| named(e.to_string()))?;
    }
    if roots.is_empty() {
        return Err(named("holds no certificate".to_string()));
    }
    Ok(roots)
}

/// One connection outside the pool, its task on the current runtime: what the tests reach the
/// database with past every adapter.
#[cfg(test)]
async fn connect(pg: &tokio_postgres::Config, tls: &Tls) -> Result<tokio_postgres::Client, String> {
    match tls {
        Tls::Rustls(tls) => {
            let (client, connection) = pg.connect(tls.clone()).await.map_err(sql)?;
            tokio::spawn(drive(connection));
            Ok(client)
        }
        Tls::Plain => {
            let (client, connection) = pg.connect(NoTls).await.map_err(sql)?;
            tokio::spawn(drive(connection));
            Ok(client)
        }
    }
}

/// Drives one connection until it ends, saying why when it ends in an error.
#[cfg(test)]
async fn drive<C>(connection: C)
where
    C: Future<Output = Result<(), tokio_postgres::Error>>,
{
    if let Err(e) = connection.await {
        tracing::warn!(error = %sql(e), "a connection to the database ended");
    }
}

/// An unsigned integer as the `bigint` that keeps it, its bits unchanged, so every value
/// round-trips.
pub(crate) fn signed(value: u64) -> i64 {
    value.cast_signed()
}

/// The unsigned integer a `bigint` keeps.
pub(crate) fn unsigned(value: i64) -> u64 {
    value.cast_unsigned()
}

#[cfg(test)]
pub mod testing {
    //! The database the PostgreSQL tests run against (SRV-state-stores-contract-pair §25): the one
    //! the `FLEET_TEST_POSTGRES_*` variables name, never one the tests start. Each test works in a
    //! schema of its own and drops it afterwards.

    use std::sync::Arc;

    use super::*;

    /// The digest a row of `agents` holds of the columns its derived ones come from, as SQL.
    pub const STAMP: &str = super::schema::stamp!();

    /// The bound of each call on a database, unless a test bounds it otherwise
    /// ([`Database::bound_calls_by`]).
    pub const CALL_TIMEOUT: Duration = super::CALL_TIMEOUT;

    /// Has the pool of `database` hold three idle connections, so the call after one that lost its
    /// answer is not queued behind that call's commit on its connection.
    pub fn spare_connections(database: &Database) {
        database
            .run(|pool| async move {
                let held = (
                    super::client(&pool).await?,
                    super::client(&pool).await?,
                    super::client(&pool).await?,
                );
                drop(held);
                Ok(())
            })
            .expect("three connections");
    }

    /// One test's schema in the named database, dropped with it.
    pub struct TestDatabase {
        pub config: PostgresConfig,
        pub schema: String,
        /// Released once the schema is dropped.
        _slot: Slot,
    }

    /// How many test threads work in a schema at once. A test's databases, listening connections
    /// and racers hold several connections, and the test database, like CI's, admits 100 (three of
    /// them reserved), so the tests the harness would otherwise run at once, one per core, beside
    /// another suite on the same database, can exhaust it or wait out its `lock_timeout`.
    const SCHEMAS_AT_ONCE: usize = 8;

    /// The places taken, and the wake-up of a test that waits for one.
    static SLOTS: (std::sync::Mutex<usize>, std::sync::Condvar) =
        (std::sync::Mutex::new(0), std::sync::Condvar::new());

    std::thread_local! {
        /// The schemas this thread works in: a test that opens a second one keeps its place
        /// rather than wait for another, which could wait for ever.
        static HELD: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// One of the [`SCHEMAS_AT_ONCE`] places a test thread works in, held until the schema that
    /// took it is dropped; a further schema of the same thread takes none.
    struct Slot {
        took: bool,
    }

    /// How long a test waits for a place before it fails: far past the longest a test of this
    /// crate holds one, so only a wait that cannot end reaches it.
    const SLOT_WAIT: std::time::Duration = std::time::Duration::from_secs(300);

    impl Slot {
        /// Waits until fewer than [`SCHEMAS_AT_ONCE`] test threads work in a schema, and takes a
        /// place, unless this thread holds one. A thread a test spawned, which the harness does
        /// not name, is refused at once: it would wait for a place beside the one its test holds,
        /// for ever once every place is taken.
        fn take() -> Slot {
            let took = HELD.get() == 0;
            if took {
                assert!(
                    std::thread::current().name().is_some(),
                    "a test schema is opened on a thread the test spawned: it takes one of the \
                     SCHEMAS_AT_ONCE ({SCHEMAS_AT_ONCE}) places beside any its test holds and \
                     can wait for it for ever — open it on the test's own thread"
                );
                let (taken, freed) = &SLOTS;
                let (mut taken, waited) = freed
                    .wait_timeout_while(
                        taken
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner),
                        SLOT_WAIT,
                        |taken| *taken >= SCHEMAS_AT_ONCE,
                    )
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if waited.timed_out() {
                    // Released first, so the failure poisons no lock the next test takes.
                    drop(taken);
                    panic!(
                    "no place among the SCHEMAS_AT_ONCE ({SCHEMAS_AT_ONCE}) test schemas came free \
                     within {SLOT_WAIT:?}"
                    );
                }
                *taken += 1;
            }
            HELD.set(HELD.get() + 1);
            Slot { took }
        }
    }

    impl Drop for Slot {
        fn drop(&mut self) {
            HELD.set(HELD.get().saturating_sub(1));
            if self.took {
                let (taken, freed) = &SLOTS;
                *taken
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) -= 1;
                freed.notify_one();
            }
        }
    }

    impl TestDatabase {
        /// The database the variables name, in a fresh schema; `None`, said aloud, where none is
        /// named. `FLEET_TEST_POSTGRES_CA_FILE` asks for TLS against that root; without it, the
        /// connection is plaintext, which the configuration allows to a loopback IP literal alone.
        pub fn named() -> Option<Self> {
            let variable = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
            let (Some(host), Some(dbname), Some(user), Some(password_file)) = (
                variable("FLEET_TEST_POSTGRES_HOST"),
                variable("FLEET_TEST_POSTGRES_DBNAME"),
                variable("FLEET_TEST_POSTGRES_USER"),
                variable("FLEET_TEST_POSTGRES_PASSWORD_FILE"),
            ) else {
                fleet_server::test_support::skipped(
                    "postgres",
                    "skipped: no PostgreSQL is named — set FLEET_TEST_POSTGRES_HOST, \
                     FLEET_TEST_POSTGRES_PORT, FLEET_TEST_POSTGRES_DBNAME, \
                     FLEET_TEST_POSTGRES_USER and FLEET_TEST_POSTGRES_PASSWORD_FILE to run the \
                     PostgreSQL store's tests",
                );
                return None;
            };
            let ca_file = variable("FLEET_TEST_POSTGRES_CA_FILE").map(Into::into);
            let config = PostgresConfig {
                host,
                port: variable("FLEET_TEST_POSTGRES_PORT")
                    .map_or(5432, |port| port.parse().expect("FLEET_TEST_POSTGRES_PORT")),
                dbname,
                user,
                password_file: password_file.into(),
                tls: ca_file.is_some(),
                pool_size: fleet_server::stores::sections::DEFAULT_POOL_SIZE,
                ca_file,
            };
            let mut random = [0u8; 8];
            ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut random)
                .expect("random");
            let test = TestDatabase {
                config,
                schema: format!("fleet_test_{}", hex::encode(random)),
                _slot: Slot::take(),
            };
            test.admin(&format!("CREATE SCHEMA {}", test.schema));
            Some(test)
        }

        /// The settings again, as a second Server start would read them.
        pub fn config(&self) -> PostgresConfig {
            PostgresConfig {
                host: self.config.host.clone(),
                port: self.config.port,
                dbname: self.config.dbname.clone(),
                user: self.config.user.clone(),
                password_file: self.config.password_file.clone(),
                ca_file: self.config.ca_file.clone(),
                tls: self.config.tls,
                pool_size: self.config.pool_size,
            }
        }

        /// A Server's database in this schema, its schema applied.
        pub fn open(&self) -> Arc<Database> {
            Database::open(
                &self.config,
                Opening {
                    exclusive: Exclusive::Alone("the test".to_string()),
                    schema: Some(&self.schema),
                    ..Opening::default()
                },
            )
            .expect("open the test database")
        }

        /// Runs `statements` in this schema, past every adapter.
        pub fn sql(&self, statements: &str) {
            self.admin(&format!("SET search_path = {};\n{statements}", self.schema));
        }

        /// Adds back the columns of the contract pair, which migration 20 dropped, as every
        /// release before it left them: a test of a migration that moved them out starts from
        /// such a database.
        pub fn with_the_contract_pair(&self) {
            self.sql(
                "ALTER TABLE deployments ADD COLUMN packages json NOT NULL DEFAULT '[]', \
                 ADD COLUMN configurations text[] NOT NULL DEFAULT '{}'; \
                 ALTER TABLE hosts ADD COLUMN instance_uids text[] NOT NULL DEFAULT '{}'",
            );
        }

        /// What [`sql`](Self::sql) runs, as a function another thread or a store's hook may own.
        pub fn sql_runner(&self) -> impl Fn(&str) + Send + Sync + 'static {
            let (pg, tls) = self.admin_connection();
            let schema = self.schema.clone();
            move |statements: &str| {
                let (pg, tls) = (pg.clone(), tls.clone());
                let statements = format!("SET search_path = {schema};\n{statements}");
                Bridge::new("records-test")
                    .expect("runtime")
                    .run(async move {
                        let client = connect(&pg, &tls).await?;
                        client.batch_execute(&statements).await.map_err(sql)
                    })
                    .expect("run on the test database");
            }
        }

        /// Makes every insert or update of `table` whose new row meets `condition` fail, as a
        /// write the database refuses part-way through a call: the failure the "fails part-way"
        /// tests inject. [`mend`](Self::mend) takes it away.
        pub fn refuse(&self, table: &str, condition: &str) {
            self.sql(&format!(
                "CREATE OR REPLACE FUNCTION fleet_test_refuse() RETURNS trigger \
                 LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'refused by the test'; END $$; \
                 CREATE TRIGGER fleet_test_refuse BEFORE INSERT OR UPDATE ON {table} \
                 FOR EACH ROW WHEN ({condition}) EXECUTE FUNCTION fleet_test_refuse();"
            ));
        }

        /// Takes away what [`refuse`](Self::refuse) put on `table`.
        pub fn mend(&self, table: &str) {
            self.sql(&format!("DROP TRIGGER fleet_test_refuse ON {table}"));
        }

        /// Makes the commit of the next `times` transactions that insert or update a row of
        /// `table` fail, after every statement of theirs succeeded: a deferred constraint trigger
        /// that raises at the commit, as a commit the database refuses at its end. The count is a
        /// sequence, which a rollback does not take back.
        pub fn fail_commits(&self, table: &str, times: u32) {
            let schema = &self.schema;
            self.sql(&format!(
                "CREATE SEQUENCE fleet_test_commits; \
                 CREATE OR REPLACE FUNCTION fleet_test_fail_commit() RETURNS trigger \
                 LANGUAGE plpgsql AS $$ BEGIN \
                 IF nextval('{schema}.fleet_test_commits') <= {times} THEN \
                 RAISE EXCEPTION 'the commit is refused by the test'; END IF; \
                 RETURN NULL; END $$; \
                 CREATE CONSTRAINT TRIGGER fleet_test_fail_commit AFTER INSERT OR UPDATE ON {table} \
                 DEFERRABLE INITIALLY DEFERRED FOR EACH ROW \
                 EXECUTE FUNCTION fleet_test_fail_commit();"
            ));
        }

        /// The rows `query` answers in this schema, each column as text.
        pub fn rows(&self, query: &str) -> Vec<Vec<Option<String>>> {
            let (pg, tls) = self.admin_connection();
            let query = format!("SET search_path = {};", self.schema) + query;
            Bridge::new("records-test")
                .expect("runtime")
                .run(async move {
                    let client = connect(&pg, &tls).await?;
                    let messages = client.simple_query(&query).await.map_err(sql)?;
                    Ok::<_, String>(
                        messages
                            .into_iter()
                            .filter_map(|message| match message {
                                tokio_postgres::SimpleQueryMessage::Row(row) => Some(
                                    (0..row.len())
                                        .map(|i| row.get(i).map(str::to_string))
                                        .collect(),
                                ),
                                _ => None,
                            })
                            .collect(),
                    )
                })
                .expect("query")
        }

        /// Holds every write of an Agent's assignment open, mid-transaction, at a gate the test
        /// opens: a rollout then holds what it holds until its commit for as long as the test
        /// needs. Advisory locks span the database, every test's schema, so each test names a
        /// `key` of its own.
        pub fn hold_assignment_writes(&self, key: i64) -> Gate {
            self.sql(&format!(
                "CREATE FUNCTION fleet_test_hold() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN \
                     PERFORM pg_advisory_lock_shared({key}); \
                     PERFORM pg_advisory_unlock_shared({key}); RETURN NULL; END $$; \
                 CREATE TRIGGER fleet_test_hold AFTER UPDATE OF deployment ON agents \
                     FOR EACH ROW EXECUTE FUNCTION fleet_test_hold();"
            ));
            self.gate(key)
        }

        /// Stores an empty Deployment of each of `names`: what a rollout through it needs stored.
        pub fn store_deployments(&self, names: &[&str]) {
            for name in names {
                self.sql(&format!(
                    "INSERT INTO deployments (name, selector) \
                     VALUES ('{name}', '{{}}') ON CONFLICT DO NOTHING"
                ));
            }
        }

        /// Whether a session waits for the blob store's lock of this schema.
        pub fn waits_for_the_blob_lock(&self) -> bool {
            !self
                .rows(&format!(
                    "SELECT 1 FROM pg_locks, (SELECT {} AS key) k \
                     WHERE locktype = 'advisory' AND NOT granted \
                     AND classid = ((k.key >> 32) & 4294967295)::oid \
                     AND objid = (k.key & 4294967295)::oid",
                    super::BLOB_LOCK
                ))
                .is_empty()
        }

        /// Returns once no session holds this schema's exclusive lock. A handle that must be alone
        /// lets go of it as it is dropped, but one whose let-go the database did not answer in
        /// time only when the database has ended its session: what a test waits for before an
        /// instance that shares the database opens, which the held lock would refuse.
        pub fn wait_until_none_holds_it_alone(&self) {
            self.once(&format!(
                "SELECT 'free' WHERE NOT EXISTS (SELECT 1 FROM pg_locks, (SELECT {} AS key) k \
                 WHERE locktype = 'advisory' AND granted AND mode = 'ExclusiveLock' \
                 AND database = (SELECT oid FROM pg_database WHERE datname = current_database()) \
                 AND classid = ((k.key >> 32) & 4294967295)::oid \
                 AND objid = (k.key & 4294967295)::oid AND objsubid = 1)",
                super::EXCLUSIVE_LOCK
            ));
        }

        /// An instance's database that shares this schema, opened once no session holds the
        /// schema alone ([`wait_until_none_holds_it_alone`](Self::wait_until_none_holds_it_alone)).
        pub fn shared(&self) -> Arc<Database> {
            self.wait_until_none_holds_it_alone();
            Database::open(
                &self.config,
                Opening {
                    schema: Some(&self.schema),
                    ..Opening::default()
                },
            )
            .expect("open the test database shared")
        }

        /// [`shared`](Self::shared), its every call bounded by `bound`: an instance whose call
        /// can lose its answer while the commit it sent is held.
        /// The schema is applied first on a handle of the usual bound, so a database slowed by the
        /// tests beside this one does not fail the migration on the short bound.
        pub fn shared_within(&self, bound: std::time::Duration) -> Arc<Database> {
            drop(self.shared());
            Database::open(
                &self.config,
                Opening {
                    schema: Some(&self.schema),
                    migrations: None,
                    bound,
                    ..Opening::default()
                },
            )
            .expect("open the test database shared")
        }

        /// Holds the commit of every transaction that writes a row of `table` at a gate the test
        /// opens: a deferred trigger takes the advisory lock `key` once every statement is done, so
        /// the call that commits loses its answer to its bound and the commit lands once the gate
        /// opens. The wait sets the session's `lock_timeout` aside, so the session's
        /// `statement_timeout` alone bounds how long it is held.
        pub fn hold_commits(&self, table: &str, key: i64) -> Gate {
            self.sql(&format!(
                "CREATE FUNCTION fleet_test_hold_commit_{table}() RETURNS trigger \
                     LANGUAGE plpgsql AS $$ BEGIN \
                     PERFORM set_config('lock_timeout', '0', true); \
                     PERFORM pg_advisory_lock_shared({key}); \
                     PERFORM pg_advisory_unlock_shared({key}); RETURN NULL; END $$; \
                 CREATE CONSTRAINT TRIGGER fleet_test_hold_commit AFTER INSERT OR UPDATE OR DELETE \
                     ON {table} DEFERRABLE INITIALLY DEFERRED FOR EACH ROW \
                     EXECUTE FUNCTION fleet_test_hold_commit_{table}();"
            ));
            self.gate(key)
        }

        /// Whether a session waits for the advisory lock `key`, as one held by
        /// [`hold_commits`](Self::hold_commits) does.
        pub fn waits_for(&self, key: i64) -> bool {
            !self
                .rows(&format!(
                    "SELECT 1 FROM pg_locks WHERE locktype = 'advisory' AND NOT granted \
                     AND classid = (({key}::bigint >> 32) & 4294967295)::oid \
                     AND objid = ({key}::bigint & 4294967295)::oid"
                ))
                .is_empty()
        }

        /// Whether another session can take the advisory lock `key`, SQL in this schema, at once:
        /// the asking session takes it if it can, and lets go of it again.
        pub fn lock_is_free(&self, key: &str) -> bool {
            self.rows(&format!(
                "SELECT CASE WHEN pg_try_advisory_lock({key}) THEN pg_advisory_unlock({key}) \
                 ELSE false END"
            ))[0][0]
                .as_deref()
                == Some("t")
        }

        /// Ends, from the database's side, the session that holds the advisory lock `key`, SQL in
        /// this schema, as a restart or an operator would end it, and returns once it has ended.
        pub fn end_the_holder_of(&self, key: &str) {
            let ended = self.rows(&format!(
                "SELECT pg_terminate_backend(pid, 10000) FROM pg_locks, (SELECT {key} AS key) k \
                 WHERE locktype = 'advisory' AND granted \
                 AND database = (SELECT oid FROM pg_database WHERE datname = current_database()) \
                 AND classid = ((k.key >> 32) & 4294967295)::oid \
                 AND objid = (k.key & 4294967295)::oid AND objsubid = 1"
            ));
            assert_eq!(ended.len(), 1, "one session holds the lock: {ended:?}");
            assert_eq!(ended[0][0].as_deref(), Some("t"), "the session ended");
        }

        /// How many sessions other than the asking one meet `condition`, a condition on
        /// `pg_stat_activity`, among those that hold or wait for a lock on a table of this schema.
        /// The tests share one database, so a session of another test's schema, such as one held
        /// at a gate of its own in the same statement, counts for none of this test's waits.
        pub fn sessions(&self, condition: &str) -> usize {
            self.rows(&format!(
                "SELECT 1 FROM pg_stat_activity WHERE pid <> pg_backend_pid() \
                 AND pid IN (SELECT l.pid FROM pg_locks l JOIN pg_class c ON c.oid = l.relation \
                 WHERE l.database = (SELECT oid FROM pg_database WHERE datname = current_database()) \
                 AND c.relnamespace = current_schema()::regnamespace) AND ({condition})"
            ))
            .len()
        }

        /// The first column of the first row `query` answers, once it answers one; a test fails
        /// after 30 seconds without.
        pub fn once(&self, query: &str) -> String {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
            loop {
                if let Some(found) = self.rows(query).first().and_then(|row| row[0].clone()) {
                    break found;
                }
                assert!(std::time::Instant::now() < deadline, "never: {query}");
            }
        }

        fn admin_connection(&self) -> (tokio_postgres::Config, Tls) {
            let password = fleet_server::trust::sections::read_secret_file(
                "password_file",
                &self.config.password_file,
            )
            .expect("the test database's password");
            (
                pg_config(&self.config, &password, None),
                tls(&self.config).expect("tls"),
            )
        }

        /// Runs `statements` in a transaction on a session of its own, in the test's schema, and
        /// holds the transaction open, with the locks it took, until the [`Gate`] is opened or
        /// dropped, then rolls it back.
        pub fn hold(&self, statements: &str) -> Gate {
            let (pg, tls) = self.admin_connection();
            let statements = format!("SET search_path = {};\nBEGIN;\n{statements}", self.schema);
            let (open, opened) = std::sync::mpsc::channel::<()>();
            let (held, holds) = std::sync::mpsc::channel::<()>();
            let thread = std::thread::spawn(move || {
                Bridge::new("records-test-hold")
                    .expect("runtime")
                    .run(async move {
                        let client = connect(&pg, &tls).await?;
                        client.batch_execute(&statements).await.map_err(sql)?;
                        let _ = held.send(());
                        let _ = tokio::task::spawn_blocking(move || opened.recv()).await;
                        client.batch_execute("ROLLBACK").await.map_err(sql)?;
                        drop(client);
                        Ok::<_, String>(())
                    })
                    .expect("the hold");
            });
            holds.recv().expect("the hold is held");
            Gate {
                open,
                thread: Some(thread),
            }
        }

        /// Holds the advisory lock `key` on a session of its own until the [`Gate`] is opened or
        /// dropped: a trigger that takes it holds another connection's write open, mid-transaction,
        /// for as long as the test needs, with no timing.
        pub fn gate(&self, key: i64) -> Gate {
            let (pg, tls) = self.admin_connection();
            let (open, opened) = std::sync::mpsc::channel::<()>();
            let (held, holds) = std::sync::mpsc::channel::<()>();
            let thread = std::thread::spawn(move || {
                Bridge::new("records-test-gate")
                    .expect("runtime")
                    .run(async move {
                        let client = connect(&pg, &tls).await?;
                        client
                            .execute("SELECT pg_advisory_lock($1)", &[&key])
                            .await
                            .map_err(sql)?;
                        let _ = held.send(());
                        let _ = tokio::task::spawn_blocking(move || opened.recv()).await;
                        // Let go here, not by the session's end, which comes some time after the
                        // connection is dropped.
                        client
                            .execute("SELECT pg_advisory_unlock($1)", &[&key])
                            .await
                            .map_err(sql)?;
                        drop(client);
                        Ok::<_, String>(())
                    })
                    .expect("the gate");
            });
            holds.recv().expect("the gate is held");
            Gate {
                open,
                thread: Some(thread),
            }
        }

        /// Locks `table` against every read, on a session of its own, in a transaction that runs
        /// `writes` and commits once the [`Gate`] is opened or dropped: a read that reaches the
        /// table waits until then, and finds what `writes` committed unless it reads in a snapshot
        /// taken before.
        pub fn hold_reads(&self, table: &str, writes: &str) -> Gate {
            let (pg, tls) = self.admin_connection();
            let lock = format!(
                "SET search_path = {}; SET idle_in_transaction_session_timeout = '60s'; \
                 BEGIN; LOCK TABLE {table} IN ACCESS EXCLUSIVE MODE",
                self.schema
            );
            let commit = format!("{writes}; COMMIT");
            let (open, opened) = std::sync::mpsc::channel::<()>();
            let (held, holds) = std::sync::mpsc::channel::<()>();
            let thread = std::thread::spawn(move || {
                Bridge::new("records-test-hold-reads")
                    .expect("runtime")
                    .run(async move {
                        let client = connect(&pg, &tls).await?;
                        client.batch_execute(&lock).await.map_err(sql)?;
                        let _ = held.send(());
                        let _ = tokio::task::spawn_blocking(move || opened.recv()).await;
                        client.batch_execute(&commit).await.map_err(sql)?;
                        drop(client);
                        Ok::<_, String>(())
                    })
                    .expect("the held reads");
            });
            holds.recv().expect("the reads are held");
            Gate {
                open,
                thread: Some(thread),
            }
        }

        fn admin(&self, statements: &str) {
            let (pg, tls) = self.admin_connection();
            let statements = statements.to_string();
            Bridge::new("records-test")
                .expect("runtime")
                .run(async move {
                    let client = connect(&pg, &tls).await?;
                    client.batch_execute(&statements).await.map_err(sql)
                })
                .expect("run on the test database");
        }
    }

    /// An advisory lock a test holds; see [`TestDatabase::gate`].
    pub struct Gate {
        open: std::sync::mpsc::Sender<()>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl Gate {
        /// Lets go of the lock, and returns once it is let go.
        pub fn open(mut self) {
            self.release();
        }

        fn release(&mut self) {
            let _ = self.open.send(());
            if let Some(thread) = self.thread.take() {
                thread.join().expect("the gate's thread");
            }
        }
    }

    impl Drop for Gate {
        fn drop(&mut self) {
            self.release();
        }
    }

    impl Drop for TestDatabase {
        fn drop(&mut self) {
            self.admin(&format!("DROP SCHEMA IF EXISTS {} CASCADE", self.schema));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::TestDatabase;
    use super::*;
    use crate::stores::postgres::lease::Terms;

    fn config(host: &str, tls: bool) -> PostgresConfig {
        PostgresConfig {
            host: host.to_string(),
            port: 5432,
            dbname: "fleet".to_string(),
            user: "fleet".to_string(),
            password_file: "/nonexistent".into(),
            ca_file: None,
            tls,
            pool_size: fleet_server::stores::sections::DEFAULT_POOL_SIZE,
        }
    }

    /// The marker that makes [`pg_variables_child`] check the environment it was started with.
    const CHILD: &str = "FLEET_TEST_PG_VARIABLES_CHILD";

    /// `PGHOST`, `PGSSLMODE` and their kin, set in the Server's environment, change neither the
    /// database nor whether plaintext is allowed: the connection is built from
    /// `[database.postgres]` alone (SRV-state-stores-contract-pair §24). The environment is the
    /// real one of a child process.
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn pg_variables_change_neither_the_database_nor_plaintext() {
        let output = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args([
                &fleet_server::test_support::test_path!(pg_variables_child),
                "--exact",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env("PGHOST", "203.0.113.9")
            .env("PGHOSTADDR", "203.0.113.9")
            .env("PGPORT", "6543")
            .env("PGDATABASE", "elsewhere")
            .env("PGUSER", "elsewhere")
            .env("PGPASSWORD", "elsewhere")
            .env("PGSSLMODE", "disable")
            .env("PGOPTIONS", "-c search_path=elsewhere")
            .output()
            .expect("run the child");
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && stdout.contains("1 passed"),
            "{stdout}\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    /// The child of [`pg_variables_change_neither_the_database_nor_plaintext`]; it passes
    /// trivially when run by itself.
    #[test]
    fn pg_variables_child() {
        if std::env::var_os(CHILD).is_none() {
            return;
        }
        let pg = pg_config(&config("db.example", true), "secret", None);
        assert_eq!(
            pg.get_hosts(),
            [tokio_postgres::config::Host::Tcp("db.example".to_string())]
        );
        assert!(pg.get_hostaddrs().is_empty());
        assert_eq!(pg.get_ports(), [5432]);
        assert_eq!(pg.get_dbname(), Some("fleet"));
        assert_eq!(pg.get_user(), Some("fleet"));
        assert_eq!(pg.get_password(), Some(b"secret".as_slice()));
        assert_eq!(pg.get_ssl_mode(), SslMode::Require);
        assert_eq!(pg.get_options(), Some(SESSION_TIMEOUTS), "ours alone");
        assert!(matches!(
            tls(&config("db.example", true)),
            Ok(Tls::Rustls(_))
        ));
    }

    /// Without TLS only where `tls = false` says so; a CA file is read as roots and nothing else.
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn the_connection_requires_tls_unless_the_configuration_waives_it() {
        let pg = pg_config(&config("127.0.0.1", false), "secret", Some("s"));
        assert_eq!(pg.get_ssl_mode(), SslMode::Disable);
        assert_eq!(
            pg.get_options(),
            Some(format!("{SESSION_TIMEOUTS} -c search_path=s").as_str())
        );
        assert!(matches!(tls(&config("127.0.0.1", false)), Ok(Tls::Plain)));

        let dir = tempfile::tempdir().expect("tempdir");
        let mut with_ca = config("db.example", true);
        with_ca.ca_file = Some(dir.path().join("ca.pem"));
        let err = tls(&with_ca).map(|_| ()).expect_err("no file");
        assert!(err.contains("[database.postgres] ca_file"), "{err}");
        std::fs::write(dir.path().join("ca.pem"), "not a certificate").expect("write");
        let err = tls(&with_ca).map(|_| ()).expect_err("no certificate");
        assert!(err.contains("[database.postgres] ca_file"), "{err}");
    }

    /// The password comes from its file, which its owner and group alone may read; one that
    /// others may read or its group may write fails startup naming the key, before any
    /// connection is made.
    /// Verifies: SRV-state-stores-contract-pair
    #[cfg(unix)]
    #[test]
    fn a_password_file_others_may_read_fails_startup_naming_it() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("password");
        std::fs::write(&path, "secret\n").expect("write");
        let mut named = config("192.0.2.1", true);
        named.password_file = path.clone();
        // Others may read it, or its group may write it.
        for mode in [0o644, 0o604, 0o660] {
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).expect("chmod");
            let err = Database::open(
                &named,
                Opening {
                    exclusive: Exclusive::Alone("server-ha migrate-to-postgres".to_string()),
                    migrations: None,
                    ..Opening::default()
                },
            )
            .map(|_| ())
            .expect_err("readable by others");
            assert!(
                err.contains("[database.postgres] password_file"),
                "{mode:o}: {err}"
            );
            assert!(err.contains(&path.display().to_string()), "{err}");
        }
        // Its group may read it, as an orchestrator's secret mount lets it: accepted.
        for mode in [0o640, 0o440, 0o400] {
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).expect("chmod");
            assert_eq!(
                fleet_server::trust::sections::read_secret_file(
                    "[database.postgres] password_file",
                    &path
                )
                .expect("group read is allowed")
                .as_str(),
                "secret"
            );
        }
    }

    /// A database that cannot be reached fails startup naming the host and the database.
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn an_unreachable_database_fails_startup_naming_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("password");
        std::fs::write(&path, "secret").expect("write");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).expect("chmod");
        }
        // Port 1, where nothing listens, so it refuses at once on every system. No test binds it:
        // no test draws port 1, so it cannot be raced.
        let port = 1;
        let mut gone = config("127.0.0.1", false);
        gone.port = port;
        gone.password_file = path;
        let err = Database::open(
            &gone,
            Opening {
                exclusive: Exclusive::Alone("server-ha migrate-to-postgres".to_string()),
                migrations: None,
                ..Opening::default()
            },
        )
        .map(|_| ())
        .expect_err("nothing listens");
        assert!(
            err.contains(&format!("database fleet on 127.0.0.1:{port}")),
            "{err}"
        );
    }

    /// A listener that takes every connection and never answers: a database host that hangs.
    fn silent_listener() -> (std::net::TcpListener, u16) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let accepting = listener.try_clone().expect("clone");
        std::thread::spawn(move || {
            let mut held = Vec::new();
            for stream in accepting.incoming() {
                // Kept open, read from never, answered never.
                held.push(stream);
            }
        });
        (listener, port)
    }

    /// A database that takes the connection and never answers fails startup within the bound of
    /// one call, naming it, rather than holding the Server forever
    /// (SRV-state-stores-contract-pair §24).
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn a_database_that_never_answers_fails_startup_within_the_bound() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("password");
        std::fs::write(&path, "secret").expect("write");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).expect("chmod");
        }
        let (_listener, port) = silent_listener();
        let mut silent = config("127.0.0.1", false);
        silent.port = port;
        silent.password_file = path;
        let started = std::time::Instant::now();
        let err = Database::open(
            &silent,
            Opening {
                exclusive: Exclusive::Alone("server-ha migrate-to-postgres".to_string()),
                migrations: None,
                // timed: the bound of a call, not a wait
                bound: Duration::from_millis(500),
                ..Opening::default()
            },
        )
        .map(|_| ())
        .expect_err("no answer");
        assert!(started.elapsed() < Duration::from_secs(5), "{err}");
        assert!(err.contains("no answer within 500 ms"), "{err}");
        assert!(
            err.contains(&format!("database fleet on 127.0.0.1:{port}")),
            "{err}"
        );
    }

    /// Forwards one connection between `client` and `server` until either ends, holding every
    /// byte back while `frozen` is set: a database, or the network to it, that stops answering.
    fn forward(
        client: std::net::TcpStream,
        server: std::net::TcpStream,
        frozen: &Arc<std::sync::atomic::AtomicBool>,
    ) {
        use std::io::{Read as _, Write as _};
        for (mut from, mut to) in [
            (
                client.try_clone().expect("clone"),
                server.try_clone().expect("clone"),
            ),
            (server, client),
        ] {
            let frozen = frozen.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 16 * 1024];
                loop {
                    let n = match from.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => n,
                    };
                    while frozen.load(std::sync::atomic::Ordering::SeqCst) {
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    if to.write_all(&buf[..n]).is_err() {
                        break;
                    }
                }
                let _ = to.shutdown(std::net::Shutdown::Both);
            });
        }
    }

    /// A test schema opened on a thread the test spawned fails at once, naming the cap on test
    /// schemas, rather than wait for a place beside the one its test holds, which never comes
    /// once every place is taken.
    #[test]
    fn a_schema_opened_on_a_thread_the_test_spawned_fails_naming_the_cap() {
        let Some(_held) = TestDatabase::named() else {
            return;
        };
        let started = std::time::Instant::now();
        let refused = std::thread::spawn(|| TestDatabase::named().map(|test| test.schema.clone()))
            .join()
            .expect_err("refused");
        let message = refused
            .downcast_ref::<String>()
            .cloned()
            .unwrap_or_default();
        assert!(message.contains("SCHEMAS_AT_ONCE"), "{message}");
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
    }

    /// A hold on the blob store's lock lets go of it as it is dropped, so the next holder has it at
    /// once, though its session lives on in a clone of its client.
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn a_blob_hold_dropped_frees_the_lock_before_its_session_ends() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let database = test.open();
        let hold = database.hold_blobs().expect("the lock");
        let session = hold
            .held::<SessionLock>()
            .expect("a hold on PostgreSQL")
            .client()
            .clone();
        drop(hold);
        let next =
            (0..50).find_map(|_| database.hold_blobs_within(Duration::from_millis(100)).ok());
        assert!(next.is_some(), "the lock stayed with the session");
        drop(session);
    }

    /// An instance that must be alone lets go of its exclusive lock as it is dropped, so the next
    /// instance has it at once rather than once the database has ended the session.
    /// Verifies: SRV-instances-share-one-database
    #[test]
    fn an_instance_that_must_be_alone_lets_go_of_its_lock_as_it_is_dropped() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let database = test.open();
        assert!(!test.lock_is_free(EXCLUSIVE_LOCK), "held while it runs");
        drop(database);
        assert!(
            test.lock_is_free(EXCLUSIVE_LOCK),
            "the lock stayed with the session"
        );
    }

    /// A database that stops answering while the Server runs fails the one call that needs it
    /// within that call's bound, and the call after it as fast; the Server is held no longer
    /// (SRV-state-stores-contract-pair §24). The database is reached through a proxy that is frozen
    /// mid-run.
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn a_database_that_stops_answering_fails_the_call_within_the_bound() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let proxy = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = proxy.local_addr().expect("addr").port();
        let frozen = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let target = (test.config.host.clone(), test.config.port);
        std::thread::spawn({
            let frozen = frozen.clone();
            move || {
                for client in proxy.incoming().flatten() {
                    let server =
                        std::net::TcpStream::connect((target.0.as_str(), target.1)).expect("db");
                    forward(client, server, &frozen);
                }
            }
        });
        // The schema is applied directly, so the bound under test is the call's alone.
        Database::open(
            &test.config(),
            Opening {
                exclusive: Exclusive::Alone("server-ha migrate-to-postgres".to_string()),
                schema: Some(&test.schema),
                migrations: None,
                ..Opening::default()
            },
        )
        .expect("connect directly")
        .apply_schema(schema::MIGRATIONS)
        .expect("schema");
        let mut through = test.config();
        through.port = port;
        let bound = Duration::from_secs(1);
        let database = Database::open(
            &through,
            Opening {
                exclusive: Exclusive::Alone("server-ha migrate-to-postgres".to_string()),
                schema: Some(&test.schema),
                migrations: None,
                bound,
                ..Opening::default()
            },
        )
        .expect("connect");
        let store = configs::PgConfigBackend::new(database.clone());
        fleet_server::domain::configs::ConfigBackend::load(&store)
            .expect("answers while it answers");

        frozen.store(true, std::sync::atomic::Ordering::SeqCst);
        for _ in 0..2 {
            let started = std::time::Instant::now();
            let err = fleet_server::domain::configs::ConfigBackend::remove(&store, "base")
                .expect_err("no answer");
            assert!(
                started.elapsed() < bound + Duration::from_secs(2),
                "{:?}: {err}",
                started.elapsed()
            );
            assert!(err.contains("no answer within 1000 ms"), "{err}");
        }
        frozen.store(false, std::sync::atomic::Ordering::SeqCst);
    }

    /// The CA `ca_name` and a certificate it signed for `names`, as PEM: (CA, certificate, key).
    fn signed_for(ca_name: &str, names: &[&str]) -> (String, String, String) {
        let ca_key = rcgen::KeyPair::generate().expect("key");
        let mut ca = rcgen::CertificateParams::default();
        ca.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        ca.distinguished_name
            .push(rcgen::DnType::CommonName, ca_name);
        let ca_pem = ca.clone().self_signed(&ca_key).expect("ca").pem();
        let issuer = rcgen::Issuer::new(ca, ca_key);
        let key = rcgen::KeyPair::generate().expect("key");
        let names: Vec<String> = names.iter().map(ToString::to_string).collect();
        let certificate = rcgen::CertificateParams::new(names)
            .expect("params")
            .signed_by(&key, &issuer)
            .expect("certificate");
        (ca_pem, certificate.pem(), key.serialize_pem())
    }

    /// A listener that answers PostgreSQL's `SSLRequest` with `S` and then completes a TLS 1.3
    /// handshake with `certificate` — as far as a client's verification of the database reaches.
    /// What follows the handshake is not served. Answers its port, and whether a handshake was
    /// completed.
    fn tls_database(certificate: &str, key: &str) -> (u16, Arc<AtomicBool>) {
        use std::io::{Read as _, Write as _};
        let config = Arc::new(
            hivevm_tls::server_builder()
                .with_no_client_auth()
                .with_single_cert(
                    hivevm_tls::certificates(certificate.as_bytes()).expect("certificate"),
                    hivevm_tls::private_key(key.as_bytes()).expect("key"),
                )
                .expect("server config"),
        );
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let completed = Arc::new(AtomicBool::new(false));
        let handshaken = completed.clone();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut request = [0u8; 8];
                // Length 8, then the SSLRequest code 80877103.
                if stream.read_exact(&mut request).is_err()
                    || request != [0, 0, 0, 8, 0x04, 0xd2, 0x16, 0x2f]
                {
                    continue;
                }
                if stream.write_all(b"S").is_err() {
                    continue;
                }
                let mut tls = rustls::ServerConnection::new(config.clone()).expect("connection");
                while tls.is_handshaking() {
                    if tls.complete_io(&mut stream).is_err() {
                        break;
                    }
                }
                if !tls.is_handshaking() {
                    handshaken.store(true, Ordering::SeqCst);
                }
            }
        });
        (port, completed)
    }

    /// The connection is what libpq calls `verify-full`: a database whose certificate a root of
    /// `ca_file` signed but that does not name `host`, or that names it but no root of
    /// `ca_file` signed, is refused before a password is sent; one that a root signed for `host`
    /// is accepted (SRV-state-stores-contract-pair §24). Run against a listener that speaks the
    /// start of the protocol, so it needs no database.
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn the_database_certificate_is_verified_against_its_root_and_its_host_name() {
        let dir = tempfile::tempdir().expect("tempdir");
        let password = dir.path().join("password");
        std::fs::write(&password, "secret").expect("write");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&password, std::fs::Permissions::from_mode(0o600))
                .expect("chmod");
        }
        let attempt = |ca: &str, certificate: &str, key: &str| {
            let ca_file = dir.path().join(format!("ca-{}.pem", ca.len()));
            std::fs::write(&ca_file, ca).expect("write");
            let mut named = config("localhost", true);
            let (port, handshaken) = tls_database(certificate, key);
            named.port = port;
            named.password_file = password.clone();
            named.ca_file = Some(ca_file);
            let err = Database::open(
                &named,
                Opening {
                    exclusive: Exclusive::Alone("server-ha migrate-to-postgres".to_string()),
                    migrations: None,
                    // timed: the bound of a call, not a wait
                    bound: Duration::from_secs(5),
                    ..Opening::default()
                },
            )
            .map(|_| ())
            .expect_err("nothing serves past the handshake");
            (err, handshaken.load(Ordering::SeqCst))
        };

        let (ca, elsewhere, key) = signed_for("database CA", &["db.example"]);
        let (err, handshaken) = attempt(&ca, &elsewhere, &key);
        assert!(err.contains("not valid for name") && !handshaken, "{err}");

        let (_, local, key) = signed_for("database CA", &["localhost"]);
        let (other_ca, _, _) = signed_for("another CA", &["localhost"]);
        let (err, handshaken) = attempt(&other_ca, &local, &key);
        assert!(err.contains("UnknownIssuer") && !handshaken, "{err}");

        let (ca, local, key) = signed_for("database CA", &["localhost"]);
        let (err, handshaken) = attempt(&ca, &local, &key);
        assert!(
            handshaken,
            "a root that signed the host's name is accepted: {err}"
        );
    }

    // What the tests of this module log is read back from the global subscriber of the test
    // process, since the database logs from threads of its own runtime.
    use fleet_server::test_support::logged;

    /// A Server whose lock's connection ends while it runs notices: it logs why and refuses every
    /// call from then on, rather than writing on while a second Server may start
    /// (SRV-state-stores-contract-pair §23). The session is ended from the database's side, as a
    /// restart or an operator would end it.
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn a_server_that_loses_its_lock_logs_it_and_writes_nothing_more() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let log = logged();
        let database = test.open();
        let store = configs::PgConfigBackend::new(database.clone());
        fleet_server::domain::configs::ConfigBackend::remove(&store, "base")
            .expect("writes while it holds it");

        test.end_the_holder_of(EXCLUSIVE_LOCK);
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while !database.lock_lost() {
            assert!(
                std::time::Instant::now() < deadline,
                "the loss went unnoticed"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        let err = fleet_server::domain::configs::ConfigBackend::remove(&store, "base")
            .expect_err("refused");
        assert!(err.contains("lost its lock"), "{err}");
        assert!(err.contains(&test.config.dbname), "{err}");
        // The flag is set before the line is written, so the Server refuses at once; the line
        // follows on the watcher's thread.
        loop {
            let logged = String::from_utf8(log.lock().expect("log").clone()).expect("utf-8");
            if logged
                .lines()
                .any(|line| line.contains("ERROR") && line.contains("lost its lock"))
            {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "{logged}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// A second instance that must be alone, against a database one already holds alone, fails
    /// startup naming the database and the key that makes it alone; once the first is gone, the
    /// lock is free again.
    /// Verifies: SRV-state-stores-contract-pair, SRV-instances-share-one-database
    #[test]
    fn a_second_instance_that_must_be_alone_fails_startup_naming_it() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let first = test.open();
        let err = Database::open(
            &test.config(),
            Opening {
                exclusive: Exclusive::Alone("the test".to_string()),
                schema: Some(&test.schema),
                ..Opening::default()
            },
        )
        .map(|_| ())
        .expect_err("held by the first");
        assert!(
            err.contains(&format!("database {}", test.config.dbname)),
            "{err}"
        );
        assert!(err.contains("one instance per database"), "{err}");
        assert!(err.contains("because of the test"), "{err}");
        drop(first);
        // The lock goes with its session, which the server notices when the connection closes.
        let mut reopened = None;
        for _ in 0..50 {
            if let Ok(database) = Database::open(
                &test.config(),
                Opening {
                    exclusive: Exclusive::Alone("the test".to_string()),
                    schema: Some(&test.schema),
                    ..Opening::default()
                },
            ) {
                reopened = Some(database);
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(reopened.is_some(), "the lock was not released");
    }

    /// The schema is applied at startup and recorded; a database one migration behind is migrated
    /// at startup; a database whose schema names an oldest Server above this one fails startup
    /// naming both versions and is left unchanged.
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn the_server_applies_its_schema_and_refuses_a_newer_one() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        static BEHIND: &[schema::Migration] = &[schema::Migration {
            version: 1,
            oldest_server: "0.1.0",
            sql: "CREATE TABLE configurations (name text PRIMARY KEY)",
        }];
        static AHEAD: &[schema::Migration] = &[
            schema::Migration {
                version: 1,
                oldest_server: "0.1.0",
                sql: "CREATE TABLE configurations (name text PRIMARY KEY)",
            },
            schema::Migration {
                version: 2,
                oldest_server: "0.1.0",
                sql: "CREATE TABLE deployments (name text PRIMARY KEY)",
            },
        ];
        {
            let database = Database::open(
                &test.config(),
                Opening {
                    exclusive: Exclusive::Alone("server-ha migrate-to-postgres".to_string()),
                    schema: Some(&test.schema),
                    migrations: None,
                    ..Opening::default()
                },
            )
            .expect("connect");
            assert_eq!(database.apply_schema(BEHIND).expect("first").versions, [1]);
            assert_eq!(
                database.apply_schema(BEHIND).expect("again").versions,
                Vec::<i32>::new(),
                "nothing twice"
            );
            assert_eq!(
                database.apply_schema(AHEAD).expect("one behind").versions,
                [2],
                "the migration it had not seen"
            );
            assert_eq!(
                database.server_tables().expect("tables"),
                ["configurations", "deployments", "fleet_schema"]
            );
        }

        test.sql("INSERT INTO fleet_schema (version, oldest_server) VALUES (99, '999.0.0')");
        let before = test.rows("SELECT version, oldest_server FROM fleet_schema ORDER BY version");
        let err = Database::open(
            &test.config(),
            Opening {
                exclusive: Exclusive::Alone("the test".to_string()),
                schema: Some(&test.schema),
                ..Opening::default()
            },
        )
        .map(|_| ())
        .expect_err("a newer schema");
        assert!(err.contains("999.0.0"), "{err}");
        assert!(err.contains(schema::server_version()), "{err}");
        assert!(
            err.contains(&format!("database {}", test.config.dbname)),
            "{err}"
        );
        assert_eq!(
            test.rows("SELECT version, oldest_server FROM fleet_schema ORDER BY version"),
            before,
            "left unchanged"
        );
        assert_eq!(
            test.rows(
                "SELECT count(*) FROM information_schema.tables \
                 WHERE table_schema = current_schema() AND table_name = 'agents'"
            ),
            [[Some("0".to_string())]],
            "no migration of this Server was applied"
        );
    }

    /// Migration 5 refuses a Deployment whose `packages` it cannot split into one row per Agent
    /// type, naming the Deployment and why, and leaves the schema where it was.
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn migration_5_names_a_deployment_it_cannot_split() {
        for (packages, why) in [
            (
                r#"[{"agent_type":"otelcol","version":"1.0.0"},{"agent_type":"otelcol","version":"2.0.0"}]"#,
                "two or more packages of the agent type otelcol",
            ),
            (
                r#"[{"agent_type":"otelcol"}]"#,
                "without an agent_type or a version",
            ),
        ] {
            let Some(test) = TestDatabase::named() else {
                return;
            };
            let database = Database::open(
                &test.config(),
                Opening {
                    exclusive: Exclusive::Alone("server-ha migrate-to-postgres".to_string()),
                    schema: Some(&test.schema),
                    migrations: None,
                    ..Opening::default()
                },
            )
            .expect("connect");
            database
                .apply_schema(&schema::MIGRATIONS[..4])
                .expect("migrations 1 to 4");
            test.sql(&format!(
                "INSERT INTO deployments (name, selector, packages, configurations) \
                 VALUES ('canary', '{{}}', '{packages}', '{{}}')"
            ));
            let err = database
                .apply_schema(&schema::MIGRATIONS[..5])
                .expect_err("refused");
            assert!(err.contains("the Deployment canary holds"), "{err}");
            assert!(err.contains(why), "{err}");
            assert_eq!(
                test.rows("SELECT max(version)::text FROM fleet_schema"),
                [[Some("4".to_string())]]
            );
        }
    }

    /// A Server of 0.7.1 takes the schema of migrations 1 and 2, which it knows, and refuses the
    /// schema once any migration of 0.8.0 is applied, naming 0.8.0 and changing nothing: it holds
    /// no lease, so it must not serve beside the instances of 0.8.0
    /// (SRV-state-stores-contract-pair §22). It is asked through the check of
    /// [`schema::apply`], which 0.7.1 runs as it stands here.
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn a_server_of_0_7_1_refuses_the_schema_once_a_migration_of_0_8_0_is_applied() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let database = Database::open(
            &test.config(),
            Opening {
                exclusive: Exclusive::Alone("server-ha migrate-to-postgres".to_string()),
                schema: Some(&test.schema),
                migrations: None,
                ..Opening::default()
            },
        )
        .expect("connect");
        for applied in 2..=schema::MIGRATIONS.len() {
            let migrations = &schema::MIGRATIONS[..applied];
            database
                .apply_schema(migrations)
                .expect("this Server applies them");
            let before =
                test.rows("SELECT version, oldest_server FROM fleet_schema ORDER BY version");
            // 0.7.1's own list: migrations 1 and 2.
            let answer = database.run(move |pool| async move {
                let client = client(&pool).await?;
                schema::apply(&**client, &schema::MIGRATIONS[..2], "0.7.1").await
            });
            if applied == 2 {
                assert_eq!(
                    answer
                        .expect("0.7.1 runs on the schema it brought")
                        .versions,
                    Vec::<i32>::new()
                );
            } else {
                // The newest oldest Server the applied migrations name: 0.8.0 up to migration
                // 18, 0.8.4 once migration 19 gave the contract pair its defaults, 0.8.5 once
                // migration 20 dropped it.
                let needs = migrations.last().expect("applied").oldest_server;
                let err = answer.expect_err("0.7.1 refuses the schema of 0.8.0 and later");
                assert!(
                    err.contains(&format!(
                        "needs Server {needs} or later, and this Server is 0.7.1"
                    )),
                    "after migration {applied}: {err}"
                );
            }
            assert_eq!(
                test.rows("SELECT version, oldest_server FROM fleet_schema ORDER BY version"),
                before,
                "left unchanged"
            );
        }
    }

    /// An instance that shares the database neither migrates nor starts while another Server holds
    /// the database alone, as a running Server of 0.7.1 does for its whole run under the same key:
    /// that Server checked the schema only at its own start, and would serve on in a schema it
    /// refuses (SRV-state-stores-contract-pair §22). Once the lock is free, the
    /// instance migrates and starts.
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn a_shared_instance_migrates_nothing_while_a_server_holds_the_database_alone() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        // The Server of 0.7.1: the exclusive lock for its whole run, on the schema it brought.
        let release_before = Database::open(
            &test.config(),
            Opening {
                exclusive: Exclusive::Alone("server-ha migrate-to-postgres".to_string()),
                schema: Some(&test.schema),
                migrations: None,
                ..Opening::default()
            },
        )
        .expect("connect");
        release_before
            .apply_schema(&schema::MIGRATIONS[..2])
            .expect("its schema");
        let before = test.rows("SELECT version, oldest_server FROM fleet_schema ORDER BY version");
        let err = Database::open(
            &test.config(),
            Opening {
                schema: Some(&test.schema),
                ..Opening::default()
            },
        )
        .map(|_| ())
        .expect_err("held alone");
        assert!(err.contains("holds the database alone"), "{err}");
        assert!(err.contains("server-ha blobs-to-s3"), "{err}");
        assert!(err.contains("before this one starts"), "{err}");
        assert!(
            err.contains(&format!("database {}", test.config.dbname)),
            "{err}"
        );
        assert_eq!(
            test.rows("SELECT version, oldest_server FROM fleet_schema ORDER BY version"),
            before,
            "nothing migrated"
        );

        drop(release_before);
        let _opened = test.shared();
        assert_eq!(
            test.rows("SELECT count(*) FROM fleet_schema"),
            [[Some(schema::MIGRATIONS.len().to_string())]],
            "migrated once the lock was free"
        );
    }

    /// The schema of a Server two releases on: this release's migrations and one more, which
    /// names 0.9.0 as the oldest Server that understands what it leaves. `sql` is that
    /// migration's.
    fn two_releases_on(sql: &'static str) -> &'static [schema::Migration] {
        let mut migrations = schema::MIGRATIONS.to_vec();
        migrations.push(schema::Migration {
            version: i32::try_from(migrations.len() + 1).expect("few"),
            oldest_server: "0.9.0",
            sql,
        });
        Box::leak(migrations.into_boxed_slice())
    }

    /// A live lease as a Server of 0.8.0 takes one: no release written, so the column's default
    /// names it.
    fn lease_as_0_8_0_takes_it(test: &TestDatabase, must_be_alone: bool) {
        test.sql(&format!(
            "INSERT INTO leases \
             (instance_id, host, must_be_alone, taken_at, renewed_at, expires_at) \
             VALUES ('{}', 'host-old', {must_be_alone}, now(), now(), now() + interval '1 hour')",
            lease::new_instance_id().expect("an id")
        ));
    }

    /// An instance refuses its start, naming its own release and the older one and leaving the
    /// schema as it was, while a live lease names a release older than the oldest Server the
    /// schema names once its own migrations are applied, whether they are applied already or not.
    /// A lease of 0.8.0 counts as 0.8.0 by the column's default; a lapsed lease, and the live one
    /// of an instance that had to be alone and whose lock is free, count as none; with no such
    /// lease the instance applies every migration it lacks
    /// (SRV-instances-share-one-database §16).
    /// Verifies: SRV-instances-share-one-database
    #[test]
    fn an_instance_refuses_its_start_while_a_live_lease_is_older_than_the_schema_it_leaves() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let ahead = two_releases_on("CREATE TABLE fleet_test_ahead (n integer)");
        let schema_rows =
            || test.rows("SELECT version, oldest_server FROM fleet_schema ORDER BY version");
        let open_ahead = || {
            Database::open(
                &test.config(),
                Opening {
                    schema: Some(&test.schema),
                    release: "0.10.0",
                    migrations: Some(ahead),
                    ..Opening::default()
                },
            )
        };

        // An instance of 0.8.5 holds a lease on this release's schema.
        let older = Database::open(
            &test.config(),
            Opening {
                schema: Some(&test.schema),
                release: "0.8.5",
                migrations: Some(&schema::MIGRATIONS[..schema::UP_TO_0_8_10]),
                ..Opening::default()
            },
        )
        .expect("0.8.5 migrates");
        let held = older
            // timed: a lease term, not a wait
            .take_lease("host-older", Duration::from_secs(3600), &Terms::default())
            .expect("a lease");
        let before = schema_rows();
        let err = open_ahead().map(|_| ()).expect_err("a live lease of 0.8.5");
        for named in ["0.8.5", "0.9.0", "0.10.0", held.instance_id.as_str()] {
            assert!(err.contains(named), "{named}: {err}");
        }
        assert!(
            err.contains(&format!("database {}", test.config.dbname)),
            "{err}"
        );
        assert_eq!(schema_rows(), before, "nothing migrated");

        // Its lease released, the instance migrates.
        older.release_lease(&held.instance_id).expect("released");
        drop(open_ahead().expect("no live lease"));
        assert_eq!(
            schema_rows().len(),
            ahead.len(),
            "every migration it lacked"
        );

        // Applied already: a lease of 0.8.0, recorded by the default, still refuses it.
        lease_as_0_8_0_takes_it(&test, false);
        assert_eq!(
            test.rows("SELECT release FROM leases"),
            [[Some("0.8.0".to_string())]],
            "a lease of 0.8.0 records 0.8.0"
        );
        let before = schema_rows();
        let err = open_ahead().map(|_| ()).expect_err("a live lease of 0.8.0");
        assert!(err.contains("of Server 0.8.0"), "{err}");
        assert!(err.contains("needs Server 0.9.0"), "{err}");
        assert_eq!(schema_rows(), before, "left as it was");

        // A lapsed lease counts as none, and so does the live lease of an instance that had to
        // be alone, its lock free: clause 2 takes it over.
        test.sql("UPDATE leases SET expires_at = now() - interval '1 second'");
        lease_as_0_8_0_takes_it(&test, true);
        let opened = open_ahead().expect("only leases taken over");
        let taken = opened
            // timed: a lease term, not a wait
            .take_lease("host-ahead", Duration::from_secs(3600), &Terms::default())
            .expect("a lease");
        assert_eq!(taken.taken_over.len(), 2, "both taken over");
        assert_eq!(
            test.rows("SELECT release FROM leases"),
            [[Some("0.10.0".to_string())]],
            "a lease names the release of its instance"
        );
    }

    /// A live lease as a Server of `release` takes one, the release written.
    fn lease_of(test: &TestDatabase, release: &str) -> String {
        let id = lease::new_instance_id().expect("an id");
        test.sql(&format!(
            "INSERT INTO leases \
             (instance_id, host, must_be_alone, taken_at, renewed_at, expires_at, release) \
             VALUES ('{id}', 'host-{release}', false, now(), now(), now() + interval '1 hour', \
             '{release}')"
        ));
        id
    }

    /// An instance whose migrations name the oldest Server a live lease's release is, or older,
    /// serves beside it: a newer patch release of 0.8 beside a lease of 0.8.5, on the migrations up
    /// to 0.8.10, whose newest names 0.8.5.
    /// Verifies: SRV-instances-share-one-database
    #[test]
    fn a_patch_release_serves_beside_a_lease_of_the_release_its_migrations_name() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        // The schema 0.8.5 serves on, laid down as an instance of 0.8.5 lays it down.
        drop(
            Database::open(
                &test.config(),
                Opening {
                    schema: Some(&test.schema),
                    release: "0.8.5",
                    migrations: Some(&schema::MIGRATIONS[..schema::UP_TO_0_8_10]),
                    ..Opening::default()
                },
            )
            .expect("0.8.5 migrates"),
        );
        lease_of(&test, "0.8.5");
        let patch = Database::open(
            &test.config(),
            Opening {
                schema: Some(&test.schema),
                release: "0.8.6",
                migrations: Some(&schema::MIGRATIONS[..schema::UP_TO_0_8_10]),
                ..Opening::default()
            },
        )
        .expect("a patch release beside 0.8.0");
        patch
            // timed: a lease term, not a wait
            .take_lease("host-patch", Duration::from_secs(3600), &Terms::default())
            .expect("serves");
        let mut releases = test.rows("SELECT release FROM leases ORDER BY release");
        releases.dedup();
        assert_eq!(
            releases,
            [[Some("0.8.5".to_string())], [Some("0.8.6".to_string())]]
        );
    }

    /// This release serves beside a live lease of the release before it, which its newest
    /// migration names as the oldest Server (SRV-instances-share-one-database §16): 0.8.11 beside
    /// 0.8.10, over the column migration 22 adds (SEC-post-quantum-hybrid §25).
    /// Verifies: SRV-instances-share-one-database
    #[test]
    fn this_release_serves_beside_a_lease_of_the_release_before_it() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        // The schema 0.8.10 left, so this release applies migration 22 beside its lease.
        drop(
            Database::open(
                &test.config(),
                Opening {
                    schema: Some(&test.schema),
                    release: "0.8.10",
                    migrations: Some(&schema::MIGRATIONS[..schema::UP_TO_0_8_10]),
                    ..Opening::default()
                },
            )
            .expect("0.8.10 migrates"),
        );
        lease_of(&test, "0.8.10");
        let next = Database::open(
            &test.config(),
            Opening {
                schema: Some(&test.schema),
                release: "0.8.11",
                migrations: Some(schema::MIGRATIONS),
                ..Opening::default()
            },
        )
        .expect("0.8.11 beside 0.8.10");
        next
            // timed: a lease term, not a wait
            .take_lease("host-next", Duration::from_secs(3600), &Terms::default())
            .expect("serves");
        assert_eq!(
            test.rows("SELECT max(version)::text FROM fleet_schema"),
            [[Some(schema::MIGRATIONS.len().to_string())]],
            "migration 22 applied beside 0.8.10"
        );
    }

    /// An instance of 0.8.6 refuses to start beside a live lease of a release older than 0.8.5,
    /// which its migration that drops the contract pair names: the refusal names the lease's
    /// release, 0.8.5 and its own, and the schema 0.8.5 left is left as it was. Beside a lease
    /// of 0.8.5 it migrates and serves
    /// (SRV-state-stores-contract-pair §22,
    /// SRV-instances-share-one-database §16).
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn an_instance_of_0_8_6_refuses_to_start_beside_a_live_lease_older_than_0_8_5() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let open_as = |release: &'static str, migrations: &'static [schema::Migration]| {
            Database::open(
                &test.config(),
                Opening {
                    schema: Some(&test.schema),
                    release,
                    migrations: Some(migrations),
                    ..Opening::default()
                },
            )
        };
        // The schema of 0.8.5, and a live lease of 0.8.4 on it, written as 0.8.4 writes it: this
        // build writes the lease's planes, a column that schema does not have.
        drop(open_as("0.8.4", &schema::MIGRATIONS[..19]).expect("0.8.4 migrates"));
        let held = lease_of(&test, "0.8.4");
        let schema_rows =
            || test.rows("SELECT version, oldest_server FROM fleet_schema ORDER BY version");
        let before = schema_rows();
        let err = open_as("0.8.6", &schema::MIGRATIONS[..schema::UP_TO_0_8_10])
            .map(|_| ())
            .expect_err("a live lease of 0.8.4");
        for named in ["0.8.4", "0.8.5", "0.8.6", held.as_str()] {
            assert!(err.contains(named), "{named}: {err}");
        }
        assert_eq!(schema_rows(), before, "nothing migrated");

        test.sql(&format!("DELETE FROM leases WHERE instance_id = '{held}'"));
        lease_of(&test, "0.8.5");
        let newer =
            open_as("0.8.6", &schema::MIGRATIONS[..schema::UP_TO_0_8_10]).expect("beside 0.8.5");
        newer
            // timed: a lease term, not a wait
            .take_lease("host-0.8.6", Duration::from_secs(3600), &Terms::default())
            .expect("serves");
        assert_eq!(schema_rows().len(), schema::UP_TO_0_8_10, "migrated");
    }

    /// Of a lease taken while a Server two releases on migrates, the later sees the earlier: the
    /// lease waits for the migrations' lock, then finds the schema that needs a newer Server and
    /// is refused, naming both versions, taking nothing and keeping the refusal
    /// (SRV-instances-share-one-database §16).
    /// The other order, the lease first, is
    /// `an_instance_refuses_its_start_while_a_live_lease_is_older_than_the_schema_it_leaves`.
    /// Verifies: SRV-instances-share-one-database
    #[test]
    fn a_lease_taken_while_a_newer_server_migrates_sees_its_schema_and_is_refused() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        const KEY: i64 = 0x23_0002;
        let ahead = two_releases_on(
            "SELECT pg_advisory_lock_shared(2293762); \
             SELECT pg_advisory_unlock_shared(2293762); \
             CREATE TABLE fleet_test_ahead (n integer);",
        );
        let older = Database::open(
            &test.config(),
            Opening {
                schema: Some(&test.schema),
                release: "0.8.5",
                migrations: Some(&schema::MIGRATIONS[..schema::UP_TO_0_8_10]),
                ..Opening::default()
            },
        )
        .expect("0.8.5 migrates");
        let waits_for_the_migrations = |waiting: usize| {
            let deadline = std::time::Instant::now() + Duration::from_secs(30);
            while test
                .rows(&format!(
                    "SELECT 1 FROM pg_locks, (SELECT {MIGRATION_LOCK} AS key) k \
                     WHERE locktype = 'advisory' AND NOT granted \
                     AND classid = ((k.key >> 32) & 4294967295)::oid \
                     AND objid = (k.key & 4294967295)::oid"
                ))
                .len()
                != waiting
            {
                assert!(
                    std::time::Instant::now() < deadline,
                    "never {waiting} waiting for the migrations' lock"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        let gate = test.gate(KEY);
        std::thread::scope(|scope| {
            let migrating = scope.spawn(|| {
                Database::open(
                    &test.config(),
                    Opening {
                        schema: Some(&test.schema),
                        release: "0.10.0",
                        migrations: Some(ahead),
                        ..Opening::default()
                    },
                )
                .map(|_| ())
            });
            let deadline = std::time::Instant::now() + Duration::from_secs(30);
            while test.sessions("wait_event_type = 'Lock'") != 1 {
                assert!(std::time::Instant::now() < deadline, "the migration waits");
                std::thread::sleep(Duration::from_millis(10));
            }
            let taking = scope.spawn(|| {
                // timed: a lease term, not a wait
                older.take_lease("host-older", Duration::from_secs(3600), &Terms::default())
            });
            waits_for_the_migrations(1);
            gate.open();
            migrating
                .join()
                .expect("migrating")
                .expect("the newer Server migrates");
            let err = taking
                .join()
                .expect("taking")
                .map(|_| ())
                .expect_err("refused");
            for named in ["needs Server 0.9.0", "this Server is 0.8.5"] {
                assert!(err.contains(named), "{named}: {err}");
            }
            assert_eq!(older.outdated(), Some(err), "the refusal is kept");
        });
        assert_eq!(
            test.rows("SELECT count(*) FROM leases"),
            [[Some("0".to_string())]],
            "no lease taken"
        );
    }

    /// The whole schema applies on an empty database, and every table it names is there.
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn the_embedded_schema_applies_on_an_empty_database() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let database = test.open();
        let mut tables = database.server_tables().expect("tables");
        tables.sort();
        let mut expected: Vec<String> = schema::TABLES.iter().map(ToString::to_string).collect();
        expected.sort();
        assert_eq!(tables, expected);
    }

    /// A test counts the sessions of its own schema only: one of another test's schema, waiting
    /// while it holds a lock on a table there, counts for none of this test's waits. The tests
    /// that gate a write and wait for the other side to wait share one database, and a session
    /// of another schema in the same statement would otherwise open the gate early.
    #[test]
    fn a_session_of_another_schema_counts_for_none_of_this_schemas_sessions() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let other = TestDatabase::named().expect("a second schema");
        let key = 0x23_0001;
        other.sql("CREATE TABLE fleet_test_held (n integer)");
        let gate = test.gate(key);
        std::thread::scope(|scope| {
            let parked = scope.spawn(|| {
                other.sql(&format!(
                    "BEGIN; LOCK TABLE fleet_test_held IN ACCESS SHARE MODE; \
                     SELECT pg_advisory_lock_shared({key}); COMMIT;"
                ));
            });
            let deadline = std::time::Instant::now() + Duration::from_secs(30);
            while other.sessions("wait_event_type = 'Lock'") != 1 {
                assert!(
                    std::time::Instant::now() < deadline,
                    "the other schema's session waits"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
            assert_eq!(
                test.sessions("wait_event_type = 'Lock'"),
                0,
                "a session of another schema is none of this one's"
            );
            gate.open();
            parked.join().expect("the other schema's session");
        });
    }

    /// One function builds the read-only snapshot, [`snapshot`]: no adapter of `postgres` builds
    /// a `REPEATABLE READ` or read-only transaction of its own, so every read of several statements
    /// that reads one committed state reads it alike.
    /// Verifies: SRV-instances-share-one-database
    #[test]
    fn one_function_builds_the_read_only_snapshot() {
        // Split, so that this test does not find itself.
        let builders = [
            concat!(".read_only", "(true)"),
            concat!("IsolationLevel", "::RepeatableRead"),
            concat!("REPEATABLE", " READ"),
        ];
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/stores/postgres");
        let mut found = Vec::new();
        for entry in std::fs::read_dir(&dir).expect("src/stores/postgres") {
            let path = entry.expect("entry").path();
            let name = path
                .file_name()
                .expect("name")
                .to_string_lossy()
                .into_owned();
            let code = std::fs::read_to_string(&path).expect("read");
            for builder in builders {
                for (line, text) in code.lines().enumerate() {
                    // A doc comment may name the isolation; only code builds it.
                    if text.contains(builder) && !text.trim_start().starts_with("//") {
                        found.push(format!("{name}:{}: {builder}", line + 1));
                    }
                }
            }
        }
        found.sort();
        assert_eq!(
            found.len(),
            2,
            "the snapshot is built once, in mod.rs: {found:#?}"
        );
        assert!(
            found.iter().all(|site| site.starts_with("mod.rs:")),
            "{found:#?}"
        );
    }
}
