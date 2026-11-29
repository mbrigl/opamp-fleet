# Ticket: A version on probation rolls back at a deadline

## What to build

A new Client version that has not been answered by the Server within
`[packages] probation_deadline` of the switch (default 30 minutes) rolls back to the previous
version, as a version past its attempts does, and the previous version reports the failure.

## Acceptance criteria

- [ ] Given a version on probation whose Server never answers, when the deadline passes, then
      `current` points at the previous directory and the process exits with the update code.
- [ ] Given the previous version started after that, when it reports, then the package status is
      failed with a reason that names the deadline.
- [ ] Given a version on probation, when the Server answers before the deadline, then it commits as
      today.
- [ ] Given a restart during probation, when the new run starts, then the deadline still counts
      from the switch the marker records.
- [ ] Given a deadline of zero, when the Client loads its configuration, then it refuses it.

## Read first

- Touches: `crates/fleet-agent/src/update/installer.rs`, `crates/fleet-agent/src/update/mod.rs`,
  `crates/fleet-agent/src/config.rs`, `crates/fleet-agent/src/service/runtime.rs`,
  `docs/manual/client.md`
- ADRs: CLT-self-update-probation-deadline (proposed with this spec),
  [CLT-self-update-signed-package §7](../../adr/CLT-self-update-signed-package.md) to
  [CLT-self-update-signed-package §10](../../adr/CLT-self-update-signed-package.md).
- Seam: the installer's marker tests; the self-update end-to-end test.

## Blocked by

- None (can start immediately)

## Mode

with the human: the tickets of this spec are worked in sequence on the one branch
`feat/client-bounds`, after the human has reviewed the commit of ADRs, and land in one pull
request (the human's choice). Stop: two failed attempts at a criterion hand off with the state
written here.
