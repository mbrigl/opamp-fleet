# Ticket: A check refuses a line of code that a change adds past 100 columns

## What to build

`rustfmt` keeps code within 100 columns, but not comments, string literals or shell scripts.
A supersession renames an ADR identifier in every comment that cites it, and the longer
identifier pushes the line past 100. It happened in seven hand-offs of the tickets of
`client-bounds`: 07, 08, 12, 20, 24, 27 and fixC. Ticket 07 left about twenty doc comments past
100. The final review caught a 105-column doc line. `scripts/check-rust.sh` itself carries one,
on line 4.

The tree holds about 3 900 such lines in `.rs` files and 800 in `.sh` files, so a check over the
whole tree would fail at once. The session writes a check over the lines a change adds, as
`scripts/sensor-plain-rules.sh` reads the lines a change adds, and runs it from `check-all`.

## Acceptance criteria

- [ ] Given a change that adds a comment line of 101 columns to a `.rs` or `.sh` file, when the
  check runs, then it fails and names the file and line.
- [ ] Given a `Verifies:` marker, which must stand on one line, or a line that holds only a URL,
  when the check runs, then it passes.
- [ ] Given a change that only moves an existing long line, the human's choice decides whether it
  fails.
- [ ] Given the check, its self-test runs in `check-all`, as the other checks' self-tests do.

## Read first

- Touches: a new script under `scripts/` and its self-test, `scripts/check-all.sh`,
  `README.md` → "Build, Test & Run"
- `scripts/sensor-plain-rules.sh`, the golden path for a check over added lines.
- The binding ADRs of `scripts/`: `scripts/sensor-binding-adrs.sh --sections --path scripts/`.

## Blocked by

- None (can start immediately)

## Mode

with the human: the human decides the width for comments and scripts, the exemptions, and
whether a renaming supersession must rewrap. `scripts/check-all.sh` is the template's file, so the
check may need a template finding instead.
