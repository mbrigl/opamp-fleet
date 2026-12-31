# Conventions — OpAMP Fleet

> How this project writes code and tests **where no check decides it**: the judgement calls. What
> a module may know, what a test asserts and never does, the shape of an error, how a thing is
> named when the glossary has no word for it. What an entry holds, who adds it when, and where a
> convention belongs instead is [NUC-documents-are-fixed §6](adr/NUC-documents-are-fixed.md).

The why of an entry tells a convention from a habit. What the golden path already shows needs
none. Few entries that hold beat many that are skimmed; which go is
[`AGENTS.md` §5](../AGENTS.md#5-quality-bar--definition-of-done).

- **A rule changes everywhere it is stated** — a change to a rule, a step, or a name searches
  the tree for its old wording and for every citation of its anchor, and corrects them in the
  same change. A link check sees the anchor, never a sentence that restates it.
- **A comment wraps at 100 columns** — as Markdown prose does, so a diff shows the sentence that
  changed; a link or a path that does not fit stands on a line of its own. The rule
  `comments/width` of `nuc check` holds the comment lines of the file types that
  `nuc explain comments/width` names, and the commit hook runs it; review holds a comment after
  code and one in another file type.
- **A commit runs the staged checks first** — a contributor runs `scripts/check-staged.sh` before a
  commit, as the README names it; it reads what is staged, in seconds, for the manual and the role
  of a new module. The commit hook runs the documentation check alone, and
  `nuc gate` does not run it. The gate before the push found six such mistakes of
  `opamp-0-21` instead, each costing a further run of 330 to 770 s (cf33eadeb, b40c3a057,
  ea3f05165, 222c128a2). A commit that only moves files may skip them, as it may be red alone.
- **A self-test asserts what it builds** — it takes its fixtures from the tree it copies or writes
  them itself, never from the template's own ADRs, scripts, or numbers, so it holds in a derived
  project and after a normalization.
- **A self-test decides by what it sees, never by the clock** — a case asserts an output, a file,
  or a process, since a case timed in seconds breaks on a loaded runner, as one of the template's
  did (hivevm/nuc#78). A time bound only fails a run that hangs.
- **A test waits for its event, never for a time** — a test waits for what it needs to see, under a
  deadline only a defect reaches. A sleep or a timed budget that holds on an idle host fails on a
  loaded one, and a race the test meant to provoke goes unprovoked on a fast one. A wait that
  must be timed, such as the waiter's own poll, carries its reason as `// timed: <why>`, on its
  line or on a comment line right above it.
  `scripts/report-timed-waits.sh --require` fails on a sleep a change adds without one, and
  lists a `Duration` literal without one
  ([DEV-tests-nextest-sensor-chromium](adr/DEV-tests-nextest-sensor-chromium.md)). Review judges
  what the check cannot: whether a reason holds, and whether a listed literal is a wait that needs
  one. Review also catches the waits the sensor misses, a bare `sleep(` after a `use` or a
  `Duration` held in a constant.
- **A test helper names each bound a dependency waits on** — where a dependency's builder holds
  a timeout by default, the helper sets it under a constant with its `// timed:` reason, as its
  own waits carry theirs
  ([DEV-tests-nextest-sensor-chromium](adr/DEV-tests-nextest-sensor-chromium.md)). The sensor sees
  no default, and chromiumoxide's start of 20 seconds turned all four browser tests red in CI
  (f9257a1e6, #299).
- **A test fails where what it decides is gone** — before a test is handed off, its author asks
  whether it would still pass without the path or the rule it names. One that takes the same
  answer from two paths decides neither: the test that a Plugin's program runs through the second
  service passed through the Client too, until it also asserted that nothing runs once the service
  is gone (review of #231). An assert that a parse already guarantees decides nothing either
  (66957b200).
- **A commit that changes what a structural test expects lands before or with the code that needs
  it** — a review round that moves code under such a test revises the test in that commit or an
  earlier one, and puts its fixups in that order before the hand-off. The checks before a push see
  only the tip, so a commit between would be red alone, and a bisect stops on it: 6c6ccc987 was,
  until 932481ae1 revised the ranks. The one exception is a commit that only moves files, so that
  Git follows them as renames: it may be red alone, and its message says so, as the moves of
  3a2b3979f and db002a456 were. A new source file of a library crate takes its role in
  `ROLES` of `crates/fleet-core/tests/dependency_direction.rs` in the commit that adds it:
  9efac0df3 and 6e713bd6d each added a module without one, and only the gate found it (cf33eadeb,
  222c128a2).
- **A structural test reads the syntax, never words** — a test that decides a rule over source or
  configuration parses it and asserts on items and keys. A word moves into a comment: the
  release-workflow test failed on one (a0dc7cd17), and a hand lexer missed test code that a syntax
  tree cuts (d54447ce8). Its first line begins `//! Structural:` and says what it reads, so
  `scripts/check-rust.sh` runs it before the workspace's build, and a refusal fails early. A test
  file that names `"CARGO_MANIFEST_DIR"` to read the tree and decides no such rule carries
  a line `//! Not structural:` with its reason. `check-rust.sh` fails on such a file with neither.
- **A test runs with the crate it decides** — so that crate's own `cargo test` runs it. The
  at-calls test sat in the crate that held the calls, and the Client's tests never ran it
  (17e0754ef).
- **A test reads a certificate's PEM through the crate the guard allows** — a test in a tree that
  `no_code_reads_a_request_through_another_pem_reader` reads takes a certificate's DER through
  `hivevm_tls::certificates`, or decodes its base64 itself, never through `x509_parser::pem` or
  another PEM reader. The guard reads tests too, and it made the examples' commit of ticket 07 of
  `fleet-protocol-and-release` red (4cd0d5c7) and the gate of ticket 08 red, a further run of
  626 s (d0cd7be5).
- **A test reaches a binary of the workspace by `CARGO_BIN_EXE_<name>` alone** — never by a path
  beside its own binary, which Cargo may move. The harness of the Supervisor kinds looked for
  `stub_agent` one directory up from `deps/`; Cargo 1.100 builds a test binary elsewhere, and every
  kind's test failed (c7a9ede33, #358, whose checks took 791 s). A test that runs itself again
  takes `std::env::current_exe()`.
- **A test asks only what every platform its crate's CI runs on gives** — a Client crate's tests
  run on Linux, macOS and Windows. A test refuses a connection at `127.0.0.1:1`, never at a port
  it freed or bound without listening, and binds only `127.0.0.1`, `::1`, or a loopback address
  the `client-macos` job of `ci.yml` aliases to `lo0`. It waits for an event that cannot
  reverse, never for a first `Pending`, and states the platforms on which a full buffer holds.
  Each of these passed on Linux and failed on macOS or Windows in #258 (b7b832a21, f9ca7ac9a,
  e7293c985), or raced under load (97b3f88db, f28bee294). A test that provokes a failed move
  renames a directory onto a directory that is not empty: a Windows rename replaces a file with a
  directory, so a move meant to fail passed on Linux and failed only in the `client-windows` job
  (5952319ba, #350).
- **A rule two paths apply is one function** — two paths that admit the same input, or derive
  the same value from it, call one function. Two routes, a Gateway and the Server, or a list and
  a view of the same Agent are such paths. A second copy drifts: the path it misses admits what
  the other refuses, or shows what the other does not.
- **An item lives in the context it changes, and a test with the context it verifies** — in a module
  split by context, such as the Server's `fleet`, a method goes to the context whose state it
  changes, not to the one it reads. One that two contexts claim, or that a context ranked below
  calls, goes down below its callers (SRV-groups-ranked-stores-behind-ports §10): to a context whose
  file an ADR already binds it by, and to the module root only where it names no context (`persist`
  went to the root, then to `ownership`). A unit test goes to the context whose behaviour it
  decides, with the helpers only it uses. A reviewer reads from the file which context a change may
  affect, and a test elsewhere hides which context it pins.
- **A context calls another's private item through `pub(super)`, never `pub`** — a private
  method of one context that another context calls becomes `pub(super)`. A `pub` method in any
  context's `impl AppState` widens the public interface of `AppState` for every caller of the
  crate.
- **An ADR's Enforcement names the suite a test joins only after finding it** — before an ADR is
  proposed, its author opens the suite its tests will join and names that file. A place the
  author guessed from the module's name cost a rework or a red run in eight tickets of
  `client-bounds`: a test in a core module that may name no clock (dd212729e), a module in a
  crate that only the Client uses (852ffa2af), and a script test that lives in `fleet-tools`
  (a23c613ab). A ticket's *Read first* names it the same way. A test that reaches a
  `#[cfg(test)]` seam is a unit test: ticket 18 of 2026-11-30 named `tests/` for one.
- **An ADR claims only what its author found in the tree** — each behaviour its *Context* or
  *Consequences* states of the code, and each test its *Enforcement* names, is read before the
  ADR is proposed. An accepted record cannot be corrected outside a supersession. One said that
  the Gateway holds a thread per download (SEC-tls13-transports-bounded), and one named seven
  tests without its marker (5b559150b).
- **A departure from an accepted ADR waits for its successor, never for the next normalization**
  — a normalization changes no decision
  ([NUC-decisions-are-proposed-then-accepted §8](adr/NUC-decisions-are-proposed-then-accepted.md)).
  A review fix that the clause does not allow proposes the successor in the same branch. In
  `client-bounds`, `/norestart` and the uncounted `416` were left as notes for a normalization
  and broke two binding records.
- **A check that differs with ML-DSA-65 takes the answer as `ml_dsa_65: bool`** — under that
  name and no other, and the name means the capability alone. `dependency_direction.rs` finds a
  capability check by that parameter, so one named otherwise escapes it and production may pass
  it a literal unseen
  (SEC-post-quantum-hybrid §5; the hand-off of ticket 05 of `pq-one-place`). A test where the
  capability is not under test passes `true`, the one test build's answer.
- **A caller tells errors apart by their kind, never by their text** — where a caller answers two
  errors differently, the error carries a kind it matches on. A message is reworded for the
  operator, and a match on its text then answers the wrong status without a test noticing.
- **A program prints a library's error only through its `with_causes`** — a library's error
  leaves its cause to `source()` (DEV-client-server-own-repositories §11), so `{e}` or `to_string()`
  on
  it in a program drops the cause the operator needs.
  `a_crate_claims_every_library_error_that_leaves_a_cause` decides that each program's list
  claims every such type it compiles; no structural test sees the type at a format site, so
  review judges that.
- **A port method that a security decision reads has no default answer** — a trait method whose
  answer admits, refuses, or revokes is required, so every implementation answers it, a wrapper
  included. A default answers for an implementation that never asked: `LedgerStore::host_holds`
  and `read_issued` answered "no" by default, and a wrapper that did not forward them failed open
  (e9f66e2c0). `CertificateSigner::requested_kind` and `issuer_kind` became required for the same
  reason (12ffd1ebe).
- **A migration is judged against the release that runs beside it** — an additive migration
  names the release before its own as the oldest Server
  ([SRV-instances-share-one-database §16](adr/SRV-instances-share-one-database.md)), and the code
  that reads its column lives with what that release leaves. Migration 22 named the release that
  adds the column, then the one before (042439abe, d73265512). A migration whose column a store
  reads at open extends the "older release" schemas of `crates/fleet-server-ha/tests/instances.rs`,
  such as `as_0_8_1` and `as_0_8_10`, with that column. Their instances run this build, which
  reads the column at open: CI's PostgreSQL job was red at 85a9e86f1, fixed only in ebc7877c4.
  Where the release before writes rows that carry new state, the ticket says before its first
  review what each of that release's writes does to that state, and the test of the older schema
  makes that write: migration 27 first named its own release, then hid stale rows behind read
  guards, then needed triggers and an ADR of its own, over five rounds of review (36f25e087,
  72e848f4d, ab4ff349c, #349).
- **A test that asserts a secret is absent searches for the whole secret** — it searches for a
  value that nothing else in the file carries by chance, never for a prefix. The Basic test of
  `enrolment_e2e.rs` searched for the eight characters of `fleet:` in Base64, which a
  certificate's PEM carried now and then. It was filed as a possible leak (64bd85c46) and was a
  defect of the test (c19900e50).
