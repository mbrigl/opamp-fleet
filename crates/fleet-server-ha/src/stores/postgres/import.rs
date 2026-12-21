//! `server-ha migrate-to-postgres` (SRV-state-stores-contract-pair §27): an existing `data_dir`
//! copied into PostgreSQL while the Server is stopped.
//!
//! The database is checked first: it must hold none of the Server's tables, and nothing is created
//! before it has been found so. Every record of the old `data_dir` is then read in place through
//! the filesystem adapters, reading only, so a record that would fail a Server's startup fails here
//! before anything is written, and no record is copied anywhere to be read. With the filesystem
//! blob store, the blobs are copied byte for byte into the new `data_dir`; with S3 there is no new
//! `data_dir`, and the blobs the Package entries reference are uploaded into the bucket. The audit
//! record is not copied: the old `audit/` stays as the closed archive, and the `seq` and the hash
//! of its last entry are recorded for the first chain the database opens to name as its
//! predecessor. Then the schema and every record are written in one transaction, so a copy that
//! fails leaves the database without the Server's tables, and the new `data_dir` empty but for its
//! `server.lock` (SRV-one-server-per-data-dir §5). Where the answer to the commit is lost, the
//! database may hold the records, and the copy says so. The old `data_dir` is locked against a
//! running Server where it holds a `server.lock`, and only read — no directory created, no mode
//! changed, no file removed: it stays as the backup. Moving records back from PostgreSQL to files
//! is not provided.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use hivevm_opamp::uid::InstanceUid;

use super::{client, schema, sql, Database, Exclusive, Opening, IMPORT_TIMEOUT};
use fleet_server::domain::agent_store::{AgentStore as _, PersistedAgent};
use fleet_server::domain::blobs::BlobStore as _;
use fleet_server::domain::configs::{ConfigBackend as _, Configuration};
use fleet_server::domain::deployments::{Deployment, DeploymentBackend as _};
use fleet_server::domain::floors::{Floor, FloorStore as _};
use fleet_server::domain::packages::{Package, PackageBackend as _};
use fleet_server::stores::fs;
use fleet_server::stores::sections::{PostgresConfig, S3BlobsConfig};
use fleet_server::trust::bootstrap::{BootstrapStore as _, Entry as BootstrapEntry};
use fleet_server::trust::enrolment::{EnrolmentStore as _, Persisted};
use fleet_server::trust::enrolment_token::{EnrolmentTokenStore as _, Token};
use fleet_server::trust::revocation::{Ledger, LedgerStore as _};

/// What the copy carried, one line per kind, for the operator to read.
#[derive(Debug, Default)]
pub struct Report {
    pub lines: Vec<String>,
}

/// Every record of a `data_dir`, as its filesystem adapters read it.
struct Records {
    configurations: Vec<Configuration>,
    deployments: Vec<Deployment>,
    packages: Vec<Package>,
    agents: HashMap<InstanceUid, PersistedAgent>,
    ledger: Ledger,
    bootstrap: Vec<(BootstrapEntry, Option<Vec<u8>>)>,
    enrolment: Option<Persisted>,
    tokens: Vec<Token>,
    floors: std::collections::BTreeMap<String, Floor>,
}

impl Records {
    /// Reads every record under `root` through the filesystem adapters, as a Server's startup does.
    fn read(root: &Path) -> Result<Self, String> {
        let bootstrap_store = fs::FsBootstrapStore::open(root)?;
        let mut bootstrap = Vec::new();
        for entry in bootstrap_store.load()? {
            let file = bootstrap_store.p12(&entry.id)?;
            bootstrap.push((entry, file));
        }
        Ok(Records {
            configurations: fs::FsConfigBackend::open(root)?.load()?,
            deployments: fs::FsDeploymentBackend::open(root)?.load()?,
            packages: fs::FsPackageBackend::open(root)?.load()?,
            agents: fs::FsAgentStore::open(root)?.load()?,
            ledger: fs::FsLedgerStore::open(root)?.load()?,
            bootstrap,
            enrolment: fs::FsEnrolmentStore::open(root).load()?,
            tokens: fs::FsEnrolmentTokenStore::open(root).list()?,
            floors: fs::FsFloorStore::open(root).load()?,
        })
    }

    fn lines(&self) -> Vec<String> {
        let revisions: usize = self
            .configurations
            .iter()
            .map(|config| config.retained.len())
            .sum();
        let p12 = self
            .bootstrap
            .iter()
            .filter(|(_, file)| file.is_some())
            .count();
        vec![
            format!(
                "{} configurations with {revisions} retained revisions",
                self.configurations.len()
            ),
            format!("{} deployments", self.deployments.len()),
            format!("{} packages", self.packages.len()),
            format!("{} agents", self.agents.len()),
            format!("{} hosts", self.ledger.hosts.len()),
            format!("{} certificates in the register", self.ledger.issued.len()),
            format!("{} revocations", self.ledger.revocations.len()),
            format!(
                "{} bootstrap certificates, {p12} with a PKCS#12 file",
                self.bootstrap.len()
            ),
            format!(
                "the enrolment window, {} pending requests and {} rejected keys",
                self.enrolment
                    .as_ref()
                    .map_or(0, |persisted| persisted.requests.len()),
                self.enrolment
                    .as_ref()
                    .map_or(0, |persisted| persisted.rejected.len())
            ),
            format!("{} enrolment tokens", self.tokens.len()),
            format!("{} package floors", self.floors.len()),
        ]
    }

    /// Writes every record inside the caller's transaction.
    async fn write(self, client: &impl super::Cached) -> Result<(), String> {
        for configuration in &self.configurations {
            super::configs::write(client, configuration).await?;
        }
        for deployment in &self.deployments {
            super::deployments::write(client, deployment).await?;
        }
        for package in &self.packages {
            super::packages::write(client, package).await?;
        }
        for (uid, record) in &self.agents {
            super::agents::write(client, uid, record).await?;
        }
        for issued in &self.ledger.issued {
            super::ledger::write_issued(client, issued).await?;
        }
        let revocations: Vec<(i32, fleet_server::trust::revocation::Revocation)> = self
            .ledger
            .revocations
            .into_iter()
            .enumerate()
            .map(|(position, entry)| (i32::try_from(position).expect("the list is bounded"), entry))
            .collect();
        super::ledger::write_revocations(client, &revocations).await?;
        for (host, entry) in &self.ledger.hosts {
            super::ledger::write_host(client, host, entry).await?;
            super::ledger::write_bindings(client, host, entry).await?;
        }
        for (entry, file) in &self.bootstrap {
            super::bootstrap::write(client, entry, file.as_deref()).await?;
        }
        if let Some(enrolment) = &self.enrolment {
            super::enrolment::write(client, enrolment).await?;
        }
        for token in &self.tokens {
            super::enrolment_token::write(client, token).await?;
        }
        for (agent_type, floor) in &self.floors {
            super::floors::write(client, agent_type, floor).await?;
        }
        Ok(())
    }
}

