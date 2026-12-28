# NUC-handoff-has-five-sections: The hand-off carries five sections, and a field stands only where it has content

- **Status:** 🟢 accepted
- **Date:** 2026-12-23
- **Deciders:** NUC maintainer
- **Applies to:** every hand-off commit, `.agents/skills/review/handoff.md`, `.agents/skills/review/after-review.md`, `nuc branch ready`, and `nuc sense release-notes`

## Context

[NUC-main-only-via-pr §8](NUC-main-only-via-pr.md) makes the hand-off a commit with an empty diff
at the head of a branch. It decides the trailers, the one `Measures:` line, and the light review.
The rest of the form stands only in the template `handoff.md` of the `review` skill. That
template asks for six sections and eighteen fields. Every field is due on every change, and a
field without content reads "none".

The hand-offs of the derived projects show what the fields carry. The 81 hand-off commits of
hivevm/brood, mbrigl/imedge, and mbrigl/opamp-fleet from 2026-11-25 to 2026-12-23 were read
field by field:

- Summary, Review, Unsure, and Could not confirm carry content in 88 to 100 % of the hand-offs.
- Tests, Tests changed, and Implements carry content in 64 to 72 %.
- Checks carries content in every hand-off, and nearly the same line each time. The hooks and CI
  prove that result already.
- Demo, ADRs reviewed at, Specification, Disagreed, A derived project acts on, and Glossary carry
  content in 6 to 31 %. The rest read "none".
- Five hand-offs counted their review's findings without naming them. Their rounds cannot be
  traced to a cause.

A field that reads "none" costs the implementer a line and the reviewer a check, and it hides the
fields that carry content. The rules on what a field holds stand already elsewhere: in
[`AGENTS.md` §1](../../AGENTS.md#1-principles) and
[`AGENTS.md` §5](../../AGENTS.md#5-quality-bar--definition-of-done), in
[NUC-main-only-via-pr §8](NUC-main-only-via-pr.md), and in
[NUC-documents-are-fixed §2](NUC-documents-are-fixed.md). This ADR repeats none of them.

`nuc branch ready` checks the trailers and the form of the `Measures:` line. It checks no section.
A session writes the `Measures:` line by hand from the output of `nuc gate` and of `nuc measure`.
`nuc sense release-notes` reports each hand-off without the field *A derived project acts on*.
Since template release v0.15.0 removed `scripts/`, a check of the hand-off stands only in `nuc`.

## Decision

We will hand off a branch with five sections, each field in them due only where it has content.

1. **Sections.** The message of a hand-off commit must carry the sections `Summary`, `Related`,
   `Tests`, `Doubts`, and `Review`, in this order, each under a `## ` heading.
2. **Fields.** Every hand-off must carry these fields:
   - the summary of what the change does and why;
   - the ticket or the request it answers, and the ADR it implements or none;
   - the tests that decide it, and the `Measures:` line;
   - the doubts, or none;
   - who reviewed, and each finding by name.

   Any other field of the form in the `review` skill stands only where it has content.
3. **Check.** `nuc branch ready` must refuse a hand-off at the head of a branch that lacks one of
   the five headings or breaks their order.

**Out of scope:**

- what a field holds, which the rules named in the Context decide;
- the trailers, the form of the `Measures:` line, and the light review:
  [NUC-main-only-via-pr §8](NUC-main-only-via-pr.md);
- the description of a pull request;
- which rules apply only to the template repository.

## Latitude

A project may add fields within a section, and sections after `Review`. Neither needs an ADR.

## Alternatives considered

- **Keep the eighteen fields.** A reader finds each answer in the same place. Six fields read
  "none" in most hand-offs, and the reviewer reads each of them.
- **Free text with no sections.** It is the shortest to write. No check can find the review's
  findings or the doubts, and the reviewer of
  [`AGENTS.md` §5](../../AGENTS.md#5-quality-bar--definition-of-done) needs the doubts by name.
- **Correct [NUC-main-only-via-pr §8](NUC-main-only-via-pr.md) in place.** It needs no new file.
  The clause already holds the trailers, the `Measures:` line, and the light review. The form of
  the message is a decision of its own.
- **State in this ADR what each field holds.** A reader finds the whole form in one place. Half of
  it would restate rules that stand elsewhere, and two texts of one rule drift apart.
- **A script of the `review` skill writes the `Measures:` line.** No session copies figures by
  hand. The tokens come from one command already, and the seconds stand at the end of the check
  run, so the script would join two figures. It would bring a script and its self-test to the
  template. Where the line is to be written by a tool, `nuc measure` of `nuc-tools` is the place.
- **The `Measures:` line as a git trailer.** Git reads trailers natively. Every reader of the line
  would have to read both forms, for the merges already on `main`. Among those readers are
  `nuc sense work-measures` and `nuc branch ready`.
- **A check declared in `nuc.toml`.** It would work before `nuc` carries clause 3. It adds a script
  and its self-test to the template for a check of a hand-off that `nuc branch ready` reads already.
- **The field *A derived project acts on* due only in the template repository.** It keeps the
  release-notes sensor complete. It takes ahead the decision on how a rule applies only to the
  template, which is still open.
- **Drop the field *A derived project acts on*.** Release notes would come from the descriptions
  of the pull requests. The sensor that gathers them would need another source on the host.

## Sources / Prior art

- The 81 hand-off commits named in the Context, read with
  `git log --grep='^Reviewed-tree:' --format=%B` in each of the three repositories. Four
  subagents classified each review finding and the content of each field. The tables lie outside
  the tree.

## Consequences

- Positive: a hand-off shrinks from eighteen fields that are always due to the few of clause 2.
- Positive: `nuc branch ready` refuses a hand-off that lost its doubts or its review, which only
  the reviewer caught before.
- Negative: an old hand-off and a new one differ in their headings. A reader of the history meets
  both forms.
- Negative: the release-notes sensor reports more hand-offs without the field *A derived project
  acts on*. The human reads each such report as "none" or as a gap.
- Negative: clause 3 waits for the release of `nuc` that carries it, planned as 0.16.0. A project
  whose `minimum` names an earlier release gets no check of the sections.
- Follow-ups: `nuc sense release-notes` may read a missing field as "none" where its
  branch changes no path a derived project takes up. `nuc measure` prints the whole `Measures:`
  line, so no session joins its figures by hand. The `review` skill names `nuc branch ready` as
  the readiness step.

## Enforcement

`nuc branch ready` is to hold clause 3 from the release of `nuc` that hivevm/nuc-tools#240 plans as
0.16.0. The tests of `nuc-tools` run it on fixture hand-offs and cite this ADR.

**Not mechanically decidable:** the review holds clause 2, whether each due field has its content.
