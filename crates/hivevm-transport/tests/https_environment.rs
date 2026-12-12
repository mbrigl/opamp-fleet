//! No HTTPS client reads a proxy from the environment (CLT-proxy-tunnel-in-fleet-transport §8).
//!
//! A binary of its own: the environment belongs to the whole process, so its one test sets
//! `ALL_PROXY`, `HTTPS_PROXY` and `HTTP_PROXY`, in both cases, before it builds a client.

use std::io::{Read as _, Write as _};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use hivevm_tls::client::{ClientTls, Timeouts};
use hivevm_transport::proxy::Proxy;

/// A listener that counts the connections it accepts and answers none.
async fn recording_listener() -> (SocketAddr, Arc<AtomicUsize>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let address = listener.local_addr().expect("addr");
    let accepted = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&accepted);
    tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((stream, _)) = listener.accept().await {
            counted.fetch_add(1, Ordering::SeqCst);
            held.push(stream);
        }
    });
    (address, accepted)
}

/// An HTTPS server on `127.0.0.1` for `localhost` that answers every request `ok`, and the
/// `ClientTls` that trusts it.
fn https_server() -> (SocketAddr, ClientTls) {
    hivevm_tls::install_ring_provider();
    let key = rcgen::KeyPair::generate().expect("key");
    let cert = rcgen::CertificateParams::new(vec!["localhost".to_string()])
        .expect("params")
        .self_signed(&key)
        .expect("certificate");
    let config = Arc::new(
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
            let config = Arc::clone(&config);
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
fn plain_server() -> SocketAddr {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let address = listener.local_addr().expect("addr");
    std::thread::spawn(move || {
        for tcp in listener.incoming() {
            let Ok(mut tcp) = tcp else { return };
            std::thread::spawn(move || {
                let mut head = Vec::new();
                let mut byte = [0u8; 1];
                while !head.ends_with(b"\r\n\r\n") {
                    match tcp.read(&mut byte) {
                        Ok(1) => head.push(byte[0]),
                        _ => return,
                    }
                }
                let _ = tcp.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                );
            });
        }
    });
    address
}

async fn get(client: &reqwest::Client, url: &str) -> String {
    // timed: a hang's bound, which only a defect reaches here
    tokio::time::timeout(Duration::from_secs(20), async {
        client
            .get(url)
            .send()
            .await?
            .error_for_status()?
            .text()
            .await
    })
    .await
    .unwrap_or_else(|_| panic!("{url} hung"))
    .unwrap_or_else(|e| panic!("{url}: {e}"))
}

/// With every proxy variable naming a recording listener, in either case, no HTTPS client built
/// by `hivevm-tls` or by `hivevm-transport`, with a proxy or without, contacts it; each reaches its
/// server directly or through the proxy it was given (CLT-proxy-tunnel-in-fleet-transport §8).
/// Verifies: CLT-proxy-tunnel-in-fleet-transport
#[tokio::test]
async fn no_client_reads_a_proxy_from_the_environment() {
    let (listener, accepted) = recording_listener().await;
    let url = format!("http://{listener}");
    for name in ["ALL_PROXY", "HTTPS_PROXY", "HTTP_PROXY"] {
        std::env::set_var(name, &url);
        std::env::set_var(name.to_ascii_lowercase(), &url);
    }
    std::env::remove_var("NO_PROXY");
    std::env::remove_var("no_proxy");

    let (address, tls) = https_server();
    let secure = format!("https://localhost:{}/x", address.port());
    let plain = format!("http://127.0.0.1:{}/x", plain_server().port());
    // timed: the request's bound, which only a defect reaches here
    let timeouts = Timeouts::Total(Duration::from_secs(10));
    // A proxy of `[proxy]` that the endpoint does not go through: on the list.
    let listed = Proxy::parse("http://127.0.0.1:9")
        .expect("proxy")
        .bypassing(["localhost"])
        .expect("the list");
    let clients = [
        ("hivevm-tls", tls.https_client(timeouts).expect("client")),
        (
            "hivevm-transport without a proxy",
            hivevm_transport::client::https::client(&tls, timeouts, None).expect("client"),
        ),
        (
            "hivevm-transport with a proxy it bypasses",
            hivevm_transport::client::https::client(&tls, timeouts, Some(&listed)).expect("client"),
        ),
    ];
    for (built_by, client) in &clients {
        assert_eq!(get(client, &secure).await, "ok", "{built_by}: {secure}");
        assert_eq!(get(client, &plain).await, "ok", "{built_by}: {plain}");
    }
    assert_eq!(
        accepted.load(Ordering::SeqCst),
        0,
        "a client went to the proxy of the environment"
    );
}
