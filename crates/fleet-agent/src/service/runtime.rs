//! The daemon body (CLT-installed-service-and-layout): the same loop whether started standalone in
//! the foreground or under a service manager, stopping cleanly on a shutdown request instead of
//! running forever.
//!
//! systemd and launchd stop a service with `SIGTERM`; the Windows SCM delivers a Stop control.
//! Both funnel into one [`Shutdown`] handle the transports select on, so the clean-shutdown
//! `agent_disconnect` goodbye (the Baseline's final message) fires on every stop path, not only
//! on Ctrl-C.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::shutdown::{shutdown_channel, Shutdown};

use crate::config::{ClientConfig, HeldBootstrapIdentity};
use crate::connection;
use crate::connection::transport::{self, RunOutcome};
use crate::supervisor;

/// What a daemon run needs to know: where the configuration file is, and an optional state-dir
/// override (`--state-dir`, baked into installed units so they never depend on a relative path).
#[derive(Debug, Clone)]
pub struct RunSpec {
    /// Path to `supervisor.toml` (SRV-configuration-toml-and-environment); defaults apply if the
    /// file does not exist.
    pub config_path: PathBuf,
    /// Overrides the configuration file's `state_dir` when present.
    pub state_dir: Option<PathBuf>,
    /// Started by the machine's service manager rather than by a person
    /// (CLT-installed-service-and-layout). Set from the hidden `--service` marker `service install`
    /// writes into the command line on every platform, and the whole of the condition for writing
    /// the log file: it says no terminal is watching.
    pub service: bool,
    /// The second service every Managed Process is started through, where a process account is
    /// registered (CLT-service-accounts-sysusers-network §18): from the hidden `--agents-socket`
    /// and `--process-uid` — on
    /// Windows `--process-sid` — that `service install --process-account` writes into the command
    /// line.
    pub agents: Option<AgentsChannel>,
}

/// Where the second service listens — its socket, or its named pipe on Windows — and the account
/// it must answer as: its uid, or its SID (CLT-service-accounts-sysusers-network §19).
#[derive(Debug, Clone)]
pub struct AgentsChannel {
    pub socket: PathBuf,
    pub process: crate::supervisor::channel::Account,
}

/// How a daemon run ended, which decides how the process leaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    /// The operator stopped it. A clean exit, and the service manager leaves it stopped.
    Normal,
    /// A self-update switched to a new version (CLT-self-update-one-lifecycle). The process must
    /// exit *non-zero* so the manager's restart-on-failure brings the new version up: none of the
    /// three managers offers "restart on success", and issuing the restart from inside the unit
    /// deadlocks.
    RestartForUpdate,
}

/// Starts Gateway Mode when `[gateway]` arms it (CLT-modes-and-gateway-bounds), or nothing when it
/// does not.
///
/// It runs as its own task rather than inside the transport loop: the downstream endpoint's
/// lifetime is the process's, not one upstream connection's, and an Agent behind the Gateway must
/// not lose its endpoint because this Client's own connection dropped.
fn spawn_gateway(
    config: &ClientConfig,
    shutdown: &Shutdown,
) -> Option<tokio::task::JoinHandle<()>> {
    if config.gateway.is_none() {
        // No Gateway, no `gateway` point (CLT-client-measures §26).
        crate::observability::telemetry::CERTIFICATES
            .forget(crate::observability::telemetry::CertificateRole::Gateway);
        return None;
    }
    let config = std::sync::Arc::new(config.clone());
    let shutdown = shutdown.clone();
    Some(tokio::spawn(async move {
        if let Err(e) = crate::gateway::run(config, shutdown).await {
            tracing::error!(error = %e, "gateway mode stopped");
        }
    }))
}

/// The stack of every thread the daemon runs on: the 8 MiB a Linux main thread has, where the
/// daemon has always run. Windows gives its main thread 1 MiB and the thread the SCM starts a
/// service on no more, and the daemon's future overflowed that the moment it applied offered
/// connection settings — so the daemon never runs on a thread whose stack it did not choose.
pub const DAEMON_STACK_SIZE: usize = 8 * 1024 * 1024;

/// The runtime the daemon runs on, its worker threads sized by [`DAEMON_STACK_SIZE`]. Both entry
/// points build it: [`run_foreground`] and the Windows SCM shim.
///
/// # Errors
/// Returns an error if the runtime cannot be built.
/// How long the end of a run waits for the runtime's remaining work before it leaves it behind.
///
/// A read of a Managed Process's output can outlive the run: on Windows the pipe is read on the
/// blocking pool, and a process the program left behind keeps the pipe open. Dropping the runtime
/// would wait for that read without end (CLT-client-measures §29). The processes are
/// stopped by then; what is left is a read nobody needs.
pub const RUNTIME_SHUTDOWN: std::time::Duration = std::time::Duration::from_secs(5);

pub fn daemon_runtime() -> Result<tokio::runtime::Runtime, String> {
    daemon_builder()
        .build()
        .map_err(|e| format!("cannot build the tokio runtime: {e}"))
}

fn daemon_builder() -> tokio::runtime::Builder {
    let mut builder = tokio::runtime::Builder::new_multi_thread();
    builder.enable_all().thread_stack_size(DAEMON_STACK_SIZE);
    builder
}

/// The runtime the second service runs on under the SCM: [`daemon_runtime`]'s, each of whose
/// threads closes itself to the process account as its first act
/// (CLT-service-accounts-sysusers-network).
///
/// # Errors
/// Returns an error if the runtime cannot be built.
#[cfg(windows)]
pub fn agents_runtime() -> Result<tokio::runtime::Runtime, String> {
    daemon_builder()
        .on_thread_start(crate::supervisor::channel::windows::close_this_thread)
        .build()
        .map_err(|e| format!("cannot build the tokio runtime: {e}"))
}

/// Runs `daemon` as a task on one of [`daemon_runtime`]'s workers instead of on the thread that
/// blocks on the runtime, whose stack belongs to the platform. A panic in it stays a panic.
pub async fn on_a_worker<F>(daemon: F) -> F::Output
where
    F: std::future::Future + Send + 'static,
    F::Output: Send + 'static,
{
    match tokio::spawn(daemon).await {
        Ok(output) => output,
        Err(e) => std::panic::resume_unwind(e.into_panic()),
    }
}

/// Build the runtime and run the daemon until the platform shutdown signal (`SIGTERM`/`SIGINT` on
/// Unix, Ctrl-C on Windows). The standalone foreground path; the Windows SCM shim supplies its own
/// runtime and shutdown source and calls [`run_until_shutdown`] directly.
///
/// # Errors
/// Returns an error if the runtime cannot be built or the daemon fails to start.
pub fn run_foreground(spec: RunSpec) -> Result<(), String> {
    let runtime = daemon_runtime()?;
    let exit = runtime.block_on(async {
        let (tx, shutdown) = shutdown_channel();
        let stop = shutdown_signal();
        tokio::spawn(async move {
            stop.await;
            let _ = tx.send(true);
        });
        #[cfg(unix)]
        ignore_sighup();
        on_a_worker(run_until_shutdown(spec, shutdown)).await
    });
    runtime.shutdown_timeout(RUNTIME_SHUTDOWN);
    let exit = exit?;
    if exit == Exit::RestartForUpdate {
        // Not an error, but it has to look like one: systemd's `Restart=on-failure` and launchd's
        // `KeepAlive{SuccessfulExit:false}` are the only "bring it back" either offers, and a
        // clean exit is precisely what tells them not to (CLT-installed-service-and-layout,
        // CLT-self-update-one-lifecycle).
        tracing::info!("exiting so the service manager starts the newly installed version");
        std::process::exit(crate::packages::update::EXIT_RESTART_FOR_UPDATE);
    }
    Ok(())
}

