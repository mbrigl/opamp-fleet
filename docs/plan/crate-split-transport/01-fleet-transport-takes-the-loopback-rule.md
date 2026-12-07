# Ticket: `fleet-transport` exists, neutral and publishable, and holds the loopback rule

## What to build

The tracer bullet. A new crate `fleet-transport` takes the rule that plaintext goes to the loopback
IP literals alone from `opamp`'s endpoint module: `check_url`, `is_plaintext`, `host_of` and
`is_loopback_literal`, with their tests. It is the crate's default build and has no dependency.
The features `response`, `client`, `server` and `post-quantum` exist and are empty but for what
[DEV-nine-crates-transport-apart §29](../../adr/DEV-nine-crates-transport-apart.md) gives the
default build. `opamp`'s `client` and `server` features name the crate, the connection description
and the listener refuse plaintext through it, and every caller in the Server and the Client names
the new path. No module re-exports the old one.

The crate carries what a neutral publishable crate carries: its manifest metadata, a version of its
own below 1.0, `LICENSE`, `NOTICE`, a README and an `include` list. The structural test gives its
module a role, adds its edges, and adds it to the neutral crates. The Rust check lints it per
feature and fails when its default build has a dependency, with a case in its self-test that
shows it fails, in the style of the check that a classical `opamp` links no `fleet-pki`. The
build-hardening check holds its root to `#![forbid(unsafe_code)]`, and the other checks that list
crates take it. The architecture overview names the crate and its module.

On the human's instruction, the first commit flips
[DEV-nine-crates-transport-apart](../../adr/DEV-nine-crates-transport-apart.md) and
[CLT-proxy-tunnel-in-fleet-transport](../../adr/CLT-proxy-tunnel-in-fleet-transport.md) to
accepted, and [DEV-eight-crates-tls-pki-apart](../../adr/DEV-eight-crates-tls-pki-apart.md) and
[CLT-proxy-tunnels-by-connect](../../adr/CLT-proxy-tunnels-by-connect.md) to superseded. It moves
every citation of the two old identifiers outside the ADR directory and the changelog to the new
ones by the `normalize` skill's map script ([spec](spec.md), *Acceptance*).

## Acceptance criteria

- [ ] Given the workspace after this ticket, when the Rust check runs with and without
      `post-quantum`, then every test passes, none of them with a changed assertion, and the fuzz
      workspace compiles.
- [ ] Given a `ws://` or `http://` endpoint off the loopback in `supervisor.toml`, an offered
      connection setting, or a plaintext listen address of `server.toml` off the loopback, when the
      Client or the Server starts or takes it, then it is refused as before, through
      `fleet_transport::loopback`.
- [ ] Given `fleet-transport` built without a feature, when the Rust check reads its graph, then
      it has no dependency; given a manifest that gives it one, the check fails, and the self-test
      shows that it does.
- [ ] Given `fleet-transport`'s shipped code, when the neutrality test reads it, then it names no
      `urn:opamp-fleet:` URI, no product name, and no path into a workspace crate; given a path
      into `opamp` in it, the test fails.
- [ ] Given every manifest, when the edge test reads it, then `fleet-transport` names no workspace
      crate but `fleet-tls`, `opamp` names none but `fleet-tls` and `fleet-transport`, and no crate
      re-exports an item of `fleet-transport`; given a manifest that breaks one, the test fails.
- [ ] Given `fleet-transport` and `opamp`, when each is linted with every feature set
      [DEV-nine-crates-transport-apart §3](../../adr/DEV-nine-crates-transport-apart.md) names,
      then each lint is clean.
- [ ] Given `fleet-pki`, `fleet-tls`, `fleet-transport` and `opamp`, when `cargo publish --dry-run`
      packages them together, then each builds from its packaged sources.
- [ ] Given the tree after the first commit, when the traceability check runs, then no `Verifies:`
      marker or citation outside `docs/adr/` and `CHANGELOG.md` names either superseded record.
- [ ] Given the architecture overview, when the structural test's overview check runs, then the
      crate and its module are named.

## Read first

- Touches (old paths, for the sensor): `crates/opamp/src/endpoint.rs`,
  `crates/opamp/src/client/connection.rs`, `crates/opamp/src/server/listen.rs`,
  `crates/opamp/src/lib.rs`, `crates/opamp/Cargo.toml`, `crates/opamp/README.md`.
- Touches (new and callers): `crates/fleet-transport/`, `Cargo.toml`, every file of
  `crates/fleet-server/` and `crates/fleet-agent/` that names `opamp::endpoint::check_url`,
  `is_plaintext`, `host_of` or `is_loopback_literal` (about ten, among them
  `crates/fleet-server/src/config.rs`, `crates/fleet-agent/src/config.rs` and
  `crates/fleet-agent/src/connection.rs`), `crates/fleet-core/tests/dependency_direction.rs`,
  `scripts/check-rust.sh`, `scripts/check-client-platform.sh`,
  `scripts/check-build-hardening.sh`, `scripts/sensor-changelog.sh`, their self-tests,
  `docs/ARCHITECTURE.md`, and for the acceptance every file that cites
  `DEV-eight-crates-tls-pki-apart` (272 lines in 102 files) or `CLT-proxy-tunnels-by-connect` (28
  lines in 7 files under `docs/plan/`).
- The record: [DEV-nine-crates-transport-apart](../../adr/DEV-nine-crates-transport-apart.md), above
  all [DEV-nine-crates-transport-apart §2](../../adr/DEV-nine-crates-transport-apart.md),
  [DEV-nine-crates-transport-apart §3](../../adr/DEV-nine-crates-transport-apart.md),
  [DEV-nine-crates-transport-apart §8](../../adr/DEV-nine-crates-transport-apart.md),
  [DEV-nine-crates-transport-apart §26](../../adr/DEV-nine-crates-transport-apart.md),
  [DEV-nine-crates-transport-apart §27](../../adr/DEV-nine-crates-transport-apart.md),
  [DEV-nine-crates-transport-apart §28](../../adr/DEV-nine-crates-transport-apart.md) and
  [DEV-nine-crates-transport-apart §29](../../adr/DEV-nine-crates-transport-apart.md);
  [SEC-tls13-bounded-input-capped-waits](../../adr/SEC-tls13-bounded-input-capped-waits.md) and
  [SEC-connection-settings-never-plaintext](../../adr/SEC-connection-settings-never-plaintext.md),
  whose plaintext rule the moved code keeps;
  [NUC-decisions-are-proposed-then-accepted §5](../../adr/NUC-decisions-are-proposed-then-accepted.md)
  for the flip.
- Golden path: the commits of PR #278 and #279, which made `fleet-pki` and `fleet-tls`: the crate,
  its manifest and licence files, its roles and rules in the structural test, its per-feature lint.
- Seam: the loopback rule's unit tests, the client connection's plaintext tests, the Server's and
  the Client's configuration tests.

## Blocked by

- None (can start immediately)

## Mode

with the human — nothing runs unattended
([DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)),
and this ticket writes the acceptance of a record, adds a publishable crate, and changes the checks
that gate every merge. Stop: if an existing assertion would have to change, if a caller cannot name
the new path without a re-export, or if the map script moves a citation that is not the old
identifier, the session hands off with a note under `.scratch/`.
