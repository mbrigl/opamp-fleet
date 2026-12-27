//! Cross-platform service lifecycle over the `service-manager` crate
//! (CLT-installed-service-and-layout).
//!
//! `service-manager` targets the platform's native manager (systemd, launchd, Windows SCM) behind
//! one API. This module wraps it in the project's vocabulary. There is **one service per build**
//! (CLT-installed-service-and-layout, CLT-service-accounts-sysusers-network): it is named after the
//! product, takes no suffix, and nothing has to be
//! looked up to address it. Where a process account is registered, a second service,
//! `<PRODUCT_NAME>-agents`, runs beside it under that account
//! (CLT-service-accounts-sysusers-network), and every verb acts on
//! both. The installed program is the layout's `current` pointer, so a self-update is a pointer
//! switch — never a re-registration.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use service_manager::{
    RestartPolicy, ServiceInstallCtx, ServiceLabel, ServiceLevel as SmLevel, ServiceManager,
    ServiceManagerKind, ServiceStartCtx, ServiceStatus, ServiceStatusCtx, ServiceUninstallCtx,
};

use super::{layout, ServiceLevel, ServiceState};
use crate::product::{PRODUCT_NAME, PRODUCT_TITLE};

#[cfg(any(target_os = "macos", test))]
mod launchd;
#[cfg(any(windows, test))]
mod scm;
mod systemd;

#[cfg(target_os = "macos")]
pub use self::launchd::agents_process;
#[cfg(target_os = "macos")]
use self::launchd::{
    activity, agents_file, agents_socket_dir, default_base, held, launchd_loaded, load_removed_job,
    plist_account, plist_arguments, remove_launchd_job, remove_socket_dir, socket_dir,
    user_registered_arguments, LAUNCHD_EXIT_TIMEOUT,
};
#[cfg(any(windows, test))]
pub use self::scm::{add_path_entry, remove_path_entry, MachinePath};
#[cfg(windows)]
pub use self::scm::{
    agents_process, agents_socket, describe_activity, halt_for_change, halt_for_removal, resume,
    running, running_on,
};
#[cfg(windows)]
use self::scm::{
    command_line_arguments, default_base, registered_path_entry, scm_command_line,
    user_registered_arguments,
};
#[cfg(target_os = "linux")]
pub use self::systemd::agents_process;
#[cfg(all(unix, not(target_os = "macos")))]
use self::systemd::agents_socket_dir;
use self::systemd::unit_contents;
#[cfg(target_os = "linux")]
use self::systemd::{
    activity, agents_file, default_base, held, unit_account, unit_arguments,
    user_registered_arguments,
};
pub use self::systemd::{agents_unit, systemd_unit, AGENTS_STOP_TIMEOUT_SECS};

/// Restart after a failure, never after a clean stop (CLT-installed-service-and-layout) — with a
/// delay so a Client that fails at startup does not spin, and no retry limit so a host recovers
/// however long it takes.
const RESTART_POLICY: RestartPolicy = RestartPolicy::OnFailure {
    delay_secs: Some(RESTART_DELAY_SECS),
    max_retries: None,
    reset_after_secs: None,
};

/// Read by [`windows_config`](super::windows_config) so both platforms wait the same before a
/// restart — and by the service smoke test, which has to outwait it before it may conclude that a
/// killed service is not coming back (DEV-programs-run-on-tokio-axum widens visibility by need).
pub const RESTART_DELAY_SECS: u32 = 5;

/// The name the service is registered under — the same on every platform
/// (CLT-service-accounts-sysusers-network), and the
/// **product's** name rather than the program's (CLT-service-accounts-sysusers-network §17).
///
/// There is no suffix and nothing to look up: one build installs one service, and a second
/// installation is a second build with its own `PRODUCT_NAME`. The name that identifies an
/// *installation* is the product's; the program inside it is `supervisor` either way, which is why
/// this is not [`layout::COMPONENT`]. A hyphen and never a dot, for the reason [`label`] gives —
/// the grammar `build.rs` enforces guarantees both.
#[must_use]
pub fn service_name() -> &'static str {
    PRODUCT_NAME
}

/// The name of the second service, which starts the Managed Processes under the process account
/// (CLT-service-accounts-sysusers-network §17): the product's, with the suffix `-agents`.
#[must_use]
pub fn agents_service_name() -> String {
    format!("{PRODUCT_NAME}-agents")
}

/// The second service's socket, in a directory named after it that only the process account
/// writes and its group reaches (CLT-service-accounts-sysusers-network §19 and §21). On Windows its
/// named pipe,
/// `\\.\pipe\<PRODUCT_NAME>-agents`, whose own security descriptor admits the Client's account
/// alone.
///
/// Under systemd that is the runtime directory systemd creates for it at every start
/// (`RuntimeDirectory=`) and removes when it stops. launchd has no such directory, and `/var/run`
/// is emptied at boot, so on macOS it is a directory `service install` creates for the process
/// account beside the default data root, under `/Library/Application Support`, where it outlasts
/// a reboot; a socket left there by a service that did not stop cleanly is replaced at its next
/// start.
#[cfg(unix)]
#[must_use]
pub fn agents_socket() -> PathBuf {
    agents_socket_dir().join("agents.sock")
}

/// Refuses a root that is the directory of the second service's socket, or lies in it: that
/// directory is the process account's (CLT-service-accounts-sysusers-network §7), and a root there
/// would be handed to
/// it, or to the Client beneath what the process account may replace. Named the same, by
/// another case of its letters on macOS, whose file system ignores it by default, or by another
/// path to the same directory.
///
/// # Errors
/// Returns the refusal, naming the root.
#[cfg(unix)]
pub fn check_roots_apart(roots: &[&Path], socket: &Path) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt as _;
    let Some(dir) = socket.parent() else {
        return Ok(());
    };
    let key = |path: &Path| {
        path.components()
            .map(|c| {
                let part = c.as_os_str().to_string_lossy();
                if cfg!(target_os = "macos") {
                    part.to_lowercase()
                } else {
                    part.into_owned()
                }
            })
            .collect::<Vec<_>>()
    };
    let named = key(dir);
    let found = std::fs::metadata(dir).ok().map(|m| (m.dev(), m.ino()));
    for root in roots {
        let within = root.ancestors().any(|above| {
            key(above) == named
                || found.is_some_and(|found| {
                    std::fs::metadata(above).is_ok_and(|m| (m.dev(), m.ino()) == found)
                })
        });
        if within {
            return Err(format!(
                "{} is, or lies in, {}, the directory of the second service's socket, which is the \
                 process account's: name another root. Nothing has been installed or written.",
                root.display(),
                dir.display()
            ));
        }
    }
    Ok(())
}

/// The name a human reads where the platform has somewhere to put one
/// (CLT-installed-service-and-layout): the Windows services list. systemd shows the unit name as
/// its `Description`, and a launchd job *is* its label — neither has a second name to give.
#[must_use]
pub fn display_name() -> &'static str {
    PRODUCT_TITLE
}

/// What the Windows services list shows in its **Description** column — a field of its own, beside
/// the display name rather than derived from it, and left empty by everything that registers the
/// service unless it is set explicitly.
///
/// This column answers "what is this?", so it says what the program does rather than repeating the
/// display name beside it. Windows is the only platform with somewhere to put it — systemd shows
/// the unit name as its `Description` and a launchd job has no such field at all
/// (CLT-installed-service-and-layout).
pub const WINDOWS_DESCRIPTION: &str =
    "Places this machine under OpAMP management: connects to a Server, supervises the Agents \
     configured for this host, and updates them and itself from packages the Server offers.";

/// The second service's name in the Windows services list
/// (CLT-service-accounts-sysusers-network §17).
#[must_use]
pub fn agents_display_name() -> String {
    format!("{PRODUCT_TITLE} Managed Processes")
}

/// What the Windows services list says the second service does
/// (CLT-service-accounts-sysusers-network §17).
pub const AGENTS_WINDOWS_DESCRIPTION: &str =
    "Starts, stops and watches the Agents' programs under their own account, on the request of \
     the OpAMP Fleet Client, which reaches it on a named pipe of its own.";

/// The service label, built so that **every backend renders it identically**
/// (CLT-service-accounts-sysusers-network).
///
/// `service-manager` renders a label through two functions that do not agree — `{organization}-`
/// `{application}` for systemd, `{qualifier}.{organization}.{application}` for launchd and the
/// SCM — so any label with more than one part has two spellings in the field. With no qualifier
/// and no organization both reduce to the application alone, which is why this is built by hand
/// rather than parsed from a dotted string, and why the name must stay free of dots.
fn label() -> ServiceLabel {
    ServiceLabel {
        qualifier: None,
        organization: None,
        application: service_name().to_string(),
    }
}

/// The second service's label, built as [`label`] is.
fn agents_label() -> ServiceLabel {
    ServiceLabel {
        qualifier: None,
        organization: None,
        application: agents_service_name(),
    }
}

/// Build the native service manager, selecting user-level when requested.
fn manager(level: ServiceLevel) -> Result<Box<dyn ServiceManager>, String> {
    let mut manager = <dyn ServiceManager>::native()
        .map_err(|e| format!("cannot detect the native service manager: {e}"))?;
    if level == ServiceLevel::User {
        manager
            .set_level(SmLevel::User)
            .map_err(|e| format!("user-level services are not supported here: {e}"))?;
    }
    Ok(manager)
}

/// Everything a `service install` registers.
#[derive(Debug)]
pub struct InstallSpec {
    /// System or user scope.
    pub level: ServiceLevel,
    /// The program to run: the layout's `current` pointer, never a version directory directly.
    pub program: PathBuf,
    /// Absolute path of the TOML configuration file (SRV-configuration-toml-and-environment) the
    /// unit carries. The unit holds the *path*, never the configuration itself — one source of
    /// truth.
    pub config_path: PathBuf,
    /// Absolute state directory baked into the unit (a service's working directory is `/` or
    /// `System32`; relative paths would be meaningless).
    pub state_dir: PathBuf,
    /// The account the service runs as (CLT-service-accounts-sysusers-network §1) — already
    /// resolved by
    /// [`run_as`](super::run_as), so what arrives here exists and needs no password. On Linux and
    /// macOS a system registration always names one, `root` included, and on Windows too, the
    /// service's virtual account on a first registration (CLT-service-accounts-sysusers-network);
    /// `None` at user scope.
    pub run_as: Option<String>,
    /// The second service, where a process account is registered
    /// (CLT-service-accounts-sysusers-network); already decided and
    /// checked by [`run_as`](super::run_as).
    pub agents: Option<Agents>,
}

/// The second service a registration names (CLT-service-accounts-sysusers-network §17).
#[derive(Debug, Clone)]
pub struct Agents {
    /// The process account it runs under.
    pub account: String,
    /// That account's uid, which the Client accepts as the socket's peer.
    #[cfg(unix)]
    pub uid: u32,
    /// That account's primary group, through which the Client's account reaches the socket.
    #[cfg(unix)]
    pub gid: u32,
    /// The uid of the Client's account, the one peer the second service serves.
    #[cfg(unix)]
    pub client_uid: u32,
    /// That account's SID, which the Client accepts as the owner of the pipe.
    #[cfg(windows)]
    pub sid: crate::platform::win32::Sid,
    /// The SID of the Client's account, the one client the second service serves.
    #[cfg(windows)]
    pub client_sid: crate::platform::win32::Sid,
    /// Where it listens: [`agents_socket`].
    pub socket: PathBuf,
}

/// The installed command line: `run --service --config … --state-dir …`. The hidden `--service`
/// marker is what routes into the Windows SCM dispatcher; it is ignored on Unix.
///
/// Both paths are absolute and both are baked in, which is what makes an upgrade a re-registration
/// rather than a migration (CLT-installed-service-and-layout §13): the program path and the rest of
/// the unit are rewritten from the version that registers, and the configuration, identity and
/// state stay where they are.
///
/// Where a process account is registered, the line also names the second service's socket and the
/// process account's uid: that is how the running Client learns that it starts every Managed
/// Process through the second service, and whom to accept as its peer
/// (CLT-service-accounts-sysusers-network §18 and §19).
fn service_args(spec: &InstallSpec) -> Vec<OsString> {
    let mut args = vec![
        OsString::from("run"),
        OsString::from("--service"),
        OsString::from("--config"),
        spec.config_path.clone().into_os_string(),
        OsString::from("--state-dir"),
        spec.state_dir.clone().into_os_string(),
    ];
    if let Some(agents) = &spec.agents {
        #[cfg(unix)]
        let process = ("--process-uid", agents.uid.to_string());
        #[cfg(windows)]
        let process = ("--process-sid", agents.sid.to_string());
        args.extend([
            OsString::from("--agents-socket"),
            agents.socket.clone().into_os_string(),
            OsString::from(process.0),
            OsString::from(process.1),
        ]);
    }
    args
}

/// The second service's command line: `run --agents <socket> --client-uid <uid>`
/// (CLT-service-accounts-sysusers-network §17),
/// on Windows `run --agents <pipe> --client-sid <SID>`. It reads neither the
/// configuration nor the state directory.
fn agents_args(agents: &Agents) -> Vec<OsString> {
    #[cfg(unix)]
    let client = ("--client-uid", agents.client_uid.to_string());
    #[cfg(windows)]
    let client = ("--client-sid", agents.client_sid.to_string());
    vec![
        OsString::from("run"),
        OsString::from("--agents"),
        agents.socket.clone().into_os_string(),
        OsString::from(client.0),
        OsString::from(client.1),
    ]
}

/// Register the service running `spec.program`, **including** the failure recovery
/// that makes CLT-installed-service-and-layout's restart-on-failure real on every platform. On
/// Windows that is a second step against the SCM, because `service-manager` silently drops the
/// policy there; on systemd and launchd the manager has already written it.
///
/// # Errors
/// Returns an error if the manager rejects the install (commonly: not running as
/// root/Administrator for a system-level service), or if the recovery actions cannot be set.
/// A failed change of the machine `Path` on Windows is a warning, not an error.
pub fn install(spec: &InstallSpec) -> Result<(), String> {
    // The second service first: the Client's unit names it as what it wants and starts after.
    if let Some(agents) = &spec.agents {
        install_agents(spec, agents)?;
    }
    // On Windows the entry `install_service` creates runs as `LocalSystem` until `configure` sets
    // its account. A first registration whose configuration fails is taken back, so no
    // `LocalSystem` entry is left that the next install would keep
    // (CLT-service-accounts-sysusers-network §1).
    #[cfg(windows)]
    let first = super::windows_config::logon_account(service_name())?.is_none();
    install_service(spec)?;
    // What `service-manager` does not do on Windows, done here (see `windows_config`) — since
    // CLT-service-accounts-sysusers-network that includes the logon account, which its `sc.exe`
    // backend ignores.
    let configured = super::windows_config::configure(
        service_name(),
        display_name(),
        WINDOWS_DESCRIPTION,
        spec.run_as.as_deref(),
    );
    #[cfg(windows)]
    if configured.is_err() && first {
        if let Ok(manager) = manager(spec.level) {
            let _ = manager.uninstall(ServiceUninstallCtx { label: label() });
        }
    }
    // The machine `Path` names the layout's `current`, the program's directory
    // (CLT-install-uninstall-scripts). A failed change leaves the service registered.
    #[cfg(windows)]
    if configured.is_ok() && spec.level == ServiceLevel::System {
        if let Some(current) = spec.program.parent() {
            let machine = super::windows_config::MachineEnvironment;
            if let Some(warning) = add_path_entry(&machine, current) {
                println!("warning: {warning}");
            }
        }
    }
    configured
}

