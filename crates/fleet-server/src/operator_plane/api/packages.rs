//! Packages and their entries and signatures (PKG-signed-packages-and-delivery), the upload that
//! streams an entry, and the signed floors below which no Client takes one (PKG-versions-high-
//! water-mark-floor).

use super::*;

/// One artifact's Ed25519 signature, as the operator supplies it (PKG-signed-packages-and-delivery).
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct SignatureSpec {
    /// The signature over the entry's statement — the Agent type, the version and the artifact's
    /// SHA-256 — hex-encoded, as `opamp-fleetctl package sign` prints it.
    signature: String,
    /// The operator's ML-DSA-65 signature over the same statement, hex-encoded, as
    /// `opamp-fleetctl package sign --ml-dsa-key` prints it (PKG-signatures-hybrid-ml-dsa §10).
    /// Optional. The pair is written as given, so a write without it removes a stored one. An
    /// Agent that reports `opamp_fleet.package.signature = ed25519+ml-dsa-65` is offered the entry
    /// only with it.
    #[serde(default)]
    signature_ml_dsa: Option<String>,
}

/// One stored **Package** as the API shows it (PKG-signed-packages-and-delivery) — never its artifact bytes.
///
/// A Package is identified by *(Agent type, version)*, stated at creation and never edited: a new
/// version is a new Package. It holds one entry per platform and aims at nobody — the Deployments
/// that hold it do (PKG-signed-packages-and-delivery). **Saving never distributes anything** (SRV-deployments-and-pinned-rollouts): a Package reaches
/// an Agent only through a rollout act, and which Agents run it is answered per Agent by
/// `GET /api/v1/agents`.
#[derive(Serialize, ToSchema)]
struct PackageSetView {
    /// The Agent type this Package is built for, matched raw against the `service.name` an Agent
    /// reports before anything else is considered (PKG-signed-packages-and-delivery). Half its identity — and the name it
    /// carries on the wire, which is why it never holds the version.
    agent_type: String,
    /// The version every entry of this Package shares. The other half of its identity.
    version: String,
    /// What an operator reads: the Agent type and the version together. Derived, never stored.
    display_name: String,
    /// One entry per platform. An Agent is offered the one built for the machine it reported, and
    /// never another (PKG-signed-packages-and-delivery).
    entries: Vec<PackageEntryView>,
    /// The Deployments that hold this Package, in name order.
    ///
    /// This is where "whom does it reach" is answered: a Package aims at nobody by itself
    /// (PKG-signed-packages-and-delivery), so an empty list means it is stored and no rollout act can release it.
    deployments: Vec<String>,
}

/// One platform's entry of a Package: an uploaded artifact and its signature (PKG-signed-packages-and-delivery).
#[derive(Serialize, ToSchema)]
struct PackageEntryView {
    /// The operating system, as `os.type` reports it: `linux`, `darwin`, `windows`.
    os: String,
    /// The architecture, as `host.arch` reports it: `amd64`, `arm64`.
    arch: String,
    /// The artifact's size in bytes.
    size: u64,
    /// The artifact's SHA-256, hex — **the exact value the Agent verifies what it downloaded
    /// against** (PKG-signed-packages-and-delivery). Reading it is how an operator answers "did this host take my bytes"
    /// without trusting a status field: it is the same string the Agent reports back in its
    /// `PackageStatuses`, and the same one `opamp-fleetctl package sha256` prints locally.
    content_hash: String,
    /// The per-package hash this entry is offered under, hex. An Agent echoes it once it is in
    /// sync, and the Server stops re-offering while the two agree — so a rollout that seems not to
    /// travel is answered here rather than by reading logs.
    package_hash: String,
    /// The operator's Ed25519 signature over this entry, hex, as `opamp-fleetctl package sign`
    /// prints it (PKG-signed-packages-and-delivery); absent while the entry is unsigned. An unsigned entry is offered to
    /// nobody.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    signature: Option<String>,
    /// What the Server found when it checked that signature against `[packages] verification_key`
    /// (PKG-signed-packages-and-delivery). Feedback only: an `invalid` one is stored and offered, and the Agent's own check
    /// decides.
    signature_state: SignatureStateView,
    /// The operator's ML-DSA-65 signature over this entry, hex, as `opamp-fleetctl package sign
    /// --ml-dsa-key` prints it (PKG-signatures-hybrid-ml-dsa §10); absent while the entry carries
    /// none. An Agent that reports `opamp_fleet.package.signature = ed25519+ml-dsa-65` is offered
    /// the entry only with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    signature_ml_dsa: Option<String>,
    /// What the Server found when it checked that ML-DSA-65 signature against `[packages]
    /// verification_key_ml_dsa` (PKG-signatures-hybrid-ml-dsa §6 and §10): `missing` while the
    /// entry carries none, `unchecked` while the Server holds no such key. Feedback only: an
    /// `invalid` one is stored and offered, and the Agent's own check decides. One that covers
    /// other bytes than the entry holds is `invalid`.
    signature_ml_dsa_state: SignatureStateView,
}

