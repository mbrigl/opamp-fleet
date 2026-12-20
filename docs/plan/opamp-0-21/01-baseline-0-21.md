# Ticket: The fleet speaks opamp-spec v0.21.0, and the Server shows an uninstall another agent reports

## What to build

The Protocol Baseline moves from `v0.20.0` to `v0.21.0` by the procedure of the conformance
document, and the interop oracle moves to `opamp-go` v0.26.0, which implements it. The fleet's
behaviour stays as it is, but for one thing: the Server takes up `Uninstalling` and
`UninstallFailed` from any Agent, and shows them in the Agent's view of the REST API and the UI.
Their audit entry is ticket 04's, under the ADR that decides the uninstall. This is the tracer
bullet: the new schema runs through both ends and both oracles before anything is built on it.

## Acceptance criteria

- [ ] Given the vendored schema of `v0.21.0`, when the workspace builds, then the protocol crate's
      version is `0.21.0`, the schema of `v0.20.0` is gone, and the build test that holds the two
      together passes.
- [ ] Given the conformance document, when it is read, then its marker and reconciliation date name
      `v0.21.0`, its list of upstream releases since the Baseline is empty again, and every new bit
      has a row with its maturity and status: command status planned, the two attestation bits and
      the Server's attestation offer not planned with their reason.
- [ ] Given `opamp-go` v0.26.0 in the interop harness, when the interop scenarios run, then each
      passes as it did on v0.25.0.
- [ ] Given an Agent that reports a package `Uninstalling`, when an operator reads the Agent, then
      the REST API and the UI show that status, with the version the Agent still has.
- [ ] Given an Agent that reports `UninstallFailed` with a message, when the report arrives, then
      the Agent's view shows it with the message.
- [ ] Given a Server and a Client of this change, when a restart is queued and a Package installed,
      then both behave as before: no command identifier is set and no command status is reported.

## Read first

- Touches: `crates/hivevm-opamp/build.rs`, `crates/hivevm-opamp/Cargo.toml`,
  `crates/hivevm-opamp/proto/`, `crates/hivevm-opamp/src/lib.rs`, the `v0.20.0` fixtures of
  `scripts/test-check-release-build.sh`, `scripts/test-check-rust.sh` and
  `scripts/test-check-protocol-baseline.sh`, `docs/CONFORMANCE.md`, `interop/go.mod`,
  `interop/main.go`,
  `crates/fleet-agent/tests/interop_opamp_go.rs`, `crates/fleet-server/src/fleet/session.rs`,
  `crates/fleet-server/src/fleet/views.rs`, `crates/fleet-server/src/operator_plane/api/agents.rs`,
  `crates/fleet-server/static/index.html`
- The procedure: `docs/CONFORMANCE.md`, section *Upgrading the Baseline*; the last move,
  `v0.19.0` to `v0.20.0`, in that document's history.
- The golden path: how the Server takes up `package_statuses` and writes `package.outcome`.
- The seam: the interop scenarios, and the Server's package status tests.
- The changelog: `CHANGELOG.md`, for the Baseline move and the two statuses an operator now sees.

## Blocked by

- None (can start immediately)

## Mode

with the human: it moves a pin the whole protocol rests on, and the oracle's behaviour on its new
release is unknown until the interop job has run.
