# Ticket: Checks hold the tests an Enforcement names, a moved wait, and the width of added comments

## What to build

Three findings that reviews raised again and again become checks, each reporting only what a
change adds, so today's tree passes:

- **Enforcement names only tests that exist.** Every backticked test name in the *Enforcement* of
  an accepted ADR is a `fn` in the tree, and where the text names the test's file, the test is in
  that file.
- **A moved wait is not a new wait.** `scripts/sensor-timed-waits.sh` reads a timed wait that a
  change moves to another file, unchanged in its text, as moved, and asks no reason for it.
- **Comment width.** A comment or doc line that a change adds to Rust or shell code fits 100
  columns, unless it holds a link or a path that does not fit. `docs/CONVENTIONS.md` states the
  rule.

## Acceptance criteria

- [ ] Given an accepted ADR whose *Enforcement* names a test that no file defines, when the check
  runs, then it fails naming the ADR, the line and the test.
- [ ] Given an *Enforcement* that names a test and a file, when the test lives in another file,
  then the check fails naming both.
- [ ] Given today's tree, when the check runs, then it passes.
- [ ] Given a commit range that moves a test file with a `sleep` to another path, its text
  unchanged, when the timed-waits sensor runs, then it reports no added wait; and a wait whose
  text changed is still reported.
- [ ] Given a commit range that adds a 101-column comment line, when the width check runs, then
  it reports the file and line; a line that already stood before is not reported.
- [ ] Each check has self-test cases of its passing and failing branches.

## Read first

- Touches: `scripts/check-traceability.sh` or a new script beside it, its self-test,
  `scripts/sensor-timed-waits.sh`, `scripts/test-sensor-timed-waits.sh`, `scripts/check-all.sh`,
  `docs/CONVENTIONS.md`.
- The spec's lines on the *Enforcement*, the timed-waits sensor and the comment width.
- `docs/adr/DEV-timed-waits-need-reasons.md` (what the sensor decides),
  `NUC-decisions-cite-tests` (what a citation is).
- Golden path: the range handling of `scripts/sensor-timed-waits.sh`.

## Blocked by

- None (can start immediately)

## Mode

with the human. DEV-maintainer-decides-agents-implement §5 sets the cap on open unattended agent
work at zero, so no ticket may run unattended. Otherwise, each criterion is decided by a self-test
or by today's tree. Stop: a check that cannot tell a test name from other backticked text without a
rule the record does not state hands off with its false positives listed here.
