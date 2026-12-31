//! One upstream connection, described once and built here.
//!
//! The application says *what* to connect with: the endpoint, the credential, the trust anchors and
//! the identity, the limit and the intervals. Everything else is built in this module: the headers
//! and the transport, with the rustls configuration for `wss://` and the HTTP client for `https://`
//! taken from `hivevm-tls`'s [`ClientTls`]. The same description drives a long-running connection
//! ([`run`]), a one-shot proof that offered settings work ([`probe`]), and a single socket for a
//! caller that drives its own ([`Connection::connect_websocket`]).

// DEV-communication-libraries-count-senders §7.

use std::time::Duration;

use hivevm_tls::client::{ClientTls, ClientTlsError, Timeouts};
use hivevm_transport::client::https::HttpsError;
use hivevm_transport::client::ws::{Connect, Socket};
use hivevm_transport::loopback::{check_url, UrlError};
use hivevm_transport::proxy::Proxy;
use prost::Message as _;
use tokio_tungstenite::tungstenite::http::header::AUTHORIZATION;
use tokio_tungstenite::tungstenite::http::{HeaderMap, HeaderValue};
use tokio_tungstenite::Connector;
use zeroize::Zeroizing;

use super::{http, ws};
use hivevm_opamp::client::{Ended, Session, StopSignal};
use hivevm_opamp::endpoint::PROTOBUF_CONTENT_TYPE;
use hivevm_opamp::proto::AgentToServer;

/// How long one plain-HTTP exchange, and the probe, may take.
pub const HTTP_TIMEOUT: Duration = Duration::from_secs(30);

/// An endpoint whose scheme names no transport: neither `ws://`, `wss://`, `http://` nor
/// `https://`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("endpoint {endpoint} must start with ws://, wss://, http:// or https://")]
#[non_exhaustive]
pub struct SchemeError {
    /// The endpoint refused.
    pub endpoint: String,
}

/// Why a connection cannot be built, run or probed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ConnectionError {
    /// The endpoint's scheme names no transport.
    #[error(transparent)]
    Scheme(#[from] SchemeError),
    /// The endpoint is plaintext off the loopback literals. The refusal is the message's own
    /// words, the URL and what to use instead, so it is no cause: no `source()`.
    #[error("refusing {0}")]
    Plaintext(UrlError),
    /// The credential is no valid header value.
    #[error("the credentials are not a valid header")]
    Credential(#[source] reqwest::header::InvalidHeaderValue),
    /// The TLS material of a WebSocket cannot be used.
    #[error(transparent)]
    Tls(#[from] ClientTlsError),
    /// The HTTP client cannot be built from the TLS material or the proxy.
    #[error(transparent)]
    Https(#[from] HttpsError),
    /// `reqwest` cannot build the HTTP client.
    #[error("cannot build the HTTP client")]
    Build(#[source] reqwest::Error),
    /// The endpoint is no WebSocket URL; trying again will not help. It carries why, a
    /// [`Connect::InvalidEndpoint`] or a [`Connect::UnparsedEndpoint`].
    #[error(transparent)]
    InvalidEndpoint(Connect),
    /// No address of the server could be reached within its bound, or the server refused the
    /// upgrade.
    #[error("cannot reach {endpoint}")]
    Unreached {
        /// The endpoint.
        endpoint: String,
        /// Why the WebSocket did not open.
        #[source]
        reason: Connect,
    },
    /// A proxy refused the credentials it was sent, or demands some.
    #[error(
        "cannot reach {endpoint}: the proxy refused the credentials it was sent, or demands some \
         (407 Proxy Authentication Required)"
    )]
    ProxyRefused {
        /// The endpoint.
        endpoint: String,
    },
    /// A request to the endpoint failed.
    #[error("cannot reach {endpoint}")]
    Request {
        /// The endpoint.
        endpoint: String,
        /// The request's failure.
        #[source]
        error: reqwest::Error,
    },
    /// No Agent to build a probe report from.
    #[error("no agent to build a probe report from")]
    NoReport,
    /// The server answered the probe with a status other than a success.
    #[error("{endpoint} answered {status}")]
    Status {
        /// The endpoint.
        endpoint: String,
        /// The status it answered.
        status: reqwest::StatusCode,
    },
}

/// The transport an endpoint's scheme names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scheme {
    /// `ws://` or `wss://`.
    WebSocket,
    /// `http://` or `https://`.
    Http,
}

impl Scheme {
    /// The transport `endpoint` names.
    ///
    /// # Errors
    /// Returns an error for any other scheme.
    pub fn of(endpoint: &str) -> Result<Scheme, SchemeError> {
        match endpoint.split("://").next() {
            Some("ws" | "wss") => Ok(Scheme::WebSocket),
            Some("http" | "https") => Ok(Scheme::Http),
            _ => Err(SchemeError {
                endpoint: endpoint.to_owned(),
            }),
        }
    }
}

/// Everything one upstream connection is built from.
#[derive(Clone)]
pub struct Connection {
    /// `ws://`, `wss://`, `http://` or `https://`; the scheme picks the transport.
    pub endpoint: String,
    /// The `Authorization` header value, sent with the upgrade request or with every exchange. It
    /// is a secret, so its bytes are wiped when the connection is dropped.
    // SEC-client-secrets-kept-close §2.
    pub authorization: Option<Zeroizing<String>>,
    pub tls: ClientTls,
    /// The largest message received or sent.
    pub max_message_size: usize,
    /// On a WebSocket, a routine report per Agent this often; `None` sends none.
    pub heartbeat: Option<Duration>,
    /// On plain HTTP, how long to wait between cycles once nothing is owed.
    pub poll: Duration,
    /// The HTTP proxy a WebSocket and the HTTP client of the plain-HTTP transport and the probe go
    /// through where the proxy's decision carries the endpoint, with its no-proxy list and its
    /// `Proxy-Authorization`; `None` connects directly, and no proxy of the environment is read.
    // CLT-proxy-tunnel-in-fleet-transport §9.
    pub proxy: Option<Proxy>,
}

impl std::fmt::Debug for Connection {
    /// The credential is a secret, so a `Debug` of a connection never prints it.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Connection")
            .field("endpoint", &self.endpoint)
            .field(
                "authorization",
                &self.authorization.as_ref().map(|_| "<redacted>"),
            )
            .field("tls", &self.tls)
            .field("max_message_size", &self.max_message_size)
            .field("heartbeat", &self.heartbeat)
            .field("poll", &self.poll)
            .field("proxy", &self.proxy)
            .finish()
    }
}

