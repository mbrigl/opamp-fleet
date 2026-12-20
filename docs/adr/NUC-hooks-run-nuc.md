# NUC-hooks-run-nuc: The git hooks are the reference shims of `nuc`, pinned by their blobs, that hand each hook to `nuc` where it is installed and only warn and guard `main` where it is not

- **Status:** 🟢 accepted
- **Date:** 2026-11-17
- **Deciders:** NUC maintainer
- **Applies to:** the git hooks under `.githooks/` and the blob list beside them, `nuc.toml`, the installation of `nuc` in `.devcontainer/` and in the CI job that runs a hook (`.github/workflows/checks.yml` on GitHub), `scripts/check-hooks.sh` and `scripts/lib/pin.sh`, the rule of `scripts/check-devcontainer.sh` on the nuc Feature, and the self-tests `scripts/test-git-hooks.sh` and `scripts/test-check-hooks.sh`

## Context

The template ships its git hooks as bash scripts under `.githooks/`, and every derived project
carries a copy. A fix to a hook reaches a project only when it takes up a template release and
merges the copy by hand. A hook runs before any check can say which bash it found, so
[NUC-checks-are-bash](NUC-checks-are-bash.md) holds each hook to bash 3.2, the one macOS ships.

`nuc`, the binary of `hivevm/nuc-tools`, ports the hooks of the template: `nuc hook <name>`
decides as the bash hook of the release a tree carries. `nuc-tools` releases reference shims in
POSIX sh that hand each hook to it. From v0.2.1 on, every refusal of a shim's own ends in a key
`[<rule>:<reason>]`; a refusal `nuc` reports while it reads `nuc.toml` does not yet. `nuc` reads
`nuc.toml`, which names the minimum `nuc` a tree requires and the rules it turns on; a `nuc` older
than the minimum refuses. The Feature
`ghcr.io/hivevm/features/nuc` installs `nuc` in a Dev Container, and the Action of `nuc-tools`
installs it in CI. Both verify the binary against the checksums of its release.

A derived project cannot switch alone. `nuc-tools` tried, under
[NUC-checks-are-bash §8](NUC-checks-are-bash.md): the template's self-test of the hooks holds their
wording, the self-test of the normalize skill expects the hooks' citations to follow a map, which
the compiled messages of `nuc` cannot, and the check of the Dev Container asks for `.githooks` as
the hooks path. These files change with the hooks, so the switch happens in the template.

A clone is also worked on where nobody can install `nuc`: a web editor, a locked-down machine,
a contributor who clones once to fix a typo, or the cloud sandbox of a hosted agent. Kiro's web
agent, for one, reads `AGENTS.md` as its steering and works a clone in a sandbox of its own, set
up from the project's settings. Where that setup enables the hooks but installs no `nuc`, every
hook refuses. A hook that refuses
there leaves git unusable, and the contributor learns to bypass every hook, the guard of
`main` included. The checks already run in CI on every pull request
([NUC-host-is-an-adapter §4](NUC-host-is-an-adapter.md)), so there the local gate adds speed, not
the last word. `main` is the exception: the template ships no setting of the host that protects
it, so a commit on `main` or a push to it without the hook reaches every clone.

Three more forces bound the answer. A hook that passes silently when it cannot decide is a gate
nobody knows is missing. A shim edited by hand, or left behind a `nuc` release, decides
something no release of `nuc` tested. A test that holds a message's wording breaks on every
rewording and on every map of a normalization, while a key stays.

## Decision

We will make the git hooks pinned shims of `nuc` that hand each hook to `nuc` where installed and
guard only `main` where it is absent.

1. **Shims.** Each of the five hooks under `.githooks/`, `pre-commit`, `pre-merge-commit`,
   `pre-push`, `reference-transaction`, and `merge-adr-index`, is the file of the same name under
   `shims/` of a release of `hivevm/nuc-tools`, unchanged. That release ends every refusal and
   every warning of a hook in a key, those of `nuc.toml` included. Its shims act without `nuc` as
   clause 7 says. A hook itself must need no more than a POSIX sh and git, and, where it hands
   off, `nuc` on the `PATH`. The checks it runs need what
   [NUC-checks-are-bash §1](NUC-checks-are-bash.md) names. Where `nuc` is installed, a hook hands
   its work to `nuc hook <name>`. `nuc` refuses and passes as the table of the git hooks in
   `CONTRIBUTING.md` says. The hook runs the checks as
   [NUC-checks-are-bash §6](NUC-checks-are-bash.md) decides.
2. **Pin.** A blob list beside the hooks names each of the five hooks' blobs and the release of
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
6. **Self-test.** `scripts/test-git-hooks.sh` must assert each refusal and each warning by its exit
   code and its key, never by its wording.
   - It must run with a released `nuc` no older than the `minimum` of `nuc.toml` on the `PATH`.
   - It must run each row of the column of clause 7 with no `nuc` on the `PATH`.
7. **Absence.** Where `nuc` is not on the `PATH`, a hook must keep git usable and must still
   refuse a commit, a merge, or a push on `main`. It must pass the rest. CI then runs the checks on
   the pull request. No hook may run a check or fall back to bash. The column *Without `nuc`* of
   the table of the git hooks in `CONTRIBUTING.md` holds the cases, and which pass warns.
   `scripts/test-git-hooks.sh` asserts each by its exit code and its key `[shim/<hook>:<reason>]`.

**Out of scope:**

- the checks and sensors, which are bash scripts, and which of them `nuc gate` may run as a port of
  its own ([NUC-checks-are-bash §3](NUC-checks-are-bash.md));
