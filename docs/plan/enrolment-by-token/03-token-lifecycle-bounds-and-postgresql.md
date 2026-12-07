# Ticket: Operators list and delete tokens, every bound of a token holds, and tokens live in PostgreSQL too

## What to build

This ticket folds two slices into one session, at the human's request (2026-12-06), to save a
review and its checks.

### Operators list and delete tokens, and every bound of a token holds

The rest of the token's life on the Server with the filesystem store. `GET` lists the tokens
without their secrets, `DELETE` removes one at once, and both write the audit record. The issue
route refuses fields out of bounds. A token files at most `max_hosts` keys, a rejected one
included, and the queue bounds a token's pending requests as a bootstrap certificate's. Every
refusal on the enrolment listener counts in the admission throttle and says nothing of why. A
fuzz target reads the listener's request head.

### Tokens live in PostgreSQL, and several instances never overfill one

The PostgreSQL adapter of the token record, with its table in the schema. Every instance admits
the same tokens, sees a deletion at once, and counts the keys a token files in one atomic step, so
`max_hosts` holds across instances. The several-instances documentation names the tokens.

## Acceptance criteria

### Operators list and delete tokens, and every bound of a token holds

- [ ] Given issued tokens, when the operator lists them, then each shows its id, subject, end,
      `max_hosts` and the number of keys it filed, and no secret.
- [ ] Given a token, when the operator deletes it, then the next request with it answers `401`, and
      requests it filed before stay in the queue.
- [ ] Given an issue request with `validity_days` outside 1 to 90, `max_hosts` outside 1 to 1024, or
      a subject that breaks the six-attribute rule, when it arrives, then the Server answers `400`
      naming the field.
- [ ] Given a token with `max_hosts = 2` that has filed two keys, one of them rejected, when a third
      key asks, then the Server answers `401`; a re-sent CSR of a filed key is still admitted.
- [ ] Given a token that has ended, when a request uses it, then the Server answers `401`.
- [ ] Given refused tokens from one address, when they pass the throttle's limit, then the address
      is throttled as for failed handshakes.
- [ ] Given an `Authorization` header longer than 256 bytes, when it arrives, then the Server
      refuses it unread.
- [ ] Given the audit record, when a token is issued or deleted, then it holds
      `enrolment.token_issued` or `enrolment.token_deleted` with the id and never the secret.
- [ ] Given the fuzz target for the request head, when CI runs the fuzz targets, then it runs.

### Tokens live in PostgreSQL, and several instances never overfill one

- [ ] Given the store contract tests, when they run against both stores, then the token record
      passes them on each.
- [ ] Given two instances on one database and a token with `max_hosts = 1`, when two hosts ask at
      once through different instances, then exactly one request is filed.
- [ ] Given a token deleted through one instance, when a host asks through another, then it answers
      `401`.
- [ ] Given a Server moved from files to PostgreSQL with the import, when it starts, then its
      tokens come along.

## Read first

### Operators list and delete tokens, and every bound of a token holds

- Touches: `crates/fleet-server/src/enrolment_token.rs`, `crates/fleet-server/src/api.rs`,
  `crates/fleet-server/src/operator_cases.rs`, `crates/fleet-server/src/agent_cases.rs`,
  `crates/fleet-server/src/throttle.rs`, `crates/fleet-server/src/enrolment.rs`,
  `crates/fleet-server/src/audit.rs`, `crates/fleet-server/tests/rest_api.rs`, `fuzz/`.
- The record: [SEC-enrolment-by-token §2](../../adr/SEC-enrolment-by-token.md),
  [SEC-enrolment-by-token §3](../../adr/SEC-enrolment-by-token.md),
  [SEC-enrolment-by-token §4](../../adr/SEC-enrolment-by-token.md),
  [SEC-enrolment-by-token §5](../../adr/SEC-enrolment-by-token.md); SEC-append-only-audit-record;
  SEC-tls13-bounded-input-capped-waits; SEC-admission-by-client-certificate on the throttle.
- Golden path: the bootstrap-certificate routes and their audit entries; an existing fuzz target
  such as the one for `pkcs12`.
- Seam: the Server's REST and listener integration tests; `scripts/check-fuzz-targets.sh`.

### Tokens live in PostgreSQL, and several instances never overfill one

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

- docs/plan/enrolment-by-token/01-server-admits-token-request.md

## Mode

unattended:
- tests decide every criterion above;
- its scope is the Server's token record, its listener bounds and its two store adapters, and a
  wrong result costs one revert;
- it touches nothing the harness record keeps with the human;
- a red check, the store contract and several-instances tests, or the review notice a wrong
  result;
- stop: after three attempts at one failing criterion, once a criterion needs a decision the
  record does not make, or when the schema needs a migration the record does not decide, the
  session leaves its state here and hands off.
