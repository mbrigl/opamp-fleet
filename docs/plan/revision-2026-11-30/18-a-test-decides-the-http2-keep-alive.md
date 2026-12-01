# Ticket: A test decides the HTTP/2 keep-alive of `opamp`'s listener

## What to build

Ticket 16 reviewed the Server for what a peer grows without a cap.
[SEC-tls13-bounded-input-capped-waits §20](../../adr/SEC-tls13-bounded-input-capped-waits.md)
bounds every HTTP/2 connection of `opamp`'s listener in two ways:

- a peer may hold 100 streams open at once. The test
  `an_http2_peer_is_offered_a_hundred_streams_at_most` in
  [`server_listen.rs`](../../../crates/opamp/tests/server_listen.rs) now decides it;
- a peer that leaves a ping unanswered for `H2_KEEP_ALIVE_TIMEOUT` (20 s) is dropped. The
  listener pings every `H2_KEEP_ALIVE_INTERVAL` (30 s).

No test decides the second bound. Ticket 16 made no attempt at one, for two reasons:

- a test at the constants waits 50 seconds or more for each run;
- the listener has no seam that drives the two values short, as `with_pace` drives the floor
  of [SEC-tls13-bounded-input-capped-waits §18](../../adr/SEC-tls13-bounded-input-capped-waits.md).

A seam is code, and ticket 16 adds tests alone. This ticket adds a seam hidden from the
documentation, as `with_pace` is. A test then speaks HTTP/2 by hand, as the stream test does:

- it opens a stream and leaves it open;
- it answers no ping;
- it sees the listener close the connection once the shortened bounds have passed.

Ticket 16 did not confirm whether hyper's server pings a connection without an open stream. A
second test settles it and states it in its name. Where it does not, an idle HTTP/2 connection is
bounded by the connection cap alone, as an idle HTTP/1 connection is.

## Acceptance criteria

- [ ] Given an HTTP/2 peer with a stream open that answers no ping, when the shortened interval and
  timeout pass, then the listener closes the connection.
- [ ] Given that test, when `scripts/check-traceability.sh` runs, then it cites
  SEC-tls13-bounded-input-capped-waits and Q-2.
- [ ] Given the seam, when the documentation of `opamp` is built, then the seam is hidden from it.

## Read first

- Touches: `crates/opamp/src/server/listen.rs`, `crates/opamp/tests/server_listen.rs`
- [`docs/SPECIFICATION.md`](../../SPECIFICATION.md), "Quality Goals", Q-2.
- ADRs: SEC-tls13-bounded-input-capped-waits, DEV-six-crates-tokio-axum-zeroize.

## Blocked by

- None (can start immediately)

## Mode

unattended: a test decides the bound, the seam changes no behaviour of a listener built without
it, and a revert undoes both. Stop: if two attempts at the test neither prove nor refute the
bound, hand off with both attempts.
