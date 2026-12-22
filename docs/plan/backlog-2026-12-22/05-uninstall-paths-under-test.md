# Ticket: the uninstall's remaining paths are under test

## What to build

Tests for the paths of an uninstall the hand-off of ticket 05 of `opamp-0-21` named. This lands the
sixth line of `docs/backlog/process-candidates-of-light-revisions.md` and deletes it.

## Acceptance criteria

- [ ] Given an uninstall's tombstone, when the Runner ends it, then it asks the second service to
      purge it, seen through a fake service.
- [ ] Given the Engine's `RemovePackage`, when it runs, then the Runner deletes the program, the
      chain decided end to end.
- [ ] Given a tombstone left at a start, when `build_engine` reaps it, then it maps it to its
      Supervisor's Agent.
- [ ] Given a failed uninstall, when the Agent reports its health, then it reads "uninstall
      failed".

## Read first

- Touches: `crates/fleet-agent/src/supervisor/uninstall.rs`, `crates/fleet-agent/src/engine.rs`,
  `crates/fleet-agent/src/supervisor/mod.rs`, `crates/fleet-agent/tests/supervisor_process.rs`
- [PKG-uninstall-explicit-until-put-back §8](../../adr/PKG-uninstall-explicit-until-put-back.md) to
  [PKG-uninstall-explicit-until-put-back §13](../../adr/PKG-uninstall-explicit-until-put-back.md).

## Blocked by

- None (can start immediately)

## Mode

unattended: each criterion is a test; a test that needs a second account is marked as such and
handed off.
