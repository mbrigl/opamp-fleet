//! The floors a Gateway hands the hosts behind it (PKG-versions-high-water-mark-floor §16): fetched
//! from its Server when it starts and once an hour, and answered on the downstream
//! `GET /v1/package-floors` as they were last fetched, behind the handshake and the revocation
//! verdict of its `/v1/opamp`. The Gateway checks no signature on their behalf: each host checks
//! its own and keeps what verifies.
//!
//! It relays `GET /v1/package-floors/ml-dsa-65` the same way, from its own fetch of that route,
//! for the hosts that hold both package keys (SEC-post-quantum-hybrid §27).

use std::sync::{Arc, RwLock};
use std::time::Duration;

use axum::extract::Request;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use hivevm_transport::server::listen::PeerCertificate;
use tokio::time::Instant;
use tracing::{info, warn};

use super::revocations::{RevocationList, Verdict};
use super::Members;
use crate::config::ClientConfig;
use crate::shutdown::Shutdown;

/// The body of floors the Gateway last fetched from one route, shared by every downstream request
/// of that route: [`fleet_protocol::floors::PATH`] by default,
/// [`fleet_protocol::floors::PATH_ML_DSA`] for [`Relayed::pairs`].
#[derive(Clone, Default)]
pub struct Relayed {
    body: Arc<RwLock<Option<Vec<u8>>>>,
    pairs: bool,
}

impl Relayed {
    /// The floors with both signatures, fetched from and served on
    /// [`fleet_protocol::floors::PATH_ML_DSA`] (SEC-post-quantum-hybrid §27).
    #[must_use]
    pub fn pairs() -> Self {
        Relayed {
            pairs: true,
            ..Relayed::default()
        }
    }

    /// The route this body is fetched from and served on.
    fn path(&self) -> &'static str {
        if self.pairs {
            fleet_protocol::floors::PATH_ML_DSA
        } else {
            fleet_protocol::floors::PATH
        }
    }

    /// One fetch from the Server: a body that reads as floors replaces the one held; a failed
    /// fetch keeps it, and is logged.
    pub async fn update(&self, config: &ClientConfig) {
        let path = self.path();
        match crate::packages::floors::fetch_from(config, path)
            .await
            .and_then(|body| {
                if self.pairs {
                    fleet_protocol::floors::read_pairs(&body).map(|floors| floors.len())
                } else {
                    fleet_protocol::floors::read(&body).map(|floors| floors.len())
                }
                .map(|count| (count, body))
                .map_err(|e| format!("an unreadable body: {e}"))
            }) {
            Ok((count, body)) => {
                info!(
                    floors = count,
                    route = path,
                    "package floors fetched for the hosts behind this Gateway"
                );
                *self.body.write().expect("floors lock") = Some(body);
            }
            Err(e) => warn!(
                error = %e, route = path,
                "cannot fetch the package floors; the hosts behind this Gateway are handed the \
                 ones last fetched"
            ),
        }
    }

    fn body(&self) -> Option<Vec<u8>> {
        self.body.read().expect("floors lock").clone()
    }
}

/// Fetches the floors of each of `relayed` at once, and then every `every`, until `shutdown`
/// fires.
pub async fn refresh(
    relayed: Vec<Relayed>,
    config: Arc<ClientConfig>,
    mut shutdown: Shutdown,
    every: Duration,
) {
    let mut tick = tokio::time::interval_at(Instant::now(), every);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            _ = tick.tick() => {}
            () = shutdown.requested() => return,
        }
        for relayed in &relayed {
            relayed.update(&config).await;
        }
    }
}

/// What the downstream floors route needs.
pub struct Downstream {
    pub relayed: Relayed,
    /// The floors with both signatures (SEC-post-quantum-hybrid §27).
    pub pairs: Relayed,
    pub revocations: RevocationList,
    /// Tells an enrolling peer, which is no member yet and is handed nothing, from a member.
    pub members: Members,
}

/// The floors route on the downstream listener.
pub fn router(downstream: Arc<Downstream>) -> axum::Router {
    axum::Router::new()
        .route(fleet_protocol::floors::PATH, axum::routing::get(serve))
        .route(
            fleet_protocol::floors::PATH_ML_DSA,
            axum::routing::get(serve_pairs),
        )
        .with_state(downstream)
}

