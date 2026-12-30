//! The fleet's Agents: the list a page at a time, the reported attributes, and the acts on one
//! Agent — restart, labels, a rollout of its own and forget.

use super::*;

/// One Agent as the REST API and the UI see it.
#[derive(Serialize, ToSchema)]
#[schema(as = AgentView)]
pub(super) struct AgentResponse {
    instance_uid: String,
    /// The Agent *type* — the Baseline's "reverse FQDN that uniquely identifies the Agent type"
    /// (CLT-client-measures). For a Supervisor-backed Agent this is the type its Supervisor states,
    /// never one its Managed Process reports, so every Agent of one configured type reports the
    /// same value. It answers "what is this", never "which one is this": that is
    /// [`service_instance_name`](Self::service_instance_name).
    service_name: String,
    /// The operator's name for this Agent — the `[[supervisor]]` block's `name`
    /// (CLT-client-measures). Empty for a foreign OpAMP client that reports no
    /// `service.instance.name`, which is why the UI falls back through the type to the UID rather
    /// than showing a blank row.
    service_instance_name: String,
    /// The release the Agent reports — `MAJOR.MINOR.PATCH`, with the pre-release when it is not a
    /// release build (OPS-each-program-stamps-its-version). This is what belongs in a column headed
    /// "Version"; the commit the build came from is [`service_build`](Self::service_build). A
    /// reported value that is not a version at all is passed through unchanged, since a Foreign
    /// Agent numbers itself however it likes.
    service_version: String,
    /// Exactly what the Agent reported, commit metadata and all — the answer to "which build is on
    /// that host", which is a question a fleet exists to answer
    /// (OPS-each-program-stamps-its-version).
    service_build: String,
    /// The reported `os.description` (e.g. "Ubuntu 24.04.2 LTS"), falling back to `os.type`.
    os: String,
    /// The platform this Agent is offered packages for, `os.type`-`host.arch` as the offer reads
    /// and folds them (`linux-amd64`), an identifying copy standing in for a non-identifying one;
    /// empty when it reports neither, so it is offered no package. The fleet search finds the
    /// Agent by this value.
    platform: String,
    /// Every reported identifying attribute — what a Selector can match on
    /// (SRV-configurations-compose-one-map).
    identifying_attributes: BTreeMap<String, String>,
    /// Every reported non-identifying attribute — Selectors match these too.
    non_identifying_attributes: BTreeMap<String, String>,
    /// The Configurations a press of the Deployment claiming this Agent would release to it — the
    /// ones it holds that fit this Agent's type (SRV-deployments-and-pinned-rollouts), in name
    /// order. Never what it runs; that is
    /// [`assigned_configurations`](Self::assigned_configurations).
    matched_configurations: Vec<String>,
    /// The Configurations rolled out to this Agent (SRV-deployments-and-pinned-rollouts §6), in
    /// name order — what its offer is composed from.
    assigned_configurations: Vec<String>,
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
    deployment: String,
    /// The Deployment this Agent's release went **through**
    /// (SRV-deployments-and-pinned-rollouts §6), or empty when nothing has been rolled out to it.
    /// Pinned as of that act, so it may name a channel that no longer claims this Agent.
    assigned_deployment: String,
    /// The Package rolled out to this Agent (SRV-deployments-and-pinned-rollouts), as
    /// `<agent type>@<version>`, or empty.
    ///
    /// It is pinned as of the act that released it: re-aiming its Deployment afterwards, or
    /// putting a newer Package in that channel, changes what is *proposed* and never what this
    /// Agent was already given.
    assigned_package: String,
    /// The Configurations waiting for a rollout act toward this Agent
    /// (SRV-deployments-and-pinned-rollouts §8):
    /// one its Deployment holds and it is not assigned (`change: "new"`), one whose
    /// saved revision differs from the assigned one (`change: "update"`), one assigned that the
    /// next press drops from a release that keeps something else, applying the smaller map
    /// (`change: "remove"`), or one assigned while the Deployment releases nothing to this Agent
    /// any more, so the next press leaves it with no assignment and it keeps running what it runs
    /// (`change: "kept"`). The Server never acts on this by itself.
    pending_configurations: Vec<PendingConfigurationResponse>,
    /// The Package waiting for a rollout act toward this Agent
    /// (SRV-deployments-and-pinned-rollouts §8) — at most one:
    /// the candidate of the Deployment that claims it, when that is not what it is assigned, or
    /// the assigned one the next press drops (`change: "remove"`, or `"kept"` as for a
    /// Configuration).
    pending_packages: Vec<PendingPackageResponse>,
    /// The Deployment the next press releases through, when the assignment names another one or
    /// none (SRV-deployments-and-pinned-rollouts §9); empty otherwise. Set alone, it says the press
    /// moves only the assignment over to the claiming Deployment, with the same content.
    pending_deployment: String,
    /// Hex hash of the composed configuration this Agent should run; empty when it is assigned
    /// nothing.
    desired_hash: String,
    /// The Capability Set this Agent declared, as capability names from the Baseline's
    /// `AgentCapabilities` (see docs/CONFORMANCE.md).
    capabilities: Vec<String>,
    /// The Agent's available components (top-level names, sorted); empty until reported.
    available_components: Vec<String>,
    /// The Agent's package installations (PKG-signed-packages-and-delivery), in name order; empty
    /// until reported.
    packages: Vec<PackageStatusResponse>,
    /// The last command an operator gave the Agent and where it stands (opamp-spec v0.21.0).
    /// Absent when there was none.
    #[serde(skip_serializing_if = "Option::is_none")]
    last_command: Option<CommandResponse>,
    /// Why this Agent is proposed nothing — more than one Deployment claims it, and an Agent
    /// belongs to at most one (PKG-signed-packages-and-delivery §28). The message names every
    /// Deployment in the way. Absent when at most one claims it.
    #[serde(skip_serializing_if = "Option::is_none")]
    package_conflict: Option<String>,
    /// Why the Package the claiming Deployment holds for this Agent's type is no candidate for it:
    /// the Agent reports `opamp_fleet.package.signature = ed25519+ml-dsa-65`, and the entry for its
    /// Platform carries no ML-DSA-65 signature (SEC-post-quantum-hybrid §26). Absent
    /// otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    package_signature_missing: Option<String>,
    /// What the Agent said about the *offer* rather than about a package it holds — an offer it
    /// refuses outright has no package status to carry the reason, and the Client's own Agent
    /// refusing a package it was not configured to take (CLT-self-update-one-lifecycle) is exactly
    /// that case. Empty when the Agent has nothing to complain about.
    package_error: String,
    transport: String,
    connected: bool,
    healthy: bool,
    health_status: String,
    /// Why the Agent is unhealthy — `ComponentHealth.last_error`, which the Baseline says SHOULD
    /// be set when `healthy` is false. Empty when the Agent is healthy or gave no reason.
    health_error: String,
    effective_config: String,
    remote_config_status: String,
    remote_config_error: String,
    in_sync: bool,
    sequence_num: u64,
    last_seen_ms: u64,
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
    stale: bool,
    /// The operator's labels on this Agent (SRV-fleet-record-agents-hosts) — matched by Selectors
    /// exactly like a reported attribute, but set here rather than in `supervisor.toml` on the
    /// host, so moving a host between rollout channels is an API call instead of an edit and a
    /// restart.
    labels: BTreeMap<String, String>,
    /// Labels this Agent's own reports shadow: set, matching nothing, and therefore doing nothing.
    ///
    /// Reported attributes always win (SRV-fleet-record-agents-hosts) — they decide which artifact
    /// fits this machine. A collision is refused when the label is set, so this fills only when an
    /// Agent *starts* reporting a key that was labelled earlier. Shown rather than dropped in
    /// silence.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    shadowed_labels: Vec<String>,
    /// Labels stored with a key in `fleet.` or `supervisor.`, which no label may speak in
    /// (SRV-fleet-record-agents-hosts §20): ignored by every Selector and by
    /// package matching, and inherited by no Agent. Listed rather than dropped in silence; the next
    /// label set put without them removes them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    ignored_labels: Vec<String>,
    /// The labels of this Agent's Client Agent, which hold for it below its own
    /// (SRV-fleet-record-agents-hosts §19); empty for the Client Agent itself, for an Agent whose
    /// Client the Server cannot tell, and for an ambiguous one.
    inherited_labels: BTreeMap<String, String>,
    /// The Instance UID of this Agent's Client Agent — its own, for the Client Agent — or empty
    /// when the Server cannot tell.
    client_agent: String,
    /// The group this Agent's Client is recognised in holds more than one Client Agent, so it
    /// inherits nothing (SRV-fleet-record-agents-hosts §19).
    ambiguous: bool,
    /// The Host this Agent last arrived over (SRV-fleet-record-agents-hosts §16), or empty. Behind
    /// a Gateway, the Gateway's.
    host: String,
    /// On PostgreSQL, the instance id of the Server instance that holds this Agent under a live
    /// lease; empty without one, and always on the filesystem store.
    holder: String,
    /// The host name that instance's lease records; empty when `holder` is.
    holder_host: String,
    /// The `fleet.host.*` values Selectors match on this Agent, from the certificate of the Host it
    /// arrived over directly (SRV-fleet-record-agents-hosts §18); empty behind a Gateway.
    host_attributes: BTreeMap<String, String>,
    /// Reported attributes in the Server's `fleet.` space, left out of what Selectors match
    /// (SRV-fleet-record-agents-hosts §20).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    ignored_attributes: Vec<String>,
}

