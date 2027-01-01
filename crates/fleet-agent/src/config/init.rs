//! The configuration file the questionnaire writes and edits — `service install --interactive`
//! and `service config` (CLT-installed-service-and-layout).
//!
//! A release artifact is the bare binary (OPS-releases-glibc-floor-installers), so a fresh host has
//! nothing to copy from, and [`ClientConfig::load`](crate::config::ClientConfig::load) answers a
//! missing file with the development defaults — a service that installs, starts, dials `127.0.0.1`,
//! and manages nothing. This module is the way out of that state: it asks the handful of questions
//! a fresh host cannot answer for itself, offering what the file already holds as each default, and
//! writes the file or edits the keys it asked about. The bootstrap identity it asks for on a host
//! not yet enrolled — a PEM pair, or a `bootstrap.p12` and its password
//! (SEC-enrolment-bootstrap-or-token) — is handed back, not written:
//! [`enrol`](crate::service::enrol) carries the host to its first certificate with it.
//!
//! The split here is deliberate. [`ask`] is the only part that touches a terminal; [`render`] and
//! [`edit`] are pure functions from answers to TOML, and [`write_new`] is the one that refuses to
//! overwrite. The parts that decide what lands on disk are therefore testable without a tty — and
//! they are what [`run_with_endpoint`] reuses to serve a packaged install, which has an answer but
//! no terminal.

use std::io::IsTerminal;
use std::path::{Path, PathBuf};

use dialoguer::{Input, Password};

use crate::config::{ClientConfig, ProxyConfig};

/// The file name written inside the install root when the operator named no `--config` path
/// (CLT-installed-service-and-layout): one rule for systemd, launchd, and the SCM instead of an
/// `/etc` vs `/Library` vs `%ProgramData%` policy per platform.
pub const FILE_NAME: &str = "supervisor.toml";

/// The name the questionnaire copies the answered Server CA to, beside [`FILE_NAME`]
/// (SEC-enrolment-bootstrap-or-token), and the name the install looks for beside its program
/// (CLT-installed-service-and-layout).
pub const SERVER_CA_FILE: &str = "server-ca.pem";

/// The bootstrap certificate the install looks for beside its program
/// (CLT-installed-service-and-layout).
pub const BOOTSTRAP_CERT_FILE: &str = "bootstrap.pem";

/// The bootstrap certificate's private key the install looks for beside its program
/// (CLT-installed-service-and-layout).
pub const BOOTSTRAP_KEY_FILE: &str = "bootstrap-key.pem";

/// The package verification key, in hex, the install looks for beside its program
/// (CLT-installed-service-and-layout).
pub const VERIFICATION_KEY_FILE: &str = "package-signing-key.pub";

/// The ML-DSA-65 package verification key, in hex, the install looks for beside
/// [`VERIFICATION_KEY_FILE`] (SEC-post-quantum-hybrid §20).
pub const VERIFICATION_KEY_ML_DSA_FILE: &str = "package-signing-key-ml-dsa.pub";

/// The bootstrap certificate and its key in one password-protected file, which the install looks
/// for beside its program (SEC-enrolment-bootstrap-or-token §25).
pub const BOOTSTRAP_P12_FILE: &str = fleet_protocol::pkcs12::FILE_NAME;

/// The copy of `--proxy-password-file` an install writes beside the configuration, which
/// `[proxy] password_file` names (CLT-proxy-tunnel-in-fleet-transport §10).
pub const PROXY_PASSWORD_FILE: &str = "proxy-password";

/// The fleet's files that lie beside the program the install runs from, or in the directory
/// `--fleet-files` names (SEC-enrolment-bootstrap-or-token §25): the questionnaire's defaults, and
/// what a non-interactive install takes without a question.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Beside {
    /// `server-ca.pem`.
    pub ca_file: Option<PathBuf>,
    /// `bootstrap.pem` and `bootstrap-key.pem` only as a pair, or `bootstrap.p12` — never both.
    pub bootstrap: Option<BootstrapFiles>,
    /// The content of `package-signing-key.pub`, when it is a key.
    pub verification_key: Option<String>,
    /// The content of `package-signing-key-ml-dsa.pub` when it is a key beside the Ed25519 one,
    /// or why the install must not go on (SEC-post-quantum-hybrid §20).
    verification_key_ml_dsa: Option<Result<String, String>>,
    /// What was there and not taken, each said once by the install.
    pub warnings: Vec<String>,
}

impl Beside {
    /// What lies beside the running executable. Nothing when its directory cannot be told.
    #[must_use]
    pub fn the_program() -> Self {
        std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(Path::to_path_buf))
            .map(|dir| Self::in_dir(&dir, hivevm_pki::ml_dsa::available()))
            .unwrap_or_default()
    }

    /// What lies in the directory `--fleet-files` names, looked in instead of beside the program
    /// (SEC-enrolment-bootstrap-or-token §25).
    ///
    /// # Errors
    /// Returns an error naming the flag when `dir` is not a readable directory.
    pub fn in_named_dir(dir: &Path) -> Result<Self, String> {
        std::fs::read_dir(dir).map_err(|e| {
            format!(
                "--fleet-files {}: not a readable directory ({e})",
                dir.display()
            )
        })?;
        Ok(Self::in_dir(dir, hivevm_pki::ml_dsa::available()))
    }

    /// What lies in `dir` under the fleet's file names. `ml_dsa_65` is whether the build carries
    /// ML-DSA-65, as `hivevm_pki::ml_dsa::available` answers (SEC-post-quantum-hybrid §5).
    #[must_use]
    pub fn in_dir(dir: &Path, ml_dsa_65: bool) -> Self {
        let file = |name: &str| Some(dir.join(name)).filter(|path| path.is_file());
        let mut warnings = Vec::new();
        let pair = match (file(BOOTSTRAP_CERT_FILE), file(BOOTSTRAP_KEY_FILE)) {
            (Some(cert), Some(key)) => Some(BootstrapFiles::Pair { cert, key }),
            (Some(alone), None) | (None, Some(alone)) => {
                warnings.push(format!(
                    "{} lies there without the other half of the bootstrap pair \
                     ({BOOTSTRAP_CERT_FILE} and {BOOTSTRAP_KEY_FILE}); not used",
                    alone.display()
                ));
                None
            }
            (None, None) => None,
        };
        // Two identities would leave the install to guess which one is meant
        // (SEC-enrolment-bootstrap-or-token §25).
        let bootstrap = match (file(BOOTSTRAP_P12_FILE), pair) {
            (Some(p12), None)
                if file(BOOTSTRAP_CERT_FILE).is_none() && file(BOOTSTRAP_KEY_FILE).is_none() =>
            {
                Some(BootstrapFiles::Pkcs12(p12))
            }
            (Some(p12), _) => {
                warnings.push(format!(
                    "{} lies beside {BOOTSTRAP_CERT_FILE} or {BOOTSTRAP_KEY_FILE}; neither bootstrap \
                     identity is used — leave one",
                    p12.display()
                ));
                None
            }
            (None, pair) => pair,
        };
        // A key file's text, trimmed, a UTF-8 byte order mark dropped. Text that is not UTF-8 is
        // most likely UTF-16, which Windows PowerShell 5.1's `>` writes.
        let read_key = |path: &Path| -> Result<String, String> {
            let text = std::fs::read_to_string(path).map_err(|e| {
                if e.kind() == std::io::ErrorKind::InvalidData {
                    format!(
                        "{} is not UTF-8 text — UTF-16 text, as Windows PowerShell's `>` writes \
                         it, is not read; save it as ASCII",
                        path.display()
                    )
                } else {
                    format!("cannot read {}: {e}", path.display())
                }
            })?;
            Ok(text.trim_start_matches('\u{feff}').trim().to_string())
        };
        let verification_key = file(VERIFICATION_KEY_FILE).and_then(|path| match read_key(&path) {
            Ok(key) if key.len() == 64 && key.chars().all(|c| c.is_ascii_hexdigit()) => Some(key),
            Ok(_) => {
                warnings.push(format!(
                    "{} holds no hex Ed25519 public key; not used",
                    path.display()
                ));
                None
            }
            Err(why) => {
                warnings.push(format!("{why}; not used"));
                None
            }
        });
        // Never dropped with a warning: a host installed without it would take a package signed
        // with Ed25519 alone, which the fleet files said it must not (SEC-post-quantum-hybrid §20).
        let verification_key_ml_dsa = file(VERIFICATION_KEY_ML_DSA_FILE).map(|path| {
            // Nor taken by a build that cannot check the second signature: the host would be
            // installed on Ed25519 alone (SEC-post-quantum-hybrid §29).
            if !ml_dsa_65 {
                return Err(format!(
                    "{} lies there, and this Client is built without the post-quantum feature, \
                     so it cannot require both signatures — install a release build, build with \
                     --features post-quantum, or remove {VERIFICATION_KEY_ML_DSA_FILE}",
                    path.display()
                ));
            }
            if verification_key.is_none() {
                let ed25519 = dir.join(VERIFICATION_KEY_FILE);
                let state = if ed25519.is_file() {
                    "beside no usable"
                } else {
                    "without the"
                };
                return Err(format!(
                    "{} lies there {state} Ed25519 package verification key {} — the ML-DSA-65 \
                     key is required beside it, never in its place: put a hex Ed25519 public key \
                     into {VERIFICATION_KEY_FILE}, or remove {VERIFICATION_KEY_ML_DSA_FILE}",
                    path.display(),
                    ed25519.display()
                ));
            }
            let text = read_key(&path)?;
            fleet_protocol::package::ml_dsa_public_key(&text)
                .map(|_| text)
                .map_err(|e| {
                    format!(
                        "{} holds no ML-DSA-65 public key: {}",
                        path.display(),
                        crate::error::with_causes(&e)
                    )
                })
        });
        Beside {
            ca_file: file(SERVER_CA_FILE),
            bootstrap,
            verification_key,
            verification_key_ml_dsa,
            warnings,
        }
    }

    /// The hex ML-DSA-65 key of `package-signing-key-ml-dsa.pub`, `None` where there is none
    /// (SEC-post-quantum-hybrid §20).
    ///
    /// # Errors
    /// Returns an error naming the files when the key lies there without the Ed25519 key, or the
    /// file holds no key.
    pub fn verification_key_ml_dsa(&self) -> Result<Option<&str>, String> {
        self.verification_key_ml_dsa
            .as_ref()
            .map(|key| key.as_deref().map_err(Clone::clone))
            .transpose()
    }

    /// The bootstrap identity a non-interactive install enrols with
    /// (SEC-enrolment-bootstrap-or-token §29): the one beside the program, when `config` reaches
    /// its Server over TLS and its state directory holds no issued certificate. A `bootstrap.p12`
    /// is opened here, with `password` — what `--bootstrap-password-file` read — so a file that
    /// does not open stops the install before anything is written.
    ///
    /// # Errors
    /// Returns an error naming `--bootstrap-password-file` when a `bootstrap.p12` would be taken
    /// without it or does not open under it, and when it is given with no `bootstrap.p12` there.
    pub fn unasked_enrolment(
        &self,
        config: &ClientConfig,
        password: Option<&str>,
        roots: &[&Path],
    ) -> Result<Option<Bootstrap>, String> {
        let p12 = match &self.bootstrap {
            Some(BootstrapFiles::Pkcs12(file)) => Some(file),
            _ => None,
        };
        if password.is_some() && p12.is_none() {
            return Err(format!(
                "--bootstrap-password-file names the password of a {BOOTSTRAP_P12_FILE}, and \
                 there is none to open"
            ));
        }
        if !is_tls_endpoint(&config.endpoint) || config.is_enrolled() {
            return Ok(None);
        }
        match &self.bootstrap {
            None => Ok(None),
            Some(BootstrapFiles::Pair { cert, key }) => Ok(Some(Bootstrap::Pair {
                cert: cert.clone(),
                key: key.clone(),
            })),
            Some(BootstrapFiles::Pkcs12(file)) => {
                let Some(password) = password else {
                    return Err(format!(
                        "{} is a bootstrap identity under a password: name a file holding it \
                         with --bootstrap-password-file",
                        file.display()
                    ));
                };
                // Beside the program or in `--fleet-files`: the administrator's path.
                let bytes = read_pkcs12(file, &Offered::default(), (roots, &config.state_dir))?;
                let identity = fleet_protocol::identity::pkcs12::open(file, &bytes, password)
                    .map_err(|e| {
                        format!(
                            "{}: {} (--bootstrap-password-file)",
                            file.display(),
                            crate::error::with_causes(&e)
                        )
                    })?;
                Ok(Some(Bootstrap::Pkcs12 {
                    file: file.clone(),
                    identity,
                }))
            }
        }
    }

    /// Prints what lies beside the program and is not taken.
    fn report(&self) {
        for warning in &self.warnings {
            println!("warning: {warning}");
        }
    }
}

/// What the questionnaire writes into the file. Everything else in `supervisor.toml` has a default
/// that is right on a fresh host, and is written as a comment rather than as a value
/// (SEC-enrolment-bootstrap-or-token).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answers {
    /// The Server's OpAMP endpoint; its scheme selects the transport
    /// (SEC-tls13-transports-bounded).
    pub endpoint: String,
    /// The operator's name for this Client, reported as `service.instance.name`
    /// (CLT-client-measures) — which of the fleet's Clients this is. Not its `service.name`: that
    /// is the Agent *type*, the constant `supervisor` (CLT-installed-service-and-layout), the same
    /// on every host and nothing to ask about.
    pub name: String,
    /// The CA that signed the Server's certificate, for a `wss://` / `https://` endpoint
    /// (SEC-tls13-transports-bounded). The questionnaire always asks for it there; `None` for a
    /// loopback `ws://` / `http://` endpoint, or where no question was put — a packaged install.
    pub ca_file: Option<PathBuf>,
    /// The hex Ed25519 key packages are verified against (PKG-signed-packages-and-delivery); `None`
    /// takes no package until one is set.
    pub verification_key: Option<String>,
    /// `[packages] self_update` (CLT-self-update-one-lifecycle): whether the Server may replace
    /// this Client's own binary. The questionnaire does not ask — a new file says `true`, and the
    /// verification key decides whether that takes effect; only `--no-self-update` and the MSI's
    /// checkbox write `false`. A new file says which of the two it is; an edited file keeps what it
    /// says.
    pub self_update: bool,
    /// `[proxy]` (CLT-proxy-tunnel-in-fleet-transport §10); `None` writes none, and an edit
    /// removes the section.
    pub proxy: Option<ProxyAnswer>,
    /// `[enrolment]` (SEC-enrolment-bootstrap-or-token §31): the host enrols by a token; `None`
    /// writes none, and an edit removes the section.
    pub enrolment: Option<EnrolmentAnswer>,
}

/// `[enrolment]` as an install answers it (SEC-enrolment-bootstrap-or-token §31): the enrolment
/// listener, and where the copy of the token lies, in the state directory, readable by the Client's
/// account alone. The token itself is held apart, in [`Written::enrolment_token`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnrolmentAnswer {
    /// `endpoint`, the Server's enrolment listener.
    pub endpoint: String,
    /// `token_file`, the copy of the token in the state directory.
    pub token_file: PathBuf,
}

impl EnrolmentAnswer {
    /// The answer for the enrolment listener `endpoint`, with the copy of the token in
    /// `state_dir`, the state directory the service runs with.
    ///
    /// # Errors
    /// Returns the refusal of `endpoint`, naming `[enrolment] endpoint`.
    pub fn in_state_dir(endpoint: &str, state_dir: &Path) -> Result<Self, String> {
        let endpoint = endpoint.trim();
        crate::config::check_enrolment_endpoint(endpoint)?;
        Ok(EnrolmentAnswer {
            endpoint: endpoint.to_string(),
            token_file: std::path::absolute(state_dir)
                .map_err(|e| format!("cannot resolve {}: {e}", state_dir.display()))?
                .join(crate::config::ENROLMENT_TOKEN_FILE),
        })
    }
}

/// The enrolment token in the first line of the file at `path`, read once by a privileged step as
/// the administrator's file, through no link the service's account placed in `roots`, at most 256
/// bytes of it (SEC-enrolment-bootstrap-or-token §31, CLT-service-accounts-sysusers-network §11).
/// `named_by` says whose word the path is. `flag` names the option or the question that gave it.
/// The token never appears in an error.
///
/// # Errors
/// Returns an error naming `flag` and the file when it cannot be read or holds no token.
pub fn read_enrolment_token(
    path: &Path,
    flag: &str,
    (roots, state_dir): (&[&Path], Option<&Path>),
    named_by: hivevm_nofollow::Named,
) -> Result<crate::platform::locked::Locked<String>, String> {
    let bytes = hivevm_nofollow::read_privileged(
        path,
        roots,
        state_dir,
        named_by,
        crate::config::ENROLMENT_TOKEN_LIMIT,
    )
    .map_err(|e| format!("{flag}: {e}"))?;
    let token =
        crate::config::enrolment_token_in(path, &bytes).map_err(|e| format!("{flag}: {e}"))?;
    Ok(crate::platform::locked::Locked::from_zeroizing(
        crate::platform::locked::SecretKind::EnrolmentToken,
        token,
    ))
}

/// `[proxy]` as an install answers it: the proxy options of `service install`, or the
/// questionnaire's answers (CLT-proxy-tunnel-in-fleet-transport §10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyAnswer {
    /// `url`, `http://<host>:<port>`.
    pub url: String,
    /// `no_proxy`; empty writes none.
    pub no_proxy: Vec<String>,
    /// Basic's `username` and `password_file`. Given to `service install`, the file is the
    /// administrator's, and the file written names the copy beside it instead. The questionnaire
    /// asks for neither, and keeps what the file holds.
    pub basic: Option<(String, PathBuf)>,
}

impl ProxyAnswer {
    /// The section this answer writes, checked as a loaded one is; no file is read.
    ///
    /// # Errors
    /// Returns the refusal of the section, naming its key or entry.
    pub fn section(&self) -> Result<ProxyConfig, String> {
        ProxyConfig::given(
            &self.url,
            &self.no_proxy,
            self.basic
                .as_ref()
                .map(|(username, file)| (username.as_str(), file.as_path())),
        )
    }
}

/// A bootstrap identity found on this host, not yet opened (SEC-enrolment-bootstrap-or-token §25).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BootstrapFiles {
    /// `bootstrap.pem` and `bootstrap-key.pem`.
    Pair { cert: PathBuf, key: PathBuf },
    /// `bootstrap.p12`.
    Pkcs12(PathBuf),
}

/// The bootstrap identity (SEC-admission-bootstrap-ca-optional) the Client enrols with. Asked for
/// only while the Client is not enrolled, and never copied or written into the file: the
/// questionnaire's enrolment presents it once, to obtain the certificate the Server issues
/// (SEC-enrolment-bootstrap-or-token §27).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Bootstrap {
    /// The bootstrap certificate and its private key, PEM, where they lie on this host.
    Pair { cert: PathBuf, key: PathBuf },
    /// A `bootstrap.p12`, opened under its password: the identity is held in memory only.
    Pkcs12 {
        file: PathBuf,
        identity: fleet_protocol::identity::BootstrapIdentity,
    },
}

impl Bootstrap {
    /// The files it was read from, for what the install prints.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Bootstrap::Pair { cert, key } => format!("{} and {}", cert.display(), key.display()),
            Bootstrap::Pkcs12 { file, .. } => file.display().to_string(),
        }
    }
}

/// What the questionnaire left behind: what it answered, among it the file it wrote beside the
/// configuration ([`Written::ca_copy`]), which an install hands over to the service account with
/// the file, and the bootstrap identity to enrol with.
#[derive(Debug, Default)]
pub struct Written {
    /// The identity to enrol with; `None` on an enrolled Client, which was not asked.
    pub bootstrap: Option<Bootstrap>,
    /// What this run answered and wrote; `None` where it kept the file as it was.
    pub answered: Option<Answered>,
    /// The endpoint `--endpoint` named over a file this run kept: no answer, but an enrolment
    /// refuses a kept file that names another
    /// (CLT-service-accounts-sysusers-network §28).
    pub named_over_kept: Option<String>,
    /// The paths this run's questions offered from the file, which the enrolment reads through no
    /// link at their name where an answer kept one. A run that answered nothing kept the file,
    /// and the enrolment takes all of its `[tls]` paths as offered instead.
    pub offered: Offered,
    /// The `[proxy]` this run answered, where it answered: the enrolment connects through it
    /// rather than through what the file says by then. With Basic given to the install, the
    /// password is held, read from the administrator's file; a password file the file named is
    /// read by the enrolment through no link (CLT-proxy-tunnel-in-fleet-transport §10).
    pub proxy: Option<ProxyConfig>,
    /// The copy of the proxy's password file this run wrote beside the configuration.
    pub proxy_password_copy: Option<PathBuf>,
    /// The enrolment token this run answered, read once and held locked: the install writes it
    /// into the state directory, which `[enrolment] token_file` names, once that directory is
    /// cut off from other users, and the service enrols with it (SEC-enrolment-bootstrap-or-token
    /// §31).
    pub enrolment_token: Option<crate::platform::locked::Locked<String>>,
}