impl Connection {
    /// The transport this connection may use. `ws://` and `http://` are refused unless the host is
    /// the loopback literal `127.0.0.1` or `::1`: off the loopback everything is TLS 1.3, and a
    /// host name never counts as loopback.
    ///
    /// # Errors
    /// Returns an error for an unknown scheme, or for plaintext off the loopback.
    // specification Q-1.
    pub fn scheme(&self) -> Result<Scheme, ConnectionError> {
        let scheme = Scheme::of(&self.endpoint)?;
        check_url(&self.endpoint).map_err(ConnectionError::Plaintext)?;
        Ok(scheme)
    }

    /// The headers of a WebSocket upgrade: the credential, marked sensitive so that no `Debug` of
    /// the request prints it.
    ///
    /// # Errors
    /// Returns an error when the credential is not a valid header value.
    pub fn headers(&self) -> Result<HeaderMap, ConnectionError> {
        let mut headers = HeaderMap::new();
        if let Some(value) = &self.authorization {
            let mut value: HeaderValue = value.parse().map_err(ConnectionError::Credential)?;
            value.set_sensitive(true);
            headers.insert(AUTHORIZATION, value);
        }
        Ok(headers)
    }

    /// The HTTP client of the plain-HTTP transport and of the probe.
    ///
    /// It goes through [`Connection::proxy`] where the proxy's decision carries the endpoint, and
    /// reads no proxy from the environment.
    ///
    /// It follows no redirect: an OpAMP endpoint is a fixed address and never legitimately
    /// redirects, so following one would only let a compromised or misconfigured server bounce an
    /// authenticated session elsewhere. The credential rides every request, marked sensitive.
    ///
    /// # Errors
    /// Returns an error when the TLS material or the credential cannot be used.
    // CLT-proxy-tunnel-in-fleet-transport §8, §9.
    pub fn http_client(&self) -> Result<reqwest::Client, ConnectionError> {
        let mut headers = reqwest::header::HeaderMap::new();
        if let Some(value) = &self.authorization {
            let mut value = reqwest::header::HeaderValue::from_str(value.as_str())
                .map_err(ConnectionError::Credential)?;
            value.set_sensitive(true);
            headers.insert(reqwest::header::AUTHORIZATION, value);
        }
        hivevm_transport::client::https::builder(
            &self.tls,
            Timeouts::Total(HTTP_TIMEOUT),
            self.proxy.as_ref(),
        )?
        .default_headers(headers)
        .build()
        .map_err(ConnectionError::Build)
    }

    fn connector(&self) -> Result<Option<Connector>, ConnectionError> {
        Ok(self.tls.rustls_config()?.map(Connector::Rustls))
    }