/// What the Server found when it checked a signature (PKG-signed-packages-and-delivery,
/// PKG-signatures-hybrid-ml-dsa §10): an Ed25519 one against `[packages] verification_key`, an
/// ML-DSA-65 one against `[packages] verification_key_ml_dsa`.
#[derive(Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
enum SignatureStateView {
    /// The entry carries no such signature. Without the Ed25519 one it is offered to nobody;
    /// without the ML-DSA-65 one, to no Agent that requires both.
    Missing,
    /// The signature verifies against the Server's key for it.
    Valid,
    /// The signature does not verify against that key. Stored, shown as a warning, and never
    /// refused: the Agent's check decides.
    Invalid,
    /// The signature is there, and the Server holds no key to check it with.
    Unchecked,
}

impl From<SignatureState> for SignatureStateView {
    fn from(state: SignatureState) -> Self {
        match state {
            SignatureState::Missing => SignatureStateView::Missing,
            SignatureState::Valid => SignatureStateView::Valid,
            SignatureState::Invalid => SignatureStateView::Invalid,
            SignatureState::Unchecked => SignatureStateView::Unchecked,
        }
    }
}

impl PackageSetView {
    fn of(summary: PackageSummary, deployments: Vec<String>) -> Self {
        PackageSetView {
            display_name: summary.id.display_name(),
            agent_type: summary.id.agent_type,
            version: summary.id.version,
            deployments,
            entries: summary
                .entries
                .into_iter()
                .map(|entry| PackageEntryView {
                    os: entry.os,
                    arch: entry.arch,
                    size: entry.size,
                    content_hash: entry.content_hash,
                    package_hash: entry.package_hash,
                    signature: entry.signature,
                    signature_state: entry.signature_state.into(),
                    signature_ml_dsa: entry.signature_ml_dsa,
                    signature_ml_dsa_state: entry.signature_ml_dsa_state.into(),
                })
                .collect(),
        }
    }
}

/// The `(Package, Platform)` a route names in its path, or the `400` that says which half of it
/// does not parse. `platform_prefix` leads the platform half's message.
fn artifact_of(
    agent_type: &str,
    version: &str,
    os: &str,
    arch: &str,
    platform_prefix: &str,
) -> Result<(PackageId, Platform), Refusal> {
    let id = PackageId::new(agent_type, version).map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    let platform = Platform::new(os, arch)
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("{platform_prefix}{e}")))?;
    Ok((id, platform))
}

/// A stored Package as the API answers with it, read back from the store rather than assembled
/// from whatever the handler happened to be given — so every response describes the Package as it
/// now is.
fn set_response(state: &OperatorCases, id: &PackageId) -> Response {
    match state.package(id) {
        Some(summary) => {
            let deployments = state
                .deployments_holding()
                .remove(&id.to_string())
                .unwrap_or_default();
            Json(PackageSetView::of(summary, deployments)).into_response()
        }
        None => error(StatusCode::NOT_FOUND, format!("no package set {id}")),
    }
}

/// Maps a store refusal onto the status the REST contract names: immutability and emptiness are
/// conflicts with the Package's current state (`409`), absence is `404`, bad input `400`.
pub(super) fn package_error(e: PackageError) -> Response {
    let status = match e.refusal {
        Some(crate::domain::packages::Refusal::NotFound) => StatusCode::NOT_FOUND,
        Some(crate::domain::packages::Refusal::Conflict) => StatusCode::CONFLICT,
        Some(crate::domain::packages::Refusal::Invalid) => StatusCode::BAD_REQUEST,
        None => StatusCode::INTERNAL_SERVER_ERROR,
    };
    error(status, e.message)
}

/// All stored Packages, in identity order — Agent type, then version — and never the artifact
/// bytes.
#[utoipa::path(
    get,
    path = "/api/v1/packages",
    tag = "packages",
    responses(
        (status = 200, description = "Every stored package Set", body = [PackageSetView]),
        (status = 404, description = "Package delivery is not configured", body = ErrorBody)
    )
)]
pub(super) async fn list_packages(State(state): State<Arc<OperatorCases>>) -> Response {
    match state.packages() {
        Some(summaries) => {
            // One pass over the fleet for the whole list, rather than one per Package.
            let holding = state.deployments_holding();
            Json(
                summaries
                    .into_iter()
                    .map(|summary| {
                        let deployments = holding
                            .get(&summary.id.to_string())
                            .cloned()
                            .unwrap_or_default();
                        PackageSetView::of(summary, deployments)
                    })
                    .collect::<Vec<_>>(),
            )
            .into_response()
        }
        None => error(
            StatusCode::NOT_FOUND,
            "package delivery is not configured on this Server",
        ),
    }
}

/// One stored Package.
#[utoipa::path(
    get,
    path = "/api/v1/packages/{agent_type}/{version}",
    tag = "packages",
    params(
        ("agent_type" = String, Path, description = "The Agent type the Set is built for (PKG-signed-packages-and-delivery)"),
        ("version" = String, Path, description = "The Set's version")
    ),
    responses(
        (status = 200, description = "The stored Set", body = PackageSetView),
        (status = 400, description = "Invalid identity", body = ErrorBody),
        (status = 404, description = "No such Set, or package delivery is not configured", body = ErrorBody)
    )
)]
pub(super) async fn get_package_set(
    State(state): State<Arc<OperatorCases>>,
    Path((agent_type, version)): Path<(String, String)>,
) -> Response {
    match PackageId::load(&agent_type, &version) {
        Ok(id) => set_response(&state, &id),
        Err(e) => error(StatusCode::BAD_REQUEST, e),
    }
}