impl Written {
    /// The copy of the answered Server CA beside the configuration, the one file the run wrote
    /// there besides it; `None` where no CA was answered or nothing was.
    #[must_use]
    pub fn ca_copy(&self) -> Option<&Path> {
        let (copy, _) = self.answered.as_ref()?.ca.as_ref()?;
        Some(copy)
    }

    /// Every file the run wrote beside the configuration: the CA copy and the copy of the proxy's
    /// password file, each where it wrote one.
    #[must_use]
    pub fn copies(&self) -> Vec<&Path> {
        self.ca_copy()
            .into_iter()
            .chain(self.proxy_password_copy.as_deref())
            .collect()
    }
}

/// The endpoint and the trust a run answered, held in memory: a privileged enrolment connects
/// with these, never with what it would read back from the file the service's account owns
/// (CLT-service-accounts-sysusers-network §28).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answered {
    /// The endpoint answered.
    pub endpoint: String,
    /// The CA copy beside the configuration and the certificates written into it; `None` where
    /// no CA was answered, which leaves the built-in roots.
    pub ca: Option<(PathBuf, Vec<u8>)>,
}

/// The paths the questionnaire offers from `supervisor.toml`, a file the service's account may
/// write: `[tls] ca_file`, `cert_file` and `key_file`. An answer that keeps one is read through
/// no link at its name, wherever it lies; any other answer is the administrator's
/// (CLT-service-accounts-sysusers-network §11).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Offered(Vec<PathBuf>);

impl Offered {
    /// What the configuration `current` offers.
    #[must_use]
    pub fn of(current: &ClientConfig) -> Self {
        Self(
            current
                .tls
                .iter()
                .flat_map(|tls| [&tls.ca_file, &tls.cert_file, &tls.key_file])
                .chain(
                    current
                        .enrolment
                        .iter()
                        .map(|enrolment| &enrolment.token_file),
                )
                .flatten()
                .cloned()
                .collect(),
        )
    }

    /// Whose word `path` is: the file's where it is a path offered, the administrator's else.
    #[must_use]
    pub fn naming(&self, path: &Path) -> hivevm_nofollow::Named {
        if self.0.iter().any(|offered| offered == path) {
            hivevm_nofollow::Named::ByAccountFile
        } else {
            hivevm_nofollow::Named::ByAdministrator
        }
    }
}

/// Ask, write, and report — the whole of `--interactive` and `service config`
/// (CLT-installed-service-and-layout).
///
/// `current` is what the file at `path` holds, or the defaults where there is none yet, and offers
/// each question its default; where it holds nothing, what lies `beside` the program does
/// (SEC-enrolment-bootstrap-or-token §27). A new file is rendered whole; an existing one is edited
/// in place, the asked keys changed and everything else — comments, `[[supervisor]]` blocks, the
/// self-update consent — kept as written. `enrolled` says whether the state directory already
/// holds an issued certificate, in which case no bootstrap identity is asked for. `password` is
/// what `--bootstrap-password-file` read, which opens an answered `bootstrap.p12` instead of a
/// question (SEC-enrolment-bootstrap-or-token §27).
///
/// The answered CA is copied beside the file first, and the file names the copy
/// ([`copy_ca_beside`]). `account` is the roots and the state directory, which the service's
/// account owns: the answered CA is read through no link it placed there.
///
/// # Errors
/// Returns an error when stdin is not a terminal, when a prompt fails, or when a file cannot be
/// copied, created or replaced.
pub fn run(
    path: &Path,
    current: &ClientConfig,
    enrolled: bool,
    beside: &Beside,
    password: Option<&str>,
    account: (&[&Path], &Path),
) -> Result<Written, String> {
    if !std::io::stdin().is_terminal() {
        return Err(format!(
            "the questionnaire needs a terminal on stdin, and there is none. Write {} by hand \
             instead — a provisioning run must not block on a question nobody can answer.",
            path.display()
        ));
    }
    let existing = path.exists();
    if existing {
        println!(
            "Editing {} — Enter keeps the value shown (everything not asked stays as it is).",
            path.display()
        );
    } else {
        println!(
            "No configuration at {} — answering these writes it (everything else keeps its \
             default).",
            path.display()
        );
    }
    beside.report();
    beside.verification_key_ml_dsa()?;
    let (answers, bootstrap, enrolment_token) = ask(current, enrolled, beside, password, account)?;
    let ml_dsa = ml_dsa_taken(&answers, current, beside)?;
    let offered = Offered::of(current);
    let (answers, answered) = copy_ca_beside(answers, path, account.0, Some(account.1), &offered)?;
    report_copy(&answered);
    if existing {
        // The file may hold `[packages] archive_key`: the text read and the text written are wiped
        // when they are dropped; what `toml_edit` keeps while it edits is its own
        // (SEC-client-secrets-kept-close).
        let bytes = crate::config::file::read_held(path)?;
        let text = std::str::from_utf8(&bytes)
            .map_err(|_| format!("cannot read {}: not UTF-8 text", path.display()))?;
        let mut edited = zeroize::Zeroizing::new(edit(text, &answers)?);
        if let Some(key) = &ml_dsa {
            edited = zeroize::Zeroizing::new(with_ml_dsa_key(&edited, key)?);
        }
        replace(path, &edited)?;
    } else {
        let mut rendered = render(&answers);
        if let Some(key) = &ml_dsa {
            rendered = with_ml_dsa_key(&rendered, key)?;
        }
        write_new(path, &rendered)?;
    }
    println!("wrote {}", path.display());
    if let Some(gone) = forget_proxy_password(current, &answers, account.0)? {
        println!("deleted {}, which no proxy names any more", gone.display());
    }
    if let Some(gone) = forget_enrolment_token(current, &answers, account.1)? {
        println!(
            "deleted {}, which no enrolment names any more",
            gone.display()
        );
    }
    let proxy = answers
        .proxy
        .as_ref()
        .map(ProxyAnswer::section)
        .transpose()?;
    Ok(Written {
        bootstrap,
        answered: Some(answered),
        named_over_kept: None,
        offered,
        proxy,
        proxy_password_copy: None,
        enrolment_token,
    })
}

/// Reports the copy `answered` names, the file written beside the configuration.
fn report_copy(answered: &Answered) {
    if let Some((copy, _)) = &answered.ca {
        println!("copied {}", copy.display());
    }
}

/// Copy the answered CA into the directory of the configuration at `config`, under
/// [`SERVER_CA_FILE`], and return the answers naming the copy together with what was answered:
/// the endpoint, and the copy's path with the certificates written into it.
///
/// The configuration then depends on nothing outside its own directory for its trust: the copy
/// survives the removal of wherever the operator brought the CA from, and it lives where the file
/// and the state do — in the data root, which the install hands over and an uninstall keeps
/// (CLT-installed-service-and-layout, CLT-service-accounts-sysusers-network). It is written
/// owner-only to a temporary name and renamed into place, so
/// a later answer replaces a copy left by an earlier one, and an answer that already names the
/// copy — the default an edit offers — is read before anything is written there.
///
/// The answer may name a file the service's account chose: the default is what the file says,
/// and the copy it names lies in the account's directory. This runs as root or an Administrator
/// and the copy is handed to the account, so the copy holds the file's certificates and nothing
/// else, wherever a link at the name leads: a key or a password file yields no certificate and is
/// refused before anything is written, and a FIFO or a device is refused without being read. An
/// answer that keeps the path `offered` names is read through no link at its name at all.
///
/// # Errors
/// Returns an error naming the file that could not be read or written, or that holds no
/// certificate.
pub fn copy_ca_beside(
    answers: Answers,
    config: &Path,
    roots: &[&Path],
    state_dir: Option<&Path>,
    offered: &Offered,
) -> Result<(Answers, Answered), String> {
    let Some(ca) = &answers.ca_file else {
        let endpoint = answers.endpoint.clone();
        return Ok((answers, Answered { endpoint, ca: None }));
    };
    let dir = std::path::absolute(config)
        .map_err(|e| format!("cannot resolve {}: {e}", config.display()))?
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| format!("{} names no directory", config.display()))?;
    let held = crate::config::file::held_dir(&dir)?;
    let to = dir.join(SERVER_CA_FILE);
    let bytes = read_certificates(ca, roots, state_dir, offered.naming(ca))?;
    held.write(SERVER_CA_FILE, &bytes, 0o600)
        .map_err(|e| format!("cannot write {}: {e}", to.display()))?;
    let answered = Answered {
        endpoint: answers.endpoint.clone(),
        ca: Some((to.clone(), bytes)),
    };
    Ok((
        Answers {
            ca_file: Some(to),
            ..answers
        },
        answered,
    ))
}

/// The certificates of the CA file at `path`, encoded again as PEM: what the copy holds is these
/// and nothing else the file had beside them. A file without a certificate is refused, and the
/// refusal never repeats what the file holds.
///
/// The file is read as a privileged enrolment reads one, with `roots` and `state_dir` as the
/// account's: a regular file of at most [`crate::connection::tls::MAX_PEM_BYTES`], so a FIFO or a
/// device the service's account placed at the name never holds this step up, and through no link
/// the account placed in its directories, such as one at the copy an earlier answer left in the
/// data root (CLT-service-accounts-sysusers-network §11).
fn read_certificates(
    path: &Path,
    roots: &[&Path],
    state_dir: Option<&Path>,
    named_by: hivevm_nofollow::Named,
) -> Result<Vec<u8>, String> {
    let bytes = hivevm_nofollow::read_privileged(
        path,
        roots,
        state_dir,
        named_by,
        crate::connection::tls::MAX_PEM_BYTES,
    )
    .map_err(|e| e.to_string())?;
    let certificates = hivevm_tls::certificates(&bytes).map_err(|_| {
        format!(
            "{} is not a CA file: it holds no PEM certificate",
            path.display()
        )
    })?;
    Ok(certificates
        .iter()
        .flat_map(|der| {
            hivevm_pki::pkcs12::pem_block("CERTIFICATE", der)
                .as_bytes()
                .to_vec()
        })
        .collect())
}

/// Replace the configuration at `path` with `contents`, keeping who owns it.
///
/// Through a temporary name and a rename, so a Client starting meanwhile reads the old file or the
/// new one, never half of either. The new file is owner-only like the one it replaces
/// (CLT-installed-service-and-layout §25), and on Unix it is given back to the old file's owner:
/// the file of a service that runs as its own account belongs to that account
/// (CLT-service-accounts-sysusers-network §1), and the administrator
/// editing it must not take it away. The owner is set on the new file before the rename, never on
/// the path after it, in the held directory, so a link the account put at either name is replaced
/// and never written through (CLT-service-accounts-sysusers-network §11).
fn replace(path: &Path, contents: &str) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    // A link would be replaced by a plain file, and its owner is not the configuration's.
    if meta.file_type().is_symlink() {
        return Err(format!(
            "{} is a symbolic link — run the questionnaire with --config naming its target",
            path.display()
        ));
    }
    #[cfg(unix)]
    let owner = {
        use std::os::unix::fs::MetadataExt as _;
        Some((meta.uid(), meta.gid()))
    };
    #[cfg(not(unix))]
    let owner = None;
    crate::config::file::replace(path, contents.as_bytes(), 0o600, owner)
}

/// Edit the answers into an existing configuration's text, changing only the keys the
/// questionnaire asks about. Pure, so what lands on disk is testable without a tty.
///
/// `toml_edit` keeps everything else byte for byte — comments, ordering, the `[[supervisor]]`
/// blocks, the self-update consent. A CA is written only when one was answered: a loopback
/// endpoint asks for none, and an edit that switches to one leaves the CA the file names standing.
/// An answered verification key replaces the one in the file, and a removed one is removed. An
/// answered proxy sets `[proxy] url`, `no_proxy` and Basic as answered, the section's other lines
/// kept; no proxy removes the section (CLT-proxy-tunnel-in-fleet-transport §10).
///
/// # Errors
/// Returns an error if the text is not TOML, or names `[tls]`, `[packages]` or `[proxy]` as
/// something other than a table.
pub fn edit(text: &str, answers: &Answers) -> Result<String, String> {
    let mut doc: toml_edit::DocumentMut = text
        .parse()
        .map_err(|e| format!("cannot parse the configuration: {e}"))?;
    doc["endpoint"] = toml_edit::value(answers.endpoint.as_str());
    doc["name"] = toml_edit::value(answers.name.as_str());
    if let Some(ca) = &answers.ca_file {
        table(&mut doc, "tls")?.insert(
            "ca_file",
            toml_edit::value(ca.to_string_lossy().into_owned()),
        );
    }
    match &answers.verification_key {
        Some(key) => {
            table(&mut doc, "packages")?.insert("verification_key", toml_edit::value(key.as_str()));
        }
        None => {
            if let Some(packages) = doc
                .get_mut("packages")
                .and_then(toml_edit::Item::as_table_like_mut)
            {
                packages.remove("verification_key");
                // Alone it would fail the start; without the Ed25519 key nothing is installed
                // anyway (SEC-post-quantum-hybrid §20).
                packages.remove("verification_key_ml_dsa");
            }
        }
    }
    match &answers.proxy {
        Some(proxy) => {
            let section = table(&mut doc, "proxy")?;
            section.insert("url", toml_edit::value(proxy.url.as_str()));
            if proxy.no_proxy.is_empty() {
                section.remove("no_proxy");
            } else {
                section.insert(
                    "no_proxy",
                    toml_edit::value(proxy.no_proxy.iter().collect::<toml_edit::Array>()),
                );
            }
            match &proxy.basic {
                Some((username, file)) => {
                    section.insert("username", toml_edit::value(username.as_str()));
                    section.insert(
                        "password_file",
                        toml_edit::value(file.to_string_lossy().into_owned()),
                    );
                }
                None => {
                    section.remove("username");
                    section.remove("password_file");
                }
            }
        }
        None => {
            doc.remove("proxy");
        }
    }
    match &answers.enrolment {
        Some(enrolment) => {
            // A token and a bootstrap pair are two ways in, and the Client refuses both
            // (SEC-enrolment-bootstrap-or-token §31): the pair a hand-written file names goes.
            if let Some(tls) = doc
                .get_mut("tls")
                .and_then(toml_edit::Item::as_table_like_mut)
            {
                tls.remove("cert_file");
                tls.remove("key_file");
            }
            let section = table(&mut doc, "enrolment")?;
            section.insert(
                "token_file",
                toml_edit::value(enrolment.token_file.to_string_lossy().into_owned()),
            );
            section.insert("endpoint", toml_edit::value(enrolment.endpoint.as_str()));
        }
        None => {
            doc.remove("enrolment");
        }
    }
    Ok(doc.to_string())
}

/// The ML-DSA-65 key the questionnaire takes from the fleet files, unasked: only where the
/// answered Ed25519 key is the one beside it, and the file names no ML-DSA-65 key of its own,
/// which an edit keeps (SEC-post-quantum-hybrid §20). A key of 3 904 hex digits is no
/// question to put to an operator.
///
/// # Errors
/// Returns what [`Beside::verification_key_ml_dsa`] returns.
fn ml_dsa_taken(
    answers: &Answers,
    current: &ClientConfig,
    beside: &Beside,
) -> Result<Option<String>, String> {
    let Some(key) = beside.verification_key_ml_dsa()? else {
        return Ok(None);
    };
    let held = current
        .packages
        .as_ref()
        .is_some_and(|p| p.verification_key_ml_dsa.is_some());
    let same = match (&answers.verification_key, &beside.verification_key) {
        (Some(answered), Some(found)) => answered.eq_ignore_ascii_case(found),
        _ => false,
    };
    let why_not = if held {
        Some("the configuration names a verification_key_ml_dsa of its own, which is kept")
    } else if answers.verification_key.is_none() {
        Some("no package verification key was answered, so no package is taken at all")
    } else if !same {
        Some(
            "the package verification key answered is not the one in package-signing-key.pub; \
             add verification_key_ml_dsa by hand if this host is to require both signatures",
        )
    } else {
        None
    };
    if let Some(why) = why_not {
        println!("not taking {VERIFICATION_KEY_ML_DSA_FILE}: {why}");
        return Ok(None);
    }
    println!("took the ML-DSA-65 package verification key from {VERIFICATION_KEY_ML_DSA_FILE}");
    Ok(Some(key.to_string()))
}

/// `text` with `[packages] verification_key_ml_dsa` set to `key`, everything else kept as
/// written (SEC-post-quantum-hybrid §20).
///
/// # Errors
/// Returns an error if the text is not TOML, or names `[packages]` as something other than a
/// table.
fn with_ml_dsa_key(text: &str, key: &str) -> Result<String, String> {
    let mut doc: toml_edit::DocumentMut = text
        .parse()
        .map_err(|e| format!("cannot parse the configuration: {e}"))?;
    table(&mut doc, "packages")?.insert("verification_key_ml_dsa", toml_edit::value(key));
    Ok(doc.to_string())
}

/// The table `name` of `doc`, created at the end of the file when it is not there.
fn table<'a>(
    doc: &'a mut toml_edit::DocumentMut,
    name: &str,
) -> Result<&'a mut dyn toml_edit::TableLike, String> {
    doc.entry(name)
        .or_insert(toml_edit::table())
        .as_table_like_mut()
        .ok_or_else(|| format!("[{name}] in the configuration is not a table"))
}

/// Write the first configuration from an endpoint *given* rather than asked for — the whole of
/// `--endpoint` (SEC-enrolment-bootstrap-or-token §28).
///
/// This is the half of CLT-installed-service-and-layout a packaged install can reach. An MSI dialog
/// and a `%post` script both have an answer and no terminal, and [`run`] is deliberately an error
/// without one; the file they need is the same file, rendered by the same [`render`] and created by
/// the same [`write_new`], so the never-overwrite rule and the `0600` mode are not restated here.
///
/// The endpoint and the self-update consent are taken, and for a `wss://` / `https://` endpoint
/// the Server CA and the verification key that lie `beside` the program, the CA copied beside the
/// file as the questionnaire's answer would be (SEC-enrolment-bootstrap-or-token §28). The client
/// identity comes from an enrolment an operator approves, which the install runs with a bootstrap
/// pair beside the program (SEC-enrolment-bootstrap-or-token §29); a file written without one fails
/// the install's validation and stays on disk to be completed (CLT-installed-service-and-layout).
///
/// Returns the copy it wrote and what it answered; a file it kept answers nothing, and the
/// endpoint named over it is returned for the enrolment to hold the file to.
///
/// # Errors
/// Returns an error if the endpoint is not one the loader would accept, or if the file cannot be
/// created.
pub fn run_with_endpoint(
    path: &Path,
    endpoint: &str,
    self_update: bool,
    beside: &Beside,
) -> Result<Written, String> {
    let dir = path.parent().unwrap_or(Path::new("."));
    run_given(path, endpoint, self_update, None, None, beside, dir, &[])
}

