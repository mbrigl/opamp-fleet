# Ticket: A new Client version commits only once the Supervisors that ran before run again

## What to build

The update marker names the Supervisors whose Agent was healthy at the switch. A version on
probation commits once the Server has replied and every named Supervisor still in the set reports
healthy again; the probation deadline bounds the wait.

## Acceptance criteria

- [ ] Given a switch with two healthy Supervisors, when the marker is written, then it names both.
- [ ] Given a version on probation and a reply, when a named Supervisor is not yet healthy, then the
      version does not commit.
- [ ] Given that, when every named Supervisor reports healthy, then the version commits.
- [ ] Given a Supervisor not named in the marker, when it stays unhealthy, then it holds nothing.
- [ ] Given a named Supervisor that never recovers, when the deadline passes, then the version rolls
      back as CLT-self-update-probation-deadline decides.
- [ ] Given the successor is accepted, when the ticket lands, then every `Verifies:` marker and
      every citation of the superseded record moves to the successor, and the old record's status
      line and index row say superseded.

## Read first

- Touches: `crates/fleet-agent/src/update/installer.rs`, `crates/fleet-agent/src/update/mod.rs`,
  `crates/fleet-agent/src/engine.rs`, `crates/fleet-agent/tests/self_update_e2e.rs`
- ADRs: CLT-self-update-commits-with-supervisors (supersedes CLT-self-update-signed-package),
  CLT-self-update-probation-deadline.
- Seam: the installer's marker tests and the Engine's unit seam with a fake Supervisor.

## Blocked by

- docs/plan/client-bounds/04-probation-deadline.md

## Mode

with the human: the tickets of this spec are worked in sequence on the one branch
`feat/client-bounds`, after the human has accepted the commit of ADRs, and land in one pull
request (the human's choice). Stop: two failed attempts at a criterion hand off with the state
written here.
