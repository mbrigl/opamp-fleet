//! Every store the Server has, as a program that can open all of them hands them to
//! [`program`](fleet_server::program): the records in files or in PostgreSQL, the artifacts in
//! files or in a bucket, and the lease, the notices and the presence of an instance on PostgreSQL
//! (SRV-ha-server-own-crate §2).

use std::path::PathBuf;
use std::sync::Arc;

use tracing::{info, warn};

use fleet_server::config::{BlobsConfig, ServerConfig};
use fleet_server::domain::packages::PackageStore;
use fleet_server::fleet::AppState;
use fleet_server::program::{
    load_config, AuditAdapters, Command, HeldLease, Opening, Program, Stores, VerifiedRecord,
};
use fleet_server::stores::s3;
use fleet_server::{FileRecords, RecordStores};

use crate::stores::postgres;

/// Where the Server keeps its records (SRV-state-stores-contract-pair §1): files under `data_dir`, or one
/// PostgreSQL database. The composition root asks it for each port's adapter, so the rest of the
/// Server names the ports alone.
pub enum Records {
    /// One file per record under `data_dir` (SRV-state-stores-contract-pair).
    Files(FileRecords),
    /// One PostgreSQL database, shared by the instances on it (SRV-state-stores-contract-pair).
    Postgres(Arc<postgres::Database>),
}

impl Records {
    /// Opens the store `[database]` chooses: the data directory, its layout created owner-only
    /// and checked, and with PostgreSQL the database, its lock taken and its schema applied, its
    /// sweeps marking under `instance_id`, the id its first lease is taken under.
    ///
    /// # Errors
    /// Returns an error naming the path or the key when the data directory or the database cannot
    /// be opened.
    pub fn open(config: &ServerConfig, instance_id: Option<String>) -> Result<Self, String> {
        let Some(database) = config.database.postgres() else {
            return FileRecords::open(config).map(Records::Files);
        };
        // With S3 too the Server keeps nothing on its disk and has no data directory
        // (SRV-state-stores-contract-pair §1).
        if let Some(data_dir) = config.data_dir() {
            fleet_server::stores::fs::open_data_dir_beside_database(data_dir)
                .map_err(|e| format!("data_dir: {e}"))?;
        }
        let exclusive = match config.alone_on_its_database() {
            Some(because) => postgres::Exclusive::Alone(because),
            None => postgres::Exclusive::Shared,
        };
        let opened = postgres::Database::open(
            database,
            postgres::Opening {
                exclusive,
                instance_id,
                ..postgres::Opening::default()
            },
        )?;
        Ok(Records::Postgres(opened))
    }
}

impl RecordStores for Records {
    fn agents(&self) -> Result<Box<dyn fleet_server::domain::agent_store::AgentStore>, String> {
        match self {
            Records::Files(files) => files.agents(),
            Records::Postgres(db) => Ok(Box::new(postgres::PgAgentStore::open(db.clone())?)),
        }
    }

    fn configs(&self) -> Result<Box<dyn fleet_server::domain::configs::ConfigBackend>, String> {
        match self {
            Records::Files(files) => files.configs(),
            Records::Postgres(db) => Ok(Box::new(postgres::PgConfigBackend::new(db.clone()))),
        }
    }

    fn deployments(
        &self,
    ) -> Result<Box<dyn fleet_server::domain::deployments::DeploymentBackend>, String> {
        match self {
            Records::Files(files) => files.deployments(),
            Records::Postgres(db) => Ok(Box::new(postgres::PgDeploymentBackend::new(db.clone()))),
        }
    }

    fn packages(&self) -> Result<Box<dyn fleet_server::domain::packages::PackageBackend>, String> {
        match self {
            Records::Files(files) => files.packages(),
            Records::Postgres(db) => Ok(Box::new(postgres::PgPackageBackend::new(db.clone()))),
        }
    }

    fn bootstrap(&self) -> Result<Box<dyn fleet_server::trust::bootstrap::BootstrapStore>, String> {
        match self {
            Records::Files(files) => files.bootstrap(),
            Records::Postgres(db) => Ok(Box::new(postgres::PgBootstrapStore::new(db.clone()))),
        }
    }

    fn enrolment(&self) -> Box<dyn fleet_server::trust::enrolment::EnrolmentStore> {
        match self {
            Records::Files(files) => files.enrolment(),
            Records::Postgres(db) => Box::new(postgres::PgEnrolmentStore::new(db.clone())),
        }
    }

