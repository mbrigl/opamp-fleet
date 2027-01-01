# Ticket: the token buckets and the password file come from the general libraries

## What to build

The Server and a Gateway count a sender in the token buckets of `hivevm-transport`. The Client and
the operator tool read a password file through `hivevm-nofollow`. Both count and read as before.
This is the tracer bullet of the spec: the first generic item that leaves the shared crate for a
general library, with an error type of that library.

## Acceptance criteria

- [ ] Given a sender's messages on the Server and on a Gateway, when they pass or exceed a bound,
      then they are counted and refused as today; the tests of the buckets pass at
      `hivevm_transport::rate` without a feature.
- [ ] Given a password file that is missing, too large, empty or not UTF-8, when the Client or the
      operator tool reads it, then it is refused with today's words; a pin of each message exists
      before the move.
- [ ] Given `hivevm_nofollow::password`, when it fails, then it returns an error type of
      `hivevm-nofollow`, which each program claims in its `leaves_cause`.
- [ ] Given `hivevm-transport` built without a feature, when `scripts/check-rust.sh` runs, then it
      still has no dependency.
- [ ] Given the shared crate, when the structural tests run, then it holds no `rate` and no
      `password`, and nothing names either at its old path.

## Read first

- Touches: `crates/fleet-core/src/rate.rs`, `crates/fleet-core/src/password.rs`,
  `crates/hivevm-transport/`, `crates/hivevm-nofollow/`, their callers in `crates/fleet-server/`,
  `crates/fleet-agent/` and `crates/fleet-tools/`,
  `crates/fleet-core/tests/dependency_direction.rs`, `docs/ARCHITECTURE.md`
-
  [DEV-communication-libraries-count-senders §11](../../adr/DEV-communication-libraries-count-senders.md),
  [DEV-client-server-own-repositories §10 and §11](../../adr/DEV-client-server-own-repositories.md),
  [SEC-client-secrets-kept-close](../../adr/SEC-client-secrets-kept-close.md).
- The golden path: how ticket 08 of step 1 moved `pkcs12` with its typed errors and claims.

## Blocked by

- None (can start immediately)

## Mode

with the human:
[DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)
runs nothing unattended.
