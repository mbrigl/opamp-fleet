# Ticket: Two `opamp` ends complete a mutual TLS 1.3 handshake over pure ML-DSA-65 chains

## What to build

The tracer bullet, in `opamp` alone and in a build with `post-quantum`. The provider verifies
ML-DSA-44, -65 and -87 and loads and signs with an ML-DSA-65 key. A listener holds an optional
second, ML-DSA identity and presents it only to a peer whose ClientHello names its CA in
`certificate_authorities` and offers `0x0905`. A client whose trust holds an ML-DSA CA names its
ML-DSA anchors, offers the ML-DSA schemes alone, and accepts only an ML-DSA chain. It presents an
ML-DSA client identity when it holds one. The certificates of the tests are built with
`x509-cert` and `ml-dsa`, which proves the builder before anything depends on it.

## Acceptance criteria

- [ ] Given ML-DSA-44, -65 and -87 key pairs, when a signature over a message is verified by the
      provider's algorithms, then it verifies, and a signature with one flipped bit does not.
- [ ] Given an ML-DSA-65 PKCS#8 key in the `seed` form, when the provider loads it, then it signs
      with scheme `0x0905`, and a classical key still loads through `ring`.
- [ ] Given a listener with a classical and an ML-DSA identity and a client with ML-DSA trust and
      an ML-DSA client identity, when they connect, then both CertificateVerify messages are
      ML-DSA-65 and both chains are the ML-DSA ones.
- [ ] Given the same listener, when a client offers `0x0905` without naming the ML-DSA CA, then
      it is shown the classical chain.
- [ ] Given a classical client, when it connects to that listener, then it is shown the classical
      chain and connects as today.
- [ ] Given a client with an ML-DSA anchor, when the listener serves the classical chain alone,
      then the handshake fails.
- [ ] Given a client whose trust holds the classical CA alone, when it connects to a listener
      with both identities, then it connects over the classical chain.
- [ ] Given a default build, when `provider()` is read, then it carries no ML-DSA algorithm and
      loads no ML-DSA key, and `cargo tree` of the default build names no `ml-dsa`.
- [ ] Given a reqwest client built from the installed provider and a rustls configuration of
      `opamp`, when it reaches the listener over `https://` with an ML-DSA anchor, then it gets
      the ML-DSA chain.

## Read first

- Touches: `crates/opamp/src/tls.rs`, `crates/opamp/src/tls/` (a new module beside
  `x25519_mlkem768.rs`), `crates/opamp/src/server/listen.rs` (`ServerTls`),
  `crates/opamp/src/client/connection.rs` (`ClientTls`), `crates/opamp/Cargo.toml`,
  `Cargo.toml`, `crates/opamp/tests/server_listen.rs`, `crates/opamp/tests/client_connection.rs`,
  `scripts/check-rust.sh`.
- The record: [SEC-agent-plane-ml-dsa-chains](../../adr/SEC-agent-plane-ml-dsa-chains.md)
  clauses 1 to 3 and 9 to 12.
- Golden path: the group in `crates/opamp/src/tls/x25519_mlkem768.rs` and its handshake tests:
  how a piece is added to `provider()` behind the feature, and how a listener and a client are
  paired in a test.
- rustls 0.23.46 traits: `SignatureVerificationAlgorithm` and `WebPkiSupportedAlgorithms`,
  `KeyProvider`, `sign::SigningKey`, `ResolvesServerCert`, `ServerCertVerifier` with
  `root_hint_subjects`.
- Seam: the listener and client tests of `opamp`.

## Blocked by

- None (can start immediately), once SEC-agent-plane-ml-dsa-chains is accepted.

## Mode

with the human — the tracer bullet decides whether rustls' public traits carry ML-DSA on `ring`
as the record assumes. A finding that they do not, such as a scheme rustls refuses to offer
without its own provider, changes the record before anything is built on it.
