//! The `icinga2` plugin (CLT-icinga2-repacked-kind): Icinga 2 in the Agent role, delivered as a
//! package and run out of this Supervisor's own directory.
//!
//! Icinga 2 relocates only if it is *told* to, on every invocation, and the arguments that tell it
//! are not operator choices: the account it may run under is the one its programs run under, the
//! include directory follows the delivered tree, and the state directories follow the
//! Supervisor's `data` root. So the block states values — the parent, the node name — and this
//! plugin assembles the command line.
//!
//! Three properties are Icinga's own and are why this is a kind rather than a recipe:
//!
//! - **Nothing creates its directories.** Debian's packages leave that to a helper that needs the
//!   `nagios` user; a fleet-managed host has neither, so the kind names them and the core makes
//!   them.
//! - **The daemon runs a worker of its own**, so it leads its own process group and the core's
//!   stop signals the group — otherwise a killed umbrella leaves the worker holding the data
//!   directory and port 5665.
//! - **A failed reload is silent from the outside**: Icinga aborts it and keeps running the old
//!   configuration, so every apply is validated with `daemon -C` before it reaches the core —
//!   otherwise the fleet would be told `APPLIED` for a configuration that never took effect.
//!
//! Enrolment (CLT-icinga2-repacked-kind) is the instance's own sequence: the daemon stays
//! unstarted until the Icinga parent has signed this node's certificate, and an unreachable parent
//! is a wait with a reason and a timer rather than a crash loop.
//!
//! The kind acts only through the host (CLT-plugins-act-through-the-core §1): it reads and writes
//! files in its roots, runs `icinga2` from its `program` root — through the second service where a
//! process account is registered — and asks the host for its name, its account and the time.

use crate::supervisor::port::{
    parse_settings, written_as_semver, Call, Entry, EntryKind, Failure, FailureKind, Health, Host,
    Identity, Input, Instance, KindDefaults, KindTiming, Manifest, Plugin, Probe, Process,
    ReadVersion, Root, RootPath, Run, Signal, Spec, Value,
};

/// The block's plugin-specific keys, parsed strictly — a typo fails startup
/// (DEV-programs-run-on-tokio-axum §8).
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Icinga2Settings {
    /// This node's common name: its `NodeName`, the CN of its certificate, and its Endpoint name
    /// — Icinga requires the three to be the same string, and the master's ticket was minted for
    /// exactly it. Not derivable for that reason: nothing on this side can know what was typed on
    /// the other (CLT-icinga2-repacked-kind).
    node_name: Option<String>,
    /// The parent (master or satellite) this Agent enrols with and connects to, as `host` or
    /// `host:port` — the port defaults to Icinga's 5665. Absent means a standalone node: no
    /// enrolment, no certificate to fetch, only local checks.
    parent_host: Option<String>,
    /// The Configuration entry holding this host's enrolment ticket, as
    /// `${config_dir}/<entry>`: delivered with `role = "supplementary"` through a Deployment that
    /// claims this one Agent (CLT-icinga2-repacked-kind §11). Absent means the signing request
    /// waits for `icinga2 ca sign` on the parent.
    ticket_file: Option<String>,
    /// The Configuration entry holding the parent's certificate — **its own**, not the CA that
    /// signed it — as `${config_dir}/<entry>`. Pinned rather than trusted on sight. Not named at
    /// all falls back to `pki save-cert`, which is trust on first use and is said in the health; an
    /// entry named here that is not there is a wait, never that fallback.
    trusted_cert_file: Option<String>,
}

/// The keys this kind supplies itself (CLT-icinga2-repacked-kind), each with what answers it.
/// Refused by name rather than met with serde's "unknown field": a block that carries one expects
/// a Client that needs it, and the operator deleting the line deserves to be told where the value
/// went.
const RETIRED: &[(&str, &str)] = &[
    ("binary", "the kind installs and names its own program"),
    (
        "program_path",
        "the kind knows where its program sits in the tree it delivers",
    ),
    ("service_name", "the kind states the Agent type it presents"),
    ("include_dir", "the ITL is where the delivered tree puts it"),
    (
        "plugin_dir",
        "the check plugins are where the delivered tree puts them",
    ),
    (
        "data_dir",
        "state lives in this Supervisor's own data directory",
    ),
    ("log_dir", "as data_dir"),
    ("cache_dir", "as data_dir"),
    ("spool_dir", "as data_dir"),
    ("run_dir", "as data_dir"),
    (
        "log_level",
        "logging belongs in Icinga's own configuration, where `object FileLogger` carries a \
         `severity` the fleet can roll out",
    ),
    (
        "renew_before_days",
        "a certificate is renewed 30 days before it expires",
    ),
    ("parent_port", "write it into `parent_host` as `host:port`"),
    (
        "run_as_user",
        "the daemon runs under the account its programs run under — a Managed Process the fleet \
         installed has no business under another",
    ),
    ("run_as_group", "as run_as_user"),
    ("args", "the kind builds the daemon's arguments whole"),
    (
        "main_config",
        "the fleet marks its root Configuration with `role = \"main\"`, and where it marks none \
         the conventional name `icinga2-conf` stands in",
    ),
    (
        "env",
        "the kind sets what the delivered tree needs, LD_LIBRARY_PATH included",
    ),
];

/// The daemon's file name and its place inside the delivered tree (CLT-icinga2-repacked-kind), per
/// platform.
///
/// Windows carries the `.exe` and — the difference that is easy to miss — keeps the check plugins
/// beside the daemon in `sbin` rather than in `plugins/`, because a Windows program finds its DLLs
/// in its own directory first and the checks share that runtime (CLT-icinga2-repacked-kind).
#[cfg(windows)]
const PROGRAM: &str = "icinga2.exe";
#[cfg(not(windows))]
const PROGRAM: &str = "icinga2";
#[cfg(windows)]
const PROGRAM_PATH: &str = "sbin/icinga2.exe";
#[cfg(not(windows))]
const PROGRAM_PATH: &str = "sbin/icinga2";

/// Icinga's state directories, in the `data` root, in the order they are made: the core makes
/// each before every spawn (CLT-plugins-act-through-the-core §6), and the kind makes them before
/// its own subcommands, which run before the first spawn. Icinga creates none of them and fails
/// on the first write into one that is missing.
const DATA_DIR: &str = "lib";
const CERTS_DIR: &str = "lib/certs";
const LOG_DIR: &str = "log";
const CACHE_DIR: &str = "cache";
const SPOOL_DIR: &str = "spool";
const RUN_DIR: &str = "run";
const STATE_DIRS: &[&str] = &[DATA_DIR, CERTS_DIR, LOG_DIR, CACHE_DIR, SPOOL_DIR, RUN_DIR];

/// The pinned parent certificate, in the `data` root: `pki save-cert` writes it, and the daemon's
/// `pki request` reads it, so it lies where the program may write.
const PINNED_PARENT: &str = "trusted-parent.crt";

/// The kind's own records, in the `state` root, which the Client alone reads and writes: which
/// parent the pin is for, what was enrolled, and the configuration Icinga refused.
const PIN_SOURCE: &str = "trusted-parent.source";
const MARKER: &str = "icinga2-enrolment.toml";
const REFUSED: &str = "icinga2-refused.toml";

/// The role a delivered Configuration carries to say it is Icinga's root
/// (CLT-icinga2-repacked-kind), and the name that stands in where the fleet marked nothing — the
/// one `opamp-fleetctl package fetch` uploads.
const ROOT_ROLE: &str = "main";
const CONVENTIONAL_ROOT: &str = "icinga2-conf";

/// The console severity the daemon is started with (`-x`). Icinga's own default, and not a block
/// key: where verbosity is worth raising, `object FileLogger` in Icinga's own configuration is the
/// place, which the fleet rolls out (CLT-icinga2-repacked-kind).
const DEFAULT_LOG_LEVEL: &str = "information";

/// The port an Icinga master or satellite listens on for the cluster protocol.
const DEFAULT_PARENT_PORT: u16 = 5665;

/// How long before expiry a certificate is renewed. Icinga's own default validity is years, and
/// the daemon renews over its established connection; this is the start-time safety net for the
/// host that was switched off for longer than that (CLT-icinga2-repacked-kind).
const RENEW_BEFORE_SECS: u64 = 30 * 24 * 60 * 60;

/// The exit status the dynamic loader ends a program with that it could not load, as when the
/// tree's libraries are missing or need a newer glibc than the host's.
const LOADER_FAILED: i32 = 127;

/// What stands where a secret was: the enrolment ticket never reaches a log line, the health, or
/// the fleet view, which carry what a subcommand failed with.
const REDACTED: &str = "<redacted>";

/// How long one `icinga2` subcommand may take: enrolment talks to a parent over the network, and
/// `daemon -C` validates a whole configuration (CLT-plugins-act-through-the-core §4).
const SUBCOMMAND_BOUND_MS: u64 = 30_000;

/// The timer an enrolment that did not succeed retries on, and how long it waits: doubling from
/// one second to five minutes, as the Client's own reconnect does.
const ENROL_TIMER: u64 = 1;
const FIRST_RETRY_MS: u64 = 1_000;
const LAST_RETRY_MS: u64 = 300_000;

/// A file in `root`.
fn at(root: Root, path: &str) -> RootPath {
    RootPath {
        root,
        path: path.to_string(),
    }
}

fn text(arg: &str) -> Value {
    Value::Text(arg.to_string())
}

/// What the delivered tree needs in its environment to run at all: on Unix its own libraries, so
/// the bundled copies win over whatever the machine has. Windows needs none — a program there
/// finds its DLLs beside itself. One rule for every invocation: the daemon, the version probe and
/// each subcommand get it for the installed tree, the preflight for the staged one, as the core
/// resolves the `program` root (CLT-plugins-act-through-the-core §34).
fn tree_environment() -> Vec<(String, Value)> {
    if cfg!(windows) {
        return Vec::new();
    }
    vec![(
        "LD_LIBRARY_PATH".to_string(),
        Value::Rooted(at(Root::Program, "lib")),
    )]
}

/// Icinga's own version banner is `icinga2 … (version: r2.14.6-1)`: an `r`, and a packaging
/// revision the strict SemVer read rejects outright. Reported as `2.14.6`, which is the version an
/// operator compares and the one a package Set is named after
/// (PKG-versions-high-water-mark-floor §6).
fn parse_version(text: &str) -> Option<String> {
    fn numeric(part: Option<&str>) -> bool {
        part.is_some_and(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))
    }
    text.split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .find(|token| {
            let mut parts = token.split('.');
            let three = [parts.next(), parts.next(), parts.next()];
            three.iter().all(|part| numeric(*part)) && parts.next().is_none()
        })
        // Written by the rule the Package is named by, so the two agree
        // (PKG-versions-high-water-mark-floor §6).
        .and_then(written_as_semver)
}

/// The expiry `icinga2 pki verify` printed, as `Valid Until: Aug 13 16:20:17 2041 GMT`, in seconds
/// since the Unix epoch.
///
/// Read rather than assumed, because `pki verify` answers a *different* question than "is this
/// still valid": measured against a real Icinga master, it checks the signature and exits `0` for a
/// certificate whose validity has run out. So the renewal window is decided from this line, and a
/// missing or unreadable one means "cannot tell" — which is treated as due for renewal rather than
/// as fine.
fn valid_until(text: &str) -> Option<u64> {
    let line = text
        .lines()
        .find_map(|line| line.trim().strip_prefix("Valid Until:"))?;
    // OpenSSL pads a single-digit day with a second space; the trailing zone is always GMT.
    let words: Vec<&str> = line.split_whitespace().filter(|w| *w != "GMT").collect();
    let [month, day, clock, year] = words.as_slice() else {
        return None;
    };
    let month = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ]
    .iter()
    .position(|name| name == month)? as i64
        + 1;
    let day: i64 = day.parse().ok().filter(|d| (1..=31).contains(d))?;
    let year: i64 = year.parse().ok()?;
    let mut hms = clock.split(':').map(str::parse::<i64>);
    let (Some(Ok(h)), Some(Ok(m)), Some(Ok(sec)), None) =
        (hms.next(), hms.next(), hms.next(), hms.next())
    else {
        return None;
    };
    if h > 23 || m > 59 || sec > 60 {
        return None;
    }
    // Days from the civil date to the epoch (Howard Hinnant's algorithm, shifted to March).
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    u64::try_from(days * 86_400 + h * 3600 + m * 60 + sec).ok()
}

