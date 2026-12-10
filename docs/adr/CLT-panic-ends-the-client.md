# CLT-panic-ends-the-client: A panic is logged and ends the Client's process

- **Status:** 🟢 accepted
- **Date:** 2026-11-29
- **Deciders:** Markus Brigl
- **Applies to:** the start of every process of the `opamp-fleet-agent` program in `crates/fleet-agent/src/main.rs`, the panic hook and the log's flush in `crates/fleet-agent/src/observability/logging.rs`, the release profile's `panic` setting in `Cargo.toml`, and every document that tells an operator why a Client restarted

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
([CLT-installed-service-capped-log](CLT-installed-service-capped-log.md)). A restart rebuilds every
task from the configuration and the state directory. The Server keys no state on the connection.
During probation the next start counts as an attempt
([CLT-self-update-one-lifecycle §27](CLT-self-update-one-lifecycle.md)),
so a version that panics rolls back.

The human chose to log a panic and end the process.

## Decision

We will install a panic hook in every process of the Client that logs the panic and ends the
process with a failure exit code.

1. **The hook is installed first.**
   - `main` must install it before it parses the command line.
   - It covers every thread, the runtime's workers included.
2. **The hook logs the panic.**
   - It must write the message, the source location and the thread's name.
   - It must write them to standard error and, once the log file is open, to the log file.
   - It must flush the log file before the process ends. A buffered writer alone is not enough.
3. **The hook ends the process.**
   - It must end the process with exit code 101.
   - The service manager restarts the Client, as after any failure exit.
4. **Nothing catches a panic to carry on.**
   - Code of the Client must not catch a panic to keep a task running.
   - A test may catch a panic.

**Out of scope:**

- the Server and the operator tool;
- a Managed Process, which is a process of its own;
- `panic = "abort"` in the release profile, which this decision does not need;
- reporting a panic to the Server before the process ends.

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

## Sources / Prior art

- Rust standard library, `std::panic::set_hook` and `PanicHookInfo`:
  <https://doc.rust-lang.org/std/panic/fn.set_hook.html>.
- Tokio, a panic in a spawned task is caught and returned through its `JoinHandle`:
  <https://docs.rs/tokio/latest/tokio/task/fn.spawn.html>.
- `tracing-appender`, the non-blocking writer drops buffered lines unless its guard is dropped:
  <https://docs.rs/tracing-appender/latest/tracing_appender/non_blocking/index.html>.
- Exit code 101 is the code the Rust runtime uses when the main thread panics.

## Consequences

- Positive: a Client never runs on with a dead task. The log file names the panic and its place,
  on every platform.
- Negative / trade-offs: a panic in a minor task restarts the whole Client and its Managed
  Processes. A panic loop is a crash loop, which the service manager's restart delay paces.
- Follow-ups: none. The run after a panic reports it to the Server
  ([CLT-panic-reported-after-restart](CLT-panic-reported-after-restart.md)).

## Enforcement

These tests carry `Verifies: CLT-panic-ends-the-client`, in the suite
[`crates/fleet-agent/tests/panic_hook.rs`](../../crates/fleet-agent/tests/panic_hook.rs). Its child
is the test binary run again, or the Client binary.

- `a_panic_in_a_spawned_task_is_logged_and_ends_the_process_with_101` (clauses 1 to 3).
  - The child installs the hook as `main` does, opens the log file, and panics in a task on the
    daemon's runtime.
  - The test asserts exit code 101, and the message, the location and the thread in the log file.
- `a_panic_on_probation_counts_as_a_failed_attempt` (clause 3).
  - The child starts as a new version on probation.
  - The test asserts exit code 101 and that each run raises the marker's attempts.
  - It also carries the marker of
    [CLT-self-update-one-lifecycle](CLT-self-update-one-lifecycle.md).
- `the_client_binary_records_a_panic_of_its_own` (clause 1).
  - The child is the Client binary, which panics on its main thread.
  - The test asserts that the Client binary itself installs the hook. It also carries the marker
    of [CLT-panic-reported-after-restart](CLT-panic-reported-after-restart.md).

**Not mechanically decidable:** clause 4 for code a later change adds. Review checks that no
code of the Client catches a panic outside a test.