/// Creates a Package (PKG-signed-packages-and-delivery). **Saving never distributes** (SRV-deployments-and-pinned-rollouts): the Package reaches an
/// Agent only through a rollout act of a Deployment that holds it. The identity in the path is the
/// whole identity and there is nothing else to write, so creating one that exists answers it
/// unchanged: a new version is a new Package, never a mutation of an old one.
#[utoipa::path(
    put,
    path = "/api/v1/packages/{agent_type}/{version}",
    tag = "packages",
    params(
        ("agent_type" = String, Path, description = "The Agent type the Set is built for, compared raw against the `service.name` Agents report"),
        ("version" = String, Path, description = "The Set's version — every entry shares it. A SemVer 2.0.0 version, such as `1.19.0` for upstream's `1.19` (PKG-versions-high-water-mark-floor)")
    ),
    responses(
        (status = 200, description = "The stored Set", body = PackageSetView),
        (status = 400, description = "Invalid identity, or a version that is not SemVer", body = ErrorBody),
        (status = 404, description = "Package delivery is not configured", body = ErrorBody),
        (status = 500, description = "The Set could not be persisted", body = ErrorBody),
        (status = 503, description = "The audit record cannot be written; nothing was changed — retry after Retry-After", content_type = "text/plain", body = String, headers(("Retry-After" = u64, description = "Seconds to wait before asking again")))
    )
)]
pub(super) async fn put_package_set(
    State(state): State<Arc<OperatorCases>>,
    Path((agent_type, version)): Path<(String, String)>,
) -> Response {
    let id = match PackageId::new(&agent_type, &version) {
        Ok(id) => id,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    match state.create_package_set(&id) {
        Ok(()) => set_response(&state, &id),
        Err(e) => package_error(e),
    }
}

/// Deletes a Package — entries, artifacts and metadata — refused with `409` while an Agent's
/// assignment pins it, saying how many (SRV-deployments-and-pinned-rollouts §12). A deleted Package leaves every
/// Deployment that held it; nothing is ever uninstalled (PKG-signed-packages-and-delivery).
#[utoipa::path(
    delete,
    path = "/api/v1/packages/{agent_type}/{version}",
    tag = "packages",
    params(
        ("agent_type" = String, Path, description = "The Agent type"),
        ("version" = String, Path, description = "The version")
    ),
    responses(
        (status = 204, description = "Deleted"),
        (status = 400, description = "Invalid identity", body = ErrorBody),
        (status = 404, description = "No such Set, or package delivery is not configured", body = ErrorBody),
        (status = 409, description = "An Agent's assignment pins the Package", body = ErrorBody),
        (status = 500, description = "The Set could not be deleted", body = ErrorBody),
        (status = 503, description = "The audit record cannot be written; nothing was changed — retry after Retry-After", content_type = "text/plain", body = String, headers(("Retry-After" = u64, description = "Seconds to wait before asking again")))
    )
)]
pub(super) async fn delete_package_set(
    State(state): State<Arc<OperatorCases>>,
    Path((agent_type, version)): Path<(String, String)>,
) -> Response {
    // A Package stored under a non-SemVer version is deleted like any other (PKG-versions-high-water-mark-floor §3).
    let id = match PackageId::load(&agent_type, &version) {
        Ok(id) => id,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    // Off the async threads: the deletion's sweep may wait up to a minute for the blob store's lock
    // (SRV-state-stores-contract-pair §14).
    let deleted = tokio::task::spawn_blocking({
        let id = id.clone();
        move || state.delete_package_set(&id)
    })
    .await
    .unwrap_or_else(|e| Err(PackageError::from(format!("the deletion ended: {e}"))));
    match deleted {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => error(StatusCode::NOT_FOUND, format!("no package set {id}")),
        Err(e) => package_error(e),
    }
}

/// Stores one platform's artifact as an entry of a Package (PKG-signed-packages-and-delivery). The artifact is
/// the raw request body; the Package and the platform are the path. New bytes remove the entry's
/// signature, which covered the old hash. Nothing is distributed: the Package reaches nobody until
/// a rollout act releases it (SRV-deployments-and-pinned-rollouts). Refused while the Package is assigned to an Agent — an
/// assigned Package's bytes are immutable.
#[utoipa::path(
    put,
    path = "/api/v1/packages/{agent_type}/{version}/entries/{os}/{arch}",
    tag = "packages",
    params(
        ("agent_type" = String, Path, description = "The Agent type"),
        ("version" = String, Path, description = "The version"),
        ("os" = String, Path, description = "The operating system this artifact is built for, as `os.type`: `linux`, `darwin`, `windows`"),
        ("arch" = String, Path, description = "The architecture, as `host.arch`: `amd64`, `arm64`")
    ),
    request_body(content = Vec<u8>, description = "The artifact bytes", content_type = "application/octet-stream"),
    responses(
        (status = 200, description = "The Set, with the stored entry, unsigned", body = PackageSetView),
        (status = 400, description = "Invalid identity, platform, or an empty artifact", body = ErrorBody),
        (status = 404, description = "No such Set, or package delivery is not configured", body = ErrorBody),
        (status = 409, description = "The Set is assigned to an Agent and its entries are immutable", body = ErrorBody),
        (status = 413, description = "The artifact exceeds max_package_size_bytes", body = ErrorBody),
        (status = 500, description = "The entry could not be persisted", body = ErrorBody),
        (status = 507, description = "Storing it would exceed max_total_package_bytes", body = ErrorBody),
        (status = 503, description = "The audit record cannot be written; nothing was changed — retry after Retry-After", content_type = "text/plain", body = String, headers(("Retry-After" = u64, description = "Seconds to wait before asking again")))
    )
)]
pub(super) async fn put_package_entry(
    State(state): State<Arc<OperatorCases>>,
    Path((agent_type, version, os, arch)): Path<(String, String, String, String)>,
    body: Body,
) -> Response {
    let id = match PackageId::new(&agent_type, &version) {
        Ok(id) => id,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    let platform = match Platform::new(&os, &arch) {
        Ok(platform) => platform,
        Err(e) => return error(StatusCode::BAD_REQUEST, format!("invalid platform: {e}")),
    };
    if let Err(e) = state.check_package_upload(&id) {
        return package_error(e);
    }
    let mut reservation = match state.admit_upload() {
        Ok(reservation) => reservation,
        Err(full) => return error(StatusCode::INSUFFICIENT_STORAGE, full.to_string()),
    };
    // The artifact is streamed into the blob store as it arrives and bounded on the way: taking it
    // as `Bytes` would mean holding a whole program in memory — twice — before writing it out.
    // The store reads on a thread of its own; this side hands it each chunk, and the end only once
    // every limit has passed, so a refused or cancelled upload stores nothing.
    let (chunks, receiver) = tokio::sync::mpsc::channel(8);
    let store = tokio::task::spawn_blocking({
        let state = state.clone();
        let (id, platform) = (id.clone(), platform.clone());
        move || state.put_package_entry(&id, &platform, &mut ChunkReader::new(receiver))
    });
    let streamed = stream_upload(body, &chunks, state.max_package_size(), &mut reservation).await;
    let streamed = streamed.and_then(|written| {
        reservation
            .admit_artifact()
            .map(|()| written)
            .map_err(UploadError::StoreFull)
    });
    let written = match streamed {
        Ok(written) => {
            // The end of the artifact: the store may commit it now. A store that has already
            // given up answers below.
            let _ = chunks.send(Chunk::End).await;
            written
        }
        Err(e) => {
            // Without the end, the store's stream fails and nothing is stored.
            drop(chunks);
            let _ = store.await;
            return match e {
                UploadError::TooLarge(limit) => error(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    format!("the artifact exceeds the {limit}-byte package size limit"),
                ),
                UploadError::StoreFull(full) => {
                    error(StatusCode::INSUFFICIENT_STORAGE, full.to_string())
                }
                UploadError::Io(e) => error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("the upload could not be stored: {e}"),
                ),
            };
        }
    };
    drop(chunks);
    let committed = store.await.unwrap_or_else(|e| {
        Err(PackageError::from(format!(
            "the upload could not be stored: {e}"
        )))
    });
    // Stored now, or gone: either way the store counts it from here, and the upload no longer.
    drop(reservation);
    match committed {
        Ok(()) => {
            info!(set = %id, bytes = written, "package entry stored from the API");
            set_response(&state, &id)
        }
        Err(e) => package_error(e),
    }
}

