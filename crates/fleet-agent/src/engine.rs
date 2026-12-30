//! The Engine: n Agents over one upstream connection (CLT-modes-and-gateway-bounds,
//! CLT-plugins-act-through-the-core).
//!
//! This is the Server-facing seam of the hexagonal core. The transports consume it — build
//! reports, hand it every decoded `ServerToAgent`, ask for the goodbyes — and it routes each
//! reply to the owning Agent by `instance_uid` alone, never by connection. With one self-Agent
//! it behaves exactly like the single-Agent Client did; with Supervisors it multiplexes them.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use hivevm_opamp::proto::{
    AgentRemoteConfig, AgentToServer, ConnectionSettingsOffers, ServerToAgent,
};
use hivevm_opamp::uid::InstanceUid;
use tokio::sync::{mpsc, watch};
use tracing::{info, warn};

use crate::packages::update::{SelfInstall, SelfUpdate, SelfUpdater};
use crate::supervisor::agent::PackageDownload;
use crate::supervisor::agent::{AgentState, Handled};
use crate::supervisor::ports::{
    AuditRecord, HighWaterMarks, Measure, PackageFloors, PluginRegistry, ProcessCommand,
    ProcessEvent,
};

/// The Engine index of the Client's own Agent (CLT-self-update-one-lifecycle). It is built first,
/// so a Supervisor's index is its block's position plus this.
pub const SELF_AGENT_INDEX: usize = 0;

/// One Agent's own metrics: which Agent a series belongs to, and the process to read it from.
///
/// All three names travel together because none answers on its own. The uid is the identity the
/// protocol keys everything by, the instance name is the only part of it an operator recognises,
/// and the type says what the thing *is* (CLT-client-measures) — a series labelled with one and not
/// the others is either unreadable or ambiguous.
#[derive(Clone)]
pub struct SamplingTarget {
    /// The Agent's `service.instance.id`.
    pub uid: String,
    /// The operator's name for it.
    pub instance_name: String,
    /// The Agent *type* it is reported under — `service.name` (CLT-client-measures). Per Agent
    /// rather than on the Resource: one Client reports its own `supervisor` beside an `otelcol` and
    /// a `fluent-bit`, so unlike the platform this differs *within* a single export.
    pub service_name: String,
    /// The process to sample: this one for the Client's own Agent, the Managed Process for a
    /// Supervisor-backed one.
    pub pid: u32,
}

/// What an adapter measured, with the names of the Agent it measured, as the sampler records it
/// (CLT-client-measures §15).
#[derive(Debug, Clone)]
pub struct Measured {
    pub uid: String,
    pub instance_name: String,
    pub service_name: String,
    pub measure: Measure,
}

/// How many measures wait for the sampler at most.
const MEASURED_HELD: usize = 1024;

/// One Agent as [`Engine::with_processes`] takes it: the protocol state machine plus the handles
/// the Engine drives its Supervisor with — all `None` for the self-Agent.
pub struct EngineAgent {
    pub state: AgentState,
    /// The command side of its Managed-Process Port.
    pub commands: Option<mpsc::Sender<ProcessCommand>>,
    /// Fires this Supervisor's own shutdown (CLT-plugins-act-through-the-core): its adapter and its
    /// Supervisor Endpoint listen on the receiving side, so one Supervisor can be stopped — port
    /// released, process down — while the rest of the Client runs on.
    pub stop: Option<watch::Sender<bool>>,
    /// The `[[supervisor]]` block name behind this Agent — what package staging and the
    /// Supervisor-set diff are keyed by, since an Engine index stops naming a block position the
    /// moment the set changes at runtime (CLT-supervisor-set-and-log-level).
    pub block_name: Option<String>,
}

/// One Agent as the Engine carries it: its protocol state machine, the handles of its
/// Managed-Process Port (absent for the self-Agent), and the bookkeeping of whether it owes the
/// Server a report right now.
struct SupervisedAgent {
    state: AgentState,
    commands: Option<mpsc::Sender<ProcessCommand>>,
    stop: Option<watch::Sender<bool>>,
    block_name: Option<String>,
    /// A handled reply asked for an immediate report (config outcome, demanded full state).
    owes_report: bool,
    /// Retired by a Supervisor-set change (CLT-supervisor-set-and-log-level): its goodbye is sent,
    /// its adapter is gone, and it is skipped everywhere. The slot stays — the event channel and
    /// package routing are keyed by index, and a shifted index would misdeliver to a live
    /// neighbour.
    retired: bool,
    /// A verified package was handed to its adapter and the adapter has not reported its outcome
    /// yet (CLT-self-update-one-lifecycle §7). A self-update waits while any Agent is.
    installing: bool,
}

impl SupervisedAgent {
    fn live(agent: EngineAgent) -> Self {
        SupervisedAgent {
            state: agent.state,
            commands: agent.commands,
            stop: agent.stop,
            block_name: agent.block_name,
            owes_report: false,
            retired: false,
            installing: false,
        }
    }

    /// Records a package's terminal outcome and owes the Server the report that carries it.
    fn package_applied(&mut self, hash: Vec<u8>, result: Result<String, String>) {
        self.state.package_applied(hash, result);
        self.owes_report = true;
    }
}

/// A queued download refused below its floor ([`Engine::hold_downloads_to_floors`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefusedDownload {
    /// The Supervisor the package was for; `None` for the Client's own Agent.
    pub supervisor: Option<String>,
    /// The package's name.
    pub package: String,
    /// The version refused.
    pub version: String,
    /// Why, naming the version and the floor.
    pub reason: String,
}

pub struct Engine {
    agents: Vec<SupervisedAgent>,
    /// The shared event channel every adapter reports into, tagged with the Agent's index.
    events: mpsc::Receiver<(usize, ProcessEvent)>,
    /// The sending side of that channel, kept to start Supervisors at runtime
    /// (CLT-plugins-act-through-the-core) — a fresh adapter needs a tagged sender into the same
    /// channel.
    event_tx: mpsc::Sender<(usize, ProcessEvent)>,
    /// The self-Agent's received configuration awaiting the Supervisor-set apply
    /// (CLT-supervisor-set-and-log-level), taken by the transport exactly once.
    pending_self_config: Option<AgentRemoteConfig>,
    /// A connection-settings offer awaiting the transport's verification
    /// (SEC-connection-settings-never-plaintext). The offer arrives per Agent but the settings are
    /// connection-scoped, so the Engine keeps exactly one pending offer — n Agents receiving the
    /// same offer verify and switch once.
    pending_connection_offer: Option<ConnectionSettingsOffers>,
    /// Packages awaiting the transport's download and verification
    /// (PKG-signed-packages-and-delivery), each tagged with the owning Agent's index so the
    /// verified artifact routes back to the right Supervisor.
    pending_package_downloads: Vec<(usize, PackageDownload)>,
    /// How the Client updates *itself* (CLT-self-update-one-lifecycle). Unarmed when
    /// `[packages] self_update = false`, in which case the self-Agent accepts no packages anyway.
    self_update: SelfUpdate,
    /// The sampling targets, shared with the own-telemetry sampler (CLT-client-measures), which
    /// runs beside a transport that holds this Engine mutably for the whole of a connection.
    sampling: Arc<Mutex<Vec<SamplingTarget>>>,
    /// What the adapters measured, with the Agent's names as they stand, waiting for the sampler
    /// to record it (CLT-client-measures §15). Bounded: with no metrics destination
    /// nothing records it, and the oldest goes first.
    measured: Arc<Mutex<VecDeque<Measured>>>,
    /// The certificate request last queued on this connection
    /// (SEC-admission-bootstrap-ca-optional): a new one goes out at once, the same one again only
    /// with the next report.
    last_csr: Option<Vec<u8>>,
    /// The high-water marks every Supervisor of this Client shares
    /// (PKG-versions-high-water-mark-floor §8), kept so a Supervisor a set apply adds at runtime is
    /// held to the same marks.
    high_water: Option<Arc<dyn HighWaterMarks>>,
    /// The floors every Agent of this Client is held to (PKG-versions-high-water-mark-floor §17),
    /// kept so a Supervisor a set apply adds at runtime is held to them too.
    floors: Option<Arc<dyn PackageFloors>>,
    /// The record every Agent of this Client writes its refusals to
    /// (SEC-audit-records-chained §18), kept so a Supervisor a set apply adds at runtime
    /// writes to it too.
    audit: Option<Arc<dyn AuditRecord>>,
    /// The plugins this Client's Supervisors were started with, kept so a Supervisor a set apply
    /// adds at runtime starts its Managed Process the same way
    /// (CLT-service-accounts-sysusers-network §18).
    plugins: Option<Arc<dyn PluginRegistry>>,
    /// A verified self-update waiting for the probation of this version, and for the Supervisors'
    /// installs and applies, to end (CLT-self-update-one-lifecycle §10,
    /// CLT-self-update-one-lifecycle §10). The Engine
    /// discards its artifact if the run ends first (CLT-self-update-one-lifecycle §16).
    held_self_update: Option<HeldSelfUpdate>,
    /// The package hash of a self-update that an offer of the version on probation dropped: its
    /// download, should it still end, installs and reports nothing
    /// (CLT-self-update-one-lifecycle §31).
    dropped_self_update: Option<Vec<u8>>,
}

/// A verified self-update the Engine holds while this version is on probation, or a Supervisor
/// installs or applies (CLT-self-update-one-lifecycle §10,
/// CLT-self-update-one-lifecycle §10).
struct HeldSelfUpdate {
    staged: std::path::PathBuf,
    version: String,
    hash: Vec<u8>,
    span: tracing::Span,
}

/// A run that ends while a self-update is held installs nothing: the artifact is discarded
/// through the self-update's port, since the Engine touches no file itself
/// (CLT-self-update-one-lifecycle §16).
impl Drop for Engine {
    fn drop(&mut self) {
        if let Some(held) = self.held_self_update.take() {
            self.self_update.discard(&held.staged);
            info!(version = %held.version, "a held self-update ends with the run; nothing was installed");
        }
    }
}

impl Engine {
    /// An Engine over Agents without Managed Processes. The Client always builds its self-Agent
    /// *and* its Supervisors through [`with_processes`](Self::with_processes)
    /// (CLT-self-update-one-lifecycle), so this is the tests' constructor — the shape it stands for
    /// does not occur in production.
    #[cfg(test)]
    #[must_use]
    pub fn new(agents: Vec<AgentState>) -> Self {
        let (event_tx, events) = mpsc::channel(1);
        Engine::with_processes(
            agents
                .into_iter()
                .map(|state| EngineAgent {
                    state,
                    commands: None,
                    stop: None,
                    block_name: None,
                })
                .collect(),
            events,
            event_tx,
        )
    }

    /// An Engine over Supervisor-backed Agents: each with the handles of its Port, all sharing
    /// one event channel (senders tagged by the Agent's index here). `event_tx` is the sending
    /// side of `events`, kept for Supervisors started at runtime
    /// (CLT-plugins-act-through-the-core).
    #[must_use]
    pub fn with_processes(
        agents: Vec<EngineAgent>,
        events: mpsc::Receiver<(usize, ProcessEvent)>,
        event_tx: mpsc::Sender<(usize, ProcessEvent)>,
    ) -> Self {
        let engine = Engine {
            agents: agents.into_iter().map(SupervisedAgent::live).collect(),
            events,
            event_tx,
            pending_self_config: None,
            pending_connection_offer: None,
            pending_package_downloads: Vec::new(),
            self_update: SelfUpdate::default(),
            sampling: Arc::new(Mutex::new(Vec::new())),
            measured: Arc::new(Mutex::new(VecDeque::new())),
            last_csr: None,
            high_water: None,
            floors: None,
            audit: None,
            plugins: None,
            held_self_update: None,
            dropped_self_update: None,
        };
        // The Client's own Agent samples this process, and that is true from the start — only a
        // Managed Process's pid has to wait for the process to exist.
        engine.refresh_sampling();
        engine
    }

    /// Arms self-update (CLT-self-update-one-lifecycle) with what installs a new version and
    /// commits this one if it is itself freshly installed.
    /// Gives the Engine the high-water marks its Supervisors share
    /// (PKG-versions-high-water-mark-floor §8).
    pub fn set_high_water(&mut self, marks: Arc<dyn HighWaterMarks>) {
        self.high_water = Some(marks);
    }

    /// The high-water marks a Supervisor started at runtime is held to — `None` only for an
    /// Engine not built by [`build_engine`](crate::supervisor::build_engine).
    pub fn high_water(&self) -> Option<Arc<dyn HighWaterMarks>> {
        self.high_water.clone()
    }

    /// Holds every Agent of this Engine, and every one added later, to `floors`
    /// (PKG-versions-high-water-mark-floor).
    pub fn set_floors(&mut self, floors: Arc<dyn PackageFloors>) {
        for agent in &mut self.agents {
            agent.state.set_floors(floors.clone());
        }
        self.floors = Some(floors);
    }

    /// Has every Agent of this Engine, and every one added later, record its refusals in `audit`
    /// (SEC-audit-records-chained §18).
    pub fn set_audit(&mut self, audit: Arc<dyn AuditRecord>) {
        for agent in &mut self.agents {
            agent.state.set_audit(audit.clone());
        }
        self.audit = Some(audit);
    }

    /// Refuses each queued download whose version now lies below its Supervisor's floor — what a
    /// fetch made right before the downloads may have raised
    /// (PKG-versions-high-water-mark-floor §17 and §18). Each is reported `InstallFailed` with the
    /// reason, and nothing of it is downloaded. Returns the refusals, for the audit record
    /// (SEC-audit-records-chained §18).
    pub fn hold_downloads_to_floors(&mut self) -> Vec<RefusedDownload> {
        let mut refused = Vec::new();
        for (index, download) in std::mem::take(&mut self.pending_package_downloads) {
            let refusal = self
                .agents
                .get(index)
                .and_then(|agent| agent.state.floor_refusal(&download.version));
            match refusal {
                Some(reason) => {
                    warn!(
                        package = %download.name, reason = %reason,
                        "refusing a package below its floor"
                    );
                    refused.push(RefusedDownload {
                        supervisor: self.block_name(index).map(str::to_string),
                        package: download.name.clone(),
                        version: download.version.clone(),
                        reason: reason.clone(),
                    });
                    self.package_download_failed(index, download.hash, reason);
                }
                None => self.pending_package_downloads.push((index, download)),
            }
        }
        refused
    }

    /// Gives the Engine the plugins its Supervisors were started with
    /// (CLT-service-accounts-sysusers-network §18).
    pub fn set_plugins(&mut self, plugins: Arc<dyn PluginRegistry>) {
        self.plugins = Some(plugins);
    }

    /// The plugins a Supervisor started at runtime is started with — `None` only for an Engine
    /// not built by [`build_engine`](crate::supervisor::build_engine), which then starts none.
    pub fn plugins(&self) -> Option<Arc<dyn PluginRegistry>> {
        self.plugins.clone()
    }

    pub fn arm_self_update(&mut self, updater: impl SelfUpdater + 'static) {
        self.self_update.arm(updater);
    }

    /// Reports a self-update that finished in a previous process (CLT-self-update-one-lifecycle):
    /// the install necessarily completes across a restart, so the terminal status is owed by
    /// whichever version came up — the new one saying `Installed`, or the old one saying why it is
    /// back. `result` is the version now running, or why the install failed.
    pub fn report_self_update_outcome(
        &mut self,
        hash: Vec<u8>,
        all_packages_hash: Vec<u8>,
        result: Result<String, String>,
    ) {
        let Some(agent) = self.agents.get_mut(SELF_AGENT_INDEX) else {
            return;
        };
        if result.is_err() {
            self.self_update.failed(&all_packages_hash);
        }
        agent.state.offered_earlier(all_packages_hash);
        agent.package_applied(hash, result);
    }

    /// Holds the echo recorded for a failed self-update whose aggregate is `aggregate`
    /// (CLT-self-update-one-lifecycle §39). The Client Agent echoes it from this start
    /// on, until an offer of another aggregate arrives. Nothing while self-update is unarmed.
    pub fn hold_echo(&mut self, aggregate: Vec<u8>) {
        if !self.self_update.hold_echo(aggregate.clone()) {
            return;
        }
        if let Some(agent) = self.agents.get_mut(SELF_AGENT_INDEX) {
            agent.state.echo_earlier(aggregate);
        }
    }

    /// The Client Agent reports its own package failed or refused: the echo of the offer is
    /// recorded before the report (CLT-self-update-one-lifecycle §38).
    fn self_update_failed(&mut self) {
        if let Some(agent) = self.agents.get(SELF_AGENT_INDEX) {
            let aggregate = agent.state.offered_all_packages_hash().to_vec();
            self.self_update.failed(&aggregate);
        }
    }

    /// Says in the Client Agent's health that an earlier run of this version panicked
    /// (CLT-panic-logged-ended-reported §7).
    pub fn report_last_panic(&mut self, note: String) {
        if let Some(agent) = self.agents.get_mut(SELF_AGENT_INDEX) {
            agent.state.note_panic(note);
        }
    }

    /// Holds the retry recorded for the rolled-back offer whose aggregate is `aggregate`
    /// (CLT-self-update-one-lifecycle §42). An unspent retry keeps the Client Agent echoing
    /// that aggregate from this start on, so the delay holds across restarts, and returns the watch
    /// on its delay. A spent one only waits for an offer of another aggregate. Nothing while
    /// self-update is unarmed.
    pub fn hold_retry(
        &mut self,
        aggregate: Vec<u8>,
        spent: bool,
    ) -> Option<crate::packages::update::RetryWatch> {
        let watch = self.self_update.hold_retry(aggregate.clone(), spent)?;
        if let Some(agent) = self.agents.get_mut(SELF_AGENT_INDEX) {
            agent.state.echo_earlier(aggregate);
        }
        Some(watch)
    }

