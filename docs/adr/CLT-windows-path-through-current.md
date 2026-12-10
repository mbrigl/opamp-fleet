# CLT-windows-path-through-current: On Windows the machine `Path` names the Client through `current`

- **Status:** 🟢 accepted
- **Date:** 2026-11-29
- **Deciders:** Markus Brigl
- **Applies to:** `service install` and `service uninstall` on Windows in `crates/fleet-agent/src/service/manager/` and `crates/fleet-agent/src/service/windows_config.rs`, and every document that tells an operator how to run the Client's command line on Windows

## Context

On Linux the command on `PATH` is a symlink through `current`, so the operator's first diagnostic
command answers for the binary the service runs
([CLT-accounts-network-and-sysusers §5](CLT-accounts-network-and-sysusers.md)). On Windows the MSI
puts `supervisor.exe` into `INSTALLFOLDER`, which the MSI does not add to `Path`. An operator who
types the full path often picks the MSI's copy. After a self-update that copy is the old version,
while the service runs the new one from `current`.

`current` on Windows is a junction to the running version's directory
([CLT-accounts-network-and-sysusers §6](CLT-accounts-network-and-sysusers.md)). A directory entry
in `Path` through the junction follows each switch, as the Linux symlink does.

## Decision

We will let a system-scope `service install` on Windows add `<layout root>\current` to the machine
`Path`, and `service uninstall` remove it.

1. **The install adds the entry once.**
   - A system-scope `service install` appends `<layout root>\current` to the machine `Path`, as an
     absolute path.
   - An entry already present, compared without regard to case, is not added again.
   - The install then tells running programs that the environment changed.
2. **The uninstall removes exactly that entry.**
   - `service uninstall` removes every entry equal to `<layout root>\current`, compared without
     regard to case.
   - It leaves every other entry as it found it.
3. **A failed change of `Path` is a warning.** The service is registered or deregistered all the
   same, and the warning names the entry.

**Out of scope:**

- a user-scope install, which Windows does not have
  ([CLT-installed-service-capped-log §17](CLT-installed-service-capped-log.md));
- two variant builds on one host, where `supervisor` names the one whose entry comes first;
- the MSI's own copy in `INSTALLFOLDER`.

## Latitude

None.

## Alternatives considered

- **`INSTALLFOLDER` in `Path`, from the MSI.** It names the delivered copy, which drifts from the
  running one after the first self-update.
- **A `.cmd` shim named after the product.** It avoids the variant clash. `cmd.exe` re-parses its
  arguments, and quoting through it has had injection flaws. Not taken.
- **Doing nothing.** The operator keeps typing a full path and may diagnose the wrong binary.

## Sources / Prior art

- [CLT-accounts-network-and-sysusers §5](CLT-accounts-network-and-sysusers.md),
  [CLT-accounts-network-and-sysusers §6](CLT-accounts-network-and-sysusers.md).
- Microsoft, `WM_SETTINGCHANGE` with `Environment` after a change of the machine environment:
  <https://learn.microsoft.com/en-us/windows/win32/winmsg/wm-settingchange>.
- Rust security advisory CVE-2024-24576, on argument quoting through `cmd.exe`:
  <https://blog.rust-lang.org/2024/04/09/cve-2024-24576.html>.

## Consequences

- Positive: `supervisor --version` on a Windows host answers for the binary the service runs.
- Negative / trade-offs: a machine `Path` entry that only a new session sees. Two variants on one
  host share the program name, so only the first entry answers to `supervisor`.
- Follow-ups: none.

## Enforcement

These tests carry `Verifies: CLT-windows-path-through-current`:

-
  [`crates/fleet-agent/src/service/manager/scm.rs`](../../crates/fleet-agent/src/service/manager/scm.rs):
  - `the_path_gains_current_once` (clause 1);
  - `the_uninstall_removes_only_its_own_path_entry` (clause 2);
  - `a_failed_path_change_is_a_warning` (clause 3).

  They run on the `Path` value as a string.
- [`crates/fleet-agent/tests/service_smoke.rs`](../../crates/fleet-agent/tests/service_smoke.rs):
  `the_installed_service_starts_comes_back_from_a_crash_and_stays_down_after_a_stop`
  (clauses 1 and 2). The Windows job of the service smoke runs one install and uninstall against
  the machine environment.