/// Opens the Client's own log file for a service run (CLT-installed-service-and-layout).
///
/// **A log that cannot be written never stops the Client.** A directory the installer did not make
/// writable, or a full disk, is reported on stderr — which the SCM discards, which is the whole
/// problem, so it also stays visible to anyone running the same command by hand — and the run
/// continues. A monitoring agent that refuses to start because it could not open its own log has
/// turned a diagnostic into an outage.
fn start_log_file(config: &crate::config::ClientConfig) {
    if !config.logging.enabled {
        return;
    }
    let dir = config
        .logging
        .dir
        .clone()
        .unwrap_or_else(|| crate::observability::logging::default_dir(&config.state_dir));
    let supervisors: Vec<&str> = config
        .supervisors
        .iter()
        .map(|block| block.name.as_str())
        .collect();
    let private = match crate::observability::logging::is_private(
        &dir,
        &config.state_dir,
        &config.supervisors_root(),
        &supervisors,
        config.process_account_group.is_some(),
    ) {
        Ok(private) => private,
        Err(e) => {
            tracing::warn!(error = %e, "running without a log file");
            return;
        }
    };
    let bounds = crate::observability::logging::Bounds {
        keep_days: config.logging.keep,
        max_file_bytes: config.logging.max_file_bytes,
        max_total_bytes: config.logging.max_total_bytes,
    };
    match crate::observability::logging::open(&dir, bounds, private) {
        Ok(dir) => tracing::info!(
            dir = %dir.display(),
            keep = bounds.keep_days,
            max_file_bytes = bounds.max_file_bytes,
            max_total_bytes = bounds.max_total_bytes,
            "logging to file"
        ),
        Err(e) => tracing::warn!(error = %e, "running without a log file"),
    }
}

/// What this process is and what it will use, in one line each, before it uses any of it.
///
/// **The version is the point of the first line.** It rides in every report to the Server and names
/// the directory this binary runs from (CLT-service-accounts-sysusers-network), and logged here it
/// lets the file a self-update
/// leaves behind (CLT-self-update-one-lifecycle, CLT-installed-service-and-layout) be attributed to
/// the version that wrote it, which is the situation that file exists for. The rest of the line is
/// what an operator otherwise has to reconstruct from the command line of a service they did not
/// start.
///
/// **The second line is the trust and the identity in force**, resolved through the same two
/// accessors the transports build their TLS from (SEC-tls13-transports-bounded,
/// SEC-admission-bootstrap-ca-optional) rather than read off the configuration — so it states what
/// *will* be presented, including a Server-issued certificate that no `supervisor.toml` mentions.
/// Without it, a handshake that fails because the identity is not the one anybody assumed is
/// diagnosed from the peer's error message, which is written by the end that knows least about it.
fn announce(config: &ClientConfig, config_path: &std::path::Path) {
    // A missing file is not an error — `ClientConfig::load` runs on defaults, deliberately, so a
    // Client can start before anything is written. It is worth a word all the same: a mistyped
    // `--config` produces exactly this, and the result is a Client that starts cleanly, points at
    // the default endpoint and supervises nothing, which reads like a healthy start. Said here
    // rather than in `config`, which parses and does not log.
    if !config_path.exists() {
        tracing::warn!(
            config = %config_path.display(),
            "no configuration file there; running on defaults"
        );
    }
    tracing::info!(
        version = fleet_core::version::current(),
        config = %config_path.display(),
        state_dir = %config.state_dir.display(),
        endpoint = %config.endpoint,
        supervisors = config.supervisors.len(),
        "client starting"
    );
    let (trust, identity) = tls_posture(config);
    tracing::info!(trust = %trust, client_certificate = %identity, "outbound tls");
}

/// What the transports will trust, and what they will present — as the two strings the line above
/// reports.
///
/// Its own function because it makes a claim worth a test: the certificate named here is whichever
/// [`ClientConfig::client_identity`] resolves to, which prefers the **Server-issued** one in the
/// state directory over anything `[tls]` names (SEC-admission-bootstrap-ca-optional). A line that
/// reported the configured certificate while the connection presented the issued one would be worse
/// than no line at all.
fn tls_posture(config: &ClientConfig) -> (String, String) {
    let trust = config.ca_file().map_or_else(
        || "the built-in roots".to_string(),
        |ca| ca.display().to_string(),
    );
    let identity = config.client_identity().map_or_else(
        || "none".to_string(),
        |(cert, _)| cert.display().to_string(),
    );
    (trust, identity)
}

/// What a run does when its configuration cannot be read: resolve the update in flight anyway, so
/// the failure counts (CLT-self-update-one-lifecycle).
///
/// Returns `RestartForUpdate` when that resolution rolled the Client back — the pointer now names
/// the version that *could* read this file, and the manager must start it — and otherwise hands the
/// configuration error back to be reported and exited on, one attempt closer to that rollback.
///
/// Without this, the net catches everything except the one failure a *new* version is most likely
/// to bring: a file it refuses. A removed configuration key is exactly that
/// ([CLT-plugins-act-through-the-core](../../../../docs/adr/CLT-plugins-act-through-the-core.md)),
/// and for some kinds there is no block both versions accept, so the cutover per host cannot be
/// avoided — only caught.
fn unreadable_config(spec: &RunSpec, error: String) -> Result<Exit, String> {
    let state_dir = recovery_state_dir(spec);
    tracing::error!(error = %error, state_dir = %state_dir.display(), "cannot read the configuration");
    // The file that names this version's deadline did not load; the default stands in for it.
    let deadline = ClientConfig::default().probation_deadline();
    ended_before_probation(&state_dir, deadline, error)
}

/// Ends a run that failed before its update marker was resolved, resolving the marker first.
///
/// A start that fails before `on_start` would otherwise leave without counting the attempt: the
/// manager restarts the version that fails, for ever, and the rollback of
/// CLT-self-update-one-lifecycle §27 never fires. So the failure is a failed attempt like any
/// other.
fn ended_before_probation(
    state_dir: &Path,
    deadline: std::time::Duration,
    error: String,
) -> Result<Exit, String> {
    match crate::packages::update::installer::on_start(state_dir, deadline) {
        Ok((crate::packages::update::installer::Startup::RolledBack(_), _)) => {
            Ok(Exit::RestartForUpdate)
        }
        // Counted, or nothing was in flight. Either way this run cannot continue.
        _ => Err(error),
    }
}

/// The steps of a start that run between loading the configuration and resolving the update
/// marker. Each may fail on a version that the previous one did not fail on, so the caller counts
/// a failure here as a failed update attempt ([`ended_before_probation`]).
///
/// Returns how a Client that is not enrolled enrols before anything else runs: with the bootstrap
/// identity an install left it (CLT-install-uninstall-scripts §14), or with the enrolment token its
/// `[enrolment]` names, read now (SEC-enrolment-bootstrap-or-token §31).
fn before_probation(
    spec: &RunSpec,
    config: &mut ClientConfig,
) -> Result<Option<Enrolling>, String> {
    // What the Client shares with the Managed Processes belongs to the process account's group
    // (CLT-service-accounts-sysusers-network §21), from before anything is written.
    if let Some(agents) = &spec.agents {
        config.process_account_group = Some(process_account_group(&agents.process)?);
    }
    // A certificate swap a crash cut short is completed before the identity in force is read.
    crate::connection::csr::recover(&config.state_dir)?;
    // An enrolled Client deletes what it was left, and one that is not enrols with it.
    if let Some(left) = super::enrol::take_left(config)? {
        return Ok(Some(Enrolling::Left(left)));
    }
    // The token is read once, by the Client's own account, and only while it is needed
    // (SEC-enrolment-bootstrap-or-token §31).
    if config.enrolment_token_file().is_some() && !config.is_enrolled() {
        config
            .read_enrolment_token()
            .map_err(|e| format!("{}: {e}", spec.config_path.display()))?;
        return Ok(Some(Enrolling::Token));
    }
    // Without a client certificate the Server refuses this Client; it says so and stops rather
    // than retrying for ever (SEC-admission-bootstrap-ca-optional).
    config
        .check_admission()
        .map_err(|e| format!("{}: {e}", spec.config_path.display()))?;
    Ok(None)
}

