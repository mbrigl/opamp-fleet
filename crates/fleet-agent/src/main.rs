//! Entry point: parse the CLI (CLT-installed-service-and-layout) and hand off — `run` to the daemon
//! runtime, the `service` verbs to the cross-platform lifecycle. The daemon loads
//! `supervisor.toml`, restores the Agent's identity, and runs the transport the endpoint selects
//! (SEC-tls13-transports-bounded) until stopped.

use std::path::{Path, PathBuf};

use fleet_agent::cli::{self, Command, ConfigArgs, InstallArgs, ServiceAction};
use fleet_agent::config::{self, ClientConfig};
use fleet_agent::packages::update;
use fleet_agent::service::runtime::{self, RunSpec};
use fleet_agent::service::{enrol, layout, manager, run_as, windows_rights, ServiceLevel};

fn main() {
    // A panic on any thread is logged and ends the process with exit code 101, so the service
    // manager restarts the Client rather than leave it running without the task that panicked
    // (CLT-panic-logged-ended-reported). First, so that it covers everything below.
    fleet_agent::observability::logging::install_panic_hook();
    // Every process of the program keeps itself out of core dumps before it does anything else:
    // before its command line is parsed, before its log is set up, and before it reads a secret
    // (SEC-client-secrets-kept-close). Not dumpable on Linux, so no process of its account reaches
    // into it either; the second service does not listen where that mark is not set
    // (CLT-service-accounts-sysusers-network §19). What fails is logged once the log is up, below.
    fleet_agent::platform::process_marks::mark();
    // On Windows the second service closes its process and its threads to the process account
    // first, as Linux marks it not dumpable: a protected DACL that leaves its account only to ask
    // about it and wait for it (CLT-service-accounts-sysusers-network). `run` does not listen where
    // one differs.
    #[cfg(windows)]
    if fleet_agent::supervisor::channel::runs_the_second_service(std::env::args_os().skip(1)) {
        fleet_agent::supervisor::channel::windows::close_this_process(
            fleet_agent::supervisor::channel::named_client_sid(std::env::args_os().skip(1))
                .as_deref(),
        );
    }
    // stderr as always, plus two empty slots the OTLP exporters are dropped into once the Server
    // names a destination: the log bridge for events (CLT-client-measures) and the span layer for
    // traces (CLT-client-measures). Both have to exist from the start: `tracing` takes one
    // subscriber for the process, and it is installed long before any destination is known.
    use tracing_subscriber::layer::SubscriberExt as _;
    use tracing_subscriber::util::SubscriberInitExt as _;
    let (spans, span_handle) = tracing_subscriber::reload::Layer::new(None);
    fleet_agent::observability::telemetry::hold_span_layer(span_handle);
    let (bridge, bridge_handle) = tracing_subscriber::reload::Layer::new(None);
    fleet_agent::observability::telemetry::hold_log_bridge(bridge_handle);
    // The filter is a slot too: the Server raises the level for a bounded time, for every layer
    // below it alike (CLT-supervisor-set-and-log-level).
    let (start, directives) = fleet_agent::observability::logging::start_filter();
    let (filter, filter_handle) = tracing_subscriber::reload::Layer::new(start);
    fleet_agent::observability::logging::hold_filter(filter_handle, directives);
    // The slots go on first, spans before logs: a reloadable layer is typed for the subscriber it
    // attaches to, and the registry is the only one of these that stays the same shape when a slot
    // is filled — so the layer that carries that subscriber in its own type goes on the bare one.
    tracing_subscriber::registry()
        .with(spans)
        .with(bridge)
        .with(filter)
        // Colour only when stderr is a real terminal: under a service manager stderr is a pipe to
        // journald or the SCM, and ANSI escapes there are noise in the syslog, not colour.
        .with(
            tracing_subscriber::fmt::layer()
                .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stderr())),
        )
        // The log file (CLT-installed-service-and-layout), which discards everything until a
        // service run opens it — the state directory is not known until the command line is parsed,
        // a few lines below. No colour: this one is read with a pager, not a terminal.
        .with(
            tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .with_writer(fleet_agent::observability::logging::LogFile),
        )
        .init();
    fleet_agent::platform::process_marks::log_failures();

    // One TLS provider for the whole process (SEC-tls13-transports-bounded): ring, never a system
    // library.
    hivevm_tls::install_ring_provider();

    let cli::Parsed { cli, config_named } = cli::parse();
    let result = match cli.command {
        // A bare invocation defaults to `run`, preserving the pre-subcommand contract.
        // A bare invocation is a person at a terminal, so it writes no log file
        // (CLT-installed-service-and-layout).
        None => runtime::run_foreground(RunSpec {
            config_path: cli.config,
            state_dir: cli.state_dir,
            service: false,
            agents: None,
        }),
        Some(Command::Run(args)) => {
            let spec = RunSpec {
                config_path: cli.config,
                state_dir: cli.state_dir,
                service: args.service,
                agents: args
                    .agents_channel()
                    .map(|(socket, process)| runtime::AgentsChannel { socket, process }),
            };
            run_command(spec, args)
        }
        Some(Command::Service { action }) => {
            service_command(&cli.config, config_named, cli.state_dir.as_deref(), &action)
        }
        Some(Command::Audit {
            action: cli::AuditAction::Verify,
        }) => audit_verify(&cli.config, cli.state_dir.as_deref()),
        // Answer for this executable so a self-update can prove it before pointing at it
        // (CLT-self-update-one-lifecycle). Deliberately does nothing else: it must work on a binary
        // that has no configuration, no state directory, and no Server.
        Some(Command::SelfCheck) => {
            println!(
                "{}{}",
                update::SELF_CHECK_TOKEN,
                fleet_agent::version::current()
            );
            Ok(())
        }
    };
    if let Err(e) = result {
        // On a stderr nobody reads, this print panics: the panic-hook test through the binary
        // (`tests/panic_hook.rs`) relies on it, so a change here revises that test.
        eprintln!("{e}");
        std::process::exit(1);
    }
}

