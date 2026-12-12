//! The Server's own configuration — TOML, from `server.toml` and its environment
//! (DEV-ten-crates-drivers-apart, SRV-configuration-toml-and-environment).

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use opamp::proto::{Header, Headers, OpAmpConnectionSettings, TelemetryConnectionSettings};
use serde::de::IgnoredAny;
use serde::Deserialize;

use crate::fleet::{ConnectionOffer, TelemetryOffer};

/// The default Agent-plane address: the Baseline's port, on the loopback (SEC-tls13-bounded-input-capped-waits). Serving the
/// estate is a line an operator writes deliberately, together with the TLS it needs.
pub const DEFAULT_LISTEN: &str = "127.0.0.1:4320";

/// The default Operator-plane address (SEC-tls13-bounded-input-capped-waits): the port above the protocol's, on loopback.
/// Loopback because that plane is open until `[rest.auth]` guards it (SEC-admission-bootstrap-ca-optional) — until then its
/// reachability *is* its protection, so publishing it is a line an operator writes deliberately.
pub const DEFAULT_REST_LISTEN: &str = "127.0.0.1:4321";

/// `server.toml`. Every setting has a default; unknown keys are rejected so a typo fails loudly at
/// startup instead of silently applying a default.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServerConfig {
    /// Address and port the **Agent plane** binds: the OpAMP endpoint and the package download
    /// route the offers point at (SEC-tls13-bounded-input-capped-waits).
    #[serde(default = "default_listen")]
    pub listen: SocketAddr,
    /// The **Operator plane** — REST API, API docs, and the bundled UI — on its own listener
    /// (SEC-tls13-bounded-input-capped-waits). Absent means the default, which is loopback.
    #[serde(default)]
    pub rest: RestConfig,
    /// Where the Server keeps what it keeps on its own disk, one subdirectory per domain
    /// (SRV-state-stores-contract-pair): created owner-only when missing, and holding nothing but its fixed layout.
    /// `fleet-data` where it is not named, read through [`data_dir`](Self::data_dir); refused with
    /// PostgreSQL and S3, which keep nothing on the disk
    /// (SRV-state-stores-contract-pair §1).
    pub data_dir: Option<PathBuf>,
    /// Refused at startup: the state lives under `data_dir` (SRV-state-stores-contract-pair), and `server migrate` moves
    /// an older installation there. Read only so that a leftover key can be named.
    pub config_dir: Option<IgnoredAny>,
    /// TLS for the Agent plane, and for the Operator plane unless `[rest.tls]` names its own
    /// (SEC-tls13-bounded-input-capped-waits). Required: a Server without it is refused at startup. It is an
    /// `Option` only so that its absence can be named.
    pub tls: Option<TlsConfig>,
    /// Refused at startup: the Agent plane admits by client certificate alone and has no credential
    /// of its own (SEC-admission-bootstrap-ca-optional §1). Read only so that a leftover section can be named.
    pub auth: Option<IgnoredAny>,
    /// Optional connection settings offered to the fleet (SEC-connection-settings-never-plaintext); absent means none.
    pub connection_offer: Option<ConnectionOfferConfig>,
    /// Optional certificate authority for signing Agent CSRs (SEC-admission-bootstrap-ca-optional); absent means the Server
    /// issues nothing and does not declare `AcceptsConnectionSettingsRequest`.
    pub client_ca: Option<ClientCaConfig>,
    /// Optional destinations for the Agents' own telemetry (CLT-agent-and-gateway-measures); absent means none is
    /// offered and no Agent reports any.
    pub telemetry_offer: Option<TelemetryOfferConfig>,
    /// Refused at startup, like `config_dir` (SRV-state-stores-contract-pair). Read only so that a leftover key can be
    /// named.
    pub packages_dir: Option<IgnoredAny>,
    /// How the Server checks the signatures on its Package entries (PKG-signed-packages-and-delivery).
    #[serde(default)]
    pub packages: PackagesConfig,
    /// Where the artifacts' bytes are kept: the filesystem under `data_dir`, or a bucket of an
    /// S3-compatible object store (SRV-state-stores-contract-pair).
    #[serde(default)]
    pub blobs: BlobsConfig,
    /// Where the Server keeps its records: files under `data_dir`, or one PostgreSQL database
    /// (SRV-state-stores-contract-pair).
    #[serde(default)]
    pub database: DatabaseConfig,
    /// Refused at startup: every package is offered as a path the Client resolves against its own
    /// endpoint, and a Client downloads from no other host (PKG-signed-packages-and-delivery). Read only so that a leftover
    /// key can be named.
    pub advertised_url: Option<IgnoredAny>,
    /// The largest OpAMP message the Server accepts or sends, on either transport and in either
    /// direction. The Baseline requires the limit, recommends this default, and asks that it be
    /// configurable — a fleet of small status reports can be served with far less.
    #[serde(default = "default_max_message_size")]
    pub max_message_size_bytes: usize,
    /// The largest package artifact the REST API accepts on upload (PKG-signed-packages-and-delivery). Nothing to do with
    /// the OpAMP message limit above: a package is a *program*, routinely hundreds of megabytes,
    /// and it travels over the REST plane, never in an OpAMP message.
    #[serde(default = "default_max_package_size")]
    pub max_package_size_bytes: usize,
    /// The total size of all stored package artifacts the REST API keeps before it refuses a new
    /// upload (PKG-signed-packages-and-delivery). Where `max_package_size_bytes` bounds one artifact, this bounds the whole
    /// store — so a caller cannot fill the disk by uploading many artifacts under distinct names.
    /// `0` is refused at load.
    #[serde(default = "default_max_total_package_size")]
    pub max_total_package_bytes: u64,
    /// How long an Agent that declares `ReportsHeartbeat` may be silent before the fleet view calls
    /// it stale (SRV-fleet-record-agents-hosts). Ignored when `[connection_offer]` names a heartbeat interval — the
    /// period this Server asked for is a better answer than a default.
    #[serde(default = "default_stale_after_secs")]
    pub stale_after_secs: u64,
    /// The most Agent records the fleet holds at once. A report bearing a new `instance_uid` past
    /// this ceiling is refused `Unavailable`, so a peer minting fresh self-asserted UIDs (SEC-admission-bootstrap-ca-optional)
    /// cannot exhaust memory or disk; existing Agents keep reporting. The real defence against an
    /// anonymous flood is admission by client certificate (SEC-admission-bootstrap-ca-optional) — this is the backstop behind
    /// it. `0` is refused at load: a fleet that can hold no Agent is a misconfiguration, not a
    /// limit.
    #[serde(default = "default_max_agents")]
    pub max_agents: usize,
    /// The connections the Agent plane holds at once (SEC-tls13-bounded-input-capped-waits). Past it a connection is closed on
    /// accept; the ones held keep working. A fleet larger than the default raises this together
    /// with the process's file-descriptor limit. `0` is refused at load.
    #[serde(default = "default_agent_max_connections")]
    pub max_connections: usize,
    /// The new Agent-plane connections taken a second; one past it is answered `503` with a
    /// spread `Retry-After` (SEC-tls13-bounded-input-capped-waits §4). `0` is
    /// refused at load.
    #[serde(default = "default_max_new_connections_per_sec")]
    pub max_new_connections_per_sec: u32,
    /// How long an orderly shutdown spreads the closing of the WebSocket sessions over, in seconds,
    /// from 0 to 300; 0 closes them all at once
    /// (SRV-peer-is-host-or-certificate §3).
    #[serde(default = "default_drain_secs")]
    pub drain_secs: u64,
    /// The planes this instance opens, `"agent"` and `"operator"`, both by default
    /// (SRV-peer-is-host-or-certificate §22). Read through [`planes`](Self::planes), which
    /// answers what the checks at load admitted.
    #[serde(default = "default_planes")]
    pub planes: Vec<String>,
    /// The bootstrap CA a host enrols with (SEC-admission-bootstrap-ca-optional §17); absent means no host enrols, and
    /// an operator provisions every certificate.
    pub enrolment: Option<EnrolmentConfig>,
    /// How repeated admission failures from one peer address are throttled (SEC-admission-bootstrap-ca-optional §19).
    #[serde(default)]
    pub admission_throttle: AdmissionThrottleConfig,
    /// How large the audit record grows and how much of it is kept (SEC-append-only-audit-record), and the audit key
    /// on the token.
    #[serde(default)]
    pub audit: AuditConfig,
    /// The PKCS#11 token the CA keys and the audit key may live on
    /// (SEC-admission-bootstrap-ca-optional);
    /// absent, every CA key is a file and there is no audit key.
    pub pkcs11: Option<Pkcs11Config>,
    /// How often an admitted peer may be heard on the Agent plane (SEC-tls13-bounded-input-capped-waits).
    #[serde(default)]
    pub agent_rate_limit: AgentRateLimitConfig,
}

/// The `[agent_rate_limit]` section (SEC-tls13-bounded-input-capped-waits §22). Every key has a default, and none is `0`:
/// no value switches the limit off.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct AgentRateLimitConfig {
    /// Tokens a host's or an Agent's bucket gains per second.
    pub messages_per_sec: u32,
    /// That bucket's capacity; a new bucket starts full.
    pub burst: u32,
    /// Tokens the aggregate bucket of a host marked as a Gateway gains per second.
    pub gateway_messages_per_sec: u32,
    /// The aggregate bucket's capacity.
    pub gateway_burst: u32,
}

impl Default for AgentRateLimitConfig {
    fn default() -> Self {
        let limits = crate::trust::agent_rate::Limits::default();
        AgentRateLimitConfig {
            messages_per_sec: limits.messages_per_sec,
            burst: limits.burst,
            gateway_messages_per_sec: limits.gateway_messages_per_sec,
            gateway_burst: limits.gateway_burst,
        }
    }
}

impl AgentRateLimitConfig {
    /// The limits the buckets count by.
    #[must_use]
    pub fn limits(&self) -> crate::trust::agent_rate::Limits {
        crate::trust::agent_rate::Limits {
            messages_per_sec: self.messages_per_sec,
            burst: self.burst,
            gateway_messages_per_sec: self.gateway_messages_per_sec,
            gateway_burst: self.gateway_burst,
        }
    }

    fn check(&self) -> Result<(), String> {
        for (key, value) in [
            ("messages_per_sec", self.messages_per_sec),
            ("burst", self.burst),
            ("gateway_messages_per_sec", self.gateway_messages_per_sec),
            ("gateway_burst", self.gateway_burst),
        ] {
            if value == 0 {
                return Err(format!(
                    "[agent_rate_limit] {key} must be greater than zero — the limit is never \
                     switched off; raise it instead"
                ));
            }
        }
        Ok(())
    }
}

/// The Agents a host may speak for at most (SEC-bootstrap-certificates-and-enrolment §11), which the limit has to carry at
/// the fleet's heartbeat (SEC-tls13-bounded-input-capped-waits §23).
const AGENTS_PER_HOST: u64 = 256;

/// The heartbeat the Baseline uses when none is offered.
const BASELINE_HEARTBEAT_SECS: u64 = 30;

/// The `[audit]` section (SRV-state-stores-contract-pair §12): the bound of the
/// record on the store it is kept in. Each key applies to one store; [`check`](Self::check) refuses
/// one set for the other.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct AuditConfig {
    /// On the filesystem store, a file reaching this size is closed and a new one started.
    pub max_file_bytes: Option<u64>,
    /// On the filesystem store, how many files are kept; the oldest past this is deleted.
    pub keep_files: Option<usize>,
    /// On PostgreSQL, how many days an entry is kept before it is pruned.
    pub retain_days: Option<u64>,
    /// The label of the audit key on the `[pkcs11]` token, which signs the heads of the audit
    /// chains. Every instance on one database names the same one, or none.
    pub key_label: Option<String>,
    /// Where every entry is exported to as an OTLP log record; absent, nothing is exported.
    pub export: Option<AuditExportConfig>,
}

/// The `[audit.export]` section
/// (SEC-append-only-audit-record §15):
/// the OTLP/HTTP endpoint every entry of the audit record is sent to as a log record,
/// over TLS 1.3, plaintext to a loopback IP literal alone. The Server authenticates to it with
/// nothing beyond TLS.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuditExportConfig {
    /// The full OTLP/HTTP URL of the logs, its path included: `https://`, or `http://` to
    /// 127.0.0.1 or ::1 alone.
    pub endpoint: String,
    /// One PEM root for a receiver whose certificate no public root signs.
    pub ca_file: Option<PathBuf>,
}

impl AuditExportConfig {
    fn check(&self) -> Result<(), String> {
        // Q-1: the record is never sent unencrypted beyond the loopback.
        let endpoint = &self.endpoint;
        match endpoint.split_once("://").map(|(scheme, _)| scheme) {
            Some("https") => Ok(()),
            Some("http")
                if fleet_transport::loopback::is_loopback_literal(
                    fleet_transport::loopback::host_of(endpoint),
                ) =>
            {
                Ok(())
            }
            Some("http") => Err(format!(
                "[audit.export] endpoint {endpoint}: plaintext is for 127.0.0.1 and ::1 alone — \
                 use https://"
            )),
            _ => Err(format!(
                "[audit.export] endpoint {endpoint} must start with https:// (http:// only to \
                 127.0.0.1 or ::1)"
            )),
        }
    }
}

/// The `[pkcs11]` section
/// (SEC-admission-bootstrap-ca-optional §35):
/// the module the Server loads, the token it signs on, and the file of the user PIN.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pkcs11Config {
    /// The path of the PKCS#11 library.
    pub module: PathBuf,
    /// The label of the token.
    pub token_label: String,
    /// The file holding the user PIN, readable by its owner and group alone and written by its
    /// owner alone. The PIN is never written into `server.toml`.
    pub pin_file: PathBuf,
}

/// How many days an entry is kept on PostgreSQL where `[audit] retain_days` is not set.
pub const DEFAULT_RETAIN_DAYS: u64 = 365;

/// The most days `[audit] retain_days` keeps an entry: a century, longer than any duty to keep a
/// record, and far inside PostgreSQL's range of times, which a cutoff past about 2.4 million days
/// would leave, failing every prune.
pub const MAX_RETAIN_DAYS: u64 = 36_500;

impl AuditConfig {
    /// The filesystem store's bounds, the defaults where a key is not set.
    #[must_use]
    pub fn limits(&self) -> crate::stores::audit_log::Limits {
        let defaults = crate::stores::audit_log::Limits::default();
        crate::stores::audit_log::Limits {
            max_file_bytes: self.max_file_bytes.unwrap_or(defaults.max_file_bytes),
            keep_files: self.keep_files.unwrap_or(defaults.keep_files),
        }
    }

    /// How many days an entry is kept on PostgreSQL, the default where the key is not set.
    #[must_use]
    pub fn retain_days(&self) -> u64 {
        self.retain_days.unwrap_or(DEFAULT_RETAIN_DAYS)
    }

    /// Each key against the store `store` names: one set for the other store fails naming it, and
    /// none bounds the record to nothing — the record is never switched off.
    fn check(&self, store: &str) -> Result<(), String> {
        let postgres = store == "postgres";
        let (wrong, right) = if postgres {
            ("\"postgres\"", "retain_days")
        } else {
            ("\"fs\"", "max_file_bytes and keep_files")
        };
        for (key, set, applies) in [
            ("max_file_bytes", self.max_file_bytes.is_some(), !postgres),
            ("keep_files", self.keep_files.is_some(), !postgres),
            ("retain_days", self.retain_days.is_some(), postgres),
        ] {
            if set && !applies {
                return Err(format!(
                    "[audit] {key} is set but [database] store is {wrong} — on this store the \
                     record is bounded by {right}; remove {key}"
                ));
            }
        }
        for (key, zero) in [
            ("max_file_bytes", self.max_file_bytes == Some(0)),
            ("keep_files", self.keep_files == Some(0)),
            ("retain_days", self.retain_days == Some(0)),
        ] {
            if zero {
                return Err(format!(
                    "[audit] {key} must be greater than 0 — the record is never switched off"
                ));
            }
        }
        if let Some(days) = self.retain_days.filter(|days| *days > MAX_RETAIN_DAYS) {
            return Err(format!(
                "[audit] retain_days is {days}, more than {MAX_RETAIN_DAYS} — a century is the \
                 longest the record is kept"
            ));
        }
        self.export
            .as_ref()
            .map_or(Ok(()), AuditExportConfig::check)
    }
}

/// The `[packages]` section (PKG-signed-packages-and-delivery): the operator's public key, against which the Server checks
/// every entry's signature — as feedback only. The Agent's own check decides what is installed.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackagesConfig {
    /// The hex-encoded Ed25519 public key, in the format the Client's `[packages]
    /// verification_key` uses. Absent, every signature is reported `unchecked`.
    pub verification_key: Option<String>,
    /// The hex-encoded ML-DSA-65 public key, in the format the Client's `[packages]
    /// verification_key_ml_dsa` uses (PKG-signatures-hybrid-ml-dsa §6). Absent, every ML-DSA-65
    /// signature is reported `unchecked`.
    pub verification_key_ml_dsa: Option<String>,
}

impl PackagesConfig {
    /// The decoded ML-DSA-65 key, or `None` when none is set (PKG-signatures-hybrid-ml-dsa §6).
    ///
    /// # Errors
    /// Returns an error naming the key when it is not hex or not the 1 952 bytes of an ML-DSA-65
    /// public key, or when the build carries no ML-DSA-65.
    pub fn verification_key_ml_dsa(
        &self,
    ) -> Result<Option<fleet_core::package::pair::MlDsa65Key>, String> {
        self.verification_key_ml_dsa
            .as_deref()
            .map(|text| {
                fleet_core::package::pair::MlDsa65Key::from_hex(text)
                    .map_err(|e| format!("[packages] verification_key_ml_dsa: {e}"))
            })
            .transpose()
    }

    /// Whether the ML-DSA-65 key may stand in this build: `ml_dsa_65` is whether the build
    /// carries ML-DSA-65, as `fleet_pki::ml_dsa::available` answers (DEV-post-quantum-in-tls-pki
    /// §5). A build without the `post-quantum` feature has no check to hold the key to, so a key
    /// named there fails the start (PKG-signatures-hybrid-ml-dsa §14). With the feature, whether
    /// it decodes.
    ///
    /// # Errors
    /// Returns an error naming the key and the feature, or what is wrong with the key.
    pub fn check_ml_dsa_key(&self, ml_dsa_65: bool) -> Result<(), String> {
        if ml_dsa_65 {
            self.verification_key_ml_dsa()?;
        } else if self.verification_key_ml_dsa.is_some() {
            return Err(
                "[packages] verification_key_ml_dsa is set, and this Server is built without the \
                 post-quantum feature, so it cannot check an ML-DSA-65 signature — run a release \
                 build, build with --features post-quantum, or remove the key; without it the \
                 signatures are still stored and offered, each reported unchecked"
                    .to_string(),
            );
        }
        Ok(())
    }

    /// The decoded key, or `None` when none is set.
    ///
    /// # Errors
    /// Returns an error naming the key when it is not hex or not the 32 bytes of an Ed25519
    /// public key.
    pub fn verification_key(&self) -> Result<Option<Vec<u8>>, String> {
        let Some(text) = &self.verification_key else {
            return Ok(None);
        };
        let key = hex::decode(text.trim())
            .map_err(|e| format!("[packages] verification_key is not valid hex: {e}"))?;
        if key.len() != ring::signature::ED25519_PUBLIC_KEY_LEN {
            return Err(format!(
                "[packages] verification_key must be the {} bytes of an Ed25519 public key \
                 ({} hex characters), not {} bytes",
                ring::signature::ED25519_PUBLIC_KEY_LEN,
                ring::signature::ED25519_PUBLIC_KEY_LEN * 2,
                key.len()
            ));
        }
        Ok(Some(key))
    }
}

/// The `[blobs]` section (SRV-state-stores-contract-pair §14): which store keeps the artifacts' bytes. One store,
/// the filesystem by default; both are supported in production.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlobsConfig {
    /// `"fs"`, one file per blob under `data_dir/blobs/`, or `"s3"`, one object per blob in the
    /// bucket `[blobs.s3]` names. A string rather than an enum so that any other value is refused
    /// by [`check`](Self::check), naming the key.
    #[serde(default = "default_blob_store")]
    pub store: String,
    /// The bucket, when `store = "s3"`; refused beside `store = "fs"`.
    pub s3: Option<S3BlobsConfig>,
}

impl Default for BlobsConfig {
    fn default() -> Self {
        BlobsConfig {
            store: default_blob_store(),
            s3: None,
        }
    }
}

fn default_blob_store() -> String {
    "fs".to_string()
}

impl BlobsConfig {
    /// The bucket's settings when the store is S3, `None` when it is the filesystem.
    #[must_use]
    pub fn s3(&self) -> Option<&S3BlobsConfig> {
        self.s3.as_ref().filter(|_| self.store == "s3")
    }

    /// Loud validation (SRV-state-stores-contract-pair §14, §17 and §18): a known store, the bucket's section exactly
    /// when the store is S3, and an S3 connection that stays off plaintext and holds no half of a
    /// key pair.
    fn check(&self) -> Result<(), String> {
        match (self.store.as_str(), &self.s3) {
            ("fs", None) => Ok(()),
            ("fs", Some(_)) => Err(
                "[blobs.s3] is set but [blobs] store is \"fs\" — set store = \"s3\" to keep \
                 the artifacts in the bucket, or remove [blobs.s3]"
                    .to_string(),
            ),
            ("s3", None) => Err(
                "[blobs] store = \"s3\" needs a [blobs.s3] section naming endpoint, bucket and \
                 region"
                    .to_string(),
            ),
            ("s3", Some(s3)) => s3.check(),
            (other, _) => Err(format!(
                "[blobs] store must be \"fs\" or \"s3\", not {other:?}"
            )),
        }
    }
}

/// The `[blobs.s3]` section (SRV-state-stores-contract-pair §16–§18): the one bucket that keeps the artifacts,
/// and how the Server reaches it. Every setting of the connection is here and nowhere else; the
/// Server reads no `AWS_*` variable that would change one.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct S3BlobsConfig {
    /// The store's URL, `https://`; `http://` only to 127.0.0.1 or ::1 (SRV-state-stores-contract-pair §17).
    pub endpoint: String,
    /// The bucket. The Server does not create it.
    pub bucket: String,
    /// The region the requests are signed for.
    pub region: String,
    /// Where under the bucket the Server's keys live: empty, or ending in `/`. Objects are kept at
    /// `<prefix>blobs/<sha256>`, an upload in progress at `<prefix>staging/<random>`.
    #[serde(default)]
    pub prefix: String,
    /// One PEM root for a store whose certificate no public root signs.
    pub ca_file: Option<PathBuf>,
    /// The key ID of a static key pair, set together with `secret_access_key_file`. Without both,
    /// the Server uses its platform's workload identity (SRV-state-stores-contract-pair §18).
    pub access_key_id: Option<String>,
    /// The file holding the secret of that key pair, readable by its owner and group alone.
    pub secret_access_key_file: Option<PathBuf>,
}

impl std::fmt::Debug for S3BlobsConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("S3BlobsConfig")
            .field("endpoint", &self.endpoint)
            .field("bucket", &self.bucket)
            .field("region", &self.region)
            .field("prefix", &self.prefix)
            .field("ca_file", &self.ca_file)
            .field(
                "access_key_id",
                &self.access_key_id.as_ref().map(|_| "<set>"),
            )
            .field("secret_access_key_file", &self.secret_access_key_file)
            .finish()
    }
}

impl S3BlobsConfig {
    /// Whether the endpoint is plaintext, which [`check`](Self::check) allows on the loopback
    /// alone.
    #[must_use]
    pub fn allows_http(&self) -> bool {
        fleet_transport::loopback::is_plaintext(&self.endpoint)
    }

