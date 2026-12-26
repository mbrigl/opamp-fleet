# DEV-local-gate-scopes-affected-crates: Locally, the Rust checks and the release builds that nuc.toml declares run only for the crates a branch affects, and no run repeats what another run of the gate already does, while CI runs the whole workspace

- **Status:** 🟢 accepted
- **Date:** 2026-12-26
- **Deciders:** Markus Brigl
- **Applies to:** `scripts/check-rust.sh` and its self-test, `scripts/check-release-build.sh` and its self-test, the libraries under `scripts/lib/` both source for the scope, their `[[check]]` tables in `nuc.toml`, the `rust` and `release-build` jobs of `.github/workflows/ci.yml`, and every document that says what the local gate builds and tests
- **Supersedes:** [DEV-local-pq-tests-what-differs](DEV-local-pq-tests-what-differs.md)
- **Narrows:** NUC-checks-run-by-nuc §3

## Context

**Why this successor.** Template release v0.15.0 removes the runner `scripts/check-all.sh`, whose
changed mode passed `--changed` to both scripts and whose lines named them. `nuc gate` runs the
checks `nuc.toml` declares instead, each with the fixed arguments of its table, and passes it no
mode. OPS-product-checks-in-ci-workflow moves the `rust` job from `checks.yml` to `ci.yml`. This
ADR restates DEV-local-pq-tests-what-differs with that mechanism, and changes nothing else it
decided: clauses 1, 2 and 10 name `nuc.toml`, `nuc gate` and `ci.yml`.

**How the local gate came to its scope.** On 2026-12-07 the human scoped the local run of
`scripts/check-rust.sh` to the crates a branch affects. On 2026-12-09 the human took three runs that
repeat work out of the local gate, and inserted the scope of the release builds as clause 8. The
report and the gates of the first scoping therefore stand as clauses 9 and 10. The same day the
human slimmed the `post-quantum` pass, as clause 11.

**The `post-quantum` pass.** Once the three repeats were gone, a fourth remained: the `post-quantum`
pass ran every test of the affected crates a second time. On 2026-12-09 the default build listed
3079 tests and the build with the feature 3106. Of these, 97 exist only with the feature, in all
eight crates that have it, and 70 only without it; the other 3009 run in both builds. In a full run
of `scripts/check-rust.sh` the tests of the `post-quantum` pass took about 127 s.

The feature changes the code of two kinds of place. In `hivevm-pki`, `hivevm-tls` and
`hivevm-transport` it changes the cryptography and the TLS handshake itself: the provider offers
X25519MLKEM768 first, verifies ML-DSA-65 and picks an ML-DSA chain. Every test of those crates may
see that. In `hivevm-opamp-connect`, `fleet-core`, `fleet-server`, `fleet-agent` and `fleet-tools`
it adds code behind `cfg`, and the tests of that code exist only with the feature. Their other tests
run the same code in both builds, apart from the group their TLS handshakes negotiate, which the
tests of the three crates above hold.

The human decided on 2026-12-09 to slim the local `post-quantum` pass to what the feature changes,
and keep it local, rather than move the post-quantum code into one place first. On 2026-12-10 the
human moved the code into one place after all
([SEC-post-quantum-hybrid](SEC-post-quantum-hybrid.md)), and the pass went: one test build
carries the feature, and the tests of `hivevm-pki` and `hivevm-tls` run once more without it. Clause
11 records that.

**The runs that repeated work.** With the scope of 2026-12-07 the local gate was still slow. On
2026-12-09 the `pre-push` hook took 683 s and 692 s on a branch whose code change was two lockfiles,
1012 s from an empty target directory, and 816 s and 870 s on pushes that changed documents only. In
the full run, `scripts/check-rust.sh` took 555 s: about 129 s for the tests of the default pass,
about 127 s for those of the `post-quantum` pass, and the rest for builds and lints. The human kept
the local gate full: the `post-quantum` pass, while it ran, and the lints per feature set stayed
local. This decision removes runs that repeat work.

Three runs repeat work.

- **`fleet-agent` without a kind.** Clause 6, as the scope of 2026-12-07 had it, lints `fleet-agent`
  without any wrapped kind and tests it without any kind, under `cargo test`. On `main`,
  `crates/fleet-agent/Cargo.toml` declares `default = []` and no kind
  ([CLT-plugins-act-through-the-core](CLT-plugins-act-through-the-core.md)). The lint and the test
  then build and run the code that the default pass already builds, lints and tests, with a feature
  unification of their own, so with a build of their own, and about 2000 tests a second time. The
  run means something only on a branch whose `fleet-agent` declares a kind, such as a `feat/`
  branch.
