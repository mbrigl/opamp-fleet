# PKG-uninstall-on-explicit-removal: A Package is uninstalled only by an explicit act, and then with its data

- **Status:** 🟡 proposed
- **Date:** 2026-12-20
- **Deciders:** Markus Brigl
- **Applies to:** the uninstall act of `crates/fleet-server/src/operator_plane/api/deployments.rs` and its case in `crates/fleet-server/src/fleet/delivery.rs`, the removal mark of `crates/fleet-server/src/domain/deployments.rs` and its stores, the package offer of `crates/fleet-server/src/domain/packages.rs` and `crates/fleet-server/src/fleet/delivery.rs`, the uninstall statuses in `crates/fleet-server/src/fleet/session.rs` and their audit entry, the Deployments tab of `crates/fleet-server/static/index.html`, the package handling of `crates/fleet-agent/src/supervisor/agent/packages.rs`, the uninstall of `crates/fleet-agent/src/supervisor/process.rs` and `crates/fleet-agent/src/supervisor/host.rs`, and every document that tells an operator how to remove an agent's software

## Context

`opamp-spec` v0.21.0, the next Protocol Baseline
([API-protocol-checked-by-two-oracles](API-protocol-checked-by-two-oracles.md)), adds two package
statuses: `Uninstalling` while an Agent removes a package, and `UninstallFailed` when it could
not. The protocol has no uninstall command. A package is removed when the Server offers a set that
lacks it: "if the Agent has any packages that are not offered by the Server the packages SHOULD be
deleted by the Agent".

In this fleet a Package is the program of a Managed Process
([PKG-signed-packages-and-delivery](PKG-signed-packages-and-delivery.md)). Its Supervisor runs it
from a directory the Client owns, and the Deployment that claims the Agent names it
([SRV-deployments-and-pinned-rollouts](SRV-deployments-and-pinned-rollouts.md)). Removing it stops
that process on every host the Deployment claims. **G-10** asks the Server to manage an agent's
software; today it can install and update it, but not remove it. Taking a Package out of a
Deployment stops new offers, and the hosts keep what they have. The Server never sends an empty
set, and the Client answers an empty set by echoing its hash.

The forces: an edit of a Deployment is routine, and one that removed software from a whole fleet
by the way would be the costliest slip an operator can make. A kind keeps state in its data
directories, such as an agent's identity towards its own backend; a reinstall that found the old
state could resume, and one that did not starts clean. The self-Agent's package is the Client
itself; a Client that deleted itself could not be reached again.

The human chose, on 2026-12-20: removal only by an explicit act, the program and the data
removed, and the Client never uninstalling itself.

## Decision

We will uninstall a Package only by an explicit operator act, and then delete its program and its
kind's data on each host.

1. **An act of its own.** The operator uninstalls a Package from a Deployment by its agent type.
   The act is distinct from removing the Package from the Deployment, which keeps it on the hosts.
2. **A mark on the Deployment.** The act sets a removal mark for that agent type. A rollout
   releases the mark like any other change of the Deployment.
3. **The offer.** For an Agent whose Deployment carries a mark for its type, the Server offers a
   package set without that package. Its hash is the hash of that set.
4. **Nothing else removes.** A Deployment without a Package, a Package removed without the act,
   and an Agent claimed by another Deployment send no such set. The hosts keep their program.
5. **The mark ends.** Assigning a Package to that agent type again clears the mark. The next
   rollout offers it, and the Agents install it from scratch.
6. **What a host deletes.** The Supervisor stops its Managed Process and deletes its installed
   program, the kept previous version included. It then deletes the data directories its kind
   declares.
7. **What a host keeps.** The Supervisor stays in the Supervisor set, with its identity, its
   state, and its Configurations. It reports its Agent unhealthy, naming that no program is
   installed.
8. **What it reports.** The Agent reports `Uninstalling` while it deletes, keeping the version
   and hash it had. Once done, it omits the package and echoes the offered hash.
9. **A failure.** Where a deletion fails, the Agent reports `UninstallFailed` with the reason.
   It keeps reporting it until another uninstall begins or the Package is offered again.
10. **The Client never uninstalls itself.** The self-Agent ignores a set without its own package
    and keeps its version. The Client is removed by `service uninstall` on its host alone.
11. **The record.** An uninstall's outcome, completed or failed, writes one audit entry per Agent.
    The act itself is audited as every operator act is.

**Out of scope:**

- removing a Supervisor from the Supervisor set, which stays as it is;
- uninstalling the Client;
- a command to uninstall on one Agent alone;
- deleting the Configurations a host holds.

## Latitude

None.

## Alternatives considered

- **Any withdrawal uninstalls.** The protocol's own reading: a Package no longer named is
  deleted. Simplest, and one edit of a Deployment would stop a Managed Process fleet-wide. The
  human rejected it.
- **The program alone, the data kept.** A reinstall would resume, with the agent's old identity
  towards its backend. The human chose a clean removal: an operator who uninstalls means it.
- **The self-Agent reports `UninstallFailed`.** The operator would see the refusal. It would read
  as a fault on every host of a mark that names the Client's type, which is no fault. The human
  chose to ignore it.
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
- Negative / trade-offs: one more act and one more mark on a Deployment. A reinstall loses the
  agent's state. The statuses are `[Development]` upstream and may change shape.
- Follow-ups: whether an uninstall on one Agent alone is wanted; whether the Configurations of an
  uninstalled Supervisor are to go too.

## Enforcement

Tests that will carry `Verifies:` for this ADR:

- The Server's Deployment tests: the act sets the mark, and a rollout offers the set without the
  package (clauses 1 to 3).
- The same tests: assigning the Package again clears the mark (clause 5).
- The same tests: removing a Package without the act, and a Deployment without one, offer no set
  (clause 4).
- The Client's Supervisor process tests: the process stops, and the program and the kind's data
  directories are gone (clauses 6, 7).
- The same tests: `Uninstalling` precedes the omitted package (clause 8).
- The same tests: a deletion that fails reports `UninstallFailed` until the Package is offered
  again (clause 9).
- The self-Agent's package tests: a set without its package changes nothing (clause 10).
- The audit tests: one entry per completed or failed uninstall (clause 11).
