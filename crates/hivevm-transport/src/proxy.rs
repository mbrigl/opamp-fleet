//! The one HTTP proxy a client reaches off the loopback through, and the one decision of which
//! connections go through it.
//!
//! [`Proxy::parse`] holds the grammar of a proxy URL, `http://<host>:<port>`, [`Proxy::bypassing`]
//! the grammar of the no-proxy list, and [`Proxy::with_basic`] the one credential a proxy on the
//! loopback may take. [`Proxy::tunnels`] decides, for a URL, whether a connection to it goes
//! through the proxy: a host that is a loopback IP literal never does, nor one the no-proxy list
//! names. It is built behind the `client` feature, with the `CONNECT` exchange a WebSocket opens
//! its tunnel with and the HTTPS clients of [`crate::client::https`].

// CLT-proxy-tunnel-in-fleet-transport §1, §3, §9; DEV-communication-libraries-count-senders §11.

use std::net::{IpAddr, Ipv6Addr};

use zeroize::Zeroizing;

/// Why a proxy URL, an entry of its no-proxy list, or its credential is refused. Each message
/// names what is wrong and never holds a password.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ProxyError {
    /// The URL's scheme is not `http`.
    #[error("{url}: a proxy is reached over http:// alone, not {scheme}:// — write http://<host>:<port>")]
    Scheme {
        /// The URL refused.
        url: String,
        /// The scheme it names.
        scheme: String,
    },
    /// The text has no scheme at all.
    #[error("{url} is no URL — write http://<host>:<port>")]
    NoUrl {
        /// The text refused.
        url: String,
    },
    /// The URL carries a query.
    #[error("{url}: a proxy URL takes no query")]
    Query {
        /// The URL refused.
        url: String,
    },
    /// The URL carries a fragment.
    #[error("{url}: a proxy URL takes no fragment")]
    Fragment {
        /// The URL refused.
        url: String,
    },
    /// The URL carries a path other than `/`.
    #[error("{url}: a proxy URL takes no path")]
    Path {
        /// The URL refused.
        url: String,
    },
    /// The URL carries user information.
    #[error("{url}: a proxy URL takes no user information — no credential rides in it")]
    UserInfo {
        /// The URL refused.
        url: String,
    },
    /// An IPv6 literal without its closing bracket.
    #[error("{url}: the IPv6 literal has no closing bracket")]
    UnclosedBracket {
        /// The URL refused.
        url: String,
    },
    /// A bracketed host that is no IPv6 address.
    #[error("{url}: {host} is no IPv6 address")]
    Ipv6 {
        /// The URL refused.
        url: String,
        /// The host between the brackets.
        host: String,
    },
    /// The URL names no port.
    #[error("{url}: a proxy URL names its port")]
    NoPort {
        /// The URL refused.
        url: String,
    },
    /// The port is not a number from 1 to 65535 without a leading zero.
    #[error("{url}: {port:?} is no port")]
    Port {
        /// The URL refused.
        url: String,
        /// The port as written.
        port: String,
    },
    /// The host is no host name or IPv4 address.
    #[error("{url}: {host:?} is no host name or IPv4 address")]
    Host {
        /// The URL refused.
        url: String,
        /// The host as written.
        host: String,
    },
    /// An entry of the no-proxy list is refused.
    #[error("{entry:?}: {fault}")]
    NoProxyEntry {
        /// The entry as written.
        entry: String,
        /// What it breaks.
        fault: NoProxyFault,
    },
    /// A credential for a proxy whose host is no loopback IP literal.
    #[error(
        "a credential goes only to a proxy on a loopback IP literal, 127.0.0.0/8 or ::1, and \
         {proxy} is none: reach a proxy that demands authentication through a relay on the \
         loopback"
    )]
    CredentialOffLoopback {
        /// The proxy, as its URL.
        proxy: String,
    },
    /// The username is empty.
    #[error("the username is empty")]
    EmptyUsername,
    /// The username holds a `:`.
    #[error("the username holds a ':', which Basic cannot carry")]
    UsernameColon,
    /// The username holds a control character.
    #[error("the username holds a control character")]
    UsernameControl,
    /// The password holds a control character.
    #[error("the password holds a control character")]
    PasswordControl,
}

