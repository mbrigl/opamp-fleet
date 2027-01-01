//! The start of the Server and its commands, for every program built on this crate
//! (SRV-ha-server-own-crate §4): `server` and `server-ha` are thin entries that call [`run`] with
//! the stores each can open and the calls on the operating system each makes.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use tracing::{error, info, warn};

use crate::config::{Layered, ServerConfig};
use crate::domain::lease::{Held, Proof};
use crate::fleet::AppState;

/// One program of the Server: what it hands the code every program shares.
pub struct Program {
    /// The name the usage and `--version` print.
    pub name: &'static str,
    /// The version `--version` prints: the one the program's own build script baked in, since this
    /// library bakes none (OPS-each-program-stamps-its-version §5).
    pub version: &'static str,
    /// The clock that counts a suspend of the host, where the host has one that reads.
    pub since_boot: fn() -> Option<crate::clock::Elapsed>,
    /// Switches the echo of a terminal on standard input off, until what it answers is dropped.
    pub echo_off: fn() -> Option<Box<dyn std::any::Any>>,
    /// Opens the stores the configuration names.
    pub open: for<'a> fn(Opening<'a>) -> Result<Box<dyn Stores + 'a>, String>,
    /// `audit-verify --config`: checks the audit record in the database the configuration names.
    /// `None` where the program has no database.
    pub verify_audit: Option<VerifyAudit>,
    /// The commands this program has beside those every program has.
    pub commands: &'static [Command],
    /// The program that keeps state in PostgreSQL and S3, where this one refuses to
    /// (SRV-ha-server-own-crate §5).
    pub shared_in: Option<SharedIn>,
}

/// Another program, which has the stores this one refuses.
pub struct SharedIn {
    /// Its name, which every refusal gives.
    pub program: &'static str,
    /// Its commands on those stores. This program answers them with that name, and its usage does
    /// not list them.
    pub commands: &'static [&'static str],
}

/// Checks every chain of the audit record in that database, with the archive a move
/// from files left, and against the signed checkpoints where a check is given.
pub type VerifyAudit = fn(
    &crate::config::PostgresConfig,
    Option<&std::path::Path>,
    Option<crate::domain::audit::Check>,
) -> Result<VerifiedRecord, String>;

/// What a [`VerifyAudit`] found.
pub struct VerifiedRecord {
    /// What the command prints, line by line.
    pub lines: Vec<String>,
    /// Whether a chain, the archive or a signature did not hold.
    pub failed: bool,
    /// The newest checkpoint that was checked, where one was.
    pub newest_checkpoint: Option<String>,
}

/// A command of one program.
pub struct Command {
    /// The argument that names it.
    pub name: &'static str,
    /// Its arguments, as the usage prints them.
    pub usage: &'static str,
    /// Runs it with the arguments after its name, and ends the process.
    pub run: fn(&Program, &mut dyn Iterator<Item = String>) -> !,
}

/// What a program opens its stores with.
pub struct Opening<'a> {
    /// The configuration, read and checked.
    pub config: &'a ServerConfig,
    /// The clock a lease and a sweep measure on.
    pub elapsed: crate::clock::Elapsed,
    /// What names the instance in each line of the log.
    pub logged: crate::instance::LoggedId,
}

/// The lease an instance holds on stores it shares, as the planes and the audit record see it.
#[derive(Clone)]
pub struct HeldLease {
    /// The id of the lease, while one is held.
    pub held: Held,
    /// Whether it is held by its clock now.
    pub proof: Proof,
}

/// Where an audit record is written, and the checkpoint its next one follows.
pub type AuditAdapters = (
    Box<dyn crate::domain::audit::AuditStore>,
    Box<dyn crate::domain::audit::CheckpointSource>,
);

/// The stores of a running Server, opened by its program (SRV-ha-server-own-crate §4). The start
/// calls each method once, in the order they stand here. A Server without a lease needs none of
/// those that have a body.
#[async_trait::async_trait]
pub trait Stores: Send + Sync {
    /// The adapter of each record port.
    fn records(&self) -> &dyn crate::RecordStores;

    /// Opens the Package records and the artifacts.
    ///
    /// # Errors
    /// Returns an error when either store cannot be opened or read.
    fn packages(&mut self) -> Result<crate::domain::packages::PackageStore, String>;

    /// Takes the lease of an instance on stores it shares, `None` where the stores have none. The
    /// audit lines the lease's own transactions write go to `export`.
    ///
    /// # Errors
    /// Returns an error when the lease cannot be taken.
    fn take_lease(
        &mut self,
        _export: Option<crate::stores::audit_export::Sink>,
    ) -> Result<Option<HeldLease>, String> {
        Ok(None)
    }

    /// Opens the audit record, `signed` when an audit key signs its heads.
    ///
    /// # Errors
    /// Returns an error when the record cannot be opened or read.
    fn audit(&self, signed: bool) -> Result<AuditAdapters, String>;

    /// Called once the audit record is written to.
    fn audit_started(&self, _audit: &Arc<crate::stores::audit_log::AuditLog>) {}

    /// Called once the state of the fleet stands and before any listener opens.
    fn serving(&mut self, _state: &Arc<AppState>) {}

    /// Why the stores no longer serve this program, where a newer one changed them.
    fn outdated(&self) -> Option<String> {
        None
    }

    /// Called once the planes are drained and the Agents' records are written.
    async fn served(&mut self, _state: &Arc<AppState>) {}

    /// Gives the lease back, once the audit record is closed.
    async fn release(&mut self) {}
}

/// Runs `program`: the command its arguments name, or the Server until it is stopped.
pub fn run(program: &Program) {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("the Server's runtime")
        .block_on(serve(program));
}

/// The commands every program has, as the usage prints them after the program's name.
const USAGE: &[&str] = &[
    "[--config <server.toml>] [--version]",
    "hash-credential --basic   (reads the password from standard input)",
    "audit-verify <data_dir>/audit [--audit-key <PEM file> [--since <file>]]",
    "pki status [--config <server.toml>]",
    "migrate --config-dir <old> --packages-dir <old> --data-dir <new>",
];