    fn check(&self) -> Result<(), String> {
        // Q-1: a package is never sent unencrypted beyond the loopback, to the store neither.
        let endpoint = &self.endpoint;
        match endpoint.split_once("://").map(|(scheme, _)| scheme) {
            Some("https") => {}
            Some("http")
                if fleet_transport::loopback::is_loopback_literal(
                    fleet_transport::loopback::host_of(endpoint),
                ) => {}
            Some("http") => {
                return Err(format!(
                    "[blobs.s3] endpoint {endpoint}: plaintext is for 127.0.0.1 and ::1 alone — \
                     use https://"
                ))
            }
            _ => {
                return Err(format!(
                    "[blobs.s3] endpoint {endpoint} must start with https:// (http:// only to \
                     127.0.0.1 or ::1)"
                ))
            }
        }
        for (key, value) in [("bucket", &self.bucket), ("region", &self.region)] {
            if value.trim().is_empty() {
                return Err(format!("[blobs.s3] {key} must not be empty"));
            }
        }
        let prefix = &self.prefix;
        if !prefix.is_empty()
            && (!prefix.ends_with('/')
                || prefix.starts_with('/')
                || prefix
                    .split('/')
                    .rev()
                    .skip(1)
                    .any(|segment| segment.is_empty() || segment == "." || segment == ".."))
        {
            return Err(format!(
                "[blobs.s3] prefix {prefix:?} must be empty or end in `/`, with no empty, `.` or \
                 `..` segment, e.g. \"fleet/\""
            ));
        }
        // `object_store` percent-encodes these in a key it builds, so the Server's keys would
        // not be the ones it lists under the prefix: refused here rather than at the first upload.
        if let Some(c) = prefix
            .chars()
            .find(|c| !c.is_ascii() || c.is_ascii_control() || "\\{^}%`]\">[~<#|*?".contains(*c))
        {
            return Err(format!(
                "[blobs.s3] prefix {prefix:?} holds {c:?}, which the S3 client would \
                 percent-encode — use letters, digits and - _ . / ! ' ( ) & $ @ = ; : + , and \
                 space"
            ));
        }
        if self.access_key_id.is_some() != self.secret_access_key_file.is_some() {
            return Err(
                "[blobs.s3] access_key_id and secret_access_key_file are set together or not at \
                 all — without both, the Server uses its platform's workload identity"
                    .to_string(),
            );
        }
        Ok(())
    }
}

/// The `[database]` section (SRV-state-stores-contract-pair §1): where the Server keeps its records. One store,
/// the filesystem under `data_dir` by default; both are supported in production.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DatabaseConfig {
    /// `"fs"`, one file per record under `data_dir`, or `"postgres"`, one database that
    /// `[database.postgres]` names. A string rather than an enum so that any other value is
    /// refused by [`check`](Self::check), naming the key.
    #[serde(default = "default_record_store")]
    pub store: String,
    /// The database, when `store = "postgres"`; refused beside `store = "fs"`.
    pub postgres: Option<PostgresConfig>,
    /// How often an instance renews its lease, in seconds; PostgreSQL only
    /// (SRV-peer-is-host-or-certificate §3).
    pub lease_renew_secs: Option<u64>,
    /// How long after its last renewal a lease lapses, in seconds, at least three renewals;
    /// PostgreSQL only.
    pub lease_secs: Option<u64>,
    /// How often an instance writes the presence of the Agents it carries, in seconds, from 10 to
    /// 60; PostgreSQL only (SRV-fleet-record-agents-hosts §4).
    pub presence_interval_secs: Option<u64>,
    /// The connections an instance's pool holds at most, from 2 to 256; PostgreSQL only
    /// (SRV-state-stores-contract-pair §24).
    pub pool_size: Option<usize>,
}

impl Default for DatabaseConfig {
    fn default() -> Self {
        DatabaseConfig {
            store: default_record_store(),
            postgres: None,
            lease_renew_secs: None,
            lease_secs: None,
            presence_interval_secs: None,
            pool_size: None,
        }
    }
}

/// The connections an instance's pool holds at most, by default (SRV-state-stores-contract-pair §24).
pub const DEFAULT_POOL_SIZE: usize = 16;
/// The fewest and the most connections a pool may hold: at least two, so one is left beside a
/// creation of an Agent's record.
const POOL_SIZES: std::ops::RangeInclusive<usize> = 2..=256;

/// How often an instance renews its lease, by default.
const DEFAULT_LEASE_RENEW_SECS: u64 = 10;
/// How long a lease lasts after its last renewal, by default.
const DEFAULT_LEASE_SECS: u64 = 30;
/// The longest renewal interval and lease: an hour, far past any that serves a fleet.
const MAX_LEASE_SECS: u64 = 3600;
/// How often an instance writes the presence of its Agents, by default, and the bounds of it.
const DEFAULT_PRESENCE_INTERVAL_SECS: u64 = 30;
const PRESENCE_INTERVAL_SECS: std::ops::RangeInclusive<u64> = 10..=60;

/// The lease every instance on PostgreSQL holds while it serves
/// (SRV-peer-is-host-or-certificate §3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LeaseTimes {
    /// How often it is renewed.
    pub renew: std::time::Duration,
    /// How long after its last renewal it lapses.
    pub lapse: std::time::Duration,
}

fn default_record_store() -> String {
    "fs".to_string()
}

impl DatabaseConfig {
    /// The database's settings when the records live in PostgreSQL, `None` when they are files.
    #[must_use]
    pub fn postgres(&self) -> Option<&PostgresConfig> {
        self.postgres.as_ref().filter(|_| self.store == "postgres")
    }

    /// The connections the pool holds at most, the default where the key is not set.
    #[must_use]
    pub fn pool_size(&self) -> usize {
        self.pool_size.unwrap_or(DEFAULT_POOL_SIZE)
    }

    /// Hands the pool's size to the `[database.postgres]` section, which opens the database.
    fn carry_pool_size(&mut self) {
        let size = self.pool_size();
        if let Some(postgres) = &mut self.postgres {
            postgres.pool_size = size;
        }
    }

    /// The lease's times, the defaults where a key is not set.
    #[must_use]
    pub fn lease(&self) -> LeaseTimes {
        LeaseTimes {
            renew: std::time::Duration::from_secs(
                self.lease_renew_secs.unwrap_or(DEFAULT_LEASE_RENEW_SECS),
            ),
            lapse: std::time::Duration::from_secs(self.lease_secs.unwrap_or(DEFAULT_LEASE_SECS)),
        }
    }

    /// How often an instance writes the presence of the Agents it carries, the default where the key
    /// is not set; `None` on the filesystem store, which keeps no presence.
    #[must_use]
    pub fn presence_interval(&self) -> Option<std::time::Duration> {
        (self.store == "postgres").then(|| {
            std::time::Duration::from_secs(
                self.presence_interval_secs
                    .unwrap_or(DEFAULT_PRESENCE_INTERVAL_SECS),
            )
        })
    }

    /// The lease keys: PostgreSQL alone has a lease, so with the filesystem store each one set
    /// fails startup naming it; with PostgreSQL a renewal is at least a second and a lease holds at
    /// least three of them.
    fn check_lease(&self) -> Result<(), String> {
        if self.store == "fs" {
            for (key, value) in [
                ("lease_renew_secs", self.lease_renew_secs),
                ("lease_secs", self.lease_secs),
                ("presence_interval_secs", self.presence_interval_secs),
                ("pool_size", self.pool_size.map(|size| size as u64)),
            ] {
                if value.is_some() {
                    return Err(format!(
                        "[database] {key} is set but [database] store is \"fs\" — a lease and \
                         the presence it writes are what an instance on PostgreSQL holds; remove \
                         {key}"
                    ));
                }
            }
            return Ok(());
        }
        let LeaseTimes { renew, lapse } = self.lease();
        if renew.is_zero() || renew.as_secs() > MAX_LEASE_SECS {
            return Err(format!(
                "[database] lease_renew_secs must be from 1 to {MAX_LEASE_SECS}"
            ));
        }
        if lapse.as_secs() > MAX_LEASE_SECS {
            return Err(format!(
                "[database] lease_secs must be at most {MAX_LEASE_SECS}"
            ));
        }
        if let Some(seconds) = self.presence_interval_secs {
            if !PRESENCE_INTERVAL_SECS.contains(&seconds) {
                return Err(format!(
                    "[database] presence_interval_secs must be from {} to {}, not {seconds}",
                    PRESENCE_INTERVAL_SECS.start(),
                    PRESENCE_INTERVAL_SECS.end()
                ));
            }
        }
        if !POOL_SIZES.contains(&self.pool_size()) {
            return Err(format!(
                "[database] pool_size must be from {} to {}, not {}",
                POOL_SIZES.start(),
                POOL_SIZES.end(),
                self.pool_size()
            ));
        }
        if lapse < renew.saturating_mul(3) {
            return Err(format!(
                "[database] lease_secs must hold at least three renewals of lease_renew_secs \
                 ({} s), not {} s",
                renew.as_secs().saturating_mul(3),
                lapse.as_secs()
            ));
        }
        Ok(())
    }

    /// Loud validation (SRV-state-stores-contract-pair §1 and §24): a known store, the database's section exactly
    /// when the store is PostgreSQL, and a connection that stays off plaintext beyond the loopback.
    fn check(&self) -> Result<(), String> {
        self.check_lease()?;
        match (self.store.as_str(), &self.postgres) {
            ("fs", None) => Ok(()),
            ("fs", Some(_)) => Err(
                "[database.postgres] is set but [database] store is \"fs\" — set store = \
                 \"postgres\" to keep the records in the database, or remove [database.postgres]"
                    .to_string(),
            ),
            ("postgres", None) => Err(
                "[database] store = \"postgres\" needs a [database.postgres] section naming host, \
                 dbname, user and password_file"
                    .to_string(),
            ),
            ("postgres", Some(postgres)) => postgres.check(),
            (other, _) => Err(format!(
                "[database] store must be \"fs\" or \"postgres\", not {other:?}"
            )),
        }
    }
}

/// The `[database.postgres]` section (SRV-state-stores-contract-pair §24): the one database that keeps the records,
/// and how the Server reaches it. Every setting of the connection is here and nowhere else; the
/// Server reads no `PG*` variable that would change one.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PostgresConfig {
    /// The database's host name or IP address — what its certificate must name.
    pub host: String,
    /// Its port.
    #[serde(default = "default_postgres_port")]
    pub port: u16,
    /// The database. The Server does not create it.
    pub dbname: String,
    /// The role the Server signs in as. The Server does not create it.
    pub user: String,
    /// The file holding the role's password, readable by its owner and group alone.
    pub password_file: PathBuf,
    /// One PEM root for a database whose certificate no public root signs.
    pub ca_file: Option<PathBuf>,
    /// `false` connects without TLS, which is allowed to a loopback IP literal alone (Q-1).
    #[serde(default = "default_postgres_tls")]
    pub tls: bool,
    /// The connections the pool holds at most: `[database] pool_size`, carried here when the
    /// configuration is loaded.
    #[serde(skip, default = "default_pool_size")]
    pub pool_size: usize,
}

fn default_pool_size() -> usize {
    DEFAULT_POOL_SIZE
}

fn default_postgres_port() -> u16 {
    5432
}

fn default_postgres_tls() -> bool {
    true
}

impl PostgresConfig {
    fn check(&self) -> Result<(), String> {
        for (key, value) in [
            ("host", &self.host),
            ("dbname", &self.dbname),
            ("user", &self.user),
        ] {
            if value.trim().is_empty() {
                return Err(format!("[database.postgres] {key} must not be empty"));
            }
        }
        if self.port == 0 {
            return Err("[database.postgres] port must not be 0".to_string());
        }
        if self.host.starts_with('/') {
            return Err(format!(
                "[database.postgres] host {:?} names a socket directory — the Server connects \
                 over TCP, to a host name or an IP address",
                self.host
            ));
        }
        // Q-1: a credential never crosses a network unencrypted, the database password neither.
        if !self.tls && !fleet_transport::loopback::is_loopback_literal(&self.host) {
            return Err(format!(
                "[database.postgres] tls = false is for a host that is a loopback IP literal \
                 (127.0.0.1 or ::1) alone, and host is {:?} — remove tls = false",
                self.host
            ));
        }
        if !self.tls && self.ca_file.is_some() {
            return Err(
                "[database.postgres] ca_file is set but tls = false — a root verifies nothing \
                 without TLS; remove one of them"
                    .to_string(),
            );
        }
        Ok(())
    }
}

/// The secret in `file`, which no account outside the file's group may read and no account but
/// its owner may write: the key `key` names it in every refusal (SRV-state-stores-contract-pair §18 and
/// 24). Group read is allowed — `0640`, or `0440` with a group of the orchestrator's choice,
/// as Kubernetes mounts a secret with `fsGroup` — and nothing for others, nor group write.
/// Surrounding whitespace is dropped, and an empty secret is refused. The file's bytes and the
/// secret are held in buffers wiped when they are dropped, on every path
/// (SEC-secrets-wiped-client-copies-locked); a caller whose library takes an owned copy makes it at
/// that call.
///
/// # Errors
/// Returns an error naming the key and the file when it cannot be read, is not UTF-8 text, may be
/// read by others or written by its group, or is empty.
pub fn read_secret_file(key: &str, file: &Path) -> Result<zeroize::Zeroizing<String>, String> {
    use std::io::Read as _;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(file)
            .map_err(|e| format!("{key} {}: {e}", file.display()))?
            .permissions()
            .mode();
        if mode & 0o027 != 0 {
            return Err(format!(
                "{key} {} may be read by others or written by its group (mode {:o}) — restrict \
                 it: chmod 600, or 640 to let its group read it",
                file.display(),
                mode & 0o777
            ));
        }
    }
    let failed = |e: std::io::Error| format!("{key} {}: {e}", file.display());
    let mut handle = std::fs::File::open(file).map_err(failed)?;
    // Sized to the file, so the buffer is read at its final size and not grown and left behind.
    let size = handle.metadata().map_err(failed)?.len();
    let mut bytes = zeroize::Zeroizing::new(Vec::with_capacity(
        usize::try_from(size).unwrap_or_default(),
    ));
    handle.read_to_end(&mut bytes).map_err(failed)?;
    let text = std::str::from_utf8(&bytes)
        .map_err(|_| format!("{key} {}: not UTF-8 text", file.display()))?;
    let secret = text.trim();
    if secret.is_empty() {
        return Err(format!("{key} {} is empty", file.display()));
    }
    Ok(zeroize::Zeroizing::new(secret.to_string()))
}

/// The Ed25519 adapter behind [`SignatureVerifier`](crate::domain::packages::SignatureVerifier):
/// the operator's public key from `[packages] verification_key`, checked with `ring`, the provider
/// the Client verifies with (PKG-signed-packages-and-delivery).
pub struct Ed25519Verifier(Vec<u8>);

impl Ed25519Verifier {
    /// `key` is the raw public key, as [`PackagesConfig::verification_key`] decodes it.
    #[must_use]
    pub fn new(key: Vec<u8>) -> Self {
        Ed25519Verifier(key)
    }
}

impl crate::domain::packages::SignatureVerifier for Ed25519Verifier {
    fn verifies(&self, statement: &[u8], signature: &[u8]) -> bool {
        ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, &self.0)
            .verify(statement, signature)
            .is_ok()
    }
}

/// The ML-DSA-65 adapter behind [`SignatureVerifier`](crate::domain::packages::SignatureVerifier):
/// the operator's second public key from `[packages] verification_key_ml_dsa`, checked with the
/// core's pair check, the one the Client verifies with (PKG-signatures-hybrid-ml-dsa §3 and §6). A
/// build without the `post-quantum` feature reads no key, so it makes none
/// (PKG-signatures-hybrid-ml-dsa §14).
pub struct MlDsa65Verifier(fleet_core::package::pair::MlDsa65Key);

impl MlDsa65Verifier {
    /// `key` is the decoded public key, as [`PackagesConfig::verification_key_ml_dsa`] gives it.
    #[must_use]
    pub fn new(key: fleet_core::package::pair::MlDsa65Key) -> Self {
        MlDsa65Verifier(key)
    }
}

impl crate::domain::packages::SignatureVerifier for MlDsa65Verifier {
    fn verifies(&self, statement: &[u8], signature: &[u8]) -> bool {
        self.0.verifies(statement, signature)
    }
}

/// The `[enrolment]` section (SEC-admission-bootstrap-ca-optional §17).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnrolmentConfig {
    /// PEM certificate of the CA that issues bootstrap certificates. A certificate from it can
    /// only enrol: it needs an open enrolment window and an operator's approval. Absent, the
    /// Agent plane trusts the client CA alone and hosts enrol by token
    /// (SEC-admission-bootstrap-ca-optional §17).
    #[serde(default)]
    pub bootstrap_ca_file: Option<PathBuf>,
    /// PEM PKCS#8 key of that CA. With it, or with `bootstrap_ca_key_label`, the Server issues
    /// bootstrap certificates on an operator's request; without either enrolment works with
    /// bootstrap certificates made elsewhere (SEC-admission-bootstrap-ca-optional §17).
    #[serde(default)]
    pub bootstrap_ca_key_file: Option<PathBuf>,
    /// The label of that CA's private key on the `[pkcs11]` token, in place of
    /// `bootstrap_ca_key_file`.
    #[serde(default)]
    pub bootstrap_ca_key_label: Option<String>,
    /// The most requests of one bootstrap certificate the pending queue holds at once, 1 to
    /// [`MAX_PENDING`](crate::trust::enrolment::MAX_PENDING)
    /// (SEC-bootstrap-certificates-and-enrolment).
    #[serde(default = "default_max_pending_per_bootstrap")]
    pub max_pending_per_bootstrap: usize,
    /// The address of the enrolment listener, where a host asks for enrolment with an enrolment
    /// token and without a client certificate (SEC-enrolment-by-token §1). Absent, the Server
    /// opens no enrolment listener and accepts no token.
    #[serde(default)]
    pub token_listen: Option<SocketAddr>,
}

fn default_max_pending_per_bootstrap() -> usize {
    crate::trust::enrolment::DEFAULT_MAX_PENDING_PER_BOOTSTRAP
}

/// The `[admission_throttle]` section (SEC-admission-bootstrap-ca-optional §19).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct AdmissionThrottleConfig {
    /// Failures within `window_secs` that put a peer address in back-off.
    pub max_failures: u32,
    pub window_secs: u64,
    /// How long a peer address in back-off is answered `429`.
    pub backoff_secs: u64,
}

impl Default for AdmissionThrottleConfig {
    fn default() -> Self {
        let limits = crate::trust::throttle::Limits::default();
        AdmissionThrottleConfig {
            max_failures: limits.max_failures,
            window_secs: limits.window_secs,
            backoff_secs: limits.backoff_secs,
        }
    }
}

impl AdmissionThrottleConfig {
    /// The limits the throttle counts by.
    #[must_use]
    pub fn limits(&self) -> crate::trust::throttle::Limits {
        crate::trust::throttle::Limits {
            max_failures: self.max_failures,
            window_secs: self.window_secs,
            backoff_secs: self.backoff_secs,
        }
    }
}

/// The `[rest]` section (SEC-tls13-bounded-input-capped-waits): the Operator plane's own listener. It is a section rather than
/// a bare key because the plane is what grows next — an authentication decision belongs inside it,
/// not beside it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RestConfig {
    /// Address and port the REST API, the API docs, and the bundled UI bind.
    #[serde(default = "default_rest_listen")]
    pub listen: SocketAddr,
    /// Optional Basic authentication over the whole plane (SEC-admission-bootstrap-ca-optional); required off the loopback.
    pub auth: Option<RestAuthConfig>,
    /// The connections the Operator plane holds at once (SEC-tls13-bounded-input-capped-waits). `0` is refused at load.
    #[serde(default = "default_rest_max_connections")]
    pub max_connections: usize,
    /// The Operator plane's own certificate and key (SEC-tls13-bounded-input-capped-waits); without it, `[tls]`'s.
    pub tls: Option<RestTlsConfig>,
}

/// The `[rest.tls]` section (SEC-tls13-bounded-input-capped-waits): the certificate the Operator plane serves in place of
/// `[tls]`'s, typically from the operator's own PKI so that browsers trust it as they are. Nothing
/// else: the Operator plane asks for no client certificate, so a `client_ca_file` here is refused.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RestTlsConfig {
    /// PEM certificate chain, the leaf first.
    pub cert_file: PathBuf,
    /// PEM private key of the leaf.
    pub key_file: PathBuf,
}

impl Default for RestConfig {
    fn default() -> Self {
        RestConfig {
            listen: default_rest_listen(),
            auth: None,
            max_connections: default_rest_max_connections(),
            tls: None,
        }
    }
}

/// The `[rest.auth]` section (SEC-admission-bootstrap-ca-optional): who may reach the Operator plane. Basic only — the
/// audience is a browser and `curl`, and Basic is the one scheme both speak without a login page.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RestAuthConfig {
    /// Accepted Basic credentials, `user = "<Argon2id hash>"` (SEC-admission-bootstrap-ca-optional §21). Several allow
    /// a rotation, or an individual operator's credential to be withdrawn on its own.
    #[serde(default)]
    pub basic_users: BTreeMap<String, String>,
    /// A TOML file holding the `basic_users` table, readable by the Server's account alone; never
    /// beside it, and the one way the environment names credentials (SRV-configuration-toml-and-environment §5).
    pub basic_users_file: Option<PathBuf>,
}

impl std::fmt::Debug for RestAuthConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RestAuthConfig")
            .field("basic_users", &self.basic_users.keys().collect::<Vec<_>>())
            .field("basic_users_file", &self.basic_users_file)
            .finish()
    }
}

impl RestAuthConfig {
    /// The check the Operator plane runs on every request (SEC-admission-bootstrap-ca-optional §2).
    ///
    /// # Errors
    /// Returns an error naming an entry that is not a hash this Server keeps.
    pub fn credentials(&self) -> Result<crate::operator_plane::credentials::Credentials, String> {
        crate::operator_plane::credentials::Credentials::new(&self.basic_users, self.challenge())
            .map_err(|e| format!("[rest.auth.basic_users] {e}"))
    }

    /// The `WWW-Authenticate` challenge — what makes a browser ask for the password rather than
    /// show the operator a bare `401` (RFC 7617).
    pub fn challenge(&self) -> String {
        r#"Basic realm="opamp""#.to_string()
    }

    /// A section that authenticates nobody would lock the operator out of their own Server, and an
    /// empty user or password is a half-written credential rather than an intent
    /// (DEV-ten-crates-drivers-apart).
    fn check(&self) -> Result<(), String> {
        if self.basic_users.is_empty() {
            return Err(
                "a [rest.auth] section needs at least one entry in [rest.auth.basic_users] or \
                 in its basic_users_file"
                    .to_string(),
            );
        }
        for (user, password) in &self.basic_users {
            if user.is_empty() || password.is_empty() {
                return Err(format!(
                    "the [rest.auth.basic_users] entry {user:?} needs a name and a password"
                ));
            }
        }
        self.credentials().map(|_| ())
    }
}

/// The `[connection_offer]` section (SEC-connection-settings-never-plaintext §1): what every Agent declaring
/// `AcceptsOpAMPConnectionSettings` is offered — a heartbeat interval, an endpoint. Either or both,
/// but never neither. It carries no credential: the Agent plane admits by client certificate alone
/// (SEC-admission-bootstrap-ca-optional), so an offered credential would be one nothing reads.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConnectionOfferConfig {
    /// Offered heartbeat interval — on plain HTTP the polling interval (the Baseline's MUST).
    pub heartbeat_interval_secs: Option<u64>,
    /// Offered OpAMP endpoint, e.g. for a Server move; `ws(s)://` or `http(s)://`.
    pub endpoint: Option<String>,
    /// Refused at startup, each naming itself: the keys of an offered credential. Read only so that
    /// a leftover one is named rather than reported as an unknown field.
    bearer_token_file: Option<IgnoredAny>,
    username: Option<IgnoredAny>,
    password_file: Option<IgnoredAny>,
    bearer_token: Option<IgnoredAny>,
    password: Option<IgnoredAny>,
}

impl ConnectionOfferConfig {
    /// Loud validation (DEV-ten-crates-drivers-apart): no credential key, at least one offered
    /// field, and an endpoint that keeps the fleet on TLS off the loopback.
    fn check(&self) -> Result<(), String> {
        for (key, value) in [
            ("bearer_token_file", &self.bearer_token_file),
            ("username", &self.username),
            ("password_file", &self.password_file),
            ("bearer_token", &self.bearer_token),
            ("password", &self.password),
        ] {
            if value.is_some() {
                return Err(format!(
                    "[connection_offer] {key} is refused — the Agent plane admits by client \
                     certificate alone, so no credential is offered; remove the key"
                ));
            }
        }
        if self.heartbeat_interval_secs.is_none() && self.endpoint.is_none() {
            return Err(
                "a [connection_offer] section needs heartbeat_interval_secs or endpoint"
                    .to_string(),
            );
        }
        // An offer never moves a fleet to plaintext, on the loopback neither: whoever listens on
        // that port would be the fleet's Server, unproven (SEC-connection-settings-never-plaintext §1).
        if let Some(endpoint) = &self.endpoint {
            fleet_transport::loopback::check_url(endpoint)
                .map_err(|e| format!("[connection_offer] endpoint {e}"))?;
            if fleet_transport::loopback::is_plaintext(endpoint) {
                return Err(format!(
                    "[connection_offer] endpoint {endpoint}: an offer never moves a fleet to \
                     plaintext — use wss:// or https://"
                ));
            }
        }
        Ok(())
    }
}