/// How a start that is not enrolled enrols before anything else runs.
enum Enrolling {
    /// With the bootstrap identity `service install --no-wait` left (CLT-install-uninstall-scripts
    /// §14).
    Left(HeldBootstrapIdentity),
    /// With the enrolment token the configuration holds, read into it
    /// (SEC-enrolment-bootstrap-or-token §31).
    Token,
}

/// Deletes the enrolment token file of a Client that connected with its issued certificate
/// (SEC-enrolment-bootstrap-or-token §31), logging the deletion, or a warning naming the file it
/// cannot delete. A Client without `[enrolment]` or not enrolled deletes nothing.
fn forget_spent_token(config: &ClientConfig) {
    if !config.is_enrolled() {
        return;
    }
    match config.forget_enrolment_token() {
        Ok(Some(file)) => tracing::info!(
            file = %file.display(),
            "deleted the enrolment token file: this Client connects with its issued certificate"
        ),
        Ok(None) => {}
        Err(e) => tracing::warn!(error = %e, "the enrolment token file stays on this host"),
    }
}

/// Where to look for the update marker when the configuration did not load.
///
/// Three sources, in the order of how much they can be trusted to be right. `--state-dir` is what
/// an installed service passes (`service install` bakes it into the unit), so the case that matters
/// — a service updating itself into a file it cannot read — is answered by the command line alone.
/// A foreground run falls back to reading **only** `state_dir` out of the file, leniently: the file
/// that fails to load usually parses as TOML and fails on a key's meaning, so its own answer is
/// still there to be read. What is left is the default, which is right for a Client that never
/// named one.
fn recovery_state_dir(spec: &RunSpec) -> PathBuf {
    if let Some(dir) = &spec.state_dir {
        return dir.clone();
    }
    std::fs::read_to_string(&spec.config_path)
        .ok()
        .and_then(|text| text.parse::<toml::Table>().ok())
        .and_then(|table| {
            table
                .get("state_dir")
                .and_then(toml::Value::as_str)
                .map(PathBuf::from)
        })
        .unwrap_or_else(|| ClientConfig::default().state_dir)
}

