//! Hosts and certificates: what the client CA signed, the hosts and their Gateway mark, and the
//! revocations (SEC-admission-bootstrap-ca-optional).

use super::*;

/// One certificate the client CA signed (SRV-state-stores-contract-pair §9).
#[derive(Serialize, ToSchema)]
struct CertificateView {
    /// `client` — the CA that signed it, as a revocation names it.
    authority: String,
    /// The issuer's name, for reading.
    issuer: String,
    /// The serial, lowercase hex.
    serial: String,
    subject: String,
    /// The SHA-256 fingerprint of the certified public key, hex.
    key_fingerprint: String,
    not_after_ms: u64,
    /// The `instance_uid` of the message that carried the CSR, hex.
    instance_uid: String,
    issued_ms: u64,
    /// On a renewal, the certificate it renewed.
    #[serde(skip_serializing_if = "Option::is_none")]
    predecessor: Option<CertificateRef>,
    /// The host it was issued to (SEC-bootstrap-certificates-and-enrolment §11); absent on one an operator provisioned.
    #[serde(skip_serializing_if = "Option::is_none")]
    host: Option<String>,
}

/// A Host: what a client certificate's host id names (SEC-bootstrap-certificates-and-enrolment §11, SRV-fleet-record-agents-hosts).
#[derive(Serialize, ToSchema)]
struct HostView {
    host: String,
    /// What it is shown by: the `host.name` its Client Agent reports, else the host id. Shown
    /// only; it decides nothing (SRV-fleet-record-agents-hosts §24).
    name: String,
    /// A Gateway speaks for any Agent; any other host only for those it reported first.
    gateway: bool,
    /// The `instance_uid`s it speaks for, hex.
    instance_uids: Vec<String>,
    /// How many valid certificates it holds — at most three.
    certificates: usize,
    /// The subject values of the client certificate it was issued (SRV-fleet-record-agents-hosts §15), which the
    /// Agents arriving over it directly carry as `fleet.host.*`.
    subject: HostSubject,
    /// When its enrolment was approved, in milliseconds since the Unix epoch; absent for a Host a
    /// provisioned certificate made at its first report.
    #[serde(skip_serializing_if = "Option::is_none")]
    approved_ms: Option<u64>,
    /// The Agents whose record names it as the Host they last arrived over (SRV-fleet-record-agents-hosts §16) —
    /// for a Gateway, the Agents behind it.
    agents: Vec<HostAgent>,
}

/// The subject values a Host carries (SRV-fleet-record-agents-hosts §15), or a bootstrap certificate carries into
/// the host certificate an approval issues (CLT-modes-and-gateway §23); an empty one is absent from the
/// certificate.
#[derive(Serialize, ToSchema)]
pub(super) struct HostSubject {
    /// `C`, as `fleet.host.country`.
    country: String,
    /// `ST`, as `fleet.host.state`.
    state: String,
    /// `L`, as `fleet.host.locality`.
    locality: String,
    /// `O`, as `fleet.host.organization`.
    organization: String,
    /// `OU`, as `fleet.host.site`.
    organizational_unit: String,
    /// `organizationIdentifier`, as `fleet.host.organization_id`.
    organization_identifier: String,
}

impl From<crate::trust::revocation::SubjectValues> for HostSubject {
    fn from(values: crate::trust::revocation::SubjectValues) -> Self {
        HostSubject {
            country: values.country,
            state: values.state,
            locality: values.locality,
            organization: values.organization,
            organizational_unit: values.organizational_unit,
            organization_identifier: values.organization_identifier,
        }
    }
}

/// One Agent under the Host it arrived over (SRV-fleet-record-agents-hosts §24).
#[derive(Serialize, ToSchema)]
struct HostAgent {
    instance_uid: String,
    service_name: String,
    service_instance_name: String,
    /// The `host.name` it reports, or empty.
    host_name: String,
    /// Whether it is a Client Agent: it reports `supervisor.kind.*`.
    client: bool,
    /// The Instance UID of its Client Agent — its own, for the Client Agent — or empty when the
    /// Server cannot tell.
    client_agent: String,
    /// Behind a Gateway, the machine it is grouped by (`host.id=…`, else `host.name=…`); empty on a
    /// direct connection.
    machine: String,
    /// Its group holds more than one Client Agent, so it inherits nothing.
    ambiguous: bool,
    connected: bool,
}