/// `audit verify`: walks the audit record of the state directory that `--state-dir` names, or else
/// the configuration (SEC-audit-records-chained §22). A break is an error, so the process
/// exits 1 naming it.
fn audit_verify(config_path: &Path, state_dir: Option<&Path>) -> Result<(), String> {
    let state_dir = match state_dir {
        Some(dir) => dir.to_path_buf(),
        // An administrator may run it as root: the file is read through its held directory.
        None => ClientConfig::load_held(config_path)?.state_dir,
    };
    let record = state_dir.join(fleet_agent::observability::audit::DIR);
    let verified = fleet_agent::observability::audit::verify(&state_dir)
        .map_err(|e| format!("the audit record in {} breaks: {e}", record.display()))?;
    println!(
        "the audit record in {} holds: {} entries in {} files",
        record.display(),
        verified.entries,
        verified.files
    );
    Ok(())
}

/// `run`: the foreground daemon — except under the Windows SCM, where the hidden `--service`
/// marker set by `service install` routes into the dispatcher shim
/// (CLT-installed-service-and-layout). The runtime (or the shim) owns the tokio runtime; `main`
/// stays synchronous.
fn run_command(spec: RunSpec, args: cli::RunArgs) -> Result<(), String> {
    // The second service (CLT-service-accounts-sysusers-network): it reads neither the
    // configuration nor the state directory.
    if let Some((socket, client)) = args.agents_service() {
        return agents_service(&socket, client);
    }
    #[cfg(windows)]
    if args.service {
        return fleet_agent::service::windows::run_as_service(spec);
    }
    let _ = args;
    runtime::run_foreground(spec)
}

/// `run --agents`: the second service, which starts the Managed Processes under the process
/// account (CLT-service-accounts-sysusers-network). Its channel is a Unix socket.
#[cfg(unix)]
fn agents_service(socket: &Path, client_uid: u32) -> Result<(), String> {
    use fleet_agent::supervisor::channel::{run_service, Served};
    if run_service(socket, client_uid)? == Served::Superseded {
        // Non-zero, as the Client's own exit for an update is: the service manager restarts only
        // a service that failed (CLT-installed-service-and-layout §17).
        std::process::exit(update::EXIT_RESTART_FOR_UPDATE);
    }
    Ok(())
}

/// `run --agents` on Windows: the second service under the SCM, on a named pipe.
#[cfg(windows)]
fn agents_service(pipe: &Path, client: fleet_agent::platform::win32::Sid) -> Result<(), String> {
    fleet_agent::service::windows::run_agents_as_service(pipe, client)
}

/// Dispatch a `service` verb (CLT-installed-service-and-layout).
fn service_command(
    config_path: &Path,
    config_named: bool,
    state_dir: Option<&Path>,
    action: &ServiceAction,
) -> Result<(), String> {
    match action {
        ServiceAction::Install(args) => install(config_path, config_named, state_dir, args),
        ServiceAction::Config(args) => configure(config_path, config_named, state_dir, args),
        ServiceAction::Uninstall(args) => {
            let level = ServiceLevel::from(args.scope);
            // One install, uninstall, start or stop at a time, held from before the guard to after
            // the purge: an install meanwhile would lay out or register what the purge removes.
            #[cfg(windows)]
            let held = hold_install_lock();
            #[cfg(windows)]
            if args.purge {
                if let Err(e) = &held {
                    return Err(format!("{e}; nothing was stopped, deregistered or removed"));
                }
            }
            // Found while the registration still names the configuration and the state directory,
            // and guarded before anything is stopped (CLT-install-uninstall-scripts §29).
            let purge = manager::plan_purge(args, config_named.then_some(config_path), state_dir)?;
            // Where a bootstrap identity an install left may lie, found while the registration
            // still names it (CLT-install-uninstall-scripts §14).
            // One that cannot be found stops no uninstall.
            let left_in =
                manager::installed_state_dir(args, config_named.then_some(config_path), state_dir)
                    .unwrap_or_else(|e| {
                        println!(
                            "warning: {e}; a bootstrap identity an install left is not looked for"
                        );
                        None
                    });
            #[cfg(windows)]
            let mut deregister =
                || uninstall(level, held.as_ref().map(|_| ()).map_err(Clone::clone));
            #[cfg(not(windows))]
            let mut deregister = || uninstall(level);
            let purged = manager::deregister_then_purge(
                &mut || manager::halt_for_purge(level),
                &mut deregister,
                purge.as_ref(),
            )?;
            // The decrypted key of a bootstrap identity, and the copy of an enrolment token,
            // outlive no install: a host whose request was never approved keeps nothing of them
            // once the service is gone (SEC-enrolment-bootstrap-or-token §31). A purge removed them
            // with the state directory already.
            if let Some(state_dir) = &left_in {
                if enrol::forget_left_in(state_dir)? {
                    println!(
                        "deleted the bootstrap identity or the enrolment token an install left in \
                         {}",
                        state_dir.display()
                    );
                }
            }
            match purged {
                None => println!(
                    "service {} uninstalled (the install layout and state remain)",
                    manager::service_name()
                ),
                Some(purged) => {
                    for line in purged.describe_left() {
                        println!("{line}");
                    }
                    purged.result()?;
                    println!(
                        "service {} uninstalled, and its layout root and data root removed",
                        manager::service_name()
                    );
                }
            }
            Ok(())
        }
        ServiceAction::Start(scope) => {
            #[cfg(windows)]
            let _held = hold_install_lock()?;
            manager::NativeService::new(ServiceLevel::from(*scope)).start()?;
            #[cfg(windows)]
            operator_owns_the_run_state();
            Ok(())
        }
        ServiceAction::Stop(scope) => {
            #[cfg(windows)]
            let _held = hold_install_lock()?;
            manager::NativeService::new(ServiceLevel::from(*scope)).stop()?;
            #[cfg(windows)]
            operator_owns_the_run_state();
            Ok(())
        }
        ServiceAction::Status(scope) => {
            let state = manager::NativeService::new(ServiceLevel::from(*scope)).state()?;
            println!("{}", state.describe());
            Ok(())
        }
    }
}

