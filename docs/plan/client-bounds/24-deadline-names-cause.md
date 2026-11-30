# Ticket: A deadline rollback says whether the Server or the Supervisors were missing

## What to build

The run on probation records in the marker that a reply has come and which named Supervisors were
not healthy again at the deadline. The previous version reports `did not reach the Server within
<n> s` without a reply, and `its Supervisors <names> were not healthy again within <n> s` with one.

## Acceptance criteria

- [ ] Given a version on probation that never had a reply, when the deadline rolls it back, then
      the outcome reads `did not reach the Server within <n> s`.
- [ ] Given a version on probation that had a reply but a named Supervisor stayed unhealthy, when
      the deadline rolls it back, then the outcome names that Supervisor.
- [ ] Given a start past the deadline, when the marker records a reply, then the outcome names the
      Supervisors the marker records.
- [ ] Given the successor is accepted, when the ticket lands, then every `Verifies:` marker and
      every citation of the superseded record moves to the successor, and the old record's status
      line and index row say superseded.

## Read first

- Touches: `crates/fleet-agent/src/update/installer.rs`, `crates/fleet-agent/src/update/mod.rs`,
  `crates/fleet-agent/src/engine.rs`, `docs/manual/client.md`
- ADRs: CLT-self-update-deadline-names-cause (supersedes CLT-self-update-probation-deadline),
  [CLT-self-update-commits-with-supervisors §9](../../adr/CLT-self-update-commits-with-supervisors.md).
- Seam: the installer's marker tests and the Engine's unit seam under a paused clock.

## Blocked by

- None (can start immediately)

## Mode

with the human: the tickets of this spec are worked in sequence on the one branch
`feat/client-bounds`, after the human has accepted the commit of ADRs, and land in one pull
request (the human's choice). Stop: two failed attempts at a criterion hand off with the state
written here.
