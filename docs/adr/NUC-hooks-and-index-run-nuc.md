# NUC-hooks-and-index-run-nuc: The four git hooks are the reference shims of `nuc`, pinned by their blobs, the ADR index merges by `nuc` as its driver, and without `nuc` the hooks only warn and guard `main`

- **Status:** 🟢 accepted
- **Date:** 2026-12-28
- **Deciders:** NUC maintainer
- **Applies to:** the git hooks under `.githooks/` and the blob list beside them, `nuc.toml`, the installation of `nuc` in `.devcontainer/` and in the CI job that runs a hook (`.github/workflows/checks.yml` on GitHub), the merge driver of the ADR index in `.gitattributes`, in `.devcontainer/devcontainer.json`, and in the section *Git hooks* of `CONTRIBUTING.md`, the rules `hooks/pin` and `hooks/toml`, and the rules `devcontainer/nuc` and `devcontainer/git-settings`

## Context

Before the template's earlier ADR on the hooks, the template shipped its git hooks as bash
scripts under `.githooks/`, and every derived project carried a copy. A fix to a hook reached a
project only when it took up a template release and merged the copy by hand. A hook runs before
any check can say which bash it found, so the template's earlier ADR on the checks, which
[NUC-checks-run-by-nuc](NUC-checks-run-by-nuc.md) superseded, held each hook to bash 3.2, the one
macOS ships.

`nuc`, the binary of `hivevm/nuc-tools`, ports the hooks of the template: `nuc hook <name>`
decides as the bash hook of the release a tree carries. `nuc-tools` releases reference shims in
POSIX sh that hand each hook to it. Every refusal of a shim's own ends in a key
`[<rule>:<reason>]`. `nuc` reads `nuc.toml`, which names the minimum `nuc` a tree requires and
the rules it turns on; a `nuc` older than the minimum refuses. The Feature
`ghcr.io/hivevm/features/nuc` installs `nuc` in a Dev Container, and the Action of `nuc-tools`
installs it in CI. Both verify the binary against the checksums of its release.

A derived project could not switch alone. `nuc-tools` tried, under clause 8 of the earlier ADR
on the checks: the template's self-test of the hooks held their wording, the self-test of the
normalize skill expects the hooks' citations to follow a map, which the compiled messages of `nuc`
cannot, and the check of the Dev Container asks for `.githooks` as the hooks path. These files
change with the hooks, so the switch happened in the template.

A clone is also worked on where nobody can install `nuc`: a web editor, a locked-down machine,
a contributor who clones once to fix a typo, or the cloud sandbox of a hosted agent. Kiro's web
agent, for one, reads `AGENTS.md` as its steering and works a clone in a sandbox of its own, set
up from the project's settings. Where that setup enables the hooks but installs no `nuc`, every
hook refuses. A hook that refuses there leaves git unusable, and the contributor learns to bypass
every hook, the guard of `main` included. The checks already run in CI on every pull request
([NUC-host-is-an-adapter §4](NUC-host-is-an-adapter.md)), so there the local gate adds speed, not
the last word. `main` is the exception: the template ships no setting of the host that protects
it, so a commit on `main` or a push to it without the hook reaches every clone.

Three more forces bound the answer. A hook that passes silently when it cannot decide is a gate
nobody knows is missing. A shim edited by hand, or left behind a `nuc` release, decides
something no release of `nuc` tested. A test that holds a message's wording breaks on every
rewording and on every map of a normalization, while a key stays.

The earlier ADR on the hooks made them five reference shims of `nuc`, each pinned by its blob.
This ADR superseded it in template release v0.18.0, and v0.19.0 removes its file.
The fifth shim, `merge-adr-index`, is no hook. It is the merge driver that `.gitattributes`
names for `docs/adr/README.md`, and the git configuration names the shim. It hands the merge to
`nuc hook merge-adr-index`. Without `nuc` it merges the index as text and warns, as a clone
without the driver does. `OPS-template-bash-moves-into-nuc` of hivevm/nuc-tools moves the
template's remaining mechanics into `nuc`. On hivevm/nuc-tools#240 the template asked on
2026-12-27 for the driver as a command of `nuc`, named by the configuration with no shim between.
`nuc-tools` plans it as an optional ticket of `nuc` 0.16.0.