impl From<fleet::AgentView> for AgentResponse {
    fn from(view: fleet::AgentView) -> Self {
        AgentResponse {
            instance_uid: view.instance_uid,
            service_name: view.service_name,
            service_instance_name: view.service_instance_name,
            service_version: view.service_version,
            service_build: view.service_build,
            os: view.os,
            platform: view.platform,
            identifying_attributes: view.identifying_attributes,
            non_identifying_attributes: view.non_identifying_attributes,
            matched_configurations: view.matched_configurations,
            assigned_configurations: view.assigned_configurations,
            deployment: view.deployment,
            assigned_deployment: view.assigned_deployment,
            assigned_package: view.assigned_package,
            pending_configurations: view
                .pending_configurations
                .into_iter()
                .map(Into::into)
                .collect(),
            pending_packages: view.pending_packages.into_iter().map(Into::into).collect(),
            pending_deployment: view.pending_deployment,
            desired_hash: view.desired_hash,
            capabilities: view.capabilities,
            available_components: view.available_components,
            packages: view.packages.into_iter().map(Into::into).collect(),
            last_command: view.last_command.map(Into::into),
            package_conflict: view.package_conflict,
            package_signature_missing: view.package_signature_missing,
            package_error: view.package_error,
            transport: view.transport,
            connected: view.connected,
            healthy: view.healthy,
            health_status: view.health_status,
            health_error: view.health_error,
            effective_config: view.effective_config,
            remote_config_status: view.remote_config_status,
            remote_config_error: view.remote_config_error,
            in_sync: view.in_sync,
            sequence_num: view.sequence_num,
            last_seen_ms: view.last_seen_ms,
            stale: view.stale,
            labels: view.labels,
            shadowed_labels: view.shadowed_labels,
            ignored_labels: view.ignored_labels,
            inherited_labels: view.inherited_labels,
            client_agent: view.client_agent,
            ambiguous: view.ambiguous,
            host: view.host,
            holder: view.holder,
            holder_host: view.holder_host,
            host_attributes: view.host_attributes,
            ignored_attributes: view.ignored_attributes,
        }
    }
}

