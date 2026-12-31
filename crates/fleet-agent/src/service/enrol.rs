//! The questionnaire's enrolment (SEC-enrolment-bootstrap-or-token §27): a host not yet enrolled is
//! carried to its first certificate before its service is registered, with the bootstrap pair where
//! it lies, or the identity a `bootstrap.p12` opened to, in memory
//! (SEC-enrolment-bootstrap-or-token).
//!
//! Nothing here is a second enrolment. It is the Client's own upstream connection
//! (SEC-admission-bootstrap-ca-optional) — the same CSR, the same pending key, the same acceptance
//! of the offered certificate into the state directory — run with the Client's own Agent alone and
//! ended the moment that certificate is stored. The instance identity it creates in the state
//! directory is the one the service then runs with.

use std::path::{Path, PathBuf};

use tokio::sync::mpsc;

use crate::config::init::{Answered, Bootstrap, Offered, Written};
use crate::config::{ClientConfig, HeldBootstrapIdentity};
use crate::connection::transport::{self, RunOutcome};
use crate::engine::{Engine, EngineAgent};
use crate::platform::storage::Storage;
use crate::service::runtime;
use crate::shutdown::{shutdown_channel, Shutdown};
use crate::supervisor::agent::AgentState;
use hivevm_nofollow::HeldDir;

/// The files an enrolment writes into `state_dir`, the directory included — what `service config`
/// hands to the service's account afterwards, by name rather than by walking a directory that
/// account owns.
#[must_use]
pub fn written(state_dir: &Path) -> Vec<PathBuf> {
    let mut files = vec![state_dir.to_path_buf()];
    files.extend(
        [
            crate::platform::storage::UID_FILE,
            crate::connection::tls::ISSUED_CERT_FILE,
            crate::connection::tls::ISSUED_KEY_FILE,
            crate::connection::tls::PENDING_KEY_FILE,
            crate::connection::tls::PENDING_CSR_FILE,
            crate::connection::settings::SETTINGS_FILE,
            crate::config::ENROLMENT_TOKEN_FILE,
        ]
        .map(|name| state_dir.join(name)),
    );
    // The enrolment's entry on the audit record: on a state directory this run made, the
    // directory and its first file (SEC-audit-records-chained §18).
    let audit = state_dir.join(crate::observability::audit::DIR);
    files.push(audit.join(crate::observability::audit::first_file()));
    files.push(audit);
    files
}

/// Enrol on a runtime of its own, until the issued certificate is stored or Ctrl-C ends the wait;
/// a run with no bootstrap identity to enrol with, an enrolled Client's, enrols nothing.
///
/// `config` is the configuration the service will run with, its `state_dir` the service's.
/// `written` is what this run asked and wrote: the bootstrap identity it enrols with, an endpoint
/// and trust it answered, which replace the file's, and an endpoint named over a kept file, which
/// holds the file to it (CLT-service-accounts-sysusers-network §28).
/// `roots` are the data root and the layout root. The CA file and the bootstrap pair are read
/// once, before anything connects; one in a root or the state directory, which the service's
/// account owns, is read through that directory, never through a link at its name.
///
/// # Errors
/// Returns an error when the CA file or the bootstrap pair cannot be read, when the state
/// directory cannot be prepared, or when the wait is interrupted before a certificate arrived.
pub fn run(config: &ClientConfig, written: &Written, roots: &[&Path]) -> Result<(), String> {
    let Some(config) = prepare(config, written, roots)? else {
        return Ok(());
    };
    runtime::daemon_runtime()?.block_on(async move {
        let (stop, shutdown) = shutdown_channel();
        tokio::spawn(async move {
            let _ = tokio::signal::ctrl_c().await;
            let _ = stop.send(true);
        });
        runtime::on_a_worker(connect(config, shutdown)).await
    })
}

/// [`run`] on the caller's runtime, until the issued certificate is stored or `shutdown` ends
/// the wait: the enrolment `service install` runs, with what `written` answered, the proxy
/// among it (CLT-proxy-tunnel-in-fleet-transport §10).
///
/// # Errors
/// Returns what [`run`] returns.
pub async fn run_until(
    config: &ClientConfig,
    written: &Written,
    roots: &[&Path],
    shutdown: Shutdown,
) -> Result<(), String> {
    let Some(config) = prepare(config, written, roots)? else {
        return Ok(());
    };
    connect(config, shutdown).await
}

/// Connect with `bootstrap` as the client identity and keep the connection until the Server's
/// certificate is in the state directory (SEC-enrolment-bootstrap-or-token §14 and §16).
///
/// The request's key fingerprint is logged as the request is generated, and printed here for a
/// request an earlier, interrupted run left in flight — what the operator matches in the
/// enrolment queue. A Server that refuses the request says so in the log, and the wait goes on
/// until `shutdown`: a closed window looks the same from here, and whether to try again is the
/// operator's to decide, not this loop's.
///
/// The CA file and the bootstrap pair are read once, before anything connects, with the state
/// directory as the account's; [`run`] names the roots too.
///
/// # Errors
/// Returns an error when the CA file or the bootstrap pair cannot be read, when the state
/// directory cannot be prepared, or when `shutdown` ends the wait before a certificate arrived.
pub async fn enrol(
    mut config: ClientConfig,
    bootstrap: Bootstrap,
    shutdown: Shutdown,
) -> Result<(), String> {
    read_once(&mut config, &bootstrap, &[], &Offered::default())?;
    connect(config, shutdown).await
}

/// [`enrol`], with what it connects with already in `config`: what the install prints around
/// [`until_issued`].
async fn connect(config: ClientConfig, shutdown: Shutdown) -> Result<(), String> {
    let endpoint = config.endpoint.clone();
    let state_dir = config.state_dir.clone();
    let issued = until_issued(config, shutdown, |pending| match pending {
        Some(fingerprint) => println!(
            "enrolling with {endpoint}: resuming the request with key fingerprint {fingerprint}, \
             which an operator approves (Ctrl-C stops waiting)"
        ),
        None => println!(
            "enrolling with {endpoint}: an operator approves this host's request by the key \
             fingerprint logged below (Ctrl-C stops waiting)"
        ),
    })
    .await?;
    if !issued {
        return Err(
            "enrolment stopped before the Server issued a certificate — run the \
                    questionnaire again to resume it"
                .to_string(),
        );
    }
    println!(
        "enrolled: the issued certificate is in {}",
        state_dir.display()
    );
    Ok(())
}

/// Connects with the bootstrap identity in `config` and keeps the connection until the Server's
/// certificate is in the state directory: `true` once it is, `false` where `shutdown` ended the
/// wait first. `announce` is told the key fingerprint of a request an earlier run left in flight,
/// before anything connects. The one loop the install's enrolment and the service's run.
async fn until_issued(
    mut config: ClientConfig,
    mut shutdown: Shutdown,
    announce: impl FnOnce(Option<String>),
) -> Result<bool, String> {
    // A certificate swap a crash cut short is completed before anything reads the state.
    crate::connection::csr::recover(&config.state_dir)?;
    // Read now, so a pair that is no certificate and key is named before anything connects.
    crate::connection::tls::client_tls(&config)?;

    let storage = Storage::enrolling(config.state_dir.clone())
        .map_err(|e| format!("cannot prepare {}: {e}", config.state_dir.display()))?;
    // The Client's own Agent alone, taking nothing but the certificate: no Supervisor is started,
    // no remote configuration taken, and no package declared.
    let state = AgentState::new_without_remote_config(
        config.name.clone(),
        storage,
        crate::platform::host::SystemHost,
    )
    .map_err(|e| format!("cannot restore the agent state: {e}"))?;
    let (event_tx, events) = mpsc::channel(1);
    let mut engine = Engine::with_processes(
        vec![EngineAgent {
            state,
            commands: None,
            stop: None,
            block_name: None,
        }],
        events,
        event_tx,
    );
    let telemetry = crate::observability::telemetry::Telemetry::new();

    announce(crate::connection::csr::pending_fingerprint(
        &config.state_dir,
    ));
    loop {
        let outcome =
            transport::run(&mut engine, &mut config, &mut shutdown, &telemetry, None).await;
        let outcome = match outcome {
            Ok(outcome) => outcome,
            Err(e) => {
                telemetry.shutdown();
                return Err(e);
            }
        };
        if config.is_enrolled() {
            telemetry.shutdown();
            return Ok(true);
        }
        match outcome {
            // Offered connection settings took effect; the request goes on over the new ones.
            RunOutcome::Reconfigured => {}
            RunOutcome::Shutdown | RunOutcome::RestartForUpdate => {
                telemetry.shutdown();
                return Ok(false);
            }
        }
    }
}

