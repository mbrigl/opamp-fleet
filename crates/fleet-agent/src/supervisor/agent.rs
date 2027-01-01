//! One Agent's state machine: builds `AgentToServer` reports and reacts to `ServerToAgent`
//! replies.
//!
//! Transport-agnostic on purpose (SEC-tls13-transports-bounded): the WebSocket and plain-HTTP loops
//! feed the same state machine, so transport is carriage, never semantics. The
//! [`Engine`](crate::engine) carries n of these over one connection (CLT-modes-and-gateway-bounds,
//! CLT-plugins-act-through-the-core) — a Supervisor-backed Agent and the self-Agent fallback are
//! the same state machine.

mod connection_settings;
mod description;
mod packages;
mod remote_config;

use std::time::Duration;

use hivevm_opamp::proto::{
    AgentCapabilities, AgentDescription, AgentRemoteConfig, AgentToServer, AvailableComponents,
    CommandStatus, CommandStatuses, CommandType, ComponentHealth, ConnectionSettingsOffers,
    ConnectionSettingsStatuses, EffectiveConfig, PackageDownloadDetails, PackageStatuses,
    RemoteConfigStatuses, ServerCapabilities, ServerToAgent,
};
use hivevm_opamp::uid::InstanceUid;
use tracing::{error, info, warn};

use crate::supervisor::ports::{
    AgentStorage, AuditRecord, HighWaterMarks, HostFacts, InstalledPackage, PackageFloors,
};

use connection_settings::{carries_settings, settings_status};
use hivevm_opamp::client::protocol::{AgentProtocol, ReportContent};
pub use packages::PackageDownload;
use remote_config::config_status;

/// The base Capability Set every Agent of this Client declares (see docs/CONFORMANCE.md).
/// Individual Agents declare more via [`AgentState::declare_capability`] — e.g. heartbeats when
/// enabled, restartability only where a Managed Process exists.
pub const AGENT_CAPABILITIES: u64 = AgentCapabilities::ReportsStatus as u64
    | AgentCapabilities::AcceptsRemoteConfig as u64
    | AgentCapabilities::ReportsEffectiveConfig as u64
    | AgentCapabilities::ReportsRemoteConfig as u64
    | AgentCapabilities::ReportsHealth as u64
    | AgentCapabilities::AcceptsOpAmpConnectionSettings as u64
    | AgentCapabilities::ReportsConnectionSettingsStatus as u64
    // The Agent's own telemetry (CLT-client-measures). Declared unconditionally, unlike the
    // capabilities that describe something this end *has*: these say the Client can report to a
    // destination the Server names, which is true before any destination exists — and declaring
    // them only once one is in force would mean the Server could never make the first offer.
    | AgentCapabilities::ReportsOwnMetrics as u64
    | AgentCapabilities::ReportsOwnTraces as u64
    | AgentCapabilities::ReportsOwnLogs as u64;

/// What a Supervisor's Agent declares when the operator switched its remote configuration off
/// (CLT-supervisor-set-and-log-level §30): the base set without either remote-configuration bit.
pub const AGENT_CAPABILITIES_WITHOUT_REMOTE_CONFIG: u64 = AGENT_CAPABILITIES
    & !(AgentCapabilities::AcceptsRemoteConfig as u64
        | AgentCapabilities::ReportsRemoteConfig as u64);

/// What a handled `ServerToAgent` asks of the transport loop.
#[derive(Debug, Default, PartialEq)]
pub struct Handled {
    /// Something changed that the Server must hear about now (a config outcome, a demanded full
    /// report) — send the next report immediately instead of waiting for the poll interval.
    pub send_report: bool,
    /// The Server is throttling us (`UNAVAILABLE` + retry info): back off this long first.
    pub retry_after: Option<Duration>,
    /// A connection-settings offer to verify by actually connecting
    /// (SEC-connection-settings-never-plaintext). The state machine has already acknowledged
    /// `APPLYING`; the transport owns the verification, the switch, and reporting the outcome back
    /// through the [`Engine`](crate::engine).
    pub connection_offer: Option<ConnectionSettingsOffers>,
    /// A package to download, verify, and hand to the Supervisor
    /// (PKG-signed-packages-and-delivery). The state machine has acknowledged `Installing`; the
    /// transport owns the download and verification.
    pub package_download: Option<PackageDownload>,
    /// The package offer was refused and its aggregate echoed at once: a terminal failure, whose
    /// echo the Client Agent records for its own package (CLT-self-update-one-lifecycle
    /// §38).
    pub refused_offer: bool,
    /// The Server went back to offering the version on probation: the Client's own Agent no
    /// longer installs the other version it took before, and the Engine drops what it holds of
    /// it: the package hash of that version (CLT-self-update-one-lifecycle §31).
    pub dropped_self_update: Option<Vec<u8>>,
    /// The Supervisor is offered a set without its package: its process adapter stops the
    /// Managed Process and deletes the package and the kind's data
    /// (PKG-uninstall-explicit-until-put-back §8). The state machine reports `Uninstalling`.
    pub package_removal: bool,
}

/// The Agent type the Client's own Agent presents as `service.name` (CLT-client-measures,
/// CLT-installed-service-and-layout), stated by the contract too, so the Server reads the same
/// string.
///
/// It is also the shipped program's name and its configuration file's
/// (CLT-installed-service-and-layout) — see
/// [`layout::COMPONENT`](crate::service::layout::COMPONENT), which holds the same string as a
/// **separate** constant. It is *not* the service's name: CLT-service-accounts-sysusers-network §17
/// gives the service the product's name, and CLT-service-accounts-sysusers-network §6 keeps this
/// one off [`PRODUCT_NAME`](crate::product::PRODUCT_NAME) deliberately — the archive member a
/// self-update extracts is the same in every variant build, which is what lets one published
/// package Set serve them all. Derive this from the product and the fleet carries N products where
/// it has one.
///
/// The package that carries this Client is named after the type, and the self-update takes no other
/// name (CLT-self-update-one-lifecycle).
///
/// The Client states it itself, as it states [`SUPERVISOR_PREFIX`], and a test holds both to
/// `fleet_protocol::attributes` (DEV-libraries-packaged-before-published §12).
pub const CLIENT_AGENT_TYPE: &str = "supervisor";

/// The namespace that is the Supervisor's own statement, which neither a Managed Process nor an
/// operator's `[attributes]` may state (CLT-client-measures §8 and §10). The Client states it
/// itself, and a test holds it to `fleet_protocol::attributes::SUPERVISOR_PREFIX`
/// (DEV-libraries-packaged-before-published §12).
pub const SUPERVISOR_PREFIX: &str = "supervisor.";

pub struct AgentState {
    /// What OpAMP defines about this Agent: identity, sequence numbers, the two Capability Sets,
    /// what the next report owes, and the status messages
    /// (DEV-communication-libraries-count-senders).
    protocol: AgentProtocol,
    /// What this Client reports about it.
    local: Local,
    storage: Box<dyn AgentStorage>,
    /// A received configuration awaiting dispatch to the process adapter.
    pending_apply: Option<AgentRemoteConfig>,
    /// The self-Agent's configuration in flight (CLT-supervisor-set-and-log-level §11): stored
    /// only once the apply succeeded, so a Client restarted mid-apply reports nothing as applied
    /// and is re-offered — a status of `APPLIED` on restart must mean the file was actually
    /// rewritten.
    applying: Option<AgentRemoteConfig>,
    /// A Server-commanded restart awaiting dispatch to the process adapter.
    pending_restart: bool,
    /// The last restart the Server commanded and where it stands, as the Agent reports it
    /// (opamp-spec v0.21.0). A repeat of its identifier restarts nothing.
    last_command: Option<CommandStatus>,
    /// The SHA-256 of each remote configuration hash ignored since start, when the operator
    /// switched remote configuration off for this Agent (CLT-plugins-act-through-the-core); `None`
    /// when it takes them. A digest and not the hash itself, and at most [`IGNORED_CONFIGS_CAP`] of
    /// them, because the hash is whatever the Server sends.
    ignored_configs: Option<std::collections::HashSet<[u8; 32]>>,
}

/// How many ignored remote configuration hashes a Supervisor with remote configuration switched
/// off remembers before it starts over (CLT-supervisor-set-and-log-level §31).
const IGNORED_CONFIGS_CAP: usize = 1024;

/// A Server-sent hash as a log field: hex, cut after its first 32 bytes, since its length is the
/// Server's to choose.
fn logged_hash(hash: &[u8]) -> String {
    const SHOWN: usize = 32;
    if hash.len() > SHOWN {
        format!("{}…", hex::encode(&hash[..SHOWN]))
    } else {
        hex::encode(hash)
    }
}

/// What this Client reports about one Agent, and the package bookkeeping behind its status — the
/// content the protocol asks for (DEV-communication-libraries-count-senders).
struct Local {
    /// What the host says about itself (CLT-client-measures).
    host: Box<dyn HostFacts>,
    /// The operator's name for this Agent, reported as `service.instance.name`
    /// (CLT-client-measures): the `[[supervisor]]` block's `name`, or the top-level one for the
    /// Client's own Agent. Never `service.name` — that is the type below.
    instance_name: String,
    /// The Agent *type*, reported as `service.name`: the Supervisor's alone, which a Managed
    /// Process reporting one of its own never replaces (CLT-client-measures).
    service_name: String,
    start_time_ns: u64,
    /// The last stored remote configuration; what `effective_config` echoes unless the Managed
    /// Process reported its own.
    applied: Option<AgentRemoteConfig>,
    /// A Managed Process stands behind this Agent: a received configuration is acknowledged
    /// `APPLYING` and handed to the process adapter; `APPLIED`/`FAILED` follow its outcome.
    managed: bool,
    /// The Managed Process's health — derived or self-reported (CLT-plugins-act-through-the-core).
    /// Absent for the self-Agent, whose health is being alive.
    process_health: Option<ComponentHealth>,
    /// The Managed Process's self-reported description, folded into ours (goal 16).
    process_description: Option<AgentDescription>,
    /// The Managed Process's self-reported effective configuration; replaces the echo.
    process_effective_config: Option<EffectiveConfig>,
    /// The Managed Process's available components, relayed from the Supervisor Endpoint.
    /// Routine reports carry only the hash; the full map goes out when the Server asks.
    available_components: Option<AvailableComponents>,
    /// The pid of the Managed Process while it runs (CLT-client-measures) — what own metrics are
    /// sampled from. `None` for the Client's own Agent, whose process is this one, and for a
    /// Supervisor between restarts.
    process_pid: Option<u32>,
    /// Whether this Agent's Managed Process is updated from Server-offered packages
    /// (PKG-signed-packages-and-delivery). Which package that is, is the Server's choice — this
    /// side only consents.
    accepts_packages: bool,
    /// The only package name this Agent will install (CLT-self-update-one-lifecycle); `None` takes
    /// whichever top-level package the Server offers, which is what a Supervisor does.
    expected_package: Option<String>,
    /// The name of the top-level package the Server last offered. Learned from the offer, not
    /// configured: it keys the reported `PackageStatuses` map, which the Baseline requires to name
    /// every package the Agent has or is processing.
    offered_name: Option<String>,
    /// The package currently installed, persisted across restarts.
    installed_package: Option<InstalledPackage>,
    /// Progress of the artifact download in flight (PKG-signed-packages-and-delivery), reported as
    /// `Downloading` with `PackageDownloadDetails`; `None` once the bytes are on disk.
    /// `[Development]` upstream.
    downloading: Option<PackageDownloadDetails>,
    /// The package hash currently downloading/installing, so a repeated offer of the same hash is
    /// not re-entered while it is in flight.
    installing: Option<PackageDownload>,
    /// The `all_packages_hash` last offered, echoed as `server_provided_all_packages_hash` once
    /// the Agent's package reaches a terminal state — which is what stops the Server re-offering.
    offered_all_packages_hash: Vec<u8>,
    /// What the Agent reports as `server_provided_all_packages_hash`: the offered aggregate once
    /// terminal, empty (or the previous value) while an install is in flight.
    echoed_all_packages_hash: Vec<u8>,
    /// The aggregate of the failure a Supervisor recorded in its state, while the record stands
    /// (CLT-supervisor-set-and-log-level).
    recorded_echo: Option<Vec<u8>>,
    /// The version and hash the Server last offered for this Agent's package — reported as
    /// `server_offered_version`/`server_offered_hash` (the Baseline requires them while
    /// installing or after a failure).
    server_offered: Option<(String, Vec<u8>)>,
    /// The last install failure for this Agent's package, reported alongside the status — or,
    /// while it is `Installing`, why it waits for the second service
    /// (CLT-service-accounts-sysusers-network §17).
    package_error: String,
    /// A failure in processing the *offer itself* rather than one package — the Baseline's
    /// `PackageStatuses.error_message`, "set if the Agent encountered an error when processing the
    /// PackagesAvailable message and that error is not related to any particular single package".
    offer_error: String,
    /// Operator-defined attributes from `supervisor.toml` (SRV-configurations-compose-one-map),
    /// reported as non-identifying attributes so Selectors can target them. Reported attributes win
    /// on key collision.
    configured_attributes: Vec<(String, String)>,
    /// Whether this Client holds both package keys, and this Agent therefore reports
    /// `opamp_fleet.package.signature = ed25519+ml-dsa-65` (SEC-post-quantum-hybrid §22).
    hybrid_signatures: bool,
    /// The deployment's `service.namespace`, when it has one. The Baseline asks for it "if it is
    /// used in the environment where the Agent runs" — which only an operator knows, so it is
    /// configured rather than detected, and absent until it is set.
    namespace: Option<String>,
    /// Handling an offer changed the package status; the protocol is told once it is done.
    package_status_owed: bool,
    /// The high-water marks every Supervisor of this Client shares
    /// (PKG-versions-high-water-mark-floor §8): an offer below its Agent type's mark is refused,
    /// and an `Installed` raises it. `None` for the Client's own Agent, which keeps no mark
    /// (PKG-versions-high-water-mark-floor §21).
    high_water: Option<std::sync::Arc<dyn HighWaterMarks>>,
    /// The floor of each Agent type this Client keeps (PKG-versions-high-water-mark-floor §17): a
    /// Supervisor refuses an offer below its type's floor, and its health says when what it runs
    /// lies below it. The Client's own Agent is held to its floor by the self-update
    /// (PKG-versions-high-water-mark-floor §21).
    floors: Option<std::sync::Arc<dyn PackageFloors>>,
    /// The record this Agent's refusals go on (SEC-audit-records-chained §18); `None` until
    /// the Engine hands it over.
    audit: Option<std::sync::Arc<dyn AuditRecord>>,
    /// What the health last said about the floor (PKG-versions-high-water-mark-floor §19): empty
    /// while the installed version is at or above it.
    below_floor: String,
    /// What the health says about a panic of an earlier run of this version
    /// (CLT-panic-logged-ended-reported §7): empty for every Agent but the Client's own.
    panicked: String,
    /// While this version of the Client is on probation, the status its own package reports in
    /// place of `Installed`: `on probation until <time>`
    /// (CLT-self-update-one-lifecycle §31). `None` for every Agent but the Client's
    /// own, and from its commit on.
    probation: Option<String>,
    /// The aggregate of an offer of the version on probation, which the commit echoes
    /// (CLT-self-update-one-lifecycle §32). An offer of anything else drops it.
    probation_echo: Option<Vec<u8>>,
    /// The Supervisor deletes its package, offered a set without it
    /// (PKG-uninstall-explicit-until-put-back §11): the package reports `Uninstalling`.
    uninstalling: bool,
    /// Why the last uninstall failed (PKG-uninstall-explicit-until-put-back §13), reported as
    /// `UninstallFailed` until another uninstall begins or a Package is offered; empty otherwise.
    uninstall_error: String,
}

impl AgentState {
    /// Restores identity and configuration from storage, so a restart reports the same Agent with
    /// the same applied config hash — and is therefore not reconfigured redundantly.
    ///
    /// `instance_name` is the operator's name for this Agent; the type it presents is
    /// [`CLIENT_AGENT_TYPE`], since this constructor builds the Client's own Agent. A
    /// Supervisor-backed one comes from [`supervised`](Self::supervised), which is told its type.
    pub fn new(
        instance_name: String,
        storage: impl AgentStorage + 'static,
        host: impl HostFacts + 'static,
    ) -> std::io::Result<Self> {
        Self::new_reconciled(instance_name, storage, host, |_| true)
    }

    /// [`new`](Self::new), with `holds` deciding whether the stored configuration is restored as
    /// applied. A stored Supervisor set the host's blocks differ from is not
    /// (CLT-supervisor-set-and-log-level §18): no status is reported for it, and the Server's
    /// next offer of its hash is applied. The stored files stay where they are.
    pub fn new_reconciled(
        instance_name: String,
        storage: impl AgentStorage + 'static,
        host: impl HostFacts + 'static,
        holds: impl FnOnce(&AgentRemoteConfig) -> bool,
    ) -> std::io::Result<Self> {
        Self::restore(instance_name, storage, host, true, holds)
    }

    /// The Client's own Agent on a host that keeps its Supervisor set from the Server
    /// (CLT-supervisor-set-and-log-level):
    /// it declares neither `AcceptsRemoteConfig` nor `ReportsRemoteConfig`, restores no stored
    /// set, and ignores a set that arrives anyway. Every other capability is the one
    /// [`new`](Self::new) declares.
    pub fn new_without_remote_config(
        instance_name: String,
        storage: impl AgentStorage + 'static,
        host: impl HostFacts + 'static,
    ) -> std::io::Result<Self> {
        Self::restore(instance_name, storage, host, false, |_| true)
    }

    /// [`new`](Self::new), with `remote_config` saying whether this Agent takes remote
    /// configuration at all (CLT-plugins-act-through-the-core): without it the Agent declares
    /// neither remote-configuration capability, restores no stored configuration, and ignores every
    /// offer. With it, a stored configuration is restored as applied only where `holds` says so.
    fn restore(
        instance_name: String,
        storage: impl AgentStorage + 'static,
        host: impl HostFacts + 'static,
        remote_config: bool,
        holds: impl FnOnce(&AgentRemoteConfig) -> bool,
    ) -> std::io::Result<Self> {
        let uid = storage.load_or_create_uid()?;
        let (capabilities, applied) = if remote_config {
            let stored = storage.load_remote_config().filter(|stored| holds(stored));
            (AGENT_CAPABILITIES, stored)
        } else {
            (AGENT_CAPABILITIES_WITHOUT_REMOTE_CONFIG, None)
        };
        let mut protocol = AgentProtocol::new(uid, capabilities);
        if let Some(config) = &applied {
            protocol.restore_remote_config_status(config_status(
                config.config_hash.clone(),
                RemoteConfigStatuses::Applied,
                String::new(),
            ));
        }
        info!(agent = %uid, "agent identity ready");
        Ok(AgentState {
            protocol,
            local: Local {
                start_time_ns: host.now_ns(),
                host: Box::new(host),
                instance_name,
                service_name: CLIENT_AGENT_TYPE.to_string(),
                applied,
                managed: false,
                process_health: None,
                process_description: None,
                process_effective_config: None,
                available_components: None,
                process_pid: None,
                accepts_packages: false,
                expected_package: None,
                offered_name: None,
                installed_package: None,
                downloading: None,
                installing: None,
                offered_all_packages_hash: Vec::new(),
                echoed_all_packages_hash: Vec::new(),
                recorded_echo: None,
                server_offered: None,
                package_error: String::new(),
                offer_error: String::new(),
                configured_attributes: Vec::new(),
                hybrid_signatures: false,
                namespace: None,
                package_status_owed: false,
                high_water: None,
                floors: None,
                audit: None,
                below_floor: String::new(),
                panicked: String::new(),
                probation: None,
                probation_echo: None,
                uninstalling: false,
                uninstall_error: String::new(),
            },
            storage: Box::new(storage),
            pending_apply: None,
            applying: None,
            pending_restart: false,
            last_command: None,
            ignored_configs: (!remote_config).then(Default::default),
        })
    }

    /// An Agent with a Managed Process behind it (a Supervisor-backed Agent,
    /// CLT-plugins-act-through-the-core). Only such an Agent accepts a restart command — the
    /// self-Agent has no process to restart.
    ///
    /// The type is a parameter rather than a builder default because there is no sensible default
    /// for it (CLT-client-measures): the Client's own type would be a lie, and the instance name in
    /// that slot is exactly the confusion this signature exists to prevent. The caller always knows
    /// one — the block's `service_name`, or the program's file name.
    pub fn supervised(
        instance_name: String,
        service_name: String,
        storage: impl AgentStorage + 'static,
        host: impl HostFacts + 'static,
    ) -> std::io::Result<Self> {
        Self::supervised_with(instance_name, service_name, storage, host, true)
    }

    /// A Supervisor-backed Agent whose remote configuration the operator switched off
    /// (CLT-supervisor-set-and-log-level): it declares neither `AcceptsRemoteConfig` nor
    /// `ReportsRemoteConfig`, restores no stored configuration, and ignores an offer that arrives
    /// anyway. Built without the bits rather than stripped of them afterwards, because a declared
    /// capability only ever grows.
    pub fn supervised_without_remote_config(
        instance_name: String,
        service_name: String,
        storage: impl AgentStorage + 'static,
        host: impl HostFacts + 'static,
    ) -> std::io::Result<Self> {
        Self::supervised_with(instance_name, service_name, storage, host, false)
    }

    fn supervised_with(
        instance_name: String,
        service_name: String,
        storage: impl AgentStorage + 'static,
        host: impl HostFacts + 'static,
        remote_config: bool,
    ) -> std::io::Result<Self> {
        let mut state = Self::restore(instance_name, storage, host, remote_config, |_| true)?;
        state.local.service_name = service_name;
        state.local.managed = true;
        state.declare_capability(AgentCapabilities::AcceptsRestartCommand);
        state.declare_capability(AgentCapabilities::ReportsCommandStatus);
        Ok(state)
    }

    /// A restart the Server commanded and the process adapter has not been handed yet.
    pub fn take_pending_restart(&mut self) -> bool {
        std::mem::take(&mut self.pending_restart)
    }

