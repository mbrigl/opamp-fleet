# Ticket: On Windows the machine `Path` names the Client through `current`

## What to build

A system-scope `service install` on Windows adds `<layout root>\current` to the machine `Path`
once. `service uninstall` removes exactly that entry. A failed change is a warning.

## Acceptance criteria

- [ ] Given a `Path` without the entry, when the service is installed, then it gains it once, and a
      second install adds nothing.
- [ ] Given the entry and others, when the service is uninstalled, then only the entry is gone.
- [ ] Given a `Path` that cannot be written, when the service is installed, then it is registered
      and a warning names the entry.

## Read first

- Touches: `crates/fleet-agent/src/service/manager.rs`,
  `crates/fleet-agent/src/service/windows_config.rs`, `docs/manual/client.md`
- ADRs: CLT-windows-path-through-current, CLT-accounts-network-and-sysusers.
- Seam: string tests of the `Path` value; the machine environment by Windows CI.

## Blocked by

- docs/plan/client-bounds/20-unit-network-and-sysusers.md

## Mode

with the human: the tickets of this spec are worked in sequence on the one branch
`feat/client-bounds`, after the human has accepted the commit of ADRs, and land in one pull
request (the human's choice). Stop: two failed attempts at a criterion hand off with the state
written here.
