//! The rule that plaintext goes to the loopback IP literals `127.0.0.1` and `::1` alone
//! (DEV-ten-crates-drivers-apart §8, §29).
//!
//! A host name is never loopback, not even `localhost`, because a name can be made to resolve
//! anywhere. The rule takes a URL or a host as text and reads it with the standard library alone.

/// Checks the specification's transport rule on a URL (Q-1): `wss://` and `https://` anywhere,
/// `ws://` and `http://` only to a loopback literal, any other scheme never.
///
/// # Errors
/// Returns a sentence naming the URL and what to use instead.
pub fn check_url(url: &str) -> Result<(), String> {
    match url.split_once("://").map(|(scheme, _)| scheme) {
        Some("wss" | "https") => Ok(()),
        // A backslash, a space or a control character has no place in a loopback URL, and the
        // client's URL parser reads each otherwise than a split by hand would.
        Some("ws" | "http")
            if is_loopback_literal(host_of(url))
                && !url.contains(|c: char| c == '\\' || c.is_whitespace() || c.is_control()) =>
        {
            Ok(())
        }
        Some("ws" | "http") => Err(format!(
            "{url}: plaintext is for 127.0.0.1 and ::1 alone — use wss:// or https://"
        )),
        _ => Err(format!(
            "{url} must start with wss:// or https:// (ws:// or http:// only to 127.0.0.1 or ::1)"
        )),
    }
}

/// Whether `url` is plaintext — `ws://` or `http://` — wherever its host is.
#[must_use]
pub fn is_plaintext(url: &str) -> bool {
    matches!(
        url.split_once("://").map(|(scheme, _)| scheme),
        Some("ws" | "http")
    )
}

/// The host of `url`, without credentials or port; a bracketed IPv6 host keeps its brackets off.
/// The authority ends where the client's URL parser (WHATWG, for `http`, `https`, `ws` and
/// `wss`) ends it: at `/`, `\`, `?` or `#`. So `http://evil.example\@127.0.0.1/` is
/// `evil.example`, as the client would connect.
#[must_use]
pub fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split(['/', '\\', '?', '#']).next().unwrap_or("");
    let host_port = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    match host_port.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or(""),
        None => host_port.split(':').next().unwrap_or(""),
    }
}

/// Whether `host` — as it appears in a URL or a listen address — is a loopback literal, the one
/// place plaintext is allowed (specification Q-1). Only `127.0.0.1` and `::1` count; a host name
/// never does, not even `localhost`, because a name can be made to resolve anywhere.
#[must_use]
pub fn is_loopback_literal(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    matches!(
        host.parse::<std::net::IpAddr>(),
        Ok(ip) if ip == std::net::Ipv4Addr::LOCALHOST || ip == std::net::Ipv6Addr::LOCALHOST
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Verifies: DEV-ten-crates-drivers-apart, SEC-tls13-bounded-input-capped-waits
    #[test]
    fn only_the_loopback_literals_are_loopback() {
        for host in ["127.0.0.1", "::1", "[::1]"] {
            assert!(is_loopback_literal(host), "{host}");
        }
        for host in [
            "localhost",
            "127.0.0.2",
            "0.0.0.0",
            "::",
            "10.0.0.1",
            "example.org",
            "",
        ] {
            assert!(!is_loopback_literal(host), "{host}");
        }
    }

    /// Verifies: DEV-ten-crates-drivers-apart
    #[test]
    fn plaintext_urls_are_accepted_on_the_loopback_literals_alone() {
        for url in [
            "wss://fleet.example/v1/opamp",
            "https://10.0.0.1/x",
            "ws://127.0.0.1:4320/v1/opamp",
            "http://[::1]:4318/v1/metrics",
        ] {
            assert_eq!(check_url(url), Ok(()), "{url}");
        }
        for url in [
            "ws://fleet.example/v1/opamp",
            "http://localhost:4318/v1/metrics",
            "http://192.168.1.5/x",
            "http://127.0.0.1.evil.example/x",
            "http://user@10.0.0.1/x",
            "ftp://127.0.0.1/x",
            "127.0.0.1:4320",
        ] {
            assert!(check_url(url).is_err(), "{url} was accepted");
        }
    }

    /// A backslash ends the authority, as the client's URL parser ends it, so a plaintext URL
    /// that names the loopback behind one is refused (specification Q-1).
    /// Verifies: SEC-connection-settings-never-plaintext, Q-1
    #[test]
    fn a_backslash_does_not_hide_a_host_behind_the_loopback() {
        for url in [
            "http://evil.example\\@127.0.0.1/",
            "ws://evil.example\\@127.0.0.1:4320/v1/opamp",
            "http://evil.example\\@[::1]/x",
            "http://127.0.0.1\\x/",
            "http://127.0.0.1/\tx",
        ] {
            assert!(check_url(url).is_err(), "{url} was accepted");
        }
        assert_eq!(host_of("http://evil.example\\@127.0.0.1/"), "evil.example");
        assert_eq!(host_of("https://a\\b@127.0.0.1:443/"), "a");
    }
}