/// Where the copy puts the blobs (SRV-state-stores-contract-pair §27).
#[derive(Clone, Copy)]
pub enum Blobs<'a> {
    /// The filesystem blob store: `blobs/` is copied into this new, empty `data_dir`.
    Files(&'a Path),
    /// The bucket: every blob a Package entry references and the bucket lacks is uploaded from the
    /// old `data_dir/blobs/`. There is no new `data_dir`.
    Bucket(&'a S3BlobsConfig),
}

/// Copies the `data_dir` `from` into the database `config` names, and its blobs where `blobs`
/// says (SRV-state-stores-contract-pair §27).
///
/// # Errors
/// Returns an error naming what could not be read or copied, when the new `data_dir` is not empty
/// or not outside `from`, when the database holds any of the Server's tables, when a blob does not
/// match its name, and when a Package entry's blob is neither in the old `data_dir` nor in the
/// bucket; the database then holds none of the Server's tables. An error of the commit whose
/// outcome is not known says so, and how to tell.
pub fn run(from: &Path, blobs: Blobs<'_>, config: &PostgresConfig) -> Result<Report, String> {
    run_in(from, blobs, config, None)
}

/// [`run`] in the schema `schema` rather than the role's default.
pub(crate) fn run_in(
    from: &Path,
    blobs: Blobs<'_>,
    config: &PostgresConfig,
    schema: Option<&str>,
) -> Result<Report, String> {
    // Nothing is created or changed before the database has been found without the Server's
    // tables, and the old data_dir is only ever read (SRV-state-stores-contract-pair §27).
    if !from.is_dir() {
        return Err(format!("{} is not a data directory", from.display()));
    }
    let _read = fs::DataDirLock::shared(from)?;
    let to = match blobs {
        Blobs::Files(to) => to,
        Blobs::Bucket(bucket) => {
            let database = checked(config, schema)?;
            let store = crate::stores::s3::S3BlobStore::open(bucket)?;
            return copy(from, Target::Bucket(&store, bucket), &database);
        }
    };
    // The old data_dir is only read, and a Server reads no path its layout does not name, so a new
    // one inside would keep the old one from opening.
    if reaches_into(to, from)? {
        return Err(format!(
            "{} has to lie outside {}, which the copy only reads — name a new, empty directory \
             elsewhere as --data-dir",
            to.display(),
            from.display()
        ));
    }
    let refuse_unless_empty = || {
        if fs::is_empty(to)? {
            return Ok(());
        }
        Err(format!(
            "{} is not empty — name a new, empty directory as --data-dir",
            to.display()
        ))
    };
    refuse_unless_empty()?;
    let database = checked(config, schema)?;
    // Checked again under the lock, since another process may have written there meanwhile
    // (SRV-one-server-per-data-dir §5).
    let _written = fs::DataDirLock::exclusive(to)?;
    refuse_unless_empty()?;
    let copied = copy(from, Target::Dir(to), &database);
    if copied.is_err() {
        // `to` was empty when it was locked, so whatever is in it now is this copy's. The lock's
        // file stays: another process may have opened it already.
        for entry in std::fs::read_dir(to).into_iter().flatten().flatten() {
            let path = entry.path();
            let _ = if entry.file_name() == fs::LOCK {
                Ok(())
            } else if path.is_dir() {
                std::fs::remove_dir_all(&path)
            } else {
                std::fs::remove_file(&path)
            };
        }
    }
    copied
}

/// Whether `to` is the `data_dir` `root` or lies in it, or creating it would create a directory
/// there on the way. A directory of the layout that is a symbolic link belongs to `root` where it
/// leads. Links are followed as far as `to` exists, and one that leads nowhere is an error, as no
/// directory can be created there. Behind a name that does not exist yet `..` only drops it.
fn reaches_into(to: &Path, root: &Path) -> Result<bool, String> {
    let failed = |path: &Path, e| format!("cannot resolve {}: {e}", path.display());
    let mut held = vec![root.canonicalize().map_err(|e| failed(root, e))?];
    held.extend(
        fs::DIRECTORIES
            .iter()
            .filter_map(|dir| root.join(dir).canonicalize().ok()),
    );
    let inside = |at: &Path| held.iter().any(|dir| at.starts_with(dir));
    let mut at = PathBuf::new();
    for part in std::path::absolute(to)
        .map_err(|e| failed(to, e))?
        .components()
    {
        match part {
            Component::ParentDir => {
                at.pop();
            }
            Component::Normal(name) => {
                at.push(name);
                match at.canonicalize() {
                    Ok(real) => at = real,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        if at.is_symlink() {
                            return Err(format!("{} is a link that leads nowhere", at.display()));
                        }
                        if inside(&at) {
                            return Ok(true);
                        }
                    }
                    Err(e) => return Err(failed(&at, e)),
                }
            }
            other => at.push(other),
        }
    }
    Ok(inside(&at))
}

/// The database `config` names, checked to hold none of the Server's tables.
fn checked(
    config: &PostgresConfig,
    schema: Option<&str>,
) -> Result<std::sync::Arc<Database>, String> {
    let database = Database::open(
        config,
        Opening {
            exclusive: Exclusive::Alone("server-ha migrate-to-postgres".to_string()),
            schema,
            migrations: None,
            ..Opening::default()
        },
    )?;
    let tables = database.server_tables()?;
    if !tables.is_empty() {
        return Err(format!(
            "the {} already holds the Server's tables ({}) — copy into a database without them",
            database.name(),
            tables.join(", ")
        ));
    }
    Ok(database)
}

/// Where the copy puts the blobs, once the bucket is open.
enum Target<'a> {
    /// The new `data_dir`.
    Dir(&'a Path),
    Bucket(&'a crate::stores::s3::S3BlobStore, &'a S3BlobsConfig),
}

/// The copy itself, once the database has been checked. The records are read in place, through
/// the filesystem adapters reading only ([`fs::reading_only`]): what a Server's start would repair
/// is left as it is, the old `data_dir` does not change in any way, and no record is copied
/// anywhere to be read, the private keys of the bootstrap certificates among them.
fn copy(from: &Path, target: Target<'_>, database: &Database) -> Result<Report, String> {
    let records = fs::reading_only(|| fs::check_layout(from).and_then(|()| Records::read(from)))?;

    let mut report = Report::default();
    // No audit entry is copied: the files stay where they are as the closed archive, and its last
    // entry is recorded for the first chain to name as its predecessor
    // (SEC-audit-records-chained §9).
    let audit = from.join(fs::AUDIT);
    let archive = super::audit::archive_checked(&audit)?;
    let archive_end = archive.map(|archive| {
        report.lines.extend(archive.unlinked);
        (super::signed(archive.end.0), archive.end.1)
    });
    report.lines.push(match &archive_end {
        Some((seq, _)) => format!(
            "the audit record stays in {} as the archive; its last entry, {seq}, is the \
             predecessor of the first chain",
            audit.display()
        ),
        None => "no audit record to link".to_string(),
    });
    let to = match target {
        Target::Bucket(store, bucket) => {
            let uploaded = upload(&from.join(fs::BLOBS), &records.packages, store, bucket)?;
            report.lines.push(uploaded);
            None
        }
        Target::Dir(to) => Some(to),
    };
    if let Some(to) = to {
        fs::private_dir(to)?;
        let blobs = from.join(fs::BLOBS);
        let target = to.join(fs::BLOBS);
        fs::private_dir(&target)?;
        if blobs.is_dir() {
            for (name, path) in read_dir(&blobs)? {
                // What a crash left of an upload is no blob, and stays where it is.
                if name.ends_with(".tmp") && path.is_file() {
                    continue;
                }
                if !path.is_file() {
                    return Err(fs::unknown(&path));
                }
                copy_file(&path, &target.join(&name))?;
            }
        }
        // Each copy is hashed against its name, as a Server's startup hashes every blob.
        let listed = fs::FsBlobStore::open(to)
            .and_then(|store| store.list())
            .map_err(|e| e.replace(&target.display().to_string(), &blobs.display().to_string()))?;
        report.lines.push(format!("{} blobs", listed.len()));
    }

    let lines = records.lines();
    let ours = schema::server_version();
    // Set from the moment the commit is sent until the database refuses it: a lost connection and a
    // call that ran out of its time leave it set.
    let unanswered = Arc::new(AtomicBool::new(false));
    let sent = unanswered.clone();
    database
        .run_within(IMPORT_TIMEOUT, move |pool| async move {
            let mut client = client(&pool).await?;
            let transaction = client.transaction().await.map_err(sql)?;
            schema::apply(&*transaction, schema::MIGRATIONS, ours).await?;
            records.write(&transaction).await?;
            if let Some((seq, hash)) = archive_end {
                transaction
                    .execute(
                        "INSERT INTO audit_archive (seq, hash) VALUES ($1, $2)",
                        &[&seq, &hash],
                    )
                    .await
                    .map_err(sql)?;
            }
            sent.store(true, Ordering::SeqCst);
            transaction.commit().await.map_err(|e| {
                if super::enrolment::commit_refused(&e) {
                    sent.store(false, Ordering::SeqCst);
                }
                sql(e)
            })
        })
        .map_err(|e| match (unanswered.load(Ordering::SeqCst), to) {
            (false, None) => format!(
                "{e} — nothing was written into the database, and what was uploaded stays in \
                 the bucket; run the copy again"
            ),
            (false, Some(to)) => format!(
                "{e} — nothing was written into the database or into {}; run the copy again",
                to.display()
            ),
            (true, None) => format!(
                "{e} — the answer to the commit is lost, so the database holds every record or \
                 none; run the copy again: if it then finds the Server's tables, this copy is whole"
            ),
            (true, Some(to)) => format!(
                "{e} — the answer to the commit is lost, so the database holds every record or \
                 none, and {} holds no blobs; run the copy again: if it then finds the Server's \
                 tables, they are this copy's — empty the database and run it once more",
                to.display()
            ),
        })?;
    report.lines.extend(lines);
    Ok(report)
}

