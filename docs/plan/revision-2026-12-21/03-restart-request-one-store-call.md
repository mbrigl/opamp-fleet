# Ticket: A restart request writes its command and its pending mark in one store call

## What to build

`AppState::request_restart` in `fleet::rollout` writes the queued command
(`AgentStore::queue_command`) and then the pending mark (`AgentStore::set_restart_pending`) in two
calls of the store. Where the second fails, the store holds a queued command whose restart is never
delivered: the operator's view shows it queued for good, and the request answered an error. On
PostgreSQL another instance can read the state between the two writes.

After this ticket one call of the `AgentStore` port writes both, atomically in each adapter: the
file store and the PostgreSQL store of `fleet-server-ha`, and every wrapper of the port in the tree.

Evidence: round 1 of the review of ticket 02 of `opamp-0-21` (#346); its hand-off left it under
Doubts ("one port call for both would be atomic").

## Acceptance criteria

- [ ] Given an Agent that accepts a restart, when an operator requests one, then its record holds
      the queued command and the pending restart together, in both stores.
- [ ] Given a store that fails the write, when an operator requests a restart, then the request
      answers an error and the record holds neither the command nor the pending mark.
- [ ] Given the tests of `crates/fleet-server/tests/command_status.rs` and the restart tests of both
      transports, when they run against the file store and PostgreSQL, then they stay green.

## Read first

- Touches: `crates/fleet-server/src/fleet/rollout.rs`,
  `crates/fleet-server/src/domain/agent_store.rs`, `crates/fleet-server/src/stores/fs/agents.rs`,
  `crates/fleet-server-ha/src/stores/postgres/agents.rs`,
  `crates/fleet-server/src/fleet/ownership.rs` and `crates/fleet-server/src/fleet/fixtures.rs`
  (the wrappers of the port in tests); `operator_plane/operator_cases.rs` only passes
  `request_restart` on
- SRV-state-stores-contract-pair, for how a port method changes in both adapters;
  SRV-fleet-record-agents-hosts.
- `docs/CONVENTIONS.md`: "A migration is judged against the release that runs beside it", where
  the schema changes.

## Blocked by

- None (can start immediately)

## Mode

with the human.
[DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)
caps open unattended work at zero. Stop for the human's choice when the change needs a migration, or
after two red runs of the gate on the same cause.
