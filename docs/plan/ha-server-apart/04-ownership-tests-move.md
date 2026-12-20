# Ticket: The tests of ownership on PostgreSQL run from the HA crate

## What to build

The 47 tests of `ownership` that open a database follow through the seam of the ticket before.
After it, no unit test of the core needs a database.

## Acceptance criteria

- [ ] Given the sources of `fleet-server` outside `stores` and `instance`, when they are searched,
      then no test names `stores::postgres` or `stores::s3`.
- [ ] Given the tests of `ownership` before and after, when their names and the number of their
      assertions are compared, then none is missing, and the hand-off shows the comparison.
- [ ] Given a PostgreSQL the environment names, when the moved tests run, then each passes and none
      skips.
- [ ] Given the tests of `ownership` that open no database, when `fleet-server` is tested, then
      they still stand beside the code they test.

## Read first

- Touches: `crates/fleet-server/src/fleet/ownership.rs`,
  `crates/fleet-server/src/fleet/fixtures.rs`, `crates/fleet-server-ha/`.
- SRV-ha-server-own-crate §9; SRV-peer-is-host-or-certificate, on who carries an Agent.
- The golden path and the seam: the moved tests of the ticket before.

## Blocked by

- docs/plan/ha-server-apart/03-fleet-tests-reach-from-outside.md

## Mode

with the human: a test that lost its meaning in the move shows only to a reader.
