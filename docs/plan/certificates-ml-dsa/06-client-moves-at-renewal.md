# Ticket: A Client with an ML-DSA anchor accepts only ML-DSA chains from its Server and moves to an ML-DSA certificate at its next renewal

## What to build

A Client built with the feature whose `[tls] ca_file` holds an ML-DSA CA names its ML-DSA anchors
and accepts only the ML-DSA chain from its Server: OpAMP on both transports to the endpoint in force
and to every candidate endpoint of a connection-settings offer, and a package download or a fetch of
the floors from the Server's origin. Its own telemetry and a download from a third-party mirror take
the exempt form of ticket 02 and keep accepting the classical chain. It makes an ML-DSA-65 key for
its next request, at enrolment and at each renewal, at the usual two thirds of the life, decided by
the trust it loaded for the connection the request travels on. The key in force signs the renewal
proof. The new certificate is proved by connecting before it replaces the old one. The pair in the
state directory, the pending files, the recovery of a cut-short swap, the fingerprint it logs and
the end it measures work for an ML-DSA key as for a classical one. While its move waits in the
pending queue it re-sends the same request with the same pending key; after a rejection it drops
that key and makes a new one no sooner than its next renewal check. A Client that holds an ML-DSA
pair it cannot load refuses to start.

## Acceptance criteria

- [ ] Given a Client with an ML-DSA anchor and a Server-signed classical certificate in its
      renewal window, when it renews through a real Server with both CAs, then it holds an
      ML-DSA certificate the ML-DSA client CA issued, for the same host.
- [ ] Given that Client, when it renews again, then the proof signed with its ML-DSA key holds
      and it holds a new ML-DSA certificate for the same host.
- [ ] Given a Client with an ML-DSA anchor and a certificate an operator provisioned, when it
      renews, then its request waits in the pending queue, it re-sends the same request with the
      same pending key, it keeps presenting its certificate, and it holds an ML-DSA certificate
      once an operator approves.
- [ ] Given that move rejected, when the Client is answered `BadRequest`, then its connection
      stays up, it keeps its certificate, and it makes a new key no sooner than its next renewal
      check.
- [ ] Given a Client without an ML-DSA anchor, when it renews, then it asks for a classical
      certificate as today.
- [ ] Given an installed host, when the operator edits the copy of `server-ca.pem` beside its
      configuration, or runs `service config`, and restarts the service, then the Client names
      the ML-DSA anchor and its next request is ML-DSA.
- [ ] Given a host whose fleet files hold the ML-DSA anchor, when it enrols with a classical
      bootstrap certificate, then its first certificate is ML-DSA after the operator's approval.
- [ ] Given a Client with an ML-DSA anchor and a Server that serves the classical chain alone,
      when it connects, then it fails the handshake and keeps its certificate.
- [ ] Given a Client with an ML-DSA anchor, when a connection-settings offer names an endpoint
      that serves the classical chain alone, on `wss://` or on `https://`, then the candidate fails
      and the endpoint in force stays.
- [ ] Given a Client with an ML-DSA anchor, when it downloads a package from the Server's origin,
      then the download runs over the ML-DSA chain, and a Server with the classical chain alone is
      refused.
- [ ] Given a Client with an ML-DSA anchor, when it downloads a package from a third-party mirror
      with the classical chain, then the download succeeds and the package's signatures decide.
- [ ] Given a Client with an ML-DSA anchor, when it fetches the floors from the Server, then the
      connection runs over the ML-DSA chain.
- [ ] Given a Client with an ML-DSA anchor, when its own telemetry sends to a collector with a
      classical chain from the same trust file, then it sends as today.
- [ ] Given a candidate ML-DSA certificate that does not connect, when the Client proves it, then
      the old certificate stays in force and the offer is reported `FAILED`.
- [ ] Given a swap of an ML-DSA pair cut short at any step, when the Client starts, then it
      recovers to a matching pair.
- [ ] Given an ML-DSA pair in the state directory and a Client built without the feature, when it
      starts, then it refuses to start, naming the pair and the feature.
- [ ] Given a Client built without the feature and an ML-DSA anchor in its file, when it
      connects, then it connects over the classical chain as today.

## Read first

- Touches: `crates/fleet-agent/src/csr.rs`, `crates/fleet-agent/src/tls.rs`,
  `crates/fleet-agent/src/connection.rs`, `crates/fleet-agent/src/packages.rs`,
  `crates/fleet-agent/src/floors.rs`, `crates/fleet-agent/src/telemetry.rs`,
  `crates/fleet-agent/src/transport/`,
  `crates/fleet-agent/src/service/enrol.rs`, `crates/fleet-agent/src/config_init.rs`
  (`copy_ca_beside`), `crates/fleet-agent/tests/certificate_renewal_e2e.rs`,
  `crates/fleet-agent/tests/enrolment_e2e.rs`, `crates/fleet-agent/tests/packages_download.rs`,
  `docs/manual/client-connection.md`, `docs/manual/client-troubleshooting.md`, `CHANGELOG.md`.
- The record: [SEC-agent-plane-ml-dsa-chains §11](../../adr/SEC-agent-plane-ml-dsa-chains.md) to
  [SEC-agent-plane-ml-dsa-chains §14](../../adr/SEC-agent-plane-ml-dsa-chains.md);
  [SEC-admission-by-client-certificate §10](../../adr/SEC-admission-by-client-certificate.md),
  [CLT-modes-and-gateway §18](../../adr/CLT-modes-and-gateway.md),
  [SEC-connection-settings-never-plaintext](../../adr/SEC-connection-settings-never-plaintext.md) on
  verification by connecting,
  [CLT-self-update-one-lifecycle](../../adr/CLT-self-update-one-lifecycle.md) on the probation.
- Golden path: the Client's renewal in `csr.rs` and its e2e test.
- Seam: the renewal, enrolment and download e2e tests against a real Server.

## Blocked by

- docs/plan/certificates-ml-dsa/05-move-queue.md
- docs/plan/certificates-ml-dsa/02-opamp-client-trust-rule.md

## Mode

with the human — nothing runs unattended
([DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)),
and a wrong renewal strands a host once its old certificate ends, while the refusal of the
classical chain cuts a host off at once.
