//! Configurations: the content an Agent type runs, released only through a Deployment (SRV-
//! deployments-and-pinned-rollouts).

use super::*;

/// The writable part of a [`Configuration`] — the `PUT` request body; the name comes from the
/// URL. Writes the saved revision (SRV-deployments-and-pinned-rollouts): saving only saves. A Configuration is content only
/// (SRV-deployments-and-pinned-rollouts): what aims it is the Selector of a Deployment that holds it.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct ConfigurationSpec {
    body: String,
    /// See [`Revision::role`]. Absent means top-level configuration.
    #[serde(default)]
    role: String,
    /// The Agent type this Configuration is written for, compared raw against the `service.name`
    /// an Agent reports (SRV-deployments-and-pinned-rollouts §2 and §4). Required: absent or empty is refused `400`.
    /// Read as empty when absent, so the refusal names it.
    #[serde(default)]
    #[schema(required = true)]
    service_name: String,
    /// Read only to refuse it by name: a Configuration has no Selector (SRV-deployments-and-pinned-rollouts §2 and §23).
    #[serde(default)]
    #[schema(ignore)]
    selector: Option<serde_json::Value>,
}

/// One Configuration as the API shows it (SRV-deployments-and-pinned-rollouts): the **saved** revision — what
/// editing operates on and what a rollout act releases — and the Deployments holding it. Which
/// Agents run which pinned revision is a fact about the Agents, answered per Agent by
/// `GET /api/v1/agents`.
#[derive(Serialize, ToSchema)]
pub(super) struct ConfigurationView {
    name: String,
    body: String,
    /// The Baseline's `AgentConfigObject.role` (SRV-configurations-compose-one-map); absent means top-level configuration.
    #[serde(skip_serializing_if = "String::is_empty")]
    role: String,
    /// The Agent type this Configuration is written for (SRV-deployments-and-pinned-rollouts §2 and §4).
    service_name: String,
    /// The Deployments that hold this Configuration, in name order — where "whom does it reach"
    /// is answered. Empty means it is saved and no rollout act can release it.
    deployments: Vec<String>,
}

impl ConfigurationView {
    fn of(config: Configuration, deployments: Vec<String>) -> Self {
        ConfigurationView {
            name: config.name,
            body: config.saved.body,
            role: config.saved.role,
            service_name: config.saved.service_name,
            deployments,
        }
    }
}

/// One Configuration as the API answers with it, with the Deployments that hold it read now.
fn configuration_view(state: &OperatorCases, config: Configuration) -> ConfigurationView {
    let deployments = state
        .deployments_holding_configurations()
        .remove(&config.name)
        .unwrap_or_default();
    ConfigurationView::of(config, deployments)
}

/// What a Deployment's rollout act did (SRV-deployments-and-pinned-rollouts §9).
#[derive(Serialize, ToSchema)]
pub(super) struct RolloutOutcome {
    /// How many Agents the act assigned — every Agent the Deployment claims and the press moved.
    /// An Agent that appears later waits for its own act.
    pub(super) assigned_agents: usize,
}

/// All Configurations, in name order, each with the Deployments that hold it.
#[utoipa::path(
    get,
    path = "/api/v1/configurations",
    tag = "configurations",
    responses((status = 200, description = "Every stored Configuration", body = [ConfigurationView]))
)]
pub(super) async fn list_configurations(
    State(state): State<Arc<OperatorCases>>,
) -> Json<Vec<ConfigurationView>> {
    let mut holding = state.deployments_holding_configurations();
    Json(
        state
            .configurations()
            .into_iter()
            .map(|config| {
                let deployments = holding.remove(&config.name).unwrap_or_default();
                ConfigurationView::of(config, deployments)
            })
            .collect(),
    )
}

/// One Configuration by name.
#[utoipa::path(
    get,
    path = "/api/v1/configurations/{name}",
    tag = "configurations",
    params(("name" = String, Path, description = "The Configuration's name")),
    responses(
        (status = 200, description = "The Configuration", body = ConfigurationView),
        (status = 404, description = "No Configuration of that name", body = ErrorBody)
    )
)]
pub(super) async fn get_configuration(
    State(state): State<Arc<OperatorCases>>,
    Path(name): Path<String>,
) -> Response {
    match state.configuration(&name) {
        Some(config) => Json(configuration_view(&state, config)).into_response(),
        None => error(StatusCode::NOT_FOUND, format!("no configuration {name:?}")),
    }
}

