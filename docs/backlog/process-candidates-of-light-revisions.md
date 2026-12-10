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
- 2026-12-06, check: no CI job lints or tests the default build of `fleet-pki` and `fleet-tls` on
  Windows or macOS. The products' development dependencies turn `post-quantum` on in both, so
  `scripts/check-client-platform.sh` builds them with it, as the store checks, G-20, the service
  smoke and the interop run do; only `scripts/check-rust.sh` tests their default code, on Linux.
  Evidence: the doubts of #266; cut to what stays open by ticket 05 of `pq-one-place`.
- 2026-12-06, check: the Packages tab's JavaScript is read by needle tests only and was never
  executed. Evidence: the hand-offs of tickets 03 and 04 of `hybrid-package-signatures`.
- 2026-12-06, check: an ADR's Enforcement named a test file that holds no such test (fixed in
  efd30ca6a). A check could hold that every test path an Enforcement names exists.
- 2026-12-07, plan writing: the spec of `crate-split-tls-pki` had ticket 01 add `fleet-pki` to the
  post-quantum list of `.github/workflows/release.yml`, a list that
  `crates/fleet-tools/tests/release_workflow.rs` asserts verbatim. Ticket 01 stopped on it, the
  human decided to leave the list, and ticket 02 corrected the spec (184dc9a03). A spec that
  changes a file could name the tests that read that file, found by a search for its path.
- 2026-12-07, measures: the hand-offs of both tickets of `crate-split-tls-pki` read
  `tokens - | checks - s | review rounds 0`, though ticket 02 had a review whose seven findings
  were folded in and its pre-push `check-all` took 1202 s. Step 6 of the revision had no
  measures to read for the second revision running.
  2026-12-10: the `Measures:` lines of #274, #275, #287, #289 and #290 read `tokens -`, and #283,
  which landed five tickets, has none. Step 6 had no tokens to read for the third revision running.
  Drafted: 2026-12-10
- 2026-12-10, check: `scripts/sensor-timed-waits.sh` reads a test that a split carries into a new
  file as added, because git sees no rename where the old file stays or the move edits it much.
  Evidence: in ticket 02 of `crate-split-transport`, three sleeps of the moved
  `crates/fleet-transport/tests/server_listen.rs` needed a `// timed:` reason; in #291 the
  pre-push hook refused the first push for the waits of `crates/opamp-connect/src/server.rs`,
  fixed in c28797340. The same push failed the traceability check on a test renamed by the move
  that an ADR's *Enforcement* names; the targeted checks before it had not run that check.
- 2026-12-10, record: accepted ADRs link source files by path, so each move of a file breaks
  their links and needs a human instruction to repoint the targets. Evidence: tickets 02 and 03 of
  `crate-split-transport` repointed six links of two ADRs on the instruction of 2026-12-07, and
  #291 repointed the links of six ADRs on the instruction of 2026-12-09 (290d2fc55). Their
  *Applies to* stay stale until a normalization, so the binding sensor gives a session on a moved
  file only the new crate's record (DEV-ten-crates-drivers-apart §28).
  Drafted: 2026-12-10
- 2026-12-10, convention: reviews asked three times for comments wrapped at 100 columns: the
  header of `scripts/check-rust.sh` in ticket 01 of `crate-split-transport`, a wide comment in
  #290, and five Rust comment and doc lines in #291 (c28797340, 6e3a9a039). No convention or check
  states the width of a comment in code or a script; `scripts/check-docs.sh` holds Markdown prose
  alone at 100 columns.
- 2026-12-10, check (Q-2): the reader of a proxy's answer to `CONNECT` in
  `crates/fleet-transport/src/client/tunnel.rs` parses bytes from the network and has no fuzz
  target, which Q-2 asks of every such parser. It is bounded to 8 KiB and no panic was found by
  reading it. Evidence: `fuzz/fuzz_targets/` holds none for it after `http-proxy` closed.
- 2026-12-10, convention: a test that asserts a secret is absent from a file searches for a value
  no other content carries by chance, never a prefix. Evidence: the Basic test of
  `enrolment_e2e.rs` searched for the 8 characters of `fleet:` in Base64, which a certificate's PEM
  carried now and then. It was filed as a possible leak (64bd85c46) and fixed as a test defect
  (c19900e50).
- 2026-12-10, review or check: the hand-off of #287 says "ARCHITECTURE.md: updated for the
  enrolment listener", but the overview named neither the enrolment listener nor the admission by
  token until the revision of `enrolment-by-token` added them. A review could set each new
  listener, plane, or admission path of a change against the overview's bullet for it.
- 2026-12-10, review: #287 merged with "the heads after the fixes were not reviewed again", for
  three tickets of `enrolment-by-token` among others.
  [`AGENTS.md` §5](../../AGENTS.md#5-quality-bar--definition-of-done) binds only a review of the
  whole branch at its head after a rework.
- 2026-12-10, review: a review finding of a product defect was fixed without a regression test,
  though [`AGENTS.md` §5](../../AGENTS.md#5-quality-bar--definition-of-done) asks for one: the
  PostgreSQL share count by token, item 4 of the review of ticket 01 of `enrolment-by-token`
  (the former backlog entry
  `token-enrolment-untested-on-postgres-share-and-without-bootstrap-ca.md`; the enrolment
  store's contract now holds it). A review could ask, for each fix of a defect it
  found, which test fails without it.
- 2026-12-10, tooling: `scripts/check-all.sh` touches a checkout's tracked files only where its
  target directory lies outside it, as a linked worktree's in the main checkout's target. The main
  checkout that builds into its own `target`, shared with the worktrees, is not touched, so after a
  worktree's build it can take that build as fresh where its sources are older. Nor is a target
  directory set by `build.target-dir` in a Cargo configuration read. Evidence: the review of
  ticket 01 of `process-candidates`; the 2026-12-06 incident was a worktree's run.

**Idea.** The human decides later which lines become tickets. The next deep revision takes this
entry up
([DEV-design-revision-light-by-default §2](../adr/DEV-design-revision-light-by-default.md)): each
line the human keeps becomes a ticket, and the lines filed or dropped leave the entry.
