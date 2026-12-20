# Ticket: S3 lives in the HA crate, and the simple Server reaches no driver

## What to build

The S3 adapter, the bridge onto its runtime and the cleanup of the staging objects follow. After it
`fleet-server` holds the filesystem alone, and the structural test keeps it so.

## Acceptance criteria

- [ ] Given `fleet-server`, when its normal dependencies are resolved through every crate, then
      `object_store` and the three PostgreSQL crates are not among them, and the structural test
      fails when one is. A case of the test shows that it fails.
- [ ] Given the sources of `fleet-server`, when they are searched, then `stores::s3` and
      `stores::bridge` are gone, and no item is public that only they needed.
- [ ] Given records on files and artifacts in S3, when `server-ha` starts, then it serves as
      `server` did before this work.
- [ ] Given the suites on S3 before and after, when the names of the tests and the number of their
      assertions are compared, then none is missing, and the hand-off shows the comparison.
- [ ] Given an S3 store the environment names, when these suites run from `fleet-server-ha`, then
      each passes and none skips; the job `s3-store` runs them there.
- [ ] Given the two release builds, when the hand-off is written, then it names the size of each
      program and the number of its dependencies, beside those of the one program on `main`.

## Read first

- Touches: `crates/fleet-server/src/stores/s3.rs`, `crates/fleet-server/src/stores/bridge.rs`,
  `crates/fleet-server/src/lib.rs`, `crates/fleet-server/Cargo.toml`, `crates/fleet-server-ha/`,
  `crates/fleet-core/tests/dependency_direction.rs`, `scripts/check-store.sh`,
  `.github/workflows/checks.yml`, `docs/ARCHITECTURE.md`.
- SRV-ha-server-own-crate §1, §2, §4 and its *Enforcement*; SRV-state-stores-contract-pair, clauses
  14, 16 and 19.
- The golden path: the move of PostgreSQL in the ticket before.
- `reqwest` stays in `fleet-server`: the export of the audit record sends through it.

## Blocked by

- docs/plan/ha-server-apart/06-postgresql-and-lease-move.md

## Mode

with the human: every ticket of this plan is.
