# Ticket: Accept the five successors together, move the markers, empty the list

## What to build

The acceptance of the spec, on the maintainer's instruction once tickets 01 to 12 are on its `feat/`
branch. The five successors flip to accepted. The 38 ADRs of the list flip to superseded by the
successor of `opamp-fleet` (NUC-adrs-are-named-by-category §4), their index rows move to the table
of superseded ADRs, and the list `scripts/adr-repositories.txt` is left with its comments only.

Each `Verifies:` marker and each citation outside `docs/adr/` that names one of the 38 moves to the
successor of its file's repository: the repository of the crate directory it stands in, and
`opamp-fleet` for a file outside `crates/` (DEV-records-split-by-repository §3). `nuc remap` maps
one old identifier to one successor, so a one-off script under `.scratch/` maps by path, and `nuc
remap` moves the rest. A citation of a clause moves to the clause of the successor that carries it.
The map of clauses is read from the origin each restated clause names in the successors, not from
the hand-offs, which the rebuild of the `feat/` branch folds.

The move follows `.agents/skills/propose-adr/supersede.md`, section 3, whole: the map, the move, the
width, the comparison, and the citations left. Its steps 2 to 5 apply to the moves of the one-off
script as to those of `nuc remap`.

The ticket drafts, under `.scratch/`, two findings about the template
(NUC-template-learns-from-projects §1): a `nuc remap` that maps by path, and the frontier and the
claim of tickets that grow on a `feat/` branch, which NUC-large-work-is-planned §4 reads on `main`
only.

It cannot be cut below 400 lines: the flips and the moves are one acceptance, since a marker that
cites a superseded ADR fails the traceability check in the same change
(NUC-decisions-cite-tests §6).

## Acceptance criteria

- [ ] Given the five successors, when the acceptance lands, then each reads accepted, and each of
  the 38 reads `⚪ superseded by` the successor of `opamp-fleet`.
- [ ] Given a marker in `crates/fleet-agent/` that cited one of the 38, when the move has run, then
  it cites the successor of `opamp-fleet-client`; given one in `crates/fleet-server/` or
  `crates/fleet-server-ha/`, the successor of `opamp-fleet-server-ha`; given one under a `hivevm-`
  crate, the successor of its library repository; given one outside `crates/`, the successor of
  `opamp-fleet`.
- [ ] Given a marker that cites a clause the successor of its file's repository does not carry, when
  the move meets it, then the hand-off lists it for the maintainer, and the marker is not moved to
  another repository's successor.
- [ ] Given each path the successor of `opamp-fleet` drops from one of the 38, when the acceptance
  is read, then it stands in the *Applies to* of another successor, or the hand-off names why it
  binds nothing.
- [ ] Given the comparison loop of section 3, step 4, of `supersede.md`, when it runs over the
  changed files, then no marker line lost an identifier, and each marker stands on one line.
- [ ] Given a sentence that names one of the 38 as history, when the move has run, then it names the
  old ADR again with the successor beside it, as step 2 of that section says.
- [ ] Given the record after the change, when `nuc gate` runs, then it passes: no citation fails
  `docs/adr-refs` with the reason `inactive`, the traceability check finds no marker that cites a
  superseded ADR, and the check of DEV-records-split-by-repository reads an empty list.
- [ ] Given a citation of one of the 38 in `docs/SPECIFICATION.md` or in a proposed ADR, when the
  move meets it, then the hand-off names it, and the maintainer moves those of the specification in
  the same acceptance.
- [ ] Given DEV-maintainer-decides-agents-implement superseded, when the roles are read, then the
  successor of `opamp-fleet` is the one accepted ADR with `Role: harness`.

## Read first

- Touches: `docs/adr/`, `docs/adr/README.md`, `scripts/adr-repositories.txt`, every file that
  cites one of the 38, a script and a map under `.scratch/`
- The skill `propose-adr` and its `supersede.md`, section 3, whole.
- DEV-records-split-by-repository §3, §5, §7 and §8.
- The five successors, for the origin each restated clause names.

## Blocked by

- docs/plan/records-split-successors/02-libraries-and-protocol.md
- docs/plan/records-split-successors/03-tls-and-post-quantum.md
- docs/plan/records-split-successors/04-admission-and-enrolment.md
- docs/plan/records-split-successors/05-server-ha-instances.md
- docs/plan/records-split-successors/06-server-stores-and-rollouts.md
- docs/plan/records-split-successors/07-audit-and-release.md
- docs/plan/records-split-successors/08-packages.md
- docs/plan/records-split-successors/09-service-accounts.md
- docs/plan/records-split-successors/10-client-install-and-update.md
- docs/plan/records-split-successors/11-client-modes-and-plugins.md
- docs/plan/records-split-successors/12-measures-and-operator-tool.md

## Mode

with the human: the acceptance is the maintainer's instruction
(NUC-decisions-are-proposed-then-accepted), and DEV-maintainer-decides-agents-implement lets
nothing run unattended.
