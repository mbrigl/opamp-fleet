# Process candidates of light design revisions

**Kind:** process.

**Observed.** A light design revision files a ticket only for a finding that prevents a defect of
the product
([DEV-design-revisions-mostly-light §1](../adr/DEV-design-revisions-mostly-light.md)).
Each finding about a check, a convention, a script, CI, or the record goes here as one line, with
its evidence and the date of the revision that found it.

The deep revision of 2026-12-27 took up each line before it; the criterion of the audit record,
the one it left, is Q-9 of the normalization that followed it.

Open, from the revision of 2026-12-31 that closes `fleet-protocol-and-release`:

- The record: OPS-operator-program-fleetctl and the two PKG- records still name module paths of
  what moved: `fleet_core::package::statement` and `floor_statement`, left by #395, and
  `fleet_core::identity::pkcs12` and `pkcs12::file`, left by #396, which reverted its own change
  of them (3cf853b6); PKG-versions-high-water-mark-floor names `fleet_core::version::parse`,
  moved to `hivevm-release` by #388. The spec let a ticket change a moved file's path and link
  alone.
- The record: SEC-client-secrets-kept-close lists the manifests that take `zeroize` and not
  `crates/fleet-protocol/`, which holds an enrolment token since #392 and a bootstrap file's key
  since #396 (hand-off of #396, *Doubts*). It still lists `crates/fleet-core/`, deleted by #401;
  the stale comment over `zeroize` in that crate's manifest went with it.
- A check: each program claims the same library errors in its own `leaves_cause`, so a library
  error added in `fleet-protocol` takes three edits. The review of #395 found the Client mapping
  one by hand, and #396 added the same claims in three files. Since #401 `with_causes`,
  `causes_while`, `pki_leaves_cause` and the test `the_causes_end_at_the_first_dependency` stand
  in each program's `error.rs` too, as DEV-client-server-own-repositories §10 maps them; round 1
  of the review of #401 found that test lost in the move.
- A check: the static claim check keeps an arm for `hivevm_pki::pkcs12::OpenError`, in each
  program's `error.rs` since #401, that no program meets at run time (review of #396, round 1).
- A check: the PEM guard in `fleet-server`'s `trust::ca` reads the tests of `fleet-protocol/src`,
  `fleet-core/src` and others, and only the full gate meets it. Ticket 07's examples commit
  4cd0d5c7 was red alone (hand-off c88d305b), and ticket 08's first gate run on d0cd7be5 was red
  (hand-off ec51a453).
- The specification: Q-8 lists the protocol, the transport, TLS, certificates and the file and
  archive handling as libraries of their own, not the version grammar and the platform names
  `hivevm-release` holds since #388, nor the build stamp it holds since #401. A change of its
  text is the human's.

Open, from the revision of 2027-01-01 that closes `fleet-core-goes`:

- The record: the *Applies to* of five accepted ADRs names paths that are gone.
  DEV-client-server-own-repositories names `crates/fleet-core/` and the items that leave it,
  `crates/fleet-core/src/error.rs`, and `scripts/report-changelog.sh`, which the template take-up
  of #405 deleted. OPS-each-program-stamps-its-version names `crates/fleet-core/build.rs` and
  `crates/fleet-core/src/version.rs`. SEC-client-secrets-kept-close, SEC-post-quantum-hybrid and
  OPS-operator-program-fleetctl name `crates/fleet-core/`. Evidence: hand-off of #401, *Doubts*,
  and hand-off of #405. Only a successor changes them; one that restates
  DEV-client-server-own-repositories can take the entries `libraries-that-open-a-file.md` and
  `floors-with-an-unknown-field.md` with it.
- A check to drop, the proposal of this revision
  ([NUC-design-is-revised §7](../adr/NUC-design-is-revised.md)): the nine `*_gone_from_the_core`
  tests and `the_core_holds_what_step_two_takes_and_no_more` in
  `crates/fleet-protocol/tests/contract_spelled_once.rs`, and
  `fleet_core_keeps_no_version_and_no_build_script` in `dependency_direction.rs`, decide nothing
  that `no_manifest_and_no_source_names_the_shared_crate` does not. No ADR names them. Evidence:
  review of #401, round 1, a lesser finding left to the maintainer.
- A test: `unique_pipe` in `crates/fleet-agent/src/supervisor/channel/windows.rs` names a pipe by
  the process id and the clock's nanoseconds. Two tests of one test binary that call it at once
  can get one name, and the second `bind` is then refused, as a first pipe instance must be.
  `a_peer_of_another_account_is_refused` failed with `bind: Access is denied` in the
  `client-windows` job of #401 (run 53123052614, attempt 1), and the job was run again, which
  the quality bar forbids for a flaky test
  ([`AGENTS.md` §5](../../AGENTS.md#5-quality-bar--definition-of-done)).
  The cause is inferred, not reproduced; a counter in the name rules it out.
- A test: `crates/fleet-server/tests/version_flag.rs` and
  `crates/fleet-server-ha/tests/version_flag.rs` take the version they expect from the code under
  test (review of #401, round 1, a lesser finding).
- A check: `scripts/check-moved-paths.sh` took the fixture `fleet_core::rate` of
  `a_crate_that_names_the_shared_crate_again_is_found` for the old path of the moved `rate.rs`, and
  the fixture was renamed in ticket 06 of #401, a fix no review round read (hand-off of #401).
