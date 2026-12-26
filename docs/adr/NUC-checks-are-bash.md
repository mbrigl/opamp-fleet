# NUC-checks-are-bash: The checks and sensors the template ships are bash scripts under `scripts/`, each held by its self-test and run from one list by the hooks and CI

- **Status:** ⚪ superseded by NUC-checks-run-by-nuc
- **Date:** 2026-12-26
- **Deciders:** NUC maintainer
- **Applies to:** the checks and sensors and their self-tests under `scripts/`, the scripts `scripts/check-all.sh` names as run on instruction, the root and the arguments of every script `scripts/*.sh` or `scripts/host/<host>/*.sh` through `scripts/lib/root.sh`, the checks the git hooks under `.githooks/` run, the workflows under `.github/workflows/`, and the required checks of `CONTRIBUTING.md`

## Context

The template ships no language toolchain. A derived project picks its own, and some hosts run
macOS, Linux, or Windows under Git Bash. The checks that hold the decisions must run on every one
of them before the project has chosen anything.

Three more forces bound the answer. macOS ships bash 3.2, and a git hook runs before any check can
say which bash it found; [NUC-hooks-run-nuc](NUC-hooks-run-nuc.md) decides what a hook needs. A
check that runs in CI and not in the local gate, or the other way round, is a gate somebody
believes in and does not have. Some settings live only in the GitHub repository, and the workflow
token cannot read all of them. Some sensors cost a full run of the checks or more, and some scripts
change the repository instead of reporting on it.

## Decision

We will ship every check and sensor of the template as a bash script under `scripts/`. The git
hooks and CI run them from one list, but for the scripts of clause 7.

1. **Scripts.** The template ships every check and sensor as a bash script under `scripts/`. A
   script must need nothing beyond bash 4.4 or later, git, coreutils, grep, sed, awk, find, and
   tar. The shell lint may also need ShellCheck.
2. **Self-test.** Each script has its own self-test, which runs it on fixture repositories.
3. **Hooks.** The git hooks under `.githooks/` are the pinned shims of `nuc`, and what a hook
   itself needs is decided by [NUC-hooks-run-nuc](NUC-hooks-run-nuc.md). A hook runs the checks by
   `nuc gate`, which reads the list of `scripts/check-all.sh` and runs the scripts of clause 1.
   - It may run its own port of a sensor, with `--require` too, or of a check that judges only in
     CI. The script it replaces must be the template's, unchanged.
   - It must run every other check as its script, but where clause 8 allows a port.
4. **Sensors.** A sensor is a script `scripts/sensor-<name>.sh` or
   `scripts/host/<host>/sensor-<name>.sh` whose header says what it counts. It must not fail on
   what it counts until a decision turns it into a check. Its self-test `test-sensor-<name>.sh`,
   in the same directory, must cite this ADR.
5. **Three lists.** `scripts/check-all.sh`, the host's CI, and the required checks of
   `CONTRIBUTING.md` must agree. The CI runs the runner's list in the one job of
   [NUC-host-is-an-adapter §4](NUC-host-is-an-adapter.md), and the required checks name that job.
   The job runs it by `nuc gate --ci`, as the hooks run it by `nuc gate`, or by the runner.
   `nuc gate --ci` runs each check as its script, but for the ports of clauses 3 and 8. Either way
   the job runs every self-test the runner would run.
6. **Local gate.** Where `nuc` is installed, the git hooks run the checks before a commit, a merge,
   and a push. Where it is not, the hooks run no check, and the CI job runs them on the pull request
   ([NUC-hooks-run-nuc §7](NUC-hooks-run-nuc.md)). The hooks' other refusals are
   [NUC-main-only-via-pr §6](NUC-main-only-via-pr.md).
   - With `--changed`, `scripts/check-all.sh` and `nuc gate` run a self-test only where its
     `# Inputs:` line names a changed path.
   - `nuc gate` may leave to CI the self-test of a script whose work `nuc` does itself.
   - CI must run every self-test on `main`, and on a pull request that changes a path under
     `scripts/`, `.agents/skills/`, or `.githooks/`. On any other pull request it may run a
     self-test as `--changed` does. It may run a self-test that runs the other self-tests again
     as `--changed` does on every pull request.
7. **On instruction.** Three kinds of script run only on a human's instruction, never in
   `scripts/check-all.sh` or CI:
   - a sensor that reads what only the host holds, which may need the host's CLI, signed in as
     [NUC-main-only-via-pr §3](NUC-main-only-via-pr.md) says;
   - a sensor whose one run costs a full run of the checks or more;
   - a script that changes the repository instead of reporting on it, such as one that merges,
     commits, moves a branch, or deletes one.

   `scripts/check-all.sh` names each on an `# On instruction:` line; in a host directory, the
   script's header says so. The self-test of each runs without the CLI, on fixture responses
   where it reads the host, and stays in the three lists.
8. **Binary.** Beyond clause 3, a project may run a binary in place of a script only through an
   ADR that narrows clause 1 ([NUC-base-is-fixed §1](NUC-base-is-fixed.md)). That holds for the
   rules in `nuc.toml` that make `nuc gate` run a port of a check. The binary must pass
   the fixture tables under `scripts/fixtures/` and `scripts/host/<host>/fixtures/`.
