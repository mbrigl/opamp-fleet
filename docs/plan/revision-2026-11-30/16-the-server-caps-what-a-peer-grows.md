# Ticket: Review the Server for what a peer grows without a cap

## What to build

On 2026-11-30 the human added a sentence to Q-2 of the
[specification](../../SPECIFICATION.md): "Every wait, connection count and queue that a peer can
grow is capped." Tests cite Q-2 for it on the Client's waits, on the connection cap of `opamp`'s
listener and on the Gateway's downstreams. Other server-side tests already decide a cap but do not
cite Q-2. No review has yet walked the server side for the places that no test decides.

This ticket reviews `crates/fleet-server/src/` and `crates/opamp/src/server/`. It first marks
the known starting set: these tests decide a cap a peer grows and gain `Q-2` beside their marker.

- `a_connection_that_never_finishes_its_headers_is_hung_up_on` in
  `crates/fleet-server/tests/connection_setup.rs`;
- in `crates/opamp/tests/server_listen.rs`:
  - `a_peer_silent_before_its_first_request_is_hung_up_on`;
  - `a_body_that_trickles_is_answered_408`;
  - `a_websocket_message_that_trickles_closes_with_1008`;
- in `crates/fleet-server/src/agent_rate.rs`:
  - `a_full_table_evicts_the_bucket_used_least_recently`;
  - `both_tables_are_bounded`.

The review then covers a finite set of files. One search, run from the repository root, lists
them, 59 files on 2026-12-01:

```sh
grep -rlE 'mpsc::|broadcast::|unbounded|VecDeque|HashMap<|BTreeMap<|HashSet<|spawn\(|timeout\(|sleep\(|interval\(' \
  crates/fleet-server/src crates/opamp/src/server
```

In each file the review reads the hits outside `#[cfg(test)]` code. They are the channels and
queues, the tables, the tasks spawned per connection or per message, and the waits.

A hit that a peer cannot grow, such as a constant or a table keyed by the operator's
configuration, is listed as such with its reason. Places to weigh with care, among the hits:

- the send queue of each session;
- the pending enrolments, and the CSRs held back for their audit record;
- the buffers each connection holds while it reads a request or a message;
- a wait whose length comes from what a peer sends;
- the rate state per host, per issuer and serial, and per peer address.

Each place a peer can grow ends in one of two ways:

- a test proves a cap that already holds. The test carries `Verifies: Q-2` beside the marker of
  the record that decides the cap;
- or the place becomes a ticket of its own under `docs/plan/revision-2026-11-30/`, when no cap
  holds or when the fix needs an ADR.

The review writes its list, one line per file with its places and their results, into the
hand-off.

## Acceptance criteria

- [ ] Given the six tests above, when the review starts, then each carries `Q-2` beside its
  marker.
- [ ] Given the search, when the review ends, then each file it lists is named in the hand-off.
  Each place a peer grows in it carries its cap and the test that proves it, or the ticket it
  became. A file the review did not reach is named as not reviewed.
- [ ] Given a cap that holds, when `scripts/check-traceability.sh` runs, then a test cites Q-2 for
  it.
- [ ] Given a place without a cap, when the review ends, then a ticket of its own names it, and
  no code of this ticket changes it.

## Read first

- Touches: `crates/fleet-server/src/`, `crates/opamp/src/server/`, and their tests
- [`docs/SPECIFICATION.md`](../../SPECIFICATION.md), "Quality Goals", Q-2.
- ADRs: SEC-tls13-bounded-input-capped-waits, CLT-gateway-bounds-answered-downstreams,
  API-silent-websocket-is-ended,
  [SEC-admission-by-client-certificate §19](../../adr/SEC-admission-by-client-certificate.md),
  SEC-bootstrap-certificates-and-enrolment.
- The tests that cite Q-2 already: `grep -rn "Verifies:.*Q-2" crates`.
- Ticket 12 restates every record whose tests carry `Verifies: Q-2`, so it needs no edit here.

## Blocked by

- None (can start immediately)

## Mode

unattended for the review: tests decide each cap, the tests add no behaviour, and a revert undoes
them. A cap test that fails is a finding, not a fix. With the human for any fix that needs an
ADR. Its stops:

- a place whose cap two attempts at a test neither prove nor refute becomes a ticket;
- the session hands off with its list once every file the search lists is worked through;
- it hands off after 40 places with a result, or after four hours. The list then names the files
  not yet reviewed, and a follow-up ticket takes them.