/// What an entry of the no-proxy list breaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum NoProxyFault {
    /// The entry is empty.
    #[error("an empty entry names no host")]
    Empty,
    /// The entry holds a character outside ASCII.
    #[error("an entry is ASCII alone — write a name in its xn-- form")]
    NotAscii,
    /// The entry holds brackets.
    #[error("an entry takes no brackets — write an IPv6 address bare")]
    Brackets,
    /// The entry holds a wildcard.
    #[error("an entry takes no wildcard — write a suffix as .example.com")]
    Wildcard,
    /// The entry ends with a dot.
    #[error("an entry takes no trailing dot")]
    TrailingDot,
    /// A network whose address part is no IP address.
    #[error("a network is an IP address and a prefix length")]
    NetworkAddress,
    /// A network whose prefix length is out of range.
    #[error("the prefix length is 0 to {width}")]
    PrefixLength {
        /// The width of the address, 32 or 128.
        width: u8,
    },
    /// A network with bits set past its prefix.
    #[error("the network has bits set past its prefix")]
    HostBits,
    /// The entry carries a port.
    #[error("an entry takes no port")]
    Port,
    /// The entry is none of the four forms.
    #[error("an entry is a host name, a suffix, an IP address or a network")]
    Form,
}

/// One HTTP proxy, reached by `CONNECT`, with the hosts a client connects to directly and the
/// `Proxy-Authorization` value of Basic.
// CLT-proxy-tunnel-in-fleet-transport §5; §4; §7.
#[derive(Clone, PartialEq, Eq)]
pub struct Proxy {
    /// The host as the URL writes it, an IPv6 literal without its brackets.
    host: String,
    port: u16,
    /// The no-proxy list, in its order.
    bypass: Vec<Bypass>,
    /// `Basic <base64 of username:password>`, wiped when it is dropped.
    // §7.
    authorization: Option<Zeroizing<String>>,
}

/// One entry of the no-proxy list.
// CLT-proxy-tunnel-in-fleet-transport §4.
#[derive(Clone, PartialEq, Eq)]
enum Bypass {
    /// A host name, matched alone, ASCII case-insensitive.
    Name(String),
    /// A suffix with its leading dot, matching every host name that ends with it.
    Suffix(String),
    /// An address, matching a host that is that address.
    Address(IpAddr),
    /// A network, matching a host that is an address inside it.
    Network(IpAddr, u8),
}

impl Bypass {
    /// Reads one entry, or what it breaks.
    fn parse(entry: &str) -> Result<Bypass, ProxyError> {
        let refuse = |fault: NoProxyFault| {
            Err::<Bypass, _>(ProxyError::NoProxyEntry {
                entry: entry.to_owned(),
                fault,
            })
        };
        if entry.is_empty() {
            return refuse(NoProxyFault::Empty);
        }
        if !entry.is_ascii() {
            return refuse(NoProxyFault::NotAscii);
        }
        if entry.contains(['[', ']']) {
            return refuse(NoProxyFault::Brackets);
        }
        if entry.contains('*') {
            return refuse(NoProxyFault::Wildcard);
        }
        if entry.ends_with('.') {
            return refuse(NoProxyFault::TrailingDot);
        }
        if let Some((address, prefix)) = entry.split_once('/') {
            let Ok(address) = address.parse::<IpAddr>() else {
                return refuse(NoProxyFault::NetworkAddress);
            };
            let width = if address.is_ipv4() { 32 } else { 128 };
            let prefix = prefix
                .parse::<u8>()
                .ok()
                .filter(|p| *p <= width)
                .filter(|_| prefix.bytes().all(|b| b.is_ascii_digit()))
                .ok_or_else(|| ProxyError::NoProxyEntry {
                    entry: entry.to_owned(),
                    fault: NoProxyFault::PrefixLength { width },
                })?;
            if bits(address) & !mask(width, prefix) != 0 {
                return refuse(NoProxyFault::HostBits);
            }
            return Ok(Bypass::Network(address, prefix));
        }
        if let Ok(address) = entry.parse::<IpAddr>() {
            return Ok(Bypass::Address(address));
        }
        if entry.contains(':') {
            return refuse(NoProxyFault::Port);
        }
        let (suffix, name) = match entry.strip_prefix('.') {
            Some(name) => (true, name),
            None => (false, entry),
        };
        if !is_name(name) {
            return refuse(NoProxyFault::Form);
        }
        let name = entry.to_ascii_lowercase();
        Ok(if suffix {
            Bypass::Suffix(name)
        } else {
            Bypass::Name(name)
        })
    }

