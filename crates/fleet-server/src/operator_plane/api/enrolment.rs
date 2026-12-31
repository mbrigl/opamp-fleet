//! Enrolment: the window, the requests an operator decides, the bootstrap certificates and the
//! enrolment tokens (SEC-admission-bootstrap-ca-optional, SEC-enrolment-bootstrap-or-token).

use super::*;

/// The enrolment window as the API answers with it (SRV-state-stores-contract-pair §8).
#[derive(Serialize, ToSchema)]
struct EnrolmentWindow {
    /// Whether a host with a bootstrap certificate may enrol now.
    open: bool,
    /// When the window closes, in milliseconds since the Unix epoch; absent while it is closed.
    #[serde(skip_serializing_if = "Option::is_none")]
    until_ms: Option<u64>,
}

/// How long to open the enrolment window for.
#[derive(Deserialize, ToSchema)]
pub(super) struct OpenWindow {
    /// From 1 to 86400 seconds.
    open_for_secs: u64,
}

/// One enrolment request waiting for an operator (SEC-enrolment-bootstrap-or-token §16).
#[derive(Serialize, ToSchema)]
struct PendingEnrolment {
    /// What `approve` and `reject` name: the SHA-256 fingerprint of the requested public key.
    id: String,
    arrived_ms: u64,
    /// The address the request came from, on a direct connection.
    #[serde(skip_serializing_if = "Option::is_none")]
    peer: Option<String>,
    /// The host of the Gateway the request came through, in place of a peer address
    /// (CLT-modes-and-gateway-bounds §11).
    #[serde(skip_serializing_if = "Option::is_none")]
    gateway: Option<String>,
    /// The SHA-256 fingerprint of the requested public key, hex — the Client logs the same value,
    /// so an operator can match a request to a host.
    key_fingerprint: String,
    /// The six subject values of the bootstrap certificate the request proves: what an
    /// approval carries into the host certificate (SEC-enrolment-bootstrap-or-token §16). The
    /// request's own subject is not listed, because it is neither trusted nor carried. Absent when
    /// that certificate's subject cannot be carried — `subject_refusal` then says why.
    #[serde(skip_serializing_if = "Option::is_none")]
    bootstrap_subject: Option<HostSubject>,
    /// Why the bootstrap certificate's subject breaks the rules of
    /// SEC-enrolment-bootstrap-or-token §1, naming the attribute: an approval is refused `409` with
    /// this reason, and nothing is signed. Absent when the values can be carried.
    #[serde(skip_serializing_if = "Option::is_none")]
    subject_refusal: Option<String>,
    /// The SHA-256 fingerprint of that bootstrap certificate, hex. Absent on a request by token.
    #[serde(skip_serializing_if = "Option::is_none")]
    bootstrap_fingerprint: Option<String>,
    /// Its serial, lowercase hex: the `serial` of `GET /api/v1/bootstrap-certificates` when this
    /// Server issued it. Absent on a request by token.
    #[serde(skip_serializing_if = "Option::is_none")]
    bootstrap_serial: Option<String>,
    /// The id of the enrolment token the request came with (SEC-enrolment-bootstrap-or-token §15).
    /// Absent on a request by bootstrap certificate.
    #[serde(skip_serializing_if = "Option::is_none")]
    token: Option<String>,
    /// The six subject values of that token: what an approval carries into the host
    /// certificate. Absent on a request by bootstrap certificate, which lists
    /// `bootstrap_subject`.
    #[serde(skip_serializing_if = "Option::is_none")]
    token_subject: Option<HostSubject>,
}

/// What an operator asks a bootstrap certificate for (SEC-enrolment-bootstrap-or-token §1 and §3
/// and OPS-operator-program-fleetctl §14).
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
struct IssueBootstrapRequest {
    /// Required, with `organization` and `organizational_unit`.
    #[serde(default)]
    #[schema(required = true)]
    subject: Option<BootstrapSubject>,
    /// 1 to 90; 10 when absent. Cut to the bootstrap CA's end.
    #[serde(default)]
    validity_days: Option<u32>,
    /// 8 to 128 characters without a control character (SEC-enrolment-bootstrap-or-token).
    /// Required: the Server keeps a PKCS#12 file of the certificate and its key under this
    /// password, to be downloaded until the certificate ends or is revoked; the key is never
    /// answered in PEM. The password is kept nowhere. Read as absent when it is missing, so the
    /// refusal names it.
    // Wiped when it is dropped, from the moment it is read
    // (SEC-client-secrets-kept-close).
    #[serde(default)]
    #[schema(value_type = Option<String>, format = Password, required = true)]
    password: Option<crate::trust::bootstrap::Password>,
}