fn install_service(spec: &InstallSpec) -> Result<(), String> {
    let contents = unit_contents(
        spec,
        cfg!(target_os = "linux")
            && matches!(
                ServiceManagerKind::native(),
                Ok(ServiceManagerKind::Systemd)
            ),
    )?;
    register(
        spec.level,
        ServiceInstallCtx {
            label: label(),
            program: spec.program.clone(),
            args: service_args(spec),
            // The systemd system unit is the Client's own text
            // (CLT-service-accounts-sysusers-network §7); the user
            // scope and every other manager keep the crate's rendering.
            contents,
            // launchd `UserName` (CLT-service-accounts-sysusers-network §1); the systemd system
            // unit carries `User=`
            // itself. The Windows backend ignores this field, which is why `install` sets the
            // logon account through `windows_config`.
            username: spec.run_as.clone(),
            working_directory: None,
            // The Client is file-configured (SRV-configuration-toml-and-environment): the unit
            // carries the config path in the arguments above, never settings as environment
            // variables.
            environment: None,
            autostart: true,
            // Restart only on a crash, never after an explicit stop — what lets a future updater
            // stop the service, switch `current`, and start it without the manager racing it.
            //
            // Honoured natively on systemd (`Restart=on-failure`) and launchd
            // (`KeepAlive{SuccessfulExit:false}`). The Windows backend of `service-manager`
            // *discards* this and only logs a warning, which is why `windows_config` exists.
            restart_policy: RESTART_POLICY,
        },
    )
    .map_err(|e| format!("cannot install the service (system scope needs root/Administrator): {e}"))
}

/// Registers `ctx` with the service manager. On Windows a service the SCM holds already is
/// reconfigured in place, as `sc create` refuses one that exists: its program, arguments and start
/// type are rewritten and its logon account kept, and what `windows_config` sets follows as on a
/// first registration. A re-registration — an upgrade among them — so keeps the second service
/// and the process account it runs under (CLT-service-accounts-sysusers-network §16).
fn register(level: ServiceLevel, ctx: ServiceInstallCtx) -> Result<(), String> {
    let manager = manager(level)?;
    #[cfg(windows)]
    if manager
        .status(ServiceStatusCtx {
            label: ctx.label.clone(),
        })
        .map_err(|e| e.to_string())?
        != ServiceStatus::NotInstalled
    {
        return super::windows_config::reregister(
            &ctx.label.to_qualified_name(),
            &ctx.program,
            &ctx.args,
        );
    }
    manager.install(ctx).map_err(|e| e.to_string())
}

/// Registers the second service (CLT-service-accounts-sysusers-network §17), which only a host
/// where [`agents_supported`]
/// holds gets, and on macOS then the directory of its socket. The registration first, so an
/// install that may not register a system service is told so before anything else. On Windows
/// what `service-manager` leaves undone follows, as for the Client: the recovery actions, the
/// display name, the description and the logon account — and the required privileges, cut to
/// `SeChangeNotifyPrivilege` ([`windows_config::configure_agents`](super::windows_config)).
///
/// The Client's service is not made to depend on it (`sc config depend=`): the SCM starts no
/// service whose dependency failed to start, and stops none a running one depends on, so a second
/// service that does not come up would hold the Client down with it (StartService,
/// `ERROR_SERVICE_DEPENDENCY_FAIL`), where the Client runs without it
/// (CLT-service-accounts-sysusers-network §17). The
/// start names the second service first instead ([`started`]).
fn install_agents(spec: &InstallSpec, agents: &Agents) -> Result<(), String> {
    register(
        spec.level,
        agents_install_ctx(spec, agents, cfg!(target_os = "linux"))?,
    )
    .map_err(|e| {
        format!("cannot install the second service (system scope needs root or Administrator): {e}")
    })?;
    super::windows_config::configure_agents(
        &agents_service_name(),
        &agents_display_name(),
        AGENTS_WINDOWS_DESCRIPTION,
        &agents.account,
    )?;
    // The plist is registered `Disabled`: launchd starts nothing until `service start`, by when
    // the directory is in place.
    #[cfg(target_os = "macos")]
    socket_dir(
        agents
            .socket
            .parent()
            .ok_or_else(|| format!("{} names no directory", agents.socket.display()))?,
        agents.uid,
        agents.gid,
    )?;
    Ok(())
}

/// What `service-manager` is asked to register for the second service. Under systemd
/// (`own_unit`) a system unit of the Client's own text (CLT-service-accounts-sysusers-network §7);
/// under launchd the plist
/// the crate renders, as it renders the Client's: `UserName` naming the process account,
/// `KeepAlive` with `SuccessfulExit` false for the restart policy of
/// CLT-installed-service-and-layout §17, `RunAtLoad`, and `Disabled`, which keeps the install from
/// starting it until `service start`. It names no `ExitTimeOut`: launchd's default outlasts the
/// service's own stop of its programs.
fn agents_install_ctx(
    spec: &InstallSpec,
    agents: &Agents,
    own_unit: bool,
) -> Result<ServiceInstallCtx, String> {
    Ok(ServiceInstallCtx {
        label: agents_label(),
        program: spec.program.clone(),
        args: agents_args(agents),
        contents: if own_unit {
            Some(agents_unit(spec, agents)?)
        } else {
            None
        },
        username: Some(agents.account.clone()),
        working_directory: None,
        environment: None,
        autostart: true,
        restart_policy: RESTART_POLICY,
    })
}

/// Whether this host can register the second service (CLT-service-accounts-sysusers-network): a
/// system service under systemd
/// on Linux, under launchd on macOS, where a plist's `UserName` applies in the system domain
/// alone (launchd.plist(5)), or under the SCM on Windows.
#[must_use]
pub fn agents_supported(level: ServiceLevel) -> bool {
    let native = ServiceManagerKind::native();
    level == ServiceLevel::System
        && ((cfg!(target_os = "linux") && matches!(native, Ok(ServiceManagerKind::Systemd)))
            || (cfg!(target_os = "macos") && matches!(native, Ok(ServiceManagerKind::Launchd)))
            || (cfg!(windows) && matches!(native, Ok(ServiceManagerKind::Sc))))
}

/// The account that is root, and that decides the unit's directive tier
/// (CLT-service-accounts-sysusers-network §8).
const ROOT: &str = "root";

/// Refuses an account name that would change what a unit says.
///
/// # Errors
/// Returns the refusal, naming the account.
pub fn check_unit_account(account: &str) -> Result<(), String> {
    if account.is_empty()
        || account
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '%' | '\\' | '"'))
    {
        return Err(format!(
            "the account {account:?} cannot be written into a systemd unit or a launchd plist"
        ));
    }
    Ok(())
}

/// A system registration of this service as the Client wrote it: the file, and the account it
/// names (CLT-service-accounts-sysusers-network §1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Registration {
    /// The systemd unit or the launchd plist.
    pub file: PathBuf,
    /// Its `User=` or `UserName`; `None` where it names none.
    pub account: Option<String>,
}

/// The registration a re-registration finds (CLT-service-accounts-sysusers-network §1): the file
/// the Client wrote —
/// `/etc/systemd/system/<PRODUCT_NAME>.service` or `/Library/LaunchDaemons/<PRODUCT_NAME>.plist` —
/// never a drop-in and never the loaded state of the service manager. `None` at user scope, where
/// no account is named; on Windows, where the SCM keeps the logon account itself; and where no
/// file exists.
///
/// # Errors
/// Returns an error if the file exists and cannot be read.
pub fn registration(level: ServiceLevel) -> Result<Option<Registration>, String> {
    if level == ServiceLevel::User {
        return Ok(None);
    }
    #[cfg(target_os = "linux")]
    return read_registration(
        &service_manager::systemd_global_dir_path().join(format!("{}.service", service_name())),
        unit_account,
    );
    #[cfg(target_os = "macos")]
    return read_registration(
        &Path::new("/Library/LaunchDaemons").join(format!("{}.plist", service_name())),
        plist_account,
    );
    #[cfg(windows)]
    super::windows_config::logon_account(service_name())
}

#[cfg(unix)]
fn read_registration(
    file: &Path,
    account: fn(&str) -> Option<String>,
) -> Result<Option<Registration>, String> {
    match std::fs::read_to_string(file) {
        Ok(text) => Ok(Some(Registration {
            file: file.to_path_buf(),
            account: account(&text),
        })),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("cannot read {}: {e}", file.display())),
    }
}

/// The second service's registration as the Client wrote it
/// (CLT-service-accounts-sysusers-network §16): `/etc/systemd/system/<PRODUCT_NAME>-agents.service`
/// and the account its `User=` names, or `/Library/LaunchDaemons/<PRODUCT_NAME>-agents.plist` and
/// its `UserName`, read as
/// [`registration`] reads the Client's. `None` wherever no second service can be registered, and
/// where no file exists.
///
/// # Errors
/// Returns an error if the file exists and cannot be read.
pub fn agents_registration(level: ServiceLevel) -> Result<Option<Registration>, String> {
    if level == ServiceLevel::User {
        return Ok(None);
    }
    #[cfg(target_os = "linux")]
    return read_registration(&agents_file(), unit_account);
    #[cfg(target_os = "macos")]
    return read_registration(&agents_file(), plist_account);
    #[cfg(windows)]
    super::windows_config::logon_account(&agents_service_name())
}

/// Whether a second service is registered at `level`.
fn agents_registered(level: ServiceLevel) -> bool {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    return level == ServiceLevel::System && agents_file().exists();
    #[cfg(windows)]
    return level == ServiceLevel::System
        && manager(level)
            .and_then(|manager| {
                manager
                    .status(ServiceStatusCtx {
                        label: agents_label(),
                    })
                    .map_err(|e| e.to_string())
            })
            .is_ok_and(|status| status != ServiceStatus::NotInstalled);
}

/// The state directory the system registration of this service carries
/// (CLT-installed-service-and-layout §14): the value after `--state-dir` in the command line the
/// Client wrote — `ExecStart=` of the systemd unit, `ProgramArguments` of the launchd plist, the
/// binary path name the SCM holds. Read from what the Client wrote, never a drop-in and never the
/// manager's loaded state, and only an administrator can change any of them. `None` at user scope,
/// where no registration exists, and where it names no absolute `--state-dir`.
///
/// # Errors
/// Returns an error if the registration exists and cannot be read.
pub fn registered_state_dir(level: ServiceLevel) -> Result<Option<PathBuf>, String> {
    Ok(registered_arguments(level)?.and_then(state_dir_of))
}

/// The configuration the system registration of this service names: the absolute path after
/// `--config` in the command line the Client wrote, read as [`registered_state_dir`] reads the
/// state directory. `None` where no registration exists, and where it names no absolute
/// `--config`.
///
/// # Errors
/// Returns an error if the registration exists and cannot be read.
pub fn registered_config(level: ServiceLevel) -> Result<Option<PathBuf>, String> {
    Ok(registered_arguments(level)?.and_then(|arguments| absolute_after(arguments, "--config")))
}

/// The words of the command line the system registration of this service carries; `None` at
/// user scope and where no registration exists.
fn registered_arguments(level: ServiceLevel) -> Result<Option<Vec<String>>, String> {
    if level == ServiceLevel::User {
        return Ok(None);
    }
    #[cfg(target_os = "linux")]
    return read_arguments(
        &service_manager::systemd_global_dir_path().join(format!("{}.service", service_name())),
        unit_arguments,
    );
    #[cfg(target_os = "macos")]
    return read_arguments(
        &Path::new("/Library/LaunchDaemons").join(format!("{}.plist", service_name())),
        plist_arguments,
    );
    #[cfg(windows)]
    scm_command_line().map(|line| line.map(|line| command_line_arguments(&line)))
}

#[cfg(unix)]
fn read_arguments(
    file: &Path,
    arguments: fn(&str) -> Vec<String>,
) -> Result<Option<Vec<String>>, String> {
    match std::fs::read_to_string(file) {
        Ok(text) => Ok(Some(arguments(&text))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("cannot read {}: {e}", file.display())),
    }
}

/// The absolute path after the first `--state-dir` among `arguments`.
fn state_dir_of(arguments: Vec<String>) -> Option<PathBuf> {
    absolute_after(arguments, "--state-dir")
}

/// The absolute path after the first `flag` among `arguments`.
fn absolute_after(arguments: Vec<String>, flag: &str) -> Option<PathBuf> {
    let mut arguments = arguments.into_iter();
    arguments.find(|argument| argument == flag)?;
    let dir = PathBuf::from(arguments.next()?);
    dir.is_absolute().then_some(dir)
}

/// Deregister the service. The install layout and state are never deleted.
///
/// The second service last, as it is stopped last (CLT-service-accounts-sysusers-network §17), and
/// stopped first: a
/// deregistration leaves a running service running, and one that outlived its unit would go on
/// running the Managed Processes with nothing left to stop it by.
///
/// Each is tried whatever became of the other: a Client whose deregistration failed leaves no
/// second service registered behind it.
///
/// On Windows the machine `Path` then loses the entry the system install added, and only that
/// one (CLT-install-uninstall-scripts). A failed change of it is a warning.
///
/// # Errors
/// Returns every error: the manager cannot uninstall the service, or stop or uninstall the second
/// service.
pub fn uninstall(level: ServiceLevel) -> Result<(), String> {
    // Read while the registration still names the program (CLT-install-uninstall-scripts).
    #[cfg(windows)]
    let entry = registered_path_entry(level);
    let manager = manager(level);
    let result = uninstall_with(manager.as_deref(), &mut || remove_agents(level).map(|_| ()));
    // The entry goes once the Client is deregistered, or marked for deletion where the uninstall
    // succeeded; a failed change leaves it deregistered.
    #[cfg(windows)]
    if result.is_ok() || matches!(registration(level), Ok(None)) {
        let machine = super::windows_config::MachineEnvironment;
        let warning = match entry {
            Ok(Some(current)) => remove_path_entry(&machine, &current),
            Ok(None) => None,
            Err(e) => Some(format!(
                "the machine Path was left as it was, since the registration could not be read: \
                 {e}"
            )),
        };
        if let Some(warning) = warning {
            println!("warning: {warning}");
        }
    }
    result
}

/// Deregisters the Client through `manager`, then the second service through `remove_agents`,
/// the second whatever became of the first.
///
/// # Errors
/// Returns every error, the Client's first.
fn uninstall_with(
    manager: Result<&dyn ServiceManager, &String>,
    remove_agents: &mut dyn FnMut() -> Result<(), String>,
) -> Result<(), String> {
    let client = manager.map_err(Clone::clone).and_then(|manager| {
        manager
            .uninstall(ServiceUninstallCtx { label: label() })
            .map_err(|e| format!("cannot uninstall the service: {e}"))
    });
    let agents = remove_agents();
    match (client, agents) {
        (Ok(()), Ok(())) => Ok(()),
        (Err(e), Ok(())) | (Ok(()), Err(e)) => Err(e),
        (Err(client), Err(agents)) => Err(format!("{client}; {agents}")),
    }
}

/// What `service uninstall --purge` removes, and what it looks at to name what it leaves
/// (CLT-install-uninstall-scripts).
#[derive(Debug, Clone, Default)]
pub struct Purge {
    /// The layout root and then the data root, each removed with everything beneath it.
    pub roots: Vec<PathBuf>,
    /// The configuration, the state directory and the Supervisors' root as the install found them.
    /// Each goes with a root it lies beneath, and is left and named otherwise.
    pub found: Vec<PathBuf>,
}