/// [`run_with_endpoint`], with the proxy options of `service install` beside the endpoint
/// (CLT-proxy-tunnel-in-fleet-transport §10).
///
/// A new file holds `[proxy]` with `proxy`'s URL and no-proxy list. With Basic, the password
/// file's first line is read once, as the administrator's file, with `roots` as the service's
/// account's (CLT-service-accounts-sysusers-network §11). It is written owner-only into `data_root`
/// as [`PROXY_PASSWORD_FILE`], wherever the configuration lies, and `password_file` names the
/// copy. The copy is written once the file has rendered, and removed again where the file cannot
/// be created. The password is
/// handed back held, for the enrolment, and is never printed. A kept file is kept as it is, and
/// takes none of the proxy options.
///
/// With `enrolment`, a new file holds `[enrolment]`, naming the enrolment listener and the copy of
/// the token in the state directory, which the install writes later
/// (SEC-enrolment-bootstrap-or-token §31). A kept file takes neither.
///
/// # Errors
/// Returns an error if the endpoint or the proxy options are not ones the loader would accept,
/// if the password file cannot be read, or if a file cannot be created.
#[allow(clippy::too_many_arguments)] // the install's options, each of its own kind
pub fn run_given(
    path: &Path,
    endpoint: &str,
    self_update: bool,
    proxy: Option<&ProxyAnswer>,
    enrolment: Option<&EnrolmentAnswer>,
    beside: &Beside,
    data_root: &Path,
    roots: &[&Path],
) -> Result<Written, String> {
    beside.report();
    if keeping_existing(path) {
        warn_kept_without_ml_dsa(path, beside);
        if proxy.is_some() {
            println!(
                "warning: the proxy options are not written into the kept configuration; edit \
                 its [proxy] with `supervisor service config`, or by hand"
            );
        }
        if enrolment.is_some() {
            println!(
                "warning: the enrolment token is not written into the kept configuration, nor \
                 copied; enrol with `supervisor service config`, or edit its [enrolment] by hand"
            );
        }
        return Ok(Written {
            named_over_kept: Some(endpoint.trim().to_string()),
            ..Written::default()
        });
    }
    // Before the file is created, not after: an install that wrote an unusable file and then failed
    // to load it would leave the operator correcting a file they never typed.
    validate_endpoint(endpoint)?;
    let section = proxy
        .map(ProxyAnswer::section)
        .transpose()
        .map_err(|e| format!("the proxy options: {e}"))?;
    let password = proxy
        .and_then(|proxy| proxy.basic.as_ref())
        .map(|(_, file)| {
            crate::platform::storage::read_password_file(file, "--proxy-password-file", roots)
        })
        .transpose()?;
    // A new file is never written short of what the fleet files say
    // (SEC-post-quantum-hybrid §20).
    let ml_dsa = beside.verification_key_ml_dsa()?;
    let endpoint = endpoint.trim().to_string();
    // Trust and package keys belong to a Server reached over TLS; a loopback `ws://` has neither.
    let tls = is_tls_endpoint(&endpoint);
    let answers = Answers {
        name: ClientConfig::default().name,
        ca_file: beside.ca_file.clone().filter(|_| tls),
        verification_key: beside.verification_key.clone().filter(|_| tls),
        self_update,
        endpoint,
        proxy: proxy.cloned(),
        enrolment: enrolment.cloned(),
    };
    if let Some(key) = &answers.verification_key {
        println!("took the package verification key {key} from beside the program");
    }
    // Beside the Ed25519 key, which it was checked to stand beside (SEC-post-quantum-hybrid §20).
    let ml_dsa = ml_dsa.filter(|_| tls);
    if ml_dsa.is_some() {
        println!("took the ML-DSA-65 package verification key from beside the program");
    }
    // The CA beside the program is the administrator's, in none of the account's directories.
    let (mut answers, answered) = copy_ca_beside(answers, path, &[], None, &Offered::default())?;
    report_copy(&answered);
    let mut section = section;
    let copy = std::path::absolute(data_root)
        .map_err(|e| format!("cannot resolve {}: {e}", data_root.display()))?
        .join(PROXY_PASSWORD_FILE);
    if let (Some(_), Some(proxy), Some(section)) = (&password, &mut answers.proxy, &mut section) {
        if let Some((_, file)) = &mut proxy.basic {
            file.clone_from(&copy);
        }
        section.password_file = Some(copy.clone());
    }
    let mut rendered = render(&answers);
    if let Some(key) = ml_dsa {
        rendered = with_ml_dsa_key(&rendered, key)?;
    }
    // The copy before the file that names it, and gone again where the file cannot be created.
    let mut proxy_password_copy = None;
    if let (Some(password), Some(section)) = (password, &mut section) {
        let held = copy_proxy_password(&password, &copy)?;
        println!("copied the proxy's password file to {}", copy.display());
        section.take_password(password)?;
        proxy_password_copy = Some((held, copy));
    }
    if let Err(e) = write_new(path, &rendered) {
        if let Some((held, copy)) = &proxy_password_copy {
            if let Err(gone) = held.remove(PROXY_PASSWORD_FILE) {
                println!("warning: cannot remove {}: {gone}", copy.display());
            }
        }
        return Err(e);
    }
    let proxy_password_copy = proxy_password_copy.map(|(_, copy)| copy);
    println!("wrote {} for {}", path.display(), answers.endpoint);
    Ok(Written {
        bootstrap: None,
        answered: Some(answered),
        named_over_kept: None,
        offered: Offered::default(),
        proxy: section,
        proxy_password_copy,
        enrolment_token: None,
    })
}

/// Writes `password` and a line break to `copy`, [`PROXY_PASSWORD_FILE`] in the data root:
/// owner-only, through a temporary name and a rename in the held directory, never through a link
/// at the name, as the CA copy is written. The install hands it to the service's account with the
/// data root, and on Windows the data root is cut off from every other user first
/// (CLT-service-accounts-sysusers-network §1, §11). Returns the held data root.
///
/// # Errors
/// Returns an error naming the copy when it cannot be written.
fn copy_proxy_password(password: &str, copy: &Path) -> Result<hivevm_nofollow::HeldDir, String> {
    let dir = copy
        .parent()
        .ok_or_else(|| format!("{} names no directory", copy.display()))?;
    let held = crate::config::file::held_dir(dir)?;
    // Sized before it is filled, so no growth leaves an unwiped copy behind
    // (SEC-client-secrets-kept-close §2).
    let mut contents = zeroize::Zeroizing::new(String::with_capacity(password.len() + 1));
    contents.push_str(password);
    contents.push('\n');
    held.write(PROXY_PASSWORD_FILE, contents.as_bytes(), 0o600)
        .map_err(|e| format!("cannot write {}: {e}", copy.display()))?;
    Ok(held)
}

/// Deletes the copy of the proxy's password file an install wrote into one of `roots`, where the
/// configuration `current` names it and `answers` no longer do: an edit that removes `[proxy]`
/// leaves no password behind. The file is deleted through its held directory, never through a
/// link at its name. Returns the path deleted.
///
/// # Errors
/// Returns an error naming the copy when it cannot be deleted.
fn forget_proxy_password(
    current: &ClientConfig,
    answers: &Answers,
    roots: &[&Path],
) -> Result<Option<PathBuf>, String> {
    let Some(named) = current
        .proxy
        .as_ref()
        .and_then(|proxy| proxy.password_file.as_ref())
    else {
        return Ok(None);
    };
    let kept = answers
        .proxy
        .as_ref()
        .and_then(|proxy| proxy.basic.as_ref());
    if kept.is_some_and(|(_, file)| file == named) {
        return Ok(None);
    }
    let Some(root) = roots
        .iter()
        .find(|root| root.join(PROXY_PASSWORD_FILE) == *named)
    else {
        return Ok(None);
    };
    let held = crate::config::file::held_dir(root)?;
    match held.remove(PROXY_PASSWORD_FILE) {
        Ok(()) => Ok(Some(named.clone())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("cannot delete {}: {e}", named.display())),
    }
}

/// Deletes the copy of the enrolment token an install wrote into `state_dir`, where the
/// configuration `current` names it and `answers` no longer do: an edit that drops `[enrolment]`
/// leaves no token behind (SEC-enrolment-bootstrap-or-token §31). The file is deleted through its
/// held directory, never through a link at its name. Returns the path deleted.
///
/// # Errors
/// Returns an error naming the copy when it cannot be deleted.
fn forget_enrolment_token(
    current: &ClientConfig,
    answers: &Answers,
    state_dir: &Path,
) -> Result<Option<PathBuf>, String> {
    let Some(named) = current.enrolment_token_file() else {
        return Ok(None);
    };
    let copy = state_dir.join(crate::config::ENROLMENT_TOKEN_FILE);
    if named != copy
        || answers
            .enrolment
            .as_ref()
            .is_some_and(|enrolment| enrolment.token_file == copy)
    {
        return Ok(None);
    }
    let held = match hivevm_nofollow::HeldDir::open(state_dir) {
        Ok(held) => held,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot open {}: {e}", state_dir.display())),
    };
    match held.remove(crate::config::ENROLMENT_TOKEN_FILE) {
        Ok(()) => Ok(Some(copy)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("cannot delete {}: {e}", copy.display())),
    }
}

/// Says what a kept configuration does not take from `package-signing-key-ml-dsa.pub`: a kept
/// file is never failed on nor changed, so a host installed before moves only by an edit
/// (SEC-post-quantum-hybrid §20).
fn warn_kept_without_ml_dsa(path: &Path, beside: &Beside) {
    match beside.verification_key_ml_dsa() {
        Ok(None) => {}
        Err(why) => println!("warning: {why}; the kept configuration is not changed"),
        Ok(Some(_)) => {
            let names_it = crate::config::file::read_held(path)
                .ok()
                .and_then(|bytes| {
                    std::str::from_utf8(&bytes)
                        .ok()?
                        .parse::<toml::Table>()
                        .ok()
                })
                .is_some_and(|doc| {
                    doc.get("packages")
                        .and_then(|p| p.get("verification_key_ml_dsa"))
                        .is_some()
                });
            if !names_it {
                println!(
                    "warning: {VERIFICATION_KEY_ML_DSA_FILE} lies among the fleet's files, and the \
                     kept {} names no verification_key_ml_dsa: this host still takes packages \
                     signed with Ed25519 alone. Add the key to [packages] by hand and restart \
                     the service (docs/manual/client-config-reference.md, \"Moving a host to \
                     both signatures\")",
                    path.display()
                );
            }
        }
    }
}

/// Whether a configuration is already there — in which case an installer's answer keeps it.
///
/// CLT-installed-service-and-layout's rule is that a file somebody answered or edited is never
/// overwritten by a later install, and a packaged re-install is exactly the later install it had in
/// mind. A leftover `[auth]` in it is no reason to fail or to warn: the Client ignores the section.
fn keeping_existing(path: &Path) -> bool {
    if path.exists() {
        println!("keeping the configuration already at {}", path.display());
        return true;
    }
    false
}

/// Put the questions to the operator, each offering what `current` holds as its default. The only
/// function here that reads a terminal.
///
/// The bootstrap identity is asked for only when `enrolled` is `false`
/// (SEC-enrolment-bootstrap-or-token §27), and comes back beside the answers rather than in them:
/// it is enrolled with, not written.
///
/// # Errors
/// Returns an error if a prompt cannot be read, or an answered `bootstrap.p12` does not open under
/// the `password` given.
pub fn ask(
    current: &ClientConfig,
    enrolled: bool,
    beside: &Beside,
    password: Option<&str>,
    account: (&[&Path], &Path),
) -> Result<Asked, String> {
    let defaults = Defaults::of(current, beside);

    let endpoint: String = Input::new()
        .with_prompt("Server OpAMP endpoint")
        .default(defaults.endpoint)
        .validate_with(|input: &String| validate_endpoint(input))
        .interact_text()
        .map_err(prompt_failed)?;

    let name: String = Input::new()
        .with_prompt("This Agent's name (service.instance.name)")
        .default(defaults.name)
        .validate_with(|input: &String| {
            if input.trim().is_empty() {
                Err("the name cannot be empty".to_string())
            } else {
                Ok(())
            }
        })
        .interact_text()
        .map_err(prompt_failed)?;

    // The Server's CA, asked for wherever TLS applies: the Server always presents a certificate of
    // the fleet's own CA. A loopback `ws://` endpoint has no certificate to trust.
    let ca_file = if is_tls_endpoint(&endpoint) {
        Some(ask_path(
            "CA certificate of the Server — the CA that signed its certificate (PEM path)",
            defaults.ca_file,
        )?)
    } else {
        None
    };

    // The bootstrap identity (SEC-admission-bootstrap-ca-optional) a host not yet enrolled enrols
    // with: a PEM certificate and its key, or a PKCS#12 file and its password
    // (SEC-enrolment-bootstrap-or-token §27). There is no answer without one, and no question asks
    // for a credential (SEC-enrolment-bootstrap-or-token) — the password opens a file on this host
    // and is sent nowhere. An enrolled host renews what it was issued and is not asked.
    //
    // An enrolment token is the second way in (SEC-enrolment-bootstrap-or-token §31): chosen, the
    // token file and the enrolment listener are asked, and no bootstrap identity.
    let (bootstrap, enrolment, token) = if enrolled {
        println!("enrolled: this Client holds a certificate the Server issued");
        (None, None, None)
    } else if ask_by_token(current)? {
        let (enrolment, token) = ask_token(current, &defaults.offered, account)?;
        (None, Some(enrolment), Some(token))
    } else {
        let bootstrap = ask_bootstrap(
            (defaults.cert_file, defaults.key_file),
            &defaults.offered,
            password,
            account,
        )?;
        (Some(bootstrap), None, None)
    };

    // Without it nothing is installed, the Client's own updates included
    // (PKG-signed-packages-and-delivery); an empty answer is allowed and said so. A key the file
    // holds is the default, so Enter keeps it and a single `-` is how it is removed.
    let mut prompt = Input::<String>::new().allow_empty(true);
    prompt = match defaults.verification_key {
        Some(key) => prompt
            .with_prompt("Package verification key (hex Ed25519 public key; - removes it)")
            .default(key),
        None => prompt.with_prompt(
            "Package verification key (hex Ed25519 public key; empty takes no packages)",
        ),
    };
    let key_hex = prompt.interact_text().map_err(prompt_failed)?;
    let key_hex = key_hex.trim();
    let verification_key = (!key_hex.is_empty() && key_hex != "-").then(|| key_hex.to_string());
    if verification_key.is_none() {
        println!("no verification key: this Client installs no package until one is set");
    }

    Ok((
        Answers {
            endpoint: endpoint.trim().to_string(),
            name: name.trim().to_string(),
            ca_file,
            verification_key,
            // Not asked (CLT-self-update-one-lifecycle): the key above decides whether the consent
            // takes effect, and an edited file keeps the consent it states.
            self_update: current.self_update_package().is_some(),
            proxy: ask_proxy(current)?,
            enrolment,
        },
        bootstrap,
        token,
    ))
}

/// What [`ask`] hands back: the answers, the bootstrap identity to enrol with, and the enrolment
/// token to copy, each where it was asked.
pub type Asked = (
    Answers,
    Option<Bootstrap>,
    Option<crate::platform::locked::Locked<String>>,
);

/// The two ways in, as words the operator types: the bootstrap certificate, or an enrolment
/// token (SEC-enrolment-bootstrap-or-token §31).
const WAYS_IN: [&str; 2] = ["certificate", "token"];

/// Whether the operator chooses to enrol by an enrolment token rather than a bootstrap
/// certificate, offering what the file says: a token where it has `[enrolment]`.
fn ask_by_token(current: &ClientConfig) -> Result<bool, String> {
    let default = if current.enrolment.is_some() {
        WAYS_IN[1]
    } else {
        WAYS_IN[0]
    };
    let way: String = Input::new()
        .with_prompt("Enrol with a bootstrap certificate or an enrolment token (certificate/token)")
        .default(default.to_string())
        .validate_with(|input: &String| {
            if is_way_in(input).is_some() {
                Ok(())
            } else {
                Err("answer certificate or token".to_string())
            }
        })
        .interact_text()
        .map_err(prompt_failed)?;
    Ok(is_way_in(&way) == Some(true))
}

/// Whether an answer to [`ask_by_token`] names the token (`Some(true)`), the certificate
/// (`Some(false)`), or neither.
#[must_use]
pub fn is_way_in(answer: &str) -> Option<bool> {
    let answer = answer.trim();
    WAYS_IN
        .iter()
        .position(|way| way.eq_ignore_ascii_case(answer))
        .map(|at| at == 1)
}

/// The enrolment token's file, read at once and asked again until it holds a token, and the
/// enrolment listener, each offering what `[enrolment]` holds. The answer names the copy in the
/// state directory, `account.1`, which the install writes (SEC-enrolment-bootstrap-or-token §31).
fn ask_token(
    current: &ClientConfig,
    offered: &Offered,
    account: (&[&Path], &Path),
) -> Result<(EnrolmentAnswer, crate::platform::locked::Locked<String>), String> {
    let held = current.enrolment.as_ref();
    let mut file_default = held
        .and_then(|enrolment| enrolment.token_file.as_ref())
        .map(|file| file.to_string_lossy().into_owned());
    let token = loop {
        let file = ask_path(
            "File whose first line is the enrolment token (ofe1.…)",
            file_default.clone(),
        )?;
        match read_enrolment_token(
            &file,
            "the enrolment token file",
            (account.0, Some(account.1)),
            offered.naming(&file),
        ) {
            Ok(token) => break token,
            Err(why) => {
                println!("{why}");
                file_default = None;
            }
        }
    };
    let mut prompt = Input::<String>::new()
        .with_prompt("The Server's enrolment listener (wss://<host>:<port>/v1/opamp)")
        .validate_with(|input: &String| crate::config::check_enrolment_endpoint(input.trim()));
    if let Some(endpoint) = held.and_then(|enrolment| enrolment.endpoint.clone()) {
        prompt = prompt.default(endpoint);
    }
    let endpoint = prompt.interact_text().map_err(prompt_failed)?;
    Ok((EnrolmentAnswer::in_state_dir(&endpoint, account.1)?, token))
}

/// The proxy questions (CLT-proxy-tunnel-in-fleet-transport §10): its URL, and then the hosts
/// and networks reached directly, each offering what `current` holds. `-` removes either. Basic
/// is not asked: what the file holds of it is kept, and the URL is held to its loopback rule.
fn ask_proxy(current: &ClientConfig) -> Result<Option<ProxyAnswer>, String> {
    let defaults = ProxyDefaults::of(current);
    let basic = defaults.basic.clone();
    let check = |url: &str, no_proxy: &[String]| {
        ProxyConfig::given(
            url,
            no_proxy,
            basic
                .as_ref()
                .map(|(user, file)| (user.as_str(), file.as_path())),
        )
        .map(|_| ())
    };
    let mut prompt = Input::<String>::new()
        .allow_empty(true)
        .validate_with(|input: &String| match input.trim() {
            "" | "-" => Ok(()),
            url => check(url, &[]),
        });
    prompt = match defaults.url {
        Some(url) => prompt
            .with_prompt("HTTP proxy to the Server (http://<host>:<port>; - removes it)")
            .default(url),
        None => {
            prompt.with_prompt("HTTP proxy to the Server (http://<host>:<port>; empty for none)")
        }
    };
    let url = prompt.interact_text().map_err(prompt_failed)?;
    let url = url.trim();
    if url.is_empty() || url == "-" {
        println!("no proxy: this Client connects to its Server directly");
        return Ok(None);
    }
    let mut prompt = Input::<String>::new()
        .allow_empty(true)
        .validate_with(|input: &String| check(url, &no_proxy_list(input)));
    prompt = match defaults.no_proxy {
        Some(list) => prompt
            .with_prompt("Hosts and networks reached directly (comma-separated; - clears them)")
            .default(list),
        None => prompt
            .with_prompt("Hosts and networks reached directly (comma-separated; empty for none)"),
    };
    let no_proxy = no_proxy_list(&prompt.interact_text().map_err(prompt_failed)?);
    Ok(Some(ProxyAnswer {
        url: url.to_string(),
        no_proxy,
        basic,
    }))
}

/// The entries of a comma-separated no-proxy list, each trimmed; empty, or `-`, is none.
#[must_use]
pub fn no_proxy_list(text: &str) -> Vec<String> {
    match text.trim() {
        "" | "-" => Vec::new(),
        list => list
            .split(',')
            .map(|entry| entry.trim().to_string())
            .collect(),
    }
}

/// What the proxy questions offer: what `[proxy]` holds, and Basic, which an edit keeps.
#[derive(Debug, Default, PartialEq, Eq)]
struct ProxyDefaults {
    url: Option<String>,
    no_proxy: Option<String>,
    basic: Option<(String, PathBuf)>,
}

impl ProxyDefaults {
    fn of(current: &ClientConfig) -> Self {
        let Some(proxy) = &current.proxy else {
            return Self::default();
        };
        ProxyDefaults {
            url: proxy.url.as_ref().map(ToString::to_string),
            no_proxy: proxy
                .no_proxy
                .as_ref()
                .filter(|list| !list.is_empty())
                .map(|list| list.join(", ")),
            basic: proxy.username.clone().zip(proxy.password_file.clone()),
        }
    }
}

/// The bootstrap identity: its certificate first, then the key of a PEM certificate, or the
/// password of a PKCS#12 file — asked with input hidden, and again until the file opens. A file
/// that is no bootstrap identity, or cannot be read, sends the question back to its path.
/// `offered` is what the configuration offers, which [`read_pkcs12`] holds to its own rule.
fn ask_bootstrap(
    (cert_default, key_default): (Option<String>, Option<String>),
    offered: &Offered,
    password: Option<&str>,
    account: (&[&Path], &Path),
) -> Result<Bootstrap, String> {
    use fleet_protocol::identity::pkcs12::OpenError;
    let mut cert_default = cert_default;
    loop {
        let cert = ask_path(
            "Bootstrap certificate this Client enrols with (PEM, or a PKCS#12 .p12 path)",
            cert_default.clone(),
        )?;
        if !is_pkcs12_path(&cert) {
            let key = ask_path(
                "Private key of the bootstrap certificate (PEM path)",
                key_default,
            )?;
            return Ok(Bootstrap::Pair { cert, key });
        }
        let bytes = match read_pkcs12(&cert, offered, account) {
            Ok(bytes) => bytes,
            Err(why) if password.is_some() => return Err(why),
            Err(why) => {
                println!("{why}");
                cert_default = None;
                continue;
            }
        };
        if let Some(password) = password {
            let identity = fleet_protocol::identity::pkcs12::open(&cert, &bytes, password)
                .map_err(|e| {
                    format!(
                        "{}: {} (--bootstrap-password-file)",
                        cert.display(),
                        crate::error::with_causes(&e)
                    )
                })?;
            return Ok(Bootstrap::Pkcs12 {
                file: cert,
                identity,
            });
        }
        loop {
            // `dialoguer` hands back a plain copy of what it held wiped; it moves into a buffer
            // wiped on drop here (SEC-client-secrets-kept-close).
            let typed = zeroize::Zeroizing::new(
                Password::new()
                    .with_prompt(format!("Password of {}", cert.display()))
                    .interact()
                    .map_err(prompt_failed)?,
            );
            match fleet_protocol::identity::pkcs12::open(&cert, &bytes, &typed) {
                Ok(identity) => {
                    return Ok(Bootstrap::Pkcs12 {
                        file: cert,
                        identity,
                    })
                }
                Err(OpenError::WrongPassword) => {
                    println!("that password does not open {}", cert.display());
                }
                Err(other) => {
                    println!("{}", crate::error::with_causes(&other));
                    cert_default = None;
                    break;
                }
            }
        }
    }
}

