# CLT-layout-root-held-on-windows: On Windows the layout root is held from the first write to the last, as the data root is

- **Status:** 🟢 accepted
- **Date:** 2026-11-29
- **Deciders:** Markus Brigl
- **Applies to:** every write beneath the layout root on Windows in `crates/fleet-agent/src/service/layout.rs`, `crates/fleet-agent/src/service/manager.rs`, `crates/fleet-agent/src/service/windows_rights.rs` and `crates/fleet-agent/src/packages/update/installer.rs`, and the held directory of `fleet_util::nofollow`

## Context

The layout root holds `versions/` and the `current` junction
([CLT-installed-service-capped-log](CLT-installed-service-capped-log.md)). The service's account
owns it, because the self-update stages versions there
([CLT-accounts-network-and-sysusers](CLT-accounts-network-and-sysusers.md)). On Windows the account
therefore holds delete on the root itself.

[CLT-accounts-network-and-sysusers §13](CLT-accounts-network-and-sysusers.md) refuses a data root
or a layout root that is a reparse point. It holds the data root without `FILE_SHARE_DELETE` from
the first write of `service install` and `service config` to the last. The layout root needs the
same hold. A step that opens the root anew, to stage the program, to move `current`, or for the
hand-over, gives way to a rename. Between two such steps, a process of the account can rename the
root away and put a junction in its place. The next step then checks a different directory from
the one the previous step wrote.

The walks beneath the root need nothing more. Every walk goes one handle at a time and enters no
junction ([CLT-accounts-network-and-sysusers §21](CLT-accounts-network-and-sysusers.md)). No walk
calls `icacls`; only the smoke test does, to read what a walk wrote.

## Decision

We will hold the layout root on Windows without `FILE_SHARE_DELETE` from the first write beneath it
to the last, in every command and in the self-update.

1. **One handle for the whole command.**
   - `service install`, `service config` and `service uninstall` must open the layout root once,
     before their first write beneath it.
   - They must keep that handle open until their last write beneath it.
   - Each step beneath the root must work through that handle, never through the root's path.
2. **The self-update holds it too.**
   - Staging a version and moving `current` must work through one handle of the layout root.
   - The handle stays open from the staging to the move.
3. **A root that cannot be held is refused.**
   - The command or the self-update fails with a message that names the root.
   - It writes nothing beneath the root first.
4. **Linux and macOS are unchanged.** The root's name lies in a directory only root writes there,
   and is followed
   ([CLT-accounts-network-and-sysusers §13](CLT-accounts-network-and-sysusers.md)).

**Out of scope:**

- the data root, which
  [CLT-accounts-network-and-sysusers §13](CLT-accounts-network-and-sysusers.md) holds;
- the walks beneath the root, which already enter no junction;
- what an administrator does to the root between two commands.

## Latitude

None.

## Alternatives considered

- **Checking the root again before each step.** A check and the step after it are two operations.
  A rename between them goes unseen.
- **Taking delete on the root away from the account.** The self-update stages new versions and
  moves `current` as the account. It needs delete on what it replaces beneath the root, and the
  root's own rights carry over to new entries.
- **Doing nothing.** A Managed Process or another program of the account can redirect a step of
  `service install` or of a self-update to a tree it controls.

## Sources / Prior art

- [CLT-accounts-network-and-sysusers §13](CLT-accounts-network-and-sysusers.md),
  [CLT-accounts-network-and-sysusers §21](CLT-accounts-network-and-sysusers.md).
- Microsoft, `CreateFileW` and the sharing mode `FILE_SHARE_DELETE`:
  <https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-createfilew>.
- James Forshaw, Windows symbolic link and junction attacks on privileged file operations,
  Project Zero (2015 to 2019).

## Consequences

- Positive: a step of an install or a self-update writes into the root the previous step checked.
- Negative / trade-offs: while a command holds the root, nobody can rename or delete it. An
  administrator who removes the layout root waits for the command to end.
- Follow-ups: none.

## Enforcement

These tests carry `Verifies: CLT-layout-root-held-on-windows`, on Windows:

- [`crates/fleet-agent/src/service/layout.rs`](../../crates/fleet-agent/src/service/layout.rs):
  - `the_layout_root_cannot_be_renamed_while_an_install_holds_it` (clause 1);
  - `staging_and_the_pointer_move_share_one_handle_of_the_root` (clause 2);
  - `a_layout_root_that_cannot_be_held_writes_nothing` (clause 3).

The Windows jobs of CI run them. A Linux run compiles them out.
