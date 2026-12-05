# Ticket: The Server serves both chains on the Agent plane and signs a request with the CA of its key's kind

## What to build

`server.toml` gains `[tls] cert_file_ml_dsa` and `key_file_ml_dsa`, and `[client_ca]
cert_file_ml_dsa` and `key_file_ml_dsa`, with the startup checks of the record. The Agent plane
serves both chains and verifies both kinds of client certificate; the Operator plane is
unchanged. The local CA signs a request for an ML-DSA-65 key with the ML-DSA client CA and a
classical request with the classical one, answers `BadRequest` where the kind has no CA, and
checks proofs signed with an ML-DSA key. The member check, the revocation list, the Gateways'
list and the audit of a signature hold for ML-DSA certificates as for classical ones.
`server pki status` and the running Server's watch read the new files.

## Acceptance criteria

- [ ] Given a Server with both pairs and both client CAs, when a classical client connects, then
      it is admitted over the classical chain as today, and the Go interop agent still connects.
- [ ] Given that Server, when a client with an ML-DSA anchor and an ML-DSA host certificate
      connects, then it is admitted as a member over ML-DSA chains on both sides.
- [ ] Given a request for an ML-DSA-65 key on a member's connection, when it is signed, then the
      ML-DSA client CA issued the certificate, with the host, subject values and serial a
      classical one carries.
- [ ] Given a classical member whose renewal request carries an ML-DSA-65 key and a proof signed
      with its classical key, when the Server reads it, then it signs it with the ML-DSA CA as a
      renewal of that certificate's host.
- [ ] Given a renewal proof signed with an ML-DSA-65 key, when the Server checks it, then it
      holds, and the predecessor chain in the register follows it.
- [ ] Given a request of a kind with no CA configured, when it arrives, then the Server answers
      `BadRequest` naming the missing CA and signs nothing.
- [ ] Given a revoked ML-DSA certificate, when its holder connects, then it is refused, and an
      open session it admitted is closed with `revoked`.
- [ ] Given each refusal of clause 6 of the record, when the Server starts, then it refuses,
      naming the keys; and given a build without the feature, an `_ml_dsa` key fails the start
      naming the feature.
- [ ] Given `client_ca_file` with two CAs of one subject, when the Server starts, then it refuses,
      naming the file.
- [ ] Given every existing Server test, when it runs in both builds, then it passes unchanged.

## Read first

- Touches: `crates/fleet-server/src/config.rs`, `crates/fleet-server/src/tls.rs`,
  `crates/fleet-server/src/ca.rs`, `crates/fleet-server/src/pki.rs`,
  `crates/fleet-server/src/listen.rs`, `crates/fleet-server/Cargo.toml`, `config/server.toml`,
  `crates/fleet-server/tests/mutual_tls.rs`, `crates/fleet-server/tests/pki_cli.rs`,
  `crates/fleet-agent/tests/interop_opamp_go.rs`, `docs/manual/server.md`,
  `docs/ARCHITECTURE.md`.
- The record: [SEC-agent-plane-ml-dsa-chains](../../adr/SEC-agent-plane-ml-dsa-chains.md)
  clauses 4 to 10, 14 and 21;
  [SEC-admission-by-client-certificate §5](../../adr/SEC-admission-by-client-certificate.md) to
  [SEC-admission-by-client-certificate §8](../../adr/SEC-admission-by-client-certificate.md),
  [SEC-admission-by-client-certificate §26](../../adr/SEC-admission-by-client-certificate.md) to
  [SEC-admission-by-client-certificate §28](../../adr/SEC-admission-by-client-certificate.md),
  [SEC-admission-by-client-certificate §38](../../adr/SEC-admission-by-client-certificate.md) and
  [SEC-admission-by-client-certificate §40](../../adr/SEC-admission-by-client-certificate.md).
- Golden path: how `[client_ca]` loads its key and how `server_tls` builds the Agent plane's
  material; the existing rotation to new CA keys.
- Seam: the Server's mutual-TLS and renewal tests, and the unit tests of `ca.rs`.

## Blocked by

- docs/plan/certificates-ml-dsa/02-core-ml-dsa-keys-requests.md

## Mode

unattended — no Client asks for an ML-DSA certificate before ticket 04, so a wrong result reaches
no host; the criteria above decide it, and the unchanged Server suite guards what must stay. Stop:
if an existing Server test has to change, or the signer port has to change its shape, hand off
with a note under `.scratch/`.
