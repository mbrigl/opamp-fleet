//! The OpAMP Fleet Server (DEV-programs-run-on-tokio-axum, SEC-tls13-transports-bounded): the
//! control plane that tells Agents which configuration they should run and records what they report
//! back.
//!
//! A library crate so integration tests can assemble the exact router the binary serves.

#![forbid(unsafe_code)]

pub mod agent_plane;
pub mod clock;
pub mod config;
pub mod domain;
pub mod files;
pub mod fleet;
pub mod instance;
pub mod listeners;
pub mod migrate;
pub mod operator_plane;
pub mod program;
pub mod stores;
#[cfg(any(test, feature = "testing"))]
pub mod test_support;
pub mod trust;

use std::sync::Arc;

use axum::Router;

use domain::deployments::DeploymentStore;
use fleet::{AppState, PackageOffering};
use stores::fs::{
    FsAgentStore, FsBlobStore, FsConfigBackend, FsDeploymentBackend, FsPackageBackend,
};

/// An error of the data directory, naming the key that chose it: a Server given none falls back
/// to `fleet-data` in its working directory, which the operator may not have meant.
fn named(error: String) -> String {
    format!("data_dir: {error}")
}

/// Locks the `data_dir` `config` names, where it names one, so that no second Server uses it
/// (SRV-one-server-per-data-dir). The Server takes it before it opens its stores.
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

/// The records in files under a `data_dir`, one file per record (SRV-state-stores-contract-pair
/// §1). The composition root asks it for each port's adapter, so the rest of the Server names the
/// ports alone.
pub struct FileRecords(std::path::PathBuf);

impl FileRecords {
    /// The records under `data_dir`, whose layout stands already.
    #[must_use]
    pub fn in_dir(data_dir: &std::path::Path) -> Self {
        FileRecords(data_dir.to_path_buf())
    }

    /// Opens the data directory `config` names, its layout created owner-only and checked, with
    /// `blobs/` in it where the artifacts are kept as files.
    ///
    /// # Errors
    /// Returns an error naming the key or the path when the data directory is not set or cannot be
    /// opened.
    pub fn open(config: &config::ServerConfig) -> Result<Self, String> {
        let data_dir = config
            .data_dir()
            .ok_or_else(|| "the filesystem record store needs data_dir".to_string())?;
        stores::fs::open_data_dir(data_dir, config.blobs.s3().is_none()).map_err(named)?;
        Ok(FileRecords::in_dir(data_dir))
    }
}

impl RecordStores for FileRecords {
    fn agents(&self) -> Result<Box<dyn domain::agent_store::AgentStore>, String> {
        Ok(Box::new(FsAgentStore::open(&self.0)?))
    }

    fn configs(&self) -> Result<Box<dyn domain::configs::ConfigBackend>, String> {
        Ok(Box::new(FsConfigBackend::open(&self.0)?))
    }

    fn deployments(&self) -> Result<Box<dyn domain::deployments::DeploymentBackend>, String> {
        Ok(Box::new(FsDeploymentBackend::open(&self.0)?))
    }

    fn packages(&self) -> Result<Box<dyn domain::packages::PackageBackend>, String> {
        Ok(Box::new(FsPackageBackend::open(&self.0)?))
    }

    fn bootstrap(&self) -> Result<Box<dyn trust::bootstrap::BootstrapStore>, String> {
        Ok(Box::new(stores::fs::FsBootstrapStore::open(&self.0)?))
    }

    fn enrolment(&self) -> Box<dyn trust::enrolment::EnrolmentStore> {
        Box::new(stores::fs::FsEnrolmentStore::open(&self.0))
    }

    fn enrolment_tokens(&self) -> Box<dyn trust::enrolment_token::EnrolmentTokenStore> {
        Box::new(stores::fs::FsEnrolmentTokenStore::open(&self.0))
    }

    fn floors(&self) -> Box<dyn domain::floors::FloorStore> {
        Box::new(stores::fs::FsFloorStore::open(&self.0))
    }

    fn ledger(&self) -> Result<Box<dyn trust::revocation::LedgerStore>, String> {
        Ok(Box::new(stores::fs::FsLedgerStore::open(&self.0)?))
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
    /// (SRV-state-stores-contract-pair) — one JSON file per Agent, its labels inside, under
    /// `agents/`, and one per Configuration under `configurations/` — restoring every persisted
    /// Configuration and Agent record. A store that cannot be opened (or holds an unparsable file)
    /// fails startup loudly.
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

    /// Builds the state on the adapters of `records` (SRV-state-stores-contract-pair), restoring
    /// every persisted Configuration and Agent record.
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
}

/// The default wiring of the package offering to the Deployments' filesystem adapter
/// (DEV-ports-and-adapters).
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

/// The default wiring of the bootstrap record to its filesystem adapter (DEV-ports-and-adapters,
/// SRV-state-stores-contract-pair).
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

/// The **Agent plane** (SEC-tls13-transports-bounded): the OpAMP endpoint, guarded by Admission
/// (SEC-admission-bootstrap-ca-optional), and the package download route beside it — behind the
/// same handshake, and reached only with a certificate of the fleet
/// (SEC-admission-bootstrap-ca-optional §18).
///
/// The download lives here rather than with the rest of `/api/v1` because the split between the
/// two planes is by *audience*, not by path: this route is the one an Agent calls, and its
/// `download_url` is resolved against the Agent's own endpoint.
pub fn agent_app(state: Arc<AppState>, admission: agent_plane::agent_cases::Admission) -> Router {
    // The plane reaches state through its use cases alone
    // (SRV-groups-ranked-stores-behind-ports §4).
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

/// The **Operator plane** (SEC-tls13-transports-bounded): the REST API, its OpenAPI document and
/// docs page, and the bundled UI — on their own listener, guarded as a whole by `[rest.auth]` when
/// one is configured (SEC-admission-bootstrap-ca-optional). Without it the plane is open, which is
/// what its loopback default is for.
pub fn operator_app(
    state: Arc<AppState>,
    auth: Option<operator_plane::operator_cases::OperatorAuth>,
) -> Router {
    // The plane reaches state through its use cases alone
    // (SRV-groups-ranked-stores-behind-ports §4).
    operator_plane::api::router(Arc::new(
        operator_plane::operator_cases::OperatorCases::new(state, auth),
    ))
}
