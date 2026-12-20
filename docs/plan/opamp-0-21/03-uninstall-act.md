# Ticket: An operator uninstalls a Package from a Deployment, and the Server offers its removal

## What to build

The act and the offer of PKG-uninstall-on-explicit-removal, on the Server. The operator uninstalls
a Package from a Deployment by its agent type, through the REST API and the Deployments tab of the
UI. The act sets a removal mark that a rollout releases. The Server then offers each Agent the
Deployment claims for that type a package set without the package, and nothing else ever does.
Assigning a Package to the type again clears the mark.

## Acceptance criteria

- [ ] Given a Deployment with a Package for an agent type, when the operator uninstalls it, then
      the Deployment carries the mark, the Package is no longer named, and the act is audited.
- [ ] Given that mark, when the Deployment is rolled out, then each Agent it claims of that type is
      offered a set without the package, with the hash of that set.
- [ ] Given a Package removed from a Deployment without the act, when it is rolled out, then no
      Agent is offered a set without it.
- [ ] Given a Deployment that never named a Package, and an Agent claimed by another Deployment,
      when they are rolled out, then no set without the package is offered.
- [ ] Given a mark, when a Package is assigned to that type again and rolled out, then the mark is
      gone and the Agents are offered the Package.
- [ ] Given a mark for the Client's own agent type, when it is rolled out, then it is offered like
      any other; the Client's refusal is ticket 04's.
- [ ] Given a restart of the Server, when it reads its Deployments, then the mark is still there,
      in the file store and in PostgreSQL.

## Read first

- Touches: `crates/fleet-server/src/domain/deployments.rs`,
  `crates/fleet-server/src/stores/fs/deployments.rs`,
  `crates/fleet-server-ha/src/stores/postgres/deployments.rs`,
  `crates/fleet-server/src/domain/packages.rs`, `crates/fleet-server/src/fleet/delivery.rs`,
  `crates/fleet-server/src/fleet/session.rs`,
  `crates/fleet-server/src/operator_plane/api/deployments.rs`,
  `crates/fleet-server/static/index.html`
- The decision: docs/adr/PKG-uninstall-on-explicit-removal.md, clauses 1 to 5 and 11.
- The golden path: removing a Package from a Deployment and its rollout, as they run today.
- The seam: the Server's Deployment and package tests.

## Blocked by

- docs/plan/opamp-0-21/01-baseline-0-21.md

## Mode

with the human, and only once the human has accepted docs/adr/PKG-uninstall-on-explicit-removal.md:
it adds a stored field and a REST act whose slip stops software on many hosts.