/// The bootstrap PKCS#12 file at `path`, read by a privileged step as
/// [`hivevm_nofollow::read_privileged`] reads it, at most
/// [`fleet_protocol::pkcs12::MAX_FILE_BYTES`] of it, with `account` — the roots and the state
/// directory — as the service's account's (CLT-service-accounts-sysusers-network §11). Where
/// `path` is one `offered` names, the questionnaire offered it from a
/// file the account may write, and a link at its name is refused wherever it lies. Any other path
/// the administrator gave.
///
/// # Errors
/// Returns an error naming the file when it is refused or cannot be read.
fn read_pkcs12(
    path: &Path,
    offered: &Offered,
    (roots, state_dir): (&[&Path], &Path),
) -> Result<zeroize::Zeroizing<Vec<u8>>, String> {
    hivevm_nofollow::read_privileged(
        path,
        roots,
        Some(state_dir),
        offered.naming(path),
        fleet_protocol::pkcs12::MAX_FILE_BYTES,
    )
    .map_err(|e| e.to_string())
}

/// Whether an answered path is read as PKCS#12: by its extension, `.p12` or `.pfx` in any case
/// (SEC-enrolment-bootstrap-or-token §27).
#[must_use]
pub fn is_pkcs12_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("p12") || e.eq_ignore_ascii_case("pfx"))
}

/// A path to a readable file, offering `default` when there is one.
fn ask_path(prompt: &str, default: Option<String>) -> Result<PathBuf, String> {
    let mut input = Input::<String>::new()
        .with_prompt(prompt)
        .validate_with(|input: &String| {
            if Path::new(input.trim()).is_file() {
                Ok(())
            } else {
                Err("no readable file at that path".to_string())
            }
        });
    if let Some(default) = default {
        input = input.default(default);
    }
    let answer = input.interact_text().map_err(prompt_failed)?;
    Ok(PathBuf::from(answer.trim()))
}

/// The default of each question: what the configuration holds
/// (CLT-installed-service-and-layout §24), else what lies beside the program
/// (SEC-enrolment-bootstrap-or-token §27). On a fresh host `current` is the loader's defaults, so
/// the endpoint and name are suggested, and the files and the key are where the program found them.
#[derive(Debug, PartialEq, Eq)]
struct Defaults {
    endpoint: String,
    name: String,
    ca_file: Option<String>,
    cert_file: Option<String>,
    key_file: Option<String>,
    verification_key: Option<String>,
    /// Which of the paths above the file offers, which the account may have written.
    offered: Offered,
}

impl Defaults {
    fn of(current: &ClientConfig, beside: &Beside) -> Self {
        let tls = current.tls.as_ref();
        let path = |p: Option<&PathBuf>| p.map(|p| p.to_string_lossy().into_owned());
        let (beside_cert, beside_key) = match &beside.bootstrap {
            Some(BootstrapFiles::Pair { cert, key }) => (Some(cert), Some(key)),
            Some(BootstrapFiles::Pkcs12(file)) => (Some(file), None),
            None => (None, None),
        };
        Defaults {
            endpoint: current.endpoint.clone(),
            name: current.name.clone(),
            ca_file: path(tls.and_then(|t| t.ca_file.as_ref()))
                .or_else(|| path(beside.ca_file.as_ref())),
            cert_file: path(tls.and_then(|t| t.cert_file.as_ref())).or_else(|| path(beside_cert)),
            key_file: path(tls.and_then(|t| t.key_file.as_ref())).or_else(|| path(beside_key)),
            verification_key: current
                .packages
                .as_ref()
                .and_then(|p| p.verification_key.clone())
                .or_else(|| beside.verification_key.clone()),
            offered: Offered::of(current),
        }
    }
}

/// Render the answers as `supervisor.toml`. Pure, so what lands on disk is testable without a tty.
///
/// Values go through `toml`'s own string encoder rather than into `"{}"`: a name may contain a
/// quote, and a Windows path is full of backslashes. The file has no `[auth]` section: the Client
/// sends no credential (SEC-enrolment-bootstrap-or-token §27).
#[must_use]
pub fn render(answers: &Answers) -> String {
    let mut out = String::new();
    out.push_str(
        "# OpAMP Fleet Client configuration, written by\n\
         # `supervisor service install`. It is an ordinary file from here on:\n\
         # edit it by hand, and restart the service to apply.\n\n",
    );
    out.push_str(&format!("endpoint = {}\n", toml_string(&answers.endpoint)));
    out.push_str(&format!("name = {}\n", toml_string(&answers.name)));
    out.push_str(commented_top_level_keys());

    if let Some(ca) = &answers.ca_file {
        out.push_str(
            "\n# TLS toward the Server. ca_file *replaces* the built-in webpki roots. This\n\
             # Client's identity is the certificate the Server issued it, which the state\n\
             # directory holds; `supervisor service config` enrols a host that has none.\n[tls]\n",
        );
        out.push_str(&format!(
            "ca_file = {}\n",
            toml_string(&ca.to_string_lossy())
        ));
    }

    if let Some(proxy) = &answers.proxy {
        out.push_str(
            "\n# The one HTTP proxy this Client reaches off the loopback through, by CONNECT.\n\
             # Hosts and networks on no_proxy, and loopback IP literals, are reached directly.\n\
             [proxy]\n",
        );
        out.push_str(&format!("url = {}\n", toml_string(&proxy.url)));
        if !proxy.no_proxy.is_empty() {
            let entries: Vec<String> = proxy.no_proxy.iter().map(|e| toml_string(e)).collect();
            out.push_str(&format!("no_proxy = [{}]\n", entries.join(", ")));
        }
        if let Some((username, file)) = &proxy.basic {
            out.push_str(&format!("username = {}\n", toml_string(username)));
            out.push_str(&format!(
                "password_file = {}\n",
                toml_string(&file.to_string_lossy())
            ));
        }
    }

    if let Some(enrolment) = &answers.enrolment {
        out.push_str(
            "\n# This host enrols with the enrolment token in token_file, sent to the Server's\n\
             # enrolment listener alone. Once it connects with the certificate an operator\n\
             # approved, the Client deletes the file.\n\
             [enrolment]\n",
        );
        out.push_str(&format!(
            "token_file = {}\n",
            toml_string(&enrolment.token_file.to_string_lossy())
        ));
        out.push_str(&format!(
            "endpoint = {}\n",
            toml_string(&enrolment.endpoint)
        ));
    }

    out.push_str(if answers.self_update {
        "\n# self_update: consent for the Server to replace this Client's own binary, with\n\
         # the package named after its Agent type alone. Write `false` to withdraw it.\n\
         # Every package, this Client's own included, is verified against\n\
         # verification_key; without the key nothing is installed.\n\
         [packages]\n\
         self_update = true\n"
    } else {
        "\n# The Server may NOT replace this Client's own binary. Written out because the\n\
         # consent otherwise stands by default: this Client is then the one program in the\n\
         # fleet that has to be updated by hand on this host. Every package is verified\n\
         # against verification_key; without the key nothing is installed.\n\
         [packages]\n\
         self_update = false\n"
    });
    match &answers.verification_key {
        Some(key) => out.push_str(&format!("verification_key = {}\n", toml_string(key))),
        None => out.push_str("# verification_key = \"<hex-encoded Ed25519 public key>\"\n"),
    }

    out.push_str(
        "\n# Machine-level attributes the Server's Selectors match on:\n\
         # [attributes]\n\
         # env = \"prod\"\n\
         \n\
         # Processes this Client manages are added by hand, one [[supervisor]] block\n\
         # each; see docs/manual/client.md for the blocks and what each key means.\n",
    );
    out
}

/// The top-level keys that are right on a fresh host, as comments — and they are emitted **before
/// the first table**, which is not cosmetic: a top-level key written after `[tls]` or
/// `[packages]` belongs to that table, so an operator who uncomments `poll_interval_secs` under
/// one would be setting a key the section does not have and the load would refuse the file. The
/// commented *tables* at the end of `render` are safe wherever they stand, being tables themselves.
fn commented_top_level_keys() -> &'static str {
    // Raw, as the aligned comments hold runs of spaces, which a string literal holds only when
    // raw (`crates/fleet-protocol/tests/string_literals.rs`).
    r#"
# Not asked, because these are right on a fresh host. Uncomment to change:
# poll_interval_secs = 30          # plain-HTTP polling only; WebSocket is pushed
# heartbeat_interval_secs = 30     # 0 disables heartbeats
# max_message_size_bytes = 67108864
# state_dir = "/absolute/path"     # an absolute path here is what the service unit
#                                  # carries; otherwise the install root's state/ is used
# supervisor_dir = "/opt/opamp-fleet/supervisors"
"#
}

/// Create the file, never replacing one that is there, and never wider than its owner on Unix.
///
/// "Do not overwrite" is a property of the create itself (`O_EXCL`, `CREATE_NEW`) rather than of
/// a check that raced, and a link at the name is something that is there: it is refused, never
/// followed. The mode is set in the same call for the same reason: the file names where the
/// private key lies and may hold `[packages] archive_key` (CLT-installed-service-and-layout §25),
/// before any later mode change could narrow it. The directory is held as
/// [`held_dir`](crate::config::file::held_dir) holds it.
///
/// # Errors
/// Returns an error if the directory cannot be created or the file already exists.
pub fn write_new(path: &Path, contents: &str) -> Result<(), String> {
    let (dir, name) = crate::config::file::held_file(path)?;
    dir.create_new(name, contents.as_bytes(), 0o600)
        .map_err(|e| format!("cannot create {}: {e}", path.display()))
}

/// Whether TLS applies to this endpoint, and the Server's CA is therefore asked for.
#[must_use]
pub fn is_tls_endpoint(endpoint: &str) -> bool {
    let endpoint = endpoint.trim();
    endpoint.starts_with("wss://") || endpoint.starts_with("https://")
}

/// Reuse the loader's own rule for what an endpoint may look like, so the questionnaire cannot
/// accept a value the next step rejects.
fn validate_endpoint(endpoint: &str) -> Result<(), String> {
    ClientConfig {
        endpoint: endpoint.trim().to_string(),
        ..ClientConfig::default()
    }
    .transport()
    .map(|_| ())
}

fn toml_string(value: &str) -> String {
    toml::Value::String(value.to_string()).to_string()
}

