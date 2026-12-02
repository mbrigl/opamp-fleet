# Ticket: A check refuses a test that reads the tree's source without the structural mark

## What to build

`scripts/check-rust.sh` runs the structural tests before the workspace's build, so that a
refusal fails early. It finds them by their first line, `//! Structural:`. Before that mark, a
hand-kept list missed five or more tests (the hand-off of ticket 10 of 2026-11-30). Today
five test files that read the tree through `CARGO_MANIFEST_DIR` carry no mark. The hand-off
left four of them out on purpose and gave no reason in the tree.

A check reports a test file that reads the tree's source or configuration and carries no mark.
A file left out on purpose carries a comment the check reads, with its reason.

## Acceptance criteria

- [ ] Given a test file that reads a file under `crates/` through `CARGO_MANIFEST_DIR` and has no
  `//! Structural:` line, when the check runs, then it fails and names the file.
- [ ] Given the tree, when the check runs, then each of the five files today carries either the
  mark or the comment with its reason.
- [ ] Given a test that reads only a fixture it wrote, when the check runs, then it passes.

## Read first

- Touches: `scripts/check-rust.sh`, its self-test, the five test files
- `docs/CONVENTIONS.md`, "A structural test reads the syntax, never words".
- `git show` of the commits of ticket 10 of 2026-11-30 in #257, for how the mark was chosen.

## Blocked by

- None (can start immediately)

## Mode

unattended:

- the self-test decides the criteria;
- a wrong result costs one revert;
- it touches no file the harness record keeps with the human.

Stop: the check's rule cannot tell a fixture from the tree's source by the syntax alone. The
session then hands off its candidates.
