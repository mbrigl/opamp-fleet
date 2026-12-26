# Ticket: The Server's and the Client's audit verify read a changing record again in one place

## What to build

`server audit-verify` and `supervisor audit verify` both read a record that a running program may
be writing, without a lock. Each holds its own copy of what follows:

- the read that is made once more, 100 ms later, where the first read breaks:
  `verify_in` and `verify_after` with `REREAD_AFTER` in
  `crates/fleet-server/src/stores/fs/audit.rs`, and `verify`, `verify_after` and `REREAD_AFTER` in
  `crates/fleet-agent/src/observability/audit.rs`;
- the walk of a torn end that an `audit.chain_broken` closes, naming `last_whole`:
  `crates/fleet-server/src/domain/audit/walk.rs` for the Server, and `walk` in the Client's module
  (SEC-audit-records-chained §3 and §21).

The fault was met twice. A Server that wrote its last line while `server audit-verify` read it
had a whole record reported broken. The fix (f058dbb3c) read again only on a cut last line, and
the review of #338 had it reworked to read again on every break (867b6e9c8). The Client had the
same fault, which needed a backlog entry and ticket 02 of `backlog-2026-12-22` two days later
(59e693ca3). The review of #338 also found that the copies already answer a dropped file
differently: the Server passes over a file a rotation deleted after the listing, and the Client
reads the record again. The convention "A rule two paths apply is one function" of
`docs/CONVENTIONS.md` asks for one function.

After this ticket the reading again lives in one function of `crates/fleet-core/src/audit_chain.rs`,
beside the chain's link the two records already share. Both commands call it. So does the walk of a
torn end that an `audit.chain_broken` closes, where its two clauses say the same. What each
clause decides differently stays with its record: the Server's checkpoints, chains and
`audit.pruned`, and the Client's `audit.file_dropped`. A difference the session finds between
the copies that no clause decides goes to the human, not into the code.

## Acceptance criteria

- [ ] Given a record whose last line is half written during the first read, when either
      `server audit-verify` or `supervisor audit verify` runs, then it reads the record once more
      and reports what the second read finds, through the one function of `fleet_core::audit_chain`.
- [ ] Given a torn last line closed by an `audit.chain_broken` that names the last whole entry,
      when either command walks the record, then it holds; given one that names another entry,
      then the command names the line, as the tests of both modules decide today.
- [ ] Given the tests
      `a_record_that_changes_while_it_is_read_is_read_again_before_a_break_is_reported` of both
      modules and `a_file_a_rotation_deleted_after_the_listing_is_passed_over`, when they
      run, then they stay green, and a test of the shared function in `audit_chain.rs` fails
      where its second read is disabled.
- [ ] Given `crates/fleet-core/tests/dependency_direction.rs`, when it runs, then `audit_chain`
      keeps its role, and neither program crate holds a second copy of the reading again.

## Read first

- Touches: `crates/fleet-core/src/audit_chain.rs`, `crates/fleet-server/src/stores/fs/audit.rs`,
  `crates/fleet-server/src/domain/audit/walk.rs`, `crates/fleet-agent/src/observability/audit.rs`
- SEC-audit-records-chained, clauses 3, 8, 21 and 22, and its *Enforcement* for the tests it
  names; DEV-crates-cut-by-concern for what `fleet-core` may hold.
- `docs/CONVENTIONS.md`: "A rule two paths apply is one function", "A test fails where what it
  decides is gone".
- The hand-off of #338 (e7ad8f5b5), its *Review* section, for the review's note on a dropped file.

## Blocked by

- None (can start immediately)

## Mode

with the human.
[DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)
runs nothing unattended. Stop for the human's choice where the two copies answer an input
differently and no clause of SEC-audit-records-chained decides which is right, or after two red
runs of the gate on the same cause.
