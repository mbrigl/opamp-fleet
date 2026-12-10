# Ticket: One test build in the gate, and a structural test that keeps the feature in two crates

## What to build

The local gate builds, tests and lints the workspace once, and a check holds the record:

- `scripts/check-rust.sh` loses its `post-quantum` pass: its crate list, its scoped selection,
  its choice of tests by the difference of two test lists, its second build, test run and lint,
  and the header prose about them. It keeps the test run of `fleet-tls` and `fleet-pki` without
  the feature (tickets 01 and 02), and gains a `cargo check` of the libraries and binaries of
  `fleet-agent`, `fleet-server` and `fleet-tools` without it.
- Its dependency graph checks stay: the default normal and build graph names no `ml-dsa` and no
  `libcrux-ml-kem`, and the graph with the three binaries' features names both. In the default graph
  `fleet-pki` has no edge to `x509-cert` (DEV-post-quantum-in-tls-pki §1), checked on the
  inverted tree of `x509-cert`, since the same version reaches that graph through `fleet-core`'s
  `p12-keystore` (`cms`, `pkcs12`).
- `scripts/test-check-rust.sh` fails when the script runs a second workspace pass with the
  feature, omits the no-feature run, or omits the `cargo check` of the binaries.
- The structural test of the dependency direction fails when a product's source, test, example or
  build script names `feature = "post-quantum"`; when a product other than the three binaries
  declares the feature; when a binary's feature names anything but `fleet-pki/post-quantum` and
  `fleet-tls/post-quantum`; when a product names `ml-dsa`, `x509-cert` or `libcrux-ml-kem` as a
  normal or build dependency; or when a test target of a product requires the feature.
- The release workflow test holds that each binary's feature is exactly that forwarding.
- `scripts/check-client-platform.sh` stops naming the feature per crate, and
  `scripts/check-interop.sh` runs one build, in which the development dependencies already carry
  the feature, with the interop test of both chains losing its last `cfg`.
- Since ticket 02, `fleet-agent`'s development dependencies turn on `fleet-tls/post-quantum`, so
  no interop run covers opamp-go over a classical key exchange any more (Go 1.25 offers
  X25519MLKEM768 first). The interop keeps one run in which the Go side is restricted to
  classical curves (for example `CurvePreferences` X25519 and P-256 in the Go harness under
  `interop/`) against our Server and Client, so a default binary's key exchange stays covered.
  The plain interop run now also runs `opamp_go_client_against_our_server_serving_both_chains`;
  this ticket decides whether the run with the feature duplicates it and goes.
- The `README.md` table of Build, Test & Run and `docs/ARCHITECTURE.md` describe one pass.
- The process candidates the triage gave this spec leave
  `docs/backlog/process-candidates-of-light-revisions.md`: the SoftHSM skip check seen in the
  default build alone, `x509-cert` 0.3 not checked by version, the cost of the `post-quantum`
  pass, and the `pq_crates` list beside the manifests. The line on release artifacts built with
  the feature while the checks run without it is cut to what stays open, if anything does.
- This branch deletes `docs/backlog/post-quantum-in-one-place.md`; the record names it as going
  with the last ticket that implements it.

## Acceptance criteria

- [ ] Given a stub workspace, when `scripts/test-check-rust.sh` runs, then it fails on a script
  that runs a second pass with the feature, omits the no-feature run of `fleet-tls` and
  `fleet-pki`, or omits the `cargo check` of the three binaries without the feature.
- [ ] Given a product source naming `feature = "post-quantum"`, a product manifest naming
  `ml-dsa` as a normal dependency, a binary's feature naming a third crate, or a test target
  requiring the feature, when the structural test reads it, then it fails naming the place, each
  case held by a test of its reader; on the tree after ticket 04 it passes.
- [ ] Given a call outside `#[cfg(test)]` of `ClientConfig::checked`,
  `PackagesConfig::check_ml_dsa_key`, `Beside::in_dir` or `FloorFile::with_ml_dsa_key` whose
  capability argument is not `fleet_pki::ml_dsa::available()`, a literal `true` among them, when
  the structural test reads it, then it fails naming the call; each check that ticket 02 gives
  the TLS capability is held to `fleet-tls`'s answer the same way. On the tree after ticket 04 it
  passes.
- [ ] Given a default graph in which `fleet-pki` depends on `x509-cert`, when the graph check
  runs, then it fails; today's graph, with `x509-cert` reached through `p12-keystore` alone,
  passes it.
- [ ] Given `scripts/check-interop.sh` and `scripts/check-client-platform.sh`, when they run,
  then each builds once and names no `<crate>/post-quantum`; the platform check's self-test
  passes.
- [ ] Given `scripts/check-interop.sh`, when it runs, then one run has the Go side restricted to
  classical curves against our Server and our Client and passes, so the key exchange of a default
  binary is covered; and no two runs execute the same test in the same build.
- [ ] Given a whole run of `scripts/check-all.sh`, when it finishes, then it ran one workspace
  test build, and its time is noted in the hand-off beside the 1202 s of 2026-12-07.
- [ ] `docs/backlog/post-quantum-in-one-place.md` is gone, and `scripts/check-docs.sh` passes.

## Read first

- Touches: `scripts/check-rust.sh`, `scripts/test-check-rust.sh`,
  `scripts/check-client-platform.sh`, `scripts/test-check-client-platform.sh`,
  `scripts/check-interop.sh`, `crates/fleet-agent/tests/interop_opamp_go.rs`,
  `crates/fleet-core/tests/dependency_direction.rs`,
  `crates/fleet-tools/tests/release_workflow.rs`, `README.md` (Build, Test & Run),
  `docs/ARCHITECTURE.md`, `docs/backlog/post-quantum-in-one-place.md`,
  `docs/backlog/process-candidates-of-light-revisions.md`.
- `docs/adr/DEV-post-quantum-in-tls-pki.md`: Decision clause 6 and Enforcement whole; the
  narrowed clauses DEV-local-pq-tests-what-differs §6, DEV-local-pq-tests-what-differs §11 and
  DEV-ten-crates-drivers-apart §3.
- DEV-tests-run-by-nextest §1 and `docs/adr/NUC-checks-are-bash.md`, for the script.
- The process candidates' spec, `docs/plan/process-candidates/spec.md`, its triage table, for the
  lines this ticket settles.
- Golden path: the existing structural checks of
  `crates/fleet-core/tests/dependency_direction.rs`, which read every manifest's dependency
  tables; the stub `cargo` of `scripts/test-check-rust.sh`.
- Test seam: `scripts/test-check-rust.sh`, the structural test, and the release workflow test.

## Blocked by

- docs/plan/pq-one-place/04-fleetctl-keys-and-pki-on-fleet-pki.md

## Mode

with the human. DEV-maintainer-decides-agents-implement §5 sets the cap on open unattended agent
work at zero, so no ticket may run unattended. Otherwise the criteria are decided by the
self-tests and the structural test, the scope is one revert, and no decision of the human is
open. Stop: a check the record's Enforcement names that cannot be written without changing what
the record decides, or a product that still names the feature after tickets 01 to 04, hands off
with the state written here.