    fn enrolment_tokens(
        &self,
    ) -> Box<dyn fleet_server::trust::enrolment_token::EnrolmentTokenStore> {
        match self {
            Records::Files(files) => files.enrolment_tokens(),
            Records::Postgres(db) => Box::new(postgres::PgEnrolmentTokenStore::new(db.clone())),
        }
    }

    fn floors(&self) -> Box<dyn fleet_server::domain::floors::FloorStore> {
        match self {
            Records::Files(files) => files.floors(),
            Records::Postgres(db) => Box::new(postgres::PgFloorStore::new(db.clone())),
        }
    }

    fn ledger(&self) -> Result<Box<dyn fleet_server::trust::revocation::LedgerStore>, String> {
        match self {
            Records::Files(files) => files.ledger(),
            Records::Postgres(db) => Ok(Box::new(postgres::PgLedgerStore::new(db.clone()))),
        }
    }
}

/// Opens the Packages with their records in `records` (SRV-state-stores-contract-pair) and their
/// bytes in the store `[blobs]` chooses (SRV-state-stores-contract-pair §14): files under
/// `data_dir`, which is `None` only with PostgreSQL and S3 (SRV-state-stores-contract-pair §1), or
/// the bucket of `[blobs.s3]`. On the bucket, a referenced artifact it lacks and `data_dir/blobs/`
/// holds is copied into it first (SRV-state-stores-contract-pair §19).
///
/// On the bucket the staging objects of every lease that is not live are deleted (clause 16),
/// with PostgreSQL under the blob store's lock (clause 14) and by every sweep, and the cleanup
/// comes back for the instance to run again whenever it takes over a lapsed lease. With the
/// filesystem record store an upload is staged under `fs`, and everything staged is deleted at
/// startup alone. On PostgreSQL the store is opened before the instance takes its lease, so
/// that a bucket that fails leaves no lease behind, and it takes no upload until
/// [`StagingCleanup::stage_under`](s3::StagingCleanup::stage_under) names that lease. A
/// sweep measures the time between the renewal of a mark and its deletion on `elapsed`
/// (SRV-state-stores-contract-pair §14).
///
/// # Errors
/// Returns an error when the store cannot be opened, or a Package in it cannot be read, does
/// not match its recorded hash, or is in a layout this Server does not write; when the bucket
/// cannot be reached or listed; when an artifact to copy does not match its name; and when the
/// filesystem blob store has no `data_dir`.
pub fn open_packages(
    records: &Records,
    data_dir: Option<&std::path::Path>,
    blobs: &BlobsConfig,
    elapsed: fleet_server::clock::Elapsed,
) -> Result<(PackageStore, Option<s3::StagingCleanup>), String> {
    let backend = records.packages()?;
    let Some(bucket) = blobs.s3() else {
        let data_dir =
            data_dir.ok_or_else(|| "the filesystem blob store needs data_dir".to_string())?;
        return PackageStore::with_backend(
            backend,
            Box::new(fleet_server::stores::fs::FsBlobStore::open(data_dir)?),
            elapsed,
        )
        .map(|store| (store, None));
    };
    let (store, live, hold): (_, s3::LiveLeases, s3::HoldBlobs) = match records {
        // One Server and no lease: every staging object is a leftover, and nobody else
        // sweeps.
        Records::Files(_) => {
            let store = s3::S3BlobStore::open(bucket)?;
            store.clean_staging_with(&|| Ok(std::collections::HashSet::new()))?;
            (
                store,
                Arc::new(|| Ok(std::collections::HashSet::new())),
                Arc::new(|| Ok(fleet_server::domain::blobs::BlobHold::none())),
            )
        }
        // The startup cleanup runs in the sweep of `with_backend`, under the lock.
        Records::Postgres(database) => {
            let (live, hold) = (database.clone(), database.clone());
            let live: s3::LiveLeases = Arc::new(move || live.live_leases());
            (
                s3::S3BlobStore::open(bucket)?
                    .awaiting_a_lease()
                    .with_live(live.clone()),
                live,
                Arc::new(move || hold.hold_blobs()),
            )
        }
    };
    let cleanup = s3::StagingCleanup::new(store.clone(), live, hold);
    if let Some(data_dir) = data_dir {
        let referenced: Vec<String> = backend
            .load()?
            .iter()
            .flat_map(|package| package.entries.values())
            .map(|entry| hex::encode(&entry.content_hash))
            .collect();
        s3::copy_from_filesystem(
            &data_dir.join(fleet_server::stores::fs::BLOBS),
            referenced.iter().map(String::as_str),
            &store,
        )?;
    }
    PackageStore::with_backend(backend, Box::new(store), elapsed)
        .map(|store| (store, Some(cleanup)))
}