/// Load the configuration, build the Engine (the configured Supervisors, or the self-Agent when
/// none are), and run the transport the endpoint selects (SEC-tls13-transports-bounded) until
/// `shutdown` fires.
///
/// # Errors
/// Returns an error if the configuration cannot be loaded or the Agent state cannot be restored.
pub async fn run_until_shutdown(spec: RunSpec, mut shutdown: Shutdown) -> Result<Exit, String> {
    heal_torn_pointer();
    let mut config = match load_effective_config(&spec) {
        Ok(config) => config,
        // A version that cannot read this host's file is a failed update like any other, and one
        // the probation of CLT-self-update-one-lifecycle would not see on its own: the load happens
        // before `on_start`, so the process would leave before the attempt was counted, the manager
        // would restart it, and the host would stay on a version that never reaches the Server to
        // say so.
        Err(error) => return unreadable_config(&spec, error),
    };
    // From here on a panic leaves its record for the next run (CLT-panic-logged-ended-reported §3).
    crate::observability::logging::record_panics_in(&config.state_dir);
    let left = match before_probation(&spec, &mut config) {
        Ok(left) => left,
        Err(error) => {
            return ended_before_probation(&config.state_dir, config.probation_deadline(), error)
        }
    };
    if spec.service {
        start_log_file(&config);
    }
    // After the log file, so the line that says which version is running is the first line *in the
    // file* — a log whose opening line is already about work in progress starts one step too late.
    announce(&config, &spec.config_path);
    // A Client that is not enrolled enrols with the identity the install left, or with its
    // enrolment token, in the log the operator reads its key fingerprint from, and starts no
    // Supervisor until the issued certificate is stored (CLT-install-uninstall-scripts §14,
    // SEC-enrolment-bootstrap-or-token §31).
    if let Some(enrolling) = left {
        let enrolled = match enrolling {
            Enrolling::Left(identity) => {
                super::enrol::with_left(config.clone(), identity, shutdown.clone()).await
            }
            Enrolling::Token => super::enrol::with_token(config.clone(), shutdown.clone()).await,
        };
        match enrolled {
            Ok(true) => {}
            // Stopped while it waited for the approval: the next start resumes the request.
            Ok(false) => return Ok(Exit::Normal),
            Err(error) => {
                return ended_before_probation(
                    &config.state_dir,
                    config.probation_deadline(),
                    error,
                )
            }
        }
        // The start goes on as one on the issued certificate, with the configuration in force
        // now: the enrolment may have taken offered connection settings.
        config = match load_effective_config(&spec) {
            Ok(config) => config,
            Err(error) => return unreadable_config(&spec, error),
        };
        if let Err(error) = before_probation(&spec, &mut config) {
            return ended_before_probation(&config.state_dir, config.probation_deadline(), error);
        }
    }
    // Connected with the issued certificate by now, or on an earlier start: the token is spent
    // (SEC-enrolment-bootstrap-or-token §31).
    forget_spent_token(&config);
    // Once per start, not per reconnect: a leftover [auth] is ignored and nothing from it is sent
    // (SEC-admission-bootstrap-ca-optional §3).
    if let Some(notice) = config.leftover_auth_notice() {
        tracing::warn!(config = %spec.config_path.display(), "{notice}");
    }

    // Resolve any self-update in flight before anything else runs (CLT-self-update-one-lifecycle):
    // this process may be a freshly installed version on probation, or the previous one brought
    // back after a rollback. The new version reads its deadline from its own file
    // (CLT-self-update-one-lifecycle §28).
    let deadline = config.probation_deadline();
    let (startup, record) =
        crate::packages::update::installer::on_start(&config.state_dir, deadline)?;
    let (probation, owed_outcome) = match startup {
        crate::packages::update::installer::Startup::Ordinary => (None, None),
        crate::packages::update::installer::Startup::OnProbation(marker) => (Some(*marker), None),
        crate::packages::update::installer::Startup::Outcome(outcome) => (None, Some(*outcome)),
        // `current` now names the previous version and this one is not it. Nothing is served
        // from here; the manager restarts and the version it starts reports the failure.
        crate::packages::update::installer::Startup::RolledBack(_) => {
            return Ok(Exit::RestartForUpdate)
        }
    };
    // A version on probation is watched against its deadline from the switch, only while
    // self-update is armed: nothing else commits it (CLT-self-update-one-lifecycle §30).
    let probation_left = probation
        .as_ref()
        .filter(|_| config.self_update_package().is_some())
        .map(|marker| {
            marker.deadline_left(deadline, crate::packages::update::installer::unix_now())
        });
    // The deadline ends the run as an ordinary stop does, so the Supervisors stop and say goodbye.
    // It is wired in before the Engine is built, so every part of the run sees the one shutdown.
    let past_deadline = Arc::new(AtomicBool::new(false));
    let (deadline_passed, passed) = tokio::sync::oneshot::channel::<()>();
    if probation_left.is_some() {
        shutdown = or_past_deadline(
            shutdown,
            async move {
                if passed.await.is_err() {
                    std::future::pending::<()>().await;
                }
            },
            Arc::clone(&past_deadline),
        );
    }

    // A Client the self-update left behind ends as for its own update, through the shutdown that
    // stops its Supervisors and says goodbye (CLT-service-accounts-sysusers-network §17).
    let left_behind = Arc::new(AtomicBool::new(false));
    let spawner = match &spec.agents {
        Some(agents) => {
            let (spawner, told) = through_the_second_service(agents);
            shutdown = or_left_behind(shutdown, told, Arc::clone(&left_behind));
            spawner
        }
        None => supervisor::process::Spawner::Local,
    };
    let mut engine = supervisor::build_engine(&config, &shutdown, spawner)?;
    // The state directory stands now: a torn end of the audit record is repaired before the
    // run records anything (SEC-audit-records-chained §21).
    crate::observability::audit::open(&config.state_dir);
    // The floor of each Agent type (PKG-versions-high-water-mark-floor §17): read from `state_dir`
    // once, fetched from the endpoint as it falls due, and held to by every Agent of this Client.
    // With the ML-DSA-65 key, a floor is kept only when both its signatures verify
    // (SEC-post-quantum-hybrid §24).
    let floors = Arc::new(
        crate::packages::floors::FloorFile::open(
            &config.state_dir,
            config.package_key().map(<[u8]>::to_vec),
        )
        .with_ml_dsa_key(
            config.package_key_ml_dsa().map(<[u8]>::to_vec),
            hivevm_pki::ml_dsa::available(),
        ),
    );
    engine.set_floors(floors.clone());
    // The refusals the Agents decide go on the audit record (SEC-audit-records-chained §18).
    engine.set_audit(Arc::new(crate::observability::audit::AuditFile::new(
        &config.state_dir,
    )));
    // A panic of an earlier run is counted once and shown until the version changes
    // (CLT-panic-logged-ended-reported §6 to §8). After `on_start`, since a run that rolls back
    // ends before it reports anything.
    if let Some(note) = take_up_last_panic(
        &config.state_dir,
        fleet_core::version::current(),
        crate::observability::telemetry::count_panic,
    ) {
        engine.report_last_panic(note);
    }
    if let Some(agent_type) = config.self_update_package() {
        engine.arm_self_update(
            crate::packages::update::installer::Installer::new(
                config.state_dir.clone(),
                config.packages.as_ref().and_then(|p| p.archive_key.clone()),
                probation,
                deadline,
            )
            .with_floors(agent_type, floors.clone()),
        );
    }
    if let Some(left) = probation_left {
        let watch = engine.watch_probation();
        tokio::spawn(async move {
            crate::packages::update::installer::watch_deadline(watch, left).await;
            let _ = deadline_passed.send(());
        });
    }
    // There is no unsigned posture (PKG-signed-packages-and-delivery,
    // CLT-self-update-one-lifecycle): without `[packages] verification_key` no Agent of this Client
    // takes packages, its own self-update included. Said once at startup, since the Server only
    // sees an Agent that declares no package capability.
    if config.package_key().is_none() {
        tracing::warn!(
            "taking no packages and no self-update: [packages] verification_key is not set, and \
             nothing is installed without a signature. Set it to the hex Ed25519 key \
             your packages are signed with."
        );
    }
    // The start hands on the outcome of the record it read, and holds its retry and its echo
    // (CLT-self-update-one-lifecycle §24). The retry is held only while self-update is armed.
    let retry_delay = config
        .self_update_package()
        .and_then(|_| config.rollback_retry());
    let now = crate::packages::update::installer::unix_now();
    let held =
        crate::packages::update::installer::hand_over(&config.state_dir, record, retry_delay, now);
    // A failed self-update's echo outlasts a restart: every start echoes the recorded one from
    // the first report (CLT-self-update-one-lifecycle §39). Held before an owed outcome
    // is reported, which records the same echo only when none stands.
    if let Some(aggregate) = held.echo {
        engine.hold_echo(aggregate);
    }
    if let Some(outcome) = &owed_outcome {
        // The install finished in another process; this one owes the Server its terminal status.
        // Counted here, once, where the outcome is handed on: the process that rolled back ended
        // before any destination was in force (CLT-client-measures §15).
        if let Some(result) = outcome.failure() {
            crate::observability::telemetry::count_self_update(result);
        }
        engine.report_self_update_outcome(
            hex::decode(&outcome.package_hash_hex).unwrap_or_default(),
            hex::decode(&outcome.all_packages_hash_hex).unwrap_or_default(),
            match &outcome.error {
                None => Ok(outcome.version.clone()),
                Some(error) => Err(error.clone()),
            },
        );
    }
    // A reported rollback earns one retry, and a start holds the one recorded, so its delay holds
    // across restarts (CLT-self-update-one-lifecycle §41, §42).
    if let (Some(retry), Some(delay)) = (held.retry, retry_delay) {
        let aggregate = hex::decode(&retry.all_packages_hash_hex).unwrap_or_default();
        if let Some(watch) = engine.hold_retry(aggregate, retry.spent) {
            let left = retry.left(delay, now);
            tokio::spawn(crate::packages::update::installer::watch_retry(watch, left));
        }
    }
    // Own telemetry (CLT-client-measures) is owned here rather than by a transport loop, because
    // the destinations outlive a connection: a reconnect must not tear the exporters down, and a
    // verified new offer is what replaces them.
    let telemetry = crate::observability::telemetry::Telemetry::new();
    // Without a `System` there is no pid to sample, so every tick records nothing: what `sample`
    // does for a pid the platform cannot find.
    let mut system = sysinfo::System::new().ok();
    let sampling = engine.sampling_handle();
    let measured = engine.measured_handle();

    // Gateway Mode (CLT-modes-and-gateway-bounds), if armed: a downstream endpoint and an upstream
    // pool, running beside everything else. It is restarted when a verified offer moves this
    // Client's endpoint, since the pool dials that endpoint and would otherwise keep reaching for
    // the old one.
    let mut gateway = spawn_gateway(&config, &shutdown);
    // The ends kept as each certificate loads are checked once an hour; the first check of each
    // runs as it is kept (CLT-client-measures §28).
    tokio::spawn(check_certificate_ends(shutdown.clone()));
    if let Some(stored) = connection::settings::load(&config.state_dir) {
        // A restarted Client reports the persisted settings APPLIED, so the Server does not
        // re-offer what it already runs (SEC-connection-settings-never-plaintext).
        engine.adopt_connection_settings(&stored.hash);
        // …and resumes reporting to the destinations it was last told about, before it has spoken
        // to anyone: telemetry from a Client that cannot reach the Server is the useful kind.
        let refused = telemetry.apply(&stored, &engine.self_description(), &config);
        if !refused.is_empty() {
            // And the Server hears about it. The line above just reported these settings APPLIED;
            // saying nothing here would have this Client claim, on every reconnect for the life of
            // the state directory, that a destination is in force which it refused to use
            // (CLT-client-measures: refused *and reported*).
            let error = refused.join("; ");
            tracing::warn!(reason = %error, "not reporting own telemetry");
            engine.connection_settings_outcome(&stored.hash, Err(&error));
        }
    }
    for uid in engine.uids() {
        tracing::info!(agent = %uid, "starting");
    }

    loop {
        // The sampler runs beside the transport, not inside it: process metrics are about the host,
        // and a Client that has lost its connection is exactly when they are worth having.
        let outcome = sample_beside(
            transport::run(
                &mut engine,
                &mut config,
                &mut shutdown,
                &telemetry,
                Some(&floors),
            ),
            telemetry.sample_interval(),
            || telemetry.reporting(),
            // What the adapters measured is drained on every tick: recorded where a metrics
            // destination is in force, and nowhere otherwise (CLT-client-measures §15).
            || {
                let drained: Vec<_> = measured
                    .lock()
                    .map(|mut queue| queue.drain(..).collect())
                    .unwrap_or_default();
                for measure in &drained {
                    crate::observability::telemetry::record(measure);
                }
            },
            || {
                telemetry.sample_client();
                let Some(system) = system.as_mut() else {
                    return;
                };
                let targets = sampling.lock().map(|t| t.clone()).unwrap_or_default();
                for target in &targets {
                    telemetry.sample(system, target);
                }
            },
        )
        .await?;
        match outcome {
            // Both exits flush first: the batch exporters hold spans and log records that have not
            // left yet, and a process that simply returns drops them. The stop path is exactly when
            // the last records are worth having — a crash-and-restart is what they explain.
            RunOutcome::Shutdown => {
                // Past the deadline, `current` points back before the exit asks for the restart
                // that starts the previous version (CLT-self-update-one-lifecycle §30).
                let rolled_back =
                    past_deadline.load(Ordering::SeqCst) && engine.roll_back_past_deadline();
                telemetry.shutdown();
                if rolled_back || left_behind.load(Ordering::SeqCst) {
                    return Ok(Exit::RestartForUpdate);
                }
                return Ok(Exit::Normal);
            }
            RunOutcome::RestartForUpdate => {
                telemetry.shutdown();
                return Ok(Exit::RestartForUpdate);
            }
            // Verified connection settings took effect (SEC-connection-settings-never-plaintext):
            // re-resolve the effective configuration — endpoint, certificate, intervals, possibly
            // the other transport — and reconnect. The Engine (and its Managed Processes) carries
            // on.
            RunOutcome::Reconfigured => {
                config = load_effective_config(&spec)?;
                // The telemetry destinations of the same offer are already in force: since
                // SEC-connection-settings-never-plaintext `process_connection_offer` applies them
                // before it asks for the reconnect, and it composes the one acknowledgement that
                // names anything refused. Re-applying here would be a no-op through `in_force`
                // whose only visible effect was a `warn!` with no acknowledgement attached — which
                // was the bug.
                if let Some(handle) = gateway.take() {
                    handle.abort();
                    // The listener is only released once the task has unwound; binding the new
                    // one before that races an "address already in use" that nothing retries.
                    let _ = handle.await;
                }
                gateway = spawn_gateway(&config, &shutdown);
                if config.heartbeat_interval_secs > 0 {
                    // An offered interval may enable what the file had disabled; the capability
                    // follows (the reverse never happens — 0 means "not offered").
                    engine.declare_capability_all(
                        hivevm_opamp::proto::AgentCapabilities::ReportsHeartbeat,
                    );
                }
            }
        }
    }
}

