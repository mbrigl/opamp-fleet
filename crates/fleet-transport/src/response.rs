//! What a client reads of an HTTP response, behind the `response` feature, with `reqwest`
//! (DEV-nine-crates-transport-apart §29).
//!
//! - [`read_within`] — the read of a body into memory within a limit.
//! - [`retry_after`] — the `Retry-After` of a header map, in delta-seconds.
//! - [`retry_after_seconds`] — the reading of a `Retry-After` value.

use std::time::Duration;

/// Why [`read_within`] gave no body. Each caller words its refusal itself.
#[derive(Debug)]
#[non_exhaustive]
pub enum ReadError {
    /// The response's `Content-Length` stated more than the limit; no byte of the body was read.
    #[non_exhaustive]
    StatedPastLimit {
        /// The length the response stated.
        stated: u64,
        /// The limit it was read within.
        limit: usize,
    },
    /// The body grew past the limit while it was read; the read stopped at the first chunk past
    /// it.
    #[non_exhaustive]
    PastLimit {
        /// The limit it was read within.
        limit: usize,
    },
    /// The body could not be read. The `reqwest` error is the [`source`](std::error::Error::source)
    /// and not part of the message, so that a chain of errors names it once.
    Failed(reqwest::Error),
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ReadError::StatedPastLimit { stated, limit } => write!(
                f,
                "the response states {stated} bytes, more than the limit of {limit}"
            ),
            ReadError::PastLimit { limit } => {
                write!(f, "the response grew past the limit of {limit} bytes")
            }
            ReadError::Failed(_) => f.write_str("the response could not be read"),
        }
    }
}

impl std::error::Error for ReadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ReadError::Failed(e) => Some(e),
            ReadError::StatedPastLimit { .. } | ReadError::PastLimit { .. } => None,
        }
    }
}

