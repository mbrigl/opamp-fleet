//! The OpAMP communication layer (API-protocol-checked-by-two-oracles, DEV-nine-crates-transport-apart). Without features it is the wire layer: the
//! protobuf types generated from the specification, the WebSocket framing, the endpoint's body
//! rules, `InstanceUid`, and the attribute keys an `AgentDescription` is read by.
//!
//! It holds what the specification defines and nothing else, so it serves any OpAMP server or
//! agent written in Rust. Two features add each side on top, end to end, and neither is on by
//! default:
//!
//! - `client` — `opamp::client`: an Agent's protocol state machine and its connection over either
//!   transport, TLS included;
//! - `server` — `opamp::server`: one server endpoint for both transports around a handler, and the
//!   server side of an Agent's protocol state. The application serves its router on
//!   `fleet-transport`'s listener (DEV-nine-crates-transport-apart §6).
//!
//! The client builds its TLS with `fleet-tls` from the material the application hands it
//! (DEV-nine-crates-transport-apart §4). The crate reads no file and no configuration format.
//!
//! This crate's version follows the specification's: `0.20.x` is generated from opamp-spec
//! `v0.20.0`, which [`BASELINE`] states.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![forbid(unsafe_code)]

/// The OpAMP protobuf types, generated from the vendored Baseline schema by
/// [`build.rs`](../build.rs). The `.proto` package is `opamp.proto.v1`; the generated types are
/// exposed flat so callers write `opamp::proto::AgentToServer`.
pub mod proto {
    // Generated code: we do not control its formatting or doc-comment style, so lint it loosely.
    #![allow(clippy::all, clippy::pedantic)]
    include!(concat!(env!("OUT_DIR"), "/opamp.proto.v1.rs"));
}

pub mod attributes;
#[cfg(feature = "client")]
#[cfg_attr(docsrs, doc(cfg(feature = "client")))]
pub mod client;
pub mod endpoint;
pub mod frame;
#[cfg(feature = "server")]
#[cfg_attr(docsrs, doc(cfg(feature = "server")))]
pub mod server;
pub mod uid;

/// The opamp-spec release these types are generated from, e.g. `v0.20.0`.
pub const BASELINE: &str = env!("OPAMP_BASELINE");

#[cfg(test)]
mod tests {
    /// The crate's `MAJOR.MINOR` is the Baseline's (DEV-nine-crates-transport-apart), so the dependency a user declares
    /// says which OpAMP it speaks. Moving the Baseline without moving the version fails here.
    /// Verifies: DEV-nine-crates-transport-apart
    #[test]
    fn the_crate_version_is_the_baselines() {
        let minor_of = |v: &str| {
            let mut parts = v.trim_start_matches('v').split('.');
            (
                parts.next().map(str::to_owned),
                parts.next().map(str::to_owned),
            )
        };
        assert_eq!(
            minor_of(env!("CARGO_PKG_VERSION")),
            minor_of(super::BASELINE),
            "the crate version {} must carry the Baseline {}'s MAJOR.MINOR",
            env!("CARGO_PKG_VERSION"),
            super::BASELINE
        );
    }

    /// The endpoint's socket is built by `fleet-transport`'s paced upgrade, and the client's is
    /// opened by `fleet-transport`; that both take `websocket_config` is held by the scan of the
    /// same name there, and what it configures by that function's own test
    /// (DEV-nine-crates-transport-apart §29). The endpoint goes through that upgrade, and the
    /// sources here build no configuration of their own. This is the half of the configuration's test that reads the sources of this crate.
    /// Verifies: SEC-tls13-bounded-input-capped-waits
    #[test]
    fn every_websocket_of_this_crate_takes_the_one_configuration() {
        let source = include_str!("server.rs");
        assert!(
            source.contains("Upgrade::check(") && source.contains(".accept("),
            "server.rs does not take its WebSocket over through fleet-transport's paced upgrade"
        );
        assert!(
            !source.contains("WebSocketConfig"),
            "server.rs builds a WebSocket configuration of its own"
        );
        for (path, source) in [
            ("client/ws.rs", include_str!("client/ws.rs")),
            ("client/connection.rs", include_str!("client/connection.rs")),
        ] {
            assert!(
                !source.contains("WebSocketConfig"),
                "{path} builds a WebSocket configuration of its own"
            );
        }
    }
}