async fn serve(
    axum::extract::State(downstream): axum::extract::State<Arc<Downstream>>,
    request: Request,
) -> Response {
    answer(&downstream, &downstream.relayed, &request)
}

async fn serve_pairs(
    axum::extract::State(downstream): axum::extract::State<Arc<Downstream>>,
    request: Request,
) -> Response {
    answer(&downstream, &downstream.pairs, &request)
}

/// What `relayed` last fetched, behind the admission of `/v1/opamp`.
fn answer(downstream: &Downstream, relayed: &Relayed, request: &Request) -> Response {
    let certificate = request
        .extensions()
        .get::<PeerCertificate>()
        .and_then(|peer| peer.0.as_ref())
        .map(|cert| cert.as_ref().to_vec())
        .unwrap_or_default();
    // The admission of `/v1/opamp`, as the download route holds to it (CLT-modes-and-gateway-bounds
    // §15).
    match downstream.revocations.verdict(&certificate) {
        Verdict::Admit => {}
        Verdict::Revoked => {
            return (StatusCode::UNAUTHORIZED, "this certificate is revoked").into_response()
        }
        Verdict::Stale => {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                [(header::RETRY_AFTER, HeaderValue::from_static("30"))],
                "the Gateway holds no current revocation list",
            )
                .into_response()
        }
    }
    if downstream.members.enrolling(&certificate) {
        return (
            StatusCode::FORBIDDEN,
            "the package floors are for members of the fleet",
        )
            .into_response();
    }
    match relayed.body() {
        Some(body) => ([(header::CONTENT_TYPE, "application/json")], body).into_response(),
        None => (
            StatusCode::SERVICE_UNAVAILABLE,
            [(header::RETRY_AFTER, HeaderValue::from_static("30"))],
            "the Gateway has fetched no package floors yet",
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::sync::Mutex;

    /// A certificate that names `host`, as a downstream peer presents one.
    fn certificate_naming(host: &str) -> Vec<u8> {
        let key = rcgen::KeyPair::generate().expect("key");
        let mut params = rcgen::CertificateParams::new(Vec::<String>::new()).expect("params");
        params.subject_alt_names.push(rcgen::SanType::URI(
            format!("urn:opamp-fleet:host:{host}")
                .try_into()
                .expect("uri"),
        ));
        params.self_signed(&key).expect("cert").der().to_vec()
    }

    /// A body of either route with a field this release does not know is relayed as it came: the
    /// hosts behind the Gateway are handed the same bytes, and each reads the floors itself
    /// (DEV-libraries-packaged-before-published §15).
    /// Verifies: DEV-libraries-packaged-before-published, PKG-versions-high-water-mark-floor
    #[tokio::test]
    async fn a_body_with_a_field_of_a_later_release_is_relayed_as_it_came() {
        hivevm_tls::install_ring_provider();
        let alone: &'static [u8] =
            include_bytes!("../../../fleet-protocol/examples/floors-of-a-later-release.json");
        let pair = r#"{"otelcol":{"published":"2027-01-04","signature":"07","signature_ml_dsa":"05","version":"2.0.0"}}"#;
        let app = axum::Router::new()
            .route(
                fleet_protocol::floors::PATH,
                axum::routing::get(move || async move { alone }),
            )
            .route(
                fleet_protocol::floors::PATH_ML_DSA,
                axum::routing::get(move || async move { pair }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let server = listener.local_addr().expect("addr");
        tokio::spawn(async move { axum::serve(listener, app).await.expect("serve") });
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(crate::config::init::FILE_NAME);
        std::fs::write(&path, format!("endpoint = \"ws://{server}/v1/opamp\"\n")).expect("write");
        let config = ClientConfig::load(&path).expect("config");

        for (relayed, sent) in [
            (Relayed::default(), alone),
            (Relayed::pairs(), pair.as_bytes()),
        ] {
            relayed.update(&config).await;
            assert_eq!(
                relayed.body().as_deref(),
                Some(sent),
                "{} is relayed byte for byte",
                relayed.path()
            );
        }
    }

    /// Each route answers the body the Gateway last fetched from that route on its Server, and a
    /// failed fetch of one keeps what it held, the other's body unchanged.
    /// Verifies: SEC-post-quantum-hybrid
    #[tokio::test]
    async fn a_gateway_serves_each_floors_route_from_its_own_fetch() {
        hivevm_tls::install_ring_provider();
        let alone = r#"{"otelcol":{"signature":"07","version":"2.0.0"}}"#;
        let pair = r#"{"otelcol":{"signature":"07","signature_ml_dsa":"05","version":"2.0.0"}}"#;
        let pairs_up = Arc::new(Mutex::new(true));
        let up = pairs_up.clone();
        let app = axum::Router::new()
            .route(
                fleet_protocol::floors::PATH,
                axum::routing::get(move || async move { alone }),
            )
            .route(
                fleet_protocol::floors::PATH_ML_DSA,
                axum::routing::get(move || {
                    let up = *up.lock().expect("lock");
                    async move {
                        if up {
                            pair.into_response()
                        } else {
                            StatusCode::SERVICE_UNAVAILABLE.into_response()
                        }
                    }
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let server = listener.local_addr().expect("addr");
        tokio::spawn(async move { axum::serve(listener, app).await.expect("serve") });
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(crate::config::init::FILE_NAME);
        std::fs::write(&path, format!("endpoint = \"ws://{server}/v1/opamp\"\n")).expect("write");
        let config = ClientConfig::load(&path).expect("config");

        let revocations = RevocationList::new(Duration::from_secs(300));
        revocations.replace(HashSet::new(), None);
        let downstream = Arc::new(Downstream {
            relayed: Relayed::default(),
            pairs: Relayed::pairs(),
            revocations,
            members: Members::default(),
        });
        let member = certificate_naming("h1");
        let ask = |path: &'static str| {
            let downstream = downstream.clone();
            let member = member.clone();
            async move {
                let mut request = Request::new(axum::body::Body::empty());
                *request.uri_mut() = path.parse().expect("uri");
                request.extensions_mut().insert(PeerCertificate(Some(
                    rustls::pki_types::CertificateDer::from(member),
                )));
                let state = axum::extract::State(downstream);
                let response = if path == fleet_protocol::floors::PATH {
                    serve(state, request).await
                } else {
                    serve_pairs(state, request).await
                };
                let status = response.status();
                let body = axum::body::to_bytes(response.into_body(), 1 << 20)
                    .await
                    .expect("body");
                (status, String::from_utf8(body.to_vec()).expect("utf-8"))
            }
        };
        assert_eq!(
            ask(fleet_protocol::floors::PATH_ML_DSA).await.0,
            StatusCode::SERVICE_UNAVAILABLE,
            "nothing fetched yet"
        );

        for relayed in [&downstream.relayed, &downstream.pairs] {
            relayed.update(&config).await;
        }
        assert_eq!(
            ask(fleet_protocol::floors::PATH).await,
            (StatusCode::OK, alone.to_string())
        );
        assert_eq!(
            ask(fleet_protocol::floors::PATH_ML_DSA).await,
            (StatusCode::OK, pair.to_string())
        );

        *pairs_up.lock().expect("lock") = false;
        downstream.pairs.update(&config).await;
        assert_eq!(
            ask(fleet_protocol::floors::PATH_ML_DSA).await,
            (StatusCode::OK, pair.to_string()),
            "a failed fetch keeps what was held"
        );

        // Both routes stand on the downstream router, behind its admission: a peer without a
        // certificate is refused, where a route the router does not hold is not found.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let gateway = listener.local_addr().expect("addr");
        let app = router(downstream.clone());
        tokio::spawn(async move { axum::serve(listener, app).await.expect("serve") });
        for (path, status) in [
            (fleet_protocol::floors::PATH, StatusCode::UNAUTHORIZED),
            (
                fleet_protocol::floors::PATH_ML_DSA,
                StatusCode::UNAUTHORIZED,
            ),
            ("/v1/package-floors/ed448", StatusCode::NOT_FOUND),
        ] {
            let answered = reqwest::get(format!("http://{gateway}{path}"))
                .await
                .expect("get")
                .status();
            assert_eq!(answered.as_u16(), status.as_u16(), "{path}");
        }
    }
}
