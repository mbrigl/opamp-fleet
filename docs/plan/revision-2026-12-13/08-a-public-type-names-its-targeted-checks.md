# Ticket: A change of a public type runs the checks that read it

## What to build

The targeted checks of the sessions that worked `libraries-by-concern` compiled neither the fuzz
targets nor the Client off Unix. The first check-all of #310 failed on
`fuzz/fuzz_targets/ml_dsa_csr.rs`, which compared an error no longer `PartialEq`, and its first
push on a parameter unused off Unix. This ticket has a session that changes a public type of a
crate, or code under a `cfg(unix)` split, run the checks that build its other readers: the fuzz
targets that name the crate, and the Client's check off Unix. It is a step of `work-tickets` or an
entry of `docs/CONVENTIONS.md`, as the human chooses, or a mode of
`scripts/check-all.sh --changed` that selects them.

## Acceptance criteria

- [ ] Given a change of a public type of a crate that a fuzz target names, when the session
      runs its targeted checks as the ticket's place says, then the fuzz targets compile.
- [ ] Given a change under a `cfg(unix)` split of the Client, when it runs them, then the
      Client's check off Unix runs.
- [ ] `scripts/check-all.sh` is green.

## Read first

- Touches: `.claude/skills/work-tickets/SKILL.md` or `docs/CONVENTIONS.md`, or
  `scripts/check-all.sh`, as the human chooses.
- Evidence: the line of 2026-12-13 in the process backlog entry, which the human kept as a ticket
  in the deep revision of 2026-12-13.

## Blocked by

- None (can start immediately)

## Mode

with the human.
[DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)
caps open unattended work at zero. Stop before the change for the human's choice of its place;
a skill is shipped by the template.
