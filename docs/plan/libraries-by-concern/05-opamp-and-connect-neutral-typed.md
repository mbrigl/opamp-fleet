# Ticket: `hivevm-opamp` and `hivevm-opamp-connect` read as libraries of their own

## What to build

Both join the structural test's list. `hivevm-opamp` keeps its typed errors and gets a neutral
rustdoc (with its three links into `docs/`). `hivevm-opamp-connect` gets typed errors and a
neutral rustdoc, and drops its re-export of `zeroize`'s buffer; each caller names `zeroize`
itself.

## Acceptance criteria

- [ ] Given `hivevm-opamp` and `hivevm-opamp-connect` on the structural test's list, when the test
      runs, then it passes.
- [ ] Given a secret a caller hands to `hivevm-opamp-connect`, when the caller builds it, then it
      sits in a zeroizing buffer as before.
- [ ] Given the core's tests, when they run, then `hivevm-opamp` still reads no clock and logs
      nothing, and its version is the Baseline's.
- [ ] Given the drivers' tests and the application suites, when they run, then each passes with no
      expectation changed but a moved type's name, and every message the programs print reads as
      before.

## Read first

- Touches: `crates/hivevm-opamp/`, `crates/hivevm-opamp-connect/`, their callers in
  `crates/fleet-agent/` and `crates/fleet-server/`,
  `crates/fleet-core/tests/dependency_direction.rs`.
- DEV-ten-crates-drivers-apart §1, §2, §17, §27, §30 and §31;
  SEC-secrets-wiped-client-copies-locked.
- The golden path: ticket 01's error enums and its test.

## Blocked by

- docs/plan/libraries-by-concern/04-transport-neutral-typed.md

## Mode

with the human: every ticket of this project is.
