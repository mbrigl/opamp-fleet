//! Deployments: what reaches a channel of hosts, its Selector, Packages and Configurations, and its
//! rollout (SRV-deployments-and-pinned-rollouts).

use super::*;

/// One Deployment as the REST API shows it.
#[derive(Serialize, ToSchema)]
struct DeploymentView {
    /// The operator's name for this channel, and the path segment that addresses it.
    name: String,
    /// Equality pairs that must all match an attribute the Agent reported, labels included
    /// (SRV-configurations-compose-one-map). **Never empty**: there is no fleet-wide default,
    /// because an Agent belongs to at most one Deployment and an empty Selector would match every
    /// Agent in every other channel.
    selector: std::collections::BTreeMap<String, String>,
    /// At most one Package per Agent type — an Agent has one binary to replace.
    packages: Vec<DeploymentPackageView>,
    /// The Configurations it holds, by name, in name order (SRV-deployments-and-pinned-rollouts).
    /// Each reaches the Agents of this channel whose type it fits.
    configurations: Vec<String>,
    /// The Agent types this channel uninstalls, in name order
    /// (PKG-uninstall-explicit-until-put-back §3): the next press offers its Agents of such a type
    /// a package set without the package. A type leaves the list when a Package is assigned to it
    /// again.
    removals: Vec<String>,
    /// Agents this channel claims, and no other does.
    ///
    /// **Zero is the value worth looking at**: a channel aims at nobody when its Selector names an
    /// attribute no Agent reports, or a value none of them carries — and neither is a rejected
    /// write, so nothing else would say so.
    claiming_agents: usize,
    /// Of those, the Agents a rollout act would actually move — what it would release to them
    /// differs from what their assignment pins (SRV-deployments-and-pinned-rollouts §9). Zero here
    /// with a non-zero `claiming_agents` means everyone in the channel already holds it: nothing to
    /// do, and nothing wrong.
    targeted_agents: usize,
    /// Agents this channel matches that **another Deployment matches too**. They are offered
    /// nothing new until an operator narrows a Selector, and they are not in `claiming_agents`.
    conflicting_agents: usize,
}

/// One Package a Deployment holds. Its entries and their signatures are the Package's own
/// (`GET /api/v1/packages`, PKG-signed-packages-and-delivery).
#[derive(Serialize, ToSchema)]
struct DeploymentPackageView {
    /// The Agent type this Package is built for — also the key under which this Deployment holds
    /// it, and the name it carries on the wire.
    agent_type: String,
    version: String,
    /// What an operator reads: the Agent type and the version together.
    display_name: String,
}

impl DeploymentView {
    fn of(deployment: Deployment, reach: crate::fleet::DeploymentReach) -> Self {
        let mut packages: Vec<DeploymentPackageView> = deployment
            .packages
            .values()
            .map(|id| DeploymentPackageView {
                agent_type: id.agent_type.clone(),
                version: id.version.clone(),
                display_name: id.display_name(),
            })
            .collect();
        packages.sort_by(|a, b| a.agent_type.cmp(&b.agent_type));
        DeploymentView {
            name: deployment.name,
            selector: deployment.selector,
            packages,
            configurations: deployment.configurations.into_iter().collect(),
            removals: deployment.removals.into_iter().collect(),
            claiming_agents: reach.claiming,
            targeted_agents: reach.targeted,
            conflicting_agents: reach.conflicting,
        }
    }
}

/// The writable part of a Deployment — the body of `PUT /api/v1/deployments/{name}`.
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct DeploymentSpec {
    /// The channel this Deployment aims at. Required and never empty.
    selector: std::collections::BTreeMap<String, String>,
}

/// Maps a store refusal onto the status code that says the same thing.
fn deployment_error(refusal: DeploymentError) -> Response {
    use DeploymentError as E;
    let text = refusal.to_string();
    match refusal {
        E::Invalid(_) => error(StatusCode::BAD_REQUEST, text),
        E::NotFound | E::Missing(_) => error(StatusCode::NOT_FOUND, text),
        E::TypeTaken { .. } | E::Conflict(_) => error(StatusCode::CONFLICT, text),
        E::Storage(_) => error(StatusCode::INTERNAL_SERVER_ERROR, text),
    }
}

/// The `404` that says package delivery is not armed on this Server.
fn deployments_off() -> Response {
    error(
        StatusCode::NOT_FOUND,
        "package delivery is not configured on this Server",
    )
}

/// A status and what to say with it — carried instead of a whole `Response` so a helper's error
/// path stays small (the response is built once, at the handler that returns it).
pub(super) type Refusal = (StatusCode, String);

