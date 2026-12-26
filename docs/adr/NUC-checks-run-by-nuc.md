# NUC-checks-run-by-nuc: `nuc` runs the template's checks and sensors from the list it carries for the release, a project declares its own checks in `nuc.toml`, and the template keeps bash only in its skills, their library, and its host adapter

- **Status:** 🟢 accepted
- **Date:** 2026-12-26
- **Deciders:** NUC maintainer
- **Applies to:** `nuc.toml` and its `[[check]]` tables, the checks the git hooks under `.githooks/` run, the workflows under `.github/workflows/`, the required checks of `CONTRIBUTING.md`, and every script `.agents/skills/<name>/*.sh`, `.agents/lib/*.sh`, and `.github/scripts/*.sh` with its self-test

## Context

The template's earlier ADR on the checks shipped every check and sensor as a bash script under
`scripts/`, run from the list of the runner `scripts/check-all.sh`. Its Follow-ups named a
template release without the runner, once `nuc` carries its list. Template release v0.15.0 is that
release. `nuc` 0.12.0 carries its list, cut from the runner of the template's commit 8eaa992b. The
tests of `nuc-tools` hold the list at parity with that runner. v0.15.0 removed `scripts/` whole.
This ADR superseded the earlier one in template release v0.16.0, and v0.17.0 removed its file.

The forces of that earlier ADR still hold:
- The checks must run on every host before a project picks a toolchain.
- A check that runs in CI and not in the local gate, or the other way round, is a gate somebody
  believes in and does not have.
- Some settings live only in the GitHub repository, and the workflow token cannot read all of
  them.
- Some scripts change the repository instead of reporting on it.

`nuc` answers the first force with a binary in place of bash. Since 0.11.0 it also runs the checks
a project declares as `[[check]]` tables of `nuc.toml`, in the hooks and in CI. A table names a
label and a command, and `nuc gate` runs every declared check on every run. A few scripts have no
port and stay in the template:
- the claim of a ticket and the map script of the normalization, in their skills;
- the close of the setup, in its skill, with the host's part in the adapter;
- the sensor of the repository settings, in the adapter, since only the host holds what it reads;
- the library these scripts share, under `.agents/lib/`.

On 2026-12-24 and 2026-12-26 the maintainer decided:
- the scripts of the skills live in their skills, and their library beside them;
- the scripts of the host live in the adapter's directory, `.github/scripts/` on GitHub;
- each script keeps its self-test, and ShellCheck lints them all;
- the bash floor still binds them;
- a project's own check needs no ADR for its language;
- a sensor that costs a full run of the checks is no longer a kind of its own.

## Decision

We will have `nuc` run every check and sensor of the template from the list it carries for the
template release. The template keeps its remaining bash in its skills, their library, and its host
adapter.

1. **The list.** The template must ship no check of its own outside the scripts of clause 6.
   - `nuc gate` runs the list `nuc` carries for the template release the tree names.
   - `nuc.toml` must turn on each rule of that list and every `hook/` rule.
   - A change to the list is a release of `nuc`, which an ADR of `nuc-tools` decides.
2. **Declared checks.** A check of a project's own that is not a command of the README's Build,
   Test & Run section must be a `[[check]]` table of `nuc.toml`. The template must declare each of
   its checks that the list does not carry the same way.
   - The template must declare ShellCheck on every script of clause 6.
   - It must declare each self-test of clause 6.
   - `nuc gate` runs every declared check on every run.
3. **Hooks and CI.** The git hooks are the pinned shims of `nuc`, which NUC-hooks-run-nuc decides.
   - Where `nuc` is installed, the hooks run the checks by `nuc gate` before a commit, a merge, and
     a push.
   - CI must run them by `nuc gate --ci` in the one job of NUC-host-is-an-adapter §4.
   - The required checks of `CONTRIBUTING.md` must name that job.
   - Where `nuc` is not installed, the hooks run no check, and the CI job runs them on the pull
     request (NUC-hooks-run-nuc §7).
   - The hooks' other refusals are NUC-main-only-via-pr §6.
4. **Sensors.** A sensor of the list runs as `nuc sense <name>` and in `nuc gate`. The template
   must ship a sensor the list does not carry as a script of clause 6.
   - A sensor must not fail on what it counts until a decision turns it into a check.
   - The self-test of a sensor script must cite this ADR.
5. **On instruction.** Two kinds of the template's scripts must run only on a human's
   instruction, never in the gate or in CI:
   - a script that reads what only the host holds, which may need the host's CLI, signed in as
     NUC-main-only-via-pr §3 says;
   - a script that changes the repository instead of reporting on it.

   Each of the template's is a script of a skill, of the adapter, or a command of `nuc`. The header
   of such a script must say that it runs on instruction. Its self-test must run without the CLI,
   on fixture responses where it reads the host. The gate must run that self-test.
6. **The scripts.** These duties bind every script `.agents/skills/<name>/*.sh` and
   `.github/scripts/*.sh`, and the first one binds the library `.agents/lib/*.sh` too:
   - It must need nothing beyond bash 4.4 or later, git, coreutils, grep, sed, awk, find, and tar.
   - It must source the floor of the library first, so that it stops below bash 4.4 with its name.
     A self-test may source it through the library's self-test helper.
   - It must read the repository it lives in, or the repository of the working directory where its
     header says so. It must read another one only as `--root <dir>`.
   - A script other than a self-test must refuse an argument it does not read, with an exit code
     other than 0.
   - It must run when called by its path. Git must track it with the mode 100755.
   - A script other than a self-test must have a self-test `test-<name>.sh` beside it. That
     self-test must run it on fixture repositories and must cite this ADR.
   - The scripts that source the library hold it by their self-tests, since nobody runs it alone.

