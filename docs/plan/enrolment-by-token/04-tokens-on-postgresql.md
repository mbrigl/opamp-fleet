# Ticket: Tokens live in PostgreSQL, and several instances never overfill one

## What to build

The PostgreSQL adapter of the token record, with its table in the schema. Every instance admits
the same tokens, sees a deletion at once, and counts the keys a token files in one atomic step, so
`max_hosts` holds across instances. The several-instances documentation names the tokens.

## Acceptance criteria

- [ ] Given the store contract tests, when they run against both stores, then the token record
      passes them on each.
- [ ] Given two instances on one database and a token with `max_hosts = 1`, when two hosts ask at
      once through different instances, then exactly one request is filed.
- [ ] Given a token deleted through one instance, when a host asks through another, then it answers
      `401`.
- [ ] Given a Server moved from files to PostgreSQL with the import, when it starts, then its
      tokens come along.

## Read first

- Touches: `crates/fleet-server/src/postgres/schema.rs`, a new token adapter under
  `crates/fleet-server/src/postgres/`, `crates/fleet-server/src/postgres/import.rs`,
  `crates/fleet-server/src/enrolment_token.rs`, `crates/fleet-server/tests/instances.rs`,
  `docs/manual/server.md`.
- The record: [SEC-enrolment-by-token §7](../../adr/SEC-enrolment-by-token.md);
  SRV-state-stores-contract-pair;
  SRV-instance-opens-chosen-planes.
- Golden path: the PostgreSQL adapter of the bootstrap certificates and the enrolment queue.
- Seam: the store contract tests and the several-instances tests.

## Blocked by

- docs/plan/enrolment-by-token/03-token-lifecycle-and-bounds.md

## Mode

unattended:
- tests decide every criterion above;
- its scope is one adapter and its table, and a wrong result costs one revert;
- it touches nothing the harness record keeps with the human;
- the store contract and several-instances tests notice a wrong result;
- stop: after three attempts at one failing criterion, or when the schema needs a migration the
  record does not decide, the session hands off.