/// What a purge did not remove.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Purged {
    /// What exists outside the roots and was left in place.
    pub left: Vec<PathBuf>,
    /// What a root reached only through a link: the path in the root, and what it led to. The
    /// link went, and what it led to was left in place.
    pub unlinked: Vec<(PathBuf, PathBuf)>,
    /// Each path the purge failed to remove, with why.
    pub failed: Vec<String>,
}

impl Purged {
    /// The lines that name what was left in place, for the output.
    #[must_use]
    pub fn describe_left(&self) -> Vec<String> {
        let outside = self.left.iter().map(|path| {
            format!(
                "left in place, outside the layout root and the data root: {}",
                path.display()
            )
        });
        let unlinked = self.unlinked.iter().map(|(path, target)| {
            format!(
                "left in place: {}, which {} reached through a link; the link was removed",
                target.display(),
                path.display()
            )
        });
        outside.chain(unlinked).collect()
    }

    /// Whether every path beneath the roots is gone.
    ///
    /// # Errors
    /// Returns each path the purge failed to remove.
    pub fn result(&self) -> Result<(), String> {
        if self.failed.is_empty() {
            return Ok(());
        }
        Err(format!(
            "the service was deregistered, and the purge failed to remove: {}",
            self.failed.join("; ")
        ))
    }
}

/// What the guard of a purge compares the roots with (CLT-install-uninstall-scripts §28).
#[derive(Debug, Clone, Default)]
pub struct Host {
    /// The home directory of the account that runs the command.
    pub home: Option<PathBuf>,
    /// The program the registration of the service runs; `None` where none is registered.
    pub program: Option<PathBuf>,
}

impl Host {
    /// This host at `level`: the home directory `std::env::home_dir` names, and the program of
    /// the registration at that scope.
    ///
    /// # Errors
    /// Returns an error if the registration exists and cannot be read.
    pub fn at(level: ServiceLevel) -> Result<Host, String> {
        Ok(Host {
            home: std::env::home_dir(),
            program: registered_program(level)?,
        })
    }
}

/// The program the registration of this service at `level` runs: the first word of the command
/// line the Client wrote. At user scope the unit or the plist in the user's own directory, which
/// [`registered_arguments`] does not read. `None` where no registration exists.
///
/// # Errors
/// Returns an error if the registration exists and cannot be read.
fn registered_program(level: ServiceLevel) -> Result<Option<PathBuf>, String> {
    let arguments = match level {
        ServiceLevel::System => registered_arguments(level)?,
        ServiceLevel::User => user_registered_arguments()?,
    };
    Ok(arguments
        .and_then(|arguments| arguments.into_iter().next())
        .map(PathBuf::from))
}

/// Refuses a purge of `layout_root` and `data_root` that would remove what is no install
/// (CLT-install-uninstall-scripts §28): a filesystem, drive or share root, the home directory
/// of `host`, a layout root without `current` and `versions/`, a data root without
/// `supervisor.toml` and `state/`, and a layout root whose `current/supervisor` the registration
/// does not run. Each root is judged with its links resolved. A root that does not exist passes the
/// checks of its contents.
///
/// # Errors
/// Returns the root and the reason of the refusal.
pub fn guard_roots(layout_root: &Path, data_root: &Path, host: &Host) -> Result<(), String> {
    let refused = |root: &Path, why: String| {
        Err(format!(
            "refused to purge {}: {why}; nothing was stopped, deregistered or removed",
            root.display()
        ))
    };
    let home = host.home.as_deref().map(layout::resolved);
    for (root, which) in [(layout_root, "layout root"), (data_root, "data root")] {
        let resolved = layout::resolved(root);
        if layout::is_filesystem_root(&resolved) {
            return refused(
                root,
                format!("the {which} is a filesystem root ({})", resolved.display()),
            );
        }
        if home
            .as_deref()
            .is_some_and(|home| layout::same_path(home, &resolved))
        {
            return refused(
                root,
                format!(
                    "the {which} is the home directory of this account ({})",
                    resolved.display()
                ),
            );
        }
    }
    let holds_one = |root: &Path, names: [&str; 2]| match std::fs::symlink_metadata(root) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => true,
        _ => names
            .iter()
            .any(|name| std::fs::symlink_metadata(root.join(name)).is_ok()),
    };
    let layout_resolved = layout::resolved(layout_root);
    if !holds_one(&layout_resolved, ["current", "versions"]) {
        return refused(
            layout_root,
            "the layout root holds neither `current` nor `versions/`".to_string(),
        );
    }
    if !holds_one(
        &layout::resolved(data_root),
        [crate::config::init::FILE_NAME, layout::STATE_DIR_NAME],
    ) {
        return refused(
            data_root,
            format!(
                "the data root holds neither `{}` nor `{}/`",
                crate::config::init::FILE_NAME,
                layout::STATE_DIR_NAME
            ),
        );
    }
    if let Some(program) = &host.program {
        let runs_current = program
            .file_name()
            .is_some_and(|name| name == layout::BINARY_FILENAME)
            && program
                .parent()
                .is_some_and(|current| current.file_name().is_some_and(|name| name == "current"))
            && program
                .parent()
                .and_then(Path::parent)
                .is_some_and(|root| layout::same_path(&layout::resolved(root), &layout_resolved));
        if !runs_current {
            return refused(
                layout_root,
                format!(
                    "the registered service runs {}, not `current/{}` beneath this layout root",
                    program.display(),
                    layout::BINARY_FILENAME
                ),
            );
        }
    }
    Ok(())
}

/// What `service uninstall` finds of an install while the registration still names it.
struct Installed {
    layout_root: PathBuf,
    data_root: PathBuf,
    config_path: PathBuf,
    /// The configuration, its `state_dir` the one the service runs with where that is decided;
    /// why it cannot be read.
    config: Result<Option<crate::config::ClientConfig>, String>,
}

/// The roots, the configuration and the state directory of the install `args` names, resolved
/// as [`plan_purge`] documents. `None` for a configuration whose state directory cannot be
/// decided.
fn installed(
    args: &crate::cli::UninstallArgs,
    config: Option<&Path>,
    state_dir: Option<&Path>,
) -> Result<Installed, String> {
    let absolute = |path: &Path| {
        std::path::absolute(path).map_err(|e| format!("cannot absolutize {}: {e}", path.display()))
    };
    let level = ServiceLevel::from(args.scope);
    let layout_root = match &args.root {
        Some(root) => absolute(root)?,
        None => default_layout_root(level)?,
    };
    let data_root = match args.data_root() {
        Some(data) => absolute(data)?,
        None => default_root(level)?,
    };
    let config_path = match config {
        Some(config) => absolute(config)?,
        None => registered_config(level)?
            .unwrap_or_else(|| data_root.join(crate::config::init::FILE_NAME)),
    };
    let roots = layout::Roots {
        named: state_dir.map(absolute).transpose()?,
        registered: registered_state_dir(level)?,
        data: data_root.clone(),
        layout: layout_root.clone(),
    };
    let config = crate::config::ClientConfig::load_held(&config_path).map(|mut config| {
        let state_dir = config.service_state_dir(&roots).ok()?;
        config.state_dir = state_dir;
        Some(config)
    });
    Ok(Installed {
        layout_root,
        data_root,
        config_path,
        config,
    })
}

/// The state directory the installed service runs with, found as [`plan_purge`] finds it, while
/// the registration still names it: where `service uninstall` deletes a bootstrap identity an
/// install left (CLT-install-uninstall-scripts §14). `None` where the configuration cannot be read.
///
/// # Errors
/// Returns an error if a root cannot be resolved or the registration cannot be read.
pub fn installed_state_dir(
    args: &crate::cli::UninstallArgs,
    config: Option<&Path>,
    state_dir: Option<&Path>,
) -> Result<Option<PathBuf>, String> {
    Ok(installed(args, config, state_dir)?
        .config
        .ok()
        .flatten()
        .map(|config| config.state_dir))
}

/// What `service uninstall` with `args` purges (CLT-install-uninstall-scripts); `None` without
/// `--purge`. The two roots are resolved from the flags as `install` resolves them, and must pass
/// [`guard_roots`] against this host. The configuration is the one `config` names, else the one
/// the registration names, else the one in the data root. The state directory is the one
/// `state_dir` names, else the one the registration or the configuration names, and the
/// Supervisors' root follows from them. A configuration that cannot be read names neither of the
/// two, and the output says so; the roots go all the same.
///
/// # Errors
/// Returns an error if a root cannot be resolved, the guard refuses the roots, or the registration
/// cannot be read.
pub fn plan_purge(
    args: &crate::cli::UninstallArgs,
    config: Option<&Path>,
    state_dir: Option<&Path>,
) -> Result<Option<Purge>, String> {
    if !args.purge {
        return Ok(None);
    }
    let host = Host::at(ServiceLevel::from(args.scope))?;
    plan_purge_on(args, config, state_dir, &host)
}

/// [`plan_purge`] with the roots guarded against `host`.
///
/// # Errors
/// As [`plan_purge`].
pub fn plan_purge_on(
    args: &crate::cli::UninstallArgs,
    config: Option<&Path>,
    state_dir: Option<&Path>,
    host: &Host,
) -> Result<Option<Purge>, String> {
    if !args.purge {
        return Ok(None);
    }
    let installed = installed(args, config, state_dir)?;
    guard_roots(&installed.layout_root, &installed.data_root, host)?;
    let mut found = vec![installed.config_path.clone()];
    match installed.config {
        Ok(Some(config)) => {
            found.push(config.state_dir.clone());
            found.push(config.supervisors_root());
        }
        Ok(None) => {}
        Err(e) => println!(
            "warning: {e}; a state directory or Supervisors' root it names outside the roots is \
             not named here"
        ),
    }
    let (layout_root, data_root) = (installed.layout_root, installed.data_root);
    Ok(Some(Purge {
        roots: vec![layout_root, data_root],
        found,
    }))
}

/// Stops the services through `stop`, deregisters them through `deregister`, and then, with
/// `purge`, removes the roots. Without `purge` nothing is stopped here and nothing is removed.
///
/// With `purge` a stop that failed deregisters nothing and removes nothing
/// (CLT-install-uninstall-scripts §24): a Client that runs on would write into the emptied
/// roots. A deregistration that failed removes nothing: a service still registered would start
/// against an emptied layout.
///
/// Nothing outside the roots is removed, and no link beneath a root is followed
/// ([`layout::remove_root`]). What [`Purge::found`] names outside the roots exists afterwards and
/// is returned as left. What it names beneath a root only through a link is returned as unlinked,
/// with what the link led to. Each path that could not be removed is returned as failed, after
/// everything else was tried.
///
/// # Errors
/// Returns the stop's error or the deregistration's.
pub fn deregister_then_purge(
    stop: &mut dyn FnMut() -> Result<(), String>,
    deregister: &mut dyn FnMut() -> Result<(), String>,
    purge: Option<&Purge>,
) -> Result<Option<Purged>, String> {
    if purge.is_some() {
        stop().map_err(|e| format!("{e}; nothing was deregistered or purged"))?;
    }
    if let Err(e) = deregister() {
        return Err(match purge {
            Some(_) => format!("{e}; nothing was purged, since the service is still registered"),
            None => e,
        });
    }
    let Some(purge) = purge else {
        return Ok(None);
    };
    let roots: Vec<&Path> = purge.roots.iter().map(PathBuf::as_path).collect();
    // Decided before the removal: what lies beneath a root only through a link, or is a link
    // itself, is not removed, and neither is its target.
    let resolved_roots: Vec<PathBuf> = roots.iter().map(|root| layout::resolved(root)).collect();
    let mut left = Vec::new();
    let mut unlinked = Vec::new();
    for path in &purge.found {
        let Ok(meta) = std::fs::symlink_metadata(path) else {
            continue;
        };
        let with_a_root = roots.contains(&path.as_path())
            || (!meta.file_type().is_symlink()
                && path
                    .parent()
                    .is_some_and(|parent| layout::beneath(parent, &roots).is_ok()));
        if with_a_root {
            continue;
        }
        if !roots.iter().any(|root| path.starts_with(root)) {
            if !left.contains(path) {
                left.push(path.clone());
            }
            continue;
        }
        // In a root through a link: the link goes, and what it leads to stays where it lies
        // outside the roots.
        let Ok(target) = std::fs::canonicalize(path) else {
            continue;
        };
        let target = layout::resolved(&target);
        if !resolved_roots.iter().any(|root| target.starts_with(root))
            && !unlinked.iter().any(|(_, known)| *known == target)
        {
            unlinked.push((path.clone(), target));
        }
    }
    let mut failed = Vec::new();
    for root in &roots {
        for path in layout::remove_root(root) {
            if !failed.contains(&path) {
                failed.push(path);
            }
        }
    }
    Ok(Some(Purged {
        left,
        unlinked,
        failed,
    }))
}

/// Stops the Client and the second service before a purge deregisters them, and waits for each
/// (CLT-install-uninstall-scripts §24). A service that is not registered, or does not run, is
/// passed over. Nothing is started again where a stop fails: the purge refuses then.
///
/// On Windows the SCM's stop is waited out as [`halt_for_removal`] waits. At system scope on Linux
/// and macOS each is stopped as a stop for a change stops it: systemd's stop is waited for, and a
/// launchd job is removed from launchd, since `launchctl stop` sees a `KeepAlive` job started
/// again. At user scope the manager stops each, and the purge waits until the manager reports it
/// running no more, up to [`STOPPING`]: `launchctl stop` returns once it has sent the signal.
///
/// # Errors
/// Returns why each that could not be stopped was not, naming it.
pub fn halt_for_purge(level: ServiceLevel) -> Result<(), String> {
    #[cfg(windows)]
    {
        let _ = level;
        halt_for_removal()
    }
    #[cfg(unix)]
    {
        if level == ServiceLevel::System {
            return halt_for_removal_with(&mut |label| {
                let now = activity(label).map_err(|e| format!("cannot stop {label}: {e}"))?;
                if now == Activity::Stopped
                    && !held(label).map_err(|e| format!("cannot stop {label}: {e}"))?
                {
                    return Ok(false);
                }
                stop_for_change(label).map(|()| true)
            });
        }
        let manager = manager(level)?;
        halt_for_removal_with(&mut |label| stop_through(&*manager, label, STOPPING))
    }
}

