# Ticket: a Server that fails to start closes its audit record before it exits

## What to build

A Server whose start fails after its audit record began ends with its exit code 1 and its
reason. It closes the record first, so its signer is off the token when the process exits. This
lands the backlog entry `audit-signer-at-a-failed-start.md` and deletes it.

## Acceptance criteria

- [ ] Given a Server whose audit record signs on a token and whose listener's port is taken, when
      it starts, then it exits with code 1, logs the reason, and its signer has ended before the
      exit.
- [ ] Given the HA Server with the same fault, when it starts, then the same holds.
- [ ] Given a failed start before the audit record began, when it exits, then nothing changes.

## Read first

- Touches: `crates/fleet-server/src/program.rs`, `crates/fleet-server/src/stores/audit_log.rs`,
  `crates/fleet-server-ha/src/shared.rs`, `docs/backlog/audit-signer-at-a-failed-start.md`
- The close and its wait: `AuditLog::close` and `the_shutdowns_close_waits_for_the_signer_to_end`.
- Seam: the program tests that start the binary.

## Blocked by

- None (can start immediately)

## Mode

unattended: the criteria are decidable by tests; stop after two red gate runs on the same cause
and hand off.
