//! The sections of the Server's configuration that `trust` reads
//! (SRV-configuration-toml-and-environment, SRV-server-grouped-by-concern §3): the listeners'
//! certificates, enrolment, the client CA and the PKCS#11 token, and how a secret is read from its
//! file. [`crate::config`] composes them.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use serde::Deserialize;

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
    pub(crate) fn check(&self, ml_dsa_65: bool) -> Result<(), String> {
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

fn default_max_pending_per_bootstrap() -> usize {
    crate::trust::enrolment::DEFAULT_MAX_PENDING_PER_BOOTSTRAP
}

/// A month: short enough that a certificate stolen unnoticed is good for weeks, not a quarter;
/// long enough that a host offline for ten days still renews on its own, renewing at two thirds
/// of the life (SEC-admission-bootstrap-ca-optional §8; the ten days correct its fortnight, as
/// the Context of SEC-client-certificate-life-bounded says).
fn default_validity_days() -> u32 {
    30
}

/// The longest life of a client certificate, classical or ML-DSA-65: Q-7's 90 days, held by a
/// refusal at startup (SEC-client-certificate-life-bounded §1, §4). Not the bootstrap
/// certificate's cap, which has its own reason (OPS-operator-program-fleetctl §14).
pub const MAX_CLIENT_CERTIFICATE_DAYS: u32 = 90;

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
