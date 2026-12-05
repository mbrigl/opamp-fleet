# Ticket: A Client with an ML-DSA anchor moves to an ML-DSA certificate at its next renewal

## What to build

A Client built with the feature whose `[tls] ca_file` holds an ML-DSA CA names its ML-DSA anchors
and accepts only the ML-DSA chain on every connection to its Server's origin: OpAMP on both
transports and the package download. It makes an ML-DSA-65 key for its next request, at
enrolment and at each renewal, at the usual two thirds of the life. The key in force signs the
renewal proof. The new certificate is proved by connecting before it replaces the old one. The
pair in the state directory, the pending files, the recovery of a cut-short swap, the
fingerprint it logs and the end it measures work for an ML-DSA key as for a classical one.

## Acceptance criteria

- [ ] Given a Client with an ML-DSA anchor and a classical certificate in its renewal window, when
      it renews through a real Server with both CAs, then it holds an ML-DSA certificate the
      ML-DSA client CA issued, for the same host.
- [ ] Given that Client, when it renews again, then the proof signed with its ML-DSA key holds
      and it holds a new ML-DSA certificate for the same host.
- [ ] Given a Client without an ML-DSA anchor, when it renews, then it asks for a classical
      certificate as today.
- [ ] Given a host whose fleet files hold the ML-DSA anchor, when it enrols with a classical
      bootstrap certificate, then its first certificate is ML-DSA after the operator's approval.
- [ ] Given a Client with an ML-DSA anchor and a Server that serves the classical chain alone,
      when it connects, then it fails the handshake and keeps its certificate.
- [ ] Given a candidate ML-DSA certificate that does not connect, when the Client proves it, then
      the old certificate stays in force and the offer is reported `FAILED`.
- [ ] Given a swap of an ML-DSA pair cut short at any step, when the Client starts, then it
      recovers to a matching pair.
- [ ] Given a Client with an ML-DSA anchor on the HTTP transport, when it downloads a package from
      the Server's origin, then the connection runs over the ML-DSA chain.
- [ ] Given a Client built without the feature and an ML-DSA anchor in its file, when it
      connects, then it connects over the classical chain as today.

## Read first

- Touches: `crates/fleet-agent/src/csr.rs`, `crates/fleet-agent/src/tls.rs`,
  `crates/fleet-agent/src/connection.rs`, `crates/fleet-agent/src/packages.rs`,
  `crates/fleet-agent/src/transport/`, `crates/fleet-agent/src/service/enrol.rs`,
  `crates/fleet-agent/tests/certificate_renewal_e2e.rs`,
  `crates/fleet-agent/tests/enrolment_e2e.rs`, `docs/manual/client-connection.md`,
  `docs/manual/client-troubleshooting.md`.
- The record: [SEC-agent-plane-ml-dsa-chains](../../adr/SEC-agent-plane-ml-dsa-chains.md)
  clauses 11 to 13;
  [SEC-admission-by-client-certificate §10](../../adr/SEC-admission-by-client-certificate.md),
  [CLT-modes-and-gateway §18](../../adr/CLT-modes-and-gateway.md),
  [SEC-connection-settings-never-plaintext](../../adr/SEC-connection-settings-never-plaintext.md)
  on verification by connecting.
- Golden path: the Client's renewal in `csr.rs` and its e2e test.
- Seam: the renewal and enrolment e2e tests against a real Server.

## Blocked by

- docs/plan/certificates-ml-dsa/03-server-signs-serves-ml-dsa.md

## Mode

with the human — a wrong renewal strands a host once its old certificate ends, and the refusal
of the classical chain cuts a host off at once; the human reviews the move before a host in the
field takes it.
