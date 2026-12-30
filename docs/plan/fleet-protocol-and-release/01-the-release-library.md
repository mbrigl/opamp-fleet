# Ticket: `hivevm-release` holds the version grammar and the platform names

## What to build

A program or a Plugin that compares versions or spells a platform takes both from `hivevm-release`,
a library that names nothing of this project. The version grammar and the platform table move there
from `fleet-core` with their tests, and every caller names the new path.
`fleet_core::version::current` stays until step 2.

This is the tracer bullet for a new crate: it finds every list in the tree that names the crates.

## Acceptance criteria

- [ ] Given the workspace, when `cargo tree -p hivevm-release -e normal` runs, then it names no
      other crate of this workspace and no `git2`.
- [ ] Given the shipped code, when the structural tests run, then `fleet_core::version` holds
      `current` alone, `fleet_core::platform` is gone, and `fleet-core` re-exports neither.
- [ ] Given a token of an operating system or an architecture that is empty, longer than 16
      characters or holds another character than a lowercase letter, a digit or `_`, when the
      library refuses it, then the error is a type of the library, and the Server and the operator
      tool print today's message. An unknown token of the right shape passes unchanged.
- [ ] Given the Plugin port, when the structural tests run, then `written_as_semver` is a function
      of the port that calls `hivevm_release` and no re-export, and a Plugin still names the port
      alone. `kept_link` in `crates/fleet-agent/src/supervisor/port.rs` is the pattern.
- [ ] Given a change to `crates/hivevm-release/` alone, when `scripts/check-rust.sh --changed` and
      `scripts/report-changelog.sh` run, then each takes the crate as one of the workspace's.

## Read first

- Touches: `Cargo.toml`, `crates/hivevm-release/` (new), `crates/fleet-core/src/version.rs`,
  `crates/fleet-core/src/platform.rs`, `crates/fleet-core/tests/dependency_direction.rs`,
  `crates/fleet-agent/src/`, `crates/fleet-server/src/`, `crates/fleet-server-ha/src/`,
  `crates/fleet-tools/src/`, `fuzz/` (its own lockfile), `docs/ARCHITECTURE.md`
- Lists of crates: `scripts/report-changelog.sh`, `.github/scripts/check-build-hardening.sh`,
  `CONTRIBUTING.md`, and in `dependency_direction.rs` `CRATE_EDGES`, `NEUTRAL_CRATES` and `ROLES`.
  Search for `hivevm-archive` to find the rest.
- [DEV-client-server-own-repositories §4](../../adr/DEV-client-server-own-repositories.md),
  [DEV-client-server-own-repositories §8](../../adr/DEV-client-server-own-repositories.md),
  [DEV-client-server-own-repositories §9](../../adr/DEV-client-server-own-repositories.md),
  [DEV-client-server-own-repositories §10](../../adr/DEV-client-server-own-repositories.md) and
  [DEV-client-server-own-repositories §11](../../adr/DEV-client-server-own-repositories.md), and
  [OPS-each-program-stamps-its-version §9](../../adr/OPS-each-program-stamps-its-version.md).
- `docs/CONVENTIONS.md`: "A commit that changes what a structural test expects lands before or with
  the code that needs it", also for a commit that only moves files.
- The paths and links to a moved file in an accepted ADR move with it, as the spec's *Existing
  behaviour* says.
- The shape to copy: `crates/hivevm-archive/`, with its manifest, `README.md`, `LICENSE` and
  `NOTICE`.

## Blocked by

- None (can start immediately)

## Mode

with the human:
[DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)
runs nothing unattended. Stop after two red runs of the gate on the same cause, and hand off with
the state here.

The session does not start before the human has decided on the paths in accepted ADRs, as the spec's
*Existing behaviour* asks.