/// Completes the withdrawal `pending` recorded in `store` but for the accounts `kept`, naming in a
/// warning what each walk passed over (CLT-service-accounts-sysusers-network §16 and §21).
#[cfg(windows)]
fn complete_withdrawal(
    store: &dyn fleet_agent::service::withdrawal::Store,
    pending: &mut fleet_agent::service::withdrawal::Pending,
    kept: &[(fleet_agent::service::withdrawal::Part, &str)],
) -> Result<(), String> {
    // The layout root is among the roots the record names, and every directory of them is held
    // across all the walks, not opened anew for each account (CLT-installed-service-and-layout). A
    // file the record names is walked as it is; a root that cannot be held is walked by none.
    let mut held = Vec::new();
    for root in &pending.roots {
        match std::fs::symlink_metadata(root) {
            Ok(meta) if meta.is_file() => {}
            Ok(_) => held.push(
                hivevm_nofollow::HeldDir::open_root(root)
                    .map_err(|e| format!("cannot hold {}: {e}", root.display()))?,
            ),
            Err(_) => {}
        }
    }
    fleet_agent::service::withdrawal::complete(store, pending, kept, |sid, roots| {
        let former = fleet_agent::platform::win32::Sid::parse(sid)?;
        for skipped in run_as::withdraw(&former, roots)? {
            println!("warning: {}", skipped.warning(sid));
        }
        Ok(())
    })?;
    drop(held);
    Ok(())
}

/// `service uninstall` on Windows ([`withdrawal::uninstall_with`]): both services are stopped and
/// waited for, starting neither again; a withdrawal an install left undone is completed — the
/// services go, and nothing would name the former accounts again — and its record removed, where
/// the install lock is held and both stopped; then both are deregistered, always, with or without
/// the lock. What was left undone is reported after the deregistration. `locked` says whether the
/// caller holds the install lock, which it holds until after a purge.
///
/// [`withdrawal::uninstall_with`]: fleet_agent::service::withdrawal::uninstall_with
#[cfg(windows)]
fn uninstall(level: ServiceLevel, locked: Result<(), String>) -> Result<(), String> {
    use fleet_agent::service::withdrawal::{self, Registry, Store as _};
    let store = Registry::of_the_install();
    withdrawal::uninstall_with(
        locked,
        &mut manager::halt_for_removal,
        &mut || {
            let mut pending = withdrawal::read(&store)?;
            if pending.withdrawal_due() {
                complete_withdrawal(&store, &mut pending, &[])?;
            }
            Ok(())
        },
        &mut || store.remove(),
        &mut || {
            let registered = manager::registration(level)?.is_some()
                || manager::agents_registration(level)?.is_some();
            if registered {
                manager::uninstall(level)
            } else {
                Ok(())
            }
        },
        &store.describe(),
    )
}

/// Holds the install lock — the mutex `<PRODUCT_NAME>-install\lock` in a private namespace of that
/// name, whose boundary is the Administrators' group, so that no other account can create it first
/// — for as long as the value lives: one install, uninstall, start or stop at a time, so that no
/// two of them rewrite the record of what is left to finish over each other. Where a holder before
/// ended without letting it go, says so: what it left is in the record, and this run finishes it.
///
/// # Errors
/// Returns that another holds it still after a while — another run of this program; wait for it,
/// or end it — or why it cannot be taken: access denied for a process that is not elevated, and,
/// where an object of another kind or another owner holds the name inside the namespace, which only
/// an Administrator can have made there.
#[cfg(windows)]
fn hold_install_lock() -> Result<fleet_agent::platform::win32::Held, String> {
    use fleet_agent::platform::win32::Taken;
    const WITHIN: std::time::Duration = std::time::Duration::from_secs(300);
    let alias = format!("{}-install", manager::service_name());
    match fleet_agent::platform::win32::hold_install_lock(
        &alias,
        "lock",
        "O:BAD:P(A;;GA;;;SY)(A;;GA;;;BA)",
        WITHIN,
    )
    .map_err(|e| format!(r"cannot take the install lock {alias}\lock: {e}"))?
    {
        Taken::Held { held, abandoned } => {
            if abandoned {
                println!(
                    "warning: the install, uninstall, start or stop this one waited for ended \
                     without letting the install lock go; what it left unfinished is finished by \
                     this one where it is recorded"
                );
            }
            Ok(held)
        }
        Taken::Busy => Err(format!(
            "another install, uninstall, start or stop still holds the install lock after {}s",
            WITHIN.as_secs()
        )),
    }
}

/// After `service start` or `service stop` has succeeded the operator decides when the services
/// run: what an install that failed recorded to start again is struck, so the next install does not
/// start what the operator stopped. Only these two verbs of this program hand the run state over:
/// `sc.exe` and the Services console know nothing of the record, and a `service stop` that failed
/// in part strikes nothing. Said, not failed, where the record cannot be read or rewritten.
#[cfg(windows)]
fn operator_owns_the_run_state() {
    use fleet_agent::service::withdrawal::{self, Registry};
    let store = Registry::of_the_install();
    let struck = withdrawal::read(&store).and_then(|mut pending| {
        if pending.resume.client || pending.resume.agents {
            withdrawal::resumed(&store, &mut pending)?;
        }
        Ok(())
    });
    if let Err(e) = struck {
        println!("warning: {e}");
    }
}

#[cfg(not(windows))]
fn uninstall(level: ServiceLevel) -> Result<(), String> {
    manager::uninstall(level)
}

