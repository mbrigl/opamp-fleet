# PKG-uninstall-on-explicit-removal: A Package is uninstalled only by an explicit act, and then with its data

- **Status:** 🟢 accepted
- **Date:** 2026-12-20
- **Deciders:** Markus Brigl
- **Applies to:** the uninstall act of `crates/fleet-server/src/operator_plane/api/deployments.rs` and its case in `crates/fleet-server/src/fleet/delivery.rs`, the removal mark of `crates/fleet-server/src/domain/deployments.rs` and its stores, the removal an assignment pins in `crates/fleet-server/src/domain/agent_store.rs`, `crates/fleet-server/src/fleet.rs` and `crates/fleet-server/src/fleet/rollout.rs` and their stores, the package offer and its hash in `crates/fleet-server/src/domain/packages.rs` and `crates/fleet-server/src/fleet/delivery.rs`, the uninstall statuses in `crates/fleet-server/src/fleet/session.rs` and their audit entry, the Deployments tab of `crates/fleet-server/static/index.html`, the Gateway's handling of an offer in `crates/fleet-agent/src/gateway/`, the package handling of `crates/fleet-agent/src/supervisor/agent/packages.rs`, the self-update in `crates/fleet-agent/src/packages/update/`, the uninstall of a Package in `crates/fleet-agent/src/supervisor/process.rs`, `crates/fleet-agent/src/reconfigure.rs`, `crates/fleet-agent/src/supervisor/host.rs` and `crates/fleet-agent/src/supervisor/ports.rs`, and every document that tells an operator how to remove an agent's software

## Context

`opamp-spec` v0.21.0, the next Protocol Baseline
([API-protocol-checked-by-two-oracles](API-protocol-checked-by-two-oracles.md)), adds two package
statuses: `Uninstalling` while an Agent removes a package, and `UninstallFailed` when it could
not. The protocol has no uninstall command. A package is removed when the Server offers a set that
lacks it: "if the Agent has any packages that are not offered by the Server the packages SHOULD be
deleted by the Agent".

In this fleet a Package is the program of a Managed Process
([PKG-signed-packages-and-delivery](PKG-signed-packages-and-delivery.md)). Its Supervisor runs it
from a directory the Client owns. A press of a Deployment pins the Package into each Agent's
assignment, and the offer is built from that assignment
([SRV-deployments-and-pinned-rollouts](SRV-deployments-and-pinned-rollouts.md)). Its clause 12
says that taking content away never uninstalls, and clause 10 that an Agent claimed later waits
for the next press. The Server never sends an empty set today, and the Client answers one by
echoing its hash.

A Supervisor removed from the Supervisor set is stopped, its Plugin receives `Uninstall`, and the
core purges its directory, the files of a process account included
([CLT-plugins-act-through-the-core §9](CLT-plugins-act-through-the-core.md),
[CLT-accounts-network-and-sysusers](CLT-accounts-network-and-sysusers.md)). The second service
deletes only a tombstone, a directory moved aside beside the Supervisor's, and that check is a
security boundary. A Supervisor that is only changed is stopped, never uninstalled.

**G-10** asks the Server to manage an agent's software; today it can install and update it, but
not remove it. An edit of a Deployment is routine, and one that removed software from a whole fleet
by the way would be the costliest slip an operator can make. A kind keeps state in its data
directories, such as an agent's identity towards its own backend. The self-Agent's package is the
Client itself; a Client that deleted itself could not be reached again.

The human chose, on 2026-12-20: removal only by an explicit act, the program and the data
removed, and the Client never uninstalling itself.

## Decision

We will uninstall a Package only by an explicit operator act, and then delete its program and its
kind's data on each host.

1. **An act of its own.** The operator uninstalls a Package from a Deployment by its agent type.
   Removing a Package from a Deployment stays what it is, and never uninstalls.
2. **Not for the Client.** The Server refuses the act for the agent type of the Client itself.
3. **A mark on the Deployment.** The act sets a removal mark for that agent type, and the
   Deployment no longer names a Package for it.
4. **Pinned by the press.** The next press pins the removal into the assignment of each Agent it
   moves. An Agent claimed later waits for a press, as every Agent does.
5. **The offer.** For an Agent whose assignment pins a removal, the Server offers a package set
   without that package. Its hash differs from that of no offer at all.
6. **Nothing else removes.** No other change of a Deployment, and no other assignment, sends a set
   without the package. The hosts keep their program.
7. **The mark ends.** Assigning a Package to that agent type again clears the mark. The next press
   pins it, and the Agents install it like any first install.
8. **What a host deletes.** The Supervisor stops its Managed Process. The core then deletes the
   installed program, its kept previous version, and the `data` root that holds the kind's data.