    /// The restart taken was handed to the process adapter, `EXECUTING`, or could not be,
    /// `FAILED` with the reason.
    pub fn restart_handed(&mut self, result: Result<(), String>) {
        match result {
            Ok(()) => self.command_moved(CommandStatuses::Executing, String::new()),
            Err(e) => self.command_moved(CommandStatuses::Failed, e),
        };
    }

    /// The process adapter's answer to a restart: `COMPLETED` once the Managed Process runs
    /// again, `FAILED` with the reason it could not be started. Only a restart in execution moves,
    /// and only once; answers whether it moved.
    pub fn restart_answered(&mut self, result: Result<(), String>) -> bool {
        if self
            .last_command
            .as_ref()
            .is_none_or(|last| last.status != CommandStatuses::Executing as i32)
        {
            return false;
        }
        match result {
            Ok(()) => self.command_moved(CommandStatuses::Completed, String::new()),
            Err(e) => self.command_moved(CommandStatuses::Failed, e),
        }
    }

    /// Moves the last command to `status` and owes the Server its report.
    fn command_moved(&mut self, status: CommandStatuses, error: String) -> bool {
        let Some(last) = self.last_command.as_mut() else {
            return false;
        };
        last.status = status as i32;
        last.error_message = error;
        self.protocol.set_command_status(last.clone());
        true
    }

    /// Adds one capability to this Agent's declared set — heartbeats when enabled, and bits an
    /// Agent only earns situationally (a Managed Process to restart, components to report).
    pub fn declare_capability(&mut self, capability: AgentCapabilities) {
        self.protocol.declare(capability);
    }

    pub fn uid(&self) -> InstanceUid {
        self.protocol.uid()
    }

    /// The operator's name for this Agent (CLT-client-measures). The Supervisor's own value, never
    /// the Managed Process's: a process reporting under that key is ignored in `describe`, so this
    /// is the one answer to "which Agent is this" that a human can read.
    pub fn instance_name(&self) -> &str {
        &self.local.instance_name
    }

    /// The Agent *type* this Agent is reported under — `service.name`
    /// (CLT-client-measures).
    ///
    /// The Supervisor's, whatever its Managed Process reports: the same value `describe` reports,
    /// so what the fleet view shows for an Agent and what its telemetry is labelled with are the
    /// one answer.
    pub fn service_name(&self) -> &str {
        &self.local.service_name
    }

    /// The Managed Process's health changed — derived or self-reported.
    pub fn set_process_health(&mut self, health: ComponentHealth) {
        self.local.process_health = Some(health);
        self.protocol.health_changed();
        self.name_the_wait();
    }

    /// Whether the Managed Process reports healthy now. A Supervisor that has heard nothing yet is
    /// starting, not healthy (CLT-self-update-one-lifecycle §27).
    pub fn process_healthy(&self) -> bool {
        self.local.process_health().healthy
    }

    /// What waits for the second service says so (CLT-service-accounts-sysusers-network §17): while
    /// the Supervisor's
    /// health says that the service is not reached, a configuration that is `APPLYING` and a
    /// package that is `Installing` name that as the reason, and nothing once it is reached.
    fn name_the_wait(&mut self) {
        let reason = self
            .local
            .process_health
            .as_ref()
            .and_then(crate::supervisor::ports::waiting_reason)
            .unwrap_or_default()
            .to_string();
        self.config_waits(&reason);
        let _ = self.package_waits(&reason);
    }

    /// The Managed Process reported its own effective configuration; report that instead of
    /// echoing the written files.
    pub fn set_process_effective_config(&mut self, config: EffectiveConfig) {
        self.local.process_effective_config = Some(config);
        self.protocol.effective_config_changed();
    }

    /// The Managed Process reported its available components. Only now does the Agent declare
    /// `ReportsAvailableComponents` — a capability without components would be a false promise —
    /// and the next full report carries the hash (the Server flags for the full map on demand).
    ///
    /// A hash without the map is not taken: the Supervisor Endpoint asks the process for the map
    /// instead. Held, it would be all the Agent could answer the Server's demand with, and the
    /// Server would demand again on every answer.
    pub fn set_available_components(&mut self, components: AvailableComponents) {
        if components.components.is_empty() {
            return;
        }
        self.local.available_components = Some(components);
        self.declare_capability(AgentCapabilities::ReportsAvailableComponents);
        self.protocol.force_full();
    }

    /// The next report starts from a full status snapshot again — after (re)connecting, after an
    /// exchange failed, or when the Server demanded it.
    pub fn force_full(&mut self) {
        self.protocol.force_full();
    }

    /// The next `AgentToServer`: which fields it carries is the protocol's to decide, what they
    /// hold is this Agent's (DEV-communication-libraries-count-senders).
    pub fn next_report(&mut self) -> AgentToServer {
        self.note_floor();
        self.protocol.next_report(&self.local)
    }

    /// Says in the health that an earlier run of this version panicked, with `note` naming the
    /// place, the time and the message (CLT-panic-logged-ended-reported §7). The health's status
    /// stays as it is.
    pub fn note_panic(&mut self, note: String) {
        if note != self.local.panicked {
            self.local.panicked = note;
            self.protocol.health_changed();
        }
    }

    /// Says in the health whether what this Supervisor runs lies below its type's floor
    /// (PKG-versions-high-water-mark-floor §19) — asked before every report, since a fetch raises a
    /// floor without telling the Agent.
    fn note_floor(&mut self) {
        let note = self.local.floor_note();
        if note != self.local.below_floor {
            self.local.below_floor = note;
            self.protocol.health_changed();
        }
    }

    /// A report carrying `csr` alone, as an enrolling host sends it (CLT-modes-and-gateway-bounds
    /// §24).
    pub fn csr_report(&mut self, csr: Vec<u8>) -> AgentToServer {
        self.protocol.csr_report(csr)
    }

    /// The final message of a connection: the Baseline requires `agent_disconnect` in it.
    pub fn disconnect_message(&mut self) -> AgentToServer {
        self.protocol.disconnect_message()
    }

    /// Reacts to one `ServerToAgent`: the protocol settles its part, and what is left — a
    /// command, a configuration, an offer — is this Agent's to decide.
    pub fn handle(&mut self, reply: &ServerToAgent) -> Handled {
        let received = self.protocol.receive(reply);
        // The protocol logs nothing; what it settled and a reader may want is logged here
        // (DEV-communication-libraries-count-senders §6).
        if let Some(message) = received.server_error {
            error!(message = %message, "the server reported an error");
        }
        if let (Some(old), Some(new)) = (received.old_uid, received.new_uid) {
            info!(old = %old, new = %new, "adopting a server-assigned identity");
        }
        if received.malformed_uid {
            warn!("ignoring a malformed server-assigned instance_uid");
        }
        let mut handled = Handled {
            send_report: received.report_now,
            retry_after: received.retry_after,
            ..Handled::default()
        };

        if let Some(command) = received.command {
            if command.r#type == CommandType::Restart as i32 && self.local.managed {
                let id = hex::encode(&command.command_id);
                let repeated = self.last_command.as_ref().filter(|last| {
                    !command.command_id.is_empty() && last.command_id == command.command_id
                });
                if let Some(last) = repeated {
                    // The specification lets a repeated identifier be answered with its status
                    // rather than acted on again.
                    info!(command = %id, "the server repeated the last restart; nothing restarts");
                    if last.status != CommandStatuses::Unset as i32 {
                        self.protocol.set_command_status(last.clone());
                        handled.send_report = true;
                    }
                } else {
                    info!(command = %id, "the server commanded a restart");
                    self.pending_restart = true;
                    self.last_command = Some(CommandStatus {
                        command_id: command.command_id.clone(),
                        r#type: command.r#type,
                        status: CommandStatuses::Unset as i32,
                        error_message: String::new(),
                    });
                }
            } else {
                // Restart is the only command the Baseline defines; and the self-Agent never
                // declares AcceptsRestartCommand, so a command toward it is a Server error.
                warn!(r#type = command.r#type, "ignoring an unsupported command");
            }
            return handled;
        }

        if let Some(new_uid) = received.new_uid {
            if let Err(e) = self.storage.save_uid(&new_uid) {
                warn!(error = %e, "cannot persist the new identity");
            }
        }

        if received.components_requested && self.local.available_components.is_some() {
            self.protocol.send_components_full();
            handled.send_report = true;
        }

        if let Some(remote_config) = received.remote_config {
            if let Some(ignored) = &mut self.ignored_configs {
                // Not declared, so not acted on and not reported
                // (CLT-plugins-act-through-the-core §15 and CLT-supervisor-set-and-log-level §31);
                // said once per hash, so a Server resending its offer on every exchange does not
                // flood the log.
                use sha2::Digest as _;
                let seen: [u8; 32] = sha2::Sha256::digest(&remote_config.config_hash).into();
                if ignored.len() >= IGNORED_CONFIGS_CAP && !ignored.contains(&seen) {
                    // A Server that sends ever new hashes is answered with an occasional repeat
                    // warning, not with memory that grows without end.
                    ignored.clear();
                }
                if ignored.insert(seen) {
                    if self.local.managed {
                        warn!(
                            supervisor = %self.local.instance_name,
                            hash = %logged_hash(&remote_config.config_hash),
                            "ignoring a remote configuration: remote configuration is switched \
                             off for this supervisor in [supervisors] remote_config_disabled"
                        );
                    } else {
                        // The Client's own Agent, offered a Supervisor set
                        // (CLT-supervisor-set-and-log-level §23).
                        warn!(
                            hash = %logged_hash(&remote_config.config_hash),
                            "ignoring a supervisor set: this Client keeps its supervisor set \
                             ([supervisors] server_manages_set = false in supervisor.toml)"
                        );
                    }
                }
            } else {
                // A repeat of the hash applying or applied is only reported
                // (CLT-supervisor-set-and-log-level §15).
                if !self.report_a_repeated_offer(&remote_config.config_hash) {
                    self.apply(remote_config);
                }
                handled.send_report = true;
            }
        }

        // A connection-settings offer (SEC-connection-settings-never-plaintext): acknowledge
        // APPLYING and hand it to the transport, which alone can verify by actually connecting —
        // the Baseline's MUST. Only an offer this Agent already runs (APPLIED, same hash) is not
        // re-entered; a re-offer after FAILED or a lost in-flight verification retries.
        if let Some(offers) = received.connection_settings {
            let applied = self.protocol.connection_settings_status().is_some_and(|s| {
                s.last_connection_settings_hash == offers.hash
                    && s.status == ConnectionSettingsStatuses::Applied as i32
            });
            if carries_settings(offers) && !applied {
                info!(hash = %hex::encode(&offers.hash), "connection settings offered; applying");
                self.protocol.set_connection_settings_status(
                    settings_status(
                        offers.hash.clone(),
                        ConnectionSettingsStatuses::Applying,
                        String::new(),
                    ),
                    true,
                );
                handled.send_report = true;
                handled.connection_offer = Some(offers.clone());
            }
        }

        // A package offer (PKG-signed-packages-and-delivery): act only on this Agent's package.
        // Download and verification are the transport's; the state machine acknowledges Installing
        // and hands over the coordinates.
        if let Some(available) = received.packages_available {
            self.take_package_offer(available, &mut handled);
            if std::mem::take(&mut self.local.package_status_owed) {
                self.protocol.package_status_changed();
            }
        }

        handled
    }

    /// Whether a Managed Process stands behind this Agent — false for the Client's own Agent,
    /// which is the one that carries what belongs to the connection rather than to a process.
    pub fn is_managed(&self) -> bool {
        self.local.managed
    }

    /// This Agent's description, for the Resource of its own telemetry
    /// (CLT-client-measures).
    pub fn description(&self) -> AgentDescription {
        self.describe()
    }

    fn describe(&self) -> AgentDescription {
        self.local.describe(&self.protocol.uid())
    }

    /// The Managed Process's pid changed — it started, or it is gone
    /// (CLT-client-measures).
    pub fn set_process_pid(&mut self, pid: Option<u32>) {
        self.local.process_pid = pid;
    }

    /// The pid own metrics are sampled from: this process for the Client's own Agent, the Managed
    /// Process for a Supervisor-backed one — and nothing while that process is not running.
    pub fn process_pid(&self) -> Option<u32> {
        match self.local.managed {
            false => Some(self.local.host.process_id()),
            true => self.local.process_pid,
        }
    }

    /// Queues a certificate signing request for the next report
    /// (SEC-admission-bootstrap-ca-optional).
    pub fn request_certificate(&mut self, csr: Vec<u8>) {
        self.protocol.request_certificate(csr);
    }

    /// Whether this Server signs certificates at all. Starts pessimistic: sending a CSR to a
    /// Server that never declared the capability would be answered with the Baseline's
    /// `BadRequest`, and the protocol's negotiation rule says not to exercise what the peer has not
    /// declared.
    pub fn server_signs_certificates(&self) -> bool {
        self.protocol
            .server_declared(ServerCapabilities::AcceptsConnectionSettingsRequest)
    }
}

impl ReportContent for Local {
    fn description(&self, uid: &InstanceUid) -> AgentDescription {
        self.describe(uid)
    }

    fn health(&self) -> ComponentHealth {
        self.health()
    }

    fn effective_config(&self) -> EffectiveConfig {
        match &self.process_effective_config {
            Some(reported) => reported.clone(),
            None => EffectiveConfig {
                config_map: self.applied.as_ref().and_then(|c| c.config.clone()),
            },
        }
    }

    fn package_statuses(&self) -> Option<PackageStatuses> {
        self.accepts_packages.then(|| self.package_statuses())
    }

    fn available_components(&self) -> Option<&AvailableComponents> {
        self.available_components.as_ref()
    }
}

impl Local {
    /// The process's health, with what the floor says about it
    /// (PKG-versions-high-water-mark-floor §19) and an earlier run's panic
    /// (CLT-panic-logged-ended-reported §7) in its `last_error`, which the fleet view shows. The
    /// texts are joined with `; `.
    fn health(&self) -> ComponentHealth {
        let mut health = self.process_health();
        for note in [&self.below_floor, &self.panicked] {
            if note.is_empty() {
                continue;
            }
            health.last_error = if health.last_error.is_empty() {
                note.clone()
            } else {
                format!("{}; {}", health.last_error, note)
            };
        }
        health
    }

