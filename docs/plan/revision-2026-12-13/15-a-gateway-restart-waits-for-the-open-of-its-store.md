# Ticket: A Gateway restarted while it starts waits for the open of its store

## What to build

A Client in Gateway Mode restarts its gateway task when a verified connection settings offer
takes effect (`RunOutcome::Reconfigured` in `crates/fleet-agent/src/service/runtime.rs`). The
restart aborts the old task and awaits it, then starts a new one. When the old task is still
opening its package cache, the abort ends its wait on `spawn_blocking`, but not the blocking
work: the old `open_dir` of `gateway/cache.rs` may go on emptying and rewriting
`<state_dir>/gateway-packages/` while the new task's `open_dir` does the same.

On 2026-12-13 the Checks run of `main` at d5d89a6fa (a documents-only merge, #314) failed in the
job `client-windows` on `a_verified_offer_restarts_the_gateway_and_leaves_the_supervisors_running`
(`crates/fleet-agent/tests/gateway_and_supervisor_e2e.rs`). The Client logged, 0.08 s after the
offer was verified and before the only `gateway listening` line:

```text
ERROR fleet_agent::gateway::cache: the Gateway cannot read or rewrite the store of its bindings
and carries no Agent behind it; ... reason=cannot rewrite ...\gateway-packages\bindings:
The system cannot find the file specified. (os error 2)
```

The Gateway then answered `503` to every downstream peer, as
[CLT-modes-and-gateway §16](../../adr/CLT-modes-and-gateway.md) asks of an unreadable store, and
the test timed out. In production the same restart leaves every Agent behind the Gateway
refused until an operator restarts the Client. Two concurrent opens of one directory are the
suspected cause. The session confirms or rejects it first.

This ticket makes the restart wait until the old task's open of its store has ended, or makes the
open safe against a second one, so that a gateway restarted during its start opens its store
once and serves.

## Acceptance criteria

- [ ] Given a gateway task aborted while its package cache is being opened, when a new gateway
      task opens the same directory, then the new open reads and rewrites the store without
      error, and the Gateway carries downstream Agents.
- [ ] Given that race, when the regression test runs against the code before the fix, then it
      fails, and the hand-off shows it fail.
- [ ] Given `a_verified_offer_restarts_the_gateway_and_leaves_the_supervisors_running`, when it
      runs, then it passes, with its assertions and its deadlines unchanged.
- [ ] Given the cause is not two concurrent opens, when the session has shown that, then it stops
      and hands off what the log and a reproduction show, before any fix.
- [ ] `scripts/check-all.sh` is green.

## Read first

- Touches: `crates/fleet-agent/src/gateway/cache.rs` (`PackageCache::open_with`, `open_dir`,
  `retire`), `crates/fleet-agent/src/gateway/store.rs` (`Journal::compact`),
  `crates/fleet-agent/src/gateway/mod.rs` (`run`), `crates/fleet-agent/src/service/runtime.rs`
  (`spawn_gateway`, the `Reconfigured` arm).
- [CLT-modes-and-gateway §16](../../adr/CLT-modes-and-gateway.md).
- The seam: `Knobs::create_journal` of `gateway/cache.rs` and the restart tests in
  `gateway/mod.rs` (`a_binding_outlasts_a_gateway_restart`).
- Evidence: the log of job 151043570991 of run 49102487809 (`gh run view 49102487809 --job
  151043570991 --log`), lines of `fleet_agent::gateway::cache` and `gateway listening`.

## Blocked by

- None (can start immediately)

## Mode

with the human.
[DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)
caps open unattended work at zero. Stop after the reproduction, before the fix, when the cause
differs from the one suspected above.
