//! The Client's own configuration file — TOML (SRV-configuration-toml-and-environment).

pub mod file;
pub mod init;

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use serde::Deserialize;

/// `supervisor.toml`. Every setting has a default; unknown keys are rejected so a typo fails loudly
/// at startup instead of silently applying a default.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClientConfig {
    /// The Server's OpAMP endpoint. The URL scheme selects the transport
    /// (SEC-tls13-transports-bounded):
    /// `ws://` / `wss://` is the WebSocket transport, `http://` / `https://` the polling one.
    #[serde(default = "default_endpoint")]
    pub endpoint: String,
    /// The operator's name for the Client's own Agent, reported as `service.instance.name`
    /// (CLT-client-measures) — *which* Client this is. Its `service.name` is the type
    /// [`CLIENT_AGENT_TYPE`](crate::supervisor::agent::CLIENT_AGENT_TYPE) — `supervisor`, a
    /// constant (CLT-installed-service-and-layout) — so this key cannot state it: every Client in a
    /// fleet is the same kind of thing.
    #[serde(default = "default_name")]
    pub name: String,
    /// The deployment's `service.namespace`. The Baseline asks for it "if it is used in the
    /// environment where the Agent runs", which is knowledge only an operator has — so it is
    /// configured rather than detected, and absent means it is not reported at all. Reported as
    /// an **identifying** attribute of every Agent this Client presents, which is where the
    /// Baseline puts it: it says which deployment the service belongs to.
    pub service_namespace: Option<String>,
    /// How often the plain-HTTP transport polls. The Baseline's default is 30 seconds; ignored on
    /// WebSocket, where the Server pushes.
    #[serde(default = "default_poll_interval_secs")]
    pub poll_interval_secs: u64,
    /// How often each Agent heartbeats over the WebSocket transport (`ReportsHeartbeat`). The
    /// Baseline's default is 30 seconds; `0` disables heartbeats and undeclares the capability.
    /// Ignored on plain HTTP, where every poll is the periodic report.
    #[serde(default = "default_heartbeat_interval_secs")]
    pub heartbeat_interval_secs: u64,
    /// Where the Client persists its identity and the received remote configuration.
    #[serde(default = "default_state_dir")]
    pub state_dir: PathBuf,
    /// Where the per-Supervisor directories live (CLT-plugins-act-through-the-core); absent means
    /// `<state_dir>/supervisors`, which is where they have always been. Set it to put the
    /// Managed Processes' programs somewhere `state_dir` cannot go — off a `noexec` mount, or
    /// onto a volume sized for a few hundred megabytes of agent rather than for state.
    pub supervisor_dir: Option<PathBuf>,
    /// Operator-defined attributes (CLT-client-measures §10), reported as non-identifying
    /// attributes of **every** Agent this Client presents — machine-level tags like `env = "prod"`
    /// that Selectors can match. Attributes the code reports win over configured ones; a configured
    /// one stands against whatever a Managed Process reports. A key in the `supervisor.` namespace,
    /// however the file spells it, fails at startup naming the key: it is the Supervisor's own
    /// statement. A `[[supervisor]]` block carrying its own `attributes` fails at startup too:
    /// tagging one Agent is a Server label's job.
    #[serde(default, deserialize_with = "operator_attributes")]
    pub attributes: BTreeMap<String, String>,
    /// Optional Gateway Mode (CLT-modes-and-gateway-bounds); absent means this Client gateways for
    /// nobody.
    pub gateway: Option<GatewayConfig>,
    /// Optional TLS trust override for `wss://` / `https://` endpoints.
    pub tls: Option<TlsConfig>,
    /// The one HTTP proxy this Client reaches off the loopback through, by `CONNECT`
    /// (CLT-proxy-tunnel-in-fleet-transport §1); absent means it connects directly.
    pub proxy: Option<ProxyConfig>,
    /// `[enrolment]`: the enrolment token this Client enrols with while it holds no certificate
    /// the Server issued, and the enrolment listener it sends the token to
    /// (SEC-enrolment-bootstrap-or-token §31); absent means it enrols with a bootstrap identity, if
    /// at all.
    pub enrolment: Option<EnrolmentConfig>,
    /// An `[auth]` section a file written for an earlier version still holds. The Client sends
    /// no credential (SEC-admission-bootstrap-ca-optional §3): the section is read only so that it
    /// does not fail the load — whatever keys it has — and nothing in it is kept. Its presence is
    /// what [`leftover_auth_notice`](Self::leftover_auth_notice) reports, once, at startup.
    #[serde(default, rename = "auth")]
    pub leftover_auth: Option<serde::de::IgnoredAny>,
    /// Package verification (PKG-signed-packages-and-delivery); absent means unsigned packages are
    /// accepted on their content hash alone.
    pub packages: Option<PackagesConfig>,
    /// Where this Client's own log goes when it runs as a service
    /// (CLT-installed-service-and-layout). Absent takes the defaults: a rotating file in the state
    /// directory, seven days kept.
    #[serde(default)]
    pub logging: LoggingConfig,
    /// The fleet's timing policy for every Managed Process (CLT-plugins-act-through-the-core): the
    /// graceful-stop budget and the apply grace. Absent takes the defaults.
    #[serde(default, rename = "supervisors")]
    pub supervisor_defaults: SupervisorsConfig,
    /// How Managed-Process package updates behave once applied (PKG-signed-packages-and-delivery) —
    /// the retention of a superseded version. Absent takes the defaults: one day.
    #[serde(default)]
    pub updates: UpdatesConfig,
    /// The `[packages].verification_key` decoded once at load — the Ed25519 public key a package
    /// signature is checked against. Set from the file at load; not itself a file key.
    #[serde(skip)]
    pub package_key: Option<Vec<u8>>,
    /// The `[packages].verification_key_ml_dsa` decoded once at load — the ML-DSA-65 public key
    /// the second half of a package signature pair is checked against
    /// (SEC-post-quantum-hybrid §20). Set only beside [`package_key`](Self::package_key).
    #[serde(skip)]
    pub package_key_ml_dsa: Option<Vec<u8>>,
    /// The file's own text with secret values masked (see
    /// [`redact_secrets`](crate::config::file::redact_secrets)), kept from load so the Client's own
    /// Agent can report it as its effective configuration — the file *is* what this Client runs (a
    /// file that fails to load fails startup, so a running Client and its file never disagree).
    /// `None` when no file exists and the defaults run.
    #[serde(skip)]
    pub source: Option<String>,
    /// The path this configuration was loaded from — where an accepted Supervisor set is written
    /// back to (CLT-supervisor-set-and-log-level). Kept even when the file does not exist yet: the
    /// first applied offer creates it. `None` only for a configuration never loaded from a path
    /// (tests, defaults).
    #[serde(skip)]
    pub path: Option<PathBuf>,
    /// `state_dir` as the file wrote it, before [`load`](Self::load) resolved it against the
    /// working directory — what an install decides on (see
    /// [`service_state_dir`](Self::service_state_dir)).
    #[serde(skip)]
    pub state_dir_as_written: PathBuf,
    /// The bootstrap identity a `bootstrap.p12` opened to, held in memory for the enrolment and
    /// never written to disk (SEC-enrolment-bootstrap-or-token §26). Presented while the Client
    /// holds no issued certificate; set by the install, never by the file. The key is locked
    /// against swap (SEC-client-secrets-kept-close).
    #[serde(skip)]
    pub bootstrap_identity: Option<HeldBootstrapIdentity>,
    /// The certificates of `[tls] ca_file`, read once by a privileged enrolment and held in memory
    /// (CLT-service-accounts-sysusers-network §11): while set, they are the trust, and the file is
    /// not read again. Set by
    /// the install, never by the file.
    #[serde(skip)]
    pub ca_pem: Option<Vec<u8>>,
    /// The process account's primary group, where a process account is registered
    /// (CLT-service-accounts-sysusers-network §21):
    /// what the Client shares with the Managed Processes belongs to it. Set by the run
    /// from the `--process-uid` its registration names, never by the file.
    #[serde(skip)]
    pub process_account_group: Option<crate::supervisor::ports::ProcessAccountGroup>,
    /// The largest OpAMP message the Client accepts or sends, on either transport and in either
    /// direction — the Supervisor Endpoint included. The Baseline requires the limit, recommends
    /// this default, and asks that it be configurable.
    #[serde(default = "default_max_message_size")]
    pub max_message_size_bytes: usize,
    /// The largest package or self-update artifact the Client downloads before verifying it
    /// (PKG-signed-packages-and-delivery). Streaming already caps peak memory at one chunk, but
    /// disk is finite: without a ceiling a Server could answer the artifact GET with an endless
    /// body and fill the staging filesystem before the content hash is ever checked. Matches the
    /// Server's own per-package ceiling; `0` is refused at load, the same as the message limit.
    #[serde(default = "default_max_artifact_size")]
    pub max_artifact_size_bytes: u64,
    /// The `[[supervisor]]` blocks (CLT-plugins-act-through-the-core): each runs one Supervisor
    /// managing one local process, appearing to the Server as its own Agent. Absent means the
    /// Client presents itself as a single Agent, as before.
    #[serde(default, rename = "supervisor")]
    pub supervisors: Vec<SupervisorBlock>,
}

/// One `[[supervisor]]` block (CLT-plugins-act-through-the-core). The common keys are extracted
/// here; everything else stays in [`settings`](Self::settings) for the plugin the `type` selects,
/// which parses it strictly — serde cannot combine `flatten` with `deny_unknown_fields`
/// (serde-rs/serde#1547), so this two-stage split is what keeps a typo anywhere in the block
/// failing loudly at startup.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(try_from = "toml::Table")]
pub struct SupervisorBlock {
    /// The plugin this block selects (the TOML key `type`), e.g. `"collector"` or `"command"`.
    pub kind: String,
    /// The Supervisor's name: the Agent's `service.instance.name` and its state directory name, so
    /// it follows the instance-name grammar of CLT-installed-service-and-layout. Must be unique
    /// across blocks.
    ///
    /// It is the operator's name for *this* Agent, never its type — that is
    /// [`service_name`](Self::service_name), which the grammar here could not spell anyway
    /// (CLT-client-measures): a reverse FQDN has dots, and this value is a path component on three
    /// operating systems.
    pub name: String,
    /// The Agent *type* this Supervisor presents as `service.name` — the Baseline's "reverse FQDN
    /// that uniquely identifies the Agent type" (CLT-client-measures). `None` falls back to the
    /// program's own file name. A Managed Process never overrides it: a type the process reports,
    /// such as the `dist.name` a Collector's `opampextension` states, is dropped with a warning
    /// naming this key.
    ///
    /// Set it where the file name is not the type — a Collector whose `dist.name` should be its
    /// type, every Foreign Agent — so a Selector can aim at what this Agent *is*
    /// (PKG-signed-packages-and-delivery).
    pub service_name: Option<String>,
    /// The Supervisor Endpoint's loopback port; `0` (the default) binds an ephemeral port. Pin
    /// it when the distributed configuration carries the `opampextension` pointing at it.
    pub endpoint_port: u16,
    /// Overrides the global `[supervisors] stop_timeout_secs` for this Supervisor: how long a
    /// graceful stop may take before the Managed Process is killed. `None` — the default — takes
    /// the global value.
    ///
    /// Only a kind that knows nothing about its agent may state it
    /// (CLT-plugins-act-through-the-core): how long an agent needs to shut down is a property of
    /// that agent, so a wrapped kind holds the value and the key is refused in its block.
    pub stop_timeout_secs: Option<u64>,
    /// Overrides the global `[supervisors] apply_grace_secs` for this Supervisor: how long a
    /// freshly (re)started Managed Process must survive before a received configuration is
    /// acknowledged `APPLIED`; exiting within the grace reports `FAILED` (the health-gated
    /// acknowledgement CLT-plugins-act-through-the-core names). `0` acknowledges on start. `None`
    /// takes the global value, and a wrapped kind refuses the key for the reason above.
    pub apply_grace_secs: Option<u64>,
    /// Overrides the global `[updates] retain_previous_secs` for this Supervisor
    /// (PKG-signed-packages-and-delivery): how long the version a successful update supersedes is
    /// kept before deletion. `None` — the default — takes the global value.
    pub retain_previous_secs: Option<u64>,
    /// Where the program sits *inside* a package that is a whole directory tree
    /// (PKG-signed-packages-and-delivery), e.g. `bin/fluent-bit`. `None` — the default — is the
    /// single-file package of PKG-signed-packages-and-delivery: one member, one file. Setting it is
    /// what asks for the tree to be unpacked whole.
    ///
    /// It never decides *whether* packages are taken; the written shape of `binary`/`command`
    /// still does that alone (CLT-plugins-act-through-the-core).
    pub program_path: Option<PathBuf>,
    /// The plugin-specific keys, handed over verbatim for the second-stage strict parse.
    pub settings: toml::Table,
}

/// The subdirectory of a Supervisor's own directory holding its Managed Process
/// (CLT-plugins-act-through-the-core).
///
/// Called `program` and not `bin` on purpose: it holds one file for a single-file package, and a
/// Foreign Agent's whole tree — an executable with the shared objects it loads — is unpacked under
/// the same root (PKG-signed-packages-and-delivery, in [`TREE_DIR`]), so no path on disk moved when
/// that arrived. A directory name is cheap; a layout migration on every host is not.
pub const PROGRAM_DIR: &str = "program";

/// The subdirectory of `program/` holding an unpacked package tree
/// (PKG-signed-packages-and-delivery), with the tree it replaced kept beside it under the same name
/// plus `.rollback`.
///
/// Two fixed names rather than a version directory and a pointer: it is the mechanism the
/// single-file swap already uses, a directory rename is atomic on every platform this Client runs
/// on, and nothing has to be reconciled after a crash halfway through an install. Which version is
/// in there is reported by the Agent, not spelled on disk.
pub const TREE_DIR: &str = "tree";

/// The extension a single program is staged under in `program/`, beside the live one, until its
/// swap renames it to the live name (PKG-signed-packages-and-delivery). What an install the
/// Client's stop cut short leaves under it is no installed program.
pub const STAGED_EXTENSION: &str = "staged";

/// The directory in `program/` a tree is unpacked in before one rename makes it the live
/// [`TREE_DIR`] (PKG-signed-packages-and-delivery). What an install the Client's stop cut short
/// leaves there is no installed program.
pub const STAGING_DIR: &str = ".staging";

/// The subdirectory a downloaded artifact is staged in, per Supervisor.
pub(crate) const PACKAGES_DIR: &str = "packages";

/// The default Supervisors' root in the state directory, where `supervisor_dir` names none.
const SUPERVISORS_DIR: &str = "supervisors";

/// What the Client keeps in its state directory under a name a Supervisor could carry, with what
/// it is: no Supervisor takes one of these names where `supervisor_dir` is the state directory
/// ([`ClientConfig::check_supervisor_dir`]). The rest of what is kept there has a `.` in its name,
/// which no Supervisor's name holds ([`parse_instance_name`]). Spelled here, in the core, and held
/// to the adapters' own constants by a test of `storage`.
pub(crate) const CLIENT_ENTRIES: [(&str, &str); 6] = [
    ("instance-uid", "the Client's own identity"),
    ("config", "the Client's own configuration entries"),
    (PACKAGES_DIR, "the staging of the Client's self-update"),
    ("logs", "the Client's default log directory"),
    ("gateway-packages", "the Gateway's package cache"),
    (SUPERVISORS_DIR, "the default Supervisors' root"),
];

/// Where a Supervisor's Managed Process lives — and, as the same fact, whether this Client may
/// replace it (CLT-plugins-act-through-the-core).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    /// What the process is spawned from, and what a package is installed over.
    ///
    /// Always inside this Supervisor's own `program/` directory (CLT-plugins-act-through-the-core):
    /// a Managed Process is always the fleet's. There is no `owned` flag beside this, because there
    /// is nothing for it to distinguish — every block that parses names a program this Client
    /// installs, so `AcceptsPackages` is a constant of this Client rather than a function of its
    /// configuration.
    pub path: PathBuf,
}

/// Resolves the program path of a `[[supervisor]]` block
/// (CLT-service-accounts-sysusers-network §24, as amended by
/// CLT-plugins-act-through-the-core).
///
/// `key` is the block's own name for it (`binary`, `command`) so the error names what the operator
/// wrote. **One shape** (CLT-plugins-act-through-the-core): a **bare file name**, resolving to
/// `<supervisor_dir>/program/<value>` — or `program/tree/<program_path>` for a multi-file package
/// (PKG-signed-packages-and-delivery) — a directory this Client creates and owns, so it may replace
/// what is in it. A bare name cannot escape that directory, which is why nothing here has to
/// sanitize a path.
///
/// Everything else is refused, and an **absolute path** gets its own message: it names a program on
/// the machine, so its refusal is the only notice an operator writing such a block will get and it
/// carries the whole explanation rather than a rule number.
///
/// # Errors
/// Returns an error for anything that is not a bare file name, naming the rule and the way across.
pub fn resolve_program(
    key: &str,
    value: &Path,
    program_path: Option<&Path>,
    supervisor_dir: &Path,
    name: &str,
) -> Result<Program, String> {
    // The machine's program, which this Client does not manage (CLT-plugins-act-through-the-core).
    // `has_root` rather than `is_absolute` so the Windows drive-relative form —
    // `\Program Files\otelcol\otelcol.exe`, no drive letter — folds into the same message: it is a
    // near-miss of the absolute form, and both have the same answer.
    if value.is_absolute() || value.has_root() {
        return Err(format!(
            "supervisor {name:?}: `{key} = {}` names a program on the machine, and this Client \
             manages only programs it installs. A program the fleet is to manage must reach the \
             host as a package: build or repack it, upload it as a Set, and name it here with a \
             bare file name — it then lives in this Supervisor's own directory, where an update \
             is a rename this Client can make. To keep the machine's copy instead, take the block \
             out and let whatever put the file there keep it.",
            value.display()
        ));
    }
    let mut components = value.components();
    let bare = matches!(components.next(), Some(std::path::Component::Normal(_)))
        && components.next().is_none();
    if bare {
        // With a tree the program is one file *inside* the unpacked package
        // (PKG-signed-packages-and-delivery), and the bare name above is what it always was: the
        // consent, readable in the file.
        let path = match program_path {
            Some(inside) => supervisor_dir.join(PROGRAM_DIR).join(TREE_DIR).join(inside),
            None => supervisor_dir.join(PROGRAM_DIR).join(value),
        };
        return Ok(Program { path });
    }
    Err(format!(
        "supervisor {name:?}: `{key} = {}` is not a bare file name — no path separator and no \
         `..`. The program lives in this Supervisor's own directory and is updated from \
         Server-offered packages; name the file, not a path to it",
        value.display()
    ))
}

/// A name validated against the intersection of the systemd-unit, launchd-label, Windows
/// service-name, and directory-name grammars (CLT-installed-service-and-layout).
///
/// It names no instance, since there is no instance flag (CLT-installed-service-and-layout §10): it
/// governs `[[supervisor]]` block names, and `build.rs` holds a second copy of the same rules for
/// `PRODUCT_NAME` — which cannot borrow this one, because a build script cannot depend on the crate
/// it builds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceName(String);

