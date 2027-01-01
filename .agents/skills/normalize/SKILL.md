---
name: normalize
description: Restate the specification and rewrite the ADRs in force as a new series, dead ADRs deleted and references moved by a map. Use only on a human's instruction to normalize, consolidate, or renumber the record, or when an existing project takes up this template or a template release.
---

# Normalize the project

The rule is
[NUC-decisions-are-proposed-then-accepted §8](../../../docs/adr/NUC-decisions-are-proposed-then-accepted.md),
with
[NUC-decisions-are-proposed-then-accepted §3](../../../docs/adr/NUC-decisions-are-proposed-then-accepted.md)
and [NUC-documents-are-fixed §2](../../../docs/adr/NUC-documents-are-fixed.md).

## 1. Entry point and inputs

Run in a fresh session. Name the entry point with the human:

- **A normalization** of this project's own record, the template's included. The inputs are the
  specification, the ADRs in force, and the superseded and rejected ones that explain them.
- **An adoption:** an existing project takes up the template. Copy the template's files into the
  tree first, without overwriting a file of the project; a file both have is merged by hand. Then
  walk step 1 of `TEMPLATE-SETUP.md`, which comes with the copy, for the identity. The inputs
  add the project's existing record, wherever and in whatever form it lives, its documents, and
  the decisions its code shows and no record holds.
