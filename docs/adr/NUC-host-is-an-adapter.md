# NUC-host-is-an-adapter: The core of the template needs no host, and the host's files and calls are an adapter it can lose

- **Status:** 🟢 accepted
- **Date:** 2026-12-13
- **Deciders:** NUC maintainer
- **Applies to:** `.github/`, the host directory `scripts/host/` and each subdirectory of it, `scripts/check-all.sh` where it runs a host directory, the boundary check, and every script of the core: `scripts/*.sh`, `scripts/lib/`, `.githooks/`, and the scripts under `.agents/skills/`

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

1. **Core.** The core is the scripts and their library, the git hooks, and the scripts of the
   skills. It needs git and bash, and no host or its CLI.
2. **Adapter.** A host's adapter is the directory the host reads its files from and a
   subdirectory of `scripts/host/` named after the host. For GitHub, they are `.github/` and
   `scripts/host/github/`. A script that calls the host, or reads the host's files, belongs to the
   adapter.
3. **Discovery.** `scripts/check-all.sh` runs each self-test and check of every subdirectory of
   `scripts/host/`, and each sensor there whose header does not say it runs on instruction. It
   names no host.
4. **One CI job.** The host's CI runs the list of `scripts/check-all.sh` in one job, with the range
   of the pull request, by `nuc gate --ci` or by the runner itself. A project sets its toolchain
   up as steps of that job, or makes the job a matrix. The required checks name that job, or its
   matrix entries. The step that runs the list has no `if:`, `continue-on-error:`, `shell:`, or
   `working-directory:` of its own, and its job has no `if:`, `continue-on-error:`, or `needs:`. A
   gate that is skipped, or that fails and still passes, decides nothing.
5. **Boundary.** A core script must not call the host's CLI or name the adapter's directory. The
   boundary check holds this under its own key.
6. **Another host.** A project on another host deletes the GitHub adapter. It writes one CI file
   that installs `nuc` and holds the job of clause 4, and protects `main` with its host's
   setting. It needs no ADR of its own for that.

**Out of scope:**

- a second adapter in the template;
- the URL from which a project installs `nuc`;
- the link check's heading anchors, which follow GitHub's rule.

## Latitude

A project may add an adapter for its host under `scripts/host/<host>/`, and may keep or drop the
GitHub adapter beside it.

## Alternatives considered

- **An `adapters/github/` directory, copied into `.github/` at setup.** The template's own
  repository would need both copies and a check that keeps them equal.
- **Only declaring the boundary in the overview.** Without a check, it erodes with the next change.
- **Jobs by group, each calling the runner with a group.** It keeps CI parallel, but the groups
  must still agree with the required checks.
- **A host field in `nuc.toml` that names the adapter's scripts.** It needs a parser in bash for
  what a directory says by being there.
- **An adapter runner that `scripts/check-all.sh` calls as one step.** Two layers of runners for
  what one loop over a directory does.

## Sources / Prior art

- The spec `host-adapter` of 2026-12-13, which plans this ADR as the tracer bullet's decision.
- GitHub's documentation on where it reads workflows, issue and pull request templates, and code
  owners: under `.github/` of the default branch. This is recalled, not verified for this ADR.
- Ports and adapters (hexagonal architecture): the core speaks to the outside only through
  adapters it does not depend on.

## Consequences

- Positive: a check is one `run` line or one file in a host directory, not a line in three lists.
  A team on another host takes up every gate but the protection of `main`. The core says nothing
  an agent on another host has to skip.
- Negative / trade-offs: one CI job runs longer than five jobs side by side. A matrix runs every
  template check once per entry. Merges older than the hand-off commit lose their description
  fields in the core sensors.
- Follow-ups: the tickets of spec `host-adapter`; the normalization, which ships with it.

## Enforcement

The boundary check decides clause 5. `scripts/test-check-all.sh` holds clause 3 on a
fixture host directory. The rule `github/check-lists` of the check in `scripts/host/github/` holds
clause 4. `scripts/test-template-setup.sh` runs the core green without the adapter and without
`gh` (clauses 1 and 6). Their self-tests cite this ADR.

**Not mechanically decidable:** the review holds two judgements:

- that a script belongs to the adapter when it serves the host though it names neither `gh` nor
  `.github/` (clause 2);
- whether the CI job builds, tests, or lints by its own commands beside the list (clause 4).
