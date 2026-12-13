# DEV-ten-crates-drivers-apart: The workspace's libraries cut by concern, named `hivevm-`, free of this project, with typed errors and versioned with the application, the OpAMP protocol without input or output in `hivevm-opamp` and its drivers in `hivevm-opamp-connect`, `fleet-core` as this project's shared vocabulary, an operator tool that depends on neither end, and a strict parse of the configuration

- **Status:** 🟢 accepted
- **Date:** 2026-12-12
- **Deciders:** Markus Brigl
- **Applies to:** Cargo.toml, `crates/hivevm-opamp/` (its manifest and `[features]`, `build.rs`, `src/`, `LICENSE`, `NOTICE` and `README.md`), `crates/hivevm-opamp-connect/` (its manifest and `[features]`, `src/`, `tests/`, `LICENSE` and `README.md`), `crates/hivevm-transport/`, `crates/hivevm-tls/`, `crates/hivevm-pki/`, `crates/hivevm-nofollow/`, `crates/hivevm-archive/`, crates/fleet-core/ and the items that leave or enter it, every OpAMP connection and listener of `crates/fleet-server/` and `crates/fleet-agent/` (the Server's two planes, the Client's upstream connection and its verification probe, the Gateway's downstream endpoint and upstream pool, the Supervisor Endpoint), every HTTPS client of the Client, the Gateway and the operator tool, every retry the Client spreads with the backoff, `AgentState` in `crates/fleet-agent/src/supervisor/agent.rs`, the Client's `Session` in `crates/fleet-agent/src/connection/transport.rs`, crates/fleet-agent/src/lib.rs and main.rs, crates/fleet-tools/, the bundled UI under crates/fleet-server/static/, the strict parse of server.toml and supervisor.toml, the per-feature lint and the link checks in `scripts/check-rust.sh` and `README.md`, the crate lists of `scripts/check-client-platform.sh`, `scripts/check-build-hardening.sh`, `scripts/sensor-changelog.sh` and `.github/workflows/release.yml`, the dependencies of `fuzz/Cargo.toml`, the crate rules and the rules of the core of `hivevm-opamp` in `crates/fleet-core/tests/dependency_direction.rs`, the public interface, rustdoc and error types of every library crate, the mapping of a library's error in `crates/fleet-core/src/error.rs`, `crates/fleet-agent/src/error.rs`, `crates/fleet-server/src/trust/error.rs` and `crates/fleet-tools/src/error.rs`, every new library crate, and every new crate, module placement or dependency, the `[dependencies]` of `crates/fleet-tools/Cargo.toml`, and every `pub use` of a library's item or of a dependency's crate in a library
- **Role:** toolchain

## Context

**What the human asked for on 2026-12-09.** The OpAMP protocol, and the transport with its TLS
and certificates, each stand on their own, with a layer of their own that joins them. The aim
then was order in the project's own code.

**What the human asked for on 2026-12-12.** A strict separation of the code's functions, so that
parts can be taken out as libraries. The libraries are meant for two uses: the human's other
projects, and publication on crates.io. Both need a stable interface that names nothing of this
product. The human named four areas as candidates:

- process supervision;
- packages and self-update;
- storage backends;
- PKI, the CA and PKCS#11.

[`docs/SPECIFICATION.md`](../SPECIFICATION.md) carries the wish as Q-8: the protocol and its
drivers, the transport, TLS, certificates, and the file and archive handling are crates that name
nothing of this project and report their errors as types of their own, so another project can
take them from the registry. This record serves Q-8, and the order in the code asked for on
2026-12-09.

**The protocol apart from its drivers.** Until 2026-12-09, the protocol crate without a feature
was the wire layer: `proto`, `frame`, `endpoint`, `uid`, `attributes` and `BASELINE`, on `prost`,
`uuid` and `flate2` alone. Its drivers sat behind the features `client` and `server`, and a
feature keeps the direction by convention only: with the feature on, nothing stops a `use` of the
transport in the wrong module. The state machines were nearly free of input and output already.
Read on 2026-12-09 at `88e393fc8`:

- `client::protocol` named `tracing` for three lines: an error the Server reported, a
  server-assigned identity it adopts, and a malformed one it ignores.
- `server::protocol` named only the protocol crate and the standard library.
- The client's `Session`, `ReportSink`, `StopSignal`, `AfterReply` and `Ended` named no runtime.
- The server's `Handler` is shaped by its transport: `Rejection` is an axum response, and
  `RequestInfo` carries the request's HTTP headers.

The human decided on 2026-12-09:

1. The protocol logic, `client::protocol` and `server::protocol`, with the client's traits, is in
   the featureless core. The core logs nothing: what `client::protocol` logged, it reports in
   `Received`, and the caller of `receive` logs it.
2. The drivers, `client::ws`, `client::http`, `client::connection` and `server` with its
   `Handler`, are in a crate of their own, today `hivevm-opamp-connect`. The protocol crate has no
   feature. The crate boundary lets the compiler decide the direction.
3. The core takes the time as an argument. It reads no clock and sets no timer.
4. The backoff stays in `hivevm-transport`. The Server's S3 store (`s3.rs`) and its fleet state
   (`fleet.rs`, `fleet/ownership.rs`), and the Client's package downloads (`packages/mod.rs`) and
   Supervisor restarts (`supervisor/process.rs`) take it too.

**What an analysis of `main` at `0eb35bee7` found on 2026-12-12.** Three read-only surveys
measured the crates, their modules and the edges between them.

- **The five publishable crates were cut well, but their surface blocked a publication.** What
  blocked them:
  - the `fleet-` prefix of three of them;
  - ADR identifiers and links into `docs/adr/` in their rustdoc;
  - the words Server, Client, Gateway and register in that rustdoc;
  - about fifty public functions that return `Result<_, String>`;
  - two `pub use` of a dependency's crate, `zeroize` in `hivevm-opamp-connect` and
    `tokio_tungstenite` in `hivevm-transport`;
  - `hivevm_pki::issue::read_key`, which opens a file;
  - a message in `fleet-util`'s `archive` that names `supervisor.toml`.
- **`fleet-util` was cut by who uses an item.** An item moved to `fleet-core` when the Server came
  to use it, and back when the Server stopped. A library's boundary has to hold while its users
  change, so that rule is the opposite of what one needs. Two of its items are generic:
  `nofollow`, the file operations that follow no link, and `archive` with `tree`, the unpackers
  and the links a tree keeps. The packers of the same formats sit in `fleet-tools`.
- **`fleet-core` is mostly this project's shared vocabulary:** the host URI, the proofs, the
  package statements, the naming and ending rules, the `supervisor.*` keys and the revocation
  list. A codec sits beside it, `pkcs12`, which seals and opens a PKCS#12 file. An adapter sits
  there too, `pkcs11`, and so do generic helpers: `rate`, `version` with a git build script, and
  `audit_chain`.
- **Code is written twice.** Ed25519 verification of a statement appears four times, in the
  Client, the Server's configuration and `fleet-core`. A private directory is created by three
  copies, in the Server, the Client and the operator tool. The ML-DSA-65 lengths appear in three
  crates.
- **The Client's modules are tangled.** 11 of its 13 top-level modules sit in one cycle.

**The human's choices on 2026-12-12:**

- one own prefix for all libraries, `hivevm-`;
- the libraries stay in this workspace and are published from it until their interfaces are
  stable;
- the rename comes first, so nothing moves twice;
- errors are `thiserror` enums;
- the libraries carry the application's version, except `hivevm-opamp`, whose version stays the
  Baseline's;
- `fleet-util` is dissolved, and `fleet-core` stays.

The inner layering of the application crates is a separate decision, taken up before the
Client's process supervision is extracted.

**Where the code stands.** The cut has landed (2026-12-13). The seven libraries are
`hivevm-opamp`, `hivevm-opamp-connect`, `hivevm-transport`, `hivevm-tls`, `hivevm-pki`,
`hivevm-nofollow` and `hivevm-archive`, and all but `hivevm-opamp` take the workspace's version.
`fleet-util` is dissolved, and the items it held moved:
- `fleet_util::nofollow` to `hivevm_nofollow`, with the one private-directory creation, and
  `crates/fleet-util/src/nofollow.rs` to `crates/hivevm-nofollow/src/lib.rs`;
- `fleet_util::archive` to the root of `hivevm_archive` and `fleet_util::tree` to
  `hivevm_archive::tree`, `crates/fleet-util/src/archive.rs` to
  `crates/hivevm-archive/src/lib.rs` and `crates/fleet-util/src/tree.rs` to
  `crates/hivevm-archive/src/tree.rs`; the packers of `crates/fleet-tools/src/package.rs` to
  `hivevm_archive::pack`;
- `fleet_util::password` and `fleet_util::identity` to `fleet_core::password` and
  `fleet_core::identity`, in `crates/fleet-core/src/`;
- `pem_block` and the codec of `crates/fleet-core/src/pkcs12/file.rs` to `hivevm_pki::pkcs12`.

`hivevm_pki::issue::read_key` is gone: each program reads its key file. No library re-exports a
dependency's crate. Each library's errors are its own types, and its rustdoc cites no record. The
tests the Enforcement names decide the rules of clauses 26, 27 and 31.

**The version.** Clause 2 holds `hivevm-opamp`'s `MAJOR.MINOR` to the Baseline's and lets a
breaking change wait for the next Baseline. Moving the drivers out broke the protocol crate's API.
`crates.io`'s index, queried on 2026-12-09, registered no crate named `opamp`, so no registry user
held a version of it, and the move landed at `0.20.0`.

**How the workspace came to its crates.** The workspace began with six crates, the protocol crate
holding the whole OpAMP communication layer with its TLS and its listener. On 2026-12-07 the TLS
moved to a crate of its own, today `hivevm-tls`, and the certificate code to another, today
`hivevm-pki`. The same day the listener and the connect moved to a third, today
`hivevm-transport`. On 2026-12-09 the drivers moved to today's `hivevm-opamp-connect`. On
2026-12-12 the five libraries took their `hivevm-` names. Each step kept the clauses of the one
before under their numbers, so clauses 1 to 23 are the six-crate workspace's, clauses 24 to 28
came with the TLS and certificate crates, clause 29 with the transport crate, clause 30 with the
drivers' crate, and clause 31 with the libraries cut by concern.

**The paths the splits moved.** Clause 28 lets a record that names an old path govern the code at
its new one. The normalizations of 2026-12-10 and 2026-12-12 repointed every record in force. The
splits moved, old paths in the names of their day, new ones in today's:

- `crates/opamp/src/tls.rs` and `opamp::tls` to `crates/hivevm-tls/src/lib.rs` and the root of
  `hivevm_tls`, and `crates/opamp/src/tls/` to `crates/hivevm-tls/src/`;
- `ClientTls`, `Timeouts` and the HTTPS client builder of `crates/opamp/src/client/connection.rs`
  to `crates/hivevm-tls/src/client.rs`;
- `crates/fleet-core/src/x509.rs` and `fleet_core::x509` to `crates/hivevm-pki/src/lib.rs` and the
  root of `hivevm_pki`, and `crates/fleet-core/src/x509/` to `crates/hivevm-pki/src/`; the host
  URI and its reading stayed in `fleet_core::host`;
- the decode of a request and the reading of a requested URI in `crates/fleet-core/src/csr.rs` to
  `crates/hivevm-pki/src/csr.rs`;
- `crates/opamp/src/server/listen.rs` and `crates/opamp/src/server/pace.rs` to
  `crates/hivevm-transport/src/server/`, as `hivevm_transport::server::listen` and
  `hivevm_transport::server::pace`;
- `crates/opamp/src/client/backoff.rs` and `opamp::client::Backoff` to
  `crates/hivevm-transport/src/client/backoff.rs` and `hivevm_transport::client::Backoff`;
- `opamp::client::retry_after_seconds` to `hivevm_transport::response::retry_after_seconds`;
- the opening of a WebSocket in `crates/opamp/src/client/ws.rs` (`open`, `open_each`, `connect`,
  `connect_from`, `Connect`, `Socket`, `Connector`) and the bounds of `Silence` to
  `crates/hivevm-transport/src/client/ws.rs` and `hivevm_transport::client::ws`;
- `Silence::of` and `Silence::WITHOUT_HEARTBEAT` to `hivevm_opamp_connect::client::ws::silence_of`
  and `hivevm_opamp_connect::client::ws::WITHOUT_HEARTBEAT`;
- the rest of `crates/opamp/src/client/ws.rs`, with `http.rs` and `connection.rs`, and
  `opamp::client::Connection`, to `crates/hivevm-opamp-connect/src/client/` and
  `hivevm_opamp_connect::client`, under the same names;
- `crates/opamp/src/server.rs` and `opamp::server`, but for `server::protocol`, to
  `crates/hivevm-opamp-connect/src/server.rs` and `hivevm_opamp_connect::server`;
- `crates/opamp/src/websocket.rs` and `random.rs` to `crates/hivevm-transport/src/`;
- the loopback rule of `crates/opamp/src/endpoint.rs` (`check_url`, `is_plaintext`, `host_of` and
  `is_loopback_literal`) to `crates/hivevm-transport/src/loopback.rs` and
  `hivevm_transport::loopback`;
- the tests of `crates/opamp/tests/server_listen.rs` that need no item of the protocol crate to
  `crates/hivevm-transport/tests/server_listen.rs`, and `crates/opamp/tests/server_endpoint.rs`,
  `server_listen.rs`, `client_connection.rs` and `ml_dsa_handshake.rs` to
  `crates/hivevm-opamp-connect/tests/`, under their names;
- the features `client`, `server` and `post-quantum` of the protocol crate to
  `hivevm-opamp-connect`;
- on 2026-12-12, `crates/opamp/`, `crates/opamp-connect/`, `crates/fleet-transport/`,
  `crates/fleet-tls/` and `crates/fleet-pki/`, with their Rust names, to `crates/hivevm-opamp/`,
  `crates/hivevm-opamp-connect/`, `crates/hivevm-transport/`, `crates/hivevm-tls/` and
  `crates/hivevm-pki/` and the matching `hivevm_` names.

`client::protocol`, `server::protocol`, and `Session`, `ReportSink`, `StopSignal`, `AfterReply`
and `Ended` of `crates/hivevm-opamp/src/client/mod.rs` kept their paths within the protocol crate.

## Decision

We will keep the OpAMP protocol in `hivevm-opamp` without input or output and drive it over the
network from `hivevm-opamp-connect`. We will cut the workspace's libraries by concern, name each
`hivevm-<concern>`, keep their interfaces, documentation and errors free of this project, give
each typed errors, and version them with the application, `hivevm-opamp` keeping the Baseline's
version.

A library is a crate another project uses as it stands. The workspace holds:

- `hivevm-opamp`, the OpAMP protocol: the wire layer and each side's protocol logic, without a
  feature, a runtime, a clock or a log.
- `hivevm-opamp-connect`, the protocol's drivers: behind `client` and `server` each side end to
  end, on the listener and connect of `hivevm-transport`. It builds its TLS with `hivevm-tls` from
  values the application hands it, never from a file or a configuration format of its own.
- `hivevm-transport`, the listener and the connect every end shares, below any protocol.
- `hivevm-tls`, the TLS every end shares and every HTTPS client.
- `hivevm-pki`, keys, certificate requests and certificates, with issuing behind a feature.
- `hivevm-nofollow`, the file operations that follow no link.
- `hivevm-archive`, which unpacks a package's artifact and keeps a tree's links, and packs them
  behind a feature.
- `fleet-core`, this project's shared vocabulary.
- `fleet-server`, the Server.
- `fleet-agent`, the Client, a library under a thin binary.
- `fleet-tools`, the operator tool, depending on neither end.

Both binaries hold their configuration to a strict parse.

1. **The core of `hivevm-opamp`, without features.** It consists of the wire layer, `proto`,
   `frame`, `endpoint`, `uid`, `attributes` and `BASELINE`, and of the protocol logic of both
   sides: `client::protocol` and `server::protocol`, with the client's `Session`, `ReportSink`,
   `StopSignal`, `AfterReply` and `Ended` (clause 30). `proto` is generated from the vendored
   Baseline schema with protox
   ([API-protocol-checked-by-two-oracles](API-protocol-checked-by-two-oracles.md)). The core
   depends on `prost`, `uuid` and `flate2` only. `hivevm-opamp` has no other part.

2. **The libraries are publishable, at the application's version.** The libraries are
   `hivevm-opamp`, `hivevm-opamp-connect`, `hivevm-transport`, `hivevm-tls`, `hivevm-pki`,
   `hivevm-nofollow` and `hivevm-archive` (clause 11). Each sets `publish = true`.
   - `hivevm-opamp` carries its metadata and opamp-spec's licence beside the schema.
   - Every library but `hivevm-opamp` carries the workspace's version, which is the application's.
   - The `MAJOR.MINOR` of `hivevm-opamp` is the Baseline's, and its patch number is its own. A
     breaking change waits for the next Baseline.
   - Before the first `cargo publish` of `hivevm-opamp`, no registry user holds a version of it. A
     breaking change then lands at the version it has, as the move of the drivers into
     `hivevm-opamp-connect` did (clause 30).
   - `fleet-core`, `fleet-server`, `fleet-agent` and `fleet-tools` set `publish = false`.
   - The maintainer decides the first `cargo publish` of each library.
   - `hivevm-pki` goes to the registry before `hivevm-tls`, `hivevm-tls` before
     `hivevm-transport`, `hivevm-transport` before `hivevm-opamp`, and `hivevm-opamp` before
     `hivevm-opamp-connect`. `hivevm-nofollow` and `hivevm-archive` may go at any point.

3. **The features of `hivevm-opamp-connect`, none on by default, each linted alone.**
   `hivevm-opamp` has no feature.
   - Without a feature, `hivevm-opamp-connect` depends on `hivevm-opamp`, `hivevm-transport` and
     `prost`, which encodes the protocol's messages.
   - `client` adds `tokio`, `tracing`, `zeroize`, `tokio-tungstenite`, `futures-util`, `reqwest`,
     `rustls`, `hivevm-tls` with its `client` feature, and `hivevm-transport` with its `client`
     feature.
   - `server` adds `tokio`, `tracing`, `axum`, `tokio-tungstenite`, `futures-util`, and
     `hivevm-transport` with its `server` feature. The upgrade that takes a connection through
     `hyper` is `hivevm-transport`'s paced upgrade, so `hivevm-opamp-connect` names neither
     `hyper` nor `hyper-util`.
   - `hivevm-opamp-connect` and `hivevm-transport` have no `post-quantum` feature, and name
     neither `ml-dsa` nor `libcrux-ml-kem`; that feature lives in `hivevm-tls` and `hivevm-pki`
     alone ([DEV-post-quantum-in-tls-pki](DEV-post-quantum-in-tls-pki.md)).
   - Its tests take `flate2` as a dev-dependency, to send a body under gzip as an Agent would.
   - `tokio-tungstenite` is the client's own WebSocket library, so both sides frame alike.
   - The lint runs `hivevm-opamp` with no feature.
   - The lint runs `hivevm-opamp-connect` with no feature, with `client` and with `server`.
   - The lint runs `hivevm-transport` with no feature, with `response`, with `client` and with
     `server`.
   - The lint runs `hivevm-tls` with no feature, with `client`, with `post-quantum` and with both.
   - The lint runs `hivevm-pki` with no feature, with `issue`, with `post-quantum` and with both.
   - docs.rs builds each crate with all features.

4. **`hivevm-tls` is the TLS every end shares.**
   - It installs the ring provider, never a system library
     ([SEC-tls13-bounded-input-capped-waits §5](SEC-tls13-bounded-input-capped-waits.md)).
   - Its provider orders the suites as
     [SEC-suites-prefer-256-bit-keys](SEC-suites-prefer-256-bit-keys.md) decides.
   - With `post-quantum`, its provider offers the group X25519MLKEM768 as
     [SEC-key-exchange-hybrid-ml-kem](SEC-key-exchange-hybrid-ml-kem.md) decides.
   - It reads certificates and a private key from PEM bytes. An empty result is an error.
   - It carries an `Identity`, a certificate chain and its key as PEM.
   - The key of an `Identity` is a `Zeroizing<Vec<u8>>`, so it is overwritten when the `Identity`
     is dropped.
   - It opens no file.
   - Every rustls configuration it builds speaks TLS 1.3 alone.
   - The process-wide provider carries the TLS 1.3 suites and no other. So a TLS stack that
     builds its own configuration, such as `reqwest`'s, cannot negotiate TLS 1.2 either.
   - `hivevm-opamp-connect` always builds the `wss://` connector with `hivevm-tls` and never
     leaves it to the WebSocket library. So TLS 1.3 holds even in an application that never
     installed the provider.

   This is the specification's floor (Q-3). The application cannot lower it.

5. **The server endpoint.** `hivevm_opamp_connect::server` serves both transports on one path. It
   applies the media type, gzip, the limit in both directions, the framing, the 1009 close and the
   per-connection loop, with the rules of `hivevm-opamp`'s `endpoint` and `frame`.
   - The application implements `Handler`: its `Outbound`, the side that sends a WebSocket
     messages unasked, and `on_connecting`, `on_message`, `on_outbound`, `on_unreadable`,
     `closing`, `on_closed` and `on_unsent`. `Handler`, `Outbound`, `Reply`, `Rejection`,
     `RequestInfo` and `Settings` stay with the endpoint in `hivevm-opamp-connect`: a `Rejection`
     is an axum response, and a `RequestInfo` carries the request's HTTP headers.
   - `router` returns an axum `Router`. The application may add routes and admission layers to it.
   - The WebSocket upgrade is an axum route. `hivevm-transport`'s paced upgrade answers the
     handshake and takes the connection through hyper's upgrade (clause 29).
   - The paced upgrade frames the connection with `tokio-tungstenite` over `hivevm-transport`'s
     reader that follows the frame headers as they arrive. So it knows whether a data message has
     begun and how much of it has come, apart from the control frames between its fragments.
     `hivevm-opamp-connect` reads OpAMP messages from that socket. This serves the pace floor
     ([SEC-tls13-bounded-input-capped-waits §18](SEC-tls13-bounded-input-capped-waits.md)).

6. **The server listener.** `hivevm_transport::server::listen` builds the rustls `ServerConfig`
   with `hivevm-tls` from a certificate, a key and a client-certificate rule. The rule is none,
   optional, or required against a CA. It sets the ALPN protocols.
   - `serve` runs a router on a bound listener with two bounds:
     - a 30-second header read, with the timer it needs
       ([SEC-tls13-bounded-input-capped-waits §15](SEC-tls13-bounded-input-capped-waits.md));
     - a 10-second TLS handshake
       ([SEC-tls13-bounded-input-capped-waits §16](SEC-tls13-bounded-input-capped-waits.md)).
   - `serve` puts the verified peer certificate and the peer address into every request, on every
     listener it serves.
   - A handle shuts listeners down. One handle may drain several. The application states how long
     a drain may take.
   - `serve` refuses to listen without TLS on any address but the loopback literals `127.0.0.1`
     and `::1` (Q-1).
   - Every OpAMP listener of this project serves through it: the Server's two planes, the
     Gateway's downstream endpoint and the Supervisor Endpoint.
   - `hivevm-opamp-connect` hands out a router and no listener. The application serves
     `hivevm-opamp-connect`'s router on `hivevm-transport`'s listener.

7. **The client state machine and its session.** `hivevm_opamp::client::protocol` decides which
   fields a report carries and what a reply means. It depends on nothing but `hivevm-opamp` and
   the standard library, and it sits in the core of `hivevm-opamp` (clause 1).
   - It logs nothing. What it used to log, an error the Server reported, a server-assigned
     identity it adopted and a malformed one it ignored, it reports in `Received`, and the caller
     of `receive` logs it.
   - The application implements `Session` for one connection carrying any number of Agents:
     `connected`, `routine`, `owed`, `on_reply`, `after_reply`, `changed`, `exchange_failed`,
     `stop` and `goodbyes`.
   - `Session`, `AfterReply`, `Ended`, `ReportSink` and `StopSignal` are public items of the core,
     at `hivevm_opamp::client`. A driver of another stack can implement them without
     `hivevm-opamp-connect`.
   - The drivers are `hivevm-opamp-connect`'s (clause 30). Both take their backoff, the reading of
     a `Retry-After` and, on a WebSocket, the opening and `Silence` from `hivevm-transport`
     (clause 29). What a refusal, its `Retry-After` or an `Unavailable` means to the session stays
     in the core of `hivevm-opamp`.

8. **The client connection.** The application describes a connection as
   `hivevm_opamp_connect::client::Connection`. The description holds the endpoint, the
   `Authorization` value, the message limit, the heartbeat and the poll interval. It holds a
   `hivevm-tls` `ClientTls` with the trust anchors and the identity as PEM.
   `hivevm_opamp_connect::client` builds everything from that description.
   - It picks the transport by scheme.
   - It takes the rustls configuration for `wss://` from the `ClientTls`.
   - It takes the HTTP client for `https://` from the `ClientTls`. That client follows no
     redirect, times out after 30 seconds and offers TLS 1.3 alone.
   - It marks the credential sensitive.
   - It refuses `ws://` and `http://` to any host but the loopback literals `127.0.0.1` and `::1`,
     before it connects (Q-1), by `hivevm-transport`'s loopback rule.
   - A host name is never loopback, not even `localhost`, because a name can be made to resolve
     anywhere.
   - The same description drives three things:
     - the connection;
     - the one-shot probe that proves offered settings
       ([SEC-connection-settings-never-plaintext](SEC-connection-settings-never-plaintext.md));
     - a single WebSocket for a caller that drives its own socket, such as the Gateway's upstream
       pool.
   - `hivevm-transport` opens the WebSocket, within its bounds. `hivevm-opamp-connect` hands it
     the endpoint, the headers and the connector it built from the description.
   - The description holds the proxy of
     [CLT-proxy-tunnel-in-fleet-transport](CLT-proxy-tunnel-in-fleet-transport.md), as
     `Connection.proxy`. `hivevm-transport` carries out the decision and the tunnel.

9. **What stays with the application is the policy and its sources.**
   - The application decides which files hold the material, which identity is in force, which
     credential is sent and when it rotates.
   - It parses `server.toml` and `supervisor.toml`.
   - It persists and merges connection settings
     ([SEC-connection-settings-never-plaintext](SEC-connection-settings-never-plaintext.md)).
   - It runs the CSR flow and the CA, and it decides admission
     ([SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md)).
   - Its `AgentState` keeps the Client's decisions over one protocol state machine.
   - Its flows after a reply run in this order: connection settings, certificate, packages, the
     self-update restart, the Supervisor set
     ([CLT-self-update-one-lifecycle](CLT-self-update-one-lifecycle.md)).
   - Connection settings come before the certificate because an offer may carry the certificate a
     request asked for. A request queued before the offer is taken in would ride the next
     connection and be signed again.

10. **Every surface gets the same listener and connect.** The suites of the three surfaces and of
    the Client run on the code in `hivevm-opamp`, `hivevm-opamp-connect`, `hivevm-transport` and
    `hivevm-tls`. Because one listener and one connect serve every surface:
    - The Gateway's downstream listener and the Supervisor Endpoint have the header-read and
      handshake bounds the Server has.
    - A plaintext Gateway drains for a bounded time on shutdown, as a TLS one does.
    - The Operator plane and the plain listeners carry the peer address and the peer certificate
      into their requests too. Nothing there reads them.
    - The probe of offered settings applies the message limit and marks the credential sensitive,
      as the long-running connection does.
    - Neither end offers or accepts TLS 1.2 (clause 4).
    - Plaintext off the loopback is refused rather than warned about (clauses 6 and 8).

11. **One workspace, one lockfile, one toolchain.** The crates are:
    - `crates/hivevm-opamp`, the protocol library, without input or output;
    - `crates/hivevm-opamp-connect`, the library of the protocol's drivers;
    - `crates/hivevm-transport`, `crates/hivevm-tls` and `crates/hivevm-pki`, the transport, TLS
      and certificate libraries;
    - `crates/hivevm-nofollow` and `crates/hivevm-archive`, the file and archive libraries
      (clauses 16 and 17);
    - `crates/fleet-core`, this project's shared vocabulary;
    - `crates/fleet-server`, `crates/fleet-agent` and `crates/fleet-tools`.

    Each library is named `hivevm-<concern>`, its directory `crates/hivevm-<concern>`, its Rust
    name `hivevm_<concern>`. `[workspace.dependencies]` pins each version once.
    `rust-toolchain.toml` pins the compiler. A further crate needs a concrete need a module cannot
    meet: compile time, reuse, or a dependency boundary. Hexagonal seams live as modules first.

12. **`tokio` and `tracing`.** Both ends run the multi-threaded `tokio` runtime. They log with
    `tracing` and `tracing-subscriber`, structured. `serde` serves the REST API's JSON and the
    configuration files.

13. **`axum` is the workspace's HTTP server stack.**
    - The Server's OpAMP endpoint, REST API and UI are axum routes in one router, upgrades
      included.
    - The OpAMP endpoint's upgrade is an axum route whose connection `hivevm-transport`'s paced
      upgrade takes over through hyper for `hivevm-opamp-connect` (clause 5). So axum's `ws`
      feature is off.
    - The OpAMP endpoint of the Server, of the Gateway and of the Supervisor Endpoint is
      `hivevm_opamp_connect::server`'s. The listener it is served on is `hivevm-transport`'s
      (clauses 5 and 6).
    - [SEC-tls13-bounded-input-capped-waits §7](SEC-tls13-bounded-input-capped-waits.md) and
      [SEC-tls13-bounded-input-capped-waits §14](SEC-tls13-bounded-input-capped-waits.md) decide
      which listeners exist.

14. **The bundled UI is static files embedded in the Server binary.** The UI is plain HTML, CSS
    and JS under `crates/fleet-server/static/`, embedded with `include_str!`. It needs no frontend
    toolchain. The REST API is the contract, and the UI is one client of it.

15. **CI enforces the Definition of Done on this stack.**
    - On Linux, CI builds the workspace and runs its tests under cargo-nextest and its doctests
      under `cargo test --doc` ([DEV-tests-run-by-nextest](DEV-tests-run-by-nextest.md)). It runs
      `cargo fmt --check` and `cargo clippy` with warnings denied.
    - CI also checks and tests the Client on Windows and macOS.
    - CI release-builds the Client on all three.
    - CI builds the Server on Linux only.

16. **A library holds one concern, and an item enters by what it does.** Who uses an item never
    decides its crate. What the Baseline defines goes to `hivevm-opamp` or `hivevm-opamp-connect`
    (clause 17). What clauses 24, 25 and 29 name goes to `hivevm-pki`, `hivevm-tls` or
    `hivevm-transport`.
    - `fleet-core` holds what is this project's and is shared by two of the Server, the Client and
      the operator tool. The operator tool counts here, because it makes what an end must accept.
      `fleet-core` is published by none of them (clause 2).
    - A generic item that a program or `fleet-core` holds stays where it is until a change takes
      it out. That change names a library of the form of clause 11, in a ticket that cites this
      clause. The surveyed candidates are the PKCS#11 adapter, the token bucket, the audit chain,
      the blob store, the OS service and the process runner. None of them is decided here.

    Adding code is ordinary work under this clause. Nothing enters to make a crate look less small.
    Review judges each addition by what it costs the crates that link it. A build dependency is
    the cheaper case, since it links into no artifact.

17. **What goes where.**
    - `hivevm-opamp`, always:
      - `proto` and `frame`, the generated types and the WebSocket framing
        ([API-protocol-checked-by-two-oracles](API-protocol-checked-by-two-oracles.md));
      - `uid`, the `instance_uid` type;
      - `attributes`, constants for the attribute keys of the semantic conventions:
        - the keys this project matches on: `SERVICE_NAME`, `SERVICE_INSTANCE_NAME`,
          `SERVICE_NAMESPACE`, `SERVICE_VERSION`, `OS_TYPE`, `OS_DESCRIPTION` and `HOST_ARCH`;
        - `SERVICE_PREFIX` and `SERVICE_INSTANCE_ID`;
        - the keys the Client writes of its host: `OS_NAME`, `OS_VERSION`, `OS_BUILD_ID`,
          `HOST_NAME`, `HOST_ID`, `HOST_CPU_MODEL_NAME`, `HOST_IP` and `HOST_MAC`;
        - the accessors over them; `string_value` states once that an empty string is not a value;
      - `endpoint`, with `OPAMP_PATH` (`/v1/opamp`), `PROTOBUF_CONTENT_TYPE`, `is_protobuf`, and
        `decode_body`. `decode_body` applies the Baseline's gzip MUST and enforces the size limit
        *after* decompression. Its `BodyError` separates unsupported encoding, undecodable gzip and
        too large;
      - `client::protocol`, an Agent's protocol state machine, with `Session`, `ReportSink`,
        `StopSignal`, `AfterReply` and `Ended`;
      - `server::protocol`, the sequence of a report, the merge of available components and the
        replies a refusal and a bad request take;
      - what a refusal and its `Retry-After` mean to a session.
    - `hivevm-opamp-connect`, behind its features:
      - the server endpoint with its WebSocket upgrade, `Handler` and the types around it;
      - an Agent's connection, the two transports' drivers and the probe;
      - the framing of a WebSocket connection, by `hivevm-opamp`'s `frame`.
    - `hivevm-tls`, `hivevm-pki` and `hivevm-transport`: what clauses 24, 25 and 29 name. The
      path-based wrappers of their readers and the error wording stay in each end, where what the
      file means is known.
    - `hivevm-pki`, behind its `pkcs12` feature: the PKCS#12 codec, `seal` and `open` over bytes,
      and the PEM writer `pem_block`, which writes one PEM block in a buffer wiped on drop
      ([SEC-secrets-wiped-client-copies-locked](SEC-secrets-wiped-client-copies-locked.md)).
    - `hivevm-nofollow`: `nofollow`, the file operations that follow no link
      ([CLT-accounts-network-and-sysusers](CLT-accounts-network-and-sysusers.md)).
    - `hivevm-archive`:
      - `archive`, the unpackers of a package's artifact and the 7z Unix-mode convention, by which
        the Client installs
        ([PKG-signed-packages-and-delivery](PKG-signed-packages-and-delivery.md));
      - `tree`, the links a kind's tree package keeps, which the Client creates
        ([OPS-operator-program-fleetctl](OPS-operator-program-fleetctl.md));
      - behind its `pack` feature, the packers of the same formats, from
        `crates/fleet-tools/src/package.rs`. Only the operator tool turns on `pack`.
    - `fleet-core`:
      - `attributes`, this project's own `supervisor.*` keys, which the Client states and the
        Server reads: `SUPERVISOR_PREFIX`, `SUPERVISOR_KIND_PREFIX` and
        `SUPERVISOR_PACKAGE_VERSION`
        ([CLT-agent-and-gateway-measures](CLT-agent-and-gateway-measures.md));
      - `version`, the version helper
        ([OPS-cargo-decides-product-version](OPS-cargo-decides-product-version.md));
      - `platform`, the platform alias table
        ([PKG-signed-packages-and-delivery](PKG-signed-packages-and-delivery.md));
      - `package`, the statements a package signature and a floor signature cover; the operator
        tool signs them and the Client verifies them
        ([PKG-versions-high-water-mark-floor](PKG-versions-high-water-mark-floor.md));
      - `ending`, the rule that says when a certificate is ending, as plain date arithmetic
        without a dependency
        ([OPS-operator-program-fleetctl](OPS-operator-program-fleetctl.md));
      - `naming`, what a certificate is called, which the Server and the operator tool apply alike
        ([OPS-operator-program-fleetctl](OPS-operator-program-fleetctl.md));
      - `pkcs12`, the bootstrap certificate's file under this project's rules, sealed and opened
        by the codec of `hivevm-pki`
        ([SEC-bootstrap-certificates-and-enrolment](SEC-bootstrap-certificates-and-enrolment.md));
      - `password`, with `read_password_file`, which reads the first line of a password file;
      - `identity`, with `BootstrapIdentity`, a certificate and its key as PEM, and its opening
        from a bootstrap PKCS#12 file
        ([SEC-bootstrap-certificates-and-enrolment](SEC-bootstrap-certificates-and-enrolment.md),
        [SEC-secrets-wiped-client-copies-locked](SEC-secrets-wiped-client-copies-locked.md));
      - `host`, `csr`, `renewal` and `bootstrap_proof`: the URI that names a client certificate's
        host and its reading, and the proofs a renewal and an enrolment request carry in their
        CSR. The Server and a Gateway read them alike, through `hivevm-pki`
        ([CLT-modes-and-gateway](CLT-modes-and-gateway.md));
      - `rate`, the token buckets a sender is counted in on the Server and on a Gateway
        ([SEC-tls13-bounded-input-capped-waits](SEC-tls13-bounded-input-capped-waits.md),
        [CLT-gateway-rate-limits-hosts](CLT-gateway-rate-limits-hosts.md));
      - `revocation_list`, the path and the body of the list of revoked certificates the Server
        hands a Gateway and the Gateway reads
        ([SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md),
        [CLT-modes-and-gateway](CLT-modes-and-gateway.md));
      - `audit_chain`, the link of an audit record's hash chain, which the Server's record and the
        Client's share ([SEC-append-only-audit-record](SEC-append-only-audit-record.md),
        [SEC-client-audit-record-chained](SEC-client-audit-record-chained.md));
      - `pkcs11`, behind its feature, what the Server's token adapter and the operator tool alike
        do on a PKCS#11 token
        ([SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md),
        [OPS-operator-program-fleetctl](OPS-operator-program-fleetctl.md)).

      The value and its reader are two modules, so a core module of the Client may name the value
      ([DEV-ports-and-adapters](DEV-ports-and-adapters.md)).

