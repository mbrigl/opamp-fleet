# Ticket: A Gateway counts every answer of its download route

## What to build

Since #252 a Gateway's download route counts `served` only once bytes go out. A `416` and a
`404` for a held artifact it cannot read are not counted at all, against
[CLT-gateway-and-download-measures §4](../../adr/CLT-gateway-and-download-measures.md). The network
review of `feat/client-bounds` (note 9) found the miscount, and the fix left the gap.
[CLT-gateway-counts-every-download-answer](../../adr/CLT-gateway-counts-every-download-answer.md),
proposed by the design revision of 2026-11-30, counts both as `refused`. Once the human accepts
it, this ticket implements it and moves the markers of the record it supersedes.

## Acceptance criteria

- [ ] Given a held artifact of `n` bytes, when a host asks for `Range: bytes=n-`, then the
  Gateway answers `416` and `opamp_fleet.gateway.downloads` counts one `refused`.
- [ ] Given a held artifact whose size cannot be read, when a host asks for it, then the Gateway
  answers `404` and counts one `refused`.
- [ ] Given the change, when `scripts/check-traceability.sh` runs, then no marker names
  CLT-gateway-and-download-measures.

## Read first

- Touches: `crates/fleet-agent/src/gateway/cache.rs` (the function that serves the download
  route), `crates/fleet-agent/src/telemetry.rs`, `crates/fleet-agent/src/gateway/mod.rs`,
  `crates/fleet-agent/src/transport/mod.rs`, `docs/manual/`
- The successor's *Decision* and *Enforcement*; the test
  `each_download_answer_is_counted_by_its_result` in `gateway/cache.rs` is the seam.

## Blocked by

- None (can start immediately)

## Mode

with the human: the work starts once the human accepts the successor. The acceptance, the
choice between `refused` and a fourth result, and the flip are the human's. After the flip the
code may run unattended: a test decides each criterion, the change is one module, and a revert
undoes it. Its stop is a second red run of the new test.