/// The `[telemetry_offer]` section (CLT-agent-and-gateway-measures): where Agents send their own telemetry.
///
/// The endpoints are full OTLP/HTTP URLs *with path*, which is what the Baseline requires of them;
/// this Server does not append `/v1/metrics` for you, because guessing a receiver's routing is how
/// telemetry disappears into a 404 nobody looks at.
///
/// **What this section says, it says about all three signals** (CLT-agent-and-gateway-measures). A signal left out is
/// offered no destination and is *stopped* on an Agent that was reporting it, and an endpoint set
/// to the empty string is an explicit withdrawal — the one way to say "stop all three", since a
/// Server that offers nothing at all is a Server that says nothing at all. Removing the section
/// keeps that second meaning: it withdraws nothing, so a Server without telemetry of its own does
/// not tear down a fleet another Server pointed at a collector.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TelemetryOfferConfig {
    pub metrics_endpoint: Option<String>,
    pub traces_endpoint: Option<String>,
    pub logs_endpoint: Option<String>,
    /// Headers sent with every signal — an access token for the receiving backend, typically.
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    /// A TOML file holding the `headers` table; never beside it, and the one way the environment
    /// names them (SRV-configuration-toml-and-environment §5).
    pub headers_file: Option<PathBuf>,
}

impl TelemetryOfferConfig {
    /// Loud validation (DEV-ten-crates-drivers-apart): an empty section offers nothing and is never
    /// what an operator meant, and an endpoint that is not an OTLP/HTTP URL would be refused by
    /// every Agent.
    ///
    /// An endpoint set to the empty string passes both tests deliberately — it is a withdrawal
    /// (CLT-agent-and-gateway-measures), which is a thing to be said rather than a URL to be
    /// checked.
    fn check(&self) -> Result<(), String> {
        let endpoints = [
            ("metrics_endpoint", &self.metrics_endpoint),
            ("traces_endpoint", &self.traces_endpoint),
            ("logs_endpoint", &self.logs_endpoint),
        ];
        if endpoints.iter().all(|(_, value)| value.is_none()) {
            return Err(
                "a [telemetry_offer] section needs at least one of metrics_endpoint, \
                 traces_endpoint, or logs_endpoint"
                    .to_string(),
            );
        }
        for (key, value) in endpoints {
            if let Some(endpoint) = value.as_ref().filter(|endpoint| !endpoint.is_empty()) {
                if !endpoint.starts_with("http://") && !endpoint.starts_with("https://") {
                    return Err(format!(
                        "[telemetry_offer] {key} must be a full OTLP/HTTP URL with path, e.g. \
                         https://collector.example:4318/v1/metrics"
                    ));
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TlsConfig {
    /// PEM certificate chain.
    pub cert_file: PathBuf,
    /// PEM private key.
    pub key_file: PathBuf,
    /// PEM bundle of the certificate authorities a **client** certificate must chain to, required
    /// (SEC-admission-bootstrap-ca-optional). The Agent plane asks for the certificate in the TLS handshake, so a peer without
    /// one, or with one this bundle (or the bootstrap CA of `[enrolment]`) does not verify, never
    /// reaches a route — the package download included. An `Option` only so its absence can be
    /// named at startup.
    pub client_ca_file: Option<PathBuf>,
    /// The Agent plane's ML-DSA-65 chain, PEM, beside `cert_file`: presented to a peer that names
    /// its CA and offers ML-DSA-65 (SEC-agent-plane-ml-dsa-chains §6, §9). Set with
    /// `key_file_ml_dsa`, both or neither, and only in a build with `post-quantum`. The Operator
    /// plane never serves it.
    #[serde(default)]
    pub cert_file_ml_dsa: Option<PathBuf>,
    /// The ML-DSA-65 key of `cert_file_ml_dsa`, PKCS#8 PEM in the `seed` form.
    #[serde(default)]
    pub key_file_ml_dsa: Option<PathBuf>,
}

impl TlsConfig {
    /// The ML-DSA pair, when it is named (SEC-agent-plane-ml-dsa-chains §6).
    ///
    /// # Errors
    /// Returns an error naming the keys when one is named without the other.
    pub fn ml_dsa_pair(&self) -> Result<Option<(&PathBuf, &PathBuf)>, String> {
        pair(
            "[tls]",
            self.cert_file_ml_dsa.as_ref(),
            self.key_file_ml_dsa.as_ref(),
        )
    }
}

/// An ML-DSA pair of `section`, both or neither (SEC-agent-plane-ml-dsa-chains §6).
fn pair<'a>(
    section: &str,
    cert: Option<&'a PathBuf>,
    key: Option<&'a PathBuf>,
) -> Result<Option<(&'a PathBuf, &'a PathBuf)>, String> {
    match (cert, key) {
        (Some(cert), Some(key)) => Ok(Some((cert, key))),
        (None, None) => Ok(None),
        _ => Err(format!(
            "{section} names cert_file_ml_dsa and key_file_ml_dsa both or neither"
        )),
    }
}

/// What an `_ml_dsa` key is refused with in a build without ML-DSA-65, the `post-quantum` feature
/// (SEC-agent-plane-ml-dsa-chains §6).
#[must_use]
pub fn ml_dsa_needs_the_feature(key: &str) -> String {
    format!(
        "{key} is set, and this Server is built without the post-quantum feature, so it can \
         neither serve nor sign ML-DSA-65 — run a release build, build with --features \
         post-quantum, or remove the key"
    )
}

/// The `[client_ca]` section (SEC-admission-bootstrap-ca-optional): the certificate authority this Server signs Agent CSRs
/// with. Present is what arms the CSR flow — `AcceptsConnectionSettingsRequest` is declared only
/// while it is, the same "declare what is actually armed" rule `[connection_offer]` follows.
///
/// It is deliberately *not* the listener's own certificate and key. The Baseline's own schema warns
/// against storing a CA's private key where the server certificate lives, because compromising the
/// Server would then mint fleet members at will.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClientCaConfig {
    /// PEM certificate of the issuing CA.
    pub cert_file: PathBuf,
    /// PEM private key of the issuing CA; exactly one of it and `key_label` is set.
    pub key_file: Option<PathBuf>,
    /// The label of the issuing CA's private key on the `[pkcs11]` token.
    pub key_label: Option<String>,
    /// How long an issued certificate is valid. Short is the point: validity plus renewal bounds a
    /// certificate nobody noticed was stolen, and revocation ends one that was (SEC-admission-bootstrap-ca-optional).
    /// 1 to [`MAX_CLIENT_CERTIFICATE_DAYS`] (SEC-client-certificate-life-bounded).
    #[serde(default = "default_validity_days")]
    pub validity_days: u32,
    /// The ML-DSA client CA's certificate, PEM: what the Server signs a request for an ML-DSA-65
    /// key with (SEC-agent-plane-ml-dsa-chains §4, §6). Set with `key_file_ml_dsa`, both or
    /// neither, and only in a build with `post-quantum`. `validity_days` holds for it too.
    #[serde(default)]
    pub cert_file_ml_dsa: Option<PathBuf>,
    /// The ML-DSA client CA's key, a PKCS#8 PEM file in the `seed` form; never a label on the
    /// token (SEC-agent-plane-ml-dsa-chains §5).
    #[serde(default)]
    pub key_file_ml_dsa: Option<PathBuf>,
}

impl ClientCaConfig {
    /// The ML-DSA pair, when it is named (SEC-agent-plane-ml-dsa-chains §6).
    ///
    /// # Errors
    /// Returns an error naming the keys when one is named without the other.
    pub fn ml_dsa_pair(&self) -> Result<Option<(&PathBuf, &PathBuf)>, String> {
        pair(
            "[client_ca]",
            self.cert_file_ml_dsa.as_ref(),
            self.key_file_ml_dsa.as_ref(),
        )
    }

    /// Loud validation (DEV-ten-crates-drivers-apart): a CA that cannot sign, or one whose
    /// certificates expire before the Client would renew them, is a configuration error rather than
    /// a runtime surprise. `ml_dsa_65` is whether the build serves and signs ML-DSA-65, as the
    /// start passes it (DEV-post-quantum-in-tls-pki §5).
    fn check(&self, ml_dsa_65: bool) -> Result<(), String> {
        if self.validity_days == 0 {
            return Err("[client_ca] validity_days must be greater than zero".to_string());
        }
        if self.validity_days > MAX_CLIENT_CERTIFICATE_DAYS {
            return Err(format!(
                "[client_ca] validity_days = {} is above {MAX_CLIENT_CERTIFICATE_DAYS} — a client \
                 certificate ends at most {MAX_CLIENT_CERTIFICATE_DAYS} days after it is issued; \
                 lower it to {MAX_CLIENT_CERTIFICATE_DAYS} or less",
                self.validity_days
            ));
        }
        if self.key_file.is_some() == self.key_label.is_some() {
            return Err(
                "[client_ca] names its key as exactly one of key_file and key_label".to_string(),
            );
        }
        // Any `_ml_dsa` key, alone or in its pair, names the feature first.
        for (key, named) in [
            (
                "[client_ca] cert_file_ml_dsa",
                self.cert_file_ml_dsa.is_some(),
            ),
            (
                "[client_ca] key_file_ml_dsa",
                self.key_file_ml_dsa.is_some(),
            ),
        ] {
            if named && !ml_dsa_65 {
                return Err(ml_dsa_needs_the_feature(key));
            }
        }
        let ml_dsa = self.ml_dsa_pair()?;
        for path in std::iter::once(&self.cert_file)
            .chain(&self.key_file)
            .chain(ml_dsa.into_iter().flat_map(|(cert, key)| [cert, key]))
        {
            if !path.exists() {
                return Err(format!("[client_ca] {} does not exist", path.display()));
            }
        }
        Ok(())
    }
}

fn default_agent_max_connections() -> usize {
    fleet_transport::server::listen::DEFAULT_MAX_CONNECTIONS
}

fn default_max_new_connections_per_sec() -> u32 {
    200
}

fn default_drain_secs() -> u64 {
    20
}

/// The longest drain an orderly shutdown may spread over.
const MAX_DRAIN_SECS: u64 = 300;

/// Both planes, as `planes` names them where it is not set
/// (SRV-peer-is-host-or-certificate §22).
fn default_planes() -> Vec<String> {
    OpenPlanes::BOTH
        .names()
        .into_iter()
        .map(str::to_string)
        .collect()
}

/// The planes an instance opens, never none (SRV-peer-is-host-or-certificate §22): what
/// `planes` names, and what a lease records of its instance (clause 26).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpenPlanes {
    /// The Agent plane: the OpAMP endpoint, the package downloads and the Gateways' revocation
    /// list, on `listen`.
    pub agent: bool,
    /// The Operator plane: the REST API, its docs and the UI, on `[rest] listen`.
    pub operator: bool,
}

impl Default for OpenPlanes {
    fn default() -> Self {
        Self::BOTH
    }
}

impl OpenPlanes {
    /// Both planes: what an instance opens where `planes` is not set, and what a lease written by
    /// a release that records no planes counts as (SRV-peer-is-host-or-certificate §26).
    pub const BOTH: OpenPlanes = OpenPlanes {
        agent: true,
        operator: true,
    };

    /// The planes `names` names, each `"agent"` or `"operator"`.
    ///
    /// # Errors
    /// Returns an error naming `planes` when `names` is empty, names a plane twice, or names
    /// another word.
    pub fn named(names: &[String]) -> Result<Self, String> {
        let mut planes = OpenPlanes {
            agent: false,
            operator: false,
        };
        for name in names {
            let opened = match name.as_str() {
                "agent" => &mut planes.agent,
                "operator" => &mut planes.operator,
                other => {
                    return Err(format!(
                        "planes names {other:?}, which is no plane — name \"agent\", \
                         \"operator\", or both"
                    ))
                }
            };
            if *opened {
                return Err(format!(
                    "planes names {name:?} twice — name each plane once"
                ));
            }
            *opened = true;
        }
        if planes.is_none() {
            return Err(
                "planes is empty — an instance opens at least one plane; name \"agent\", \
                 \"operator\", or both, or remove the key for both"
                    .to_string(),
            );
        }
        Ok(planes)
    }

    /// The planes the names a lease records serve, each name it knows: a name of a later release
    /// is passed over.
    #[must_use]
    pub fn recorded(names: &[String]) -> Self {
        OpenPlanes {
            agent: names.iter().any(|name| name == "agent"),
            operator: names.iter().any(|name| name == "operator"),
        }
    }

    /// Whether neither plane is named.
    #[must_use]
    pub fn is_none(self) -> bool {
        !self.agent && !self.operator
    }

    /// Whether both planes are named.
    #[must_use]
    pub fn both(self) -> bool {
        self.agent && self.operator
    }

    /// The names of the planes, as `planes` and a lease write them.
    #[must_use]
    pub fn names(self) -> Vec<&'static str> {
        let mut names = Vec::new();
        if self.agent {
            names.push("agent");
        }
        if self.operator {
            names.push("operator");
        }
        names
    }

    /// The planes as the log names them, each with its name in prose.
    #[must_use]
    pub fn each(self) -> Vec<(bool, &'static str)> {
        vec![
            (self.agent, "the Agent plane"),
            (self.operator, "the Operator plane"),
        ]
    }

    /// What the startup log says of the planes: the ones the instance opens, and any it leaves
    /// closed (SRV-peer-is-host-or-certificate §25).
    #[must_use]
    pub fn startup_line(self) -> String {
        let opened: Vec<&str> = self
            .each()
            .into_iter()
            .filter_map(|(open, name)| open.then_some(name))
            .collect();
        let closed: Vec<&str> = self
            .each()
            .into_iter()
            .filter_map(|(open, name)| (!open).then_some(name))
            .collect();
        match closed.as_slice() {
            [] => format!("opening {}", opened.join(" and ")),
            closed => format!(
                "opening {}; {} stays closed",
                opened.join(" and "),
                closed.join(" and ")
            ),
        }
    }
}

fn default_rest_max_connections() -> usize {
    256
}

fn default_listen() -> SocketAddr {
    DEFAULT_LISTEN.parse().expect("default listen address")
}

fn default_rest_listen() -> SocketAddr {
    DEFAULT_REST_LISTEN
        .parse()
        .expect("default REST listen address")
}

/// The data directory where `data_dir` is not named, relative to the working directory.
const DEFAULT_DATA_DIR: &str = "fleet-data";

fn default_max_message_size() -> usize {
    opamp::frame::DEFAULT_MAX_MESSAGE_SIZE
}

/// Long enough that a host offline over a holiday still comes back on a valid certificate, short
/// enough that a certificate is not a permanent grant (SEC-admission-bootstrap-ca-optional).
/// Three times the Baseline's own default heartbeat of 30 seconds (SRV-fleet-record-agents-hosts): one missed beat is a
/// lost packet, and a fleet view that flickers is one nobody trusts.
fn default_stale_after_secs() -> u64 {
    90
}

/// The longest life of a client certificate, classical or ML-DSA-65: Q-7's 90 days, held by a
/// refusal at startup (SEC-client-certificate-life-bounded §1, §4). Not the bootstrap
/// certificate's cap, which has its own reason (OPS-operator-program-fleetctl §14).
pub const MAX_CLIENT_CERTIFICATE_DAYS: u32 = 90;

/// A month: short enough that a certificate stolen unnoticed is good for weeks, not a quarter;
/// long enough that a host offline for ten days still renews on its own, renewing at two thirds
/// of the life (SEC-admission-bootstrap-ca-optional §8; the ten days correct its fortnight, as
/// the Context of SEC-client-certificate-life-bounded says).
fn default_validity_days() -> u32 {
    30
}

/// Roomy enough for the real thing: an `otelcol-contrib` binary is a few hundred megabytes.
fn default_max_package_size() -> usize {
    crate::fleet::DEFAULT_MAX_PACKAGE_SIZE
}

/// Roomy for a real package set — a handful of packages across a few platforms, each with a
/// rollback copy — while still bounding the store a caller can grow.
fn default_max_total_package_size() -> u64 {
    crate::fleet::DEFAULT_MAX_TOTAL_PACKAGE_SIZE
}

/// Far above any real fleet, so an authenticated deployment never meets it, yet low enough that the
/// in-memory map and its per-Agent disk mirror stay bounded under a flood of self-asserted UIDs.
fn default_max_agents() -> usize {
    crate::fleet::DEFAULT_MAX_AGENTS
}

impl Default for ServerConfig {
    fn default() -> Self {
        ServerConfig {
            listen: default_listen(),
            rest: RestConfig::default(),
            data_dir: None,
            config_dir: None,
            tls: None,
            auth: None,
            connection_offer: None,
            client_ca: None,
            telemetry_offer: None,
            packages_dir: None,
            packages: PackagesConfig::default(),
            blobs: BlobsConfig::default(),
            database: DatabaseConfig::default(),
            advertised_url: None,
            max_message_size_bytes: default_max_message_size(),
            max_package_size_bytes: default_max_package_size(),
            max_total_package_bytes: default_max_total_package_size(),
            stale_after_secs: default_stale_after_secs(),
            max_agents: default_max_agents(),
            max_connections: default_agent_max_connections(),
            max_new_connections_per_sec: default_max_new_connections_per_sec(),
            drain_secs: default_drain_secs(),
            planes: default_planes(),
            enrolment: None,
            admission_throttle: AdmissionThrottleConfig::default(),
            audit: AuditConfig::default(),
            pkcs11: None,
            agent_rate_limit: AgentRateLimitConfig::default(),
        }
    }
}

/// Whether two listener addresses cannot both be bound: the same port on the same address, or on
/// an address that covers every interface — `0.0.0.0:4320` and `127.0.0.1:4320` are two spellings
/// of one socket as far as the second `bind` is concerned.
fn listeners_collide(a: SocketAddr, b: SocketAddr) -> bool {
    a.port() == b.port() && (a.ip() == b.ip() || a.ip().is_unspecified() || b.ip().is_unspecified())
}

impl ServerConfig {
    /// Where the Server keeps what it keeps on its own disk: `data_dir`, `fleet-data` where it is
    /// not named, and `None` with PostgreSQL and S3, which keep nothing there
    /// (SRV-state-stores-contract-pair §1).
    #[must_use]
    pub fn data_dir(&self) -> Option<&Path> {
        if self.keeps_nothing_on_disk() {
            return None;
        }
        Some(
            self.data_dir
                .as_deref()
                .unwrap_or(Path::new(DEFAULT_DATA_DIR)),
        )
    }

    /// Whether the records are in PostgreSQL and the blobs in S3.
    fn keeps_nothing_on_disk(&self) -> bool {
        self.database.postgres().is_some() && self.blobs.s3().is_some()
    }

    /// Loads `path` alone, with no environment: [`load_layered`](Self::load_layered) with the file
    /// and no variables.
    pub fn load(path: &Path) -> Result<Self, String> {
        Self::load_layered(Some(path), Vec::new()).map(|layered| layered.config)
    }

    /// Builds the configuration from its layers (SRV-configuration-toml-and-environment §1): the built-in defaults, then
    /// `file` when one is read, then every `FLEET_SERVER__…` variable among `variables`, each
    /// later layer winning per key. The variables are taken as an argument so that the process
    /// environment is read in one place, [`server_variables`].
    ///
    /// The merged document is deserialized once and held to the same rules as a file alone
    /// (SRV-configuration-toml-and-environment §7). An error caused by a variable names the variable.
    pub fn load_layered(
        file: Option<&Path>,
        variables: Vec<(String, String)>,
    ) -> Result<Layered, String> {
        let text = file
            .map(|path| {
                std::fs::read_to_string(path)
                    .map_err(|e| format!("cannot read {}: {e}", path.display()))
            })
            .transpose()?;
        let mut document = match (&text, file) {
            (Some(text), Some(path)) => toml::from_str::<toml::Table>(text)
                .map_err(|e| format!("cannot parse {}: {e}", path.display()))?,
            _ => toml::Table::new(),
        };
        let variables = environment(variables)?;
        for variable in &variables {
            variable.set_in(&mut document)?;
        }
        let origin = match (file, variables.is_empty()) {
            (Some(path), true) => path.display().to_string(),
            (Some(path), false) => format!("{} and the environment", path.display()),
            (None, false) => "the environment".to_string(),
            (None, true) => "the defaults".to_string(),
        };
        // A table read from a file is never beside the same table written inline
        // (SRV-configuration-toml-and-environment §5): one of the two would be silently ignored.
        for (table, file_key) in TABLES_FROM_FILES {
            let section = &table[..table.len() - 1];
            let inline = lookup(&document, table).is_some();
            let mut file_path = section.to_vec();
            file_path.push(file_key);
            if inline && lookup(&document, &file_path).is_some() {
                return Err(format!(
                    "{origin}: [{}] {file_key} and [{}] are both set — name the table in one \
                     place",
                    section.join("."),
                    table.join("."),
                ));
            }
        }
        let mut config: ServerConfig =
            toml::Value::Table(document)
                .try_into()
                .map_err(|e: toml::de::Error| match blamed(&variables, &e) {
                    Some(variable) if e.message().starts_with("unknown field") => format!(
                        "{} names no key of the Server's configuration: {}",
                        variable.name,
                        e.message()
                    ),
                    Some(variable) => format!("{}: {}", variable.name, e.message()),
                    None => {
                        // The file alone, parsed again as text, points at the line — when it
                        // fails alone with the same complaint, whatever the environment set
                        // beside it.
                        let detail = text
                            .as_deref()
                            .and_then(|text| toml::from_str::<ServerConfig>(text).err())
                            .filter(|alone| alone.message() == e.message())
                            .map_or_else(|| e.to_string(), |alone| alone.to_string());
                        format!("cannot parse {origin}: {detail}")
                    }
                })?;
        config
            .read_table_files()
            .and_then(|()| config.check(fleet_tls::ml_dsa::available()))
            .map_err(|e| format!("{origin}: {e}"))?;
        config.database.carry_pool_size();
        Ok(Layered {
            config,
            origin,
            from_environment: variables
                .into_iter()
                .map(|variable| (variable.path.join("."), variable.name))
                .collect(),
        })
    }

    /// Fills `basic_users` and `headers` from the files that name them (SRV-configuration-toml-and-environment §5).
    fn read_table_files(&mut self) -> Result<(), String> {
        if let Some(auth) = &mut self.rest.auth {
            if let Some(path) = &auth.basic_users_file {
                auth.basic_users = read_table_file("[rest.auth] basic_users_file", path)?;
            }
        }
        if let Some(telemetry) = &mut self.telemetry_offer {
            if let Some(path) = &telemetry.headers_file {
                telemetry.headers = read_table_file("[telemetry_offer] headers_file", path)?;
            }
        }
        Ok(())
    }