18. **What the measurement leaves where it is.** These items exist once, so they stay in their
    end:
    - the Server's router and admission;
    - the Server's CA, whose use cases in `fleet-server` issue through `hivevm-pki`;
    - the Client's CSR flow and the persistence of its connection settings;
    - the choice of which TLS and credential material each end hands `hivevm-opamp-connect`,
      `hivevm-transport` and `hivevm-tls`;
    - the Server's `attr_map`, a decision about the REST view.

    A later measurement that finds one written twice moves it under clause 16.

19. **The Client is a library with a thin binary on top.** `crates/fleet-agent/src/lib.rs`
    declares the module tree. `src/main.rs` keeps only what starting a process needs: parsing the
    command line, handing off to the daemon or the `service` verbs, and the exit code.

20. **Visibility is widened by need.** An item becomes `pub` when a test or another workspace
    target has to reach it. `pub` in the Client means "another target here reaches it", not a
    published interface. An item stays private where widening would expose an invariant only its
    module can hold. Then the test moves to where it can see the item.

21. **Tests reach what they test through the library.**
    - Integration tests import constants rather than restating them.
    - A test that spawns a real program spawns the Client's own cross-platform stubs instead of a
      shell: `stub_agent` and `stub_crasher`, under `crates/fleet-agent/src/bin/`. So the test
      runs on all three platforms.
    - A `#[cfg(unix)]` gate sits only on what is genuinely a Unix fact, such as a file mode.
    - The stubs stay in `fleet-agent`, because `CARGO_BIN_EXE_*` resolves only inside the crate
      that declares them.