9. **The root of a script.** Every script `scripts/*.sh` or `scripts/host/<host>/*.sh` of a
   repository, the template's and a project's own, reads the repository it lives in, or
   another one only as `--root <dir>`. It must refuse with exit 2 an argument it does not read.
   Every tracked script `scripts/*.sh`, `scripts/host/<host>/*.sh`, and
   `.agents/skills/<name>/*.sh` must run when called by its path. The rules `shell/root` and
   `shell/mode` of `scripts/check-shell.sh` say how, and which files are exempt.

**Out of scope:**

- the language and build of a project's own code, which its `toolchain` role ADR decides
  ([NUC-base-is-fixed §3](NUC-base-is-fixed.md));
- which test cites a decision ([NUC-decisions-cite-tests](NUC-decisions-cite-tests.md));
- a template release without the runner, whose list `nuc` would carry.

## Latitude

A project may choose:

- a binary in place of the bash checks and sensors, one by one or all, under clause 8;
- further checks and sensors of its own, in the language of its toolchain, from the entry
  `toolchain` of the [catalogue](../../.agents/skills/propose-adr/concepts/toolchain.md). A
  sensor of its own in another language falls outside clause 4.

The catalogue has no entry for the binary, and choosing it needs an ADR that narrows clause 1.

## Alternatives considered

- **Every check on bash 3.2, the one macOS ships.** It spares a contributor on macOS the install
  of a current bash. It costs a rewrite of the `mapfile` calls, the associative arrays, and the
  case conversions of the checks. The Dev Container and CI carry a current bash, and a check that
  refuses an old one says so at once.
- **A binary as the template's own checks.** This ADR leaves the switch open and lets a project
  take the binary under clause 8.
- **Hooks that run `scripts/check-all.sh`.** The first form of this ADR. The hooks and CI ran the
  same scripts. The shims of `nuc` run `nuc gate` since its release 0.3.0, so a template that kept
  the runner would need shims of its own.
- **The runner alone in CI.** The first form of clause 5. CI ran no port, so it showed where a port
  of a sensor errs. The hooks and CI ran different programs, and a release of the template without
  the runner could not follow, since its CI had nothing to call.
- **Run the sensor of the repository settings in CI.** The workflow token reads the rules of a
  branch, but the security settings only with admin rights. CI would need a stored token, which
  [NUC-main-only-via-pr §3](NUC-main-only-via-pr.md) forbids, or would report half of them.
- **A pre-push hook that reads the GitHub repository.** It refuses work for a reason the work
  does not have, whenever the network fails.

## Sources / Prior art

- Birgitta Böckeler, *Harness engineering* —
  <https://martinfowler.com/articles/harness-engineering.html>: a harness is guides that feed
  forward and sensors that feed back.

## Consequences

- Positive: every check runs on every host with bash and git, before a project picks a toolchain.
- Positive: the hooks and CI run the same list, so a green push predicts a green pull request.
- Negative: a port of `nuc` may decide otherwise than its script, and CI runs the same port as the
  hooks. `nuc-tools` compares the two on pinned trees. Outside clause 3, a check runs as its
  script unless `nuc.toml` turns on its rules.
- Positive: each script carries a self-test, so a change to a check shows what it changes.
- Negative: a contributor on macOS installs a current bash, or works in the Dev Container.
- Negative: the scripts of clause 7 run only when a human remembers them, such as the sensors of
  the repository settings and of red commits.
- Negative: a project's own script under `scripts/` takes its root as the template's do, a
  binding a take-up carries to it.
- Negative: a pull request that changes no script, skill, or hook runs a self-test by its
  `# Inputs:` line, which no check holds. One that names too little lets a red self-test show
  first on `main`, and so does a fixture that only the self-test repeating the others breaks.
- Follow-ups: a template release without the runner, once `nuc` carries its list.

## Enforcement

- The rule `docs/check-lists` of `scripts/check-docs.sh` holds the scripts the runner runs and
  those run on instruction (clause 7). The rule `github/check-lists` of the check in
  `scripts/host/github/` holds the three lists (clause 5), and its table
  `scripts/host/github/fixtures/check-github.txt` the cases of a workflow.
- `scripts/check-shell.sh` lints every script, and `scripts/check-all.sh` refuses a bash below 4.4
  by name (clause 1). The rule `shell/bash-floor` of `scripts/check-shell.sh` holds each script
  that sources the floor to stop below it with its name.
- `scripts/test-check-all.sh` holds `--changed` and a pull request's self-tests, and
  `scripts/test-git-hooks.sh` every refusal of the hooks (clause 6). The tests of `nuc-tools` hold
  what `nuc gate` runs as a port, and which self-test it skips (clauses 3, 5, and 6). The
  enforcement of NUC-hooks-run-nuc holds the hooks to their shims (clause 3).
- `scripts/check-traceability.sh` fails on a sensor, the adapter's included, without its
  self-test, or a self-test that does not cite this ADR (clause 4). It names this ADR's
  identifier, which no normalization moves.
- The table `scripts/fixtures/check-shell.txt` holds the cases of clause 9.

The self-tests of these checks cite this ADR.

**Not mechanically decidable:** the review holds these judgements:

- whether a script needs a further tool (clause 1);
- whether a script has its self-test (clause 2);
- whether an ADR of the project stands behind the rules of a check its `nuc.toml` turns on
  (clauses 3 and 8);
- whether a sensor's header says what it counts, and whether it never fails on that (clause 4);
- whether a script named on instruction is one of the three kinds, and whether each of them
  runs on instruction only (clause 7);
- whether a binary passes the fixture tables, which the narrowing ADR holds (clause 8);
- whether a script refuses every argument it does not read, beyond the `--verbose` the check
  passes (clause 9).
