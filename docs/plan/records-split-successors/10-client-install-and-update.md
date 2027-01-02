# Ticket: Restate the Client's installation, layout and self-update in the five successors

## What to build

The restatement of the Client's installation, layout and self-update in the five successors, on the
`feat/` branch of the spec. For each old ADR of the group, each clause goes into the successor of
every repository whose crates it binds, in its wording, cut to those crates, each long sentence
split without a change of meaning (the spec, *A restatement keeps the wording*). Each restated
clause names its origin, the old ADR and its clause. A clause that binds no crate of a repository is
not restated there. Each successor's *Applies to* gains the paths of its own crates the clauses
name. The old ADRs stay in force and on the list; only the acceptance changes them.

The group, about 11,200 words of *Decision*, more with the forces, the alternatives and the
enforcement:

- CLT-installed-service-and-layout (about 4,400 words)
- CLT-install-uninstall-scripts (about 2,300 words)
- CLT-self-update-one-lifecycle (about 4,500 words)

It cannot be cut below 400 lines: the maintainer chose portions by group of old ADRs over a shorter
restatement, and a clause restated apart from its group would be reviewed apart from the rules it
stands beside.

## Acceptance criteria

- [ ] Given each clause of each old ADR of the group, when the review reads the five successors,
  then it names each successor that carries the clause, or why none does, in a table of the
  hand-off, and none is missing.
- [ ] Given a clause that binds the crates of two repositories, when both successors carry it, then
  each states only its own side, and both name the old clause as their origin.
- [ ] Given the table of the hand-off, when the review finds a restated clause whose meaning differs
  from its origin, then the hand-off names it as a question to the maintainer, and the successor
  carries the old meaning until the maintainer decides.
- [ ] Given the successors after the change, when `nuc check`, `nuc sense plain-rules` and the check
  of DEV-records-split-by-repository run, then all pass.
- [ ] Given each successor's *Applies to*, when it is read, then it names no crate of another
  repository, and the four but the successor of `opamp-fleet` name no path outside `crates/`.

## Read first

- Touches: the five successor files under `docs/adr/` and their index rows in `docs/adr/README.md`
- The old ADRs of the group, whole.
- DEV-records-split-by-repository §3, and DEV-libraries-packaged-before-published §2 for the crate
  of each repository; the map of today's crates stands in the header of
  `scripts/check-adr-repositories.sh`.
- The spec, *Implementation decisions*, and the shape ticket 01 gave the successors.
- The skill `propose-adr`, section 4, for each revision of a proposed ADR.

## Blocked by

- docs/plan/records-split-successors/01-tracer-way-of-work.md

## Mode

with the human: DEV-maintainer-decides-agents-implement lets nothing run unattended, and every
question of meaning in a restatement is the maintainer's. The ticket stops after the third round
of review and hands the maintainer the choice of a split.
