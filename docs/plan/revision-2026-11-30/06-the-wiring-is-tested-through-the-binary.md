# Ticket: The wiring of the Client's runtime is tested through the binary

## What to build

Several features of `client-bounds` are tested at their seams, but the code that wires them into
the running Client has no test. Deleting the wiring keeps the suite green. That offends the
convention "A test fails where what it decides is gone". The evidence:

- the hand-off of the Gateway cache gauges says that removing `watch_cache` leaves every test
  green (`.scratch/client-bounds-18-gateway-cache-measured.md`);
- the install review found that the panic-hook test re-creates `main`'s setup in a child. Deleting
  `install_panic_hook()` from `main` keeps the suite green
  ([CLT-panic-ends-the-client](../../adr/CLT-panic-ends-the-client.md), note 13);
- the PR's known gaps name the wiring in `service/runtime.rs` that loads `update-echo.json` and
  hands over the audit port, with no test of its own;
- the hand-offs of tickets 04, 06, 15, 16, 19, 25 and 26 name untested wiring in `runtime.rs` or
  `main.rs`.

The session adds one test per wiring that runs the real binary, `CARGO_BIN_EXE_supervisor`, or
the runtime's own entry. Each test fails when the line it pins is deleted.

## Acceptance criteria

- [ ] Given `install_panic_hook()` deleted from `main`, when the suite runs, then a test fails.
- [ ] Given the call of `watch_cache` deleted from `gateway/mod.rs`, when the suite runs, then a
  test fails.
- [ ] Given the load of `update-echo.json` or the hand-over of the audit port deleted from
  `service/runtime.rs`, when the suite runs, then a test fails.
- [ ] Each new test is shown to fail with its line removed, and the hand-off says so.

## Read first

- Touches: `crates/fleet-agent/src/main.rs`, `crates/fleet-agent/src/service/runtime.rs`,
  `crates/fleet-agent/src/gateway/mod.rs`, `crates/fleet-agent/tests/panic_hook.rs`,
  `crates/fleet-agent/tests/process_marks.rs` (the
  golden path: it runs the real binary)
- `docs/CONVENTIONS.md`, "A test fails where what it decides is gone" and "A test waits for its
  event, never for a time".

## Blocked by

- None (can start immediately)

## Mode

unattended: each criterion is a test, the scope is tests and at most a seam in the runtime, and a
revert undoes it. Its stop: a wiring that no test can reach without a new port hands off with the
human.