impl InstanceName {
    /// The validated name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for InstanceName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Windows reserved device names: legal under the grammar below, but invalid directory names on
/// Windows — an instance must be a directory everywhere. A config-map entry file name is held to
/// the same list (`storage::check_entry_names`).
pub(crate) const WINDOWS_RESERVED: [&str; 22] = [
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// The only way to build an [`InstanceName`]: validated against the grammar above. `pub` because
/// callers outside this module need to construct one and there is nothing else to do it with
/// (DEV-programs-run-on-tokio-axum widens visibility by need).
///
/// # Errors
/// Returns an error naming the rule the value breaks.
pub fn parse_instance_name(raw: &str) -> Result<InstanceName, String> {
    if raw.is_empty() || raw.len() > 32 {
        return Err("must be 1–32 characters".to_string());
    }
    if !raw
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err("only lowercase letters, digits, and '-' are allowed".to_string());
    }
    if raw.starts_with('-') || raw.ends_with('-') {
        return Err("must not start or end with '-'".to_string());
    }
    if WINDOWS_RESERVED.contains(&raw) {
        return Err(format!("{raw:?} is a reserved device name on Windows"));
    }
    Ok(InstanceName(raw.to_string()))
}

/// How the directory of a removed Supervisor is named while it is purged: beneath the Supervisors'
/// root, by a name no Supervisor can carry — it starts with a dot — so that a Supervisor added
/// again under the same name gets a fresh directory, whatever is still being removed from the old
/// one (PKG-versions-high-water-mark-floor §13).
pub(crate) const TOMBSTONE: &str = ".purge-";

/// How many digits a tombstone's nonce has at least: the nanoseconds since the Unix epoch, 16
/// lowercase hexadecimal digits at least, and a counter, one at least
/// ([`crate::reconfigure::tombstone_name`]).
pub(crate) const TOMBSTONE_NONCE: usize = 17;

/// How a tombstone an uninstall fills is named until it is full
/// (PKG-uninstall-explicit-until-put-back §9): no gathering of tombstones takes it, so none purges
/// it half filled. It is renamed to its tombstone name, with the same nonce, once full, and a start
/// renames one a crash left.
pub(crate) const BURYING: &str = ".burying-";

/// The Supervisor whose tombstone `name` is ([`crate::reconfigure::tombstone_name`]), or `None`
/// where it is none: its nonce is [`TOMBSTONE_NONCE`] lowercase hexadecimal digits at least, so a
/// directory an operator named alike — `.purge-backup-20241001` — is never taken for one.
pub(crate) fn tombstone_of(name: &str) -> Option<&str> {
    nonced(name.strip_prefix(TOMBSTONE)?)
}

/// The Supervisor whose tombstone `name` is while an uninstall fills it ([`BURYING`]), as
/// [`tombstone_of`] reads a tombstone's name.
pub(crate) fn burying_of(name: &str) -> Option<&str> {
    nonced(name.strip_prefix(BURYING)?)
}

/// The Supervisor of `<supervisor>-<nonce>`, the rest of a tombstone's name after its prefix.
fn nonced(rest: &str) -> Option<&str> {
    let (supervisor, nonce) = rest.rsplit_once('-')?;
    let nonce_ok = nonce.len() >= TOMBSTONE_NONCE
        && nonce
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    (nonce_ok && parse_instance_name(supervisor).is_ok()).then_some(supervisor)
}

impl TryFrom<toml::Table> for SupervisorBlock {
    type Error = String;

    fn try_from(mut table: toml::Table) -> Result<Self, String> {
        let kind = take_string(&mut table, "type")?
            .ok_or_else(|| "a [[supervisor]] block needs a `type`".to_string())?;
        let name = take_string(&mut table, "name")?
            .ok_or_else(|| "a [[supervisor]] block needs a `name`".to_string())?;
        parse_instance_name(&name).map_err(|e| format!("invalid supervisor name {name:?}: {e}"))?;
        // Deliberately not run through `parse_instance_name`: a type may be a reverse FQDN
        // (CLT-client-measures), which that grammar forbids. Only emptiness is refused — an empty
        // `service.name` would report "no type" as if it were one.
        let service_name = match take_string(&mut table, "service_name")
            .map_err(|e| format!("supervisor {name:?}: {e}"))?
        {
            Some(raw) if raw.trim().is_empty() => {
                return Err(format!(
                    "supervisor {name:?}: `service_name` must not be empty — leave it out to use \
                     the program's file name"
                ));
            }
            other => other,
        };
        let endpoint_port = match take_integer(&mut table, "endpoint_port")? {
            None => 0,
            Some(port) => u16::try_from(port)
                .map_err(|_| format!("supervisor {name:?}: endpoint_port {port} is not a port"))?,
        };
        let stop_timeout_secs = take_secs(&mut table, &name, "stop_timeout_secs")?;
        let apply_grace_secs = take_secs(&mut table, &name, "apply_grace_secs")?;
        let retain_previous_secs = take_secs(&mut table, &name, "retain_previous_secs")?;
        // Not a supervisor key (CLT-plugins-act-through-the-core §20), and refused by name rather
        // than left to the plugin's strict parse: a block carrying it expects a Client that takes
        // it, and what answers it is not another key but a different place entirely.
        if table.contains_key("attributes") {
            return Err(format!(
                "supervisor {name:?}: `[supervisor.attributes]` is no longer a supervisor key — a \
                 Server label tags this Agent from the fleet, keyed by its \
                 `instance_uid` and matched by the same Selectors; the Client-wide `[attributes]` \
                 still describe the host. Remove the table"
            ));
        }
        let program_path = match take_string(&mut table, "program_path")
            .map_err(|e| format!("supervisor {name:?}: {e}"))?
        {
            None => None,
            Some(raw) => Some(
                validate_program_path(&raw)
                    .map_err(|e| format!("supervisor {name:?}: `program_path = {raw:?}` {e}"))?,
            ),
        };
        // `package = "name"` would choose the artifact on the host, a decision that is the Server's
        // Selector's (PKG-signed-packages-and-delivery). Refuse it loudly rather than ignore a key
        // an operator believes in.
        if table.contains_key("package") {
            return Err(format!(
                "supervisor {name:?}: `package` is no longer a supervisor key — the Server \
                 decides which artifact this Agent receives, through the package's Selector \
                 (PUT /api/v1/packages/<name>/selector)"
            ));
        }
        // And `accepts_packages = true` would say *whether*, while the program's path says *where*
        // — two keys for one truth. CLT-plugins-act-through-the-core leaves one shape, so every
        // Supervisor accepts packages and the key would only be a way to disagree with a constant.
        if table.contains_key("accepts_packages") {
            return Err(format!(
                "supervisor {name:?}: `accepts_packages` is no longer a supervisor key — a \
                 program is named by a bare file name, so it lives in this Supervisor's own \
                 directory and is updated from Server-offered packages; there is no longer a \
                 second shape for the key to distinguish"
            ));
        }
        Ok(SupervisorBlock {
            kind,
            name,
            service_name,
            endpoint_port,
            stop_timeout_secs,
            apply_grace_secs,
            retain_previous_secs,
            program_path,
            settings: table,
        })
    }
}

/// Checks a `program_path` (PKG-signed-packages-and-delivery): a relative path inside the package,
/// and nothing that could reach outside it.
///
/// The same three refusals the archive sanitizer makes, made here instead — at startup, where the
/// operator is still looking at the file, rather than at rollout time on every matched host.
///
/// # Errors
/// Returns an error naming which rule the value breaks.
fn validate_program_path(raw: &str) -> Result<PathBuf, String> {
    use std::path::Component;
    let path = Path::new(raw);
    if raw.trim().is_empty() {
        return Err("names nothing".to_string());
    }
    for component in path.components() {
        match component {
            Component::Normal(_) => {}
            Component::CurDir => return Err("must not contain `.`".to_string()),
            Component::ParentDir => return Err("must not contain `..`".to_string()),
            Component::RootDir | Component::Prefix(_) => {
                return Err(
                    "must be relative — it names a path *inside* the package, not on the host"
                        .to_string(),
                )
            }
        }
    }
    Ok(path.to_path_buf())
}

fn take_string(table: &mut toml::Table, key: &str) -> Result<Option<String>, String> {
    match table.remove(key) {
        None => Ok(None),
        Some(toml::Value::String(s)) => Ok(Some(s)),
        Some(other) => Err(format!(
            "`{key}` must be a string, not {}",
            other.type_str()
        )),
    }
}

/// An optional duration in seconds, which a negative value cannot be.
fn take_secs(table: &mut toml::Table, name: &str, key: &str) -> Result<Option<u64>, String> {
    take_integer(table, key)?
        .map(|secs| {
            u64::try_from(secs)
                .map_err(|_| format!("supervisor {name:?}: {key} must not be negative"))
        })
        .transpose()
}

fn take_integer(table: &mut toml::Table, key: &str) -> Result<Option<i64>, String> {
    match table.remove(key) {
        None => Ok(None),
        Some(toml::Value::Integer(i)) => Ok(Some(i)),
        Some(other) => Err(format!(
            "`{key}` must be an integer, not {}",
            other.type_str()
        )),
    }
}

/// Keys whose values are secrets: `[packages]`'s `archive_key`, and the `bearer_token` and
/// `password` a leftover `[auth]` section may still hold — the Client ignores the section
/// (SEC-admission-bootstrap-ca-optional §3), but the file's text is reported as it stands, so its
/// values stay masked. Paths and public keys are not on the list — a path locates a secret, it is
/// not one, and the `verification_key` is the *public* half of the signing pair.
pub(crate) const SECRET_KEYS: &[&str] = &["bearer_token", "password", "archive_key"];

/// The `[packages]` block (PKG-signed-packages-and-delivery): how downloaded package artifacts are
/// verified, and whether this Client takes its own (CLT-self-update-one-lifecycle). Where they come
/// from is not configurable: always this Client's own Server origin
/// (PKG-signed-packages-and-delivery).
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackagesConfig {
    /// Consent for the Server to replace *this Client's* binary (CLT-self-update-one-lifecycle).
    /// **Absent means consent**: a Client the fleet cannot update has to be updated by hand on
    /// every host, which is the state fleet management exists to end. `false` withdraws it; the
    /// Supervisors' Agents still take their packages.
    ///
    /// The consent is narrowed to one package, the Client's own Agent type, and that name is not
    /// configurable: a package with an empty Selector reaches every Agent that accepts packages
    /// (PKG-signed-packages-and-delivery), so without the name the first fleet-wide Collector
    /// artifact would be installed over the Client. Whether the consent takes effect is decided by
    /// `verification_key`.
    #[serde(default = "default_self_update")]
    pub self_update: bool,
    /// Hex-encoded Ed25519 public key. Every offered package MUST carry a valid signature against
    /// it; without it this Client takes no packages at all, its own self-update included
    /// (PKG-signed-packages-and-delivery, CLT-self-update-one-lifecycle).
    pub verification_key: Option<String>,
    /// Hex-encoded ML-DSA-65 public key (SEC-post-quantum-hybrid §20). With it every offered
    /// package, this Client's own update included, must carry both an Ed25519 and an ML-DSA-65
    /// signature, and each must verify. Valid only beside `verification_key`. The Server never
    /// sets it.
    pub verification_key_ml_dsa: Option<String>,
    /// The key that opens an encrypted `.7z` package artifact (PKG-signed-packages-and-delivery).
    /// Unset means artifacts are expected unencrypted; an encrypted one then fails to install,
    /// naming this key.
    ///
    /// One secret for the fleet — a single archive serves every Agent. Locked against swap and
    /// wiped when it is dropped (SEC-client-secrets-kept-close).
    #[serde(default, deserialize_with = "secret")]
    pub archive_key: Option<crate::platform::locked::Locked<String>>,
    /// How long a new version of this Client has, from the switch, to be committed by a reply
    /// before it rolls back (CLT-self-update-one-lifecycle). The new version reads it
    /// from its own file. Zero would roll every update back at once, so it fails startup.
    #[serde(default = "default_probation_deadline_secs")]
    pub probation_deadline_secs: u64,
    /// How long after a rollback this Client asks the Server once more for the offer that rolled
    /// back (CLT-self-update-one-lifecycle §40). Zero turns the retry off.
    #[serde(default = "default_rollback_retry_secs")]
    pub rollback_retry_secs: u64,
}

/// A bootstrap identity as the Client holds it until it is enrolled: the key in a buffer locked
/// against swap and wiped when it is dropped (SEC-client-secrets-kept-close). Its `Debug`
/// names neither.
#[derive(Clone, PartialEq, Eq)]
pub struct HeldBootstrapIdentity {
    pub cert_pem: Vec<u8>,
    pub key_pem: crate::platform::locked::Locked<Vec<u8>>,
}

/// The key's buffer moves into the locked one; nothing is copied.
impl From<fleet_protocol::identity::BootstrapIdentity> for HeldBootstrapIdentity {
    fn from(identity: fleet_protocol::identity::BootstrapIdentity) -> Self {
        HeldBootstrapIdentity {
            cert_pem: identity.cert_pem,
            key_pem: crate::platform::locked::Locked::from_zeroizing(
                crate::platform::locked::SecretKind::BootstrapKey,
                identity.key_pem,
            ),
        }
    }
}

impl std::fmt::Debug for HeldBootstrapIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HeldBootstrapIdentity")
            .finish_non_exhaustive()
    }
}

/// Written by hand so that `archive_key` never reaches a log line: a derived `Debug` prints what a
/// `Zeroizing` buffer holds (SEC-client-secrets-kept-close).
impl std::fmt::Debug for PackagesConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PackagesConfig")
            .field("self_update", &self.self_update)
            .field("verification_key", &self.verification_key)
            .field("verification_key_ml_dsa", &self.verification_key_ml_dsa)
            .field(
                "archive_key",
                &self.archive_key.as_ref().map(|_| "<redacted>"),
            )
            .field("probation_deadline_secs", &self.probation_deadline_secs)
            .field("rollback_retry_secs", &self.rollback_retry_secs)
            .finish()
    }
}

/// A secret of the file, moved into a locked buffer as it is read
/// (SEC-client-secrets-kept-close); what `toml` holds while it parses is its own.
fn secret<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<crate::platform::locked::Locked<String>>, D::Error> {
    Option::<String>::deserialize(deserializer).map(|value| {
        value.map(|key| {
            crate::platform::locked::Locked::new(
                crate::platform::locked::SecretKind::ArchiveKey,
                key,
            )
        })
    })
}

/// `[attributes]`, each value a string, with every key of the `supervisor.` namespace refused by
/// name (CLT-client-measures §10). The namespace is refused however
/// TOML spells the key: quoted (`"supervisor.kind.x"`), dotted (`supervisor.kind.x`), or as the
/// sub-table `[attributes.supervisor]`. The last two reach here as a table under `supervisor`,
/// which a map of strings would refuse only as a type error that names neither the key nor the
/// rule.
fn operator_attributes<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, String>, D::Error> {
    use serde::de::Error;
    let raw = BTreeMap::<String, toml::Value>::deserialize(deserializer)?;
    let mut attributes = BTreeMap::new();
    for (key, value) in raw {
        let reserved = crate::supervisor::agent::SUPERVISOR_PREFIX
            .strip_suffix('.')
            .is_some_and(|word| key == word && value.is_table());
        if reserved || key.starts_with(crate::supervisor::agent::SUPERVISOR_PREFIX) {
            return Err(D::Error::custom(format!(
                "[attributes] {:?}: a key starting with `{}` is the Supervisor's own \
                 statement — the kinds this Client carries, the version of the Package a \
                 Supervisor installed — and cannot be configured. Remove the entry.",
                first_leaf(key, &value),
                crate::supervisor::agent::SUPERVISOR_PREFIX
            )));
        }
        // Which package signatures this Client requires is said by its keys, never by an
        // attribute (SEC-post-quantum-hybrid §22): set by hand, it would ask the Server for a
        // pair this Client cannot check, or claim a check it does not make.
        if first_leaf(key.clone(), &value) == fleet_protocol::package::SIGNATURE_ATTRIBUTE {
            return Err(D::Error::custom(format!(
                "[attributes] {:?}: the Client reports this key itself, from the keys it holds — \
                 set [packages] verification_key_ml_dsa beside verification_key to require both \
                 signatures. Remove the entry.",
                fleet_protocol::package::SIGNATURE_ATTRIBUTE
            )));
        }
        match value {
            toml::Value::String(text) => {
                attributes.insert(key, text);
            }
            other => {
                return Err(D::Error::custom(format!(
                    "[attributes] {key:?}: expected a string, found {}",
                    other.type_str()
                )))
            }
        }
    }
    Ok(attributes)
}

/// The dotted key of the first value beneath `key`, so a refusal names the entry as the file
/// wrote it: `supervisor.kind.x` rather than the table `supervisor` it sits in.
fn first_leaf(mut key: String, mut value: &toml::Value) -> String {
    while let Some((name, inner)) = value.as_table().and_then(|table| table.iter().next()) {
        key = format!("{key}.{name}");
        value = inner;
    }
    key
}

impl Default for PackagesConfig {
    fn default() -> Self {
        PackagesConfig {
            self_update: default_self_update(),
            verification_key: None,
            verification_key_ml_dsa: None,
            archive_key: None,
            probation_deadline_secs: default_probation_deadline_secs(),
            rollback_retry_secs: default_rollback_retry_secs(),
        }
    }
}

fn default_self_update() -> bool {
    true
}

fn default_probation_deadline_secs() -> u64 {
    1_800
}

fn default_rollback_retry_secs() -> u64 {
    21_600
}

/// The `[logging]` section (CLT-installed-service-and-layout): this Client's own log, on disk,
/// while it runs as a service.
///
/// It exists because the Windows SCM discards a service's stderr, so a Client installed there had
/// no readable log at all — and because the OTLP own-logs bridge (CLT-client-measures) needs a
/// Server that is already reachable, which is precisely what a startup failure is not. In the
/// foreground nothing is written: somebody is reading stderr there.
///
/// It is the machine's, never the Server's. A Server able to redirect or silence a Client's own log
/// could hide its own effects, so nothing here arrives over the wire. The one exception is a log
/// level, raised by an offer for `remote_level_secs` and never written here
/// (CLT-supervisor-set-and-log-level).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoggingConfig {
    /// Write the file at all. `false` is for an operator whose platform already collects stderr —
    /// systemd and launchd do — and who does not want the copy.
    #[serde(default = "default_logging_enabled")]
    pub enabled: bool,
    /// Where the file goes. Absent puts it in the instance's state directory, which survives an
    /// update and which `uninstall` deliberately does not delete (CLT-installed-service-and-layout)
    /// — the lifetime a log wants, since one that vanished with a failed install would be missing
    /// exactly when needed.
    pub dir: Option<PathBuf>,
    /// How many daily files to keep. The bound is not optional: `0` is refused at load rather than
    /// read as "keep everything", because unbounded is the setting that fills a disk on a host
    /// nobody is watching.
    #[serde(default = "default_log_keep_days")]
    pub keep: usize,
    /// The size at which a day's file goes on in its next part, `supervisor.<date>.<n>.log`
    /// (CLT-installed-service-and-layout §20). A Client in an error loop logs on every attempt,
    /// and a day bounded by time alone could fill the disk.
    #[serde(default = "default_log_max_file_bytes")]
    pub max_file_bytes: u64,
    /// The size of all the Client's log files beyond which the oldest are deleted, never the one
    /// being written (CLT-installed-service-and-layout §20).
    #[serde(default = "default_log_max_total_bytes")]
    pub max_total_bytes: u64,
    /// How long a log level the Server raised holds before the start level returns
    /// (CLT-supervisor-set-and-log-level §37). `0` is refused at load: a raise that never ends is
    /// the one this bound exists to prevent.
    #[serde(default = "default_remote_level_secs")]
    pub remote_level_secs: u64,
}

