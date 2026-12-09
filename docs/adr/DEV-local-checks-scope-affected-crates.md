# DEV-local-checks-scope-affected-crates: Locally, the Rust checks build, test and lint only the crates a branch changed and the crates that depend on them, both ways, and CI runs the whole workspace

- **Status:** ⚪ superseded by DEV-local-checks-run-nothing-twice
- **Date:** 2026-12-07
- **Deciders:** Markus Brigl
- **Applies to:** `scripts/check-rust.sh` and its self-test, the run line of `scripts/check-rust.sh` in `scripts/check-all.sh`, the `rust` job of `.github/workflows/checks.yml`, and every document that says what the local gate builds and tests
- **Narrows:** NUC-checks-are-bash §6

## Context

The local gate is slow. `scripts/check-all.sh` runs its checks side by side, and
`scripts/check-rust.sh` is the slowest of them in every run. Its time is nearly the whole run's.
Over the 109 runs of `scripts/check-all.sh` whose output the sessions kept up to 2026-12-06,
it took between 87 s and 1659 s, 565 s in the median. The recent runs took 875 s to
1659 s. In the full run of 2026-12-06, the next slowest check took 95 s. A session waits that
long before each push, and the hook runs it again on the conclusion of a conflicted merge.

`scripts/check-rust.sh` builds, tests and lints the whole workspace twice: once as it stands, and
once with the `post-quantum` feature of each crate that has it. Five crates have that feature:
`opamp`, `fleet-core`, `fleet-server`, `fleet-agent` and `fleet-tools`. `fleet-util` has none.
Beyond the two passes, it lints `opamp` once per feature set (six runs), lints `fleet-agent` without
any wrapped kind and with each kind alone, and tests `fleet-agent` without any kind. It runs the
tests of the keys on a token against SoftHSM2 again with their output shown, and checks the fuzz
targets of `fuzz/`. All of this runs on every branch, whatever the branch changed.

[NUC-checks-are-bash §6](NUC-checks-are-bash.md) already lets `scripts/check-all.sh --changed`
skip a self-test whose inputs a branch left alone, because CI runs every self-test. The hooks run
that mode before a push and on the conclusion of a conflicted merge. The project's build, test and
lint run in full in that mode today.

The workspace has six crates
([DEV-six-crates-tokio-axum-socket2](DEV-six-crates-tokio-axum-socket2.md)).
Counting development dependencies, the graph is:

| A change to | affects |
|-------------|---------|
| `opamp` | `opamp`, `fleet-server`, `fleet-agent`, `fleet-tools` |
| `fleet-core` | every crate but `opamp` |
| `fleet-util` | `fleet-util`, `fleet-agent`, `fleet-server`, `fleet-tools` |
| `fleet-server` | `fleet-server`, `fleet-agent`, `fleet-tools` |
| `fleet-agent` | `fleet-agent`, `fleet-server`, `fleet-tools` |
| `fleet-tools` | `fleet-tools` |

`fleet-server` and `fleet-agent` each test against the other as a development dependency, so a
change to either affects both. The gain is largest on a branch that changes no crate, or only
`fleet-tools`, or leaves `opamp` and its six feature lints alone.

Not every input of the Rust checks lies in a crate's directory:

- the root `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml` and `.cargo/` decide every crate's
  build;
- `scripts/check-rust.sh` and the libraries under `scripts/lib/` it sources decide what runs;
- `fleet-tools` compiles in files of `config/examples/`, and a test of `fleet-server` compiles in a
  file of `scripts/`;
- the structural tests, and the other tests that read the tree through `CARGO_MANIFEST_DIR`, read
  `docs/`, `.github/workflows/`, `deny.toml`, `packaging/`, `fuzz/` and the sources of other
  crates;
- `fuzz/` is a workspace of its own and depends on every crate but `fleet-tools`.

The human decided the scope on 2026-12-07. The human asked about separate repositories and was
advised against them. Whether cargo-nextest replaces `cargo test` waits for a measurement on this
workspace.