/// The subject of a bootstrap certificate: these attributes only, `organization` and
/// `organizational_unit` required and the others optional; the Server sets the common name. Every
/// host certificate issued from it carries them, and they describe and select the Host through
/// `fleet.host.*`; they authorize nothing (SEC-enrolment-bootstrap-or-token §1).
#[derive(Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
struct BootstrapSubject {
    /// C — exactly two upper-case letters, an ISO 3166-1 alpha-2 code.
    country: Option<String>,
    /// ST — 1 to 64 characters without a control character, as are the others.
    state: Option<String>,
    /// L.
    locality: Option<String>,
    /// O — the customer, typically. Required; absent is refused `400` naming it.
    #[schema(required = true)]
    organization: Option<String>,
    /// OU — the site, typically. Required; absent is refused `400` naming it.
    #[schema(required = true)]
    organizational_unit: Option<String>,
    /// organizationIdentifier (2.5.4.97) — a customer or contract number, a UUID for instance.
    organization_identifier: Option<String>,
}

/// An issued bootstrap certificate, never with its private key: the key is in the PKCS#12 file of
/// `GET /api/v1/bootstrap-certificates/{serial}/p12` (SEC-enrolment-bootstrap-or-token §3).
#[derive(Serialize, ToSchema)]
struct IssuedBootstrap {
    /// What a revocation names, with the authority `bootstrap`.
    serial: String,
    subject: String,
    not_before_ms: u64,
    not_after_ms: u64,
    certificate_pem: String,
}

/// A bootstrap certificate on record (SRV-state-stores-contract-pair §11).
#[derive(Serialize, ToSchema)]
struct BootstrapView {
    serial: String,
    subject: String,
    /// The SHA-256 fingerprint of its public key, hex.
    key_fingerprint: String,
    issued_ms: u64,
    not_after_ms: u64,
    revoked: bool,
    /// Whether its PKCS#12 file can be downloaded (SRV-state-stores-contract-pair §11).
    p12: bool,
}

/// The valid bootstrap certificates this Server issued, oldest first.
#[utoipa::path(
    get,
    path = "/api/v1/bootstrap-certificates",
    tag = "enrolment",
    responses(
        (status = 200, description = "The valid bootstrap certificates, oldest first", body = Vec<BootstrapView>),
        (status = 404, description = "Enrolment is not configured", body = ErrorBody)
    )
)]
pub(super) async fn list_bootstrap_certificates(
    State(state): State<Arc<OperatorCases>>,
) -> Response {
    let Some(certificates) = state.bootstrap_certificates() else {
        return enrolment_off();
    };
    let revoked = |id: &crate::trust::revocation::CertId| state.is_certificate_revoked(id);
    let list: Vec<BootstrapView> = certificates
        .into_iter()
        .map(|entry| BootstrapView {
            revoked: revoked(&entry.id),
            p12: entry.p12 && !revoked(&entry.id),
            serial: entry.serial,
            subject: entry.subject,
            key_fingerprint: entry.key_fingerprint,
            issued_ms: entry.issued_ms,
            not_after_ms: entry.not_after_ms,
        })
        .collect();
    Json(list).into_response()
}

