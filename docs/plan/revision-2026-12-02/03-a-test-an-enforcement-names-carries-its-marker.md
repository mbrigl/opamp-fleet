# Ticket: A check refuses a test an Enforcement names without that record's marker

## What to build

`scripts/check-traceability.sh` checks that each test an accepted record's *Enforcement* names in
backticks exists. It does not check that the test carries that record's `Verifies:` marker.
DEV-six-crates-tokio-axum-socket2's *Enforcement* said that its tests carry its marker. Seven
did not, and a review found them (5b559150b). Ticket 12 of 2026-11-30 lists the opposite case,
a marked test that no *Enforcement* names.

The check is the template's script, and a template finding about it is drafted. Until the
template takes it up, the project decides the rule in a check of its own. The rule:

- each test name an accepted record's *Enforcement* writes in backticks, which names a test
  function, must carry a `Verifies:` marker that cites that record;
- a record that names a test of another record's on purpose says so in the same list item, in a
  form the check reads.

The check runs in `scripts/check-all.sh` and in CI. It takes the form the project's other
checks over the tree take: a structural test, or a project script.

## Acceptance criteria

- [ ] Given an accepted record whose *Enforcement* names a test without its marker, when the
  check runs, then it fails and names the record and the test.
- [ ] Given the tree at the head of this ticket, when the check runs, then it passes, or each
  standing finding is fixed by a marker in the same branch.
- [ ] Given a proposed or superseded record, when the check runs, then it reads none of its
  names.

## Read first

- Touches: the project's checks over the tree, `scripts/check-all.sh`, the test files whose
  markers it adds
- [NUC-decisions-cite-tests](../../adr/NUC-decisions-cite-tests.md), *Decision* and
  *Enforcement*.
- `scripts/check-traceability.sh`, its fifth check, for how it reads the names.
- `docs/CONVENTIONS.md`, "A structural test reads the syntax, never words".

## Blocked by

- None (can start immediately)

## Mode

unattended:

- the check's self-test decides the criteria;
- a wrong result costs one revert, since only checks and markers change;
- it touches no file the harness record keeps with the human.

Stop: more than ten standing findings, or a finding whose fix is not a marker. The session then
hands off the list.
