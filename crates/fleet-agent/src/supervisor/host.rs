//! The core's side of the Plugin port (CLT-plugins-act-through-the-core §1, §4 and §5): it feeds
//! a Plugin instance its inputs, one at a time, and carries out the host functions the instance
//! calls over the [`Runner`], which keeps the whole lifecycle of the Managed Process.
//!
//! [`start`] is how the core starts a Supervisor on its Plugin; the Plugin sees only the port.

mod files;
mod timers;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::mpsc;
use tracing::{debug, warn};

use crate::shutdown::Shutdown;
use crate::supervisor::port::{
    self, Call, Entry, EntryKind, Facts, Failure, Health, Host, Identity, Input, Instance, Probe,
    Ran, Root, RootPath, Run, Spec, Value,
};
use crate::supervisor::ports::{EventSender, ProcessCommand, ProcessEvent, SupervisorContext};
use crate::supervisor::process::{
    Launch, Measures, Preflight, ProcessSpec, Runner, Spawner, VersionProbe, STAGED,
};

use files::Roots;
use timers::{Fired, Timers};

pub use files::{DATA_DIR, READ_LIMIT, STATE_DIR};

/// The Endpoint token the Runner hands the Managed Process: the Supervisor's, or none where the
/// manifest declares a program that never connects to its Endpoint (CLT-modes-and-gateway-bounds
/// §39). An empty token is one the Runner does not set.
fn handed_token(
    manifest: &port::Manifest,
    token: &crate::platform::locked::Locked<String>,
) -> crate::platform::locked::Locked<String> {
    if manifest.endpoint_token {
        token.clone()
    } else {
        crate::supervisor::endpoint::no_token()
    }
}

/// Starts the Supervisor `ctx` describes on `plugin`: makes its instance, the `Runner` of its
/// Managed Process with programs started through `spawner`
/// (CLT-service-accounts-sysusers-network §18),
/// and the tasks that feed the instance its inputs and carry out its host functions.
///
/// # Errors
/// Returns an error when the block's settings do not parse, or the kind names a path that would
/// leave its root.
pub fn start(
    plugin: &dyn port::Plugin,
    spawner: &Spawner,
    mut ctx: SupervisorContext,
) -> Result<mpsc::Sender<ProcessCommand>, String> {
    let manifest = plugin.manifest();
    let instance = plugin.instantiate(&ctx.name, std::mem::take(&mut ctx.settings))?;
    let process = instance.process();
    let roots = Roots::of(&ctx);
    let ensure_dirs = data_dirs(&roots, manifest.data_dirs).map_err(|e| e.reason)?;
    let (version_probe, preflight) = match &process.probe {
        Some(probe) => {
            let (args, env, working_dir) = probe_parts(&roots, probe).map_err(|e| e.reason)?;
            let staged = roots.with_program(PathBuf::from(STAGED));
            let (pre_args, pre_env, pre_dir) = probe_parts(&staged, probe).map_err(|e| e.reason)?;
            (
                Some(VersionProbe {
                    program: ctx.program.clone(),
                    args,
                    working_dir,
                    parse: process.read_version.map(Arc::from),
                    env,
                }),
                Some(Preflight {
                    args: pre_args,
                    env: pre_env,
                    working_dir: pre_dir.map(|dir| dir.to_string_lossy().into_owned()),
                }),
            )
        }
        None => (None, None),
    };
    let spec = Arc::new(Mutex::new(None::<ProcessSpec>));
    let (to_runner, runner_commands) = mpsc::channel(16);
    let built = Arc::clone(&spec);
    let runner = Runner {
        endpoint_token: handed_token(&manifest, &ctx.endpoint_token),
        name: ctx.name.clone(),
        stop_timeout: ctx.stop_timeout,
        apply_grace: ctx.apply_grace,
        retain_previous: ctx.retain_previous,
        install: Some(ctx.install),
        archive_key: ctx.archive_key,
        version_probe,
        preflight,
        reload_signal: manifest
            .reload_signal
            .and_then(super::process::signal_number),
        spawner: spawner.clone(),
        process_account_group: ctx.process_account_group,
        supervisor_dir: ctx.supervisor_dir,
        events: ctx.events.clone(),
        commands: runner_commands,
        build: Box::new(move || built.lock().ok()?.clone()),
        measures: Measures::default(),
    };
    let (timers, fired) = Timers::new();
    let config_dir = roots.config.clone();
    let host = Arc::new(CoreHost {
        name: ctx.name,
        roots,
        program: ctx.program,
        own_process_group: manifest.own_process_group,
        ensure_dirs,
        events: ctx.events,
        spec,
        runner: to_runner,
        running: AtomicBool::new(false),
        restart_asked: AtomicBool::new(false),
        configs: Mutex::new(HashMap::new()),
        packages: Mutex::new(HashMap::new()),
        spawner: spawner.clone(),
        timers: Arc::clone(&timers),
        names: tokio::sync::OnceCell::new(),
    });
    let (commands, command_rx) = mpsc::channel(16);
    let (to_instance, inputs) = mpsc::channel(16);
    tokio::spawn(front(command_rx, Arc::clone(&host), to_instance));
    let runner_shutdown = ctx.shutdown.clone();
    let started = Arc::clone(&host);
    tokio::spawn(drive(
        instance,
        host,
        move || {
            started.running.store(true, Ordering::SeqCst);
            tokio::spawn(runner.run(runner_shutdown));
        },
        Fed {
            config: config_dir,
            inputs,
            timers,
            fired,
        },
        ctx.shutdown,
    ));
    Ok(commands)
}

/// The directories a kind's agent writes into, beneath the `data` root
/// (CLT-plugins-act-through-the-core §6). The `Runner` makes each with every directory on the way.
fn data_dirs(roots: &Roots, named: &[&str]) -> Result<Vec<PathBuf>, Failure> {
    named
        .iter()
        .map(|dir| {
            roots.path(&RootPath {
                root: Root::Data,
                path: (*dir).to_string(),
            })
        })
        .collect()
}

/// A probe's arguments, environment and working directory, as the `Runner` takes them.
type ProbeParts = (Vec<String>, Vec<(String, String)>, Option<PathBuf>);

/// A probe's arguments, environment and working directory, the paths in the `program` root
/// expanded in `roots`.
fn probe_parts(roots: &Roots, probe: &Probe) -> Result<ProbeParts, Failure> {
    let args = values(roots, &probe.args)?;
    let env = environment(roots, &probe.env)?;
    let working_dir = probe
        .working_dir
        .as_ref()
        .map(|dir| roots.path(dir))
        .transpose()?;
    Ok((args, env, working_dir))
}

/// The bound of a program a Plugin runs: the one it names, capped, or the default
/// (CLT-plugins-act-through-the-core §4).
fn run_bound(named_ms: Option<u64>) -> Duration {
    Duration::from_millis(
        named_ms
            .unwrap_or(port::RUN_BOUND_DEFAULT_MS)
            .min(port::RUN_BOUND_CAP_MS),
    )
}

/// The bound of a query the core runs itself, as the account query.
const PROBE_BOUND: Duration = Duration::from_secs(5);

/// Whether `value` is one the core writes the account or its group into.
fn is_identity(value: &Value) -> bool {
    matches!(value, Value::Identity { .. })
}

/// Whether `spec` names the account or its group anywhere.
fn names_an_identity(spec: &Spec) -> bool {
    spec.args
        .iter()
        .chain(spec.env.iter().map(|(_, value)| value))
        .any(is_identity)
}

/// The time now, in whole seconds since the Unix epoch, as the start and a timer carry it
/// (CLT-plugins-act-through-the-core §1). A clock before the epoch reads as the epoch.
fn now_unix_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_secs())
        .unwrap_or_default()
}

