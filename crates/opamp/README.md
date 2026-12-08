# opamp

The communication layer of the
[Open Agent Management Protocol](https://github.com/open-telemetry/opamp-spec) (OpAMP) for Rust.
Without features it is the wire layer — what any OpAMP server or agent needs before it writes a
line of its own:

- `opamp::proto` — the protobuf messages (`AgentToServer`, `ServerToAgent`, …), generated with
  [prost](https://crates.io/crates/prost) from the specification's own schema, which ships inside
  this crate. No system `protoc` is needed: the schema is compiled with
  [protox](https://crates.io/crates/protox).
- `opamp::frame` — the WebSocket message format (a varint header, then the protobuf message) and
  the specification's default message size limit.
- `opamp::endpoint` — the endpoint's path and media type, and decoding a plain-HTTP body: gzip
  as the specification requires, with the size limit applied after decompression.
- `opamp::uid` — the 16-byte `instance_uid`.
- `opamp::attributes` — the attribute keys an `AgentDescription` is read by, and accessors over
  them.

Two features add each side on top, end to end, and neither is on by default:

- `client` — `opamp::client`: an agent's protocol state machine, a `Session` the program
  implements, and the WebSocket and plain-HTTP transports with backoff, heartbeat, limits and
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
- `server` — `opamp::server`: one endpoint for both transports around a `Handler` the program
  implements, as an axum router. The program serves it on the listener of
  [fleet-transport](https://crates.io/crates/fleet-transport), `fleet_transport::server::listen`,
  over TLS with the client-certificate rule, a bounded header read, a bounded handshake and the
  pace floors. The endpoint's WebSocket upgrade is `fleet-transport`'s paced upgrade,
  `fleet_transport::server::upgrade`, which holds its sessions to those floors and to the
  listener's drain. `opamp::server::protocol` reads a
  report's `sequence_num`, takes a reported component map in, asks for the component map once per
  hash, and builds the `Unavailable` and `BadRequest` replies, over values the program keeps.

Both take their material as values — PEM bytes, a header value, durations — and read no file.
The client builds its TLS 1.3 with `fleet-tls`, the provider of which is ring's, never a system
library, and so does the listener of `fleet-transport`. Every WebSocket either side opens is
opened or taken over by `fleet-transport`, with its one configuration.
Both refuse plaintext to any host but the loopback literals `127.0.0.1` and `::1`, by the rule of
[fleet-transport](https://crates.io/crates/fleet-transport), `fleet_transport::loopback`.

A third feature, `post-quantum`, also off by default, turns on the feature of the same name of
`fleet-tls` and of `fleet-transport`. It adds the hybrid TLS 1.3 key exchange X25519MLKEM768 to
`fleet_tls::provider()`, in front of ring's X25519, P-256 and P-384: ML-KEM-768 from
`libcrux-ml-kem` beside ring's X25519. A peer that offers it first gets it; every other peer gets a
classical group as before. It also adds ML-DSA-65 to the provider, so a listener presents an
ML-DSA-65 chain to a peer that names its CA.

## Versions

The crate's version follows the specification's: `0.20.x` is generated from opamp-spec `v0.20.0`,
and `opamp::BASELINE` says so at run time. The patch number is the crate's own. A breaking change
— including a new `prost` minor version, since `prost` types are part of this API — comes only
with the next specification release.

This crate is developed as part of [OpAMP Fleet](https://github.com/mbrigl/opamp-fleet), whose
Server and Client are built on it.

## License

Apache-2.0. The vendored schema is the OpenTelemetry Authors', under the same licence; see
`NOTICE`.