/// Whether a host is a Gateway.
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct GatewayRequest {
    pub(super) gateway: bool,
}

/// A certificate by the CA that issued it and its serial.
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
struct CertificateRef {
    /// `client` for the client CA, `bootstrap` for the bootstrap CA of `[enrolment]`.
    authority: String,
    /// The serial in hex, as `openssl x509 -noout -serial` prints it; colons, spaces, case and
    /// leading zeros are ignored.
    serial: String,
}

/// What to revoke: a certificate (SEC-admission-bootstrap-ca-optional §27).
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
struct RevokeRequest {
    certificate: CertificateRef,
}

/// One revocation (SEC-admission-bootstrap-ca-optional §30).
#[derive(Serialize, ToSchema)]
struct RevocationView {
    /// What `DELETE` names.
    id: String,
    /// `certificate`.
    kind: &'static str,
    revoked_ms: u64,
    certificate: CertificateRef,
}

impl RevocationView {
    fn of(entry: crate::trust::revocation::Revocation) -> Self {
        let crate::trust::revocation::Revoked::Certificate {
            authority, serial, ..
        } = entry.revoked;
        RevocationView {
            id: entry.id,
            kind: "certificate",
            revoked_ms: entry.revoked_ms,
            certificate: CertificateRef { authority, serial },
        }
    }
}

/// Writes what an act did into the place [`OperatorCases::hold_place`] held for it.
pub(super) fn fill_place(
    place: Option<crate::domain::audit::Permit>,
    entry: crate::domain::audit::Entry,
) {
    if let Some(place) = place {
        place.write(entry);
    }
}

fn revocation_entry(
    event: &str,
    outcome: &str,
    entry: &crate::trust::revocation::Revocation,
) -> crate::domain::audit::Entry {
    let crate::trust::revocation::Revoked::Certificate {
        authority, serial, ..
    } = &entry.revoked;
    crate::domain::audit::Entry::new(event, outcome)
        .with("id", entry.id.clone())
        .with("kind", "certificate")
        .with("authority", authority.clone())
        .with("serial", serial.clone())
}

fn revocation_off() -> Response {
    error(StatusCode::NOT_FOUND, "revocation is not configured")
}

/// Every certificate the client CA signed that has not yet expired, oldest first, a page at a
/// time where `limit` asks for one.
#[utoipa::path(
    get,
    path = "/api/v1/certificates",
    tag = "revocation",
    params(
        ("limit" = Option<u32>, Query, description = LIMIT_DOC),
        ("cursor" = Option<String>, Query, description = "The position the page starts after, from the Link of the page before"),
        ("q" = Option<String>, Query, description = "A case-insensitive substring of the subject, the serial or the host")
    ),
    responses(
        (status = 200, description = "Every unexpired certificate the client CA signed that matches, by the time it was issued, then by issuer and serial", body = Vec<CertificateView>,
            headers(
                ("X-Total-Count" = u64, description = "How many certificates match the filters"),
                ("Link" = String, description = "The next page, rel=\"next\"; absent on the last")
            )),
        (status = 400, description = "A parameter this route does not take, one that is not valid, a cursor that names no position of this list, or more than 10000 without limit", body = ErrorBody),
        (status = 404, description = "Revocation is not configured", body = ErrorBody)
    )
)]
pub(super) async fn list_certificates(
    State(state): State<Arc<OperatorCases>>,
    RawQuery(raw): RawQuery,
) -> Response {
    if !state.has_revocations() {
        return revocation_off();
    }
    let asked = match Asked::parse(raw.as_deref(), &["q"]) {
        Ok(asked) => asked,
        Err((status, message)) => return error(status, message),
    };
    let after = match asked.after_keyed(false) {
        Ok(after) => after,
        Err((status, message)) => return error(status, message),
    };
    let q = asked.q();
    let authority = |id: &crate::trust::revocation::CertId| {
        state
            .authority_role(&id.issuer)
            .unwrap_or_else(|| "unknown".to_string())
    };
    let issued: Vec<(crate::domain::listing::Position, CertificateView)> = state
        .issued_certificates()
        .unwrap_or_default()
        .into_iter()
        .filter(|issued| {
            q.as_ref().is_none_or(|q| {
                [
                    issued.facts.subject.as_str(),
                    issued.facts.id.serial.as_str(),
                    issued.facts.host.as_deref().unwrap_or_default(),
                ]
                .iter()
                .any(|field| field.to_lowercase().contains(q.as_str()))
            })
        })
        .map(|issued| {
            let position = crate::domain::listing::Position {
                key: crate::domain::listing::Key::Int(issued.issued_ms as i64),
                tiebreak: format!("{}\n{}", issued.facts.id.issuer, issued.facts.id.serial),
            };
            let view = CertificateView {
                authority: authority(&issued.facts.id),
                issuer: issued.facts.issuer_name,
                serial: issued.facts.id.serial,
                subject: issued.facts.subject,
                key_fingerprint: issued.facts.key_fingerprint,
                not_after_ms: issued.facts.not_after_ms,
                instance_uid: issued.instance_uid,
                issued_ms: issued.issued_ms,
                predecessor: issued.predecessor.map(|id| CertificateRef {
                    authority: authority(&id),
                    serial: id.serial,
                }),
                host: issued.facts.host,
            };
            (position, view)
        })
        .collect();
    let page = paging::cut(&asked, after.as_ref(), issued);
    asked.answer("/api/v1/certificates", page.entries, page.total, page.next)
}