## Decision

We will scope the local run of `scripts/check-rust.sh` under `scripts/check-all.sh --changed` to
the affected crates, the `post-quantum` pass included, while CI runs the whole workspace both ways.

1. **Two modes.**
   - `scripts/check-rust.sh` must take an option `--changed`.
   - `scripts/check-all.sh` must pass `--changed` to it in its changed mode, and only then.
   - Without the option, `scripts/check-rust.sh` must run the whole workspace as before.
   - The `rust` job of the `checks.yml` workflow must run `scripts/check-rust.sh` without
     `--changed`.
2. **Changed paths.** `scripts/check-rust.sh --changed` must read the changed paths as
   `scripts/check-all.sh` reads them:
   - the paths changed in the working tree against the merge base with `origin/main`, else `main`;
   - the untracked files that git does not ignore.

   On `main`, or without such a merge base, it must run the whole workspace.
3. **Whole-workspace inputs.** A changed path among these must run the whole workspace:
   - the root `Cargo.toml`, `Cargo.lock` and `rust-toolchain.toml`;
   - a file under `.cargo/`;
   - `scripts/check-rust.sh`, and each library under `scripts/lib/` that it sources.
4. **Changed crates.** A crate is changed when one of these holds:
   - a changed path lies in the crate's directory;
   - a source or test of the crate compiles in a changed path through `include_str!` or
     `include_bytes!`.
5. **Affected crates.** The affected crates are the changed crates and every workspace crate that
   depends on one of them.
   - A dependency counts as normal, build or development dependency.
   - A dependency counts transitively.
   - The script must read the graph from Cargo, not from a list of its own.
6. **What runs for the affected crates.**
   - The build, the tests and the lint of the default pass run on the affected crates.
   - The `post-quantum` pass runs on the affected crates that have the feature.
   - The lint of `opamp` per feature set runs when `opamp` is affected.
   - The lint of `fleet-agent` per kind and its test without any kind run when `fleet-agent` is
     affected.
   - The tests of the keys on a token run for `fleet-server` and for `fleet-tools`, each when that
     crate is affected.
   - The check of the fuzz targets runs when a path under `fuzz/` changed, or when an affected
     crate is one that `fuzz/` depends on.
7. **What runs in every scope.**
   - Each test file that reads the tree through `CARGO_MANIFEST_DIR` runs, structural or not.
   - The refusal of such a file without its mark runs.
   - The checks of the dependency graph of the `post-quantum` feature run.
   - The format check runs.
8. **Report.** `scripts/check-rust.sh --changed` must print the affected crates on its first line.
   A run of the whole workspace must say why it is whole. A scoped run must say that CI runs the
   whole workspace.
9. **Gates.**
   - A tree that `scripts/check-all.sh --changed` passes on stays recorded as green.
   - The `pre-push` hook does not run the checks again on a tree recorded as green.
   - CI's run of the whole workspace on every pull request is the gate before `main`.

**Out of scope:**

- whether cargo-nextest replaces `cargo test`, a later decision after a measurement;
- the other checks of `scripts/check-all.sh` that run Cargo: the release builds, the Client's
  platform check, the glibc floor, the stores, the interop and the G-20 checks;
- what CI runs, which stays the whole workspace;
- the fuzzing itself, which the Fuzz workflow runs.

## Latitude

None.

## Alternatives considered

- **The local run of the whole workspace, as today.** It finds every failure before a push. A
  branch that changed one crate, or none, waits up to half an hour, and CI runs the same again on
  the pull request.
- **Separate repositories per crate.** Each repository would build only its own crate. A change
  across the crates, such as the ML-DSA work that touched every crate, would split into several
  pull requests in a fixed order. The one lockfile and the one toolchain of
  [DEV-six-crates-tokio-axum-socket2](DEV-six-crates-tokio-axum-socket2.md) would come apart.
- **Only the changed crates, without the crates that depend on them.** It runs least. A change to
  `fleet-core` that breaks `fleet-server` would pass locally and fail only in CI.
