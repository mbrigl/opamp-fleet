# Ticket: The Client and the Gateway resume a download through one loop

## What to build

A broken download resumes by `Range` within its attempt
([PKG-download-resumes-within-its-attempt](../../adr/PKG-download-resumes-within-its-attempt.md)).
The loop that does it is written twice: `Resuming::fetch` in `packages.rs` for the Client, and the
loop in `fetch` of `gateway/cache.rs` for the Gateway. Only `resumed`, `Waits` and `Unsent`
are shared. This offends the convention "A rule two paths apply is one function".

The evidence:

- the network review of `feat/client-bounds` found the same defect in both copies: a failed
  resume request was retried as a broken link whatever the failure (finding 3);
- it found the Gateway's copy with no test of its failure paths, and with bounds of its own
  (finding 4);
- the fix batch left the loops apart on purpose, since one loop needed a trait with about five
  hooks (`.scratch/client-bounds-fixE.md`).

The session makes one loop that both call, with the differences as arguments or as one narrow
trait. The Gateway's differences are its reservation `need`, its pace floor and its slots.

## Acceptance criteria

- [ ] Given the change, when the tree is searched for the resume loop, then one function decides
  when a broken download resumes, and both callers use it.
- [ ] Given the existing tests of the Client's and the Gateway's resume, when they run against the
  one loop, then each passes unchanged, but for the call it makes.
- [ ] Given a resume that is refused, a `206` that does not continue, a `200` to a range and a
  `416`, when each runs through the Client and through the Gateway, then each ends as
  PKG-download-resumes-within-its-attempt decides, tested once against the one loop.

## Read first

- Touches: `crates/fleet-agent/src/packages.rs`, `crates/fleet-agent/src/gateway/cache.rs`,
  `crates/fleet-agent/tests/gateway_package_cache.rs`
- `docs/CONVENTIONS.md`, "A rule two paths apply is one function".
- Ticket `docs/plan/revision-2026-11-30/15-a-slow-download-resumes-past-thirty-minutes.md`
  changes the deadline of the one loop next. Keep that deadline in one place.

## Blocked by

- None (can start immediately)

## Mode

unattended: the existing suite decides each criterion. The scope is two files and their tests, and
a revert undoes it. It touches nothing the harness ADR keeps with the human. Its stop: when one
loop needs a change to the *Decision* of an ADR, or a test's expected value must change, the
session hands off.
