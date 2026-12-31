//! The views of the fleet: the Agents each Host carries (SRV-fleet-record-agents-hosts §24), the
//! views of an Agent and of the whole fleet, the list of Agents a page at a time
//! (API-lists-paged-by-cursor §3–§8), and the version a reader of the fleet table is shown
//! (OPS-each-program-stamps-its-version). Its entry points are methods of `AppState`.

use std::collections::{BTreeMap, HashMap};

use hivevm_opamp::attributes;
use hivevm_opamp::uid::InstanceUid;
use serde::Serialize;

use crate::domain::configs::DesiredConfig;
use crate::domain::deployments::{deployment_for, Deployment, DeploymentStore};
use crate::domain::listing::capability_names;
use crate::domain::packages::PackageId;

use super::rollout::{waiting, PendingConfigurationView, PendingPackageView, Waiting};
use super::{is_stale, AgentRecord, AppState, Group, Placement};

impl AppState {
    /// The Agents each Host carries (SRV-fleet-record-agents-hosts §24) — those whose record names
    /// it as the Host they last arrived over — and the name it is displayed by: the `host.name` its
    /// Client Agent reports, when it has exactly one on a direct connection. Shown only; it decides
    /// nothing.
    ///
    /// # Errors
    /// Returns an error when the shared store cannot be read.
    pub fn host_agents(&self) -> Result<BTreeMap<String, HostAgents>, String> {
        self.read_fleet(Self::hosts_of)
    }

    /// The Agents each Host of `fleet` carries, as [`host_agents`](Self::host_agents) answers them.
    fn hosts_of(fleet: &HashMap<InstanceUid, AgentRecord>) -> BTreeMap<String, HostAgents> {
        let mut hosts: BTreeMap<String, HostAgents> = BTreeMap::new();
        for (uid, record) in fleet.iter() {
            let Some(host) = &record.host else { continue };
            let reported = |key: &str| {
                record
                    .description
                    .as_ref()
                    .and_then(|d| attributes::reported(d, key))
                    .unwrap_or_default()
                    .to_string()
            };
            // The names as the list derives them (CLT-client-measures §1 and §2), so the two cannot
            // differ.
            let (service_name, service_instance_name) =
                crate::domain::listing::names(record.description.as_ref());
            let entry = hosts.entry(host.clone()).or_default();
            let is_client_agent = record.placement.client_agent == Some(*uid);
            if is_client_agent && record.placement.group == Some(Group::Host(host.clone())) {
                entry.name = Some(reported(attributes::HOST_NAME)).filter(|name| !name.is_empty());
            }
            entry.agents.push(HostAgentView {
                instance_uid: uid.to_string(),
                service_name,
                service_instance_name,
                host_name: reported(attributes::HOST_NAME),
                client: crate::domain::labels::is_client_agent(record.description.as_ref()),
                client_agent: record
                    .placement
                    .client_agent
                    .map(|uid| uid.to_string())
                    .unwrap_or_default(),
                machine: match &record.placement.group {
                    Some(Group::Behind { machine, .. }) => machine.clone(),
                    _ => String::new(),
                },
                ambiguous: record.placement.ambiguous,
                connected: record.connected,
            });
        }
        for entry in hosts.values_mut() {
            entry
                .agents
                .sort_by(|a, b| a.instance_uid.cmp(&b.instance_uid));
        }
        hosts
    }

    /// The view of the Agents this Server holds in memory, for tests and diagnostics: on a store
    /// it alone writes the whole fleet, on a shared store only the Agents this instance carries.
    /// The Operator plane never shows it; it reads [`fleet_view`](Self::fleet_view) and
    /// [`agent_view`](Self::agent_view).
    pub fn snapshot(&self) -> Vec<AgentView> {
        self.views(&self.fleet.lock().expect("fleet lock"))
    }

    /// The REST view of the fleet (`GET /api/v1/agents`), read as [`read_fleet`](Self::read_fleet)
    /// reads it: on a shared store from the database, each Agent connected as its stored presence
    /// says (SRV-instances-share-one-database §13).
    ///
    /// # Errors
    /// Returns an error when the shared store cannot be read.
    pub fn fleet_view(&self) -> Result<Vec<AgentView>, String> {
        self.read_fleet(|fleet| self.views(fleet))
    }

    /// The view of one Agent, as [`fleet_view`](Self::fleet_view) shows it, `None` when it is not
    /// known; on a shared store read with the Agents of its Host alone.
    ///
    /// # Errors
    /// Returns an error when the shared store cannot be read.
    pub fn agent_view(&self, uid: &InstanceUid) -> Result<Option<AgentView>, String> {
        let deployments = self.deployment_store().map(DeploymentStore::snapshot);
        if !self.agent_store.is_shared() {
            let fleet = self.fleet.lock().expect("fleet lock");
            return Ok(fleet
                .get(uid)
                .map(|record| self.view_of(deployments.as_ref(), uid, record)));
        }
        Ok(self
            .stored_agent(uid)?
            .map(|record| self.view_of(deployments.as_ref(), uid, &record)))
    }

    /// Whether the Agents have a holder to filter by: on a shared store, where each presence
    /// names one
    /// (API-lists-paged-by-cursor §6).
    pub fn keeps_holders(&self) -> bool {
        self.agent_store.is_shared()
    }