/// Creates a Configuration or replaces its saved revision. **Saving only saves** (SRV-deployments-and-pinned-rollouts):
/// nothing reaches any Agent — every Agent keeps the revision its assignment pins — until a
/// rollout act of a Deployment holding it releases the saved revision as one snapshot.
///
/// A Configuration has no Selector (SRV-deployments-and-pinned-rollouts): a body naming one is refused, and the Deployment
/// that holds the Configuration is where it is aimed.
#[utoipa::path(
    put,
    path = "/api/v1/configurations/{name}",
    tag = "configurations",
    params(("name" = String, Path, description = "The Configuration's name (CLT-installed-service-capped-log grammar)")),
    request_body = ConfigurationSpec,
    responses(
        (status = 200, description = "The stored Configuration — distributed to nobody until a Deployment holding it is rolled out", body = ConfigurationView),
        (status = 400, description = "Invalid name, an empty body, no service_name, or a selector", body = ErrorBody),
        (status = 500, description = "The Configuration could not be persisted", body = ErrorBody),
        (status = 503, description = "The audit record cannot be written; nothing was changed — retry after Retry-After", content_type = "text/plain", body = String, headers(("Retry-After" = u64, description = "Seconds to wait before asking again")))
    )
)]
pub(super) async fn put_configuration(
    State(state): State<Arc<OperatorCases>>,
    Path(name): Path<String>,
    Json(spec): Json<ConfigurationSpec>,
) -> Response {
    if spec.selector.is_some() {
        return error(
            StatusCode::BAD_REQUEST,
            "a Configuration has no selector — put it into a Deployment and aim the Deployment \
             (PUT /api/v1/deployments/{name}/configurations/{configuration})",
        );
    }
    if let Err(e) = configs::validate_name(&name) {
        return error(
            StatusCode::BAD_REQUEST,
            format!("invalid name {name:?}: {e}"),
        );
    }
    let mut body = spec.body.replace("\r\n", "\n");
    if body.trim().is_empty() {
        return error(
            StatusCode::BAD_REQUEST,
            "the configuration body is empty; refusing to store it",
        );
    }
    if !body.ends_with('\n') {
        body.push('\n');
    }
    let revision = Revision {
        body,
        // Carried verbatim (SRV-configurations-compose-one-map): the values are Agent-type-specific, so the Server never
        // validates one against a vocabulary of its own. Empty is top-level configuration.
        role: spec.role,
        // Compared raw against the reported `service.name` (SRV-deployments-and-pinned-rollouts §4). Required, and not
        // validated against the fleet, because a Configuration may precede its first Agent.
        service_name: spec.service_name,
    };
    if let Err(e) = configs::check_type(&revision) {
        return error(StatusCode::BAD_REQUEST, e);
    }
    match state.save_configuration(&name, revision) {
        Ok(config) => {
            info!(configuration = %config.name, role = %config.saved.role, service_name = %config.saved.service_name, bytes = config.saved.body.len(), "configuration saved from the API");
            Json(configuration_view(&state, config)).into_response()
        }
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

/// Maps a rollout refusal onto the REST contract (SRV-deployments-and-pinned-rollouts §9).
pub(super) fn rollout_error(e: RolloutError) -> Response {
    match e {
        RolloutError::UnknownAgent => error(StatusCode::NOT_FOUND, "no such agent"),
        RolloutError::UnknownResource(e) => error(StatusCode::NOT_FOUND, e),
        RolloutError::NotApplicable(e) => error(StatusCode::CONFLICT, e),
        RolloutError::Storage(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

/// Deletes a Configuration — refused with `409` while an Agent's assignment pins it, saying how
/// many (SRV-deployments-and-pinned-rollouts §12). Rolling those Agents out through a Deployment without it, or
/// forgetting them, comes first. A deleted Configuration leaves every Deployment that held it.
#[utoipa::path(
    delete,
    path = "/api/v1/configurations/{name}",
    tag = "configurations",
    params(("name" = String, Path, description = "The Configuration's name")),
    responses(
        (status = 204, description = "Deleted, and taken out of every Deployment that held it"),
        (status = 404, description = "No Configuration of that name", body = ErrorBody),
        (status = 409, description = "An Agent's assignment pins it", body = ErrorBody),
        (status = 500, description = "The Configuration could not be deleted", body = ErrorBody),
        (status = 503, description = "The audit record cannot be written; nothing was changed — retry after Retry-After", content_type = "text/plain", body = String, headers(("Retry-After" = u64, description = "Seconds to wait before asking again")))
    )
)]
pub(super) async fn delete_configuration(
    State(state): State<Arc<OperatorCases>>,
    Path(name): Path<String>,
) -> Response {
    match state.delete_configuration(&name) {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => error(StatusCode::NOT_FOUND, format!("no configuration {name:?}")),
        Err(DeleteError::Pinned(e)) => error(StatusCode::CONFLICT, e),
        Err(DeleteError::Storage(e)) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}
