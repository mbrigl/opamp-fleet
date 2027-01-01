//! The listener and the connect every end of a connection shares, below any protocol, named by
//! nothing of any product that uses them.
//!
//! - `loopback`, in every build, holds the rule that plaintext goes to the loopback IP literals
//!   `127.0.0.1` and `::1` alone. A build without a feature is this rule and has no dependency.
//! - `rate`, in every build, holds the token buckets a sender's messages are counted in: a bounded
//!   table of buckets by key, and the key an address is counted under. It reads no clock.
//! - `client`, behind the `client` feature, holds the backoff a client waits along between its
//!   attempts, with its jitter, and the opening of a WebSocket within its bounds: one bound on the
//!   name's resolution and one on each address in turn. It holds the bounds of a silent WebSocket
//!   too, and the watch that pings one and ends it.
//! - `proxy`, behind the `client` feature, holds the one HTTP proxy a client reaches off the
//!   loopback through, with the grammar of its URL and the one decision of which URLs go through
//!   it. The `CONNECT` tunnel a WebSocket opens through it is in `client`.
//! - `response`, behind the `response` feature, which `client` turns on, holds what a client reads
//!   of an HTTP response with `reqwest`: a body within a limit, and the `Retry-After` in
//!   delta-seconds.
//! - `server`, behind the `server` feature, holds the listener: TLS 1.3 from the material the
//!   application hands it, the bounds on connection setup, the connection cap and rate, the pace
//!   floors on bodies, WebSocket messages and writes, and the peer certificate and address carried
//!   into every request. It holds the paced WebSocket upgrade, whose sessions are held to the
//!   floors and closed by the listener's drain.
//!
//! Every WebSocket either side opens takes one configuration, private to the crate.

// DEV-libraries-packaged-before-published §9, DEV-communication-libraries-count-senders §11.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![forbid(unsafe_code)]

#[cfg(feature = "client")]
#[cfg_attr(docsrs, doc(cfg(feature = "client")))]
pub mod client;
pub mod loopback;
#[cfg(feature = "client")]
#[cfg_attr(docsrs, doc(cfg(feature = "client")))]
pub mod proxy;
#[cfg(any(feature = "client", feature = "server"))]
mod random;
pub mod rate;
#[cfg(feature = "response")]
#[cfg_attr(docsrs, doc(cfg(feature = "response")))]
pub mod response;
#[cfg(feature = "server")]
#[cfg_attr(docsrs, doc(cfg(feature = "server")))]
pub mod server;
#[cfg(any(feature = "client", feature = "server"))]
mod websocket;
