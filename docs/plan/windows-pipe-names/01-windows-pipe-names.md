# Ticket: Each test pipe of the Client on Windows has a name of its own

## What to build

The tests of the Client's channel on Windows name each named pipe they bind so that no two names
of one test run are alike. Today `unique_pipe` in
`crates/fleet-agent/src/supervisor/channel/windows.rs` builds the name from the process id and the
clock's nanoseconds. The Client's own tests run under `cargo test`, in threads of one process
(`scripts/check-client-platform.sh`), so two tests that call it at once can read one clock value
and get one name. The second `bind` is then refused, as the first instance of a pipe must be.

`a_peer_of_another_account_is_refused` failed so, with `bind: Access is denied`, in the
`client-windows` job of #401 (run 53123052614, attempt 1), and the job was run again, which the
quality bar forbids for a flaky test
([`AGENTS.md` §5](../../../AGENTS.md#5-quality-bar--definition-of-done)). The cause is inferred
from the code and the panic at `windows.rs:882`, not reproduced. A counter of the process in the
name rules the collision out whatever the clock reads.

## Acceptance criteria

- [ ] Given one test process, when `unique_pipe` is called many times at once from several
  threads, then no two of the names it returns are alike.
- [ ] Given the tests of the Client's channel on Windows, when the `client-windows` job runs them,
  then each test binds the pipe it names without `Access is denied` from another test's pipe.
- [ ] Given the change, when `nuc gate` and the `client-windows` job of CI run, then both pass
  without a run of the job again.

## Read first

- Touches: `crates/fleet-agent/src/supervisor/channel/windows.rs` (its test module: `unique_pipe`
  and its four callers)
- `scripts/check-client-platform.sh`: how the Client's tests run on Windows, under `cargo test`
- The convention on tests that ask only what every platform gives, in
  [`docs/CONVENTIONS.md`](../../CONVENTIONS.md)
- The seam: the test module of `windows.rs`, which only the `client-windows` job compiles and runs

## Blocked by

- None (can start immediately)

## Mode

with the human: the tests run only on Windows, in the `client-windows` job of CI, which a session
in the Dev Container cannot run; whether the fix holds shows only in CI.