/// Issues a bootstrap certificate with the subject an operator names, which holds at least an
/// organization and an organizational unit, under the password the request names. The key is in no
/// answer: the Server keeps it, encrypted under that password in a PKCS#12 file, for download
/// (SEC-enrolment-bootstrap-or-token §3). A host with it may only ask to enrol, inside an open
/// window, and an operator approves (SEC-enrolment-bootstrap-or-token §14 and §16).
#[utoipa::path(
    post,
    path = "/api/v1/bootstrap-certificates",
    tag = "enrolment",
    request_body = IssueBootstrapRequest,
    responses(
        (status = 201, description = "Issued; the certificate, its key kept in the PKCS#12 file only", body = IssuedBootstrap),
        (status = 400, description = "No organization, organizational_unit or password, a subject attribute this route does not know, a country that is not two upper-case letters, another value out of bounds, validity_days outside 1 to 90, or a password outside 8 to 128 characters", body = ErrorBody),
        (status = 403, description = "Refused as a cross-site request (Sec-Fetch-Site)", body = ErrorBody),
        (status = 404, description = "Enrolment is not configured", body = ErrorBody),
        (status = 409, description = "No bootstrap_ca_file or bootstrap_ca_key_file is configured, the bootstrap CA has ended, or the record is full", body = ErrorBody),
        (status = 503, description = "The audit record cannot be written; nothing was handed out — retry after Retry-After", content_type = "text/plain", body = String, headers(("Retry-After" = u64, description = "Seconds to wait before asking again")))
    )
)]
pub(super) async fn issue_bootstrap_certificate(
    State(state): State<Arc<OperatorCases>>,
    _csrf: SameOrigin,
    Json(body): Json<serde_json::Value>,
) -> Response {
    use crate::trust::bootstrap::IssueError;
    if !state.has_bootstrap() {
        return enrolment_off();
    }
    let request = match serde_json::from_value::<IssueBootstrapRequest>(body) {
        Ok(request) => {
            let subject = request.subject.unwrap_or_default();
            crate::trust::bootstrap::IssueRequest {
                subject: crate::trust::bootstrap::Subject {
                    country: subject.country,
                    state: subject.state,
                    locality: subject.locality,
                    organization: subject.organization,
                    organizational_unit: subject.organizational_unit,
                    organization_identifier: subject.organization_identifier,
                },
                validity_days: request.validity_days,
                password: request.password,
            }
        }
        Err(e) => return error(StatusCode::BAD_REQUEST, e.to_string()),
    };
    // Off the async workers: sealing a PKCS#12 file takes the better part of a second, as
    // password hashing does (SEC-enrolment-bootstrap-or-token).
    let issuer = state.clone();
    let issued = match tokio::task::spawn_blocking(move || issuer.issue_bootstrap(&request)).await {
        Ok(Some(issued)) => issued,
        Ok(None) => return enrolment_off(),
        Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    match issued {
        Ok(pair) => {
            // The key leaves only once the issuance is on the record (SEC-audit-records-chained): a
            // refused record leaves a listed, revocable entry and no key in anyone's hands.
            let recorded = state.record(
                crate::domain::audit::Entry::new("enrolment.bootstrap_issued", "issued")
                    .with("serial", pair.serial.clone())
                    .with("subject", pair.subject.clone())
                    .with("not_after_ms", pair.not_after_ms)
                    .with("p12", "true"),
            );
            if recorded.is_err() {
                // Nor later: an issuance that is not on the record keeps no file to download.
                let _ = state.forget_bootstrap_p12(&pair.serial);
                return error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "the audit record cannot be written now; nothing was handed out",
                );
            }
            info!(serial = %pair.serial, subject = %pair.subject, "bootstrap certificate issued");
            (
                StatusCode::CREATED,
                [(header::CACHE_CONTROL, "no-store")],
                Json(IssuedBootstrap {
                    serial: pair.serial,
                    subject: pair.subject,
                    not_before_ms: pair.not_before_ms,
                    not_after_ms: pair.not_after_ms,
                    certificate_pem: pair.certificate_pem,
                }),
            )
                .into_response()
        }
        Err(IssueError::NoCa) => error(
            StatusCode::CONFLICT,
            "this Server trusts no bootstrap CA — set [enrolment] bootstrap_ca_file",
        ),
        Err(IssueError::NoKey) => error(
            StatusCode::CONFLICT,
            "this Server does not hold the bootstrap CA's key — set [enrolment] \
             bootstrap_ca_key_file",
        ),
        Err(IssueError::Invalid(e)) => error(StatusCode::BAD_REQUEST, e),
        Err(IssueError::Full) => error(
            StatusCode::CONFLICT,
            format!(
                "{} valid bootstrap certificates are on record already",
                crate::trust::bootstrap::MAX_VALID
            ),
        ),
        Err(IssueError::CaEnded) => error(
            StatusCode::CONFLICT,
            "the bootstrap CA has ended — replace it with `opamp-fleetctl pki bootstrap-ca`",
        ),
        Err(IssueError::Failed(e)) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

/// What an operator asks an enrolment token for (SEC-enrolment-bootstrap-or-token §11).
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
struct IssueTokenRequest {
    /// The values every host certificate an approval of a request by this token issues carries:
    /// the attributes of a bootstrap certificate's subject, `organization` and
    /// `organizational_unit` required.
    #[serde(default)]
    #[schema(required = true)]
    subject: Option<BootstrapSubject>,
    /// How many days the token admits requests, 1 to 90; 10 when absent.
    #[serde(default)]
    #[schema(value_type = Option<u32>, minimum = 1, maximum = 90)]
    validity_days: Option<serde_json::Value>,
    /// How many hosts' keys the token files at most, 1 to 1024; 1 when absent.
    #[serde(default)]
    #[schema(value_type = Option<u32>, minimum = 1, maximum = 1024)]
    max_hosts: Option<serde_json::Value>,
}

/// A bound of a token as the request names it: absent, or a whole number that fits a `u32`, which
/// the issue then holds to its range; anything else is out of bounds, naming the field
/// (SEC-enrolment-bootstrap-or-token §11).
fn token_bound(field: &str, value: Option<serde_json::Value>) -> Result<Option<u32>, String> {
    match value {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(value) => value
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .map(Some)
            .ok_or_else(|| crate::trust::enrolment_token::out_of_bounds(field)),
    }
}

/// An enrolment token as the operator lists it (SEC-enrolment-bootstrap-or-token §11): never its
/// secret.
#[derive(Serialize, ToSchema)]
struct TokenView {
    id: String,
    /// The values an approval of a request by this token carries.
    subject: HostSubject,
    /// When the token ends, in milliseconds since the Unix epoch, as its issue answered.
    not_after: u64,
    max_hosts: u32,
    /// How many keys it has filed: each counts toward `max_hosts`, a rejected one included.
    keys_filed: usize,
}

/// Every enrolment token, the oldest first, with how many keys each has filed, and never a secret
/// (SEC-enrolment-bootstrap-or-token §11). An ended token is listed until it is deleted.
#[utoipa::path(
    get,
    path = "/api/v1/enrolment-tokens",
    tag = "enrolment",
    responses(
        (status = 200, description = "Every enrolment token, the oldest first", body = Vec<TokenView>),
        (status = 404, description = "Enrolment by token is not configured", body = ErrorBody)
    )
)]
pub(super) async fn list_enrolment_tokens(State(state): State<Arc<OperatorCases>>) -> Response {
    match state.enrolment_tokens() {
        None => tokens_off(),
        Some(Err(e)) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
        Some(Ok(tokens)) => Json(
            tokens
                .into_iter()
                .map(|token| TokenView {
                    keys_filed: token.filed.len(),
                    id: token.id,
                    subject: token.subject.into(),
                    not_after: token.not_after_ms,
                    max_hosts: token.max_hosts,
                })
                .collect::<Vec<_>>(),
        )
        .into_response(),
    }
}

