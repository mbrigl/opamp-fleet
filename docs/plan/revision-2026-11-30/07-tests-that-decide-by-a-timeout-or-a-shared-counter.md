# Ticket: Tests that decide by a timeout or by a shared counter decide by an event

## What to build

Four tests of `client-bounds` infer a state from a time, or assert on a counter that other tests
raise. They offend the conventions "A test waits for its event, never for a time" and "A test
fails where what it decides is gone". The evidence:

- `a_send_blocked_on_a_peer_that_reads_nothing_ends_when_the_connection_is_cut` in
  `crates/opamp/tests/server_endpoint.rs` takes a 2 s timeout of `pusher.send` for "the send is
  blocked". On a stalled runner the cut lands while the session is idle, and the test fails
  (network review, note 13; not taken up).
- `a_slow_downstream_is_disconnected_and_the_others_keep_receiving` in
  `crates/fleet-agent/src/gateway/mod.rs` pushes 64 MiB through loopback under 5 s round trips
  (network review, note 13).
- `fill_the_answered_budget` in `crates/fleet-agent/tests/gateway_tls.rs` allows 5 s to fill a
  budget whose places expire after the 10 s handshake timeout, and polls 5 s more (fixes'
  review, note 12).
- The past-the-budget test in `gateway_tls.rs` asserts that the process-wide
  `GATEWAY.refusals(ConnectionCap)` rose. Other tests raise it in parallel, so that line decides
  nothing (fixes' review, note 11).

## Acceptance criteria

- [ ] Given the opamp cut test, when it runs, then it learns that the send is in progress from
  the handler, not from a timeout.
- [ ] Given the slow-downstream test, when it runs, then it fills the peer's queue with no more
  bytes than the kernel buffers and the queue need, and waits for the cut as an event.
- [ ] Given the budget tests, when a place could expire, then the test either holds it past the
  handshake timeout or says in a `// timed:` comment why the margin holds.
- [ ] Given the past-the-budget test, when the counter line is removed, then the test still
  decides what it claims, or the counter is read from a Gateway of the test's own.

## Read first

- Touches: `crates/opamp/tests/server_endpoint.rs`, `crates/fleet-agent/src/gateway/mod.rs`,
  `crates/fleet-agent/tests/gateway_tls.rs`
- `scripts/sensor-timed-waits.sh`, which lists the timed waits a change adds.

## Blocked by

- None (can start immediately)

## Mode

unattended: each criterion is a test change that the suite decides, the scope is three test files,
and a revert undoes it. Its stop: a test that cannot observe its event without a new seam in
`opamp` hands off.