    fn ws_settings(&self) -> Result<ws::Settings, ConnectionError> {
        Ok(ws::Settings {
            endpoint: self.endpoint.clone(),
            headers: self.headers()?,
            connector: self.connector()?,
            max_message_size: self.max_message_size,
            heartbeat: self.heartbeat,
            proxy: self.proxy.clone(),
        })
    }

    /// Opens one WebSocket to the endpoint with this connection's credential and TLS, for a caller
    /// that drives the socket itself. The name's resolution gets one silence bound, and each
    /// address it resolves to, in turn, one for the TCP connection, the TLS handshake and the
    /// upgrade together, so an endpoint that accepts and never answers fails the call.
    ///
    /// # Errors
    /// Returns an error when the material cannot be used, no address of the server can be
    /// reached within its bound, or the server refused the upgrade.
    // SEC-tls13-transports-bounded §36.
    pub async fn connect_websocket(&self) -> Result<Socket, ConnectionError> {
        self.scheme()?;
        ws::open(&self.ws_settings()?, None)
            .await
            .map_err(|reason| ConnectionError::Unreached {
                endpoint: self.endpoint.clone(),
                reason,
            })
    }
}

/// Runs the session over the transport the endpoint's scheme names, until it is stopped or asks
/// to end.
///
/// # Errors
/// Returns an error when the endpoint or the material cannot be used.
pub async fn run<S: Session, X: StopSignal>(
    connection: &Connection,
    session: &mut S,
    stop: &mut X,
) -> Result<Ended, ConnectionError> {
    match connection.scheme()? {
        Scheme::WebSocket => ws::run(&connection.ws_settings()?, session, stop).await,
        Scheme::Http => {
            let settings = http::Settings {
                endpoint: connection.endpoint.clone(),
                client: connection.http_client()?,
                poll: connection.poll,
                max_message_size: connection.max_message_size,
            };
            http::run(&settings, session, stop).await
        }
    }
}

/// Proves that a server answers on this connection, by connecting once — what a client must do
/// before it adopts offered connection settings. A WebSocket is opened and closed again; on plain
/// HTTP, `report` is sent and any success status counts.
///
/// # Errors
/// Returns why the server could not be reached or refused.
pub async fn probe(
    connection: &Connection,
    report: impl FnOnce() -> Option<AgentToServer>,
) -> Result<(), ConnectionError> {
    match connection.scheme()? {
        Scheme::WebSocket => {
            let mut socket = connection.connect_websocket().await?;
            let _ = futures_util::SinkExt::close(&mut socket).await;
            Ok(())
        }
        Scheme::Http => {
            let report = report().ok_or(ConnectionError::NoReport)?;
            let endpoint = &connection.endpoint;
            let response = connection
                .http_client()?
                .post(endpoint)
                .header(reqwest::header::CONTENT_TYPE, PROTOBUF_CONTENT_TYPE)
                .body(report.encode_to_vec())
                .send()
                .await
                .map_err(|e| unreached(endpoint, e))?;
            let status = response.status();
            if !status.is_success() {
                return Err(ConnectionError::Status {
                    endpoint: endpoint.clone(),
                    status,
                });
            }
            Ok(())
        }
    }
}

