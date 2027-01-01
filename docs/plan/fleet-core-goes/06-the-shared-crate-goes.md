# Ticket: the structural tests move to fleet-protocol, and the shared crate goes

## What to build

The structural tests that read the workspace run from `crates/fleet-protocol/tests/`, as clause 10
maps them, and the shared crate is deleted with every mention of it in the manifests, the scripts,
CI, the fuzz workspace and the overview. With this, step 2 closes.

## Acceptance criteria

- [ ] Given the structural tests, when `cargo test -p fleet-protocol` runs, then each runs and
      passes from its new path, and none is lost: the count of tests is the same as before.
- [ ] Given the workspace, when it builds, then no manifest, script, workflow or fuzz target names
      the shared crate.
- [ ] Given a crate that names the shared crate again, when the structural tests run, then they
      fail.
- [ ] Given `fleet-protocol`'s normal dependencies, when `scripts/check-rust.sh` runs, then they are
      as before: the tests' readers of the sources are development dependencies alone.
- [ ] Given `docs/ARCHITECTURE.md`, when it is read with the tree open, then it names no shared
      crate and says where the structural tests run.

## Read first

- Touches: `crates/fleet-core/`, `crates/fleet-protocol/Cargo.toml` and `tests/`, `Cargo.toml`,
  `Cargo.lock`, `fuzz/`, `scripts/check-rust.sh`, `scripts/check-client-platform.sh`,
  `scripts/check-moved-paths.sh`, `scripts/check-staged.sh`, `scripts/report-changelog.sh`,
  `.github/scripts/check-build-hardening.sh`, `.github/workflows/`, `docs/ARCHITECTURE.md`
- [DEV-client-server-own-repositories §10 and §17](../../adr/DEV-client-server-own-repositories.md).
- The human chose on 2027-01-01 that the structural tests go to `fleet-protocol`, over a test crate
  of their own.
- The spec closes after this ticket through `design-revision`.

## Blocked by

- docs/plan/fleet-core-goes/01-the-buckets-and-the-password-file.md
- docs/plan/fleet-core-goes/02-the-pkcs11-token.md
- docs/plan/fleet-core-goes/03-a-certificates-end-and-pki-status.md
- docs/plan/fleet-core-goes/04-each-program-stamps-its-version.md
- docs/plan/fleet-core-goes/05-each-program-holds-its-own.md

## Mode

with the human:
[DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)
runs nothing unattended.
