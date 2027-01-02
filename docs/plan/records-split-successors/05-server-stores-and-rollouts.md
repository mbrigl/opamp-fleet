# Ticket: Restate the Server's stores, configuration and rollouts in the five successors

## What to build

The restatement of the Server's stores, configuration and rollouts in the five successors. For each
old ADR of the group, each clause goes into the successor of every repository whose crates it binds,
in its wording, cut to those crates (the spec, *A restatement keeps the wording*). A clause that
binds no crate of a repository is not restated there. Each successor's *Applies to* gains the paths
of its own crates the clauses name. The old ADRs stay in force and on the list; only the acceptance
changes them.

The group, 14,600 words of *Decision*:

- SRV-instances-share-one-database (about 7,500 words)
- SRV-groups-ranked-stores-behind-ports (about 1,700 words)
- SRV-ha-server-own-crate (about 800 words)
- SRV-configuration-toml-and-environment (about 900 words)
- SRV-configurations-compose-one-map (about 700 words)
- SRV-deployments-and-pinned-rollouts (about 3,000 words)

## Acceptance criteria

- [ ] Given each clause of each old ADR of the group, when the review reads the five successors,
  then it names each successor that carries the clause, or why none does, in a table of the
  hand-off, and none is missing.
- [ ] Given a clause that binds the crates of two repositories, when both successors carry it,
  then each states only its own side, and both name the old clause as their origin.
- [ ] Given a restatement that would change what a clause decides, when the drafter sees it, then
  the hand-off asks the maintainer, and the successor carries the old meaning.
- [ ] Given the successors after the change, when `nuc check` and `nuc sense plain-rules` run,
  then both pass for them, and the check of DEV-records-split-by-repository stays green.
- [ ] Given each successor's *Applies to*, when it is read, then it names no crate of another
  repository.

## Read first

- Touches: the five successor files under `docs/adr/` and their index rows in `docs/adr/README.md`
- The old ADRs of the group, whole.
- DEV-records-split-by-repository §3, and DEV-libraries-packaged-before-published §2 for the crate
  of each repository; the map of today's crates stands in the header of
  `scripts/check-adr-repositories.sh`.
- The spec, *Implementation decisions*.
- The skill `propose-adr`, section 4, for each revision of a proposed ADR.

## Blocked by

- docs/plan/records-split-successors/01-tracer-way-of-work.md

## Mode

with the human: DEV-maintainer-decides-agents-implement lets nothing run unattended, and every
question of meaning in a restatement is the maintainer's. The ticket stops after the third round
of review and hands the maintainer the choice of a split.