/// Deletes an enrolment token at once (SEC-enrolment-bootstrap-or-token §11): the next request with
/// it is answered `401`. Requests it filed stay in the queue for the operator to decide.
#[utoipa::path(
    delete,
    path = "/api/v1/enrolment-tokens/{id}",
    tag = "enrolment",
    params(("id" = String, Path, description = "the token's id, as the list names it")),
    responses(
        (status = 204, description = "Deleted"),
        (status = 403, description = "Refused as a cross-site request (Sec-Fetch-Site)", body = ErrorBody),
        (status = 404, description = "No such token, or enrolment by token is not configured", body = ErrorBody),
        (status = 503, description = "The audit record cannot be written; nothing was deleted — retry after Retry-After", content_type = "text/plain", body = String, headers(("Retry-After" = u64, description = "Seconds to wait before asking again")))
    )
)]
pub(super) async fn delete_enrolment_token(
    State(state): State<Arc<OperatorCases>>,
    _csrf: SameOrigin,
    Path(id): Path<String>,
) -> Response {
    use crate::trust::enrolment_token::DeleteError;
    // On the record before it is deleted (SEC-audit-records-chained §5), by its id alone.
    let recorded = |token: &crate::trust::enrolment_token::Token| {
        state
            .record(
                crate::domain::audit::Entry::new("enrolment.token_deleted", "deleted")
                    .with("id", token.id.clone()),
            )
            .is_ok()
    };
    match state.delete_enrolment_token(&id, recorded) {
        None => tokens_off(),
        Some(Ok(token)) => {
            info!(id = %token.id, "enrolment token deleted");
            StatusCode::NO_CONTENT.into_response()
        }
        Some(Err(DeleteError::NotFound)) => {
            error(StatusCode::NOT_FOUND, format!("no enrolment token {id:?}"))
        }
        Some(Err(DeleteError::Unrecorded)) => error(
            StatusCode::SERVICE_UNAVAILABLE,
            "the audit record cannot be written now; nothing was deleted",
        ),
        Some(Err(DeleteError::Failed(e))) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

/// An enrolment token just issued: the one answer that shows it (SEC-enrolment-bootstrap-or-token
/// §10).
#[derive(Serialize, ToSchema)]
struct IssuedToken {
    /// What the queue and the audit record name the token by.
    id: String,
    /// `ofe1.<id>.<secret>`: what a host's token file holds. The Server keeps only the hash of
    /// its secret and shows it never again.
    token: String,
    /// The values an approval of a request by this token carries.
    subject: HostSubject,
    /// When the token ends, in milliseconds since the Unix epoch.
    not_after: u64,
    max_hosts: u32,
}

/// Issues an enrolment token for a rollout (SEC-enrolment-bootstrap-or-token §11). A host with it
/// may only ask to enrol on the enrolment listener, inside an open window, and an operator approves
/// (SEC-enrolment-bootstrap-or-token §12 and §15). The token is shown in this answer alone.
#[utoipa::path(
    post,
    path = "/api/v1/enrolment-tokens",
    tag = "enrolment",
    request_body = IssueTokenRequest,
    responses(
        (status = 201, description = "Issued; the token, shown this once", body = IssuedToken),
        (status = 400, description = "No organization or organizational_unit, a subject attribute this route does not know, or a value out of bounds", body = ErrorBody),
        (status = 403, description = "Refused as a cross-site request (Sec-Fetch-Site)", body = ErrorBody),
        (status = 404, description = "Enrolment by token is not configured", body = ErrorBody),
        (status = 503, description = "The audit record cannot be written; nothing was handed out — retry after Retry-After", content_type = "text/plain", body = String, headers(("Retry-After" = u64, description = "Seconds to wait before asking again")))
    )
)]
pub(super) async fn issue_enrolment_token(
    State(state): State<Arc<OperatorCases>>,
    _csrf: SameOrigin,
    Json(body): Json<serde_json::Value>,
) -> Response {
    use crate::trust::enrolment_token::IssueError;
    // Not configured is answered before anything of the request is read.
    if !state.issues_enrolment_tokens() {
        return tokens_off();
    }
    let request = match serde_json::from_value::<IssueTokenRequest>(body) {
        Ok(request) => request,
        Err(e) => return error(StatusCode::BAD_REQUEST, e.to_string()),
    };
    let subject = request.subject.unwrap_or_default();
    let subject = crate::trust::bootstrap::Subject {
        country: subject.country,
        state: subject.state,
        locality: subject.locality,
        organization: subject.organization,
        organizational_unit: subject.organizational_unit,
        organization_identifier: subject.organization_identifier,
    };
    let bounds = token_bound("validity_days", request.validity_days)
        .and_then(|days| Ok((days, token_bound("max_hosts", request.max_hosts)?)));
    let (validity_days, max_hosts) = match bounds {
        Ok(bounds) => bounds,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    let issued = match state.issue_enrolment_token(&subject, validity_days, max_hosts) {
        None => return tokens_off(),
        Some(Ok(issued)) => issued,
        Some(Err(IssueError::Invalid(e))) => return error(StatusCode::BAD_REQUEST, e),
        Some(Err(IssueError::Failed(e))) => return error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    // The token leaves only once its issue is on the record (SEC-audit-records-chained §5),
    // which names its id and never its secret (SEC-enrolment-bootstrap-or-token §10 and §11).
    let recorded = state.record(
        crate::domain::audit::Entry::new("enrolment.token_issued", "issued")
            .with("id", issued.id.clone())
            .with("not_after_ms", issued.not_after_ms)
            .with("max_hosts", issued.max_hosts),
    );
    if recorded.is_err() {
        if let Some(Err(e)) = state.withdraw_enrolment_token(&issued.id) {
            tracing::warn!(id = %issued.id, error = %e, "cannot take back an enrolment token whose issue was not recorded");
        }
        return error(
            StatusCode::SERVICE_UNAVAILABLE,
            "the audit record cannot be written now; nothing was handed out",
        );
    }
    info!(id = %issued.id, "enrolment token issued");
    (
        StatusCode::CREATED,
        [(header::CACHE_CONTROL, "no-store")],
        Json(IssuedToken {
            token: issued.token.to_string(),
            id: issued.id,
            subject: issued.subject.into(),
            not_after: issued.not_after_ms,
            max_hosts: issued.max_hosts,
        }),
    )
        .into_response()
}

fn tokens_off() -> Response {
    error(
        StatusCode::NOT_FOUND,
        "enrolment by token is not configured — set [enrolment] token_listen",
    )
}

/// The PKCS#12 file of a bootstrap certificate, as often as it is asked,
/// until the certificate ends or is revoked (SRV-state-stores-contract-pair §11). Each download is
/// on the record.
#[utoipa::path(
    get,
    path = "/api/v1/bootstrap-certificates/{serial}/p12",
    tag = "enrolment",
    params(("serial" = String, Path, description = "the serial, as the list names it")),
    responses(
        (status = 200, description = "The PKCS#12 file, `bootstrap.p12`", content_type = "application/x-pkcs12", body = Vec<u8>),
        (status = 404, description = "No such certificate, no file kept for it, revoked or ended — or enrolment is not configured", body = ErrorBody),
        (status = 503, description = "The audit record cannot be written; nothing was handed out — retry after Retry-After", content_type = "text/plain", body = String, headers(("Retry-After" = u64, description = "Seconds to wait before asking again")))
    )
)]
pub(super) async fn download_bootstrap_p12(
    State(state): State<Arc<OperatorCases>>,
    Path(serial): Path<String>,
) -> Response {
    let none = || {
        error(
            StatusCode::NOT_FOUND,
            format!("no PKCS#12 file for the bootstrap certificate {serial:?}"),
        )
    };
    let (entry, file) = match state.bootstrap_p12(&serial) {
        Some(Ok(Some(found))) => found,
        Some(Ok(None)) => return none(),
        Some(Err(e)) => return error(StatusCode::INTERNAL_SERVER_ERROR, e),
        None => return enrolment_off(),
    };
    // A revocation removes the file before it is answered; one that could not is still no
    // licence to hand it out.
    if state.is_certificate_revoked(&entry.id) {
        let _ = state.forget_bootstrap_p12(&entry.serial);
        return none();
    }
    let recorded = state.record(
        crate::domain::audit::Entry::new("enrolment.bootstrap_p12_downloaded", "downloaded")
            .with("serial", entry.serial.clone()),
    );
    if recorded.is_err() {
        return error(
            StatusCode::SERVICE_UNAVAILABLE,
            "the audit record cannot be written now; nothing was handed out",
        );
    }
    info!(serial = %entry.serial, "bootstrap PKCS#12 file downloaded");
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "application/x-pkcs12".to_string()),
            (
                header::CONTENT_DISPOSITION,
                format!(
                    "attachment; filename=\"{}\"",
                    fleet_protocol::pkcs12::FILE_NAME
                ),
            ),
            (header::CACHE_CONTROL, "no-store".to_string()),
        ],
        file,
    )
        .into_response()
}

