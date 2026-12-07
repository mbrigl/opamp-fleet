# Ticket: Measure the Rust check, and scope its default pass to the affected crates

## What to build

First the numbers, then the tracer. On a warm target directory, time each part of the Rust check
alone (the structural tests, the dependency-graph checks, both builds, both test runs, the token
tests, the format check, both clippy passes, the `opamp` feature lints, the `fleet-agent` kind
lints and its test without kinds, the fuzz check), and time `cargo test` against cargo-nextest on
the workspace and on `fleet-tools` alone. Time a build of a few crates with `-p` after a build of
the whole workspace, and the build of the whole workspace after it, to see whether the two
rebuild shared dependencies in turn. The numbers go into the hand-off, cargo-nextest's with
whether it ran the doctests.

Then the Rust check gains its changed mode, and the check runner passes it in its own. In that
mode the check reads the changed paths, decides whether the run is whole (clauses 2 and 3 of the
record), derives the changed and the affected crates from Cargo's metadata (clauses 4 and 5), and
scopes the default pass, build, tests and clippy, to the affected crates. The tests that read the
tree run in every scope, and so do the graph checks and the format check (clause 7). Its first
line names the affected crates or why the run is whole (clause 8). The `post-quantum` pass and the
feature matrices still run in full in this ticket.

## Acceptance criteria

- [ ] Given a warm target directory, when the session measures, then the hand-off carries the
      seconds of each part of the Rust check, of `cargo test` against cargo-nextest, and of the
      rebuild between a `-p` build and a workspace build.
- [ ] Given a branch that changed a file of `fleet-tools` alone, when the Rust check runs in its
      changed mode, then the default pass builds, tests and lints `fleet-tools` alone, and the
      first line names it.
- [ ] Given a branch that changed a file of `fleet-core`, when the check runs in its changed mode,
      then the default pass covers every crate but `opamp`.
- [ ] Given a branch that changed a file under `config/examples/` that `fleet-tools` compiles in,
      when the check runs in its changed mode, then `fleet-tools` is affected.
- [ ] Given a branch that changed `Cargo.lock`, `Cargo.toml`, `rust-toolchain.toml`, a file under
      `.cargo/`, the Rust check or a library it sources, or a checkout on `main`, or no merge base,
      when the check runs in its changed mode, then it runs the whole workspace and says why.
- [ ] Given a branch that changed only `docs/`, when the check runs in its changed mode, then the
      tests that read the tree, the graph checks and the format check run, and no other build,
      test or lint of the default pass.
- [ ] Given the check without its changed mode, when it runs with a stub `cargo`, then the stub
      receives exactly the commands of today, and the check runner's self-test passes unchanged.
- [ ] Given the `checks.yml` workflow, when the new self-test reads it, then it runs the Rust
      check without the changed mode.
- [ ] Given the new self-test, when the checks run, then the check runner and a job of
      `checks.yml` run it, and the documentation check holds the three lists.

## Read first

- Touches: `scripts/check-rust.sh`, `scripts/test-check-rust.sh` (new), `scripts/check-all.sh`
  (the run line of the Rust check only), `.github/workflows/checks.yml`.
- The record:
  [DEV-local-checks-scope-affected-crates](../../adr/DEV-local-checks-scope-affected-crates.md),
  its *Decision* and *Enforcement*; [NUC-checks-are-bash §5](../../adr/NUC-checks-are-bash.md),
  [NUC-checks-are-bash §6](../../adr/NUC-checks-are-bash.md),
  [NUC-checks-are-bash §9](../../adr/NUC-checks-are-bash.md);
  [DEV-six-crates-tokio-axum-socket2 §15](../../adr/DEV-six-crates-tokio-axum-socket2.md).
- Golden path: how the check runner reads its changed paths and runs a self-test only where its
  inputs changed; how the Client's platform check reads the crates the Client builds from Cargo's
  resolve.
- Seam: the cases of the check runner's self-test that run the Rust check with a stub `cargo`; the
  new self-test copies that stub.
- Conventions: the structural tests and their mark, in `docs/CONVENTIONS.md`.

## Blocked by

- None among the tickets; the record DEV-local-checks-scope-affected-crates is accepted first.

## Mode

with the human — nothing runs unattended
([DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)),
and the ticket changes the local gate. The measurement may start before the record is accepted.
Stop: if the measurement shows that a `-p` build and a workspace build rebuild shared
dependencies in turn for longer than the scope saves, the session hands the numbers to the human
before scoping, with a note under `.scratch/`.
