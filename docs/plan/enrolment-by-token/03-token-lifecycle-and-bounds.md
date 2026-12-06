# Ticket: Operators list and delete tokens, and every bound of a token holds

## What to build

The rest of the token's life on the Server with the filesystem store. `GET` lists the tokens
without their secrets, `DELETE` removes one at once, and both write the audit record. The issue
route refuses fields out of bounds. A token files at most `max_hosts` keys, a rejected one
included, and the queue bounds a token's pending requests as a bootstrap certificate's. Every
refusal on the enrolment listener counts in the admission throttle and says nothing of why. A
fuzz target reads the listener's request head.

## Acceptance criteria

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

## Read first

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

## Blocked by

- docs/plan/enrolment-by-token/01-server-admits-token-request.md

## Mode

unattended:
- tests decide every criterion above;
- its scope is the Server's token record and listener, and a wrong result costs one revert;
- it touches nothing the harness record keeps with the human;
- a red check or the review notices a wrong result, and the tests above prove it right;
- stop: after three attempts at one failing criterion, or once a criterion needs a decision the
  record does not make, the session leaves its state here and hands off.
