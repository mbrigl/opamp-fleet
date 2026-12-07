//! The one HTTP proxy a client reaches off the loopback through, and the one decision of which
//! connections go through it (CLT-proxy-tunnel-in-fleet-transport §1, §3, §9).
//!
//! [`Proxy::parse`] holds the grammar of a proxy URL, `http://<host>:<port>`, and
//! [`Proxy::tunnels`] decides, for a URL, whether a connection to it goes through the proxy: a
//! host that is a loopback IP literal never does. It is built behind the `client` feature
//! (DEV-nine-crates-transport-apart §29), with the `CONNECT` exchange a WebSocket opens its tunnel
//! with; this module itself reads text with the standard library alone.

use std::net::{IpAddr, Ipv6Addr};

/// One HTTP proxy, reached by `CONNECT` (CLT-proxy-tunnel-in-fleet-transport §5).
#[derive(Clone, PartialEq, Eq)]
pub struct Proxy {
    /// The host as the URL writes it, an IPv6 literal without its brackets.
    host: String,
    port: u16,
}

impl Proxy {
    /// Reads a proxy URL of the form `http://<host>:<port>`, with an optional `/` after the port
    /// (CLT-proxy-tunnel-in-fleet-transport §1). The host is a name or an IP literal, an IPv6
    /// literal in brackets, and the port is explicit.
    ///
    /// # Errors
    /// Returns a sentence naming what the URL breaks: another scheme, `https://` and `socks5://`
    /// included, user information, a path, a query, a fragment, a missing or invalid port, or a
    /// missing or invalid host.
    pub fn parse(url: &str) -> Result<Proxy, String> {
        let rest = url
            .get(..7)
            .filter(|scheme| scheme.eq_ignore_ascii_case("http://"))
            .map(|_| &url[7..]);
        let Some(rest) = rest else {
            return Err(match url.split_once("://") {
                Some((scheme, _)) => format!(
                    "{url}: a proxy is reached over http:// alone, not {scheme}:// — write \
                     http://<host>:<port>"
                ),
                None => format!("{url} is no URL — write http://<host>:<port>"),
            });
        };
        if url.contains('?') {
            return Err(format!("{url}: a proxy URL takes no query"));
        }
        if url.contains('#') {
            return Err(format!("{url}: a proxy URL takes no fragment"));
        }
        let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
        if !path.is_empty() && path != "/" {
            return Err(format!("{url}: a proxy URL takes no path"));
        }
        if authority.contains('@') {
            return Err(format!(
                "{url}: a proxy URL takes no user information — no credential rides in it"
            ));
        }
        let (host, port) = match authority.strip_prefix('[') {
            Some(v6) => {
                let (host, port) = v6
                    .split_once(']')
                    .ok_or_else(|| format!("{url}: the IPv6 literal has no closing bracket"))?;
                host.parse::<Ipv6Addr>()
                    .map_err(|_| format!("{url}: {host} is no IPv6 address"))?;
                (host, port.strip_prefix(':'))
            }
            None => match authority.rsplit_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (authority, None),
            },
        };
        let port = port.ok_or_else(|| format!("{url}: a proxy URL names its port"))?;
        let port = port
            .parse::<u16>()
            .ok()
            .filter(|port| *port != 0)
            .filter(|_| port.bytes().all(|b| b.is_ascii_digit()) && !port.starts_with('0'))
            .ok_or_else(|| format!("{url}: {port:?} is no port"))?;
        // A name of labels of ASCII letters, digits and inner hyphens, or an IPv4 literal: no
        // empty label, and no label that starts or ends with a hyphen.
        let name = |host: &str| {
            host.split('.').all(|label| {
                !label.is_empty()
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
        };
        if !authority.starts_with('[') && !name(host) {
            return Err(format!("{url}: {host:?} is no host name or IPv4 address"));
        }
        Ok(Proxy {
            host: host.to_string(),
            port,
        })
    }

    /// The proxy's host as its URL writes it, an IPv6 literal without its brackets.
    #[must_use]
    pub fn host(&self) -> &str {
        &self.host
    }

    /// The proxy's port.
    #[must_use]
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Whether a connection to `url` goes through this proxy: the one decision every transport of
    /// a client takes (CLT-proxy-tunnel-in-fleet-transport §9). A host that is a loopback IP
    /// literal, in `127.0.0.0/8` or `::1`, never does (§3); every other host does, a host name
    /// included, `localhost` too. No name is resolved to decide.
    #[must_use]
    pub fn tunnels(&self, url: &str) -> bool {
        !matches!(
            crate::loopback::host_of(url).parse::<IpAddr>(),
            Ok(ip) if ip.is_loopback()
        )
    }
}

impl std::fmt::Display for Proxy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.host.contains(':') {
            write!(f, "http://[{}]:{}", self.host, self.port)
        } else {
            write!(f, "http://{}:{}", self.host, self.port)
        }
    }
}

