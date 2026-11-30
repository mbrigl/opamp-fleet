# Ticket: What a run on probation reports

## What to build

Two findings of the self-update review of `feat/client-bounds` stay open. Each needs a decision
that no accepted record makes, so the session proposes an ADR before any code.

- **Installed before the commit.** A version on probation answers a re-offer of itself
  `already_has`. It reports its own package `Installed` and echoes the aggregate, though it may
  still roll back
  ([CLT-self-update-commits-with-supervisors](../../adr/CLT-self-update-commits-with-supervisors.md)).
  A rollout that gates its waves on `Installed` then advances past a host that has not met the
  commit's bar. The review rated it should-fix (finding 3); the fixes' review found it still
  open (note 7).
  [CLT-self-update-waits-for-probation](../../adr/CLT-self-update-waits-for-probation.md)
  puts it out of scope.
- **A deadline's cause with nobody down.** With a reply recorded and no Supervisor down, the
  outcome falls back to "did not reach the Server". The words of
  [CLT-self-update-deadline-names-cause](../../adr/CLT-self-update-deadline-names-cause.md)
  ask for the Supervisors' names, which then reads "its Supervisors  were not healthy". The
  record has no *Latitude* (review note 6).

The human decided both on 2026-11-30:

- a run on probation reports its own package `Installing`, with `on probation until <time>`,
  and echoes the aggregate only at the commit. `Installed` then means the version passed the
  commit's bar;
- with no Supervisor named, the deadline's cause is the Server. A successor of
  CLT-self-update-deadline-names-cause records the fallback the code takes today.

## Acceptance criteria

- [ ] Given a version on probation, when the Server offers that version again, then the Client
  reports its own package `Installing` and echoes nothing until the commit, or what the accepted
  ADR decides instead.
- [ ] Given a recorded reply and no Supervisor down at the deadline, when the version rolls back,
  then the outcome's text is the one the accepted ADR names.
- [ ] Given each case, a test in `engine.rs` or `update/installer.rs` decides it.

## Read first

- Touches: `crates/fleet-agent/src/supervisor/agent/packages.rs` (`already_has`),
  `crates/fleet-agent/src/engine.rs`, `crates/fleet-agent/src/update/installer.rs`,
  `crates/fleet-agent/src/update/mod.rs`
- ADRs: the proposed successors
  [CLT-self-update-probation-reports-installing](../../adr/CLT-self-update-probation-reports-installing.md)
  of CLT-self-update-waits-for-probation, and
  [CLT-self-update-deadline-server-fallback](../../adr/CLT-self-update-deadline-server-fallback.md)
  of CLT-self-update-deadline-names-cause.
- `.scratch/review-self-update.md`, findings 3 and 6, if still present; otherwise this ticket.

## Blocked by

- None (can start immediately)

## Mode

with the human: the directions are decided, and the ADRs that record them wait for the human's
acceptance before any code.
