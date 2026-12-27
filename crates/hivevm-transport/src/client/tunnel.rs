//! The `CONNECT` exchange that opens a tunnel through an HTTP proxy, on the stream a WebSocket then
//! runs its TLS and its upgrade on.
//!
//! The exchange is small enough to write here: one request, one answer head read within 8 KiB, and
//! nothing past it. It adds no dependency.
//!
//! The fuzz target `fuzz/fuzz_targets/connect_answer.rs` compiles this file by its path, with a
//! `ws` module of its own that names [`Connect`]. So the file names nothing of the crate but
//! `super::ws::Connect`.

// CLT-proxy-tunnel-in-fleet-transport §5, §6; §9; specification Q-2.

use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio_tungstenite::tungstenite::Error as WsError;

use super::ws::Connect;

/// The longest answer head a proxy may send to a `CONNECT`.
// CLT-proxy-tunnel-in-fleet-transport §6.
pub(crate) const HEAD_LIMIT: usize = 8 * 1024;

/// Asks the proxy on `stream`, named `proxy` in a message, for a tunnel to `authority`, with
/// `authorization` as its `Proxy-Authorization` where one is given, and reads its answer. The
/// tunnel is open once the proxy answers 200 with nothing past its head.
///
/// An I/O error, or a proxy that closes before its head ends, is a [`Connect::Refused`] with
/// [`WsError::Io`]: the proxy was not reached, and its next address may be. An answer that is
/// not a 200, a head past [`HEAD_LIMIT`], or a byte past the head is a [`Connect::Tunnel`]: the
/// proxy was reached, and its answer is the attempt's.
pub(crate) async fn connect<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    authority: &str,
    authorization: Option<&str>,
    proxy: &str,
) -> Result<(), Connect> {
    let io = |e: std::io::Error| Connect::Refused(WsError::Io(e));
    stream
        .write_all(&request(authority, authorization))
        .await
        .map_err(io)?;
    stream.flush().await.map_err(io)?;
    let mut head = Vec::with_capacity(1024);
    let mut buffer = [0u8; 1024];
    let end = loop {
        if let Some(end) = head.windows(4).position(|w| w == b"\r\n\r\n") {
            break end + 4;
        }
        if head.len() >= HEAD_LIMIT {
            return Err(too_long(proxy));
        }
        let read = stream.read(&mut buffer).await.map_err(io)?;
        if read == 0 {
            return Err(io(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                format!("{proxy} closed the connection before its answer to the CONNECT ended"),
            )));
        }
        head.extend_from_slice(&buffer[..read]);
    };
    if end > HEAD_LIMIT {
        return Err(too_long(proxy));
    }
    let status = status_of(&head[..end]).ok_or_else(|| {
        Connect::Tunnel(format!(
            "{proxy} answered the CONNECT to {authority} with no HTTP status line"
        ))
    })?;
    match status {
        200 if head.len() > end => Err(Connect::Tunnel(format!(
            "{proxy} sent bytes past the head of its answer to the CONNECT to {authority}, \
             before the TLS handshake"
        ))),
        200 => Ok(()),
        407 if authorization.is_some() => Err(Connect::Tunnel(format!(
            "{proxy} refused the credentials for the CONNECT to {authority} \
             (407 Proxy Authentication Required)"
        ))),
        407 => Err(Connect::Tunnel(format!(
            "{proxy} demands credentials for the CONNECT to {authority} \
             (407 Proxy Authentication Required)"
        ))),
        status => Err(Connect::Tunnel(format!(
            "{proxy} refused the CONNECT to {authority} with HTTP {status}"
        ))),
    }
}

