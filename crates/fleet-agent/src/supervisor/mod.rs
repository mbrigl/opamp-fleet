//! The supervision domain (CLT-plugins-act-through-the-core): builds the Agents the
//! [`Engine`](crate::engine) carries.
//!
//! With `[[supervisor]]` blocks configured, each becomes one Supervisor-backed Agent — everything
//! it owns under `<supervisor_dir>/<name>/` (CLT-plugins-act-through-the-core), its Managed Process
//! driven by the plugin the block's `type` selects. Without any, the Client presents itself as the
//! single self-Agent — the same state machine with no Managed Process behind it.

pub mod agent;
pub mod block;
pub mod channel;
pub mod collector;
pub mod command;
pub mod delivered;
pub mod endpoint;
pub mod host;
#[cfg(feature = "icinga2")]
pub mod icinga2;
pub mod port;
pub mod ports;
pub mod process;
pub mod restart;
pub(crate) mod uninstall;

use std::collections::BTreeMap;
use std::sync::Arc;

use fleet_core::attributes::SUPERVISOR_KIND_PREFIX;
use tokio::sync::{mpsc, watch};
use tracing::{info, warn};

use crate::config::{ClientConfig, SupervisorBlock};
use crate::engine::{Engine, EngineAgent};
use crate::platform::storage::{DroppedRemoteConfig, DroppedStoredSet, HighWaterFile, Storage};
use crate::shutdown::{shutdown_channel, Shutdown};

use agent::AgentState;
use block::{find_plugin, resolve, take_program, Resolved};
use ports::{EventSender, HighWaterMarks, Plugin, PluginRegistry, ProcessEvent, SupervisorContext};
use process::Spawner;

pub use crate::engine::SELF_AGENT_INDEX;

/// What a Supervisor's block position must be shifted by to reach its Engine index — and, read
/// the other way, what an Engine index is shifted back by to find the block it came from.
pub const SELF_AGENT_OFFSET: usize = SELF_AGENT_INDEX + 1;

/// The compiled-in plugin registry (CLT-plugins-act-through-the-core §14). A new process kind is a
/// new module and one line here — the supervision core stays untouched (goal 8). A wrapped kind is
/// there only when its feature is, so what a build carries, reports
/// (CLT-plugins-act-through-the-core §24) and refuses as unknown all follow from this one list.
///
fn registry() -> Vec<Box<dyn Plugin>> {
    vec![
        Box::new(collector::Collector),
        Box::new(command::Command),
        #[cfg(feature = "icinga2")]
        Box::new(icinga2::Icinga2),
    ]
}

/// The [`registry`] of a run: its plugins with the [`Spawner`] the composition root chose from the
/// Client's command line and handed [`build_engine`] (CLT-service-accounts-sysusers-network §18).
pub struct Registry {
    spawner: Spawner,
}

impl Registry {
    /// The plugins, each starting its Managed Process through `spawner`.
    #[must_use]
    pub fn new(spawner: Spawner) -> Self {
        Registry { spawner }
    }
}

impl PluginRegistry for Registry {
    fn plugins(&self) -> Vec<Box<dyn Plugin>> {
        registry()
    }

    /// Through the core's host, whose programs start through this run's spawner
    /// (CLT-service-accounts-sysusers-network §18).
    fn start(
        &self,
        plugin: &dyn Plugin,
        ctx: SupervisorContext,
    ) -> Result<mpsc::Sender<ports::ProcessCommand>, String> {
        host::start(plugin, &self.spawner, ctx)
    }

    fn purge<'a>(
        &'a self,
        removed: &'a [(String, std::path::PathBuf)],
    ) -> crate::supervisor::ports::Purged<'a> {
        Box::pin(async move {
            self.spawner
                .purge(removed)
                .await
                .into_iter()
                .map(|result| result.map_err(|e| e.to_string()))
                .collect()
        })
    }
}

/// The compiled-in plugins, for what reads a block — its kind, its program, its settings — and
/// starts nothing.
fn kinds() -> Vec<Box<dyn Plugin>> {
    registry()
}

/// The kinds this Client was compiled with, as attributes of its own Agent
/// (CLT-plugins-act-through-the-core §24).
///
/// A `type` is something a Client either carries or does not, and a Server rolling a wrapped kind's
/// set at a Client without that plugin should learn it by not aiming there rather than from a
/// `FAILED` afterwards.
///
/// **One key per kind**, not one list, because of how matching works here: a Selector is equality
/// over string values (`configs.rs::matches`), so a list could only be matched by spelling the
/// whole list — and the question one wants to ask is about *one member* of it.
/// `AvailableComponents` is the Baseline's own home for this and is deliberately not used yet: it
/// is marked *Development* in the schema this project pins, and Selectors resolve over the
/// description, so reporting kinds there would tell the fleet something it could not act on.
///
/// The keys are the build's statement alone: `[attributes]` refuses every `supervisor.*` key
/// (CLT-client-measures §10), and a value under one of them is
/// replaced by what this build carries.
fn kind_attributes(mut attributes: BTreeMap<String, String>) -> BTreeMap<String, String> {
    for plugin in kinds() {
        attributes.insert(
            format!("{SUPERVISOR_KIND_PREFIX}{}", plugin.kind()),
            "true".to_string(),
        );
    }
    attributes
}

/// Build the Engine from the configuration, starting one adapter task per Supervisor, each of whose
/// Managed Processes `spawner` starts (CLT-service-accounts-sysusers-network §18).
///
/// # Errors
/// Returns an error when an Agent's state cannot be restored, a `[[supervisor]]` block names an
/// unknown plugin, or a plugin rejects its settings — startup fails loudly, nothing runs half.
pub fn build_engine(
    config: &ClientConfig,
    shutdown: &Shutdown,
    spawner: Spawner,
) -> Result<Engine, String> {
    let plugins: Arc<dyn PluginRegistry> = Arc::new(Registry::new(spawner));
    report_orphaned_supervisor_dirs(config);
    for notice in remote_config_disabled_notices(config) {
        warn!("{notice}");
    }
    let (event_tx, events) = mpsc::channel(64);
    // A tombstone an uninstall left ends with its reap: the Agent of its Supervisor hears how it
    // went (PKG-uninstall-explicit-until-put-back §9 and §13). A reap that deleted ends a failure
    // only where the Supervisor holds no program and no data any more: a move that failed left
    // them. What a staging left in `program/` is no program. The reap hears it on a blocking
    // thread.
    let names: Vec<String> = config
        .supervisors
        .iter()
        .map(|block| block.name.clone())
        .collect();
    let reaped_tx = event_tx.clone();
    let root = config.supervisors_root();
    crate::reconfigure::reap_tombstones(
        &config.supervisors_root(),
        Arc::clone(&plugins),
        move |supervisor, result| {
            if result.is_ok() && !uninstall::uninstalled(&root.join(supervisor)) {
                return;
            }
            if let Some(position) = names.iter().position(|name| name == supervisor) {
                let _ = reaped_tx.try_send((
                    position + SELF_AGENT_OFFSET,
                    ProcessEvent::PackageRemoved { result },
                ));
            }
        },
    );
    let mut agents = Vec::with_capacity(config.supervisors.len() + 1);

    // The Client is always its own Agent (CLT-self-update-one-lifecycle), whether or not it
    // supervises anything:
    // otherwise it would be invisible on exactly the hosts that manage something, and the Server
    // would have nobody to offer the Client's own package to. It is index 0 so the Supervisors that
    // follow keep a stable, obvious offset.
    let storage = Storage::client(config.state_dir.clone(), config.process_account_group)
        .map_err(|e| format!("cannot prepare {}: {e}", config.state_dir.display()))?;
    // A host that keeps its Supervisor set takes none from the Server, and the set stored from
    // before leaves rather than be reported as applied (CLT-supervisor-set-and-log-level §22
    // and §24). A host that let the Server manage its set reports the stored set as applied only
    // while its blocks still equal it (CLT-supervisor-set-and-log-level).
    let self_state = if config.server_manages_set() {
        AgentState::new_reconciled(
            config.name.clone(),
            storage,
            crate::platform::host::SystemHost,
            |stored| {
                crate::reconfigure::stored_set_holds(&config.state_dir, &config.supervisors, stored)
            },
        )
    } else {
        drop_stored_supervisor_set(&storage);
        AgentState::new_without_remote_config(
            config.name.clone(),
            storage,
            crate::platform::host::SystemHost,
        )
    };
    let mut self_state = declare_heartbeat(
        config,
        self_state
            .map_err(|e| format!("cannot restore the agent state: {e}"))?
            .with_attributes(kind_attributes(config.agent_attributes(None)))
            .with_hybrid_signatures(config.package_key_ml_dsa().is_some())
            .with_namespace(config.service_namespace.clone()),
    );
    // Consenting to be updated takes one package, the one named after this Client's Agent type —
    // anything else is refused rather than written over this binary
    // (CLT-self-update-one-lifecycle). The consent stands unless `[packages] self_update = false`
    // withdraws it, so this is the ordinary path rather than the opted-into one. And only from a
    // signed package: without a verification key the consent is kept, but nothing is declared — the
    // startup notice names the key.
    if let (Some(package), Some(_)) = (config.self_update_package(), config.package_key()) {
        self_state.accept_packages_named(package.to_string());
    }
    // The self-Agent's effective configuration is its own file — `supervisor.toml` is what this
    // Client runs (a file that fails to load fails startup), so the fleet view can finally answer
    // it. The text was redacted at load; without it, echoing a stored offer would say nothing
    // about this Client. No file means the defaults run, and there is nothing truthful to show.
    if let Some(source) = &config.source {
        self_state.set_process_effective_config(hivevm_opamp::proto::EffectiveConfig {
            config_map: Some(hivevm_opamp::proto::AgentConfigMap {
                config_map: std::collections::HashMap::from([(
                    "supervisor.toml".to_string(),
                    hivevm_opamp::proto::AgentConfigObject {
                        role: String::new(),
                        body: source.clone().into_bytes(),
                        content_type: String::new(),
                    },
                )]),
            }),
        });
    }
    agents.push(EngineAgent {
        state: self_state,
        commands: None,
        stop: None,
        block_name: None,
    });

    // One set of high-water marks for every Supervisor this Client runs, now and after a
    // Supervisor-set apply adds one (PKG-versions-high-water-mark-floor §8). Read afresh at every
    // start, and seeded from each Supervisor's installed record as it starts
    // (PKG-versions-high-water-mark-floor §9).
    let marks: Arc<dyn HighWaterMarks> = Arc::new(HighWaterFile::open(&config.state_dir));
    for (block_index, block) in config.supervisors.iter().enumerate() {
        // The event channel is keyed by position in `agents`, and the self-Agent holds 0.
        let index = block_index + SELF_AGENT_OFFSET;
        agents.push(start_supervisor(
            config, block, index, &event_tx, shutdown, &marks, &*plugins,
        )?);
    }
    let mut engine = Engine::with_processes(agents, events, event_tx);
    engine.set_high_water(marks);
    engine.set_plugins(plugins);
    Ok(engine)
}

