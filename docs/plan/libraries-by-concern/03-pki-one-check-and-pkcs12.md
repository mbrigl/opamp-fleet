# Ticket: One Ed25519 check, one source of the ML-DSA-65 lengths, and PKCS#12 in `hivevm-pki`

## What to build

`hivevm-pki` holds the one Ed25519 check over a raw public key. The four copies use it: the
Client's package check, its floors, the Server's signature verifier, and the pair check of
`fleet-core`. `fleet-core`'s copy of the ML-DSA-65 lengths gives way to `hivevm-pki`'s, and a
test holds `hivevm-tls`'s copy equal to them. Behind a new `pkcs12` feature, `hivevm-pki` takes
the PKCS#12 codec of `fleet-core` and `pem_block` of `fleet-util`. The bootstrap file's rules stay
in `fleet-core`.

## Acceptance criteria

- [ ] Given a known Ed25519 key, message and signature, when `hivevm-pki` checks them, then they
      verify, and with one bit of the signature flipped they do not.
- [ ] Given the workspace, when its shipped code is searched for `signature::ED25519`, then only
      `hivevm-pki` names it.
- [ ] Given `hivevm-tls` built with `post-quantum`, when its tests run, then one fails if its
      ML-DSA-65 public key or signature length differs from `hivevm-pki`'s; `fleet-core` holds no
      copy.
- [ ] Given a bootstrap file written before the move, when the Client opens it, then it opens, and
      the codec's existing tests pass in `hivevm-pki`.
- [ ] Given the Client's normal dependency graph, when it is built, then `hivevm-pki`'s `issue` is
      still off.

## Read first

- Touches: `crates/hivevm-pki/`, `crates/hivevm-tls/src/ml_dsa.rs`,
  `crates/fleet-core/src/pkcs12.rs`, `crates/fleet-core/src/pkcs12/file.rs`,
  `crates/fleet-core/src/package.rs`,
  `crates/fleet-core/src/package/pair.rs`, `crates/fleet-util/src/identity.rs`,
  `crates/fleet-agent/src/packages/mod.rs`, `crates/fleet-agent/src/packages/floors.rs`,
  `crates/fleet-server/src/config.rs`.
- DEV-ten-crates-drivers-apart §17, §24 and §25; DEV-post-quantum-in-tls-pki;
  SEC-bootstrap-certificates-and-enrolment.
- The seam: `hivevm-pki`'s `read` tests for the check; the codec's own tests for the move.

## Blocked by

- docs/plan/libraries-by-concern/02-pki-neutral-typed-no-files.md

## Mode

with the human: every ticket of this project is.
