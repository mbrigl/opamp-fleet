# Ticket: the signing file stands once, and the Packages tab refuses a field it does not know

## What to build

`opamp-fleetctl` reads and writes a signing file with the types of `fleet-protocol`. The Packages
tab states the formats in JavaScript, and a test compares them with `fleet-protocol`. An operator
who imports a file with a field the page does not know is told so, and no signature is written.

## Acceptance criteria

- [ ] Given a signing file of either format, when `opamp-fleetctl package sign --signing-info` signs
      it, then the file it writes is byte for byte the one before this change, and matches the fixed
      example of its format.
- [ ] Given a file with an unknown field at the top or in an entry, or an unknown format, when
      `opamp-fleetctl` reads it, then it refuses it with today's message.
- [ ] Given a signing file with an unknown field at the top or in an entry, when an operator imports
      it in the Packages tab, then the page names the field and sends no request. Before this change
      it writes the signatures.
- [ ] Given a `opamp-fleet-signing-v1` file that carries `signature_ml_dsa`, when either reader
      takes it, then both decide alike, as `opamp-fleetctl` decides today.
- [ ] Given each fixed example, when the page imports it, then it writes the signatures as today.
- [ ] Given the formats the page states, when they differ from those of `fleet-protocol`, then a
      test fails.

## Read first

- Touches: `crates/fleet-protocol/`, `crates/fleet-tools/src/signing.rs`,
  `crates/fleet-server/static/index.html`, `crates/fleet-server/tests/ui_packages.rs`,
  `crates/fleet-server/tests/rest_api.rs`, `docs/manual/tools.md`, `CHANGELOG.md`
- [DEV-client-server-own-repositories §12](../../adr/DEV-client-server-own-repositories.md) and
  [DEV-client-server-own-repositories §15](../../adr/DEV-client-server-own-repositories.md);
  [SEC-post-quantum-hybrid §28](../../adr/SEC-post-quantum-hybrid.md); in
  [PKG-signed-packages-and-delivery](../../adr/PKG-signed-packages-and-delivery.md) the clause that
  holds `opamp-fleet-signing-v1`.
- The browser tests to copy: the two imports in `crates/fleet-server/tests/ui_packages.rs`
  ([DEV-tests-nextest-sensor-chromium](../../adr/DEV-tests-nextest-sensor-chromium.md)).

## Blocked by

- docs/plan/fleet-protocol-and-release/03-the-protocol-crate-with-the-floors.md

## Mode

with the human:
[DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)
runs nothing unattended. Stop after two red runs of the gate on the same cause, and hand off with
the state here.
