# Ticket: A spec that removes a check weighs one removal at the end

## What to build

`pq-one-place` shrank the `post-quantum` pass ticket by ticket to stay green, so each of its five
tickets rewrote `scripts/test-check-rust.sh` (+31/-16, +80/-49, +31/-31, +55/-77, +152/-111).
Ticket 05 deleted the cases the first four wrote, and ticket 04 met a latent bug of the shrinking
pass. This ticket has the spec template of `plan-feature`, or `docs/CONVENTIONS.md`, ask a spec
that removes a check to weigh one removal at the end against the staged one.

## Acceptance criteria

- [ ] Given the place the human chooses, when a session writes a spec that removes a check,
      then it reads a line that asks it to weigh one removal at the end against a staged one,
      and to state the choice.
- [ ] `scripts/check-all.sh` is green.

## Read first

- Touches: `.claude/skills/plan-feature/` or `docs/CONVENTIONS.md`.
- Evidence: the line of 2026-12-10 in the process backlog entry, which the human kept as a ticket
  in the deep revision of 2026-12-13.

## Blocked by

- None (can start immediately)

## Mode

with the human.
[DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)
caps open unattended work at zero. Stop for the human's choice of the place; a skill is shipped
by the template.
