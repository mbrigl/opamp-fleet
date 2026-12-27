# Ticket: one function decides that a check by path names every crate

## What to build

A check that reads sources by path finds a crate it neither reads nor exempts by one function,
`source::crates_left_out` of `crates/fleet-server/tests/source/mod.rs`. Today the PEM-reader test
of `crates/fleet-server/src/trust/ca.rs`, `no_code_reads_a_request_through_another_pem_reader`,
carries an inline copy of it, and the two tests that read the Server's two crates write the same
list of exempt crates twice (`attribute_reads.rs` and `dependency_direction.rs`). The convention
"A rule two paths apply is one function" of `docs/CONVENTIONS.md` asks for one.

Evidence: the review of #357 (backlog-2026-12-22, ticket 03) named the inline copy and the lists
written three times, and left them for this revision.

## Acceptance criteria

- [ ] Given the PEM-reader test, when it decides which crates it reads, then it calls
      `source::crates_left_out` and holds no loop of its own over `crates/`.
- [ ] Given a crate added under `crates/` that neither the PEM-reader test reads nor exempts, when
      the test runs, then it fails and names the crate, as before.
- [ ] Given the two tests that read only `fleet-server` and `fleet-server-ha`, when they name the
      crates they exempt, then that list is written once, in `source`, and both read it.
- [ ] Given a crate added under `crates/`, when the three tests run, then each fails until the
      crate is read or exempt, since each calls `source::crates_left_out`, which the self-test
      `a_check_by_path_names_every_crate` pins.

## Read first

- Touches: `crates/fleet-server/src/trust/ca.rs`, `crates/fleet-server/tests/source/mod.rs`,
  `crates/fleet-server/tests/attribute_reads.rs`, `crates/fleet-core/tests/dependency_direction.rs`
- `docs/CONVENTIONS.md`: "A rule two paths apply is one function", "A test runs with the crate it
  decides" (the PEM-reader test may move into `crates/fleet-server/tests/` to reach `source`, or
  include it by `#[path]` under `#[cfg(test)]`, as `dependency_direction.rs` does).
- The `Verifies:` markers of the tests moved or changed stay as they read.

## Blocked by

- None (can start immediately)

## Mode

with the human:
[DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)
runs nothing unattended. Stop after two red runs of the gate on the same cause, and hand off with
the state here.