`nuc-tools` noted a cost. Where the configuration names `nuc` and `nuc` is missing, the command
fails. Git then reports a conflict on the index and leaves our side in the file, with no
conflict markers. A merge as text shows both sides between markers instead.

## Decision

We will make the four git hooks pinned shims of `nuc`, and `nuc` the driver of the ADR index.
Without `nuc`, the hooks only warn and guard `main`.

1. **Shims.** Each of the four hooks under `.githooks/`, `pre-commit`, `pre-merge-commit`,
   `pre-push`, and `reference-transaction`, is the file of the same name under `shims/` of a
   release of `hivevm/nuc-tools`, unchanged. That release ends every refusal and every warning of
   a hook in a key, those of `nuc.toml` included. Its shims act without `nuc` as clause 7 says. A
   hook itself must need no more than a POSIX sh and git, and, where it hands off, `nuc` on the
   `PATH`. The scripts among the checks it runs need what
   [NUC-checks-run-by-nuc §6](NUC-checks-run-by-nuc.md) names. Where `nuc` is installed, a hook
   hands its work to `nuc hook <name>`. `nuc` refuses and passes as the table of the git hooks in
   `CONTRIBUTING.md` says. The hook runs the checks as
   [NUC-checks-run-by-nuc §3](NUC-checks-run-by-nuc.md) decides.
2. **Pin.** A blob list beside the hooks names each of the four hooks' blobs and the release of
   `nuc-tools` it comes from. A check fails where one of the listed hooks differs from its blob. A
   newer release of the shims replaces the hooks and the list in one change.
3. **`nuc.toml`.** The template ships a `nuc.toml` at the root of the tree. Its `minimum` is at
   least the release the shims come from. Its `rules` name every `hook/` rule of that `nuc`, since
   with a `nuc.toml` its list governs which rules run. A project must not remove a `hook/` rule.
4. **Installation.** The Dev Container installs `nuc` by the Feature `ghcr.io/hivevm/features/nuc`,
   referenced and locked as
   [NUC-container-hides-host-daemon §3](NUC-container-hides-host-daemon.md) says. Each job of CI
   that runs a hook installs `nuc` before it, from a release, verified against the checksums of
   that release.
5. **Refusal.** A hook must refuse with a `nuc` older than the minimum. It must refuse on an answer
   of `nuc` it does not know. Each refusal must end its message in its key.
6. **Self-test.** The tests of `nuc-tools` must assert each refusal and each warning of the shims
   by its exit code and its key, never by its wording.
   - They must assert each with `nuc` and without it.
   - The template pins the shims they test (clause 2).
7. **Absence.** Where `nuc` is not on the `PATH`, a hook must keep git usable and must still
   refuse a commit, a merge, or a push on `main`. It must pass the rest. CI then runs the checks on
   the pull request. No hook may run a check or fall back to bash. The column *Without `nuc`* of
   the table of the git hooks in `CONTRIBUTING.md` holds the cases, and which pass warns.
   The tests of `nuc-tools` assert each by its exit code and its key `[shim/<hook>:<reason>]`.
8. **Index driver.** `.gitattributes` names the driver `adr-index` for `docs/adr/README.md`.
   - The git configuration `merge.adr-index.driver` names the command of `nuc` that merges the
     index, with no shim between.
   - A clone must set the configuration only where `nuc` is on the `PATH`. The Dev Container
     sets it on every start, since clause 4 installs `nuc` there. Outside it, `CONTRIBUTING.md`
     gives the command to run once `nuc` is installed.
   - Without the configuration, git merges the index as text, with conflict markers.
   - The configuration takes the command line of the first `nuc` that carries the driver. The
     tests of `nuc-tools` assert the merge by its exit code, never by a wording.

**Out of scope:**

- the checks and sensors, and how `nuc gate` runs them in the hooks and in CI
  ([NUC-checks-run-by-nuc §3](NUC-checks-run-by-nuc.md));