/// Every Host, by host id, with its subject values and the Agents that arrived over it, a page at
/// a time where `limit` asks for one.
#[utoipa::path(
    get,
    path = "/api/v1/hosts",
    tag = "revocation",
    params(
        ("limit" = Option<u32>, Query, description = LIMIT_DOC),
        ("cursor" = Option<String>, Query, description = "The position the page starts after, from the Link of the page before"),
        ("q" = Option<String>, Query, description = "A case-insensitive substring of the host id or one of its subject values"),
        ("gateway" = Option<bool>, Query, description = "Only the Gateways, or only the Hosts that are none")
    ),
    responses(
        (status = 200, description = "Every Host that matches, by host id, with its subject values and the Agents that arrived over it (SRV-fleet-record-agents-hosts)", body = Vec<HostView>,
            headers(
                ("X-Total-Count" = u64, description = "How many Hosts match the filters"),
                ("Link" = String, description = "The next page, rel=\"next\"; absent on the last")
            )),
        (status = 400, description = "A parameter this route does not take, one that is not valid, a cursor that names no position of this list, or more than 10000 without limit", body = ErrorBody),
        (status = 404, description = "Revocation is not configured", body = ErrorBody),
        (status = 500, description = "The fleet cannot be read from the store", body = ErrorBody)
    )
)]
pub(super) async fn list_hosts(
    State(state): State<Arc<OperatorCases>>,
    RawQuery(raw): RawQuery,
) -> Response {
    if !state.has_revocations() {
        return revocation_off();
    }
    let asked = match Asked::parse(raw.as_deref(), &["q", "gateway"]) {
        Ok(asked) => asked,
        Err((status, message)) => return error(status, message),
    };
    let (after, gateway) = match (asked.after_keyed(true), asked.flag("gateway")) {
        (Ok(after), Ok(gateway)) => (after, gateway),
        (Err((status, message)), _) | (_, Err((status, message))) => return error(status, message),
    };
    let q = asked.q();
    let matching: Vec<_> = state
        .hosts()
        .unwrap_or_default()
        .into_iter()
        .filter(|(host, entry, _)| {
            gateway.is_none_or(|gateway| gateway == entry.gateway)
                && q.as_ref().is_none_or(|q| {
                    std::iter::once(host.as_str())
                        .chain(entry.subject.attributes().map(|(_, value)| value))
                        .any(|field| field.to_lowercase().contains(q.as_str()))
                })
        })
        .map(|(host, entry, certificates)| {
            let position = crate::domain::listing::Position {
                key: crate::domain::listing::Key::Text(host.clone()),
                tiebreak: host.clone(),
            };
            (position, (host, entry, certificates))
        })
        .collect();
    let page = paging::cut(&asked, after.as_ref(), matching);
    let mut carried = match state.host_agents() {
        Ok(carried) => carried,
        Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let hosts: Vec<HostView> = page
        .entries
        .into_iter()
        .map(|(host, entry, certificates)| {
            let agents = carried.remove(&host).unwrap_or_default();
            HostView {
                name: agents.name.unwrap_or_else(|| host.clone()),
                host,
                gateway: entry.gateway,
                instance_uids: entry.instance_uids.into_iter().collect(),
                certificates,
                subject: entry.subject.into(),
                approved_ms: entry.approved_ms,
                agents: agents
                    .agents
                    .into_iter()
                    .map(|agent| HostAgent {
                        instance_uid: agent.instance_uid,
                        service_name: agent.service_name,
                        service_instance_name: agent.service_instance_name,
                        host_name: agent.host_name,
                        client: agent.client,
                        client_agent: agent.client_agent,
                        machine: agent.machine,
                        ambiguous: agent.ambiguous,
                        connected: agent.connected,
                    })
                    .collect(),
            }
        })
        .collect();
    asked.answer("/api/v1/hosts", hosts, page.total, page.next)
}

/// Marks a host as a Gateway, which speaks for the Agents behind it, or takes the mark away.
#[utoipa::path(
    put,
    path = "/api/v1/hosts/{host}/gateway",
    tag = "revocation",
    params(("host" = String, Path, description = "the host, as its certificates name it")),
    request_body = GatewayRequest,
    responses(
        (status = 204, description = "Set"),
        (status = 403, description = "Refused as a cross-site request (Sec-Fetch-Site)", body = ErrorBody),
        (status = 404, description = "No such host, or revocation is not configured", body = ErrorBody),
        (status = 503, description = "The audit record cannot be written; nothing was changed — retry after Retry-After", content_type = "text/plain", body = String, headers(("Retry-After" = u64, description = "Seconds to wait before asking again")))
    )
)]
pub(super) async fn set_gateway(
    State(state): State<Arc<OperatorCases>>,
    _csrf: SameOrigin,
    Path(host): Path<String>,
    Json(request): Json<GatewayRequest>,
) -> Response {
    if !state.has_revocations() {
        return revocation_off();
    }
    // A mark is set or cleared only with its entry's place held, so a restore finds every mark
    // cleared; only a change known to have failed gives the place back unwritten.
    let Ok(place) = state.hold_place() else {
        return crate::listeners::answers::busy();
    };
    let mark = |outcome: &str| {
        crate::domain::audit::Entry::new("host.gateway", outcome)
            .with("host", host.clone())
            .with("gateway", request.gateway)
    };
    // Off the async workers: a mark of a Host this instance held no copy of reads the ledger
    // again before it answers.
    let marked = tokio::task::spawn_blocking({
        let (state, host, gateway) = (state.clone(), host.clone(), request.gateway);
        move || state.set_gateway(&host, gateway)
    })
    .await
    .unwrap_or_else(|e| Err(format!("the mark ended: {e}")));
    match marked {
        Ok(true) => {
            info!(%host, gateway = request.gateway, "gateway mark set");
            fill_place(place, mark(if request.gateway { "set" } else { "cleared" }));
            StatusCode::NO_CONTENT.into_response()
        }
        Ok(false) => error(StatusCode::NOT_FOUND, format!("no host {host:?}")),
        Err(e) => {
            // The store may hold it all the same, so the record names what was asked; a restore
            // clears the mark, whichever it was (toward withdrawing trust).
            fill_place(place, mark("unknown"));
            error(StatusCode::INTERNAL_SERVER_ERROR, e)
        }
    }
}

