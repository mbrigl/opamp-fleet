# CLT-uninstall-purges-guarded-roots: `service uninstall --purge` stops the Client first and removes only roots that hold an install

- **Status:** 🟢 accepted
- **Date:** 2026-12-03
- **Deciders:** Markus Brigl
- **Applies to:** `service uninstall` in `crates/fleet-agent/src/cli.rs`, `crates/fleet-agent/src/main.rs` and `crates/fleet-agent/src/service/manager/`, the stop of the services before a purge, the guard of the roots in `plan_purge`, the removal beneath the roots in `crates/fleet-agent/src/service/layout.rs`, and every document that tells an operator how to remove a Client

## Context

`service uninstall` deregisters the service and deletes nothing
([CLT-installed-service-capped-log §17](CLT-installed-service-capped-log.md)). The state directory
survives it, so a log that explains a failed start is still there
([CLT-installed-service-capped-log §19](CLT-installed-service-capped-log.md)). A package removal
takes the layout, and a dpkg purge also the data root
([CLT-accounts-network-and-sysusers §5](CLT-accounts-network-and-sysusers.md)). An install from the
archive, the install script or by hand has no package to purge. Without a purge of its own,
removing it for good means finding and deleting the layout root, the configuration, the state and
the log by hand.

The default stays right: a reinstall picks up the identity and the configuration. The human chose
an opt-in flag without a prompt, so a script can use it.

Two forces shape the purge:

