//! The REST API v1 — the Server's integration contract (DEV-programs-run-on-tokio-axum,
//! SRV-configurations-compose-one-map) — and the bundled rudimentary UI. Both belong to the
//! Operator plane and are served on its own listener (SEC-tls13-transports-bounded); the
//! Agent-facing artifact download is the Agent plane's, in `transport`.
//!
//! The OpenAPI document is generated code-first with `utoipa`: the same annotations that register
//! a route describe it, so contract and behaviour cannot drift. Any external portal generates a
//! client from `/api/v1/openapi.json`; the UI is a client of the same routes and nothing more.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Path, Query, RawQuery, Request, State};
use axum::http::{header, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use hivevm_opamp::uid::InstanceUid;
use serde::{Deserialize, Serialize};
use tracing::{info, warn};
use utoipa::{IntoParams, OpenApi, ToSchema};
use utoipa_axum::router::{OpenApiRouter, UtoipaMethodRouterExt};
use utoipa_axum::routes;

use crate::domain::configs::{self, Configuration, Revision};
use crate::domain::deployments::{Deployment, DeploymentError};
use crate::domain::labels::LabelError;
use crate::domain::packages::{PackageError, PackageId, PackageSummary, Platform, SignatureState};
use crate::fleet::{self, DeleteError, ForgetError, PlaneName, RestartError, RolloutError};
use crate::operator_plane::operator_cases::{OperatorCases, SignIn};

mod agents;
mod configurations;
mod deployments;
mod enrolment;
mod hosts;
mod packages;
mod paging;
#[cfg(test)]
mod ui_contrast;

use agents::*;
use configurations::*;
use deployments::*;
use enrolment::*;
use hosts::*;
use packages::*;
use paging::Asked;

#[derive(OpenApi)]
#[openapi(
    info(
        title = "OpAMP Fleet REST API",
        description = "Read fleet state; create, change, and delete Configurations, Packages \
                       and the Deployments that aim and release them. The stable contract any UI \
                       or portal builds on (SRV-configurations-compose-one-map, SRV-deployments-and-pinned-rollouts)."
    ),
    tags(
        (name = "fleet", description = "The fleet as the Server sees it"),
        (name = "configurations", description = "Configurations: content an Agent type runs, \
                                                 released only through a Deployment (SRV-deployments-and-pinned-rollouts)"),
        (name = "packages", description = "Software packages the Server delivers (PKG-signed-packages-and-delivery), \
                                            and the signed floor below which no Client takes \
                                            one (PKG-versions-high-water-mark-floor)"),
        (name = "deployments", description = "What reaches a channel of hosts — Packages and \
                                              Configurations under one Selector, and the only \
                                              thing rolled out (PKG-signed-packages-and-delivery, SRV-deployments-and-pinned-rollouts)"),
        (name = "enrolment", description = "How a host gets its first certificate: a window an \
                                            operator opens, and requests an operator decides \
                                            (SEC-admission-bootstrap-ca-optional)"),
        (name = "revocation", description = "What the client CA signed, and the certificates the \
                                             Server no longer admits (SEC-admission-bootstrap-ca-optional)")
    )
)]
struct ApiDoc;

/// Records every mutating act on the Operator plane, before it runs and once it has run; an act
/// that cannot be recorded is not run (SEC-audit-records-chained §1 and §5).
async fn record_act(
    State(cases): State<Arc<OperatorCases>>,
    request: Request,
    next: Next,
) -> Response {
    use crate::domain::audit::Entry;
    let method = request.method().clone();
    if matches!(
        method,
        axum::http::Method::GET | axum::http::Method::HEAD | axum::http::Method::OPTIONS
    ) {
        return next.run(request).await;
    }
    let peer = crate::listeners::answers::peer_ip(&request);
    let operator = basic_user(request.headers());
    let path = request.uri().path().to_string();
    let entry = |event: &str, outcome: &str| {
        Entry::new(event, outcome)
            .peer(peer)
            .with("plane", PlaneName::Operator.audited())
            .with("operator", operator.clone())
            .with("method", method.to_string())
            .with("path", path.clone())
    };
    if cases.record(entry("operator.act", "requested")).is_err() {
        return crate::listeners::answers::busy();
    }
    let response = next.run(request).await;
    cases.note(entry("operator.act", "completed").with("status", response.status().as_u16()));
    response
}