/// Deletes one entry of a Package. Refused while the Package is assigned to an Agent — its bytes
/// are immutable (SRV-deployments-and-pinned-rollouts). The last entry taken away leaves an empty Package: a Package being
/// reassembled is a normal state, and deleting the Package is its own act.
#[utoipa::path(
    delete,
    path = "/api/v1/packages/{agent_type}/{version}/entries/{os}/{arch}",
    tag = "packages",
    params(
        ("agent_type" = String, Path, description = "The Agent type"),
        ("version" = String, Path, description = "The version"),
        ("os" = String, Path, description = "The entry's operating system"),
        ("arch" = String, Path, description = "The entry's architecture")
    ),
    responses(
        (status = 204, description = "Deleted"),
        (status = 400, description = "Invalid identity or platform", body = ErrorBody),
        (status = 404, description = "No such Set or entry, or package delivery is not configured", body = ErrorBody),
        (status = 409, description = "The Set is assigned to an Agent and its entries are immutable", body = ErrorBody),
        (status = 500, description = "The entry could not be deleted", body = ErrorBody),
        (status = 503, description = "The audit record cannot be written; nothing was changed — retry after Retry-After", content_type = "text/plain", body = String, headers(("Retry-After" = u64, description = "Seconds to wait before asking again")))
    )
)]
pub(super) async fn delete_package_entry(
    State(state): State<Arc<OperatorCases>>,
    Path((agent_type, version, os, arch)): Path<(String, String, String, String)>,
) -> Response {
    let (id, platform) = match artifact_of(&agent_type, &version, &os, &arch, "invalid platform: ")
    {
        Ok(pair) => pair,
        Err((status, why)) => return error(status, why),
    };
    // Off the async threads: the deletion's sweep may wait up to a minute for the blob store's lock
    // (SRV-state-stores-contract-pair §14).
    let deleted = tokio::task::spawn_blocking({
        let (id, platform) = (id.clone(), platform.clone());
        move || state.delete_package_entry(&id, &platform)
    })
    .await
    .unwrap_or_else(|e| Err(PackageError::from(format!("the deletion ended: {e}"))));
    match deleted {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => error(
            StatusCode::NOT_FOUND,
            format!("no entry {}-{} in set {id}", platform.os, platform.arch),
        ),
        Err(e) => package_error(e),
    }
}

