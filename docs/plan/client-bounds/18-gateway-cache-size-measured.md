# Ticket: A Gateway reports how full its package cache is

## What to build

A Gateway exports `opamp_fleet.gateway.cache.size` and `opamp_fleet.gateway.cache.limit`, both in
bytes. A Client without a Gateway exports neither.

## Acceptance criteria

- [ ] Given a Gateway that caches an artifact, when the measures are exported, then the size gauge
      equals the bytes held and the limit gauge `package_cache_bytes`.
- [ ] Given a Client without `[gateway]`, when the measures are exported, then neither gauge is
      present.

## Read first

- Touches: `crates/fleet-agent/src/gateway/cache.rs`, `crates/fleet-agent/src/telemetry.rs`,
  `docs/manual/client.md`
- ADRs: CLT-gateway-cache-size-measured, CLT-gateway-and-download-measures.
- Seam: the telemetry module's in-process OTLP receiver.

## Blocked by

- None (can start immediately)

## Mode

with the human: the tickets of this spec are worked in sequence on the one branch
`feat/client-bounds`, after the human has accepted the commit of ADRs, and land in one pull
request (the human's choice). Stop: two failed attempts at a criterion hand off with the state
written here.