    /// The delay of a retry has passed: the retry is spent, then the Client Agent stops echoing the
    /// rolled-back aggregate and owes the report that says so (CLT-self-update-one-lifecycle
    /// §44).
    fn withdraw_echo(&mut self) {
        let Some(aggregate) = self.self_update.spend_retry() else {
            return;
        };
        let Some(agent) = self.agents.get_mut(SELF_AGENT_INDEX) else {
            return;
        };
        if agent.state.withdraw_echo(&aggregate) {
            info!(
                "the delay after a rollback has passed; asking the Server for the offer once more"
            );
            agent.owes_report = true;
        }
    }

    /// Restores previously applied connection settings on every Agent
    /// (SEC-connection-settings-never-plaintext), so a restarted Client reports `APPLIED` and is
    /// not re-offered what it already runs.
    pub fn adopt_connection_settings(&mut self, hash: &[u8]) {
        for agent in &mut self.agents {
            agent.state.adopt_connection_settings(hash);
        }
    }

    /// Declares one more capability on every Agent — e.g. `ReportsHeartbeat` once an offered
    /// interval enables what the configuration had disabled.
    pub fn declare_capability_all(&mut self, capability: hivevm_opamp::proto::AgentCapabilities) {
        for agent in &mut self.agents {
            agent.state.declare_capability(capability);
        }
    }

    /// What own metrics are sampled from (CLT-client-measures): every Agent, named as the protocol
    /// keys it, as the operator calls it and as its type is reported, paired with the pid to sample
    /// for it — this process for the Client's own Agent, the Managed Process for a
    /// Supervisor-backed one, and nothing while that process is not running.
    pub fn sampling_targets(&self) -> Vec<SamplingTarget> {
        self.agents
            .iter()
            .filter_map(|agent| {
                let pid = agent.state.process_pid()?;
                Some(SamplingTarget {
                    uid: agent.state.uid().to_string(),
                    instance_name: agent.state.instance_name().to_string(),
                    service_name: agent.state.service_name().to_string(),
                    pid,
                })
            })
            .collect()
    }

    /// A handle on [`sampling_targets`](Self::sampling_targets) the metrics sampler can read while
    /// the transport holds the Engine mutably — which it does for the whole of a connection.
    /// Refreshed whenever a pid changes, so a Managed Process that restarts is followed.
    pub fn sampling_handle(&self) -> Arc<Mutex<Vec<SamplingTarget>>> {
        self.sampling.clone()
    }

    /// A handle on what the adapters measured, which the sampler drains
    /// (CLT-client-measures §15).
    pub fn measured_handle(&self) -> Arc<Mutex<VecDeque<Measured>>> {
        self.measured.clone()
    }

    fn refresh_sampling(&self) {
        if let Ok(mut shared) = self.sampling.lock() {
            *shared = self.sampling_targets();
        }
    }

    /// The Client's own Agent's description, for the Resource its telemetry carries
    /// (CLT-client-measures).
    pub fn self_description(&self) -> hivevm_opamp::proto::AgentDescription {
        self.agents
            .iter()
            .find(|agent| !agent.state.is_managed())
            .map(|agent| agent.state.description())
            .unwrap_or_default()
    }

    /// Asks the Server for a client certificate when it signs them and this Client needs one
    /// (SEC-admission-bootstrap-ca-optional). Driven by capability rather than configuration: a
    /// Server that declares nothing is never asked, and one that does hands this host an identity
    /// before mutual TLS is switched on, which is what makes switching it on uneventful.
    ///
    /// The request rides the Client's **own** Agent. The identity belongs to the connection, not to
    /// any one Agent (n Agents share it, CLT-modes-and-gateway-bounds), and the self-Agent is the
    /// one every Client has.
    ///
    /// `csr` makes the request — called only when one is to be sent, since it generates a key.
    ///
    /// A request this Engine has not queued before is owed at once, so it never waits for a
    /// heartbeat, of which there may be none. One re-sent while it waits for an operator rides the
    /// next report instead: queued after every reply and owed each time, it would answer every
    /// answer.
    pub fn request_certificate(&mut self, csr: impl FnOnce() -> Option<Vec<u8>>) {
        let Some(agent) = self
            .agents
            .iter_mut()
            .find(|agent| agent.state.server_signs_certificates() && !agent.state.is_managed())
        else {
            return;
        };
        if let Some(csr) = csr() {
            if self.last_csr.as_ref() != Some(&csr) {
                agent.owes_report = true;
                self.last_csr = Some(csr.clone());
            }
            agent.state.request_certificate(csr);
        }
    }

    /// The enrolment report (CLT-modes-and-gateway-bounds §24): `csr` alone, on the Client's own
    /// Agent — the one the identity of the connection belongs to, as [`request_certificate`] rides
    /// it. `None` without such an Agent.
    ///
    /// [`request_certificate`]: Self::request_certificate
    pub fn enrolment_report(&mut self, csr: Vec<u8>) -> Option<AgentToServer> {
        let agent = self
            .agents
            .iter_mut()
            .find(|agent| !agent.retired && !agent.state.is_managed())?;
        self.last_csr = Some(csr.clone());
        Some(agent.state.csr_report(csr))
    }

    /// The connection-settings offer the transport must verify by actually connecting, taken
    /// exactly once (SEC-connection-settings-never-plaintext).
    pub fn take_connection_offer(&mut self) -> Option<ConnectionSettingsOffers> {
        self.pending_connection_offer.take()
    }

    /// Whether a package waits for the transport to download it (PKG-signed-packages-and-delivery).
    #[must_use]
    pub fn has_package_downloads(&self) -> bool {
        !self.pending_package_downloads.is_empty()
    }

    /// The packages the transport must download and verify (PKG-signed-packages-and-delivery), each
    /// with its Agent's index — drained so each is dispatched once.
    pub fn take_package_downloads(&mut self) -> Vec<(usize, PackageDownload)> {
        std::mem::take(&mut self.pending_package_downloads)
    }

    /// Records download progress for the Agent whose package is being fetched
    /// (PKG-signed-packages-and-delivery), so the next report carries `Downloading` with its
    /// details instead of a silent `Installing`.
    pub fn package_downloading(
        &mut self,
        index: usize,
        details: hivevm_opamp::proto::PackageDownloadDetails,
    ) {
        if let Some(agent) = self.agents.get_mut(index) {
            agent.state.package_downloading(details);
            agent.owes_report = true;
        }
    }

    /// Hands a downloaded, verified artifact to the owning Agent's Supervisor to apply
    /// (PKG-signed-packages-and-delivery), or — for the Client's own Agent — installs it as a new
    /// version of the Client (CLT-self-update-one-lifecycle). The Supervisor's `PackageApplied`
    /// event closes the lifecycle. A missing adapter, or one not accepting commands, fails the
    /// install (reported, not silent).
    ///
    pub fn apply_package(
        &mut self,
        index: usize,
        staged: std::path::PathBuf,
        version: String,
        hash: Vec<u8>,
        span: &tracing::Span,
    ) {
        if index == SELF_AGENT_INDEX {
            // A download its offer no longer asks for installs nothing: the Server went back to
            // offering the version on probation (CLT-self-update-one-lifecycle §31).
            if self.dropped_self_update.as_deref() == Some(hash.as_slice()) {
                self.self_update.discard(&staged);
                info!(%version, "a self-update no longer offered arrived; nothing is installed");
                return;
            }
            // A second self-update replaces a held one, whose artifact is discarded.
            if let Some(earlier) = self.held_self_update.take() {
                self.self_update.discard(&earlier.staged);
            }
            self.held_self_update = Some(HeldSelfUpdate {
                staged,
                version,
                hash,
                span: span.clone(),
            });
            if let Some(agent) = self.agents.get_mut(SELF_AGENT_INDEX) {
                agent.state.package_downloaded();
            }
            self.install_held_self_update();
            return;
        }
        // A self-update has moved the `current` pointer and the run is about to end: no install
        // may start under it. The Server keeps offering the package, and the next version installs
        // it (CLT-self-update-one-lifecycle §15).
        if self.self_update.restart_requested() {
            self.self_update.discard(&staged);
            info!(
                index,
                "a staged self-update ends the run; this package waits for the next version"
            );
            return;
        }
        let Some(agent) = self.agents.get_mut(index) else {
            return;
        };
        // An uninstall began while it downloaded: nothing is installed
        // (PKG-uninstall-explicit-until-put-back §12).
        if !agent.state.awaits_package() {
            agent.state.discard_download(&staged);
            info!(index, "a download an uninstall withdrew installs nothing");
            return;
        }
        // The bytes are in: the status moves from Downloading to Installing.
        agent.state.package_downloaded();
        let error = match &agent.commands {
            Some(commands) => match commands.try_send(ProcessCommand::ApplyPackage {
                staged,
                version,
                hash: hash.clone(),
                span: span.clone(),
            }) {
                Ok(()) => {
                    agent.installing = true;
                    return;
                }
                Err(e) => {
                    warn!(error = %e, "cannot hand the package to the supervisor");
                    "the supervisor is not accepting commands"
                }
            },
            None => "this agent has no process to install a package into",
        };
        crate::observability::span::failed(span, error);
        agent.package_applied(hash, Err(error.to_string()));
    }

    /// Starts the watch on the deadline of this version on probation
    /// (CLT-self-update-one-lifecycle §30). The run times it beside the transport.
    ///
    /// From here on the Client's own Agent reports its package `Installing`, with the deadline,
    /// until the version commits (CLT-self-update-one-lifecycle §31).
    pub fn watch_probation(&mut self) -> crate::packages::update::ProbationWatch {
        let watch = self.self_update.watch_probation();
        if let Some(deadline) = self.self_update.probation_deadline() {
            if let Some(agent) = self.agents.get_mut(SELF_AGENT_INDEX) {
                agent.state.on_probation(&deadline);
                agent.owes_report = true;
            }
        }
        watch
    }

    /// Once this version has committed, its own Agent reports its package `Installed` and echoes
    /// an offer of this version that came during the probation
    /// (CLT-self-update-one-lifecycle §32). Nothing on probation, and nothing a
    /// second time.
    fn report_commit(&mut self) {
        if self.self_update.on_probation() {
            return;
        }
        if let Some(agent) = self.agents.get_mut(SELF_AGENT_INDEX) {
            if agent.state.probation_committed() {
                info!("this Client version committed; its package now reports Installed");
                agent.owes_report = true;
            }
        }
    }

    /// Rolls this version on probation back once its watch has passed the deadline
    /// (CLT-self-update-one-lifecycle §30). Returns whether it did.
    pub fn roll_back_past_deadline(&mut self) -> bool {
        self.self_update.roll_back_past_deadline()
    }

    /// Whether a self-update has moved the `current` pointer and the run must therefore end, so
    /// the service manager restarts into the new version (CLT-self-update-one-lifecycle).
    #[must_use]
    pub fn restart_for_update(&self) -> bool {
        self.self_update.restart_requested()
    }

    /// Installs the held self-update once this version is off probation and no Supervisor is
    /// installing or applying, or names in the Client's own Agent's status what it waits for
    /// (CLT-self-update-one-lifecycle §10, §11, §12). Nothing installs while a version is on
    /// probation, so its marker stays the one it commits or rolls back
    /// (CLT-self-update-one-lifecycle §14).
    ///
    /// The transport calls it after each reply, before it asks whether the run ends for an update:
    /// only there can a staged self-update end the run. A Supervisor's outcome, of an install or of
    /// an apply, arrives between replies, so it only updates the wait
    /// ([`name_held_wait`](Self::name_held_wait)); the report it owes draws the reply after which
    /// the self-update installs.
    pub fn install_held_self_update(&mut self) {
        if self.name_held_wait() {
            return;
        }
        let Some(held) = self.held_self_update.take() else {
            return;
        };
        let HeldSelfUpdate {
            staged,
            version,
            hash,
            span,
        } = held;
        // Entered rather than passed on: the self-update runs here, in this task, so the staging
        // and the probe it does become children of the install by being inside it
        // (CLT-client-measures). Nothing is awaited under this guard.
        let _install = span.enter();
        self.apply_self_update(&staged, version, hash);
    }

    /// Whether a held self-update still waits, naming in the Client's own Agent's status the
    /// probation or the Supervisor it waits for, or no longer naming one
    /// (CLT-self-update-one-lifecycle §10,
    /// CLT-self-update-one-lifecycle §10). `false` without a held self-update.
    fn name_held_wait(&mut self) -> bool {
        if self.held_self_update.is_none() {
            return false;
        }
        // A retired Supervisor, and one whose adapter has ended, installs and applies nothing
        // more: neither will report an outcome (CLT-self-update-one-lifecycle §7,
        // CLT-self-update-one-lifecycle §8). The Client's own Agent has no adapter.
        let live = || {
            self.agents.iter().filter(|agent| {
                !agent.retired
                    && agent
                        .commands
                        .as_ref()
                        .is_some_and(|commands| !commands.is_closed())
            })
        };
        let name = |agent: &SupervisedAgent| agent.block_name.clone().unwrap_or_default();
        // The probation of the running version is named before an install, and an install before
        // an apply (CLT-self-update-one-lifecycle §10,
        // CLT-self-update-one-lifecycle §10).
        let waiting_for = if self.self_update.on_probation() {
            Some(("probation", fleet_core::version::current().to_string()))
        } else {
            live()
                .find(|agent| agent.installing)
                .map(|agent| ("install", name(agent)))
                .or_else(|| {
                    live()
                        .find(|agent| agent.state.config_applying())
                        .map(|agent| ("apply", name(agent)))
                })
        };
        let reason = waiting_for
            .as_ref()
            .map(|(what, name)| format!("waiting for the {what} of {name}"))
            .unwrap_or_default();
        // A report only for a change: the transport calls this after every reply, and on plain HTTP
        // an owed report is an exchange at once, which would draw the next reply.
        if let Some(agent) = self.agents.get_mut(SELF_AGENT_INDEX) {
            if agent.state.package_waits(&reason) {
                agent.owes_report = true;
                match &waiting_for {
                    Some(("probation", version)) => {
                        info!(%version, "a self-update waits for the probation of this version");
                    }
                    Some((what, name)) => {
                        info!(supervisor = %name, "a self-update waits for a Supervisor's {what}");
                    }
                    None => {}
                }
            }
        }
        waiting_for.is_some()
    }

    /// Installs a verified artifact as a new version of *this Client*
    /// (CLT-self-update-one-lifecycle).
    ///
    /// Unlike a Supervisor's install, the outcome cannot be reported from here on success: this
    /// process is about to stop being the one that runs. Only the failure is terminal now — and it
    /// is terminal with the previous version still current and still running.
    fn apply_self_update(&mut self, staged: &std::path::Path, version: String, hash: Vec<u8>) {
        let Some(agent) = self.agents.get_mut(SELF_AGENT_INDEX) else {
            return;
        };
        let all_packages_hash = agent.state.offered_all_packages_hash().to_vec();
        // The marker names the Supervisors that run now; the new version commits once they run
        // again (CLT-self-update-one-lifecycle §21).
        let healthy: Vec<String> = self
            .live_supervisors()
            .filter(|agent| agent.state.process_healthy())
            .filter_map(|agent| agent.block_name.clone())
            .collect();
        match self
            .self_update
            .install(staged, &version, &hash, &all_packages_hash, &healthy)
        {
            // `Installing` is already the reported status and the caller flushes it before the run
            // ends. What comes after the restart reports the outcome.
            Ok(SelfInstall::Staged) => {}
            // The version offered is the one running — which is what a freshly updated Client is
            // told every time, since the Server keeps offering until an Agent reports a terminal
            // status for that package. Saying `Installed` is both true and what closes the loop.
            Ok(SelfInstall::AlreadyRunning) => {
                self.agents[SELF_AGENT_INDEX].package_applied(hash, Ok(version));
            }
            Err(e) => {
                warn!(error = %e, "the Client's self-update failed; staying on this version");
                self.self_update_failed();
                self.agents[SELF_AGENT_INDEX].package_applied(hash, Err(e));
            }
        }
    }

    /// The Supervisors of the set: neither retired nor the Client's own Agent, which has no
    /// adapter.
    fn live_supervisors(&self) -> impl Iterator<Item = &SupervisedAgent> {
        self.agents
            .iter()
            .filter(|agent| !agent.retired && agent.commands.is_some())
    }

    /// The Supervisors the marker of this version on probation names that do not report healthy.
    /// A named Supervisor that has left the set no longer counts, and one the marker does not name
    /// never counts (CLT-self-update-one-lifecycle §27). None means all are back.
    fn named_supervisors_down(&self) -> Vec<String> {
        self.self_update
            .named_supervisors()
            .iter()
            .filter(|name| {
                self.live_supervisors()
                    .filter(|agent| agent.block_name.as_ref() == Some(*name))
                    .any(|agent| !agent.state.process_healthy())
            })
            .cloned()
            .collect()
    }

    /// Commits this version on probation once the Server has answered and the Supervisors it
    /// names are back (CLT-self-update-one-lifecycle §27). Until then the marker records
    /// those still down (CLT-self-update-one-lifecycle §33).
    fn commit_when_supervisors_back(&mut self) {
        let down = self.named_supervisors_down();
        self.self_update.supervisors_changed(&down);
        self.report_commit();
        // The commit releases a self-update held for the probation; it installs after the next
        // reply (CLT-self-update-one-lifecycle §12).
        self.name_held_wait();
    }

    /// A package download or verification failed (PKG-signed-packages-and-delivery): the owning
    /// Agent reports `InstallFailed` — a rejected package is a report, not a silence.
    pub fn package_download_failed(&mut self, index: usize, hash: Vec<u8>, error: String) {
        if index == SELF_AGENT_INDEX {
            // A self-update its offer no longer asks for fails unreported
            // (CLT-self-update-one-lifecycle §31).
            if self.dropped_self_update.as_deref() == Some(hash.as_slice()) {
                return;
            }
            self.self_update_failed();
        }
        if let Some(agent) = self.agents.get_mut(index) {
            agent.package_applied(hash, Err(error));
        }
    }

    /// Closes a verified offer's lifecycle on every Agent: `APPLIED` (the transport switches
    /// next) or `FAILED` with the error; either way every Agent owes the Server the outcome.
    pub fn connection_settings_outcome(&mut self, hash: &[u8], result: Result<(), &str>) {
        for agent in &mut self.agents {
            agent.state.connection_settings_outcome(hash, result);
            agent.owes_report = true;
        }
    }

