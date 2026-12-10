# DEV-ten-crates-drivers-apart: Ten crates in one Cargo workspace on tokio and axum, the TLS of every end in a product-neutral `fleet-tls`, the certificate code in a product-neutral `fleet-pki` and the hardened listener and connect in a product-neutral `fleet-transport`, the OpAMP protocol without input or output in the publishable `opamp` crate and its drivers, reading WebSocket frames themselves, in the publishable `opamp-connect` crate, two internal shared crates chosen by who shares the code, an operator tool that depends on neither end, and a strict parse of the configuration

- **Status:** 🟢 accepted
- **Date:** 2026-12-09
- **Deciders:** Markus Brigl
- **Applies to:** Cargo.toml, `crates/opamp/` (its manifest and `[features]`, `build.rs`, `src/`, `LICENSE`, `NOTICE` and `README.md`), `crates/opamp-connect/` (its manifest and `[features]`, `src/`, `tests/`, `LICENSE` and `README.md`), `crates/fleet-transport/`, `crates/fleet-tls/`, `crates/fleet-pki/`, crates/fleet-core/, crates/fleet-util/, every OpAMP connection and listener of `crates/fleet-server/` and `crates/fleet-agent/` (the Server's two planes, the Client's upstream connection and its verification probe, the Gateway's downstream endpoint and upstream pool, the Supervisor Endpoint), every HTTPS client of the Client, the Gateway and the operator tool, every retry the Client spreads with the backoff, `AgentState` in `crates/fleet-agent/src/supervisor/agent.rs`, the Client's `Session` in `crates/fleet-agent/src/connection/transport.rs`, crates/fleet-agent/src/lib.rs and main.rs, crates/fleet-tools/, the bundled UI under crates/fleet-server/static/, the strict parse of server.toml and supervisor.toml, the per-feature lint and the link checks in `scripts/check-rust.sh` and `README.md`, the crate lists of `scripts/check-client-platform.sh`, `scripts/check-build-hardening.sh`, `scripts/sensor-changelog.sh` and `.github/workflows/release.yml`, the dependencies of `fuzz/Cargo.toml`, the crate rules and the rules of the core of `opamp` in `crates/fleet-core/tests/dependency_direction.rs`, and every new crate, module placement or dependency, the `[dependencies]` of `crates/fleet-tools/Cargo.toml`, and every `pub use` of a `fleet_util::`, `fleet_tls::`, `fleet_pki::` or `fleet_transport::` item
- **Supersedes:** [DEV-nine-crates-transport-apart](DEV-nine-crates-transport-apart.md)
- **Role:** toolchain

## Context

[DEV-nine-crates-transport-apart](DEV-nine-crates-transport-apart.md) fixes nine crates. Its reasons
still hold, and this record restates every clause of it that stays true, under the same number. It
changes clauses 1, 2, 3, 4, 5, 6, 7, 8, 10, 11, 13, 16, 17, 18, 22, 26, 27, 28 and 29, and adds
clause 30. A citation of the old record therefore moves to this one by its identifier alone.

**What the human asked for on 2026-12-09.** The OpAMP protocol, and the transport with its TLS
and certificates, each stand on their own, with a layer of their own that joins them. The aim is
order in the project's own code. Whether anyone outside will use the crates cannot be told today.
No goal or quality goal of `docs/SPECIFICATION.md` asks for it, and this record claims none.

**Half of that cut exists already.** `opamp` without a feature is the wire layer of
[DEV-nine-crates-transport-apart §1](DEV-nine-crates-transport-apart.md): `proto`, `frame`,
`endpoint`, `uid`, `attributes` and `BASELINE`, on `prost`, `uuid` and `flate2` alone. Its coupling
to the transport sits only in the features `client` and `server`
([DEV-nine-crates-transport-apart §3](DEV-nine-crates-transport-apart.md)), and
[DEV-nine-crates-transport-apart §26](DEV-nine-crates-transport-apart.md) lets `opamp` name
`fleet-tls` and `fleet-transport`. A feature keeps the direction by convention: with the feature on,
nothing stops a `use fleet_transport` in the wrong module.

**The state machines are nearly free of input and output already.** Read on 2026-12-09 at
`88e393fc8`:

- `opamp::client::protocol` names `tracing` for three lines: an error the Server reported, a
  server-assigned identity it adopts, and a malformed one it ignores. One of its tests names
  `fleet_transport::client::Backoff`.
- `opamp::server::protocol` names only `opamp` and the standard library.
- The client's `Session`, `ReportSink`, `StopSignal`, `AfterReply` and `Ended`, in
  `crates/opamp/src/client/mod.rs`, name no runtime. `Session` and `ReportSink` declare
  `async fn`s, which need none.
- The server's `Handler` is shaped by its transport: `Rejection` is an axum response, and
  `RequestInfo` carries the request's HTTP headers.

All of them sit behind the features all the same.

**What the human decided on 2026-12-09.**

1. The protocol logic, `client::protocol` and `server::protocol`, moves into the featureless
   core. The client's traits go with it. The core logs nothing: what `client::protocol` logs, it
   reports in `Received`, and the caller of `receive` logs it.
2. The drivers, `client::ws`, `client::http`, `client::connection` and `server` with its
   `Handler`, move into a new crate, `opamp-connect`, which depends on `opamp` and on
   `fleet-transport`. `opamp` loses its features `client`, `server` and `post-quantum` and every
   dependency they bring. Both steps land; the second is what lets the compiler decide the
   direction.
3. The core takes the time as an argument. It reads no clock and sets no timer. Timers, sleeps and
   the reconnect stay in `opamp-connect`.
4. The backoff stays in `fleet-transport`. It is not the connection's alone: the Server's S3 store
   (`s3.rs`) and its fleet state (`fleet.rs`, `fleet/held.rs`), and the Client's package
   downloads (`packages/mod.rs`) and Supervisor restarts (`supervisor/process.rs`) take it.

**The version.** [DEV-nine-crates-transport-apart §2](DEV-nine-crates-transport-apart.md) holds
`opamp`'s `MAJOR.MINOR` to the Baseline's and lets a breaking change wait for the next Baseline.
Moving the drivers out breaks `opamp`'s API. `crates.io`'s index, queried on 2026-12-09, registers
no crate named `opamp`, so no registry user holds a version of it, and the move lands at `0.20.0`.

**The name.** `opamp-connect` says what the crate does to the protocol: it connects it. The same
query found no crate named `opamp-connect`.

## Decision

We will keep the OpAMP protocol in `opamp` without input or output, and drive it over the network
from a crate of its own, `opamp-connect`, in a workspace of ten crates.

The workspace holds:

- `opamp`, the OpAMP protocol: the wire layer and each side's protocol logic, without a feature,
  a runtime, a clock or a log.
- `opamp-connect`, the protocol's drivers: behind `client` and `server` each side end to end, on
  the listener and connect of `fleet-transport`. It builds its TLS with `fleet-tls` from values the
  application hands it, never from a file or a configuration format of its own.
- `fleet-transport`, the listener and the connect every end shares, below any protocol.
- `fleet-tls`, the TLS every end shares and every HTTPS client.
- `fleet-pki`, keys, certificate requests and certificates, with issuing behind a feature.
- `fleet-core`, what the Server shares with the Client or the operator tool, as measured.
- `fleet-util`, what only the Client and the operator tool share, as measured.
- `fleet-server`, the Server.
- `fleet-agent`, the Client, a library under a thin binary.
- `fleet-tools`, the operator tool, depending on neither end.

Both binaries hold their configuration to a strict parse.

1. **The core of `opamp`, without features.** It consists of the wire layer, `proto`, `frame`,
   `endpoint`, `uid`, `attributes` and `BASELINE`, and of the protocol logic of both sides:
   `client::protocol` and `server::protocol`, with the client's `Session`, `ReportSink`,
   `StopSignal`, `AfterReply` and `Ended`
   ([DEV-ten-crates-drivers-apart §30](DEV-ten-crates-drivers-apart.md)). `proto` is generated from
   the vendored Baseline schema with protox
   ([API-protocol-pinned-interop-checked](API-protocol-pinned-interop-checked.md)). The core depends
   on `prost`, `uuid` and `flate2` only. `opamp` has no other part.

2. **Five publishable crates.** `opamp`, `opamp-connect`, `fleet-transport`, `fleet-tls` and
   `fleet-pki` set `publish = true`.
   - `opamp` carries its metadata and opamp-spec's licence beside the schema.
   - The `MAJOR.MINOR` of `opamp` is the Baseline's, and its patch number is its own. A breaking
     change waits for the next Baseline.
   - Before the first `cargo publish` of `opamp`, no registry user holds a version of it. A
     breaking change then lands at the version it has, as the move of the drivers into
     `opamp-connect` does
     ([DEV-ten-crates-drivers-apart §30](DEV-ten-crates-drivers-apart.md)).
   - `opamp-connect`, `fleet-transport`, `fleet-tls` and `fleet-pki` carry their own versions,
     below 1.0.
   - Every other crate sets `publish = false`.
   - The maintainer decides the first `cargo publish` of each.
   - `fleet-pki` goes to the registry before `fleet-tls`, `fleet-tls` before `fleet-transport`,
     `fleet-transport` before `opamp`, and `opamp` before `opamp-connect`.

3. **The features of `opamp-connect`, none on by default, each linted alone.** `opamp` has no
   feature.
   - `client` adds `tokio`, `tracing`, `tokio-tungstenite`, `futures-util`, `reqwest`, `rustls`,
     `fleet-tls` with its `client` feature, and `fleet-transport` with its `client` feature.
   - `server` adds `tokio`, `tracing`, `axum`, `tokio-tungstenite`, `futures-util`, and
     `fleet-transport` with its `server` feature. The upgrade that takes a connection through
     `hyper` is `fleet-transport`'s paced upgrade, so `opamp-connect` names neither `hyper` nor
     `hyper-util`.
   - `post-quantum` turns on `post-quantum` of `fleet-tls` and of `fleet-transport`.
     `opamp-connect` itself names neither `ml-dsa` nor `libcrux-ml-kem`.
   - `tokio-tungstenite` is the client's own WebSocket library, so both sides frame alike.
   - The lint runs `opamp` with no feature.
   - The lint runs `opamp-connect` with no feature, with `client`, with `server`, and with each of
     them and `post-quantum`.
   - The lint runs `fleet-transport` with no feature, with `response`, with `client`, with
     `server`, and with each of `client` and `server` and `post-quantum`.
   - The lint runs `fleet-tls` with no feature, with `client`, with `post-quantum` and with both.
   - The lint runs `fleet-pki` with no feature, with `issue`, with `post-quantum` and with both.
   - docs.rs builds each crate with all features.

4. **`fleet-tls` is the TLS every end shares.**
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
   - The process-wide provider carries the TLS 1.3 suites and no other. So a TLS stack that builds
     its own configuration, such as `reqwest`'s, cannot negotiate TLS 1.2 either.
   - `opamp-connect` always builds the `wss://` connector with `fleet-tls` and never leaves it to
     the WebSocket library. So TLS 1.3 holds even in an application that never installed the
     provider.

   This is the specification's floor (Q-3). The application cannot lower it.

5. **The server endpoint.** `opamp_connect::server` serves both transports on one path. It
   applies the media type, gzip, the limit in both directions, the framing, the 1009 close and the
   per-connection loop, with the rules of `opamp`'s `endpoint` and `frame`.
   - The application implements `Handler`: its `Outbound`, the side that sends a WebSocket
     messages unasked, and `on_connecting`, `on_message`, `on_outbound`, `on_unreadable`,
     `closing`, `on_closed` and `on_unsent`. `Handler`, `Outbound`, `Reply`, `Rejection`,
     `RequestInfo` and `Settings` stay with the endpoint in `opamp-connect`: a `Rejection` is an
     axum response, and a `RequestInfo` carries the request's HTTP headers.
   - `router` returns an axum `Router`. The application may add routes and admission layers to it.
   - The WebSocket upgrade is an axum route. It answers the handshake and takes the connection
     through hyper's upgrade.
   - `opamp-connect` frames the connection with `tokio-tungstenite` over `fleet-transport`'s reader
     that follows the frame headers as they arrive
     ([DEV-ten-crates-drivers-apart §29](DEV-ten-crates-drivers-apart.md)). So it knows whether a
     data message has begun and how much of it has come, apart from the control frames between its
     fragments. This serves the pace floor
     ([SEC-tls13-bounded-input-capped-waits §18](SEC-tls13-bounded-input-capped-waits.md)).

6. **The server listener.** `fleet_transport::server::listen` builds the rustls `ServerConfig` with
   `fleet-tls` from a certificate, a key and a client-certificate rule. The rule is none, optional,
   or required against a CA. It sets the ALPN protocols.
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
   - `opamp-connect` hands out a router and no listener. The application serves
     `opamp-connect`'s router on `fleet-transport`'s listener.

7. **The client state machine and its session.** `opamp::client::protocol` decides which fields a
   report carries and what a reply means. It depends on nothing but `opamp` and the standard
   library, and it sits in the core of `opamp`
   ([DEV-ten-crates-drivers-apart §1](DEV-ten-crates-drivers-apart.md)).
   - It logs nothing. What it used to log, an error the Server reported, a server-assigned
     identity it adopted and a malformed one it ignored, it reports in `Received`, and the caller
     of `receive` logs it.
   - The application implements `Session` for one connection carrying any number of Agents:
     `connected`, `routine`, `owed`, `on_reply`, `after_reply`, `changed`, `exchange_failed`,
     `stop` and `goodbyes`.
   - `Session`, `AfterReply`, `Ended`, `ReportSink` and `StopSignal` are public items of the core,
     at `opamp::client`. A driver of another stack can implement them without `opamp-connect`.
   - The drivers are `opamp-connect`'s
     ([DEV-ten-crates-drivers-apart §30](DEV-ten-crates-drivers-apart.md)). Both take their backoff,
     the reading of a `Retry-After` and, on a WebSocket, the opening and `Silence` from
     `fleet-transport` ([DEV-ten-crates-drivers-apart §29](DEV-ten-crates-drivers-apart.md)). What a
     refusal, its `Retry-After` or an `Unavailable` means to the session stays in the core of
     `opamp`.

8. **The client connection.** The application describes a connection as
   `opamp_connect::client::Connection`. The description holds the endpoint, the `Authorization`
   value, the message limit, the heartbeat and the poll interval. It holds a `fleet-tls`
   `ClientTls` with the trust anchors and the identity as PEM. `opamp_connect::client` builds
   everything from that description.
   - It picks the transport by scheme.
   - It takes the rustls configuration for `wss://` from the `ClientTls`.
   - It takes the HTTP client for `https://` from the `ClientTls`. That client follows no
     redirect, times out after 30 seconds and offers TLS 1.3 alone.
   - It marks the credential sensitive.
   - It refuses `ws://` and `http://` to any host but the loopback literals `127.0.0.1` and `::1`,
     before it connects (Q-1), by `fleet-transport`'s loopback rule.
   - A host name is never loopback, not even `localhost`, because a name can be made to resolve
     anywhere.
   - The same description drives three things:
     - the connection;
     - the one-shot probe that proves offered settings
       ([SEC-connection-settings-never-plaintext](SEC-connection-settings-never-plaintext.md));
     - a single WebSocket for a caller that drives its own socket, such as the Gateway's upstream
       pool.
   - `fleet-transport` opens the WebSocket, within its bounds. `opamp-connect` hands it the
     endpoint, the headers and the connector it built from the description.
   - When the proxy of
     [CLT-proxy-tunnel-in-fleet-transport](CLT-proxy-tunnel-in-fleet-transport.md) is built,
     it joins the description. `fleet-transport` carries out the decision and the tunnel.

9. **What stays with the application is the policy and its sources.**
   - The application decides which files hold the material, which identity is in force, which
     credential is sent and when it rotates.
   - It parses `server.toml` and `supervisor.toml`.
   - It persists and merges connection settings
     ([SEC-connection-settings-never-plaintext](SEC-connection-settings-never-plaintext.md)).
   - It runs the CSR flow and the CA, and it decides admission
     ([SEC-admission-by-client-certificate](SEC-admission-by-client-certificate.md)).
   - Its `AgentState` keeps the Client's decisions over one protocol state machine.
   - Its flows after a reply run in this order: connection settings, certificate, packages, the
     self-update restart, the Supervisor set
     ([CLT-self-update-one-lifecycle](CLT-self-update-one-lifecycle.md)).
   - Connection settings come before the certificate because an offer may carry the certificate a
     request asked for. A request queued before the offer is taken in would ride the next
     connection and be signed again.

10. **Every surface gets the same listener and connect.** The suites of the three surfaces and of
    the Client run on the code in `opamp`, `opamp-connect`, `fleet-transport` and `fleet-tls`.
    Because one listener and one connect serve every surface:
    - The Gateway's downstream listener and the Supervisor Endpoint have the header-read and
      handshake bounds the Server has.
    - A plaintext Gateway drains for a bounded time on shutdown, as a TLS one does.
    - The Operator plane and the plain listeners carry the peer address and the peer certificate
      into their requests too. Nothing there reads them.
    - The probe of offered settings applies the message limit and marks the credential sensitive,
      as the long-running connection does.
    - Neither end offers or accepts TLS 1.2
      ([DEV-ten-crates-drivers-apart §4](DEV-ten-crates-drivers-apart.md)).
    - Plaintext off the loopback is refused rather than warned about
      ([DEV-ten-crates-drivers-apart §6](DEV-ten-crates-drivers-apart.md) and
      [DEV-ten-crates-drivers-apart §8](DEV-ten-crates-drivers-apart.md)).

11. **One workspace, ten crates, one lockfile, one toolchain.** The crates are:
    - `crates/opamp`, the publishable protocol crate, without input or output;
    - `crates/opamp-connect`, the publishable crate of the protocol's drivers;
    - `crates/fleet-transport`, `crates/fleet-tls` and `crates/fleet-pki`, the publishable
      transport, TLS and certificate crates;
    - `crates/fleet-core` and `crates/fleet-util`, the two internal shared crates;
    - `crates/fleet-server`, `crates/fleet-agent` and `crates/fleet-tools`.

    `[workspace.dependencies]` pins each version once. `rust-toolchain.toml` pins the compiler.
    A further crate needs a concrete need a module cannot meet: compile time, reuse, or a
    dependency boundary. Hexagonal seams live as modules first.

12. **`tokio` and `tracing`.** Both ends run the multi-threaded `tokio` runtime. They log with
    `tracing` and `tracing-subscriber`, structured. `serde` serves the REST API's JSON and the
    configuration files.

13. **`axum` is the workspace's HTTP server stack.**
    - The Server's OpAMP endpoint, REST API and UI are axum routes in one router, upgrades
      included.
    - The OpAMP endpoint's upgrade is an axum route whose connection `opamp-connect` takes over
      through hyper ([DEV-ten-crates-drivers-apart §5](DEV-ten-crates-drivers-apart.md)). So axum's
      `ws` feature is off.
    - The OpAMP endpoint of the Server, of the Gateway and of the Supervisor Endpoint is
      `opamp_connect::server`'s. The listener it is served on is `fleet-transport`'s
      ([DEV-ten-crates-drivers-apart §5](DEV-ten-crates-drivers-apart.md) and
      [DEV-ten-crates-drivers-apart §6](DEV-ten-crates-drivers-apart.md)).
    - [SEC-tls13-bounded-input-capped-waits §7](SEC-tls13-bounded-input-capped-waits.md) and
      [SEC-tls13-bounded-input-capped-waits §14](SEC-tls13-bounded-input-capped-waits.md) decide
      which listeners exist.

14. **The bundled UI is static files embedded in the Server binary.** The UI is plain HTML, CSS and
    JS under `crates/fleet-server/static/`, embedded with `include_str!`. It needs no frontend
    toolchain. The REST API is the contract, and the UI is one client of it.

15. **CI enforces the Definition of Done on this stack.**
    - On Linux, CI runs `cargo build`, `cargo test`, `cargo fmt --check` and `cargo clippy` with
      warnings denied.
    - CI also checks and tests the Client on Windows and macOS.
    - CI release-builds the Client on all three.
    - CI builds the Server on Linux only.

16. **Two internal shared crates hold what is implemented identically, as measured, and who shares
    an item chooses its crate.** Code enters one when two of the Server, the Client and the operator
    tool implement it identically, or would have to. Code the Baseline or a neutral crate defines
    does not enter. The operator tool counts here, because it makes what an end must accept. What
    the Baseline defines goes to `opamp` or `opamp-connect`
    ([DEV-ten-crates-drivers-apart §17](DEV-ten-crates-drivers-apart.md)). What
    [DEV-ten-crates-drivers-apart §24](DEV-ten-crates-drivers-apart.md) and
    [DEV-ten-crates-drivers-apart §25](DEV-ten-crates-drivers-apart.md) and
    [DEV-ten-crates-drivers-apart §29](DEV-ten-crates-drivers-apart.md) name goes to
    `fleet-pki`, `fleet-tls` or `fleet-transport`, whoever uses it.
    - `fleet-core` holds what the Server shares with the Client, with the operator tool, or with
      both.
    - `fleet-util` holds what the Client and the operator tool share and the Server does not use.
    - The Server must not depend on `fleet-util`.
    - `fleet-util` must not depend on a workspace crate but `fleet-core`.
    - An item of `fleet-util` that the Server comes to use moves to `fleet-core`.
    - An item of `fleet-core` that the Server stops using moves to `fleet-util` when the Client and
      the tool still share it.
    - Every crate names an item of `fleet-util` by its `fleet_util::` path. No crate re-exports
      one.

    Adding code is ordinary work under this clause. Nothing enters to make a crate look less small.
    Review judges each addition by what it costs the crates that link it. A build dependency is the
    cheaper case, since it links into no artifact.

17. **What goes where.**
    - `opamp`, always:
      - `proto` and `frame`, the generated types and the WebSocket framing
        ([API-protocol-pinned-interop-checked](API-protocol-pinned-interop-checked.md));
      - `uid`, the `instance_uid` type;
      - `attributes`, constants for the Baseline keys this project matches on (`SERVICE_NAME`,
        `SERVICE_INSTANCE_NAME`, `SERVICE_NAMESPACE`, `SERVICE_VERSION`, `OS_TYPE`,
        `OS_DESCRIPTION`, `HOST_ARCH`) and the accessors over them; `string_value` states once
        that an empty string is not a value;
      - `endpoint`, with `OPAMP_PATH` (`/v1/opamp`), `PROTOBUF_CONTENT_TYPE`, `is_protobuf`, and
        `decode_body`. `decode_body` applies the Baseline's gzip MUST and enforces the size limit
        *after* decompression. Its `BodyError` separates unsupported encoding, undecodable gzip and
        too large;
      - `client::protocol`, an Agent's protocol state machine, with `Session`, `ReportSink`,
        `StopSignal`, `AfterReply` and `Ended`;
      - `server::protocol`, the sequence of a report, the merge of available components and the
        replies a refusal and a bad request take;
      - what a refusal and its `Retry-After` mean to a session.
    - `opamp-connect`, behind its features:
      - the server endpoint with its WebSocket upgrade, `Handler` and the types around it;
      - an Agent's connection, the two transports' drivers and the probe;
      - the framing of a WebSocket connection, by `opamp`'s `frame`.
    - `fleet-tls`, `fleet-pki` and `fleet-transport`: what
      [DEV-ten-crates-drivers-apart §24](DEV-ten-crates-drivers-apart.md),
      [DEV-ten-crates-drivers-apart §25](DEV-ten-crates-drivers-apart.md) and
      [DEV-ten-crates-drivers-apart §29](DEV-ten-crates-drivers-apart.md) name. The path-based
      wrappers of their readers and the error wording stay in each end, where what the file means is
      known.
    - `fleet-core`:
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
      - `pkcs12`, the bootstrap certificate's file
        ([SEC-bootstrap-certificates-and-enrolment](SEC-bootstrap-certificates-and-enrolment.md));
      - `host`, `csr`, `renewal` and `bootstrap_proof`: the URI that names a client certificate's
        host and its reading, and the proofs a renewal and an enrolment request carry in their CSR.
        The Server and a Gateway read them alike, through `fleet-pki`
        ([CLT-modes-and-gateway](CLT-modes-and-gateway.md));
      - `rate`, the token buckets a sender is counted in on the Server and on a Gateway
        ([SEC-tls13-bounded-input-capped-waits](SEC-tls13-bounded-input-capped-waits.md),
        [CLT-gateway-rate-limits-hosts](CLT-gateway-rate-limits-hosts.md));
      - `revocation_list`, the path and the body of the list of revoked certificates the Server
        hands a Gateway and the Gateway reads
        ([SEC-admission-by-client-certificate](SEC-admission-by-client-certificate.md),
        [CLT-modes-and-gateway](CLT-modes-and-gateway.md));
      - `pkcs11`, behind its feature, what the Server's token adapter and the operator tool alike
        do on a PKCS#11 token
        ([SEC-admission-by-client-certificate](SEC-admission-by-client-certificate.md),
        [OPS-operator-program-fleetctl](OPS-operator-program-fleetctl.md)).
    - `fleet-util`:
      - `archive`, the unpackers of a package's artifact and the 7z Unix-mode convention; the
        operator tool packs by them and the Client installs by them
        ([PKG-signed-packages-and-delivery](PKG-signed-packages-and-delivery.md));
      - `tree`, the links a kind's tree package keeps; the operator tool packs them and the Client
        creates them ([OPS-operator-program-fleetctl](OPS-operator-program-fleetctl.md));
      - `nofollow`, the file operations that follow no link
        ([CLT-accounts-network-and-sysusers](CLT-accounts-network-and-sysusers.md));
      - `password`, with `read_password_file`, which reads the first line of a password file;
      - `identity`, with `BootstrapIdentity`, a certificate and its key as PEM, and `pem_block`,
        which writes one PEM block in a buffer wiped on drop
        ([SEC-secrets-wiped-client-copies-locked](SEC-secrets-wiped-client-copies-locked.md));
      - `identity::pkcs12`, whose `open` opens a `BootstrapIdentity` from a bootstrap PKCS#12 file
        ([SEC-bootstrap-certificates-and-enrolment](SEC-bootstrap-certificates-and-enrolment.md)).

      The value and its reader are two modules, so a core module of the Client may name the value
      ([DEV-ports-and-adapters](DEV-ports-and-adapters.md)).

18. **What the measurement leaves where it is.** These items exist once, so they stay in their
    end:
    - the Server's router and admission;
    - the Server's CA, whose use cases in `fleet-server` issue through `fleet-pki`;
    - the Client's CSR flow and the persistence of its connection settings;
    - the choice of which TLS and credential material each end hands `opamp-connect`,
      `fleet-transport` and `fleet-tls`;
    - the Server's `attr_map`, a decision about the REST view.

    A later measurement that finds one written twice moves it under
    [DEV-ten-crates-drivers-apart §16](DEV-ten-crates-drivers-apart.md).

19. **The Client is a library with a thin binary on top.** `crates/fleet-agent/src/lib.rs`
    declares the module tree. `src/main.rs` keeps only what starting a process needs: parsing the
    command line, handing off to the daemon or the `service` verbs, and the exit code.

20. **Visibility is widened by need.** An item becomes `pub` when a test or another workspace
    target has to reach it. `pub` in the Client and in `fleet-util` means "another target here
    reaches it", not a published interface. An item stays private where widening would expose an
    invariant only its module can hold. Then the test moves to where it can see the item.

21. **Tests reach what they test through the library.**
    - Integration tests import constants rather than restating them.
    - A test that spawns a real program spawns the Client's own cross-platform stubs instead of a
      shell: `stub_agent` and `stub_crasher`, under `crates/fleet-agent/src/bin/`. So the test runs
      on all three platforms.
    - A `#[cfg(unix)]` gate sits only on what is genuinely a Unix fact, such as a file mode.
    - The stubs stay in `fleet-agent`, because `CARGO_BIN_EXE_*` resolves only inside the crate
      that declares them.

22. **The operator tool is its own crate, depending on neither end.** `crates/fleet-tools`
    produces `opamp-fleetctl`
    ([OPS-operator-program-fleetctl](OPS-operator-program-fleetctl.md)) and has no library.
    - Its `[dependencies]` must not name `fleet-agent` or `fleet-server`, in any target table.
    - Its `[dependencies]` must not name `opamp` or `opamp-connect`. The tool speaks no OpAMP.
    - It uses `fleet-tls`, `fleet-pki`, `fleet-transport` with its `response` feature alone, the
      items of `fleet-core` and the items of `fleet-util` that
      [DEV-ten-crates-drivers-apart §17](DEV-ten-crates-drivers-apart.md) names, rather than
      restating them.
    - It reads the operator's PKCS#12 file and its password file with the readers the Client uses
      for its own.
    - Its `[dev-dependencies]` may name `fleet-agent` and `fleet-server`. Its integration tests may
      run the real Server and the real Client on what the tool wrote.
    - Nothing in `fleet-agent`, `fleet-server`, `fleet-util`, `fleet-core`, `fleet-pki`,
      `fleet-tls`, `fleet-transport`, `opamp` or `opamp-connect` depends on `fleet-tools`.

    `fleet-tools` declares the tool-only dependencies, such as the 7z writer and the release
    listing. So `cargo build -p fleet-agent` does not build them. The code that makes the fleet's
    certificate authorities lives there too. No end runs it.

23. **A configuration that does not parse fails startup, loudly.**
    - Every setting has a documented default.
    - The parse rejects unknown keys, with `deny_unknown_fields` or the equivalent strict parse for
      a `[[supervisor]]` block's kind-specific keys.
    - An invalid value or a half-written setting is an error that names it.
    - The same holds for a file a binary reads at startup to restore its state. One that does not
      parse fails startup rather than being skipped or silently defaulted.

24. **`fleet-pki` holds keys, certificate requests and certificates.** It takes `fleet_core::x509`
    and the generic half of `fleet_core::csr`.
    - Without a feature, it holds:
      - the rules of a serial and a name: `name_hash`, `normalize_serial` and the 20-octet bound;
      - `read`, the reading of a certificate, its issuer and serial, `verify` of a signature, and
        `Ca` with `issued`;
      - `key`, a host or CA key of either kind, with its PEM, public key, fingerprint and
        signature;
      - `csr`, the strict decode of a request and the reading of a URI it requests.
    - Behind `post-quantum`, `ml_dsa` holds the ML-DSA-65 key, its system-random adapter, the
      reading and building of a request, and `verify`. It brings `ml-dsa` and `x509-cert`.
    - Behind `issue`, it holds what signs a certificate:
      - `issue`, with the random serial, the clock skew, the leaf by its role and the authority
        loaded from a CA's certificate and key file;
      - the ML-DSA-65 `Authority` and `Leaf`, when `post-quantum` is on as well.
    - The Server and the operator tool turn on `issue`.
    - The Client must not turn on `issue` in a normal dependency table. Its tests may.
    - A default build of `fleet-pki` carries no ML-DSA code.

25. **`fleet-tls` holds the TLS and builds every HTTPS client.** It takes `opamp::tls` and the TLS
    half of `opamp::client::connection`.
    - Without a feature, it holds the provider, the TLS 1.3 builders, the PEM readers, the root
      store and `Identity`
      ([DEV-ten-crates-drivers-apart §4](DEV-ten-crates-drivers-apart.md)).
    - Behind `post-quantum`, it holds:
      - `x25519_mlkem768`, the hybrid group, with `libcrux-ml-kem`;
      - `ml_dsa`, ML-DSA-65 in the provider: the verification algorithm and the key provider;
      - the strict ML-DSA anchor rule
        ([SEC-agent-plane-ml-dsa-chains §11](SEC-agent-plane-ml-dsa-chains.md)).
    - Its `ml_dsa` loads and signs with the ML-DSA-65 key of `fleet-pki`. It restates no key code.
    - Behind `client`, it holds `ClientTls`, `Timeouts` and the HTTPS client builder, with
      `reqwest` and `webpki-roots`.
    - Every HTTPS client of the Client, the Gateway and the operator tool comes from `ClientTls`.
      Each speaks TLS 1.3 alone, follows no redirect and is bounded by its `Timeouts`.
    - `fleet-tls` builds no tunnel and decides no proxy. The `CONNECT` tunnel and the proxy
      decision of [CLT-proxy-tunnel-in-fleet-transport](CLT-proxy-tunnel-in-fleet-transport.md) are
      `fleet-transport`'s
      ([DEV-ten-crates-drivers-apart §29](DEV-ten-crates-drivers-apart.md)).
    - A default build of `fleet-tls` carries neither `ml-dsa` nor `libcrux-ml-kem`.

26. **The workspace crates depend in one direction.** A test decides each rule.
    - `fleet-pki` names no workspace crate.
    - `fleet-tls` names no workspace crate but `fleet-pki`. It names that one only behind
      `post-quantum`.
    - `fleet-transport` names no workspace crate but `fleet-tls`.
    - `opamp` names no workspace crate.
    - `opamp-connect` names no workspace crate but `opamp`, `fleet-tls` and `fleet-transport`.
    - `fleet-core` names no workspace crate but `fleet-pki`.
    - `fleet-util` names no workspace crate but `fleet-core`
      ([DEV-ten-crates-drivers-apart §16](DEV-ten-crates-drivers-apart.md)).
    - Every crate names an item of `fleet-tls`, `fleet-pki` or `fleet-transport` by its own path.
      No crate re-exports one, `opamp-connect` included.

27. **`fleet-tls`, `fleet-pki` and `fleet-transport` name nothing of this project.**
    - Their shipped code names no `urn:opamp-fleet:` URI and no product name.
    - They read no configuration format and depend on no crate of this project but each other.
    - `fleet-transport` names no item of `opamp` or `opamp-connect`. What a status, a message or a
      heartbeat means to OpAMP stays in `opamp` or `opamp-connect`.
    - What a certificate means to this project stays in `fleet-core`: the host URI and its
      reading, the proofs, the naming and the ending rule.

28. **An ADR that names a moved path governs the code at its new path.** Until a normalization
    restates the record, this map holds for every ADR in force:
    - `crates/opamp/src/tls.rs` and `opamp::tls` are `crates/fleet-tls/src/lib.rs` and the root
      of `fleet_tls`.
    - `crates/opamp/src/tls/` is `crates/fleet-tls/src/`.
    - `ClientTls`, `Timeouts` and the HTTPS client builder of
      `crates/opamp/src/client/connection.rs` are `crates/fleet-tls/src/client.rs`.
    - `crates/fleet-core/src/x509.rs` and `fleet_core::x509` are `crates/fleet-pki/src/lib.rs` and
      the root of `fleet_pki`.
    - `crates/fleet-core/src/x509/` is `crates/fleet-pki/src/`.
    - The host URI and its reading are in `fleet_core::host`.
    - The decode of a request and the reading of a requested URI in `crates/fleet-core/src/csr.rs`
      are `crates/fleet-pki/src/csr.rs`.
    - `crates/opamp/src/server/listen.rs` and `opamp::server::listen` are
      `crates/fleet-transport/src/server/listen.rs` and `fleet_transport::server::listen`.
    - `crates/opamp/src/server/pace.rs` and `opamp::server::pace` are
      `crates/fleet-transport/src/server/pace.rs` and `fleet_transport::server::pace`.
    - `crates/opamp/src/client/backoff.rs` and `opamp::client::Backoff` are
      `crates/fleet-transport/src/client/backoff.rs` and `fleet_transport::client::Backoff`.
    - `opamp::client::retry_after_seconds` in `crates/opamp/src/client/mod.rs` is
      `fleet_transport::response::retry_after_seconds`.
    - The opening of a WebSocket in `crates/opamp/src/client/ws.rs` (`open`, `open_each`,
      `connect`, `connect_from`, `Connect`, `Socket`, `Connector`) is
      `crates/fleet-transport/src/client/ws.rs` and `fleet_transport::client::ws`.
    - The bounds of `opamp::client::ws::Silence` and its `next` are
      `fleet_transport::client::ws::Silence`. What a heartbeat makes of them stays in `opamp`:
      `Silence::of` is `opamp::client::ws::silence_of`, and `Silence::WITHOUT_HEARTBEAT` is
      `opamp::client::ws::WITHOUT_HEARTBEAT`.
    - The driver (`Settings`, `run`, `run_from` and `serve`) stays in
      `crates/opamp/src/client/ws.rs`.
    - `crates/opamp/src/websocket.rs` is `crates/fleet-transport/src/websocket.rs`, and
      `crates/opamp/src/random.rs` is `crates/fleet-transport/src/random.rs`.
    - The loopback rule of `crates/opamp/src/endpoint.rs` (`check_url`, `is_plaintext`, `host_of`
      and `is_loopback_literal`) is `crates/fleet-transport/src/loopback.rs` and
      `fleet_transport::loopback`.
    - A test of `crates/opamp/tests/server_listen.rs` that needs no item of `opamp` is in
      `crates/fleet-transport/tests/server_listen.rs`, under its name.
    - `crates/opamp/src/client/ws.rs`, `http.rs` and `connection.rs`, and `opamp::client::ws`,
      `opamp::client::http`, `opamp::client::connection` and `opamp::client::Connection`, are
      `crates/opamp-connect/src/client/` and `opamp_connect::client`, under the same names.
    - `crates/opamp/src/server.rs` and `opamp::server`, but for `server::protocol`, are
      `crates/opamp-connect/src/server.rs` and `opamp_connect::server`.
    - `opamp::client::protocol`, `opamp::server::protocol`, and `Session`, `ReportSink`,
      `StopSignal`, `AfterReply` and `Ended` of `crates/opamp/src/client/mod.rs`, keep their paths
      in `opamp`, without a feature.
    - The features `client`, `server` and `post-quantum` of `opamp` are `opamp-connect`'s.
    - `crates/opamp/tests/server_endpoint.rs`, `server_listen.rs`, `client_connection.rs` and
      `ml_dsa_handshake.rs` are in `crates/opamp-connect/tests/`, under their names.

    A session that touches a new path must read the ADRs that bind the old path. The binding
    sensor matches paths alone and finds only this record there.

29. **`fleet-transport` holds the listener and the connect every end shares, below any
    protocol.** It takes `opamp::server::listen`, `opamp::server::pace`, `opamp::client::backoff`,
    `opamp::client::retry_after_seconds`, the opening of a WebSocket and the bounds of `Silence`
    from `opamp::client::ws`, `opamp::websocket`, `opamp::random` and the loopback rule of
    `opamp::endpoint`.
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
      - `client::ws::Silence`, the ping and end bounds of a silent WebSocket and `next`, the
        instant they are next acted on
        ([API-silent-websocket-is-ended](API-silent-websocket-is-ended.md)).
    - Behind `response`, it holds what a client reads of an HTTP response:
      - `response::read_within`, the read of a body into memory within a limit. It refuses a body
        whose `Content-Length` states more than the limit before it reads it. It stops at the
        first chunk past the limit. Its error says which of the two it was, or that the read
        failed, and each caller words the refusal itself;
      - `response::retry_after`, the `Retry-After` of a header map in delta-seconds;
      - `response::retry_after_seconds`, the reading of the value.
    - `response` adds `reqwest`. `client` turns on `response`.
    - The operator tool may name `fleet-transport` with `response` alone. It then links no
      WebSocket and no server stack through it.
    - The items of `response` are stable API.
    - `client::ws::open` takes neutral inputs: the endpoint, the headers of the upgrade request,
      the connector, the message limit, the bound and the local address. It takes no
      `opamp_connect::client::ws::Settings`, which carries the heartbeat. `opamp-connect` derives
      the bound from the heartbeat and hands it over.
    - `opamp-connect` keeps what makes the bounds of a heartbeat, as
      `opamp_connect::client::ws::silence_of`, and `opamp_connect::client::ws::WITHOUT_HEARTBEAT`.
      What a heartbeat interval means is OpAMP's. A method of `opamp-connect` cannot stand on a type
      of `fleet-transport`, so `Silence::of` is a function.
    - Behind `server`, it holds:
      - the listener of [DEV-ten-crates-drivers-apart §6](DEV-ten-crates-drivers-apart.md);
      - the floors of `server::pace` and the reader that follows WebSocket frame headers;
      - the set of upgraded sessions a drain closes.
    - The listener inserts these request extensions into every request it serves:
      - `ConnectInfo` with the peer address, and `PeerCertificate`;
      - `Pace`, the floor of the listener;
      - `WriteFloor`, the write floor of the connection, where the listener holds one;
      - `Sessions`, the set of upgraded sessions.

      A WebSocket server on the listener reads `Pace`, `WriteFloor` and `Sessions` from the
      request it upgrades.
    - With `client` or `server`, it holds `websocket`, the one configuration of every WebSocket
      either side opens, and the private `random`.
    - `client` adds `tokio`, `tracing`, `ring`, `tokio-tungstenite` and `futures-util`.
    - `server` adds `tokio`, `tracing`, `ring`, `axum`, `axum-server`, `hyper`, `hyper-util`,
      `socket2`, `tokio-tungstenite`, `futures-util`, `rustls` and `fleet-tls`.
    - `post-quantum` turns on `post-quantum` of `fleet-tls`, so a listener serves a second,
      ML-DSA identity ([SEC-agent-plane-ml-dsa-chains §9](SEC-agent-plane-ml-dsa-chains.md)).
    - The proxy of
      [CLT-proxy-tunnel-in-fleet-transport](CLT-proxy-tunnel-in-fleet-transport.md) is built
      behind `client`:
      - The decision whether a URL goes through the proxy, the `CONNECT` tunnel and the
        `Proxy-Authorization` value are `fleet-transport`'s.
      - The tunnel is a small exchange of its own on the TCP stream. It adds no dependency.
      - On HTTPS, `fleet-transport` sets a custom `reqwest` proxy on the builder of an HTTPS
        client that `fleet-tls` hands out. For that, `client` adds `reqwest` and `fleet-tls`
        with its `client` feature.
    - These items are public only because `opamp-connect`'s endpoint, its drivers or the
      Gateway's pool still call them across the crate:
      - `server::pace::Pace` with its fields, `WriteFloor` with its field, `Writes` with
        `upgraded`, `Progress`, `FrameMeter`, and `Messages` with `new`, `window`, `check` and
        `rebase`;
      - `server::listen::Sessions` with `spawn` and `closing`;
      - `websocket::websocket_config` and `websocket::READ_BUFFER_SIZE`;
      - `client::Backoff::at_least_a_step`;
      - `client::ws::Silence` with its fields and `next`.
    - Each item of that list carries `#[doc(hidden)]` and is no stable API. No OpAMP type stands
      in its signature.
    - The stable API of `fleet-transport` is the one ticket 04 of the plan
      `crate-split-transport` lands. That ticket adds:
      - a paced WebSocket upgrade, the protocol-neutral part of `opamp-connect`'s `serve_socket`. It
        holds the handshake checks, the takeover and the frame reader. It holds the message
        floor, the write floor, the closing in a drain and the read after a close;
      - a liveness helper that pings a silent WebSocket and ends it. It replaces the loop that
        `opamp-connect`'s WebSocket driver and the Gateway's upstream pool each write.

      Then `opamp-connect` and the Gateway call these two, and the items of the list lose
      `#[doc(hidden)]` or their public visibility.
    - `opamp` keeps:
      - the protobuf messages and the framing of a message behind its header;
      - the endpoint's body rules and path;
      - what a refusal, its `Retry-After` and an `Unavailable` mean to a session;
      - the capabilities.
    - `opamp-connect` keeps:
      - the session loop around a `Handler`;
      - both drivers, `Connection` and the probe;
      - the heartbeat and the poll.

30. **The OpAMP core apart from its drivers.** `opamp` holds the protocol without input or output,
    and `opamp-connect` drives it over the network.
    - The core reads no clock, sets no timer and opens no socket. It takes the time as an argument,
      a `Duration` it is handed or returns. The heartbeat, the poll, the sleeps and the reconnect
      are `opamp-connect`'s.
    - The core logs nothing and names neither `tokio` nor `tracing`. What a caller may want to log,
      it returns ([DEV-ten-crates-drivers-apart §7](DEV-ten-crates-drivers-apart.md)).
    - `opamp-connect` holds `client::ws`, `client::http`, `client::connection` with `Connection`,
      and `server` with `router`, `Handler`, `Outbound`, `NoOutbound`, `Reply`, `Rejection`,
      `Unreadable`, `Closing`, `RequestInfo`, `Settings`, `Transport` and `Transports`.
    - `opamp-connect` depends on `opamp`, `fleet-transport` and, behind `client`, `fleet-tls`. The
      crate boundary keeps the direction: the compiler refuses a `use` of a driver in the core.
    - The backoff stays in `fleet-transport`. The Server's S3 store and its fleet state, and the
      Client's package downloads and Supervisor restarts, take it too, and none of them speaks
      OpAMP.
    - The ends name the protocol's items by their `opamp::` path and the drivers' by their
      `opamp_connect::` path.

**Out of scope:**

- the CSR flow and the Server's CA, which stay in the application with
  [SEC-admission-by-client-certificate](SEC-admission-by-client-certificate.md);
- finer features, such as one per transport;
- a release routine for the publishable crates;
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
  [CLT-proxy-tunnel-in-fleet-transport](CLT-proxy-tunnel-in-fleet-transport.md) decides.
- the shape of the paced WebSocket upgrade and of the liveness helper, which their ticket settles
  with the human within
  [DEV-ten-crates-drivers-apart §29](DEV-ten-crates-drivers-apart.md);
- traits over the transport and the clock in `opamp-connect` for a stack of another's choosing;
- neutral names for `fleet-transport` and `fleet-tls`.

## Latitude

None.

## Alternatives considered

- **Do nothing.** `opamp` keeps its drivers behind `client` and `server`. Nothing breaks, and
  nothing is published yet that a move would break. Rejected by the human on 2026-12-09: the
  direction from the protocol to the network holds only by convention, and the protocol's tests
  build the network stack.
- **Step 1 alone: the protocol logic into the core, the drivers behind the features.** No crate
  is added, and the protocol's tests run without a network. Not chosen: with a feature on,
  nothing stops a `use fleet_transport` in a module of the core. The crate boundary lets the
  compiler decide the direction, which a review would otherwise have to remember.
- **A generic driver layer over traits,** a `Transport` and a `Clock`, so a stack of another's
  choosing, such as hyper alone or actix, could carry the protocol. Rejected: it pays ahead for
  users nobody can name. The boundary of
  [DEV-ten-crates-drivers-apart §30](DEV-ten-crates-drivers-apart.md) is where such traits would go
  later.
- **A core that knows no time at all and only names its next deadline.** The driver would ask
  when to act next and call back then. Rejected: it would rebuild the heartbeat and the reconnect
  for little further gain. The core takes a `Duration` as an argument and returns one.
- **`tracing` as a dependency of the core.** Less change: the three lines of `client::protocol`
  stay. `tracing` is a facade and does no input or output. Not chosen: the core would carry a
  fourth dependency, and a rule that names three is one a test decides without a list of
  exceptions.
- **Every trait in the core, the server's `Handler` included.** A driver of another stack could
  serve the core's `Handler`. Rejected: `Rejection` is an axum response and `RequestInfo` carries
  the request's HTTP headers. Freeing them from axum is a new interface, not a move.
- **Every trait with the drivers.** The core would hold the state machines alone. Rejected: a
  driver of another stack would then have to take `opamp-connect` for the shape of a session.
- **Neutral names for `fleet-transport` and `fleet-tls`.** They cost work only while nothing is
  published. Not chosen now: they wait until an outside user is in sight.
- **The backoff into the core or into `opamp-connect`.** Rejected: the Server's S3 store and
  fleet state, and the Client's package downloads and Supervisor restarts, take it, and none of
  them speaks OpAMP. In the OpAMP layer, the Server's S3 code would depend on OpAMP.
- **The name `opamp-client-server`, or `opamp-net`.** Not chosen: the first is long and says
  nothing the features do not, and the second invites what is not a driver. `opamp-connect` says
  what the crate does to the protocol: it connects it.
- **`opamp` keeps the transport layer, as today.** One crate fewer, and no item becomes public.
  Rejected: the `CONNECT` tunnel would land in the OpAMP crate, the Client's Supervisor would keep
  naming the protocol for a restart backoff, and no one could take the hardened listener without
  OpAMP.
- **The transport layer in `fleet-tls`.** One crate fewer, and the tunnel sits beside the HTTPS
  clients, as [DEV-eight-crates-tls-pki-apart §25](DEV-eight-crates-tls-pki-apart.md) had it.
  Rejected: the TLS crate would take `axum`, `axum-server`, `hyper`, `socket2` and
  `tokio-tungstenite`, and the operator tool, which builds HTTPS clients with `fleet-tls`, would
  link a server stack.
- **Two crates, one per side,** a listener crate and a connect crate. Rejected: the sides share
  the WebSocket configuration, the spread and the loopback rule. Features already keep a client
  from linking the server stack, as `opamp`'s do.
- **The paced WebSocket upgrade in the same tickets as the move.** `fleet-transport` would hand an
  application a paced socket at once, and no item would be public only for `opamp`. Not chosen:
  it is a new interface, not a move, and the upgrade calls the `Handler` between the checks and
  the answer. The move stays pure, the widened items stay `#[doc(hidden)]`, and the upgrade
  follows in a ticket of its own
  ([DEV-ten-crates-drivers-apart §29](DEV-ten-crates-drivers-apart.md)).
- **The ping and end loop moves with `Silence` in the split.** `opamp`'s WebSocket driver and the
  Gateway's upstream pool each write the loop that pings a silent WebSocket and ends it. Moving it
  now would change both callers. Not chosen for the move: the liveness helper of
  [DEV-ten-crates-drivers-apart §29](DEV-ten-crates-drivers-apart.md) replaces both loops in
  the ticket of the paced upgrade.
- **`Silence::of` moves with the bounds.** Rejected: it reads a heartbeat interval, and what that
  interval means is OpAMP's
  ([DEV-ten-crates-drivers-apart §27](DEV-ten-crates-drivers-apart.md)).
- **`open` keeps taking `opamp::client::ws::Settings`.** Rejected: the settings carry the heartbeat,
  an OpAMP item. The new signature with neutral inputs is the one change to a signature that the
  move makes.
- **The whole WebSocket driver of the client moves.** Rejected: the loop sends a `Session`'s
  reports, says goodbye per Agent and closes with 1009 on an OpAMP message past the limit. That is
  the protocol.
- **`ClientTls` and the HTTPS client builder move from `fleet-tls` to `fleet-transport`.** The TLS
  crate would hold TLS alone, and every HTTPS client would be built where its proxy is set.
  Rejected, for good: an HTTPS client is a TLS configuration on `reqwest`'s builder, and its trust,
  identity, redirect rule and timeouts are TLS policy. The operator tool builds HTTPS clients and
  opens no listener or WebSocket, so it would link the transport crate for nothing. A proxy is one
  setting on the builder, and `fleet-transport` sets it there.
- **A record that adds the crate and supersedes nothing.** Shorter. Rejected: it contradicts
  [DEV-nine-crates-transport-apart §1](DEV-nine-crates-transport-apart.md),
  [DEV-nine-crates-transport-apart §3](DEV-nine-crates-transport-apart.md),
  [DEV-nine-crates-transport-apart §11](DEV-nine-crates-transport-apart.md) and
  [DEV-nine-crates-transport-apart §26](DEV-nine-crates-transport-apart.md), and an accepted record
  changes only by supersession
  ([NUC-decisions-are-proposed-then-accepted §6](NUC-decisions-are-proposed-then-accepted.md)). The
  `Narrows` field serves a clause of a `NUC-` ADR alone.
- **Wait for the next normalization to fold the crate in.** Rejected: the split would contradict
  an accepted record until then, and a normalization restates what is decided, it decides
  nothing new.
- **The name `fleet-net`.** Short, and free of the protocol's sense of *transport*. Not chosen: it
  says no more than `fleet-util` does, and a crate of that name invites what belongs nowhere else.
- **The name `fleet-conn`.** Says *connection*. Not chosen: an abbreviation the workspace uses
  nowhere else, and the listener is not a connection.
- **The name `fleet-wire`.** Rejected: the *wire layer* is `opamp`'s protobuf types and framing
  ([DEV-ten-crates-drivers-apart §1](DEV-ten-crates-drivers-apart.md)).
- **The name `fleet-http`.** Rejected: the crate also opens a bare TCP connection and a WebSocket,
  and will carry a `CONNECT` tunnel under any protocol.

- **Separate repositories for `opamp`, `fleet-tls` and `fleet-pki`.** The human asked about it and
  was advised against it. Rejected: each crate would need its own CI, release and version pins
  before any outside user exists. A change across them, such as this split or the `CONNECT`
  tunnel, would take several pull requests in order. The end-to-end suites that hold both ends
  would run against released versions instead of the tree.
- **TLS stays inside `opamp`, as today.** One crate fewer. Rejected: the operator tool links the
  OpAMP protocol stack to build an HTTPS client, the ML-DSA-65 key code stays twice, and the
  `CONNECT` tunnel, which is no part of OpAMP, would land in the OpAMP crate.
- **Certificate issuing inside `fleet-tls`.** Rejected: only the Server and the operator tool
  issue. The Client would link CA code, and a TLS crate would carry `rcgen`'s and `x509-cert`'s
  builders.
- **One crate for both TLS and the certificate code,** such as `fleet-crypto`. Considered: one crate
  fewer, and the duplicate goes away without a crate edge. Rejected: `opamp` depends on the TLS, so
  a classical OpAMP user would link `rcgen`, `x509-parser` and `time` for nothing. The trees the
  eight-crate record measured put that at 141 against about 168 crates for `client,server`.
- **`opamp` takes the TLS by an abstraction and does not depend on `fleet-tls`.** A `Connection`
  would carry a prebuilt `rustls::ClientConfig` and `reqwest::Client`, and the listener a prebuilt
  `ServerConfig`, or a trait would hand them over. It keeps `opamp` free of a second crate of this
  workspace, which a registry user may prefer. Not chosen: the TLS 1.3 floor of
  [DEV-ten-crates-drivers-apart §4](DEV-ten-crates-drivers-apart.md) holds today because
  `opamp` builds the configuration itself. Handed one, it would hold only where the application
  keeps it. The human chose the direct dependency on 2026-12-07. The abstraction can still come in a
  later record when a user asks for it.
- **`fleet-tls` depends on `fleet-pki` in every build.** Rejected: a classical build of `opamp`
  would link `rcgen` and `x509-parser` for ML-DSA code it does not carry.
- **`fleet-tls` without a `client` feature.** Simpler. Rejected: `opamp`'s `server` feature would
  then link `reqwest` and `webpki-roots`, which it does not today.
- **Keep `fleet_core::x509` and `opamp::tls` as modules that re-export the new crates.** The paths
  other ADRs name would stay true. Rejected for the reason
  [DEV-ten-crates-drivers-apart §16](DEV-ten-crates-drivers-apart.md) gives for `fleet-util`:
  an item would have two paths in use, and an ADR's *Applies to* would name a shim.
- **The host URI stays with the certificate reading in `fleet-pki`.** Rejected: it is this product's
  name in a crate meant for anyone
  ([DEV-ten-crates-drivers-apart §27](DEV-ten-crates-drivers-apart.md)).
- **Leaving the key of `Identity` in a plain `Vec<u8>`.** It keeps the TLS crate free of
  `zeroize`. The Client's private key then stays readable in freed memory after every reconnect
  that drops an `Identity`. The workspace once held the key so;
  [DEV-six-crates-tokio-axum-socket2 §3](DEV-six-crates-tokio-axum-socket2.md) and
  [DEV-six-crates-tokio-axum-socket2 §4](DEV-six-crates-tokio-axum-socket2.md) replaced it.
- **A `Drop` on `Identity` that wipes the key, with the field type unchanged.** It hides the
  wiping from the type, and a caller that moves the key out takes an unwiped buffer. The field
  type says it.
- **Setting `TCP_NOTSENT_LOWAT` through `libc`.** It needs unsafe code, which `fleet-transport`
  forbids. `socket2` wraps the same call safely and is already in the tree.
- **Leaving `socket2` out of
  [DEV-ten-crates-drivers-apart §29](DEV-ten-crates-drivers-apart.md) as an incidental
  dependency.** The clause would then misstate the crate's dependencies, and the next reader would
  take the manifest for the mistake.
- **The operator tool depends on the Client, and a test holds it to a list of Client paths.**
  The workspace once had it so. Rejected: the tool linked 56 crates only the Client needs,
  recompiled with every change to the Client, and was built on one of the two ends it serves.
- **The Client-and-tool items in `fleet-core`,** the tool counting as an end. Rejected: the
  Server links `fleet-core`, and would link the tar, zip and 7z readers and the no-follow file
  layer it never calls.
- **Choose the crate by dependency rather than by who shares.** `fleet-util` would take only shared
  code whose dependencies the Server must not link, and `tree` would stay in `fleet-core`.
  Rejected: that is a judgement made in review, while a test decides who names a module.
- **Keep thin modules in the Client that re-export `fleet-util`.** The paths other ADRs name would
  stay true while the code moved. Rejected: an item would have two paths in use, and an ADR's
  *Applies to* would name a shim instead of the code it governs.
- **Hold `[dev-dependencies]` to the same rule.** Rejected: the end-to-end tests of
  OPS-operator-program-fleetctl run the real Server and the real Client in-process.
  `CARGO_BIN_EXE_opamp-fleetctl` resolves only inside the crate that declares the binary
  ([DEV-ten-crates-drivers-apart §21](DEV-ten-crates-drivers-apart.md)), so those tests cannot
  move to another crate.
- **A name that says what the crate holds, such as `fleet-files`.** Not chosen: the human chose
  `fleet-util`. A crate of that name invites code that belongs nowhere else;
  [DEV-ten-crates-drivers-apart §16](DEV-ten-crates-drivers-apart.md) and its test admit only
  what the Client and the operator tool share.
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
- **Keep the connection material with the application,** `opamp` handing out a router and never a
  listener, and the application building the TLS connector, the HTTP client and the headers.
  Rejected: three surfaces would write the same connect, the Server's TLS would be built twice
  (`fleet-server` and the Gateway) with the same ALPN fix, and the bounds of one listener would be
  missing from the others. [DEV-ten-crates-drivers-apart §9](DEV-ten-crates-drivers-apart.md)
  meets the policy argument: it keeps every decision about the material with the application.
- **Let `opamp` or `fleet-tls` read the files and the TOML sections itself.** Rejected: a
  publishable crate would impose this project's file layout and configuration format on every
  user, and a test would need files where it passes bytes.
- **The choice of TLS material and credential in `opamp` or `fleet-tls`.** That choice is this
  project's policy, not the protocol, so each end makes it and hands the result over
  ([DEV-ten-crates-drivers-apart §9](DEV-ten-crates-drivers-apart.md)).
- **Move the CSR flow into `opamp` or `fleet-pki` too.** Not chosen: OpAMP carries the CSR, but
  which key a host makes and which proofs its request carries is this project's policy. It can
  follow once a second user wants it.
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
  version grammar would sit in a crate others build from a registry, outside any checkout
  ([DEV-ten-crates-drivers-apart §2](DEV-ten-crates-drivers-apart.md)).
- **Resolving the stub from the test binary's directory.** The suite would pass or fail depending
  on the command that ran it.
- **Moving the supervision core into its own crate for testability.** A library target meets the
  need without turning every internal seam into a crate API.
- **Operator tools inside `fleet-agent`, or `archive` moved into `opamp`.** The first keeps
  tooling in the crate that runs on every managed host. The second puts something only this
  project's Client and tool implement into the publishable crate, since the Server never opens an
  artifact.
- **A separate repository for the tools, or duplicated items.** The tools' correctness is defined
  by what the Client can install, and `unix_mode_attributes` must have one definition.
- **YAML.** The OpenTelemetry ecosystem's format, but with indentation and implicit-typing failure
  modes in hand-edited files, and `serde_yaml` is unmaintained.
- **JSON, or environment variables and flags only.** JSON has no comments. Flags cannot carry the
  Client's per-Supervisor structure, and a file is what an installer lays down and an operator
  diffs.

## Sources / Prior art

- [DEV-nine-crates-transport-apart](DEV-nine-crates-transport-apart.md), its sources included, which
  stay valid for every clause restated here.
- The code read on 2026-12-09 at `88e393fc8`: `crates/opamp/Cargo.toml`, `crates/opamp/src/lib.rs`,
  `crates/opamp/src/client/` (`mod.rs`, `protocol.rs`, `connection.rs`, `http.rs`, `ws.rs`) and
  `crates/opamp/src/server.rs` with `server/protocol.rs`. `client::protocol` names `tracing` for
  three lines, and one of its tests names `fleet_transport::client::Backoff`; that test moves to
  `opamp-connect` or takes a plain `Duration`. `server::protocol` names only `opamp` and the
  standard library. The client's `Session`, `ReportSink` and `StopSignal` name no runtime.
- `crates.io`'s index, queried on 2026-12-09: no crate named `opamp-connect` or `opamp` is
  registered, so no registry user holds a version of `opamp`.
- `docs/backlog/opamp-core-apart-from-its-drivers.md`, the human's direction of 2026-12-09, which
  this record carries and which leaves the backlog with it.
- [DEV-eight-crates-tls-pki-apart](DEV-eight-crates-tls-pki-apart.md) and
  [DEV-six-crates-tokio-axum-socket2](DEV-six-crates-tokio-axum-socket2.md), their sources
  included, which stay valid for every clause restated here. The crate counts the eight-crate
  record measured stand in its Context, not here.
- The code read on `main` at `5b45d9a6d`: `crates/opamp/src/client/` (`mod.rs`, `backoff.rs`,
  `connection.rs`, `http.rs`, `ws.rs`), `crates/opamp/src/server.rs` and `crates/opamp/src/server/`
  (`listen.rs`, `pace.rs`), `endpoint.rs`, `frame.rs`, `websocket.rs` and `random.rs`, and the
  callers of `opamp::client::Backoff` in the Client's Supervisor and package downloads.
- [RFC 9110, section 10.2.3](https://www.rfc-editor.org/rfc/rfc9110#section-10.2.3), `Retry-After`:
  an HTTP header of the HTTP specification, not of OpAMP. Recalled, not read for this record.
- [RFC 6455](https://www.rfc-editor.org/rfc/rfc6455): the frames and control frames the pace
  floor reads are WebSocket's, not OpAMP's. OpAMP's own part is the header in front of each
  protobuf message, in `frame`. Recalled, not read for this record.
- The OpAMP specification asks a client for *"exponential backoff strategy with jitter"*, as
  `crates/opamp/src/client/backoff.rs` quotes it. The backoff serves that MUST from a crate below
  the protocol. Taken from the quote in the code, not checked against the specification.
- `crates.io`'s API, queried on 2026-12-07: `fleet-transport`, `fleet-net` and `fleet-conn` are
  not registered.
- `opamp-go` keeps its TLS in the application's `tls.Config`, not in the protocol module: the
  prior art of the abstraction this record does not choose.

## Consequences

- This record serves no goal and no quality goal of `docs/SPECIFICATION.md` directly. It serves
  order in the project's own code, which the human asked for on 2026-12-09, and tests of the
  protocol that need no network.
- Positive: the protocol's state machines and their tests build on `prost`, `uuid` and `flate2`
  alone. A test of a reply's meaning starts no runtime.
- Positive: the compiler decides that the protocol does not reach for the network. A `use` of a
  driver in the core does not build.
- Positive: a breaking release of `fleet-tls` or `fleet-transport` breaks `opamp-connect` alone.
  `opamp` follows the Baseline and nothing else.
- Negative / trade-offs: the API of `opamp` breaks: its features go, and its drivers move to another
  crate. Nothing is published, so no registry user is broken
  ([DEV-ten-crates-drivers-apart §2](DEV-ten-crates-drivers-apart.md)). The Server, the Client, the
  fuzz targets and the interop tests change their imports.
- Negative / trade-offs: five crates to version and, once the maintainer decides, to publish in
  order.
- Negative / trade-offs: the three log lines of `client::protocol` move to the caller of
  `receive`, so `Received` grows by what they said.
- Positive: `opamp`, `fleet-transport`, `fleet-tls` and `fleet-pki` are each usable on their own.
  A Rust user gets the hardened listener, its pace floors and a bounded WebSocket connect without
  OpAMP, and a TLS 1.3 provider with ML-DSA-65 and the hybrid group without either.
- Positive: the Supervisor's restarts and the package downloads take their backoff from a crate
  about connections. Nothing outside the protocol names `opamp` for it.
- Positive: the `CONNECT` tunnel lands once, in a crate about opening connections, beside the
  bounded opening it extends.
- Positive: `opamp-connect`'s `server` feature names no listener dependency: no `axum-server`,
  `socket2`, `rustls`, `ring` or `fleet-tls`.
- Positive: the ML-DSA-65 key code stands once, in `fleet-pki`, and the Client links no issuing
  code (Q-3), as the eight-crate record decided.
- Positive: one lockfile and one toolchain still hold, and both ends share `opamp`, `opamp-connect`,
  `fleet-transport` and `fleet-tls`, so they cannot drift on the wire types, the Baseline's fixed
  strings, the gzip rule, the TLS floor, the bounds of a connection, or the communication around
  them.
- Positive: the Server is one binary embedding its UI. The operations that write to a host are
  tested on all three platforms. `crates/fleet-agent` is what runs on a managed host, and its
  manifest says so.
- Positive: a test decides which internal crate an item belongs in, and which crate may name
  which; review does not argue it.
- Negative / trade-offs: the build gets no measured gain. A change to `fleet-transport` recompiles
  `opamp-connect` and every end, and no longer `opamp`.
- Negative / trade-offs: items once private to `opamp` are public items of a published crate
  until the paced upgrade and the liveness helper land. They carry `#[doc(hidden)]` and are no
  stable API, but a registry user can still call them. The crate is not published before then
  unless the maintainer decides otherwise.
- Negative / trade-offs: `opamp-connect`'s `Connection` names `fleet-tls`'s `ClientTls`, and
  `opamp_connect::client::Connection::connect_websocket` returns `fleet-transport`'s socket. So a
  breaking release of either is a breaking change of `opamp-connect`.
- Negative / trade-offs: until the paced upgrade lands, the WebSocket tests of the pace floors,
  the session cap and the drain stay in `opamp-connect`, because the upgrade stays there.
  `fleet-transport`'s own suite holds the frame reader and the listener's bounds, and not the
  message floor end to end.
- Negative / trade-offs: *transport* names two things in this workspace: OpAMP's two transports
  and this crate below them. A reader tells them apart by the crate.
- Negative / trade-offs: with `post-quantum`, `opamp-connect` links `fleet-pki` and its `rcgen`,
  `x509-parser` and `x509-cert`, as the eight-crate record measured.
- Negative / trade-offs: `tokio-tungstenite`'s socket and its `Connector` are part of the API of
  `fleet-transport` and, through `connect_websocket`, of `opamp-connect`. `axum-server` is not: the
  listener's `Handle` holds `axum_server::Handle` in a private field.
- Negative / trade-offs: the listener attaches the per-connection extensions with
  `Router::layer`, which rebuilds the route table once per accepted connection. It is unmeasured.
- Negative / trade-offs: `tokio` and axum are a deep commitment; reversing them touches every I/O
  boundary. A UI change needs a Server rebuild.
- Negative / trade-offs: `pub` inside the Client does not mean "interface", and the compiler does
  not warn about a `pub` item nothing uses. Operators coming from OpenTelemetry meet a second
  format for the fleet tooling itself. A crate named `fleet-util` reads as a place for anything;
  [DEV-ten-crates-drivers-apart §16](DEV-ten-crates-drivers-apart.md) and its test hold it.
- Negative / trade-offs: accepting this record flips the old one, and every `Verifies:` marker and
  citation of it outside `docs/adr/` and `CHANGELOG.md` moves to this one in the same change: 338
  lines in 116 files on 2026-12-09. The clauses keep their numbers, so the map moves the
  identifier alone.
- Negative / trade-offs: accepted ADRs name the old paths in their *Applies to*, their clauses and
  their *Enforcement*, and two of them link a file that moves away.
  [DEV-ten-crates-drivers-apart §28](DEV-ten-crates-drivers-apart.md) governs until a
  normalization restates them. The plan of this split lists them.
- Negative / trade-offs: the integration branches under `feat/` move their imports and paths by the
  map of [DEV-ten-crates-drivers-apart §28](DEV-ten-crates-drivers-apart.md) when they are
  next rebased.
- Follow-ups: the ML-DSA-65 verification, which `fleet-tls` and `fleet-pki` each still carry in a
  form of their own; the first `cargo publish` of each crate; an abstraction of the TLS in
  `opamp-connect` if a registry user asks for one; traits over the transport and the clock if a
  user of another stack asks for them; neutral names for `fleet-transport` and `fleet-tls` once an
  outside user is in sight; the CSR flow in `opamp` or `fleet-pki` if a second user wants
  it; finer features if a user asks for one transport alone.

## Enforcement

The tests below carry `Verifies: DEV-ten-crates-drivers-apart`.

- `crates/opamp/src/lib.rs` `the_crate_version_is_the_baselines` fails when the crate's
  `MAJOR.MINOR` and `opamp::BASELINE` disagree
  ([DEV-ten-crates-drivers-apart §2](DEV-ten-crates-drivers-apart.md)).
- `cargo publish --dry-run` of `fleet-pki`, `fleet-tls`, `fleet-transport`, `opamp` and
  `opamp-connect` together
  builds them from the packaged sources outside any checkout
  ([DEV-ten-crates-drivers-apart §1](DEV-ten-crates-drivers-apart.md),
  [DEV-ten-crates-drivers-apart §2](DEV-ten-crates-drivers-apart.md)).
- [`scripts/check-rust.sh`](../../scripts/check-rust.sh) lints `opamp`, `opamp-connect`,
  `fleet-transport`, `fleet-tls` and `fleet-pki` with each feature set
  [DEV-ten-crates-drivers-apart §3](DEV-ten-crates-drivers-apart.md) names. The `rust` job of
  [`.github/workflows/checks.yml`](../../.github/workflows/checks.yml) runs it.
- [`scripts/check-rust.sh`](../../scripts/check-rust.sh) holds the links of
  [DEV-ten-crates-drivers-apart §24](DEV-ten-crates-drivers-apart.md) and
  [DEV-ten-crates-drivers-apart §25](DEV-ten-crates-drivers-apart.md):
  - It fails when the normal dependency graph of `fleet-agent` alone turns on `issue` of
    `fleet-pki`.
  - It fails when `opamp-connect` with `client,server` and without `post-quantum` links
    `fleet-pki`.
  - It still fails when the default build links `ml-dsa` or `libcrux-ml-kem`.
- [`scripts/check-rust.sh`](../../scripts/check-rust.sh) fails when `fleet-transport` built without
  a feature has a dependency
  ([DEV-ten-crates-drivers-apart §29](DEV-ten-crates-drivers-apart.md)). Its self-test
  [`scripts/test-check-rust.sh`](../../scripts/test-check-rust.sh) carries a case that shows it
  fails.
- `crates/fleet-tls/src/lib.rs` holds
  [DEV-ten-crates-drivers-apart §4](DEV-ten-crates-drivers-apart.md):
  - `reads_a_certificate_and_a_key`, `a_file_holding_no_certificate_is_an_error` and
    `a_file_holding_no_key_is_an_error`, the PEM readers;
  - `reads_every_certificate_of_a_bundle_in_order` and
    `the_first_certificate_of_a_file_is_its_first_certificate_block`, the order of a bundle;
  - `the_key_of_an_identity_is_held_in_a_zeroizing_buffer`, which binds the field to
    `Zeroizing<Vec<u8>>` at compile time;
  - `the_provider_offers_tls_1_3_suites_alone`, the process-wide provider.
- `crates/fleet-transport/tests/server_listen.rs` `a_client_offering_only_tls_1_2_is_refused` and
  `crates/fleet-tls/src/client.rs` `no_tls_material_still_offers_tls_1_3_alone` hold the TLS 1.3
  floor ([DEV-ten-crates-drivers-apart §4](DEV-ten-crates-drivers-apart.md),
  [DEV-ten-crates-drivers-apart §10](DEV-ten-crates-drivers-apart.md)).
- `crates/opamp-connect/tests/server_endpoint.rs` drives the endpoint over both transports
  ([DEV-ten-crates-drivers-apart §5](DEV-ten-crates-drivers-apart.md)):
  - `a_plain_http_exchange_is_answered_by_the_handler`;
  - `plain_http_refusals_and_empty_replies_keep_their_shape`;
  - `the_body_rules_are_the_specifications`;
  - `a_refused_connection_gets_the_handlers_status_and_headers`;
  - `a_websocket_carries_replies_and_pushes`;
  - `an_oversized_websocket_message_is_closed_with_1009`;
  - `a_websocket_only_endpoint_on_any_path_serves_no_plain_http`.
- These tests hold the reading of the frames
  ([DEV-ten-crates-drivers-apart §5](DEV-ten-crates-drivers-apart.md)):
  - `crates/opamp-connect/tests/server_listen.rs`
    `a_message_kept_open_by_pings_between_its_fragments_closes_with_1008`;
  - `crates/opamp-connect/tests/server_listen.rs` `a_websocket_that_only_pings_stays_open`;
  - `crates/fleet-transport/src/server/pace.rs`
    `data_frames_carry_a_message_and_control_frames_do_not` and
    `pings_alone_put_no_message_in_flight`.

  The first two drive a WebSocket through `opamp-connect`'s endpoint, so they are in its tests.
- These tests prove the bounds and the client-certificate rule of the listener
  ([DEV-ten-crates-drivers-apart §6](DEV-ten-crates-drivers-apart.md),
  [DEV-ten-crates-drivers-apart §10](DEV-ten-crates-drivers-apart.md)):
  - `crates/fleet-transport/tests/server_listen.rs`
    `a_connection_that_never_finishes_its_headers_is_hung_up_on`, the header-read bound;
  - `crates/fleet-server/tests/connection_setup.rs`
    `a_connection_that_never_finishes_its_headers_is_hung_up_on`, the same bound on the Server;
  - `crates/fleet-agent/tests/gateway_tls.rs`
    `a_downstream_connection_that_never_finishes_its_headers_is_hung_up_on`, on the Gateway;
  - `crates/fleet-agent/src/supervisor/endpoint.rs`
    `a_half_finished_upgrade_is_dropped_and_the_endpoint_keeps_serving`, on the Supervisor
    Endpoint;
  - `crates/fleet-transport/tests/server_listen.rs`
    `a_required_client_certificate_refuses_the_handshake_without_one`, the required certificate;
  - `crates/fleet-transport/tests/server_listen.rs`
    `an_optional_client_certificate_is_carried_into_the_request`, the optional certificate;
  - `crates/fleet-transport/tests/server_listen.rs`
    `a_plaintext_listener_off_the_loopback_is_refused`, the loopback rule;
  - `crates/opamp-connect/tests/server_listen.rs`
    `a_drain_cuts_a_stuck_websocket_session_at_its_deadline`, the bounded drain, which is in
    `opamp-connect`'s tests because it drains a WebSocket session.
- `crates/opamp/src/client/protocol.rs`, and `crates/opamp-connect/src/client/ws.rs` and `http.rs`,
  keep the client-side MUSTs under test
  ([DEV-ten-crates-drivers-apart §7](DEV-ten-crates-drivers-apart.md)). The tests of `protocol.rs`
  run without a runtime.
- `crates/fleet-transport/src/client/backoff.rs` and `crates/fleet-transport/src/client/ws.rs` hold
  the backoff, the bounded opening and `Silence`, and `crates/fleet-transport/src/response.rs`
  holds the reading of a `Retry-After`
  ([DEV-ten-crates-drivers-apart §29](DEV-ten-crates-drivers-apart.md)). Their tests move
  with them under their names.
- These tests hold the client connection and its cleartext rule
  ([DEV-ten-crates-drivers-apart §8](DEV-ten-crates-drivers-apart.md)):
  - `crates/opamp-connect/src/client/connection.rs`
    `the_scheme_picks_the_transport_and_anything_else_is_refused`,
    `plaintext_is_refused_off_the_loopback_literals`, `the_credential_header_is_sensitive` and
    `a_probe_of_an_endpoint_that_never_answers_fails_within_the_bound`;
  - `crates/fleet-transport/src/loopback.rs` `only_the_loopback_literals_are_loopback` and
    `plaintext_urls_are_accepted_on_the_loopback_literals_alone`;
  - `crates/opamp-connect/tests/client_connection.rs`
    `the_probe_connects_with_the_described_material_on_both_transports`,
    `a_redirect_is_not_followed`, `an_https_client_follows_no_redirect` and
    `a_run_carries_the_session_over_the_transport_the_scheme_names`.
- `crates/fleet-agent/tests/enrolment_e2e.rs`
  `an_enrolment_and_a_renewal_each_issue_one_certificate_over_websocket` and
  `an_enrolment_and_a_renewal_each_issue_one_certificate_over_http` issue one certificate per
  enrolment and per renewal
  ([DEV-ten-crates-drivers-apart §9](DEV-ten-crates-drivers-apart.md)).
- The structural test `crates/fleet-core/tests/dependency_direction.rs` lists every module of every
  library crate, `opamp-connect`, `fleet-transport`, `fleet-tls` and `fleet-pki` included. The
  application suites run on the code in `opamp`, `opamp-connect`, `fleet-transport` and `fleet-tls`
  ([DEV-ten-crates-drivers-apart §9](DEV-ten-crates-drivers-apart.md),
  [DEV-ten-crates-drivers-apart §10](DEV-ten-crates-drivers-apart.md)).
- `crates/fleet-core/tests/dependency_direction.rs` holds
  [DEV-ten-crates-drivers-apart §26](DEV-ten-crates-drivers-apart.md) and
  [DEV-ten-crates-drivers-apart §27](DEV-ten-crates-drivers-apart.md):
  - `each_crate_names_only_the_workspace_crates_below_it` reads the dependency tables of every
    manifest. It fails naming the crate and the dependency
    [DEV-ten-crates-drivers-apart §26](DEV-ten-crates-drivers-apart.md) does not allow.
  - The same test fails when a crate re-exports an item of `fleet-tls`, `fleet-pki` or
    `fleet-transport`.
  - `the_neutral_crates_name_nothing_of_this_project` reads the shipped code of `fleet-tls`,
    `fleet-pki` and `fleet-transport`. It fails on a `urn:opamp-fleet:` URI, the product's name,
    or a path into another workspace crate but each other, a path into `opamp` or
    `opamp-connect` included.
- `crates/fleet-core/tests/dependency_direction.rs` holds
  [DEV-ten-crates-drivers-apart §1](DEV-ten-crates-drivers-apart.md) and
  [DEV-ten-crates-drivers-apart §30](DEV-ten-crates-drivers-apart.md), with two tests the change
  that moves the drivers adds:
  - `the_opamp_core_depends_on_prost_uuid_and_flate2_alone` reads `crates/opamp/Cargo.toml`. It
    fails when its `[dependencies]` name another crate, or when it declares a feature.
  - `the_opamp_core_reads_no_clock_and_logs_nothing` reads the shipped code of `opamp`. It fails on
    `Instant::now`, `SystemTime::now`, `tokio`, `tracing` or `std::net`.
- The workspace manifest lists the ten members
  ([DEV-ten-crates-drivers-apart §11](DEV-ten-crates-drivers-apart.md)). Cargo refuses a
  dependency cycle, so `fleet-agent` cannot come to depend on `fleet-tools`
  ([DEV-ten-crates-drivers-apart §22](DEV-ten-crates-drivers-apart.md)).
- [`scripts/check-build-hardening.sh`](../../scripts/check-build-hardening.sh) fails when
  `rust-toolchain.toml` pins no exact compiler version
  ([DEV-ten-crates-drivers-apart §11](DEV-ten-crates-drivers-apart.md)). It holds every crate
  root to `#![forbid(unsafe_code)]`, `fleet-transport`'s included. Its self-test
  [`scripts/test-check-build-hardening.sh`](../../scripts/test-check-build-hardening.sh) carries the
  marker.
- [`.github/workflows/checks.yml`](../../.github/workflows/checks.yml) runs `rust` on Linux and
  `client-windows` and `client-macos` on Windows and macOS
  ([DEV-ten-crates-drivers-apart §15](DEV-ten-crates-drivers-apart.md)).
  [`.github/workflows/ci.yml`](../../.github/workflows/ci.yml) runs `release-build`
  ([DEV-ten-crates-drivers-apart §15](DEV-ten-crates-drivers-apart.md),
  [DEV-ten-crates-drivers-apart §21](DEV-ten-crates-drivers-apart.md)).
- `crates/fleet-util/tests/who_shares.rs` `each_shared_module_sits_in_the_crate_its_users_choose`
  reads the sources of `fleet-server`, `fleet-agent` and `fleet-tools`. It fails, naming the module,
  in each of these cases
  ([DEV-ten-crates-drivers-apart §16](DEV-ten-crates-drivers-apart.md)):
  - a module of `fleet-util` that the Client or the tool does not name;
  - a module of `fleet-util` that the Server names;
  - a module of `fleet-core` that no Server code names;
  - a `pub use` of a `fleet_util::` item;
  - a manifest of `fleet-server` that names `fleet-util`.
- `crates/fleet-core/tests/pkcs11_written_once.rs`
  `every_user_of_a_token_calls_the_primitives_of_the_core_and_restates_none` fails when a token user
  restates a primitive of `fleet-core`'s `pkcs11`
  ([DEV-ten-crates-drivers-apart §16](DEV-ten-crates-drivers-apart.md),
  [DEV-ten-crates-drivers-apart §18](DEV-ten-crates-drivers-apart.md)).
- These tests hold [DEV-ten-crates-drivers-apart §17](DEV-ten-crates-drivers-apart.md):
  - `crates/opamp/src/attributes.rs` `an_empty_string_is_not_a_value`;
  - `crates/opamp/src/endpoint.rs` `a_gzip_bomb_buys_no_more_memory_than_a_plain_body_would`,
    `what_is_not_gzip_under_a_gzip_header_is_refused` and
    `an_encoding_this_endpoint_does_not_implement_names_itself`.
- The test
  [`crates/fleet-agent/tests/supervisor_process.rs`](../../crates/fleet-agent/tests/supervisor_process.rs)
  spawns `stub_agent` through `CARGO_BIN_EXE_stub_agent`
  ([DEV-ten-crates-drivers-apart §21](DEV-ten-crates-drivers-apart.md)). The test
  [`crates/fleet-agent/tests/self_update_e2e.rs`](../../crates/fleet-agent/tests/self_update_e2e.rs)
  imports `fleet_agent::packages::update::EXIT_RESTART_FOR_UPDATE`
  ([DEV-ten-crates-drivers-apart §19](DEV-ten-crates-drivers-apart.md),
  [DEV-ten-crates-drivers-apart §21](DEV-ten-crates-drivers-apart.md)).
- `crates/fleet-tools/tests/depends_on_neither_end.rs` holds
  [DEV-ten-crates-drivers-apart §22](DEV-ten-crates-drivers-apart.md):
  - `the_operator_tool_depends_on_neither_end` reads `crates/fleet-tools/Cargo.toml`. It fails
    when `[dependencies]` or a target-specific dependency table names `fleet-agent`,
    `fleet-server`, `opamp` or `opamp-connect`.
  - `the_operator_tool_links_neither_end` fails when a normal dependency chain on the host's
    platform brings either end into the tool.
- `crates/fleet-server/src/config.rs` `rejects_unknown_keys` and
  `crates/fleet-agent/src/config/mod.rs` `rejects_an_unknown_scheme_and_unknown_keys` hold
  [DEV-ten-crates-drivers-apart §23](DEV-ten-crates-drivers-apart.md).

**Not mechanically decidable:** review makes seven judgements:

- whether two of the Server, the Client and the operator tool implement a piece of code identically
  ([DEV-ten-crates-drivers-apart §16](DEV-ten-crates-drivers-apart.md),
  [DEV-ten-crates-drivers-apart §18](DEV-ten-crates-drivers-apart.md));
- whether a widened item is needed
  ([DEV-ten-crates-drivers-apart §20](DEV-ten-crates-drivers-apart.md));
- whether an item is generic enough for `fleet-tls` or `fleet-pki`, or means something to this
  project and stays in `fleet-core`
  ([DEV-ten-crates-drivers-apart §24](DEV-ten-crates-drivers-apart.md),
  [DEV-ten-crates-drivers-apart §25](DEV-ten-crates-drivers-apart.md),
  [DEV-ten-crates-drivers-apart §27](DEV-ten-crates-drivers-apart.md));
- whether an item of the transport layer means something to OpAMP and stays in `opamp` or
  `opamp-connect`, or is generic and belongs in `fleet-transport`
  ([DEV-ten-crates-drivers-apart §27](DEV-ten-crates-drivers-apart.md),
  [DEV-ten-crates-drivers-apart §29](DEV-ten-crates-drivers-apart.md));
- whether an item public only because `opamp-connect` or the Gateway calls it carries
  `#[doc(hidden)]`,
  and whether an item of the stable API does not
  ([DEV-ten-crates-drivers-apart §29](DEV-ten-crates-drivers-apart.md));
- whether a session on a moved path read the ADRs of the old path
  ([DEV-ten-crates-drivers-apart §28](DEV-ten-crates-drivers-apart.md));
- whether an item of `opamp-connect` is protocol logic that belongs in the core, though it builds
  there ([DEV-ten-crates-drivers-apart §30](DEV-ten-crates-drivers-apart.md)).

The test of `who_shares.rs` decides which internal crate holds a shared item. The tests of
`dependency_direction.rs` decide which crate may name which, and what the core of `opamp` names.

No check compares the `[features]` tables of `opamp-connect`, `fleet-transport`, `fleet-tls` and
`fleet-pki` with [DEV-ten-crates-drivers-apart §3](DEV-ten-crates-drivers-apart.md),
[DEV-ten-crates-drivers-apart §24](DEV-ten-crates-drivers-apart.md),
[DEV-ten-crates-drivers-apart §25](DEV-ten-crates-drivers-apart.md) and
[DEV-ten-crates-drivers-apart §29](DEV-ten-crates-drivers-apart.md). Review compares them.
`scripts/check-rust.sh` lints each feature alone, so a missing dependency fails the lint.
[`scripts/check-deny.sh`](../../scripts/check-deny.sh) holds every dependency to `deny.toml`'s
advisories, licences and sources.