/// The command a program with a database has beside them.
const USAGE_VERIFY_DATABASE: &str =
    "audit-verify --config <server.toml> [--archive <old data_dir>/audit]\n          \
                        [--audit-key <PEM file> [--since <file>]]";

impl Program {
    /// Prints how the program is called, and ends the process.
    pub fn usage(&self) -> ! {
        let own = self.commands.iter().map(|command| command.usage);
        let lines: Vec<String> = USAGE
            .iter()
            .copied()
            .chain(self.verify_audit.map(|_| USAGE_VERIFY_DATABASE))
            .chain(own)
            .map(|line| format!("{} {line}", self.name))
            .collect();
        eprintln!("Usage: {}", lines.join("\n       "));
        std::process::exit(2);
    }
}

/// `server audit-verify <dir>` (SEC-audit-records-chained §3): walks the audit record's files in
/// order and names the first entry whose `prev` does not match the entry before it. `server
/// audit-verify --config <server.toml> [--archive <dir>]` walks every chain of the record in the
/// database instead, lists the open ones, and checks the archive a move from files left
/// (SEC-audit-records-chained §8 and §9). Either form, given `--audit-key <PEM file>`, checks every
/// chain against the signed checkpoints too, from the saved checkpoint line in the file `--since`
/// names where one is given, and prints the newest checkpoint's line after `checkpoint: `
/// (SEC-audit-records-chained §13).
fn audit_verify(program: &Program, mut args: impl Iterator<Item = String>) -> ! {
    let (mut dir, mut config, mut archive, mut key, mut since) = (None, None, None, None, None);
    while let Some(arg) = args.next() {
        let slot = match arg.as_str() {
            "--config" => &mut config,
            "--archive" => &mut archive,
            "--audit-key" => &mut key,
            "--since" => &mut since,
            _ if !arg.starts_with("--") && dir.is_none() => {
                dir = Some(PathBuf::from(arg));
                continue;
            }
            _ => program.usage(),
        };
        match args.next() {
            Some(path) if slot.is_none() => *slot = Some(PathBuf::from(path)),
            _ => program.usage(),
        }
    }
    if since.is_some() && key.is_none() {
        program.usage();
    }
    let read = |what: &str, path: &PathBuf| {
        std::fs::read(path).unwrap_or_else(|e| {
            eprintln!("cannot read {what} {}: {e}", path.display());
            std::process::exit(1);
        })
    };
    let check = key.map(|key| {
        let key = crate::stores::checkpoint::AuditKey::from_pem(&read("the audit key", &key))
            .unwrap_or_else(|e| {
                eprintln!("{e}");
                std::process::exit(1);
            });
        let since = since.map(|since| {
            String::from_utf8_lossy(&read("the saved checkpoint", &since)).into_owned()
        });
        crate::domain::audit::Check::new(key, since)
    });
    let verified = match (dir, config) {
        (Some(dir), None) if archive.is_none() => audit_verify_files(&dir, check),
        (None, Some(config)) => audit_verify_database(program, &config, archive.as_deref(), check),
        _ => program.usage(),
    };
    match verified {
        Ok(never) => match never {},
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}

/// Prints what the check against the checkpoints found, or that none was made.
fn print_checked(report: Option<&crate::domain::audit::Report>) {
    match report {
        None => {
            println!("no signature was checked: without --audit-key the chains alone were checked")
        }
        Some(report) => {
            for line in &report.lines {
                println!("{line}");
            }
            if let Some(newest) = &report.newest {
                println!("checkpoint: {newest}");
            }
        }
    }
}

/// `server-ha audit-verify --config <server.toml>`: every chain of the record in the database.
fn audit_verify_database(
    program: &Program,
    config: &std::path::Path,
    archive: Option<&std::path::Path>,
    check: Option<crate::domain::audit::Check>,
) -> Result<std::convert::Infallible, String> {
    let checked = check.is_some();
    let config = load_config(program, Some(config.to_path_buf())).config;
    let (Some(database), Some(verify)) = (config.database.postgres(), program.verify_audit) else {
        return Err(format!(
            "the configuration names no database — with [database] store = \"fs\" verify the \
             files: {} audit-verify <data_dir>/audit",
            program.name
        ));
    };
    let verified = verify(database, archive, check)?;
    for line in &verified.lines {
        println!("{line}");
    }
    if checked {
        if let Some(newest) = &verified.newest_checkpoint {
            println!("checkpoint: {newest}");
        }
    } else {
        print_checked(None);
    }
    std::process::exit(i32::from(verified.failed));
}

/// `server audit-verify <dir>`: the files of the filesystem store, or an archive. A repair without
/// a link is named, and the chain still holds.
fn audit_verify_files(
    dir: &std::path::Path,
    check: Option<crate::domain::audit::Check>,
) -> Result<std::convert::Infallible, String> {
    let (files, verified) = crate::stores::fs::verify_audit(dir)?;
    let mut failed = false;
    match verified {
        Ok(held) => {
            for line in held.unlinked_lines() {
                println!("{line}");
            }
            println!("{} entries in {files} files, the chain holds", held.entries);
        }
        Err(e) => {
            eprintln!("the chain breaks at {e}");
            failed = true;
        }
    }
    let report = check
        .map(|check| crate::stores::fs::check_audit_checkpoints(dir, check))
        .transpose()?;
    print_checked(report.as_ref());
    failed |= report.as_ref().is_some_and(|report| report.failed);
    std::process::exit(i32::from(failed));
}

/// The configuration every command that reads one reads
/// (SRV-configuration-toml-and-environment §2): the file `--config` or `FLEET_SERVER_CONFIG` names,
/// or `server.toml` in the working directory when it exists, with the environment over it. The keys
/// the environment set are logged by name. Stops the process on an error, and where the
/// configuration names a store `program` refuses.
pub fn load_config(program: &Program, named: Option<PathBuf>) -> Layered {
    let layered = crate::config::config_file(
        named,
        std::env::var_os(crate::config::CONFIG_FILE_VARIABLE),
        std::path::Path::new("server.toml"),
    )
    .and_then(|file| {
        let variables = crate::config::server_variables()?;
        ServerConfig::load_for(
            file.as_deref(),
            variables,
            program.shared_in.as_ref().map(|other| other.program),
        )
    })
    .unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1);
    });
    if let Some(notice) = layered.environment_notice() {
        // SRV-configuration-toml-and-environment §7.
        info!("{notice}");
    }
    layered
}

