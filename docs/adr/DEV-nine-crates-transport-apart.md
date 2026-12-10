# DEV-nine-crates-transport-apart: Nine crates in one Cargo workspace on tokio and axum, the TLS of every end in a product-neutral `fleet-tls`, the certificate code in a product-neutral `fleet-pki` and the hardened listener and connect in a product-neutral `fleet-transport`, the OpAMP protocol in the publishable `opamp` crate reading WebSocket frames itself, two internal shared crates chosen by who shares the code, an operator tool that depends on neither end, and a strict parse of the configuration

- **Status:** ⚪ superseded by DEV-ten-crates-drivers-apart
- **Date:** 2026-12-07
- **Deciders:** Markus Brigl
- **Applies to:** Cargo.toml, `crates/opamp/` (its manifest and `[features]`, `build.rs`, `src/`, `LICENSE`, `NOTICE` and `README.md`), `crates/fleet-transport/`, `crates/fleet-tls/`, `crates/fleet-pki/`, crates/fleet-core/, crates/fleet-util/, every OpAMP connection and listener of `crates/fleet-server/` and `crates/fleet-agent/` (the Server's two planes, the Client's upstream connection and its verification probe, the Gateway's downstream endpoint and upstream pool, the Supervisor Endpoint), every HTTPS client of the Client, the Gateway and the operator tool, every retry the Client spreads with the backoff, `AgentState` in `crates/fleet-agent/src/supervisor/agent.rs`, the Client's `Session` in `crates/fleet-agent/src/connection/transport.rs`, crates/fleet-agent/src/lib.rs and main.rs, crates/fleet-tools/, the bundled UI under crates/fleet-server/static/, the strict parse of server.toml and supervisor.toml, the per-feature lint and the link checks in `scripts/check-rust.sh` and `README.md`, the crate lists of `scripts/check-client-platform.sh`, `scripts/check-build-hardening.sh`, `scripts/sensor-changelog.sh` and `.github/workflows/release.yml`, the dependencies of `fuzz/Cargo.toml`, the crate rules of `crates/fleet-core/tests/dependency_direction.rs`, and every new crate, module placement or dependency, the `[dependencies]` of `crates/fleet-tools/Cargo.toml`, and every `pub use` of a `fleet_util::`, `fleet_tls::`, `fleet_pki::` or `fleet_transport::` item
- **Supersedes:** [DEV-eight-crates-tls-pki-apart](DEV-eight-crates-tls-pki-apart.md)
- **Role:** toolchain

## Context

[DEV-eight-crates-tls-pki-apart](DEV-eight-crates-tls-pki-apart.md) fixes eight crates. Its
reasons still hold, and this record restates every clause of it that stays true, under the same
number. It changes clauses 2, 3, 5, 6, 7, 8, 10, 11, 13, 16, 17, 18, 22, 25, 26, 27 and 28, and
adds clause 29. A citation of the old record therefore moves to this one by its identifier alone.

**Half of `opamp` is not OpAMP.** Read on `main` at `5b45d9a6d`, `opamp` holds, beside the
protocol:

- `server::listen`, the listener every OpAMP surface is served on: TLS from the material an
  application hands it, the 10-second handshake bound, the 30-second header-read bound with the
  timer it needs, the cap on connections and on new ones a second with its `503` and spread
  `Retry-After`, the bounded drain, and the peer certificate and address carried into every
  request;
- `server::pace`, the floor on the pace of every body, every WebSocket message and every write
  ([SEC-tls13-bounded-input-capped-waits §18](SEC-tls13-bounded-input-capped-waits.md),
  [SEC-writes-held-to-pace-floor](SEC-writes-held-to-pace-floor.md)), with the reader that follows
  WebSocket frame headers;
- `client::backoff`, the exponential backoff with equal jitter, the draw after a lost connection
  and the floor and cap on a named wait
  ([SEC-tls13-bounded-input-capped-waits §4](SEC-tls13-bounded-input-capped-waits.md)), and
  `retry_after_seconds`, the reading of a `Retry-After` in delta-seconds;
- in `client::ws`, the opening of a WebSocket: a bound on the name's resolution and one per
  address, tried in turn ([API-silent-websocket-is-ended §3](API-silent-websocket-is-ended.md)),
  with the socket type, the connect error and `Silence`, the bounds of a silent WebSocket;
- `websocket`, the one configuration of every WebSocket either side opens, and `random`, the
  spread both sides draw;
- in `endpoint`, the rule that plaintext goes to the loopback IP literals alone (Q-1).

The OpAMP specification defines none of these. The Client's Supervisor spreads the restarts of a
Managed Process with `opamp::client::Backoff`, and its package downloads retry with it, so code
that has nothing to do with OpAMP names the protocol crate. A Rust user who wants the hardened
listener must take OpAMP with it.

**The proxy has no right home yet.**
[DEV-eight-crates-tls-pki-apart §25](DEV-eight-crates-tls-pki-apart.md) builds the `CONNECT`
tunnel in `fleet-tls`. [CLT-proxy-tunnels-by-connect §9](CLT-proxy-tunnels-by-connect.md) puts the
proxy decision and the `CONNECT` exchange into `opamp::client`. A tunnel is neither TLS nor OpAMP:
it is the opening of a connection, beside the bounded opening that already exists.
[CLT-proxy-tunnel-in-fleet-transport](CLT-proxy-tunnel-in-fleet-transport.md), proposed with this
record, restates the proxy record with its one decision placed in `fleet-transport`.

**What the human decided on 2026-12-07.** The protocol-neutral transport layer leaves `opamp`.
It moves into a crate of its own, reusable by other projects, and `opamp` builds on it.

- On the server side, it takes the hardened listener and the pace floors: the handshake bound, the
  header-read bound, the write pace floor and the peer certificate.
- On the client side, it takes the backoff with jitter and `Retry-After`, the bounded connects,
  and a WebSocket connection with its ping and liveness bounds.
- The HTTP proxy belongs there too, once it is built: the `CONNECT` tunnel, the no-proxy list and
  Basic authentication.
- `opamp` keeps the protobuf messages, OpAMP's WebSocket header and framing, what a refusal and
  its `Retry-After` mean to an OpAMP session, the heartbeat and the capabilities.
- The crate is publishable and names nothing of this project, by the rules `fleet-tls` and
  `fleet-pki` follow. It may depend on `fleet-tls`.
- The split comes before the HTTP proxy tickets, so the proxy lands in the new crate directly.
- The name follows `fleet-tls` and `fleet-pki` unless the code argues otherwise. The human
  proposed `fleet-transport`.

**Where the code draws the cut.** The parts above are generic, but each is called from code that
stays:

- `opamp::server`'s WebSocket upgrade wraps the upgraded stream in `pace`'s frame reader, checks
  each message against the floor and spawns the session on the listener's session set. These items
  are crate-private today. Crossing a crate, they become public.
- The client's WebSocket driver runs the opening, the backoff and `Silence` inside a loop that
  sends an OpAMP `Session`'s reports. The loop stays in `opamp`, and the parts it calls move.
- The plain-HTTP driver reads the `Retry-After` of a `503` or `429` and decides what it means for a
  report. The reading moves, and the meaning stays.
- `Connection`, the description of an OpAMP connection with its heartbeat and poll, stays in
  `opamp`.

**The name.** `fleet-transport` fits the naming of the two neutral crates: a `fleet-` prefix and
the one thing the crate holds. The code argues against it in one respect. In this workspace and in
the OpAMP specification, a *transport* is one of OpAMP's two, WebSocket and plain HTTP:
`opamp::server::Transport`, `crates/fleet-server/src/transport.rs`, the Client's
`crates/fleet-agent/src/connection/transport.rs`, and the title of
[SEC-tls13-bounded-input-capped-waits](SEC-tls13-bounded-input-capped-waits.md). The new crate
carries both of those transports below the protocol, as a transport layer does. So the name says
what it holds in the sense of the network stack, and a reader has to tell the two senses apart.
The alternatives weighed are below.

**What the split does not buy.** No build time was measured, and this record claims no gain in
it. A change to `fleet-transport` recompiles `opamp` and both ends, as a change to `opamp::server`
does today. `opamp`'s `server` feature stops naming `axum-server`, `socket2`, `rustls`, `ring` and
`fleet-tls` directly. A build that serves a listener still links them through `fleet-transport`.

**Measured on 2026-12-07** on `main` at `5b45d9a6d`, by `crates.io`'s API: no crate named
`fleet-transport`, `fleet-net` or `fleet-conn` is registered.

## Decision

We will build one Cargo workspace of nine crates on `tokio` and `axum`, with TLS in `fleet-tls`,
certificates in `fleet-pki` and the hardened connections in `fleet-transport`, all three neutral.

The workspace holds:

- `opamp`, the OpAMP protocol: the wire layer always, and behind `client` and `server` each
  side's protocol end to end, on the listener and connect of `fleet-transport`. It builds its TLS
  with `fleet-tls` from values the application hands it, never from a file or a configuration
  format of its own.
- `fleet-transport`, the listener and the connect every end shares, below any protocol.
- `fleet-tls`, the TLS every end shares and every HTTPS client.
- `fleet-pki`, keys, certificate requests and certificates, with issuing behind a feature.
- `fleet-core`, what the Server shares with the Client or the operator tool, as measured.
- `fleet-util`, what only the Client and the operator tool share, as measured.
- `fleet-server`, the Server.
- `fleet-agent`, the Client, a library under a thin binary.
- `fleet-tools`, the operator tool, depending on neither end.

Both binaries hold their configuration to a strict parse.

1. **The wire layer, without features.** It consists of `proto`, `frame`, `endpoint`, `uid`,
   `attributes` and `BASELINE`. `proto` is generated from the vendored Baseline schema with protox
   ([API-protocol-pinned-interop-checked](API-protocol-pinned-interop-checked.md)). The wire layer
   depends on `prost`, `uuid` and `flate2` only.

2. **Four publishable crates.** `opamp`, `fleet-transport`, `fleet-tls` and `fleet-pki` set
   `publish = true`.
   - `opamp` carries its metadata and opamp-spec's licence beside the schema.
   - The `MAJOR.MINOR` of `opamp` is the Baseline's, and its patch number is its own. A breaking
     change waits for the next Baseline.
   - `fleet-transport`, `fleet-tls` and `fleet-pki` carry their own versions, below 1.0.
   - Every other crate sets `publish = false`.
   - The maintainer decides the first `cargo publish` of each.
   - `fleet-pki` goes to the registry before `fleet-tls`, `fleet-tls` before `fleet-transport`,
     and `fleet-transport` before `opamp`.

3. **The features of `opamp`, none on by default, each linted alone.**
   - `client` adds `tokio`, `tracing`, `tokio-tungstenite`, `futures-util`, `reqwest`, `rustls`,
     `fleet-tls` with its `client` feature, and `fleet-transport` with its `client` feature.
   - `server` adds `tokio`, `tracing`, `axum`, `hyper`, `hyper-util`, `tokio-tungstenite`,
     `futures-util`, and `fleet-transport` with its `server` feature.
   - `post-quantum` turns on `post-quantum` of `fleet-tls` and of `fleet-transport`. `opamp`
     itself names neither `ml-dsa` nor `libcrux-ml-kem`.
   - `server` names `hyper` for its upgrade, which axum carries anyway.
   - `tokio-tungstenite` is the client's own WebSocket library, so both sides frame alike.
   - The lint runs `opamp` with no feature, with `client`, with `server`, and with each of them
     and `post-quantum`.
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
   - `opamp` always builds the `wss://` connector with `fleet-tls` and never leaves it to the
     WebSocket library. So TLS 1.3 holds even in an application that never installed the provider.

   This is the specification's floor (Q-3). The application cannot lower it.

5. **The server endpoint.** `opamp::server` serves both transports on one path. It applies the
   media type, gzip, the limit in both directions, the framing, the 1009 close and the
   per-connection loop.
   - The application implements `Handler`: its `Outbound`, the side that sends a WebSocket
     messages unasked, and `on_connecting`, `on_message`, `on_outbound`, `on_unreadable`,
     `closing`, `on_closed` and `on_unsent`.
   - `router` returns an axum `Router`. The application may add routes and admission layers to it.
   - The WebSocket upgrade is an axum route. It answers the handshake and takes the connection
     through hyper's upgrade.
   - `opamp` frames the connection with `tokio-tungstenite` over `fleet-transport`'s reader that
     follows the frame headers as they arrive
     ([DEV-nine-crates-transport-apart §29](DEV-nine-crates-transport-apart.md)). So it knows
     whether a data message has begun and how much of it has come, apart from the control frames
     between its fragments. This serves the pace floor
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
   - `opamp` hands out a router and no listener. The application serves `opamp`'s router on
     `fleet-transport`'s listener.

7. **The client state machine and its session.** `opamp::client::protocol` decides which fields a
   report carries and what a reply means. It depends on nothing but `opamp` and the standard
   library.
   - The application implements `Session` for one connection carrying any number of Agents:
     `connected`, `routine`, `owed`, `on_reply`, `after_reply`, `changed`, `exchange_failed`,
     `stop` and `goodbyes`.
   - `AfterReply`, `Ended`, `ReportSink` and `StopSignal` are public.
   - Both drivers take their backoff, the reading of a `Retry-After` and, on a WebSocket, the
     opening and `Silence` from `fleet-transport`
     ([DEV-nine-crates-transport-apart §29](DEV-nine-crates-transport-apart.md)). What a refusal,
     its `Retry-After` or an `Unavailable` means to the session stays in `opamp`.

8. **The client connection.** The application describes a connection as
   `opamp::client::Connection`. The description holds the endpoint, the `Authorization` value, the
   message limit, the heartbeat and the poll interval. It holds a `fleet-tls` `ClientTls` with the
   trust anchors and the identity as PEM. `opamp::client` builds everything from that description.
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
   - `fleet-transport` opens the WebSocket, within its bounds. `opamp` hands it the endpoint, the
     headers and the connector it built from the description.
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
    the Client run on the code in `opamp`, `fleet-transport` and `fleet-tls`. Because one listener
    and one connect serve every surface:
    - The Gateway's downstream listener and the Supervisor Endpoint have the header-read and
      handshake bounds the Server has.
    - A plaintext Gateway drains for a bounded time on shutdown, as a TLS one does.
    - The Operator plane and the plain listeners carry the peer address and the peer certificate
      into their requests too. Nothing there reads them.
    - The probe of offered settings applies the message limit and marks the credential sensitive,
      as the long-running connection does.
    - Neither end offers or accepts TLS 1.2
      ([DEV-nine-crates-transport-apart §4](DEV-nine-crates-transport-apart.md)).
    - Plaintext off the loopback is refused rather than warned about
      ([DEV-nine-crates-transport-apart §6](DEV-nine-crates-transport-apart.md) and
      [DEV-nine-crates-transport-apart §8](DEV-nine-crates-transport-apart.md)).

11. **One workspace, nine crates, one lockfile, one toolchain.** The crates are:
    - `crates/opamp`, the publishable protocol crate;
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
    - The OpAMP endpoint's upgrade is an axum route whose connection `opamp` takes over through
      hyper ([DEV-nine-crates-transport-apart §5](DEV-nine-crates-transport-apart.md)). So axum's
      `ws` feature is off.
    - The OpAMP endpoint of the Server, of the Gateway and of the Supervisor Endpoint is
      `opamp::server`'s. The listener it is served on is `fleet-transport`'s
      ([DEV-nine-crates-transport-apart §5](DEV-nine-crates-transport-apart.md) and
      [DEV-nine-crates-transport-apart §6](DEV-nine-crates-transport-apart.md)).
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
    the Baseline defines goes to `opamp`
    ([DEV-nine-crates-transport-apart §17](DEV-nine-crates-transport-apart.md)). What
    [DEV-nine-crates-transport-apart §24](DEV-nine-crates-transport-apart.md) and
    [DEV-nine-crates-transport-apart §25](DEV-nine-crates-transport-apart.md) and
    [DEV-nine-crates-transport-apart §29](DEV-nine-crates-transport-apart.md) name goes to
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
        too large.
    - `opamp`, behind its features:
      - the server endpoint with its WebSocket upgrade;
      - an Agent's protocol state machine and connection, and the two transports' drivers;
      - the framing;
      - what a refusal and its `Retry-After` mean to a session.
    - `fleet-tls`, `fleet-pki` and `fleet-transport`: what
      [DEV-nine-crates-transport-apart §24](DEV-nine-crates-transport-apart.md),
      [DEV-nine-crates-transport-apart §25](DEV-nine-crates-transport-apart.md) and
      [DEV-nine-crates-transport-apart §29](DEV-nine-crates-transport-apart.md) name. The path-based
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
    - the choice of which TLS and credential material each end hands `opamp`,
      `fleet-transport` and `fleet-tls`;
    - the Server's `attr_map`, a decision about the REST view.

    A later measurement that finds one written twice moves it under
    [DEV-nine-crates-transport-apart §16](DEV-nine-crates-transport-apart.md).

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
    - Its `[dependencies]` must not name `opamp`. The tool speaks no OpAMP.
    - It uses `fleet-tls`, `fleet-pki`, `fleet-transport` with its `response` feature alone, the
      items of `fleet-core` and the items of `fleet-util` that
      [DEV-nine-crates-transport-apart §17](DEV-nine-crates-transport-apart.md) names, rather than
      restating them.
    - It reads the operator's PKCS#12 file and its password file with the readers the Client uses
      for its own.
    - Its `[dev-dependencies]` may name `fleet-agent` and `fleet-server`. Its integration tests may
      run the real Server and the real Client on what the tool wrote.
    - Nothing in `fleet-agent`, `fleet-server`, `fleet-util`, `fleet-core`, `fleet-pki`,
      `fleet-tls`, `fleet-transport` or `opamp` depends on `fleet-tools`.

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
      ([DEV-nine-crates-transport-apart §4](DEV-nine-crates-transport-apart.md)).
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
      ([DEV-nine-crates-transport-apart §29](DEV-nine-crates-transport-apart.md)).
    - A default build of `fleet-tls` carries neither `ml-dsa` nor `libcrux-ml-kem`.

26. **The workspace crates depend in one direction.** A test decides each rule.
    - `fleet-pki` names no workspace crate.
    - `fleet-tls` names no workspace crate but `fleet-pki`. It names that one only behind
      `post-quantum`.
    - `fleet-transport` names no workspace crate but `fleet-tls`.
    - `opamp` names no workspace crate but `fleet-tls` and `fleet-transport`.
    - `fleet-core` names no workspace crate but `fleet-pki`.
    - `fleet-util` names no workspace crate but `fleet-core`
      ([DEV-nine-crates-transport-apart §16](DEV-nine-crates-transport-apart.md)).
    - Every crate names an item of `fleet-tls`, `fleet-pki` or `fleet-transport` by its own path.
      No crate re-exports one, `opamp` included.

27. **`fleet-tls`, `fleet-pki` and `fleet-transport` name nothing of this project.**
    - Their shipped code names no `urn:opamp-fleet:` URI and no product name.
    - They read no configuration format and depend on no crate of this project but each other.
    - `fleet-transport` names no item of `opamp`. What a status, a message or a heartbeat means to
      OpAMP stays in `opamp`.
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
      `opamp::client::ws::Settings`, which carries the heartbeat. `opamp` derives the bound from
      the heartbeat and hands it over.
    - `opamp` keeps what makes the bounds of a heartbeat, as `opamp::client::ws::silence_of`, and
      `opamp::client::ws::WITHOUT_HEARTBEAT`. What a heartbeat interval means is OpAMP's. A method
      of `opamp` cannot stand on a type of `fleet-transport`, so `Silence::of` becomes a function.
    - Behind `server`, it holds:
      - the listener of [DEV-nine-crates-transport-apart §6](DEV-nine-crates-transport-apart.md);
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
    - These items are public only because `opamp`'s endpoint, its drivers or the Gateway's pool
      still call them across the crate:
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
      - a paced WebSocket upgrade, the protocol-neutral part of `opamp`'s `serve_socket`. It
        holds the handshake checks, the takeover and the frame reader. It holds the message
        floor, the write floor, the closing in a drain and the read after a close;
      - a liveness helper that pings a silent WebSocket and ends it. It replaces the loop that
        `opamp`'s WebSocket driver and the Gateway's upstream pool each write.

      Then `opamp` and the Gateway call these two, and the items of the list lose
      `#[doc(hidden)]` or their public visibility.
    - `opamp` keeps:
      - the protobuf messages and the framing of a message behind its header;
      - the endpoint's body rules and path;
      - the session loop around a `Handler`;
      - both drivers, `Connection` and the probe;
      - what a refusal, its `Retry-After` and an `Unavailable` mean to a session;
      - the heartbeat, the poll and the capabilities.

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
  [DEV-nine-crates-transport-apart §29](DEV-nine-crates-transport-apart.md).

## Latitude

None.

## Alternatives considered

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
  ([DEV-nine-crates-transport-apart §29](DEV-nine-crates-transport-apart.md)).
- **The ping and end loop moves with `Silence` in the split.** `opamp`'s WebSocket driver and the
  Gateway's upstream pool each write the loop that pings a silent WebSocket and ends it. Moving it
  now would change both callers. Not chosen for the move: the liveness helper of
  [DEV-nine-crates-transport-apart §29](DEV-nine-crates-transport-apart.md) replaces both loops in
  the ticket of the paced upgrade.
- **`Silence::of` moves with the bounds.** Rejected: it reads a heartbeat interval, and what that
  interval means is OpAMP's
  ([DEV-nine-crates-transport-apart §27](DEV-nine-crates-transport-apart.md)).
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
  [DEV-eight-crates-tls-pki-apart §6](DEV-eight-crates-tls-pki-apart.md),
  [DEV-eight-crates-tls-pki-apart §11](DEV-eight-crates-tls-pki-apart.md),
  [DEV-eight-crates-tls-pki-apart §25](DEV-eight-crates-tls-pki-apart.md) and
  [DEV-eight-crates-tls-pki-apart §26](DEV-eight-crates-tls-pki-apart.md), and an accepted record
  changes only by supersession
  ([NUC-decisions-are-proposed-then-accepted §6](NUC-decisions-are-proposed-then-accepted.md)).
  The `Narrows` field serves a clause of a `NUC-` ADR alone.
- **Wait for the next normalization to fold the crate in.** Rejected: a normalization starts only
  with no ticket under `docs/plan/`, and the proxy tickets must land in the new crate.
- **The name `fleet-net`.** Short, and free of the protocol's sense of *transport*. Not chosen: it
  says no more than `fleet-util` does, and a crate of that name invites what belongs nowhere else.
- **The name `fleet-conn`.** Says *connection*. Not chosen: an abbreviation the workspace uses
  nowhere else, and the listener is not a connection.
- **The name `fleet-wire`.** Rejected: the *wire layer* is `opamp`'s protobuf types and framing
  ([DEV-nine-crates-transport-apart §1](DEV-nine-crates-transport-apart.md)).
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
  [DEV-nine-crates-transport-apart §4](DEV-nine-crates-transport-apart.md) holds today because
  `opamp` builds the configuration itself. Handed one, it would hold only where the application
  keeps it. The human chose the direct dependency on 2026-12-07. The abstraction can still come in a
  later record when a user asks for it.
- **`fleet-tls` depends on `fleet-pki` in every build.** Rejected: a classical build of `opamp`
  would link `rcgen` and `x509-parser` for ML-DSA code it does not carry.
- **`fleet-tls` without a `client` feature.** Simpler. Rejected: `opamp`'s `server` feature would
  then link `reqwest` and `webpki-roots`, which it does not today.
- **Keep `fleet_core::x509` and `opamp::tls` as modules that re-export the new crates.** The paths
  other ADRs name would stay true. Rejected for the reason
  [DEV-nine-crates-transport-apart §16](DEV-nine-crates-transport-apart.md) gives for `fleet-util`:
  an item would have two paths in use, and an ADR's *Applies to* would name a shim.
- **The host URI stays with the certificate reading in `fleet-pki`.** Rejected: it is this product's
  name in a crate meant for anyone
  ([DEV-nine-crates-transport-apart §27](DEV-nine-crates-transport-apart.md)).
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
  [DEV-nine-crates-transport-apart §29](DEV-nine-crates-transport-apart.md) as an incidental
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
  ([DEV-nine-crates-transport-apart §21](DEV-nine-crates-transport-apart.md)), so those tests cannot
  move to another crate.
- **A name that says what the crate holds, such as `fleet-files`.** Not chosen: the human chose
  `fleet-util`. A crate of that name invites code that belongs nowhere else;
  [DEV-nine-crates-transport-apart §16](DEV-nine-crates-transport-apart.md) and its test admit only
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
  missing from the others. [DEV-nine-crates-transport-apart §9](DEV-nine-crates-transport-apart.md)
  meets the policy argument: it keeps every decision about the material with the application.
- **Let `opamp` or `fleet-tls` read the files and the TOML sections itself.** Rejected: a
  publishable crate would impose this project's file layout and configuration format on every
  user, and a test would need files where it passes bytes.
- **The choice of TLS material and credential in `opamp` or `fleet-tls`.** That choice is this
  project's policy, not the protocol, so each end makes it and hands the result over
  ([DEV-nine-crates-transport-apart §9](DEV-nine-crates-transport-apart.md)).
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
  ([DEV-nine-crates-transport-apart §2](DEV-nine-crates-transport-apart.md)).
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

- Positive: `opamp`, `fleet-transport`, `fleet-tls` and `fleet-pki` are each usable on their own.
  A Rust user gets the hardened listener, its pace floors and a bounded WebSocket connect without
  OpAMP, and a TLS 1.3 provider with ML-DSA-65 and the hybrid group without either.
- Positive: the Supervisor's restarts and the package downloads take their backoff from a crate
  about connections. Nothing outside the protocol names `opamp` for it.
- Positive: the `CONNECT` tunnel lands once, in a crate about opening connections, beside the
  bounded opening it extends.
- Positive: `opamp`'s `server` feature names no listener dependency: no `axum-server`, `socket2`,
  `rustls`, `ring` or `fleet-tls`.
- Positive: the ML-DSA-65 key code stands once, in `fleet-pki`, and the Client links no issuing
  code (Q-3), as the eight-crate record decided.
- Positive: one lockfile and one toolchain still hold, and both ends share `opamp`,
  `fleet-transport` and `fleet-tls`, so they cannot drift on the wire types, the Baseline's fixed
  strings, the gzip rule, the TLS floor, the bounds of a connection, or the communication around
  them.
- Positive: the Server is one binary embedding its UI. The operations that write to a host are
  tested on all three platforms. `crates/fleet-agent` is what runs on a managed host, and its
  manifest says so.
- Positive: a test decides which internal crate an item belongs in, and which crate may name
  which; review does not argue it.
- Negative / trade-offs: the build gets no measured gain. A change to `fleet-transport` recompiles
  `opamp` and every end.
- Negative / trade-offs: items private to `opamp` today become public items of a published crate
  until the paced upgrade and the liveness helper land. They carry `#[doc(hidden)]` and are no
  stable API, but a registry user can still call them. The crate is not published before then
  unless the maintainer decides otherwise.
- Negative / trade-offs: the move changes two signatures. `open` takes neutral inputs, and
  `Silence::of` becomes the function `opamp::client::ws::silence_of`, so the Gateway's pool changes
  its call.
- Negative / trade-offs: four crates to version and, once the maintainer decides, to put on the
  registry, in the order of
  [DEV-nine-crates-transport-apart §2](DEV-nine-crates-transport-apart.md). `opamp`'s `Connection`
  names `fleet-tls`'s `ClientTls`, and `opamp::client::Connection::connect_websocket` returns
  `fleet-transport`'s socket. So a breaking release of either is a breaking change of `opamp` and
  waits for the next Baseline.
- Negative / trade-offs: until the paced upgrade lands, the WebSocket tests of the pace floors,
  the session cap and the drain stay in `opamp`, because the upgrade stays there.
  `fleet-transport`'s own suite holds the frame reader and the listener's bounds, and not the
  message floor end to end.
- Negative / trade-offs: *transport* names two things in this workspace: OpAMP's two transports
  and this crate below them. A reader tells them apart by the crate.
- Negative / trade-offs: with `post-quantum`, `opamp` links `fleet-pki` and its `rcgen`,
  `x509-parser` and `x509-cert`, as the eight-crate record measured.
- Negative / trade-offs: `tokio-tungstenite`'s socket and its `Connector` are part of the API of
  `fleet-transport` and, through `connect_websocket`, of `opamp`. A breaking bump of it waits for
  the next Baseline. `axum-server` is not: the listener's `Handle` holds `axum_server::Handle` in
  a private field.
- Negative / trade-offs: the listener attaches the per-connection extensions with
  `Router::layer`, which rebuilds the route table once per accepted connection. It is unmeasured.
- Negative / trade-offs: `tokio` and axum are a deep commitment; reversing them touches every I/O
  boundary. A UI change needs a Server rebuild.
- Negative / trade-offs: `pub` inside the Client does not mean "interface", and the compiler does
  not warn about a `pub` item nothing uses. Operators coming from OpenTelemetry meet a second
  format for the fleet tooling itself. A crate named `fleet-util` reads as a place for anything;
  [DEV-nine-crates-transport-apart §16](DEV-nine-crates-transport-apart.md) and its test hold it.
- Negative / trade-offs: accepting this record flips the old one, and every `Verifies:` marker and
  citation of it outside `docs/adr/` and `CHANGELOG.md` moves to this one in the same change: 272
  lines in 102 files on 2026-12-07. The clauses keep their numbers, so the map moves the
  identifier alone.
- Negative / trade-offs: accepted ADRs name the old paths in their *Applies to*, their clauses and
  their *Enforcement*, and two of them link a file that moves away.
  [DEV-nine-crates-transport-apart §28](DEV-nine-crates-transport-apart.md) governs until a
  normalization restates them. The plan of this split lists them.
- Negative / trade-offs: the integration branches under `feat/` move their imports and paths by the
  map of [DEV-nine-crates-transport-apart §28](DEV-nine-crates-transport-apart.md) when they are
  next rebased.
- Follow-ups: the ML-DSA-65 verification, which `fleet-tls` and `fleet-pki` each still carry in a
  form of their own; the first `cargo publish` of each crate; an abstraction of the TLS in `opamp`
  if a registry user asks for one; the CSR flow in `opamp` or `fleet-pki` if a second user wants
  it; finer features if a user asks for one transport alone.

## Enforcement

The tests below carry `Verifies: DEV-nine-crates-transport-apart`.

- `crates/opamp/src/lib.rs` `the_crate_version_is_the_baselines` fails when the crate's
  `MAJOR.MINOR` and `opamp::BASELINE` disagree
  ([DEV-nine-crates-transport-apart §2](DEV-nine-crates-transport-apart.md)).
- `cargo publish --dry-run` of `fleet-pki`, `fleet-tls`, `fleet-transport` and `opamp` together
  builds them from the packaged sources outside any checkout
  ([DEV-nine-crates-transport-apart §1](DEV-nine-crates-transport-apart.md),
  [DEV-nine-crates-transport-apart §2](DEV-nine-crates-transport-apart.md)).
- [`scripts/check-rust.sh`](../../scripts/check-rust.sh) lints `opamp`, `fleet-transport`,
  `fleet-tls` and `fleet-pki` with each feature set
  [DEV-nine-crates-transport-apart §3](DEV-nine-crates-transport-apart.md) names. The `rust` job of
  [`.github/workflows/checks.yml`](../../.github/workflows/checks.yml) runs it.
- [`scripts/check-rust.sh`](../../scripts/check-rust.sh) holds the links of
  [DEV-nine-crates-transport-apart §24](DEV-nine-crates-transport-apart.md) and
  [DEV-nine-crates-transport-apart §25](DEV-nine-crates-transport-apart.md):
  - It fails when the normal dependency graph of `fleet-agent` alone turns on `issue` of
    `fleet-pki`.
  - It fails when `opamp` with `client,server` and without `post-quantum` links `fleet-pki`.
  - It still fails when the default build links `ml-dsa` or `libcrux-ml-kem`.
- [`scripts/check-rust.sh`](../../scripts/check-rust.sh) fails when `fleet-transport` built without
  a feature has a dependency
  ([DEV-nine-crates-transport-apart §29](DEV-nine-crates-transport-apart.md)). Its self-test
  [`scripts/test-check-rust.sh`](../../scripts/test-check-rust.sh) carries a case that shows it
  fails.
- `crates/fleet-tls/src/lib.rs` holds
  [DEV-nine-crates-transport-apart §4](DEV-nine-crates-transport-apart.md):
  - `reads_a_certificate_and_a_key`, `a_file_holding_no_certificate_is_an_error` and
    `a_file_holding_no_key_is_an_error`, the PEM readers;
  - `reads_every_certificate_of_a_bundle_in_order` and
    `the_first_certificate_of_a_file_is_its_first_certificate_block`, the order of a bundle;
  - `the_key_of_an_identity_is_held_in_a_zeroizing_buffer`, which binds the field to
    `Zeroizing<Vec<u8>>` at compile time;
  - `the_provider_offers_tls_1_3_suites_alone`, the process-wide provider.
- `crates/fleet-transport/tests/server_listen.rs` `a_client_offering_only_tls_1_2_is_refused` and
  `crates/fleet-tls/src/client.rs` `no_tls_material_still_offers_tls_1_3_alone` hold the TLS 1.3
  floor ([DEV-nine-crates-transport-apart §4](DEV-nine-crates-transport-apart.md),
  [DEV-nine-crates-transport-apart §10](DEV-nine-crates-transport-apart.md)).
- `crates/opamp/tests/server_endpoint.rs` drives the endpoint over both transports
  ([DEV-nine-crates-transport-apart §5](DEV-nine-crates-transport-apart.md)):
  - `a_plain_http_exchange_is_answered_by_the_handler`;
  - `plain_http_refusals_and_empty_replies_keep_their_shape`;
  - `the_body_rules_are_the_specifications`;
  - `a_refused_connection_gets_the_handlers_status_and_headers`;
  - `a_websocket_carries_replies_and_pushes`;
  - `an_oversized_websocket_message_is_closed_with_1009`;
  - `a_websocket_only_endpoint_on_any_path_serves_no_plain_http`.
- These tests hold the reading of the frames
  ([DEV-nine-crates-transport-apart §5](DEV-nine-crates-transport-apart.md)):
  - `crates/opamp/tests/server_listen.rs`
    `a_message_kept_open_by_pings_between_its_fragments_closes_with_1008`;
  - `crates/opamp/tests/server_listen.rs` `a_websocket_that_only_pings_stays_open`;
  - `crates/fleet-transport/src/server/pace.rs`
    `data_frames_carry_a_message_and_control_frames_do_not` and
    `pings_alone_put_no_message_in_flight`.

  The first two drive a WebSocket through `opamp`'s endpoint, so they stay in `opamp`'s tests.
- These tests prove the bounds and the client-certificate rule of the listener
  ([DEV-nine-crates-transport-apart §6](DEV-nine-crates-transport-apart.md),
  [DEV-nine-crates-transport-apart §10](DEV-nine-crates-transport-apart.md)):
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
  - `crates/opamp/tests/server_listen.rs` `a_drain_cuts_a_stuck_websocket_session_at_its_deadline`,
    the bounded drain, which stays in `opamp`'s tests because it drains a WebSocket session.
- `crates/opamp/src/client/protocol.rs`, `ws.rs` and `http.rs` keep the client-side MUSTs under
  test ([DEV-nine-crates-transport-apart §7](DEV-nine-crates-transport-apart.md)).
- `crates/fleet-transport/src/client/backoff.rs` and `crates/fleet-transport/src/client/ws.rs` hold
  the backoff, the bounded opening and `Silence`, and `crates/fleet-transport/src/response.rs`
  holds the reading of a `Retry-After`
  ([DEV-nine-crates-transport-apart §29](DEV-nine-crates-transport-apart.md)). Their tests move
  with them under their names.
- These tests hold the client connection and its cleartext rule
  ([DEV-nine-crates-transport-apart §8](DEV-nine-crates-transport-apart.md)):
  - `crates/opamp/src/client/connection.rs`
    `the_scheme_picks_the_transport_and_anything_else_is_refused`,
    `plaintext_is_refused_off_the_loopback_literals`, `the_credential_header_is_sensitive` and
    `a_probe_of_an_endpoint_that_never_answers_fails_within_the_bound`;
  - `crates/fleet-transport/src/loopback.rs` `only_the_loopback_literals_are_loopback` and
    `plaintext_urls_are_accepted_on_the_loopback_literals_alone`;
  - `crates/opamp/tests/client_connection.rs`
    `the_probe_connects_with_the_described_material_on_both_transports`,
    `a_redirect_is_not_followed`, `an_https_client_follows_no_redirect` and
    `a_run_carries_the_session_over_the_transport_the_scheme_names`.
- `crates/fleet-agent/tests/enrolment_e2e.rs`
  `an_enrolment_and_a_renewal_each_issue_one_certificate_over_websocket` and
  `an_enrolment_and_a_renewal_each_issue_one_certificate_over_http` issue one certificate per
  enrolment and per renewal
  ([DEV-nine-crates-transport-apart §9](DEV-nine-crates-transport-apart.md)).
- The structural test `crates/fleet-core/tests/dependency_direction.rs` lists every module of every
  library crate, `fleet-transport`, `fleet-tls` and `fleet-pki` included. The application suites run
  on the code in `opamp`, `fleet-transport` and `fleet-tls`
  ([DEV-nine-crates-transport-apart §9](DEV-nine-crates-transport-apart.md),
  [DEV-nine-crates-transport-apart §10](DEV-nine-crates-transport-apart.md)).
- `crates/fleet-core/tests/dependency_direction.rs` holds
  [DEV-nine-crates-transport-apart §26](DEV-nine-crates-transport-apart.md) and
  [DEV-nine-crates-transport-apart §27](DEV-nine-crates-transport-apart.md):
  - `each_crate_names_only_the_workspace_crates_below_it` reads the dependency tables of every
    manifest. It fails naming the crate and the dependency
    [DEV-nine-crates-transport-apart §26](DEV-nine-crates-transport-apart.md) does not allow.
  - The same test fails when a crate re-exports an item of `fleet-tls`, `fleet-pki` or
    `fleet-transport`.
  - `the_neutral_crates_name_nothing_of_this_project` reads the shipped code of `fleet-tls`,
    `fleet-pki` and `fleet-transport`. It fails on a `urn:opamp-fleet:` URI, the product's name,
    or a path into another workspace crate but each other, a path into `opamp` included.
- The workspace manifest lists the nine members
  ([DEV-nine-crates-transport-apart §11](DEV-nine-crates-transport-apart.md)). Cargo refuses a
  dependency cycle, so `fleet-agent` cannot come to depend on `fleet-tools`
  ([DEV-nine-crates-transport-apart §22](DEV-nine-crates-transport-apart.md)).
- [`scripts/check-build-hardening.sh`](../../scripts/check-build-hardening.sh) fails when
  `rust-toolchain.toml` pins no exact compiler version
  ([DEV-nine-crates-transport-apart §11](DEV-nine-crates-transport-apart.md)). It holds every crate
  root to `#![forbid(unsafe_code)]`, `fleet-transport`'s included. Its self-test
  [`scripts/test-check-build-hardening.sh`](../../scripts/test-check-build-hardening.sh) carries the
  marker.
- [`.github/workflows/checks.yml`](../../.github/workflows/checks.yml) runs `rust` on Linux and
  `client-windows` and `client-macos` on Windows and macOS
  ([DEV-nine-crates-transport-apart §15](DEV-nine-crates-transport-apart.md)).
  [`.github/workflows/ci.yml`](../../.github/workflows/ci.yml) runs `release-build`
  ([DEV-nine-crates-transport-apart §15](DEV-nine-crates-transport-apart.md),
  [DEV-nine-crates-transport-apart §21](DEV-nine-crates-transport-apart.md)).
- `crates/fleet-util/tests/who_shares.rs` `each_shared_module_sits_in_the_crate_its_users_choose`
  reads the sources of `fleet-server`, `fleet-agent` and `fleet-tools`. It fails, naming the module,
  in each of these cases
  ([DEV-nine-crates-transport-apart §16](DEV-nine-crates-transport-apart.md)):
  - a module of `fleet-util` that the Client or the tool does not name;
  - a module of `fleet-util` that the Server names;
  - a module of `fleet-core` that no Server code names;
  - a `pub use` of a `fleet_util::` item;
  - a manifest of `fleet-server` that names `fleet-util`.
- `crates/fleet-core/tests/pkcs11_written_once.rs`
  `every_user_of_a_token_calls_the_primitives_of_the_core_and_restates_none` fails when a token user
  restates a primitive of `fleet-core`'s `pkcs11`
  ([DEV-nine-crates-transport-apart §16](DEV-nine-crates-transport-apart.md),
  [DEV-nine-crates-transport-apart §18](DEV-nine-crates-transport-apart.md)).
- These tests hold [DEV-nine-crates-transport-apart §17](DEV-nine-crates-transport-apart.md):
  - `crates/opamp/src/attributes.rs` `an_empty_string_is_not_a_value`;
  - `crates/opamp/src/endpoint.rs` `a_gzip_bomb_buys_no_more_memory_than_a_plain_body_would`,
    `what_is_not_gzip_under_a_gzip_header_is_refused` and
    `an_encoding_this_endpoint_does_not_implement_names_itself`.
- The test
  [`crates/fleet-agent/tests/supervisor_process.rs`](../../crates/fleet-agent/tests/supervisor_process.rs)
  spawns `stub_agent` through `CARGO_BIN_EXE_stub_agent`
  ([DEV-nine-crates-transport-apart §21](DEV-nine-crates-transport-apart.md)). The test
  [`crates/fleet-agent/tests/self_update_e2e.rs`](../../crates/fleet-agent/tests/self_update_e2e.rs)
  imports `fleet_agent::packages::update::EXIT_RESTART_FOR_UPDATE`
  ([DEV-nine-crates-transport-apart §19](DEV-nine-crates-transport-apart.md),
  [DEV-nine-crates-transport-apart §21](DEV-nine-crates-transport-apart.md)).
- `crates/fleet-tools/tests/depends_on_neither_end.rs` holds
  [DEV-nine-crates-transport-apart §22](DEV-nine-crates-transport-apart.md):
  - `the_operator_tool_depends_on_neither_end` reads `crates/fleet-tools/Cargo.toml`. It fails
    when `[dependencies]` or a target-specific dependency table names `fleet-agent`,
    `fleet-server` or `opamp`.
  - `the_operator_tool_links_neither_end` fails when a normal dependency chain on the host's
    platform brings either end into the tool.
- `crates/fleet-server/src/config.rs` `rejects_unknown_keys` and `crates/fleet-agent/src/config/mod.rs`
  `rejects_an_unknown_scheme_and_unknown_keys` hold
  [DEV-nine-crates-transport-apart §23](DEV-nine-crates-transport-apart.md).

**Not mechanically decidable:** review makes six judgements:

- whether two of the Server, the Client and the operator tool implement a piece of code identically
  ([DEV-nine-crates-transport-apart §16](DEV-nine-crates-transport-apart.md),
  [DEV-nine-crates-transport-apart §18](DEV-nine-crates-transport-apart.md));
- whether a widened item is needed
  ([DEV-nine-crates-transport-apart §20](DEV-nine-crates-transport-apart.md));
- whether an item is generic enough for `fleet-tls` or `fleet-pki`, or means something to this
  project and stays in `fleet-core`
  ([DEV-nine-crates-transport-apart §24](DEV-nine-crates-transport-apart.md),
  [DEV-nine-crates-transport-apart §25](DEV-nine-crates-transport-apart.md),
  [DEV-nine-crates-transport-apart §27](DEV-nine-crates-transport-apart.md));
- whether an item of the transport layer means something to OpAMP and stays in `opamp`, or is
  generic and belongs in `fleet-transport`
  ([DEV-nine-crates-transport-apart §27](DEV-nine-crates-transport-apart.md),
  [DEV-nine-crates-transport-apart §29](DEV-nine-crates-transport-apart.md));
- whether an item public only because `opamp` or the Gateway calls it carries `#[doc(hidden)]`,
  and whether an item of the stable API does not
  ([DEV-nine-crates-transport-apart §29](DEV-nine-crates-transport-apart.md));
- whether a session on a moved path read the ADRs of the old path
  ([DEV-nine-crates-transport-apart §28](DEV-nine-crates-transport-apart.md)).

The test of `who_shares.rs` decides which internal crate holds a shared item. The test of
`dependency_direction.rs` decides which crate may name which.

No check compares the `[features]` tables of `opamp`, `fleet-transport`, `fleet-tls` and
`fleet-pki` with [DEV-nine-crates-transport-apart §3](DEV-nine-crates-transport-apart.md),
[DEV-nine-crates-transport-apart §24](DEV-nine-crates-transport-apart.md),
[DEV-nine-crates-transport-apart §25](DEV-nine-crates-transport-apart.md) and
[DEV-nine-crates-transport-apart §29](DEV-nine-crates-transport-apart.md). Review compares them.
`scripts/check-rust.sh` lints each feature alone, so a missing dependency fails the lint.
[`scripts/check-deny.sh`](../../scripts/check-deny.sh) holds every dependency to `deny.toml`'s
advisories, licences and sources.
