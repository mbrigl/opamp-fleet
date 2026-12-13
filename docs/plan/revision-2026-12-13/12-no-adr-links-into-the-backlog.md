# Ticket: An ADR links no backlog entry

## What to build

DEV-post-quantum-in-tls-pki linked its backlog entry under *Sources*, so the link broke
`scripts/check-docs.sh` once ticket 05 of `pq-one-place` deleted the entry. The deletion waited for
the human's instruction to repoint the link to a permalink (fa497a382). This ticket has
`scripts/check-docs.sh` refuse a relative link from an ADR to an entry under `docs/backlog/`.

## Acceptance criteria

- [ ] Given an ADR with a relative link into `docs/backlog/`, when `scripts/check-docs.sh`
      runs, then it fails and names the link.
- [ ] Given a permalink to a backlog entry, or a path in code spans, when it runs, then it
      passes.
- [ ] Given the record as it stands, when it runs, then it passes, or the hand-off lists the
      links that need the human's instruction.
- [ ] `scripts/check-all.sh` is green.

## Read first

- Touches: `scripts/check-docs.sh`, `scripts/test-check-docs.sh`.
- Evidence: the line of 2026-12-10 in the process backlog entry, which the human kept as a ticket
  in the deep revision of 2026-12-13.

## Blocked by

- None (can start immediately)

## Mode

with the human.
[DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)
caps open unattended work at zero. The record's links change only on the human's instruction.
