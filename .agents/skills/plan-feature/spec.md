# Spec: <title>

<!-- Copy to docs/plan/<spec>/spec.md. The destination of a piece of work larger than one agent
     session, written from the user's side; its tickets lie next to it in the same directory. It
     is disposable: the design revision deletes it once its tickets have merged, and whatever has
     to last moves into docs/SPECIFICATION.md, an ADR, docs/ARCHITECTURE.md, docs/GLOSSARY.md, or
     docs/CONVENTIONS.md first. No file paths or code; they go stale. How it is written is the
     plan-feature skill under .agents/skills/. Its sections are the parts a spec carries, as
     docs/adr/NUC-large-work-is-planned.md decides (clause 3). -->

## Problem

<!-- The problem the user faces, from the user's perspective. -->

## Solution

<!-- What the user can do once this is done, from the user's perspective. -->

## Existing behaviour

<!-- What the system does today that this changes, what must stay as it is, and which tests pin
     it. Where none does, the first ticket writes them (AGENTS.md
     [§5](../../../AGENTS.md#5-quality-bar--definition-of-done)). How existing data and callers get
     from the old behaviour to the new. A spec that removes a check weighs one removal at the end
     against a removal staged ticket by ticket, and states its choice. "Greenfield, nothing exists
     yet" is an answer. -->

## Goals served

<!-- The criteria of docs/SPECIFICATION.md this work meets or advances, by identifier: G-n, Q-n.
     A change that serves none of them is a change the specification does not ask for; say so. -->

- G-

## User stories

<!-- Numbered and extensive: "As an <actor>, I want <capability>, so that <benefit>". -->

1. As a …, I want …, so that …

## Implementation decisions

<!-- Modules touched and the interfaces that change, schema and contract changes, clarifications
     from the human, in the project vocabulary, without file paths or code snippets. Any decision
     that is architecture-relevant is an ADR, not a bullet here
     ([NUC-decisions-are-proposed-then-accepted §1](../../../docs/adr/NUC-decisions-are-proposed-then-accepted.md)).
     -->

-

## Testing decisions

<!-- The seams the change is tested at: existing seams preferred, the highest one possible, as
     few as possible. The prior art in the codebase the new tests copy. -->

-

## Out of scope

<!-- What this work deliberately leaves out, so a ticket cannot drift into it. -->

-

## ADR impact

<!-- Which ADRs bind this work (by identifier, `NUC-` ones included, as
     scripts/sensor-binding-adrs.sh --sections --path lists them), and whether it needs a new
     `proposed` ADR before implementation starts
     ([NUC-decisions-are-proposed-then-accepted §2](../../../docs/adr/NUC-decisions-are-proposed-then-accepted.md)).
     "None" is an answer; write why. -->