/// A response's body, read into memory, at most `limit` bytes of it.
///
/// A response whose `Content-Length` states more than `limit` is refused before a byte of its body
/// is read. Any other is read chunk by chunk, after `reqwest` has inflated it, and abandoned at
/// the first chunk that would take it past `limit`. So no more than `limit` bytes are ever held,
/// whatever the length claimed and however long the body goes on.
///
/// # Errors
/// [`ReadError::StatedPastLimit`], [`ReadError::PastLimit`], or [`ReadError::Failed`] when a
/// chunk cannot be read.
pub async fn read_within(
    mut response: reqwest::Response,
    limit: usize,
) -> Result<Vec<u8>, ReadError> {
    if let Some(stated) = response
        .content_length()
        .filter(|&stated| stated > limit as u64)
    {
        return Err(ReadError::StatedPastLimit { stated, limit });
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(ReadError::Failed)? {
        if body.len().saturating_add(chunk.len()) > limit {
            return Err(ReadError::PastLimit { limit });
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// The `Retry-After` of a header map, in delta-seconds, as [`retry_after_seconds`] reads it.
/// `None` without the header, with a value that is no text, and with an HTTP date.
///
/// The header map is `http`'s, which `reqwest` re-exports, and which a WebSocket handshake's
/// response of `tungstenite` carries too.
#[must_use]
pub fn retry_after(headers: &reqwest::header::HeaderMap) -> Option<Duration> {
    retry_after_seconds(headers.get(reqwest::header::RETRY_AFTER)?.to_str().ok()?)
}

/// A `Retry-After` value in delta-seconds, the form a server that throttles sends; an HTTP date or
/// anything else unparsable is `None`, and the caller falls back to its own wait.
///
/// A client's drivers read the header with it, and so may an application that asks the same
/// server for something else — a package download, say.
#[must_use]
pub fn retry_after_seconds(value: &str) -> Option<Duration> {
    value.trim().parse::<u64>().ok().map(Duration::from_secs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// Delta-seconds are read, surrounding blanks and all; an HTTP date, a negative or a fraction
    /// is not, and the caller falls back to its own wait.
    #[test]
    fn retry_after_is_read_in_delta_seconds_only() {
        assert_eq!(retry_after_seconds("0"), Some(Duration::ZERO));
        assert_eq!(retry_after_seconds(" 30 "), Some(Duration::from_secs(30)));
        for unreadable in ["Wed, 21 Oct 2015 07:28:00 GMT", "-1", "1.5", "soon", ""] {
            assert_eq!(retry_after_seconds(unreadable), None, "{unreadable:?}");
        }
    }

    /// The header is taken out of a header map: delta-seconds are read; an HTTP date, a value
    /// that is no text and a missing header are `None`.
    /// Verifies: DEV-nine-crates-transport-apart
    #[test]
    fn the_retry_after_of_a_header_map_is_read_in_delta_seconds() {
        use reqwest::header::{HeaderMap, HeaderValue, RETRY_AFTER};
        let with = |value: HeaderValue| {
            let mut headers = HeaderMap::new();
            headers.insert(RETRY_AFTER, value);
            headers
        };
        assert_eq!(
            retry_after(&with(HeaderValue::from_static("7"))),
            Some(Duration::from_secs(7))
        );
        assert_eq!(
            retry_after(&with(HeaderValue::from_static(
                "Wed, 21 Oct 2015 07:28:00 GMT"
            ))),
            None
        );
        assert_eq!(
            retry_after(&with(HeaderValue::from_bytes(b"\xff7").expect("opaque"))),
            None
        );
        assert_eq!(retry_after(&HeaderMap::new()), None);
    }

    /// Serves one response on a local port: `head` (the status line and headers, without the blank
    /// line), then each of `chunks` as one HTTP/1.1 chunk, then, if `end`, the last chunk. Without
    /// `end` the connection is held open, so a read that waits for the body's end never returns.
    /// A `head` that states a `Content-Length` gets its chunks unframed, and no last chunk.
    async fn serve(head: &'static str, chunks: Vec<Vec<u8>>, end: Option<bool>) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.expect("accept");
            let mut request = vec![0; 4096];
            let _ = stream.read(&mut request).await;
            let chunked = !head.contains("Content-Length");
            let mut out = format!("{head}\r\n").into_bytes();
            if chunked {
                out.extend_from_slice(b"Transfer-Encoding: chunked\r\n");
            }
            out.extend_from_slice(b"\r\n");
            stream.write_all(&out).await.expect("head");
            stream.flush().await.expect("flush");
            for chunk in chunks {
                let framed = if chunked {
                    let mut framed = format!("{:x}\r\n", chunk.len()).into_bytes();
                    framed.extend_from_slice(&chunk);
                    framed.extend_from_slice(b"\r\n");
                    framed
                } else {
                    chunk
                };
                stream.write_all(&framed).await.expect("chunk");
                stream.flush().await.expect("flush");
            }
            match end {
                // The last chunk, where there are chunks: the body ends whole.
                Some(true) => {
                    if chunked {
                        stream.write_all(b"0\r\n\r\n").await.expect("end");
                    }
                    stream.flush().await.expect("flush");
                    let _ = stream.read(&mut request).await;
                }
                // Cut off in the middle of the body.
                Some(false) => drop(stream),
                // Held open: what a read that waits for the end would wait on forever.
                None => {
                    let _ = stream.read(&mut request).await;
                }
            }
        });
        format!("http://{addr}/")
    }

    async fn get(url: &str) -> reqwest::Response {
        fleet_tls::install_ring_provider();
        reqwest::Client::new().get(url).send().await.expect("send")
    }

    /// A read that has to come back without the body's end: the server holds the connection open,
    /// so only a refusal or a cut returns.
    async fn read(url: &str, limit: usize) -> Result<Vec<u8>, ReadError> {
        let response = get(url).await;
        // timed: a deadline only a defect reaches, since the server never ends the body.
        tokio::time::timeout(Duration::from_secs(10), read_within(response, limit))
            .await
            .expect("the read came back without the body's end")
    }

    /// A response whose `Content-Length` states more than the limit is refused before its body is
    /// read: the server never sends one.
    /// Verifies: DEV-nine-crates-transport-apart
    #[tokio::test]
    async fn a_stated_length_past_the_limit_is_refused_before_the_body_is_read() {
        let url = serve("HTTP/1.1 200 OK\r\nContent-Length: 100", vec![], None).await;
        match read(&url, 10).await {
            Err(ReadError::StatedPastLimit { stated, limit }) => {
                assert_eq!((stated, limit), (100, 10));
            }
            other => panic!("expected the stated length refused, got {other:?}"),
        }
    }

    /// A body without a stated length that grows past the limit is abandoned at the first chunk
    /// past it, though the server goes on holding the connection open.
    /// Verifies: DEV-nine-crates-transport-apart
    #[tokio::test]
    async fn a_body_that_grows_past_the_limit_is_abandoned_at_the_first_chunk_past_it() {
        let url = serve(
            "HTTP/1.1 200 OK",
            vec![b"abcd".to_vec(), b"efgh".to_vec(), b"ijkl".to_vec()],
            None,
        )
        .await;
        match read(&url, 10).await {
            Err(ReadError::PastLimit { limit }) => assert_eq!(limit, 10),
            other => panic!("expected the body refused past the limit, got {other:?}"),
        }
    }

    /// A body at the limit is read whole, without a stated length and with one.
    #[tokio::test]
    async fn a_body_at_the_limit_is_read_whole() {
        let url = serve(
            "HTTP/1.1 200 OK",
            vec![b"abcd".to_vec(), b"efgh".to_vec(), b"ij".to_vec()],
            Some(true),
        )
        .await;
        assert_eq!(
            read_within(get(&url).await, 10).await.expect("read"),
            b"abcdefghij"
        );
        let url = serve(
            "HTTP/1.1 200 OK\r\nContent-Length: 10",
            vec![b"abcdefghij".to_vec()],
            Some(true),
        )
        .await;
        assert_eq!(
            read_within(get(&url).await, 10).await.expect("read"),
            b"abcdefghij"
        );
    }

    /// A body cut off before its end is a failed read, not a body.
    #[tokio::test]
    async fn a_body_cut_off_is_a_failed_read() {
        let url = serve("HTTP/1.1 200 OK", vec![b"abcd".to_vec()], Some(false)).await;
        match read(&url, 10).await {
            Err(ReadError::Failed(_)) => {}
            other => panic!("expected a failed read, got {other:?}"),
        }
    }
}
