# Ticket: A slow downstream peer is disconnected instead of stalling the Gateway

## What to build

The Gateway hands a Server message to a downstream peer without waiting. When that peer's queue is
full, the Gateway ends the peer's connection, logs it and counts it, and the upstream reader goes on
with the next message at once. The peer reconnects and sends a full status report as today.

## Acceptance criteria

- [ ] Given a Gateway carrying two Agents over one upstream connection, one of whose downstream
      peers reads nothing, when the Server sends more messages than its queue holds, then the other
      Agent keeps receiving its messages without delay.
- [ ] Given that, when the slow peer's queue is full, then its connection is closed, a log line
      names the Agent, and the refusal measure counts it.
- [ ] Given the closed peer, when it reconnects, then it is carried again.

## Read first

- Touches: `crates/fleet-agent/src/gateway/registry.rs` (`deliver`),
  `crates/fleet-agent/src/gateway/pool.rs`, `crates/fleet-agent/src/gateway/mod.rs`,
  `crates/fleet-agent/src/telemetry.rs`
- ADRs: CLT-gateway-drops-slow-downstreams (proposed with this spec),
  API-silent-websocket-is-ended, CLT-modes-and-gateway, CLT-gateway-and-download-measures.
- Seam: the Gateway's in-process tests with real sockets.

## Blocked by

- None (can start immediately)

## Mode

with the human: the tickets of this spec are worked in sequence on the one branch `feat/client-bounds`, after the human has reviewed the commit of ADRs, and land in one pull request (the human's choice). Stop: two failed attempts at a criterion hand off with the state written here.
