# CLT-gateway-bounds-answered-downstreams: A Gateway caps its downstream connections, bounds those it answers past the cap, and disconnects a peer that cannot keep up

- **Status:** 🟢 accepted
- **Date:** 2026-11-30
- **Deciders:** Markus Brigl
- **Applies to:** the downstream accept path in `crates/fleet-agent/src/gateway/mod.rs`, the serving of a connection past the cap in `crates/hivevm-transport/src/server/listen.rs`, the hand-over of a Server message to a downstream peer in `crates/fleet-agent/src/gateway/registry.rs` and `crates/fleet-agent/src/gateway/pool.rs`, the `[gateway] max_connections` key and its check in `crates/fleet-agent/src/config/mod.rs`, the Gateway's refusal measure in `crates/fleet-agent/src/observability/telemetry.rs`, and every document that lists the `[gateway]` keys or the Gateway's refusal reasons

## Context

A Gateway carries the Agents of a site over a few upstream connections
([CLT-modes-and-gateway](CLT-modes-and-gateway.md)). G-15 asks it to scale connections. Q-2 asks
that every wait, connection count and queue a peer can grow be capped. Two paths of a Gateway need
such a bound:

- **The number of downstream connections.** [CLT-modes-and-gateway §4](CLT-modes-and-gateway.md)
  bounds the Agents one connection carries (`max_carried_agents`), not how many connections the
  Gateway holds.
  [SEC-tls13-bounded-input-capped-waits §19](SEC-tls13-bounded-input-capped-waits.md) caps the
  Server's planes and leaves a cap on the Gateway endpoint out of its scope. Every peer
  needs a certificate from the Gateway's client CA or bootstrap CA, so a stranger cannot open many.
  A misbehaving member host can: a crash loop of a downstream Client, or a script that opens
  connections and never closes them. Each holds a descriptor, a TLS session and its buffers. When
  the descriptors run out, the Gateway accepts nothing, and every host behind it loses the fleet.
- **The hand-over of a Server message.** The reader of an upstream connection decodes each
  message and hands it to the downstream peer it is for. That peer's queue holds 64 messages. A
  hand-over that waits for room stops the reader, and the upstream connection carries many
  Agents. One peer that reads slowly would stall the messages of every Agent on that connection.

A connection past the cap that is answered still costs something until it closes:

- a TLS handshake of up to 10 seconds, then a wait of up to 30 seconds for its first request;
- with no rate of new connections on the Gateway, nothing else bounds how many such connections
  are open at once.

ALPN does not keep HTTP/2 out of an answered connection. axum-server 0.9.2 serves a connection
with `serve_connection_with_upgrades` unless a version is set, and the auto builder of hyper-util
detects the HTTP/2 preface whatever ALPN chose. A peer that sends the preface therefore gets
HTTP/2, where `Connection: close` has no effect and the connection can stay open. This was read in
the library source, not reproduced.

A downstream peer whose connection ends reconnects with the backoff of
[SEC-tls13-bounded-input-capped-waits §4](SEC-tls13-bounded-input-capped-waits.md) and sends a
full status report. Neither end keys state on a connection
([CLT-modes-and-gateway §3](CLT-modes-and-gateway.md)). So ending a connection loses nothing the
next one does not restore.

The human chose a default of 10 000 connections, as the Server's Agent plane has, and to
disconnect a slow peer rather than drop its message. The human also chose a fixed budget for the
connections answered past the cap, held from accept, and HTTP/1.1 alone with one answer on each.

## Decision

We will cap a Gateway's downstream connections, answer a bounded few past the cap, and disconnect
a downstream peer whose queue is full.

1. **`[gateway] max_connections` caps the downstream connections.**
   - The default is 10 000.
   - The Client must refuse `0` when it loads its configuration.
   - The Gateway counts a connection from its accept until it closes.
2. **A connection past the cap is answered and closed, within the budget of clause 5.**
   - The Gateway must answer a WebSocket upgrade or a plain HTTP request past the cap with `503`.
   - The answer must carry a `Retry-After` of whole seconds drawn uniformly from 1 to 30.
   - The Gateway then closes that connection, as clause 6 states.
   - The connections already open keep working.
