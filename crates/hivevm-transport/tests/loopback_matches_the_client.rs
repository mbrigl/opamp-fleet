//! The host the loopback rule reads is the host the client connects to: `host_of` is set against
//! the URL parsers the clients connect with, reqwest's (WHATWG) and `http::Uri`, which the
//! WebSocket driver and the OTLP exporter take, over URLs that split by hand and by them
//! differently.

use hivevm_transport::loopback::{check_url, host_of};

/// Every URL the rule accepts as plaintext names the same loopback host to each client's parser
/// (specification Q-1), and every URL whose host the rule reads as a loopback IP, the host that
/// never goes through a proxy, is one the client connects to on the loopback too
/// (CLT-proxy-tunnel-in-fleet-transport §3).
/// Verifies: SEC-connection-settings-never-plaintext, CLT-proxy-tunnel-in-fleet-transport, Q-1
#[test]
fn the_loopback_rule_reads_the_host_the_client_connects_to() {
    let urls = [
        "http://127.0.0.1/x",
        "ws://127.0.0.1:4320/v1/opamp",
        "http://[::1]:4318/v1/metrics",
        "http://user:pw@127.0.0.1/x",
        "http://evil.example\\@127.0.0.1/",
        "https://evil.example\\@127.0.0.1/x",
        "ws://evil.example\\@127.0.0.1/",
        "http://evil.example\\@[::1]/",
        "http://evil.example?@127.0.0.1/",
        "http://evil.example#@127.0.0.1/",
        "http://evil.example/@127.0.0.1/",
        "http://a@b@127.0.0.1/",
        "http://127.0.0.1\\.evil.example/",
        "http://127.0.0.1\t.evil.example/",
        "http://127.0.0.1\n@evil.example/",
        "http://127.0.0.%31/",
        "http://0x7f.0.0.1/",
        "http://2130706433/",
    ];
    for url in urls {
        let parsed = reqwest::Url::parse(url).ok();
        let client_host = parsed
            .as_ref()
            .and_then(|parsed| parsed.host_str())
            .map(|host| {
                host.trim_start_matches('[')
                    .trim_end_matches(']')
                    .to_string()
            });
        if host_of(url)
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
        {
            let on_loopback = client_host
                .as_deref()
                .and_then(|host| host.parse::<std::net::IpAddr>().ok())
                .is_some_and(|ip| ip.is_loopback());
            assert!(
                on_loopback,
                "{url}: read as the loopback, the client connects to {client_host:?}"
            );
        }
        #[cfg(feature = "client")]
        if hivevm_transport::loopback::is_plaintext(url) && check_url(url).is_ok() {
            if let Ok(uri) = url.parse::<tokio_tungstenite::tungstenite::http::Uri>() {
                let host = uri
                    .host()
                    .map(|host| host.trim_start_matches('[').trim_end_matches(']'));
                assert!(
                    matches!(host, Some("127.0.0.1" | "::1")),
                    "{url} was accepted, and http::Uri reads {host:?}"
                );
            }
        }
        if hivevm_transport::loopback::is_plaintext(url) && check_url(url).is_ok() {
            let client_host =
                client_host.unwrap_or_else(|| panic!("{url}: the client reads no host"));
            assert!(
                client_host == "127.0.0.1" || client_host == "::1",
                "{url} was accepted, and the client connects to {client_host}"
            );
            assert_eq!(host_of(url), client_host, "{url}");
        }
    }
}
