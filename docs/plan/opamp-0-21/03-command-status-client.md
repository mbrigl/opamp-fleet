# Ticket: The Client reports the status of a restart

## What to build

The Client's half of command status. Each Supervisor-backed Agent declares that it reports command
status. It reports `EXECUTING` when it hands the restart to the process adapter, `COMPLETED` once
the Managed Process runs again, and `FAILED` with the reason where the process adapter reports that
the start failed. A repeat of the identifier it handled last reports that command's status again
and restarts nothing. The self-Agent declares neither restart nor command status, and ignores a
restart command, as it does today.

## Acceptance criteria

- [ ] Given a Supervisor-backed Agent, when it reports its capabilities, then it declares that it
      reports command status, and the self-Agent does not.
- [ ] Given a restart with an identifier, when the Client hands it to the process adapter, then it
      reports `EXECUTING` with that identifier and the restart's type.
- [ ] Given that restart, when the process adapter reports the process running again, then the
      Client reports `COMPLETED` once.
- [ ] Given a Managed Process whose start fails after the restart, when the process adapter reports
      the failure, then the Client reports `FAILED` with its reason.
- [ ] Given a restart without an identifier, when it arrives, then it restarts and reports its
      statuses with an empty identifier.
- [ ] Given the identifier it handled last, when it arrives again, then the Client reports the
      status it has for it and restarts nothing.
- [ ] Given a restart command for the self-Agent, when it arrives, then nothing restarts and
      nothing is reported, as before.
- [ ] Given the Client against `opamp-go`'s Server, when the interop scenario sends a restart with
      an identifier, then it receives `EXECUTING` and then `COMPLETED`.
- [ ] Given the conformance document, then the command status rows read implemented.

## Read first

- Touches: `crates/hivevm-opamp/src/client/protocol.rs`,
  `crates/fleet-agent/src/supervisor/agent.rs`,
  `crates/fleet-agent/src/engine.rs`, `crates/fleet-agent/src/supervisor/ports.rs`,
  `crates/fleet-agent/src/supervisor/process.rs`, `crates/fleet-agent/src/supervisor/host.rs`,
  `interop/main.go`, `crates/fleet-agent/tests/interop_opamp_go.rs`, `docs/CONFORMANCE.md`,
  `CHANGELOG.md`
- The golden path: the restart on the Client today, from the pending mark through the process
  adapter; the Client learns the process runs again from its health and the measure of a
  commanded restart.
- The seam: the Client's Supervisor process tests, its Supervisor tests, and the protocol tests of
  the client library.

## Blocked by

- docs/plan/opamp-0-21/01-baseline-0-21.md

## Mode

with the human: it declares a `[Development]` capability on every Supervisor-backed Agent of the
fleet.
