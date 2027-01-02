# DEV-records-split-by-repository: Each repository carries the ADRs and goals of its own crates, and five successors restate every ADR that binds several before the first move

- **Status:** 🟡 proposed
- **Date:** 2027-01-02
- **Deciders:** Markus Brigl
- **Applies to:** the record under `docs/adr/` and its index, every ADR in force that binds a path of more than one of the five repositories of DEV-libraries-packaged-before-published §2, `docs/SPECIFICATION.md`, the `Verifies:` markers of the crates that move, and the start of steps 4 and 5 of DEV-libraries-packaged-before-published §17

## Context

[DEV-libraries-packaged-before-published §2](DEV-libraries-packaged-before-published.md) places
the crates in five repositories. Its *Consequences* name a decision that steps 4 and 5 wait for:
which ADRs and which goals of the specification each repository carries. Without it, no ADR binds
in a new repository, since an agent there reads only that repository's record
([`AGENTS.md` §2](../../AGENTS.md#2-start-here)).

The record on 2027-01-02 holds 64 ADRs in force. By the crates their *Applies to* names:

- 18 are `NUC-` ADRs, which the template ships to every repository that takes it up.
- 11 bind crates of one future repository: 6 the highly available Server, 3 the Client, and 2
  this repository.
- 30 bind crates of two to five future repositories. Among them are
  [SEC-post-quantum-hybrid](SEC-post-quantum-hybrid.md),
  [SEC-client-secrets-kept-close](SEC-client-secrets-kept-close.md) and
  [PKG-signed-packages-and-delivery](PKG-signed-packages-and-delivery.md), which bind all five.
- 5 name no crate and bind the way of work of the whole repository:
  [DEV-design-revisions-mostly-light](DEV-design-revisions-mostly-light.md),
  [DEV-local-gate-scopes-affected-crates](DEV-local-gate-scopes-affected-crates.md),
  [DEV-maintainer-decides-agents-implement](DEV-maintainer-decides-agents-implement.md),
  [OPS-actions-pinned-to-commit-sha](OPS-actions-pinned-to-commit-sha.md) and
  [OPS-product-checks-in-ci-workflow](OPS-product-checks-in-ci-workflow.md).

The count by crate misses some.
[DEV-tests-nextest-sensor-chromium](DEV-tests-nextest-sensor-chromium.md) names only
`crates/fleet-server/`, yet its test runner binds every workspace.
[OPS-releases-glibc-floor-installers](OPS-releases-glibc-floor-installers.md) names only
`crates/fleet-tools/`, yet its workflow releases every program.

The forces:

- **Q-8.** The building blocks are libraries another project takes from the registry. A
  repository whose record binds only its own crates is what lets each be read alone.
- **An ADR is superseded whole**
  ([NUC-adrs-are-named-by-category §4](NUC-adrs-are-named-by-category.md)). An ADR that binds
  the Client and the Server cannot bind the Client in one repository and the Server in another.
  Two ADRs in force must not bind one path differently.
- **The gate reads the whole code only while it stands here.** A successor accepted in this
  repository is checked against every crate it binds, and a `nuc remap` moves every marker.
- **Markers cite identifiers.** A test that moves keeps its `Verifies:` marker. The marker must
  name an ADR and a goal that stand in the test's repository
  ([NUC-decisions-cite-tests §6](NUC-decisions-cite-tests.md)).
- **Each repository fills the required roles.** [NUC-base-is-fixed §3](NUC-base-is-fixed.md)
  asks each project for a harness ADR and a toolchain ADR. Here
  [DEV-maintainer-decides-agents-implement](DEV-maintainer-decides-agents-implement.md) and
  [DEV-libraries-packaged-before-published](DEV-libraries-packaged-before-published.md) fill them.

## Decision

We will restate each ADR that binds several repositories in five successors, one per repository,
before the first of steps 4 and 5.

Each repository then carries the ADRs and the goals of its own crates only.

1. **Each repository takes up the template.** Each of the five carries `AGENTS.md`, the `NUC-`
   ADRs of the template release it takes up, and `nuc gate`.
2. **An ADR of one repository moves with it.** An ADR in force whose every binding path stands in
   one repository moves with that repository's crates. It keeps its identifier and its text.
3. **Five successors restate every ADR that binds several repositories.**
   - Each successor decides, for one repository, all that the superseded ADRs decide for its
     paths.
   - Together they supersede every such ADR whole. No superseded ADR binds in a new repository.
   - An ADR binds several repositories when its *Applies to* names paths of more than one.
   - It binds several too when its *Decision* binds the way of work, the tests or the release of
     every workspace.
   - Each successor has an identifier of its own. On the acceptance, `nuc remap` moves the
     markers of each repository's files to its successor.
   - The five are written and accepted in this repository.
   - No ADR in force but the two of clause 4 binds paths of more than one repository after the
     acceptance.
4. **The split itself stays one record.**
   [DEV-libraries-packaged-before-published](DEV-libraries-packaged-before-published.md) and this
   ADR are not restated. They stand in `opamp-fleet` until step 9 of
   [DEV-libraries-packaged-before-published §17](DEV-libraries-packaged-before-published.md) is
   done.
5. **Each successor fills the required roles for its repository.** The successor of each repository
   but `opamp-fleet` names itself as its harness ADR and its toolchain ADR
   ([NUC-base-is-fixed §3](NUC-base-is-fixed.md)). In `opamp-fleet`, the toolchain role stays
   with [DEV-libraries-packaged-before-published](DEV-libraries-packaged-before-published.md) until
   step 9.
6. **Each repository has its own specification.**
   - Each repository carries a `docs/SPECIFICATION.md` with the goals and quality goals its crates
     serve.
   - A goal keeps its identifier, `G-n` or `Q-n`, in each specification it stands in. One goal may
     stand in several.
   - The specifications are the human's
     ([NUC-documents-are-fixed §2](NUC-documents-are-fixed.md)). Which goals each carries is
     decided when the human writes it, before the repository's step.
7. **Steps 4 and 5 wait for the five successors.** Neither starts before the five are accepted and
   the list of clause 8 is empty.
8. **A list names every ADR still to be restated.** The list stands beside the check that reads it.
   It starts with every ADR that clause 3 restates. An ADR leaves the list when the five
   successors supersede it.

**Out of scope:**

- the wording and the identifiers of the five successors;
- which goals each specification carries;
- the template release each new repository takes up;
- how the record of a new repository is numbered after its move, which a normalization there
  decides
  ([NUC-decisions-are-proposed-then-accepted §6](NUC-decisions-are-proposed-then-accepted.md));
- the ADRs of a new repository after its move.

## Latitude

None.

## Alternatives considered

- **A copy per repository under the old identifier.** Each repository would copy every ADR that
  binds one of its crates. The markers would need no move. But one identifier would mean five
  texts once any repository changes its copy, and each copy would bind paths its repository lacks.
- **One ADR per old ADR and repository.** Each of the 30 would be split into a successor per
  repository it binds, more than 60 files. The record would be finer, and far longer to review and
  accept. One successor per repository keeps the count at five.
- **One home, the other repositories cite it.** The ADRs would stay in `opamp-fleet`, and the other
  repositories would link a fixed version. The sensor of the binding ADRs reads only the
  repository's own record, so none would bind there.
- **A successor per move, the originals shrinking.** Before step 4, a successor for the Client
  would come, and each original would be superseded by a remainder without the Client's part.
  Step 5 would repeat it. Each original would be restated twice, and the remainders would stand
  for one step only.
- **Each successor written in its new repository.** The new repository would begin with the
  template and decide its successor first. Until then the originals would bind nothing there, and
  no gate would check the successor against the code it binds.
- **The workflow ADRs into the template.** What binds every repository alike would be reported to
  the template as a finding and come back as a `NUC-` ADR. A library repository needs no Chromium
  and no release of a program, so most of them would not be alike.
- **No decision.** The first move would carry no ADR that binds its crates, or all of them.

## Sources / Prior art

- The five repositories and the steps:
  [DEV-libraries-packaged-before-published §2 and §17](DEV-libraries-packaged-before-published.md).
- Superseding and citing:
  [NUC-adrs-are-named-by-category §4 and §6](NUC-adrs-are-named-by-category.md),
  [NUC-decisions-cite-tests §6](NUC-decisions-cite-tests.md), and the `normalize` skill, whose
  restatement the five successors follow.
- The required roles: [NUC-base-is-fixed §3](NUC-base-is-fixed.md).
- Michael Nygard, "Documenting Architecture Decisions" (2011): a record lives with the code it
  decides. The record of a repository that holds only some of the code holds only its decisions.

## Consequences

- Positive (Q-8): each repository can be read, checked and taken up alone. An agent in it reads
  only the decisions that bind its code.
- Positive: the gate checks each successor against the whole code while it still stands here.
- Negative: five long ADRs restate 35 or more before any move. Steps 4 and 5 wait for their review
  and acceptance.
- Negative: a decision that binds both ends, such as the post-quantum hybrid, stands in several
  repositories in several words. A later change has to touch each.
- Follow-ups:
  - The five successors. They also carry the successors
    [DEV-libraries-packaged-before-published](DEV-libraries-packaged-before-published.md) names in
    its *Consequences* for steps 4 and 5: of
    [OPS-releases-glibc-floor-installers §1](OPS-releases-glibc-floor-installers.md), of
    [OPS-operator-program-fleetctl §2](OPS-operator-program-fleetctl.md), and of
    [SRV-ha-server-own-crate §3](SRV-ha-server-own-crate.md).
  - The check of the *Enforcement* and its list.
  - The human's specification of each repository.

## Enforcement

A check, `scripts/check-adr-repositories.sh`, holds clauses 3 and 8. It comes in the ticket after
the acceptance, and `nuc gate` runs it. It reads, for each `crates/<name>` directory, the repository
of [DEV-libraries-packaged-before-published §2](DEV-libraries-packaged-before-published.md). It
fails:

- on an ADR in force whose *Applies to* names crates of more than one repository, where the list
  does not name it. A `NUC-` ADR and the two of clause 4 are exempt;
- on a name on the list that is no ADR in force;
- on a directory under `crates/` that no repository holds.

Its self-test cites this ADR with a `Verifies:` marker.

**Not mechanically decidable:** whether an ADR that names crates of one repository binds every
workspace (clause 3). Its *Decision* may bind the way of work, the tests or the release. The list
names each such ADR by hand, and the review of the five successors checks it. So do the wording of
the successors, and the goals each specification carries.
