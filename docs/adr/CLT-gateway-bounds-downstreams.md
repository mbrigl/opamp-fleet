# CLT-gateway-bounds-downstreams: A Gateway caps its downstream connections and disconnects a peer that cannot keep up

- **Status:** ⚪ superseded by CLT-gateway-bounds-answered-downstreams
- **Date:** 2026-11-29
- **Deciders:** Markus Brigl
- **Applies to:** the downstream accept path in `crates/fleet-agent/src/gateway/mod.rs`, the hand-over of a Server message to a downstream peer in `crates/fleet-agent/src/gateway/registry.rs` and `crates/fleet-agent/src/gateway/pool.rs`, the `[gateway] max_connections` key and its check in `crates/fleet-agent/src/config.rs`, the Gateway's refusal measure in `crates/fleet-agent/src/telemetry.rs`, and every document that lists the `[gateway]` keys or the Gateway's refusal reasons

## Context

A Gateway carries the Agents of a site over a few upstream connections
([CLT-modes-and-gateway](CLT-modes-and-gateway.md)). G-15 asks it to scale connections. Two of
its paths have no bound today:

- **The number of downstream connections.**
  [CLT-modes-and-gateway §4](CLT-modes-and-gateway.md) bounds the Agents one connection carries
  (`max_carried_agents`). Nothing bounds how many connections the Gateway holds.
  [SEC-tls13-bounded-input-chosen-planes](SEC-tls13-bounded-input-chosen-planes.md) caps the
  Server's planes (clause 19) and leaves a cap on the Gateway endpoint out of its scope. Every
  peer needs a certificate from the Gateway's client CA or bootstrap CA, so a stranger cannot
  open many. A misbehaving member host can: a crash loop of a downstream Client, or a script
  that opens connections and never closes them. Each holds a descriptor, a TLS session and its
  buffers. When the descriptors run out, the Gateway accepts nothing, and every host behind it
  loses the fleet.
- **The hand-over of a Server message.** The reader of an upstream connection decodes each
  message and hands it to the downstream peer it is for. That peer's queue holds 64 messages.
  When it is full, the hand-over waits for room. The reader reads nothing else meanwhile, and
  the upstream connection carries many Agents. One peer that reads slowly stalls the messages of
  every Agent on that connection.
  [API-silent-websocket-is-ended](API-silent-websocket-is-ended.md) names this as a follow-up.

A downstream peer whose connection ends reconnects with the backoff of
[SEC-tls13-bounded-input-chosen-planes §4](SEC-tls13-bounded-input-chosen-planes.md) and sends a
full status report. Neither end keys state on a connection
([CLT-modes-and-gateway §3](CLT-modes-and-gateway.md)). So ending a connection loses nothing the
next one does not restore.

The human chose a default of 10 000 connections, as the Server's Agent plane has, and to
disconnect a slow peer rather than drop its message.

## Decision

We will cap a Gateway's downstream connections, and disconnect a downstream peer whose queue is
full.

1. **`[gateway] max_connections` caps the downstream connections.**
   - The default is 10 000.
   - The Client must refuse `0` when it loads its configuration.
   - The Gateway counts a connection from its accept until it closes.
2. **A connection past the cap is answered and closed.**
   - The Gateway must answer a WebSocket upgrade or a plain HTTP request past the cap with `503`.
   - The answer must carry a `Retry-After` of whole seconds drawn uniformly from 1 to 30.
   - The Gateway then closes that connection.
   - The connections already open keep working.
3. **The hand-over of a Server message never waits.**
   - The Gateway must hand a message to a downstream peer's queue without waiting for room.
   - When the queue is full, the Gateway must end that peer's connection and drop the message.
   - The reader of the upstream connection then goes on with its next message.
   - A reply to a plain HTTP exchange is handed over as today, since its slot holds one reply.
4. **Each refusal is logged and counted.**
   - The Gateway logs a warning that names the peer's host, and the Agent where one is known.
   - It counts the refusal in `opamp_fleet.gateway.refusals`
     ([CLT-gateway-and-download-measures](CLT-gateway-and-download-measures.md)).
   - `refusal.reason` gains two values: `connection_cap` for clause 2 and `slow_reader` for
     clause 3.

