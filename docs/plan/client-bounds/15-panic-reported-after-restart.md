# Ticket: The run after a panic reports it in the fleet view and counts it

## What to build

The panic hook also writes `last-panic.json` into the state directory. The next run counts it once
in `opamp_fleet.client.panics` and shows it in the Client Agent's `last_error` until the version
changes.

## Acceptance criteria

- [ ] Given a run that knows its state directory, when it panics, then `last-panic.json` holds the
      time, version, place, thread and the message cut at 256 bytes.
- [ ] Given that file, when the next run starts, then the counter counts one panic, and a later
      start counts none.
- [ ] Given that file and the same version, when the Client Agent reports its health, then
      `last_error` names the place, the time and the message.
- [ ] Given a run of another version, when it starts, then the file is removed.

## Read first

- Touches: `crates/fleet-agent/src/logging.rs`, `crates/fleet-agent/src/service/runtime.rs`,
  `crates/fleet-agent/src/supervisor/agent.rs`, `crates/fleet-agent/src/telemetry.rs`,
  `docs/manual/client.md`
- ADRs: CLT-panic-reported-after-restart, CLT-panic-ends-the-client,
  CLT-agent-reports-and-measures.
- Seam: the panic-hook suite and the runtime's start under a temporary state directory.

## Blocked by

- docs/plan/client-bounds/06-certificate-expiry-measured.md

## Mode

with the human: the tickets of this spec are worked in sequence on the one branch
`feat/client-bounds`, after the human has accepted the commit of ADRs, and land in one pull
request (the human's choice). Stop: two failed attempts at a criterion hand off with the state
written here.
