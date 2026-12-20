//! The tests of the fleet that open a database (SRV-ha-server-own-crate §9), by the context of the
//! fleet they test. What they share with the tests of `fleet-server` is its feature `testing`;
//! what they share among themselves, an instance on PostgreSQL, stands here.

mod delivery;
mod ownership;
mod placement;
mod rollout;
mod session;
mod views;

use std::sync::Arc;

use fleet_server::clock::{Elapsed, SystemClock};
use fleet_server::config::BlobsConfig;
use fleet_server::domain::agent_store::AgentStore;
use fleet_server::domain::packages::PackageStore;
use fleet_server::fleet::{AppState, PackageOffering};
use fleet_server::stores::postgres::{Database, PgAgentStore, PgConfigBackend, PgLedgerStore};
use fleet_server::trust::revocation::Revocations;
use fleet_server::Records;
use hivevm_opamp::uid::InstanceUid;

/// An instance on `database`, its Agent records in `agents`, and the host register on the
/// database read at once: what another instance binds after this is not known to it.
fn on_postgres(database: &Arc<Database>, agents: Box<dyn AgentStore>) -> AppState {
    let revocations = Revocations::open(
        Box::new(PgLedgerStore::new(database.clone())),
        Arc::new(SystemClock),
        Vec::new(),
    )
    .expect("revocations");
    AppState::with_stores(
        agents,
        Box::new(PgConfigBackend::new(database.clone())),
        Box::new(SystemClock),
    )
    .expect("state")
    .with_revocations(Some(Arc::new(revocations)))
}

/// An instance on PostgreSQL with package delivery, its blobs under `dir`.
fn delivering_on(
    database: &Arc<Database>,
    agents: Box<dyn AgentStore>,
    dir: &std::path::Path,
) -> AppState {
    let records = Records::Postgres(database.clone());
    let (packages, _) = PackageStore::open_on(
        &records,
        Some(dir),
        &BlobsConfig::default(),
        Elapsed::monotonic(),
    )
    .expect("packages");
    on_postgres(database, agents).with_packages(Some(
        PackageOffering::on(&records, packages).expect("deployments"),
    ))
}

/// The Deployment the stored assignment of `uid` was released through.
fn released_through(database: &Arc<Database>, uid: &InstanceUid) -> Option<String> {
    PgAgentStore::new(database.clone())
        .get(uid)
        .expect("read")
        .and_then(|stored| stored.assignment)
        .map(|assignment| assignment.deployment)
}