**Out of scope:**

- a cap per downstream host, which
  [CLT-gateway-rate-limits-hosts](CLT-gateway-rate-limits-hosts.md) bounds by rate;
- the queue's length of 64 messages;
- a bound on the send of an upstream message, which
  [API-silent-websocket-is-ended](API-silent-websocket-is-ended.md) leaves open;
- the Supervisor Endpoint, which carries the Supervisors of one host.

## Latitude

None.

## Alternatives considered

- **Closing a connection past the cap on accept, before the TLS handshake,** as the Server does
  ([SEC-tls13-bounded-input-chosen-planes §19](SEC-tls13-bounded-input-chosen-planes.md)). It
  saves the handshake. The refused peers then come back on their backoff ladder, together after
  a Gateway restart. A spread `Retry-After` spreads them, as the Server does past its rate of new
  connections (clause 4 there). The handshake is the price of that answer.
- **No default cap, set only by the operator.** It changes nothing for an operator who never
  reads the key, and the failure stays where it is.
- **Dropping the message for a slow peer and keeping its connection.** The peer stays connected
  and misses a message. A missed remote configuration or package offer then waits for the next
  full snapshot, and nothing tells the peer. Ending the connection makes it reconnect and report
  in full, and the Server sends it what it is owed.
- **A larger queue.** It moves the stall later and multiplies the memory per peer by the fleet.
- **A timeout on the hand-over.** It still stalls every Agent on the connection for the timeout,
  once per message.
- **Doing nothing.** One runaway or slow host behind a Gateway can cut a site off from the fleet.

## Sources / Prior art

- [SEC-tls13-bounded-input-chosen-planes §4](SEC-tls13-bounded-input-chosen-planes.md), the spread
  `Retry-After`;
  [SEC-tls13-bounded-input-chosen-planes §19](SEC-tls13-bounded-input-chosen-planes.md), the
  Server's cap; and its follow-up on the Gateway's cap.
- [API-silent-websocket-is-ended](API-silent-websocket-is-ended.md), its follow-up on `deliver`.
- Tokio, `mpsc::Sender::try_send`, which hands over without waiting and names a full queue:
  <https://docs.rs/tokio/latest/tokio/sync/mpsc/struct.Sender.html#method.try_send>.
- OpAMP specification, the full status report after a reconnect:
  <https://opentelemetry.io/docs/specs/opamp/>.

## Consequences

- Positive: one host behind a Gateway can neither exhaust its descriptors nor stall the other
  Agents on an upstream connection.
- Negative / trade-offs: a peer that is slow for a moment, under a burst of offers, is
  disconnected and reconnects. That costs a handshake and a full report. A site larger than
  10 000 connections behind one Gateway raises the key together with the process's descriptor
  limit.
- Follow-ups: a cap per downstream host, if a real site needs one beside the rate limit.

## Enforcement

These tests will carry `Verifies: CLT-gateway-bounds-downstreams`:

- [`crates/fleet-agent/tests/gateway_tls.rs`](../../crates/fleet-agent/tests/gateway_tls.rs),
  against a running Gateway over mutual TLS:
  - `a_connection_past_the_cap_is_answered_503_with_a_spread_retry_after` (clauses 1, 2, 4);
  - `a_closed_connection_makes_room_for_a_new_one` (clause 1).
- [`crates/fleet-agent/src/gateway/mod.rs`](../../crates/fleet-agent/src/gateway/mod.rs):
  `a_slow_downstream_is_disconnected_and_the_others_keep_receiving` (clauses 3, 4). Two Agents
  share one upstream connection. One downstream peer reads nothing. The other keeps receiving
  while the first one's queue fills, and the first one's connection ends.
- [`crates/opamp/tests/server_endpoint.rs`](../../crates/opamp/tests/server_endpoint.rs):
  `a_send_blocked_on_a_peer_that_reads_nothing_ends_when_the_connection_is_cut` (clause 3). The
  endpoint's session is blocked in a send to a peer that reads nothing. Its outbound side cuts
  it, and the session closes.
- [`crates/fleet-agent/src/config.rs`](../../crates/fleet-agent/src/config.rs):
  `a_gateway_max_connections_of_zero_is_refused` (clause 1).