    /// One page of the list of Agents (API-lists-paged-by-cursor §3–§6 and §8): on a store this
    /// Server alone writes, cut from what it holds; on a shared store read through
    /// [`AgentStore::query_page`](crate::domain::agent_store::AgentStore::query_page), each Agent
    /// placed under the Client Agent the store found for it and with the values of the Host it
    /// arrived over.
    ///
    /// # Errors
    /// Returns an error when the shared store cannot be read.
    pub fn list_agents(&self, query: &AgentQuery) -> Result<AgentListing, String> {
        let deployments = self.deployment_store().map(DeploymentStore::snapshot);
        let seen_before_ms = self
            .clock
            .now_ms()
            .saturating_sub(self.stale_after().as_millis() as u64);
        let position =
            |uid: &InstanceUid, record: &AgentRecord, derived: &crate::domain::listing::Derived| {
                crate::domain::listing::Position {
                    key: crate::domain::listing::agent_key(
                        query.sort,
                        derived,
                        record.connected,
                        record.sequence_num,
                        record.last_seen_ms,
                    ),
                    tiebreak: uid.to_string(),
                }
            };
        if !self.agent_store.is_shared() {
            let fleet = self.fleet.lock().expect("fleet lock");
            let mut matching = Vec::new();
            for (uid, record) in fleet.iter() {
                let derived = crate::domain::listing::derive(&record.source(uid));
                let effective = record.effective_description();
                let candidate = crate::domain::listing::Candidate {
                    derived: &derived,
                    connected: record.connected,
                    stale: crate::domain::listing::is_stale(
                        record.capabilities,
                        record.last_seen_ms,
                        seen_before_ms,
                    ),
                    holder: None,
                    host: record.host.as_deref(),
                    effective: effective.as_deref(),
                    own: &record.labels,
                    inherited: &record.placement.inherited,
                    host_values: &record.placement.host_values,
                };
                if query.filter.admits(&candidate) {
                    matching.push((position(uid, record, &derived), *uid));
                }
            }
            let page = crate::domain::listing::page(
                matching,
                query.descending,
                query.after.as_ref(),
                query.limit,
            );
            let agents = page
                .entries
                .iter()
                .filter_map(|uid| {
                    fleet
                        .get(uid)
                        .map(|record| self.view_of(deployments.as_ref(), uid, record))
                })
                .collect();
            return Ok(AgentListing {
                agents,
                total: page.total,
                next: page.next,
            });
        }
        let page = self
            .agent_store
            .query_page(&crate::domain::agent_store::PageQuery {
                filter: &query.filter,
                sort: query.sort,
                descending: query.descending,
                after: query.after.as_ref(),
                limit: query.limit.saturating_add(1),
                seen_before_ms,
            })?;
        let mut paged = page.agents;
        let more = paged.len() > query.limit;
        paged.truncate(query.limit);
        let mut next = None;
        let mut agents = Vec::with_capacity(paged.len());
        for found in paged {
            let uid = found.uid;
            if more {
                // As the store sorted it, which is what its next page continues after.
                next = Some(found.position.clone());
            }
            let record = self.placed_as_found(found);
            agents.push(self.view_of(deployments.as_ref(), &uid, &record));
        }
        Ok(AgentListing {
            agents,
            total: page.total,
            next,
        })
    }

    /// The distinct reported `key=value` pairs and `service_name` values of the fleet, each sorted,
    /// at most 1000 of each
    /// (API-lists-paged-by-cursor §7):
    /// from memory on a store this Server alone writes, through the port on a shared one.
    ///
    /// # Errors
    /// Returns an error when the shared store cannot be read.
    pub fn reported_values(&self) -> Result<crate::domain::agent_store::ReportedValues, String> {
        let limit = crate::domain::listing::MAX_LIMIT;
        if self.agent_store.is_shared() {
            return self.agent_store.reported_values(limit);
        }
        let fleet = self.fleet.lock().expect("fleet lock");
        let derived: Vec<crate::domain::listing::Derived> = fleet
            .iter()
            .map(|(uid, record)| crate::domain::listing::derive(&record.source(uid)))
            .collect();
        Ok(crate::domain::agent_store::ReportedValues::of(
            &derived, limit,
        ))
    }

    /// A record a page read, placed as the store found it: under the Client Agent it named, and
    /// with the values of the Host it arrived over, from this instance's register.
    fn placed_as_found(&self, found: crate::domain::agent_store::PagedAgent) -> AgentRecord {
        let mut record = AgentRecord::from_persisted(found.stored.record);
        record.connected = found.stored.connected;
        record.holder = found.stored.holder;
        let (host_values, group) = self.locate(&record);
        record.placement = Placement {
            host_values,
            group,
            client_agent: found.client_agent,
            inherited: found.inherited,
            ambiguous: found.ambiguous,
        };
        record
    }

    /// The view of each Agent of `fleet`, in the order of its `instance_uid`.
    fn views(&self, fleet: &HashMap<InstanceUid, AgentRecord>) -> Vec<AgentView> {
        // One copy of the Deployments for the whole view, rather than one per Agent.
        let deployments = self.deployment_store().map(DeploymentStore::snapshot);
        let mut agents: Vec<AgentView> = fleet
            .iter()
            .map(|(uid, record)| self.view_of(deployments.as_ref(), uid, record))
            .collect();
        agents.sort_by(|a, b| a.instance_uid.cmp(&b.instance_uid));
        agents
    }