- **The `post-quantum` pass in CI only.** It halves the local build of a changed crate. A change
  to code behind the feature would pass every local run and fail only in CI. The human chose the
  affected crates for this pass too.
- **A compiler cache such as sccache.** It spares a compile that ran before with the same inputs.
  The workspace's incremental target directory already spares most of those. It spares no test
  run, and it adds a tool to the Dev Container. It stays open beside this decision.
- **A tool that computes the affected projects, such as `nx affected`.** It does what clause 5
  does, for many build systems. It adds a Node.js tool to a lean Dev Container
  ([NUC-container-hides-host-daemon](NUC-container-hides-host-daemon.md)), where Cargo already
  reports the graph.

## Sources / Prior art

- The Cargo Book, *Features*, the sections *Feature unification* and *Resolver version 2
  command-line flags* —
  <https://doc.rust-lang.org/cargo/reference/features.html>: Cargo builds a dependency with the
  union of the features the selected packages enable. A build of a few packages with `-p` can
  therefore build a dependency with other features than `--workspace` does, and build it again.
  The page names no stable setting that unifies across the workspace.
- cargo-nextest, *How it works* — <https://nexte.st/docs/design/how-it-works/>: it runs each test
  in a process of its own, and it can retry a failed test. The follow-up measurement has to
  confirm the doctests and keep the retries off
  ([`AGENTS.md` §5](../../AGENTS.md#5-quality-bar--definition-of-done)).
- The times `scripts/check-all.sh` prints, from the runs the sessions kept, quoted under
  *Context*.

## Consequences

- Positive: a branch that changes no crate builds and tests only the tests that read the tree.
- Positive: a branch that changes only `fleet-tools` runs `fleet-tools` alone, and a branch that
  leaves `opamp` alone skips its six feature lints.
- Positive: CI still runs the whole workspace both ways, so
  [PKG-signatures-hybrid-ml-dsa §14](PKG-signatures-hybrid-ml-dsa.md) still holds: the checks
  build and test both builds.
- Negative: a failure in a crate the scope missed shows only in CI. Clause 4 names the paths a
  crate compiles in, and clause 7 runs every test that reads the tree, so a miss needs a test that
  reads a file outside its crate in another way.
- Negative: a change to `fleet-server` or `fleet-agent` still runs both and `fleet-tools`, through
  their development dependencies on each other.
- Negative: a build of a few crates with `-p` can build a shared dependency with other features
  than the build of the whole workspace. The two then rebuild it in turn in the shared target
  directory. The first ticket measures this.
- Negative: the run line of `scripts/check-rust.sh` in `scripts/check-all.sh`, a file the template
  ships, carries the changed mode. The template offers no other way to hand the mode to a
  project's build.
- Follow-ups: whether cargo-nextest replaces `cargo test`, after a measurement of both on this
  workspace.
- Follow-ups: whether the other checks that run Cargo take the same scope.

## Enforcement

The self-test `scripts/test-check-rust.sh` cites this ADR with a `Verifies:` marker. It runs
`scripts/check-rust.sh --changed` with a stub `cargo` on fixture repositories, and asserts:

- the affected crates for a change in each crate, including the crates that depend on it;
- a crate changed through a file it compiles in from outside its directory;
- the run of the whole workspace for each path of clause 3, on `main`, and without a merge base;
- the `post-quantum` pass only for affected crates with the feature;
- the per-feature lints, the token tests and the fuzz check only where clause 6 names them;
- the tests that read the tree, in a scope with no affected crate;
- the first line of clause 8;
- that `checks.yml` runs `scripts/check-rust.sh` without `--changed`.

`scripts/check-all.sh` and a job of the `checks.yml` workflow run the self-test, as
[NUC-checks-are-bash §5](NUC-checks-are-bash.md) asks. CI runs the whole workspace on every pull
request.

**Not mechanically decidable:** the review judges whether a test reads a file outside its crate in
another way than clause 4 and clause 7 cover.
