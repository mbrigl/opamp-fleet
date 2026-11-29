# CLT-self-update-waits-for-applies: A self-update waits while a Supervisor applies a configuration

- **Status:** 🟢 accepted
- **Date:** 2026-11-29
- **Deciders:** Markus Brigl
- **Applies to:** the held self-update in `crates/fleet-agent/src/engine.rs`, the remote configuration status of an Agent in `crates/fleet-agent/src/supervisor/agent/remote_config.rs`, and every document that tells an operator when a Client updates itself

## Context

[CLT-self-update-waits-for-installs](CLT-self-update-waits-for-installs.md) holds a verified
self-update while a Supervisor installs a package. It leaves a self-update that waits for a
configuration apply out of its scope, and names the question as a follow-up.

A rollout may release a Configuration and a Client version in the same round. A Supervisor that
applies a configuration reports `APPLYING` until its Managed Process has survived the apply grace
([CLT-plugins-act-through-the-core](CLT-plugins-act-through-the-core.md)). If the self-update
ends the run meanwhile, the Client stops the Managed Process with it. The next run starts the
process on whatever its files then hold, and the acknowledgement of the apply is lost. The
Server then sees neither `APPLIED` nor `FAILED` for a configuration it released, and G-1 asks
that the loop closes.

The Engine already knows the fact. Each Agent's remote configuration status says whether it is
`APPLYING`. The apply grace bounds the apply, as it bounds an install. So a wait for it ends.

## Decision

We will hold a verified self-update in the Engine while any Supervisor applies a remote
configuration, as CLT-self-update-waits-for-installs holds one for an install.

1. **A Supervisor is applying** while its Agent's remote configuration status is `APPLYING`.
   - A retired Supervisor holds nothing.
   - A Supervisor whose adapter has ended holds nothing.
2. **The held self-update names the wait.**
   - The Client's own Agent stays `Installing`.
   - Its status names the wait: `waiting for the apply of <Supervisor>`, the `[[supervisor]]`
     block's name.
   - When a Supervisor both installs and applies, the status names the install.
3. **The last outcome releases it.**
   - When the last applying Supervisor reports `APPLIED` or `FAILED`, the status stops naming a
     wait.
   - The Engine installs the held self-update after the next reply of the Server, as
     CLT-self-update-waits-for-installs decides for an install (clause 3).
   - A configuration that arrives while a self-update is held is applied as usual. The
     self-update waits for it too.
4. **[CLT-self-update-waits-for-installs §4](CLT-self-update-waits-for-installs.md) and
   [CLT-self-update-waits-for-installs §5](CLT-self-update-waits-for-installs.md) hold for
   applies as written.** A
   staged self-update takes no more packages. A run that ends while a self-update is held
   installs nothing.

**Out of scope:**

- holding a configuration while a self-update is held;
- a bound on the wait beyond the apply grace that bounds each apply;
- the Client's own Agent, whose configuration is its own file.

## Latitude

None.

## Alternatives considered

- **Holding configurations while a self-update is held.** It ends the self-update's wait sooner.
  A configuration then waits for a restart that may fail and roll back. Applies are bounded by
  their grace, and new ones during a wait are rare.
- **Letting the next run re-apply.** The next run starts the Managed Process with its files and
  does not know an apply was cut short. The Server keeps waiting for an acknowledgement.
- **Doing nothing.** A rollout that releases a Configuration and a Client version in one round
  leaves some hosts with an apply that never reports.

## Sources / Prior art

- [CLT-self-update-waits-for-installs](CLT-self-update-waits-for-installs.md), its out of scope
  and its follow-up.
- [CLT-plugins-act-through-the-core](CLT-plugins-act-through-the-core.md), the apply grace.
- OpAMP specification, `RemoteConfigStatus` with `APPLYING`:
  <https://opentelemetry.io/docs/specs/opamp/>.

## Consequences

- Positive: a rollout may release a Configuration and a Client version in one round, and every
  apply reports its outcome.
- Negative / trade-offs: a self-update can wait as long as the slowest Supervisor's apply grace.
- Follow-ups: none.

## Enforcement

These tests will carry `Verifies: CLT-self-update-waits-for-applies`:

- [`crates/fleet-agent/src/engine.rs`](../../crates/fleet-agent/src/engine.rs):
  - `a_self_update_waits_for_an_applying_supervisor_and_names_it` (clauses 1, 2);
  - `a_supervisor_whose_adapter_ended_holds_no_self_update_while_applying` (clause 1);
  - `the_last_apply_outcome_releases_a_held_self_update` (clause 3);
  - `an_install_is_named_before_an_apply` (clause 2).
