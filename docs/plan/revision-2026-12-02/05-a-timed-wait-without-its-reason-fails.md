# Ticket: A timed wait a change adds without its reason fails the checks

## What to build

`scripts/sensor-timed-waits.sh` lists each timed wait a change adds to a Rust test without a
`// timed: <why>` reason. `scripts/check-all.sh` and the CI run it, and it never fails. In scope,
a bound of 200 ms in a test of `crates/opamp/src/server/listen.rs` reached review without its
reason. The reviewer found it by running the sensor by hand (review of ticket 18 of 2026-11-30,
finding 1). Two older polls of `crates/opamp/tests/server_endpoint.rs` needed a review note too
(review of ticket 07, note 7).

The sensor gains `--require`, as `scripts/sensor-plain-rules.sh` has. With it, the sensor fails
on a finding. `scripts/check-all.sh` and the CI pass it. The convention "A test waits for its
event, never for a time" then names the check, and keeps only what no check decides.

## Acceptance criteria

- [ ] Given a change that adds `std::thread::sleep(Duration::from_millis(10))` to a test without a
  reason, when the sensor runs with `--require`, then it fails and names the line.
- [ ] Given the same line with `// timed: <why>` above it, when the sensor runs with `--require`,
  then it passes.
- [ ] Given the branch's own diff, when `scripts/check-all.sh` runs, then it passes.

## Read first

- Touches: `scripts/sensor-timed-waits.sh`, `scripts/test-sensor-timed-waits.sh`,
  `scripts/check-all.sh`, `.github/workflows/checks.yml`, `docs/CONVENTIONS.md`
- [NUC-checks-are-bash §4](../../adr/NUC-checks-are-bash.md): a sensor fails only where a
  decision makes it a check.

## Blocked by

- None (can start immediately)

## Mode

with the human: making a sensor fail is a decision under
[NUC-checks-are-bash §4](../../adr/NUC-checks-are-bash.md). The human decides whether it takes a
proposed ADR first. The sensor's false findings, such as a lease's term, are the doubt to weigh.