/// `service install`: write the configuration if asked to (CLT-installed-service-and-layout),
/// validate it, lay out the versioned install at the chosen root, and register the service against
/// the `current` pointer (CLT-installed-service-and-layout, CLT-service-accounts-sysusers-network).
fn install(
    config_path: &Path,
    config_named: bool,
    state_dir_named: Option<&Path>,
    args: &InstallArgs,
) -> Result<(), String> {
    let level = ServiceLevel::from(args.scope);

    // Ask whether this process may register a service at all, before the first thing is written.
    // On Windows the SCM refuses a non-elevated process and nothing here can raise its own rights,
    // while `%ProgramData%` happily takes the layout — so without this the install staged a version
    // and swung `current` at it and only then failed (CLT-installed-service-and-layout: fail with a
    // clear message).
    windows_rights::ensure_can_register(level)?;
    // One install at a time: two would rewrite the record of what is left to finish over each
    // other.
    #[cfg(windows)]
    let _held = hold_install_lock()?;

    // Two roots and two flags (CLT-installed-service-and-layout §12). The executable layout and the
    // data default to different places on Linux at system scope — and only there — because systemd
    // may not execute from `/var/lib` under SELinux. `--root` alone keeps
    // CLT-installed-service-and-layout's meaning and collapses both halves into the one directory
    // the operator named, whose labeling and permissions are then the operator's business;
    // `--data-root` names the other half when they must stay apart.
    let (layout_root, data_root) = match (&args.root, &args.data_root) {
        (Some(root), Some(data)) => (absolute(root)?, absolute(data)?),
        (Some(root), None) => {
            let root = absolute(root)?;
            (root.clone(), root)
        }
        (None, Some(data)) => (manager::default_layout_root(level)?, absolute(data)?),
        (None, None) => (
            manager::default_layout_root(level)?,
            manager::default_root(level)?,
        ),
    };
    // Where the state directory comes from (CLT-installed-service-and-layout §14): `--state-dir`,
    // else the existing registration — so an upgrade keeps it
    // (CLT-installed-service-and-layout §13) — and only then the configuration, which the service's
    // account may rewrite, and from that only beneath these roots.
    let roots = layout::Roots {
        named: state_dir_named.map(absolute).transpose()?,
        registered: manager::registered_state_dir(level)?,
        data: data_root.clone(),
        layout: layout_root.clone(),
    };

    // The account, decided and resolved with the same before-anything-is-written rule
    // (CLT-service-accounts-sysusers-network §1):
    // `--run-as`, else the account the existing unit, plist or SCM entry names, else the
    // owner of a data root that unit lost its account on, else root — on Windows the service's own
    // virtual account (CLT-service-accounts-sysusers-network). A name that does not exist, or a
    // Windows form that would need a
    // password, fails here.
    let registered = manager::registration(level)?;
    let registered_agents = manager::agents_registration(level)?;
    let account = run_as::decide(
        level,
        args.run_as.as_deref(),
        registered.as_ref(),
        &data_root,
        manager::service_name(),
    )?;
    let run_as = account.run_as;
    // The process account, decided and checked by the same rule
    // (CLT-service-accounts-sysusers-network §16):
    // `--process-account`, else the account the second service's unit names, else none — and then
    // no second service, and nothing changes.
    let process = run_as::decide_process_account(
        args.process_account.as_deref(),
        args.no_process_account,
        registered_agents.as_ref(),
        run_as.as_ref(),
        manager::agents_supported(level),
    )?;
    // What a former account was granted is withdrawn from it on Windows
    // (CLT-service-accounts-sysusers-network §16 and §21):
    // a process account dropped or replaced, and a Client's account replaced. Each is resolved
    // here, before anything changes — one that cannot be found fails the install now, not after
    // the SCM has forgotten it — and a withdrawal an earlier install left undone is read with
    // them, to be completed by this one.
    #[cfg(windows)]
    let withdrawal = fleet_agent::service::withdrawal::Registry::of_the_install();
    #[cfg(windows)]
    let mut pending = fleet_agent::service::withdrawal::read(&withdrawal)?;
    #[cfg(windows)]
    let formers = {
        use fleet_agent::service::withdrawal::Part;
        let mut formers = Vec::new();
        for (part, former, current) in [
            (
                Part::Process,
                registered_agents
                    .as_ref()
                    .and_then(|r| r.account.as_deref()),
                process.as_ref().map(|p| (p.account(), p.sid())),
            ),
            (
                Part::Client,
                registered.as_ref().and_then(|r| r.account.as_deref()),
                run_as.as_ref().map(|r| (r.account(), r.sid())),
            ),
        ] {
            if let Some(sid) = run_as::former_sid(former, current.as_slice())? {
                formers.push((part, sid.as_str().to_string()));
            }
        }
        formers
    };
    // The second service's socket lives in a directory of the process account's, which no root
    // may be (CLT-service-accounts-sysusers-network §7).
    #[cfg(unix)]
    if process.is_some() {
        manager::check_roots_apart(&[&layout_root, &data_root], &manager::agents_socket())?;
    }

    // Everything baked into the unit is absolute: a service's working directory is `/` or
    // `System32`, so a relative path would silently point nowhere. An operator who named no path
    // gets one inside the install root rather than one resolved against this shell's working
    // directory, which the service manager will not share (CLT-installed-service-and-layout).
    let config_path = if config_named {
        absolute(config_path)?
    } else {
        data_root.join(config::init::FILE_NAME)
    };

    // The fleet's files the operator put beside this program, before it is staged anywhere else,
    // or in the directory `--fleet-files` names (SEC-enrolment-bootstrap-or-token §25).
    // Resolved first, so the `.` the `.msi` appends is gone from every path printed from it
    // (CLT-install-uninstall-scripts §11).
    let beside = match &args.fleet_files {
        Some(dir) => config::init::Beside::in_named_dir(&absolute(dir)?)?,
        None => config::init::Beside::the_program(),
    };
    let password = args
        .bootstrap_password_file
        .as_deref()
        .map(|path| {
            fleet_agent::platform::storage::read_password_file(
                path,
                "--bootstrap-password-file",
                &[&data_root, &layout_root],
            )
        })
        .transpose()?;
    // Not asked, the bootstrap identity found enrols a Client that holds no issued certificate,
    // over TLS (SEC-enrolment-bootstrap-or-token §29) — decided, and a `bootstrap.p12` opened,
    // before anything is written, against the file this install is about to write or keep.
    let unasked = if args.interactive {
        None
    } else {
        // An absent file loads as the defaults; `--endpoint` then writes its endpoint, and an
        // existing file is kept.
        let mut about_to_run = ClientConfig::load_held(&config_path)?;
        if let (false, Some(endpoint)) = (config_path.exists(), &args.endpoint) {
            about_to_run.endpoint.clone_from(endpoint);
        }
        about_to_run.state_dir = about_to_run.service_state_dir(&roots)?;
        beside.unasked_enrolment(
            &about_to_run,
            password.as_deref().map(String::as_str),
            &[&data_root, &layout_root],
        )?
    };
    // A token and a bootstrap identity found are two ways in; the install takes one
    // (SEC-enrolment-bootstrap-or-token §31).
    if let (Some(_), Some(bootstrap)) = (&args.enrolment_token_file, &unasked) {
        return Err(format!(
            "--enrolment-token-file and the bootstrap identity {} name two ways in: remove the \
             bootstrap files from the fleet's files, or install without the token",
            bootstrap.describe()
        ));
    }
    // Held from the first write to the last, so the account cannot swap the data root for a link
    // while this privileged run writes into it (CLT-service-accounts-sysusers-network). The layout
    // root
    // likewise: every step beneath it goes through the one handle held here
    // (CLT-installed-service-and-layout).
    let mut held_root = hold_data_root(&data_root)?;
    let held_layout = hold_layout(&layout_root)?;
    let mut written = config::init::Written::default();
    if args.interactive {
        written = ask(
            &config_path,
            &roots,
            &beside,
            password.as_deref().map(String::as_str),
        )?;
    } else if let Some(endpoint) = &args.endpoint {
        // The same file, from an answer given rather than asked for
        // (SEC-enrolment-bootstrap-or-token): this is the branch the MSI's custom action and a
        // `%post` script take. The self-update consent travels with it — standing unless this
        // install was told to withdraw it (CLT-self-update-one-lifecycle) — and so do the CA and
        // the verification key beside the program (SEC-enrolment-bootstrap-or-token §28).
        let self_update = !args.no_self_update;
        // The proxy rides along, into a file this install creates, and its password file is
        // copied beside it (CLT-proxy-tunnel-in-fleet-transport §10).
        let password_file = args
            .proxy_password_file
            .as_deref()
            .map(absolute)
            .transpose()?;
        let proxy = args.proxy.as_ref().map(|url| config::init::ProxyAnswer {
            url: url.clone(),
            no_proxy: args.no_proxy.iter().map(|e| e.trim().to_string()).collect(),
            basic: args.proxy_username.clone().zip(password_file),
        });
        // So does the enrolment token: `[enrolment]` names its copy in the state directory the
        // service runs with, and the token is read once, before anything is written, as the
        // administrator's file (SEC-enrolment-bootstrap-or-token §31).
        let enrolment = args
            .enrolment_endpoint
            .as_deref()
            .map(|enrolment_endpoint| {
                let planned = ClientConfig::load_held(&config_path)?.service_state_dir(&roots)?;
                config::init::EnrolmentAnswer::in_state_dir(enrolment_endpoint, &planned)
                    .map_err(|e| format!("--enrolment-endpoint: {e}"))
            })
            .transpose()?;
        let token = match &args.enrolment_token_file {
            Some(file) if !config_path.exists() => Some(config::init::read_enrolment_token(
                &absolute(file)?,
                "--enrolment-token-file",
                (&[&data_root, &layout_root], None),
                hivevm_nofollow::Named::ByAdministrator,
            )?),
            _ => None,
        };
        written = config::init::run_given(
            &config_path,
            endpoint,
            self_update,
            proxy.as_ref(),
            enrolment.as_ref(),
            &beside,
            &data_root,
            &[&data_root, &layout_root],
        )?;
        if written.answered.is_some() {
            written.enrolment_token = token;
        }
    } else if !config_path.exists() {
        // Not an error — automation must not break — but never silent: without this file the
        // service refuses to start.
        println!(
            "warning: no configuration at {} — the Client refuses to start until it exists with \
             a client identity (write it, or re-run with --interactive)",
            config_path.display()
        );
    }

    // Fail on a broken configuration now, not at the service's first start. After the write, so
    // that a file just answered into existence is held to the same rule as any other.
    let mut config = ClientConfig::load_held(&config_path)?;
    // An enrolment held to an endpoint the kept file does not name fails here, before anything is
    // stopped, and again where it would connect.
    if unasked.is_some() {
        enrol::holds_to_named(&config, &written)?;
    }
    // The state directory the service will run with — where an issued certificate counts. Asked
    // again of the file as it is now, which the service's account may have rewritten meanwhile.
    let state_dir = config.service_state_dir(&roots)?;
    let state_dir_source = config.service_state_dir_source(&roots);
    config.state_dir.clone_from(&state_dir);
    // A registration an earlier install wrote is kept wherever it points
    // (CLT-installed-service-and-layout §14), and that install may have taken it from a file the
    // service's account had rewritten. Said, so an operator who did not choose it sees it on every
    // upgrade.
    if roots.named.is_none()
        && roots.registered.is_some()
        && layout::beneath(&state_dir, &[&data_root, &layout_root]).is_err()
    {
        println!(
            "warning: the service's registration names the state directory {}, outside the data \
             root and the layout root; it is kept and handed over to the service's account. \
             If you did not choose it, name the right one with --state-dir.",
            state_dir.display()
        );
    }
    // A Supervisors' root the file places outside every root this install acts on is not the
    // install's to create, restrict or hand over.
    let supervisors_root = config.supervisors_root();
    let supervisors_root_ours =
        layout::beneath(&supervisors_root, &[&data_root, &layout_root, &state_dir]).is_ok();
    // Nor is it the install's to grant the process account anything in, or to withdraw a former
    // one's rights from (CLT-service-accounts-sysusers-network §21); Windows names it where it
    // plans the restrictions.
    #[cfg(unix)]
    if let Some(warning) = run_as::supervisors_root_left(
        &supervisors_root,
        supervisors_root_ours,
        process.is_some() || registered_agents.is_some(),
    ) {
        println!("{warning}");
    }
    // On Windows every local user inherits read access under %ProgramData%; the data root, a state
    // directory placed elsewhere, and a Supervisors' root this install creates outside both are cut
    // off from it before anyone is granted anything (H8) — and before an enrolment writes its
    // private key there. Decided before anything is created. Unix needs nothing here: the Client
    // writes its secrets owner-only itself.
    let restrictions = windows_rights::plan(
        &data_root,
        args.root.is_some() || args.data_root.is_some(),
        &state_dir,
        &supervisors_root,
        supervisors_root_ours,
        Path::exists,
    );
    std::fs::create_dir_all(&data_root)
        .map_err(|e| format!("cannot create {}: {e}", data_root.display()))?;
    if held_root.is_none() {
        held_root = hold_data_root(&data_root)?;
    }
    std::fs::create_dir_all(&layout_root)
        .map_err(|e| format!("cannot create {}: {e}", layout_root.display()))?;
    let held_layout = match held_layout {
        Some(held) => held,
        None => layout::Layout::new(&layout_root).hold()?,
    };
    if !state_dir.starts_with(&data_root) {
        layout::create_state_dir(&state_dir, &[&data_root, &layout_root])?;
    }
    // Nothing may run under an account whose rights this install changes or takes away, nor under
    // a registration it rewrites: on Windows every install stops both services here, and waits
    // until their processes have ended — the second service's programs with them — before the
    // restriction, the take-over, the withdrawal and the switch of the SCM
    // (CLT-service-accounts-sysusers-network §16, §19 and §21). What runs is recorded first, with
    // the withdrawal due, in one write: a stop is never
    // left unrecorded, and an install that fails after it — or an MSI that rolls back — leaves the
    // next install to start again what ran. A record that cannot be written stops nothing; where
    // the stop fails, what is to run again is set from what the SCM reports then.
    #[cfg(windows)]
    {
        use fleet_agent::service::withdrawal::{halt_recorded, HaltFailed};
        let running = manager::running()?;
        pending.add(
            formers,
            &fleet_agent::service::withdrawal::roots(
                &layout_root,
                &data_root,
                &state_dir,
                &supervisors_root,
                &config_path,
                &written
                    .copies()
                    .into_iter()
                    .map(Path::to_path_buf)
                    .collect::<Vec<_>>(),
            ),
        );
        halt_recorded(
            &withdrawal,
            &mut pending,
            running,
            &mut || manager::halt_for_change(level),
            &mut manager::running_on,
        )
        .map_err(|failed| match failed {
            HaltFailed::Unrecorded(e) => format!("{e}. Nothing was stopped"),
            HaltFailed::Stopped(e) => format!(
                "{e}\nNow {}. Of this install, the configuration it wrote and the record of what \
                 is left to finish remain, and nothing else was changed; `supervisor service \
                 install` again starts what ran once it succeeds.",
                manager::describe_activity()
            ),
        })?;
    }
    // On Linux and macOS an install that changes an account — the process account named anew or
    // dropped, or another account for the Client — stops the Client and then the second service
    // first, and waits until their processes have ended, so nothing runs under an account whose
    // files it re-owns (CLT-service-accounts-sysusers-network §26). Where one cannot be stopped,
    // what was stopped is
    // started again and nothing more is changed. Unix keeps no record: what ran is started again
    // once the install has succeeded, and an install that fails leaves it stopped, and says so.
    #[cfg(unix)]
    let halted = if manager::account_changes(
        registered.as_ref(),
        run_as.as_ref().map(|r| r.account()),
        registered_agents.as_ref(),
        process.as_ref().map(|p| p.account()),
    ) {
        Some(manager::halt_for_change(level).map_err(|failed| {
            format!(
                "{}. Nothing was changed but the configuration this install wrote.",
                failed.error
            )
        })?)
    } else {
        None
    };
    let finished = (|| -> Result<(PathBuf, bool, bool), String> {
        // What the process account owns there is its own, and left as it is
        // (CLT-service-accounts-sysusers-network §1).
        #[cfg(windows)]
        let process_sid = process.as_ref().map(|p| p.sid().to_string());
        #[cfg(not(windows))]
        let process_sid: Option<String> = None;
        let created_outside =
            windows_rights::restrict(level, &restrictions, process_sid.as_deref())?;
        if let Some(bootstrap) = unasked {
            if args.no_wait {
                println!(
                    "leaving {} to the service to enrol with",
                    bootstrap.describe()
                );
            } else {
                println!("enrolling with {}", bootstrap.describe());
            }
            written.bootstrap = Some(bootstrap);
        }
        // Before anything is staged or registered (CLT-installed-service-and-layout §26): an
        // enrolment that is stopped leaves the answered file and nothing else. With `--no-wait` the
        // identity opened is left in the state directory instead, and the service enrols with it
        // (CLT-install-uninstall-scripts §13).
        let left = if args.no_wait {
            enrol::leave(&config, &written, &[&data_root, &layout_root])?
        } else {
            enrol::run(&config, &written, &[&data_root, &layout_root])?;
            false
        };
        // The token this run answered goes into the state directory, after the cut on Windows
        // and before the hand-over. The install starts no service for it
        // (CLT-service-accounts-sysusers-network §9, CLT-install-uninstall-scripts §13): the
        // service enrols
        // with it once the operator starts it (SEC-enrolment-bootstrap-or-token §31).
        if let Some(token) = &written.enrolment_token {
            let copy = enrol::leave_token(&config, token)?;
            println!(
                "copied the enrolment token to {}: the service enrols with it once it is \
                 started, and an operator approves its request by the key fingerprint in the \
                 service's log",
                copy.display()
            );
        }
        // And held to what the Client needs at startup. A packaged install registers the service
        // even so — it has an endpoint and no client identity to write — but never starts it, and
        // the service refuses to run until the file names one (CLT-installed-service-and-layout,
        // CLT-service-accounts-sysusers-network). Said loudly
        // here. A Client left a bootstrap identity holds one once the service has enrolled.
        if left {
            println!(
                "the service enrols when it starts: an operator approves its request by the key \
                 fingerprint in the service's log"
            );
        } else if let Err(e) = config.check_admission() {
            println!(
                "warning: {}: {e}. The service is registered, and refuses to start until this is \
                 set (or re-run with --interactive).",
                config_path.display()
            );
        }

        let program = layout::stage_current_exe(&held_layout)?;

        manager::install(&manager::InstallSpec {
            level,
            program: program.clone(),
            config_path: config_path.clone(),
            state_dir: state_dir.clone(),
            run_as: run_as.as_ref().map(|r| r.account().to_string()),
            agents: agents_spec(process.as_ref(), run_as.as_ref()),
        })?;
        // Dropped (CLT-service-accounts-sysusers-network §16): the Client's unit no longer names
        // the second service, which
        // is stopped and deregistered after it.
        let dropped = args.no_process_account && manager::remove_agents(level)?;

        // What a former account was granted on Windows is withdrawn from it now that the SCM names
        // it no more, and what it owns given to the Administrators, as a change of owner withdraws
        // it on Unix (CLT-service-accounts-sysusers-network §16 and §21); it is struck from the
        // record once all of it is
        // done. Before the hand-over and the share of the layout, which grant what the accounts
        // named now are to hold.
        #[cfg(windows)]
        if pending.withdrawal_due() {
            use fleet_agent::service::withdrawal::Part;
            let kept: Vec<(Part, &str)> = process
                .iter()
                .map(|p| (Part::Process, p.sid().as_str()))
                .chain(run_as.iter().map(|r| (Part::Client, r.sid().as_str())))
                .collect();
            complete_withdrawal(&withdrawal, &mut pending, &kept)?;
        }

        // The handover (CLT-service-accounts-sysusers-network §1), on every registration that runs
        // under an account — a
        // kept one and root included: both roots belong to it — config and state because the
        // service reads and rewrites them (CLT-plugins-act-through-the-core), the executable layout
        // because the self-update that stages into it *is* the service
        // (CLT-self-update-one-lifecycle). The state directory is created first: the daemon must
        // not need rights on its parent to begin. Where a process account is registered, what it
        // keeps there stays its own (CLT-service-accounts-sysusers-network §1): every
        // package upgrade re-registers.
        if let Some(run_as) = &run_as {
            layout::create_state_dir(&state_dir, &[&data_root, &layout_root])?;
            let kept = process.as_ref();
            let mut skipped =
                run_as.hand_over(&[&layout_root, &data_root, &state_dir, &config_path], kept)?;
            // A Supervisors' root this install created and cut on Windows is the service's to
            // write too (CLT-service-accounts-sysusers-network §24); none is created on Unix.
            skipped.extend(
                run_as.hand_over(
                    &created_outside
                        .iter()
                        .filter(|dir| **dir != state_dir)
                        .map(PathBuf::as_path)
                        .collect::<Vec<_>>(),
                    kept,
                )?,
            );
            // The copies beside a configuration named outside the data root are not under it.
            skipped.extend(run_as.hand_over(&written.copies(), kept)?);
            for skipped in skipped {
                println!("warning: {}", skipped.warning(run_as.account()));
            }
        }
        // The second service runs from the layout, which a root taken over or cut off on Windows
        // grants the process account nothing of (CLT-service-accounts-sysusers-network §17).
        #[cfg(windows)]
        if let Some(process) = &process {
            process.share_layout(&held_layout.layout().versions_dir())?;
        }
        // What a stop for an account change stopped runs again, under the accounts named now.
        // A Client left a bootstrap identity starts, to enrol with it
        // (CLT-install-uninstall-scripts
        // §13).
        #[cfg(unix)]
        if halted.is_some() || left {
            let mut halted = halted.unwrap_or_default();
            halted.client |= left;
            manager::resume(level, halted)?;
        }
        // What ran before the stop — before this install's, or an earlier one's that failed —
        // runs again, now under the registration just made, and is struck from the record. A
        // Client left a bootstrap identity starts as well.
        #[cfg(windows)]
        {
            pending.resume.client |= left;
            manager::resume(level, pending.resume)?;
            fleet_agent::service::withdrawal::resumed(&withdrawal, &mut pending)?;
        }
        Ok((program, dropped, left))
    })();
    // On Windows an install that fails after the stop says how the services stand — as the SCM
    // reports them now, not as the stop left them: the failure may lie in a resume — and how what
    // ran comes back.
    #[cfg(windows)]
    let finished = finished.map_err(|e| {
        let recorded = fleet_agent::service::withdrawal::read(&withdrawal)
            .map(|left| left.resume.client || left.resume.agents)
            .unwrap_or(true);
        let back = if recorded {
            format!(
                "Run `supervisor service install` again: once it succeeds it starts again what ran \
                 before, as {} records. Or start both now with `supervisor service start`, which \
                 leaves when they run to you and strikes them from that record.",
                fleet_agent::service::withdrawal::Store::describe(&withdrawal)
            )
        } else {
            "Nothing is recorded to be started again; `supervisor service start` starts both."
                .to_string()
        };
        format!("{e}\nNow {}. {back}", manager::describe_activity())
    });
    // On Linux and macOS an install that fails after a stop for an account change names what it
    // stopped, which stays stopped: nothing records it for a later install.
    #[cfg(unix)]
    let finished = finished.map_err(|e| match halted.map(manager::describe_halted) {
        Some(Some(stopped)) => format!(
            "{e}\nThis install stopped {stopped} before it changed an account, and no later \
             install starts it again: `supervisor service start` does."
        ),
        _ => e,
    });
    let (program, dropped, started) = finished?;

    drop(held_layout);
    drop(held_root);
    println!("installed {}", manager::service_name());
    println!("  program:   {}", program.display());
    // Raw, as the aligned column holds a run of spaces
    // (`crates/fleet-protocol/tests/string_literals.rs`).
    println!(r"  config:    {}", config_path.display());
    println!("  state dir: {} ({state_dir_source})", state_dir.display());
    if let Some(run_as) = &run_as {
        println!(
            "  runs as:   {} ({})",
            run_as.account(),
            account.source.describe()
        );
        if let Some(warning) =
            run_as::local_system_warning(run_as.account(), manager::service_name())
        {
            println!("warning: {warning}");
        }
    }
    if let Some(process) = &process {
        println!(
            "  processes: {} ({}), started by {}",
            process.account(),
            process.describe(),
            manager::agents_service_name()
        );
    }
    if dropped {
        println!(
            "  processes: started by the Client itself once it restarts; {} was stopped and \
             removed",
            manager::agents_service_name()
        );
    }
    // Since service-manager 0.10, launchd installs do not auto-start; say the next step instead
    // of pretending.
    if started {
        println!(
            "started {}, which enrols this host",
            manager::service_name()
        );
        return Ok(());
    }
    let user = if args.scope.user { " --user" } else { "" };
    println!("start it with: supervisor service start{user}");
    Ok(())
}

