# opamp-connect

The drivers of the [Open Agent Management Protocol](https://github.com/open-telemetry/opamp-spec)
(OpAMP) for Rust. They carry the protocol of [opamp](https://crates.io/crates/opamp), which holds
the messages, the framing and the protocol logic without input or output, over the network.

Two features add each side on top, end to end, and neither is on by default:

- `client` — `opamp_connect::client`: the WebSocket and plain-HTTP transports of an agent, which
  drive the `opamp::client::Session` the program implements, with backoff, heartbeat, limits and
  throttling. The backoff, the reading of a `Retry-After`, the read of a body within the message
  size limit, and the bounded opening of a WebSocket with the bounds of a silent one are those of
  [fleet-transport](https://crates.io/crates/fleet-transport): `fleet_transport::client::Backoff`,
  `fleet_transport::response::retry_after`, `fleet_transport::response::read_within` and
  `fleet_transport::client::ws`. A
  `Connection` describes the endpoint, the credential, and in a
  [fleet-tls](https://crates.io/crates/fleet-tls) `ClientTls` the trust anchors and the client
  certificate; the crate builds the TLS configuration and the HTTP client from it. Its `proxy`,
  a `fleet_transport::proxy::Proxy`, sends a WebSocket through an HTTP proxy by `CONNECT`, where
  the proxy's decision carries the endpoint.
- `server` — `opamp_connect::server`: one endpoint for both transports around a `Handler` the
  program implements, as an axum router. The program serves it on the listener of
  [fleet-transport](https://crates.io/crates/fleet-transport), `fleet_transport::server::listen`,
  over TLS with the client-certificate rule, a bounded header read, a bounded handshake and the
  pace floors. The endpoint's WebSocket upgrade is `fleet-transport`'s paced upgrade,
  `fleet_transport::server::upgrade`, which holds its sessions to those floors and to the
  listener's drain. What a report means to the server's protocol is
  `opamp::server::protocol`'s, which the program's handler calls.

Both take their material as values — PEM bytes, a header value, durations — and read no file.
The client builds its TLS 1.3 with `fleet-tls`, the provider of which is ring's, never a system
library, and so does the listener of `fleet-transport`. Every WebSocket either side opens is
opened or taken over by `fleet-transport`, with its one configuration.
Both refuse plaintext to any host but the loopback literals `127.0.0.1` and `::1`, by the rule of
[fleet-transport](https://crates.io/crates/fleet-transport), `fleet_transport::loopback`.

The crate has no post-quantum switch of its own. Where the application's build turns on the
feature `post-quantum` of `fleet-tls`, `fleet_tls::provider()` offers the hybrid TLS 1.3 key
exchange X25519MLKEM768 in front of ring's X25519, P-256 and P-384, and verifies and loads
ML-DSA-65, so a listener presents an ML-DSA-65 chain to a peer that names its CA where the
application passes `fleet_tls::ml_dsa::available()`. A peer that offers the hybrid first gets it;
every other peer gets a classical group as before.

The crate names the items of `opamp` and of `fleet-transport` by their own paths and re-exports
neither.

## Versions

The crate carries its own version, below 1.0. It is not the specification's: the `opamp` it
depends on states the Baseline.

This crate is developed as part of [OpAMP Fleet](https://github.com/mbrigl/opamp-fleet), whose
Server and Client are built on it.

## License

Apache-2.0.
