# Ticket: A Client counts what its Gateway does and what its downloads cost

## What to build

An operator whose Client has a metrics destination sees five new metrics beside the existing
counted events: the Gateway's open downstream connections, its refusals by reason, its download
route's answers by result, and every package download's duration and size, as
CLT-gateway-and-download-measures decides.

## Acceptance criteria

- [ ] Given a metrics destination, when a Gateway accepts and later closes a downstream connection,
  then `opamp_fleet.gateway.connections` rises by one and falls by one.
- [ ] Given a host past its rate limit, a revoked peer, a report for another host's Agent, and an
  enrolling peer's second message, when the Gateway refuses each, then
  `opamp_fleet.gateway.refusals` counts one per reason, `rate_limit`, `revoked`, `foreign_agent`
  and `enrolment`.
- [ ] Given the download route, when it serves a held artifact, answers `503` during a fetch, and
  answers `404` for an artifact not offered to that host, then `opamp_fleet.gateway.downloads`
  counts `served`, `fetching` and `refused` once each.
- [ ] Given a package download that succeeds and one that fails verification, when each ends, then
  `opamp_fleet.package.download.duration` records one value with `download.outcome` `ok` and one
  with `failed`, both with the Agent's three names, and `opamp_fleet.package.download.size` adds
  the bytes received.
- [ ] Given no metrics destination, when any of these events happens, then nothing is recorded and
  nothing is held.
- [ ] The manual's list of the Client's metrics names the five.

## Read first

- Touches: `crates/fleet-agent/src/telemetry.rs`, `crates/fleet-agent/src/gateway/mod.rs`,
  `crates/fleet-agent/src/gateway/cache.rs`, `crates/fleet-agent/src/packages.rs`,
  `crates/fleet-agent/src/transport/mod.rs`, `docs/manual/client.md`
- CLT-gateway-and-download-measures (whole); CLT-agent-reports-and-measures §15.
- Golden path: the `Counted` slot and `Instruments` in the telemetry module, and how
  `connection_up` and `count_self_update` are called from where the event happens.
- Seam: the telemetry module's in-process OTLP receiver tests for the instruments; the Gateway's
  and the cache's existing unit tests for where each event is counted.

## Blocked by

- None (can start immediately)

## Mode

with the human: the tickets land in one pull request the human reviews as a whole.