    /// The view of one Agent, `deployments` the Deployments it is matched against.
    fn view_of(
        &self,
        deployments: Option<&BTreeMap<String, Deployment>>,
        uid: &InstanceUid,
        record: &AgentRecord,
    ) -> AgentView {
        // One derived description for everything below, so a label can never mean one
        // thing for the offer and another for what the view proposes.
        let effective = record.effective_description();
        let desired = self.configs.compose(record.assigned_configurations());
        let claim = match deployments {
            Some(all) => deployment_for(all, effective.as_deref()),
            None => Ok(None),
        };
        let package_conflict = Self::package_conflict(&claim);
        let claimed = claim.ok().flatten();
        // Which channel claims it *now* — the other half of the answer, so "no channel" and
        // "a channel with nothing for me" are not the same empty row
        // (PKG-signed-packages-and-delivery §27).
        let claiming_deployment = claimed.map(|d| d.name.clone()).unwrap_or_default();

        // What a press would release to it now (SRV-deployments-and-pinned-rollouts §9). A
        // conflict, or no channel at all, proposes nothing — `package_conflict` says why.
        let proposed = self
            .packages()
            .zip(claimed)
            .map(|(store, deployment)| self.release(store, deployment, record));
        let matched = proposed
            .iter()
            .flatten()
            .flat_map(|release| release.configurations.keys().cloned())
            .collect();
        let waits = match (&proposed, claimed) {
            (Some(release), Some(deployment)) => {
                waiting(record.assignment.as_ref(), release.as_ref(), deployment)
            }
            _ => Waiting::default(),
        };

        // Why the Package the channel holds is no candidate for an Agent that requires both
        // signatures (SEC-post-quantum-hybrid §26).
        let package_signature_missing = self
            .packages()
            .zip(claimed)
            .and_then(|(store, deployment)| store.pair_missing(deployment, effective.as_deref()));

        let mut view = AgentView::from_record(
            uid,
            record,
            desired.as_ref(),
            matched,
            package_conflict,
            claiming_deployment,
            waits,
            is_stale(record, self.stale_after(), self.clock.now_ms()),
        );
        view.package_signature_missing = package_signature_missing;
        view
    }
}

/// What the list of Agents is asked
/// (API-lists-paged-by-cursor §3–§6).
#[derive(Clone, Debug, Default)]
pub struct AgentQuery {
    pub filter: crate::domain::listing::AgentFilter,
    pub sort: crate::domain::listing::AgentSort,
    pub descending: bool,
    /// The position the page starts after; `None` for the first page.
    pub after: Option<crate::domain::listing::Position>,
    pub limit: usize,
}

/// One page of the list of Agents.
pub struct AgentListing {
    pub agents: Vec<AgentView>,
    /// How many Agents match the filters.
    pub total: usize,
    /// Where the next page starts, when another follows.
    pub next: Option<crate::domain::listing::Position>,
}

/// The Agents one Host carries, and the name it is shown by (SRV-fleet-record-agents-hosts §24).
#[derive(Default)]
pub struct HostAgents {
    /// The `host.name` its Client Agent reports; `None` for a Gateway, and while it has no single
    /// Client Agent.
    pub name: Option<String>,
    pub agents: Vec<HostAgentView>,
}

/// One Agent under the Host it arrived over (SRV-fleet-record-agents-hosts §24): enough to group it
/// by its Client Agent.
pub struct HostAgentView {
    pub instance_uid: String,
    pub service_name: String,
    pub service_instance_name: String,
    /// The `host.name` it reports, or empty.
    pub host_name: String,
    /// Whether it is a Client Agent: it reports `supervisor.kind.*`.
    pub client: bool,
    /// The Instance UID of its Client Agent — its own, for the Client Agent — or empty.
    pub client_agent: String,
    /// Behind a Gateway, the machine it is grouped by (`host.id=…` or `host.name=…`); empty on
    /// a direct connection.
    pub machine: String,
    /// Its group holds more than one Client Agent.
    pub ambiguous: bool,
    pub connected: bool,
}

