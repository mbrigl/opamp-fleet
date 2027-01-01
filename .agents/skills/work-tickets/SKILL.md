---
name: work-tickets
description: Work the tickets under docs/plan/, each claimed by its branch and worked in a fresh session, alone or several in parallel worktrees. Use when a session is to pick up a ticket, when the human asks to work the plan or to run agents in parallel, or when you are started in a worktree with a ticket path.
---

# Work tickets

The rules stand in three places:

- [`AGENTS.md` §4](../../../AGENTS.md#4-working-style) and
  [§5](../../../AGENTS.md#5-quality-bar--definition-of-done);
- [NUC-large-work-is-planned §4](../../../docs/adr/NUC-large-work-is-planned.md), which decides
  the frontier and the claim, and
  [NUC-large-work-is-planned §10](../../../docs/adr/NUC-large-work-is-planned.md), which decides
  what may run unattended;
- the project's harness ADR, the one the [harness entry](../propose-adr/concepts/harness.md) of
  the catalogue produced. It decides who works, in parallel or not, how many at once, and what
  never runs unattended.

Two roles: the **dispatcher** claims tickets and starts the sessions that work them; a
**worker** works one ticket, by this file. A session without a ticket path claims one by
[`dispatch.md`](dispatch.md).

## 1. Work one ticket

1. Read the ticket and what its *Read first* names, and nothing else up front.
   - Check the paths it touches against the tree first, and correct them in the ticket file. A
     path goes stale where the behaviour it serves does not.
   - Then read the ADRs that bind them through
     `nuc sense binding-adrs` `--compact`,
     with a `--path` for each, and `--adr <ID>` for each prose ADR that binds the work. Read the
     rest of each ADR by the sections the sensor names.
2. Turn each acceptance criterion into a failing test at the seam the ticket names, then make it
   pass, along the golden path of [`docs/ARCHITECTURE.md`](../../../docs/ARCHITECTURE.md). Note
   for the hand-off how each new test was seen to fail: before the change, or with the change
   taken out again. A test that pins behaviour that must stay
   ([§5](../../../AGENTS.md#5-quality-bar--definition-of-done)) passes before the change and
   after it, and the note names it a pin.
3. Stop where the *Mode* says. After the second review round of the ticket, run a third only on
   a must-fix finding of the second. Stop after the third, and hand the human the choice of another
   round, a split, or a drop
   ([NUC-changes-take-three-lanes §4](../../../docs/adr/NUC-changes-take-three-lanes.md)). A
   diff past 400 lines goes under *Unsure* in the doubts of the hand-off draft
   ([NUC-large-work-is-planned §3](../../../docs/adr/NUC-large-work-is-planned.md)). A
   session past its stop writes what it found and where it stands into the ticket file, commits it
   on the branch, and hands off instead of trying on.
4. Done when `nuc gate` is green. The change
   deletes the ticket file in the same branch, and the hand-off draft under `.scratch/` says
   which ticket it lands and carries the *Doubts*.
   - The session runs `nuc gate` from its worktree's root, and never behind `&`. A
     `cd <worktree> & nuc gate` runs the checks in the directory the session started in, which
     may be the main checkout.
   - One run of `nuc gate` holds a lock in the git directory, and a second run there waits for it.
     A session that sees it wait leaves it waiting, rather than starting the checks one by one.

## 2. Review and merge

1. Each finished branch goes to a fresh session that did not write it, through
   [`review`](../review/SKILL.md), of the agent and model the harness ADR names for reviewing.
2. The branch reaches `main` by its pull request, or is rebased onto the `feat/` branch the human
   names ([NUC-main-only-via-pr §5](../../../docs/adr/NUC-main-only-via-pr.md)). Its hand-off is
   the commit at its head, as [`after-review.md`](../review/after-review.md) says; on a `feat/`
   branch, the hand-off commit of that branch gathers it. A ticket whose spec has no ticket file
   left hands that spec to [`design-revision`](../design-revision/SKILL.md).
   - Before the hand-off goes out, the session fills its `Measures:` line in the form of
     [`handoff.md`](../review/handoff.md).
3. A finished worktree goes, and its branch once its work is on `main`, by
   [`dispatch.md`](dispatch.md), section 3.
