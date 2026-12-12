//! The head a proxy answers to the Client's `CONNECT`, read from the network before the TLS of the
//! tunnel (CLT-proxy-tunnel-in-fleet-transport §6). The reader is crate-private, so the target
//! includes its source by `#[path]`, as the tests of other crates include the recording proxy. The
//! proxy's bytes arrive in pieces of a size the first byte picks, so the bound is met at every
//! offset. Verifies: Q-2, CLT-proxy-tunnel-in-fleet-transport
#![no_main]

use std::future::Future as _;
use std::io;
use std::pin::{pin, Pin};
use std::task::{Context, Poll, Waker};

use libfuzzer_sys::fuzz_target;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

/// What `tunnel.rs` names as `super::ws`.
mod ws {
    pub(crate) use hivevm_transport::client::ws::Connect;
}

#[path = "../../crates/hivevm-transport/src/client/tunnel.rs"]
mod tunnel;

use tunnel::HEAD_LIMIT;
use ws::Connect;

/// The buffer the reader reads into: one read takes at most this many bytes.
const READ: usize = 1024;

/// A proxy that answers `answer` in pieces of `piece` bytes, swallows the request, and counts the
/// bytes the reader took. It never waits, so one poll ends the exchange.
struct Proxy<'a> {
    answer: &'a [u8],
    piece: usize,
    taken: usize,
}

impl AsyncRead for Proxy<'_> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let rest = &self.answer[self.taken..];
        let n = rest.len().min(self.piece).min(buf.remaining());
        buf.put_slice(&rest[..n]);
        self.taken += n;
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for Proxy<'_> {
    fn poll_write(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Poll::Ready(Ok(buf.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

fuzz_target!(|data: &[u8]| {
    let Some((&selector, answer)) = data.split_first() else {
        return;
    };
    // The low bit sends a credential, so both answers to a 407 are reached; the rest picks the
    // size of a piece, from 1 byte to past one read.
    let authorization = (selector & 1 == 1).then_some("Basic QWxhZGRpbjpvcGVuIHNlc2FtZQ==");
    let piece = 1 + usize::from(selector >> 1) * 16;
    let mut proxy = Proxy {
        answer,
        piece,
        taken: 0,
    };
    let outcome = {
        let exchange = pin!(tunnel::connect(
            &mut proxy,
            "fleet.example:443",
            authorization,
            "the proxy",
        ));
        match exchange.poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(outcome) => outcome,
            Poll::Pending => panic!("the exchange waited on a proxy that never waits"),
        }
    };

    // The reader stops once it holds the limit: its last read takes less than one buffer past it.
    assert!(
        proxy.taken < HEAD_LIMIT + READ,
        "the reader took {} bytes",
        proxy.taken
    );
    let end = answer
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|at| at + 4);
    let past_the_limit = end.map_or(answer.len() >= HEAD_LIMIT, |end| end > HEAD_LIMIT);
    match &outcome {
        Ok(()) => {
            // A tunnel opens on a 200 head within the limit, with no byte past it read.
            let end = end.expect("a tunnel opened on a head that never ended");
            assert!(
                end <= HEAD_LIMIT,
                "a tunnel opened on a head of {end} bytes"
            );
            assert_eq!(
                proxy.taken, end,
                "a tunnel opened with bytes past the head read"
            );
            assert!(
                (answer.starts_with(b"HTTP/1.1 200") || answer.starts_with(b"HTTP/1.0 200"))
                    && matches!(answer[12], b' ' | b'\r' | b'\n'),
                "a tunnel opened on an answer that is no 200"
            );
        }
        Err(Connect::Tunnel(message)) if past_the_limit => {
            assert!(message.contains("past 8192 bytes"), "{message}");
        }
        Err(Connect::Tunnel(message)) => {
            assert!(
                end.is_some(),
                "an unended head was refused as an answer: {message}"
            );
            assert!(
                !message.contains("past 8192 bytes"),
                "a head within the limit was refused as too long: {message}"
            );
            assert!(
                !message.contains("QWxh"),
                "the credential leaked: {message}"
            );
        }
        Err(Connect::Refused(_)) => {
            // Only a proxy that closes before its head ends is unreached.
            assert!(
                end.is_none() && !past_the_limit,
                "a proxy that answered was taken as unreached"
            );
            assert_eq!(proxy.taken, answer.len());
        }
        Err(other) => panic!("the exchange failed as no reader of an answer does: {other}"),
    }
});
