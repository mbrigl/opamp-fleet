# Ticket: every listener serves through `fleet-transport`'s listener and its pace floors

## What to build

`fleet-transport` takes `opamp`'s listener and pace modules behind its `server` feature, with the
one WebSocket configuration and the spread, as
[DEV-nine-crates-transport-apart §29](../../adr/DEV-nine-crates-transport-apart.md) lists them.
`post-quantum` turns on `fleet-tls`'s, so a listener still serves its ML-DSA identity. `opamp`'s
`server` feature names `fleet-transport` with `server` and drops `axum-server`, `socket2`,
`rustls`, `ring` and `fleet-tls`. The endpoint stays in `opamp` and reads, across the crate, the
items the record makes public: `Pace` with its fields, `WriteFloor` with its field, `Writes` with
`upgraded`, `Progress`, `FrameMeter`, `Messages` and `Sessions`, and `websocket_config`. It reads
`Pace`, `WriteFloor` and `Sessions` from the request extensions the listener inserts. Each of
these items carries `#[doc(hidden)]`, since it is public only for `opamp` until ticket 04
([DEV-nine-crates-transport-apart §29](../../adr/DEV-nine-crates-transport-apart.md)).
`opamp`'s WebSocket driver still opens its socket itself and uses the WebSocket configuration
too, so `fleet-transport`'s `client` feature holds `websocket`, with `tokio-tungstenite`, from
this ticket on. The Server's two planes, the Gateway's downstream endpoint and
the Supervisor Endpoint serve `opamp`'s router on the new listener.

The listener's integration tests split: a test that serves a plain router moves to
`fleet-transport`'s tests under its name, and a test that drives a WebSocket through `opamp`'s
endpoint stays. The pace module's unit tests move with it. The WebSocket configuration's test
splits as the spec allows. `opamp`'s spread stays only for its backoff, until ticket 03. On the
human's instruction of 2026-12-07, the commit that moves a file repoints the link targets of the
two ADRs that link it, and changes nothing else in them ([spec](spec.md), *The links that the move
breaks*). The architecture overview, `opamp`'s README
and the security hardening guide name the new paths.

## Acceptance criteria

- [ ] Given the workspace after this ticket, when the Rust check runs with and without
      `post-quantum`, then every test passes, none of them with a changed assertion, and the fuzz
      workspace compiles.
- [ ] Given a peer that never finishes its headers, never finishes the TLS handshake, or offers
      only TLS 1.2, when it connects to the Server, a Gateway or the Supervisor Endpoint, then it is
      hung up on or refused within the same bounds as before.
- [ ] Given a body, a WebSocket message or a write below the pace floor, when a listener serves
      it, then it is answered `408`, closed with `1008`, or its connection ends, as before.
- [ ] Given connections past a listener's cap or rate, when they arrive, then they get the same
      `503` with a spread `Retry-After`, or are closed on accept past the budget, as before.
- [ ] Given a listener with a required or an optional client CA, when a peer connects, then the
      handshake and the certificate carried into the request are as before; with `post-quantum`,
      a peer that names the ML-DSA CA gets the ML-DSA chain.
- [ ] Given `opamp`'s manifest, when its `server` feature is read, then the feature names
      neither `axum-server`, `socket2`, `rustls`, `ring` nor `fleet-tls`, and `opamp` has no
      listener module.
- [ ] Given `fleet-transport`'s shipped code, when the neutrality and edge tests read it, then
      they pass, and every item public only for `opamp` carries `#[doc(hidden)]`.
- [ ] Given the two accepted ADRs that link the listener, pace or WebSocket configuration module,
      when the documentation check runs, then it passes, with only their five link targets
      changed.
- [ ] Given the architecture overview, when the structural test's overview check runs, then every
      module of `fleet-transport` is named.

## Read first

