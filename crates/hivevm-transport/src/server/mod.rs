//! The listener a server serves its router on, and the paced WebSocket upgrade, behind the `server`
//! feature.
//!
//! [`listen`] serves an axum router with its TLS, its bounds on connection setup, its connection
//! cap and rate, and the request extensions a WebSocket upgrade on it reads. [`pace`] holds the
//! floors on the pace of every body, every WebSocket message and every write. [`upgrade`] answers
//! a WebSocket upgrade, takes the connection over and holds its messages to the floors and its
//! session to the listener's drain.

// DEV-communication-libraries-count-senders §4, DEV-communication-libraries-count-senders §5,
// DEV-communication-libraries-count-senders §11.

pub mod listen;
pub mod pace;
pub mod upgrade;
