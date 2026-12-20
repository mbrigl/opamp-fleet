# Ticket: A Client uninstalls a Package it is no longer offered, and reports it

## What to build

The host's side of PKG-uninstall-on-explicit-removal. When a Supervisor-backed Agent is offered a
package set without its package, its Supervisor stops the Managed Process and deletes the installed
program, the kept previous version included, and the data directories its kind declares. It
reports `Uninstalling` meanwhile, then omits the package and echoes the offered hash. A deletion
that fails reports `UninstallFailed` with the reason until another uninstall begins or the Package
is offered again. The Supervisor stays, unhealthy, naming that no program is installed. A later
offer installs the Package from scratch. The self-Agent ignores a set without its own package.

## Acceptance criteria

- [ ] Given a Supervisor running an installed Package, when a set without it arrives, then the
      Managed Process stops, and the Agent reports `Uninstalling` with the version and hash it had.
- [ ] Given that uninstall, when it ends, then the program, the kept previous version and the
      kind's data directories are gone, the package is omitted, and the offered hash is echoed.
- [ ] Given that state, when the Agent reports its health, then it is unhealthy and names that no
      program is installed; its identity, state and Configurations are still there.
- [ ] Given a deletion that fails, when the uninstall ends, then the Agent reports
      `UninstallFailed` with the reason, and keeps it across a restart of the Client.
- [ ] Given an uninstalled Supervisor, when the Package is offered again, then it installs from
      scratch and the Managed Process runs.
- [ ] Given the self-Agent, when a set without its own package arrives, then nothing changes and
      it keeps its version.
- [ ] Given an uninstall on a Plugin kind, when it runs, then the kind's own uninstall step runs
      after the stop, as it does when a Supervisor is retired.
- [ ] Given the conformance document, then the rows of package statuses name the uninstall.

## Read first

- Touches: `crates/fleet-agent/src/supervisor/agent/packages.rs`,
  `crates/fleet-agent/src/supervisor/agent.rs`, `crates/fleet-agent/src/engine.rs`,
  `crates/fleet-agent/src/supervisor/ports.rs`, `crates/fleet-agent/src/supervisor/process.rs`,
  `crates/fleet-agent/src/supervisor/host.rs`, `crates/fleet-agent/src/supervisor/host/files.rs`,
  `crates/fleet-agent/src/platform/storage.rs`, `docs/CONFORMANCE.md`, `docs/manual/`
- The decision: docs/adr/PKG-uninstall-on-explicit-removal.md, clauses 6 to 10.
- The golden path: the retirement of a Supervisor, which stops it and purges its directory; the
  install with its swap and kept previous version.
- The seam: the Client's Supervisor process tests and its package tests.

## Blocked by

- docs/plan/opamp-0-21/01-baseline-0-21.md

## Mode

with the human, and only once the human has accepted docs/adr/PKG-uninstall-on-explicit-removal.md:
it deletes files on every host a Deployment claims, and a wrong path is data lost.