impl std::fmt::Debug for Proxy {
    /// The URL alone: whatever a proxy comes to carry beside it stays out of a `Debug`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Proxy")
            .field("url", &self.to_string())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Verifies: CLT-proxy-tunnel-in-fleet-transport
    #[test]
    fn a_proxy_url_names_an_http_host_and_its_port() {
        for (url, host, port, shown) in [
            (
                "http://proxy.corp:3128",
                "proxy.corp",
                3128,
                "http://proxy.corp:3128",
            ),
            (
                "http://proxy.corp:3128/",
                "proxy.corp",
                3128,
                "http://proxy.corp:3128",
            ),
            (
                "http://10.0.0.1:8080",
                "10.0.0.1",
                8080,
                "http://10.0.0.1:8080",
            ),
            (
                "http://[fd00::1]:3128",
                "fd00::1",
                3128,
                "http://[fd00::1]:3128",
            ),
            (
                "http://127.0.0.1:3128",
                "127.0.0.1",
                3128,
                "http://127.0.0.1:3128",
            ),
            (
                "HTTP://Proxy.Corp:3128",
                "Proxy.Corp",
                3128,
                "http://Proxy.Corp:3128",
            ),
        ] {
            let proxy = Proxy::parse(url).unwrap_or_else(|e| panic!("{url}: {e}"));
            assert_eq!(proxy.host(), host, "{url}");
            assert_eq!(proxy.port(), port, "{url}");
            assert_eq!(proxy.to_string(), shown, "{url}");
        }
    }

    /// Verifies: CLT-proxy-tunnel-in-fleet-transport
    #[test]
    fn a_proxy_url_of_another_form_is_refused_naming_what_it_breaks() {
        for (url, names) in [
            ("https://proxy.corp:3128", "https://"),
            ("socks5://proxy.corp:1080", "socks5://"),
            ("proxy.corp:3128", "no URL"),
            ("http://user:pw@proxy.corp:3128", "user information"),
            ("http://user@proxy.corp:3128", "user information"),
            ("http://proxy.corp:3128/path", "path"),
            ("http://proxy.corp:3128?a=b", "query"),
            ("http://proxy.corp:3128/#top", "fragment"),
            ("http://proxy.corp", "port"),
            ("http://proxy.corp:", "port"),
            ("http://proxy.corp:0", "port"),
            ("http://proxy.corp:+80", "port"),
            ("http://proxy.corp:65536", "port"),
            ("http://[fd00::1]", "port"),
            ("http://[fd00::1:3128", "bracket"),
            ("http://[proxy.corp]:3128", "IPv6"),
            ("http://:3128", "host"),
            ("http://fd00::1:3128", "host"),
            ("http://pröxy.corp:3128", "host"),
            ("http://..:3128", "host"),
            ("http://-:3128", "host"),
            ("http://a..b:3128", "host"),
            ("http://proxy.corp.:3128", "host"),
            ("http://-proxy.corp:3128", "host"),
            ("http://proxy.corp:03128", "port"),
            ("http://proxy.corp:0080", "port"),
        ] {
            let error = Proxy::parse(url).expect_err(url);
            assert!(error.contains(names), "{url}: {error}");
        }
    }

    /// A loopback IP literal never goes through the proxy; every other host does, a name too.
    /// Verifies: CLT-proxy-tunnel-in-fleet-transport
    #[test]
    fn only_a_loopback_ip_literal_is_connected_to_directly() {
        let proxy = Proxy::parse("http://proxy.corp:3128").expect("proxy");
        for url in [
            "ws://127.0.0.1:4320/v1/opamp",
            "ws://127.0.0.7:4320/v1/opamp",
            "wss://[::1]:4320/v1/opamp",
            "https://127.0.0.1/v1/opamp",
        ] {
            assert!(!proxy.tunnels(url), "{url} went through the proxy");
        }
        for url in [
            "wss://fleet.example.com/v1/opamp",
            "wss://localhost:4320/v1/opamp",
            "wss://10.0.0.1/v1/opamp",
            "wss://[fd00::1]:4320/v1/opamp",
            "https://127.0.0.1.evil.example/v1/opamp",
        ] {
            assert!(proxy.tunnels(url), "{url} went directly");
        }
    }

    #[test]
    fn the_debug_form_shows_the_url() {
        let proxy = Proxy::parse("http://proxy.corp:3128").expect("proxy");
        assert!(format!("{proxy:?}").contains("http://proxy.corp:3128"));
    }
}
