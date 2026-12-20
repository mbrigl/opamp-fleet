---
name: design-revision
description: Revisit the design of what recent work touched — its modules, the architecture overview, and the ADRs and criteria that bind them. Use when a feature spec's tickets have all merged, when scripts/check-all.sh reports the revision DUE, or when the human asks for a retro or an architecture review.
---

# Revise the design

The rule is [`AGENTS.md` §5](../../../AGENTS.md#5-quality-bar--definition-of-done); that a spec
closes only after this has run, and that it is due after a number of changes without a spec, is
decided in [NUC-design-is-revised](../../../docs/adr/NUC-design-is-revised.md). This skill runs
in a fresh session and states no rule of its own
([NUC-procedures-are-skills §3](../../../docs/adr/NUC-procedures-are-skills.md)).

## 1. Scope

Take the feature spec and its merged tickets: once only its `spec.md` is left, the tickets are the
files the history deleted from its directory (`git log --diff-filter=D -- docs/plan/<spec>/`).
The modules the commits those tickets landed touched are the scope; the rest of the tree is
context, not a target. One session, one spec.

Without a spec, when [`scripts/check-all.sh`](../../../scripts/check-all.sh) says the revision is
due, the scope is the directories it lists: the changes since the last revision. One session, one
count.

A spec's revision runs the sensor as it begins. Where it says the revision is due, that revision
takes the directories it lists too: moving the line resets the count, and changes no spec covered
would otherwise go unrevised. Where it says not yet due, the revision leaves the line as it reads.
Once the commit that deletes the spec's `spec.md` lands, the count leaves out the changes the
spec covers ([NUC-design-is-revised §4](../../../docs/adr/NUC-design-is-revised.md)). The sensor
reads them by the ticket files they delete, by the merges of the spec's ticket branches, and by
messages such as `ticket 03 of <spec>`. So the hand-off of that revision names the spec and its
tickets, not their commits: the rebuild before the merge into `main` rewrites those, and each
topic's message names the tickets it folds in that form
([`CONTRIBUTING.md`, step 7](../../../CONTRIBUTING.md#integration-branches)).

A revision without a spec reads the hand-offs of the spec revisions since the line. Each is the
pull request of a commit since the line that deletes a spec's `spec.md`
([NUC-design-is-revised §1](../../../docs/adr/NUC-design-is-revised.md)). It keeps the
directories the sensor lists as its scope. For a change the sensor still counts that names a spec
or ticket such a hand-off names, in its message or by the ticket file it deletes, it takes over
what that revision found and filed, and files none of it again.

## 2. Survey the modules

For each module touched, look for what a single change cannot see and a check does not:

- a concept spread over several files that belongs in one;
- logic written a second time;
- an interface that widened, one more parameter or one more flag, where a second function or a
  narrower one was due;
- a module with little behaviour behind its surface;
- a dependency that points the wrong way against the structural rule an ADR decided;
- a shape the code has grown into that no ADR decides, or one that the *Does not fit* of its
  entry in the catalogue of `propose-adr` describes.

Take one candidate at a time. Name with each:

- the ADR or convention it offends, or the name of the smell where none does;
- its evidence: a review finding, a commit that was red alone, a rework, or a cost of step 6.

A candidate without evidence goes into the hand-off, not into a ticket
([NUC-design-is-revised §3](../../../docs/adr/NUC-design-is-revised.md)).

## 3. Check the overview against the tree

Read [`docs/ARCHITECTURE.md`](../../../docs/ARCHITECTURE.md) with the tree open. A part it names
that no longer exists, a part that exists and it does not name, a flow that no longer runs as
described: each is a finding, because a stale overview is believed.

## 4. Read the record and the constitution against the system

Take the ADRs in force whose *Applies to* names a touched module:
[`scripts/sensor-binding-adrs.sh`](../../../scripts/sensor-binding-adrs.sh) `--sections`, with a
`--path` for each, prints their header, *Decision*, and *Enforcement*, and the *Applies to* written
in prose to match. Read in full, because the revision weighs their forces against the system:

- each ADR whose *Decision* the survey of step 2 or the system questions;
- each ADR whose *Context* names what the work touched.

One the system still bears out, its forces untouched, stands on those three parts. Decisions
that have grown into one, each ADR true on its own and the set said in one sentence, are a
candidate for one superseding ADR that consolidates them
([NUC-adrs-are-named-by-category §4](../../../docs/adr/NUC-adrs-are-named-by-category.md)).

Then the criteria of [`docs/SPECIFICATION.md`](../../../docs/SPECIFICATION.md) the feature spec
named as served; without a spec, the criteria a `Verifies:` marker cites from the directories
in scope. One whose text no longer says what the tests decide, one the work moved past: each is
a candidate for a specification change. The specification is the human's
([NUC-documents-are-fixed §2](../../../docs/adr/NUC-documents-are-fixed.md)): draft the change and
the accepted ADRs it would move; never land it.

## 5. Go through the mistakes

From the review findings and the history of the commits in scope, those the spec's
tickets landed or the counted changes, list what went wrong on the way. For each: could a
check have caught it? Then it becomes a check. Could a convention have prevented it?
Then it is an entry in [`docs/CONVENTIONS.md`](../../../docs/CONVENTIONS.md).

Then the reverse
([NUC-design-is-revised §7](../../../docs/adr/NUC-design-is-revised.md)): propose to drop at
least one rule, check, or skill step that prevented nothing since the last revision, or say why
none qualifies. One an ADR or a criterion cites stays
([NUC-decisions-cite-tests §2](../../../docs/adr/NUC-decisions-cite-tests.md)). The human
decides.

Then the rules added since the last revision:

- every rule written into [`AGENTS.md`](../../../AGENTS.md), the mechanics of
  [`CONTRIBUTING.md`](../../../CONTRIBUTING.md), or the
  [record's mechanics](../../../docs/adr/README.md#mechanics);
- every step written into a skill.

Read them from the diff of those files since the `Last design revision` line was dated, or from
all history while it reads `none yet`. A rule in prose is the fallback for what no check can decide
([`AGENTS.md` §5](../../../AGENTS.md#5-quality-bar--definition-of-done)), so each names the
mistake it prevents, or it is a candidate to drop. Each that stays is set against the older ones
beside it, and an older one it makes needless is a candidate too. One an ADR decides is dropped
only as that ADR may change
([NUC-decisions-are-proposed-then-accepted §6](../../../docs/adr/NUC-decisions-are-proposed-then-accepted.md)).
The hand-off of the revision lists what was added and what it proposes to drop, with the lines each
file gained and lost (`git diff --stat`).

## 6. What the work cost and what slowed it

Read what the work in scope cost. Four sources hold it:

- the `Measures:` line of each branch's hand-off commit, in the form of
  [`handoff.md`](../review/handoff.md): the seconds of the checks, the rounds of review, the
  repeats among them, and the tokens. A `feat/` branch's line sums its tickets';
- [`scripts/sensor-work-measures.sh`](../../../scripts/sensor-work-measures.sh): the hours from
  each branch's first commit to its merge, the rounds of review, their repeats, and the tokens,
  and how many merges carry no tokens; `--verbose` of the runner prints each;
- [`scripts/sensor-red-commits.sh`](../../../scripts/sensor-red-commits.sh): the commits that were
  red alone. It runs the checks once per commit, so it runs when the human asks;
- the times [`scripts/check-all.sh`](../../../scripts/check-all.sh) prints: each check's, the
  slowest, and the whole run's.

The tokens of one session, subagent, or call come from `nuc measure --breakdown` or the export of
[Measuring a session](../../../CONTRIBUTING.md#measuring-a-session), where the human asks.

Look for what cost much and gave little: a merge with several rounds of review, a branch open long,
a slow check that found nothing in scope, a commit red alone. Name the cause of each. A cause in
the project's own code, checks, or conventions is a candidate for a ticket of step 7. A cause in
what the template ships is a finding about the template. What the template ships is a section of
[`AGENTS.md`](../../../AGENTS.md), a `NUC-` ADR, a script, a skill, or another file the template
ships and the project carries unchanged. Keep the findings about the template apart from the
project's tickets
([NUC-template-learns-from-projects §1](../../../docs/adr/NUC-template-learns-from-projects.md)).
A backlog entry about the template, recorded by another session, is a source of a finding too.
In the template's own repository, such a cause is a candidate for a ticket of step 7, like any
other.

Read [`template-findings.md`](template-findings.md) for each finding about the template, and in
the template's own repository always.

## 7. File, do not fix

The conventions and the overview are corrected inline, as their documents ask. Everything else
is filed before the revision ends rather than implemented here, except the drafts of step 6,
which stay under `.scratch/`:

- a ticket per candidate the survey found with its evidence;
- a ticket per rule to drop;
- a ticket per check to write;
- a `proposed` ADR through `propose-adr` where a finding is a decision, a consolidating one
  included;
- a drafted specification change, as a ticket whose *Mode* is "with the human".

The tickets go into `docs/plan/revision-<YYYY-MM-DD>/`, in the shape of the `plan-feature`
skill's ticket template, without a spec. A second revision on one day numbers on in the same
directory.

List the backlog entries that touch the modules in scope as candidates for the human
([NUC-design-is-revised §3](../../../docs/adr/NUC-design-is-revised.md)). They come from
`scripts/check-all.sh --verbose` or the host's issues. A ticket made from one deletes the entry in
the same commit.

Where the revision took the count, move the `Last design revision` line of
[`docs/ARCHITECTURE.md`](../../../docs/ARCHITECTURE.md) to today's date. Where it reads today's
date already, add this revision's ordinal of the day after it, `(2)` for the second. Then delete
the `spec.md` of a spec in scope: it is closed.