fn default_logging_enabled() -> bool {
    true
}

fn default_log_keep_days() -> usize {
    7
}

fn default_log_max_file_bytes() -> u64 {
    100 * 1024 * 1024
}

fn default_log_max_total_bytes() -> u64 {
    1024 * 1024 * 1024
}

fn default_remote_level_secs() -> u64 {
    3600
}

impl Default for LoggingConfig {
    fn default() -> Self {
        LoggingConfig {
            enabled: default_logging_enabled(),
            dir: None,
            keep: default_log_keep_days(),
            max_file_bytes: default_log_max_file_bytes(),
            max_total_bytes: default_log_max_total_bytes(),
            remote_level_secs: default_remote_level_secs(),
        }
    }
}

/// The `[supervisors]` section (CLT-plugins-act-through-the-core): the fleet's timing policy for
/// every Managed Process.
///
/// Global here, because these are decisions about *this deployment* — how long an operator is
/// willing to wait for a stop, how long a restart must hold before it counts as applied — and not
/// about one host. A wrapped kind overrides them where its agent's own behaviour demands it, and
/// nothing below that states them: a block of an unwrapped kind may, because there no kind exists
/// to hold the value.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SupervisorsConfig {
    /// How long a graceful stop may take before the Managed Process is killed.
    #[serde(default = "default_stop_timeout_secs")]
    pub stop_timeout_secs: u64,
    /// How long a freshly (re)started Managed Process must survive before a received
    /// configuration is acknowledged `APPLIED`; `0` acknowledges on start.
    #[serde(default = "default_apply_grace_secs")]
    pub apply_grace_secs: u64,
    /// The environment variables a Server-delivered block may set, each name exact or ending in
    /// `*` as a prefix (CLT-supervisor-set-and-log-level §5). Empty — the default — lets a
    /// delivered block keep only the environment its running block already has.
    #[serde(default)]
    pub delivered_env: Vec<String>,
    /// Whether a Server-delivered block may state `args` and `version_args` its running block does
    /// not already have (CLT-supervisor-set-and-log-level §5).
    #[serde(default)]
    pub delivered_args: bool,
    /// The Supervisors whose Agents neither declare nor act on remote configuration
    /// (CLT-supervisor-set-and-log-level), by name: each runs only on what the operator placed in
    /// its `config/` directory, and a delivered block brings it no `args`, `version_args` or `env`.
    /// Read from this file only — the Supervisor-set apply never writes this section.
    #[serde(default)]
    pub remote_config_disabled: Vec<String>,
    /// Whether the Server manages the set of `[[supervisor]]` blocks through the Client's own
    /// Agent (CLT-supervisor-set-and-log-level §1 and §21). `false` builds that Agent without
    /// remote configuration, and the blocks in this file are the operator's alone. Read from this
    /// file only, like the rest of the section.
    #[serde(default = "default_server_manages_set")]
    pub server_manages_set: bool,
}

fn default_server_manages_set() -> bool {
    true
}

impl Default for SupervisorsConfig {
    fn default() -> Self {
        SupervisorsConfig {
            stop_timeout_secs: default_stop_timeout_secs(),
            apply_grace_secs: default_apply_grace_secs(),
            delivered_env: Vec::new(),
            delivered_args: false,
            remote_config_disabled: Vec::new(),
            server_manages_set: default_server_manages_set(),
        }
    }
}

/// The `[updates]` section (PKG-signed-packages-and-delivery): how a Managed Process's package
/// updates behave once applied. Global here, overridable per `[[supervisor]]` block, the shape
/// `apply_grace_secs` already has.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdatesConfig {
    /// How long the version a successful update supersedes is kept before it is deleted, so an
    /// operator has a fallback window (PKG-signed-packages-and-delivery). `0` deletes it on
    /// success, with no fallback window. A per-Supervisor `retain_previous_secs` overrides this for
    /// one block.
    #[serde(default = "default_retain_previous_secs")]
    pub retain_previous_secs: u64,
}

fn default_retain_previous_secs() -> u64 {
    24 * 60 * 60 // one day
}

impl Default for UpdatesConfig {
    fn default() -> Self {
        UpdatesConfig {
            retain_previous_secs: default_retain_previous_secs(),
        }
    }
}

/// The `[gateway]` section (CLT-modes-and-gateway-bounds): the Client stands at a network boundary,
/// accepts OpAMP from other Clients, and folds them onto a small pool of upstream connections.
/// Present arms the mode; it composes with `[[supervisor]]` blocks on the same host, since the two
/// modes are orthogonal (CLT-modes-and-gateway-bounds).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GatewayConfig {
    /// Where the downstream OpAMP endpoint binds. No default: a Gateway that binds nothing is a
    /// configuration error, and loopback is the Supervisor Endpoint's job.
    pub listen: SocketAddr,
    /// The **cap** on upstream connections, not the count. The pool grows to it as Agents appear
    /// and never beyond, so a Gateway in front of three Agents holds three connections.
    #[serde(default = "default_upstream_connections")]
    pub upstream_connections: usize,
    /// The most `instance_uid`s one downstream host may bind, over all its connections
    /// (CLT-modes-and-gateway-bounds §15). It bounds the routing state one host can make this
    /// Gateway hold: a misbehaving or hostile downstream Client streaming reports under endless
    /// fabricated `instance_uid`s would otherwise grow the bindings and pool maps without limit.
    /// Generous for a nested Gateway carrying a real sub-fleet. Past the cap, a report for a *new*
    /// Agent takes the place of that host's least recently reported binding with neither a route
    /// nor an offer; without one it is dropped and logged. One downstream connection also carries
    /// no more Agents than this (CLT-modes-and-gateway-bounds §4); past it a report for a new Agent
    /// is dropped. `0` is refused at load.
    #[serde(default = "default_max_carried_agents")]
    pub max_carried_agents: usize,
    /// The most downstream connections this Gateway holds at once, counted from the accept until
    /// the connection closes (CLT-modes-and-gateway-bounds §32). A connection past it is
    /// answered `503` with a spread `Retry-After` and closed, up to a budget of answered ones past
    /// which it is closed on accept. `0` is refused at load.
    #[serde(default = "default_max_connections")]
    pub max_connections: usize,
    /// The most bytes of package artifacts this Gateway holds for the Agents behind it
    /// (PKG-signed-packages-and-delivery §45), under `<state_dir>/gateway-packages`. An artifact
    /// larger than this, or than `max_artifact_size_bytes`, is not cached and not delivered through
    /// the Gateway. `0` is refused at load.
    #[serde(default = "default_package_cache_bytes")]
    pub package_cache_bytes: u64,
    /// The bucket each downstream host is counted in (CLT-modes-and-gateway-bounds).
    #[serde(default)]
    pub rate_limit: GatewayRateLimitConfig,
    /// TLS for the downstream hop, required (CLT-modes-and-gateway-bounds). Mutual TLS is per hop:
    /// what this verifies is the Agents connecting *here*, and the identity presented *upstream* is
    /// the Client's own. An `Option` only so its absence can be named at load.
    pub tls: Option<GatewayTlsConfig>,
}

/// The `[gateway.rate_limit]` section (CLT-modes-and-gateway-bounds §29): the bucket of each
/// downstream host, sized as the Server sizes a host's (SEC-tls13-transports-bounded §41). Both
/// keys have a default, and neither is `0`: no value switches the limit off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct GatewayRateLimitConfig {
    /// Tokens a downstream host's bucket gains per second, continuously.
    pub messages_per_sec: u32,
    /// That bucket's capacity; a new bucket starts full.
    pub burst: u32,
}

impl Default for GatewayRateLimitConfig {
    fn default() -> Self {
        GatewayRateLimitConfig {
            messages_per_sec: 10,
            burst: 300,
        }
    }
}

impl GatewayRateLimitConfig {
    fn check(&self) -> Result<(), String> {
        for (key, value) in [
            ("messages_per_sec", self.messages_per_sec),
            ("burst", self.burst),
        ] {
            if value == 0 {
                return Err(format!(
                    "[gateway.rate_limit] {key} must be greater than zero — the limit is never \
                     switched off; raise it instead"
                ));
            }
        }
        Ok(())
    }
}

/// The downstream hop's TLS material (CLT-modes-and-gateway-bounds). Separate from the top-level
/// `[tls]`, which is about reaching the Server: this is about being reached.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GatewayTlsConfig {
    /// PEM certificate chain this Gateway presents to the Agents that connect to it.
    pub cert_file: PathBuf,
    /// PEM private key for it.
    pub key_file: PathBuf,
    /// PEM bundle a downstream Agent's client certificate must chain to, required
    /// (CLT-modes-and-gateway-bounds): a peer without one fails the handshake. An `Option` only so
    /// its absence can be named.
    pub client_ca_file: Option<PathBuf>,
    /// The public certificate of the Server's `[enrolment] bootstrap_ca_file`, optional
    /// (CLT-modes-and-gateway-bounds §18): a peer whose certificate chains to it alone passes the
    /// handshake as an enrolling peer, which may relay one plain-HTTP enrolment request and nothing
    /// else.
    #[serde(default)]
    pub bootstrap_ca_file: Option<PathBuf>,
}

impl GatewayConfig {
    /// Loud validation (DEV-programs-run-on-tokio-axum): a pool of zero would carry nothing, and
    /// the pool is a WebSocket pool — a polling upstream cannot carry the Server's pushes to the
    /// Agents behind it.
    fn check(&self, endpoint: &str) -> Result<(), String> {
        if self.upstream_connections == 0 {
            return Err("[gateway] upstream_connections must be at least 1".to_string());
        }
        if self.max_carried_agents == 0 {
            return Err(
                "[gateway] max_carried_agents must be at least 1 — it bounds routing state, not a \
                 switch"
                    .to_string(),
            );
        }
        if self.max_connections == 0 {
            return Err(
                "[gateway] max_connections must be at least 1 — it caps the downstream \
                 connections, and a Gateway that admits none carries nothing"
                    .to_string(),
            );
        }
        if self.package_cache_bytes == 0 {
            return Err(
                "[gateway] package_cache_bytes must be greater than zero — it bounds the package \
                 cache, not a switch"
                    .to_string(),
            );
        }
        self.rate_limit.check()?;
        if !endpoint.starts_with("ws://") && !endpoint.starts_with("wss://") {
            return Err(format!(
                "[gateway] needs a WebSocket endpoint upstream, and this Client's is {endpoint} — \
                 a polling connection cannot carry the Server's pushes to the Agents behind a \
                 Gateway"
            ));
        }
        // A Gateway admits Agents, so the downstream hop is mutual TLS 1.3 and nothing less — on
        // the loopback too (CLT-modes-and-gateway-bounds).
        match &self.tls {
            None => Err(
                "[gateway.tls] is required — a Gateway admits Agents over mutual TLS only; set \
                 cert_file, key_file and client_ca_file"
                    .to_string(),
            ),
            Some(tls) if tls.client_ca_file.is_none() => Err(
                "[gateway.tls] client_ca_file is required — every downstream Agent presents a \
                 certificate that chains to it"
                    .to_string(),
            ),
            Some(_) => Ok(()),
        }
    }
}

/// `[proxy]` (CLT-proxy-tunnel-in-fleet-transport §1, §4, §7).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProxyConfig {
    /// `http://<host>:<port>`, read when the file is: any other form fails the start, naming
    /// `[proxy] url`. Optional here only so that a section without it fails the start naming the
    /// key, rather than with the parser's words. Once the configuration is checked, it carries the
    /// no-proxy list; once the running Client has read the password, the credential too.
    #[serde(default, deserialize_with = "proxy_url")]
    pub url: Option<hivevm_transport::proxy::Proxy>,
    /// `[proxy] no_proxy`: the hosts and networks this Client connects to directly (§4).
    #[serde(default)]
    pub no_proxy: Option<Vec<String>>,
    /// `[proxy] username`: Basic, to a proxy on a loopback IP literal alone (§7).
    #[serde(default)]
    pub username: Option<String>,
    /// `[proxy] password_file`: the file whose first line is the Basic password (§7).
    #[serde(default)]
    pub password_file: Option<PathBuf>,
    /// An inline `password`, which is refused naming `password_file`: what it held is not kept.
    #[serde(default, rename = "password")]
    inline_password: Option<serde::de::IgnoredAny>,
    /// The password `password_file` holds, read by the running Client alone
    /// ([`ClientConfig::read_proxy_password`]), locked against swap and wiped when it is dropped
    /// (SEC-client-secrets-kept-close §5).
    #[serde(skip)]
    pub password: Option<crate::platform::locked::Locked<String>>,
}

impl ProxyConfig {
    /// Checks the section and sets the no-proxy list on the proxy: a section that names no
    /// proxy, a list without one, an inline password, half of Basic, or Basic to a proxy off the
    /// loopback fails the start, naming the key. It reads no file: a privileged step loads the
    /// configuration too, and never reads a file the service's account could have put a link at
    /// (CLT-service-accounts-sysusers-network §11).
    pub(crate) fn resolve(&mut self) -> Result<(), String> {
        let Some(proxy) = self.url.take() else {
            if self.no_proxy.is_some() {
                return Err(
                    "[proxy] no_proxy needs [proxy] url — the list names the hosts reached \
                     directly rather than through the proxy"
                        .to_string(),
                );
            }
            return Err(
                "[proxy] url is required — write url = \"http://<host>:<port>\", or drop the \
                 section to connect directly"
                    .to_string(),
            );
        };
        if self.inline_password.is_some() {
            return Err(
                "[proxy] password is not read — write the password into a file readable by this \
                 Client alone and name it in [proxy] password_file"
                    .to_string(),
            );
        }
        let proxy = match &self.no_proxy {
            Some(entries) => proxy
                .bypassing(entries)
                .map_err(|e| format!("[proxy] no_proxy: {e}"))?,
            None => proxy,
        };
        match (&self.username, &self.password_file) {
            (None, None) => {}
            (Some(_), None) => {
                return Err(
                    "[proxy] username needs [proxy] password_file, the file whose first line is \
                     the password"
                        .to_string(),
                )
            }
            (None, Some(_)) => {
                return Err("[proxy] password_file needs [proxy] username".to_string());
            }
            // The loopback rule and the username's form, with no password read.
            (Some(username), Some(_)) => {
                proxy
                    .clone()
                    .with_basic(username, "")
                    .map_err(|e| format!("[proxy] username: {e}"))?;
            }
        }
        self.url = Some(proxy);
        Ok(())
    }

    /// `[proxy]` from the proxy options of an install, checked as a loaded section is
    /// ([`ProxyConfig::resolve`]): `url`, the `no_proxy` entries, and Basic's `username` with its
    /// `password_file`. No file is read (CLT-proxy-tunnel-in-fleet-transport §10).
    ///
    /// # Errors
    /// Returns the refusal of the section, naming its key or entry.
    pub fn given(
        url: &str,
        no_proxy: &[String],
        basic: Option<(&str, &Path)>,
    ) -> Result<Self, String> {
        let mut section = ProxyConfig {
            url: Some(
                hivevm_transport::proxy::Proxy::parse(url.trim())
                    .map_err(|e| format!("[proxy] url: {e}"))?,
            ),
            no_proxy: (!no_proxy.is_empty()).then(|| no_proxy.to_vec()),
            username: basic.map(|(username, _)| username.to_string()),
            password_file: basic.map(|(_, file)| file.to_path_buf()),
            inline_password: None,
            password: None,
        };
        section.resolve()?;
        Ok(section)
    }

    /// Reads the password `password_file` names with `read`, which is handed the path and the
    /// most the file may hold, and sets it as [`ProxyConfig::take_password`] does; without
    /// `username`, or with the password already held, nothing. A privileged step passes a read
    /// that follows no link the service's account can place (CLT-service-accounts-sysusers-network
    /// §11).
    ///
    /// # Errors
    /// Returns an error naming `[proxy] password_file` when the file cannot be read, holds more
    /// than 4 KiB, is not UTF-8, or its first line is empty.
    pub fn read_password_by(
        &mut self,
        read: impl FnOnce(&Path, u64) -> std::io::Result<zeroize::Zeroizing<Vec<u8>>>,
    ) -> Result<(), String> {
        let (None, Some(_), Some(path)) = (&self.password, &self.username, &self.password_file)
        else {
            return Ok(());
        };
        let password = proxy_password(path, read(path, PROXY_PASSWORD_LIMIT))?;
        self.take_password(password)
    }

    /// Holds `password` in the locked buffer and sets Basic of `username` and it on the proxy:
    /// the password `password_file` holds, already read; without `username` or `url`, nothing.
    ///
    /// # Errors
    /// Returns an error naming the keys when the proxy refuses the credential.
    pub fn take_password(&mut self, password: zeroize::Zeroizing<String>) -> Result<(), String> {
        let Some(username) = &self.username else {
            return Ok(());
        };
        let Some(proxy) = self.url.take() else {
            return Ok(());
        };
        let password = crate::platform::locked::Locked::from_zeroizing(
            crate::platform::locked::SecretKind::ProxyPassword,
            password,
        );
        let proxy = proxy
            .with_basic(username, &password)
            .map_err(|e| format!("[proxy] username or password_file: {e}"))?;
        self.password = Some(password);
        self.url = Some(proxy);
        Ok(())
    }
}

/// The most a `[proxy] password_file` may hold.
const PROXY_PASSWORD_LIMIT: u64 = 4096;

/// The password `[proxy] password_file` holds, from what `read` read of it: its first line,
/// without its `\n` or `\r\n` and without a leading UTF-8 byte order mark, in a buffer wiped when
/// it is dropped. A failed read, one that is
/// not UTF-8, or one with an empty first line is refused, naming the key.
fn proxy_password(
    path: &Path,
    read: std::io::Result<zeroize::Zeroizing<Vec<u8>>>,
) -> Result<zeroize::Zeroizing<String>, String> {
    let named = |why: &str| format!("[proxy] password_file {}: {why}", path.display());
    let bytes = read.map_err(|e| named(&e.to_string()))?;
    let text = std::str::from_utf8(&bytes).map_err(|_| named("not UTF-8 text"))?;
    // A byte order mark an editor wrote is no part of the password, as `install.ps1` reads it.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let line = text.split('\n').next().unwrap_or_default();
    let line = line.strip_suffix('\r').unwrap_or(line);
    if line.is_empty() {
        return Err(named("its first line is empty"));
    }
    Ok(zeroize::Zeroizing::new(line.to_string()))
}

/// Reads `[proxy] url` through `hivevm-transport`'s grammar, naming the key in a refusal.
fn proxy_url<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<hivevm_transport::proxy::Proxy>, D::Error> {
    let url = String::deserialize(deserializer)?;
    hivevm_transport::proxy::Proxy::parse(&url)
        .map(Some)
        .map_err(|e| serde::de::Error::custom(format!("[proxy] url: {e}")))
}

