# Ticket: A locally edited Supervisor set is reported at start, and the Server's set wins

## What to build

At start, while the Server manages the set, the Client compares the blocks of `supervisor.toml`
with the stored offer. On a difference it logs the Supervisors that differ, runs the file, and
reports no applied set, so the Server's next offer is applied.

## Acceptance criteria

- [ ] Given a stored offer and an edited block, when the Client starts, then a warning names the
      Supervisor and the stored hash is not reported.
- [ ] Given only a comment or reformatting changed, when the Client starts, then nothing differs.
- [ ] Given a difference, when the Server offers the stored hash again, then it is applied and the
      file holds the Server's blocks.

## Read first

- Touches: `crates/fleet-agent/src/reconfigure.rs`, `crates/fleet-agent/src/storage.rs`
- ADRs: CLT-supervisor-set-reconciled-at-start,
  [CLT-server-manages-the-supervisor-set §28](../../adr/CLT-server-manages-the-supervisor-set.md).
- Seam: the reconfigure module's unit tests.

## Blocked by

- None (can start immediately)

## Mode

with the human: the tickets of this spec are worked in sequence on the one branch
`feat/client-bounds`, after the human has accepted the commit of ADRs, and land in one pull
request (the human's choice). Stop: two failed attempts at a criterion hand off with the state
written here.
