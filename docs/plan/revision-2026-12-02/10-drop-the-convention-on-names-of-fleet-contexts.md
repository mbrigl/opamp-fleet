# Ticket: Drop the convention that a context of `fleet` is not named after a module

## What to build

[`AGENTS.md` §5](../../../AGENTS.md#5-quality-bar--definition-of-done) has the design revision
drop what prevented nothing. The entry "A context of `fleet` is not named after a module of its
crate" of `docs/CONVENTIONS.md` dates from 2026-11-18. The
work since 2026-11-30 added no context, and no review or hand-off in scope met the entry. No ADR
and no criterion cites it.

The ranks of
[SRV-fleet-contexts-call-by-rank §1](../../adr/SRV-fleet-contexts-call-by-rank.md) list every
context of `fleet`. A new context changes that list, so it takes a successor of the record. The
successor is where its name is weighed. The entry is
deleted, unless the human keeps it.

## Acceptance criteria

- [ ] Given the human's decision, when `docs/CONVENTIONS.md` is read, then the entry is gone, or
  the hand-off says the human kept it.

## Read first

- Touches: `docs/CONVENTIONS.md`
- [SRV-fleet-contexts-call-by-rank](../../adr/SRV-fleet-contexts-call-by-rank.md), *Decision*.

## Blocked by

- None (can start immediately)

## Mode

with the human: dropping a rule is the human's call. The change is one deletion.
