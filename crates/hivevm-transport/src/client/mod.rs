//! What a client of a server shares with every other, below any protocol, behind the `client`
//! feature.
//!
//! - [`Backoff`] — the wait between attempts to connect: exponential from one second to a minute
//!   with equal jitter, a first wait after a lost connection drawn over a window, and a wait a
//!   server names floored at the next step and capped.
//! - [`ws`] — the opening of a WebSocket within its bounds, and the bounds of a silent one.
//! - [`https`] — every HTTPS client, with the one proxy decision set on the builder `hivevm-tls`
//!   hands out, and no proxy of the environment.

// DEV-communication-libraries-count-senders §11.

mod backoff;
// The recording proxy the tests of every crate share: here, it ships with the crate and is
// compiled for its tests alone; other crates include the file by `#[path]` from their tests.
#[cfg(test)]
mod connect_proxy;
pub mod https;
mod tunnel;
pub mod ws;

pub use backoff::Backoff;
