# Ticket: The echo of a failed self-update outlasts a restart

## What to build

When the Client reports a terminal failure of a self-update, it writes `update-echo.json` with the
offer's aggregate before it reports. Every start echoes that aggregate from the first report, until
an offer of another aggregate or a commit removes the file. A retry removes it before it withdraws
the echo.

## Acceptance criteria

- [ ] Given a failed self-update, when the Client reports it, then `update-echo.json` names the
      aggregate, written before the report.
- [ ] Given that file, when the Client restarts, then its first report echoes the aggregate and the
      Server does not offer the failed set again.
- [ ] Given an offer of another aggregate or a commit, when it arrives, then the file is gone.
- [ ] Given a retry that falls due, when it withdraws the echo, then the file is removed first; a
      second rollback writes it again.

## Read first

- Touches: `crates/fleet-agent/src/update/installer.rs`, `crates/fleet-agent/src/engine.rs`,
  `crates/fleet-agent/src/supervisor/agent.rs`, `docs/manual/client.md`
- ADRs: CLT-self-update-echo-outlasts-restarts,
  [CLT-self-update-commits-with-supervisors §10](../../adr/CLT-self-update-commits-with-supervisors.md),
  CLT-self-update-retries-once.
- The defect: `docs/backlog/a-restart-forgets-the-echo-of-a-rolled-back-self-update.md`, which
  this ticket deletes.
- Seam: the installer's outcome tests and the Engine's unit seam.

## Blocked by

- None (can start immediately)

## Mode

with the human: the tickets of this spec are worked in sequence on the one branch
`feat/client-bounds`, after the human has accepted the commit of ADRs, and land in one pull
request (the human's choice). Stop: two failed attempts at a criterion hand off with the state
written here.