/// The `CONNECT` request: the `Host` names the same authority as the request line (RFC 9110
/// §9.3.6), and the `Proxy-Authorization` rides along where one is given. The buffer holds the
/// credential, so it is wiped on drop and sized up front: a reallocation would free a copy of it
/// unwiped.
// CLT-proxy-tunnel-in-fleet-transport §7.
fn request(authority: &str, authorization: Option<&str>) -> zeroize::Zeroizing<Vec<u8>> {
    const AUTH: &[u8] = b"Proxy-Authorization: ";
    let length =
        2 * authority.len() + 29 + authorization.map_or(0, |value| AUTH.len() + value.len() + 2);
    let mut request = zeroize::Zeroizing::new(Vec::with_capacity(length));
    for part in [
        b"CONNECT ",
        authority.as_bytes(),
        b" HTTP/1.1\r\nHost: ",
        authority.as_bytes(),
        b"\r\n",
    ] {
        request.extend_from_slice(part);
    }
    if let Some(value) = authorization {
        request.extend_from_slice(AUTH);
        request.extend_from_slice(value.as_bytes());
        request.extend_from_slice(b"\r\n");
    }
    request.extend_from_slice(b"\r\n");
    debug_assert_eq!(request.len(), length, "the request was sized up front");
    request
}

fn too_long(proxy: &str) -> Connect {
    Connect::Tunnel(format!(
        "{proxy} answered the CONNECT with a head past {HEAD_LIMIT} bytes"
    ))
}