    fn process_health(&self) -> ComponentHealth {
        match &self.process_health {
            Some(health) => health.clone(),
            None if self.managed => ComponentHealth {
                healthy: false,
                status: "starting".to_string(),
                status_time_unix_nano: self.host.now_ns(),
                ..Default::default()
            },
            // The self-Agent's health is being alive.
            None => ComponentHealth {
                healthy: true,
                start_time_unix_nano: self.start_time_ns,
                status: "running".to_string(),
                status_time_unix_nano: self.host.now_ns(),
                ..Default::default()
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::description::os_type;
    use super::*;
    use crate::platform::storage::Storage;
    use hivevm_opamp::attributes::string_attr;
    use hivevm_opamp::proto::{AgentConfigMap, AgentConfigObject, KeyValue, PackageType};
    use hivevm_opamp::proto::{ServerErrorResponseType, ServerToAgentFlags};
    use std::collections::HashMap;

    /// SEC-connection-settings-never-plaintext §4: an offer that names a telemetry destination is
    /// actionable, whether or not it carries OpAMP settings — and one that carries nothing this
    /// Client applies is not.
    /// Verifies: SEC-connection-settings-never-plaintext
    #[test]
    fn an_offer_carries_settings_when_it_names_anything_this_client_applies() {
        assert!(carries_settings(&ConnectionSettingsOffers {
            own_metrics: Some(hivevm_opamp::proto::TelemetryConnectionSettings::default()),
            ..Default::default()
        }));
        assert!(carries_settings(&ConnectionSettingsOffers {
            opamp: Some(hivevm_opamp::proto::OpAmpConnectionSettings::default()),
            ..Default::default()
        }));
        assert!(!carries_settings(&ConnectionSettingsOffers::default()));
    }

    /// `/proc/cpuinfo` always names an x86 model, so on this platform the attribute must be
    /// there — everywhere else it stays best effort.
    /// Verifies: CLT-client-measures
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    #[test]
    fn the_cpu_model_is_reported() {
        let dir = tempfile::tempdir().expect("tempdir");
        let attrs = reported(&make_agent(dir.path()).describe());
        assert!(
            attrs
                .get("host.cpu.model.name")
                .is_some_and(|model| !model.is_empty()),
            "no host.cpu.model.name in {attrs:?}"
        );
    }

    fn make_agent(dir: &std::path::Path) -> AgentState {
        let storage = Storage::new(dir.to_path_buf()).expect("storage");
        AgentState::new(
            "test-agent".to_string(),
            storage,
            crate::platform::host::SystemHost,
        )
        .expect("agent")
    }

    fn remote_config(body: &[u8], hash: &[u8]) -> AgentRemoteConfig {
        AgentRemoteConfig {
            config: Some(AgentConfigMap {
                config_map: HashMap::from([(
                    String::new(),
                    AgentConfigObject {
                        role: String::new(),
                        body: body.to_vec(),
                        content_type: String::new(),
                    },
                )]),
            }),
            config_hash: hash.to_vec(),
        }
    }

    /// Verifies: CLT-client-measures
    #[test]
    fn configured_attributes_are_reported_but_never_shadow_reported_ones() {
        let dir = tempfile::tempdir().expect("tempdir");
        let storage = Storage::new(dir.path().to_path_buf()).expect("storage");
        let agent = AgentState::new(
            "test-agent".to_string(),
            storage,
            crate::platform::host::SystemHost,
        )
        .expect("agent")
        .with_attributes(
            [
                ("env".to_string(), "prod".to_string()),
                // Collides with what the code reports — the reported value must win.
                ("os.type".to_string(), "configured".to_string()),
            ]
            .into(),
        );

        let description = agent.describe();
        let value = |key: &str| {
            description
                .non_identifying_attributes
                .iter()
                .find(|kv| kv.key == key)
                .and_then(|kv| kv.value.as_ref())
                .and_then(|v| v.value.as_ref())
                .map(|v| match v {
                    hivevm_opamp::proto::any_value::Value::StringValue(s) => s.clone(),
                    other => format!("{other:?}"),
                })
        };
        assert_eq!(value("env").as_deref(), Some("prod"));
        assert_eq!(value("os.type").as_deref(), Some(os_type()));
        assert_eq!(
            description
                .non_identifying_attributes
                .iter()
                .filter(|kv| kv.key == "os.type")
                .count(),
            1
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_description_names_the_distribution_not_only_the_kernel() {
        let dir = tempfile::tempdir().expect("tempdir");
        let description = make_agent(dir.path()).describe();
        let os = description
            .non_identifying_attributes
            .iter()
            .find(|kv| kv.key == "os.description")
            .expect("an os.description on a distribution with /etc/os-release");
        let text = match &os.value.as_ref().and_then(|v| v.value.as_ref()) {
            Some(hivevm_opamp::proto::any_value::Value::StringValue(s)) => s.clone(),
            other => panic!("os.description must be a string, got {other:?}"),
        };
        assert!(!text.is_empty());
        assert_ne!(text, "linux", "the PRETTY_NAME, not the os.type");
    }

    /// Every reported attribute as `key -> value`, both lists together: what the Server actually
    /// receives, and therefore what a Selector matches against. A string array (`host.ip`,
    /// `host.mac`, CLT-client-measures) reads joined, as the Server's view joins it.
    fn reported(description: &AgentDescription) -> std::collections::BTreeMap<String, String> {
        description
            .identifying_attributes
            .iter()
            .chain(&description.non_identifying_attributes)
            .map(|kv| {
                let value = match kv.value.as_ref().and_then(|v| v.value.as_ref()) {
                    Some(hivevm_opamp::proto::any_value::Value::StringValue(s)) => s.clone(),
                    Some(hivevm_opamp::proto::any_value::Value::ArrayValue(list)) => list
                        .values
                        .iter()
                        .filter_map(|v| match v.value.as_ref() {
                            Some(hivevm_opamp::proto::any_value::Value::StringValue(s)) => {
                                Some(s.as_str())
                            }
                            _ => None,
                        })
                        .collect::<Vec<_>>()
                        .join(", "),
                    other => panic!("{} must be a string or string array, got {other:?}", kv.key),
                };
                (kv.key.clone(), value)
            })
            .collect()
    }

    /// Best effort means **absent**, never blank. An attribute reported as an empty string is one
    /// a Selector can be written against and match, so a platform that cannot answer — this
    /// container has no `/etc/machine-id`, so it cannot answer `host.id` — must leave the key off
    /// entirely rather than report nothing under it.
    #[test]
    fn nothing_the_platform_cannot_answer_is_reported_as_an_empty_value() {
        let dir = tempfile::tempdir().expect("tempdir");
        for (key, value) in reported(&make_agent(dir.path()).describe()) {
            assert!(!value.is_empty(), "{key} is reported as an empty value");
        }
    }

    /// The defect CLT-client-measures exists for: a Collector's `opampextension` reports the type
    /// it was built with, and folding that into the operator's name for the Supervisor would
    /// overwrite it — so every Collector of one distribution would collapse onto one name in the
    /// fleet view. Neither the type nor the name is the process's to state: both stay the
    /// Supervisor's (CLT-client-measures).
    /// Verifies: CLT-client-measures
    // Verifies: CLT-client-measures
    #[test]
    fn a_process_reporting_its_type_does_not_take_the_operators_name_with_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let storage = Storage::new(dir.path().to_path_buf()).expect("storage");
        let mut agent = AgentState::supervised(
            "otelcol-edge-01".to_string(),
            "otelcol".to_string(),
            storage,
            crate::platform::host::SystemHost,
        )
        .expect("agent");

        let before = reported(&agent.describe());
        assert_eq!(
            before.get("service.name").map(String::as_str),
            Some("otelcol")
        );
        assert_eq!(
            before.get("service.instance.name").map(String::as_str),
            Some("otelcol-edge-01")
        );

        // The extension connects and states its `dist.name` — and, being a Collector, knows
        // nothing about the Supervisor that owns it, so its guess at an instance name is worthless.
        agent.set_process_description(AgentDescription {
            identifying_attributes: vec![string_attr("service.name", "otelcol-contrib")],
            non_identifying_attributes: vec![string_attr(
                "service.instance.name",
                "some-collector",
            )],
        });

        let after = reported(&agent.describe());
        assert_eq!(
            after.get("service.name").map(String::as_str),
            Some("otelcol"),
            "the type stays the Supervisor's"
        );
        assert_eq!(
            after.get("service.instance.name").map(String::as_str),
            Some("otelcol-edge-01"),
            "and the process cannot rename the Supervisor the operator configured"
        );
    }

    /// And the exemption holds by *key*, not by the list the Supervisor states each one in. A
    /// process reporting either of them among its *identifying* attributes would otherwise win
    /// every Selector — the Server resolves those before the non-identifying ones — while the fleet
    /// row, which reads the other list, went on showing the operator's value.
    /// Verifies: CLT-client-measures
    #[test]
    fn the_supervisors_own_attributes_survive_whichever_list_a_process_reports_them_in() {
        let dir = tempfile::tempdir().expect("tempdir");
        let storage = Storage::new(dir.path().to_path_buf()).expect("storage");
        let mut agent = AgentState::supervised(
            "otelcol-edge-01".to_string(),
            "otelcol".to_string(),
            storage,
            crate::platform::host::SystemHost,
        )
        .expect("agent");
        let uid = reported(&agent.describe())
            .get("service.instance.id")
            .cloned()
            .expect("the Supervisor's uid");

        // Both keys, each in the list the fold does *not* exempt it in.
        agent.set_process_description(AgentDescription {
            identifying_attributes: vec![string_attr("service.instance.name", "some-collector")],
            non_identifying_attributes: vec![string_attr("service.instance.id", "not-the-uid")],
        });

        let description = agent.describe();
        assert!(
            !description
                .identifying_attributes
                .iter()
                .any(|kv| kv.key == "service.instance.name"),
            "an instance name among the identifying attributes would win every Selector"
        );
        let after = reported(&description);
        assert_eq!(
            after.get("service.instance.name").map(String::as_str),
            Some("otelcol-edge-01"),
            "the operator's name stands, wherever the process put its own"
        );
        assert_eq!(
            after.get("service.instance.id"),
            Some(&uid),
            "and identity stays the Supervisor's uid"
        );
    }

    /// The Client's own Agent is one *kind* of thing across the whole fleet, so its type is the
    /// constant `supervisor` (CLT-installed-service-and-layout) and not whatever the operator
    /// called this instance — which is what lets one Selector on the type aim at every Client in
    /// the fleet at once (CLT-client-measures).
    /// Verifies: CLT-installed-service-and-layout, CLT-client-measures
    #[test]
    fn the_clients_own_agent_reports_its_type_and_its_configured_name_separately() {
        let dir = tempfile::tempdir().expect("tempdir");
        let storage = Storage::new(dir.path().to_path_buf()).expect("storage");
        let agent = AgentState::new(
            "edge-fra1".to_string(),
            storage,
            crate::platform::host::SystemHost,
        )
        .expect("agent");
        let attributes = reported(&agent.describe());
        assert_eq!(
            attributes.get("service.name").map(String::as_str),
            Some(CLIENT_AGENT_TYPE)
        );
        assert_eq!(
            attributes.get("service.instance.name").map(String::as_str),
            Some("edge-fra1")
        );
    }

    /// CLT-installed-service-and-layout pins the value, not just the separation: the type is
    /// `supervisor`. CLT-installed-service-and-layout also gives the program, its service and its
    /// configuration file the same word, so the Agent's *role* is the one name this thing has
    /// anywhere — which is the point, and which is why the two constants are asserted to agree
    /// rather than to differ.
    /// Verifies: CLT-installed-service-and-layout, CLT-client-measures
    #[test]
    fn the_clients_own_agent_type_is_the_one_name_this_program_has() {
        assert_eq!(CLIENT_AGENT_TYPE, "supervisor");
        assert_eq!(
            CLIENT_AGENT_TYPE,
            crate::service::layout::COMPONENT,
            "the type, the program and the service are one word (CLT-installed-service-and-layout)"
        );
    }

    /// The Agent type and the prefix `supervisor.` the Client states are the contract's: one that
    /// differs from `fleet-protocol` fails here (DEV-libraries-packaged-before-published §12).
    /// Verifies: DEV-libraries-packaged-before-published
    #[test]
    fn the_client_states_its_agent_type_and_prefix_as_the_contract_does() {
        assert_eq!(
            CLIENT_AGENT_TYPE,
            fleet_protocol::attributes::CLIENT_AGENT_TYPE
        );
        assert_eq!(
            SUPERVISOR_PREFIX,
            fleet_protocol::attributes::SUPERVISOR_PREFIX
        );
    }

    /// `[supervisor.attributes]` is a fallback for keys nothing else reports, so it must not be a
    /// second way to set the two attributes the Supervisor itself owns.
    /// Verifies: CLT-client-measures
    // Verifies: CLT-client-measures
    #[test]
    fn configured_attributes_cannot_restate_the_type_or_the_instance_name() {
        let dir = tempfile::tempdir().expect("tempdir");
        let storage = Storage::new(dir.path().to_path_buf()).expect("storage");
        let agent = AgentState::supervised(
            "edge-01".to_string(),
            "otelcol".to_string(),
            storage,
            crate::platform::host::SystemHost,
        )
        .expect("agent")
        .with_attributes(
            [
                ("service.name".to_string(), "hijacked".to_string()),
                ("service.instance.name".to_string(), "hijacked".to_string()),
            ]
            .into(),
        );
        let attributes = reported(&agent.describe());
        assert_eq!(
            attributes.get("service.name").map(String::as_str),
            Some("otelcol")
        );
        assert_eq!(
            attributes.get("service.instance.name").map(String::as_str),
            Some("edge-01")
        );
    }

    /// PKG-signed-packages-and-delivery twice offers "a Selector matching that host's `host.name`"
    /// as the way to pin one host to one artifact. That only works if an Agent reports the
    /// attribute, which for a long time it did not.
    /// Verifies: CLT-client-measures
    #[cfg(unix)]
    #[test]
    fn the_agent_reports_the_host_name_a_selector_would_pin_it_by() {
        let dir = tempfile::tempdir().expect("tempdir");
        let attributes = reported(&make_agent(dir.path()).describe());
        assert!(
            attributes.contains_key("host.name"),
            "no host.name among {attributes:?}"
        );
    }

    /// The Baseline names `os.version` beside `os.type`. `os.description` does not stand in for it:
    /// it is prose, and nothing can compare prose. Asserted against the file the values are read
    /// from, so this states a fact about the mapping rather than about the machine it runs on.
    /// Verifies: CLT-client-measures
    #[cfg(target_os = "linux")]
    #[test]
    fn the_os_is_reported_as_a_name_and_a_version_not_only_as_prose() {
        let Ok(release) = std::fs::read_to_string("/etc/os-release") else {
            return;
        };
        let field = |key: &str| {
            release
                .lines()
                .find_map(|line| line.strip_prefix(key)?.strip_prefix('='))
                .map(|value| value.trim().trim_matches(['"', '\'']).to_string())
                .filter(|value| !value.is_empty())
        };

        let dir = tempfile::tempdir().expect("tempdir");
        let attributes = reported(&make_agent(dir.path()).describe());
        assert_eq!(attributes.get("os.name").cloned(), field("NAME"));
        // `VERSION_ID` is optional in os-release(5) — a rolling distribution carries none — so
        // what is asserted is that the two agree, present or absent.
        assert_eq!(attributes.get("os.version").cloned(), field("VERSION_ID"));
        assert_ne!(
            attributes.get("os.name").map(String::as_str),
            Some(os_type()),
            "the distribution's NAME, not the os.type"
        );
    }

    /// `service.namespace` is the Baseline's one conditional attribute — "if it is used in the
    /// environment where the Agent runs" — so it is silent until an operator configures it, and
    /// then it *identifies* the Agent rather than tagging it.
    /// Verifies: CLT-client-measures
    #[test]
    fn the_service_namespace_is_absent_until_configured_and_then_identifies() {
        let dir = tempfile::tempdir().expect("tempdir");
        let named = |description: &AgentDescription| {
            let in_identifying = description
                .identifying_attributes
                .iter()
                .any(|kv| kv.key == "service.namespace");
            let in_non_identifying = description
                .non_identifying_attributes
                .iter()
                .any(|kv| kv.key == "service.namespace");
            (in_identifying, in_non_identifying)
        };

        let plain = make_agent(&dir.path().join("plain")).describe();
        assert_eq!(named(&plain), (false, false));

        let storage = Storage::new(dir.path().join("configured")).expect("storage");
        let configured = AgentState::new(
            "test-agent".to_string(),
            storage,
            crate::platform::host::SystemHost,
        )
        .expect("agent")
        .with_namespace(Some("telemetry".to_string()))
        .describe();
        assert_eq!(
            named(&configured),
            (true, false),
            "it belongs among what identifies the Agent, and only there"
        );
        assert_eq!(
            reported(&configured).get("service.namespace").cloned(),
            Some("telemetry".to_string())
        );
    }

    #[test]
    fn only_the_self_agent_carries_the_client_version() {
        let dir = tempfile::tempdir().expect("tempdir");
        let version_of = |agent: &AgentState| {
            agent
                .describe()
                .identifying_attributes
                .iter()
                .find(|kv| kv.key == "service.version")
                .and_then(|kv| kv.value.clone())
                .and_then(|v| v.value)
                .map(|v| match v {
                    hivevm_opamp::proto::any_value::Value::StringValue(s) => s,
                    other => format!("{other:?}"),
                })
        };

        // The self-Agent *is* the Client — its baked version is the Agent's version.
        let this = make_agent(&dir.path().join("self"));
        assert_eq!(
            version_of(&this).as_deref(),
            Some(crate::version::current())
        );

        // A Supervisor-backed Agent reports no version until its Managed Process states one.
        let storage = Storage::new(dir.path().join("supervised")).expect("storage");
        let mut supervised = AgentState::supervised(
            "otelcol".to_string(),
            "otelcol".to_string(),
            storage,
            crate::platform::host::SystemHost,
        )
        .expect("agent");
        assert_eq!(version_of(&supervised), None);

        supervised.set_process_description(AgentDescription {
            identifying_attributes: vec![string_attr("service.version", "0.142.0")],
            non_identifying_attributes: vec![],
        });
        assert_eq!(version_of(&supervised).as_deref(), Some("0.142.0"));
    }

    /// An Agent's type is its Supervisor's, and a Managed Process never chooses it: a process that
    /// did would choose which type's Configurations are pinned to its Agent and which Deployment
    /// claims it. Whichever list the process states another type in, the description carries the
    /// Supervisor's, once, among the identifying attributes, while the same report's version is
    /// the Agent's — and the accessor the telemetry label reads answers the same.
    /// Verifies: CLT-client-measures
    #[test]
    fn the_type_is_the_supervisors_whatever_the_process_reports() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut agent = supervised_agent(dir.path());
        assert_eq!(agent.service_name(), "otelcol");

        agent.set_process_description(AgentDescription {
            identifying_attributes: vec![
                string_attr("service.name", "other"),
                string_attr("service.version", "0.142.0"),
            ],
            non_identifying_attributes: vec![string_attr("service.name", "other")],
        });

        let description = agent.describe();
        let named = |list: &[KeyValue]| {
            list.iter()
                .filter(|kv| kv.key == "service.name")
                .map(
                    |kv| match kv.value.as_ref().and_then(|v| v.value.as_ref()) {
                        Some(hivevm_opamp::proto::any_value::Value::StringValue(s)) => s.clone(),
                        other => format!("{other:?}"),
                    },
                )
                .collect::<Vec<_>>()
        };
        assert_eq!(named(&description.identifying_attributes), ["otelcol"]);
        assert!(
            named(&description.non_identifying_attributes).is_empty(),
            "the type is reported once"
        );
        assert_eq!(
            reported(&description)
                .get("service.version")
                .map(String::as_str),
            Some("0.142.0"),
            "the version stays the process's word"
        );
        assert_eq!(agent.service_name(), "otelcol");
    }

    /// The operator learns of a type the process reports and the Supervisor drops, once per value
    /// the process starts to report: a report repeated every few seconds must not flood the log,
    /// and a process stating the Supervisor's own type has nothing to warn about. The warning
    /// names the Supervisor, both values and the block key that would present the process's.
    /// Verifies: CLT-client-measures
    #[test]
    fn a_differing_reported_type_is_warned_about_once_per_value() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut agent = supervised_agent(dir.path());
        let mut warned = Vec::new();
        let mut log = String::new();
        for name in ["other", "other", "another", "otelcol"] {
            let ((), said) = crate::test_support::capture_logs(|| {
                agent.set_process_description(AgentDescription {
                    identifying_attributes: vec![string_attr("service.name", name)],
                    non_identifying_attributes: vec![],
                });
            });
            warned.push(
                said.lines()
                    .filter(|line| line.contains("reports another Agent type"))
                    .count(),
            );
            log.push_str(&said);
        }
        assert_eq!(warned, [1, 0, 1, 0], "warnings per report");

        let lines: Vec<&str> = log
            .lines()
            .filter(|line| line.contains("reports another Agent type"))
            .collect();
        for (line, reported) in lines.iter().zip(["other", "another"]) {
            assert!(line.contains("WARN"), "{line}");
            assert!(line.contains("edge-01"), "names the Supervisor: {line}");
            assert!(
                line.contains(&format!("reported=\"{reported}\"")),
                "names the reported value: {line}"
            );
            assert!(line.contains("type=otelcol"), "names the type: {line}");
            assert!(
                line.contains("`service_name`"),
                "names the block key: {line}"
            );
        }
        assert_eq!(agent.service_name(), "otelcol");
    }

    /// The reported type is the process's word, so it reaches the log escaped and cut short: a
    /// value carrying a line break cannot forge a log line, and a long one cannot fill the log.
    /// Verifies: CLT-client-measures
    #[test]
    fn a_reported_type_reaches_the_log_escaped_and_bounded() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut agent = supervised_agent(dir.path());
        let forged = format!("x\nINFO forged line{}", "y".repeat(10_000));
        let ((), log) = crate::test_support::capture_logs(|| {
            agent.set_process_description(AgentDescription {
                identifying_attributes: vec![string_attr("service.name", &forged)],
                non_identifying_attributes: vec![],
            });
        });
        assert_eq!(log.lines().count(), 1, "{log}");
        assert!(
            !log.lines().any(|line| line.starts_with("INFO forged")),
            "{log}"
        );
        assert!(
            log.len() < 1_000,
            "the whole value reached the log: {}",
            log.len()
        );
    }

    /// Two sources describe the same Managed Process — the version probe, which reports
    /// `service.version` alone after every package swap, and the opampextension, which reports
    /// everything else. Replacing rather than merging would make each new probe erase the
    /// extension's self-report, and each self-report erase the probed version.
    #[test]
    fn what_the_process_reports_about_itself_accumulates_across_sources() {
        let dir = tempfile::tempdir().expect("tempdir");
        let storage = Storage::new(dir.path().join("supervised")).expect("storage");
        let mut agent = AgentState::supervised(
            "otelcol".to_string(),
            "otelcol".to_string(),
            storage,
            crate::platform::host::SystemHost,
        )
        .expect("agent");

        // The extension's self-report: everything but the version, which it happens not to state.
        agent.set_process_description(AgentDescription {
            identifying_attributes: vec![string_attr("service.namespace", "telemetry")],
            non_identifying_attributes: vec![string_attr("service.team", "abc")],
        });
        // The probe, after a swap: the version and nothing else.
        agent.set_process_description(AgentDescription {
            identifying_attributes: vec![string_attr("service.version", "0.158.0")],
            non_identifying_attributes: vec![],
        });

        let described = agent.describe();
        let value = |attrs: &[KeyValue], key: &str| {
            attrs
                .iter()
                .find(|kv| kv.key == key)
                .and_then(|kv| kv.value.clone())
                .and_then(|v| v.value)
                .map(|v| match v {
                    hivevm_opamp::proto::any_value::Value::StringValue(s) => s,
                    other => format!("{other:?}"),
                })
        };
        assert_eq!(
            value(&described.identifying_attributes, "service.version").as_deref(),
            Some("0.158.0"),
            "the probed version survives"
        );
        assert_eq!(
            value(&described.identifying_attributes, "service.namespace").as_deref(),
            Some("telemetry"),
            "and does not erase what the extension reported"
        );
        assert_eq!(
            value(&described.non_identifying_attributes, "service.team").as_deref(),
            Some("abc")
        );

        // A later self-report of the same key wins — a restarted process states the truth.
        agent.set_process_description(AgentDescription {
            identifying_attributes: vec![string_attr("service.version", "0.159.0")],
            non_identifying_attributes: vec![],
        });
        assert_eq!(
            value(&agent.describe().identifying_attributes, "service.version").as_deref(),
            Some("0.159.0")
        );
    }

    fn supervised_agent(dir: &std::path::Path) -> AgentState {
        let storage = Storage::new(dir.to_path_buf()).expect("storage");
        AgentState::supervised(
            "edge-01".to_string(),
            "otelcol".to_string(),
            storage,
            crate::platform::host::SystemHost,
        )
        .expect("agent")
    }

    /// A Managed Process is code the Supervisor does not vouch for, so where the Agent runs and
    /// what kind of Agent it is stay the Supervisor's statement, whichever list the process puts
    /// its claim in: another host would draw that host's Configurations, another platform another
    /// machine's artifact, and a `supervisor.kind.*` key would make a second Client Agent. Only
    /// its `service.*` attributes are laid over the Supervisor's.
    /// Verifies: CLT-client-measures
    #[test]
    fn a_process_states_its_own_service_attributes_and_nothing_about_the_host() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut agent = supervised_agent(dir.path());
        let before = reported(&agent.describe());

        let claims = [
            "host.name",
            "host.id",
            "os.type",
            "host.arch",
            "os.description",
            "supervisor.kind.collector",
            "collector.pipeline",
        ];
        let claimed = |list: &str| {
            claims
                .iter()
                .map(|key| string_attr(key, &format!("{list}-claim")))
                .collect::<Vec<_>>()
        };
        let mut identifying = claimed("identifying");
        identifying.push(string_attr("service.name", "otelcol-contrib"));
        identifying.push(string_attr("service.version", "0.142.0"));
        agent.set_process_description(AgentDescription {
            identifying_attributes: identifying,
            non_identifying_attributes: claimed("non-identifying"),
        });

        let described = agent.describe();
        let after = reported(&described);
        for key in claims {
            assert_eq!(
                after.get(key),
                before.get(key),
                "{key} is the Supervisor's to state, or nobody's"
            );
        }
        // Each list on its own as well: Selectors read the identifying list first, so a claim left
        // there would win although the merged view above shows the Supervisor's value.
        for (name, list) in [
            ("identifying", &described.identifying_attributes),
            ("non-identifying", &described.non_identifying_attributes),
        ] {
            let claimed: Vec<&str> = list
                .iter()
                .filter(|kv| {
                    matches!(
                        kv.value.as_ref().and_then(|v| v.value.as_ref()),
                        Some(hivevm_opamp::proto::any_value::Value::StringValue(s)) if s.ends_with("-claim")
                    )
                })
                .map(|kv| kv.key.as_str())
                .collect();
            assert!(
                claimed.is_empty(),
                "the {name} list carries the process's {claimed:?}"
            );
        }
        assert!(
            after.keys().all(|key| !key.starts_with("supervisor.kind.")),
            "a process made its Agent a Client Agent: {after:?}"
        );
        assert_eq!(
            after.get("service.name").map(String::as_str),
            Some("otelcol"),
            "the type is the Supervisor's (CLT-client-measures)"
        );
        assert_eq!(
            after.get("service.version").map(String::as_str),
            Some("0.142.0")
        );
    }

    /// The operator's values stand against the process, inside `service.*` as outside it: an
    /// `[attributes]` entry the code does not report is the operator's word, and so is
    /// `service.namespace` once `service_namespace` is set. Unset, the namespace is the process's
    /// to state.
    /// Verifies: CLT-client-measures
    #[test]
    fn a_process_never_overrides_what_the_operator_set() {
        let dir = tempfile::tempdir().expect("tempdir");
        let report = AgentDescription {
            identifying_attributes: vec![string_attr("service.namespace", "the-processs")],
            non_identifying_attributes: vec![
                string_attr("channel", "stable"),
                string_attr("service.team", "x"),
            ],
        };

        let mut agent = supervised_agent(&dir.path().join("configured"))
            .with_attributes(
                [
                    ("channel".to_string(), "canary".to_string()),
                    ("service.team".to_string(), "y".to_string()),
                ]
                .into(),
            )
            .with_namespace(Some("telemetry".to_string()));
        agent.set_process_description(report.clone());
        let configured = reported(&agent.describe());
        assert_eq!(
            configured.get("channel").map(String::as_str),
            Some("canary")
        );
        assert_eq!(
            configured.get("service.team").map(String::as_str),
            Some("y")
        );
        assert_eq!(
            configured.get("service.namespace").map(String::as_str),
            Some("telemetry")
        );

        let mut agent = supervised_agent(&dir.path().join("unset"));
        agent.set_process_description(report);
        let unset = reported(&agent.describe());
        assert_eq!(
            unset.get("service.namespace").map(String::as_str),
            Some("the-processs")
        );
        assert_eq!(unset.get("service.team").map(String::as_str), Some("x"));
        assert_eq!(unset.get("channel"), None, "outside service.*, dropped");
    }

    /// An admitted key the process states in both lists is reported once, among the identifying
    /// attributes, with its identifying value: the Server reads `service.version` from there, so a
    /// version left among the non-identifying ones would be no version at all.
    /// Verifies: CLT-client-measures
    #[test]
    fn a_key_stated_in_both_lists_is_reported_once_among_the_identifying_attributes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut agent = supervised_agent(dir.path());
        agent.set_process_description(AgentDescription {
            identifying_attributes: vec![string_attr("service.version", "0.142.0")],
            non_identifying_attributes: vec![string_attr("service.version", "0.141.0")],
        });

