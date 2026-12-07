# Ticket: Run the tests with cargo-nextest, if the measurement shows a gain

## What to build

Only when the human decides for it on the numbers of ticket 01: the Rust check runs the
workspace's tests with cargo-nextest, in both passes and in both modes, and runs the doctests the
way the measurement showed they need. Retries stay off, since a flaky test is a defect. The Dev
Container and CI install cargo-nextest at one pinned version. When the human decides against it,
this ticket is deleted, with the reason in the commit.

## Acceptance criteria

- [ ] Given the human's decision for cargo-nextest, when the session starts, then a proposed ADR
      records it with the numbers of ticket 01, and the human accepts it before the code changes.
- [ ] Given the Rust check, when it runs the tests, then it runs every test it ran before, the
      doctests included, and the variables that name a store or the G-20 stack stay unset.
- [ ] Given a failing test, when cargo-nextest runs it, then the run fails without a retry.
- [ ] Given the token tests, when they run, then their skip is still read and still fails a run
      that names a module.
- [ ] Given the Dev Container and the `rust` job, when they install their tools, then
      cargo-nextest is there at the pinned version.

## Read first

- Touches: `scripts/check-rust.sh`, `scripts/test-check-rust.sh`, `scripts/lib/softhsm.sh`,
  `.devcontainer/`, `.github/workflows/checks.yml`, `README.md` (*Build, Test & Run*).
- The record:
  [DEV-local-checks-scope-affected-crates](../../adr/DEV-local-checks-scope-affected-crates.md);
  [DEV-six-crates-tokio-axum-socket2 §15](../../adr/DEV-six-crates-tokio-axum-socket2.md);
  [OPS-actions-pinned-by-sha](../../adr/OPS-actions-pinned-by-sha.md) for a tool CI installs.
- Golden path: how the Dev Container and CI install cargo-deny at one version.
- Seam: the self-test of the Rust check with its stub `cargo`.

## Blocked by

- docs/plan/fast-local-checks/01-scope-default-pass-to-affected-crates.md

## Mode

with the human — nothing runs unattended
([DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)),
and it changes the toolchain. It starts only after the human decides for cargo-nextest on the
numbers of ticket 01. Stop: if cargo-nextest cannot run a test the workspace runs today,
the session hands off with a note under `.scratch/`.
