//! The OpAMP Fleet Server (DEV-ten-crates-drivers-apart, SEC-tls13-transports-bounded): the
//! control plane that tells Agents which configuration they should run and records what they report
//! back.
//!
//! A library crate so integration tests can assemble the exact router the binary serves.

#![forbid(unsafe_code)]

pub mod agent_plane;
pub mod clock;
pub mod config;
pub mod domain;
pub mod fleet;
pub mod instance;
pub mod listeners;
pub mod migrate;
pub mod operator_plane;
pub mod program;
pub mod shared;
pub mod stores;
#[cfg(test)]
mod test_support;
pub mod trust;

use std::sync::Arc;

use axum::Router;

use domain::deployments::DeploymentStore;
use fleet::{AppState, PackageOffering};
use stores::fs::{
    FsAgentStore, FsBlobStore, FsConfigBackend, FsDeploymentBackend, FsPackageBackend,
};

/// Whether an instance on PostgreSQL must be alone on its database, and the key that makes it so:
/// blobs kept as files, or a CA key in a file. A CA key named by its label on a token makes it
/// alone no more
/// (SRV-peer-is-host-or-certificate §2,
/// SEC-admission-bootstrap-ca-optional §41).
#[must_use]
pub fn exclusive(config: &config::ServerConfig) -> stores::postgres::Exclusive {
    if config.blobs.s3().is_none() {
        stores::postgres::Exclusive::Alone("[blobs] store = \"fs\"".to_string())
    } else if config
        .client_ca
        .as_ref()
        .is_some_and(|client_ca| client_ca.key_file.is_some())
    {
        stores::postgres::Exclusive::Alone("[client_ca] key_file".to_string())
    } else if config
        .enrolment
        .as_ref()
        .is_some_and(|enrolment| enrolment.bootstrap_ca_key_file.is_some())
    {
        stores::postgres::Exclusive::Alone("[enrolment] bootstrap_ca_key_file".to_string())
    } else {
        stores::postgres::Exclusive::Shared
    }
}

/// An error of the data directory, naming the key that chose it: a Server given none falls back
/// to `fleet-data` in its working directory, which the operator may not have meant.
fn named(error: String) -> String {
    format!("data_dir: {error}")
}

/// Locks the `data_dir` `config` names, where it names one, so that no second Server uses it
/// (SRV-one-server-per-data-dir). The Server takes it before it opens its [`Records`].
///
/// # Errors
/// Returns an error naming the directory when another process holds it, or when it cannot be
/// locked.
pub fn lock_data_dir(
    config: &config::ServerConfig,
) -> Result<Option<stores::fs::DataDirLock>, String> {
    config
        .data_dir()
        .map(stores::fs::DataDirLock::exclusive)
        .transpose()
        .map_err(named)
}

/// The adapter of each record port (SRV-state-stores-contract-pair): what the composition root
/// asks of the store of the records, whichever it is.
pub trait RecordStores: Send + Sync {
    /// The Agent records.
    ///
    /// # Errors
    /// Returns an error when the filesystem adapter's directory cannot be created.
    fn agents(&self) -> Result<Box<dyn domain::agent_store::AgentStore>, String>;

    /// The Configurations.
    ///
    /// # Errors
    /// As [`agents`](Self::agents).
    fn configs(&self) -> Result<Box<dyn domain::configs::ConfigBackend>, String>;

    /// The Deployments.
    ///
    /// # Errors
    /// As [`agents`](Self::agents).
    fn deployments(&self) -> Result<Box<dyn domain::deployments::DeploymentBackend>, String>;

    /// The Package records.
    ///
    /// # Errors
    /// As [`agents`](Self::agents).
    fn packages(&self) -> Result<Box<dyn domain::packages::PackageBackend>, String>;

    /// The bootstrap certificates the Server issued.
    ///
    /// # Errors
    /// As [`agents`](Self::agents).
    fn bootstrap(&self) -> Result<Box<dyn trust::bootstrap::BootstrapStore>, String>;

    /// The enrolment window and its queue.
    #[must_use]
    fn enrolment(&self) -> Box<dyn trust::enrolment::EnrolmentStore>;

    /// The enrolment tokens (SEC-enrolment-bootstrap-or-token §13).
    #[must_use]
    fn enrolment_tokens(&self) -> Box<dyn trust::enrolment_token::EnrolmentTokenStore>;

