# Ticket: A quality goal names what the audit records give an operator

## What to build

A drafted change of `docs/SPECIFICATION.md` for the human, who owns it. The spec
`backlog-2026-12-22` named "Q-1 (an audit record an operator can trust)" as served by its tickets
01 and 02, the failed start that closes the record and `supervisor audit verify` beside a running
Client. Q-1 reads "Secure by default" and names no record. No criterion of the specification names
the audit records either. The *Threats & Forbidden Actions* section counts "its audit record" among
the assets, and SEC-audit-records-chained decides 23 clauses for the Server's and the Client's
records. The work moved past the criteria: in the 35 files whose tests cite
SEC-audit-records-chained, six tests cite a criterion, five Q-2 for their bounds and one Q-6 for
a refused downgrade. None cites a criterion for what the record shows.

Draft, for the human to take, change, or decline, a ninth quality goal:

- **Q-9** — **A security decision leaves a trace.** The Server and each Client shall append every
  security decision they take to a record of their own, each entry chained on the one before by
  its hash. `server audit-verify`, `server-ha audit-verify` and `supervisor audit verify` shall
  pass a whole record, also while its program writes it, and name the first line of a record in
  which an entry was changed or removed, or its end cut off.

The accepted ADRs the change moves: none of their decisions. The tests that decide the walk would
add `Q-9` to their `Verifies:` lines: `verify_names_the_first_line_that_breaks_the_chain` and
`a_record_that_changes_while_it_is_read_is_read_again_before_a_break_is_reported` in
`crates/fleet-agent/src/observability/audit.rs`, the second of these and the walk's tests in
`crates/fleet-server/src/stores/fs/audit.rs` and `crates/fleet-server/src/domain/audit/walk.rs`,
and a test of `server-ha audit-verify` on PostgreSQL. The human may rather widen Q-1, or decide
that the record serves no criterion; then the spec's claim of Q-1 was wrong, and nothing else
changes.

## Acceptance criteria

- [ ] Given the draft, when the human decides, then `docs/SPECIFICATION.md` carries the text the
      human chose, or this ticket is deleted with the human's reason.
- [ ] Given a new or changed criterion, when `nuc check` runs its traceability rules, then a test
      cites it.

## Read first

- Touches: `docs/SPECIFICATION.md`, the `Verifies:` lines of the tests named above
- SEC-audit-records-chained, its *Context* on what a chain on a host can and cannot show;
  NUC-documents-are-fixed §2: the specification is the human's.

## Blocked by

- None (can start immediately)

## Mode

with the human: the specification is the human's to change (NUC-documents-are-fixed §2).