/// Deletes a revoked bootstrap certificate's entry, and any PKCS#12 file of it, from the record.
/// Its revocation stays on the list, so it stays refused for as long as it is valid
/// (SEC-enrolment-bootstrap-or-token §7).
#[utoipa::path(
    delete,
    path = "/api/v1/bootstrap-certificates/{serial}",
    tag = "enrolment",
    params(("serial" = String, Path, description = "the serial, as the list names it")),
    responses(
        (status = 204, description = "Deleted from the record; the revocation stays"),
        (status = 403, description = "Refused as a cross-site request (Sec-Fetch-Site)", body = ErrorBody),
        (status = 404, description = "No such certificate on record, or enrolment is not configured", body = ErrorBody),
        (status = 409, description = "The certificate is not revoked — revoke it first", body = ErrorBody),
        (status = 503, description = "The audit record cannot be written; nothing was deleted — retry after Retry-After", content_type = "text/plain", body = String, headers(("Retry-After" = u64, description = "Seconds to wait before asking again")))
    )
)]
pub(super) async fn delete_bootstrap_certificate(
    State(state): State<Arc<OperatorCases>>,
    _csrf: SameOrigin,
    Path(serial): Path<String>,
) -> Response {
    use crate::trust::bootstrap::DeleteError;
    let revoked = |entry: &crate::trust::bootstrap::Entry| state.is_certificate_revoked(&entry.id);
    let recorded = |entry: &crate::trust::bootstrap::Entry| {
        state
            .record(
                crate::domain::audit::Entry::new("enrolment.bootstrap_deleted", "deleted")
                    .with("serial", entry.serial.clone())
                    .with("subject", entry.subject.clone()),
            )
            .is_ok()
    };
    let Some(outcome) = state.delete_bootstrap(&serial, revoked, recorded) else {
        return enrolment_off();
    };
    match outcome {
        Ok(entry) => {
            info!(serial = %entry.serial, "revoked bootstrap certificate deleted from the record");
            StatusCode::NO_CONTENT.into_response()
        }
        Err(DeleteError::NotFound) => error(
            StatusCode::NOT_FOUND,
            format!("no bootstrap certificate {serial:?} on record"),
        ),
        Err(DeleteError::NotRevoked) => error(
            StatusCode::CONFLICT,
            format!("the bootstrap certificate {serial:?} is not revoked — revoke it first"),
        ),
        Err(DeleteError::Unrecorded) => error(
            StatusCode::SERVICE_UNAVAILABLE,
            "the audit record cannot be written now; nothing was deleted",
        ),
        Err(DeleteError::Failed(e)) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

fn enrolment_off() -> Response {
    error(
        StatusCode::NOT_FOUND,
        "enrolment is not configured — set [enrolment] bootstrap_ca_file",
    )
}

fn window_view(until_ms: Option<u64>) -> Response {
    Json(EnrolmentWindow {
        open: until_ms.is_some(),
        until_ms,
    })
    .into_response()
}

/// Whether hosts may enrol now, and until when.
#[utoipa::path(
    get,
    path = "/api/v1/enrolment/window",
    tag = "enrolment",
    responses(
        (status = 200, description = "Whether the window is open, and until when", body = EnrolmentWindow),
        (status = 404, description = "Enrolment is not configured", body = ErrorBody)
    )
)]
pub(super) async fn get_enrolment_window(State(state): State<Arc<OperatorCases>>) -> Response {
    match state.enrolment_window() {
        Some(until) => window_view(until),
        None => enrolment_off(),
    }
}