/// One Agent as the REST API and the UI see it.
#[derive(Serialize)]
pub struct AgentView {
    pub instance_uid: String,
    /// The Agent *type* — the Baseline's "reverse FQDN that uniquely identifies the Agent type"
    /// (CLT-client-measures). For a Supervisor-backed Agent this is the type its Supervisor states,
    /// never one its Managed Process reports, so every Agent of one configured type reports the
    /// same value. It answers "what is this", never "which one is this": that is
    /// [`service_instance_name`](Self::service_instance_name).
    pub service_name: String,
    /// The operator's name for this Agent — the `[[supervisor]]` block's `name`
    /// (CLT-client-measures). Empty for a foreign OpAMP client that reports no
    /// `service.instance.name`, which is why the UI falls back through the type to the UID rather
    /// than showing a blank row.
    pub service_instance_name: String,
    /// The release the Agent reports — `MAJOR.MINOR.PATCH`, with the pre-release when it is not a
    /// release build (OPS-each-program-stamps-its-version). This is what belongs in a column headed
    /// "Version"; the commit the build came from is [`service_build`](Self::service_build). A
    /// reported value that is not a version at all is passed through unchanged, since a Foreign
    /// Agent numbers itself however it likes.
    pub service_version: String,
    /// Exactly what the Agent reported, commit metadata and all — the answer to "which build is on
    /// that host", which is a question a fleet exists to answer
    /// (OPS-each-program-stamps-its-version).
    pub service_build: String,
    /// The reported `os.description` (e.g. "Ubuntu 24.04.2 LTS"), falling back to `os.type`.
    pub os: String,
    /// The platform this Agent is offered packages for, `os.type`-`host.arch` as the offer reads
    /// and folds them (`linux-amd64`), an identifying copy standing in for a non-identifying one;
    /// empty when it reports neither, so it is offered no package. The fleet search finds the
    /// Agent by this value.
    pub platform: String,
    /// Every reported identifying attribute — what a Selector can match on
    /// (SRV-configurations-compose-one-map).
    pub identifying_attributes: BTreeMap<String, String>,
    /// Every reported non-identifying attribute — Selectors match these too.
    pub non_identifying_attributes: BTreeMap<String, String>,
    /// The Configurations a press of the Deployment claiming this Agent would release to it — the
    /// ones it holds that fit this Agent's type (SRV-deployments-and-pinned-rollouts), in name
    /// order. Never what it runs; that is
    /// [`assigned_configurations`](Self::assigned_configurations).
    pub matched_configurations: Vec<String>,
    /// The Configurations rolled out to this Agent (SRV-deployments-and-pinned-rollouts §6), in
    /// name order — what its offer is composed from.
    pub assigned_configurations: Vec<String>,
    /// The Deployment that claims this Agent **now** — whose Selector matches it — or empty when
    /// none does.
    ///
    /// This is not [`assigned_deployment`](Self::assigned_deployment), and the difference is what
    /// tells four states apart that would otherwise look alike
    /// (PKG-signed-packages-and-delivery §27). Empty here with no conflict means the host is in
    /// **no channel**: label it, or give it a `channel` attribute. Set here with nothing assigned
    /// and nothing pending means the channel holds nothing this Agent can take — no Package for its
    /// type, or none for its platform. The operator's next move differs in each case, which is why
    /// the Server says which one it is rather than showing an empty row three ways.
    pub deployment: String,
    /// The Deployment this Agent's release went **through**
    /// (SRV-deployments-and-pinned-rollouts §6), or empty when nothing has been rolled out to it.
    /// Pinned as of that act, so it may name a channel that no longer claims this Agent.
    pub assigned_deployment: String,
    /// The Package rolled out to this Agent (SRV-deployments-and-pinned-rollouts), as
    /// `<agent type>@<version>`, or empty.
    ///
    /// It is pinned as of the act that released it: re-aiming its Deployment afterwards, or
    /// putting a newer Package in that channel, changes what is *proposed* and never what this
    /// Agent was already given.
    pub assigned_package: String,
    /// The Configurations waiting for a rollout act toward this Agent
    /// (SRV-deployments-and-pinned-rollouts §8):
    /// one its Deployment holds and it is not assigned (`change: "new"`), one whose
    /// saved revision differs from the assigned one (`change: "update"`), one assigned that the
    /// next press drops from a release that keeps something else (`change: "remove"`), or one
    /// assigned while the release holds nothing for the Agent, so the press leaves it with no
    /// assignment and it keeps running what it runs (`change: "kept"`). The Server never acts on
    /// this by itself.
    pub pending_configurations: Vec<PendingConfigurationView>,
    /// The Package waiting for a rollout act toward this Agent
    /// (SRV-deployments-and-pinned-rollouts §8) — at most one:
    /// the candidate of the Deployment that claims it, when that is not what it is assigned, or
    /// the assigned one the next press drops (`change: "remove"`, or `"kept"` as for a
    /// Configuration).
    pub pending_packages: Vec<PendingPackageView>,
    /// The Deployment the next press releases through, when the assignment names another one or
    /// none (SRV-deployments-and-pinned-rollouts §9); empty otherwise. A release whose content is
    /// unchanged still moves the assignment to the claiming Deployment.
    pub pending_deployment: String,
    /// Hex hash of the composed configuration this Agent should run; empty when it is assigned
    /// nothing.
    pub desired_hash: String,
    /// The Capability Set this Agent declared, as capability names from the Baseline's
    /// `AgentCapabilities` (see docs/CONFORMANCE.md).
    pub capabilities: Vec<String>,
    /// The Agent's available components (top-level names, sorted); empty until reported.
    pub available_components: Vec<String>,
    /// The Agent's package installations (PKG-signed-packages-and-delivery), in name order; empty
    /// until reported.
    pub packages: Vec<PackageStatusView>,
    /// The last command an operator gave the Agent and where it stands (opamp-spec v0.21.0);
    /// `None` when there was none.
    pub last_command: Option<CommandView>,
    /// Why this Agent is proposed nothing — more than one Deployment claims it, and an Agent
    /// belongs to at most one (PKG-signed-packages-and-delivery §28). The message names every
    /// Deployment in the way. Absent when at most one claims it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub package_conflict: Option<String>,
    /// Why the Package the claiming Deployment holds for this Agent's type is no candidate for it:
    /// the Agent reports that its Client holds both package keys, and the entry for its Platform
    /// carries no ML-DSA-65 signature (SEC-post-quantum-hybrid §26). Absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub package_signature_missing: Option<String>,
    /// What the Agent said about the *offer* rather than about a package it holds — an offer it
    /// refuses outright has no package status to carry the reason, and the Client's own Agent
    /// refusing a package it was not configured to take (CLT-self-update-one-lifecycle) is exactly
    /// that case. Empty when the Agent has nothing to complain about.
    pub package_error: String,
    pub transport: String,
    pub connected: bool,
    pub healthy: bool,
    pub health_status: String,
    /// Why the Agent is unhealthy — `ComponentHealth.last_error`, which the Baseline says SHOULD
    /// be set when `healthy` is false. Empty when the Agent is healthy or gave no reason.
    pub health_error: String,
    pub effective_config: String,
    pub remote_config_status: String,
    pub remote_config_error: String,
    pub in_sync: bool,
    pub sequence_num: u64,
    pub last_seen_ms: u64,
    /// Nothing has been heard from this Agent for longer than its staleness budget
    /// (SRV-fleet-record-agents-hosts).
    ///
    /// Beside [`connected`](Self::connected), never instead of it: that one says a connection
    /// carrying this Agent is open — behind a Gateway, the *Gateway's* — and this one says whether
    /// the Agent itself is still talking. `connected: true, stale: true` is precisely the gatewayed
    /// case, and precisely what an operator needs to be told.
    ///
    /// Only an Agent declaring `ReportsHeartbeat` can be stale: that capability is the promise that
    /// makes silence mean something. Derived on read, never stored.
    pub stale: bool,
    /// The operator's labels on this Agent (SRV-fleet-record-agents-hosts) — matched by Selectors
    /// exactly like a reported attribute, but set here rather than in `supervisor.toml` on the
    /// host, so moving a host between rollout channels is an API call instead of an edit and a
    /// restart.
    pub labels: BTreeMap<String, String>,
    /// Labels this Agent's own reports shadow: set, matching nothing, and therefore doing nothing.
    ///
    /// Reported attributes always win (SRV-fleet-record-agents-hosts) — they decide which artifact
    /// fits this machine. A collision is refused when the label is set, so this fills only when an
    /// Agent *starts* reporting a key that was labelled earlier. Shown rather than dropped in
    /// silence.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub shadowed_labels: Vec<String>,
    /// Labels stored with a key in `fleet.` or `supervisor.`, which no label may speak in
    /// (SRV-fleet-record-agents-hosts §20): ignored by every Selector and by
    /// package matching, and inherited by no Agent. Listed rather than dropped in silence; the next
    /// label set put without them removes them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ignored_labels: Vec<String>,
    /// The labels of this Agent's Client Agent, which hold for it below its own
    /// (SRV-fleet-record-agents-hosts §19); empty for the Client Agent itself, for an Agent whose
    /// Client the Server cannot tell, and for an ambiguous one.
    pub inherited_labels: BTreeMap<String, String>,
    /// The Instance UID of this Agent's Client Agent — its own, for the Client Agent — or empty
    /// when the Server cannot tell.
    pub client_agent: String,
    /// The group this Agent's Client is recognised in holds more than one Client Agent, so it
    /// inherits nothing (SRV-fleet-record-agents-hosts §19).
    pub ambiguous: bool,
    /// The Host this Agent last arrived over (SRV-fleet-record-agents-hosts §16), or empty. Behind
    /// a Gateway, the Gateway's.
    pub host: String,
    /// The instance id of the instance that holds it under a live lease
    /// (SRV-instances-share-one-database §13);
    /// empty without one, and always on the filesystem store.
    pub holder: String,
    /// The host name that instance's lease records; empty when `holder` is.
    pub holder_host: String,
    /// The `fleet.host.*` values its effective description takes from that Host
    /// (SRV-fleet-record-agents-hosts §18); empty behind a Gateway.
    pub host_attributes: BTreeMap<String, String>,
    /// Reported attributes in the Server's `fleet.` space, left out of what Selectors match
    /// (SRV-fleet-record-agents-hosts §20).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ignored_attributes: Vec<String>,
}