- **The tests that read the tree.** Clause 7, as the scope of 2026-12-07 had it, runs each test file
  that reads the tree through `CARGO_MANIFEST_DIR` in every scope, one
  `cargo test --workspace --test <name>` each. On 2026-12-09 there were 17 such files: 11
  structural, 4 non-structural ones of `fleet-agent` and 2 of `fleet-tools`. Where the crate of a
  non-structural one is affected, the test run of the default pass runs it again. The structural
  ones run early on purpose, so a refusal comes before the build.
- **The release builds.** The runner `scripts/check-all.sh` built the Client and the Server in
  their release profile on every run. From an empty target directory on 2026-12-09 they took 121 s
  and 80 s. They run beside `scripts/check-rust.sh`, so they lengthen the run less than their sum,
  but they take its cores. The scope of 2026-12-07 left them out. A release build links the normal
  and build dependencies of its program only, so a change to a development dependency, to
  `fleet-tools`, or to a document leaves it as it was.

The CI of every pull request keeps running the whole workspace and all release builds on every
platform a program ships on.

The human decided on 2026-12-09 to take these three, and recorded them as backlog entries before.

## Decision

We will scope the local gate's Rust checks and release builds to the crates a branch affects, while
CI runs the whole workspace:

- `nuc gate` runs `scripts/check-rust.sh` and the release builds for the affected crates alone.
- No check runs work that another run of the same gate does.
- CI runs the whole workspace and every test, and builds the Client and both Server programs.

1. **Two modes.**
   - `scripts/check-rust.sh` and `scripts/check-release-build.sh` must each take an option
     `--changed`.
   - `nuc.toml` must declare both with `--changed`, so every run of `nuc gate` is scoped, with
     `--changed` or without.
   - Without the option, `scripts/check-rust.sh` must run the whole workspace, and
     `scripts/check-release-build.sh` must build the program it names.
   - The `rust` job of the `ci.yml` workflow must run `scripts/check-rust.sh` without
     `--changed`. The `release-build` job of the `ci.yml` workflow must run
     `scripts/check-release-build.sh` without `--changed`.
2. **Changed paths.** Both scripts must read the changed paths with `--changed` as
   `nuc gate --changed` reads them:
   - the paths changed in the working tree against the merge base with `origin/main`, else `main`;
   - the untracked files that git does not ignore.

   On `main`, or without such a merge base, the run must be whole.
3. **Whole-workspace inputs.** A changed path among these must make the run whole:
   - the root `Cargo.toml`, `Cargo.lock` and `rust-toolchain.toml`;
   - a file under `.cargo/`;
   - the script itself, and each library under `scripts/lib/` that it sources.
4. **Changed crates.** A crate is changed when one of these holds:
   - a changed path lies in the crate's directory;
   - a source or test of the crate compiles in a changed path through `include_str!` or
     `include_bytes!`.
5. **Affected crates.** The affected crates of `scripts/check-rust.sh` are the changed crates and
   every workspace crate that depends on one of them.
   - A dependency counts as normal, build or development dependency.
   - A dependency counts transitively.
   - The script must read the graph from Cargo, not from a list of its own.
6. **What runs for the affected crates.**
   - The build, the tests and the lint of the one pass run on the affected crates.
   - The tests and doctests of `hivevm-pki` and of `hivevm-tls` without `post-quantum` run for each
     of them that is affected, as clause 11 says.
   - The lints per feature set of `hivevm-opamp-connect`, `hivevm-pki`, `hivevm-tls` and
     `hivevm-transport` run for each of them that is affected.
   - The lint of `fleet-agent` with each wrapped kind alone runs when `fleet-agent` is affected.
   - The lint of `fleet-agent` without any kind and its test without any kind run when
     `fleet-agent` is affected and declares at least one wrapped kind. Without a kind, the one
     pass builds, lints and tests that code.
   - The tests of the keys on a token run for `fleet-server` and for `fleet-tools`, each when that
     crate is affected.
   - The check of the fuzz targets runs when a path under `fuzz/` changed, or when an affected
     crate is one that `fuzz/` depends on.
7. **What runs in every scope.**
   - Each structural test file runs on its own, before the build of the one pass.
   - A non-structural test file may read the tree through `CARGO_MANIFEST_DIR`. Such a file runs
     on its own only in a scoped run, and only when its crate is not affected. Where its crate is
     affected, or the run is whole, the test run of the one pass runs it.
   - The refusal of a file that reads the tree without its mark runs.
   - The checks of the dependency graphs that `scripts/check-rust.sh` holds run.
   - The format check runs.
