# Ticket: The Server serves both chains and signs a request with the CA of its key's kind

## What to build

`server.toml` gains `[tls] cert_file_ml_dsa` and `key_file_ml_dsa`, and `[client_ca]
cert_file_ml_dsa` and `key_file_ml_dsa`, with the startup refusals of the record. The Agent plane
serves both chains and verifies both kinds of client certificate; the Operator plane is unchanged.
The local CA signs a request for an ML-DSA-65 key with the ML-DSA client CA and a classical request
with the classical one, and answers `BadRequest` where the kind has no CA. It signs a Host's first
move at once when the register holds the renewed certificate, matched by issuer, serial and the
SHA-256 of its public key, and that certificate's chain of predecessors goes back to an enrolment an
operator approved. Until ticket 05 queues them, it answers every other move `BadRequest`, so nothing
it should not sign is signed. It answers `BadRequest` to an ML-DSA renewal of an ML-DSA certificate
the register does not hold. In every build, the default one included, it refuses a renewal of either
kind whose renewed certificate's issuer and serial the register holds under another key fingerprint,
and it takes a registered certificate's Host and subject values from the register, not from the
certificate. A renewal of a certificate the register does not hold takes the Host derived from its
issuer and serial, never the Host its SAN names. These harden today's classical renewal and get a
security entry under *Changed* in the changelog. The member check, the revocation list, the
Gateways' list and the audit of a signature hold for ML-DSA certificates. `server pki status` and
the running Server's watch read every CA of a bundle and the new files.

## Acceptance criteria

- [ ] Given a Server with both pairs and both client CAs, when a classical client connects, then
      it is admitted over the classical chain as today, and the Go interop agent still connects.
- [ ] Given that Server, when a client with an ML-DSA anchor and an ML-DSA host certificate
      connects, then it is admitted as a member over ML-DSA chains on both sides.
- [ ] Given a classical member whose certificate the Server signed, in a chain the register roots
      in an approved enrolment, when its renewal request carries an ML-DSA-65 key and a proof
      signed with its classical key, then the Server signs it with the ML-DSA CA for that Host,
      and the register holds the new certificate with that predecessor and that Host.
- [ ] Given a default build and a twin, a certificate with a registered issuer and serial under
      another key fingerprint, when its holder sends a classical renewal request, then the Server
      answers `BadRequest` and signs nothing; and the same holds in a build with the feature.
- [ ] Given a twin, when its holder sends an ML-DSA renewal request, then the Server answers
      `BadRequest`, so no move can follow from a twin's renewal.
- [ ] Given a register fixture whose entry names another Host and other subject values than the
      certificate it holds, signed with the client CA's key and the holder's key both at hand,
      when that certificate is renewed, then the new certificate carries the Host and subject
      values of the register entry.
- [ ] Given a default build and a certificate minted outside the register whose SAN names a
      registered Host H, when it is renewed classically, then the new certificate lands under the
      Host derived from the minted certificate's issuer and serial, not under H, and H's count of
      valid certificates is unchanged; and the same holds with the feature.
- [ ] Given H holding one valid certificate and three minted certificates naming H renewed
      classically, when H's own Client renews, then H's renewal is signed.
- [ ] Given a certificate minted outside the register, renewed once classically and signed at
      once as today, when the renewed certificate's holder sends a move, then the Server signs
      nothing, as the chain is not rooted in an approved enrolment.
- [ ] Given a Host's certificate A whose key an adversary holds, when the adversary renews A
      classically to A' and moves from A', then the move is signed; and when the real host moves
      from A afterwards, then the Server signs nothing, as the Host has moved.
- [ ] Given a member whose certificate an operator provisioned, when it sends an ML-DSA renewal
      request, then the Server signs nothing.
- [ ] Given an ML-DSA certificate the register does not hold, when its holder sends an ML-DSA
      renewal request, then the Server answers `BadRequest`.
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
  `crates/fleet-server/src/revocation.rs`, `crates/fleet-server/src/pki.rs`,
  `crates/fleet-core/src/ending/read.rs`, `crates/fleet-server/src/listen.rs`,
  `crates/fleet-server/Cargo.toml`, `config/server.toml`,
  `crates/fleet-server/tests/mutual_tls.rs`, `crates/fleet-server/tests/pki_cli.rs`,
  `crates/fleet-agent/tests/interop_opamp_go.rs`, `docs/manual/server.md`,
  `docs/ARCHITECTURE.md`, `CHANGELOG.md` (a security entry under *Changed* for the twin refusal,
  the register-sourced Host and subject values and the derived Host of a certificate outside the
  register, each in every build).
- The record: [SEC-agent-plane-ml-dsa-chains](../../adr/SEC-agent-plane-ml-dsa-chains.md)
  clauses 4 to 10, 14 and 21;
  [SEC-admission-by-client-certificate §5](../../adr/SEC-admission-by-client-certificate.md) to
  [SEC-admission-by-client-certificate §8](../../adr/SEC-admission-by-client-certificate.md),
  [SEC-admission-by-client-certificate §26](../../adr/SEC-admission-by-client-certificate.md) to
  [SEC-admission-by-client-certificate §28](../../adr/SEC-admission-by-client-certificate.md),
  [SEC-admission-by-client-certificate §38](../../adr/SEC-admission-by-client-certificate.md) and
  [SEC-admission-by-client-certificate §40](../../adr/SEC-admission-by-client-certificate.md);
  [SEC-bootstrap-certificates-and-enrolment §11](../../adr/SEC-bootstrap-certificates-and-enrolment.md);
  [SRV-state-stores-contract-pair §9](../../adr/SRV-state-stores-contract-pair.md);
  [OPS-operator-program-fleetctl §6](../../adr/OPS-operator-program-fleetctl.md) and
  [OPS-operator-program-fleetctl §21](../../adr/OPS-operator-program-fleetctl.md).
- Golden path: how `[client_ca]` loads its key and how `server_tls` builds the Agent plane's
  material; the existing rotation to new CA keys.
- Seam: the Server's mutual-TLS, renewal and enrolment tests, and the unit tests of `ca.rs`.

## Blocked by

- docs/plan/certificates-ml-dsa/02-opamp-client-trust-rule.md
- docs/plan/certificates-ml-dsa/03-core-ml-dsa-keys-requests.md

## Mode

with the human — nothing runs unattended
([DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)).
Stop: if an existing Server test has to change, or the signer port has to change its shape, the
session hands off with a note under `.scratch/`.
