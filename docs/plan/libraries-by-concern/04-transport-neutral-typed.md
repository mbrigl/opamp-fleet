# Ticket: `hivevm-transport` has typed errors, a neutral rustdoc, and re-exports nothing

## What to build

`hivevm-transport` joins the structural test's list. Its string errors become typed, its rustdoc
(about 170 lines that cite the record) is neutral, and it drops its re-export of
`tokio_tungstenite`'s connector; each caller names `tokio_tungstenite` itself. The structural
test gains the rule that no library has a `pub use` of a dependency's crate.

## Acceptance criteria

- [ ] Given `hivevm-transport` on the structural test's list, when the test runs, then it passes.
- [ ] Given a library on the list, when it gains `pub use <a dependency's crate>::…`, then the
      structural test fails naming the crate and the line. A case shows that it fails.
- [ ] Given `hivevm-transport` built without a feature, when its dependencies are listed, then it
      has none, as before.
- [ ] Given the transport's tests and the application suites, when they run, then each passes with
      no expectation changed but a moved type's name, and every message the programs print reads
      as before.

## Read first

- Touches: `crates/hivevm-transport/`, the callers of `hivevm_transport` in
  `crates/hivevm-opamp-connect/` and the programs,
  `crates/fleet-core/tests/dependency_direction.rs`.
- DEV-ten-crates-drivers-apart §26, §27, §29 and §31; DEV-timed-waits-need-reasons;
  SEC-tls13-bounded-input-capped-waits.
- The golden path: ticket 01's error enums and its test.

## Blocked by

- docs/plan/libraries-by-concern/01-tls-neutral-and-typed.md

## Mode

with the human: every ticket of this project is.