/// Stops `label` through `manager` where the manager knows it and it runs, and waits until the
/// manager reports it running no more, up to `within`; answers whether it ran. launchd reports a
/// job running while it has a process, and `launchctl stop` does not wait for that process to end.
///
/// # Errors
/// Returns why it could not be asked or stopped, naming it, or that it still ran after `within`.
#[cfg(any(unix, test))]
fn stop_through(
    manager: &dyn ServiceManager,
    label: &ServiceLabel,
    within: std::time::Duration,
) -> Result<bool, String> {
    let runs = || {
        manager
            .status(ServiceStatusCtx {
                label: label.clone(),
            })
            .map(|status| status == ServiceStatus::Running)
            .map_err(|e| format!("cannot stop {label}: cannot ask whether it runs: {e}"))
    };
    if !runs()? {
        return Ok(false);
    }
    manager
        .stop(service_manager::ServiceStopCtx {
            label: label.clone(),
        })
        .map_err(|e| format!("cannot stop {label}: {e}"))?;
    let until = std::time::Instant::now() + within;
    while runs()? {
        if std::time::Instant::now() >= until {
            return Err(format!(
                "{label} still runs {}s after its stop",
                within.as_secs()
            ));
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    Ok(true)
}

/// Stops and deregisters the second service, where one is registered
/// (CLT-service-accounts-sysusers-network §16,
/// `--no-process-account`), and on macOS removes the directory of its socket once launchd holds
/// it no more, warning where that directory stays. Returns whether there was one.
///
/// # Errors
/// Returns an error if the manager cannot stop or uninstall it, or, on macOS, if launchd still
/// holds it afterwards.
pub fn remove_agents(level: ServiceLevel) -> Result<bool, String> {
    if !agents_registered(level) {
        return Ok(false);
    }
    let manager = manager(level)?;
    #[cfg(target_os = "macos")]
    {
        let name = agents_service_name();
        // As long as launchd gives the job to exit, and a little more for launchd itself.
        remove_launchd_job(
            &*manager,
            agents_label(),
            &mut || launchd_loaded(&name),
            LAUNCHD_EXIT_TIMEOUT + std::time::Duration::from_secs(5),
        )?;
        // What systemd removes with the runtime directory, removed here once the job is gone.
        if let Err(e) = remove_socket_dir(&agents_socket()) {
            println!("warning: {e}");
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        // `sc stop` refuses a service that is not running, which systemd's stop does not, and
        // returns before the service has stopped.
        let native = NativeService::new(level);
        if native.to_stop(&agents_label())? {
            (native.halt)(&native, agents_label())
                .map_err(|e| format!("cannot stop the second service: {e}"))?;
        }
        manager
            .uninstall(ServiceUninstallCtx {
                label: agents_label(),
            })
            .map_err(|e| format!("cannot uninstall the second service: {e}"))?;
    }
    Ok(true)
}

/// Which of the two services ran before a stop for a change stopped them, and are to run again
/// once the change has succeeded.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Halted {
    pub client: bool,
    pub agents: bool,
}

/// How a stop for a change failed: why, and which services it found running and stopped before it
/// failed — the Client, where it then could not be started again too.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HaltError {
    pub error: String,
    pub stopped: Halted,
}

/// Stops the Client, then the second service, through `stop`, which answers whether the service
/// ran. Where the second cannot be stopped, the Client is started again through `start` if this
/// stopped it: a halt that fails leaves both as it found them, as far as it can.
///
/// # Errors
/// Returns why a service could not be stopped, and why the Client could not be started again,
/// with what this stopped.
fn halt_with(
    stop: &mut dyn FnMut(&ServiceLabel) -> Result<bool, String>,
    start: &mut dyn FnMut(&ServiceLabel) -> Result<(), String>,
) -> Result<Halted, HaltError> {
    let client = stop(&label()).map_err(|error| HaltError {
        error,
        stopped: Halted::default(),
    })?;
    let stopped = Halted {
        client,
        agents: false,
    };
    match stop(&agents_label()) {
        Ok(agents) => Ok(Halted { client, agents }),
        Err(e) if client => match start(&label()) {
            Ok(()) => Err(HaltError { error: e, stopped }),
            Err(again) => Err(HaltError {
                error: format!(
                    "{e}; and the Client, stopped for it, cannot be started again: {again}"
                ),
                stopped,
            }),
        },
        Err(error) => Err(HaltError { error, stopped }),
    }
}

/// Stops the Client, then the second service, and waits until each has stopped and its process
/// has ended, up to [`STOPPING`] each, so that nothing runs under an account whose files an
/// install is about to re-own (CLT-service-accounts-sysusers-network §26). Returns which ran: what
/// systemd reports
/// active or activating, what launchd holds with a process. A job launchd holds without one —
/// waiting to be started again — is removed too, or launchd could start it under the former
/// account meanwhile.
///
/// # Errors
/// Returns why one could not be stopped, or that one had not ended within [`STOPPING`], with what
/// this stopped; what ran is started again — the one whose stop failed among them, whose stop may
/// have taken it down later — and nothing is changed.
#[cfg(unix)]
pub fn halt_for_change(level: ServiceLevel) -> Result<Halted, HaltError> {
    halt_with(
        &mut |label| {
            let now = activity(label)?;
            let ran = matches!(now, Activity::Running | Activity::Starting);
            if now == Activity::Stopped && !held(label)? {
                return Ok(false);
            }
            match stop_for_change(label) {
                Ok(()) => Ok(ran),
                Err(e) if ran => Err(match start_for_change(level, label) {
                    Ok(()) => format!("{e}; it was started again"),
                    Err(again) => format!("{e}; and it cannot be started again: {again}"),
                }),
                Err(e) => Err(e),
            }
        },
        &mut |label| start_for_change(level, label),
    )
}

/// Starts again what [`halt_for_change`] stopped, once the change has succeeded ([`resumed`]): the
/// second service first where nothing pulls it in.
///
/// # Errors
/// Returns why a service could not be started, or that one still starting or stopping did not
/// settle in time.
#[cfg(unix)]
pub fn resume(level: ServiceLevel, halted: Halted) -> Result<(), String> {
    resume_with(
        &resumed(halted, agents_registered(level), PULLED_IN),
        &mut |label| activity(label),
        &mut |label| start_for_change(level, label),
        STOPPING,
    )
}

/// What a stop for a change stopped, for a message: `the Client`, `the second service`, or both;
/// `None` where it stopped nothing.
#[must_use]
pub fn describe_halted(halted: Halted) -> Option<&'static str> {
    match (halted.client, halted.agents) {
        (true, true) => Some("the Client and the second service"),
        (true, false) => Some("the Client"),
        (false, true) => Some("the second service"),
        (false, false) => None,
    }
}

/// Whether an install changes an account a service runs under
/// (CLT-service-accounts-sysusers-network §26): the
/// registration names a process account and the install names another or none, or the Client's
/// registration names another account than the install — root where it names none. A first
/// registration changes nothing, and neither does a process account added where none was.
#[must_use]
pub fn account_changes(
    client: Option<&Registration>,
    run_as: Option<&str>,
    agents: Option<&Registration>,
    process: Option<&str>,
) -> bool {
    let process_changes = agents
        .and_then(|agents| agents.account.as_deref())
        .is_some_and(|former| process != Some(former));
    let client_changes = client
        .is_some_and(|client| client.account.as_deref().unwrap_or(ROOT) != run_as.unwrap_or(ROOT));
    process_changes || client_changes
}

/// Stops `label` for a change and waits until it has stopped, up to [`STOPPING`]. systemd's stop
/// is queued and waited out. A launchd job is removed from launchd — `launchctl stop` alone sees
/// a `KeepAlive` job started again — and waited for until launchd holds it no more; its plist
/// stays, and [`start_for_change`] or `service start` loads it again.
///
/// # Errors
/// Returns why the stop could not be asked for, or that the service had not stopped in time.
#[cfg(unix)]
fn stop_for_change(label: &ServiceLabel) -> Result<(), String> {
    use std::process::Stdio;
    let name = label.to_qualified_name();
    #[cfg(target_os = "linux")]
    let (program, args, mut stopped): (_, _, Box<dyn FnMut() -> Result<bool, String>>) = (
        "systemctl",
        vec![
            "stop".to_string(),
            "--no-block".to_string(),
            format!("{name}.service"),
        ],
        Box::new(|| activity(label).map(|now| now == Activity::Stopped)),
    );
    #[cfg(target_os = "macos")]
    let (program, args, mut stopped): (_, _, Box<dyn FnMut() -> Result<bool, String>>) = (
        "launchctl",
        vec!["remove".to_string(), name.clone()],
        Box::new(|| launchd_loaded(&name).map(|loaded| !loaded)),
    );
    let status = std::process::Command::new(program)
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("cannot run {program}: {e}"))?;
    if !status.success() && !stopped()? {
        return Err(format!(
            "cannot stop {name}: `{program} {}` failed",
            args.join(" ")
        ));
    }
    let until = std::time::Instant::now() + STOPPING;
    while !stopped()? {
        if std::time::Instant::now() >= until {
            return Err(format!(
                "{name} has not stopped {}s after its stop",
                STOPPING.as_secs()
            ));
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    Ok(())
}

/// Starts `label` again after a stop for a change, through the manager — on macOS from its plist
/// first, where the stop removed the job from launchd ([`load_removed_job`]).
///
/// # Errors
/// Returns why it could not be started.
#[cfg(unix)]
fn start_for_change(level: ServiceLevel, label: &ServiceLabel) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    if load_removed_job(level, label)? {
        return Ok(());
    }
    manager(level)?
        .start(ServiceStartCtx {
            label: label.clone(),
        })
        .map_err(|e| format!("cannot start {label}: {e}"))
}

/// Stops the Client, then the second service, through `stop`: each tried whatever became of the
/// other, and nothing started again.
///
/// # Errors
/// Returns why each that could not be stopped was not.
fn halt_for_removal_with(
    stop: &mut dyn FnMut(&ServiceLabel) -> Result<bool, String>,
) -> Result<(), String> {
    let failed: Vec<String> = [label(), agents_label()]
        .iter()
        .filter_map(|label| stop(label).err())
        .collect();
    if failed.is_empty() {
        Ok(())
    } else {
        Err(failed.join("; "))
    }
}

/// What [`resume`] starts, in order: where the Client ran, what `start` starts — the second
/// service first where one is registered now and nothing pulls it in — and where the second
/// service alone ran and is registered still, that one. What did not run stays stopped.
fn resumed(halted: Halted, agents_registered: bool, pulled_in: bool) -> Vec<ServiceLabel> {
    if halted.client {
        return started(agents_registered, pulled_in);
    }
    if halted.agents && agents_registered {
        return vec![agents_label()];
    }
    Vec::new()
}

/// Starts each of `labels` through `start`, asking `activity` first: one that runs — started by
/// hand meanwhile — is not started twice, which the SCM would refuse; one still starting or
/// stopping is asked again until it has settled, up to `within`; one stopped is started. One that
/// has not settled by then is an error, and what is recorded to run again stays recorded.
///
/// # Errors
/// Returns why a service could not be asked or started, or that it did not settle.
fn resume_with(
    labels: &[ServiceLabel],
    activity: &mut dyn FnMut(&ServiceLabel) -> Result<Activity, String>,
    start: &mut dyn FnMut(&ServiceLabel) -> Result<(), String>,
    within: std::time::Duration,
) -> Result<(), String> {
    for label in labels {
        let which = if *label == agents_label() {
            "the second service"
        } else {
            "the service"
        };
        let until = std::time::Instant::now() + within;
        loop {
            match activity(label)? {
                Activity::Running => break,
                Activity::Stopped => {
                    start(label).map_err(|e| format!("cannot start {which}: {e}"))?;
                    break;
                }
                pending if std::time::Instant::now() >= until => {
                    return Err(format!(
                        "{which} is still {} after {}s, and is not started again",
                        if pending == Activity::Starting {
                            "starting"
                        } else {
                            "stopping"
                        },
                        within.as_secs()
                    ));
                }
                _ => std::thread::sleep(std::time::Duration::from_millis(250)),
            }
        }
    }
    Ok(())
}

/// The installed service: what `service start`, `stop` and `status` act on.
pub struct NativeService {
    level: ServiceLevel,
    /// The service manager of the host; a test's own in its place.
    manager: fn(ServiceLevel) -> Result<Box<dyn ServiceManager>, String>,
    /// Whether a second service is registered at a level.
    agents_registered: fn(ServiceLevel) -> bool,
    /// What a service is doing, where a stop must ask first: under the SCM, whose `sc stop`
    /// refuses a service that does not run (1062) and one still starting (1061), and whose
    /// stopped and pending states `service-manager` reports alike. `None` where a stop of a
    /// stopped service stops nothing — systemd and launchd.
    activity: Option<Asked>,
    /// How a service that is to be stopped is stopped: by the manager, and under the SCM, whose
    /// stop returns before the service has, by a stop that waits until its process has ended.
    halt: fn(&NativeService, ServiceLabel) -> Result<(), String>,
}

/// How a stop asks what a service is doing.
type Asked = fn(&ServiceLabel) -> Result<Activity, String>;

/// What a service is doing, as a stop needs to know it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Activity {
    Running,
    Starting,
    Stopping,
    Stopped,
}

/// How long a stop waits for a service that is still starting before it stops it anyway.
const STARTING: std::time::Duration = std::time::Duration::from_secs(30);

/// How long a stop for a change, and under the SCM every stop, waits for a service and its
/// process to end: longer than the second service takes to stop its programs, which
/// [`AGENTS_STOP_TIMEOUT_SECS`] bounds on systemd.
const STOPPING: std::time::Duration = std::time::Duration::from_secs(60);

/// Stops `label` through the manager.
#[cfg(any(not(windows), test))]
fn halt_by_the_manager(service: &NativeService, label: ServiceLabel) -> Result<(), String> {
    (service.manager)(service.level)?
        .stop(service_manager::ServiceStopCtx { label })
        .map_err(|e| e.to_string())
}

impl NativeService {
    /// A handle to the service at the given level.
    #[must_use]
    pub fn new(level: ServiceLevel) -> Self {
        Self {
            level,
            manager,
            agents_registered,
            #[cfg(windows)]
            activity: Some(|label| super::windows_config::activity(&label.to_qualified_name())),
            #[cfg(not(windows))]
            activity: None,
            #[cfg(windows)]
            halt: |_, label| {
                super::windows_config::stop_and_wait(&label.to_qualified_name(), STOPPING)
                    .map(|_| ())
            },
            #[cfg(not(windows))]
            halt: halt_by_the_manager,
        }
    }

    /// Whether `label` is to be stopped: not where it does not run or is stopping already, and
    /// where it is still starting, once it has started — or once [`STARTING`] has passed.
    ///
    /// # Errors
    /// Returns that the manager cannot say what it is doing.
    fn to_stop(&self, label: &ServiceLabel) -> Result<bool, String> {
        let Some(activity) = self.activity else {
            return Ok(true);
        };
        let until = std::time::Instant::now() + STARTING;
        let mut now = activity(label)?;
        while now == Activity::Starting && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(250));
            now = activity(label)?;
        }
        Ok(!matches!(now, Activity::Stopped | Activity::Stopping))
    }
}

/// Whether the Client's registration starts the second service with it: systemd's `Wants=` in the
/// Client's unit does (CLT-service-accounts-sysusers-network §7); a launchd plist names no other
/// job.
const PULLED_IN: bool = cfg!(target_os = "linux");

/// What `start` starts, in order. Where a second service is registered and the Client's unit wants
/// it (`Wants=`, `pulled_in`), the Client alone: the manager starts the second service with it.
/// Where nothing pulls it in — launchd — the second service first, then the Client
/// (CLT-service-accounts-sysusers-network §17).
/// Neither waits for the other: a Client that starts first reaches the second service
/// once it is up.
fn started(agents: bool, pulled_in: bool) -> Vec<ServiceLabel> {
    let mut labels = Vec::new();
    if agents && !pulled_in {
        labels.push(agents_label());
    }
    labels.push(label());
    labels
}

/// What `stop` stops, in order: the Client, then the second service where one is registered —
/// `Wants=` pulls it in on a start but takes it down on no stop
/// (CLT-service-accounts-sysusers-network §17).
fn stopped(agents: bool) -> Vec<ServiceLabel> {
    let mut labels = vec![label()];
    if agents {
        labels.push(agents_label());
    }
    labels
}

