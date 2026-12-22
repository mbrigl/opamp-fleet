# PKG-uninstall-explicit-until-put-back: A Package is uninstalled only by an explicit act, with its data, and putting it back ends the removal

- **Status:** 🟢 accepted
- **Date:** 2026-12-21
- **Deciders:** Markus Brigl
- **Applies to:** the uninstall act of `crates/fleet-server/src/operator_plane/api/deployments.rs` and its case in `crates/fleet-server/src/fleet/delivery.rs`, the removal mark of `crates/fleet-server/src/domain/deployments.rs` and its stores, the removal an assignment pins in `crates/fleet-server/src/domain/agent_store.rs`, `crates/fleet-server/src/fleet.rs` and `crates/fleet-server/src/fleet/rollout.rs` and their stores, the package offer and its hash in `crates/fleet-server/src/domain/packages.rs` and `crates/fleet-server/src/fleet/delivery.rs`, the uninstall statuses in `crates/fleet-server/src/fleet/session.rs` and their audit entry, the Deployments tab of `crates/fleet-server/static/index.html`, the Gateway's handling of an offer in `crates/fleet-agent/src/gateway/`, the package handling of `crates/fleet-agent/src/supervisor/agent/packages.rs`, the self-update in `crates/fleet-agent/src/packages/update/`, the uninstall of a Package in `crates/fleet-agent/src/supervisor/process.rs`, `crates/fleet-agent/src/reconfigure.rs`, `crates/fleet-agent/src/supervisor/host.rs` and `crates/fleet-agent/src/supervisor/ports.rs`, the fill of an uninstall and the reap at a start in `crates/fleet-agent/src/supervisor/uninstall.rs`, `crates/fleet-agent/src/engine.rs` and `crates/fleet-agent/src/supervisor/mod.rs`, `put_deployment_package` and `take_up_ended_removals` in `crates/fleet-server/src/fleet/delivery.rs`, the Package a Deployment takes in `crates/fleet-server-ha/src/stores/postgres/deployments.rs`, the triggers of migration 27 in `crates/fleet-server-ha/src/stores/postgres/schema.rs`, the take-up of a Deployment notice in `crates/fleet-server-ha/src/instance.rs`, and every document that tells an operator how to remove an agent's software or what putting a Package back does to an uninstall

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

**Putting a Package back.** The mark ends when a Package of the type is put in again (clause 7).
Until the next press, each Agent would keep the removal its assignment pins, as
[SRV-deployments-and-pinned-rollouts §1](SRV-deployments-and-pinned-rollouts.md) and
[SRV-deployments-and-pinned-rollouts §6](SRV-deployments-and-pinned-rollouts.md) say of every
edit of a Deployment: it changes what could be rolled out, never what is.

A removal left pinned after its mark ended is a deletion the operator no longer wants. An Agent
that has not yet deleted, a host offline at the press for instance, deletes the program the
operator put back once it connects.

In a rolling upgrade an instance of an earlier release serves beside this one on PostgreSQL
([SRV-instances-share-one-database §16](SRV-instances-share-one-database.md)). It names neither the
marks nor the pinned removals. Its press compares the assignment it computes with the one it
reads, and writes no column where they agree, as `rollout_deployment` at the tag
`version/0.8.15` shows. An Agent whose removal ended with its mark and that pins no Package looks
unchanged to it. So that press leaves the removal standing, and only a press
of this release would end it. Which instance presses next is not the operator's to choose.

The review of the Server's half of the uninstall found this in two orders:

- an earlier release puts the Package back, and its trigger ended only the mark;
- this release puts it back and leaves the removals to the next press, and an earlier release
  presses.

The human first chose to end the removals only where an earlier release puts the Package back.
After the second order was found, the human chose on 2026-12-21 that every put-back ends them at
once.

That is the one case in which an edit of a Deployment changes what an Agent is offered:

- [SRV-deployments-and-pinned-rollouts §1](SRV-deployments-and-pinned-rollouts.md): a `PUT` of a
  Package into a Deployment now changes what is, by withdrawing a removal, and wakes the
  WebSocket loops so that an Agent is no longer offered it;
- [SRV-deployments-and-pinned-rollouts §6](SRV-deployments-and-pinned-rollouts.md): that edit
  changes the assignment of the Agents that pin such a removal;
- clause 7 below: the Package still waits for the next press, which pins it; the removal does not
  wait for it.

## Decision