    /// Whether the entry names `host`, as the URL writes it, without its brackets.
    fn matches(&self, host: &str) -> bool {
        let address = host.parse::<IpAddr>().ok();
        match self {
            Bypass::Name(name) => host.eq_ignore_ascii_case(name),
            Bypass::Suffix(suffix) => {
                address.is_none()
                    && host.len() > suffix.len()
                    && host.is_char_boundary(host.len() - suffix.len())
                    && host[host.len() - suffix.len()..].eq_ignore_ascii_case(suffix)
            }
            Bypass::Address(entry) => address == Some(*entry),
            Bypass::Network(network, prefix) => address.is_some_and(|address| {
                let width = if network.is_ipv4() { 32 } else { 128 };
                address.is_ipv4() == network.is_ipv4()
                    && bits(address) & mask(width, *prefix) == bits(*network)
            }),
        }
    }
}

impl std::fmt::Debug for Bypass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Bypass::Name(name) | Bypass::Suffix(name) => f.write_str(name),
            Bypass::Address(address) => write!(f, "{address}"),
            Bypass::Network(network, prefix) => write!(f, "{network}/{prefix}"),
        }
    }
}

/// An address as the bits of its width, right-aligned.
fn bits(address: IpAddr) -> u128 {
    match address {
        IpAddr::V4(v4) => u128::from(u32::from(v4)),
        IpAddr::V6(v6) => u128::from(v6),
    }
}

/// The mask of `prefix` leading bits in an address of `width` bits, right-aligned.
fn mask(width: u8, prefix: u8) -> u128 {
    let all = if width == 128 {
        u128::MAX
    } else {
        (1u128 << width) - 1
    };
    if prefix == 0 {
        0
    } else {
        all & !((1u128 << (width - prefix)) - 1)
    }
}

