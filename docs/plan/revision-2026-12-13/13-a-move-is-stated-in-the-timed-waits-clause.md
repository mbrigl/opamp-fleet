# Ticket: The clause on timed waits states that a move adds no line

## What to build

[DEV-timed-waits-need-reasons §4](../../adr/DEV-timed-waits-need-reasons.md)
says a line a rename carries over is not added. Since f1127ed06, `scripts/sensor-timed-waits.sh`
reads a line a move carries into another file as not added too. The clause says less than the
sensor does. This ticket is a note for the next normalization: it
restates the clause to name the move.

## Acceptance criteria

- [ ] Given the next normalization, when it restates DEV-timed-waits-need-reasons, then its clause
      4 names a line a move carries into another file beside the rename.
- [ ] `scripts/check-all.sh` is green.

## Read first

- Touches: `docs/adr/DEV-timed-waits-need-reasons.md`, through the normalization only.
- Evidence: the line of 2026-12-10 in the process backlog entry, which the human kept as a ticket
  in the deep revision of 2026-12-13.

## Blocked by

- None (can start immediately)

## Mode

with the human.
[DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)
caps open unattended work at zero. It lands with the next normalization, on the human's instruction.
