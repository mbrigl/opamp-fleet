# Ticket: A move of a module searches its old path in strings

## What to build

What fails only on Windows or macOS is first seen in CI. The move of `win32` under `platform/`
left a helper's typed test path matching nothing (#294, b1b0f63af), which
`test_support::test_path!` now builds from the code (f7cf37402). This ticket has a move of a
module or file find its old path where the compiler does not: in string literals of the code and
the scripts.

## Acceptance criteria

- [ ] Given a branch that moves a Rust module or file, when the check runs, then it lists each
      string literal under `crates/` and `scripts/` that still names the old path, and fails on
      one.
- [ ] Given a branch that moves nothing, when it runs, then it passes without reading strings.
- [ ] A self-test shows a stale string found.
- [ ] `scripts/check-all.sh` is green.

## Read first

- Touches: a check under `scripts/`, its self-test, and `scripts/check-all.sh`.
- Evidence: the line of 2026-12-12 in the process backlog entry, which the human kept as a ticket
  in the deep revision of 2026-12-13.

## Blocked by

- None (can start immediately)

## Mode

with the human.
[DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)
caps open unattended work at zero.
