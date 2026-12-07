# Ticket: the backoff, `Retry-After` and the bounded WebSocket connect come from `fleet-transport`

## What to build

`fleet-transport` takes, behind its `client` feature, `opamp`'s backoff, and from `opamp`'s
WebSocket driver the bounded opening of a WebSocket with its socket type, its connect error and the
bounds of `Silence` with `next`, as
[DEV-nine-crates-transport-apart §29](../../adr/DEV-nine-crates-transport-apart.md) lists them.
`retry_after_seconds` goes to the feature `response`, which adds `reqwest` alone and which `client`
turns on, as the map of
[DEV-nine-crates-transport-apart §28](../../adr/DEV-nine-crates-transport-apart.md) has it.
`opamp`'s copy of the spread goes. The WebSocket and plain-HTTP drivers stay in `opamp`, with what a
refusal, its `Retry-After` and an `Unavailable` mean to a session, and take the moved items from the
new crate. The opening takes neutral inputs: the endpoint, the headers of the upgrade request, the
connector, the message limit, the bound and the local address. `opamp`'s WebSocket settings, which
carry the heartbeat, stay in `opamp`, and the driver derives the bound from the heartbeat.
`Silence::of` and `Silence::WITHOUT_HEARTBEAT` become `opamp`'s `silence_of` and
`WITHOUT_HEARTBEAT`. These two signatures are the exceptions to the pure move that the record names.
`Backoff::at_least_a_step` and `Silence` carry `#[doc(hidden)]`, since they are public only for
`opamp` and the Gateway until ticket 04. The Gateway's upstream pool, the Supervisor's restarts of a
Managed Process and the package downloads name the new paths. The tests of the opening and of the
backoff move with them; the tests that drive a session stay in `opamp`. On the human's instruction
of 2026-12-07, the commit that moves the backoff module repoints its link target, and nothing else,
in [SEC-tls13-bounded-input-capped-waits](../../adr/SEC-tls13-bounded-input-capped-waits.md). The
architecture overview and `opamp`'s README name the new paths. After this ticket, the HTTP proxy
plan starts.

## Acceptance criteria

- [ ] Given the workspace after this ticket, when the Rust check runs with and without
      `post-quantum`, then every test passes, none of them with a changed assertion, and the fuzz
      workspace compiles.
- [ ] Given a connection that stood and was lost, a failed attempt, or a refusal naming a wait,
      when the Client reconnects, then it waits as before: drawn over the first window, the next
      step, or the named wait floored at the step and capped.
- [ ] Given an endpoint whose name does not resolve within the bound, or whose first address never
      answers, when the Client, its probe or the Gateway's pool opens a WebSocket, then the
      attempt fails or the next address follows within the bound, as before.
- [ ] Given a Server that sends nothing for a heartbeat interval, when the Client's WebSocket or
      the Gateway's pool waits, then it pings at half the interval and ends the connection at the
      interval, as before.
- [ ] Given a Managed Process that keeps failing, when the Supervisor restarts it, then the
      restarts follow the same backoff, now named from `fleet-transport`.
- [ ] Given the tree after this ticket, when it is searched, then the spread stands once, in
      `fleet-transport`, and `opamp` has no backoff module.
- [ ] Given the accepted ADR that links the backoff module, when the documentation check runs,
      then it passes, with only that link target changed.
- [ ] Given `fleet-transport`'s shipped code, when it is read, then `client::ws::open` names no
      item of `opamp`, and every item public only for `opamp` or the Gateway carries
      `#[doc(hidden)]`.
- [ ] Given the architecture overview, when the structural test's overview check runs, then every
      module of `fleet-transport` is named.

## Read first

- Touches (old paths, for the sensor): `crates/opamp/src/client/backoff.rs`,
  `crates/opamp/src/client/ws.rs`, `crates/opamp/src/client/http.rs`,
  `crates/opamp/src/client/mod.rs`, `crates/opamp/src/client/connection.rs`,
  `crates/opamp/src/random.rs`, `crates/opamp/Cargo.toml`, `crates/opamp/README.md`.
- Touches (new and callers): `crates/fleet-transport/src/client/`,
  `crates/fleet-transport/src/random.rs`, `crates/opamp/tests/client_connection.rs`,
  `crates/fleet-agent/src/gateway/pool.rs`, `crates/fleet-agent/src/supervisor/process.rs`,
  `crates/fleet-agent/src/packages.rs`, `crates/fleet-server/tests/stateless_instance.rs`,
  `crates/fleet-server/tests/g20.rs`,
  `crates/fleet-core/tests/dependency_direction.rs`, `docs/ARCHITECTURE.md`, and
  [SEC-tls13-bounded-input-capped-waits](../../adr/SEC-tls13-bounded-input-capped-waits.md) for
  its link.
- The record: [DEV-nine-crates-transport-apart §7](../../adr/DEV-nine-crates-transport-apart.md),
  [DEV-nine-crates-transport-apart §8](../../adr/DEV-nine-crates-transport-apart.md),
  [DEV-nine-crates-transport-apart §28](../../adr/DEV-nine-crates-transport-apart.md) and
  [DEV-nine-crates-transport-apart §29](../../adr/DEV-nine-crates-transport-apart.md);
  [SEC-tls13-bounded-input-capped-waits §4](../../adr/SEC-tls13-bounded-input-capped-waits.md),
  [API-silent-websocket-is-ended](../../adr/API-silent-websocket-is-ended.md),
  [CLT-agent-and-gateway-measures](../../adr/CLT-agent-and-gateway-measures.md) and
  [SRV-instance-opens-chosen-planes](../../adr/SRV-instance-opens-chosen-planes.md), whose rules
  the moved and the remaining driver code keep;
  [CLT-proxy-tunnel-in-fleet-transport §9](../../adr/CLT-proxy-tunnel-in-fleet-transport.md),
  whose tunnel the moved opening will carry.
- Golden path: ticket 02 for a module that moves while its caller stays.
- Seam: the WebSocket driver's unit tests, the backoff's unit tests, `opamp`'s client-connection
  tests, the Gateway's end-to-end tests, and the Supervisor's process tests.

## Blocked by

- docs/plan/crate-split-transport/02-fleet-transport-takes-the-listener.md

## Mode

with the human — nothing runs unattended
([DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)),
and this ticket moves the reconnect and silence bounds every Client rests on. Stop: if an existing
assertion would have to change, or if the opening cannot leave the driver with the neutral inputs
the record names, the session hands off with a note under `.scratch/`.
