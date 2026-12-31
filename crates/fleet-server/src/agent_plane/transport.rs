//! The OpAMP endpoint — both transports on one path (SEC-tls13-transports-bounded) — and
//! the rest of the Agent plane: the package download, the Gateways' revocation list and the
//! package floors.
//!
//! `/v1/opamp` serves the whole protocol: a request carrying the protobuf `Content-Type` is the
//! plain-HTTP transport, a WebSocket upgrade is the other — exactly the detection the Baseline
//! describes. The communication is `hivevm_opamp_connect::server`'s, shared with the Gateway and
//! the Supervisor Endpoint (DEV-shared-communication-libraries); what is the Server's is the
//! [`Fleet`] handler, which hands every decoded report to [`AgentCases`], so transport is carriage,
//! never semantics. Every route of the plane reaches state through [`AgentCases`] alone
//! (SRV-groups-ranked-stores-behind-ports §4).

use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Path, Query, Request, State};
use axum::http::{header, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router};
use hivevm_opamp::proto::{AgentToServer, ServerToAgent};
use hivevm_opamp_connect::server::{
    Closing, Handler, Outbound, Rejection, Reply, RequestInfo, Settings, Unreadable,
};
use hivevm_transport::server::listen::PeerCertificate;
use serde::Deserialize;

use crate::agent_plane::agent_cases::{
    AgentCases, ArtifactBytes, ArtifactRefused, Connection, DownloadRefused, Proofs, Push, Refused,
    Session, TokenRefused, Unanswered, FORGOTTEN,
};
use crate::domain::packages::{PackageId, Platform};
use crate::listeners::answers::{busy, peer_ip, throttled};
use crate::listeners::tls::Peer;

/// The endpoint path the Baseline names as the default, and the protobuf media type it requires —
/// both from the shared crate, because the Gateway serves the same endpoint
/// (DEV-shared-communication-libraries).
pub use hivevm_opamp::endpoint::{OPAMP_PATH, PROTOBUF_CONTENT_TYPE};

/// What a message is refused with while the instance holds no lease it can prove.
const NO_LEASE: &str = "this instance holds no lease it can prove; connect again";

/// `401` without a challenge: the Agent plane admits by certificate, which no header can supply
/// (SEC-admission-bootstrap-ca-optional §1), and the enrolment listener asks for a token it reads
/// from the request (SEC-enrolment-bootstrap-or-token).
fn unauthorized(text: &'static str) -> Response {
    (StatusCode::UNAUTHORIZED, text).into_response()
}

/// Where a Gateway fetches the revoked certificates it refuses
/// (SEC-admission-bootstrap-ca-optional §34).
pub const GATEWAY_REVOCATIONS_PATH: &str = fleet_core::revocation_list::PATH;

/// Where every member fetches the floor of each Agent type
/// (PKG-versions-high-water-mark-floor §15).
pub const PACKAGE_FLOORS_PATH: &str = fleet_protocol::floors::PATH;

/// Where a member that holds both package keys fetches the floors that carry both signatures
/// (SEC-post-quantum-hybrid §27).
pub const PACKAGE_FLOOR_PAIRS_PATH: &str = fleet_protocol::floors::PATH_ML_DSA;

/// The Agent plane's OpAMP endpoint and its two member routes, guarded by admission when
/// `cases` requires it.
pub fn router(cases: Arc<AgentCases>) -> Router {
    // The limits the Baseline requires of the Server, on both transports and in both directions.
    let settings = Settings::new(cases.max_message_size());
    let gateways = Router::new()
        .route(
            GATEWAY_REVOCATIONS_PATH,
            axum::routing::get(gateway_revocations),
        )
        .route(PACKAGE_FLOORS_PATH, axum::routing::get(package_floors))
        .route(
            PACKAGE_FLOOR_PAIRS_PATH,
            axum::routing::get(package_floor_pairs),
        )
        .with_state(cases.clone());
    let fleet = Fleet(cases.clone());
    let mut router =
        hivevm_opamp_connect::server::router(Arc::new(fleet), settings).merge(gateways);
    if cases.requires_admission() {
        // The outermost layer: every plain-HTTP POST and the upgrade GET — checked before the
        // WebSocket upgrade completes — answers 401 without a certificate that admits.
        router = router.layer(middleware::from_fn_with_state(cases, admit));
    }
    router
}

