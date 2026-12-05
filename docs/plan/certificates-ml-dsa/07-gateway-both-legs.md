# Ticket: A Gateway carries ML-DSA chains on both legs

## What to build

`[gateway.tls]` gains `cert_file_ml_dsa` and `key_file_ml_dsa`, with the startup refusals of the
record. Downstream the Gateway chooses its chain as the Server does, verifies both kinds of client
certificate, tells a member from an enrolling peer over ML-DSA CAs too, and refuses a revoked
ML-DSA certificate from the Server's list. Upstream it is a Client: it moves at its renewal, and
once its file holds the anchor it fetches for its package cache, the revocation list and the
floors over the ML-DSA chain alone.

## Acceptance criteria

- [ ] Given a Gateway with both downstream pairs and a Server with both, when a host with an
      ML-DSA anchor behind it renews, then it holds an ML-DSA certificate, and both legs run over
      ML-DSA chains.
- [ ] Given that Gateway, when a classical host or a foreign agent connects downstream, then it
      is served the classical chain and admitted as today.
- [ ] Given an ML-DSA host certificate the Server revoked, when its holder connects to the
      Gateway, then the Gateway refuses it after its next fetch of the list.
- [ ] Given an enrolling peer behind the Gateway with the ML-DSA anchor, when its request is
      approved, then it receives an ML-DSA certificate through the Gateway.
- [ ] Given a host behind the Gateway whose move waits in the pending queue, when an operator
      approves it, then the host receives its ML-DSA certificate through the Gateway, and when an
      operator rejects it, the host keeps its connection and its certificate.
- [ ] Given the Gateway's own file with the ML-DSA anchor, when it fetches an artifact for its
      package cache, the revocation list and the floors from the Server, then each connection
      runs over the ML-DSA chain, and a Server with the classical chain alone is refused.
- [ ] Given `[gateway.tls]` with an ML-DSA pair whose key is not ML-DSA-65 or does not match, with
      no ML-DSA CA in `client_ca_file`, or in a build without the feature, when the Gateway
      starts, then it refuses, naming the keys.
- [ ] Given `client_ca_file` with an ML-DSA CA named as a classical CA there, when the Gateway
      starts, then it refuses, naming the file.
- [ ] Given every existing Gateway test, when it runs in both builds, then it passes unchanged.

## Read first

- Touches: `crates/fleet-agent/src/gateway/mod.rs`, `crates/fleet-agent/src/gateway/pool.rs`,
  `crates/fleet-agent/src/gateway/cache.rs`, `crates/fleet-agent/src/gateway/revocations.rs`,
  `crates/fleet-agent/src/gateway/floors.rs`, `crates/fleet-agent/src/config.rs`,
  `crates/fleet-agent/tests/gateway_e2e.rs`, `crates/fleet-agent/tests/gateway_tls.rs`,
  `crates/fleet-agent/tests/gateway_enrolment_e2e.rs`,
  `crates/fleet-agent/tests/gateway_revocation_e2e.rs`,
  `crates/fleet-agent/tests/gateway_package_cache.rs`, `docs/manual/client-gateway.md`,
  `CHANGELOG.md`.
- The record: [SEC-agent-plane-ml-dsa-chains §4](../../adr/SEC-agent-plane-ml-dsa-chains.md),
  [SEC-agent-plane-ml-dsa-chains §7](../../adr/SEC-agent-plane-ml-dsa-chains.md) to
  [SEC-agent-plane-ml-dsa-chains §11](../../adr/SEC-agent-plane-ml-dsa-chains.md),
  [SEC-agent-plane-ml-dsa-chains §14](../../adr/SEC-agent-plane-ml-dsa-chains.md) and
  [SEC-agent-plane-ml-dsa-chains §15](../../adr/SEC-agent-plane-ml-dsa-chains.md);
  [CLT-modes-and-gateway §4](../../adr/CLT-modes-and-gateway.md) and
  [CLT-modes-and-gateway §11](../../adr/CLT-modes-and-gateway.md).
- Golden path: the Server's Agent plane after ticket 04, and the Gateway's `server_tls`.
- Seam: the Gateway e2e tests.

## Blocked by

- docs/plan/certificates-ml-dsa/06-client-moves-at-renewal.md

## Mode

with the human — nothing runs unattended
([DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)),
and a Gateway that refuses its downstream peers strands every host behind it.
