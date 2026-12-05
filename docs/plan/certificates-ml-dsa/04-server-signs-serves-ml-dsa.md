# Ticket: The Server serves both chains, signs by key kind, and queues a move without a known predecessor

## What to build

`server.toml` gains `[tls] cert_file_ml_dsa` and `key_file_ml_dsa`, and `[client_ca]
cert_file_ml_dsa` and `key_file_ml_dsa`, with the startup refusals of the record. The Agent plane
serves both chains and verifies both kinds of client certificate; the Operator plane is
unchanged. The local CA signs a request for an ML-DSA-65 key with the ML-DSA client CA and a
classical request with the classical one, and answers `BadRequest` where the kind has no CA. It
signs an ML-DSA renewal only from a predecessor in its register; any other ML-DSA request from a
member joins the pending queue for an operator. The member check, the revocation list, the
Gateways' list and the audit of a signature hold for ML-DSA certificates. `server pki status`
and the running Server's watch read every CA of a bundle and the new files.

## Acceptance criteria

- [ ] Given a Server with both pairs and both client CAs, when a classical client connects, then
      it is admitted over the classical chain as today, and the Go interop agent still connects.
- [ ] Given that Server, when a client with an ML-DSA anchor and an ML-DSA host certificate
      connects, then it is admitted as a member over ML-DSA chains on both sides.
- [ ] Given a classical member whose certificate the Server signed, when its renewal request
      carries an ML-DSA-65 key and a proof signed with its classical key, then the Server signs it
      with the ML-DSA CA for that host, and the register names the predecessor.
- [ ] Given a member whose certificate an operator provisioned, when it sends an ML-DSA renewal
      request, then the request joins the pending queue under that certificate, with no window
      open, and is signed only once an operator approves it, carrying the host and subject values
      a renewal carries.
- [ ] Given that request rejected, when the member sends it again, then it is refused as a
      rejected key is today, and the member keeps its certificate.
- [ ] Given a renewal proof signed with an ML-DSA-65 key, when the Server checks it, then it
      holds, and the predecessor chain in the register follows it.
- [ ] Given a request of a kind with no CA configured, or for an ML-DSA-44 or ML-DSA-87 key, when
      it arrives, then the Server answers `BadRequest` naming why and signs nothing.
- [ ] Given a revoked ML-DSA certificate, when its holder connects, then it is refused, and an
      open session it admitted is closed with `revoked`.
- [ ] Given each refusal of clause 6 of the record, when the Server starts, then it refuses,
      naming the keys; and given a build without the feature, an `_ml_dsa` key fails the start
      naming the feature.
- [ ] Given `client_ca_file` with an ML-DSA CA named as a classical CA there, when the Server
      starts, then it refuses, naming the file; and given two classical CAs of one subject, as a
      move to new CA keys holds, it starts.
- [ ] Given a configuration without an ML-DSA pair whose `[client_ca]` CA is not in
      `client_ca_file`, when the Server starts, then it starts as today.
- [ ] Given `client_ca_file` and `server-ca.pem` bundles, when `server pki status` runs and the
      Server watches its certificates, then the end of every CA in each bundle is read and
      judged.
- [ ] Given every existing Server test, when it runs in both builds, then it passes unchanged.

## Read first

- Touches: `crates/fleet-server/src/config.rs`, `crates/fleet-server/src/tls.rs`,
  `crates/fleet-server/src/ca.rs`, `crates/fleet-server/src/fleet/approval.rs`,
  `crates/fleet-server/src/enrolment.rs`, `crates/fleet-server/src/pki.rs`,
  `crates/fleet-core/src/ending/read.rs`, `crates/fleet-server/src/listen.rs`,
  `crates/fleet-server/Cargo.toml`, `config/server.toml`,
  `crates/fleet-server/tests/mutual_tls.rs`, `crates/fleet-server/tests/pki_cli.rs`,
  `crates/fleet-agent/tests/interop_opamp_go.rs`, `docs/manual/server.md`,
  `docs/ARCHITECTURE.md`, `CHANGELOG.md`.
- The record: [SEC-agent-plane-ml-dsa-chains](../../adr/SEC-agent-plane-ml-dsa-chains.md)
  clauses 4 to 10, 14 and 21;
  [SEC-admission-by-client-certificate §5](../../adr/SEC-admission-by-client-certificate.md) to
  [SEC-admission-by-client-certificate §8](../../adr/SEC-admission-by-client-certificate.md),
  [SEC-admission-by-client-certificate §26](../../adr/SEC-admission-by-client-certificate.md) to
  [SEC-admission-by-client-certificate §28](../../adr/SEC-admission-by-client-certificate.md),
  [SEC-admission-by-client-certificate §38](../../adr/SEC-admission-by-client-certificate.md) and
  [SEC-admission-by-client-certificate §40](../../adr/SEC-admission-by-client-certificate.md);
  [SEC-bootstrap-certificates-and-enrolment §9](../../adr/SEC-bootstrap-certificates-and-enrolment.md)
  to
  [SEC-bootstrap-certificates-and-enrolment §11](../../adr/SEC-bootstrap-certificates-and-enrolment.md);
  [OPS-operator-program-fleetctl §6](../../adr/OPS-operator-program-fleetctl.md) and
  [OPS-operator-program-fleetctl §21](../../adr/OPS-operator-program-fleetctl.md).
- Golden path: how `[client_ca]` loads its key and how `server_tls` builds the Agent plane's
  material; the existing rotation to new CA keys; the pending queue of enrolment.
- Seam: the Server's mutual-TLS, renewal and enrolment tests, and the unit tests of `ca.rs`.

## Blocked by

- docs/plan/certificates-ml-dsa/02-opamp-client-trust-rule.md
- docs/plan/certificates-ml-dsa/03-core-ml-dsa-keys-requests.md

## Mode

with the human — nothing runs unattended
([DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)).
Stop: if an existing Server test has to change, or the signer port has to change its shape, the
session hands off with a note under `.scratch/`.
