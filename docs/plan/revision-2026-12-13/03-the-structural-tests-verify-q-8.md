# Ticket: The structural tests of the libraries verify Q-8

## What to build

The spec of `libraries-by-concern` served Q-8, *The building blocks are libraries of their
own*, but no test carries `Verifies: Q-8`, so `scripts/check-traceability.sh` reports
"criteria without a test: G-18 Q-8". The tests that decide it exist since #310, in
`crates/fleet-core/tests/dependency_direction.rs`:

- `a_library_documents_itself_without_this_project`;
- `a_library_returns_errors_of_its_own_types`;
- `a_library_reexports_no_dependency`;
- `every_crate_is_a_library_or_an_application_crate`.

This ticket reads Q-8 against those tests and marks each that decides a part of it. G-18 is
not in scope.

## Acceptance criteria

- [ ] Given Q-8 and each test above, when the test decides a part of Q-8's text, then it
      carries `Verifies: Q-8` beside its `Verifies: DEV-ten-crates-drivers-apart`.
- [ ] Given a part of Q-8 that no test decides, when the ticket ends, then the hand-off names
      it, and the ticket adds no test for it.
- [ ] Given `scripts/check-traceability.sh`, when it runs, then Q-8 is no longer among the
      criteria without a test.
- [ ] `scripts/check-all.sh` is green.

## Read first

- Touches: `crates/fleet-core/tests/dependency_direction.rs`, its markers only.
- [`docs/SPECIFICATION.md`](../../SPECIFICATION.md), Q-8.
- Evidence: the traceability summary of the check-all runs of #310.

## Blocked by

- None (can start immediately)

## Mode

with the human.
[DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)
caps open unattended work at zero. Stop if Q-8's text no longer says what the tests decide: that
is a change of the specification, which is the human's.
