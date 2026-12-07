# An ML-DSA-65 signature is verified by two pieces of code

**Kind:** idea.

**Observed.** The spec `crate-split-tls-pki` removed the second copy of the ML-DSA-65 key code
(#279). It left the two verifications as a follow-up, out of its scope:

- `fleet_pki::ml_dsa::verify` takes a SubjectPublicKeyInfo. It refuses ML-DSA-44 and ML-DSA-87
  by name and returns why a signature fails, as a string. The readers of `fleet_pki::read` and
  the `pki` commands of the operator tool use it.
- `fleet_tls::ml_dsa::MlDsa65Verification` takes the raw public key that rustls and webpki hand
  over, and answers `InvalidSignature`. The TLS handshake and webpki's chain checks use it.

The Consequences of
[DEV-nine-crates-transport-apart](../adr/DEV-nine-crates-transport-apart.md) name the merge as a
follow-up too. Both verify the pure variant with an empty context. They can drift apart, for
example on how strictly a key or signature is decoded. On 2026-12-07 the human chose to record
the merge.

**Where.** `crates/fleet-pki/src/ml_dsa.rs` (`verify`, `verifying_key`) and
`crates/fleet-tls/src/ml_dsa.rs` (`MlDsa65Verification`, `verifies`). One way to merge them:
`fleet-pki` offers a verification from the raw key, and `fleet-tls`, which names `fleet-pki`
behind `post-quantum`, calls it.