/// Every Deployment, in name order.
#[utoipa::path(
    get,
    path = "/api/v1/deployments",
    tag = "deployments",
    responses(
        (status = 200, description = "Every Deployment, in name order", body = [DeploymentView]),
        (status = 404, description = "Package delivery is not configured", body = ErrorBody),
        (status = 500, description = "The fleet cannot be read from the store", body = ErrorBody)
    )
)]
pub(super) async fn list_deployments(State(state): State<Arc<OperatorCases>>) -> Response {
    let Some(all) = state.deployments() else {
        return deployments_off();
    };
    let reach = match state.deployment_reach() {
        Ok(reach) => reach,
        Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    Json(
        all.into_iter()
            .map(|deployment| {
                let counts = reach.get(&deployment.name).copied().unwrap_or_default();
                DeploymentView::of(deployment, counts)
            })
            .collect::<Vec<_>>(),
    )
    .into_response()
}

/// One Deployment.
#[utoipa::path(
    get,
    path = "/api/v1/deployments/{name}",
    tag = "deployments",
    params(("name" = String, Path, description = "the Deployment's name")),
    responses(
        (status = 200, description = "The Deployment", body = DeploymentView),
        (status = 404, description = "No such Deployment, or package delivery is not configured", body = ErrorBody),
        (status = 500, description = "The fleet cannot be read from the store", body = ErrorBody)
    )
)]
pub(super) async fn get_deployment(
    State(state): State<Arc<OperatorCases>>,
    Path(name): Path<String>,
) -> Response {
    if !state.has_deployments() {
        return deployments_off();
    }
    match state.deployment(&name) {
        Some(deployment) => deployment_response(&state, deployment),
        None => error(StatusCode::NOT_FOUND, format!("no deployment {name:?}")),
    }
}

/// Creates a Deployment, or replaces the channel it aims at.
///
/// **This distributes nothing** (SRV-deployments-and-pinned-rollouts). Saving is saving; the
/// rollout act is its own press, and until it happens no Agent is offered anything new.
///
/// The Selector must name at least one pair. There is deliberately no fleet-wide default: an Agent
/// belongs to at most one Deployment, so an empty Selector would collide with every other channel
/// the moment a second one exists — and it is what a forgotten field looks like. Channels are a
/// partition over an attribute every Agent carries (`channel = "stable"`), set at provisioning or
/// as a Server label (SRV-fleet-record-agents-hosts), because a Selector is equality and cannot
/// express "not".
#[utoipa::path(
    put,
    path = "/api/v1/deployments/{name}",
    tag = "deployments",
    params(("name" = String, Path, description = "the Deployment's name")),
    request_body = DeploymentSpec,
    responses(
        (status = 200, description = "The stored Deployment — distributed to nobody until rolled out", body = DeploymentView),
        (status = 400, description = "Invalid name, or a Selector that names no pair", body = ErrorBody),
        (status = 404, description = "Package delivery is not configured", body = ErrorBody),
        (status = 500, description = "The change could not be written, or it was written and whom the Deployment reaches cannot be read from the store; the answer says which", body = ErrorBody),
        (status = 503, description = "The audit record cannot be written; nothing was changed — retry after Retry-After", content_type = "text/plain", body = String, headers(("Retry-After" = u64, description = "Seconds to wait before asking again")))
    )
)]
pub(super) async fn put_deployment(
    State(state): State<Arc<OperatorCases>>,
    Path(name): Path<String>,
    Json(spec): Json<DeploymentSpec>,
) -> Response {
    match state.put_deployment(&name, spec.selector) {
        Some(Ok(deployment)) => deployment_response(&state, deployment),
        Some(Err(e)) => deployment_error(e),
        None => deployments_off(),
    }
}

/// Deletes a Deployment — refused with `409` while an Agent's assignment names it, saying how many
/// (SRV-deployments-and-pinned-rollouts §12). Rolling those Agents out through another Deployment,
/// or forgetting them, comes first. Nothing is uninstalled either way
/// (SRV-deployments-and-pinned-rollouts).
#[utoipa::path(
    delete,
    path = "/api/v1/deployments/{name}",
    tag = "deployments",
    params(("name" = String, Path, description = "the Deployment's name")),
    responses(
        (status = 204, description = "Deleted"),
        (status = 404, description = "No such Deployment, or package delivery is not configured", body = ErrorBody),
        (status = 409, description = "An Agent's assignment still names this Deployment"),
        (status = 503, description = "The audit record cannot be written; nothing was changed — retry after Retry-After", content_type = "text/plain", body = String, headers(("Retry-After" = u64, description = "Seconds to wait before asking again")))
    )
)]
pub(super) async fn delete_deployment(
    State(state): State<Arc<OperatorCases>>,
    Path(name): Path<String>,
) -> Response {
    if !state.has_deployments() {
        return deployments_off();
    }
    match state.delete_deployment(&name) {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => error(StatusCode::NOT_FOUND, format!("no deployment {name:?}")),
        Err(e) => deployment_error(e),
    }
}