/// A directory under the Supervisor root that no `[[supervisor]]` block names is reported, never
/// reaped (CLT-service-accounts-sysusers-network §25): it may be a purge a crash cut short, or an
/// operator's deliberate
/// hand edit, a temporarily commented-out block whose identity and program are not the Client's
/// to delete. The log line makes the leftover visible; removing it stays the operator's call. A
/// tombstone a purge could not delete is named as one, and is reported until it is gone: its name
/// records that the Client meant to remove it, and the start removes it again
/// ([`crate::reconfigure::reap_tombstones`]).
fn report_orphaned_supervisor_dirs(config: &ClientConfig) {
    let root = config.supervisors_root();
    let Ok(entries) = std::fs::read_dir(&root) else {
        // No root yet — nothing was ever supervised here, so there is nothing to be orphaned.
        return;
    };
    for entry in entries.flatten() {
        if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        let name = entry.file_name();
        if config
            .supervisors
            .iter()
            .any(|block| name == std::ffi::OsStr::new(&block.name))
        {
            continue;
        }
        if name.to_str().is_some_and(|name| {
            crate::config::tombstone_of(name).is_some() || crate::config::burying_of(name).is_some()
        }) {
            warn!(
                path = %entry.path().display(),
                "this is the tombstone of a removed supervisor's directory, which its purge could \
                 not delete; removing it again"
            );
            continue;
        }
        warn!(
            path = %entry.path().display(),
            "no [[supervisor]] block names this directory; leaving it untouched — remove it by \
             hand if its supervisor is gone for good"
        );
    }
}

/// Heartbeats are a Client-wide choice: enabled (interval > 0) every Agent declares the
/// capability; disabled none does — an undeclared capability must never be exercised.
fn declare_heartbeat(config: &ClientConfig, mut state: AgentState) -> AgentState {
    if config.heartbeat_interval_secs > 0 {
        state.declare_capability(hivevm_opamp::proto::AgentCapabilities::ReportsHeartbeat);
    }
    state
}

/// Validates one `[[supervisor]]` block exactly as [`start_supervisor`] would read it — plugin
/// known, program key present and well-shaped, plugin settings parsing strictly — without
/// touching the filesystem or starting anything (CLT-supervisor-set-and-log-level). What an offered
/// Supervisor set is checked against before any running process is stopped.
///
/// # Errors
/// Returns the same error `start_supervisor` would fail with, naming the block.
pub fn validate_block(config: &ClientConfig, block: &SupervisorBlock) -> Result<(), String> {
    let plugins = kinds();
    let resolved = resolve(config, block, &plugins)?;
    resolved.plugin.check(&block.name, resolved.settings)
}

/// What a Server-delivered block may not bring (CLT-supervisor-set-and-log-level §5 and §7; for a
/// Supervisor whose remote configuration is switched off, CLT-supervisor-set-and-log-level §34),
/// checked against `running` — the configuration in force, whose `[supervisors]` section the Server
/// cannot change and whose block of the same name the delivered one may repeat.
///
/// # Errors
/// Returns the reason the delivered block is refused, naming the block and what it brings.
pub fn check_delivered_block(
    running: &ClientConfig,
    block: &SupervisorBlock,
) -> Result<(), String> {
    let root = running.supervisors_root();
    let roots = [
        root.to_string_lossy().into_owned(),
        crate::config::file::absolute(&root)
            .to_string_lossy()
            .into_owned(),
    ];
    delivered::check(running, block, &kinds(), &roots)
}

/// The program a block resolves to, for callers that must inspect ownership rather than just
/// spawn it. The Supervisor-set apply uses it to keep a Server-delivered block to a Client-owned
/// program (CLT-supervisor-set-and-log-level).
pub fn resolve_block_program(
    config: &ClientConfig,
    block: &SupervisorBlock,
) -> Result<crate::config::Program, String> {
    let plugins = kinds();
    let plugin = find_plugin(&plugins, block)?;
    let (_, program, _) = take_program(config, block, plugin)?;
    Ok(program)
}

/// Start one Supervisor at `index`: its state restored, its Endpoint bound, its adapter task
/// running, with its plugin from `plugins`. Used at startup for every configured block and at
/// runtime for a block an applied Supervisor set added or changed
/// (CLT-supervisor-set-and-log-level).
///
/// # Errors
/// Returns an error when the block's state cannot be restored, its Endpoint port cannot be
/// bound, or its plugin rejects the settings.
pub fn start_supervisor(
    config: &ClientConfig,
    block: &SupervisorBlock,
    index: usize,
    event_tx: &mpsc::Sender<(usize, ProcessEvent)>,
    shutdown: &Shutdown,
    marks: &Arc<dyn HighWaterMarks>,
    registry: &dyn PluginRegistry,
) -> Result<EngineAgent, String> {
    let plugins = registry.plugins();
    let Resolved {
        plugin,
        settings,
        program,
        program_path,
        service_name,
        timing,
    } = resolve(config, block, &plugins)?;

    let supervisor_dir = config.supervisor_dir(&block.name);
    // The Managed Process passes through the Supervisors' root on its way to its own directory
    // (CLT-service-accounts-sysusers-network §21). Left as it is made where no process account is
    // registered.
    if config.process_account_group.is_some() {
        let root = config.supervisors_root();
        crate::platform::storage::create_shared_dir(
            &root,
            &root,
            config.process_account_group,
            crate::platform::storage::Shared::Traversed,
        )
        .map_err(|e| format!("cannot prepare {}: {e}", root.display()))?;
    }
    let storage = Storage::supervised(supervisor_dir.clone(), config.process_account_group)
        .map_err(|e| format!("cannot prepare {}: {e}", supervisor_dir.display()))?;
    let config_dir = storage.config_dir();

    let install = install_target(
        program_path,
        plugin.defaults().member,
        plugin.defaults().tree_links,
        &supervisor_dir,
        &program.path,
    );

    // Switched off, the Server's last configuration leaves before the kind starts, and what the
    // operator placed in `config/` stays (CLT-supervisor-set-and-log-level §32).
    let remote_config = !config.remote_config_disabled(&block.name);
    if !remote_config {
        drop_stored_remote_config(&block.name, &storage)?;
    }
    let state = if remote_config {
        AgentState::supervised(
            block.name.clone(),
            service_name,
            storage,
            crate::platform::host::SystemHost,
        )
    } else {
        AgentState::supervised_without_remote_config(
            block.name.clone(),
            service_name,
            storage,
            crate::platform::host::SystemHost,
        )
    };
    let mut state = declare_heartbeat(
        config,
        state
            .map_err(|e| format!("cannot restore the state of {:?}: {e}", block.name))?
            .with_attributes(config.agent_attributes(Some(block)))
            .with_hybrid_signatures(config.package_key_ml_dsa().is_some())
            .with_namespace(config.service_namespace.clone())
            .with_high_water(marks.clone()),
    );
    // Every Managed Process is the fleet's (CLT-plugins-act-through-the-core), so every Supervisor
    // takes whichever top-level package the Server selects for it
    // (PKG-signed-packages-and-delivery). There is no second branch:
    // a block naming a program on the machine does not parse, so the consent is discharged by the
    // type system rather than by a rule. The log line says *where* the program is, which is the
    // thing an operator reading a startup log actually wants.
    //
    // What the target itself needs — for a tree that is its root and nothing below it, since the
    // live tree arrives by renaming a directory over that name (PKG-signed-packages-and-delivery).
    install.prepare(config.process_account_group)?;
    // Only a Client holding the operator's verification key takes packages: there is no unsigned
    // posture (PKG-signed-packages-and-delivery). Without it the program stays as installed, and
    // the startup notice says why.
    if config.package_key().is_some() {
        state.accept_packages();
        info!(
            supervisor = %block.name,
            program = %program.path.display(),
            "packages accepted: the program is this supervisor's own"
        );
    }

    // Each Supervisor stops on its own channel (CLT-plugins-act-through-the-core): the Client-wide
    // shutdown is forwarded into it, and retiring the Supervisor fires it alone — its Endpoint
    // releases the port and its adapter stops the Managed Process while the rest of the Client runs
    // on.
    let (stop_tx, stop) = shutdown_channel();
    forward_shutdown(shutdown.clone(), stop_tx.clone());

    // The Supervisor Endpoint is intrinsic to every Supervisor (CLT-modes-and-gateway-bounds):
    // bound unconditionally, before the process starts — a taken port fails startup, not later.
    // Only the Managed Process may report through it (CLT-modes-and-gateway-bounds): a token fresh
    // for every start, handed to the process in its environment and asked of every connection.
    let endpoint_token = endpoint::new_token()?;
    endpoint::start(
        block.name.clone(),
        block.endpoint_port,
        EventSender::new(index, event_tx.clone()),
        stop.clone(),
        config.max_message_size_bytes,
        endpoint_token.clone(),
    )?;

    let commands = registry.start(
        plugin,
        SupervisorContext {
            endpoint_token,
            name: block.name.clone(),
            supervisor_dir,
            config_dir,
            program: program.path,
            install,
            stop_timeout: timing.stop_timeout,
            apply_grace: timing.apply_grace,
            retain_previous: timing.retain_previous,
            archive_key: config.packages.as_ref().and_then(|p| p.archive_key.clone()),
            process_account_group: config.process_account_group,
            settings,
            events: EventSender::new(index, event_tx.clone()),
            shutdown: stop,
        },
    )?;
    Ok(EngineAgent {
        state,
        commands: Some(commands),
        stop: Some(stop_tx),
        block_name: Some(block.name.clone()),
    })
}

/// Removes what a remote configuration stored for the Supervisor `name` before its remote
/// configuration was switched off, and says what it did (CLT-supervisor-set-and-log-level §32).
///
/// # Errors
/// Returns an error when a file that has to go cannot be deleted — the Supervisor must not start
/// on the Server's configuration under a switch that says it does not.
fn drop_stored_remote_config(name: &str, storage: &Storage) -> Result<(), String> {
    match storage.drop_remote_config().map_err(|e| {
        format!("supervisor {name:?}: cannot remove the stored remote configuration: {e}")
    })? {
        None => {}
        Some(DroppedRemoteConfig::Removed { hash, kept }) => warn!(
            supervisor = %name,
            hash = %hex::encode(hash),
            kept = ?kept,
            "remote configuration is switched off: removed the stored remote configuration and \
             the files it wrote; kept the files whose content had changed"
        ),
        Some(DroppedRemoteConfig::Undecodable) => warn!(
            supervisor = %name,
            "remote configuration is switched off: removed a stored remote configuration that \
             does not decode; config/ is left as it is and may still hold files the Server wrote"
        ),
    }
    Ok(())
}

