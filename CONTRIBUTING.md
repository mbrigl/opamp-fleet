# Contributing

Thanks for your interest in contributing. This project is **specification- and ADR-driven**. The
working rules in [`AGENTS.md`](AGENTS.md) are the single source of truth, and they govern coding
agents and human contributors alike. This file carries no rules of its own: it points at them and
adds only the contributor-facing procedure and the mechanics the rule file delegates to it: what
the git hooks refuse, the steps of an integration branch, and the repository settings.

## Before you start

Read what [`AGENTS.md` §2](AGENTS.md#2-start-here) names before any non-trivial work, then
[`AGENTS.md`](AGENTS.md) itself, the working rules for humans and agents alike, and
[`docs/CONVENTIONS.md`](docs/CONVENTIONS.md), how this project writes code and tests where no
check decides it.

Authority runs **specification → accepted ADRs → task**
([NUC-decisions-are-proposed-then-accepted §7](docs/adr/NUC-decisions-are-proposed-then-accepted.md)).

## Workflow

1. **Settle scope and intent first** when they are not yet agreed
   ([`AGENTS.md` §4](AGENTS.md#4-working-style)).
2. **Follow [`AGENTS.md`](AGENTS.md)**: when a decision needs an ADR and how it is reviewed
   ([NUC-decisions-are-proposed-then-accepted](docs/adr/NUC-decisions-are-proposed-then-accepted.md)),
   when a change counts as done ([§5](AGENTS.md#5-quality-bar--definition-of-done)), and the rules
   of integration ([NUC-main-only-via-pr](docs/adr/NUC-main-only-via-pr.md)). Run
   `nuc gate` locally before pushing
   ([§5](AGENTS.md#5-quality-bar--definition-of-done)). It runs the same checks CI runs on every
   pull request, and where `nuc` is installed, the repository's git hooks run its list for you
   ([Git hooks](#git-hooks)). The checks of [`nuc.toml`](nuc.toml) that run the project's own
   scripts need bash 4.4 or later and coreutils, already in the Dev Container. Its ShellCheck
   checks additionally need [ShellCheck](https://www.shellcheck.net), which the Dev Container
   installs and CI's runner ships; elsewhere they fail until it is installed. The tests of the
   bundled UI need Chromium, which the Dev Container installs and CI's runner carries; elsewhere
   they fail until it is installed ([README](README.md), "Test"). On macOS, whose bash
   is 3.2, install a current one, such as Homebrew's. On Windows, work in Git Bash in a clone
   made with `git clone -c core.symlinks=true`, so that
   `.claude/skills/` holds links and not copies; links need the Developer Mode of Windows.
   `ln -s` makes a link there under
   `MSYS=winsymlinks:nativestrict`; without such a setting it copies, and the documentation check
   refuses the copy.
3. **Open a pull request** against `main` and fill in the PR template. Its body and its commits
   name an issue with a closing keyword of the host, such as `Closes #12`, only where the merge
   settles the issue whole, since the host closes it at the merge; one settled in part, or closed
   by hand after a tag, is named without such a keyword.

## Project Layout

```
README.md             # overview & setup for those who use the project
CHANGELOG.md          # operator-facing changes: what an upgrade needs edited or moved
AGENTS.md             # the working rules, for coding agents and humans alike
CONTRIBUTING.md       # how to work on the project: this file, pointing at the rules
SECURITY.md           # how to report a vulnerability, and what the configuration guarantees
CODE_OF_CONDUCT.md    # the standards everyone taking part is held to
LICENSE               # the Apache License 2.0
NOTICE                # the copyright notice the license asks to be carried along
docs/SPECIFICATION.md # the specification: problem, goals, success criteria
docs/GLOSSARY.md      # the vocabulary everyone uses, kept current inline
docs/CONVENTIONS.md   # how this project writes what no check decides, kept current inline
docs/ARCHITECTURE.md  # the system as it currently stands
docs/                 # besides: the protocol's conformance and the hardening of a deployment
docs/adr/             # Architecture Decision Records (+ template): the template's NUC- base,
                      # held by its blob list NUC.blobs, and the project's own
docs/manual/          # the user manual: setting up a fleet, then Server, Client, and the tools
Cargo.toml            # the Cargo workspace and the product's version
Cargo.lock            # the resolved dependency graph, committed
rust-toolchain.toml   # the pinned Rust toolchain
deny.toml             # cargo-deny: advisories, licences, sources and banned crates
.cargo/config.toml    # what every cargo command in the checkout takes: libcrux's verified code
.config/nextest.toml  # cargo-nextest, the runner of the workspace's tests: no retry, and the
                      # serial group DEV-tests-nextest-sensor-chromium names, empty while no test needs it
crates/               # the libraries hivevm-opamp, hivevm-opamp-connect, hivevm-transport, hivevm-tls,
                      # hivevm-pki, hivevm-nofollow, hivevm-archive, hivevm-release · the contract
                      # fleet-protocol · fleet-server · fleet-server-ha · fleet-agent · fleet-tools
config/               # annotated example configuration files (server.toml, supervisor.toml)
packaging/            # what the release packs with: Linux maintainer scripts, WiX, Containerfile
fuzz/                 # the fuzz targets of every parser that reads untrusted bytes
interop/              # the Go side of the interop check against opamp-go
observability/        # the development observability stack, run on the host
scripts/check-*.sh    # the project's own checks: each fails on what breaks a rule; nuc.toml
                      # declares each, and nuc gate runs it
scripts/report-*.sh   # the project's own sensors: report for the reviewer
scripts/test-*.sh     # self-tests of the project's own checks, sensors, and dev tools
scripts/lib/          # what the project's scripts share: the bash floor (bash.sh), the root a
                      # script reads (root.sh), the ADR header (adr.sh), the findings of a check
                      # (check.sh), git (git.sh), the self-tests' library (selftest.sh); the scope of a local Cargo check
                      # (scope.sh), what a script that builds does first (build.sh), and the
                      # stores, the token, and the Collector of the checks
scripts/fixtures/     # the cases of a check as a table, which its self-test reads
scripts/*.sh          # run by hand: the dev tools
.githooks/            # git hooks, the pinned shims of nuc: nothing lands on main locally; checks
                      # before a commit, a merge, and a push; their blob list nuc.blobs
nuc.toml              # the minimum nuc the hooks need, the rules it runs: the hook/ rules and
                      # the list of the template release; the checks the list does not carry; and
                      # the workflows that are no gate
.github/workflows/    # checks.yml: one job that runs the checks by nuc gate --ci; ci.yml: one job
                      # for each check that builds the product; the project's release, interop,
                      # fuzz, and smoke workflows
.github/              # Dependabot, issue & pull request templates, code owners, and the
                      # project's checks of what GitHub reads, each with its self-test
.devcontainer/        # the Dev Container definition
.vscode/              # shared editor settings
.agents/skills/       # the procedures of AGENTS.md as Agent Skills, one directory each
.claude/              # pointers for Claude Code to AGENTS.md and the skills; its permissions
.editorconfig         # editor-neutral formatting baseline
.gitattributes        # LF everywhere, and the ADR index merged by its driver
.gitignore            # what git leaves out, .scratch/ for session artifacts among it
```

The git hooks, the skills, and a project's own scripts under `scripts/` are the core. It needs git
and bash, and no host or its CLI. Its hooks hand their work to `nuc` where it is installed
([NUC-hooks-and-index-run-nuc](docs/adr/NUC-hooks-and-index-run-nuc.md)). The host adapter is what
the host reads and the scripts that call the host: for GitHub, `.github/`, its scripts under
`.github/scripts/`. A project on another host deletes that adapter and writes one CI file of its
own that installs `nuc` and runs `nuc gate --ci`
([NUC-host-is-an-adapter](docs/adr/NUC-host-is-an-adapter.md)). The rule
`boundary/core` fails on a core script that calls the host's CLI or
names the adapter's directory.

The template ships no script of a skill, `.agents/skills/<name>/*.sh`, or of the adapter,
`.github/scripts/*.sh`: `nuc` carries each as a command, such as `nuc setup` and
`nuc sense repo-settings` (`OPS-template-bash-moves-into-nuc §4` of hivevm/nuc-tools). The
project's own scripts under `scripts/` and `.github/scripts/` do what
[NUC-checks-run-by-nuc §6](docs/adr/NUC-checks-run-by-nuc.md) asks through a library of their
own under `scripts/lib/`: they source the bash floor `scripts/lib/bash.sh` first, a self-test
through `scripts/lib/selftest.sh`. A script reads its own repository, or another one only as
`--root <dir>`, and a script other than a self-test refuses an argument it does not read;
`enter_root` and `rest_args` of `scripts/lib/root.sh` do both for a script that takes `--root`.
The Shell lint check lints each, and the review holds the rest. The rule `shell/mode` fails on a
tracked script `scripts/*.sh`, `.agents/skills/<name>/*.sh`, or `.github/scripts/*.sh` whose mode
in the index is not 100755, and `boundary/core` holds those under `scripts/`.

## Dev Container

The environment is [`.devcontainer/devcontainer.json`](.devcontainer/devcontainer.json): a
prebuilt base image with Dev Container Features, pinned in the committed `devcontainer-lock.json`,
which Dependabot moves by a pull request ([`.github/dependabot.yml`](.github/dependabot.yml)), and
VS Code extensions on top — no Dockerfile.

The development observability stack — Collector, ClickHouse and Grafana — runs on the **host**,
started when you want it, and the container reaches it on its own loopback; see
[`observability/`](observability/README.md):

```sh
docker compose -f observability/compose.yaml up -d     # on the host, from the repository root
```

### Host container management

The Dev Container deliberately has **no access to the host Docker daemon**: the socket is not
mounted ([NUC-container-hides-host-daemon §2](docs/adr/NUC-container-hides-host-daemon.md)).
To manage the host's containers from VS Code, run the **Container Tools** extension
(`ms-azuretools.vscode-containers`) on the **host** side: install it in your host VS Code.
[`.vscode/settings.json`](.vscode/settings.json) already pins it to run locally via
`remote.extensionKind`, so it keeps talking to the host engine even when this folder is reopened in
the container.

## Coding Agents

This Dev Container preinstalls the **Claude Code** VS Code extension (see
[`.devcontainer/devcontainer.json`](.devcontainer/devcontainer.json)); other agents (Mistral Vibe,
OpenAI Codex, Cursor, OpenCode, GitHub Copilot) work too once you add them.

The rules every agent follows live in [`AGENTS.md`](AGENTS.md); that there is exactly one such file
is decided in [NUC-documents-are-fixed §3](docs/adr/NUC-documents-are-fixed.md). An agent that
cannot read it natively gets a pointer file instead. [`.claude/CLAUDE.md`](.claude/CLAUDE.md) is
the one shipped here; it carries the pointer and no rules of its own
([NUC-documents-are-fixed §7](docs/adr/NUC-documents-are-fixed.md)). It exists for one gap only:
Claude Code loads `CLAUDE.md`, not `AGENTS.md`, tracked upstream as
[anthropics/claude-code#34235](https://github.com/anthropics/claude-code/issues/34235). Once that
lands, delete the pointer file rather than keeping a second file to maintain.

The procedures those rules name (proposing an ADR, planning a feature, working its tickets
alone or in parallel, reviewing a change, revising the design, normalizing the record) are Agent
Skills under [`.agents/skills/`](.agents/skills/), the open format and the directory Codex,
Gemini CLI, and Cursor read
([NUC-procedures-are-skills §1](docs/adr/NUC-procedures-are-skills.md)). An agent invokes one by
name (`/review`) or picks it up when the task matches its description. Claude Code reads
`.claude/skills/` only, so that directory holds one symlink per skill into `.agents/skills/`; a
directory-level symlink is not followed. The symlinks are pointers of the same kind as `CLAUDE.md`,
tracked upstream as
[anthropics/claude-code#31005](https://github.com/anthropics/claude-code/issues/31005). Delete them
when that lands, and add one for every skill added meanwhile; the documentation check fails on a
skill without its pointer. What enforces a rule is what every agent hits
([NUC-main-only-via-pr §7](docs/adr/NUC-main-only-via-pr.md)): the git hooks under
[`.githooks/`](.githooks/), the checks, and the repository settings below.

Agents work tickets in parallel without any one vendor's mechanism: a dispatching session claims
each ticket by its branch in a git worktree of its own and starts a fresh session there, with the
non-interactive command of whichever agent the project's harness ADR names, and the session works
the ticket through the `work-tickets` skill.

### Measuring a session

Claude Code exports tokens and cost per session, model, and call through OpenTelemetry, as one
harness's example. A contributor turns it on in the `env` of the user settings
`~/.claude/settings.json`, which no commit carries:

```json
"CLAUDE_CODE_ENABLE_TELEMETRY": "1",
"OTEL_METRICS_EXPORTER": "otlp",
"OTEL_LOGS_EXPORTER": "otlp",
"OTEL_EXPORTER_OTLP_PROTOCOL": "http/protobuf",
"OTEL_EXPORTER_OTLP_ENDPOINT": "http://172.17.0.1:4318"
```

The collector runs on the host, outside the container, which starts no container of its own
([NUC-container-hides-host-daemon](docs/adr/NUC-container-hides-host-daemon.md)).
`172.17.0.1` is the host on the default bridge of Docker on Linux; Docker Desktop names it
`host.docker.internal`. The collector listens on that interface. The event
`claude_code.api_request` carries the tokens of each call.

`nuc measure` reads the tokens from the transcripts of Claude Code that the working tree's
sessions left ([its documentation](https://github.com/hivevm/nuc-tools#commands)). It counts the
sessions of the branch it runs on, subagents included, and those of each branch a `--branch`
adds; `--finding` splits the figure into input, cache reads, cache written, and output. A
hand-off's `Measures:` line carries its tokens as `tokens <fresh> + <cache reads> cached`, in the
form and by the command of the `review` skill's
[`after-review.md`](.agents/skills/review/after-review.md). Two limits shape the figure:
- A session that spans several branches counts in full toward each.
- A session in another worktree, such as a ticket's, has a transcript directory of its own,
  which a run elsewhere does not read. So each ticket measures in its own worktree, and the
  `feat/` branch that gathers it adds the tokens of the ticket's hand-off to its own.

## Git hooks

Git does not version its hooks, so the repository keeps them under [`.githooks/`](.githooks/).
They hold for every agent and every human. The Dev Container enables them, with the merge
settings they rely on, on every start; outside it, run once per clone:

```sh
git config core.hooksPath .githooks
git config merge.ff false
git config pull.ff only
```

Once `nuc` is installed, set the merge driver of the ADR index as well
([NUC-hooks-and-index-run-nuc §8](docs/adr/NUC-hooks-and-index-run-nuc.md)):

```sh
git config merge.adr-index.driver 'nuc hook merge-adr-index %O %A %B %S %X %Y'
```

The hooks are the reference shims of `nuc`, the binary of
[`hivevm/nuc-tools`](https://github.com/hivevm/nuc-tools), copied unchanged from the release that
[`.githooks/nuc.blobs`](.githooks/nuc.blobs) names
([NUC-hooks-and-index-run-nuc](docs/adr/NUC-hooks-and-index-run-nuc.md)). Each hands its
decision to `nuc hook <name>` and runs the checks where `nuc` answers that they run, by `nuc gate`.
It runs the list `nuc` carries for the template release and the checks `nuc.toml` declares, as
[NUC-checks-run-by-nuc §3](docs/adr/NUC-checks-run-by-nuc.md) says. The rule
`hooks/pin` fails on a hook that differs from its blob.
Where `nuc` is installed, a hook needs one no older than the `minimum` of [`nuc.toml`](nuc.toml).
Its `rules` turn on every `hook/` rule, none of which a project removes. They also turn on each
rule of the list `nuc` carries for the template release, which `nuc gate` runs itself. Its
`[[check]]` tables declare the checks the list does not carry. The template declares none, and a
project declares its own there. The Dev Container installs
`nuc` by its Feature, and CI by the Action of `hivevm/nuc-tools`; a project that pins actions by
commit SHA pins that Action at the release the `minimum` of `nuc.toml` names, or later, as the
ADR's latitude says. Outside
the Dev Container, install it from the [releases](https://github.com/hivevm/nuc-tools/releases).
With one too old, every hook that asks it refuses in a key, such as `[config/toml:old]`. Without
`nuc`, the hooks guard `main`, as in `[shim/pre-commit:absent-main]`. They pass the rest with a
warning, as in `[shim/pre-commit:absent]`, and leave the checks to CI on the pull request
([NUC-hooks-and-index-run-nuc §7](docs/adr/NUC-hooks-and-index-run-nuc.md)). A newer release
replaces the hooks and the blob list from its `shims/` in one change, and the `minimum` with them.

`merge.ff false` makes every merge a merge commit, so that any merge on `main` is a merge commit
the `pre-merge-commit` hook refuses, and any other merge one it gates; a fast-forward would make
no commit and run no hook. A `feat/` branch carries no merge commit
([NUC-main-only-via-pr §5](docs/adr/NUC-main-only-via-pr.md)), and the hook refuses one there
too: it moves forward only by `git merge --ff-only`, which overrides the setting. `pull.ff only`
keeps a pull from then making a merge. Without the two settings the hooks still hold: a
fast-forward skips the documentation check of `pre-merge-commit`, and the push still gates what it
brought. The merge driver of the ADR index, `nuc hook merge-adr-index`, keeps the rows both sides
add and stops on its prose; without it, every row two branches append conflicts.

| Hook | Refuses | Without `nuc` | Bypassed by |
|---|---|---|---|
| `reference-transaction` | moving the local `main` to a commit `origin/main` lacks: by a commit, merge, cherry-pick, reset, or `git branch -f`. It lets through `git merge --ff-only origin/main`, a reset to it, `git fetch origin main:main`, a write of `main` where it already is, and a deletion. Needs git 2.28 or later. | passes every update, without a warning: git runs it on every update of a ref | running git without the hooks (`git -c core.hooksPath=/dev/null`), or moving `origin/main` by hand; not by `--no-verify` |
| `pre-commit` | a commit on `main`; any other commit while the rules `docs/` are red on the working tree; the conclusion of a conflicted merge on a `feat/` branch, and elsewhere while `nuc gate --changed` is red | refuses a commit on `main`; passes every other commit with a warning, and runs no check | `--no-verify` |
| `pre-merge-commit` | a merge on `main` or on a `feat/` branch; a merge into any other branch while the rules `docs/` are red | refuses a merge on `main`; passes every other merge with a warning, and runs no check | `--no-verify` |
| `pre-push` | a push to the remote's `main`, a deletion included; a push of a `fixup!`, `squash!`, or `amend!` commit `origin/main` lacks, to any branch but those under `ticket/` and `feat/`; a push from a working tree with uncommitted paths, which it names, where the checks would run; any other push while `nuc gate --changed` is red, except one that only deletes, and one whose tree the checks passed on before, as after a rework that only regroups | refuses a push to the remote's `main`, a deletion included; passes every other push with a warning, and runs no check | `--no-verify`, as the claim on a ticket does ([NUC-main-only-via-pr §6](docs/adr/NUC-main-only-via-pr.md)); a tree written by hand into `checks-green-trees` of the git directory |
| driver `merge-adr-index` | nothing: `nuc hook merge-adr-index` merges the rows of the ADR index from both sides, and stops on a conflict in its prose | not set: git merges the index as text, with conflict markers | a clone without the driver, which merges the index as text |

`nuc gate` runs every check `nuc.toml` declares on every run, with
`--changed` too ([NUC-checks-run-by-nuc §2](docs/adr/NUC-checks-run-by-nuc.md)). CI runs the
same on every pull request and on `main`
([NUC-checks-run-by-nuc §3](docs/adr/NUC-checks-run-by-nuc.md)). Locally,
`scripts/check-rust.sh` builds, tests
and lints only the affected crates, those the branch changed and those that depend on them, and
`scripts/check-release-build.sh` builds a program only when it or a crate it links changed, or
when the run is whole: on `main`, without a merge base, or for a change to the root `Cargo.toml`,
`Cargo.lock`, `rust-toolchain.toml`, `.cargo/`, the script or a library it sources. CI checks the
whole workspace and builds every program
([DEV-local-gate-scopes-affected-crates](docs/adr/DEV-local-gate-scopes-affected-crates.md)).
A bypass is a deliberate act, not a default;
[NUC-main-only-via-pr §6](docs/adr/NUC-main-only-via-pr.md) says when an agent may. Each refusal
says what to do instead.
The tests of `nuc-tools` assert each refusal and each warning of the table by its exit code and its
key, with `nuc` and without it
([NUC-hooks-and-index-run-nuc §6](docs/adr/NUC-hooks-and-index-run-nuc.md)).

## Integration branches

A change reaches `main` through a pull request. Several branches may integrate first on a
`feat/` branch, each rebased onto it, and it stays the human's to rework until its pull request
into `main` merges ([NUC-main-only-via-pr §5](docs/adr/NUC-main-only-via-pr.md)). A `feat/`
branch carries no merge commit. A plan lands on `main` before a `feat/` branch gathers its
tickets, as the `plan-feature` skill says. Each step waits for a human's instruction
([NUC-main-only-via-pr §2](docs/adr/NUC-main-only-via-pr.md)).

1. Start it at the remote's `main`: `git fetch origin`, then
   `git switch -c feat/<topic> origin/main`.
2. Integrate a reviewed branch linearly. On it, `git -c rebase.backend=merge rebase feat/<topic>`,
   which keeps its empty hand-off commit whatever the clone sets; then, on the `feat/` branch,
   `git merge --ff-only <branch>`, which moves it forward to the rebased commits. A rebase that
   stops on a conflict goes on, once resolved and staged, with
   `git rebase --continue`. The push of step 6 runs the checks. The branch's hand-off commit comes
   along at its head.
3. Or test it in the pipelines first, so that they run what the local gate cannot, such as
   another platform or a service
   ([NUC-main-only-via-pr §5](docs/adr/NUC-main-only-via-pr.md)). Rebase it onto the `feat/`
   branch as in step 2, push both, and on the branch
   `gh pr create --base feat/<topic> --fill`. Once it is green, move
   the `feat/` branch forward to it by `git merge --ff-only` as in step 2, and push it. GitHub
   marks the pull request merged only when its current head reaches the base. If the `feat/`
   branch moved since the pull request opened, rebase the branch onto it again, push it with
   `git push --force-with-lease`, and wait for green before the fast-forward. Never merge it by
   `gh pr merge` or the web interface, which write a merge commit or new commits. Never use
   GitHub's "Update branch", which writes a merge; only "Update with rebase" keeps it linear.
   While it or the `feat/` branch carries a fixup, name it under `ticket/`: the `pre-push` hook
   takes any other name but `feat/` for a branch bound for `main`, and refuses the push.
4. Rework it as often as needed: rebase it, regroup its commits, or drop what did not hold,
   with `git rebase -i --autosquash`. `--autosquash` folds in the fixups a review leaves;
   [`after-review.md`](.agents/skills/review/after-review.md) of the `review` skill gives the
   forms that need no editor. A pull request still open against the `feat/` branch is rebased
   onto the rework.
5. After a rework that keeps the base, review what it changed, the diff from the reviewed tree to
   the head, `git diff <Reviewed-tree> HEAD`, but for a fix that
   [NUC-main-only-via-pr §8](docs/adr/NUC-main-only-via-pr.md) exempts. `<Reviewed-tree>` is the
   trailer of the hand-off before the rework, at `ORIG_HEAD` after the first rework since the
   review. After a change of the base, review
   the whole branch at its head. Then append its hand-off commit, as
   [`after-review.md`](.agents/skills/review/after-review.md) of the `review` skill says.
   The review binding sensor reads it in CI on every push. A fold
   that keeps the base and the tree of the reviewed head keeps the hand-off commit at the head,
   and needs no new review.
6. Test it in the pipelines: `git push -u origin feat/<topic>`, then open a draft pull request,
   `gh pr create --draft --base main --fill`, which runs them on every
   push against what the merge into `main` would produce. While the branch carries a fixup, the
   fixups check in its `checks` job fails on each fixup, until the rebuild of step 7. Its
   hand-off commit is the hand-off of the whole branch: it gathers the summaries, the doubts, and
   what a derived project acts on from the hand-off commits of the branches it integrates,
   `git log --grep='^Reviewed-tree: ' --format=%B origin/main..feat/<topic>`, before step 7
   folds them away. A branch kept without a pull request, such as an experiment,
   runs them by hand: `gh workflow run checks.yml --ref feat/<topic>`. A rework already pushed
   goes out with `git push --force-with-lease`.
7. Make the pull request ready. The rebuild folds the tickets' hand-off commits, so step 6 reads
   them first. Then rebuild the branch on `main` as one commit per topic:
   `git fetch origin`, then `git rebase -i --autosquash origin/main`, or a form without an editor
   that step 4 points at. A topic that changes ADRs carries them in a commit of ADRs only, before
   its code. The template's correction of a `NUC-` ADR carries its lines of the baseline
   `budget.txt` and `docs/adr/NUC.blobs` there (`OPS-template-corrects-in-place §1` of
   hivevm/nuc-tools); the line of `AGENTS.md` in `NUC.blobs` goes with the commit that changes
   `AGENTS.md`, so that neither commit is red alone. Each topic's message names the work it
   folds, such as the reviewed branches and the tickets, as `ticket 03 of <spec>` or
   `tickets 01 and 02 of <spec>`: the revision count reads that form
   ([NUC-design-is-revised §4](docs/adr/NUC-design-is-revised.md)). A rebuild that writes its
   topic commits anew rather than by the rebase gives the first of them the author date of the
   branch's earliest commit, by `git commit --date=<date>`, since the work measures sensor reads a
   branch's hours from the author date of its first commit to its merge.
   `nuc branch ready` then refuses a fixup the rework left,
   a head that is no hand-off commit, and a `Measures:` line that breaks the form of the hand-off.
   It rebases the branch onto the remote's `main` where it lacks it. A rebuild that keeps the
   reviewed tree and base keeps the review
   ([NUC-main-only-via-pr §8](docs/adr/NUC-main-only-via-pr.md)); one that changes either needs
   the review of step 5, but for a fix that clause exempts. Then run the push the command names, and
   mark the pull request ready for review: on GitHub, `gh pr ready`. What `main` gains later is
   taken up by `nuc branch ready` again, and
   the review of step 5 follows it again, since the base changes. Never take `main` up by
   GitHub's "Update branch", which writes a merge into the branch.
8. Once the pull request into `main` has merged as a merge commit, take it up and drop the branch:
   on it, `nuc branch drop` refuses a branch
   `origin/main` lacks, takes up the remote's `main`, and deletes the local branch; then the
   `git push origin --delete feat/<topic>` it names.

## Repository settings

Some of this project's rules cannot be enforced by files in the repository
([NUC-main-only-via-pr §7](docs/adr/NUC-main-only-via-pr.md)). They are settings on the GitHub
repository itself, configured once by a maintainer and worth re-checking after a repository move
or transfer. They are the GitHub adapter's part; a project on another host rewrites this section
for the settings of its own host:

- a **ruleset on `main`** that requires pull requests and allows the merge method **merge commit**
  only, since squash folds the topics of a `feat/` branch into one, and rebase writes new
  commits in place of those a review saw
  ([NUC-main-only-via-pr §4](docs/adr/NUC-main-only-via-pr.md)); requires the
  <!-- required-checks begin — compared with the workflow's jobs by github/check-lists -->
  `checks`
  <!-- required-checks end -->
  of `checks.yml`, and the jobs `actions`, `rust`, `client-windows`, `client-macos`, `s3-store`,
  and `postgres-store` of `ci.yml`
  ([OPS-product-checks-in-ci-workflow §6](docs/adr/OPS-product-checks-in-ci-workflow.md))
  as required status checks: the **Checks** workflow's one job, and the Client's Windows and
  macOS jobs and the S3 and PostgreSQL stores' tests against a real store among the others (rulesets
  list checks as they report: a job by its name, a job with a matrix by one check run per entry,
  such as `build (ubuntu-latest)`, which this list then names instead of the job); requires a
  branch up to date with `main` before it merges, so that the checks see what the merge produces,
  such as two ADRs proposed in parallel under one identifier; and blocks force pushes and branch
  deletion. Nobody bypasses this ruleset, the maintainer included;
- a second **ruleset `main-review`** on `main` that requires one approval and **a review from Code
  Owners**, so the two artifacts only a human decides,
  [`docs/SPECIFICATION.md`](docs/SPECIFICATION.md) and everything under [`docs/adr/`](docs/adr/)
  ([NUC-decisions-are-proposed-then-accepted §5](docs/adr/NUC-decisions-are-proposed-then-accepted.md)),
  cannot be merged without the owner named in [`.github/CODEOWNERS`](.github/CODEOWNERS); it
  allows the merge method merge commit only, and the admin role bypasses it for pull requests
  only, so the maintainer merges their own reviewed pull request without an approval GitHub would
  refuse them
  ([DEV-maintainer-decides-agents-implement §4](docs/adr/DEV-maintainer-decides-agents-implement.md));
- enable **secret scanning with push protection**, the only mechanical backstop behind the secrets
  rule ([`AGENTS.md` §7](AGENTS.md#7-secrets)), which is otherwise carried by review alone;
- enable **private vulnerability reporting** (see [`SECURITY.md`](SECURITY.md)).
- after the first release that pushes each Server image, set the packages
  **`opamp-fleet-server`** and **`opamp-fleet-server-ha`** on `ghcr.io` to **public** and linked to
  this repository: a package a workflow publishes for the first time is private, and operators pull
  the image without an account
  ([OPS-releases-glibc-floor-installers](docs/adr/OPS-releases-glibc-floor-installers.md)).

`nuc sense repo-settings`
reads these settings through `gh` and reports each one that differs from this list. It runs on a
human's instruction ([NUC-checks-run-by-nuc §5](docs/adr/NUC-checks-run-by-nuc.md)).

## License of contributions

This project is licensed under the [Apache License 2.0](LICENSE). By submitting a contribution, you
agree that it is provided under the terms of that License, without any additional terms or
conditions
(section 5 of the Apache License 2.0). Do not submit code you are not authorised to license this
way.

## Reporting security issues

Do **not** open a public issue for vulnerabilities. Follow [`SECURITY.md`](SECURITY.md).