/// One Configuration waiting for a rollout act toward one Agent
/// (SRV-deployments-and-pinned-rollouts).
#[derive(Serialize, ToSchema)]
#[schema(as = PendingConfigurationView)]
struct PendingConfigurationResponse {
    name: String,
    /// `new` — held by the claiming Deployment and not yet assigned; `update` — the saved
    /// revision differs from the assigned one; `remove` — assigned, and dropped by the next press,
    /// which applies the smaller map; `kept` — assigned, and the next press leaves the Agent with
    /// no assignment, so it keeps running it.
    change: String,
}

impl From<fleet::PendingConfigurationView> for PendingConfigurationResponse {
    fn from(view: fleet::PendingConfigurationView) -> Self {
        PendingConfigurationResponse {
            name: view.name,
            change: view.change,
        }
    }
}

/// The Package waiting for a rollout act toward one Agent (SRV-deployments-and-pinned-rollouts).
#[derive(Serialize, ToSchema)]
#[schema(as = PendingPackageView)]
struct PendingPackageResponse {
    /// The Deployment that would release it — the channel this Agent belongs to.
    deployment: String,
    /// The Agent type this Package is built for — its identity, and its wire name.
    agent_type: String,
    version: String,
    /// What an operator reads: the Agent type and the version together.
    display_name: String,
    /// `new` — nothing is assigned for this Agent type; `update` — another version is; `remove` —
    /// the assigned one, which the next press drops; `kept` — the assigned one, while the next
    /// press leaves the Agent with no assignment.
    change: String,
}

