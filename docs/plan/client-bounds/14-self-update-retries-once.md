# Ticket: A rolled-back self-update is tried once more after a delay

## What to build

After a rollback, the Client records a retry. Once `[packages] rollback_retry_secs` has passed,
it stops echoing the offer's aggregate once, so the Server offers it again. A second rollback of
the same offer is final.

## Acceptance criteria

- [ ] Given a rollback past the attempts or the deadline, when the Client reports it, then
      `update-retry.json` names the aggregate; a failed probe or signature writes none.
- [ ] Given a retry and the delay passed, when the Client Agent reports, then it no longer echoes
      that aggregate, and the retry is spent.
- [ ] Given the retried offer rolls back again, when the Client reports it, then it echoes the
      aggregate for good and writes no new retry.
- [ ] Given an offer of another aggregate or a commit, when it arrives, then the retry file is gone.
- [ ] Given `rollback_retry_secs = 0`, when a rollback is reported, then no retry file is written
      and the aggregate is echoed for good.

## Read first

- Touches: `crates/fleet-agent/src/update/`, `crates/fleet-agent/src/engine.rs`,
  `crates/fleet-agent/src/supervisor/agent/packages.rs`, `crates/fleet-agent/src/config.rs`,
  `config/`, `docs/manual/client.md`
- ADRs: CLT-self-update-retries-once,
  [CLT-self-update-commits-with-supervisors §10](../../adr/CLT-self-update-commits-with-supervisors.md),
  CLT-self-update-probation-deadline.
- Seam: the installer's marker tests and the Engine's unit seam under a paused clock.

## Blocked by

- docs/plan/client-bounds/04-probation-deadline.md
- docs/plan/client-bounds/07-commit-with-supervisors.md

## Mode

with the human: the tickets of this spec are worked in sequence on the one branch
`feat/client-bounds`, after the human has accepted the commit of ADRs, and land in one pull
request (the human's choice). Stop: two failed attempts at a criterion hand off with the state
written here.