/// `service install --no-wait` (CLT-install-uninstall-scripts §13): where `written` holds a
/// bootstrap
/// identity to enrol with, reads it as [`run`] reads it — a `bootstrap.p12` was opened under its
/// password already — and leaves its certificate and key in the state directory, with the access
/// of the Client's own key, for the service to enrol with when it starts. Never the password, and
/// nothing connects. Returns whether an identity was left; a run with none leaves nothing.
///
/// # Errors
/// Returns an error when the CA file or the bootstrap identity cannot be read, or when the state
/// directory cannot be prepared or written.
pub fn leave(config: &ClientConfig, written: &Written, roots: &[&Path]) -> Result<bool, String> {
    let Some(config) = prepare(config, written, roots)? else {
        return Ok(false);
    };
    let Some(identity) = &config.bootstrap_identity else {
        return Ok(false);
    };
    // Prepared as the enrolment prepares it, so the service finds the directory it would have.
    Storage::enrolling(config.state_dir.clone())
        .map_err(|e| format!("cannot prepare {}: {e}", config.state_dir.display()))?;
    let dir = crate::connection::csr::held(&config.state_dir)?;
    // The key first: a cut-short leave leaves no certificate, and the service then finds nothing.
    // Owner-only, through a temporary name and a rename, never through a link at either name, as
    // the Client writes its own key (CLT-service-accounts-sysusers-network §15).
    for (name, contents) in [
        (
            crate::connection::tls::LEFT_KEY_FILE,
            identity.key_pem.as_slice(),
        ),
        (
            crate::connection::tls::LEFT_CERT_FILE,
            identity.cert_pem.as_slice(),
        ),
    ] {
        dir.write(name, contents, 0o600).map_err(|e| {
            format!(
                "cannot leave {}: {e}",
                config.state_dir.join(name).display()
            )
        })?;
    }
    Ok(true)
}

/// Writes the enrolment token an install answered into `config`'s state directory, as
/// [`ENROLMENT_TOKEN_FILE`](crate::config::ENROLMENT_TOKEN_FILE), for the service to enrol with
/// when it starts (SEC-enrolment-bootstrap-or-token §31): owner-only, through a temporary name and
/// a rename in the held directory, never through a link at the name, as [`leave`] leaves an
/// identity. The install hands the state directory to the service's account, and on Windows has cut
/// it off from other users first. Returns the copy's path.
///
/// # Errors
/// Returns an error when the state directory cannot be prepared or the copy written.
pub fn leave_token(
    config: &ClientConfig,
    token: &crate::platform::locked::Locked<String>,
) -> Result<PathBuf, String> {
    Storage::enrolling(config.state_dir.clone())
        .map_err(|e| format!("cannot prepare {}: {e}", config.state_dir.display()))?;
    let dir = crate::connection::csr::held(&config.state_dir)?;
    let copy = config.state_dir.join(crate::config::ENROLMENT_TOKEN_FILE);
    // Sized before it is filled, so no growth leaves an unwiped copy behind
    // (SEC-client-secrets-kept-close §2).
    let mut contents = zeroize::Zeroizing::new(String::with_capacity(token.len() + 1));
    contents.push_str(token);
    contents.push('\n');
    dir.write(
        crate::config::ENROLMENT_TOKEN_FILE,
        contents.as_bytes(),
        0o600,
    )
    .map_err(|e| format!("cannot write {}: {e}", copy.display()))?;
    Ok(copy)
}

/// The bootstrap identity `service install --no-wait` left the service
/// (CLT-install-uninstall-scripts
/// §14), read once into memory and bounded as a `bootstrap.p12` is
/// (SEC-enrolment-bootstrap-or-token §26), where this Client is not enrolled. An enrolled
/// Client ignores it and deletes it. `None` where nothing was left.
///
/// # Errors
/// Returns an error naming the file left that cannot be read, is over the bound, or holds no
/// certificate or no key, and when a left identity of an enrolled Client cannot be deleted.
pub fn take_left(config: &ClientConfig) -> Result<Option<HeldBootstrapIdentity>, String> {
    let state_dir = &config.state_dir;
    let dir = match HeldDir::open(state_dir) {
        Ok(dir) => dir,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot open {}: {e}", state_dir.display())),
    };
    if config.is_enrolled() {
        forget_left(&dir)?;
        return Ok(None);
    }
    let read = |name: &str| {
        dir.read(name, fleet_protocol::pkcs12::MAX_FILE_BYTES)
            .map(|mut bytes| std::mem::take(&mut *bytes))
    };
    let cert = match read(crate::connection::tls::LEFT_CERT_FILE) {
        Ok(cert) => cert,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(format!(
                "cannot read {}: {e}",
                state_dir
                    .join(crate::connection::tls::LEFT_CERT_FILE)
                    .display()
            ))
        }
    };
    let key_path = state_dir.join(crate::connection::tls::LEFT_KEY_FILE);
    let key = read(crate::connection::tls::LEFT_KEY_FILE)
        .map_err(|e| format!("cannot read {}: {e}", key_path.display()))?;
    Ok(Some(
        fleet_protocol::identity::BootstrapIdentity {
            cert_pem: crate::connection::tls::certificates_in(
                &state_dir.join(crate::connection::tls::LEFT_CERT_FILE),
                cert,
            )?,
            key_pem: crate::connection::tls::key_in(&key_path, key)?,
        }
        .into(),
    ))
}

/// The service's enrolment with the identity [`take_left`] read
/// (CLT-install-uninstall-scripts §14):
/// the request and the wait of the install's, the key fingerprint logged, and the identity left
/// deleted once the issued certificate is stored. `false` where `shutdown` ended the wait first,
/// which leaves it.
///
/// # Errors
/// Returns an error when the enrolment cannot run, or the identity left cannot be deleted.
pub async fn with_left(
    mut config: ClientConfig,
    identity: HeldBootstrapIdentity,
    shutdown: Shutdown,
) -> Result<bool, String> {
    config.bootstrap_identity = Some(identity);
    let state_dir = config.state_dir.clone();
    let endpoint = config.endpoint.clone();
    let issued = until_issued(config, shutdown, |pending| match pending {
        Some(fingerprint) => tracing::info!(
            %endpoint,
            key_fingerprint = %fingerprint,
            "enrolling with the bootstrap identity the install left: the request is in flight, \
             and an operator approves it by its key fingerprint"
        ),
        None => tracing::info!(
            %endpoint,
            "enrolling with the bootstrap identity the install left: an operator approves the \
             request by the key fingerprint logged as it is generated"
        ),
    })
    .await?;
    if issued {
        tracing::info!(state_dir = %state_dir.display(), "enrolled: the issued certificate is stored");
        forget_left(&crate::connection::csr::held(&state_dir)?)?;
    }
    Ok(issued)
}

/// The service's enrolment with the enrolment token `config` holds, read at start
/// (SEC-enrolment-bootstrap-or-token §31): the request goes to `[enrolment] endpoint` with the
/// token as `Authorization: Bearer`, its key fingerprint is logged, and the wait lasts until the
/// issued certificate, proved by a connection to `endpoint`, is stored. `false` where `shutdown`
/// ended the wait first. The token file is deleted by the start that goes on, once enrolled.
///
/// # Errors
/// Returns an error when the enrolment cannot run.
pub async fn with_token(config: ClientConfig, shutdown: Shutdown) -> Result<bool, String> {
    let state_dir = config.state_dir.clone();
    let enrolment = config
        .enrolling_by_token()
        .map(|(endpoint, _)| endpoint.to_string())
        .unwrap_or_default();
    let issued = until_issued(config, shutdown, |pending| match pending {
        Some(fingerprint) => tracing::info!(
            enrolment_endpoint = %enrolment,
            key_fingerprint = %fingerprint,
            "enrolling with the enrolment token: the request is in flight, and an operator \
             approves it by its key fingerprint"
        ),
        None => tracing::info!(
            enrolment_endpoint = %enrolment,
            "enrolling with the enrolment token: an operator approves the request by the key \
             fingerprint logged as it is generated"
        ),
    })
    .await?;
    if issued {
        tracing::info!(state_dir = %state_dir.display(), "enrolled: the issued certificate is stored");
    }
    Ok(issued)
}