/// The user name of a Basic `Authorization` header, never the password.
fn basic_user(headers: &axum::http::HeaderMap) -> Option<String> {
    use base64::Engine as _;
    let encoded = headers
        .get(header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Basic ")?;
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .ok()?;
    let text = String::from_utf8(decoded).ok()?;
    text.split_once(':').map(|(user, _)| user.to_string())
}

/// Refuses every request that carries no configured credential, before any handler sees it, and
/// a peer address that has failed too often before its credential is compared.
async fn authenticate(
    State(cases): State<Arc<OperatorCases>>,
    request: Request,
    next: Next,
) -> Response {
    let peer = crate::listeners::answers::peer_ip(&request);
    let operator = basic_user(request.headers());
    match cases.sign_in(peer, operator, request.headers()).await {
        SignIn::Admitted => next.run(request).await,
        SignIn::Throttled(wait) => crate::listeners::answers::throttled(wait),
        SignIn::Busy => crate::listeners::answers::busy(),
        // The challenge is what turns this into a browser prompt rather than a dead end.
        SignIn::Refused(challenge) => (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, challenge)],
            "the REST API and the UI require authentication",
        )
            .into_response(),
    }
}

pub fn router(state: Arc<OperatorCases>) -> Router {
    let (api, document) = OpenApiRouter::with_openapi(ApiDoc::openapi())
        .routes(routes!(agents))
        .routes(routes!(reported_attributes))
        .routes(routes!(restart_agent))
        .routes(routes!(forget_agent))
        .routes(routes!(set_agent_labels))
        .routes(routes!(rollout_to_agent))
        .routes(routes!(list_configurations))
        .routes(routes!(
            get_configuration,
            put_configuration,
            delete_configuration
        ))
        .routes(routes!(list_packages))
        .routes(routes!(
            get_package_set,
            put_package_set,
            delete_package_set
        ))
        // The one route that legitimately carries a program: the framework's 2 MiB default would
        // refuse every real agent binary, so the upload streams past it and the handler bounds it
        // by `max_package_size_bytes` instead (DEV-programs-run-on-tokio-axum). No other route is
        // unbounded.
        .routes(routes!(put_package_entry, delete_package_entry).layer(DefaultBodyLimit::disable()))
        .routes(routes!(put_entry_signature, delete_entry_signature))
        .routes(routes!(list_package_floors))
        .routes(routes!(put_package_floor, delete_package_floor))
        .routes(routes!(list_deployments))
        .routes(routes!(get_deployment, put_deployment, delete_deployment))
        .routes(routes!(put_deployment_selector))
        .routes(routes!(put_deployment_package, delete_deployment_package))
        .routes(routes!(uninstall_deployment_package))
        .routes(routes!(
            put_deployment_configuration,
            delete_deployment_configuration
        ))
        .routes(routes!(rollout_deployment))
        .routes(routes!(
            get_enrolment_window,
            open_enrolment_window,
            close_enrolment_window
        ))
        .routes(routes!(list_enrolments))
        .routes(routes!(approve_enrolment))
        .routes(routes!(reject_enrolment))
        .routes(routes!(
            list_bootstrap_certificates,
            issue_bootstrap_certificate
        ))
        .routes(routes!(download_bootstrap_p12))
        .routes(routes!(list_enrolment_tokens, issue_enrolment_token))
        .routes(routes!(delete_enrolment_token))
        .routes(routes!(delete_bootstrap_certificate))
        .routes(routes!(list_certificates))
        .routes(routes!(list_revocations, revoke))
        .routes(routes!(lift_revocation))
        .routes(routes!(list_hosts))
        .routes(routes!(set_gateway))
        .split_for_parts();
    // The document is immutable once assembled — serialize it once, serve it forever.
    let document =
        serde_json::to_string_pretty(&document).expect("the OpenAPI document serializes");
    let router = api
        .route(
            "/api/v1/openapi.json",
            get(move || {
                let body = (
                    [(header::CONTENT_TYPE, "application/json")],
                    document.clone(),
                );
                std::future::ready(body.into_response())
            }),
        )
        // The interactive API docs (SEC-tls13-transports-bounded): a Redoc page rendering
        // /api/v1/openapi.json, with Redoc vendored and served from this same origin so the docs
        // work offline.
        .route("/api/v1/docs", get(docs))
        .route("/api/v1/docs/redoc.js", get(redoc_js))
        .route("/", get(index))
        .route("/ui.css", get(ui_css))
        .route("/shiki.js", get(shiki_js))
        .with_state(state.clone());
    // Inside the guard, so an act is recorded only once it is authenticated, and named by the
    // operator who made it (SEC-audit-records-chained §1).
    let router = if state.audits() {
        router.layer(middleware::from_fn_with_state(state.clone(), record_act))
    } else {
        router
    };
    // Outside every route, so the guard covers every route on this listener — including the
    // UI and the API docs, which are as much of the plane as `/api/v1` is
    // (SEC-admission-bootstrap-ca-optional).
    let router = if state.guarded() {
        router.layer(middleware::from_fn_with_state(state.clone(), authenticate))
    } else {
        router
    };
    // Outermost, so a refusal of the guard carries the headers too.
    router.layer(middleware::from_fn(security_headers))
}

