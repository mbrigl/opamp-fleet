# DEV-communication-libraries-count-senders: Both ends communicate through shared libraries: the OpAMP protocol without input or output in `hivevm-opamp`, its drivers in `hivevm-opamp-connect`, the listener, the connect and the token buckets a sender is counted in in `hivevm-transport`, and the TLS in `hivevm-tls`

- **Status:** 🟢 accepted
- **Date:** 2026-12-31
- **Deciders:** Markus Brigl
- **Supersedes:** [DEV-shared-communication-libraries](DEV-shared-communication-libraries.md)
- **Applies to:** `crates/hivevm-opamp/` (its manifest, `build.rs` and `src/`), `crates/hivevm-opamp-connect/` (its manifest and `[features]`, `src/` and `tests/`), `crates/hivevm-transport/`, the token buckets of `crates/hivevm-transport/src/rate.rs` until they move to `hivevm-transport`, `crates/hivevm-tls/`, every OpAMP connection and listener of `crates/fleet-server/` and `crates/fleet-agent/` (the Server's two planes, the Client's upstream connection and its verification probe, the Gateway's downstream endpoint and upstream pool, the Supervisor Endpoint), every HTTPS client of the Client, the Gateway and the operator tool, every retry the Client spreads with the backoff, `AgentState` in `crates/fleet-agent/src/supervisor/agent.rs`, the Client's `Session` in `crates/fleet-agent/src/connection/transport.rs`, the per-feature lint and the link checks in `scripts/check-rust.sh` and `README.md`, and the rules of the core of `hivevm-opamp` in `crates/fleet-protocol/tests/dependency_direction.rs`

## Context

**Why this record replaces the one before it.** DEV-shared-communication-libraries §11 listed what
`hivevm-transport` holds, and the list did not name the token buckets a sender is counted in.
DEV-client-server-own-repositories §10 maps `fleet_core::rate` to `hivevm_transport::rate`, and
step 2 of its clause 17 takes the generic items out of `fleet-core` and deletes the crate. Its
*Consequences* name a successor of that clause as what step 2 waits for. This record is that
successor. It repeats every clause of DEV-shared-communication-libraries as it stood, and adds
`rate` to clause 11, its decision sentence and its title. The human chose that form on
2026-12-31, over a record cut shorter and over two records.

**What `rate` is.** `crates/hivevm-transport/src/rate.rs` holds the token buckets the Server and a
Gateway count a sender's messages in
([SEC-tls13-transports-bounded §41](SEC-tls13-transports-bounded.md),
[CLT-modes-and-gateway-bounds](CLT-modes-and-gateway-bounds.md)):
- `Table`, a bounded table of buckets by key. A bucket holds `burst` tokens and gains `rate` of
  them a second, and a full table forgets the bucket used least recently.
- `TOKEN`, the thousandths a token is counted in.
- `peer_key`, which counts an IPv6 peer by its `/64` and an IPv4-mapped one as IPv4.

It names the standard library alone and reads no clock: the caller hands it the time in
milliseconds. It means nothing to OpAMP. Each caller reads its own bounds and words its own
refusal.

**What the human asked for on 2026-12-09.** The OpAMP protocol, and the transport with its TLS and
certificates, each stand on their own, with a layer of their own that joins them. The aim then was
order in the project's own code.

[`docs/SPECIFICATION.md`](../SPECIFICATION.md) carries part of the wish as Q-8: the protocol and its
drivers, the transport and the TLS are crates another project can take from the registry. This
record serves Q-8, and the order in the code. What makes a crate a library, its name, its version
and its errors, is [DEV-client-server-own-repositories](DEV-client-server-own-repositories.md)'s.

**The protocol apart from its drivers.** Until 2026-12-09, the protocol crate without a feature was
the wire layer: `proto`, `frame`, `endpoint`, `uid`, `attributes` and `BASELINE`, on `prost`, `uuid`
and `flate2` alone. Its drivers sat behind the features `client` and `server`, and a feature keeps
the direction by convention only: with the feature on, nothing stops a `use` of the transport in the
wrong module. The state machines were nearly free of input and output already. Read on 2026-12-09 at
`88e393fc8`:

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
2. The drivers, `client::ws`, `client::http`, `client::connection` and `server` with its `Handler`,
   are in a crate of their own, today `hivevm-opamp-connect`. The protocol crate has no feature. The
   crate boundary lets the compiler decide the direction.
3. The core takes the time as an argument. It reads no clock and sets no timer.
4. The backoff stays in `hivevm-transport`. The Server's S3 store (`s3.rs`) and its fleet state
   (`fleet.rs`, `fleet/ownership.rs`), and the Client's package downloads (`packages/mod.rs`) and
   Supervisor restarts (`supervisor/process.rs`) take it too.

**What the ends share.** The Server has two planes. The Client has an upstream connection, a probe
of offered settings, a Gateway with a downstream endpoint and an upstream pool, and the Supervisor
Endpoint. Each needs a listener or a connect with the same bounds, with the same TLS floor where it
speaks TLS, and with the same reading of OpAMP where it carries it. Written once per surface, the
bounds of one would be missing from the others.

**How the libraries came apart.** Until 2026-12-07 one crate held the protocol, its TLS and its
listener. The TLS left it that day, and the listener and the connect the same day. The drivers left
it on 2026-12-09. [DEV-crates-cut-by-concern](DEV-crates-cut-by-concern.md) keeps the map of the
paths these moves changed.

## Decision

We will keep the OpAMP protocol in `hivevm-opamp` without input or output, and drive it over the
network from `hivevm-opamp-connect`. Every end gets the one listener and connect of
`hivevm-transport`, on the one TLS of `hivevm-tls`, and counts a sender in the token buckets of
`hivevm-transport`.

1. **The core of `hivevm-opamp`, without features.** It consists of the wire layer, `proto`,
   `frame`, `endpoint`, `uid`, `attributes` and `BASELINE`, and of the protocol logic of both sides:
   `client::protocol` and `server::protocol`, with the client's `Session`, `ReportSink`,
   `StopSignal`, `AfterReply` and `Ended` (clause 12). `proto` is generated from the vendored
   Baseline schema with protox
   ([API-protocol-held-by-two-oracles](API-protocol-held-by-two-oracles.md)). The core depends
   on `prost`, `uuid` and `flate2` only. `hivevm-opamp` has no other part.

2. **The features of `hivevm-opamp-connect`, none on by default, each linted alone.** `hivevm-opamp`
   has no feature.
   - Without a feature, `hivevm-opamp-connect` depends on `hivevm-opamp`, `hivevm-transport` and
     `prost`, which encodes the protocol's messages.
   - `client` adds `tokio`, `tracing`, `zeroize`, `tokio-tungstenite`, `futures-util`, `reqwest`,
     `rustls`, `hivevm-tls` with its `client` feature, and `hivevm-transport` with its `client`
     feature.
   - `server` adds `tokio`, `tracing`, `axum`, `tokio-tungstenite`, `futures-util`, and
     `hivevm-transport` with its `server` feature. The upgrade that takes a connection through
     `hyper` is `hivevm-transport`'s paced upgrade, so `hivevm-opamp-connect` names neither `hyper`
     nor `hyper-util`.
   - `hivevm-opamp-connect` and `hivevm-transport` have no `post-quantum` feature, and name neither
     `ml-dsa` nor `libcrux-ml-kem`; that feature lives in `hivevm-tls` and `hivevm-pki` alone
     ([SEC-post-quantum-hybrid](SEC-post-quantum-hybrid.md)).
   - Its tests take `flate2` as a dev-dependency, to send a body under gzip as an Agent would.
   - `tokio-tungstenite` is the client's own WebSocket library, so both sides frame alike.
   - The lint runs `hivevm-opamp` with no feature.
   - The lint runs `hivevm-opamp-connect` with no feature, with `client` and with `server`.
   - The lint runs `hivevm-transport` with no feature, with `response`, with `client` and with
     `server`.
   - The lint runs `hivevm-tls` with no feature, with `client`, with `post-quantum` and with both.
   - The lint runs `hivevm-pki` with no feature, with `issue`, with `post-quantum` and with both.
   - docs.rs builds each crate with all features.

3. **`hivevm-tls` is the TLS every end shares.**
   - It installs the ring provider, never a system library
     ([SEC-tls13-transports-bounded §5](SEC-tls13-transports-bounded.md)).
   - Its provider orders the suites as
     [SEC-tls13-transports-bounded](SEC-tls13-transports-bounded.md) decides.
   - With `post-quantum`, its provider offers the group X25519MLKEM768 as
     [SEC-post-quantum-hybrid](SEC-post-quantum-hybrid.md) decides.
   - It reads certificates and a private key from PEM bytes. An empty result is an error.
   - It carries an `Identity`, a certificate chain and its key as PEM.
   - The key of an `Identity` is a `Zeroizing<Vec<u8>>`, so it is overwritten when the `Identity` is
     dropped.
   - It opens no file.
   - Every rustls configuration it builds speaks TLS 1.3 alone.
   - The process-wide provider carries the TLS 1.3 suites and no other. So a TLS stack that builds
     its own configuration, such as `reqwest`'s, cannot negotiate TLS 1.2 either.
   - `hivevm-opamp-connect` always builds the `wss://` connector with `hivevm-tls` and never leaves
     it to the WebSocket library. So TLS 1.3 holds even in an application that never installed the
     provider.

   This is the specification's floor (Q-3). The application cannot lower it.

4. **The server endpoint.** `hivevm_opamp_connect::server` serves both transports on one path. It
   applies the media type, gzip, the limit in both directions, the framing, the 1009 close and the
   per-connection loop. It follows the rules of `hivevm-opamp`'s `endpoint` and `frame`.
   - The application implements `Handler`: its `Outbound`, the side that sends a WebSocket messages
     unasked, and `on_connecting`, `on_message`, `on_outbound`, `on_unreadable`, `closing`,
     `on_closed` and `on_unsent`. `Handler`, `Outbound`, `Reply`, `Rejection`, `RequestInfo` and
     `Settings` stay with the endpoint in `hivevm-opamp-connect`: a `Rejection` is an axum response,
     and a `RequestInfo` carries the request's HTTP headers.
   - `router` returns an axum `Router`. The application may add routes and admission layers to it.
   - The WebSocket upgrade is an axum route. `hivevm-transport`'s paced upgrade answers the
     handshake and takes the connection through hyper's upgrade (clause 11).
   - The paced upgrade frames the connection with `tokio-tungstenite` over `hivevm-transport`'s
     reader that follows the frame headers as they arrive. So it knows whether a data message has
     begun and how much of it has come, apart from the control frames between its fragments.
     `hivevm-opamp-connect` reads OpAMP messages from that socket. This serves the pace floor
     ([SEC-tls13-transports-bounded §24](SEC-tls13-transports-bounded.md)).

5. **The server listener.** `hivevm_transport::server::listen` builds the rustls `ServerConfig` with
   `hivevm-tls` from a certificate, a key and a client-certificate rule. The rule is none, optional,
   or required against a CA. It sets the ALPN protocols.
   - `serve` runs a router on a bound listener with two bounds:
     - a 30-second header read, with the timer it needs
       ([SEC-tls13-transports-bounded §21](SEC-tls13-transports-bounded.md));
     - a 10-second TLS handshake
       ([SEC-tls13-transports-bounded §22](SEC-tls13-transports-bounded.md)).
   - `serve` puts the verified peer certificate and the peer address into every request, on every
     listener it serves.
   - A handle shuts listeners down. One handle may drain several. The application states how long a
     drain may take.
   - `serve` refuses to listen without TLS on any address but the loopback literals `127.0.0.1` and
     `::1` (Q-1).
   - Every OpAMP listener of this project serves through it: the Server's two planes, the Gateway's
     downstream endpoint and the Supervisor Endpoint.
   - `hivevm-opamp-connect` hands out a router and no listener. The application serves
     `hivevm-opamp-connect`'s router on `hivevm-transport`'s listener.

6. **The client state machine and its session.** `hivevm_opamp::client::protocol` decides which
   fields a report carries and what a reply means. It depends on nothing but `hivevm-opamp` and the
   standard library, and it sits in the core of `hivevm-opamp` (clause 1).
   - It logs nothing. It reports in `Received` what it used to log: an error the Server reported, a
     server-assigned identity it adopted and a malformed one it ignored. The caller of `receive`
     logs it.
   - The application implements `Session` for one connection carrying any number of Agents:
     `connected`, `routine`, `owed`, `on_reply`, `after_reply`, `changed`, `exchange_failed`, `stop`
     and `goodbyes`.
   - `Session`, `AfterReply`, `Ended`, `ReportSink` and `StopSignal` are public items of the core,
     at `hivevm_opamp::client`. A driver of another stack can implement them without
     `hivevm-opamp-connect`.
   - The drivers are `hivevm-opamp-connect`'s (clause 12). Both take their backoff, the reading of a
     `Retry-After` and, on a WebSocket, the opening and `Silence` from `hivevm-transport` (clause
     11). What a refusal, its `Retry-After` or an `Unavailable` means to the session stays in the
     core of `hivevm-opamp`.

7. **The client connection.** The application describes a connection as
   `hivevm_opamp_connect::client::Connection`. The description holds the endpoint, the
   `Authorization` value, the message limit, the heartbeat and the poll interval. It holds a
   `hivevm-tls` `ClientTls` with the trust anchors and the identity as PEM.
   `hivevm_opamp_connect::client` builds everything from that description.
   - It picks the transport by scheme.
   - It takes the rustls configuration for `wss://` from the `ClientTls`.
   - It takes the HTTP client for `https://` from the `ClientTls`. That client follows no redirect,
     times out after 30 seconds and offers TLS 1.3 alone.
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
   - `hivevm-transport` opens the WebSocket, within its bounds. `hivevm-opamp-connect` hands it the
     endpoint, the headers and the connector it built from the description.
   - The description holds the proxy of
     [CLT-proxy-tunnel-in-fleet-transport](CLT-proxy-tunnel-in-fleet-transport.md), as
     `Connection.proxy`. `hivevm-transport` carries out the decision and the tunnel.

8. **What stays with the application is the policy and its sources.**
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
     request asked for. A request queued before the offer is taken in would ride the next connection
     and be signed again.

9. **Every surface gets the same listener and connect.** The suites of the three surfaces and of the
   Client run on the code in `hivevm-opamp`, `hivevm-opamp-connect`, `hivevm-transport` and
   `hivevm-tls`. Because one listener and one connect serve every surface:
   - The Gateway's downstream listener and the Supervisor Endpoint have the header-read and
     handshake bounds the Server has.
   - A plaintext Gateway drains for a bounded time on shutdown, as a TLS one does.
   - The Operator plane and the plain listeners carry the peer address and the peer certificate into
     their requests too. Nothing there reads them.
   - The probe of offered settings applies the message limit and marks the credential sensitive, as
     the long-running connection does.
   - Neither end offers or accepts TLS 1.2 (clause 3).
   - Plaintext off the loopback is refused rather than warned about (clauses 5 and 7).

10. **`hivevm-tls` holds the TLS and builds every HTTPS client.** It took the TLS of the protocol
    crate and the TLS half of its client connection.
    - Without a feature, it holds the provider, the TLS 1.3 builders, the PEM readers, the root
      store and `Identity` (clause 3).
    - In every build, `ml_dsa` and its public items stand, and `hivevm-tls` answers whether its
      provider offers X25519MLKEM768 and whether it verifies and loads ML-DSA-65
      ([SEC-post-quantum-hybrid §4](SEC-post-quantum-hybrid.md)). Behind `post-quantum`, it holds:
      - `x25519_mlkem768`, the hybrid group, with `libcrux-ml-kem`;
      - ML-DSA-65 in the provider: the verification algorithm and the key provider;
      - the strict ML-DSA anchor rule ([SEC-post-quantum-hybrid §40](SEC-post-quantum-hybrid.md)).
    - Its `ml_dsa` loads and signs with the ML-DSA-65 key of `hivevm-pki`. It restates no key code.
    - Behind `client`, it holds `ClientTls`, `Timeouts` and the HTTPS client builder, with `reqwest`
      and `webpki-roots`.
    - Every HTTPS client of the Client, the Gateway and the operator tool comes from `ClientTls`.
      Each speaks TLS 1.3 alone, follows no redirect and is bounded by its `Timeouts`.
    - `hivevm-tls` builds no tunnel and decides no proxy. The `CONNECT` tunnel and the proxy
      decision of [CLT-proxy-tunnel-in-fleet-transport](CLT-proxy-tunnel-in-fleet-transport.md) are
      `hivevm-transport`'s (clause 11).
    - A default build of `hivevm-tls` carries neither `ml-dsa` nor `libcrux-ml-kem`.

11. **`hivevm-transport` holds the listener and the connect every end shares, below any protocol.**
    It took these from the protocol crate:
    - the listener and the pace floors;
    - the backoff and the reading of a `Retry-After`;
    - the opening of a WebSocket and the bounds of a silent one;
    - the one WebSocket configuration, the private randomness and the loopback rule.

    In step 2 of DEV-client-server-own-repositories §17 it takes `rate` from `fleet-core`.

    What it holds, by feature:
    - Without a feature, it holds `loopback`, the rule that plaintext goes to the loopback IP
      literals `127.0.0.1` and `::1` alone (Q-1).
    - Without a feature, it also holds `rate`: `rate::Table`, `rate::TOKEN` and `rate::peer_key`,
      the token buckets a sender is counted in. They name the standard library alone and read no
      clock. The Server and a Gateway count alike, and neither turns on a feature for it.
    - A default build has no dependency.
    - Behind `client`, it holds:
      - `client::Backoff`, exponential from one second to a minute with equal jitter. It draws the
        first wait after a lost connection over a window, and it floors and caps a named wait
        ([SEC-tls13-transports-bounded §4](SEC-tls13-transports-bounded.md));
      - `client::ws::open`, the opening of a WebSocket, with the socket type `client::ws::Socket`
        and the connect error `client::ws::Connect`. One bound holds the name's resolution, and one
        bound holds each address in turn
        ([SEC-tls13-transports-bounded §36](SEC-tls13-transports-bounded.md));
      - `client::ws::Silence`, the ping and end bounds of a silent WebSocket;
      - `client::ws::Liveness`, the watch that reads a WebSocket and says, as `Live`, when to ping
        it and when to end it ([SEC-tls13-transports-bounded](SEC-tls13-transports-bounded.md)). The
        caller sends the ping and ends the connection itself. `hivevm-opamp-connect`'s WebSocket
        driver and the Gateway's upstream pool both watch their WebSocket with it;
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
    - `client::ws::open` takes neutral inputs: the endpoint, the headers of the upgrade request, the
      connector, the message limit, the bound and the local address. It takes no
      `hivevm_opamp_connect::client::ws::Settings`, which carries the heartbeat.
      `hivevm-opamp-connect` derives the bound from the heartbeat and hands it over.
    - `hivevm-opamp-connect` keeps what makes the bounds of a heartbeat, as
      `hivevm_opamp_connect::client::ws::silence_of`, and
      `hivevm_opamp_connect::client::ws::WITHOUT_HEARTBEAT`. What a heartbeat interval means is
      OpAMP's. A method of `hivevm-opamp-connect` cannot stand on a type of `hivevm-transport`, so
      `silence_of` is a function.
    - Behind `server`, it holds:
      - the listener of clause 5;
      - the floors of `server::pace` and the reader that follows WebSocket frame headers;
      - `server::upgrade`, the paced WebSocket upgrade:
        - `Upgrade::check` checks the opening handshake.
        - The application accepts or refuses from the request's headers and extensions.
        - `Upgrade::accept` answers the handshake and runs the application's session on a `Socket`.
        - The `Socket` reads through the frame reader. It holds each data message to the listener's
          floor and each write to the write floor. It closes in the listener's drain, and reads on
          after its close frame within a bound;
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
      ([SEC-post-quantum-hybrid §38](SEC-post-quantum-hybrid.md)) where `hivevm-tls` answers that
      ML-DSA-65 is in the build, and refuses it otherwise, naming the feature. `hivevm-transport`
      has no `post-quantum` feature of its own.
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

12. **The OpAMP core apart from its drivers.** `hivevm-opamp` holds the protocol without input or
    output, and `hivevm-opamp-connect` drives it over the network.
    - The core reads no clock, sets no timer and opens no socket. It takes the time as an argument,
      a `Duration` it is handed or returns. The heartbeat, the poll, the sleeps and the reconnect
      are `hivevm-opamp-connect`'s.
    - The core logs nothing and names neither `tokio` nor `tracing`. What a caller may want to log,
      it returns (clause 6).
    - `hivevm-opamp-connect` holds `client::ws`, `client::http`, `client::connection` with
      `Connection`, and `server` with `router`, `Handler`, `Outbound`, `NoOutbound`, `Reply`,
      `Rejection`, `Unreadable`, `Closing`, `RequestInfo`, `Settings`, `Transport` and `Transports`.
    - `hivevm-opamp-connect` depends on `hivevm-opamp`, `hivevm-transport` and, behind `client`,
      `hivevm-tls`. The crate boundary keeps the direction: the compiler refuses a `use` of a driver
      in the core.
    - The backoff stays in `hivevm-transport`. The Server's S3 store and its fleet state, and the
      Client's package downloads and Supervisor restarts, take it too, and none of them speaks
      OpAMP.
    - The ends name the protocol's items by their `hivevm_opamp::` path and the drivers' by their
      `hivevm_opamp_connect::` path.

**Out of scope:**

- finer features, such as one per transport;
- where the PEM material comes from on disk;
- the listener layout ([SEC-tls13-transports-bounded §13](SEC-tls13-transports-bounded.md));
- how the `CONNECT` tunnel works, which
  [CLT-proxy-tunnel-in-fleet-transport](CLT-proxy-tunnel-in-fleet-transport.md) decides;
- traits over the transport and the clock in `hivevm-opamp-connect` for a stack of another's
  choosing.

## Latitude

None.

## Alternatives considered

- **The drivers in `hivevm-opamp` behind `client` and `server`,** as the nine-crate workspace had
  them from 2026-12-07 to 2026-12-09. Nothing breaks, and nothing is published yet that a move would
  break. Rejected by the human on 2026-12-09: the direction from the protocol to the network holds
  only by convention, and the protocol's tests build the network stack.
- **Step 1 alone: the protocol logic into the core, the drivers behind the features.** No crate is
  added, and the protocol's tests run without a network. Not chosen: with a feature on, nothing
  stops a `use hivevm_transport` in a module of the core. The crate boundary lets the compiler
  decide the direction, which a review would otherwise have to remember.
- **A generic driver layer over traits,** a `Transport` and a `Clock`, so a stack of another's
  choosing, such as hyper alone or actix, could carry the protocol. Rejected: it pays ahead for
  users nobody can name. The boundary of clause 12 is where such traits would go later.
- **A core that knows no time at all and only names its next deadline.** The driver would ask when
  to act next and call back then. Rejected: it would rebuild the heartbeat and the reconnect for
  little further gain. The core takes a `Duration` as an argument and returns one.
- **`tracing` as a dependency of the core.** Less change: the three lines of `client::protocol`
  stay. `tracing` is a facade and does no input or output. Not chosen: the core would carry a fourth
  dependency, and a rule that names three is one a test decides without a list of exceptions.
- **Every trait in the core, the server's `Handler` included.** A driver of another stack could
  serve the core's `Handler`. Rejected: `Rejection` is an axum response and `RequestInfo` carries
  the request's HTTP headers. Freeing them from axum is a new interface, not a move.
- **Every trait with the drivers.** The core would hold the state machines alone. Rejected: a driver
  of another stack would then have to take `hivevm-opamp-connect` for the shape of a session.
- **The backoff into the core or into `hivevm-opamp-connect`.** Rejected: the Server's S3 store and
  fleet state, and the Client's package downloads and Supervisor restarts, take it, and none of them
  speaks OpAMP. In the OpAMP layer, the Server's S3 code would depend on OpAMP.
- **The name `opamp-client-server`, or `opamp-net`, for the drivers' crate.** Not chosen: the first
  is long and says nothing the features do not, and the second invites what is not a driver.
  `hivevm-opamp-connect` says what the crate does to the protocol: it connects it.
- **The transport layer in `hivevm-opamp`,** as the eight-crate workspace had it on 2026-12-07. One
  crate fewer, and no item becomes public. Rejected: the `CONNECT` tunnel would land in the OpAMP
  crate, the Client's Supervisor would keep naming the protocol for a restart backoff, and no one
  could take the hardened listener without OpAMP.
- **The transport layer in `hivevm-tls`.** One crate fewer, and the tunnel sits beside the HTTPS
  clients, as clause 10 had it before the transport crate split off. Rejected: the TLS crate would
  take `axum`, `axum-server`, `hyper`, `socket2` and `tokio-tungstenite`, and the operator tool,
  which builds HTTPS clients with `hivevm-tls`, would link a server stack.
- **Two crates, one per side,** a listener crate and a connect crate. Rejected: the sides share the
  WebSocket configuration, the spread and the loopback rule. Features already keep a client from
  linking the server stack.
- **The paced WebSocket upgrade in the same change as the move.** `hivevm-transport` would hand an
  application a paced socket at once, and no item would be public only for the protocol crate. Not
  chosen: it is a new interface, not a move, and the upgrade calls the `Handler` between the checks
  and the answer. The move stayed pure, with the widened items `#[doc(hidden)]` for a while, and the
  upgrade followed in a change of its own (clause 11).
- **The ping and end loop moves with `Silence` in the split.** The protocol crate's WebSocket driver
  and the Gateway's upstream pool each wrote the loop that pings a silent WebSocket and ends it.
  Moving it then would have changed both callers. Not chosen for the move: `Liveness` of clause 11
  replaced both loops in the change of the paced upgrade.
- **`Silence::of` moves with the bounds.** Rejected: it reads a heartbeat interval, and what that
  interval means is OpAMP's
  ([DEV-client-server-own-repositories §9](DEV-client-server-own-repositories.md)).
- **`open` keeps taking the drivers' `client::ws::Settings`.** Rejected: the settings carry the
  heartbeat, an OpAMP item. The new signature with neutral inputs is the one change to a signature
  that the move makes.
- **The whole WebSocket driver of the client moves.** Rejected: the loop sends a `Session`'s
  reports, says goodbye per Agent and closes with 1009 on an OpAMP message past the limit. That is
  the protocol.
- **`ClientTls` and the HTTPS client builder move from `hivevm-tls` to `hivevm-transport`.** The TLS
  crate would hold TLS alone, and every HTTPS client would be built where its proxy is set.
  Rejected, for good: an HTTPS client is a TLS configuration on `reqwest`'s builder, and its trust,
  identity, redirect rule and timeouts are TLS policy. The operator tool builds HTTPS clients and
  opens no listener or WebSocket, so it would link the transport crate for nothing. A proxy is one
  setting on the builder, and `hivevm-transport` sets it there.
- **The names `fleet-net`, `fleet-conn`, `fleet-wire` or `fleet-http` for the transport crate,**
  weighed on 2026-12-07. `fleet-net` says no more than a crate of anything and invites what belongs
  nowhere else. `fleet-conn` is an abbreviation the workspace uses nowhere else, and the listener is
  not a connection. The *wire layer* is `hivevm-opamp`'s protobuf types and framing (clause 1). The
  crate also opens a bare TCP connection and a WebSocket, and carries a `CONNECT` tunnel under any
  protocol, so it is more than HTTP. The crate was named `fleet-transport`, and on 2026-12-12
  `hivevm-transport`.
- **TLS inside `hivevm-opamp`,** as the six-crate workspace had it until 2026-12-07. One crate
  fewer. Rejected: the operator tool links the OpAMP protocol stack to build an HTTPS client, the
  ML-DSA-65 key code stays twice, and the `CONNECT` tunnel, which is no part of OpAMP, would land in
  the OpAMP crate.
- **The drivers take the TLS by an abstraction and do not depend on `hivevm-tls`.** A `Connection`
  would carry a prebuilt `rustls::ClientConfig` and `reqwest::Client`, and the listener a prebuilt
  `ServerConfig`, or a trait would hand them over. It keeps the drivers free of a second crate of
  this workspace, which a registry user may prefer. Not chosen: the TLS 1.3 floor of clause 3 holds
  today because `hivevm-opamp-connect` builds the configuration itself. Handed one, it would hold
  only where the application keeps it. The human chose the direct dependency on 2026-12-07. The
  abstraction can still come in a later record when a user asks for it.
- **`hivevm-tls` depends on `hivevm-pki` in every build.** Rejected: a classical build of
  `hivevm-opamp-connect` would link `rcgen` and `x509-parser` for ML-DSA code it does not carry.
- **`hivevm-tls` without a `client` feature.** Simpler. Rejected: the drivers' `server` feature
  would then link `reqwest` and `webpki-roots`.
- **Leaving the key of `Identity` in a plain `Vec<u8>`.** It keeps the TLS crate free of `zeroize`.
  The Client's private key then stays readable in freed memory after every reconnect that drops an
  `Identity`. The workspace once held the key so; clauses 2 and 3 replaced it.
- **A `Drop` on `Identity` that wipes the key, with the field type unchanged.** It hides the wiping
  from the type, and a caller that moves the key out takes an unwiped buffer. The field type says
  it.
- **Setting `TCP_NOTSENT_LOWAT` through `libc`.** It needs unsafe code, which `hivevm-transport`
  forbids. `socket2` wraps the same call safely and is already in the tree.
- **Leaving `socket2` out of clause 11 as an incidental dependency.** The clause would then misstate
  the crate's dependencies, and the next reader would take the manifest for the mistake.
- **axum's WebSocket, judged by the bytes the connection reads.** A Ping between two fragments of a
  message looks like progress, so a message stays open for ever. Treating control frames as no
  progress instead closes a peer that only pings. TLS records and the bytes read with the upgrade
  request blur the count too.
- **Parsing the frames below hyper, in the listener's stream.** Below TLS the bytes are encrypted.
  Above it, hyper reads ahead of the upgrade request, and the parser would have to follow every
  HTTP/1 request on the connection to find where the frames begin.
- **A residual written down instead.** The pace floor would hold for bodies and not for the
  transport that carries the fleet.
- **Keep the connection material with the application,** the protocol crate handing out a router and
  never a listener, and the application building the TLS connector, the HTTP client and the headers.
  Rejected: three surfaces would write the same connect, the Server's TLS would be built twice
  (`fleet-server` and the Gateway) with the same ALPN fix, and the bounds of one listener would be
  missing from the others. Clause 8 meets the policy argument: it keeps every decision about the
  material with the application.
- **The choice of TLS material and credential in a library.** That choice is this project's policy,
  not the protocol, so each end makes it and hands the result over (clause 8).
- **Separate crates per side, or `client` and `server` on by default.** Rejected: the sides share a
  version and break together, and a types-only user would pull both dependency sets.
- **Depend on an existing crate.** None fits: `otel-opamp-rs` follows a 2023 draft and is dormant,
  and `newrelic-opamp-rs` is licensed for New Relic's service only.
- **Hold the libraries in the `rust` job of `checks.yml`** (the decision of 2026-12-12).
  OPS-product-checks-in-ci-workflow moved that job to `ci.yml`, beside the other jobs that build
  the product.

- **`rate` behind `server`.** The Server and the Gateway take `server` anyway. Rejected by the
  human on 2026-12-31: the buckets need no listener, and a reader would take them for a part of it.
- **`rate` behind a feature of its own.** Rejected by the human on 2026-12-31: one more feature in
  the lint matrix of clause 2, for code that adds no dependency.
- **`rate` in a crate of its own.** Rejected: DEV-client-server-own-repositories §2 asks a
  further crate for a need a module cannot meet, and `rate` has none.
- **`rate` in each program, as the audit chain goes.** Rejected:
  [DEV-client-server-own-repositories §10](DEV-client-server-own-repositories.md) maps it to
  `hivevm_transport::rate`, and the Server and the Gateway must count alike
  ([SEC-tls13-transports-bounded §41](SEC-tls13-transports-bounded.md)).
- **A successor cut shorter, or two successors, one for `hivevm-transport` and one for the rest.**
  Rejected by the human on 2026-12-31: either changes more than the one clause step 2 needs, and a
  restatement is a normalization's.

## Sources / Prior art

- `crates/fleet-core/src/rate.rs`, read on `main` at `86a42fec` on 2026-12-31: its `use` lines name
  `std` alone, and `level` and `take` take the time as `now_ms`.
- DEV-client-server-own-repositories §10 and §17, and its *Consequences*, read on 2026-12-31.

- The record this one was cut from on 2026-12-20, and the six-, eight- and nine-crate records before
  it, with their sources. They stand in the history of `docs/adr/`.
- The code read on 2026-12-09 at `88e393fc8`: the protocol crate's manifest, `src/lib.rs`,
  `src/client/` (`mod.rs`, `protocol.rs`, `connection.rs`, `http.rs`, `ws.rs`) and `src/server.rs`
  with `server/protocol.rs`. `client::protocol` named `tracing` for three lines, and one of its
  tests named the transport's `Backoff`. `server::protocol` named only the protocol crate and the
  standard library. The client's `Session`, `ReportSink` and `StopSignal` named no runtime.
- `crates.io`'s index, queried on 2026-12-09: no crate named `opamp-connect` or `opamp` was
  registered, so no registry user held a version of the protocol crate.
- The human's direction of 2026-12-09, a backlog entry until the record of that day carried it.
- The code read on `main` at `5b45d9a6d`: the protocol crate's `src/client/` (`mod.rs`,
  `backoff.rs`, `connection.rs`, `http.rs`, `ws.rs`), `src/server.rs` and `src/server/`
  (`listen.rs`, `pace.rs`), `endpoint.rs`, `frame.rs`, `websocket.rs` and `random.rs`, and the
  callers of the backoff in the Client's Supervisor and package downloads.