/// Writes the operator's Ed25519 signature onto one entry of a Package (PKG-signed-packages-and-delivery), as
/// `opamp-fleetctl package sign` prints it. One signature serves every Deployment that holds the
/// Package; an entry without one is offered to nobody.
///
/// `signature_ml_dsa`, the operator's ML-DSA-65 signature over the same statement, may stand
/// beside it (PKG-signatures-hybrid-ml-dsa §10). The pair is written as given: a write without
/// it removes a stored one. An Agent that reports `opamp_fleet.package.signature =
/// ed25519+ml-dsa-65` is offered both signatures, and an entry without the ML-DSA-65 one is no
/// candidate for it; every other Agent is offered the Ed25519 signature alone.
///
/// With `[packages] verification_key` set the Server checks it and answers the entry's
/// `signature_state`; with `[packages] verification_key_ml_dsa` set it checks the ML-DSA-65 one
/// and answers its `signature_ml_dsa_state` (PKG-signatures-hybrid-ml-dsa §6). An `invalid`
/// signature is stored all the same: the Server only reports, and
/// the Agent's own verification decides. Refused while the Package is assigned to an Agent, like
/// any other write to its entries (SRV-deployments-and-pinned-rollouts).
#[utoipa::path(
    put,
    path = "/api/v1/packages/{agent_type}/{version}/entries/{os}/{arch}/signature",
    tag = "packages",
    params(
        ("agent_type" = String, Path, description = "The Agent type"),
        ("version" = String, Path, description = "The version"),
        ("os" = String, Path, description = "The entry's operating system"),
        ("arch" = String, Path, description = "The entry's architecture")
    ),
    request_body = SignatureSpec,
    responses(
        (status = 200, description = "The Set, with the signed entry, its signature_state and its signature_ml_dsa_state", body = PackageSetView),
        (status = 400, description = "Invalid identity or platform, a signature that is empty, not hex, or not 64 bytes, or an ML-DSA-65 signature that is not hex or not 3309 bytes", body = ErrorBody),
        (status = 404, description = "No such Set or entry, or package delivery is not configured", body = ErrorBody),
        (status = 409, description = "The Set is assigned to an Agent and its entries are immutable", body = ErrorBody),
        (status = 500, description = "The signature could not be persisted", body = ErrorBody),
        (status = 503, description = "The audit record cannot be written; nothing was changed — retry after Retry-After", content_type = "text/plain", body = String, headers(("Retry-After" = u64, description = "Seconds to wait before asking again")))
    )
)]
pub(super) async fn put_entry_signature(
    State(state): State<Arc<OperatorCases>>,
    Path((agent_type, version, os, arch)): Path<(String, String, String, String)>,
    Json(spec): Json<SignatureSpec>,
) -> Response {
    let (id, platform) = match artifact_of(&agent_type, &version, &os, &arch, "invalid platform: ")
    {
        Ok(pair) => pair,
        Err((status, why)) => return error(status, why),
    };
    let signature = match hex::decode(spec.signature.trim()) {
        Ok(bytes) => bytes,
        Err(e) => {
            return error(
                StatusCode::BAD_REQUEST,
                format!(
                    "the signature must be hex, as `opamp-fleetctl package sign` prints it: {e}"
                ),
            );
        }
    };
    let signature_ml_dsa = match spec
        .signature_ml_dsa
        .as_deref()
        .map(|text| hex::decode(text.trim()))
    {
        None => None,
        Some(Ok(bytes)) => Some(bytes),
        Some(Err(e)) => {
            return error(
                StatusCode::BAD_REQUEST,
                format!(
                    "the ML-DSA-65 signature (signature_ml_dsa) must be hex, as `opamp-fleetctl \
                     package sign --ml-dsa-key` prints it: {e}"
                ),
            );
        }
    };
    match state.put_package_entry_signatures(&id, &platform, signature, signature_ml_dsa) {
        Ok(_) => set_response(&state, &id),
        Err(e) => package_error(e),
    }
}

