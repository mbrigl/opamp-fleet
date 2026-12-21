# SRV-status-ends-put-back-restart: A status the Agent reports for a restart ends the restart put back for it

- **Status:** 🟡 proposed
- **Date:** 2026-12-21
- **Deciders:** Markus Brigl
- **Applies to:** the take-up of a reported command status in `crates/fleet-server/src/fleet/session.rs`, `LastCommand::is_named_by` in `crates/fleet-server/src/domain/commands.rs`, `AgentStore::clear_restart_of` in `crates/fleet-server/src/domain/agent_store.rs` and its adapters in `crates/fleet-server/src/stores/fs/agents.rs` and `crates/fleet-server-ha/src/stores/postgres/agents.rs`, and the restart row of the operator manual in `docs/manual/server.md`

## Context

An instance that delivers a queued restart clears it before the send, and puts it back when it
sees the send fail
([SRV-peer-is-host-or-certificate §8](SRV-peer-is-host-or-certificate.md)). A command can reach
the Agent although the Server saw its send fail. That clause says such a command "is sent again
and restarts the Managed Process twice".

Since 0.8.16 a restart carries an identifier, and an Agent that declares `ReportsCommandStatus`
reports its status under it (opamp-spec v0.21.0). A Client of 0.8.16 answers a repeat of the
identifier it handled last with its status and restarts nothing. A Client restarted in between
has forgotten that identifier and restarts again. The Server meanwhile kept the restart queued
even after the Agent had reported that it executed or completed it, and sent it on the next
exchange.

The review of the Server's command status (#346) left this as a doubt. The human chose on
2026-12-21 that a status the Agent reports for the command ends the restart put back for it.

That departs from one sentence of an accepted clause, for this one case. This record narrows it.
It does not supersede it:

- [SRV-peer-is-host-or-certificate §8](SRV-peer-is-host-or-certificate.md): a command that reached
  the Agent although its send failed is not sent again once the Agent has reported a status for
  it. It is still sent again where no status arrives before the next exchange.

## Decision

We will end a restart put back for an Agent when that Agent reports a status under the identifier
of the restart.

1. **Which status.** `EXECUTING`, `COMPLETED`, `FAILED` or `UNSUPPORTED`, under the identifier of
   the Agent's last command. `UNSET` and a status under another identifier end nothing.
2. **What ends.** The queued restart in what the instance holds and in the store, and a put-back
   the instance keeps for retry. The status ends them whether or not it moves the command's state,
   so a repeated status ends them too.
3. **A newer request stays.** The store clears the restart only while the stored last command
   carries that identifier. A restart requested meanwhile, through this instance or another, has
   an identifier of its own and stays queued.
4. **Nothing else moves.** An Agent that reports no status, one before 0.8.16 or one without
   `ReportsCommandStatus`, is sent the restart again as before. A clear the store does not take is
   logged, as the other clears of a restart are.

**Out of scope:** commands other than a restart; the Server sends no other command.

## Latitude

None.

## Alternatives considered

- **Leave the clause as it reads.** A Client of 0.8.16 restarts nothing on the repeat, but one
  restarted in between restarts again, and the operator sees the restart queued after the Agent
  reported it completed.
- **End it only on `COMPLETED`.** `EXECUTING` already tells that the command arrived; waiting for
  the end leaves the window in which the restart goes out again.
- **Clear it whatever the stored last command is.** A request made through another instance
  between the status and the clear would be lost.
- **Supersede SRV-peer-is-host-or-certificate.** It stands for every other clause. One sentence
  narrowed is the smaller record, and the next normalization folds it in.

## Sources / Prior art

- [SRV-peer-is-host-or-certificate §8](SRV-peer-is-host-or-certificate.md), the clause this record
  narrows.
- The OpAMP specification v0.21.0, `CommandStatus` and the capability `ReportsCommandStatus`.
- The review of the Server's command status (#346), which left the doubt.
- [PKG-put-back-ends-pinned-removal](PKG-put-back-ends-pinned-removal.md), the precedent for
  narrowing a clause of a project ADR without superseding it.

## Consequences

- Positive: a restart the Agent reported is not sent again, and the operator does not see it
  queued after it completed.
- Negative / trade-offs:
  - A status report that ends a put-back writes the store once more, after the fleet lock is let
    go.
  - Where that write fails, the instance holds the restart as ended while the store still queues
    it; a catch-up may deliver it again.
- Follow-ups: the next normalization states the case in SRV-peer-is-host-or-certificate §8, and
  this record goes.

## Enforcement

- `a_status_of_a_put_back_restart_clears_it_on_files` in
  `crates/fleet-server/src/fleet/ownership.rs` and
  `a_status_of_a_put_back_restart_clears_it_on_postgres` in
  `crates/fleet-server-ha/src/fleet_tests/ownership.rs` decide clauses 1, 2 and 4.
- The agent port contract, `the_agent_port_contract_holds_on_the_filesystem` and
  `the_agent_port_contract_holds_on_postgres` in
  `crates/fleet-server-ha/src/stores/postgres/agents.rs`, decides clause 3 in both stores.
