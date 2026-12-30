# Ticket: `hivevm-release` stamps a program's version from its build script

## What to build

A program in any repository stamps its version with one call in its build script. The function
stands behind the feature `build` of `hivevm-release`, takes its values from the caller, and reads
git by the rules that hold today. The build script of `fleet-core` calls it and keeps no rule of its
own.

## Acceptance criteria

- [ ] Given a repository the test makes, when HEAD carries the tag of the version, no tag, or the
      tag of another version, then the function answers `<base>+<hash>`, answers
      `<base>-dev+<hash>`, or fails naming both versions.
- [ ] Given a base that is no strict `MAJOR.MINOR.PATCH`, an override that is none, or a directory
      outside any repository, when the function runs, then it fails and names the cause. The message
      offers no way out that does not work: today's names the override outside a repository, and the
      build still fails with it.
- [ ] Given a linked worktree, when a commit or a tag is made, then the build script runs again.
- [ ] Given a build of each program at one commit, when it prints `--version`, then the string is
      the one the build before this change printed for that commit.
- [ ] Given the normal dependency graph of each program, when `scripts/check-rust.sh` runs, then it
      fails on one that holds `git2`, and its self-test shows the failure.
- [ ] Given `scripts/check-rust.sh`, when it runs, then it lints and tests `hivevm-release` with
      `build` on in a run of its own, and its self-test shows that run.
- [ ] Given a crate that turns on `build` outside `[build-dependencies]`, or a crate but
      `hivevm-release` that names `git2`, when the structural tests run, then they fail.

## Read first

- Touches: `crates/hivevm-release/`, `crates/fleet-core/build.rs`, `crates/fleet-core/Cargo.toml`,
  `crates/fleet-core/tests/dependency_direction.rs`, `scripts/check-rust.sh`,
  `scripts/test-check-rust.sh`
- [OPS-each-program-stamps-its-version §1](../../adr/OPS-each-program-stamps-its-version.md) to
  [OPS-each-program-stamps-its-version §4](../../adr/OPS-each-program-stamps-its-version.md) and its
  *Enforcement*;
  [DEV-client-server-own-repositories §8](../../adr/DEV-client-server-own-repositories.md) and
  [DEV-client-server-own-repositories §9](../../adr/DEV-client-server-own-repositories.md).
- What stays: `crates/fleet-server/tests/version_flag.rs` and
  `crates/fleet-agent/tests/self_update_e2e.rs`, which sets `OPAMP_PRODUCT_VERSION`.
- `docs/CONVENTIONS.md`: "A self-test asserts what it builds".
- The programs get no build script for the version here. That is step 2's.

## Blocked by

- docs/plan/fleet-protocol-and-release/01-the-release-library.md

## Mode

with the human:
[DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)
runs nothing unattended. Stop after two red runs of the gate on the same cause, and hand off with
the state here.
