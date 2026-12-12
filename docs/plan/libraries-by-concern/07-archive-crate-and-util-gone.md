# Ticket: `hivevm-archive` holds the package archive, and `fleet-util` is gone

## What to build

A new library `hivevm-archive` takes `archive` and `tree` from `fleet-util`, and behind `pack`
the packers of the operator tool. Its messages name no configuration key of this project; the
Client maps them to its wording. `fleet-core` takes the reading of a password file and the
bootstrap identity. `fleet-util` and its who-shares test are deleted. The structural test's list
becomes every `hivevm-` crate, and it gains the rules of the list of libraries and of their
versions.

## Acceptance criteria

- [ ] Given a package the operator tool packs, when the Client unpacks it, then it unpacks as
      before in every format, and the round-trip tests pass against the new crate.
- [ ] Given an encrypted archive without its key, when the Client unpacks it, then the Client
      prints the message it prints today, naming its configuration key, and `hivevm-archive`
      names no such key.
- [ ] Given the Client's normal dependency graph, when it is built, then `hivevm-archive`'s `pack`
      is off; only the operator tool turns it on.
- [ ] Given the workspace, when the structural test runs, then every crate is a `hivevm-` library
      with `publish = true`, every one but `hivevm-opamp` on the workspace's version, or one of
      `fleet-core`, `fleet-server`, `fleet-agent` and `fleet-tools` with `publish = false`; and
      every `hivevm-` crate is held to the neutral surface, the error types and the re-exports.
- [ ] Given the workspace, when it is searched, then no crate, manifest, script or document in
      force names `fleet-util` or `fleet_util`, but for the history in the record and the changelog.

## Read first

- Touches: `crates/fleet-util/`, a new `crates/hivevm-archive/`,
  `crates/fleet-tools/src/package.rs`, the Client's unpacking and the callers of `fleet_util` in
  `crates/fleet-agent/` and `crates/fleet-core/`,
  `Cargo.toml`, `scripts/check-rust.sh`, `crates/fleet-core/tests/dependency_direction.rs`,
  `docs/ARCHITECTURE.md`.
- DEV-ten-crates-drivers-apart §2, §11, §16, §17, §26 and §27;
  PKG-signed-packages-and-delivery; OPS-operator-program-fleetctl;
  SEC-bootstrap-certificates-and-enrolment.
- The golden path: ticket 06's new crate.
- After it lands, the Context's "Where the code stands" and the Enforcement's "will" of
  DEV-ten-crates-drivers-apart no longer describe the code. Ask the human for the instruction to
  update them; do not edit them without it.

## Blocked by

- docs/plan/libraries-by-concern/03-pki-one-check-and-pkcs12.md
- docs/plan/libraries-by-concern/06-nofollow-crate.md

## Mode

with the human: every ticket of this project is.
