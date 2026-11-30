# Ticket: Retrying a rolled-back version sooner needs a new version

## What to build

The CHANGELOG entry of 0.8.9 on the retry, and the text of
[CLT-self-update-retries-once](../../adr/CLT-self-update-retries-once.md), tell an operator to
offer the version again to retry it sooner. That does not work as written.

The Server offers a set only when the reported aggregate differs from the assigned one.
`packages_offer` in `crates/fleet-server/src/fleet/delivery.rs` decides that. The aggregate covers
the Agent type and the package content (`aggregate_hash` in `crates/fleet-server/src/packages.rs`).
So a new rollout of the same version yields the same aggregate. The Client already echoes that
aggregate, so the Server does not offer it again. A new version is offered. The manual already says
so after the revision of 2026-11-30. The record and the CHANGELOG still say the other.

This was found by reading the code while the manual was rewritten, and it is not tested. The
session first proves it with a test on the Server's gate. Then it writes a successor of
CLT-self-update-retries-once whose text says what works, through `propose-adr`, and corrects the
CHANGELOG entry. Alternatively the human may decide that a re-offer of the same version should
work. That changes the Server's gate or the aggregate, and it is a decision of its own.

The same pass corrects three smaller departures the manual's rewrite found:

- the 0.8.9 CHANGELOG entry on `--purge` says it suits an install from "the install script", but
  `install.sh` installs a `.deb` or `.rpm`;
- the doc comment on `max_carried_agents` in `crates/fleet-agent/src/config.rs` says the limit
  applies per downstream connection, but the code applies it per host;
- `config/supervisor.toml` does not show `max_artifact_size_bytes`, `[gateway]
  max_carried_agents`, `service_namespace` or `[updates] retain_previous_secs`.

The human decided on 2026-11-30: retrying sooner means offering a new version. The Server's gate
and the aggregate stay as they are.

## Acceptance criteria

- [ ] Given a Client that echoes the aggregate of a rolled-back version, when the Server's rollout
  assigns the same version again, then a test shows whether the Server offers it.
- [ ] Given the test's answer, when the record is corrected, then a proposed successor of
  CLT-self-update-retries-once says what an operator does to retry sooner, and the CHANGELOG says
  the same.
- [ ] Given the three smaller departures, when the pass lands, then the CHANGELOG, the doc comment
  and the example configuration match the code.

## Read first

- Touches: `crates/fleet-server/src/fleet/delivery.rs`, `crates/fleet-server/src/packages.rs`,
  `CHANGELOG.md`, `crates/fleet-agent/src/config.rs`, `config/supervisor.toml`
- ADRs: CLT-self-update-retries-once, CLT-self-update-echo-outlasts-restarts,
  [PKG-signed-packages-and-delivery §50](../../adr/PKG-signed-packages-and-delivery.md).
- The proposed successor
  [CLT-self-update-marker-marks-retry](../../adr/CLT-self-update-marker-marks-retry.md), shared
  with ticket 14. Its clause 9 records this ticket's decision, and its *Enforcement* names the
  Server-gate test.
- `docs/CONVENTIONS.md`, "A departure from an accepted ADR waits for its successor, never for the
  next normalization".

## Blocked by

- None (can start immediately)

## Mode

with the human: the direction is decided, and the successor waits for the human's acceptance.
