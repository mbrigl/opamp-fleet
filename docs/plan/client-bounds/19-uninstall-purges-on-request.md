# Ticket: `service uninstall --purge` removes an install for good

## What to build

`service uninstall --purge` deregisters, then removes the layout root and the data root, and the
Supervisors' root beneath them. It leaves and names whatever lies outside the roots, follows no
link, and names each path it failed to remove.

## Acceptance criteria

- [ ] Given no `--purge`, when the service is uninstalled, then nothing is deleted.
- [ ] Given `--purge`, when the service is uninstalled, then both roots are gone after the
      deregistration.
- [ ] Given a configuration outside the roots, when purged, then it stays and the output names it.
- [ ] Given a link inside a root that points out of it, when purged, then its target stays.
- [ ] Given a path that cannot be removed, when purged, then it is named and the command fails.

## Read first

- Touches: `crates/fleet-agent/src/cli.rs`, `crates/fleet-agent/src/main.rs`,
  `crates/fleet-agent/src/service/manager.rs`, `crates/fleet-agent/src/service/layout.rs`,
  `docs/manual/client.md`
- ADRs: CLT-uninstall-purges-on-request,
  [CLT-installed-service-capped-log §17](../../adr/CLT-installed-service-capped-log.md),
  CLT-layout-root-held-on-windows.
- Seam: the manager's tests with a fake service manager on temporary roots.

## Blocked by

- docs/plan/client-bounds/08-log-capped-by-size.md
- docs/plan/client-bounds/09-windows-layout-root-held.md

## Mode

with the human: the tickets of this spec are worked in sequence on the one branch
`feat/client-bounds`, after the human has accepted the commit of ADRs, and land in one pull
request (the human's choice). Stop: two failed attempts at a criterion hand off with the state
written here.