/// `[enrolment]` (SEC-enrolment-bootstrap-or-token §31): a host enrols by an enrolment token rather
/// than a bootstrap identity.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnrolmentConfig {
    /// `[enrolment] token_file`: the file whose first line is the token, `ofe1.<id>.<secret>`.
    /// Read only by the running Client while it is not enrolled, and deleted once it connected
    /// with its issued certificate.
    pub token_file: Option<PathBuf>,
    /// `[enrolment] endpoint`: the Server's enrolment listener, `wss://` or `https://`, the one
    /// place the token is sent.
    pub endpoint: Option<String>,
    /// The token `token_file` holds, read by the running Client alone
    /// ([`ClientConfig::read_enrolment_token`]), locked against swap and wiped when it is dropped
    /// (SEC-client-secrets-kept-close §5).
    #[serde(skip)]
    pub token: Option<crate::platform::locked::Locked<String>>,
}

/// The most an enrolment token file may hold (SEC-enrolment-bootstrap-or-token §31).
pub const ENROLMENT_TOKEN_LIMIT: u64 = 256;

/// The name of the copy of the enrolment token an install writes into the state directory
/// (SEC-enrolment-bootstrap-or-token §31).
pub const ENROLMENT_TOKEN_FILE: &str = "enrolment-token";

impl EnrolmentConfig {
    /// Checks the section: `token_file` and `endpoint` stand together, the endpoint is held to the
    /// transport rule (SEC-tls13-transports-bounded), and a token never stands beside a
    /// bootstrap pair. It reads no file: a privileged step loads the configuration too
    /// (CLT-service-accounts-sysusers-network §11).
    fn check(&self, tls: Option<&TlsConfig>) -> Result<(), String> {
        let endpoint = match (&self.token_file, &self.endpoint) {
            (Some(_), Some(endpoint)) => endpoint,
            (None, _) => {
                return Err(
                    "[enrolment] token_file is required — the file whose first line is the \
                     enrolment token; drop the section to enrol with a bootstrap certificate"
                        .to_string(),
                )
            }
            (Some(_), None) => {
                return Err(
                    "[enrolment] endpoint is required beside token_file — the Server's \
                     enrolment listener, wss://<host>:<port>/v1/opamp or https://…"
                        .to_string(),
                )
            }
        };
        check_enrolment_endpoint(endpoint)?;
        if tls.is_some_and(|tls| tls.cert_file.is_some() || tls.key_file.is_some()) {
            return Err(
                "[enrolment] token_file and [tls] cert_file and key_file name two ways in — \
                 enrol with the token or with the bootstrap certificate, and remove the other"
                    .to_string(),
            );
        }
        Ok(())
    }
}

/// Holds an enrolment endpoint to the rule of the Client's own endpoint
/// (SEC-tls13-transports-bounded): `wss://` or `https://`, plaintext on a loopback IP
/// literal alone, naming `[enrolment] endpoint`.
///
/// # Errors
/// Returns the refusal, naming the key.
pub fn check_enrolment_endpoint(endpoint: &str) -> Result<(), String> {
    hivevm_transport::loopback::check_url(endpoint).map_err(|e| format!("[enrolment] endpoint {e}"))
}

/// The enrolment token `bytes` holds, read from `path`: its first line, without its line ending
/// and without a leading UTF-8 byte order mark, of the form `ofe1.<id>.<secret>` in visible
/// ASCII. The token itself never appears in an error, which names the file.
///
/// # Errors
/// Returns an error naming `[enrolment] token_file` and the file when it holds no token.
pub fn enrolment_token_in(path: &Path, bytes: &[u8]) -> Result<zeroize::Zeroizing<String>, String> {
    let named = |why: &str| format!("[enrolment] token_file {}: {why}", path.display());
    let text = std::str::from_utf8(bytes).map_err(|_| named("not UTF-8 text"))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let line = text.split('\n').next().unwrap_or_default();
    let line = line.strip_suffix('\r').unwrap_or(line).trim();
    if fleet_protocol::enrolment_token::parts(line).is_none() {
        return Err(named(
            "its first line is no enrolment token (ofe1.<id>.<secret>)",
        ));
    }
    if !line.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(named("the token holds a character no token has"));
    }
    Ok(zeroize::Zeroizing::new(line.to_string()))
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TlsConfig {
    /// PEM CA bundle that *replaces* the built-in webpki roots — the self-signed-deployment case.
    /// Optional, so a `[tls]` section can carry a client identity alone and keep the public roots.
    pub ca_file: Option<PathBuf>,
    /// PEM client certificate chain this Client presents (SEC-admission-bootstrap-ca-optional), for
    /// a fleet whose Server demands mutual TLS. Together with [`key_file`](Self::key_file), and
    /// useless without it.
    ///
    /// This is the operator-provisioned identity, including the **bootstrap certificate** a host
    /// enrols with. An identity the Server issued outranks it: the Client stores that one in its
    /// state directory and prefers it, exactly as persisted connection settings outrank the
    /// endpoint written here (SEC-connection-settings-never-plaintext). Deleting the stored pair
    /// falls back to this one.
    pub cert_file: Option<PathBuf>,
    /// PEM private key for [`cert_file`](Self::cert_file). Never leaves the host.
    pub key_file: Option<PathBuf>,
}

impl TlsConfig {
    /// Loud validation (DEV-programs-run-on-tokio-axum): half an identity is a configuration error,
    /// not a fallback to none — a Server demanding mutual TLS would refuse the connection with no
    /// hint why.
    fn check(&self) -> Result<(), String> {
        match (&self.cert_file, &self.key_file) {
            (Some(_), None) => Err("[tls] cert_file needs key_file beside it".to_string()),
            (None, Some(_)) => Err("[tls] key_file needs cert_file beside it".to_string()),
            _ => Ok(()),
        }
    }
}

/// The transport the endpoint's scheme selects (SEC-tls13-transports-bounded).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportKind {
    WebSocket,
    Http,
}

fn default_endpoint() -> String {
    // The Baseline's default port and path, over TLS: the Agent plane serves nothing else
    // (SEC-tls13-transports-bounded).
    "wss://127.0.0.1:4320/v1/opamp".to_string()
}

fn default_name() -> String {
    // A *display* name, and deliberately not the program's own (CLT-installed-service-and-layout):
    // this key is the one place an operator says which Client this is, and a default that reads
    // exactly like the Agent type would put the same word in both columns of the fleet view — the
    // collapse CLT-client-measures ended. Spelled as a person would write it, spaces and capitals
    // included:
    // nothing resolves a path or a service from it, the grammar of CLT-installed-service-and-layout
    // governs the `--instance` and the `[[supervisor]]` block names instead, and the questionnaire
    // asks for this one first (SEC-enrolment-bootstrap-or-token) so that a fleet is told apart by
    // names somebody chose.
    "Supervisor Agent".to_string()
}

fn default_poll_interval_secs() -> u64 {
    30
}

fn default_heartbeat_interval_secs() -> u64 {
    // The Baseline: "The interval between the heartbeats SHOULD be 30 seconds".
    30
}

/// The pool cap when none is configured — the OpAMP Gateway Extension's default
/// (CLT-modes-and-gateway-bounds). It is a ceiling, not a cost: connections are opened as Agents
/// appear.
fn default_upstream_connections() -> usize {
    10
}

/// Generous enough for a nested Gateway carrying a real sub-fleet, small enough that a single
/// hostile connection cannot grow the routing maps without bound.
fn default_max_carried_agents() -> usize {
    10_000
}

/// The Server's Agent plane holds as many: a site behind one Gateway is a fleet of its own
/// (CLT-modes-and-gateway-bounds §32).
fn default_max_connections() -> usize {
    10_000
}

/// Ten gibibytes: room for a handful of releases of a large Agent across a few Platforms, which is
/// what one rollout behind a Gateway asks for (PKG-signed-packages-and-delivery §45).
fn default_package_cache_bytes() -> u64 {
    10 * 1024 * 1024 * 1024
}

fn default_state_dir() -> PathBuf {
    PathBuf::from("client-state")
}

fn default_max_message_size() -> usize {
    hivevm_opamp::frame::DEFAULT_MAX_MESSAGE_SIZE
}

/// One gibibyte — the Server's own `DEFAULT_MAX_PACKAGE_SIZE`. A Server that will not store a
/// larger artifact never offers one, so the two ends agree by default.
fn default_max_artifact_size() -> u64 {
    1 << 30
}

fn default_stop_timeout_secs() -> u64 {
    10
}

fn default_apply_grace_secs() -> u64 {
    3
}

impl Default for ClientConfig {
    fn default() -> Self {
        ClientConfig {
            supervisor_defaults: SupervisorsConfig::default(),
            endpoint: default_endpoint(),
            name: default_name(),
            logging: LoggingConfig::default(),
            updates: UpdatesConfig::default(),
            service_namespace: None,
            poll_interval_secs: default_poll_interval_secs(),
            heartbeat_interval_secs: default_heartbeat_interval_secs(),
            state_dir: default_state_dir(),
            supervisor_dir: None,
            attributes: BTreeMap::new(),
            gateway: None,
            tls: None,
            proxy: None,
            enrolment: None,
            leftover_auth: None,
            packages: None,
            package_key: None,
            package_key_ml_dsa: None,
            source: None,
            path: None,
            state_dir_as_written: default_state_dir(),
            bootstrap_identity: None,
            ca_pem: None,
            process_account_group: None,
            max_message_size_bytes: default_max_message_size(),
            max_artifact_size_bytes: default_max_artifact_size(),
            supervisors: Vec::new(),
        }
    }
}

impl ClientConfig {
    /// The package this Client consents to be replaced by — its own Agent type, the one name that
    /// can legitimately carry it — or `None` when `[packages] self_update = false` withdraws the
    /// consent (CLT-self-update-one-lifecycle). An absent key or section is consent.
    #[must_use]
    pub fn self_update_package(&self) -> Option<&'static str> {
        self.packages
            .as_ref()
            .is_none_or(|p| p.self_update)
            .then_some(crate::supervisor::agent::CLIENT_AGENT_TYPE)
    }

    /// How long a version on probation has from the switch to be committed
    /// (CLT-self-update-one-lifecycle §28): `[packages] probation_deadline_secs`, 30
    /// minutes when the key or the section is absent.
    #[must_use]
    pub fn probation_deadline(&self) -> std::time::Duration {
        std::time::Duration::from_secs(
            self.packages
                .as_ref()
                .map_or_else(default_probation_deadline_secs, |p| {
                    p.probation_deadline_secs
                }),
        )
    }

    /// How long after a rollback the Client asks the Server once more for the offer that rolled
    /// back (CLT-self-update-one-lifecycle §40): `[packages] rollback_retry_secs`, six hours
    /// when the key or the section is absent. `None` when the key is `0`, which turns the retry
    /// off.
    #[must_use]
    pub fn rollback_retry(&self) -> Option<std::time::Duration> {
        let secs = self
            .packages
            .as_ref()
            .map_or_else(default_rollback_retry_secs, |p| p.rollback_retry_secs);
        (secs > 0).then(|| std::time::Duration::from_secs(secs))
    }

    /// The one HTTP proxy of `[proxy]`, with its no-proxy list and its credential once the
    /// configuration is checked; `None` connects directly (CLT-proxy-tunnel-in-fleet-transport
    /// §1). Every connection this Client opens off the loopback takes it (§2).
    #[must_use]
    pub fn http_proxy(&self) -> Option<&hivevm_transport::proxy::Proxy> {
        self.proxy.as_ref().and_then(|proxy| proxy.url.as_ref())
    }

    /// `[enrolment] token_file`, where the section names one (SEC-enrolment-bootstrap-or-token
    /// §31).
    #[must_use]
    pub fn enrolment_token_file(&self) -> Option<&Path> {
        self.enrolment.as_ref()?.token_file.as_deref()
    }

    /// The enrolment listener and the token this Client sends it, while it holds no certificate
    /// the Server issued and has read a token (SEC-enrolment-bootstrap-or-token §31); `None` else.
    #[must_use]
    pub fn enrolling_by_token(&self) -> Option<(&str, &crate::platform::locked::Locked<String>)> {
        if self.is_enrolled() {
            return None;
        }
        let enrolment = self.enrolment.as_ref()?;
        Some((enrolment.endpoint.as_deref()?, enrolment.token.as_ref()?))
    }

    /// Checks a configuration as it was read from `path`: every rule a file must meet before
    /// anything starts, so a bad value fails startup rather than the first use of it. `path` only
    /// names the file in the error.
    ///
    /// `ml_dsa_65` is whether the build carries ML-DSA-65, as `hivevm_pki::ml_dsa::available`
    /// answers (SEC-post-quantum-hybrid §5). `with_causes` is the program's printer of a library's
    /// error, [`crate::error::with_causes`], which the caller hands in: this module is core and
    /// `error` an adapter, so the core names no adapter (DEV-ports-and-adapters).
    ///
    /// # Errors
    /// Returns the first rule the configuration breaks, naming the file.
    pub fn checked(
        self,
        path: &Path,
        ml_dsa_65: bool,
        with_causes: fn(&(dyn std::error::Error + 'static)) -> String,
    ) -> Result<Self, String> {
        let mut config = self;
        config.check_supervisor_names()?;
        // A name no block can ever carry would switch nothing off, silently
        // (CLT-supervisor-set-and-log-level §29).
        for name in &config.supervisor_defaults.remote_config_disabled {
            parse_instance_name(name).map_err(|e| {
                format!(
                    "{}: [supervisors] remote_config_disabled: {name:?} is not a supervisor \
                     name: {e}",
                    path.display()
                )
            })?;
        }
        // Plaintext is for the loopback alone, and refused rather than warned about
        // (SEC-tls13-transports-bounded).
        config
            .transport()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if let Some(tls) = &config.tls {
            tls.check()
                .map_err(|e| format!("{}: {e}", path.display()))?;
        }
        if let Some(proxy) = &mut config.proxy {
            proxy
                .resolve()
                .map_err(|e| format!("{}: {e}", path.display()))?;
        }
        // A token and a bootstrap pair are two ways in, and the token goes to the enrolment
        // listener alone, held to the transport rule (SEC-enrolment-bootstrap-or-token §31).
        if let Some(enrolment) = &config.enrolment {
            enrolment
                .check(config.tls.as_ref())
                .map_err(|e| format!("{}: {e}", path.display()))?;
        }
        // A deadline of zero would roll every update back at its first start
        // (CLT-self-update-one-lifecycle §28).
        if config
            .packages
            .as_ref()
            .is_some_and(|p| p.probation_deadline_secs == 0)
        {
            return Err(format!(
                "{}: [packages] probation_deadline_secs must be at least 1 — it is how long a new \
                 Client version has to reach the Server before it rolls back",
                path.display()
            ));
        }
        if let Some(gateway) = &config.gateway {
            gateway
                .check(&config.endpoint)
                .map_err(|e| format!("{}: {e}", path.display()))?;
        }
        // Decode the package verification key once — a malformed key must fail startup, not the
        // first package offer.
        if let Some(key_hex) = config
            .packages
            .as_ref()
            .and_then(|p| p.verification_key.as_ref())
        {
            let key = hex::decode(key_hex).map_err(|e| {
                format!(
                    "{}: [packages].verification_key is not valid hex: {e}",
                    path.display()
                )
            })?;
            config.package_key = Some(key);
        }
        // The ML-DSA-65 key is decoded at load too, and only stands beside the Ed25519 one: alone
        // it would say both signatures are required where no package is taken at all
        // (SEC-post-quantum-hybrid §20).
        if let Some(key_hex) = config
            .packages
            .as_ref()
            .and_then(|p| p.verification_key_ml_dsa.as_ref())
        {
            // A build without ML-DSA cannot check the second signature, and a host that names
            // the key must not take a package on Ed25519 alone (SEC-post-quantum-hybrid §29).
            if !ml_dsa_65 {
                return Err(format!(
                    "{}: [packages].verification_key_ml_dsa is set, and this Client is built \
                     without the post-quantum feature, so it cannot check an ML-DSA-65 \
                     signature — install a release build, build with --features post-quantum, \
                     or remove the key",
                    path.display()
                ));
            }
            if config.package_key.is_none() {
                return Err(format!(
                    "{}: [packages].verification_key_ml_dsa is set without \
                     [packages].verification_key — the ML-DSA-65 key is required beside the \
                     Ed25519 one, never in its place",
                    path.display()
                ));
            }
            let key = fleet_protocol::package::ml_dsa_public_key(key_hex).map_err(|e| {
                format!(
                    "{}: [packages].verification_key_ml_dsa is not an ML-DSA-65 public key: {}",
                    path.display(),
                    with_causes(&e)
                )
            })?;
            config.package_key_ml_dsa = Some(key);
        }
        // A limit of zero would refuse every message, and the Baseline knows no "unlimited": the
        // limit is mandatory, so a value that cannot carry a message fails startup.
        if config.max_message_size_bytes == 0 {
            return Err(format!(
                "{}: max_message_size_bytes must be greater than zero",
                path.display()
            ));
        }
        // A ceiling of zero would refuse every artifact; like the message limit it is a bound, not
        // a switch, so a value that cannot carry a download fails startup rather than silently
        // rejecting every package.
        if config.max_artifact_size_bytes == 0 {
            return Err(format!(
                "{}: max_artifact_size_bytes must be greater than zero",
                path.display()
            ));
        }
        // The retention bound is not optional (CLT-installed-service-and-layout). Elsewhere a zero
        // often means "no limit"; here that is the one setting that fills a disk on a host nobody
        // is watching, so it fails startup instead of being reachable by typing a digit.
        if config.logging.enabled && config.logging.keep == 0 {
            return Err(format!(
                "{}: [logging] keep must be at least 1 — it is a retention bound, not a switch; \
                 set enabled = false to write no log at all",
                path.display()
            ));
        }
        // A raised level falls back by itself, and a time of zero would be no time at all
        // (CLT-supervisor-set-and-log-level §37).
        if config.logging.remote_level_secs == 0 {
            return Err(format!(
                "{}: [logging] remote_level_secs must be greater than zero — it bounds how long \
                 a level the Server raised holds",
                path.display()
            ));
        }
        // The size bounds are no more optional than the days (CLT-installed-service-and-layout
        // §20), and a total below one file would delete each part as it fills.
        if config.logging.enabled {
            let logging = &config.logging;
            if logging.max_file_bytes == 0 || logging.max_total_bytes == 0 {
                return Err(format!(
                    "{}: [logging] max_file_bytes and max_total_bytes must be greater than zero \
                     — they are bounds, not switches; set enabled = false to write no log at all",
                    path.display()
                ));
            }
            if logging.max_total_bytes < logging.max_file_bytes {
                return Err(format!(
                    "{}: [logging] max_total_bytes ({}) must not be below max_file_bytes ({})",
                    path.display(),
                    logging.max_total_bytes,
                    logging.max_file_bytes
                ));
            }
        }
        Ok(config)
    }

    /// The Ed25519 public key package signatures are verified against
    /// (PKG-signed-packages-and-delivery), or `None`.
    pub fn package_key(&self) -> Option<&[u8]> {
        self.package_key.as_deref()
    }

    /// The ML-DSA-65 public key the second half of a package signature pair is verified against
    /// (SEC-post-quantum-hybrid §20), or `None`. With it, a package needs both signatures.
    pub fn package_key_ml_dsa(&self) -> Option<&[u8]> {
        self.package_key_ml_dsa.as_deref()
    }

    /// The CA bundle that replaces the built-in roots, when one is configured
    /// (SEC-tls13-transports-bounded).
    pub fn ca_file(&self) -> Option<&Path> {
        self.tls.as_ref()?.ca_file.as_deref()
    }

    /// The root the per-Supervisor directories sit under (CLT-plugins-act-through-the-core) —
    /// `supervisor_dir` when the operator set one, and `<state_dir>/supervisors` when they did not.
    #[must_use]
    pub fn supervisors_root(&self) -> PathBuf {
        self.supervisor_dir
            .clone()
            .unwrap_or_else(|| self.state_dir.join(SUPERVISORS_DIR))
    }

    /// Checks that the directory of the Supervisor `name` is none of the Client's own: not the
    /// state directory or one that holds it, and, where `supervisor_dir` is the state directory
    /// itself, none of the entries the Client keeps there ([`CLIENT_ENTRIES`]). A Supervisor
    /// there would share that entry with the process account's group, and its purge would delete
    /// it — a Supervisor named `logs` the Client's log, one named `instance-uid` its identity.
    ///
    /// # Errors
    /// Returns the reason, naming the Supervisor and the entry its directory would be.
    pub fn check_supervisor_dir(&self, name: &str) -> Result<(), String> {
        let dir = self.supervisor_dir(name);
        if self.state_dir.starts_with(&dir) {
            return Err(format!(
                "supervisor {name:?}: its directory {} would be the state directory or hold it; \
                 choose another name",
                dir.display()
            ));
        }
        if self.supervisors_root() == self.state_dir {
            if let Some((_, what)) = CLIENT_ENTRIES.iter().find(|(entry, _)| *entry == name) {
                return Err(format!(
                    "supervisor {name:?}: its directory {} would be {what}, which the Client keeps \
                     in the state directory that supervisor_dir names too; choose another name",
                    dir.display()
                ));
            }
        }
        Ok(())
    }

    /// One Supervisor's own directory: its state, its `program/`, and its package staging, under
    /// a single root the operator can place (CLT-plugins-act-through-the-core).
    #[must_use]
    pub fn supervisor_dir(&self, name: &str) -> PathBuf {
        self.supervisors_root().join(name)
    }

    /// Where the artifact offered to an Agent is staged, by the name of the Supervisor behind it —
    /// `None` for the Client's own Agent. Inside that Supervisor's own directory, so that the
    /// install which follows is a rename within one filesystem instead of a copy across two
    /// (CLT-plugins-act-through-the-core); the Client's own Agent stages under `state_dir`, beside
    /// the versions a self-update writes (CLT-self-update-one-lifecycle). Keyed by name rather than
    /// by Engine index because the Agent set can change at runtime
    /// (CLT-plugins-act-through-the-core), which is exactly when an index stops naming a block.
    #[must_use]
    pub fn staging_dir_for(&self, supervisor: Option<&str>) -> PathBuf {
        match supervisor {
            Some(name) => self.supervisor_dir(name).join(PACKAGES_DIR),
            None => self.state_dir.join(PACKAGES_DIR),
        }
    }

    /// Whether the operator switched remote configuration off for the Supervisor `name`
    /// (CLT-supervisor-set-and-log-level).
    #[must_use]
    pub fn remote_config_disabled(&self, name: &str) -> bool {
        self.supervisor_defaults
            .remote_config_disabled
            .iter()
            .any(|listed| listed == name)
    }

    /// Whether the Server manages this Client's Supervisor set
    /// (CLT-supervisor-set-and-log-level §21).
    #[must_use]
    pub fn server_manages_set(&self) -> bool {
        self.supervisor_defaults.server_manages_set
    }

    /// Supervisor names key state directories and Agent identities — a duplicate would silently
    /// merge two Supervisors into one.
    fn check_supervisor_names(&self) -> Result<(), String> {
        let mut seen = std::collections::HashSet::new();
        for block in &self.supervisors {
            if !seen.insert(block.name.as_str()) {
                return Err(format!("duplicate supervisor name {:?}", block.name));
            }
        }
        Ok(())
    }

    /// The operator-defined attributes one Agent reports (SRV-configurations-compose-one-map): the
    /// machine-level table, with a Supervisor's own entries merged over it per key.
    pub fn agent_attributes(&self, block: Option<&SupervisorBlock>) -> BTreeMap<String, String> {
        // The block half is gone (CLT-plugins-act-through-the-core): tagging one Agent among
        // several is a Server label's job, which does it from the fleet and takes effect at once.
        // The parameter stays because the two call sites still differ in nothing else, and a future
        // per-block statement would land here.
        let _ = block;
        self.attributes.clone()
    }

    /// The one startup notice a leftover `[auth]` section earns
    /// (SEC-admission-bootstrap-ca-optional §3), or `None` when the file has none. The section is
    /// ignored and nothing from it is sent; it is not a reason to refuse the file, since a Client
    /// the Server updated must keep connecting.
    #[must_use]
    pub fn leftover_auth_notice(&self) -> Option<&'static str> {
        self.leftover_auth.is_some().then_some(
            "[auth] is ignored: the Server admits this Client by its client certificate alone, \
             and nothing from the section is sent — it can be deleted from the file",
        )
    }

    /// The transport the endpoint names, held to the specification's rule: `wss://` or `https://`,
    /// and `ws://` or `http://` only to `127.0.0.1` or `::1` (SEC-tls13-transports-bounded).
    pub fn transport(&self) -> Result<TransportKind, String> {
        hivevm_transport::loopback::check_url(&self.endpoint)
            .map_err(|e| format!("endpoint {e}"))?;
        match self.endpoint.split("://").next() {
            Some("ws") | Some("wss") => Ok(TransportKind::WebSocket),
            _ => Ok(TransportKind::Http),
        }
    }
}

