# Ticket: `hivevm-pki` has typed errors, a neutral rustdoc, and opens no key file

## What to build

`hivevm-pki` joins the structural test's list. Its about 30 string errors become typed, its
rustdoc is neutral, and `issue::read_key` leaves it: the Server, the Client and the operator tool
each read the key file and hand the bytes over.

## Acceptance criteria

- [ ] Given `hivevm-pki` on the structural test's list, when the test runs, then it passes.
- [ ] Given `hivevm-pki`, when its shipped code is searched, then it holds no `std::fs` and no
      reading of a path.
- [ ] Given a key file the Server, the Client or the operator tool reads today, when it is missing,
      unreadable or holds no key, then the program prints the message it prints today, and the
      tests that pin those messages pass unchanged.
- [ ] Given the library's existing tests, when they run, then each passes with no expectation
      changed but a moved type's name.

## Read first

- Touches: `crates/hivevm-pki/`, `crates/fleet-server/src/trust/ca.rs`,
  `crates/fleet-agent/src/config/init.rs`, `crates/fleet-tools/src/pki.rs`, the other callers of
  `hivevm_pki`, `crates/fleet-core/tests/dependency_direction.rs`.
- DEV-ten-crates-drivers-apart §24, §27 and §31; DEV-post-quantum-in-tls-pki.
- The golden path: ticket 01's error enums in `hivevm-tls`.

## Blocked by

- docs/plan/libraries-by-concern/01-tls-neutral-and-typed.md

## Mode

with the human: every ticket of this project is.
