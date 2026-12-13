# Ticket: `hivevm-nofollow` holds the file operations that follow no link

## What to build

A new library `hivevm-nofollow` takes `nofollow` from `fleet-util` and the one private-directory
creation. The three copies of that creation, in the Server's file store, the Client's storage and
the operator tool, use it. Its rustdoc names no configuration file of this project, its errors are
typed, and it joins the structural test's list, the lint, deny and dry-run publish lists, and the
workspace's version.

## Acceptance criteria

- [ ] Given the workspace, when its shipped code is searched for a function that creates a private
      directory, then only `hivevm-nofollow` defines one.
- [ ] Given a link at a directory or file the programs open without following links, when they
      open it, then they refuse it as before, and the existing tests of `nofollow` pass in the new
      crate.
- [ ] Given a directory a program creates privately, when it is created on Unix, then its mode is
      as before; on Windows its ACL is as before.
- [ ] Given `hivevm-nofollow`, when the structural test runs, then it is a library named
      `hivevm-*`, with `publish = true` and the workspace's version, that names no workspace crate.
- [ ] Given the programs, when a refused or failed file operation reaches the user, then the
      message reads as before.

## Read first

- Touches: `crates/fleet-util/src/nofollow.rs`, a new `crates/hivevm-nofollow/`,
  `crates/fleet-server/src/stores/fs/mod.rs`, `crates/fleet-agent/src/platform/storage.rs`,
  `crates/fleet-tools/src/pki.rs`, `Cargo.toml`, `scripts/check-rust.sh`,
  `scripts/check-build-hardening.sh`, `crates/fleet-core/tests/dependency_direction.rs`.
- DEV-ten-crates-drivers-apart §11, §16, §17, §26 and §27; CLT-accounts-network-and-sysusers.
- The golden path for a new library: how `hivevm-transport` was added in its manifest, lists and
  checks.

## Blocked by

- docs/plan/libraries-by-concern/01-tls-neutral-and-typed.md

## Mode

with the human: every ticket of this project is.
