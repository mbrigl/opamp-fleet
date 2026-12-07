# Ticket: `fleet-pki` holds the certificate code, and the Client links it without `issue`

## What to build

The tracer bullet. A new crate `fleet-pki` takes `fleet-core`'s certificate module whole and the
generic half of its request module, as
[DEV-eight-crates-tls-pki-apart §24](../../adr/DEV-eight-crates-tls-pki-apart.md) lists them.
Issuing, classical and ML-DSA-65, sits behind the feature `issue`. The URI that names a host and
its reading from a certificate stay in `fleet-core`, in its host module, the reading as an adapter.
Every caller, in the Server, the Client, the operator tool, `fleet-core`, the tests and the fuzz
workspace, names the new paths, and no module re-exports the old ones. The structural test gives
the new crate's modules their roles and gains the two tests the record names, with the rules for
`fleet-pki`. The Rust check lints `fleet-pki` per feature and refuses a Client build that turns
on `issue`. The architecture overview describes the crate. The commit that moves the certificate
module repoints the link targets of the three accepted ADRs that link it, and changes no text of
them, as the human instructed on 2026-12-07. It is a pure move: no existing
assertion changes, and the hand-off lists every mechanical change the spec allows.

The first commit, on the human's instruction, is the acceptance of the record: the two status
flips, the index rows, and every citation of the superseded record outside the ADR directory and
the changelog moved to the new identifier.

## Acceptance criteria

- [ ] Given the workspace after this ticket, when the Rust check runs with and without
      `post-quantum`, then every test passes, none of them with a changed assertion, and the fuzz
      workspace compiles.
- [ ] Given `fleet-core`, when its manifest and sources are read, then it holds no certificate
      module, depends on `fleet-pki`, and keeps the host URI, its reading, the proofs and their
      URIs.
- [ ] Given `fleet-pki`, when its shipped code is read, then it names no `urn:opamp-fleet:` URI,
      no product name and no other workspace crate, and the neutrality test passes.
- [ ] Given a manifest that gives `fleet-pki` a workspace dependency, or a crate that re-exports a
      `fleet_pki::` item, when the structural test runs, then it fails naming the crate and the
      edge.
- [ ] Given `fleet-agent` with `issue` of `fleet-pki` in a normal dependency table, when the Rust
      check runs, then it fails saying the Client links issuing code. Given `fleet-agent` as it
      is, when `cargo tree -p fleet-agent -e normal,features` is read, then `fleet-pki` shows
      without `issue`.
- [ ] Given `fleet-pki` alone, when it is linted with no feature, with `issue`, with
      `post-quantum` and with both, then each lint is clean, and the default build links no
      `ml-dsa`.
- [ ] Given the Server and the operator tool, when they issue a classical or an ML-DSA-65
      certificate in their existing tests, then the tests pass unchanged.
- [ ] Given the citations after the acceptance commit, when the traceability check and the
      project documentation check run, then no marker or citation names the superseded record
      outside the ADR directory and the changelog.
- [ ] Given the three accepted ADRs that link the moved certificate module, when the
      documentation check runs, then it passes: the commit that moves the file repoints the link
      targets alone, and says the human instructed it on 2026-12-07.
- [ ] Given the architecture overview, when the structural test's overview check runs, then
      every module of `fleet-pki` and the new host reading is named.

## Read first

- Touches (old paths, for the sensor): `crates/fleet-core/src/x509.rs`,
  `crates/fleet-core/src/x509/`, `crates/fleet-core/src/csr.rs`, `crates/fleet-core/src/host.rs`,
  `crates/fleet-core/src/lib.rs`, `crates/fleet-core/Cargo.toml`.
- Touches (new and callers): `crates/fleet-pki/`, `Cargo.toml`, `crates/fleet-server/src/ca.rs`,
  `crates/fleet-server/src/tls.rs`, `crates/fleet-server/src/revocation.rs`,
  `crates/fleet-server/src/fleet/approval.rs`, `crates/fleet-server/tests/support/ml_dsa.rs`,
  `crates/fleet-server/Cargo.toml`, `crates/fleet-agent/src/gateway/`,
  `crates/fleet-agent/src/telemetry.rs`, `crates/fleet-agent/Cargo.toml`,
  `crates/fleet-tools/src/pki.rs`, `crates/fleet-tools/src/pki/ml_dsa.rs`,
  `crates/fleet-tools/Cargo.toml`, `fuzz/Cargo.toml`, `fuzz/fuzz_targets/`,
  `crates/fleet-core/tests/dependency_direction.rs`, `crates/fleet-util/tests/who_shares.rs`,
  `scripts/check-rust.sh`, `scripts/check-client-platform.sh`, `scripts/check-build-hardening.sh`,
  `scripts/sensor-changelog.sh`, their self-tests, `.github/workflows/release.yml`,
  `docs/ARCHITECTURE.md`, `docs/adr/README.md`, the three ADRs the spec names for the certificate
  module under *The links that the move breaks*, and every file the acceptance's citation map moves.
- The record: [DEV-eight-crates-tls-pki-apart](../../adr/DEV-eight-crates-tls-pki-apart.md), above
  all [DEV-eight-crates-tls-pki-apart §24](../../adr/DEV-eight-crates-tls-pki-apart.md),
  [DEV-eight-crates-tls-pki-apart §26](../../adr/DEV-eight-crates-tls-pki-apart.md),
  [DEV-eight-crates-tls-pki-apart §27](../../adr/DEV-eight-crates-tls-pki-apart.md) and
  [DEV-eight-crates-tls-pki-apart §28](../../adr/DEV-eight-crates-tls-pki-apart.md);
  [DEV-ports-and-adapters](../../adr/DEV-ports-and-adapters.md) for the roles;
  [SEC-agent-plane-ml-dsa-chains](../../adr/SEC-agent-plane-ml-dsa-chains.md) and
  [SEC-secrets-wiped-client-copies-locked](../../adr/SEC-secrets-wiped-client-copies-locked.md),
  whose rules the moved code keeps;
  [NUC-decisions-cite-tests](../../adr/NUC-decisions-cite-tests.md) for the markers.
- Golden path: the move that made `fleet-util`, commit `ecb9ed7dc`, for a new crate, its roles and
  its callers; `fleet-core`'s ending rule and its reading adapter for the host URI and its
  reading; the `ml-dsa` graph check in `scripts/check-rust.sh` for the link check.
- Seam: the existing suites; the structural test for the two new rules.

## Blocked by

- None among the tickets; the record DEV-eight-crates-tls-pki-apart must be accepted first.

## Mode

with the human — nothing runs unattended
([DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)),
and this ticket moves the certificate code the Server's CA and every admission rest on, rewrites the
citations of a record across 88 files, and changes the checks that gate every merge. Stop: if an
existing assertion would have to change, if `fleet-pki` cannot drop a dependency on `fleet-core`
without changing behaviour, or if a moved file is linked from an accepted ADR beyond the three the
spec names, the session hands off with a note under `.scratch/`.
