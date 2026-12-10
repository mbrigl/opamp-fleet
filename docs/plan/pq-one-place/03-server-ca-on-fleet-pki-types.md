# Ticket: The Server's CA signs ML-DSA-65 requests on `fleet-pki`'s own subject and SAN types

## What to build

The Server's CA decides by the run-time answer, and `fleet-server` drops its normal `x509-cert`:

- `fleet-pki` owns the types of a subject and of a subject alternative name (DNS name and URI)
  that its ML-DSA-65 `Authority`, `Leaf` and request building take, and it returns the PEM of
  what they build. Its whole `ml_dsa` module stands in every build with the same signatures;
  without the feature each operation fails saying the build carries no ML-DSA-65. The code that
  links `ml-dsa` and `x509-cert` stays behind the feature, and `x509-cert` stays optional.
- The Server's name building for ML-DSA-65 client certificates moves into `fleet-pki`, where
  ticket 04 reuses it for `opamp-fleetctl`.
- The Server's CA (an ML-DSA client CA in `client_ca_file`, an ML-DSA CSR read and signed, the
  claimed values of an ML-DSA request, renewals and enrolments signed by the ML-DSA client CA)
  carries no `cfg`; its refusal of the `[client_ca]` ML-DSA pair takes the capability, as the
  start's check does since ticket 02. Recognising a CA's or a CSR's kind by its OID waits on the
  run-time answer, so a default Server reads an ML-DSA CSR as a classical one and refuses it as
  today.
- The Server's admission tests, its chain tests and their shared ML-DSA-65 test support lose
  their `cfg`. The ML-DSA-65 tests of `fleet-core` that test `fleet-pki`'s requests and CA move
  into `fleet-pki`, unless one tests a renewal proof that `fleet-core` owns.
- State after ticket 02: `test_support::ml_dsa_pki` of `fleet-server` already lost its `cfg`
  there. With `fleet-server`'s own feature off, `Config::check(true)` accepts the `[client_ca]`
  `_ml_dsa` keys while `ClientCa::from_config`, still `cfg(not(feature = "post-quantum"))`,
  refuses them; this ticket closes that gap. The CA's own check keeps taking `fleet-tls`'s answer,
  as the start's check does, unless the human decides otherwise; ticket 05 holds it to that answer.
- `fleet-server`'s feature becomes exactly
  `post-quantum = ["fleet-pki/post-quantum", "fleet-tls/post-quantum"]`. It leaves the
  `post-quantum` pass and the platform check.

## Acceptance criteria

- [ ] Given a build of `fleet-pki` without the feature, when an `Authority` is made, a `Leaf`
  issued or a request read or built, then each fails saying the build carries no ML-DSA-65, and
  the no-feature run of the gate runs these tests.
- [ ] Given the one test build, when an approved ML-DSA enrolment, a renewal and a first move are
  signed, then they are signed by the ML-DSA client CA with today's 90-day bound and shape, as the
  admission and CA tests hold, without `cfg`.
- [ ] Given the capability passed as absent, when the CA is loaded with the `[client_ca]` ML-DSA
  pair, then it refuses with today's text naming the feature.
- [ ] Given the capability passed as absent, when the Server is handed an ML-DSA CSR or an ML-DSA
  CA in `client_ca_file`, then it treats each as a default build treats it today: the CSR is
  read as classical and refused, the CA is not told apart.
- [ ] Given the workspace, when `cargo tree -p fleet-server -e normal,build` runs with each
  feature set, then it names no `x509-cert` of the version `fleet-pki` uses; and no source of
  `fleet-server` names a type of `x509-cert`.
- [ ] Given the end-to-end chain tests of the Server, when they run in the one build, then a
  member is admitted over ML-DSA chains, a revoked ML-DSA certificate is refused, and a member
  moves to ML-DSA over its connection; the pre-push gate passes.

## Read first

- Touches: `crates/fleet-pki/src/ml_dsa.rs`, `crates/fleet-pki/src/lib.rs`,
  `crates/fleet-pki/README.md`, `crates/fleet-server/src/ca.rs`,
  `crates/fleet-server/src/fleet.rs`,
  `crates/fleet-server/src/fleet/approval.rs`, `crates/fleet-server/src/test_support.rs`,
  `crates/fleet-server/tests/ml_dsa_chains.rs`, `crates/fleet-server/tests/support/ml_dsa.rs`,
  `crates/fleet-server/Cargo.toml`, `crates/fleet-core/tests/ml_dsa.rs`,
  `crates/fleet-agent/tests/interop_opamp_go.rs`, `crates/fleet-agent/Cargo.toml` and
  `crates/fleet-tools/Cargo.toml` (their features), `scripts/check-rust.sh`,
  `scripts/test-check-rust.sh`, `scripts/check-client-platform.sh`, `docs/ARCHITECTURE.md` (the
  `fleet-pki` entry and the Server's CA).
- `docs/adr/DEV-post-quantum-in-tls-pki.md`: Decision clauses 4 and 5, the narrowed clauses
  DEV-ten-crates-drivers-apart §24 and SEC-agent-plane-ml-dsa-chains §3, and the alternatives the
  human rejected (recognition by OID in a default build, `x509-cert` as a normal dependency).
- `docs/adr/SEC-client-certificate-life-bounded.md` and
  SEC-bootstrap-certificates-and-enrolment §13, for the bounds and the issuance that stay.
- Golden path: tickets 01 and 02, the invariant items of `fleet-pki` and the capability passed
  as absent; the Server's own name building, which moves.
- Test seam: the CA tests in `crates/fleet-server/src/ca.rs`, the admission tests in
  `crates/fleet-server/src/fleet/approval.rs`, `crates/fleet-server/tests/ml_dsa_chains.rs`.

## Blocked by

- docs/plan/pq-one-place/02-tls-chains-chosen-at-run-time.md

## Mode

with the human. DEV-maintainer-decides-agents-implement §5 sets the cap on open unattended agent
work at zero, so no ticket may run unattended. Otherwise the criteria are decided by tests, the
scope is one revert, and no decision of the human is open. Stop: a subject or SAN that the
crate-owned types cannot express without a new public shape beyond DNS names and URIs, or a
certificate whose subject, names or extensions would differ from today's, hands off with the
state written here.
