# Ticket: The capability reader of the structural test reads only checks

## What to build

The capability reader of `crates/fleet-core/tests/dependency_direction.rs` knows a check by its
parameter `ml_dsa_65`. `fleet-core`'s `package::pair` uses the same name for the ML-DSA-65 half
of a pair and for `PairRefusal::Invalid`'s field. The reader takes any `self.ml_dsa_65` as a held
answer, and would fail a shipped literal `PairRefusal::Invalid { ml_dsa_65: true, .. }`. This
ticket has the reader tell the capability from a field of the same name.

## Acceptance criteria

- [ ] Given a shipped literal `PairRefusal::Invalid { ml_dsa_65: true, .. }`, when the
      structural test runs, then the capability check does not fail on it.
- [ ] Given a new check that takes `ml_dsa_65: bool` without an answer, when it runs, then it
      still fails, as its self-test shows.
- [ ] `scripts/check-all.sh` is green.

## Read first

- Touches: `crates/fleet-core/tests/dependency_direction.rs`.
- Evidence: the line of 2026-12-10 in the process backlog entry, which the human kept as a ticket
  in the deep revision of 2026-12-13.

## Blocked by

- None (can start immediately)

## Mode

with the human.
[DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)
caps open unattended work at zero.
