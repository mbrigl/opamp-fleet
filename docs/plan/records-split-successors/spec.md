# Spec: Five successors restate the ADRs that bind several repositories

## Problem

Steps 4 and 5 of DEV-libraries-packaged-before-published §17 move the Client and the highly
available Server into repositories of their own. An agent in a new repository reads only that
repository's record, so no decision would bind there. DEV-records-split-by-repository decides the
way out: five successors, one per repository, restate every ADR that binds several, and the steps
wait until the five are accepted together and the list of the ADRs still to be restated is empty.
That list holds 38 ADRs today, whose *Decision* sections hold about 119,000 words. No single
session drafts that, and no single review reads it.

## Solution

The maintainer reads the restatement in portions. Each portion takes a group of old ADRs by topic
and writes their parts into all five successors at once, so that one review compares the old
ADRs of the group with every place their rules now stand. Once every group is restated, one last
change accepts the five together: the successor of `opamp-fleet` supersedes the 38, each
`Verifies:` marker moves to the successor of its file's repository, and the list is empty. Steps 4
and 5 may then start.

## Existing behaviour

- The 38 ADRs on the list bind the code as they stand. Nothing they decide changes in meaning but
  three clauses: each successor restates a rule for its repository, it does not revise it. A rule
  that a restatement would change is a question for the maintainer, never a silent edit.
- The check of DEV-records-split-by-repository and its self-test pin the list: the check fails on
  an unlisted ADR that binds several repositories, and on a listed one that is no longer in force.
  It stays green on every ticket, since the old ADRs stay in force until the last one.
- The traceability check pins the markers: after the acceptance, a marker that still cites an old
  ADR fails (NUC-decisions-cite-tests §6). 385 files carry a marker today.
- The roles: DEV-maintainer-decides-agents-implement fills the harness role until the acceptance,
  and the successor of `opamp-fleet` takes it over then (DEV-records-split-by-repository §5).

## Goals served

- Q-8

## User stories

1. As the maintainer, I want each portion of the restatement small enough to read in one sitting,
   so that I can accept it knowing what it says.
2. As the maintainer, I want one review to set each old ADR beside every place its rules now
   stand, so that no rule is lost or doubled between two repositories.
3. As the maintainer, I want `main` to show no half-written successor beside the old ADRs, so that
   an agent on `main` reads one decision per question.
4. As an agent in the new Client repository, I want one ADR that holds every decision binding the
   Client's crates, so that the binding ADRs sensor of that repository names it.
5. As an agent in `opamp-fleet` after the moves, I want the successor of `opamp-fleet` to bind only
   this repository's crates and its way of work, so that it asks nothing of code it lacks.
6. As the maintainer, I want every marker to cite the successor that moves with its file, so that
   no test names an unknown ADR once its crate has moved.
7. As the maintainer, I want the way of work, the tests and the release restated for every
   repository that needs them, so that each new repository starts with its own harness and gate
   rules.

## Implementation decisions

- **The five successors.** Their identifiers follow the pattern `DEV-<repository>-carries-…`, all
  under DEV; the tracer proposes the exact slugs, and they stay once chosen
  (NUC-adrs-are-named-by-category §1). Each is headed as the template asks, with *Applies to*
  naming only its own repository's crates and the way of work of that repository.
- **Supersession.** Only the successor of `opamp-fleet` names the 38 in its `Supersedes:` field
  and carries `Role: harness`. The other four supersede none and carry no `Role:` field
  (DEV-records-split-by-repository §3 and §5).
- **The portions.** The tracer writes the five files and restates eight ADRs of the way of work, the
  tests and the runtime. Each further ticket restates a group of old ADRs by topic into all five. An
  old ADR stands in exactly one ticket. A clause of an old ADR that binds no crate of a repository
  is not restated there. Each ticket is larger than the usual bound of a ticket's diff, since a
  clause restated apart from its group would be reviewed apart from the rules it stands beside.
- **A restatement keeps the wording.** It carries each clause in the wording of the old ADR, cut to
  the crates of that repository, with the forces, the alternatives and the enforcement that bear on
  them. A sentence the plain-rules sensor names as long is split without a change of meaning, since
  a proposed ADR may hold none. It condenses nothing else: the maintainer chose portions over a
  shorter restatement. Each restated clause names its origin, the old ADR and its clause; where a
  rule binds both ends, each successor states its own side, and both name the same origin. The
  acceptance reads its map of clauses from these origins.
- **Three changes of meaning.** The *Consequences* of DEV-libraries-packaged-before-published, which
  DEV-records-split-by-repository carries over, ask for a successor of three clauses before steps 4
  and 5: the one workflow that releases every program, the tool built in the Client's build matrix,
  and the two Servers that share one core. The tickets of their groups propose how each successor
  restates them, and the maintainer decides the new meaning.
- **What the four name.** The four successors but that of `opamp-fleet` name their own repository's
  crates and nothing else of this repository; their way of work stands in prose, so that none binds
  a file that stays here.
- **The dropped paths.** From the tracer on, the binding ADRs sensor lists every path the successor
  of `opamp-fleet` drops from the 38, some 800. They are expected: the other four take them up, and
  the acceptance decides that none is left unbound.
- **Where the work grows.** The tickets grow on one `feat/` branch the maintainer names
  (NUC-main-only-via-pr §5), and `main` sees the five successors once, with the acceptance. The
  frontier of these tickets is read in a worktree of that branch, where the file of a landed ticket
  is gone, and each ticket branch starts from it: its claim makes the branch at the tip of the
  `feat/` branch, or at `main` and rebased onto the `feat/` branch before any work. The acceptance
  drafts a finding about the template on the frontier and the claim, since both read `main`
  (NUC-large-work-is-planned §4).
- **Who writes.** An agent drafts each portion, a fresh session reviews it against the old ADRs of
  its group, and the maintainer decides every open question.
- **The acceptance.** The last ticket flips the 38 to superseded by the successor of `opamp-fleet`,
  flips the five to accepted, and empties the list. It moves each marker to the successor of its
  file's repository with a one-off script outside the record that maps by the crate a file stands
  in; a file outside the crates counts as `opamp-fleet`'s (DEV-records-split-by-repository §3). It
  drafts a finding about the template for a move of citations that maps by path.

## Testing decisions

- No new test. The check of DEV-records-split-by-repository decides the list on every ticket; the
  traceability check decides the markers at the acceptance; `nuc check` decides the record's form.
- The review of each portion is the test that a rule is not lost: it reads each clause of the old
  ADRs of the group and names where each now stands, or why it stands nowhere.

## Out of scope

- The specification of each repository (DEV-records-split-by-repository §6): the maintainer's.
- The moves themselves, steps 4 and 5.
- The ADRs of the seven not on the list, which name the crates of one repository and move with it.
- The ADRs that fill the roles of each new repository at its move.
- A change of meaning to any rule but the three clauses above. Such a change is a supersession of
  its own, after this one.

## ADR impact

- Binding: DEV-records-split-by-repository, DEV-libraries-packaged-before-published,
  NUC-adrs-are-named-by-category, NUC-decisions-are-proposed-then-accepted,
  NUC-decisions-cite-tests, NUC-base-is-fixed, NUC-main-only-via-pr, and the 38 ADRs on the list,
  which each ticket restates.
- New ADRs: the five successors are the work itself, proposed through `propose-adr` ticket by
  ticket and accepted in the last. No further ADR is needed before the tracer.