    /// The floor of each Agent type (PKG-versions-high-water-mark-floor §15).
    #[must_use]
    fn floors(&self) -> Box<dyn domain::floors::FloorStore>;

    /// The register, the revocation list and the Hosts.
    ///
    /// # Errors
    /// As [`agents`](Self::agents).
    fn ledger(&self) -> Result<Box<dyn trust::revocation::LedgerStore>, String>;
}

/// Where the Server keeps its records (SRV-state-stores-contract-pair §1): files under `data_dir`, or one
/// PostgreSQL database. The composition root asks it for each port's adapter, so the rest of the
/// Server names the ports alone.
pub enum Records {
    /// One file per record under this `data_dir` (SRV-state-stores-contract-pair).
    Files(std::path::PathBuf),
    /// One PostgreSQL database, shared by the instances on it (SRV-state-stores-contract-pair).
    Postgres(Arc<stores::postgres::Database>),
}

impl Records {
    /// Opens the store `[database]` chooses: the data directory, its layout created owner-only
    /// and checked, and with PostgreSQL the database, its lock taken and its schema applied, its
    /// sweeps marking under `instance_id`, the id its first lease is taken under.
    ///
    /// # Errors
    /// Returns an error naming the path or the key when the data directory or the database cannot
    /// be opened.
    pub fn open(
        config: &config::ServerConfig,
        instance_id: Option<String>,
    ) -> Result<Self, String> {
        match (config.database.postgres(), config.data_dir()) {
            (None, Some(data_dir)) => {
                stores::fs::open_data_dir(data_dir, config.blobs.s3().is_none()).map_err(named)?;
                Ok(Records::Files(data_dir.to_path_buf()))
            }
            (None, None) => Err("the filesystem record store needs data_dir".to_string()),
            (Some(database), data_dir) => {
                // With S3 too the Server keeps nothing on its disk and has no data directory
                // (SRV-state-stores-contract-pair §1).
                if let Some(data_dir) = data_dir {
                    stores::fs::open_data_dir_beside_database(data_dir).map_err(named)?;
                }
                let opened = stores::postgres::Database::open(
                    database,
                    stores::postgres::Opening {
                        exclusive: exclusive(config),
                        instance_id,
                        ..stores::postgres::Opening::default()
                    },
                )?;
                Ok(Records::Postgres(opened))
            }
        }
    }
}

impl RecordStores for Records {
    fn agents(&self) -> Result<Box<dyn domain::agent_store::AgentStore>, String> {
        Ok(match self {
            Records::Files(dir) => Box::new(FsAgentStore::open(dir)?),
            Records::Postgres(db) => Box::new(stores::postgres::PgAgentStore::open(db.clone())?),
        })
    }

    fn configs(&self) -> Result<Box<dyn domain::configs::ConfigBackend>, String> {
        Ok(match self {
            Records::Files(dir) => Box::new(FsConfigBackend::open(dir)?),
            Records::Postgres(db) => Box::new(stores::postgres::PgConfigBackend::new(db.clone())),
        })
    }

    fn deployments(&self) -> Result<Box<dyn domain::deployments::DeploymentBackend>, String> {
        Ok(match self {
            Records::Files(dir) => Box::new(FsDeploymentBackend::open(dir)?),
            Records::Postgres(db) => {
                Box::new(stores::postgres::PgDeploymentBackend::new(db.clone()))
            }
        })
    }

    fn packages(&self) -> Result<Box<dyn domain::packages::PackageBackend>, String> {
        Ok(match self {
            Records::Files(dir) => Box::new(FsPackageBackend::open(dir)?),
            Records::Postgres(db) => Box::new(stores::postgres::PgPackageBackend::new(db.clone())),
        })
    }

    fn bootstrap(&self) -> Result<Box<dyn trust::bootstrap::BootstrapStore>, String> {
        Ok(match self {
            Records::Files(dir) => Box::new(stores::fs::FsBootstrapStore::open(dir)?),
            Records::Postgres(db) => Box::new(stores::postgres::PgBootstrapStore::new(db.clone())),
        })
    }

    fn enrolment(&self) -> Box<dyn trust::enrolment::EnrolmentStore> {
        match self {
            Records::Files(dir) => Box::new(stores::fs::FsEnrolmentStore::open(dir)),
            Records::Postgres(db) => Box::new(stores::postgres::PgEnrolmentStore::new(db.clone())),
        }
    }