**Out of scope:**

- the language and build of a project's own code, which its `toolchain` role ADR decides
  (NUC-base-is-fixed §3);
- which test cites a decision (NUC-decisions-cite-tests);
- what each rule of the list decides, which the ADRs of `nuc-tools` decide;
- what a hook needs and does without `nuc` (NUC-hooks-run-nuc).

## Latitude

A project may choose:

- further checks of its own, as `[[check]]` tables, in any language, such as the one of its
  toolchain from the entry `toolchain` of the
  [catalogue](../../.agents/skills/propose-adr/concepts/toolchain.md);
- scripts of its own outside the paths of clause 6, which clause 6 does not bind.

Neither needs an ADR.

## Alternatives considered

- **Every check and sensor a bash script under `scripts/`, held by its self-test and run from one
  list by the hooks and CI.** The earlier ADR on the checks, which template release v0.16.0
  superseded. It needed nothing beyond bash 4.4, git, and the core tools on every host, before a
  project picked a toolchain. Every derived project carried a copy of every rule, so a fix to a
  rule reached a project only by a merged copy at a take-up.
- **Correct the earlier ADR in place.** It keeps one identifier for the topic. Its title, its
  clauses 1, 5, 7, and 8, and its Enforcement describe a runner that is gone, so the correction
  would change their meaning under a name that says the opposite.
- **Keep the bash under `scripts/` beside the list.** Two implementations of every rule would
  stay at parity forever. The runner's list would differ from the gate's for every project that
  changed it.
- **Port the remaining scripts into `nuc` first.** The claim, the map script, the close of the
  setup, and the sensor of the settings are new scope for `nuc`, each with an ADR of its own. It
  would delay the release for scripts that run on instruction or once.
- **Drop the remaining scripts.** A session could not claim a ticket, the normalization would
  lose its map, a derived project could not close its setup, and the settings would go unread.
- **Every remaining script in the skills.** One place for all bash. The adapter's scripts would
  sit outside the adapter, against NUC-host-is-an-adapter, and another host could not replace
  them alone.
- **A binary in place of a script only through an ADR** (clause 8 of the earlier ADR). `nuc`
  is that binary for the template. A project's own check in another language costs a table, not
  a decision.
- **Sensors that cost a full run as a third kind on instruction** (clause 7 of the earlier ADR).
  The template has none. A project that has one leaves it undeclared and runs it itself.
- **Skill scripts without self-tests, held by ShellCheck alone.** Less to carry. A broken script
  would show only when a session runs it on instruction.
- **Drop the bash floor.** Less rule text. Nothing would stop a script from needing a further
  tool, and the bash macOS ships would fail it mid-run.

## Sources / Prior art

- The earlier ADR on the checks and its Follow-ups, at the tag v0.16.0 of the template.
- hivevm/nuc-tools#203 — <https://github.com/hivevm/nuc-tools/issues/203>: the list of v0.15.0,
  the pin 8eaa992b, and the take-up of v0.15.0 by `nuc-tools`.
- The ADRs of `nuc-tools` on the gate in CI, the command line, the lists of the runner, and the
  sensors ported to the list — <https://github.com/hivevm/nuc-tools/tree/main/docs/adr>.
- Birgitta Böckeler, *Harness engineering* —
  <https://martinfowler.com/articles/harness-engineering.html>: a harness is guides that feed
  forward and sensors that feed back.

## Consequences

- Positive: one implementation of every rule, the same in the hooks, in CI, and in every project.
- Positive: a project's own checks run in the same gate, declared in one file.
- Positive: the hooks and CI run the same list, so a green push predicts a green pull request.
- Negative: no check runs without `nuc`. Without it, only the CI job holds a change.
- Negative: a change to a rule of the template is a release of `nuc`. A template that needs a new
  check waits for it, or declares it as a `[[check]]`.
- Negative: `nuc gate` runs every declared check on every run, since a table names no inputs. A
  slow self-test slows every commit.
- Negative: a contributor on macOS installs a current bash for the scripts of clause 6, or works
  in the Dev Container.
- Negative: the scripts of clause 5 run only when a human remembers them, such as the sensor of
  the repository settings.
- Negative: the ShellCheck tables list the scripts by hand. A new script of clause 6 needs its
  path added there.

## Enforcement

- The rule `github/check-lists` holds that each job of a workflow runs `nuc gate --ci` and no check
  of its own (clause 3). It holds that the required checks name that job. The rule
  `checks/declared` holds that the job runs each declared check (clause 2).
- The declared ShellCheck lints every script of clause 6. The rule `shell/mode` holds the mode of
  each script of a skill (clause 6).
- The self-tests of the skills and of the adapter run in `nuc gate` as declared checks (clauses 2,
  5, and 6).
- The enforcement of NUC-hooks-run-nuc holds the hooks to their shims (clause 3).

**Not mechanically decidable:** the review holds these judgements:

- whether `nuc.toml` turns on each rule of the list (clause 1), which `nuc` does not compare with
  the list it carries;
- whether the ShellCheck table names each script of clause 6 (clause 2);
- whether each script of clause 6 has its self-test, and whether that self-test cites this ADR
  (clauses 4 and 6);
- what no rule of `nuc` reaches of clause 6: a further tool, the floor, the root, an argument
  refused, and the mode under `.github/scripts/`;
- whether a script that runs on instruction is one of the two kinds, says so in its header, and
  runs on instruction only (clause 5);
- whether a sensor never fails on what it counts (clause 4).
