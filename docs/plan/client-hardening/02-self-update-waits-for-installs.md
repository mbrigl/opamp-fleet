# Ticket: A self-update waits while a Supervisor installs

## What to build

A self-update verified while a Supervisor of the same Client installs a package waits for that
install to end, and says so in the Client's own Agent's status. Once a self-update is staged, no
Supervisor receives a package. CLT-self-update-waits-for-installs decides it.

## Acceptance criteria

- [ ] Given a Supervisor with a package installing, when a verified self-update arrives, then the
  Engine does not install it, and the Client's own Agent reports `Installing` with
  `waiting for the install of <Supervisor>`.
- [ ] Given a held self-update and two installing Supervisors, when the first reports its outcome,
  then the self-update still waits; when the second reports, then the Engine installs it.
- [ ] Given a staged self-update, when a Supervisor's package finishes its download, then the
  Engine deletes the artifact, hands nothing to the Supervisor and reports no outcome for it.
- [ ] Given a held self-update, when the run ends, then the staged artifact is deleted and no
  outcome is reported.
- [ ] Given a real Server offering the Client and a Supervisor a package in one round, when the
  Supervisor's install takes longer than the self-update's download, then the self-update installs
  after the Supervisor's outcome, and both end `Installed`.

## Read first

- Touches: `crates/fleet-agent/src/engine.rs`, `crates/fleet-agent/src/update/mod.rs`,
  `crates/fleet-agent/src/supervisor/agent/packages.rs`,
  `crates/fleet-agent/tests/self_update_e2e.rs`, `docs/manual/upgrade.md`
- CLT-self-update-waits-for-installs (whole); CLT-self-update-signed-package clauses 8 to 10;
  CLT-accounts-service-runs-under §17 for the named wait.
- Golden path: `Engine::apply_package` and `apply_self_update`; `AgentState::package_waits`.
- Seam: the Engine's unit tests with `Engine::new` and a fake `SelfUpdater`; the self-update
  end-to-end test for the round with a real Server.

## Blocked by

- None (can start immediately)

## Mode

with the human: the tickets land in one pull request the human reviews as a whole.
