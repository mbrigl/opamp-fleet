# CLT-panic-logged-ended-reported: A panic is logged, ends the Client, and is reported later

- **Status:** 🟢 accepted
- **Date:** 2026-12-03
- **Deciders:** Markus Brigl
- **Applies to:** the start of every process of the `opamp-fleet-agent` program in `crates/fleet-agent/src/main.rs`, the panic hook, its record of the panic and the log's flush in `crates/fleet-agent/src/observability/logging.rs`, the release profile's `panic` setting in `Cargo.toml`, the start of a run in `crates/fleet-agent/src/service/runtime.rs`, the health of the Client Agent in `crates/fleet-agent/src/supervisor/agent.rs`, the Client's own measures in `crates/fleet-agent/src/observability/telemetry.rs`, and every document that tells an operator why a Client restarted or where its panic shows

## Context

The Client runs its connection, its Engine, its Supervisors, its Gateway and its telemetry as
tasks of one Tokio runtime. The release profile unwinds on a panic. Without a hook of its own, a
panic ends only the task it happens in:

- The runtime catches it and hands it to whoever awaits the task's handle, if anyone does.
- A task nobody awaits ends silently. The Client runs on without it: a Supervisor without its
  watchdog, a Gateway without its reader, a connection that no longer reconnects.
- Rust's default hook prints the message to standard error. Under systemd that reaches the
  journal. Under the Windows service manager and launchd it reaches nothing the operator reads,
  and the Client's own log file never holds it.

A Client that runs on half-dead is worse than one that restarts. Every service manager the Client
installs under restarts it after a failure exit
([CLT-installed-service-and-layout](CLT-installed-service-and-layout.md)). A restart rebuilds every
task from the configuration and the state directory. The Server keys no state on the connection.
During probation the next start counts as an attempt
([CLT-self-update-one-lifecycle §27](CLT-self-update-one-lifecycle.md)),
so a version that panics rolls back.

After the restart the log on the host says what happened. In the fleet view the Client looks as if
it had reconnected. G-2 asks that the Server knows the fleet's state. A Client that panics every
few hours stays invisible until someone reads its log.

Reporting from the hook would need the network inside a panicking process. The next run has the
network and the time. The OpAMP health of an Agent carries a free text, `last_error`, which the
fleet view shows. The Client Agent also fills it for a version below its floor. No custom message
is needed.

The human chose:

- to log a panic and end the process;
- to show the panic in `last_error` until the next update, and to count panics in a counter.

## Decision

We will have a hook log, record and end every panic of the Client, and the next run count it and
report it in `last_error`.

1. **The hook is installed first.**
   - `main` must install it before it parses the command line.
   - It covers every thread, the runtime's workers included.
2. **The hook logs the panic.**
   - It must write the message, the source location and the thread's name.
   - It must write them to standard error and, once the log file is open, to the log file.
   - It must flush the log file before the process ends. A buffered writer alone is not enough.
3. **The hook records the panic.**
   - Once a run knows its state directory, the panic hook must also write `last-panic.json` there.
   - The file holds the time, the running version, the place, the thread and the message.
   - The hook cuts the message at 256 bytes.
   - A failed write does not keep the hook from ending the process.
4. **The hook ends the process.**
   - It must end the process with exit code 101.
   - The service manager restarts the Client, as after any failure exit.
5. **Nothing catches a panic to carry on.**
   - Code of the Client must not catch a panic to keep a task running.
   - A test may catch a panic.
6. **The next run counts the panic once.**
   - A run that finds the file counts one panic in `opamp_fleet.client.panics`, a counter with the
     unit `{panic}`.
   - It then marks the file counted, so a later start does not count it again.
7. **The next runs report the panic until the version changes.**
   - While the file's version equals the running version, the Client Agent's health carries
     `panicked at <place>, <time>: <message>` in `last_error`.
   - It joins any other text there with `; `.
   - The health itself stays as the run decides it.
8. **A new version ends the report.**
   - A run of another version removes the file.
   - A new panic replaces the file.
9. **An unreadable panic record is removed.**
   - A run removes a `last-panic.json` that does not parse as a record or holds more than 1 MiB.
   - It counts and reports no panic from that file.

**Out of scope:**

- the Server and the operator tool;
- a panic in a Managed Process, which is a process of its own;
- `panic = "abort"` in the release profile, which this decision does not need;
- reporting a panic to the Server before the process ends;
- keeping more than the last panic.

