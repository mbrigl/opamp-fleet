# Ticket: A plane records its stalled writes under its own name, wired once

## What to build

[SEC-writes-held-to-pace-floor §5](../../adr/SEC-writes-held-to-pace-floor.md) records each
connection a plane's listener cuts below the write floor, as `write.stalled`. The wiring has
three smells:

- The plane is named by a string. `main.rs` builds each `instance::Plane` with
  `listen::stalled_writes(state, "agent")` or `"operator"`, while `instance::Opened` already
  carries the plane's name.
- The wiring is written twice. `crates/fleet-server/tests/instances.rs` rebuilds the closures of
  `main.rs` by hand. A plane wired with the other's name passes both.
- The Operator plane's wiring has no test of its own. The hand-off of part B of the write bounds
  named it as a doubt, and the pull request of #258 as a known gap.

Further, `AppState::write_stalled` is `pub` at the root of `fleet`, but only `crate::listen`
and a unit test call it. That widens the public interface of `AppState`, which
`docs/CONVENTIONS.md` warns against for a context's methods.

The plane's stalled-write callback is built where the plane's name is known, from the state and
that name. `main.rs` and the test then build the planes by one path. `write_stalled` narrows to
`pub(crate)`.

## Acceptance criteria

- [ ] Given an instance that opens both planes, when a peer of the Operator plane reads nothing
  below the write floor, then the audit record holds `write.stalled` with plane `operator`.
- [ ] Given the same on the Agent plane, then the entry names plane `agent`.
- [ ] Given the crate, when it is read, then no call site passes a plane's name as a string
  literal, and `write_stalled` is not `pub`.

## Read first

- Touches: `crates/fleet-server/src/listen.rs`, `crates/fleet-server/src/instance.rs`,
  `crates/fleet-server/src/main.rs`, `crates/fleet-server/src/fleet.rs`,
  `crates/fleet-server/tests/instances.rs`
- `docs/CONVENTIONS.md`, "A context calls another's private item through `pub(super)`, never
  `pub`" and "A rule two paths apply is one function".
- The test of the Agent plane's wiring in `crates/fleet-server/tests/instances.rs`, the seam the
  new test copies.

## Blocked by

- None (can start immediately)

## Mode

unattended:

- the two tests decide the criteria;
- the change stays in `fleet-server`, and a wrong result costs one revert;
- it touches no file the harness record keeps with the human.

Stop: the callback cannot be built inside `instance` without `fleet` naming `ca`, which
`dependency_direction` refuses. The session then hands off the options.