/// Splits a parent into host and port, the port defaulting to Icinga's 5665
/// (CLT-icinga2-repacked-kind).
///
/// One address is one value. A bare IPv6 address has colons of its own, so the split is taken from
/// the **last** one and only when what follows is a port — `::1` stays a host, `[::1]:5665` and
/// `master.example:5665` name a port.
fn parent_address(raw: &str) -> (String, u16) {
    // Bracketed, the one form that is unambiguous: `[::1]:5665`.
    if let Some(rest) = raw.strip_prefix('[') {
        if let Some((host, tail)) = rest.split_once(']') {
            let port = tail
                .strip_prefix(':')
                .and_then(|port| port.parse().ok())
                .unwrap_or(DEFAULT_PARENT_PORT);
            return (host.to_string(), port);
        }
    }
    // Unbracketed, exactly one colon separates a host from a port. More than one is an IPv6
    // address written bare — it carries no port, and reading its last group as one would send this
    // Agent to `::` on port 1.
    if raw.matches(':').count() == 1 {
        if let Some((host, port)) = raw.split_once(':') {
            if let (false, Ok(port)) = (host.is_empty(), port.parse::<u16>()) {
                return (host.to_string(), port);
            }
        }
    }
    (raw.to_string(), DEFAULT_PARENT_PORT)
}

/// Whether a host name may become `node_name`: a name with a dot in it, and nothing else. It names
/// this host's certificate and key files and is the CN the parent signs, so what the host answered
/// is held to the grammar of a DNS host name — labels of letters, digits and inner hyphens.
///
/// **Only a qualified name is taken.** Icinga wants the FQDN: its own `NodeName` defaults to
/// `hostname --fqdn`, and an operator following Icinga's instructions mints the ticket with
/// `pki ticket --cn <fqdn>`. A default that is the short name would fail enrolment rather than read
/// oddly, so without a dot the Supervisor's own name stands, and `node_name` says the rest.
fn is_qualified_host_name(name: &str) -> bool {
    let label = |label: &str| {
        (1..=63).contains(&label.len())
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            && !label.starts_with('-')
            && !label.ends_with('-')
    };
    name.len() <= 253 && name.contains('.') && name.split('.').all(label)
}

/// `node_name` names the certificate and key files of this host, so it is one plain file-name
/// component and nothing that could climb out of the certificate directory
/// (CLT-supervisor-set-and-log-level §7).
fn check_node_name(name: &str, node_name: Option<&str>) -> Result<(), String> {
    let Some(node_name) = node_name else {
        return Ok(());
    };
    let plain = !node_name.is_empty()
        && !node_name.contains(['/', '\\', ':'])
        && node_name != "."
        && node_name != ".."
        && node_name.trim() == node_name;
    if plain {
        Ok(())
    } else {
        Err(format!(
            "supervisor {name:?}: node_name {node_name:?} must be a plain name — it names this \
             host's certificate and key files"
        ))
    }
}

/// The Configuration entry a `ticket_file` or `trusted_cert_file` names: `${config_dir}/<entry>`,
/// one plain name. The kind reads only in its roots (CLT-plugins-act-through-the-core §3), so a
/// file elsewhere on the host is refused at the check, naming the form.
fn entry_of(name: &str, key: &str, value: &str) -> Result<String, String> {
    value
        .strip_prefix("${config_dir}/")
        .filter(|entry| {
            !entry.is_empty() && !entry.contains(['/', '\\']) && *entry != "." && *entry != ".."
        })
        .map(str::to_string)
        .ok_or_else(|| {
            format!(
                "supervisor {name:?}: {key} must be ${{config_dir}}/<file>, a Configuration entry \
                 in its own configuration directory"
            )
        })
}

/// Windows hosts are not served by this kind until a repacked tree has been run on one
/// (CLT-icinga2-repacked-kind §23): whether it runs without the MSI's product registration is
/// unproven, and the kind has no other form to fall back on. Its block still checks, so a
/// Supervisor set naming it is refused where it would run, naming why, rather than started on a
/// guess.
fn refuse_an_unproven_platform(name: &str) -> Result<(), String> {
    if cfg!(windows) {
        return Err(format!(
            "Supervisor {name:?}: the icinga2 kind does not run on Windows yet — whether the \
             repacked tree runs without the MSI's product registration has not been proven"
        ));
    }
    Ok(())
}

/// The strict parse of a block, with what it names checked: the node name, and the two entries.
fn parsed(name: &str, settings: toml::Table) -> Result<Icinga2Settings, String> {
    let settings = parse_settings::<Icinga2Settings>(name, "icinga2", RETIRED, settings)?;
    check_node_name(name, settings.node_name.as_deref())?;
    for (key, value) in [
        ("ticket_file", &settings.ticket_file),
        ("trusted_cert_file", &settings.trusted_cert_file),
    ] {
        if let Some(value) = value {
            entry_of(name, key, value)?;
        }
    }
    Ok(settings)
}

/// The `icinga2` kind.
#[derive(Default)]
pub struct Icinga2;

impl Plugin for Icinga2 {
    /// What the tree `opamp-fleetctl package fetch --agent icinga2` packs decides, per platform
    /// (CLT-icinga2-repacked-kind): the daemon's file name, where it sits inside that tree, and the
    /// Agent type every Icinga Configuration is aimed at. None of the three is a decision a host
    /// makes.
    fn manifest(&self) -> Manifest {
        Manifest {
            defaults: KindDefaults {
                program: Some(PROGRAM),
                program_path: Some(PROGRAM_PATH),
                // A tree, so no single-file member to name.
                member: None,
                // The repack dereferences every link of the tree, and none leads out.
                tree_links: &[],
                service_name: Some("icinga2"),
                // Icinga's own shutdown is slow — it drains its checks and closes its cluster
                // connections — so 60 seconds is a property of Icinga, not of a host, and the
                // fleet's 10 would kill it mid-drain. The apply grace is raised for the same
                // reason: a daemon that takes this long to stop takes a while to be trustworthy
                // after a start.
                timing: Some(KindTiming {
                    stop_timeout: Some(std::time::Duration::from_secs(60)),
                    apply_grace: Some(std::time::Duration::from_secs(30)),
                    retain_previous: None,
                }),
                // Nothing connects to an Icinga Supervisor's Endpoint: the daemon speaks Icinga's
                // cluster protocol to its parent, not OpAMP to us.
                endpoint_port: false,
            },
            // Icinga re-reads its configuration on SIGHUP and keeps the umbrella's pid, so the
            // core reloads it; where the platform has no signal it restarts it
            // (CLT-plugins-act-through-the-core §7).
            reload_signal: Some(Signal::Hangup),
            // Its worker must not survive the stop (CLT-plugins-act-through-the-core §32).
            own_process_group: true,
            // The daemon never connects to the Supervisor Endpoint, so the token would only sit in
            // the environment of every check plugin it runs (CLT-modes-and-gateway-bounds §39).
            endpoint_token: false,
            data_dirs: STATE_DIRS,
            ..Manifest::of("icinga2", "binary")
        }
    }

    fn check(&self, name: &str, settings: toml::Table) -> Result<(), String> {
        refuse_an_unproven_platform(name)?;
        parsed(name, settings).map(|_| ())
    }

    /// A delivered block pins the parent it names, and keeps the operator's ticket only while it
    /// goes to the operator's parent (CLT-supervisor-set-and-log-level §7): otherwise the
    /// Server could send the ticket to a parent of its own choosing.
    fn check_delivered(
        &self,
        settings: &toml::Table,
        running: Option<&toml::Table>,
    ) -> Result<(), String> {
        // The block the operator wrote, delivered back unchanged, brings nothing new.
        if running == Some(settings) {
            return Ok(());
        }
        // A ticket the operator named is kept only while it goes to the parent the operator named,
        // under the node name the operator chose, and pinned by the certificate the operator
        // chose: every setting that says where the content goes stays as it is. A pin the Server
        // swapped would hand the operator's ticket to whoever presents that certificate under the
        // parent's name.
        let same_parent = ["parent_host", "node_name", "trusted_cert_file"]
            .iter()
            .all(|key| running.map(|running| running.get(*key)) == Some(settings.get(*key)));
        // The Server names a file only in this Supervisor's own configuration directory, as the
        // check of every block does; a delivered block is refused here before that check runs.
        for key in ["ticket_file", "trusted_cert_file"] {
            if let Some(value) = settings.get(key) {
                let value = value.as_str().unwrap_or_default();
                entry_of("delivered", key, value).map_err(|_| {
                    format!("a delivered block's {key} must be ${{config_dir}}/<file>")
                })?;
            }
        }
        if let Some(ticket) = settings.get("ticket_file") {
            let operators = running.and_then(|running| running.get("ticket_file")) == Some(ticket);
            if operators && !same_parent {
                return Err(
                    "a delivered block keeps the operator's ticket_file only for the operator's \
                     parent_host, node_name and trusted_cert_file"
                        .to_string(),
                );
            }
        }
        if settings.contains_key("parent_host") && !settings.contains_key("trusted_cert_file") {
            return Err(
                "a delivered block must name trusted_cert_file: a parent the Server names is not \
                 trusted on first use"
                    .to_string(),
            );
        }
        Ok(())
    }

    fn instantiate(&self, name: &str, settings: toml::Table) -> Result<Box<dyn Instance>, String> {
        refuse_an_unproven_platform(name)?;
        let settings = parsed(name, settings)?;
        let entry = |key: &str, value: &Option<String>| {
            value
                .as_deref()
                .map(|value| entry_of(name, key, value))
                .transpose()
        };
        Ok(Box::new(Icinga2Instance {
            name: name.to_string(),
            node_name: settings.node_name.clone(),
            parent: settings.parent_host.as_deref().map(parent_address),
            ticket_entry: entry("ticket_file", &settings.ticket_file)?,
            trusted_cert_entry: entry("trusted_cert_file", &settings.trusted_cert_file)?,
            facts_asked: false,
            entries: Vec::new(),
            now: 0,
            started: false,
            retry_ms: FIRST_RETRY_MS,
        }))
    }
}

/// What the enrolment marker records — a hint, never the authority: the certificate on disk is the
/// state (CLT-icinga2-repacked-kind).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
struct Enrolment {
    common_name: String,
    parent_host: String,
    parent_port: u16,
    enrolled_at_unix: u64,
}

/// What the refusal record holds: the configuration Icinga refused, by its entries' names and
/// digests, and why.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct Refusal {
    entries: String,
    reason: String,
}

/// Why an `icinga2` subcommand gave no answer. The two are answered differently, so they are told
/// apart by kind (docs/CONVENTIONS.md): Icinga's refusal is a verdict on what it was asked, and a
/// program that did not run says nothing about it.
#[derive(Debug)]
enum SubcommandError {
    /// It ran and refused: it exited with a status of its own. A certificate that does not verify,
    /// a configuration that does not validate.
    Refused(String),
    /// It did not run to an answer: it could not be started, the loader could not load it, a
    /// signal ended it, or it outlived the core's bound. A wait, never a verdict.
    Unrun(String),
}

impl std::fmt::Display for SubcommandError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (Self::Refused(message) | Self::Unrun(message)) = self;
        f.write_str(message)
    }
}

impl From<SubcommandError> for String {
    fn from(error: SubcommandError) -> Self {
        error.to_string()
    }
}

/// The values on a command line that are secrets: what follows `--ticket`.
fn secrets(args: &[String]) -> impl Iterator<Item = &str> {
    args.windows(2)
        .filter(|pair| pair[0] == "--ticket" && !pair[1].is_empty())
        .map(|pair| pair[1].as_str())
}

/// A subcommand's arguments as a message may show them, the ticket replaced.
fn shown(args: &[String]) -> String {
    let mut shown: Vec<&str> = Vec::with_capacity(args.len());
    for (i, arg) in args.iter().enumerate() {
        let secret = i > 0 && args[i - 1] == "--ticket";
        shown.push(if secret { REDACTED } else { arg });
    }
    shown.join(" ")
}

