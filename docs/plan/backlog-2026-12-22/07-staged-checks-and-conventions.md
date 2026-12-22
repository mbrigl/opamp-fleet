# Ticket: fast checks on a staged change, and the conventions of the backlog

## What to build

One project script runs, on a staged change and in seconds, the checks the gate found late:
comment width, the manual check, the module roles. The conventions tell a contributor to run it
before a commit. They name a commit that only moves files as the one that may be red alone, and
drop "A skill points at the runner's sensor line". This lands lines four, five, seven and eight
of `docs/backlog/process-candidates-of-light-revisions.md` and deletes the entry once it is empty.

## Acceptance criteria

- [ ] Given a staged comment over 100 columns, when the script runs, then it fails within seconds
      naming the line.
- [ ] Given a staged manual that cites an ADR, or a new module without its role, when the script
      runs, then it fails naming it.
- [ ] Given `docs/CONVENTIONS.md`, when read, then it names the exception for moves and no longer
      carries the rule for skills.
- [ ] Given the backlog entry, when the ticket lands, then the lines on Windows and macOS and on the
      skill rule are gone with the human's reason.

## Read first

- Touches: a new script under `scripts/`, its self-test, `scripts/check-all.sh` (its self-test
  line), `docs/CONVENTIONS.md`, `docs/backlog/process-candidates-of-light-revisions.md`
- NUC-checks-are-bash; the pinned hooks in `.githooks/nuc.blobs` stay as they are.

## Blocked by

- None (can start immediately)

## Mode

unattended: decidable by the script's self-test and the docs check; stop after two red gate runs on
the same cause.
