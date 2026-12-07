# Spec: The local checks run on what a branch changed

## Problem

A session waits for the local gate before every push and on the conclusion of a conflicted merge.
The Rust build, test and lint is nearly all of that wait: over the 109 runs of the checks the
sessions kept, it took 565 s in the median and up to 1659 s, while the next slowest check took
95 s. It builds, tests and lints the whole workspace twice, as it stands and with the
`post-quantum` feature, plus the per-feature lints of `opamp` and the per-kind lints of
`fleet-agent`, whatever the branch changed. A branch that changed one crate, or only documents,
waits as long as one that changed them all, and CI runs the same again on the pull request.

Four self-tests name no inputs, so the changed mode of the checks runs them on every branch; one of
them, the fixture isolation test, took 85 s in a full run.

## Solution

Under the changed mode of the checks, which the hooks use, the Rust checks run on the affected
crates only: the crates the branch changed and every workspace crate that depends on them, both
ways. A change to the workspace's manifest, lockfile, toolchain, Cargo configuration or the Rust
check itself runs everything, as does a run on `main`. The tests that read the tree run in every
scope. CI keeps running the whole workspace both ways on every pull request, so nothing merges
that the full run refuses. The first line of the Rust check names the affected crates, so a
session sees what was left to CI. The decision and its reasons are
[DEV-local-checks-scope-affected-crates](../../adr/DEV-local-checks-scope-affected-crates.md).

Whether cargo-nextest replaces `cargo test` is measured first; the human decides on the numbers.

## Existing behaviour

- **What changes:**
  - the Rust check gains a changed mode, and the check runner passes its own changed mode to it;
  - the four self-tests without inputs name them;
  - the README's *Build, Test & Run* and the contributing guide's description of the hooks say
    what a local run leaves to CI.
- **What must stay:**
  - a run of the Rust check without the changed mode, and so CI's `rust` job, runs exactly what
    it runs today, in the same order: the structural tests first, the refusal of an unmarked test
    that reads the tree, the dependency-graph checks of the `post-quantum` feature, both passes,
    the token tests with their skip held, the format check, both feature matrices, and the fuzz
    targets' check;
  - the variables that name a store or the G-20 stack stay out of the workspace's test run;
  - the green-tree record and the push gate of the hooks.
  - The cases of the check runner's self-test that run the Rust check with a stub `cargo` pin the
    order and the dropped variables; they must pass unchanged.
- **How callers move:** none. The hooks already run the changed mode; CI calls the Rust check
  without it.

## Goals served

None of the specification's goals directly: this serves the speed of development. It must not
weaken Q-2 (the fuzz targets' build stays a required check in CI and runs locally where it is
affected) or the checks of both builds that
[PKG-signatures-hybrid-ml-dsa §14](../../adr/PKG-signatures-hybrid-ml-dsa.md) asks for.

## User stories

1. As a session on a branch that changed only documents, I want the local gate to skip the
   workspace's build and tests except the tests that read the tree, so that I hand off in minutes.
2. As a session that changed `fleet-tools`, I want only `fleet-tools` built, tested and linted,
   both ways, so that the gate's time follows my change.
3. As a session that changed `fleet-core`, I want every crate that depends on it checked locally,
   so that a break in a dependent crate fails before the push and not only in CI.
4. As a session that changed the lockfile or the toolchain, I want the whole workspace checked, so
   that a workspace-wide change gets the full gate.
5. As the maintainer, I want CI to keep running the whole workspace both ways, so that the scoped
   local run never decides a merge.
6. As the maintainer, I want the times of the Rust check's parts and of cargo-nextest against
   `cargo test` measured on this workspace, so that I decide on cargo-nextest by numbers.
7. As a session, I want the Rust check's first line to name the affected crates or why it ran
   everything, so that I know what CI still has to show.

## Implementation decisions

- The Rust check takes the changed mode as an option; the check runner's line that runs it passes
  the option only in its own changed mode. That line is a project line in a file the template
  ships; a template finding asks for a way to hand the mode to a project's build.
- The changed paths are those the check runner reads: against the merge base with `origin/main`,
  else `main`, untracked files included, through the same library function.
- The graph of the workspace comes from Cargo's metadata, normal, build and development edges,
  never from a list in the script. The set of crates with the `post-quantum` feature is read from
  the manifests as well.
- A file outside every crate that a crate compiles in through `include_str!` or `include_bytes!`
  maps to that crate; the script finds these by reading the crates' sources.
- The tests that read the tree are the files the Rust check already enumerates by their mark; in a
  scope they run per crate with `--test`, before the scoped build.
- A build of a few crates with `-p` may build a shared dependency with other features than the
  build of the whole workspace, and the two then rebuild it in turn in the shared target
  directory. The tracer ticket measures this on a warm target directory; when it eats the gain, the
  scoped run selects its crates in a way that keeps the workspace's feature resolution, and the
  ticket says which.
- The measurement runs on a warm target directory, each part of the Rust check timed alone, and
  `cargo test` against cargo-nextest on the same scope; the numbers go into the pull request's
  hand-off. cargo-nextest is installed for the measurement only; nothing adds it to the Dev
  Container or CI before the human decides.

## Testing decisions

- A new self-test of the Rust check runs it in its changed mode with a stub `cargo` on fixture
  repositories, as the check runner's self-test already runs it; it asserts the commands the stub
  receives for each class of changed path, and the first line. Its `# Inputs:` line names the Rust
  check and the libraries it sources.
- The check runner's self-test, a file the template ships, stays as it is and keeps passing.
- A demo on the real workspace: a branch that touches only `fleet-tools`, and one that touches only
  `docs/`, each timed against the full run.

## Out of scope

- What CI runs.
- The other checks that run Cargo: the release builds, the Client's platform check, the glibc
  floor, the stores, interop, the G-20 checks.
- A compiler cache such as sccache, and separate repositories.
- The adoption of cargo-nextest itself before the human decides on the measurement.

## ADR impact

Binding:
[DEV-local-checks-scope-affected-crates](../../adr/DEV-local-checks-scope-affected-crates.md)
(proposed; it must be accepted before tickets 01 and 03 start),
[DEV-six-crates-tokio-axum-socket2](../../adr/DEV-six-crates-tokio-axum-socket2.md),
[PKG-signatures-hybrid-ml-dsa](../../adr/PKG-signatures-hybrid-ml-dsa.md),
[SEC-key-exchange-hybrid-ml-kem](../../adr/SEC-key-exchange-hybrid-ml-kem.md),
[CLT-plugins-act-through-the-core](../../adr/CLT-plugins-act-through-the-core.md),
[SRV-ui-colours-with-shiki](../../adr/SRV-ui-colours-with-shiki.md),
[DEV-maintainer-decides-agents-implement](../../adr/DEV-maintainer-decides-agents-implement.md), and
the `NUC-` ADRs as the sensor lists them, NUC-checks-are-bash above all, whose
[NUC-checks-are-bash §6](../../adr/NUC-checks-are-bash.md) the record narrows. An adoption of
cargo-nextest changes the commands of the README's *Build, Test & Run* and the Dev Container, and
needs an ADR of its own once the human decides for it.