/// `server pki status [--config <server.toml>]` (OPS-operator-program-fleetctl §22): when each
/// certificate the Server host depends on ends. The commands that make certificates are the
/// operator tool's (OPS-operator-program-fleetctl); the Server binary makes none.
fn pki(program: &Program, mut args: impl Iterator<Item = String>) -> ! {
    use crate::trust::pki;
    let named = match (
        args.next().as_deref(),
        args.next().as_deref(),
        args.next(),
        args.next(),
    ) {
        (Some("status"), None, None, None) => None,
        (Some("status"), Some("--config"), Some(path), None) => Some(PathBuf::from(path)),
        _ => program.usage(),
    };
    let config = load_config(program, named).config;
    let endings =
        pki::status(&config.certificate_files(), &config.ca_bundles()).unwrap_or_else(|e| {
            eprintln!("{e}");
            std::process::exit(1);
        });
    let now = time::OffsetDateTime::now_utc();
    for ending in &endings {
        println!("{}", ending.line(now));
    }
    // The audit key's public half, for the operator to keep where the Server cannot rewrite it
    // (SEC-audit-records-chained §12).
    match pki::audit_key(config.pkcs11.as_ref(), config.audit.key_label.as_deref()) {
        Ok(None) => {}
        Ok(Some((label, pem, sha256))) => {
            println!("audit key {label:?}  SHA-256 {sha256}  — keep this public key where the Server cannot rewrite it:");
            print!("{pem}");
        }
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
    std::process::exit(pki::exit_code(&endings, now));
}

/// `server migrate --config-dir <old> --packages-dir <old> --data-dir <new>`
/// (SRV-state-stores-contract-pair §26):
/// moves the state an older Server kept under `config_dir` and `packages_dir` into a new, empty
/// `data_dir`, copying, so the old directories stay as the backup. It is run while the Server is
/// stopped — a Server still writing the old directories would be copied half-way — and that is the
/// operator's to ensure: the older Server takes no lock this could test. Prints what it carried,
/// dropped and listed, and exits non-zero when trust data could not be carried.
fn migrate(program: &Program, mut args: impl Iterator<Item = String>) -> ! {
    let (mut config_dir, mut packages_dir, mut data_dir) = (None, None, None);
    while let Some(flag) = args.next() {
        let slot = match flag.as_str() {
            "--config-dir" => &mut config_dir,
            "--packages-dir" => &mut packages_dir,
            "--data-dir" => &mut data_dir,
            _ => program.usage(),
        };
        match args.next() {
            Some(path) if slot.is_none() => *slot = Some(PathBuf::from(path)),
            _ => program.usage(),
        }
    }
    let (Some(config_dir), Some(packages_dir), Some(data_dir)) =
        (config_dir, packages_dir, data_dir)
    else {
        program.usage()
    };
    match crate::migrate::run(&config_dir, &packages_dir, &data_dir) {
        Ok(report) => {
            for line in &report.lines {
                println!("{line}");
            }
            if report.trust_failed {
                eprintln!(
                    "the trust data was not carried whole — do not start a Server on {}; fix what \
                     is named above, empty it, and migrate again",
                    data_dir.display()
                );
                std::process::exit(1);
            }
            println!(
                "migrated into {} — set data_dir to it in server.toml, remove config_dir and \
                 packages_dir, and start the Server",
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

/// What makes the entry `server.toml` keeps from a secret.
type Hasher = fn(&str) -> Result<String, String>;

/// The hash `server hash-credential` makes for a scheme: Basic, for an operator's password in
/// `[rest.auth]`, and nothing else — the Agent plane has no credential
/// (SEC-admission-bootstrap-ca-optional §21).
fn hasher(scheme: Option<&str>) -> Option<Hasher> {
    match scheme {
        Some("--basic") => Some(crate::operator_plane::credentials::hash_basic),
        _ => None,
    }
}

/// `server hash-credential --basic` (SEC-admission-bootstrap-ca-optional §21): reads the password
/// from standard input — without echo on a terminal — and prints the entry `server.toml` keeps
/// instead of it.
fn hash_credential(program: &Program, scheme: Option<String>) -> ! {
    let Some(hash) = hasher(scheme.as_deref()) else {
        program.usage()
    };
    let secret = match read_secret(program) {
        Ok(secret) => secret,
        Err(e) => {
            eprintln!("cannot read the secret: {e}");
            std::process::exit(1);
        }
    };
    let hashed = hash(&secret);
    // `exit` runs no destructor: the secret is wiped before it
    // (SEC-client-secrets-kept-close).
    drop(secret);
    match hashed {
        Ok(entry) => {
            println!("{entry}");
            std::process::exit(0);
        }
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}

/// One line from standard input, the trailing newline dropped. On a Unix terminal echo is off while
/// it is typed, so the secret does not stand on the screen. It is held in a buffer wiped when it is
/// dropped, sized for any password a person types so it is not grown and left behind
/// (SEC-client-secrets-kept-close). The copy in the buffer of the process-wide standard
/// input, which the standard library keeps, is not wiped.
fn read_secret(program: &Program) -> std::io::Result<zeroize::Zeroizing<String>> {
    use std::io::{BufRead as _, IsTerminal as _};
    let stdin = std::io::stdin();
    let terminal = stdin.is_terminal();
    if terminal {
        eprint!("secret: ");
    }
    let _echo = terminal.then(program.echo_off).flatten();
    let mut line = zeroize::Zeroizing::new(String::with_capacity(4096));
    stdin.lock().read_line(&mut line)?;
    if terminal {
        eprintln!();
    }
    let kept = line.trim_end_matches(['\r', '\n']).len();
    line.truncate(kept);
    Ok(line)
}

/// Ends the process on a command `program` does not have: named where another program has it, and
/// with the usage elsewhere.
fn refuse_command(program: &Program, name: &str) -> ! {
    match &program.shared_in {
        Some(other) if other.commands.contains(&name) => {
            eprintln!(
                "{name} needs the program {other}, which has PostgreSQL and S3 — run `{other} \
                 {name}` with the same arguments",
                other = other.program
            );
            std::process::exit(1);
        }
        _ => program.usage(),
    }
}

/// The file `--config` names, if it does.
fn parse_args(program: &Program) -> Option<PathBuf> {
    let mut config = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "hash-credential" => hash_credential(program, args.next()),
            "audit-verify" => audit_verify(program, args),
            "pki" => pki(program, args),
            "migrate" => migrate(program, args),
            "--config" => match args.next() {
                Some(path) => config = Some(PathBuf::from(path)),
                None => program.usage(),
            },
            "--version" => {
                // The baked version, not `CARGO_PKG_VERSION` (OPS-each-program-stamps-its-version):
                // the number in the file is the release this build is *heading for*, and only the
                // program's stamp knows whether this is it.
                println!("{} {}", program.name, program.version);
                std::process::exit(0);
            }
            name => match program.commands.iter().find(|command| command.name == name) {
                Some(command) => (command.run)(program, &mut args),
                None => refuse_command(program, name),
            },
        }
    }
    config
}

/// Binds one plane's listener, or explains which one could not be bound and stops. A busy port is
/// an operator's mistake, not a panic — and with two listeners the message has to say *which*.
///
/// Bound up front, before either plane starts serving, so a busy port is reported as the message
/// above rather than as a failure out of a running server — and the TLS case gets that too, which
/// it did not while it bound lazily inside `serve`.
fn bind(address: SocketAddr, plane: &str) -> Result<std::net::TcpListener, String> {
    std::net::TcpListener::bind(address)
        .map_err(|e| format!("cannot bind {plane} on {address}: {e}"))
}

/// Ends a start that failed after the audit record began, as the shutdown ends the record
/// ([`close_record`]), and exits with code 1 and `message`. The thread that signs is off the token
/// before the process exits: a token's module can crash a process that exits while a thread is
/// still in it (SEC-audit-records-chained).
async fn fail_started(
    stores: &mut dyn Stores,
    leased: bool,
    audit_log: &crate::stores::audit_log::AuditLog,
    export: Option<&crate::stores::audit_export::AuditExport>,
    message: &str,
) -> ! {
    eprintln!("{message}");
    close_record(stores, leased, audit_log, export).await;
    std::process::exit(1);
}

/// Ends the audit record, at a shutdown and at a start that failed after it began: what is still
/// queued is written before the process, and the writer thread with it, ends
/// (SEC-audit-records-chained); on PostgreSQL the chain is closed then, and the lease released
/// only once it is, so that a chain left open is closed by the instance that takes over the
/// lapsed lease (SEC-audit-records-chained §7). The export's count of what it dropped is written
/// once more before the record closes, and what the record holds then is given its five seconds
/// to reach the receiver.
async fn close_record(
    stores: &mut dyn Stores,
    leased: bool,
    audit_log: &crate::stores::audit_log::AuditLog,
    export: Option<&crate::stores::audit_export::AuditExport>,
) {
    if let Some(export) = export {
        export.report_dropped(audit_log);
    }
    let closed = audit_log.close(std::time::Duration::from_secs(5));
    // What is dropped after the last count, or still waiting when the five seconds run out,
    // reaches neither the receiver nor a count in the record, which is closed by now; it is logged.
    if let Some(export) = export {
        let left = export.finish(std::time::Duration::from_secs(5));
        if left.dropped > 0 || left.waiting > 0 {
            error!(
                dropped = left.dropped,
                waiting = left.waiting,
                "audit entries did not reach the export's receiver before shutdown"
            );
        }
    }
    if leased {
        if closed {
            stores.release().await;
        } else {
            error!(
                "the audit chain could not be written out and closed before shutdown; the lease \
                 is left to lapse, so the instance that takes it over closes the chain"
            );
        }
    } else if !closed {
        error!(
            "the audit record could not be written out before shutdown; its last entries are lost"
        );
    }
}

async fn serve(program: &Program) {
    // The log goes to stderr, so that stdout carries only what a command prints as its result.
    // On PostgreSQL each line names the instance id of the lease the instance holds
    // (SRV-instances-share-one-database §1).
    let logged = crate::instance::LoggedId::default();
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .event_format(crate::instance::NamesInstance::new(
            tracing_subscriber::fmt::format(),
            logged.clone(),
        ))
        .init();

    // One TLS provider for the whole process (SEC-tls13-transports-bounded): ring, never a system
    // library.
    hivevm_tls::install_ring_provider();

    // The clock a lease and a sweep measure on counts a suspend of the host
    // (SRV-instances-share-one-database §3),
    // handed to the package store and the lease.
    let elapsed = (program.since_boot)().unwrap_or_else(crate::clock::Elapsed::monotonic);

    let Layered { config, origin, .. } = load_config(program, parse_args(program));
    // The planes this instance opens; the whole configuration was read and checked as for both
    // (SRV-instances-share-one-database §22 and §25).
    let opens = config.planes();
    info!("{}", opens.startup_line());

    // The TLS material first: a Server that cannot serve it does not start, and admission needs
    // to know which CA issued what (SEC-tls13-transports-bounded,
    // SEC-admission-bootstrap-ca-optional).
    let ml_dsa_65 = hivevm_tls::ml_dsa::available();
    let planes = match config
        .tls
        .as_ref()
        .ok_or_else(|| "[tls] is required".to_string())
        .and_then(|tls| {
            crate::listeners::tls::server_tls(
                tls,
                config.rest.tls.as_ref(),
                config.enrolment.as_ref(),
                ml_dsa_65,
            )
        })
        .and_then(|planes| {
            let agent = planes
                .agent
                .rustls_config(ml_dsa_65)
                .map_err(|e| crate::trust::error::with_causes(&e))?;
            let operator = planes
                .operator
                .rustls_config(ml_dsa_65)
                .map_err(|e| crate::trust::error::with_causes(&e))?;
            let enrolment = planes
                .enrolment
                .rustls_config(ml_dsa_65)
                .map_err(|e| crate::trust::error::with_causes(&e))?;
            Ok((
                agent,
                operator,
                planes.issuers,
                planes.authorities,
                enrolment,
            ))
        }) {
        Ok(planes) => planes,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    // The data directory is this process's alone until it ends, whatever still writes there while
    // it shuts down: the lock is never given back, and the operating system takes it
    // (SRV-one-server-per-data-dir §1).
    match crate::lock_data_dir(&config) {
        Ok(lock) => std::mem::forget(lock),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
    // Where the records live (SRV-state-stores-contract-pair): the stores the program hands over
    // (SRV-ha-server-own-crate §4).
    let mut stores = match (program.open)(Opening {
        config: &config,
        elapsed,
        logged,
    }) {
        Ok(stores) => stores,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    let clock: Arc<dyn crate::domain::time::Clock> = Arc::new(crate::clock::SystemClock);
    // SEC-admission-bootstrap-ca-optional: closed until an operator opens it; the window and its
    // queue survive a restart (SRV-state-stores-contract-pair §8).
    let enrolment = match config.enrolment.as_ref().map(|section| {
        info!("hosts with a bootstrap certificate may enrol while an operator opens the window");
        crate::trust::enrolment::Enrolment::open_on(clock.clone(), stores.records().enrolment())
            .map(|enrolment| {
                enrolment.with_max_pending_per_bootstrap(section.max_pending_per_bootstrap)
            })
    }) {
        None => None,
        Some(Ok(enrolment)) => Some(Arc::new(enrolment)),
        Some(Err(e)) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    let limits = config.admission_throttle.limits();
    // The enrolment tokens, where the enrolment listener is configured
    // (SEC-enrolment-bootstrap-or-token §13).
    let token_listen = config
        .enrolment
        .as_ref()
        .and_then(|enrolment| enrolment.token_listen);
    let enrolment_tokens = match token_listen.map(|_| {
        crate::trust::enrolment_token::EnrolmentTokens::open_on(
            clock.clone(),
            Arc::new(crate::trust::token_secrets::SystemSecrets),
            stores.records().enrolment_tokens(),
        )
    }) {
        None => None,
        Some(Ok(tokens)) => Some(Arc::new(tokens)),
        Some(Err(e)) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };

    let connection_offer = config
        .connection_offer
        .as_ref()
        .map(crate::fleet::ConnectionOffer::from_config);
    if connection_offer.is_some() {
        // SEC-connection-settings-never-plaintext.
        info!("offering connection settings to the fleet");
    }
    // The token the CA keys and the audit key may live on, opened before any key is read from it;
    // a module, token, PIN or key that is not there fails startup, naming it
    // (SEC-admission-bootstrap-ca-optional §35).
    let (token, audit_key) = match config
        .pkcs11
        .as_ref()
        .map(crate::trust::pkcs11::Token::open)
        .transpose()
        .and_then(|token| {
            let audit_key = match (&token, &config.audit.key_label) {
                (Some(token), Some(label)) => Some(token.key("[audit] key_label", label)?),
                _ => None,
            };
            Ok((token, audit_key))
        }) {
        Ok(opened) => opened,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    // A renewal proof may come from any CA of `client_ca_file`, so a host renews across a move to
    // new CA keys (clause 13 of the same ADR).
    let client_ca = match config
        .client_ca
        .as_ref()
        .zip(config.tls.as_ref())
        .map(|(section, tls)| {
            crate::trust::ca::ClientCa::for_server(section, tls, token.as_ref(), ml_dsa_65)
        })
        .transpose()
    {
        Ok(ca) => {
            if let Some(ca) = &ca {
                // SEC-admission-bootstrap-ca-optional.
                info!(
                    validity_days = ca.validity_days(),
                    "signing client certificates for Agents that ask"
                );
            }
            ca
        }
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    // The bootstrap CA's key, when the Server issues bootstrap certificates
    // (SEC-enrolment-bootstrap-or-token).
    let bootstrap = match config.enrolment.as_ref().map(|enrolment| {
        crate::trust::ca::BootstrapCa::from_config_on(
            enrolment,
            config.client_ca.as_ref(),
            token.as_ref(),
        )
        .and_then(|signer| {
            if signer.is_some() {
                info!("issuing bootstrap certificates on an operator's request");
            }
            crate::trust::bootstrap::BootstrapCertificates::on(
                signer.map(|ca| Box::new(ca) as Box<dyn crate::trust::bootstrap::BootstrapSigner>),
                stores.records(),
                clock.clone(),
            )
            .map(|record| {
                // Without a bootstrap CA issuing one answers 409 naming the setting
                // (SEC-admission-bootstrap-ca-optional §17).
                if enrolment.bootstrap_ca_file.is_some() {
                    record
                } else {
                    record.without_ca()
                }
            })
        })
    }) {
        None => None,
        Some(Ok(record)) => Some(Arc::new(record)),
        Some(Err(e)) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    // What the Server serves, trusts and signs with until it restarts, read right after the files
    // above were: the warnings below judge these, not whatever the files hold later
    // (OPS-operator-program-fleetctl §21).
    let watched = crate::trust::pki::loaded_of(&config.certificate_files(), &config.ca_bundles());
    if let Some(notice) = uploaded_artifacts_notice(client_ca.is_some()) {
        // SRV-fleet-record-agents-hosts §16.
        info!("{notice}");
    }
    let telemetry_offer = config
        .telemetry_offer
        .as_ref()
        .map(crate::fleet::TelemetryOffer::from_config)
        .unwrap_or_default();
    if config.telemetry_offer.is_some() {
        // CLT-client-measures.
        info!("offering the fleet somewhere to send its own telemetry");
    }
    // What the client CA signed and what is revoked (SEC-admission-bootstrap-ca-optional), kept
    // beside the fleet's records.
    let revocations = match stores.records().ledger().and_then(|store| {
        crate::trust::revocation::Revocations::open(store, clock.clone(), planes.3.clone())
    }) {
        Ok(revocations) => Arc::new(revocations),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    // The floor of each Agent type (PKG-versions-high-water-mark-floor), checked against the same
    // key as the package signatures, and served to every member.
    // Beside it, the ML-DSA-65 key the second signature of each is checked against
    // (SEC-post-quantum-hybrid §21). A build without the `post-quantum` feature has none, its
    // start refused a key, and it reports each ML-DSA-65 signature unchecked
    // (SEC-post-quantum-hybrid §29).
    let ml_dsa_key = match config.packages.verification_key_ml_dsa() {
        Ok(key) => key,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    if ml_dsa_key.is_some() {
        info!("checking ML-DSA-65 package signatures against [packages] verification_key_ml_dsa");
    }
    let ml_dsa_verifier = || -> Option<Box<dyn crate::domain::packages::SignatureVerifier>> {
        ml_dsa_key.clone().map(|key| {
            Box::new(crate::config::MlDsa65Verifier::new(key))
                as Box<dyn crate::domain::packages::SignatureVerifier>
        })
    };
    let floors = match config.packages.verification_key().and_then(|key| {
        crate::domain::floors::PackageFloors::open(stores.records().floors()).map(|floors| {
            floors
                .with_verifier(key.map(|key| {
                    Box::new(crate::config::Ed25519Verifier::new(key))
                        as Box<dyn crate::domain::packages::SignatureVerifier>
                }))
                .with_ml_dsa_verifier(ml_dsa_verifier())
        })
    }) {
        Ok(floors) => Arc::new(floors),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    // The package store before the lease, so that a bucket that fails startup leaves no lease
    // and no audit chain behind. Its startup cleanup needs no lease of this instance: it lists the
    // staging keys before it asks which leases are live
    // (SRV-state-stores-contract-pair §16).
    let packages = config
        .packages
        .verification_key()
        .and_then(|key| {
            if key.is_some() {
                // PKG-signed-packages-and-delivery.
                info!("checking package signatures against [packages] verification_key");
            }
            stores.packages().map(|store| {
                store
                    .with_verifier(key.map(|key| {
                        Box::new(crate::config::Ed25519Verifier::new(key))
                            as Box<dyn crate::domain::packages::SignatureVerifier>
                    }))
                    .with_ml_dsa_verifier(ml_dsa_verifier())
            })
        })
        .and_then(|store| {
            if !store.is_empty() {
                // PKG-signed-packages-and-delivery.
                info!("offering software packages to the fleet");
            }
            crate::fleet::PackageOffering::on(stores.records(), store)
        });
    let packages = match packages {
        Ok(offering) => Some(offering),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    // The audit record's export, where `[audit.export]` names a receiver: started before the
    // lease, whose first entry it carries too (SEC-audit-records-chained §15). Without the section
    // the Server opens no such connection.
    let export = match config.audit.export.as_ref().map(|export| {
        crate::stores::audit_export::AuditExport::start(export, tokio::runtime::Handle::current())
    }) {
        None => None,
        Some(Ok(export)) => Some(Arc::new(export)),
        Some(Err(e)) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    // With PostgreSQL, a lease before anything is decided and before any listener opens
    // (SRV-instances-share-one-database §1–§3):
    // the audit chain is the lease's.
    let sink = export.as_ref().map(|export| export.sink());
    let lease = match stores.take_lease(sink.clone()) {
        Ok(lease) => lease,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    // The audit record (SEC-audit-records-chained), opened before anything is decided: one chain in
    // files, or on PostgreSQL the chain of each lease
    // (SEC-audit-records-chained).
    // With the audit key, the heads of every chain are signed about once a minute and at the
    // shutdown's close; without it the chains alone are the record, and the Server says so
    // (SEC-audit-records-chained §11 and §14).
    if audit_key.is_none() {
        tracing::warn!(
            "the heads of the audit record are not signed: [audit] key_label names no audit key \
             on a token, so the chains alone are the record"
        );
    }
    let signing = |source: Box<dyn crate::domain::audit::CheckpointSource>| {
        audit_key.clone().map(|key| {
            crate::stores::audit_log::Signing::new(
                Arc::new(key) as Arc<dyn crate::trust::signing::CheckpointSigner>,
                source,
            )
        })
    };
    let started = stores
        .audit(audit_key.is_some())
        .and_then(|(store, checkpoints)| {
            crate::stores::audit_log::AuditLog::start_signing(
                store,
                config.audit.limits(),
                clock.clone(),
                lease.clone().map(|lease| (lease.held, Some(lease.proof))),
                sink,
                signing(checkpoints),
            )
        });
    let audit_log = match started {
        Ok(audit) => Arc::new(audit),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    let audit: Arc<dyn crate::domain::audit::Audit> = audit_log.clone();
    // What the export's queue dropped is written into the record about once a minute.
    if let Some(export) = &export {
        export.report_every(audit.clone());
    }
    // The token's signatures are written to the record, and a software token says so at every
    // start (SEC-admission-bootstrap-ca-optional §38 and §39).
    if let Some(token) = &token {
        token.set_audit(audit.clone());
        token.warn_if_software(audit.as_ref());
    }
    stores.audit_started(&audit_log);
    if let Some(enrolment) = &enrolment {
        enrolment.set_audit(audit.clone());
    }
    // Before a certificate the Server depends on ends, say so: at startup and once a day
    // (OPS-operator-program-fleetctl §21). Nothing stops; the hosts decide for themselves.
    crate::trust::pki::warn_endings(
        &watched,
        Some(audit.as_ref()),
        time::OffsetDateTime::now_utc(),
    );
    tokio::spawn({
        let audit = audit.clone();
        async move {
            let mut daily = tokio::time::interval(std::time::Duration::from_secs(24 * 60 * 60));
            daily.tick().await;
            loop {
                daily.tick().await;
                crate::trust::pki::warn_endings(
                    &watched,
                    Some(audit.as_ref()),
                    time::OffsetDateTime::now_utc(),
                );
            }
        }
    });
    if let Some(warning) = config.rate_limit_warning() {
        // SEC-tls13-transports-bounded §42.
        warn!("{warning}");
    }
    let agent_rate = Arc::new(crate::trust::agent_rate::AgentRate::new(
        config.agent_rate_limit.limits(),
        config.max_agents,
        clock.clone(),
    ));
    let leased = lease.is_some();
    let state = match AppState::on(stores.records()) {
        Ok(state) => Arc::new(
            state
                .with_agent_rate(Some(agent_rate))
                .with_connection_offer(connection_offer)
                .with_client_ca(client_ca)
                .with_enrolment(enrolment.clone())
                .with_bootstrap(bootstrap)
                .with_enrolment_tokens(enrolment_tokens)
                .with_revocations(Some(revocations.clone()))
                .with_floors(Some(floors))
                .with_audit(Some(audit.clone()))
                .with_telemetry_offer(telemetry_offer)
                .with_packages(packages)
                .with_max_message_size(config.max_message_size_bytes)
                .with_max_package_size(config.max_package_size_bytes)
                .with_max_total_package_bytes(config.max_total_package_bytes)
                .with_stale_after(std::time::Duration::from_secs(config.stale_after_secs))
                .with_max_agents(config.max_agents)
                .with_presence_interval(config.database.presence_interval().unwrap_or_default()),
        ),
        Err(e) => fail_started(stores.as_mut(), leased, &audit_log, export.as_deref(), &e).await,
    };
    // On files an approval writes its decision before its register entry: one a write between
    // the two left decided without its entry waits again (SRV-state-stores-contract-pair §9).
    let read_certificate = |pem: &str| {
        let der = hivevm_tls::certificates(pem.as_bytes())
            .map_err(|e| crate::trust::error::with_causes(&e))?;
        crate::trust::ca::facts(der.first().ok_or("no certificate in the PEM")?.as_ref())
    };
    match state.take_back_unregistered_approvals(&read_certificate) {
        Ok(0) => {}
        Ok(taken) => warn!(
            requests = taken,
            "approved enrolment requests whose certificate the register does not hold wait again"
        ),
        Err(e) => {
            fail_started(
                stores.as_mut(),
                leased,
                &audit_log,
                export.as_deref(),
                &format!("cannot take back an approval whose certificate is not registered: {e}"),
            )
            .await
        }
    }
    // Two planes, two listeners (SEC-tls13-transports-bounded): Agents reach the OpAMP endpoint and
    // the package downloads their offers point at; operators reach the REST API, its docs, and the
    // UI. Each plane's use cases and router are built only where the instance opens that plane
    // (SRV-instances-share-one-database §24).
    let (agent_tls, operator_tls, issuers, _, enrolment_tls) = planes;
    // The Agent plane's admission throttle, which the enrolment listener shares: a refused token
    // counts as a failed handshake of its address (SEC-enrolment-bootstrap-or-token §12).
    let agent_throttle = Arc::new(crate::trust::throttle::Throttle::new(limits, clock.clone()));
    // The enrolment listener opens exactly where the Agent plane does
    // (SEC-enrolment-bootstrap-or-token §9).
    let enrolling = token_listen.filter(|_| opens.agent).map(|address| {
        info!("the enrolment listener admits a certificate request by enrolment token");
        (
            address,
            crate::enrolment_app(
                state.clone(),
                crate::agent_plane::agent_cases::Admission::new(false)
                    .with_enrolment(crate::listeners::tls::Issuers::default(), enrolment.clone())
                    .with_audit(Some(audit.clone()))
                    .with_throttle(agent_throttle.clone()),
            ),
        )
    });
    let agents = opens.agent.then(|| {
        // The certificate is the whole of admission (SEC-admission-bootstrap-ca-optional): the
        // configuration was refused at load without the client CA.
        info!("the OpAMP endpoint admits by client certificate");
        crate::agent_app(
            state.clone(),
            crate::agent_plane::agent_cases::Admission::new(true)
                .with_enrolment(issuers, enrolment)
                .with_revocations(Some(revocations.clone()))
                .with_audit(Some(audit.clone()))
                .with_throttle(agent_throttle),
        )
    });
    let operator_auth = match config
        .rest
        .auth
        .as_ref()
        .map(crate::operator_plane::operator_cases::OperatorAuth::from_config)
        .transpose()
    {
        Ok(auth) => auth.map(|auth| {
            auth.with_audit(Some(audit.clone())).with_throttle(Arc::new(
                crate::trust::throttle::Throttle::new(limits, clock.clone()),
            ))
        }),
        Err(e) => {
            fail_started(
                stores.as_mut(),
                leased,
                &audit_log,
                export.as_deref(),
                &format!("{origin}: {e}"),
            )
            .await
        }
    };
    // `[rest.auth]` is read and checked on every instance, the Operator plane open or not
    // (SRV-instances-share-one-database §25).
    let operators = opens.operator.then(|| {
        if operator_auth.is_some() {
            // SEC-admission-bootstrap-ca-optional. Both planes serve TLS, so the password never
            // crosses a network in clear (SEC-tls13-transports-bounded).
            info!("the REST API and the UI require authentication");
        }
        crate::operator_app(state.clone(), operator_auth)
    });

    stores.serving(&state);
    // A restart whose command was not sent and whose put-back failed is tried again until it
    // holds, on every store
    // (SRV-instances-share-one-database §8).
    crate::instance::retry_restarts(state.clone());
    // The handlers are installed before any plane is bound and logged as served, so a stop
    // sent as soon as the log says so drains the planes rather than ending the process.
    let shutdown = shutdown_signal();
    // Every listener the instance opens is bound before any serves, and none other
    // (SEC-tls13-transports-bounded §20).
    let bound = (|| {
        Ok::<_, String>((
            agents
                .as_ref()
                .map(|_| bind(config.listen, "the Agent plane"))
                .transpose()?,
            operators
                .as_ref()
                .map(|_| bind(config.rest.listen, "the Operator plane"))
                .transpose()?,
            enrolling
                .as_ref()
                .map(|(address, _)| bind(*address, "the enrolment listener"))
                .transpose()?,
        ))
    })();
    let (agent_listener, operator_listener, enrolment_listener) = match bound {
        Ok(bound) => bound,
        Err(e) => fail_started(stores.as_mut(), leased, &audit_log, export.as_deref(), &e).await,
    };
    if let Some((address, _)) = enrolling.as_ref() {
        info!(listen = %address, "serving enrolment by token over TLS");
    }
    if agent_listener.is_some() {
        info!(listen = %config.listen, "serving the OpAMP endpoint and package downloads over TLS");
    }
    if operator_listener.is_some() {
        info!(listen = %config.rest.listen, "serving the REST API, the API docs, and the UI over TLS");
    }
    // One signal, every plane the instance opens: the interrupt is watched once, and the planes
    // drain together within a bounded window (SEC-tls13-transports-bounded §23).
    let served = crate::instance::serve(
        crate::instance::Planes {
            agent: agents
                .zip(agent_listener)
                .map(|(router, listener)| crate::instance::Plane {
                    router,
                    listener,
                    tls: agent_tls,
                    max_connections: config.max_connections,
                    max_new_connections_per_sec: Some(config.max_new_connections_per_sec),
                }),
            operator: operators.zip(operator_listener).map(|(router, listener)| {
                crate::instance::Plane {
                    router,
                    listener,
                    tls: operator_tls,
                    max_connections: config.rest.max_connections,
                    max_new_connections_per_sec: None,
                }
            }),
            enrolment: enrolling
                .zip(enrolment_listener)
                .map(|((_, router), listener)| crate::instance::Plane {
                    router,
                    listener,
                    tls: enrolment_tls,
                    max_connections: config.max_connections,
                    max_new_connections_per_sec: Some(config.max_new_connections_per_sec),
                }),
            drain: std::time::Duration::from_secs(config.drain_secs),
            state: state.clone(),
            pace: None,
        },
        lease.as_ref().map(|lease| lease.held.clone()),
        lease.as_ref().map(|lease| lease.proof.clone()),
        shutdown,
    )
    .await;
    if let Err(e) = &served {
        error!("{e}");
    }
    // A new lease that found a schema a newer Server migrated stops the instance as a failed
    // start does, naming both versions
    // (SRV-instances-share-one-database §16).
    if let Some(refusal) = stores.outdated() {
        eprintln!("{refusal}");
    }
    // The graceful-shutdown flush (SRV-fleet-record-agents-hosts): every record's current timestamp
    // and sequence number, so the ordinary restart restores a fleet without gaps or false silence.
    state.flush_agents();
    // And the presence of every Agent, its sessions ended by the drain, before the lease goes
    // (SRV-instances-share-one-database §3).
    stores.served(&state).await;
    close_record(stores.as_mut(), leased, &audit_log, export.as_deref()).await;
    // Nothing is recorded after the close: a decision taken since is refused, and counted here
    // (SEC-audit-records-chained §5).
    let unrecorded = audit_log.unrecorded_count();
    if unrecorded > 0 {
        error!(unrecorded, "decisions went unrecorded at shutdown");
    }
    // A plane that could not be served is a failure a service manager restarts on.
    if served.is_err() {
        std::process::exit(1);
    }
}

/// The shutdown signal: `SIGTERM`, which a service manager sends on stop, or `SIGINT` from a
/// terminal. Either one drains both planes and saves the fleet before the process exits. Both
/// handlers are installed when this is called, not when the future is first polled, so a signal
/// that arrives while the Server is still starting is not left to its default of ending the
/// process.
fn shutdown_signal() -> impl std::future::Future<Output = ()> {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let mut terminate =
            signal(SignalKind::terminate()).expect("installing the SIGTERM handler");
        let mut interrupt = signal(SignalKind::interrupt()).expect("installing the SIGINT handler");
        async move {
            tokio::select! {
                _ = terminate.recv() => {}
                _ = interrupt.recv() => {}
            }
        }
    }
    #[cfg(not(unix))]
    {
        async {
            let _ = tokio::signal::ctrl_c().await;
        }
    }
}

/// What a Server that signs no CSRs says once at startup (SRV-fleet-record-agents-hosts §16): its
/// hosts hold the certificates an operator provisioned, and only one that names its host is served
/// an uploaded artifact.
fn uploaded_artifacts_notice(signs_csrs: bool) -> Option<String> {
    (!signs_csrs).then(|| {
        format!(
            "without [client_ca], uploaded artifacts reach only hosts whose certificate names a \
             host ({}<id>)",
            fleet_protocol::host::HOST_URI_PREFIX
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `hash-credential` makes an operator's Basic entry and nothing else: the Agent plane has no
    /// credential to hash.
    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn hash_credential_hashes_a_basic_password_alone() {
        let basic = hasher(Some("--basic")).expect("--basic is a scheme");
        let entry = basic("s3cret").expect("hash");
        crate::operator_plane::credentials::check_basic(&entry)
            .expect("an entry server.toml keeps");
        assert!(!entry.contains("s3cret"));
        assert!(hasher(Some("--bearer")).is_none(), "--bearer is gone");
        assert!(hasher(None).is_none());
    }

    /// Without `[client_ca]` the Server says at startup that an uploaded artifact needs a
    /// certificate naming a host, and how one is named; with it, it says nothing.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn a_server_without_client_ca_says_uploaded_artifacts_need_a_host() {
        let notice = uploaded_artifacts_notice(false).expect("a notice");
        assert!(notice.contains("uploaded artifacts"), "{notice}");
        assert!(notice.contains("urn:opamp-fleet:host:<id>"), "{notice}");
        assert!(uploaded_artifacts_notice(true).is_none());
    }
}