/// The policy every page of the plane is held to. Scripts come from this origin, or are the
/// bundled UI's inline ones named by their hash; styles come from this origin, as the UI's
/// stylesheet does, or are inline, as the UI's `style` attributes and the API docs' rendered
/// styles are. Nothing may frame the plane.
static CONTENT_SECURITY_POLICY: std::sync::LazyLock<header::HeaderValue> =
    std::sync::LazyLock::new(|| {
        use base64::Engine as _;
        use sha2::Digest as _;
        let page = PAGE.as_str();
        // Each `<script …>` without a `src`, whatever its other attributes.
        let hashes: String = page
            .split("<script")
            .skip(1)
            .filter_map(|chunk| chunk.split_once('>'))
            .filter(|(attributes, _)| !attributes.contains("src="))
            .filter_map(|(_, rest)| rest.split_once("</script>"))
            .map(|(script, _)| {
                let digest = sha2::Sha256::digest(script.as_bytes());
                format!(
                    " 'sha256-{}'",
                    base64::engine::general_purpose::STANDARD.encode(digest)
                )
            })
            .collect();
        header::HeaderValue::from_str(&format!(
            "default-src 'self'; script-src 'self'{hashes}; style-src 'self' 'unsafe-inline'; \
             img-src 'self' data:; worker-src 'self' blob:; object-src 'none'; base-uri 'none'; \
             form-action 'self'; frame-ancestors 'none'"
        ))
        .expect("the policy is a header value")
    });

/// The response headers of the Operator plane: its policy, no framing, no content sniffing, no
/// referrer, no cached `/api/v1` answer, and HSTS. The plane serves TLS on every address
/// (SEC-tls13-transports-bounded), so a browser that once reached it by name never tries `http://`
/// for it again, where an active attacker could answer and ask for the Basic credentials; browsers
/// ignore the header for an IP address. It names no subdomains: what else runs on the plane's
/// domain is not the plane's to bind.
async fn security_headers(request: Request, next: Next) -> Response {
    let api = request.uri().path().starts_with("/api/v1/");
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        CONTENT_SECURITY_POLICY.clone(),
    );
    headers.insert(
        header::X_FRAME_OPTIONS,
        header::HeaderValue::from_static("DENY"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        header::HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        header::HeaderValue::from_static("no-referrer"),
    );
    headers.insert(
        header::STRICT_TRANSPORT_SECURITY,
        header::HeaderValue::from_static("max-age=31536000"),
    );
    if api {
        headers.insert(
            header::CACHE_CONTROL,
            header::HeaderValue::from_static("no-store"),
        );
    }
    response
}

/// The bundled UI: one embedded page, no frontend toolchain (DEV-programs-run-on-tokio-axum).
async fn index() -> Html<&'static str> {
    Html(PAGE.as_str())
}

/// Where the page names the values of `fleet-protocol` it shows by, which the Server fills in.
const CONTRACT_IN_THE_PAGE: &str = "{/* the Server fills this in */}";

/// The bundled UI as the Server serves it: the embedded page with the values of `fleet-protocol` it
/// shows by filled in, the Client's own Agent type and the attribute, with its value, by which an
/// Agent asks for both package signatures. The page states none of them
/// (DEV-libraries-packaged-before-published §12).
static PAGE: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    let contract = serde_json::json!({
        "client_agent_type": fleet_protocol::attributes::CLIENT_AGENT_TYPE,
        "signature_attribute": fleet_protocol::package::SIGNATURE_ATTRIBUTE,
        "signature_hybrid": fleet_protocol::package::SIGNATURE_HYBRID,
    });
    // A page without the place would show the Client's own Agent type an uninstall button, so it
    // fails the first request and the UI test instead.
    let (before, after) = include_str!("../../static/index.html")
        .split_once(CONTRACT_IN_THE_PAGE)
        .expect("the bundled page names the place of the contract's values");
    format!("{before}{contract}{after}")
});