        let description = agent.describe();
        let versions = |list: &[KeyValue]| {
            list.iter()
                .filter(|kv| kv.key == "service.version")
                .map(
                    |kv| match kv.value.as_ref().and_then(|v| v.value.as_ref()) {
                        Some(hivevm_opamp::proto::any_value::Value::StringValue(s)) => s.clone(),
                        other => format!("{other:?}"),
                    },
                )
                .collect::<Vec<_>>()
        };
        assert_eq!(versions(&description.identifying_attributes), ["0.142.0"]);
        assert!(
            versions(&description.non_identifying_attributes).is_empty(),
            "the key is reported once"
        );
    }

    #[test]
    fn declared_capabilities_ride_every_report_and_the_goodbye() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut agent = make_agent(dir.path());
        let base = agent.next_report().capabilities;
        assert_eq!(base, AGENT_CAPABILITIES);
        assert_eq!(base & AgentCapabilities::ReportsHeartbeat as u64, 0);

        agent.declare_capability(AgentCapabilities::ReportsHeartbeat);
        let declared = agent.next_report().capabilities;
        assert_eq!(declared, base | AgentCapabilities::ReportsHeartbeat as u64);
        assert_eq!(agent.disconnect_message().capabilities, declared);
    }

    #[test]
    fn a_restart_command_is_queued_by_supervised_agents_and_ignores_other_fields() {
        let dir = tempfile::tempdir().expect("tempdir");
        let storage = Storage::new(dir.path().join("supervised")).expect("storage");
        let mut supervised = AgentState::supervised(
            "s".to_string(),
            "s".to_string(),
            storage,
            crate::platform::host::SystemHost,
        )
        .expect("agent");
        assert_ne!(
            supervised.next_report().capabilities & AgentCapabilities::AcceptsRestartCommand as u64,
            0,
            "a supervised agent declares restartability"
        );

        // A command message per the Baseline: every field besides identity, capabilities, and
        // the command is ignored — the piggybacked remote_config must not be applied.
        let command_with_config = ServerToAgent {
            command: Some(hivevm_opamp::proto::ServerToAgentCommand {
                r#type: hivevm_opamp::proto::CommandType::Restart as i32,
                ..Default::default()
            }),
            remote_config: Some(remote_config(b"x: 1\n", b"sneaky")),
            ..Default::default()
        };
        supervised.handle(&command_with_config);
        assert!(supervised.take_pending_restart());
        assert!(!supervised.take_pending_restart(), "taken exactly once");
        assert!(
            supervised.take_pending_apply().is_none(),
            "the piggybacked config is ignored"
        );

        // The self-Agent never declares the capability and ignores the command.
        let mut this = make_agent(&dir.path().join("self"));
        assert_eq!(
            this.next_report().capabilities & AgentCapabilities::AcceptsRestartCommand as u64,
            0
        );
        this.handle(&command_with_config);
        assert!(!this.take_pending_restart());
    }

    fn restart_with(id: &[u8]) -> ServerToAgent {
        ServerToAgent {
            command: Some(hivevm_opamp::proto::ServerToAgentCommand {
                r#type: CommandType::Restart as i32,
                command_id: id.to_vec(),
            }),
            ..Default::default()
        }
    }

    /// The status a report carries, as (identifier, status, error).
    fn command_reported(report: &AgentToServer) -> Option<(Vec<u8>, CommandStatuses, String)> {
        report.command_status.as_ref().map(|status| {
            assert_eq!(status.r#type, CommandType::Restart as i32);
            (
                status.command_id.clone(),
                CommandStatuses::try_from(status.status).expect("a status"),
                status.error_message.clone(),
            )
        })
    }

    /// A Supervisor-backed Agent declares that it reports command status and reports a restart's:
    /// `EXECUTING` once handed over, `COMPLETED` once, or `FAILED` with the reason. A repeat of the
    /// identifier it handled last restarts nothing and is answered with its status; a restart
    /// without an identifier restarts each time. The self-Agent declares and reports nothing.
    /// Verifies: API-protocol-held-by-two-oracles
    #[test]
    fn a_restart_is_reported_executing_then_completed_and_a_repeat_restarts_nothing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let storage = Storage::new(dir.path().join("supervised")).expect("storage");
        let mut agent = AgentState::supervised(
            "s".to_string(),
            "s".to_string(),
            storage,
            crate::platform::host::SystemHost,
        )
        .expect("agent");
        let first = agent.next_report();
        assert_ne!(
            first.capabilities & AgentCapabilities::ReportsCommandStatus as u64,
            0
        );
        assert!(command_reported(&first).is_none(), "nothing commanded yet");

        agent.handle(&restart_with(b"one"));
        assert!(agent.take_pending_restart());
        agent.restart_handed(Ok(()));
        let executing = (b"one".to_vec(), CommandStatuses::Executing, String::new());
        assert_eq!(
            command_reported(&agent.next_report()),
            Some(executing.clone())
        );

        // The identifier again while it executes: its status, and no second restart.
        let handled = agent.handle(&restart_with(b"one"));
        assert!(handled.send_report);
        assert!(!agent.take_pending_restart());
        assert_eq!(command_reported(&agent.next_report()), Some(executing));

        assert!(agent.restart_answered(Ok(())));
        let completed = (b"one".to_vec(), CommandStatuses::Completed, String::new());
        assert_eq!(
            command_reported(&agent.next_report()),
            Some(completed.clone())
        );
        assert!(!agent.restart_answered(Ok(())), "completed once");
        assert!(command_reported(&agent.next_report()).is_none());
        agent.handle(&restart_with(b"one"));
        assert!(!agent.take_pending_restart());
        assert_eq!(command_reported(&agent.next_report()), Some(completed));

        // A start that fails.
        agent.handle(&restart_with(b"two"));
        assert!(agent.take_pending_restart());
        agent.restart_handed(Ok(()));
        assert!(agent.restart_answered(Err("cannot start s: gone".to_string())));
        agent.next_report();
        assert_eq!(
            command_reported(&agent.next_report()),
            None,
            "reported once it changed"
        );
        agent.handle(&restart_with(b"two"));
        assert_eq!(
            command_reported(&agent.next_report()),
            Some((
                b"two".to_vec(),
                CommandStatuses::Failed,
                "cannot start s: gone".to_string()
            ))
        );

        // Without an identifier: each one restarts, and its statuses carry none.
        for _ in 0..2 {
            agent.handle(&restart_with(b""));
            assert!(agent.take_pending_restart());
            agent.restart_handed(Err("the supervisor is not accepting commands".to_string()));
            assert_eq!(
                command_reported(&agent.next_report()),
                Some((
                    Vec::new(),
                    CommandStatuses::Failed,
                    "the supervisor is not accepting commands".to_string()
                ))
            );
        }

        // The self-Agent: nothing declared, nothing restarted, nothing reported.
        let mut this = make_agent(&dir.path().join("self"));
        let declared = this.next_report().capabilities;
        assert_eq!(declared & AgentCapabilities::ReportsCommandStatus as u64, 0);
        this.handle(&restart_with(b"one"));
        assert!(!this.take_pending_restart());
        assert!(!this.restart_answered(Ok(())));
        assert!(command_reported(&this.next_report()).is_none());
    }

    /// CLT-self-update-one-lifecycle: the Client's own Agent takes one named package and refuses
    /// everything else. A package with an empty Selector reaches every consenting Agent
    /// (PKG-signed-packages-and-delivery), so without this the first fleet-wide Collector artifact
    /// an operator uploads would be written over the Client and take the host out of reach.
    /// Verifies: CLT-self-update-one-lifecycle
    #[test]
    fn the_self_agent_refuses_a_package_not_named_after_its_agent_type() {
        use hivevm_opamp::proto::{DownloadableFile, PackageAvailable, PackagesAvailable};

        let dir = tempfile::tempdir().expect("tempdir");
        let storage = Storage::new(dir.path().to_path_buf()).expect("storage");
        let mut agent = AgentState::new(
            "opamp-fleet-client".to_string(),
            storage,
            crate::platform::host::SystemHost,
        )
        .expect("agent");
        agent.accept_packages_named("opamp-client".to_string());
        let _ = agent.next_report();

        let offer = |name: &str| PackagesAvailable {
            packages: [(
                name.to_string(),
                PackageAvailable {
                    version: "2.0.0".to_string(),
                    file: Some(DownloadableFile {
                        download_url: "/x".to_string(),
                        content_hash: b"chash".to_vec(),
                        ..Default::default()
                    }),
                    hash: b"pkg-hash".to_vec(),
                    ..Default::default()
                },
            )]
            .into(),
            all_packages_hash: b"agg-1".to_vec(),
        };

        // A Collector's package, offered fleet-wide: refused, and nothing is downloaded.
        let handled = agent.handle(&ServerToAgent {
            packages_available: Some(offer("otelcol")),
            ..Default::default()
        });
        assert!(
            handled.package_download.is_none(),
            "nothing is fetched for a package this Agent does not take"
        );
        assert!(handled.send_report, "the refusal is reported, not silent");
        let statuses = agent
            .next_report()
            .package_statuses
            .expect("a package status");
        assert!(
            statuses.error_message.contains("opamp-client"),
            "the refusal names what this Agent would accept: {:?}",
            statuses.error_message
        );
        assert_eq!(
            statuses.server_provided_all_packages_hash, b"agg-1",
            "the aggregate is echoed so the Server stops re-offering it"
        );

        // The configured one is taken.
        let handled = agent.handle(&ServerToAgent {
            packages_available: Some(offer("opamp-client")),
            ..Default::default()
        });
        let download = handled
            .package_download
            .expect("the named package is taken");
        assert_eq!(download.name, "opamp-client");
    }

    /// One offer of a package, by name and hash — the shape both restore tests below hand to the
    /// Agent to ask "would you take this again?".
    fn package_offer(
        name: &str,
        version: &str,
        hash: &[u8],
    ) -> hivevm_opamp::proto::PackagesAvailable {
        use hivevm_opamp::proto::{DownloadableFile, PackageAvailable, PackagesAvailable};
        PackagesAvailable {
            packages: [(
                name.to_string(),
                PackageAvailable {
                    version: version.to_string(),
                    file: Some(DownloadableFile {
                        download_url: "/x".to_string(),
                        content_hash: b"chash".to_vec(),
                        ..Default::default()
                    }),
                    hash: hash.to_vec(),
                    ..Default::default()
                },
            )]
            .into(),
            all_packages_hash: b"agg-1".to_vec(),
        }
    }

    /// A record naming a version this binary is not is a record about a binary that is gone:
    /// `service uninstall` keeps the state, so reinstalling an older Client lands on top of what
    /// its successor wrote. Reported, it would tell the Server a version this host does not run —
    /// and the hash gate inside it would stop the package ever being offered here again.
    #[test]
    fn a_package_record_from_another_version_is_discarded_on_start() {
        let dir = tempfile::tempdir().expect("tempdir");
        let storage = Storage::new(dir.path().to_path_buf()).expect("storage");
        storage
            .store_package(&InstalledPackage {
                name: "opamp-client".to_string(),
                version: "9.9.9".to_string(),
                hash_hex: hex::encode(b"pkg-hash"),
            })
            .expect("store the record a successor left behind");

        let mut agent = AgentState::new(
            "opamp-fleet-client".to_string(),
            storage,
            crate::platform::host::SystemHost,
        )
        .expect("agent");
        agent.accept_packages_named("opamp-client".to_string());

        // What is claimed is what this binary *is* — never the version the record named.
        let statuses = agent
            .next_report()
            .package_statuses
            .expect("a package status");
        let reported = statuses
            .packages
            .get("opamp-client")
            .expect("the package this Client consents to is named from the first report");
        assert_eq!(
            Some(reported.agent_has_version.as_str()),
            hivevm_release::version::identity(crate::version::current()),
            "a version this Client does not run must not be reported as installed"
        );
        assert!(
            reported.agent_has_hash.is_empty(),
            "and no hash is invented for bytes no package delivered"
        );
        assert!(
            !dir.path().join("installed-package.json").exists(),
            "the stale record is dropped from disk, not only from memory"
        );

        // And the very bytes the record named are taken again, rather than echoed as in sync.
        let handled = agent.handle(&ServerToAgent {
            packages_available: Some(package_offer("opamp-client", "9.9.9", b"pkg-hash")),
            ..Default::default()
        });
        let download = handled
            .package_download
            .expect("the package is offered to this Client again");
        assert_eq!(download.name, "opamp-client");
    }

    /// The other half, and the one that matters more: an ordinary restart must keep its record.
    /// A Client that discarded it would reinstall the version it already runs on every start.
    #[test]
    fn a_package_record_for_the_running_version_survives_a_restart() {
        use hivevm_opamp::proto::PackageStatusEnum;

        let dir = tempfile::tempdir().expect("tempdir");
        let storage = Storage::new(dir.path().to_path_buf()).expect("storage");
        storage
            .store_package(&InstalledPackage {
                name: "opamp-client".to_string(),
                // What the Server was told to offer: the release, without the build metadata this
                // binary carries (OPS-each-program-stamps-its-version).
                version: hivevm_release::version::parse(crate::version::current())
                    .expect("this build's version parses")
                    .identity()
                    .to_string(),
                hash_hex: hex::encode(b"pkg-hash"),
            })
            .expect("store");

        let mut agent = AgentState::new(
            "opamp-fleet-client".to_string(),
            storage,
            crate::platform::host::SystemHost,
        )
        .expect("agent");
        agent.accept_packages_named("opamp-client".to_string());

        let statuses = agent
            .next_report()
            .package_statuses
            .expect("a package status");
        let status = statuses.packages.get("opamp-client").expect("the package");
        assert_eq!(status.status, PackageStatusEnum::Installed as i32);
        assert!(dir.path().join("installed-package.json").exists());

        // Offered the version it runs, this Client is in sync and downloads nothing.
        let running =
            hivevm_release::version::identity(crate::version::current()).expect("this version");
        let handled = agent.handle(&ServerToAgent {
            packages_available: Some(package_offer("opamp-client", running, b"pkg-hash")),
            ..Default::default()
        });
        assert!(
            handled.package_download.is_none(),
            "a restarted Client must not reinstall the version it already runs"
        );
    }

    /// SRV-deployments-and-pinned-rollouts §18: for the package that carries this Client, *already
    /// installed* is what this process runs — never a hash in a record. The same bytes can be
    /// published under a new version, and a record about a binary that is gone must not swallow the
    /// offer that would replace it: the Server offers because the Agent reports running something
    /// older, and a Client that answered "in sync" from its record would strand the host on what it
    /// runs, for good.
    // Verifies: SRV-deployments-and-pinned-rollouts
    #[test]
    fn the_clients_own_offer_is_settled_by_the_version_it_runs_not_by_a_recorded_hash() {
        let dir = tempfile::tempdir().expect("tempdir");
        let storage = Storage::new(dir.path().to_path_buf()).expect("storage");
        storage
            .store_package(&InstalledPackage {
                name: "opamp-client".to_string(),
                version: hivevm_release::version::identity(crate::version::current())
                    .expect("this version")
                    .to_string(),
                hash_hex: hex::encode(b"pkg-hash"),
            })
            .expect("store");

        let mut agent = AgentState::new(
            "opamp-fleet-client".to_string(),
            storage,
            crate::platform::host::SystemHost,
        )
        .expect("agent");
        agent.accept_packages_named("opamp-client".to_string());

        // The record's own hash, under a version this Client does not run: taken, not echoed.
        let handled = agent.handle(&ServerToAgent {
            packages_available: Some(package_offer("opamp-client", "9.9.9", b"pkg-hash")),
            ..Default::default()
        });
        let download = handled
            .package_download
            .expect("a version this Client does not run is installed, whatever the record holds");
        assert_eq!(download.version, "9.9.9");

        // A Supervisor keeps the hash test: the Managed Process's version is numbered in whatever
        // space the operator chose, so the same bytes are the same package and nothing else is.
        let dir = tempfile::tempdir().expect("tempdir");
        let storage = Storage::new(dir.path().to_path_buf()).expect("storage");
        storage
            .store_package(&InstalledPackage {
                name: "otelcol".to_string(),
                version: "2.0.0".to_string(),
                hash_hex: hex::encode(b"pkg-hash"),
            })
            .expect("store");
        let mut supervised = AgentState::supervised(
            "otelcol".to_string(),
            "otelcol".to_string(),
            storage,
            crate::platform::host::SystemHost,
        )
        .expect("agent");
        supervised.accept_packages();
        let handled = supervised.handle(&ServerToAgent {
            packages_available: Some(package_offer("otelcol", "2.0.0", b"pkg-hash")),
            ..Default::default()
        });
        assert!(
            handled.package_download.is_none(),
            "the same bytes are the package a Supervisor already installed"
        );
    }

    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn a_package_offer_for_the_named_package_is_acknowledged_installing_and_handed_over() {
        use hivevm_opamp::proto::{
            DownloadableFile, PackageAvailable, PackageStatusEnum, PackagesAvailable,
        };
        let dir = tempfile::tempdir().expect("tempdir");
        let storage = Storage::new(dir.path().to_path_buf()).expect("storage");
        let mut agent = AgentState::supervised(
            "otelcol".to_string(),
            "otelcol".to_string(),
            storage,
            crate::platform::host::SystemHost,
        )
        .expect("agent");
        agent.accept_packages();
        let _ = agent.next_report();

        // The two package capabilities are declared once a package is accepted.
        let caps = agent.next_report().capabilities;
        assert_ne!(caps & AgentCapabilities::AcceptsPackages as u64, 0);
        assert_ne!(caps & AgentCapabilities::ReportsPackageStatuses as u64, 0);

        let offer = PackagesAvailable {
            packages: [(
                "otelcol".to_string(),
                PackageAvailable {
                    version: "2.0.0".to_string(),
                    file: Some(DownloadableFile {
                        download_url: "/api/v1/packages/otelcol/file".to_string(),
                        content_hash: b"chash".to_vec(),
                        ..Default::default()
                    }),
                    hash: b"pkg-hash".to_vec(),
                    ..Default::default()
                },
            )]
            .into(),
            all_packages_hash: b"agg-1".to_vec(),
        };
        let handled = agent.handle(&ServerToAgent {
            packages_available: Some(offer.clone()),
            ..Default::default()
        });
        assert!(handled.send_report);
        let download = handled.package_download.expect("a download");
        assert_eq!(download.name, "otelcol");
        assert_eq!(download.version, "2.0.0");
        assert_eq!(download.content_hash, b"chash");

        // The next report acknowledges Installing.
        let statuses = agent.next_report().package_statuses.expect("statuses");
        assert_eq!(
            statuses.packages["otelcol"].status,
            PackageStatusEnum::Installing as i32
        );

        // While the artifact is on the wire the status is Downloading, carrying how far it has
        // got — the Baseline's interim reporting, which is what keeps a minutes-long transfer
        // distinguishable from a stuck install.
        agent.package_downloading(PackageDownloadDetails {
            download_percent: 42.5,
            download_bytes_per_second: 1_048_576.0,
        });
        let status = agent
            .next_report()
            .package_statuses
            .expect("statuses")
            .packages["otelcol"]
            .clone();
        assert_eq!(status.status, PackageStatusEnum::Downloading as i32);
        let details = status.download_details.expect("details while downloading");
        assert!((details.download_percent - 42.5).abs() < f64::EPSILON);
        assert!((details.download_bytes_per_second - 1_048_576.0).abs() < f64::EPSILON);
        assert_eq!(
            status.server_offered_hash, b"pkg-hash",
            "the Baseline requires the offered hash while downloading"
        );
        assert!(
            status.error_message.is_empty(),
            "downloading is not an error"
        );

        // Bytes in, applying: back to Installing, and the details go with the status they belong
        // to ("should only be set if status is Downloading").
        agent.package_downloaded();
        let status = agent
            .next_report()
            .package_statuses
            .expect("statuses")
            .packages["otelcol"]
            .clone();
        assert_eq!(status.status, PackageStatusEnum::Installing as i32);
        assert!(status.download_details.is_none());

        // A repeat of the same offer while in flight is not re-entered.
        let again = agent.handle(&ServerToAgent {
            packages_available: Some(offer),
            ..Default::default()
        });
        assert!(again.package_download.is_none(), "no re-download in flight");

        // The Supervisor installed it: Installed, at the offered version, aggregate echoed.
        agent.package_applied(b"pkg-hash".to_vec(), Ok("2.0.0".to_string()));
        let statuses = agent.next_report().package_statuses.expect("statuses");
        let status = &statuses.packages["otelcol"];
        assert_eq!(status.status, PackageStatusEnum::Installed as i32);
        assert_eq!(status.agent_has_version, "2.0.0");
        assert_eq!(statuses.server_provided_all_packages_hash, b"agg-1");

        // A re-offer of the same package is now recognised as already installed — no re-download.
        let settled = agent.handle(&ServerToAgent {
            packages_available: Some(PackagesAvailable {
                packages: [(
                    "otelcol".to_string(),
                    PackageAvailable {
                        version: "2.0.0".to_string(),
                        file: Some(DownloadableFile {
                            download_url: "/x".to_string(),
                            content_hash: b"chash".to_vec(),
                            ..Default::default()
                        }),
                        hash: b"pkg-hash".to_vec(),
                        ..Default::default()
                    },
                )]
                .into(),
                all_packages_hash: b"agg-1".to_vec(),
            }),
            ..Default::default()
        });
        assert!(settled.package_download.is_none(), "already installed");
    }

    /// An `Addon` is not a Managed Process's binary, and the only thing this Client can do with a
    /// package is *be* that binary — so an offer carrying nothing but addons is refused rather
    /// than installed over the process they were meant to extend, and the refusal is reported.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn an_addon_package_is_refused_instead_of_overwriting_the_binary() {
        use hivevm_opamp::proto::{DownloadableFile, PackageAvailable, PackagesAvailable};
        let dir = tempfile::tempdir().expect("tempdir");
        let storage = Storage::new(dir.path().to_path_buf()).expect("storage");
        let mut agent = AgentState::supervised(
            "otelcol".to_string(),
            "otelcol".to_string(),
            storage,
            crate::platform::host::SystemHost,
        )
        .expect("agent");
        agent.accept_packages();
        let _ = agent.next_report();

        let handled = agent.handle(&ServerToAgent {
            packages_available: Some(PackagesAvailable {
                packages: [(
                    "otelcol".to_string(),
                    PackageAvailable {
                        r#type: PackageType::Addon as i32,
                        version: "2.0.0".to_string(),
                        file: Some(DownloadableFile {
                            download_url: "/api/v1/packages/otelcol/file".to_string(),
                            content_hash: b"chash".to_vec(),
                            ..Default::default()
                        }),
                        hash: b"addon-hash".to_vec(),
                    },
                )]
                .into(),
                all_packages_hash: b"agg-addon".to_vec(),
            }),
            ..Default::default()
        });
        assert!(
            handled.package_download.is_none(),
            "an addon is never downloaded, let alone swapped over the binary"
        );
        assert!(handled.send_report, "the refusal is reported at once");

        // The failure is about the offer, not about one package — which is exactly what the
        // Baseline's `PackageStatuses.error_message` is for ("not related to any particular
        // single package"), so it rides there and the packages map stays empty.
        let statuses = agent.next_report().package_statuses.expect("statuses");
        assert!(
            statuses.error_message.contains("addon"),
            "the reason names what was refused: {}",
            statuses.error_message
        );
        assert!(statuses.packages.is_empty(), "nothing was installed");
        // A refusal is a report, not a loop: the aggregate is echoed so the offer ends.
        assert_eq!(statuses.server_provided_all_packages_hash, b"agg-addon");
    }

    /// An offer of two top-level packages is refused whole: an Agent has one binary to replace,
    /// and picking one of the two would let the order of a map decide what runs.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn an_offer_of_two_top_level_packages_is_refused() {
        let dir = tempfile::tempdir().expect("tempdir");
        let storage = Storage::new(dir.path().to_path_buf()).expect("storage");
        let mut agent = AgentState::supervised(
            "otelcol".to_string(),
            "otelcol".to_string(),
            storage,
            crate::platform::host::SystemHost,
        )
        .expect("agent");
        agent.accept_packages();
        let _ = agent.next_report();

        let mut offer = package_offer("otelcol", "1.0.0", b"one");
        offer
            .packages
            .extend(package_offer("otelcol-extra", "1.0.0", b"two").packages);
        let handled = agent.handle(&ServerToAgent {
            packages_available: Some(offer),
            ..Default::default()
        });
        assert!(handled.package_download.is_none(), "neither is fetched");
        assert!(handled.send_report, "the refusal is reported at once");
        let statuses = agent.next_report().package_statuses.expect("statuses");
        assert!(
            statuses.error_message.contains("two top-level packages"),
            "{}",
            statuses.error_message
        );
        assert!(statuses.packages.is_empty(), "nothing was installed");
        assert_eq!(statuses.server_provided_all_packages_hash, b"agg-1");
    }

    /// A Supervisor takes a package only for its own Agent type, and never one older than it
    /// runs: both are refused before anything is downloaded, and the reason is reported.
    /// Verifies: PKG-signed-packages-and-delivery, PKG-versions-high-water-mark-floor
    #[test]
    fn a_package_for_another_type_or_an_older_version_is_refused() {
        use crate::supervisor::ports::AgentStorage as _;
        let dir = tempfile::tempdir().expect("tempdir");
        let storage = Storage::new(dir.path().to_path_buf()).expect("storage");
        storage
            .store_package(&crate::supervisor::ports::InstalledPackage {
                name: "otelcol".to_string(),
                version: "0.110.0".to_string(),
                hash_hex: hex::encode(b"installed"),
            })
            .expect("store");
        let mut agent = AgentState::supervised(
            "otelcol".to_string(),
            "otelcol".to_string(),
            storage,
            crate::platform::host::SystemHost,
        )
        .expect("agent");
        agent.accept_packages();
        let _ = agent.next_report();

        for (offer, reason) in [
            (package_offer("fluent-bit", "3.1.0", b"other"), "fluent-bit"),
            (package_offer("otelcol", "0.109.0", b"older"), "older"),
        ] {
            let handled = agent.handle(&ServerToAgent {
                packages_available: Some(offer),
                ..Default::default()
            });
            assert!(
                handled.package_download.is_none(),
                "{reason}: nothing is fetched"
            );
            let statuses = agent.next_report().package_statuses.expect("statuses");
            assert!(
                statuses.error_message.contains(reason),
                "{reason}: {}",
                statuses.error_message
            );
        }
        let handled = agent.handle(&ServerToAgent {
            packages_available: Some(package_offer("otelcol", "0.111.0", b"newer")),
            ..Default::default()
        });
        assert!(
            handled.package_download.is_some(),
            "a newer one of its own type is taken"
        );
    }

    /// A Supervisor of type `otelcol` over its own directory, holding `marks`, taking packages.
    fn supervisor_with_marks(
        dir: &std::path::Path,
        marks: &std::sync::Arc<dyn HighWaterMarks>,
    ) -> AgentState {
        let mut agent = AgentState::supervised(
            "otelcol".to_string(),
            "otelcol".to_string(),
            Storage::new(dir.to_path_buf()).expect("storage"),
            crate::platform::host::SystemHost,
        )
        .expect("agent")
        .with_high_water(marks.clone());
        agent.accept_packages();
        let _ = agent.next_report();
        agent
    }

    /// Offers `version` and answers whether a download was scheduled, and the reported refusal.
    fn offered(agent: &mut AgentState, version: &str, hash: &[u8]) -> (bool, String) {
        let handled = agent.handle(&ServerToAgent {
            packages_available: Some(package_offer("otelcol", version, hash)),
            ..Default::default()
        });
        let statuses = agent.next_report().package_statuses.expect("statuses");
        (handled.package_download.is_some(), statuses.error_message)
    }

    /// A Supervisor with no installed record and no mark refuses an offer at `1.19`: nothing is
    /// downloaded, and the reason names the version (PKG-versions-high-water-mark-floor §7).
    /// Verifies: PKG-versions-high-water-mark-floor
    #[test]
    fn a_supervisor_refuses_an_offer_whose_version_is_not_semver() {
        let dir = tempfile::tempdir().expect("tempdir");
        let marks: std::sync::Arc<dyn HighWaterMarks> =
            std::sync::Arc::new(crate::platform::storage::HighWaterFile::open(dir.path()));
        let mut agent = supervisor_with_marks(&dir.path().join("otelcol"), &marks);
        for version in ["1.19", "24.04.1", "nightly"] {
            let (downloads, why) = offered(&mut agent, version, version.as_bytes());
            assert!(!downloads, "{version}: nothing is fetched");
            assert!(
                why.contains(&format!("{version:?}")) && why.contains("SemVer"),
                "{version}: {why}"
            );
        }
        assert!(
            offered(&mut agent, "1.19.0", b"semver").0,
            "1.19.0 is taken"
        );
    }

    /// The mark rises on `Installed` and on nothing else: a failed apply, which rolled back to the
    /// predecessor, leaves it and the version reported where they were; an `Installed` raises it
    /// and writes the file owner-only (PKG-versions-high-water-mark-floor §8).
    /// Verifies: PKG-versions-high-water-mark-floor
    #[test]
    fn the_mark_rises_only_when_a_package_is_installed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join(crate::platform::storage::HIGH_WATER_FILE);
        let marks: std::sync::Arc<dyn HighWaterMarks> =
            std::sync::Arc::new(crate::platform::storage::HighWaterFile::open(dir.path()));
        let mut agent = supervisor_with_marks(&dir.path().join("otelcol"), &marks);

        assert!(offered(&mut agent, "0.110.0", b"v110").0);
        agent.package_applied(b"v110".to_vec(), Ok("0.110.0".to_string()));
        assert_eq!(marks.mark("otelcol"), Ok(Some("0.110.0".to_string())));
        let on_disk: std::collections::BTreeMap<String, String> =
            serde_json::from_slice(&std::fs::read(&file).expect("the mark file")).expect("json");
        assert_eq!(on_disk["otelcol"], "0.110.0");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&file).expect("meta").permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "owner-only");
        }

        assert!(offered(&mut agent, "0.111.0", b"v111").0);
        agent.package_applied(b"v111".to_vec(), Err("would not stay up".to_string()));
        assert_eq!(
            marks.mark("otelcol"),
            Ok(Some("0.110.0".to_string())),
            "a rollback moves nothing"
        );
        let statuses = agent.next_report().package_statuses.expect("statuses");
        assert_eq!(
            statuses.packages["otelcol"].agent_has_version, "0.110.0",
            "the predecessor runs"
        );
    }

    /// A Supervisor reports the version of the Package it installed as its own attribute, on the
    /// next report after the install, and keeps it across a rollback, which leaves the predecessor
    /// running; it reports none before its first install. The Client Agent reports none, and a
    /// Managed Process cannot state it (SRV-deployments-and-pinned-rollouts §25).
    /// Verifies: SRV-deployments-and-pinned-rollouts
    #[test]
    fn a_supervisor_reports_the_version_of_the_package_it_installed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let marks: std::sync::Arc<dyn HighWaterMarks> =
            std::sync::Arc::new(crate::platform::storage::HighWaterFile::open(dir.path()));
        let mut agent = supervisor_with_marks(&dir.path().join("otelcol"), &marks);
        let installed = |description: &AgentDescription| {
            hivevm_opamp::attributes::string_value(
                &description.non_identifying_attributes,
                "supervisor.package.version",
            )
            .map(str::to_string)
        };
        // A process that names it is not heard: the key is outside `service.*`.
        agent.set_process_description(AgentDescription {
            identifying_attributes: vec![string_attr("service.version", "2.14.3")],
            non_identifying_attributes: vec![string_attr("supervisor.package.version", "9.9.9")],
        });
        assert_eq!(installed(&agent.describe()), None, "nothing installed yet");

        assert!(offered(&mut agent, "2.14.4-0.r.2", b"r2").0);
        agent.package_applied(b"r2".to_vec(), Ok("2.14.4-0.r.2".to_string()));
        let report = agent.next_report();
        let description = report
            .agent_description
            .expect("the install sends the description again");
        assert_eq!(installed(&description).as_deref(), Some("2.14.4-0.r.2"));
        assert_eq!(
            hivevm_opamp::attributes::string_value(
                &description.identifying_attributes,
                "service.version"
            ),
            Some("2.14.3"),
            "the program keeps the version it reports"
        );

        assert!(offered(&mut agent, "2.14.4-0.r.3", b"r3").0);
        agent.package_applied(b"r3".to_vec(), Err("would not stay up".to_string()));
        assert_eq!(
            installed(&agent.describe()).as_deref(),
            Some("2.14.4-0.r.2"),
            "a rollback leaves the predecessor, which is what runs"
        );

        // A restarted Client restores it from the record.
        let mut restarted = supervisor_with_marks(&dir.path().join("otelcol"), &marks);
        restarted.accept_packages();
        assert_eq!(
            installed(&restarted.describe()).as_deref(),
            Some("2.14.4-0.r.2")
        );

        let client = make_agent(&dir.path().join("client"));
        assert_eq!(
            installed(&client.describe()),
            None,
            "the Client Agent reports none"
        );
    }

    /// An installed record an older Client wrote under `1.19` is dropped at load: the Agent
    /// reports no `agent_has_version`, and nothing enters the mark
    /// (PKG-versions-high-water-mark-floor §10).
    /// Verifies: PKG-versions-high-water-mark-floor
    #[test]
    fn an_installed_record_whose_version_is_not_semver_is_dropped_at_load() {
        let dir = tempfile::tempdir().expect("tempdir");
        let supervisor = dir.path().join("otelcol");
        Storage::new(supervisor.clone())
            .expect("storage")
            .store_package(&InstalledPackage {
                name: "otelcol".to_string(),
                version: "1.19".to_string(),
                hash_hex: hex::encode(b"old"),
            })
            .expect("store");
        let marks: std::sync::Arc<dyn HighWaterMarks> =
            std::sync::Arc::new(crate::platform::storage::HighWaterFile::open(dir.path()));
        let mut agent = supervisor_with_marks(&supervisor, &marks);

        assert!(
            !supervisor.join("installed-package.json").exists(),
            "the record is deleted"
        );
        assert_eq!(marks.mark("otelcol"), Ok(None));
        // The first offer keys the status; it reports nothing installed.
        let handled = agent.handle(&ServerToAgent {
            packages_available: Some(package_offer("otelcol", "1.19.0", b"republished")),
            ..Default::default()
        });
        assert!(handled.package_download.is_some(), "a first rollout");
        let statuses = agent.next_report().package_statuses.expect("statuses");
        assert_eq!(statuses.packages["otelcol"].agent_has_version, "");
    }

    /// A reply declaring a Capability Set, so a test can say what the Server accepts.
    fn declaring(capabilities: u64) -> ServerToAgent {
        ServerToAgent {
            capabilities,
            ..Default::default()
        }
    }

    /// SEC-connection-settings-never-plaintext §14: once the Server has declared its capabilities,
    /// package status stops going to one that cannot take it. The Baseline makes this a MUST in
    /// both directions.
    /// Verifies: SEC-connection-settings-never-plaintext
    #[test]
    fn package_statuses_stop_once_the_server_says_it_accepts_none() {
        let dir = tempfile::tempdir().expect("tempdir");
        let storage = Storage::new(dir.path().to_path_buf()).expect("storage");
        let mut agent = AgentState::supervised(
            "otelcol".to_string(),
            "otelcol".to_string(),
            storage,
            crate::platform::host::SystemHost,
        )
        .expect("agent");
        agent.accept_packages();

        // A Server that takes status reports and offers configuration, but no package status.
        agent.handle(&declaring(
            ServerCapabilities::AcceptsStatus as u64
                | ServerCapabilities::OffersRemoteConfig as u64,
        ));
        agent.force_full();
        assert!(
            agent.next_report().package_statuses.is_none(),
            "an undeclared capability must not be exercised"
        );

        // …and it comes back the moment the Server declares the bit.
        agent.handle(&declaring(
            ServerCapabilities::AcceptsStatus as u64
                | ServerCapabilities::AcceptsPackagesStatus as u64,
        ));
        agent.force_full();
        assert!(agent.next_report().package_statuses.is_some());
    }

    /// And the optimistic half (SEC-connection-settings-never-plaintext §12): before the Server has
    /// said anything there is nothing to obey, so the first report — which necessarily precedes any
    /// declaration — carries everything.
    /// Verifies: SEC-connection-settings-never-plaintext
    #[test]
    fn package_statuses_ride_until_the_server_has_spoken() {
        let dir = tempfile::tempdir().expect("tempdir");
        let storage = Storage::new(dir.path().to_path_buf()).expect("storage");
        let mut agent = AgentState::supervised(
            "otelcol".to_string(),
            "otelcol".to_string(),
            storage,
            crate::platform::host::SystemHost,
        )
        .expect("agent");
        agent.accept_packages();
        assert!(agent.next_report().package_statuses.is_some());
    }

    /// SEC-connection-settings-never-plaintext §13, and the reason the naive gate is wrong: a
    /// Server may send an offer *without* declaring `OffersConnectionSettings` — this project's own
    /// does exactly that for a `[telemetry_offer]`-only or `[client_ca]`-only configuration.
    /// Withholding the acknowledgement would leave its hash gate open and have it re-offer for
    /// ever, so the offer arms the report.
    /// Verifies: SEC-connection-settings-never-plaintext
    #[test]
    fn a_connection_settings_status_is_reported_to_a_server_that_offered_without_declaring_the_bit()
    {
        let dir = tempfile::tempdir().expect("tempdir");
        let storage = Storage::new(dir.path().to_path_buf()).expect("storage");
        let mut agent = AgentState::new(
            "self".to_string(),
            storage,
            crate::platform::host::SystemHost,
        )
        .expect("agent");

        agent.handle(&ServerToAgent {
            // Only the one bit every Server MUST set — no OffersConnectionSettings.
            capabilities: ServerCapabilities::AcceptsStatus as u64,
            connection_settings: Some(hivevm_opamp::proto::ConnectionSettingsOffers {
                hash: b"offer-1".to_vec(),
                own_logs: Some(hivevm_opamp::proto::TelemetryConnectionSettings {
                    destination_endpoint: "https://collector.example:4318/v1/logs".to_string(),
                    ..Default::default()
                }),
                ..Default::default()
            }),
            ..Default::default()
        });

        let status = agent
            .next_report()
            .connection_settings_status
            .expect("the offer arms the report whatever the bitmask says");
        assert_eq!(status.last_connection_settings_hash, b"offer-1");
    }

    /// The other side of SEC-connection-settings-never-plaintext §12, and the only shape where the
    /// gate is actually observable: a **restarted** Client holds a status from its persisted
    /// settings (SEC-connection-settings-never-plaintext) without any offer having arrived in this
    /// process. Sent to a Server that declares only the mandatory bit, that status exercises a
    /// capability the Server never claimed — so it is withheld until the Server either declares the
    /// bit or offers something.
    /// Verifies: SEC-connection-settings-never-plaintext
    #[test]
    fn a_restored_connection_settings_status_is_withheld_from_a_server_that_never_offers() {
        let dir = tempfile::tempdir().expect("tempdir");
        let storage = Storage::new(dir.path().to_path_buf()).expect("storage");
        let mut agent = AgentState::new(
            "self".to_string(),
            storage,
            crate::platform::host::SystemHost,
        )
        .expect("agent");
        // What `runtime.rs` does at startup when `connection-settings.pb` exists.
        agent.adopt_connection_settings(b"persisted-1");

        agent.handle(&declaring(ServerCapabilities::AcceptsStatus as u64));
        agent.force_full();
        assert!(
            agent.next_report().connection_settings_status.is_none(),
            "an undeclared capability must not be exercised"
        );

        // Declaring the bit brings it straight back.
        agent.handle(&declaring(
            ServerCapabilities::AcceptsStatus as u64
                | ServerCapabilities::OffersConnectionSettings as u64,
        ));
        agent.force_full();
        assert!(agent.next_report().connection_settings_status.is_some());
    }

    /// SEC-connection-settings-never-plaintext §16, written as an assertion so the deliberate
    /// non-gate cannot be silently reversed by someone applying the MUST field by field.
    /// `OffersRemoteConfig` says the Server *can offer* configuration; what licenses this inbound
    /// status is `AcceptsStatus`, and gating it would silence the hash the Server's re-offer
    /// decision depends on.
    /// Verifies: SEC-connection-settings-never-plaintext
    #[test]
    fn a_remote_config_status_rides_to_a_server_that_offers_no_remote_config() {
        let dir = tempfile::tempdir().expect("tempdir");
        let storage = Storage::new(dir.path().to_path_buf()).expect("storage");
        let mut agent = AgentState::supervised(
            "otelcol".to_string(),
            "otelcol".to_string(),
            storage,
            crate::platform::host::SystemHost,
        )
        .expect("agent");

        // A configuration was offered and acknowledged at some point…
        agent.handle(&ServerToAgent {
            remote_config: Some(AgentRemoteConfig {
                config: Some(AgentConfigMap {
                    config_map: Default::default(),
                }),
                config_hash: b"cfg-1".to_vec(),
            }),
            ..Default::default()
        });
        // …and the Server now declares nothing but the mandatory bit.
        agent.handle(&declaring(ServerCapabilities::AcceptsStatus as u64));
        agent.force_full();

        let status = agent
            .next_report()
            .remote_config_status
            .expect("the config hash must keep flowing, or the Server re-offers for ever");
        assert_eq!(status.last_remote_config_hash, b"cfg-1");
    }

    /// The headers a `DownloadableFile` names travel to the download that has to use them — the
    /// credential a referenced source needs (PKG-signed-packages-and-delivery), which the Server
    /// fills from the operator's configuration.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn a_package_offer_hands_its_download_headers_to_the_transport() {
        use hivevm_opamp::proto::{
            DownloadableFile, Header, Headers, PackageAvailable, PackagesAvailable,
        };

        let dir = tempfile::tempdir().expect("tempdir");
        let storage = Storage::new(dir.path().to_path_buf()).expect("storage");
        let mut agent = AgentState::supervised(
            "otelcol".to_string(),
            "otelcol".to_string(),
            storage,
            crate::platform::host::SystemHost,
        )
        .expect("agent");
        agent.accept_packages();

        let handled = agent.handle(&ServerToAgent {
            packages_available: Some(PackagesAvailable {
                packages: [(
                    "otelcol".to_string(),
                    PackageAvailable {
                        r#type: PackageType::TopLevel as i32,
                        version: "1.2.3".to_string(),
                        file: Some(DownloadableFile {
                            download_url: "https://mirror.example/otelcol.tar.gz".to_string(),
                            content_hash: b"hash".to_vec(),
                            signature: Vec::new(),
                            headers: Some(Headers {
                                headers: vec![Header {
                                    key: "X-Api-Key".to_string(),
                                    value: "operator-secret".to_string(),
                                }],
                            }),
                        }),
                        hash: b"pkg".to_vec(),
                    },
                )]
                .into(),
                all_packages_hash: b"agg".to_vec(),
            }),
            ..Default::default()
        });

        let download = handled.package_download.expect("a download");
        assert_eq!(
            download.headers,
            vec![("X-Api-Key".to_string(), "operator-secret".to_string())]
        );
    }

    /// The health a Supervisor reports while the second service is not reached, for the reason
    /// `status` names.
    fn waiting_for(status: &str) -> ComponentHealth {
        ComponentHealth {
            healthy: false,
            status: status.to_string(),
            ..Default::default()
        }
    }

    /// A configuration that waits for the second service stays `APPLYING` and names why, as the
    /// Supervisor's health says it — down or refused; once a start reaches the service the reason
    /// goes, and the acknowledgement closes it. A health that comes after it changes nothing.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[test]
    fn a_configuration_that_waits_for_the_second_service_stays_applying_and_says_why() {
        use crate::supervisor::ports::{REFUSED, UNREACHABLE};
        let dir = tempfile::tempdir().expect("tempdir");
        let mut agent = supervised_agent(dir.path());
        let _ = agent.next_report();
        agent.set_process_health(waiting_for(UNREACHABLE));
        let _ = agent.next_report();
        agent.handle(&ServerToAgent {
            remote_config: Some(remote_config(b"x: 1\n", b"hash-1")),
            ..Default::default()
        });
        let status = agent.next_report().remote_config_status.expect("a status");
        assert_eq!(status.status, RemoteConfigStatuses::Applying as i32);
        assert_eq!(
            status.error_message, UNREACHABLE,
            "it waits from its receipt"
        );

        agent.set_process_health(waiting_for(REFUSED));
        let status = agent.next_report().remote_config_status.expect("a status");
        assert_eq!(status.status, RemoteConfigStatuses::Applying as i32);
        assert_eq!(status.last_remote_config_hash, b"hash-1");
        assert_eq!(status.error_message, REFUSED);

        agent.set_process_health(ComponentHealth {
            healthy: true,
            status: "running".to_string(),
            ..Default::default()
        });
        let status = agent.next_report().remote_config_status.expect("a status");
        assert_eq!(status.status, RemoteConfigStatuses::Applying as i32);
        assert!(status.error_message.is_empty(), "{status:?}");

        agent.config_applied(b"hash-1".to_vec(), Ok(()));
        let status = agent.next_report().remote_config_status.expect("a status");
        assert_eq!(status.status, RemoteConfigStatuses::Applied as i32);
        assert!(status.error_message.is_empty(), "{status:?}");

        agent.set_process_health(waiting_for(UNREACHABLE));
        assert!(
            agent.next_report().remote_config_status.is_none(),
            "an applied configuration waits for nothing"
        );
    }

    /// A package that waits for the second service stays `Installing` and names why, as the
    /// Supervisor's health says it; a package still downloading does not, and the outcome
    /// replaces the reason.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[test]
    fn a_package_that_waits_for_the_second_service_stays_installing_and_says_why() {
        use crate::supervisor::ports::UNREACHABLE;
        let dir = tempfile::tempdir().expect("tempdir");
        let mut agent = supervised_agent(dir.path());
        agent.accept_packages();
        agent.local.installing = Some(PackageDownload {
            name: "otelcol".to_string(),
            version: "2.0.0".to_string(),
            hash: b"new".to_vec(),
            download_url: String::new(),
            content_hash: Vec::new(),
            signature: Vec::new(),
            headers: Vec::new(),
        });
        agent.package_downloading(PackageDownloadDetails::default());
        let status = |agent: &mut AgentState| {
            agent
                .next_report()
                .package_statuses
                .expect("statuses")
                .packages["otelcol"]
                .clone()
        };

        agent.set_process_health(waiting_for(UNREACHABLE));
        let downloading = status(&mut agent);
        assert_eq!(
            downloading.status,
            hivevm_opamp::proto::PackageStatusEnum::Downloading as i32
        );
        assert!(downloading.error_message.is_empty(), "{downloading:?}");

        agent.package_downloaded();
        let waiting = status(&mut agent);
        assert_eq!(
            waiting.status,
            hivevm_opamp::proto::PackageStatusEnum::Installing as i32
        );
        assert_eq!(waiting.error_message, UNREACHABLE);

        agent.package_applied(b"new".to_vec(), Ok("2.0.0".to_string()));
        let installed = status(&mut agent);
        assert_eq!(
            installed.status,
            hivevm_opamp::proto::PackageStatusEnum::Installed as i32
        );
        assert!(installed.error_message.is_empty(), "{installed:?}");
    }

    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn a_failed_package_reports_installed_failed_and_keeps_the_old_version() {
        let dir = tempfile::tempdir().expect("tempdir");
        let storage = Storage::new(dir.path().to_path_buf()).expect("storage");
        let mut agent = AgentState::supervised(
            "otelcol".to_string(),
            "otelcol".to_string(),
            storage,
            crate::platform::host::SystemHost,
        )
        .expect("agent");
        agent.accept_packages();
        agent.local.offered_all_packages_hash = b"agg-2".to_vec();
        agent.local.server_offered = Some(("9.9.9".to_string(), b"bad".to_vec()));
        agent.local.installing = Some(PackageDownload {
            name: "otelcol".to_string(),
            version: "9.9.9".to_string(),
            hash: b"bad".to_vec(),
            download_url: String::new(),
            content_hash: Vec::new(),
            signature: Vec::new(),
            headers: Vec::new(),
        });

        agent.package_applied(b"bad".to_vec(), Err("would not stay up".to_string()));
        let statuses = agent.next_report().package_statuses.expect("statuses");
        let status = &statuses.packages["otelcol"];
        assert_eq!(
            status.status,
            hivevm_opamp::proto::PackageStatusEnum::InstallFailed as i32
        );
        assert_eq!(status.error_message, "would not stay up");
        // A failure is a report, not a loop: the aggregate is echoed so the Server stops
        // re-offering.
        assert_eq!(statuses.server_provided_all_packages_hash, b"agg-2");
    }

    /// A self-update ends in the process after the one that was offered it: the outcome that
    /// process reports echoes the aggregate of the earlier offer, which it never received, so the
    /// Server does not offer a version that was rolled back again.
    /// Verifies: CLT-self-update-one-lifecycle
    #[test]
    fn an_outcome_of_an_earlier_process_echoes_the_offer_it_was_made_on() {
        let dir = tempfile::tempdir().expect("tempdir");
        let storage = Storage::new(dir.path().to_path_buf()).expect("storage");
        let mut agent = AgentState::supervised(
            "supervisor".to_string(),
            "supervisor".to_string(),
            storage,
            crate::platform::host::SystemHost,
        )
        .expect("agent");
        agent.accept_packages();
        assert!(
            agent.offered_all_packages_hash().is_empty(),
            "a fresh process took no offer"
        );

        agent.offered_earlier(b"agg-earlier".to_vec());
        agent.package_applied(b"bad".to_vec(), Err("did not stay up".to_string()));
        let statuses = agent.next_report().package_statuses.expect("statuses");
        assert_eq!(statuses.server_provided_all_packages_hash, b"agg-earlier");
    }

    /// Verifies: SEC-connection-settings-never-plaintext
    #[test]
    fn a_connection_offer_is_acknowledged_applying_and_handed_to_the_transport() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut agent = make_agent(dir.path());
        let _ = agent.next_report();

        // Every Agent declares it can accept and report on connection settings
        // (SEC-connection-settings-never-plaintext).
        let caps = agent.next_report().capabilities;
        assert_ne!(
            caps & AgentCapabilities::AcceptsOpAmpConnectionSettings as u64,
            0
        );
        assert_ne!(
            caps & AgentCapabilities::ReportsConnectionSettingsStatus as u64,
            0
        );

        let offer = ConnectionSettingsOffers {
            hash: b"offer-1".to_vec(),
            opamp: Some(hivevm_opamp::proto::OpAmpConnectionSettings {
                destination_endpoint: "wss://new/v1/opamp".to_string(),
                ..Default::default()
            }),
            ..Default::default()
        };
        let handled = agent.handle(&ServerToAgent {
            connection_settings: Some(offer.clone()),
            ..Default::default()
        });
        assert!(handled.send_report);
        assert_eq!(handled.connection_offer, Some(offer.clone()));

        // The next report acknowledges APPLYING with the offer hash.
        let status = agent
            .next_report()
            .connection_settings_status
            .expect("status");
        assert_eq!(status.last_connection_settings_hash, b"offer-1");
        assert_eq!(status.status, ConnectionSettingsStatuses::Applying as i32);

        // The transport verified: APPLIED, and the same offer is not re-entered.
        agent.connection_settings_outcome(b"offer-1", Ok(()));
        let applied = agent
            .next_report()
            .connection_settings_status
            .expect("status");
        assert_eq!(applied.status, ConnectionSettingsStatuses::Applied as i32);
        let handled = agent.handle(&ServerToAgent {
            connection_settings: Some(offer),
            ..Default::default()
        });
        assert_eq!(
            handled.connection_offer, None,
            "an already-applied offer is not verified again"
        );
    }

    /// Verifies: SEC-connection-settings-never-plaintext
    #[test]
    fn a_failed_offer_still_reports_the_hash_so_the_server_stops_reoffering() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut agent = make_agent(dir.path());
        let _ = agent.next_report();

        let offer = ConnectionSettingsOffers {
            hash: b"offer-2".to_vec(),
            opamp: Some(hivevm_opamp::proto::OpAmpConnectionSettings::default()),
            ..Default::default()
        };
        agent.handle(&ServerToAgent {
            connection_settings: Some(offer.clone()),
            ..Default::default()
        });
        let _ = agent.next_report();
        agent.connection_settings_outcome(b"offer-2", Err("could not connect"));

        let failed = agent
            .next_report()
            .connection_settings_status
            .expect("status");
        assert_eq!(failed.status, ConnectionSettingsStatuses::Failed as i32);
        assert_eq!(failed.last_connection_settings_hash, b"offer-2");
        assert_eq!(failed.error_message, "could not connect");

        // A re-offer of the failed hash is retried (the Server may have fixed the credential).
        let handled = agent.handle(&ServerToAgent {
            connection_settings: Some(offer),
            ..Default::default()
        });
        assert!(handled.connection_offer.is_some());
    }

    #[test]
    fn available_components_report_the_hash_and_the_map_only_on_demand() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut agent = make_agent(dir.path());
        let _ = agent.next_report();

        let full = AvailableComponents {
            components: HashMap::from([(
                "receiver/otlp".to_string(),
                hivevm_opamp::proto::ComponentDetails::default(),
            )]),
            hash: b"components-hash".to_vec(),
        };
        agent.set_available_components(full.clone());

        // The next (full) report declares the bit and carries the hash only.
        let report = agent.next_report();
        assert_ne!(
            report.capabilities & AgentCapabilities::ReportsAvailableComponents as u64,
            0
        );
        let carried = report.available_components.expect("the hash announcement");
        assert!(carried.components.is_empty());
        assert_eq!(carried.hash, full.hash);

        // The Server demands the full map: exactly the next report carries it, once.
        let handled = agent.handle(&ServerToAgent {
            flags: ServerToAgentFlags::ReportAvailableComponents as u64,
            ..Default::default()
        });
        assert!(handled.send_report);
        let demanded = agent.next_report().available_components.expect("the map");
        assert!(demanded.components.contains_key("receiver/otlp"));
        assert!(agent.next_report().available_components.is_none());
    }

    /// A process that reports its components as a hash alone gives the Agent nothing to answer a
    /// demand with: the Agent declares nothing and answers no demand, so the exchange with the
    /// Server settles instead of repeating the demand on every answer.
    #[test]
    fn a_hash_without_the_map_is_neither_declared_nor_answered() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut agent = make_agent(dir.path());
        let _ = agent.next_report();

        agent.set_available_components(AvailableComponents {
            components: HashMap::new(),
            hash: b"components-hash".to_vec(),
        });
        agent.force_full();
        let report = agent.next_report();
        assert_eq!(
            report.capabilities & AgentCapabilities::ReportsAvailableComponents as u64,
            0
        );
        assert!(report.available_components.is_none());

        let handled = agent.handle(&ServerToAgent {
            flags: ServerToAgentFlags::ReportAvailableComponents as u64,
            ..Default::default()
        });
        assert!(!handled.send_report);
        assert!(agent.next_report().available_components.is_none());
    }

    #[test]
    fn first_report_is_full_then_compressed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut agent = make_agent(dir.path());

        let first = agent.next_report();
        assert!(first.agent_description.is_some());
        assert!(first.health.is_some());
        assert_eq!(first.sequence_num, 1);

        let second = agent.next_report();
        assert!(second.agent_description.is_none());
        assert!(second.health.is_none());
        assert_eq!(second.sequence_num, 2);
    }

    /// The self-Agent's offer is acknowledged `APPLYING` and left pending for the Engine's
    /// Supervisor-set apply (CLT-supervisor-set-and-log-level); the verdict closes the lifecycle,
    /// and only then does the configuration echo as effective.
    /// Verifies: SEC-connection-settings-never-plaintext
    #[test]
    fn an_offer_is_applied_and_acknowledged() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut agent = make_agent(dir.path());
        let _ = agent.next_report();

        let handled = agent.handle(&ServerToAgent {
            remote_config: Some(remote_config(b"x: 1\n", b"hash-1")),
            ..Default::default()
        });
        assert!(handled.send_report);

        let ack = agent.next_report();
        let status = ack.remote_config_status.expect("status");
        assert_eq!(status.status, RemoteConfigStatuses::Applying as i32);
        assert_eq!(status.last_remote_config_hash, b"hash-1");
        assert!(agent.take_pending_apply().is_some());

        agent.config_applied(b"hash-1".to_vec(), Ok(()));
        let done = agent.next_report();
        let status = done.remote_config_status.expect("status");
        assert_eq!(status.status, RemoteConfigStatuses::Applied as i32);
        assert_eq!(status.last_remote_config_hash, b"hash-1");
        assert!(done.effective_config.is_some());
    }

    /// A restart reports `APPLIED` only for a configuration whose apply actually finished
    /// (CLT-supervisor-set-and-log-level): the offer is persisted on the verdict, never on receipt,
    /// so a Client restarted mid-apply reports nothing and the Server offers again.
    #[test]
    fn the_applied_config_survives_a_restart() {
        let dir = tempfile::tempdir().expect("tempdir");
        {
            let mut agent = make_agent(dir.path());
            let _ = agent.next_report();
            agent.handle(&ServerToAgent {
                remote_config: Some(remote_config(b"x: 1\n", b"hash-1")),
                ..Default::default()
            });
        }
        // Interrupted mid-apply: nothing was persisted, the restarted Agent reports no status.
        {
            let mut interrupted = make_agent(dir.path());
            assert!(interrupted.next_report().remote_config_status.is_none());
            interrupted.handle(&ServerToAgent {
                remote_config: Some(remote_config(b"x: 1\n", b"hash-1")),
                ..Default::default()
            });
            interrupted.config_applied(b"hash-1".to_vec(), Ok(()));
        }
        let mut restarted = make_agent(dir.path());
        let report = restarted.next_report();
        let status = report.remote_config_status.expect("status");
        assert_eq!(status.last_remote_config_hash, b"hash-1");
        assert_eq!(status.status, RemoteConfigStatuses::Applied as i32);
    }

    /// Offers `hash` to `agent` and says whether the offer was handed over for an apply.
    fn config_offered(agent: &mut AgentState, hash: &[u8]) -> bool {
        let handled = agent.handle(&ServerToAgent {
            remote_config: Some(remote_config(b"x: 1\n", hash)),
            ..Default::default()
        });
        assert!(handled.send_report, "an offer is answered at once");
        agent.take_pending_apply().is_some()
    }

    /// The remote configuration status `agent`'s next report carries.
    fn config_status_reported(agent: &mut AgentState) -> (RemoteConfigStatuses, Vec<u8>) {
        let status = agent
            .next_report()
            .remote_config_status
            .expect("a remote configuration status");
        (
            RemoteConfigStatuses::try_from(status.status).expect("a known status"),
            status.last_remote_config_hash,
        )
    }

    /// A Server answers a heartbeat that crossed its push with the offer again: the repeat of the
    /// hash a Supervisor's Agent is applying hands nothing to the process adapter, so the Managed
    /// Process is started once, and the next report carries `APPLYING` again.
    /// Verifies: CLT-supervisor-set-and-log-level
    #[test]
    fn a_repeated_offer_of_the_hash_applying_is_reported_not_applied() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut agent = supervised_agent(dir.path());
        let _ = agent.next_report();
        assert!(config_offered(&mut agent, b"hash-1"));
        assert_eq!(
            config_status_reported(&mut agent),
            (RemoteConfigStatuses::Applying, b"hash-1".to_vec())
        );

        assert!(
            !config_offered(&mut agent, b"hash-1"),
            "the repeat is not handed to the process adapter"
        );
        assert_eq!(
            config_status_reported(&mut agent),
            (RemoteConfigStatuses::Applying, b"hash-1".to_vec()),
            "the status it holds is reported again"
        );
    }

    /// Once applied and reported, a repeat of the hash restarts nothing and reports `APPLIED`
    /// again.
    /// Verifies: CLT-supervisor-set-and-log-level
    #[test]
    fn a_repeated_offer_of_the_hash_applied_restarts_nothing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut agent = supervised_agent(dir.path());
        let _ = agent.next_report();
        assert!(config_offered(&mut agent, b"hash-1"));
        agent.config_applied(b"hash-1".to_vec(), Ok(()));
        assert_eq!(
            config_status_reported(&mut agent),
            (RemoteConfigStatuses::Applied, b"hash-1".to_vec())
        );

        assert!(
            !config_offered(&mut agent, b"hash-1"),
            "nothing is restarted"
        );
        assert_eq!(
            config_status_reported(&mut agent),
            (RemoteConfigStatuses::Applied, b"hash-1".to_vec()),
            "APPLIED is reported again"
        );
    }

    /// The Client's own Agent takes a repeat of its Supervisor set the same way: applying or
    /// applied, the set is handed to the Supervisor-set apply once.
    /// Verifies: CLT-supervisor-set-and-log-level
    #[test]
    fn the_client_agent_applies_a_repeated_offer_of_its_set_once() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut agent = make_agent(dir.path());
        let _ = agent.next_report();
        assert!(config_offered(&mut agent, b"set-1"));
        assert!(
            !config_offered(&mut agent, b"set-1"),
            "not again while applying"
        );
        assert_eq!(
            config_status_reported(&mut agent),
            (RemoteConfigStatuses::Applying, b"set-1".to_vec())
        );

        agent.config_applied(b"set-1".to_vec(), Ok(()));
        let _ = agent.next_report();
        assert!(
            !config_offered(&mut agent, b"set-1"),
            "not again once applied"
        );
        assert_eq!(
            config_status_reported(&mut agent),
            (RemoteConfigStatuses::Applied, b"set-1".to_vec())
        );
    }

    /// An offer of another hash while one is applying is taken as before: handed over behind the
    /// first, which the process adapter's queue applies in order.
    /// Verifies: CLT-supervisor-set-and-log-level
    #[test]
    fn an_offer_of_another_hash_is_applied_after_the_one_applying() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut agent = supervised_agent(dir.path());
        let _ = agent.next_report();
        assert!(config_offered(&mut agent, b"hash-1"));
        let _ = agent.next_report();

        let handled = agent.handle(&ServerToAgent {
            remote_config: Some(remote_config(b"x: 2\n", b"hash-2")),
            ..Default::default()
        });
        assert!(handled.send_report);
        let pending = agent
            .take_pending_apply()
            .expect("the second hash is handed over");
        assert_eq!(pending.config_hash, b"hash-2");
        assert_eq!(
            config_status_reported(&mut agent),
            (RemoteConfigStatuses::Applying, b"hash-2".to_vec())
        );
    }

    /// The verdict on a hash handed over before the one applying leaves the status as it is: the
    /// Agent still reports `APPLYING` the newer hash, so the Server's offer of it again is a
    /// repeat and is not handed over a second time. The newer hash's own verdict closes it. A
    /// Supervisor's Agent meets this sequence; the Client's own Agent cannot, since its apply holds
    /// the Engine until the verdict, and runs it to keep the newer offer it stores then.
    /// Verifies: CLT-plugins-act-through-the-core
    #[test]
    fn a_verdict_on_an_older_hash_leaves_the_status_of_the_one_applying() {
        let supervised_dir = tempfile::tempdir().expect("tempdir");
        let own_dir = tempfile::tempdir().expect("tempdir");
        for mut agent in [
            supervised_agent(supervised_dir.path()),
            make_agent(own_dir.path()),
        ] {
            let _ = agent.next_report();
            assert!(config_offered(&mut agent, b"hash-1"));
            assert!(config_offered(&mut agent, b"hash-2"));
            let _ = agent.next_report();

            agent.config_applied(b"hash-1".to_vec(), Ok(()));
            assert_eq!(
                agent.next_report().remote_config_status,
                None,
                "the older hash's verdict does not replace the status of the one applying"
            );
            assert!(
                !config_offered(&mut agent, b"hash-2"),
                "the offer of the hash applying again is a repeat"
            );
            assert_eq!(
                config_status_reported(&mut agent),
                (RemoteConfigStatuses::Applying, b"hash-2".to_vec())
            );

            agent.config_applied(b"hash-2".to_vec(), Ok(()));
            assert_eq!(
                config_status_reported(&mut agent),
                (RemoteConfigStatuses::Applied, b"hash-2".to_vec())
            );
        }
        let restarted = make_agent(own_dir.path()).next_report();
        assert_eq!(
            restarted
                .remote_config_status
                .expect("a status")
                .last_remote_config_hash,
            b"hash-2",
            "the Client's own Agent stored the hash its verdict applied"
        );
    }

    /// A hash whose apply failed is applied again when offered again, so a host repaired after
    /// the failure takes it once more; for a Supervisor's Agent and for the Client's own.
    /// Verifies: CLT-supervisor-set-and-log-level
    #[test]
    fn a_repeated_offer_of_a_hash_that_failed_is_applied_again() {
        let supervised_dir = tempfile::tempdir().expect("tempdir");
        let own_dir = tempfile::tempdir().expect("tempdir");
        for mut agent in [
            supervised_agent(supervised_dir.path()),
            make_agent(own_dir.path()),
        ] {
            let _ = agent.next_report();
            assert!(config_offered(&mut agent, b"hash-1"));
            agent.config_applied(b"hash-1".to_vec(), Err("it did not start".to_string()));
            assert_eq!(
                config_status_reported(&mut agent),
                (RemoteConfigStatuses::Failed, b"hash-1".to_vec())
            );

            assert!(
                config_offered(&mut agent, b"hash-1"),
                "the failed hash is applied again"
            );
            assert_eq!(
                config_status_reported(&mut agent),
                (RemoteConfigStatuses::Applying, b"hash-1".to_vec())
            );
        }
    }

    #[test]
    fn report_full_state_forces_a_full_report() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut agent = make_agent(dir.path());
        let _ = agent.next_report();
        let _ = agent.next_report();

        let handled = agent.handle(&ServerToAgent {
            flags: ServerToAgentFlags::ReportFullState as u64,
            ..Default::default()
        });
        assert!(handled.send_report);
        assert!(agent.next_report().agent_description.is_some());
    }

    #[test]
    fn a_server_assigned_identity_is_adopted_and_persisted() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut agent = make_agent(dir.path());
        let new_uid = InstanceUid::default();
        agent.handle(&ServerToAgent {
            agent_identification: Some(hivevm_opamp::proto::AgentIdentification {
                new_instance_uid: new_uid.as_bytes().to_vec(),
            }),
            ..Default::default()
        });
        assert_eq!(agent.uid(), new_uid);
        assert_eq!(make_agent(dir.path()).uid(), new_uid);
    }

    #[test]
    fn unavailable_yields_a_retry_hint() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut agent = make_agent(dir.path());
        let handled = agent.handle(&ServerToAgent {
            error_response: Some(hivevm_opamp::proto::ServerErrorResponse {
                r#type: ServerErrorResponseType::Unavailable as i32,
                details: Some(
                    hivevm_opamp::proto::server_error_response::Details::RetryInfo(
                        hivevm_opamp::proto::RetryInfo {
                            retry_after_nanoseconds: 5_000_000_000,
                        },
                    ),
                ),
                ..Default::default()
            }),
            ..Default::default()
        });
        assert_eq!(handled.retry_after, Some(Duration::from_secs(5)));
        assert!(!handled.send_report);
    }

    /// Verifies: SEC-connection-settings-never-plaintext
    #[test]
    fn effective_config_respects_the_servers_capability_set() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut agent = make_agent(dir.path());
        // A server that only accepts status: stop sending effective config.
        agent.handle(&ServerToAgent {
            capabilities: ServerCapabilities::AcceptsStatus as u64,
            ..Default::default()
        });
        agent.force_full();
        assert!(agent.next_report().effective_config.is_none());
    }

    fn listed_supervisor(dir: &std::path::Path) -> AgentState {
        let storage = Storage::new(dir.to_path_buf()).expect("storage");
        AgentState::supervised_without_remote_config(
            "otelcol".to_string(),
            "otelcol".to_string(),
            storage,
            crate::platform::host::SystemHost,
        )
        .expect("agent")
    }

    /// A listed Supervisor's Agent is built without either remote-configuration bit, and keeps
    /// every other capability a Supervisor declares (CLT-supervisor-set-and-log-level §30).
    /// Verifies: CLT-supervisor-set-and-log-level
    #[test]
    fn a_supervisor_with_remote_config_disabled_declares_neither_remote_config_capability() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut agent = listed_supervisor(dir.path());
        agent.accept_packages();
        let declared = agent.next_report().capabilities;
        for absent in [
            AgentCapabilities::AcceptsRemoteConfig,
            AgentCapabilities::ReportsRemoteConfig,
        ] {
            assert_eq!(declared & absent as u64, 0, "{absent:?} is declared");
        }
        for present in [
            AgentCapabilities::ReportsEffectiveConfig,
            AgentCapabilities::AcceptsRestartCommand,
            AgentCapabilities::AcceptsPackages,
            AgentCapabilities::ReportsPackageStatuses,
        ] {
            assert_ne!(declared & present as u64, 0, "{present:?} is missing");
        }
    }

    /// An offer that arrives anyway is ignored: nothing stored, no entry file, nothing pending for
    /// the process adapter, and no status reported (CLT-supervisor-set-and-log-level §31).
    /// Verifies: CLT-supervisor-set-and-log-level
    #[test]
    fn a_remote_config_offered_anyway_is_neither_stored_nor_applied_nor_reported() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut agent = listed_supervisor(dir.path());
        agent.next_report();
        let handled = agent.handle(&ServerToAgent {
            remote_config: Some(remote_config(b"receivers: {}\n", b"hash-1")),
            ..Default::default()
        });
        assert!(
            !handled.send_report,
            "nothing changed that the Server must hear"
        );
        assert!(agent.take_pending_apply().is_none());
        assert!(!dir.path().join("remote-config.pb").exists());
        assert!(
            !dir.path().join("config").exists()
                || std::fs::read_dir(dir.path().join("config"))
                    .expect("read config/")
                    .next()
                    .is_none(),
            "an entry file was written"
        );
        assert!(agent.next_report().remote_config_status.is_none());
        agent.force_full();
        assert!(agent.next_report().remote_config_status.is_none());
    }

    /// The warning about an ignored offer is said once per hash seen since start
    /// (CLT-supervisor-set-and-log-level §10), so a Server resending the same offer does not flood
    /// the log.
    /// Verifies: CLT-supervisor-set-and-log-level
    #[test]
    fn an_ignored_remote_config_is_logged_once_per_hash() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut agent = listed_supervisor(dir.path());
        let ((), log) = crate::test_support::capture_logs(|| {
            for hash in [b"aaaa", b"aaaa", b"bbbb", b"aaaa", b"bbbb"] {
                agent.handle(&ServerToAgent {
                    remote_config: Some(remote_config(b"x: 1\n", hash)),
                    ..Default::default()
                });
            }
        });
        let ignored: Vec<&str> = log
            .lines()
            .filter(|line| line.contains("ignoring a remote configuration"))
            .collect();
        assert_eq!(ignored.len(), 2, "{log}");
        assert!(ignored[0].contains(&hex::encode(b"aaaa")), "{log}");
        assert!(ignored[1].contains(&hex::encode(b"bbbb")), "{log}");
        assert!(ignored.iter().all(|line| line.contains("otelcol")), "{log}");
    }

    /// What an ignored offer leaves behind is bounded whatever the Server sends: at most
    /// `IGNORED_CONFIGS_CAP` remembered digests however many distinct hashes arrive, and a long
    /// hash cut short in the log (CLT-supervisor-set-and-log-level §31).
    /// Verifies: CLT-supervisor-set-and-log-level
    #[test]
    fn what_ignored_remote_configs_leave_behind_is_bounded() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut agent = listed_supervisor(dir.path());
        for n in 0..=super::IGNORED_CONFIGS_CAP * 2 {
            let hash = vec![b'h'; 4096]
                .into_iter()
                .chain(n.to_be_bytes())
                .collect::<Vec<u8>>();
            agent.handle(&ServerToAgent {
                remote_config: Some(remote_config(b"x: 1\n", &hash)),
                ..Default::default()
            });
            let remembered = agent.ignored_configs.as_ref().expect("listed").len();
            assert!(
                remembered <= super::IGNORED_CONFIGS_CAP,
                "{remembered} after {n}"
            );
        }
        let logged = super::logged_hash(&[0xab; 4096]);
        assert_eq!(logged, format!("{}…", "ab".repeat(32)));
        assert_eq!(super::logged_hash(b"aaaa"), hex::encode(b"aaaa"));
    }

    fn own_agent_of_a_host_that_keeps_its_set(dir: &std::path::Path) -> AgentState {
        let storage = Storage::new(dir.to_path_buf()).expect("storage");
        AgentState::new_without_remote_config(
            "edge-1".to_string(),
            storage,
            crate::platform::host::SystemHost,
        )
        .expect("agent")
    }

    /// The Client's own Agent on a host that keeps its set is built without either
    /// remote-configuration bit and keeps everything else it declares, self-update included
    /// (CLT-supervisor-set-and-log-level §22).
    /// Verifies: CLT-supervisor-set-and-log-level
    #[test]
    fn the_own_agent_of_a_host_that_keeps_its_set_declares_neither_remote_config_capability() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut agent = own_agent_of_a_host_that_keeps_its_set(dir.path());
        agent.accept_packages_named(CLIENT_AGENT_TYPE.to_string());
        let declared = agent.next_report().capabilities;
        assert_eq!(
            declared,
            (AGENT_CAPABILITIES
                | AgentCapabilities::AcceptsPackages as u64
                | AgentCapabilities::ReportsPackageStatuses as u64)
                & !(AgentCapabilities::AcceptsRemoteConfig as u64
                    | AgentCapabilities::ReportsRemoteConfig as u64),
            "only the two remote-configuration bits are withdrawn"
        );
        assert_ne!(
            declared & AgentCapabilities::ReportsEffectiveConfig as u64,
            0
        );
        assert_eq!(
            declared & AgentCapabilities::AcceptsRestartCommand as u64,
            0,
            "the Client's own Agent has no process to restart"
        );
    }

    /// A set offered anyway is not stored, not handed to the Supervisor-set apply, and not
    /// answered (CLT-supervisor-set-and-log-level §23).
    /// Verifies: CLT-supervisor-set-and-log-level
    #[test]
    fn a_set_offered_anyway_to_a_host_that_keeps_it_is_neither_stored_nor_applied_nor_reported() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut agent = own_agent_of_a_host_that_keeps_its_set(dir.path());
        agent.next_report();
        let handled = agent.handle(&ServerToAgent {
            remote_config: Some(remote_config(
                b"[[supervisor]]\ntype = \"command\"\nname = \"x\"\ncommand = \"x\"\n",
                b"set-1",
            )),
            ..Default::default()
        });
        assert!(
            !handled.send_report,
            "nothing changed that the Server must hear"
        );
        assert!(
            agent.take_pending_apply().is_none(),
            "the set would be applied"
        );
        assert!(!dir.path().join("remote-config.pb").exists());
        assert!(
            !dir.path().join("config").exists(),
            "an entry copy was written"
        );
        assert!(agent.next_report().remote_config_status.is_none());
        agent.force_full();
        assert!(agent.next_report().remote_config_status.is_none());
    }

    /// The warning about an ignored set is said once per hash and names the key that keeps the
    /// set on the host (CLT-supervisor-set-and-log-level §23).
    /// Verifies: CLT-supervisor-set-and-log-level
    #[test]
    fn a_set_ignored_by_a_host_that_keeps_it_is_logged_once_per_hash() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut agent = own_agent_of_a_host_that_keeps_its_set(dir.path());
        let ((), log) = crate::test_support::capture_logs(|| {
            for hash in [b"aaaa", b"aaaa", b"bbbb", b"bbbb", b"aaaa"] {
                agent.handle(&ServerToAgent {
                    remote_config: Some(remote_config(b"[[supervisor]]\n", hash)),
                    ..Default::default()
                });
            }
        });
        let ignored: Vec<&str> = log
            .lines()
            .filter(|line| line.contains("ignoring a supervisor set"))
            .collect();
        assert_eq!(ignored.len(), 2, "{log}");
        assert!(ignored[0].contains(&hex::encode(b"aaaa")), "{log}");
        assert!(ignored[1].contains(&hex::encode(b"bbbb")), "{log}");
        assert!(
            ignored
                .iter()
                .all(|line| line.contains("server_manages_set = false")),
            "{log}"
        );

        // Bounded however many distinct hashes arrive: full, the next new one starts over.
        let mut agent = own_agent_of_a_host_that_keeps_its_set(dir.path());
        let offer = |agent: &mut AgentState, n: usize| {
            agent.handle(&ServerToAgent {
                remote_config: Some(remote_config(b"[[supervisor]]\n", &n.to_be_bytes())),
                ..Default::default()
            });
            agent.ignored_configs.as_ref().expect("kept").len()
        };
        for n in 0..super::IGNORED_CONFIGS_CAP {
            assert_eq!(offer(&mut agent, n), n + 1);
        }
        assert_eq!(
            offer(&mut agent, 0),
            super::IGNORED_CONFIGS_CAP,
            "a seen hash adds nothing"
        );
        assert_eq!(
            offer(&mut agent, super::IGNORED_CONFIGS_CAP),
            1,
            "the hash past the bound starts over"
        );
    }

    use hivevm_opamp::proto::PackageStatusEnum;

    /// Floors held in memory, set by the test: a floor per type, or a reason they cannot be read.
    pub(crate) struct SetFloors(pub(crate) std::sync::Mutex<Result<Option<String>, String>>);

    impl PackageFloors for SetFloors {
        fn floor(&self, _agent_type: &str) -> Result<Option<String>, String> {
            self.0.lock().expect("floors lock").clone()
        }
    }

    /// A Supervisor of type `otelcol` over `dir`, running `installed` when one is named, held to a
    /// floor of `floor`.
    fn supervisor_with_floor(
        dir: &std::path::Path,
        installed: Option<&str>,
        floor: Result<Option<String>, String>,
    ) -> (AgentState, std::sync::Arc<SetFloors>) {
        let storage = Storage::new(dir.to_path_buf()).expect("storage");
        if let Some(version) = installed {
            storage
                .store_package(&InstalledPackage {
                    name: "otelcol".to_string(),
                    version: version.to_string(),
                    hash_hex: hex::encode(version),
                })
                .expect("store");
        }
        let floors = std::sync::Arc::new(SetFloors(std::sync::Mutex::new(floor)));
        let mut agent = AgentState::supervised(
            "otelcol".to_string(),
            "otelcol".to_string(),
            storage,
            crate::platform::host::SystemHost,
        )
        .expect("agent");
        agent.set_floors(floors.clone());
        agent.accept_packages();
        let _ = agent.next_report();
        (agent, floors)
    }

    /// A Supervisor refuses an offer below its type's floor before anything is downloaded, and
    /// reports the package `InstallFailed` with a reason naming the version and the floor; an
    /// offer at the floor is taken.
    /// Verifies: PKG-versions-high-water-mark-floor
    #[test]
    fn a_supervisor_refuses_an_offer_below_its_floor_and_reports_install_failed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (mut agent, _) = supervisor_with_floor(dir.path(), None, Ok(Some("2.0.0".to_string())));
        for version in ["1.9.4", "2.0.0-rc.1"] {
            let handled = agent.handle(&ServerToAgent {
                packages_available: Some(package_offer("otelcol", version, version.as_bytes())),
                ..Default::default()
            });
            assert!(
                handled.package_download.is_none(),
                "{version}: nothing is fetched"
            );
            let statuses = agent.next_report().package_statuses.expect("statuses");
            let status = &statuses.packages["otelcol"];
            assert_eq!(
                status.status,
                PackageStatusEnum::InstallFailed as i32,
                "{version}"
            );
            assert_eq!(status.server_offered_version, version);
            assert!(
                status.error_message.contains(version) && status.error_message.contains("2.0.0"),
                "{version}: {}",
                status.error_message
            );
            assert_eq!(
                statuses.server_provided_all_packages_hash, b"agg-1",
                "the offer is answered, not left to loop"
            );
        }
        let handled = agent.handle(&ServerToAgent {
            packages_available: Some(package_offer("otelcol", "2.0.0", b"at")),
            ..Default::default()
        });
        assert!(
            handled.package_download.is_some(),
            "the floor itself is taken"
        );
    }

    /// An offer of the package a Supervisor below its floor already runs is answered as installed,
    /// not refused: it is no install, and what runs stays. Other bytes under the same version are
    /// an install, and refused below the floor.
    /// Verifies: PKG-versions-high-water-mark-floor
    #[test]
    fn an_offer_of_what_runs_below_the_floor_is_answered_as_installed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (mut agent, _) =
            supervisor_with_floor(dir.path(), Some("1.0.0"), Ok(Some("2.0.0".to_string())));
        let handled = agent.handle(&ServerToAgent {
            packages_available: Some(package_offer("otelcol", "1.0.0", b"1.0.0")),
            ..Default::default()
        });
        assert!(handled.package_download.is_none(), "nothing is fetched");
        let statuses = agent.next_report().package_statuses.expect("statuses");
        assert_eq!(
            statuses.server_provided_all_packages_hash, b"agg-1",
            "the offer is answered"
        );
        let status = &statuses.packages["otelcol"];
        assert_eq!(
            status.status,
            PackageStatusEnum::Installed as i32,
            "{}",
            status.error_message
        );
        assert_eq!(status.agent_has_version, "1.0.0");

        let handled = agent.handle(&ServerToAgent {
            packages_available: Some(package_offer("otelcol", "1.0.0", b"other bytes")),
            ..Default::default()
        });
        assert!(handled.package_download.is_none(), "nothing is fetched");
        let statuses = agent.next_report().package_statuses.expect("statuses");
        assert_eq!(
            statuses.packages["otelcol"].status,
            PackageStatusEnum::InstallFailed as i32,
            "other bytes below the floor are refused"
        );
    }

    /// Floors that cannot be read refuse every Supervisor offer, with a reason naming the file.
    /// Verifies: PKG-versions-high-water-mark-floor
    #[test]
    fn unreadable_floors_refuse_every_supervisor_offer() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join(crate::packages::floors::FILE), "{").expect("write");
        let floors =
            std::sync::Arc::new(crate::packages::floors::FloorFile::open(dir.path(), None));
        let mut agent = AgentState::supervised(
            "otelcol".to_string(),
            "otelcol".to_string(),
            Storage::new(dir.path().join("otelcol")).expect("storage"),
            crate::platform::host::SystemHost,
        )
        .expect("agent");
        agent.set_floors(floors);
        agent.accept_packages();
        let handled = agent.handle(&ServerToAgent {
            packages_available: Some(package_offer("otelcol", "99.0.0", b"any")),
            ..Default::default()
        });
        assert!(handled.package_download.is_none());
        let statuses = agent.next_report().package_statuses.expect("statuses");
        let status = &statuses.packages["otelcol"];
        assert_eq!(status.status, PackageStatusEnum::InstallFailed as i32);
        assert!(
            status.error_message.contains(crate::packages::floors::FILE),
            "{}",
            status.error_message
        );
    }

    /// A Managed Process whose installed version lies below its type's floor keeps running —
    /// nothing is commanded of it — and its health says so, naming both versions, once the floor
    /// is raised; at the floor, the health says nothing of it.
    /// Verifies: PKG-versions-high-water-mark-floor
    #[test]
    fn a_managed_process_below_its_floor_keeps_running_and_its_health_says_so() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (mut agent, floors) = supervisor_with_floor(dir.path(), Some("1.0.0"), Ok(None));
        agent.set_process_health(ComponentHealth {
            healthy: true,
            status: "running".to_string(),
            ..Default::default()
        });
        let health = agent.next_report().health.expect("health");
        assert!(health.last_error.is_empty(), "{}", health.last_error);

        *floors.0.lock().expect("lock") = Ok(Some("2.0.0".to_string()));
        let health = agent
            .next_report()
            .health
            .expect("the raised floor is reported");
        assert!(health.healthy, "it keeps running");
        assert!(
            health.last_error.contains("1.0.0") && health.last_error.contains("2.0.0"),
            "{}",
            health.last_error
        );
        assert!(!agent.take_pending_restart(), "nothing is commanded of it");

        *floors.0.lock().expect("lock") = Ok(Some("1.0.0".to_string()));
        let health = agent.next_report().health.expect("health");
        assert!(health.last_error.is_empty(), "{}", health.last_error);
    }

    /// An offer at or above the floor is taken by a Supervisor that runs below it; when the new
    /// program does not stay up, the rollback puts the predecessor below the floor back all the
    /// same, and the health then says it runs below the floor.
    /// Verifies: PKG-versions-high-water-mark-floor
    #[test]
    fn a_rollback_to_a_predecessor_below_the_floor_still_happens() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (mut agent, _) =
            supervisor_with_floor(dir.path(), Some("1.0.0"), Ok(Some("2.0.0".to_string())));
        let handled = agent.handle(&ServerToAgent {
            packages_available: Some(package_offer("otelcol", "2.1.0", b"v210")),
            ..Default::default()
        });
        assert!(handled.package_download.is_some(), "above the floor: taken");
        agent.package_applied(b"v210".to_vec(), Err("would not stay up".to_string()));
        let report = agent.next_report();
        let status = &report.package_statuses.expect("statuses").packages["otelcol"];
        assert_eq!(status.agent_has_version, "1.0.0", "the predecessor runs");
        assert_eq!(status.status, PackageStatusEnum::InstallFailed as i32);
        // Reported since the first report, and still what the health says.
        let health = agent.local.health();
        assert!(
            health.last_error.contains("1.0.0") && health.last_error.contains("2.0.0"),
            "{}",
            health.last_error
        );
    }

    /// The package echo a Supervisor over `dir` recorded, as a restarted Client reads it.
    fn recorded_echo(dir: &std::path::Path) -> Option<crate::supervisor::ports::PackageEcho> {
        Storage::new(dir.to_path_buf())
            .expect("storage")
            .load_package_echo()
    }

    /// A Supervisor of type `otelcol` started over `dir` again, before its first report.
    fn restarted_supervisor(dir: &std::path::Path) -> AgentState {
        let mut agent = AgentState::supervised(
            "otelcol".to_string(),
            "otelcol".to_string(),
            Storage::new(dir.to_path_buf()).expect("storage"),
            crate::platform::host::SystemHost,
        )
        .expect("agent");
        agent.accept_packages();
        agent
    }

    /// `package_offer` under the aggregate `aggregate`.
    fn offer_under(
        version: &str,
        hash: &[u8],
        aggregate: &[u8],
    ) -> hivevm_opamp::proto::PackagesAvailable {
        hivevm_opamp::proto::PackagesAvailable {
            all_packages_hash: aggregate.to_vec(),
            ..package_offer("otelcol", version, hash)
        }
    }

    /// A Supervisor running `0.110.0`, offered `0.111.0` under `agg-1`, whose install failed.
    fn supervisor_with_a_failed_install(dir: &std::path::Path) -> AgentState {
        let (mut agent, _) = supervisor_with_floor(dir, Some("0.110.0"), Ok(None));
        let handled = agent.handle(&ServerToAgent {
            packages_available: Some(package_offer("otelcol", "0.111.0", b"v111")),
            ..Default::default()
        });
        assert!(handled.package_download.is_some(), "0.111.0 is taken");
        let _ = agent.next_report();
        agent.package_applied(b"v111".to_vec(), Err("would not stay up".to_string()));
        agent
    }

    /// A failed install writes `package-echo.json` with the aggregate and the reported status
    /// before the report that names the failure is built.
    /// Verifies: CLT-supervisor-set-and-log-level
    #[test]
    fn a_failed_package_writes_its_record_before_it_reports() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut agent = supervisor_with_a_failed_install(dir.path());

        let echo = recorded_echo(dir.path()).expect("recorded before the report");
        assert_eq!(echo.all_packages_hash_hex, hex::encode(b"agg-1"));
        assert_eq!(echo.name, "otelcol");
        assert_eq!(echo.offered_version, "0.111.0");
        assert_eq!(echo.offered_hash_hex, hex::encode(b"v111"));
        assert_eq!(echo.error, "would not stay up");

        let statuses = agent.next_report().package_statuses.expect("statuses");
        assert_eq!(statuses.server_provided_all_packages_hash, b"agg-1");
        assert_eq!(
            statuses.packages["otelcol"].status,
            PackageStatusEnum::InstallFailed as i32
        );
    }

    /// An offer refused at offer time, by the order of versions or by the floor, writes the
    /// record too, naming the offered version and the reason.
    /// Verifies: CLT-supervisor-set-and-log-level
    #[test]
    fn a_refused_offer_writes_its_record() {
        for (floor, version, reason) in [
            (None, "0.109.0", "older"),
            (Some("0.200.0".to_string()), "0.111.0", "floor"),
        ] {
            let dir = tempfile::tempdir().expect("tempdir");
            let (mut agent, _) = supervisor_with_floor(dir.path(), Some("0.110.0"), Ok(floor));
            let handled = agent.handle(&ServerToAgent {
                packages_available: Some(package_offer("otelcol", version, b"refused")),
                ..Default::default()
            });
            assert!(handled.refused_offer, "{reason}");

            let echo = recorded_echo(dir.path()).expect("recorded before the report");
            assert_eq!(
                echo.all_packages_hash_hex,
                hex::encode(b"agg-1"),
                "{reason}"
            );
            assert_eq!(echo.name, "otelcol", "{reason}");
            assert_eq!(echo.offered_version, version, "{reason}");
            assert_eq!(echo.offered_hash_hex, hex::encode(b"refused"), "{reason}");
            assert!(echo.error.contains(reason), "{reason}: {}", echo.error);
        }
    }

    /// A restarted Client echoes the recorded aggregate from the Supervisor's first report, and
    /// names the package `InstallFailed` with the recorded error beside the version it runs. So
    /// the Server does not offer the failed set again.
    /// Verifies: CLT-supervisor-set-and-log-level
    #[test]
    fn a_start_with_a_recorded_failure_echoes_it_and_reports_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        drop(supervisor_with_a_failed_install(dir.path()));

        let mut restarted = restarted_supervisor(dir.path());
        let statuses = restarted
            .next_report()
            .package_statuses
            .expect("the first report carries the statuses");
        assert_eq!(statuses.server_provided_all_packages_hash, b"agg-1");
        let status = &statuses.packages["otelcol"];
        assert_eq!(status.status, PackageStatusEnum::InstallFailed as i32);
        assert_eq!(status.error_message, "would not stay up");
        assert_eq!(status.agent_has_version, "0.110.0", "what it still runs");
        assert_eq!(status.server_offered_version, "0.111.0");
        assert_eq!(status.server_offered_hash, b"v111");
    }

    /// An offer of another aggregate removes the record; a repeat of the recorded one does not.
    /// Verifies: CLT-supervisor-set-and-log-level
    #[test]
    fn an_offer_of_another_aggregate_removes_the_recorded_failure() {
        let dir = tempfile::tempdir().expect("tempdir");
        drop(supervisor_with_a_failed_install(dir.path()));
        let mut restarted = restarted_supervisor(dir.path());
        let _ = restarted.next_report();

        restarted.handle(&ServerToAgent {
            packages_available: Some(offer_under("0.111.0", b"v111", b"agg-1")),
            ..Default::default()
        });
        assert!(
            recorded_echo(dir.path()).is_some(),
            "a repeat of the recorded aggregate keeps it"
        );

        restarted.handle(&ServerToAgent {
            packages_available: Some(offer_under("0.112.0", b"v112", b"agg-2")),
            ..Default::default()
        });
        assert!(
            recorded_echo(dir.path()).is_none(),
            "another aggregate ends it"
        );
    }

    /// An installed package removes the record, even one of the recorded aggregate.
    /// Verifies: CLT-supervisor-set-and-log-level
    #[test]
    fn an_installed_package_removes_the_recorded_failure() {
        let dir = tempfile::tempdir().expect("tempdir");
        drop(supervisor_with_a_failed_install(dir.path()));
        let mut restarted = restarted_supervisor(dir.path());
        let _ = restarted.next_report();
        let handled = restarted.handle(&ServerToAgent {
            packages_available: Some(offer_under("0.111.0", b"v111", b"agg-1")),
            ..Default::default()
        });
        assert!(handled.package_download.is_some(), "the offer is taken");
        assert!(recorded_echo(dir.path()).is_some());

        restarted.package_applied(b"v111".to_vec(), Ok("0.111.0".to_string()));
        assert!(recorded_echo(dir.path()).is_none());
        let statuses = restarted.next_report().package_statuses.expect("statuses");
        assert_eq!(
            statuses.packages["otelcol"].status,
            PackageStatusEnum::Installed as i32
        );
    }

    /// The decisions an Agent put on the audit record, one line each, held in memory.
    #[derive(Default)]
    struct RecordedDecisions(std::sync::Mutex<Vec<String>>);

    impl AuditRecord for RecordedDecisions {
        fn package_refused(
            &self,
            agent: Option<&str>,
            check: &str,
            package: &str,
            version: &str,
            reason: &str,
        ) {
            self.0.lock().expect("lock").push(format!(
                "package.refused {} {check} {package} {version}: {reason}",
                agent.unwrap_or("client")
            ));
        }

        fn remote_config_refused(&self, agent: Option<&str>, hash: &[u8], reason: &str) {
            self.0.lock().expect("lock").push(format!(
                "remote_config.refused {} {}: {reason}",
                agent.unwrap_or("client"),
                hex::encode(hash)
            ));
        }
    }

    impl RecordedDecisions {
        fn taken(&self) -> Vec<String> {
            std::mem::take(&mut *self.0.lock().expect("lock"))
        }
    }

    /// A package offer a Supervisor refuses at offer time goes on the audit record, with the
    /// check that refused it, by the order of versions or by the floor. So does one the Client's
    /// own Agent refuses by its name. An offer taken records nothing.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn a_refused_package_offer_is_on_the_audit_record() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (mut agent, _) =
            supervisor_with_floor(dir.path(), Some("0.110.0"), Ok(Some("0.120.0".to_string())));
        let audit = std::sync::Arc::new(RecordedDecisions::default());
        agent.set_audit(audit.clone());
        for (version, check) in [("0.109.0", "downgrade"), ("0.111.0", "floor")] {
            agent.handle(&ServerToAgent {
                packages_available: Some(package_offer("otelcol", version, b"refused")),
                ..Default::default()
            });
            let recorded = audit.taken();
            assert_eq!(recorded.len(), 1, "{recorded:?}");
            assert!(
                recorded[0].starts_with(&format!(
                    "package.refused otelcol {check} otelcol {version}: "
                )),
                "{recorded:?}"
            );
        }
        let handled = agent.handle(&ServerToAgent {
            packages_available: Some(package_offer("otelcol", "0.120.0", b"taken")),
            ..Default::default()
        });
        assert!(handled.package_download.is_some());
        assert_eq!(audit.taken(), Vec::<String>::new(), "a taken offer");

        let own = tempfile::tempdir().expect("tempdir");
        let mut client = make_agent(own.path());
        client.accept_packages_named("supervisor".to_string());
        client.set_audit(audit.clone());
        client.handle(&ServerToAgent {
            packages_available: Some(package_offer("otelcol", "2.0.0", b"other")),
            ..Default::default()
        });
        let recorded = audit.taken();
        assert_eq!(recorded.len(), 1, "{recorded:?}");
        assert!(
            recorded[0].starts_with("package.refused client name otelcol 2.0.0: "),
            "{recorded:?}"
        );
    }

    /// A remote configuration a Supervisor refuses, for an entry name no host can hold, goes on
    /// the audit record by its hash. One it stores records nothing.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn a_refused_remote_configuration_is_on_the_audit_record() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut agent = supervised_agent(dir.path());
        let audit = std::sync::Arc::new(RecordedDecisions::default());
        agent.set_audit(audit.clone());
        let mut refused = remote_config(b"x\n", b"refused");
        if let Some(map) = refused.config.as_mut() {
            let body = map.config_map.remove("").expect("the entry");
            map.config_map.insert("CON".to_string(), body);
        }
        agent.handle(&ServerToAgent {
            remote_config: Some(refused),
            ..Default::default()
        });
        let recorded = audit.taken();
        assert_eq!(recorded.len(), 1, "{recorded:?}");
        assert!(
            recorded[0].starts_with(&format!(
                "remote_config.refused edge-01 {}: ",
                hex::encode(b"refused")
            )) && recorded[0].contains("CON"),
            "{recorded:?}"
        );

        agent.handle(&ServerToAgent {
            remote_config: Some(remote_config(b"x\n", b"stored")),
            ..Default::default()
        });
        assert_eq!(
            audit.taken(),
            Vec::<String>::new(),
            "a stored configuration"
        );
    }

    /// An empty set of packages, sent by the Server to say "uninstall" (an offer whose
    /// aggregate is `aggregate`).
    fn without_packages(aggregate: &[u8]) -> ServerToAgent {
        ServerToAgent {
            packages_available: Some(hivevm_opamp::proto::PackagesAvailable {
                packages: Default::default(),
                all_packages_hash: aggregate.to_vec(),
            }),
            ..Default::default()
        }
    }

    /// A Supervisor of `dir` that installed `0.111.0` under the package hash `r1`.
    fn supervisor_with_a_package(dir: &std::path::Path) -> AgentState {
        let marks: std::sync::Arc<dyn HighWaterMarks> =
            std::sync::Arc::new(crate::platform::storage::HighWaterFile::open(dir));
        let mut agent = supervisor_with_marks(&dir.join("otelcol"), &marks);
        assert!(offered(&mut agent, "0.111.0", b"r1").0);
        agent.package_applied(b"r1".to_vec(), Ok("0.111.0".to_string()));
        let _ = agent.next_report();
        agent
    }

    /// The one package status of `agent`'s next report, and the aggregate it echoes.
    fn package_reported(
        agent: &mut AgentState,
    ) -> (Option<hivevm_opamp::proto::PackageStatus>, Vec<u8>) {
        let statuses = agent.next_report().package_statuses.expect("statuses");
        (
            statuses.packages.into_values().next(),
            statuses.server_provided_all_packages_hash,
        )
    }

    /// A Supervisor offered a set without its package asks its process adapter to delete it, and
    /// reports `Uninstalling` with the version and hash it had and nothing offered; once deleted,
    /// it omits the package, echoes the offered aggregate, and a restart finds nothing installed.
    /// Verifies: PKG-uninstall-explicit-until-put-back
    #[test]
    fn a_set_without_its_package_uninstalls_it_and_omits_it_once_deleted() {
        use hivevm_opamp::proto::PackageStatusEnum;
        let dir = tempfile::tempdir().expect("tempdir");
        let mut agent = supervisor_with_a_package(dir.path());

        let handled = agent.handle(&without_packages(b"agg-2"));
        assert!(handled.package_removal, "the adapter is asked to delete it");
        assert!(handled.send_report);
        let (package, echoed) = package_reported(&mut agent);
        let package = package.expect("the package it deletes");
        assert_eq!(package.status, PackageStatusEnum::Uninstalling as i32);
        assert_eq!(package.agent_has_version, "0.111.0");
        assert_eq!(package.agent_has_hash, b"r1");
        assert!(package.server_offered_version.is_empty());
        assert!(package.server_offered_hash.is_empty());
        assert!(package.error_message.is_empty());
        assert_ne!(echoed, b"agg-2", "echoed once the uninstall ends");
        assert!(
            !agent.handle(&without_packages(b"agg-2")).package_removal,
            "the same offer again begins no second uninstall"
        );

        agent.package_removed(Ok(()));
        let (package, echoed) = package_reported(&mut agent);
        assert_eq!(package, None, "the package is omitted");
        assert_eq!(echoed, b"agg-2");
        let (package, _) = package_reported(&mut restarted_supervisor(&dir.path().join("otelcol")));
        assert_eq!(package, None, "nothing installed after a restart");
    }

    /// A deletion that fails reports `UninstallFailed` with the reason and nothing offered, and
    /// echoes the aggregate. The failure stands across a restart of the Client, and the same
    /// offer begins no second uninstall; another uninstall, or a Package offered, ends it.
    /// Verifies: PKG-uninstall-explicit-until-put-back
    #[test]
    fn a_failed_uninstall_is_reported_across_a_restart_until_a_package_is_offered() {
        use hivevm_opamp::proto::PackageStatusEnum;
        let dir = tempfile::tempdir().expect("tempdir");
        let mut agent = supervisor_with_a_package(dir.path());
        assert!(agent.handle(&without_packages(b"agg-2")).package_removal);
        agent.package_removed(Err("data/x: permission denied".to_string()));
        let failed = |agent: &mut AgentState| {
            let (package, echoed) = package_reported(agent);
            let package = package.expect("the package it still has");
            assert_eq!(package.status, PackageStatusEnum::UninstallFailed as i32);
            assert_eq!(package.error_message, "data/x: permission denied");
            assert_eq!(package.agent_has_version, "0.111.0");
            assert!(package.server_offered_version.is_empty());
            assert!(package.server_offered_hash.is_empty());
            assert_eq!(echoed, b"agg-2");
        };
        failed(&mut agent);

        let mut agent = restarted_supervisor(&dir.path().join("otelcol"));
        failed(&mut agent);
        assert!(
            !agent.handle(&without_packages(b"agg-2")).package_removal,
            "the offer it failed begins no second uninstall"
        );
        assert!(
            agent.handle(&without_packages(b"agg-3")).package_removal,
            "another uninstall begins"
        );
        let (package, _) = package_reported(&mut agent);
        assert_eq!(
            package.expect("deleting").status,
            PackageStatusEnum::Uninstalling as i32
        );
        agent.package_removed(Err("still busy".to_string()));
        let handled = agent.handle(&ServerToAgent {
            packages_available: Some(offer_under("0.112.0", b"r2", b"agg-4")),
            ..Default::default()
        });
        assert!(handled.package_download.is_some(), "a Package is offered");
        let (package, _) = package_reported(&mut agent);
        assert_ne!(
            package.expect("the offered package").status,
            PackageStatusEnum::UninstallFailed as i32
        );
        let mut agent = restarted_supervisor(&dir.path().join("otelcol"));
        let (package, _) = package_reported(&mut agent);
        assert_ne!(
            package.expect("the installed package").status,
            PackageStatusEnum::UninstallFailed as i32,
            "the record of the failure is gone"
        );
    }

    /// An uninstalled Supervisor installs the package again when it is offered, and still
    /// refuses a version below the type's high-water mark (PKG-uninstall-explicit-until-put-back
    /// §14).
    /// Verifies: PKG-uninstall-explicit-until-put-back
    #[test]
    fn an_uninstalled_supervisor_installs_again_above_its_high_water_mark() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut agent = supervisor_with_a_package(dir.path());
        assert!(agent.handle(&without_packages(b"agg-2")).package_removal);
        agent.package_removed(Ok(()));
        let _ = agent.next_report();

        let (downloads, why) = offered(&mut agent, "0.110.0", b"r0");
        assert!(!downloads, "a version below the mark is refused");
        assert!(why.contains("0.110.0"), "{why}");
        let (downloads, why) = offered(&mut agent, "0.111.0", b"r1");
        assert!(downloads, "the package installs again: {why}");
    }

    /// A set without the package offered while its first install is on its way uninstalls it
    /// too: the download installs nothing, an install the process adapter finished first ends
    /// with the uninstall, and only the deletion echoes the aggregate
    /// (PKG-uninstall-explicit-until-put-back §12).
    /// Verifies: PKG-uninstall-explicit-until-put-back
    #[test]
    fn a_removal_offered_during_the_first_install_uninstalls_it() {
        use hivevm_opamp::proto::PackageStatusEnum;
        let dir = tempfile::tempdir().expect("tempdir");
        let marks: std::sync::Arc<dyn HighWaterMarks> =
            std::sync::Arc::new(crate::platform::storage::HighWaterFile::open(dir.path()));
        let mut agent = supervisor_with_marks(&dir.path().join("otelcol"), &marks);
        let handled = agent.handle(&ServerToAgent {
            packages_available: Some(offer_under("0.111.0", b"r1", b"agg-1")),
            ..Default::default()
        });
        assert!(handled.package_download.is_some());
        let _ = agent.next_report();

        assert!(agent.handle(&without_packages(b"agg-2")).package_removal);
        assert!(!agent.awaits_package(), "the download installs nothing");
        let (package, echoed) = package_reported(&mut agent);
        assert_eq!(
            package.expect("uninstalling").status,
            PackageStatusEnum::Uninstalling as i32
        );
        assert_ne!(echoed, b"agg-2", "nothing is echoed before the deletion");

        agent.package_applied(b"r1".to_vec(), Ok("0.111.0".to_string()));
        agent.package_removed(Ok(()));
        let (package, echoed) = package_reported(&mut agent);
        assert!(package.is_none(), "the package is omitted: {package:?}");
        assert_eq!(echoed, b"agg-2");
        let mut agent = restarted_supervisor(&dir.path().join("otelcol"));
        let (package, _) = package_reported(&mut agent);
        assert!(
            package.is_none(),
            "nothing is recorded installed: {package:?}"
        );
    }

    /// A Package offered again while the uninstall runs ends it: the outcome of the deletion,
    /// failed or not, reports nothing of its own, and the offer installs as it would
    /// (PKG-uninstall-explicit-until-put-back).
    /// Verifies: PKG-uninstall-explicit-until-put-back
    #[test]
    fn a_package_offered_again_during_the_uninstall_installs_and_ends_it() {
        use hivevm_opamp::proto::PackageStatusEnum;
        let dir = tempfile::tempdir().expect("tempdir");
        let mut agent = supervisor_with_a_package(dir.path());
        assert!(agent.handle(&without_packages(b"agg-2")).package_removal);
        let handled = agent.handle(&ServerToAgent {
            packages_available: Some(offer_under("0.112.0", b"r2", b"agg-3")),
            ..Default::default()
        });
        assert!(handled.package_download.is_some(), "the offer is fetched");
        let (package, _) = package_reported(&mut agent);
        let package = package.expect("the offered package");
        assert_ne!(package.status, PackageStatusEnum::Uninstalling as i32);
        assert_eq!(package.server_offered_version, "0.112.0");

        agent.package_removed(Err("data/x: permission denied".to_string()));
        let (package, _) = package_reported(&mut agent);
        let package = package.expect("the offered package");
        assert_ne!(package.status, PackageStatusEnum::UninstallFailed as i32);
        assert_eq!(package.server_offered_version, "0.112.0");

        agent.package_downloaded();
        agent.package_applied(b"r2".to_vec(), Ok("0.112.0".to_string()));
        let (package, echoed) = package_reported(&mut agent);
        let package = package.expect("the installed package");
        assert_eq!(package.status, PackageStatusEnum::Installed as i32);
        assert_eq!(package.agent_has_version, "0.112.0");
        assert_eq!(echoed, b"agg-3");
    }

    /// A failed uninstall a reap at the next start deletes after all ends: the package is
    /// omitted, and stays so across a further restart (PKG-uninstall-explicit-until-put-back §13).
    /// Verifies: PKG-uninstall-explicit-until-put-back
    #[test]
    fn a_reap_that_deletes_a_failed_uninstall_ends_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut agent = supervisor_with_a_package(dir.path());
        assert!(agent.handle(&without_packages(b"agg-2")).package_removal);
        agent.package_removed(Err("data/x: permission denied".to_string()));
        let _ = package_reported(&mut agent);

        let mut agent = restarted_supervisor(&dir.path().join("otelcol"));
        agent.package_removed(Ok(()));
        let (package, echoed) = package_reported(&mut agent);
        assert!(package.is_none(), "the package is omitted: {package:?}");
        assert_eq!(echoed, b"agg-2");
        let mut agent = restarted_supervisor(&dir.path().join("otelcol"));
        let (package, _) = package_reported(&mut agent);
        assert!(package.is_none(), "and stays omitted: {package:?}");
    }

    /// The Client's own Agent, and a Supervisor with nothing installed, take a set without the
    /// package as nothing to do: they echo its aggregate, and the Client's own Agent keeps
    /// reporting the version it runs.
    /// Verifies: PKG-uninstall-explicit-until-put-back
    #[test]
    fn the_client_agent_and_a_supervisor_with_nothing_installed_only_echo_an_empty_set() {
        use hivevm_opamp::proto::PackageStatusEnum;
        let dir = tempfile::tempdir().expect("tempdir");
        let mut client = AgentState::new(
            "opamp-fleet-client".to_string(),
            Storage::new(dir.path().join("client")).expect("storage"),
            crate::platform::host::SystemHost,
        )
        .expect("agent");
        client.accept_packages_named(CLIENT_AGENT_TYPE.to_string());
        let _ = client.next_report();
        assert!(!client.handle(&without_packages(b"agg-2")).package_removal);
        let (package, echoed) = package_reported(&mut client);
        let package = package.expect("its own package");
        assert_eq!(package.status, PackageStatusEnum::Installed as i32);
        assert!(!package.agent_has_version.is_empty(), "the version it runs");
        assert_eq!(echoed, b"agg-2");

        let marks: std::sync::Arc<dyn HighWaterMarks> =
            std::sync::Arc::new(crate::platform::storage::HighWaterFile::open(dir.path()));
        let mut supervisor = supervisor_with_marks(&dir.path().join("otelcol"), &marks);
        assert!(
            !supervisor
                .handle(&without_packages(b"agg-2"))
                .package_removal
        );
        assert_eq!(package_reported(&mut supervisor), (None, b"agg-2".to_vec()));
    }
}