9. **Through a tombstone.** The core moves these into a fresh tombstone beside the Supervisor's
   directory. The purge of the second service deletes it, unchanged, files of a process account
   included.
   - A tombstone left behind is reaped at the next start, as any other is.
   - The Plugin receives no `Uninstall`.
10. **What a host keeps.** The Supervisor stays in the set, its Plugin running, with its identity,
    state, and Configurations. Its Agent reports unhealthy, naming that no program is installed.
11. **`Uninstalling`.** The Agent reports it while it deletes, with the version and hash it had.
    It sets no offered version, no offered hash, and no error message.
12. **Done.** Once deleted, the Agent omits the package, and echoes the offered hash.
13. **`UninstallFailed`.** Where a deletion fails, the Agent reports it with the reason, and no
    offered version or hash. It repeats it until another uninstall begins or a Package is offered.
14. **The self-Agent ignores it.** A set without its own package changes nothing on the Client.
    It echoes the offered hash, so the Server does not offer again.
15. **The record.** An uninstall that completes or fails writes one audit entry per Agent. The act
    is audited as every operator act is.

**Out of scope:**

- removing a Supervisor from the Supervisor set, which stays as it is;
- uninstalling the Client;
- a command to uninstall on one Agent alone;
- deleting the Configurations a host holds.

## Latitude

None.

## Alternatives considered

- **Any withdrawal uninstalls.** The protocol's own reading: a Package no longer named is
  deleted. Simplest, and one edit of a Deployment would stop a Managed Process fleet-wide. It would
  also overturn SRV-deployments-and-pinned-rollouts §12 for every edit. The human rejected it.
- **A purge of a live Supervisor's directories.** The second service would delete paths that are
  not a tombstone. It widens a security boundary for what a move aside already gives.
- **The program alone, the data kept.** A reinstall would resume, with the agent's old identity
  towards its backend. The human chose a clean removal: an operator who uninstalls means it.
- **The Plugin's `Uninstall`.** It ends the Plugin's adapter, and an `Err` from it never holds up
  the removal (CLT-plugins-act-through-the-core §9). An uninstall that keeps the Supervisor needs
  its adapter alive and a failure it can report, so the core deletes instead.
- **The self-Agent reports `UninstallFailed`.** It would read as a fault on every Client. The
  Server refuses the act for the Client's type instead, and the Client ignores a set as a guard.
- **No uninstall at all.** The Server would only record the two statuses from other agents. G-10
  would stay half met.

## Sources / Prior art

- `opamp-spec` v0.21.0, `specification.md`: *Package Status Reporting* and the step that deletes
  what is not offered; `opamp.proto`: `PackageStatusEnum_Uninstalling` and
  `PackageStatusEnum_UninstallFailed`, both `[Development]`. Pull request
  open-telemetry/opamp-spec#408.
- `opamp-go` v0.26.0, which implements v0.21.0.

## Consequences

- Positive: the Server manages an agent's software from install to removal (G-10). A routine edit
  of a Deployment still removes nothing.
- Negative / trade-offs: one more act, one more mark on a Deployment, and one more thing an
  assignment pins. A reinstall loses the agent's state, and is still held to the type's
  high-water mark and floor
  ([PKG-versions-high-water-mark-floor](PKG-versions-high-water-mark-floor.md)): a version below
  them is refused. The statuses are `[Development]` upstream and may change shape.
- SRV-deployments-and-pinned-rollouts §12 says that nothing recalls what an Agent installed. This
  ADR narrows it for the explicit act; the next normalization moves its text.
- Follow-ups: whether an uninstall on one Agent alone is wanted; whether the Configurations of an
  uninstalled Supervisor are to go too.

## Enforcement

Tests that will carry `Verifies:` for this ADR:

- The Server's Deployment tests: the act sets the mark and is refused for the Client's type
  (clauses 1 to 3).
- The rollout tests: a press pins the removal, and an Agent claimed later is offered it only after
  a press (clause 4).
- The package offer tests: the set without the package has a hash of its own (clause 5).
- The same tests: no other change of a Deployment offers such a set (clause 6).
- The same tests: assigning a Package again clears the mark (clause 7).
- The Client's Supervisor process tests: the process stops, and the program, its previous version
  and the kind's data are gone (clause 8).
- The same tests: they go through a tombstone, which the next start reaps if left (clause 9).
- The same tests: the Supervisor stays, unhealthy, with its Configurations (clause 10).
- The Client's package tests: the fields of `Uninstalling`, then the omitted package (clauses 11,
  12).
- The same tests: a failed deletion reports `UninstallFailed` until a Package is offered
  (clause 13).
- The self-Agent's package tests: a set without its package changes nothing, and its hash is
  echoed (clause 14).
- The audit tests: one entry per completed or failed uninstall (clause 15).
