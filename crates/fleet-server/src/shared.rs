//! Every store the Server has, as a program that can open all of them hands them to
//! [`program`](crate::program): the records in files or in PostgreSQL, the artifacts in files or in
//! a bucket, and the lease, the notices and the presence of an instance on PostgreSQL
//! (SRV-ha-server-own-crate §2).

use std::path::PathBuf;
use std::sync::Arc;

use tracing::{info, warn};

use crate::config::ServerConfig;
use crate::fleet::AppState;
use crate::program::{
    load_config, AuditAdapters, Command, HeldLease, Opening, Program, Stores, VerifiedRecord,
};
use crate::Records;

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
    elapsed: crate::clock::Elapsed,
    logged: crate::instance::LoggedId,
    records: Records,
    /// The id the first lease is taken under, on PostgreSQL.
    instance_id: Option<String>,
    /// The cleanup of the bucket's staging objects, until the lease runs it.
    staging: Option<crate::stores::s3::StagingCleanup>,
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
        Some(_) => Some(crate::stores::postgres::new_instance_id()?),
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
    fn records(&self) -> &dyn crate::RecordStores {
        &self.records
    }

    fn packages(&mut self) -> Result<crate::domain::packages::PackageStore, String> {
        let (store, staging) = crate::domain::packages::PackageStore::open_on(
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
        export: Option<crate::stores::audit_export::Sink>,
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
            Some(data_dir) => crate::stores::postgres::archive_in(
                database,
                &data_dir.join(crate::stores::fs::AUDIT),
            )?,
            None => None,
        };
        // What every lease of this instance records, and where the lines its takes write go.
        let terms = crate::stores::postgres::Terms {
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
                Box::new(crate::stores::postgres::PgAuditStore::new(
                    database.clone(),
                    lease.held(),
                )),
                Box::new(crate::stores::postgres::Checkpoints::new(
                    database.clone(),
                    lease.held(),
                )),
            ));
        }
        let data_dir = self
            .config
            .data_dir()
            .ok_or_else(|| "the audit record in files needs data_dir".to_string())?;
        crate::audit_in_files(data_dir, signed)
    }

    /// On PostgreSQL the record goes back `[audit] retain_days`: pruned at startup and once a day
    /// after (SRV-state-stores-contract-pair §12).
    fn audit_started(&self, audit: &Arc<crate::stores::audit_log::AuditLog>) {
        if let (Records::Postgres(database), Some(lease)) = (&self.records, &self.lease) {
            crate::stores::postgres::prune_daily(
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
/// Returns an error when the configuration names no database, or it cannot be read.
pub fn verify_audit(
    config: &ServerConfig,
    archive: Option<&std::path::Path>,
    check: Option<crate::domain::audit::Check>,
) -> Result<VerifiedRecord, String> {
    let Some(database) = config.database.postgres() else {
        return Err(
            "the configuration names no database — with [database] store = \"fs\" verify the \
             files: server audit-verify <data_dir>/audit"
                .to_string(),
        );
    };
    let database = crate::stores::postgres::Database::open(
        database,
        crate::stores::postgres::Opening {
            migrations: None,
            ..crate::stores::postgres::Opening::default()
        },
    )?;
    let verified = crate::stores::postgres::verify_audit(&database, archive, check)?;
    Ok(VerifiedRecord {
        lines: verified.lines,
        failed: verified.failed,
        newest_checkpoint: verified.newest_checkpoint,
    })
}

/// `server migrate-to-postgres --from <data_dir> [--data-dir <new>] [--config <server.toml>]`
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
    let config = load_config(config).config;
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
            crate::stores::postgres::Blobs::Bucket(bucket),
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
            crate::stores::postgres::Blobs::Files(data_dir),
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
    match crate::stores::postgres::import_state(&from, blobs, database) {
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

/// `server blobs-to-s3 --data-dir <data_dir> [--config <server.toml>]`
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
    let config = load_config(config).config;
    let (Some(database), Some(bucket)) = (config.database.postgres(), config.blobs.s3()) else {
        eprintln!(
            "the configuration names no database or no bucket — set [database] store = \
             \"postgres\" and [blobs] store = \"s3\" as the Server will start, then run again"
        );
        std::process::exit(1);
    };
    match crate::stores::postgres::blobs_to_s3(&data_dir, database, bucket) {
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
