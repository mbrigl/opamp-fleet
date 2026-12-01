# Ticket: A WebSocket send to a peer that reads nothing is bounded on the Server

## What to build

Ticket 16 reviewed the Server for what a peer grows without a cap. Its review found a wait that
nothing ends: a send on a Server's WebSocket to a peer that reads nothing.

A WebSocket peer may send reports and read nothing. Its TCP receive window fills. After that,
each send of the session loop in [`server.rs`](../../../crates/opamp/src/server.rs) waits for as
long as the connection stays open:

- `send_framed`, which sends each reply and each push;
- the close frames: `1001` at a shutdown, `1008` for a message below its pace, `1009` for a
  message past the limit, and the close of an ended outbound side.

`Outbound::cut` exists to end such a send from outside. The Gateway uses it
([CLT-gateway-bounds-answered-downstreams](../../adr/CLT-gateway-bounds-answered-downstreams.md)).
The Server's `Session` in [`transport.rs`](../../../crates/fleet-server/src/transport.rs) does not
implement it, so its cut never comes. Most close frames do not race a cut at all.

While a send waits, the session loop polls nothing else. These stall with it:

- the pace check of
  [SEC-tls13-bounded-input-capped-waits §18](../../adr/SEC-tls13-bounded-input-capped-waits.md);
- the `Guard`, which ends a session whose certificate is revoked or expires
  ([SEC-admission-by-client-certificate §32](../../adr/SEC-admission-by-client-certificate.md),
  [SEC-admission-by-client-certificate §33](../../adr/SEC-admission-by-client-certificate.md)).
  It runs only inside `next_push`;
- `next_closing`, which tells the session that the listener is shutting down. Only the deadline of
  a shutdown ends such a session.

The peer keeps its place of the connection cap and stays counted as connected. A revoked
certificate's session is never ended.

[API-silent-websocket-is-ended](../../adr/API-silent-websocket-is-ended.md) leaves a bound on a
blocked send open as a follow-up. This ticket settles that follow-up for the Server's side.
CLT-gateway-bounds-answered-downstreams settled it for the Gateway.

The fix needs a decision no ADR holds. The human chooses among, for example:

- a deadline on every send of the session loop, the close frames included;
- the Server's `Session` implementing `Outbound::cut`, driven by a timer, by its `Guard`, or by
  both. Every send, the close frames included, then races the cut.

## Acceptance criteria

- [ ] Given a WebSocket peer that sends reports and reads nothing, when the bound the human chose
  passes, then the Server ends the session and its place of the connection cap is free again.
- [ ] Given such a session, when its certificate is revoked, then the Server ends it within the
  same bound.
- [ ] Given a close frame the peer does not read, when the bound passes, then the session ends.
- [ ] Given those bounds, when `scripts/check-traceability.sh` runs, then a test cites Q-2 for
  them, beside the marker of the ADR that decides them.

## Read first

- Touches: `crates/opamp/src/server.rs`, `crates/fleet-server/src/transport.rs`,
  `crates/fleet-server/src/agent_cases.rs`, their tests
- [`docs/SPECIFICATION.md`](../../SPECIFICATION.md), "Quality Goals", Q-2.
- ADRs: API-silent-websocket-is-ended, CLT-gateway-bounds-answered-downstreams,
  SEC-tls13-bounded-input-capped-waits, SEC-admission-by-client-certificate.
- The proposed record that decides the bound:
  [SEC-writes-held-to-pace-floor](../../adr/SEC-writes-held-to-pace-floor.md).

## Blocked by

- None (can start immediately)

## Mode

with the human: the bound settles an ADR's follow-up, and an ADR records it before any code
changes.
