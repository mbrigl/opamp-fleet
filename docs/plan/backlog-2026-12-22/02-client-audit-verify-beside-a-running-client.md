# Ticket: `supervisor audit verify` reads a running Client's record right

## What to build

The Client's `audit verify` reads the record once more where the first read meets a torn last line
or misses a listed file, as `server audit-verify` does. This lands the backlog entry
`client-audit-verify-beside-a-running-client.md` and deletes it.

## Acceptance criteria

- [ ] Given a whole record whose last line is being appended during the first read, when the
      command verifies it, then it reports the record whole.
- [ ] Given a record whose oldest listed file is dropped during the first read, when the command
      verifies it, then it reports what the second read finds, and no "not found".
- [ ] Given a record that is broken, when the command verifies it, then it reports the break, as
      before.

## Read first

- Touches: `crates/fleet-agent/src/observability/audit.rs`, `crates/fleet-agent/src/main.rs`,
  `docs/backlog/client-audit-verify-beside-a-running-client.md`
- The golden path: `verify_in` in `crates/fleet-server/src/stores/fs/audit.rs`.

## Blocked by

- None (can start immediately)

## Mode

unattended: the criteria are decidable by tests; stop after two red gate runs on the same cause
and hand off.