/// The account the Supervisor's programs run under and its primary group, as the core writes
/// them into a value (CLT-plugins-act-through-the-core §2). `None` where a program is started
/// that knows no account, as a probe.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Names {
    account: Option<String>,
    group: Option<String>,
}

impl Names {
    /// The name `of` stands for: the group, or the account's name where the platform has none.
    fn of(&self, of: Identity) -> Option<&str> {
        match of {
            Identity::Account => self.account.as_deref(),
            Identity::Group => self.group.as_deref().or(self.account.as_deref()),
        }
    }
}

fn value(roots: &Roots, names: Option<&Names>, value: &Value) -> Result<String, Failure> {
    match value {
        Value::Identity { prefix, of } => names
            .and_then(|names| names.of(*of))
            .map(|name| format!("{prefix}{name}"))
            .ok_or_else(|| {
                Failure::new(
                    port::FailureKind::Refused,
                    "the account a program runs under is not known here",
                )
            }),
        other => roots.value(other),
    }
}

fn values(roots: &Roots, values: &[Value]) -> Result<Vec<String>, Failure> {
    values_with(roots, None, values)
}

fn values_with(
    roots: &Roots,
    names: Option<&Names>,
    values: &[Value],
) -> Result<Vec<String>, Failure> {
    values.iter().map(|v| value(roots, names, v)).collect()
}

fn environment(roots: &Roots, env: &[(String, Value)]) -> Result<Vec<(String, String)>, Failure> {
    environment_with(roots, None, env)
}

fn environment_with(
    roots: &Roots,
    names: Option<&Names>,
    env: &[(String, Value)],
) -> Result<Vec<(String, String)>, Failure> {
    env.iter()
        .map(|(k, v)| Ok((k.clone(), value(roots, names, v)?)))
        .collect()
}

/// The configuration entries written in `config_dir`, read off the runtime's threads.
async fn entries_of(config_dir: PathBuf) -> Vec<Entry> {
    tokio::task::spawn_blocking(move || entries(&config_dir))
        .await
        .unwrap_or_default()
}

/// The configuration entries written in `config_dir`, by name, each with its role and digest
/// (CLT-plugins-act-through-the-core §10). An unreadable directory holds none.
fn entries(config_dir: &Path) -> Vec<Entry> {
    let roles = crate::platform::storage::entry_roles(config_dir);
    let configuration = crate::platform::storage::config_entries(config_dir)
        .into_iter()
        .filter_map(|path| Some((path.file_name()?.to_string_lossy().into_owned(), None)));
    let supplementary = roles
        .into_iter()
        .filter(|(name, _)| {
            std::fs::symlink_metadata(config_dir.join(name)).is_ok_and(|m| m.is_file())
        })
        .map(|(name, role)| (name, Some(role)));
    let mut entries: Vec<Entry> = configuration
        .chain(supplementary)
        .map(|(name, role)| Entry {
            digest: std::fs::read(config_dir.join(&name))
                .map(|content| {
                    ring::digest::digest(&ring::digest::SHA256, &content)
                        .as_ref()
                        .to_vec()
                })
                .unwrap_or_default(),
            name,
            role,
        })
        .collect();
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    entries
}

/// The host functions of one Supervisor, carried out over its [`Runner`].
struct CoreHost {
    name: String,
    roots: Roots,
    program: PathBuf,
    /// The kind leads its own process group (CLT-plugins-act-through-the-core §32).
    own_process_group: bool,
    /// What the core creates before every spawn (§6).
    ensure_dirs: Vec<PathBuf>,
    /// Where a reported health and the answers the core gives itself go.
    events: EventSender,
    /// What the `Runner` starts the Managed Process on; `None` until the instance starts it.
    spec: Arc<Mutex<Option<ProcessSpec>>>,
    runner: mpsc::Sender<ProcessCommand>,
    /// Whether the `Runner` runs, so that a later start restarts the process on its new spec.
    running: AtomicBool,
    /// The Runner was asked to restart since the last restart input was settled: it answers that
    /// restart itself.
    restart_asked: AtomicBool,
    /// The commands an input stands for, by hash, until the instance asks for them: the
    /// configuration and the span of an apply, and the staged file of a package stay in the core
    /// (CLT-plugins-act-through-the-core §2).
    configs: Mutex<HashMap<Vec<u8>, ProcessCommand>>,
    packages: Mutex<HashMap<Vec<u8>, ProcessCommand>>,
    /// What starts a program the instance runs once: the same as starts the Managed Process
    /// (CLT-service-accounts-sysusers-network §18).
    spawner: Spawner,
    timers: Arc<Timers>,
    /// The account the Supervisor's programs run under and its primary group, asked once
    /// they are answered.
    names: tokio::sync::OnceCell<Names>,
}

impl CoreHost {
    /// The account and its group, asked once they are answered: a first ask the second service
    /// could not answer yet is asked again at the next call.
    async fn names(&self) -> Names {
        if let Some(names) = self.names.get() {
            return names.clone();
        }
        let names = self.ask_names().await;
        if names.account.is_some() {
            let _ = self.names.set(names.clone());
        }
        names
    }

    /// `spec` resolved, with the account and its group written in where it names them.
    async fn resolve_named(&self, spec: &Spec) -> Result<ProcessSpec, Failure> {
        let names = if names_an_identity(spec) {
            Some(self.names().await)
        } else {
            None
        };
        self.resolve(spec, names.as_ref())
    }

    fn resolve(&self, spec: &Spec, names: Option<&Names>) -> Result<ProcessSpec, Failure> {
        let args = values_with(&self.roots, names, &spec.args)?;
        let env = environment_with(&self.roots, names, &spec.env)?;
        let working_dir = spec
            .working_dir
            .as_ref()
            .map(|d| self.roots.path(d))
            .transpose()?;
        debug!(
            supervisor = %self.name,
            program = %self.program.display(),
            args = ?args,
            env = ?env.iter().map(|(key, _)| key.as_str()).collect::<Vec<_>>(),
            "managed process invocation"
        );
        Ok(ProcessSpec {
            program: self.program.clone(),
            args,
            env,
            working_dir,
            own_process_group: self.own_process_group,
            ensure_dirs: self.ensure_dirs.clone(),
        })
    }

    /// What the `Runner` starts the Managed Process on from its next start on.
    fn set(&self, spec: Option<ProcessSpec>) -> Result<(), Failure> {
        *self
            .spec
            .lock()
            .map_err(|_| Failure::from("the process specification is lost"))? = spec;
        Ok(())
    }