/// Takes up the record of an earlier run's panic in `state_dir` (CLT-panic-logged-ended-reported).
///
/// - A record not yet counted is counted through `count` and marked counted.
/// - A record of another version than `version` is removed, and nothing is reported.
/// - A record of `version` returns what the Client Agent's `last_error` says about it.
///
/// A record that cannot be marked or removed is left; the run goes on.
fn take_up_last_panic(state_dir: &Path, version: &str, count: impl FnOnce()) -> Option<String> {
    use crate::observability::logging::LastPanic;
    let mut record = LastPanic::read(state_dir)?;
    let counted_now = !record.counted;
    if counted_now {
        count();
        record.counted = true;
    }
    if record.version != version {
        if counted_now {
            panic_found(state_dir, &record);
        }
        if let Err(e) = LastPanic::remove(state_dir) {
            tracing::warn!(error = %e, "cannot remove the record of an earlier version's panic");
        }
        return None;
    }
    if counted_now {
        tracing::warn!(
            place = %record.place, time = %record.time, message = %record.message,
            "an earlier run of this version panicked"
        );
        panic_found(state_dir, &record);
        if let Err(e) = record.write(state_dir) {
            tracing::warn!(error = %e, "cannot mark the record of a panic counted");
        }
    }
    Some(format!(
        "panicked at {}, {}: {}",
        record.place, record.time, record.message
    ))
}

/// Puts a panic an earlier run left on the audit record (SEC-audit-records-chained §18).
fn panic_found(state_dir: &Path, record: &crate::observability::logging::LastPanic) {
    crate::observability::audit::record(
        state_dir,
        crate::observability::audit::Entry::new("panic.found", "found")
            .text("version", &record.version)
            .text("panicked_at", &record.time)
            .text("place", &record.place)
            .text("message", &record.message),
    );
}

/// How often the kept certificate ends are checked against their validity
/// (CLT-client-measures §28).
const CERTIFICATE_CHECK_INTERVAL: std::time::Duration = std::time::Duration::from_secs(3600);

/// Warns once an hour about each kept certificate with less than a sixth of its validity left,
/// until `shutdown` fires (CLT-client-measures §28).
async fn check_certificate_ends(mut shutdown: Shutdown) {
    let start = tokio::time::Instant::now() + CERTIFICATE_CHECK_INTERVAL;
    let mut tick = tokio::time::interval_at(start, CERTIFICATE_CHECK_INTERVAL);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            _ = tick.tick() => {}
            () = shutdown.requested() => return,
        }
        crate::connection::csr::warn_near_end(
            &crate::observability::telemetry::CERTIFICATES,
            crate::observability::telemetry::unix_seconds(),
        );
    }
}

/// Drives `transport` to its end, calling `sample` every `interval` while `reporting` says a
/// destination is in force (CLT-client-measures).
///
/// `reporting` is asked on every tick, not once: a destination offered over the connection that is
/// running comes into force halfway through `transport`. Asked once — as a `select!` precondition,
/// which disables its branch for the whole of the call — sampling started only on the next
/// reconnect, and a Client told where to report over a connection that held reported no metrics.
async fn sample_beside<T>(
    transport: impl std::future::Future<Output = T>,
    interval: std::time::Duration,
    reporting: impl Fn() -> bool,
    mut drain: impl FnMut(),
    mut sample: impl FnMut(),
) -> T {
    tokio::pin!(transport);
    let mut tick = tokio::time::interval(interval);
    tick.tick().await; // the first tick is immediate; sample on the ones after it
    loop {
        tokio::select! {
            outcome = &mut transport => return outcome,
            _ = tick.tick() => {
                drain();
                if reporting() {
                    sample();
                }
            }
        }
    }
}

/// The configuration in force: `supervisor.toml` (SRV-configuration-toml-and-environment), with the
/// `[proxy]` password read, the `--state-dir` override, and the persisted Server-offered connection
/// settings on top (SEC-connection-settings-never-plaintext).
fn load_effective_config(spec: &RunSpec) -> Result<ClientConfig, String> {
    let mut config = ClientConfig::load(&spec.config_path)?;
    // The running Client's own read of the proxy password, which no load does
    // (CLT-proxy-tunnel-in-fleet-transport §7).
    config
        .read_proxy_password()
        .map_err(|e| format!("{}: {e}", spec.config_path.display()))?;
    if let Some(state_dir) = &spec.state_dir {
        config.state_dir = state_dir.clone();
    }
    if let Some(stored) = connection::settings::load(&config.state_dir) {
        connection::settings::apply(&mut config, &stored);
    }
    Ok(config)
}

/// CLT-service-accounts-sysusers-network self-heal: when running from a versioned install layout,
/// make sure `current`
/// resolves to the directory this binary actually runs from — a crash mid-switch otherwise
/// leaves the pointer torn. Best-effort: a plain foreground run outside a layout is untouched.
fn heal_torn_pointer() {
    let Ok(exe) = super::layout::running_exe() else {
        return;
    };
    let Some((layout, running_dir)) = super::layout::Layout::enclosing(&exe) else {
        return;
    };
    match layout.heal_current(&running_dir) {
        Ok(true) => tracing::warn!(
            current = %layout.current().display(),
            "repaired the current pointer after a torn version switch"
        ),
        Ok(false) => {}
        Err(e) => tracing::warn!(error = %e, "cannot verify the current pointer"),
    }
}

