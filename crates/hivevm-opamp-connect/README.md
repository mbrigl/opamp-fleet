# hivevm-opamp-connect

The drivers of the [Open Agent Management Protocol](https://github.com/open-telemetry/opamp-spec)
(OpAMP) for Rust. They carry the protocol of
[hivevm-opamp](https://crates.io/crates/hivevm-opamp), which holds the messages, the framing and
the protocol logic without input or output, over the network.

Two features add each side on top, end to end, and neither is on by default:

- `client` — `hivevm_opamp_connect::client`: the WebSocket and plain-HTTP transports of an agent,
  which drive the `hivevm_opamp::client::Session` the program implements, with backoff, heartbeat,
  limits and throttling. The backoff, the reading of a `Retry-After`, the read of a body within the
  message size limit, and the bounded opening of a WebSocket with the bounds of a silent one are
  those of [hivevm-transport](https://crates.io/crates/hivevm-transport):
  `hivevm_transport::client::Backoff`, `hivevm_transport::response::retry_after`,
  `hivevm_transport::response::read_within` and `hivevm_transport::client::ws`. A `Connection`
  describes the endpoint, the credential, and in a [hivevm-tls](https://crates.io/crates/hivevm-tls)
  `ClientTls` the trust anchors and the client certificate, with the credential in a `zeroize`
  buffer the program fills; the crate builds the TLS configuration
  and the HTTP client from it. Its `proxy`, a `hivevm_transport::proxy::Proxy`, sends a WebSocket
  through an HTTP proxy by `CONNECT`, where the proxy's decision carries the endpoint.
- `server` — `hivevm_opamp_connect::server`: one endpoint for both transports around a `Handler` the
  program implements, as an axum router. The program serves it on the listener of
  [hivevm-transport](https://crates.io/crates/hivevm-transport), `hivevm_transport::server::listen`,
  over TLS with the client-certificate rule, a bounded header read, a bounded handshake and the
  pace floors. The endpoint's WebSocket upgrade is `hivevm-transport`'s paced upgrade,
  `hivevm_transport::server::upgrade`, which holds its sessions to those floors and to the
  listener's drain. What a report means to the server's protocol is
  `hivevm_opamp::server::protocol`'s, which the program's handler calls.

Both take their material as values — PEM bytes, a header value, durations — and read no file.
The client builds its TLS 1.3 with `hivevm-tls`, the provider of which is ring's, never a system
library, and so does the listener of `hivevm-transport`. Every WebSocket either side opens is
opened or taken over by `hivevm-transport`, with its one configuration.
Both refuse plaintext to any host but the loopback literals `127.0.0.1` and `::1`, by the rule of
[hivevm-transport](https://crates.io/crates/hivevm-transport), `hivevm_transport::loopback`.

The crate has no post-quantum switch of its own. Where the application's build turns on the
feature `post-quantum` of `hivevm-tls`, `hivevm_tls::provider()` offers the hybrid TLS 1.3 key
exchange X25519MLKEM768 in front of ring's X25519, P-256 and P-384, and verifies and loads
ML-DSA-65, so a listener presents an ML-DSA-65 chain to a peer that names its CA where the
application passes `hivevm_tls::ml_dsa::available()`. A listener gives the hybrid to every peer
that offers it, and X25519 or P-256 to any other. In every build it offers no P-384, so it refuses
a peer that offers P-384 alone.

The crate names the items of `hivevm-opamp` and of `hivevm-transport` by their own paths and
re-exports neither.

## Versions

The crate carries the version of the application it is developed in, below 1.0. It is not the
specification's: the `hivevm-opamp` it depends on states the Baseline.

## License

Apache-2.0.
