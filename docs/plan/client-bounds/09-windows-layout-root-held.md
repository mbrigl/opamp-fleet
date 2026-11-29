# Ticket: On Windows the layout root is held from the first write to the last

## What to build

`service install`, `service config`, `service uninstall` and the self-update open the layout root
once, without `FILE_SHARE_DELETE`, and do every step beneath it through that handle.

## Acceptance criteria

- [ ] Given an install in progress on Windows, when another process renames the layout root, then
      the rename fails.
- [ ] Given a self-update, when it stages and moves `current`, then both go through one handle of
      the root.
- [ ] Given a root that cannot be held, when a command starts, then it writes nothing and names the
      root.

## Read first

- Touches: `crates/fleet-agent/src/service/layout.rs`, `crates/fleet-agent/src/service/manager.rs`,
  `crates/fleet-agent/src/service/windows_rights.rs`, `crates/fleet-agent/src/update/installer.rs`,
  `crates/fleet-util/src/nofollow.rs`
- ADRs: CLT-layout-root-held-on-windows,
  [CLT-accounts-service-runs-under §13](../../adr/CLT-accounts-service-runs-under.md).
- Seam: Windows-only unit tests in the layout module, which only the Windows jobs of CI run; say
  so in the hand-off.

## Blocked by

- None (can start immediately)

## Mode

with the human: the tickets of this spec are worked in sequence on the one branch
`feat/client-bounds`, after the human has accepted the commit of ADRs, and land in one pull
request (the human's choice). Stop: two failed attempts at a criterion hand off with the state
written here.