/// The bundled UI's stylesheet, the quiet look where colour says only state and one accent, kept
/// apart from the page so its look can be replaced without touching the markup or the scripts.
async fn ui_css() -> Response {
    stylesheet(include_str!("../../static/ui.css"))
}

/// The vendored Shiki bundle the UI colours an Agent's effective configuration with
/// (SRV-ui-colours-with-shiki), served from this origin like the stylesheet, so `script-src 'self'`
/// admits it.
async fn shiki_js() -> Response {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        include_str!("../../static/shiki.js"),
    )
        .into_response()
}

fn stylesheet(css: &'static str) -> Response {
    ([(header::CONTENT_TYPE, "text/css; charset=utf-8")], css).into_response()
}

/// The API docs page: renders the OpenAPI document with the vendored Redoc bundle
/// (SEC-tls13-transports-bounded).
async fn docs() -> Html<&'static str> {
    Html(include_str!("../../static/docs.html"))
}

/// The vendored Redoc standalone bundle, served same-origin so the docs page needs no CDN.
async fn redoc_js() -> Response {
    (
        [(header::CONTENT_TYPE, "application/javascript")],
        include_str!("../../static/redoc.standalone.js"),
    )
        .into_response()
}

/// A machine-readable error, so generated clients get a body they can show.
#[derive(Serialize, ToSchema)]
struct ErrorBody {
    error: String,
}

fn error(status: StatusCode, message: impl Into<String>) -> Response {
    (
        status,
        Json(ErrorBody {
            error: message.into(),
        }),
    )
        .into_response()
}

/// The parameters a list that pages takes, besides its filters
/// (API-lists-paged-by-cursor §3 and §4).
const LIMIT_DOC: &str = "How many entries a page holds, 1 to 1000; a larger value is answered as \
                         1000. Without limit and cursor the whole list is answered while it holds \
                         at most 10000 entries after its filters, and a longer one is a 400 \
                         naming limit.";

/// Writes what an act did into the place [`OperatorCases::hold_place`] held for it.
fn fill_place(place: Option<crate::domain::audit::Permit>, entry: crate::domain::audit::Entry) {
    if let Some(place) = place {
        place.write(entry);
    }
}