- Touches (old paths, for the sensor): `crates/opamp/src/server/listen.rs`,
  `crates/opamp/src/server/pace.rs`, `crates/opamp/src/server.rs`,
  `crates/opamp/src/websocket.rs`, `crates/opamp/src/random.rs`, `crates/opamp/src/lib.rs`,
  `crates/opamp/Cargo.toml`, `crates/opamp/tests/server_listen.rs`,
  `crates/opamp/tests/server_endpoint.rs`, `crates/opamp/tests/client_connection.rs`,
  `crates/opamp/tests/ml_dsa_handshake.rs`, `crates/opamp/README.md`.
- Touches (new and callers): `crates/fleet-transport/src/server/`,
  `crates/fleet-transport/src/websocket.rs`, `crates/fleet-transport/src/random.rs`,
  `crates/fleet-transport/tests/server_listen.rs`, `crates/opamp/src/client/ws.rs` for the
  configuration, `crates/fleet-server/src/listen.rs`, `crates/fleet-server/src/tls.rs`,
  `crates/fleet-server/src/config.rs`, `crates/fleet-server/src/instance.rs`,
  `crates/fleet-server/src/transport.rs`, `crates/fleet-server/tests/`,
  `crates/fleet-agent/src/gateway/`, `crates/fleet-agent/src/supervisor/endpoint.rs`,
  `crates/fleet-agent/src/connection.rs`,
  `crates/fleet-agent/tests/`, `crates/fleet-tools/tests/pki_e2e.rs`,
  `crates/fleet-tools/tests/pki_ml_dsa_e2e.rs`, `crates/fleet-core/tests/dependency_direction.rs`,
  `scripts/check-rust.sh`, `docs/ARCHITECTURE.md`, `docs/HARDENING.md`, and the two ADRs of the
  spec's *The links that the move breaks*.
- The record: [DEV-nine-crates-transport-apart §5](../../adr/DEV-nine-crates-transport-apart.md),
  [DEV-nine-crates-transport-apart §6](../../adr/DEV-nine-crates-transport-apart.md),
  [DEV-nine-crates-transport-apart §10](../../adr/DEV-nine-crates-transport-apart.md),
  [DEV-nine-crates-transport-apart §13](../../adr/DEV-nine-crates-transport-apart.md),
  [DEV-nine-crates-transport-apart §20](../../adr/DEV-nine-crates-transport-apart.md),
  [DEV-nine-crates-transport-apart §28](../../adr/DEV-nine-crates-transport-apart.md) and
  [DEV-nine-crates-transport-apart §29](../../adr/DEV-nine-crates-transport-apart.md);
  [SEC-tls13-bounded-input-capped-waits](../../adr/SEC-tls13-bounded-input-capped-waits.md),
  [SEC-writes-held-to-pace-floor](../../adr/SEC-writes-held-to-pace-floor.md),
  [SEC-suites-prefer-256-bit-keys](../../adr/SEC-suites-prefer-256-bit-keys.md),
  [SEC-agent-plane-ml-dsa-chains](../../adr/SEC-agent-plane-ml-dsa-chains.md) and
  [CLT-gateway-bounds-answered-downstreams](../../adr/CLT-gateway-bounds-answered-downstreams.md),
  whose rules the moved code keeps;
  [DEV-timed-waits-need-reasons](../../adr/DEV-timed-waits-need-reasons.md) for the moved tests.
- Golden path: ticket 01 for the crate and its rules; the move of the TLS module in PR #279.
- Seam: the existing suites; `opamp`'s listener and endpoint integration tests, the Server's
  connection-setup tests, the Gateway's TLS tests and the Supervisor Endpoint's tests.

## Blocked by

- docs/plan/crate-split-transport/01-fleet-transport-takes-the-loopback-rule.md

## Mode

with the human — nothing runs unattended
([DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)),
and this ticket moves the bounds every listener of both ends rests on and widens items into a
published API. Stop: if an existing assertion would have to change, if the endpoint needs an item of
the listener the record does not make public, or if a dependency list of the record does not hold,
the session hands off with a note under `.scratch/`.