22. **The operator tool is its own crate, depending on neither end.** `crates/fleet-tools`
    produces `opamp-fleetctl`
    ([OPS-operator-program-fleetctl](OPS-operator-program-fleetctl.md)) and has no library.
    - Its `[dependencies]` must not name `fleet-agent` or `fleet-server`, in any target table.
    - Its `[dependencies]` must not name `hivevm-opamp` or `hivevm-opamp-connect`. The tool speaks
      no OpAMP.
    - It uses `hivevm-tls`, `hivevm-pki`, `hivevm-transport` with its `response` feature alone,
      `hivevm-nofollow`, `hivevm-archive` with `pack`, and the items of `fleet-core` that clause
      17 names, rather than restating them.
    - It reads the operator's PKCS#12 file and its password file with the readers the Client uses
      for its own.
    - Its `[dev-dependencies]` may name `fleet-agent` and `fleet-server`. Its integration tests
      may run the real Server and the real Client on what the tool wrote.
    - Nothing in `fleet-agent`, `fleet-server`, `fleet-core` or a library depends on
      `fleet-tools`.

    The tool-only dependencies, such as the 7z writer and the release listing, are `fleet-tools`'
    own or stand behind a feature only the tool turns on, such as `hivevm-archive`'s `pack`. So
    `cargo build -p fleet-agent` does not build them. The code that makes the fleet's certificate
    authorities lives in `fleet-tools` too. No end runs it.