- how the driver merges the rows and the prose of the index, which an ADR of `nuc-tools` decides;
- an update of `nuc` by `nuc` itself;
- how `nuc-tools` builds, tests, and releases `nuc` and its shims;
- hooks a project adds of its own.

## Latitude

A project may choose:

- further rules in `nuc.toml`, and checks of its own as `[[check]]` tables
  ([NUC-checks-run-by-nuc §2](NUC-checks-run-by-nuc.md));
- how a contributor outside the Dev Container installs `nuc`, which needs no ADR;
- how CI installs `nuc` under clause 4. The template's workflow uses the Action of `nuc-tools`
  by its major tag, which installs the release that tag names and verifies it. A project chooses
  how its workflows reference actions from the entry
  [Action references](../../.agents/skills/propose-adr/concepts/action-references.md) of the
  catalogue. A project that pins actions by commit SHA pins the Action of `nuc` 0.16.1 or later:
  from that release on, the tag `vX.Y.Z` names the commit that carries the checksums, so a tool
  that moves the pin moves it to a commit that installs `nuc`.

## Alternatives considered

- **Keep the bash hooks.** A fix to a hook keeps reaching a project only by a merged copy, and a
  hook keeps needing bash and its tools.
- **Each project switches alone, under clause 8 of the earlier ADR on the checks.**
  NUC-checks-run-by-nuc superseded that ADR. `nuc-tools` tried it. The template's own self-tests
  and the check of the Dev Container held the bash hooks, so a project would carry changed
  template files that every take-up merges again.
- **Move every check to `nuc` at once.** It removes more bash, but the checks behind `nuc check`
  are a larger change with its own parity to prove. The hooks went first, and the checks followed
  in a change of their own.
- **Refuse every hook without `nuc`.** The first form of the earlier ADR on the hooks.
  git is unusable wherever `nuc` cannot be installed, and a contributor learns `--no-verify`,
  which drops the guard of `main` too.
- **Pass without `nuc` only where a clone opts in.** It keeps the gate strict in a Dev Container
  whose `nuc` is missing by accident. The contributor who needs the pass most, the one who clones
  once, meets a refusal first. The human chose the warning by default.
- **Pass everything without `nuc`, and leave `main` to a setting of the host.** The template ships
  no setting of the host, and a project without one would leave `main` unguarded.
- **Guard the rules of `feat/` branches without `nuc` too.** Each rule guarded in sh is a second
  implementation of a rule of `nuc`. A `feat/` branch is rebuilt and reviewed before it reaches
  `main`, so only `main` gets the second one.
- **Fall back to the bash hooks where `nuc` is missing.** Two implementations decide one gate, and
  the fallback keeps every cost the switch removes. A contributor without `nuc` never learns that
  the hooks run on an old copy.
- **A hook that downloads `nuc` on its first run.** It puts the network into every hook and
  refuses work whenever the network fails. The Feature and the Action already install a verified
  binary.
- **Copy the shims without a pin.** A shim edited by hand would decide unseen, and a shim left
  behind a release would stay so until someone diffed it.
- **Keep the driver as a fifth pinned shim.** The earlier ADR on the hooks, which template release
  v0.18.0 superseded. Without `nuc` it warns and merges as text. It is one more pinned file in every
  project, and its fallback does what a clone without the driver does anyway.
- **The configuration names `nuc` in every clone, and a merge without `nuc` conflicts.** The form
  `nuc-tools` described on #240: no condition on the configuration. A contributor without `nuc`
  gets a conflict that keeps our side only, without markers, and has to fetch the other side by
  hand.

## Sources / Prior art

- The earlier ADR on the hooks, at the tag v0.18.0 of the template.
- Git, *githooks* — <https://git-scm.com/docs/githooks>: hooks are found through `core.hooksPath`
  and run as executables, in any language.
- Git, *gitattributes*, the section *Defining a custom merge driver* —
  <https://git-scm.com/docs/gitattributes>: a driver is a command in the configuration, and an
  exit other than 0 leaves a conflict.
