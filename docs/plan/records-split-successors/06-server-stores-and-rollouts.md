# Ticket: Restate the Server's stores, configuration and rollouts in the five successors

## What to build

The restatement of the Server's stores, configuration and rollouts in the five successors, on the
`feat/` branch of the spec. For each old ADR of the group, each clause goes into the successor of
every repository whose crates it binds, in its wording, cut to those crates, each long sentence
split without a change of meaning (the spec, *A restatement keeps the wording*). Each restated
clause names its origin, the old ADR and its clause. A clause that binds no crate of a repository is
not restated there. Each successor's *Applies to* gains the paths of its own crates the clauses
name. The old ADRs stay in force and on the list; only the acceptance changes them.

One clause changes its meaning, as the *Consequences* of DEV-libraries-packaged-before-published and
of DEV-records-split-by-repository ask before steps 4 and 5: SRV-ha-server-own-crate §3, whose two
Servers share one core, which no longer holds once the repositories part. The drafter proposes how
each successor restates it, and the maintainer decides the new meaning.

The group, about 7,000 words of *Decision*, more with the forces, the alternatives and the
enforcement:

- SRV-groups-ranked-stores-behind-ports (about 1,700 words)
- SRV-ha-server-own-crate (about 800 words)
- SRV-configuration-toml-and-environment (about 900 words)
- SRV-configurations-compose-one-map (about 700 words)
- SRV-deployments-and-pinned-rollouts (about 3,000 words)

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
- [ ] Given SRV-ha-server-own-crate §3, when the successors carry it, then they restate it as the
  maintainer decided, and the hand-off names it as the one change of meaning of the ticket.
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