/// Removes the Supervisor set the Client's own Agent stored before the host kept its set, and says
/// what it did (CLT-supervisor-set-and-log-level §24). Nothing runs on those files — the set is
/// already in `supervisor.toml` — so a file that cannot go is a warning, not a reason to stay
/// offline.
fn drop_stored_supervisor_set(storage: &Storage) {
    match storage.drop_stored_set() {
        Ok(None) => {}
        Ok(Some(DroppedStoredSet::Removed {
            hash,
            kept,
            unremoved,
        })) => {
            warn!(
                hash = %hex::encode(hash),
                kept = ?kept,
                "the Server does not manage this Client's supervisor set: removed the stored \
                 supervisor set; the [[supervisor]] blocks in supervisor.toml stay as they are"
            );
            for (file, error) in unremoved {
                warn!(
                    file = %file,
                    error = %error,
                    "cannot remove a copy of the stored supervisor set; nothing reads it"
                );
            }
        }
        Ok(Some(DroppedStoredSet::Undecodable)) => warn!(
            "the Server does not manage this Client's supervisor set: removed a stored supervisor \
             set that does not decode"
        ),
        Err(e) => warn!(
            error = %e,
            "the Server does not manage this Client's supervisor set, and remote-config.pb cannot \
             be removed; it is not reported now, but its hash would be reported as applied again \
             once server_manages_set is true"
        ),
    }
}

/// The startup notices `[supervisors] remote_config_disabled` earns
/// (CLT-supervisor-set-and-log-level §29): a listed name no `[[supervisor]]` block carries, since
/// the set may arrive later, and one that is the Client's own name, whose Agent the switch does not
/// cover.
#[must_use]
pub fn remote_config_disabled_notices(config: &ClientConfig) -> Vec<String> {
    config
        .supervisor_defaults
        .remote_config_disabled
        .iter()
        .filter(|name| config.supervisors.iter().all(|block| &block.name != *name))
        .map(|name| {
            if *name == config.name {
                if config.server_manages_set() {
                    format!(
                        "[supervisors] remote_config_disabled names {name:?}, which is this \
                         Client's own name: the Client's own Agent is not covered and keeps \
                         taking its supervisor set; [supervisors] server_manages_set = false \
                         stops that"
                    )
                } else {
                    format!(
                        "[supervisors] remote_config_disabled names {name:?}, which is this \
                         Client's own name: the Client's own Agent is not covered by this key; \
                         server_manages_set = false already keeps its supervisor set on the host"
                    )
                }
            } else {
                format!(
                    "[supervisors] remote_config_disabled names {name:?}, which no \
                     [[supervisor]] block carries yet; it takes effect when one does"
                )
            }
        })
        .collect()
}

/// Forwards the Client-wide shutdown into one Supervisor's own channel, so its adapter and
/// Endpoint stop on whichever fires first — the operator stopping the Client, or the Supervisor
/// being retired (CLT-plugins-act-through-the-core).
fn forward_shutdown(mut global: Shutdown, stop_tx: watch::Sender<bool>) {
    tokio::spawn(async move {
        global.requested().await;
        let _ = stop_tx.send(true);
    });
}