    /// Carries out a file operation off the runtime's threads.
    async fn files<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&Roots) -> Result<T, Failure> + Send + 'static,
    ) -> Result<T, Failure> {
        let roots = self.roots.clone();
        tokio::task::spawn_blocking(move || operation(&roots))
            .await
            .map_err(|_| Failure::from("the file operation was cut short"))?
    }

    /// Runs `launch` once through the spawner, within `bound`, and answers how it ended.
    async fn run_once(&self, launch: Launch, what: &str, bound: Duration) -> Result<Ran, Failure> {
        match self.spawner.output_within(&self.name, &launch, bound).await {
            Some(Ok(output)) => Ok(Ran {
                status: output.status.code(),
                stdout: output.stdout,
                stderr: output.stderr,
            }),
            Some(Err(e)) => Err(format!("cannot run {what}: {}", e.kind()).into()),
            None => Err(format!("{what} did not end in time").into()),
        }
    }

    /// The account a program of this Supervisor runs under and its primary group, as that program
    /// itself states them. Windows names no primary group a program drops to.
    async fn ask_names(&self) -> Names {
        #[cfg(unix)]
        {
            let id = PathBuf::from("/usr/bin/id");
            Names {
                account: self.ask(id.clone(), vec!["-un".to_string()]).await,
                group: self.ask(id, vec!["-gn".to_string()]).await,
            }
        }
        #[cfg(windows)]
        {
            let Some(root) = std::env::var_os("SystemRoot") else {
                return Names::default();
            };
            let whoami = PathBuf::from(root).join(r"System32\whoami.exe");
            Names {
                account: self.ask(whoami, Vec::new()).await,
                group: None,
            }
        }
    }

    /// What `program` prints on one line, run once as a program of this Supervisor runs.
    async fn ask(&self, program: PathBuf, args: Vec<String>) -> Option<String> {
        let launch = Launch {
            program,
            args,
            env: Vec::new(),
            endpoint_token: None,
            working_dir: None,
            own_process_group: false,
        };
        let ran = self
            .run_once(launch, "the account query", PROBE_BOUND)
            .await
            .ok()?;
        let name = String::from_utf8_lossy(&ran.stdout).trim().to_string();
        (ran.status == Some(0) && !name.is_empty()).then_some(name)
    }

    async fn send(&self, command: ProcessCommand) -> Result<(), Failure> {
        self.runner
            .send(command)
            .await
            .map_err(|_| Failure::from("the process runner is gone"))
    }

    fn take(
        pending: &Mutex<HashMap<Vec<u8>, ProcessCommand>>,
        hash: &[u8],
        what: &str,
    ) -> Result<ProcessCommand, Failure> {
        pending
            .lock()
            .map_err(|_| Failure::from(format!("the pending {what} are lost")))?
            .remove(hash)
            .ok_or_else(|| {
                Failure::new(
                    port::FailureKind::NotFound,
                    format!("no {what} of hash {} waits", hex::encode(hash)),
                )
            })
    }
}

impl Host for CoreHost {
    fn start(&self, spec: Spec) -> Call<'_, ()> {
        Box::pin(async move {
            self.set(Some(self.resolve_named(&spec).await?))?;
            if self.running.load(Ordering::SeqCst) {
                self.send(ProcessCommand::Restart).await?;
                self.restart_asked.store(true, Ordering::SeqCst);
            }
            Ok(())
        })
    }

    /// A specification the core refuses leaves the apply waiting, and the core answers it with the
    /// reason once the handler has returned ([`Settles::settle`]).
    fn apply_config(&self, hash: Vec<u8>, spec: Option<Spec>) -> Call<'_, ()> {
        Box::pin(async move {
            let resolved = match spec.as_ref() {
                Some(spec) => Some(self.resolve_named(spec).await?),
                None => None,
            };
            let command = Self::take(&self.configs, &hash, "configuration")?;
            self.set(resolved)?;
            self.send(command).await
        })
    }

    fn install(&self, hash: Vec<u8>) -> Call<'_, ()> {
        Box::pin(async move {
            let command = Self::take(&self.packages, &hash, "package")?;
            self.send(command).await
        })
    }

    fn restart(&self) -> Call<'_, ()> {
        Box::pin(async move {
            self.send(ProcessCommand::Restart).await?;
            self.restart_asked.store(true, Ordering::SeqCst);
            Ok(())
        })
    }

    /// The core stopped the Managed Process before the uninstall reached the instance, and
    /// answers it with the handler's outcome once the handler has returned ([`Settles::settle`]),
    /// so the call has nothing left to do (§9).
    fn uninstall(&self) -> Call<'_, ()> {
        Box::pin(async { Ok(()) })
    }

    fn read(&self, file: RootPath) -> Call<'_, Vec<u8>> {
        Box::pin(self.files(move |roots| roots.read(&file)))
    }

    fn write(&self, file: RootPath, contents: Vec<u8>) -> Call<'_, ()> {
        Box::pin(self.files(move |roots| roots.write(&file, &contents)))
    }

    fn rename(&self, from: RootPath, to: RootPath) -> Call<'_, ()> {
        Box::pin(self.files(move |roots| roots.rename(&from, &to)))
    }

    fn remove(&self, file: RootPath) -> Call<'_, ()> {
        Box::pin(self.files(move |roots| roots.remove(&file)))
    }

    fn list(&self, dir: RootPath) -> Call<'_, Vec<(String, EntryKind)>> {
        Box::pin(self.files(move |roots| roots.list(&dir)))
    }

    fn create_dir(&self, dir: RootPath) -> Call<'_, ()> {
        Box::pin(self.files(move |roots| roots.create_dir(&dir)))
    }

    /// The program from the `program` root, through the spawner the Managed Process starts
    /// through: the second service where a process account is registered
    /// (CLT-service-accounts-sysusers-network §18). It is handed no Endpoint token.
    fn run(&self, run: Run) -> Call<'_, Ran> {
        Box::pin(async move {
            let program = self.roots.path(&RootPath {
                root: Root::Program,
                path: run.program.clone(),
            })?;
            let names = if run
                .args
                .iter()
                .chain(run.env.iter().map(|(_, v)| v))
                .any(is_identity)
            {
                Some(self.names().await)
            } else {
                None
            };
            let args = values_with(&self.roots, names.as_ref(), &run.args)?;
            let env = environment_with(&self.roots, names.as_ref(), &run.env)?;
            let working_dir = match &run.working_dir {
                Some(dir) => self.roots.path(dir)?,
                None => self.roots.program.clone(),
            };
            let launch = Launch {
                program,
                args,
                env,
                endpoint_token: None,
                working_dir: Some(working_dir),
                own_process_group: false,
            };
            self.run_once(
                launch,
                &format!("program:{}", run.program),
                run_bound(run.bound_ms),
            )
            .await
        })
    }

    /// The specification every later spawn uses, a watchdog respawn and the start after an
    /// install among them, without starting or stopping anything (CLT-plugins-act-through-the-core
    /// §4).
    fn set_spec(&self, spec: Option<Spec>) -> Call<'_, ()> {
        Box::pin(async move {
            let resolved = match spec.as_ref() {
                Some(spec) => Some(self.resolve_named(spec).await?),
                None => None,
            };
            self.set(resolved)
        })
    }

    fn set_timer(&self, id: u64, after_ms: u64) -> Call<'_, ()> {
        self.timers.set(id, Duration::from_millis(after_ms));
        Box::pin(async { Ok(()) })
    }

    fn cancel_timer(&self, id: u64) -> Call<'_, ()> {
        self.timers.cancel(id);
        Box::pin(async { Ok(()) })
    }

    fn facts(&self) -> Call<'_, Facts> {
        Box::pin(async move {
            let host_name = tokio::task::spawn_blocking(crate::platform::host::qualified_host_name)
                .await
                .ok()
                .flatten();
            let account = self.names().await.account;
            Ok(Facts { host_name, account })
        })
    }

    fn report_health(&self, health: Health) -> Call<'_, ()> {
        Box::pin(async move {
            self.events
                .send(ProcessEvent::Health(hivevm_opamp::proto::ComponentHealth {
                    healthy: health.healthy,
                    status: health.status,
                    last_error: health.last_error,
                    status_time_unix_nano: crate::supervisor::process::now_ns(),
                    ..Default::default()
                }))
                .await;
            Ok(())
        })
    }
}

/// What the core does once the handler has returned from an input: it answers what the instance
/// left unanswered (CLT-plugins-act-through-the-core §5).
trait Settles: Host {
    fn settle<'a>(&'a self, _input: &'a Input, _outcome: &'a Result<(), Failure>) -> Call<'a, ()> {
        Box::pin(async { Ok(()) })
    }
}

