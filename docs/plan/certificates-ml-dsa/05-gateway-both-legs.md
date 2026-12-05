# Ticket: A Gateway carries ML-DSA chains on both legs

## What to build

`[gateway.tls]` gains `cert_file_ml_dsa` and `key_file_ml_dsa`, refused while the Gateway's
`client_ca_file` holds no ML-DSA CA or the build lacks the feature. Downstream the Gateway chooses
its chain as the Server does, verifies both kinds of client certificate, tells a member from an
enrolling peer over ML-DSA CAs too, and refuses a revoked ML-DSA certificate from the Server's
list. Upstream it is a Client: it moves at its renewal and fetches the revocation list and the
floors over the ML-DSA chain once its file holds the anchor.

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
- [ ] Given the Gateway's own file with the ML-DSA anchor, when it fetches the revocation list
      and the floors, then those connections run over the ML-DSA chain.
- [ ] Given `[gateway.tls]` with the ML-DSA pair and no ML-DSA CA in `client_ca_file`, when the
      Gateway starts, then it refuses, naming the keys.
- [ ] Given every existing Gateway test, when it runs in both builds, then it passes unchanged.

## Read first

- Touches: `crates/fleet-agent/src/gateway/mod.rs`, `crates/fleet-agent/src/gateway/pool.rs`,
  `crates/fleet-agent/src/gateway/revocations.rs`, `crates/fleet-agent/src/gateway/floors.rs`,
  `crates/fleet-agent/src/config.rs`, `crates/fleet-agent/tests/gateway_e2e.rs`,
  `crates/fleet-agent/tests/gateway_tls.rs`,
  `crates/fleet-agent/tests/gateway_enrolment_e2e.rs`,
  `crates/fleet-agent/tests/gateway_revocation_e2e.rs`, `docs/manual/client-gateway.md`.
- The record: [SEC-agent-plane-ml-dsa-chains](../../adr/SEC-agent-plane-ml-dsa-chains.md)
  clauses 7 to 11 and 15; [CLT-modes-and-gateway](../../adr/CLT-modes-and-gateway.md) on the
  downstream admission and the list.
- Golden path: the Server's Agent plane after ticket 03, and the Gateway's `server_tls`.
- Seam: the Gateway e2e tests.

## Blocked by

- docs/plan/certificates-ml-dsa/04-client-moves-at-renewal.md

## Mode

with the human — a Gateway that refuses its downstream peers strands every host behind it.
