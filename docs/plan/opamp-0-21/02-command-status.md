# Ticket: A restart reports its outcome, and the operator sees it

## What to build

The Server gives each restart a command identifier, a fresh UUID, sends it with the command, and
answers the restart call with it. The Client declares on each Supervisor-backed Agent that it
reports command status, and reports executing when it hands the restart to the process adapter,
completed once the Managed Process runs again, or failed where it does not come up. A restart for
an Agent that declares no restart is answered unsupported, and a repeat of the identifier it
handled last reports that command's status again without restarting twice. The Server keeps each
Agent's last command, with its type, identifier, status, error and times, in both stores, shows it
in the Agent's view of the REST API and the UI, and writes one audit entry when it ends. It never
resends a command whose status did not arrive.

## Acceptance criteria

- [ ] Given an Agent that declares restart and command status, when an operator restarts it, then
      the call answers `202` with the command's identifier, and the Agent's view shows the command
      sent.
- [ ] Given that restart, when the Client hands it to the process adapter, then it reports
      executing with the same identifier, and the Agent's view shows it, on WebSocket and on HTTP.
- [ ] Given that restart, when the Managed Process runs again, then the Client reports completed,
      the Agent's view shows it with the time, and one audit entry records the completed restart.
- [ ] Given a Managed Process that does not come up after the restart, when the Client gives up on
      it, then it reports failed with the reason, and the audit entry records the failure.
- [ ] Given a restart command for the self-Agent, when it arrives, then the Client reports
      unsupported and restarts nothing.
- [ ] Given the same identifier again, when it arrives, then the Client reports the status it has
      for it and restarts nothing.
- [ ] Given an Agent that does not declare command status, when it is restarted, then it is
      restarted as before, and its view shows the command sent, without an outcome.
- [ ] Given a connection lost before the outcome, when the Agent reconnects, then the Server sends
      nothing again, and the view keeps the last status it learned.
- [ ] Given `opamp-go`'s Client and Server, when the interop scenarios run, then a restart with an
      identifier and its status pass in both directions.
- [ ] Given the conformance document, then the command status rows read implemented.

## Read first

- Touches: `crates/fleet-server/src/fleet/rollout.rs`, `crates/fleet-server/src/fleet.rs`,
  `crates/fleet-server/src/fleet/session.rs`, `crates/fleet-server/src/domain/agent_store.rs`,
  `crates/fleet-server/src/stores/fs/agents.rs`,
  `crates/fleet-server-ha/src/stores/postgres/agents.rs`,
  `crates/fleet-server/src/operator_plane/api/agents.rs`, `crates/fleet-server/src/fleet/views.rs`,
  `crates/fleet-server/static/index.html`, `crates/hivevm-opamp/src/client/protocol.rs`,
  `crates/fleet-agent/src/supervisor/agent.rs`, `crates/fleet-agent/src/engine.rs`,
  `crates/fleet-agent/src/supervisor/process.rs`, `crates/fleet-agent/src/supervisor/host.rs`,
  `interop/main.go`, `crates/fleet-agent/tests/interop_opamp_go.rs`, `docs/CONFORMANCE.md`
- The golden path: the restart as it runs today, from the REST route through the pending mark to
  the process adapter; the Client learns the process runs again from its health and the measure
  of a commanded restart.
- The seam: the Server's transport tests of restart, the REST API test of the restart route, the
  audit export test, and the Client's Supervisor process tests.

## Blocked by

- docs/plan/opamp-0-21/01-baseline-0-21.md

## Mode

with the human: it adds a field to the Agent's stored record in two stores and changes what a REST
route answers.