23. **A configuration that does not parse fails startup, loudly.**
    - Every setting has a documented default.
    - The parse rejects unknown keys, with `deny_unknown_fields` or the equivalent strict parse for
      a `[[supervisor]]` block's kind-specific keys.
    - An invalid value or a half-written setting is an error that names it.
    - The same holds for a file a binary reads at startup to restore its state. One that does not
      parse fails startup rather than being skipped or silently defaulted.

24. **`hivevm-pki` holds keys, certificate requests and certificates.** It took the certificate
    code of `fleet-core` and the generic half of `fleet_core::csr`.
    - Without a feature, it holds:
      - the rules of a serial and a name: `name_hash`, `normalize_serial` and the 20-octet bound;
      - `read`, the reading of a certificate, its issuer and serial, `verify` of a signature, and
        `Ca` with `issued`;
      - `key`, a host or CA key of either kind, with its PEM, public key, fingerprint and
        signature;
      - `csr`, the strict decode of a request and the reading of a URI it requests.
    - In every build, `ml_dsa` holds the ML-DSA-65 key, its system-random adapter, the reading
      and building of a request, `verify`, and the subject and SAN types its `Authority` and
      `Leaf` take, and answers whether the build carries ML-DSA-65. Only the code that links
      `ml-dsa` and `x509-cert` stands behind `post-quantum`; without it each ML-DSA-65 operation
      fails ([DEV-post-quantum-in-tls-pki §4](DEV-post-quantum-in-tls-pki.md)).
    - Behind `issue`, it holds what signs a certificate:
      - `issue`, with the random serial, the clock skew, the leaf by its role and the authority
        built from a CA's certificate and key; the reading of a key file goes to the programs
        (clause 27);
      - the ML-DSA-65 `Authority` and `Leaf`, which sign only where `post-quantum` is on as
        well.
    - Behind `pkcs12`, it holds the PKCS#12 codec and `pem_block` (clause 17).
    - The Server and the operator tool turn on `issue`.
    - The Client must not turn on `issue` in a normal dependency table. Its tests may.
    - A default build of `hivevm-pki` carries no ML-DSA code.

25. **`hivevm-tls` holds the TLS and builds every HTTPS client.** It took the TLS of the protocol
    crate and the TLS half of its client connection.
    - Without a feature, it holds the provider, the TLS 1.3 builders, the PEM readers, the root
      store and `Identity` (clause 4).
    - In every build, `ml_dsa` and its public items stand, and `hivevm-tls` answers whether its
      provider offers X25519MLKEM768 and whether it verifies and loads ML-DSA-65
      ([DEV-post-quantum-in-tls-pki §4](DEV-post-quantum-in-tls-pki.md)). Behind `post-quantum`,
      it holds:
      - `x25519_mlkem768`, the hybrid group, with `libcrux-ml-kem`;
      - ML-DSA-65 in the provider: the verification algorithm and the key provider;
      - the strict ML-DSA anchor rule
        ([SEC-agent-plane-ml-dsa-chains §11](SEC-agent-plane-ml-dsa-chains.md)).
    - Its `ml_dsa` loads and signs with the ML-DSA-65 key of `hivevm-pki`. It restates no key
      code.
    - Behind `client`, it holds `ClientTls`, `Timeouts` and the HTTPS client builder, with
      `reqwest` and `webpki-roots`.
    - Every HTTPS client of the Client, the Gateway and the operator tool comes from `ClientTls`.
      Each speaks TLS 1.3 alone, follows no redirect and is bounded by its `Timeouts`.
    - `hivevm-tls` builds no tunnel and decides no proxy. The `CONNECT` tunnel and the proxy
      decision of
      [CLT-proxy-tunnel-in-fleet-transport](CLT-proxy-tunnel-in-fleet-transport.md) are
      `hivevm-transport`'s (clause 29).
    - A default build of `hivevm-tls` carries neither `ml-dsa` nor `libcrux-ml-kem`.

26. **The workspace crates depend in one direction, libraries on libraries alone.** A test
    decides each rule; the rules a test does not decide yet are those the Enforcement lists under
    "will".
    - No library names a `fleet-` crate.
    - `hivevm-pki` names no workspace crate.
    - `hivevm-tls` names no workspace crate but `hivevm-pki`. It names that one only behind
      `post-quantum`.
    - `hivevm-transport` names no workspace crate but `hivevm-tls`.
    - `hivevm-opamp` names no workspace crate.
    - `hivevm-opamp-connect` names no workspace crate but `hivevm-opamp`, `hivevm-tls` and
      `hivevm-transport`.
    - `hivevm-nofollow` and `hivevm-archive` name no workspace crate.
    - `fleet-core` names no workspace crate but `hivevm-pki`.
    - Every crate names an item of `hivevm-tls`, `hivevm-pki` or `hivevm-transport` by its own
      path. No crate re-exports one, `hivevm-opamp-connect` included.
    - No library has a `pub use` of a dependency's crate. A dependency's type in a signature is
      part of the interface and stays.

27. **A library names nothing of this project.** This holds for every library's shipped code, its
    rustdoc, its `README.md` and its error messages. None of them names:
    - the product or a `urn:opamp-fleet:` URI;
    - a configuration file or key of this project;
    - the roles Server, Client, Gateway or Supervisor as this project's;
    - an ADR identifier, or a link into `docs/`.

    Why a library chose something stays in `//` comments and in its tests, whose `Verifies:`
    markers cite the record.
    - A library reads no configuration format and depends on no crate of this project but other
      libraries (clause 26).
    - A library opens no file. The exceptions are `hivevm-nofollow` and `hivevm-archive`, whose
      concern is files. `hivevm_pki::issue::read_key` goes to the programs.
    - `hivevm-transport` names no item of `hivevm-opamp` or `hivevm-opamp-connect`. What a status,
      a message or a heartbeat means to OpAMP stays in `hivevm-opamp` or `hivevm-opamp-connect`.
    - What a certificate means to this project stays in `fleet-core`: the host URI and its
      reading, the proofs, the naming and the ending rule.

28. **An ADR that names a moved path governs the code at its new path.** Until a normalization
    restates the record, the map of the Context holds for every ADR in force. A session that
    touches a new path must read the ADRs that bind the old path. The binding sensor matches paths
    alone.