    /// One Agent's next report, for the plain-HTTP verification probe
    /// (SEC-connection-settings-never-plaintext): a real exchange needs a real report. Delivered on
    /// success; a failed probe leaves a sequence gap the Baseline's `ReportFullState` recovery
    /// heals on the next exchange.
    pub fn probe_report(&mut self) -> Option<AgentToServer> {
        self.agents
            .first_mut()
            .map(|agent| agent.state.next_report())
    }

    /// The identities carried, for logging.
    pub fn uids(&self) -> impl Iterator<Item = InstanceUid> + '_ {
        self.agents.iter().map(|a| a.state.uid())
    }

    /// Whether any Agent this Engine runs takes Server-offered packages — a self-update or a
    /// managed process's package. What the startup check uses to decide whether an unconfigured
    /// verification key is worth warning about (PKG-signed-packages-and-delivery).
    pub fn installs_packages(&self) -> bool {
        self.agents.iter().any(|a| a.state.accepts_packages())
    }

    /// Every Agent starts over with a full snapshot — after (re)connecting, or when an exchange
    /// was lost and the Server may be missing state. A certificate request may have been lost
    /// with it, so the next one is new to the Server again and goes out at once.
    pub fn force_full_all(&mut self) {
        for agent in &mut self.agents {
            agent.state.force_full();
        }
        self.last_csr = None;
    }

    /// One report per Agent — the routine poll, and the after-connect snapshot when
    /// [`force_full_all`](Self::force_full_all) was called first.
    pub fn poll_reports(&mut self) -> Vec<AgentToServer> {
        self.agents
            .iter_mut()
            .filter(|agent| !agent.retired)
            .map(|agent| {
                agent.owes_report = false;
                agent.state.next_report()
            })
            .collect()
    }

    /// Reports from exactly the Agents that owe one — after a handled reply asked for an
    /// immediate report. Empty when nothing changed.
    pub fn owed_reports(&mut self) -> Vec<AgentToServer> {
        self.agents
            .iter_mut()
            .filter(|agent| agent.owes_report && !agent.retired)
            .map(|agent| {
                agent.owes_report = false;
                agent.state.next_report()
            })
            .collect()
    }

    /// Routes one `ServerToAgent` to the Agent its `instance_uid` names. A reply for an unknown
    /// Agent is dropped with a warning — the protocol's multiplexing provision makes the uid the
    /// sole routing key, so there is nothing else to fall back to.
    pub fn handle(&mut self, reply: &ServerToAgent) -> Handled {
        let Some(uid) = InstanceUid::from_wire(&reply.instance_uid) else {
            warn!("dropping a reply without a valid instance_uid");
            return Handled::default();
        };
        // n is the number of local Supervisors — small; a linear scan beats a map to maintain.
        // A retired Agent (CLT-plugins-act-through-the-core) said goodbye; a straggling reply for
        // it is dropped like one for an Agent that never existed.
        let Some(index) = self
            .agents
            .iter()
            .position(|a| !a.retired && a.state.uid() == uid)
        else {
            warn!(agent = %uid, "dropping a reply for an unknown agent");
            return Handled::default();
        };
        // The Server answered, so this version connected and is being spoken to: the first fact a
        // freshly installed one needs to commit (CLT-self-update-one-lifecycle §27).
        let down = self.named_supervisors_down();
        self.self_update.server_answered(&down);
        // A reply that commits comes before the offer it carries: an offer of this version is
        // then answered `Installed` (CLT-self-update-one-lifecycle §32).
        self.report_commit();
        // An offer of another aggregate ends a retry (CLT-self-update-one-lifecycle §47).
        if let Some(offer) = reply
            .packages_available
            .as_ref()
            .filter(|_| index == SELF_AGENT_INDEX)
        {
            self.self_update.offered(&offer.all_packages_hash);
        }
        let agent = &mut self.agents[index];
        let mut handled = agent.state.handle(reply);
        if handled.send_report {
            agent.owes_report = true;
        }
        // A refused offer of the Client's own package echoes as a failure does
        // (CLT-self-update-one-lifecycle §38). The report is built after this.
        if handled.refused_offer && index == SELF_AGENT_INDEX {
            self.self_update_failed();
        }
        // An offer of the version on probation drops a self-update held for the probation, as a
        // rollback does, and one still to download (CLT-self-update-one-lifecycle
        // §13, §31).
        if let Some(dropped) = handled
            .dropped_self_update
            .take()
            .filter(|_| index == SELF_AGENT_INDEX)
        {
            self.dropped_self_update = Some(dropped);
            if let Some(held) = self.held_self_update.take() {
                self.self_update.discard(&held.staged);
                info!(version = %held.version, "a held self-update is dropped; nothing was installed");
            }
            self.pending_package_downloads
                .retain(|(owner, _)| *owner != SELF_AGENT_INDEX);
        }
        let agent = &mut self.agents[index];
        // The connection-scoped part of the reply moves to the Engine's single pending slot;
        // whichever Agent's reply carried it last wins — they are all the same offer.
        if let Some(offer) = handled.connection_offer.take() {
            self.pending_connection_offer = Some(offer);
        }
        // A package offer is per Agent (each Supervisor has its own binary): queue it with the
        // owning Agent's index so the transport can route the verified artifact back.
        if let Some(download) = handled.package_download.take() {
            // An offer taken again is no longer one that was dropped.
            if index == SELF_AGENT_INDEX {
                self.dropped_self_update = None;
            }
            self.pending_package_downloads.push((index, download));
        }
        // A stored configuration awaiting application goes to the process adapter; its
        // ConfigApplied event closes the APPLYING → APPLIED/FAILED lifecycle. The self-Agent's
        // goes to the Engine's pending slot instead (assigned after `agent`'s borrow ends): its
        // configuration is the Supervisor set, which the transport applies through
        // [`crate::reconfigure`] (CLT-supervisor-set-and-log-level).
        let mut self_config = None;
        if let Some(config) = agent.state.take_pending_apply() {
            if index == SELF_AGENT_INDEX && !agent.state.is_managed() {
                self_config = Some(config);
            } else {
                match &agent.commands {
                    Some(commands) => {
                        // The apply's trace (CLT-client-measures). It opens where the configuration
                        // is handed over and closes in the adapter, once the Managed Process is
                        // back up: the hand-over is the start of the operation, not the whole of
                        // it, and the phases worth timing — the stop, the restart, the health gate
                        // — all happen on the other side of this channel.
                        let span = tracing::info_span!(
                            "config.apply",
                            agent = %uid,
                            hash = %hex::encode(&config.config_hash),
                            otel.status_code = tracing::field::Empty,
                            otel.status_description = tracing::field::Empty,
                        );
                        let hash = config.config_hash.clone();
                        if let Err(e) = commands.try_send(ProcessCommand::ApplyConfig {
                            config,
                            span: span.clone(),
                        }) {
                            let error = "the supervisor is not accepting commands";
                            warn!(agent = %uid, error = %e, "cannot hand the configuration to the supervisor");
                            crate::observability::span::failed(&span, error);
                            agent.state.config_applied(hash, Err(error.to_string()));
                            agent.owes_report = true;
                        }
                    }
                    None => {
                        warn!(agent = %uid, "a configuration is pending but no process adapter exists")
                    }
                }
            }
        }
        // A Server-commanded restart goes the same way: handed over it is executing, and the
        // adapter's answer ends it; one that cannot be handed over has failed.
        if agent.state.take_pending_restart() {
            let handed = match &agent.commands {
                Some(commands) => commands.try_send(ProcessCommand::Restart).map_err(|e| {
                    warn!(agent = %uid, error = %e, "cannot hand the restart to the supervisor");
                    "the supervisor is not accepting commands".to_string()
                }),
                None => {
                    warn!(agent = %uid, "a restart is pending but no process adapter exists");
                    Err("no process adapter exists".to_string())
                }
            };
            agent.state.restart_handed(handed);
            agent.owes_report = true;
        }
        // An uninstall goes to the process adapter too; one that cannot be handed over has failed
        // (PKG-uninstall-explicit-until-put-back §13).
        if handled.package_removal {
            let handed = match &agent.commands {
                Some(commands) => commands.try_send(ProcessCommand::RemovePackage).map_err(|e| {
                    warn!(agent = %uid, error = %e, "cannot hand the uninstall to the supervisor");
                    "the supervisor is not accepting commands".to_string()
                }),
                None => Err("no process adapter exists".to_string()),
            };
            if let Err(error) = handed {
                agent.state.package_removed(Err(error));
                agent.owes_report = true;
            }
        }
        if let Some(config) = self_config {
            self.pending_self_config = Some(config);
        }
        handled
    }

    /// The self-Agent's received configuration, taken exactly once for the Supervisor-set apply
    /// (CLT-supervisor-set-and-log-level).
    pub fn take_self_config(&mut self) -> Option<AgentRemoteConfig> {
        self.pending_self_config.take()
    }

    /// Closes the self-Agent's `APPLYING` → `APPLIED`/`FAILED` lifecycle
    /// (CLT-supervisor-set-and-log-level): the verdict of the Supervisor-set apply, where a Managed
    /// Process's `ConfigApplied` event would stand.
    pub fn self_config_applied(&mut self, hash: Vec<u8>, result: Result<(), String>) {
        let Some(agent) = self.agents.get_mut(SELF_AGENT_INDEX) else {
            return;
        };
        agent.state.config_applied(hash, result);
        agent.owes_report = true;
    }

    /// Refreshes what the self-Agent reports as its effective configuration — the (redacted)
    /// text of `supervisor.toml`, which an applied Supervisor set just rewrote
    /// (CLT-supervisor-set-and-log-level).
    pub fn set_self_effective_config(&mut self, source: String) {
        let Some(agent) = self.agents.get_mut(SELF_AGENT_INDEX) else {
            return;
        };
        agent
            .state
            .set_process_effective_config(hivevm_opamp::proto::EffectiveConfig {
                config_map: Some(hivevm_opamp::proto::AgentConfigMap {
                    config_map: std::collections::HashMap::from([(
                        "supervisor.toml".to_string(),
                        hivevm_opamp::proto::AgentConfigObject {
                            role: String::new(),
                            body: source.into_bytes(),
                            content_type: String::new(),
                        },
                    )]),
                }),
            });
        agent.owes_report = true;
    }

    /// The `[[supervisor]]` block name behind the Agent at `index` — `None` for the self-Agent.
    /// What package staging is keyed by (CLT-plugins-act-through-the-core): an Engine index stops
    /// naming a block position once the Agent set has changed at runtime.
    pub fn block_name(&self, index: usize) -> Option<&str> {
        self.agents.get(index)?.block_name.as_deref()
    }

    /// The index the next added Agent will occupy — what its adapter's [`EventSender`] and its
    /// package routing are keyed by.
    #[must_use]
    pub fn next_index(&self) -> usize {
        self.agents.len()
    }

    /// The sending side of the shared event channel, for starting a Supervisor at runtime
    /// (CLT-plugins-act-through-the-core) — its Endpoint and adapter each get a tagged sender into
    /// it.
    #[must_use]
    pub fn events_handle(&self) -> mpsc::Sender<(usize, ProcessEvent)> {
        self.event_tx.clone()
    }

    /// Adds a freshly started Supervisor's Agent (CLT-plugins-act-through-the-core). It introduces
    /// itself with a full snapshot on the next flush — a fresh state's first report is a full one.
    pub fn add_supervisor(&mut self, agent: EngineAgent) {
        let mut agent = SupervisedAgent::live(agent);
        if let Some(floors) = &self.floors {
            agent.state.set_floors(floors.clone());
        }
        if let Some(audit) = &self.audit {
            agent.state.set_audit(audit.clone());
        }
        agent.owes_report = true;
        self.agents.push(agent);
        self.refresh_sampling();
    }

    /// Retires the Agents whose `[[supervisor]]` blocks left the set
    /// (CLT-supervisor-set-and-log-level): each one's adapter stops the Managed Process within the
    /// stop budget, its Endpoint releases the port, the adapter's exit is awaited, and the goodbyes
    /// to send are returned. The slots stay (see [`SupervisedAgent::retired`]); unnamed Agents run
    /// on untouched.
    ///
    /// A name in `uninstalling` is leaving the set *for good* (CLT-supervisor-set-and-log-level):
    /// its adapter is told to uninstall — stop, undo what installing it did, answer — before the
    /// caller purges its directory (CLT-supervisor-set-and-log-level). A name only in `names`
    /// merely changed: it is stopped, restarts under its name, and keeps what it installed. The
    /// adapter's own stop budget bounds either path; an uninstall that cannot be delivered falls
    /// back to the plain stop.
    pub async fn retire_supervisors(
        &mut self,
        names: &[String],
        uninstalling: &[String],
    ) -> Vec<AgentToServer> {
        let mut goodbyes = Vec::new();
        for index in 0..self.agents.len() {
            let agent = &mut self.agents[index];
            if agent.retired
                || !agent
                    .block_name
                    .as_ref()
                    .is_some_and(|name| names.contains(name))
            {
                continue;
            }
            let uninstall = agent
                .block_name
                .as_ref()
                .is_some_and(|name| uninstalling.contains(name));
            let commands = agent.commands.take();
            let told_to_uninstall = uninstall
                && commands
                    .as_ref()
                    .is_some_and(|commands| commands.try_send(ProcessCommand::Uninstall).is_ok());
            // A plainly stopped adapter exits on its fired shutdown; one told to uninstall
            // exits on the command itself, and its Endpoint's stop follows below.
            if !told_to_uninstall {
                if let Some(stop) = agent.stop.take() {
                    let _ = stop.send(true);
                }
            }
            if let Some(commands) = commands {
                // The channel closing is how the adapter's exit — and, for an uninstall, its
                // answered outcome — is observed.
                self.drain_events_until_closed(&commands).await;
            }
            let agent = &mut self.agents[index];
            if let Some(stop) = agent.stop.take() {
                let _ = stop.send(true);
            }
            agent.retired = true;
            agent.installing = false;
            goodbyes.push(agent.state.disconnect_message());
        }
        // A retired Supervisor installs nothing more, so a held self-update may proceed
        // (CLT-self-update-one-lifecycle §11). Nor does it hold a commit any longer
        // (CLT-self-update-one-lifecycle §27).
        self.name_held_wait();
        self.commit_when_supervisors_back();
        self.refresh_sampling();
        goodbyes
    }

    /// The connection's final messages: one `agent_disconnect` per Agent, as the Baseline
    /// requires of the last message each Agent sends. A retired Agent already said its own.
    pub fn disconnect_messages(&mut self) -> Vec<AgentToServer> {
        self.agents
            .iter_mut()
            .filter(|agent| !agent.retired)
            .map(|agent| agent.state.disconnect_message())
            .collect()
    }

    /// Resolves when a Managed Process changed some Agent's state, so the transport can push a
    /// report without waiting for a poll. With no adapters (the self-Agent) it never resolves.
    /// The delay of a retry passing changes the Client Agent's report too
    /// (CLT-self-update-one-lifecycle §44).
    pub async fn changed(&mut self) {
        let event = tokio::select! {
            event = self.events.recv() => event,
            () = self.self_update.retry_due() => {
                self.withdraw_echo();
                return;
            }
        };
        match event {
            Some((index, event)) => self.absorb(index, event),
            // Every sender is gone — nothing will ever change again; don't spin.
            None => std::future::pending().await,
        }
    }

    /// Hands on what was measured of the Agent at `index` with the names it has now, for the
    /// sampler to record (CLT-client-measures §15). It owes the Server nothing. The adapters
    /// measure restarts and applies; the transport measures a package download
    /// (CLT-client-measures §20).
    pub fn measure(&mut self, index: usize, measure: Measure) {
        let Some(agent) = self.agents.get(index).filter(|agent| !agent.retired) else {
            return;
        };
        let measured = Measured {
            uid: agent.state.uid().to_string(),
            instance_name: agent.state.instance_name().to_string(),
            service_name: agent.state.service_name().to_string(),
            measure,
        };
        if let Ok(mut queue) = self.measured.lock() {
            if queue.len() >= MEASURED_HELD {
                queue.pop_front();
            }
            queue.push_back(measured);
        }
    }

    /// Folds one process event into the owning Agent and marks it as owing a report.
    fn absorb(&mut self, index: usize, event: ProcessEvent) {
        // Set when the event moved a pid: the shared sampling view is refreshed after the
        // borrow of `agent` ends, since refreshing reads every Agent.
        let mut refresh = false;
        // Set when the event moved a health, for the same reason.
        let mut commit = false;
        let Some(agent) = self.agents.get_mut(index) else {
            warn!(index, "dropping an event for an unknown agent");
            return;
        };

        // A retired Agent's adapter may still flush its last events (its process going down);
        // they are nobody's news — the goodbye already went out (CLT-plugins-act-through-the-core).
        if agent.retired {
            return;
        }
        match event {
            // A measure is the Client's own, not the Agent's: it is handed on with the names the
            // Agent has now and owes the Server nothing (CLT-client-measures §15).
            ProcessEvent::Measured(measure) => {
                self.measure(index, measure);
                return;
            }
            ProcessEvent::Description(description) => {
                agent.state.set_process_description(description);
            }
            ProcessEvent::Pid(pid) => {
                agent.state.set_process_pid(pid);
                refresh = true;
            }
            ProcessEvent::Health(health) => {
                agent.state.set_process_health(health);
                // A named Supervisor healthy again may be the last fact a commit waits for
                // (CLT-self-update-one-lifecycle §27).
                commit = true;
            }
            ProcessEvent::EffectiveConfig(config) => {
                agent.state.set_process_effective_config(config);
            }
            ProcessEvent::AvailableComponents(components) => {
                agent.state.set_available_components(components);
            }
            ProcessEvent::ConfigApplied { hash, result } => {
                agent.state.config_applied(hash, result);
            }
            ProcessEvent::PackageApplied { hash, result } => {
                agent.state.package_applied(hash, result);
                agent.installing = false;
            }
            ProcessEvent::PackageRemoved { result } => {
                agent.state.package_removed(result);
            }
            ProcessEvent::Restarted { result } => {
                if !agent.state.restart_answered(result) {
                    return;
                }
            }
            // The adapter's last word before retirement (CLT-plugins-act-through-the-core). The
            // goodbye carries no status, so the outcome is the operator's to read here — an `Err`
            // names what the kind could not undo, which nothing else will ever mention again.
            ProcessEvent::Uninstalled { result } => {
                let name = agent.block_name.as_deref().unwrap_or("?");
                match result {
                    Ok(()) => info!(supervisor = %name, "supervisor uninstalled"),
                    Err(e) => warn!(
                        supervisor = %name,
                        error = %e,
                        "the retired supervisor could not undo its installation"
                    ),
                }
            }
        }
        agent.owes_report = true;
        // The outcome of an install or an apply may be the last one a held self-update waits for
        // (CLT-self-update-one-lifecycle §11); it
        // installs after the next reply.
        self.name_held_wait();
        if refresh {
            self.refresh_sampling();
        }
        if commit {
            self.commit_when_supervisors_back();
        }
    }

    /// Stops all Managed Processes — each adapter honours `Shutdown` within its stop budget —
    /// before the goodbyes go out.
    pub async fn shutdown_processes(&mut self) {
        // What the stop drains is no fact about this version on probation: a Supervisor whose
        // command handle the stop took would count as gone from the set, and so would every one
        // the marker names (CLT-self-update-one-lifecycle §27).
        self.self_update.stop();
        let mut stopping = Vec::new();
        for agent in &mut self.agents {
            // The Supervisor's own shutdown fires alongside the command, so its Endpoint task
            // winds down with its adapter rather than with this process
            // (CLT-plugins-act-through-the-core).
            if let Some(stop) = agent.stop.take() {
                let _ = stop.send(true);
            }
            if let Some(commands) = agent.commands.take() {
                let _ = commands.send(ProcessCommand::Shutdown).await;
                stopping.push(commands);
            }
        }
        // Each adapter drops its command receiver once its process is down; awaiting that — while
        // draining events, which a stopping adapter may still be flushing — is what puts the
        // goodbyes after the processes, not beside them. (The Engine itself holds an event sender
        // for runtime-started Supervisors, so "the channel closed" cannot stand in for "every
        // adapter exited".)
        for commands in stopping {
            self.drain_events_until_closed(&commands).await;
        }
    }

    /// Absorbs process events until `commands`' receiving side — the adapter task — is gone.
    ///
    /// An event waiting is absorbed before the close is taken, and what is buffered when it is
    /// taken is absorbed too: an adapter sends its last event, the uninstall's answer among them,
    /// and then drops its receiver, and an answer taken after the Agent retired would be dropped,
    /// with the warning an `Err` owes the operator (CLT-plugins-act-through-the-core §9).
    async fn drain_events_until_closed(&mut self, commands: &mpsc::Sender<ProcessCommand>) {
        let closed = commands.closed();
        tokio::pin!(closed);
        loop {
            tokio::select! {
                biased;
                event = self.events.recv() => match event {
                    Some((index, event)) => self.absorb(index, event),
                    None => return,
                },
                () = &mut closed => {
                    while let Ok((index, event)) = self.events.try_recv() {
                        self.absorb(index, event);
                    }
                    return;
                }
            }
        }
    }
}

