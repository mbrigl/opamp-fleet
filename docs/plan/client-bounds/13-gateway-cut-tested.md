# Ticket: The cut of a slow downstream is tested in the opamp crate, and a stale Gateway test goes

## What to build

The `cut()` hook of `Outbound`, which ends a session blocked in a send, gets a test of its own in
the opamp crate. The Gateway test whose case can no longer happen is removed or rewritten to test
what now holds.

## Acceptance criteria

- [ ] Given a server session whose peer reads nothing, when its `Outbound` is cut, then the
      blocked send ends and the session closes, in a test of the opamp crate.
- [ ] Given `an_upstream_reader_held_up_by_a_slow_downstream_keeps_a_live_connection`, when the
      ticket lands, then it is removed, or it tests that a full queue no longer holds the reader up.

## Read first

- Touches: `crates/opamp/src/server.rs`, `crates/fleet-agent/src/gateway/`
- ADRs: CLT-gateway-bounds-downstreams, API-silent-websocket-is-ended.
- Seam: the opamp crate's server tests with real sockets.

## Blocked by

- None (can start immediately)

## Mode

with the human: the tickets of this spec are worked in sequence on the one branch
`feat/client-bounds`, after the human has accepted the commit of ADRs, and land in one pull
request (the human's choice). Stop: two failed attempts at a criterion hand off with the state
written here.
