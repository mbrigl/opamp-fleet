# PKG-put-back-ends-pinned-removal: A Package put back into a Deployment ends the removals pinned through it at once

- **Status:** 🟡 proposed
- **Date:** 2026-12-21
- **Deciders:** Markus Brigl
- **Applies to:** `put_deployment_package` and `take_up_ended_removals` in `crates/fleet-server/src/fleet/delivery.rs`, the Package a Deployment takes in `crates/fleet-server-ha/src/stores/postgres/deployments.rs`, the triggers of migration 27 in `crates/fleet-server-ha/src/stores/postgres/schema.rs`, the take-up of a Deployment notice in `crates/fleet-server-ha/src/instance.rs`, and every document that tells an operator what putting a Package back does to an uninstall

## Context

[PKG-uninstall-on-explicit-removal](PKG-uninstall-on-explicit-removal.md)
has the operator uninstall a Package from a Deployment by its agent type:

- the act marks the type
  ([PKG-uninstall-on-explicit-removal §3](PKG-uninstall-on-explicit-removal.md));
- the next press pins the removal into the assignment of each Agent it moves
  ([PKG-uninstall-on-explicit-removal §4](PKG-uninstall-on-explicit-removal.md));
- the Server then offers each such Agent a set without the package
  ([PKG-uninstall-on-explicit-removal §5](PKG-uninstall-on-explicit-removal.md)),
  and the host deletes the program and its data
  ([PKG-uninstall-on-explicit-removal §8](PKG-uninstall-on-explicit-removal.md));
- putting a Package of the type in again ends the mark, and "the next press pins it"
  ([PKG-uninstall-on-explicit-removal §7](PKG-uninstall-on-explicit-removal.md)).

Until that press, each Agent keeps the removal its assignment pins, as
[SRV-deployments-and-pinned-rollouts §1](SRV-deployments-and-pinned-rollouts.md) and
[SRV-deployments-and-pinned-rollouts §6](SRV-deployments-and-pinned-rollouts.md) say of every
edit of a Deployment: it changes what could be rolled out, never what is.

A removal left pinned after its mark ended is a deletion the operator no longer wants. An Agent
that has not yet deleted, a host offline at the press for instance, deletes the program the
operator put back once it connects.

In a rolling upgrade an instance of an earlier release serves beside this one on PostgreSQL
([SRV-peer-is-host-or-certificate §16](SRV-peer-is-host-or-certificate.md)). It names neither the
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

That departs from three accepted clauses for this one case, and from nothing else. This record
narrows them. It does not supersede them:

- [SRV-deployments-and-pinned-rollouts §1](SRV-deployments-and-pinned-rollouts.md): a `PUT` of a
  Package into a Deployment now changes what is, by withdrawing a removal, and wakes the
  WebSocket loops so that an Agent is no longer offered it;
- [SRV-deployments-and-pinned-rollouts §6](SRV-deployments-and-pinned-rollouts.md): that edit
  changes the assignment of the Agents that pin such a removal;
- [PKG-uninstall-on-explicit-removal §7](PKG-uninstall-on-explicit-removal.md): the Package still
  waits for the next press, which pins it; the removal does not wait for it.

## Decision

We will end every removal of an Agent type that an assignment pins through a Deployment, in the
act that puts a Package of that type into it.

1. **What ends.** The removal alone ends. The assignment keeps its Deployment and its
   Configurations, and pins no Package. The next press pins the Package, and the Agents install
   it like any first install (PKG-uninstall-on-explicit-removal §7).
2. **In the act.** A put that is refused ends nothing. On the file stores the removals end before
   the Deployment is written, and only once it takes the change. A put that fails after them
   leaves the mark, and the next press pins it again. It never leaves a removal without its mark.
3. **On a shared store.** The removals end in the transaction that puts the Package in. Through
   this release the act ends them and announces each Agent. Through any release a trigger of the
   database ends them. An instance that holds such an Agent reads it again after its own put-back
   has committed, and after each Deployment notice of another instance.
4. **Nothing else moves.** Whichever release puts the Package in, nothing else an Agent is
   offered changes. No other edit of a Deployment changes what an Agent is offered, and a
   put-back offers no Package before the press
   ([SRV-deployments-and-pinned-rollouts §1](SRV-deployments-and-pinned-rollouts.md),
   [SRV-deployments-and-pinned-rollouts §6](SRV-deployments-and-pinned-rollouts.md)).

**Out of scope:** nothing beyond the sentence above. A host that deleted before the put-back
keeps nothing to restore; the next press installs the Package again.

## Latitude

None.

## Alternatives considered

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
  (PKG-uninstall-on-explicit-removal §4).
- **Superseding SRV-deployments-and-pinned-rollouts and PKG-uninstall-on-explicit-removal.** Both
  stand for every other edit and every other step of the uninstall. One case narrowed is the
  smaller record, and the next normalization folds it into them.

## Sources / Prior art

- [PKG-uninstall-on-explicit-removal](PKG-uninstall-on-explicit-removal.md) and
  [SRV-deployments-and-pinned-rollouts](SRV-deployments-and-pinned-rollouts.md), the clauses this
  record narrows.
- [SRV-peer-is-host-or-certificate §16](SRV-peer-is-host-or-certificate.md), the rolling upgrade
  in which an earlier release writes beside this one.
- The review rounds of the Server's half of the uninstall, which found both orders.
- [PKG-resume-bound-counts-waits](PKG-resume-bound-counts-waits.md), the precedent for narrowing
  a clause of a project ADR without superseding it.

## Consequences

- Positive: no host deletes a Package the operator put back, whichever release presses next. An
  edit withdraws only a deletion, and delivers nothing before a press.
- Negative / trade-offs:
  - A `PUT` into a Deployment changes what an Agent is offered, in this one case. A reader of
    SRV-deployments-and-pinned-rollouts alone does not expect it.
  - On PostgreSQL the put-back writes the rows of the Agents it ends, under the Deployment's lock.
    An earlier release's put-back takes those row locks without the order a presence batch takes
    them, and may deadlock with one; the database aborts one of the two.
  - The file stores write the Agents and the Deployment in two steps, not in one transaction.
- Follow-ups: the next normalization states the case in
  SRV-deployments-and-pinned-rollouts §1 and §6 and in PKG-uninstall-on-explicit-removal §7, and
  this record goes.

## Enforcement

- `an_uninstall_reaches_the_agents_a_press_moves_until_a_package_is_assigned_again` in
  `crates/fleet-server/src/fleet/rollout.rs` decides clauses 1 and 4 on the file stores: after the
  put-back, before a press, the Agent is offered no removal and no Package.
- `a_package_put_back_ends_the_pinned_removal_on_the_instance_that_holds_the_agent` in
  `crates/fleet-server-ha/src/fleet_tests/delivery.rs` decides clause 3: in the store and in what
  the instance holds, after its own put-back and after an earlier release's.
- `an_uninstall_through_one_instance_is_read_by_another` and
  `a_removal_the_release_before_writes_past_ends` in `crates/fleet-server-ha/tests/instances.rs`
  decide clause 3 for each writer in the database.
