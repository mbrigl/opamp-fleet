# Process candidates of light design revisions

**Kind:** process.

**Observed.** A light design revision files a ticket only for a finding that prevents a defect of
the product
([DEV-design-revision-light-by-default §1](../adr/DEV-design-revision-light-by-default.md)).
Each finding about a check, a convention, a script, CI, or the record goes here as one line, with
its evidence and the date of the revision that found it.

- 2026-12-06, convention: a port method that a security decision reads has no default answer.
  Evidence: in ticket 04 of `certificates-ml-dsa`, `LedgerStore::host_holds` and `read_issued`
  answered "no" by default and failed open through a wrapper that did not forward them
  (e9f66e2c0). `CertificateSigner::requested_kind` and `issuer_kind` were made required for the
  same reason (12ffd1ebe). Both were found by review, not by a check.
- 2026-12-06, check: a rustls configuration handed to reqwest offers only the ALPN protocols the
  released programs' reqwest features speak. Evidence: in ticket 02 of `certificates-ml-dsa`,
  `tls_backend_preconfigured` offered `h2` to a reqwest built without `http2`. The result was a
  panic in `opamp-fleetctl --cacert`, found by review and fixed in 3e490ed10.
- 2026-12-06, check: the SoftHSM skip check of `scripts/check-rust.sh` runs the default build
  alone. The ML-DSA token test `a_server_starts_on_both_fragments_of_the_ml_dsa_set_with_the_token`
  is compiled out there, so a skip of it in the `post-quantum` pass goes unnoticed. Evidence: the
  doubts of ticket 08 of `certificates-ml-dsa`.
- 2026-12-06, check: `scripts/check-rust.sh` checks by name that the default build links neither
  `ml-dsa` nor `libcrux-ml-kem`, and nothing checks `x509-cert` 0.3, which only `post-quantum`
  needs. Version 0.2.5 is in the default graph through another crate, so a check by name cannot
  tell them apart; `cargo tree -i x509-cert@0.3` can. Evidence: the doubts of ticket 03 of
  `certificates-ml-dsa`.
- 2026-12-06, tooling: a `scripts/check-all.sh` run in a worktree that shares its target
  directory built another worktree's `ClientTls` and failed a Supervisor test. A `touch` of the
  sources made it green. Evidence: the first run of ticket 03 of `certificates-ml-dsa`.
- 2026-12-06, plan writing: the spec rule "existing tests pass unchanged" stopped
  `hybrid-package-signatures` three times on mechanical changes (a `FloorSpec` literal in
  0c5672334, a clap-conflict assertion in 12b482cfd, ticket 01's hand-off). A spec could name added
  literal fields, migration counts and placeholder tests as allowed rather than stops.
- 2026-12-06, convention or check: the in-process "older release" instances of
  `crates/fleet-server/tests/instances.rs` are this build, so a migration whose column a store
  reads at open must extend `as_0_8_1`/`as_0_8_10`. Evidence: CI's postgres-store job red at
  85a9e86f1, fixed only in ebc7877c4 after review rounds 4–5 of #266.
- 2026-12-06, convention: the `oldest_server` of an additive migration was misjudged twice
  (042439abe, d73265512). A nullable column names the release before, and the reader tolerates
  what that release leaves.
- 2026-12-06, check cost: `scripts/check-rust.sh` builds, tests and lints four crates twice, by
  default and with `post-quantum`; `check-all` went from about 630 s to 1140 s (314da0db8) and the
  disk filled once. The feature build could run its gated crates' tests only, or in CI only.
- 2026-12-06, check: the release artifacts are built with `post-quantum`, but the store checks,
  G-20, the service smoke and the interop run the default build, and no CI job lints the default
  build on Windows or macOS. Evidence: the doubts of #266.
- 2026-12-06, check: the Packages tab's JavaScript is read by needle tests only and was never
  executed. Evidence: the hand-offs of tickets 03 and 04 of `hybrid-package-signatures`.
- 2026-12-06, check: an ADR's Enforcement named a test file that holds no such test (fixed in
  efd30ca6a). A check could hold that every test path an Enforcement names exists.

**Idea.** The human decides later which lines become tickets. The next deep revision takes this
entry up
([DEV-design-revision-light-by-default §2](../adr/DEV-design-revision-light-by-default.md)): each
line the human keeps becomes a ticket, and the lines filed or dropped leave the entry.
