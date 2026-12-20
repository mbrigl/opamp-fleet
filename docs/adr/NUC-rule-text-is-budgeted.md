# NUC-rule-text-is-budgeted: The template's rule text changes size only with its recorded baseline, and a clause a check decides states only its intent

- **Status:** 🟢 accepted
- **Date:** 2026-12-13
- **Deciders:** NUC maintainer
- **Applies to:** `AGENTS.md`, `.agents/skills/`, the Decision and Enforcement of every `NUC-` ADR, `scripts/check-budget.sh` and its baseline `scripts/budget.txt`, and every clause a check decides

## Context

An agent reads the rule text before it works: `AGENTS.md`, the skills it follows, and the Decision
and Enforcement of the ADRs that bind it. From v0.11.0 to v0.13.0 the skills grew from 15,094 to
17,327 words. `AGENTS.md` reached 2,349 words, and the `NUC-` Decision and Enforcement sections
8,442. A model follows a long instruction set less reliably than a short one, and every word costs
context in every session.

Nothing held the size. Each finding added a rule, and a design revision rarely removed one. The
plain-rules sensor bounds a sentence, not a text.

Much of the growth restated a check. A rule stood in an ADR, in a skill, and in the check that
decides it. Each edge case the check learned was written into the prose too, and the prose then
churned with the check: the field loop of the `review` skill changed four times on 2026-12-11.

The growth happens in the template. A derived project must not change `AGENTS.md` or the `NUC-`
ADRs, which [NUC-base-is-fixed §2](NUC-base-is-fixed.md) pins by their blobs, and a take-up replaces
the skills of the template.

## Decision

We will hold the size of the template's rule text with a ratchet, and keep a checked rule's cases
in its check.

1. **Ratchet.** The words of `AGENTS.md`, of each skill, and of each `NUC-` ADR's Decision and
   Enforcement must keep the counts that `scripts/budget.txt` records.
   `scripts/check-budget.sh` holds this under the keys `budget/`. Its table
   `scripts/fixtures/check-budget.txt` holds the cases, a derived project's among them.
2. **Baseline.** `scripts/budget.txt` belongs to the template, and a take-up replaces it.
3. **Raising.** A change that raises a line must name each raised line in its hand-off. Only the
   human's merge accepts it. A change that lowers a count lowers its line in the same change.
4. **Intent in prose.** Where a check decides a clause of a `NUC-` ADR or a rule of `AGENTS.md`,
   the clause states the intent and names the check and its key. The check's table holds the
   cases, and no prose restates them. New and corrected clauses follow this at once. Other clauses
   follow it when a normalization restates them.

**Out of scope:**

- the size of a derived project's own ADRs, skills, and conventions;
- the length of a sentence, which the plain-rules sensor bounds;
- the Context, Alternatives, and Consequences of an ADR, which a session reads only when it
  questions the decision.

## Latitude

None. A derived project counts nothing of its own under this ADR, and needs no ADR to leave its
own text uncounted.

## Alternatives considered

- **Fixed caps,** such as 800 words for `AGENTS.md` and 80 lines a skill. The tree fails them
  today, so the check would stay red until a normalization. A ratchet holds today's size and
  locks in each cut.
- **A sensor that only reports.** The counts would stand in a long output, and growth would pass
  as it does now.
- **Counting only `SKILL.md`.** A skill's other files, such as the catalogue of `propose-adr`, are
  read on demand too. Leaving them out invites moving text there.
- **Counting tokens instead of words.** Tokens depend on the model's tokenizer, which the
  template does not fix. A word is the same bytes everywhere, as `scripts/check-budget.sh` defines
  it.
- **Counting words by `wc -w`.** Its count moves with the locale, the version of coreutils, and the
  implementation. One text then passed in the Dev Container and failed in CI.
- **Counting a derived project's own ADRs.** An accepted project ADR never changes but by a
  successor. A ratchet there would only ask a baseline line of each new ADR.
- **Two ADRs, one for the ratchet and one for intent in prose.** Both serve one end, a short rule
  text, and intent in prose is how a change stays under the ratchet.

## Sources / Prior art

- The measures above: `wc -w` over the tags v0.11.0 and v0.13.0 of this repository.
- The spec `slim` of 2026-12-13, which plans this ADR as its tracer bullet.
- Ratchets as a migration device for lint debt, such as baseline files of static analysers that
  fail on new findings only.
- Studies of instruction following report that adherence falls as the number of instructions
  rises. This is recalled, not verified for this ADR.

## Consequences

- Positive: rule text grows only by a decision a human sees in the diff. A cut is recorded and
  cannot be eaten up unseen. Prose stops churning with each edge case of a check.
- Negative / trade-offs: every change to counted text also changes a line of `scripts/budget.txt`.
  A count of words does not see whether a rule became clearer.
- Follow-ups: shortening the existing clauses by the normalization; whether a derived project
  wants a budget of its own.

## Enforcement

`scripts/test-check-budget.sh` cites this ADR. Its table `scripts/fixtures/check-budget.txt`
decides clause 1. The check stands in the three lists of
[NUC-checks-are-bash §5](NUC-checks-are-bash.md).

**Not mechanically decidable:** the review holds clause 2, that a project keeps the file of its
release. It holds clause 3, that a hand-off names each raised line. It also holds clause 4, since
no script tells an intent from a restated case.