    fn enrolment_tokens(&self) -> Box<dyn trust::enrolment_token::EnrolmentTokenStore> {
        match self {
            Records::Files(dir) => Box::new(stores::fs::FsEnrolmentTokenStore::open(dir)),
            Records::Postgres(db) => {
                Box::new(stores::postgres::PgEnrolmentTokenStore::new(db.clone()))
            }
        }
    }

    fn floors(&self) -> Box<dyn domain::floors::FloorStore> {
        match self {
            Records::Files(dir) => Box::new(stores::fs::FsFloorStore::open(dir)),
            Records::Postgres(db) => Box::new(stores::postgres::PgFloorStore::new(db.clone())),
        }
    }

    fn ledger(&self) -> Result<Box<dyn trust::revocation::LedgerStore>, String> {
        Ok(match self {
            Records::Files(dir) => Box::new(stores::fs::FsLedgerStore::open(dir)?),
            Records::Postgres(db) => Box::new(stores::postgres::PgLedgerStore::new(db.clone())),
        })
    }
}

/// The audit record in files under `data_dir` (SEC-audit-records-chained): its store, and the
/// checkpoint the next one follows, read only where the record is `signed`.
///
/// # Errors
/// Returns an error when the files cannot be opened or read.
pub fn audit_in_files(
    data_dir: &std::path::Path,
    signed: bool,
) -> Result<program::AuditAdapters, String> {
    let store = stores::fs::FsAuditStore::open(data_dir)?;
    let tip = if signed {
        stores::fs::last_audit_checkpoint(&data_dir.join(stores::fs::AUDIT))?
    } else {
        None
    };
    Ok((
        Box::new(store),
        Box::new(stores::checkpoint::OneChain::new(tip)),
    ))
}

/// The default wiring of the fleet's state to its storage adapters (DEV-ports-and-adapters): it
/// lives here, in the composition root, so the fleet logic names the port —
/// [`AgentStore`](domain::agent_store::AgentStore) — and never the filesystem behind it.
impl AppState {
    /// Builds the state on the default storage adapters in the data directory `data_dir`
    /// (SRV-state-stores-contract-pair) — one JSON file per Agent, its labels inside, under `agents/`, and one per
    /// Configuration under `configurations/` — restoring every persisted Configuration and Agent
    /// record. A store that cannot be opened (or holds an unparsable file) fails startup loudly.
    ///
    /// # Errors
    /// Returns an error when a store cannot be opened or holds an unparsable record.
    pub fn new(data_dir: std::path::PathBuf) -> Result<Self, String> {
        let agents = FsAgentStore::open(&data_dir)?;
        let configs = FsConfigBackend::open(&data_dir)?;
        Self::with_stores(
            Box::new(agents),
            Box::new(configs),
            Box::new(clock::SystemClock),
        )
    }

    /// Builds the state on the adapters of `records` (SRV-state-stores-contract-pair), restoring every persisted
    /// Configuration and Agent record.
    ///
    /// # Errors
    /// Returns an error when a store cannot be opened or holds a record that does not decode.
    pub fn on(records: &dyn RecordStores) -> Result<Self, String> {
        Self::with_stores(
            records.agents()?,
            records.configs()?,
            Box::new(clock::SystemClock),
        )
    }
}

/// The default wiring of the package store to its filesystem adapter (DEV-ports-and-adapters).
impl domain::packages::PackageStore {
    /// Opens the store in the data directory `data_dir`, loading every persisted Package
    /// (PKG-signed-packages-and-delivery, SRV-state-stores-contract-pair).
    ///
    /// # Errors
    /// Returns an error when the store cannot be opened, or a Package in it cannot be read, does
    /// not match its recorded hash, or is in a layout this Server does not write.
    pub fn open(data_dir: std::path::PathBuf) -> Result<Self, String> {
        Self::with_backend(
            Box::new(FsPackageBackend::open(&data_dir)?),
            Box::new(FsBlobStore::open(&data_dir)?),
            clock::Elapsed::monotonic(),
        )
    }

