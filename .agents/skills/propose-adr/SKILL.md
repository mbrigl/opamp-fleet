---
name: propose-adr
description: Develop and submit an Architecture Decision Record, with a catalogue of concepts to propose from. Use when a change is architecture-relevant, costly to reverse, constrains future choices, or would look like a mistake to a reader without this conversation, when it takes an early decision no ADR decides, such as the shape of the code, the environment, or the supply chain, or when the human asks for an ADR.
---

# Propose an ADR

The rules are
[NUC-decisions-are-proposed-then-accepted](../../../docs/adr/NUC-decisions-are-proposed-then-accepted.md),
[NUC-adrs-are-named-by-category](../../../docs/adr/NUC-adrs-are-named-by-category.md), and, for
the `Extends`, `Narrows`, and `Role` fields,
[NUC-base-is-fixed](../../../docs/adr/NUC-base-is-fixed.md); the mechanics of the record are in
[`docs/adr/README.md`](../../../docs/adr/README.md).

## 1. Calibrate

Decide with
[NUC-decisions-are-proposed-then-accepted §2](../../../docs/adr/NUC-decisions-are-proposed-then-accepted.md)
whether this needs an ADR at all. The rule's third case, what a reader without this conversation
would take for a mistake, is the deliberate deviation from the obvious path; record it, or the next
session "fixes" it. When no ADR is needed, say so and stop here.

## 2. Interrogate the request

Before writing a line of the record, ask the human, in rounds until the answers stop changing the
decision, at least:

- Which goal or quality goal of [`docs/SPECIFICATION.md`](../../../docs/SPECIFICATION.md) does
  this serve, by identifier (`G-n`, `Q-n`)?
- What did the human not say that the decision depends on?
- Which alternative has nobody mentioned yet?
- What happens if no decision is made?
- Does this bind future choices, or is it a *how* that needs no ADR?
- Would someone who lacks this conversation see the result and try to fix it?

Question the framing and your own draft. A draft written ahead of the answers is the first
alternative to reject.

When the catalogue has an entry for the decision, read it in
[`concepts/README.md`](concepts/README.md) before the first round. Put its candidates to the
human:

- the two or three whose *Fits when* matches the quality goals;
- what each one's *Does not fit* says about this project;
- the simplest form, as one of them.

Between candidates that fit equally, prefer the one whose rule a test or check can decide: what
a computational sensor holds needs no reviewer to remember it. The human chooses; a candidate
nobody chose is an alternative in the record.

## 3. Write the record

1. Copy [`docs/adr/template.md`](../../../docs/adr/template.md) to `<CAT>-<slug>.md` and head it
   `# <CAT>-<slug>: <title>`. The identifier is picked now and stays
   ([NUC-adrs-are-named-by-category §1](../../../docs/adr/NUC-adrs-are-named-by-category.md)).
   Complete the header and delete the instruction paragraph.
2. One decision per ADR: one "We will …" sentence. A second one is a second ADR, unless the
   decision is the interplay of an integration
   ([NUC-decisions-are-proposed-then-accepted §1](../../../docs/adr/NUC-decisions-are-proposed-then-accepted.md)).
3. **Alternatives:** every one the interrogation surfaced, each with why not. For a concept of
   the catalogue, its entry's sections carry over: *Fits when* and *Does not fit* into the
   Context, *Alternatives* and *Sources* as they stand, checked against this project, and *The
   rule a test decides* into the Enforcement.
4. **Sources:** what was consulted. A decision costly to reverse is researched first, external
   sources included, and nothing recalled is passed off as verified
   ([§4](../../../AGENTS.md#4-working-style)).
5. **Consequences:** weighed against the specification's quality goals. Follow-ups by topic,
   never by an identifier that does not exist yet.
6. **Enforcement:** the test that will cite this ADR with a `Verifies:` marker, or a paragraph
   starting `**Not mechanically decidable:**` with the reason
   ([NUC-decisions-cite-tests §4](../../../docs/adr/NUC-decisions-cite-tests.md)).
7. Add the index row in [`docs/adr/README.md`](../../../docs/adr/README.md), status and *Applies
   to* mirrored verbatim. For a supersession, name the old ADR in `Supersedes` and follow
   [`supersede.md`](supersede.md) beside the steps below.
8. Run `nuc check`. It fails a sentence of a proposed
   ADR that cites another ADR and holds the word proposed or accepted. Cite another ADR by its
   identifier alone
   ([NUC-adrs-are-named-by-category §6](../../../docs/adr/NUC-adrs-are-named-by-category.md)).

## 4. Submit

Run `nuc sense plain-rules` by itself and split
each long sentence it names in the ADR. `--require`, which `nuc gate` runs, fails on a long
sentence while the ADR is proposed; after the acceptance only a superseding ADR or a
normalization shortens it. Do the same after each revision of the ADR.

Commit on a branch and hand the ADR to the human as
[NUC-decisions-are-proposed-then-accepted §3](../../../docs/adr/NUC-decisions-are-proposed-then-accepted.md)
asks. What follows is
[NUC-decisions-are-proposed-then-accepted §4](../../../docs/adr/NUC-decisions-are-proposed-then-accepted.md).

An ADR may hold a list that only the review of its implementation completes, such as the
differences of a port from its script. Hand it to the human for acceptance once that review has
ended. Until then, each difference the review finds returns as a revision, not as a successor.
The human's review of the proposal still lets the code start.

## 5. The acceptance

For an ADR whose `Supersedes:` field names others, the acceptance moves the citations as
[`supersede.md` section 3](supersede.md#3-the-acceptance) says.