- **A wrong root must not be emptied without a question.** `--root` given alone is the data root
  too. `--root /opt`, `--root /`, `C:\`, `$HOME`, or a root that is a link to one of these would
  empty the whole tree. Clause 5 asks nothing, so a typo would cost the host. The human chose a
  guard before anything is deleted.
- **The roots must not be removed under a live Client.** On Linux the systemd deregistration
  disables the unit and removes its file, and it does not stop the unit. A Client left running
  keeps its identity and writes state into an emptied data root. launchd's removal and the Windows
  path stop the Client on their own. The human decided the stop on every platform.

## Decision

We will let `service uninstall --purge` stop the Client, deregister it, and remove both roots
once a guard has found that they hold this install.

1. **Without `--purge`, nothing changes.** `service uninstall` deregisters only.
2. **`--purge` stops the services, then removes the roots.**
   - The Client must stop the service and the second service before it deregisters them, on every
     platform.
   - Where a stop fails, the Client must deregister nothing and remove nothing. It names the
     service that failed to stop and exits with a failure code.
   - After the service and the second service are deregistered, the Client removes the layout
     root, with every staged version and `current`.
   - It then removes the data root, with the configuration, the identity, the state directory and
     the log in it.
   - It removes the Supervisors' root where it lies beneath one of the roots.
3. **`--purge` removes nothing outside the roots.**
   - A configuration, a state directory or a Supervisors' root outside the roots is left in place.
     The Client names each in its output.
   - The removal never follows a link out of a root
     ([CLT-accounts-network-and-sysusers §11](CLT-accounts-network-and-sysusers.md)).
   - It never removes the account or its group.
4. **A failed removal is named, not hidden.**
   - The Client removes what it can and names each path it failed to remove.
   - It then exits with a failure code.
5. **No prompt.** `--purge` asks nothing, on a terminal or without one.
6. **A guard checks the roots before the purge acts.** The Client must refuse the purge when any
   of these holds:
   - a root is a filesystem root or a drive root, such as `/`, `C:\` or a network share's root;
   - a root is the home directory of the account that runs the command;
   - the layout root holds neither `current` nor `versions/`;
   - the data root holds neither `supervisor.toml` nor `state/`;
   - a registration of the service exists, and its program is not `current/supervisor` beneath the
     layout root.

   The guard judges each root with its links resolved, so a link to `/` counts as `/`. A root
   that does not exist passes the checks of its contents, and the purge has nothing to remove
   there.
7. **A refused purge changes nothing and says why.**
   - The guard runs before the stop of clause 2. A refused purge stops, deregisters and removes
     nothing.
   - The refusal names the root and the reason.
   - The Client then exits with a failure code.
8. **A purge waits for each stopped service, and moves its own program out on Windows.**
   - After each stop, the purge waits up to 60 s for the service to end.
   - Where one still runs, the purge deregisters nothing, removes nothing, and fails naming it.
   - On Windows a purge run from inside the layout root moves its running program out of the root.
   - The program goes into `%TEMP%`, or beside the root where `%TEMP%` lies on another volume.
   - The purge marks the program for deletion at the next restart and removes the root.

**Out of scope:**

- the package removal, which calls `service uninstall` without `--purge`;
- removing the Client's certificate at the Server;
- a stop by `service uninstall` without `--purge`.

## Latitude

None.

## Alternatives considered

- **Taking the roots named with `--root` or `--data-root` as given, and only documenting the
  risk.** It keeps the command simple. The damage of a typo is the whole host, and a guard costs a
  few checks. The human rejected it.
- **Asking on a terminal.** A script would get the old behaviour, a person a question. Two
  behaviours of one command for the same flags. The human chose the flag.
- **Refusing `--purge` while the service runs.** The operator would stop the service by hand first.
  The command can stop it itself, and the Windows and launchd paths already do.
- **Removing everything always.** A reinstall would enrol anew and lose the operator's
  configuration. The default keeps them on purpose.
- **Doing nothing.** Removing an archive install for good stays a hunt for directories.

## Sources / Prior art

- [CLT-installed-service-capped-log §17](CLT-installed-service-capped-log.md),
  [CLT-installed-service-capped-log §19](CLT-installed-service-capped-log.md).
- [CLT-accounts-network-and-sysusers §5](CLT-accounts-network-and-sysusers.md), the package's remove
  and purge.
- Debian Policy, `purge` versus `remove`:
  <https://www.debian.org/doc/debian-policy/ch-maintainerscripts.html>.
- `service-manager` 0.11.0, `src/systemd.rs`: `uninstall` runs `systemctl disable` and removes the
  unit file, and stops nothing.
- GNU coreutils, `rm --preserve-root`, which refuses `/` by default:
  <https://www.gnu.org/software/coreutils/manual/html_node/rm-invocation.html>.

## Consequences

- Positive: one command removes an archive or script install for good.
- Positive: a mistyped root is refused before anything is touched. No Client runs on after its
  roots are gone.
- Negative / trade-offs: `--purge` removes the identity. A later install enrols anew, and the
  Server sees a new Agent. The audit record and the log go with the state directory.
- Negative / trade-offs: a purge that failed half-way can leave a root without its markers. A
  second run then refuses that root, and the operator removes the rest by hand.
- Follow-ups: none.

## Enforcement

These tests carry `Verifies: CLT-uninstall-purges-guarded-roots`:

-
  [`crates/fleet-agent/src/service/manager/mod.rs`](../../crates/fleet-agent/src/service/manager/mod.rs),
  with a fake manager that records its calls where a test stops or deregisters:
  - `an_uninstall_without_purge_deletes_nothing` (clause 1);
  - `a_purge_removes_both_roots_after_deregistering` (clause 2);
  - `a_purge_stops_both_services_before_it_deregisters` (clause 2);
  - `a_purge_whose_stop_fails_deregisters_and_removes_nothing` (clause 2);
  - `a_purge_waits_for_the_stopped_client_and_fails_where_it_still_runs` (clauses 2 and 8);
  - `a_purge_leaves_a_configuration_outside_the_roots_and_names_it` (clause 3);
  - `a_purge_does_not_follow_a_link_out_of_a_root` (clause 3);
  - `a_purge_names_what_a_removed_link_led_to` (clause 3);
  - `a_path_the_purge_cannot_remove_is_named_and_fails_the_command` (clause 4);
  - `a_purge_refuses_a_filesystem_root` (clause 6), with a drive root on Windows;
  - `a_purge_refuses_a_root_that_links_to_a_filesystem_root` (clause 6);
  - `a_purge_refuses_the_home_directory` (clause 6);
  - `a_purge_refuses_a_layout_root_without_current_or_versions` (clause 6);
  - `a_purge_refuses_a_data_root_without_a_configuration_or_state` (clause 6);
  - `a_purge_refuses_a_layout_root_the_registration_does_not_name` (clause 6);
  - `a_refused_purge_stops_nothing_and_names_its_reason` (clause 7).
- [`crates/fleet-agent/src/service/layout.rs`](../../crates/fleet-agent/src/service/layout.rs), on
  Windows: `a_purge_moves_the_running_program_out_of_the_layout_root` (clauses 2, 4 and 8).
