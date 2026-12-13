# Ticket: The comment width is checked before a commit

## What to build

`scripts/check-comment-width.sh` runs only in `scripts/check-all.sh`, so before a push. On
#310 the first check-all failed on 15 comment lines past 100 columns, each written commits
before; the fixes then had to be folded back into the commits that wrote them. The check takes
well under a second, as `scripts/check-docs.sh` does, which the pre-commit hook runs on every
commit.

This ticket has the comment width checked before each commit, as the documentation is.

## Acceptance criteria

- [ ] Given a staged Rust or shell comment line wider than 100 columns on a branch, when
      `git commit` runs, then the pre-commit hook refuses it and names the line.
- [ ] Given a commit whose comment lines fit, when `git commit` runs, then it is not slowed by
      more than a second.
- [ ] Given `scripts/test-git-hooks.sh`, when it runs, then a case shows the refusal.
- [ ] `scripts/check-all.sh` is green.

## Read first

- Touches: `.githooks/pre-commit` or `scripts/check-docs.sh`, whichever the human chooses, and
  `scripts/test-git-hooks.sh`.
- [NUC-checks-are-bash §6](../../adr/NUC-checks-are-bash.md), which says which checks run
  before a commit.
- Both files are shipped by the template. The template finding *Checks have no extension point*
  (drafted, `.scratch/template-findings/checks-have-no-extension-point.md`) is the same want
  from the template's side.
- Evidence: the first review of #310, which named "15 comment widths" among the reasons the
  check-all was red.

## Blocked by

- None (can start immediately)

## Mode

with the human. Stop before the code for the human's choice of the file. A change to a file the
template ships is the human's to make or to send as a finding.