/// An Engine whose Client Agent takes self-updates beside Supervisors that take packages, for the
/// tests of CLT-self-update-one-lifecycle here and in the transport.
#[cfg(test)]
pub(crate) mod updating {
    use super::*;
    use crate::platform::storage::Storage;

    /// A `SelfUpdater` that stages every offer and counts the installs it was asked for.
    pub(crate) struct CountingUpdater(Arc<std::sync::atomic::AtomicUsize>);

    impl crate::packages::update::SelfUpdater for CountingUpdater {
        fn install(
            &self,
            staged: &std::path::Path,
            _: &str,
            _: &[u8],
            _: &[u8],
            _: &[String],
        ) -> Result<SelfInstall, String> {
            let _ = std::fs::remove_file(staged);
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(SelfInstall::Staged)
        }
        fn named_supervisors(&self) -> &[String] {
            &[]
        }
        fn probation_deadline(&self) -> Option<String> {
            None
        }
        fn commit_probation(&mut self) {}
        fn record_probation(&mut self, _: bool, _: &[String]) {}
        fn roll_back_probation(&mut self) {}
        fn discard(&self, staged: &std::path::Path) {
            let _ = std::fs::remove_file(staged);
        }
        fn spend_retry(&mut self) -> bool {
            true
        }
        fn offered(&mut self, _: &[u8]) {}
        fn record_echo(&mut self, _: &[u8]) {}
    }

    /// The Client's own Agent, taking self-updates, beside `supervisors` Supervisors that take
    /// packages, each offered one; and the receiving ends of the Supervisors' commands and the
    /// self-update's install count (CLT-self-update-one-lifecycle).
    pub(crate) struct Updating {
        pub(crate) engine: Engine,
        pub(crate) commands: Vec<mpsc::Receiver<ProcessCommand>>,
        pub(crate) installs: Arc<std::sync::atomic::AtomicUsize>,
        pub(crate) dir: tempfile::TempDir,
    }

    pub(crate) fn updating(supervisors: usize) -> Updating {
        let installs = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counting = CountingUpdater(installs.clone());
        let mut updating = updating_armed(supervisors, |engine| {
            engine.arm_self_update(counting);
        });
        updating.installs = installs;
        updating
    }

    /// [`updating`], with the self-update armed by `arm` before the Server first replies, as a
    /// run arms it and watches a probation (CLT-self-update-one-lifecycle).
    /// `installs` counts nothing here.
    pub(crate) fn updating_armed(supervisors: usize, arm: impl FnOnce(&mut Engine)) -> Updating {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut own = AgentState::new(
            "client".to_string(),
            Storage::new(dir.path().join("client")).expect("storage"),
            crate::platform::host::SystemHost,
        )
        .expect("agent");
        own.accept_packages_named(crate::supervisor::agent::CLIENT_AGENT_TYPE.to_string());
        let mut agents = vec![EngineAgent {
            state: own,
            commands: None,
            stop: None,
            block_name: None,
        }];
        let mut commands = Vec::new();
        for n in 0..supervisors {
            let name = format!("otelcol-{n}");
            let mut state = AgentState::supervised(
                name.clone(),
                "otelcol".to_string(),
                Storage::new(dir.path().join(&name)).expect("storage"),
                crate::platform::host::SystemHost,
            )
            .expect("agent");
            state.accept_packages();
            let (tx, rx) = mpsc::channel(8);
            commands.push(rx);
            agents.push(EngineAgent {
                state,
                commands: Some(tx),
                stop: None,
                block_name: Some(name),
            });
        }
        let (event_tx, events) = mpsc::channel(8);
        let mut engine = Engine::with_processes(agents, events, event_tx);
        arm(&mut engine);
        let uids: Vec<_> = engine
            .poll_reports()
            .into_iter()
            .map(|report| report.instance_uid)
            .collect();
        for (index, uid) in uids.into_iter().enumerate() {
            let name = if index == SELF_AGENT_INDEX {
                crate::supervisor::agent::CLIENT_AGENT_TYPE
            } else {
                "otelcol"
            };
            engine.handle(&ServerToAgent {
                instance_uid: uid,
                packages_available: Some(hivevm_opamp::proto::PackagesAvailable {
                    packages: [(
                        name.to_string(),
                        hivevm_opamp::proto::PackageAvailable {
                            version: "2.0.0".to_string(),
                            file: Some(hivevm_opamp::proto::DownloadableFile {
                                download_url: "https://example.invalid/a".to_string(),
                                content_hash: vec![1; 32],
                                signature: vec![2; 64],
                                ..Default::default()
                            }),
                            hash: format!("pkg-{index}").into_bytes(),
                            ..Default::default()
                        },
                    )]
                    .into(),
                    all_packages_hash: format!("agg-{index}").into_bytes(),
                }),
                ..Default::default()
            });
        }
        let _ = engine.take_package_downloads();
        Updating {
            engine,
            commands,
            installs: Arc::default(),
            dir,
        }
    }

    impl Updating {
        /// A verified artifact for the Agent at `index`, as the transport hands it on.
        pub(crate) fn verified(&mut self, index: usize) -> std::path::PathBuf {
            let staged = self.dir.path().join(format!("{index}.staged"));
            std::fs::write(&staged, b"bytes").expect("staged");
            self.engine.apply_package(
                index,
                staged.clone(),
                "2.0.0".to_string(),
                format!("pkg-{index}").into_bytes(),
                &tracing::Span::none(),
            );
            staged
        }

        /// The Supervisor at `index` reports its install's outcome.
        pub(crate) fn installed(&mut self, index: usize) {
            self.engine.absorb(
                index,
                ProcessEvent::PackageApplied {
                    hash: format!("pkg-{index}").into_bytes(),
                    result: Ok("2.0.0".to_string()),
                },
            );
        }

        /// The Server offers the Supervisor at `index` a configuration, which it starts to apply
        /// (CLT-self-update-one-lifecycle).
        pub(crate) fn applying(&mut self, index: usize) {
            let uid = self.engine.agents[index].state.uid().as_bytes().to_vec();
            self.engine.handle(&ServerToAgent {
                instance_uid: uid,
                remote_config: Some(hivevm_opamp::proto::AgentRemoteConfig {
                    config: Some(hivevm_opamp::proto::AgentConfigMap {
                        config_map: [(
                            String::new(),
                            hivevm_opamp::proto::AgentConfigObject {
                                body: b"receivers: {}".to_vec(),
                                ..Default::default()
                            },
                        )]
                        .into(),
                    }),
                    config_hash: format!("cfg-{index}").into_bytes(),
                }),
                ..Default::default()
            });
        }

        /// The Supervisor at `index` reports its apply's outcome.
        pub(crate) fn applied(&mut self, index: usize, result: Result<(), String>) {
            self.engine.absorb(
                index,
                ProcessEvent::ConfigApplied {
                    hash: format!("cfg-{index}").into_bytes(),
                    result,
                },
            );
        }

        pub(crate) fn installs(&self) -> usize {
            self.installs.load(std::sync::atomic::Ordering::SeqCst)
        }

