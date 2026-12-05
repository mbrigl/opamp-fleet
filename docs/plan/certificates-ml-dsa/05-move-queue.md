# Ticket: A move without a known predecessor, or a second move, waits in the pending queue for an operator

## What to build

Ticket 04 refuses every move it does not sign at once. This ticket files them instead. A move from
a certificate the register does not hold, by issuer, serial and the SHA-256 of its public key, and
a second move from one certificate, join the pending queue under the certificate they renew, with
no enrolment window open too. One certificate holds one entry; a newer move replaces the older.
The entry expires when the certificate it renews ends. `GET /api/v1/enrolments` lists every entry
with a `kind` of `enrolment` or `move`, and a move with the renewed certificate's serial in place
of `bootstrap_serial`. An approval signs it with the ML-DSA client CA as a renewal; a rejection is
answered `BadRequest` on that request and closes no connection. Both are audited with their
`kind`.

## Acceptance criteria

- [ ] Given a member whose certificate an operator provisioned, when it sends an ML-DSA renewal
      request with no window open, then the request is listed with the `kind` `move` and the
      certificate's serial, and is signed only once an operator approves it, carrying the host and
      subject values a renewal carries.
- [ ] Given a certificate minted with a registered issuer and serial and another public key, when
      its holder sends an ML-DSA renewal request, then the request waits in the queue.
- [ ] Given a certificate that moved once, when an ML-DSA request renews it again, then the
      request waits in the queue and is listed as a second move.
- [ ] Given a pending move, when a newer move from the same certificate arrives, then it replaces
      the older entry, and the certificate holds one entry.
- [ ] Given a pending move, when the certificate it renews ends, then the entry expires.
- [ ] Given a pending move, when an operator rejects it, then the Server answers the request
      `BadRequest`, the member's connection stays open, the member keeps its certificate, and the
      audit holds `enrolment.rejected` with the `kind` `move`.
- [ ] Given an approved move, when it is signed, then the audit holds `enrolment.approved` with the
      `kind` `move`.
- [ ] Given an enrolment entry, when `GET /api/v1/enrolments` lists it, then it carries the `kind`
      `enrolment` and its fields as today.
- [ ] Given a full queue, when a move arrives, then it is answered as an enrolment beyond the
      bound is today.
- [ ] Given every existing enrolment test, when it runs in both builds, then it passes with only
      the added `kind` field.

## Read first

- Touches: `crates/fleet-server/src/fleet/approval.rs`, `crates/fleet-server/src/enrolment.rs`,
  `crates/fleet-server/src/fs/enrolment.rs`, `crates/fleet-server/src/postgres/enrolment.rs`,
  `crates/fleet-server/src/api.rs` and the OpenAPI document, `crates/fleet-server/src/ca.rs`,
  `crates/fleet-server/tests/`, `docs/manual/server.md`, `CHANGELOG.md`.
- The record: [SEC-agent-plane-ml-dsa-chains](../../adr/SEC-agent-plane-ml-dsa-chains.md)
  clauses 14 and 20;
  [SEC-bootstrap-certificates-and-enrolment §9](../../adr/SEC-bootstrap-certificates-and-enrolment.md)
  and
  [SEC-bootstrap-certificates-and-enrolment §10](../../adr/SEC-bootstrap-certificates-and-enrolment.md);
  [SRV-state-stores-contract-pair §9](../../adr/SRV-state-stores-contract-pair.md).
- Golden path: the pending queue of enrolment, its approval and its rejection.
- Seam: the enrolment tests of the Server and the shared store contract tests.

## Blocked by

- docs/plan/certificates-ml-dsa/04-server-signs-serves-ml-dsa.md

## Mode

with the human — nothing runs unattended
([DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)),
and the queue is the guard against a certificate minted with a recovered key.
