# Ticket: The Server gives a restart an identifier, records its status, and shows it

## What to build

The Server's half of command status. It gives each restart a command identifier, a fresh UUID,
sends it with the command, and answers the restart call with it. It keeps each Agent's last
command, with its type, identifier, status, error and times, in both stores, so that every Server
instance sees it. It takes up a `command_status` an Agent reports, shows the last command in the
Agent's view of the REST API and the UI, and writes one audit entry when the command ends. It never
resends a command whose status did not arrive. The status `sent` is the Server's own: the command
was handed to the Agent's connection, pushed over WebSocket or taken by a poll over HTTP. The
Client's half is ticket 03; here a test Agent, and `opamp-go`'s Client, report the statuses.

## Acceptance criteria

- [ ] Given an Agent that declares restart, when an operator restarts it, then the call answers
      `202` with a fresh identifier, and the Agent's view shows the command `queued`.
- [ ] Given that command, when it is pushed over WebSocket or taken by a poll over HTTP, then the
      view shows it `sent`, with the time, and the message carries the identifier.
- [ ] Given a report of `EXECUTING`, `COMPLETED`, `FAILED` or `UNSUPPORTED` with that identifier,
      when it arrives, then the view shows it with its error message and time.
- [ ] Given a terminal status, when it arrives, then one audit entry names the Agent, the command,
      its identifier and the outcome.
- [ ] Given a report with an identifier that is not the Agent's last command, when it arrives, then
      it changes nothing.
- [ ] Given a connection lost before the outcome, when the Agent reconnects, then the Server sends
      nothing again, and the view keeps the last status it learned.
- [ ] Given two Server instances on PostgreSQL, when the restart is asked on one and the Agent's
      session lives on the other, then the command carries the identifier, and the status the
      Agent reports there shows on both.
- [ ] Given a stored Agent record written before this change, when the Server starts, then it reads
      with no last command, in the file store and in PostgreSQL.
- [ ] Given `opamp-go`'s Client, when the interop scenario restarts it, then its status is shown.

## Read first

- Touches: `crates/fleet-server/src/fleet/rollout.rs`, `crates/fleet-server/src/fleet.rs`,
  `crates/fleet-server/src/fleet/session.rs`, `crates/fleet-server/src/fleet/ownership.rs`,
  `crates/fleet-server/src/fleet/views.rs`, `crates/fleet-server/src/domain/agent_store.rs`,
  `crates/fleet-server/src/domain/changed.rs`, `crates/fleet-server/src/stores/fs/agents.rs`,
  `crates/fleet-server-ha/src/stores/postgres/agents.rs`,
  `crates/fleet-server-ha/src/stores/postgres/schema.rs`, `crates/fleet-server-ha/src/instance.rs`,
  `crates/fleet-server/src/agent_plane/agent_cases.rs`,
  `crates/fleet-server/src/operator_plane/api/agents.rs`, `crates/fleet-server/static/index.html`,
  `interop/main.go`, `crates/fleet-agent/tests/interop_opamp_go.rs`, `docs/manual/server.md`,
  `CHANGELOG.md`
- The golden path: the restart as it runs today, from the REST route through the pending mark to
  both transports, and its put-back when sending fails; the file store's rule for earlier records.
- The seam: the Server's transport tests of restart, the REST API test of the restart route, the
  audit export test, and the tests of two instances.

## Blocked by

- docs/plan/opamp-0-21/01-baseline-0-21.md

## Mode

with the human: it adds a field to the Agent's stored record in two stores and changes what a REST
route answers.
