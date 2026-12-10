# DEV-eight-crates-tls-pki-apart: Eight crates in one Cargo workspace on tokio and axum, the TLS of every end in a product-neutral `fleet-tls` and the certificate code in a product-neutral `fleet-pki`, the OpAMP communication layer in the publishable `opamp` crate reading WebSocket frames itself, two internal shared crates chosen by who shares the code, an operator tool that depends on neither end, and a strict parse of the configuration

- **Status:** ⚪ superseded by DEV-nine-crates-transport-apart
- **Date:** 2026-12-07
- **Deciders:** Markus Brigl
- **Applies to:** Cargo.toml, `crates/opamp/` (its manifest and `[features]`, `build.rs`, `src/`, `LICENSE`, `NOTICE` and `README.md`), `crates/fleet-tls/`, `crates/fleet-pki/`, crates/fleet-core/, crates/fleet-util/, every OpAMP connection and listener of `crates/fleet-server/` and `crates/fleet-agent/` (the Server's two planes, the Client's upstream connection and its verification probe, the Gateway's downstream endpoint and upstream pool, the Supervisor Endpoint), every HTTPS client of the Client, the Gateway and the operator tool, `AgentState` in `crates/fleet-agent/src/supervisor/agent.rs`, the Client's `Session` in `crates/fleet-agent/src/connection/transport.rs`, crates/fleet-agent/src/lib.rs and main.rs, crates/fleet-tools/, the bundled UI under crates/fleet-server/static/, the strict parse of server.toml and supervisor.toml, the per-feature lint and the link checks in `scripts/check-rust.sh` and `README.md`, the crate lists of `scripts/check-client-platform.sh`, `scripts/check-build-hardening.sh`, `scripts/sensor-changelog.sh` and `.github/workflows/release.yml`, the dependencies of `fuzz/Cargo.toml`, the crate rules of `crates/fleet-core/tests/dependency_direction.rs`, and every new crate, module placement or dependency, the `[dependencies]` of `crates/fleet-tools/Cargo.toml`, and every `pub use` of a `fleet_util::`, `fleet_tls::` or `fleet_pki::` item
- **Supersedes:** [DEV-six-crates-tokio-axum-socket2](DEV-six-crates-tokio-axum-socket2.md)
- **Role:** toolchain

## Context

[DEV-six-crates-tokio-axum-socket2](DEV-six-crates-tokio-axum-socket2.md) fixes six crates. Its
reasons still hold, and this record restates every clause of it that stays true. Two parts of the
workspace have outgrown the crate they sit in.

**TLS is not OpAMP.** `opamp::tls` holds the rustls provider, the order of its suites
([SEC-suites-prefer-256-bit-keys](SEC-suites-prefer-256-bit-keys.md)), the hybrid group
X25519MLKEM768 ([SEC-key-exchange-hybrid-ml-kem](SEC-key-exchange-hybrid-ml-kem.md)), the PEM
readers, the identity and ML-DSA-65 in the provider
([SEC-agent-plane-ml-dsa-chains](SEC-agent-plane-ml-dsa-chains.md)). `opamp::client::connection`
holds `ClientTls` and the one HTTPS client builder every download, fetch and telemetry export of
the Client uses. None of that is defined by the OpAMP specification. The operator tool depends on
`opamp` only for it, so it links the OpAMP protocol stack to build an HTTPS client. The `CONNECT`
tunnel of [CLT-proxy-tunnels-by-connect](CLT-proxy-tunnels-by-connect.md) is next, and it is not
OpAMP either.

**The certificate code is not this product's.** `fleet_core::x509` reads and verifies
certificates, holds keys of either kind, reads and builds ML-DSA-65 requests and issues
certificates. Apart from the URI that names a host, nothing in it is specific to OpAMP Fleet. Its
issuing code ships in the Client, although only the Server and the operator tool issue.

**The ML-DSA-65 key code stands twice.** On 2026-12-06 `fleet-core` took its own copy of
`opamp`'s system-random adapter and of the loading of a PKCS#8 key in the `seed` form. Neither crate
could call the other. The backlog entry that records it is the human's to triage. The human's
decision on 2026-12-07 to split the crates is that triage.

**What the human decided on 2026-12-07.** Two new crates, named `fleet-tls` and `fleet-pki`.
`fleet-tls` is product-neutral as `opamp` is, holds the TLS and builds every HTTPS client.
`fleet-pki` takes `fleet_core::x509`, with issuing behind a feature the Client does not turn on.
`fleet-tls` uses `fleet-pki`'s ML-DSA key type. `opamp` keeps the protocol and the binding the
OpAMP specification defines. The goals are logical separation and publishability. The human asked
about separate repositories and was advised against them.

**What the human confirmed on 2026-12-07,** after the first draft of this record:

- `opamp` depends on `fleet-tls` directly, not on an abstraction of the TLS;
- `fleet-tls` has a feature `client`, so `opamp`'s `server` feature links no HTTPS client;
- the operator tool does not depend on `opamp`;
- the host URI, the reading of a host from a certificate and the proofs stay in `fleet-core`, and
  the generic reading of a request moves to `fleet-pki`;
- a test that needs both a neutral crate and `fleet-core` moves to `fleet-core`'s tests, with its
  name and its assertions unchanged.

**What the split does not buy.** A change to `fleet-tls` recompiles `opamp` and both ends, as a
change to `opamp::tls` does today. Two more crates can compile in parallel with `fleet-core`. No
build time was measured, and this record claims no gain in it.

**Measured on 2026-12-07** with `cargo tree --offline -e normal --prefix none`, distinct crate
names: `opamp` with `client,server` links 141 crates, and 156 with `post-quantum`. Adding the trees
of `rcgen`, `x509-parser`, `x509-cert`, `sha2`, `hex` and `time`, which `fleet-pki` takes from
`fleet-core`, gives 180. The operator tool links 226 crates. Of them, nine come through `opamp`
alone: `opamp`, `prost`, `prost-derive`, `tokio-tungstenite`, `tungstenite`, `uuid`, `anyhow`,
`either` and `itertools`.

## Decision

We will build one Cargo workspace of eight crates on `tokio` and `axum`, with TLS in `fleet-tls`
and certificates in `fleet-pki`, both product-neutral.

The workspace holds:

- `opamp`, the whole OpAMP communication layer: the wire layer always, and behind `client` and
  `server` each side's connection end to end, its listener included. It builds its TLS with
  `fleet-tls` from values the application hands it, never from a file or a configuration format
  of its own.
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

2. **Three publishable crates.** `opamp`, `fleet-tls` and `fleet-pki` set `publish = true`.
   - `opamp` carries its metadata and opamp-spec's licence beside the schema.
   - The `MAJOR.MINOR` of `opamp` is the Baseline's, and its patch number is its own. A breaking
     change waits for the next Baseline.
   - `fleet-tls` and `fleet-pki` carry their own versions, below 1.0.
   - Every other crate sets `publish = false`.
   - The maintainer decides the first `cargo publish` of each.
   - `fleet-pki` goes to the registry before `fleet-tls`, and `fleet-tls` before `opamp`.

3. **The features of `opamp`, none on by default, each linted alone.**
   - `client` adds `tokio`, `tracing`, `ring`, `tokio-tungstenite`, `futures-util`, `reqwest`,
     `rustls`, and `fleet-tls` with its `client` feature.
   - `server` adds `tokio`, `tracing`, `ring`, `axum`, `axum-server`, `hyper`, `hyper-util`,
     `socket2`, `tokio-tungstenite`, `futures-util`, `rustls` and `fleet-tls`.
   - `post-quantum` turns on `post-quantum` of `fleet-tls`. `opamp` itself names neither `ml-dsa`
     nor `libcrux-ml-kem`.
   - `server` names `hyper` for its upgrade, which axum carries anyway.
   - `tokio-tungstenite` is the client's own WebSocket library, so both sides frame alike.
   - The lint runs `opamp` with no feature, with `client`, with `server`, and with each of them
     and `post-quantum`.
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
   - `opamp` frames the connection with `tokio-tungstenite` over a reader that follows the frame
     headers as they arrive. So it knows whether a data message has begun and how much of it has
     come, apart from the control frames between its fragments. This serves the pace floor
     ([SEC-tls13-bounded-input-capped-waits §18](SEC-tls13-bounded-input-capped-waits.md)).

6. **The server listener.** `opamp::server::listen` builds the rustls `ServerConfig` with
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

7. **The client state machine and its session.** `opamp::client::protocol` decides which fields a
   report carries and what a reply means. It depends on nothing but `opamp` and the standard
   library.
   - The application implements `Session` for one connection carrying any number of Agents:
     `connected`, `routine`, `owed`, `on_reply`, `after_reply`, `changed`, `exchange_failed`,
     `stop` and `goodbyes`.
   - `AfterReply`, `Ended`, `ReportSink`, `StopSignal` and `Backoff` are public.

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
     before it connects (Q-1).
   - A host name is never loopback, not even `localhost`, because a name can be made to resolve
     anywhere.
   - The same description drives three things:
     - the connection;
     - the one-shot probe that proves offered settings
       ([SEC-connection-settings-never-plaintext](SEC-connection-settings-never-plaintext.md));
     - a single WebSocket for a caller that drives its own socket, such as the Gateway's upstream
       pool.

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
    the Client run on the code in `opamp` and `fleet-tls`. Because one listener and one connect
    serve every surface:
    - The Gateway's downstream listener and the Supervisor Endpoint have the header-read and
      handshake bounds the Server has.
    - A plaintext Gateway drains for a bounded time on shutdown, as a TLS one does.
    - The Operator plane and the plain listeners carry the peer address and the peer certificate
      into their requests too. Nothing there reads them.
    - The probe of offered settings applies the message limit and marks the credential sensitive,
      as the long-running connection does.
    - Neither end offers or accepts TLS 1.2
      ([DEV-eight-crates-tls-pki-apart §4](DEV-eight-crates-tls-pki-apart.md)).
    - Plaintext off the loopback is refused rather than warned about
      ([DEV-eight-crates-tls-pki-apart §6](DEV-eight-crates-tls-pki-apart.md) and
      [DEV-eight-crates-tls-pki-apart §8](DEV-eight-crates-tls-pki-apart.md)).

11. **One workspace, eight crates, one lockfile, one toolchain.** The crates are:
    - `crates/opamp`, the publishable communication layer;
    - `crates/fleet-tls` and `crates/fleet-pki`, the publishable TLS and certificate crates;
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
      hyper ([DEV-eight-crates-tls-pki-apart §5](DEV-eight-crates-tls-pki-apart.md)). So axum's `ws`
      feature is off.
    - The OpAMP endpoint of the Server, of the Gateway and of the Supervisor Endpoint is
      `opamp::server`'s. So is the listener it is served on
      ([DEV-eight-crates-tls-pki-apart §5](DEV-eight-crates-tls-pki-apart.md) and
      [DEV-eight-crates-tls-pki-apart §6](DEV-eight-crates-tls-pki-apart.md)).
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
    ([DEV-eight-crates-tls-pki-apart §17](DEV-eight-crates-tls-pki-apart.md)). What
    [DEV-eight-crates-tls-pki-apart §24](DEV-eight-crates-tls-pki-apart.md) and
    [DEV-eight-crates-tls-pki-apart §25](DEV-eight-crates-tls-pki-apart.md) name goes to `fleet-pki`
    or `fleet-tls`, whoever uses it.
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
    - `opamp`, behind its features: the server endpoint and its listener, an Agent's
      protocol state machine and connection, the framing, and the `Retry-After` reading.
    - `fleet-tls` and `fleet-pki`: what
      [DEV-eight-crates-tls-pki-apart §24](DEV-eight-crates-tls-pki-apart.md) and
      [DEV-eight-crates-tls-pki-apart §25](DEV-eight-crates-tls-pki-apart.md) name. The path-based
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
    - the choice of which TLS and credential material each end hands `opamp` and `fleet-tls`;
    - the Server's `attr_map`, a decision about the REST view.

    A later measurement that finds one written twice moves it under
    [DEV-eight-crates-tls-pki-apart §16](DEV-eight-crates-tls-pki-apart.md).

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
    - It uses `fleet-tls`, `fleet-pki`, the items of `fleet-core` and the items of `fleet-util` that
      [DEV-eight-crates-tls-pki-apart §17](DEV-eight-crates-tls-pki-apart.md) names, rather than
      restating them.
    - It reads the operator's PKCS#12 file and its password file with the readers the Client uses
      for its own.
    - Its `[dev-dependencies]` may name `fleet-agent` and `fleet-server`. Its integration tests may
      run the real Server and the real Client on what the tool wrote.
    - Nothing in `fleet-agent`, `fleet-server`, `fleet-util`, `fleet-core`, `fleet-pki`,
      `fleet-tls` or `opamp` depends on `fleet-tools`.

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
      store and `Identity` ([DEV-eight-crates-tls-pki-apart §4](DEV-eight-crates-tls-pki-apart.md)).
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
    - The `CONNECT` tunnel of
      [CLT-proxy-tunnels-by-connect](CLT-proxy-tunnels-by-connect.md) is built in `fleet-tls`.
    - A default build of `fleet-tls` carries neither `ml-dsa` nor `libcrux-ml-kem`.

26. **The workspace crates depend in one direction.** A test decides each rule.
    - `fleet-pki` names no workspace crate.
    - `fleet-tls` names no workspace crate but `fleet-pki`. It names that one only behind
      `post-quantum`.
    - `opamp` names no workspace crate but `fleet-tls`.
    - `fleet-core` names no workspace crate but `fleet-pki`.
    - `fleet-util` names no workspace crate but `fleet-core`
      ([DEV-eight-crates-tls-pki-apart §16](DEV-eight-crates-tls-pki-apart.md)).
    - Every crate names an item of `fleet-tls` or `fleet-pki` by its own path. No crate re-exports
      one, `opamp` included.

27. **`fleet-tls` and `fleet-pki` name nothing of this project.**
    - Their shipped code names no `urn:opamp-fleet:` URI and no product name.
    - They read no configuration format and depend on no crate of this project but each other.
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

    A session that touches a new path must read the ADRs that bind the old path. The binding
    sensor matches paths alone and finds only this record there.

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
  [CLT-proxy-tunnels-by-connect](CLT-proxy-tunnels-by-connect.md) decides.

## Latitude

None.

## Alternatives considered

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
  a classical OpAMP user would link `rcgen`, `x509-parser` and `time` for nothing. The measured
  trees in the Context put that at 141 against about 168 crates for `client,server`.
- **`opamp` takes the TLS by an abstraction and does not depend on `fleet-tls`.** A `Connection`
  would carry a prebuilt `rustls::ClientConfig` and `reqwest::Client`, and the listener a prebuilt
  `ServerConfig`, or a trait would hand them over. It keeps `opamp` free of a second crate of this
  workspace, which a registry user may prefer. Not chosen: the TLS 1.3 floor of
  [DEV-eight-crates-tls-pki-apart §4](DEV-eight-crates-tls-pki-apart.md) holds today because `opamp`
  builds the configuration itself. Handed one, it would hold only where the application keeps it.
  The human chose the direct dependency on 2026-12-07. The abstraction can still come in a later
  record when a user asks for it.
- **`fleet-tls` depends on `fleet-pki` in every build.** Rejected: a classical build of `opamp`
  would link `rcgen` and `x509-parser` for ML-DSA code it does not carry.
- **`fleet-tls` without a `client` feature.** Simpler. Rejected: `opamp`'s `server` feature would
  then link `reqwest` and `webpki-roots`, which it does not today.
- **Keep `fleet_core::x509` and `opamp::tls` as modules that re-export the new crates.** The paths
  other ADRs name would stay true. Rejected for the reason
  [DEV-eight-crates-tls-pki-apart §16](DEV-eight-crates-tls-pki-apart.md) gives for `fleet-util`: an
  item would have two paths in use, and an ADR's *Applies to* would name a shim.
- **The host URI stays with the certificate reading in `fleet-pki`.** Rejected: it is this product's
  name in a crate meant for anyone
  ([DEV-eight-crates-tls-pki-apart §27](DEV-eight-crates-tls-pki-apart.md)).
- **Leaving the key of `Identity` in a plain `Vec<u8>`.** It keeps the TLS crate free of
  `zeroize`. The Client's private key then stays readable in freed memory after every reconnect
  that drops an `Identity`. The workspace once held the key so;
  [DEV-six-crates-tokio-axum-socket2 §3](DEV-six-crates-tokio-axum-socket2.md) and
  [DEV-six-crates-tokio-axum-socket2 §4](DEV-six-crates-tokio-axum-socket2.md) replaced it.
- **A `Drop` on `Identity` that wipes the key, with the field type unchanged.** It hides the
  wiping from the type, and a caller that moves the key out takes an unwiped buffer. The field
  type says it.
- **Setting `TCP_NOTSENT_LOWAT` through `libc`.** It needs unsafe code, which `opamp` forbids.
  `socket2` wraps the same call safely and is already in the tree.
- **Leaving `socket2` out of [DEV-eight-crates-tls-pki-apart §3](DEV-eight-crates-tls-pki-apart.md)
  as an incidental dependency.** The clause would then misstate the crate's dependencies, and the
  next reader would take the manifest for the mistake.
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
  ([DEV-eight-crates-tls-pki-apart §21](DEV-eight-crates-tls-pki-apart.md)), so those tests cannot
  move to another crate.
- **A name that says what the crate holds, such as `fleet-files`.** Not chosen: the human chose
  `fleet-util`. A crate of that name invites code that belongs nowhere else;
  [DEV-eight-crates-tls-pki-apart §16](DEV-eight-crates-tls-pki-apart.md) and its test admit only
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
  missing from the others. [DEV-eight-crates-tls-pki-apart §9](DEV-eight-crates-tls-pki-apart.md)
  meets the policy argument: it keeps every decision about the material with the application.
- **Let `opamp` or `fleet-tls` read the files and the TOML sections itself.** Rejected: a
  publishable crate would impose this project's file layout and configuration format on every
  user, and a test would need files where it passes bytes.
- **The choice of TLS material and credential in `opamp` or `fleet-tls`.** That choice is this
  project's policy, not the protocol, so each end makes it and hands the result over
  ([DEV-eight-crates-tls-pki-apart §9](DEV-eight-crates-tls-pki-apart.md)).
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
  ([DEV-eight-crates-tls-pki-apart §2](DEV-eight-crates-tls-pki-apart.md)).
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

- [DEV-six-crates-tokio-axum-socket2](DEV-six-crates-tokio-axum-socket2.md), its sources
  included, which stay valid for every clause restated here.
- The backlog entry on the ML-DSA-65 key code written twice, filed on 2026-12-06, which names the
  two copies: the system-random adapter, and the loading of a PKCS#8 key in the `seed` form.
- [The Cargo Book, features](https://doc.rust-lang.org/cargo/reference/features.html): the
  feature resolver of version 2 does not turn on the features of a development dependency for a
  build that does not need it. So the release build of the Client, `cargo build -p fleet-agent`,
  does not get `issue` from a test's dependency. A build of several packages unifies their
  features, so `cargo build --workspace` does. Recalled, to be checked against the page in the
  first ticket.
- The counts in the Context: distinct crate names of `cargo tree --offline -e normal --prefix none`
  for `opamp` and `fleet-tools`, run on 2026-12-07 on `main` at `054b7adaa`. The figure of 180,
  and the 168 under *Alternatives*, are unions of trees, not a resolve of the new crates.
  Ticket 01 measures them again.
- `opamp-go` keeps its TLS in the application's `tls.Config`, not in the protocol module: the
  prior art of the abstraction this record does not choose.

## Consequences

- Positive: `opamp`, `fleet-tls` and `fleet-pki` are each usable on their own. A Rust user gets a
  TLS 1.3 provider with ML-DSA-65 and the hybrid group without OpAMP.
- Positive: the ML-DSA-65 key code stands once, in `fleet-pki`. The backlog entry that records the
  duplicate is deleted with it.
- Positive: the Client links no issuing code. Its supply chain and its attack surface shrink by the
  CA code it never ran (Q-3).
- Positive: the operator tool drops `opamp` and the nine crates only it brought, as measured in
  the Context.
- Positive: the `CONNECT` tunnel lands in a crate about connections, beside the HTTPS clients it
  serves.
- Positive: one lockfile and one toolchain still hold, and both ends share `opamp` and
  `fleet-tls`, so they cannot drift on the wire types, the Baseline's fixed strings, the gzip rule,
  the TLS floor, or the communication around them. A misspelt attribute key is a compile error
  rather than a silent mis-targeting.
- Positive: the Server is one binary embedding its UI. The operations that write to a host are
  tested on all three platforms. `crates/fleet-agent` is what runs on a managed host, and its
  manifest says so.
- Positive: a test decides which internal crate an item belongs in, and which crate may name
  which; review does not argue it.
- Negative / trade-offs: the build gets no measured gain. A change to `fleet-tls` recompiles
  `opamp` and every end, as a change to `opamp::tls` does today.
- Negative / trade-offs: three crates to version and, once the maintainer decides, to put on the
  registry, in the order of [DEV-eight-crates-tls-pki-apart §2](DEV-eight-crates-tls-pki-apart.md).
  `opamp`'s `Connection` names `fleet-tls`'s `ClientTls`, so a breaking release of `fleet-tls` is a
  breaking change of `opamp` and waits for the next Baseline.
- Negative / trade-offs: with `post-quantum`, `opamp` links `fleet-pki` and its `rcgen`,
  `x509-parser` and `x509-cert`: about 180 crates against 156.
- Negative / trade-offs: the published API of `opamp` includes `Connection`, the listener, and
  through them `fleet-tls`'s types. `tokio-tungstenite`'s socket and its `Connector` are part of it
  (`client::ws`), so a breaking bump of it waits for the next Baseline. `axum-server` is not: the
  listener's `Handle` holds `axum_server::Handle` in a private field.
- Negative / trade-offs: the `server` feature pulls `axum-server` and `hyper-util`, and `client`
  pulls `webpki-roots` through `fleet-tls`. A user who brings their own listener pays for one
  anyway. `server` names `socket2` directly, so a breaking bump of it is a change to `opamp`'s
  manifest.
- Negative / trade-offs: the listener attaches the per-connection extensions with
  `Router::layer`, which rebuilds the route table once per accepted connection. It is unmeasured.
- Negative / trade-offs: `tokio` and axum are a deep commitment; reversing them touches every I/O
  boundary. A UI change needs a Server rebuild.
- Negative / trade-offs: `pub` inside the Client does not mean "interface", and the compiler does
  not warn about a `pub` item nothing uses. Operators coming from OpenTelemetry meet a second
  format for the fleet tooling itself. A crate named `fleet-util` reads as a place for anything;
  [DEV-eight-crates-tls-pki-apart §16](DEV-eight-crates-tls-pki-apart.md) and its test hold it.
- Negative / trade-offs: accepting this record flips the old one, and every `Verifies:` marker and
  citation of it outside `docs/adr/` and `CHANGELOG.md` moves to this one in the same change: 204
  lines in 88 files on 2026-12-07. The clauses keep their numbers, so the map moves the identifier
  alone.
- Negative / trade-offs: accepted ADRs name the old paths in their *Applies to*, their clauses and
  their *Enforcement*, and five of them link a moved file.
  [DEV-eight-crates-tls-pki-apart §28](DEV-eight-crates-tls-pki-apart.md) governs until a
  normalization restates them. The plan of this split lists them.
- Negative / trade-offs: the integration branches under `feat/` move their imports and paths by the
  map of [DEV-eight-crates-tls-pki-apart §28](DEV-eight-crates-tls-pki-apart.md) when they are next
  rebased.
- Follow-ups: the ML-DSA-65 verification, which `fleet-tls` and `fleet-pki` each still carry in a
  form of their own; the first `cargo publish` of each crate; an abstraction of the TLS in `opamp`
  if a registry user asks for one; the CSR flow in `opamp` or `fleet-pki` if a second user wants
  it; finer features if a user asks for one transport alone.

## Enforcement

The tests below carry `Verifies: DEV-eight-crates-tls-pki-apart`.

- `crates/opamp/src/lib.rs` `the_crate_version_is_the_baselines` fails when the crate's
  `MAJOR.MINOR` and `opamp::BASELINE` disagree
  ([DEV-eight-crates-tls-pki-apart §2](DEV-eight-crates-tls-pki-apart.md)).
- `cargo publish --dry-run` of `fleet-pki`, `fleet-tls` and `opamp` together builds them from the
  packaged sources outside any checkout
  ([DEV-eight-crates-tls-pki-apart §1](DEV-eight-crates-tls-pki-apart.md),
  [DEV-eight-crates-tls-pki-apart §2](DEV-eight-crates-tls-pki-apart.md)).
- [`scripts/check-rust.sh`](../../scripts/check-rust.sh) lints `opamp`, `fleet-tls` and `fleet-pki`
  with each feature set [DEV-eight-crates-tls-pki-apart §3](DEV-eight-crates-tls-pki-apart.md)
  names. The `rust` job of [`.github/workflows/checks.yml`](../../.github/workflows/checks.yml) runs
  it.
- [`scripts/check-rust.sh`](../../scripts/check-rust.sh) holds the links of
  [DEV-eight-crates-tls-pki-apart §24](DEV-eight-crates-tls-pki-apart.md) and
  [DEV-eight-crates-tls-pki-apart §25](DEV-eight-crates-tls-pki-apart.md):
  - It fails when the normal dependency graph of `fleet-agent` alone turns on `issue` of
    `fleet-pki`.
  - It fails when `opamp` with `client,server` and without `post-quantum` links `fleet-pki`.
  - It still fails when the default build links `ml-dsa` or `libcrux-ml-kem`.
- `crates/fleet-tls/src/lib.rs` holds
  [DEV-eight-crates-tls-pki-apart §4](DEV-eight-crates-tls-pki-apart.md):
  - `reads_a_certificate_and_a_key`, `a_file_holding_no_certificate_is_an_error` and
    `a_file_holding_no_key_is_an_error`, the PEM readers;
  - `reads_every_certificate_of_a_bundle_in_order` and
    `the_first_certificate_of_a_file_is_its_first_certificate_block`, the order of a bundle;
  - `the_key_of_an_identity_is_held_in_a_zeroizing_buffer`, which binds the field to
    `Zeroizing<Vec<u8>>` at compile time;
  - `the_provider_offers_tls_1_3_suites_alone`, the process-wide provider.
- `crates/opamp/tests/server_listen.rs` `a_client_offering_only_tls_1_2_is_refused` and
  `crates/fleet-tls/src/client.rs` `no_tls_material_still_offers_tls_1_3_alone` hold the TLS 1.3
  floor ([DEV-eight-crates-tls-pki-apart §4](DEV-eight-crates-tls-pki-apart.md),
  [DEV-eight-crates-tls-pki-apart §10](DEV-eight-crates-tls-pki-apart.md)).
- `crates/opamp/tests/server_endpoint.rs` drives the endpoint over both transports
  ([DEV-eight-crates-tls-pki-apart §5](DEV-eight-crates-tls-pki-apart.md)):
  - `a_plain_http_exchange_is_answered_by_the_handler`;
  - `plain_http_refusals_and_empty_replies_keep_their_shape`;
  - `the_body_rules_are_the_specifications`;
  - `a_refused_connection_gets_the_handlers_status_and_headers`;
  - `a_websocket_carries_replies_and_pushes`;
  - `an_oversized_websocket_message_is_closed_with_1009`;
  - `a_websocket_only_endpoint_on_any_path_serves_no_plain_http`.
- These tests hold the reading of the frames
  ([DEV-eight-crates-tls-pki-apart §5](DEV-eight-crates-tls-pki-apart.md)):
  - `crates/opamp/tests/server_listen.rs`
    `a_message_kept_open_by_pings_between_its_fragments_closes_with_1008`;
  - `crates/opamp/tests/server_listen.rs` `a_websocket_that_only_pings_stays_open`;
  - `crates/opamp/src/server/pace.rs` `data_frames_carry_a_message_and_control_frames_do_not` and
    `pings_alone_put_no_message_in_flight`.
- These tests prove the bounds and the client-certificate rule of the listener
  ([DEV-eight-crates-tls-pki-apart §6](DEV-eight-crates-tls-pki-apart.md),
  [DEV-eight-crates-tls-pki-apart §10](DEV-eight-crates-tls-pki-apart.md)):
  - `crates/opamp/tests/server_listen.rs`
    `a_connection_that_never_finishes_its_headers_is_hung_up_on`, the header-read bound;
  - `crates/fleet-server/tests/connection_setup.rs`
    `a_connection_that_never_finishes_its_headers_is_hung_up_on`, the same bound on the Server;
  - `crates/fleet-agent/tests/gateway_tls.rs`
    `a_downstream_connection_that_never_finishes_its_headers_is_hung_up_on`, on the Gateway;
  - `crates/fleet-agent/src/supervisor/endpoint.rs`
    `a_half_finished_upgrade_is_dropped_and_the_endpoint_keeps_serving`, on the Supervisor
    Endpoint;
  - `crates/opamp/tests/server_listen.rs`
    `a_required_client_certificate_refuses_the_handshake_without_one`, the required certificate;
  - `crates/opamp/tests/server_listen.rs`
    `an_optional_client_certificate_is_carried_into_the_request`, the optional certificate;
  - `crates/opamp/tests/server_listen.rs` `a_plaintext_listener_off_the_loopback_is_refused`, the
    loopback rule;
  - `crates/opamp/tests/server_listen.rs` `a_drain_cuts_a_stuck_websocket_session_at_its_deadline`,
    the bounded drain.
- `crates/opamp/src/client/protocol.rs`, `ws.rs`, `http.rs` and `backoff.rs` keep the client-side
  MUSTs under test ([DEV-eight-crates-tls-pki-apart §7](DEV-eight-crates-tls-pki-apart.md)).
- These tests hold the client connection and its cleartext rule
  ([DEV-eight-crates-tls-pki-apart §8](DEV-eight-crates-tls-pki-apart.md)):
  - `crates/opamp/src/client/connection.rs`
    `the_scheme_picks_the_transport_and_anything_else_is_refused`,
    `plaintext_is_refused_off_the_loopback_literals`, `the_credential_header_is_sensitive` and
    `a_probe_of_an_endpoint_that_never_answers_fails_within_the_bound`;
  - `crates/opamp/src/endpoint.rs` `only_the_loopback_literals_are_loopback` and
    `plaintext_urls_are_accepted_on_the_loopback_literals_alone`;
  - `crates/opamp/tests/client_connection.rs`
    `the_probe_connects_with_the_described_material_on_both_transports`,
    `a_redirect_is_not_followed`, `an_https_client_follows_no_redirect` and
    `a_run_carries_the_session_over_the_transport_the_scheme_names`.
- `crates/fleet-agent/tests/enrolment_e2e.rs`
  `an_enrolment_and_a_renewal_each_issue_one_certificate_over_websocket` and
  `an_enrolment_and_a_renewal_each_issue_one_certificate_over_http` issue one certificate per
  enrolment and per renewal
  ([DEV-eight-crates-tls-pki-apart §9](DEV-eight-crates-tls-pki-apart.md)).
- The structural test `crates/fleet-core/tests/dependency_direction.rs` lists every module of every
  library crate, `fleet-tls` and `fleet-pki` included. The application suites run on the code in
  `opamp` and `fleet-tls` ([DEV-eight-crates-tls-pki-apart §9](DEV-eight-crates-tls-pki-apart.md),
  [DEV-eight-crates-tls-pki-apart §10](DEV-eight-crates-tls-pki-apart.md)).
- `crates/fleet-core/tests/dependency_direction.rs` holds
  [DEV-eight-crates-tls-pki-apart §26](DEV-eight-crates-tls-pki-apart.md) and
  [DEV-eight-crates-tls-pki-apart §27](DEV-eight-crates-tls-pki-apart.md):
  - `each_crate_names_only_the_workspace_crates_below_it` reads the dependency tables of every
    manifest. It fails naming the crate and the dependency
    [DEV-eight-crates-tls-pki-apart §26](DEV-eight-crates-tls-pki-apart.md) does not allow.
  - The same test fails when a crate re-exports an item of `fleet-tls` or `fleet-pki`.
  - `the_neutral_crates_name_nothing_of_this_project` reads the shipped code of `fleet-tls` and
    `fleet-pki`. It fails on a `urn:opamp-fleet:` URI, the product's name, or a path into
    another workspace crate but each other.
- The workspace manifest lists the eight members
  ([DEV-eight-crates-tls-pki-apart §11](DEV-eight-crates-tls-pki-apart.md)). Cargo refuses a
  dependency cycle, so `fleet-agent` cannot come to depend on `fleet-tools`
  ([DEV-eight-crates-tls-pki-apart §22](DEV-eight-crates-tls-pki-apart.md)).
- [`scripts/check-build-hardening.sh`](../../scripts/check-build-hardening.sh) fails when
  `rust-toolchain.toml` pins no exact compiler version
  ([DEV-eight-crates-tls-pki-apart §11](DEV-eight-crates-tls-pki-apart.md)). It holds every crate
  root to `#![forbid(unsafe_code)]`, the two new ones included. Its self-test
  [`scripts/test-check-build-hardening.sh`](../../scripts/test-check-build-hardening.sh) carries the
  marker.
- [`.github/workflows/checks.yml`](../../.github/workflows/checks.yml) runs `rust` on Linux and
  `client-windows` and `client-macos` on Windows and macOS
  ([DEV-eight-crates-tls-pki-apart §15](DEV-eight-crates-tls-pki-apart.md)).
  [`.github/workflows/ci.yml`](../../.github/workflows/ci.yml) runs `release-build`
  ([DEV-eight-crates-tls-pki-apart §15](DEV-eight-crates-tls-pki-apart.md),
  [DEV-eight-crates-tls-pki-apart §21](DEV-eight-crates-tls-pki-apart.md)).
- `crates/fleet-util/tests/who_shares.rs` `each_shared_module_sits_in_the_crate_its_users_choose`
  reads the sources of `fleet-server`, `fleet-agent` and `fleet-tools`. It fails, naming the module,
  in each of these cases ([DEV-eight-crates-tls-pki-apart §16](DEV-eight-crates-tls-pki-apart.md)):
  - a module of `fleet-util` that the Client or the tool does not name;
  - a module of `fleet-util` that the Server names;
  - a module of `fleet-core` that no Server code names;
  - a `pub use` of a `fleet_util::` item;
  - a manifest of `fleet-server` that names `fleet-util`.
- `crates/fleet-core/tests/pkcs11_written_once.rs`
  `every_user_of_a_token_calls_the_primitives_of_the_core_and_restates_none` fails when a token user
  restates a primitive of `fleet-core`'s `pkcs11`
  ([DEV-eight-crates-tls-pki-apart §16](DEV-eight-crates-tls-pki-apart.md),
  [DEV-eight-crates-tls-pki-apart §18](DEV-eight-crates-tls-pki-apart.md)).
- These tests hold [DEV-eight-crates-tls-pki-apart §17](DEV-eight-crates-tls-pki-apart.md):
  - `crates/opamp/src/attributes.rs` `an_empty_string_is_not_a_value`;
  - `crates/opamp/src/endpoint.rs` `a_gzip_bomb_buys_no_more_memory_than_a_plain_body_would`,
    `what_is_not_gzip_under_a_gzip_header_is_refused` and
    `an_encoding_this_endpoint_does_not_implement_names_itself`.
- The test
  [`crates/fleet-agent/tests/supervisor_process.rs`](../../crates/fleet-agent/tests/supervisor_process.rs)
  spawns `stub_agent` through `CARGO_BIN_EXE_stub_agent`
  ([DEV-eight-crates-tls-pki-apart §21](DEV-eight-crates-tls-pki-apart.md)). The test
  [`crates/fleet-agent/tests/self_update_e2e.rs`](../../crates/fleet-agent/tests/self_update_e2e.rs)
  imports `fleet_agent::packages::update::EXIT_RESTART_FOR_UPDATE`
  ([DEV-eight-crates-tls-pki-apart §19](DEV-eight-crates-tls-pki-apart.md),
  [DEV-eight-crates-tls-pki-apart §21](DEV-eight-crates-tls-pki-apart.md)).
- `crates/fleet-tools/tests/depends_on_neither_end.rs` holds
  [DEV-eight-crates-tls-pki-apart §22](DEV-eight-crates-tls-pki-apart.md):
  - `the_operator_tool_depends_on_neither_end` reads `crates/fleet-tools/Cargo.toml`. It fails
    when `[dependencies]` or a target-specific dependency table names `fleet-agent`,
    `fleet-server` or `opamp`.
  - `the_operator_tool_links_neither_end` fails when a normal dependency chain on the host's
    platform brings either end into the tool.
- `crates/fleet-server/src/config.rs` `rejects_unknown_keys` and `crates/fleet-agent/src/config/mod.rs`
  `rejects_an_unknown_scheme_and_unknown_keys` hold
  [DEV-eight-crates-tls-pki-apart §23](DEV-eight-crates-tls-pki-apart.md).

**Not mechanically decidable:** review makes four judgements:

- whether two of the Server, the Client and the operator tool implement a piece of code identically
  ([DEV-eight-crates-tls-pki-apart §16](DEV-eight-crates-tls-pki-apart.md),
  [DEV-eight-crates-tls-pki-apart §18](DEV-eight-crates-tls-pki-apart.md));
- whether a widened item is needed
  ([DEV-eight-crates-tls-pki-apart §20](DEV-eight-crates-tls-pki-apart.md));
- whether an item is generic enough for `fleet-tls` or `fleet-pki`, or means something to this
  project and stays in `fleet-core`
  ([DEV-eight-crates-tls-pki-apart §24](DEV-eight-crates-tls-pki-apart.md),
  [DEV-eight-crates-tls-pki-apart §25](DEV-eight-crates-tls-pki-apart.md),
  [DEV-eight-crates-tls-pki-apart §27](DEV-eight-crates-tls-pki-apart.md));
- whether a session on a moved path read the ADRs of the old path
  ([DEV-eight-crates-tls-pki-apart §28](DEV-eight-crates-tls-pki-apart.md)).

The test of `who_shares.rs` decides which internal crate holds a shared item. The test of
`dependency_direction.rs` decides which crate may name which.

No check compares the `[features]` tables of `opamp`, `fleet-tls` and `fleet-pki` with
[DEV-eight-crates-tls-pki-apart §3](DEV-eight-crates-tls-pki-apart.md),
[DEV-eight-crates-tls-pki-apart §24](DEV-eight-crates-tls-pki-apart.md) and
[DEV-eight-crates-tls-pki-apart §25](DEV-eight-crates-tls-pki-apart.md). Review compares them.
`scripts/check-rust.sh` lints each feature alone, so a missing dependency fails the lint.
[`scripts/check-deny.sh`](../../scripts/check-deny.sh) holds every dependency to `deny.toml`'s
advisories, licences and sources.
