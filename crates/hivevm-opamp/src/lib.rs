//! The OpAMP protocol without input or output: the protobuf types generated from the specification,
//! the WebSocket framing, the endpoint's body rules, `InstanceUid`, the attribute keys an
//! `AgentDescription` is read by, and the protocol logic of both sides:
//!
//! - `hivevm_opamp::client` — an Agent's protocol state machine, and the `Session` an application
//!   implements for a driver to call;
//! - `hivevm_opamp::server` — the server side of an Agent's protocol state.
//!
//! It holds what the specification defines and nothing else, so it serves any OpAMP server or agent
//! written in Rust. It reads no clock, sets no timer, opens no socket and logs nothing: a program
//! brings its own input and output, or takes the drivers of `hivevm-opamp-connect`, which connect
//! an Agent and serve an endpoint over either transport.
//!
//! This crate's version follows the specification's: `0.21.x` is generated from opamp-spec
//! `v0.21.0`, which [`BASELINE`] states.

// API-protocol-held-by-two-oracles, DEV-libraries-packaged-before-published;
// DEV-communication-libraries-count-senders §12.

#![forbid(unsafe_code)]

/// The OpAMP protobuf types, generated from the vendored Baseline schema by
/// [`build.rs`](../build.rs). The `.proto` package is `opamp.proto.v1`; the generated types are
/// exposed flat so callers write `hivevm_opamp::proto::AgentToServer`.
pub mod proto {
    // Generated code: we do not control its formatting or doc-comment style, so lint it loosely.
    #![allow(clippy::all, clippy::pedantic)]
    include!(concat!(env!("OUT_DIR"), "/opamp.proto.v1.rs"));
}

pub mod attributes;
pub mod client;
pub mod endpoint;
pub mod frame;
pub mod server;
pub mod uid;

/// The opamp-spec release these types are generated from, e.g. `v0.21.0`.
pub const BASELINE: &str = env!("OPAMP_BASELINE");

#[cfg(test)]
mod tests {
    /// The crate's `MAJOR.MINOR` is the Baseline's (DEV-libraries-packaged-before-published §1), so
    /// the
    /// dependency a user declares says which OpAMP it speaks. Moving the Baseline without moving
    /// the version fails here.
    /// Verifies: DEV-libraries-packaged-before-published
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
}