    /// The startup checks every layered document passes, its source aside. `ml_dsa_65` is
    /// whether the build serves and signs ML-DSA-65, as [`fleet_tls::ml_dsa::available`] answers;
    /// without it each `[tls]` and `[client_ca]` `_ml_dsa` key fails the start
    /// (DEV-post-quantum-in-tls-pki §5).
    fn check(&self, ml_dsa_65: bool) -> Result<(), String> {
        // The Agent plane has no credential of its own (SEC-admission-bootstrap-ca-optional §1). A leftover section is
        // refused rather than ignored: an operator is present at a Server upgrade, and a section
        // that silently did nothing would tell them the fleet still needs it.
        if self.auth.is_some() {
            return Err(
                "[auth] is refused — the Agent plane admits by client certificate alone; \
                 remove the section"
                    .to_string(),
            );
        }
        // One root for all state (SRV-state-stores-contract-pair §1). A leftover key is refused rather than
        // ignored: the directory it names holds the fleet's trust data, which this Server would
        // otherwise start without.
        for (key, named) in [
            ("config_dir", self.config_dir.is_some()),
            ("packages_dir", self.packages_dir.is_some()),
        ] {
            if named {
                return Err(format!(
                    "{key} is removed — the Server keeps all of its state under data_dir \
                     (SRV-state-stores-contract-pair). Stop the Server, run `server migrate --config-dir <old> \
                     --packages-dir <old> --data-dir <new>`, then replace config_dir and \
                     packages_dir with data_dir"
                ));
            }
        }
        if self.advertised_url.is_some() {
            return Err(
                "advertised_url is removed — every package is offered as a path the Client \
                 resolves against its own Server, and a Client downloads from no other host \
                 (PKG-signed-packages-and-delivery); remove the key"
                    .to_string(),
            );
        }
        if let Some(offer) = &self.connection_offer {
            offer.check()?;
        }
        if let Some(client_ca) = &self.client_ca {
            client_ca.check(ml_dsa_65)?;
        }
        if let Some(telemetry) = &self.telemetry_offer {
            telemetry.check()?;
        }
        if let Some(auth) = &self.rest.auth {
            auth.check()?;
        }
        // A malformed key fails startup, not the first signature it would have checked (PKG-signed-packages-and-delivery).
        self.packages.verification_key()?;
        self.packages
            .check_ml_dsa_key(fleet_pki::ml_dsa::available())?;
        self.blobs.check()?;
        self.database.check()?;
        if self.data_dir.is_some() && self.keeps_nothing_on_disk() {
            return Err(
                "data_dir is named, and with [database] store = \"postgres\" and [blobs] store = \
                 \"s3\" the Server keeps nothing on its disk and has no data directory — remove \
                 data_dir"
                    .to_string(),
            );
        }
        // The two planes are two listeners (SEC-tls13-bounded-input-capped-waits). Addresses that collide would surface as the
        // second bind failing with "address already in use" — a message about sockets for what is
        // really a configuration mistake, so it is refused here, by name.
        if listeners_collide(self.listen, self.rest.listen) {
            return Err(format!(
                "listen ({}) and [rest] listen ({}) must be different addresses — the Agent \
                 plane and the Operator plane are separate listeners",
                self.listen, self.rest.listen
            ));
        }
        // Mutual TLS needs a TLS listener to happen on: `client_ca_file` lives inside `[tls]`, so
        // this can only be a `[client_ca]` without one — issuing certificates for a channel that
        // will never ask for them (SEC-admission-bootstrap-ca-optional).
        if self.client_ca.is_some() && self.tls.is_none() {
            return Err(
                "[client_ca] issues client certificates, which only a TLS listener can ask \
                 for — add a [tls] section, or remove [client_ca]"
                    .to_string(),
            );
        }
        // A limit of zero would refuse every message, and the Baseline knows no "unlimited": the
        // limit is mandatory, so a value that cannot carry a message fails startup.
        if self.max_message_size_bytes == 0 {
            return Err("max_message_size_bytes must be greater than zero".to_string());
        }
        if self.stale_after_secs == 0 {
            return Err(
                "stale_after_secs must be greater than zero — a budget of nothing would call \
                 every Agent stale the instant it reported"
                    .to_string(),
            );
        }
        if self.max_package_size_bytes == 0 {
            return Err("max_package_size_bytes must be greater than zero".to_string());
        }
        if self.blobs.s3().is_some()
            && u64::try_from(self.max_package_size_bytes).unwrap_or(u64::MAX)
                > crate::stores::s3::LARGEST_COPY
        {
            return Err(format!(
                "max_package_size_bytes is {} with [blobs] store = \"s3\", past the {} bytes \
                 (5 GiB) one copy in the bucket moves, which an upload is placed with — lower it \
                 to at most that",
                self.max_package_size_bytes,
                crate::stores::s3::LARGEST_COPY
            ));
        }
        if self.max_total_package_bytes == 0 {
            return Err(
                "max_total_package_bytes must be greater than zero — it bounds the store, not a \
                 switch"
                    .to_string(),
            );
        }
        if self.max_agents == 0 {
            return Err(
                "max_agents must be greater than zero — a fleet that can hold no Agent is a \
                 misconfiguration, not a limit"
                    .to_string(),
            );
        }
        self.agent_rate_limit.check()?;
        if self.max_connections == 0 || self.rest.max_connections == 0 {
            return Err(
                "max_connections and [rest] max_connections must be greater than zero — a \
                 plane that holds no connection serves nobody"
                    .to_string(),
            );
        }
        if self.max_new_connections_per_sec == 0 {
            return Err(
                "max_new_connections_per_sec must be greater than zero — a plane that takes no new \
                 connection serves nobody"
                    .to_string(),
            );
        }
        if self.drain_secs > MAX_DRAIN_SECS {
            return Err(format!(
                "drain_secs must be from 0 to {MAX_DRAIN_SECS}, not {}",
                self.drain_secs
            ));
        }
        self.check_secure(ml_dsa_65)?;
        self.check_planes()
    }

    /// The planes this instance opens, as `planes` names them, or both where the key is not set
    /// (SRV-peer-is-host-or-certificate §22). The checks at load refuse a `planes` this would
    /// not read, so a loaded configuration answers what it names.
    #[must_use]
    pub fn planes(&self) -> OpenPlanes {
        OpenPlanes::named(&self.planes).unwrap_or_default()
    }

    /// `planes` names at least one plane, each once, and both where the instance must be alone
    /// (SRV-peer-is-host-or-certificate §22 and §23). Checked after every other check, so an
    /// instance of one plane refuses each other mistake as one of both planes does, with the same
    /// message (clause 25).
    fn check_planes(&self) -> Result<(), String> {
        let planes = OpenPlanes::named(&self.planes)?;
        if planes.both() {
            return Ok(());
        }
        let alone = if self.database.postgres().is_none() {
            Some("[database] store = \"fs\"".to_string())
        } else {
            match crate::exclusive(self) {
                crate::stores::postgres::Exclusive::Alone(because) => Some(because),
                crate::stores::postgres::Exclusive::Shared => None,
            }
        };
        match alone {
            Some(because) => Err(format!(
                "planes names {} alone, and an instance with {because} must be alone and opens \
                 both planes — remove planes, or run on PostgreSQL with the blobs in S3 and no \
                 CA key in a file",
                planes
                    .each()
                    .into_iter()
                    .find_map(|(open, name)| open.then_some(name))
                    .unwrap_or("no plane")
            )),
            None => Ok(()),
        }
    }

    /// The settings that name a key on the `[pkcs11]` token, each with its label.
    #[must_use]
    pub fn token_labels(&self) -> Vec<String> {
        let mut named = Vec::new();
        if let Some(label) = self.client_ca.as_ref().and_then(|ca| ca.key_label.as_ref()) {
            named.push(format!("[client_ca] key_label {label:?}"));
        }
        if let Some(label) = self
            .enrolment
            .as_ref()
            .and_then(|enrolment| enrolment.bootstrap_ca_key_label.as_ref())
        {
            named.push(format!("[enrolment] bootstrap_ca_key_label {label:?}"));
        }
        if let Some(label) = &self.audit.key_label {
            named.push(format!("[audit] key_label {label:?}"));
        }
        named
    }

    /// A warning when one host cannot report for all the Agents it may speak for at the fleet's
    /// heartbeat (SEC-tls13-bounded-input-capped-waits §23): `messages_per_sec` times the offered heartbeat interval, or
    /// the Baseline's 30 s, below 256. A limit set too low costs availability, not security, so
    /// the Server starts.
    #[must_use]
    pub fn rate_limit_warning(&self) -> Option<String> {
        let heartbeat = self
            .connection_offer
            .as_ref()
            .and_then(|offer| offer.heartbeat_interval_secs)
            .filter(|secs| *secs > 0)
            .unwrap_or(BASELINE_HEARTBEAT_SECS);
        let carried = u64::from(self.agent_rate_limit.messages_per_sec).saturating_mul(heartbeat);
        (carried < AGENTS_PER_HOST).then(|| {
            format!(
                "[agent_rate_limit] messages_per_sec ({}) times [connection_offer] \
                 heartbeat_interval_secs ({heartbeat}) carries {carried} Agents per host, below \
                 the {AGENTS_PER_HOST} a host may speak for — a host with more Agents is \
                 throttled at every heartbeat",
                self.agent_rate_limit.messages_per_sec
            )
        })
    }

    /// The transport rules of the specification's Q-1 (SEC-tls13-bounded-input-capped-waits): the Agent plane always serves
    /// TLS, and the Operator plane off the loopback requires authentication.
    fn check_secure(&self, ml_dsa_65: bool) -> Result<(), String> {
        let Some(tls) = &self.tls else {
            return Err(
                "[tls] is required — the Agent plane always serves TLS 1.3; set cert_file and \
                 key_file (`opamp-fleetctl pki init` makes a set, scripts/dev-pki.sh a development one)"
                    .to_string(),
            );
        };
        // The certificate is the whole of admission (SEC-admission-bootstrap-ca-optional §5 and §6).
        if tls.client_ca_file.is_none() {
            return Err(
                "[tls] client_ca_file is required — every Agent presents a client certificate in \
                 the handshake"
                    .to_string(),
            );
        }
        // A Server that serves the ML-DSA chain also signs ML-DSA requests
        // (SEC-agent-plane-ml-dsa-chains §6).
        for (key, named) in [
            ("[tls] cert_file_ml_dsa", tls.cert_file_ml_dsa.is_some()),
            ("[tls] key_file_ml_dsa", tls.key_file_ml_dsa.is_some()),
        ] {
            if named && !ml_dsa_65 {
                return Err(ml_dsa_needs_the_feature(key));
            }
        }
        if tls.ml_dsa_pair()?.is_some()
            && self
                .client_ca
                .as_ref()
                .is_some_and(|ca| ca.cert_file_ml_dsa.is_none())
        {
            return Err(
                "[tls] cert_file_ml_dsa is set while [client_ca] names no cert_file_ml_dsa and \
                 key_file_ml_dsa — a Server that serves the ML-DSA chain also signs ML-DSA \
                 requests"
                    .to_string(),
            );
        }
        // The enrolment listener is a listener of its own beside both planes, and a token's request
        // is signed by the client CA (SEC-enrolment-by-token §1).
        if let Some(token_listen) = self
            .enrolment
            .as_ref()
            .and_then(|enrolment| enrolment.token_listen)
        {
            for (key, address) in [("listen", self.listen), ("[rest] listen", self.rest.listen)] {
                if listeners_collide(token_listen, address) {
                    return Err(format!(
                        "[enrolment] token_listen ({token_listen}) and {key} ({address}) must be \
                         different addresses — the enrolment listener is a listener of its own"
                    ));
                }
            }
            if self.client_ca.is_none() {
                return Err(
                    "[enrolment] token_listen needs [client_ca]: an approved request is signed \
                     by it"
                        .to_string(),
                );
            }
        }
        if self.enrolment.is_some() && self.client_ca.is_none() {
            return Err(
                "[enrolment] needs [client_ca]: an approved request is signed by it".to_string(),
            );
        }
        if let Some(enrolment) = &self.enrolment {
            // One way to enrol at least, and no key without the certificate it belongs to
            // (SEC-admission-bootstrap-ca-optional §17).
            if enrolment.bootstrap_ca_file.is_none() && enrolment.token_listen.is_none() {
                return Err(
                    "[enrolment] needs bootstrap_ca_file, token_listen or both: hosts enrol by \
                     bootstrap certificate, by token or by either"
                        .to_string(),
                );
            }
            if enrolment.bootstrap_ca_file.is_none() {
                for (key, set) in [
                    (
                        "bootstrap_ca_key_file",
                        enrolment.bootstrap_ca_key_file.is_some(),
                    ),
                    (
                        "bootstrap_ca_key_label",
                        enrolment.bootstrap_ca_key_label.is_some(),
                    ),
                ] {
                    if set {
                        return Err(format!(
                            "[enrolment] {key} is set without bootstrap_ca_file: a key needs the \
                             certificate it belongs to"
                        ));
                    }
                }
            }
            if enrolment.bootstrap_ca_key_file.is_some()
                && enrolment.bootstrap_ca_key_label.is_some()
            {
                return Err(
                    "[enrolment] names the bootstrap CA's key as one of bootstrap_ca_key_file and \
                     bootstrap_ca_key_label, not both"
                        .to_string(),
                );
            }
            let max = crate::trust::enrolment::MAX_PENDING;
            if !(1..=max).contains(&enrolment.max_pending_per_bootstrap) {
                return Err(format!(
                    "[enrolment] max_pending_per_bootstrap must be between 1 and {max}, not {}",
                    enrolment.max_pending_per_bootstrap
                ));
            }
        }
        self.audit.check(&self.database.store)?;
        if self.pkcs11.is_none() {
            if let Some(key) = self.token_labels().first() {
                return Err(format!(
                    "{key} names a key on a token, and [pkcs11] is not set — add [pkcs11], or \
                     name the key by its file"
                ));
            }
        }
        let throttle = &self.admission_throttle;
        if throttle.max_failures == 0 || throttle.window_secs == 0 || throttle.backoff_secs == 0 {
            return Err(
                "[admission_throttle] max_failures, window_secs and backoff_secs must be greater \
                 than zero"
                    .to_string(),
            );
        }
        if !fleet_transport::loopback::is_loopback_literal(&self.rest.listen.ip().to_string())
            && self.rest.auth.is_none()
        {
            return Err(format!(
                "[rest] listen {} is not the loopback, so [rest.auth] is required — the Operator \
                 plane is the fleet's whole control surface",
                self.rest.listen
            ));
        }
        Ok(())
    }
}

/// The prefix of a variable that sets one key of the Server's configuration (SRV-configuration-toml-and-environment §3).
pub const VARIABLE_PREFIX: &str = "FLEET_SERVER__";

/// The variable that names the configuration file when `--config` does not (SRV-configuration-toml-and-environment §2).
/// One underscore: it is no key.
pub const CONFIG_FILE_VARIABLE: &str = "FLEET_SERVER_CONFIG";

/// The tables whose keys are data an operator chooses, each with the key that names a file
/// holding it (SRV-configuration-toml-and-environment §5). The environment reaches them only through that key.
const TABLES_FROM_FILES: [(&[&str], &str); 2] = [
    (&["rest", "auth", "basic_users"], "basic_users_file"),
    (&["telemetry_offer", "headers"], "headers_file"),
];

/// A configuration and where it came from.
#[derive(Debug)]
pub struct Layered {
    pub config: ServerConfig,
    /// The file, the environment, both, or the defaults — what an error found later names.
    pub origin: String,
    /// Every key the environment set, as its TOML path, with the variable that set it.
    pub from_environment: Vec<(String, String)>,
}

impl Layered {
    /// The startup log line naming every key the environment set, and never a value
    /// (SRV-configuration-toml-and-environment §7); `None` when it set none.
    #[must_use]
    pub fn environment_notice(&self) -> Option<String> {
        (!self.from_environment.is_empty()).then(|| {
            let keys: Vec<String> = self
                .from_environment
                .iter()
                .map(|(key, variable)| format!("{key} ({variable})"))
                .collect();
            format!("set from the environment: {}", keys.join(", "))
        })
    }
}

/// Which file the Server reads (SRV-configuration-toml-and-environment §2): the one `--config` names, else the one
/// [`CONFIG_FILE_VARIABLE`] names, and either has to exist; without both, `default` when it
/// exists, and no file when it does not.
///
/// # Errors
/// Returns an error naming the path when a named file does not exist.
pub fn config_file(
    named: Option<PathBuf>,
    variable: Option<OsString>,
    default: &Path,
) -> Result<Option<PathBuf>, String> {
    match named.or_else(|| variable.map(PathBuf::from)) {
        Some(path) if path.exists() => Ok(Some(path)),
        Some(path) => Err(format!(
            "the configuration file {} does not exist",
            path.display()
        )),
        None => Ok(default.exists().then(|| default.to_path_buf())),
    }
}

/// The process's `FLEET_SERVER__…` variables, the one place the Server reads its environment for
/// its configuration (SRV-configuration-toml-and-environment §8).
///
/// # Errors
/// Returns an error naming a variable whose value is not UTF-8.
pub fn server_variables() -> Result<Vec<(String, String)>, String> {
    std::env::vars_os()
        .filter_map(|(name, value)| {
            let name = name.into_string().ok()?;
            name.starts_with(VARIABLE_PREFIX).then_some((name, value))
        })
        .map(|(name, value)| match value.into_string() {
            Ok(value) => Ok((name, value)),
            Err(_) => Err(format!("{name} is not valid UTF-8")),
        })
        .collect()
}

/// One `FLEET_SERVER__…` variable, read.
#[derive(Debug)]
struct Variable {
    name: String,
    /// The key it sets, one TOML key per segment.
    path: Vec<String>,
    value: toml::Value,
}

/// The `FLEET_SERVER__…` variables among `variables`, in the order of their names, each read as
/// SRV-configuration-toml-and-environment §3–§5 say, and each key set by one of them at most.
fn environment(variables: Vec<(String, String)>) -> Result<Vec<Variable>, String> {
    let mut read = Vec::new();
    for (name, value) in variables {
        let Some(key) = name.strip_prefix(VARIABLE_PREFIX) else {
            continue;
        };
        // The name is the key upper-cased (SRV-configuration-toml-and-environment §3), so a lower-case letter is a second
        // spelling of some key, which would let two variables set it and the later one win unseen.
        if key.chars().any(|c| c.is_ascii_lowercase()) {
            return Err(format!(
                "{name} names no key of the Server's configuration: a variable name is the key \
                 upper-cased"
            ));
        }
        let path: Vec<String> = key.split("__").map(str::to_lowercase).collect();
        if path.iter().any(String::is_empty) {
            return Err(format!(
                "{name} names no key of the Server's configuration: a segment between `__` is \
                 empty"
            ));
        }
        // A bare word is a string, so a path needs no quotes (SRV-configuration-toml-and-environment §4).
        let value = value
            .parse::<toml::Value>()
            .unwrap_or(toml::Value::String(value));
        let variable = Variable { name, path, value };
        for (table, file_key) in TABLES_FROM_FILES {
            if variable.reaches(table) {
                return Err(format!(
                    "{} is refused — the environment never carries [{}]; name a file holding \
                     it with {file_key}",
                    variable.name,
                    table.join(".")
                ));
            }
        }
        read.push(variable);
    }
    read.sort_by(|a, b| a.name.cmp(&b.name));
    // A key and a table above it set by two variables would leave one of them unread; the
    // inline-table case (`FLEET_SERVER__REST` beside `FLEET_SERVER__REST__LISTEN`) is the same.
    for (i, outer) in read.iter().enumerate() {
        if !outer.value.is_table() {
            continue;
        }
        if let Some(inner) = read[i + 1..]
            .iter()
            .find(|inner| inner.path.starts_with(&outer.path))
        {
            return Err(format!(
                "{} and {} both set [{}] — set it once",
                outer.name,
                inner.name,
                outer.path.join(".")
            ));
        }
    }
    Ok(read)
}

impl Variable {
    /// Whether this variable sets `target` or anything inside it, directly or in a table it sets
    /// whole.
    fn reaches(&self, target: &[&str]) -> bool {
        let (shared, rest) = target.split_at(self.path.len().min(target.len()));
        if !self.path.iter().zip(shared).all(|(a, b)| a == b) {
            return false;
        }
        let mut value = &self.value;
        for segment in rest {
            match value.get(*segment) {
                Some(inner) => value = inner,
                None => return false,
            }
        }
        true
    }

    /// Sets the key in `document`, creating the tables on its way and replacing what was there.
    fn set_in(&self, document: &mut toml::Table) -> Result<(), String> {
        let (last, tables) = self.path.split_last().expect("a path has a segment");
        let mut table = document;
        for (depth, segment) in tables.iter().enumerate() {
            let entry = table
                .entry(segment.clone())
                .or_insert_with(|| toml::Value::Table(toml::Table::new()));
            table = entry.as_table_mut().ok_or_else(|| {
                format!(
                    "{} names no key of the Server's configuration: {} is not a table",
                    self.name,
                    self.path[..=depth].join(".")
                )
            })?;
        }
        table.insert(last.clone(), self.value.clone());
        Ok(())
    }
}

/// The value at `path` in `document`, if there is one.
fn lookup<'a>(document: &'a toml::Table, path: &[&str]) -> Option<&'a toml::Value> {
    let (first, rest) = path.split_first()?;
    let mut value = document.get(*first)?;
    for segment in rest {
        value = value.get(*segment)?;
    }
    Some(value)
}

/// The variable a deserialization error is about, if one is: the one that set the key the error
/// points at, a table holding it, or a key inside an unknown one. `toml` names the table an error
/// is in on its `in `…`` line, and `serde` names an unknown field in the message.
fn blamed<'a>(variables: &'a [Variable], error: &toml::de::Error) -> Option<&'a Variable> {
    let text = error.to_string();
    let mut key: Vec<String> = text
        .lines()
        .rev()
        .find_map(|line| line.strip_prefix("in `")?.strip_suffix('`'))
        .map(|path| path.split('.').map(str::to_string).collect())
        .unwrap_or_default();
    if let Some(field) = error
        .message()
        .strip_prefix("unknown field `")
        .and_then(|rest| rest.split('`').next())
    {
        key.push(field.to_string());
    }
    if key.is_empty() {
        return None;
    }
    variables
        .iter()
        .find(|variable| variable.path.starts_with(&key) || key.starts_with(&variable.path))
}

/// A table of names to strings read from its own TOML file (SRV-configuration-toml-and-environment §5). A parse error
/// says what is wrong but quotes no line: the file holds credentials.
fn read_table_file(key: &str, path: &Path) -> Result<BTreeMap<String, String>, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("{key} {}: cannot read it: {e}", path.display()))?;
    toml::from_str(&text).map_err(|e: toml::de::Error| {
        format!("{key} {}: cannot parse it: {}", path.display(), e.message())
    })
}

/// The `[connection_offer]` section as the offer the fleet makes (SEC-connection-settings-never-plaintext). It carries no
/// `headers`: nothing on the Agent plane reads one.
impl ConnectionOffer {
    /// Compiles the section into the offer.
    #[must_use]
    pub fn from_config(config: &ConnectionOfferConfig) -> Self {
        ConnectionOffer::new(OpAmpConnectionSettings {
            destination_endpoint: config.endpoint.clone().unwrap_or_default(),
            heartbeat_interval_seconds: config.heartbeat_interval_secs.unwrap_or(0),
            ..Default::default()
        })
    }
}