## Latitude

None.

## Alternatives considered

- **Logging the panic and carrying on.** The log shows it, but the Client still runs without the
  task. Nothing restarts the task, and nothing outside the host notices.
- **`panic = "abort"` in the release profile.** It ends the process as well, but skips the hook's
  flush of the log file when the hook itself does not flush. It also changes the test profile's
  behaviour or splits the two. The hook decides the same outcome in one place.
- **Restarting the failed task in place.** Each task would need a supervisor of its own and a
  definition of the state it restarts from. The process restart already has both.
- **Doing nothing.** A bug that panics in one task leaves a Client running with a part missing,
  and no log line names it.
- **A counter alone.** No text leaves the host, so a message cannot leak. The operator learns that
  a host panics, not where. The human chose the text, cut at 256 bytes.
- **Reporting for a fixed time.** The report vanishes while the version that panicked still runs.
- **Reporting from the hook.** A panicking process cannot be trusted to finish a network exchange.
- **A custom OpAMP message.** The human ruled protocol extensions out. `last_error` is standard.

## Sources / Prior art

- Rust standard library, `std::panic::set_hook` and `PanicHookInfo`:
  <https://doc.rust-lang.org/std/panic/fn.set_hook.html>.
- Tokio, a panic in a spawned task is caught and returned through its `JoinHandle`:
  <https://docs.rs/tokio/latest/tokio/task/fn.spawn.html>.
- `tracing-appender`, the non-blocking writer drops buffered lines unless its guard is dropped:
  <https://docs.rs/tracing-appender/latest/tracing_appender/non_blocking/index.html>.
- Exit code 101 is the code the Rust runtime uses when the main thread panics.
- OpAMP specification, `ComponentHealth.last_error`: <https://opentelemetry.io/docs/specs/opamp/>.
- systemd-coredump and Windows Error Reporting keep the last crash for the next session to send.

## Consequences

- Positive:
  - A Client never runs on with a dead task.
  - The log file names the panic and its place, on every platform.
  - A Client that panics shows it in the fleet view with the place, until a fix arrives.
- Negative / trade-offs:
  - A panic in a minor task restarts the whole Client and its Managed Processes.
  - A panic loop is a crash loop, which the service manager's restart delay paces.
  - The first 256 bytes of a panic message reach the Server. A message that formats a secret
    would carry it. The Client's own code formats none.
  - A panic before the run knows its state directory leaves no file.
- Follow-ups: none.

## Enforcement

These tests carry `Verifies: CLT-panic-logged-ended-reported` or
`Verifies: CLT-panic-logged-ended-reported`. The suite
[`crates/fleet-agent/tests/panic_hook.rs`](../../crates/fleet-agent/tests/panic_hook.rs) runs a
child, which is the test binary run again, or the Client binary.

- In [`crates/fleet-agent/tests/panic_hook.rs`](../../crates/fleet-agent/tests/panic_hook.rs):
  - `a_panic_in_a_spawned_task_is_logged_and_ends_the_process_with_101` (clauses 1, 2 and 4).
    - The child installs the hook as `main` does, opens the log file, and panics in a task on the
      daemon's runtime.
    - The test asserts exit code 101, and the message, the location and the thread in the log
      file.
  - `a_panic_on_probation_counts_as_a_failed_attempt` (clause 4).
    - The child starts as a new version on probation.
    - The test asserts exit code 101 and that each run raises the marker's attempts.
    - It also carries the marker of
      [CLT-self-update-one-lifecycle](CLT-self-update-one-lifecycle.md).
  - `a_panic_leaves_a_record_in_the_state_directory` (clause 3).
  - `the_client_binary_records_a_panic_of_its_own` (clauses 1 and 3).
    - The child is the Client binary, which panics on its main thread.
    - The test asserts that the Client binary itself installs the hook and records the panic.
- In
  [`crates/fleet-agent/src/observability/logging.rs`](../../crates/fleet-agent/src/observability/logging.rs):
  `an_unreadable_record_of_a_panic_is_removed` (clause 9).
- In [`crates/fleet-agent/src/service/runtime.rs`](../../crates/fleet-agent/src/service/runtime.rs):
  - `a_recorded_panic_is_counted_once` (clause 6);
  - `a_recorded_panic_shows_in_last_error_until_the_version_changes` (clauses 7 and 8).

**Not mechanically decidable:** clause 5 for code a later change adds. Review checks that no
code of the Client catches a panic outside a test.
