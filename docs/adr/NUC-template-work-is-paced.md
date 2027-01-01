# NUC-template-work-is-paced: A project takes up only the patches it needs, normalizes once per minor of the template, and revises after 150 changes

- **Status:** 🟢 accepted
- **Date:** 2026-12-23
- **Deciders:** NUC maintainer
- **Applies to:** the take-up of a release in a derived project, every normalization, and the `Last design revision` line of `docs/ARCHITECTURE.md`

## Context

[NUC-releases-are-semver-tags](NUC-releases-are-semver-tags.md) assumes that releases are rare.
From 2026-12-11 to 2026-12-23 the template cut twelve, from v0.12.2 to v0.14.5. The work around
the template now costs about as much as the product.

hivevm/brood, mbrigl/imedge, and mbrigl/opamp-fleet were read from 2026-11-19 to 2026-12-23:

- 40 to 50 % of their commits touch only the template's files, ADRs, tickets, or the backlog.
  opamp-fleet stood at 26 % before it took up the template.
- There were 10 take-ups of the template or of `nuc`. One moved 143 files, and one moved 10 900
  lines.
- opamp-fleet normalized its record 11 times, up to 32 000 lines in one pull request. brood
  normalized 3 times.
- Each project merged 13 to 22 pull requests of design revisions and their tickets. A revision's
  hand-off took 5.3 review rounds on average, against 3.8 for the product. One took 23 rounds.
- None of the 28 fixes that reached `main` concerned a defect that a template rule would have
  caught. The fresh-context review and each project's own CI caught what mattered.

The revisions do bring product work. Their frequency is the cost, not their existence.

Clause 1 set how often the template cuts a minor or a major. It binds only the template's own
repository. Template release v0.19.0 removed it, and its number stays unused. It lives on in
`OPS-template-pace-suspended-until-asked` of hivevm/nuc-tools, which governs the template.

## Decision

We will pace the take-ups and normalizations by the template's minors, and the revisions by a
count of changes.

<!-- Clause 1 was removed, and its number stays unused. -->
2. **Take-up.** A derived project takes up a patch only when the patch fixes a check or a hook
   that refuses its work, or a security defect. The next minor carries every patch before it.
3. **Normalization.** A repository normalizes its record at most once per minor of the template.
   A derived project does so only after it has taken up that minor.
4. **Revision.** The number of changes after which a revision comes due ships as 150. A spec
   still closes with a revision of its own.

**Out of scope:**

- what a release carries, which [NUC-releases-are-semver-tags](NUC-releases-are-semver-tags.md)
  decides, and how often the template cuts one, which binds only the template's own repository;
- that a normalization runs only on a human's instruction, which
  [NUC-decisions-are-proposed-then-accepted §8](NUC-decisions-are-proposed-then-accepted.md)
  decides;
- what a revision does, which [NUC-design-is-revised](NUC-design-is-revised.md) decides;
- the rounds of a review: [NUC-changes-take-three-lanes](NUC-changes-take-three-lanes.md).

## Latitude

A project may choose:

- to skip a minor, and to take up a later one instead;
- its own number of changes on the line of the overview.

Neither choice needs an ADR.

## Alternatives considered

- **A minor at most once a month.** It halves the take-ups again. A fix that a project needs, and
  that is no broken check, waits up to a month.
- **Releases stay free, and projects take up only minors.** The template keeps its pace, and each
  project picks its moment. The projects drift apart, and the template's review reads every
  release anyway.
- **A release train with fixed dates.** A date would cut a release with nothing in it, and a
  release made to meet a date.
- **Every release taken up.** The template stays the same everywhere. It costs a take-up each time
  the template moves, which is what the Context measures.
- **A take-up only with the next revision.** One branch would carry both. The costliest branches
  in the Context gathered several topics, and that is what the round limit stops.
- **A normalization only when the budget is exceeded.** It ties the record to a word count. A
  normalization also removes ADRs that were superseded, and the budget does not see them.
- **A normalization left free.** It costs what opamp-fleet's 11 normalizations cost.
- **A revision only for a spec of three or more tickets.** It saves the revision of a small spec.
  Its changes then wait for the count, and the closing of a spec loses its one fixed moment.
- **The number of changes left at 50.** It set off the revisions the Context counts. A round
  limit alone would cap a revision's branch, not the number of revisions.

## Sources / Prior art

- The histories of the three projects named in the Context, read on `main`. Each commit was sorted
  by the paths it touches. The fix pull requests and the hand-off commits were read in full. The
  tables lie outside the tree.
- No external source was consulted. The decision is cheap to reverse: it sets three numbers and
  one condition.

## Consequences

- Positive: a project takes up a patch only where it needs it, and each minor carries the patches
  before it.
- Positive: a normalization of a project meets a stable base and runs once for each base.
- Positive: a project runs about a third as many revisions by count, each over more changes.
- Negative: a fix that is no broken check and no security defect waits for the next minor.
- Negative: a revision reads more changes at once, and drift waits longer for it.
- Negative: superseded ADRs stay in the record until the next minor.
- Follow-ups: the number 50 of [NUC-design-is-revised §4](NUC-design-is-revised.md) and of the
  `Last design revision` line of `docs/ARCHITECTURE.md` change to 150. The latitude of
  [NUC-releases-are-semver-tags](NUC-releases-are-semver-tags.md) to take up any release is
  narrowed for patches. The `normalize` skill names clause 3 as its precondition.

## Enforcement

**Not mechanically decidable:** clauses 2 and 3 bind acts of the human: a take-up and an
instruction to normalize. No check sees their reason. Clause 4 sets a number that the project may
change on its line, so the sensor must not hold it.