/// The enrolment listener's router (SEC-enrolment-bootstrap-or-token §9 and §12): `/v1/opamp` on
/// both transports, behind the admission by token, and nothing else — every other path answers
/// `404`. The listener asks for no client certificate, and nothing here reads one.
pub fn enrolment_router(cases: Arc<AgentCases>) -> Router {
    let settings = Settings::new(cases.max_message_size());
    hivevm_opamp_connect::server::router(Arc::new(Fleet(cases.clone())), settings)
        // On the routes alone: a path the listener does not serve is `404` before any token is
        // read (SEC-enrolment-bootstrap-or-token §9).
        .route_layer(middleware::from_fn_with_state(cases, admit_token))
}

/// Admits every plain-HTTP POST and the upgrade GET of the enrolment listener by the token in its
/// `Authorization` value, read before the body (SEC-enrolment-bootstrap-or-token §12). Every
/// refusal but the closed window is the same `401`, without a challenge, and says nothing of which
/// check failed.
async fn admit_token(
    State(cases): State<Arc<AgentCases>>,
    mut request: Request,
    next: Next,
) -> Response {
    let peer = peer_ip(&request);
    let websocket = request
        .headers()
        .get(header::UPGRADE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.eq_ignore_ascii_case("websocket"));
    // One value, or none: two `Authorization` headers admit nothing.
    let mut values = request.headers().get_all(header::AUTHORIZATION).iter();
    let authorization = match (values.next(), values.next()) {
        (Some(value), None) => Some(value.as_bytes()),
        _ => None,
    };
    match cases.admit_token(peer, websocket, authorization) {
        Err(TokenRefused::Throttled(wait)) => throttled(wait),
        Err(TokenRefused::NoToken) => unauthorized(crate::agent_plane::agent_cases::NO_TOKEN),
        Err(TokenRefused::NoEnrolmentWindow) => (
            StatusCode::SERVICE_UNAVAILABLE,
            "no enrolment window is open",
        )
            .into_response(),
        Err(TokenRefused::HeldBack) => (
            StatusCode::SERVICE_UNAVAILABLE,
            crate::agent_plane::agent_cases::TOKENS_HELD_BACK,
        )
            .into_response(),
        Err(TokenRefused::Busy) => busy(),
        Ok(admitted) => {
            request.extensions_mut().insert(admitted);
            next.run(request).await
        }
    }
}

/// The package download route (SEC-admission-bootstrap-ca-optional §18), which the root wraps in
/// [`guard_download`]. It lives on the Agent plane rather than with the rest of `/api/v1` because
/// the split between the two planes is by *audience*, not by path.
pub fn download_router(cases: Arc<AgentCases>) -> Router {
    Router::new()
        .route(
            "/api/v1/packages/{agent_type}/{version}/file",
            axum::routing::get(download_package),
        )
        .with_state(cases)
}

/// Wraps the download route in its guard.
pub fn guard_download(router: Router, cases: Arc<AgentCases>) -> Router {
    if !cases.guards_downloads() {
        return router;
    }
    router.layer(middleware::from_fn_with_state(cases, admit_download))
}

async fn admit_download(
    State(cases): State<Arc<AgentCases>>,
    mut request: Request,
    next: Next,
) -> Response {
    let peer = peer_ip(&request);
    let path = request.uri().path().to_string();
    let certificate = request
        .extensions()
        .get::<PeerCertificate>()
        .and_then(|peer| peer.0.clone());
    match cases.admit_download(peer, &path, certificate.as_ref().map(|cert| cert.as_ref())) {
        Err(DownloadRefused::Throttled(wait)) => throttled(wait),
        Err(DownloadRefused::NotOfTheFleet) => {
            unauthorized("the package download requires a certificate of the fleet")
        }
        Err(DownloadRefused::OverRate) => over_rate(),
        Err(DownloadRefused::Busy) => busy(),
        Ok(proofs) => {
            if let Some(proofs) = proofs {
                request.extensions_mut().insert(proofs);
            }
            next.run(request).await
        }
    }
}