/// A subcommand's argument: plain text, or a file in a root.
enum Arg {
    Text(String),
    File(RootPath),
    Prefixed(String, RootPath),
    Identity(String, Identity),
}

impl Arg {
    fn text(text: &str) -> Self {
        Arg::Text(text.to_string())
    }
    fn file(root: Root, path: &str) -> Self {
        Arg::File(at(root, path))
    }
    /// How a message shows it: the text, or the file by its root and path, which names no host
    /// path.
    fn shown(&self) -> String {
        match self {
            Arg::Text(text) => text.clone(),
            Arg::File(file) => shown_file(file),
            Arg::Prefixed(prefix, file) => format!("{prefix}{}", shown_file(file)),
            Arg::Identity(prefix, Identity::Account) => format!("{prefix}<account>"),
            Arg::Identity(prefix, Identity::Group) => format!("{prefix}<group>"),
        }
    }
    fn value(self) -> Value {
        match self {
            Arg::Text(text) => Value::Text(text),
            Arg::File(file) => Value::Rooted(file),
            Arg::Prefixed(prefix, file) => Value::Prefixed { prefix, file },
            Arg::Identity(prefix, of) => Value::Identity { prefix, of },
        }
    }
}

/// A file as a message shows it, by its root and its path in it, which names no host path.
fn shown_file(file: &RootPath) -> String {
    let root = match file.root {
        Root::Config => "config",
        Root::Program => "program",
        Root::Data => "data",
        Root::State => "state",
    };
    format!("{root}/{}", file.path)
}

/// Whether the regular file `file` is there, by the listing of its directory: never by reading
/// it, since a key the agent's account wrote is not the Client's to read, and need not be readable
/// by it where a process account is registered.
async fn exists(host: &dyn Host, file: RootPath) -> Result<bool, String> {
    let (dir, name) = match file.path.rsplit_once('/') {
        Some((dir, name)) => (dir.to_string(), name.to_string()),
        None => (String::new(), file.path.clone()),
    };
    match host.list(at(file.root, &dir)).await {
        Ok(entries) => Ok(entries
            .iter()
            .any(|(entry, kind)| *entry == name && *kind == EntryKind::Regular)),
        Err(e) if e.kind == FailureKind::NotFound => Ok(false),
        Err(e) => Err(e.reason),
    }
}

/// Removes `file`, where it is there.
async fn remove(host: &dyn Host, file: RootPath) -> Result<(), String> {
    match host.remove(file).await {
        Ok(()) => Ok(()),
        Err(e) if e.kind == FailureKind::NotFound => Ok(()),
        Err(e) => Err(e.reason),
    }
}