/// The `[telemetry_offer]` section as the destinations the fleet offers (CLT-agent-and-gateway-measures).
impl TelemetryOffer {
    pub fn from_config(config: &TelemetryOfferConfig) -> Self {
        let headers = (!config.headers.is_empty()).then(|| Headers {
            headers: config
                .headers
                .iter()
                .map(|(key, value)| Header {
                    key: key.clone(),
                    value: value.clone(),
                })
                .collect(),
        });
        let destination = |endpoint: &Option<String>| {
            endpoint
                .as_ref()
                .map(|endpoint| TelemetryConnectionSettings {
                    destination_endpoint: endpoint.clone(),
                    // A withdrawal names nothing else (CLT-agent-and-gateway-measures): an empty endpoint stops that
                    // signal, and the backend's credential travelling with it would be a token
                    // handed out for a connection nobody is going to open.
                    headers: headers.clone().filter(|_| !endpoint.is_empty()),
                    ..Default::default()
                })
        };
        TelemetryOffer {
            own_metrics: destination(&config.metrics_endpoint),
            own_traces: destination(&config.traces_endpoint),
            own_logs: destination(&config.logs_endpoint),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `[tls]` section with everything admission needs.
    const TLS: &str =
        "[tls]\ncert_file = \"c.pem\"\nkey_file = \"k.pem\"\nclient_ca_file = \"ca.pem\"\n";

    #[test]
    fn parses_a_full_config() {
        let cfg: ServerConfig = toml::from_str(
            r#"
            listen = "127.0.0.1:9999"
            data_dir = "state"
            [tls]
            cert_file = "cert.pem"
            key_file = "key.pem"
            "#,
        )
        .expect("parse");
        assert_eq!(cfg.listen.port(), 9999);
        assert!(cfg.tls.is_some());
    }

    #[test]
    fn defaults_apply_to_an_empty_file() {
        let cfg: ServerConfig = toml::from_str("").expect("parse");
        assert_eq!(cfg.listen.port(), 4320);
        assert!(cfg.tls.is_none());
    }

    /// SEC-tls13-bounded-input-capped-waits: the Operator plane is a second listener, and by default it is on loopback — the
    /// only protection it has while nothing authenticates it.
    /// Verifies: SEC-tls13-bounded-input-capped-waits
    #[test]
    fn the_operator_plane_defaults_to_loopback_and_is_configurable() {
        let cfg: ServerConfig = toml::from_str("").expect("parse");
        assert_eq!(cfg.rest.listen.port(), 4321);
        assert!(
            cfg.rest.listen.ip().is_loopback(),
            "the REST API is not published to the network by default"
        );
        let opened: ServerConfig =
            toml::from_str("[rest]\nlisten = \"0.0.0.0:8080\"").expect("parse");
        assert_eq!(opened.rest.listen.to_string(), "0.0.0.0:8080");
    }

    /// `[rest.tls]` takes a certificate and its key and nothing else: the Operator plane asks for
    /// no client certificate, so a `client_ca_file` there is refused, and so is a missing key.
    /// Verifies: SEC-tls13-bounded-input-capped-waits
    #[test]
    fn rest_tls_takes_a_certificate_and_its_key_and_nothing_else() {
        let cfg: ServerConfig =
            toml::from_str("[rest.tls]\ncert_file = \"ui.pem\"\nkey_file = \"ui-key.pem\"\n")
                .expect("parse");
        let tls = cfg.rest.tls.expect("[rest.tls]");
        assert_eq!(tls.cert_file, PathBuf::from("ui.pem"));
        assert_eq!(tls.key_file, PathBuf::from("ui-key.pem"));
        let refused = toml::from_str::<ServerConfig>(
            "[rest.tls]\ncert_file = \"ui.pem\"\nkey_file = \"ui-key.pem\"\nclient_ca_file = \"ca.pem\"\n",
        )
        .expect_err("a client CA on the Operator plane");
        assert!(refused.to_string().contains("client_ca_file"), "{refused}");
        let refused = toml::from_str::<ServerConfig>("[rest.tls]\ncert_file = \"ui.pem\"\n")
            .expect_err("a certificate without its key");
        assert!(refused.to_string().contains("key_file"), "{refused}");
        let cfg: ServerConfig = toml::from_str("").expect("parse");
        assert!(cfg.rest.tls.is_none(), "the section is optional");
    }

    /// Two planes, two sockets: an address that cannot be bound twice is a configuration mistake,
    /// and it is named as one rather than surfacing as "address already in use" (SEC-tls13-bounded-input-capped-waits).
    /// Verifies: SEC-tls13-bounded-input-capped-waits
    #[test]
    fn two_planes_on_one_address_are_refused() {
        assert!(listeners_collide(
            "0.0.0.0:4320".parse().unwrap(),
            "0.0.0.0:4320".parse().unwrap()
        ));
        assert!(
            listeners_collide(
                "0.0.0.0:4320".parse().unwrap(),
                "127.0.0.1:4320".parse().unwrap()
            ),
            "a listener on every interface covers the loopback one"
        );
        assert!(!listeners_collide(
            "0.0.0.0:4320".parse().unwrap(),
            "127.0.0.1:4321".parse().unwrap()
        ));
        assert!(!listeners_collide(
            "127.0.0.1:4320".parse().unwrap(),
            "192.168.0.1:4320".parse().unwrap()
        ));
    }

    /// The Baseline requires a message size limit, recommends 64 MiB, and asks that it be
    /// configurable; zero is not "unlimited" but a limit that could carry nothing, so it fails.
    #[test]
    fn the_message_size_limit_defaults_to_the_recommended_value_and_is_configurable() {
        let cfg: ServerConfig = toml::from_str("").expect("parse");
        assert_eq!(cfg.max_message_size_bytes, 64 * 1024 * 1024);
        let tightened: ServerConfig =
            toml::from_str("max_message_size_bytes = 65536").expect("parse");
        assert_eq!(tightened.max_message_size_bytes, 65536);

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("server.toml");
        std::fs::write(&path, "max_message_size_bytes = 0\n").expect("write");
        let err = ServerConfig::load(&path).expect_err("zero must fail startup");
        assert!(err.contains("max_message_size_bytes"), "{err}");
    }

    /// The secret of a `password_file` or `secret_access_key_file` is held in a buffer wiped when
    /// it is dropped, its surrounding whitespace trimmed inside it: were `read_secret_file` to
    /// return a plain `String` again, this would not compile. A file that is not UTF-8 text is
    /// refused naming the key, without its bytes.
    /// Verifies: SEC-secrets-wiped-client-copies-locked
    #[test]
    fn a_secret_file_is_read_into_a_zeroizing_buffer() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("secret");
        let restrict = |path: &Path| {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
                    .expect("chmod");
            }
            #[cfg(not(unix))]
            let _ = path;
        };
        std::fs::write(&path, " s3cret\n").expect("write");
        restrict(&path);
        let held: zeroize::Zeroizing<String> =
            read_secret_file("[blobs.s3] secret_access_key_file", &path).expect("read");
        assert_eq!(held.as_str(), "s3cret");

        std::fs::write(&path, [0xff, 0xfe, b'x']).expect("write");
        restrict(&path);
        let err =
            read_secret_file("[database.postgres] password_file", &path).expect_err("not UTF-8");
        assert!(err.contains("[database.postgres] password_file"), "{err}");
        assert!(err.contains("not UTF-8 text"), "{err}");
    }

    /// `[packages] verification_key` is the operator's public key, hex, as the Client's key of the
    /// same name: absent by default, decoded when given, and a malformed one fails startup naming
    /// it (PKG-signed-packages-and-delivery §19).
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn a_malformed_verification_key_fails_startup() {
        let cfg: ServerConfig = toml::from_str("").expect("parse");
        assert_eq!(cfg.packages.verification_key(), Ok(None));
        let key = "ab".repeat(32);
        let cfg: ServerConfig =
            toml::from_str(&format!("[packages]\nverification_key = \"{key}\"\n")).expect("parse");
        assert_eq!(cfg.packages.verification_key(), Ok(Some(vec![0xab; 32])));

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("server.toml");
        for malformed in ["not-hex", "abcd"] {
            std::fs::write(
                &path,
                format!("[packages]\nverification_key = \"{malformed}\"\n"),
            )
            .expect("write");
            let err = ServerConfig::load(&path).expect_err("a malformed key fails startup");
            assert!(err.contains("[packages] verification_key"), "{err}");
        }
        let refused = toml::from_str::<ServerConfig>("[packages]\nallowed_sources = []\n")
            .expect_err("the section takes nothing else");
        assert!(refused.to_string().contains("allowed_sources"), "{refused}");
    }

    /// `[packages] verification_key_ml_dsa` is the operator's ML-DSA-65 public key, hex, as the
    /// Client's key of the same name: absent by default, decoded when given, and a malformed one
    /// fails startup naming it (PKG-signatures-hybrid-ml-dsa §6).
    /// Verifies: PKG-signatures-hybrid-ml-dsa
    #[test]
    fn a_malformed_ml_dsa_verification_key_fails_startup() {
        let cfg: ServerConfig = toml::from_str("").expect("parse");
        assert!(cfg
            .packages
            .verification_key_ml_dsa()
            .expect("unset")
            .is_none());
        let key = "ab".repeat(fleet_core::package::ML_DSA_65_PUBLIC_KEY_LEN);
        let cfg: ServerConfig = toml::from_str(&format!(
            "[packages]\nverification_key_ml_dsa = \"{key}\"\n"
        ))
        .expect("parse");
        assert_eq!(
            cfg.packages
                .verification_key_ml_dsa()
                .expect("well-formed")
                .expect("set")
                .to_bytes(),
            vec![0xab; fleet_core::package::ML_DSA_65_PUBLIC_KEY_LEN]
        );

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("server.toml");
        for malformed in ["not-hex".to_string(), "ab".repeat(32)] {
            std::fs::write(
                &path,
                format!("[packages]\nverification_key_ml_dsa = \"{malformed}\"\n"),
            )
            .expect("write");
            let err = ServerConfig::load(&path).expect_err("a malformed key fails startup");
            assert!(err.contains("[packages] verification_key_ml_dsa"), "{err}");
        }
    }

    /// Without ML-DSA-65 in the build, the capability passed as absent, `[packages]
    /// verification_key_ml_dsa` fails startup naming the key and the feature, a well-formed key
    /// included; unset, the Server starts (PKG-signatures-hybrid-ml-dsa §14).
    /// Verifies: PKG-signatures-hybrid-ml-dsa, DEV-post-quantum-in-tls-pki
    #[test]
    fn without_ml_dsa_65_an_ml_dsa_key_fails_startup() {
        let cfg: ServerConfig = toml::from_str("").expect("parse");
        assert_eq!(cfg.packages.check_ml_dsa_key(false), Ok(()));
        let key = "ab".repeat(fleet_core::package::ML_DSA_65_PUBLIC_KEY_LEN);
        let cfg: ServerConfig = toml::from_str(&format!(
            "[packages]\nverification_key_ml_dsa = \"{key}\"\n"
        ))
        .expect("parse");
        assert_eq!(
            cfg.packages.check_ml_dsa_key(false),
            Err(
                "[packages] verification_key_ml_dsa is set, and this Server is built without the \
                 post-quantum feature, so it cannot check an ML-DSA-65 signature — run a release \
                 build, build with --features post-quantum, or remove the key; without it the \
                 signatures are still stored and offered, each reported unchecked"
                    .to_string()
            )
        );
        assert_eq!(cfg.packages.check_ml_dsa_key(true), Ok(()));
    }

