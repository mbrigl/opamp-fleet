# Ticket: A fuzz seed keeps its bytes

## What to build

No check holds that a fuzz seed keeps its bytes. The CRLF of the seeds of `connect_answer` was
stored as LF by `text=auto` until `fuzz/seeds/** binary` entered `.gitattributes` (147ac1db4); a
warning of git caught it, not a check. This ticket has `scripts/check-fuzz-targets.sh` fail a file
under `fuzz/seeds/` that git would convert.

## Acceptance criteria

- [ ] Given a file under `fuzz/seeds/` for which `git check-attr text` does not read `unset`,
      when `scripts/check-fuzz-targets.sh` runs, then it fails and names the file.
- [ ] Given the seeds as they stand, when it runs, then it passes.
- [ ] Given `scripts/test-check-fuzz-targets.sh`, when it runs, then a case shows the failure.
- [ ] `scripts/check-all.sh` is green.

## Read first

- Touches: `scripts/check-fuzz-targets.sh`, its self-test, `.gitattributes`.
- Evidence: the line of 2026-12-10 in the process backlog entry, which the human kept as a ticket
  in the deep revision of 2026-12-13.

## Blocked by

- None (can start immediately)

## Mode

with the human.
[DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)
caps open unattended work at zero.
