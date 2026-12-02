# Ticket: No test refuses a connection at a freed port, and no test skips a platform it can run on

## What to build

A test that binds port 0, reads the port, and drops the listener hands that port back to the
system. A test running beside it may take the port, and the connection meant to be refused then
reaches it. Two tests of #257 raced this way under a loaded `check-all` (97b3f88db, f28bee294).
Their first fix, a socket bound without listening, refused on Linux but let the connect wait on
macOS. b7b832a21 settled it on `127.0.0.1:1`.

Two tests still use the freed port, as the review of ticket 01 of 2026-11-30 noted (note 8):

- `crates/fleet-server/src/postgres/mod.rs`, a database that is gone;
- `crates/fleet-server/src/postgres/import.rs`, the same.

Both refuse at `127.0.0.1:1`, as `docs/CONVENTIONS.md` says.

A second test skips macOS since #258.
`a_connection_from_a_named_address_reaches_the_server_from_it` in
`crates/opamp/src/client/ws.rs` connects from `127.0.0.7`, which macOS does not route without an
alias of `lo0`. The test runs on macOS again, either through an alias in the `client-macos` job
or from an address every platform has.

## Acceptance criteria

- [ ] Given the workspace, when its tests are searched for a port read from a dropped listener
  and used as a refusing address, then none is found.
- [ ] Given the two database tests, when they run beside a test that binds ports in a loop, then
  each still sees its connection refused.
- [ ] Given a push on the human's instruction, when `client-macos` runs, then the named-address
  test runs and passes, or the hand-off says why no address can serve.

## Read first

- Touches: `crates/fleet-server/src/postgres/mod.rs`, `crates/fleet-server/src/postgres/import.rs`,
  `crates/opamp/src/client/ws.rs`, `.github/workflows/checks.yml`
- `docs/CONVENTIONS.md`, "A test asks only what every platform its crate's CI runs on gives".
- b7b832a21, the fix the two database tests copy.

## Blocked by

- None (can start immediately)

## Mode

with the human: the macOS criterion needs a CI run, and a push waits for the human's
instruction. The two database tests alone could run unattended.