/// Re-aims a Deployment. Editable in every state (SRV-deployments-and-pinned-rollouts §11) — moving
/// a channel is how a rollout proceeds. It changes whom the *next* act would reach, never a running
/// offer.
#[utoipa::path(
    put,
    path = "/api/v1/deployments/{name}/selector",
    tag = "deployments",
    params(("name" = String, Path, description = "the Deployment's name")),
    request_body = DeploymentSpec,
    responses(
        (status = 200, description = "The re-aimed Deployment", body = DeploymentView),
        (status = 400, description = "A Selector that names no pair", body = ErrorBody),
        (status = 404, description = "No such Deployment, or package delivery is not configured", body = ErrorBody),
        (status = 503, description = "The audit record cannot be written; nothing was changed — retry after Retry-After", content_type = "text/plain", body = String, headers(("Retry-After" = u64, description = "Seconds to wait before asking again")))
    )
)]
pub(super) async fn put_deployment_selector(
    State(state): State<Arc<OperatorCases>>,
    Path(name): Path<String>,
    Json(spec): Json<DeploymentSpec>,
) -> Response {
    // The same write as `PUT /api/v1/deployments/{name}`, except that this route only re-aims:
    // it never creates.
    if state.has_deployments() && state.deployment(&name).is_none() {
        return error(StatusCode::NOT_FOUND, format!("no deployment {name:?}"));
    }
    put_deployment(State(state), Path(name), Json(spec)).await
}