- an update of `nuc` by `nuc` itself;
- how `nuc-tools` builds, tests, and releases `nuc` and its shims;
- hooks a project adds of its own.

## Latitude

A project may choose:

- further rules in `nuc.toml`. A rule that replaces a script of the template needs an ADR that
  narrows [NUC-checks-are-bash §1](NUC-checks-are-bash.md), under its clause 8;
- how a contributor outside the Dev Container installs `nuc`, which needs no ADR;
- how CI installs `nuc` under clause 4. The template's workflow uses the Action of `nuc-tools`
  by its major tag, which installs the release that tag names and verifies it. A project chooses
  how its workflows reference actions from the entry
  [Action references](../../.agents/skills/propose-adr/concepts/action-references.md) of the
  catalogue. A project that pins actions by commit SHA installs `nuc` by the installer of a
  release instead, with its checksums committed: a tool that moves the pin of the Action moves it
  to the source commit of a release, which carries no checksums and installs nothing.

## Alternatives considered

- **Keep the bash hooks.** A fix to a hook keeps reaching a project only by a merged copy, and a
  hook keeps needing bash and its tools.
- **Each project switches alone, under NUC-checks-are-bash §8.** `nuc-tools` tried it. The
  template's own self-tests and the check of the Dev Container hold the bash hooks, so a project
  would carry changed template files that every take-up merges again.
- **Move every check to `nuc` at once.** It removes more bash, but the checks behind `nuc check`
  are a larger change with its own parity to prove. The hooks go first, and the checks follow in
  a change of their own.
- **Refuse every hook without `nuc`.** The first form of this ADR. git is unusable wherever `nuc`
  cannot be installed, and a contributor learns `--no-verify`, which drops the guard of `main`
  too.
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

## Sources / Prior art

- Git, *githooks* — <https://git-scm.com/docs/githooks>: hooks are found through `core.hooksPath`
  and run as executables, in any language.
- `hivevm/nuc-tools`, the section *Git hooks* of its README and its ADR of the keyed shims —
  <https://github.com/hivevm/nuc-tools>: the shims, their answers, and their keys.
- Dev Container Features — <https://containers.dev/features>: a Feature installs a tool at build
  time, locked by its digest.
- Kiro, *Steering* — <https://kiro.dev/docs/steering/>, and *Autonomous agent sandbox* —
  <https://kiro.dev/docs/autonomous-agent/sandbox>: a hosted agent that reads `AGENTS.md` and
  works a clone in a sandbox of its own.

## Consequences

- Positive: a fix to a hook ships once, in `nuc`, and reaches every project with its next `nuc`.
- Positive: a hook itself needs a POSIX sh, not bash 3.2.
- Negative: the checks a hook runs still need bash 4.4, so a contributor outside the Dev Container
  still installs a current bash.
- Positive: the self-test of the hooks asserts keys, so rewording a message breaks no test, and a
  normalization's map runs over the tree.
- Positive: a contributor without `nuc` commits, merges, and pushes branches, warned each time,
  and CI runs the checks on the pull request.
- Negative: without `nuc`, a red tree reaches the remote on a branch. The rules of `feat/` branches
  and the guard of the local `main` against a commit `origin/main` lacks go unenforced. The latter
  goes silently: `reference-transaction` passes without a warning, since git runs it on every
  update of a ref. The checks and the review of the pull request catch what would reach `main`.
- Negative: the guard of `main` without `nuc` decides in sh what the rules `hook/commit-on-main`,
  `hook/merge-on-main`, and `hook/push-to-main` of `nuc` decide, a second implementation of three
  rules.
- Negative: every project's local gate depends on a release of `nuc-tools`. The checksums of the
  release and the lock of the Feature bound what reaches it.
- Negative: a change to the shims themselves still reaches a project only by a template release.
- Negative: the shims cite clauses of `NUC-` ADRs, and those citations follow a release of
  `nuc-tools`, not a normalization: the checks and the map script skip the pinned files. A
  release that moves such a clause leaves the citation stale until the next shims.
- Follow-ups: an update of `nuc` by itself.

## Enforcement

- `scripts/test-git-hooks.sh` runs every row of the table of the git hooks on fixture repositories
  with the hooks under `.githooks/`. It asserts each refusal by its exit code and its key. Among
  them is a hook with a `nuc` older than the minimum (clauses 1, 5, and 6). With no `nuc` on the
  `PATH`, it runs every row of the column *Without `nuc`*. It asserts each refusal and each warning
  there by exit code and key (clause 7). It cites this ADR.
- A check of the hooks' blobs against the blob list fails where a listed hook is not the shim it
  names (clause 2), and where `nuc.toml` names a `minimum` below the release of the shims or lacks
  a `hook/` rule of that release (clause 3). A self-test with a fixture for each cites this ADR.
- `scripts/check-devcontainer.sh` fails where a Dev Container definition lacks the Feature
  `ghcr.io/hivevm/features/nuc`, and holds its tag and lock as NUC-container-hides-host-daemon
  decides (clause 4). It also fails where the lock pins that Feature at no X.Y.Z, or at one older
  than the `minimum` of `nuc.toml` (clauses 3 and 4).

**Not mechanically decidable:** the review holds these:

- whether each job of CI that runs a hook installs `nuc` before it (clause 4);
- what the warning of clause 7 says, since a test reads a key and never a wording (clause 6);
- that a hook without `nuc` runs no check and falls back to no bash (clause 7).
