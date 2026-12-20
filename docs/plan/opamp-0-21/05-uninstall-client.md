# Ticket: A Client uninstalls a Package it is no longer offered, and reports it

## What to build

The host's half of PKG-uninstall-on-explicit-removal. When a Supervisor-backed Agent is offered a
package set without its package, its Supervisor stops the Managed Process. The core moves the
installed program, its kept previous version and the `data` root into a fresh tombstone beside the
Supervisor's directory, and the second service's purge deletes it unchanged, files of a process
account included. The Plugin receives no
`Uninstall` and keeps running. The Agent reports `Uninstalling` meanwhile, then omits the package
and echoes the offered hash. A deletion that fails reports `UninstallFailed` with the reason until
another uninstall begins or a Package is offered. The Supervisor stays, unhealthy, naming that no
program is installed. A later offer installs the Package like any first install. The self-Agent
ignores a set without its own package and echoes its hash.

## Acceptance criteria

- [ ] Given a Supervisor running an installed Package, when a set without it arrives, then the
      Managed Process stops, and the Agent reports `Uninstalling` with the version and hash it had,
      and no offered version, offered hash or error message.
- [ ] Given that uninstall, when it ends, then the program, the kept previous version and the
      kind's data directories are gone, the package is omitted, and the offered hash is echoed.
- [ ] Given a kind whose process runs under a process account, when it is uninstalled, then the
      files that account wrote are gone too, and the second service's checks are the ones it has.
- [ ] Given a tombstone an uninstall left behind, when the Client starts again, then it is reaped,
      the live Supervisor is untouched, and a reap that deletes it ends `UninstallFailed`.
- [ ] Given an apply of the Supervisor set while an uninstall moves files, when it gathers the
      tombstones, then it finds none still being filled: the uninstall fills it under another name
      and renames it last.
- [ ] Given a `data` root that is a link, when it is uninstalled, then the link goes and what it
      points to stays, as the purge follows no link.
- [ ] Given an uninstalled Supervisor, when its process adapter runs on, then it starts no Managed
      Process until a Package is installed.
- [ ] Given that state, when the Agent reports its health, then it is unhealthy and names that no
      program is installed; its identity, state, Configurations and Plugin are still there.
- [ ] Given a deletion that fails, when the uninstall ends, then the Agent reports
      `UninstallFailed` with the reason, and keeps it across a restart of the Client.
- [ ] Given an uninstalled Supervisor, when the Package is offered again, then it installs and the
      Managed Process runs; a version below the type's high-water mark is refused as before.
- [ ] Given the self-Agent, when a set without its own package arrives, then nothing changes, it
      keeps its version, and it echoes the offered hash.
- [ ] Given the conformance document and the manual, then the rows of package statuses and the
      manual's package section name the uninstall.

## Read first

- Touches: `crates/fleet-agent/src/supervisor/agent/packages.rs`,
  `crates/fleet-agent/src/supervisor/agent.rs`, `crates/fleet-agent/src/engine.rs`,
  `crates/fleet-agent/src/supervisor/ports.rs`, `crates/fleet-agent/src/supervisor/port.rs`,
  `crates/fleet-agent/src/supervisor/process.rs`, `crates/fleet-agent/src/supervisor/host.rs`,
  `crates/fleet-agent/src/supervisor/host/files.rs`, `crates/fleet-agent/src/reconfigure.rs`,
  `crates/fleet-agent/src/supervisor/channel.rs`,
  `crates/fleet-agent/src/supervisor/channel/windows.rs`,
  `crates/fleet-agent/src/platform/storage.rs`, `crates/fleet-agent/src/packages/update/`,
  `docs/CONFORMANCE.md`, `docs/manual/`, `CHANGELOG.md`
- The decision: docs/adr/PKG-uninstall-on-explicit-removal.md, clauses 8 to 14.
- The golden path: the retirement of a Supervisor, its move aside to a tombstone, and the purge
  through the Plugin registry; the install with its swap, and where it keeps the previous version.
- The seam: the Client's Supervisor process tests and its package tests.

## Blocked by

- docs/plan/opamp-0-21/01-baseline-0-21.md
- docs/plan/opamp-0-21/03-command-status-client.md

## Mode

with the human, and only once the human has accepted docs/adr/PKG-uninstall-on-explicit-removal.md:
it deletes files on every host a Deployment claims, and a wrong path is data lost.
