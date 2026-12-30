# Ticket: the signed statements and this project's attribute keys come from `fleet-protocol`

## What to build

What the operator tool signs, the Server checks and the Client verifies comes from one crate with
fixed examples: the statement of a package, the statement of a floor and the signature pair. The
keys `supervisor.*` and the Client's Agent type come from it too. A package signed before this
change installs after it, and the other way round.

## Acceptance criteria

- [ ] Given the fixed examples of both statements, when the crate builds each, then the bytes are
      the example's, and the examples passed against the code before the move.
- [ ] Given a fixed Ed25519 signature and a fixed pair over each statement, when they are verified,
      then they hold. One changed byte in the statement or in either half refuses them, for the
      reason today's code gives.
- [ ] Given the end-to-end tests of a package update and of a self-update, when they run, then they
      pass unchanged.
- [ ] Given a crate but `fleet-protocol` whose shipped code spells a statement's prefix, the
      signature attribute or a `supervisor.` key, when the structural tests run, then they fail.
- [ ] Given a place where the Client states its Agent type or the prefix itself, when it differs
      from `fleet-protocol`, then a test fails.
- [ ] Given an error of the signature check, when a program prints it, then the message is today's
      with its causes, through the program's own `with_causes`.
- [ ] Given `fleet-core`, when the structural tests run, then `package` and `attributes` are gone
      from it and not re-exported.

## Read first

- Touches: `crates/fleet-protocol/`, `crates/fleet-core/src/package.rs` and its directory,
  `crates/fleet-core/src/attributes.rs`, `crates/fleet-core/src/error.rs`,
  `crates/fleet-agent/src/`, `crates/fleet-server/src/`, `crates/fleet-server-ha/src/`,
  `crates/fleet-tools/src/`
- [PKG-signed-packages-and-delivery §52](../../adr/PKG-signed-packages-and-delivery.md),
  [PKG-versions-high-water-mark-floor §14](../../adr/PKG-versions-high-water-mark-floor.md),
  [SEC-post-quantum-hybrid §16](../../adr/SEC-post-quantum-hybrid.md) to
  [SEC-post-quantum-hybrid §29](../../adr/SEC-post-quantum-hybrid.md): `fleet-protocol` declares no
  feature `post-quantum` of its own, as `fleet-core` declares none.
- [DEV-client-server-own-repositories §12](../../adr/DEV-client-server-own-repositories.md): a value
  and its reader are two modules, so the Client's core may name the value.
- About 150 lines name `fleet_core::package`. A commit that only moves the files comes first.
- `docs/CONVENTIONS.md`: "A program prints a library's error only through its `with_causes`".

## Blocked by

- docs/plan/fleet-protocol-and-release/04-the-download-route-and-the-token.md

## Mode

with the human:
[DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)
runs nothing unattended. Stop after two red runs of the gate on the same cause, and hand off with
the state here.
