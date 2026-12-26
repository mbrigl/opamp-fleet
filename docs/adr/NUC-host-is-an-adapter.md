# NUC-host-is-an-adapter: The core of the template needs no host, and the host's files and calls are an adapter it can lose

- **Status:** 🟢 accepted
- **Date:** 2026-12-13
- **Deciders:** NUC maintainer
- **Applies to:** `.github/` and its scripts under `.github/scripts/`, the `[[check]]` tables of `nuc.toml` that run them, the rule `boundary/core`, and every script of the core: a project's `scripts/*.sh` and `scripts/lib/`, `.githooks/`, the scripts under `.agents/skills/`, and their library `.agents/lib/`

## Context

The template grew up on GitHub, and the host is wired into its core. CI has five jobs and a
second workflow, each with its own list of scripts. The check-list rule holds those lists, the
check runner, and the required checks of `CONTRIBUTING.md` in agreement. Three sensors call `gh`.
The documentation check and the action-references sensor read files only GitHub reads: the
workflows, the code owners file, and the issue templates. Nothing tells the core from the host,
so each change can tie them closer.

Spec `slim` moved the review and the hand-off into git. A team on GitLab or Forgejo still cannot
take up the template without carrying files and checks that do not apply to it.

GitHub reads its files only where it expects them: the workflows, the issue and pull request
templates, the code owners file, and Dependabot's configuration under `.github/`. An adapter
directory elsewhere could not hold them in place.

The protection of `main` on the remote is a setting of the host. No file of the core can enforce
it, and every large host offers it.

## Decision

We will keep the core of the template free of the host. The host's files and calls go in an
adapter, which a project on another host deletes.

1. **Core.** The core is a project's scripts under `scripts/`, the git hooks, the scripts of the
   skills, and their library. It needs git and bash, and no host or its CLI.
2. **Adapter.** A host's adapter is the directory the host reads its files from, its scripts in a
   `scripts/` directory of it. For GitHub, it is `.github/`, its scripts under `.github/scripts/`.
   A script that calls the host, or reads the host's files, belongs to the adapter.
3. **Declared checks.** Each self-test and check of the adapter is a `[[check]]` table of
   `nuc.toml` ([NUC-checks-run-by-nuc §2](NUC-checks-run-by-nuc.md)), and a project that deletes
   the adapter deletes its tables. A sensor of the adapter is one of the list `nuc` carries, or a
   script of the adapter that runs on instruction
   ([NUC-checks-run-by-nuc §5](NUC-checks-run-by-nuc.md)).
4. **One CI job.** The host's CI runs the checks in one job, by `nuc gate --ci` with the range of
   the pull request. A project sets its toolchain up as steps of that job, or makes the job a
   matrix. The required checks name that job, or its matrix entries. The step that runs
   `nuc gate --ci` has no `if:`, `continue-on-error:`, `shell:`, or `working-directory:` of its
   own, and its job has no `if:`, `continue-on-error:`, or `needs:`. A gate that is skipped, or
   that fails and still passes, decides nothing.
5. **Boundary.** A core script must not call the host's CLI or name the adapter's directory. The
   rule `boundary/core` holds this.
6. **Another host.** A project on another host deletes the GitHub adapter. It writes one CI file
   that installs `nuc` and holds the job of clause 4, and protects `main` with its host's
   setting. It needs no ADR of its own for that.

**Out of scope:**

- a second adapter in the template;
- the URL from which a project installs `nuc`;
- the link check's heading anchors, which follow GitHub's rule.

## Latitude

A project may add an adapter for its host in the directory that host reads, its checks as
`[[check]]` tables, and may keep or drop the GitHub adapter beside it.

## Alternatives considered

- **An `adapters/github/` directory, copied into `.github/` at setup.** The template's own
  repository would need both copies and a check that keeps them equal.
- **Only declaring the boundary in the overview.** Without a check, it erodes with the next change.
- **Jobs by group, each calling the runner with a group.** It keeps CI parallel, but the groups
  must still agree with the required checks.
- **A host field in `nuc.toml` that names the adapter's scripts.** It needs a parser in bash for
  what a directory says by being there. `nuc` now reads `nuc.toml`, and its `[[check]]` tables
  name the adapter's scripts.
- **An adapter runner that `scripts/check-all.sh` calls as one step.** Two layers of runners for
  what one loop over a directory does.

## Sources / Prior art

- The spec `host-adapter` of 2026-12-13, which plans this ADR as the tracer bullet's decision.
- GitHub's documentation on where it reads workflows, issue and pull request templates, and code
  owners: under `.github/` of the default branch. This is recalled, not verified for this ADR.
- Ports and adapters (hexagonal architecture): the core speaks to the outside only through
  adapters it does not depend on.

## Consequences

- Positive: a check is one `run` line or one `[[check]]` table, not a line in three lists.
  A team on another host takes up every gate but the protection of `main`. The core says nothing
  an agent on another host has to skip.
- Negative / trade-offs: one CI job runs longer than five jobs side by side. A matrix runs every
  template check once per entry. Merges older than the hand-off commit lose their description
  fields in the core sensors.
- Follow-ups: the tickets of spec `host-adapter`; the normalization, which ships with it.

## Enforcement

The rule `boundary/core` decides clause 5. The rules `github/check-lists` and `checks/declared`
hold clause 4. `.github/scripts/test-setup.sh` holds clause 6 on `TEMPLATE-SETUP.md`, and it cites
this ADR.

**Not mechanically decidable:** the review holds these judgements:

- that the core, `.agents/lib/` among it, needs neither the adapter nor `gh`, since
  `boundary/core` does not read `.agents/lib/` (clauses 1, 5, and 6);
- whether each self-test and check of the adapter is a `[[check]]` table (clause 3);
- that a script belongs to the adapter when it serves the host though it names neither `gh` nor
  `.github/` (clause 2);
- whether the CI job builds, tests, or lints by its own commands beside `nuc gate --ci` (clause 4).
