//! The listener and the connect every end of a connection shares, below any protocol, named by
//! nothing of any product that uses them (DEV-nine-crates-transport-apart §27, §29).
//!
//! - `loopback`, in every build, holds the rule that plaintext goes to the loopback IP literals
//!   `127.0.0.1` and `::1` alone. A build without a feature is this rule and has no dependency.
//! - `server`, behind the `server` feature, holds the listener: TLS 1.3 from the material the
//!   application hands it, the bounds on connection setup, the connection cap and rate, the pace
//!   floors on bodies, WebSocket messages and writes, and the peer certificate and address carried
//!   into every request.
//! - `websocket`, behind `client` or `server`, holds the one configuration of every WebSocket
//!   either side opens.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![forbid(unsafe_code)]

pub mod loopback;
#[cfg(feature = "server")]
mod random;
#[cfg(feature = "server")]
#[cfg_attr(docsrs, doc(cfg(feature = "server")))]
pub mod server;
#[cfg(any(feature = "client", feature = "server"))]
#[cfg_attr(docsrs, doc(cfg(any(feature = "client", feature = "server"))))]
pub mod websocket;