29. **`hivevm-transport` holds the listener and the connect every end shares, below any
    protocol.** It took these from the protocol crate:
    - the listener and the pace floors;
    - the backoff and the reading of a `Retry-After`;
    - the opening of a WebSocket and the bounds of a silent one;
    - the one WebSocket configuration, the private randomness and the loopback rule.

    What it holds, by feature:
    - Without a feature, it holds `loopback`, the rule that plaintext goes to the loopback IP
      literals `127.0.0.1` and `::1` alone (Q-1). A default build has no dependency.
    - Behind `client`, it holds:
      - `client::Backoff`, exponential from one second to a minute with equal jitter. It draws
        the first wait after a lost connection over a window, and it floors and caps a named wait
        ([SEC-tls13-bounded-input-capped-waits §4](SEC-tls13-bounded-input-capped-waits.md));
      - `client::ws::open`, the opening of a WebSocket, with the socket type `client::ws::Socket`
        and the connect error `client::ws::Connect`. One bound holds the name's resolution, and
        one bound holds each address in turn
        ([API-silent-websocket-is-ended §3](API-silent-websocket-is-ended.md));
      - `client::ws::Silence`, the ping and end bounds of a silent WebSocket;
      - `client::ws::Liveness`, the watch that reads a WebSocket and says, as `Live`, when to ping
        it and when to end it ([API-silent-websocket-is-ended](API-silent-websocket-is-ended.md)).
        The caller sends the ping and ends the connection itself. `hivevm-opamp-connect`'s
        WebSocket driver and the Gateway's upstream pool both watch their WebSocket with it;
      - `proxy` and `client::https`, the proxy of
        [CLT-proxy-tunnel-in-fleet-transport](CLT-proxy-tunnel-in-fleet-transport.md):
        - The decision whether a URL goes through the proxy, the `CONNECT` tunnel and the
          `Proxy-Authorization` value are `hivevm-transport`'s.
        - The tunnel is a small exchange of its own on the TCP stream. It adds no dependency.
        - On HTTPS, `hivevm-transport` sets a custom `reqwest` proxy on the builder of an HTTPS
          client that `hivevm-tls` hands out.
    - Behind `response`, it holds what a client reads of an HTTP response:
      - `response::read_within`, the read of a body into memory within a limit. It refuses a body
        whose `Content-Length` states more than the limit before it reads it. It stops at the first
        chunk past the limit. Its error, `response::ReadError`, says which of the two it was, or
        that the read failed, and each caller words the refusal itself;
      - `response::retry_after`, the `Retry-After` of a header map in delta-seconds;
      - `response::retry_after_seconds`, the reading of the value.
    - The operator tool may name `hivevm-transport` with `response` alone. It then links no
      WebSocket and no server stack through it.
    - `client::ws::open` takes neutral inputs: the endpoint, the headers of the upgrade request,
      the connector, the message limit, the bound and the local address. It takes no
      `hivevm_opamp_connect::client::ws::Settings`, which carries the heartbeat.
      `hivevm-opamp-connect` derives the bound from the heartbeat and hands it over.
    - `hivevm-opamp-connect` keeps what makes the bounds of a heartbeat, as
      `hivevm_opamp_connect::client::ws::silence_of`, and
      `hivevm_opamp_connect::client::ws::WITHOUT_HEARTBEAT`. What a heartbeat interval means is
      OpAMP's. A method of `hivevm-opamp-connect` cannot stand on a type of `hivevm-transport`, so
      `silence_of` is a function.
    - Behind `server`, it holds:
      - the listener of clause 6;
      - the floors of `server::pace` and the reader that follows WebSocket frame headers;
      - `server::upgrade`, the paced WebSocket upgrade:
        - `Upgrade::check` checks the opening handshake.
        - The application accepts or refuses from the request's headers and extensions.
        - `Upgrade::accept` answers the handshake and runs the application's session on a
          `Socket`.
        - The `Socket` reads through the frame reader. It holds each data message to the
          listener's floor and each write to the write floor. It closes in the listener's drain,
          and reads on after its close frame within a bound;
      - the set of upgraded sessions a drain closes.
    - The listener inserts these request extensions into every request it serves:
      - `ConnectInfo` with the peer address, and `PeerCertificate`;
      - `Pace`, the floor of the listener;
      - the write floor of the connection, where the listener holds one;
      - the set of upgraded sessions.

      The paced upgrade reads the last three from the request it upgrades. The write floor and the
      set of sessions are private to the crate.
    - With `client` or `server`, it holds the one configuration of every WebSocket either side
      opens, and the randomness, both private to the crate.
    - `client` adds `tokio`, `tracing`, `ring`, `zeroize`, `tokio-tungstenite`, `futures-util`,
      `hivevm-tls` with its `client` feature, and the `response` feature with its `reqwest`.
      `zeroize` holds the `Proxy-Authorization` value.
    - `server` adds `tokio`, `tracing`, `ring`, `axum`, `axum-server`, `hyper`, `hyper-util`,
      `socket2`, `tokio-tungstenite`, `futures-util`, `rustls` and `hivevm-tls`.
    - A listener serves a second, ML-DSA identity
      ([SEC-agent-plane-ml-dsa-chains §9](SEC-agent-plane-ml-dsa-chains.md)) where `hivevm-tls`
      answers that ML-DSA-65 is in the build, and refuses it otherwise, naming the feature.
      `hivevm-transport` has no `post-quantum` feature of its own.
    - Every public item of `hivevm-transport` is stable API. No item carries `#[doc(hidden)]`, and
      no OpAMP type stands in a signature.
    - `hivevm-opamp` keeps:
      - the protobuf messages and the framing of a message behind its header;
      - the endpoint's body rules and path;
      - what a refusal, its `Retry-After` and an `Unavailable` mean to a session;
      - the capabilities.
    - `hivevm-opamp-connect` keeps:
      - the session loop around a `Handler`, on `hivevm-transport`'s paced upgrade;
      - both drivers, `Connection` and the probe;
      - the heartbeat and the poll.

30. **The OpAMP core apart from its drivers.** `hivevm-opamp` holds the protocol without input or
    output, and `hivevm-opamp-connect` drives it over the network.
    - The core reads no clock, sets no timer and opens no socket. It takes the time as an
      argument, a `Duration` it is handed or returns. The heartbeat, the poll, the sleeps and the
      reconnect are `hivevm-opamp-connect`'s.
    - The core logs nothing and names neither `tokio` nor `tracing`. What a caller may want to
      log, it returns (clause 7).
    - `hivevm-opamp-connect` holds `client::ws`, `client::http`, `client::connection` with
      `Connection`, and `server` with `router`, `Handler`, `Outbound`, `NoOutbound`, `Reply`,
      `Rejection`, `Unreadable`, `Closing`, `RequestInfo`, `Settings`, `Transport` and
      `Transports`.
    - `hivevm-opamp-connect` depends on `hivevm-opamp`, `hivevm-transport` and, behind `client`,
      `hivevm-tls`. The crate boundary keeps the direction: the compiler refuses a `use` of a
      driver in the core.
    - The backoff stays in `hivevm-transport`. The Server's S3 store and its fleet state, and the
      Client's package downloads and Supervisor restarts, take it too, and none of them speaks
      OpAMP.
    - The ends name the protocol's items by their `hivevm_opamp::` path and the drivers' by their
      `hivevm_opamp_connect::` path.

31. **A library's errors are its own types, and each cause stands once.** Every public function
    of a library that can fail returns an error type of that library. No public signature returns
    `String` or `Box<dyn Error>` as its error.
    - The error type a public function returns is an enum that derives `thiserror::Error`, one
      per crate or per module.
    - Two libraries write their error types by hand instead. `hivevm-opamp` depends on `prost`,
      `uuid` and `flate2` alone (clause 1). A default build of `hivevm-transport` has no
      dependency, so `hivevm_transport::loopback::UrlError` is written by hand (clause 29).
    - A variant carries a dependency's error as its `source()`. Its message must not print that
      cause.
    - A variant with no words of its own is `#[error(transparent)]`.
    - Each program maps a library's error to its own wording where it handles the error. It must
      append the causes the library leaves to `source()`.
    - `fleet_core::error::with_causes` appends them. `fleet-core` calls it directly, and each
      program calls it through its own `error` module: `crates/fleet-agent/src/error.rs`,
      `crates/fleet-server/src/trust/error.rs` and `crates/fleet-tools/src/error.rs`.

**Out of scope:**

- the CSR flow and the Server's CA, which stay in the application with
  [SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md);
- finer features, such as one per transport;
- a release routine for the libraries;
- where the PEM material comes from on disk;
- how each binary finds its configuration file and whether its environment adds to it
  ([SRV-configuration-toml-and-environment](SRV-configuration-toml-and-environment.md));
- where an installed service looks for its configuration file on each OS
  ([CLT-installed-service-capped-log](CLT-installed-service-capped-log.md));
- the listener layout
  ([SEC-tls13-bounded-input-capped-waits §7](SEC-tls13-bounded-input-capped-waits.md));
- whether a release ships the operator tools, which
  [OPS-operator-program-fleetctl §2](OPS-operator-program-fleetctl.md) decides;
- how the `CONNECT` tunnel works, which
  [CLT-proxy-tunnel-in-fleet-transport](CLT-proxy-tunnel-in-fleet-transport.md) decides;
- traits over the transport and the clock in `hivevm-opamp-connect` for a stack of another's
  choosing;
- the inner layering of `fleet-server`, `fleet-agent` and `fleet-tools`;
- which further libraries are taken out, and when (clause 16);
- a repository of the libraries' own.

## Latitude

None.

## Alternatives considered

- **Keep the `fleet-` names and make only the content neutral.** It is the cheapest option. But a
  name that says "fleet" tells a reader of crates.io that the crate belongs to a product, which is
  what the human wants to avoid.
- **A neutral name per crate, without a common prefix**, such as `x509-mldsa` or
  `hardened-transport`. Such names are easier to find. Each one has to be free on the registry,
  though, and nothing shows that the crates belong together. The human chose the prefix.
- **Rename at the first publication.** The record chose so until 2026-12-12: neutral names would
  wait until an outside user was in sight. Every library carved out before then would move twice,
  once out of its crate and once to its name. The human chose to rename first.
- **Each library in a repository of its own now, or one repository for all libraries.** Either
  gives a release cycle of its own. But every change across the cut would then span two
  repositories while the interfaces still move. Each crate would need its own CI, release and
  version pins, and the end-to-end suites that hold both ends would run against released versions
  instead of the tree. The human asked about it on 2026-12-07 and was advised against it, and on
  2026-12-12 chose to stay in the workspace until the interfaces are stable.
- **Each library with its own SemVer,** as the record had it until 2026-12-12, below 1.0. It shows
  a library's changes truly. The human chose the application's version, which leaves one version
  to reason about. The cost is that a release publishes libraries that did not change.
- **`hivevm-opamp` in step with the application as well.** Its version would then no longer tell a
  user which protocol version it speaks. The human kept the Baseline's.
- **Hand-written error enums.** They need no dependency, but they repeat the `Display` and `source`
  code that `thiserror` derives. `thiserror` is already in the lockfile through the dependencies.
- **Keep `fleet-util` and its rule of who shares an item,** as the record had it until 2026-12-12:
  `fleet-core` held what the Server shares, `fleet-util` what only the Client and the operator tool
  share, and a test moved an item when its users changed. It kept the tar, zip and 7z readers and
  the no-follow file layer out of the Server. It moves items when users change, the opposite of a
  stable boundary (Context). The libraries of clause 11 keep those readers out of the Server as
  well, since the Server does not name them.
- **Dissolve `fleet-core` as well.** Its vocabulary is this project's. Moving it into each program
  would write it twice, and moving it into a library would break clause 27.
- **The drivers in `hivevm-opamp` behind `client` and `server`,** as the nine-crate workspace had
  them from 2026-12-07 to 2026-12-09. Nothing breaks, and nothing is published yet that a move
  would break. Rejected by the human on 2026-12-09: the direction from the protocol to the network
  holds only by convention, and the protocol's tests build the network stack.
- **Step 1 alone: the protocol logic into the core, the drivers behind the features.** No crate is
  added, and the protocol's tests run without a network. Not chosen: with a feature on, nothing
  stops a `use hivevm_transport` in a module of the core. The crate boundary lets the compiler
  decide the direction, which a review would otherwise have to remember.
- **A generic driver layer over traits,** a `Transport` and a `Clock`, so a stack of another's
  choosing, such as hyper alone or actix, could carry the protocol. Rejected: it pays ahead for
  users nobody can name. The boundary of clause 30 is where such traits would go later.
- **A core that knows no time at all and only names its next deadline.** The driver would ask when
  to act next and call back then. Rejected: it would rebuild the heartbeat and the reconnect for
  little further gain. The core takes a `Duration` as an argument and returns one.
- **`tracing` as a dependency of the core.** Less change: the three lines of `client::protocol`
  stay. `tracing` is a facade and does no input or output. Not chosen: the core would carry a
  fourth dependency, and a rule that names three is one a test decides without a list of
  exceptions.
- **Every trait in the core, the server's `Handler` included.** A driver of another stack could
  serve the core's `Handler`. Rejected: `Rejection` is an axum response and `RequestInfo` carries
  the request's HTTP headers. Freeing them from axum is a new interface, not a move.
- **Every trait with the drivers.** The core would hold the state machines alone. Rejected: a
  driver of another stack would then have to take `hivevm-opamp-connect` for the shape of a
  session.
- **The backoff into the core or into `hivevm-opamp-connect`.** Rejected: the Server's S3 store
  and fleet state, and the Client's package downloads and Supervisor restarts, take it, and none
  of them speaks OpAMP. In the OpAMP layer, the Server's S3 code would depend on OpAMP.
