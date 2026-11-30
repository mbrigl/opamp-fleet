# Ticket: A check refuses a string literal that a lost line continuation joined

## What to build

A string literal written over two lines needs a `\` at the end of the first. Where a rewrap lost
it, the literal holds a run of spaces, and an operator reads the gap in a message. It happened
seven times; the fixes of `client-bounds` repaired one, `crates/fleet-agent/src/service/layout.rs`,
after the fixes' review found it (note 3). Six remain:

- `crates/fleet-server/src/migrate.rs:604`;
- `crates/fleet-server/src/config.rs:1165` and `:1173`;
- `crates/fleet-tools/src/fetch.rs:2043`, `:2058` and `:2072`.

No check caught any of them, and a check can decide it. The session writes the check as a
structural test that parses the Rust sources, as the convention "A structural test reads the
syntax, never words" asks. It refuses a string literal with a run of four or more spaces after a
character that is not a space or a `\n`. It fixes the six literals in the same change.
One literal holds such a run on purpose: `crates/fleet-core/src/ending/read.rs:105` asserts a
column of `pki status`. The human decides how the check exempts it.

The human decided on 2026-11-30: the one literal written so on purpose becomes a raw string,
which the check lets pass. The check needs no exemption of its own.

## Acceptance criteria

- [ ] Given a literal such as `"a message      that goes on"`, when the check runs, then it fails
  and names the file and line.
- [ ] Given a literal joined by `\` at a line end, a raw string, or a literal whose spaces follow
  `\n`, when the check runs, then it passes.
- [ ] Given the tree after the fix, when the check runs, then it passes, and each of the six
  messages reads as one sentence.
- [ ] Given the check, when `cargo test --workspace` runs, then it runs the check.

## Read first

- Touches: the six files above, and a new test beside the structural tests of the crate it reads,
  such as `crates/fleet-agent/tests/at_calls.rs`
- `docs/CONVENTIONS.md`, "A structural test reads the syntax, never words" and "A test runs with
  the crate it decides".

## Blocked by

- None (can start immediately)

## Mode

unattended: the human decided the exemption. The check's own cases decide it, the scope is one
test and seven literals, and a revert undoes it. Its stop: a second literal that the rule refuses
on purpose hands off.