impl From<fleet::PendingPackageView> for PendingPackageResponse {
    fn from(view: fleet::PendingPackageView) -> Self {
        PendingPackageResponse {
            deployment: view.deployment,
            agent_type: view.agent_type,
            version: view.version,
            display_name: view.display_name,
            change: view.change,
        }
    }
}

/// The last command of an Agent and where it stands (opamp-spec v0.21.0).
#[derive(Serialize, ToSchema)]
#[schema(as = CommandView)]
struct CommandResponse {
    /// Its identifier, a UUID v7: the `command_id` the restart call answered.
    id: String,
    /// `restart`.
    kind: String,
    /// `queued` until a connection of the Agent took it, then `sent`; then what the Agent
    /// reported: `executing`, `completed`, `failed`, or `unsupported`.
    state: String,
    /// The Agent's reason with `failed` or `unsupported`; empty otherwise.
    error: String,
    /// When it reached its state, in milliseconds since the Unix epoch.
    at_ms: u64,
}

impl From<fleet::CommandView> for CommandResponse {
    fn from(view: fleet::CommandView) -> Self {
        CommandResponse {
            id: view.id,
            kind: view.kind,
            state: view.state,
            error: view.error,
            at_ms: view.at_ms,
        }
    }
}

/// One package's installation state as the REST API and UI see it
/// (PKG-signed-packages-and-delivery).
#[derive(Serialize, ToSchema)]
#[schema(as = PackageStatusView)]
struct PackageStatusResponse {
    name: String,
    /// The version the Agent has installed; empty if it has none.
    version: String,
    /// `Downloading`, `Installing`, `Installed`, `InstallPending`, `InstallFailed`,
    /// `Uninstalling`, or `UninstallFailed`.
    status: String,
    /// The failure reason when `status` is `InstallFailed` or `UninstallFailed`.
    error: String,
    /// How far the artifact download has got, as a percentage. Present only while `Downloading`,
    /// and only when the download source stated a size.
    #[serde(skip_serializing_if = "Option::is_none")]
    download_percent: Option<f64>,
    /// The download's current rate in bytes per second. Present only while `Downloading`.
    #[serde(skip_serializing_if = "Option::is_none")]
    download_bytes_per_second: Option<f64>,
}

impl From<fleet::PackageStatusView> for PackageStatusResponse {
    fn from(view: fleet::PackageStatusView) -> Self {
        PackageStatusResponse {
            name: view.name,
            version: view.version,
            status: view.status,
            error: view.error,
            download_percent: view.download_percent,
            download_bytes_per_second: view.download_bytes_per_second,
        }
    }
}

