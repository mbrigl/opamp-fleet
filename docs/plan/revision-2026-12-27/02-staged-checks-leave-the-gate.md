# Ticket: the staged checks run before a commit, and leave the gate

## What to build

`scripts/check-staged.sh` reads the index. As the `[[check]]` table "Staged checks" of
`nuc.toml`, `nuc gate` runs it on every run, where it decides nothing the gate does not decide
whole: the comment width and the manual are checks of their own, and the module roles are
`the_core_depends_on_no_adapter_and_no_technology`. Before a push it reads what is staged and not
being pushed, and can fail on it; in CI it reads an empty index and passes.

The script becomes a command of the README's Build, Test & Run section, which
[NUC-checks-run-by-nuc §2](../../adr/NUC-checks-run-by-nuc.md) leaves out of `nuc.toml`: a
contributor runs it before a commit, as the convention "A commit runs the staged checks first"
asks. Its self-test stays a declared check.

Evidence: the hand-off of #357 (backlog-2026-12-22, ticket 07) named the read of the index by the
gate before a push, and in CI, as a doubt for the human. This is the rule the deep revision of
2026-12-27 proposes to drop ([NUC-design-is-revised §7](../../adr/NUC-design-is-revised.md)).

## Acceptance criteria

- [ ] Given `nuc.toml`, when `nuc gate` runs, then no check runs `scripts/check-staged.sh`, and
      "Staged checks self-test" still runs.
- [ ] Given the README's Build, Test & Run section, when a contributor reads it, then it names
      `scripts/check-staged.sh` as the command to run before a commit, and what it reads.
- [ ] Given a change staged with a comment line past 100 columns, when `scripts/check-staged.sh`
      runs, then it fails as before (its self-test pins it).
- [ ] Given `docs/CONVENTIONS.md` and the script's header, when they say where the staged checks
      run, then they say a contributor runs them before a commit, and name the README's command.

## Read first

- Touches: `nuc.toml`, `README.md`, `scripts/check-staged.sh`, `docs/CONVENTIONS.md`; its
  self-test `scripts/test-check-staged.sh` pins the script
- [NUC-checks-run-by-nuc §2](../../adr/NUC-checks-run-by-nuc.md) (a check that is a command of the
  README's Build, Test & Run section is no `[[check]]`), and
  [NUC-hooks-run-nuc §2](../../adr/NUC-hooks-run-nuc.md) (the pre-commit hook stays as `nuc` ships
  it).
- `docs/CONVENTIONS.md`: "A commit runs the staged checks first", "A rule changes everywhere it is
  stated".

## Blocked by

- None (can start immediately)

## Mode

with the human:
[DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)
runs nothing unattended. Stop after two red runs of the gate on the same cause, and hand off with
the state here.