/// A name of labels of ASCII letters, digits and inner hyphens, or an IPv4 literal: no empty
/// label, and no label that starts or ends with a hyphen.
fn is_name(host: &str) -> bool {
    host.split('.').all(|label| {
        !label.is_empty()
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

/// `bytes` in base64 (RFC 4648 §4, with padding), appended to `out`, which has the room.
fn base64_into(bytes: impl Iterator<Item = u8>, out: &mut String) {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut bytes = bytes.peekable();
    while bytes.peek().is_some() {
        let mut group = [0u8; 3];
        let mut taken = 0;
        for slot in &mut group {
            if let Some(byte) = bytes.next() {
                *slot = byte;
                taken += 1;
            }
        }
        let n = (u32::from(group[0]) << 16) | (u32::from(group[1]) << 8) | u32::from(group[2]);
        for i in 0..4 {
            if i <= taken {
                out.push(char::from(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
        group.iter_mut().for_each(|b| *b = 0);
    }
}

impl Proxy {
    /// Reads a proxy URL of the form `http://<host>:<port>`, with an optional `/` after the port.
    /// The host is a name or an IP literal, an IPv6 literal in brackets, and the port is explicit.
    ///
    /// # Errors
    /// Returns a [`ProxyError`] naming what the URL breaks: another scheme, `https://` and
    /// `socks5://` included, user information, a path, a query, a fragment, a missing or invalid
    /// port, or a missing or invalid host.
    // CLT-proxy-tunnel-in-fleet-transport §1.
    pub fn parse(url: &str) -> Result<Proxy, ProxyError> {
        let rest = url
            .get(..7)
            .filter(|scheme| scheme.eq_ignore_ascii_case("http://"))
            .map(|_| &url[7..]);
        let Some(rest) = rest else {
            let url = url.to_owned();
            return Err(match url.split_once("://") {
                Some((scheme, _)) => ProxyError::Scheme {
                    scheme: scheme.to_owned(),
                    url: url.clone(),
                },
                None => ProxyError::NoUrl { url },
            });
        };
        if url.contains('?') {
            return Err(ProxyError::Query {
                url: url.to_owned(),
            });
        }
        if url.contains('#') {
            return Err(ProxyError::Fragment {
                url: url.to_owned(),
            });
        }
        let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
        if !path.is_empty() && path != "/" {
            return Err(ProxyError::Path {
                url: url.to_owned(),
            });
        }
        if authority.contains('@') {
            return Err(ProxyError::UserInfo {
                url: url.to_owned(),
            });
        }
        let (host, port) = match authority.strip_prefix('[') {
            Some(v6) => {
                let (host, port) =
                    v6.split_once(']')
                        .ok_or_else(|| ProxyError::UnclosedBracket {
                            url: url.to_owned(),
                        })?;
                host.parse::<Ipv6Addr>().map_err(|_| ProxyError::Ipv6 {
                    url: url.to_owned(),
                    host: host.to_owned(),
                })?;
                (host, port.strip_prefix(':'))
            }
            None => match authority.rsplit_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (authority, None),
            },
        };
        let port = port.ok_or_else(|| ProxyError::NoPort {
            url: url.to_owned(),
        })?;
        let port = port
            .parse::<u16>()
            .ok()
            .filter(|port| *port != 0)
            .filter(|_| port.bytes().all(|b| b.is_ascii_digit()) && !port.starts_with('0'))
            .ok_or_else(|| ProxyError::Port {
                url: url.to_owned(),
                port: port.to_owned(),
            })?;
        if !authority.starts_with('[') && !is_name(host) {
            return Err(ProxyError::Host {
                url: url.to_owned(),
                host: host.to_owned(),
            });
        }
        Ok(Proxy {
            host: host.to_string(),
            port,
            bypass: Vec::new(),
            authorization: None,
        })
    }

    /// This proxy with the no-proxy list `entries`: the hosts a client connects to directly. An
    /// entry is one of:
    ///
    /// - a host name, such as `fleet.example.com`, which matches that name alone, ASCII
    ///   case-insensitive;
    /// - a suffix that starts with a dot, such as `.corp.example`, which matches every host name
    ///   that ends with it, and not `corp.example` itself;
    /// - an IPv4 or IPv6 address, without brackets, which matches a host that is that address;
    /// - a network in CIDR notation, such as `10.0.0.0/8` or `fd00::/8`, which matches a host that
    ///   is an address inside it.
    ///
    /// A host is matched as the URL writes it; no name is resolved, so a network matches only a
    /// host written as an address. The entries replace any this proxy had.
    ///
    /// # Errors
    /// Returns [`ProxyError::NoProxyEntry`] naming the first entry that is empty, carries a port,
    /// brackets, a wildcard or a trailing dot, holds a character outside ASCII, has a prefix length
    /// out of range or bits set past its prefix, or is none of the four forms.
    // CLT-proxy-tunnel-in-fleet-transport §4.
    pub fn bypassing<I, S>(mut self, entries: I) -> Result<Proxy, ProxyError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        self.bypass = entries
            .into_iter()
            .map(|entry| Bypass::parse(entry.as_ref()))
            .collect::<Result<_, _>>()?;
        Ok(self)
    }

    /// This proxy with Basic authentication: every `CONNECT` carries `Proxy-Authorization: Basic`
    /// of `username` and `password` (RFC 7617). The value is built here, once, and held in a buffer
    /// wiped when it is dropped.
    ///
    /// # Errors
    /// Returns a [`ProxyError`] when the proxy's host is no loopback IP literal, in `127.0.0.0/8`
    /// or `::1`: a credential goes over `http://` to the loopback alone. It also refuses an empty
    /// username, a username with a `:`, and a username or password with a control character; the
    /// error never holds the password.
    // CLT-proxy-tunnel-in-fleet-transport §7; specification Q-1.
    pub fn with_basic(mut self, username: &str, password: &str) -> Result<Proxy, ProxyError> {
        if !matches!(self.host.parse::<IpAddr>(), Ok(ip) if ip.is_loopback()) {
            return Err(ProxyError::CredentialOffLoopback {
                proxy: self.to_string(),
            });
        }
        if username.is_empty() {
            return Err(ProxyError::EmptyUsername);
        }
        if username.contains(':') {
            return Err(ProxyError::UsernameColon);
        }
        if username.chars().any(char::is_control) {
            return Err(ProxyError::UsernameControl);
        }
        if password.chars().any(char::is_control) {
            return Err(ProxyError::PasswordControl);
        }
        let plain = username.len() + 1 + password.len();
        // Sized up front: a reallocation would free a copy of the value unwiped.
        let mut value = Zeroizing::new(String::with_capacity(6 + plain.div_ceil(3) * 4));
        value.push_str("Basic ");
        base64_into(
            username
                .bytes()
                .chain(std::iter::once(b':'))
                .chain(password.bytes()),
            &mut value,
        );
        self.authorization = Some(value);
        Ok(self)
    }

    /// Whether every `CONNECT` to this proxy carries a credential.
    #[must_use]
    pub fn authenticates(&self) -> bool {
        self.authorization.is_some()
    }

    /// This proxy and its no-proxy list without the credential: what a decision needs.
    pub(crate) fn without_credential(&self) -> Proxy {
        Proxy {
            host: self.host.clone(),
            port: self.port,
            bypass: self.bypass.clone(),
            authorization: None,
        }
    }

    /// The `Proxy-Authorization` value, for the tunnel and the HTTPS clients of this crate.
    pub(crate) fn authorization(&self) -> Option<&str> {
        self.authorization.as_deref().map(String::as_str)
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

    /// Whether a connection to `url` goes through this proxy: the one decision every transport of a
    /// client takes. A host that is a loopback IP literal, in `127.0.0.0/8` or `::1`, never does,
    /// nor a host the no-proxy list names; every other host does, a host name included, `localhost`
    /// too. No name is resolved to decide.
    // CLT-proxy-tunnel-in-fleet-transport §9; §3; §4.
    #[must_use]
    pub fn tunnels(&self, url: &str) -> bool {
        let host = crate::loopback::host_of(url);
        !matches!(host.parse::<IpAddr>(), Ok(ip) if ip.is_loopback())
            && !self.bypass.iter().any(|entry| entry.matches(host))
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
    /// The URL, the no-proxy list and whether a credential rides along: never the credential.
    // CLT-proxy-tunnel-in-fleet-transport §7.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Proxy")
            .field("url", &self.to_string())
            .field("no_proxy", &self.bypass)
            .field("authenticates", &self.authenticates())
            .finish()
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
            let error = Proxy::parse(url).expect_err(url).to_string();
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

    fn bypassing(entries: &[&str]) -> Proxy {
        Proxy::parse("http://proxy.corp:3128")
            .expect("proxy")
            .bypassing(entries)
            .expect("the list")
    }

    /// An exact name matches itself alone, ASCII case-insensitive, and not its subdomains.
    /// Verifies: CLT-proxy-tunnel-in-fleet-transport
    #[test]
    fn a_name_on_the_list_is_connected_to_directly_and_its_subdomains_are_not() {
        let proxy = bypassing(&["fleet.example.com"]);
        assert!(!proxy.tunnels("wss://fleet.example.com/v1/opamp"));
        assert!(!proxy.tunnels("https://FLEET.Example.com:4320/v1/opamp"));
        assert!(proxy.tunnels("wss://a.fleet.example.com/v1/opamp"));
        assert!(proxy.tunnels("wss://example.com/v1/opamp"));
        assert!(proxy.tunnels("wss://fleet.example.com.evil/v1/opamp"));
    }

    /// A suffix with its dot matches every name below it, and not the name itself.
    /// Verifies: CLT-proxy-tunnel-in-fleet-transport
    #[test]
    fn a_suffix_on_the_list_matches_the_names_below_it_alone() {
        let proxy = bypassing(&[".corp.example"]);
        assert!(!proxy.tunnels("wss://gw.corp.example/v1/opamp"));
        assert!(!proxy.tunnels("https://a.b.CORP.example/x"));
        assert!(proxy.tunnels("wss://corp.example/v1/opamp"));
        assert!(proxy.tunnels("wss://xcorp.example/v1/opamp"));
    }

    /// An address or a network matches a host written as an address inside it; a name is never
    /// resolved, so a name goes through the proxy wherever it resolves.
    /// Verifies: CLT-proxy-tunnel-in-fleet-transport
    #[test]
    fn addresses_and_networks_match_a_host_written_as_an_address_alone() {
        let proxy = bypassing(&["10.0.0.0/8", "fd00::/8", "192.0.2.7"]);
        for url in [
            "wss://10.1.2.3:4320/v1/opamp",
            "https://10.255.255.255/x",
            "wss://[fd12:3456::1]:4320/v1/opamp",
            "https://192.0.2.7/x",
        ] {
            assert!(!proxy.tunnels(url), "{url} went through the proxy");
        }
        for url in [
            "wss://11.0.0.1/v1/opamp",
            "wss://[fe00::1]/v1/opamp",
            "https://192.0.2.8/x",
            // `localhost` resolves to the loopback, and 10.0.0.1.nip.io-like names into the
            // network: a name is matched as written, never resolved.
            "wss://localhost:4320/v1/opamp",
            "wss://ten.example/v1/opamp",
        ] {
            assert!(proxy.tunnels(url), "{url} went directly");
        }
        // A whole width is one address, and a zero-length prefix every address of its family.
        assert!(!bypassing(&["192.0.2.7/32"]).tunnels("wss://192.0.2.7/"));
        assert!(bypassing(&["192.0.2.7/32"]).tunnels("wss://192.0.2.8/"));
        assert!(!bypassing(&["2001:db8::7/128"]).tunnels("wss://[2001:db8::7]/"));
        assert!(bypassing(&["2001:db8::7/128"]).tunnels("wss://[2001:db8::8]/"));
        assert!(!bypassing(&["::/0"]).tunnels("wss://[2001:db8::1]/"));
        assert!(bypassing(&["::/0"]).tunnels("wss://203.0.113.9/"));
        // An IPv4-mapped IPv6 host is an IPv6 address as written: an IPv4 network does not match
        // it, and its own form does.
        assert!(bypassing(&["10.0.0.0/8"]).tunnels("wss://[::ffff:10.0.0.1]/"));
        assert!(!bypassing(&["::ffff:10.0.0.1"]).tunnels("wss://[::ffff:10.0.0.1]/"));
        assert!(!bypassing(&["0.0.0.0/0"]).tunnels("wss://203.0.113.9/"));
        assert!(bypassing(&["0.0.0.0/0"]).tunnels("wss://[2001:db8::1]/"));
        assert!(!bypassing(&["2001:db8::1"]).tunnels("wss://[2001:db8::1]:443/"));
    }

    /// Every entry of another form fails, naming the entry.
    /// Verifies: CLT-proxy-tunnel-in-fleet-transport
    #[test]
    fn an_entry_of_another_form_is_refused_naming_it() {
        for (entry, says) in [
            ("", "empty"),
            ("fleet.example.com:443", "port"),
            ("10.0.0.1:80", "port"),
            ("[fd00::1]", "brackets"),
            ("*.corp.example", "wildcard"),
            ("*", "wildcard"),
            ("fleet.example.com.", "trailing dot"),
            ("flëet.example", "ASCII"),
            ("10.0.0.0/33", "prefix length"),
            ("fd00::/129", "prefix length"),
            ("10.0.0.0/+8", "prefix length"),
            ("10.0.0.1/8", "bits set past"),
            ("fd00::1/8", "bits set past"),
            ("fleet/8", "network"),
            ("fleet example", "host name"),
            ("-fleet.example", "host name"),
            ("..corp", "host name"),
            (".", "trailing dot"),
        ] {
            let error = Proxy::parse("http://proxy.corp:3128")
                .expect("proxy")
                .bypassing(["fine.example", entry])
                .expect_err(entry)
                .to_string();
            assert!(error.contains(&format!("{entry:?}")), "{entry}: {error}");
            assert!(error.contains(says), "{entry}: {error}");
        }
    }

    /// Basic carries `username:password` in base64 (RFC 7617), to a loopback proxy alone, and
    /// no `Debug` shows it.
    /// Verifies: CLT-proxy-tunnel-in-fleet-transport
    #[test]
    fn basic_is_built_once_for_a_loopback_proxy_alone_and_never_shown() {
        for url in [
            "http://127.0.0.1:3128",
            "http://127.0.0.9:3128",
            "http://[::1]:3128",
        ] {
            let proxy = Proxy::parse(url)
                .expect("proxy")
                .with_basic("Aladdin", "open sesame")
                .expect("a loopback proxy takes Basic");
            assert!(proxy.authenticates());
            assert_eq!(
                proxy.authorization(),
                Some("Basic QWxhZGRpbjpvcGVuIHNlc2FtZQ==")
            );
            let shown = format!("{proxy:?} {proxy}");
            assert!(!shown.contains("QWxhZGRp"), "{shown}");
            assert!(!shown.contains("sesame"), "{shown}");
            assert!(!shown.contains("Aladdin"), "{shown}");
        }
        for (user, password, value) in [
            ("a", "", "Basic YTo="),
            ("ab", "", "Basic YWI6"),
            ("abc", "", "Basic YWJjOg=="),
        ] {
            let proxy = Proxy::parse("http://127.0.0.1:3128")
                .expect("proxy")
                .with_basic(user, password)
                .expect("basic");
            assert_eq!(proxy.authorization(), Some(value));
        }
        for url in [
            "http://proxy.corp:3128",
            "http://localhost:3128",
            "http://10.0.0.1:3128",
            "http://[fd00::1]:3128",
        ] {
            let error = Proxy::parse(url)
                .expect("proxy")
                .with_basic("fleet", "secret")
                .expect_err(url)
                .to_string();
            assert!(error.contains("loopback"), "{url}: {error}");
            assert!(!error.contains("secret"), "{url}: {error}");
        }
        let loopback = Proxy::parse("http://127.0.0.1:3128").expect("proxy");
        for (user, password) in [("", "pw"), ("a:b", "pw"), ("a\tb", "pw"), ("a", "p\u{7f}w")] {
            let error = loopback
                .clone()
                .with_basic(user, password)
                .expect_err(user)
                .to_string();
            assert!(!error.contains("pw"), "{error}");
        }
    }
}