/// The last command of an Agent as the REST API and UI see it (opamp-spec v0.21.0).
#[derive(Serialize)]
pub struct CommandView {
    /// Its identifier, a UUID v7.
    pub id: String,
    /// `restart`.
    pub kind: String,
    /// `queued`, `sent`, `executing`, `completed`, `failed`, or `unsupported`.
    pub state: String,
    /// The Agent's reason with `failed` or `unsupported`; empty otherwise.
    pub error: String,
    /// When it reached its state, in milliseconds since the Unix epoch.
    pub at_ms: u64,
}

impl CommandView {
    fn of(command: &crate::domain::commands::LastCommand) -> Self {
        CommandView {
            id: command.id.clone(),
            kind: command.kind.as_str().to_string(),
            state: command.state.as_str().to_string(),
            error: command.error.clone(),
            at_ms: command.at_ms,
        }
    }
}

/// One package's installation state as the REST API and UI see it
/// (PKG-signed-packages-and-delivery).
#[derive(Serialize)]
pub struct PackageStatusView {
    pub name: String,
    /// The version the Agent has installed; empty if it has none.
    pub version: String,
    /// `Downloading`, `Installing`, `Installed`, `InstallPending`, `InstallFailed`,
    /// `Uninstalling`, or `UninstallFailed`.
    pub status: String,
    /// The failure reason when `status` is `InstallFailed` or `UninstallFailed`.
    pub error: String,
    /// How far the artifact download has got, as a percentage. Present only while `Downloading`,
    /// and only when the download source stated a size.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub download_percent: Option<f64>,
    /// The download's current rate in bytes per second. Present only while `Downloading`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub download_bytes_per_second: Option<f64>,
}

impl PackageStatusView {
    pub(crate) fn from_status(status: &hivevm_opamp::proto::PackageStatus) -> Self {
        let name = crate::domain::listing::package_status_name(status.status);
        // The Baseline carries these only with `Downloading`, and a percentage of zero means the
        // source never said how big the artifact is — not that nothing has arrived.
        let details = status.download_details.filter(|_| name == "Downloading");
        PackageStatusView {
            name: status.name.clone(),
            version: status.agent_has_version.clone(),
            status: name.to_string(),
            error: status.error_message.clone(),
            download_percent: details
                .map(|d| d.download_percent)
                .filter(|percent| *percent > 0.0),
            download_bytes_per_second: details.map(|d| d.download_bytes_per_second),
        }
    }
}