impl Settles for CoreHost {
    /// An apply or an install the instance did not hand on is answered as failed, with the
    /// handler's reason, so the Agent leaves `APPLYING`; so is a restart the instance did not ask
    /// the Runner for, so its command leaves `EXECUTING`. An uninstall is answered with the
    /// handler's outcome: an `Err` names what the Plugin left undone (§9).
    fn settle<'a>(&'a self, input: &'a Input, outcome: &'a Result<(), Failure>) -> Call<'a, ()> {
        Box::pin(async move {
            let reason = || match outcome {
                Err(e) => e.reason.clone(),
                Ok(()) => "the Plugin left it unanswered".to_string(),
            };
            // Asked for by this input's handler, whatever the input: a restart is answered by the
            // Runner only where the handler of the restart asked for it.
            let restart_asked = self.restart_asked.swap(false, Ordering::SeqCst);
            match input {
                Input::ApplyConfig { hash, .. } => {
                    if Self::take(&self.configs, hash, "configuration").is_ok() {
                        self.events
                            .send(ProcessEvent::ConfigApplied {
                                hash: hash.clone(),
                                result: Err(reason()),
                            })
                            .await;
                    }
                }
                Input::ApplyPackage { hash, .. } => {
                    if Self::take(&self.packages, hash, "package").is_ok() {
                        self.events
                            .send(ProcessEvent::PackageApplied {
                                hash: hash.clone(),
                                result: Err(reason()),
                            })
                            .await;
                    }
                }
                Input::Restart => {
                    if !restart_asked {
                        self.events
                            .send(ProcessEvent::Restarted {
                                result: Err(reason()),
                            })
                            .await;
                    }
                }
                Input::Uninstall => {
                    self.events
                        .send(ProcessEvent::Uninstalled {
                            result: outcome.clone().map_err(|e| e.reason),
                        })
                        .await;
                }
                _ => {}
            }
            Ok(())
        })
    }
}

/// Turns the core's commands into the instance's inputs, keeping what an input stands for in the
/// host. A shutdown goes to the `Runner` directly: stopping is the core's, not a Plugin's.
///
/// An uninstall stops the Managed Process first, by the `Runner`'s bounded stop, and only then
/// reaches the instance (CLT-plugins-act-through-the-core §9).
///
/// It holds the core's command channel until the `Runner` has exited, stopped or shut down, or
/// was never started, and on an uninstall until the instance's driver has answered it and ended:
/// the core reads the channel closing as the adapter's exit, after the uninstall's answer.
async fn front(
    mut commands: mpsc::Receiver<ProcessCommand>,
    host: Arc<CoreHost>,
    inputs: mpsc::Sender<Input>,
) {
    loop {
        let command = tokio::select! {
            command = commands.recv() => match command {
                Some(command) => command,
                None => return,
            },
            () = host.runner.closed() => return,
        };
        let input = match command {
            ProcessCommand::ApplyConfig { config, span } => {
                let hash = config.config_hash.clone();
                if let Ok(mut pending) = host.configs.lock() {
                    pending.insert(hash.clone(), ProcessCommand::ApplyConfig { config, span });
                }
                Input::ApplyConfig {
                    hash,
                    entries: entries_of(host.roots.config.clone()).await,
                }
            }
            ProcessCommand::ApplyPackage {
                staged,
                version,
                hash,
                span,
            } => {
                if let Ok(mut pending) = host.packages.lock() {
                    pending.insert(
                        hash.clone(),
                        ProcessCommand::ApplyPackage {
                            staged,
                            version: version.clone(),
                            hash: hash.clone(),
                            span,
                        },
                    );
                }
                Input::ApplyPackage { version, hash }
            }
            ProcessCommand::Restart => Input::Restart,
            // The core deletes the package; the Plugin is not told, and keeps running
            // (PKG-uninstall-explicit-until-put-back §9).
            ProcessCommand::RemovePackage => {
                if host
                    .runner
                    .send(ProcessCommand::RemovePackage)
                    .await
                    .is_err()
                {
                    return;
                }
                continue;
            }
            ProcessCommand::Uninstall => {
                let _ = host.runner.send(ProcessCommand::Shutdown).await;
                host.runner.closed().await;
                if inputs.send(Input::Uninstall).await.is_ok() {
                    inputs.closed().await;
                }
                return;
            }
            ProcessCommand::Shutdown => {
                let _ = host.runner.send(ProcessCommand::Shutdown).await;
                host.runner.closed().await;
                return;
            }
        };
        if inputs.send(input).await.is_err() {
            return;
        }
    }
}

/// What feeds an instance after its start: the inputs of the core's commands and the timers it
/// set.
struct Fed {
    /// The `config` root, whose entries the start carries.
    config: PathBuf,
    inputs: mpsc::Receiver<Input>,
    timers: Arc<Timers>,
    fired: mpsc::UnboundedReceiver<Fired>,
}

