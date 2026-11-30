# CLT-uninstall-purges-guarded-roots: `service uninstall --purge` stops the Client first and removes only roots that hold an install

- **Status:** 🟢 accepted
- **Date:** 2026-11-30
- **Deciders:** Markus Brigl
- **Applies to:** `service uninstall` in `crates/fleet-agent/src/cli.rs`, `crates/fleet-agent/src/main.rs` and `crates/fleet-agent/src/service/manager.rs`, the stop of the services before a purge, the guard of the roots in `plan_purge`, the removal beneath the roots in `crates/fleet-agent/src/service/layout.rs`, and every document that tells an operator how to remove a Client
- **Supersedes:** [CLT-uninstall-purges-on-request](CLT-uninstall-purges-on-request.md)

## Context

This record restates [CLT-uninstall-purges-on-request](CLT-uninstall-purges-on-request.md). It
changes clause 2, drops from the scope the roots taken "as given", and adds clauses 6 and 7.
Every other clause stands as it was, with its number.

Two faults came out of the review of the purge:

- **A wrong root is emptied without a question.** The record takes a root named with `--root` or
  `--data-root` as given, and its Latitude is None. `--root` given alone is the data root too.
  `--root /opt`, `--root /`, `C:\`, `$HOME`, or a root that is a link to one of these empties the
  whole tree. Clause 5 asks nothing, so a typo costs the host.
- **On Linux the roots are removed under a live Client.** Clause 2 says what happens after the
  deregistration. It does not say that the Client is stopped first. The systemd deregistration
  disables the unit and removes its file, and it does not stop the unit. The Client then keeps
  running on its identity and writes state into an emptied data root. launchd's removal and the
  Windows path stop the Client already.

The human chose a guard before anything is deleted, and decided the stop as a bug fix on every
platform. The current wording does not imply the stop, so clause 2 now states it.

The rest of this section is the predecessor's context, unchanged.

`service uninstall` deregisters the service and deletes nothing
([CLT-installed-service-capped-log §17](CLT-installed-service-capped-log.md)). The state directory
survives it, so a log that explains a failed start is still there
([CLT-installed-service-capped-log §19](CLT-installed-service-capped-log.md)). A package removal
takes the layout, and a dpkg purge also the data root
([CLT-accounts-network-and-sysusers §5](CLT-accounts-network-and-sysusers.md)). An install from the
archive, the install script or by hand has no package to purge. Removing it for good means finding
and deleting the layout root, the configuration, the state and the log by hand. The record names
an offer to remove them as a follow-up.

The default stays right: a reinstall picks up the identity and the configuration. The human chose
an opt-in flag without a prompt, so a script can use it.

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

**Out of scope:**

- the package removal, which calls `service uninstall` without `--purge`;
- removing the Client's certificate at the Server;
- a stop by `service uninstall` without `--purge`.

## Latitude

None.

## Alternatives considered

- **Leaving the roots "as given" and only documenting the risk.** It keeps the command simple, and
  the predecessor chose it. The damage of a typo is the whole host, and a guard costs a few
  checks. The human rejected it.
- **Asking on a terminal.** A script would get the old behaviour, a person a question. Two
  behaviours of one command for the same flags. The human chose the flag.
- **Refusing `--purge` while the service runs.** The operator would stop the service by hand first.
  The command can stop it itself, and the Windows and launchd paths already do.
- **Removing everything always.** A reinstall would enrol anew and lose the operator's
  configuration. The default keeps them on purpose.
- **Doing nothing.** Removing an archive install for good stays a hunt for directories.

## Sources / Prior art

- [CLT-installed-service-capped-log §17](CLT-installed-service-capped-log.md),
  [CLT-installed-service-capped-log §19](CLT-installed-service-capped-log.md), its follow-up.
- [CLT-accounts-network-and-sysusers §5](CLT-accounts-network-and-sysusers.md), the package's remove
  and purge.
- Debian Policy, `purge` versus `remove`:
  <https://www.debian.org/doc/debian-policy/ch-maintainerscripts.html>.
- `service-manager` 0.11.0, `src/systemd.rs`, read by the review: `uninstall` runs
  `systemctl disable` and removes the unit file, and stops nothing.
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

These tests will carry `Verifies: CLT-uninstall-purges-guarded-roots`. The tests of
CLT-uninstall-purges-on-request move to this marker:

- [`crates/fleet-agent/src/service/manager.rs`](../../crates/fleet-agent/src/service/manager.rs):
  - `an_uninstall_without_purge_deletes_nothing` (clause 1);
  - `a_purge_removes_both_roots_after_deregistering` (clause 2);
  - `a_purge_leaves_a_configuration_outside_the_roots_and_names_it` (clause 3);
  - `a_purge_does_not_follow_a_link_out_of_a_root` (clause 3);
  - `a_path_the_purge_cannot_remove_is_named_and_fails_the_command` (clause 4).

New tests with the same marker, in the same file, with a fake manager that records its calls:

- `a_purge_stops_both_services_before_it_deregisters` (clause 2);
- `a_purge_whose_stop_fails_deregisters_and_removes_nothing` (clause 2);
- `a_purge_refuses_a_filesystem_root` (clause 6), with a drive root on Windows;
- `a_purge_refuses_a_root_that_links_to_a_filesystem_root` (clause 6);
- `a_purge_refuses_the_home_directory` (clause 6);
- `a_purge_refuses_a_layout_root_without_current_or_versions` (clause 6);
- `a_purge_refuses_a_data_root_without_a_configuration_or_state` (clause 6);
- `a_purge_refuses_a_layout_root_the_registration_does_not_name` (clause 6);
- `a_refused_purge_stops_nothing_and_names_its_reason` (clause 7).
