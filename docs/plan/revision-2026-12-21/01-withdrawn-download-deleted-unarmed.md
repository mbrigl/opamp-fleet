# Ticket: A download an uninstall withdrew is deleted where no self-update is armed

## What to build

A Supervisor's package that finishes downloading after an uninstall of its type began installs
nothing (PKG-uninstall-on-explicit-removal §12). The Engine discards it through the self-update
port, `SelfUpdate::discard` in `packages::update`, which deletes only through an armed updater. On a
Client whose self-update is not armed, the verified artifact stays in the Supervisor's packages
directory until something else removes it. The port's own comment says that unarmed "neither a held
nor a staged self-update exists", which held before the uninstall used it for a Supervisor's
package.

After this ticket the withdrawn artifact is gone on every Client, armed or not. The Engine still
touches no file itself (`crates/fleet-core/tests/dependency_direction.rs`): the deletion goes
through a port that answers for a Supervisor's package, or through the Supervisor's runner, which
owns that directory.

Evidence: round 2 of the review of ticket 05 of `opamp-0-21` (#350) named it; its hand-off left it
under Doubts.

## Acceptance criteria

- [ ] Given a Client without an armed self-update and a Supervisor downloading a package, when an
      uninstall of its type begins before the download ends, then the downloaded artifact no longer
      exists once the Engine has taken the download, and nothing is installed.
- [ ] Given a Client with an armed self-update, when the same happens, then the artifact is deleted
      as before.
- [ ] Given a held or staged self-update, when the run ends, then its artifact is discarded as today
      (the existing tests of `Drop for Engine` and of a staged self-update stay green).

## Read first

- Touches: `crates/fleet-agent/src/engine.rs`, `crates/fleet-agent/src/packages/update/mod.rs`,
  possibly `crates/fleet-agent/src/supervisor/process.rs` and
  `crates/fleet-agent/src/supervisor/ports.rs`
- PKG-uninstall-on-explicit-removal §8 and §12; CLT-self-update-one-lifecycle §15 and §16.
- The test seam: the `CountingUpdater` double and the unarmed `SelfUpdate` in `engine.rs`'s tests;
  `fleet-core/tests/dependency_direction.rs` for what the Engine may name.

## Blocked by

- None (can start immediately)

## Mode

with the human.
[DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)
caps open unattended work at zero. Stop for the human's choice when the deletion cannot be placed
without the Engine naming `std::fs`, or after two red runs of the gate on the same cause.