8. **Release builds.** With `--changed`, `scripts/check-release-build.sh` must build the program
   it names when one of these holds, and otherwise skip the build:
   - the run is whole by clause 2 or 3;
   - the program's crate is changed;
   - a workspace crate the program's crate depends on is changed, by a normal or build dependency,
     transitively, read from Cargo.

   A development dependency does not count: it does not enter the release build.
9. **Report.** With `--changed`, each script must print its scope on its first line.
   - `scripts/check-rust.sh` names the affected crates.
   - `scripts/check-release-build.sh` says whether it builds, and why.
   - A whole run must say why it is whole. A scoped run, and a skipped build, must say that CI runs
     the whole workspace.
10. **Gates.**
    - A tree on which the `pre-push` hook's run of `nuc gate --changed` passes stays recorded as
      green.
    - The `pre-push` hook does not run the checks again on a tree recorded as green.
    - CI's run of the whole workspace and of all release builds on every pull request is the gate
      before `main`.

11. **No `post-quantum` pass.** The script runs one pass, whose test build carries the feature
    through the products' development dependencies, whole or scoped, with `--changed` or without.
    [SEC-post-quantum-hybrid §6](SEC-post-quantum-hybrid.md) decides how the tests cover what a
    default build changes. They run the tests and doctests of `hivevm-pki` and `hivevm-tls` without
    the feature. They run each refusal of a product with the capability passed as absent.

**Out of scope:**

- how the tests run, which [DEV-tests-nextest-sensor-chromium](DEV-tests-nextest-sensor-chromium.md)
  decides;
- the other checks of `nuc.toml` that run Cargo: the Client's platform check, the glibc
  floor, the stores, the interop and the G-20 checks;
- what CI runs, which stays the whole workspace with every test, the Client and both Server
  programs;
- the fuzzing itself, which the Fuzz workflow runs;
- where the `post-quantum` code lives and how many crates carry the feature, which
  [SEC-post-quantum-hybrid](SEC-post-quantum-hybrid.md) decides.

## Latitude

None.

## Alternatives considered

- **A `post-quantum` pass that tests what the feature changes,** chosen on 2026-12-09: the tests
  the build with the feature lists and the default build does not, read from two lists of
  `cargo nextest list`. It left a second build and lint of the workspace. On 2026-12-10 the human
  chose to move the code into one place instead
  ([SEC-post-quantum-hybrid](SEC-post-quantum-hybrid.md)), and the pass went.
- **The tests of a `post-quantum` pass chosen by name, or by a list in the script.** A name or a
  list drifts from the code.
- **Every test of the affected crates in a `post-quantum` pass,** as the local gate ran it until
  2026-12-09. About 3000 of the 3106 tests then ran a second time with the same code.
- **The `post-quantum` pass in CI only.** The human rejected it on 2026-12-09: the local gate keeps
  the build, the lint and the tests of the feature.
- **The runs as the scope of 2026-12-07 had them,** with the release builds on every run, outside
  the scope. Each repeats work that another run of the same gate does. On `main` the test without a
  kind runs about 2000 tests a second time, and a push of documents builds all programs in their
  release profile.
- **The `post-quantum` pass and the lints per feature set in CI only.** It would halve the local
  test time of a changed crate. The human rejected it on 2026-12-09: the local gate stays full.
- **The test without a kind on the `feat/` branches only, by hand.** It would leave the condition
  to memory. The kinds list of `crates/fleet-agent/Cargo.toml` already says whether a kind exists,
  so the script decides.
- **The non-structural tests that read the tree inside the nextest run of the default pass, added
  to its selection.** Where their crate is not affected, the selection would have to name that
  crate, and the build would then build all its targets for one test file. A filter on the nextest
  run cannot narrow what Cargo builds.
- **Workspace-wide feature unification in Cargo.** Cargo's `feature-unification` setting would let
  a build of a few crates share every artifact with the build of the whole workspace. It is
  unstable in Cargo 1.99 and needs `-Z feature-unification`, which the pinned stable toolchain
  refuses.
- **The release builds scoped by the affected crates of clause 5.** Development dependencies would
  count, and `fleet-server` and `fleet-agent` test against each other, so nearly every change to
  one would build all programs. A development dependency never enters a release build.
- **The release builds in CI only.** The human keeps the local gate full. A release build that
  fails only in CI, after a push, is what the local build is there to catch for a changed program.
- **The local run of the whole workspace,** as the gate ran before 2026-12-07. It finds every
  failure before a push. A branch that changed one crate, or none, waited up to half an hour, and
  CI runs the same again on the pull request.
- **Separate repositories per crate.** Each repository would build only its own crate. A change
  across the crates, such as the ML-DSA work that touched every crate, would split into several
  pull requests in a fixed order, and the one lockfile and the one toolchain of
  [DEV-crates-cut-by-concern](DEV-crates-cut-by-concern.md) would come apart.
