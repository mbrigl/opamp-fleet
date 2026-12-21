# Ticket: A start's reap ends a failed uninstall that left only a staged file in program/

## What to build

A start reaps the tombstones an uninstall left, and ends a recorded `UninstallFailed` only where the
Supervisor holds no program and no `data` root (`supervisor::uninstall::uninstalled`). That function
counts any entry in `program/` as an installed program. The uninstall moves the live program, the
kept previous version and its marker, but not a file a staging left there when the Client stopped
mid-install. So such a leftover keeps a recorded failure standing after a reap that deleted
everything the package installed, until the next offer. The function also names the directory by the
literal `"program"`, where `config::PROGRAM_DIR` exists, and reads the disk from the reap's
asynchronous task.

After this ticket the reap decides "uninstalled" by what an installed package consists of, the
leftovers of a staging do not hold a failure, and the read runs off the asynchronous threads.

Evidence: round 2 of the review of ticket 05 of `opamp-0-21` (#350); its hand-off left it under
Doubts. Its other doubt, whether a host-Plugin kind writes into `data/` on a configuration apply and
so re-creates it, was not confirmed; the session checks the two Plugins of the tree and says in its
hand-off what it found.

## Acceptance criteria

- [ ] Given a Supervisor whose recorded uninstall failed and whose `program/` holds only a file a
      staging left, when the Client starts and the reap deletes the tombstone, then the Agent
      reports the package gone, not `UninstallFailed`.
- [ ] Given a Supervisor whose live program is still in place after a failed move, when the Client
      starts, then the failure stays recorded (the existing test
      `a_failed_move_names_the_tombstone_and_leaves_the_supervisor_installed` stays green).
- [ ] Given the source of `supervisor::uninstall`, when it names the program directory, then it uses
      the constant `config::PROGRAM_DIR`.

## Read first

- Touches: `crates/fleet-agent/src/supervisor/uninstall.rs`,
  `crates/fleet-agent/src/supervisor/mod.rs` (`build_engine`'s reap callback),
  `crates/fleet-agent/src/supervisor/process.rs` (`stage`, `remove_package`),
  `crates/fleet-agent/src/reconfigure.rs` (`reap_tombstones`)
- PKG-uninstall-on-explicit-removal §9 and §13.
- The test seam: the unit tests of `supervisor/uninstall.rs` and of `reconfigure.rs`'s reap.

## Blocked by

- None (can start immediately)

## Mode

with the human.
[DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)
caps open unattended work at zero. Stop for the human's choice when a staged file cannot be told
from an installed program by its name or place, or after two red runs of the gate on the same cause.
