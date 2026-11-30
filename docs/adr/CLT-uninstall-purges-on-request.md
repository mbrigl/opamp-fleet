# CLT-uninstall-purges-on-request: `service uninstall --purge` also removes what the install created

- **Status:** ⚪ superseded by CLT-uninstall-purges-guarded-roots
- **Date:** 2026-11-29
- **Deciders:** Markus Brigl
- **Applies to:** `service uninstall` in `crates/fleet-agent/src/cli.rs`, `crates/fleet-agent/src/main.rs` and `crates/fleet-agent/src/service/manager.rs`, the removal beneath the roots in `crates/fleet-agent/src/service/layout.rs`, and every document that tells an operator how to remove a Client

## Context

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

We will let `service uninstall --purge` remove the layout root and the data root after it
deregisters the service.

1. **Without `--purge`, nothing changes.** `service uninstall` deregisters only.
2. **`--purge` removes the roots.**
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

**Out of scope:**

- the package removal, which calls `service uninstall` without `--purge`;
- an install rooted with `--root` beside the default roots, whose roots `--purge` takes as given;
- removing the Client's certificate at the Server.

## Latitude

None.

## Alternatives considered

- **Asking on a terminal.** A script would get the old behaviour, a person a question. Two
  behaviours of one command for the same flags. The human chose the flag.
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

## Consequences

- Positive: one command removes an archive or script install for good.
- Negative / trade-offs: `--purge` removes the identity. A later install enrols anew, and the
  Server sees a new Agent. The audit record and the log go with the state directory.
- Follow-ups: none.

## Enforcement

These tests will carry `Verifies: CLT-uninstall-purges-on-request`:

- [`crates/fleet-agent/src/service/manager.rs`](../../crates/fleet-agent/src/service/manager.rs):
  - `an_uninstall_without_purge_deletes_nothing` (clause 1);
  - `a_purge_removes_both_roots_after_deregistering` (clause 2);
  - `a_purge_leaves_a_configuration_outside_the_roots_and_names_it` (clause 3);
  - `a_purge_does_not_follow_a_link_out_of_a_root` (clause 3);
  - `a_path_the_purge_cannot_remove_is_named_and_fails_the_command` (clause 4).