/// Opens the enrolment window for a bounded time, or moves its end. It is closed by default, and
/// persisted before this answers, so a Server restart keeps it open until its end
/// (SRV-state-stores-contract-pair).
#[utoipa::path(
    post,
    path = "/api/v1/enrolment/window",
    tag = "enrolment",
    request_body = OpenWindow,
    responses(
        (status = 200, description = "The window, open until its new end", body = EnrolmentWindow),
        (status = 400, description = "open_for_secs is out of range", body = ErrorBody),
        (status = 404, description = "Enrolment is not configured", body = ErrorBody),
        (status = 500, description = "The window could not be persisted; it is as it was", body = ErrorBody),
        (status = 503, description = "The audit record cannot be written; nothing was changed — retry after Retry-After", content_type = "text/plain", body = String, headers(("Retry-After" = u64, description = "Seconds to wait before asking again")))
    )
)]
pub(super) async fn open_enrolment_window(
    State(state): State<Arc<OperatorCases>>,
    Json(spec): Json<OpenWindow>,
) -> Response {
    let Some(opened) = state.open_enrolment_window(spec.open_for_secs) else {
        return enrolment_off();
    };
    match opened {
        Ok(until) => {
            info!(secs = spec.open_for_secs, "enrolment window opened");
            state.note(
                crate::domain::audit::Entry::new("enrolment.window", "opened")
                    .with("until_ms", until),
            );
            window_view(Some(until))
        }
        Err(crate::trust::enrolment::WindowError::Invalid(e)) => error(StatusCode::BAD_REQUEST, e),
        Err(crate::trust::enrolment::WindowError::Store(e)) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("the enrolment window could not be persisted: {e}"),
        ),
    }
}