/// The fleet, a page at a time where `limit` asks for one: every Agent the Server knows that
/// matches the filters, in the order of `sort`, its reported attributes, and the Configurations
/// currently matching it.
#[utoipa::path(
    get,
    path = "/api/v1/agents",
    tag = "fleet",
    params(
        ("limit" = Option<u32>, Query, description = LIMIT_DOC),
        ("cursor" = Option<String>, Query, description = "The position the page starts after, from the Link of the page before; opaque, passed back unchanged with the same sort and filters"),
        ("q" = Option<String>, Query, description = "A case-insensitive substring of what the UI's filter searches: the names, the status, the OS, the platform, the versions, the attributes and labels, the capabilities and the package statuses"),
        ("selector" = Option<String>, Query, description = "key=value pairs separated by commas, matched as a Deployment's Selector matches an Agent: the Host's values, what it reported, its labels and its Client Agent's"),
        ("connected" = Option<bool>, Query, description = "Only the Agents a connection carries, or only those it does not"),
        ("stale" = Option<bool>, Query, description = "Only the stale Agents, or only those that are not"),
        ("service_name" = Option<String>, Query, description = "Only the Agents of this type"),
        ("holder" = Option<String>, Query, description = "On PostgreSQL: only the Agents the instance of this id holds, or with none those no instance with a live lease holds; on the filesystem store a 400"),
        ("sort" = Option<String>, Query, description = "name (the default), connected, health, config, version, os, seq or seen; ties are broken by Instance UID"),
        ("order" = Option<String>, Query, description = "asc (the default) or desc")
    ),
    responses(
        (status = 200, description = "The Agents that match, a page of them where limit asks for one", body = [AgentResponse],
            headers(
                ("X-Total-Count" = u64, description = "How many Agents match the filters"),
                ("Link" = String, description = "The next page, rel=\"next\"; absent on the last")
            )),
        (status = 400, description = "A parameter this route does not take, one that is not valid, a cursor that does not parse or was made for another sort or filters, holder on the filesystem store, or more than 10000 Agents without limit", body = ErrorBody),
        (status = 500, description = "The fleet cannot be read from the store", body = ErrorBody)
    )
)]
pub(super) async fn agents(
    State(state): State<Arc<OperatorCases>>,
    RawQuery(raw): RawQuery,
) -> Response {
    let asked = match Asked::parse(
        raw.as_deref(),
        &[
            "q",
            "selector",
            "connected",
            "stale",
            "service_name",
            "holder",
            "sort",
            "order",
        ],
    ) {
        Ok(asked) => asked,
        Err((status, message)) => return error(status, message),
    };
    let query = match agent_query(&state, &asked) {
        Ok(query) => query,
        Err((status, message)) => return error(status, message),
    };
    // A whole answer is counted first, so a list past the bound is refused without being read.
    if asked.limit.is_none() {
        match state.list_agents(&fleet::AgentQuery {
            limit: 0,
            ..query.clone()
        }) {
            Ok(counted) if counted.total > crate::domain::listing::WHOLE_BOUND => {
                return asked.answer(
                    "/api/v1/agents",
                    Vec::<AgentResponse>::new(),
                    counted.total,
                    None,
                )
            }
            Ok(_) => {}
            Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, e),
        }
    }
    match state.list_agents(&query) {
        Ok(listing) => asked.answer(
            "/api/v1/agents",
            listing
                .agents
                .into_iter()
                .map(AgentResponse::from)
                .collect(),
            listing.total,
            listing.next,
        ),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

/// What a request of the list of Agents asks, or the `400` that says what is wrong with it.
fn agent_query(state: &OperatorCases, asked: &Asked) -> Result<fleet::AgentQuery, Refusal> {
    use crate::domain::listing::{AgentFilter, AgentSort, HolderFilter};
    let sort = match asked.params.get("sort") {
        None => AgentSort::Name,
        Some(name) => AgentSort::parse(name).ok_or_else(|| {
            paging::refused(format!(
                "sort: {name:?} is none of name, connected, health, config, version, os, seq, seen"
            ))
        })?,
    };
    let descending = match asked.params.get("order").map(String::as_str) {
        None | Some("asc") => false,
        Some("desc") => true,
        Some(other) => {
            return Err(paging::refused(format!(
                "order: {other:?} is neither asc nor desc"
            )))
        }
    };
    let selector = match asked.params.get("selector") {
        None => BTreeMap::new(),
        Some(text) => crate::domain::listing::parse_selector(text).ok_or_else(|| {
            paging::refused(format!(
                "selector: {text:?} is not key=value pairs separated by commas"
            ))
        })?,
    };
    let holder = match asked.params.get("holder") {
        None => None,
        Some(_) if !state.keeps_holders() => {
            return Err(paging::refused(
                "holder: on the filesystem store there is one Server and no holder",
            ))
        }
        Some(id) if id == "none" => Some(HolderFilter::None),
        Some(id) if id.is_empty() => {
            return Err(paging::refused("holder: an instance id, or none"))
        }
        Some(id) => Some(HolderFilter::Instance(id.clone())),
    };
    let after = asked.after_keyed(matches!(
        sort,
        AgentSort::Name | AgentSort::Config | AgentSort::Version | AgentSort::Os
    ))?;
    Ok(fleet::AgentQuery {
        filter: AgentFilter {
            q: asked.q(),
            selector,
            connected: asked.flag("connected")?,
            stale: asked.flag("stale")?,
            service_name: asked.params.get("service_name").cloned(),
            holder,
            arrived_over: None,
        },
        sort,
        descending,
        after,
        limit: asked.reading(),
    })
}

/// What the fleet reports, for suggestions
/// (API-lists-paged-by-cursor §7).
#[derive(Serialize, ToSchema)]
struct ReportedValuesResponse {
    /// The distinct `key=value` pairs the Agents report that a Selector can match, sorted, at most
    /// 1000.
    attributes: Vec<String>,
    /// The distinct `service_name` values the Agents report, sorted, at most 1000.
    service_names: Vec<String>,
}

/// The distinct `key=value` pairs and Agent types the fleet reports: what the Deployment form
/// suggests for a Selector and the Configuration form for a type.
#[utoipa::path(
    get,
    path = "/api/v1/agents/attributes",
    tag = "fleet",
    responses(
        (status = 200, description = "The distinct pairs and types, each sorted, at most 1000 of each", body = ReportedValuesResponse),
        (status = 500, description = "The fleet cannot be read from the store", body = ErrorBody)
    )
)]
pub(super) async fn reported_attributes(State(state): State<Arc<OperatorCases>>) -> Response {
    match state.reported_values() {
        Ok(values) => Json(ReportedValuesResponse {
            attributes: values.pairs,
            service_names: values.service_names,
        })
        .into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

/// The restart command queued: its identifier, by which the Agent's view shows where it stands.
#[derive(Serialize, ToSchema)]
struct RestartQueued {
    /// A UUID v7, the `command_id` the Agent reports the command's status by (opamp-spec v0.21.0).
    command_id: String,
}

/// Queues a restart of the Agent's Managed Process, delivered as the protocol's restart command
/// on the Agent's next exchange — immediately over WebSocket, on the next poll over plain HTTP.
/// It becomes the Agent's last command, replacing the one before.
#[utoipa::path(
    post,
    path = "/api/v1/agents/{instance_uid}/restart",
    tag = "fleet",
    params(("instance_uid" = String, Path, description = "The Agent's Instance UID")),
    responses(
        (status = 202, description = "Restart queued", body = RestartQueued),
        (status = 400, description = "Malformed Instance UID", body = ErrorBody),
        (status = 403, description = "Refused as a cross-site request (Sec-Fetch-Site)", body = ErrorBody),
        (status = 404, description = "No such Agent", body = ErrorBody),
        (status = 409, description = "The Agent does not declare AcceptsRestartCommand", body = ErrorBody),
        (status = 503, description = "The audit record cannot be written; nothing was changed — retry after Retry-After", content_type = "text/plain", body = String, headers(("Retry-After" = u64, description = "Seconds to wait before asking again")))
    )
)]
pub(super) async fn restart_agent(
    State(state): State<Arc<OperatorCases>>,
    _csrf: SameOrigin,
    Path(instance_uid): Path<String>,
) -> Response {
    let uid = match parse_instance_uid(&instance_uid) {
        Ok(uid) => uid,
        Err((status, why)) => return error(status, why),
    };
    match state.request_restart(&uid) {
        Ok(command_id) => {
            (StatusCode::ACCEPTED, Json(RestartQueued { command_id })).into_response()
        }
        Err(RestartError::UnknownAgent) => error(StatusCode::NOT_FOUND, format!("no agent {uid}")),
        Err(RestartError::NoCapability) => error(
            StatusCode::CONFLICT,
            format!("agent {uid} does not declare AcceptsRestartCommand"),
        ),
        Err(RestartError::Storage(e)) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

/// The labels to put on an Agent (SRV-fleet-record-agents-hosts). The whole set, replacing what was
/// there.
#[derive(Deserialize, ToSchema)]
pub(super) struct LabelsBody {
    /// Equality pairs a Selector can match, exactly like a reported attribute — `rollout: canary`
    /// being the one this exists for. An empty map clears the Agent's labels.
    #[serde(default)]
    labels: std::collections::BTreeMap<String, String>,
}

/// Sets an Agent's labels, which decide what Selectors match it.
#[utoipa::path(
    put,
    path = "/api/v1/agents/{instance_uid}/labels",
    tag = "fleet",
    params(("instance_uid" = String, Path, description = "The Agent's Instance UID")),
    request_body = LabelsBody,
    description = "Replace this Agent's labels (SRV-fleet-record-agents-hosts). A label is an operator's \
                   key/value pair that joins what a Deployment's Selector matches, so a rollout \
                   channel is a Server-side decision instead of an edit to supervisor.toml on the \
                   host. An empty map clears them. The labels of a Client's own Agent hold for the \
                   Client's other Agents, below their own. Labels are part of the Agent's record: \
                   they follow a re-key, forgetting the Agent removes them, and they never travel \
                   to the Agent. A key the Agent already reports is refused, because reported \
                   attributes decide which artifact fits the machine and a label must never be \
                   able to overrule them; a key starting `fleet.` is refused, because the Server \
                   fills those from the Host's certificate.",
    responses(
        (status = 200, description = "The Agent, with its new labels", body = AgentResponse),
        (status = 400, description = "Malformed Instance UID, an unusable label, or a key starting `fleet.`", body = ErrorBody),
        (status = 404, description = "No such Agent", body = ErrorBody),
        (status = 409, description = "A label restates an attribute the Agent reports", body = ErrorBody),
        (status = 500, description = "The labels could not be written, or they were written and the Agent's view cannot be read from the store; the answer says which", body = ErrorBody),
        (status = 503, description = "The audit record cannot be written; nothing was changed — retry after Retry-After", content_type = "text/plain", body = String, headers(("Retry-After" = u64, description = "Seconds to wait before asking again")))
    )
)]
pub(super) async fn set_agent_labels(
    State(state): State<Arc<OperatorCases>>,
    Path(instance_uid): Path<String>,
    Json(body): Json<LabelsBody>,
) -> Response {
    let uid = match parse_instance_uid(&instance_uid) {
        Ok(uid) => uid,
        Err((status, why)) => return error(status, why),
    };
    match state.set_labels(&uid, body.labels) {
        Ok(()) => agent_response(&state, &uid),
        Err(LabelError::UnknownAgent) => error(StatusCode::NOT_FOUND, format!("no agent {uid}")),
        Err(LabelError::RestatesReported(key)) => error(
            StatusCode::CONFLICT,
            format!(
                "agent {uid} reports {key:?} itself, and a label may not restate it — a reported \
                 attribute decides which artifact fits this machine, so it wins. Change it where it \
                 comes from, in that host's supervisor.toml, or label it under another key"
            ),
        ),
        Err(LabelError::Invalid(e)) => error(StatusCode::BAD_REQUEST, e),
        Err(LabelError::Storage(e)) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

/// What a per-Agent rollout act names (SRV-deployments-and-pinned-rollouts §9): nothing, or the
/// Deployment that claims the Agent. An empty body releases that Deployment just the same.
#[derive(Deserialize, ToSchema, Default)]
#[serde(deny_unknown_fields)]
pub(super) struct AgentRolloutSpec {
    /// The Deployment the operator means — the one that claims this Agent; its release replaces
    /// the Agent's assignment, pinned as of this press.
    ///
    /// Naming another is refused, and so is any act while no Deployment or a second one claims the
    /// Agent: honouring a name over a conflict would sidestep the conflict for good instead of
    /// fixing it, and make this path the way into a state the fleet-wide act forbids.
    #[serde(default)]
    deployment: Option<String>,
}

/// Rolls the Deployment that claims **this Agent** out to it
/// (SRV-deployments-and-pinned-rollouts §9): its Package for the Agent's type, if that is a
/// candidate, and every Configuration it holds that fits the Agent's type, at its saved revision —
/// replacing the Agent's assignment. The operator's press is the only thing that distributes:
/// saving, Selector edits and label moves all merely change what is *proposed* here.
#[utoipa::path(
    post,
    path = "/api/v1/agents/{instance_uid}/rollout",
    tag = "fleet",
    params(("instance_uid" = String, Path, description = "The Agent's Instance UID")),
    request_body(content = AgentRolloutSpec, description = "Empty, or the claiming Deployment's name"),
    responses(
        (status = 200, description = "Rolled out; the Agent with its new assignment", body = AgentResponse),
        (status = 400, description = "Malformed Instance UID or body", body = ErrorBody),
        (status = 403, description = "Refused as a cross-site request (Sec-Fetch-Site)", body = ErrorBody),
        (status = 404, description = "No such Agent", body = ErrorBody),
        (status = 409, description = "The Agent is in no Deployment, in a conflict, or in another one than named; or the Deployment holds nothing, or a Package with an unsigned entry", body = ErrorBody),
        (status = 500, description = "Nothing was released, as the Agent or the fleet could not be read or the release could not be written; or the release was written and the Agent's view cannot be read, which the answer says", body = ErrorBody),
        (status = 503, description = "The audit record cannot be written; nothing was changed — retry after Retry-After", content_type = "text/plain", body = String, headers(("Retry-After" = u64, description = "Seconds to wait before asking again")))
    )
)]
pub(super) async fn rollout_to_agent(
    State(state): State<Arc<OperatorCases>>,
    _csrf: SameOrigin,
    Path(instance_uid): Path<String>,
    body: Option<Json<AgentRolloutSpec>>,
) -> Response {
    let uid = match parse_instance_uid(&instance_uid) {
        Ok(uid) => uid,
        Err((status, why)) => return error(status, why),
    };
    let spec = body.map(|Json(spec)| spec).unwrap_or_default();
    match state.rollout_to_agent(&uid, spec.deployment.as_deref()) {
        Ok(()) => agent_response(&state, &uid),
        Err(e) => rollout_error(e),
    }
}

