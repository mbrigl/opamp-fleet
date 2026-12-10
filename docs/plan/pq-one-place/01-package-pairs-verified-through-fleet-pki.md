# Ticket: Package and floor pairs verified through `fleet-pki`, with the capability asked at run time

## What to build

The tracer bullet. A package or floor signature pair is verified end to end, Client and Server,
through `fleet-pki`, and `fleet-core` no longer has a `post-quantum` feature or a normal `ml-dsa`
dependency:

- `fleet-pki` answers at run time whether the build carries ML-DSA-65. The items this path needs
  (the ML-DSA-65 public key read from bytes and hex, and its verification) stand in a build with
  and without the feature, with the same signature; without it, reading a key fails saying the
  build carries no ML-DSA-65, and a verification fails. Its other ML-DSA-65 items may stay behind
  the feature until tickets 02 to 04.
- `fleet-core`'s pair check keeps its statement, lengths and refusals and verifies the ML-DSA-65
  half through `fleet-pki`. Its manifest loses the feature and the optional `ml-dsa`; its tests
  lose their `cfg`.
- The Client (pair check of packages and self-updates, floors, start and install with
  `verification_key_ml_dsa`) and the Server (`[packages] verification_key_ml_dsa`, the verifiers
  of packages and floors, the `unchecked` report) carry no `cfg` for this capability. Each check
  that differs takes the capability as a parameter; production code passes `fleet-pki`'s answer.
- Every product that depends on `fleet-pki` turns on its `post-quantum` in its development
  dependencies. `fleet-tls`'s feature does not enter them yet (ticket 02).
- The binaries' features stop forwarding to `fleet-core`. `fleet-core` leaves the crate list of
  the `post-quantum` pass and of the platform check, and the release's SBOM list loses
  `fleet-core/post-quantum`, with its test.
- From now on the one test build compiles `fleet-pki`'s default code out, so the gate gains a
  test run of `fleet-pki` without the feature, with its self-test case.

## Acceptance criteria

- [ ] Given a build of `fleet-pki` without the feature, when its answer and an ML-DSA-65 public
  key read are asked, then the answer is "absent", the read fails saying the build carries no
  ML-DSA-65, and a verification fails; the gate's no-feature run of `fleet-pki` runs these
  tests.
- [ ] Given a Client with both package keys, in the one test build, when it is offered a pair,
  then it installs only when both halves verify, as the end-to-end package and self-update tests
  hold, now without `cfg`.
- [ ] Given the capability passed as absent, when a Client starts or installs with
  `verification_key_ml_dsa`, then it refuses with today's text naming the feature, and it fetches
  the floors from `GET /v1/package-floors` alone.
- [ ] Given the capability passed as absent, when a Server starts with `[packages]
  verification_key_ml_dsa`, then it refuses with today's text, and a stored pair is offered as
  bytes and reported `unchecked`.
- [ ] Given the workspace, when `cargo tree -p fleet-core -e normal,build` runs with each feature
  set, then it names no `ml-dsa`; and `fleet-core`'s manifest declares no `post-quantum`.
- [ ] Given `.github/workflows/release.yml`, when the release workflow test reads its `PQ=` list,
  then the list is `fleet-agent/post-quantum,fleet-server/post-quantum,fleet-tools/post-quantum`.
- [ ] Given the scoped and whole runs of `scripts/check-rust.sh`, when its self-test runs, then it
  holds the no-feature run of `fleet-pki` and a `post-quantum` pass without `fleet-core`; the
  pre-push gate passes.

## Read first

- Touches: `crates/fleet-pki/src/ml_dsa.rs`, `crates/fleet-pki/src/lib.rs`,
  `crates/fleet-pki/Cargo.toml`, `crates/fleet-pki/README.md`, `crates/fleet-core/Cargo.toml`,
  `crates/fleet-core/src/package.rs`, `crates/fleet-core/src/package/pair.rs`,
  `crates/fleet-core/tests/ml_dsa.rs`, `crates/fleet-agent/Cargo.toml`,
  `crates/fleet-agent/src/packages/floors.rs`, `crates/fleet-agent/src/packages/mod.rs`,
  `crates/fleet-agent/src/config/mod.rs`, `crates/fleet-agent/src/config/init.rs`,
  `crates/fleet-agent/tests/packages_e2e.rs`, `crates/fleet-agent/tests/self_update_e2e.rs`,
  `crates/fleet-server/Cargo.toml`, `crates/fleet-server/src/config.rs`,
  `crates/fleet-server/src/main.rs`, `crates/fleet-server/src/packages.rs`,
  `crates/fleet-server/src/floors.rs`, `crates/fleet-server/tests/packages.rs`,
  `crates/fleet-tools/Cargo.toml`, `scripts/check-rust.sh`, `scripts/test-check-rust.sh`,
  `scripts/check-client-platform.sh`, `.github/workflows/release.yml`,
  `crates/fleet-tools/tests/release_workflow.rs`, `README.md` (Build, Test & Run),
  `docs/ARCHITECTURE.md` (the `fleet-core` and `fleet-pki` entries).
- `docs/adr/DEV-post-quantum-in-tls-pki.md`: Context (the narrowed clauses of
  PKG-signatures-hybrid-ml-dsa §14 and SEC-agent-plane-ml-dsa-chains §3), Decision clauses 1 to
  6, Enforcement. PKG-signatures-hybrid-ml-dsa §14 for the refusals that stay.
- Golden path: the uninhabited `MlDsaKey` of `crates/fleet-tools/src/package.rs`, a type that
  stands without the feature; `fleet_pki::ml_dsa::verifies`, which the pair check calls.
- Test seam: the tests compiled only without the feature that become tests with the capability
  passed as absent: in `crates/fleet-agent/src/packages/floors.rs`,
  `crates/fleet-agent/src/config/init.rs` (two) and `crates/fleet-agent/src/config/mod.rs`, and
  in `crates/fleet-server/src/packages.rs` and `crates/fleet-server/src/config.rs` (the
  `verification_key_ml_dsa` one). `fleet-pki`'s own unit tests for the no-feature run.
- Check while working: a test compiled without a product's own feature that relies on
  `fleet-pki`'s default behaviour fails once the development dependency unifies the feature on.
  The research found none on the pair path; the Server's remaining tests compiled without its
  feature (`[tls]` and `[client_ca]` keys) depend on its own feature, which stays off.

## Blocked by

- None (can start immediately)

## Mode

with the human. DEV-maintainer-decides-agents-implement §5 sets the cap on open unattended agent
work at zero, so no ticket may run unattended. Otherwise the criteria are decided by tests, the
scope is one revert, and no decision of the human is open. Stop: a binary under an end-to-end
test that does not see `fleet-pki`'s feature through the development dependency, or a refusal
whose text would have to change, hands off with the state written here.