/// `server-ha blobs-to-s3 --data-dir <data_dir>` (SRV-state-stores-contract-pair §19):
/// the blobs of a Server already on PostgreSQL with the filesystem blob store, uploaded into
/// the bucket `bucket` names. It runs while no instance holds a live lease, under the database's
/// exclusive lock, and only reads `data_dir`; the database is read and not changed, its schema
/// included. Answers what it uploaded.
///
/// # Errors
/// Returns an error when the database holds none of the Server's tables, when an instance holds a
/// live lease, when `data_dir` holds no `blobs/`, when a blob does not match its name or cannot be
/// uploaded, and naming every Package entry whose blob the bucket does not then hold.
pub fn blobs_to_s3(
    data_dir: &Path,
    config: &PostgresConfig,
    bucket: &S3BlobsConfig,
) -> Result<Report, String> {
    blobs_to_s3_in(
        data_dir,
        config,
        bucket,
        None,
        super::SWEEP_WAIT,
        &crate::stores::s3::S3BlobStore::open,
    )
}

/// [`blobs_to_s3`] in the schema `schema` rather than the role's default.
pub(crate) fn blobs_to_s3_in(
    data_dir: &Path,
    config: &PostgresConfig,
    bucket: &S3BlobsConfig,
    schema: Option<&str>,
    sweep_wait: std::time::Duration,
    open: &dyn Fn(&S3BlobsConfig) -> Result<crate::stores::s3::S3BlobStore, String>,
) -> Result<Report, String> {
    let _read = fs::DataDirLock::shared(data_dir)?;
    let blobs = data_dir.join(fs::BLOBS);
    if !blobs.is_dir() {
        return Err(format!(
            "--data-dir: {} holds no blobs/ — name the data_dir the Server kept its artifacts in",
            data_dir.display()
        ));
    }
    let database = Database::open(
        config,
        Opening {
            exclusive: Exclusive::Alone("server-ha blobs-to-s3".to_string()),
            schema,
            migrations: None,
            ..Opening::default()
        },
    )?;
    if database.server_tables()?.is_empty() {
        return Err(format!(
            "the {} holds none of the Server's tables — name the database the Server runs on",
            database.name()
        ));
    }
    let live = database.live_leases()?;
    if !live.is_empty() {
        return Err(format!(
            "{} instances hold a live lease on the {} — stop every Server instance, then run \
             blobs-to-s3 again",
            live.len(),
            database.name()
        ));
    }
    // The blob store's lock, alone, for the whole run: an instance that starts meanwhile waits at
    // its startup sweep rather than deleting this command's staging objects
    // (SRV-state-stores-contract-pair §19).
    let hold = database.hold_blobs_within(sweep_wait)?;
    let packages = fleet_server::domain::packages::PackageBackend::load(
        &super::PgPackageBackend::new(database.clone()),
    )?;
    let store = open(bucket)?;
    let uploaded = upload(&blobs, &packages, &store, bucket)?;
    // The hold's connection runs on the database's runtime: the database outlives it.
    drop(hold);
    drop(database);
    Ok(Report {
        lines: vec![uploaded],
    })
}

/// Uploads into the bucket every blob of `packages` it lacks from the `blobs/` directory `blobs`,
/// each hashed against its name, as a Server's switch to S3 does (clause 19), and checks that the
/// bucket then holds every one. Answers the report's line.
fn upload(
    blobs: &Path,
    packages: &[Package],
    store: &crate::stores::s3::S3BlobStore,
    bucket: &S3BlobsConfig,
) -> Result<String, String> {
    let referenced: std::collections::BTreeSet<String> = packages
        .iter()
        .flat_map(|package| package.entries.values())
        .map(|entry| hex::encode(&entry.content_hash))
        .collect();
    let uploaded = crate::stores::s3::copy_from_filesystem(
        blobs,
        referenced.iter().map(String::as_str),
        store,
    )?;
    let held: std::collections::HashMap<String, u64> = store.list()?.into_iter().collect();
    check_held(packages, &held, blobs, &bucket.bucket)?;
    Ok(format!(
        "{} blobs in bucket {}, {uploaded} of them uploaded from {}",
        referenced.len(),
        bucket.bucket,
        blobs.display()
    ))
}

/// Whether the bucket, by what it `held` (each object's name and size), holds every artifact of
/// `packages` whole: an object of another length under an artifact's name is refused as one
/// missing is, naming the artifact, since the next start would refuse it.
fn check_held(
    packages: &[Package],
    held: &std::collections::HashMap<String, u64>,
    blobs: &Path,
    bucket: &str,
) -> Result<(), String> {
    for package in packages {
        for (platform, entry) in &package.entries {
            let sha256 = hex::encode(&entry.content_hash);
            match held.get(&sha256) {
                None => {
                    return Err(format!(
                        "package {} for {}: its artifact {sha256} is neither in {} nor in bucket \
                         {bucket} — restore it from a backup, or delete the entry, and copy again",
                        package.id,
                        platform.tag(),
                        blobs.display(),
                    ))
                }
                Some(&size) if size != entry.size => {
                    return Err(format!(
                        "package {} for {}: bucket {bucket} holds {size} bytes under its artifact \
                         {sha256}, which is {} bytes — delete that object and copy again",
                        package.id,
                        platform.tag(),
                        entry.size,
                    ))
                }
                Some(_) => {}
            }
        }
    }
    Ok(())
}

/// The entries of `dir` by name, read and nothing else. A name that is not UTF-8 is refused, as
/// the layout refuses it.
fn read_dir(dir: &Path) -> Result<Vec<(String, std::path::PathBuf)>, String> {
    let mut found = Vec::new();
    for entry in
        std::fs::read_dir(dir).map_err(|e| format!("cannot read {}: {e}", dir.display()))?
    {
        let path = entry
            .map_err(|e| format!("cannot read {}: {e}", dir.display()))?
            .path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            return Err(fs::unknown(&path));
        };
        found.push((name.to_string(), path.clone()));
    }
    found.sort();
    Ok(found)
}