/// `service uninstall` (CLT-install-uninstall-scripts §14, SEC-enrolment-bootstrap-or-token §31):
/// deletes the bootstrap identity and the copy of the enrolment token an install left in
/// `state_dir`, and keeps everything else there. A link at any of these names is removed as a link,
/// its target kept. A state directory that is gone holds nothing to delete; one that is a link is
/// refused. Returns whether anything was deleted.
///
/// # Errors
/// Returns an error naming the file that cannot be deleted, or the state directory that cannot
/// be opened.
pub fn forget_left_in(state_dir: &Path) -> Result<bool, String> {
    let dir = match HeldDir::open(state_dir) {
        Ok(dir) => dir,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(format!("cannot open {}: {e}", state_dir.display())),
    };
    let identity = forget_left(&dir)?;
    Ok(forget_in(&dir, &[crate::config::ENROLMENT_TOKEN_FILE])? || identity)
}

/// Deletes the identity an install left in `dir`, what of it is there; whether anything was.
fn forget_left(dir: &HeldDir) -> Result<bool, String> {
    forget_in(
        dir,
        &[
            crate::connection::tls::LEFT_CERT_FILE,
            crate::connection::tls::LEFT_KEY_FILE,
        ],
    )
}

/// Deletes the entries `names` in `dir`, a link as a link, what of them is there; whether
/// anything was.
fn forget_in(dir: &HeldDir, names: &[&str]) -> Result<bool, String> {
    let mut deleted = false;
    for name in names {
        match dir.remove(name) {
            Ok(()) => deleted = true,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(format!(
                    "cannot delete {}: {e}",
                    dir.path().join(name).display()
                ))
            }
        }
    }
    Ok(deleted)
}

/// `config` as the enrolment connects with it: what the run answered in place of what the file
/// says (CLT-service-accounts-sysusers-network §28),
/// and the CA file and the bootstrap pair read once, before anything connects, never again by a
/// path the account gave (CLT-service-accounts-sysusers-network §11). `None` where `written` holds
/// no bootstrap identity,
/// and so nothing to enrol with.
fn prepare(
    config: &ClientConfig,
    written: &Written,
    roots: &[&Path],
) -> Result<Option<ClientConfig>, String> {
    let Some(bootstrap) = &written.bootstrap else {
        return Ok(None);
    };
    let mut config = config.clone();
    if let Some(answered) = &written.answered {
        take_answered(&mut config, answered);
        // The proxy the run answered, or none, whatever the file says by then
        // (CLT-proxy-tunnel-in-fleet-transport §10).
        config.proxy.clone_from(&written.proxy);
    }
    holds_to_named(&config, written)?;
    // A run that answered nothing kept the file, and each `[tls]` path in it is the file's word,
    // which the service's account may have written, not the administrator's
    // (CLT-service-accounts-sysusers-network §11).
    let offered = match &written.answered {
        None => Offered::of(&config),
        Some(_) => written.offered.clone(),
    };
    read_once(&mut config, bootstrap, roots, &offered)?;
    Ok(Some(config))
}

/// Refuses the enrolment where `--endpoint` named, over a file the install kept, another endpoint
/// than the file's: such a run answered nothing, and the file stands for the service
/// (CLT-service-accounts-sysusers-network §28).
///
/// # Errors
/// Returns an error naming both endpoints.
pub fn holds_to_named(config: &ClientConfig, written: &Written) -> Result<(), String> {
    match &written.named_over_kept {
        Some(named) if *named != config.endpoint => Err(format!(
            "not enrolling: --endpoint names {named}, and the configuration kept names {}. \
             Correct the configuration or the flag, and install again",
            config.endpoint
        )),
        _ => Ok(()),
    }
}

/// Puts what the run answered in place of what `config` read from the file: the endpoint, and the
/// CA copy with the certificates written into it, or no CA where none was answered
/// (CLT-service-accounts-sysusers-network §28).
fn take_answered(config: &mut ClientConfig, answered: &Answered) {
    config.endpoint.clone_from(&answered.endpoint);
    let ca_file = answered.ca.as_ref().map(|(copy, _)| copy.clone());
    config.ca_pem = answered.ca.as_ref().map(|(_, pem)| pem.clone());
    match &mut config.tls {
        Some(tls) => tls.ca_file = ca_file,
        None if ca_file.is_some() => {
            config.tls = Some(crate::config::TlsConfig {
                ca_file,
                cert_file: None,
                key_file: None,
            });
        }
        None => {}
    }
}