3. **The hand-over of a Server message never waits.**
   - The Gateway must hand a message to a downstream peer's queue without waiting for room.
   - When the queue is full, the Gateway must end that peer's connection and drop the message.
   - The reader of the upstream connection then goes on with its next message.
   - A reply to a plain HTTP exchange is handed over as today, since its slot holds one reply.
4. **Each refusal is logged and counted.**
   - The Gateway logs a warning that names the peer's host, and the Agent where one is known.
   - It counts the refusal in `opamp_fleet.gateway.refusals`
     ([CLT-agent-and-gateway-measures §18](CLT-agent-and-gateway-measures.md)).
   - `refusal.reason` gains two values: `connection_cap` for clause 2 and `slow_reader` for
     clause 3.
5. **The answered connections have a budget of their own.**
   - The Gateway must answer at most 64 connections past the cap at once.
   - The budget is a named constant, not a configuration key.
   - An answered connection holds its place in the budget from its accept until it closes. The
     TLS handshake and the wait for the first request count.
   - The Gateway must close a connection that finds the budget full right after its accept, before
     the TLS handshake. It sends that connection no answer.
   - The Gateway logs and counts that refusal as clause 4 states, with the reason
     `connection_cap`. The warning names the peer's address, since no certificate is known yet.
6. **An answered connection is served HTTP/1.1 alone, and answered once.**
   - The Gateway must serve an answered connection with HTTP/1.1 alone, whatever ALPN chose and
     whatever the peer sends.
   - A peer that sends the HTTP/2 preface on it gets no HTTP/2. The Gateway closes the connection
     without an answer.
   - The Gateway must close an answered connection after its one `503`, whatever the request asked
     for.

**Out of scope:**

- a cap per downstream host, which
  [CLT-gateway-rate-limits-hosts](CLT-gateway-rate-limits-hosts.md) bounds by rate;
- the queue's length of 64 messages;
- a bound of its own on the Gateway's send of an upstream message, left open on purpose:
  - The send waits only while the endpoint upstream reads nothing of the connection.
  - `hivevm-opamp-connect`'s endpoint stops reading only while eight messages or the message limit
    wait, or while it sends ([API-silent-websocket-is-ended §7](API-silent-websocket-is-ended.md)).
  - A handling that stalls sends nothing and answers no ping. The silence bound of
    [API-silent-websocket-is-ended §2](API-silent-websocket-is-ended.md) then ends the connection.
  - A handling that goes on sends its replies and reads again. The send then waits on the
    Server's own pace.
  - While the endpoint sends, the Gateway reads on (clause 3). The write floor of
    [SEC-writes-held-to-pace-floor §1](SEC-writes-held-to-pace-floor.md) bounds that send.
  - A deadline on the send would refuse a large message on a slow link, the reason
    SEC-writes-held-to-pace-floor gives against one;
- the Supervisor Endpoint, which carries the Supervisors of one host;
- the connections the Server answers past its rate of new connections, which
  [SEC-tls13-bounded-input-capped-waits §4](SEC-tls13-bounded-input-capped-waits.md) governs.

## Latitude

None.

## Alternatives considered

- **Closing every connection past the cap on accept, before the TLS handshake, without an
  answer,** as the Server does
  ([SEC-tls13-bounded-input-capped-waits §19](SEC-tls13-bounded-input-capped-waits.md)). It
  saves the handshake and needs no budget. The refused peers lose the `Retry-After` hint and
  come back on their backoff ladder, together after a Gateway restart. The human rejected it for
  that reason. Clause 5 keeps it only for the connections past the budget.
- **Answered connections without a bound of their own.** A script that opens connections holds
  descriptors and handshakes the cap was meant to bound.
- **A budget as a configuration key.** No installation needs another value yet. The HTTP bounds
  of [SEC-tls13-bounded-input-capped-waits §18](SEC-tls13-bounded-input-capped-waits.md) are named
  constants for the same reason. A key is added when a site needs one.
- **A budget that grows with `max_connections`.** The budget bounds a burst of refusals, not the
  size of the site. A fixed number is simpler to reason about and to test.
- **A rate of new connections on the Gateway.** It bounds how fast connections arrive, not how
  many stay open. An answered connection that speaks HTTP/2 would still stay.
- **HTTP/2 kept out by ALPN alone.** The library serves HTTP/2 to a peer that sends the preface,
  whatever ALPN chose.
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