    /// Every package is offered as a path, so a leftover `advertised_url` is named and refused
    /// rather than ignored: it would tell the operator a mirror is in use that no Client reaches.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn a_leftover_advertised_url_fails_startup_naming_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("server.toml");
        std::fs::write(&path, "advertised_url = \"https://fleet.example:4320\"\n").expect("write");
        let err = ServerConfig::load(&path).expect_err("refused");
        assert!(err.contains("advertised_url is removed"), "{err}");
    }

    /// All state lives under one `data_dir`, `fleet-data` by default, and a leftover `config_dir`
    /// or `packages_dir` fails startup naming the key and `server migrate` — the directory it
    /// names holds trust data this Server would otherwise start without.
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn a_leftover_config_dir_or_packages_dir_fails_startup_naming_server_migrate() {
        let cfg: ServerConfig = toml::from_str("").expect("parse");
        assert_eq!(cfg.data_dir(), Some(Path::new("fleet-data")));
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("server.toml");
        for key in ["config_dir", "packages_dir"] {
            std::fs::write(&path, format!("{key} = \"old\"\n")).expect("write");
            let err = ServerConfig::load(&path).expect_err("refused");
            assert!(err.contains(&format!("{key} is removed")), "{err}");
            assert!(err.contains("server migrate"), "{err}");
        }
    }

    #[test]
    fn the_total_package_store_ceiling_defaults_is_configurable_and_rejects_zero() {
        let cfg: ServerConfig = toml::from_str("").expect("parse");
        assert_eq!(cfg.max_total_package_bytes, 16 * 1024 * 1024 * 1024);
        let tightened: ServerConfig =
            toml::from_str("max_total_package_bytes = 1048576").expect("parse");
        assert_eq!(tightened.max_total_package_bytes, 1_048_576);

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("server.toml");
        std::fs::write(&path, "max_total_package_bytes = 0\n").expect("write");
        let err = ServerConfig::load(&path).expect_err("zero must fail startup");
        assert!(err.contains("max_total_package_bytes"), "{err}");
    }

    #[test]
    fn the_agent_ceiling_defaults_is_configurable_and_rejects_zero() {
        let cfg: ServerConfig = toml::from_str("").expect("parse");
        assert_eq!(cfg.max_agents, crate::fleet::DEFAULT_MAX_AGENTS);
        let tightened: ServerConfig = toml::from_str("max_agents = 500").expect("parse");
        assert_eq!(tightened.max_agents, 500);

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("server.toml");
        std::fs::write(&path, "max_agents = 0\n").expect("write");
        let err = ServerConfig::load(&path).expect_err("zero must fail startup");
        assert!(err.contains("max_agents"), "{err}");
    }

    /// The three shapes `[telemetry_offer]` admits: a destination, a withdrawal, and a mistake.
    /// The withdrawal is the one CLT-agent-and-gateway-measures adds — an empty endpoint is a thing to say, not a URL to
    /// check — and it must not be waved through for a value that is merely wrong.
    /// Verifies: CLT-agent-and-gateway-measures
    #[test]
    fn an_empty_endpoint_is_a_withdrawal_and_a_wrong_one_is_still_an_error() {
        let section = |body: &str| {
            toml::from_str::<TelemetryOfferConfig>(body)
                .expect("parse")
                .check()
        };

        assert!(section("metrics_endpoint = \"https://otlp.example/v1/metrics\"").is_ok());
        assert!(
            section("metrics_endpoint = \"\"").is_ok(),
            "an empty endpoint withdraws the signal"
        );

        let err = section("metrics_endpoint = \"collector:4318\"")
            .expect_err("a bare host is not an OTLP/HTTP URL");
        assert!(err.contains("metrics_endpoint"), "{err}");

        let err = section("").expect_err("an empty section offers nothing");
        assert!(err.contains("at least one"), "{err}");
    }

    /// Verifies: DEV-ten-crates-drivers-apart
    #[test]
    fn rejects_unknown_keys() {
        assert!(toml::from_str::<ServerConfig>("listne = \"0.0.0.0:1\"").is_err());
    }

    /// No credential in `server.toml` authenticates on its own: an operator's password in clear is
    /// refused at startup, the section and the user named and the value never echoed (SEC-admission-bootstrap-ca-optional §21).
    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn a_plaintext_credential_is_refused_naming_its_entry() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("server.toml");
        for listen in ["127.0.0.1:4321", "0.0.0.0:4321"] {
            std::fs::write(
                &path,
                format!(
                    "[rest]\nlisten = \"{listen}\"\n[rest.auth.basic_users]\nops = \"plain-password\"\n{TLS}"
                ),
            )
            .expect("write");
            let err = ServerConfig::load(&path).expect_err("a password in clear");
            assert!(
                err.contains("[rest.auth.basic_users] user \"ops\""),
                "names the entry: {err}"
            );
            assert!(
                err.contains("hash-credential --basic"),
                "says how to fix it: {err}"
            );
            assert!(!err.contains("plain-"), "never echoes the value: {err}");
        }
    }

    /// The Agent plane has no credential of its own: a leftover `[auth]` is refused at startup,
    /// named, with the reason, whatever it holds (SEC-admission-bootstrap-ca-optional §1).
    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn an_auth_section_is_refused_at_startup() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("server.toml");
        for auth in [
            "[auth]\n",
            "[auth]\nbearer_tokens = [\"sha256:00\"]\n",
            "[auth.basic_users]\nfleet = \"plain-password\"\n",
        ] {
            std::fs::write(&path, format!("{auth}{TLS}")).expect("write");
            let err = ServerConfig::load(&path).expect_err(auth);
            assert!(err.contains("[auth]"), "names the section: {err}");
            assert!(
                err.contains("admits by client certificate alone"),
                "says why: {err}"
            );
            assert!(!err.contains("plain-"), "never echoes a value: {err}");
        }
        std::fs::write(&path, TLS).expect("write");
        ServerConfig::load(&path).expect("no [auth], no refusal");
    }

    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn a_weak_argon2id_hash_is_refused() {
        use argon2::password_hash::PasswordHasher as _;
        let cheap = argon2::Argon2::new(
            argon2::Algorithm::Argon2id,
            argon2::Version::V0x13,
            argon2::Params::new(4096, 1, 1, None).expect("params"),
        )
        .hash_password_with_salt(b"secret", b"0123456789abcdef")
        .expect("hash")
        .to_string();
        let auth: RestAuthConfig =
            toml::from_str(&format!("[basic_users]\nops = {cheap:?}\n")).expect("parse");
        let err = auth.check().expect_err("cheaper than the minimum");
        assert!(err.contains("cheaper"), "{err}");
    }

    /// The Operator plane's own credentials (SEC-admission-bootstrap-ca-optional), precomputed into the header values that
    /// authenticate, with the challenge that makes a browser ask rather than give up.
    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn rest_auth_verifies_its_hashes_and_carries_the_basic_challenge() {
        let cfg: ServerConfig = toml::from_str(&format!(
            "[rest]\nlisten = \"127.0.0.1:4321\"\n[rest.auth.basic_users]\nfleet = {:?}\n",
            crate::operator_plane::credentials::hash_basic("secret").expect("hash"),
        ))
        .expect("parse");
        let auth = cfg.rest.auth.expect("rest auth");
        // base64("fleet:secret")
        assert!(auth
            .credentials()
            .expect("credentials")
            .verify("Basic ZmxlZXQ6c2VjcmV0"));
        assert_eq!(auth.challenge(), r#"Basic realm="opamp""#);
        assert!(auth.check().is_ok());

        // Absent means open — the zero-configuration default this plane still has.
        let open: ServerConfig = toml::from_str("").expect("parse");
        assert!(open.rest.auth.is_none());
    }

    /// A section that authenticates nobody locks the operator out of their own Server, and a
    /// half-written credential is a mistake rather than an intent — both fail at startup.
    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn an_unusable_rest_auth_section_is_rejected() {
        let empty: RestAuthConfig = toml::from_str("").expect("parses; emptiness is semantic");
        assert!(empty.check().is_err());
        let blank: RestAuthConfig = toml::from_str("[basic_users]\nfleet = \"\"").expect("parse");
        assert!(blank.check().is_err());

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("server.toml");
        std::fs::write(&path, "[rest.auth]\n").expect("write");
        let err = ServerConfig::load(&path).expect_err("an empty section must fail startup");
        assert!(err.contains("[rest.auth.basic_users]"), "{err}");

        // Bearer is not a scheme this plane has, and a typo fails loudly
        // (DEV-ten-crates-drivers-apart, SEC-admission-bootstrap-ca-optional).
        assert!(toml::from_str::<ServerConfig>("[rest.auth]\nbearer_tokens = [\"tok\"]").is_err());
    }

    /// Verifies: SEC-connection-settings-never-plaintext
    #[test]
    fn a_connection_offer_needs_at_least_one_field() {
        let empty: ConnectionOfferConfig =
            toml::from_str("").expect("parses; emptiness is semantic");
        assert!(empty.check().is_err());
    }

    /// A credential key is refused by name, whatever else the section offers (SEC-connection-settings-never-plaintext §1).
    /// Verifies: SEC-connection-settings-never-plaintext
    #[test]
    fn a_connection_offer_refuses_a_credential_key_naming_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("server.toml");
        for (key, value) in [
            ("bearer_token_file", "\"/etc/fleet/token\""),
            ("username", "\"fleet\""),
            ("password_file", "\"/etc/fleet/password\""),
            ("bearer_token", "\"secret-token\""),
            ("password", "\"secret-password\""),
        ] {
            let offer: ConnectionOfferConfig =
                toml::from_str(&format!("heartbeat_interval_secs = 15\n{key} = {value}\n"))
                    .expect("parses; the refusal is semantic");
            let err = offer.check().expect_err(key);
            assert!(err.contains(&format!("[connection_offer] {key} ")), "{err}");
            assert!(!err.contains("secret-"), "never echoes the value: {err}");

            std::fs::write(
                &path,
                format!("[connection_offer]\nheartbeat_interval_secs = 15\n{key} = {value}\n{TLS}"),
            )
            .expect("write");
            let err = ServerConfig::load(&path).expect_err("refused at startup");
            assert!(err.contains(&format!("[connection_offer] {key} ")), "{err}");
        }
    }

    /// Verifies: SEC-connection-settings-never-plaintext
    #[test]
    fn a_connection_offer_rejects_a_bad_endpoint_scheme() {
        let bad: ConnectionOfferConfig =
            toml::from_str("endpoint = \"ftp://x/v1/opamp\"").expect("parse");
        assert!(bad.check().is_err());
        let good: ConnectionOfferConfig =
            toml::from_str("endpoint = \"wss://x/v1/opamp\"").expect("parse");
        assert!(good.check().is_ok());
    }

    /// Verifies: SEC-connection-settings-never-plaintext
    #[test]
    fn a_connection_offer_refuses_a_plaintext_endpoint_off_loopback_naming_the_setting() {
        for endpoint in [
            "ws://fleet.example/v1/opamp",
            "http://10.0.0.1:4320/v1/opamp",
        ] {
            let offer: ConnectionOfferConfig =
                toml::from_str(&format!("endpoint = \"{endpoint}\"")).expect("parse");
            let err = offer.check().expect_err(endpoint);
            assert!(err.contains("[connection_offer] endpoint"), "{err}");
        }
    }

    /// An offer never moves a fleet to plaintext, on a loopback IP literal neither.
    /// Verifies: SEC-connection-settings-never-plaintext
    #[test]
    fn a_connection_offer_refuses_a_plaintext_endpoint_on_a_loopback_ip_literal() {
        for endpoint in ["ws://127.0.0.1:4320/v1/opamp", "http://[::1]:4320/v1/opamp"] {
            let offer: ConnectionOfferConfig =
                toml::from_str(&format!("endpoint = \"{endpoint}\"")).expect("parse");
            let err = offer.check().expect_err(endpoint);
            assert!(err.contains("[connection_offer] endpoint"), "{err}");
            assert!(err.contains("never moves a fleet to plaintext"), "{err}");
        }
    }

    /// Verifies: SEC-connection-settings-never-plaintext
    #[test]
    fn a_connection_offer_refuses_a_plaintext_endpoint_on_localhost() {
        let offer: ConnectionOfferConfig =
            toml::from_str("endpoint = \"ws://localhost:4320/v1/opamp\"").expect("parse");
        assert!(offer.check().is_err());
    }

    /// The certificate is the whole of admission: a Server without the client CA does not start,
    /// and neither does an `[enrolment]` without a CA to sign what it approves.
    /// Verifies: SEC-admission-bootstrap-ca-optional, Q-1
    #[test]
    fn the_client_ca_is_required_at_startup() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("server.toml");
        std::fs::write(
            &path,
            "[tls]\ncert_file = \"c.pem\"\nkey_file = \"k.pem\"\n",
        )
        .expect("write");
        let err = ServerConfig::load(&path).expect_err("no client CA");
        assert!(err.contains("client_ca_file is required"), "{err}");

        std::fs::write(&path, TLS).expect("write");
        ServerConfig::load(&path).expect("the client CA is all admission needs");

        std::fs::write(
            &path,
            format!("{TLS}[enrolment]\nbootstrap_ca_file = \"boot.pem\"\n"),
        )
        .expect("write");
        let err = ServerConfig::load(&path).expect_err("enrolment without a CA");
        assert!(err.contains("[enrolment] needs [client_ca]"), "{err}");
    }

    /// An `[enrolment]` names a way to enrol: a bootstrap CA, a token listener or both. With
    /// neither the Server does not start; with either alone it does (SEC-admission-bootstrap-ca-optional §17).
    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn an_enrolment_section_needs_a_bootstrap_ca_or_a_token_listener() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("server.toml");
        let ca = dir.path().join("ca.pem");
        let key = dir.path().join("ca-key.pem");
        for file in [&ca, &key] {
            std::fs::write(file, "x").expect("write");
        }
        let load = |enrolment: &str| {
            std::fs::write(
                &path,
                format!(
                    "{TLS}[client_ca]\ncert_file = {ca:?}\nkey_file = {key:?}\n[enrolment]\n\
                     {enrolment}"
                ),
            )
            .expect("write");
            ServerConfig::load(&path)
        };
        let err = load("").expect_err("neither way to enrol");
        assert!(
            err.contains("[enrolment] needs bootstrap_ca_file, token_listen"),
            "{err}"
        );
        let tokens = load("token_listen = \"0.0.0.0:4322\"\n").expect("tokens alone");
        assert!(
            tokens
                .enrolment
                .as_ref()
                .is_some_and(|enrolment| enrolment.bootstrap_ca_file.is_none()),
            "a token listener needs no bootstrap CA"
        );
        load("bootstrap_ca_file = \"boot.pem\"\n").expect("a bootstrap CA alone");
        load("bootstrap_ca_file = \"boot.pem\"\ntoken_listen = \"0.0.0.0:4322\"\n").expect("both");
    }

    /// A key of the bootstrap CA without `bootstrap_ca_file` refuses startup, naming the key
    /// setting (SEC-admission-bootstrap-ca-optional §17).
    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn a_bootstrap_ca_key_without_its_certificate_is_refused() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("server.toml");
        let ca = dir.path().join("ca.pem");
        let key = dir.path().join("ca-key.pem");
        for file in [&ca, &key] {
            std::fs::write(file, "x").expect("write");
        }
        for (setting, line) in [
            (
                "bootstrap_ca_key_file",
                "bootstrap_ca_key_file = \"b-key.pem\"\n",
            ),
            ("bootstrap_ca_key_label", "bootstrap_ca_key_label = \"b\"\n"),
        ] {
            std::fs::write(
                &path,
                format!(
                    "{TLS}[client_ca]\ncert_file = {ca:?}\nkey_file = {key:?}\n[enrolment]\n\
                     token_listen = \"0.0.0.0:4322\"\n{line}"
                ),
            )
            .expect("write");
            let err = ServerConfig::load(&path).expect_err(setting);
            assert!(
                err.contains(&format!(
                    "[enrolment] {setting} is set without bootstrap_ca_file"
                )),
                "{setting}: {err}"
            );
        }
    }

    /// `[enrolment] token_listen` on the Agent plane's or the Operator plane's address, without
    /// `[client_ca]` fails startup naming the key; on an address of its own it starts, beside the
    /// PostgreSQL store too (SEC-enrolment-by-token §7).
    /// Verifies: SEC-enrolment-by-token
    #[test]
    fn token_listen_needs_an_address_of_its_own_and_the_client_ca() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("server.toml");
        let ca = dir.path().join("ca.pem");
        let key = dir.path().join("ca-key.pem");
        for file in [&ca, &key] {
            std::fs::write(file, "x").expect("write");
        }
        let client_ca = format!("[client_ca]\ncert_file = {ca:?}\nkey_file = {key:?}\n");
        let load = |keys: &str| {
            std::fs::write(&path, format!("{TLS}{keys}")).expect("write");
            ServerConfig::load(&path)
        };
        let enrolment = |listen: &str| {
            format!("[enrolment]\nbootstrap_ca_file = \"boot.pem\"\ntoken_listen = \"{listen}\"\n")
        };
        let config = load(&format!("{client_ca}{}", enrolment("0.0.0.0:4322")))
            .expect("an address of its own");
        assert_eq!(
            config
                .enrolment
                .as_ref()
                .and_then(|enrolment| enrolment.token_listen)
                .map(|listen| listen.to_string()),
            Some("0.0.0.0:4322".to_string())
        );
        for taken in [
            "0.0.0.0:4320",
            "127.0.0.1:4320",
            "127.0.0.1:4321",
            "0.0.0.0:4321",
        ] {
            let err = load(&format!("{client_ca}{}", enrolment(taken))).expect_err(taken);
            assert!(err.contains("[enrolment] token_listen"), "{taken}: {err}");
        }
        let err = load(&enrolment("0.0.0.0:4322")).expect_err("without [client_ca]");
        assert!(err.contains("[enrolment] token_listen"), "{err}");
        assert!(err.contains("[client_ca]"), "{err}");
        let config = load(&format!(
            "[database]\nstore = \"postgres\"\n[database.postgres]\nhost = \"127.0.0.1\"\n\
             dbname = \"fleet\"\nuser = \"fleet\"\npassword_file = \"pw\"\ntls = false\n\
             {client_ca}{}",
            enrolment("0.0.0.0:4322")
        ))
        .expect("beside PostgreSQL");
        assert!(config.database.postgres().is_some());
        assert_eq!(
            config
                .enrolment
                .as_ref()
                .and_then(|enrolment| enrolment.token_listen),
            Some("0.0.0.0:4322".parse().expect("an address"))
        );
    }

    /// The share of the enrolment queue one bootstrap certificate may hold runs from 1 to 1024,
    /// 256 by default; anything else fails startup naming the key.
    /// Verifies: SEC-bootstrap-certificates-and-enrolment
    #[test]
    fn max_pending_per_bootstrap_runs_from_1_to_1024() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("server.toml");
        // `[enrolment]` needs a `[client_ca]` whose files exist; their content is not read here.
        let (cert, key) = (dir.path().join("ca.pem"), dir.path().join("ca-key.pem"));
        std::fs::write(&cert, "").expect("write");
        std::fs::write(&key, "").expect("write");
        let with = |line: &str| {
            format!(
                "{TLS}[client_ca]\ncert_file = {:?}\nkey_file = {:?}\n\
                 [enrolment]\nbootstrap_ca_file = \"boot.pem\"\n{line}",
                cert.display().to_string(),
                key.display().to_string(),
            )
        };
        std::fs::write(&path, with("")).expect("write");
        let config = ServerConfig::load(&path).expect("the default");
        assert_eq!(
            config
                .enrolment
                .expect("enrolment")
                .max_pending_per_bootstrap,
            256
        );
        for ok in [1, 1024] {
            std::fs::write(&path, with(&format!("max_pending_per_bootstrap = {ok}\n")))
                .expect("write");
            ServerConfig::load(&path).expect("within bounds");
        }
        for bad in [0, 1025] {
            std::fs::write(&path, with(&format!("max_pending_per_bootstrap = {bad}\n")))
                .expect("write");
            let err = ServerConfig::load(&path).expect_err("out of bounds");
            assert!(
                err.contains("[enrolment] max_pending_per_bootstrap"),
                "{bad}: {err}"
            );
        }
    }

    /// Verifies: SEC-tls13-bounded-input-capped-waits
    #[test]
    fn max_connections_defaults_per_plane_and_zero_is_refused() {
        let cfg: ServerConfig = toml::from_str("").expect("parse");
        assert_eq!(cfg.max_connections, 10_000);
        assert_eq!(cfg.rest.max_connections, 256);
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("server.toml");
        for body in ["max_connections = 0\n", "[rest]\nmax_connections = 0\n"] {
            std::fs::write(&path, body).expect("write");
            let err = ServerConfig::load(&path).expect_err("zero must fail startup");
            assert!(err.contains("max_connections"), "{err}");
        }
    }

    /// Verifies: SEC-tls13-bounded-input-capped-waits
    #[test]
    fn the_agent_rate_limit_defaults_and_refuses_zero() {
        let cfg: ServerConfig = toml::from_str("").expect("parse");
        assert_eq!(
            cfg.agent_rate_limit.limits(),
            crate::trust::agent_rate::Limits {
                messages_per_sec: 10,
                burst: 300,
                gateway_messages_per_sec: 500,
                gateway_burst: 10_000,
            }
        );
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("server.toml");
        for key in [
            "messages_per_sec",
            "burst",
            "gateway_messages_per_sec",
            "gateway_burst",
        ] {
            std::fs::write(&path, format!("{TLS}[agent_rate_limit]\n{key} = 0\n")).expect("write");
            let err = ServerConfig::load(&path).expect_err("zero must fail startup");
            assert!(err.contains(&format!("[agent_rate_limit] {key}")), "{err}");
        }
        std::fs::write(
            &path,
            format!("{TLS}[agent_rate_limit]\nmessages_per_second = 5\n"),
        )
        .expect("write");
        let err = ServerConfig::load(&path).expect_err("an unknown key");
        assert!(err.contains("messages_per_second"), "{err}");
        std::fs::write(&path, format!("{TLS}[agent_rate_limit]\nburst = 50\n")).expect("write");
        assert_eq!(
            ServerConfig::load(&path)
                .expect("loads")
                .agent_rate_limit
                .burst,
            50
        );
    }

    /// Verifies: SEC-tls13-bounded-input-capped-waits
    #[test]
    fn a_limit_below_the_heartbeat_for_256_agents_warns_naming_both_keys() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("server.toml");
        std::fs::write(
            &path,
            format!(
                "{TLS}[agent_rate_limit]\nmessages_per_sec = 5\n\
                 [connection_offer]\nheartbeat_interval_secs = 30\n"
            ),
        )
        .expect("write");
        let config = ServerConfig::load(&path).expect("a low limit still starts");
        let warning = config.rate_limit_warning().expect("a warning");
        assert!(
            warning.contains("[agent_rate_limit] messages_per_sec")
                && warning.contains("[connection_offer] heartbeat_interval_secs"),
            "{warning}"
        );

        std::fs::write(&path, TLS).expect("write");
        let config = ServerConfig::load(&path).expect("defaults");
        assert_eq!(config.rate_limit_warning(), None, "10 times 30 carries 300");
    }

    /// Verifies: SEC-tls13-bounded-input-capped-waits
    #[test]
    fn the_agent_plane_defaults_to_the_loopback() {
        let cfg: ServerConfig = toml::from_str("").expect("parse");
        assert_eq!(cfg.listen, "127.0.0.1:4320".parse().expect("address"));
    }

    /// Verifies: SEC-tls13-bounded-input-capped-waits, SEC-admission-bootstrap-ca-optional, Q-1
    #[test]
    fn a_server_without_tls_is_refused_at_startup() {
        let dir = tempfile::tempdir().expect("tempdir");
        // No file at all is the defaults, and the defaults serve no TLS.
        let missing = ServerConfig::load_layered(None, Vec::new()).expect_err("no tls");
        assert!(missing.contains("[tls] is required"), "{missing}");
        let path = dir.path().join("server.toml");
        std::fs::write(&path, "listen = \"127.0.0.1:4320\"\n").expect("write");
        let err = ServerConfig::load(&path).expect_err("no tls");
        assert!(err.contains("[tls] is required"), "{err}");
    }

    /// Verifies: SEC-tls13-bounded-input-capped-waits, SEC-admission-bootstrap-ca-optional
    #[test]
    fn the_operator_plane_requires_authentication_off_the_loopback() {
        let tls = TLS;
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("server.toml");
        std::fs::write(&path, format!("[rest]\nlisten = \"0.0.0.0:4321\"\n{tls}")).expect("write");
        let err = ServerConfig::load(&path).expect_err("open plane without auth");
        assert!(err.contains("[rest.auth] is required"), "{err}");

        let guarded = format!(
            "[rest]\nlisten = \"0.0.0.0:4321\"\n[rest.auth.basic_users]\nops = {:?}\n",
            crate::operator_plane::credentials::hash_basic("s3cret").expect("hash")
        );
        std::fs::write(&path, format!("{guarded}{tls}")).expect("write");
        ServerConfig::load(&path).expect("guarded plane loads");

        std::fs::write(&path, tls).expect("write");
        ServerConfig::load(&path).expect("a loopback plane needs no authentication");
    }

    /// The variables of a test, as the process environment would hand them over.
    fn variables(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(name, value)| ((*name).to_string(), (*value).to_string()))
            .collect()
    }

    /// The `[tls]` section as variables, for a configuration that comes from the environment alone.
    const TLS_VARIABLES: [(&str, &str); 3] = [
        ("FLEET_SERVER__TLS__CERT_FILE", "c.pem"),
        ("FLEET_SERVER__TLS__KEY_FILE", "k.pem"),
        ("FLEET_SERVER__TLS__CLIENT_CA_FILE", "ca.pem"),
    ];

    /// A mistake in the file is named with its line, also when the environment sets other keys
    /// beside it (SRV-configuration-toml-and-environment §7: the file's checks hold as they did).
    /// Verifies: SRV-configuration-toml-and-environment
    #[test]
    fn a_mistake_in_the_file_names_its_line_whatever_the_environment_sets() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("server.toml");
        std::fs::write(
            &path,
            format!("data_dir = \"from-file\"\n\nstale_after_secs = \"soon\"\n{TLS}"),
        )
        .expect("write");
        for set in [&[][..], &[("FLEET_SERVER__DATA_DIR", "/var/lib/fleet")][..]] {
            let err =
                ServerConfig::load_layered(Some(&path), variables(set)).expect_err("not a number");
            assert!(err.contains("line 3"), "{set:?}: {err}");
            assert!(err.contains("stale_after_secs"), "{set:?}: {err}");
        }
    }

    /// A variable sets the key its name spells, over the file's value; a key no variable names
    /// keeps the file's; and a variable that does not start with the prefix configures nothing.
    /// The `[database]` example of the ADR's Enforcement is among them.
    /// Verifies: SRV-configuration-toml-and-environment
    #[test]
    fn the_environment_overrides_the_files_keys_and_keeps_the_rest() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("server.toml");
        std::fs::write(
            &path,
            format!(
                "data_dir = \"from-file\"\nstale_after_secs = 120\n\
                 [connection_offer]\nheartbeat_interval_secs = 30\n\
                 [rest.tls]\ncert_file = \"file-ui.pem\"\nkey_file = \"file-ui-key.pem\"\n\
                 [database]\nstore = \"postgres\"\n\
                 [database.postgres]\nhost = \"db.example\"\nport = 5432\ndbname = \"fleet\"\n\
                 user = \"fleet\"\npassword_file = \"/run/secrets/pg\"\n{TLS}"
            ),
        )
        .expect("write");
        let layered = ServerConfig::load_layered(
            Some(&path),
            variables(&[
                ("FLEET_SERVER__DATABASE__POSTGRES__PORT", "5433"),
                ("FLEET_SERVER__DATA_DIR", "/var/lib/fleet"),
                ("FLEET_SERVER__REST__TLS__CERT_FILE", "/run/secrets/ui.pem"),
                (
                    "FLEET_SERVER__CONNECTION_OFFER__HEARTBEAT_INTERVAL_SECS",
                    "45",
                ),
                ("FLEET_SERVER_CONFIG", "ignored.toml"),
                ("FLEET_OTHER__DATA_DIR", "ignored"),
            ]),
        )
        .expect("loads");
        let config = layered.config;
        assert_eq!(config.data_dir(), Some(Path::new("/var/lib/fleet")));
        let rest_tls = config.rest.tls.expect("[rest.tls]");
        assert_eq!(rest_tls.cert_file, PathBuf::from("/run/secrets/ui.pem"));
        assert_eq!(rest_tls.key_file, PathBuf::from("file-ui-key.pem"));
        assert_eq!(
            config
                .connection_offer
                .expect("[connection_offer]")
                .heartbeat_interval_secs,
            Some(45)
        );
        let database = config.database.postgres().expect("[database.postgres]");
        assert_eq!(database.port, 5433);
        assert_eq!(database.host, "db.example", "a key no variable names");
        assert_eq!(config.stale_after_secs, 120, "a key no variable names");
        assert!(layered.origin.contains("server.toml"), "{}", layered.origin);
    }

    /// No file named and none in the working directory: the defaults, with the environment over
    /// them, which can be the whole configuration.
    /// Verifies: SRV-configuration-toml-and-environment
    #[test]
    fn without_a_file_the_configuration_is_built_from_defaults_and_the_environment() {
        let dir = tempfile::tempdir().expect("tempdir");
        let default = dir.path().join("server.toml");
        let file = config_file(None, None, &default).expect("no file is no error");
        assert_eq!(file, None);
        let config = ServerConfig::load_layered(file.as_deref(), variables(&TLS_VARIABLES))
            .expect("the environment carries [tls]")
            .config;
        assert_eq!(config.tls.expect("[tls]").cert_file, PathBuf::from("c.pem"));
        assert_eq!(config.listen.port(), 4320, "a default");

        std::fs::write(&default, TLS).expect("write");
        assert_eq!(
            config_file(None, None, &default).expect("found"),
            Some(default.clone()),
            "server.toml in the working directory is read when it exists"
        );
    }

    /// A file named by `--config` or by `FLEET_SERVER_CONFIG` has to exist; `--config` wins over
    /// the variable.
    /// Verifies: SRV-configuration-toml-and-environment
    #[test]
    fn a_named_configuration_file_that_does_not_exist_fails_startup_naming_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let default = dir.path().join("server.toml");
        std::fs::write(&default, TLS).expect("write");
        let missing = dir.path().join("missing.toml");
        let err = config_file(Some(missing.clone()), None, &default).expect_err("--config");
        assert!(err.contains(&missing.display().to_string()), "{err}");
        let err = config_file(None, Some(missing.clone().into_os_string()), &default)
            .expect_err("FLEET_SERVER_CONFIG");
        assert!(err.contains(&missing.display().to_string()), "{err}");
        assert_eq!(
            config_file(
                Some(default.clone()),
                Some(missing.into_os_string()),
                &default
            )
            .expect("--config wins"),
            Some(default)
        );
    }

    /// A variable naming no key fails startup naming the variable, as an unknown key in the file
    /// does; so does one with an empty segment, and one that reaches into a key that is no table.
    /// Verifies: SRV-configuration-toml-and-environment
    #[test]
    fn an_unknown_variable_fails_startup_naming_it() {
        for (name, value) in [
            ("FLEET_SERVER__REST__TLSS__CERT_FILE", "ui.pem"),
            ("FLEET_SERVER__LISTNE", "127.0.0.1:4320"),
            ("FLEET_SERVER__REST____TLS", "x"),
            ("FLEET_SERVER__", "x"),
            ("FLEET_SERVER__STALE_AFTER_SECS__X", "1"),
            ("FLEET_SERVER__REST", "{ lisen = \"127.0.0.1:4321\" }"),
        ] {
            let mut pairs = TLS_VARIABLES.to_vec();
            if name == "FLEET_SERVER__STALE_AFTER_SECS__X" {
                pairs.push(("FLEET_SERVER__STALE_AFTER_SECS", "90"));
            }
            pairs.push((name, value));
            let err = ServerConfig::load_layered(None, variables(&pairs)).expect_err(name);
            assert!(err.starts_with(&format!("{name} names no key")), "{err}");
        }
    }

    /// A key has one spelling and one variable: a lower-case name, or two variables of which one
    /// sets a table the other reaches into, fails startup naming them.
    /// Verifies: SRV-configuration-toml-and-environment
    #[test]
    fn a_key_is_set_by_one_upper_case_variable() {
        let mut pairs = TLS_VARIABLES.to_vec();
        pairs.push(("FLEET_SERVER__listen", "127.0.0.1:4320"));
        let err = ServerConfig::load_layered(None, variables(&pairs)).expect_err("lower case");
        assert!(
            err.starts_with("FLEET_SERVER__listen names no key"),
            "{err}"
        );

        let mut pairs = TLS_VARIABLES.to_vec();
        pairs.push(("FLEET_SERVER__REST", "{ listen = \"127.0.0.1:4321\" }"));
        pairs.push(("FLEET_SERVER__REST__LISTEN", "127.0.0.1:4322"));
        let err = ServerConfig::load_layered(None, variables(&pairs)).expect_err("twice");
        assert!(
            err.contains("FLEET_SERVER__REST and FLEET_SERVER__REST__LISTEN both set"),
            "{err}"
        );
    }

    /// A value whose type does not fit its key fails startup naming the variable and the type the
    /// key expects.
    /// Verifies: SRV-configuration-toml-and-environment
    #[test]
    fn a_value_of_the_wrong_type_fails_startup_naming_the_variable_and_the_type() {
        for (name, value, expected) in [
            ("FLEET_SERVER__STALE_AFTER_SECS", "soon", "u64"),
            ("FLEET_SERVER__DATA_DIR", "1234", "path"),
            (
                "FLEET_SERVER__CONNECTION_OFFER__HEARTBEAT_INTERVAL_SECS",
                "-1",
                "u64",
            ),
        ] {
            let mut pairs = TLS_VARIABLES.to_vec();
            pairs.push((name, value));
            let err = ServerConfig::load_layered(None, variables(&pairs)).expect_err(name);
            assert!(err.starts_with(&format!("{name}: ")), "{err}");
            assert!(err.contains(&format!("expected {expected}")), "{err}");
        }
    }

    /// A value is a TOML value, and what does not parse as one is the string it is: a path needs
    /// no quotes, a quoted number is a string, a bare one an integer.
    /// Verifies: SRV-configuration-toml-and-environment
    #[test]
    fn a_bare_word_is_a_string_and_a_quoted_number_too() {
        let read = environment(variables(&[
            ("FLEET_SERVER__A", "/run/secrets/pg"),
            ("FLEET_SERVER__B", "\"1234\""),
            ("FLEET_SERVER__C", "1234"),
            ("FLEET_SERVER__D", "true"),
            ("FLEET_SERVER__E", "[\"a\", \"b\"]"),
            ("FLEET_SERVER__F", "{ g = 1 }"),
        ]))
        .expect("read");
        let values: Vec<_> = read.iter().map(|variable| variable.value.clone()).collect();
        assert_eq!(
            values,
            vec![
                toml::Value::String("/run/secrets/pg".into()),
                toml::Value::String("1234".into()),
                toml::Value::Integer(1234),
                toml::Value::Boolean(true),
                toml::Value::Array(vec!["a".into(), "b".into()]),
                toml::Value::Table(toml::Table::from_iter([(
                    "g".to_string(),
                    toml::Value::Integer(1)
                )])),
            ]
        );

        let mut pairs = TLS_VARIABLES.to_vec();
        pairs.push(("FLEET_SERVER__DATA_DIR", "\"1234\""));
        pairs.push((
            "FLEET_SERVER__ENROLMENT__BOOTSTRAP_CA_FILE",
            "/run/secrets/pg",
        ));
        let err = ServerConfig::load_layered(None, variables(&pairs))
            .expect_err("[enrolment] without [client_ca]");
        assert!(err.contains("[enrolment] needs [client_ca]"), "{err}");
        pairs.pop();
        let config = ServerConfig::load_layered(None, variables(&pairs))
            .expect("a quoted number is a string")
            .config;
        assert_eq!(config.data_dir(), Some(Path::new("1234")));
    }

    /// Credentials never come from the environment: `basic_users` set from it, by key or inside a
    /// table set whole, fails startup naming `basic_users_file`, and the same holds for
    /// `[telemetry_offer] headers` and `headers_file`.
    /// Verifies: SRV-configuration-toml-and-environment
    #[test]
    fn the_environment_names_credentials_by_file_alone() {
        for (name, value, file_key) in [
            (
                "FLEET_SERVER__REST__AUTH__BASIC_USERS",
                "{ ops = \"x\" }",
                "basic_users_file",
            ),
            (
                "FLEET_SERVER__REST__AUTH__BASIC_USERS__OPS",
                "x",
                "basic_users_file",
            ),
            (
                "FLEET_SERVER__REST__AUTH",
                "{ basic_users = { ops = \"x\" } }",
                "basic_users_file",
            ),
            (
                "FLEET_SERVER__TELEMETRY_OFFER__HEADERS",
                "{ a = \"x\" }",
                "headers_file",
            ),
            (
                "FLEET_SERVER__TELEMETRY_OFFER__HEADERS__AUTHORIZATION",
                "x",
                "headers_file",
            ),
        ] {
            let mut pairs = TLS_VARIABLES.to_vec();
            pairs.push((name, value));
            let err = ServerConfig::load_layered(None, variables(&pairs)).expect_err(name);
            assert!(err.starts_with(name), "{err}");
            assert!(err.contains(file_key), "{err}");
        }
    }

    /// A table named by a file is never beside the same table inline: startup fails naming both.
    /// Verifies: SRV-configuration-toml-and-environment
    #[test]
    fn a_table_file_beside_its_table_fails_startup_naming_both() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("server.toml");
        for (body, both) in [
            (
                "[rest.auth]\nbasic_users_file = \"users.toml\"\n[rest.auth.basic_users]\nops = \"x\"\n",
                ["basic_users_file", "[rest.auth.basic_users]"],
            ),
            (
                "[telemetry_offer]\nmetrics_endpoint = \"https://c.example/v1/metrics\"\n\
                 headers_file = \"headers.toml\"\n[telemetry_offer.headers]\na = \"x\"\n",
                ["headers_file", "[telemetry_offer.headers]"],
            ),
        ] {
            std::fs::write(&path, format!("{TLS}{body}")).expect("write");
            let err = ServerConfig::load(&path).expect_err("both");
            for named in both {
                assert!(err.contains(named), "{err}");
            }
        }
        // The file key from the environment, the table in the file: the same document.
        std::fs::write(
            &path,
            format!("{TLS}[rest.auth.basic_users]\nops = \"x\"\n"),
        )
        .expect("write");
        let err = ServerConfig::load_layered(
            Some(&path),
            variables(&[("FLEET_SERVER__REST__AUTH__BASIC_USERS_FILE", "users.toml")]),
        )
        .expect_err("both");
        assert!(
            err.contains("basic_users_file") && err.contains("[rest.auth.basic_users]"),
            "{err}"
        );
    }

    /// `basic_users_file` holds the `basic_users` table, and the users in it are admitted;
    /// `headers_file` holds the `headers` table.
    /// Verifies: SRV-configuration-toml-and-environment
    #[test]
    fn a_basic_users_file_with_valid_hashes_admits_its_users() {
        let dir = tempfile::tempdir().expect("tempdir");
        let users = dir.path().join("users.toml");
        std::fs::write(
            &users,
            format!(
                "fleet = {:?}\n",
                crate::operator_plane::credentials::hash_basic("secret").expect("hash")
            ),
        )
        .expect("write");
        let headers = dir.path().join("headers.toml");
        std::fs::write(&headers, "Authorization = \"Bearer t\"\n").expect("write");
        let mut pairs = TLS_VARIABLES.to_vec();
        let users_path = users.display().to_string();
        let headers_path = headers.display().to_string();
        pairs.extend([
            ("FLEET_SERVER__REST__LISTEN", "0.0.0.0:4321"),
            (
                "FLEET_SERVER__REST__AUTH__BASIC_USERS_FILE",
                users_path.as_str(),
            ),
            (
                "FLEET_SERVER__TELEMETRY_OFFER__METRICS_ENDPOINT",
                "https://c.example/v1/metrics",
            ),
            (
                "FLEET_SERVER__TELEMETRY_OFFER__HEADERS_FILE",
                headers_path.as_str(),
            ),
        ]);
        let config = ServerConfig::load_layered(None, variables(&pairs))
            .expect("loads")
            .config;
        let auth = config.rest.auth.expect("[rest.auth]");
        // base64("fleet:secret")
        assert!(auth
            .credentials()
            .expect("credentials")
            .verify("Basic ZmxlZXQ6c2VjcmV0"));
        assert_eq!(
            config.telemetry_offer.expect("[telemetry_offer]").headers["Authorization"],
            "Bearer t"
        );

        std::fs::write(&users, "fleet = \"plain-password\"\n").expect("write");
        let err = ServerConfig::load_layered(None, variables(&pairs)).expect_err("not a hash");
        assert!(
            err.contains("[rest.auth.basic_users] user \"fleet\""),
            "{err}"
        );
        assert!(!err.contains("plain-"), "never echoes the value: {err}");
        std::fs::write(&users, "fleet = plain-password\n").expect("write");
        let err = ServerConfig::load_layered(None, variables(&pairs)).expect_err("not TOML");
        assert!(err.contains("basic_users_file"), "{err}");
        assert!(!err.contains("plain-"), "never quotes the file: {err}");
    }

    /// The startup log names every key the environment set, and none of their values.
    /// Verifies: SRV-configuration-toml-and-environment
    #[test]
    fn the_startup_log_names_the_keys_the_environment_set_and_no_value() {
        let mut pairs = TLS_VARIABLES.to_vec();
        pairs.push(("FLEET_SERVER__DATA_DIR", "/var/lib/secret-place"));
        let layered = ServerConfig::load_layered(None, variables(&pairs)).expect("loads");
        let notice = layered.environment_notice().expect("a notice");
        for key in [
            "tls.cert_file",
            "tls.key_file",
            "tls.client_ca_file",
            "data_dir",
        ] {
            assert!(notice.contains(key), "{notice}");
        }
        for (_, value) in pairs {
            assert!(!notice.contains(value), "{notice}");
        }
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("server.toml");
        std::fs::write(&path, TLS).expect("write");
        assert_eq!(
            ServerConfig::load_layered(Some(&path), Vec::new())
                .expect("loads")
                .environment_notice(),
            None
        );
    }

    /// With S3 an artifact past what one copy in the bucket moves (5 GiB) could never be placed:
    /// `max_package_size_bytes` past it fails startup naming the key; at it, it starts.
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn max_package_size_bytes_past_one_copy_in_the_bucket_is_refused() {
        let load = |max: u64| {
            let dir = tempfile::tempdir().expect("tempdir");
            let path = dir.path().join("server.toml");
            std::fs::write(
                &path,
                format!(
                    "max_package_size_bytes = {max}\n{TLS}[blobs]\nstore = \"s3\"\n[blobs.s3]\n\
                     bucket = \"fleet\"\nregion = \"eu-1\"\nendpoint = \"https://s3.example\"\n"
                ),
            )
            .expect("write");
            ServerConfig::load(&path)
        };
        // 5 GiB, as S3 bounds one copy.
        assert!(load(5_368_709_120).is_ok());
        let refused = load(5_368_709_121).map(|_| ()).expect_err("past one copy");
        assert!(refused.contains("max_package_size_bytes"), "{refused}");
        assert!(refused.contains("5 GiB"), "{refused}");
    }
    /// `[blobs]`: the filesystem by default; `"s3"` with its bucket; any other store, a bucket
    /// beside the filesystem, a plaintext endpoint off the loopback, and half a key pair each fail
    /// startup naming the key — with no store to reach (SRV-state-stores-contract-pair §14, §17 and §18).
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn the_blob_store_is_chosen_and_checked_naming_the_key() {
        let load = |blobs: &str| {
            let dir = tempfile::tempdir().expect("tempdir");
            let path = dir.path().join("server.toml");
            std::fs::write(&path, format!("{TLS}{blobs}")).expect("write");
            ServerConfig::load(&path)
        };
        let bucket = "[blobs]\nstore = \"s3\"\n[blobs.s3]\nbucket = \"fleet\"\nregion = \"eu-1\"\n";

        let config = load("").expect("the default");
        assert_eq!(config.blobs.store, "fs");
        assert!(config.blobs.s3().is_none());
        let config = load(&format!(
            "{bucket}endpoint = \"https://s3.example\"\nprefix = \"fleet/\"\n"
        ))
        .expect("a bucket over TLS");
        let s3 = config.blobs.s3().expect("s3");
        assert_eq!(
            (s3.bucket.as_str(), s3.prefix.as_str()),
            ("fleet", "fleet/")
        );
        assert!(!s3.allows_http());
        for loopback in ["http://127.0.0.1:9100", "http://[::1]:9100"] {
            let config = load(&format!("{bucket}endpoint = \"{loopback}\"\n")).expect(loopback);
            assert!(config.blobs.s3().expect("s3").allows_http(), "{loopback}");
        }

        for (blobs, named) in [
            ("[blobs]\nstore = \"S3\"\n", "[blobs] store"),
            ("[blobs]\nstore = \"minio\"\n", "[blobs] store"),
            ("[blobs]\nstore = \"s3\"\n", "[blobs.s3]"),
            (
                "[blobs.s3]\nendpoint = \"https://s3.example\"\nbucket = \"b\"\nregion = \"r\"\n",
                "[blobs.s3] is set but [blobs] store",
            ),
            (
                &format!("{bucket}endpoint = \"http://s3.example:9000\"\n"),
                "[blobs.s3] endpoint",
            ),
            (
                &format!("{bucket}endpoint = \"http://localhost:9000\"\n"),
                "[blobs.s3] endpoint",
            ),
            (
                &format!("{bucket}endpoint = \"s3.example\"\n"),
                "[blobs.s3] endpoint",
            ),
            (
                &format!("{bucket}endpoint = \"https://s3.example\"\nprefix = \"fleet\"\n"),
                "[blobs.s3] prefix",
            ),
            (
                &format!("{bucket}endpoint = \"https://s3.example\"\nprefix = \"a//\"\n"),
                "[blobs.s3] prefix",
            ),
            (
                &format!("{bucket}endpoint = \"https://s3.example\"\nprefix = \"50%/\"\n"),
                "[blobs.s3] prefix",
            ),
            (
                &format!("{bucket}endpoint = \"https://s3.example\"\nprefix = \"a#b/\"\n"),
                "[blobs.s3] prefix",
            ),
            (
                &format!("{bucket}endpoint = \"https://s3.example\"\nprefix = \"flöte/\"\n"),
                "[blobs.s3] prefix",
            ),
            (
                &format!("{bucket}endpoint = \"https://s3.example\"\naccess_key_id = \"AK\"\n"),
                "[blobs.s3] access_key_id and secret_access_key_file",
            ),
            (
                &format!(
                    "{bucket}endpoint = \"https://s3.example\"\nsecret_access_key_file = \"s\"\n"
                ),
                "[blobs.s3] access_key_id and secret_access_key_file",
            ),
            (
                &format!("{bucket}endpoint = \"https://s3.example\"\nsecret_access_key = \"x\"\n"),
                "secret_access_key",
            ),
        ] {
            let err = load(blobs).expect_err(blobs);
            assert!(err.contains(named), "{blobs}: {err}");
        }
    }

    /// The store's keys come through the environment like every other key, the secret's file
    /// included, with no code of their own (SRV-state-stores-contract-pair §17, SRV-configuration-toml-and-environment).
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn the_blob_store_is_configured_from_the_environment_too() {
        let mut pairs = TLS_VARIABLES.to_vec();
        pairs.extend([
            ("FLEET_SERVER__BLOBS__STORE", "s3"),
            (
                "FLEET_SERVER__BLOBS__S3__ENDPOINT",
                "https://s3.example:9000",
            ),
            ("FLEET_SERVER__BLOBS__S3__BUCKET", "fleet"),
            ("FLEET_SERVER__BLOBS__S3__REGION", "eu-central-1"),
            ("FLEET_SERVER__BLOBS__S3__PREFIX", "server-1/"),
            ("FLEET_SERVER__BLOBS__S3__ACCESS_KEY_ID", "fleet-server"),
            (
                "FLEET_SERVER__BLOBS__S3__SECRET_ACCESS_KEY_FILE",
                "/run/secrets/s3-secret",
            ),
        ]);
        let config = ServerConfig::load_layered(None, variables(&pairs))
            .expect("loads")
            .config;
        let s3 = config.blobs.s3().expect("s3");
        assert_eq!(s3.endpoint, "https://s3.example:9000");
        assert_eq!(s3.prefix, "server-1/");
        assert_eq!(
            s3.secret_access_key_file.as_deref(),
            Some(Path::new("/run/secrets/s3-secret"))
        );
        pairs.push(("FLEET_SERVER__BLOBS__S3__ENDPOINT_URL", "https://x"));
        let err = ServerConfig::load_layered(None, variables(&pairs)).expect_err("unknown");
        assert!(
            err.contains("FLEET_SERVER__BLOBS__S3__ENDPOINT_URL"),
            "{err}"
        );
    }

    /// The rate of new Agent-plane connections defaults to 200 a second and the drain to 20
    /// seconds; a rate of zero and a drain past 300 seconds fail startup naming the key.
    /// Verifies: SEC-tls13-bounded-input-capped-waits, SRV-peer-is-host-or-certificate
    #[test]
    fn the_new_connection_rate_and_the_drain_are_bounded() {
        let load = |keys: &str| {
            let dir = tempfile::tempdir().expect("tempdir");
            let path = dir.path().join("server.toml");
            std::fs::write(&path, format!("{keys}{TLS}")).expect("write");
            ServerConfig::load(&path)
        };
        let config = load("").expect("the defaults");
        assert_eq!(
            (config.max_new_connections_per_sec, config.drain_secs),
            (200, 20)
        );
        let config = load("max_new_connections_per_sec = 50\ndrain_secs = 0\n").expect("set");
        assert_eq!(
            (config.max_new_connections_per_sec, config.drain_secs),
            (50, 0)
        );
        assert!(load("drain_secs = 300\n").is_ok());
        for (keys, named) in [
            (
                "max_new_connections_per_sec = 0\n",
                "max_new_connections_per_sec",
            ),
            ("drain_secs = 301\n", "drain_secs"),
        ] {
            let err = load(keys).expect_err(named);
            assert!(err.contains(named), "{named}: {err}");
        }
    }

    /// CA keys named by their labels on the token leave an instance free to share its database
    /// with others.
    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn keys_on_the_token_do_not_make_an_instance_alone() {
        let toml = "[blobs]\nstore = \"s3\"\n[blobs.s3]\nendpoint = \"https://s3.example\"\n\
                    bucket = \"fleet\"\nregion = \"eu\"\n\
                    [pkcs11]\nmodule = \"m.so\"\ntoken_label = \"fleet\"\npin_file = \"pin\"\n\
                    [client_ca]\ncert_file = \"ca.pem\"\nkey_label = \"client-ca\"\n\
                    [enrolment]\nbootstrap_ca_file = \"b.pem\"\nbootstrap_ca_key_label = \"b\"\n";
        let config = toml::from_str::<ServerConfig>(&format!("{TLS}{toml}")).expect("parse");
        assert_eq!(
            crate::exclusive(&config),
            crate::stores::postgres::Exclusive::Shared
        );
    }

    /// `[client_ca]` names its key as exactly one of a file and a label; a label, there or in
    /// `[enrolment]` or `[audit]`, needs `[pkcs11]`; a key file alone starts without a token on
    /// either store.
    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn a_ca_key_is_a_file_or_a_label_and_a_label_needs_the_token() {
        let dir = tempfile::tempdir().expect("tempdir");
        for file in ["ca.pem", "ca-key.pem", "b.pem"] {
            std::fs::write(dir.path().join(file), "x").expect("write");
        }
        let at = |file: &str| dir.path().join(file);
        let load = |keys: String| {
            let path = dir.path().join("server.toml");
            std::fs::write(&path, format!("{TLS}{keys}")).expect("write");
            ServerConfig::load(&path)
        };
        let client_ca = |key: &str| format!("[client_ca]\ncert_file = {:?}\n{key}", at("ca.pem"));
        let key_file = format!("key_file = {:?}\n", at("ca-key.pem"));
        let pkcs11 = "[pkcs11]\nmodule = \"m.so\"\ntoken_label = \"fleet\"\npin_file = \"pin\"\n";
        for postgres in [
            "",
            "[database]\nstore = \"postgres\"\n[database.postgres]\nhost = \"127.0.0.1\"\n\
             dbname = \"fleet\"\nuser = \"fleet\"\npassword_file = \"pw\"\ntls = false\n",
        ] {
            assert!(
                load(format!("{postgres}{}", client_ca(&key_file))).is_ok(),
                "a key file alone starts without a token"
            );
        }
        let both =
            load(client_ca(&format!("{key_file}key_label = \"client-ca\"\n"))).expect_err("both");
        assert!(
            both.contains("key_file") && both.contains("key_label"),
            "{both}"
        );
        let neither = load(client_ca("")).expect_err("neither");
        assert!(
            neither.contains("key_file") && neither.contains("key_label"),
            "{neither}"
        );
        let no_token = load(client_ca("key_label = \"client-ca\"\n")).expect_err("no token");
        assert!(
            no_token.contains("[client_ca] key_label") && no_token.contains("[pkcs11]"),
            "{no_token}"
        );
        assert!(load(format!(
            "{pkcs11}{}",
            client_ca("key_label = \"client-ca\"\n")
        ))
        .is_ok());
        let audit = load("[audit]\nkey_label = \"audit\"\n".to_string()).expect_err("audit");
        assert!(
            audit.contains("[audit] key_label") && audit.contains("[pkcs11]"),
            "{audit}"
        );
        let enrolment = format!(
            "{}[enrolment]\nbootstrap_ca_file = {:?}\nbootstrap_ca_key_label = \"b\"\n",
            client_ca(&key_file),
            at("b.pem")
        );
        let err = load(enrolment.clone()).expect_err("a bootstrap label without the token");
        assert!(err.contains("[enrolment] bootstrap_ca_key_label"), "{err}");
        assert!(load(format!("{pkcs11}{enrolment}")).is_ok());
        let err = load(format!(
            "{pkcs11}{enrolment}bootstrap_ca_key_file = {:?}\n",
            at("ca-key.pem")
        ))
        .expect_err("both bootstrap keys");
        assert!(
            err.contains("bootstrap_ca_key_file") && err.contains("bootstrap_ca_key_label"),
            "{err}"
        );
    }

    /// An instance must be alone on its database while it keeps its blobs as files or a CA key in a
    /// file, and names the key; with the blobs in S3 and no CA key on the Server it shares it.
    /// Verifies: SRV-peer-is-host-or-certificate
    #[test]
    fn an_instance_with_files_of_its_own_must_be_alone() {
        let s3 = "[blobs]\nstore = \"s3\"\n[blobs.s3]\nendpoint = \"https://s3.example\"\n\
                  bucket = \"fleet\"\nregion = \"eu\"\n";
        let client_ca = "[client_ca]\ncert_file = \"ca.pem\"\nkey_file = \"ca-key.pem\"\n";
        let bootstrap = |key: bool| {
            format!(
                "[enrolment]\nbootstrap_ca_file = \"b.pem\"\n{}",
                if key {
                    "bootstrap_ca_key_file = \"b-key.pem\"\n"
                } else {
                    ""
                }
            )
        };
        let exclusive = |toml: &str| {
            crate::exclusive(&toml::from_str::<ServerConfig>(&format!("{TLS}{toml}")).expect(toml))
        };
        use crate::stores::postgres::Exclusive;
        assert_eq!(
            exclusive(""),
            Exclusive::Alone("[blobs] store = \"fs\"".to_string())
        );
        assert_eq!(exclusive(s3), Exclusive::Shared);
        assert_eq!(
            exclusive(&format!("{s3}{}", bootstrap(false))),
            Exclusive::Shared
        );
        assert_eq!(
            exclusive(&format!("{s3}{client_ca}")),
            Exclusive::Alone("[client_ca] key_file".to_string())
        );
        assert_eq!(
            exclusive(&format!("{s3}{}", bootstrap(true))),
            Exclusive::Alone("[enrolment] bootstrap_ca_key_file".to_string())
        );
    }

    /// A configuration an instance of one plane may run: PostgreSQL, the blobs in S3, and no CA
    /// key in a file (SRV-peer-is-host-or-certificate §23).
    const SHARED: &str = "[database]\nstore = \"postgres\"\n[database.postgres]\n\
                          host = \"127.0.0.1\"\ndbname = \"fleet\"\nuser = \"fleet\"\n\
                          password_file = \"pw\"\ntls = false\n\
                          [blobs]\nstore = \"s3\"\n[blobs.s3]\nendpoint = \"https://s3.example\"\n\
                          bucket = \"fleet\"\nregion = \"eu\"\n";

    /// `planes` as a line of `server.toml`, or nothing for `None`.
    fn planes_line(planes: Option<&str>) -> String {
        planes.map_or_else(String::new, |planes| format!("planes = {planes}\n"))
    }

    /// Without `planes` an instance opens both planes; `planes` opens the ones it names, and an
    /// empty array, a name that is no plane or a name given twice fails startup, naming the key.
    /// Verifies: SRV-peer-is-host-or-certificate
    #[test]
    fn planes_opens_both_by_default_and_refuses_an_empty_unknown_or_repeated_name() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("server.toml");
        let load = |planes: Option<&str>| {
            std::fs::write(&path, format!("{}{TLS}{SHARED}", planes_line(planes))).expect("write");
            ServerConfig::load(&path)
        };
        assert_eq!(load(None).expect("both").planes(), OpenPlanes::BOTH);
        assert_eq!(
            ServerConfig::load_layered(None, variables(&TLS_VARIABLES))
                .expect("the defaults")
                .config
                .planes(),
            OpenPlanes::BOTH
        );
        for (planes, agent, operator) in [
            ("[\"agent\"]", true, false),
            ("[\"operator\"]", false, true),
            ("[\"operator\", \"agent\"]", true, true),
        ] {
            assert_eq!(
                load(Some(planes)).expect(planes).planes(),
                OpenPlanes { agent, operator },
                "{planes}"
            );
        }
        for planes in [
            "[]",
            "[\"agents\"]",
            "[\"agent\", \"agent\"]",
            "[\"agent\", \"operator\", \"operator\"]",
        ] {
            let err = load(Some(planes)).expect_err(planes);
            assert!(err.contains("planes"), "{planes}: {err}");
        }
    }

    /// `FLEET_SERVER__PLANES` sets `planes` as every variable sets its key, and is refused as the
    /// file's key is.
    /// Verifies: SRV-peer-is-host-or-certificate, SRV-configuration-toml-and-environment
    #[test]
    fn planes_from_the_environment_opens_what_the_file_would() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("server.toml");
        std::fs::write(&path, format!("{TLS}{SHARED}")).expect("write");
        let from_environment = ServerConfig::load_layered(
            Some(&path),
            variables(&[("FLEET_SERVER__PLANES", "[\"agent\"]")]),
        )
        .expect("the Agent plane alone");
        std::fs::write(&path, format!("planes = [\"agent\"]\n{TLS}{SHARED}")).expect("write");
        let from_file = ServerConfig::load(&path).expect("the Agent plane alone");
        assert_eq!(from_environment.config.planes(), from_file.planes());
        assert_eq!(
            from_environment.config.planes(),
            OpenPlanes {
                agent: true,
                operator: false
            }
        );
        std::fs::write(&path, format!("{TLS}{SHARED}")).expect("write");
        let err =
            ServerConfig::load_layered(Some(&path), variables(&[("FLEET_SERVER__PLANES", "[]")]))
                .expect_err("no plane");
        assert!(err.contains("planes"), "{err}");
    }

    /// An instance that must be alone opens both planes: on the filesystem store, and on
    /// PostgreSQL with its blobs as files or a CA key in a file, a `planes` without both fails
    /// startup, naming `planes` and the key that makes the instance alone.
    /// Verifies: SRV-peer-is-host-or-certificate
    #[test]
    fn an_instance_that_must_be_alone_refuses_planes_without_both() {
        let dir = tempfile::tempdir().expect("tempdir");
        let at = |name: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, "").expect("write");
            path.display().to_string()
        };
        let postgres = "[database]\nstore = \"postgres\"\n[database.postgres]\n\
                        host = \"127.0.0.1\"\ndbname = \"fleet\"\nuser = \"fleet\"\n\
                        password_file = \"pw\"\ntls = false\n";
        let s3 = "[blobs]\nstore = \"s3\"\n[blobs.s3]\nendpoint = \"https://s3.example\"\n\
                  bucket = \"fleet\"\nregion = \"eu\"\n";
        let pkcs11 = "[pkcs11]\nmodule = \"m.so\"\ntoken_label = \"fleet\"\npin_file = \"pin\"\n";
        let cases = [
            (String::new(), "[database] store = \"fs\""),
            (postgres.to_string(), "[blobs] store = \"fs\""),
            (
                format!(
                    "{postgres}{s3}[client_ca]\ncert_file = {:?}\nkey_file = {:?}\n",
                    at("ca.pem"),
                    at("ca-key.pem")
                ),
                "[client_ca] key_file",
            ),
            (
                format!(
                    "{postgres}{s3}{pkcs11}[client_ca]\ncert_file = {:?}\nkey_label = \"ca\"\n\
                     [enrolment]\nbootstrap_ca_file = \"b.pem\"\nbootstrap_ca_key_file = \"b-key.pem\"\n",
                    at("ca.pem")
                ),
                "[enrolment] bootstrap_ca_key_file",
            ),
        ];
        let path = dir.path().join("server.toml");
        for (sections, key) in &cases {
            std::fs::write(&path, format!("{TLS}{sections}")).expect("write");
            ServerConfig::load(&path).unwrap_or_else(|e| panic!("{key}: both planes start: {e}"));
            for planes in ["[\"agent\"]", "[\"operator\"]"] {
                std::fs::write(&path, format!("planes = {planes}\n{TLS}{sections}"))
                    .expect("write");
                let err = ServerConfig::load(&path).expect_err(key);
                assert!(
                    err.contains("planes") && err.contains(key),
                    "{key}, {planes}: {err}"
                );
            }
        }
    }

    /// An instance of one plane reads and checks the whole configuration as one of both planes
    /// does: it refuses each mistake with the same message, among them one without `[tls]`, one
    /// whose `[rest.tls]` key file cannot be read, and an Operator plane off the loopback without
    /// `[rest.auth]`; and it starts with the same valid configuration, its startup log naming the
    /// plane it opens and the plane it leaves closed.
    /// Verifies: SRV-peer-is-host-or-certificate, SEC-tls13-bounded-input-capped-waits
    #[test]
    fn an_instance_of_one_plane_refuses_what_one_of_both_refuses_with_the_same_message() {
        fleet_tls::install_ring_provider();
        let dir = tempfile::tempdir().expect("tempdir");
        let at = |name: &str, content: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, content).expect("write");
            path.display().to_string()
        };
        let certified = rcgen::generate_simple_self_signed(vec!["localhost".to_string()])
            .expect("a certificate");
        let tls = format!(
            "[tls]\ncert_file = {:?}\nkey_file = {:?}\nclient_ca_file = {:?}\n",
            at("cert.pem", &certified.cert.pem()),
            at("key.pem", &certified.signing_key.serialize_pem()),
            at("ca.pem", &certified.cert.pem()),
        );
        let rest_tls = format!(
            "[rest.tls]\ncert_file = {:?}\nkey_file = {:?}\n",
            dir.path().join("cert.pem").display().to_string(),
            dir.path().join("absent-key.pem").display().to_string(),
        );
        let refused = [
            ("no [tls]", SHARED.to_string()),
            (
                "[rest.tls] key unreadable",
                format!("{tls}{SHARED}{rest_tls}"),
            ),
            (
                "an Operator plane off the loopback without [rest.auth]",
                format!("{tls}{SHARED}[rest]\nlisten = \"0.0.0.0:4321\"\n"),
            ),
            (
                "colliding planes",
                format!("listen = \"127.0.0.1:4321\"\n{tls}{SHARED}"),
            ),
            (
                "a drain past 300",
                format!("drain_secs = 301\n{tls}{SHARED}"),
            ),
            (
                "no connection",
                format!("max_connections = 0\n{tls}{SHARED}"),
            ),
            (
                "a client CA that does not exist",
                format!(
                    "{tls}{SHARED}[client_ca]\ncert_file = \"absent.pem\"\nkey_label = \"ca\"\n"
                ),
            ),
        ];
        let path = dir.path().join("server.toml");
        // What the Server refuses a configuration with: its load, then the TLS material it reads
        // before anything else, as `main` does.
        let start = |planes: Option<&str>, sections: &str| {
            std::fs::write(&path, format!("{}{sections}", planes_line(planes))).expect("write");
            let config = ServerConfig::load(&path)?;
            crate::listeners::tls::server_tls(
                config.tls.as_ref().ok_or("[tls] is required")?,
                config.rest.tls.as_ref(),
                config.enrolment.as_ref(),
                fleet_tls::ml_dsa::available(),
            )
            .map(|_| config)
        };
        for (case, sections) in &refused {
            let Err(both) = start(None, sections) else {
                panic!("{case}: an instance of both planes starts");
            };
            for planes in ["[\"agent\"]", "[\"operator\"]"] {
                let Err(one) = start(Some(planes), sections) else {
                    panic!("{case}: an instance of {planes} starts");
                };
                assert_eq!(one, both, "{case}, {planes}");
            }
        }
        let valid = format!("{tls}{SHARED}");
        assert_eq!(
            start(None, &valid).expect("both").planes().startup_line(),
            "opening the Agent plane and the Operator plane"
        );
        for (planes, line) in [
            (
                "[\"agent\"]",
                "opening the Agent plane; the Operator plane stays closed",
            ),
            (
                "[\"operator\"]",
                "opening the Operator plane; the Agent plane stays closed",
            ),
        ] {
            let config = start(Some(planes), &valid).expect(planes);
            assert_eq!(config.planes().startup_line(), line);
        }
    }

    /// `[database] pool_size` is 16 by default, from 2 to 256, PostgreSQL's alone, and reaches the
    /// connection settings the pool is opened with; one outside the range, or set beside the
    /// filesystem store, fails startup naming the key.
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn the_pool_size_is_checked_and_reaches_the_pool() {
        let load = |database: &str| {
            let dir = tempfile::tempdir().expect("tempdir");
            let path = dir.path().join("server.toml");
            std::fs::write(&path, format!("{TLS}{database}")).expect("write");
            ServerConfig::load(&path)
        };
        let with = |keys: &str| {
            format!(
                "[database]\nstore = \"postgres\"\n{keys}[database.postgres]\n\
                 host = \"db.example\"\ndbname = \"fleet\"\nuser = \"fleet\"\n\
                 password_file = \"/run/secrets/db\"\n"
            )
        };
        let size = |keys: &str| {
            let config = load(&with(keys)).expect("loads");
            (
                config.database.pool_size(),
                config.database.postgres().expect("postgres").pool_size,
            )
        };
        assert_eq!(size(""), (16, 16), "the default");
        assert_eq!(size("pool_size = 2\n"), (2, 2));
        assert_eq!(size("pool_size = 256\n"), (256, 256));
        for (database, named) in [
            (with("pool_size = 1\n"), "[database] pool_size"),
            (with("pool_size = 257\n"), "[database] pool_size"),
            (
                "[database]\npool_size = 16\n".to_string(),
                "[database] pool_size",
            ),
        ] {
            let e = load(&database).expect_err("refused");
            assert!(e.contains(named), "{database}: {e}");
        }
    }

    /// The lease keys and the presence interval belong to PostgreSQL: with the filesystem store
    /// each one set fails startup naming it; with PostgreSQL they default to 10, 30 and 30 seconds,
    /// and a lease shorter than three renewals, a renewal of zero, or a presence interval outside 10
    /// to 60 seconds fails naming the key.
    /// Verifies: SRV-peer-is-host-or-certificate, SRV-fleet-record-agents-hosts
    #[test]
    fn the_lease_keys_apply_to_postgresql_alone() {
        let load = |database: &str| {
            let dir = tempfile::tempdir().expect("tempdir");
            let path = dir.path().join("server.toml");
            std::fs::write(&path, format!("{TLS}{database}")).expect("write");
            ServerConfig::load(&path)
        };
        let postgres = "[database]\nstore = \"postgres\"\n{keys}[database.postgres]\n\
                        host = \"db.example\"\ndbname = \"fleet\"\nuser = \"fleet\"\n\
                        password_file = \"/run/secrets/db\"\n";
        let with = |keys: &str| postgres.replace("{keys}", keys);

        let config = load(&with("")).expect("the defaults");
        assert_eq!(
            config.database.lease(),
            LeaseTimes {
                renew: std::time::Duration::from_secs(10),
                lapse: std::time::Duration::from_secs(30),
            }
        );
        let config = load(&with("lease_renew_secs = 2\nlease_secs = 6\n")).expect("set");
        assert_eq!(config.database.lease().renew.as_secs(), 2);
        assert_eq!(config.database.lease().lapse.as_secs(), 6);
        let presence = |keys: &str| {
            load(&with(keys))
                .expect("set")
                .database
                .presence_interval()
                .map(|interval| interval.as_secs())
        };
        assert_eq!(presence(""), Some(30), "the default");
        assert_eq!(presence("presence_interval_secs = 10\n"), Some(10));
        assert_eq!(presence("presence_interval_secs = 60\n"), Some(60));
        assert_eq!(
            load("[database]\nstore = \"fs\"\n")
                .expect("files")
                .database
                .presence_interval(),
            None,
            "the filesystem keeps no presence"
        );

        for (database, named) in [
            (
                "[database]\nlease_secs = 30\n".to_string(),
                "[database] lease_secs",
            ),
            (
                "[database]\nlease_renew_secs = 10\n".to_string(),
                "[database] lease_renew_secs",
            ),
            (
                "[database]\npresence_interval_secs = 30\n".to_string(),
                "[database] presence_interval_secs",
            ),
            (
                with("presence_interval_secs = 9\n"),
                "presence_interval_secs",
            ),
            (
                with("presence_interval_secs = 61\n"),
                "presence_interval_secs",
            ),
            (with("lease_renew_secs = 0\n"), "lease_renew_secs"),
            (
                with("lease_renew_secs = 10\nlease_secs = 29\n"),
                "lease_secs",
            ),
            (with("lease_renew_secs = 3601\n"), "lease_renew_secs"),
            (
                with("lease_renew_secs = 10\nlease_secs = 3601\n"),
                "lease_secs",
            ),
        ] {
            let err = load(&database).expect_err(named);
            assert!(err.contains(named), "{named}: {err}");
        }
    }

    /// The `[audit]` keys apply to one store each: `max_file_bytes` and `keep_files` to the files,
    /// `retain_days` (default 365, at least 1) to PostgreSQL. A key set for the other store fails
    /// startup naming it (SRV-state-stores-contract-pair §12).
    /// Verifies: SRV-state-stores-contract-pair, SEC-append-only-audit-record
    #[test]
    fn each_audit_key_applies_to_its_own_store_alone() {
        let load = |text: &str| {
            let dir = tempfile::tempdir().expect("tempdir");
            let path = dir.path().join("server.toml");
            std::fs::write(&path, format!("{TLS}{text}")).expect("write");
            ServerConfig::load(&path)
        };
        let postgres = "[database]\nstore = \"postgres\"\n[database.postgres]\n\
                        host = \"db.example\"\ndbname = \"fleet\"\nuser = \"fleet\"\n\
                        password_file = \"/run/secrets/db\"\n";
        let files = "[database]\nstore = \"fs\"\n";
        let on = |store: &str, audit: &str| format!("{store}[audit]\n{audit}");

        assert_eq!(load(postgres).expect("defaults").audit.retain_days(), 365);
        assert_eq!(
            load(&on(postgres, "retain_days = 36500\n"))
                .expect("a century")
                .audit
                .retain_days(),
            36_500
        );
        assert_eq!(
            load(&on(postgres, "retain_days = 1\n"))
                .expect("set")
                .audit
                .retain_days(),
            1
        );
        let limits = load(&on(files, "max_file_bytes = 1000\nkeep_files = 3\n"))
            .expect("set")
            .audit
            .limits();
        assert_eq!((limits.max_file_bytes, limits.keep_files), (1000, 3));
        assert_eq!(
            load(files).expect("defaults").audit.limits(),
            crate::stores::audit_log::Limits::default()
        );

        for (text, named) in [
            (on(files, "retain_days = 30\n"), "retain_days"),
            (on("", "retain_days = 30\n"), "retain_days"),
            (on(postgres, "keep_files = 16\n"), "keep_files"),
            (
                on(postgres, "max_file_bytes = 67108864\n"),
                "max_file_bytes",
            ),
            (on(postgres, "retain_days = 0\n"), "retain_days"),
            (on(postgres, "retain_days = 36501\n"), "retain_days"),
            (on(files, "keep_files = 0\n"), "keep_files"),
            (on(files, "max_file_bytes = 0\n"), "max_file_bytes"),
        ] {
            let err = load(&text).expect_err(named);
            assert!(err.contains(&format!("[audit] {named}")), "{named}: {err}");
        }
    }

    /// `[audit.export]` is off unless named; it names an `https://` endpoint, or an `http://` one
    /// on a loopback IP literal, and a `ca_file`. Plaintext elsewhere, another scheme and any other
    /// key fail startup naming the section.
    /// Verifies: SEC-append-only-audit-record, SEC-tls13-bounded-input-capped-waits
    #[test]
    fn the_audit_export_is_off_unless_named_and_never_plaintext_off_the_loopback() {
        let load = |text: &str| {
            let dir = tempfile::tempdir().expect("tempdir");
            let path = dir.path().join("server.toml");
            std::fs::write(&path, format!("{TLS}{text}")).expect("write");
            ServerConfig::load(&path)
        };
        assert!(load("").expect("defaults").audit.export.is_none());
        assert!(load("[audit]\nkeep_files = 3\n")
            .expect("set")
            .audit
            .export
            .is_none());
        for endpoint in [
            "https://collector.example:4318/v1/logs",
            "http://127.0.0.1:4318/v1/logs",
            "http://[::1]:4318/v1/logs",
        ] {
            let config = load(&format!(
                "[audit.export]\nendpoint = \"{endpoint}\"\nca_file = \"/etc/root.pem\"\n"
            ))
            .expect(endpoint);
            let export = config.audit.export.expect("named");
            assert_eq!(export.endpoint, endpoint);
            assert_eq!(export.ca_file, Some(PathBuf::from("/etc/root.pem")));
        }
        for text in [
            "[audit.export]\nendpoint = \"http://collector.example:4318/v1/logs\"\n",
            "[audit.export]\nendpoint = \"http://localhost:4318/v1/logs\"\n",
            "[audit.export]\nendpoint = \"grpc://127.0.0.1:4317\"\n",
            "[audit.export]\nendpoint = \"https://c.example/v1/logs\"\nheaders_file = \"/x\"\n",
            "[audit.export]\nca_file = \"/etc/root.pem\"\n",
        ] {
            let err = load(text).expect_err(text);
            assert!(
                err.contains("[audit.export]")
                    || err.contains("headers_file")
                    || err.contains("endpoint"),
                "{text}: {err}"
            );
        }
    }

    /// With PostgreSQL and S3 the Server keeps nothing on its disk: it has no data directory, and a
    /// `data_dir` named in the file or in the environment fails startup naming the key. With either
    /// store on the disk, `data_dir` is `fleet-data` where it is not named
    /// (SRV-state-stores-contract-pair §1).
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn with_postgresql_and_s3_a_named_data_dir_fails_startup_naming_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("server.toml");
        let database = "[database]\nstore = \"postgres\"\n[database.postgres]\n\
                        host = \"db.example\"\ndbname = \"fleet\"\nuser = \"fleet\"\n\
                        password_file = \"/run/secrets/db\"\n";
        let bucket = "[blobs]\nstore = \"s3\"\n[blobs.s3]\nendpoint = \"https://s3.example\"\n\
                      bucket = \"fleet\"\nregion = \"eu-central-1\"\n";
        let load = |text: String, variables: Vec<(String, String)>| {
            std::fs::write(&path, format!("{text}{TLS}")).expect("write");
            ServerConfig::load_layered(Some(&path), variables).map(|layered| layered.config)
        };

        let stateless = load(format!("{database}{bucket}"), Vec::new()).expect("pg and s3");
        assert_eq!(stateless.data_dir(), None, "no data directory");
        for (text, variables) in [
            (
                format!("data_dir = \"/var/lib/opamp-fleet\"\n{database}{bucket}"),
                Vec::new(),
            ),
            (
                format!("{database}{bucket}"),
                vec![(
                    "FLEET_SERVER__DATA_DIR".to_string(),
                    "/var/lib/opamp-fleet".to_string(),
                )],
            ),
        ] {
            let err = load(text, variables).expect_err("data_dir is named");
            assert!(err.contains("data_dir is named"), "{err}");
        }

        for (text, store) in [
            (String::new(), "files"),
            (database.to_string(), "postgres and blobs as files"),
            (bucket.to_string(), "files and s3"),
        ] {
            let config = load(text, Vec::new()).expect(store);
            assert_eq!(config.data_dir(), Some(Path::new("fleet-data")), "{store}");
        }
    }

    /// A Server on files given a data directory it cannot create fails startup naming `data_dir`
    /// and the directory (OPS-releases-glibc-floor-installers §16). The
    /// image's case is the default `fleet-data` under `/`, which the account cannot write; the test
    /// names the directory under an unwritable one instead, as the working directory is the whole
    /// test process's.
    /// Verifies: OPS-releases-glibc-floor-installers
    #[cfg(unix)]
    #[test]
    fn a_data_dir_the_account_cannot_write_fails_startup_naming_it() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().join("root");
        std::fs::create_dir(&root).expect("mkdir");
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o555)).expect("chmod");
        let config = ServerConfig {
            data_dir: Some(root.join("fleet-data")),
            ..ServerConfig::default()
        };
        let err = crate::Records::open(&config, None)
            .err()
            .expect("the directory cannot be written");
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        assert!(err.starts_with("data_dir: "), "{err}");
        assert!(
            err.contains(&root.join("fleet-data").display().to_string()),
            "{err}"
        );
    }

    /// `[database]`: the filesystem by default; `"postgres"` with its database. Any other store, a
    /// database beside the filesystem, a missing `[database.postgres]` key, and `tls = false` with a
    /// host that is not a loopback IP literal each fail startup naming the key — with no database
    /// to reach (SRV-state-stores-contract-pair §1 and §24).
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn the_record_store_is_chosen_and_checked_naming_the_key() {
        let load = |database: &str| {
            let dir = tempfile::tempdir().expect("tempdir");
            let path = dir.path().join("server.toml");
            std::fs::write(&path, format!("{TLS}{database}")).expect("write");
            ServerConfig::load(&path)
        };
        let section = "[database]\nstore = \"postgres\"\n[database.postgres]\n";
        let full = format!(
            "{section}host = \"db.example\"\ndbname = \"fleet\"\nuser = \"fleet\"\n\
             password_file = \"/run/secrets/db\"\n"
        );

        let config = load("").expect("the default");
        assert_eq!(config.database.store, "fs");
        assert!(config.database.postgres().is_none());
        let config = load(&full).expect("a database over TLS");
        let postgres = config.database.postgres().expect("postgres");
        assert_eq!(
            (postgres.host.as_str(), postgres.port, postgres.tls),
            ("db.example", 5432, true)
        );
        assert!(postgres.ca_file.is_none());
        for loopback in ["127.0.0.1", "::1"] {
            let config = load(&format!(
                "{section}host = \"{loopback}\"\ndbname = \"f\"\nuser = \"f\"\n\
                 password_file = \"p\"\ntls = false\n"
            ))
            .expect(loopback);
            assert!(!config.database.postgres().expect("postgres").tls);
        }

        let without = |key: &str| {
            full.lines()
                .filter(|line| !line.starts_with(&format!("{key} =")))
                .collect::<Vec<_>>()
                .join("\n")
        };
        for (database, named) in [
            (
                "[database]\nstore = \"pg\"\n".to_string(),
                "[database] store",
            ),
            (
                "[database]\nstore = \"Postgres\"\n".to_string(),
                "[database] store",
            ),
            (
                "[database]\nstore = \"postgres\"\n".to_string(),
                "[database.postgres]",
            ),
            (
                "[database.postgres]\nhost = \"h\"\ndbname = \"d\"\nuser = \"u\"\n\
                 password_file = \"p\"\n"
                    .to_string(),
                "[database.postgres] is set but [database] store",
            ),
            (without("host"), "host"),
            (without("dbname"), "dbname"),
            (without("user"), "user"),
            (without("password_file"), "password_file"),
            (format!("{full}tls = false\n"), "tls = false"),
            (
                format!(
                    "{section}host = \"localhost\"\ndbname = \"f\"\nuser = \"f\"\n\
                         password_file = \"p\"\ntls = false\n"
                ),
                "host is \"localhost\"",
            ),
            (format!("{full}password = \"x\"\n"), "password"),
            (format!("{full}sslmode = \"disable\"\n"), "sslmode"),
            (
                format!(
                    "{section}host = \"\"\ndbname = \"f\"\nuser = \"f\"\npassword_file = \"p\"\n"
                ),
                "[database.postgres] host",
            ),
        ] {
            let err = load(&database).expect_err(&database);
            assert!(err.contains(named), "{database}: {err}");
        }
    }

    /// The database's keys come through the environment like every other key, the password's file
    /// included, with no code of their own (SRV-state-stores-contract-pair §24, SRV-configuration-toml-and-environment).
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn the_record_store_is_configured_from_the_environment_too() {
        let mut pairs = TLS_VARIABLES.to_vec();
        pairs.extend([
            ("FLEET_SERVER__DATABASE__STORE", "postgres"),
            ("FLEET_SERVER__DATABASE__POSTGRES__HOST", "127.0.0.1"),
            ("FLEET_SERVER__DATABASE__POSTGRES__PORT", "5433"),
            ("FLEET_SERVER__DATABASE__POSTGRES__DBNAME", "fleet"),
            ("FLEET_SERVER__DATABASE__POSTGRES__USER", "fleet"),
            (
                "FLEET_SERVER__DATABASE__POSTGRES__PASSWORD_FILE",
                "/run/secrets/db-password",
            ),
            ("FLEET_SERVER__DATABASE__POSTGRES__TLS", "false"),
        ]);
        let config = ServerConfig::load_layered(None, variables(&pairs))
            .expect("loads")
            .config;
        let postgres = config.database.postgres().expect("postgres");
        assert_eq!(postgres.host, "127.0.0.1");
        assert_eq!(postgres.port, 5433);
        assert!(!postgres.tls);
        assert_eq!(
            postgres.password_file,
            Path::new("/run/secrets/db-password")
        );
        pairs.push(("FLEET_SERVER__DATABASE__POSTGRES__PASSWORD", "x"));
        let err = ServerConfig::load_layered(None, variables(&pairs)).expect_err("unknown");
        assert!(
            err.contains("FLEET_SERVER__DATABASE__POSTGRES__PASSWORD"),
            "{err}"
        );
    }

    /// Loads `[tls]` with `tls_extra`, and `[client_ca]` with `client_ca_extra`, every named file
    /// present.
    fn load_ml_dsa(tls_extra: &str, client_ca_extra: &str) -> Result<ServerConfig, String> {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = write_ml_dsa(dir.path(), tls_extra, client_ca_extra);
        ServerConfig::load(&path)
    }

    /// The configuration `load_ml_dsa` loads, held to the start's checks with `ml_dsa_65` as the
    /// capability, as a build without ML-DSA-65 passes it (DEV-post-quantum-in-tls-pki §5).
    fn check_ml_dsa(tls_extra: &str, client_ca_extra: &str, ml_dsa_65: bool) -> Result<(), String> {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = write_ml_dsa(dir.path(), tls_extra, client_ca_extra);
        let text = std::fs::read_to_string(&path).expect("read");
        toml::from_str::<ServerConfig>(&text)
            .expect("parse")
            .check(ml_dsa_65)
    }

    /// The file `load_ml_dsa` loads, written to `dir` with the files it names.
    fn write_ml_dsa(
        dir: &std::path::Path,
        tls_extra: &str,
        client_ca_extra: &str,
    ) -> std::path::PathBuf {
        for file in ["ca.pem", "ca-key.pem", "ml.pem", "ml-key.pem"] {
            std::fs::write(dir.join(file), "x").expect("write");
        }
        let at = |file: &str| dir.join(file).display().to_string();
        let fill = |text: &str| {
            text.replace("ML", &at("ml.pem"))
                .replace("MK", &at("ml-key.pem"))
        };
        let toml = format!(
            "[tls]\ncert_file = \"c.pem\"\nkey_file = \"k.pem\"\nclient_ca_file = \"ca.pem\"\n{}\
             [client_ca]\ncert_file = {:?}\nkey_file = {:?}\n{}",
            fill(tls_extra),
            at("ca.pem"),
            at("ca-key.pem"),
            fill(client_ca_extra),
        );
        let path = dir.join("server.toml");
        std::fs::write(&path, toml).expect("write");
        path
    }

    /// A client certificate lives at most 90 days: `[client_ca] validity_days = 91` fails the
    /// start, naming the setting and the bound, and 90 starts.
    /// Verifies: SEC-client-certificate-life-bounded, Q-7
    #[test]
    fn a_client_certificate_life_above_90_days_fails_the_start() {
        let refused = load_ml_dsa("", "validity_days = 91\n").expect_err("91 days");
        assert!(
            refused.contains("[client_ca] validity_days") && refused.contains("above 90"),
            "{refused}"
        );
        let config = load_ml_dsa("", "validity_days = 90\n").expect("90 days");
        assert_eq!(config.client_ca.expect("[client_ca]").validity_days, 90);
    }

    /// The ML-DSA client CA takes the same `validity_days`, so a `[client_ca]` that names its
    /// ML-DSA pair holds the same bound.
    /// Verifies: SEC-client-certificate-life-bounded, Q-7
    #[test]
    fn the_ml_dsa_client_ca_holds_the_same_bound() {
        let pair = "cert_file_ml_dsa = \"ML\"\nkey_file_ml_dsa = \"MK\"\n";
        let refused =
            load_ml_dsa(pair, &format!("{pair}validity_days = 91\n")).expect_err("91 days");
        assert!(
            refused.contains("[client_ca] validity_days") && refused.contains("above 90"),
            "{refused}"
        );
        assert!(load_ml_dsa(pair, &format!("{pair}validity_days = 90\n")).is_ok());
    }

    /// Each ML-DSA pair is named both or neither, naming the keys.
    /// Verifies: SEC-agent-plane-ml-dsa-chains
    #[test]
    fn an_ml_dsa_pair_is_named_both_or_neither() {
        for (tls, client_ca, section) in [
            ("cert_file_ml_dsa = \"ML\"\n", "", "[tls]"),
            ("key_file_ml_dsa = \"MK\"\n", "", "[tls]"),
            ("", "cert_file_ml_dsa = \"ML\"\n", "[client_ca]"),
            ("", "key_file_ml_dsa = \"MK\"\n", "[client_ca]"),
        ] {
            let refused = load_ml_dsa(tls, client_ca).expect_err("one of a pair");
            assert!(
                refused.contains(section) && refused.contains("both or neither"),
                "{refused}"
            );
        }
        assert!(
            load_ml_dsa("", "").is_ok(),
            "without a pair it starts as before"
        );
    }

    /// Without ML-DSA-65, as a build without the `post-quantum` feature answers, any `[tls]` or
    /// `[client_ca]` `_ml_dsa` key fails the start with today's text naming the key and the
    /// feature, `[client_ca]` first; without a key it starts as before.
    /// Verifies: SEC-agent-plane-ml-dsa-chains, DEV-post-quantum-in-tls-pki
    #[test]
    fn without_ml_dsa_65_an_ml_dsa_key_fails_the_start() {
        let pair = "cert_file_ml_dsa = \"ML\"\nkey_file_ml_dsa = \"MK\"\n";
        let key_alone = "key_file_ml_dsa = \"MK\"\n";
        for (tls, client_ca, key) in [
            (pair, pair, "[client_ca] cert_file_ml_dsa"),
            (pair, "", "[tls] cert_file_ml_dsa"),
            ("", key_alone, "[client_ca] key_file_ml_dsa"),
            (key_alone, "", "[tls] key_file_ml_dsa"),
        ] {
            let refused = check_ml_dsa(tls, client_ca, false).expect_err("refused");
            assert_eq!(
                refused,
                format!(
                    "{key} is set, and this Server is built without the post-quantum feature, so \
                     it can neither serve nor sign ML-DSA-65 — run a release build, build with \
                     --features post-quantum, or remove the key"
                )
            );
        }
        assert_eq!(
            check_ml_dsa("", "", false),
            Ok(()),
            "without a key it starts as before"
        );
        assert_eq!(check_ml_dsa(pair, pair, true), Ok(()));
    }

    /// A Server that serves the ML-DSA chain signs ML-DSA requests too: `[tls] cert_file_ml_dsa`
    /// with a `[client_ca]` without its ML-DSA pair fails the start, naming the keys.
    /// Verifies: SEC-agent-plane-ml-dsa-chains
    #[test]
    fn serving_the_ml_dsa_chain_needs_the_ml_dsa_client_ca() {
        let pair = "cert_file_ml_dsa = \"ML\"\nkey_file_ml_dsa = \"MK\"\n";
        let refused = load_ml_dsa(pair, "").expect_err("refused");
        assert!(
            refused.contains("[tls] cert_file_ml_dsa") && refused.contains("[client_ca]"),
            "{refused}"
        );
        assert!(load_ml_dsa(pair, pair).is_ok());
        assert!(load_ml_dsa("", pair).is_ok());
    }
}