/// The Platform the download route names (PKG-signed-packages-and-delivery): the artifact endpoint
/// serves bytes, and a request naming bytes names the Platform they are for.
#[derive(Deserialize)]
struct PlatformQuery {
    /// The operating system, as `os.type`: `linux`, `darwin`, `windows`. Other spellings — `macos`
    /// off a release file name — are accepted and answered canonically.
    os: String,
    /// The architecture, as `host.arch`: `amd64`, `arm64`. Other spellings — `x86_64`, `aarch64` —
    /// are accepted and answered canonically.
    arch: String,
}

/// The JSON error body the download answers with, as the REST API's.
fn error(status: StatusCode, message: impl Into<String>) -> Response {
    (status, Json(serde_json::json!({ "error": message.into() }))).into_response()
}

/// Serves an entry's artifact bytes — the `download_url` the Agent is offered points here.
///
/// `200` with the bytes, `400` for a missing or invalid platform or identity, `404` for a Package
/// without an uploaded artifact for that platform. A `Range: bytes=<n>-` is answered `206` with
/// the rest, and one that starts at or past the end `416`; any other range form gets the whole
/// artifact (PKG-resume-bound-counts-waits §5).
async fn download_package(
    State(cases): State<Arc<AgentCases>>,
    Path((agent_type, version)): Path<(String, String)>,
    Query(query): Query<PlatformQuery>,
    request: Request,
) -> Response {
    // A read: a pinned Package an older Server stored under a non-SemVer version is still offered
    // (PKG-versions-high-water-mark-floor §3), so its bytes are still served.
    let id = match PackageId::load(&agent_type, &version) {
        Ok(id) => id,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    let platform = match Platform::new(&query.os, &query.arch) {
        Ok(platform) => platform,
        Err(e) => return error(StatusCode::BAD_REQUEST, format!("invalid platform: {e}")),
    };
    let proofs = request.extensions().get::<Proofs>();
    let range: Vec<&[u8]> = request
        .headers()
        .get_all(header::RANGE)
        .iter()
        .map(axum::http::HeaderValue::as_bytes)
        .collect();
    match cases.artifact(proofs, peer_ip(&request), &id, &platform, &range) {
        // One answer for every artifact this requester may not fetch, whether or not the store
        // holds it, so the store cannot be listed by probing
        // (PKG-signed-packages-and-delivery §37).
        Err(ArtifactRefused::NotFound) => error(
            StatusCode::NOT_FOUND,
            format!(
                "no set {id} with an artifact for {}-{}",
                platform.os, platform.arch
            ),
        ),
        Err(ArtifactRefused::Unreadable) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("the artifact of {id} cannot be read"),
        ),
        Err(ArtifactRefused::PastTheEnd(size)) => (
            StatusCode::RANGE_NOT_SATISFIABLE,
            [(
                header::CONTENT_RANGE,
                fleet_core::package::content_range(None, size),
            )],
        )
            .into_response(),
        // Streamed from the blob store, never buffered: a fleet updating at once means many
        // concurrent downloads of the same artifact, and each one holding a copy of a program in
        // memory is how a rollout takes the Server down with it.
        Ok(ArtifactBytes { size, start, bytes }) => {
            let mut response =
                Response::builder().header(header::CONTENT_TYPE, "application/octet-stream");
            if let Some(start) = start {
                response = response.status(StatusCode::PARTIAL_CONTENT).header(
                    header::CONTENT_RANGE,
                    fleet_core::package::content_range(Some(start), size),
                );
            }
            response
                // So the Agent can size the download, and a truncated transfer is detectable as
                // one.
                .header(header::CONTENT_LENGTH, size - start.unwrap_or(0))
                .body(Body::from_stream(read_chunks(bytes)))
                .unwrap_or_else(|e| {
                    error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        format!("cannot serve the artifact of {id}: {e}"),
                    )
                })
        }
    }
}

/// How much of an artifact one read takes from the store.
const CHUNK: usize = 64 * 1024;