/// The revocation list, oldest first, a page at a time where `limit` asks for one.
#[utoipa::path(
    get,
    path = "/api/v1/revocations",
    tag = "revocation",
    params(
        ("limit" = Option<u32>, Query, description = LIMIT_DOC),
        ("cursor" = Option<String>, Query, description = "The position the page starts after, from the Link of the page before"),
        ("q" = Option<String>, Query, description = "A case-insensitive substring of the serial, or of the subject or the host of the certificate revoked while the register holds it")
    ),
    responses(
        (status = 200, description = "The revocations that match, by the time they were made, then by id", body = Vec<RevocationView>,
            headers(
                ("X-Total-Count" = u64, description = "How many revocations match the filters"),
                ("Link" = String, description = "The next page, rel=\"next\"; absent on the last")
            )),
        (status = 400, description = "A parameter this route does not take, one that is not valid, a cursor that names no position of this list, or more than 10000 without limit", body = ErrorBody),
        (status = 404, description = "Revocation is not configured", body = ErrorBody)
    )
)]
pub(super) async fn list_revocations(
    State(state): State<Arc<OperatorCases>>,
    RawQuery(raw): RawQuery,
) -> Response {
    if !state.has_revocations() {
        return revocation_off();
    }
    let asked = match Asked::parse(raw.as_deref(), &["q"]) {
        Ok(asked) => asked,
        Err((status, message)) => return error(status, message),
    };
    let after = match asked.after_keyed(false) {
        Ok(after) => after,
        Err((status, message)) => return error(status, message),
    };
    let q = asked.q();
    // What the register says of a revoked certificate, while it holds it.
    let issued: BTreeMap<(String, String), (String, String)> = match &q {
        None => BTreeMap::new(),
        Some(_) => state
            .issued_certificates()
            .unwrap_or_default()
            .into_iter()
            .map(|issued| {
                (
                    (issued.facts.id.issuer, issued.facts.id.serial),
                    (issued.facts.subject, issued.facts.host.unwrap_or_default()),
                )
            })
            .collect(),
    };
    let matching: Vec<(crate::domain::listing::Position, RevocationView)> = state
        .revocation_list()
        .unwrap_or_default()
        .into_iter()
        .filter(|entry| {
            let Some(q) = &q else { return true };
            let crate::trust::revocation::Revoked::Certificate {
                issuers, serial, ..
            } = &entry.revoked;
            serial.to_lowercase().contains(q.as_str())
                || issuers.iter().any(|issuer| {
                    issued
                        .get(&(issuer.clone(), serial.clone()))
                        .is_some_and(|(subject, host)| {
                            subject.to_lowercase().contains(q.as_str())
                                || host.to_lowercase().contains(q.as_str())
                        })
                })
        })
        .map(|entry| {
            let position = crate::domain::listing::Position {
                key: crate::domain::listing::Key::Int(entry.revoked_ms as i64),
                tiebreak: entry.id.clone(),
            };
            (position, RevocationView::of(entry))
        })
        .collect();
    let page = paging::cut(&asked, after.as_ref(), matching);
    asked.answer("/api/v1/revocations", page.entries, page.total, page.next)
}