/// What a package replaces: one file, or — when the block says where the program sits inside the
/// package — the whole tree under this Supervisor's `program/` (PKG-signed-packages-and-delivery).
/// A single file is found by its name, or at the place in the archive its kind knows
/// (PKG-signed-packages-and-delivery §55).
fn install_target(
    program_path: Option<std::path::PathBuf>,
    member: Option<&'static str>,
    links: &'static [hivevm_archive::tree::KeptLink],
    supervisor_dir: &std::path::Path,
    program: &std::path::Path,
) -> crate::supervisor::ports::InstallTarget {
    match program_path {
        Some(program_path) => crate::supervisor::ports::InstallTarget::Tree {
            root: supervisor_dir.join(crate::config::PROGRAM_DIR),
            program_path,
            links,
        },
        None => crate::supervisor::ports::InstallTarget::Binary {
            path: program.to_path_buf(),
            member,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::block::{check_endpoint_port, effective_service_name, effective_timing};
    use super::*;
    use crate::shutdown::shutdown_channel;
    use hivevm_opamp::proto::AgentCapabilities;
    use std::path::PathBuf;
    use std::time::Duration;

    fn config(root: &std::path::Path, program: &str, supervisor_dir: Option<PathBuf>) -> String {
        format!(
            "endpoint = \"ws://127.0.0.1:1/v1/opamp\"\nstate_dir = {state:?}\n{moved}\n\
             [[supervisor]]\ntype = \"command\"\nname = \"agent\"\ncommand = {program:?}\n",
            state = root.join("state").to_string_lossy(),
            moved = supervisor_dir
                .map(|d| format!("supervisor_dir = {:?}\n", d.to_string_lossy()))
                .unwrap_or_default(),
        )
    }

    /// A configuration as `ClientConfig::load` leaves it when `[packages] verification_key` is set:
    /// the decoded key is what decides whether anything takes packages
    /// (PKG-signed-packages-and-delivery).
    fn keyed(mut config: ClientConfig) -> ClientConfig {
        config.package_key = Some(vec![7u8; 32]);
        config
    }

    /// A block of a wrapped kind, as CLT-plugins-act-through-the-core §20 means one to be written.
    #[cfg(feature = "icinga2")]
    fn wrapped(root: &std::path::Path, extra: &str) -> ClientConfig {
        toml::from_str(&format!(
            "endpoint = \"ws://127.0.0.1:1/v1/opamp\"\nstate_dir = {state:?}\n\
             [[supervisor]]\ntype = \"icinga2\"\nname = \"icinga2\"\n{extra}",
            state = root.join("state").to_string_lossy(),
        ))
        .expect("parse")
    }

    /// The point of CLT-plugins-act-through-the-core §20, at the seam: a wrapped block names its
    /// agent and nothing about how that agent is built. What the kind supplies has to reach the
    /// program path and the Agent type without the block saying either.
    /// Verifies: CLT-plugins-act-through-the-core, CLT-icinga2-repacked-kind
    #[cfg(feature = "icinga2")]
    #[test]
    fn a_wrapped_block_needs_neither_a_program_nor_a_type() {
        let dir = tempfile::tempdir().expect("tempdir");
        let config = wrapped(dir.path(), "");
        let block = &config.supervisors[0];
        let plugins = registry();
        let plugin = find_plugin(&plugins, block).expect("the kind is known");

        let (_, program, _) =
            take_program(&config, block, plugin).expect("the kind names its program");
        let expected = config
            .supervisor_dir("icinga2")
            .join(crate::config::PROGRAM_DIR)
            .join(crate::config::TREE_DIR)
            .join(if cfg!(windows) {
                "sbin/icinga2.exe"
            } else {
                "sbin/icinga2"
            });
        assert_eq!(
            program.path, expected,
            "the tree's own layout, per platform"
        );
        assert_eq!(
            effective_service_name(block, plugin, &program.path).expect("a type"),
            "icinga2"
        );
    }

    /// And a block that states one anyway is refused, naming what supplies it now — the pattern
    /// `package` and `accepts_packages` already run (CLT-plugins-act-through-the-core §20).
    /// Silently preferring one of the two is how a host quietly differs from what the fleet
    /// believes.
    /// Verifies: CLT-plugins-act-through-the-core, CLT-icinga2-repacked-kind
    #[cfg(feature = "icinga2")]
    #[test]
    fn a_wrapped_block_that_restates_a_derived_value_is_refused() {
        let dir = tempfile::tempdir().expect("tempdir");
        for (line, expected) in [
            (
                "binary = \"icinga2\"\n",
                "installs and names its own program",
            ),
            (
                "program_path = \"sbin/icinga2\"\n",
                "where its program sits",
            ),
            ("service_name = \"icinga2\"\n", "the Agent type it presents"),
            ("endpoint_port = 4321\n", "says nothing for type"),
            ("stop_timeout_secs = 60\n", "how long an agent needs"),
            ("apply_grace_secs = 30\n", "how long an agent needs"),
            ("retain_previous_secs = 60\n", "how long an agent needs"),
        ] {
            let config = wrapped(dir.path(), line);
            let error = validate_block(&config, &config.supervisors[0])
                .expect_err(&format!("{line:?} is refused"));
            assert!(error.contains(expected), "{line:?} -> {error}");
        }
    }

    /// The claim of CLT-plugins-act-through-the-core in one assertion: every wrapped kind's block
    /// is `type` and `name`, and it validates whole — the program resolves inside this Supervisor's
    /// own directory, the Agent type is stated, the timing comes from the fleet, and the kind's own
    /// strict parse accepts an empty table.
    /// Icinga adds only its enrolment, and stands here without it as a standalone node.
    // Verifies: CLT-plugins-act-through-the-core
    #[test]
    fn every_wrapped_kinds_block_is_two_lines() {
        let dir = tempfile::tempdir().expect("tempdir");
        for (kind, _) in WRAPPED.iter().filter(|(_, compiled)| *compiled) {
            // The icinga2 kind refuses to start on Windows (CLT-icinga2-repacked-kind §23).
            if cfg!(windows) && *kind == "icinga2" {
                continue;
            }
            let config: ClientConfig = toml::from_str(&format!(
                "endpoint = \"ws://127.0.0.1:1/v1/opamp\"\nstate_dir = {state:?}\n\
                 [[supervisor]]\ntype = {kind:?}\nname = {kind:?}\n",
                state = dir.path().join("state").to_string_lossy(),
            ))
            .unwrap_or_else(|e| panic!("{kind}: {e}"));
            validate_block(&config, &config.supervisors[0])
                .unwrap_or_else(|e| panic!("{kind} needs more than two lines: {e}"));
        }
    }

    /// A Client says which kinds it carries, one key per kind
    /// (CLT-plugins-act-through-the-core §24), so a Selector can aim a Supervisor set at the
    /// Clients that can actually run it — rather than the Server learning from a `FAILED` that it
    /// aimed at a Client too old to have the plugin. Which keys those are is
    /// `a_build_carries_exactly_the_wrapped_kinds_its_features_name`'s; this is what the key does
    /// to a value already under it: the build's statement replaces it, and the operator's other
    /// attributes pass.
    // Verifies: CLT-plugins-act-through-the-core
    #[test]
    fn a_client_reports_the_kinds_it_was_compiled_with() {
        let stated = kind_attributes(
            [
                ("supervisor.kind.command".to_string(), "no".to_string()),
                ("env".to_string(), "prod".to_string()),
            ]
            .into_iter()
            .collect(),
        );
        assert_eq!(
            stated.get("supervisor.kind.command").map(String::as_str),
            Some("true")
        );
        assert_eq!(stated.get("env").map(String::as_str), Some("prod"));
    }

    /// The wrapped kinds, each with whether this build's features carry it
    /// (CLT-plugins-act-through-the-core §14).
    const WRAPPED: &[(&str, bool)] = &[("icinga2", cfg!(feature = "icinga2"))];

    /// A build's kinds are the core's two and the wrapped ones its features name — no more, so a
    /// Selector aimed at `supervisor.kind.<type>` never reaches a build without it, and no fewer
    /// (CLT-plugins-act-through-the-core §14 and §24).
    // Verifies: CLT-plugins-act-through-the-core
    #[test]
    fn a_build_carries_exactly_the_wrapped_kinds_its_features_name() {
        let mut expected = vec!["collector", "command"];
        expected.extend(WRAPPED.iter().filter(|(_, c)| *c).map(|(kind, _)| *kind));
        expected.sort_unstable();
        let mut compiled: Vec<&str> = kinds().iter().map(|plugin| plugin.kind()).collect();
        compiled.sort_unstable();
        assert_eq!(compiled, expected);

        let attributes = kind_attributes(BTreeMap::new());
        assert!(
            attributes.values().all(|value| value == "true"),
            "{attributes:?}"
        );
        let reported: Vec<String> = attributes.into_keys().collect();
        let expected: Vec<String> = expected
            .iter()
            .map(|kind| format!("supervisor.kind.{kind}"))
            .collect();
        assert_eq!(
            reported, expected,
            "BTreeMap keys and the sorted list agree on order"
        );
    }

    /// A wrapped kind this build leaves out is an unknown `type` like any other: startup and an
    /// offered set both refuse the block, naming the kinds the build does carry
    /// (CLT-plugins-act-through-the-core §14). The default build carries every kind, so this
    /// decides something in the `--no-default-features` run of CI.
    // Verifies: CLT-plugins-act-through-the-core
    #[test]
    fn a_kind_left_out_of_the_build_is_an_unknown_type() {
        let dir = tempfile::tempdir().expect("tempdir");
        for (kind, _) in WRAPPED.iter().filter(|(_, compiled)| !*compiled) {
            let config: ClientConfig = toml::from_str(&format!(
                "endpoint = \"ws://127.0.0.1:1/v1/opamp\"\nstate_dir = {state:?}\n\
                 [[supervisor]]\ntype = {kind:?}\nname = {kind:?}\n",
                state = dir.path().join("state").to_string_lossy(),
            ))
            .unwrap_or_else(|e| panic!("{kind}: {e}"));
            let error = validate_block(&config, &config.supervisors[0])
                .expect_err(&format!("{kind} is not in this build"));
            assert!(error.contains("unknown type"), "{kind} -> {error}");
            let known = error
                .split_once("(known: ")
                .and_then(|(_, rest)| rest.strip_suffix(')'))
                .unwrap_or_else(|| panic!("{kind}: the refusal names the known kinds: {error}"));
            let compiled: Vec<&str> = kinds().iter().map(|plugin| plugin.kind()).collect();
            assert_eq!(known, compiled.join(", "), "{kind} is not among them");
        }
    }

    /// Timing is the fleet's, then the kind's correction of it, and nothing below that
    /// (CLT-plugins-act-through-the-core §23). Icinga is the correction that exists: its shutdown
    /// drains checks and closes cluster connections, so the fleet's ten seconds would kill it
    /// mid-drain — a property of Icinga, which is why the kind holds it rather than every host
    /// repeating it.
    /// Verifies: CLT-plugins-act-through-the-core, CLT-icinga2-repacked-kind
    #[cfg(feature = "icinga2")]
    #[test]
    fn a_wrapped_kind_corrects_the_fleets_timing_and_the_block_says_nothing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut config = wrapped(dir.path(), "");
        config.supervisor_defaults.stop_timeout_secs = 10;
        config.supervisor_defaults.apply_grace_secs = 3;
        config.updates.retain_previous_secs = 1234;
        let plugins = registry();
        let block = &config.supervisors[0];
        let timing = effective_timing(&config, block, find_plugin(&plugins, block).expect("kind"))
            .expect("resolved");
        assert_eq!(timing.stop_timeout, Duration::from_secs(60), "Icinga's own");
        assert_eq!(timing.apply_grace, Duration::from_secs(30), "Icinga's own");
        assert_eq!(
            timing.retain_previous,
            Duration::from_secs(1234),
            "nothing to correct here, so the fleet's number stands"
        );
    }

    /// And where a kind states no correction, the fleet's policy reaches the Supervisor unchanged
    /// — including for an unwrapped kind, whose block may still override it because no kind exists
    /// there to hold the value.
    /// Verifies: CLT-plugins-act-through-the-core
    #[test]
    fn the_fleets_timing_reaches_a_supervisor_that_says_nothing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let plugins = kinds();
        let mut config: ClientConfig =
            toml::from_str(&config(dir.path(), "managed-agent", None)).expect("parse");
        config.supervisor_defaults.stop_timeout_secs = 45;
        config.supervisor_defaults.apply_grace_secs = 7;
        let block = &config.supervisors[0];
        let timing = effective_timing(&config, block, find_plugin(&plugins, block).expect("kind"))
            .expect("resolved");
        assert_eq!(timing.stop_timeout, Duration::from_secs(45));
        assert_eq!(timing.apply_grace, Duration::from_secs(7));

        let stated: ClientConfig = toml::from_str(&format!(
            "endpoint = \"ws://127.0.0.1:1/v1/opamp\"\nstate_dir = {state:?}\n\
             [supervisors]\nstop_timeout_secs = 45\n\
             [[supervisor]]\ntype = \"command\"\nname = \"agent\"\ncommand = \"x\"\n\
             stop_timeout_secs = 90\n",
            state = dir.path().join("state").to_string_lossy(),
        ))
        .expect("parse");
        let block = &stated.supervisors[0];
        let timing = effective_timing(&stated, block, find_plugin(&plugins, block).expect("kind"))
            .expect("resolved");
        assert_eq!(
            timing.stop_timeout,
            Duration::from_secs(90),
            "an unwrapped kind's block still answers"
        );
    }

    /// The unwrapped kinds are untouched: `command` knows nothing, so its block still says
    /// everything — and a Collector may still pin the port something actually connects to.
    /// Verifies: CLT-plugins-act-through-the-core
    #[test]
    fn an_unwrapped_kind_still_says_everything_itself() {
        let dir = tempfile::tempdir().expect("tempdir");
        let config: ClientConfig =
            toml::from_str(&config(dir.path(), "managed-agent", None)).expect("parse");
        let block = &config.supervisors[0];
        let plugins = kinds();
        let plugin = find_plugin(&plugins, block).expect("the kind is known");
        let (_, program, _) = take_program(&config, block, plugin).expect("the block names it");
        assert!(program.path.ends_with("managed-agent"));
        assert_eq!(
            effective_service_name(block, plugin, &program.path).expect("a type"),
            "managed-agent",
            "the program's file name is what the operator already wrote"
        );

        let collector: ClientConfig = toml::from_str(&format!(
            "endpoint = \"ws://127.0.0.1:1/v1/opamp\"\nstate_dir = {state:?}\n\
             [[supervisor]]\ntype = \"collector\"\nname = \"otelcol\"\n\
             binary = \"otelcol\"\nendpoint_port = 4321\n",
            state = dir.path().join("state").to_string_lossy(),
        ))
        .expect("parse");
        assert!(
            check_endpoint_port(
                &collector.supervisors[0],
                find_plugin(&plugins, &collector.supervisors[0]).expect("kind")
            )
            .is_ok(),
            "the opampextension connects to it, so pinning it is a decision"
        );
    }

    /// Two Supervisors, `a` and `b`, of the one Agent type `managed-agent`, taking packages.
    fn two_of_a_type(root: &std::path::Path) -> ClientConfig {
        keyed(
            toml::from_str(&format!(
                "endpoint = \"ws://127.0.0.1:1/v1/opamp\"\nstate_dir = {state:?}\n\
                 [[supervisor]]\ntype = \"command\"\nname = \"a\"\ncommand = \"managed-agent\"\n\
                 [[supervisor]]\ntype = \"command\"\nname = \"b\"\ncommand = \"managed-agent\"\n",
                state = root.join("state").to_string_lossy(),
            ))
            .expect("parse"),
        )
    }

    /// Where a process account is registered, the Engine lays out the path to each Managed
    /// Process for its group (CLT-service-accounts-sysusers-network §21): the state directory, the
    /// Supervisors' root and
    /// each Supervisor's directory passed through, `0710`, and `program/` read, `0750`. Without
    /// one, those directories are what they were: `0700`, and `program/` and the root as they are
    /// made.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[cfg(unix)]
    #[tokio::test]
    async fn the_engine_lays_out_the_path_to_each_managed_process_for_the_process_accounts_group() {
        use std::os::unix::fs::MetadataExt as _;
        let mode = |path: &std::path::Path| {
            let meta = std::fs::metadata(path).expect("metadata");
            (meta.mode() & 0o7777, meta.gid())
        };
        // SAFETY: getegid(2) cannot fail and touches no memory.
        let gid = unsafe { libc::getegid() };
        let (_tx, shutdown) = shutdown_channel();

        let shared = tempfile::tempdir().expect("tempdir");
        let mut config = two_of_a_type(shared.path());
        config.process_account_group = Some(crate::supervisor::ports::ProcessAccountGroup(gid));
        let _engine = build_engine(&config, &shutdown, Spawner::Local).expect("build");
        assert_eq!(mode(&config.state_dir), (0o710, gid));
        assert_eq!(mode(&config.supervisors_root()), (0o710, gid));
        assert_eq!(mode(&config.supervisor_dir("a")), (0o710, gid));
        assert_eq!(
            mode(&config.supervisor_dir("a").join(crate::config::PROGRAM_DIR)),
            (0o750, gid)
        );

        let private = tempfile::tempdir().expect("tempdir");
        let reference = private.path().join("reference");
        std::fs::create_dir(&reference).expect("a plain directory");
        let config = two_of_a_type(private.path());
        let _engine = build_engine(&config, &shutdown, Spawner::Local).expect("build");
        assert_eq!(mode(&config.state_dir).0, 0o700);
        assert_eq!(mode(&config.supervisor_dir("a")).0, 0o700);
        assert_eq!(mode(&config.supervisors_root()), mode(&reference));
        assert_eq!(
            mode(&config.supervisor_dir("a").join(crate::config::PROGRAM_DIR)),
            mode(&reference)
        );
    }

    /// Writes the installed-package record of Supervisor `name`, as an install would have.
    fn installed(config: &ClientConfig, name: &str, version: &str) {
        use crate::supervisor::ports::AgentStorage as _;
        Storage::new(config.supervisor_dir(name))
            .expect("storage")
            .store_package(&crate::supervisor::ports::InstalledPackage {
                name: "managed-agent".to_string(),
                version: version.to_string(),
                hash_hex: hex::encode(version),
            })
            .expect("store");
    }

    /// Absorbs what the Supervisors report until `done` holds, within ten seconds.
    async fn until(engine: &mut Engine, mut done: impl FnMut() -> bool) {
        tokio::time::timeout(Duration::from_secs(10), async {
            while !done() {
                engine.changed().await;
            }
        })
        .await
        .expect("in time");
    }

    /// A Server's set without the package a Supervisor installed reaches that Supervisor's
    /// Runner: the program and the kind's data are deleted, no tombstone is left, and the Agent
    /// drops its record of the package (PKG-uninstall-explicit-until-put-back §8 to §12).
    /// Verifies: PKG-uninstall-explicit-until-put-back
    #[tokio::test]
    async fn the_engines_uninstall_reaches_the_runner_which_deletes_the_program() {
        use crate::supervisor::ports::AgentStorage as _;
        let dir = tempfile::tempdir().expect("tempdir");
        let (_tx, shutdown) = shutdown_channel();
        let config = two_of_a_type(dir.path());
        installed(&config, "a", "0.110.0");
        let a = config.supervisor_dir("a");
        let program = a.join(crate::config::PROGRAM_DIR).join("managed-agent");
        std::fs::create_dir_all(program.parent().expect("program/")).expect("program/");
        std::fs::write(&program, b"agent").expect("the installed program");
        std::fs::create_dir_all(a.join(host::DATA_DIR)).expect("data/");
        let mut engine = build_engine(&config, &shutdown, Spawner::Local).expect("build");

        let uid = engine.uids().nth(1).expect("a's Agent");
        let handled = engine.handle(&hivevm_opamp::proto::ServerToAgent {
            instance_uid: uid.as_bytes().to_vec(),
            packages_available: Some(hivevm_opamp::proto::PackagesAvailable {
                packages: Default::default(),
                all_packages_hash: b"without".to_vec(),
            }),
            ..Default::default()
        });
        assert!(handled.package_removal, "the uninstall began");
        let record = Storage::new(a.clone()).expect("storage");
        until(&mut engine, || record.load_package().is_none()).await;

        assert!(!program.exists() && !a.join(host::DATA_DIR).exists());
        assert!(uninstall::uninstalled(&a));
        let beside: Vec<_> = std::fs::read_dir(config.supervisors_root())
            .expect("root")
            .map(|entry| entry.expect("entry").file_name())
            .collect();
        assert!(
            beside.iter().all(|name| name == "a" || name == "b"),
            "no tombstone is left: {beside:?}"
        );
    }

    /// A tombstone an uninstall left is reaped at the next start, and its outcome reaches the
    /// Agent of its own Supervisor: `b`'s recorded failure ends, and `a`'s, whose Supervisor has
    /// no tombstone, stands (PKG-uninstall-explicit-until-put-back §9 and §13).
    /// Verifies: PKG-uninstall-explicit-until-put-back
    #[tokio::test]
    async fn the_start_reap_ends_the_failed_uninstall_of_its_own_supervisor() {
        use crate::supervisor::ports::AgentStorage as _;
        let dir = tempfile::tempdir().expect("tempdir");
        let (_tx, shutdown) = shutdown_channel();
        let config = two_of_a_type(dir.path());
        let failed = |name: &str| {
            installed(&config, name, "0.110.0");
            Storage::new(config.supervisor_dir(name))
                .expect("storage")
                .store_package_echo(&crate::supervisor::ports::PackageEcho {
                    all_packages_hash_hex: hex::encode(b"without"),
                    name: "managed-agent".to_string(),
                    offered_version: String::new(),
                    offered_hash_hex: String::new(),
                    error: "data/x: permission denied".to_string(),
                    uninstall: true,
                })
                .expect("the failure recorded");
        };
        failed("a");
        failed("b");
        let tomb = config
            .supervisors_root()
            .join(crate::reconfigure::tombstone_name("b"));
        std::fs::create_dir_all(tomb.join(host::DATA_DIR)).expect("the tombstone");
        std::fs::write(tomb.join(host::DATA_DIR).join("x"), b"x").expect("what it held");
        let echo = |name: &str| {
            Storage::new(config.supervisor_dir(name))
                .expect("storage")
                .load_package_echo()
        };

        let mut engine = build_engine(&config, &shutdown, Spawner::Local).expect("build");
        until(&mut engine, || echo("b").is_none()).await;

        assert!(!tomb.exists(), "the reap deleted the tombstone");
        assert!(
            echo("a").is_some_and(|echo| echo.uninstall),
            "a's failure stands"
        );
        assert!(
            Storage::new(config.supervisor_dir("b"))
                .expect("storage")
                .load_package()
                .is_none(),
            "b has no package any more"
        );
    }

    /// Offers `version` of `managed-agent` to the Agent at `index`: whether a download was
    /// scheduled, and the refusal it reports.
    fn offer_to(engine: &mut Engine, index: usize, version: &str) -> (bool, String) {
        let uid = engine.uids().nth(index).expect("an agent");
        engine.handle(&hivevm_opamp::proto::ServerToAgent {
            instance_uid: uid.as_bytes().to_vec(),
            packages_available: Some(hivevm_opamp::proto::PackagesAvailable {
                packages: [(
                    "managed-agent".to_string(),
                    hivevm_opamp::proto::PackageAvailable {
                        version: version.to_string(),
                        file: Some(hivevm_opamp::proto::DownloadableFile {
                            download_url: "/x".to_string(),
                            content_hash: b"chash".to_vec(),
                            ..Default::default()
                        }),
                        hash: version.as_bytes().to_vec(),
                        ..Default::default()
                    },
                )]
                .into(),
                all_packages_hash: version.as_bytes().to_vec(),
            }),
            ..Default::default()
        });
        let downloads = !engine.take_package_downloads().is_empty();
        let why = engine.poll_reports()[index]
            .package_statuses
            .as_ref()
            .map(|statuses| statuses.error_message.clone())
            .unwrap_or_default();
        (downloads, why)
    }

    /// With no mark file and `a`'s record at `0.110.0`, the start seeds the mark: `b`, which has
    /// no record of its own, refuses `0.109.0` naming the mark
    /// (PKG-versions-high-water-mark-floor §9).
    /// Verifies: PKG-versions-high-water-mark-floor
    #[tokio::test]
    async fn the_start_seeds_the_mark_from_the_installed_records() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (_tx, shutdown) = shutdown_channel();
        let config = two_of_a_type(dir.path());
        installed(&config, "a", "0.110.0");

        let mut engine = build_engine(&config, &shutdown, Spawner::Local).expect("build");
        let (downloads, why) = offer_to(&mut engine, 2, "0.109.0");
        assert!(!downloads, "nothing below the seeded mark is fetched");
        assert!(why.contains("0.110.0"), "{why}");
        assert!(
            dir.path()
                .join("state")
                .join(crate::platform::storage::HIGH_WATER_FILE)
                .is_file(),
            "the seeded mark is written"
        );
    }

    /// A mark file that does not parse is never read as empty: every Supervisor offer is refused
    /// naming the file, and the Client still starts and reports
    /// (PKG-versions-high-water-mark-floor §11).
    /// Verifies: PKG-versions-high-water-mark-floor
    #[tokio::test]
    async fn an_unreadable_mark_file_refuses_every_supervisor_package() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (_tx, shutdown) = shutdown_channel();
        let config = two_of_a_type(dir.path());
        std::fs::create_dir_all(&config.state_dir).expect("state");
        let file = config
            .state_dir
            .join(crate::platform::storage::HIGH_WATER_FILE);
        std::fs::write(&file, "{ not json").expect("write");

        let mut engine =
            build_engine(&config, &shutdown, Spawner::Local).expect("the Client still starts");
        assert_eq!(engine.poll_reports().len(), 3, "and every Agent reports");
        for index in [1, 2] {
            let (downloads, why) = offer_to(&mut engine, index, "9.0.0");
            assert!(!downloads, "{index}: nothing is fetched");
            assert!(
                why.contains(crate::platform::storage::HIGH_WATER_FILE),
                "{index}: {why}"
            );
        }
        assert_eq!(
            std::fs::read_to_string(&file).expect("read"),
            "{ not json",
            "the file is the operator's to repair"
        );

        // A value that is not SemVer is just as unreadable.
        std::fs::write(&file, r#"{"managed-agent": "1.19"}"#).expect("write");
        let mut engine = build_engine(&config, &shutdown, Spawner::Local).expect("build");
        assert!(!offer_to(&mut engine, 1, "9.0.0").0);
    }

    /// Only the host lowers the mark: with the Client stopped, the operator deletes the type's
    /// entry and the type's installed records, and after the start an offer at `0.109.0` is taken
    /// (PKG-versions-high-water-mark-floor §12).
    /// Verifies: PKG-versions-high-water-mark-floor
    #[tokio::test]
    async fn the_host_lowers_the_mark_by_deleting_the_entry_and_the_records() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (_tx, shutdown) = shutdown_channel();
        let config = two_of_a_type(dir.path());
        installed(&config, "a", "0.110.0");
        let mut engine = build_engine(&config, &shutdown, Spawner::Local).expect("build");
        assert!(!offer_to(&mut engine, 2, "0.109.0").0, "held by the mark");
        drop(engine);

        std::fs::write(
            config
                .state_dir
                .join(crate::platform::storage::HIGH_WATER_FILE),
            r#"{"another-type": "2.0.0"}"#,
        )
        .expect("remove the type's entry");
        std::fs::remove_file(config.supervisor_dir("a").join("installed-package.json"))
            .expect("remove the record");

        let mut engine = build_engine(&config, &shutdown, Spawner::Local).expect("build");
        let (downloads, why) = offer_to(&mut engine, 2, "0.109.0");
        assert!(downloads, "the lowered mark takes 0.109.0: {why}");
    }

    fn accepts_packages(engine: &mut Engine) -> bool {
        let reports = engine.poll_reports();
        let supervisor = &reports[SELF_AGENT_OFFSET];
        supervisor.capabilities & AgentCapabilities::AcceptsPackages as u64 != 0
    }

    /// CLT-plugins-act-through-the-core where it becomes visible to the Server: **every**
    /// Supervisor declares `AcceptsPackages`, because every Managed Process is one this Client
    /// installed. The capability is a constant of this Client now, not a function of a path — which
    /// is why the second half of this test is a startup refusal rather than a second capability.
    ///
    /// The `program/` directory is created either way, before the first package: the swap renames
    /// inside it, so it has to exist beforehand rather than after.
    /// Verifies: CLT-plugins-act-through-the-core, PKG-signed-packages-and-delivery
    #[tokio::test]
    async fn every_supervisor_declares_package_acceptance() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (_tx, shutdown) = shutdown_channel();

        let owned: ClientConfig =
            keyed(toml::from_str(&config(dir.path(), "managed-agent", None)).expect("parse"));
        let mut engine = build_engine(&owned, &shutdown, Spawner::Local).expect("build");
        assert!(
            accepts_packages(&mut engine),
            "the program is in this Client's own directory, which is what makes it updatable"
        );
        assert!(
            dir.path().join("state/supervisors/agent/program").is_dir(),
            "the directory the swap renames inside exists before any package arrives"
        );

        // A program on the machine does not start at all (CLT-plugins-act-through-the-core).
        let foreign = dir.path().join("elsewhere/managed-agent");
        let machines: ClientConfig = toml::from_str(&config(
            dir.path(),
            &foreign.to_string_lossy(),
            Some(dir.path().join("other")),
        ))
        .expect("parse");
        let Err(err) = build_engine(&machines, &shutdown, Spawner::Local) else {
            panic!("a program on the machine must be refused at startup");
        };
        assert!(err.contains("only programs it installs"), "{err}");
    }

    /// With both package keys every Agent of the Client, its own included, reports the attribute
    /// that asks for both signatures; with the Ed25519 key alone none does
    /// (SEC-post-quantum-hybrid §22).
    /// Verifies: SEC-post-quantum-hybrid
    #[tokio::test]
    async fn every_agent_of_a_client_with_both_keys_reports_the_hybrid_attribute() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (_tx, shutdown) = shutdown_channel();
        let claimed = config(dir.path(), "managed-agent", None);
        let reported = |config: &ClientConfig| -> Vec<Option<String>> {
            let mut engine = build_engine(config, &shutdown, Spawner::Local).expect("build");
            engine
                .poll_reports()
                .iter()
                .map(|report| {
                    let description = report.agent_description.as_ref().expect("description");
                    hivevm_opamp::attributes::string_value(
                        &description.non_identifying_attributes,
                        fleet_core::package::SIGNATURE_ATTRIBUTE,
                    )
                    .map(str::to_string)
                })
                .collect()
        };

        let mut hybrid = keyed(toml::from_str(&claimed).expect("parse"));
        hybrid.package_key_ml_dsa = Some(vec![0xab; hivevm_pki::ML_DSA_65_PUBLIC_KEY_LEN]);
        let both = reported(&hybrid);
        assert_eq!(both.len(), 2, "the Client's own Agent and the Supervisor's");
        assert!(
            both.iter()
                .all(|value| value.as_deref() == Some(fleet_core::package::SIGNATURE_HYBRID)),
            "{both:?}"
        );

        let ed25519 = keyed(toml::from_str(&claimed).expect("parse"));
        let alone = reported(&ed25519);
        assert_eq!(alone.len(), 2);
        assert!(alone.iter().all(Option::is_none), "{alone:?}");
    }

    /// Without the operator's verification key, no Agent of this Client takes packages — neither a
    /// Supervisor nor the Client's own Agent, whose self-update consent stands — so nothing can be
    /// installed unsigned (PKG-signed-packages-and-delivery, CLT-self-update-one-lifecycle).
    /// Verifies: PKG-signed-packages-and-delivery, CLT-self-update-one-lifecycle, Q-1
    #[tokio::test]
    async fn without_a_verification_key_no_agent_takes_packages() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (_tx, shutdown) = shutdown_channel();
        let unkeyed: ClientConfig =
            toml::from_str(&config(dir.path(), "managed-agent", None)).expect("parse");
        let mut engine = build_engine(&unkeyed, &shutdown, Spawner::Local).expect("build");
        assert!(
            !engine.installs_packages(),
            "something takes packages without a key"
        );
        for report in engine.poll_reports() {
            assert_eq!(
                report.capabilities & AgentCapabilities::AcceptsPackages as u64,
                0,
                "an Agent declares AcceptsPackages without a key"
            );
        }
    }

    /// The side-effect-free `installs_packages()` that the startup signature-posture warning reads
    /// (PKG-signed-packages-and-delivery) agrees with the `AcceptsPackages` capability an Agent
    /// actually declares.
    /// Verifies: CLT-plugins-act-through-the-core
    #[tokio::test]
    async fn installs_packages_reflects_declared_package_acceptance() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (_tx, shutdown) = shutdown_channel();

        let owned: ClientConfig =
            keyed(toml::from_str(&config(dir.path(), "managed-agent", None)).expect("parse"));
        let engine = build_engine(&owned, &shutdown, Spawner::Local).expect("build");
        assert!(
            engine.installs_packages(),
            "the program is package-updatable, so the Client installs packages"
        );

        // Every Supervisor is package-updatable (CLT-plugins-act-through-the-core), so the only way
        // for an Engine to answer *no* is to have no Supervisor and a withdrawn self-update
        // consent. That is worth keeping green: the startup check this feeds warns about an
        // unconfigured verification key, and a Client that installs nothing has nothing for that
        // key to protect.
        let alone: ClientConfig = toml::from_str(
            "endpoint = \"ws://127.0.0.1:1/v1/opamp\"\n[packages]\nself_update = false\n",
        )
        .expect("parse");
        let engine = build_engine(&alone, &shutdown, Spawner::Local).expect("build");
        assert!(
            !engine.installs_packages(),
            "no Supervisor and no self-update consent means nothing here takes a package"
        );

        // The Client's own Agent consents by default (CLT-self-update-one-lifecycle), so a Client
        // with no Supervisor at all still installs packages — its own.
        let bare: ClientConfig =
            keyed(toml::from_str("endpoint = \"ws://127.0.0.1:1/v1/opamp\"\n").expect("parse"));
        let engine = build_engine(&bare, &shutdown, Spawner::Local).expect("build");
        assert!(
            engine.installs_packages(),
            "the Client's own Agent consents by default"
        );
    }

    /// A tree Supervisor owns its `program/` directory and *nothing inside it*
    /// (PKG-signed-packages-and-delivery). The live tree arrives by renaming a staging directory
    /// over `program/tree`, and a rename cannot replace a directory something else created and
    /// filled — so preparing the program's parent, which is right for a single file, would make
    /// every first install of a tree fail.
    /// Verifies: CLT-plugins-act-through-the-core
    #[tokio::test]
    async fn a_tree_supervisor_prepares_its_root_and_leaves_the_tree_to_the_package() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (_tx, shutdown) = shutdown_channel();
        let config = format!(
            "endpoint = \"ws://127.0.0.1:1/v1/opamp\"\nstate_dir = {state:?}\n\n\
             [[supervisor]]\ntype = \"command\"\nname = \"agent\"\ncommand = \"fluent-bit\"\n\
             program_path = \"bin/fluent-bit\"\n",
            state = dir.path().join("state").to_string_lossy(),
        );
        let parsed: ClientConfig = keyed(toml::from_str(&config).expect("parse"));
        let mut engine = build_engine(&parsed, &shutdown, Spawner::Local).expect("build");

        assert!(
            accepts_packages(&mut engine),
            "a bare name is the consent whether the package is one file or a tree"
        );
        let program_dir = dir.path().join("state/supervisors/agent/program");
        assert!(
            program_dir.is_dir(),
            "the root the tree is renamed into exists"
        );
        assert!(
            !program_dir.join("tree").exists(),
            "nothing occupies the name the first install has to rename onto"
        );
    }

    /// The third case of the rule: refused at startup, not resolved against something.
    /// Verifies: CLT-plugins-act-through-the-core
    #[tokio::test]
    async fn a_program_path_that_is_neither_fails_the_build() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (_tx, shutdown) = shutdown_channel();
        let config: ClientConfig =
            toml::from_str(&config(dir.path(), "./managed-agent", None)).expect("parse");
        let Err(err) = build_engine(&config, &shutdown, Spawner::Local) else {
            panic!("a path that is neither must not start");
        };
        assert!(err.contains("bare file name"), "{err}");
    }

    /// A block that names no program at all is a startup error too — the key moved out of the
    /// plugin's strict parse, and that must not turn a missing one into a default.
    /// Verifies: CLT-plugins-act-through-the-core
    #[tokio::test]
    async fn a_block_without_a_program_fails_the_build() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (_tx, shutdown) = shutdown_channel();
        let config: ClientConfig = toml::from_str(&format!(
            "endpoint = \"ws://127.0.0.1:1/v1/opamp\"\nstate_dir = {state:?}\n\
             [[supervisor]]\ntype = \"command\"\nname = \"agent\"\n",
            state = dir.path().join("state").to_string_lossy(),
        ))
        .expect("parse");
        let Err(err) = build_engine(&config, &shutdown, Spawner::Local) else {
            panic!("a block without a program must not start");
        };
        assert!(err.contains("needs a `command`"), "{err}");
    }

    /// CLT-service-accounts-sysusers-network §25: a directory no block names survives startup —
    /// reported, never reaped.
    /// Startup cannot tell a purge a crash cut short from an operator's deliberate hand edit, and
    /// the destructive reading of that ambiguity would delete an identity and a program that were
    /// not meant to go.
    /// Verifies: CLT-plugins-act-through-the-core, CLT-service-accounts-sysusers-network
    #[tokio::test]
    async fn an_orphaned_supervisor_directory_is_not_reaped_at_startup() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (_tx, shutdown) = shutdown_channel();
        let orphan = dir.path().join("state/supervisors/orphan");
        std::fs::create_dir_all(&orphan).expect("create");
        std::fs::write(orphan.join("instance-uid"), "uid").expect("write");

        let parsed: ClientConfig =
            toml::from_str(&config(dir.path(), "managed-agent", None)).expect("parse");
        build_engine(&parsed, &shutdown, Spawner::Local).expect("build");

        assert!(
            orphan.join("instance-uid").is_file(),
            "an orphaned directory is reported, not deleted"
        );
    }

    /// The start removes a tombstone left behind again, beside the start rather than before it,
    /// and leaves every other orphan in place (CLT-service-accounts-sysusers-network §25).
    /// Verifies: CLT-service-accounts-sysusers-network
    #[tokio::test]
    async fn a_start_removes_a_tombstone_left_behind() {
        let dir = tempfile::tempdir().expect("tempdir");
        let config: ClientConfig =
            toml::from_str(&config(dir.path(), "managed-agent", None)).expect("parse");
        let root = config.supervisors_root();
        let tomb = root.join(crate::reconfigure::tombstone_name("gone"));
        std::fs::create_dir_all(tomb.join("program")).expect("a tombstone");
        std::fs::create_dir_all(root.join("orphan")).expect("an orphan");
        let (_tx, shutdown) = crate::shutdown::shutdown_channel();

        let _engine = build_engine(&config, &shutdown, Spawner::Local).expect("build");

        let gone = async {
            while tomb.exists() {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        };
        tokio::time::timeout(std::time::Duration::from_secs(10), gone)
            .await
            .expect("the tombstone is removed again");
        assert!(root.join("orphan").is_dir(), "an orphan is the operator's");
    }

    /// A tombstone a purge could not delete is reported at startup as a removed Supervisor's that
    /// is removed again, apart from the orphans the operator removes; the report itself deletes
    /// nothing (CLT-service-accounts-sysusers-network §25).
    /// Verifies: CLT-service-accounts-sysusers-network
    #[test]
    fn a_tombstone_left_behind_is_reported_at_startup() {
        #[derive(Clone, Default)]
        struct Captured(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);
        impl std::io::Write for Captured {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.0.lock().expect("lock").extend_from_slice(bytes);
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let captured = Captured::default();
        let writer = captured.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish();
        let dir = tempfile::tempdir().expect("tempdir");
        let config: ClientConfig =
            toml::from_str(&config(dir.path(), "managed-agent", None)).expect("parse");
        let tomb = config
            .supervisors_root()
            .join(crate::reconfigure::tombstone_name("gone"));
        std::fs::create_dir_all(&tomb).expect("create");
        std::fs::write(tomb.join("instance-uid"), "uid").expect("write");

        tracing::subscriber::with_default(subscriber, || report_orphaned_supervisor_dirs(&config));

        let log = String::from_utf8(captured.0.lock().expect("lock").clone()).expect("utf-8");
        let reported: Vec<&str> = log
            .lines()
            .filter(|line| line.contains(&tomb.display().to_string()))
            .collect();
        assert_eq!(reported.len(), 1, "{log}");
        assert!(
            reported[0].contains("tombstone of a removed supervisor"),
            "{log}"
        );
        assert!(reported[0].contains("removing it again"), "{log}");
        assert!(tomb.join("instance-uid").is_file(), "reported, not deleted");
    }

    /// The self-Agent's effective configuration is its own file, not an echo of a stored offer:
    /// the first report carries `supervisor.toml`'s (redacted) text, which is what fills the fleet
    /// view's empty column for every Client.
    #[tokio::test]
    async fn the_self_agent_reports_its_file_as_the_effective_configuration() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (_tx, shutdown) = shutdown_channel();
        let path = dir.path().join("supervisor.toml");
        std::fs::write(
            &path,
            format!(
                "# written by the operator\nendpoint = \"ws://127.0.0.1:1/v1/opamp\"\n\
                 state_dir = {state:?}\n[auth]\nbearer_token = \"s3cret\"\n",
                state = dir.path().join("state").to_string_lossy(),
            ),
        )
        .expect("write");
        let config = ClientConfig::load(&path).expect("load");
        let mut engine = build_engine(&config, &shutdown, Spawner::Local).expect("build");

        let reports = engine.poll_reports();
        let effective = reports[SELF_AGENT_INDEX]
            .effective_config
            .as_ref()
            .expect("the first report is a full one and carries the effective configuration");
        let map = &effective.config_map.as_ref().expect("map").config_map;
        let body = String::from_utf8(map["supervisor.toml"].body.clone()).expect("utf-8");
        assert!(body.contains("# written by the operator"), "{body}");
        assert!(body.contains("endpoint = \"ws://127.0.0.1:1/v1/opamp\""));
        assert!(
            !body.contains("s3cret"),
            "a credential must never leave the host: {body}"
        );
    }

    /// A stored configuration as a remote configuration left it: `fleet` and the roled `ruleset`
    /// as entry files, `.supplementary` naming the role, and the `.pb` beside them.
    fn store_offer(supervisor_dir: &std::path::Path) -> std::path::PathBuf {
        use crate::supervisor::ports::AgentStorage as _;
        let storage = Storage::new(supervisor_dir.to_path_buf()).expect("storage");
        let entry = |body: &str, role: &str| hivevm_opamp::proto::AgentConfigObject {
            body: body.as_bytes().to_vec(),
            role: role.to_string(),
            content_type: String::new(),
        };
        storage
            .store_remote_config(&hivevm_opamp::proto::AgentRemoteConfig {
                config: Some(hivevm_opamp::proto::AgentConfigMap {
                    config_map: std::collections::HashMap::from([
                        ("fleet".to_string(), entry("receivers: {}\n", "")),
                        ("ruleset".to_string(), entry("rules: []\n", "rules")),
                        ("edited".to_string(), entry("server: 1\n", "")),
                    ]),
                }),
                config_hash: b"stored".to_vec(),
            })
            .expect("store");
        storage.config_dir()
    }

    /// One `command` Supervisor named `agent`, with `names` in `[supervisors]
    /// remote_config_disabled` and, when given, the Client's own `name`.
    fn listed_config(root: &std::path::Path, names: &str, name: Option<&str>) -> ClientConfig {
        toml::from_str(&format!(
            "endpoint = \"ws://127.0.0.1:1/v1/opamp\"\nstate_dir = {state:?}\n{own}\
             [supervisors]\nremote_config_disabled = {names}\n\
             [[supervisor]]\ntype = \"command\"\nname = \"agent\"\ncommand = \"managed-agent\"\n",
            state = root.join("state").to_string_lossy(),
            own = name.map(|n| format!("name = {n:?}\n")).unwrap_or_default(),
        ))
        .expect("parse")
    }

    /// A listed name no block carries starts the Client and earns one notice naming it; one equal
    /// to the Client's own name says that Agent is not covered
    /// (CLT-supervisor-set-and-log-level §29).
    /// Verifies: CLT-supervisor-set-and-log-level
    #[tokio::test]
    async fn a_listed_name_without_a_block_is_a_notice_not_a_refusal() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (_tx, shutdown) = shutdown_channel();
        let config = listed_config(dir.path(), "[\"agent\", \"later\"]", None);
        build_engine(&config, &shutdown, Spawner::Local).expect("a name without a block starts");
        let notices = remote_config_disabled_notices(&config);
        assert_eq!(notices.len(), 1, "{notices:?}");
        assert!(notices[0].contains("\"later\""), "{notices:?}");
        assert!(
            notices[0].contains("no [[supervisor]] block"),
            "{notices:?}"
        );
    }

    /// Switching off takes the Server's last configuration out of force before the kind starts:
    /// the entry files it wrote and `.supplementary` go while their bytes are still the stored
    /// ones, an overwritten entry and an operator's own file stay, and the `.pb` goes
    /// (CLT-supervisor-set-and-log-level §11).
    /// Verifies: CLT-supervisor-set-and-log-level
    #[tokio::test]
    async fn a_listed_supervisor_drops_the_stored_remote_config_and_keeps_the_operators_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (_tx, shutdown) = shutdown_channel();
        let config = listed_config(dir.path(), "[\"agent\"]", None);
        let supervisor_dir = config.supervisor_dir("agent");
        let config_dir = store_offer(&supervisor_dir);
        assert!(config_dir
            .join(crate::platform::storage::SUPPLEMENTARY_FILE)
            .is_file());
        std::fs::write(config_dir.join("edited"), "operator: 1\n").expect("overwrite");
        std::fs::write(config_dir.join("local.yaml"), "mine: 1\n").expect("operator's file");

        build_engine(&config, &shutdown, Spawner::Local).expect("build");

        assert!(!supervisor_dir.join("remote-config.pb").exists());
        assert!(!config_dir.join("fleet").exists());
        assert!(!config_dir.join("ruleset").exists());
        assert!(!config_dir
            .join(crate::platform::storage::SUPPLEMENTARY_FILE)
            .exists());
        assert_eq!(
            std::fs::read_to_string(config_dir.join("edited")).expect("kept"),
            "operator: 1\n"
        );
        assert_eq!(
            std::fs::read_to_string(config_dir.join("local.yaml")).expect("kept"),
            "mine: 1\n"
        );
    }

    /// A stored configuration whose files cannot be removed stops the Supervisor before its kind
    /// starts on them, and at startup that fails the whole Client: it fails closed rather than run
    /// the Server's configuration under a switch that says it does not
    /// (CLT-supervisor-set-and-log-level §32).
    /// Verifies: CLT-supervisor-set-and-log-level
    #[tokio::test]
    async fn a_stored_remote_config_that_cannot_be_removed_fails_startup() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (_tx, shutdown) = shutdown_channel();
        let config = listed_config(dir.path(), "[\"agent\"]", None);
        let supervisor_dir = config.supervisor_dir("agent");
        let config_dir = store_offer(&supervisor_dir);
        // An entry the stored map names that cannot be read, and so cannot be compared or removed.
        std::fs::remove_file(config_dir.join("fleet")).expect("remove");
        std::fs::create_dir(config_dir.join("fleet")).expect("in the way");

        let Err(err) = build_engine(&config, &shutdown, Spawner::Local) else {
            panic!("started over a stored configuration it could not remove");
        };
        assert!(
            err.contains("\"agent\"")
                && err.contains("cannot remove the stored remote configuration"),
            "{err}"
        );
        assert!(supervisor_dir.join("remote-config.pb").is_file());
    }

    /// A stored `.pb` that does not decode is deleted, and `config/` is left exactly as it is,
    /// since nothing says which of its files the Server wrote
    /// (CLT-supervisor-set-and-log-level §32).
    /// Verifies: CLT-supervisor-set-and-log-level
    #[tokio::test]
    async fn an_undecodable_stored_remote_config_is_deleted_and_config_is_left_alone() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (_tx, shutdown) = shutdown_channel();
        let config = listed_config(dir.path(), "[\"agent\"]", None);
        let supervisor_dir = config.supervisor_dir("agent");
        let config_dir = store_offer(&supervisor_dir);
        std::fs::write(supervisor_dir.join("remote-config.pb"), [0xff; 7]).expect("garble");

        build_engine(&config, &shutdown, Spawner::Local).expect("build");

        assert!(!supervisor_dir.join("remote-config.pb").exists());
        for kept in [
            "fleet",
            "ruleset",
            "edited",
            crate::platform::storage::SUPPLEMENTARY_FILE,
        ] {
            assert!(config_dir.join(kept).is_file(), "{kept} was touched");
        }
    }

    /// A listed Supervisor restarted over a stored configuration reports no status and no hash,
    /// and declares neither remote-configuration capability (CLT-supervisor-set-and-log-level §30
    /// and §32).
    /// Verifies: CLT-supervisor-set-and-log-level
    #[tokio::test]
    async fn a_listed_supervisor_reports_no_remote_config_status_after_a_restart() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (_tx, shutdown) = shutdown_channel();
        let config = listed_config(dir.path(), "[\"agent\"]", None);
        store_offer(&config.supervisor_dir("agent"));

        let mut engine = build_engine(&config, &shutdown, Spawner::Local).expect("build");
        let report = &engine.poll_reports()[SELF_AGENT_OFFSET];
        assert!(report.remote_config_status.is_none(), "{report:?}");
        assert_eq!(
            report.capabilities
                & (AgentCapabilities::AcceptsRemoteConfig as u64
                    | AgentCapabilities::ReportsRemoteConfig as u64),
            0
        );

        // Unlisted, the same stored configuration is restored as applied.
        let (_tx, shutdown) = shutdown_channel();
        let other = tempfile::tempdir().expect("tempdir");
        let unlisted = listed_config(other.path(), "[]", None);
        store_offer(&unlisted.supervisor_dir("agent"));
        let mut engine = build_engine(&unlisted, &shutdown, Spawner::Local).expect("build");
        let status = engine.poll_reports()[SELF_AGENT_OFFSET]
            .remote_config_status
            .clone()
            .expect("restored");
        assert_eq!(status.last_remote_config_hash, b"stored");
    }

    /// The switch covers Supervisors only: the Client's own name in the list earns a notice, and
    /// its Agent still declares `AcceptsRemoteConfig` for its Supervisor set
    /// (CLT-supervisor-set-and-log-level §29 and out of scope).
    /// Verifies: CLT-supervisor-set-and-log-level
    #[tokio::test]
    async fn the_clients_own_agent_keeps_accepting_its_supervisor_set_when_its_name_is_listed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (_tx, shutdown) = shutdown_channel();
        let config = listed_config(dir.path(), "[\"edge-1\"]", Some("edge-1"));
        let notices = remote_config_disabled_notices(&config);
        assert_eq!(notices.len(), 1, "{notices:?}");
        assert!(
            notices[0].contains("\"edge-1\"") && notices[0].contains("own Agent is not covered"),
            "{notices:?}"
        );
        let mut engine = build_engine(&config, &shutdown, Spawner::Local).expect("build");
        let reports = engine.poll_reports();
        let own = reports[SELF_AGENT_INDEX].capabilities;
        assert_ne!(own & AgentCapabilities::AcceptsRemoteConfig as u64, 0);
        assert_ne!(own & AgentCapabilities::ReportsRemoteConfig as u64, 0);
        assert_ne!(
            reports[SELF_AGENT_OFFSET].capabilities & AgentCapabilities::AcceptsRemoteConfig as u64,
            0,
            "an unlisted Supervisor keeps it too"
        );
    }

    /// One `command` Supervisor named `agent`, with `[supervisors] server_manages_set` as given.
    fn kept_set_config(root: &std::path::Path, server_manages_set: bool) -> ClientConfig {
        toml::from_str(&format!(
            "endpoint = \"ws://127.0.0.1:1/v1/opamp\"\nstate_dir = {state:?}\n\
             [supervisors]\nserver_manages_set = {server_manages_set}\n\
             [[supervisor]]\ntype = \"command\"\nname = \"agent\"\ncommand = \"managed-agent\"\n",
            state = root.join("state").to_string_lossy(),
        ))
        .expect("parse")
    }

    /// On a host that keeps its set, the set the Client's own Agent stored before is removed at
    /// start — the `.pb` and the unchanged entry copies, not a copy changed since — and is not
    /// reported; the Agent declares neither remote-configuration bit. With the key `true` the same
    /// stored set is restored as applied (CLT-supervisor-set-and-log-level §22 and §24).
    /// Verifies: CLT-supervisor-set-and-log-level
    #[tokio::test]
    async fn a_host_that_keeps_its_set_drops_the_stored_set_and_reports_no_status() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (_tx, shutdown) = shutdown_channel();
        let config = kept_set_config(dir.path(), false);
        let config_dir = store_offer(&config.state_dir);
        std::fs::write(config_dir.join("edited"), "changed: 1\n").expect("change a copy");

        let mut engine = build_engine(&config, &shutdown, Spawner::Local).expect("build");

        assert!(!config.state_dir.join("remote-config.pb").exists());
        assert!(!config_dir.join("fleet").exists());
        assert!(!config_dir.join("ruleset").exists());
        assert!(config_dir.join("edited").is_file(), "a changed copy stays");
        let reports = engine.poll_reports();
        let own = &reports[SELF_AGENT_INDEX];
        assert!(own.remote_config_status.is_none(), "{own:?}");
        assert_eq!(
            own.capabilities
                & (AgentCapabilities::AcceptsRemoteConfig as u64
                    | AgentCapabilities::ReportsRemoteConfig as u64),
            0
        );
        assert_ne!(
            reports[SELF_AGENT_OFFSET].capabilities & AgentCapabilities::AcceptsRemoteConfig as u64,
            0,
            "a Supervisor keeps taking its own configuration"
        );

        let (_tx, shutdown) = shutdown_channel();
        let other = tempfile::tempdir().expect("tempdir");
        let managed = kept_set_config(other.path(), true);
        // The stored set carries the file's block, or it is not restored as applied
        // (CLT-supervisor-set-and-log-level §20).
        {
            use crate::supervisor::ports::AgentStorage as _;
            let block = "[[supervisor]]\ntype = \"command\"\nname = \"agent\"\n\
                         command = \"managed-agent\"\n";
            Storage::new(managed.state_dir.clone())
                .expect("storage")
                .store_remote_config(&hivevm_opamp::proto::AgentRemoteConfig {
                    config: Some(hivevm_opamp::proto::AgentConfigMap {
                        config_map: std::collections::HashMap::from([(
                            "fleet".to_string(),
                            hivevm_opamp::proto::AgentConfigObject {
                                body: block.as_bytes().to_vec(),
                                ..Default::default()
                            },
                        )]),
                    }),
                    config_hash: b"stored".to_vec(),
                })
                .expect("store");
        }
        let mut engine = build_engine(&managed, &shutdown, Spawner::Local).expect("build");
        let status = engine.poll_reports()[SELF_AGENT_INDEX]
            .remote_config_status
            .clone()
            .expect("restored");
        assert_eq!(status.last_remote_config_hash, b"stored");
        assert!(managed.state_dir.join("remote-config.pb").is_file());
    }

    /// A `remote-config.pb` that cannot be read or deleted is a warning, not a refusal: nothing
    /// runs on it, and it is still not reported (CLT-supervisor-set-and-log-level §24).
    /// Verifies: CLT-supervisor-set-and-log-level
    #[tokio::test]
    async fn a_stored_set_that_cannot_be_removed_does_not_stop_startup() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (_tx, shutdown) = shutdown_channel();
        let config = kept_set_config(dir.path(), false);
        std::fs::create_dir_all(config.state_dir.join("remote-config.pb")).expect("in the way");

        let mut engine =
            build_engine(&config, &shutdown, Spawner::Local).expect("starts all the same");
        let own = &engine.poll_reports()[SELF_AGENT_INDEX];
        assert!(own.remote_config_status.is_none(), "{own:?}");
    }

    /// `remote-config.pb` goes before the copies, so a copy that cannot be removed leaves no hash
    /// behind: switched back on, the next start reports none (CLT-supervisor-set-and-log-level §24
    /// and §27).
    /// Verifies: CLT-supervisor-set-and-log-level
    #[tokio::test]
    async fn a_copy_that_cannot_be_removed_still_leaves_no_hash_to_report() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (_tx, shutdown) = shutdown_channel();
        let config = kept_set_config(dir.path(), false);
        let config_dir = store_offer(&config.state_dir);
        // An entry the stored map names that cannot be read, and so cannot be compared or removed.
        std::fs::remove_file(config_dir.join("fleet")).expect("remove");
        std::fs::create_dir(config_dir.join("fleet")).expect("in the way");

        build_engine(&config, &shutdown, Spawner::Local).expect("starts all the same");
        assert!(!config.state_dir.join("remote-config.pb").exists());
        assert!(
            !config_dir.join("ruleset").exists(),
            "the other copies still go"
        );

        let (_tx, shutdown) = shutdown_channel();
        let managed = kept_set_config(dir.path(), true);
        let mut engine = build_engine(&managed, &shutdown, Spawner::Local).expect("build");
        let own = &engine.poll_reports()[SELF_AGENT_INDEX];
        assert!(own.remote_config_status.is_none(), "{own:?}");
        assert_ne!(
            own.capabilities & AgentCapabilities::AcceptsRemoteConfig as u64,
            0
        );
    }

    /// A stored set that does not decode is deleted, and `config/` is left as it is
    /// (CLT-plugins-act-through-the-core §29).
    /// Verifies: CLT-supervisor-set-and-log-level
    #[tokio::test]
    async fn an_undecodable_stored_set_is_deleted_and_config_is_left_alone() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (_tx, shutdown) = shutdown_channel();
        let config = kept_set_config(dir.path(), false);
        let config_dir = store_offer(&config.state_dir);
        std::fs::write(config.state_dir.join("remote-config.pb"), [0xff; 7]).expect("garble");

        let mut engine = build_engine(&config, &shutdown, Spawner::Local).expect("build");

        assert!(!config.state_dir.join("remote-config.pb").exists());
        for kept in [
            "fleet",
            "ruleset",
            "edited",
            crate::platform::storage::SUPPLEMENTARY_FILE,
        ] {
            assert!(config_dir.join(kept).is_file(), "{kept} was touched");
        }
        assert!(engine.poll_reports()[SELF_AGENT_INDEX]
            .remote_config_status
            .is_none());
    }

    /// The removal is logged once naming the stored hash, and a set offered to the built Client
    /// anyway is logged once per hash (CLT-supervisor-set-and-log-level §23 and §24).
    /// Verifies: CLT-supervisor-set-and-log-level
    #[tokio::test]
    async fn the_removed_stored_set_is_logged_naming_its_hash() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (_tx, shutdown) = shutdown_channel();
        let config = kept_set_config(dir.path(), false);
        store_offer(&config.state_dir);
        let ((), log) = crate::test_support::capture_logs(|| {
            let mut engine = build_engine(&config, &shutdown, Spawner::Local).expect("build");
            let uid = engine.poll_reports()[SELF_AGENT_INDEX].instance_uid.clone();
            for hash in [b"set-a", b"set-a", b"set-b", b"set-a"] {
                engine.handle(&hivevm_opamp::proto::ServerToAgent {
                    instance_uid: uid.clone(),
                    remote_config: Some(hivevm_opamp::proto::AgentRemoteConfig {
                        config: None,
                        config_hash: hash.to_vec(),
                    }),
                    ..Default::default()
                });
            }
            assert!(
                engine.take_self_config().is_none(),
                "a set reached the apply"
            );
        });
        let removed: Vec<&str> = log
            .lines()
            .filter(|line| line.contains("removed the stored supervisor set"))
            .collect();
        assert_eq!(removed.len(), 1, "{log}");
        assert!(removed[0].contains(&hex::encode(b"stored")), "{log}");
        let ignored: Vec<&str> = log
            .lines()
            .filter(|line| line.contains("ignoring a supervisor set"))
            .collect();
        assert_eq!(ignored.len(), 2, "{log}");
        assert!(ignored[0].contains(&hex::encode(b"set-a")), "{log}");
        assert!(ignored[1].contains(&hex::encode(b"set-b")), "{log}");
    }

    /// The notice for the Client's own name in `remote_config_disabled`
    /// (CLT-supervisor-set-and-log-level §29) points at `server_manages_set`, and on a host that
    /// keeps its set says the set is the host's already (CLT-supervisor-set-and-log-level).
    /// Verifies: CLT-supervisor-set-and-log-level
    #[test]
    fn the_own_name_notice_points_at_server_manages_set() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut config = listed_config(dir.path(), "[\"edge-1\"]", Some("edge-1"));
        let notices = remote_config_disabled_notices(&config);
        assert!(
            notices[0].contains("server_manages_set = false stops that"),
            "{notices:?}"
        );
        config.supervisor_defaults.server_manages_set = false;
        let notices = remote_config_disabled_notices(&config);
        assert!(
            notices[0].contains("own Agent is not covered")
                && notices[0].contains("already keeps its supervisor set"),
            "{notices:?}"
        );
    }

    /// The place a kind names for its member reaches the install, and a `program_path` still makes
    /// it a tree (PKG-signed-packages-and-delivery §55).
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn a_kinds_member_reaches_the_single_file_install() {
        use crate::supervisor::ports::InstallTarget;
        let dir = std::path::Path::new("/supervisors/agent");
        let program = dir.join("program/agent");
        match super::install_target(None, Some("usr/bin/agent"), &[], dir, &program) {
            InstallTarget::Binary { path, member } => {
                assert_eq!(path, program);
                assert_eq!(member, Some("usr/bin/agent"));
            }
            other => panic!("a single file, not {other:?}"),
        }
        assert!(matches!(
            super::install_target(None, None, &[], dir, &program),
            InstallTarget::Binary { member: None, .. }
        ));
        assert!(matches!(
            super::install_target(
                Some("bin/agent".into()),
                Some("usr/bin/agent"),
                &[],
                dir,
                &program
            ),
            InstallTarget::Tree { .. }
        ));
    }
}
