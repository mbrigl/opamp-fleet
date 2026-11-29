# Ticket: A panic ends the Client, and its main process stays out of core dumps

## What to build

A panic anywhere in the Client is written to its log with its place and ends the process with a
failure code, so the service manager restarts it. The main process marks itself not dumpable and
sets its core limit to zero before anything else, on the platforms that have them.

## Acceptance criteria

- [ ] Given a running Client, when a spawned task panics, then the log holds the panic's message and
      place, and the process exits with a failure code.
- [ ] Given a Client on probation after a self-update, when it panics, then the next start counts
      the run as a failed attempt.
- [ ] Given a Client started on Linux, when its process is inspected, then it is not dumpable and
      its core limit is zero.
- [ ] Given a Client started on macOS, when its core limit is read, then it is zero.

## Read first

- Touches: `crates/fleet-agent/src/main.rs`, `crates/fleet-agent/src/logging.rs`,
  `crates/fleet-agent/src/service/runtime.rs`, `crates/fleet-agent/src/supervisor/channel.rs`
  (`mark_not_dumpable`, the golden path), `crates/fleet-agent/tests/`
- ADRs: CLT-panic-ends-the-client, SEC-client-out-of-core-dumps (proposed with this spec),
  CLT-accounts-service-runs-under clause 19, CLT-self-update-signed-package clause 9.
- Seam: a test binary that panics in a spawned task; a Linux unit test reading `prctl` and
  `getrlimit`.

## Blocked by

- None (can start immediately)

## Mode

with the human: the tickets of this spec are worked in sequence on the one branch
`feat/client-bounds`, after the human has reviewed the commit of ADRs, and land in one pull
request (the human's choice). Stop: two failed attempts at a criterion hand off with the state
written here.
