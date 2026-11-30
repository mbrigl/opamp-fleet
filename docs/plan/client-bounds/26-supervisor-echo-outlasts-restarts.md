# Ticket: The echo of a failed Supervisor package outlasts a restart

## What to build

When an offer to a Supervisor Agent ends in `InstallFailed` or a refusal, the Client writes
`package-echo.json` into that Agent's state directory before it reports. The file holds the
offer's aggregate and the reported package status. Every start echoes the aggregate and reports
the failure, until an offer of another aggregate or an installed package removes the file.

## Acceptance criteria

- [ ] Given a failed install or a refused offer to a Supervisor Agent, when the Client reports it,
      then `package-echo.json` names the aggregate and the status, written before the report.
- [ ] Given that file, when the Client restarts, then the Agent's first report echoes the
      aggregate and names the package as `InstallFailed` with the recorded error, and the Server
      does not offer the failed set again.
- [ ] Given an offer of another aggregate or an installed package, when it arrives, then the file
      is gone.
- [ ] Given an unreadable file, when the Client starts, then it logs a warning and starts as if no
      file were there.

## Read first

- Touches: `crates/fleet-agent/src/supervisor/agent.rs`,
  `crates/fleet-agent/src/supervisor/agent/packages.rs`, `crates/fleet-agent/src/storage.rs`,
  `crates/fleet-agent/src/supervisor/ports.rs`, `docs/manual/client.md`
- ADRs: CLT-supervisor-echo-outlasts-restarts,
  [PKG-signed-packages-and-delivery §50](../../adr/PKG-signed-packages-and-delivery.md),
  CLT-self-update-echo-outlasts-restarts.
- Golden path: the installed record `installed-package.json` and its `load_package` and
  `store_package` in the store.
- Seam: the Supervisor Agent's unit tests with the in-memory store.

## Blocked by

- `docs/plan/client-bounds/25-echo-outlasts-restarts.md`

## Mode

with the human: the tickets of this spec are worked in sequence on the one branch
`feat/client-bounds`, after the human has accepted the commit of ADRs, and land in one pull
request (the human's choice). Stop: two failed attempts at a criterion hand off with the state
written here.
