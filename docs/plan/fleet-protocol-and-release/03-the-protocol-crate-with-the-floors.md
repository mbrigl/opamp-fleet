# Ticket: `fleet-protocol` states the package floors once, and an older Client reads a newer Server

## What to build

`fleet-protocol` comes with its first part of the contract, the package floors: the two paths and
the two bodies. The Server writes them with it, and the Client and the Gateway read them with it. A
Client whose Server serves floors with a field it does not know goes on taking a raised floor.

This is the tracer bullet of the contract. It brings what every later ticket adds to: the directory
of fixed examples, the test that only this crate spells the contract, and the check that follows a
moved test.

## Acceptance criteria

- [ ] Given a Server that raises a floor and serves the floors with one more field, when the Client
      is offered a package below the raised floor, then it refuses the offer. Before this change it
      drops the served floors with a warning and installs the package.
- [ ] Given floors with a field missing or of another type, when the Client fetches them, then it
      logs why, keeps the floors it holds and decides by them, as today.
- [ ] Given the Client's kept file of floors with an unknown field, when the Client reads it, then
      it refuses every offer as today.
- [ ] Given the two routes, when the Server answers them, then each body is byte for byte the fixed
      example, and the example passed against the code before the move.
- [ ] Given a body with an unknown field, when a Gateway relays it, then the host behind it receives
      the same bytes.
- [ ] Given a crate but `fleet-protocol` whose shipped code spells one of the two paths, when the
      structural tests run, then they fail and name the file.
- [ ] Given `fleet-protocol`, when it names `tokio`, `axum`, `std::fs` or `std::net::TcpStream`, a
      crate of this workspace but `hivevm-pki` and `hivevm-release`, or returns a `String` as an
      error, then the structural tests fail.
- [ ] Given the workspace, when the list of crates is checked, then `fleet-protocol` publishes and
      has the version `0.1.0` of its own.
- [ ] Given an accepted ADR that names a test at a path that
      [DEV-client-server-own-repositories §10](../../adr/DEV-client-server-own-repositories.md)
      maps, when the test stands at the new path, then `scripts/check-named-tests.sh` passes. A path
      the map does not hold still fails, and the self-test shows both.

## Read first

- Touches: `Cargo.toml`, `crates/fleet-protocol/` (new),
  `crates/fleet-agent/src/packages/floors.rs`, `crates/fleet-agent/src/gateway/floors.rs`,
  `crates/fleet-server/src/agent_plane/`, `crates/fleet-core/tests/dependency_direction.rs`,
  `scripts/check-named-tests.sh`, `scripts/test-check-named-tests.sh`, `docs/ARCHITECTURE.md`,
  `CHANGELOG.md`, and the lists of crates ticket 01 found
- [DEV-client-server-own-repositories §12](../../adr/DEV-client-server-own-repositories.md),
  [DEV-client-server-own-repositories §15](../../adr/DEV-client-server-own-repositories.md) and
  [DEV-client-server-own-repositories §16](../../adr/DEV-client-server-own-repositories.md), with
  its *Enforcement* for step 1;
  [PKG-versions-high-water-mark-floor §15](../../adr/PKG-versions-high-water-mark-floor.md) to
  [PKG-versions-high-water-mark-floor §17](../../adr/PKG-versions-high-water-mark-floor.md);
  [SEC-post-quantum-hybrid §24](../../adr/SEC-post-quantum-hybrid.md) and
  [SEC-post-quantum-hybrid §27](../../adr/SEC-post-quantum-hybrid.md).
- The keys of the served bodies stand in the order of the alphabet today.
  `a_floor_with_an_ml_dsa_signature_is_served_on_its_own_route` in
  `crates/fleet-server/tests/packages.rs` pins the bytes.
- An example holds no real secret. Its keys and tokens are made for it.
- The structural tests for a library's errors read the `hivevm-` crates alone today.
  [DEV-client-server-own-repositories §11](../../adr/DEV-client-server-own-repositories.md) holds
  for this crate too.
- Eleven names in five accepted ADRs break as tickets 06 to 08 move their tests:
  CLT-client-measures, CLT-modes-and-gateway-bounds, PKG-signed-packages-and-delivery,
  SEC-admission-bootstrap-ca-optional and SEC-enrolment-bootstrap-or-token.

## Blocked by

- docs/plan/fleet-protocol-and-release/01-the-release-library.md

## Mode

with the human:
[DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)
runs nothing unattended. Stop after two red runs of the gate on the same cause, and hand off with
the state here.
