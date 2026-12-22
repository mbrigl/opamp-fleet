# Ticket: the traceability check reads a test placed in a list under its path

## What to build

The traceability check reads a test an ADR lists under a path as it reads "`name` in `path`", and
fails where the path does not hold it. This lands the second line of
`docs/backlog/process-candidates-of-light-revisions.md` and deletes it.

## Acceptance criteria

- [ ] Given an ADR that lists a test under a path that holds it, when the check runs, then it
      passes.
- [ ] Given an ADR that lists a test under a path that does not hold it, when the check runs, then
      it fails naming the ADR, the test and the path.
- [ ] Given the placements on `main` it then finds stale in accepted ADRs, when the ticket lands,
      then they are listed for the next normalization and kept from failing until then.

## Read first

- Touches: `scripts/check-traceability.sh`, `scripts/test-check-traceability.sh`
- NUC-decisions-are-proposed-then-accepted §6: an accepted ADR is not edited outside a
  normalization.

## Blocked by

- None (can start immediately)

## Mode

with the human: how the stale placements are kept from failing until the next normalization is the
human's to choose.