/// Feeds `instance` its inputs, one at a time: the start first, on the entries written, then
/// `started`, then each input once the call before it has returned and the core has settled it
/// (CLT-plugins-act-through-the-core §1). A shutdown cancels the call in progress; the `Runner`
/// stops the Managed Process on the same signal.
async fn drive<H: Settles + 'static>(
    mut instance: Box<dyn Instance>,
    host: Arc<H>,
    started: impl FnOnce() + Send,
    fed: Fed,
    mut shutdown: Shutdown,
) {
    let Fed {
        config,
        mut inputs,
        timers,
        mut fired,
    } = fed;
    let first = Input::Start {
        entries: entries_of(config).await,
        now_unix_secs: now_unix_secs(),
    };
    let outcome = tokio::select! {
        outcome = instance.handle(first, &*host) => outcome,
        () = shutdown.requested() => return,
    };
    if let Err(e) = outcome {
        warn!(error = %e, "the Plugin could not start its Managed Process");
    }
    started();
    loop {
        let input = tokio::select! {
            input = inputs.recv() => match input {
                Some(input) => input,
                None => return,
            },
            Some(timer) = fired.recv() => {
                if !timers.take(timer) {
                    continue;
                }
                Input::Timer {
                    id: timer.0,
                    now_unix_secs: now_unix_secs(),
                }
            }
            () = shutdown.requested() => return,
        };
        let last = input == Input::Uninstall;
        let outcome = tokio::select! {
            outcome = instance.handle(input.clone(), &*host) => outcome,
            () = shutdown.requested() => return,
        };
        if let Err(e) = &outcome {
            warn!(error = %e, "the Plugin's host function failed");
        }
        if let Err(e) = host.settle(&input, &outcome).await {
            warn!(error = %e, "the core could not settle an input the Plugin left");
        }
        if last {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shutdown::shutdown_channel;
    use crate::supervisor::port::Process;
    use std::time::Duration;
    use tokio::sync::Notify;

    /// A host that does nothing and answers every call.
    struct Idle;

    impl Host for Idle {
        fn start(&self, _spec: Spec) -> Call<'_, ()> {
            Box::pin(async { Ok(()) })
        }
        fn apply_config(&self, _hash: Vec<u8>, _spec: Option<Spec>) -> Call<'_, ()> {
            Box::pin(async { Ok(()) })
        }
        fn install(&self, _hash: Vec<u8>) -> Call<'_, ()> {
            Box::pin(async { Ok(()) })
        }
        fn restart(&self) -> Call<'_, ()> {
            Box::pin(async { Ok(()) })
        }
        fn uninstall(&self) -> Call<'_, ()> {
            Box::pin(async { Ok(()) })
        }
    }

    /// A manifest hands its program the Endpoint token unless it declares a program that never
    /// connects to its Endpoint; then the Runner is handed an empty token, which it does not set.
    /// Verifies: CLT-modes-and-gateway-bounds
    #[test]
    fn a_manifest_that_declares_no_connection_hands_no_token() {
        let token = crate::platform::locked::Locked::new(
            crate::platform::locked::SecretKind::EndpointToken,
            "the token".to_string(),
        );
        let connects = port::Manifest::of("kind", "command");
        assert_eq!(handed_token(&connects, &token).as_str(), "the token");
        let silent = port::Manifest {
            endpoint_token: false,
            ..connects
        };
        assert!(handed_token(&silent, &token).is_empty());
    }

    impl Settles for Idle {}

    /// An instance that records each input it handles, and holds a restart until `gate` opens.
    struct Recording {
        log: Arc<Mutex<Vec<String>>>,
        gate: Arc<Notify>,
        /// Told once a restart has begun.
        begun: Arc<Notify>,
    }

    impl Instance for Recording {
        fn process(&self) -> Process {
            Process::default()
        }
        fn spec(&self, _entries: &[Entry]) -> Option<Spec> {
            None
        }
        fn handle<'a>(&'a mut self, input: Input, _host: &'a dyn Host) -> Call<'a, ()> {
            Box::pin(async move {
                let push = |s: &str| self.log.lock().expect("log").push(s.to_string());
                match input {
                    Input::Restart => {
                        push("restart begins");
                        self.begun.notify_one();
                        self.gate.notified().await;
                        push("restart ends");
                    }
                    Input::Start { .. } => push("Start"),
                    other => push(&format!("{other:?}")),
                }
                Ok(())
            })
        }
    }

    fn fed(inputs: mpsc::Receiver<Input>) -> Fed {
        let (timers, fired) = Timers::new();
        Fed {
            config: PathBuf::from("no-config-here"),
            inputs,
            timers,
            fired,
        }
    }

    /// What a [`Recording`] has handled, in order.
    type Log = Arc<Mutex<Vec<String>>>;

    /// A recording instance, its log, its gate, and what tells that a restart has begun.
    fn recording() -> (Recording, Log, Arc<Notify>, Arc<Notify>) {
        let log = Arc::new(Mutex::new(Vec::new()));
        let gate = Arc::new(Notify::new());
        let begun = Arc::new(Notify::new());
        (
            Recording {
                log: Arc::clone(&log),
                gate: Arc::clone(&gate),
                begun: Arc::clone(&begun),
            },
            log,
            gate,
            begun,
        )
    }

    /// The core calls the handler with one input at a time: an input that arrives during a call
    /// waits until that call has returned.
    /// Verifies: CLT-plugins-act-through-the-core
    #[tokio::test]
    async fn the_handler_is_never_called_twice_at_once() {
        let (instance, log, gate, begun) = recording();
        let (_stop, shutdown) = shutdown_channel();
        let (to_instance, inputs) = mpsc::channel(4);
        let driven = tokio::spawn(drive(
            Box::new(instance),
            Arc::new(Idle),
            || {},
            fed(inputs),
            shutdown,
        ));
        to_instance.send(Input::Restart).await.expect("send");
        to_instance.send(Input::Uninstall).await.expect("send");
        tokio::time::timeout(Duration::from_secs(30), begun.notified())
            .await
            .expect("the restart is handled");
        // timed: the uninstall must not be handled; nothing signals what does not happen.
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(
            *log.lock().expect("log"),
            vec!["Start".to_string(), "restart begins".to_string()],
            "the uninstall waits while the restart is handled"
        );
        gate.notify_one();
        tokio::time::timeout(Duration::from_secs(5), driven)
            .await
            .expect("the uninstall ends the instance")
            .expect("the task");
        assert_eq!(
            *log.lock().expect("log"),
            vec!["Start", "restart begins", "restart ends", "Uninstall"]
        );
    }

    /// A shutdown cancels the call in progress, so a handler that never returns does not hold up
    /// the Client's stop.
    /// Verifies: CLT-plugins-act-through-the-core
    #[tokio::test]
    async fn a_shutdown_cancels_the_handler_in_progress() {
        let (instance, log, _gate, _begun) = recording();
        let (stop, shutdown) = shutdown_channel();
        let (to_instance, inputs) = mpsc::channel(4);
        let driven = tokio::spawn(drive(
            Box::new(instance),
            Arc::new(Idle),
            || {},
            fed(inputs),
            shutdown,
        ));
        to_instance.send(Input::Restart).await.expect("send");
        // The restart's call has begun, and holds at its gate, before the shutdown fires.
        // timed: the waiter's own deadline, which only a defect reaches
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        while log.lock().expect("log").len() < 2 {
            assert!(
                tokio::time::Instant::now() < deadline,
                "the restart's call began"
            );
            // timed: a poll of the log, not a wait for the call
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let _ = stop.send(true);
        tokio::time::timeout(Duration::from_secs(5), driven)
            .await
            .expect("the shutdown cancels the handler")
            .expect("the task");
        assert_eq!(
            *log.lock().expect("log"),
            vec!["Start".to_string(), "restart begins".to_string()]
        );
    }

    /// The core hands an instance every written entry, by name, with its role and digest, and
    /// none of its own bookkeeping.
    #[test]
    fn the_entries_carry_name_role_and_digest() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert!(entries(dir.path()).is_empty(), "no configuration yet");
        std::fs::write(dir.path().join("b"), b"service: {}\n").expect("write");
        std::fs::write(dir.path().join("a"), b"x").expect("write");
        std::fs::write(dir.path().join("ca"), b"pem").expect("write");
        std::fs::write(
            dir.path()
                .join(crate::platform::storage::SUPPLEMENTARY_FILE),
            "ca\tcertificate\n",
        )
        .expect("write");
        let found = entries(dir.path());
        let named: Vec<(&str, Option<&str>)> = found
            .iter()
            .map(|e| (e.name.as_str(), e.role.as_deref()))
            .collect();
        assert_eq!(
            named,
            vec![("a", None), ("b", None), ("ca", Some("certificate"))]
        );
        assert_eq!(
            found[0].digest,
            ring::digest::digest(&ring::digest::SHA256, b"x")
                .as_ref()
                .to_vec()
        );
    }

    /// A Supervisor's roots in a temporary directory, its `config/` and `program/` made.
    #[cfg(unix)]
    fn made_roots(dir: &Path) -> Roots {
        let supervisor_dir = dir.join("agent");
        std::fs::create_dir_all(supervisor_dir.join("config")).expect("config");
        std::fs::create_dir_all(supervisor_dir.join("program")).expect("program");
        Roots {
            config: supervisor_dir.join("config"),
            program: supervisor_dir.join("program"),
            data: supervisor_dir.join(DATA_DIR),
            state: supervisor_dir.join(STATE_DIR),
            supervisor_dir,
            group: None,
        }
    }

    #[cfg(unix)]
    fn core_host(roots: Roots, spawner: Spawner) -> CoreHost {
        wired(roots, spawner).0
    }

    /// A core host whose commands to the `Runner` and whose events the test reads.
    fn wired(
        roots: Roots,
        spawner: Spawner,
    ) -> (
        CoreHost,
        mpsc::Receiver<ProcessCommand>,
        mpsc::Receiver<(usize, ProcessEvent)>,
    ) {
        let (runner, commands) = mpsc::channel(4);
        let (timers, _fired) = Timers::new();
        let (events, reported) = mpsc::channel(4);
        let host = CoreHost {
            name: "agent".to_string(),
            program: roots.program.join("agent"),
            roots,
            own_process_group: false,
            ensure_dirs: Vec::new(),
            events: EventSender::new(0, events),
            spec: Arc::new(Mutex::new(None)),
            runner,
            running: AtomicBool::new(false),
            restart_asked: AtomicBool::new(false),
            configs: Mutex::new(HashMap::new()),
            packages: Mutex::new(HashMap::new()),
            spawner,
            timers,
            names: tokio::sync::OnceCell::new(),
        };
        (host, commands, reported)
    }

    /// Roots that name directories nobody made, for what touches no file.
    fn unmade() -> Roots {
        let supervisor_dir = PathBuf::from("no-such-supervisor");
        Roots {
            config: supervisor_dir.join("config"),
            program: supervisor_dir.join("program"),
            data: supervisor_dir.join(DATA_DIR),
            state: supervisor_dir.join(STATE_DIR),
            supervisor_dir,
            group: None,
        }
    }

    fn apply(hash: &[u8]) -> ProcessCommand {
        ProcessCommand::ApplyConfig {
            config: hivevm_opamp::proto::AgentRemoteConfig {
                config_hash: hash.to_vec(),
                ..Default::default()
            },
            span: tracing::Span::none(),
        }
    }

    /// An apply the instance leaves unanswered, or answers with a specification the core refuses,
    /// is answered as failed by the core, so the Agent does not stay `APPLYING`; one the instance
    /// handed on is not answered twice.
    /// Verifies: CLT-plugins-act-through-the-core
    #[tokio::test]
    async fn the_core_answers_an_apply_the_plugin_left() {
        let (host, mut commands, mut reported) = wired(unmade(), Spawner::Local);
        for hash in [[1u8], [2], [3]] {
            host.configs
                .lock()
                .expect("configs")
                .insert(hash.to_vec(), apply(&hash));
        }
        let left = Input::ApplyConfig {
            hash: vec![1],
            entries: Vec::new(),
        };
        host.settle(&left, &Ok(())).await.expect("settled");
        let refused = host
            .apply_config(
                vec![2],
                Some(Spec {
                    args: vec![Value::Rooted(RootPath {
                        root: Root::Config,
                        path: "../x".to_string(),
                    })],
                    ..Spec::default()
                }),
            )
            .await;
        assert!(refused.is_err(), "the path leaves its root");
        let input = Input::ApplyConfig {
            hash: vec![2],
            entries: Vec::new(),
        };
        host.settle(&input, &refused).await.expect("settled");
        host.apply_config(vec![3], None).await.expect("handed on");
        let input = Input::ApplyConfig {
            hash: vec![3],
            entries: Vec::new(),
        };
        host.settle(&input, &Ok(())).await.expect("settled");
        let mut answers = Vec::new();
        while let Ok((_, event)) = reported.try_recv() {
            if let ProcessEvent::ConfigApplied { hash, result } = event {
                answers.push((hash, result.is_err()));
            }
        }
        assert_eq!(answers, vec![(vec![1], true), (vec![2], true)]);
        assert!(
            matches!(commands.try_recv(), Ok(ProcessCommand::ApplyConfig { .. })),
            "the apply handed on reaches the Runner"
        );
    }

    /// A restart the instance did not ask the Runner for is answered as failed, with the
    /// handler's reason; one it asked for is the Runner's to answer.
    /// Verifies: CLT-plugins-act-through-the-core
    #[tokio::test]
    async fn a_restart_the_plugin_did_not_hand_on_is_answered_as_failed() {
        let (host, mut commands, mut reported) = wired(unmade(), Spawner::Local);
        host.settle(&Input::Restart, &Err("no restart here".into()))
            .await
            .expect("settled");
        host.settle(&Input::Restart, &Ok(()))
            .await
            .expect("settled");
        host.restart().await.expect("handed on");
        host.settle(&Input::Restart, &Ok(()))
            .await
            .expect("settled");
        let mut answers = Vec::new();
        while let Ok((_, event)) = reported.try_recv() {
            if let ProcessEvent::Restarted { result } = event {
                answers.push(result);
            }
        }
        assert_eq!(
            answers,
            vec![
                Err("no restart here".to_string()),
                Err("the Plugin left it unanswered".to_string())
            ]
        );
        assert!(
            matches!(commands.try_recv(), Ok(ProcessCommand::Restart)),
            "the restart handed on reaches the Runner"
        );

        // A restart asked of a Runner that is gone is the handler's failure, and answered so.
        drop(commands);
        let gone = host.restart().await;
        let Err(failure) = &gone else {
            panic!("a Runner that is gone takes no restart");
        };
        assert_eq!(failure.reason, "the process runner is gone");
        host.settle(&Input::Restart, &gone).await.expect("settled");
        assert!(matches!(
            reported.try_recv(),
            Ok((_, ProcessEvent::Restarted { result: Err(reason) })) if reason == "the process runner is gone"
        ));
    }

    /// The core stops the process on an uninstall before the instance receives it, whatever the
    /// Plugin then does, answers the uninstall with the handler's outcome, and ends its channel
    /// only after that answer (§9).
    /// Verifies: CLT-plugins-act-through-the-core
    #[tokio::test]
    async fn the_core_stops_the_process_on_an_uninstall_the_plugin_left() {
        let (host, mut runner, mut reported) = wired(unmade(), Spawner::Local);
        let host = Arc::new(host);
        let (core, command_rx) = mpsc::channel(4);
        let (to_instance, mut inputs) = mpsc::channel(4);
        let fronted = tokio::spawn(front(command_rx, Arc::clone(&host), to_instance));
        core.send(ProcessCommand::Uninstall).await.expect("send");
        assert!(
            matches!(runner.recv().await, Some(ProcessCommand::Shutdown)),
            "the Runner is stopped first"
        );
        assert!(
            inputs.try_recv().is_err(),
            "nothing reaches the instance while the process runs"
        );
        drop(runner);
        assert_eq!(inputs.recv().await, Some(Input::Uninstall));
        assert!(!core.is_closed(), "the channel waits for the answer");
        host.settle(&Input::Uninstall, &Err("left x".into()))
            .await
            .expect("settled");
        let Ok((_, ProcessEvent::Uninstalled { result })) = reported.try_recv() else {
            panic!("an answer");
        };
        assert_eq!(result, Err("left x".to_string()));
        drop(inputs);
        fronted.await.expect("front ends");
        assert!(core.is_closed(), "the adapter's exit follows the answer");
        host.settle(&Input::Uninstall, &Ok(()))
            .await
            .expect("settled");
        assert!(matches!(
            reported.try_recv(),
            Ok((_, ProcessEvent::Uninstalled { result: Ok(()) }))
        ));
    }

    /// A health a Plugin reports is the Supervisor's Agent's health.
    /// Verifies: CLT-plugins-act-through-the-core
    #[tokio::test]
    async fn a_reported_health_reaches_the_agent() {
        let (host, _commands, mut reported) = wired(unmade(), Spawner::Local);
        host.report_health(Health {
            healthy: false,
            status: "awaiting the certificate".to_string(),
            last_error: "the parent is down".to_string(),
        })
        .await
        .expect("reported");
        let Ok((_, ProcessEvent::Health(health))) = reported.try_recv() else {
            panic!("a health event");
        };
        assert!(!health.healthy);
        assert_eq!(health.status, "awaiting the certificate");
        assert_eq!(health.last_error, "the parent is down");
    }

    /// A host function the host does not carry out fails as `Unsupported`, which a Plugin tells
    /// from a refusal and from a missing file (CLT-plugins-act-through-the-core §4).
    /// Verifies: CLT-plugins-act-through-the-core
    #[tokio::test]
    async fn a_function_the_host_does_not_carry_out_is_unsupported() {
        let failed = Idle
            .read(RootPath {
                root: Root::State,
                path: "x".to_string(),
            })
            .await
            .expect_err("Idle carries out no read");
        assert_eq!(failed.kind, port::FailureKind::Unsupported);
        assert!(failed.reason.contains("read"), "{failed}");
    }

    /// The manifest's process group and data directories reach every specification the core
    /// starts; a data directory that would leave its root fails the start.
    /// Verifies: CLT-plugins-act-through-the-core
    #[test]
    fn the_manifest_reaches_the_process_specification() {
        let roots = unmade();
        let dirs = data_dirs(&roots, &["log", "lib/state"]).expect("dirs");
        assert_eq!(
            dirs,
            vec![roots.data.join("log"), roots.data.join("lib").join("state"),]
        );
        assert_eq!(
            data_dirs(&roots, &[]),
            Ok(Vec::new()),
            "none named, none made"
        );
        assert!(data_dirs(&roots, &["../x"]).is_err());
        let (mut host, _commands, _reported) = wired(roots, Spawner::Local);
        host.own_process_group = true;
        host.ensure_dirs.clone_from(&dirs);
        let spec = host.resolve(&Spec::default(), None).expect("resolved");
        assert!(spec.own_process_group);
        assert_eq!(spec.ensure_dirs, dirs);
    }

    /// A probe's path in the `program` root names the live program for the version probe and the
    /// staged one for the preflight (CLT-plugins-act-through-the-core §34).
    /// Verifies: CLT-plugins-act-through-the-core
    #[test]
    fn a_probe_asks_the_live_program_and_the_preflight_the_staged_one() {
        let roots = unmade();
        let probe = Probe {
            args: vec![
                Value::Rooted(RootPath {
                    root: Root::Program,
                    path: "lib".to_string(),
                }),
                Value::Text("--version".to_string()),
            ],
            env: vec![(
                "LD_LIBRARY_PATH".to_string(),
                Value::Rooted(RootPath {
                    root: Root::Program,
                    path: "lib".to_string(),
                }),
            )],
            working_dir: Some(RootPath {
                root: Root::Program,
                path: String::new(),
            }),
        };
        let live = roots.program.join("lib").to_string_lossy().into_owned();
        assert_eq!(
            probe_parts(&roots, &probe),
            Ok((
                vec![live.clone(), "--version".to_string()],
                vec![("LD_LIBRARY_PATH".to_string(), live)],
                Some(roots.program.clone()),
            ))
        );
        let staged = PathBuf::from(STAGED);
        let in_staged = staged.join("lib").to_string_lossy().into_owned();
        assert_eq!(
            probe_parts(&roots.with_program(staged.clone()), &probe),
            Ok((
                vec![in_staged.clone(), "--version".to_string()],
                vec![("LD_LIBRARY_PATH".to_string(), in_staged)],
                Some(staged),
            ))
        );
    }

    /// The second service, run in this process on a socket in `dir` under this test's own uid,
    /// and the spawner that starts programs through it.
    #[cfg(unix)]
    async fn second_service(
        dir: &Path,
    ) -> (
        Spawner,
        tokio::sync::oneshot::Sender<()>,
        tokio::task::JoinHandle<crate::supervisor::channel::Served>,
    ) {
        use crate::supervisor::channel::{bind, serve, Channel, ServiceProcess};
        let socket = dir.join("agents.sock");
        let listener = bind(&socket).expect("bind");
        // SAFETY: getuid(2) cannot fail and touches no memory.
        let uid = unsafe { libc::getuid() };
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let service = tokio::spawn(serve(listener, uid, || false, async {
            let _ = stopped.await;
        }));
        let channel = Channel::connect(
            &socket,
            uid,
            ServiceProcess::named(|| Ok(Some(std::process::id()))),
        )
        .await
        .expect("connect");
        (Spawner::Channel(channel), stop, service)
    }

    /// A program a Plugin runs once comes from its `program` root, starts in that root, and
    /// answers with its exit status and output, the same through the Client and through the
    /// second service; a program outside the root is refused.
    #[cfg(unix)]
    async fn a_program_runs_once(spawner: Spawner, dir: &Path) {
        use std::os::unix::fs::PermissionsExt as _;
        let roots = made_roots(dir);
        let tool = roots.program.join("tool");
        std::fs::write(
            &tool,
            "#!/bin/sh\necho \"ran $1 in $(pwd)\"\necho err >&2\nexit 3\n",
        )
        .expect("tool");
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).expect("mode");
        let root = std::fs::canonicalize(&roots.program).expect("root");
        let host = core_host(roots, spawner);
        let ran = host
            .run(Run {
                program: "tool".to_string(),
                args: vec![port::Value::Text("x".to_string())],
                ..Run::default()
            })
            .await
            .expect("ran");
        assert_eq!(ran.status, Some(3));
        assert_eq!(
            String::from_utf8_lossy(&ran.stdout),
            format!("ran x in {}\n", root.display())
        );
        assert_eq!(String::from_utf8_lossy(&ran.stderr), "err\n");
        let outside = host
            .run(Run {
                program: "../../bin/sh".to_string(),
                ..Run::default()
            })
            .await;
        assert!(outside.is_err(), "a program outside its root is refused");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_program_runs_once_through_the_client() {
        let dir = tempfile::tempdir().expect("tempdir");
        a_program_runs_once(Spawner::Local, dir.path()).await;
    }

    /// Where a process account is registered, a program a Plugin runs goes through the second
    /// service, as the Managed Process does (CLT-service-accounts-sysusers-network §18): once the
    /// service is gone, the program does not run, where the Client could start it itself.
    /// Verifies: CLT-plugins-act-through-the-core
    #[cfg(unix)]
    #[tokio::test]
    async fn a_program_a_plugin_runs_goes_through_the_second_service() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (spawner, stop, service) = second_service(dir.path()).await;
        a_program_runs_once(spawner.clone(), dir.path()).await;
        let _ = stop.send(());
        tokio::time::timeout(Duration::from_secs(10), service)
            .await
            .expect("the service stops")
            .expect("the service task");
        let host = core_host(made_roots(dir.path()), spawner);
        let ran = host
            .run(Run {
                program: "tool".to_string(),
                ..Run::default()
            })
            .await;
        assert!(
            ran.is_err(),
            "without the second service nothing runs: {ran:?}"
        );
    }

    /// The host facts name the host and the account a program runs under, as that program states
    /// it.
    /// Verifies: CLT-plugins-act-through-the-core
    #[cfg(unix)]
    #[tokio::test]
    async fn the_facts_name_the_host_and_the_account() {
        let dir = tempfile::tempdir().expect("tempdir");
        let expected = std::process::Command::new("/usr/bin/id")
            .arg("-un")
            .output()
            .expect("id");
        let expected = String::from_utf8_lossy(&expected.stdout).trim().to_string();
        let (spawner, _stop, service) = second_service(dir.path()).await;
        for spawner in [Spawner::Local, spawner] {
            let host = core_host(made_roots(dir.path()), spawner);
            let facts = host.facts().await.expect("facts");
            assert!(facts.host_name.is_some_and(|n| !n.is_empty()));
            assert_eq!(facts.account.as_deref(), Some(expected.as_str()));
        }
        service.abort();
    }

    /// A host whose timers are the instance's, and which answers every other call.
    struct Timed(Arc<Timers>);

    impl Host for Timed {
        fn start(&self, _spec: Spec) -> Call<'_, ()> {
            Box::pin(async { Ok(()) })
        }
        fn apply_config(&self, _hash: Vec<u8>, _spec: Option<Spec>) -> Call<'_, ()> {
            Box::pin(async { Ok(()) })
        }
        fn install(&self, _hash: Vec<u8>) -> Call<'_, ()> {
            Box::pin(async { Ok(()) })
        }
        fn restart(&self) -> Call<'_, ()> {
            Box::pin(async { Ok(()) })
        }
        fn uninstall(&self) -> Call<'_, ()> {
            Box::pin(async { Ok(()) })
        }
        fn set_timer(&self, id: u64, after_ms: u64) -> Call<'_, ()> {
            self.0.set(id, Duration::from_millis(after_ms));
            Box::pin(async { Ok(()) })
        }
        fn cancel_timer(&self, id: u64) -> Call<'_, ()> {
            self.0.cancel(id);
            Box::pin(async { Ok(()) })
        }
    }

    impl Settles for Timed {}

    /// An instance that sets three timers at its start and cancels two of them, one after it has
    /// fired, and records each timer that arrives.
    struct Timing(Arc<Mutex<Vec<u64>>>);

    impl Instance for Timing {
        fn process(&self) -> Process {
            Process::default()
        }
        fn spec(&self, _entries: &[Entry]) -> Option<Spec> {
            None
        }
        fn handle<'a>(&'a mut self, input: Input, host: &'a dyn Host) -> Call<'a, ()> {
            Box::pin(async move {
                match input {
                    Input::Start { .. } => {
                        host.set_timer(1, 20).await?;
                        host.set_timer(2, 20).await?;
                        host.set_timer(3, 0).await?;
                        host.cancel_timer(2).await?;
                        // Timer 3 fires while this call runs, and waits for it to return.
                        // timed: a call that outlasts timer 3's firing, which nothing signals.
                        tokio::time::sleep(Duration::from_millis(50)).await;
                        host.cancel_timer(3).await?;
                    }
                    Input::Timer { id, .. } => self.0.lock().expect("log").push(id),
                    _ => {}
                }
                Ok(())
            })
        }
    }

    /// A timer arrives as an input; a cancelled one never does, even one that fired already.
    /// Verifies: CLT-plugins-act-through-the-core
    #[tokio::test]
    async fn a_timer_arrives_as_an_input_and_a_cancelled_one_never() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let (timers, fired) = Timers::new();
        let (_stop, shutdown) = shutdown_channel();
        let (_to_instance, inputs) = mpsc::channel(4);
        let driven = tokio::spawn(drive(
            Box::new(Timing(Arc::clone(&log))),
            Arc::new(Timed(Arc::clone(&timers))),
            || {},
            Fed {
                config: PathBuf::from("no-config-here"),
                inputs,
                timers,
                fired,
            },
            shutdown,
        ));
        // Timer 1 fires 20 ms after the start's 50 ms call, and a cancelled one would as well.
        // timed: nothing signals that a cancelled timer stays away; 300 ms lets each arrive.
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(*log.lock().expect("log"), vec![1]);
        driven.abort();
    }

    /// An instance that records the time each start and timer carries, and sets one timer at its
    /// start.
    struct Clocked(Arc<Mutex<Vec<(&'static str, u64)>>>);

    impl Instance for Clocked {
        fn process(&self) -> Process {
            Process::default()
        }
        fn spec(&self, _entries: &[Entry]) -> Option<Spec> {
            None
        }
        fn handle<'a>(&'a mut self, input: Input, host: &'a dyn Host) -> Call<'a, ()> {
            Box::pin(async move {
                match input {
                    Input::Start { now_unix_secs, .. } => {
                        self.0.lock().expect("log").push(("start", now_unix_secs));
                        host.set_timer(1, 0).await?;
                    }
                    Input::Timer { now_unix_secs, .. } => {
                        self.0.lock().expect("log").push(("timer", now_unix_secs));
                    }
                    _ => {}
                }
                Ok(())
            })
        }
    }

    /// The start and a timer carry the time now, so a Plugin weighs a date without a clock of its
    /// own.
    /// Verifies: CLT-plugins-act-through-the-core
    #[tokio::test]
    async fn a_start_and_a_timer_carry_the_time() {
        let before = now_unix_secs();
        let log = Arc::new(Mutex::new(Vec::new()));
        let (timers, fired) = Timers::new();
        let (_stop, shutdown) = shutdown_channel();
        let (_to_instance, inputs) = mpsc::channel(4);
        let driven = tokio::spawn(drive(
            Box::new(Clocked(Arc::clone(&log))),
            Arc::new(Timed(Arc::clone(&timers))),
            || {},
            Fed {
                config: PathBuf::from("no-config-here"),
                inputs,
                timers,
                fired,
            },
            shutdown,
        ));
        // timed: the timer is set to 0 ms; this is the waiter's own deadline.
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while log.lock().expect("log").len() < 2 {
            assert!(std::time::Instant::now() < deadline, "the timer arrives");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let after = now_unix_secs();
        let log = log.lock().expect("log").clone();
        assert_eq!(
            log.iter().map(|(what, _)| *what).collect::<Vec<_>>(),
            ["start", "timer"]
        );
        assert!(
            log.iter().all(|(_, at)| (before..=after).contains(at)),
            "{log:?} within {before}..={after}"
        );
        driven.abort();
    }

    /// A value naming the account or its group is written in by the core when it starts a
    /// program; a probe, which starts none on the account, refuses it.
    /// Verifies: CLT-plugins-act-through-the-core
    #[cfg(unix)]
    #[tokio::test]
    async fn an_account_value_is_written_in_by_the_core() {
        let dir = tempfile::tempdir().expect("tempdir");
        let id = |flag: &str| {
            let out = std::process::Command::new("/usr/bin/id")
                .arg(flag)
                .output()
                .expect("id");
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };
        let roots = made_roots(dir.path());
        let identity = |prefix: &str, of| Value::Identity {
            prefix: prefix.to_string(),
            of,
        };
        let spec = Spec {
            args: vec![
                identity("RunAsUser=", Identity::Account),
                identity("RunAsGroup=", Identity::Group),
            ],
            ..Spec::default()
        };
        let host = core_host(roots.clone(), Spawner::Local);
        host.start(spec).await.expect("started");
        let set = host.spec.lock().expect("spec").clone().expect("a spec");
        assert_eq!(
            set.args,
            [
                format!("RunAsUser={}", id("-un")),
                format!("RunAsGroup={}", id("-gn"))
            ]
        );
        let probe = Probe {
            args: vec![identity("RunAsUser=", Identity::Account)],
            ..Probe::default()
        };
        assert!(
            probe_parts(&roots, &probe).is_err(),
            "a probe names no account"
        );
        assert_eq!(
            Names {
                account: Some("svc".to_string()),
                group: None,
            }
            .of(Identity::Group),
            Some("svc"),
            "without a group the account's name stands in"
        );
    }

    /// A replaced specification is the one every later spawn uses, and the replacement starts and
    /// stops nothing; none holds every spawn.
    /// Verifies: CLT-plugins-act-through-the-core
    #[tokio::test]
    async fn a_replaced_specification_holds_every_later_spawn() {
        let (host, mut commands, _reported) = wired(unmade(), Spawner::Local);
        host.running.store(true, Ordering::SeqCst);
        let spec = Spec {
            args: vec![Value::Text("held".to_string())],
            ..Spec::default()
        };
        host.set_spec(Some(spec)).await.expect("replaced");
        let set = host.spec.lock().expect("spec").clone().expect("a spec");
        assert_eq!(set.args, ["held"]);
        assert!(
            commands.try_recv().is_err(),
            "nothing is started or stopped"
        );
        host.set_spec(None).await.expect("held");
        assert!(host.spec.lock().expect("spec").is_none());
        assert!(
            commands.try_recv().is_err(),
            "nothing is started or stopped"
        );
    }

    /// A run is bounded as it names, within the core's cap, and by default where it names none; a
    /// program that outlives its bound fails the call.
    /// Verifies: CLT-plugins-act-through-the-core
    #[cfg(unix)]
    #[tokio::test]
    async fn a_run_is_bounded_as_it_names_within_the_cap() {
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(
            run_bound(None),
            Duration::from_millis(port::RUN_BOUND_DEFAULT_MS)
        );
        assert_eq!(run_bound(Some(30_000)), Duration::from_secs(30));
        assert_eq!(
            run_bound(Some(u64::MAX)),
            Duration::from_millis(port::RUN_BOUND_CAP_MS)
        );
        let dir = tempfile::tempdir().expect("tempdir");
        let roots = made_roots(dir.path());
        let slow = roots.program.join("slow");
        std::fs::write(
            &slow,
            "#!/bin/sh
sleep 2
",
        )
        .expect("slow");
        std::fs::set_permissions(&slow, std::fs::Permissions::from_mode(0o755)).expect("mode");
        let host = core_host(roots, Spawner::Local);
        let cut = host
            .run(Run {
                program: "slow".to_string(),
                bound_ms: Some(100),
                ..Run::default()
            })
            .await;
        assert!(cut.is_err(), "it outlived its bound: {cut:?}");
    }
}
