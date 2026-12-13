//! Every HTTPS client a client of a server builds: the builder `hivevm-tls` hands out, with the one
//! proxy decision set on it.
//!
//! With a [`Proxy`], the client takes a custom `reqwest` proxy whose function is
//! [`Proxy::tunnels`]: an `https://` URL it decides for goes through the proxy as a `CONNECT`
//! tunnel, with the proxy's `Proxy-Authorization` where it holds one. Every other URL goes
//! directly, a plaintext one included, so no plaintext request is ever forwarded to the proxy;
//! plaintext stays on the loopback IP literals by the rule of [`crate::loopback`]. Without a
//! proxy, `reqwest`'s proxies are switched off. Either way no proxy variable of the environment,
//! and no proxy setting of the platform, is read.
//!
//! The `CONNECT` exchange is `reqwest`'s, and falls within the client's bound on connecting, or its
//! bound on the whole request. It reads the answer head within 8 KiB and opens the tunnel on a 200
//! alone; it drops bytes that arrive in the same read as the head rather than failing the attempt,
//! and the TLS handshake that follows authenticates the server as on a direct connection.

// CLT-proxy-tunnel-in-fleet-transport §8, §9; §6.

use hivevm_tls::client::{ClientTls, ClientTlsError, Timeouts};

use crate::proxy::Proxy;