- **Only the changed crates, without the crates that depend on them.** It runs least. A change to
  `fleet-core` that breaks `fleet-server` would pass locally and fail only in CI.
- **A compiler cache such as sccache.** It spares a compile that ran before with the same inputs.
  The workspace's incremental target directory already spares most of those. It spares no test
  run, and it adds a tool to the Dev Container. It stays open beside this decision.
- **A tool that computes the affected projects, such as `nx affected`.** It does what clause 5
  does, for many build systems. It adds a Node.js tool to a lean Dev Container
  ([NUC-container-hides-host-daemon](NUC-container-hides-host-daemon.md)), where Cargo already
  reports the graph.

## Sources / Prior art

- The Cargo Book, *Features*, the section *Feature unification* —
  <https://doc.rust-lang.org/cargo/reference/features.html>: Cargo builds a dependency with the
  union of the features the selected packages enable, so a build with `-p` can build a dependency
  with other features than `--workspace` does.
- The Cargo Book, *Unstable features*, the section *feature-unification* —
  <https://doc.rust-lang.org/cargo/reference/unstable.html#feature-unification>: the setting of
  the unification across the workspace, behind `-Z feature-unification`. Checked on the pinned
  toolchain on 2026-12-09: `cargo 1.99.0` ignores the setting without the flag.
- The times the `pre-push` hook printed on 2026-12-09, quoted under *Context*.
- The backlog entries of 2026-12-09 on the test without a kind, on the tests that read the tree and
  on the release builds, which this decision takes up and removes.

## Consequences

- Positive: on `main` and on every branch without a wrapped kind, a run that covers `fleet-agent`
  builds and runs its tests once per pass, not twice.
- Positive: a non-structural test that reads the tree runs once per run.
- Positive: every test runs once, in the one test build, locally and in CI.
- Positive: a push of documents, of scripts outside clause 3, or of `fleet-tools` alone builds
  no program in its release profile.
- Positive: CI still runs the whole workspace and all release builds, so
  [SEC-post-quantum-hybrid §29](SEC-post-quantum-hybrid.md) still holds.
- Negative: `scripts/check-release-build.sh` needs the changed paths and the dependency graph, which
  only `scripts/check-rust.sh` read before. The two share a library for them, so a change to it
  runs both whole.
- Negative: a change to `fleet-server` or `fleet-agent` still builds both and `fleet-tools` in the
  Rust check, through their development dependencies on each other.
- Negative: a release build that a scope skipped and that fails shows only in CI. Clause 8 counts
  every crate the program links, so a miss needs a release build that reads a file outside its
  crates in another way than clause 4 covers.
- Follow-ups: whether the self-update tests stop building the Client a second time.

## Enforcement

The self-test `scripts/test-check-rust.sh` cites this ADR with a `Verifies:` marker. It runs
`scripts/check-rust.sh --changed` with a stub `cargo` on fixture repositories, and asserts:

- the affected crates for a change in each crate, including the crates that depend on it;
- a crate changed through a file it compiles in from outside its directory;
- the whole run for each path of clause 3, on `main`, and without a merge base;
- no `post-quantum` pass, and the test runs of `hivevm-pki` and `hivevm-tls` without the feature
  only where each is affected;
- the per-feature lints, the token tests and the fuzz check only where clause 6 names them;
- the lint and the test of `fleet-agent` without a kind only when it declares a kind;
- without `--changed`, the full run;
- a non-structural test that reads the tree on its own only where its crate is not affected;
- the first line of clause 9;
- that `ci.yml` runs `scripts/check-rust.sh` without `--changed`, and that `nuc.toml` declares
  it with `--changed`.

The self-test `scripts/test-check-release-build.sh` cites this ADR with a `Verifies:` marker. It
runs `scripts/check-release-build.sh --changed` with a stub `cargo` on fixture repositories, and
asserts:

- the build for a change in the program's crate, in a crate it depends on normally, and for each
  path of clause 3;
- the skip for a change in a development dependency only, in another crate, and outside every
  crate;
- the first line of clause 9;
- that `ci.yml` runs it without `--changed`, and that `nuc.toml` declares it with `--changed`.

`nuc.toml` declares both self-tests, and `nuc gate` and the `checks` job of the `checks.yml`
workflow run them, as [NUC-checks-run-by-nuc §3](NUC-checks-run-by-nuc.md) asks. CI runs the whole
workspace and all release builds on every pull request.

**Not mechanically decidable:** the review judges whether a test or a release build reads a file
outside its crates. It judges the ways that clauses 4, 7 and 8 do not cover.
