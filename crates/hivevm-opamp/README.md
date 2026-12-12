# hivevm-opamp

The protocol of the
[Open Agent Management Protocol](https://github.com/open-telemetry/opamp-spec) (OpAMP) for Rust,
without input or output. It is the wire layer — what any OpAMP server or agent needs before it
writes a line of its own:

- `hivevm_opamp::proto` — the protobuf messages (`AgentToServer`, `ServerToAgent`, …), generated
  with [prost](https://crates.io/crates/prost) from the specification's own schema, which ships
  inside this crate. No system `protoc` is needed: the schema is compiled with
  [protox](https://crates.io/crates/protox).
- `hivevm_opamp::frame` — the WebSocket message format (a varint header, then the protobuf message)
  and the specification's default message size limit.
- `hivevm_opamp::endpoint` — the endpoint's path and media type, and decoding a plain-HTTP body:
  gzip as the specification requires, with the size limit applied after decompression.
- `hivevm_opamp::uid` — the 16-byte `instance_uid`.
- `hivevm_opamp::attributes` — the attribute keys an `AgentDescription` is read by, and accessors
  over them.

It holds the protocol logic of both sides as well, without input or output:

- `hivevm_opamp::client` — an agent's protocol state machine: which fields a report carries, under
  the server's Capability Set, and what a reply means for the protocol. A `Session` the program
  implements is what a driver calls, and `ReportSink` and `StopSignal` are what it is called with.
- `hivevm_opamp::server::protocol` — a report's `sequence_num`, a reported component map taken in,
  the component map asked for once per hash, and the `Unavailable` and `BadRequest` replies, over
  values the program keeps.

The crate has no feature and depends on prost, uuid and flate2 alone. It reads no clock, sets no
timer, opens no socket and logs nothing: what a caller may want to log, such as an error the server
reported, it returns. A program brings its own input and output, or takes the drivers of
[hivevm-opamp-connect](https://crates.io/crates/hivevm-opamp-connect), which connect an agent and
serve an endpoint over either transport.

## Versions

The crate's version follows the specification's: `0.20.x` is generated from opamp-spec `v0.20.0`,
and `hivevm_opamp::BASELINE` says so at run time. The patch number is the crate's own. A breaking
change — including a new `prost` minor version, since `prost` types are part of this API — comes
only with the next specification release, once the crate is published. Before its first release on
crates.io, a breaking change lands at the current version.

This crate is developed as part of [OpAMP Fleet](https://github.com/mbrigl/opamp-fleet), whose
Server and Client are built on it.

## License

Apache-2.0. The vendored schema is the OpenTelemetry Authors', under the same licence; see
`NOTICE`.