fn prompt_failed(e: dialoguer::Error) -> String {
    format!("cannot read the answer: {e}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::storage::read_password_file;

    /// The baseline: everything optional declined, except the self-update consent, which since
    /// CLT-self-update-one-lifecycle is what declining nothing means.
    fn answers() -> Answers {
        Answers {
            endpoint: "wss://fleet.example.com/v1/opamp".to_string(),
            name: "host-01".to_string(),
            ca_file: None,
            verification_key: None,
            self_update: true,
            proxy: None,
            enrolment: None,
        }
    }

    /// The commented top-level keys keep their bytes, their aligned comments included, however
    /// the literal that writes them is spelled.
    #[test]
    fn the_commented_top_level_keys_keep_their_columns() {
        let expected = [
            "",
            "# Not asked, because these are right on a fresh host. Uncomment to change:",
            r"# poll_interval_secs = 30          # plain-HTTP polling only; WebSocket is pushed",
            r"# heartbeat_interval_secs = 30     # 0 disables heartbeats",
            "# max_message_size_bytes = 67108864",
            r#"# state_dir = "/absolute/path"     # an absolute path here is what the service unit"#,
            r"#                                  # carries; otherwise the install root's state/ is used",
            r#"# supervisor_dir = "/opt/opamp-fleet/supervisors""#,
            "",
        ]
        .join("\n");
        assert_eq!(commented_top_level_keys(), expected);
        assert!(render(&answers()).contains(&expected));
    }

    /// What the questionnaire writes names no client identity — the bootstrap pair is enrolled
    /// with, not written — and the Client starts with it once the enrolment has put the issued
    /// certificate into the state directory, which an install does before it registers the
    /// service (SEC-enrolment-bootstrap-or-token §27 and CLT-installed-service-and-layout §26).
    /// Verifies: CLT-installed-service-and-layout, SEC-enrolment-bootstrap-or-token
    #[test]
    fn a_complete_answer_writes_a_file_the_client_starts_with() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(FILE_NAME);
        let given = Answers {
            verification_key: Some(hex::encode([7u8; 32])),
            ..answers()
        };
        write_new(&path, &render(&given)).expect("write");
        let mut loaded = ClientConfig::load(&path).expect("the written file loads");
        assert!(loaded.tls.is_none(), "no identity and no CA was written");

        loaded.state_dir = dir.path().join("state");
        std::fs::create_dir_all(&loaded.state_dir).expect("state dir");
        for file in [
            crate::connection::tls::ISSUED_CERT_FILE,
            crate::connection::tls::ISSUED_KEY_FILE,
        ] {
            std::fs::write(loaded.state_dir.join(file), "issued").expect("write");
        }
        loaded
            .check_admission()
            .expect("the Client would start with it");
        assert_eq!(
            loaded.package_key(),
            Some(&[7u8; 32][..]),
            "the key as answered"
        );
    }

    /// The questionnaire suggests the loader's default, and that default is one its own endpoint
    /// rule accepts: TLS, to the loopback literal — never a plaintext or a host-name answer.
    /// Verifies: CLT-installed-service-and-layout, SEC-enrolment-bootstrap-or-token
    #[test]
    fn the_suggested_endpoint_is_tls_on_the_loopback() {
        let suggested = ClientConfig::default().endpoint;
        assert_eq!(suggested, "wss://127.0.0.1:4320/v1/opamp");
        assert!(is_tls_endpoint(&suggested));
        validate_endpoint(&suggested).expect("the suggestion passes the questionnaire's rule");
    }

    /// A packaged install has an endpoint and no terminal: the file it writes carries no identity,
    /// fails the validation the Client applies at startup, and stays on disk to be completed rather
    /// than answered again (CLT-installed-service-and-layout).
    /// Verifies: CLT-installed-service-and-layout, SEC-enrolment-bootstrap-or-token
    #[test]
    fn installer_answers_alone_fail_validation_and_stay_on_disk() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(FILE_NAME);
        run_with_endpoint(
            &path,
            "wss://fleet.example.com/v1/opamp",
            false,
            &Beside::default(),
        )
        .expect("write");
        let loaded = ClientConfig::load(&path).expect("it parses");
        let err = loaded.check_admission().expect_err("no identity");
        assert!(err.contains("cert_file and key_file"), "{err}");
        assert!(path.exists(), "left on disk to be completed");
    }

    /// The endpoint rule is the startup rule: plaintext only to a loopback literal, and the name
    /// `localhost` is not one (CLT-installed-service-and-layout).
    /// Verifies: CLT-installed-service-and-layout
    #[test]
    fn a_plaintext_endpoint_is_accepted_only_on_a_loopback_literal() {
        let dir = tempfile::tempdir().expect("tempdir");
        for refused in [
            "ws://fleet.example.com/v1/opamp",
            "http://localhost:4320/v1/opamp",
        ] {
            let path = dir.path().join(format!("{}.toml", refused.len()));
            let err =
                run_with_endpoint(&path, refused, false, &Beside::default()).expect_err(refused);
            assert!(err.starts_with("endpoint"), "the setting is named: {err}");
            assert!(!path.exists(), "nothing written for {refused}");
        }
        let path = dir.path().join("loopback.toml");
        run_with_endpoint(
            &path,
            "ws://127.0.0.1:4320/v1/opamp",
            false,
            &Beside::default(),
        )
        .expect("loopback literal");
    }

    /// The point of the whole exercise: what the questionnaire writes must load, and must load as
    /// the answers that were given.
    /// Verifies: CLT-installed-service-and-layout
    #[test]
    fn the_rendered_file_loads_as_what_was_answered() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(FILE_NAME);
        let given = Answers {
            ca_file: Some(PathBuf::from("/etc/ssl/private-ca.pem")),
            verification_key: Some(hex::encode([7u8; 32])),
            ..answers()
        };
        write_new(&path, &render(&given)).expect("write");

        let loaded = ClientConfig::load(&path).expect("the written file loads");
        assert_eq!(loaded.endpoint, given.endpoint);
        assert_eq!(loaded.name, given.name);
        assert_eq!(loaded.package_key(), Some(&[7u8; 32][..]));
        assert_eq!(loaded.self_update_package(), Some("supervisor"));
        assert_eq!(
            loaded.tls.expect("tls").ca_file,
            Some(PathBuf::from("/etc/ssl/private-ca.pem"))
        );
    }

    /// No answer puts an `[auth]` section in the file: the questionnaire asks for no credential,
    /// and the Client sends none (SEC-enrolment-bootstrap-or-token §27).
    /// Verifies: CLT-installed-service-and-layout, SEC-enrolment-bootstrap-or-token
    #[test]
    fn a_rendered_file_has_no_auth_section() {
        let given = Answers {
            ca_file: Some(PathBuf::from("/etc/ssl/private-ca.pem")),
            verification_key: Some(hex::encode([7u8; 32])),
            ..answers()
        };
        for rendered in [
            render(&given),
            render(&answers()),
            render(&Answers {
                self_update: false,
                ..given.clone()
            }),
        ] {
            assert!(!rendered.contains("[auth]"), "{rendered}");
            for key in ["bearer_token", "username", "password"] {
                assert!(!rendered.contains(key), "{key} in {rendered}");
            }
        }
    }

    /// SEC-enrolment-bootstrap-or-token §28: the packaged path has to produce a file the loader
    /// accepts, carrying the endpoint that was given — the same guarantee the questionnaire has,
    /// without a terminal.
    /// Verifies: CLT-installed-service-and-layout, SEC-enrolment-bootstrap-or-token
    #[test]
    fn an_endpoint_given_is_written_and_loads() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(FILE_NAME);

        run_with_endpoint(
            &path,
            "wss://fleet.example.com/v1/opamp",
            true,
            &Beside::default(),
        )
        .expect("write");

        let loaded = ClientConfig::load(&path).expect("the written file loads");
        assert_eq!(loaded.endpoint, "wss://fleet.example.com/v1/opamp");
        // The self-update consent the installer passed is written, standing by default
        // (CLT-self-update-one-lifecycle).
        assert_eq!(loaded.self_update_package(), Some("supervisor"));
    }

    /// The withdrawal has a non-interactive twin too (`--no-self-update`, the MSI's cleared
    /// checkbox): it writes `[packages] self_update = false` rather than omitting the key, because
    /// an omitted key is the consent.
    /// Verifies: CLT-self-update-one-lifecycle
    #[test]
    fn an_installer_can_withhold_the_self_update_consent() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(FILE_NAME);

        run_with_endpoint(
            &path,
            "wss://fleet.example.com/v1/opamp",
            false,
            &Beside::default(),
        )
        .expect("write");

        let text = std::fs::read_to_string(&path).expect("read back");
        assert!(
            text.contains("\n[packages]\nself_update = false\n"),
            "{text}"
        );
        let loaded = ClientConfig::load(&path).expect("the written file loads");
        assert_eq!(loaded.self_update_package(), None);
    }

    /// The file is validated *before* it exists, not after. An install that wrote an unusable file
    /// and then failed to load it would leave the operator fixing a file they never typed.
    /// Verifies: CLT-installed-service-and-layout, SEC-enrolment-bootstrap-or-token
    #[test]
    fn a_bad_endpoint_is_refused_before_anything_is_written() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(FILE_NAME);

        let err = run_with_endpoint(&path, "fleet.example.com", false, &Beside::default())
            .expect_err("no scheme");
        assert!(!err.is_empty());
        assert!(!path.exists(), "nothing may be left behind");
    }

    /// CLT-installed-service-and-layout §24 holds on the packaged path too: a `.deb` reinstalled
    /// over a configured host must not eat what somebody answered into the first install, or edited
    /// since.
    /// Verifies: CLT-installed-service-and-layout
    #[test]
    fn an_endpoint_given_never_overwrites_an_existing_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(FILE_NAME);
        write_new(&path, "endpoint = \"wss://kept/v1/opamp\"\n").expect("first write");

        run_with_endpoint(
            &path,
            "wss://fleet.example.com/v1/opamp",
            false,
            &Beside::default(),
        )
        .expect("kept, not an error");

        let loaded = ClientConfig::load(&path).expect("load");
        assert_eq!(loaded.endpoint, "wss://kept/v1/opamp");
    }

    /// An answer is not a well-behaved identifier. Rendering it into `"{}"` would produce a file
    /// that either fails to parse or parses as a different value.
    #[test]
    fn quotes_and_backslashes_in_an_answer_survive() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(FILE_NAME);
        let nasty = r#"a"b\c	d"#;
        let given = Answers {
            name: nasty.to_string(),
            ca_file: Some(PathBuf::from(r"C:\ProgramData\opamp\ca.pem")),
            ..answers()
        };
        write_new(&path, &render(&given)).expect("write");

        let loaded = ClientConfig::load(&path).expect("load");
        assert_eq!(loaded.name, nasty);
        assert_eq!(
            loaded.tls.expect("tls").ca_file,
            Some(PathBuf::from(r"C:\ProgramData\opamp\ca.pem"))
        );
    }

    /// A declined section is absent rather than empty — a bare `[tls]` would say nothing.
    /// `[packages]` is the one exception and it is the point of CLT-self-update-one-lifecycle: an
    /// absent `self_update` *means* consent, so both answers are written out, `self_update = true`
    /// or `= false`, with the verification key or a commented line for it. A reader of the file can
    /// tell which it is.
    /// Verifies: CLT-self-update-one-lifecycle
    #[test]
    fn declined_sections_are_absent_rather_than_empty_and_the_consent_is_always_written() {
        let rendered = render(&answers());
        assert!(!rendered.contains("\n[auth]"));
        assert!(!rendered.contains("\n[tls]"));
        assert!(
            rendered.contains("\n[packages]\nself_update = true\n"),
            "{rendered}"
        );
        assert!(!rendered.contains("\n[self_update]"));

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(FILE_NAME);
        write_new(&path, &rendered).expect("write");
        let loaded = ClientConfig::load(&path).expect("load");
        assert!(loaded.leftover_auth.is_none());
        assert!(loaded.tls.is_none());
        assert_eq!(loaded.self_update_package(), Some("supervisor"));

        // The other answer, spelled out rather than omitted.
        let withdrawn = render(&Answers {
            self_update: false,
            ..answers()
        });
        assert!(
            withdrawn.contains("\n[packages]\nself_update = false\n"),
            "{withdrawn}"
        );
        let path = dir.path().join("withdrawn.toml");
        write_new(&path, &withdrawn).expect("write");
        assert_eq!(
            ClientConfig::load(&path)
                .expect("load")
                .self_update_package(),
            None
        );
    }

    /// The commented tail must stay comments: an operator who never touches it has a file that
    /// still loads, and the keys named there must be spelled the way the loader knows them
    /// (`deny_unknown_fields` would catch a typo the moment they uncomment one).
    #[test]
    fn the_commented_tail_is_inert_and_uncommenting_it_works() {
        // Every table this file can carry, present at once. That is the combination the ordering
        // has to survive: a commented top-level key written *after* a table belongs to that table,
        // so uncommenting `poll_interval_secs` under `[tls]` or `[packages]` would set a key
        // those sections do not have and `deny_unknown_fields` would refuse the whole file. The
        // rendered order — scalars, commented scalars, then tables — is what keeps it inert.
        let given = Answers {
            ca_file: Some(PathBuf::from("/etc/ssl/private-ca.pem")),
            ..answers()
        };
        let rendered = render(&given);
        let uncommented: String = rendered
            .lines()
            .map(|line| match line.strip_prefix("# ") {
                // Only the key lines, not the prose: the prose is indented under a key or ends in
                // a full sentence, and none of it starts with a known key.
                Some(rest)
                    if rest.starts_with("poll_interval_secs")
                        || rest.starts_with("heartbeat_interval_secs")
                        || rest.starts_with("max_message_size_bytes") =>
                {
                    rest.split('#').next().unwrap_or(rest).trim().to_string()
                }
                _ => line.to_string(),
            })
            .collect::<Vec<_>>()
            .join("\n");
        let loaded: ClientConfig = toml::from_str(&uncommented).expect("the tail's keys are real");
        assert_eq!(loaded.poll_interval_secs, 30);
        assert_eq!(loaded.heartbeat_interval_secs, 30);
        assert_eq!(loaded.max_message_size_bytes, 67_108_864);
        // The keys landed at the top level, not inside whichever table happened to precede them.
        assert!(loaded.tls.is_some());
        assert_eq!(loaded.self_update_package(), Some("supervisor"));
    }

    /// The refusal that protects answers typed once (CLT-installed-service-and-layout).
    /// Verifies: CLT-installed-service-and-layout
    #[test]
    fn an_existing_file_is_never_overwritten() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(FILE_NAME);
        write_new(&path, "endpoint = \"ws://first/v1/opamp\"\n").expect("first write");

        let err = write_new(&path, "endpoint = \"ws://second/v1/opamp\"\n")
            .expect_err("the second write is refused");
        assert!(err.contains("cannot create"), "{err}");
        let kept = std::fs::read_to_string(&path).expect("read");
        assert!(kept.contains("first"), "the original survives: {kept}");
    }

    /// Without a terminal there is nobody to answer, and blocking a provisioning run forever is
    /// the failure mode this refuses (CLT-installed-service-and-layout). Under `cargo test` stdin
    /// is not a tty, which is exactly the condition being asserted.
    /// Verifies: CLT-installed-service-and-layout
    #[test]
    fn interactive_without_a_terminal_fails_instead_of_blocking() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(FILE_NAME);
        let err = run(
            &path,
            &ClientConfig::default(),
            false,
            &Beside::default(),
            None,
            (&[], dir.path()),
        )
        .expect_err("no terminal, no questionnaire");
        assert!(err.contains("needs a terminal"), "{err}");
        assert!(!path.exists(), "nothing was written");
    }

    /// Verifies: CLT-installed-service-and-layout
    #[test]
    fn the_file_is_not_readable_by_the_rest_of_the_machine() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(FILE_NAME);
        write_new(&path, "endpoint = \"ws://x/v1/opamp\"\n").expect("write");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&path)
                .expect("metadata")
                .permissions()
                .mode();
            assert_eq!(
                mode & 0o777,
                0o600,
                "a file naming the private key is the owner's alone"
            );
        }
    }

    const KEY_HEX: &str = "7752550dc567225658fcb0a91322f52497b26c2a65cfc4cff14145fcf8857d4b";

    /// A CA file: one self-signed certificate, as PEM.
    fn ca_pem() -> String {
        let key = rcgen::KeyPair::generate().expect("key");
        rcgen::CertificateParams::new(vec!["fleet-ca".to_string()])
            .expect("params")
            .self_signed(&key)
            .expect("certificate")
            .pem()
    }

    /// The certificates `path` holds, by their DER.
    fn certificates_in(path: &Path) -> Vec<Vec<u8>> {
        hivevm_tls::certificates(&std::fs::read(path).expect("read"))
            .expect("certificates")
            .iter()
            .map(|der| der.to_vec())
            .collect()
    }

    /// A directory holding what the operator copies beside the program.
    fn fleet_files(dir: &Path) {
        let ca = ca_pem();
        for (name, content) in [
            (SERVER_CA_FILE, &ca[..]),
            (BOOTSTRAP_CERT_FILE, "cert"),
            (BOOTSTRAP_KEY_FILE, "key"),
            (VERIFICATION_KEY_FILE, &format!("{KEY_HEX}\n")[..]),
        ] {
            std::fs::write(dir.join(name), content).expect("write");
        }
    }

    /// The fleet's files are found by their exact names; half a bootstrap pair and a public key
    /// file that holds no key are said and not taken (SEC-enrolment-bootstrap-or-token §25).
    /// Verifies: CLT-installed-service-and-layout
    #[test]
    fn the_fleets_files_are_found_beside_the_program_by_their_names() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert_eq!(Beside::in_dir(dir.path(), true), Beside::default());
        fleet_files(dir.path());
        let beside = Beside::in_dir(dir.path(), true);
        assert_eq!(beside.ca_file, Some(dir.path().join(SERVER_CA_FILE)));
        assert_eq!(
            beside.bootstrap,
            Some(BootstrapFiles::Pair {
                cert: dir.path().join(BOOTSTRAP_CERT_FILE),
                key: dir.path().join(BOOTSTRAP_KEY_FILE),
            })
        );
        assert_eq!(beside.verification_key.as_deref(), Some(KEY_HEX));
        assert!(beside.warnings.is_empty(), "{:?}", beside.warnings);

        std::fs::remove_file(dir.path().join(BOOTSTRAP_KEY_FILE)).expect("remove");
        std::fs::write(dir.path().join(VERIFICATION_KEY_FILE), "not a key").expect("write");
        let beside = Beside::in_dir(dir.path(), true);
        assert_eq!(beside.bootstrap, None, "half a pair is no pair");
        assert_eq!(beside.verification_key, None);
        assert_eq!(beside.warnings.len(), 2, "{:?}", beside.warnings);
    }

    /// Each default is what the file holds, else what lies beside the program
    /// (SEC-enrolment-bootstrap-or-token §27).
    /// Verifies: CLT-installed-service-and-layout
    #[test]
    fn a_default_is_what_the_file_holds_else_what_lies_beside_the_program() {
        let dir = tempfile::tempdir().expect("tempdir");
        fleet_files(dir.path());
        let beside = Beside::in_dir(dir.path(), true);
        let text = |name: &str| Some(dir.path().join(name).to_string_lossy().into_owned());

        let fresh = Defaults::of(&ClientConfig::default(), &beside);
        assert_eq!(fresh.ca_file, text(SERVER_CA_FILE));
        assert_eq!(fresh.cert_file, text(BOOTSTRAP_CERT_FILE));
        assert_eq!(fresh.key_file, text(BOOTSTRAP_KEY_FILE));
        assert_eq!(fresh.verification_key.as_deref(), Some(KEY_HEX));

        let held = ClientConfig {
            tls: Some(crate::config::TlsConfig {
                ca_file: Some(PathBuf::from("/held/ca.pem")),
                cert_file: None,
                key_file: None,
            }),
            ..ClientConfig::default()
        };
        let edited = Defaults::of(&held, &beside);
        assert_eq!(
            edited.ca_file.as_deref(),
            Some("/held/ca.pem"),
            "the file wins"
        );
        assert_eq!(edited.cert_file, text(BOOTSTRAP_CERT_FILE));
    }

    /// What an `--endpoint` install answered is handed on: the endpoint as given, and the copy
    /// with the certificates written into it; a loopback endpoint answers no CA, and a file kept
    /// answers nothing.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[test]
    fn what_an_endpoint_install_answered_is_handed_on() {
        let program = tempfile::tempdir().expect("tempdir");
        fleet_files(program.path());
        let beside = Beside::in_dir(program.path(), true);
        let data = tempfile::tempdir().expect("tempdir");
        let path = data.path().join(FILE_NAME);
        let endpoint = "wss://fleet.example.com/v1/opamp";

        let answered = run_with_endpoint(&path, endpoint, true, &beside)
            .expect("write")
            .answered
            .expect("answered");
        let copy = data.path().join(SERVER_CA_FILE);
        assert_eq!(
            answered,
            Answered {
                endpoint: endpoint.to_string(),
                ca: Some((copy.clone(), std::fs::read(&copy).expect("the copy"))),
            }
        );
        assert!(certificates_in(&copy) == certificates_in(&program.path().join(SERVER_CA_FILE)));

        let kept = run_with_endpoint(&path, "wss://other.example.com/v1/opamp", true, &beside)
            .expect("kept");
        assert_eq!(kept.answered, None);
        assert_eq!(
            kept.named_over_kept.as_deref(),
            Some("wss://other.example.com/v1/opamp")
        );

        let loopback = tempfile::tempdir().expect("tempdir");
        let answered = run_with_endpoint(
            &loopback.path().join(FILE_NAME),
            "ws://127.0.0.1:4320/v1/opamp",
            true,
            &beside,
        )
        .expect("write")
        .answered
        .expect("answered");
        assert_eq!(answered.endpoint, "ws://127.0.0.1:4320/v1/opamp");
        assert_eq!(answered.ca, None);
    }

    /// Answers without a CA are handed on with their endpoint and no CA, and nothing is copied.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[test]
    fn answers_without_a_ca_hand_on_their_endpoint_and_no_ca() {
        let to = tempfile::tempdir().expect("tempdir");
        let (_, answered) = copy_ca_beside(
            answers(),
            &to.path().join(FILE_NAME),
            &[],
            None,
            &Offered::default(),
        )
        .expect("nothing to copy");
        assert_eq!(answered.endpoint, answers().endpoint);
        assert_eq!(answered.ca, None);
        assert!(!to.path().join(SERVER_CA_FILE).exists());
    }

    /// `--endpoint` writes the CA and the verification key it finds beside the program, the CA as
    /// a copy beside the file; a loopback `ws://` takes neither, and a file that exists is kept
    /// (SEC-enrolment-bootstrap-or-token §28).
    /// Verifies: CLT-installed-service-and-layout
    #[test]
    fn an_endpoint_install_takes_the_ca_and_the_key_beside_the_program() {
        let program = tempfile::tempdir().expect("tempdir");
        fleet_files(program.path());
        let beside = Beside::in_dir(program.path(), true);
        let data = tempfile::tempdir().expect("tempdir");
        let path = data.path().join(FILE_NAME);

        let written = run_with_endpoint(&path, "wss://fleet.example.com/v1/opamp", true, &beside)
            .expect("write");
        let copy = data.path().join(SERVER_CA_FILE);
        assert_eq!(written.ca_copy(), Some(copy.as_path()));
        let loaded = ClientConfig::load(&path).expect("loads");
        assert_eq!(
            loaded.tls.expect("tls").ca_file.as_deref(),
            Some(copy.as_path())
        );
        assert_eq!(
            loaded.packages.and_then(|p| p.verification_key).as_deref(),
            Some(KEY_HEX)
        );
        assert!(
            !data.path().join(BOOTSTRAP_CERT_FILE).exists(),
            "the bootstrap pair is not copied"
        );

        let before = std::fs::read(&path).expect("read");
        assert!(
            run_with_endpoint(&path, "wss://other.example.com/v1/opamp", true, &beside)
                .expect("kept")
                .ca_copy()
                .is_none()
        );
        assert_eq!(std::fs::read(&path).expect("read"), before);

        let loopback = tempfile::tempdir().expect("tempdir");
        let path = loopback.path().join(FILE_NAME);
        let written =
            run_with_endpoint(&path, "ws://127.0.0.1:4320/v1/opamp", true, &beside).expect("write");
        assert_eq!(written.ca_copy(), None);
        let loaded = ClientConfig::load(&path).expect("loads");
        assert!(loaded.tls.and_then(|t| t.ca_file).is_none());
        assert!(loaded.packages.and_then(|p| p.verification_key).is_none());
    }

    /// The hex of an ML-DSA-65 public key: every encoding of its length is one.
    fn ml_dsa_hex() -> String {
        hex::encode([0xab; hivevm_pki::ML_DSA_65_PUBLIC_KEY_LEN])
    }

    /// With `package-signing-key-ml-dsa.pub` beside `package-signing-key.pub`, `--endpoint`
    /// writes both keys, and the Client that loads the file holds the key that makes every Agent
    /// report the hybrid attribute; a loopback `ws://` takes neither, and without the new file
    /// nothing names it (SEC-post-quantum-hybrid §20).
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn an_endpoint_install_writes_both_package_keys_from_the_fleet_files() {
        let program = tempfile::tempdir().expect("tempdir");
        fleet_files(program.path());
        std::fs::write(
            program.path().join(VERIFICATION_KEY_ML_DSA_FILE),
            format!("{}\n", ml_dsa_hex()),
        )
        .expect("write");
        let beside = Beside::in_dir(program.path(), true);
        assert!(beside.warnings.is_empty(), "{:?}", beside.warnings);

        let data = tempfile::tempdir().expect("tempdir");
        let path = data.path().join(FILE_NAME);
        run_with_endpoint(&path, "wss://fleet.example.com/v1/opamp", true, &beside).expect("write");
        let loaded = ClientConfig::load(&path).expect("loads");
        assert_eq!(
            loaded.package_key(),
            Some(&hex::decode(KEY_HEX).expect("hex")[..])
        );
        assert_eq!(
            loaded.package_key_ml_dsa,
            Some(vec![0xab; hivevm_pki::ML_DSA_65_PUBLIC_KEY_LEN]),
            "the key the Client reports opamp_fleet.package.signature for"
        );

        let loopback = tempfile::tempdir().expect("tempdir");
        let path = loopback.path().join(FILE_NAME);
        run_with_endpoint(&path, "ws://127.0.0.1:4320/v1/opamp", true, &beside).expect("write");
        let loaded = ClientConfig::load(&path).expect("loads");
        assert!(loaded.package_key_ml_dsa.is_none());

        std::fs::remove_file(program.path().join(VERIFICATION_KEY_ML_DSA_FILE)).expect("remove");
        let ed25519_alone = tempfile::tempdir().expect("tempdir");
        let path = ed25519_alone.path().join(FILE_NAME);
        run_with_endpoint(
            &path,
            "wss://fleet.example.com/v1/opamp",
            true,
            &Beside::in_dir(program.path(), true),
        )
        .expect("write");
        let text = std::fs::read_to_string(&path).expect("read");
        assert!(!text.contains("verification_key_ml_dsa"), "{text}");
    }

    /// `package-signing-key-ml-dsa.pub` without a usable `package-signing-key.pub`, or holding no
    /// ML-DSA-65 key, fails an install that writes a new file before anything is written, naming
    /// what is wrong (SEC-post-quantum-hybrid §20).
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn an_ml_dsa_key_without_the_ed25519_key_or_malformed_fails_the_install() {
        let endpoint = "wss://fleet.example.com/v1/opamp";
        for (ed25519, ml_dsa, said) in [
            (None, ml_dsa_hex(), VERIFICATION_KEY_FILE),
            (Some("not a key"), ml_dsa_hex(), VERIFICATION_KEY_FILE),
            (
                Some(KEY_HEX),
                "abcd".to_string(),
                VERIFICATION_KEY_ML_DSA_FILE,
            ),
        ] {
            let program = tempfile::tempdir().expect("tempdir");
            std::fs::write(program.path().join(SERVER_CA_FILE), ca_pem()).expect("write");
            if let Some(key) = ed25519 {
                std::fs::write(program.path().join(VERIFICATION_KEY_FILE), key).expect("write");
            }
            std::fs::write(program.path().join(VERIFICATION_KEY_ML_DSA_FILE), &ml_dsa)
                .expect("write");
            let beside = Beside::in_dir(program.path(), true);

            let data = tempfile::tempdir().expect("tempdir");
            let path = data.path().join(FILE_NAME);
            let err = run_with_endpoint(&path, endpoint, true, &beside).expect_err("refused");
            assert!(err.contains(said), "{ed25519:?}: {err}");
            if said == VERIFICATION_KEY_FILE {
                assert!(err.contains("Ed25519"), "{err}");
            }
            assert!(
                std::fs::read_dir(data.path())
                    .expect("read")
                    .next()
                    .is_none(),
                "nothing is written"
            );
        }
    }

    /// Without ML-DSA-65 in the build, the capability passed as absent,
    /// `package-signing-key-ml-dsa.pub` among the fleet files fails an install that writes a new
    /// file, naming the feature, before anything is written; a kept file stays as it is, the
    /// install only warning (SEC-post-quantum-hybrid §29).
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn without_ml_dsa_65_the_ml_dsa_file_fails_a_new_install() {
        let program = tempfile::tempdir().expect("tempdir");
        fleet_files(program.path());
        std::fs::write(
            program.path().join(VERIFICATION_KEY_ML_DSA_FILE),
            ml_dsa_hex(),
        )
        .expect("write");
        let beside = Beside::in_dir(program.path(), false);
        let data = tempfile::tempdir().expect("tempdir");
        let path = data.path().join(FILE_NAME);
        let err = run_with_endpoint(&path, "wss://fleet.example.com/v1/opamp", true, &beside)
            .expect_err("no host on Ed25519 alone");
        assert!(err.contains(VERIFICATION_KEY_ML_DSA_FILE), "{err}");
        assert!(
            err.contains(
                "lies there, and this Client is built without the post-quantum feature, so it \
                 cannot require both signatures — install a release build, build with --features \
                 post-quantum, or remove package-signing-key-ml-dsa.pub"
            ),
            "{err}"
        );
        assert!(!path.exists(), "nothing is written");

        let kept = "endpoint = \"wss://kept.example/v1/opamp\"\n";
        std::fs::write(&path, kept).expect("write");
        run_with_endpoint(&path, "wss://fleet.example.com/v1/opamp", true, &beside)
            .expect("a kept file is kept");
        assert_eq!(std::fs::read_to_string(&path).expect("read"), kept);
    }

    /// Without ML-DSA-65 in the build, the capability passed as absent, the questionnaire's pure
    /// step refuses `package-signing-key-ml-dsa.pub` naming the feature, even beside the Ed25519
    /// key it was answered from; the questionnaire itself needs a terminal, and checks the same
    /// before it asks (SEC-post-quantum-hybrid §29).
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn without_ml_dsa_65_the_questionnaire_refuses_the_ml_dsa_file() {
        let program = tempfile::tempdir().expect("tempdir");
        fleet_files(program.path());
        std::fs::write(
            program.path().join(VERIFICATION_KEY_ML_DSA_FILE),
            ml_dsa_hex(),
        )
        .expect("write");
        let beside = Beside::in_dir(program.path(), false);
        let offered = Answers {
            verification_key: Some(KEY_HEX.to_string()),
            ..answers()
        };
        let err = ml_dsa_taken(&offered, &ClientConfig::default(), &beside)
            .expect_err("never taken without the feature");
        assert!(err.contains(VERIFICATION_KEY_ML_DSA_FILE), "{err}");
        assert!(
            err.contains(
                "lies there, and this Client is built without the post-quantum feature, so it \
                 cannot require both signatures — install a release build, build with --features \
                 post-quantum, or remove package-signing-key-ml-dsa.pub"
            ),
            "{err}"
        );
    }

    /// The Ed25519 key file is read without a leading UTF-8 byte order mark and a trailing CRLF;
    /// UTF-16 text is not used, and the warning names it (PKG-signed-packages-and-delivery).
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn an_ed25519_key_file_with_a_byte_order_mark_is_read_and_utf16_is_named() {
        let program = tempfile::tempdir().expect("tempdir");
        let key = program.path().join(VERIFICATION_KEY_FILE);
        std::fs::write(&key, format!("\u{feff}{KEY_HEX}\r\n")).expect("write");
        let beside = Beside::in_dir(program.path(), true);
        assert_eq!(beside.verification_key.as_deref(), Some(KEY_HEX));
        assert!(beside.warnings.is_empty(), "{:?}", beside.warnings);

        let utf16: Vec<u8> = [0xff, 0xfe]
            .into_iter()
            .chain(KEY_HEX.encode_utf16().flat_map(u16::to_le_bytes))
            .collect();
        std::fs::write(&key, utf16).expect("write");
        let beside = Beside::in_dir(program.path(), true);
        assert_eq!(beside.verification_key, None);
        assert!(
            beside
                .warnings
                .iter()
                .any(|warning| warning.contains("UTF-16") && warning.contains("not used")),
            "{:?}",
            beside.warnings
        );
    }

    /// A kept configuration is neither failed on nor changed by `package-signing-key-ml-dsa.pub`,
    /// broken or not; the install only warns (SEC-post-quantum-hybrid §20).
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn a_kept_configuration_is_left_byte_for_byte_whatever_the_ml_dsa_file_says() {
        let kept = "endpoint = \"wss://kept.example/v1/opamp\" # mine\n\n[packages]\n\
                    verification_key = \"7752550dc567225658fcb0a91322f52497b26c2a65cfc4cff14145fcf8857d4b\"\n";
        for (ed25519, ml_dsa) in [
            (Some(KEY_HEX), ml_dsa_hex()),
            (None, ml_dsa_hex()),
            (Some(KEY_HEX), "abcd".to_string()),
        ] {
            let program = tempfile::tempdir().expect("tempdir");
            if let Some(key) = ed25519 {
                std::fs::write(program.path().join(VERIFICATION_KEY_FILE), key).expect("write");
            }
            std::fs::write(program.path().join(VERIFICATION_KEY_ML_DSA_FILE), &ml_dsa)
                .expect("write");
            let beside = Beside::in_dir(program.path(), true);
            let data = tempfile::tempdir().expect("tempdir");
            let path = data.path().join(FILE_NAME);
            std::fs::write(&path, kept).expect("write");
            let written =
                run_with_endpoint(&path, "wss://fleet.example.com/v1/opamp", true, &beside)
                    .expect("a kept file is no failure");
            assert_eq!(written.answered, None);
            assert_eq!(std::fs::read_to_string(&path).expect("read"), kept);
        }
    }

    /// A key file with a UTF-8 byte order mark is read without it; UTF-16 text is named as such
    /// and fails a new file (SEC-post-quantum-hybrid §20).
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn a_key_file_with_a_byte_order_mark_is_read_and_utf16_is_named() {
        let program = tempfile::tempdir().expect("tempdir");
        std::fs::write(
            program.path().join(VERIFICATION_KEY_FILE),
            format!("\u{feff}{KEY_HEX}\r\n"),
        )
        .expect("write");
        std::fs::write(
            program.path().join(VERIFICATION_KEY_ML_DSA_FILE),
            format!("\u{feff}{}\r\n", ml_dsa_hex()),
        )
        .expect("write");
        let beside = Beside::in_dir(program.path(), true);
        assert_eq!(beside.verification_key.as_deref(), Some(KEY_HEX));
        assert_eq!(
            beside.verification_key_ml_dsa().expect("a key"),
            Some(&ml_dsa_hex()[..])
        );

        let utf16: Vec<u8> = [0xff, 0xfe]
            .into_iter()
            .chain(ml_dsa_hex().encode_utf16().flat_map(u16::to_le_bytes))
            .collect();
        std::fs::write(program.path().join(VERIFICATION_KEY_ML_DSA_FILE), utf16).expect("write");
        let err = Beside::in_dir(program.path(), true)
            .verification_key_ml_dsa()
            .expect_err("UTF-16");
        assert!(err.contains("UTF-16") && err.contains("ASCII"), "{err}");

        std::fs::write(program.path().join(VERIFICATION_KEY_FILE), "not a key").expect("write");
        std::fs::write(
            program.path().join(VERIFICATION_KEY_ML_DSA_FILE),
            ml_dsa_hex(),
        )
        .expect("write");
        let err = Beside::in_dir(program.path(), true)
            .verification_key_ml_dsa()
            .expect_err("unusable Ed25519 key");
        assert!(err.contains("no usable Ed25519"), "{err}");
    }

    /// The questionnaire takes the ML-DSA-65 key from the fleet files only beside the Ed25519 key
    /// it was answered from there, and only into a file that names none; an edit that removes the
    /// Ed25519 key removes the ML-DSA-65 key with it (SEC-post-quantum-hybrid §20).
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn the_questionnaire_takes_the_ml_dsa_key_only_beside_the_ed25519_key_it_offered() {
        let program = tempfile::tempdir().expect("tempdir");
        fleet_files(program.path());
        std::fs::write(
            program.path().join(VERIFICATION_KEY_ML_DSA_FILE),
            ml_dsa_hex(),
        )
        .expect("write");
        let beside = Beside::in_dir(program.path(), true);
        let fresh = ClientConfig::default();
        let offered = Answers {
            verification_key: Some(KEY_HEX.to_string()),
            ..answers()
        };
        let taken = ml_dsa_taken(&offered, &fresh, &beside).expect("checked");
        assert_eq!(taken.as_deref(), Some(&ml_dsa_hex()[..]));
        let another = Answers {
            verification_key: Some(hex::encode([7u8; 32])),
            ..answers()
        };
        assert_eq!(
            ml_dsa_taken(&another, &fresh, &beside).expect("checked"),
            None
        );
        assert_eq!(
            ml_dsa_taken(&answers(), &fresh, &beside).expect("checked"),
            None
        );
        let held = ClientConfig {
            packages: Some(crate::config::PackagesConfig {
                verification_key_ml_dsa: Some("held".to_string()),
                ..crate::config::PackagesConfig::default()
            }),
            ..ClientConfig::default()
        };
        assert_eq!(
            ml_dsa_taken(&offered, &held, &beside).expect("checked"),
            None
        );

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(FILE_NAME);
        let rendered = with_ml_dsa_key(&render(&offered), &ml_dsa_hex()).expect("set");
        write_new(&path, &rendered).expect("write");
        let loaded = ClientConfig::load(&path).expect("the rendered file loads");
        assert!(loaded.package_key_ml_dsa.is_some());

        let edited = edit(&rendered, &answers()).expect("edit");
        let doc: toml::Table = toml::from_str(&edited).expect("still TOML");
        assert!(doc["packages"].get("verification_key").is_none());
        assert!(
            doc["packages"].get("verification_key_ml_dsa").is_none(),
            "{edited}"
        );
    }

    /// Unasked, the pair beside the program enrols a Client over TLS that holds no issued
    /// certificate, and only such a one (SEC-enrolment-bootstrap-or-token §29).
    /// Verifies: CLT-installed-service-and-layout
    #[test]
    fn an_unasked_install_enrols_with_the_pair_beside_the_program_until_enrolled() {
        let program = tempfile::tempdir().expect("tempdir");
        fleet_files(program.path());
        let beside = Beside::in_dir(program.path(), true);
        let state = tempfile::tempdir().expect("tempdir");
        let config = ClientConfig {
            endpoint: "wss://fleet.example.com/v1/opamp".to_string(),
            state_dir: state.path().to_path_buf(),
            ..ClientConfig::default()
        };
        assert_eq!(
            beside.unasked_enrolment(&config, None, &[]),
            Ok(Some(Bootstrap::Pair {
                cert: program.path().join(BOOTSTRAP_CERT_FILE),
                key: program.path().join(BOOTSTRAP_KEY_FILE),
            }))
        );

        let loopback = ClientConfig {
            endpoint: "ws://127.0.0.1:4320/v1/opamp".to_string(),
            ..config.clone()
        };
        assert_eq!(beside.unasked_enrolment(&loopback, None, &[]), Ok(None));

        for name in [
            crate::connection::tls::ISSUED_CERT_FILE,
            crate::connection::tls::ISSUED_KEY_FILE,
        ] {
            std::fs::write(state.path().join(name), "issued").expect("write");
        }
        assert_eq!(
            beside.unasked_enrolment(&config, None, &[]),
            Ok(None),
            "enrolled already"
        );
        assert_eq!(
            Beside::default().unasked_enrolment(&ClientConfig::default(), None, &[]),
            Ok(None)
        );
    }

    const P12_PASSWORD: &str = "a password of the operator";

    /// A `bootstrap.p12` sealed as the Server seals one, with the PEM of its certificate.
    fn p12_in(dir: &Path) -> String {
        let key = rcgen::KeyPair::generate().expect("key");
        let cert = rcgen::CertificateParams::new(vec!["bootstrap".to_string()])
            .expect("params")
            .self_signed(&key)
            .expect("cert");
        let file =
            fleet_protocol::pkcs12::file::seal(cert.der(), &key.serialize_der(), P12_PASSWORD)
                .expect("sealed");
        std::fs::write(dir.join(BOOTSTRAP_P12_FILE), file).expect("write");
        cert.pem()
    }

    /// The bootstrap PKCS#12 file the questionnaire offers from `[tls] cert_file`, which the
    /// service's account may write, is refused where a link stands at its name, wherever it lies,
    /// and not read; the same path the administrator gave is read through the link, as the CA
    /// file is. A link in the account's directories is refused either way.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[cfg(unix)]
    #[test]
    fn a_link_at_the_offered_bootstrap_p12_is_refused_and_not_read() {
        let account = tempfile::tempdir().expect("account");
        let state = account.path().join("state");
        let elsewhere = tempfile::tempdir().expect("elsewhere");
        let admin = tempfile::tempdir().expect("admin");
        p12_in(elsewhere.path());
        let target = elsewhere.path().join(BOOTSTRAP_P12_FILE);
        let link = admin.path().join("offered.p12");
        std::os::unix::fs::symlink(&target, &link).expect("link");
        let roots = [account.path()];
        let account_dirs = (&roots[..], state.as_path());

        let offered = Offered(vec![link.clone()]);
        let refused = read_pkcs12(&link, &offered, account_dirs).expect_err("a link");
        assert!(refused.contains("offered.p12"), "{refused}");
        assert!(refused.contains("is a link"), "{refused}");

        let typed = read_pkcs12(&link, &Offered::default(), account_dirs)
            .expect("the administrator's link");
        assert_eq!(*typed, std::fs::read(&target).expect("read"));
        let other = Offered(vec![admin.path().join("other.p12")]);
        read_pkcs12(&link, &other, account_dirs).expect("not the offered path");

        let planted = account.path().join("planted.p12");
        std::os::unix::fs::symlink(&target, &planted).expect("link");
        for offered in [Offered::default(), Offered(vec![planted.clone()])] {
            let refused = read_pkcs12(&planted, &offered, account_dirs).expect_err("a link");
            assert!(refused.contains("is a link"), "{refused}");
        }
    }

    /// A bootstrap PKCS#12 file over its bound and a password file over 4 KiB are refused,
    /// naming the file and the bound, before they are read.
    /// Verifies: SEC-client-secrets-kept-close, CLT-service-accounts-sysusers-network
    #[test]
    fn a_bootstrap_p12_or_a_password_file_over_its_bound_is_refused() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = dir.path().join("state");
        let large = dir.path().join("large.p12");
        std::fs::File::create(&large)
            .expect("create")
            .set_len(fleet_protocol::pkcs12::MAX_FILE_BYTES + 1)
            .expect("size");
        let refused =
            read_pkcs12(&large, &Offered::default(), (&[], &state)).expect_err("over the bound");
        assert!(refused.contains("large.p12"), "{refused}");
        let bound = fleet_protocol::pkcs12::MAX_FILE_BYTES.to_string();
        assert!(refused.contains(&bound), "{refused}");

        let password = dir.path().join("password");
        std::fs::write(&password, "a".repeat(4097)).expect("write");
        let refused = read_password_file(&password, "--bootstrap-password-file", &[])
            .expect_err("over the bound");
        assert!(refused.contains("--bootstrap-password-file"), "{refused}");
        assert!(refused.contains("4096"), "{refused}");
    }

    /// A `bootstrap.p12` is found as a bootstrap identity; lying beside a file of the pair,
    /// neither is taken; `--fleet-files` names a directory that must be one
    /// (SEC-enrolment-bootstrap-or-token §25).
    /// Verifies: SEC-enrolment-bootstrap-or-token
    #[test]
    fn a_bootstrap_p12_is_found_alone_and_never_beside_the_pair() {
        let dir = tempfile::tempdir().expect("tempdir");
        p12_in(dir.path());
        let beside = Beside::in_named_dir(dir.path()).expect("a directory");
        assert_eq!(
            beside.bootstrap,
            Some(BootstrapFiles::Pkcs12(dir.path().join(BOOTSTRAP_P12_FILE)))
        );
        assert!(beside.warnings.is_empty(), "{:?}", beside.warnings);
        let defaults = Defaults::of(&ClientConfig::default(), &beside);
        assert_eq!(
            defaults.cert_file,
            Some(
                dir.path()
                    .join(BOOTSTRAP_P12_FILE)
                    .to_string_lossy()
                    .into_owned()
            ),
            "offered as the certificate's default"
        );
        assert_eq!(defaults.key_file, None);

        std::fs::write(dir.path().join(BOOTSTRAP_KEY_FILE), "key").expect("write");
        let both = Beside::in_dir(dir.path(), true);
        assert_eq!(both.bootstrap, None, "the install never guesses");
        assert!(
            both.warnings.iter().any(|w| w.contains(BOOTSTRAP_P12_FILE)),
            "{:?}",
            both.warnings
        );

        // `--endpoint` takes the CA from the directory named, as it would from beside the program.
        std::fs::write(dir.path().join(SERVER_CA_FILE), ca_pem()).expect("write");
        let named = Beside::in_named_dir(dir.path()).expect("a directory");
        let data = tempfile::tempdir().expect("tempdir");
        let written = run_with_endpoint(
            &data.path().join(FILE_NAME),
            "wss://fleet.example.com/v1/opamp",
            true,
            &named,
        )
        .expect("write");
        assert_eq!(
            written.ca_copy(),
            Some(data.path().join(SERVER_CA_FILE).as_path())
        );

        let missing = dir.path().join("no such directory");
        let refused = Beside::in_named_dir(&missing).expect_err("refused");
        assert!(refused.contains("--fleet-files"), "{refused}");
        let a_file = dir.path().join(BOOTSTRAP_KEY_FILE);
        assert!(
            Beside::in_named_dir(&a_file).is_err(),
            "a file is no directory"
        );
    }

    /// Unasked, a `bootstrap.p12` enrols with the password `--bootstrap-password-file` gives, and
    /// fails the install without it, under a password that does not open it, or when the flag has
    /// no file to open (SEC-enrolment-bootstrap-or-token §29).
    /// Verifies: SEC-enrolment-bootstrap-or-token
    #[test]
    fn an_unasked_install_opens_a_bootstrap_p12_with_the_password_file_or_fails() {
        let program = tempfile::tempdir().expect("tempdir");
        let cert_pem = p12_in(program.path());
        let beside = Beside::in_dir(program.path(), true);
        let state = tempfile::tempdir().expect("tempdir");
        let config = ClientConfig {
            endpoint: "wss://fleet.example.com/v1/opamp".to_string(),
            state_dir: state.path().to_path_buf(),
            ..ClientConfig::default()
        };
        let without = beside
            .unasked_enrolment(&config, None, &[])
            .expect_err("no password");
        assert!(without.contains("--bootstrap-password-file"), "{without}");
        let wrong = beside
            .unasked_enrolment(&config, Some("not the password"), &[])
            .expect_err("wrong password");
        assert!(wrong.contains("--bootstrap-password-file"), "{wrong}");
        match beside.unasked_enrolment(&config, Some(P12_PASSWORD), &[]) {
            Ok(Some(Bootstrap::Pkcs12 { file, identity })) => {
                assert_eq!(file, program.path().join(BOOTSTRAP_P12_FILE));
                assert_eq!(
                    identity.cert_pem,
                    cert_pem.replace("\r\n", "\n").into_bytes()
                );
                hivevm_tls::private_key(&identity.key_pem).expect("a key");
            }
            other => panic!("expected the opened file, got {other:?}"),
        }

        let pair_only = tempfile::tempdir().expect("tempdir");
        fleet_files(pair_only.path());
        let refused = Beside::in_dir(pair_only.path(), true)
            .unasked_enrolment(&config, Some(P12_PASSWORD), &[])
            .expect_err("no file to open");
        assert!(refused.contains("--bootstrap-password-file"), "{refused}");

        for name in [
            crate::connection::tls::ISSUED_CERT_FILE,
            crate::connection::tls::ISSUED_KEY_FILE,
        ] {
            std::fs::write(state.path().join(name), "issued").expect("write");
        }
        assert_eq!(
            beside.unasked_enrolment(&config, None, &[]),
            Ok(None),
            "an enrolled Client takes no bootstrap identity, and needs no password"
        );
    }

    /// The password is the file's first line without its line ending; an empty one is refused
    /// (SEC-enrolment-bootstrap-or-token §29). `.p12` and `.pfx` are read as PKCS#12 (clause 8).
    /// Verifies: SEC-enrolment-bootstrap-or-token
    #[test]
    fn a_password_file_gives_its_first_line_and_a_p12_path_is_known_by_its_extension() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("bootstrap.pass");
        for (content, expected) in [
            ("secret password\n", "secret password"),
            ("secret password\r\nsecond line\n", "secret password"),
            ("secret password", "secret password"),
        ] {
            std::fs::write(&file, content).expect("write");
            assert_eq!(
                read_password_file(&file, "--bootstrap-password-file", &[])
                    .expect("read")
                    .as_str(),
                expected
            );
        }
        std::fs::write(&file, "\nsecret").expect("write");
        assert!(
            read_password_file(&file, "--bootstrap-password-file", &[]).is_err(),
            "an empty first line"
        );
        assert!(
            read_password_file(&dir.path().join("none"), "--bootstrap-password-file", &[]).is_err()
        );

        for (path, p12) in [
            ("bootstrap.p12", true),
            ("/x/BOOTSTRAP.PFX", true),
            ("bootstrap.pem", false),
            ("p12", false),
        ] {
            assert_eq!(is_pkcs12_path(Path::new(path)), p12, "{path}");
        }
    }

    /// The answered CA lands beside the configuration under a fixed name, owner-only, and the
    /// rendered file names the copy — so it loads with the original gone.
    /// Verifies: CLT-installed-service-and-layout, SEC-enrolment-bootstrap-or-token
    #[test]
    fn the_answered_ca_is_copied_beside_the_configuration() {
        let from = tempfile::tempdir().expect("tempdir");
        let to = tempfile::tempdir().expect("tempdir");
        let ca = from.path().join("my-ca.pem");
        std::fs::write(&ca, ca_pem()).expect("write");
        let path = to.path().join(FILE_NAME);
        let (copied, answered) = copy_ca_beside(
            Answers {
                ca_file: Some(ca.clone()),
                ..answers()
            },
            &path,
            &[],
            None,
            &Offered::default(),
        )
        .expect("copy");

        let expected = to.path().join(SERVER_CA_FILE);
        assert_eq!(answered.endpoint, answers().endpoint);
        let (copy, held) = answered.ca.expect("a CA was answered");
        assert_eq!(copy, expected);
        // What the run holds is what it wrote.
        assert_eq!(held, std::fs::read(&expected).expect("read the copy"));
        assert_eq!(certificates_in(&expected), certificates_in(&ca));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&expected)
                .expect("metadata")
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }

        drop(from);
        write_new(&path, &render(&copied)).expect("write");
        let loaded = ClientConfig::load(&path).expect("the written file loads");
        assert_eq!(
            loaded.tls.expect("tls").ca_file.as_deref(),
            Some(expected.as_path())
        );
        assert_eq!(
            std::fs::read_dir(to.path()).expect("list").count(),
            2,
            "the configuration and the CA, nothing else"
        );
    }

    /// The default an edit offers for the CA is the copy itself: answering it reads the file
    /// before the copy is written, so it is kept rather than truncated. A copy left by an earlier
    /// answer is replaced by a new one.
    /// Verifies: SEC-enrolment-bootstrap-or-token
    #[test]
    fn a_copy_onto_itself_keeps_the_file_and_an_old_copy_is_replaced() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(FILE_NAME);
        let copy = dir.path().join(SERVER_CA_FILE);
        std::fs::write(&copy, ca_pem()).expect("write");
        let before = certificates_in(&copy);

        copy_ca_beside(
            Answers {
                ca_file: Some(copy.clone()),
                ..answers()
            },
            &path,
            &[],
            None,
            &Offered::default(),
        )
        .expect("copy onto itself");
        assert_eq!(certificates_in(&copy), before);

        let elsewhere = dir.path().join("new-ca.pem");
        std::fs::write(&elsewhere, ca_pem()).expect("write");
        copy_ca_beside(
            Answers {
                ca_file: Some(elsewhere.clone()),
                ..answers()
            },
            &path,
            &[],
            None,
            &Offered::default(),
        )
        .expect("copy");
        assert_eq!(certificates_in(&copy), certificates_in(&elsewhere));
        assert_ne!(certificates_in(&copy), before);
    }

    /// The CA file the questionnaire offers from `[tls] ca_file`, which the service's account may
    /// write, is refused where a link stands at its name, outside the account's directories too,
    /// and nothing is written; the same link the administrator typed is followed and copied.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[cfg(unix)]
    #[test]
    fn a_link_at_the_offered_ca_file_is_refused_and_not_read() {
        let config_dir = tempfile::tempdir().expect("config");
        let admin = tempfile::tempdir().expect("admin");
        let path = config_dir.path().join(FILE_NAME);
        let copy = config_dir.path().join(SERVER_CA_FILE);
        let target = admin.path().join("real-ca.pem");
        std::fs::write(&target, ca_pem()).expect("ca");
        let link = admin.path().join("ca.pem");
        std::os::unix::fs::symlink(&target, &link).expect("link");
        let answered = || Answers {
            ca_file: Some(link.clone()),
            ..answers()
        };
        let file: ClientConfig =
            toml::from_str(&format!("[tls]\nca_file = \"{}\"\n", link.display())).expect("config");

        let refused = copy_ca_beside(answered(), &path, &[], None, &Offered::of(&file))
            .expect_err("a link at the offered CA");
        assert!(refused.contains("is a link"), "{refused}");
        assert!(!copy.exists(), "nothing is written");

        copy_ca_beside(answered(), &path, &[], None, &Offered::default())
            .expect("the administrator's link is followed");
        assert!(copy.exists());
    }

    /// `service config` runs as root and hands the copy to the service's account, which may have
    /// put a link where the file names its CA: a file that holds no certificate is refused before
    /// anything is written, and what a certificate file holds beside its certificates is not
    /// copied.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[test]
    fn only_certificates_are_copied() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(FILE_NAME);
        let copy = dir.path().join(SERVER_CA_FILE);
        let secret = dir.path().join("secret");
        std::fs::write(&secret, "root:$6$secret:19000:0:99999:7:::\n").expect("write");
        let refused = copy_ca_beside(
            Answers {
                ca_file: Some(secret.clone()),
                ..answers()
            },
            &path,
            &[],
            None,
            &Offered::default(),
        )
        .expect_err("refused");
        assert!(
            !refused.contains("root:"),
            "the refusal repeats nothing: {refused}"
        );
        assert!(!copy.exists(), "nothing is written");

        let key = rcgen::KeyPair::generate().expect("key");
        let mixed = dir.path().join("mixed.pem");
        std::fs::write(
            &mixed,
            format!("{}secret\n{}", ca_pem(), key.serialize_pem()),
        )
        .expect("write");
        copy_ca_beside(
            Answers {
                ca_file: Some(mixed),
                ..answers()
            },
            &path,
            &[],
            None,
            &Offered::default(),
        )
        .expect("copy");
        let copied = std::fs::read_to_string(&copy).expect("read");
        assert!(copied.contains("BEGIN CERTIFICATE"), "{copied}");
        assert!(!copied.contains("PRIVATE KEY"), "the key is not copied");
        assert!(!copied.contains("secret"), "nor the text beside it");
    }

    /// The answered CA — on a re-run the copy an earlier answer left in the data root — is read
    /// through no link the service's account placed there: a link at the copy is refused, though
    /// it leads to a file of certificates, and nothing is written.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[cfg(unix)]
    #[test]
    fn a_link_at_the_ca_copy_is_not_followed_by_the_answer() {
        let data = tempfile::tempdir().expect("data");
        let elsewhere = tempfile::tempdir().expect("elsewhere");
        let theirs = elsewhere.path().join("theirs.pem");
        std::fs::write(&theirs, ca_pem()).expect("theirs");
        let copy = data.path().join(SERVER_CA_FILE);
        std::os::unix::fs::symlink(&theirs, &copy).expect("link at the copy");

        let refused = copy_ca_beside(
            Answers {
                ca_file: Some(copy.clone()),
                ..answers()
            },
            &data.path().join(FILE_NAME),
            &[data.path()],
            None,
            &Offered::default(),
        )
        .expect_err("a link at the copy");
        assert!(refused.contains("is a link"), "{refused}");
        assert!(std::fs::symlink_metadata(&copy)
            .expect("still there")
            .is_symlink());
    }

    #[cfg(unix)]
    #[test]
    fn a_fifo_at_the_ca_file_is_refused_without_waiting_for_a_writer() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(FILE_NAME);
        let fifo = dir.path().join("planted.pem");
        let name = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).expect("name");
        // SAFETY: `name` is a valid NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0, "mkfifo");
        let link = dir.path().join("link.pem");
        std::os::unix::fs::symlink(&fifo, &link).expect("symlink");
        for named in [fifo, link] {
            let (done, wait) = std::sync::mpsc::channel();
            let answers = Answers {
                ca_file: Some(named.clone()),
                ..answers()
            };
            let at = path.clone();
            std::thread::spawn(move || {
                done.send(copy_ca_beside(answers, &at, &[], None, &Offered::default()).err())
            });
            let refused = wait
                .recv_timeout(std::time::Duration::from_secs(10))
                .unwrap_or_else(|_| panic!("{} held the copy up", named.display()))
                .expect("refused");
            assert!(refused.contains("not a regular file"), "{refused}");
        }
    }

    /// A configuration is replaced in its held directory, owner-only and synced, and a link the
    /// service's account put at the temporary name is replaced, never written through.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[cfg(unix)]
    #[test]
    fn a_replaced_configuration_is_written_through_no_link() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().expect("tempdir");
        let outside = tempfile::tempdir().expect("outside");
        let path = dir.path().join(FILE_NAME);
        std::fs::write(&path, "name = \"old\"\n").expect("write");
        let victim = outside.path().join("victim");
        std::fs::write(&victim, "untouched").expect("victim");
        std::fs::set_permissions(&victim, std::fs::Permissions::from_mode(0o644)).expect("mode");
        std::os::unix::fs::symlink(&victim, dir.path().join(format!("{FILE_NAME}~")))
            .expect("plant");

        replace(&path, "name = \"new\"\n").expect("replaced");

        assert_eq!(std::fs::read_to_string(&victim).expect("read"), "untouched");
        let mode = victim.metadata().expect("meta").permissions().mode() & 0o777;
        assert_eq!(mode, 0o644, "the victim keeps its mode");
        assert_eq!(
            std::fs::read_to_string(&path).expect("read"),
            "name = \"new\"\n"
        );
        let mode = path.metadata().expect("meta").permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    /// An edit changes the keys the questionnaire asked about and nothing else: the operator's
    /// comments, a `[[supervisor]]` block, the self-update consent and a key not asked about stay
    /// byte for byte (CLT-installed-service-and-layout §24).
    /// Verifies: CLT-installed-service-and-layout
    #[test]
    fn an_edit_changes_the_asked_keys_and_keeps_the_rest() {
        let before = "# my notes\n\
                      endpoint = \"wss://old.example/v1/opamp\"\n\
                      name = \"old\"\n\
                      heartbeat_interval_secs = 15 # tuned\n\
                      \n\
                      [tls]\n\
                      cert_file = \"/etc/boot.pem\"\n\
                      key_file = \"/etc/boot-key.pem\"\n\
                      \n\
                      [packages]\n\
                      self_update = false\n\
                      verification_key = \"aa\"\n\
                      \n\
                      [[supervisor]]\n\
                      name = \"collector\"\n\
                      kind = \"opentelemetry-collector\"\n";
        let after = edit(
            before,
            &Answers {
                endpoint: "wss://new.example/v1/opamp".to_string(),
                name: "new".to_string(),
                ca_file: Some(PathBuf::from("/data/server-ca.pem")),
                verification_key: None,
                self_update: true,
                proxy: None,
                enrolment: None,
            },
        )
        .expect("edit");

        for kept in [
            "# my notes\n",
            "heartbeat_interval_secs = 15 # tuned\n",
            "cert_file = \"/etc/boot.pem\"\n",
            "self_update = false\n",
            "[[supervisor]]\nname = \"collector\"\nkind = \"opentelemetry-collector\"\n",
        ] {
            assert!(after.contains(kept), "{kept:?} lost from:\n{after}");
        }
        let doc: toml::Table = toml::from_str(&after).expect("still TOML");
        assert_eq!(doc["endpoint"].as_str(), Some("wss://new.example/v1/opamp"));
        assert_eq!(doc["name"].as_str(), Some("new"));
        assert_eq!(doc["tls"]["ca_file"].as_str(), Some("/data/server-ca.pem"));
        assert!(
            doc["packages"].get("verification_key").is_none(),
            "a removed key is removed"
        );
        assert_eq!(
            doc["packages"]["self_update"].as_bool(),
            Some(false),
            "the consent the file states is not the questionnaire's to change"
        );
    }

    /// An edit of a file that has no `[tls]` or `[packages]` yet adds them as tables, and the
    /// file still loads — the top-level keys stay top-level.
    /// Verifies: CLT-installed-service-and-layout
    #[test]
    fn an_edit_adds_what_the_file_did_not_have_and_it_loads() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(FILE_NAME);
        let given = Answers {
            ca_file: Some(PathBuf::from("/data/server-ca.pem")),
            verification_key: Some(hex::encode([7u8; 32])),
            ..answers()
        };
        let edited = edit("[logging]\nenabled = true\n", &given).expect("edit");
        write_new(&path, &edited).expect("write");
        let loaded = ClientConfig::load(&path).expect("the edited file loads");
        assert_eq!(loaded.endpoint, given.endpoint);
        assert_eq!(loaded.name, given.name);
        assert_eq!(loaded.package_key(), Some(&[7u8; 32][..]));
        assert_eq!(
            loaded.tls.expect("tls").ca_file,
            Some(PathBuf::from("/data/server-ca.pem"))
        );
    }

    /// Every question offers what the file holds; a fresh host gets the loader's defaults, which
    /// suggest an endpoint and a name and no file or key (CLT-installed-service-and-layout §24).
    /// Verifies: CLT-installed-service-and-layout, SEC-enrolment-bootstrap-or-token
    #[test]
    fn the_defaults_are_what_the_file_holds() {
        let fresh = Defaults::of(&ClientConfig::default(), &Beside::default());
        assert_eq!(fresh.endpoint, ClientConfig::default().endpoint);
        assert_eq!(
            (
                fresh.ca_file,
                fresh.cert_file,
                fresh.key_file,
                fresh.verification_key
            ),
            (None, None, None, None)
        );
        assert_eq!(
            fresh.offered,
            Offered::default(),
            "nothing is offered from no file"
        );

        let held: ClientConfig = toml::from_str(
            "endpoint = \"wss://fleet.example/v1/opamp\"\n\
             name = \"web-01\"\n\
             [tls]\n\
             ca_file = \"/d/server-ca.pem\"\n\
             cert_file = \"/d/boot.pem\"\n\
             key_file = \"/d/boot-key.pem\"\n\
             [packages]\n\
             verification_key = \"abcd\"\n",
        )
        .expect("config");
        assert_eq!(
            Defaults::of(&held, &Beside::default()),
            Defaults {
                endpoint: "wss://fleet.example/v1/opamp".to_string(),
                name: "web-01".to_string(),
                ca_file: Some("/d/server-ca.pem".to_string()),
                cert_file: Some("/d/boot.pem".to_string()),
                key_file: Some("/d/boot-key.pem".to_string()),
                verification_key: Some("abcd".to_string()),
                offered: Offered(
                    ["/d/server-ca.pem", "/d/boot.pem", "/d/boot-key.pem"]
                        .map(PathBuf::from)
                        .to_vec()
                ),
            }
        );
    }

    /// The bootstrap pair is asked for while the state directory holds no issued certificate, and
    /// not after — a bootstrap certificate the file names does not count as enrolled, the issued
    /// pair alone does (SEC-enrolment-bootstrap-or-token §27). `ask` reads exactly this predicate.
    /// Verifies: CLT-installed-service-and-layout, SEC-enrolment-bootstrap-or-token
    #[test]
    fn the_bootstrap_pair_is_asked_only_before_enrolment() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut config: ClientConfig =
            toml::from_str("[tls]\ncert_file = \"/d/boot.pem\"\nkey_file = \"/d/boot-key.pem\"\n")
                .expect("config");
        config.state_dir = dir.path().to_path_buf();
        assert!(!config.is_enrolled(), "a bootstrap pair is no membership");

        std::fs::write(
            dir.path().join(crate::connection::tls::ISSUED_CERT_FILE),
            "c",
        )
        .expect("write");
        assert!(
            !config.is_enrolled(),
            "a certificate without its key is not one"
        );

        std::fs::write(
            dir.path().join(crate::connection::tls::ISSUED_KEY_FILE),
            "k",
        )
        .expect("write");
        assert!(config.is_enrolled());
    }

    /// Verifies: CLT-installed-service-and-layout, SEC-enrolment-bootstrap-or-token
    #[test]
    fn an_endpoint_is_validated_by_the_loaders_own_rule() {
        assert!(validate_endpoint("wss://fleet.example.com/v1/opamp").is_ok());
        assert!(validate_endpoint("  http://127.0.0.1:4320/v1/opamp  ").is_ok());
        let err = validate_endpoint("fleet.example.com").expect_err("no scheme");
        assert!(err.contains("must start with"), "{err}");
    }

    /// Verifies: SEC-enrolment-bootstrap-or-token, CLT-installed-service-and-layout
    #[test]
    fn the_server_ca_is_asked_for_where_tls_applies() {
        assert!(is_tls_endpoint("wss://x/v1/opamp"));
        assert!(is_tls_endpoint("https://x/v1/opamp"));
        assert!(!is_tls_endpoint("ws://x/v1/opamp"));
        assert!(!is_tls_endpoint("http://x/v1/opamp"));
    }

    /// The proxy options of an install, with Basic: the administrator's password file.
    fn given_proxy(password_file: &Path) -> ProxyAnswer {
        ProxyAnswer {
            url: "http://127.0.0.1:3128".to_string(),
            no_proxy: vec!["fleet.lan".to_string(), "10.0.0.0/8".to_string()],
            basic: Some(("fleet".to_string(), password_file.to_path_buf())),
        }
    }

    /// `--proxy`, `--no-proxy`, `--proxy-username` and `--proxy-password-file` land as `[proxy]`
    /// in the file an install creates. The password file's first line is copied beside it,
    /// owner-only, `password_file` names the copy, and the file given is left as it is. The
    /// password is held for the enrolment, which goes through the proxy with Basic, and the file
    /// written holds no password (CLT-proxy-tunnel-in-fleet-transport §10).
    /// Verifies: CLT-proxy-tunnel-in-fleet-transport
    #[test]
    fn an_endpoint_install_writes_the_proxy_and_copies_its_password_file() {
        let admin = tempfile::tempdir().expect("admin");
        let data = tempfile::tempdir().expect("data");
        let password_file = admin.path().join("proxy.pass");
        std::fs::write(&password_file, "pr0xy-pw\r\nsecond line\n").expect("write");
        let path = data.path().join(FILE_NAME);

        let written = run_given(
            &path,
            "wss://fleet.example.com/v1/opamp",
            true,
            Some(&given_proxy(&password_file)),
            None,
            &Beside::default(),
            data.path(),
            &[data.path()],
        )
        .expect("write");

        let copy = data.path().join(PROXY_PASSWORD_FILE);
        assert_eq!(written.proxy_password_copy.as_deref(), Some(copy.as_path()));
        assert_eq!(written.copies(), [copy.as_path()]);
        assert_eq!(
            std::fs::read_to_string(&copy).expect("the copy"),
            "pr0xy-pw\n"
        );
        assert_eq!(
            std::fs::read_to_string(&password_file).expect("the file given"),
            "pr0xy-pw\r\nsecond line\n",
            "the file given is left as it is"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&copy).expect("meta").permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "readable by its owner alone");
        }

        let text = std::fs::read_to_string(&path).expect("read back");
        assert!(!text.contains("pr0xy-pw"), "{text}");
        let mut loaded = ClientConfig::load(&path).expect("the written file loads");
        let section = loaded.proxy.as_ref().expect("[proxy]");
        assert_eq!(section.username.as_deref(), Some("fleet"));
        assert_eq!(section.password_file.as_deref(), Some(copy.as_path()));
        assert_eq!(
            section.no_proxy.as_deref(),
            Some(&["fleet.lan".to_string(), "10.0.0.0/8".to_string()][..])
        );
        let proxy = loaded.http_proxy().expect("the proxy");
        assert_eq!(proxy.to_string(), "http://127.0.0.1:3128");
        assert!(
            !proxy.tunnels("wss://fleet.lan/v1/opamp"),
            "the list is written"
        );
        assert!(proxy.tunnels("wss://fleet.example.com/v1/opamp"));
        loaded
            .read_proxy_password()
            .expect("the running Client reads the copy");
        assert!(loaded.http_proxy().expect("the proxy").authenticates());

        let held = written.proxy.expect("the answered proxy");
        assert_eq!(held.password_file.as_deref(), Some(copy.as_path()));
        let held_proxy = held.url.as_ref().expect("the proxy");
        assert!(held_proxy.authenticates(), "the enrolment sends Basic");
        assert!(!held_proxy.tunnels("wss://fleet.lan/v1/opamp"));
    }

    /// Without Basic, the file holds `url` and `no_proxy` alone, and nothing is copied.
    /// Verifies: CLT-proxy-tunnel-in-fleet-transport
    #[test]
    fn an_endpoint_install_writes_a_proxy_without_basic_and_copies_nothing() {
        let data = tempfile::tempdir().expect("data");
        let path = data.path().join(FILE_NAME);
        let written = run_given(
            &path,
            "wss://fleet.example.com/v1/opamp",
            true,
            Some(&ProxyAnswer {
                url: "http://proxy.corp:3128".to_string(),
                no_proxy: Vec::new(),
                basic: None,
            }),
            None,
            &Beside::default(),
            data.path(),
            &[],
        )
        .expect("write");
        assert!(written.copies().is_empty());
        assert!(!data.path().join(PROXY_PASSWORD_FILE).exists());
        let loaded = ClientConfig::load(&path).expect("loads");
        let section = loaded.proxy.as_ref().expect("[proxy]");
        assert_eq!(section.no_proxy, None);
        assert_eq!(section.username, None);
        assert_eq!(
            loaded.http_proxy().map(ToString::to_string).as_deref(),
            Some("http://proxy.corp:3128")
        );
    }

    /// An existing configuration is kept byte for byte with the proxy options, as with
    /// `--endpoint`: nothing is copied, and the password file is not even read
    /// (CLT-proxy-tunnel-in-fleet-transport §10).
    /// Verifies: CLT-proxy-tunnel-in-fleet-transport
    #[test]
    fn a_kept_configuration_takes_none_of_the_proxy_options() {
        let data = tempfile::tempdir().expect("data");
        let path = data.path().join(FILE_NAME);
        let before = "endpoint = \"wss://kept.example/v1/opamp\"\n# mine\n";
        std::fs::write(&path, before).expect("write");
        let written = run_given(
            &path,
            "wss://kept.example/v1/opamp",
            true,
            Some(&given_proxy(&data.path().join("missing.pass"))),
            None,
            &Beside::default(),
            data.path(),
            &[data.path()],
        )
        .expect("a kept file is no error");
        assert_eq!(std::fs::read_to_string(&path).expect("read"), before);
        assert!(written.proxy.is_none() && written.copies().is_empty());
        assert!(!data.path().join(PROXY_PASSWORD_FILE).exists());
    }

    /// Proxy options the loader would refuse fail the install before anything is written, naming
    /// the key: a URL of another form, a bad no-proxy entry, Basic to a proxy off the loopback,
    /// and a password file that does not hold one.
    /// Verifies: CLT-proxy-tunnel-in-fleet-transport
    #[test]
    fn proxy_options_the_loader_refuses_fail_before_anything_is_written() {
        let admin = tempfile::tempdir().expect("admin");
        let password_file = admin.path().join("proxy.pass");
        std::fs::write(&password_file, "pr0xy-pw\n").expect("write");
        let empty = admin.path().join("empty.pass");
        std::fs::write(&empty, "\n").expect("write");
        let cases = [
            (
                ProxyAnswer {
                    url: "https://127.0.0.1:3128".to_string(),
                    ..given_proxy(&password_file)
                },
                "[proxy] url",
            ),
            (
                ProxyAnswer {
                    no_proxy: vec!["*.corp".to_string()],
                    ..given_proxy(&password_file)
                },
                "[proxy] no_proxy",
            ),
            (
                ProxyAnswer {
                    url: "http://proxy.corp:3128".to_string(),
                    ..given_proxy(&password_file)
                },
                "[proxy] username",
            ),
            (given_proxy(&empty), "--proxy-password-file"),
            (
                given_proxy(&admin.path().join("missing.pass")),
                "--proxy-password-file",
            ),
        ];
        for (proxy, named) in cases {
            let data = tempfile::tempdir().expect("data");
            let path = data.path().join(FILE_NAME);
            let err = run_given(
                &path,
                "wss://fleet.example.com/v1/opamp",
                true,
                Some(&proxy),
                None,
                &Beside::default(),
                data.path(),
                &[],
            )
            .expect_err("refused");
            assert!(err.contains(named), "{proxy:?}: {err}");
            assert!(!err.contains("pr0xy-pw"), "{err}");
            assert_eq!(
                std::fs::read_dir(data.path()).expect("list").count(),
                0,
                "{proxy:?}: nothing written"
            );
        }
    }

    /// `[proxy]` renders and loads as answered, and an edit sets `url` and `no_proxy`, keeps
    /// Basic as the file holds it, keeps everything else, and removes the section where no proxy
    /// is answered (CLT-proxy-tunnel-in-fleet-transport §10).
    /// Verifies: CLT-proxy-tunnel-in-fleet-transport
    #[test]
    fn the_proxy_is_rendered_and_edited_and_loads() {
        let rendered = render(&Answers {
            proxy: Some(ProxyAnswer {
                url: "http://[::1]:3128".to_string(),
                no_proxy: vec![".corp.example".to_string()],
                basic: Some(("fleet".to_string(), PathBuf::from("/d/proxy-password"))),
            }),
            ..answers()
        });
        let loaded: ClientConfig = toml::from_str(&rendered).expect("parses");
        let loaded = loaded
            .checked(Path::new("rendered"), true, crate::error::with_causes)
            .expect("checks");
        assert_eq!(
            loaded.http_proxy().map(ToString::to_string).as_deref(),
            Some("http://[::1]:3128")
        );
        assert!(!loaded
            .http_proxy()
            .expect("proxy")
            .tunnels("wss://gw.corp.example/v1/opamp"));
        assert!(!render(&answers()).contains("[proxy]"));

        let before = "endpoint = \"wss://fleet.example.com/v1/opamp\"\n\
                      name = \"host-01\"\n\
                      # the relay on this host\n\
                      [proxy]\n\
                      url = \"http://127.0.0.1:3128\"\n\
                      no_proxy = [\"old.lan\"]\n\
                      username = \"fleet\"\n\
                      password_file = \"/d/proxy-password\"\n";
        let current: ClientConfig = toml::from_str(before).expect("parses");
        let offered = ProxyDefaults::of(&current);
        assert_eq!(
            offered,
            ProxyDefaults {
                url: Some("http://127.0.0.1:3128".to_string()),
                no_proxy: Some("old.lan".to_string()),
                basic: Some(("fleet".to_string(), PathBuf::from("/d/proxy-password"))),
            },
            "each question offers what the file holds"
        );
        assert_eq!(
            ProxyDefaults::of(&ClientConfig::default()),
            ProxyDefaults::default()
        );

        let after = edit(
            before,
            &Answers {
                proxy: Some(ProxyAnswer {
                    url: "http://127.0.0.2:8080".to_string(),
                    no_proxy: no_proxy_list(" new.lan , 10.0.0.0/8"),
                    basic: offered.basic.clone(),
                }),
                ..answers()
            },
        )
        .expect("edit");
        assert!(after.contains("# the relay on this host"), "{after}");
        let edited: ClientConfig = toml::from_str(&after).expect("parses");
        let section = edited.proxy.as_ref().expect("[proxy]");
        assert_eq!(
            section.no_proxy.as_deref(),
            Some(&["new.lan".to_string(), "10.0.0.0/8".to_string()][..])
        );
        assert_eq!(section.username.as_deref(), Some("fleet"));
        assert_eq!(
            section.password_file.as_deref(),
            Some(Path::new("/d/proxy-password"))
        );
        assert_eq!(
            edited
                .checked(Path::new("edited"), true, crate::error::with_causes)
                .expect("checks")
                .http_proxy()
                .map(ToString::to_string)
                .as_deref(),
            Some("http://127.0.0.2:8080")
        );

        let cleared = edit(
            before,
            &Answers {
                proxy: Some(ProxyAnswer {
                    url: "http://127.0.0.1:3128".to_string(),
                    no_proxy: no_proxy_list("-"),
                    basic: None,
                }),
                ..answers()
            },
        )
        .expect("edit");
        let cleared: ClientConfig = toml::from_str(&cleared).expect("parses");
        let section = cleared.proxy.as_ref().expect("[proxy]");
        assert_eq!(
            (section.no_proxy.as_ref(), section.username.as_ref()),
            (None, None)
        );

        let removed = edit(before, &answers()).expect("edit");
        assert!(!removed.contains("[proxy]"), "{removed}");
        let added = edit(
            "endpoint = \"wss://x/v1/opamp\"\n",
            &Answers {
                proxy: Some(ProxyAnswer {
                    url: "http://proxy.corp:3128".to_string(),
                    no_proxy: Vec::new(),
                    basic: None,
                }),
                ..answers()
            },
        )
        .expect("edit");
        let added: ClientConfig = toml::from_str(&added).expect("parses");
        assert!(added
            .checked(Path::new("added"), true, crate::error::with_causes)
            .expect("checks")
            .http_proxy()
            .is_some());
    }

    /// A no-proxy answer is a comma-separated list, each entry trimmed; empty or `-` is none.
    #[test]
    fn a_no_proxy_answer_is_a_comma_separated_list() {
        assert_eq!(
            no_proxy_list("a.lan, .corp ,10.0.0.0/8"),
            ["a.lan", ".corp", "10.0.0.0/8"]
        );
        assert!(no_proxy_list("").is_empty());
        assert!(no_proxy_list(" - ").is_empty());
    }

    /// The copy of the password file lies in the data root wherever the configuration lies, and a
    /// configuration that cannot be created leaves no copy behind
    /// (CLT-proxy-tunnel-in-fleet-transport §10).
    /// Verifies: CLT-proxy-tunnel-in-fleet-transport
    #[test]
    fn the_copy_lies_in_the_data_root_and_goes_with_a_failed_write() {
        let admin = tempfile::tempdir().expect("admin");
        let data = tempfile::tempdir().expect("data");
        let elsewhere = tempfile::tempdir().expect("elsewhere");
        let password_file = admin.path().join("proxy.pass");
        std::fs::write(&password_file, "pr0xy-pw\n").expect("write");
        let path = elsewhere.path().join(FILE_NAME);
        let written = run_given(
            &path,
            "wss://fleet.example.com/v1/opamp",
            true,
            Some(&given_proxy(&password_file)),
            None,
            &Beside::default(),
            data.path(),
            &[data.path()],
        )
        .expect("write");
        let copy = data.path().join(PROXY_PASSWORD_FILE);
        assert_eq!(written.proxy_password_copy.as_deref(), Some(copy.as_path()));
        assert!(!elsewhere.path().join(PROXY_PASSWORD_FILE).exists());
        let loaded = ClientConfig::load(&path).expect("loads");
        assert_eq!(
            loaded
                .proxy
                .and_then(|proxy| proxy.password_file)
                .as_deref(),
            Some(copy.as_path())
        );

        let data = tempfile::tempdir().expect("data");
        let not_a_dir = elsewhere.path().join("not-a-directory");
        std::fs::write(&not_a_dir, "").expect("write");
        let err = run_given(
            &not_a_dir.join(FILE_NAME),
            "wss://fleet.example.com/v1/opamp",
            true,
            Some(&given_proxy(&password_file)),
            None,
            &Beside::default(),
            data.path(),
            &[data.path()],
        )
        .expect_err("the file cannot be created");
        assert!(!err.contains("pr0xy-pw"), "{err}");
        assert!(
            !data.path().join(PROXY_PASSWORD_FILE).exists(),
            "the copy is gone with the failed write"
        );
    }

    /// An edit that removes `[proxy]` deletes the copy an install wrote into a root; one that keeps
    /// Basic, and a password file the install did not write, are left alone
    /// (CLT-proxy-tunnel-in-fleet-transport §10).
    /// Verifies: CLT-proxy-tunnel-in-fleet-transport
    #[test]
    fn an_edit_without_the_proxy_deletes_the_installs_copy() {
        let data = tempfile::tempdir().expect("data");
        let copy = data.path().join(PROXY_PASSWORD_FILE);
        let current = |file: &Path| -> ClientConfig {
            toml::from_str(&format!(
                "[proxy]\nurl = \"http://127.0.0.1:3128\"\nusername = \"fleet\"\n\
                 password_file = {:?}\n",
                file.display().to_string()
            ))
            .expect("parses")
        };
        let keeping = Answers {
            proxy: Some(ProxyAnswer {
                url: "http://127.0.0.1:3128".to_string(),
                no_proxy: Vec::new(),
                basic: Some(("fleet".to_string(), copy.clone())),
            }),
            ..answers()
        };
        std::fs::write(&copy, "pr0xy-pw\n").expect("write");
        assert_eq!(
            forget_proxy_password(&current(&copy), &keeping, &[data.path()]).expect("kept"),
            None
        );
        assert!(copy.exists());
        let other = data.path().join("mine.pass");
        std::fs::write(&other, "pr0xy-pw\n").expect("write");
        assert_eq!(
            forget_proxy_password(&current(&other), &answers(), &[data.path()]).expect("left"),
            None
        );
        assert!(other.exists(), "a file the install did not write");
        assert_eq!(
            forget_proxy_password(&current(&copy), &answers(), &[data.path()]).expect("deleted"),
            Some(copy.clone())
        );
        assert!(!copy.exists());
    }

    /// The running Client reads a password file with a UTF-8 byte order mark as `install.ps1`
    /// and the install read it: without the mark (CLT-proxy-tunnel-in-fleet-transport §10).
    /// Verifies: CLT-proxy-tunnel-in-fleet-transport
    #[test]
    fn the_running_client_reads_the_password_without_a_byte_order_mark() {
        let dir = tempfile::tempdir().expect("dir");
        let password = dir.path().join("proxy.pass");
        std::fs::write(&password, "\u{feff}pr0xy-pw\r\n").expect("write");
        let path = dir.path().join(FILE_NAME);
        std::fs::write(
            &path,
            format!(
                "[proxy]\nurl = \"http://127.0.0.1:3128\"\nusername = \"fleet\"\n\
                 password_file = {:?}\n",
                password.display().to_string()
            ),
        )
        .expect("write");
        let mut loaded = ClientConfig::load(&path).expect("loads");
        loaded.read_proxy_password().expect("read");
        let held = loaded.proxy.and_then(|proxy| proxy.password).expect("held");
        assert_eq!(&**held, "pr0xy-pw");
    }

    /// `service install --endpoint` with an enrolment answer writes `[enrolment]` naming the
    /// enrolment listener and the copy in the state directory, and the file loads, needing no
    /// pair; a kept file takes none of it. Neither reads a token (SEC-enrolment-bootstrap-or-token
    /// §31).
    /// Verifies: SEC-enrolment-bootstrap-or-token
    #[test]
    fn an_endpoint_install_writes_the_enrolment_and_a_kept_file_takes_none() {
        let data = tempfile::tempdir().expect("data");
        let path = data.path().join(FILE_NAME);
        let state = data.path().join("state");
        let enrolment =
            EnrolmentAnswer::in_state_dir(" wss://fleet.example.com:4322/v1/opamp ", &state)
                .expect("a TLS enrolment listener");
        let written = run_given(
            &path,
            "wss://fleet.example.com/v1/opamp",
            true,
            None,
            Some(&enrolment),
            &Beside::default(),
            data.path(),
            &[data.path()],
        )
        .expect("written");
        assert!(
            written.enrolment_token.is_none(),
            "run_given reads no token"
        );
        let loaded = ClientConfig::load(&path).expect("loads");
        assert_eq!(
            loaded.enrolment_token_file(),
            Some(state.join(crate::config::ENROLMENT_TOKEN_FILE).as_path())
        );
        assert_eq!(
            loaded
                .enrolment
                .as_ref()
                .and_then(|e| e.endpoint.as_deref()),
            Some("wss://fleet.example.com:4322/v1/opamp")
        );
        loaded
            .check_admission()
            .expect("the token stands in for a pair");

        let before = std::fs::read_to_string(&path).expect("read");
        let kept = run_given(
            &path,
            "wss://fleet.example.com/v1/opamp",
            true,
            None,
            Some(&enrolment),
            &Beside::default(),
            data.path(),
            &[data.path()],
        )
        .expect("a kept file is no error");
        assert_eq!(std::fs::read_to_string(&path).expect("read"), before);
        assert!(kept.answered.is_none());
    }

    /// An enrolment listener in plaintext off the loopback is refused before anything is written,
    /// naming `[enrolment] endpoint`; on a loopback literal it is taken
    /// (SEC-enrolment-bootstrap-or-token §31).
    /// Verifies: SEC-enrolment-bootstrap-or-token
    #[test]
    fn a_plaintext_enrolment_endpoint_off_the_loopback_is_refused_naming_the_key() {
        let state = Path::new("/var/lib/opamp-fleet/state");
        for refused in [
            "ws://192.0.2.7:4322/v1/opamp",
            "http://localhost:4322/v1/opamp",
            "ftp://fleet.example/v1/opamp",
        ] {
            let err = EnrolmentAnswer::in_state_dir(refused, state).expect_err(refused);
            assert!(err.contains("[enrolment] endpoint"), "{refused}: {err}");
        }
        EnrolmentAnswer::in_state_dir("ws://127.0.0.1:4322/v1/opamp", state)
            .expect("plaintext on the loopback literal");
    }

    /// The questionnaire's token answer is written into an existing file and taken back out: an
    /// edit with it sets `[enrolment]` and drops a hand-written bootstrap pair, the CA kept; an
    /// edit without it removes the section and deletes the copy in the state directory, never a
    /// file elsewhere. The way in is chosen by its word (SEC-enrolment-bootstrap-or-token §31).
    /// Verifies: SEC-enrolment-bootstrap-or-token
    #[test]
    fn the_questionnaire_writes_the_token_answer_and_takes_it_back() {
        assert_eq!(is_way_in(" Token "), Some(true));
        assert_eq!(is_way_in("certificate"), Some(false));
        assert_eq!(is_way_in("p12"), None);

        let data = tempfile::tempdir().expect("data");
        let state = data.path().join("state");
        std::fs::create_dir_all(&state).expect("state");
        let path = data.path().join(FILE_NAME);
        std::fs::write(
            &path,
            "endpoint = \"wss://fleet.example.com/v1/opamp\"\n# mine\n[tls]\n\
             ca_file = \"/data/server-ca.pem\"\ncert_file = \"b.pem\"\nkey_file = \"b-key.pem\"\n",
        )
        .expect("write");
        let enrolment =
            EnrolmentAnswer::in_state_dir("wss://fleet.example.com:4322/v1/opamp", &state)
                .expect("answer");
        let with = Answers {
            ca_file: Some(PathBuf::from("/data/server-ca.pem")),
            enrolment: Some(enrolment.clone()),
            ..answers()
        };
        let edited = edit(&std::fs::read_to_string(&path).expect("read"), &with).expect("edit");
        assert!(edited.contains("# mine"), "{edited}");
        std::fs::write(&path, &edited).expect("write");
        let loaded = ClientConfig::load(&path).expect("loads with the token alone");
        assert_eq!(
            loaded.enrolment_token_file(),
            Some(enrolment.token_file.as_path())
        );
        let tls = loaded.tls.as_ref().expect("[tls]");
        assert!(
            tls.cert_file.is_none() && tls.key_file.is_none(),
            "{edited}"
        );
        assert_eq!(
            tls.ca_file.as_deref(),
            Some(Path::new("/data/server-ca.pem"))
        );

        std::fs::write(&enrolment.token_file, "ofe1.aWQ.c2VjcmV0\n").expect("the copy");
        let without = Answers {
            enrolment: None,
            ..with.clone()
        };
        assert!(!edit(&edited, &without)
            .expect("edit")
            .contains("[enrolment]"));
        assert_eq!(
            forget_enrolment_token(&loaded, &with, &state).expect("kept"),
            None,
            "an answer that keeps the copy keeps it"
        );
        assert_eq!(
            forget_enrolment_token(&loaded, &without, &state).expect("deleted"),
            Some(enrolment.token_file.clone())
        );
        assert!(!enrolment.token_file.exists());

        let elsewhere = data.path().join("token");
        std::fs::write(&elsewhere, "ofe1.aWQ.c2VjcmV0\n").expect("write");
        let named_elsewhere = ClientConfig {
            enrolment: Some(crate::config::EnrolmentConfig {
                token_file: Some(elsewhere.clone()),
                endpoint: Some(enrolment.endpoint.clone()),
                token: None,
            }),
            ..ClientConfig::default()
        };
        assert_eq!(
            forget_enrolment_token(&named_elsewhere, &without, &state).expect("left"),
            None
        );
        assert!(elsewhere.exists(), "a file the install did not write stays");
    }

    /// The install reads the token file given once, its first line alone, held locked; a file
    /// over 256 bytes, one that holds no token, and a link at a file the configuration offered
    /// are refused, naming the flag and never the token (SEC-enrolment-bootstrap-or-token §31,
    /// CLT-service-accounts-sysusers-network §11).
    /// Verifies: SEC-enrolment-bootstrap-or-token
    #[test]
    fn the_install_reads_the_token_file_once_bounded_and_through_no_offered_link() {
        let dir = tempfile::tempdir().expect("dir");
        let file = dir.path().join("token");
        let read = |path: &Path, named| {
            read_enrolment_token(path, "--enrolment-token-file", (&[], None), named)
        };
        std::fs::write(&file, "ofe1.aWQ.c2VjcmV0\nsecond\n").expect("write");
        let token = read(&file, hivevm_nofollow::Named::ByAdministrator).expect("read");
        assert_eq!(token.as_str(), "ofe1.aWQ.c2VjcmV0");
        for text in [
            format!("ofe1.aWQ.{}\n", "c".repeat(300)),
            "c2VjcmV0\n".to_string(),
        ] {
            std::fs::write(&file, &text).expect("write");
            let err = read(&file, hivevm_nofollow::Named::ByAdministrator).expect_err(&text);
            assert!(err.contains("--enrolment-token-file"), "{err}");
            assert!(!err.contains("c2Vj") && !err.contains("cccc"), "{err}");
        }
        #[cfg(unix)]
        {
            let link = dir.path().join("link");
            std::fs::write(&file, "ofe1.aWQ.c2VjcmV0\n").expect("write");
            std::os::unix::fs::symlink(&file, &link).expect("link");
            read(&link, hivevm_nofollow::Named::ByAdministrator)
                .expect("an administrator's link is followed");
            read(&link, hivevm_nofollow::Named::ByAccountFile)
                .expect_err("a link at a file the configuration offered");
        }
    }
}
