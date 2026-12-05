# Ticket: Two `opamp` ends complete one mutual TLS 1.3 handshake over pure ML-DSA-65 chains

## What to build

The tracer bullet, in `opamp` alone and in a build with `post-quantum`. The provider verifies
ML-DSA-65 and loads and signs with an ML-DSA-65 key. A listener holds an optional second, ML-DSA
identity and presents it only to a peer whose ClientHello names its CA in
`certificate_authorities` and offers `0x0905`. A test client names its ML-DSA anchor and presents
an ML-DSA client identity. The certificates of the tests are built with `x509-cert` and `ml-dsa`,
`x509-cert` as a dependency of `opamp`'s tests alone, which proves the builder before anything
depends on it. The verifier's input gets its fuzz target.

## Acceptance criteria

- [ ] Given an ML-DSA-65 key pair, when a signature over a message is verified by the provider's
      algorithm, then it verifies, a signature with one flipped bit does not, and an ML-DSA-44 or
      ML-DSA-87 key or signature is refused.
- [ ] Given an ML-DSA-65 PKCS#8 key in the `seed` form, when the provider loads it, then it signs
      with scheme `0x0905`, and a classical key still loads through `ring`.
- [ ] Given an ML-DSA key loaded by the provider, when it is dropped, then its seed and expanded
      key are wiped.
- [ ] Given a listener with a classical and an ML-DSA identity and a client that names the ML-DSA
      server CA and holds an ML-DSA client identity, when they connect, then both CertificateVerify
      messages are ML-DSA-65 and both chains are the ML-DSA ones.
- [ ] Given the same listener, when a client offers `0x0905` without naming the ML-DSA CA, then
      it is shown the classical chain.
- [ ] Given a classical client, when it connects to that listener, then it is shown the classical
      chain and connects as today.
- [ ] Given the fuzz target `ml_dsa_verify` over a public key, a message and a signature, when it
      runs in the fuzz build with the feature, then it starts from seeds and finds no panic.

## Read first

- Touches: `crates/opamp/src/tls.rs`, `crates/opamp/src/tls/` (a new module beside
  `x25519_mlkem768.rs`), `crates/opamp/src/server/listen.rs` (`ServerTls`),
  `crates/opamp/Cargo.toml`, `Cargo.toml`, `crates/opamp/tests/server_listen.rs`,
  `fuzz/Cargo.toml`, `fuzz/fuzz_targets/`, `fuzz/seeds/`.
- The record: [SEC-agent-plane-ml-dsa-chains §1](../../adr/SEC-agent-plane-ml-dsa-chains.md) to
  [SEC-agent-plane-ml-dsa-chains §3](../../adr/SEC-agent-plane-ml-dsa-chains.md),
  [SEC-agent-plane-ml-dsa-chains §9](../../adr/SEC-agent-plane-ml-dsa-chains.md) and
  [SEC-agent-plane-ml-dsa-chains §10](../../adr/SEC-agent-plane-ml-dsa-chains.md).
- Golden path: the group in `crates/opamp/src/tls/x25519_mlkem768.rs` and its handshake tests:
  how a piece is added to `provider()` behind the feature, and how a listener and a client are
  paired in a test.
- rustls 0.23.46 traits: `SignatureVerificationAlgorithm` and `WebPkiSupportedAlgorithms`,
  `KeyProvider`, `sign::SigningKey`, `ResolvesServerCert`, `ServerCertVerifier` with
  `root_hint_subjects`.
- Seam: the listener tests of `opamp`, and the fuzz target.

## Blocked by

- None (can start immediately), once SEC-agent-plane-ml-dsa-chains is accepted.

## Mode

with the human — nothing runs unattended
([DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)),
and the tracer bullet decides whether rustls' public traits carry ML-DSA on `ring` as the record
assumes. A finding that they do not changes the record before anything is built on it.
