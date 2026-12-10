# CLT-gateway-cache-size-measured: A Gateway reports how full its package cache is

- **Status:** 🟢 accepted
- **Date:** 2026-11-29
- **Deciders:** Markus Brigl
- **Applies to:** the Gateway's package cache in `crates/fleet-agent/src/gateway/cache.rs`, the Client's own measures in `crates/fleet-agent/src/observability/telemetry.rs`, and every document that lists the Gateway's measures

## Context

A Gateway keeps the package artifacts it relays in a cache on disk, bounded by
`[gateway] package_cache_bytes`, 10 GiB by default. An artifact that does not fit is not cached,
and the Gateway says so in a warning that names the key. Its measures count connections, refusals
and download answers
([CLT-agent-and-gateway-measures §16](CLT-agent-and-gateway-measures.md)). None of them says how
full the cache is. Without one, an operator sees the bound reached only once artifacts stop
fitting, in the middle of a rollout.

The cache knows its size: it sums the lengths of the artifacts it holds to enforce the bound.

## Decision

We will report the bytes a Gateway's package cache holds, and its bound, as two gauges among the
Client's own measures.

1. **`opamp_fleet.gateway.cache.size` is the bytes held.**
   - It is a gauge with the unit `By`.
   - At each export the Gateway sums the lengths of the artifacts it holds, as its bound does.
2. **`opamp_fleet.gateway.cache.limit` is the bound.**
   - It is a gauge with the unit `By`, the value of `package_cache_bytes`.
3. **Only a Gateway reports them.** A Client without `[gateway]` reports neither.

**Out of scope:**

- the number of artifacts cached;
- the free space of the disk beneath the cache.

## Latitude

None.

## Alternatives considered

- **The size alone.** A dashboard then needs the bound from each host's file to show how full the
  cache is.
- **A ratio.** It hides the bytes, which an operator compares with the artifacts of a rollout.
- **Doing nothing.** A full cache shows only as warnings once artifacts stop fitting.

## Sources / Prior art

- [CLT-agent-and-gateway-measures](CLT-agent-and-gateway-measures.md), the Gateway's other
  measures.
- OpenTelemetry semantic conventions, units and instrument kinds:
  <https://opentelemetry.io/docs/specs/semconv/general/metrics/>.

## Consequences

- Positive: an operator sees a Gateway's cache fill before artifacts stop fitting.
- Negative / trade-offs: two more series per Gateway.
- Follow-ups: none.

## Enforcement

These tests carry `Verifies: CLT-gateway-cache-size-measured`:

- [`crates/fleet-agent/src/gateway/cache.rs`](../../crates/fleet-agent/src/gateway/cache.rs):
  `the_cache_size_follows_what_it_holds` (clause 1).
-
  [`crates/fleet-agent/src/observability/telemetry.rs`](../../crates/fleet-agent/src/observability/telemetry.rs):
  `a_gateway_exports_its_cache_size_and_limit` and `a_client_without_a_gateway_exports_no_cache`
  (clauses 1 to 3).
-
  [`crates/fleet-agent/tests/gateway_and_supervisor_e2e.rs`](../../crates/fleet-agent/tests/gateway_and_supervisor_e2e.rs):
  `the_client_binary_reports_its_gateway_cache` (clauses 1, 2). The Client binary with a Gateway
  armed exports the cache's size and bound to the metrics destination it resumes at start.