/// The commands that copy into the shared stores.
pub const COMMANDS: &[Command] = &[
    Command {
        name: "migrate-to-postgres",
        usage: "migrate-to-postgres --from <data_dir> [--data-dir <new>] [--config <server.toml>]",
        run: migrate_to_postgres,
    },
    Command {
        name: "blobs-to-s3",
        usage: "blobs-to-s3 --data-dir <data_dir> [--config <server.toml>]",
        run: blobs_to_s3,
    },
];

/// The stores of one Server, as `[database]` and `[blobs]` choose them.
struct Shared<'a> {
    config: &'a ServerConfig,
    elapsed: fleet_server::clock::Elapsed,
    logged: fleet_server::instance::LoggedId,
    records: Records,
    /// The id the first lease is taken under, on PostgreSQL.
    instance_id: Option<String>,
    /// The cleanup of the bucket's staging objects, until the lease runs it.
    staging: Option<s3::StagingCleanup>,
    lease: Option<crate::instance::Lease>,
    presence: Option<crate::instance::PresenceBatches>,
}

/// Opens the stores the configuration names, each of them.
///
/// # Errors
/// As [`Records::open`].
pub fn open(opening: Opening<'_>) -> Result<Box<dyn Stores + '_>, String> {
    let Opening {
        config,
        elapsed,
        logged,
    } = opening;
    // On PostgreSQL the instance id is made as soon as the store is known, so that every line
    // from here on names it, and the first lease is taken under it
    // (SRV-peer-is-host-or-certificate §1).
    let instance_id = match config.database.postgres() {
        Some(_) => Some(postgres::new_instance_id()?),
        None => None,
    };
    if let Some(id) = &instance_id {
        logged.name(id.clone());
    }
    // The data directory, its layout created owner-only and checked before any store opens, and
    // with PostgreSQL the database, its lock taken and its schema applied. Its startup sweep marks
    // what it deletes under the lease the instance takes next, which another instance's sweep
    // leaves (SRV-state-stores-contract-pair §14).
    let records = Records::open(config, instance_id.clone())?;
    if let Records::Postgres(database) = &records {
        info!(database = %database.name(), "keeping the records in PostgreSQL");
    }
    Ok(Box::new(Shared {
        config,
        elapsed,
        logged,
        records,
        instance_id,
        staging: None,
        lease: None,
        presence: None,
    }))
}

#[async_trait::async_trait]
impl Stores for Shared<'_> {
    fn records(&self) -> &dyn RecordStores {
        &self.records
    }

    fn packages(&mut self) -> Result<PackageStore, String> {
        let (store, staging) = open_packages(
            &self.records,
            self.config.data_dir(),
            &self.config.blobs,
            self.elapsed.clone(),
        )?;
        self.staging = staging;
        Ok(store)
    }

    fn take_lease(
        &mut self,
        export: Option<fleet_server::stores::audit_export::Sink>,
    ) -> Result<Option<HeldLease>, String> {
        let (Records::Postgres(database), Some(instance_id)) = (&self.records, &self.instance_id)
        else {
            return Ok(None);
        };
        // The audit files a Server on PostgreSQL kept before its record moved into the
        // database stay as the archive, which the first chain names (SEC-audit-records-chained §9).
        // Only while the database holds no chain: a later start never reads them.
        // With S3 too there is no data directory, and no archive to offer.
        let archive = match self.config.data_dir() {
            Some(data_dir) => {
                postgres::archive_in(database, &data_dir.join(fleet_server::stores::fs::AUDIT))?
            }
            None => None,
        };
        // What every lease of this instance records, and where the lines its takes write go.
        let terms = postgres::Terms {
            audit_key_label: self.config.audit.key_label.clone(),
            archive,
            export,
            planes: self.config.planes(),
        };
        let lease = crate::instance::Lease::take_as(
            database.clone(),
            self.config.database.lease(),
            &host_name(),
            instance_id.clone(),
            self.elapsed.clone(),
            terms,
        )?;
        self.logged.follow(lease.held());
        // On the bucket, this instance's uploads are staged under its lease, and whenever it takes
        // over a lapsed lease, the uploads that lease left go
        // (SRV-state-stores-contract-pair §16).
        if let Some(staging) = self.staging.take() {
            staging.stage_under(lease.held());
            lease.on_each_takeover(move || staging.run());
        }
        let held = HeldLease {
            held: lease.held(),
            proof: lease.proof(),
        };
        self.lease = Some(lease);
        Ok(Some(held))
    }

    fn audit(&self, signed: bool) -> Result<AuditAdapters, String> {
        if let (Records::Postgres(database), Some(lease)) = (&self.records, &self.lease) {
            return Ok((
                Box::new(postgres::PgAuditStore::new(database.clone(), lease.held())),
                Box::new(postgres::Checkpoints::new(database.clone(), lease.held())),
            ));
        }
        let data_dir = self
            .config
            .data_dir()
            .ok_or_else(|| "the audit record in files needs data_dir".to_string())?;
        fleet_server::audit_in_files(data_dir, signed)
    }

    /// On PostgreSQL the record goes back `[audit] retain_days`: pruned at startup and once a day
    /// after (SRV-state-stores-contract-pair §12).
    fn audit_started(&self, audit: &Arc<fleet_server::stores::audit_log::AuditLog>) {
        if let (Records::Postgres(database), Some(lease)) = (&self.records, &self.lease) {
            postgres::prune_daily(
                database.clone(),
                audit.clone(),
                lease.held(),
                self.config.audit.retain_days(),
            );
        }
    }

    /// The revocations, and every other change, of the other instances followed
    /// (SRV-peer-is-host-or-certificate §9–§11), and the presence of the Agents this instance
    /// carries written in batches under its lease (SRV-fleet-record-agents-hosts §4). Without the
    /// Agent plane the instance carries no Agent and writes no presence
    /// (SRV-peer-is-host-or-certificate §24).
    fn serving(&mut self, state: &Arc<AppState>) {
        let (Records::Postgres(database), Some(lease)) = (&self.records, &self.lease) else {
            return;
        };
        state.serve_under(lease.held());
        let proof = lease.proof();
        state.answer_while(move || proof.holds());
        self.presence = self
            .config
            .database
            .presence_interval()
            .filter(|_| self.config.planes().agent)
            .map(|interval| crate::instance::write_presence(state.clone(), lease.held(), interval));
        crate::instance::follow(database, state.clone(), Some(lease.list_versions()));
        crate::instance::retry_unmarks(state.clone(), self.config.database.lease().renew);
    }

    fn outdated(&self) -> Option<String> {
        match &self.records {
            Records::Postgres(database) => database.outdated(),
            Records::Files(_) => None,
        }
    }

    /// Writes the presence of every Agent once the periodic batches stopped, so none commits after
    /// it (SRV-peer-is-host-or-certificate §3).
    async fn served(&mut self, state: &Arc<AppState>) {
        if let Some(presence) = self.presence.take() {
            presence.stop().await;
        }
        let holder = self
            .lease
            .as_ref()
            .filter(|_| self.config.planes().agent)
            .and_then(|lease| lease.held().borrow().clone());
        if let Some(holder) = holder {
            if let Err(e) = state.write_presence(&holder) {
                warn!(error = %e, "could not write the presence of the agents before the lease goes");
            }
        }
    }

    async fn release(&mut self) {
        if let Some(lease) = self.lease.take() {
            lease.release().await;
        }
    }
}

