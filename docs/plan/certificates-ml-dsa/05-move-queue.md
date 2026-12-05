# Ticket: A move not signed at once waits in the pending queue for an operator, one entry per Host

## What to build

Ticket 04 refuses every move it does not sign at once. This ticket files them instead, under a Host:
a further move of a Host rooted in an approved enrolment under that Host, any other under the Host
derived from its chain root's issuer and serial, never the Host a certificate names, with no
enrolment window open too. These are a move from a certificate outside the register, a move from a
chain not rooted in an approved enrolment, and every further move of a Host. A Host holds one entry;
a newer move replaces the older, and an approval or rejection of the replaced id is answered `404`.
An entry expires when the renewed certificate ends, is revoked or no longer chains to
`client_ca_file`, and it outlives a window's close. An approval checks the renewed certificate again
before it signs with the ML-DSA client CA as a renewal. A rejection is answered `BadRequest` on that
request and closes no connection. `GET /api/v1/enrolments` and the Enrolments tab show every entry's
`kind` (`enrolment` or `move`); a move shows `renews_serial`, `renews_fingerprint` and
`renews_not_after_ms`, its Host and the values the approval carries, and no bootstrap fields. Both
stores persist the new fields, and the PostgreSQL migration names the release before as the oldest
Server that understands it. The audit names the `kind`.

## Acceptance criteria

- [ ] Given a member whose certificate an operator provisioned, when it sends an ML-DSA renewal
      request with no window open, then the request is listed with the `kind` `move` and its
      `renews_*` fields, and is signed only once an operator approves it, carrying the host and
      subject values a renewal carries.
- [ ] Given a certificate minted outside the register and renewed once classically, when its
      holder moves, then the move waits in the queue.
- [ ] Given a Host's certificate A whose key an adversary renewed classically to A' and moved
      from, when the real host moves from A, then the move waits in the queue as a further move of
      the Host.
- [ ] Given a minted certificate whose SAN names a registered Host, when its holder moves, then
      the move waits under the Host derived from its root's issuer and serial, and the registered
      Host's own first move is still signed at once.
- [ ] Given such a minted move waiting, when the registered Host's real host sends a further move
      later, then the minted entry neither replaces nor blocks it.
- [ ] Given a pending move of a Host, when a newer move of the same Host arrives, then it replaces
      the older entry, and an approval of the older id is answered `404`.
- [ ] Given a pending move, when a window opens and closes, then the entry stays; and when the
      renewed certificate ends, is revoked, or its CA leaves `client_ca_file`, then the entry
      expires.
- [ ] Given a pending move whose renewed certificate was revoked after it was filed, when an
      operator approves it, then nothing is signed.
- [ ] Given a pending move, when an operator rejects it, then the Server answers the request
      `BadRequest`, the member's connection stays open, the member keeps its certificate, and the
      audit holds `enrolment.rejected` with the `kind` `move`.
- [ ] Given an approved move, when it is signed, then the audit holds `enrolment.approved` with the
      `kind` `move`.
- [ ] Given an enrolment entry, when the listing and the Enrolments tab show it, then it carries
      the `kind` `enrolment` and its fields as today.
- [ ] Given a pending move on either store, when the Server restarts, then the entry keeps its
      `kind`, its renewed certificate and its end; and an entry written before this release reads
      as an enrolment.
- [ ] Given a full queue, when a move arrives, then it is answered as an enrolment beyond the
      bound is today.
- [ ] Given every existing enrolment test, when it runs in both builds, then it passes, changed
      only by the added fields.

## Read first

- Touches: `crates/fleet-server/src/fleet/approval.rs`, `crates/fleet-server/src/enrolment.rs`,
  `crates/fleet-server/src/fs/enrolment.rs`, `crates/fleet-server/src/postgres/enrolment.rs`,
  `crates/fleet-server/src/postgres/schema.rs`, `crates/fleet-server/src/agent_cases.rs`,
  `crates/fleet-server/src/api.rs` and the OpenAPI document,
  `crates/fleet-server/static/index.html` (the Enrolments tab), `crates/fleet-server/src/ca.rs`,
  `crates/fleet-server/tests/`, `docs/manual/server.md`, `CHANGELOG.md`.
- The record: [SEC-agent-plane-ml-dsa-chains §14](../../adr/SEC-agent-plane-ml-dsa-chains.md),
  [SEC-agent-plane-ml-dsa-chains §19](../../adr/SEC-agent-plane-ml-dsa-chains.md) and
  [SEC-agent-plane-ml-dsa-chains §20](../../adr/SEC-agent-plane-ml-dsa-chains.md);
  [SEC-bootstrap-certificates-and-enrolment §9](../../adr/SEC-bootstrap-certificates-and-enrolment.md)
  and
  [SEC-bootstrap-certificates-and-enrolment §10](../../adr/SEC-bootstrap-certificates-and-enrolment.md);
  [SRV-state-stores-contract-pair §8](../../adr/SRV-state-stores-contract-pair.md) and
  [SRV-state-stores-contract-pair §9](../../adr/SRV-state-stores-contract-pair.md);
  [SRV-instance-opens-chosen-planes §16](../../adr/SRV-instance-opens-chosen-planes.md).
- Golden path: the pending queue of enrolment, its approval and its rejection, and an earlier
  PostgreSQL migration that adds columns.
- Seam: the enrolment tests of the Server, the shared store contract tests, and the UI's tests of
  the Enrolments tab where they exist.

## Blocked by

- docs/plan/certificates-ml-dsa/04-server-signs-serves-ml-dsa.md

## Mode

with the human — nothing runs unattended
([DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)),
and the queue is the guard against a certificate minted, or a key recovered, with a quantum
computer.