/// The primary group of the process account `uid` names, from the password database: the group
/// the Client shares what the Managed Processes read with
/// (CLT-service-accounts-sysusers-network §21). The registration
/// names the account by its uid alone.
///
/// # Errors
/// Returns an error when the database names no account for `uid`, or cannot be read: the Client
/// does not start rather than share its files with a group it cannot name.
#[cfg(unix)]
fn process_account_group(
    uid: &u32,
) -> Result<crate::supervisor::ports::ProcessAccountGroup, String> {
    let uid = *uid;
    match crate::service::run_as::account_of(uid) {
        Ok(Some(account)) => Ok(crate::supervisor::ports::ProcessAccountGroup(account.gid)),
        Ok(None) => Err(format!(
            "the process account (uid {uid}) the registration names does not exist; create it, or \
             drop it with `service install --no-process-account`"
        )),
        Err(e) => Err(format!(
            "cannot look up the process account (uid {uid}): {e}"
        )),
    }
}

/// On Windows the process account itself, by the SID the registration names: what the Client
/// shares with the Managed Processes is granted to it (CLT-service-accounts-sysusers-network §21).
///
/// # Errors
/// Never; the SID was read when the command line was.
#[cfg(windows)]
fn process_account_group(
    sid: &crate::platform::win32::Sid,
) -> Result<crate::supervisor::ports::ProcessAccountGroup, String> {
    // Once per run, for a value every Supervisor copies.
    let sid: &'static str = Box::leak(sid.as_str().to_string().into_boxed_str());
    Ok(crate::supervisor::ports::ProcessAccountGroup(sid))
}

/// What resolves once the second service tells this Client that a self-update left it behind.
type LeftBehind = Pin<Box<dyn Future<Output = ()> + Send>>;

/// Every Managed Process of this run is started by the second service
/// (CLT-service-accounts-sysusers-network §18). The
/// channel connects at the first start; a Client that cannot reach the service reports it per
/// Supervisor and never starts a program itself. Beside the spawner: what resolves once the
/// service turns out to be the build `current` names while this Client is not.
fn through_the_second_service(
    agents: &AgentsChannel,
) -> (supervisor::process::Spawner, LeftBehind) {
    use crate::supervisor::channel::{Channel, ServiceProcess};
    tracing::info!(
        socket = %agents.socket.display(),
        process = %agents.process,
        "starting every Managed Process through the second service"
    );
    // A uid on Unix, a SID on Windows.
    #[allow(clippy::clone_on_copy)]
    let process = agents.process.clone();
    // Each connection is also checked against the process the service manager runs as the second
    // service (CLT-service-accounts-sysusers-network §19).
    watched(Channel::new(
        &agents.socket,
        process,
        ServiceProcess::manager(),
    ))
}

/// The spawner that starts every Managed Process through `channel`, and what resolves once the
/// channel says that the self-update left this Client behind.
fn watched(
    channel: crate::supervisor::channel::Channel,
) -> (supervisor::process::Spawner, LeftBehind) {
    let watched = channel.clone();
    (
        supervisor::process::Spawner::Channel(channel),
        Box::pin(async move { watched.left_behind().await }),
    )
}

/// The run's shutdown where the second service starts its programs: `shutdown`, or `told`
/// resolving — the self-update left this Client behind, and `left_behind` then says so, which
/// ends the run for the restart that starts the version `current` names
/// (CLT-service-accounts-sysusers-network §17).
fn or_left_behind(
    mut shutdown: Shutdown,
    told: LeftBehind,
    left_behind: Arc<AtomicBool>,
) -> Shutdown {
    let (stop, run) = shutdown_channel();
    tokio::spawn(async move {
        tokio::select! {
            () = shutdown.requested() => {}
            () = told => {
                tracing::info!(
                    "the second service runs the version current names and this Client does \
                     not; ending for the restart"
                );
                left_behind.store(true, Ordering::SeqCst);
            }
        }
        let _ = stop.send(true);
    });
    run
}

/// The run's shutdown for a version on probation: `shutdown`, or `passed` resolving — the deadline
/// passed before a reply committed this version, and `past_deadline` then says so, which ends the
/// run for the rollback (CLT-self-update-one-lifecycle §30).
fn or_past_deadline(
    mut shutdown: Shutdown,
    passed: impl Future<Output = ()> + Send + 'static,
    past_deadline: Arc<AtomicBool>,
) -> Shutdown {
    let (stop, run) = shutdown_channel();
    tokio::spawn(async move {
        tokio::select! {
            () = shutdown.requested() => {}
            () = passed => {
                tracing::warn!(
                    "no reply committed this Client version within its probation deadline; \
                     ending for the rollback"
                );
                past_deadline.store(true, Ordering::SeqCst);
            }
        }
        let _ = stop.send(true);
    });
    run
}

