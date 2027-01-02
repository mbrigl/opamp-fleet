# Ticket: The five successors, headed, restate the way of work, the tests and the release

## What to build

The tracer of the spec, the first ticket on its `feat/` branch. It creates the five successors as
proposed ADRs through `propose-adr`, one per repository of
DEV-libraries-packaged-before-published §2, each named `DEV-<repository>-carries-…` with a slug the
maintainer confirms before the first commit. Each is headed as `docs/adr/template.md` asks and has
its index row. The successor of `opamp-fleet` names the 38 ADRs of `scripts/adr-repositories.txt` in
its `Supersedes:` field and carries `Role: harness`; the other four supersede none and carry no
`Role:` field (DEV-records-split-by-repository §3 and §5).

It then restates eight ADRs of the way of work, the tests and the runtime, about 4,600 words: seven
the list names by hand, and DEV-programs-run-on-tokio-axum. The eighth the list names by hand,
OPS-releases-glibc-floor-installers, goes with the release in ticket 07:

- DEV-maintainer-decides-agents-implement, the harness role
- DEV-design-revisions-mostly-light
- DEV-local-gate-scopes-affected-crates
- DEV-ports-and-adapters
- DEV-programs-run-on-tokio-axum
- DEV-tests-nextest-sensor-chromium
- OPS-actions-pinned-to-commit-sha
- OPS-product-checks-in-ci-workflow

Each goes into every successor whose repository it binds, in its wording, cut to that repository:
a library repository has no Chromium and releases no program. The shape the tracer gives each
successor, its sections and how a clause names its old origin, is the one the tickets after it
copy.

The `Supersedes:` field makes the binding ADRs sensor list every path the successor of `opamp-fleet`
drops from the 38, some 800. They are expected: the other four successors take them up ticket by
ticket, and ticket 13 decides that none is left. The hand-offs of this ticket and those after it
name them as a count, not path by path.

It cannot be cut below 400 lines: the five headers belong together, since the tickets after it copy
their shape, and the eight ADRs bind every repository, so each stands in up to five successors.

## Acceptance criteria

- [ ] Given the five repositories of DEV-libraries-packaged-before-published §2, when the tracer
  lands, then five proposed ADRs stand under `docs/adr/`, one per repository, each with its index
  row, and their identifiers are the ones the maintainer confirmed.
- [ ] Given the successor of `opamp-fleet`, when its header is read, then `Supersedes:` names each
  of the 38 ADRs of the list and `Role:` reads `harness`; given the other four, then neither field
  stands.
- [ ] Given each clause of the eight ADRs, when the review reads the five successors, then it
  names each successor that carries the clause, or why none does, in a table of the hand-off.
- [ ] Given the successors, when `nuc check`, `nuc sense plain-rules` and the check of
  DEV-records-split-by-repository run, then all pass, each long sentence of an old ADR split
  without a change of meaning.
- [ ] Given each successor's *Applies to*, when it is read, then it names no crate of another
  repository, and the four but the successor of `opamp-fleet` name no path outside `crates/`: their
  way of work stands in prose.

## Read first

- Touches: the five new files under `docs/adr/`, `docs/adr/README.md`
- DEV-records-split-by-repository, whole; the spec, *Implementation decisions*.
- DEV-libraries-packaged-before-published §2; the map of today's crates in the header of
  `scripts/check-adr-repositories.sh`; the list `scripts/adr-repositories.txt`.
- The eight old ADRs, whole.
- NUC-base-is-fixed §3 for the role; NUC-adrs-are-named-by-category §1 and §4; the skill
  `propose-adr`, sections 3 and 4.

## Blocked by

- None (can start immediately)

## Mode

with the human: the identifiers are the maintainer's to confirm,
DEV-maintainer-decides-agents-implement lets nothing run unattended, and the shape the tracer sets
binds the twelve tickets after it.