/// The state is the Client's.
impl NativeService {
    /// Starts the installed service.
    ///
    /// # Errors
    /// Returns an error if the platform manager refuses.
    pub fn start(&self) -> Result<(), String> {
        for label in started((self.agents_registered)(self.level), PULLED_IN) {
            let which = if label == agents_label() {
                "the second service"
            } else {
                "the service"
            };
            // A job a stop for a change removed from launchd is loaded again from its plist.
            #[cfg(target_os = "macos")]
            if load_removed_job(self.level, &label)
                .map_err(|e| format!("cannot start {which}: {e}"))?
            {
                continue;
            }
            (self.manager)(self.level)?
                .start(ServiceStartCtx { label })
                .map_err(|e| format!("cannot start {which}: {e}"))?;
        }
        Ok(())
    }

    /// Stops the installed service and keeps it stopped: the restart policy covers crashes, never
    /// an explicit stop.
    ///
    /// # Errors
    /// Returns an error if the platform manager refuses.
    pub fn stop(&self) -> Result<(), String> {
        let mut result = Ok(());
        // Each one even when the one before failed: a stop leaves nothing running it can stop.
        for label in stopped((self.agents_registered)(self.level)) {
            let which = if label == agents_label() {
                "the second service"
            } else {
                "the service"
            };
            let stopped = match self.to_stop(&label) {
                Ok(false) => continue,
                Ok(true) => (self.halt)(self, label),
                Err(e) => Err(e),
            }
            .map_err(|e| format!("cannot stop {which}: {e}"));
            if result.is_ok() {
                result = stopped;
            }
        }
        result
    }

    /// The service's current state.
    ///
    /// # Errors
    /// Returns an error if the platform manager cannot be queried.
    pub fn state(&self) -> Result<ServiceState, String> {
        let status = (self.manager)(self.level)?
            .status(ServiceStatusCtx { label: label() })
            .map_err(|e| format!("cannot query the service status: {e}"))?;
        Ok(match status {
            ServiceStatus::NotInstalled => ServiceState::NotInstalled,
            ServiceStatus::Stopped(_) => ServiceState::Stopped,
            ServiceStatus::Running => ServiceState::Running,
        })
    }
}

/// The default **data** root for a scope: `<base>/<PRODUCT_NAME>`, where `supervisor.toml` and the
/// state directory live (CLT-installed-service-and-layout §11).
///
/// One level named after the product, and no level below it: a second installation is a second
/// build (CLT-installed-service-and-layout §9), so there is nothing for a deeper level to
/// distinguish. `--data-root` overrides it, `--root` collapses both halves into one directory, and
/// no path is ever fixed.
///
/// # Errors
/// Returns an error if the platform's base directory cannot be determined from the environment.
pub fn default_root(level: ServiceLevel) -> Result<PathBuf, String> {
    Ok(per_product(default_base(level)?))
}

/// The default root of the executable layout — `versions/` and the `current` pointer — for a
/// scope.
///
/// **Linux at system scope is the only place this differs from the data root**
/// (CLT-installed-service-and-layout §12). A binary staged under `/var/lib` carries the SELinux
/// type `var_lib_t`, which systemd may never execute: the service would register cleanly and then
/// die at its first start with `status=203/EXEC` on every enforcing host (Fedora, RHEL, SUSE 16).
/// The layout therefore lives under `/opt`, whose `usr_t` label is an entrypoint type systemd runs
/// third-party services from, and which every version the self-update stages later inherits.
///
/// Everywhere else — macOS, Windows, and every user scope — layout and data share
/// [`default_root`]. Windows does not split even under the MSI: `Program Files` holds the
/// installer's payload and nothing the daemon rewrites, because the self-update means the
/// service's own account must be able to write `versions/` and `current`
/// (CLT-service-accounts-sysusers-network §1).
///
/// # Errors
/// Returns an error if the platform's base directory cannot be determined from the environment.
pub fn default_layout_root(level: ServiceLevel) -> Result<PathBuf, String> {
    #[cfg(target_os = "linux")]
    if level == ServiceLevel::System {
        return Ok(per_product(PathBuf::from("/opt")));
    }
    default_root(level)
}

/// `<base>/<PRODUCT_NAME>` — one level, named after the product
/// (CLT-installed-service-and-layout §11).
fn per_product(base: PathBuf) -> PathBuf {
    base.join(PRODUCT_NAME)
}

#[cfg(test)]
mod tests {
    use super::launchd::{launchd_pid, plist_disabled};
    use super::systemd::{systemd_activity, systemd_main_pid};
    use super::*;
    use crate::service::layout;

    /// CLT-service-accounts-sysusers-network's whole mechanism: a label with no qualifier and no
    /// organization renders the
    /// same through *both* of the crate's functions, so systemd, launchd, and the SCM show one
    /// name. A dot anywhere in it would split the label again and undo that.
    /// Verifies: CLT-installed-service-and-layout, CLT-service-accounts-sysusers-network
    #[test]
    fn every_backend_renders_the_same_name() {
        let label = label();
        assert_eq!(
            label.to_qualified_name(),
            PRODUCT_NAME,
            "launchd and the SCM"
        );
        assert_eq!(label.to_script_name(), PRODUCT_NAME, "systemd");
        assert!(
            !PRODUCT_NAME.contains('.'),
            "a dot would split the label again"
        );
    }

    /// The service carries the **product's** name and the program carries its own
    /// (CLT-service-accounts-sysusers-network §6).
    /// They are separate constants holding different strings, and the day someone
    /// derives one from the other, one published package Set stops serving every variant.
    /// Verifies: CLT-installed-service-and-layout, CLT-service-accounts-sysusers-network
    #[test]
    fn the_service_is_named_after_the_product_not_the_program() {
        assert_eq!(service_name(), PRODUCT_NAME);
        assert_eq!(service_name(), "opamp-fleet");
        assert_eq!(layout::COMPONENT, "supervisor");
        assert_ne!(
            service_name(),
            layout::COMPONENT,
            "the product names the installation, the program names the file"
        );
    }

    /// No suffix, on any platform: one build installs one service, so there is no second one to
    /// tell apart and nothing for a verb to look up (CLT-service-accounts-sysusers-network §17 and
    /// CLT-installed-service-and-layout §10).
    /// Verifies: CLT-installed-service-and-layout, CLT-service-accounts-sysusers-network
    #[test]
    fn the_service_name_carries_no_suffix() {
        assert!(!service_name().contains('-') || service_name() == PRODUCT_NAME);
        assert_eq!(
            service_name(),
            PRODUCT_NAME,
            "whatever the product is called, the service is called exactly that"
        );
    }

    /// The display name is prose and the service name is a slug; neither is derived from the
    /// other, because no rule that produces `OpAMP Fleet Agent` from `opamp-fleet` would still
    /// read correctly for the next variant build (CLT-installed-service-and-layout §2).
    /// Verifies: CLT-installed-service-and-layout
    #[test]
    fn the_names_a_human_reads() {
        assert_eq!(display_name(), PRODUCT_TITLE);
        assert_ne!(display_name(), service_name());
    }

    /// The Windows Description column is its own field: a service can carry a display name and
    /// still show nothing there, which is what it did. It answers "what is this?", so it must not
    /// simply repeat the display name beside it.
    #[test]
    fn the_windows_services_list_has_a_description_to_show() {
        assert!(
            !WINDOWS_DESCRIPTION.is_empty(),
            "an empty one clears the field"
        );
        assert_ne!(
            WINDOWS_DESCRIPTION,
            display_name(),
            "the description says what this is, it does not restate the display name"
        );
    }

    /// Verifies: CLT-installed-service-and-layout, CLT-service-accounts-sysusers-network
    #[test]
    fn the_installed_command_line_is_the_marker_plus_absolute_paths() {
        let spec = InstallSpec {
            level: ServiceLevel::System,
            program: PathBuf::from("/opt/opamp-fleet/current/supervisor"),
            config_path: PathBuf::from("/var/lib/opamp-fleet/supervisor.toml"),
            state_dir: PathBuf::from("/var/lib/opamp-fleet/state"),
            run_as: Some("opamp-fleet".to_string()),
            agents: None,
        };
        let args = service_args(&spec);
        assert!(
            !args.contains(&OsString::from("opamp-fleet")),
            "the account decides who runs the command, it is never part of it (CLT-service-accounts-sysusers-network)"
        );
        assert!(
            !args.contains(&OsString::from("--instance")),
            "the flag is removed, not hidden (CLT-installed-service-and-layout §10)"
        );
        assert_eq!(args[0], OsString::from("run"));
        assert_eq!(args[1], OsString::from("--service"));
        assert!(args.contains(&OsString::from("/var/lib/opamp-fleet/supervisor.toml")));
        assert!(args.contains(&OsString::from("/var/lib/opamp-fleet/state")));
    }

    /// The Windows recovery actions are configured separately from the policy handed to
    /// `service-manager` (see `windows_config`), so the two could drift into disagreeing about
    /// how long a failed Client waits before it comes back. They read one constant; this is what
    /// says so.
    /// Verifies: CLT-installed-service-and-layout
    #[test]
    fn both_platforms_restart_after_the_same_delay() {
        match RESTART_POLICY {
            RestartPolicy::OnFailure {
                delay_secs,
                max_retries,
                ..
            } => {
                assert_eq!(delay_secs, Some(RESTART_DELAY_SECS));
                assert_eq!(max_retries, None, "a host recovers however long it takes");
            }
            other => panic!("the Client restarts only on failure (CLT-installed-service-and-layout), got {other:?}"),
        }
        // The systemd system unit is the Client's own text now
        // (CLT-service-accounts-sysusers-network §7), so its
        // restart delay is a third place that reads the constant.
        let unit = systemd_unit(&system_spec("/opt/opamp-fleet"), "opamp-fleet").expect("unit");
        assert!(unit.lines().any(|l| l == "Restart=on-failure"), "{unit}");
        assert!(
            unit.lines()
                .any(|l| l == format!("RestartSec={RESTART_DELAY_SECS}")),
            "{unit}"
        );
    }

    pub(super) fn system_spec(layout: &str) -> InstallSpec {
        InstallSpec {
            level: ServiceLevel::System,
            program: PathBuf::from(format!("{layout}/current/supervisor")),
            config_path: PathBuf::from("/var/lib/opamp-fleet/supervisor.toml"),
            state_dir: PathBuf::from("/var/lib/opamp-fleet/state"),
            run_as: Some("opamp-fleet".to_string()),
            agents: None,
        }
    }

    #[cfg(unix)]
    pub(super) fn agents() -> Agents {
        Agents {
            account: "opamp-fleet-agents".to_string(),
            uid: 997,
            gid: 997,
            client_uid: 998,
            socket: PathBuf::from("/run/opamp-fleet-agents/agents.sock"),
        }
    }

    #[cfg(windows)]
    pub(super) fn agents() -> Agents {
        Agents {
            account: r"NT SERVICE\opamp-fleet-agents".to_string(),
            sid: crate::platform::win32::Sid::parse("S-1-5-80-1-2-3-4-5").expect("sid"),
            client_sid: crate::platform::win32::Sid::parse("S-1-5-80-6-7-8-9-10").expect("sid"),
            socket: agents_socket(),
        }
    }

    #[cfg(unix)]
    pub(super) fn with_agents() -> InstallSpec {
        InstallSpec {
            agents: Some(agents()),
            ..system_spec("/opt/opamp-fleet")
        }
    }

    /// The second service is the product's name with `-agents`, one token that every backend
    /// renders alike, and its socket lives in a directory named after it: the runtime directory
    /// under systemd, one that outlasts a reboot on macOS, where `/var/run` is emptied at boot.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[test]
    fn the_second_service_is_named_after_the_product() {
        assert_eq!(agents_service_name(), format!("{PRODUCT_NAME}-agents"));
        let label = agents_label();
        assert_eq!(label.to_qualified_name(), agents_service_name());
        assert_eq!(label.to_script_name(), agents_service_name());
        #[cfg(target_os = "linux")]
        assert_eq!(
            agents_socket(),
            PathBuf::from("/run/opamp-fleet-agents/agents.sock")
        );
        #[cfg(target_os = "macos")]
        assert_eq!(
            agents_socket(),
            PathBuf::from("/Library/Application Support/opamp-fleet-agents/agents.sock")
        );
    }

    #[cfg(unix)]
    fn macos_agents() -> Agents {
        Agents {
            account: "_opamp-fleet-agents".to_string(),
            socket: PathBuf::from("/Library/Application Support/opamp-fleet-agents/agents.sock"),
            ..agents()
        }
    }

    /// Under launchd the second service's plist is the one `service-manager` renders, as it
    /// renders the Client's: the same program as `run --agents` serving the Client's uid, the
    /// process account in `UserName`, the Client's restart policy, and started by `service start`,
    /// not by the install. Under systemd it is the unit the Client writes.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[cfg(unix)]
    #[test]
    fn the_second_services_plist_is_the_one_service_manager_renders() {
        let ctx = agents_install_ctx(&with_agents(), &macos_agents(), false).expect("ctx");
        assert!(ctx.contents.is_none(), "{:?}", ctx.contents);
        assert_eq!(ctx.label, agents_label());
        assert_eq!(
            ctx.program,
            PathBuf::from("/opt/opamp-fleet/current/supervisor")
        );
        assert_eq!(ctx.args, agents_args(&macos_agents()));
        assert_eq!(ctx.username.as_deref(), Some("_opamp-fleet-agents"));
        assert!(
            ctx.autostart,
            "RunAtLoad, held back by Disabled until service start"
        );
        assert_eq!(ctx.restart_policy, RESTART_POLICY);
        assert_eq!(
            (ctx.working_directory, ctx.environment),
            (None, None),
            "nothing the Client's plist does not carry either"
        );

        let ctx = agents_install_ctx(&with_agents(), &agents(), true).expect("ctx");
        assert_eq!(
            ctx.contents,
            Some(agents_unit(&with_agents(), &agents()).expect("unit"))
        );
    }

    /// The Client's plist, which `service-manager` renders from the command line, names the
    /// socket and the process account's uid where a process account is registered, as its unit
    /// does under systemd (CLT-service-accounts-sysusers-network §6).
    /// Verifies: CLT-service-accounts-sysusers-network
    #[cfg(unix)]
    #[test]
    fn the_clients_command_line_names_the_second_service() {
        let spec = InstallSpec {
            agents: Some(macos_agents()),
            ..system_spec("/Library/Application Support/opamp-fleet")
        };
        let args = service_args(&spec);
        let tail: Vec<&std::ffi::OsStr> = args[args.len() - 4..]
            .iter()
            .map(OsString::as_os_str)
            .collect();
        assert_eq!(
            tail,
            [
                "--agents-socket",
                "/Library/Application Support/opamp-fleet-agents/agents.sock",
                "--process-uid",
                "997"
            ]
            .map(std::ffi::OsStr::new)
        );
        assert!(!service_args(&system_spec("/opt/opamp-fleet"))
            .iter()
            .any(|a| a.to_string_lossy().contains("agents")));
    }

