//! Entry point: load the configuration from `server.toml` and the environment (SRV-configuration-toml-and-environment), bind the
//! two listeners (plain or TLS) — the Agent plane and the Operator plane (SEC-tls13-transports-bounded) — and serve
//! both until interrupted.
//!
//! Both planes are served the same way whether or not TLS is configured, so that what bounds a
//! connection before it becomes a request holds on all four surfaces (SEC-tls13-transports-bounded). Only the acceptor
//! differs.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use fleet_server::config::{Layered, ServerConfig};
use fleet_server::fleet::AppState;
use tracing::{error, info, warn};

fn usage() -> ! {
    eprintln!(
        "Usage: server [--config <server.toml>] [--version]\n       \
         server hash-credential --basic   (reads the password from standard input)\n       \
         server audit-verify <data_dir>/audit [--audit-key <PEM file> [--since <file>]]\n       \
         server audit-verify --config <server.toml> [--archive <old data_dir>/audit]\n          \
                             [--audit-key <PEM file> [--since <file>]]\n       \
         server pki status [--config <server.toml>]\n       \
         server migrate --config-dir <old> --packages-dir <old> --data-dir <new>\n       \
         server migrate-to-postgres --from <data_dir> [--data-dir <new>] [--config <server.toml>]\n       \
         server blobs-to-s3 --data-dir <data_dir> [--config <server.toml>]"
    );
    std::process::exit(2);
}