/// Forgets what the Server knows about an Agent, dropping its row from the fleet view.
///
/// Reaches no host: nothing is stopped, nothing is uninstalled, and no certificate is revoked —
/// a certificate is the host's, not the Agent's. Its `instance_uid` is released from the Host it
/// was bound to (SRV-fleet-record-agents-hosts §10). A Client that is still running reappears on
/// its next report.
#[utoipa::path(
    delete,
    path = "/api/v1/agents/{instance_uid}",
    tag = "fleet",
    params(("instance_uid" = String, Path, description = "The Agent's Instance UID")),
    description = "Forget this Agent: the Server drops what it knows and the row leaves the fleet \
                   view (SRV-fleet-record-agents-hosts). Nothing happens on the host — no process is stopped, nothing \
                   is uninstalled, and no certificate is revoked, because a certificate here \
                   proves fleet membership and its host rather than one Agent's identity. The \
                   Instance UID is released from the Host it was bound to (SRV-fleet-record-agents-hosts), so its \
                   next report binds it to the host whose certificate carries that report. A \
                   Client still configured for this Server therefore comes back on its next \
                   report. Refused while the \
                   Agent is still reporting, since forgetting it would have its configuration \
                   offered again and a managed process restarted with it. A session that still \
                   carries an Agent that went quiet is ended, on whichever instance carries it.",
    responses(
        (status = 204, description = "The Agent is forgotten"),
        (status = 400, description = "Malformed Instance UID", body = ErrorBody),
        (status = 404, description = "No such Agent", body = ErrorBody),
        (status = 409, description = "The Agent is still reporting", body = ErrorBody),
        (status = 503, description = "The audit record cannot be written; nothing was changed — retry after Retry-After", content_type = "text/plain", body = String, headers(("Retry-After" = u64, description = "Seconds to wait before asking again")))
    )
)]
pub(super) async fn forget_agent(
    State(state): State<Arc<OperatorCases>>,
    Path(instance_uid): Path<String>,
) -> Response {
    let uid = match parse_instance_uid(&instance_uid) {
        Ok(uid) => uid,
        Err((status, why)) => return error(status, why),
    };
    match state.forget_agent(&uid) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(ForgetError::UnknownAgent) => error(StatusCode::NOT_FOUND, format!("no agent {uid}")),
        Err(ForgetError::StillReporting) => error(
            StatusCode::CONFLICT,
            format!("agent {uid} is still reporting; stop it or wait for it to go stale"),
        ),
        Err(ForgetError::Storage(e)) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

/// The Instance UID an Agent route names, or the `400` that says it is not one.
fn parse_instance_uid(text: &str) -> Result<InstanceUid, Refusal> {
    InstanceUid::parse(text).ok_or_else(|| {
        (
            StatusCode::BAD_REQUEST,
            format!("{text:?} is not an Instance UID"),
        )
    })
}

/// One Agent as the fleet view now shows it — what a write to that Agent answers with. `204` when
/// it was forgotten between the write and the read: the write stands, and the Agent is simply no
/// longer in the view to return. `500` when the view cannot be read: the write stands then too,
/// and the answer says so, so that a client does not repeat the act.
fn agent_response(state: &OperatorCases, uid: &InstanceUid) -> Response {
    match state.agent_view(uid) {
        Ok(Some(view)) => Json(AgentResponse::from(view)).into_response(),
        Ok(None) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("the change was written, but the Agent's view cannot be read: {e}"),
        ),
    }
}