/// Closes the enrolment window now: every enrolling connection ends, and every pending request
/// expires.
#[utoipa::path(
    delete,
    path = "/api/v1/enrolment/window",
    tag = "enrolment",
    responses(
        (status = 204, description = "Closed"),
        (status = 404, description = "Enrolment is not configured", body = ErrorBody),
        (status = 500, description = "Closed, but not persisted: a restart may find the window open until its end", body = ErrorBody),
        (status = 503, description = "The audit record cannot be written; nothing was changed — retry after Retry-After", content_type = "text/plain", body = String, headers(("Retry-After" = u64, description = "Seconds to wait before asking again")))
    )
)]
pub(super) async fn close_enrolment_window(State(state): State<Arc<OperatorCases>>) -> Response {
    if !state.has_enrolment() {
        return enrolment_off();
    }
    // The window is closed only with its entry's place held. It is closed here whatever the store
    // answers, so the entry says `closed` either way.
    let Ok(place) = state.hold_place() else {
        return crate::listeners::answers::busy();
    };
    let Some((expired, saved)) = state.close_enrolment_window() else {
        return enrolment_off();
    };
    info!("enrolment window closed");
    fill_place(
        place,
        crate::domain::audit::Entry::new("enrolment.window", "closed")
            .with("expired_requests", expired),
    );
    match saved {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!(
                "the enrolment window is closed, but that could not be persisted — a restart may \
                 find it open until its end: {e}"
            ),
        ),
    }
}

/// The enrolment requests waiting for an operator, oldest first.
#[utoipa::path(
    get,
    path = "/api/v1/enrolments",
    tag = "enrolment",
    responses(
        (status = 200, description = "The waiting enrolment requests, oldest first", body = Vec<PendingEnrolment>),
        (status = 404, description = "Enrolment is not configured", body = ErrorBody)
    )
)]
pub(super) async fn list_enrolments(State(state): State<Arc<OperatorCases>>) -> Response {
    let Some(pending) = state.enrolments() else {
        return enrolment_off();
    };
    let pending: Vec<PendingEnrolment> = pending
        .into_iter()
        .map(|p| {
            let carried = p.requester.carried().clone();
            let (bootstrap_fingerprint, bootstrap_serial, token) = match &p.requester {
                crate::trust::enrolment::Requester::Bootstrap(bootstrap) => (
                    Some(bootstrap.bootstrap_fingerprint.clone()),
                    Some(bootstrap.bootstrap.serial.clone()),
                    None,
                ),
                crate::trust::enrolment::Requester::Token(token) => {
                    (None, None, Some(token.token.clone()))
                }
            };
            let values: Option<HostSubject> = carried.clone().ok().map(Into::into);
            let (bootstrap_subject, token_subject) = if token.is_some() {
                (None, values)
            } else {
                (values, None)
            };
            PendingEnrolment {
                id: p.id,
                arrived_ms: p.arrived_ms,
                peer: p.requester.peer().map(|ip| ip.to_string()),
                gateway: p.requester.gateway().map(str::to_string),
                key_fingerprint: p.key_fingerprint,
                bootstrap_subject,
                subject_refusal: carried.err(),
                bootstrap_fingerprint,
                bootstrap_serial,
                token,
                token_subject,
            }
        })
        .collect();
    Json(pending).into_response()
}