- **A template release:** a derived project takes up a later release. A take-up is no
  normalization: walk [section 7](#7-take-up-a-template-release) instead of the sections between.

An adoption or a template release brings the template's git hooks and its repository settings
with its files:

- **Before the copy,** a local `main` with commits the remote's lacks moves them to a `feat/`
  branch: the hooks keep `main` to what `origin/main` has
  ([NUC-main-only-via-pr §4](../../../docs/adr/NUC-main-only-via-pr.md)).
- **Once the files are in,** every clone enables the hooks with the merge settings they rely on, as
  [Git hooks](../../../CONTRIBUTING.md#git-hooks) in the contributing guide says; a Dev Container
  rebuilt from the new configuration does it on every start.
- **Before the take-up reaches `main`,** a maintainer walks
  [Repository settings](../../../CONTRIBUTING.md#repository-settings) against the host's
  repository. For an adoption, the maintainer walks all of it. For a release, the maintainer walks
  what changed in the template's section between the two tags, such as the merge method or a
  required check.
  `nuc sense repo-settings`,
  run on instruction
  ([NUC-checks-run-by-nuc §5](../../../docs/adr/NUC-checks-run-by-nuc.md)), reports what differs
  once the new contributing guide is in.
  A ruleset that still requires a check the workflow no longer runs blocks the merge; one that
  lacks a new check lets the merge through while that check fails.

Confirm the start condition of
[NUC-decisions-are-proposed-then-accepted §8](../../../docs/adr/NUC-decisions-are-proposed-then-accepted.md)
before anything is written, and that of
[NUC-template-work-is-paced §3](../../../docs/adr/NUC-template-work-is-paced.md): one
normalization per minor of the template, in a derived project after it took up that minor.
Report the inventory to the human: the ADRs in force, the dead ones and their final successors,
the criteria, and, for an adoption, each decision found outside a record with where it was found.

## 2. The specification

1. Restate the specification with the human, one section at a time in the order of the file,
   each drafted, shown, and written once confirmed. What no longer holds goes, criteria are
   sharpened, and `G-n` and `Q-n` run from 1 in the order listed.
2. Write the criteria map, one line `OLD NEW` per identifier, `-` for a criterion that goes.
   `nuc remap` moves a criterion only in Markdown and on a marker line. Before applying the
   map, list the other citations with `git grep -nwE '<old identifiers>' -- ':!*.md'`, and note
   each that a fixture does not explain.
3. Apply the map with `nuc remap <map file>`, the map outside the tree or under `.scratch/`, one
   line `OLD NEW` per identifier, `OLD§n NEW§m` per clause, and `#` before a comment. Rewrite by
   hand what it lists as left, and the citations noted in the step before.
4. Name every accepted ADR whose basis the change moves, and why. The human judges that list.
5. Run `nuc gate`, commit on the normalization's
   branch, `chore/normalize`, and hand the commit to the human with the map. The commit carries
   the map in its body, under a line that reads `ADR map:` alone, as in
   [section 6](#6-review-and-hand-off). The supersessions and the record follow on the same branch
   once the human has confirmed it.

## 3. The supersessions

Each ADR the new specification invalidates is superseded through
[`propose-adr`](../propose-adr/SKILL.md), each in commits of ADRs only, before the record
is restated. These are the only decisions that change. The record step begins once the human
has decided each: accepted, with the ADRs it supersedes flipped to superseded, or rejected.

## 4. The cut

Propose the new record to the human before writing it, as a table: identifier, title, the old
ADRs it restates, and the group it belongs to. An ADR restated alone keeps its identifier; a merged
or split one takes a new identifier. Group it by category, as the index does. Point out
every merge and every split, and every old ADR that maps to none. For example:

| Identifier | Title | Restates | Group |
|---|---|---|---|
| `SEC-host-socket-closed` | The host's socket stays out of reach | `SEC-host-socket-closed` | SEC |
| `OPS-one-build-entry` | One script builds, tests, and lints | `OPS-make-builds`, `OPS-lint-in-ci` | OPS |
| — | — | `API-rest-v1`, no successor | — |

The second row is a merge; the third is an old ADR that maps to none. Write nothing until the
human has agreed the cut.

## 5. The record

1. For each new ADR, start from [`docs/adr/template.md`](../../../docs/adr/template.md) and
   restate the decisions of its old ADRs against the specification that landed in step 2.
   Every clause of every old ADR is carried into one new ADR, in today's words. Context,
   alternatives, sources, and consequences are rewritten to the state of today. What a
   superseded or rejected ADR chose, and why it did not stand, becomes an alternative of the new
   ADR that governs its topic. In the header, `Deciders` names all of theirs, `Date` is the latest
   of theirs, and there is no `Supersedes` field; the status is theirs
   ([NUC-decisions-are-proposed-then-accepted §8](../../../docs/adr/NUC-decisions-are-proposed-then-accepted.md)).
2. Write the clause table for the hand-off: each clause of each old ADR, in its own words
   shortened to a line, with the new ADR and the section that carry it.
3. Delete the old files, and rewrite both tables of the index.
4. Write the ADR map, one line per old identifier, `OLD NEW`: a dead ADR maps to its final
   successor, or to `-` where it has none, and a split names each successor. A successor that is
   itself mapped is refused, so a map has no chain. Check it with `nuc remap --check`, apply
   it with `nuc remap`, and rewrite by hand what it lists as left; `--check` then reports nothing.
   Split a line the move pushed past the width and compare the counts as steps 3 and 4 of
   [`propose-adr`, the acceptance](../propose-adr/supersede.md#3-the-acceptance) say.
   Under `--check`, exit 1 means a move or a refusal:
   - A move prints its line on stdout.
   - A refusal prints nothing on stdout and its reason on stderr.
   - A reference left follows `remap: references left to rewrite by hand:` on stderr, even when
     exit 1 reports a move.
5. Make the tests cite the new identifiers where `nuc remap` did not reach, and update
   [`docs/ARCHITECTURE.md`](../../../docs/ARCHITECTURE.md) where the cut changed what it cites.
6. Run `nuc gate`.

## 6. Review and hand-off

Hand the change to the [`review`](../review/SKILL.md) skill with the old record at the base
commit, the map, and the clause table. The reviewer walks the table and reads each clause against
the new ADR that carries it. It reports any decision that moved and any clause the table misses.
Commit with the map in the commit body, under a line that reads `ADR map:` alone. By that line a
check of the record's history tells a normalization's commit from one that changes the text of an
accepted ADR. A commit older than the normalization keeps the identifiers it cites. Hand the
branch to the human with both maps, the cut, the clause table, and the review in its hand-off.
One pull request lands the branch
([NUC-main-only-via-pr §4](../../../docs/adr/NUC-main-only-via-pr.md)).

## 7. Take up a template release

A derived project takes up a later release in the steps of
[NUC-releases-are-semver-tags §6](../../../docs/adr/NUC-releases-are-semver-tags.md). The project's
own ADRs stay as they are; no inherited ADR is merged into its record. Work on a branch of its own.

1. **Inputs.** Name with the human the tag the `Template release` line of
   [`README.md`](../../../README.md) names and the tag to take up. Read the release notes of every
   release between the two. Keep for step 6 each map of a re-cut a note carries
   (`OPS-template-cuts-its-releases §3` of hivevm/nuc-tools).
   A project on a release before `v0.9.0` still has numbered ADRs. It first takes up a `v0.9`
   release with the copy of this skill that release ships, which migrates the record once.
2. **The base.** Fetch the new tag into a namespace of its own, never into `refs/tags/`:
   `git fetch --no-tags <template> refs/tags/<tag>:refs/template/<tag>`. A template tag under
   `refs/tags/` collides with the project's own release of the same name. It also travels with
   `git push --tags`, and a command that resolves a tag by name then reads the template's commit.
   Replace the `NUC-` files under `docs/adr/`, `AGENTS.md`, and the blob list
   ([NUC-base-is-fixed §2](../../../docs/adr/NUC-base-is-fixed.md)) with those
   at the new tag, for example by
   `git checkout refs/template/<tag> -- 'docs/adr/NUC-*' AGENTS.md docs/adr/NUC.blobs`. Delete a
   `NUC-` file the new tag no longer has. Change none of them beyond the copy; a project narrows a
   rule in an ADR of its own ([NUC-base-is-fixed §1](../../../docs/adr/NUC-base-is-fixed.md)).
3. **The other files.** Take up each other file the notes name from `refs/template/<tag>`. Where
   the project changed the file too, merge the two in the way the project chose. The git hooks and
   the repository settings follow as [section 1](#1-entry-point-and-inputs) says.
4. **The release line.** Move the `Template release` line to the new tag in the same change
   ([NUC-releases-are-semver-tags §5](../../../docs/adr/NUC-releases-are-semver-tags.md)).
5. **The new `nuc`.** Where the new `nuc.toml` raises the `minimum`, the running container keeps
   the old `nuc`. Leave a hand-off note under `.scratch/` for the next session, then rebuild the
   Dev Container. Its Feature installs the `nuc` of the lock that step 3 took up, and its start
   command sets the git settings again.
6. **The checks.** Run `nuc gate` and fix the
   project's own files until it passes. Where a map from step 1 moves a clause the project cites,
   write the map under `.scratch/` and move the citations with `nuc remap <map file>`, in accepted
   ADRs too
   ([NUC-decisions-are-proposed-then-accepted §6](../../../docs/adr/NUC-decisions-are-proposed-then-accepted.md)).
   Rewrite by hand what it lists as left. A new home whose file the tree lacks, such as an `OPS-`
   ADR, is cited as `OPS-<slug> §n of hivevm/nuc-tools`
   (`API-adr-refs-reads-qualified-homes` of hivevm/nuc-tools).
   Split a line the move pushed past the width and compare the counts as steps 3 and 4 of
   [`propose-adr`, the acceptance](../propose-adr/supersede.md#3-the-acceptance) say.
   The commit that moves them carries the map under a line that reads `ADR map:` alone, as in
   [section 6](#6-review-and-hand-off).
   `nuc sense review-binding` passes such a commit, and one that changes no ADR text but the
   base's (`API-review-binding-passes-take-ups` of hivevm/nuc-tools).
   Where the cited clause changed its meaning, hand the ADR to the human for a supersession instead.
7. **Hand-off.** Hand the branch to the human with the two tags and, for a re-cut, the citations
   that moved. One pull request lands it
   ([NUC-main-only-via-pr §4](../../../docs/adr/NUC-main-only-via-pr.md)).