/// Revokes a certificate, and every renewal of it. Every session it admitted ends at once, and no
/// new one is admitted. There is no credential to revoke: the Agent plane admits by client
/// certificate alone (SEC-admission-bootstrap-ca-optional §29).
#[utoipa::path(
    post,
    path = "/api/v1/revocations",
    tag = "revocation",
    request_body = RevokeRequest,
    responses(
        (status = 201, description = "Revoked; the new entry of the list", body = RevocationView),
        (status = 400, description = "No certificate named, a field this route does not know, an authority this Server does not have, a serial that is not hex, or a credential named, which the Agent plane does not have", body = ErrorBody),
        (status = 403, description = "Refused as a cross-site request (Sec-Fetch-Site)", body = ErrorBody),
        (status = 404, description = "Revocation is not configured", body = ErrorBody),
        (status = 507, description = "The list is full", body = ErrorBody),
        (status = 503, description = "The audit record cannot be written; nothing was changed — retry after Retry-After", content_type = "text/plain", body = String, headers(("Retry-After" = u64, description = "Seconds to wait before asking again")))
    )
)]
pub(super) async fn revoke(
    State(state): State<Arc<OperatorCases>>,
    _csrf: SameOrigin,
    Json(body): Json<serde_json::Value>,
) -> Response {
    use crate::trust::revocation::RevokeError;
    if !state.has_revocations() {
        return revocation_off();
    }
    // Named before the body is read as a request, so the answer says why rather than that the
    // field is unknown.
    if body.get("credential").is_some() {
        return error(
            StatusCode::BAD_REQUEST,
            "credential is refused — the Agent plane admits by client certificate alone, so \
             there is no credential to revoke; name a certificate",
        );
    }
    let request = match serde_json::from_value::<RevokeRequest>(body) {
        Ok(request) => request,
        Err(e) => return error(StatusCode::BAD_REQUEST, e.to_string()),
    };
    // A revocation is made only with its entry's place held, so the record names every certificate
    // revoked; only one known to have failed gives the place back unwritten.
    let Ok(place) = state.hold_place() else {
        return crate::listeners::answers::busy();
    };
    let Some(outcome) =
        state.revoke_certificate(&request.certificate.authority, &request.certificate.serial)
    else {
        return revocation_off();
    };
    match outcome {
        Ok(entry) => {
            info!(revocation = %entry.id, "revoked");
            // A revoked bootstrap certificate's PKCS#12 file goes before the answer (SRV-state-stores-contract-pair §11);
            // the download refuses it either way.
            let crate::trust::revocation::Revoked::Certificate {
                authority,
                issuers,
                serial,
            } = &entry.revoked;
            let mut withdrawn = 0;
            if authority == "bootstrap" {
                // The requests it carried wait no longer, on every instance (SEC-admission-bootstrap-ca-optional §28);
                // approving one is refused either way.
                withdrawn = state.withdraw_revoked(issuers, serial);
            }
            // Written before anything after the revocation can fail: the revocation is made.
            fill_place(
                place,
                revocation_entry("revocation.revoked", "revoked", &entry)
                    .with("withdrawn_requests", withdrawn),
            );
            if authority == "bootstrap" {
                if let Some(Err(e)) = state.forget_bootstrap_p12(serial) {
                    // Said, not swallowed: lifting this revocation would make the file
                    // downloadable again.
                    warn!(serial = %serial, "cannot remove the revoked PKCS#12 file: {e}");
                    return error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        format!(
                            "revoked as {}, but its PKCS#12 file could not be removed: {e}",
                            entry.id
                        ),
                    );
                }
            }
            (StatusCode::CREATED, Json(RevocationView::of(entry))).into_response()
        }
        Err(RevokeError::Invalid(e)) => error(StatusCode::BAD_REQUEST, e),
        Err(RevokeError::Full) => error(
            StatusCode::INSUFFICIENT_STORAGE,
            format!(
                "the revocation list holds {} entries already",
                crate::trust::revocation::MAX_REVOCATIONS
            ),
        ),
        Err(RevokeError::Store {
            error: e,
            attempted,
        }) => {
            // The store may hold it all the same, so the record names it, toward revoking it
            // again at a restore.
            fill_place(
                place,
                revocation_entry("revocation.revoked", "unknown", &attempted),
            );
            error(StatusCode::INTERNAL_SERVER_ERROR, e)
        }
    }
}

