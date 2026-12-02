# Ticket: The Gateway's fetch tells its failures apart by kind, not by a blanket conversion

## What to build

`crates/fleet-agent/src/gateway/cache.rs` has `impl From<String> for Failure`. It exists only so
that the download loop's `Receiver` trait can say `Error: From<String>`. Every `?` on a `String`
in that file then becomes `Failure::Other` silently. A later bound check that means `TooLarge`
compiles as `Other`, and the Gateway counts it under the wrong reason. The review of ticket 04 of
2026-11-30 named it (note 2).

`docs/CONVENTIONS.md` says a caller tells errors apart by their kind. The trait gains a way to
build its error from the loop's failure, or the loop returns its own error beside the
receiver's. The blanket conversion goes.

## Acceptance criteria

- [ ] Given `cache.rs`, when it is compiled, then no `From<String>` conversion into `Failure`
  exists.
- [ ] Given each failure of the Gateway's fetch that the tests reach today, when it occurs, then
  it carries the kind it carried before, and the existing tests pass unchanged.

## Read first

- Touches: `crates/fleet-agent/src/gateway/cache.rs`, `crates/fleet-agent/src/packages.rs`
- `docs/CONVENTIONS.md`, "A caller tells errors apart by their kind, never by their text".
- [PKG-resume-bound-counts-waits](../../adr/PKG-resume-bound-counts-waits.md), *Decision*: the
  one loop both paths share.

## Blocked by

- None (can start immediately)

## Mode

unattended:

- the existing suite decides the criteria;
- a wrong result costs one revert;
- it touches no file the harness record keeps with the human.

Stop: the change widens the trait of the shared loop by more than one method. The session then
hands off the shapes it weighed.