- **The name `opamp-client-server`, or `opamp-net`, for the drivers' crate.** Not chosen: the
  first is long and says nothing the features do not, and the second invites what is not a
  driver. `hivevm-opamp-connect` says what the crate does to the protocol: it connects it.
- **The transport layer in `hivevm-opamp`,** as the eight-crate workspace had it on 2026-12-07.
  One crate fewer, and no item becomes public. Rejected: the `CONNECT` tunnel would land in the
  OpAMP crate, the Client's Supervisor would keep naming the protocol for a restart backoff, and
  no one could take the hardened listener without OpAMP.
- **The transport layer in `hivevm-tls`.** One crate fewer, and the tunnel sits beside the HTTPS
  clients, as clause 25 had it before the transport crate split off. Rejected: the TLS crate would
  take `axum`, `axum-server`, `hyper`, `socket2` and `tokio-tungstenite`, and the operator tool,
  which builds HTTPS clients with `hivevm-tls`, would link a server stack.
- **Two crates, one per side,** a listener crate and a connect crate. Rejected: the sides share
  the WebSocket configuration, the spread and the loopback rule. Features already keep a client
  from linking the server stack.
- **The paced WebSocket upgrade in the same change as the move.** `hivevm-transport` would hand an
  application a paced socket at once, and no item would be public only for the protocol crate. Not
  chosen: it is a new interface, not a move, and the upgrade calls the `Handler` between the
  checks and the answer. The move stayed pure, with the widened items `#[doc(hidden)]` for a
  while, and the upgrade followed in a change of its own (clause 29).
- **The ping and end loop moves with `Silence` in the split.** The protocol crate's WebSocket
  driver and the Gateway's upstream pool each wrote the loop that pings a silent WebSocket and
  ends it. Moving it then would have changed both callers. Not chosen for the move: `Liveness` of
  clause 29 replaced both loops in the change of the paced upgrade.
- **`Silence::of` moves with the bounds.** Rejected: it reads a heartbeat interval, and what that
  interval means is OpAMP's (clause 27).
- **`open` keeps taking the drivers' `client::ws::Settings`.** Rejected: the settings carry the
  heartbeat, an OpAMP item. The new signature with neutral inputs is the one change to a signature
  that the move makes.
- **The whole WebSocket driver of the client moves.** Rejected: the loop sends a `Session`'s
  reports, says goodbye per Agent and closes with 1009 on an OpAMP message past the limit. That is
  the protocol.
- **`ClientTls` and the HTTPS client builder move from `hivevm-tls` to `hivevm-transport`.** The
  TLS crate would hold TLS alone, and every HTTPS client would be built where its proxy is set.
  Rejected, for good: an HTTPS client is a TLS configuration on `reqwest`'s builder, and its
  trust, identity, redirect rule and timeouts are TLS policy. The operator tool builds HTTPS
  clients and opens no listener or WebSocket, so it would link the transport crate for nothing. A
  proxy is one setting on the builder, and `hivevm-transport` sets it there.
- **The names `fleet-net`, `fleet-conn`, `fleet-wire` or `fleet-http` for the transport crate,**
  weighed on 2026-12-07. `fleet-net` says no more than a crate of anything and invites what
  belongs nowhere else. `fleet-conn` is an abbreviation the workspace uses nowhere else, and the
  listener is not a connection. The *wire layer* is `hivevm-opamp`'s protobuf types and framing
  (clause 1). The crate also opens a bare TCP connection and a WebSocket, and carries a `CONNECT`
  tunnel under any protocol, so it is more than HTTP. The crate was named `fleet-transport`, and
  on 2026-12-12 `hivevm-transport`.
- **TLS inside `hivevm-opamp`,** as the six-crate workspace had it until 2026-12-07. One crate
  fewer. Rejected: the operator tool links the OpAMP protocol stack to build an HTTPS client, the
  ML-DSA-65 key code stays twice, and the `CONNECT` tunnel, which is no part of OpAMP, would land
  in the OpAMP crate.
- **Certificate issuing inside `hivevm-tls`.** Rejected: only the Server and the operator tool
  issue. The Client would link CA code, and a TLS crate would carry `rcgen`'s and `x509-cert`'s
  builders.
- **One crate for both TLS and the certificate code,** such as a crypto crate. Considered: one
  crate fewer, and the duplicate goes away without a crate edge. Rejected: the protocol's drivers
  depend on the TLS, so a classical OpAMP user would link `rcgen`, `x509-parser` and `time` for
  nothing. The trees the eight-crate record measured put that at 141 against about 168 crates for
  `client,server`.
- **The drivers take the TLS by an abstraction and do not depend on `hivevm-tls`.** A `Connection`
  would carry a prebuilt `rustls::ClientConfig` and `reqwest::Client`, and the listener a prebuilt
  `ServerConfig`, or a trait would hand them over. It keeps the drivers free of a second crate of
  this workspace, which a registry user may prefer. Not chosen: the TLS 1.3 floor of clause 4
  holds today because `hivevm-opamp-connect` builds the configuration itself. Handed one, it would
  hold only where the application keeps it. The human chose the direct dependency on 2026-12-07.
  The abstraction can still come in a later record when a user asks for it.
- **`hivevm-tls` depends on `hivevm-pki` in every build.** Rejected: a classical build of
  `hivevm-opamp-connect` would link `rcgen` and `x509-parser` for ML-DSA code it does not carry.
- **`hivevm-tls` without a `client` feature.** Simpler. Rejected: the drivers' `server` feature
  would then link `reqwest` and `webpki-roots`.
- **Keep the old module paths as modules that re-export the new crates.** The paths other ADRs
  name would stay true while the code moved. Rejected: an item would have two paths in use, and an
  ADR's *Applies to* would name a shim instead of the code it governs (clause 26).
- **The host URI stays with the certificate reading in `hivevm-pki`.** Rejected: it is this
  product's name in a crate meant for anyone (clause 27).
- **Leaving the key of `Identity` in a plain `Vec<u8>`.** It keeps the TLS crate free of
  `zeroize`. The Client's private key then stays readable in freed memory after every reconnect
  that drops an `Identity`. The workspace once held the key so; clauses 3 and 4 replaced it.
- **A `Drop` on `Identity` that wipes the key, with the field type unchanged.** It hides the
  wiping from the type, and a caller that moves the key out takes an unwiped buffer. The field
  type says it.
- **Setting `TCP_NOTSENT_LOWAT` through `libc`.** It needs unsafe code, which `hivevm-transport`
  forbids. `socket2` wraps the same call safely and is already in the tree.
- **Leaving `socket2` out of clause 29 as an incidental dependency.** The clause would then
  misstate the crate's dependencies, and the next reader would take the manifest for the mistake.
- **The operator tool depends on the Client, and a test holds it to a list of Client paths.** The
  workspace once had it so. Rejected: the tool linked 56 crates only the Client needs, recompiled
  with every change to the Client, and was built on one of the two ends it serves.
- **The Client-and-tool items in `fleet-core`,** the tool counting as an end. Rejected: the Server
  links `fleet-core`, and would link the tar, zip and 7z readers and the no-follow file layer it
  never calls. Clause 17 puts them in libraries of their own instead.
- **Choose the crate by dependency rather than by who shares.** `fleet-util` would have taken only
  shared code whose dependencies the Server must not link. Rejected then because a test could
  decide who names a module and not a dependency judgement; superseded on 2026-12-12 by clause 16,
  under which neither users nor dependencies choose the crate, but the concern.
- **A name that says what the shared crate holds, such as `fleet-files`.** Not chosen in its day:
  the human chose `fleet-util`, held by a test to what the Client and the operator tool share. The
  name invited code that belongs nowhere else, and on 2026-12-12 the crate was dissolved into
  libraries named by their concern.
- **Hold `[dev-dependencies]` to the same rule.** Rejected: the end-to-end tests of
  OPS-operator-program-fleetctl run the real Server and the real Client in-process.
  `CARGO_BIN_EXE_opamp-fleetctl` resolves only inside the crate that declares the binary (clause
  21), so those tests cannot move to another crate.
- **The operator tool reads the PKCS#12 file and the password file with code of its own.**
  Rejected: two readers of one secret file that must agree on links, modes and size bounds drift
  apart, and the Client's are the ones its tests hold.
- **axum's WebSocket, judged by the bytes the connection reads.** A Ping between two fragments of
  a message looks like progress, so a message stays open for ever. Treating control frames as no
  progress instead closes a peer that only pings. TLS records and the bytes read with the upgrade
  request blur the count too.
- **Parsing the frames below hyper, in the listener's stream.** Below TLS the bytes are encrypted.
  Above it, hyper reads ahead of the upgrade request, and the parser would have to follow every
  HTTP/1 request on the connection to find where the frames begin.
- **A residual written down instead.** The pace floor would hold for bodies and not for the
  transport that carries the fleet.
- **Keep the connection material with the application,** the protocol crate handing out a router
  and never a listener, and the application building the TLS connector, the HTTP client and the
  headers. Rejected: three surfaces would write the same connect, the Server's TLS would be built
  twice (`fleet-server` and the Gateway) with the same ALPN fix, and the bounds of one listener
  would be missing from the others. Clause 9 meets the policy argument: it keeps every decision
  about the material with the application.
- **Let a library read the files and the TOML sections itself.** Rejected: a library would impose
  this project's file layout and configuration format on every user, and a test would need files
  where it passes bytes (clause 27).
- **The choice of TLS material and credential in a library.** That choice is this project's
  policy, not the protocol, so each end makes it and hands the result over (clause 9).
- **Move the CSR flow into `hivevm-opamp` or `hivevm-pki` too.** Not chosen: OpAMP carries the
  CSR, but which key a host makes and which proofs its request carries is this project's policy.
  It can follow once a second user wants it.
- **Separate crates per side, or `client` and `server` on by default.** Rejected: the sides share
  a version and break together, and a types-only user would pull both dependency sets.
- **Depend on an existing crate.** None fits: `otel-opamp-rs` follows a 2023 draft and is dormant,
  and `newrelic-opamp-rs` is licensed for New Relic's service only.
- **`actix-web`.** Its own runtime flavour and actor heritage; axum is plain `tokio` and `tower`,
  and is where the OpenTelemetry Rust ecosystem sits.
- **Raw `hyper`.** We would hand-write routing, upgrades and extractors that axum provides as a
  thin layer over hyper anyway.
- **A frontend framework and bundler for the UI.** A Node.js toolchain in the Dev Container and CI
  is a large standing cost for a page the Non-Goal *Shipping a production UI* caps at rudimentary.
- **One shared crate for the protocol and this project's own code.** The git build step and the
  version grammar would sit in a crate others build from a registry, outside any checkout (clause
  2).
- **Resolving the stub from the test binary's directory.** The suite would pass or fail depending
  on the command that ran it.
- **Moving the supervision core into its own crate for testability.** A library target meets the
  need without turning every internal seam into a crate API.
- **Operator tools inside `fleet-agent`, or `archive` moved into `hivevm-opamp`.** The first keeps
  tooling in the crate that runs on every managed host. The second puts file handling into the
  protocol crate, which is not its concern, since the Server never opens an artifact.
- **A separate repository for the tools, or duplicated items.** The tools' correctness is defined
  by what the Client can install, and `unix_mode_attributes` must have one definition.
- **YAML.** The OpenTelemetry ecosystem's format, but with indentation and implicit-typing failure
  modes in hand-edited files, and `serde_yaml` is unmaintained.
- **JSON, or environment variables and flags only.** JSON has no comments. Flags cannot carry the
  Client's per-Supervisor structure, and a file is what an installer lays down and an operator
  diffs.

## Sources / Prior art

- The sources of the six-, eight- and nine-crate records, which stay valid for every clause they
  carried into this one. They stand in the history of `docs/adr/`.
- The code read on 2026-12-09 at `88e393fc8`: the protocol crate's manifest, `src/lib.rs`,
  `src/client/` (`mod.rs`, `protocol.rs`, `connection.rs`, `http.rs`, `ws.rs`) and `src/server.rs`
  with `server/protocol.rs`. `client::protocol` named `tracing` for three lines, and one of its
  tests named the transport's `Backoff`. `server::protocol` named only the protocol crate and the
  standard library. The client's `Session`, `ReportSink` and `StopSignal` named no runtime.