    /// Opens the store in the data directory `data_dir` with the artifacts in the store `[blobs]`
    /// chooses (SRV-state-stores-contract-pair §14): the filesystem as [`open`](Self::open) does, or the bucket of
    /// `[blobs.s3]`. On the bucket, a referenced artifact it lacks and `data_dir/blobs/` holds is
    /// copied into it first (SRV-state-stores-contract-pair §19).
    ///
    /// # Errors
    /// Returns an error when the store cannot be opened, as [`open`](Self::open) does, when the
    /// bucket cannot be reached or listed, or when an artifact to copy does not match its name.
    pub fn open_with(
        data_dir: std::path::PathBuf,
        blobs: &config::BlobsConfig,
    ) -> Result<Self, String> {
        Self::open_on(
            &Records::Files(data_dir.clone()),
            Some(&data_dir),
            blobs,
            clock::Elapsed::monotonic(),
        )
        .map(|(store, _)| store)
    }

    /// [`open_with`](Self::open_with), the Package records in `records` (SRV-state-stores-contract-pair) and the bytes
    /// in the store `[blobs]` chooses, the filesystem's under `data_dir`, which is `None` only
    /// with PostgreSQL and S3 (SRV-state-stores-contract-pair §1).
    ///
    /// On the bucket the staging objects of every lease that is not live are deleted (clause 16),
    /// with PostgreSQL under the blob store's lock (clause 14) and by every sweep, and the cleanup
    /// comes back for the instance to run again whenever it takes over a lapsed lease. With the
    /// filesystem record store an upload is staged under `fs`, and everything staged is deleted at
    /// startup alone. On PostgreSQL the store is opened before the instance takes its lease, so
    /// that a bucket that fails leaves no lease behind, and it takes no upload until
    /// [`StagingCleanup::stage_under`](stores::s3::StagingCleanup::stage_under) names that lease. A
    /// sweep measures the time between the renewal of a mark and its deletion on `elapsed`
    /// (SRV-state-stores-contract-pair §14).
    ///
    /// # Errors
    /// As [`open_with`](Self::open_with), and when the filesystem blob store has no `data_dir`.
    pub fn open_on(
        records: &Records,
        data_dir: Option<&std::path::Path>,
        blobs: &config::BlobsConfig,
        elapsed: clock::Elapsed,
    ) -> Result<(Self, Option<stores::s3::StagingCleanup>), String> {
        let backend = records.packages()?;
        let Some(bucket) = blobs.s3() else {
            let data_dir =
                data_dir.ok_or_else(|| "the filesystem blob store needs data_dir".to_string())?;
            return Self::with_backend(backend, Box::new(FsBlobStore::open(data_dir)?), elapsed)
                .map(|store| (store, None));
        };
        let (store, live, hold): (_, stores::s3::LiveLeases, stores::s3::HoldBlobs) = match records
        {
            // One Server and no lease: every staging object is a leftover, and nobody else
            // sweeps.
            Records::Files(_) => {
                let store = stores::s3::S3BlobStore::open(bucket)?;
                store.clean_staging_with(&|| Ok(std::collections::HashSet::new()))?;
                (
                    store,
                    Arc::new(|| Ok(std::collections::HashSet::new())),
                    Arc::new(|| Ok(domain::blobs::BlobHold::none())),
                )
            }
            // The startup cleanup runs in the sweep of `with_backend`, under the lock.
            Records::Postgres(database) => {
                let (live, hold) = (database.clone(), database.clone());
                let live: stores::s3::LiveLeases = Arc::new(move || live.live_leases());
                (
                    stores::s3::S3BlobStore::open(bucket)?
                        .awaiting_a_lease()
                        .with_live(live.clone()),
                    live,
                    Arc::new(move || hold.hold_blobs()),
                )
            }
        };
        let cleanup = stores::s3::StagingCleanup::new(store.clone(), live, hold);
        if let Some(data_dir) = data_dir {
            let referenced: Vec<String> = backend
                .load()?
                .iter()
                .flat_map(|package| package.entries.values())
                .map(|entry| hex::encode(&entry.content_hash))
                .collect();
            stores::s3::copy_from_filesystem(
                &data_dir.join(stores::fs::BLOBS),
                referenced.iter().map(String::as_str),
                &store,
            )?;
        }
        Self::with_backend(backend, Box::new(store), elapsed).map(|store| (store, Some(cleanup)))
    }
}

