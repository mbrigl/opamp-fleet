# Ticket: PostgreSQL and the lease live in the HA crate

## What to build

The PostgreSQL adapters with the schema, the lease, the notifications, the batches of presence and
the commands that copy into the shared stores move to `fleet-server-ha`. No behaviour changes.
About 28,000 lines move, most of them unchanged but for their paths.

## Acceptance criteria

- [ ] Given `fleet-server`, when its normal dependencies are resolved through every crate, then
      `tokio-postgres`, `deadpool-postgres` and `tokio-postgres-rustls` are not among them, and the
      structural test fails when one is.
- [ ] Given the sources of `fleet-server`, when they are searched, then `stores::postgres` is gone,
      and the module `instance` holds only what a Server without a lease uses.
- [ ] Given the migrations of the schema before and after, when they are compared, then they are
      equal byte for byte.
- [ ] Given a database the program of `main` wrote, when `server-ha` starts on it, then it serves
      and migrates nothing.
- [ ] Given the suites on PostgreSQL before and after, when the names of the tests and the number
      of their assertions are compared, then none is missing, and the hand-off shows the
      comparison.
- [ ] Given a PostgreSQL the environment names, when these suites run from `fleet-server-ha`, then
      each passes and none skips; `scripts/check-store.sh` runs them there and fails on a skip.
- [ ] Given the move in the history, when a moved file is followed, then Git finds it as a rename.

## Read first

- Touches: `crates/fleet-server/src/stores/postgres/`, `crates/fleet-server/src/instance.rs`,
  `crates/fleet-server/src/lib.rs`, `crates/fleet-server/src/stores.rs`,
  `crates/fleet-server/Cargo.toml`, `crates/fleet-server/tests/instances.rs`,
  `crates/fleet-server-ha/`, `crates/fleet-core/tests/dependency_direction.rs`,
  `scripts/check-store.sh`, `scripts/test-check-store.sh`, `scripts/check-rust.sh`,
  `docs/ARCHITECTURE.md`.
- SRV-ha-server-own-crate, clauses 1, 2, 6, 8, 9 and 10; SRV-state-stores-contract-pair;
  SRV-server-grouped-and-ranked §1; SEC-client-secrets-kept-close §1.
- The seam: the moved suites themselves, and the structural test.
- The commit that moves the files comes first and changes nothing else; the paths follow in the
  next.

## Blocked by

- docs/plan/ha-server-apart/04-ownership-tests-move.md
- docs/plan/ha-server-apart/05-server-refuses-shared-stores.md

## Mode

with the human: the largest move, and the split of `instance` is a judgement.