/// Why an HTTPS client cannot be built.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum HttpsError {
    /// The CA or the identity cannot be used.
    #[error(transparent)]
    Tls(#[from] ClientTlsError),
    /// The proxy's URL does not parse as a URL.
    #[error("the proxy {proxy} is no URL")]
    #[non_exhaustive]
    ProxyUrl {
        /// The proxy, as its URL.
        proxy: String,
        /// Why the URL parser refused it.
        #[source]
        error: Box<dyn std::error::Error + Send + Sync>,
    },
    /// The proxy's credential is no valid header value.
    #[error("the proxy's credential is no valid header value")]
    Credential,
    /// `reqwest` cannot build the client.
    #[error("cannot build the HTTPS client")]
    Build(#[source] reqwest::Error),
}

/// The builder of an HTTPS client with `tls`, bounded by `timeouts`, through `proxy` where it
/// decides a URL goes through it, and with no other proxy: for a caller that adds to it before it
/// builds, such as default headers.
///
/// # Errors
/// Returns an error when the CA or the identity of `tls` cannot be used, or the proxy's
/// credential is no valid header value.
pub fn builder(
    tls: &ClientTls,
    timeouts: Timeouts,
    proxy: Option<&Proxy>,
) -> Result<reqwest::ClientBuilder, HttpsError> {
    // `hivevm-tls`'s builder already reads no proxy from the environment or the platform.
    let builder = tls.https_builder(timeouts)?;
    let Some(proxy) = proxy else {
        return Ok(builder);
    };
    let target = reqwest::Url::parse(&proxy.to_string()).map_err(|error| HttpsError::ProxyUrl {
        proxy: proxy.to_string(),
        error: Box::new(error),
    })?;
    // The decision alone: the credential rides `custom_http_auth`, not the closure.
    let decides = proxy.without_credential();
    let mut custom = reqwest::Proxy::custom(move |url| {
        (url.scheme() == "https" && decides.tunnels(url.as_str())).then(|| target.clone())
    });
    if let Some(value) = proxy.authorization() {
        // `reqwest` keeps its own copy of the value, which this crate cannot wipe
        // (SEC-secrets-wiped-client-copies-locked §4). A 407 to it reaches the caller as
        // `hyper-util`'s tunnel error, whose `Display` is "proxy authorization required":
        // `hivevm-opamp`'s `connection::unreached` finds the refusal by that text alone, and its
        // test `a_proxy_that_refuses_the_credential_fails_the_attempt_saying_so` breaks if it
        // changes.
        let mut value =
            reqwest::header::HeaderValue::from_str(value).map_err(|_| HttpsError::Credential)?;
        value.set_sensitive(true);
        custom = custom.custom_http_auth(value);
    }
    Ok(builder.proxy(custom))
}

/// [`builder`], built.
///
/// # Errors
/// Returns an error when the CA, the identity or the proxy's credential cannot be used, or the
/// client cannot be built.
pub fn client(
    tls: &ClientTls,
    timeouts: Timeouts,
    proxy: Option<&Proxy>,
) -> Result<reqwest::Client, HttpsError> {
    builder(tls, timeouts, proxy)?
        .build()
        .map_err(HttpsError::Build)
}

#[cfg(test)]
mod tests {
    use std::io::{Read as _, Write as _};
    use std::net::SocketAddr;
    use std::time::Duration;

    use super::*;
    use crate::client::connect_proxy::{Answer, RecordingProxy};

    /// The bound a test waits on, which only a defect reaches.
    // timed: a hang's bound, which only a defect reaches here
    const HANG: Duration = Duration::from_secs(20);

    /// An HTTPS server on `127.0.0.1`, for `localhost` and `127.0.0.1`, that answers every request
    /// `ok`, and the `ClientTls` that trusts it.
    fn https_server() -> (SocketAddr, ClientTls) {
        hivevm_tls::install_ring_provider();
        let key = rcgen::KeyPair::generate().expect("key");
        let cert =
            rcgen::CertificateParams::new(vec!["localhost".to_string(), "127.0.0.1".to_string()])
                .expect("params")
                .self_signed(&key)
                .expect("certificate");
        let config = std::sync::Arc::new(
            hivevm_tls::server_builder()
                .with_no_client_auth()
                .with_single_cert(
                    hivevm_tls::certificates(cert.pem().as_bytes()).expect("certificate"),
                    hivevm_tls::private_key(key.serialize_pem().as_bytes()).expect("key"),
                )
                .expect("server configuration"),
        );
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let address = listener.local_addr().expect("addr");
        std::thread::spawn(move || {
            for tcp in listener.incoming() {
                let Ok(tcp) = tcp else { return };
                let config = std::sync::Arc::clone(&config);
                std::thread::spawn(move || {
                    let connection = rustls::ServerConnection::new(config).expect("tls");
                    let mut stream = rustls::StreamOwned::new(connection, tcp);
                    let mut head = Vec::new();
                    let mut byte = [0u8; 1];
                    while !head.ends_with(b"\r\n\r\n") {
                        match stream.read(&mut byte) {
                            Ok(1) => head.push(byte[0]),
                            _ => return,
                        }
                    }
                    let _ = stream.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                    );
                    let _ = stream.flush();
                    stream.conn.send_close_notify();
                    let _ = stream.flush();
                });
            }
        });
        let tls = ClientTls {
            ca_pem: Some(cert.pem().into_bytes()),
            identity: None,
            exempt: false,
        };
        (address, tls)
    }

    /// A plaintext HTTP server on `127.0.0.1` that answers every request `ok`.
    async fn plain_server() -> SocketAddr {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let address = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
            while let Ok((mut stream, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut head = Vec::new();
                    let mut buffer = [0u8; 1024];
                    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                        match stream.read(&mut buffer).await {
                            Ok(0) | Err(_) => return,
                            Ok(read) => head.extend_from_slice(&buffer[..read]),
                        }
                    }
                    let _ = stream
                        .write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                        )
                        .await;
                });
            }
        });
        address
    }

    async fn get(client: &reqwest::Client, url: &str) -> Result<String, String> {
        let sent = tokio::time::timeout(HANG, async {
            client
                .get(url)
                .send()
                .await?
                .error_for_status()?
                .text()
                .await
        })
        .await
        .map_err(|_| format!("{url} hung"))?;
        sent.map_err(|e| {
            let mut message = e.to_string();
            let mut source = std::error::Error::source(&e);
            while let Some(cause) = source {
                message.push_str(&format!(": {cause}"));
                source = cause.source();
            }
            message
        })
    }

    fn total() -> Timeouts {
        // timed: the request's bound, which only a defect reaches here
        Timeouts::Total(Duration::from_secs(10))
    }

    /// An `https://` request goes through the proxy as a `CONNECT` tunnel for the URL's host as
    /// written, TLS inside it names and verifies the endpoint, and with Basic the `CONNECT`
    /// carries the credential (CLT-proxy-tunnel-in-fleet-transport §2, §5, §7, §9).
    /// Verifies: CLT-proxy-tunnel-in-fleet-transport
    #[tokio::test]
    async fn an_https_request_goes_through_the_proxy_with_its_credential() {
        let (address, tls) = https_server();
        let url = format!("https://localhost:{}/v1/x", address.port());
        let recording = RecordingProxy::start(Answer::Tunnel).await;
        let proxy = Proxy::parse(&recording.url()).expect("proxy");
        let plain = client(&tls, total(), Some(&proxy)).expect("client");
        assert_eq!(get(&plain, &url).await.as_deref(), Ok("ok"));
        let basic = proxy.with_basic("fleet", "s3cret").expect("basic");
        let with_basic = client(&tls, total(), Some(&basic)).expect("client");
        assert_eq!(get(&with_basic, &url).await.as_deref(), Ok("ok"));
        let target = format!("localhost:{}", address.port());
        assert_eq!(recording.targets(), vec![target.clone(), target]);
        assert_eq!(
            recording.authorizations(),
            vec![None, Some("Basic ZmxlZXQ6czNjcmV0".to_string())]
        );
    }

    /// A host the no-proxy list names, a loopback IP literal, and a plaintext URL on the loopback
    /// never reach the proxy (CLT-proxy-tunnel-in-fleet-transport §3, §4).
    /// Verifies: CLT-proxy-tunnel-in-fleet-transport
    #[tokio::test]
    async fn the_list_the_loopback_and_plaintext_never_reach_the_proxy() {
        let (address, tls) = https_server();
        let recording = RecordingProxy::start(Answer::Tunnel).await;
        let proxy = Proxy::parse(&recording.url())
            .expect("proxy")
            .bypassing(["localhost"])
            .expect("the list");
        let client = client(&tls, total(), Some(&proxy)).expect("client");
        let port = address.port();
        for url in [
            format!("https://localhost:{port}/x"),
            format!("https://127.0.0.1:{port}/x"),
        ] {
            assert_eq!(get(&client, &url).await.as_deref(), Ok("ok"), "{url}");
        }
        let plain = plain_server().await;
        let unlisted = Proxy::parse(&recording.url()).expect("proxy");
        let through = super::client(&tls, total(), Some(&unlisted)).expect("client");
        let url = format!("http://127.0.0.1:{}/x", plain.port());
        assert_eq!(get(&through, &url).await.as_deref(), Ok("ok"));
        assert!(
            recording.targets().is_empty(),
            "the proxy saw {:?}",
            recording.targets()
        );
    }

    /// A 407 fails the request; with a credential sent, it is the proxy's refusal of it
    /// (CLT-proxy-tunnel-in-fleet-transport §5, §7).
    /// Verifies: CLT-proxy-tunnel-in-fleet-transport
    #[tokio::test]
    async fn a_407_fails_the_request() {
        let (address, tls) = https_server();
        let recording = RecordingProxy::start(Answer::Raw(
            b"HTTP/1.1 407 Proxy Authentication Required\r\n\r\n".to_vec(),
        ))
        .await;
        let proxy = Proxy::parse(&recording.url())
            .expect("proxy")
            .with_basic("fleet", "wrong")
            .expect("basic");
        let client = client(&tls, total(), Some(&proxy)).expect("client");
        let error = get(&client, &format!("https://localhost:{}/x", address.port()))
            .await
            .expect_err("refused");
        assert!(error.contains("proxy authorization required"), "{error}");
        assert_eq!(
            recording.authorizations(),
            vec![Some("Basic ZmxlZXQ6d3Jvbmc=".to_string())]
        );
    }

    /// A proxy that never answers the `CONNECT` fails the request within the client's bound on
    /// connecting (CLT-proxy-tunnel-in-fleet-transport §6).
    /// Verifies: CLT-proxy-tunnel-in-fleet-transport
    #[tokio::test]
    async fn a_silent_proxy_fails_within_the_bound_on_connecting() {
        let (address, tls) = https_server();
        let recording = RecordingProxy::start(Answer::Silent).await;
        let proxy = Proxy::parse(&recording.url()).expect("proxy");
        // timed: the bound on connecting under test, and a read bound no request reaches
        let connect = Duration::from_millis(500);
        let timeouts = Timeouts::PerOperation {
            connect,
            // timed: a read bound past the connect bound, which the request never reaches
            read: Duration::from_secs(30),
        };
        let client = client(&tls, timeouts, Some(&proxy)).expect("client");
        let started = std::time::Instant::now();
        let error = get(&client, &format!("https://localhost:{}/x", address.port()))
            .await
            .expect_err("the proxy never answers");
        let took = started.elapsed();
        assert!(took >= connect, "failed after {took:?}: {error}");
        // timed: the slack of a loaded runner past the bound under test
        assert!(
            took < connect + Duration::from_millis(2500),
            "{took:?}: {error}"
        );
    }

    /// Without a proxy, a client is built with `reqwest`'s proxies off and reaches the server
    /// directly (CLT-proxy-tunnel-in-fleet-transport §8).
    /// Verifies: CLT-proxy-tunnel-in-fleet-transport
    #[tokio::test]
    async fn without_a_proxy_the_client_connects_directly() {
        let (address, tls) = https_server();
        let client = client(&tls, total(), None).expect("client");
        let url = format!("https://localhost:{}/x", address.port());
        assert_eq!(get(&client, &url).await.as_deref(), Ok("ok"));
    }
}