/// Why a request to `endpoint` did not reach it. A proxy's 407 lies deep in the error's sources,
/// where `reqwest`'s message does not show it, so it is named here. It is found by the `Display`
/// text of `hyper-util`'s tunnel error, "proxy authorization required", the one sign `reqwest`
/// leaves of it; `a_proxy_that_refuses_the_credential_fails_the_attempt_saying_so` in
/// `tests/client_connection.rs` breaks if that text changes.
// CLT-proxy-tunnel-in-fleet-transport §5, §7.
pub(crate) fn unreached(endpoint: &str, error: reqwest::Error) -> ConnectionError {
    let mut source = std::error::Error::source(&error);
    while let Some(cause) = source {
        if cause.to_string().contains("proxy authorization required") {
            return ConnectionError::ProxyRefused {
                endpoint: endpoint.to_owned(),
            };
        }
        source = cause.source();
    }
    ConnectionError::Request {
        endpoint: endpoint.to_owned(),
        error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn connection(endpoint: &str, authorization: Option<&str>) -> Connection {
        Connection {
            endpoint: endpoint.to_string(),
            authorization: authorization.map(|value| Zeroizing::new(value.to_string())),
            tls: ClientTls::default(),
            max_message_size: 1024,
            heartbeat: None,
            poll: Duration::from_secs(1),
            proxy: None,
        }
    }

    /// Verifies: DEV-communication-libraries-count-senders
    #[test]
    fn the_scheme_picks_the_transport_and_anything_else_is_refused() {
        assert_eq!(Scheme::of("wss://h/v1/opamp"), Ok(Scheme::WebSocket));
        assert_eq!(Scheme::of("ws://h/v1/opamp"), Ok(Scheme::WebSocket));
        assert_eq!(Scheme::of("https://h/v1/opamp"), Ok(Scheme::Http));
        assert_eq!(Scheme::of("http://h/v1/opamp"), Ok(Scheme::Http));
        assert!(Scheme::of("ftp://h/v1/opamp").is_err());
        assert!(Scheme::of("h/v1/opamp").is_err());
    }

    /// Verifies: DEV-communication-libraries-count-senders, SEC-tls13-transports-bounded
    #[test]
    fn plaintext_is_refused_off_the_loopback_literals() {
        let allowed = |endpoint| {
            connection(endpoint, Some("Bearer t"))
                .scheme()
                .map_err(|e| e.to_string())
        };
        assert_eq!(
            allowed("ws://127.0.0.1:4320/v1/opamp"),
            Ok(Scheme::WebSocket)
        );
        assert_eq!(allowed("http://[::1]:4320/v1/opamp"), Ok(Scheme::Http));
        assert_eq!(
            allowed("wss://fleet.example/v1/opamp"),
            Ok(Scheme::WebSocket)
        );
        assert_eq!(allowed("https://10.0.0.1/v1/opamp"), Ok(Scheme::Http));
        for endpoint in [
            "ws://fleet.example:4320/v1/opamp",
            "http://10.0.0.1/v1/opamp",
            "ws://localhost:4320/v1/opamp",
            "http://127.0.0.1.evil.example/v1/opamp",
            "http://user@10.0.0.1/v1/opamp",
        ] {
            assert!(allowed(endpoint).is_err(), "{endpoint} was allowed");
        }
        // The refusal names the URL and what to use instead, as the Client has always printed it.
        assert_eq!(
            allowed("ws://fleet.example:4320/v1/opamp"),
            Err(
                "refusing ws://fleet.example:4320/v1/opamp: plaintext is for 127.0.0.1 and ::1 \
                 alone — use wss:// or https://"
                    .to_string()
            )
        );
        // Without a credential plaintext is no less readable, and no more allowed.
        assert!(connection("ws://fleet.example/v1/opamp", None)
            .scheme()
            .is_err());
    }

    /// Verifies: DEV-communication-libraries-count-senders
    /// The probe of an offered endpoint that accepts the TCP connection and never answers fails
    /// once the bound has passed, rather than holding the session that asked for it
    /// (SEC-tls13-transports-bounded §36).
    /// Verifies: SEC-tls13-transports-bounded
    #[tokio::test]
    async fn a_probe_of_an_endpoint_that_never_answers_fails_within_the_bound() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((stream, _)) = listener.accept().await {
                held.push(stream);
            }
        });
        let heartbeat = Duration::from_millis(500);
        let mut offered = connection(&format!("ws://{addr}/v1/opamp"), None);
        offered.heartbeat = Some(heartbeat);
        let started = tokio::time::Instant::now();
        let probed = tokio::time::timeout(Duration::from_secs(10), probe(&offered, || None))
            .await
            .expect("the probe ends within the test's bound");
        let failed = started.elapsed();
        assert!(
            probed.is_err(),
            "an endpoint that never answers fails the probe"
        );
        assert!(failed >= heartbeat, "not before the bound: {failed:?}");
        assert!(
            failed < heartbeat + Duration::from_millis(2_500),
            "once the bound passes: {failed:?}"
        );
    }

    /// Verifies: SEC-tls13-transports-bounded
    #[tokio::test]
    async fn plaintext_off_the_loopback_is_refused_before_connecting() {
        let refused = connection("ws://192.0.2.1:9/v1/opamp", None);
        let error = probe(&refused, || None)
            .await
            .expect_err("refused")
            .to_string();
        assert!(error.starts_with("refusing"), "{error}");
    }

    /// The credential header is marked sensitive, and one that is no header value is refused.
    /// Verifies: DEV-communication-libraries-count-senders
    #[test]
    fn the_credential_header_is_sensitive() {
        let headers = connection("ws://h/v1/opamp", Some("Bearer t"))
            .headers()
            .expect("headers");
        assert!(headers[AUTHORIZATION].is_sensitive());
        assert!(connection("ws://h/v1/opamp", Some("a\nb"))
            .headers()
            .is_err());
    }

    #[test]
    fn the_debug_form_of_a_connection_hides_its_credential() {
        let shown = format!(
            "{:?}",
            connection("wss://h/v1/opamp", Some("Bearer secret"))
        );
        assert!(!shown.contains("secret"), "{shown}");
    }
}
