# Ticket: The Server caps every wait, connection count and queue that a peer can grow

## What to build

On 2026-11-30 the human added a sentence to Q-2 of the
[specification](../../SPECIFICATION.md): "Every wait, connection count and queue that a peer can
grow is capped." The tests that cite Q-2 for it decide the Client's waits, `opamp`'s listener cap
and the Gateway's downstreams. Nobody has checked the Server side against the sentence.

This ticket reviews `crates/fleet-server` and the server side of `opamp`, in
`crates/opamp/src/server/`. It looks for each wait, connection count and queue that a peer can
grow without a cap. Places to look, among others:

- the send queue of each session;
- the pending enrolments, and the CSRs held back for their audit record;
- the buffers each connection holds while it reads a request or a message;
- a wait a peer names, such as a `Retry-After` or a heartbeat interval it reports;
- the rate state per host, per issuer and serial, and per peer address.

Each finding ends in one of two ways:

- a test proves a cap that already holds. The test carries `Verifies: Q-2` beside the marker of
  the record that decides the cap;
- or the finding becomes a ticket of its own under `docs/plan/revision-2026-11-30/`, when no cap
  holds or when the fix needs an ADR.

The review writes its list, one line per place with its result, into the hand-off.

## Acceptance criteria

- [ ] Given the review, when it ends, then each place it found is named in the hand-off with its
  cap and the test that proves it, or with the ticket it became.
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

## Blocked by

- None (can start immediately)

## Mode

unattended for the review: tests decide each cap, the tests add no behaviour, and a revert undoes
them. A cap test that fails is a finding, not a fix. With the human for any fix that needs an
ADR. Its stop: a place whose cap the session cannot prove or refute by a test hands off as a
ticket.