We will uninstall a Package only by an explicit operator act, then delete its program and its
kind's data on each host, and end the removal at once where the Package is put back.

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
7. **The mark ends, and a put-back ends the removals pinned through it.** Assigning a Package to
   that agent type again clears the mark. The act that puts it in also ends each removal an
   assignment pins through that Deployment.
   - **What ends.** The removal alone ends. The assignment keeps its Deployment and its
     Configurations, and pins no Package. The next press pins the Package, and the Agents install
     it like any first install.
   - **In the act.** A put that is refused ends nothing. On the file stores the removals end
     before the Deployment is written, and only once it takes the change. A put that fails after
     them leaves the mark, and the next press pins it again. It never leaves a removal without its
     mark.
   - **On a shared store.** The removals end in the transaction that puts the Package in. Through
     this release the act ends them and announces each Agent. Through any release a trigger of the
     database ends them. An instance that holds such an Agent reads it again after its own
     put-back has committed, and after each Deployment notice of another instance.
   - **Nothing else moves.** Whichever release puts the Package in, nothing else an Agent is
     offered changes. No other edit of a Deployment changes what an Agent is offered, and a
     put-back offers no Package before the press
     ([SRV-deployments-and-pinned-rollouts §1](SRV-deployments-and-pinned-rollouts.md),
     [SRV-deployments-and-pinned-rollouts §6](SRV-deployments-and-pinned-rollouts.md)).
   - A host that deleted before the put-back keeps nothing to restore; the next press installs the
     Package again.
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
- **Leaving the removals to the next press, as SRV-deployments-and-pinned-rollouts §6 says of
  every edit.** It holds only where the next press is this release's. In a rolling upgrade an
  earlier release's press moves no column of such an Agent, and the host deletes what was put
  back.
- **Ending them only where an earlier release puts the Package back.** The human's first choice.
  It closes one order and leaves the other: this release puts back, an earlier release presses.
- **Documenting the window**: tell an operator to press through this release after a put-back
  during a rolling upgrade. The operator cannot choose the instance a request reaches behind a
  load balancer, and a missed step deletes data.
- **Hiding a removal whose mark ended when the offer is read.** A later uninstall of the type sets
  the mark again, and the hidden removal comes back without a press
  (clause 4).
- **A record of its own that narrows SRV-deployments-and-pinned-rollouts §1 and §6 and clause 7.**
  The put-back was first decided so, in an ADR of its own on 2026-12-21, and the
  normalization of 2026-12-22 folded it into clause 7.

## Sources / Prior art

- `opamp-spec` v0.21.0, `specification.md`: *Package Status Reporting* and the step that deletes
  what is not offered; `opamp.proto`: `PackageStatusEnum_Uninstalling` and
  `PackageStatusEnum_UninstallFailed`, both `[Development]`. Pull request
  open-telemetry/opamp-spec#408.
- `opamp-go` v0.26.0, which implements v0.21.0.
- [SRV-deployments-and-pinned-rollouts](SRV-deployments-and-pinned-rollouts.md), whose clauses 1
  and 6 the put-back of clause 7 departs from in its one case.
- [SRV-instances-share-one-database §16](SRV-instances-share-one-database.md), the rolling upgrade
  in which an earlier release writes beside this one.
- The review rounds of the Server's half of the uninstall, which found both orders.

## Consequences

- Positive: the Server manages an agent's software from install to removal (G-10). A routine edit
  of a Deployment still removes nothing.
- Positive: no host deletes a Package the operator put back, whichever release presses next. An
  edit withdraws only a deletion, and delivers nothing before a press.
- Negative / trade-offs:
  - One more act, one more mark on a Deployment, and one more thing an assignment pins.
  - A reinstall loses the agent's state, and is still held to the type's high-water mark and
    floor ([PKG-versions-high-water-mark-floor](PKG-versions-high-water-mark-floor.md)): a version
    below them is refused.
  - The statuses are `[Development]` upstream and may change shape.
  - A `PUT` into a Deployment changes what an Agent is offered, in the one case of clause 7.
  - On PostgreSQL the put-back writes the rows of the Agents it ends, under the Deployment's lock.
    An earlier release's put-back takes those row locks without the order a presence batch takes
    them, and may deadlock with one; the database aborts one of the two.
  - The file stores write the Agents and the Deployment of a put-back in two steps, not in one
    transaction.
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
- `an_uninstall_reaches_the_agents_a_press_moves_until_a_package_is_assigned_again` in
  `crates/fleet-server/src/fleet/rollout.rs` decides the put-back of clause 7 on the file stores:
  after the put-back, before a press, the Agent is offered no removal and no Package.
- `a_package_put_back_ends_the_pinned_removal_on_the_instance_that_holds_the_agent` in
  `crates/fleet-server-ha/src/fleet_tests/delivery.rs` decides the shared store of clause 7: in the
  store and in what the instance holds, after its own put-back and after an earlier release's.
- `an_uninstall_through_one_instance_is_read_by_another` and
  `a_removal_the_release_before_writes_past_ends` in `crates/fleet-server-ha/tests/instances.rs`
  decide it for each writer in the database.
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