/// Puts a Package into a Deployment.
///
/// At most one per Agent type: a second is refused `409` naming what is already held, because two
/// would collide on the wire map key *and* fit the same Agent. Writing the same one again is the
/// same request arriving twice and succeeds; `?replace=true` is how an operator says they mean to
/// swap the version this channel runs.
#[utoipa::path(
    put,
    path = "/api/v1/deployments/{name}/packages/{agent_type}/{version}",
    tag = "deployments",
    params(
        ("name" = String, Path, description = "the Deployment's name"),
        ("agent_type" = String, Path, description = "the Package's Agent type"),
        ("version" = String, Path, description = "the Package's version"),
        ("replace" = Option<bool>, Query, description = "swap the Package held for this Agent type")
    ),
    responses(
        (status = 200, description = "The Deployment, with the Package", body = DeploymentView),
        (status = 400, description = "Invalid Agent type or version", body = ErrorBody),
        (status = 404, description = "No such Deployment or Package, or package delivery is not configured", body = ErrorBody),
        (status = 409, description = "The Deployment already holds a Package for this Agent type", body = ErrorBody),
        (status = 500, description = "The change could not be written, or it was written and whom the Deployment reaches cannot be read from the store; the answer says which", body = ErrorBody),
        (status = 503, description = "The audit record cannot be written; nothing was changed — retry after Retry-After", content_type = "text/plain", body = String, headers(("Retry-After" = u64, description = "Seconds to wait before asking again")))
    )
)]
pub(super) async fn put_deployment_package(
    State(state): State<Arc<OperatorCases>>,
    Path((name, agent_type, version)): Path<(String, String, String)>,
    Query(replace): Query<ReplaceQuery>,
) -> Response {
    let id = match PackageId::new(&agent_type, &version) {
        Ok(id) => id,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    // A channel cannot offer what the store does not hold, so a reference to a Package that is not
    // there is a mistake, not a reservation for one uploaded later.
    match state.package(&id) {
        Some(_) => {}
        _ => {
            return error(
                StatusCode::NOT_FOUND,
                format!("no package {id} — upload it before a deployment can offer it"),
            )
        }
    }
    match state.put_deployment_package(&name, &id, replace.replace.unwrap_or(false)) {
        Ok(deployment) => deployment_response(&state, deployment),
        Err(e) => deployment_error(e),
    }
}

/// Takes a Package out of a Deployment. Editable in every state
/// (SRV-deployments-and-pinned-rollouts §11): an Agent already released keeps the Package its
/// assignment pins until the next press, which drops it.
#[utoipa::path(
    delete,
    path = "/api/v1/deployments/{name}/packages/{agent_type}/{version}",
    tag = "deployments",
    params(
        ("name" = String, Path, description = "the Deployment's name"),
        ("agent_type" = String, Path, description = "the Package's Agent type"),
        ("version" = String, Path, description = "the Package's version")
    ),
    responses(
        (status = 200, description = "The Deployment, without the Package", body = DeploymentView),
        (status = 400, description = "Invalid Agent type or version", body = ErrorBody),
        (status = 404, description = "No such Deployment or Package in it, or package delivery is not configured", body = ErrorBody),
        (status = 500, description = "The change could not be written, or it was written and whom the Deployment reaches cannot be read from the store; the answer says which", body = ErrorBody),
        (status = 503, description = "The audit record cannot be written; nothing was changed — retry after Retry-After", content_type = "text/plain", body = String, headers(("Retry-After" = u64, description = "Seconds to wait before asking again")))
    )
)]
pub(super) async fn delete_deployment_package(
    State(state): State<Arc<OperatorCases>>,
    Path((name, agent_type, version)): Path<(String, String, String)>,
) -> Response {
    // Taking a Package out writes nothing to it, so an older non-SemVer one may leave too.
    let id = match PackageId::load(&agent_type, &version) {
        Ok(id) => id,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    match state.remove_deployment_package(&name, &id) {
        Ok(deployment) => deployment_response(&state, deployment),
        Err(e) => deployment_error(e),
    }
}

/// Uninstalls a Package from a Deployment by its agent type (PKG-uninstall-explicit-until-put-back
/// §1 to §3): the Deployment names no Package for the type any more and carries a removal mark.
/// **This distributes nothing**: the next press offers each Agent it moves a package set without
/// the package, and the hosts delete its program and its data. Marking a type marked already is the
/// same request arriving twice. Refused for the Client's own agent type.
#[utoipa::path(
    put,
    path = "/api/v1/deployments/{name}/removals/{agent_type}",
    tag = "deployments",
    params(
        ("name" = String, Path, description = "the Deployment's name"),
        ("agent_type" = String, Path, description = "the Agent type whose Package the hosts uninstall")
    ),
    responses(
        (status = 200, description = "The Deployment, with the removal mark", body = DeploymentView),
        (status = 400, description = "Invalid Agent type, or the Client's own", body = ErrorBody),
        (status = 404, description = "No such Deployment, no Package for the type in it, or package delivery is not configured", body = ErrorBody),
        (status = 500, description = "The change could not be written, or it was written and whom the Deployment reaches cannot be read from the store; the answer says which", body = ErrorBody),
        (status = 503, description = "The audit record cannot be written; nothing was changed — retry after Retry-After", content_type = "text/plain", body = String, headers(("Retry-After" = u64, description = "Seconds to wait before asking again")))
    )
)]
pub(super) async fn uninstall_deployment_package(
    State(state): State<Arc<OperatorCases>>,
    Path((name, agent_type)): Path<(String, String)>,
) -> Response {
    match state.uninstall_deployment_package(&name, &agent_type) {
        Ok(deployment) => deployment_response(&state, deployment),
        Err(e) => deployment_error(e),
    }
}

/// Puts a Configuration into a Deployment (SRV-deployments-and-pinned-rollouts §5). A Configuration
/// may sit in several Deployments; holding it already is the same request arriving twice. **This
/// distributes nothing**: the Agents of the channel see it waiting until the next press.
#[utoipa::path(
    put,
    path = "/api/v1/deployments/{name}/configurations/{configuration}",
    tag = "deployments",
    params(
        ("name" = String, Path, description = "the Deployment's name"),
        ("configuration" = String, Path, description = "the Configuration's name")
    ),
    responses(
        (status = 200, description = "The Deployment, with the Configuration", body = DeploymentView),
        (status = 404, description = "No such Deployment or Configuration, or package delivery is not configured", body = ErrorBody),
        (status = 500, description = "The change could not be written, or it was written and whom the Deployment reaches cannot be read from the store; the answer says which", body = ErrorBody),
        (status = 503, description = "The audit record cannot be written; nothing was changed — retry after Retry-After", content_type = "text/plain", body = String, headers(("Retry-After" = u64, description = "Seconds to wait before asking again")))
    )
)]
pub(super) async fn put_deployment_configuration(
    State(state): State<Arc<OperatorCases>>,
    Path((name, configuration)): Path<(String, String)>,
) -> Response {
    match state.put_deployment_configuration(&name, &configuration) {
        Ok(deployment) => deployment_response(&state, deployment),
        Err(e) => deployment_error(e),
    }
}

