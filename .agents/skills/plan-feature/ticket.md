# Ticket: <title>

<!-- Copy to docs/plan/<spec>/<NN>-<slug>.md, next to the spec it slices, if it has one. A
     vertical slice: a narrow but complete path through every layer the change touches, demoable
     or verifiable on its own, sized to one fresh agent session and to a diff of at most 400
     lines. Where it cannot be cut below, What to build says why. Claim it by creating the branch
     ticket/<spec>/<NN>-<slug> BEFORE any work, by the steps of the work-tickets skill, so
     parallel sessions skip it. The branch that lands it deletes this file. Its sections are the
     parts a ticket carries, as docs/adr/NUC-large-work-is-planned.md decides (clause 3). -->

## What to build

<!-- The end-to-end behaviour this ticket makes work, from the user's perspective, not a
     layer-by-layer implementation list. -->

## Acceptance criteria

<!-- Each one decidable by a test or a demo, written as Given / When / Then so the test can copy
     it: the state before, the trigger, the observable result. -->

- [ ] Given …, when …, then …
- [ ] Given …, when …, then …

## Read first

<!-- What the session that works this ticket loads before anything else. First the paths it will
     touch, which the session hands to nuc sense binding-adrs --compact --path for the
     ADRs that bind them, as the work-tickets skill says; then the glossary terms and conventions in
     play, the golden path it copies from, and the seam its tests go on, each by its section where
     a section is enough.
     Everything else it explores as needed (AGENTS.md [§4](../../../AGENTS.md#4-working-style)). -->

- Touches: `<path>`, `<path>`
-

## Blocked by

<!-- The tickets that must close before this one can start, by path under docs/plan/ as plain
     text, not as links, or "None (can start immediately)". A blocker is closed once its file is
     gone. -->

- None (can start immediately)

## Mode

<!-- "unattended" only under the conditions of
     [NUC-large-work-is-planned §10](../../../docs/adr/NUC-large-work-is-planned.md),
     each answered here, the stop included: the attempts, time, or criterion past which the
     session leaves its state here and hands off. Otherwise "with the human", and why. -->

with the human
