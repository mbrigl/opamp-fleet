# Ticket: each program stamps its own version

## What to build

The Client, the Server, the highly available Server and the operator tool each have a build script
that stamps the version through `hivevm_release::build::stamp`, and each reads it itself. The
shared crate's build script and `version::current` go. Every program states the same string as
before.

## Acceptance criteria

- [ ] Given each program built from a commit with and without its `version/*` tag, when it prints
      `--version` and reports `service.version`, then the string is today's; the test of the highly
      available Server's flag is new, as `version_flag.rs` holds the Server's.
- [ ] Given a build script of a program, when it runs, then it calls the stamp and restates no part
      of it (OPS-each-program-stamps-its-version §4).
- [ ] Given `the_baked_version_has_the_prescribed_shape`, when the tests run, then it passes in each
      program.
- [ ] Given the normal dependency graph of each program, when `scripts/check-rust.sh` runs, then it
      holds no `git2`.
- [ ] Given the shared crate, when the structural tests run, then it has no build script and no
      `version`.

## Read first

- Touches: `crates/fleet-core/build.rs`, `crates/fleet-core/src/version.rs`, `crates/fleet-agent/`
  (its `build.rs`), `crates/fleet-server/`, `crates/fleet-server-ha/`, `crates/fleet-tools/`,
  `.github/workflows/release.yml`, `scripts/check-rust.sh`,
  `crates/fleet-core/tests/dependency_direction.rs`, `docs/ARCHITECTURE.md`
-
  [OPS-each-program-stamps-its-version §4, §5 and §15](../../adr/OPS-each-program-stamps-its-version.md).

## Blocked by

- None (can start immediately)

## Mode

with the human:
[DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)
runs nothing unattended.
