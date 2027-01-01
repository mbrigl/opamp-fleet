# NUC-large-work-is-planned: Work larger than one session is planned as a feature spec cut into tracer-bullet tickets, and findings outside the plan go to a backlog

- **Status:** 🟢 accepted
- **Date:** 2026-11-08
- **Deciders:** NUC maintainer
- **Applies to:** every change larger than one agent session, `docs/plan/`, the spec and ticket templates of the `plan-feature` skill, the `work-tickets` skill, `nuc branch claim`, `nuc sense plan-frontier`, the pull request template, `docs/backlog/`, and `nuc sense backlog`

## Context

Authority runs from the specification to the accepted ADRs to the task
([NUC-decisions-are-proposed-then-accepted §7](NUC-decisions-are-proposed-then-accepted.md)).
Nothing in that chain says what this month's work is. A change that fits one session is planned in
the conversation. A change that does not has no place to keep its state: each session starts without
memory, re-derives the plan, and drifts. The rule to cut work into vertical slices
([`AGENTS.md` §4](../../AGENTS.md#4-working-style)) has no artifact that carries a slice, and the
conditions for unattended work have nothing to be written in.

Most work in a system that already exists is change, not addition. A plan written from the
user's side alone says nothing about what the system does today and what must stay. A session
without memory gets that part wrong first.

The artifact cannot live in the specification, which must not churn. It must be disposable,
because a plan that outlives its use is noise for every later session. Any agent must read it
with the tools it already has, without one vendor's tracker or an account on it.

Sessions that run in parallel need to know which tickets another session already works. Findings
that no ticket covers need a place too, or they stay in a conversation or widen the ticket that
found them.

A session has no measure of its own for "one session". The size of the diff is one, and it drives
the cost of the review. Of the 267 hand-offs that count their tokens in the eleven repositories
on `nuc.toml` from 2026-12-13 to 2026-12-29, a diff within 400 lines took 1.56 review rounds and a
median of about 121 000 fresh tokens. A larger one took 3.34 rounds and 645 000
([NUC-changes-take-three-lanes](NUC-changes-take-three-lanes.md)).

## Decision

We will plan each change larger than one session as a feature spec cut into tickets, and record
findings outside the plan in a backlog.

1. **Threshold.** A change larger than one agent session must be planned before its first slice,
   as a feature spec cut into tracer-bullet tickets.
2. **Place.** The plan lies under `docs/plan/`, unless an ADR of the project chooses the host's
   issues. That ADR must say what stands for the file, the blocker, the claim, the frontier, and
   the disposal of clauses 2 to 5. What it names stands in place of them.
   - A feature spec is a directory `docs/plan/<spec>/` with `spec.md` and one file
     `<NN>-<slug>.md` per ticket, numbered in the order they are cut.
   - A ticket filed outside a spec lies in a directory of its own without `spec.md`.
   - A directory without files is gone, so `docs/plan/` holds exactly the open work.
3. **Spec and ticket.** A spec and a ticket carry the sections of the `plan-feature` templates.
   - A spec names no file path and no code.
   - A ticket is sized to one fresh session and is demoable or verifiable on its own.
   - A ticket must be cut so that its diff changes at most 400 lines, added and removed as
     `git diff --shortstat` counts them. Lockfiles, and files that `.gitattributes` marks
     `linguist-generated`, do not count.
   - A ticket that cannot be cut below the limit must say why in its *What to build*.
   - A session whose diff passes the limit must name it in the doubts of its hand-off.
   - A ticket names each blocker by its path, as text. A blocker is closed once its file is gone.
4. **Frontier and claim.** The frontier is the open tickets on `main` whose blockers are closed
   and that no session claims.
   - An agent must claim a ticket from the frontier before any work on it.
   - The claim is the branch `ticket/<spec>/<NN>-<slug>`. It must be visible to every parallel
     session.
   - The `work-tickets` skill carries the steps of a claim and of its release.
5. **Disposal.** The branch that lands a ticket's work must delete its file. Before a ticket's
   or a spec's file goes, what must last moves into the specification, an ADR, the overview, the
   glossary, or the conventions.
6. **Finding.** A finding is a defect, a doubt, or an idea that no ticket covers. A session must
   record it in the backlog and must not widen its ticket for it.
7. **Backlog.** The backlog is files, unless an ADR of the project chooses the host's issues. A
   file entry lies under `docs/backlog/` and holds a title, what was observed, and where. A
   session creates it in a commit of its own.
8. **Triage.** Only the human decides which entry becomes a ticket. The commit that creates the
   ticket must delete the entry.
<!-- Clause 9 was removed, and its number stays unused. -->
10. **Unattended.** A ticket may run unattended only when it answers for all of the following:
    - a test decides its criteria;
    - its scope is isolated, and a wrong result costs one revert;
    - it touches nothing the harness ADR keeps with the human, and it fits under that ADR's cap
      on open agent work;
    - it says how a wrong result is noticed and undone, and what proves it right;
    - it names the stop past which the session hands off instead of trying on.

    The harness ADR is the project's ADR in the role `harness`
    ([NUC-base-is-fixed §3](NUC-base-is-fixed.md)). It decides who decides, which agents work, and
    how much agent work may be open at once.

**Out of scope:**

- work smaller than one session, and an artifact for an effort too foggy for a spec;
- triage beyond whether a finding becomes a ticket;
- the design revision, which [NUC-design-is-revised](NUC-design-is-revised.md) decides;
- the order of work, which the skills `plan-feature` and `work-tickets` carry;
- the claim push and its hook exception, which [NUC-main-only-via-pr](NUC-main-only-via-pr.md)
  decides;
- the isolation, number, and limits of parallel sessions, which the harness ADR decides
  ([NUC-base-is-fixed §3](NUC-base-is-fixed.md)).

## Latitude

A project may choose:

- the form of its backlog, files or the host's issues, from the
  [backlog entry](../../.agents/skills/propose-adr/concepts/backlog.md) of the catalogue;
- to plan in the issues of its host, in an ADR of its own (clause 2); the catalogue has no entry;
- how a claim is made among sessions that share neither a repository nor a remote, in its harness
  ADR, from the [harness entry](../../.agents/skills/propose-adr/concepts/harness.md) of the
  catalogue.

## Alternatives considered

- **Plan in the conversation.** The plan lives in a context window that is gone by the next
  session.
- **The host's issue tracker for every project.** It closes itself and carries assignment and
  sub-issues. An agent needs its interface and an account to read the plan. The plan is out of
  reach offline and of review with the code, and a project that moves host loses it.
- **The template's own rules for a plan in issues.** Clause 9 carried them until 2026-12-14, with
  branches in three skills. None of seven derived projects planned in issues. A project that does
  writes those rules in the ADR that chooses it (clause 2). It gives up what the tree gives:
  offline reading, review with the code, and a frontier sensor.
- **A long-lived document per feature under `docs/`.** Every later session reads it, true or not.
  Nobody deletes a document that no step of the process deletes.
- **A ticket marked done rather than deleted.** Closed work stays in front of every session that
  lists the directory. The history already keeps it.
- **A planning tool's own format, such as git-bug or Backlog.md.** One more tool in the
  environment. Plain Markdown files need none.
- **Tickets only, no spec.** Slices without the destination they serve: nothing says when the
  feature is done or which goal it meets.
- **A decision map while the way is unclear.** A map names the destination, with one decision
  ticket per question that can be stated now, resolved one per session. No project has needed one
  yet, and an artifact nobody needs is ceremony every reader pays for. It returns when one does.
- **Plan the whole effort upfront as tickets.** It slices what the first answer will change.
- **No limit on the size of a ticket, only one session.** A session cannot measure "one session"
  ahead. A diff above 400 lines may still fit one session, and its
  hand-off costs about five times the fresh tokens of one within it.
- **A limit that `nuc` checks.** It would hold the limit without a reader. It needs a release of
  `nuc`, while the review holds the limit as it holds the rest of the cut.
- **A process-owning framework or skills plugin.** It brings artifacts and a pipeline in one
  piece, in one vendor's format.
- **A change spec of its own for work on what exists.** One more artifact for the common case. The
  two questions, what changes and what stays, fit as a section of the feature spec.
- **The claim steps in this ADR, as before.** Every reader of a plan file paid for a page of push
  mechanics that only the dispatching session runs. The skill carries them; the ADR keeps the rule.
- **Findings in the conversation or an agent's memory.** Lost with the session, and read by one
  agent only.
- **The backlog as one file, or under `docs/plan/`.** One file conflicts on every merge of two
  branches that each add an entry. Under the plan, the frontier would read each entry as a ticket.

## Sources / Prior art

The shape follows Matt Pocock's skills — <https://github.com/mattpocock/skills>:

- *to-spec* — <https://www.aihero.dev/skills-to-spec>: the spec as a tracker issue, disposable
  once the work ships; here a file the work deletes.
- *to-tickets* —
  <https://github.com/mattpocock/skills/blob/main/skills/engineering/to-tickets/SKILL.md>:
  tracer-bullet vertical slices sized to one fresh context window, blocking edges, "what to
  build" from the user's side, no file paths because they go stale.
- *wayfinder* —
  <https://github.com/mattpocock/skills/blob/main/skills/engineering/wayfinder/SKILL.md>: the
  decision map under Alternatives.
- *Tracer bullets* — <https://www.aihero.dev/tracer-bullets>: why the first slice through new
  ground goes end to end.

Addy Osmani, *Agentic autonomy levels* — <https://addyosmani.com/blog/agentic-autonomy-levels/>:
the questions a ticket answers before it runs unattended, and its stopping condition. *Loop
engineering* — <https://addyosmani.com/blog/loop-engineering/>: why the stop is written on the
ticket rather than judged by the session that is stopping.

towncrier, *news fragments* — <https://towncrier.readthedocs.io/>: one file per entry, so that
parallel branches never conflict; the file form of the backlog borrows it.

## Consequences

- Positive: the slicing rule has a carrier. A session reads the plan instead of re-deriving it.
- Positive: in the tree, the plan is reviewed with the code, works offline, and moves with the
  repository. The history keeps every deleted file at no cost.
- Positive: the ticket answers whether it may run unattended and when it stops.
- Positive: what the system does today is written down before it is changed.
- Positive: a ticket of at most 400 lines keeps its review near one or two rounds.
- Negative: an effort costs more tickets, each with its claim, review, and hand-off.
- Negative: a feature costs a spec and its tickets before the first slice. The threshold is a
  judgement under the proportionality principle ([`AGENTS.md` §1](../../AGENTS.md#1-principles)).
- Negative: an effort whose questions cannot all be asked at once has no artifact of its own.
- Negative: a plan lands on `main` like any change, so a ticket is claimable only once merged.
- Negative: a ticket file whose deletion a branch forgot stays open until review notices.
- Negative: a project that plans in its tracker writes the rules of that plan in an ADR of its own
  (clause 2), and the skills carry no steps for it.
- Follow-ups: the decision map, once an effort too foggy to slice has been met; triage of findings
  beyond the decision whether each becomes a ticket.

## Enforcement

- `nuc sense plan-frontier` lists the open tickets as claimed, blocked, or on the frontier, with
  their *Mode* (clauses 3 and 4). It fails on a ticket without a *Blocked by* or a *Mode* section.
- `nuc sense backlog` lists the entries on `main` and on unmerged local branches, and fails
  nothing (clause 7).

**Not mechanically decidable:** the review holds whether:

- an effort needed a plan (clause 1);
- a ticket was cut within its limit of lines, or says why not (clause 3);
- the landing branch deleted the ticket file (clause 5);
- a finding went to the backlog (clause 6);
- an ADR that chooses the host's issues says what stands for each item of clause 2;
- an unattended ticket answers for each item (clause 10).