    std::thread_local! {
        /// What the [`Recording`] service manager was asked, in order, on this test's thread.
        static ASKED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    /// A service manager that does nothing but note what it is asked, and fails to stop the
    /// Client's service.
    pub(super) struct Recording;

    impl Recording {
        fn note(what: &str, label: &ServiceLabel) {
            ASKED.with(|asked| asked.borrow_mut().push(format!("{what} {label}")));
        }

        pub(super) fn asked() -> Vec<String> {
            ASKED.with(|asked| std::mem::take(&mut *asked.borrow_mut()))
        }
    }

    impl ServiceManager for Recording {
        fn available(&self) -> std::io::Result<bool> {
            Ok(true)
        }
        fn install(&self, ctx: ServiceInstallCtx) -> std::io::Result<()> {
            Recording::note("install", &ctx.label);
            Ok(())
        }
        fn uninstall(&self, ctx: ServiceUninstallCtx) -> std::io::Result<()> {
            Recording::note("uninstall", &ctx.label);
            Ok(())
        }
        fn start(&self, ctx: ServiceStartCtx) -> std::io::Result<()> {
            Recording::note("start", &ctx.label);
            Ok(())
        }
        fn stop(&self, ctx: service_manager::ServiceStopCtx) -> std::io::Result<()> {
            Recording::note("stop", &ctx.label);
            if ctx.label == label() {
                return Err(std::io::Error::other("refused"));
            }
            Ok(())
        }
        fn level(&self) -> SmLevel {
            SmLevel::System
        }
        fn set_level(&mut self, _level: SmLevel) -> std::io::Result<()> {
            Ok(())
        }
        fn status(&self, ctx: ServiceStatusCtx) -> std::io::Result<ServiceStatus> {
            Recording::note("status", &ctx.label);
            Ok(ServiceStatus::Running)
        }
    }

    fn recording(
        level: ServiceLevel,
        agents_registered: fn(ServiceLevel) -> bool,
    ) -> NativeService {
        NativeService {
            level,
            manager: |_| Ok(Box::new(Recording)),
            agents_registered,
            activity: None,
            halt: halt_by_the_manager,
        }
    }

    /// Where a stop asks first — under the SCM — a service that does not run or is stopping
    /// already is not stopped again, and one still starting is stopped once it has started
    /// (CLT-service-accounts-sysusers-network §17).
    /// Verifies: CLT-service-accounts-sysusers-network
    #[test]
    fn a_stop_passes_over_a_service_that_does_not_run() {
        let client = label().to_string();
        let agents = agents_label().to_string();
        let asking = |activity: Asked| NativeService {
            activity: Some(activity),
            ..recording(ServiceLevel::System, |_| true)
        };
        let _ = asking(|label| {
            Ok(if *label == agents_label() {
                Activity::Stopped
            } else {
                Activity::Running
            })
        })
        .stop();
        assert_eq!(Recording::asked(), vec![format!("stop {client}")]);
        let _ = asking(|_| Ok(Activity::Stopping)).stop();
        assert_eq!(Recording::asked(), Vec::<String>::new());
        static STARTED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let _ = asking(|_| {
            Ok(
                if STARTED.fetch_add(1, std::sync::atomic::Ordering::SeqCst) < 2 {
                    Activity::Starting
                } else {
                    Activity::Running
                },
            )
        })
        .stop();
        assert_eq!(
            Recording::asked(),
            vec![format!("stop {client}"), format!("stop {agents}")],
            "stopped once started"
        );
    }

    /// What a stop for a change stopped is started again in the order `start` starts it — the
    /// second service first where nothing pulls it in — and where only the second service ran,
    /// that one alone, while it is registered still; what did not run stays stopped
    /// (CLT-service-accounts-sysusers-network §17).
    /// Verifies: CLT-service-accounts-sysusers-network
    #[test]
    fn a_resume_starts_what_ran_in_the_order_start_starts_it() {
        let both = Halted {
            client: true,
            agents: true,
        };
        assert_eq!(resumed(both, true, false), [agents_label(), label()]);
        assert_eq!(resumed(both, true, true), [label()]);
        assert_eq!(
            resumed(both, false, false),
            [label()],
            "the second one dropped"
        );
        let agents_alone = Halted {
            client: false,
            agents: true,
        };
        assert_eq!(resumed(agents_alone, true, false), [agents_label()]);
        assert!(resumed(agents_alone, false, false).is_empty(), "dropped");
        assert!(resumed(Halted::default(), true, false).is_empty());
    }

    /// An install changes an account where the registration names a process account and the install
    /// names another or none, or where the Client's registration names another account than the
    /// install, root standing in where it names none; a first registration and a process account
    /// added where none was change nothing (CLT-service-accounts-sysusers-network §26).
    /// Verifies: CLT-service-accounts-sysusers-network
    #[test]
    fn an_account_change_is_a_former_account_named_no_more() {
        let named = |account: Option<&str>| Registration {
            file: PathBuf::from("/etc/systemd/system/unit.service"),
            account: account.map(str::to_string),
        };
        let fleet = named(Some("opamp-fleet"));
        let root = named(None);
        let agents = named(Some("opamp-fleet-agents"));
        let other = named(Some("other-agents"));
        // A first registration.
        assert!(!account_changes(
            None,
            Some("opamp-fleet"),
            None,
            Some("opamp-fleet-agents")
        ));
        // An upgrade that keeps both.
        assert!(!account_changes(
            Some(&fleet),
            Some("opamp-fleet"),
            Some(&agents),
            Some("opamp-fleet-agents")
        ));
        // A process account added where none was.
        assert!(!account_changes(
            Some(&fleet),
            Some("opamp-fleet"),
            None,
            Some("opamp-fleet-agents")
        ));
        // Root, named or left unnamed, is root.
        assert!(!account_changes(Some(&root), Some("root"), None, None));
        assert!(!account_changes(Some(&root), None, None, None));
        // The process account dropped, or another named.
        assert!(account_changes(
            Some(&fleet),
            Some("opamp-fleet"),
            Some(&agents),
            None
        ));
        assert!(account_changes(
            Some(&fleet),
            Some("opamp-fleet"),
            Some(&other),
            Some("opamp-fleet-agents")
        ));
        // Another account for the Client.
        assert!(account_changes(
            Some(&root),
            Some("opamp-fleet"),
            None,
            None
        ));
        assert!(account_changes(Some(&fleet), None, None, None));
    }

    /// What ran, for a stop for a change, is what systemd reports active or activating, and what
    /// launchd holds with a process (CLT-service-accounts-sysusers-network §26); a job registered
    /// `Disabled` is loaded
    /// by `service-manager`'s start, any other one a stop removed by the Client's.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[test]
    fn what_ran_is_what_the_manager_reports_running() {
        assert_eq!(systemd_activity("active"), Activity::Running);
        assert_eq!(systemd_activity("reloading"), Activity::Running);
        assert_eq!(systemd_activity("activating"), Activity::Starting);
        assert_eq!(systemd_activity("deactivating"), Activity::Stopping);
        for stopped in ["inactive", "failed", "unknown", ""] {
            assert_eq!(systemd_activity(stopped), Activity::Stopped, "{stopped}");
        }
        let print = "system/opamp-fleet = {\n\tactive count = 1\n\tpath = /Library/LaunchDaemons/opamp-fleet.plist\n\tstate = running\n\n\tpid = 4242\n\tendpoints = {\n\t\tpid = 7\n\t}\n}\n";
        assert_eq!(launchd_pid(print), Some(4242));
        assert_eq!(launchd_pid(&print.replace("\tpid = 4242\n", "")), None);
        assert!(plist_disabled(
            "<dict>\n\t<key>Disabled</key>\n\t<true/>\n</dict>"
        ));
        assert!(!plist_disabled(
            "<dict>\n\t<key>Disabled</key>\n\t<false/>\n</dict>"
        ));
        assert!(!plist_disabled(
            "<dict>\n\t<key>RunAtLoad</key>\n\t<true/>\n</dict>"
        ));
    }

    /// The second service's process is the one systemd names its unit's `MainPID`, and the one
    /// launchd prints as the job's own `pid` rather than an endpoint's; `0`, or no such line, is
    /// none (CLT-service-accounts-sysusers-network §19).
    /// Verifies: CLT-service-accounts-sysusers-network
    #[test]
    fn the_second_services_process_is_the_one_the_manager_names() {
        assert_eq!(systemd_main_pid("4242\n"), Some(4242));
        for none in ["0\n", "", "[not set]\n"] {
            assert_eq!(systemd_main_pid(none), None, "{none:?}");
        }
        let print = "system/opamp-fleet-agents = {\n\tstate = running\n\tendpoints = {\n\t\tpid = 7\n\t}\n\tpid = 4242\n}\n";
        assert_eq!(launchd_pid(print), Some(4242));
        assert_eq!(launchd_pid(&print.replace("\tpid = 4242\n", "")), None);
    }

    /// A stop for a change that cannot stop the second service starts the Client again where it
    /// stopped it, and fails: it leaves both as it found them, and the install changes nothing
    /// (CLT-service-accounts-sysusers-network §16 and §17).
    /// Verifies: CLT-service-accounts-sysusers-network
    #[test]
    fn a_halt_that_fails_changes_nothing() {
        let mut started = Vec::new();
        let failed = halt_with(
            &mut |label| {
                if *label == agents_label() {
                    Err("did not stop in time".to_string())
                } else {
                    Ok(true)
                }
            },
            &mut |label| {
                started.push(label.clone());
                Ok(())
            },
        );
        assert_eq!(
            failed,
            Err(HaltError {
                error: "did not stop in time".to_string(),
                stopped: Halted {
                    client: true,
                    agents: false
                }
            }),
            "with what it stopped"
        );
        assert_eq!(started, [label()], "the Client runs again");

        let mut started = Vec::new();
        let failed = halt_with(
            &mut |label| {
                if *label == agents_label() {
                    Err("did not stop in time".to_string())
                } else {
                    Ok(false)
                }
            },
            &mut |label| {
                started.push(label.clone());
                Ok(())
            },
        );
        assert!(failed.is_err());
        assert!(
            started.is_empty(),
            "a Client that did not run is not started"
        );

        let halted = halt_with(&mut |label| Ok(*label == agents_label()), &mut |_| {
            panic!("nothing is started")
        });
        assert_eq!(
            halted,
            Ok(Halted {
                client: false,
                agents: true
            })
        );
    }

    /// A deregistration of the Client that fails still removes the second service, and both
    /// errors are reported: no second service stays registered behind a Client that could not be
    /// (CLT-service-accounts-sysusers-network §16 and §17).
    /// Verifies: CLT-service-accounts-sysusers-network
    #[test]
    fn an_uninstall_removes_the_second_service_when_the_clients_fails() {
        struct Refusing;
        impl ServiceManager for Refusing {
            fn available(&self) -> std::io::Result<bool> {
                Ok(true)
            }
            fn install(&self, _ctx: ServiceInstallCtx) -> std::io::Result<()> {
                Ok(())
            }
            fn uninstall(&self, _ctx: ServiceUninstallCtx) -> std::io::Result<()> {
                Err(std::io::Error::other("marked for deletion"))
            }
            fn start(&self, _ctx: ServiceStartCtx) -> std::io::Result<()> {
                Ok(())
            }
            fn stop(&self, _ctx: service_manager::ServiceStopCtx) -> std::io::Result<()> {
                Ok(())
            }
            fn level(&self) -> SmLevel {
                SmLevel::System
            }
            fn set_level(&mut self, _level: SmLevel) -> std::io::Result<()> {
                Ok(())
            }
            fn status(&self, _ctx: ServiceStatusCtx) -> std::io::Result<ServiceStatus> {
                Ok(ServiceStatus::Running)
            }
        }
        let mut removed = 0;
        let both = uninstall_with(Ok(&Refusing), &mut || {
            removed += 1;
            Err("the second service did not stop".to_string())
        });
        assert_eq!(removed, 1, "the second service removed all the same");
        let both = both.expect_err("both failed");
        assert!(
            both.contains("marked for deletion") && both.contains("did not stop"),
            "{both}"
        );

        let mut removed = 0;
        let client = uninstall_with(Ok(&Refusing), &mut || {
            removed += 1;
            Ok(())
        });
        assert_eq!(removed, 1);
        assert!(client.is_err_and(|e| e.contains("marked for deletion")));

        let unreachable = "no service manager".to_string();
        let mut removed = 0;
        let _ = uninstall_with(Err(&unreachable), &mut || {
            removed += 1;
            Ok(())
        });
        assert_eq!(removed, 1, "and where the manager cannot be reached");
    }

    /// A stop for a deregistration tries both services whatever became of the other, and starts
    /// neither again: they are going (CLT-service-accounts-sysusers-network §16 and §17).
    /// Verifies: CLT-service-accounts-sysusers-network
    #[test]
    fn a_halt_for_removal_tries_both_and_restarts_none() {
        let mut tried = Vec::new();
        let failed = halt_for_removal_with(&mut |which| {
            tried.push(which.clone());
            if *which == label() {
                Err("the Client did not stop in time".to_string())
            } else {
                Ok(true)
            }
        });
        assert_eq!(tried, [label(), agents_label()], "both tried");
        assert_eq!(failed, Err("the Client did not stop in time".to_string()));
        assert_eq!(halt_for_removal_with(&mut |_| Ok(true)), Ok(()));
    }

    /// A resume passes over only a service that runs; it starts one that is stopped, and waits on
    /// one still starting or stopping until it has settled — starting it once it has stopped — or,
    /// where it does not settle in time, fails, so that what is to run again stays recorded
    /// (CLT-service-accounts-sysusers-network §16 and §17).
    /// Verifies: CLT-service-accounts-sysusers-network
    #[test]
    fn a_resume_passes_over_only_what_runs_and_waits_on_what_is_pending() {
        let both = [agents_label(), label()];
        let mut started = Vec::new();
        let mut asked = 0;
        resume_with(
            &both,
            &mut |label| {
                asked += 1;
                Ok(if *label == agents_label() {
                    Activity::Running
                } else if asked < 4 {
                    Activity::Stopping
                } else {
                    Activity::Stopped
                })
            },
            &mut |label| {
                started.push(label.clone());
                Ok(())
            },
            std::time::Duration::from_secs(5),
        )
        .expect("resumed");
        assert_eq!(started, [label()], "the running one passed over");
        assert!(asked >= 4, "the stopping one asked until it settled");

        let mut started = Vec::new();
        let pending = resume_with(
            &both,
            &mut |_| Ok(Activity::Starting),
            &mut |label| {
                started.push(label.clone());
                Ok(())
            },
            std::time::Duration::ZERO,
        );
        assert!(
            pending.is_err_and(|e| e.contains("still starting")),
            "one that does not settle fails"
        );
        assert!(started.is_empty());

        let mut started = Vec::new();
        resume_with(
            &both,
            &mut |_| Ok(Activity::Stopped),
            &mut |label| {
                started.push(label.clone());
                Ok(())
            },
            std::time::Duration::ZERO,
        )
        .expect("resumed");
        assert_eq!(started, both, "both stopped, both started, in order");
    }

    /// `start` starts the Client alone where its unit wants the second service, and the second
    /// service first where nothing does — launchd — and `stop` stops the Client and then the
    /// second service where one is registered — the second even when the Client's stop failed,
    /// which `stop` still reports (CLT-service-accounts-sysusers-network §17).
    /// Verifies: CLT-service-accounts-sysusers-network
    #[test]
    fn start_starts_the_client_and_stop_stops_both() {
        let client = label().to_string();
        let agents = agents_label().to_string();
        assert_eq!(started(true, true), vec![label()], "systemd's Wants=");
        assert_eq!(
            started(true, false),
            vec![agents_label(), label()],
            "launchd"
        );
        assert_eq!(started(false, false), vec![label()]);
        let with_agents = recording(ServiceLevel::System, |_| true);
        with_agents.start().expect("start");
        let mut start = vec![format!("start {client}")];
        if !PULLED_IN {
            start.insert(0, format!("start {agents}"));
        }
        assert_eq!(Recording::asked(), start);
        let refused = with_agents.stop().expect_err("the Client's stop failed");
        assert!(refused.contains("cannot stop the service"), "{refused}");
        assert_eq!(
            Recording::asked(),
            vec![format!("stop {client}"), format!("stop {agents}")]
        );

        let alone = recording(ServiceLevel::System, |_| false);
        alone.start().expect("start");
        let _ = alone.stop();
        assert_eq!(
            Recording::asked(),
            vec![format!("start {client}"), format!("stop {client}")]
        );
    }

    /// No root is the socket's directory or lies in it: named as it is, by a path through a link,
    /// or beneath it. A root beside it, or one it lies in, is the operator's choice.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[cfg(unix)]
    #[test]
    fn no_root_is_the_sockets_directory() {
        let dir = tempfile::tempdir().expect("tempdir");
        let socket_dir = dir.path().join("opamp-fleet-agents");
        let socket = socket_dir.join("agents.sock");
        let beside = dir.path().join("opamp-fleet");
        let inside = socket_dir.join("data");
        for root in [
            &socket_dir,
            &inside,
            &dir.path().join("opamp-fleet-agents/"),
        ] {
            let refused =
                check_roots_apart(&[&beside, root], &socket).expect_err("not yet there, by name");
            assert!(refused.contains("the second service's socket"), "{refused}");
        }
        check_roots_apart(&[&beside, dir.path()], &socket).expect("beside it, or above it");

        std::fs::create_dir(&socket_dir).expect("mkdir");
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&socket_dir, &link).expect("a link");
        check_roots_apart(&[&link], &socket).expect_err("the same directory by another path");
        check_roots_apart(&[&link.join("data")], &socket).expect_err("in it by another path");
        check_roots_apart(&[&beside], &socket).expect("beside it");
        #[cfg(target_os = "macos")]
        check_roots_apart(&[&dir.path().join("OPAMP-fleet-agents")], &socket)
            .expect_err("another case of its letters");
    }

