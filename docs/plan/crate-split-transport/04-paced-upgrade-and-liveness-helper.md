# Ticket: `fleet-transport` offers a paced WebSocket upgrade and a liveness helper as its stable API

## What to build

The stable API of `fleet-transport` that
[DEV-nine-crates-transport-apart §29](../../adr/DEV-nine-crates-transport-apart.md) names. A
WebSocket server other than `opamp` takes the pace floors without restating them, and a WebSocket
client takes the ping and end bounds without writing the loop again.

- **The paced WebSocket upgrade.** It is the protocol-neutral part of `opamp`'s WebSocket session,
  behind `server`. It checks the upgrade request as RFC 6455 asks and answers it, and it takes the
  connection over through hyper. It reads `Pace`, `WriteFloor` and `Sessions` from the request
  extensions the listener inserts, and wraps the stream in the frame reader. It applies the
  WebSocket configuration, holds every message to the message floor and closes one below it with
  `1008`. It cuts a write below the write floor, closes the session when a drain reaches it, and
  reads what the peer still sends after a close. The application decides between the checks and
  the answer whether it accepts the connection, as `opamp`'s `Handler` does in `on_connecting`,
  and gets a socket that yields messages.
- **The liveness helper.** Behind `client`, it pings a WebSocket on which nothing arrived for the
  ping bound and ends it at the end bound, from `Silence`. It replaces the loop that `opamp`'s
  WebSocket driver and the Gateway's upstream pool each write
  ([API-silent-websocket-is-ended](../../adr/API-silent-websocket-is-ended.md)).

`opamp`'s endpoint builds its session on the paced upgrade and keeps the `Handler`, the framing,
the `1009` close, the order of handled messages and the outbound side. `opamp`'s WebSocket driver
and the Gateway's pool call the liveness helper. The items marked `#[doc(hidden)]` in tickets 02
and 03 lose the mark where they belong to the stable API, and lose their public visibility where
they do not. The WebSocket tests of the floors, the session cap and the drain keep passing
unchanged, and may move to `fleet-transport` under their names. The architecture overview and the
crate's README describe the two.

## Acceptance criteria

- [ ] Given a plain axum router with a route that upgrades through the paced upgrade, served on
      `fleet-transport`'s listener, when a peer trickles a message below the floor, then the
      session closes with `1008`; when it only pings, then it stays open; when a drain reaches it,
      then it closes by the drain's deadline.
- [ ] Given that route, when the application refuses the connection between the checks and the
      answer, then the peer gets the application's status and headers, and no session starts.
- [ ] Given a WebSocket client on the liveness helper, when the server sends nothing for the ping
      bound, then the helper pings; when nothing arrives by the end bound, then the connection
      ends; when only pongs arrive, then it stays open.
- [ ] Given the workspace after this ticket, when the Rust check runs with and without
      `post-quantum`, then every existing test passes with no changed assertion, the tests of
      `opamp`'s endpoint and WebSocket driver and of the Gateway's pool among them.
- [ ] Given the tree after this ticket, when it is searched, then the ping and end loop stands
      once, in `fleet-transport`, and no item of `fleet-transport` carries `#[doc(hidden)]`.
- [ ] Given `fleet-transport`'s shipped code, when the neutrality test reads it, then it names no
      item of `opamp`.

## Read first

- Touches: `crates/fleet-transport/src/server/`, `crates/fleet-transport/src/client/ws.rs`,
  `crates/fleet-transport/tests/`, `crates/fleet-transport/README.md`,
  `crates/opamp/src/server.rs`, `crates/opamp/src/client/ws.rs`,
  `crates/opamp/tests/server_listen.rs`, `crates/opamp/tests/server_endpoint.rs`,
  `crates/fleet-agent/src/gateway/pool.rs`, `crates/fleet-core/tests/dependency_direction.rs`,
  `docs/ARCHITECTURE.md`.
- The record: [DEV-nine-crates-transport-apart §5](../../adr/DEV-nine-crates-transport-apart.md),
  [DEV-nine-crates-transport-apart §27](../../adr/DEV-nine-crates-transport-apart.md) and
  [DEV-nine-crates-transport-apart §29](../../adr/DEV-nine-crates-transport-apart.md);
  [SEC-tls13-bounded-input-capped-waits §18](../../adr/SEC-tls13-bounded-input-capped-waits.md),
  [SEC-writes-held-to-pace-floor](../../adr/SEC-writes-held-to-pace-floor.md) and
  [API-silent-websocket-is-ended](../../adr/API-silent-websocket-is-ended.md), whose rules the new
  interfaces carry; [DEV-timed-waits-need-reasons](../../adr/DEV-timed-waits-need-reasons.md) for
  the new tests.
- Golden path: `upgrade` and `serve_socket` in `opamp`'s server module, and the select loops of
  `serve` in `opamp`'s WebSocket driver and of the Gateway's pool.
- Seam: the paced upgrade's and the helper's own tests in `fleet-transport`; `opamp`'s listener and
  endpoint integration tests; the WebSocket driver's silence tests; the Gateway's end-to-end tests.

## Blocked by

- docs/plan/crate-split-transport/03-fleet-transport-takes-the-backoff-and-the-connect.md

## Mode

with the human — nothing runs unattended
([DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)),
and this ticket designs the stable public API of a published crate. The human ordered on 2026-12-07
that it is worked after the HTTP proxy plan, though only ticket 03 blocks it. The session proposes
the shape of both interfaces to the human before it writes them. Stop: if `opamp`'s endpoint cannot
keep its `Handler` and its order of handled messages on the paced upgrade, if an existing assertion
would have to change, or if the two loops differ in a bound the helper cannot carry, the session
hands off with a note under `.scratch/`.
