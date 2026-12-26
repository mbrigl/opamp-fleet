# DEV-design-revisions-mostly-light: A design revision files only what prevents a product defect, and every fourth goes deep

- **Status:** 🟢 accepted
- **Date:** 2026-12-26
- **Deciders:** Markus Brigl
- **Applies to:** every design revision of this project, the tickets and backlog entries it files, the `Last deep design revision` line of `docs/ARCHITECTURE.md`, and the backlog entry `docs/backlog/process-candidates-of-light-revisions.md`
- **Supersedes:** [DEV-design-revision-light-by-default](DEV-design-revision-light-by-default.md)
- **Narrows:** NUC-design-is-revised §3

## Context

**Why this successor.** Template release v0.16.0 changes the meaning of
[NUC-design-is-revised §3](NUC-design-is-revised.md), the clause this decision narrows: a commit
that was red alone is no longer evidence for a finding about the shape of the code. A project ADR
that cites a clause changed in meaning is superseded, not moved
([NUC-decisions-are-proposed-then-accepted §6](NUC-decisions-are-proposed-then-accepted.md)).
This ADR restates DEV-design-revision-light-by-default against the clause as it reads now. It
changes nothing else it decided, since no clause of it relied on the evidence that left.

[NUC-design-is-revised §3](NUC-design-is-revised.md) has a revision file every finding that
names its evidence, and the `design-revision` skill also audits every rule added since the last
revision. In this project the revision of 2026-12-02 filed ten tickets. Seven of them changed
checks, conventions, or CI, and two changed the Server's code. Working them took about six
hours of sessions. Each ticket paid a fresh session, a review, a full run of the checks, and a
CI run on three platforms. A new check then met work it had not seen before: 178 missing markers
in one ticket, and a sleep without its reason in another.

The human found that cost out of proportion to what the work changed in the product. A check
that prevents a defect earns its cost. A check that tidies the record can wait and be weighed
with others of its kind.

The template lets a project narrow a `NUC-` clause by an ADR of its own
([NUC-base-is-fixed §1](NUC-base-is-fixed.md)). It does not let the project edit the clause.

## Decision

We will run a design revision light by default and every fourth revision at full depth. A light
revision files a ticket only for a finding that prevents a defect of the product.

1. **Light revision.** A revision is light unless clause 3 makes it deep.
   - It files a ticket, or proposes an ADR, only for a finding that prevents a defect of the
     product. Such a finding names its evidence as
     [NUC-design-is-revised §3](NUC-design-is-revised.md) asks. A defect of the product is a
     behaviour of the Server, the Client, the Gateway, or the `hivevm-opamp` crate.
   - A finding about a check, a convention, a script, CI, or the record goes as one line into the
     backlog entry `docs/backlog/process-candidates-of-light-revisions.md`, with its evidence.
   - It skips the audit of the rules added since the last revision.
   - It still corrects the overview and the conventions inline, lists the stale backlog entries,
     and moves the `Last design revision` line.
2. **Deep revision.** A deep revision runs as the `design-revision` skill describes, in full.
   - It takes up the backlog entry of clause 1 and files a ticket for each line the human keeps.
     The lines it files or the human drops leave the entry.
   - It moves the `Last deep design revision` line of `docs/ARCHITECTURE.md` to its date.
3. **When a revision is deep.** A revision is deep when the human asks for one, or when three
   revisions have moved the `Last design revision` line since the `Last deep design revision`
   line was last moved. `git log -L` of the two lines decides it.

**Out of scope:** the count after which a revision comes due, which stays on the line of
[NUC-design-is-revised §4](NUC-design-is-revised.md). A spec's revision is out of scope too: it
follows the same rule as one the count makes due.

## Latitude

None.

## Alternatives considered

- **Keep every revision deep.** Its cost is measured above, and the human rejected it.
- **Raise the count from 50 to 100 changes.** Halves the number of revisions but keeps each at
  full depth, so a defect of the product waits twice as long to be seen.
- **Drop the audit of rules alone.** Saves the audit, but the tickets about checks and
  conventions, most of the cost, stay.
- **A cap on tickets per revision.** A number does not say which finding matters; the line
  between product and process does.
- **Fork the template to edit the clause.** Out of proportion for a narrowing the base allows.

## Sources / Prior art

- The revision of 2026-12-02 and its tickets under `docs/plan/revision-2026-12-02/`, worked in
  one pull request.
- [NUC-design-is-revised](NUC-design-is-revised.md) and the `design-revision` skill.

## Consequences

- Positive: a light revision files a handful of tickets, each about the product. Process work
  waits in one place and is weighed together.
- Negative: a check that would have caught a defect early may wait up to three revisions. A
  finding about a check is judged a process candidate unless it names a product defect.
- Follow-ups: a finding about the template's process may be worth a template finding; the
  revision drafts it as the skill says, deep or light.

## Enforcement

**Not mechanically decidable:** whether a finding prevents a defect of the product is a
judgement. The session that revises makes it, and so does the human who reads its hand-off. The
review of the revision's pull request checks that a light revision filed no ticket about process.
It also checks that a deep one ran when clause 3 asked for it.
