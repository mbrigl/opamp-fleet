# Ticket: G-2 and G-10 name what the fleet now does with a command and an uninstall

## What to build

A drafted change of `docs/SPECIFICATION.md` for the human, who owns it. The spec `opamp-0-21` named
G-2 and G-10 as served, with readings their text does not carry:

- G-2 reads "its identity, its health, the configuration it holds, and whether it accepted or
  rejected that configuration". The Server now also reports the last command an operator gave each
  Agent and its outcome. The tests that decide it (`crates/fleet-server/tests/command_status.rs`)
  cite SRV-fleet-record-agents-hosts and no criterion.
- G-10 reads "When a rollout releases a Package, ... the Agent shall verify it before applying it,
  report the outcome, and roll back on failure". The fleet now also uninstalls a Package by an
  explicit act (PKG-uninstall-on-explicit-removal), and no criterion names that.

Draft, for the human to take, change, or decline:

- G-2: "... whether it accepted or rejected that configuration, and the last command an operator
  gave it with its outcome."
- G-10: a second sentence, "When an operator uninstalls a Package from a Deployment, each Agent the
  Deployment claims shall delete the program and its data, and report the outcome."

The accepted ADRs the change moves: none of their decisions; the tests of
PKG-uninstall-on-explicit-removal and of the command status would add `G-10` and `G-2` to their
`Verifies:` lines.

## Acceptance criteria

- [ ] Given the draft, when the human decides, then `docs/SPECIFICATION.md` carries the text the
      human chose, or this ticket is deleted with the human's reason.
- [ ] Given a changed criterion, when `scripts/check-traceability.sh` runs, then a test cites it.

## Read first

- Touches: `docs/SPECIFICATION.md`, the `Verifies:` lines of
  `crates/fleet-server/tests/command_status.rs`, `crates/fleet-server/tests/packages.rs`,
  `crates/fleet-server/tests/ui_packages.rs`, `crates/fleet-server-ha/tests/instances.rs` and
  `crates/fleet-agent/tests/supervisor_process.rs`: each test that cites
  PKG-uninstall-on-explicit-removal or the command status (`git grep -l` finds them)
- NUC-documents-are-fixed §2: the specification is the human's.

## Blocked by

- None (can start immediately)

## Mode

with the human: the specification is the human's to change (NUC-documents-are-fixed §2).