    /// The registered state directory is the absolute path after `--state-dir`; a registration
    /// naming none, or a relative one, offers none.
    /// Verifies: CLT-installed-service-and-layout
    #[test]
    fn only_an_absolute_state_dir_after_the_flag_is_registered() {
        let absolute = std::env::temp_dir().join("state");
        let words = |rest: &[&str]| -> Vec<String> {
            ["supervisor", "run"]
                .iter()
                .chain(rest)
                .map(ToString::to_string)
                .collect()
        };
        assert_eq!(
            state_dir_of(words(&["--state-dir", absolute.to_str().expect("utf-8")])),
            Some(absolute.clone())
        );
        assert_eq!(state_dir_of(words(&["--service"])), None);
        assert_eq!(state_dir_of(words(&["--state-dir"])), None);
        assert_eq!(state_dir_of(words(&["--state-dir", "state"])), None);
    }

    /// Linux at system scope is the *only* split (CLT-installed-service-and-layout §12). Windows
    /// keeps one root however it was installed, because a layout the daemon rewrites cannot live in
    /// the tree the installer owns — see CLT-installed-service-and-layout §12 and the `--run-as`
    /// hand-over.
    /// Verifies: CLT-installed-service-and-layout
    #[cfg(any(target_os = "macos", windows))]
    #[test]
    fn no_other_platform_splits() {
        for level in [ServiceLevel::System, ServiceLevel::User] {
            assert_eq!(
                default_layout_root(level).expect("layout root"),
                default_root(level).expect("data root"),
            );
        }
    }

    /// A service manager that notes its stops and deregistrations in order, and whether each of
    /// `roots` exists when it deregisters the Client. A service runs until it is stopped. With
    /// `refuse_stop` the Client does not stop; with `lingers` its process outlives the stop.
    struct Deregistering {
        roots: Vec<PathBuf>,
        seen: std::cell::RefCell<Option<Vec<bool>>>,
        calls: std::cell::RefCell<Vec<String>>,
        refuse_stop: bool,
        lingers: bool,
    }

    impl Deregistering {
        fn of(roots: &[&Path]) -> Self {
            Deregistering {
                roots: roots.iter().map(|root| root.to_path_buf()).collect(),
                seen: std::cell::RefCell::new(None),
                calls: std::cell::RefCell::new(Vec::new()),
                refuse_stop: false,
                lingers: false,
            }
        }

        /// `service uninstall` with `args` over this manager, as `main` runs it, on a host with no
        /// home directory among the roots and no registration.
        fn uninstall(
            &self,
            args: &crate::cli::UninstallArgs,
            config: Option<&Path>,
        ) -> Result<Option<Purged>, String> {
            self.uninstall_on(args, config, &Host::default())
        }

        /// `service uninstall` with `args` over this manager, guarded against `host`.
        fn uninstall_on(
            &self,
            args: &crate::cli::UninstallArgs,
            config: Option<&Path>,
            host: &Host,
        ) -> Result<Option<Purged>, String> {
            let purge = plan_purge_on(args, config, None, host)?;
            deregister_then_purge(
                &mut || {
                    halt_for_removal_with(&mut |label| {
                        stop_through(self, label, std::time::Duration::from_millis(300))
                    })
                },
                &mut || {
                    uninstall_with(Ok(self), &mut || {
                        ServiceManager::uninstall(
                            self,
                            ServiceUninstallCtx {
                                label: agents_label(),
                            },
                        )
                        .map_err(|e| e.to_string())
                    })
                },
                purge.as_ref(),
            )
        }

        fn calls(&self) -> Vec<String> {
            self.calls.borrow().clone()
        }
    }

    impl ServiceManager for Deregistering {
        fn available(&self) -> std::io::Result<bool> {
            Ok(true)
        }
        fn install(&self, _ctx: ServiceInstallCtx) -> std::io::Result<()> {
            Ok(())
        }
        fn uninstall(&self, ctx: ServiceUninstallCtx) -> std::io::Result<()> {
            if ctx.label == label() {
                *self.seen.borrow_mut() =
                    Some(self.roots.iter().map(|root| root.exists()).collect());
            }
            self.calls
                .borrow_mut()
                .push(format!("uninstall {}", ctx.label));
            Ok(())
        }
        fn start(&self, _ctx: ServiceStartCtx) -> std::io::Result<()> {
            Ok(())
        }
        fn stop(&self, ctx: service_manager::ServiceStopCtx) -> std::io::Result<()> {
            self.calls.borrow_mut().push(format!("stop {}", ctx.label));
            if self.refuse_stop && ctx.label == label() {
                return Err(std::io::Error::other("the stop timed out"));
            }
            Ok(())
        }
        fn level(&self) -> SmLevel {
            SmLevel::User
        }
        fn set_level(&mut self, _level: SmLevel) -> std::io::Result<()> {
            Ok(())
        }
        fn status(&self, ctx: ServiceStatusCtx) -> std::io::Result<ServiceStatus> {
            let stopped = self.calls().contains(&format!("stop {}", ctx.label))
                && !(ctx.label == label() && (self.refuse_stop || self.lingers));
            Ok(if stopped {
                ServiceStatus::Stopped(None)
            } else {
                ServiceStatus::Running
            })
        }
    }

    /// A layout root and a data root in `dir` as an install lays them out: a staged version and
    /// `current`, the configuration, a log and a Supervisor's directory in the state directory.
    fn installed(dir: &Path) -> (PathBuf, PathBuf) {
        let layout_root = dir.join("opt");
        let data_root = dir.join("var");
        let version = layout_root
            .join("versions")
            .join("supervisor-1.0.0-aaaaaaa");
        std::fs::create_dir_all(&version).expect("version");
        std::fs::write(version.join(layout::BINARY_FILENAME), b"binary").expect("binary");
        layout::Layout::new(&layout_root)
            .set_current(&version)
            .expect("current");
        let state = data_root.join(layout::STATE_DIR_NAME);
        std::fs::create_dir_all(state.join("logs")).expect("logs");
        std::fs::create_dir_all(state.join("supervisors").join("otel")).expect("supervisors");
        std::fs::write(state.join("logs").join("supervisor.log"), b"log").expect("log");
        std::fs::write(data_root.join("supervisor.toml"), b"").expect("config");
        (layout_root, data_root)
    }

    /// `service uninstall` at user scope with these roots, purging or not.
    fn uninstall_args(
        purge: bool,
        layout_root: &Path,
        data_root: &Path,
    ) -> crate::cli::UninstallArgs {
        crate::cli::UninstallArgs {
            scope: crate::cli::ScopeArgs { user: true },
            purge,
            root: Some(layout_root.to_path_buf()),
            data_root: Some(data_root.to_path_buf()),
        }
    }