/// Lifts one revocation. It takes effect at the next connection.
#[utoipa::path(
    delete,
    path = "/api/v1/revocations/{id}",
    tag = "revocation",
    params(("id" = String, Path, description = "the revocation's id")),
    responses(
        (status = 204, description = "Lifted"),
        (status = 403, description = "Refused as a cross-site request (Sec-Fetch-Site)", body = ErrorBody),
        (status = 404, description = "No such revocation, or revocation is not configured", body = ErrorBody),
        (status = 503, description = "The audit record cannot be written; nothing was changed — retry after Retry-After", content_type = "text/plain", body = String, headers(("Retry-After" = u64, description = "Seconds to wait before asking again")))
    )
)]
pub(super) async fn lift_revocation(
    State(state): State<Arc<OperatorCases>>,
    _csrf: SameOrigin,
    Path(id): Path<String>,
) -> Response {
    let Some(outcome) = state.lift_revocation(&id) else {
        return revocation_off();
    };
    match outcome {
        Ok(true) => {
            info!(revocation = %id, "revocation lifted");
            state.note(
                crate::domain::audit::Entry::new("revocation.lifted", "lifted")
                    .with("id", id.clone()),
            );
            StatusCode::NO_CONTENT.into_response()
        }
        Ok(false) => error(StatusCode::NOT_FOUND, format!("no revocation {id:?}")),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}