- [SEC-tls13-bounded-input-capped-waits §4](SEC-tls13-bounded-input-capped-waits.md), the spread
  `Retry-After` and HTTP/1.1 alone past the rate;
  [SEC-tls13-bounded-input-capped-waits §19](SEC-tls13-bounded-input-capped-waits.md), the
  Server's cap closed on accept.
- [API-silent-websocket-is-ended](API-silent-websocket-is-ended.md), the bound on a blocked send,
  which clause 3 settles for the Gateway.
- axum-server 0.9.2, `src/server.rs`: `serve_connection_with_upgrades` when no HTTP version is
  set.
- hyper-util 0.1.21, `src/server/conn/auto/mod.rs`: the auto builder reads the HTTP/2 preface to
  choose the version.
- Tokio, `mpsc::Sender::try_send`, which hands over without waiting and names a full queue:
  <https://docs.rs/tokio/latest/tokio/sync/mpsc/struct.Sender.html#method.try_send>.
- OpAMP specification, the full status report after a reconnect:
  <https://opentelemetry.io/docs/specs/opamp/>.

## Consequences

- Positive: one host behind a Gateway can neither exhaust its descriptors nor stall the other
  Agents on an upstream connection. The Gateway holds at most `max_connections` plus 64
  downstream connections.
- Positive: a burst of peers past the cap still learns when to come back, up to the budget.
- Negative / trade-offs: a peer that is slow for a moment, under a burst of offers, is
  disconnected and reconnects. That costs a handshake and a full report. A site larger than
  10 000 connections behind one Gateway raises the key together with the process's descriptor
  limit.
- Negative / trade-offs: a flood past the budget writes one warning per connection, as clause 4
  states for every refusal.
- Follow-ups: a cap per downstream host, if a real site needs one beside the rate limit. Whether
  the Server's connections past its rate meet the same HTTP/2 preface.

## Enforcement

These tests carry `Verifies: CLT-gateway-bounds-answered-downstreams`. Those marked Q-2 also carry
`Verifies: Q-2`.

- [`crates/fleet-agent/tests/gateway_tls.rs`](../../crates/fleet-agent/tests/gateway_tls.rs),
  against a running Gateway over mutual TLS:
  - `a_connection_past_the_cap_is_answered_503_with_a_spread_retry_after` (clauses 1, 2, 4; Q-2);
  - `a_closed_connection_makes_room_for_a_new_one` (clause 1; Q-2);
  - `an_answered_connection_holds_its_place_until_it_closes` (clause 5; Q-2). Peers past the cap
    stall before the handshake and fill the budget.
  - `a_connection_past_the_budget_is_closed_before_the_handshake` (clauses 4, 5; Q-2);
  - `an_answered_connection_that_sends_the_http2_preface_is_closed` (clause 6);
  - `an_answered_connection_is_closed_after_its_one_answer` (clause 6). The peer sends a second
    request with keep-alive on the same connection.
- [`crates/fleet-agent/src/gateway/mod.rs`](../../crates/fleet-agent/src/gateway/mod.rs):
  `a_slow_downstream_is_disconnected_and_the_others_keep_receiving` (clauses 3, 4; Q-2). Two
  Agents share one upstream connection. One downstream peer reads nothing. The other keeps
  receiving while the first one's queue fills, and the first one's connection ends.
-
  [`crates/hivevm-opamp-connect/tests/server_endpoint.rs`](../../crates/hivevm-opamp-connect/tests/server_endpoint.rs):
  `a_send_blocked_on_a_peer_that_reads_nothing_ends_when_the_connection_is_cut` (clause 3; Q-2).
  The endpoint's session is blocked in a send to a peer that reads nothing. Its outbound side cuts
  it, and the session closes.
-
  [`crates/hivevm-transport/tests/server_listen.rs`](../../crates/hivevm-transport/tests/server_listen.rs):
  `a_plain_listener_answers_past_its_cap_over_http1_within_its_budget` (clauses 5, 6; Q-2). The
  listener the Gateway is served with answers past its cap over HTTP/1.1 alone, and at most the
  budget at once.
- [`crates/fleet-agent/src/config/mod.rs`](../../crates/fleet-agent/src/config/mod.rs):
  `a_gateway_max_connections_of_zero_is_refused` (clause 1).
