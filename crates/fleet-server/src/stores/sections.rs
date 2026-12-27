//! The sections of the Server's configuration that `stores` reads
//! (SRV-configuration-toml-and-environment, SRV-groups-ranked-stores-behind-ports §1): PostgreSQL,
//! the S3 bucket and the audit export. [`crate::config`] composes them.

use std::path::PathBuf;

use serde::Deserialize;

/// The `[audit.export]` section
/// (SEC-audit-records-chained §15):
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
    pub(crate) fn check(&self) -> Result<(), String> {
        // Q-1: the record is never sent unencrypted beyond the loopback.
        let endpoint = &self.endpoint;
        match endpoint.split_once("://").map(|(scheme, _)| scheme) {
            Some("https") => Ok(()),
            Some("http")
                if hivevm_transport::loopback::is_loopback_literal(
                    hivevm_transport::loopback::host_of(endpoint),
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

/// The `[database.postgres]` section (SRV-state-stores-contract-pair §24): the one database that
/// keeps the records, and how the Server reaches it. Every setting of the connection is here and
/// nowhere else; the Server reads no `PG*` variable that would change one.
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

impl PostgresConfig {
    pub(crate) fn check(&self) -> Result<(), String> {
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
        if !self.tls && !hivevm_transport::loopback::is_loopback_literal(&self.host) {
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

/// The largest object one copy in the bucket moves, as S3 bounds `CopyObject`: what a staged upload
/// is placed under its name with, so no larger artifact can be stored.
pub(crate) const LARGEST_COPY: u64 = 5 * 1024 * 1024 * 1024;

/// The `[blobs.s3]` section (SRV-state-stores-contract-pair §16–§18): the one bucket that keeps the
/// artifacts, and how the Server reaches it. Every setting of the connection is here and nowhere
/// else; the Server reads no `AWS_*` variable that would change one.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct S3BlobsConfig {
    /// The store's URL, `https://`; `http://` only to 127.0.0.1 or ::1
    /// (SRV-state-stores-contract-pair §17).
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
        hivevm_transport::loopback::is_plaintext(&self.endpoint)
    }

    pub(crate) fn check(&self) -> Result<(), String> {
        // Q-1: a package is never sent unencrypted beyond the loopback, to the store neither.
        let endpoint = &self.endpoint;
        match endpoint.split_once("://").map(|(scheme, _)| scheme) {
            Some("https") => {}
            Some("http")
                if hivevm_transport::loopback::is_loopback_literal(
                    hivevm_transport::loopback::host_of(endpoint),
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

fn default_pool_size() -> usize {
    DEFAULT_POOL_SIZE
}

fn default_postgres_port() -> u16 {
    5432
}

fn default_postgres_tls() -> bool {
    true
}

/// The connections an instance's pool holds at most, by default
/// (SRV-state-stores-contract-pair §24).
pub const DEFAULT_POOL_SIZE: usize = 16;
