# Ticket: `fleet-core` reads, builds and verifies ML-DSA keys, requests and certificates

## What to build

One key type for a host or CA key, classical or ML-DSA-65: read from and written to PEM, its
public key and fingerprint, and a signature with it. An ML-DSA request is read and its
self-signature checked with `x509-cert`. An ML-DSA leaf and an ML-DSA CA certificate are built
with `x509-cert` with the same shape rules as the classical ones: the leaf of a role, the random
serial, the life that starts a little early. The check that a CA issued a certificate, and the
check of a renewal proof, verify an ML-DSA-65 signature. Every reader of untrusted bytes added
gets a fuzz target.

## Acceptance criteria

- [ ] Given an ML-DSA-65 key, when it is written as PEM and read back, then it signs the same
      way, its fingerprint is the SHA-256 of its public key as for a classical key, and its
      buffers are wiped on drop.
- [ ] Given an ML-DSA request built with `x509-cert`, when it is read, then its key and its
      requested SAN URIs are what was asked, and one with a flipped bit in its signature is
      refused.
- [ ] Given an ML-DSA CA, when it builds a client leaf, then the leaf is `CA:FALSE`,
      `digitalSignature`, `clientAuth`, carries a 16-byte positive random serial, and the CA is
      recognised as its issuer, while an impostor CA of the same name is not.
- [ ] Given a renewal proof signed with an ML-DSA-65 key over a new key, when it is checked, then
      it holds, and a proof signed with another key does not.
- [ ] Given a request, certificate or proof with an ML-DSA-44 or ML-DSA-87 key, when it is read,
      then it is refused with a message naming the parameter set.
- [ ] Given the fuzz targets `ml_dsa_csr`, `ml_dsa_certificate` and `ml_dsa_renewal_proof`, when
      they run in the fuzz build with the feature, then they start from seeds and find no panic.
- [ ] Given a default build, when the classical tests run, then they pass unchanged and no
      ML-DSA code is compiled.

## Read first

- Touches: `crates/fleet-core/src/x509.rs`, `crates/fleet-core/src/x509/issue.rs`,
  `crates/fleet-core/src/x509/read.rs`, `crates/fleet-core/src/csr.rs`,
  `crates/fleet-core/src/renewal.rs`, `crates/fleet-core/Cargo.toml`, `Cargo.toml`,
  `fuzz/Cargo.toml`, `fuzz/fuzz_targets/`, `fuzz/seeds/`.
- The record: [SEC-agent-plane-ml-dsa-chains §1](../../adr/SEC-agent-plane-ml-dsa-chains.md) to
  [SEC-agent-plane-ml-dsa-chains §5](../../adr/SEC-agent-plane-ml-dsa-chains.md) and
  [SEC-agent-plane-ml-dsa-chains §14](../../adr/SEC-agent-plane-ml-dsa-chains.md).
- Golden path: `fleet_core::x509::issue` and `read` for the classical shapes; the fuzz targets
  `csr_sign.rs` and `renewal_proof.rs`.
- Seam: the unit tests of `fleet-core`, and the fuzz targets.

## Blocked by

- docs/plan/certificates-ml-dsa/01-tracer-ml-dsa-handshake.md

## Mode

with the human — nothing runs unattended
([DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)).
Stop: if a classical test has to change, or `x509-cert` cannot express a shape the classical leaf
has, the session hands off with a note under `.scratch/`.
