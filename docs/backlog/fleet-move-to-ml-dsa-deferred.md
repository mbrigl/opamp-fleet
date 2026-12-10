# The fleet's move to ML-DSA-65 certificates is deferred

**Kind:** idea.

**Observed.** On 2026-12-06 the human narrowed the plan `certificates-ml-dsa` to its building
blocks: the Server signs and serves ML-DSA (ticket 04) and `opamp-fleetctl` makes the ML-DSA set
(ticket 08). The move of a running fleet waits until post-quantum authentication is needed. The
hybrid key exchange of [SEC-key-exchange-hybrid-ml-kem](../adr/SEC-key-exchange-hybrid-ml-kem.md)
already protects what is recorded today, and a signature has to hold only while its handshake
runs, so a quantum computer later cannot forge an authentication made now. Four tickets were cut
and not worked:

- 05, the pending queue of moves the Server does not sign at once, one entry per Host;
- 06, a Client that moves to an ML-DSA certificate at its next renewal. Its exempt part landed
  with ticket 08: the Client's own telemetry and the trust-only client of a third-party mirror
  take the exempt form of ticket 02;
- 07, a Gateway that carries ML-DSA chains on both legs;
- 09, the count of classical certificates in `server pki status` and the retirement of the
  classical client CA, with `[client_ca] cert_file` made optional. With it, `[client_ca]` may name
  the ML-DSA pair in place of the classical key; until then the Server refuses a section without
  `key_file` or `key_label` (SEC-agent-plane-ml-dsa-chains §6, human 2026-12-10).

Until then a move the Server does not sign at once is answered `BadRequest`
(`MOVE_NOT_AT_ONCE`). No Client makes an ML-DSA key, so no move shows in a fleet.

**Where.** The tickets as cut stand at commit 9f4ff7808 under `docs/plan/certificates-ml-dsa/`
(`05-move-queue.md`, `06-client-moves-at-renewal.md`, `07-gateway-both-legs.md`,
`09-retire-classical-client-ca.md`); the record is
[SEC-agent-plane-ml-dsa-chains §11](../adr/SEC-agent-plane-ml-dsa-chains.md) to
[SEC-agent-plane-ml-dsa-chains §15](../adr/SEC-agent-plane-ml-dsa-chains.md) and
[SEC-agent-plane-ml-dsa-chains §19](../adr/SEC-agent-plane-ml-dsa-chains.md). The
refusal is in `crates/fleet-server/src/fleet/approval.rs`.