- `hivevm/nuc-tools`, the section *Git hooks* of its README and its ADR of the keyed shims —
  <https://github.com/hivevm/nuc-tools>: the shims, their answers, and their keys.
- hivevm/nuc-tools#240 on the driver without `nuc` —
  <https://github.com/hivevm/nuc-tools/issues/240#issuecomment-8110437470>.
- Dev Container Features — <https://containers.dev/features>: a Feature installs a tool at build
  time, locked by its digest.
- Kiro, *Steering* — <https://kiro.dev/docs/steering/>, and *Autonomous agent sandbox* —
  <https://kiro.dev/docs/autonomous-agent/sandbox>: a hosted agent that reads `AGENTS.md` and
  works a clone in a sandbox of its own.

## Consequences

- Positive: a fix to a hook or to the driver ships once, in `nuc`, and reaches every project with
  its next `nuc`.
- Positive: a hook itself needs a POSIX sh, not bash 3.2.
- Positive: every project carries one pinned file fewer.
- Negative: a project's own scripts of [NUC-checks-run-by-nuc §6](NUC-checks-run-by-nuc.md), among
  the checks a hook runs, still need bash 4.4, so its contributor outside the Dev Container still
  installs a current bash.
- Positive: the tests of `nuc-tools` assert keys, so rewording a message breaks no test, and a
  normalization's map runs over the tree.
- Positive: a contributor without `nuc` commits, merges, and pushes branches, warned each time,
  and CI runs the checks on the pull request.
- Negative: without `nuc`, a red tree reaches the remote on a branch. The rules of `feat/` branches
  and the guard of the local `main` against a commit `origin/main` lacks go unenforced. The latter
  goes silently: `reference-transaction` passes without a warning, since git runs it on every
  update of a ref. The checks and the review of the pull request catch what would reach `main`.
- Negative: without `nuc`, the index merges as text, and every row two branches append conflicts.
  No warning names the missing `nuc` at that merge.
- Negative: a clone that set the driver and later lost `nuc` gets a conflict that keeps our side
  only, until it unsets the configuration.
- Negative: the guard of `main` without `nuc` decides in sh what the rules `hook/commit-on-main`,
  `hook/merge-on-main`, and `hook/push-to-main` of `nuc` decide, a second implementation of three
  rules.
- Negative: every project's local gate depends on a release of `nuc-tools`. The checksums of the
  release and the lock of the Feature bound what reaches it.
- Negative: a change to the shims themselves still reaches a project only by a template release.
- Negative: the shims cite clauses of `NUC-` ADRs, and those citations follow a release of
  `nuc-tools`, not a normalization: the checks and `nuc remap` skip the pinned files. A
  release that moves such a clause leaves the citation stale until the next shims.
- Follow-ups: the rules `hooks/pin` and `devcontainer/git-settings` of the `nuc` that carries the
  driver know four shims and the new configuration. The template takes this ADR up only with that
  `nuc`. In the same change, `pin.sh` of the skills' library names four hooks, unless
  `OPS-template-bash-moves-into-nuc §3` of hivevm/nuc-tools deletes it there. The acceptance
  moves each citation of the earlier ADR on the hooks outside `docs/adr/` to this ADR, as the
  `propose-adr` skill orders. An update of `nuc` by itself.

## Enforcement

These rules of `nuc` hold the clauses:

- the rule `hooks/pin` (clauses 2 and 6) and the rule `hooks/toml` (clause 3);
- the rules `devcontainer/nuc` (clauses 3 and 4) and `devcontainer/lock` (clause 4);
- the rule `devcontainer/git-settings` (clause 8, in the Dev Container).

**Not mechanically decidable:** the review holds these:

- whether the tests of `nuc-tools` hold clauses 1, 5, 6, 7, and 8. The template runs no test of
  its hooks or of the driver;
- whether each job of CI that runs a hook installs `nuc` before it (clause 4);
- what the warning of clause 7 says, since a test reads a key and never a wording (clause 6);
- that a hook without `nuc` runs no check and falls back to no bash (clause 7);
- whether a clone outside the Dev Container sets the driver only with `nuc` (clause 8).
