# Ticket: An `opamp` client with an ML-DSA anchor accepts only ML-DSA chains, on `wss://` and `https://`

## What to build

`ClientTls` with a trust that holds an ML-DSA CA names that file's ML-DSA CAs in
`certificate_authorities`, offers `0x0905` alone, and accepts only a chain that ends at an ML-DSA
anchor and is signed with ML-DSA-65 throughout. It presents an ML-DSA client identity when it
holds one. The `https://` clients it builds take a rustls configuration `opamp` builds, so the
same rule holds for reqwest. `ClientTls` also offers an exempt form, built from the same trust,
that offers and accepts the classical chain as today: the form the Client's own telemetry and a
download from a third-party mirror take. A trust without an ML-DSA CA, and a default build, behave
as today.

## Acceptance criteria

- [ ] Given a client with an ML-DSA anchor, when the listener serves both chains, then it gets the
      ML-DSA chain on `wss://` and on `https://`.
- [ ] Given a client whose trust holds a classical CA and two ML-DSA CAs, when it sends its
      ClientHello, then `certificate_authorities` names both ML-DSA CAs and not the classical
      one, and `signature_algorithms` holds `0x0905` alone.
- [ ] Given the exempt form of a client with an ML-DSA anchor, when a listener serves the
      classical chain alone, then it connects over that chain.
- [ ] Given a client with an ML-DSA anchor, when the listener serves the classical chain alone,
      then the handshake fails on `wss://` and on `https://`.
- [ ] Given a client with an ML-DSA anchor and an ML-DSA client identity, when it connects over
      `https://`, then it presents the ML-DSA identity.
- [ ] Given a client whose trust holds the classical CA alone, when it connects to a listener with
      both identities, then it connects over the classical chain as today.
- [ ] Given a build without the feature and a trust that holds an ML-DSA anchor beside the
      classical one, when it connects, then it connects over the classical chain.
- [ ] Given a default build, when `provider()` is read, then it carries no ML-DSA algorithm and
      loads no ML-DSA key, and `cargo tree` of the default build names no `ml-dsa`.
- [ ] Given every existing client test of `opamp`, when it runs in both builds, then it passes
      unchanged.

## Read first

- Touches: `crates/opamp/src/client/connection.rs` (`ClientTls`), `crates/opamp/src/tls.rs`,
  `crates/opamp/src/tls/`, `crates/opamp/tests/client_connection.rs`, `scripts/check-rust.sh`.
- The record: [SEC-agent-plane-ml-dsa-chains §3](../../adr/SEC-agent-plane-ml-dsa-chains.md),
  [SEC-agent-plane-ml-dsa-chains §11](../../adr/SEC-agent-plane-ml-dsa-chains.md) and
  [SEC-agent-plane-ml-dsa-chains §12](../../adr/SEC-agent-plane-ml-dsa-chains.md).
- Golden path: the tracer bullet's client of ticket 01; `ClientTls::rustls_config` and
  `ClientTls::apply`.
- Seam: the client tests of `opamp` against a listener of ticket 01.

## Blocked by

- docs/plan/certificates-ml-dsa/01-tracer-ml-dsa-handshake.md

## Mode

with the human — nothing runs unattended
([DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)).