/// A stream of an artifact's chunks, so a response body never materialises whole and a slow disk
/// never holds up the runtime. Each chunk is read when the response asks for it, on a thread of
/// the blocking pool held for that one read alone. A download whose peer takes nothing holds no
/// thread, and at most the one chunk read last. The store's reader stays open until the response
/// ends (SEC-tls13-transports-bounded §29).
fn read_chunks(
    bytes: Box<dyn std::io::Read + Send>,
) -> impl futures_util::Stream<Item = std::io::Result<Vec<u8>>> {
    futures_util::stream::unfold(Some(bytes), |bytes| async move {
        let mut bytes = bytes?;
        let read = tokio::task::spawn_blocking(move || {
            let mut buffer = vec![0u8; CHUNK];
            loop {
                match bytes.read(&mut buffer) {
                    Ok(0) => return (bytes, Ok(None)),
                    Ok(read) => {
                        buffer.truncate(read);
                        return (bytes, Ok(Some(buffer)));
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(e) => return (bytes, Err(e)),
                }
            }
        })
        .await;
        match read {
            Ok((bytes, Ok(Some(chunk)))) => Some((Ok(chunk), Some(bytes))),
            Ok((_, Ok(None))) => None,
            // A failed read ends the body after its error.
            Ok((_, Err(e))) => Some((Err(e), None)),
            Err(e) => Some((Err(std::io::Error::other(e)), None)),
        }
    })
}

/// The revoked certificates of the client CA, chains resolved, for a host marked as a Gateway
/// (SEC-admission-bootstrap-ca-optional §34). Admitted as `/v1/opamp` is, by the layer around both;
/// what is checked here is that the member is a Gateway.
async fn gateway_revocations(State(cases): State<Arc<AgentCases>>, request: Request) -> Response {
    let host = match request.extensions().get::<Peer>() {
        Some(Peer::Member) => request
            .extensions()
            .get::<Proofs>()
            .and_then(|proofs| proofs.host.clone()),
        _ => None,
    };
    let Some((body, etag)) = cases.gateway_revocations(host, peer_ip(&request)) else {
        return (
            StatusCode::FORBIDDEN,
            "the revocation list is for hosts marked as Gateways",
        )
            .into_response();
    };
    if request
        .headers()
        .get(header::IF_NONE_MATCH)
        .is_some_and(|value| value.as_bytes() == etag.as_bytes())
    {
        return (StatusCode::NOT_MODIFIED, [(header::ETAG, etag)]).into_response();
    }
    (
        [
            (header::CONTENT_TYPE, "application/json".to_string()),
            (header::ETAG, etag),
        ],
        body,
    )
        .into_response()
}

/// Every floor the Server stores, for every admitted member
/// (PKG-versions-high-water-mark-floor §15). Admitted as `/v1/opamp` is, by the layer around both;
/// an enrolling host is no member yet, and is refused.
async fn package_floors(State(cases): State<Arc<AgentCases>>, request: Request) -> Response {
    let enrolling = matches!(
        request.extensions().get::<Peer>(),
        Some(Peer::Enrolling { .. })
    );
    floors_answer(cases.package_floors(enrolling, peer_ip(&request)))
}

/// The floors that carry both signatures, for every admitted member that holds both keys
/// (SEC-post-quantum-hybrid §27). Admitted and refused as [`package_floors`] is.
async fn package_floor_pairs(State(cases): State<Arc<AgentCases>>, request: Request) -> Response {
    let enrolling = matches!(
        request.extensions().get::<Peer>(),
        Some(Peer::Enrolling { .. })
    );
    floors_answer(cases.package_floor_pairs(enrolling, peer_ip(&request)))
}

/// The answer of a floors route: the body, or `403` for an enrolling host.
fn floors_answer(body: Option<String>) -> Response {
    match body {
        None => (
            StatusCode::FORBIDDEN,
            "the package floors are for members of the fleet",
        )
            .into_response(),
        Some(body) => ([(header::CONTENT_TYPE, "application/json")], body).into_response(),
    }
}

/// The answer to a download past the sender's rate (SEC-tls13-transports-bounded §45): `429`, retry
/// in 30 s.
fn over_rate() -> Response {
    (
        StatusCode::TOO_MANY_REQUESTS,
        [(
            header::RETRY_AFTER,
            crate::fleet::RETRY_AFTER.as_secs().to_string(),
        )],
        "too many requests from this sender — retry later",
    )
        .into_response()
}

async fn admit(State(cases): State<Arc<AgentCases>>, mut request: Request, next: Next) -> Response {
    // An `Authorization` header is not read here or anywhere behind it
    // (SEC-admission-bootstrap-ca-optional §1).
    let peer = peer_ip(&request);
    let websocket = request
        .headers()
        .get(header::UPGRADE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.eq_ignore_ascii_case("websocket"));
    let certificate = request
        .extensions()
        .get::<PeerCertificate>()
        .and_then(|peer| peer.0.clone());
    let not_of_the_fleet =
        || unauthorized("the OpAMP endpoint requires a certificate of the fleet");
    match cases.admit(
        peer,
        websocket,
        certificate.as_ref().map(|cert| cert.as_ref()),
    ) {
        Err(Refused::Throttled(wait)) => throttled(wait),
        Err(Refused::NoCertificate) => (
            StatusCode::UNAUTHORIZED,
            "the OpAMP endpoint requires a client certificate",
        )
            .into_response(),
        Err(Refused::NotOfTheFleet) => not_of_the_fleet(),
        Err(Refused::NoEnrolmentWindow) => (
            StatusCode::SERVICE_UNAVAILABLE,
            "no enrolment window is open",
        )
            .into_response(),
        Err(Refused::Busy) => busy(),
        Ok((classified, proofs)) => {
            request.extensions_mut().insert(classified);
            request.extensions_mut().insert(proofs);
            next.run(request).await
        }
    }
}

/// The Server's handler behind the endpoint: every report goes to the fleet through
/// [`AgentCases`], and a WebSocket is also sent what the fleet wants its Agents to have when that
/// changes.
struct Fleet(Arc<AgentCases>);

impl Outbound for Session {
    type Item = Push;

    async fn next(&mut self) -> Option<Push> {
        self.next_push().await
    }

    /// A revocation or an expiry ends the session while a send waits for its peer
    /// (SEC-tls13-transports-bounded §30).
    async fn cut(&mut self) {
        Session::cut(self).await;
    }
}

impl Handler for Fleet {
    type Connection = Connection;
    type Outbound = Session;

    fn on_connecting(
        &self,
        request: &RequestInfo<'_>,
    ) -> Result<(Connection, Option<Session>), Rejection> {
        let proofs = request
            .extensions
            .get::<Proofs>()
            .cloned()
            .unwrap_or_default();
        self.0
            .connect(
                proofs,
                request.extensions.get::<Peer>(),
                request
                    .extensions
                    .get::<crate::trust::enrolment_token::Admitted>(),
                request.transport == hivevm_opamp_connect::server::Transport::WebSocket,
                request.peer,
            )
            .ok_or_else(|| Rejection {
                status: StatusCode::SERVICE_UNAVAILABLE,
                headers: Vec::new(),
                message: "this Server does not enrol".to_string(),
            })
    }

    async fn on_message(&self, carrier: &mut Connection, report: AgentToServer) -> Reply {
        match self.0.message(carrier, report).await {
            Ok(reply) => Reply::Send(reply),
            Err(Unanswered::NoLease) => {
                Reply::Refuse(StatusCode::SERVICE_UNAVAILABLE, NO_LEASE.to_string())
            }
            Err(Unanswered::NoToken) => Reply::Refuse(
                StatusCode::UNAUTHORIZED,
                crate::agent_plane::agent_cases::NO_TOKEN.to_string(),
            ),
        }
    }

    fn on_outbound(&self, carrier: &mut Connection, push: Push) -> Vec<ServerToAgent> {
        self.0.outbound(carrier, push)
    }

    fn on_unreadable(&self, carrier: &mut Connection, _error: &Unreadable) -> Reply {
        Reply::Send(self.0.unreadable(carrier))
    }

    fn closing(&self, carrier: &Connection) -> Option<Closing> {
        let reason = self.0.ended(carrier)?;
        if reason == FORGOTTEN {
            // Nothing the peer did: it may connect again, and comes back as a stranger.
            return Some(Closing {
                code: 1000,
                reason: reason.to_string(),
            });
        }
        Some(Closing::policy(reason))
    }

    /// A restart command its connection did not take stays queued
    /// (SRV-instances-share-one-database §8).
    fn on_unsent(&self, message: &ServerToAgent) {
        self.0.unsent(message);
    }

    /// The connection is gone; every Agent it carried is unreachable until it reports again.
    /// An enrolling host was never one of the fleet's Agents, so there is nothing to mark.
    fn on_closed(&self, carrier: Connection) {
        self.0.closed(carrier);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_plane::agent_cases::Admission;
    use crate::domain::packages::PackageStore;
    use crate::fleet::{AppState, PackageOffering};
    use std::time::Duration;

    /// The artifact the download tests serve: long enough that a range ends inside it.
    const ARTIFACT: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";

    /// A Server's download route on the loopback, serving [`ARTIFACT`] as `otelcol@1.0.0` for
    /// linux/amd64 from the filesystem store, and the URL of that artifact.
    async fn serving(dir: &std::path::Path) -> String {
        serving_artifact(dir, ARTIFACT).await
    }

    /// [`serving`], with `artifact` as the bytes served.
    async fn serving_artifact(dir: &std::path::Path, artifact: &[u8]) -> String {
        let packages = dir.join("packages");
        let store = PackageStore::open(packages.clone()).expect("store");
        let id = PackageId::new("otelcol", "1.0.0").expect("id");
        store.create(&id).expect("create");
        let linux = Platform::new("linux", "amd64").expect("platform");
        store
            .put_entry(&id, &linux, artifact.to_vec())
            .expect("entry");
        let state = Arc::new(
            AppState::new(dir.join("configs"))
                .expect("state")
                .with_packages(Some(
                    PackageOffering::new(&packages, store).expect("offering"),
                )),
        );
        let router = download_router(Arc::new(AgentCases::new(state, Admission::open())));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        tokio::spawn(async move { axum::serve(listener, router).await });
        format!("http://{addr}/api/v1/packages/otelcol/1.0.0/file?os=linux&arch=amd64")
    }

    /// Asks `url` with the `Range` values `ranges`: the status, the `Content-Range`, the
    /// `Content-Length` and the body.
    async fn ask(url: &str, ranges: &[&str]) -> (u16, Option<String>, Option<u64>, Vec<u8>) {
        hivevm_tls::install_ring_provider();
        let mut request = reqwest::Client::new().get(url);
        for range in ranges {
            request = request.header(reqwest::header::RANGE, *range);
        }
        let response = request.send().await.expect("answered");
        let status = response.status().as_u16();
        let content_range = response
            .headers()
            .get(reqwest::header::CONTENT_RANGE)
            .map(|value| value.to_str().expect("text").to_string());
        let length = response.content_length();
        let body = response.bytes().await.expect("body").to_vec();
        (status, content_range, length, body)
    }

    /// A `Range: bytes=<n>-` is answered `206` with the rest of the artifact, read from the blob
    /// store at that offset; any other range form, several ranges included, is answered `200` with
    /// the whole artifact.
    /// Verifies: PKG-resume-bound-counts-waits
    #[tokio::test]
    async fn a_range_from_an_offset_is_answered_206_with_the_rest() {
        let dir = tempfile::tempdir().expect("tempdir");
        let url = serving(dir.path()).await;
        let size = ARTIFACT.len() as u64;

        let (status, content_range, length, body) = ask(&url, &["bytes=10-"]).await;
        assert_eq!(status, 206);
        assert_eq!(content_range, Some(format!("bytes 10-{}/{size}", size - 1)));
        assert_eq!(length, Some(size - 10));
        assert_eq!(body, &ARTIFACT[10..]);

        let (status, _, _, body) = ask(&url, &[&format!("bytes={}-", size - 1)]).await;
        assert_eq!(
            (status, body.as_slice()),
            (206, &ARTIFACT[ARTIFACT.len() - 1..])
        );

        for other in [
            &["bytes=0-9"][..],
            &["bytes=-5"],
            &["bytes=1-,5-"],
            &["bytes= 3-"],
            &["bytes=+3-"],
            &["items=3-"],
            &["bytes=123456789012345678901-"],
            &["bytes=3-", "bytes=4-"],
            &[],
        ] {
            let (status, content_range, length, body) = ask(&url, other).await;
            assert_eq!(status, 200, "{other:?}");
            assert_eq!(content_range, None, "{other:?}");
            assert_eq!(length, Some(size), "{other:?}");
            assert_eq!(body, ARTIFACT, "{other:?}");
        }
    }

    /// A range that starts at or past the end is answered `416`, naming the artifact's size.
    /// Verifies: PKG-resume-bound-counts-waits
    #[tokio::test]
    async fn a_range_past_the_end_is_416() {
        let dir = tempfile::tempdir().expect("tempdir");
        let url = serving(dir.path()).await;
        let size = ARTIFACT.len();
        for start in [size, size + 1, usize::MAX] {
            let (status, content_range, _, body) = ask(&url, &[&format!("bytes={start}-")]).await;
            assert_eq!(status, 416, "{start}");
            assert_eq!(content_range, Some(format!("bytes */{size}")), "{start}");
            assert!(body.is_empty(), "{start}");
        }
    }

    /// A download whose peer reads nothing holds no thread of the blocking pool while it waits:
    /// on a runtime with one blocking thread, a `spawn_blocking` still runs
    /// (SEC-tls13-transports-bounded §29).
    /// Verifies: SEC-tls13-transports-bounded, PKG-signed-packages-and-delivery, Q-2
    #[test]
    fn a_download_its_peer_does_not_read_holds_no_blocking_thread() {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .max_blocking_threads(1)
            .enable_all()
            .build()
            .expect("runtime");
        let dir = tempfile::tempdir().expect("tempdir");
        // Far more than the socket's buffers and hyper's hold, so the response waits on the peer.
        let artifact = vec![7u8; 32 * 1024 * 1024];
        runtime.block_on(async {
            let url = serving_artifact(dir.path(), &artifact).await;
            let rest = url.strip_prefix("http://").expect("http");
            let (address, path) = rest.split_at(rest.find('/').expect("path"));
            let mut peer = tokio::net::TcpStream::connect(address)
                .await
                .expect("connect");
            peer.write_all(format!("GET {path} HTTP/1.1\r\nHost: {address}\r\n\r\n").as_bytes())
                .await
                .expect("request");
            // The status line and the first bytes of the body, and then nothing more.
            let mut start = [0u8; 12];
            peer.read_exact(&mut start).await.expect("an answer");
            assert_eq!(&start, b"HTTP/1.1 200");
            // timed: long enough for the response to fill every buffer and wait on the peer.
            tokio::time::sleep(Duration::from_millis(500)).await;
            let ran = tokio::time::timeout(
                Duration::from_secs(10),
                tokio::task::spawn_blocking(|| "ran"),
            )
            .await
            .expect("the blocking pool is free while the download waits")
            .expect("joined");
            assert_eq!(ran, "ran");
            drop(peer);
        });
        runtime.shutdown_timeout(Duration::from_secs(5));
    }

    /// A reader that counts the reads made of it.
    struct Counting(Arc<std::sync::atomic::AtomicUsize>);

    impl std::io::Read for Counting {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            buffer.fill(1);
            Ok(buffer.len())
        }
    }

    /// The download reads a chunk only when its response asks for it, so it holds at most the
    /// one chunk read last and not yet taken (SEC-tls13-transports-bounded §29).
    /// Verifies: SEC-tls13-transports-bounded, Q-2
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_download_reads_one_chunk_ahead_of_its_peer_at_most() {
        use futures_util::StreamExt as _;
        let reads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let chunks = read_chunks(Box::new(Counting(reads.clone())));
        futures_util::pin_mut!(chunks);
        for taken in 1..=3 {
            let chunk = chunks.next().await.expect("a chunk").expect("read");
            assert_eq!(chunk.len(), CHUNK);
            // timed: a read ahead of the response would land meanwhile.
            tokio::time::sleep(Duration::from_millis(200)).await;
            let read = reads.load(std::sync::atomic::Ordering::SeqCst);
            assert!(
                read <= taken + 1,
                "{read} chunks read while {taken} were taken"
            );
        }
    }
}
