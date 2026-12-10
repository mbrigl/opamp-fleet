# CLT-panic-reported-after-restart: The run after a panic reports it to the Server

- **Status:** 🟢 accepted
- **Date:** 2026-12-03
- **Deciders:** Markus Brigl
- **Applies to:** the panic hook in `crates/fleet-agent/src/observability/logging.rs`, the start of a run in `crates/fleet-agent/src/service/runtime.rs`, the health of the Client Agent in `crates/fleet-agent/src/supervisor/agent.rs`, the Client's own measures in `crates/fleet-agent/src/observability/telemetry.rs`, and every document that tells an operator where a Client's panic shows

## Context

A panic in the Client is logged and ends the process with exit code 101
([CLT-panic-ends-the-client](CLT-panic-ends-the-client.md)). The service manager restarts it. On
the host the log says what happened. In the fleet view the Client looks as if it had reconnected.
G-2 asks that the Server knows the fleet's state. A Client that panics every few hours stays
invisible until someone reads its log.

Reporting from the hook would need the network inside a panicking process. The next run has the
network and the time.

The OpAMP health of an Agent carries a free text, `last_error`, which the fleet view shows. The
Client Agent also fills it for a version below its floor. No custom message is needed.

The human chose: the panic shows in `last_error` until the next update, and a counter counts
panics.

## Decision

We will record a panic in the state directory and let the next run report it in the Client Agent's
`last_error` and count it.

1. **The hook records the panic.**
   - Once a run knows its state directory, the panic hook must also write `last-panic.json` there.
   - The file holds the time, the running version, the place, the thread and the message.
   - The hook cuts the message at 256 bytes.
   - A failed write does not keep the hook from ending the process.
2. **The next run counts it once.**
   - A run that finds the file counts one panic in `opamp_fleet.client.panics`, a counter with the
     unit `{panic}`.
   - It then marks the file counted, so a later start does not count it again.
3. **The next runs report it until the version changes.**
   - While the file's version equals the running version, the Client Agent's health carries
     `panicked at <place>, <time>: <message>` in `last_error`.
   - It joins any other text there with `; `.
   - The health itself stays as the run decides it.
4. **A new version ends the report.**
   - A run of another version removes the file.
   - A new panic replaces the file.
5. **An unreadable panic record is removed.**
   - A run removes a `last-panic.json` that does not parse as a record or holds more than 1 MiB.
   - It counts and reports no panic from that file.

**Out of scope:**

- a panic in a Managed Process;
- the Server and the operator tool;
- a report before the process ends;
- keeping more than the last panic.

## Latitude

None.

## Alternatives considered

- **A counter alone.** No text leaves the host, so a message cannot leak. The operator learns that
  a host panics, not where. The human chose the text, cut at 256 bytes.
- **Reporting for a fixed time.** The report vanishes while the version that panicked still runs.
- **Reporting from the hook.** A panicking process cannot be trusted to finish a network exchange.
- **A custom OpAMP message.** The human ruled protocol extensions out. `last_error` is standard.

## Sources / Prior art

- [CLT-panic-ends-the-client](CLT-panic-ends-the-client.md), the hook this record extends.
- OpAMP specification, `ComponentHealth.last_error`: <https://opentelemetry.io/docs/specs/opamp/>.
- systemd-coredump and Windows Error Reporting keep the last crash for the next session to send.

## Consequences

- Positive: a Client that panics shows it in the fleet view with the place, until a fix arrives.
- Negative / trade-offs: the first 256 bytes of a panic message reach the Server. A message that
  formats a secret would carry it. The Client's own code formats none. A panic before the run knows
  its state directory leaves no file.
- Follow-ups: none.

## Enforcement

These tests carry `Verifies: CLT-panic-reported-after-restart`:

- the suite
  [`crates/fleet-agent/tests/panic_hook.rs`](../../crates/fleet-agent/tests/panic_hook.rs):
  - `a_panic_leaves_a_record_in_the_state_directory` (clause 1);
  - `the_client_binary_records_a_panic_of_its_own` (clause 1). It also carries the marker of
    [CLT-panic-ends-the-client](CLT-panic-ends-the-client.md).
-
  [`crates/fleet-agent/src/observability/logging.rs`](../../crates/fleet-agent/src/observability/logging.rs):
  `an_unreadable_record_of_a_panic_is_removed` (clause 5).
- [`crates/fleet-agent/src/service/runtime.rs`](../../crates/fleet-agent/src/service/runtime.rs):
  - `a_recorded_panic_is_counted_once` (clause 2);
  - `a_recorded_panic_shows_in_last_error_until_the_version_changes` (clauses 3 and 4).