/// `server audit-verify <dir>` (SEC-audit-records-chained §3): walks the audit record's files in order and
/// names the first entry whose `prev` does not match the entry before it. `server audit-verify
/// --config <server.toml> [--archive <dir>]` walks every chain of the record in the database
/// instead, lists the open ones, and checks the archive a move from files left
/// (SEC-audit-records-chained §8 and §9). Either form, given `--audit-key <PEM file>`, checks every chain
/// against the signed checkpoints too, from the saved checkpoint line in the file `--since` names
/// where one is given, and prints the newest checkpoint's line after `checkpoint: `
/// (SEC-audit-records-chained §13).
fn audit_verify(mut args: impl Iterator<Item = String>) -> ! {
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
            _ => usage(),
        };
        match args.next() {
            Some(path) if slot.is_none() => *slot = Some(PathBuf::from(path)),
            _ => usage(),
        }
    }
    if since.is_some() && key.is_none() {
        usage();
    }
    let read = |what: &str, path: &PathBuf| {
        std::fs::read(path).unwrap_or_else(|e| {
            eprintln!("cannot read {what} {}: {e}", path.display());
            std::process::exit(1);
        })
    };
    let check = key.map(|key| {
        let key =
            fleet_server::stores::checkpoint::AuditKey::from_pem(&read("the audit key", &key))
                .unwrap_or_else(|e| {
                    eprintln!("{e}");
                    std::process::exit(1);
                });
        let since = since.map(|since| {
            String::from_utf8_lossy(&read("the saved checkpoint", &since)).into_owned()
        });
        fleet_server::domain::audit::Check::new(key, since)
    });
    let verified = match (dir, config) {
        (Some(dir), None) if archive.is_none() => audit_verify_files(&dir, check),
        (None, Some(config)) => audit_verify_database(&config, archive.as_deref(), check),
        _ => usage(),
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
fn print_checked(report: Option<&fleet_server::domain::audit::Report>) {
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

/// `server audit-verify --config <server.toml>`: every chain of the record in the database.
fn audit_verify_database(
    config: &std::path::Path,
    archive: Option<&std::path::Path>,
    check: Option<fleet_server::domain::audit::Check>,
) -> Result<std::convert::Infallible, String> {
    let checked = check.is_some();
    let config = load_config(Some(config.to_path_buf())).config;
    let Some(database) = config.database.postgres() else {
        return Err(
            "the configuration names no database — with [database] store = \"fs\" verify the \
             files: server audit-verify <data_dir>/audit"
                .to_string(),
        );
    };
    // With the Server's own credentials, touching nothing.
    let database = fleet_server::stores::postgres::Database::open(
        database,
        fleet_server::stores::postgres::Opening {
            migrations: None,
            ..fleet_server::stores::postgres::Opening::default()
        },
    )?;
    let verified = fleet_server::stores::postgres::verify_audit(&database, archive, check)?;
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
    check: Option<fleet_server::domain::audit::Check>,
) -> Result<std::convert::Infallible, String> {
    let (files, verified) = fleet_server::stores::fs::verify_audit(dir)?;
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
        .map(|check| fleet_server::stores::fs::check_audit_checkpoints(dir, check))
        .transpose()?;
    print_checked(report.as_ref());
    failed |= report.as_ref().is_some_and(|report| report.failed);
    std::process::exit(i32::from(failed));
}

/// The configuration every command that reads one reads (SRV-configuration-toml-and-environment §2): the file `--config`
/// or `FLEET_SERVER_CONFIG` names, or `server.toml` in the working directory when it exists, with
/// the environment over it. The keys the environment set are logged by name. Stops the process on
/// an error.
fn load_config(named: Option<PathBuf>) -> Layered {
    let layered = fleet_server::config::config_file(
        named,
        std::env::var_os(fleet_server::config::CONFIG_FILE_VARIABLE),
        std::path::Path::new("server.toml"),
    )
    .and_then(|file| {
        let variables = fleet_server::config::server_variables()?;
        ServerConfig::load_layered(file.as_deref(), variables)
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

/// `server pki status [--config <server.toml>]` (OPS-operator-program-fleetctl §22): when each certificate the
/// Server host depends on ends. The commands that make certificates are the operator tool's
/// (OPS-operator-program-fleetctl); the Server binary makes none.
fn pki(mut args: impl Iterator<Item = String>) -> ! {
    use fleet_server::trust::pki;
    let named = match (
        args.next().as_deref(),
        args.next().as_deref(),
        args.next(),
        args.next(),
    ) {
        (Some("status"), None, None, None) => None,
        (Some("status"), Some("--config"), Some(path), None) => Some(PathBuf::from(path)),
        _ => usage(),
    };
    let config = load_config(named).config;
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

/// `server migrate --config-dir <old> --packages-dir <old> --data-dir <new>` (SRV-state-stores-contract-pair §26):
/// moves the state an older Server kept under `config_dir` and `packages_dir` into a new, empty
/// `data_dir`, copying, so the old directories stay as the backup. It is run while the Server is
/// stopped — a Server still writing the old directories would be copied half-way — and that is the
/// operator's to ensure: the older Server takes no lock this could test. Prints what it carried,
/// dropped and listed, and exits non-zero when trust data could not be carried.
fn migrate(mut args: impl Iterator<Item = String>) -> ! {
    let (mut config_dir, mut packages_dir, mut data_dir) = (None, None, None);
    while let Some(flag) = args.next() {
        let slot = match flag.as_str() {
            "--config-dir" => &mut config_dir,
            "--packages-dir" => &mut packages_dir,
            "--data-dir" => &mut data_dir,
            _ => usage(),
        };
        match args.next() {
            Some(path) if slot.is_none() => *slot = Some(PathBuf::from(path)),
            _ => usage(),
        }
    }
    let (Some(config_dir), Some(packages_dir), Some(data_dir)) =
        (config_dir, packages_dir, data_dir)
    else {
        usage()
    };
    match fleet_server::migrate::run(&config_dir, &packages_dir, &data_dir) {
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

/// `server migrate-to-postgres --from <data_dir> [--data-dir <new>] [--config <server.toml>]`
/// (SRV-state-stores-contract-pair §27): copies the records of `data_dir` into
/// the database the configuration names, leaving the old directory as the backup and its audit
/// record as the archive the first chain links to. With the filesystem blob store the blobs go into
/// a new, empty `data_dir`; with S3 there is none, `--data-dir` is refused, and the blobs the
/// Package entries reference are uploaded into the bucket. It is run while the Server is stopped;
/// it takes the database's lock, so a Server still running against it stops the copy. Prints what
/// it copied, and exits non-zero when it could not copy all of it, leaving the database without
/// the Server's tables.
fn migrate_to_postgres(mut args: impl Iterator<Item = String>) -> ! {
    let (mut from, mut data_dir, mut config) = (None, None, None);
    while let Some(flag) = args.next() {
        let slot = match flag.as_str() {
            "--from" => &mut from,
            "--data-dir" => &mut data_dir,
            "--config" => &mut config,
            _ => usage(),
        };
        match args.next() {
            Some(path) if slot.is_none() => *slot = Some(PathBuf::from(path)),
            _ => usage(),
        }
    }
    let Some(from) = from else { usage() };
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
            fleet_server::stores::postgres::Blobs::Bucket(bucket),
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
            fleet_server::stores::postgres::Blobs::Files(data_dir),
            format!(
                "copied into the database {} and into {} — set data_dir to it in server.toml, \
                 keep [database] store = \"postgres\", and start the Server; {} stays as the \
                 backup",
                database.dbname,
                data_dir.display(),
                from.display()
            ),
        ),
        (None, None) => usage(),
    };
    match fleet_server::stores::postgres::import_state(&from, blobs, database) {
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
fn blobs_to_s3(mut args: impl Iterator<Item = String>) -> ! {
    let (mut data_dir, mut config) = (None, None);
    while let Some(flag) = args.next() {
        let slot = match flag.as_str() {
            "--data-dir" => &mut data_dir,
            "--config" => &mut config,
            _ => usage(),
        };
        match args.next() {
            Some(path) if slot.is_none() => *slot = Some(PathBuf::from(path)),
            _ => usage(),
        }
    }
    let Some(data_dir) = data_dir else { usage() };
    let config = load_config(config).config;
    let (Some(database), Some(bucket)) = (config.database.postgres(), config.blobs.s3()) else {
        eprintln!(
            "the configuration names no database or no bucket — set [database] store = \
             \"postgres\" and [blobs] store = \"s3\" as the Server will start, then run again"
        );
        std::process::exit(1);
    };
    match fleet_server::stores::postgres::blobs_to_s3(&data_dir, database, bucket) {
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

/// What makes the entry `server.toml` keeps from a secret.
type Hasher = fn(&str) -> Result<String, String>;

/// The hash `server hash-credential` makes for a scheme: Basic, for an operator's password in
/// `[rest.auth]`, and nothing else — the Agent plane has no credential (SEC-admission-bootstrap-ca-optional §21).
fn hasher(scheme: Option<&str>) -> Option<Hasher> {
    match scheme {
        Some("--basic") => Some(fleet_server::operator_plane::credentials::hash_basic),
        _ => None,
    }
}

/// `server hash-credential --basic` (SEC-admission-bootstrap-ca-optional §21): reads the password from standard input —
/// without echo on a terminal — and prints the entry `server.toml` keeps instead of it.
fn hash_credential(scheme: Option<String>) -> ! {
    let Some(hash) = hasher(scheme.as_deref()) else {
        usage()
    };
    let secret = match read_secret() {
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
fn read_secret() -> std::io::Result<zeroize::Zeroizing<String>> {
    use std::io::{BufRead as _, IsTerminal as _};
    let stdin = std::io::stdin();
    let terminal = stdin.is_terminal();
    if terminal {
        eprint!("secret: ");
    }
    let _echo = terminal.then(EchoOff::new).flatten();
    let mut line = zeroize::Zeroizing::new(String::with_capacity(4096));
    stdin.lock().read_line(&mut line)?;
    if terminal {
        eprintln!();
    }
    let kept = line.trim_end_matches(['\r', '\n']).len();
    line.truncate(kept);
    Ok(line)
}

/// Terminal echo switched off for as long as it lives.
struct EchoOff {
    #[cfg(unix)]
    saved: libc::termios,
}

impl EchoOff {
    #[cfg(unix)]
    fn new() -> Option<Self> {
        // SAFETY: tcgetattr/tcsetattr on standard input with a termios this function owns.
        unsafe {
            let mut saved: libc::termios = std::mem::zeroed();
            if libc::tcgetattr(libc::STDIN_FILENO, &mut saved) != 0 {
                return None;
            }
            let mut silent = saved;
            silent.c_lflag &= !libc::ECHO;
            (libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &silent) == 0)
                .then_some(EchoOff { saved })
        }
    }

    #[cfg(not(unix))]
    fn new() -> Option<Self> {
        None
    }
}

impl Drop for EchoOff {
    fn drop(&mut self) {
        #[cfg(unix)]
        // SAFETY: restores the termios read in `new`.
        unsafe {
            libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &self.saved);
        }
    }
}

/// The file `--config` names, if it does.
fn parse_args() -> Option<PathBuf> {
    let mut config = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "hash-credential" => hash_credential(args.next()),
            "audit-verify" => audit_verify(args),
            "pki" => pki(args),
            "migrate" => migrate(args),
            "migrate-to-postgres" => migrate_to_postgres(args),
            "blobs-to-s3" => blobs_to_s3(args),
            "--config" => match args.next() {
                Some(path) => config = Some(PathBuf::from(path)),
                None => usage(),
            },
            "--version" => {
                // The baked version, not `CARGO_PKG_VERSION` (OPS-cargo-decides-product-version): the number in the file is
                // the release this build is *heading for*, and only `fleet_core::version::current` knows
                // whether this is it.
                println!("server {}", fleet_core::version::current());
                std::process::exit(0);
            }
            _ => usage(),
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
fn bind(address: SocketAddr, plane: &str) -> std::net::TcpListener {
    match std::net::TcpListener::bind(address) {
        Ok(listener) => listener,
        Err(e) => {
            eprintln!("cannot bind {plane} on {address}: {e}");
            std::process::exit(1);
        }
    }
}

/// The most malloc arenas the Server's process uses on glibc, unless `MALLOC_ARENA_MAX` names
/// another count.
///
/// glibc gives a thread that finds every arena in use an arena of its own, up to eight for each
/// CPU, and an arena keeps most of what is freed in it for its own later use. The Server's work
/// moves from thread to thread, the runtime's workers and the blocking pool that calls the store,
/// and a read of the whole fleet, as a rollout makes, allocates and frees on whichever thread runs
/// it. With an arena for each thread, an instance's resident memory grows with each such read on a
/// thread whose arena has not held one yet, long after the memory in use has levelled off: in the
/// G-20 load test, an instance with 205 MiB in use held 1.3 GiB after 15 minutes, and still grew.
/// With two arenas it no longer grows with each such read. What still grows under a steady fleet
/// is memory in use, to a bound: the database connections' buffers, at the size of the largest
/// statement each has sent. A presence batch is written in pieces of about 1 000 Agents, so that
/// bound no longer follows the Agents the instance holds; its size was not measured again.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
const MALLOC_ARENAS: libc::c_int = 2;

/// Caps glibc's malloc arenas at [`MALLOC_ARENAS`], unless the environment names a count in
/// `MALLOC_ARENA_MAX`, which glibc reads itself. Called first in `main`, before any other thread
/// starts, so that no thread holds an arena past the cap.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn cap_malloc_arenas() {
    if std::env::var_os("MALLOC_ARENA_MAX").is_some() {
        return;
    }
    // SAFETY: mallopt only sets a parameter of glibc's allocator; it is called before this
    // process starts a thread of its own.
    if unsafe { libc::mallopt(libc::M_ARENA_MAX, MALLOC_ARENAS) } != 1 {
        eprintln!("cannot cap the malloc arenas at {MALLOC_ARENAS}");
    }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
fn cap_malloc_arenas() {}

fn main() {
    cap_malloc_arenas();
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("the Server's runtime")
        .block_on(serve());
}

async fn serve() {
    // The log goes to stderr, so that stdout carries only what a command prints as its result.
    // On PostgreSQL each line names the instance id of the lease the instance holds (SRV-peer-is-host-or-certificate §1).
    let logged = fleet_server::instance::LoggedId::default();
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .event_format(fleet_server::instance::NamesInstance::new(
            tracing_subscriber::fmt::format(),
            logged.clone(),
        ))
        .init();

    // One TLS provider for the whole process (SEC-tls13-transports-bounded): ring, never a system library.
    hivevm_tls::install_ring_provider();

    // The clock a lease and a sweep measure on counts a suspend of the host
    // (SRV-peer-is-host-or-certificate §3),
    // handed to the package store and the lease.
    let elapsed = since_boot().unwrap_or_else(fleet_server::clock::Elapsed::monotonic);

    let Layered { config, origin, .. } = load_config(parse_args());
    // The planes this instance opens; the whole configuration was read and checked as for both
    // (SRV-peer-is-host-or-certificate §22 and §25).
    let opens = config.planes();
    info!("{}", opens.startup_line());

    // The TLS material first: a Server that cannot serve it does not start, and admission needs
    // to know which CA issued what (SEC-tls13-transports-bounded, SEC-admission-bootstrap-ca-optional).
    let ml_dsa_65 = hivevm_tls::ml_dsa::available();
    let planes = match config
        .tls
        .as_ref()
        .ok_or_else(|| "[tls] is required".to_string())
        .and_then(|tls| {
            fleet_server::listeners::tls::server_tls(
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
                .map_err(|e| fleet_server::trust::error::with_causes(&e))?;
            let operator = planes
                .operator
                .rustls_config(ml_dsa_65)
                .map_err(|e| fleet_server::trust::error::with_causes(&e))?;
            let enrolment = planes
                .enrolment
                .rustls_config(ml_dsa_65)
                .map_err(|e| fleet_server::trust::error::with_causes(&e))?;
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
    // On PostgreSQL the instance id is made as soon as the store is known, so that every line
    // from here on names it, and the first lease is taken under it (SRV-peer-is-host-or-certificate §1).
    let instance_id = if config.database.postgres().is_some() {
        match fleet_server::stores::postgres::new_instance_id() {
            Ok(id) => {
                logged.name(id.clone());
                Some(id)
            }
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
    } else {
        None
    };
    // The data directory is this process's alone until it ends, whatever still writes there while
    // it shuts down: the lock is never given back, and the operating system takes it
    // (SRV-one-server-per-data-dir §1).
    match fleet_server::lock_data_dir(&config) {
        Ok(lock) => std::mem::forget(lock),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
    // Where the records live (SRV-state-stores-contract-pair): the data directory, its layout created owner-only and
    // checked before any store opens (SRV-state-stores-contract-pair), and with PostgreSQL the database, its lock taken
    // and its schema applied. Its startup sweep marks what it deletes under the lease the instance
    // takes next, which another instance's sweep leaves (SRV-state-stores-contract-pair §14).
    let records = match fleet_server::Records::open(&config, instance_id.clone()) {
        Ok(records) => records,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    if let fleet_server::Records::Postgres(database) = &records {
        info!(database = %database.name(), "keeping the records in PostgreSQL");
    }
    let clock: Arc<dyn fleet_server::domain::time::Clock> =
        Arc::new(fleet_server::clock::SystemClock);
    // SEC-admission-bootstrap-ca-optional: closed until an operator opens it; the window and its queue survive a restart
    // (SRV-state-stores-contract-pair §8).
    let enrolment = match config.enrolment.as_ref().map(|section| {
        info!("hosts with a bootstrap certificate may enrol while an operator opens the window");
        fleet_server::trust::enrolment::Enrolment::open_on(clock.clone(), records.enrolment()).map(
            |enrolment| enrolment.with_max_pending_per_bootstrap(section.max_pending_per_bootstrap),
        )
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
        fleet_server::trust::enrolment_token::EnrolmentTokens::open_on(
            clock.clone(),
            Arc::new(fleet_server::trust::token_secrets::SystemSecrets),
            records.enrolment_tokens(),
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
        .map(fleet_server::fleet::ConnectionOffer::from_config);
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
        .map(fleet_server::trust::pkcs11::Token::open)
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
            fleet_server::trust::ca::ClientCa::for_server(section, tls, token.as_ref(), ml_dsa_65)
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
    // The bootstrap CA's key, when the Server issues bootstrap certificates (SEC-enrolment-bootstrap-or-token).
    let bootstrap = match config.enrolment.as_ref().map(|enrolment| {
        fleet_server::trust::ca::BootstrapCa::from_config_on(
            enrolment,
            config.client_ca.as_ref(),
            token.as_ref(),
        )
        .and_then(|signer| {
            if signer.is_some() {
                info!("issuing bootstrap certificates on an operator's request");
            }
            fleet_server::trust::bootstrap::BootstrapCertificates::on(
                signer.map(|ca| {
                    Box::new(ca) as Box<dyn fleet_server::trust::bootstrap::BootstrapSigner>
                }),
                &records,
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
    let watched =
        fleet_server::trust::pki::loaded_of(&config.certificate_files(), &config.ca_bundles());
    if let Some(notice) = uploaded_artifacts_notice(client_ca.is_some()) {
        // SRV-fleet-record-agents-hosts §16.
        info!("{notice}");
    }
    let telemetry_offer = config
        .telemetry_offer
        .as_ref()
        .map(fleet_server::fleet::TelemetryOffer::from_config)
        .unwrap_or_default();
    if config.telemetry_offer.is_some() {
        // CLT-client-measures.
        info!("offering the fleet somewhere to send its own telemetry");
    }
    // What the client CA signed and what is revoked (SEC-admission-bootstrap-ca-optional), kept beside the fleet's records.
    let revocations = match records.ledger().and_then(|store| {
        fleet_server::trust::revocation::Revocations::open(store, clock.clone(), planes.3.clone())
    }) {
        Ok(revocations) => Arc::new(revocations),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    // The floor of each Agent type (PKG-versions-high-water-mark-floor), checked against the same key as the package
    // signatures, and served to every member.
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
    let ml_dsa_verifier =
        || -> Option<Box<dyn fleet_server::domain::packages::SignatureVerifier>> {
            ml_dsa_key.clone().map(|key| {
                Box::new(fleet_server::config::MlDsa65Verifier::new(key))
                    as Box<dyn fleet_server::domain::packages::SignatureVerifier>
            })
        };
    let floors = match config.packages.verification_key().and_then(|key| {
        fleet_server::domain::floors::PackageFloors::open(records.floors()).map(|floors| {
            floors
                .with_verifier(key.map(|key| {
                    Box::new(fleet_server::config::Ed25519Verifier::new(key))
                        as Box<dyn fleet_server::domain::packages::SignatureVerifier>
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
            fleet_server::domain::packages::PackageStore::open_on(
                &records,
                config.data_dir(),
                &config.blobs,
                elapsed.clone(),
            )
            .map(|(store, staging)| {
                (
                    store
                        .with_verifier(key.map(|key| {
                            Box::new(fleet_server::config::Ed25519Verifier::new(key))
                                as Box<dyn fleet_server::domain::packages::SignatureVerifier>
                        }))
                        .with_ml_dsa_verifier(ml_dsa_verifier()),
                    staging,
                )
            })
        })
        .and_then(|(store, staging)| {
            if !store.is_empty() {
                // PKG-signed-packages-and-delivery.
                info!("offering software packages to the fleet");
            }
            fleet_server::fleet::PackageOffering::on(&records, store)
                .map(|offering| (offering, staging))
        });
    let (packages, staging) = match packages {
        Ok((offering, staging)) => (Some(offering), staging),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    // The audit record's export, where `[audit.export]` names a receiver: started before the
    // lease, whose first entry it carries too (SEC-audit-records-chained §15). Without the section
    // the Server opens no such connection.
    let export = match config.audit.export.as_ref().map(|export| {
        fleet_server::stores::audit_export::AuditExport::start(
            export,
            tokio::runtime::Handle::current(),
        )
    }) {
        None => None,
        Some(Ok(export)) => Some(Arc::new(export)),
        Some(Err(e)) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    // With PostgreSQL, a lease before anything is decided and before any listener opens
    // (SRV-peer-is-host-or-certificate §1–§3):
    // the audit chain is the lease's.
    let lease = match &records {
        fleet_server::Records::Postgres(database) => {
            // The audit files a Server on PostgreSQL kept before its record moved into the
            // database stay as the archive, which the first chain names (SEC-audit-records-chained §9).
            // Only while the database holds no chain: a later start never reads them.
            // With S3 too there is no data directory, and no archive to offer.
            let archive = match config.data_dir().map(|data_dir| {
                fleet_server::stores::postgres::archive_in(
                    database,
                    &data_dir.join(fleet_server::stores::fs::AUDIT),
                )
            }) {
                None => None,
                Some(Ok(archive)) => archive,
                Some(Err(e)) => {
                    eprintln!("{e}");
                    std::process::exit(1);
                }
            };
            // What every lease of this instance records, and where the lines its takes write go.
            let terms = fleet_server::stores::postgres::Terms {
                audit_key_label: config.audit.key_label.clone(),
                archive,
                export: export.as_ref().map(|export| export.sink()),
                planes: opens,
            };
            let made = instance_id.clone().map_or_else(
                fleet_server::stores::postgres::new_instance_id,
                Ok::<String, String>,
            );
            match made.and_then(|id| {
                fleet_server::instance::Lease::take_as(
                    database.clone(),
                    config.database.lease(),
                    &host_name(),
                    id,
                    elapsed.clone(),
                    terms,
                )
            }) {
                Ok(lease) => {
                    logged.follow(lease.held());
                    Some(lease)
                }
                Err(e) => {
                    eprintln!("{e}");
                    std::process::exit(1);
                }
            }
        }
        fleet_server::Records::Files(_) => None,
    };
    // On the bucket, this instance's uploads are staged under its lease, and whenever it takes over
    // a lapsed lease, the uploads that lease left go
    // (SRV-state-stores-contract-pair §16).
    if let (Some(staging), Some(lease)) = (staging, &lease) {
        staging.stage_under(lease.held());
        lease.on_each_takeover(move || staging.run());
    }
    // The audit record (SEC-audit-records-chained), opened before anything is decided: one chain in files, or on
    // PostgreSQL the chain of each lease
    // (SEC-audit-records-chained).
    let sink = export.as_ref().map(|export| export.sink());
    // With the audit key, the heads of every chain are signed about once a minute and at the
    // shutdown's close; without it the chains alone are the record, and the Server says so
    // (SEC-audit-records-chained §11 and §14).
    if audit_key.is_none() {
        tracing::warn!(
            "the heads of the audit record are not signed: [audit] key_label names no audit key \
             on a token, so the chains alone are the record"
        );
    }
    let signing = |source: Box<dyn fleet_server::domain::audit::CheckpointSource>| {
        audit_key.clone().map(|key| {
            fleet_server::stores::audit_log::Signing::new(
                Arc::new(key) as Arc<dyn fleet_server::trust::signing::CheckpointSigner>,
                source,
            )
        })
    };
    let started = match (&records, &lease) {
        (fleet_server::Records::Postgres(database), Some(lease)) => {
            fleet_server::stores::audit_log::AuditLog::start_signing(
                Box::new(fleet_server::stores::postgres::PgAuditStore::new(
                    database.clone(),
                    lease.held(),
                )),
                config.audit.limits(),
                clock.clone(),
                Some((lease.held(), Some(lease.proof()))),
                sink,
                signing(Box::new(fleet_server::stores::postgres::Checkpoints::new(
                    database.clone(),
                    lease.held(),
                ))),
            )
        }
        _ => config
            .data_dir()
            .ok_or_else(|| "the audit record in files needs data_dir".to_string())
            .and_then(|root| {
                let store = fleet_server::stores::fs::FsAuditStore::open(root)?;
                let tip = if audit_key.is_some() {
                    fleet_server::stores::fs::last_audit_checkpoint(
                        &root.join(fleet_server::stores::fs::AUDIT),
                    )?
                } else {
                    None
                };
                fleet_server::stores::audit_log::AuditLog::start_signing(
                    Box::new(store),
                    config.audit.limits(),
                    clock.clone(),
                    None,
                    sink,
                    signing(Box::new(fleet_server::stores::checkpoint::OneChain::new(
                        tip,
                    ))),
                )
            }),
    };
    let audit_log = match started {
        Ok(audit) => Arc::new(audit),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    let audit: Arc<dyn fleet_server::domain::audit::Audit> = audit_log.clone();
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
    // On PostgreSQL the record goes back `[audit] retain_days`: pruned at startup and once a day
    // after (SRV-state-stores-contract-pair §12).
    if let (fleet_server::Records::Postgres(database), Some(lease)) = (&records, &lease) {
        let (database, audit, held) = (database.clone(), audit_log.clone(), lease.held());
        fleet_server::stores::postgres::prune_daily(
            database,
            audit,
            held,
            config.audit.retain_days(),
        );
    }
    if let Some(enrolment) = &enrolment {
        enrolment.set_audit(audit.clone());
    }
    // Before a certificate the Server depends on ends, say so: at startup and once a day
    // (OPS-operator-program-fleetctl §21). Nothing stops; the hosts decide for themselves.
    fleet_server::trust::pki::warn_endings(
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
                fleet_server::trust::pki::warn_endings(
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
    let agent_rate = Arc::new(fleet_server::trust::agent_rate::AgentRate::new(
        config.agent_rate_limit.limits(),
        config.max_agents,
        clock.clone(),
    ));
    let state = match AppState::on(&records) {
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
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    // On files an approval writes its decision before its register entry: one a write between
    // the two left decided without its entry waits again (SRV-state-stores-contract-pair §9).
    let read_certificate = |pem: &str| {
        let der = hivevm_tls::certificates(pem.as_bytes())
            .map_err(|e| fleet_server::trust::error::with_causes(&e))?;
        fleet_server::trust::ca::facts(der.first().ok_or("no certificate in the PEM")?.as_ref())
    };
    match state.take_back_unregistered_approvals(&read_certificate) {
        Ok(0) => {}
        Ok(taken) => warn!(
            requests = taken,
            "approved enrolment requests whose certificate the register does not hold wait again"
        ),
        Err(e) => {
            eprintln!("cannot take back an approval whose certificate is not registered: {e}");
            std::process::exit(1);
        }
    }
    // Two planes, two listeners (SEC-tls13-transports-bounded): Agents reach the OpAMP endpoint and the package
    // downloads their offers point at; operators reach the REST API, its docs, and the UI. Each
    // plane's use cases and router are built only where the instance opens that plane
    // (SRV-peer-is-host-or-certificate §24).
    let (agent_tls, operator_tls, issuers, _, enrolment_tls) = planes;
    // The Agent plane's admission throttle, which the enrolment listener shares: a refused token
    // counts as a failed handshake of its address (SEC-enrolment-bootstrap-or-token §12).
    let agent_throttle = Arc::new(fleet_server::trust::throttle::Throttle::new(
        limits,
        clock.clone(),
    ));
    // The enrolment listener opens exactly where the Agent plane does
    // (SEC-enrolment-bootstrap-or-token §9).
    let enrolling = token_listen.filter(|_| opens.agent).map(|address| {
        info!("the enrolment listener admits a certificate request by enrolment token");
        (
            address,
            fleet_server::enrolment_app(
                state.clone(),
                fleet_server::agent_plane::agent_cases::Admission::new(false)
                    .with_enrolment(
                        fleet_server::listeners::tls::Issuers::default(),
                        enrolment.clone(),
                    )
                    .with_audit(Some(audit.clone()))
                    .with_throttle(agent_throttle.clone()),
            ),
        )
    });
    let agents = opens.agent.then(|| {
        // The certificate is the whole of admission (SEC-admission-bootstrap-ca-optional): the configuration was refused at load
        // without the client CA.
        info!("the OpAMP endpoint admits by client certificate");
        fleet_server::agent_app(
            state.clone(),
            fleet_server::agent_plane::agent_cases::Admission::new(true)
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
        .map(fleet_server::operator_plane::operator_cases::OperatorAuth::from_config)
        .transpose()
    {
        Ok(auth) => auth.map(|auth| {
            auth.with_audit(Some(audit.clone())).with_throttle(Arc::new(
                fleet_server::trust::throttle::Throttle::new(limits, clock.clone()),
            ))
        }),
        Err(e) => {
            eprintln!("{origin}: {e}");
            std::process::exit(1);
        }
    };
    // `[rest.auth]` is read and checked on every instance, the Operator plane open or not
    // (SRV-peer-is-host-or-certificate §25).
    let operators = opens.operator.then(|| {
        if operator_auth.is_some() {
            // SEC-admission-bootstrap-ca-optional. Both planes serve TLS, so the password never crosses a network in clear
            // (SEC-tls13-transports-bounded).
            info!("the REST API and the UI require authentication");
        }
        fleet_server::operator_app(state.clone(), operator_auth)
    });

    // The revocations, and every other change, of the other instances followed (SRV-peer-is-host-or-certificate §9–§11),
    // and the presence of the Agents this instance carries written in batches under its lease
    // (SRV-fleet-record-agents-hosts §4). Without the Agent plane the instance carries no Agent
    // and writes no presence (SRV-peer-is-host-or-certificate §24).
    let presence = match (&lease, &records) {
        (Some(lease), fleet_server::Records::Postgres(database)) => {
            state.serve_under(lease.held());
            let proof = lease.proof();
            state.answer_while(move || proof.holds());
            let presence = config
                .database
                .presence_interval()
                .filter(|_| opens.agent)
                .map(|interval| {
                    fleet_server::instance::write_presence(state.clone(), lease.held(), interval)
                });
            fleet_server::instance::follow(database, state.clone(), Some(lease.list_versions()));
            fleet_server::instance::retry_unmarks(state.clone(), config.database.lease().renew);
            presence
        }
        _ => None,
    };
    // A restart whose command was not sent and whose put-back failed is tried again until it
    // holds, on every store
    // (SRV-peer-is-host-or-certificate §8).
    fleet_server::instance::retry_restarts(state.clone());
    // The handlers are installed before any plane is bound and logged as served, so a stop
    // sent as soon as the log says so drains the planes rather than ending the process.
    let shutdown = shutdown_signal();
    // Every listener the instance opens is bound before any serves, and none other
    // (SEC-tls13-transports-bounded §20).
    let agent_listener = agents
        .as_ref()
        .map(|_| bind(config.listen, "the Agent plane"));
    let operator_listener = operators
        .as_ref()
        .map(|_| bind(config.rest.listen, "the Operator plane"));
    let enrolment_listener = enrolling
        .as_ref()
        .map(|(address, _)| bind(*address, "the enrolment listener"));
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
    let served = fleet_server::instance::serve(
        fleet_server::instance::Planes {
            agent: agents.zip(agent_listener).map(|(router, listener)| {
                fleet_server::instance::Plane {
                    router,
                    listener,
                    tls: agent_tls,
                    max_connections: config.max_connections,
                    max_new_connections_per_sec: Some(config.max_new_connections_per_sec),
                }
            }),
            operator: operators.zip(operator_listener).map(|(router, listener)| {
                fleet_server::instance::Plane {
                    router,
                    listener,
                    tls: operator_tls,
                    max_connections: config.rest.max_connections,
                    max_new_connections_per_sec: None,
                }
            }),
            enrolment: enrolling
                .zip(enrolment_listener)
                .map(|((_, router), listener)| fleet_server::instance::Plane {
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
        lease.as_ref().map(fleet_server::instance::Lease::held),
        lease.as_ref().map(fleet_server::instance::Lease::proof),
        shutdown,
    )
    .await;
    if let Err(e) = &served {
        error!("{e}");
    }
    // A new lease that found a schema a newer Server migrated stops the instance as a failed
    // start does, naming both versions
    // (SRV-peer-is-host-or-certificate §16).
    if let fleet_server::Records::Postgres(database) = &records {
        if let Some(refusal) = database.outdated() {
            eprintln!("{refusal}");
        }
    }
    // The graceful-shutdown flush (SRV-fleet-record-agents-hosts): every record's current timestamp and sequence
    // number, so the ordinary restart restores a fleet without gaps or false silence.
    state.flush_agents();
    // And the presence of every Agent, its sessions ended by the drain, before the lease goes
    // (SRV-peer-is-host-or-certificate §3):
    // once the periodic batches stopped, so none commits after it.
    if let Some(presence) = presence {
        presence.stop().await;
    }
    if let Some(holder) = lease
        .as_ref()
        .filter(|_| opens.agent)
        .and_then(|lease| lease.held().borrow().clone())
    {
        if let Err(e) = state.write_presence(&holder) {
            warn!(error = %e, "could not write the presence of the agents before the lease goes");
        }
    }
    // What is still queued for the audit record is written before the process, and the writer
    // thread with it, ends (SEC-audit-records-chained); on PostgreSQL the chain is closed then, and the lease
    // released only once it is, so that a chain left open is closed by the instance that takes
    // over the lapsed lease (SEC-audit-records-chained §7).
    // The export's count of what it dropped is written once more before the record closes, and
    // what the record holds then is given its five seconds to reach the receiver.
    if let Some(export) = &export {
        export.report_dropped(audit_log.as_ref());
    }
    let closed = audit_log.close(std::time::Duration::from_secs(5));
    // What is dropped after the last count, or still waiting when the five seconds run out,
    // reaches neither the receiver nor a count in the record, which is closed by now; it is logged.
    if let Some(export) = &export {
        let left = export.finish(std::time::Duration::from_secs(5));
        if left.dropped > 0 || left.waiting > 0 {
            error!(
                dropped = left.dropped,
                waiting = left.waiting,
                "audit entries did not reach the export's receiver before shutdown"
            );
        }
    }
    if let Some(lease) = lease {
        if closed {
            lease.release().await;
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

/// `CLOCK_BOOTTIME`, which counts the time the host was suspended, as the clock a lease and a sweep
/// measure on: on Linux, where the Server ships, once a first reading succeeds. A later reading
/// that fails reads as the end of time, so a lease measured on it lapses rather than holds.
#[cfg(target_os = "linux")]
fn since_boot() -> Option<fleet_server::clock::Elapsed> {
    fn read() -> Option<std::time::Duration> {
        let mut now = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: clock_gettime writes only the timespec this function owns.
        let read = unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut now) };
        (read == 0).then(|| {
            std::time::Duration::new(
                u64::try_from(now.tv_sec).unwrap_or(0),
                u32::try_from(now.tv_nsec).unwrap_or(0),
            )
        })
    }
    read()?;
    Some(fleet_server::clock::Elapsed::new(|| {
        read().unwrap_or(std::time::Duration::MAX)
    }))
}

/// Elsewhere the clock of `std::time::Instant`.
#[cfg(not(target_os = "linux"))]
fn since_boot() -> Option<fleet_server::clock::Elapsed> {
    None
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

/// The shutdown signal: `SIGTERM`, which a service manager sends on stop, or `SIGINT` from a
/// terminal. Either one drains both planes and saves the fleet before the process exits. Both
/// handlers are installed when this is called, not when the future is first polled, so a signal
/// that arrives while the Server is still starting is not left to its default of ending the process.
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

/// What a Server that signs no CSRs says once at startup (SRV-fleet-record-agents-hosts §16): its hosts hold the
/// certificates an operator provisioned, and only one that names its host is served an uploaded
/// artifact.
fn uploaded_artifacts_notice(signs_csrs: bool) -> Option<String> {
    (!signs_csrs).then(|| {
        format!(
            "without [client_ca], uploaded artifacts reach only hosts whose certificate names a \
             host ({}<id>)",
            fleet_server::trust::ca::HOST_URI_PREFIX
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On glibc the Server's process allocates from at most [`MALLOC_ARENAS`] arenas, however many
    /// of its threads allocate at once. Run in a process of its own, which caps its arenas as
    /// `main` does, since the test harness's threads have arenas of their own by then.
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    #[test]
    fn the_process_allocates_from_a_capped_number_of_arenas() {
        const CHILD: &str = "FLEET_TEST_MALLOC_ARENAS_CHILD";
        // The path libtest knows this test by, from the code, so a move cannot leave a filter
        // that matches no test.
        let _ = the_process_allocates_from_a_capped_number_of_arenas;
        let name = format!(
            "{}::{}",
            module_path!().split_once("::").map_or("", |(_, path)| path),
            stringify!(the_process_allocates_from_a_capped_number_of_arenas)
        );
        if std::env::var_os(CHILD).is_some() {
            cap_malloc_arenas();
            let start = Arc::new(std::sync::Barrier::new(16));
            let threads: Vec<_> = (0..16)
                .map(|_| {
                    let start = start.clone();
                    std::thread::spawn(move || {
                        start.wait();
                        for _ in 0..2_000 {
                            let held: Vec<Vec<u8>> =
                                (0..64).map(|i| vec![0; 64 + i * 64]).collect();
                            std::hint::black_box(held);
                        }
                    })
                })
                .collect();
            for thread in threads {
                thread.join().expect("an allocating thread");
            }
            println!("malloc arenas: {}", malloc_arenas());
            return;
        }
        let child = std::process::Command::new(std::env::current_exe().expect("the test binary"))
            .args(["--exact", &name, "--nocapture", "--test-threads=1"])
            .env(CHILD, "1")
            .env_remove("MALLOC_ARENA_MAX")
            .output()
            .expect("run the test in a process of its own");
        let out = String::from_utf8_lossy(&child.stdout);
        assert!(child.status.success(), "{out}");
        let arenas: libc::c_int = out
            .lines()
            .find_map(|line| line.split("malloc arenas: ").nth(1))
            .unwrap_or_else(|| panic!("the arenas counted: {out}"))
            .trim()
            .parse()
            .expect("a count");
        assert!(
            (1..=MALLOC_ARENAS).contains(&arenas),
            "{arenas} arenas, at most {MALLOC_ARENAS}"
        );
    }

    /// How many arenas glibc's malloc has, as `malloc_info` lists them.
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    fn malloc_arenas() -> libc::c_int {
        let dir = tempfile::tempdir().expect("a directory");
        let path = dir.path().join("malloc-info.xml");
        let name = std::ffi::CString::new(path.to_str().expect("a path")).expect("a C path");
        // SAFETY: a file this function opens, writes through malloc_info and closes.
        unsafe {
            let file = libc::fopen(name.as_ptr(), c"w".as_ptr());
            assert!(!file.is_null(), "open {}", path.display());
            assert_eq!(libc::malloc_info(0, file), 0, "malloc_info");
            libc::fclose(file);
        }
        let info = std::fs::read_to_string(&path).expect("read malloc_info");
        libc::c_int::try_from(info.matches("<heap nr=").count()).expect("a count")
    }

    /// On Linux the lease's clock is `CLOCK_BOOTTIME`: it reads, it moves on as time passes, and it
    /// counts at least as much as the monotonic clock, which a suspend would leave behind.
    /// Verifies: SRV-peer-is-host-or-certificate
    #[cfg(target_os = "linux")]
    #[test]
    fn the_leases_clock_is_the_one_that_counts_a_suspend() {
        let clock = since_boot().expect("CLOCK_BOOTTIME reads");
        let (first, started) = (clock.now(), std::time::Instant::now());
        std::thread::sleep(std::time::Duration::from_millis(20));
        let (passed, monotonic) = (clock.now() - first, started.elapsed());
        assert!(passed >= std::time::Duration::from_millis(20), "{passed:?}");
        assert!(
            passed + std::time::Duration::from_millis(5) >= monotonic,
            "{passed:?}"
        );
        let boottime = || {
            let mut now = libc::timespec {
                tv_sec: 0,
                tv_nsec: 0,
            };
            // SAFETY: clock_gettime writes only the timespec this closure owns.
            assert_eq!(
                unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut now) },
                0
            );
            std::time::Duration::new(
                u64::try_from(now.tv_sec).expect("seconds"),
                u32::try_from(now.tv_nsec).expect("nanoseconds"),
            )
        };
        let (before, read, after) = (boottime(), clock.now(), boottime());
        assert!(
            before <= read && read <= after,
            "the clock reads CLOCK_BOOTTIME: {read:?}, not between {before:?} and {after:?}"
        );
    }

    /// `hash-credential` makes an operator's Basic entry and nothing else: the Agent plane has no
    /// credential to hash.
    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn hash_credential_hashes_a_basic_password_alone() {
        let basic = hasher(Some("--basic")).expect("--basic is a scheme");
        let entry = basic("s3cret").expect("hash");
        fleet_server::operator_plane::credentials::check_basic(&entry)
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
