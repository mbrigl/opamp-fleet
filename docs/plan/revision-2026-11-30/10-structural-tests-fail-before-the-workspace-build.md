# Ticket: The structural tests run before the workspace's build and tests

## What to build

A run of `scripts/check-all.sh --changed` takes 450 to 570 s, and "Build, test and lint" is 98 %
of it (`/tmp/checkall-*.log` of `client-bounds`). The structural tests run inside that step, so a
change they refuse fails only after the whole build. In `client-bounds` they refused a change five
times, each a red run of about nine minutes and a second run. The numbers name the tickets of
`docs/plan/client-bounds/`, which the history holds:

- `dependency_direction` refused a core module that named a clock (04), a type of `logging` (08),
  and a module with no role (17);
- `who_shares` refused a module of `fleet-util` that only the Client used (17);
- `privileged_steps_follow_no_link` refused a renamed privileged step (19).

`scripts/check-rust.sh` is the project's. The session makes it run these four tests first, each
with `cargo test -p <crate> --test <name>`, and stop on the first failure. Then it runs the
workspace build and tests as today.

## Acceptance criteria

- [ ] Given a change that a structural test refuses, when `scripts/check-rust.sh` runs, then it
  fails within the time of building that test's crate, before `cargo build --workspace`.
- [ ] Given a green tree, when `scripts/check-all.sh --changed` runs, then its total time grows by
  no more than 30 s against a run before the change.
- [ ] Given the change, the README's "Build, Test & Run" names the order, if it states one.

## Read first

- Touches: `scripts/check-rust.sh`, `README.md` → "Build, Test & Run"
- `crates/fleet-core/tests/dependency_direction.rs`, `crates/fleet-util/tests/who_shares.rs`,
  `crates/fleet-agent/tests/privileged_steps_follow_no_link.rs`,
  `crates/fleet-agent/tests/at_calls.rs`

## Blocked by

- None (can start immediately)

## Mode

unattended: the two timings and a planted refusal decide it, the scope is one script, and a revert
undoes it. Its stop: a total time that grows past 30 s hands off with the timings.