/// The second service a registration names, where a process account was decided
/// (CLT-service-accounts-sysusers-network): it
/// serves the Client's account, and the Client accepts the process account as its peer.
#[cfg(unix)]
fn agents_spec(
    process: Option<&run_as::ProcessAccount>,
    client: Option<&run_as::RunAs>,
) -> Option<manager::Agents> {
    let (process, client) = (process?, client?);
    Some(manager::Agents {
        account: process.account().to_string(),
        uid: process.uid(),
        gid: process.gid(),
        client_uid: client.uid(),
        socket: manager::agents_socket(),
    })
}

/// The second service a registration names on Windows (CLT-service-accounts-sysusers-network): it
/// serves the Client's SID on
/// its named pipe, and the Client accepts the process account's SID as the pipe's owner.
#[cfg(windows)]
fn agents_spec(
    process: Option<&run_as::ProcessAccount>,
    _client: Option<&run_as::RunAs>,
) -> Option<manager::Agents> {
    let process = process?;
    Some(manager::Agents {
        account: process.account().to_string(),
        sid: process.sid().clone(),
        client_sid: process.client_sid().clone(),
        socket: manager::agents_socket(),
    })
}

/// `service config`: the questionnaire of `install --interactive` against an installed Client, and
/// its enrolment when it holds no certificate yet — registering nothing
/// (CLT-installed-service-and-layout §23).
fn configure(
    config_path: &Path,
    config_named: bool,
    state_dir_named: Option<&Path>,
    args: &ConfigArgs,
) -> Result<(), String> {
    let level = ServiceLevel::from(args.scope);
    // The file and the state directory, found as `install` laid them out.
    let data_root = match args.data_root() {
        Some(data) => absolute(data)?,
        None => manager::default_root(level)?,
    };
    let roots = layout::Roots {
        named: state_dir_named.map(absolute).transpose()?,
        registered: manager::registered_state_dir(level)?,
        layout: match &args.root {
            Some(root) => absolute(root)?,
            None => manager::default_layout_root(level)?,
        },
        data: data_root.clone(),
    };
    let config_path = if config_named {
        absolute(config_path)?
    } else {
        data_root.join(config::init::FILE_NAME)
    };
    // Held while this privileged run writes into it, as `install` holds it
    // (CLT-service-accounts-sysusers-network), and the layout root with it, where a state directory
    // beneath it is written (CLT-installed-service-and-layout).
    let _held_root = hold_data_root(&data_root)?;
    let _held_layout = hold_layout(&roots.layout)?;
    // The installed copy runs from the layout, where no fleet files lie
    // (CLT-installed-service-and-layout, out of scope).
    let written = ask(&config_path, &roots, &config::init::Beside::default(), None)?;

    let mut config = ClientConfig::load_held(&config_path)?;
    let state_dir = config.service_state_dir(&roots)?;
    config.state_dir.clone_from(&state_dir);
    enrol::run(&config, &written, &[&data_root, &roots.layout])?;
    // A token answered goes into the state directory; the service enrols with it once restarted
    // (SEC-enrolment-bootstrap-or-token §31).
    if let Some(token) = &written.enrolment_token {
        let copy = enrol::leave_token(&config, token)?;
        println!("copied the enrolment token to {}", copy.display());
    }
    // What this run created belongs to whoever owns the configuration — the service's account when
    // it runs as one (CLT-service-accounts-sysusers-network §1) — not to the administrator who ran
    // it.
    let mut created = enrol::written(&state_dir);
    created.extend(written.ca_copy().map(Path::to_path_buf));
    let skipped = run_as::match_owner(
        &config_path,
        &data_root,
        &created.iter().map(PathBuf::as_path).collect::<Vec<_>>(),
    )?;
    for file in skipped {
        println!(
            "warning: {} has a second hard link and was not given the owner of {}",
            file.display(),
            config_path.display()
        );
    }
    if let Err(e) = config.check_admission() {
        println!("warning: {}: {e}", config_path.display());
    }

    let user = if args.scope.user { " --user" } else { "" };
    println!(
        "restart the service to apply: supervisor service stop{user} && \
         supervisor service start{user}"
    );
    Ok(())
}

