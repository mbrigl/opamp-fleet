# Ticket: A bound a fuzz target asserts can fail

## What to build

libFuzzer takes the larger of 4096 bytes and the largest seed's length as its longest input when
no `-max_len` is given. A target that asserted a read bound could not fail, since the largest seed
was the head just past the bound; the review of ticket 03 of `process-candidates` found it, and
acb1ed98f added a seed past the bound by more than one read. This ticket makes that hold for every
target: either the fuzz run passes `-max_len` past each target's bound, or a check asks each
target that asserts a bound for a seed past it by more than one read. The human chooses which.

## Acceptance criteria

- [ ] Given a fuzz target that asserts a read bound, when its fuzz run starts, then it can
      produce an input longer than the bound by more than one read.
- [ ] Given a mutation that drops the bound in the code under test, when the target runs for
      the time CI gives it, then it fails. Show this once, and revert the mutation.
- [ ] `scripts/check-all.sh` is green.

## Read first

- Touches: `scripts/check-fuzz.sh`, `.github/workflows/fuzz.yml`, or
  `scripts/check-fuzz-targets.sh`, as the human chooses; `fuzz/seeds/`.
- Evidence: the line of 2026-12-10 in the process backlog entry, which the human kept as a ticket
  in the deep revision of 2026-12-13.

## Blocked by

- None (can start immediately)

## Mode

with the human.
[DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)
caps open unattended work at zero. Stop before the code for the human's choice of the two ways.