/// The default wiring of the package offering to the Deployments' filesystem adapter (DEV-ports-and-adapters).
impl PackageOffering {
    /// Arms the **Deployments** beside the package store, from `deployments/` in the data
    /// directory `data_dir` (PKG-signed-packages-and-delivery, SRV-state-stores-contract-pair).
    ///
    /// # Errors
    /// Returns an error when the Deployments cannot be opened or one of them cannot be read.
    pub fn new(
        data_dir: &std::path::Path,
        store: domain::packages::PackageStore,
    ) -> Result<Self, String> {
        let backend = FsDeploymentBackend::open(data_dir)?;
        let deployments = DeploymentStore::open(Box::new(backend))?;
        Ok(Self::with_deployments(store, deployments))
    }

    /// Arms the Deployments of `records` beside the package store (SRV-state-stores-contract-pair).
    ///
    /// # Errors
    /// Returns an error when the Deployments cannot be opened or one of them does not decode.
    pub fn on(
        records: &dyn RecordStores,
        store: domain::packages::PackageStore,
    ) -> Result<Self, String> {
        let deployments = DeploymentStore::open(records.deployments()?)?;
        Ok(Self::with_deployments(store, deployments))
    }
}

/// The default wiring of the bootstrap record to its filesystem adapter (DEV-ports-and-adapters, SRV-state-stores-contract-pair).
impl trust::bootstrap::BootstrapCertificates {
    /// Opens the record in the data directory `data_dir`, one file per certificate under
    /// `bootstrap/` (SRV-state-stores-contract-pair), forgetting what has ended.
    ///
    /// # Errors
    /// Returns an error when the directory cannot be opened or a file in it cannot be read.
    pub fn on_disk(
        signer: Option<Box<dyn trust::bootstrap::BootstrapSigner>>,
        data_dir: &std::path::Path,
        clock: Arc<dyn domain::time::Clock>,
    ) -> Result<Self, String> {
        Self::open(
            signer,
            Box::new(stores::fs::FsBootstrapStore::open(data_dir)?),
            clock,
        )
    }

    /// Opens the record in `records` (SRV-state-stores-contract-pair), forgetting what has ended.
    ///
    /// # Errors
    /// Returns an error when the store cannot be opened or read.
    pub fn on(
        signer: Option<Box<dyn trust::bootstrap::BootstrapSigner>>,
        records: &dyn RecordStores,
        clock: Arc<dyn domain::time::Clock>,
    ) -> Result<Self, String> {
        Self::open(signer, records.bootstrap()?, clock)
    }
}

/// The **Agent plane** (SEC-tls13-transports-bounded): the OpAMP endpoint, guarded by Admission (SEC-admission-bootstrap-ca-optional), and the
/// package download route beside it — behind the same handshake, and reached only with a
/// certificate of the fleet (SEC-admission-bootstrap-ca-optional §18).
///
/// The download lives here rather than with the rest of `/api/v1` because the split between the
/// two planes is by *audience*, not by path: this route is the one an Agent calls, and its
/// `download_url` is resolved against the Agent's own endpoint.
pub fn agent_app(state: Arc<AppState>, admission: agent_plane::agent_cases::Admission) -> Router {
    // The plane reaches state through its use cases alone (SRV-server-grouped-and-ranked §4).
    let cases = Arc::new(agent_plane::agent_cases::AgentCases::new(state, admission));
    agent_plane::transport::router(cases.clone()).merge(agent_plane::transport::guard_download(
        agent_plane::transport::download_router(cases.clone()),
        cases,
    ))
}

/// The **enrolment listener** (SEC-enrolment-bootstrap-or-token §9): `/v1/opamp` alone, admitted by
/// an enrolment token instead of a client certificate, for an enrolment request and nothing else.
pub fn enrolment_app(
    state: Arc<AppState>,
    admission: agent_plane::agent_cases::Admission,
) -> Router {
    agent_plane::transport::enrolment_router(Arc::new(agent_plane::agent_cases::AgentCases::new(
        state, admission,
    )))
}

/// The **Operator plane** (SEC-tls13-transports-bounded): the REST API, its OpenAPI document and docs page, and the
/// bundled UI — on their own listener, guarded as a whole by `[rest.auth]` when one is configured
/// (SEC-admission-bootstrap-ca-optional). Without it the plane is open, which is what its loopback default is for.
pub fn operator_app(
    state: Arc<AppState>,
    auth: Option<operator_plane::operator_cases::OperatorAuth>,
) -> Router {
    // The plane reaches state through its use cases alone (SRV-server-grouped-and-ranked §4).
    operator_plane::api::router(Arc::new(
        operator_plane::operator_cases::OperatorCases::new(state, auth),
    ))
}