/// The questionnaire against the file at `config_path`, offering what it holds and asking for the
/// bootstrap identity only while the service's state directory holds no issued certificate
/// (CLT-installed-service-and-layout §24 and SEC-enrolment-bootstrap-or-token §27). That directory
/// is decided, and refused, before anything is asked.
fn ask(
    config_path: &Path,
    roots: &layout::Roots,
    beside: &config::init::Beside,
    password: Option<&str>,
) -> Result<config::init::Written, String> {
    let current = ClientConfig::load_held(config_path)?;
    let mut in_service = current.clone();
    in_service.state_dir = current.service_state_dir(roots)?;
    config::init::run(
        config_path,
        &current,
        in_service.is_enrolled(),
        beside,
        password,
        (&[&roots.data, &roots.layout], &in_service.state_dir),
    )
}

/// The data root, held where it exists already; `None` where it does not yet.
///
/// On Windows the service's account holds Modify, delete included, on the data root itself, so it
/// could rename the root away and put a junction at its name: a root that is a reparse point is
/// refused, and the held handle keeps it in place (CLT-service-accounts-sysusers-network). On Unix
/// the root's name lies
/// in a directory only root writes, and holding it costs nothing.
fn hold_data_root(data_root: &Path) -> Result<Option<hivevm_nofollow::HeldDir>, String> {
    match hivevm_nofollow::HeldDir::open_root(data_root) {
        Ok(held) => Ok(Some(held)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("cannot open {}: {e}", data_root.display())),
    }
}

/// The layout root, held as the data root is ([`hold_data_root`]) where it exists already; `None`
/// where it does not yet (CLT-installed-service-and-layout).
fn hold_layout(layout_root: &Path) -> Result<Option<layout::HeldLayout>, String> {
    if std::fs::symlink_metadata(layout_root)
        .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    {
        return Ok(None);
    }
    layout::Layout::new(layout_root).hold().map(Some)
}

/// Absolutize without requiring existence (`canonicalize` would fail for a config file that
/// legitimately does not exist yet — defaults then apply, as in `ClientConfig::load`).
fn absolute(path: &Path) -> Result<PathBuf, String> {
    std::path::absolute(path).map_err(|e| format!("cannot absolutize {}: {e}", path.display()))
}