    /// A directory link at `link` to `target`: a symbolic link on Unix, a junction on Windows.
    fn link_dir(target: &Path, link: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, link).expect("symlink");
        #[cfg(windows)]
        {
            let status = std::process::Command::new("cmd")
                .args(["/c", "mklink", "/J"])
                .arg(link)
                .arg(target)
                .status()
                .expect("run mklink");
            assert!(status.success(), "mklink /J failed");
        }
    }

    /// Without `--purge` an uninstall deregisters and removes nothing: the layout, the
    /// configuration, the state and the log stay for a reinstall
    /// (CLT-install-uninstall-scripts §23).
    /// Verifies: CLT-install-uninstall-scripts
    #[test]
    fn an_uninstall_without_purge_deletes_nothing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (layout_root, data_root) = installed(dir.path());
        let manager = Deregistering::of(&[&layout_root, &data_root]);
        let purged = manager
            .uninstall(&uninstall_args(false, &layout_root, &data_root), None)
            .expect("uninstalled");
        assert_eq!(purged, None);
        assert_eq!(
            *manager.seen.borrow(),
            Some(vec![true, true]),
            "deregistered"
        );
        for kept in [
            layout_root
                .join("versions/supervisor-1.0.0-aaaaaaa")
                .join(layout::BINARY_FILENAME),
            layout_root.join("current"),
            data_root.join("supervisor.toml"),
            data_root.join("state/logs/supervisor.log"),
            data_root.join("state/supervisors/otel"),
        ] {
            assert!(
                std::fs::symlink_metadata(&kept).is_ok(),
                "{} kept",
                kept.display()
            );
        }
    }

    /// `--purge` asks nothing, on a terminal or without one: neither the program's entry, where
    /// `service uninstall` runs, nor the service managers it stops and deregisters through, nor
    /// the layout whose roots it removes, read standard input, look for a terminal on it, or prompt
    /// through the prompt library of `config init` (CLT-install-uninstall-scripts §27).
    /// Verifies: CLT-install-uninstall-scripts
    #[test]
    fn a_purge_asks_nothing() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        for file in [
            "main.rs",
            "service/manager/mod.rs",
            "service/manager/systemd.rs",
            "service/manager/launchd.rs",
            "service/manager/scm.rs",
            "service/mod.rs",
            "service/layout.rs",
            "service/windows.rs",
        ] {
            let text = std::fs::read_to_string(src.join(file)).expect(file);
            // Spelled in two halves, so this test's own text is no match.
            for asks in [
                concat!("std", "in()"),
                concat!("read", "_line("),
                concat!("is_terminal(&std::io::", "stdin"),
                concat!("dial", "oguer"),
                concat!(".inter", "act("),
                concat!(".inter", "act_text("),
                concat!(".inter", "act_opt("),
            ] {
                assert!(!text.contains(asks), "{file} holds {asks}");
            }
        }
    }

    /// `--purge` removes the layout root and the data root, with everything in them, once the
    /// service is deregistered, and not before
    /// (CLT-install-uninstall-scripts §24).
    /// Verifies: CLT-install-uninstall-scripts
    #[test]
    fn a_purge_removes_both_roots_after_deregistering() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (layout_root, data_root) = installed(dir.path());
        let manager = Deregistering::of(&[&layout_root, &data_root]);
        let purged = manager
            .uninstall(&uninstall_args(true, &layout_root, &data_root), None)
            .expect("uninstalled")
            .expect("purged");
        assert_eq!(purged, Purged::default(), "nothing left, nothing failed");
        assert_eq!(
            *manager.seen.borrow(),
            Some(vec![true, true]),
            "both roots stood while the service was deregistered"
        );
        assert!(
            !layout_root.exists() && !data_root.exists(),
            "both roots gone"
        );
        assert!(dir.path().exists(), "the directory holding them stays");

        // A deregistration that fails removes nothing.
        let (layout_root, data_root) = installed(dir.path());
        let purge = plan_purge_on(
            &uninstall_args(true, &layout_root, &data_root),
            None,
            None,
            &Host::default(),
        )
        .expect("plan");
        let refused = deregister_then_purge(
            &mut || Ok(()),
            &mut || Err("refused".to_string()),
            purge.as_ref(),
        );
        assert!(refused.is_err_and(|e| e.contains("refused") && e.contains("nothing was purged")));
        assert!(
            layout_root.exists() && data_root.exists(),
            "both roots kept"
        );
    }

    /// A configuration outside the roots stays where it is, and the output names it
    /// (CLT-install-uninstall-scripts §25).
    /// Verifies: CLT-install-uninstall-scripts
    #[test]
    fn a_purge_leaves_a_configuration_outside_the_roots_and_names_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (layout_root, data_root) = installed(dir.path());
        let etc = dir.path().join("etc");
        std::fs::create_dir_all(&etc).expect("etc");
        let config = etc.join("supervisor.toml");
        std::fs::write(&config, b"").expect("config");
        let manager = Deregistering::of(&[&layout_root, &data_root]);
        let purged = manager
            .uninstall(
                &uninstall_args(true, &layout_root, &data_root),
                Some(&config),
            )
            .expect("uninstalled")
            .expect("purged");
        assert!(config.exists(), "the configuration outside the roots stays");
        assert_eq!(purged.left, vec![config.clone()]);
        assert!(purged.failed.is_empty(), "{:?}", purged.failed);
        let output = purged.describe_left().join("\n");
        assert!(output.contains(&config.display().to_string()), "{output}");
        assert!(
            !layout_root.exists() && !data_root.exists(),
            "both roots gone"
        );
    }

    /// A link inside a root that points out of it is removed as a link, and what it points to
    /// stays (CLT-install-uninstall-scripts §25).
    /// On Windows the link is a junction.
    /// Verifies: CLT-install-uninstall-scripts
    #[test]
    fn a_purge_does_not_follow_a_link_out_of_a_root() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (layout_root, data_root) = installed(dir.path());
        let outside = dir.path().join("outside");
        std::fs::create_dir_all(&outside).expect("outside");
        std::fs::write(outside.join("keep"), b"not the install's").expect("keep");
        link_dir(&outside, &data_root.join("state").join("link"));
        link_dir(&outside, &layout_root.join("link"));
        let manager = Deregistering::of(&[&layout_root, &data_root]);
        let purged = manager
            .uninstall(&uninstall_args(true, &layout_root, &data_root), None)
            .expect("uninstalled")
            .expect("purged");
        assert!(purged.failed.is_empty(), "{:?}", purged.failed);
        assert_eq!(
            std::fs::read(outside.join("keep")).expect("the link's target stays"),
            b"not the install's"
        );
        assert!(
            !layout_root.exists() && !data_root.exists(),
            "both roots gone"
        );
    }

    /// A path the purge cannot remove is named, everything else is removed all the same, and the
    /// command fails (CLT-install-uninstall-scripts §26).
    /// On Unix a directory without write permission keeps its entry; on Windows a file held open
    /// without delete sharing stays. Root may delete regardless, so the check needs another
    /// account.
    /// Verifies: CLT-install-uninstall-scripts
    #[test]
    fn a_path_the_purge_cannot_remove_is_named_and_fails_the_command() {
        #[cfg(unix)]
        // SAFETY: `geteuid` has no preconditions.
        if unsafe { libc::geteuid() } == 0 {
            eprintln!("skipped: root removes from a directory without write permission");
            return;
        }
        let dir = tempfile::tempdir().expect("tempdir");
        let (layout_root, data_root) = installed(dir.path());
        let locked = data_root.join("state").join("locked");
        std::fs::create_dir_all(&locked).expect("locked");
        let stuck = locked.join("stuck");
        std::fs::write(&stuck, b"stays").expect("stuck");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o500))
                .expect("chmod");
        }
        #[cfg(windows)]
        let held = {
            use std::os::windows::fs::OpenOptionsExt as _;
            const FILE_SHARE_READ: u32 = 0x1;
            std::fs::OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ)
                .open(&stuck)
                .expect("hold")
        };
        let manager = Deregistering::of(&[&layout_root, &data_root]);
        let purged = manager
            .uninstall(&uninstall_args(true, &layout_root, &data_root), None)
            .expect("uninstalled")
            .expect("purged");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o700))
                .expect("chmod");
        }
        #[cfg(windows)]
        drop(held);
        assert_eq!(purged.failed.len(), 1, "{:?}", purged.failed);
        assert!(
            purged.failed[0].contains(&stuck.display().to_string()),
            "{:?}",
            purged.failed
        );
        let failed = purged.result().expect_err("the command fails");
        assert!(failed.contains(&stuck.display().to_string()), "{failed}");
        assert!(stuck.exists());
        assert!(!layout_root.exists(), "the rest is removed all the same");
        assert!(!data_root.join("supervisor.toml").exists());
        assert!(!data_root.join("state").join("logs").exists());
    }

    /// The calls a purge makes: both stops, then both deregistrations.
    fn stopped_then_deregistered() -> Vec<String> {
        vec![
            format!("stop {}", label()),
            format!("stop {}", agents_label()),
            format!("uninstall {}", label()),
            format!("uninstall {}", agents_label()),
        ]
    }

    /// `--purge` stops the Client and the second service before it deregisters either, and both
    /// roots stand until then (CLT-install-uninstall-scripts §24).
    /// Verifies: CLT-install-uninstall-scripts
    #[test]
    fn a_purge_stops_both_services_before_it_deregisters() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (layout_root, data_root) = installed(dir.path());
        let manager = Deregistering::of(&[&layout_root, &data_root]);
        manager
            .uninstall(&uninstall_args(true, &layout_root, &data_root), None)
            .expect("uninstalled")
            .expect("purged");
        assert_eq!(manager.calls(), stopped_then_deregistered());
        assert_eq!(*manager.seen.borrow(), Some(vec![true, true]));
        assert!(!layout_root.exists() && !data_root.exists());

        // Without `--purge` the uninstall stops nothing itself.
        let (layout_root, data_root) = installed(dir.path());
        let manager = Deregistering::of(&[&layout_root, &data_root]);
        manager
            .uninstall(&uninstall_args(false, &layout_root, &data_root), None)
            .expect("uninstalled");
        assert_eq!(manager.calls(), stopped_then_deregistered()[2..].to_vec());
    }

    /// A stop that fails deregisters nothing and removes nothing, and names the service
    /// (CLT-install-uninstall-scripts §24).
    /// Verifies: CLT-install-uninstall-scripts
    #[test]
    fn a_purge_whose_stop_fails_deregisters_and_removes_nothing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (layout_root, data_root) = installed(dir.path());
        let manager = Deregistering {
            refuse_stop: true,
            ..Deregistering::of(&[&layout_root, &data_root])
        };
        let failed = manager
            .uninstall(&uninstall_args(true, &layout_root, &data_root), None)
            .expect_err("the stop failed");
        assert!(
            failed.contains(&format!("cannot stop {}", label())),
            "{failed}"
        );
        assert!(failed.contains("nothing was deregistered"), "{failed}");
        assert_eq!(
            manager.calls(),
            stopped_then_deregistered()[..2].to_vec(),
            "both stops tried, nothing deregistered"
        );
        assert!(layout_root.join("current").exists() && data_root.join("supervisor.toml").exists());
    }

    /// A Client whose process outlives its stop, as one `launchctl stop` signalled and did not
    /// wait for, fails the purge after the wait: nothing is deregistered and nothing removed
    /// (CLT-install-uninstall-scripts §24).
    /// Verifies: CLT-install-uninstall-scripts
    #[test]
    fn a_purge_waits_for_the_stopped_client_and_fails_where_it_still_runs() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (layout_root, data_root) = installed(dir.path());
        let manager = Deregistering {
            lingers: true,
            ..Deregistering::of(&[&layout_root, &data_root])
        };
        let failed = manager
            .uninstall(&uninstall_args(true, &layout_root, &data_root), None)
            .expect_err("the Client still runs");
        assert!(
            failed.contains(&format!("{} still runs", label())),
            "{failed}"
        );
        assert!(failed.contains("nothing was deregistered"), "{failed}");
        assert_eq!(
            manager.calls(),
            stopped_then_deregistered()[..2].to_vec(),
            "both stops tried, nothing deregistered"
        );
        assert!(layout_root.join("current").exists() && data_root.join("supervisor.toml").exists());
    }

    /// `service uninstall --purge` with `root` as the only root.
    fn purge_of(root: &Path) -> crate::cli::UninstallArgs {
        crate::cli::UninstallArgs {
            scope: crate::cli::ScopeArgs { user: true },
            purge: true,
            root: Some(root.to_path_buf()),
            data_root: None,
        }
    }

    /// The root of the filesystem the temporary directory lies on: `/`, or a drive's root.
    fn filesystem_root() -> PathBuf {
        let temp = std::path::absolute(std::env::temp_dir()).expect("temp");
        temp.ancestors().last().expect("a root").to_path_buf()
    }

    /// A filesystem root, a drive root or a share's root is refused before anything is planned
    /// (CLT-install-uninstall-scripts §28). Only the plan runs here, never a removal.
    /// Verifies: CLT-install-uninstall-scripts
    #[test]
    fn a_purge_refuses_a_filesystem_root() {
        let root = filesystem_root();
        let refused = plan_purge(&purge_of(&root), None, None).expect_err("refused");
        assert!(refused.contains("is a filesystem root"), "{refused}");
        assert!(refused.contains(&root.display().to_string()), "{refused}");
        assert!(refused.contains("nothing was stopped"), "{refused}");

        assert!(layout::is_filesystem_root(&root));
        assert!(!layout::is_filesystem_root(&root.join("opt")));
        #[cfg(windows)]
        for windows_root in [
            r"C:\",
            r"\\server\share\",
            r"\\?\C:\",
            r"\\?\UNC\server\share\",
        ] {
            assert!(
                layout::is_filesystem_root(Path::new(windows_root)),
                "{windows_root}"
            );
        }
        #[cfg(windows)]
        assert!(!layout::is_filesystem_root(Path::new(
            r"\\server\share\dir"
        )));
    }

    /// A root that is a link to a filesystem root counts as that root
    /// (CLT-install-uninstall-scripts §28). On Windows the link is a junction to a drive root.
    /// Verifies: CLT-install-uninstall-scripts
    #[test]
    fn a_purge_refuses_a_root_that_links_to_a_filesystem_root() {
        let dir = tempfile::tempdir().expect("tempdir");
        let link = dir.path().join("root");
        link_dir(&filesystem_root(), &link);
        let refused = plan_purge(&purge_of(&link), None, None).expect_err("refused");
        assert!(refused.contains("is a filesystem root"), "{refused}");
        assert!(refused.contains(&link.display().to_string()), "{refused}");
    }

    /// The home directory of the account that runs the command is refused, though it holds what
    /// an install holds (CLT-install-uninstall-scripts §28).
    /// Verifies: CLT-install-uninstall-scripts
    #[test]
    fn a_purge_refuses_the_home_directory() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (layout_root, data_root) = installed(dir.path());
        let manager = Deregistering::of(&[&layout_root, &data_root]);
        let home = Host {
            home: Some(data_root.clone()),
            program: None,
        };
        let refused = manager
            .uninstall_on(&uninstall_args(true, &layout_root, &data_root), None, &home)
            .expect_err("refused");
        assert!(refused.contains("home directory"), "{refused}");
        assert!(
            refused.contains(&data_root.display().to_string()),
            "{refused}"
        );
        assert!(data_root.join("supervisor.toml").exists());

        // Through a link to it too.
        let link = dir.path().join("home-link");
        link_dir(&data_root, &link);
        let home = Host {
            home: Some(link),
            program: None,
        };
        assert!(guard_roots(&layout_root, &data_root, &home).is_err_and(|e| e.contains("home")));
    }

    /// A layout root that holds neither `current` nor `versions/` is refused, and one that does
    /// not exist passes (CLT-install-uninstall-scripts §28).
    /// Verifies: CLT-install-uninstall-scripts
    #[test]
    fn a_purge_refuses_a_layout_root_without_current_or_versions() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (_, data_root) = installed(dir.path());
        let other = dir.path().join("other");
        std::fs::create_dir_all(&other).expect("other");
        std::fs::write(other.join("keep"), b"not the install's").expect("keep");
        let refused =
            guard_roots(&other, &data_root, &Host::default()).expect_err("no layout root");
        assert!(
            refused.contains("neither `current` nor `versions/`"),
            "{refused}"
        );
        assert!(refused.contains(&other.display().to_string()), "{refused}");
        std::fs::create_dir(other.join("versions")).expect("versions");
        assert_eq!(guard_roots(&other, &data_root, &Host::default()), Ok(()));
        assert_eq!(
            guard_roots(&dir.path().join("missing"), &data_root, &Host::default()),
            Ok(()),
            "a root that does not exist has nothing to remove"
        );
    }

    /// A data root that holds neither `supervisor.toml` nor `state/` is refused, and one that does
    /// not exist passes (CLT-install-uninstall-scripts §28).
    /// Verifies: CLT-install-uninstall-scripts
    #[test]
    fn a_purge_refuses_a_data_root_without_a_configuration_or_state() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (layout_root, _) = installed(dir.path());
        let other = dir.path().join("other");
        std::fs::create_dir_all(&other).expect("other");
        let refused =
            guard_roots(&layout_root, &other, &Host::default()).expect_err("no data root");
        assert!(
            refused.contains("neither `supervisor.toml` nor `state/`"),
            "{refused}"
        );
        assert!(refused.contains(&other.display().to_string()), "{refused}");
        std::fs::create_dir(other.join("state")).expect("state");
        assert_eq!(guard_roots(&layout_root, &other, &Host::default()), Ok(()));
        assert_eq!(
            guard_roots(&layout_root, &dir.path().join("missing"), &Host::default()),
            Ok(())
        );
    }

    /// A registration whose program is not `current/supervisor` beneath the layout root refuses
    /// the purge; one that names it, through a link to the root as well, lets it pass
    /// (CLT-install-uninstall-scripts §28).
    /// Verifies: CLT-install-uninstall-scripts
    #[test]
    fn a_purge_refuses_a_layout_root_the_registration_does_not_name() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (layout_root, data_root) = installed(dir.path());
        let elsewhere = dir.path().join("elsewhere");
        let registered = |root: &Path| Host {
            home: None,
            program: Some(root.join("current").join(layout::BINARY_FILENAME)),
        };
        let manager = Deregistering::of(&[&layout_root, &data_root]);
        let refused = manager
            .uninstall_on(
                &uninstall_args(true, &layout_root, &data_root),
                None,
                &registered(&elsewhere),
            )
            .expect_err("refused");
        assert!(
            refused.contains(&layout_root.display().to_string()),
            "{refused}"
        );
        assert!(
            refused.contains(&elsewhere.display().to_string()),
            "{refused}"
        );
        assert!(manager.calls().is_empty(), "{:?}", manager.calls());

        assert_eq!(
            guard_roots(&layout_root, &data_root, &registered(&layout_root)),
            Ok(())
        );
        let link = dir.path().join("layout-link");
        link_dir(&layout_root, &link);
        assert_eq!(
            guard_roots(&layout_root, &data_root, &registered(&link)),
            Ok(())
        );
        let versioned = Host {
            home: None,
            program: Some(
                layout_root
                    .join("versions/supervisor-1.0.0-aaaaaaa")
                    .join(layout::BINARY_FILENAME),
            ),
        };
        assert!(guard_roots(&layout_root, &data_root, &versioned).is_err());
    }

    /// A refused purge stops nothing, deregisters nothing and removes nothing, and names the root
    /// and the reason (CLT-install-uninstall-scripts §29).
    /// Verifies: CLT-install-uninstall-scripts
    #[test]
    fn a_refused_purge_stops_nothing_and_names_its_reason() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (_, data_root) = installed(dir.path());
        let typo = dir.path().join("opt-typo");
        std::fs::create_dir_all(&typo).expect("typo");
        std::fs::write(typo.join("keep"), b"not the install's").expect("keep");
        let manager = Deregistering::of(&[&typo, &data_root]);
        let refused = manager
            .uninstall(&uninstall_args(true, &typo, &data_root), None)
            .expect_err("refused");
        assert!(
            refused.contains(&format!("refused to purge {}", typo.display())),
            "{refused}"
        );
        assert!(
            refused.contains("neither `current` nor `versions/`"),
            "{refused}"
        );
        assert!(manager.calls().is_empty(), "{:?}", manager.calls());
        assert!(typo.join("keep").exists() && data_root.join("supervisor.toml").exists());
    }

    /// A configuration in a root that is a link out of it goes as a link. The output names what it
    /// led to as left in place, and does not call the link left
    /// (CLT-install-uninstall-scripts §25).
    /// Verifies: CLT-install-uninstall-scripts
    #[cfg(unix)]
    #[test]
    fn a_purge_names_what_a_removed_link_led_to() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (layout_root, data_root) = installed(dir.path());
        let etc = dir.path().join("etc");
        std::fs::create_dir_all(&etc).expect("etc");
        let target = etc.join("supervisor.toml");
        std::fs::write(&target, b"").expect("config");
        let config = data_root.join("supervisor.toml");
        std::fs::remove_file(&config).expect("unlink");
        std::os::unix::fs::symlink(&target, &config).expect("symlink");
        let manager = Deregistering::of(&[&layout_root, &data_root]);
        let purged = manager
            .uninstall(&uninstall_args(true, &layout_root, &data_root), None)
            .expect("uninstalled")
            .expect("purged");
        assert!(target.exists(), "what the link led to stays");
        assert!(purged.left.is_empty(), "{:?}", purged.left);
        let target = std::fs::canonicalize(&target).expect("target");
        assert_eq!(purged.unlinked, vec![(config.clone(), target.clone())]);
        let output = purged.describe_left().join("\n");
        assert!(
            output.contains(&format!("left in place: {}", target.display())),
            "{output}"
        );
        assert!(output.contains("the link was removed"), "{output}");
        assert!(!output.contains("outside the layout root"), "{output}");
    }
}