/// Approves one enrolment request: the client CA signs it, and the host is handed its certificate.
#[utoipa::path(
    post,
    path = "/api/v1/enrolments/{id}/approve",
    tag = "enrolment",
    params(("id" = String, Path, description = "the request's id")),
    responses(
        (status = 204, description = "Approved and signed"),
        (status = 403, description = "Refused as a cross-site request (Sec-Fetch-Site)", body = ErrorBody),
        (status = 404, description = "No such pending request, or enrolment is not configured", body = ErrorBody),
        (status = 409, description = "The CA could not sign the request, its bootstrap certificate is revoked, that certificate's subject breaks the rules of SEC-enrolment-bootstrap-or-token §1 — the message names the attribute —, or another Server instance is deciding the request at this moment; nothing is signed", body = ErrorBody),
        (status = 500, description = "The approval could not be persisted; the request still waits", body = ErrorBody),
        (status = 503, description = "The audit record cannot be written; nothing was changed — retry after Retry-After", content_type = "text/plain", body = String, headers(("Retry-After" = u64, description = "Seconds to wait before asking again")))
    )
)]
pub(super) async fn approve_enrolment(
    State(state): State<Arc<OperatorCases>>,
    _csrf: SameOrigin,
    Path(id): Path<String>,
) -> Response {
    match state.approve_enrolment(&id) {
        Ok(serial) => {
            info!(request = %id, serial = %serial, "enrolment request approved");
            StatusCode::NO_CONTENT.into_response()
        }
        Err(crate::trust::enrolment::DecisionError::NotFound) => error(
            StatusCode::NOT_FOUND,
            format!("no pending enrolment request {id:?}"),
        ),
        Err(crate::trust::enrolment::DecisionError::Revoked) => error(
            StatusCode::CONFLICT,
            format!(
                "enrolment request {id:?} came with a bootstrap certificate that is revoked; it is \
                 withdrawn, and nothing was signed"
            ),
        ),
        Err(
            crate::trust::enrolment::DecisionError::Subject(e)
            | crate::trust::enrolment::DecisionError::Sign(e),
        ) => error(StatusCode::CONFLICT, e),
        Err(crate::trust::enrolment::DecisionError::Deciding) => deciding(&id),
        Err(crate::trust::enrolment::DecisionError::Store(e)) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("the approval could not be persisted, and the request still waits: {e}"),
        ),
    }
}

/// The answer to a decision on a request another Server instance is deciding at this moment.
fn deciding(id: &str) -> Response {
    error(
        StatusCode::CONFLICT,
        format!(
            "another Server instance is deciding enrolment request {id:?} at this moment, and \
             nothing was decided here; asked again once it is decided, this answers 404"
        ),
    )
}

/// Rejects the key of one enrolment request, beyond its window: a request waiting for it is
/// decided and its connection closed, and a request for it is refused whenever it arrives. An id
/// the queue does not hold is rejected before its request arrives, with the window open or closed.
#[utoipa::path(
    post,
    path = "/api/v1/enrolments/{id}/reject",
    tag = "enrolment",
    params(("id" = String, Path, description = "the request's id, the SHA-256 fingerprint of its key: 64 lowercase hexadecimal digits")),
    responses(
        (status = 204, description = "Rejected, whether the queue held the request or not; a request for the key is refused from now on"),
        (status = 400, description = "The id is not 64 lowercase hexadecimal digits", body = ErrorBody),
        (status = 403, description = "Refused as a cross-site request (Sec-Fetch-Site)", body = ErrorBody),
        (status = 404, description = "The queue holds the request decided already, or enrolment is not configured", body = ErrorBody),
        (status = 409, description = "Another Server instance is deciding the request at this moment; nothing is decided", body = ErrorBody),
        (status = 500, description = "The rejection could not be persisted; the request still waits", body = ErrorBody),
        (status = 503, description = "The audit record cannot be written; nothing was changed — retry after Retry-After", content_type = "text/plain", body = String, headers(("Retry-After" = u64, description = "Seconds to wait before asking again")))
    )
)]
pub(super) async fn reject_enrolment(
    State(state): State<Arc<OperatorCases>>,
    _csrf: SameOrigin,
    Path(id): Path<String>,
) -> Response {
    if !state.has_enrolment() {
        return enrolment_off();
    }
    if !crate::trust::enrolment::is_key_id(&id) {
        return error(
            StatusCode::BAD_REQUEST,
            format!(
                "{id:?} is not an enrolment request's id: the SHA-256 fingerprint of its key, 64 \
                 lowercase hexadecimal digits"
            ),
        );
    }
    let gateway = state.enrolment_gateway(&id);
    // A request is rejected only with its entry's place held, so a restore rejects it again; only
    // a rejection known to have failed gives the place back unwritten.
    let Ok(place) = state.hold_place() else {
        return crate::listeners::answers::busy();
    };
    let rejection = |outcome: &str| {
        crate::domain::audit::Entry::new("enrolment.rejected", outcome)
            .with("id", id.clone())
            .with("gateway", gateway.clone())
    };
    let Some(outcome) = state.reject_enrolment(&id) else {
        return enrolment_off();
    };
    match outcome {
        Ok(rejected) => {
            let queued = rejected == crate::trust::enrolment::Rejection::Queued;
            info!(request = %id, queued, "enrolment request rejected");
            fill_place(place, rejection("rejected").with("queued", queued));
            StatusCode::NO_CONTENT.into_response()
        }
        Err(crate::trust::enrolment::DecisionError::Deciding) => deciding(&id),
        Err(crate::trust::enrolment::DecisionError::Store(e)) => {
            // The store may hold it all the same, so the record names it, toward rejecting it
            // again at a restore.
            fill_place(place, rejection("unknown"));
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("the rejection could not be persisted, and the request still waits: {e}"),
            )
        }
        Err(_) => error(
            StatusCode::NOT_FOUND,
            format!("enrolment request {id:?} is decided already"),
        ),
    }
}