        /// What the Client's own Agent says about its self-update now.
        pub(crate) fn own_status(&mut self) -> hivevm_opamp::proto::PackageStatus {
            self.engine
                .poll_reports()
                .into_iter()
                .next()
                .and_then(|report| report.package_statuses)
                .and_then(|statuses| {
                    statuses
                        .packages
                        .get(crate::supervisor::agent::CLIENT_AGENT_TYPE)
                        .cloned()
                })
                .expect("the self-update's status")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::updating::updating;
    use super::*;
    use crate::platform::storage::Storage;
    use hivevm_opamp::proto::ServerToAgentFlags;

    /// A self-update verified while a Supervisor installs is not installed, and the Client's own
    /// Agent stays `Installing`, naming the Supervisor it waits for
    /// (CLT-self-update-one-lifecycle §7, §10).
    /// Verifies: CLT-self-update-one-lifecycle
    #[test]
    fn a_self_update_waits_for_an_installing_supervisor_and_names_it() {
        let mut updating = updating(1);
        updating.verified(1);
        assert!(
            updating.commands[0].try_recv().is_ok(),
            "the Supervisor's package was handed over"
        );
        let staged = updating.verified(SELF_AGENT_INDEX);
        assert_eq!(updating.installs(), 0, "held");
        updating.engine.install_held_self_update();
        assert_eq!(updating.installs(), 0, "still held after a reply");
        assert!(staged.exists(), "the held artifact is kept");
        assert!(!updating.engine.restart_for_update());
        let status = updating.own_status();
        assert_eq!(
            status.status,
            hivevm_opamp::proto::PackageStatusEnum::Installing as i32
        );
        assert_eq!(status.error_message, "waiting for the install of otelcol-0");
    }

    /// A Supervisor whose adapter ended without reporting its install's outcome holds no
    /// self-update: the next reply installs it (CLT-self-update-one-lifecycle §7).
    /// Verifies: CLT-self-update-one-lifecycle
    #[test]
    fn a_supervisor_whose_adapter_ended_holds_no_self_update() {
        let mut updating = updating(1);
        updating.verified(1);
        updating.verified(SELF_AGENT_INDEX);
        updating.engine.install_held_self_update();
        assert_eq!(updating.installs(), 0, "held while the adapter runs");

        // The adapter is gone: its command channel closes, and no outcome will come.
        drop(updating.commands.remove(0));
        updating.engine.install_held_self_update();
        assert_eq!(updating.installs(), 1);
        assert!(updating.engine.restart_for_update());
    }

    /// The held self-update waits for every installing Supervisor, and installs after the reply
    /// that follows the last outcome (CLT-self-update-one-lifecycle §11).
    /// Verifies: CLT-self-update-one-lifecycle
    #[test]
    fn the_last_supervisor_outcome_releases_a_held_self_update() {
        let mut updating = updating(2);
        updating.verified(1);
        updating.verified(2);
        updating.verified(SELF_AGENT_INDEX);

        updating.installed(1);
        updating.engine.install_held_self_update();
        assert_eq!(updating.installs(), 0, "one Supervisor still installs");
        assert_eq!(
            updating.own_status().error_message,
            "waiting for the install of otelcol-1"
        );

        updating.installed(2);
        assert_eq!(
            updating.installs(),
            0,
            "an outcome installs nothing between replies"
        );
        assert_eq!(
            updating.own_status().error_message,
            "",
            "nothing named any more"
        );
        updating.engine.install_held_self_update();
        assert_eq!(updating.installs(), 1);
        assert!(updating.engine.restart_for_update());
    }

    /// Once a self-update is staged, no Supervisor receives a package: its artifact is deleted and
    /// no outcome is reported (CLT-self-update-one-lifecycle §15).
    /// Verifies: CLT-self-update-one-lifecycle
    #[test]
    fn a_staged_self_update_hands_no_package_to_a_supervisor() {
        let mut updating = updating(1);
        updating.verified(SELF_AGENT_INDEX);
        assert_eq!(
            updating.installs(),
            1,
            "nothing installing: installed at once"
        );
        assert!(updating.engine.restart_for_update());

        let staged = updating.verified(1);
        assert!(
            updating.commands[0].try_recv().is_err(),
            "nothing handed over"
        );
        assert!(!staged.exists(), "the artifact is deleted");
        let terminal = updating
            .engine
            .poll_reports()
            .get(1)
            .and_then(|report| report.package_statuses.clone())
            .and_then(|statuses| statuses.packages.get("otelcol").cloned())
            .is_some_and(|status| {
                status.status == hivevm_opamp::proto::PackageStatusEnum::Installed as i32
                    || status.status == hivevm_opamp::proto::PackageStatusEnum::InstallFailed as i32
            });
        assert!(!terminal, "no outcome is reported for it");
    }

    /// A run that ends while a self-update is held installs nothing and leaves no artifact
    /// (CLT-self-update-one-lifecycle §16).
    /// Verifies: CLT-self-update-one-lifecycle
    #[test]
    fn a_run_ending_with_a_held_self_update_installs_nothing() {
        let mut updating = updating(1);
        updating.verified(1);
        let staged = updating.verified(SELF_AGENT_INDEX);
        assert!(staged.exists());
        let installs = updating.installs.clone();
        drop(updating.engine);
        assert!(
            !staged.exists(),
            "the held artifact is deleted with the run"
        );
        assert_eq!(installs.load(std::sync::atomic::Ordering::SeqCst), 0);
    }

    /// The Supervisor of `updating` at index 1 is offered a set without its package while its
    /// download runs, and the download then ends. Returns the artifact, staged where the transport
    /// stages it, once the Engine has taken it.
    fn withdrawn_download(updating: &mut super::updating::Updating) -> std::path::PathBuf {
        let uid = updating.engine.agents[1].state.uid().as_bytes().to_vec();
        let handled = updating.engine.handle(&ServerToAgent {
            instance_uid: uid,
            packages_available: Some(hivevm_opamp::proto::PackagesAvailable {
                packages: Default::default(),
                all_packages_hash: b"agg-removed".to_vec(),
            }),
            ..Default::default()
        });
        assert!(handled.package_removal, "the uninstall began");
        assert!(
            matches!(
                updating.commands[0].try_recv(),
                Ok(ProcessCommand::RemovePackage)
            ),
            "the uninstall was handed to the Supervisor"
        );
        let packages = updating.dir.path().join("otelcol-0").join("packages");
        std::fs::create_dir_all(&packages).expect("packages");
        let staged = packages.join("otelcol.staged");
        std::fs::write(&staged, b"bytes").expect("staged");
        updating.engine.apply_package(
            1,
            staged.clone(),
            "2.0.0".to_string(),
            b"pkg-1".to_vec(),
            &tracing::Span::none(),
        );
        assert!(
            updating.commands[0].try_recv().is_err(),
            "nothing is installed"
        );
        staged
    }

    /// A download an uninstall withdrew installs nothing and leaves no artifact on a Client
    /// whose self-update is not armed (PKG-uninstall-explicit-until-put-back §12).
    /// Verifies: PKG-uninstall-explicit-until-put-back
    #[test]
    fn a_withdrawn_download_is_deleted_where_no_self_update_is_armed() {
        let mut updating = super::updating::updating_armed(1, |_| {});
        let staged = withdrawn_download(&mut updating);
        assert!(!staged.exists(), "the withdrawn artifact is deleted");
    }

    /// The same withdrawal on a Client whose self-update is armed deletes the artifact too
    /// (PKG-uninstall-explicit-until-put-back §12).
    /// Verifies: PKG-uninstall-explicit-until-put-back
    #[test]
    fn a_withdrawn_download_is_deleted_where_self_update_is_armed() {
        let mut updating = updating(1);
        let staged = withdrawn_download(&mut updating);
        assert!(!staged.exists(), "the withdrawn artifact is deleted");
        assert_eq!(updating.installs(), 0, "no self-update installed it");
    }

    /// A self-update verified while a Supervisor applies a configuration is not installed, and the
    /// Client's own Agent stays `Installing`, naming the apply it waits for
    /// (CLT-self-update-one-lifecycle §8, §10).
    /// Verifies: CLT-self-update-one-lifecycle
    #[test]
    fn a_self_update_waits_for_an_applying_supervisor_and_names_it() {
        let mut updating = updating(1);
        updating.applying(1);
        assert!(
            matches!(
                updating.commands[0].try_recv(),
                Ok(ProcessCommand::ApplyConfig { .. })
            ),
            "the configuration was handed over"
        );
        let staged = updating.verified(SELF_AGENT_INDEX);
        assert_eq!(updating.installs(), 0, "held");
        updating.engine.install_held_self_update();
        assert_eq!(updating.installs(), 0, "still held after a reply");
        assert!(staged.exists(), "the held artifact is kept");
        assert!(!updating.engine.restart_for_update());
        let status = updating.own_status();
        assert_eq!(
            status.status,
            hivevm_opamp::proto::PackageStatusEnum::Installing as i32
        );
        assert_eq!(status.error_message, "waiting for the apply of otelcol-0");
    }

    /// A Supervisor whose adapter ended while its configuration is applying holds no self-update,
    /// and neither does a retired one: the next reply installs it
    /// (CLT-self-update-one-lifecycle §8).
    /// Verifies: CLT-self-update-one-lifecycle
    #[tokio::test]
    async fn a_supervisor_whose_adapter_ended_holds_no_self_update_while_applying() {
        let mut updating = updating(2);
        updating.applying(1);
        updating.applying(2);
        updating.verified(SELF_AGENT_INDEX);
        updating.engine.install_held_self_update();
        assert_eq!(updating.installs(), 0, "held while the adapters run");

        // One adapter is gone: its command channel closes, and no outcome will come.
        drop(updating.commands.remove(0));
        updating.engine.install_held_self_update();
        assert_eq!(updating.installs(), 0, "the other still applies");
        assert_eq!(
            updating.own_status().error_message,
            "waiting for the apply of otelcol-1"
        );

        // The other is retired by a Supervisor-set change, its adapter exiting with it; its apply
        // never reports either.
        drop(updating.commands.remove(0));
        updating
            .engine
            .retire_supervisors(&["otelcol-1".to_string()], &[])
            .await;
        updating.engine.install_held_self_update();
        assert_eq!(updating.installs(), 1);
        assert!(updating.engine.restart_for_update());
    }

    /// The held self-update waits for every applying Supervisor; the last outcome, applied or
    /// failed, stops the wait, and the next reply installs it (CLT-self-update-one-lifecycle §11).
    /// Verifies: CLT-self-update-one-lifecycle
    #[test]
    fn the_last_apply_outcome_releases_a_held_self_update() {
        let mut updating = updating(2);
        updating.applying(1);
        updating.verified(SELF_AGENT_INDEX);
        // A configuration that arrives while the self-update is held is applied, and waited for.
        updating.applying(2);
        assert!(
            matches!(
                updating.commands[1].try_recv(),
                Ok(ProcessCommand::ApplyConfig { .. })
            ),
            "the later configuration was handed over"
        );

        updating.applied(1, Ok(()));
        updating.engine.install_held_self_update();
        assert_eq!(updating.installs(), 0, "one Supervisor still applies");
        assert_eq!(
            updating.own_status().error_message,
            "waiting for the apply of otelcol-1"
        );

        updating.applied(2, Err("the process did not come up".to_string()));
        assert_eq!(
            updating.installs(),
            0,
            "an outcome installs nothing between replies"
        );
        assert_eq!(
            updating.own_status().error_message,
            "",
            "nothing named any more"
        );
        updating.engine.install_held_self_update();
        assert_eq!(updating.installs(), 1);
        assert!(updating.engine.restart_for_update());
    }

    /// A Supervisor that both installs and applies is named for its install
    /// (CLT-self-update-one-lifecycle §10).
    /// Verifies: CLT-self-update-one-lifecycle
    #[test]
    fn an_install_is_named_before_an_apply() {
        let mut updating = updating(1);
        updating.applying(1);
        updating.verified(1);
        updating.verified(SELF_AGENT_INDEX);
        assert_eq!(
            updating.own_status().error_message,
            "waiting for the install of otelcol-0"
        );

        updating.installed(1);
        assert_eq!(
            updating.own_status().error_message,
            "waiting for the apply of otelcol-0",
            "the apply is named once the install is done"
        );
        assert_eq!(updating.installs(), 0);
    }

    /// A `SelfUpdater` of a version on probation whose marker names `named`: it counts the
    /// commits and the rollbacks, and records the Supervisors an install named healthy
    /// (CLT-self-update-one-lifecycle).
    struct OnProbation {
        named: Vec<String>,
        healthy: Arc<Mutex<Vec<String>>>,
        installs: Arc<std::sync::atomic::AtomicUsize>,
        commits: Arc<std::sync::atomic::AtomicUsize>,
        rollbacks: Arc<std::sync::atomic::AtomicUsize>,
        recorded: Recorded,
    }

    /// The deadline an [`OnProbation`] updater gives its version on probation.
    const PROBATION_DEADLINE: &str = "2026-12-01T10:30:00Z";

    /// What an [`OnProbation`] updater last recorded: whether the Server replied, and the
    /// Supervisors down.
    type Recorded = Arc<Mutex<Option<(bool, Vec<String>)>>>;

    impl crate::packages::update::SelfUpdater for OnProbation {
        fn install(
            &self,
            staged: &std::path::Path,
            _: &str,
            _: &[u8],
            _: &[u8],
            healthy: &[String],
        ) -> Result<SelfInstall, String> {
            let _ = std::fs::remove_file(staged);
            *self.healthy.lock().expect("healthy") = healthy.to_vec();
            self.installs
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(SelfInstall::Staged)
        }
        fn named_supervisors(&self) -> &[String] {
            &self.named
        }
        fn probation_deadline(&self) -> Option<String> {
            Some(PROBATION_DEADLINE.to_string())
        }
        fn commit_probation(&mut self) {
            self.commits
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
        fn record_probation(&mut self, replied: bool, unhealthy: &[String]) {
            *self.recorded.lock().expect("recorded") = Some((replied, unhealthy.to_vec()));
        }
        fn roll_back_probation(&mut self) {
            self.rollbacks
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
        fn discard(&self, staged: &std::path::Path) {
            let _ = std::fs::remove_file(staged);
        }
        fn spend_retry(&mut self) -> bool {
            true
        }
        fn offered(&mut self, _: &[u8]) {}
        fn record_echo(&mut self, _: &[u8]) {}
    }

    /// The Engine and the counters of an [`OnProbation`] updater.
    struct Probation {
        engine: Engine,
        healthy: Arc<Mutex<Vec<String>>>,
        commits: Arc<std::sync::atomic::AtomicUsize>,
        rollbacks: Arc<std::sync::atomic::AtomicUsize>,
        recorded: Recorded,
        commands: Vec<mpsc::Receiver<ProcessCommand>>,
        dir: tempfile::TempDir,
    }

    impl Probation {
        fn commits(&self) -> usize {
            self.commits.load(std::sync::atomic::Ordering::SeqCst)
        }

        /// The Supervisor `otelcol-<n>` reports `healthy`.
        fn health(&mut self, n: usize, healthy: bool) {
            self.engine.absorb(
                n + 1,
                ProcessEvent::Health(hivevm_opamp::proto::ComponentHealth {
                    healthy,
                    ..Default::default()
                }),
            );
        }

        /// The Server replies to the Client's own Agent.
        fn reply(&mut self) {
            let uid = self.engine.agents[SELF_AGENT_INDEX]
                .state
                .uid()
                .as_bytes()
                .to_vec();
            self.engine.handle(&ServerToAgent {
                instance_uid: uid,
                ..Default::default()
            });
        }
    }

    /// The Client's own Agent beside the Supervisors `otelcol-0` to `otelcol-<supervisors - 1>`,
    /// none healthy yet, armed with an updater whose marker names `named`.
    fn on_probation(supervisors: usize, named: &[&str]) -> Probation {
        let dir = tempfile::tempdir().expect("tempdir");
        let own = AgentState::new(
            "client".to_string(),
            Storage::new(dir.path().join("client")).expect("storage"),
            crate::platform::host::SystemHost,
        )
        .expect("agent");
        let mut agents = vec![EngineAgent {
            state: own,
            commands: None,
            stop: None,
            block_name: None,
        }];
        let mut commands = Vec::new();
        for n in 0..supervisors {
            let name = format!("otelcol-{n}");
            let state = AgentState::supervised(
                name.clone(),
                "otelcol".to_string(),
                Storage::new(dir.path().join(&name)).expect("storage"),
                crate::platform::host::SystemHost,
            )
            .expect("agent");
            let (tx, rx) = mpsc::channel(8);
            commands.push(rx);
            agents.push(EngineAgent {
                state,
                commands: Some(tx),
                stop: None,
                block_name: Some(name),
            });
        }
        let (event_tx, events) = mpsc::channel(8);
        let mut engine = Engine::with_processes(agents, events, event_tx);
        let healthy = Arc::new(Mutex::new(Vec::new()));
        let commits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let rollbacks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let recorded = Recorded::default();
        engine.arm_self_update(OnProbation {
            named: named.iter().map(ToString::to_string).collect(),
            healthy: healthy.clone(),
            installs: Arc::default(),
            commits: commits.clone(),
            rollbacks: rollbacks.clone(),
            recorded: recorded.clone(),
        });
        Probation {
            engine,
            healthy,
            commits,
            rollbacks,
            recorded,
            commands,
            dir,
        }
    }

    /// After a reply, the marker records the named Supervisors still down, as the Engine sees
    /// them, and stops recording once the deadline has passed
    /// (CLT-self-update-one-lifecycle §33).
    /// Verifies: CLT-self-update-one-lifecycle
    #[test]
    fn the_marker_records_the_named_supervisors_still_down_after_a_reply() {
        let mut probation = on_probation(3, &["otelcol-0", "otelcol-1", "otelcol-2"]);
        let watch = probation.engine.watch_probation();
        probation.health(0, true);
        probation.health(2, false);
        probation.reply();
        assert_eq!(
            *probation.recorded.lock().expect("recorded"),
            Some((true, vec!["otelcol-1".to_string(), "otelcol-2".to_string()]))
        );

        probation.health(2, true);
        assert_eq!(
            *probation.recorded.lock().expect("recorded"),
            Some((true, vec!["otelcol-1".to_string()]))
        );

        assert!(watch.pass(), "the deadline passed before a commit");
        probation.health(0, false);
        assert_eq!(
            *probation.recorded.lock().expect("recorded"),
            Some((true, vec!["otelcol-1".to_string()])),
            "what changes after the deadline is not recorded"
        );
        assert!(probation.engine.roll_back_past_deadline());
    }

    /// A reply alone commits nothing while a Supervisor the marker names is down; when it never
    /// recovers, the deadline rolls the version back (CLT-self-update-one-lifecycle §27,
    /// CLT-self-update-one-lifecycle §30).
    /// Verifies: CLT-self-update-one-lifecycle
    #[test]
    fn a_reply_alone_does_not_commit_while_a_named_supervisor_is_down() {
        let mut probation = on_probation(2, &["otelcol-0", "otelcol-1"]);
        let watch = probation.engine.watch_probation();
        probation.health(0, true);
        probation.reply();
        probation.reply();
        assert_eq!(probation.commits(), 0, "otelcol-1 is not healthy yet");

        probation.health(1, false);
        assert_eq!(probation.commits(), 0, "still down");
        assert!(watch.pass(), "the deadline passed before a commit");
        assert!(probation.engine.roll_back_past_deadline());
        assert_eq!(
            probation
                .rollbacks
                .load(std::sync::atomic::Ordering::SeqCst),
            1
        );
        assert!(probation.engine.restart_for_update());
        probation.health(1, true);
        assert_eq!(probation.commits(), 0, "too late to commit");
    }

    /// The commit follows the reply once every named Supervisor reports healthy again, whichever
    /// comes last. A named Supervisor that left the set no longer counts
    /// (CLT-self-update-one-lifecycle §27).
    /// Verifies: CLT-self-update-one-lifecycle
    #[tokio::test]
    async fn the_commit_follows_once_every_named_supervisor_is_healthy() {
        let mut probation = on_probation(2, &["otelcol-0", "otelcol-1"]);
        probation.reply();
        probation.health(0, true);
        assert_eq!(probation.commits(), 0, "otelcol-1 is not back yet");
        probation.health(1, true);
        assert_eq!(probation.commits(), 1, "both are back");
        probation.reply();
        probation.health(1, true);
        assert_eq!(probation.commits(), 1, "and only once");

        // Healthy before the reply: the reply commits.
        let mut probation = on_probation(1, &["otelcol-0"]);
        probation.health(0, true);
        assert_eq!(probation.commits(), 0, "no reply yet");
        probation.reply();
        assert_eq!(probation.commits(), 1);

        // A named Supervisor that leaves the set holds nothing.
        let mut probation = on_probation(2, &["otelcol-0", "otelcol-1"]);
        probation.health(0, true);
        probation.reply();
        assert_eq!(probation.commits(), 0);
        probation.commands.clear();
        let _ = probation
            .engine
            .retire_supervisors(&["otelcol-1".to_string()], &[])
            .await;
        assert_eq!(probation.commits(), 1, "otelcol-1 left the set");
    }

    /// A graceful stop is no fact about a version on probation: a Health event the stop drains
    /// after a reply neither commits nor records the named Supervisors as back, and a reply to a
    /// goodbye commits nothing either (CLT-self-update-one-lifecycle §27,
    /// CLT-self-update-one-lifecycle §33).
    /// Verifies: CLT-self-update-one-lifecycle
    #[tokio::test]
    async fn a_graceful_stop_on_probation_neither_commits_nor_records() {
        let mut probation = on_probation(1, &["otelcol-0"]);
        probation.reply();
        let down = Some((true, vec!["otelcol-0".to_string()]));
        assert_eq!(*probation.recorded.lock().expect("recorded"), down);

        // The adapter flushes one more Health event while it stops.
        probation
            .engine
            .event_tx
            .send((
                1,
                ProcessEvent::Health(hivevm_opamp::proto::ComponentHealth {
                    healthy: false,
                    ..Default::default()
                }),
            ))
            .await
            .expect("event");
        probation.commands.clear();
        probation.engine.shutdown_processes().await;
        assert_eq!(probation.commits(), 0, "otelcol-0 never came back");
        assert_eq!(
            *probation.recorded.lock().expect("recorded"),
            down,
            "the marker still names otelcol-0"
        );
        probation.reply();
        assert_eq!(
            probation.commits(),
            0,
            "a reply after the stop commits nothing"
        );

        // Without a reply, the stop records no empty list over the names.
        let mut probation = on_probation(1, &["otelcol-0"]);
        probation.commands.clear();
        probation
            .engine
            .event_tx
            .send((
                1,
                ProcessEvent::Health(hivevm_opamp::proto::ComponentHealth {
                    healthy: false,
                    ..Default::default()
                }),
            ))
            .await
            .expect("event");
        probation.engine.shutdown_processes().await;
        assert_eq!(*probation.recorded.lock().expect("recorded"), None);
    }

    /// A switch names only the Supervisors healthy at it, so one already down is not named, and a
    /// Supervisor the marker does not name never holds the commit
    /// (CLT-self-update-one-lifecycle §21, §27).
    /// Verifies: CLT-self-update-one-lifecycle
    #[test]
    fn a_supervisor_not_named_in_the_marker_never_holds_the_commit() {
        let mut switching = on_probation(2, &[]);
        switching.health(0, true);
        switching.health(1, false);
        let staged = switching.dir.path().join("self.staged");
        std::fs::write(&staged, b"bytes").expect("staged");
        switching.engine.apply_package(
            SELF_AGENT_INDEX,
            staged,
            "2.0.0".to_string(),
            b"pkg".to_vec(),
            &tracing::Span::none(),
        );
        assert!(switching.engine.restart_for_update(), "the switch happened");
        assert_eq!(
            *switching.healthy.lock().expect("healthy"),
            vec!["otelcol-0".to_string()],
            "the marker names the healthy one alone"
        );

        let mut probation = on_probation(2, &["otelcol-0"]);
        probation.health(0, true);
        probation.health(1, false);
        probation.reply();
        assert_eq!(probation.commits(), 1, "otelcol-1 is not named");
    }

    /// An [`updating`] Engine whose Client Agent was offered a self-update, armed with an
    /// [`OnProbation`] updater whose marker names `named`; and that updater's counters
    /// (CLT-self-update-one-lifecycle).
    struct HeldOnProbation {
        updating: super::updating::Updating,
        healthy: Arc<Mutex<Vec<String>>>,
        installs: Arc<std::sync::atomic::AtomicUsize>,
        commits: Arc<std::sync::atomic::AtomicUsize>,
        rollbacks: Arc<std::sync::atomic::AtomicUsize>,
        recorded: Recorded,
    }

    impl HeldOnProbation {
        fn installs(&self) -> usize {
            self.installs.load(std::sync::atomic::Ordering::SeqCst)
        }

        fn commits(&self) -> usize {
            self.commits.load(std::sync::atomic::Ordering::SeqCst)
        }

        /// The Supervisor `otelcol-<n>` reports `healthy`.
        fn health(&mut self, n: usize, healthy: bool) {
            self.updating.engine.absorb(
                n + 1,
                ProcessEvent::Health(hivevm_opamp::proto::ComponentHealth {
                    healthy,
                    ..Default::default()
                }),
            );
        }

        /// The Server replies to the Client's own Agent, and the transport's step after the reply
        /// runs.
        fn reply(&mut self) {
            let uid = self.updating.engine.agents[SELF_AGENT_INDEX]
                .state
                .uid()
                .as_bytes()
                .to_vec();
            self.updating.engine.handle(&ServerToAgent {
                instance_uid: uid,
                ..Default::default()
            });
            self.updating.engine.install_held_self_update();
        }

        /// What the Client's own Agent's status names as the wait.
        fn waiting_for(&mut self) -> String {
            self.updating.own_status().error_message
        }
    }

    /// The status a self-update held for the probation of this version names.
    fn probation_named() -> String {
        format!(
            "waiting for the probation of {}",
            fleet_core::version::current()
        )
    }

    /// `supervisors` Supervisors that take packages beside the Client's own Agent, which was
    /// offered a self-update. The updater's marker names `named`, and with `watched` the run
    /// watches its deadline, as a run on probation does. None is healthy yet.
    fn held_on_probation(
        supervisors: usize,
        named: &[&str],
        watched: bool,
    ) -> (
        HeldOnProbation,
        Option<crate::packages::update::ProbationWatch>,
    ) {
        let healthy = Arc::new(Mutex::new(Vec::new()));
        let installs = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let commits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let rollbacks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let recorded = Recorded::default();
        let mut watch = None;
        let updater = OnProbation {
            named: named.iter().map(ToString::to_string).collect(),
            healthy: healthy.clone(),
            installs: installs.clone(),
            commits: commits.clone(),
            rollbacks: rollbacks.clone(),
            recorded: recorded.clone(),
        };
        let updating = super::updating::updating_armed(supervisors, |engine| {
            engine.arm_self_update(updater);
            watch = watched.then(|| engine.watch_probation());
        });
        (
            HeldOnProbation {
                updating,
                healthy,
                installs,
                commits,
                rollbacks,
                recorded,
            },
            watch,
        )
    }

    /// A self-update verified while this version is on probation, after a reply, is not
    /// installed. The Client's own Agent stays `Installing` and names the probation of the version
    /// it runs (CLT-self-update-one-lifecycle §9, §10).
    /// Verifies: CLT-self-update-one-lifecycle
    #[test]
    fn a_self_update_offered_on_probation_waits_and_names_it() {
        let (mut held, _watch) = held_on_probation(1, &["otelcol-0"], true);
        held.reply();
        assert_eq!(held.commits(), 0, "otelcol-0 is not back yet");

        let staged = held.updating.verified(SELF_AGENT_INDEX);
        assert_eq!(held.installs(), 0, "held");
        held.reply();
        assert_eq!(held.installs(), 0, "still held after a reply");
        assert!(staged.exists(), "the held artifact is kept");
        assert!(!held.updating.engine.restart_for_update());
        let status = held.updating.own_status();
        assert_eq!(
            status.status,
            hivevm_opamp::proto::PackageStatusEnum::Installing as i32
        );
        assert_eq!(status.error_message, probation_named());
    }

    /// A run that watches no probation deadline, one that found no marker, installs a verified
    /// self-update at once (CLT-self-update-one-lifecycle §9).
    /// Verifies: CLT-self-update-one-lifecycle
    #[test]
    fn an_ordinary_run_holds_no_self_update_for_a_probation() {
        let (mut held, _) = held_on_probation(1, &[], false);
        held.reply();
        held.updating.verified(SELF_AGENT_INDEX);
        assert_eq!(held.installs(), 1, "installed at once");
        assert!(held.updating.engine.restart_for_update());
    }

    /// The probation is named before a Supervisor's install and apply. Once the version commits,
    /// the install is named, then the apply (CLT-self-update-one-lifecycle §10, §12).
    /// Verifies: CLT-self-update-one-lifecycle
    #[test]
    fn a_probation_is_named_before_an_install_or_an_apply() {
        let (mut held, _watch) = held_on_probation(1, &["otelcol-0"], true);
        held.updating.applying(1);
        held.updating.verified(1);
        held.updating.verified(SELF_AGENT_INDEX);
        assert_eq!(held.waiting_for(), probation_named());

        held.reply();
        held.health(0, true);
        assert_eq!(held.commits(), 1, "the reply and otelcol-0 are back");
        assert_eq!(held.waiting_for(), "waiting for the install of otelcol-0");
        held.updating.installed(1);
        assert_eq!(held.waiting_for(), "waiting for the apply of otelcol-0");
        assert_eq!(held.installs(), 0);
    }

    /// The commit of the version on probation stops naming it, and the self-update installs after
    /// the next reply. An install that still runs keeps it held
    /// (CLT-self-update-one-lifecycle §12).
    /// Verifies: CLT-self-update-one-lifecycle
    #[test]
    fn the_commit_of_a_probation_releases_a_held_self_update() {
        let (mut held, _watch) = held_on_probation(1, &["otelcol-0"], true);
        held.reply();
        held.updating.verified(SELF_AGENT_INDEX);
        held.health(0, true);
        assert_eq!(held.commits(), 1);
        assert_eq!(
            held.installs(),
            0,
            "a commit installs nothing between replies"
        );
        assert_eq!(held.waiting_for(), "", "nothing named any more");
        held.reply();
        assert_eq!(held.installs(), 1);
        assert!(held.updating.engine.restart_for_update());

        // A Supervisor that installs past the commit keeps the self-update held.
        let (mut held, _watch) = held_on_probation(1, &["otelcol-0"], true);
        held.updating.verified(1);
        held.updating.verified(SELF_AGENT_INDEX);
        held.health(0, true);
        held.reply();
        assert_eq!(held.commits(), 1);
        assert_eq!(held.installs(), 0, "otelcol-0 still installs");
        assert_eq!(held.waiting_for(), "waiting for the install of otelcol-0");
        held.updating.installed(1);
        held.reply();
        assert_eq!(held.installs(), 1);
    }

    /// A probation that rolls back at its deadline ends the run with the held self-update
    /// uninstalled. The run deletes its artifact (CLT-self-update-one-lifecycle §13).
    /// Verifies: CLT-self-update-one-lifecycle
    #[test]
    fn a_probation_that_rolls_back_installs_no_held_self_update() {
        let (mut held, watch) = held_on_probation(1, &["otelcol-0"], true);
        let watch = watch.expect("watched");
        held.reply();
        let staged = held.updating.verified(SELF_AGENT_INDEX);
        assert!(watch.pass(), "no commit came first");
        assert!(held.updating.engine.roll_back_past_deadline());
        assert_eq!(held.rollbacks.load(std::sync::atomic::Ordering::SeqCst), 1);
        held.reply();
        assert_eq!(
            held.installs(),
            0,
            "a reply after the rollback installs nothing"
        );
        assert!(staged.exists(), "held until the run ends");

        let installs = held.installs.clone();
        drop(held.updating.engine);
        assert!(
            !staged.exists(),
            "the held artifact is deleted with the run"
        );
        assert_eq!(installs.load(std::sync::atomic::Ordering::SeqCst), 0);
    }

    /// While a version is on probation, a held self-update writes no marker and moves no
    /// `current`, though a second offer replaces the first. The probation's marker records and
    /// commits as before, and the new marker is written only after it
    /// (CLT-self-update-one-lifecycle §14).
    /// Verifies: CLT-self-update-one-lifecycle
    #[test]
    fn a_self_update_held_on_probation_leaves_the_marker_alone() {
        let (mut held, _watch) = held_on_probation(2, &["otelcol-0"], true);
        held.health(1, true);
        held.reply();
        let first = held.updating.verified(SELF_AGENT_INDEX);
        let second = held.updating.dir.path().join("second.staged");
        std::fs::write(&second, b"bytes").expect("staged");
        held.updating.engine.apply_package(
            SELF_AGENT_INDEX,
            second.clone(),
            "2.0.1".to_string(),
            b"pkg-0".to_vec(),
            &tracing::Span::none(),
        );
        held.reply();
        assert!(
            !first.exists(),
            "the first offer's artifact made way for the second"
        );
        assert!(second.exists());
        assert_eq!(held.installs(), 0, "no marker is written");
        assert!(held.healthy.lock().expect("healthy").is_empty());
        assert!(
            !held.updating.engine.restart_for_update(),
            "current did not move"
        );
        assert_eq!(
            *held.recorded.lock().expect("recorded"),
            Some((true, vec!["otelcol-0".to_string()])),
            "the probation's marker still records otelcol-0 down"
        );

        held.health(0, true);
        assert_eq!(held.commits(), 1, "the probation commits its own marker");
        held.reply();
        assert_eq!(held.installs(), 1);
        assert_eq!(
            *held.healthy.lock().expect("healthy"),
            vec!["otelcol-0".to_string(), "otelcol-1".to_string()],
            "the new marker is written after the commit"
        );
    }

    impl Probation {
        /// The Client's own Agent takes its own package, and the run watches the deadline, as a
        /// run on probation with self-update armed does.
        fn watched(mut self) -> (Self, crate::packages::update::ProbationWatch) {
            self.engine.agents[SELF_AGENT_INDEX]
                .state
                .accept_packages_named(crate::supervisor::agent::CLIENT_AGENT_TYPE.to_string());
            let watch = self.engine.watch_probation();
            (self, watch)
        }

        /// The Server offers the Client's own Agent the version it runs, in a set whose aggregate
        /// is `agg-self`.
        fn offer_own_version(&mut self) {
            let uid = self.engine.agents[SELF_AGENT_INDEX]
                .state
                .uid()
                .as_bytes()
                .to_vec();
            self.engine.handle(&ServerToAgent {
                instance_uid: uid,
                packages_available: Some(hivevm_opamp::proto::PackagesAvailable {
                    packages: [(
                        crate::supervisor::agent::CLIENT_AGENT_TYPE.to_string(),
                        hivevm_opamp::proto::PackageAvailable {
                            version: fleet_core::version::current().to_string(),
                            file: Some(hivevm_opamp::proto::DownloadableFile {
                                download_url: "https://example.invalid/self".to_string(),
                                content_hash: vec![1; 32],
                                signature: vec![2; 64],
                                ..Default::default()
                            }),
                            hash: b"pkg-self".to_vec(),
                            ..Default::default()
                        },
                    )]
                    .into(),
                    all_packages_hash: b"agg-self".to_vec(),
                }),
                ..Default::default()
            });
        }

        /// The package statuses of the Client's own Agent, as a full report states them.
        fn own_statuses(&mut self) -> hivevm_opamp::proto::PackageStatuses {
            self.engine.agents[SELF_AGENT_INDEX].state.force_full();
            self.engine
                .poll_reports()
                .into_iter()
                .next()
                .and_then(|report| report.package_statuses)
                .expect("the Client Agent's package statuses")
        }

        /// The status of the Client's own package, and the aggregate its Agent echoes.
        fn own_package(&mut self) -> (hivevm_opamp::proto::PackageStatus, Vec<u8>) {
            let statuses = self.own_statuses();
            let package = statuses
                .packages
                .get(crate::supervisor::agent::CLIENT_AGENT_TYPE)
                .cloned()
                .expect("the Client's own package");
            (package, statuses.server_provided_all_packages_hash)
        }
    }

    /// What the Client's own package states while its version is on probation.
    fn on_probation_until() -> String {
        format!("on probation until {PROBATION_DEADLINE}")
    }

    /// A version on probation reports its own package `Installing`, with its deadline, and never
    /// `Installed`: from its first report on, and when the Server offers it that same version
    /// after a reply (CLT-self-update-one-lifecycle §31).
    /// Verifies: CLT-self-update-one-lifecycle
    #[test]
    fn an_offer_of_the_version_on_probation_reports_installing_until_its_deadline() {
        let (mut probation, _watch) = on_probation(1, &["otelcol-0"]).watched();
        let (package, _) = probation.own_package();
        assert_eq!(
            package.status,
            hivevm_opamp::proto::PackageStatusEnum::Installing as i32,
            "the first report already says Installing: {package:?}"
        );
        assert_eq!(package.error_message, on_probation_until());

        probation.reply();
        probation.offer_own_version();
        assert_eq!(probation.commits(), 0, "otelcol-0 is not back yet");
        let (package, _) = probation.own_package();
        assert_eq!(
            package.status,
            hivevm_opamp::proto::PackageStatusEnum::Installing as i32,
            "{package:?}"
        );
        assert_eq!(package.error_message, on_probation_until());
        assert_eq!(
            package.agent_has_version,
            hivevm_release::version::identity(fleet_core::version::current()).expect("identity")
        );
        assert_eq!(
            package.server_offered_version,
            fleet_core::version::current()
        );
    }

    /// An offer of the version on probation echoes nothing and downloads nothing, however often
    /// the Server repeats it (CLT-self-update-one-lifecycle §31).
    /// Verifies: CLT-self-update-one-lifecycle
    #[test]
    fn an_offer_of_the_version_on_probation_echoes_nothing_and_downloads_nothing() {
        let (mut probation, _watch) = on_probation(1, &["otelcol-0"]).watched();
        probation.reply();
        for _ in 0..2 {
            probation.offer_own_version();
            assert!(
                probation.engine.take_package_downloads().is_empty(),
                "nothing is downloaded"
            );
            let (_, echoed) = probation.own_package();
            assert!(echoed.is_empty(), "the aggregate is not echoed: {echoed:?}");
        }
        assert!(!probation.engine.restart_for_update());
    }

    /// The commit turns the Client's own package `Installed` and echoes the aggregate of the
    /// offer of this version that came during the probation, in a report the run owes. A reply
    /// that commits and carries the offer answers it `Installed` at once
    /// (CLT-self-update-one-lifecycle §32).
    /// Verifies: CLT-self-update-one-lifecycle
    #[test]
    fn the_commit_reports_installed_and_echoes_the_offers_aggregate() {
        let (mut probation, _watch) = on_probation(1, &["otelcol-0"]).watched();
        probation.reply();
        probation.offer_own_version();
        let _ = probation.engine.owed_reports();
        probation.health(0, true);
        assert_eq!(probation.commits(), 1, "the reply and otelcol-0 are back");
        let owed = probation.engine.owed_reports();
        let statuses = owed
            .first()
            .and_then(|report| report.package_statuses.clone())
            .expect("the commit owes the Client Agent's report");
        let package = &statuses.packages[crate::supervisor::agent::CLIENT_AGENT_TYPE];
        assert_eq!(
            package.status,
            hivevm_opamp::proto::PackageStatusEnum::Installed as i32,
            "{package:?}"
        );
        assert_eq!(package.error_message, "");
        assert_eq!(statuses.server_provided_all_packages_hash, b"agg-self");

        // No Supervisor named: the reply that carries the offer commits before it is answered.
        let (mut probation, _watch) = on_probation(0, &[]).watched();
        probation.offer_own_version();
        assert_eq!(probation.commits(), 1);
        let (package, echoed) = probation.own_package();
        assert_eq!(
            package.status,
            hivevm_opamp::proto::PackageStatusEnum::Installed as i32,
            "{package:?}"
        );
        assert_eq!(echoed, b"agg-self");
    }

    /// A version on probation that was offered itself and then rolls back at its deadline never
    /// reported its package `Installed` and never echoed the offer: the run ends, and the previous
    /// version reports the failure and its echo
    /// (CLT-self-update-one-lifecycle §31, §34).
    /// Verifies: CLT-self-update-one-lifecycle
    #[test]
    fn an_offer_on_probation_that_rolls_back_is_never_installed_or_echoed() {
        let (mut probation, watch) = on_probation(1, &["otelcol-0"]).watched();
        probation.reply();
        probation.offer_own_version();
        assert!(watch.pass(), "no commit came first");
        assert!(probation.engine.roll_back_past_deadline());
        assert_eq!(
            probation
                .rollbacks
                .load(std::sync::atomic::Ordering::SeqCst),
            1
        );
        probation.offer_own_version();
        probation.health(0, true);
        assert_eq!(probation.commits(), 0, "too late to commit");
        let (package, echoed) = probation.own_package();
        assert_eq!(
            package.status,
            hivevm_opamp::proto::PackageStatusEnum::Installing as i32,
            "{package:?}"
        );
        assert_eq!(package.error_message, on_probation_until());
        assert!(echoed.is_empty(), "nothing echoed: {echoed:?}");
        assert!(probation.engine.take_package_downloads().is_empty());
    }

    /// An offer of the version on probation drops a self-update of another version held for the
    /// probation, and deletes its artifact. The package reports the probation's deadline again,
    /// and after the commit nothing installs. A download of the dropped version that ends late
    /// installs nothing either (CLT-self-update-one-lifecycle §31).
    /// Verifies: CLT-self-update-one-lifecycle
    #[test]
    fn an_offer_of_the_version_on_probation_drops_a_held_self_update() {
        let (mut held, _watch) = held_on_probation(1, &["otelcol-0"], true);
        held.reply();
        let staged = held.updating.verified(SELF_AGENT_INDEX);
        assert_eq!(
            held.waiting_for(),
            probation_named(),
            "held for the probation"
        );

        let uid = held.updating.engine.agents[SELF_AGENT_INDEX]
            .state
            .uid()
            .as_bytes()
            .to_vec();
        held.updating.engine.handle(&ServerToAgent {
            instance_uid: uid,
            packages_available: Some(hivevm_opamp::proto::PackagesAvailable {
                packages: [(
                    crate::supervisor::agent::CLIENT_AGENT_TYPE.to_string(),
                    hivevm_opamp::proto::PackageAvailable {
                        version: fleet_core::version::current().to_string(),
                        file: Some(hivevm_opamp::proto::DownloadableFile {
                            download_url: "https://example.invalid/self".to_string(),
                            content_hash: vec![1; 32],
                            signature: vec![2; 64],
                            ..Default::default()
                        }),
                        hash: b"pkg-self".to_vec(),
                        ..Default::default()
                    },
                )]
                .into(),
                all_packages_hash: b"agg-self".to_vec(),
            }),
            ..Default::default()
        });
        assert!(!staged.exists(), "the held artifact is deleted");
        let status = held.updating.own_status();
        assert_eq!(
            status.status,
            hivevm_opamp::proto::PackageStatusEnum::Installing as i32,
            "{status:?}"
        );
        assert_eq!(status.error_message, on_probation_until());

        // A download of the dropped version that ends now installs nothing.
        let late = held.updating.verified(SELF_AGENT_INDEX);
        assert!(!late.exists(), "the late artifact is deleted");

        held.health(0, true);
        assert_eq!(held.commits(), 1);
        held.reply();
        assert_eq!(held.installs(), 0, "nothing installs after the commit");
        assert!(!held.updating.engine.restart_for_update());
        assert_eq!(
            held.updating.own_status().status,
            hivevm_opamp::proto::PackageStatusEnum::Installed as i32
        );

        // Offered again, the dropped version is an offer like any other, and installs.
        let uid = held.updating.engine.agents[SELF_AGENT_INDEX]
            .state
            .uid()
            .as_bytes()
            .to_vec();
        held.updating.engine.handle(&ServerToAgent {
            instance_uid: uid,
            packages_available: Some(hivevm_opamp::proto::PackagesAvailable {
                packages: [(
                    crate::supervisor::agent::CLIENT_AGENT_TYPE.to_string(),
                    hivevm_opamp::proto::PackageAvailable {
                        version: "2.0.0".to_string(),
                        file: Some(hivevm_opamp::proto::DownloadableFile {
                            download_url: "https://example.invalid/a".to_string(),
                            content_hash: vec![1; 32],
                            signature: vec![2; 64],
                            ..Default::default()
                        }),
                        hash: b"pkg-0".to_vec(),
                        ..Default::default()
                    },
                )]
                .into(),
                all_packages_hash: b"agg-0".to_vec(),
            }),
            ..Default::default()
        });
        assert_eq!(held.updating.engine.take_package_downloads().len(), 1);
        held.updating.verified(SELF_AGENT_INDEX);
        held.reply();
        assert_eq!(held.installs(), 1, "the offer taken again installs");
    }

    fn engine_of_two(dir: &std::path::Path) -> Engine {
        let agents = ["left", "right"]
            .into_iter()
            .map(|name| {
                let storage = Storage::new(dir.join(name)).expect("storage");
                AgentState::new(name.to_string(), storage, crate::platform::host::SystemHost)
                    .expect("agent")
            })
            .collect();
        Engine::new(agents)
    }

    /// Verifies: CLT-plugins-act-through-the-core
    #[test]
    fn poll_reports_carries_every_agent_with_distinct_identities() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut engine = engine_of_two(dir.path());
        let reports = engine.poll_reports();
        assert_eq!(reports.len(), 2);
        assert_ne!(reports[0].instance_uid, reports[1].instance_uid);
        // Sequence numbers are per Agent, not shared.
        let again = engine.poll_reports();
        assert!(again.iter().all(|r| r.sequence_num == 2));
    }

    /// Verifies: CLT-plugins-act-through-the-core
    #[test]
    fn a_reply_reaches_only_the_agent_its_uid_names() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut engine = engine_of_two(dir.path());
        let reports = engine.poll_reports();

        let handled = engine.handle(&ServerToAgent {
            instance_uid: reports[0].instance_uid.clone(),
            flags: ServerToAgentFlags::ReportFullState as u64,
            ..Default::default()
        });
        assert!(handled.send_report);

        // Only the addressed agent owes a report, and it is a full one.
        let owed = engine.owed_reports();
        assert_eq!(owed.len(), 1);
        assert_eq!(owed[0].instance_uid, reports[0].instance_uid);
        assert!(owed[0].agent_description.is_some());
        assert!(engine.owed_reports().is_empty());
    }

    /// A new certificate request is owed at once, so it never waits for a heartbeat; the same one
    /// re-sent while it waits for an operator rides the next report, so it never answers every
    /// answer (SEC-enrolment-bootstrap-or-token §14).
    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn a_new_certificate_request_is_owed_at_once_and_a_repeated_one_is_not() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut engine = engine_of_two(dir.path());
        let reports = engine.poll_reports();
        let _ = engine.handle(&ServerToAgent {
            instance_uid: reports[0].instance_uid.clone(),
            capabilities: hivevm_opamp::proto::ServerCapabilities::AcceptsConnectionSettingsRequest
                as u64,
            ..Default::default()
        });
        let _ = engine.owed_reports();
        let carries_request = |report: &AgentToServer| report.connection_settings_request.is_some();

        engine.request_certificate(|| Some(b"first".to_vec()));
        let owed = engine.owed_reports();
        assert_eq!(owed.len(), 1);
        assert!(carries_request(&owed[0]), "the new request is sent at once");

        engine.request_certificate(|| Some(b"first".to_vec()));
        assert!(engine.owed_reports().is_empty(), "the same request is not");
        assert!(
            engine.poll_reports().iter().any(carries_request),
            "it rides the next report"
        );

        engine.request_certificate(|| Some(b"second".to_vec()));
        assert!(
            engine.owed_reports().iter().any(carries_request),
            "a request for a new key is"
        );

        // A reconnect or a lost exchange may have taken the last one with it.
        engine.force_full_all();
        engine.request_certificate(|| Some(b"second".to_vec()));
        assert!(
            engine.owed_reports().iter().any(carries_request),
            "the same request is sent at once on a new connection"
        );
    }

