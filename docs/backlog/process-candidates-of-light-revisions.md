# Process candidates of light design revisions

**Kind:** process.

**Observed.** A light design revision files a ticket only for a finding that prevents a defect of
the product
([DEV-design-revision-light-by-default §1](../adr/DEV-design-revision-light-by-default.md)).
Each finding about a check, a convention, a script, CI, or the record goes here as one line, with
its evidence and the date of the revision that found it.

- 2026-12-06, plan writing: the spec rule "existing tests pass unchanged" stopped
  `hybrid-package-signatures` three times on mechanical changes (a `FloorSpec` literal in
  0c5672334, a clap-conflict assertion in 12b482cfd, ticket 01's hand-off). A spec could name added
  literal fields, migration counts and placeholder tests as allowed rather than stops.
  Drafted: 2026-12-10
- 2026-12-07, plan writing: the spec of `crate-split-tls-pki` had ticket 01 add `hivevm-pki` to the
  post-quantum list of `.github/workflows/release.yml`, a list that
  `crates/fleet-tools/tests/release_workflow.rs` asserts verbatim. Ticket 01 stopped on it, the
  human decided to leave the list, and ticket 02 corrected the spec (184dc9a03). A spec that
  changes a file could name the tests that read that file, found by a search for its path.
  Drafted: 2026-12-10
- 2026-12-07, measures: the hand-offs of both tickets of `crate-split-tls-pki` read
  `tokens - | checks - s | review rounds 0`, though ticket 02 had a review whose seven findings
  were folded in and its pre-push `check-all` took 1202 s. Step 6 of the revision had no
  measures to read for the second revision running.
  2026-12-10: the `Measures:` lines of #274, #275, #287, #289 and #290 read `tokens -`, and #283,
  which landed five tickets, has none. Step 6 had no tokens to read for the third revision running.
  2026-12-13: the `Measures:` lines of #300 to #310 read `tokens -`, the fifth revision running.
  Drafted: 2026-12-10
- 2026-12-10, record: accepted ADRs link source files by path, so each move of a file breaks
  their links and needs a human instruction to repoint the targets. Evidence: tickets 02 and 03 of
  `crate-split-transport` repointed six links of two ADRs on the instruction of 2026-12-07, and
  #291 repointed the links of six ADRs on the instruction of 2026-12-09 (290d2fc55). Their
  *Applies to* stay stale until a normalization, so the binding sensor gives a session on a moved
  file only the new crate's record (DEV-ten-crates-drivers-apart §28).
  2026-12-13: #310 repointed the links of three ADRs and a prose test path of
  OPS-operator-program-fleetctl on the instruction of 2026-12-13, and kept the PKCS#12 codec's
  tests in `fleet-core` behind wrappers because ADRs cite them by path.
  Drafted: 2026-12-10
- 2026-12-10, review or check: the hand-off of #287 says "ARCHITECTURE.md: updated for the
  enrolment listener", but the overview named neither the enrolment listener nor the admission by
  token until the revision of `enrolment-by-token` added them. A review could set each new
  listener, plane, or admission path of a change against the overview's bullet for it.
  Drafted: 2026-12-10
- 2026-12-10, review: #287 merged with "the heads after the fixes were not reviewed again", for
  three tickets of `enrolment-by-token` among others.
  [`AGENTS.md` §5](../../AGENTS.md#5-quality-bar--definition-of-done) binds only a review of the
  whole branch at its head after a rework. 2026-12-10: tickets 01, 02 and 04 of
  `process-candidates` landed with "applied, not reviewed again" in their hand-offs; only ticket
  03 had its fixes reviewed.
  Drafted: 2026-12-10
- 2026-12-10, review: a review finding of a product defect was fixed without a regression test,
  though [`AGENTS.md` §5](../../AGENTS.md#5-quality-bar--definition-of-done) asks for one: the
  PostgreSQL share count by token, item 4 of the review of ticket 01 of `enrolment-by-token`
  (the former backlog entry
  `token-enrolment-untested-on-postgres-share-and-without-bootstrap-ca.md`; the enrolment
  store's contract now holds it). A review could ask, for each fix of a defect it
  found, which test fails without it.
  Drafted: 2026-12-10
- 2026-12-10, plan writing: a criterion and a decision of `pq-one-place` stated what the tree
  holds without a look at it. Criterion 5 of tickets 03 and 04 had `cargo tree -e normal,build`
  name no `x509-cert`, which `fleet-core` takes through `p12-keystore` (read as the ADR decides
  in ticket 03, and for tickets 04 and 05 in 3fdddc37f).
  The spec's subject and SAN types had no IP name for the certificates that carry one, so ticket 03
  stopped before its code for the human's decision. A spec could run each query its criteria quote
  and read each call site it moves while it is written.
  Drafted: 2026-12-10
- 2026-12-10, plan writing: `pq-one-place` shrank the `post-quantum` pass ticket by ticket to stay
  green, so each of its five tickets rewrote `scripts/test-check-rust.sh` (+31/-16, +80/-49,
  +31/-31, +55/-77, +152/-111). Ticket 05 deleted the cases the first four wrote, and ticket 04 met
  a latent bug of the shrinking pass, an empty default list read as one empty name. A spec that
  removes a check could weigh one removal at the end against the staged one.
- 2026-12-10, tooling: the Dev Container has no Go toolchain, so the Go side of the interop check
  (`interop/main.go`'s `--classical`, ticket 05 of `pq-one-place`) was neither formatted, vetted
  nor run before the branch left the session. Tickets 02, 03 and 05 compiled the Rust side alone and
  left the Go run to CI.
- 2026-12-10, record: DEV-post-quantum-in-tls-pki linked its backlog entry under *Sources*, so the
  link broke `scripts/check-docs.sh` once ticket 05 of `pq-one-place` deleted the entry, as the
  ADR's follow-up asks. The deletion waited for the human's instruction to repoint the link to a
  permalink (fa497a382). A check could refuse a relative link from an ADR to an entry under
  `docs/backlog/`.
- 2026-12-10, check: the capability reader of `dependency_direction.rs` knows a check by its
  parameter `ml_dsa_65`, but `fleet-core`'s `package::pair` uses the same name for the ML-DSA-65
  half of a pair and for `PairRefusal::Invalid`'s field. The reader takes any `self.ml_dsa_65` as
  a held answer, and would fail a shipped literal `PairRefusal::Invalid { ml_dsa_65: true, .. }`.
  Evidence: the review of the revision that closed `pq-one-place`.
- 2026-12-10, check: no check holds that a fuzz seed keeps its bytes. The CRLF of the seeds of
  `connect_answer` was stored as LF by `text=auto` until `fuzz/seeds/** binary` entered
  `.gitattributes` (147ac1db4); a warning of git caught it, not a check.
  `scripts/check-fuzz-targets.sh` could fail a file under `fuzz/seeds/` that `git check-attr text`
  does not read as unset.
- 2026-12-10, convention: a fuzz target's assertion of a read bound could not fail, since
  libFuzzer takes the larger of 4096 bytes and the largest seed's length as its longest input when
  no `-max_len` is given, and the largest seed was the head just past the bound. The review of
  ticket 03 of `process-candidates` found it (a must-fix); acb1ed98f added a seed past the bound by
  more than one read. A target that asserts a bound could carry such a seed, or the fuzz check
  could pass `-max_len`.
- 2026-12-10, record: DEV-timed-waits-need-reasons §4 says a line a rename carries over is not
  added; since f1127ed06 `scripts/sensor-timed-waits.sh` reads a line a move carries into another
  file as not added too. A normalization could state the move in the clause.
- 2026-12-12, check: what fails only on Windows or macOS is first seen in CI. An import unused
  only on Windows failed the Windows lint (34754a206); the refusal of a peer without a certificate
  took two red CI runs of #296, on Windows and then macOS (4c6ac2767, 50ef89b04); the move of
  `win32` under `platform/` left a helper's typed test path matching nothing (#294, b1b0f63af),
  which `test_support::test_path!` now builds from the code (f7cf37402). A move of a module could
  also search its old path in strings.
- 2026-12-12, check: a dependency's default timeout is a timed wait that
  `scripts/sensor-timed-waits.sh` does not see. The browser helper took chromiumoxide's launch
  timeout of 20 seconds, which a working Chromium passed beside the rest of the suite, and CI was
  red on all four browser tests (f9257a1e6, #299). A convention could have a test helper name
  each bound a dependency waits on, as its own waits name theirs.

- 2026-12-13, check: the targeted checks of the sessions that worked `libraries-by-concern`
  compiled neither the fuzz targets nor the Client off Unix. The first check-all of #310 failed on
  `fuzz/fuzz_targets/ml_dsa_csr.rs`, which compared an error no longer `PartialEq`, and its first
  push on a parameter unused off Unix ("Client on its platform"). A change of a public type could
  name the fuzz targets that read it among its targeted checks.
- 2026-12-13, check: `a_library_documents_itself_without_this_project` does not read this
  project's roles, the Server and the Client, in a library's doc comments; the first review of
  #310 found such comments (a lesser finding).

**Idea.** The human decides later which lines become tickets. The next deep revision takes this
entry up
([DEV-design-revision-light-by-default §2](../adr/DEV-design-revision-light-by-default.md)): each
line the human keeps becomes a ticket, and the lines filed or dropped leave the entry. A line
marked `Drafted:` is a template finding: it stays for the human to send as an issue of the
template or not.