impl AgentView {
    #[allow(clippy::too_many_arguments)]
    fn from_record(
        uid: &InstanceUid,
        record: &AgentRecord,
        desired: Option<&DesiredConfig>,
        matched_configurations: Vec<String>,
        package_conflict: Option<String>,
        claiming_deployment: String,
        waits: Waiting,
        stale: bool,
    ) -> Self {
        let shown = crate::domain::listing::display_values(
            record.description.as_ref(),
            record.remote_config_status.as_ref(),
        );
        let status = record.remote_config_status.as_ref();
        // In sync means: runs exactly the composed set — trivially true when nothing matches,
        // since an unmatched Agent is deliberately left alone (goal 9).
        let in_sync = match desired {
            None => true,
            Some(d) => {
                status.map(|s| s.last_remote_config_hash.as_slice()) == Some(d.hash.as_slice())
            }
        };
        AgentView {
            instance_uid: uid.to_string(),
            service_name: shown.service_name,
            service_instance_name: shown.instance_name,
            // What the Agent said, and what a reader of a table wants out of it
            // (OPS-each-program-stamps-its-version).
            service_version: shown.version,
            service_build: shown.build,
            os: shown.os,
            platform: shown.platform,
            identifying_attributes: shown.identifying,
            non_identifying_attributes: shown.non_identifying,
            matched_configurations,
            assigned_configurations: record.assigned_configurations().keys().cloned().collect(),
            deployment: claiming_deployment,
            assigned_deployment: record
                .assignment
                .as_ref()
                .map(|a| a.deployment.clone())
                .unwrap_or_default(),
            assigned_package: record
                .assigned_package()
                .map(PackageId::to_string)
                .unwrap_or_default(),
            pending_configurations: waits.configurations,
            pending_packages: waits.packages,
            pending_deployment: waits.deployment,
            desired_hash: desired.map(|d| hex::encode(&d.hash)).unwrap_or_default(),
            capabilities: capability_names(record.capabilities),
            available_components: record
                .available_components
                .as_ref()
                .map(|ac| {
                    let mut names: Vec<String> = ac.components.keys().cloned().collect();
                    names.sort_unstable();
                    names
                })
                .unwrap_or_default(),
            package_conflict,
            package_signature_missing: None,
            package_error: record
                .package_statuses
                .as_ref()
                .map(|s| s.error_message.clone())
                .unwrap_or_default(),
            last_command: record.last_command.as_ref().map(CommandView::of),
            packages: record
                .package_statuses
                .as_ref()
                .map(|s| {
                    let mut views: Vec<PackageStatusView> = s
                        .packages
                        .values()
                        .map(PackageStatusView::from_status)
                        .collect();
                    views.sort_by(|a, b| a.name.cmp(&b.name));
                    views
                })
                .unwrap_or_default(),
            transport: record.transport.as_str().to_string(),
            connected: record.connected,
            healthy: record.health.as_ref().map(|h| h.healthy).unwrap_or(false),
            health_status: record
                .health
                .as_ref()
                .map(|h| h.status.clone())
                .unwrap_or_default(),
            health_error: record
                .health
                .as_ref()
                .map(|h| h.last_error.clone())
                .unwrap_or_default(),
            effective_config: record.effective_config.clone().unwrap_or_default(),
            remote_config_status: shown.config.to_string(),
            remote_config_error: status.map(|s| s.error_message.clone()).unwrap_or_default(),
            in_sync,
            sequence_num: record.sequence_num,
            last_seen_ms: record.last_seen_ms,
            stale,
            shadowed_labels: crate::domain::labels::shadowed(
                record.description.as_ref(),
                &record.labels,
            ),
            ignored_labels: crate::domain::labels::ignored_labels(&record.labels),
            labels: record.labels.clone(),
            inherited_labels: record.placement.inherited.clone(),
            client_agent: record
                .placement
                .client_agent
                .map(|uid| uid.to_string())
                .unwrap_or_default(),
            ambiguous: record.placement.ambiguous,
            host: record.host.clone().unwrap_or_default(),
            holder: record
                .holder
                .as_ref()
                .map(|holder| holder.instance_id.clone())
                .unwrap_or_default(),
            holder_host: record
                .holder
                .as_ref()
                .map(|holder| holder.host.clone())
                .unwrap_or_default(),
            host_attributes: record.placement.host_values.clone(),
            ignored_attributes: crate::domain::labels::ignored(record.description.as_ref()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fleet::fixtures::*;
    use crate::trust::revocation::Revocations;
    use hivevm_opamp::proto::{AgentDescription, KeyValue, RemoteConfigStatus};
    use std::sync::atomic::AtomicU64;
    use std::sync::Arc;

    /// The fleet view says why a Package is no candidate for an Agent that requires both
    /// signatures: the entry for its Platform carries no ML-DSA-65 signature. Once it does, the
    /// Package waits for the press; an Agent without the attribute is never told
    /// (SEC-post-quantum-hybrid §26).
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn the_view_says_the_ml_dsa_signature_is_missing_for_an_agent_with_both_keys() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (state, _, id) = delivering_fleet(dir.path());
        let described = |hybrid: bool| {
            let attr = hivevm_opamp::attributes::string_attr;
            let mut non_identifying = vec![attr("os.type", "linux"), attr("host.arch", "amd64")];
            if hybrid {
                non_identifying.push(attr(
                    fleet_protocol::package::SIGNATURE_ATTRIBUTE,
                    fleet_protocol::package::SIGNATURE_HYBRID,
                ));
            }
            let mut record = record_with(0);
            record.description = Some(AgentDescription {
                identifying_attributes: vec![attr("service.name", "otelcol")],
                non_identifying_attributes: non_identifying,
            });
            insert(&state, record)
        };
        let both = described(true);
        let plain = described(false);

        let missing = view(&state, &both)
            .package_signature_missing
            .expect("the view says why");
        assert!(missing.contains("ML-DSA-65 signature"), "{missing}");
        assert!(
            view(&state, &both).pending_packages.is_empty(),
            "no candidate"
        );
        assert!(view(&state, &plain).package_signature_missing.is_none());
        assert_eq!(view(&state, &plain).pending_packages.len(), 1);

        state
            .put_package_entry_signatures(
                &id,
                &linux(),
                vec![1; 64],
                Some(vec![2; hivevm_pki::ML_DSA_65_SIGNATURE_LEN]),
            )
            .expect("the pair");
        assert!(view(&state, &both).package_signature_missing.is_none());
        assert_eq!(view(&state, &both).pending_packages.len(), 1);
    }

    /// What an operator sees while a package is on the wire. A status the view does not know
    /// reads as "Unknown", which is worse than useless during a rollout — so `Downloading` and
    /// its progress are part of the view, and the progress belongs to that status alone.
    #[test]
    fn the_package_view_shows_a_download_in_progress() {
        use hivevm_opamp::proto::{PackageDownloadDetails, PackageStatus, PackageStatusEnum};

        let downloading = PackageStatusView::from_status(&PackageStatus {
            name: "otelcol".to_string(),
            status: PackageStatusEnum::Downloading as i32,
            download_details: Some(PackageDownloadDetails {
                download_percent: 42.5,
                download_bytes_per_second: 1_048_576.0,
            }),
            ..Default::default()
        });
        assert_eq!(downloading.status, "Downloading");
        assert_eq!(downloading.download_percent, Some(42.5));
        assert_eq!(downloading.download_bytes_per_second, Some(1_048_576.0));

        // A percentage is only meaningful when the source stated a size; zero means it did not.
        let sizeless = PackageStatusView::from_status(&PackageStatus {
            name: "otelcol".to_string(),
            status: PackageStatusEnum::Downloading as i32,
            download_details: Some(PackageDownloadDetails {
                download_percent: 0.0,
                download_bytes_per_second: 2048.0,
            }),
            ..Default::default()
        });
        assert_eq!(sizeless.download_percent, None);
        assert_eq!(sizeless.download_bytes_per_second, Some(2048.0));

        // Every other status carries no progress, whatever the Agent sent.
        let installing = PackageStatusView::from_status(&PackageStatus {
            name: "otelcol".to_string(),
            status: PackageStatusEnum::Installing as i32,
            download_details: Some(PackageDownloadDetails {
                download_percent: 99.0,
                download_bytes_per_second: 1.0,
            }),
            ..Default::default()
        });
        assert_eq!(installing.status, "Installing");
        assert_eq!(installing.download_percent, None);
        assert_eq!(installing.download_bytes_per_second, None);
    }

    // ---- The list of Agents, a page at a time, alike on every store ----

    /// A fleet whose clock is `now`, its host register and its records on files in `dir`.
    fn listed_on_files(dir: &std::path::Path, now: &Arc<AtomicU64>) -> AppState {
        let revocations = Revocations::open(
            Box::new(crate::stores::fs::FsLedgerStore::open(dir).expect("ledger")),
            Arc::new(crate::clock::SystemClock),
            Vec::new(),
        )
        .expect("revocations");
        AppState::with_stores(
            Box::new(crate::stores::fs::FsAgentStore::open(dir).expect("agents")),
            Box::new(crate::stores::fs::FsConfigBackend::open(dir).expect("configs")),
            Box::new(Manual(now.clone())),
        )
        .expect("state")
        .with_revocations(Some(Arc::new(revocations)))
    }

    /// The list of Agents on the filesystem store, cut from memory.
    /// Verifies: API-lists-paged-by-cursor
    #[test]
    fn the_list_of_agents_filters_sorts_and_pages_on_the_filesystem() {
        let dir = tempfile::tempdir().expect("tempdir");
        let now = Arc::new(AtomicU64::new(1_000_000_000));
        let state = listed_on_files(dir.path(), &now);
        listed_fleet(&state, &now);
        the_list_answers(&state);
    }

    /// The view names the platform an Agent is offered packages for as the offer reads it: folded
    /// to the canonical tokens, an identifying copy standing in, empty when it reports neither. The
    /// Agents tab shows it and the fleet search finds the Agent by it (API-lists-paged-by-cursor,
    /// PKG-signed-packages-and-delivery).
    /// Verifies: API-lists-paged-by-cursor, PKG-signed-packages-and-delivery
    #[test]
    fn the_view_names_the_platform_the_offer_reads() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = hosted_fleet(dir.path());
        let none = crate::trust::revocation::SubjectValues::default;
        let (raw, identifying, silent) = (
            InstanceUid([0xc1; 16]),
            InstanceUid([0xc2; 16]),
            InstanceUid([0xc3; 16]),
        );
        let service = [("service.name", "otelcol")];
        let in_identifying = [
            ("service.name", "otelcol"),
            ("os.type", "macos"),
            ("host.arch", "aarch64"),
        ];
        report_listed(
            &state,
            "h1",
            none(),
            raw,
            1,
            0,
            &service,
            &[("os.type", "linux"), ("host.arch", "x86_64")],
        );
        report_listed(
            &state,
            "h2",
            none(),
            identifying,
            1,
            0,
            &in_identifying,
            &[],
        );
        report_listed(&state, "h3", none(), silent, 1, 0, &service, &[]);
        assert_eq!(view(&state, &raw).platform, "linux-amd64");
        assert_eq!(view(&state, &identifying).platform, "darwin-arm64");
        assert_eq!(view(&state, &silent).platform, "");
    }

    /// What an Agent's listed record is sorted, filtered and searched by and what its view shows
    /// are one derivation: the service name, the instance name, the version, the OS (its
    /// description, else its type), the platform and the configuration status agree
    /// (API-lists-paged-by-cursor, OPS-each-program-stamps-its-version).
    /// Verifies: API-lists-paged-by-cursor, OPS-each-program-stamps-its-version
    #[test]
    fn an_agents_listed_record_and_its_view_show_the_same_values() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = hosted_fleet(dir.path());
        let pairs = |pairs: &[(&str, &str)]| -> Vec<KeyValue> {
            pairs
                .iter()
                .map(|(key, value)| hivevm_opamp::attributes::string_attr(key, value))
                .collect()
        };
        let described = |identifying: &[(&str, &str)], non_identifying: &[(&str, &str)]| {
            Some(AgentDescription {
                identifying_attributes: pairs(identifying),
                non_identifying_attributes: pairs(non_identifying),
            })
        };
        let status = |status: hivevm_opamp::proto::RemoteConfigStatuses| {
            Some(RemoteConfigStatus {
                status: status as i32,
                ..Default::default()
            })
        };
        let mut described_os = record_with(0);
        described_os.description = described(
            &[
                ("service.name", "otelcol"),
                ("service.version", "1.2.3-rc.1+abc123"),
            ],
            &[
                ("service.instance.name", "edge-1"),
                ("os.description", "Debian 12"),
                ("os.type", "linux"),
                ("host.arch", "x86_64"),
            ],
        );
        described_os.remote_config_status =
            status(hivevm_opamp::proto::RemoteConfigStatuses::Failed);
        let mut typed_os = record_with(0);
        typed_os.description = described(
            &[
                ("service.name", "metrics-agent"),
                ("service.version", "0.9.0"),
                ("host.arch", "aarch64"),
            ],
            &[("service.instance.name", "edge-2"), ("os.type", "windows")],
        );
        typed_os.remote_config_status = status(hivevm_opamp::proto::RemoteConfigStatuses::Applied);
        let (first, second) = (InstanceUid([0xd1; 16]), InstanceUid([0xd2; 16]));
        for (uid, record) in [(first, described_os), (second, typed_os)] {
            state.fleet.lock().expect("fleet lock").insert(uid, record);
        }
        for uid in [first, second] {
            let derived = {
                let fleet = state.fleet.lock().expect("fleet lock");
                crate::domain::listing::derive(&fleet[&uid].source(&uid))
            };
            let shown = view(&state, &uid);
            let searched: Vec<&str> = derived.search.lines().collect();
            assert!(!shown.service_instance_name.is_empty() && !shown.platform.is_empty());
            assert_eq!(derived.service_name, shown.service_name);
            assert_eq!(derived.name, shown.service_instance_name);
            assert!(searched.contains(&shown.service_instance_name.to_lowercase().as_str()));
            assert_eq!(derived.version, shown.service_version);
            assert_eq!(derived.os, shown.os);
            assert!(searched.contains(&shown.platform.as_str()));
            assert_eq!(derived.config, shown.remote_config_status);
        }
        assert_eq!(view(&state, &first).os, "Debian 12");
        assert_eq!(view(&state, &first).service_version, "1.2.3-rc.1");
        assert_eq!(view(&state, &first).remote_config_status, "FAILED");
        assert_eq!(view(&state, &second).os, "windows");
        assert_eq!(view(&state, &second).platform, "windows-arm64");
        assert_eq!(view(&state, &second).remote_config_status, "APPLIED");
    }

