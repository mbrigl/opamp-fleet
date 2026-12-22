# Ticket: a check that reads sources by path fails on a crate it neither reads nor exempts

## What to build

The four checks the revision of 2026-12-20 named list the crates of the workspace. Each fails on a
crate it neither reads nor names as exempt. This lands the first line of
`docs/backlog/process-candidates-of-light-revisions.md` and deletes it.

## Acceptance criteria

- [ ] Given a workspace crate that one of the four checks neither reads nor exempts, when the
      check runs, then it fails naming the crate.
- [ ] Given `main` as it is, when each check runs, then it passes, with every crate read or
      exempt by name.

## Read first

- Touches: `scripts/host/github/check-build-hardening.sh` and its self-test,
  `crates/fleet-core/tests/dependency_direction.rs` (`the_stores_declare_no_port`, the reader of a
  certificate request in `trust/ca.rs`, the shared lookups of `attribute_reads.rs`)
- Whether a script is the template's: a template script is not changed; such a check is named in
  the hand-off instead.

## Blocked by

- None (can start immediately)

## Mode

unattended: decidable by the checks' self-tests; stop after two red gate runs on the same cause.