/// Takes one entry's signature away (PKG-signed-packages-and-delivery): the entry is offered to nobody until it is signed
/// again. Refused while the Package is assigned to an Agent (SRV-deployments-and-pinned-rollouts).
#[utoipa::path(
    delete,
    path = "/api/v1/packages/{agent_type}/{version}/entries/{os}/{arch}/signature",
    tag = "packages",
    params(
        ("agent_type" = String, Path, description = "The Agent type"),
        ("version" = String, Path, description = "The version"),
        ("os" = String, Path, description = "The entry's operating system"),
        ("arch" = String, Path, description = "The entry's architecture")
    ),
    responses(
        (status = 200, description = "The Set, with the entry unsigned", body = PackageSetView),
        (status = 400, description = "Invalid identity or platform", body = ErrorBody),
        (status = 404, description = "No such Set, entry or signature, or package delivery is not configured", body = ErrorBody),
        (status = 409, description = "The Set is assigned to an Agent and its entries are immutable", body = ErrorBody),
        (status = 500, description = "The change could not be persisted", body = ErrorBody),
        (status = 503, description = "The audit record cannot be written; nothing was changed — retry after Retry-After", content_type = "text/plain", body = String, headers(("Retry-After" = u64, description = "Seconds to wait before asking again")))
    )
)]
pub(super) async fn delete_entry_signature(
    State(state): State<Arc<OperatorCases>>,
    Path((agent_type, version, os, arch)): Path<(String, String, String, String)>,
) -> Response {
    let (id, platform) = match artifact_of(&agent_type, &version, &os, &arch, "invalid platform: ")
    {
        Ok(pair) => pair,
        Err((status, why)) => return error(status, why),
    };
    match state.remove_package_entry_signature(&id, &platform) {
        Ok(true) => set_response(&state, &id),
        Ok(false) => error(
            StatusCode::NOT_FOUND,
            format!(
                "entry {}-{} of set {id} carries no signature",
                platform.os, platform.arch
            ),
        ),
        Err(e) => package_error(e),
    }
}

/// One floor as the operator sets it (PKG-versions-high-water-mark-floor §15).
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct FloorSpec {
    /// The lowest version still taken, a SemVer 2.0.0 version.
    pub(super) version: String,
    /// The operator's signature over the floor's statement — the Agent type and the version —
    /// hex-encoded, as `opamp-fleetctl package floor` prints it.
    pub(super) signature: String,
    /// The operator's ML-DSA-65 signature over the same statement, hex-encoded, as
    /// `opamp-fleetctl package floor --ml-dsa-key` prints it on its second line
    /// (PKG-signatures-hybrid-ml-dsa §12). Optional. The pair is written as given, so a write
    /// without it leaves the floor without one. Only a floor with it is served on
    /// `GET /v1/package-floors/ml-dsa-65`, which a Client holding both keys fetches.
    #[serde(default)]
    pub(super) signature_ml_dsa: Option<String>,
}

/// One floor as the Server stores it: below `version`, no Client takes a package of `agent_type`
/// (PKG-versions-high-water-mark-floor).
#[derive(Serialize, ToSchema)]
struct FloorView {
    /// The Agent type the floor holds for.
    agent_type: String,
    /// The lowest version still taken.
    version: String,
    /// The operator's Ed25519 signature over the floor, hex.
    signature: String,
    /// What the Server found when it checked that signature against `[packages]
    /// verification_key`. Feedback only: an `invalid` floor is stored and served, and each
    /// Client's own check decides. Never `missing`: a floor carries its signature.
    signature_state: SignatureStateView,
    /// The operator's ML-DSA-65 signature over the floor, hex (PKG-signatures-hybrid-ml-dsa §12);
    /// absent while the floor carries none. A Client holding both keys keeps the floor only with
    /// it.
    #[serde(skip_serializing_if = "Option::is_none")]
    signature_ml_dsa: Option<String>,
    /// What the Server found when it checked that ML-DSA-65 signature against `[packages]
    /// verification_key_ml_dsa` (PKG-signatures-hybrid-ml-dsa §6): `missing` while the floor
    /// carries none, `unchecked` while the Server holds no such key. Feedback only, as
    /// `signature_state` is. One over another version is `invalid`.
    signature_ml_dsa_state: SignatureStateView,
}

impl FloorView {
    fn of(
        agent_type: String,
        floor: crate::domain::floors::Floor,
        state: SignatureState,
        ml_dsa_state: SignatureState,
    ) -> Self {
        FloorView {
            agent_type,
            signature: hex::encode(floor.ed25519()),
            signature_ml_dsa: floor.ml_dsa().map(hex::encode),
            version: floor.version,
            signature_state: state.into(),
            signature_ml_dsa_state: ml_dsa_state.into(),
        }
    }
}

fn floors_off() -> Response {
    error(StatusCode::NOT_FOUND, "package floors are not configured")
}

/// Every floor the Server stores and serves to the fleet, by Agent type (PKG-versions-high-water-mark-floor).
#[utoipa::path(
    get,
    path = "/api/v1/package-floors",
    tag = "packages",
    responses(
        (status = 200, description = "Every floor, by Agent type, with its signature_state and its signature_ml_dsa_state", body = Vec<FloorView>),
        (status = 404, description = "Package floors are not configured", body = ErrorBody)
    )
)]
pub(super) async fn list_package_floors(State(state): State<Arc<OperatorCases>>) -> Response {
    let Some(floors) = state.floors() else {
        return floors_off();
    };
    let list: Vec<FloorView> = floors
        .into_iter()
        .map(|(agent_type, floor, state, ml_dsa_state)| {
            FloorView::of(agent_type, floor, state, ml_dsa_state)
        })
        .collect();
    Json(list).into_response()
}