/// Reads what a privileged enrolment connects with, once, into `config`: the certificates of
/// `[tls] ca_file`, the password of `[proxy] password_file` where none is held yet, and the
/// bootstrap identity, which a `bootstrap.p12` already opened to in memory
/// (SEC-enrolment-bootstrap-or-token §26). The connection then reads none of these files
/// again.
///
/// `service install` and `service config` run as root or an Administrator, and these paths come
/// from answers whose defaults `supervisor.toml` gives, a file the service's account can rewrite
/// (CLT-service-accounts-sysusers-network §11). So each is read as
/// [`hivevm_nofollow::read_privileged`] reads it: a path
/// the questionnaire offered from the file and the answer kept, through no link at its name; any
/// other as an administrator's path. A file that is no certificate or no key is named.
fn read_once(
    config: &mut ClientConfig,
    bootstrap: &Bootstrap,
    roots: &[&Path],
    offered: &Offered,
) -> Result<(), String> {
    let state_dir = config.state_dir.clone();
    let read = |path: &Path| {
        hivevm_nofollow::read_privileged(
            path,
            roots,
            Some(&state_dir),
            offered.naming(path),
            crate::connection::tls::MAX_PEM_BYTES,
        )
        .map_err(|e| e.to_string())
    };
    if let (None, Some(ca)) = (&config.ca_pem, config.ca_file()) {
        config.ca_pem = Some(crate::connection::tls::certificates_in(
            ca,
            read(ca)?.to_vec(),
        )?);
    }
    // The proxy's password, where the run holds none yet: `password_file` is the file's word,
    // which the service's account may have written, and a link at its name is refused wherever
    // it lies (CLT-proxy-tunnel-in-fleet-transport §10, CLT-service-accounts-sysusers-network §11).
    if let Some(proxy) = &mut config.proxy {
        proxy.read_password_by(|path, limit| {
            hivevm_nofollow::read_privileged(
                path,
                roots,
                Some(&state_dir),
                hivevm_nofollow::Named::ByAccountFile,
                limit,
            )
            .map_err(Into::into)
        })?;
    }
    config.bootstrap_identity = Some(match bootstrap {
        Bootstrap::Pair { cert, key } => fleet_protocol::identity::BootstrapIdentity {
            cert_pem: crate::connection::tls::certificates_in(cert, read(cert)?.to_vec())?,
            key_pem: crate::connection::tls::key_in(key, std::mem::take(&mut *read(key)?))?,
        }
        .into(),
        // The decrypted key is never written: the connection reads it from memory.
        Bootstrap::Pkcs12 { identity, .. } => identity.clone().into(),
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A certificate and its key as PEM.
    fn pair() -> (String, String) {
        let key = rcgen::KeyPair::generate().expect("key");
        let cert = rcgen::CertificateParams::new(vec!["bootstrap".to_string()])
            .expect("params")
            .self_signed(&key)
            .expect("certificate");
        (cert.pem(), key.serialize_pem())
    }

    /// A configuration whose `[tls] ca_file` is `ca`, in a state directory of `dir`.
    fn config(dir: &Path, ca: &Path) -> ClientConfig {
        let mut config = ClientConfig {
            endpoint: "wss://127.0.0.1:9/v1/opamp".to_string(),
            state_dir: dir.join("state"),
            ..ClientConfig::default()
        };
        config.tls = Some(crate::config::TlsConfig {
            ca_file: Some(ca.to_path_buf()),
            cert_file: None,
            key_file: None,
        });
        config
    }

    /// A bootstrap pair written into `dir`.
    fn bootstrap(dir: &Path) -> Bootstrap {
        let (cert, key) = pair();
        let (cert_path, key_path) = (dir.join("bootstrap.pem"), dir.join("bootstrap-key.pem"));
        std::fs::write(&cert_path, cert).expect("cert");
        std::fs::write(&key_path, key).expect("key");
        Bootstrap::Pair {
            cert: cert_path,
            key: key_path,
        }
    }

    /// `written`, enrolling with `bootstrap`.
    fn enrolling(bootstrap: Bootstrap, written: Written) -> Written {
        Written {
            bootstrap: Some(bootstrap),
            ..written
        }
    }

    /// [`prepare`] for a run that enrols, as every caller here is.
    fn prepare_enrolling(
        config: &ClientConfig,
        written: &Written,
        roots: &[&Path],
    ) -> Result<ClientConfig, String> {
        prepare(config, written, roots).map(|config| config.expect("a run that enrols"))
    }

    /// [`read_once`]'s error for paths that are all the administrator's, the rules of the
    /// account's directories alone deciding: a read still going after ten seconds read something
    /// it should have refused. A kept file's paths are the file's, which
    /// `a_link_at_a_kept_file_s_ca_file_is_refused_on_a_run_that_asked_nothing` covers.
    fn refusal(mut config: ClientConfig, bootstrap: Bootstrap, account: PathBuf) -> String {
        let (done, wait) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            done.send(read_once(&mut config, &bootstrap, &[&account], &Offered::default()).err())
        });
        wait.recv_timeout(std::time::Duration::from_secs(10))
            .expect("the enrolment read what it should have refused")
            .expect("refused")
    }

    /// A `[tls]` path that names a device is refused, naming it, without reading it: the CA file
    /// and either file of the bootstrap pair alike (HARDENING.md H21).
    /// Verifies: CLT-service-accounts-sysusers-network
    #[cfg(unix)]
    #[test]
    fn a_device_a_tls_path_names_is_refused_unread() {
        let account = tempfile::tempdir().expect("account");
        let admin = tempfile::tempdir().expect("admin");
        let (ca, _) = pair();
        let ca_path = admin.path().join("ca.pem");
        std::fs::write(&ca_path, ca).expect("ca");
        let zero = PathBuf::from("/dev/zero");

        let refused = refusal(
            config(account.path(), &zero),
            bootstrap(admin.path()),
            account.path().to_path_buf(),
        );
        assert!(refused.contains("/dev/zero"), "{refused}");
        assert!(refused.contains("not a regular file"), "{refused}");

        let Bootstrap::Pair { cert, key } = bootstrap(admin.path()) else {
            unreachable!()
        };
        for pair in [
            Bootstrap::Pair {
                cert: zero.clone(),
                key: key.clone(),
            },
            Bootstrap::Pair {
                cert,
                key: zero.clone(),
            },
        ] {
            let refused = refusal(
                config(account.path(), &ca_path),
                pair,
                account.path().to_path_buf(),
            );
            assert!(refused.contains("/dev/zero"), "{refused}");
        }
    }

    /// A `[tls]` file over the bound is refused, naming it.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[test]
    fn a_tls_file_over_the_bound_is_refused() {
        let account = tempfile::tempdir().expect("account");
        let admin = tempfile::tempdir().expect("admin");
        let large = admin.path().join("large.pem");
        let file = std::fs::File::create(&large).expect("large");
        file.set_len(crate::connection::tls::MAX_PEM_BYTES + 1)
            .expect("size");

        let refused = refusal(
            config(account.path(), &large),
            bootstrap(admin.path()),
            account.path().to_path_buf(),
        );
        assert!(refused.contains("large.pem"), "{refused}");
        assert!(refused.contains("at most"), "{refused}");
    }

    /// A link the account placed at the CA copy in the data root is not followed, even to a file
    /// of certificates (HARDENING.md H21).
    /// Verifies: CLT-service-accounts-sysusers-network
    #[cfg(unix)]
    #[test]
    fn a_link_at_the_ca_copy_is_not_followed() {
        let account = tempfile::tempdir().expect("account");
        let elsewhere = tempfile::tempdir().expect("elsewhere");
        let (ca, _) = pair();
        let target = elsewhere.path().join("their-ca.pem");
        std::fs::write(&target, ca).expect("ca");
        let copy = account.path().join(crate::config::init::SERVER_CA_FILE);
        std::os::unix::fs::symlink(&target, &copy).expect("symlink");

        let refused = refusal(
            config(account.path(), &copy),
            bootstrap(elsewhere.path()),
            account.path().to_path_buf(),
        );
        assert!(refused.contains("is a link"), "{refused}");
    }

    /// A file beneath a directory of the account's but not directly in it is refused, naming it,
    /// since a directory between could be a link.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[test]
    fn a_tls_path_deeper_in_the_account_s_directory_is_refused() {
        let account = tempfile::tempdir().expect("account");
        let admin = tempfile::tempdir().expect("admin");
        let (ca, _) = pair();
        let deeper = account.path().join("sub");
        std::fs::create_dir(&deeper).expect("sub");
        std::fs::write(deeper.join("ca.pem"), &ca).expect("ca");

        let refused = refusal(
            config(account.path(), &deeper.join("ca.pem")),
            bootstrap(admin.path()),
            account.path().to_path_buf(),
        );
        assert!(refused.contains("not directly in it"), "{refused}");
        assert!(refused.contains("ca.pem"), "{refused}");
    }

    /// A directory of the root's that the account swapped for a link to a directory elsewhere
    /// carries no read past the root: the path is refused as lying deeper beneath it, as it is
    /// while the directory is a real one.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[cfg(unix)]
    #[test]
    fn a_link_in_place_of_a_directory_of_the_root_s_is_not_read_through() {
        let account = tempfile::tempdir().expect("account");
        let elsewhere = tempfile::tempdir().expect("elsewhere");
        let (ca, _) = pair();
        std::fs::write(elsewhere.path().join("ca.pem"), ca).expect("ca");
        let sub = account.path().join("certs");
        std::os::unix::fs::symlink(elsewhere.path(), &sub).expect("symlink");

        let refused = refusal(
            config(account.path(), &sub.join("ca.pem")),
            bootstrap(elsewhere.path()),
            account.path().to_path_buf(),
        );
        assert!(refused.contains("not directly in it"), "{refused}");

        // Nor spelled with `..` from elsewhere, nor through the administrator's own link to it.
        let around = elsewhere.path().join("..").join(
            account
                .path()
                .file_name()
                .expect("a name")
                .to_string_lossy()
                .as_ref(),
        );
        let admin_link = elsewhere.path().join("certs");
        std::os::unix::fs::symlink(&sub, &admin_link).expect("the administrator's link");
        for spelled in [
            around.join("certs").join("ca.pem"),
            admin_link.join("ca.pem"),
        ] {
            let refused = refusal(
                config(account.path(), &spelled),
                bootstrap(elsewhere.path()),
                account.path().to_path_buf(),
            );
            assert!(
                refused.contains("not directly in it"),
                "{}: {refused}",
                spelled.display()
            );
        }
    }

    /// A file the administrator named outside the account's directories may be reached through a
    /// link, as a distribution's CA bundle often is; where the link leads is judged again, so one
    /// that leads to a link at the CA copy is refused.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[cfg(unix)]
    #[test]
    fn an_administrator_s_link_outside_the_account_s_directories_is_followed() {
        let account = tempfile::tempdir().expect("account");
        let admin = tempfile::tempdir().expect("admin");
        let (ca, _) = pair();
        let bundle = admin.path().join("ca-bundle.crt");
        std::fs::write(&bundle, &ca).expect("ca");
        let link = admin.path().join("ca.pem");
        std::os::unix::fs::symlink(&bundle, &link).expect("symlink");
        let mut followed = config(account.path(), &link);

        read_once(
            &mut followed,
            &bootstrap(admin.path()),
            &[account.path()],
            &Offered::default(),
        )
        .expect("read");
        assert_eq!(followed.ca_pem.as_deref(), Some(ca.as_bytes()));

        // Where the link leads, the rules of the account's directories hold.
        let theirs = admin.path().join("theirs.pem");
        std::fs::write(&theirs, &ca).expect("theirs");
        let copy = account.path().join(crate::config::init::SERVER_CA_FILE);
        std::os::unix::fs::symlink(&theirs, &copy).expect("link at the copy");
        let into = admin.path().join("into.pem");
        std::os::unix::fs::symlink(&copy, &into).expect("link to the copy");
        let refused = refusal(
            config(account.path(), &into),
            bootstrap(admin.path()),
            account.path().to_path_buf(),
        );
        assert!(refused.contains("is a link"), "{refused}");
    }

    /// The bootstrap pair the questionnaire offers from `[tls] cert_file` and `key_file`, which
    /// the service's account may write, is refused where a link stands at either name, outside
    /// the account's directories too; the same links the administrator typed are followed.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[cfg(unix)]
    #[test]
    fn a_link_at_an_offered_bootstrap_pair_file_is_refused_and_not_read() {
        let account = tempfile::tempdir().expect("account");
        let admin = tempfile::tempdir().expect("admin");
        let elsewhere = tempfile::tempdir().expect("elsewhere");
        let (ca, _) = pair();
        let ca_path = admin.path().join("ca.pem");
        std::fs::write(&ca_path, ca).expect("ca");
        let Bootstrap::Pair { cert, key } = bootstrap(elsewhere.path()) else {
            unreachable!()
        };
        let (cert_link, key_link) = (admin.path().join("boot.pem"), admin.path().join("key.pem"));
        std::os::unix::fs::symlink(&cert, &cert_link).expect("link");
        std::os::unix::fs::symlink(&key, &key_link).expect("link");
        let linked = Bootstrap::Pair {
            cert: cert_link.clone(),
            key: key_link.clone(),
        };
        // A run of the questionnaire, which always answers; here no CA, so the built-in roots.
        let prepared = |offered: Offered, bootstrap: &Bootstrap| {
            let written = enrolling(
                bootstrap.clone(),
                Written {
                    answered: Some(Answered {
                        endpoint: config(account.path(), &ca_path).endpoint,
                        ca: None,
                    }),
                    offered,
                    ..Written::default()
                },
            );
            prepare_enrolling(
                &config(account.path(), &ca_path),
                &written,
                &[account.path()],
            )
        };

        for (offered_cert, offered_key) in [(true, false), (false, true)] {
            let mut file = config(account.path(), &ca_path);
            file.tls = Some(crate::config::TlsConfig {
                ca_file: None,
                cert_file: offered_cert.then(|| cert_link.clone()),
                key_file: offered_key.then(|| key_link.clone()),
            });
            let refused = prepared(Offered::of(&file), &linked).expect_err("a link");
            assert!(refused.contains("is a link"), "{refused}");
            let named = if offered_cert { "boot.pem" } else { "key.pem" };
            assert!(refused.contains(named), "{refused}");
        }

        let typed = prepared(Offered::default(), &linked).expect("the administrator's links");
        let identity = typed.bootstrap_identity.expect("read");
        assert_eq!(
            identity.cert_pem,
            std::fs::read(&cert).expect("cert"),
            "read through the link"
        );
    }

    /// A run that asked nothing kept the file, so a link at the `[tls] ca_file` it names is
    /// refused, outside the account's directories too; the same path on a run that answered
    /// another CA is not read at all.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[cfg(unix)]
    #[test]
    fn a_link_at_a_kept_file_s_ca_file_is_refused_on_a_run_that_asked_nothing() {
        let account = tempfile::tempdir().expect("account");
        let admin = tempfile::tempdir().expect("admin");
        let elsewhere = tempfile::tempdir().expect("elsewhere");
        let (ca, _) = pair();
        let target = elsewhere.path().join("their-ca.pem");
        std::fs::write(&target, &ca).expect("ca");
        let link = admin.path().join("ca.pem");
        std::os::unix::fs::symlink(&target, &link).expect("symlink");
        let kept = config(account.path(), &link);

        let written = enrolling(bootstrap(admin.path()), Written::default());
        let refused = prepare_enrolling(&kept, &written, &[account.path()]).expect_err("a link");
        assert!(refused.contains("is a link"), "{refused}");
        assert!(refused.contains("ca.pem"), "{refused}");

        // Another CA than the link leads to, so the CA taken tells which was read.
        let (answered, _) = pair();
        let answered_ca = admin.path().join("answered.pem");
        std::fs::write(&answered_ca, &answered).expect("answered");
        let written = enrolling(
            bootstrap(admin.path()),
            Written {
                answered: Some(Answered {
                    endpoint: kept.endpoint.clone(),
                    ca: Some((answered_ca, answered.clone().into_bytes())),
                }),
                ..Written::default()
            },
        );
        let prepared =
            prepare_enrolling(&kept, &written, &[account.path()]).expect("the answered CA");
        assert_eq!(prepared.ca_pem.as_deref(), Some(answered.as_bytes()));
    }

    /// A state directory the account swapped for a link is not read through: a file named in it
    /// is refused, though the link leads to a plain directory
    /// (CLT-service-accounts-sysusers-network §12).
    /// Verifies: CLT-service-accounts-sysusers-network
    #[cfg(unix)]
    #[test]
    fn a_state_directory_that_is_a_link_is_not_read_through() {
        let account = tempfile::tempdir().expect("account");
        let elsewhere = tempfile::tempdir().expect("elsewhere");
        let (ca, _) = pair();
        std::fs::write(elsewhere.path().join("ca.pem"), ca).expect("ca");
        let state = account.path().join("state");
        std::os::unix::fs::symlink(elsewhere.path(), &state).expect("symlink");
        let mut config = config(account.path(), &state.join("ca.pem"));
        config.state_dir.clone_from(&state);

        let refused = refusal(
            config,
            bootstrap(elsewhere.path()),
            account.path().to_path_buf(),
        );
        assert!(refused.contains("state/ca.pem"), "{refused}");
        // Refused at the state directory's own name, not as lying deeper beneath the root.
        assert!(!refused.contains("not directly in it"), "{refused}");
    }

    /// A file directly in a real state directory beneath a root, the default layout, is read
    /// through the state directory.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[test]
    fn a_file_in_the_state_directory_beneath_a_root_is_read() {
        let account = tempfile::tempdir().expect("account");
        let admin = tempfile::tempdir().expect("admin");
        let (ca, _) = pair();
        let state = account.path().join("state");
        std::fs::create_dir(&state).expect("state");
        std::fs::write(state.join("ca.pem"), &ca).expect("ca");
        let mut config = config(account.path(), &state.join("ca.pem"));
        config.state_dir.clone_from(&state);

        read_once(
            &mut config,
            &bootstrap(admin.path()),
            &[account.path()],
            &Offered::default(),
        )
        .expect("read");
        assert_eq!(config.ca_pem.as_deref(), Some(ca.as_bytes()));
    }

    /// A path that reaches a root through a link outside it is read as a file of that root: a
    /// link at the CA copy is refused however the path spells the directory.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[cfg(unix)]
    #[test]
    fn a_path_through_a_link_to_a_root_is_held_to_the_root() {
        let account = tempfile::tempdir().expect("account");
        let elsewhere = tempfile::tempdir().expect("elsewhere");
        let (ca, _) = pair();
        let target = elsewhere.path().join("their-ca.pem");
        std::fs::write(&target, ca).expect("ca");
        std::os::unix::fs::symlink(&target, account.path().join("server-ca.pem")).expect("link");
        let around = elsewhere.path().join("around");
        std::os::unix::fs::symlink(account.path(), &around).expect("symlink");

        let refused = refusal(
            config(account.path(), &around.join("server-ca.pem")),
            bootstrap(elsewhere.path()),
            account.path().to_path_buf(),
        );
        assert!(refused.contains("is a link"), "{refused}");
    }

    /// What the enrolment connects with is read once, into memory: once read, the files can go
    /// and the connection's TLS is still built.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[test]
    fn the_enrolment_s_trust_and_identity_are_read_once_into_memory() {
        let account = tempfile::tempdir().expect("account");
        let admin = tempfile::tempdir().expect("admin");
        let (ca, _) = pair();
        let copy = account.path().join(crate::config::init::SERVER_CA_FILE);
        std::fs::write(&copy, &ca).expect("ca");
        let pair = bootstrap(admin.path());
        let mut config = config(account.path(), &copy);

        read_once(&mut config, &pair, &[account.path()], &Offered::default()).expect("read");
        assert_eq!(config.ca_pem.as_deref(), Some(ca.as_bytes()));
        assert!(config.bootstrap_identity.is_some());

        std::fs::remove_file(&copy).expect("remove the copy");
        let Bootstrap::Pair { cert, key } = pair else {
            unreachable!()
        };
        std::fs::remove_file(cert).expect("remove the cert");
        std::fs::remove_file(key).expect("remove the key");
        let tls = crate::connection::tls::client_tls(&config).expect("built from memory");
        assert_eq!(tls.ca_pem.as_deref(), Some(ca.as_bytes()));
        assert!(tls.identity.is_some());
    }

    /// The run that answered enrols with its answers: a `supervisor.toml` rewritten after the
    /// write, to another endpoint and another CA, changes neither the endpoint the enrolment
    /// connects to nor the trust it connects with, and the rewritten CA is not read at all.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[test]
    fn a_run_that_answered_enrols_with_its_answers_whatever_the_file_says_by_now() {
        let account = tempfile::tempdir().expect("account");
        let admin = tempfile::tempdir().expect("admin");
        let (answered_ca, _) = pair();
        let copy = account.path().join(crate::config::init::SERVER_CA_FILE);
        let answered = Answered {
            endpoint: "wss://fleet.example.com/v1/opamp".to_string(),
            ca: Some((copy.clone(), answered_ca.clone().into_bytes())),
        };
        // What the account rewrote: another endpoint, and a CA that is no file to read.
        let mut rewritten = config(account.path(), Path::new("/dev/zero"));
        rewritten.endpoint = "wss://theirs.example.net/v1/opamp".to_string();

        let prepared = prepare_enrolling(
            &rewritten,
            &enrolling(
                bootstrap(admin.path()),
                Written {
                    answered: Some(answered.clone()),
                    ..Written::default()
                },
            ),
            &[account.path()],
        )
        .expect("prepared from the answers");
        assert_eq!(prepared.endpoint, answered.endpoint);
        assert_eq!(prepared.ca_file(), Some(copy.as_path()));
        let tls = crate::connection::tls::client_tls(&prepared).expect("built");
        assert_eq!(tls.ca_pem.as_deref(), Some(answered_ca.as_bytes()));

        // An answer without a CA leaves the built-in roots, whatever the file names.
        let without = Answered {
            ca: None,
            ..answered.clone()
        };
        let prepared = prepare_enrolling(
            &rewritten,
            &enrolling(
                bootstrap(admin.path()),
                Written {
                    answered: Some(without),
                    ..Written::default()
                },
            ),
            &[account.path()],
        )
        .expect("prepared from the answers");
        assert_eq!(prepared.ca_file(), None);
        assert_eq!(
            crate::connection::tls::client_tls(&prepared)
                .expect("built")
                .ca_pem,
            None
        );
    }

    /// A run with no bootstrap identity, an enrolled Client's, enrols nothing and reads nothing:
    /// the identity it would enrol with is the one `Written` holds, taken from nowhere else.
    /// Verifies: SEC-enrolment-bootstrap-or-token
    #[test]
    fn a_run_with_no_bootstrap_identity_enrols_nothing() {
        let account = tempfile::tempdir().expect("account");
        // A CA that would be refused, were it read.
        let file = config(account.path(), Path::new("/dev/zero"));
        let written = Written::default();

        assert!(prepare(&file, &written, &[account.path()])
            .expect("nothing read")
            .is_none());
        run(&file, &written, &[account.path()]).expect("nothing to enrol");
    }

    /// A run that answered nothing takes the endpoint and the CA from the file: the residual the
    /// decision names.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[test]
    fn a_run_that_answered_nothing_enrols_with_what_the_file_says() {
        let account = tempfile::tempdir().expect("account");
        let admin = tempfile::tempdir().expect("admin");
        let (ca, _) = pair();
        let copy = account.path().join(crate::config::init::SERVER_CA_FILE);
        std::fs::write(&copy, &ca).expect("ca");
        let mut file = config(account.path(), &copy);
        file.endpoint = "wss://in-the-file.example.com/v1/opamp".to_string();

        let prepared = prepare_enrolling(
            &file,
            &enrolling(bootstrap(admin.path()), Written::default()),
            &[account.path()],
        )
        .expect("prepared from the file");
        assert_eq!(prepared.endpoint, file.endpoint);
        assert_eq!(prepared.ca_pem.as_deref(), Some(ca.as_bytes()));
    }

    /// `--endpoint` over a kept file that names another endpoint refuses the enrolment, naming
    /// both; where the two are the same, the run enrols with what the file says.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[test]
    fn an_endpoint_named_over_a_kept_file_that_names_another_refuses_the_enrolment() {
        let account = tempfile::tempdir().expect("account");
        let admin = tempfile::tempdir().expect("admin");
        let (ca, _) = pair();
        let copy = account.path().join(crate::config::init::SERVER_CA_FILE);
        std::fs::write(&copy, &ca).expect("ca");
        let mut kept = config(account.path(), &copy);
        kept.endpoint = "wss://theirs.example.net/v1/opamp".to_string();
        let named = "wss://fleet.example.com/v1/opamp";
        let written = enrolling(
            bootstrap(admin.path()),
            Written {
                named_over_kept: Some(named.to_string()),
                ..Written::default()
            },
        );

        let refused =
            prepare_enrolling(&kept, &written, &[account.path()]).expect_err("another endpoint");
        assert!(refused.contains(named), "{refused}");
        assert!(
            refused.contains("wss://theirs.example.net/v1/opamp"),
            "{refused}"
        );

        kept.endpoint = named.to_string();
        let prepared =
            prepare_enrolling(&kept, &written, &[account.path()]).expect("the same endpoint");
        assert_eq!(prepared.endpoint, named);
        assert_eq!(prepared.ca_pem.as_deref(), Some(ca.as_bytes()));
    }

    const PASSWORD: &str = "a password of the operator";

    /// A `bootstrap.p12` sealed as the Server seals one into `dir`, with a password file beside
    /// it; returns the PEM of its certificate and the password file.
    fn p12_with_password_file(dir: &Path) -> (String, PathBuf) {
        let key = rcgen::KeyPair::generate().expect("key");
        let cert = rcgen::CertificateParams::new(vec!["bootstrap".to_string()])
            .expect("params")
            .self_signed(&key)
            .expect("cert");
        let file = fleet_protocol::pkcs12::file::seal(cert.der(), &key.serialize_der(), PASSWORD)
            .expect("sealed");
        std::fs::write(dir.join(crate::config::init::BOOTSTRAP_P12_FILE), file).expect("p12");
        let password_file = dir.join("bootstrap.pass");
        std::fs::write(&password_file, format!("{PASSWORD}\r\n")).expect("password file");
        (cert.pem(), password_file)
    }

    /// Every file in `dir`, by name, with what it holds.
    fn files_in(dir: &Path) -> Vec<(String, Vec<u8>)> {
        let mut files: Vec<_> = std::fs::read_dir(dir)
            .expect("list")
            .map(|entry| entry.expect("entry"))
            .filter(|entry| entry.file_type().expect("type").is_file())
            .map(|entry| {
                (
                    entry.file_name().to_string_lossy().into_owned(),
                    std::fs::read(entry.path()).expect("read"),
                )
            })
            .collect();
        files.sort();
        files
    }

    /// `service install --no-wait` opens a `bootstrap.p12` in the fleet's files under the password
    /// its file holds, as the waiting install does, and leaves the certificate and the key it
    /// opened to in the state directory, owner-only. It connects to nothing — the endpoint names a
    /// port nothing listens on, and it returns. No file it leaves holds the password, and the
    /// fleet's files stay where they are.
    /// Verifies: CLT-install-uninstall-scripts
    #[test]
    fn leaving_writes_the_opened_identity_and_no_password_and_returns() {
        let account = tempfile::tempdir().expect("account");
        let fleet = tempfile::tempdir().expect("fleet files");
        let (cert_pem, password_file) = p12_with_password_file(fleet.path());
        let (ca, _) = pair();
        let copy = account.path().join(crate::config::init::SERVER_CA_FILE);
        std::fs::write(&copy, &ca).expect("ca");
        let config = config(account.path(), &copy);

        let password = crate::platform::storage::read_password_file(
            &password_file,
            "--bootstrap-password-file",
            &[],
        )
        .expect("password");
        let bootstrap = crate::config::init::Beside::in_named_dir(fleet.path())
            .expect("fleet files")
            .unasked_enrolment(&config, Some(password.as_str()), &[account.path()])
            .expect("opened")
            .expect("an identity to enrol with");
        let written = enrolling(bootstrap, Written::default());

        assert!(leave(&config, &written, &[account.path()]).expect("left"));

        let state_dir = &config.state_dir;
        let left = files_in(state_dir);
        let names: Vec<&str> = left.iter().map(|(name, _)| name.as_str()).collect();
        assert!(
            names.contains(&crate::connection::tls::LEFT_CERT_FILE),
            "{names:?}"
        );
        assert!(
            names.contains(&crate::connection::tls::LEFT_KEY_FILE),
            "{names:?}"
        );
        assert!(
            !names.contains(&crate::connection::tls::PENDING_KEY_FILE),
            "nothing was requested: {names:?}"
        );
        let cert =
            std::fs::read(state_dir.join(crate::connection::tls::LEFT_CERT_FILE)).expect("cert");
        assert_eq!(
            hivevm_tls::certificates(&cert).expect("a certificate"),
            hivevm_tls::certificates(cert_pem.as_bytes()).expect("the p12's")
        );
        let key =
            std::fs::read(state_dir.join(crate::connection::tls::LEFT_KEY_FILE)).expect("key");
        hivevm_tls::private_key(&key).expect("a key");
        for (name, contents) in &left {
            assert!(
                !contents
                    .windows(PASSWORD.len())
                    .any(|window| window == PASSWORD.as_bytes()),
                "{name} holds the password"
            );
        }
        #[cfg(unix)]
        for name in [
            crate::connection::tls::LEFT_CERT_FILE,
            crate::connection::tls::LEFT_KEY_FILE,
        ] {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(state_dir.join(name))
                .expect("metadata")
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600, "{name}");
        }
        assert!(fleet
            .path()
            .join(crate::config::init::BOOTSTRAP_P12_FILE)
            .exists());
        assert!(password_file.exists());
    }

    /// A run with no bootstrap identity to enrol with leaves nothing, and the state directory is
    /// not made for it.
    /// Verifies: CLT-install-uninstall-scripts
    #[test]
    fn a_run_with_no_bootstrap_identity_leaves_nothing() {
        let account = tempfile::tempdir().expect("account");
        let file = config(account.path(), Path::new("/dev/zero"));

        assert!(!leave(&file, &Written::default(), &[account.path()]).expect("nothing to leave"));
        assert!(!file.state_dir.exists());
    }

    /// The service takes up what the install left as the identity it was opened to, and the
    /// connection presents it while the Client is not enrolled; an enrolled Client deletes it
    /// unread, and takes up nothing.
    /// Verifies: CLT-install-uninstall-scripts
    #[test]
    fn a_left_identity_is_taken_up_until_enrolled_and_then_deleted() {
        let account = tempfile::tempdir().expect("account");
        let admin = tempfile::tempdir().expect("admin");
        let (ca, _) = pair();
        let copy = account.path().join(crate::config::init::SERVER_CA_FILE);
        std::fs::write(&copy, &ca).expect("ca");
        let config = config(account.path(), &copy);
        let written = enrolling(bootstrap(admin.path()), Written::default());
        assert!(leave(&config, &written, &[account.path()]).expect("left"));
        let state_dir = config.state_dir.clone();

        let identity = take_left(&config)
            .expect("read")
            .expect("an identity was left");
        assert_eq!(
            identity.cert_pem,
            std::fs::read(admin.path().join("bootstrap.pem")).expect("cert")
        );
        let mut presenting = config.clone();
        presenting.bootstrap_identity = Some(identity);
        assert!(crate::connection::tls::client_tls(&presenting)
            .expect("tls")
            .identity
            .is_some());
        assert!(
            state_dir
                .join(crate::connection::tls::LEFT_CERT_FILE)
                .exists(),
            "kept until enrolled"
        );

        let (issued, issued_key) = pair();
        std::fs::write(
            state_dir.join(crate::connection::tls::ISSUED_CERT_FILE),
            issued,
        )
        .expect("issued");
        std::fs::write(
            state_dir.join(crate::connection::tls::ISSUED_KEY_FILE),
            issued_key,
        )
        .expect("key");
        assert!(take_left(&config).expect("deleted").is_none());
        assert!(!state_dir
            .join(crate::connection::tls::LEFT_CERT_FILE)
            .exists());
        assert!(!state_dir
            .join(crate::connection::tls::LEFT_KEY_FILE)
            .exists());
    }

    /// A left file over the bound of a `bootstrap.p12` is refused, naming it, and not taken up.
    /// Verifies: CLT-install-uninstall-scripts
    #[test]
    fn a_left_identity_over_the_bound_is_refused() {
        let account = tempfile::tempdir().expect("account");
        let config = config(account.path(), Path::new("/dev/zero"));
        std::fs::create_dir_all(&config.state_dir).expect("state dir");
        let (cert, key) = pair();
        let mut padded = cert.into_bytes();
        padded.resize(
            usize::try_from(fleet_protocol::pkcs12::MAX_FILE_BYTES).expect("bound") + 1,
            b'\n',
        );
        std::fs::write(
            config
                .state_dir
                .join(crate::connection::tls::LEFT_CERT_FILE),
            padded,
        )
        .expect("cert");
        std::fs::write(
            config.state_dir.join(crate::connection::tls::LEFT_KEY_FILE),
            key,
        )
        .expect("key");

        let refused = take_left(&config).expect_err("over the bound");
        assert!(
            refused.contains(crate::connection::tls::LEFT_CERT_FILE),
            "{refused}"
        );
    }

    /// `service uninstall` deletes the identity an install left and keeps everything else in the
    /// state directory. A link at a name of it goes as a link, and what it leads to stays. A state
    /// directory that is gone holds nothing to delete.
    /// Verifies: CLT-install-uninstall-scripts
    #[test]
    fn an_uninstall_deletes_the_left_identity_and_keeps_the_rest() {
        let account = tempfile::tempdir().expect("account");
        let admin = tempfile::tempdir().expect("admin");
        let (ca, _) = pair();
        let copy = account.path().join(crate::config::init::SERVER_CA_FILE);
        std::fs::write(&copy, &ca).expect("ca");
        let config = config(account.path(), &copy);
        let written = enrolling(bootstrap(admin.path()), Written::default());
        assert!(leave(&config, &written, &[account.path()]).expect("left"));
        let state_dir = &config.state_dir;
        std::fs::write(state_dir.join(crate::platform::storage::UID_FILE), "kept").expect("uid");

        assert!(forget_left_in(state_dir).expect("deleted"));
        assert!(!state_dir
            .join(crate::connection::tls::LEFT_CERT_FILE)
            .exists());
        assert!(!state_dir
            .join(crate::connection::tls::LEFT_KEY_FILE)
            .exists());
        assert!(state_dir.join(crate::platform::storage::UID_FILE).exists());
        assert!(!forget_left_in(state_dir).expect("nothing left"));
        assert!(!forget_left_in(&account.path().join("gone")).expect("no state directory"));

        #[cfg(unix)]
        {
            let target = admin.path().join("bootstrap-key.pem");
            std::os::unix::fs::symlink(
                &target,
                state_dir.join(crate::connection::tls::LEFT_KEY_FILE),
            )
            .expect("link");
            assert!(forget_left_in(state_dir).expect("the link deleted"));
            assert!(std::fs::symlink_metadata(
                state_dir.join(crate::connection::tls::LEFT_KEY_FILE)
            )
            .is_err());
            assert!(target.exists(), "what the link led to stays");
        }
    }

    /// `service uninstall` deletes the copy of the enrolment token an install left, through the
    /// held state directory, a link at its name as a link, and keeps everything else there.
    /// Verifies: SEC-enrolment-bootstrap-or-token
    #[test]
    fn an_uninstall_deletes_the_token_copy_an_install_left() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state_dir = dir.path().join("state");
        let config = ClientConfig {
            state_dir: state_dir.clone(),
            ..ClientConfig::default()
        };
        let token = crate::platform::locked::Locked::new(
            crate::platform::locked::SecretKind::EnrolmentToken,
            "ofe1.aWQ.c2VjcmV0".to_string(),
        );
        let copy = leave_token(&config, &token).expect("left");
        std::fs::write(state_dir.join(crate::platform::storage::UID_FILE), "kept").expect("uid");

        assert!(forget_left_in(&state_dir).expect("deleted"));
        assert!(
            std::fs::symlink_metadata(&copy).is_err(),
            "the copy is gone"
        );
        assert!(state_dir.join(crate::platform::storage::UID_FILE).exists());
        assert!(!forget_left_in(&state_dir).expect("nothing left"));

        #[cfg(unix)]
        {
            let target = dir.path().join("elsewhere");
            std::fs::write(&target, "kept").expect("write");
            std::os::unix::fs::symlink(&target, &copy).expect("link");
            assert!(forget_left_in(&state_dir).expect("the link deleted"));
            assert!(std::fs::symlink_metadata(&copy).is_err());
            assert_eq!(std::fs::read_to_string(&target).expect("kept"), "kept");
        }
    }

    /// `config` with the `[proxy]` of `toml`, checked as a load checks it.
    fn with_proxy(mut config: ClientConfig, toml: &str) -> ClientConfig {
        let section: crate::config::ClientConfig = toml::from_str(toml).expect("a [proxy] section");
        config.proxy = section
            .checked(
                Path::new("supervisor.toml"),
                true,
                crate::error::with_causes,
            )
            .expect("checks")
            .proxy;
        config
    }

    /// A run that answered a proxy enrols through it, Basic and its no-proxy list included,
    /// whatever the file says by then; one that answered no proxy enrols directly
    /// (CLT-proxy-tunnel-in-fleet-transport §10, CLT-service-accounts-sysusers-network §28).
    /// Verifies: CLT-proxy-tunnel-in-fleet-transport
    #[test]
    fn a_run_that_answered_a_proxy_enrols_through_it_whatever_the_file_says() {
        let account = tempfile::tempdir().expect("account");
        let admin = tempfile::tempdir().expect("admin");
        let (ca, _) = pair();
        let ca_path = admin.path().join("ca.pem");
        std::fs::write(&ca_path, &ca).expect("ca");
        let mut answered = crate::config::ProxyConfig::given(
            "http://127.0.0.1:3128",
            &["fleet.lan".to_string()],
            Some(("fleet", &account.path().join("proxy-password"))),
        )
        .expect("a proxy");
        answered
            .take_password(zeroize::Zeroizing::new("pr0xy-pw".to_string()))
            .expect("Basic");
        // What the account rewrote: another proxy, whose password file is no file to read.
        let rewritten = with_proxy(
            config(account.path(), &ca_path),
            "[proxy]\nurl = \"http://127.0.0.9:1\"\nusername = \"theirs\"\n\
             password_file = \"/dev/zero\"\n",
        );
        let written = |proxy| {
            enrolling(
                bootstrap(admin.path()),
                Written {
                    answered: Some(Answered {
                        endpoint: "wss://fleet.example.com/v1/opamp".to_string(),
                        ca: None,
                    }),
                    proxy,
                    ..Written::default()
                },
            )
        };

        let prepared = prepare_enrolling(&rewritten, &written(Some(answered)), &[account.path()])
            .expect("prepared from the answers");
        let proxy = prepared.http_proxy().expect("the answered proxy");
        assert_eq!(proxy.to_string(), "http://127.0.0.1:3128");
        assert!(proxy.authenticates());
        assert!(!proxy.tunnels("wss://fleet.lan/v1/opamp"));
        assert!(proxy.tunnels("wss://fleet.example.com/v1/opamp"));

        let prepared = prepare_enrolling(&rewritten, &written(None), &[account.path()])
            .expect("prepared from the answers");
        assert!(prepared.http_proxy().is_none(), "no proxy was answered");
    }

    /// A run that answered nothing enrols through the file's proxy, and reads the password file
    /// it names once, as the file's word: a link at its name is refused wherever it lies, and its
    /// target is not read (CLT-proxy-tunnel-in-fleet-transport §10,
    /// CLT-service-accounts-sysusers-network §11).
    /// Verifies: CLT-proxy-tunnel-in-fleet-transport, CLT-service-accounts-sysusers-network
    #[cfg(unix)]
    #[test]
    fn a_kept_file_s_proxy_password_is_read_once_through_no_link() {
        let account = tempfile::tempdir().expect("account");
        let admin = tempfile::tempdir().expect("admin");
        let (ca, _) = pair();
        let ca_path = admin.path().join("ca.pem");
        std::fs::write(&ca_path, &ca).expect("ca");
        let secret = admin.path().join("secret");
        std::fs::write(&secret, "not-for-the-proxy\n").expect("secret");
        let password = admin.path().join("proxy-password");
        std::fs::write(&password, "pr0xy-pw\n").expect("password");
        let link = admin.path().join("linked-password");
        std::os::unix::fs::symlink(&secret, &link).expect("link");
        let kept = |file: &Path| {
            with_proxy(
                config(account.path(), &ca_path),
                &format!(
                    "[proxy]\nurl = \"http://127.0.0.1:3128\"\nusername = \"fleet\"\n\
                     password_file = {:?}\n",
                    file.display().to_string()
                ),
            )
        };
        let written = enrolling(bootstrap(admin.path()), Written::default());

        let prepared =
            prepare_enrolling(&kept(&password), &written, &[account.path()]).expect("prepared");
        assert!(prepared.http_proxy().expect("the proxy").authenticates());

        let err = prepare_enrolling(&kept(&link), &written, &[account.path()])
            .expect_err("a link at the password file");
        assert!(err.contains("[proxy] password_file"), "{err}");
        assert!(!err.contains("not-for-the-proxy"), "{err}");
    }

    /// The token an install answered lands in the state directory as `enrolment-token`, its line
    /// alone, readable by its owner alone, and over a link at the name the link goes and its
    /// target stays as it was (SEC-enrolment-bootstrap-or-token §31,
    /// CLT-service-accounts-sysusers-network §15).
    /// Verifies: SEC-enrolment-bootstrap-or-token
    #[test]
    fn an_answered_token_is_left_in_the_state_directory_owner_only() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state_dir = dir.path().join("state");
        let config = ClientConfig {
            state_dir: state_dir.clone(),
            ..ClientConfig::default()
        };
        let token = crate::platform::locked::Locked::new(
            crate::platform::locked::SecretKind::EnrolmentToken,
            "ofe1.aWQ.c2VjcmV0".to_string(),
        );
        #[cfg(unix)]
        let target = {
            std::fs::create_dir_all(&state_dir).expect("state");
            let target = dir.path().join("elsewhere");
            std::fs::write(&target, "kept").expect("write");
            std::os::unix::fs::symlink(&target, state_dir.join("enrolment-token")).expect("link");
            target
        };
        let copy = leave_token(&config, &token).expect("left");
        assert_eq!(copy, state_dir.join("enrolment-token"));
        assert_eq!(
            std::fs::read_to_string(&copy).expect("read"),
            "ofe1.aWQ.c2VjcmV0\n"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let meta = std::fs::symlink_metadata(&copy).expect("meta");
            assert!(meta.is_file(), "the link was replaced");
            assert_eq!(meta.permissions().mode() & 0o777, 0o600);
            assert_eq!(std::fs::read_to_string(target).expect("read"), "kept");
        }
    }
}