- `crates.io`'s index, queried on 2026-12-09: no crate named `opamp-connect` or `opamp` was
  registered, so no registry user held a version of the protocol crate.
- The human's direction of 2026-12-09, a backlog entry until this record carried it.
- The code read on `main` at `5b45d9a6d`: the protocol crate's `src/client/` (`mod.rs`,
  `backoff.rs`, `connection.rs`, `http.rs`, `ws.rs`), `src/server.rs` and `src/server/`
  (`listen.rs`, `pace.rs`), `endpoint.rs`, `frame.rs`, `websocket.rs` and `random.rs`, and the
  callers of the backoff in the Client's Supervisor and package downloads.
- The read-only surveys of the Server, the Client and the shared crates, run on 2026-12-12 at
  `0eb35bee7`, with their counts spot-checked:
  - the edges `platform`→`supervisor::process` and `service::manager`→`cli`;
  - the call from `stores/postgres/agent_page.rs` into `fleet::placement`;
  - the three `create_private_dir`.
- The human's choices of 2026-12-12, and Q-8 of [`docs/SPECIFICATION.md`](../SPECIFICATION.md).
- The Cargo book, *The Manifest Format*, on `package.name` and the `[lib] name` derived from it;
  crates.io's policy that names are first come, first served. Whether the `hivevm-` names are free
  was not checked.
