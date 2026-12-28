# NUC-changes-take-three-lanes: A change takes the routine, normal, or risky lane, and its review stops after three rounds

- **Status:** 🟢 accepted
- **Date:** 2026-12-23
- **Deciders:** NUC maintainer
- **Applies to:** every change and its review, `.agents/skills/review/`, `.agents/skills/work-tickets/`, `nuc branch ready`, and the table `[lanes]` of `nuc.toml`

## Context

Every change takes the same path today. It is reviewed in a fresh context, and the review repeats
until no finding is left to fix.
[NUC-main-only-via-pr §8](NUC-main-only-via-pr.md) gives a light review to a change of the host's
issue templates or of documents outside the fixed set. No other change is spared a round, and no
rule ends a run of rounds.

The 81 hand-off commits of hivevm/brood, mbrigl/imedge, and mbrigl/opamp-fleet from 2026-11-25 to
2026-12-23 show where the rounds go:

- 23 hand-offs took one round. Three branches took 23, 18, and 12 rounds. Each of the three
  gathered several topics, and each later round mostly read a fix that broke something else.
- 46 % of the 251 findings that had to be fixed were defects in the product code. The costly ones
  came from concurrency, the order of effects, and rolling upgrades. A note on the design finds
  such a defect before any code exists.
- About a fifth of the hand-offs take up a release of the template or of `nuc`. These take-ups
  produced most of the findings against `NUC-` clauses.
- A release of the template changes one line of the README. It still costs a full round.

A change that touches only text with no rule in it gains little from a reviewer. A change that
touches the rules, the hooks, or the checks gains most from one, and it gains more before the
code than after it.

## Decision

We will route each change by its risk into one of three lanes, and stop its review after three
rounds.

1. **Lanes.** The hand-off names its lane in a trailer `Lane:`.
   - `routine`: the change touches only the routine paths under `[lanes]` in `nuc.toml`, or only
     the `Template release` line of the README. It gets no review, and its checks must pass. Its
     `Review` section names the lane instead of a reviewer.
   - `risky`: the change touches a risky path under `[lanes]`. A fresh context reviews a note on
     its design before its code, and the diff after.
   - `normal`: every other change. It gets the review of
     [`AGENTS.md` §5](../../AGENTS.md#5-quality-bar--definition-of-done). A take-up of a release
     is normal and gets the light review of [NUC-main-only-via-pr §8](NUC-main-only-via-pr.md).
2. **Raising.** The agent or the reviewer must raise a change to risky when it changes
   concurrency, the order of effects, persistence, a public interface, or security. Nobody may
   lower a lane below its paths.
3. **Design note.** The note names the invariants, the failure cases, the approach, and one
   alternative. It stands in the ticket, or under `.scratch/` without one. A proposed ADR that
   carries the design replaces it.
4. **Round limit.** After the third review round of a diff, the agent must stop. The human
   chooses another round, a split, or a drop. The rounds count per ticket, or per branch without
   one. The review of the note is no such round.
5. **Check.** `nuc branch ready` must refuse a hand-off without its lane, or with a lane below its
   paths.

**Out of scope:**

- the review itself and its two axes:
  [`AGENTS.md` §5](../../AGENTS.md#5-quality-bar--definition-of-done) and the `review` skill;
- the form of the hand-off: [NUC-handoff-has-five-sections](NUC-handoff-has-five-sections.md);
- how often the template releases.

## Latitude

A project may add paths to either list under `[lanes]`. It must not move a risky path of the
template to routine. Neither choice needs an ADR.

## Alternatives considered

- **One lane for every change.** It is the simplest rule. A one-line release costs a full round,
  and a change of the hooks gets no more care than a comment.
- **Lanes by judgement alone.** No file is needed. A routine change gets no reviewer, so nobody
  would check the agent's claim that it is routine.
- **Lanes by paths alone.** A script decides every case. Concurrency and the order of effects stand
  in no path, and the costliest defects come from them.
- **Routine take-ups.** They are the most frequent work besides the product. Take-ups produced most
  of the findings against `NUC-` clauses, so a reviewer still earns its round there.
- **A design note in an ADR for every risky change.** The decision would stay in the record. Most
  risky changes implement within an ADR in force and need none, and the rule text would grow per
  change.
- **A limit of two or of five rounds.** Two would stop about a third of all hand-offs. Five would
  catch only the three branches named in the Context.
- **A new script that sorts a change into its lane.** `nuc branch ready` reads the branch's paths
  already, and `nuc` reads `nuc.toml`. A table there and a few lines in `nuc` decide the same.

## Sources / Prior art

- The 81 hand-off commits named in the Context, read with
  `git log --grep='^Reviewed-tree:' --format=%B` in each of the three repositories. Four
  subagents classified each review finding. The tables lie outside the tree.
- No external source was consulted. The decision is cheap to reverse: a lane is a trailer and a
  list of paths.

## Consequences

- Positive: a release, a lock update, or a change of plain documents costs no round.
- Positive: the costliest defects meet a reviewer before the code exists.
- Positive: no branch runs past three rounds without the human's decision.
- Negative: a risky change costs one more review, of its note.
- Negative: the table `[lanes]` is one more part of `nuc.toml` to keep, and a take-up merges it
  like the rest of the file. A path missing from it makes a change normal, never routine.
- Negative: clauses 1 and 5 wait for the release of `nuc` that carries them, planned as 0.16.0.
- Negative: the agent's raising of a lane rests on judgement. A routine change that should have
  been risky meets no reviewer.
- Follow-ups: [NUC-main-only-via-pr §8](NUC-main-only-via-pr.md) and
  [`AGENTS.md` §5](../../AGENTS.md#5-quality-bar--definition-of-done) are corrected
  where they name the light review and the review of every change. `nuc measure` counts the
  review rounds of a ticket or a branch, and the `work-tickets` skill stops a ticket at the limit.

## Enforcement

`nuc branch ready` is to hold clauses 1 and 5 from the release of `nuc` that hivevm/nuc-tools#240
plans as 0.16.0. It refuses a hand-off without its lane, or with a lane below its paths. The
tests of `nuc-tools` run it on fixture hand-offs and cite this ADR.

**Not mechanically decidable:** the review and the human hold these:

- whether a change had to be raised to risky (clause 2);
- whether a risky change had its design note reviewed before its code (clauses 1 and 3);
- whether the agent stopped after the third round (clause 4).