#[cfg(test)]
mod tests {

    /// The fixed example of a token reads as the token a token file holds
    /// (DEV-libraries-packaged-before-published §16).
    /// Verifies: DEV-libraries-packaged-before-published, SEC-enrolment-bootstrap-or-token
    #[test]
    fn the_fixed_example_of_a_token_is_a_token_file() {
        let example: &[u8] = include_bytes!("../../../fleet-protocol/examples/enrolment-token.txt");
        let held = super::enrolment_token_in(std::path::Path::new("token"), example)
            .expect("the example reads");
        assert_eq!(held.as_bytes(), example);
    }

    /// The archive key never shows in the configuration's `Debug`, the form a `?config` field of a
    /// log line takes (SEC-client-secrets-kept-close). Whether a key is set still shows.
    /// Verifies: SEC-client-secrets-kept-close
    #[test]
    fn the_archive_key_is_redacted_in_debug() {
        let config: super::ClientConfig =
            toml::from_str("[packages]\narchive_key = \"s3cr3t-fleet-key\"\n").expect("parse");

        let printed = format!("{config:?}");

        assert!(!printed.contains("s3cr3t-fleet-key"), "{printed}");
        assert!(
            printed.contains("archive_key: Some(\"<redacted>\")"),
            "{printed}"
        );
    }

    /// Every directory this Client derives is absolute, however the operator wrote it.
    ///
    /// A Managed Process starts in its own directory (CLT-plugins-act-through-the-core), so a
    /// relative path handed to it is resolved against a directory the Client has left — and
    /// `state_dir` defaults to the relative `client-state`, which would make the ordinary
    /// configuration the broken one: the program would be looked for beneath itself, and a
    /// Collector that did start could not open the configuration written for it.
    /// Verifies: CLT-plugins-act-through-the-core
    #[test]
    fn a_relative_state_dir_yields_absolute_directories() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("supervisor.toml");
        std::fs::write(&path, "state_dir = \"client-state\"\n").expect("write");

        let config = ClientConfig::load(&path).expect("load");
        assert!(
            config.state_dir.is_absolute(),
            "state_dir stayed relative: {}",
            config.state_dir.display()
        );
        for derived in [
            config.supervisors_root(),
            config.supervisor_dir("otelcol"),
            config.staging_dir_for(Some("otelcol")),
            config.staging_dir_for(None),
        ] {
            assert!(
                derived.is_absolute(),
                "a derived directory stayed relative: {}",
                derived.display()
            );
        }