/// Resolve to the platform shutdown signal: `SIGTERM` or `SIGINT` on Unix (what systemd and
/// launchd send on stop), Ctrl-C on Windows (a console run; the SCM path never comes through
/// here). On Unix both handlers are in place when this returns, not when the future is first
/// polled: a stop that came in between would end the Client by its default disposition. It must
/// be called inside the runtime.
fn shutdown_signal() -> impl std::future::Future<Output = ()> {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let mut terminate =
            signal(SignalKind::terminate()).expect("installing the SIGTERM handler");
        let mut interrupt = signal(SignalKind::interrupt()).expect("installing the SIGINT handler");
        async move {
            tokio::select! {
                _ = interrupt.recv() => {}
                _ = terminate.recv() => {}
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

/// daemon(7) reserves `SIGHUP` for a configuration reload. Until that exists it is explicitly
/// ignored — the default disposition would terminate the daemon. The handler is in place when this
/// returns; it must be called inside the runtime.
#[cfg(unix)]
pub(crate) fn ignore_sighup() {
    use tokio::signal::unix::{signal, SignalKind};
    let Ok(mut hangup) = signal(SignalKind::hangup()) else {
        return;
    };
    tokio::spawn(async move {
        while hangup.recv().await.is_some() {
            tracing::debug!("SIGHUP ignored (reserved for a future configuration reload)");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shutdown signal's handlers are in place once `shutdown_signal` returns: a `SIGTERM`
    /// raised before its future is first polled is caught, and resolves it, instead of ending
    /// the process by its default disposition (CLT-installed-service-and-layout §18).
    /// Verifies: CLT-installed-service-and-layout
    #[cfg(unix)]
    #[tokio::test]
    async fn a_sigterm_before_the_first_poll_is_caught() {
        let stop = shutdown_signal();
        // SAFETY: raise(3) sends a signal to this process; no memory is touched.
        assert_eq!(unsafe { libc::raise(libc::SIGTERM) }, 0);
        tokio::time::timeout(std::time::Duration::from_secs(5), stop)
            .await
            .expect("the SIGTERM resolved the shutdown signal");
    }

    /// A Client whose start meets a second service of another build, while `current` no longer
    /// names its own version, ends its run as for its own update; one the operator stops ends as
    /// stopped (CLT-service-accounts-sysusers-network §17). From the start through the Spawner the
    /// run hands its
    /// Supervisors to the end of the run's shutdown; what the run returns on it is the one line
    /// after, reached only by a whole run against a Server.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[cfg(unix)]
    #[tokio::test]
    async fn a_client_left_behind_ends_its_run_for_the_restart() {
        use crate::supervisor::channel::{peer, read_frame, write_frame, Channel, Reply, Request};
        use crate::supervisor::process::Launch;
        let dir = tempfile::tempdir().expect("tempdir");
        let socket = dir.path().join("agents.sock");
        let listener = tokio::net::UnixListener::bind(&socket).expect("bind");
        // The second service `current` names, which this Client is not.
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let _ = read_frame::<_, Request>(&mut stream).await;
                let hello = Reply::Hello {
                    version: "0.0.0-the-build-current-names".to_string(),
                };
                let _ = write_frame(&mut stream, &hello).await;
            }
        });
        let (spawner, told) = watched(Channel::with_superseded(
            &socket,
            peer::own_uid(),
            peer::this_process(),
            || true,
        ));
        let (_operator, shutdown) = shutdown_channel();
        let left_behind = Arc::new(AtomicBool::new(false));
        let mut run = or_left_behind(shutdown, told, Arc::clone(&left_behind));
        let started = spawner
            .spawn(
                "test",
                Launch {
                    program: PathBuf::from("/bin/true"),
                    args: Vec::new(),
                    env: Vec::new(),
                    endpoint_token: None,
                    working_dir: None,
                    own_process_group: false,
                },
            )
            .await;
        assert!(started.is_err(), "started through another build");
        tokio::time::timeout(std::time::Duration::from_secs(5), run.requested())
            .await
            .expect("the run ends");
        assert!(left_behind.load(Ordering::SeqCst));

        let (operator, shutdown) = shutdown_channel();
        let left_behind = Arc::new(AtomicBool::new(false));
        let mut run = or_left_behind(
            shutdown,
            Box::pin(std::future::pending()),
            Arc::clone(&left_behind),
        );
        operator.send(true).expect("stop");
        tokio::time::timeout(std::time::Duration::from_secs(5), run.requested())
            .await
            .expect("the run ends");
        assert!(!left_behind.load(Ordering::SeqCst));
    }

    /// A destination that comes into force while the connection holds is sampled from then on —
    /// not from the next reconnect, which on a healthy connection never comes.
    #[tokio::test(start_paused = true)]
    async fn a_destination_offered_mid_connection_is_sampled_at_once() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use std::time::Duration;

        let reporting = AtomicBool::new(false);
        let samples = AtomicUsize::new(0);
        let drains = AtomicUsize::new(0);
        let transport = async {
            tokio::time::sleep(Duration::from_secs(5)).await;
            reporting.store(true, Ordering::SeqCst); // the offer arrives over this connection
            tokio::time::sleep(Duration::from_secs(30)).await;
        };
        sample_beside(
            transport,
            Duration::from_secs(10),
            || reporting.load(Ordering::SeqCst),
            || {
                drains.fetch_add(1, Ordering::SeqCst);
            },
            || {
                samples.fetch_add(1, Ordering::SeqCst);
            },
        )
        .await;
        assert_eq!(drains.load(Ordering::SeqCst), 3, "drained on every tick");
        assert_eq!(
            samples.load(Ordering::SeqCst),
            3,
            "sampled at 10 s, 20 s and 30 s"
        );
    }

    #[tokio::test]
    async fn requested_resolves_after_the_flip_and_immediately_thereafter() {
        let (tx, mut shutdown) = shutdown_channel();
        tx.send(true).expect("send shutdown");
        // Resolves at once — and again on a second await (multi-use).
        shutdown.requested().await;
        shutdown.requested().await;
    }

    #[tokio::test]
    async fn a_dropped_sender_counts_as_shutdown() {
        let (tx, mut shutdown) = shutdown_channel();
        drop(tx);
        shutdown.requested().await;
    }

    /// The three sources, in order. `--state-dir` wins because an installed service always passes
    /// it, which is the case this recovery exists for.
    #[test]
    fn the_recovery_state_dir_prefers_the_flag_then_the_file_then_the_default() {
        let dir = tempfile::tempdir().expect("tempdir");
        let config_path = dir.path().join("supervisor.toml");
        let named = dir.path().join("from-the-file");
        // Serialised as TOML rather than interpolated: a Windows path is full of backslashes, and
        // in a basic string `\U` is an invalid escape — the file was unparseable there, so the
        // lenient read fell back to the default and the test failed on Windows alone.
        std::fs::write(
            &config_path,
            format!(
                "state_dir = {}\n",
                toml::Value::from(named.to_string_lossy().into_owned())
            ),
        )
        .expect("write");

        let flagged = dir.path().join("from-the-flag");
        let spec = |state_dir: Option<PathBuf>, config: &std::path::Path| RunSpec {
            config_path: config.to_path_buf(),
            state_dir,
            service: false,
            agents: None,
        };
        assert_eq!(
            recovery_state_dir(&spec(Some(flagged.clone()), &config_path)),
            flagged
        );
        assert_eq!(recovery_state_dir(&spec(None, &config_path)), named);
        assert_eq!(
            recovery_state_dir(&spec(None, &dir.path().join("absent.toml"))),
            ClientConfig::default().state_dir
        );
    }

    /// A configuration this version cannot read is a failed update attempt, and the marker has to
    /// be resolved rather than stepped over — otherwise the service manager restarts the version
    /// that refuses the file, for ever, and CLT-self-update-one-lifecycle's rollback never fires.
    ///
    /// The test binary does not run from an install layout, so the resolution takes the "the new
    /// version did not take over" path: the probation is ended and an outcome recorded. What is
    /// asserted is that the probation was *seen at all*.
    /// Verifies: CLT-self-update-one-lifecycle, CLT-plugins-act-through-the-core
    #[test]
    fn an_unreadable_configuration_resolves_the_update_in_flight() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state_dir = dir.path().join("state");
        marker_in_flight(dir.path(), &state_dir);

        let outcome = unreadable_config(
            &RunSpec {
                config_path: dir.path().join("supervisor.toml"),
                state_dir: Some(state_dir.clone()),
                service: true,
                agents: None,
            },
            "supervisor \"x\": `main_config` is no longer a supervisor key".to_string(),
        );

        assert!(outcome.is_err(), "the run still ends on the configuration");
        assert!(
            !on_probation(&state_dir),
            "the update in flight was resolved, not stepped over"
        );
    }

    /// A start that loads its configuration and then fails before the marker is resolved is a
    /// failed update attempt too: here the missing client certificate of `check_admission`. Without
    /// the resolution the manager would restart the failing version for ever, and the rollback of
    /// CLT-self-update-one-lifecycle §27 would never fire.
    ///
    /// As above, the test binary runs from no install layout, so what is asserted is that the
    /// probation was seen at all.
    /// Verifies: CLT-self-update-one-lifecycle
    #[tokio::test]
    async fn a_start_that_fails_before_probation_resolves_the_update_in_flight() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state_dir = dir.path().join("state");
        marker_in_flight(dir.path(), &state_dir);
        // Loads, and names no client certificate.
        let config_path = dir.path().join("supervisor.toml");
        std::fs::write(&config_path, "").expect("write the configuration");
        let (_stop, shutdown) = shutdown_channel();

        let outcome = run_until_shutdown(
            RunSpec {
                config_path,
                state_dir: Some(state_dir.clone()),
                service: false,
                agents: None,
            },
            shutdown,
        )
        .await;

        let error = outcome.expect_err("the run still ends on the missing certificate");
        assert!(
            error.contains("cert_file and key_file are required"),
            "{error}"
        );
        assert!(
            !on_probation(&state_dir),
            "the update in flight was resolved, not stepped over"
        );
    }

    /// A record of a panic, as the hook writes it, of `version`.
    fn recorded_panic(version: &str) -> crate::observability::logging::LastPanic {
        crate::observability::logging::LastPanic {
            time: "2026-11-30T08:15:00Z".to_string(),
            version: version.to_string(),
            place: format!("src{}engine.rs:42:7", std::path::MAIN_SEPARATOR),
            thread: "tokio-runtime-worker".to_string(),
            message: "index out of bounds".to_string(),
            counted: false,
        }
    }

    /// A panic an earlier run left is on the audit record once, when a start first finds it.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn a_found_panic_is_on_the_audit_record() {
        let dir = tempfile::tempdir().expect("tempdir");
        let version = fleet_core::version::current();
        recorded_panic(version).write(dir.path()).expect("record");

        take_up_last_panic(dir.path(), version, || {});
        take_up_last_panic(dir.path(), version, || {});

        let entries = crate::observability::audit::entries(dir.path());
        assert_eq!(entries.len(), 1, "{entries:#?}");
        assert_eq!(entries[0]["event"], "panic.found");
        assert_eq!(entries[0]["message"], "index out of bounds");
        assert_eq!(entries[0]["panicked_at"], "2026-11-30T08:15:00Z");
    }

    /// A start that finds a record counts one panic and marks the record counted; a later start
    /// counts none. A record of another version is counted all the same before it goes
    /// (CLT-panic-logged-ended-reported §6).
    /// Verifies: CLT-panic-logged-ended-reported
    #[test]
    fn a_recorded_panic_is_counted_once() {
        let dir = tempfile::tempdir().expect("tempdir");
        let version = fleet_core::version::current();
        recorded_panic(version).write(dir.path()).expect("record");
        let mut counted = 0;
        take_up_last_panic(dir.path(), version, || counted += 1);
        assert_eq!(counted, 1, "the first start counts the panic");
        let record =
            crate::observability::logging::LastPanic::read(dir.path()).expect("the record stays");
        assert!(record.counted, "marked counted: {record:?}");
        take_up_last_panic(dir.path(), version, || counted += 1);
        assert_eq!(counted, 1, "a later start counts none");

        recorded_panic("0.0.1").write(dir.path()).expect("record");
        take_up_last_panic(dir.path(), version, || counted += 1);
        assert_eq!(counted, 2, "another version's panic is counted too");
        take_up_last_panic(dir.path(), version, || counted += 1);
        assert_eq!(counted, 2, "and only once");
    }

    /// While the record's version is the running one, the Client Agent's health says where, when
    /// and with what message a run panicked, beside any other text and with its status as it was.
    /// A run of another version removes the record, and the health says nothing more of it
    /// (CLT-panic-logged-ended-reported §7, §8).
    /// Verifies: CLT-panic-logged-ended-reported
    #[test]
    fn a_recorded_panic_shows_in_last_error_until_the_version_changes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = dir.path().join("state");
        std::fs::create_dir_all(&state).expect("state");
        let version = fleet_core::version::current();
        recorded_panic(version).write(&state).expect("record");
        let client_agent = || {
            supervisor::agent::AgentState::new(
                "client".to_string(),
                crate::platform::storage::Storage::new(dir.path().join("agent")).expect("storage"),
                crate::platform::host::SystemHost,
            )
            .expect("the Client Agent")
        };
        let expected = format!(
            "panicked at src{}engine.rs:42:7, 2026-11-30T08:15:00Z: index out of bounds",
            std::path::MAIN_SEPARATOR
        );

        for start in 1..=2 {
            let mut client = client_agent();
            let note = take_up_last_panic(&state, version, || {}).expect("reported");
            client.note_panic(note);
            let health = client.next_report().health.expect("health");
            assert_eq!(health.last_error, expected, "start {start}");
            assert!(health.healthy, "the health stays as the run decides it");
            assert_eq!(health.status, "running");
        }

        let mut client = client_agent();
        client.note_panic(take_up_last_panic(&state, version, || {}).expect("reported"));
        client.set_process_health(hivevm_opamp::proto::ComponentHealth {
            healthy: true,
            status: "running".to_string(),
            last_error: "another text".to_string(),
            ..Default::default()
        });
        let health = client.next_report().health.expect("health");
        assert_eq!(health.last_error, format!("another text; {expected}"));

        assert_eq!(take_up_last_panic(&state, "0.0.1", || {}), None);
        assert!(
            !state
                .join(crate::observability::logging::LAST_PANIC_FILE)
                .exists(),
            "another version removes the record"
        );
        assert_eq!(take_up_last_panic(&state, version, || {}), None);
    }

    /// Writes a self-update record with a probation in flight into `state_dir`.
    fn marker_in_flight(root: &Path, state_dir: &Path) {
        std::fs::create_dir_all(state_dir).expect("state dir");
        let marker = crate::packages::update::installer::UpdateMarker {
            previous_dir: root.join("previous"),
            new_dir: root.join("new"),
            version: "9.9.9".to_string(),
            package_hash_hex: "abcd".to_string(),
            all_packages_hash_hex: String::new(),
            attempts: 1,
            switched_at: None,
            supervisors: Vec::new(),
            replied: false,
            unhealthy: Vec::new(),
            rolling_back: None,
            retry: false,
            trace: None,
        };
        let record = crate::packages::update::installer::SelfUpdateRecord {
            probation: Some(marker),
            ..Default::default()
        };
        // `update::installer` owns this file name; the test names it to write the probation.
        std::fs::write(
            state_dir.join("self-update.json"),
            serde_json::to_vec(&record).expect("serialize"),
        )
        .expect("write the record");
    }

    /// Whether the self-update record in `state_dir` still holds a probation.
    fn on_probation(state_dir: &Path) -> bool {
        crate::packages::update::installer::load_record(state_dir)
            .probation
            .is_some()
    }

    /// With nothing configured, the line says so in both halves rather than leaving an operator to
    /// read an absent field as "unknown".
    #[test]
    fn the_tls_line_reports_the_defaults_as_defaults() {
        let dir = tempfile::tempdir().expect("tempdir");
        let config = ClientConfig {
            state_dir: dir.path().to_path_buf(),
            ..ClientConfig::default()
        };
        let (trust, identity) = tls_posture(&config);
        assert_eq!(trust, "the built-in roots");
        assert_eq!(identity, "none");
    }

    /// And it reports what will actually be presented: a Server-issued pair in the state directory
    /// outranks the configured one (SEC-admission-bootstrap-ca-optional), so the line has to name
    /// the issued one — that is the whole reason it resolves the identity instead of printing
    /// `[tls] cert_file`.
    #[test]
    fn the_tls_line_names_the_issued_certificate_over_the_configured_one() {
        let dir = tempfile::tempdir().expect("tempdir");
        let configured = dir.path().join("operator-cert.pem");
        std::fs::write(&configured, b"cert").expect("write");
        std::fs::write(dir.path().join("operator-key.pem"), b"key").expect("write");
        let config = ClientConfig {
            state_dir: dir.path().to_path_buf(),
            tls: Some(crate::config::TlsConfig {
                ca_file: None,
                cert_file: Some(configured.clone()),
                key_file: Some(dir.path().join("operator-key.pem")),
            }),
            ..ClientConfig::default()
        };

        // With no issued pair on disk, the operator's is what gets presented.
        let (_, identity) = tls_posture(&config);
        assert_eq!(identity, configured.display().to_string());

        // Once the Server has issued one, that is the pair — and the line must follow.
        let issued = dir.path().join(crate::connection::tls::ISSUED_CERT_FILE);
        std::fs::write(&issued, b"cert").expect("write");
        std::fs::write(
            dir.path().join(crate::connection::tls::ISSUED_KEY_FILE),
            b"key",
        )
        .expect("write");
        let (_, identity) = tls_posture(&config);
        assert_eq!(identity, issued.display().to_string());
    }
}