/// Stores the operator's signed floor of one Agent type (PKG-versions-high-water-mark-floor §15): below its version no
/// Client takes a package of the type, its own update included, once it has fetched the floor.
/// A floor is raised, or removed and set anew; a version below the one stored is `409`.
///
/// `signature_ml_dsa`, the operator's ML-DSA-65 signature over the same statement, may stand
/// beside the signature (PKG-signatures-hybrid-ml-dsa §12). The pair is written as given: a write
/// without it leaves the floor without one. `GET /v1/package-floors/ml-dsa-65` serves only the
/// floors that carry it, to the Clients that hold both keys; `GET /v1/package-floors` serves every
/// floor with its Ed25519 signature alone, as before.
///
/// With `[packages] verification_key` set the Server checks the signature and answers the floor's
/// `signature_state`; with `[packages] verification_key_ml_dsa` set it checks the ML-DSA-65 one
/// and answers its `signature_ml_dsa_state` (PKG-signatures-hybrid-ml-dsa §6). An `invalid`
/// floor is stored all the same: the Server only reports, and each Client's own verification
/// decides.
#[utoipa::path(
    put,
    path = "/api/v1/package-floors/{agent_type}",
    tag = "packages",
    params(("agent_type" = String, Path, description = "The Agent type")),
    request_body = FloorSpec,
    responses(
        (status = 200, description = "The stored floor, with its signature_state and its signature_ml_dsa_state", body = FloorView),
        (status = 400, description = "An Agent type that is no token, a version that is not SemVer, a signature that is not hex or not 64 bytes, or an ML-DSA-65 signature that is not hex or not 3309 bytes", body = ErrorBody),
        (status = 404, description = "Package floors are not configured", body = ErrorBody),
        (status = 409, description = "The version orders below the floor stored for the type", body = ErrorBody),
        (status = 500, description = "The floor could not be persisted", body = ErrorBody),
        (status = 503, description = "The audit record cannot be written; nothing was changed — retry after Retry-After", content_type = "text/plain", body = String, headers(("Retry-After" = u64, description = "Seconds to wait before asking again")))
    )
)]
pub(super) async fn put_package_floor(
    State(state): State<Arc<OperatorCases>>,
    Path(agent_type): Path<String>,
    Json(spec): Json<FloorSpec>,
) -> Response {
    use crate::domain::floors::FloorError;
    if !state.has_floors() {
        return floors_off();
    }
    let signature = match hex::decode(spec.signature.trim()) {
        Ok(bytes) => bytes,
        Err(e) => {
            return error(
                StatusCode::BAD_REQUEST,
                format!(
                    "the signature must be hex, as `opamp-fleetctl package floor` prints it: {e}"
                ),
            );
        }
    };
    let signature_ml_dsa = match spec
        .signature_ml_dsa
        .as_deref()
        .map(|text| hex::decode(text.trim()))
    {
        None => None,
        Some(Ok(bytes)) => Some(bytes),
        Some(Err(e)) => {
            return error(
                StatusCode::BAD_REQUEST,
                format!(
                    "the ML-DSA-65 signature (signature_ml_dsa) must be hex, as `opamp-fleetctl \
                     package floor --ml-dsa-key` prints it: {e}"
                ),
            );
        }
    };
    // A floor is set only with its entry's place held, so a restore finds every floor raised;
    // only one known to have failed gives the place back unwritten.
    let Ok(place) = state.hold_place() else {
        return crate::listeners::answers::busy();
    };
    let floor_entry = |outcome: &str| {
        crate::domain::audit::Entry::new("package_floor.set", outcome)
            .with("agent_type", agent_type.clone())
            .with("version", spec.version.clone())
    };
    let Some(outcome) = state.put_floor(
        &agent_type,
        &spec.version,
        signature.clone(),
        signature_ml_dsa.clone(),
    ) else {
        return floors_off();
    };
    match outcome {
        Ok(signature_state) => {
            let paired = signature_ml_dsa.is_some();
            let floor =
                crate::domain::floors::Floor::of(spec.version.clone(), signature, signature_ml_dsa);
            let ml_dsa_state = state
                .floor_ml_dsa_state(&agent_type, &floor)
                .unwrap_or(SignatureState::Unchecked);
            info!(
                agent_type = %agent_type, version = %spec.version,
                state = signature_state.as_str(),
                ml_dsa_state = paired.then_some(ml_dsa_state.as_str()),
                "package floor set"
            );
            let mut entry = floor_entry("set").with("signature_state", signature_state.as_str());
            // The ML-DSA-65 state stands beside it when that signature was written
            // (PKG-signatures-hybrid-ml-dsa §6); an invalid one is stored with a warning.
            if paired {
                entry = entry.with("signature_ml_dsa_state", ml_dsa_state.as_str());
                if ml_dsa_state == SignatureState::Invalid {
                    tracing::warn!(
                        agent_type = %agent_type, version = %floor.version,
                        "the floor's ML-DSA-65 signature does not verify against [packages] \
                         verification_key_ml_dsa — stored and served; each Client's own check decides"
                    );
                }
            }
            fill_place(place, entry);
            Json(FloorView::of(
                agent_type,
                floor,
                signature_state,
                ml_dsa_state,
            ))
            .into_response()
        }
        Err(FloorError::Invalid(e)) => error(StatusCode::BAD_REQUEST, e),
        Err(FloorError::Lower(stored)) => error(
            StatusCode::CONFLICT,
            format!(
                "the floor of {agent_type:?} is {stored}, and {} orders below it — a floor is \
                 raised, or removed and set anew",
                spec.version
            ),
        ),
        Err(FloorError::Store(e)) => {
            // The store may hold it all the same, so the record names it, toward setting it
            // again at a restore.
            fill_place(place, floor_entry("unknown"));
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("the floor could not be persisted: {e}"),
            )
        }
    }
}