/// `audit-verify --config <server.toml>`: every chain of the record in the database, with the
/// Server's own credentials, touching nothing (SEC-audit-records-chained §8).
///
/// # Errors
/// Returns an error when the database cannot be read.
pub fn verify_audit(
    database: &fleet_server::config::PostgresConfig,
    archive: Option<&std::path::Path>,
    check: Option<fleet_server::domain::audit::Check>,
) -> Result<VerifiedRecord, String> {
    let database = postgres::Database::open(
        database,
        postgres::Opening {
            migrations: None,
            ..postgres::Opening::default()
        },
    )?;
    let verified = postgres::verify_audit(&database, archive, check)?;
    Ok(VerifiedRecord {
        lines: verified.lines,
        failed: verified.failed,
        newest_checkpoint: verified.newest_checkpoint,
    })
}

/// `server-ha migrate-to-postgres --from <data_dir> [--data-dir <new>] [--config <server.toml>]`
/// (SRV-state-stores-contract-pair §27): copies the records of `data_dir` into
/// the database the configuration names, leaving the old directory as the backup and its audit
/// record as the archive the first chain links to. With the filesystem blob store the blobs go into
/// a new, empty `data_dir`; with S3 there is none, `--data-dir` is refused, and the blobs the
/// Package entries reference are uploaded into the bucket. It is run while the Server is stopped;
/// it takes the database's lock, so a Server still running against it stops the copy. Prints what
/// it copied, and exits non-zero when it could not copy all of it, leaving the database without
/// the Server's tables.
fn migrate_to_postgres(program: &Program, args: &mut dyn Iterator<Item = String>) -> ! {
    let (mut from, mut data_dir, mut config) = (None, None, None);
    while let Some(flag) = args.next() {
        let slot = match flag.as_str() {
            "--from" => &mut from,
            "--data-dir" => &mut data_dir,
            "--config" => &mut config,
            _ => program.usage(),
        };
        match args.next() {
            Some(path) if slot.is_none() => *slot = Some(PathBuf::from(path)),
            _ => program.usage(),
        }
    }
    let Some(from) = from else { program.usage() };
    let config = load_config(program, config).config;
    let Some(database) = config.database.postgres() else {
        eprintln!(
            "the configuration names no database — set [database] store = \"postgres\" and \
             [database.postgres], then copy again"
        );
        std::process::exit(1);
    };
    let (blobs, done) = match (config.blobs.s3(), &data_dir) {
        (Some(_), Some(_)) => {
            eprintln!(
                "--data-dir: with [blobs] store = \"s3\" the copy takes none, as a Server on \
                 PostgreSQL and S3 keeps nothing on its disk — the blobs go into the bucket; copy \
                 again without it"
            );
            std::process::exit(1);
        }
        (Some(bucket), None) => (
            postgres::Blobs::Bucket(bucket),
            format!(
                "copied into the database {} and the bucket {} — keep [database] store = \
                 \"postgres\" and [blobs] store = \"s3\", and start the Server; {} stays as the \
                 backup",
                database.dbname,
                bucket.bucket,
                from.display()
            ),
        ),
        (None, Some(data_dir)) => (
            postgres::Blobs::Files(data_dir),
            format!(
                "copied into the database {} and into {} — set data_dir to it in server.toml, \
                 keep [database] store = \"postgres\", and start the Server; {} stays as the \
                 backup",
                database.dbname,
                data_dir.display(),
                from.display()
            ),
        ),
        (None, None) => program.usage(),
    };
    match postgres::import_state(&from, blobs, database) {
        Ok(report) => {
            for line in &report.lines {
                println!("{line}");
            }
            println!("{done}");
            std::process::exit(0);
        }
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}

/// `server-ha blobs-to-s3 --data-dir <data_dir> [--config <server.toml>]`
/// (SRV-state-stores-contract-pair §19): uploads the artifacts of a Server
/// already on PostgreSQL with the filesystem blob store into the bucket the configuration names,
/// once, while no instance runs. The configuration is the one the Server will start with: the
/// database, the bucket, and no `data_dir`. Prints what it uploaded, and exits non-zero when an
/// entry's artifact is missing from the bucket afterwards.
fn blobs_to_s3(program: &Program, args: &mut dyn Iterator<Item = String>) -> ! {
    let (mut data_dir, mut config) = (None, None);
    while let Some(flag) = args.next() {
        let slot = match flag.as_str() {
            "--data-dir" => &mut data_dir,
            "--config" => &mut config,
            _ => program.usage(),
        };
        match args.next() {
            Some(path) if slot.is_none() => *slot = Some(PathBuf::from(path)),
            _ => program.usage(),
        }
    }
    let Some(data_dir) = data_dir else {
        program.usage()
    };
    let config = load_config(program, config).config;
    let (Some(database), Some(bucket)) = (config.database.postgres(), config.blobs.s3()) else {
        eprintln!(
            "the configuration names no database or no bucket — set [database] store = \
             \"postgres\" and [blobs] store = \"s3\" as the Server will start, then run again"
        );
        std::process::exit(1);
    };
    match postgres::blobs_to_s3(&data_dir, database, bucket) {
        Ok(report) => {
            for line in &report.lines {
                println!("{line}");
            }
            println!(
                "the bucket {} holds every artifact the database {} names — start the Server; {} \
                 is no longer read, and removing it is yours",
                bucket.bucket,
                database.dbname,
                data_dir.display()
            );
            std::process::exit(0);
        }
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}

/// The name of the host the Server runs on, which its lease records: the kernel's on Linux, where
/// the Server ships, and the `HOSTNAME` variable elsewhere.
fn host_name() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .ok()
        .or_else(|| std::env::var("HOSTNAME").ok())
        .map(|name| name.trim().to_string())
        .unwrap_or_default()
}