- `thiserror` 2.0, already in `Cargo.lock`.
- [RFC 9110, section 10.2.3](https://www.rfc-editor.org/rfc/rfc9110#section-10.2.3),
  `Retry-After`: an HTTP header of the HTTP specification, not of OpAMP. Recalled, not read for
  this record.
- [RFC 6455](https://www.rfc-editor.org/rfc/rfc6455): the frames and control frames the pace
  floor reads are WebSocket's, not OpAMP's. OpAMP's own part is the header in front of each
  protobuf message, in `frame`. Recalled, not read for this record.
- The OpAMP specification asks a client for *"exponential backoff strategy with jitter"*, as
  `crates/hivevm-transport/src/client/backoff.rs` quotes it. The backoff serves that MUST from a
  crate below the protocol. Taken from the quote in the code, not checked against the
  specification.
- `crates.io`'s API, queried on 2026-12-07: `fleet-transport`, `fleet-net` and `fleet-conn` were
  not registered.
- `opamp-go` keeps its TLS in the application's `tls.Config`, not in the protocol module: the
  prior art of the abstraction this record does not choose.

## Consequences

- This record serves Q-8 of [`docs/SPECIFICATION.md`](../SPECIFICATION.md), and order in the
  project's own code, which the human asked for on 2026-12-09, with tests of the protocol that
  need no network.
- Positive: the protocol's state machines and their tests build on `prost`, `uuid` and `flate2`
  alone. A test of a reply's meaning starts no runtime.
- Positive: the compiler decides that the protocol does not reach for the network. A `use` of a
  driver in the core does not build.
- Positive: `hivevm-opamp` follows the Baseline and nothing else.
- Positive: `hivevm-opamp`, `hivevm-transport`, `hivevm-tls` and `hivevm-pki` are each usable on
  their own. A Rust user gets the hardened listener, its pace floors and a bounded WebSocket
  connect without OpAMP, and a TLS 1.3 provider with ML-DSA-65 and the hybrid group without
  either. Another project can take any library from the registry without a name of this one.
- Positive: the Supervisor's restarts and the package downloads take their backoff from a crate
  about connections. Nothing outside the protocol names `hivevm-opamp` for it.
- Positive: the `CONNECT` tunnel lands once, in a crate about opening connections, beside the
  bounded opening it extends.
- Positive: `hivevm-opamp-connect`'s `server` feature names no listener dependency: no
  `axum-server`, `socket2`, `rustls`, `ring` or `hivevm-tls`.
- Positive: the ML-DSA-65 key code and its verification stand once, in `hivevm_pki::ml_dsa`, which
  `hivevm-tls`'s `ml_dsa` calls. The Client links no issuing code (Q-3).
- Positive: one lockfile and one toolchain still hold, and both ends share `hivevm-opamp`,
  `hivevm-opamp-connect`, `hivevm-transport` and `hivevm-tls`, so they cannot drift on the wire
  types, the Baseline's fixed strings, the gzip rule, the TLS floor, the bounds of a connection,
  or the communication around them.
- Positive: the Server is one binary embedding its UI. The operations that write to a host are
  tested on all three platforms. `crates/fleet-agent` is what runs on a managed host, and its
  manifest says so.
- Positive: a test decides which crate may name which; review judges whether a library holds one
  concern.
- Negative / trade-offs: the rename touched every import in the workspace once: `Cargo.toml`,
  `deny.toml` and `fuzz/Cargo.toml`, the crate lists of `scripts/check-client-platform.sh`,
  `scripts/check-build-hardening.sh`, `scripts/sensor-changelog.sh` and
  `.github/workflows/release.yml`, `dependency_direction.rs`, and every ADR that names a moved
  path.
- Negative / trade-offs: the rustdoc of the libraries loses its citations. Sentences that cite an
  ADR become `//` comments or go. A reader of the code still finds the record through the tests'
  `Verifies:` markers.
- Negative / trade-offs: about fifty public signatures changed to typed errors. Each program
  maps the error to its own wording, and appends the causes a library leaves to `source()`
  (clause 31).
- Negative / trade-offs: a release publishes every library at the application's version, even
  when it did not change. A breaking change of a library rides a minor version of the application
  while it is below 1.0. Once the maintainer decides, seven crates go to the registry in order.
- Negative / trade-offs: Q-1 to Q-3 are unchanged. The same code compiles under new names, with
  the same features and dependencies. `thiserror` becomes a direct dependency of the libraries.
- Negative / trade-offs: the API of the protocol crate broke when its features went and its
  drivers moved to another crate. Nothing was published, so no registry user was broken (clause
  2). The Server, the Client, the fuzz targets and the interop tests changed their imports.
- Negative / trade-offs: the three log lines of `client::protocol` moved to the caller of
  `receive`, so `Received` grew by what they said.
- Negative / trade-offs: the build gets no measured gain. A change to `hivevm-transport`
  recompiles `hivevm-opamp-connect` and every end, and no longer `hivevm-opamp`.
- Negative / trade-offs: the paced upgrade and `Liveness` are stable API of `hivevm-transport`. A
  change to them is a breaking change of `hivevm-transport`, and of `hivevm-opamp-connect` with
  it.
- Negative / trade-offs: `hivevm-opamp-connect`'s `Connection` names `hivevm-tls`'s `ClientTls`,
  and `hivevm_opamp_connect::client::Connection::connect_websocket` returns `hivevm-transport`'s
  socket. So a breaking release of either is a breaking change of `hivevm-opamp-connect`.
- Negative / trade-offs: the WebSocket tests of the pace floors, the session cap and the drain run
  twice over: `hivevm-transport`'s suite holds them on the paced upgrade alone, and
  `hivevm-opamp-connect`'s holds them through the OpAMP endpoint.
- Negative / trade-offs: *transport* names two things in this workspace: OpAMP's two transports
  and the crate below them. A reader tells them apart by the crate.
- Negative / trade-offs: `tokio-tungstenite`'s socket and its `Connector` are part of the API of
  `hivevm-transport` and, through `connect_websocket`, of `hivevm-opamp-connect`. `axum-server` is
  not: the listener's `Handle` holds `axum_server::Handle` in a private field.
- Negative / trade-offs: the listener attaches the per-connection extensions with
  `Router::layer`, which rebuilds the route table once per accepted connection. It is unmeasured.
- Negative / trade-offs: `tokio` and axum are a deep commitment; reversing them touches every I/O
  boundary. A UI change needs a Server rebuild.
- Negative / trade-offs: `pub` inside the Client does not mean "interface", and the compiler does
  not warn about a `pub` item nothing uses. Operators coming from OpenTelemetry meet a second
  format for the fleet tooling itself.
- Negative / trade-offs: a crate split or rename leaves records that name the old paths until a
  normalization restates them, and clause 28 governs meanwhile.
- Negative / trade-offs: the integration branches under `feat/` move their imports and paths by
  the map in the Context, and by the maps of the normalizations, when they are next rebased.
- Follow-ups, by topic:
  - an ADR on the layering inside the application crates;
  - one ticket per later library;
  - the first `cargo publish` of each library;
  - an abstraction of the TLS in `hivevm-opamp-connect` if a registry user asks for one;
  - traits over the transport and the clock if a user of another stack asks for them;
  - the CSR flow in `hivevm-opamp` or `hivevm-pki` if a second user wants it;
  - finer features if a user asks for one transport alone.

## Enforcement

The tests below carry `Verifies: DEV-ten-crates-drivers-apart`.

- `crates/hivevm-opamp/src/lib.rs` `the_crate_version_is_the_baselines` fails when the crate's
  `MAJOR.MINOR` and `hivevm_opamp::BASELINE` disagree (clause 2).
- `cargo publish --dry-run` of `hivevm-pki`, `hivevm-tls`, `hivevm-transport`, `hivevm-opamp` and
  `hivevm-opamp-connect` together builds them from the packaged sources outside any checkout
  (clauses 1 and 2).
- [`scripts/check-rust.sh`](../../scripts/check-rust.sh) lints `hivevm-opamp`,
  `hivevm-opamp-connect`, `hivevm-transport`, `hivevm-tls` and `hivevm-pki` with each feature set
  clause 3 names. The `rust` job of
  [`.github/workflows/checks.yml`](../../.github/workflows/checks.yml) runs it.
- [`scripts/check-rust.sh`](../../scripts/check-rust.sh) holds the links of clauses 24 and 25:
  - It fails when the normal dependency graph of `fleet-agent` alone turns on `issue` of
    `hivevm-pki`.
  - It fails when `hivevm-opamp-connect` with `client,server` links `hivevm-pki`.
  - It still fails when the default build links `ml-dsa` or `libcrux-ml-kem`.
- [`scripts/check-rust.sh`](../../scripts/check-rust.sh) fails when `hivevm-transport` built
  without a feature has a dependency (clause 29). Its self-test
  [`scripts/test-check-rust.sh`](../../scripts/test-check-rust.sh) carries a case that shows it
  fails.
- `crates/hivevm-tls/src/lib.rs` holds clause 4:
  - `reads_a_certificate_and_a_key`, `a_file_holding_no_certificate_is_an_error` and
    `a_file_holding_no_key_is_an_error`, the PEM readers;
  - `reads_every_certificate_of_a_bundle_in_order` and
    `the_first_certificate_of_a_file_is_its_first_certificate_block`, the order of a bundle;
  - `the_key_of_an_identity_is_held_in_a_zeroizing_buffer`, which binds the field to
    `Zeroizing<Vec<u8>>` at compile time;
  - `the_provider_offers_tls_1_3_suites_alone`, the process-wide provider.
- `crates/hivevm-transport/tests/server_listen.rs` `a_client_offering_only_tls_1_2_is_refused` and
  `crates/hivevm-tls/src/client.rs` `no_tls_material_still_offers_tls_1_3_alone` hold the TLS 1.3
  floor (clauses 4 and 10).
- `crates/hivevm-opamp-connect/tests/server_endpoint.rs` drives the endpoint over both transports
  (clause 5):
  - `a_plain_http_exchange_is_answered_by_the_handler`;
  - `plain_http_refusals_and_empty_replies_keep_their_shape`;
  - `the_body_rules_are_the_specifications`;
  - `a_refused_connection_gets_the_handlers_status_and_headers`;
  - `a_websocket_carries_replies_and_pushes`;
  - `an_oversized_websocket_message_is_closed_with_1009`;
  - `a_websocket_only_endpoint_on_any_path_serves_no_plain_http`.
- These tests hold the reading of the frames (clause 5):
  - `crates/hivevm-opamp-connect/tests/server_listen.rs`
    `a_message_kept_open_by_pings_between_its_fragments_closes_with_1008`;
  - `crates/hivevm-opamp-connect/tests/server_listen.rs` `a_websocket_that_only_pings_stays_open`;
  - `crates/hivevm-transport/src/server/pace.rs`
    `data_frames_carry_a_message_and_control_frames_do_not` and
    `pings_alone_put_no_message_in_flight`.

  The first two drive a WebSocket through `hivevm-opamp-connect`'s endpoint, so they are in its
  tests.
- These tests prove the bounds and the client-certificate rule of the listener (clauses 6 and 10):
  - `crates/hivevm-transport/tests/server_listen.rs`
    `a_connection_that_never_finishes_its_headers_is_hung_up_on`, the header-read bound;
  - `crates/fleet-server/tests/connection_setup.rs`
    `a_connection_that_never_finishes_its_headers_is_hung_up_on`, the same bound on the Server;
  - `crates/fleet-agent/tests/gateway_tls.rs`
    `a_downstream_connection_that_never_finishes_its_headers_is_hung_up_on`, on the Gateway;
  - `crates/fleet-agent/src/supervisor/endpoint.rs`
    `a_half_finished_upgrade_is_dropped_and_the_endpoint_keeps_serving`, on the Supervisor
    Endpoint;
  - `crates/hivevm-transport/tests/server_listen.rs`
    `a_required_client_certificate_refuses_the_handshake_without_one`, the required certificate;
  - `crates/hivevm-transport/tests/server_listen.rs`
    `an_optional_client_certificate_is_carried_into_the_request`, the optional certificate;
  - `crates/hivevm-transport/tests/server_listen.rs`
    `a_plaintext_listener_off_the_loopback_is_refused`, the loopback rule;
  - `crates/hivevm-opamp-connect/tests/server_listen.rs`
    `a_drain_cuts_a_stuck_websocket_session_at_its_deadline`, the bounded drain, which is in
    `hivevm-opamp-connect`'s tests because it drains a WebSocket session.
- `crates/hivevm-opamp/src/client/protocol.rs`, and
  `crates/hivevm-opamp-connect/src/client/ws.rs` and `http.rs`, keep the client-side MUSTs under
  test (clause 7). The tests of `protocol.rs` run without a runtime.
- `crates/hivevm-transport/src/client/backoff.rs` and
  `crates/hivevm-transport/src/client/ws.rs` hold the backoff, the bounded opening and `Silence`,
  and `crates/hivevm-transport/src/response.rs` holds the reading of a `Retry-After` (clause 29).
- `crates/hivevm-transport/tests/server_upgrade.rs` holds the paced upgrade (clauses 5 and 29):
  - `a_message_that_trickles_on_a_paced_upgrade_closes_with_1008`;
  - `a_peer_that_only_pings_on_a_paced_upgrade_stays_open`;
  - `a_drain_closes_a_session_of_a_paced_upgrade_by_its_deadline`;
  - `a_refusal_between_the_checks_and_the_answer_is_the_routes_and_starts_no_session`.
- These tests hold the client connection and its cleartext rule (clause 8):
  - `crates/hivevm-opamp-connect/src/client/connection.rs`
    `the_scheme_picks_the_transport_and_anything_else_is_refused`,
    `plaintext_is_refused_off_the_loopback_literals`, `the_credential_header_is_sensitive` and
    `a_probe_of_an_endpoint_that_never_answers_fails_within_the_bound`;
  - `crates/hivevm-transport/src/loopback.rs` `only_the_loopback_literals_are_loopback` and
    `plaintext_urls_are_accepted_on_the_loopback_literals_alone`;
  - `crates/hivevm-opamp-connect/tests/client_connection.rs`
    `the_probe_connects_with_the_described_material_on_both_transports`,
    `a_redirect_is_not_followed`, `an_https_client_follows_no_redirect` and
    `a_run_carries_the_session_over_the_transport_the_scheme_names`.
- `crates/fleet-agent/tests/enrolment_e2e.rs`
  `an_enrolment_and_a_renewal_each_issue_one_certificate_over_websocket` and
  `an_enrolment_and_a_renewal_each_issue_one_certificate_over_http` issue one certificate per
  enrolment and per renewal (clause 9).
- The structural test `crates/fleet-core/tests/dependency_direction.rs` lists every module of every
  library crate. The application suites run on the code in `hivevm-opamp`,
  `hivevm-opamp-connect`, `hivevm-transport` and `hivevm-tls` (clauses 9 and 10).
- `crates/fleet-core/tests/dependency_direction.rs` holds clauses 26 and 27:
  - `each_crate_names_only_the_workspace_crates_below_it` reads the dependency tables of every
    manifest. It fails naming the crate and the dependency clause 26 does not allow.
  - The same test fails when a crate re-exports an item of `hivevm-tls`, `hivevm-pki` or
    `hivevm-transport`.
  - `the_neutral_crates_name_nothing_of_this_project` reads the shipped code of `hivevm-tls`,
    `hivevm-pki` and `hivevm-transport`. It fails on a `urn:opamp-fleet:` URI, the product's name,
    or a path into another workspace crate but each other, a path into `hivevm-opamp` or
    `hivevm-opamp-connect` included.
- `crates/fleet-core/tests/dependency_direction.rs` holds clauses 1 and 30 with two tests:
  - `the_opamp_core_depends_on_prost_uuid_and_flate2_alone` reads
    `crates/hivevm-opamp/Cargo.toml`. It fails when its `[dependencies]` name another crate, or
    when it declares a feature.
  - `the_opamp_core_reads_no_clock_and_logs_nothing` reads the shipped code of `hivevm-opamp`. It
    fails on `Instant::now`, `SystemTime::now`, `tokio`, `tracing` or `std::net`.
- Tests in `crates/fleet-core/tests/dependency_direction.rs` hold the libraries cut by concern.
  The libraries are the workspace's `hivevm-*` crates:
  - **The list of libraries.** `every_crate_is_a_library_or_an_application_crate` fails on a crate
    of the workspace that is neither a library named `hivevm-*` with `publish = true` nor one of
    `fleet-core`, `fleet-server`, `fleet-agent` and `fleet-tools` with `publish = false` (clauses
    2, 11 and 16).
  - **The versions.** The same test fails on a library but `hivevm-opamp` that does not take
    `version.workspace = true` (clause 2).
  - **The direction.** `each_crate_names_only_the_workspace_crates_below_it` holds the edges of
    clause 26.
  - **The neutral surface.** `a_library_documents_itself_without_this_project` reads each doc
    comment of a library's shipped code and each line of its `README.md`. It fails on one that
    names an identifier of the record, a link into `docs/`, `opamp-fleet`, `server.toml` or
    `supervisor.toml`. A `//` comment may cite the record (clause 27).
  - **The error types.** `a_library_returns_errors_of_its_own_types` fails on a `pub fn` of a
    library whose error is a `String`, a `Box<dyn …>` or `std::io::Error` (clause 31).
  - **The causes.** `a_library_error_leaves_its_cause_to_the_source` fails on a message of a
    library's error that prints a field marked `#[source]` or `#[from]`, or one named `source`
    (clause 31).
  - **The claims.** `a_crate_claims_every_library_error_that_leaves_a_cause` fails on a public
    error of a library that leaves its cause to `source()`, is compiled into `fleet-core` or a
    program, and is claimed by none of that crate's `leaves_cause` functions, which take in
    `fleet-core`'s where they call it (clause 31).
    No test sees the type at a site that formats an error, so review judges that each program
    prints a library's error through its `with_causes`.
  - **The re-exports.** `a_library_reexports_no_dependency` fails on a `pub use` of a dependency's
    crate in a library (clause 26).
  - Five tests show that each check fails:
    - `the_crate_list_check_finds_each_fault`;
    - `the_surface_checks_find_a_citation_and_a_foreign_error`;
    - `the_reexport_check_finds_a_dependency`;
    - `the_message_check_finds_a_printed_source`;
    - `the_claim_check_finds_an_unclaimed_library_error`.
- The workspace manifest lists the members (clause 11). Cargo refuses a dependency cycle, so
  `fleet-agent` cannot come to depend on `fleet-tools` (clause 22).
- [`scripts/check-build-hardening.sh`](../../scripts/check-build-hardening.sh) fails when
  `rust-toolchain.toml` pins no exact compiler version (clause 11). It holds every crate root to
  `#![forbid(unsafe_code)]` but these, which hold documented unsafe:
  - `hivevm-nofollow`, whose `*at` system calls go through `libc`;
  - `fleet-agent`'s library and its binaries;
  - the Server's binary.

  Its self-test
  [`scripts/test-check-build-hardening.sh`](../../scripts/test-check-build-hardening.sh) carries
  the marker.
- [`.github/workflows/checks.yml`](../../.github/workflows/checks.yml) runs `rust` on Linux and
  `client-windows` and `client-macos` on Windows and macOS (clause 15).
  [`.github/workflows/ci.yml`](../../.github/workflows/ci.yml) runs `release-build` (clauses 15
  and 21).
- `crates/fleet-core/tests/pkcs11_written_once.rs`
  `every_user_of_a_token_calls_the_primitives_of_the_core_and_restates_none` fails when a token
  user restates a primitive of `fleet-core`'s `pkcs11` (clauses 16 and 18).
- These tests hold clause 17:
  - `crates/hivevm-opamp/src/attributes.rs` `an_empty_string_is_not_a_value`;
  - `crates/hivevm-opamp/src/endpoint.rs`
    `a_gzip_bomb_buys_no_more_memory_than_a_plain_body_would`,
    `what_is_not_gzip_under_a_gzip_header_is_refused` and
    `an_encoding_this_endpoint_does_not_implement_names_itself`.
- The test
  [`crates/fleet-agent/tests/supervisor_process.rs`](../../crates/fleet-agent/tests/supervisor_process.rs)
  spawns `stub_agent` through `CARGO_BIN_EXE_stub_agent` (clause 21). The test
  [`crates/fleet-agent/tests/self_update_e2e.rs`](../../crates/fleet-agent/tests/self_update_e2e.rs)
  imports `fleet_agent::packages::update::EXIT_RESTART_FOR_UPDATE` (clauses 19 and 21).
- `crates/fleet-tools/tests/depends_on_neither_end.rs` holds clause 22:
  - `the_operator_tool_depends_on_neither_end` reads `crates/fleet-tools/Cargo.toml`. It fails
    when `[dependencies]` or a target-specific dependency table names `fleet-agent`,
    `fleet-server`, `hivevm-opamp` or `hivevm-opamp-connect`.
  - `the_operator_tool_links_neither_end` fails when a normal dependency chain on the host's
    platform brings either end into the tool.
- `crates/fleet-server/src/config.rs` `rejects_unknown_keys` and
  `crates/fleet-agent/src/config/mod.rs` `rejects_an_unknown_scheme_and_unknown_keys` hold clause
  23.

**Not mechanically decidable:** review makes nine judgements:

- whether two of the Server, the Client and the operator tool implement a piece of code
  identically (clauses 16 and 18);
- whether a library holds one concern (clause 16);
- whether a widened item is needed (clause 20);
- whether an item is generic enough for `hivevm-tls` or `hivevm-pki`, or means something to this
  project and stays in `fleet-core` (clauses 24, 25 and 27);
- whether an item of the transport layer means something to OpAMP and stays in `hivevm-opamp` or
  `hivevm-opamp-connect`, or is generic and belongs in `hivevm-transport` (clauses 27 and 29);
- whether a doc comment uses Server, Client or Gateway as this project's roles (clause 27);
- whether an item made public in `hivevm-transport` is fit to be its stable API, since no item
  there carries `#[doc(hidden)]` (clause 29);
- whether a session on a moved path read the ADRs of the old path (clause 28);
- whether an item of `hivevm-opamp-connect` is protocol logic that belongs in the core, though it
  builds there (clause 30).

A test cannot tell a concern or a role from a word, so review judges both. The tests of
`dependency_direction.rs` decide which crate may name which, and what the core of `hivevm-opamp`
names.

No check compares the `[features]` tables of `hivevm-opamp-connect`, `hivevm-transport`,
`hivevm-tls` and `hivevm-pki` with clauses 3, 24, 25 and 29. Review compares them.
`scripts/check-rust.sh` lints each feature alone, so a missing dependency fails the lint.
[`scripts/check-deny.sh`](../../scripts/check-deny.sh) holds every dependency to `deny.toml`'s
advisories, licences and sources.
