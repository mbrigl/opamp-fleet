# Ticket: A check sees a program drop a library error's cause

## What to build

Since #316 a `hivevm-` library's error leaves its cause to `source()` and out of its message
([DEV-ten-crates-drivers-apart §31](../../adr/DEV-ten-crates-drivers-apart.md)). Each program
prints it through `fleet_core::error::with_causes`, which appends the causes for as long as the
program's `leaves_cause` claims the error that holds the next one. Each program keeps that list
by hand: `crates/fleet-agent/src/error.rs`, `crates/fleet-server/src/trust/error.rs` and
`crates/fleet-tools/src/error.rs`, with `fleet_core::error::pki_leaves_cause` for `hivevm-pki`.

Two ways drop a cause from what the Server, the Client or the operator tool prints, and no check
sees either:

- a library error type with a source that a program handles but its list does not claim, such as
  one added later;
- a program site that prints a library error with `to_string()` or `{e}` instead of through
  `with_causes`.

This ticket adds a check that fails on both, so that an operator never reads a message whose
cause was dropped.

## Acceptance criteria

- [ ] Given a public error type of a `hivevm-` library that carries a `#[source]` or `#[from]`
      field, when a program depends on that library and its `leaves_cause` does not claim the
      type, then the check fails and names the type and the program. A type the hand-off names as
      never reaching that program may stand in an allow-list with its reason.
- [ ] Given a program site that formats a library error of such a type without `with_causes`,
      when the check runs, then it fails and names the file and line, or the hand-off names why
      a structural test cannot decide it and what decides it instead.
- [ ] Given each failure above, when its self-test runs, then it shows the check finds one, as
      `the_message_check_finds_a_printed_source` does for the libraries.
- [ ] Given the existing tests that pin the programs' messages, when they run, then they pass
      unchanged; a site the check finds is fixed in the same change.
- [ ] `scripts/check-all.sh` is green.

## Read first

- Touches: `crates/fleet-core/tests/dependency_direction.rs`
  (`a_library_error_leaves_its_cause_to_the_source`, `the_message_check_finds_a_printed_source`),
  `crates/fleet-core/src/error.rs`,
  `crates/fleet-agent/src/error.rs`, `crates/fleet-server/src/trust/error.rs`,
  `crates/fleet-tools/src/error.rs`.
- [DEV-ten-crates-drivers-apart §31](../../adr/DEV-ten-crates-drivers-apart.md) and its
  *Enforcement*.
- Evidence:
  - the first review of #316 found two program sites that dropped a library error's cause (the
    private directories of the Client's staging and Gateway cache, the download client), and its
    sweep, made by removing the `Display` of the twelve library error types with a source,
    found nine more;
  - #316 names under *Unsure* that a type added later and not listed drops its cause unnoticed;
  - #317 could not confirm that each program's mapping covers every library error it handles.

## Blocked by

- None (can start immediately)

## Mode

with the human.
[DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)
caps open unattended work at zero. Stop for the human's choice when the second criterion cannot be
decided by a structural test, before writing a weaker check.