/// Copies one file byte for byte into a new owner-only file.
fn copy_file(from: &Path, to: &Path) -> Result<(), String> {
    let mut source =
        std::fs::File::open(from).map_err(|e| format!("cannot read {}: {e}", from.display()))?;
    let mut target = fs::create_owner_only(to)?;
    std::io::copy(&mut source, &mut target)
        .and_then(|_| target.sync_all())
        .map_err(|e| format!("cannot copy {} to {}: {e}", from.display(), to.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::stores::postgres::lease::Terms;
    use crate::stores::postgres::Opening;
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::PathBuf;
    use std::sync::Arc;

    use super::*;
    use crate::stores::postgres::testing::TestDatabase;
    use fleet_server::domain::audit::{Audit as _, Entry};
    use fleet_server::trust::revocation::{
        CertId, Facts, Host, Issued, Revocation, Revoked, SubjectValues,
    };
    use fleet_server::RecordStores as _;

    /// The final check of `blobs-to-s3` refuses an object of another length under an artifact's
    /// name, naming the artifact and both sizes, as it refuses one missing; the right length
    /// passes.
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn an_object_of_the_wrong_size_under_an_artifact_fails_the_check_naming_it() {
        let platform =
            fleet_server::domain::packages::Platform::new("linux", "amd64").expect("platform");
        let sha256 = "ab".repeat(32);
        let packages = [Package {
            id: fleet_server::domain::packages::PackageId::new("otelcol", "1.2.3").expect("id"),
            entries: BTreeMap::from([(
                platform.clone(),
                fleet_server::domain::packages::Entry {
                    platform,
                    content_hash: hex::decode(&sha256).expect("hex"),
                    size: 12,
                    signature: None,
                    signature_ml_dsa: None,
                },
            )]),
        }];
        let check = |held: &[(&str, u64)]| {
            let held = held
                .iter()
                .map(|(name, size)| ((*name).to_string(), *size))
                .collect();
            check_held(&packages, &held, Path::new("/data/blobs"), "fleet")
        };
        assert_eq!(check(&[(&sha256, 12)]), Ok(()));
        let short = check(&[(&sha256, 11)]).expect_err("the wrong size");
        assert!(short.contains("otelcol@1.2.3"), "{short}");
        assert!(short.contains(&sha256), "{short}");
        assert!(
            short.contains("11 bytes") && short.contains("12 bytes"),
            "{short}"
        );
        let missing = check(&[]).expect_err("missing");
        assert!(
            missing.contains("neither in /data/blobs nor in bucket fleet"),
            "{missing}"
        );
    }

    /// Every path under `root` with its mode and, for a file, its bytes: what "unchanged" is
    /// checked against — a directory created or removed, a mode changed, a file removed or
    /// rewritten all show.
    fn snapshot(root: &Path) -> BTreeMap<PathBuf, (u32, Option<Vec<u8>>)> {
        let mode = |path: &Path| {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                std::fs::metadata(path).expect("meta").permissions().mode()
            }
            #[cfg(not(unix))]
            {
                u32::from(
                    std::fs::metadata(path)
                        .expect("meta")
                        .permissions()
                        .readonly(),
                )
            }
        };
        let mut files = BTreeMap::from([(root.to_path_buf(), (mode(root), None))]);
        let mut dirs = vec![root.to_path_buf()];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).expect("read") {
                let path = entry.expect("entry").path();
                if path.is_dir() {
                    files.insert(path.clone(), (mode(&path), None));
                    dirs.push(path);
                } else {
                    let bytes = std::fs::read(&path).expect("read");
                    files.insert(path.clone(), (mode(&path), Some(bytes)));
                }
            }
        }
        files
    }

    /// What a Server's startup would repair in `root`, and the copy must leave as it is: a
    /// directory of the layout missing, a temporary file a crash left beside a record and at the
    /// root, and a directory whose mode is not the Server's.
    fn unrepaired(root: &Path) {
        std::fs::remove_dir_all(root.join(fs::HOSTS)).expect("no hosts/");
        std::fs::write(root.join("revocations.json.tmp"), "[").expect("leftover");
        let agent = fs::json_files(&root.join(fs::AGENTS)).expect("agents")[0]
            .1
            .clone();
        let mut leftover = agent.into_os_string();
        leftover.push(".tmp");
        std::fs::write(leftover, "{").expect("leftover");
        std::fs::write(root.join(fs::BLOBS).join("upload-1-0.tmp"), "half").expect("leftover");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(
                root.join(fs::CONFIGURATIONS),
                std::fs::Permissions::from_mode(0o750),
            )
            .expect("chmod");
        }
    }

    /// A `data_dir` holding at least one record of every kind, written through the filesystem
    /// adapters as a Server writes it, with an audit record of three entries.
    fn fixture(root: &Path) {
        fs::open_data_dir(root, true).expect("open");
        let pinned = fleet_server::domain::configs::Revision {
            body: "receivers: {}\n".to_string(),
            role: String::new(),
            service_name: "otelcol".to_string(),
        };
        let hash = fleet_server::domain::configs::revision_hash(&pinned);
        fs::FsConfigBackend::open(root)
            .expect("open")
            .put(&Configuration {
                name: "base".to_string(),
                saved: pinned.clone(),
                retained: BTreeMap::from([(hash.clone(), pinned)]),
            })
            .expect("configuration");
        let id = fleet_server::domain::packages::PackageId::new("otelcol", "1.2.3").expect("id");
        fs::FsDeploymentBackend::open(root)
            .expect("open")
            .put(&Deployment {
                name: "stable".to_string(),
                selector: BTreeMap::from([("fleet.ring".to_string(), "stable".to_string())]),
                packages: BTreeMap::from([(id.agent_type.clone(), id.clone())]),
                configurations: BTreeSet::from(["base".to_string()]),
                removals: BTreeSet::new(),
            })
            .expect("deployment");
        let (sha256, size) = fs::FsBlobStore::open(root)
            .expect("open")
            .put(&mut &b"the artifact"[..])
            .expect("blob");
        let platform =
            fleet_server::domain::packages::Platform::new("linux", "amd64").expect("platform");
        fs::FsPackageBackend::open(root)
            .expect("open")
            .put(&Package {
                id: id.clone(),
                entries: BTreeMap::from([(
                    platform.clone(),
                    fleet_server::domain::packages::Entry {
                        platform,
                        content_hash: hex::decode(&sha256).expect("hex"),
                        size,
                        signature: Some(vec![7; 64]),
                        signature_ml_dsa: None,
                    },
                )]),
            })
            .expect("package");
        let mut agent = fleet_server::domain::agent_store::tests::record();
        if let Some(assignment) = agent.assignment.as_mut() {
            assignment.configurations = BTreeMap::from([("base".to_string(), hash)]);
            assignment.package = Some(id);
        }
        fs::FsAgentStore::open(root)
            .expect("open")
            .put(&InstanceUid::default(), &agent)
            .expect("agent");
        let ledger = fs::FsLedgerStore::open(root).expect("open");
        let issued = Issued {
            facts: Facts {
                id: CertId::new(b"ca", "0a"),
                issuer_name: "CN=ca".into(),
                subject: "CN=edge-01".into(),
                key_fingerprint: "k".into(),
                not_after_ms: 9,
                host: Some("0192f0c4-host".into()),
                subject_values: SubjectValues::default(),
            },
            instance_uid: "00".into(),
            predecessor: None,
            issued_ms: 1,
        };
        ledger.put_issued(&issued).expect("issued");
        ledger
            .add_revocation(
                &Revocation {
                    id: "r1".into(),
                    revoked: Revoked::Certificate {
                        authority: "client".into(),
                        issuers: vec![issued.facts.id.issuer.clone()],
                        serial: "0b".into(),
                    },
                    revoked_ms: 2,
                },
                1,
            )
            .expect("revocations");
        ledger
            .save_hosts(&BTreeMap::from([(
                "0192f0c4-host".to_string(),
                Host {
                    instance_uids: BTreeSet::from(["00".to_string()]),
                    ..Host::default()
                },
            )]))
            .expect("hosts");
        fs::FsBootstrapStore::open(root)
            .expect("open")
            .put_with_p12(
                &BootstrapEntry {
                    id: CertId::new(b"bootstrap", "b1"),
                    serial: "b1".into(),
                    subject: "CN=fleet bootstrap".into(),
                    key_fingerprint: "00".into(),
                    issued_ms: 1,
                    not_after_ms: 2,
                    ca_key: "ab".into(),
                    p12: true,
                },
                b"the PKCS#12 file",
            )
            .expect("bootstrap");
        fs::FsEnrolmentStore::open(root)
            .save(
                &serde_json::from_value(serde_json::json!({
                    "window_until_ms": 99,
                    "requests": [],
                    "rejected": {"ab": 5},
                }))
                .expect("window"),
            )
            .expect("enrolment");
        fs::FsEnrolmentTokenStore::open(root)
            .insert(&Token {
                filed: vec!["ab".to_string(), "cd".to_string()],
                ..fleet_server::trust::enrolment_token::tests::token("tok", 4, 3)
            })
            .expect("token");
        fs::FsFloorStore::open(root)
            .put(
                "otelcol",
                &Floor {
                    version: "2.0.0".to_string(),
                    signature: vec![7; 64],
                },
            )
            .expect("floor");
        let audit = fleet_server::stores::audit_log::AuditLog::start(
            Box::new(fs::FsAuditStore::open(root).expect("open")),
            fleet_server::domain::audit::Limits::default(),
            Arc::new(fleet_server::clock::SystemClock),
        )
        .expect("audit");
        for n in 0..3 {
            audit
                .record(Entry::new("test.event", "ok").with("n", n.to_string()))
                .expect("record");
        }
        assert!(audit.drain(std::time::Duration::from_secs(5)));
    }

    /// How many entries the chain in `dir` holds, verified.
    fn verified(dir: &Path) -> Result<u64, String> {
        fs::verify_audit(dir)?.1.map(|held| held.entries)
    }

    /// What a ledger holds, without the version only a database keeps.
    fn ledger_content(
        ledger: fleet_server::trust::revocation::Ledger,
    ) -> fleet_server::trust::revocation::Ledger {
        fleet_server::trust::revocation::Ledger {
            version: None,
            ..ledger
        }
    }

    /// The copy over a fixture `data_dir` carries every record into the database and the blobs
    /// into the new `data_dir`, leaves the audit record where it is as the archive and records its
    /// last entry, leaves the old `data_dir` unchanged, and refuses a database that holds the Server's tables and a
    /// `--data-dir` that is not empty (SRV-state-stores-contract-pair §27).
    /// Verifies: SRV-state-stores-contract-pair, SEC-enrolment-bootstrap-or-token
    #[test]
    fn migrate_to_postgres_carries_every_record_and_leaves_the_old_data_dir() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let dir = tempfile::tempdir().expect("tempdir");
        let (old, new) = (dir.path().join("old"), dir.path().join("new"));
        fixture(&old);
        std::fs::remove_dir_all(old.join(fs::HOSTS)).expect("no hosts/");
        // Read before the old data_dir is made unrepaired: the adapters would repair it.
        let expected = Records::read(&old).expect("read");
        unrepaired(&old);
        let before = snapshot(&old);

        std::fs::create_dir(&new).expect("mkdir");
        std::fs::write(new.join("stray"), "x").expect("write");
        let err = run_in(&old, Blobs::Files(&new), &test.config(), Some(&test.schema))
            .expect_err("not empty");
        assert!(err.contains("not empty"), "{err}");
        std::fs::remove_file(new.join("stray")).expect("rm");
        assert_eq!(snapshot(&old), before, "a refused copy changes nothing");

        let report =
            run_in(&old, Blobs::Files(&new), &test.config(), Some(&test.schema)).expect("copy");
        assert!(
            report.lines.iter().any(|line| line == "1 agents"),
            "{report:?}"
        );
        assert!(
            report
                .lines
                .iter()
                .any(|line| line.contains("as the archive; its last entry, 3,")),
            "{report:?}"
        );
        assert_eq!(snapshot(&old), before, "the old data_dir is unchanged");

        let database = test.open();
        let records = crate::shared::Records::Postgres(database);
        assert_eq!(
            records.configs().expect("c").load().expect("load"),
            expected.configurations
        );
        assert_eq!(
            records.deployments().expect("d").load().expect("load"),
            expected.deployments
        );
        assert!(records.agents().expect("a").load().expect("load") == expected.agents);
        // The list's version is the database's own, which the files keep none of: the move starts
        // it at the migration's 0.
        let ledger = records.ledger().expect("l").load().expect("load");
        assert_eq!(ledger.version, Some(0));
        assert_eq!(ledger_content(ledger), ledger_content(expected.ledger));
        let bootstrap = records.bootstrap().expect("b");
        let entries = bootstrap.load().expect("load");
        assert_eq!(
            entries
                .iter()
                .map(|entry| (entry.clone(), bootstrap.p12(&entry.id).expect("p12")))
                .collect::<Vec<_>>(),
            expected.bootstrap
        );
        assert_eq!(
            records.enrolment().load().expect("load"),
            expected.enrolment
        );
        assert_eq!(records.floors().load().expect("load"), expected.floors);
        assert_eq!(expected.floors.len(), 1, "the fixture holds a floor");
        // The enrolment tokens come along, the keys each filed with them
        // (SEC-enrolment-bootstrap-or-token §13).
        assert_eq!(
            records.enrolment_tokens().list().expect("tokens"),
            expected.tokens
        );
        assert_eq!(
            expected.tokens[0].filed.len(),
            2,
            "the fixture holds a token"
        );
        let packages = records.packages().expect("p").load().expect("load");
        // Every Package whole: its identity and each entry's platform, hash, size and signature.
        let shown = |packages: &[Package]| -> Vec<_> {
            packages
                .iter()
                .map(|package| {
                    let entries: Vec<_> = package
                        .entries
                        .iter()
                        .map(|(platform, entry)| {
                            (
                                platform.tag(),
                                entry.platform.tag(),
                                hex::encode(&entry.content_hash),
                                entry.size,
                                entry.signature.clone(),
                            )
                        })
                        .collect();
                    (package.id.to_string(), entries)
                })
                .collect()
        };
        assert_eq!(shown(&packages), shown(&expected.packages));
        assert!(
            shown(&packages)[0].1[0].4.is_some(),
            "the fixture's entry carries a signature"
        );
        let (state_packages, _) = crate::shared::open_packages(
            &records,
            Some(&new),
            &fleet_server::config::BlobsConfig::default(),
            fleet_server::clock::Elapsed::monotonic(),
        )
        .expect("every entry finds its blob in the new data_dir");
        assert!(!state_packages.is_empty());

        // No audit entry is copied: the old record stays as the archive, and its end is recorded.
        assert!(!new.join(fs::AUDIT).exists(), "the audit record was copied");
        assert_eq!(verified(&old.join(fs::AUDIT)), Ok(3));
        let tail = fs::audit_tail(&old.join(fs::AUDIT))
            .expect("tail")
            .expect("entries");
        assert_eq!(
            test.rows("SELECT seq::text, hash FROM audit_archive"),
            vec![vec![
                Some(tail.last_seq.to_string()),
                Some(fleet_server::domain::audit::line_hash(&tail.last_line))
            ]]
        );
        drop((records, state_packages, bootstrap));

        let again = dir.path().join("again");
        test.wait_until_none_holds_it_alone();
        let err = run_in(
            &old,
            Blobs::Files(&again),
            &test.config(),
            Some(&test.schema),
        )
        .expect_err("the tables are there");
        assert!(err.contains("already holds the Server's tables"), "{err}");
        assert!(err.contains("agents"), "{err}");
        assert!(
            !again.exists(),
            "nothing is created before the database is checked"
        );
        assert_eq!(snapshot(&old), before, "the old data_dir is unchanged");
    }

    /// With S3 the copy has no new `data_dir`: it uploads into the bucket every blob a Package
    /// entry references and the bucket lacks, and nothing else, leaves no staging object and the old
    /// `data_dir` unchanged, and a Server on PostgreSQL and S3 then opens every entry's blob. A
    /// Package entry whose blob neither the old `data_dir` nor the bucket holds fails the copy,
    /// naming the entry, and leaves the database without the Server's tables
    /// (SRV-state-stores-contract-pair §27).
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn migrate_to_postgres_with_s3_uploads_the_referenced_blobs_and_takes_no_data_dir() {
        use crate::stores::s3::tests::{again, clear, keys, named_store};
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let Some(bucket) = named_store() else { return };
        let dir = tempfile::tempdir().expect("tempdir");
        let old = dir.path().join("old");
        fixture(&old);
        let artifact = hex::encode(<sha2::Sha256 as sha2::Digest>::digest(b"the artifact"));
        let unreferenced =
            hex::encode(<sha2::Sha256 as sha2::Digest>::digest(b"no entry names it"));
        std::fs::write(
            old.join(fs::BLOBS).join(&unreferenced),
            b"no entry names it",
        )
        .expect("unreferenced");
        // What a Server's start would repair, the copy reads in place and leaves as it is.
        unrepaired(&old);
        let before = snapshot(&old);

        let report = run_in(
            &old,
            Blobs::Bucket(&bucket),
            &test.config(),
            Some(&test.schema),
        )
        .expect("copy");
        assert!(
            report.lines.iter().any(|line| line
                == &format!(
                    "1 blobs in bucket {}, 1 of them uploaded from {}",
                    bucket.bucket,
                    old.join(fs::BLOBS).display()
                )),
            "{report:?}"
        );
        let store = crate::stores::s3::S3BlobStore::open(&bucket).expect("open");
        assert_eq!(
            keys(&store),
            vec![format!("{}blobs/{artifact}", bucket.prefix)],
            "the referenced blob alone, and no staging object"
        );
        assert_eq!(snapshot(&old), before, "the old data_dir is unchanged");
        let records = crate::shared::Records::Postgres(test.open());
        let (packages, _) = crate::shared::open_packages(
            &records,
            None,
            &fleet_server::config::BlobsConfig {
                store: "s3".to_string(),
                s3: Some(again(&bucket)),
            },
            fleet_server::clock::Elapsed::monotonic(),
        )
        .expect("every entry finds its blob in the bucket");
        assert!(!packages.is_empty());

        let Some(second) = TestDatabase::named() else {
            return;
        };
        let mut elsewhere = again(&bucket);
        elsewhere.prefix = format!("{}elsewhere/", bucket.prefix);
        std::fs::remove_file(old.join(fs::BLOBS).join(&artifact)).expect("lose the blob");
        let err = run_in(
            &old,
            Blobs::Bucket(&elsewhere),
            &second.config(),
            Some(&second.schema),
        )
        .expect_err("a blob neither holds");
        assert!(err.contains("otelcol@1.2.3"), "{err}");
        assert!(err.contains(&artifact), "{err}");
        assert!(
            crate::stores::postgres::Database::open(
                &second.config(),
                Opening {
                    exclusive: Exclusive::Alone("server-ha migrate-to-postgres".to_string()),
                    schema: Some(&second.schema),
                    migrations: None,
                    ..Opening::default()
                }
            )
            .expect("connect")
            .server_tables()
            .expect("tables")
            .is_empty(),
            "the database holds none of the Server's tables"
        );
        clear(&store);
    }

    /// `server-ha blobs-to-s3` moves the blobs of a Server already on PostgreSQL with the
    /// filesystem blob store: it refuses while an instance holds a live lease, uploads every blob a
    /// Package entry references and nothing else, leaves the data directory as it was, and a Server
    /// on PostgreSQL and S3 then opens every entry's blob; a second run uploads nothing. An entry
    /// whose blob the bucket does not hold afterwards fails it, naming the entry
    /// (SRV-state-stores-contract-pair §19).
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn blobs_to_s3_uploads_the_referenced_blobs_and_checks_every_entry() {
        use crate::stores::s3::tests::{again, clear, keys, named_store};
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let Some(bucket) = named_store() else { return };
        let dir = tempfile::tempdir().expect("tempdir");
        let (old, data_dir) = (dir.path().join("old"), dir.path().join("data"));
        fixture(&old);
        run_in(
            &old,
            Blobs::Files(&data_dir),
            &test.config(),
            Some(&test.schema),
        )
        .expect("onto PostgreSQL with file blobs");
        let artifact = hex::encode(<sha2::Sha256 as sha2::Digest>::digest(b"the artifact"));
        let unreferenced =
            hex::encode(<sha2::Sha256 as sha2::Digest>::digest(b"no entry names it"));
        std::fs::write(
            data_dir.join(fs::BLOBS).join(&unreferenced),
            b"no entry names it",
        )
        .expect("unreferenced");
        let before = snapshot(&data_dir);

        test.sql(
            "INSERT INTO leases (instance_id, host, must_be_alone, taken_at, renewed_at, \
             expires_at) VALUES ('7c1d6a52-3f0e-4b8e-9a51-0d2c6e4f8a10', 'elsewhere', false, \
             now(), now(), now() + interval '1 hour')",
        );
        let err = blobs_to_s3_in(
            &data_dir,
            &test.config(),
            &bucket,
            Some(&test.schema),
            super::super::SWEEP_WAIT,
            &crate::stores::s3::S3BlobStore::open,
        )
        .expect_err("an instance runs");
        assert!(err.contains("live lease"), "{err}");
        test.sql("DELETE FROM leases");

        let report = blobs_to_s3_in(
            &data_dir,
            &test.config(),
            &bucket,
            Some(&test.schema),
            super::super::SWEEP_WAIT,
            &crate::stores::s3::S3BlobStore::open,
        )
        .expect("upload");
        assert_eq!(
            report.lines,
            vec![format!(
                "1 blobs in bucket {}, 1 of them uploaded from {}",
                bucket.bucket,
                data_dir.join(fs::BLOBS).display()
            )]
        );
        let store = crate::stores::s3::S3BlobStore::open(&bucket).expect("open");
        assert_eq!(
            keys(&store),
            vec![format!("{}blobs/{artifact}", bucket.prefix)],
            "the referenced blob alone, and no staging object"
        );
        assert_eq!(
            snapshot(&data_dir),
            before,
            "the data directory is only read"
        );
        {
            // A Server's open, its lock released before the next run.
            let records = crate::shared::Records::Postgres(test.open());
            crate::shared::open_packages(
                &records,
                None,
                &fleet_server::config::BlobsConfig {
                    store: "s3".to_string(),
                    s3: Some(again(&bucket)),
                },
                fleet_server::clock::Elapsed::monotonic(),
            )
            .expect("every entry finds its blob in the bucket");
        }
        let again_report = blobs_to_s3_in(
            &data_dir,
            &test.config(),
            &bucket,
            Some(&test.schema),
            super::super::SWEEP_WAIT,
            &crate::stores::s3::S3BlobStore::open,
        )
        .expect("again");
        assert!(
            again_report.lines[0].contains(", 0 of them uploaded"),
            "{again_report:?}"
        );

        let mut elsewhere = again(&bucket);
        elsewhere.prefix = format!("{}elsewhere/", bucket.prefix);
        std::fs::remove_file(data_dir.join(fs::BLOBS).join(&artifact)).expect("lose the blob");
        let err = blobs_to_s3_in(
            &data_dir,
            &test.config(),
            &elsewhere,
            Some(&test.schema),
            super::super::SWEEP_WAIT,
            &crate::stores::s3::S3BlobStore::open,
        )
        .expect_err("a blob neither holds");
        assert!(err.contains("otelcol@1.2.3"), "{err}");
        assert!(err.contains(&artifact), "{err}");
        clear(&store);
    }

    /// `server-ha blobs-to-s3` holds the blob store's lock alone for its whole run: while it
    /// uploads, no sweep has the lock, and with the lock held elsewhere it fails naming the lock
    /// (SRV-state-stores-contract-pair §19).
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn blobs_to_s3_holds_the_blob_lock_alone_and_fails_naming_it_when_held() {
        use crate::stores::s3::tests::{clear, named_store};
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let Some(bucket) = named_store() else { return };
        let dir = tempfile::tempdir().expect("tempdir");
        let (old, data_dir) = (dir.path().join("old"), dir.path().join("data"));
        fixture(&old);
        run_in(
            &old,
            Blobs::Files(&data_dir),
            &test.config(),
            Some(&test.schema),
        )
        .expect("onto PostgreSQL with file blobs");
        let short = std::time::Duration::from_millis(200);
        // An instance that shares the database, as one on PostgreSQL and S3 does: blobs-to-s3 is
        // alone on it all the same.
        let instance = test.shared();

        let held = instance.hold_blobs_within(short).expect("a sweep runs");
        let err = blobs_to_s3_in(
            &data_dir,
            &test.config(),
            &bucket,
            Some(&test.schema),
            short,
            &crate::stores::s3::S3BlobStore::open,
        )
        .expect_err("the lock is held");
        assert!(err.contains("blob store's lock"), "{err}");
        drop(held);

        let (staged, at) = std::sync::mpsc::channel();
        let (go, goes) = std::sync::mpsc::channel::<()>();
        let goes = std::sync::Mutex::new(goes);
        let hook: std::sync::Arc<dyn Fn() + Send + Sync> = std::sync::Arc::new(move || {
            let _ = staged.send(());
            goes.lock().expect("go").recv().expect("go");
        });
        let running = std::thread::spawn({
            let (data_dir, config, bucket, schema) = (
                data_dir.clone(),
                test.config(),
                crate::stores::s3::tests::again(&bucket),
                test.schema.clone(),
            );
            move || {
                blobs_to_s3_in(
                    &data_dir,
                    &config,
                    &bucket,
                    Some(&schema),
                    std::time::Duration::from_secs(30),
                    &|bucket| {
                        crate::stores::s3::S3BlobStore::open(bucket)
                            .map(|store| store.holding_at_staged(hook.clone()))
                    },
                )
            }
        });
        at.recv().expect("blobs-to-s3 uploads");
        let err = instance
            .hold_blobs_within(short)
            .map(drop)
            .expect_err("no sweep while it uploads");
        assert!(err.contains("blob store's lock"), "{err}");
        go.send(()).expect("go on");
        running.join().expect("blobs-to-s3").expect("it uploads");
        drop(
            instance
                .hold_blobs_within(short)
                .expect("the lock is let go once it ends"),
        );
        clear(&crate::stores::s3::S3BlobStore::open(&bucket).expect("open"));
    }

    /// A database nothing answers for, its password file in `dir`.
    fn unreachable(dir: &Path) -> PostgresConfig {
        let password = dir.join("password");
        std::fs::write(&password, "secret").expect("write");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&password, std::fs::Permissions::from_mode(0o600))
                .expect("chmod");
        }
        PostgresConfig {
            host: "127.0.0.1".to_string(),
            // Where nothing listens, so it refuses at once on every system. No test binds it: no
            // test draws port 1, so it cannot be raced.
            port: 1,
            dbname: "fleet".to_string(),
            user: "fleet".to_string(),
            password_file: password,
            ca_file: None,
            tls: false,
            pool_size: fleet_server::stores::sections::DEFAULT_POOL_SIZE,
        }
    }

    /// The database is checked before anything is touched: one that cannot be reached leaves the
    /// old `data_dir` as it was — no directory created, no mode changed, no leftover removed — and
    /// creates no new one (SRV-state-stores-contract-pair §27). Needs no database.
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn a_copy_checks_the_database_before_it_touches_anything() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (old, new) = (dir.path().join("old"), dir.path().join("new"));
        fixture(&old);
        unrepaired(&old);
        let before = snapshot(&old);
        let config = unreachable(dir.path());
        let err = run(&old, Blobs::Files(&new), &config).expect_err("nothing listens");
        assert!(err.contains("127.0.0.1:1"), "{err}");
        assert_eq!(snapshot(&old), before, "the old data_dir is unchanged");
        assert!(!new.exists(), "no new data_dir");
    }

    /// A new `data_dir` inside the old one is refused before anything is created, however it is
    /// written: the old one would hold a path its layout does not name, and no Server would open it
    /// again. One beside it whose name begins alike is taken. Needs no database.
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn a_copy_refuses_a_new_data_dir_inside_the_old_one() {
        let dir = tempfile::tempdir().expect("tempdir");
        let old = dir.path().join("fleet-data");
        fixture(&old);
        std::fs::create_dir(dir.path().join("beside")).expect("dir");
        let before = snapshot(&old);
        let config = unreachable(dir.path());
        let inside = |new: &Path| {
            let err = run(&old, Blobs::Files(new), &config).expect_err("inside the old one");
            assert!(err.contains("has to lie outside"), "{err}");
            for named in [new, &old] {
                assert!(err.contains(&named.display().to_string()), "{err}");
            }
            assert_eq!(snapshot(&old), before, "the old data_dir is unchanged");
        };
        inside(&old);
        inside(&old.join("pg"));
        inside(&old.join("pg/data"));
        inside(&dir.path().join("beside/../fleet-data/pg"));
        // Neither `none` exists: the first would be created beside the old one, the second in it.
        inside(&dir.path().join("none/../fleet-data/pg"));
        inside(&old.join("none/../../new"));
        #[cfg(unix)]
        {
            let link = dir.path().join("link");
            std::os::unix::fs::symlink(&old, &link).expect("link");
            inside(&link.join("pg"));
            inside(&link.join("blobs/../pg"));
            // The artifacts on another disk, behind a link: their place is the old one's too.
            let disk = dir.path().join("disk");
            std::fs::rename(old.join("blobs"), &disk).expect("move");
            std::os::unix::fs::symlink(&disk, old.join("blobs")).expect("link");
            for new in [old.join("blobs/pg"), disk.join("pg")] {
                let err = run(&old, Blobs::Files(&new), &config).expect_err("inside blobs/");
                assert!(err.contains("has to lie outside"), "{err}");
                assert!(!new.exists(), "{} is created", new.display());
            }
            let nowhere = dir.path().join("nowhere");
            std::os::unix::fs::symlink(old.join("later"), &nowhere).expect("link");
            let err = run(&old, Blobs::Files(&nowhere), &config).expect_err("leads nowhere");
            assert!(err.contains("leads nowhere"), "{err}");
            assert!(!old.join("later").exists(), "nothing is created");
        }

        for new in ["fleet-data-pg", "fleet-data/../new", "beside"] {
            let err = run(&old, Blobs::Files(&dir.path().join(new)), &config)
                .expect_err("nothing listens");
            assert!(err.contains("127.0.0.1:1"), "{new}: {err}");
        }
    }

    /// A copy that fails part-way through its transaction leaves the database without the Server's
    /// tables and the new `data_dir` empty but for `server.lock`, and runs again. The failure is an
    /// object in the way of the schema's last table — no table, so the copy starts, and the first
    /// tables are created before the statement fails.
    /// Verifies: SRV-state-stores-contract-pair, SRV-one-server-per-data-dir
    #[test]
    fn a_copy_that_fails_leaves_the_database_without_the_servers_tables() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let dir = tempfile::tempdir().expect("tempdir");
        let old = dir.path().join("old");
        fixture(&old);
        test.sql("CREATE TYPE enrolment_requests AS (id text)");
        let new = dir.path().join("new");
        // A new data_dir another process holds is refused, and nothing is removed there.
        let held = fs::DataDirLock::exclusive(&new).expect("lock");
        let err = run_in(&old, Blobs::Files(&new), &test.config(), Some(&test.schema))
            .expect_err("another process holds it");
        assert!(err.contains("held by another process"), "{err}");
        drop(held);
        let err = run_in(&old, Blobs::Files(&new), &test.config(), Some(&test.schema))
            .expect_err("the last table cannot be created");
        assert!(
            err.contains("nothing was written into the database"),
            "{err}"
        );
        let database = crate::stores::postgres::Database::open(
            &test.config(),
            Opening {
                exclusive: Exclusive::Alone("server-ha migrate-to-postgres".to_string()),
                schema: Some(&test.schema),
                migrations: None,
                ..Opening::default()
            },
        )
        .expect("connect");
        assert!(database.server_tables().expect("tables").is_empty());
        let left: Vec<_> = std::fs::read_dir(&new)
            .expect("the new data_dir")
            .map(|entry| entry.expect("entry").file_name())
            .collect();
        assert_eq!(left, [fs::LOCK], "nothing of the copy is left");
        // What is left counts as empty (SRV-one-server-per-data-dir §2).
        test.sql("DROP TYPE enrolment_requests");
        drop(database);
        run_in(&old, Blobs::Files(&new), &test.config(), Some(&test.schema))
            .expect("the copy runs again into the same data_dir");
    }

    /// A copy whose commit the database made and whose answer was lost does not say that nothing
    /// was written, and a second run finds the Server's tables, as the message says. The copied
    /// blobs are removed as after every failure (SRV-one-server-per-data-dir §5). The database is
    /// reached through a proxy that cuts the connection instead of passing on the first answer
    /// after the tables are there for others to see, which is the answer to the commit.
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn a_copy_whose_commit_answer_is_lost_does_not_say_nothing_was_written() {
        use std::io::{Read as _, Write as _};
        /// Shuts its connection down once dropped, by a panic too, so that neither end waits.
        struct Cut(std::net::TcpStream);
        impl Drop for Cut {
            fn drop(&mut self) {
                let _ = self.0.shutdown(std::net::Shutdown::Both);
            }
        }
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let dir = tempfile::tempdir().expect("tempdir");
        let (old, new) = (dir.path().join("old"), dir.path().join("new"));
        fixture(&old);
        let committed = || {
            !test
                .rows("SELECT 1 FROM pg_tables WHERE schemaname = current_schema()")
                .is_empty()
        };
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let mut through = test.config();
        through.port = listener.local_addr().expect("addr").port();
        let target = (test.config().host, test.config().port);
        let done = AtomicBool::new(false);
        let err = std::thread::scope(|scope| {
            scope.spawn(|| {
                for client in listener.incoming().flatten() {
                    if done.load(Ordering::SeqCst) {
                        return;
                    }
                    let server =
                        std::net::TcpStream::connect((target.0.as_str(), target.1)).expect("db");
                    let (mut from_client, mut to_server) = (
                        client.try_clone().expect("clone"),
                        server.try_clone().expect("clone"),
                    );
                    scope.spawn(move || {
                        let _ = std::io::copy(&mut from_client, &mut to_server);
                        let _ = to_server.shutdown(std::net::Shutdown::Both);
                    });
                    let committed = &committed;
                    scope.spawn(move || {
                        let (mut from_server, mut to_client) = (Cut(server), Cut(client));
                        let mut buf = [0u8; 16 * 1024];
                        while let Ok(n) = from_server.0.read(&mut buf) {
                            if n == 0 || committed() || to_client.0.write_all(&buf[..n]).is_err() {
                                break;
                            }
                        }
                    });
                }
            });
            let err = run_in(&old, Blobs::Files(&new), &through, Some(&test.schema))
                .map(|report| report.lines);
            done.store(true, Ordering::SeqCst);
            // Wakes the listener, so that the scope ends.
            let _ = std::net::TcpStream::connect(("127.0.0.1", through.port));
            err
        })
        .expect_err("the answer is lost");
        assert!(committed(), "the database made the commit");
        assert!(err.contains("the answer to the commit is lost"), "{err}");
        assert!(!err.contains("nothing was written"), "{err}");
        assert!(
            fs::is_empty(&new).expect("read"),
            "the copied blobs are gone"
        );

        let err = run_in(&old, Blobs::Files(&new), &test.config(), Some(&test.schema))
            .expect_err("the tables are there");
        assert!(err.contains("already holds the Server's tables"), "{err}");
    }

    /// After a move from files, the first chain the database opens names the archive's last entry
    /// as its predecessor; `audit-verify --archive` checks the link over the untouched archive and
    /// fails, naming the predecessor, once the archive's last entry was changed or removed;
    /// without `--archive` the predecessor is reported as not checked.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn the_first_chain_names_the_archive_and_audit_verify_checks_the_link() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let dir = tempfile::tempdir().expect("tempdir");
        let (old, new) = (dir.path().join("old"), dir.path().join("new"));
        fixture(&old);
        run_in(&old, Blobs::Files(&new), &test.config(), Some(&test.schema)).expect("copy");
        let archive = old.join(fs::AUDIT);
        let tail = fs::audit_tail(&archive).expect("tail").expect("entries");

        // The first lease opens the first chain.
        let database = test.shared();
        let first = database
            .take_lease(
                "host-a",
                // timed: a lease term, not a wait
                std::time::Duration::from_secs(30),
                &Terms::default(),
            )
            .expect("lease");
        let second = database
            .take_lease(
                "host-b",
                // timed: a lease term, not a wait
                std::time::Duration::from_secs(30),
                &Terms::default(),
            )
            .expect("lease");
        let opened = test.rows(&format!(
            "SELECT line FROM audit_entries WHERE chain = '{}' AND seq = 1",
            first.instance_id
        ));
        let opened = opened[0][0].clone().expect("chain_opened");
        assert!(
            opened.contains(&format!("\"predecessor_seq\":{}", tail.last_seq)),
            "{opened}"
        );
        assert!(
            opened.contains(&fleet_server::domain::audit::line_hash(&tail.last_line)),
            "{opened}"
        );
        let later = test.rows(&format!(
            "SELECT line FROM audit_entries WHERE chain = '{}' AND seq = 1",
            second.instance_id
        ));
        assert!(
            !later[0][0].clone().expect("line").contains("predecessor"),
            "only the first chain names the archive"
        );

        // Through the connection `audit-verify --config` makes.
        let checked = super::super::audit::verify(
            &crate::stores::postgres::Database::open(
                &test.config(),
                Opening {
                    schema: Some(&test.schema),
                    migrations: None,
                    ..Opening::default()
                },
            )
            .expect("open"),
            Some(&archive),
            None,
        )
        .expect("verify");
        assert!(!checked.failed, "{:?}", checked.lines);
        assert!(
            checked
                .lines
                .iter()
                .any(|line| line.contains("holds, and ends on entry 3")),
            "{:?}",
            checked.lines
        );
        let unchecked = super::super::audit::verify(&database, None, None).expect("verify");
        assert!(!unchecked.failed, "{:?}", unchecked.lines);
        assert!(
            unchecked
                .lines
                .iter()
                .any(|line| line.contains("was not checked")),
            "{:?}",
            unchecked.lines
        );

        // The archive's last entry removed: its chain still holds, but ends elsewhere.
        let newest = fs::audit_files(&archive)
            .expect("files")
            .pop()
            .expect("a file");
        let text = std::fs::read_to_string(&newest).expect("read");
        let mut lines: Vec<&str> = text.lines().collect();
        lines.pop();
        std::fs::write(&newest, lines.join("\n") + "\n").expect("write");
        let removed = super::super::audit::verify(&database, Some(&archive), None).expect("verify");
        assert!(removed.failed, "{:?}", removed.lines);
        assert!(
            removed
                .lines
                .iter()
                .any(|line| line.contains("the predecessor") && line.contains("entry 3")),
            "{:?}",
            removed.lines
        );

        // Changed instead: the chain the predecessor names does not end there.
        let mut changed: Vec<String> = text.lines().map(str::to_string).collect();
        let last = changed
            .pop()
            .expect("a line")
            .replace("\"n\":\"2\"", "\"n\":\"9\"");
        changed.push(last);
        std::fs::write(&newest, changed.join("\n") + "\n").expect("write");
        let altered = super::super::audit::verify(&database, Some(&archive), None).expect("verify");
        assert!(altered.failed, "{:?}", altered.lines);
        assert!(
            altered
                .lines
                .iter()
                .any(|line| line.contains("the predecessor")),
            "{:?}",
            altered.lines
        );
    }

    /// A file record that ends in a torn line stops the copy, naming the file, before anything is
    /// written: its end could never be verified as the first chain's predecessor.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn a_copy_refuses_an_audit_record_that_ends_in_a_torn_line() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let dir = tempfile::tempdir().expect("tempdir");
        let (old, new) = (dir.path().join("old"), dir.path().join("new"));
        fixture(&old);
        let file = fs::audit_files(&old.join(fs::AUDIT))
            .expect("files")
            .pop()
            .expect("a file");
        let mut text = std::fs::read_to_string(&file).expect("read");
        text.push_str("{\"seq\":4,\"pr");
        std::fs::write(&file, text).expect("write");
        let err = run_in(&old, Blobs::Files(&new), &test.config(), Some(&test.schema))
            .expect_err("a torn end");
        assert!(
            err.contains("torn") && err.contains(&file.display().to_string()),
            "{err}"
        );
        let database = crate::stores::postgres::Database::open(
            &test.config(),
            Opening {
                exclusive: Exclusive::Alone("server-ha migrate-to-postgres".to_string()),
                schema: Some(&test.schema),
                migrations: None,
                ..Opening::default()
            },
        )
        .expect("connect");
        assert!(database.server_tables().expect("tables").is_empty());
    }
}
