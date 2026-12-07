//! The listener a server serves its router on, behind the `server` feature
//! (DEV-nine-crates-transport-apart §6, §29).
//!
//! [`listen`] serves an axum router with its TLS, its bounds on connection setup, its connection
//! cap and rate, and the request extensions a WebSocket server on it reads. [`pace`] holds the
//! floors on the pace of every body, every WebSocket message and every write.

pub mod listen;
pub mod pace;
