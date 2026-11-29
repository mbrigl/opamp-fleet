# Ticket: Named waits are capped, and a Gateway caps its downstream connections

## What to build

A `Retry-After` or the `retry_info` of an `Unavailable` makes a Client wait at most a fixed cap,
on both transports and in the Gateway's upstream pool. A Gateway refuses a downstream connection
past `[gateway] max_connections` (default 10 000) with `503` and a `Retry-After` drawn from a
range, and counts the refusal among its measures.

## Acceptance criteria

- [ ] Given a Server that refuses an upgrade with `Retry-After: 86400`, when the Client reconnects,
      then it waits no longer than the cap.
- [ ] Given a Server that answers `Unavailable` with a `retry_info` of a day, when the Client
      reconnects, then it waits no longer than the cap.
- [ ] Given a Gateway with `max_connections = 2` and two open downstream connections, when a third
      peer connects, then it is answered `503` with a `Retry-After`, and the refusal is counted.
- [ ] Given that Gateway, when one connection closes, then a new peer is admitted.
- [ ] Given `max_connections = 0`, when the Client loads its configuration, then it refuses it.
- [ ] Given SEC-tls13-bounded-input-capped-waits is accepted, when the ticket lands, then every
      `Verifies:` marker and every citation of SEC-tls13-bounded-input-chosen-planes moves to it,
      and the old record's status line and index row say superseded.

## Read first

- Touches: `crates/opamp/src/client/backoff.rs`, `crates/opamp/src/client/ws.rs`,
  `crates/opamp/src/client/protocol.rs`, `crates/fleet-agent/src/gateway/mod.rs`,
  `crates/fleet-agent/src/config.rs`, `crates/fleet-agent/src/telemetry.rs`,
  `config/`, `docs/manual/client.md`
- ADRs: SEC-tls13-bounded-input-capped-waits and CLT-gateway-bounds-downstreams (proposed with
  this spec),
  [CLT-modes-and-gateway §4](../../adr/CLT-modes-and-gateway.md),
  CLT-gateway-and-download-measures.
- Golden path: the Server's `max_new_connections_per_sec` refusal; the reconnect-delay tests in
  the opamp crate.

## Blocked by

- None (can start immediately)

## Mode

with the human: the tickets of this spec are worked in sequence on the one branch
`feat/client-bounds`, after the human has reviewed the commit of ADRs, and land in one pull
request (the human's choice). Stop: two failed attempts at a criterion hand off with the state
written here.
