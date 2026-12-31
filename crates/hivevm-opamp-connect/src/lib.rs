//! The drivers of the OpAMP protocol: they carry the protocol of `hivevm-opamp` over the network,
//! on the listener and connect of `hivevm-transport`. Neither side is on by default:
//!
//! - `client` — `hivevm_opamp_connect::client`: an Agent's connection over either transport, TLS
//!   included, driving the `hivevm_opamp::client::Session` the application implements;
//! - `server` — `hivevm_opamp_connect::server`: one server endpoint for both transports around a
//!   handler. The application serves its router on `hivevm-transport`'s listener.
//!
//! The client builds its TLS with `hivevm-tls` from the material the application hands it. The
//! crate reads no file and no configuration format. What a report carries and what a reply means is
//! `hivevm-opamp`'s, which this crate names by its own path.

// DEV-communication-libraries-count-senders §12; DEV-communication-libraries-count-senders §5;
// DEV-communication-libraries-count-senders §3.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![forbid(unsafe_code)]

#[cfg(feature = "client")]
#[cfg_attr(docsrs, doc(cfg(feature = "client")))]
pub mod client;
#[cfg(feature = "server")]
#[cfg_attr(docsrs, doc(cfg(feature = "server")))]
pub mod server;

#[cfg(test)]
mod tests {
    /// The endpoint's socket is built by `hivevm-transport`'s paced upgrade, and the client's is
    /// opened by `hivevm-transport`; that both take `websocket_config` is held by the scan of the
    /// same name there, and what it configures by that function's own test
    /// (DEV-communication-libraries-count-senders §11). The endpoint goes through that upgrade, and
    /// the
    /// sources here build no configuration of their own. This is the half of the configuration's
    /// test that reads the sources of this crate.
    /// Verifies: SEC-tls13-transports-bounded
    #[test]
    fn every_websocket_of_this_crate_takes_the_one_configuration() {
        let source = include_str!("server.rs");
        assert!(
            source.contains("Upgrade::check(") && source.contains(".accept("),
            "server.rs does not take its WebSocket over through hivevm-transport's paced upgrade"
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