- [RFC 9110, section 10.2.3](https://www.rfc-editor.org/rfc/rfc9110#section-10.2.3), `Retry-After`:
  an HTTP header of the HTTP specification, not of OpAMP. Recalled, not read for this record.
- [RFC 6455](https://www.rfc-editor.org/rfc/rfc6455): the frames and control frames the pace floor
  reads are WebSocket's, not OpAMP's. OpAMP's own part is the header in front of each protobuf
  message, in `frame`. Recalled, not read for this record.
- The OpAMP specification asks a client for *"exponential backoff strategy with jitter"*, as
  `crates/hivevm-transport/src/client/backoff.rs` quotes it. The backoff serves that MUST from a
  crate below the protocol. Taken from the quote in the code, not checked against the specification.
- `crates.io`'s API, queried on 2026-12-07: `fleet-transport`, `fleet-net` and `fleet-conn` were not
  registered.
- `opamp-go` keeps its TLS in the application's `tls.Config`, not in the protocol module: the prior
  art of the abstraction this record does not choose.

## Consequences

- This record serves Q-8 of [`docs/SPECIFICATION.md`](../SPECIFICATION.md), and order in the
  project's own code, which the human asked for on 2026-12-09, with tests of the protocol that need
  no network.
- Positive: the protocol's state machines and their tests build on `prost`, `uuid` and `flate2`
  alone. A test of a reply's meaning starts no runtime.
- Positive: the compiler decides that the protocol does not reach for the network. A `use` of a
  driver in the core does not build.
- Positive: `hivevm-opamp` follows the Baseline and nothing else.
- Positive: the Supervisor's restarts and the package downloads take their backoff from a crate
  about connections. Nothing outside the protocol names `hivevm-opamp` for it.
- Positive: the `CONNECT` tunnel lands once, in a crate about opening connections, beside the
  bounded opening it extends.
- Positive: `hivevm-opamp-connect`'s `server` feature names no listener dependency: no
  `axum-server`, `socket2`, `rustls`, `ring` or `hivevm-tls`.
- Negative / trade-offs: the API of the protocol crate broke when its features went and its drivers
  moved to another crate. Nothing was published, so no registry user was broken
  ([DEV-crates-cut-by-concern §1](DEV-crates-cut-by-concern.md)). The Server, the Client, the fuzz
  targets and the interop tests changed their imports.
- Negative / trade-offs: the three log lines of `client::protocol` moved to the caller of `receive`,
  so `Received` grew by what they said.
- Negative / trade-offs: the build gets no measured gain. A change to `hivevm-transport` recompiles
  `hivevm-opamp-connect` and every end, and no longer `hivevm-opamp`.
- Negative / trade-offs: the paced upgrade and `Liveness` are stable API of `hivevm-transport`. A
  change to them is a breaking change of `hivevm-transport`, and of `hivevm-opamp-connect` with it.
- Negative / trade-offs: `hivevm-opamp-connect`'s `Connection` names `hivevm-tls`'s `ClientTls`, and
  `hivevm_opamp_connect::client::Connection::connect_websocket` returns `hivevm-transport`'s socket.
  So a breaking release of either is a breaking change of `hivevm-opamp-connect`.
- Negative / trade-offs: the WebSocket tests of the pace floors, the session cap and the drain run
  twice over: `hivevm-transport`'s suite holds them on the paced upgrade alone, and
  `hivevm-opamp-connect`'s holds them through the OpAMP endpoint.
- Negative / trade-offs: *transport* names two things in this workspace: OpAMP's two transports and
  the crate below them. A reader tells them apart by the crate.
- Negative / trade-offs: `tokio-tungstenite`'s socket and its `Connector` are part of the API of
  `hivevm-transport` and, through `connect_websocket`, of `hivevm-opamp-connect`. `axum-server` is
  not: the listener's `Handle` holds `axum_server::Handle` in a private field.
- Negative / trade-offs: the listener attaches the per-connection extensions with `Router::layer`,
  which rebuilds the route table once per accepted connection. It is unmeasured.
- Positive: step 2 of DEV-client-server-own-repositories §17 may move `rate` to `hivevm-transport`
  without a change of what the Server or a Gateway counts.
- Negative / trade-offs: `rate` becomes stable API of `hivevm-transport`. A change to it is a
  breaking change of `hivevm-transport`.
- Negative / trade-offs: the record is repeated in full to change one clause, so a reader compares
  it with DEV-shared-communication-libraries to see what changed.
- Follow-ups, by topic:
  - the move of `rate` and its tests, in step 2;
  - an abstraction of the TLS in `hivevm-opamp-connect` if a registry user asks for one;
  - traits over the transport and the clock if a user of another stack asks for them;
  - finer features if a user asks for one transport alone.

## Enforcement

The tests below carry `Verifies: DEV-shared-communication-libraries`, which moves to this record
with the supersession.

- [`scripts/check-rust.sh`](../../scripts/check-rust.sh) holds the links of clause 10:
  - It fails when `hivevm-opamp-connect` with `client,server` links `hivevm-pki`.
  - It still fails when the default build links `ml-dsa` or `libcrux-ml-kem`.
- [`scripts/check-rust.sh`](../../scripts/check-rust.sh) lints `hivevm-opamp`,
  `hivevm-opamp-connect`, `hivevm-transport`, `hivevm-tls` and `hivevm-pki` with each feature set
  clause 2 names. The `rust` job of
  [`.github/workflows/ci.yml`](../../.github/workflows/ci.yml) runs it.
- [`scripts/check-rust.sh`](../../scripts/check-rust.sh) fails when `hivevm-transport` built without
  a feature has a dependency (clause 11), so `rate` stays on the standard library. Its self-test
  [`scripts/test-check-rust.sh`](../../scripts/test-check-rust.sh) carries a case that shows it
  fails.
- `crates/hivevm-tls/src/lib.rs` holds clause 3:
  - `reads_a_certificate_and_a_key`, `a_file_holding_no_certificate_is_an_error` and
    `a_file_holding_no_key_is_an_error`, the PEM readers;
  - `reads_every_certificate_of_a_bundle_in_order` and
    `the_first_certificate_of_a_file_is_its_first_certificate_block`, the order of a bundle;
  - `the_key_of_an_identity_is_held_in_a_zeroizing_buffer`, which binds the field to
    `Zeroizing<Vec<u8>>` at compile time;
  - `the_provider_offers_tls_1_3_suites_alone`, the process-wide provider.
- `crates/hivevm-transport/tests/server_listen.rs` `a_client_offering_only_tls_1_2_is_refused` and
  `crates/hivevm-tls/src/client.rs` `no_tls_material_still_offers_tls_1_3_alone` hold the TLS 1.3
  floor (clauses 3 and 9).
- The tests of `rate`, which move with it in step 2, hold its buckets (clause 11):
  `a_bucket_starts_full_refills_continuously_and_holds_no_more_than_its_burst`,
  `a_full_table_forgets_the_bucket_used_least_recently` and
  `an_ipv6_peer_is_counted_by_its_64_and_a_mapped_one_as_ipv4`, today in
  `crates/hivevm-transport/src/rate.rs`. They carry this record's marker from the move on.
- `crates/hivevm-opamp-connect/tests/server_endpoint.rs` drives the endpoint over both transports
  (clause 4):
  - `a_plain_http_exchange_is_answered_by_the_handler`;
  - `plain_http_refusals_and_empty_replies_keep_their_shape`;
  - `the_body_rules_are_the_specifications`;
  - `a_refused_connection_gets_the_handlers_status_and_headers`;
  - `a_websocket_carries_replies_and_pushes`;
  - `an_oversized_websocket_message_is_closed_with_1009`;
  - `a_websocket_only_endpoint_on_any_path_serves_no_plain_http`.
- These tests hold the reading of the frames (clause 4):
  - `crates/hivevm-opamp-connect/tests/server_listen.rs`
    `a_message_kept_open_by_pings_between_its_fragments_closes_with_1008`;
  - `crates/hivevm-opamp-connect/tests/server_listen.rs` `a_websocket_that_only_pings_stays_open`;
  - `crates/hivevm-transport/src/server/pace.rs`
    `data_frames_carry_a_message_and_control_frames_do_not` and
    `pings_alone_put_no_message_in_flight`.

  The first two drive a WebSocket through `hivevm-opamp-connect`'s endpoint, so they are in its
  tests.
- These tests prove the bounds and the client-certificate rule of the listener (clauses 5 and 9):
  - `crates/hivevm-transport/tests/server_listen.rs`
    `a_connection_that_never_finishes_its_headers_is_hung_up_on`, the header-read bound;
  - `crates/fleet-server/tests/connection_setup.rs`
    `a_connection_that_never_finishes_its_headers_is_hung_up_on`, the same bound on the Server;
  - `crates/fleet-agent/tests/gateway_tls.rs`
    `a_downstream_connection_that_never_finishes_its_headers_is_hung_up_on`, on the Gateway;
  - `crates/fleet-agent/src/supervisor/endpoint.rs`
    `a_half_finished_upgrade_is_dropped_and_the_endpoint_keeps_serving`, on the Supervisor Endpoint;
  - `crates/hivevm-transport/tests/server_listen.rs`
    `a_required_client_certificate_refuses_the_handshake_without_one`, the required certificate;
  - `crates/hivevm-transport/tests/server_listen.rs`
    `an_optional_client_certificate_is_carried_into_the_request`, the optional certificate;
  - `crates/hivevm-transport/tests/server_listen.rs`
    `a_plaintext_listener_off_the_loopback_is_refused`, the loopback rule;
  - `crates/hivevm-opamp-connect/tests/server_listen.rs`
    `a_drain_cuts_a_stuck_websocket_session_at_its_deadline`, the bounded drain, which is in
    `hivevm-opamp-connect`'s tests because it drains a WebSocket session.
- `crates/hivevm-opamp/src/client/protocol.rs`, and `crates/hivevm-opamp-connect/src/client/ws.rs`
  and `http.rs`, keep the client-side MUSTs under test (clause 6). The tests of `protocol.rs` run
  without a runtime.
- `crates/hivevm-transport/src/client/backoff.rs` and `crates/hivevm-transport/src/client/ws.rs`
  hold the backoff, the bounded opening and `Silence`, and `crates/hivevm-transport/src/response.rs`
  holds the reading of a `Retry-After` (clause 11).
- `crates/hivevm-transport/tests/server_upgrade.rs` holds the paced upgrade (clauses 4 and 11):
  - `a_message_that_trickles_on_a_paced_upgrade_closes_with_1008`;
  - `a_peer_that_only_pings_on_a_paced_upgrade_stays_open`;
  - `a_drain_closes_a_session_of_a_paced_upgrade_by_its_deadline`;
  - `a_refusal_between_the_checks_and_the_answer_is_the_routes_and_starts_no_session`.
- These tests hold the client connection and its cleartext rule (clause 7):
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
  enrolment and per renewal (clause 8).
- The structural test `crates/fleet-protocol/tests/dependency_direction.rs` lists every module of
  every library crate. The application suites run on the code in `hivevm-opamp`,
  `hivevm-opamp-connect`, `hivevm-transport` and `hivevm-tls` (clauses 8 and 9).
- `crates/fleet-protocol/tests/dependency_direction.rs` holds clauses 1 and 12 with two tests:
  - `the_opamp_core_depends_on_prost_uuid_and_flate2_alone` reads `crates/hivevm-opamp/Cargo.toml`.
    It fails when its `[dependencies]` name another crate, or when it declares a feature.
  - `the_opamp_core_reads_no_clock_and_logs_nothing` reads the shipped code of `hivevm-opamp`. It
    fails on `Instant::now`, `SystemTime::now`, `tokio`, `tracing` or `std::net`.

**Not mechanically decidable:** review makes three judgements:

- whether a transport item means something to OpAMP and stays in `hivevm-opamp` or
  `hivevm-opamp-connect`, or is generic and belongs in `hivevm-transport` (clause 11 and
  [DEV-client-server-own-repositories §9](DEV-client-server-own-repositories.md));
- whether an item made public in `hivevm-transport` is fit to be its stable API, since no item there
  carries `#[doc(hidden)]` (clause 11);
- whether an item of `hivevm-opamp-connect` is protocol logic that belongs in the core, though it
  builds there (clause 12).

The tests of `dependency_direction.rs` decide what the core of `hivevm-opamp` names.

No check compares the `[features]` tables of `hivevm-opamp-connect`, `hivevm-transport` and
`hivevm-tls` with clauses 2, 10 and 11. Review compares them. `scripts/check-rust.sh` lints each
feature alone, so a missing dependency fails the lint.