/// Takes a Configuration out of a Deployment. Editable in every state
/// (SRV-deployments-and-pinned-rollouts §11): an Agent already released keeps the revision its
/// assignment pins until the next press, which drops it from the Agent's map.
#[utoipa::path(
    delete,
    path = "/api/v1/deployments/{name}/configurations/{configuration}",
    tag = "deployments",
    params(
        ("name" = String, Path, description = "the Deployment's name"),
        ("configuration" = String, Path, description = "the Configuration's name")
    ),
    responses(
        (status = 200, description = "The Deployment, without the Configuration", body = DeploymentView),
        (status = 404, description = "No such Deployment, or it does not hold the Configuration, or package delivery is not configured", body = ErrorBody),
        (status = 500, description = "The change could not be written, or it was written and whom the Deployment reaches cannot be read from the store; the answer says which", body = ErrorBody),
        (status = 503, description = "The audit record cannot be written; nothing was changed — retry after Retry-After", content_type = "text/plain", body = String, headers(("Retry-After" = u64, description = "Seconds to wait before asking again")))
    )
)]
pub(super) async fn delete_deployment_configuration(
    State(state): State<Arc<OperatorCases>>,
    Path((name, configuration)): Path<(String, String)>,
) -> Response {
    match state.remove_deployment_configuration(&name, &configuration) {
        Ok(deployment) => deployment_response(&state, deployment),
        Err(e) => deployment_error(e),
    }
}

/// `?replace=true` on putting a Package into a Deployment.
#[derive(Deserialize, IntoParams)]
pub(super) struct ReplaceQuery {
    replace: Option<bool>,
}

/// Rolls a Deployment out to **every Agent it claims and would move**
/// (SRV-deployments-and-pinned-rollouts §9).
///
/// **This is the moment the fleet changes.** Each such Agent's assignment is replaced with this
/// channel's release, pinned as of this press: the Package it holds for the Agent's type, if that
/// is a candidate, and every Configuration it holds that fits the Agent's type, at its saved
/// revision. The hash gates send only what changed. An Agent that enrols — or is labelled into the
/// channel — later is *not* included: it surfaces in the fleet view as waiting, for its own act.
///
/// An Agent some **other** Deployment also claims is skipped rather than counted. Its conflict is
/// reported on the Agent, and a press that quietly resolved it here would be the ranking this
/// model removed wearing a different hat. Nothing is ever uninstalled by an assignment change; an
/// Agent keeps running what it installed.
#[utoipa::path(
    post,
    path = "/api/v1/deployments/{name}/rollout",
    tag = "deployments",
    params(("name" = String, Path, description = "the Deployment's name")),
    responses(
        (status = 200, description = "Rolled out; how many Agents were assigned", body = RolloutOutcome),
        (status = 403, description = "Refused as a cross-site request (Sec-Fetch-Site)", body = ErrorBody),
        (status = 404, description = "No such Deployment, or package delivery is not configured", body = ErrorBody),
        (status = 409, description = "The Deployment holds no Package and no Configuration, or a Package with an unsigned entry", body = ErrorBody),
        (status = 503, description = "The audit record cannot be written; nothing was changed — retry after Retry-After", content_type = "text/plain", body = String, headers(("Retry-After" = u64, description = "Seconds to wait before asking again")))
    )
)]
pub(super) async fn rollout_deployment(
    State(state): State<Arc<OperatorCases>>,
    _csrf: SameOrigin,
    Path(name): Path<String>,
) -> Response {
    match state.rollout_deployment(&name) {
        Ok(assigned_agents) => {
            info!(deployment = %name, agents = assigned_agents, "deployment rolled out from the API");
            Json(RolloutOutcome { assigned_agents }).into_response()
        }
        Err(e) => rollout_error(e),
    }
}

/// One Deployment as the API answers with it, with the reach counts read from the fleet — so every
/// response says whom this channel reaches as of now, and not as of whenever it was written.
/// `500` when the reach cannot be read; a change the request made stands, and the answer says so.
fn deployment_response(state: &OperatorCases, deployment: Deployment) -> Response {
    let reach = match state.deployment_reach() {
        Ok(reach) => reach.get(&deployment.name).copied().unwrap_or_default(),
        Err(e) => {
            return error(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!(
                    "whom the Deployment reaches cannot be read; a change this request made was \
                     written: {e}"
                ),
            )
        }
    };
    Json(DeploymentView::of(deployment, reach)).into_response()
}
