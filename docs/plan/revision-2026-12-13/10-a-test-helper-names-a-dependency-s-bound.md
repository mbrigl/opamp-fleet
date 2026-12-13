# Ticket: A test helper names each bound a dependency waits on

## What to build

A dependency's default timeout is a timed wait that `scripts/sensor-timed-waits.sh` does not
see. The browser helper took chromiumoxide's launch timeout of 20 seconds, and CI was red on all
four browser tests (f9257a1e6, #299). This ticket writes the convention that a test helper names
each bound a dependency waits on, as its own waits name theirs, and applies it to the helpers
that call a dependency with such a default.

## Acceptance criteria

- [ ] Given `docs/CONVENTIONS.md`, when it is read, then an entry says a test helper sets each
      timeout a dependency would default, with its reason as DEV-timed-waits-need-reasons asks.
- [ ] Given the test helpers under `crates/`, when they are searched for a dependency's builder
      that has a default timeout, then each sets it, and the hand-off lists them.
- [ ] `scripts/check-all.sh` is green.

## Read first

- Touches: `docs/CONVENTIONS.md` and the test helpers it applies to.
- [DEV-timed-waits-need-reasons](../../adr/DEV-timed-waits-need-reasons.md).
- Evidence: the line of 2026-12-12 in the process backlog entry, which the human kept as a ticket
  in the deep revision of 2026-12-13.

## Blocked by

- None (can start immediately)

## Mode

with the human.
[DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)
caps open unattended work at zero.