/// The status code of an HTTP/1 answer head: `HTTP/1.x <three digits>` and a space or the end of
/// the line.
fn status_of(head: &[u8]) -> Option<u16> {
    let line = head.split(|b| *b == b'\n').next()?;
    let line = std::str::from_utf8(line).ok()?.trim_end_matches('\r');
    let rest = line
        .strip_prefix("HTTP/1.1 ")
        .or_else(|| line.strip_prefix("HTTP/1.0 "))?;
    let (code, reason) = rest.split_at_checked(3)?;
    if !code.bytes().all(|b| b.is_ascii_digit()) || !(reason.is_empty() || reason.starts_with(' '))
    {
        return None;
    }
    code.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs the exchange against a proxy that answers `answer`, and gives back the outcome with
    /// the request the proxy read.
    async fn exchange(answer: &[u8]) -> (Result<(), Connect>, String) {
        exchange_with(answer, None).await
    }

    /// [`exchange`], with `authorization` as the `Proxy-Authorization`.
    async fn exchange_with(
        answer: &[u8],
        authorization: Option<&str>,
    ) -> (Result<(), Connect>, String) {
        let (mut ours, mut theirs) = tokio::io::duplex(64 * 1024);
        theirs.write_all(answer).await.expect("answer");
        let outcome = connect(&mut ours, "fleet.example:443", authorization, "the proxy").await;
        drop(ours);
        let mut request = String::new();
        theirs.read_to_string(&mut request).await.expect("request");
        (outcome, request)
    }

    fn tunnel_message(outcome: Result<(), Connect>) -> String {
        match outcome {
            Err(Connect::Tunnel(message)) => message,
            other => panic!("a refusal of the tunnel: {other:?}"),
        }
    }

    /// Verifies: CLT-proxy-tunnel-in-fleet-transport
    #[tokio::test]
    async fn a_200_opens_the_tunnel_to_the_authority_asked_for() {
        let (outcome, request) =
            exchange(b"HTTP/1.1 200 Connection established\r\nVia: x\r\n\r\n").await;
        assert!(outcome.is_ok(), "{outcome:?}");
        assert_eq!(
            request,
            "CONNECT fleet.example:443 HTTP/1.1\r\nHost: fleet.example:443\r\n\r\n"
        );
        let (outcome, _) = exchange(b"HTTP/1.0 200\r\n\r\n").await;
        assert!(outcome.is_ok(), "{outcome:?}");
    }

    /// Verifies: CLT-proxy-tunnel-in-fleet-transport
    #[tokio::test]
    async fn a_407_says_the_proxy_demands_credentials() {
        let (outcome, _) = exchange(b"HTTP/1.1 407 Proxy Authentication Required\r\n\r\n").await;
        let message = tunnel_message(outcome);
        assert!(message.contains("demands credentials"), "{message}");
    }

    /// With Basic, the request carries the `Proxy-Authorization` and nothing else beside the
    /// `Host`, and a 407 to it says the proxy refused the credentials.
    /// Verifies: CLT-proxy-tunnel-in-fleet-transport
    #[tokio::test]
    async fn a_credential_rides_the_connect_and_a_407_to_it_says_it_was_refused() {
        let value = "Basic QWxhZGRpbjpvcGVuIHNlc2FtZQ==";
        let (outcome, request) =
            exchange_with(b"HTTP/1.1 200 Connection established\r\n\r\n", Some(value)).await;
        assert!(outcome.is_ok(), "{outcome:?}");
        assert_eq!(
            request,
            format!(
                "CONNECT fleet.example:443 HTTP/1.1\r\nHost: fleet.example:443\r\n\
                 Proxy-Authorization: {value}\r\n\r\n"
            )
        );
        let (outcome, _) = exchange_with(
            b"HTTP/1.1 407 Proxy Authentication Required\r\n\r\n",
            Some(value),
        )
        .await;
        let message = tunnel_message(outcome);
        assert!(message.contains("refused the credentials"), "{message}");
        assert!(!message.contains("QWxh"), "{message}");
    }

    /// Verifies: CLT-proxy-tunnel-in-fleet-transport
    #[tokio::test]
    async fn another_status_names_it() {
        for (answer, status) in [
            (&b"HTTP/1.1 403 Forbidden\r\n\r\n"[..], "403"),
            (b"HTTP/1.1 502 Bad Gateway\r\n\r\n", "502"),
            (b"HTTP/1.1 204 No Content\r\n\r\n", "204"),
        ] {
            let message = tunnel_message(exchange(answer).await.0);
            assert!(message.contains(status), "{message}");
        }
        let message = tunnel_message(exchange(b"SSH-2.0-OpenSSH\r\n\r\n").await.0);
        assert!(message.contains("no HTTP status line"), "{message}");
    }

    /// Verifies: CLT-proxy-tunnel-in-fleet-transport
    #[tokio::test]
    async fn a_head_past_8_kib_is_refused() {
        let mut answer = b"HTTP/1.1 200 OK\r\n".to_vec();
        while answer.len() < HEAD_LIMIT {
            answer.extend_from_slice(b"X-Padding: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\r\n");
        }
        answer.extend_from_slice(b"\r\n");
        let message = tunnel_message(exchange(&answer).await.0);
        assert!(message.contains("past 8192 bytes"), "{message}");
        // A head of exactly the limit opens the tunnel.
        let mut answer = b"HTTP/1.1 200 OK\r\nX-Padding: ".to_vec();
        answer.resize(HEAD_LIMIT - 4, b'a');
        answer.extend_from_slice(b"\r\n\r\n");
        assert!(exchange(&answer).await.0.is_ok());
    }

    /// Verifies: CLT-proxy-tunnel-in-fleet-transport
    #[tokio::test]
    async fn bytes_past_the_head_are_refused() {
        let message = tunnel_message(exchange(b"HTTP/1.1 200 OK\r\n\r\n\x16\x03\x03").await.0);
        assert!(message.contains("bytes past the head"), "{message}");
    }

    /// A proxy that closes before its head ends was not reached: the next address may be.
    /// Verifies: CLT-proxy-tunnel-in-fleet-transport
    #[tokio::test]
    async fn a_proxy_that_closes_before_answering_is_not_reached() {
        let (mut ours, theirs) = tokio::io::duplex(1024);
        drop(theirs);
        match connect(&mut ours, "fleet.example:443", None, "the proxy").await {
            Err(Connect::Refused(WsError::Io(_))) => {}
            other => panic!("an I/O error: {other:?}"),
        }
    }
}