/// A file read as text, or `None` where it is not there.
async fn read_text(host: &dyn Host, file: RootPath) -> Result<Option<String>, String> {
    match host.read(file).await {
        Ok(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
        Err(e) if e.kind == FailureKind::NotFound => Ok(None),
        Err(e) => Err(e.reason),
    }
}

/// Makes Icinga's state directories, for a subcommand that runs before the core's first spawn.
async fn make_state_dirs(host: &dyn Host) -> Result<(), String> {
    for dir in STATE_DIRS {
        host.create_dir(at(Root::Data, dir))
            .await
            .map_err(|e| e.reason)?;
    }
    Ok(())
}

fn unhealthy(status: impl Into<String>, last_error: impl Into<String>) -> Health {
    Health {
        healthy: false,
        status: status.into(),
        last_error: last_error.into(),
    }
}

/// One Icinga 2 Supervisor.
struct Icinga2Instance {
    /// The Supervisor's own name, the node name's last resort.
    name: String,
    /// The operator's node name; resolved against the host's name at the first start.
    node_name: Option<String>,
    parent: Option<(String, u16)>,
    /// The Configuration entry the ticket lies in. Absent means on-demand signing: the request
    /// waits in the parent's queue.
    ticket_entry: Option<String>,
    /// The Configuration entry the parent certificate to pin lies in. Copied out of `config/` at
    /// enrolment, because the next apply empties that directory.
    trusted_cert_entry: Option<String>,
    /// Whether the host answered its facts; asked at a start until it has.
    facts_asked: bool,
    /// The configuration entries written, as the last input handed them.
    entries: Vec<Entry>,
    /// The time the last start or timer carried (CLT-plugins-act-through-the-core §1).
    now: u64,
    /// Whether the daemon was started: a retry that changes nothing starts it no second time.
    started: bool,
    /// How long the next enrolment retry waits.
    retry_ms: u64,
}

impl Instance for Icinga2Instance {
    fn process(&self) -> Process {
        let read: ReadVersion = Box::new(parse_version);
        Process {
            // `--version`, with the tree's own libraries: for the staged tree this is the proof a
            // package runs before it is installed (CLT-icinga2-repacked-kind §15) — a tree built
            // against a newer glibc than the host's is refused with the dynamic linker's message
            // before the running daemon is stopped. The daemon starts where it inherits, so the
            // probe does too.
            probe: Some(Probe {
                args: vec![text("--version")],
                env: tree_environment(),
                working_dir: None,
            }),
            read_version: Some(read),
        }
    }

    /// The daemon's specification on the root the entries name, gates aside: what the handler
    /// starts once the gates are open.
    fn spec(&self, entries: &[Entry]) -> Option<Spec> {
        let root = root_config(entries).ok()?;
        Some(Spec {
            args: self.daemon_args(&root, true),
            env: tree_environment(),
            working_dir: None,
        })
    }

    fn handle<'a>(&'a mut self, input: Input, host: &'a dyn Host) -> Call<'a, ()> {
        Box::pin(async move {
            match input {
                Input::Start {
                    entries,
                    now_unix_secs,
                } => {
                    self.entries = entries;
                    self.now = now_unix_secs;
                    self.ask_facts(host).await;
                    self.enrol_and_run(host).await
                }
                Input::Timer { id, now_unix_secs } if id == ENROL_TIMER => {
                    self.now = now_unix_secs;
                    self.enrol_and_run(host).await
                }
                Input::Timer { .. } => Ok(()),
                Input::ApplyConfig { hash, entries } => {
                    self.entries = entries;
                    self.apply(host, hash).await
                }
                Input::Restart => match self.ready(host).await {
                    Ok(_) => host.restart().await,
                    Err(reason) => {
                        host.report_health(unhealthy("awaiting configuration", reason.clone()))
                            .await?;
                        Err(Failure::from(reason))
                    }
                },
                Input::ApplyPackage { hash, .. } => {
                    host.install(hash).await?;
                    // The install starts the new tree on the specification in force, which a shut
                    // gate holds; the health says why (CLT-icinga2-repacked-kind §8).
                    if let Err(reason) = self.ready(host).await {
                        host.report_health(unhealthy("awaiting configuration", reason))
                            .await?;
                    }
                    Ok(())
                }
                Input::Uninstall => host.uninstall().await,
            }
        })
    }
}

/// Icinga's root configuration: the delivered entry the fleet marked, or the conventional name if
/// it marked none.
///
/// **The mark is a role, and a role is the kind's to define.** The Baseline says so of
/// `AgentConfigFile.role`: *"The values and their semantics are Agent type-specific."* So `main`
/// means *this* to `icinga2` and nothing to anyone else. SRV-configurations-compose-one-map §5
/// keeps its own two values for kinds that define nothing further.
///
/// Resolved on every input that carries entries: which entry is the root is the fleet's answer,
/// and a rollout may change it while this Supervisor runs. The fallback is the name
/// `opamp-fleetctl package fetch` uploads, so a rollout written before this Client keeps working.
///
/// # Errors
/// Returns the reason not to start: nothing delivered yet, or two entries claiming to be the
/// root, naming them.
fn root_config(entries: &[Entry]) -> Result<String, String> {
    let marked: Vec<&str> = entries
        .iter()
        .filter(|entry| entry.role.as_deref() == Some(ROOT_ROLE))
        .map(|entry| entry.name.as_str())
        .collect();
    match marked.as_slice() {
        [one] => Ok((*one).to_string()),
        [] if entries.iter().any(|entry| entry.name == CONVENTIONAL_ROOT) => {
            Ok(CONVENTIONAL_ROOT.to_string())
        }
        [] => Err(format!(
            "awaiting Icinga's root configuration: no entry carries `role = \"{ROOT_ROLE}\"` and \
             none is named {CONVENTIONAL_ROOT}"
        )),
        _ => Err(format!(
            "two delivered Configurations claim to be Icinga's root: {} carry `role = \
             \"{ROOT_ROLE}\"`, and the daemon reads one",
            marked.join(" and ")
        )),
    }
}

/// The delivered configuration as the refusal record recognises it: every entry's name and digest,
/// in order of name. A delivery that changed anything in it ends the refusal.
fn entries_digest(entries: &[Entry]) -> String {
    let mut lines: Vec<String> = entries
        .iter()
        .map(|entry| {
            let hex: String = entry.digest.iter().map(|b| format!("{b:02x}")).collect();
            format!("{} {hex}", entry.name)
        })
        .collect();
    lines.sort();
    lines.join("\n")
}

impl Icinga2Instance {
    /// The node name: the operator's, else this host's fully qualified name, else the
    /// Supervisor's own — which the instance-name grammar cannot spell as an FQDN, so it is the
    /// last resort rather than the default (CLT-icinga2-repacked-kind).
    fn node(&self) -> &str {
        self.node_name.as_deref().unwrap_or(&self.name)
    }

    /// Asks the host for its name, until it has answered once. A host that cannot answer yet is
    /// asked again at the next start, so the node name is never settled on a fallback the host
    /// would not have chosen.
    async fn ask_facts(&mut self, host: &dyn Host) {
        if self.facts_asked {
            return;
        }
        let Ok(facts) = host.facts().await else {
            return;
        };
        self.facts_asked = true;
        if self.node_name.is_none() {
            self.node_name = facts.host_name.filter(|name| is_qualified_host_name(name));
        }
    }

    /// The daemon's argument vector, with the account it drops to or without it. Foreground — no
    /// `-d`, no `--close-stdio` — because the core supervises what it started and the Client's
    /// logging carries the output.
    fn daemon_args(&self, root: &str, account: bool) -> Vec<Value> {
        let mut args = vec![
            text("daemon"),
            text("-c"),
            Value::Rooted(at(Root::Config, root)),
        ];
        let mut define = |value: Value| {
            args.push(text("-D"));
            args.push(value);
        };
        // The account its programs run under, and its group, which the core writes in
        // (CLT-plugins-act-through-the-core §2). Windows Icinga drops no privileges.
        if account && cfg!(unix) {
            for (key, of) in [
                ("RunAsUser=", Identity::Account),
                ("RunAsGroup=", Identity::Group),
            ] {
                define(Value::Identity {
                    prefix: key.to_string(),
                    of,
                });
            }
        }
        define(text(&format!("NodeName={}", self.node())));
        // Inside the tree this kind delivers (CLT-icinga2-repacked-kind): the ITL the root
        // configuration `include`s, and the check plugins. On Windows the checks stay beside the
        // daemon in `sbin`.
        let plugins = if cfg!(windows) { "sbin" } else { "plugins" };
        for (key, root, path) in [
            ("IncludeConfDir", Root::Program, "share/icinga2/include"),
            ("PluginDir", Root::Program, plugins),
            ("DataDir", Root::Data, DATA_DIR),
            ("LogDir", Root::Data, LOG_DIR),
            ("CacheDir", Root::Data, CACHE_DIR),
            ("SpoolDir", Root::Data, SPOOL_DIR),
            ("InitRunDir", Root::Data, RUN_DIR),
        ] {
            define(Value::Prefixed {
                prefix: format!("{key}="),
                file: at(root, path),
            });
        }
        args.push(text("-x"));
        args.push(text(DEFAULT_LOG_LEVEL));
        args
    }

    /// The certificate this node runs with, its key, and the CA that signed it, in the `data`
    /// root's `lib/certs` — where the `ApiListener` looks for `<NodeName>.crt` without being told
    /// (CLT-icinga2-repacked-kind).
    fn certificate(&self) -> String {
        format!("{CERTS_DIR}/{}.crt", self.node())
    }
    fn key(&self) -> String {
        format!("{CERTS_DIR}/{}.key", self.node())
    }
    fn ca() -> String {
        format!("{CERTS_DIR}/ca.crt")
    }

    /// Runs one `icinga2` subcommand from the `program` root, with the environment and the account
    /// every invocation needs.
    ///
    /// `-D RunAsUser`/`-D RunAsGroup` are not a daemon concern: **every** subcommand drops
    /// privileges to the compiled-in account first and refuses when it cannot, so `pki` needs them
    /// exactly as the daemon does (CLT-icinga2-repacked-kind).
    async fn run(&self, host: &dyn Host, args: Vec<Arg>) -> Result<String, SubcommandError> {
        let shown_args: Vec<String> = args.iter().map(Arg::shown).collect();
        let mut values: Vec<Value> = args.into_iter().map(Arg::value).collect();
        if cfg!(unix) {
            for (key, of) in [
                ("RunAsUser=", Identity::Account),
                ("RunAsGroup=", Identity::Group),
            ] {
                values.push(text("-D"));
                values.push(Value::Identity {
                    prefix: key.to_string(),
                    of,
                });
            }
        }
        let shown = shown(&shown_args);
        let ran = host
            .run(Run {
                program: PROGRAM_PATH.to_string(),
                args: values,
                env: tree_environment(),
                working_dir: None,
                bound_ms: Some(SUBCOMMAND_BOUND_MS),
            })
            .await
            .map_err(|e| SubcommandError::Unrun(format!("cannot run icinga2 {shown}: {e}")))?;
        let output = format!(
            "{}{}",
            String::from_utf8_lossy(&ran.stdout),
            String::from_utf8_lossy(&ran.stderr)
        );
        if ran.status == Some(0) {
            return Ok(output);
        }
        // The last line Icinga printed says more than the exit status: "Cannot connect to host",
        // "Ticket is invalid", "Certificate has expired". That is what the fleet view should carry.
        let reason = output
            .lines()
            .rev()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("no output")
            .trim()
            .to_string();
        let reason =
            secrets(&shown_args).fold(reason, |text, secret| text.replace(secret, REDACTED));
        let message = format!("icinga2 {shown} failed: {reason}");
        // Killed by a signal, or the dynamic loader's own exit status: the program never got to
        // answer, so nothing it was asked was refused.
        Err(match ran.status {
            Some(code) if code != LOADER_FAILED => SubcommandError::Refused(message),
            _ => SubcommandError::Unrun(message),
        })
    }

    /// The enrolment this block asks for — this node with its parent — or `None` for a standalone
    /// node, which enrols with nobody.
    fn wanted_enrolment(&self) -> Option<Enrolment> {
        let (host, port) = self.parent.clone()?;
        Some(Enrolment {
            common_name: self.node().to_string(),
            parent_host: host,
            parent_port: port,
            enrolled_at_unix: 0,
        })
    }

    /// Whether the marker says this is the enrolment we want — same node, same parent. It answers
    /// *"has anything changed?"*, never *"is there a certificate?"*, which is what the file on disk
    /// answers (CLT-icinga2-repacked-kind).
    async fn enrolled_for(&self, host: &dyn Host, want: &Enrolment) -> Result<bool, String> {
        let Some(text) = read_text(host, at(Root::State, MARKER)).await? else {
            return Ok(false);
        };
        Ok(toml::from_str::<Enrolment>(&text).is_ok_and(|have| {
            have.common_name == want.common_name
                && have.parent_host == want.parent_host
                && have.parent_port == want.parent_port
        }))
    }

    /// Why the daemon is not started yet once its root configuration is there, or `None` when it
    /// may run: with a parent configured (the Agent role), the certificate has to have been issued
    /// for this node by this parent. A certificate the marker records for another node or parent
    /// keeps the gate shut too: the daemon would start on the old parent's certificate while the
    /// enrolment replaces its key and certificate underneath it (CLT-icinga2-repacked-kind §8).
    async fn blocked_by(&self, host: &dyn Host) -> Result<Option<String>, String> {
        let Some(want) = self.wanted_enrolment() else {
            return Ok(None);
        };
        let enrolled = exists(host, at(Root::Data, &self.certificate())).await?
            && exists(host, at(Root::Data, &Self::ca())).await?
            && self.enrolled_for(host, &want).await?;
        Ok((!enrolled).then(|| {
            format!(
                "awaiting the certificate for {} from the Icinga parent",
                self.node()
            )
        }))
    }

    /// Why the configuration written is not started: it is the one Icinga refused.
    async fn refusal(&self, host: &dyn Host) -> Result<Option<String>, String> {
        let Some(text) = read_text(host, at(Root::State, REFUSED)).await? else {
            return Ok(None);
        };
        let Ok(record) = toml::from_str::<Refusal>(&text) else {
            return Ok(None);
        };
        Ok((record.entries == entries_digest(&self.entries)).then(|| {
            format!(
                "the delivered configuration is the one Icinga refused: {}",
                record.reason
            )
        }))
    }

    /// The root to start the daemon with, or why it is not started: the root configuration has
    /// not arrived or is ambiguous, it is the one Icinga refused, or the certificate is missing.
    async fn ready(&self, host: &dyn Host) -> Result<String, String> {
        let root = root_config(&self.entries)?;
        if let Some(reason) = self.refusal(host).await? {
            return Err(reason);
        }
        match self.blocked_by(host).await? {
            Some(reason) => Err(reason),
            None => Ok(root),
        }
    }

    /// Enrols where the block asks for it, and starts the daemon once its gates are open.
    ///
    /// An unreachable parent is a *wait*, not a failure: the health says what is missing, and the
    /// attempt retries on a timer that backs off. A first enrolment starts no daemon meanwhile —
    /// a crash loop would say nothing about why — while a daemon on the certificate in force keeps
    /// running (CLT-icinga2-repacked-kind §14).
    async fn enrol_and_run(&mut self, host: &dyn Host) -> Result<(), Failure> {
        let enrolled = match self.ensure_enrolled(host).await {
            Ok(enrolled) => {
                self.retry_ms = FIRST_RETRY_MS;
                enrolled
            }
            Err(error) => {
                host.report_health(self.enrolment_health(host, error).await)
                    .await?;
                host.set_timer(ENROL_TIMER, self.retry_ms).await?;
                self.retry_ms = (self.retry_ms * 2).min(LAST_RETRY_MS);
                false
            }
        };
        // A daemon already running on the certificate in force is left alone: only a certificate
        // the parent just signed, or a daemon not started yet, is a reason to start it.
        if self.started && !enrolled {
            return Ok(());
        }
        match self.ready(host).await {
            Ok(root) => {
                let spec = Spec {
                    args: self.daemon_args(&root, true),
                    env: tree_environment(),
                    working_dir: None,
                };
                host.start(spec).await?;
                self.started = true;
                Ok(())
            }
            Err(reason) => {
                // Nothing a later spawn may start meanwhile.
                host.set_spec(None).await?;
                if self
                    .blocked_by(host)
                    .await
                    .map_err(Failure::from)?
                    .is_some()
                    && !enrolled
                {
                    // The enrolment's own health says what is awaited.
                    return Ok(());
                }
                host.report_health(unhealthy("awaiting configuration", reason))
                    .await
            }
        }
    }

    /// What the health says while an enrolment attempt failed with `error`
    /// (CLT-icinga2-repacked-kind §14).
    ///
    /// Without a certificate in force for this node and parent the gate is shut, no daemon runs,
    /// and the Agent awaits its certificate. With one, the daemon runs on it: what failed is its
    /// verification or renewal, which the health names without calling the daemon unhealthy.
    async fn enrolment_health(&self, host: &dyn Host, error: String) -> Health {
        let node = self.node();
        if !matches!(self.blocked_by(host).await, Ok(None)) {
            return unhealthy(format!("awaiting the certificate for {node}"), error);
        }
        let status = format!("the certificate for {node} could not be verified or renewed");
        match self.ready(host).await {
            Ok(_) => Health {
                healthy: true,
                status: format!("running on the certificate in force; {status}"),
                last_error: error,
            },
            Err(_) => unhealthy(status, error),
        }
    }

    /// Validates the configuration written and applies it, or answers it refused.
    ///
    /// This is the gate CLT-icinga2-repacked-kind requires: Icinga aborts a reload it cannot
    /// validate and **keeps running the old configuration**, printing the reason to stderr — so a
    /// Supervisor that forwarded the apply blindly would report `APPLIED` for a configuration that
    /// never took effect. A configuration that does not validate is answered with its reason, and
    /// the running daemon is not stopped, not reloaded, and not left claiming to run something it
    /// refused.
    async fn apply(&mut self, host: &dyn Host, hash: Vec<u8>) -> Result<(), Failure> {
        let root = root_config(&self.entries)?;
        make_state_dirs(host).await?;
        // `-C` next to `daemon`, before the rest, so the same command line is exercised. The
        // account is the one [`Self::run`] names for every subcommand, so it is left out here.
        let mut args: Vec<Arg> = Vec::new();
        for (i, value) in self.daemon_args(&root, false).into_iter().enumerate() {
            if i == 1 {
                args.push(Arg::text("-C"));
            }
            args.push(match value {
                Value::Rooted(file) => Arg::File(file),
                Value::Prefixed { prefix, file } => Arg::Prefixed(prefix, file),
                Value::Identity { prefix, of } => Arg::Identity(prefix, of),
                Value::Text(text) | Value::Template(text) => Arg::Text(text),
            });
        }
        match self.run(host, args).await {
            Ok(_) => {
                remove(host, at(Root::State, REFUSED)).await?;
                match self.blocked_by(host).await? {
                    None => {
                        host.apply_config(hash, self.spec(&self.entries)).await?;
                        self.started = true;
                        Ok(())
                    }
                    Some(reason) => {
                        host.apply_config(hash, None).await?;
                        // The core reports only that it awaits a configuration; the gate's reason
                        // is the kind's to add (CLT-icinga2-repacked-kind §8).
                        host.report_health(unhealthy("awaiting configuration", reason))
                            .await
                    }
                }
            }
            Err(e) => {
                // The files stay where the fleet wrote them; the next spawn must not start what
                // Icinga refused. A `daemon -C` that did not run refused nothing, so the next
                // spawn is free to try what the fleet delivered.
                let refused = matches!(e, SubcommandError::Refused(_));
                let e = e.to_string();
                if refused {
                    // A respawn after a crash or an install must not start it either.
                    host.set_spec(None).await?;
                    let record = Refusal {
                        entries: entries_digest(&self.entries),
                        reason: e.clone(),
                    };
                    let text = toml::to_string(&record).map_err(|e| e.to_string())?;
                    host.write(at(Root::State, REFUSED), text.into_bytes())
                        .await?;
                }
                Err(Failure::from(format!(
                    "not applying a configuration Icinga 2 did not validate: {e}"
                )))
            }
        }
    }

    /// Obtains a certificate for this node from its Icinga parent, once.
    ///
    /// The order matters and is CLT-icinga2-repacked-kind's: a usable certificate ends it before
    /// anything runs; the key is generated locally and never travels; the parent is pinned before
    /// it is talked to; and the ticket — when there is one — turns the request into an immediate
    /// signature instead of a queue entry. `Ok(false)` means there was nothing to do.
    ///
    /// A request without a ticket that the parent queued is a wait, not a success: Icinga answers
    /// it with *"is pending"* and exit status 0, and the certificate on disk is still the
    /// self-signed one `new-cert` made. The parent files the request under that certificate's
    /// fingerprint, so the next attempt asks again with the **same** key and certificate — which
    /// is how the signed certificate is fetched once `icinga2 ca sign` ran — and makes no new key.
    /// `ca.crt` is written only beside a certificate the parent signed, so the gate of
    /// [`Self::blocked_by`] stays shut meanwhile.
    async fn ensure_enrolled(&self, host: &dyn Host) -> Result<bool, String> {
        let Some(want) = self.wanted_enrolment() else {
            return Ok(false);
        };
        let (parent, port) = (want.parent_host.clone(), want.parent_port);
        make_state_dirs(host).await?;
        let (cert, key, ca) = (self.certificate(), self.key(), Self::ca());
        let has = |path: &str| exists(host, at(Root::Data, path));
        // Whether this is a *renewal* — an existing certificate near its expiry — rather than a
        // first enrolment. A renewal keeps its key, and it authenticates itself with the
        // certificate it already holds instead of with a ticket (CLT-icinga2-repacked-kind).
        let mut renewing = false;
        if has(&cert).await? && has(&ca).await? && self.enrolled_for(host, &want).await? {
            // The certificate is the state, so it is *verified* rather than assumed: one that does
            // not verify enrols again instead of starting a daemon that cannot connect.
            let verified = self
                .run(
                    host,
                    vec![
                        Arg::text("pki"),
                        Arg::text("verify"),
                        Arg::text("--cert"),
                        Arg::file(Root::Data, &cert),
                        Arg::text("--cacert"),
                        Arg::file(Root::Data, &ca),
                    ],
                )
                .await;
            match verified {
                Ok(output) => {
                    let now = self.now;
                    match valid_until(&output) {
                        Some(expiry) if expiry.saturating_sub(now) > RENEW_BEFORE_SECS => {
                            return Ok(false)
                        }
                        // Renewing before it expires, or because the expiry could not be read:
                        // renewing rather than guessing.
                        Some(_) | None => renewing = true,
                    }
                }
                // A certificate that does not verify enrols again.
                Err(SubcommandError::Refused(_)) => {}
                // `pki verify` did not run, so nothing was learned about the certificate: a retry,
                // not a new key and a request the parent may queue for a hand to sign.
                Err(SubcommandError::Unrun(e)) => {
                    return Err(format!("cannot verify the stored Icinga certificate: {e}"))
                }
            }
        }

        // The parent is pinned before it is talked to, and before a key is made for it. A named
        // entry that is missing — not yet arrived, or a name mistyped — is an error the enrolment
        // retries: CLT-icinga2-repacked-kind §12 trusts on first use only when none was delivered.
        // That holds for a renewal too: the pin kept from an earlier run may itself have come from
        // trust on first use.
        let delivered_pin = match self.trusted_cert_entry.as_deref() {
            Some(entry) => match host.read(at(Root::Config, entry)).await {
                Ok(bytes) => Some(bytes),
                Err(e) if e.kind == FailureKind::NotFound => {
                    return Err(format!(
                        "the parent certificate named in trusted_cert_file, {entry}, has not been \
                         delivered: enrolment waits for it rather than trusting the parent on \
                         first use"
                    ))
                }
                Err(e) => return Err(e.reason),
            },
            None => None,
        };
        // The same for a named ticket: read before anything is made or asked. A renewal needs none
        // — the certificate in force authenticates it — so a ticket the fleet withdrew after the
        // first enrolment does not hold it up.
        let ticket = if renewing {
            None
        } else {
            self.ticket(host).await?
        };

        // A key and a certificate no CA on disk signed are a request in flight: one the parent
        // queued, or one an earlier attempt could not deliver. It is asked again as it is.
        let in_flight = !renewing && has(&key).await? && has(&cert).await? && !has(&ca).await?;
        if !renewing && !in_flight {
            // A CA on disk stands only beside a certificate it signed: the one about to be
            // replaced goes with it, so the gate stays shut until the parent signed the new one.
            remove(host, at(Root::Data, &ca)).await?;
            // A renewal must not do this: it would overwrite the very key and certificate that
            // authenticate the renewal, leaving a request nothing can prove.
            self.run(
                host,
                vec![
                    Arg::text("pki"),
                    Arg::text("new-cert"),
                    Arg::text("--cn"),
                    Arg::text(self.node()),
                    Arg::text("--key"),
                    Arg::file(Root::Data, &key),
                    Arg::text("--cert"),
                    Arg::file(Root::Data, &cert),
                ],
            )
            .await?;
        }

        // The parent is pinned from what the fleet delivered. Only when no certificate was named
        // at all is `save-cert` the fallback, and it is trust on first use. *First* use: a pin
        // already held for this parent is kept, so neither a renewal nor a retry trusts what the
        // parent presents at that moment.
        let pinned_for = format!("{parent}:{port}");
        match delivered_pin {
            Some(bytes) => {
                host.write(at(Root::Data, PINNED_PARENT), bytes)
                    .await
                    .map_err(|e| e.reason)?;
                self.write_pin_source(host, &pinned_for).await?;
            }
            None if has(PINNED_PARENT).await?
                && read_text(host, at(Root::State, PIN_SOURCE))
                    .await?
                    .is_some_and(|held| held == pinned_for) => {}
            None => {
                self.run(
                    host,
                    vec![
                        Arg::text("pki"),
                        Arg::text("save-cert"),
                        Arg::text("--host"),
                        Arg::text(&parent),
                        Arg::text("--port"),
                        Arg::text(&port.to_string()),
                        Arg::text("--trustedcert"),
                        Arg::file(Root::Data, PINNED_PARENT),
                    ],
                )
                .await?;
                self.write_pin_source(host, &pinned_for).await?;
                // Trust on first use is said where an operator sees it: no certificate was named
                // to pin the parent by (CLT-icinga2-repacked-kind §12).
                host.report_health(unhealthy(
                    format!("trusting the Icinga parent {pinned_for} on first use"),
                    "no trusted_cert_file names its certificate",
                ))
                .await
                .map_err(|e| e.reason)?;
            }
        }

        // Not `ca.crt` itself: Icinga writes the CA for a queued request too, and `ca.crt` stands
        // only beside a signed certificate.
        let requested_ca = format!("{ca}.requested");
        let mut request = vec![
            Arg::text("pki"),
            Arg::text("request"),
            Arg::text("--host"),
            Arg::text(&parent),
            Arg::text("--port"),
            Arg::text(&port.to_string()),
            Arg::text("--key"),
            Arg::file(Root::Data, &key),
            Arg::text("--cert"),
            Arg::file(Root::Data, &cert),
            Arg::text("--ca"),
            Arg::file(Root::Data, &requested_ca),
            Arg::text("--trustedcert"),
            Arg::file(Root::Data, PINNED_PARENT),
        ];
        if let Some(ticket) = ticket {
            request.extend([Arg::text("--ticket"), Arg::Text(ticket)]);
        }
        match self.run(host, request).await {
            Ok(answer) if !answer.contains("is pending") => {}
            answer => {
                remove(host, at(Root::Data, &requested_ca)).await?;
                answer?;
                return Err(format!(
                    "the parent holds the signing request for {} until `icinga2 ca sign` runs \
                     there; asking again with the same key",
                    self.node()
                ));
            }
        }
        host.rename(at(Root::Data, &requested_ca), at(Root::Data, &ca))
            .await
            .map_err(|e| format!("cannot keep the CA: {e}"))?;
        let record = Enrolment {
            enrolled_at_unix: self.now,
            ..want
        };
        let text =
            toml::to_string(&record).map_err(|e| format!("cannot record the enrolment: {e}"))?;
        host.write(at(Root::State, MARKER), text.into_bytes())
            .await
            .map_err(|e| e.reason)?;
        Ok(true)
    }

    /// The ticket this host enrols with, read from the entry the fleet delivered it in. No
    /// `ticket_file` means on-demand signing (CLT-icinga2-repacked-kind); a named one that is not
    /// there yet, or holds nothing, is a wait — sending the request without it would queue a
    /// request on the parent that nobody meant to sign by hand.
    async fn ticket(&self, host: &dyn Host) -> Result<Option<String>, String> {
        let Some(entry) = self.ticket_entry.as_deref() else {
            return Ok(None);
        };
        let ticket = read_text(host, at(Root::Config, entry))
            .await?
            .map(|ticket| ticket.trim().to_string())
            .unwrap_or_default();
        if ticket.is_empty() {
            return Err(format!(
                "no ticket in the ticket_file {entry} yet: enrolment waits for it rather than \
                 queueing a request on the parent"
            ));
        }
        Ok(Some(ticket))
    }

    /// Records which parent the pinned certificate is for, so a later trust on first use is not
    /// repeated against the same parent.
    async fn write_pin_source(&self, host: &dyn Host, parent: &str) -> Result<(), String> {
        host.write(at(Root::State, PIN_SOURCE), parent.as_bytes().to_vec())
            .await
            .map_err(|e| e.reason)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::supervisor::port::{EntryKind, Facts, Ran};
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    /// The time the fake host answers: 2027-01-15.
    const NOW: u64 = 1_800_000_000;

    /// A host in memory: its roots are a map of files, and `run` plays `icinga2` the way
    /// `stub_icinga2` does, steered by the arguments — a `--host` of `unreachable.example` is a
    /// parent that is down, `echoing.example` refuses the ticket quoting it back, a root
    /// configuration containing `INVALID` is one Icinga refuses, a certificate containing
    /// `expired` does not verify and one containing `expiring` runs out in five days.
    #[derive(Default)]
    struct Fake {
        files: Mutex<BTreeMap<(String, String), Vec<u8>>>,
        calls: Mutex<Vec<String>>,
        health: Mutex<Vec<Health>>,
        /// Every `icinga2` command line, as the program would have seen it.
        runs: Mutex<Vec<String>>,
        /// Whether `icinga2` cannot be run at all, as when the loader fails.
        unrunnable: bool,
        host_name: Option<String>,
        fresh: Mutex<u32>,
    }

    fn key(file: &RootPath) -> (String, String) {
        (shown_file(file), String::new())
    }

    impl Fake {
        fn put(&self, file: RootPath, body: &str) {
            self.files
                .lock()
                .unwrap()
                .insert(key(&file), body.as_bytes().to_vec());
        }
        fn get(&self, file: RootPath) -> Option<String> {
            self.files
                .lock()
                .unwrap()
                .get(&key(&file))
                .map(|b| String::from_utf8_lossy(b).into_owned())
        }
        fn by_name(&self, shown: &str) -> Option<String> {
            self.files
                .lock()
                .unwrap()
                .get(&(shown.to_string(), String::new()))
                .map(|b| String::from_utf8_lossy(b).into_owned())
        }
        fn put_name(&self, shown: &str, body: &str) {
            self.files
                .lock()
                .unwrap()
                .insert((shown.to_string(), String::new()), body.as_bytes().to_vec());
        }
        // Only the tests Windows leaves out read it (CLT-icinga2-repacked-kind §23).
        #[cfg(not(windows))]
        fn calls(&self) -> Vec<String> {
            self.calls.lock().unwrap().clone()
        }
        fn runs(&self) -> Vec<String> {
            self.runs.lock().unwrap().clone()
        }
        // Only the tests Windows leaves out read it (CLT-icinga2-repacked-kind §23).
        #[cfg(not(windows))]
        fn last_health(&self) -> Health {
            self.health
                .lock()
                .unwrap()
                .last()
                .cloned()
                .unwrap_or_default()
        }
        fn call(&self, what: String) {
            self.calls.lock().unwrap().push(what);
        }

        /// `icinga2` on `args`, its files named as the core would resolve them.
        fn play(&self, args: &[String]) -> Ran {
            let ok = |out: &str| Ran {
                status: Some(0),
                stdout: out.as_bytes().to_vec(),
                stderr: Vec::new(),
            };
            let fail = |err: &str| Ran {
                status: Some(1),
                stdout: Vec::new(),
                stderr: err.as_bytes().to_vec(),
            };
            let value = |name: &str| {
                args.iter()
                    .position(|a| a == name)
                    .and_then(|i| args.get(i + 1))
                    .cloned()
                    .unwrap_or_default()
            };
            let has = |name: &str| args.iter().any(|a| a == name);
            if has("--version") {
                return ok("icinga2 - The Icinga 2 network monitoring daemon (version: r2.14.6-1)");
            }
            let down = value("--host") == "unreachable.example";
            match (
                args.first().map(String::as_str),
                args.get(1).map(String::as_str),
            ) {
                (Some("pki"), Some("new-cert")) => {
                    let mut fresh = self.fresh.lock().unwrap();
                    *fresh += 1;
                    self.put_name(&value("--key"), &format!("stub-key-{fresh}"));
                    self.put_name(&value("--cert"), &format!("stub-self-signed-{fresh}"));
                    ok("")
                }
                (Some("pki"), Some("save-cert")) if down => fail("Cannot connect to host"),
                (Some("pki"), Some("save-cert")) => {
                    self.put_name(&value("--trustedcert"), "stub-parent-cert");
                    ok("")
                }
                (Some("pki"), Some("request")) if down => fail("Cannot connect to host"),
                (Some("pki"), Some("request")) if value("--host") == "echoing.example" => {
                    fail(&format!("Invalid ticket '{}'", value("--ticket")))
                }
                (Some("pki"), Some("request")) => {
                    let cert = value("--cert");
                    let presented = self.by_name(&cert).unwrap_or_default();
                    let approved =
                        self.by_name(&format!("{cert}.approved")).as_deref() == Some(&presented);
                    self.put_name(&value("--ca"), "stub-ca");
                    if presented.starts_with("stub-self-signed-") && !has("--ticket") && !approved {
                        return ok("Certificate request for CN 'stub' is pending.");
                    }
                    self.put_name(&cert, "stub-signed-cert");
                    ok("")
                }
                (Some("pki"), Some("verify")) => {
                    let stored = self.by_name(&value("--cert")).unwrap_or_default();
                    if stored.contains("expired") {
                        return fail("Certificate has expired");
                    }
                    let until = if stored.contains("expiring") {
                        "Jan 20 00:00:00 2027 GMT"
                    } else {
                        "Aug 13 16:20:17 2041 GMT"
                    };
                    ok(&(format!(r" Valid Until:         {until}") + "\nOK"))
                }
                (Some("daemon"), _) if has("-C") => {
                    let root = self.by_name(&value("-c")).unwrap_or_default();
                    if root.contains("INVALID") {
                        return fail("Error: syntax error, unexpected T_IDENTIFIER");
                    }
                    ok("Finished validating the configuration file(s).")
                }
                _ => fail("unknown command"),
            }
        }
    }

    /// A value as the fake shows it: a file by its root and path.
    fn resolved(value: &Value) -> String {
        match value {
            Value::Text(text) | Value::Template(text) => text.clone(),
            Value::Rooted(file) => shown_file(file),
            Value::Prefixed { prefix, file } => format!("{prefix}{}", shown_file(file)),
            // The account the fake answers, written in as the core writes it.
            Value::Identity { prefix, .. } => format!("{prefix}monitor"),
        }
    }

    impl Host for Fake {
        fn start(&self, spec: Spec) -> Call<'_, ()> {
            let args: Vec<String> = spec.args.iter().map(resolved).collect();
            self.call(format!("start {}", args.join(" ")));
            Box::pin(async { Ok(()) })
        }
        fn apply_config(&self, hash: Vec<u8>, spec: Option<Spec>) -> Call<'_, ()> {
            self.call(format!("apply_config {hash:?} {}", spec.is_some()));
            Box::pin(async { Ok(()) })
        }
        fn install(&self, hash: Vec<u8>) -> Call<'_, ()> {
            self.call(format!("install {hash:?}"));
            Box::pin(async { Ok(()) })
        }
        fn restart(&self) -> Call<'_, ()> {
            self.call("restart".to_string());
            Box::pin(async { Ok(()) })
        }
        fn uninstall(&self) -> Call<'_, ()> {
            self.call("uninstall".to_string());
            Box::pin(async { Ok(()) })
        }
        fn read(&self, file: RootPath) -> Call<'_, Vec<u8>> {
            let found = self.files.lock().unwrap().get(&key(&file)).cloned();
            Box::pin(async move {
                found.ok_or_else(|| Failure::new(FailureKind::NotFound, "not there"))
            })
        }
        fn write(&self, file: RootPath, contents: Vec<u8>) -> Call<'_, ()> {
            let refused = !file.root.writable();
            if !refused {
                self.files.lock().unwrap().insert(key(&file), contents);
            }
            Box::pin(async move {
                if refused {
                    Err(Failure::new(
                        FailureKind::Refused,
                        "a root it may not write",
                    ))
                } else {
                    Ok(())
                }
            })
        }
        fn rename(&self, from: RootPath, to: RootPath) -> Call<'_, ()> {
            let mut files = self.files.lock().unwrap();
            let moved = files.remove(&key(&from));
            let found = moved.is_some();
            if let Some(body) = moved {
                files.insert(key(&to), body);
            }
            Box::pin(async move {
                found
                    .then_some(())
                    .ok_or_else(|| Failure::new(FailureKind::NotFound, "not there"))
            })
        }
        fn remove(&self, file: RootPath) -> Call<'_, ()> {
            let found = self.files.lock().unwrap().remove(&key(&file)).is_some();
            Box::pin(async move {
                found
                    .then_some(())
                    .ok_or_else(|| Failure::new(FailureKind::NotFound, "not there"))
            })
        }
        fn create_dir(&self, _dir: RootPath) -> Call<'_, ()> {
            Box::pin(async { Ok(()) })
        }
        fn list(&self, dir: RootPath) -> Call<'_, Vec<(String, EntryKind)>> {
            // `shown_file` of the root itself ends in its `/`.
            let prefix = if dir.path.is_empty() {
                shown_file(&dir)
            } else {
                format!("{}/", shown_file(&dir))
            };
            let names: Vec<(String, EntryKind)> = self
                .files
                .lock()
                .unwrap()
                .keys()
                .filter_map(|(name, _)| name.strip_prefix(&prefix))
                .filter(|rest| !rest.contains('/'))
                .map(|rest| (rest.to_string(), EntryKind::Regular))
                .collect();
            Box::pin(async move { Ok(names) })
        }
        fn set_spec(&self, spec: Option<Spec>) -> Call<'_, ()> {
            self.call(format!("set_spec {}", spec.is_some()));
            Box::pin(async { Ok(()) })
        }
        fn run(&self, run: Run) -> Call<'_, Ran> {
            let args: Vec<String> = run.args.iter().map(resolved).collect();
            self.runs.lock().unwrap().push(args.join(" "));
            let answer = if self.unrunnable {
                Ok(Ran {
                    status: Some(LOADER_FAILED),
                    stdout: Vec::new(),
                    stderr: b"error while loading shared libraries".to_vec(),
                })
            } else {
                Ok(self.play(&args))
            };
            Box::pin(async move { answer })
        }
        fn set_timer(&self, id: u64, after_ms: u64) -> Call<'_, ()> {
            self.call(format!("set_timer {id} {after_ms}"));
            Box::pin(async { Ok(()) })
        }
        fn facts(&self) -> Call<'_, Facts> {
            let facts = Facts {
                host_name: self.host_name.clone(),
                account: Some("monitor".to_string()),
            };
            Box::pin(async move { Ok(facts) })
        }
        fn report_health(&self, health: Health) -> Call<'_, ()> {
            self.health.lock().unwrap().push(health);
            Box::pin(async { Ok(()) })
        }
    }

    fn table(text: &str) -> toml::Table {
        toml::from_str(text).expect("table")
    }

    /// The instance of a block, with its facts asked.
    async fn instance(block: &str, host: &Fake) -> Icinga2Instance {
        let settings = parsed("icinga", table(block)).expect("parses");
        let entry = |key: &str, value: &Option<String>| {
            value
                .as_deref()
                .map(|value| entry_of("icinga", key, value).expect("an entry"))
        };
        let mut instance = Icinga2Instance {
            name: "icinga".to_string(),
            node_name: settings.node_name.clone(),
            parent: settings.parent_host.as_deref().map(parent_address),
            ticket_entry: entry("ticket_file", &settings.ticket_file),
            trusted_cert_entry: entry("trusted_cert_file", &settings.trusted_cert_file),
            facts_asked: false,
            entries: Vec::new(),
            now: NOW,
            started: false,
            retry_ms: FIRST_RETRY_MS,
        };
        instance.ask_facts(host).await;
        instance
    }

    /// An enrolling block: a parent, a node name and a delivered ticket.
    const ENROLLING: &str = "parent_host = \"master.example\"\nnode_name = \"agent.example\"\n\
                             ticket_file = \"${config_dir}/icinga2-ticket\"\n";

    fn enrolling_host() -> Fake {
        let host = Fake::default();
        host.put(at(Root::Config, "icinga2-ticket"), "  a-ticket\n");
        host
    }

    fn entry(name: &str, role: Option<&str>, digest: u8) -> Entry {
        Entry {
            name: name.to_string(),
            role: role.map(str::to_string),
            digest: vec![digest],
        }
    }

    /// The root configuration, written and handed over as an entry. Only the tests Windows leaves
    /// out read it (CLT-icinga2-repacked-kind §23).
    #[cfg(not(windows))]
    fn deliver_root(host: &Fake, body: &str, digest: u8) -> Vec<Entry> {
        host.put(at(Root::Config, CONVENTIONAL_ROOT), body);
        vec![entry(CONVENTIONAL_ROOT, None, digest)]
    }

    /// What the tree the tool packs decides, per platform, and what the kind states of its process:
    /// its own group, a reload on SIGHUP, no Endpoint token, and Icinga's state directories in the
    /// `data` root.
    /// Verifies: CLT-icinga2-repacked-kind
    #[test]
    fn the_defaults_are_the_artifacts() {
        let manifest = Icinga2.manifest();
        assert_eq!(manifest.defaults.service_name, Some("icinga2"));
        assert_eq!(manifest.defaults.program_path, Some(PROGRAM_PATH));
        assert!(manifest.defaults.tree_links.is_empty());
        assert!(!manifest.defaults.endpoint_port);
        assert!(manifest.own_process_group);
        assert_eq!(manifest.reload_signal, Some(Signal::Hangup));
        assert!(!manifest.endpoint_token);
        assert_eq!(
            manifest.data_dirs,
            ["lib", "lib/certs", "log", "cache", "spool", "run"]
        );
        assert_eq!((manifest.kind, manifest.program_key), ("icinga2", "binary"));
    }

    /// A key this kind supplies is refused by name with what supplies it now, and the strict parse
    /// refuses a key nobody supplies.
    /// Verifies: CLT-icinga2-repacked-kind
    #[cfg(not(windows))]
    #[test]
    fn a_retired_key_is_refused_by_name_and_says_what_supplies_it_now() {
        for (key, _) in RETIRED {
            let err = Icinga2
                .check("icinga", table(&format!("{key} = \"x\"")))
                .expect_err(key);
            assert!(err.contains(key), "{err}");
            assert!(err.contains("no longer a supervisor key"), "{err}");
        }
        let err = Icinga2
            .check("icinga", table("parnet_host = \"x\""))
            .expect_err("a typo");
        assert!(err.contains("parnet_host"), "{err}");
        Icinga2
            .check("icinga", table(ENROLLING))
            .expect("an enrolling block");
    }

    /// The ticket and the parent certificate are Configuration entries: the kind reads only in its
    /// roots, so a file elsewhere on the host, or one that climbs out, is refused at the check.
    /// Verifies: CLT-icinga2-repacked-kind, CLT-plugins-act-through-the-core
    #[cfg(not(windows))]
    #[test]
    fn the_ticket_and_the_parent_certificate_are_entries_of_the_configuration() {
        for key in ["ticket_file", "trusted_cert_file"] {
            for value in [
                "/etc/icinga2/ticket",
                "${config_dir}/../../client-key.pem",
                "${supervisor_dir}/ticket",
                "${config_dir}/",
                "${config_dir}/a/b",
            ] {
                let err = Icinga2
                    .check("icinga", table(&format!("{key} = {value:?}")))
                    .expect_err(value);
                assert!(err.contains(key), "{err}");
            }
            Icinga2
                .check("icinga", table(&format!("{key} = \"${{config_dir}}/x\"")))
                .expect("an entry");
        }
    }

    /// A node name is one plain name: it names this host's certificate and key files.
    /// Verifies: CLT-icinga2-repacked-kind
    #[cfg(not(windows))]
    #[test]
    fn a_node_name_is_one_plain_name() {
        for node_name in [
            "/etc/fleet/client",
            "../../etc/ssl/certs/x",
            "a\\b",
            "..",
            " x",
        ] {
            let err = Icinga2
                .check("icinga", table(&format!("node_name = {node_name:?}")))
                .expect_err(node_name);
            assert!(err.contains("node_name"), "{err}");
        }
    }

    /// The kind refuses to run on Windows until a repacked tree has been run there.
    /// Verifies: CLT-icinga2-repacked-kind
    #[cfg(windows)]
    #[test]
    fn the_kind_refuses_to_start_on_windows_until_it_is_proven_there() {
        let err = Icinga2
            .check("icinga", toml::Table::new())
            .expect_err("windows");
        assert!(err.contains("Windows"), "{err}");
        assert!(Icinga2.instantiate("icinga", toml::Table::new()).is_err());
    }

    /// A parent carries its port, or Icinga's 5665; a bare IPv6 address carries none.
    /// Verifies: CLT-icinga2-repacked-kind
    #[test]
    fn a_parent_carries_its_port_or_icingas_default() {
        for (raw, host, port) in [
            ("master.example", "master.example", 5665),
            ("master.example:5666", "master.example", 5666),
            ("[::1]:5667", "::1", 5667),
            ("[::1]", "::1", 5665),
            ("::1", "::1", 5665),
            ("fe80::1:2", "fe80::1:2", 5665),
        ] {
            assert_eq!(parent_address(raw), (host.to_string(), port), "{raw}");
        }
    }

    /// The host's name becomes the node name only where it is qualified; a configured one outranks
    /// it; without either the Supervisor's own name stands.
    /// Verifies: CLT-icinga2-repacked-kind
    #[tokio::test]
    async fn only_a_qualified_name_becomes_the_default() {
        for (host_name, configured, expected) in [
            (Some("agent.example.org"), None, "agent.example.org"),
            (Some("agent"), None, "icinga"),
            (None, None, "icinga"),
            (Some("bad_label.example"), None, "icinga"),
            (Some("agent.example.org"), Some("chosen"), "chosen"),
        ] {
            let host = Fake {
                host_name: host_name.map(str::to_string),
                ..Fake::default()
            };
            let block = configured
                .map(|name| format!("node_name = {name:?}"))
                .unwrap_or_default();
            assert_eq!(
                instance(&block, &host).await.node(),
                expected,
                "{host_name:?}"
            );
        }
    }

    /// The daemon is told where everything is, every path a value the core expands: the root
    /// configuration, the tree's ITL and plugins, and Icinga's state directories in the `data`
    /// root; and the account its programs run under, with its group.
    /// Verifies: CLT-icinga2-repacked-kind
    #[cfg(not(windows))]
    #[tokio::test]
    async fn the_daemon_arguments_carry_the_relocation() {
        let host = Fake::default();
        let instance = instance("node_name = \"agent.example\"", &host).await;
        let args: Vec<String> = instance
            .daemon_args(CONVENTIONAL_ROOT, true)
            .iter()
            .map(resolved)
            .collect();
        assert_eq!(
            args.join(" "),
            "daemon -c config/icinga2-conf -D RunAsUser=monitor -D RunAsGroup=monitor \
             -D NodeName=agent.example -D IncludeConfDir=program/share/icinga2/include \
             -D PluginDir=program/plugins -D DataDir=data/lib -D LogDir=data/log \
             -D CacheDir=data/cache -D SpoolDir=data/spool -D InitRunDir=data/run -x information"
        );
        assert_eq!(
            tree_environment(),
            [(
                "LD_LIBRARY_PATH".to_string(),
                Value::Rooted(at(Root::Program, "lib"))
            )]
        );
    }

    /// The marked entry is the root even beside the conventional name; two marked are a reason not
    /// to start; without a mark the conventional name stands in.
    /// Verifies: CLT-icinga2-repacked-kind
    #[test]
    fn the_root_is_the_marked_entry_or_the_conventional_name() {
        assert_eq!(
            root_config(&[
                entry(CONVENTIONAL_ROOT, None, 1),
                entry("mine", Some("main"), 2)
            ]),
            Ok("mine".to_string())
        );
        assert_eq!(
            root_config(&[entry(CONVENTIONAL_ROOT, None, 1)]),
            Ok(CONVENTIONAL_ROOT.to_string())
        );
        let err = root_config(&[entry("a", Some("main"), 1), entry("b", Some("main"), 2)])
            .expect_err("two roots");
        assert!(err.contains("a and b"), "{err}");
        assert!(root_config(&[entry("other", None, 1)]).is_err());
    }

    /// Icinga's banner reads as the version without its packaging revision.
    /// Verifies: CLT-icinga2-repacked-kind, PKG-versions-high-water-mark-floor
    #[test]
    fn the_version_banner_is_read_without_its_packaging_revision() {
        assert_eq!(
            parse_version("icinga2 - The Icinga 2 network monitoring daemon (version: r2.14.6-1)")
                .as_deref(),
            Some("2.14.6")
        );
        assert_eq!(parse_version("no version here"), None);
    }

    /// The expiry is read from the line `pki verify` prints, padded day and all; an unreadable one
    /// reads as none.
    /// Verifies: CLT-icinga2-repacked-kind
    #[test]
    fn the_expiry_is_read_from_what_pki_verify_printed() {
        assert_eq!(
            valid_until(r" Valid Until:         Aug 13 16:20:17 2041 GMT"),
            Some(2_260_023_617)
        );
        assert_eq!(
            valid_until("Valid Until: Jan  1 00:00:00 1970 GMT"),
            Some(0)
        );
        assert_eq!(
            valid_until("Valid Until: Mar  1 00:00:00 2024 GMT"),
            Some(1_709_251_200)
        );
        for none in [
            "",
            "Valid Until: soon",
            "Valid Until: Foo 13 16:20:17 2041 GMT",
        ] {
            assert_eq!(valid_until(none), None, "{none}");
        }
    }

    /// The whole of the happy path: a key generated here, a parent pinned, a signature — and then
    /// nothing at all, because the certificate on disk is the state.
    /// Verifies: CLT-icinga2-repacked-kind
    // The kind refuses to start on Windows (CLT-icinga2-repacked-kind §23).
    #[cfg(not(windows))]
    #[tokio::test]
    async fn enrolment_obtains_a_certificate_once() {
        let host = enrolling_host();
        let instance = instance(ENROLLING, &host).await;
        assert!(instance.ensure_enrolled(&host).await.expect("enrol"));
        assert_eq!(
            host.get(at(Root::Data, "lib/certs/agent.example.crt"))
                .as_deref(),
            Some("stub-signed-cert")
        );
        assert!(host.get(at(Root::Data, "lib/certs/ca.crt")).is_some());
        assert!(host.get(at(Root::Data, PINNED_PARENT)).is_some());
        assert!(host.get(at(Root::State, MARKER)).is_some());
        let requests = |host: &Fake| host.runs().iter().filter(|r| r.contains("request")).count();
        assert_eq!(requests(&host), 1);
        assert!(!instance.ensure_enrolled(&host).await.expect("again"));
        assert_eq!(requests(&host), 1, "a usable certificate ends enrolment");
        assert!(
            host.runs()
                .iter()
                .all(|r| r.ends_with("-D RunAsGroup=monitor")),
            "every subcommand drops to the account: {:?}",
            host.runs()
        );
    }

    /// A request the parent queued is asked again with the same key until the parent signs it,
    /// and the gate stays shut meanwhile.
    /// Verifies: CLT-icinga2-repacked-kind
    #[tokio::test]
    async fn a_queued_request_is_asked_again_with_the_same_key_until_the_parent_signs() {
        let host = Fake::default();
        let instance = instance(
            "parent_host = \"master.example\"\nnode_name = \"agent.example\"",
            &host,
        )
        .await;
        let err = instance.ensure_enrolled(&host).await.expect_err("queued");
        assert!(err.contains("icinga2 ca sign"), "{err}");
        let cert = at(Root::Data, "lib/certs/agent.example.crt");
        let key = host.get(at(Root::Data, "lib/certs/agent.example.key"));
        assert!(host.get(at(Root::Data, "lib/certs/ca.crt")).is_none());
        assert!(instance.blocked_by(&host).await.expect("asked").is_some());
        // `icinga2 ca sign` on the parent.
        let presented = host.get(cert.clone()).expect("self-signed");
        host.put_name("data/lib/certs/agent.example.crt.approved", &presented);
        assert!(instance.ensure_enrolled(&host).await.expect("signed"));
        assert_eq!(
            host.get(at(Root::Data, "lib/certs/agent.example.key")),
            key,
            "no new key"
        );
        assert_eq!(host.get(cert).as_deref(), Some("stub-signed-cert"));
        assert!(instance.blocked_by(&host).await.expect("asked").is_none());
    }

    /// Without a delivered parent certificate the parent is trusted on first use, once: a retry
    /// against the same parent keeps the pin.
    /// Verifies: CLT-icinga2-repacked-kind
    #[tokio::test]
    async fn trust_on_first_use_pins_a_parent_once() {
        let host = enrolling_host();
        let instance = instance(ENROLLING, &host).await;
        instance.ensure_enrolled(&host).await.expect("enrol");
        host.put(at(Root::Data, "lib/certs/agent.example.crt"), "expired");
        instance.ensure_enrolled(&host).await.expect("again");
        let saves = host
            .runs()
            .iter()
            .filter(|r| r.contains("save-cert"))
            .count();
        assert_eq!(saves, 1, "{:?}", host.runs());
        assert_eq!(
            host.get(at(Root::State, PIN_SOURCE)).as_deref(),
            Some("master.example:5665")
        );
    }

    /// A delivered parent certificate is pinned as delivered; one named but not yet delivered is
    /// waited for, never replaced by trust on first use — for a renewal as for a first enrolment.
    /// Verifies: CLT-icinga2-repacked-kind
    #[tokio::test]
    async fn a_named_parent_certificate_is_pinned_or_waited_for_never_trusted_on_sight() {
        let host = enrolling_host();
        let block = format!("{ENROLLING}trusted_cert_file = \"${{config_dir}}/parent.crt\"\n");
        let instance = instance(&block, &host).await;
        let err = instance.ensure_enrolled(&host).await.expect_err("waits");
        assert!(err.contains("parent.crt"), "{err}");
        assert!(host.runs().is_empty(), "nothing asked: {:?}", host.runs());

        host.put(at(Root::Config, "parent.crt"), "the parent's own");
        instance.ensure_enrolled(&host).await.expect("enrol");
        assert_eq!(
            host.get(at(Root::Data, PINNED_PARENT)).as_deref(),
            Some("the parent's own")
        );
        assert!(!host.runs().iter().any(|r| r.contains("save-cert")));

        // A renewal whose named certificate is gone waits for it too.
        host.put(at(Root::Data, "lib/certs/agent.example.crt"), "expiring");
        host.remove(at(Root::Config, "parent.crt"))
            .await
            .expect("gone");
        let err = instance.ensure_enrolled(&host).await.expect_err("waits");
        assert!(err.contains("parent.crt"), "{err}");
    }

    /// A named ticket that has not arrived is waited for: no key is made and nothing is asked.
    /// Verifies: CLT-icinga2-repacked-kind
    #[tokio::test]
    async fn a_named_ticket_that_is_missing_is_waited_for() {
        let host = Fake::default();
        let instance = instance(ENROLLING, &host).await;
        let err = instance.ensure_enrolled(&host).await.expect_err("waits");
        assert!(err.contains("ticket"), "{err}");
        assert!(host.runs().is_empty(), "{:?}", host.runs());
    }

    /// A refusal that quotes the ticket back never carries it on.
    /// Verifies: CLT-icinga2-repacked-kind
    #[tokio::test]
    async fn a_failed_request_never_shows_the_ticket() {
        let host = Fake::default();
        host.put(at(Root::Config, "icinga2-ticket"), "s3cr3t-ticket");
        let instance = instance(
            "parent_host = \"echoing.example\"\nnode_name = \"agent.example\"\n\
             ticket_file = \"${config_dir}/icinga2-ticket\"",
            &host,
        )
        .await;
        let err = instance.ensure_enrolled(&host).await.expect_err("refused");
        assert!(!err.contains("s3cr3t-ticket"), "{err}");
        assert!(err.contains(REDACTED), "{err}");
    }

    /// A certificate that does not verify enrols again, with a new key.
    /// Verifies: CLT-icinga2-repacked-kind
    #[tokio::test]
    async fn an_expired_certificate_enrols_again() {
        let host = enrolling_host();
        let instance = instance(ENROLLING, &host).await;
        instance.ensure_enrolled(&host).await.expect("enrol");
        host.put(at(Root::Data, "lib/certs/agent.example.crt"), "expired");
        assert!(instance.ensure_enrolled(&host).await.expect("again"));
        let new_certs = host
            .runs()
            .iter()
            .filter(|r| r.contains("new-cert"))
            .count();
        assert_eq!(new_certs, 2);
    }

    /// A certificate near its expiry is renewed with the key it has and without a ticket.
    /// Verifies: CLT-icinga2-repacked-kind
    #[tokio::test]
    async fn a_certificate_near_expiry_is_renewed_without_a_new_key() {
        let host = enrolling_host();
        let instance = instance(ENROLLING, &host).await;
        instance.ensure_enrolled(&host).await.expect("enrol");
        host.put(at(Root::Data, "lib/certs/agent.example.crt"), "expiring");
        host.remove(at(Root::Config, "icinga2-ticket"))
            .await
            .expect("withdrawn");
        assert!(instance.ensure_enrolled(&host).await.expect("renew"));
        let runs = host.runs();
        assert_eq!(runs.iter().filter(|r| r.contains("new-cert")).count(), 1);
        assert!(
            !runs.last().expect("a request").contains("--ticket"),
            "{runs:?}"
        );
    }

    /// A verification that did not run keeps the certificate: a retry, not a new key.
    /// Verifies: CLT-icinga2-repacked-kind
    #[tokio::test]
    async fn a_verification_that_did_not_run_keeps_the_certificate() {
        let host = enrolling_host();
        let instance = instance(ENROLLING, &host).await;
        instance.ensure_enrolled(&host).await.expect("enrol");
        let unrunnable = Fake {
            unrunnable: true,
            files: Mutex::new(host.files.lock().unwrap().clone()),
            ..Fake::default()
        };
        let err = instance
            .ensure_enrolled(&unrunnable)
            .await
            .expect_err("unrun");
        assert!(err.contains("cannot verify"), "{err}");
        assert_eq!(
            unrunnable
                .get(at(Root::Data, "lib/certs/agent.example.crt"))
                .as_deref(),
            Some("stub-signed-cert")
        );
    }

    /// An unreachable parent is a wait with a reason and a timer that backs off; no daemon starts.
    /// Once the parent signs, the next timer starts the daemon.
    /// Verifies: CLT-icinga2-repacked-kind
    // The kind refuses to start on Windows (CLT-icinga2-repacked-kind §23).
    #[cfg(not(windows))]
    #[tokio::test]
    async fn an_unreachable_parent_waits_with_a_reason_and_starts_nothing() {
        let host = Fake::default();
        let mut instance = Icinga2
            .instantiate(
                "icinga",
                table("parent_host = \"unreachable.example\"\nnode_name = \"agent.example\""),
            )
            .expect("instance");
        let entries = deliver_root(&host, "object Host {}", 1);
        instance
            .handle(
                Input::Start {
                    entries: entries.clone(),
                    now_unix_secs: NOW,
                },
                &host,
            )
            .await
            .expect("waits");
        instance
            .handle(
                Input::Timer {
                    id: ENROL_TIMER,
                    now_unix_secs: NOW,
                },
                &host,
            )
            .await
            .expect("waits");
        let calls = host.calls();
        assert_eq!(
            calls,
            [
                "set_timer 1 1000",
                "set_spec false",
                "set_timer 1 2000",
                "set_spec false"
            ],
            "a retry backs off and leaves no spec a spawn may start: {calls:?}"
        );
        let health = host.last_health();
        assert!(!health.healthy);
        assert!(
            health.status.contains("awaiting the certificate"),
            "{health:?}"
        );
        assert!(health.last_error.contains("Cannot connect"), "{health:?}");
    }

    /// A verification that cannot run keeps the daemon on the certificate in force: the health
    /// stays healthy and names what failed, the retry is set, and the daemon starts.
    /// Verifies: CLT-icinga2-repacked-kind
    // The kind refuses to start on Windows (CLT-icinga2-repacked-kind §23).
    #[cfg(not(windows))]
    #[tokio::test]
    async fn a_failed_renewal_keeps_the_daemon_on_the_certificate_in_force() {
        let host = enrolling_host();
        instance(ENROLLING, &host)
            .await
            .ensure_enrolled(&host)
            .await
            .expect("enrol");
        let unrunnable = Fake {
            unrunnable: true,
            files: Mutex::new(host.files.lock().unwrap().clone()),
            ..Fake::default()
        };
        let mut instance = Icinga2
            .instantiate("icinga", table(ENROLLING))
            .expect("instance");
        let entries = deliver_root(&unrunnable, "object Host {}", 1);
        instance
            .handle(
                Input::Start {
                    entries,
                    now_unix_secs: NOW,
                },
                &unrunnable,
            )
            .await
            .expect("runs on");
        let health = unrunnable.health.lock().unwrap()[0].clone();
        assert!(health.healthy, "{health:?}");
        assert!(health.status.contains("certificate in force"), "{health:?}");
        assert!(health.last_error.contains("cannot verify"), "{health:?}");
        let calls = unrunnable.calls();
        assert_eq!(calls.len(), 2, "{calls:?}");
        assert_eq!(calls[0], "set_timer 1 1000");
        assert!(calls[1].starts_with("start daemon"), "{calls:?}");
    }

    /// A daemon running on the certificate in force is started once: a retry that fails again
    /// starts it no second time, which would restart it on every timer.
    /// Verifies: CLT-icinga2-repacked-kind
    // The kind refuses to start on Windows (CLT-icinga2-repacked-kind §23).
    #[cfg(not(windows))]
    #[tokio::test]
    async fn a_failing_retry_leaves_the_running_daemon_alone() {
        let host = enrolling_host();
        instance(ENROLLING, &host)
            .await
            .ensure_enrolled(&host)
            .await
            .expect("enrol");
        let unrunnable = Fake {
            unrunnable: true,
            files: Mutex::new(host.files.lock().unwrap().clone()),
            ..Fake::default()
        };
        let mut instance = Icinga2
            .instantiate("icinga", table(ENROLLING))
            .expect("instance");
        let entries = deliver_root(&unrunnable, "object Host {}", 1);
        instance
            .handle(
                Input::Start {
                    entries,
                    now_unix_secs: NOW,
                },
                &unrunnable,
            )
            .await
            .expect("runs on");
        for _ in 0..2 {
            instance
                .handle(
                    Input::Timer {
                        id: ENROL_TIMER,
                        now_unix_secs: NOW,
                    },
                    &unrunnable,
                )
                .await
                .expect("waits");
        }
        let starts = unrunnable
            .calls()
            .iter()
            .filter(|call| call.starts_with("start"))
            .count();
        assert_eq!(starts, 1, "{:?}", unrunnable.calls());
    }

    /// Enrolment opens the gate and the daemon starts on the root configuration.
    /// Verifies: CLT-icinga2-repacked-kind
    // The kind refuses to start on Windows (CLT-icinga2-repacked-kind §23).
    #[cfg(not(windows))]
    #[tokio::test]
    async fn enrolment_opens_the_gate_and_the_daemon_starts() {
        let host = enrolling_host();
        let mut instance = Icinga2
            .instantiate("icinga", table(ENROLLING))
            .expect("instance");
        let entries = deliver_root(&host, "object Host {}", 1);
        instance
            .handle(
                Input::Start {
                    entries,
                    now_unix_secs: NOW,
                },
                &host,
            )
            .await
            .expect("starts");
        let calls = host.calls();
        assert_eq!(calls.len(), 1, "{calls:?}");
        assert!(
            calls[0].starts_with("start daemon -c config/icinga2-conf"),
            "{calls:?}"
        );
    }

    /// A standalone node enrols with nobody and starts at once; without a root configuration it
    /// waits, saying why.
    /// Verifies: CLT-icinga2-repacked-kind
    // The kind refuses to start on Windows (CLT-icinga2-repacked-kind §23).
    #[cfg(not(windows))]
    #[tokio::test]
    async fn a_standalone_node_runs_without_enrolment() {
        let host = Fake::default();
        let mut instance = Icinga2
            .instantiate("icinga", toml::Table::new())
            .expect("instance");
        instance
            .handle(
                Input::Start {
                    entries: Vec::new(),
                    now_unix_secs: NOW,
                },
                &host,
            )
            .await
            .expect("waits");
        assert_eq!(host.calls(), ["set_spec false"], "nothing to start");
        assert!(host.last_health().last_error.contains("root configuration"));
        let entries = deliver_root(&host, "object Host {}", 1);
        instance
            .handle(
                Input::Start {
                    entries,
                    now_unix_secs: NOW,
                },
                &host,
            )
            .await
            .expect("starts");
        assert!(
            host.calls()[1].starts_with("start daemon"),
            "{:?}",
            host.calls()
        );
        assert!(
            host.runs().is_empty(),
            "no subcommand for a standalone node"
        );
    }

    /// A configuration Icinga refuses is answered refused and never reaches the core: no apply, and
    /// the next start does not start it either; a delivery that changes it ends the refusal.
    /// Verifies: CLT-icinga2-repacked-kind
    // The kind refuses to start on Windows (CLT-icinga2-repacked-kind §23).
    #[cfg(not(windows))]
    #[tokio::test]
    async fn a_configuration_icinga_refuses_does_not_reach_the_daemon() {
        let host = Fake::default();
        let mut instance = Icinga2
            .instantiate("icinga", toml::Table::new())
            .expect("instance");
        let entries = deliver_root(&host, "INVALID", 1);
        let err = instance
            .handle(
                Input::ApplyConfig {
                    hash: vec![7],
                    entries: entries.clone(),
                },
                &host,
            )
            .await
            .expect_err("refused");
        assert!(err.reason.contains("syntax error"), "{err}");
        assert_eq!(
            host.calls(),
            ["set_spec false"],
            "not applied, and no respawn starts it"
        );
        instance
            .handle(
                Input::Start {
                    entries,
                    now_unix_secs: NOW,
                },
                &host,
            )
            .await
            .expect("waits");
        assert!(
            !host.calls().iter().any(|call| call.starts_with("start")),
            "{:?}",
            host.calls()
        );
        assert!(host.last_health().last_error.contains("refused"));

        let fixed = deliver_root(&host, "object Host {}", 2);
        instance
            .handle(
                Input::ApplyConfig {
                    hash: vec![8],
                    entries: fixed,
                },
                &host,
            )
            .await
            .expect("applied");
        assert_eq!(
            host.calls().last().map(String::as_str),
            Some("apply_config [8] true")
        );
        assert!(host.get(at(Root::State, REFUSED)).is_none());
    }

    /// A validation that did not run refuses nothing: the apply fails, no refusal is recorded.
    /// Verifies: CLT-icinga2-repacked-kind
    // The kind refuses to start on Windows (CLT-icinga2-repacked-kind §23).
    #[cfg(not(windows))]
    #[tokio::test]
    async fn a_validation_that_did_not_run_records_no_refusal() {
        let host = Fake {
            unrunnable: true,
            ..Fake::default()
        };
        let mut instance = Icinga2
            .instantiate("icinga", toml::Table::new())
            .expect("instance");
        let entries = deliver_root(&host, "object Host {}", 1);
        instance
            .handle(
                Input::ApplyConfig {
                    hash: vec![1],
                    entries,
                },
                &host,
            )
            .await
            .expect_err("unrun");
        assert!(host.get(at(Root::State, REFUSED)).is_none());
        assert!(host.calls().is_empty());
    }

    /// The version is probed with the tree's own libraries, and read by the kind's reading.
    /// Verifies: CLT-icinga2-repacked-kind
    #[test]
    fn the_version_is_probed_with_the_trees_environment() {
        let process = Icinga2
            .instantiate("icinga", toml::Table::new())
            .map(|instance| instance.process());
        #[cfg(not(windows))]
        {
            let process = process.expect("instance");
            let probe = process.probe.expect("a probe");
            assert_eq!(probe.args, [text("--version")]);
            assert_eq!(probe.env, tree_environment());
            let read = process.read_version.expect("its reading");
            assert_eq!(read("(version: r2.14.6-1)").as_deref(), Some("2.14.6"));
        }
        #[cfg(windows)]
        assert!(process.is_err());
    }
}