/// Removes the floor of one Agent type: the Server stops serving it (PKG-versions-high-water-mark-floor §20). A Client
/// that has kept it keeps it; only its host lowers what it holds.
#[utoipa::path(
    delete,
    path = "/api/v1/package-floors/{agent_type}",
    tag = "packages",
    params(("agent_type" = String, Path, description = "The Agent type")),
    responses(
        (status = 204, description = "Removed"),
        (status = 403, description = "Refused as a cross-site request (Sec-Fetch-Site)", body = ErrorBody),
        (status = 404, description = "No floor for the type, or package floors are not configured", body = ErrorBody),
        (status = 500, description = "The removal could not be persisted; the floor is kept", body = ErrorBody),
        (status = 503, description = "The audit record cannot be written; nothing was changed — retry after Retry-After", content_type = "text/plain", body = String, headers(("Retry-After" = u64, description = "Seconds to wait before asking again")))
    )
)]
pub(super) async fn delete_package_floor(
    State(state): State<Arc<OperatorCases>>,
    _csrf: SameOrigin,
    Path(agent_type): Path<String>,
) -> Response {
    let Some(outcome) = state.remove_floor(&agent_type) else {
        return floors_off();
    };
    match outcome {
        Ok(true) => {
            info!(agent_type = %agent_type, "package floor removed");
            state.note(
                crate::domain::audit::Entry::new("package_floor.removed", "removed")
                    .with("agent_type", agent_type.clone()),
            );
            StatusCode::NO_CONTENT.into_response()
        }
        Ok(false) => error(
            StatusCode::NOT_FOUND,
            format!("no floor for {agent_type:?}"),
        ),
        Err(e) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("the floor could not be removed: {e}"),
        ),
    }
}

/// Why a streamed upload did not become an artifact.
enum UploadError {
    /// The body grew past the configured package limit; the number is that limit.
    TooLarge(usize),
    /// The body, with the uploads in progress beside it, would take the store past its ceiling.
    StoreFull(crate::fleet::StoreFull),
    Io(std::io::Error),
}

/// What the request side hands the store's reader: the next chunk of the artifact, or its end.
enum Chunk {
    Data(axum::body::Bytes),
    End,
}

/// The upload as the blob store reads it (SRV-state-stores-contract-pair §13): the request's chunks, handed over a
/// channel to the thread the store reads on. A channel that closes before [`Chunk::End`] is a
/// failed stream — a refused, cut-off or cancelled upload — so the store keeps nothing of it.
struct ChunkReader {
    receiver: tokio::sync::mpsc::Receiver<Chunk>,
    current: axum::body::Bytes,
    ended: bool,
}

impl ChunkReader {
    fn new(receiver: tokio::sync::mpsc::Receiver<Chunk>) -> Self {
        ChunkReader {
            receiver,
            current: axum::body::Bytes::new(),
            ended: false,
        }
    }
}

impl std::io::Read for ChunkReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        while self.current.is_empty() {
            if self.ended {
                return Ok(0);
            }
            match self.receiver.blocking_recv() {
                Some(Chunk::Data(bytes)) => self.current = bytes,
                Some(Chunk::End) => self.ended = true,
                None => {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::UnexpectedEof,
                        "the upload ended before its last byte",
                    ))
                }
            }
        }
        let n = buf.len().min(self.current.len());
        buf[..n].copy_from_slice(&self.current.split_to(n));
        Ok(n)
    }
}

/// Streams a request body to the store's reader, refusing it the moment it grows past `limit` or
/// takes the store past its ceiling. Returns how many bytes were handed over.
async fn stream_upload(
    body: Body,
    chunks: &tokio::sync::mpsc::Sender<Chunk>,
    limit: usize,
    reservation: &mut crate::fleet::UploadReservation<'_>,
) -> Result<u64, UploadError> {
    use futures_util::StreamExt;

    let mut stream = body.into_data_stream();
    let mut written = 0u64;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| UploadError::Io(std::io::Error::other(e)))?;
        written += chunk.len() as u64;
        if written > limit as u64 {
            return Err(UploadError::TooLarge(limit));
        }
        reservation
            .grow(chunk.len() as u64)
            .map_err(UploadError::StoreFull)?;
        if chunks.send(Chunk::Data(chunk)).await.is_err() {
            // The store stopped reading: it failed, and says why when it is awaited.
            break;
        }
    }
    Ok(written)
}

// -------------------------------------------------------------------------------------------
// Deployments (PKG-signed-packages-and-delivery, SRV-deployments-and-pinned-rollouts): the aim and the act — what a Package and a Configuration do
// not have.
// -------------------------------------------------------------------------------------------