    #[test]
    fn replies_for_unknown_or_malformed_uids_are_dropped() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut engine = engine_of_two(dir.path());
        let _ = engine.poll_reports();

        let unknown = engine.handle(&ServerToAgent {
            instance_uid: InstanceUid::default().as_bytes().to_vec(),
            flags: ServerToAgentFlags::ReportFullState as u64,
            ..Default::default()
        });
        assert!(!unknown.send_report);
        let malformed = engine.handle(&ServerToAgent {
            instance_uid: vec![1, 2, 3],
            ..Default::default()
        });
        assert!(!malformed.send_report);
        assert!(engine.owed_reports().is_empty());
    }

    #[test]
    fn disconnects_cover_every_agent() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut engine = engine_of_two(dir.path());
        let goodbyes = engine.disconnect_messages();
        assert_eq!(goodbyes.len(), 2);
        assert!(goodbyes.iter().all(|g| g.agent_disconnect.is_some()));
    }

    /// CLT-plugins-act-through-the-core at the Engine seam: a name in `uninstalling` is told to
    /// uninstall — its adapter answers and exits on the command itself — while a name that merely
    /// changed is only stopped, so it keeps what it installed for its restart. Both end retired
    /// with a goodbye.
    /// Verifies: CLT-supervisor-set-and-log-level, CLT-plugins-act-through-the-core
    #[tokio::test]
    async fn retiring_uninstalls_the_removed_and_only_stops_the_changed() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;

        let dir = tempfile::tempdir().expect("tempdir");
        let (event_tx, events) = mpsc::channel(8);
        let mut agents = Vec::new();
        let mut saw_uninstall = Vec::new();
        for (index, name) in ["removed", "changed"].into_iter().enumerate() {
            let storage = Storage::new(dir.path().join(name)).expect("storage");
            let state =
                AgentState::new(name.to_string(), storage, crate::platform::host::SystemHost)
                    .expect("agent");
            let (commands_tx, mut commands_rx) = mpsc::channel::<ProcessCommand>(4);
            let (stop_tx, mut stop) = crate::shutdown::shutdown_channel();
            let saw = Arc::new(AtomicBool::new(false));
            let events = crate::supervisor::ports::EventSender::new(index, event_tx.clone());
            let flag = saw.clone();
            // A stand-in adapter with the Runner's two exits: the command itself, answered,
            // or the fired shutdown. Dropping the receiver is how either exit is observed.
            tokio::spawn(async move {
                tokio::select! {
                    command = commands_rx.recv() => {
                        if let Some(ProcessCommand::Uninstall) = command {
                            flag.store(true, Ordering::SeqCst);
                            events.send(ProcessEvent::Uninstalled { result: Ok(()) }).await;
                        }
                    }
                    _ = stop.requested() => {}
                }
            });
            saw_uninstall.push(saw);
            agents.push(EngineAgent {
                state,
                commands: Some(commands_tx),
                stop: Some(stop_tx),
                block_name: Some(name.to_string()),
            });
        }
        let mut engine = Engine::with_processes(agents, events, event_tx);

        let goodbyes = engine
            .retire_supervisors(
                &["removed".to_string(), "changed".to_string()],
                &["removed".to_string()],
            )
            .await;

        assert_eq!(goodbyes.len(), 2, "both said their goodbye");
        assert!(
            saw_uninstall[0].load(Ordering::SeqCst),
            "the removed adapter was told to uninstall"
        );
        assert!(
            !saw_uninstall[1].load(Ordering::SeqCst),
            "the changed adapter was only stopped"
        );
    }

    /// The answer an adapter sends just before it drops its receiver is absorbed while the Agent
    /// still counts, so an uninstall's `Err` reaches the operator's log instead of arriving after
    /// the retirement, where it is dropped (CLT-plugins-act-through-the-core §9). Repeated,
    /// since the close and the answer are both ready at once and a choice between them by chance
    /// fails one round in two.
    /// Verifies: CLT-plugins-act-through-the-core
    #[tokio::test]
    async fn an_uninstalls_answer_is_absorbed_before_the_adapter_counts_as_gone() {
        for round in 0..32 {
            let dir = tempfile::tempdir().expect("tempdir");
            let (event_tx, events) = mpsc::channel(8);
            let storage = Storage::new(dir.path().join("removed")).expect("storage");
            let state = AgentState::new(
                "removed".to_string(),
                storage,
                crate::platform::host::SystemHost,
            )
            .expect("agent");
            let (commands_tx, mut commands_rx) = mpsc::channel::<ProcessCommand>(4);
            let (stop_tx, _stop) = crate::shutdown::shutdown_channel();
            let answers = crate::supervisor::ports::EventSender::new(0, event_tx.clone());
            tokio::spawn(async move {
                if let Some(ProcessCommand::Uninstall) = commands_rx.recv().await {
                    answers
                        .send(ProcessEvent::Uninstalled {
                            result: Err("left x".to_string()),
                        })
                        .await;
                }
            });
            let mut engine = Engine::with_processes(
                vec![EngineAgent {
                    state,
                    commands: Some(commands_tx),
                    stop: Some(stop_tx),
                    block_name: Some("removed".to_string()),
                }],
                events,
                event_tx,
            );
            engine
                .retire_supervisors(&["removed".to_string()], &["removed".to_string()])
                .await;
            assert!(
                engine.events.try_recv().is_err(),
                "round {round}: the answer was left for after the retirement"
            );
        }
    }

    /// A restart handed to the process adapter is reported executing at once, completed with the
    /// adapter's answer, and only once; one the adapter does not take has failed.
    /// Verifies: CLT-plugins-act-through-the-core
    #[test]
    fn a_restart_is_reported_executing_when_handed_over_and_completed_by_the_answer() {
        use hivevm_opamp::proto::{CommandStatuses, CommandType, ServerToAgentCommand};
        let dir = tempfile::tempdir().expect("tempdir");
        let supervised = AgentState::supervised(
            "otelcol".to_string(),
            "otelcol".to_string(),
            Storage::new(dir.path().join("otelcol")).expect("storage"),
            crate::platform::host::SystemHost,
        )
        .expect("agent");
        let uid = supervised.uid();
        let (commands_tx, mut commands) = mpsc::channel(1);
        let (event_tx, events) = mpsc::channel(8);
        let mut engine = Engine::with_processes(
            vec![EngineAgent {
                state: supervised,
                commands: Some(commands_tx),
                stop: None,
                block_name: Some("otelcol".to_string()),
            }],
            events,
            event_tx,
        );
        engine.poll_reports();
        let restart = |id: &[u8]| ServerToAgent {
            instance_uid: uid.as_bytes().to_vec(),
            command: Some(ServerToAgentCommand {
                r#type: CommandType::Restart as i32,
                command_id: id.to_vec(),
            }),
            ..Default::default()
        };
        let status = |engine: &mut Engine| {
            let owed = engine.owed_reports();
            owed.first()
                .and_then(|report| report.command_status.clone())
                .map(|status| (status.command_id, status.status, status.error_message))
        };

        engine.handle(&restart(b"one"));
        assert!(matches!(commands.try_recv(), Ok(ProcessCommand::Restart)));
        assert_eq!(
            status(&mut engine),
            Some((
                b"one".to_vec(),
                CommandStatuses::Executing as i32,
                String::new()
            ))
        );
        engine.absorb(0, ProcessEvent::Restarted { result: Ok(()) });
        assert_eq!(
            status(&mut engine),
            Some((
                b"one".to_vec(),
                CommandStatuses::Completed as i32,
                String::new()
            ))
        );
        engine.absorb(0, ProcessEvent::Restarted { result: Ok(()) });
        assert_eq!(status(&mut engine), None, "completed once");

        // The adapter's queue is full: the restart is not taken, and has failed.
        engine.handle(&restart(b"two"));
        engine.handle(&restart(b"three"));
        let (id, state, error) = status(&mut engine).expect("a status");
        assert_eq!(
            (id, state),
            (b"three".to_vec(), CommandStatuses::Failed as i32)
        );
        assert!(!error.is_empty());
    }

    /// What an adapter measured is handed on with the names its Agent has, and owes the Server
    /// nothing (CLT-client-measures §15).
    /// Verifies: CLT-client-measures
    #[test]
    fn a_measure_is_handed_on_with_its_agents_names() {
        use crate::supervisor::ports::{Measure, RestartCause};
        let dir = tempfile::tempdir().expect("tempdir");
        let supervised = AgentState::supervised(
            "otelcol".to_string(),
            "otelcol".to_string(),
            Storage::new(dir.path().join("otelcol")).expect("storage"),
            crate::platform::host::SystemHost,
        )
        .expect("agent");
        let uid = supervised.uid().to_string();
        let (event_tx, events) = mpsc::channel(8);
        let mut engine = Engine::with_processes(
            vec![EngineAgent {
                state: supervised,
                commands: None,
                stop: None,
                block_name: Some("otelcol".to_string()),
            }],
            events,
            event_tx,
        );
        engine.absorb(
            0,
            ProcessEvent::Measured(Measure::Restarted(RestartCause::Exit)),
        );
        let measured: Vec<Measured> = engine
            .measured_handle()
            .lock()
            .expect("measured")
            .drain(..)
            .collect();
        assert_eq!(measured.len(), 1);
        assert_eq!(measured[0].uid, uid);
        assert_eq!(measured[0].instance_name, "otelcol");
        assert_eq!(measured[0].service_name, "otelcol");
        assert_eq!(measured[0].measure, Measure::Restarted(RestartCause::Exit));
        assert!(!engine.agents[0].owes_report, "a measure is no report");
    }

    #[test]
    fn a_rekeyed_agent_stays_routable_under_its_new_identity() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut engine = engine_of_two(dir.path());
        let reports = engine.poll_reports();
        let new_uid = InstanceUid::default();

        engine.handle(&ServerToAgent {
            instance_uid: reports[0].instance_uid.clone(),
            agent_identification: Some(hivevm_opamp::proto::AgentIdentification {
                new_instance_uid: new_uid.as_bytes().to_vec(),
            }),
            ..Default::default()
        });

        let handled = engine.handle(&ServerToAgent {
            instance_uid: new_uid.as_bytes().to_vec(),
            flags: ServerToAgentFlags::ReportFullState as u64,
            ..Default::default()
        });
        assert!(handled.send_report);
    }

    /// A floor a test raises at will.
    struct RaisedFloor(Mutex<Option<String>>);

    impl PackageFloors for RaisedFloor {
        fn floor(&self, _agent_type: &str) -> Result<Option<String>, String> {
            Ok(self.0.lock().expect("floor lock").clone())
        }
    }

    /// The audit record the Engine is handed reaches every Supervisor, one it starts later
    /// included: each refusal of an offer is an entry naming that Supervisor.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn every_supervisor_records_its_refusals_on_the_audit_record() {
        let dir = tempfile::tempdir().expect("tempdir");
        let supervisor = |name: &str| {
            let mut state = AgentState::supervised(
                name.to_string(),
                "otelcol".to_string(),
                Storage::new(dir.path().join(name)).expect("storage"),
                crate::platform::host::SystemHost,
            )
            .expect("agent");
            state.accept_packages();
            state
        };
        let own = AgentState::new(
            "self".to_string(),
            Storage::new(dir.path().join("self")).expect("storage"),
            crate::platform::host::SystemHost,
        )
        .expect("agent");
        let mut engine = Engine::new(vec![own, supervisor("first")]);
        engine.set_audit(Arc::new(crate::observability::audit::AuditFile::new(
            dir.path(),
        )));
        engine.add_supervisor(EngineAgent {
            state: supervisor("later"),
            commands: None,
            stop: None,
            block_name: Some("later".to_string()),
        });
        let reports = engine.poll_reports();
        for report in &reports[1..] {
            let mut offer = offer_of(&report.instance_uid, b"agg");
            if let Some(available) = offer.packages_available.as_mut() {
                let package = available.packages.drain().next().expect("one").1;
                available.packages.insert("fluent-bit".to_string(), package);
            }
            engine.handle(&offer);
        }

        let entries = crate::observability::audit::entries(dir.path());
        let refused: Vec<_> = entries
            .iter()
            .filter(|entry| entry["event"] == "package.refused")
            .map(|entry| (entry["agent"].as_str(), entry["check"].as_str()))
            .collect();
        assert_eq!(
            refused,
            [(Some("first"), Some("type")), (Some("later"), Some("type"))],
            "{entries:#?}"
        );
    }

    /// A download queued before a fetch raised its Supervisor's floor is refused before anything
    /// is downloaded, and reported `InstallFailed` naming the version and the floor.
    /// Verifies: PKG-versions-high-water-mark-floor, Q-6, SEC-audit-records-chained
    #[test]
    fn a_queued_download_below_a_floor_raised_since_is_refused() {
        use hivevm_opamp::proto::{
            DownloadableFile, PackageAvailable, PackageStatusEnum, PackagesAvailable,
        };
        let dir = tempfile::tempdir().expect("tempdir");
        let own = AgentState::new(
            "self".to_string(),
            Storage::new(dir.path().join("self")).expect("storage"),
            crate::platform::host::SystemHost,
        )
        .expect("agent");
        let mut supervised = AgentState::supervised(
            "otelcol".to_string(),
            "otelcol".to_string(),
            Storage::new(dir.path().join("otelcol")).expect("storage"),
            crate::platform::host::SystemHost,
        )
        .expect("agent");
        supervised.accept_packages();
        let mut engine = Engine::new(vec![own, supervised]);
        let floor = Arc::new(RaisedFloor(Mutex::new(None)));
        engine.set_floors(floor.clone());
        let uid = engine.poll_reports()[1].instance_uid.clone();
        engine.handle(&ServerToAgent {
            instance_uid: uid.clone(),
            packages_available: Some(PackagesAvailable {
                packages: [(
                    "otelcol".to_string(),
                    PackageAvailable {
                        version: "1.5.0".to_string(),
                        file: Some(DownloadableFile {
                            download_url: "/x".to_string(),
                            ..Default::default()
                        }),
                        hash: b"v150".to_vec(),
                        ..Default::default()
                    },
                )]
                .into(),
                all_packages_hash: b"agg".to_vec(),
            }),
            ..Default::default()
        });
        assert!(engine.has_package_downloads(), "taken under no floor");

        *floor.0.lock().expect("floor lock") = Some("2.0.0".to_string());
        let refused = engine.hold_downloads_to_floors();
        assert!(!engine.has_package_downloads(), "nothing is downloaded");
        assert_eq!(
            refused
                .iter()
                .map(|r| (r.package.as_str(), r.version.as_str()))
                .collect::<Vec<_>>(),
            [("otelcol", "1.5.0")],
            "the refusal is handed back for the audit record"
        );
        let report = engine
            .owed_reports()
            .into_iter()
            .find(|report| report.instance_uid == uid)
            .expect("the refusal is owed");
        let status = &report.package_statuses.expect("statuses").packages["otelcol"];
        assert_eq!(status.status, PackageStatusEnum::InstallFailed as i32);
        assert!(
            status.error_message.contains("1.5.0") && status.error_message.contains("2.0.0"),
            "{}",
            status.error_message
        );
    }

    /// A Client Agent taking self-updates over a real installer in `state`, with `probation` the
    /// marker of a version on probation, if any; and its `instance_uid` on the wire.
    fn self_updating(
        state: &std::path::Path,
        probation: Option<crate::packages::update::installer::UpdateMarker>,
    ) -> (Engine, Vec<u8>) {
        let mut own = AgentState::new(
            "client".to_string(),
            Storage::new(state.join("client")).expect("storage"),
            crate::platform::host::SystemHost,
        )
        .expect("agent");
        own.accept_packages_named(crate::supervisor::agent::CLIENT_AGENT_TYPE.to_string());
        let mut engine = Engine::new(vec![own]);
        engine.arm_self_update(crate::packages::update::installer::Installer::new(
            state.to_path_buf(),
            None,
            probation,
            std::time::Duration::from_secs(1_800),
        ));
        let uid = engine.poll_reports()[0].instance_uid.clone();
        (engine, uid)
    }

    /// The rollback of the offer `aggregate` as the previous version reports it, with its retry
    /// recorded in `state` at Unix second `now`.
    fn rolled_back(
        engine: &mut Engine,
        state: &std::path::Path,
        aggregate: &[u8],
        now: u64,
    ) -> crate::packages::update::installer::UpdateRetry {
        let outcome = crate::packages::update::installer::UpdateOutcome {
            version: "2.0.0".to_string(),
            package_hash_hex: "abcd".to_string(),
            all_packages_hash_hex: hex::encode(aggregate),
            error: Some("the new version 2.0.0 did not stay up after 3 attempts".to_string()),
            rolled_back: true,
            retry: false,
            switched_at: Some(1_000),
        };
        engine.report_self_update_outcome(
            b"abcd".to_vec(),
            aggregate.to_vec(),
            Err(outcome.error.clone().expect("an error")),
        );
        let mut record = crate::packages::update::installer::load_record(state);
        record.outcome = Some(outcome);
        crate::packages::update::installer::hand_over(
            state,
            record,
            Some(std::time::Duration::from_secs(21_600)),
            now,
        )
        .retry
        .expect("a rollback records a retry")
    }

    /// The retry the self-update record in `state` holds.
    fn recorded_retry(
        state: &std::path::Path,
    ) -> Option<crate::packages::update::installer::UpdateRetry> {
        crate::packages::update::installer::load_record(state).retry
    }

    /// The echo the self-update record in `state` holds.
    fn recorded_echo(state: &std::path::Path) -> Option<Vec<u8>> {
        crate::packages::update::installer::load_record(state).echoed()
    }

    /// The `server_provided_all_packages_hash` of the Client Agent's next report.
    fn echoed(report: &AgentToServer) -> Vec<u8> {
        report
            .package_statuses
            .as_ref()
            .expect("the report carries the package statuses")
            .server_provided_all_packages_hash
            .clone()
    }

    /// A reply to the Client Agent offering its package under the aggregate `aggregate`.
    fn offer_of(uid: &[u8], aggregate: &[u8]) -> ServerToAgent {
        ServerToAgent {
            instance_uid: uid.to_vec(),
            packages_available: Some(hivevm_opamp::proto::PackagesAvailable {
                packages: [(
                    crate::supervisor::agent::CLIENT_AGENT_TYPE.to_string(),
                    hivevm_opamp::proto::PackageAvailable {
                        version: "2.0.0".to_string(),
                        file: Some(hivevm_opamp::proto::DownloadableFile {
                            download_url: "https://example.invalid/a".to_string(),
                            content_hash: vec![1; 32],
                            signature: vec![2; 64],
                            ..Default::default()
                        }),
                        hash: b"abcd".to_vec(),
                        ..Default::default()
                    },
                )]
                .into(),
                all_packages_hash: aggregate.to_vec(),
            }),
            ..Default::default()
        }
    }

    /// The Client Agent echoes a rolled-back aggregate until the delay has passed. Then the retry
    /// is recorded spent, and the next report withdraws the echo. Only once: nothing withdraws it
    /// again, and a restart after it echoes nothing. Under a paused clock.
    /// Verifies: CLT-self-update-one-lifecycle
    #[tokio::test(start_paused = true)]
    async fn the_echo_is_withdrawn_once_after_the_delay() {
        const DELAY: std::time::Duration = std::time::Duration::from_secs(21_600);
        let dir = tempfile::tempdir().expect("tempdir");
        let (mut engine, _) = self_updating(dir.path(), None);
        let retry = rolled_back(&mut engine, dir.path(), b"agg", 1_000);
        let watch = engine
            .hold_retry(b"agg".to_vec(), retry.spent)
            .expect("an unspent retry is watched");
        tokio::spawn(crate::packages::update::installer::watch_retry(
            watch,
            retry.left(DELAY, 1_000),
        ));
        assert_eq!(echoed(&engine.owed_reports()[0]), b"agg");

        assert!(
            tokio::time::timeout(DELAY - std::time::Duration::from_secs(1), engine.changed())
                .await
                .is_err(),
            "the delay has not passed yet"
        );
        tokio::time::timeout(std::time::Duration::from_secs(2), engine.changed())
            .await
            .expect("the delay passes");
        assert!(
            recorded_retry(dir.path()).is_some_and(|retry| retry.spent),
            "the retry is spent"
        );
        let reports = engine.owed_reports();
        assert_eq!(reports.len(), 1, "the withdrawal is owed at once");
        assert!(echoed(&reports[0]).is_empty(), "the echo is withdrawn");

        assert!(
            tokio::time::timeout(DELAY * 4, engine.changed())
                .await
                .is_err(),
            "only once"
        );

        // A restart reads the spent retry, and echoes nothing for it.
        let (mut restarted, _) = self_updating(dir.path(), None);
        let spent = recorded_retry(dir.path()).expect("the retry");
        assert!(restarted.hold_retry(b"agg".to_vec(), spent.spent).is_none());
        restarted.force_full_all();
        assert!(echoed(&restarted.poll_reports()[0]).is_empty());
    }

    /// A start that finds an unspent retry echoes its aggregate from the first report, so the
    /// delay holds across a restart.
    /// Verifies: CLT-self-update-one-lifecycle
    #[test]
    fn a_start_with_an_unspent_retry_echoes_its_aggregate() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (mut engine, _) = self_updating(dir.path(), None);
        let retry = rolled_back(&mut engine, dir.path(), b"agg", 1_000);

        let (mut restarted, _) = self_updating(dir.path(), None);
        assert!(restarted.hold_retry(b"agg".to_vec(), retry.spent).is_some());
        restarted.force_full_all();
        assert_eq!(echoed(&restarted.poll_reports()[0]), b"agg");
    }

    /// An offer of the retried aggregate leaves the retry standing; an offer of another aggregate
    /// removes it, and so does a committed self-update.
    /// Verifies: CLT-self-update-one-lifecycle
    #[test]
    fn an_offer_of_another_aggregate_removes_the_retry() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (mut engine, uid) = self_updating(dir.path(), None);
        let retry = rolled_back(&mut engine, dir.path(), b"agg", 1_000);
        let _watch = engine.hold_retry(b"agg".to_vec(), retry.spent);

        engine.handle(&offer_of(&uid, b"agg"));
        assert!(
            recorded_retry(dir.path()).is_some(),
            "the retried offer leaves it"
        );
        engine.handle(&offer_of(&uid, b"other"));
        assert!(
            recorded_retry(dir.path()).is_none(),
            "another offer removes it"
        );

        // The retried version on probation commits, and the spent retry goes with the marker.
        let committing = tempfile::tempdir().expect("tempdir");
        let marker = crate::packages::update::installer::UpdateMarker {
            previous_dir: committing.path().join("previous"),
            new_dir: committing.path().join("new"),
            version: "2.0.0".to_string(),
            package_hash_hex: "abcd".to_string(),
            all_packages_hash_hex: hex::encode(b"agg"),
            attempts: 1,
            switched_at: Some(1_000),
            supervisors: Vec::new(),
            replied: false,
            unhealthy: Vec::new(),
            rolling_back: None,
            retry: false,
            trace: None,
        };
        let spent = crate::packages::update::installer::UpdateRetry {
            all_packages_hash_hex: hex::encode(b"agg"),
            rolled_back_at: 1_000,
            spent: true,
        };
        let record = crate::packages::update::installer::SelfUpdateRecord {
            probation: Some(marker.clone()),
            retry: Some(spent),
            ..Default::default()
        };
        std::fs::write(
            committing.path().join("self-update.json"),
            serde_json::to_vec(&record).expect("serializes"),
        )
        .expect("spent");
        let (mut engine, uid) = self_updating(committing.path(), Some(marker));
        assert!(engine.hold_retry(b"agg".to_vec(), true).is_none());
        engine.handle(&ServerToAgent {
            instance_uid: uid,
            ..Default::default()
        });
        assert!(
            recorded_retry(committing.path()).is_none(),
            "a commit removes it"
        );
    }

    /// A start that finds a recorded echo, with no retry standing, holds it as the next process
    /// would: its first report echoes the aggregate, so the Server does not offer that set again.
    fn restarted_echoing(state: &std::path::Path) -> Vec<u8> {
        let (mut restarted, _) = self_updating(state, None);
        if let Some(aggregate) = recorded_echo(state) {
            restarted.hold_echo(aggregate);
        }
        restarted.force_full_all();
        echoed(&restarted.poll_reports()[0])
    }

    /// A start that finds the echo of a failed self-update echoes its aggregate from the first
    /// report. A refused signature, a failed check, a refused offer and a reported failure each
    /// record it; none earns a retry here. An installed outcome records nothing.
    /// Verifies: CLT-self-update-one-lifecycle
    #[test]
    fn a_start_with_a_recorded_echo_echoes_it_in_the_first_report() {
        let refused = tempfile::tempdir().expect("tempdir");
        let (mut engine, uid) = self_updating(refused.path(), None);
        engine.handle(&offer_of(&uid, b"agg"));
        engine.package_download_failed(
            SELF_AGENT_INDEX,
            b"abcd".to_vec(),
            "the signature does not verify".to_string(),
        );
        assert_eq!(echoed(&engine.owed_reports()[0]), b"agg");
        assert_eq!(
            restarted_echoing(refused.path()),
            b"agg",
            "a refused signature"
        );

        let failed = tempfile::tempdir().expect("tempdir");
        let (mut engine, uid) = self_updating(failed.path(), None);
        engine.handle(&offer_of(&uid, b"agg"));
        let staged = failed.path().join("staged");
        std::fs::write(&staged, b"client").expect("staged");
        engine.apply_package(
            SELF_AGENT_INDEX,
            staged,
            "0.0.1".to_string(),
            b"abcd".to_vec(),
            &tracing::Span::none(),
        );
        assert_eq!(restarted_echoing(failed.path()), b"agg", "a failed check");

        let other = tempfile::tempdir().expect("tempdir");
        let (mut engine, uid) = self_updating(other.path(), None);
        let mut offer = offer_of(&uid, b"agg");
        let packages = &mut offer.packages_available.as_mut().expect("offer").packages;
        let package = packages
            .remove(crate::supervisor::agent::CLIENT_AGENT_TYPE)
            .expect("the package");
        packages.insert("collector".to_string(), package);
        engine.handle(&offer);
        assert_eq!(restarted_echoing(other.path()), b"agg", "a refused offer");

        let reported = tempfile::tempdir().expect("tempdir");
        let (mut engine, _) = self_updating(reported.path(), None);
        engine.report_self_update_outcome(
            b"abcd".to_vec(),
            b"agg".to_vec(),
            Err("the new version 2.0.0 did not take over".to_string()),
        );
        assert_eq!(
            restarted_echoing(reported.path()),
            b"agg",
            "a reported failure"
        );

        let installed = tempfile::tempdir().expect("tempdir");
        let (mut engine, _) = self_updating(installed.path(), None);
        engine.report_self_update_outcome(b"abcd".to_vec(), b"agg".to_vec(), Ok("2.0.0".into()));
        assert!(
            restarted_echoing(installed.path()).is_empty(),
            "an installed outcome records nothing"
        );
    }

    /// An offer of the echoed aggregate leaves the recorded echo; an offer of another aggregate
    /// removes it, and a restart then echoes nothing.
    /// Verifies: CLT-self-update-one-lifecycle
    #[test]
    fn an_offer_of_another_aggregate_removes_the_recorded_echo() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (mut engine, _) = self_updating(dir.path(), None);
        engine.report_self_update_outcome(
            b"abcd".to_vec(),
            b"agg".to_vec(),
            Err("the new version 2.0.0 did not take over".to_string()),
        );
        let (mut restarted, uid) = self_updating(dir.path(), None);
        restarted.hold_echo(recorded_echo(dir.path()).expect("the echo"));

        restarted.handle(&offer_of(&uid, b"agg"));
        assert_eq!(
            recorded_echo(dir.path()),
            Some(b"agg".to_vec()),
            "the echoed offer leaves it"
        );
        restarted.handle(&offer_of(&uid, b"other"));
        assert_eq!(recorded_echo(dir.path()), None, "another offer removes it");
        assert!(restarted_echoing(dir.path()).is_empty());
    }

    /// When the delay of a retry has passed, the write that records the retry spent drops the
    /// recorded echo, and there is no earlier step. A spend whose write fails changes nothing: the
    /// retry stays unspent, and the echo stays in the run and in the record. A second rollback of
    /// the retried offer records it again. The name is the one CLT-self-update-one-lifecycle's
    /// Enforcement gives it.
    /// Verifies: CLT-self-update-one-lifecycle
    #[tokio::test(start_paused = true)]
    async fn the_retry_removes_the_recorded_echo_before_it_withdraws_it() {
        const DELAY: std::time::Duration = std::time::Duration::from_secs(21_600);
        let watched = |engine: &mut Engine, state: &std::path::Path| {
            let retry = recorded_retry(state).expect("the retry");
            let watch = engine
                .hold_retry(b"agg".to_vec(), retry.spent)
                .expect("an unspent retry is watched");
            tokio::spawn(crate::packages::update::installer::watch_retry(
                watch,
                retry.left(DELAY, 1_000),
            ));
        };

        // The retry cannot be recorded spent: the echo stays in the run and in the record.
        let unspendable = tempfile::tempdir().expect("tempdir");
        let (mut engine, _) = self_updating(unspendable.path(), None);
        rolled_back(&mut engine, unspendable.path(), b"agg", 1_000);
        watched(&mut engine, unspendable.path());
        // A directory at the temporary name fails the write that would spend the retry.
        let blocker = unspendable.path().join("self-update.json~");
        std::fs::create_dir(&blocker).expect("unspendable");
        std::fs::write(blocker.join("content"), b"").expect("unspendable");
        tokio::time::timeout(DELAY * 2, engine.changed())
            .await
            .expect("the delay passes");
        assert!(
            recorded_retry(unspendable.path()).is_some_and(|retry| !retry.spent),
            "the retry stays unspent"
        );
        assert_eq!(
            echoed(&engine.owed_reports()[0]),
            b"agg",
            "nothing withdrawn"
        );
        assert_eq!(recorded_echo(unspendable.path()), Some(b"agg".to_vec()));

        // The retry is spent: the recorded echo is gone, and the echo is withdrawn.
        let dir = tempfile::tempdir().expect("tempdir");
        let (mut engine, _) = self_updating(dir.path(), None);
        rolled_back(&mut engine, dir.path(), b"agg", 1_000);
        assert_eq!(
            recorded_echo(dir.path()),
            Some(b"agg".to_vec()),
            "the rollback records it"
        );
        watched(&mut engine, dir.path());
        tokio::time::timeout(DELAY * 2, engine.changed())
            .await
            .expect("the delay passes");
        assert!(echoed(&engine.owed_reports()[0]).is_empty(), "withdrawn");
        assert_eq!(recorded_echo(dir.path()), None);
        assert!(restarted_echoing(dir.path()).is_empty());

        // The retried offer rolls back again: the record is written again, for good.
        let (mut again, _) = self_updating(dir.path(), None);
        let final_retry = rolled_back(&mut again, dir.path(), b"agg", 30_000);
        assert!(final_retry.spent, "no second retry");
        assert_eq!(
            recorded_echo(dir.path()),
            Some(b"agg".to_vec()),
            "the second rollback records it again"
        );
        assert_eq!(restarted_echoing(dir.path()), b"agg");
    }
}
