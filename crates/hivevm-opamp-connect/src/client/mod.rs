//! An OpAMP agent's connection, carrying any number of Agents to a Server. Behind the `client`
//! feature.
//!
//! - [`ws`] and [`http`] — the two transports, each a driver for one connection: connecting with
//!   backoff, the heartbeat or poll interval, framing, the message size limit in both directions,
//!   the 1009 close, throttling, and the goodbye. The backoff, the reading of a `Retry-After`, and
//!   on a WebSocket the bounded opening and the bounds of a silent connection are
//!   `hivevm-transport`'s.
//! - [`connection`] — one connection described once, from which the transport, its TLS, its HTTP
//!   client and its headers are built; the probe that proves offered settings.
//!
//! What the Agents report and what is done with a reply is the application's: it implements
//! `hivevm_opamp::client::Session`, and a driver calls it. Which material a connection uses is the
//! application's too: it fills in a [`Connection`], and this module builds the rest.

// DEV-communication-libraries-count-senders §6, DEV-communication-libraries-count-senders §7,
// DEV-communication-libraries-count-senders §12; DEV-communication-libraries-count-senders §6.

pub mod connection;
pub mod http;
pub mod ws;

pub use connection::{Connection, ConnectionError, SchemeError};
