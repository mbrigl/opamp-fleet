# Ticket: An operator uninstalls a Package from a Deployment, and the Server offers and records it

## What to build

The Server's half of PKG-uninstall-on-explicit-removal. The operator uninstalls a Package from a
Deployment by its agent type, through the REST API and the Deployments tab of the UI; the Server
refuses it for the Client's own type. The act sets a removal mark, and the next press pins the
removal into the assignment of each Agent it moves. The Server then offers such an Agent a package
set without the package, with a hash of its own, and nothing else ever does. Assigning a Package to
the type again clears the mark. An uninstall that completes or fails writes one audit entry. Ticket
05 is the host's half; here a test Agent reports the statuses.

## Acceptance criteria

- [ ] Given a Deployment with a Package for an agent type, when the operator uninstalls it, then
      the Deployment carries the mark, names no Package for the type, and the act is audited.
- [ ] Given the Client's own agent type, when the operator uninstalls it, then the Server refuses
      the act and changes nothing.
- [ ] Given that mark, when the Deployment is pressed, then each Agent it moves pins the removal and
      is offered a set without the package, whose hash differs from that of no offer.
- [ ] Given an Agent the Deployment claims after the press, when it connects, then it is offered no
      removal until the next press.
- [ ] Given a Package removed from a Deployment without the act, and a Deployment that never named
      one, when they are pressed, then no Agent is offered a set without the package.
- [ ] Given a mark, when a Package is assigned to that type again and pressed, then the mark is gone
      and the Agents are offered the Package.
- [ ] Given an Agent that reports `Uninstalling` and then omits the package, when the report
      arrives, then one audit entry records the completed uninstall.
- [ ] Given an Agent that reports `UninstallFailed`, when the report arrives, then one audit entry
      records the failure with its reason.
- [ ] Given a Gateway between the Server and its Clients, when a removal is offered, then it passes
      the set on unchanged.
- [ ] Given a restart of the Server, or a second instance on PostgreSQL, when it reads the
      Deployments and assignments, then the mark and the pinned removal are there.

## Read first

- Touches: `crates/fleet-server/src/domain/deployments.rs`,
  `crates/fleet-server/src/stores/fs/deployments.rs`,
  `crates/fleet-server-ha/src/stores/postgres/deployments.rs`,
  `crates/fleet-server/src/domain/agent_store.rs`, `crates/fleet-server/src/stores/fs/agents.rs`,
  `crates/fleet-server-ha/src/stores/postgres/agents.rs`,
  `crates/fleet-server-ha/src/stores/postgres/schema.rs`, `crates/fleet-server/src/fleet.rs`,
  `crates/fleet-server/src/fleet/rollout.rs`, `crates/fleet-server/src/domain/packages.rs`,
  `crates/fleet-server/src/fleet/delivery.rs`, `crates/fleet-server/src/fleet/session.rs`,
  `crates/fleet-server/src/operator_plane/api/deployments.rs`,
  `crates/fleet-server/static/index.html`, `crates/fleet-agent/src/gateway/cache.rs`,
  `crates/fleet-agent/src/supervisor/agent.rs` and `crates/fleet-core/src/` for the Client's agent
  type, which the Server learns from the crate both share,
  `docs/manual/rollout.md`, `CHANGELOG.md`
- The decision: docs/adr/PKG-uninstall-on-explicit-removal.md, clauses 1 to 7 and 15.
- The golden path: removing a Package from a Deployment, and the press that pins an assignment.
- The seam: the Server's Deployment, rollout and package tests, and the tests of two instances.

## Blocked by

- docs/plan/opamp-0-21/01-baseline-0-21.md

## Mode

with the human, and only once the human has accepted docs/adr/PKG-uninstall-on-explicit-removal.md:
it adds a stored field and a REST act whose slip stops software on many hosts.
