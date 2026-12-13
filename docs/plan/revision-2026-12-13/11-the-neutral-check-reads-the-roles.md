# Ticket: The neutral check of a library reads this project's roles

## What to build

`a_library_documents_itself_without_this_project` does not read this project's roles, the Server
and the Client, in a library's doc comments; the first review of #310 found such comments, a lesser
finding. The words are generic too, so the check reads them as roles only where they are
capitalised as this project writes them, or as the human names.

## Acceptance criteria

- [ ] Given a doc comment of a `hivevm-` library that names "the Server" or "the Client" as a
      role, when the structural test runs, then it fails.
- [ ] Given the libraries as they stand, when it runs, then it passes, or the hand-off lists
      each comment reworded.
- [ ] The self-test shows a role found.
- [ ] `scripts/check-all.sh` is green.

## Read first

- Touches: `crates/fleet-core/tests/dependency_direction.rs`, and doc comments under
  `crates/hivevm-*/`.
- [DEV-ten-crates-drivers-apart](../../adr/DEV-ten-crates-drivers-apart.md).
- Evidence: the line of 2026-12-13 in the process backlog entry, which the human kept as a ticket
  in the deep revision of 2026-12-13.

## Blocked by

- None (can start immediately)

## Mode

with the human.
[DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)
caps open unattended work at zero. Stop for the human's list of words before the check.