/// Maps a rollout refusal onto the REST contract (SRV-deployments-and-pinned-rollouts §9).
fn rollout_error(e: RolloutError) -> Response {
    match e {
        RolloutError::UnknownAgent => error(StatusCode::NOT_FOUND, "no such agent"),
        RolloutError::UnknownResource(e) => error(StatusCode::NOT_FOUND, e),
        RolloutError::NotApplicable(e) => error(StatusCode::CONFLICT, e),
        RolloutError::Storage(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

/// Maps a store refusal onto the status the REST contract names: immutability and emptiness are
/// conflicts with the Package's current state (`409`), absence is `404`, bad input `400`.
fn package_error(e: PackageError) -> Response {
    let status = match e.refusal {
        Some(crate::domain::packages::Refusal::NotFound) => StatusCode::NOT_FOUND,
        Some(crate::domain::packages::Refusal::Conflict) => StatusCode::CONFLICT,
        Some(crate::domain::packages::Refusal::Invalid) => StatusCode::BAD_REQUEST,
        None => StatusCode::INTERNAL_SERVER_ERROR,
    };
    error(status, e.message)
}

/// A CSRF guard for the body-less `POST` routes (`restart`, the rollout acts). Those are CORS
/// "simple requests": a cross-origin page can fire them without the preflight the Server would
/// have to answer, so nothing else stops a victim operator's browser from being made to send one.
///
/// Fetch Metadata closes it. A browser sends `Sec-Fetch-Site` on every request and forbids page
/// scripts from setting it, so a value other than `same-origin` (the bundled UI) or `none` (a
/// user-initiated load) marks a cross-site caller, which is refused. A non-browser client — `curl`,
/// a portal — sends no such header and is unaffected, which is why this needs no token and no
/// change to any API client. It is not authentication (that is a separate decision,
/// SEC-admission-bootstrap-ca-optional); it only keeps a browser from being turned into a confused
/// deputy.
///
/// A browser without Fetch Metadata still sends `Origin` on a `POST`, so without `Sec-Fetch-Site`
/// an `Origin` other than the plane's own (`null` included) is refused the same way.
struct SameOrigin;

/// Whether `origin` names the authority this request was sent to — the `Host` header, or the
/// request target's authority over HTTP/2. The scheme is not compared: the plane serves one.
fn is_own_origin(parts: &axum::http::request::Parts, origin: &str) -> bool {
    let own = parts.uri.authority().map(|a| a.as_str()).or_else(|| {
        parts
            .headers
            .get(header::HOST)
            .and_then(|value| value.to_str().ok())
    });
    match (own, origin.split_once("://")) {
        (Some(own), Some((_, authority))) => own.eq_ignore_ascii_case(authority),
        _ => false,
    }
}

impl<S: Send + Sync> axum::extract::FromRequestParts<S> for SameOrigin {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        _state: &S,
    ) -> Result<Self, Self::Rejection> {
        match parts
            .headers
            .get("sec-fetch-site")
            .and_then(|value| value.to_str().ok())
        {
            Some(site) if site != "same-origin" && site != "none" => Err(error(
                StatusCode::FORBIDDEN,
                format!("cross-site request refused (Sec-Fetch-Site: {site})"),
            )),
            Some(_) => Ok(SameOrigin),
            None => match parts.headers.get(header::ORIGIN) {
                Some(origin) => match origin.to_str() {
                    Ok(origin) if is_own_origin(parts, origin) => Ok(SameOrigin),
                    _ => Err(error(
                        StatusCode::FORBIDDEN,
                        format!("cross-origin request refused (Origin: {origin:?})"),
                    )),
                },
                None => Ok(SameOrigin),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fleet::AppState;

    /// A register whose revocation is written and whose answer is then lost, as a commit whose
    /// answer never arrived: the store holds what it was answered `Err` for.
    #[derive(Default)]
    struct LostAnswer(std::sync::Mutex<Vec<crate::trust::revocation::Revocation>>);

    impl crate::trust::revocation::LedgerStore for LostAnswer {
        fn read_issued(
            &self,
            _: &crate::trust::revocation::CertId,
        ) -> Result<Option<crate::trust::revocation::Issued>, String> {
            Ok(None)
        }
        fn host_holds(&self, _: &str, _: &[String]) -> Result<bool, String> {
            Ok(false)
        }

        fn load(&self) -> Result<crate::trust::revocation::Ledger, String> {
            Ok(crate::trust::revocation::Ledger::default())
        }
        fn put_issued(&self, _: &crate::trust::revocation::Issued) -> Result<(), String> {
            Ok(())
        }
        fn remove_issued(
            &self,
            _: &crate::trust::revocation::CertId,
            _: u64,
        ) -> Result<bool, String> {
            Ok(false)
        }
        fn add_revocation(
            &self,
            entry: &crate::trust::revocation::Revocation,
            _: usize,
        ) -> Result<crate::trust::revocation::Added, String> {
            self.0.lock().expect("lock").push(entry.clone());
            Err("the connection closed before the commit was answered".into())
        }
        fn remove_revocation(&self, _: &str) -> Result<bool, String> {
            Ok(false)
        }
        fn save_hosts(
            &self,
            _: &BTreeMap<String, crate::trust::revocation::Host>,
        ) -> Result<(), String> {
            Ok(())
        }
    }

    /// The entries recorded, places written into included.
    #[derive(Default)]
    struct Recorded(Arc<std::sync::Mutex<Vec<crate::domain::audit::Entry>>>);

    impl crate::domain::audit::Audit for Recorded {
        fn record(
            &self,
            entry: crate::domain::audit::Entry,
        ) -> Result<(), crate::domain::audit::Unavailable> {
            self.0.lock().expect("lock").push(entry);
            Ok(())
        }

        fn reserve(
            &self,
        ) -> Result<crate::domain::audit::Permit, crate::domain::audit::Unavailable> {
            let entries = self.0.clone();
            Ok(crate::domain::audit::Permit::new(move |entry| {
                entries.lock().expect("lock").push(entry);
            }))
        }
    }

    /// A revocation whose store answers an error may have been made all the same, so its place is
    /// written with the outcome `unknown`, naming the certificate as a revocation that was made
    /// would, and a restore sets it again.
    /// Verifies: SEC-audit-records-chained
    #[tokio::test]
    async fn a_revocation_whose_store_answer_was_lost_is_recorded_as_unknown() {
        let dir = tempfile::tempdir().expect("tempdir");
        let revocations = crate::trust::revocation::Revocations::open(
            Box::new(LostAnswer::default()),
            Arc::new(crate::clock::SystemClock),
            vec![crate::trust::revocation::Authority {
                role: "client".to_string(),
                subject: "0".repeat(64),
                name: "client CA".to_string(),
            }],
        )
        .expect("revocations");
        let audit = Recorded::default();
        let entries = audit.0.clone();
        let state = AppState::new(dir.path().to_path_buf())
            .expect("state")
            .with_revocations(Some(Arc::new(revocations)))
            .with_audit(Some(Arc::new(audit) as Arc<dyn crate::domain::audit::Audit>));
        let response = revoke(
            State(Arc::new(OperatorCases::new(Arc::new(state), None))),
            SameOrigin,
            Json(serde_json::json!({
                "certificate": { "authority": "client", "serial": "0ABC123" }
            })),
        )
        .await;
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let entries = entries.lock().expect("lock");
        let revoked: Vec<&crate::domain::audit::Entry> = entries
            .iter()
            .filter(|entry| entry.event == "revocation.revoked")
            .collect();
        assert_eq!(revoked.len(), 1, "{entries:#?}");
        assert_eq!(revoked[0].outcome, "unknown");
        let field = |key: &str| revoked[0].fields.get(key).cloned();
        let text = |value: &str| Some(crate::domain::audit::Field::Text(value.to_string()));
        assert_eq!(field("authority"), text("client"));
        assert_eq!(field("serial"), text("abc123"));
        assert!(field("id").is_some(), "{:?}", revoked[0]);
    }

    /// A register that knows the Gateway `h-gw`, and whose write of the hosts is answered `Err`
    /// after it may have landed.
    struct LostHosts;

    impl crate::trust::revocation::LedgerStore for LostHosts {
        fn read_issued(
            &self,
            _: &crate::trust::revocation::CertId,
        ) -> Result<Option<crate::trust::revocation::Issued>, String> {
            Ok(None)
        }
        fn host_holds(&self, _: &str, _: &[String]) -> Result<bool, String> {
            Ok(false)
        }

        fn load(&self) -> Result<crate::trust::revocation::Ledger, String> {
            let mut ledger = crate::trust::revocation::Ledger::default();
            ledger.hosts.insert(
                "h-gw".to_string(),
                crate::trust::revocation::Host {
                    gateway: true,
                    ..crate::trust::revocation::Host::default()
                },
            );
            Ok(ledger)
        }
        fn put_issued(&self, _: &crate::trust::revocation::Issued) -> Result<(), String> {
            Ok(())
        }
        fn remove_issued(
            &self,
            _: &crate::trust::revocation::CertId,
            _: u64,
        ) -> Result<bool, String> {
            Ok(false)
        }
        fn add_revocation(
            &self,
            _: &crate::trust::revocation::Revocation,
            _: usize,
        ) -> Result<crate::trust::revocation::Added, String> {
            Err("not in this test".into())
        }
        fn remove_revocation(&self, _: &str) -> Result<bool, String> {
            Ok(false)
        }
        fn save_hosts(
            &self,
            _: &BTreeMap<String, crate::trust::revocation::Host>,
        ) -> Result<(), String> {
            Err("the connection closed before the commit was answered".into())
        }
    }

    /// Floors whose write is answered `Err` after it may have landed.
    struct LostFloor;

    impl crate::domain::floors::FloorStore for LostFloor {
        fn load(&self) -> Result<BTreeMap<String, crate::domain::floors::Floor>, String> {
            Ok(BTreeMap::new())
        }
        fn put(
            &self,
            _: &str,
            _: &crate::domain::floors::Floor,
        ) -> Result<crate::domain::floors::Put, String> {
            Err("the connection closed before the commit was answered".into())
        }
        fn remove(&self, _: &str) -> Result<bool, String> {
            Ok(false)
        }
    }

    /// An enrolment store in memory whose writes, once `failing` is set, are answered `Err`.
    #[derive(Clone, Default)]
    struct Failing(
        Arc<std::sync::Mutex<Option<crate::trust::enrolment::Persisted>>>,
        Arc<std::sync::atomic::AtomicBool>,
    );

    impl crate::trust::enrolment::EnrolmentStore for Failing {
        fn load(&self) -> Result<Option<crate::trust::enrolment::Persisted>, String> {
            Ok(self.0.lock().expect("lock").clone())
        }
        fn save(&self, persisted: &crate::trust::enrolment::Persisted) -> Result<(), String> {
            if self.1.load(std::sync::atomic::Ordering::SeqCst) {
                return Err("the connection closed before the commit was answered".into());
            }
            *self.0.lock().expect("lock") = Some(persisted.clone());
            Ok(())
        }
    }

    /// An act that withdraws trust whose store answers an error may have been made all the same,
    /// so its place is written with the outcome `unknown` and what it was asked to do, and a
    /// restore repeats it; a window closed here is closed whatever its store answers, so its entry
    /// says `closed`.
    /// Verifies: SEC-audit-records-chained, Q-9
    #[tokio::test]
    async fn an_act_withdrawing_trust_whose_store_answered_an_error_is_recorded_all_the_same() {
        let dir = tempfile::tempdir().expect("tempdir");
        let revocations = crate::trust::revocation::Revocations::open(
            Box::new(LostHosts),
            Arc::new(crate::clock::SystemClock),
            Vec::new(),
        )
        .expect("revocations");
        let floors =
            crate::domain::floors::PackageFloors::open(Box::new(LostFloor)).expect("floors");
        let store = Failing::default();
        let enrolment = crate::trust::enrolment::Enrolment::open_on(
            Arc::new(crate::clock::SystemClock),
            Box::new(store.clone()),
        )
        .expect("enrolment");
        enrolment.open(600).expect("open the window");
        // A request's id is its key's fingerprint, which the rejection checks.
        enrolment.submit(
            crate::trust::enrolment::tests::request(&crate::trust::enrolment::tests::key(1)),
            crate::trust::enrolment::tests::requester(),
        );
        let id = enrolment.pending()[0].id.clone();
        store.1.store(true, std::sync::atomic::Ordering::SeqCst);
        let audit = Recorded::default();
        let entries = audit.0.clone();
        let state = Arc::new(OperatorCases::new(
            Arc::new(
                AppState::new(dir.path().to_path_buf())
                    .expect("state")
                    .with_revocations(Some(Arc::new(revocations)))
                    .with_floors(Some(Arc::new(floors)))
                    .with_enrolment(Some(Arc::new(enrolment)))
                    .with_audit(Some(Arc::new(audit) as Arc<dyn crate::domain::audit::Audit>)),
            ),
            None,
        ));

        let cleared = set_gateway(
            State(state.clone()),
            SameOrigin,
            Path("h-gw".to_string()),
            Json(GatewayRequest { gateway: false }),
        )
        .await;
        let floor = put_package_floor(
            State(state.clone()),
            Path("otelcol".to_string()),
            Json(FloorSpec {
                version: "2.0.0".to_string(),
                signature: hex::encode([7u8; 64]),
                signature_ml_dsa: None,
            }),
        )
        .await;
        let rejected = reject_enrolment(State(state.clone()), SameOrigin, Path(id.clone())).await;
        let closed = close_enrolment_window(State(state.clone())).await;
        for response in [&cleared, &floor, &rejected, &closed] {
            assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        }

        let entries = entries.lock().expect("lock");
        let only = |event: &str| -> crate::domain::audit::Entry {
            let named: Vec<&crate::domain::audit::Entry> = entries
                .iter()
                .filter(|entry| entry.event == event)
                .collect();
            assert_eq!(named.len(), 1, "{event}: {entries:#?}");
            named[0].clone()
        };
        let text = |value: &str| Some(crate::domain::audit::Field::Text(value.to_string()));
        let gateway = only("host.gateway");
        assert_eq!(gateway.outcome, "unknown");
        assert_eq!(gateway.fields.get("host").cloned(), text("h-gw"));
        assert_eq!(
            gateway.fields.get("gateway").cloned(),
            Some(crate::domain::audit::Field::Flag(false))
        );
        let floor = only("package_floor.set");
        assert_eq!(floor.outcome, "unknown");
        assert_eq!(floor.fields.get("agent_type").cloned(), text("otelcol"));
        assert_eq!(floor.fields.get("version").cloned(), text("2.0.0"));
        let rejected = only("enrolment.rejected");
        assert_eq!(rejected.outcome, "unknown");
        assert_eq!(rejected.fields.get("id").cloned(), text(&id));
        assert_eq!(only("enrolment.window").outcome, "closed");
    }

    /// A rejection of an id the queue does not hold, with the window closed, is answered `204`,
    /// recorded as `enrolment.rejected` with `queued` false, and refuses that request when it
    /// arrives in a window; one queued is recorded with `queued` true. An id that is not 64
    /// lowercase hexadecimal digits is answered `400` and recorded nowhere.
    /// Verifies: SEC-enrolment-bootstrap-or-token
    #[tokio::test]
    async fn an_id_not_queued_is_rejected_and_a_malformed_one_is_refused() {
        use crate::trust::enrolment::tests::{key, request, requester};
        use crate::trust::enrolment::Submitted;
        let dir = tempfile::tempdir().expect("tempdir");
        let enrolment = Arc::new(crate::trust::enrolment::Enrolment::new(Arc::new(
            crate::clock::SystemClock,
        )));
        let audit = Recorded::default();
        let entries = audit.0.clone();
        let state = Arc::new(OperatorCases::new(
            Arc::new(
                AppState::new(dir.path().to_path_buf())
                    .expect("state")
                    .with_enrolment(Some(enrolment.clone()))
                    .with_audit(Some(Arc::new(audit) as Arc<dyn crate::domain::audit::Audit>)),
            ),
            None,
        ));
        let reject = |id: String| reject_enrolment(State(state.clone()), SameOrigin, Path(id));

        for malformed in [
            "no-such-request".to_string(),
            key(0xab).to_uppercase(),
            key(1)[1..].to_string(),
            format!("{}0", key(1)),
        ] {
            let response = reject(malformed.clone()).await;
            assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{malformed}");
        }
        assert!(entries.lock().expect("lock").is_empty(), "nothing recorded");

        assert!(!enrolment.is_open());
        let response = reject(key(1)).await;
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        enrolment.open(600).expect("open the window");
        assert_eq!(
            enrolment.submit(request(&key(1)), requester()),
            Submitted::Rejected
        );
        assert!(enrolment.pending().is_empty());
        assert_eq!(
            enrolment.submit(request(&key(2)), requester()),
            Submitted::Waiting
        );
        let response = reject(key(2)).await;
        assert_eq!(response.status(), StatusCode::NO_CONTENT);

        let entries = entries.lock().expect("lock");
        let rejected: Vec<_> = entries
            .iter()
            .filter(|entry| entry.event == "enrolment.rejected")
            .map(|entry| {
                (
                    entry.outcome.clone(),
                    entry.fields.get("id").cloned(),
                    entry.fields.get("queued").cloned(),
                )
            })
            .collect();
        let text = |value: String| Some(crate::domain::audit::Field::Text(value));
        let flag = |value: bool| Some(crate::domain::audit::Field::Flag(value));
        assert_eq!(
            rejected,
            [
                ("rejected".to_string(), text(key(1)), flag(false)),
                ("rejected".to_string(), text(key(2)), flag(true)),
            ]
        );
    }

    /// A store refusal of the Package routes is answered with the status its kind names, whatever
    /// its text: a refusal whose message a database prefixed keeps its status, and a failure whose
    /// message begins as a refusal's does is a `500`.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn a_package_refusal_is_answered_with_its_status() {
        use crate::domain::packages::Refusal;
        for (refusal, status) in [
            (
                PackageError::refused(
                    Refusal::NotFound,
                    "database fleet on db:5432: no package set otelcol@1.0.0",
                ),
                StatusCode::NOT_FOUND,
            ),
            (
                PackageError::refused(Refusal::Conflict, "set otelcol@1.0.0 is assigned"),
                StatusCode::CONFLICT,
            ),
            (
                PackageError::refused(
                    Refusal::Invalid,
                    "database fleet on db:5432: the artifact was removed while it was uploaded",
                ),
                StatusCode::BAD_REQUEST,
            ),
            (
                PackageError::from("the deletion ended: panicked".to_string()),
                StatusCode::INTERNAL_SERVER_ERROR,
            ),
        ] {
            let text = refusal.message.clone();
            assert_eq!(package_error(refusal).status(), status, "{text}");
        }
    }
}
