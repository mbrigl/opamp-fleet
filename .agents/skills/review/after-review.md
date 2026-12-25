# After the review

The implementer's part of [`review`](SKILL.md), once the findings are back.

The implementer fixes each finding that must be fixed before the hand-off. It fixes a lesser one
or names it in the hand-off's *Doubts*.

For a finding that names a class, the implementer searches for every case of it before the next
round, in the change and in the code the change guards or calls. The fix says where it looked.
Where the cases cannot be listed to an end, such as every place a tool reads a setting from, the
implementer first weighs a design that closes the set instead of listing it. It proposes that
design to the human where it changes a decision
([NUC-decisions-are-proposed-then-accepted §3](../../../docs/adr/NUC-decisions-are-proposed-then-accepted.md)).

A further round reads the fixes, but for those that
[NUC-main-only-via-pr §8](../../../docs/adr/NUC-main-only-via-pr.md) exempts.

How a fix is committed depends on the branch:

- On a `feat/` branch and on a `ticket/` branch that integrates on one, a fix of one commit is
  a fixup of it: `git commit --fixup=<commit>`, its body saying what the finding was. The rework
  folds it in by `git rebase --autosquash <base>`, instead of by hand. It does so at the latest
  when the `feat/` branch is rebuilt by topic
  ([Integration branches](../../../CONTRIBUTING.md#integration-branches), steps 4 and 7).
  - The command needs no editor, so a harness that refuses an interactive flag runs it too. Git
    accepts `--autosquash` without `-i` from 2.44 on.
  - Before git 2.44, `GIT_SEQUENCE_EDITOR=: git rebase -i --autosquash <base>` folds the same
    without an editor.
  - Afterwards `git log --oneline -E --grep='^(fixup|amend)! ' <base>..` prints nothing. A fixup
    it prints was not folded: fold it with the form for git before 2.44.
  - A fix that changes what the target's message says is an `amend!` commit, whose message
    replaces the target's on the autosquash. Write `amend! <the target's subject>` and the
    corrected message to a file under `.scratch/`, then run
    `GIT_EDITOR="cp .scratch/<file>" git commit --fixup=amend:<commit>`.
- A fix that spans commits is a commit of its own.
- Every fix on any other branch is a commit of its own, since `main` keeps what it merges.

The hand-off is a commit with an empty diff at the head of the branch, written after the last
review round. Its message is the hand-off, in the form of [`handoff.md`](handoff.md), and its
trailers name what that round saw:

```bash
git commit --allow-empty --cleanup=whitespace -F .scratch/<hand-off>.md \
  --trailer "Reviewed-tree: $(git rev-parse <reviewed>^{tree})" \
  --trailer "Reviewed-base: $(git merge-base <reviewed> <target>)"
```

`<reviewed>` is the commit the last round was handed; `<target>` is `origin/main`, or the `feat/`
branch a ticket goes into, which `scripts/sensor-review-binding.sh feat/<topic>` then reads.
The commit is appended, never amended
([NUC-main-only-via-pr §2](../../../docs/adr/NUC-main-only-via-pr.md)).
[`scripts/check-all.sh`](../../../scripts/check-all.sh) lists each commit the review did not see;
a fold that keeps the tree and the base keeps the review.

The hand-off records in its *Review* section who reviewed, the findings on both axes, and what
was fixed. The `--cleanup=whitespace` keeps its `## ` headings, which git would strip as comments
where an editor opens.

The `Measures:` line of the hand-off counts this review among its review rounds. Its repeats are
the rounds that read again what an earlier round read, after its fixes. The first round of a
ticket is no repeat, nor is the one round of a whole branch after its tickets. A light review
counts as a round. A branch that gathers others sums their rounds and repeats.

Its tokens come from `nuc measure` on the branch, just before the hand-off commit. Fresh is
input, cache written, and output; without a transcript the line gives `tokens -`. A gathering
branch adds the tokens of each gathered hand-off to its own, and gives `tokens -` where one
of them does.

```bash
{ nuc measure --split 2>/dev/null || echo "tokens -"; } | head -n 1
```