        // An explicit supervisor_dir follows the same rule, and an absolute one is left alone.
        std::fs::write(
            &path,
            "state_dir = \"client-state\"\nsupervisor_dir = \"supervisors\"\n",
        )
        .expect("write");
        assert!(ClientConfig::load(&path)
            .expect("load")
            .supervisors_root()
            .is_absolute());
        // An already-absolute path is handed through untouched. What *is* absolute is the
        // platform's answer, not this test's: on Windows `/var/lib/fleet` has no drive and is
        // root-relative, so it would be joined onto the current one — correctly. The fixture is
        // therefore a path this host calls absolute, written as a TOML **literal** string so a
        // Windows backslash needs no escaping.
        let already = dir.path().join("state");
        assert!(already.is_absolute(), "the fixture must be absolute here");
        std::fs::write(&path, format!("state_dir = '{}'\n", already.display())).expect("write");
        assert_eq!(
            ClientConfig::load(&path).expect("load").state_dir,
            already,
            "an absolute path is handed through untouched"
        );
    }
    use super::*;

    #[test]
    fn defaults_select_websocket_on_port_4320() {
        let cfg = ClientConfig::default();
        assert_eq!(
            cfg.transport().expect("transport"),
            TransportKind::WebSocket
        );
        assert!(cfg.endpoint.contains(":4320/v1/opamp"));
        assert_eq!(cfg.poll_interval_secs, 30);
        // The Baseline's heartbeat default; 0 is the documented way to disable.
        assert_eq!(cfg.heartbeat_interval_secs, 30);
        let disabled: ClientConfig = toml::from_str("heartbeat_interval_secs = 0").expect("parse");
        assert_eq!(disabled.heartbeat_interval_secs, 0);
    }

    /// The Baseline asks for `service.namespace` "if it is used in the environment where the Agent
    /// runs" — so the file is the only thing that can know, and silence means the deployment does
    /// not use one. It must be a top-level key rather than an `[attributes]` entry, because it
    /// identifies the Agent where those merely tag it.
    #[test]
    fn the_service_namespace_is_a_top_level_key_and_absent_by_default() {
        assert!(ClientConfig::default().service_namespace.is_none());
        let untouched: ClientConfig =
            toml::from_str("endpoint = \"wss://h/v1/opamp\"").expect("parse");
        assert!(untouched.service_namespace.is_none());

        let configured: ClientConfig =
            toml::from_str("service_namespace = \"telemetry\"\n").expect("parse");
        assert_eq!(configured.service_namespace.as_deref(), Some("telemetry"));

        assert!(
            toml::from_str::<ClientConfig>("service_namesapce = \"telemetry\"\n").is_err(),
            "a typo fails startup rather than silently reporting no namespace"
        );
    }

    /// CLT-installed-service-and-layout. The log is on by default with a bound that cannot be
    /// removed, and `[logging]` is the machine's — so a typo in it fails startup rather than
    /// quietly disabling the one thing that would have explained the next failure.
    /// Verifies: CLT-installed-service-and-layout
    #[test]
    fn the_log_file_is_on_by_default_and_its_retention_is_not_optional() {
        let defaults = ClientConfig::default().logging;
        assert!(defaults.enabled);
        assert_eq!(defaults.keep, 7);
        assert!(defaults.dir.is_none(), "the state directory decides");

        let configured: ClientConfig =
            toml::from_str("[logging]\nkeep = 3\ndir = \"/var/log/opamp\"\n").expect("parse");
        assert_eq!(configured.logging.keep, 3);
        assert_eq!(
            configured.logging.dir.expect("dir"),
            PathBuf::from("/var/log/opamp")
        );

        let off: ClientConfig = toml::from_str("[logging]\nenabled = false\n").expect("parse");
        assert!(!off.logging.enabled);

        assert!(
            toml::from_str::<ClientConfig>("[logging]\nkep = 3\n").is_err(),
            "a typo fails startup rather than silently taking the default"
        );

        // `keep = 0` is the one setting that fills a disk on a host nobody watches, so it is not
        // reachable: it fails startup and the message points at the switch that does mean "off".
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("supervisor.toml");
        std::fs::write(&path, "[logging]\nkeep = 0\n").expect("write");
        let err = ClientConfig::load(&path).expect_err("zero retention must fail startup");
        assert!(err.contains("keep"), "{err}");
        assert!(
            err.contains("enabled = false"),
            "it names the way out: {err}"
        );

        // ...but a zero is irrelevant when no file is written at all.
        std::fs::write(&path, "[logging]\nenabled = false\nkeep = 0\n").expect("write");
        assert!(ClientConfig::load(&path).is_ok());
    }

    /// The log's size bounds default to 100 MiB a file and 1 GiB in all, and neither is a switch:
    /// a zero in either, or a total below one file, fails startup while the file is written
    /// (CLT-installed-service-and-layout §20).
    /// Verifies: CLT-installed-service-and-layout
    #[test]
    fn log_size_caps_of_zero_or_a_total_below_a_file_are_refused() {
        let defaults = ClientConfig::default().logging;
        assert_eq!(defaults.max_file_bytes, 104_857_600);
        assert_eq!(defaults.max_total_bytes, 1_073_741_824);

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("supervisor.toml");
        for (body, key) in [
            ("max_file_bytes = 0", "max_file_bytes"),
            ("max_total_bytes = 0", "max_total_bytes"),
            (
                "max_file_bytes = 20\nmax_total_bytes = 10",
                "below max_file_bytes",
            ),
        ] {
            std::fs::write(&path, format!("[logging]\n{body}\n")).expect("write");
            let err = ClientConfig::load(&path).expect_err(body);
            assert!(err.contains(key), "{body}: {err}");
        }

        std::fs::write(
            &path,
            "[logging]\nmax_file_bytes = 10\nmax_total_bytes = 10\n",
        )
        .expect("write");
        let loaded = ClientConfig::load(&path).expect("a total of one file loads");
        assert_eq!(loaded.logging.max_total_bytes, 10);

        std::fs::write(&path, "[logging]\nenabled = false\nmax_file_bytes = 0\n").expect("write");
        assert!(
            ClientConfig::load(&path).is_ok(),
            "no file, no bound to check"
        );
    }

    /// A raised log level holds for an hour by default, and a time of zero is refused at load,
    /// whether or not the file is written (CLT-supervisor-set-and-log-level §37).
    /// Verifies: CLT-supervisor-set-and-log-level
    #[test]
    fn a_remote_level_time_of_zero_is_refused() {
        assert_eq!(ClientConfig::default().logging.remote_level_secs, 3600);
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("supervisor.toml");
        for body in [
            "remote_level_secs = 0",
            "enabled = false\nremote_level_secs = 0",
        ] {
            std::fs::write(&path, format!("[logging]\n{body}\n")).expect("write");
            let err = ClientConfig::load(&path).expect_err(body);
            assert!(err.contains("remote_level_secs"), "{body}: {err}");
        }
        std::fs::write(&path, "[logging]\nremote_level_secs = 60\n").expect("write");
        let loaded = ClientConfig::load(&path).expect("a minute loads");
        assert_eq!(loaded.logging.remote_level_secs, 60);
    }

    /// `[proxy] url` names an HTTP proxy by `http://<host>:<port>`, and every other form fails the
    /// start naming the key, as does a section without it (CLT-proxy-tunnel-in-fleet-transport
    /// §1).
    /// Verifies: CLT-proxy-tunnel-in-fleet-transport
    #[test]
    fn a_proxy_url_of_another_form_or_none_fails_the_start_naming_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("supervisor.toml");
        for body in [
            "url = \"https://proxy.corp:3128\"",
            "url = \"socks5://proxy.corp:1080\"",
            "url = \"http://user:secret@proxy.corp:3128\"",
            "url = \"http://proxy.corp:3128/path\"",
            "url = \"http://proxy.corp:3128?q=1\"",
            "url = \"http://proxy.corp:3128#f\"",
            "url = \"http://proxy.corp\"",
            "",
        ] {
            std::fs::write(&path, format!("[proxy]\n{body}\n")).expect("write");
            let err = ClientConfig::load(&path).expect_err(body);
            assert!(err.contains("[proxy] url"), "{body}: {err}");
        }
        std::fs::write(&path, "[proxy]\nurl = \"http://[fd00::1]:3128/\"\n").expect("write");
        let loaded = ClientConfig::load(&path).expect("a proxy URL loads");
        let proxy = loaded.proxy.and_then(|proxy| proxy.url).expect("the proxy");
        assert_eq!(proxy.to_string(), "http://[fd00::1]:3128");
        std::fs::write(&path, "endpoint = \"wss://fleet.example/v1/opamp\"\n").expect("write");
        assert!(
            ClientConfig::load(&path).expect("loads").proxy.is_none(),
            "without the section, no proxy"
        );
    }

    /// `[proxy] no_proxy` sets the list on the proxy, so every transport decides by it; an entry
    /// of another form fails the start naming the key and the entry, and a list without `url`
    /// names `[proxy] no_proxy` (CLT-proxy-tunnel-in-fleet-transport §4).
    /// Verifies: CLT-proxy-tunnel-in-fleet-transport
    #[test]
    fn the_no_proxy_list_is_set_on_the_proxy_and_a_bad_entry_fails_the_start_naming_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("supervisor.toml");
        std::fs::write(
            &path,
            "[proxy]\nurl = \"http://proxy.corp:3128\"\n\
             no_proxy = [\"gw.corp.example\", \".lan.example\", \"10.0.0.0/8\", \"fd00::/8\", \
             \"192.0.2.7\"]\n",
        )
        .expect("write");
        let loaded = ClientConfig::load(&path).expect("the list loads");
        let proxy = loaded.http_proxy().expect("the proxy");
        for direct in [
            "wss://gw.corp.example/v1/opamp",
            "https://a.lan.example/x",
            "https://10.1.2.3/x",
            "wss://[fd00::7]/v1/opamp",
            "https://192.0.2.7/x",
        ] {
            assert!(!proxy.tunnels(direct), "{direct}");
        }
        for through in ["wss://a.gw.corp.example/v1/opamp", "https://lan.example/x"] {
            assert!(proxy.tunnels(through), "{through}");
        }
        for entry in [
            "",
            "gw.corp.example:443",
            "[fd00::1]",
            "*.corp.example",
            "gw.corp.example.",
            "gw.cörp.example",
            "10.0.0.0/33",
            "10.0.0.1/8",
        ] {
            std::fs::write(
                &path,
                format!("[proxy]\nurl = \"http://proxy.corp:3128\"\nno_proxy = [{entry:?}]\n"),
            )
            .expect("write");
            let err = ClientConfig::load(&path).expect_err(entry);
            assert!(err.contains("[proxy] no_proxy"), "{entry}: {err}");
            assert!(err.contains(&format!("{entry:?}")), "{entry}: {err}");
        }
        std::fs::write(&path, "[proxy]\nno_proxy = [\"gw.corp.example\"]\n").expect("write");
        let err = ClientConfig::load(&path).expect_err("a list without url");
        assert!(err.contains("[proxy] no_proxy"), "{err}");
    }

    /// `username` and `password_file` together select Basic to a loopback proxy: the running
    /// Client reads the password at start into the locked buffer, and neither it nor the header
    /// value shows in the configuration's `Debug`. Half of Basic, an inline `password`, and Basic
    /// to a proxy off the loopback fail the load, naming the key, before any file is touched
    /// (CLT-proxy-tunnel-in-fleet-transport §7).
    /// Verifies: CLT-proxy-tunnel-in-fleet-transport, SEC-client-secrets-kept-close
    #[test]
    fn basic_takes_a_username_and_a_password_file_for_a_loopback_proxy_alone() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("supervisor.toml");
        let password = dir.path().join("proxy-password");
        std::fs::write(&password, "s3cret-proxy-pw\r\nsecond line\n").expect("write");
        let file = password.display().to_string();
        let basic = |url: &str, file: &str| {
            format!("[proxy]\nurl = \"{url}\"\nusername = \"fleet\"\npassword_file = {file:?}\n")
        };
        std::fs::write(&path, basic("http://127.0.0.1:3128", &file)).expect("write");
        let mut loaded = ClientConfig::load(&path).expect("Basic loads");
        assert!(
            !loaded.http_proxy().expect("the proxy").authenticates(),
            "a load reads no password"
        );
        loaded
            .read_proxy_password()
            .expect("the running Client reads it");
        assert!(loaded.http_proxy().expect("the proxy").authenticates());
        let held = loaded
            .proxy
            .as_ref()
            .and_then(|proxy| proxy.password.as_ref())
            .expect("the password is held");
        assert_eq!(held.as_str(), "s3cret-proxy-pw", "the first line");
        let shown = format!("{loaded:?}");
        assert!(!shown.contains("s3cret"), "{shown}");
        // `Basic fleet:s3cret-proxy-pw` in base64 begins so.
        assert!(!shown.contains("ZmxlZXQ6"), "{shown}");
        for (body, names) in [
            ("username = \"fleet\"", "[proxy] password_file"),
            (&*format!("password_file = {file:?}"), "[proxy] username"),
            (
                &*format!("username = \"fleet\"\npassword = \"inline\"\npassword_file = {file:?}"),
                "[proxy] password_file",
            ),
        ] {
            std::fs::write(
                &path,
                format!("[proxy]\nurl = \"http://127.0.0.1:3128\"\n{body}\n"),
            )
            .expect("write");
            let err = ClientConfig::load(&path).expect_err(body);
            assert!(err.contains(names), "{body}: {err}");
            assert!(!err.contains("inline"), "{body}: {err}");
        }
        // The loopback rule decides before any file is touched: a missing one is not the error.
        let missing = dir.path().join("no-such-file").display().to_string();
        for (url, file) in [
            ("http://proxy.corp:3128", file.as_str()),
            ("http://localhost:3128", file.as_str()),
            ("http://10.0.0.1:3128", file.as_str()),
            ("http://proxy.corp:3128", missing.as_str()),
        ] {
            std::fs::write(&path, basic(url, file)).expect("write");
            let err = ClientConfig::load(&path).expect_err(url);
            assert!(err.contains("[proxy] username"), "{url}: {err}");
            assert!(err.contains("loopback"), "{url}: {err}");
        }
        std::fs::write(&password, "\nsecond line\n").expect("write");
        std::fs::write(&path, basic("http://127.0.0.1:3128", &file)).expect("write");
        let mut loaded = ClientConfig::load(&path).expect("loads");
        let err = loaded
            .read_proxy_password()
            .expect_err("an empty first line");
        assert!(err.contains("[proxy] password_file"), "{err}");
    }

    /// A privileged load reads no `[proxy] password_file`: one that is a link, or missing, neither
    /// is read nor fails the load. The running Client's own read refuses a link at the file's
    /// name, and fails on a missing file, naming the key
    /// (CLT-service-accounts-sysusers-network §11,
    /// CLT-proxy-tunnel-in-fleet-transport §7).
    /// Verifies: CLT-service-accounts-sysusers-network, CLT-proxy-tunnel-in-fleet-transport
    #[cfg(unix)]
    #[test]
    fn no_load_reads_the_proxy_password_and_the_running_clients_read_follows_no_link() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("supervisor.toml");
        let target = dir.path().join("elsewhere");
        std::fs::write(&target, "linked-pw\n").expect("write");
        let link = dir.path().join("proxy-password");
        std::os::unix::fs::symlink(&target, &link).expect("link");
        let missing = dir.path().join("missing");
        for (file, why) in [(&link, "a link"), (&missing, "missing")] {
            std::fs::write(
                &path,
                format!(
                    "[proxy]\nurl = \"http://127.0.0.1:3128\"\nusername = \"fleet\"\n\
                     password_file = {:?}\n",
                    file.display().to_string()
                ),
            )
            .expect("write");
            for loaded in [ClientConfig::load_held(&path), ClientConfig::load(&path)] {
                let mut loaded = loaded.unwrap_or_else(|e| panic!("{why}: {e}"));
                let proxy = loaded.proxy.as_ref().expect("the section");
                assert!(proxy.password.is_none(), "{why}: a load read the password");
                assert!(!loaded.http_proxy().expect("the proxy").authenticates());
                let err = loaded.read_proxy_password().expect_err(why);
                assert!(err.contains("[proxy] password_file"), "{why}: {err}");
                assert!(!err.contains("linked-pw"), "{why}: {err}");
            }
        }
    }

    /// CLT-self-update-one-lifecycle: the consent stands unless `[packages] self_update = false`
    /// withdraws it, and it is narrowed to the Client's own Agent type, which no key can change.
    /// Verifies: CLT-self-update-one-lifecycle
    #[test]
    fn self_update_consent_stands_by_default_and_is_narrowed_to_the_agent_type() {
        let default = ClientConfig::default();
        assert_eq!(
            default.self_update_package(),
            Some(crate::supervisor::agent::CLIENT_AGENT_TYPE),
            "a Client with nothing configured consents under its own Agent type"
        );

        // A file that never mentions it is the common case, and it is consent — with or without
        // a [packages] section.
        for text in [
            "endpoint = \"wss://h/v1/opamp\"",
            "[packages]\nverification_key = \"00\"\n",
        ] {
            let untouched: ClientConfig = toml::from_str(text).expect("parse");
            assert_eq!(
                untouched.self_update_package(),
                Some("supervisor"),
                "{text}"
            );
        }

        let explicit: ClientConfig =
            toml::from_str("[packages]\nself_update = true\n").expect("parse");
        assert_eq!(explicit.self_update_package(), Some("supervisor"));

        let withdrawn: ClientConfig =
            toml::from_str("[packages]\nself_update = false\n").expect("parse");
        assert_eq!(withdrawn.self_update_package(), None);

        // There is no key that names another package.
        assert!(
            toml::from_str::<ClientConfig>("[packages]\nself_update_package = \"x\"\n").is_err()
        );
    }

    /// A `[self_update]` section fails the load whatever it holds, as every unknown section does:
    /// ignored, a written `enabled = false` would become consent once a key is set.
    /// Verifies: CLT-self-update-one-lifecycle
    #[test]
    fn a_self_update_section_fails_the_load_as_unknown() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("supervisor.toml");
        for section in [
            "[self_update]\n",
            "[self_update]\nenabled = false\n",
            "[self_update]\npackage = \"supervisor\"\n",
        ] {
            std::fs::write(&path, section).expect("write");
            let err = ClientConfig::load(&path).expect_err(section);
            assert!(err.contains("unknown field `self_update`"), "{err}");
        }
    }

    /// `[packages] allowed_sources` fails the load whatever it holds, naming the key as unknown:
    /// ignored, it would be a list an operator believes is in force and is not
    /// (PKG-signed-packages-and-delivery §51).
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn allowed_sources_fails_the_load_naming_the_key_as_unknown() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("supervisor.toml");
        for packages in [
            "[packages]\nallowed_sources = []\n",
            "[packages]\nallowed_sources = [\"https://mirror.example/releases/\"]\n",
        ] {
            std::fs::write(&path, packages).expect("write");
            let err = ClientConfig::load(&path).expect_err(packages);
            assert!(err.contains("unknown field `allowed_sources`"), "{err}");
        }
    }

    /// The Baseline requires a message size limit, recommends 64 MiB, and asks that it be
    /// configurable; zero is not "unlimited" but a limit that could carry nothing, so it fails.
    #[test]
    fn the_message_size_limit_defaults_to_the_recommended_value_and_is_configurable() {
        assert_eq!(
            ClientConfig::default().max_message_size_bytes,
            64 * 1024 * 1024
        );
        let tightened: ClientConfig =
            toml::from_str("max_message_size_bytes = 65536").expect("parse");
        assert_eq!(tightened.max_message_size_bytes, 65536);

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("supervisor.toml");
        std::fs::write(&path, "max_message_size_bytes = 0\n").expect("write");
        let err = ClientConfig::load(&path).expect_err("zero must fail startup");
        assert!(err.contains("max_message_size_bytes"), "{err}");
    }

    /// The artifact download has a ceiling so a Server cannot fill the staging disk before the hash
    /// is checked; it defaults to the Server's own per-package limit, is configurable, and zero is
    /// a bound that could carry nothing rather than "unlimited", so it fails startup.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn the_artifact_size_limit_defaults_is_configurable_and_rejects_zero() {
        assert_eq!(ClientConfig::default().max_artifact_size_bytes, 1 << 30);
        let tightened: ClientConfig =
            toml::from_str("max_artifact_size_bytes = 1048576").expect("parse");
        assert_eq!(tightened.max_artifact_size_bytes, 1_048_576);

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("supervisor.toml");
        std::fs::write(&path, "max_artifact_size_bytes = 0\n").expect("write");
        let err = ClientConfig::load(&path).expect_err("zero must fail startup");
        assert!(err.contains("max_artifact_size_bytes"), "{err}");
    }

    /// A single downstream connection's Agent cap bounds the routing state one peer can create; it
    /// has a generous default, and zero is a bound that could carry nothing rather than
    /// "unlimited", so it fails startup.
    /// Verifies: CLT-modes-and-gateway-bounds
    #[test]
    fn the_gateway_agent_cap_defaults_and_rejects_zero() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("supervisor.toml");

        let tls = "[gateway.tls]\ncert_file = \"g.pem\"\nkey_file = \"g-key.pem\"\n\
                   client_ca_file = \"ca.pem\"\n";
        std::fs::write(
            &path,
            format!("endpoint = \"wss://s/v1/opamp\"\n[gateway]\nlisten = \"127.0.0.1:9\"\n{tls}"),
        )
        .expect("write");
        let config = ClientConfig::load(&path).expect("loads with the default cap");
        assert_eq!(config.gateway.expect("gateway").max_carried_agents, 10_000);

        std::fs::write(
            &path,
            format!(
                "endpoint = \"wss://s/v1/opamp\"\n[gateway]\nlisten = \"127.0.0.1:9\"\n\
                 max_carried_agents = 0\n{tls}"
            ),
        )
        .expect("write");
        let err = ClientConfig::load(&path).expect_err("zero must fail startup");
        assert!(err.contains("max_carried_agents"), "{err}");
    }

    /// A Gateway holds at most 10 000 downstream connections by default, and a cap of zero, which
    /// would admit nothing, fails startup naming the key.
    /// Verifies: CLT-modes-and-gateway-bounds
    #[test]
    fn a_gateway_max_connections_of_zero_is_refused() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("supervisor.toml");
        let tls = "[gateway.tls]\ncert_file = \"g.pem\"\nkey_file = \"g-key.pem\"\n\
                   client_ca_file = \"ca.pem\"\n";
        std::fs::write(
            &path,
            format!("endpoint = \"wss://s/v1/opamp\"\n[gateway]\nlisten = \"127.0.0.1:9\"\n{tls}"),
        )
        .expect("write");
        let config = ClientConfig::load(&path).expect("loads with the default cap");
        assert_eq!(config.gateway.expect("gateway").max_connections, 10_000);

        std::fs::write(
            &path,
            format!(
                "endpoint = \"wss://s/v1/opamp\"\n[gateway]\nlisten = \"127.0.0.1:9\"\n\
                 max_connections = 0\n{tls}"
            ),
        )
        .expect("write");
        let err = ClientConfig::load(&path).expect_err("zero must fail startup");
        assert!(err.contains("[gateway] max_connections"), "{err}");
    }

    /// A version on probation has 30 minutes from the switch by default, and a deadline of zero,
    /// which would roll every update back at once, fails startup naming the key.
    /// Verifies: CLT-self-update-one-lifecycle
    #[test]
    fn a_probation_deadline_of_zero_is_refused() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("supervisor.toml");
        std::fs::write(&path, "endpoint = \"wss://s/v1/opamp\"\n[packages]\n").expect("write");
        let config = ClientConfig::load(&path).expect("loads with the default deadline");
        assert_eq!(
            config.probation_deadline(),
            std::time::Duration::from_secs(1_800)
        );

        std::fs::write(
            &path,
            "endpoint = \"wss://s/v1/opamp\"\n[packages]\nprobation_deadline_secs = 90\n",
        )
        .expect("write");
        let config = ClientConfig::load(&path).expect("loads with its own deadline");
        assert_eq!(
            config.probation_deadline(),
            std::time::Duration::from_secs(90)
        );

        std::fs::write(
            &path,
            "endpoint = \"wss://s/v1/opamp\"\n[packages]\nprobation_deadline_secs = 0\n",
        )
        .expect("write");
        let err = ClientConfig::load(&path).expect_err("zero must fail startup");
        assert!(err.contains("[packages] probation_deadline_secs"), "{err}");
    }

    /// A rolled-back self-update is retried after six hours by default. A delay of zero loads, and
    /// turns the retry off: a reported rollback writes no retry, so its aggregate is echoed for
    /// good.
    /// Verifies: CLT-self-update-one-lifecycle
    #[test]
    fn a_rollback_retry_of_zero_turns_the_retry_off() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("supervisor.toml");
        let state = dir.path().join("state");
        std::fs::create_dir_all(&state).expect("state");
        let rollback = crate::packages::update::installer::UpdateOutcome {
            version: "2.0.0".to_string(),
            package_hash_hex: "abcd".to_string(),
            all_packages_hash_hex: "ef01".to_string(),
            error: Some("the new version 2.0.0 did not stay up after 3 attempts".to_string()),
            rolled_back: true,
            retry: false,
            switched_at: Some(1_000),
        };

        std::fs::write(&path, "endpoint = \"wss://s/v1/opamp\"\n[packages]\n").expect("write");
        let config = ClientConfig::load(&path).expect("loads with the default delay");
        assert_eq!(
            config.rollback_retry(),
            Some(std::time::Duration::from_secs(21_600))
        );

        std::fs::write(
            &path,
            "endpoint = \"wss://s/v1/opamp\"\n[packages]\nrollback_retry_secs = 0\n",
        )
        .expect("write");
        let config = ClientConfig::load(&path).expect("zero is not refused");
        assert_eq!(config.rollback_retry(), None, "zero turns the retry off");
        let record = crate::packages::update::installer::SelfUpdateRecord {
            outcome: Some(rollback),
            ..Default::default()
        };
        let held = crate::packages::update::installer::hand_over(
            &state,
            record,
            config.rollback_retry(),
            1_000,
        );
        assert_eq!(held.retry, None);
        assert!(
            crate::packages::update::installer::load_record(&state)
                .retry
                .is_none(),
            "no retry is recorded"
        );
    }

    /// The Gateway's package cache holds ten gibibytes by default, and zero is a bound that could
    /// hold nothing rather than "unlimited", so it fails startup.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn the_package_cache_defaults_to_ten_gib_and_rejects_zero() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("supervisor.toml");
        let tls = "[gateway.tls]\ncert_file = \"g.pem\"\nkey_file = \"g-key.pem\"\n\
                   client_ca_file = \"ca.pem\"\n";
        std::fs::write(
            &path,
            format!("endpoint = \"wss://s/v1/opamp\"\n[gateway]\nlisten = \"127.0.0.1:9\"\n{tls}"),
        )
        .expect("write");
        let config = ClientConfig::load(&path).expect("loads with the default bound");
        assert_eq!(
            config.gateway.expect("gateway").package_cache_bytes,
            10_737_418_240
        );

        std::fs::write(
            &path,
            format!(
                "endpoint = \"wss://s/v1/opamp\"\n[gateway]\nlisten = \"127.0.0.1:9\"\n\
                 package_cache_bytes = 0\n{tls}"
            ),
        )
        .expect("write");
        let err = ClientConfig::load(&path).expect_err("zero must fail startup");
        assert!(err.contains("package_cache_bytes"), "{err}");
    }

    /// Each downstream host's bucket gains ten tokens a second and holds 300 by default; `0` for
    /// either key fails startup naming it, as does any other key of the section.
    /// Verifies: CLT-modes-and-gateway-bounds
    #[test]
    fn the_gateway_rate_limit_defaults_and_refuses_zero_and_unknown_keys() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("supervisor.toml");
        let gateway = "endpoint = \"wss://s/v1/opamp\"\n[gateway]\nlisten = \"127.0.0.1:9\"\n\
                       [gateway.tls]\ncert_file = \"g.pem\"\nkey_file = \"g-key.pem\"\n\
                       client_ca_file = \"ca.pem\"\n";
        std::fs::write(&path, gateway).expect("write");
        let config = ClientConfig::load(&path).expect("loads with the defaults");
        assert_eq!(
            config.gateway.expect("gateway").rate_limit,
            GatewayRateLimitConfig {
                messages_per_sec: 10,
                burst: 300,
            }
        );

        for key in ["messages_per_sec", "burst"] {
            std::fs::write(&path, format!("{gateway}[gateway.rate_limit]\n{key} = 0\n"))
                .expect("write");
            let err = ClientConfig::load(&path).expect_err("zero must fail startup");
            assert!(
                err.contains(&format!("[gateway.rate_limit] {key}")),
                "{err}"
            );
        }
        std::fs::write(
            &path,
            format!("{gateway}[gateway.rate_limit]\nmessages_per_second = 5\n"),
        )
        .expect("write");
        let err = ClientConfig::load(&path).expect_err("an unknown key");
        assert!(err.contains("messages_per_second"), "{err}");

        std::fs::write(
            &path,
            format!("{gateway}[gateway.rate_limit]\nburst = 50\n"),
        )
        .expect("write");
        let limits = ClientConfig::load(&path)
            .expect("loads")
            .gateway
            .expect("gateway")
            .rate_limit;
        assert_eq!((limits.messages_per_sec, limits.burst), (10, 50));
    }

    /// A Gateway admits Agents, so it never serves without TLS, nor without a client CA to verify
    /// them against — on the loopback neither (CLT-modes-and-gateway-bounds).
    /// Verifies: CLT-modes-and-gateway-bounds, Q-1
    #[test]
    fn a_gateway_without_mutual_tls_is_refused_at_load() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("supervisor.toml");
        std::fs::write(
            &path,
            "endpoint = \"wss://s/v1/opamp\"\n[gateway]\nlisten = \"127.0.0.1:9\"\n",
        )
        .expect("write");
        let err = ClientConfig::load(&path).expect_err("no TLS");
        assert!(err.contains("[gateway.tls] is required"), "{err}");

        std::fs::write(
            &path,
            "endpoint = \"wss://s/v1/opamp\"\n[gateway]\nlisten = \"127.0.0.1:9\"\n\
             [gateway.tls]\ncert_file = \"g.pem\"\nkey_file = \"g-key.pem\"\n",
        )
        .expect("write");
        let err = ClientConfig::load(&path).expect_err("no client CA");
        assert!(err.contains("client_ca_file is required"), "{err}");
    }

    /// Both keys that would configure package delivery on the host are refused rather than ignored:
    /// `package` would name the artifact (the Server's Selector does,
    /// PKG-signed-packages-and-delivery), and `accepts_packages` would say whether to take one
    /// (CLT-plugins-act-through-the-core derives that from the program's path). An operator who has
    /// either in a file believes it does something.
    /// Verifies: PKG-signed-packages-and-delivery, CLT-plugins-act-through-the-core
    #[test]
    fn the_retired_package_keys_are_refused() {
        let block = |extra: &str| {
            format!(
                r#"
                [[supervisor]]
                type = "command"
                name = "agent"
                command = "agent"
                {extra}
                "#
            )
        };
        assert!(
            toml::from_str::<ClientConfig>(&block("")).is_ok(),
            "a block without either key still parses"
        );

        let stale = toml::from_str::<ClientConfig>(&block("package = \"otelcol\""))
            .expect_err("the old naming key must fail loudly");
        assert!(
            stale.to_string().contains("Selector"),
            "the error says what decides instead: {stale}"
        );

        let consent = toml::from_str::<ClientConfig>(&block("accepts_packages = true"))
            .expect_err("the old consent key must fail loudly");
        let message = consent.to_string();
        assert!(
            message.contains("bare file name"),
            "the error states the rule that replaced it: {message}"
        );
    }

    /// One shape (CLT-plugins-act-through-the-core): a bare name, which is what puts the program in
    /// a directory this Client owns and may therefore replace. Everything else is refused rather
    /// than guessed at.
    // Verifies: CLT-plugins-act-through-the-core
    #[test]
    fn a_bare_name_resolves_and_everything_else_is_refused() {
        let dir = PathBuf::from("/srv/fleet/otelcol");

        let resolved = resolve_program(
            "binary",
            Path::new("otelcol-contrib"),
            None,
            &dir,
            "otelcol",
        )
        .expect("a bare file name resolves");
        assert_eq!(
            resolved,
            Program {
                path: dir.join(PROGRAM_DIR).join("otelcol-contrib"),
            }
        );

        // `..` in particular never reaches a `join`, which is why nothing downstream has a path
        // to sanitize.
        for refused in ["./otelcol", "bin/otelcol", "../otelcol", "a/../../b", ""] {
            let err = resolve_program("binary", Path::new(refused), None, &dir, "otelcol")
                .expect_err("must be refused: {refused}");
            assert!(err.contains("bare file name"), "{refused}: {err}");
        }
    }

    /// With a tree (PKG-signed-packages-and-delivery) the program is one file *inside* the package,
    /// so the spawn path is the one the configuration writes — and the bare name keeps meaning
    /// exactly what CLT-plugins-act-through-the-core made it mean, which is consent and nothing
    /// else.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn a_tree_spawns_from_the_path_written_inside_the_package() {
        let dir = PathBuf::from("/srv/fleet/fluent-bit");

        let resolved = resolve_program(
            "command",
            Path::new("fluent-bit"),
            Some(Path::new("bin/fluent-bit")),
            &dir,
            "fluent-bit",
        )
        .expect("a bare name with a program_path resolves");
        assert_eq!(
            resolved,
            Program {
                path: dir.join(PROGRAM_DIR).join(TREE_DIR).join("bin/fluent-bit"),
            },
            "the spawn path is readable in the file, before any package exists"
        );
    }

    /// Refused at startup, where the operator is still looking at the file — not at rollout time
    /// on every matched host, which is where the archive sanitizer would catch the same thing.
    /// Verifies: PKG-signed-packages-and-delivery, CLT-plugins-act-through-the-core
    #[test]
    fn a_program_path_must_stay_inside_the_package() {
        assert_eq!(
            validate_program_path("bin/fluent-bit").expect("relative"),
            PathBuf::from("bin/fluent-bit")
        );
        for (refused, because) in [
            ("../../etc/passwd", ".."),
            ("bin/../../x", ".."),
            ("./bin/fluent-bit", "`.`"),
            ("", "nothing"),
            ("   ", "nothing"),
        ] {
            let err = validate_program_path(refused).expect_err("must be refused: {refused}");
            assert!(
                err.contains(because),
                "{refused}: {err} does not say {because}"
            );
        }
        #[cfg(unix)]
        assert!(validate_program_path("/opt/fluent-bit/bin/fluent-bit")
            .expect_err("absolute")
            .contains("relative"));
        #[cfg(windows)]
        assert!(validate_program_path("C:\\fluent-bit\\bin\\fluent-bit.exe")
            .expect_err("absolute")
            .contains("relative"));
    }

    /// CLT-plugins-act-through-the-core: the machine's program is refused, and the message is the
    /// only notice an operator carrying such a block will get — so it must name the way across, not
    /// a rule number.
    ///
    /// Whose *spelling* is platform-specific even though the rule is not: on Unix a leading `/`
    /// makes a path absolute, on Windows nothing does until it names a drive. Written per platform
    /// rather than with one string that only happens to work on the machine the tests were first
    /// run on.
    /// Verifies: Q-5, CLT-plugins-act-through-the-core
    #[test]
    fn an_absolute_program_path_is_refused_and_names_the_way_across() {
        let dir = PathBuf::from("/srv/fleet/otelcol");
        #[cfg(unix)]
        let foreign = "/usr/local/bin/otelcol-contrib";
        #[cfg(windows)]
        let foreign = r"C:\Program Files\otelcol\otelcol-contrib.exe";

        let err = resolve_program("binary", Path::new(foreign), None, &dir, "otelcol")
            .expect_err("a program on the machine must be refused");
        assert!(err.contains("only programs it installs"), "{err}");
        assert!(err.contains("package"), "it names the route: {err}");
        assert!(err.contains("bare file name"), "it names the shape: {err}");
        assert!(err.contains(foreign), "it quotes what was written: {err}");
    }

    /// The case Windows adds and Unix has no equivalent of: `\Program Files\...` carries a root but
    /// no drive, so it resolves against whichever drive the process is on — it *looks* absolute and
    /// is not. It folds into the same refusal as the absolute form
    /// (CLT-plugins-act-through-the-core), because it is a near-miss of it and both have one
    /// answer.
    #[cfg(windows)]
    #[test]
    fn a_drive_relative_windows_path_folds_into_the_same_refusal() {
        let dir = PathBuf::from(r"C:\ProgramData\fleet\otelcol");
        let err = resolve_program(
            "binary",
            Path::new(r"\Program Files\otelcol\otelcol.exe"),
            None,
            &dir,
            "otelcol",
        )
        .expect_err("a drive-relative path must be refused");
        assert!(err.contains("only programs it installs"), "{err}");
    }

    /// The per-Supervisor root is `<state_dir>/supervisors` unless the operator moved it, and
    /// everything that Supervisor owns hangs off the same place (CLT-plugins-act-through-the-core).
    /// Verifies: CLT-plugins-act-through-the-core
    #[test]
    fn the_supervisor_root_defaults_under_the_state_dir_and_is_relocatable() {
        let default = ClientConfig {
            state_dir: PathBuf::from("/var/lib/fleet/state"),
            ..ClientConfig::default()
        };
        assert_eq!(
            default.supervisor_dir("otelcol"),
            PathBuf::from("/var/lib/fleet/state/supervisors/otelcol")
        );

        let moved: ClientConfig = toml::from_str(
            r#"
            state_dir = "/var/lib/fleet/state"
            supervisor_dir = "/opt/fleet/supervisors"

            [[supervisor]]
            type = "command"
            name = "agent"
            command = "agent"
            "#,
        )
        .expect("parse");
        assert_eq!(
            moved.supervisor_dir("agent"),
            PathBuf::from("/opt/fleet/supervisors/agent")
        );
        // The Client's own Agent keeps staging beside its versions; a Supervisor stages in its own
        // directory, which is what makes the install a rename rather than a copy.
        assert_eq!(
            moved.staging_dir_for(None),
            PathBuf::from("/var/lib/fleet/state/packages")
        );
        assert_eq!(
            moved.staging_dir_for(Some("agent")),
            PathBuf::from("/opt/fleet/supervisors/agent/packages")
        );
    }

    /// Verifies: SEC-tls13-transports-bounded
    #[test]
    fn scheme_selects_the_transport() {
        for (endpoint, kind) in [
            ("ws://127.0.0.1/v1/opamp", TransportKind::WebSocket),
            ("wss://x/v1/opamp", TransportKind::WebSocket),
            ("http://[::1]/v1/opamp", TransportKind::Http),
            ("https://x/v1/opamp", TransportKind::Http),
        ] {
            let cfg = ClientConfig {
                endpoint: endpoint.to_string(),
                ..ClientConfig::default()
            };
            assert_eq!(cfg.transport().expect("transport"), kind);
        }
    }

    /// Verifies: SEC-tls13-transports-bounded
    #[test]
    fn the_default_endpoint_is_wss_on_the_loopback() {
        assert_eq!(
            ClientConfig::default().endpoint,
            "wss://127.0.0.1:4320/v1/opamp"
        );
    }

    /// Verifies: SEC-tls13-transports-bounded, Q-1
    #[test]
    fn a_plaintext_endpoint_off_the_loopback_is_refused_at_startup() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("supervisor.toml");
        for endpoint in [
            "ws://fleet.example/v1/opamp",
            "http://localhost:4320/v1/opamp",
        ] {
            std::fs::write(&path, format!("endpoint = \"{endpoint}\"\n")).expect("write");
            let err = ClientConfig::load(&path).expect_err(endpoint);
            assert!(err.contains("plaintext"), "{err}");
        }
        std::fs::write(&path, "endpoint = \"ws://127.0.0.1:4320/v1/opamp\"\n").expect("write");
        ClientConfig::load(&path).expect("plaintext on a loopback literal loads");
    }

    /// Verifies: SEC-tls13-transports-bounded, DEV-programs-run-on-tokio-axum
    #[test]
    fn rejects_an_unknown_scheme_and_unknown_keys() {
        let cfg = ClientConfig {
            endpoint: "ftp://x".to_string(),
            ..ClientConfig::default()
        };
        assert!(cfg.transport().is_err());
        assert!(toml::from_str::<ClientConfig>("endpont = \"ws://x\"").is_err());
    }

    /// Verifies: CLT-plugins-act-through-the-core
    #[test]
    fn supervisor_blocks_split_common_keys_from_plugin_settings() {
        let cfg: ClientConfig = toml::from_str(
            r#"
            [[supervisor]]
            type = "collector"
            name = "otelcol"
            endpoint_port = 4321
            binary = "/usr/local/bin/otelcol"

            [[supervisor]]
            type = "command"
            name = "my-agent"
            command = "/usr/bin/my-agent"
            args = ["--verbose"]
            "#,
        )
        .expect("parse");
        assert_eq!(cfg.supervisors.len(), 2);

        let collector = &cfg.supervisors[0];
        assert_eq!(collector.kind, "collector");
        assert_eq!(collector.name, "otelcol");
        assert_eq!(collector.endpoint_port, 4321);
        // Neither is stated in this block, and unstated now stays unstated: what a Supervisor runs
        // with is resolved against the fleet's `[supervisors]` policy and its kind
        // (CLT-plugins-act-through-the-core), rather than being filled in with a compiled-in number
        // here.
        assert_eq!(collector.stop_timeout_secs, None);
        assert_eq!(collector.apply_grace_secs, None);
        assert_eq!(
            collector.settings.get("binary").and_then(|v| v.as_str()),
            Some("/usr/local/bin/otelcol")
        );
        assert!(!collector.settings.contains_key("type"));

        let command = &cfg.supervisors[1];
        assert_eq!(command.endpoint_port, 0);
        assert!(command.settings.contains_key("args"));
    }

    /// PKG-signed-packages-and-delivery: retention defaults to a day, is set globally by
    /// `[updates]`, and a `[[supervisor]]` block overrides it for itself — the shape
    /// `apply_grace_secs` has.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn retention_defaults_globally_and_is_overridable_per_supervisor() {
        let default: ClientConfig = toml::from_str("").expect("parse");
        assert_eq!(
            default.updates.retain_previous_secs,
            24 * 60 * 60,
            "one day by default"
        );

        let cfg: ClientConfig = toml::from_str(
            r#"
            [updates]
            retain_previous_secs = 3600

            [[supervisor]]
            type = "command"
            name = "keeps-default"
            command = "agent"

            [[supervisor]]
            type = "command"
            name = "overrides"
            command = "agent"
            retain_previous_secs = 0
            "#,
        )
        .expect("parse");
        assert_eq!(
            cfg.updates.retain_previous_secs, 3600,
            "the global override"
        );
        assert_eq!(
            cfg.supervisors[0].retain_previous_secs, None,
            "a block that says nothing takes the global"
        );
        assert_eq!(
            cfg.supervisors[1].retain_previous_secs,
            Some(0),
            "a block may override to immediate deletion"
        );

        let negative = toml::from_str::<ClientConfig>(
            "[[supervisor]]\ntype = \"command\"\nname = \"x\"\ncommand = \"a\"\nretain_previous_secs = -1\n",
        );
        assert!(negative
            .unwrap_err()
            .to_string()
            .contains("retain_previous_secs"));
    }

    /// Verifies: CLT-plugins-act-through-the-core
    #[test]
    fn a_supervisor_block_needs_type_and_a_valid_name() {
        let missing_type = toml::from_str::<ClientConfig>("[[supervisor]]\nname = \"x\"\n");
        assert!(missing_type.unwrap_err().to_string().contains("`type`"));

        let missing_name = toml::from_str::<ClientConfig>("[[supervisor]]\ntype = \"command\"\n");
        assert!(missing_name.unwrap_err().to_string().contains("`name`"));

        for bad_name in ["Über", "with space", "-lead", "con"] {
            let toml = format!("[[supervisor]]\ntype = \"command\"\nname = \"{bad_name}\"\n");
            assert!(
                toml::from_str::<ClientConfig>(&toml).is_err(),
                "{bad_name:?} should be rejected"
            );
        }
    }

    /// The switch is a list of Supervisor names in `[supervisors]`, empty unless the operator
    /// writes one (CLT-supervisor-set-and-log-level §28).
    /// Verifies: CLT-supervisor-set-and-log-level
    #[test]
    fn remote_config_disabled_defaults_to_empty_and_lists_supervisor_names() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("supervisor.toml");
        std::fs::write(&path, "").expect("write");
        let absent = ClientConfig::load(&path).expect("load");
        assert!(absent.supervisor_defaults.remote_config_disabled.is_empty());
        assert!(!absent.remote_config_disabled("otelcol"));

        std::fs::write(
            &path,
            "[supervisors]\nremote_config_disabled = [\"otelcol\", \"otelcol-contrib\"]\n",
        )
        .expect("write");
        let listed = ClientConfig::load(&path).expect("load");
        assert_eq!(
            listed.supervisor_defaults.remote_config_disabled,
            ["otelcol", "otelcol-contrib"]
        );
        assert!(listed.remote_config_disabled("otelcol"));
        assert!(listed.remote_config_disabled("otelcol-contrib"));
        assert!(!listed.remote_config_disabled("fluent-bit"));
    }

    /// A value no block can ever carry fails startup, naming the key and the value
    /// (CLT-supervisor-set-and-log-level §4).
    /// Verifies: CLT-supervisor-set-and-log-level
    #[test]
    fn a_remote_config_disabled_name_outside_the_instance_name_grammar_fails_startup() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("supervisor.toml");
        for bad in ["OtelCol", "with space", "-lead", "", "con"] {
            std::fs::write(
                &path,
                format!("[supervisors]\nremote_config_disabled = [\"ok\", {bad:?}]\n"),
            )
            .expect("write");
            let err = ClientConfig::load(&path).expect_err(bad);
            assert!(err.contains("remote_config_disabled"), "{err}");
            assert!(err.contains(&format!("{bad:?}")), "{err}");
        }
    }

    /// The switch is a boolean in `[supervisors]`, `true` unless the operator writes `false`
    /// (CLT-supervisor-set-and-log-level §21).
    /// Verifies: CLT-supervisor-set-and-log-level
    #[test]
    fn server_manages_set_defaults_to_true_and_reads_false() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("supervisor.toml");
        std::fs::write(&path, "").expect("write");
        assert!(ClientConfig::load(&path)
            .expect("load")
            .server_manages_set());
        std::fs::write(&path, "[supervisors]\nstop_timeout_secs = 5\n").expect("write");
        assert!(ClientConfig::load(&path)
            .expect("load")
            .server_manages_set());

        std::fs::write(&path, "[supervisors]\nserver_manages_set = false\n").expect("write");
        assert!(!ClientConfig::load(&path)
            .expect("load")
            .server_manages_set());

        std::fs::write(&path, "[supervisors]\nserver_manages_set = \"no\"\n").expect("write");
        assert!(
            ClientConfig::load(&path).is_err(),
            "a non-boolean is refused"
        );
    }

    #[test]
    fn common_keys_are_type_checked() {
        let bad_port = "[[supervisor]]\ntype = \"command\"\nname = \"x\"\nendpoint_port = 70000\n";
        assert!(toml::from_str::<ClientConfig>(bad_port).is_err());
        let not_an_int =
            "[[supervisor]]\ntype = \"command\"\nname = \"x\"\nendpoint_port = \"a\"\n";
        assert!(toml::from_str::<ClientConfig>(not_an_int).is_err());
        let negative_grace =
            "[[supervisor]]\ntype = \"command\"\nname = \"x\"\napply_grace_secs = -1\n";
        assert!(toml::from_str::<ClientConfig>(negative_grace).is_err());
        let zero_grace: ClientConfig = toml::from_str(
            "[[supervisor]]\ntype = \"command\"\nname = \"x\"\napply_grace_secs = 0\n",
        )
        .expect("parse");
        assert_eq!(zero_grace.supervisors[0].apply_grace_secs, Some(0));
    }

    /// The Agent type is a common key like `name`, and — unlike `name` — is not bound by the
    /// CLT-installed-service-and-layout instance grammar, because the Baseline asks for a reverse
    /// FQDN and that grammar forbids the dots (CLT-client-measures).
    /// Verifies: CLT-client-measures
    #[test]
    fn a_block_may_state_its_agent_type_and_a_reverse_fqdn_is_accepted() {
        let cfg: ClientConfig = toml::from_str(
            r#"
            [[supervisor]]
            type = "collector"
            name = "otelcol-edge-01"
            binary = "otelcol"
            service_name = "io.opentelemetry.collector"
            "#,
        )
        .expect("parse");
        let block = &cfg.supervisors[0];
        assert_eq!(block.name, "otelcol-edge-01");
        assert_eq!(
            block.service_name.as_deref(),
            Some("io.opentelemetry.collector")
        );
        // A common key, never handed to the plugin's strict parse.
        assert!(!block.settings.contains_key("service_name"));
    }

    /// Absent is the documented way to fall back to the program's file name. An empty string is
    /// not the same thing — it would report "no type" as though it were one, which a Selector
    /// could then match.
    /// Verifies: CLT-client-measures
    #[test]
    fn an_empty_agent_type_is_refused_rather_than_treated_as_absent() {
        let err = toml::from_str::<ClientConfig>(
            r#"
            [[supervisor]]
            type = "collector"
            name = "otelcol"
            binary = "otelcol"
            service_name = "  "
            "#,
        )
        .expect_err("empty service_name must be refused");
        assert!(
            err.to_string().contains("`service_name` must not be empty"),
            "unhelpful error: {err}"
        );

        let absent: ClientConfig = toml::from_str(
            "[[supervisor]]\ntype = \"collector\"\nname = \"otelcol\"\nbinary = \"otelcol\"\n",
        )
        .expect("parse");
        assert_eq!(absent.supervisors[0].service_name, None);
    }

    /// The Client-wide table stays — it describes the *host*, and it is what a fresh Agent carries
    /// into its first message, before there is anything for a Server to label. The block's own
    /// table is gone, and refused by name (CLT-plugins-act-through-the-core).
    /// Verifies: CLT-plugins-act-through-the-core, CLT-client-measures
    #[test]
    fn attributes_describe_the_host_and_a_block_no_longer_tags_one_agent() {
        let cfg: ClientConfig = toml::from_str(
            r#"
            [attributes]
            env = "prod"
            role = "machine"

            [[supervisor]]
            type = "command"
            name = "stub"
            command = "/bin/true"
            "#,
        )
        .expect("parse");
        for agent in [None, Some(&cfg.supervisors[0])] {
            let attributes = cfg.agent_attributes(agent);
            assert_eq!(attributes.get("env").map(String::as_str), Some("prod"));
            assert_eq!(attributes.get("role").map(String::as_str), Some("machine"));
        }

        let tagged = "[[supervisor]]\ntype = \"command\"\nname = \"x\"\ncommand = \"/bin/true\"\n\
                      [supervisor.attributes]\nrole = \"edge\"\n";
        let error = toml::from_str::<ClientConfig>(tagged).expect_err("refused");
        assert!(error.to_string().contains("Server label"), "{error}");
    }

    /// An operator who could state a `supervisor.*` key could make every Agent of the host a
    /// Client Agent, or choose the version a Package is held against: the file is refused,
    /// naming the key and the rule, whichever key of the namespace it is and however TOML spells
    /// it — quoted, dotted, or as the sub-table `[attributes.supervisor]`.
    /// Verifies: CLT-client-measures
    #[test]
    fn an_attribute_in_the_supervisors_namespace_is_refused_by_name() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("supervisor.toml");
        let spellings = [
            (
                "[attributes]\n\"supervisor.kind.collector\" = \"x\"\n",
                "supervisor.kind.collector",
            ),
            (
                "[attributes]\n\"supervisor.package.version\" = \"x\"\n",
                "supervisor.package.version",
            ),
            (
                "[attributes]\n\"supervisor.anything\" = \"x\"\n",
                "supervisor.anything",
            ),
            (
                "[attributes]\nsupervisor.kind.collector = \"true\"\n",
                "supervisor.kind.collector",
            ),
            (
                "[attributes]\nsupervisor.package.version = \"1.0.0\"\n",
                "supervisor.package.version",
            ),
            (
                "[attributes.supervisor]\nkind.collector = \"true\"\n",
                "supervisor.kind.collector",
            ),
            (
                "[attributes.supervisor.package]\nversion = \"1.0.0\"\n",
                "supervisor.package.version",
            ),
            (
                "[attributes]\nenv = \"prod\"\n[attributes.supervisor]\n",
                "supervisor",
            ),
        ];
        for (text, key) in spellings {
            std::fs::write(&path, text).expect("write");
            let err = ClientConfig::load(&path).expect_err(text);
            assert!(
                err.contains(&format!("[attributes] {key:?}")),
                "{text}: {err}"
            );
            assert!(
                err.contains("is the Supervisor's own statement")
                    && err.contains("cannot be configured"),
                "{text}: the rule's own words, not a type error: {err}"
            );
        }
        // Only the namespace is reserved: a key that merely begins with the word is the operator's,
        // and so is the bare word holding a string.
        std::fs::write(
            &path,
            "[attributes]\nsupervisor_team = \"ops\"\nsupervisor = \"night shift\"\n",
        )
        .expect("write");
        let attributes = ClientConfig::load(&path).expect("loads").attributes;
        assert_eq!(attributes["supervisor_team"], "ops");
        assert_eq!(attributes["supervisor"], "night shift");
    }

    /// Verifies: CLT-client-measures
    #[test]
    fn non_string_attributes_are_rejected() {
        let err =
            toml::from_str::<ClientConfig>("[attributes]\nport = 80\n").expect_err("an integer");
        assert!(
            err.to_string()
                .contains("[attributes] \"port\": expected a string"),
            "{err}"
        );
        assert!(toml::from_str::<ClientConfig>("[attributes]\nteam.name = \"ops\"\n").is_err());
    }

    /// A file written for an earlier version may still hold `[auth]`, with any of the keys it
    /// took then. It loads — a Client the Server updated must keep connecting — the notice names
    /// the section, and nothing from it reaches the connection: no `Authorization` value, and the
    /// effective configuration reported upstream carries none of its secrets.
    /// Verifies: SEC-admission-bootstrap-ca-optional, CLT-installed-service-and-layout
    /// Verifies: SEC-enrolment-bootstrap-or-token
    #[test]
    fn a_leftover_auth_section_is_ignored_with_a_notice() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(crate::config::init::FILE_NAME);
        for section in [
            "[auth]\nbearer_token = \"s3cret\"\n",
            "[auth]\nusername = \"fleet\"\npassword = \"s3cret\"\n",
            "[auth]\nbearer_token = \"s3cret\"\nusername = \"fleet\"\n",
            "[auth]\n",
        ] {
            std::fs::write(
                &path,
                format!("endpoint = \"wss://fleet:4320/v1/opamp\"\n{section}"),
            )
            .expect("write");
            let config = ClientConfig::load(&path).expect("a leftover [auth] still loads");

            let notice = config.leftover_auth_notice().expect("a notice");
            assert!(notice.contains("[auth]"), "{notice}");

            let connection = crate::connection::transport::connection(&config).expect("connection");
            assert_eq!(connection.authorization, None, "{section:?} was sent");
            let source = config.source.expect("source");
            assert!(!source.contains("s3cret"), "{source}");
        }

        std::fs::write(&path, "endpoint = \"wss://fleet:4320/v1/opamp\"\n").expect("write");
        let clean = ClientConfig::load(&path).expect("loads");
        assert_eq!(clean.leftover_auth_notice(), None, "no section, no notice");
    }

    /// Where `supervisor_dir` is the state directory, no Supervisor takes the name of an entry the
    /// Client keeps there, and the refusal names the Supervisor and the entry; under the default
    /// root the same names are Supervisors like any other. A Supervisor's directory is never the
    /// state directory or one that holds it (CLT-service-accounts-sysusers-network §21 and §24).
    /// Verifies: CLT-service-accounts-sysusers-network
    #[test]
    fn a_supervisor_never_takes_a_directory_of_the_clients() {
        let state = Path::new("/var/lib/opamp-fleet/state");
        let shared = ClientConfig {
            state_dir: state.to_path_buf(),
            supervisor_dir: Some(state.to_path_buf()),
            ..ClientConfig::default()
        };
        let apart = ClientConfig {
            state_dir: state.to_path_buf(),
            ..ClientConfig::default()
        };
        for name in [
            "instance-uid",
            "config",
            "packages",
            "logs",
            "gateway-packages",
            "supervisors",
        ] {
            parse_instance_name(name).expect("a name a Supervisor could carry");
            let error = shared
                .check_supervisor_dir(name)
                .expect_err("the Client's own entry");
            assert!(error.contains(&format!("{name:?}")), "{error}");
            assert!(error.contains("the Client keeps"), "{error}");
            apart
                .check_supervisor_dir(name)
                .expect("a Supervisor beneath the default root");
        }
        assert!(shared
            .check_supervisor_dir("logs")
            .expect_err("logs")
            .contains("default log directory"));
        shared
            .check_supervisor_dir("agent")
            .expect("a name of its own");

        let above = ClientConfig {
            state_dir: state.to_path_buf(),
            supervisor_dir: Some(PathBuf::from("/var/lib/opamp-fleet")),
            ..ClientConfig::default()
        };
        let error = above
            .check_supervisor_dir("state")
            .expect_err("the state directory itself");
        assert!(error.contains("\"state\""), "{error}");
        above.check_supervisor_dir("agent").expect("beside it");
    }

    /// A tombstone name ([`crate::reconfigure::tombstone_name`]) names the Supervisor whose
    /// directory it holds, and is no name a Supervisor can carry
    /// (PKG-versions-high-water-mark-floor §13).
    /// Verifies: CLT-plugins-act-through-the-core
    #[test]
    fn a_tombstone_names_its_supervisor_and_no_supervisor_carries_one() {
        for supervisor in ["agent", "a-b", "x1"] {
            let tomb = crate::reconfigure::tombstone_name(supervisor);
            assert_eq!(tombstone_of(&tomb), Some(supervisor), "{tomb}");
            assert!(parse_instance_name(&tomb).is_err(), "{tomb}");
            assert_ne!(
                tomb,
                crate::reconfigure::tombstone_name(supervisor),
                "each is fresh"
            );
        }
        for name in [
            "agent",
            ".purge-agent",
            ".purge-agent-",
            ".purge-agent-1G",
            ".purge--1f",
            ".purge-Agent-1f",
            "purge-agent-1f",
        ] {
            assert_eq!(tombstone_of(name), None, "{name}");
        }
    }

    /// Only the nonce a tombstone name is made with marks one: a directory an operator named
    /// alike is no tombstone, so neither a start nor a purge removes it
    /// (CLT-service-accounts-sysusers-network §25).
    /// Verifies: CLT-service-accounts-sysusers-network
    #[test]
    fn a_directory_named_alike_is_no_tombstone() {
        for name in [
            ".purge-foo-abc",
            ".purge-backup-20241001",
            ".purge-agent-18f3a2b4c5d6e7f8",
            ".purge-agent-18F3A2B4C5D6E7F80",
        ] {
            assert_eq!(tombstone_of(name), None, "{name}");
        }
        assert_eq!(
            tombstone_of(".purge-agent-18f3a2b4c5d6e7f80"),
            Some("agent")
        );
    }

    /// Verifies: CLT-plugins-act-through-the-core
    #[test]
    fn duplicate_supervisor_names_are_rejected() {
        let cfg: ClientConfig = toml::from_str(
            r#"
            [[supervisor]]
            type = "command"
            name = "twin"
            [[supervisor]]
            type = "collector"
            name = "twin"
            "#,
        )
        .expect("parses; the duplicate is a semantic error");
        assert!(cfg.check_supervisor_names().is_err());
    }

    /// `load` is the single place the redaction happens, so everything downstream — the
    /// effective-configuration report above all — can only ever see the mask.
    #[test]
    fn load_stashes_the_source_already_redacted() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(crate::config::init::FILE_NAME);
        std::fs::write(
            &path,
            "endpoint = \"wss://fleet:4320/v1/opamp\"\n[auth]\nbearer_token = \"s3cret\"\n",
        )
        .expect("write");
        let cfg = ClientConfig::load(&path).expect("loads");
        let source = cfg.source.expect("the file's text is kept");
        assert!(!source.contains("s3cret"), "{source}");
        assert!(source.contains("endpoint = \"wss://fleet:4320/v1/opamp\""));

        // No file, no text: the defaults run and there is nothing truthful to report.
        assert!(ClientConfig::load(&dir.path().join("absent.toml"))
            .expect("defaults")
            .source
            .is_none());
    }

    /// A malformed `verification_key_ml_dsa` is refused in the words of today, with the hex error a
    /// text that is no hex leaves to its cause (DEV-libraries-packaged-before-published §11).
    /// Verifies: DEV-libraries-packaged-before-published, SEC-post-quantum-hybrid
    #[test]
    fn a_malformed_ml_dsa_key_is_refused_with_its_cause() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("supervisor.toml");
        let ed25519 = "07".repeat(32);
        let not_hex = hex::decode("zz").expect_err("no hex");
        for (key, why) in [
            ("zz", format!("not valid hex: {not_hex}")),
            (
                "abcd",
                "an ML-DSA-65 public key is 1952 bytes (3904 hex characters), not 2".to_string(),
            ),
        ] {
            std::fs::write(
                &path,
                format!(
                    "[packages]\nverification_key = \"{ed25519}\"\nverification_key_ml_dsa = \"{key}\"\n"
                ),
            )
            .expect("write");
            assert_eq!(
                ClientConfig::load(&path).expect_err(key),
                format!(
                    "{}: [packages].verification_key_ml_dsa is not an ML-DSA-65 public key: {why}",
                    path.display()
                )
            );
        }
    }

    /// `verification_key_ml_dsa` loads beside `verification_key` as the ML-DSA-65 key; alone, or
    /// malformed, it fails the start naming the key (SEC-post-quantum-hybrid §20).
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn an_ml_dsa_key_loads_only_beside_the_ed25519_key_and_only_well_formed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("supervisor.toml");
        let ml_dsa = "ab".repeat(hivevm_pki::ML_DSA_65_PUBLIC_KEY_LEN);
        let ed25519 = "07".repeat(32);

        std::fs::write(
            &path,
            format!("[packages]\nverification_key = \"{ed25519}\"\nverification_key_ml_dsa = \"{ml_dsa}\"\n"),
        )
        .expect("write");
        let loaded = ClientConfig::load(&path).expect("both keys load");
        assert_eq!(loaded.package_key(), Some(&[7u8; 32][..]));
        assert_eq!(
            loaded.package_key_ml_dsa(),
            Some(&[0xab; hivevm_pki::ML_DSA_65_PUBLIC_KEY_LEN][..])
        );

        for (body, why) in [
            (format!("verification_key_ml_dsa = \"{ml_dsa}\""), "without"),
            (
                format!("verification_key = \"{ed25519}\"\nverification_key_ml_dsa = \"abcd\""),
                "1952",
            ),
            (
                format!("verification_key = \"{ed25519}\"\nverification_key_ml_dsa = \"zz\""),
                "hex",
            ),
        ] {
            std::fs::write(&path, format!("[packages]\n{body}\n")).expect("write");
            let err = ClientConfig::load(&path).expect_err(&body);
            assert!(err.contains("verification_key_ml_dsa"), "{body}: {err}");
            assert!(err.contains(why), "{body}: {err}");
        }

        std::fs::write(
            &path,
            format!("[packages]\nverification_key = \"{ed25519}\"\n"),
        )
        .expect("write");
        assert!(ClientConfig::load(&path)
            .expect("the Ed25519 key alone loads as today")
            .package_key_ml_dsa()
            .is_none());
    }

    /// Without ML-DSA-65 in the build, the capability passed as absent, `verification_key_ml_dsa`
    /// fails the start naming the key and the feature, a well-formed key beside the Ed25519 one
    /// included; the Ed25519 key alone loads as before (SEC-post-quantum-hybrid §29).
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn without_ml_dsa_65_an_ml_dsa_key_fails_the_start() {
        let path = Path::new("supervisor.toml");
        let load = |text: String| {
            toml::from_str::<ClientConfig>(&text)
                .expect("parses")
                .checked(path, false, crate::error::with_causes)
        };
        let ml_dsa = "ab".repeat(hivevm_pki::ML_DSA_65_PUBLIC_KEY_LEN);
        let ed25519 = "07".repeat(32);
        for body in [
            format!("verification_key = \"{ed25519}\"\nverification_key_ml_dsa = \"{ml_dsa}\""),
            format!("verification_key_ml_dsa = \"{ml_dsa}\""),
        ] {
            let err = load(format!("[packages]\n{body}\n")).expect_err(&body);
            assert_eq!(
                err,
                "supervisor.toml: [packages].verification_key_ml_dsa is set, and this Client is \
                 built without the post-quantum feature, so it cannot check an ML-DSA-65 \
                 signature — install a release build, build with --features post-quantum, or \
                 remove the key",
                "{body}"
            );
        }
        let loaded = load(format!("[packages]\nverification_key = \"{ed25519}\"\n"))
            .expect("the Ed25519 key alone loads");
        assert_eq!(loaded.package_key(), Some(&[7u8; 32][..]));
        assert!(loaded.package_key_ml_dsa().is_none());
    }

    /// `[attributes]` cannot state which package signatures the Client requires, however TOML
    /// spells the key: the start fails naming it (SEC-post-quantum-hybrid §22).
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn the_hybrid_attribute_cannot_be_configured() {
        for text in [
            "[attributes]\n\"opamp_fleet.package.signature\" = \"ed25519+ml-dsa-65\"\n",
            "[attributes]\nopamp_fleet.package.signature = \"ed25519+ml-dsa-65\"\n",
        ] {
            let err = toml::from_str::<ClientConfig>(text)
                .expect_err(text)
                .to_string();
            assert!(
                err.contains("opamp_fleet.package.signature"),
                "{text}: {err}"
            );
            assert!(err.contains("verification_key_ml_dsa"), "{text}: {err}");
        }
    }

    /// `[enrolment]` loads with its two keys and reads no file; half of it fails the start naming
    /// the key missing, and no `[tls]` pair is needed beside it (SEC-enrolment-bootstrap-or-token
    /// §31).
    /// Verifies: SEC-enrolment-bootstrap-or-token
    #[test]
    fn the_enrolment_section_takes_both_keys_and_no_pair() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("supervisor.toml");
        let missing = dir.path().join("no-such-token");
        std::fs::write(
            &path,
            format!(
                "[enrolment]\ntoken_file = {:?}\nendpoint = \"wss://fleet.example:4321/v1/opamp\"\n",
                missing.display().to_string()
            ),
        )
        .expect("write");
        let loaded = ClientConfig::load_held(&path).expect("a load reads no token file");
        assert_eq!(loaded.enrolment_token_file(), Some(missing.as_path()));
        loaded
            .check_admission()
            .expect("a token stands in for the pair");
        assert!(loaded.enrolling_by_token().is_none(), "no token read yet");
        for (body, key) in [
            ("token_file = \"t\"", "[enrolment] endpoint"),
            (
                "endpoint = \"wss://fleet.example/v1/opamp\"",
                "[enrolment] token_file",
            ),
            (
                "token_file = \"t\"\nendpoint = \"ftp://fleet.example/v1/opamp\"",
                "[enrolment] endpoint",
            ),
        ] {
            std::fs::write(&path, format!("[enrolment]\n{body}\n")).expect("write");
            let err = ClientConfig::load(&path).expect_err(body);
            assert!(err.contains(key), "{body}: {err}");
        }
    }

    /// The token file is deleted through no link: a link at its name goes, its target stays, and
    /// a file already gone is no error (SEC-enrolment-bootstrap-or-token §31).
    /// Verifies: SEC-enrolment-bootstrap-or-token
    #[test]
    fn a_spent_token_file_is_deleted_and_a_link_at_it_as_a_link() {
        let dir = tempfile::tempdir().expect("tempdir");
        let token = dir.path().join("token");
        let config = ClientConfig {
            enrolment: Some(EnrolmentConfig {
                token_file: Some(token.clone()),
                endpoint: Some("wss://fleet.example/v1/opamp".to_string()),
                token: None,
            }),
            ..ClientConfig::default()
        };
        std::fs::write(&token, "ofe1.aWQ.c2VjcmV0\n").expect("write");
        assert_eq!(config.forget_enrolment_token(), Ok(Some(token.clone())));
        assert!(!token.exists());
        assert_eq!(config.forget_enrolment_token(), Ok(None));
        #[cfg(unix)]
        {
            let target = dir.path().join("target");
            std::fs::write(&target, "kept").expect("write");
            std::os::unix::fs::symlink(&target, &token).expect("link");
            assert_eq!(config.forget_enrolment_token(), Ok(Some(token.clone())));
            assert!(target.exists(), "the link's target stays");
        }
    }
}