    /// The Hosts view shows an Agent's service name and instance name as its listed record does:
    /// the service name only from the identifying attributes, the instance name only from the
    /// non-identifying ones (CLT-client-measures §1 and §2), so an Agent that reports either in the
    /// other set shows it in neither view.
    /// Verifies: CLT-client-measures, SRV-fleet-record-agents-hosts
    #[test]
    fn the_hosts_view_shows_an_agents_names_as_its_listed_record() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = hosted_fleet(dir.path());
        let pairs = |pairs: &[(&str, &str)]| -> Vec<KeyValue> {
            pairs
                .iter()
                .map(|(key, value)| hivevm_opamp::attributes::string_attr(key, value))
                .collect()
        };
        let mut placed = record_with(0);
        placed.host = Some("h1".to_string());
        placed.description = Some(AgentDescription {
            identifying_attributes: pairs(&[("service.name", "otelcol")]),
            non_identifying_attributes: pairs(&[("service.instance.name", "edge-1")]),
        });
        let mut swapped = record_with(0);
        swapped.host = Some("h1".to_string());
        swapped.description = Some(AgentDescription {
            identifying_attributes: pairs(&[("service.instance.name", "edge-2")]),
            non_identifying_attributes: pairs(&[("service.name", "metrics-agent")]),
        });
        let (first, second) = (InstanceUid([0xe1; 16]), InstanceUid([0xe2; 16]));
        for (uid, record) in [(first, placed), (second, swapped)] {
            state.fleet.lock().expect("fleet lock").insert(uid, record);
        }
        let hosts = state.host_agents().expect("hosts");
        let shown = |uid: InstanceUid| {
            let agent = hosts["h1"]
                .agents
                .iter()
                .find(|agent| agent.instance_uid == uid.to_string())
                .expect("on h1");
            (
                agent.service_name.clone(),
                agent.service_instance_name.clone(),
            )
        };
        for uid in [first, second] {
            let derived = {
                let fleet = state.fleet.lock().expect("fleet lock");
                crate::domain::listing::derive(&fleet[&uid].source(&uid))
            };
            assert_eq!(shown(uid).0, derived.service_name);
        }
        assert_eq!(shown(first), ("otelcol".to_string(), "edge-1".to_string()));
        assert_eq!(shown(second), (String::new(), String::new()));
    }
}
