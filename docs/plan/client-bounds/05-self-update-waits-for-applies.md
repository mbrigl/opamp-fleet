# Ticket: A self-update waits while a Supervisor applies a configuration

## What to build

The Engine holds a verified self-update while any Supervisor's remote configuration is applying,
as it holds one for an install, with the same exclusions. The Client's own Agent names the wait.

## Acceptance criteria

- [ ] Given a Supervisor whose remote configuration is applying, when a self-update is verified,
      then it is held, and the Client's own Agent stays `Installing` naming the apply it waits for.
- [ ] Given that held self-update, when the apply reports applied or failed, then the self-update
      installs after the next reply.
- [ ] Given a retired Supervisor, or one whose adapter has ended, when its apply never reports, then
      it holds nothing.

## Read first

- Touches: `crates/fleet-agent/src/engine.rs` (`name_held_wait`, the golden path),
  `crates/fleet-agent/src/supervisor/agent/remote_config.rs`
- ADRs: CLT-self-update-waits-for-applies (proposed with this spec),
  CLT-self-update-waits-for-installs.
- Seam: the Engine's unit tests of the wait for an install.

## Blocked by

- None (can start immediately)

## Mode

with the human: the tickets of this spec are worked in sequence on the one branch
`feat/client-bounds`, after the human has reviewed the commit of ADRs, and land in one pull
request (the human's choice). Stop: two failed attempts at a criterion hand off with the state
written here.
