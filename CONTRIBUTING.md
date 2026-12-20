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
   [`scripts/check-all.sh`](scripts/check-all.sh) locally before pushing
   ([§5](AGENTS.md#5-quality-bar--definition-of-done)). It runs the same checks CI runs on every
   pull request, and the repository's git hooks run them for you ([Git hooks](#git-hooks)). They
   need bash 4.4 or later and coreutils, already in the Dev Container. The shell lint
   additionally needs [ShellCheck](https://www.shellcheck.net), which the Dev Container installs;
   elsewhere it skips itself where that is missing, and CI runs it always. The tests of the
   bundled UI need Chromium, which the Dev Container installs and CI's runner carries; elsewhere
   they fail until it is installed ([README](README.md), "Test"). On macOS, whose bash
   is 3.2, install a current one, such as Homebrew's. On Windows they run under Git Bash in a
   clone made with `git clone -c core.symlinks=true`, so that `.claude/skills/` holds links and
   not copies; links need the Developer Mode of Windows. `ln -s` makes a link there under
   `MSYS=winsymlinks:nativestrict`; without such a setting it copies, and the documentation check
   refuses the copy.
3. **Open a pull request** against `main` and fill in the PR template.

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
                      # serial group DEV-tests-nextest-events-chromium names, empty while no test needs it
crates/               # the libraries hivevm-opamp, hivevm-opamp-connect, hivevm-transport, hivevm-tls,
                      # hivevm-pki, hivevm-nofollow, hivevm-archive · fleet-core · fleet-server ·
                      # fleet-agent · fleet-tools
config/               # annotated example configuration files (server.toml, supervisor.toml)
packaging/            # what the release packs with: Linux maintainer scripts, WiX, Containerfile
fuzz/                 # the fuzz targets of every parser that reads untrusted bytes
interop/              # the Go side of the interop check against opamp-go
observability/        # the development observability stack, run on the host
scripts/check-all.sh  # runs the checks, sensors, and self-tests, as the hooks and CI do; with
                      # --changed, the Rust checks cover the affected crates only
scripts/check-*.sh    # checks: each fails on what breaks a rule
scripts/sensor-*.sh   # sensors: report for the reviewer; sensor-repo-settings.sh,
                      # sensor-work-measures.sh, sensor-release-notes.sh, and
                      # sensor-red-commits.sh run by hand
scripts/test-*.sh     # self-tests of the checks, the sensors, the hooks, and the scripts run by
                      # hand
scripts/lib/          # what the scripts share: the bash floor (bash.sh), the ADR header (adr.sh),
                      # the findings of a check (check.sh), git (git.sh), the root a script
                      # reads (root.sh): every scripts/*.sh but the self-tests and check-all.sh
                      # takes it, as check-shell.sh checks; the plain rules (rules.sh), the
                      # scope of a local Cargo check (scope.sh), the self-tests (selftest.sh),
                      # the ticket path (ticket.sh)
scripts/fixtures/     # the cases of a check as a table, which its self-test reads
scripts/*.sh          # run by hand: the dev tools, and steps 7 and 8 of the integration
                      # branches, ready-for-main.sh and drop-merged-branch.sh
.githooks/            # git hooks: nothing lands on main locally; checks before a commit, a merge,
                      # and a push
.github/workflows/    # checks.yml runs the checks; review-binding.yml reads each pull request's
                      # hand-off; the project's build, release, interop, fuzz, and smoke workflows
.github/              # Dependabot, issue & pull request templates, code owners
.devcontainer/        # the Dev Container definition
.vscode/              # shared editor settings
.agents/skills/       # the procedures of AGENTS.md as Agent Skills, one directory each
.claude/              # pointers for Claude Code to AGENTS.md and the skills; its permissions
.editorconfig         # editor-neutral formatting baseline
.gitattributes        # LF everywhere, and the ADR index merged by its driver
.gitignore            # what git leaves out, .scratch/ for session artifacts among it
```

A script `scripts/*.sh` of the project, other than its self-tests, takes its root as the
template's do ([NUC-checks-are-bash §9](docs/adr/NUC-checks-are-bash.md)): it reads its own
repository, or another one only as `--root <dir>`, through `enter_root` of `scripts/lib/root.sh`,
and `rest_args` refuses an argument it does not read. The rule `shell/root` of
`scripts/check-shell.sh` fails on one that does not. The rule `shell/mode` fails on a tracked
script `scripts/*.sh` or `.agents/skills/<name>/*.sh` whose mode in the index is not 100755
([NUC-checks-are-bash §9](docs/adr/NUC-checks-are-bash.md)).

## Dev Container

The environment is [`.devcontainer/devcontainer.json`](.devcontainer/devcontainer.json): a
prebuilt base image with Dev Container Features, pinned in the committed `devcontainer-lock.json`,
and VS Code extensions on top — no Dockerfile.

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

This Dev Container preinstalls the **Claude Code** and **Mistral Vibe** VS Code extensions (see
[`.devcontainer/devcontainer.json`](.devcontainer/devcontainer.json)); other agents (OpenAI Codex,
Cursor, OpenCode, GitHub Copilot) work too once you add them.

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
`claude_code.api_request` carries the tokens of each call. The tokens of a hand-off's `Measures:`
line come from there, or from `nuc measure` of
[hivevm/nuc-tools#81](https://github.com/hivevm/nuc-tools/issues/81).

## Git hooks

Git does not version its hooks, so the repository keeps them under [`.githooks/`](.githooks/).
They hold for every agent and every human. The Dev Container enables them, with the merge
settings they rely on, on every start; outside it, run once per clone:

```sh
git config core.hooksPath .githooks
git config merge.ff false
git config pull.ff only
git config merge.adr-index.driver '.githooks/merge-adr-index %O %A %B %S %X %Y'
```

`merge.ff false` makes every merge a merge commit, so that any merge on `main` is a merge commit
the `pre-merge-commit` hook refuses, and any other merge one it gates; a fast-forward would make
no commit and run no hook. A `feat/` branch carries no merge commit
([NUC-main-only-via-pr §5](docs/adr/NUC-main-only-via-pr.md)), and the hook refuses one there
too: it moves forward only by `git merge --ff-only`, which overrides the setting. `pull.ff only`
keeps a pull from then making a merge. Without the two settings the hooks still hold: a
fast-forward skips the documentation check of `pre-merge-commit`, and the push still gates what it
brought. The merge driver of the ADR index keeps the rows both sides add and stops on its prose
([`.githooks/merge-adr-index`](.githooks/merge-adr-index)); without it, every row two branches
append conflicts.

| Hook | Refuses | Bypassed by |
|---|---|---|
| `reference-transaction` | moving the local `main` to a commit `origin/main` lacks: by a commit, merge, cherry-pick, reset, or `git branch -f`. It lets through `git merge --ff-only origin/main`, a reset to it, `git fetch origin main:main`, a write of `main` where it already is, and a deletion. Needs git 2.28 or later. | running git without the hooks (`git -c core.hooksPath=/dev/null`), or moving `origin/main` by hand; not by `--no-verify` |
| `pre-commit` | a commit on `main`; any other commit while `scripts/check-docs.sh` or `scripts/check-comment-width.sh --worktree HEAD` is red on the working tree; the conclusion of a conflicted merge on a `feat/` branch, and elsewhere while `scripts/check-all.sh --changed` is red | `--no-verify` |
| `pre-merge-commit` | a merge on `main` or on a `feat/` branch; a merge into any other branch while `scripts/check-docs.sh` is red | `--no-verify` |
| `pre-push` | a push to the remote's `main`, a deletion included; any other push while `scripts/check-all.sh --changed` is red, except one that only deletes, and one from a clean working tree whose tree the checks passed on before, as after a rework that only regroups | `--no-verify`, as the claim on a ticket does ([NUC-main-only-via-pr §6](docs/adr/NUC-main-only-via-pr.md)); a tree written by hand into `checks-green-trees` of the git directory |

With `--changed`, the self-tests of what the branch left untouched since `main` are skipped; CI runs
every one before anything reaches `main`. In that mode, `scripts/check-rust.sh` also builds, tests
and lints only the affected crates, those the branch changed and those that depend on them, and
`scripts/check-release-build.sh` builds a program only when it or a crate it links changed, or
when the run is whole: on `main`, without a merge base, or for a change to the root `Cargo.toml`,
`Cargo.lock`, `rust-toolchain.toml`, `.cargo/`, the script or a library it sources. CI checks the
whole workspace and builds both programs
([DEV-local-pq-tests-what-differs](docs/adr/DEV-local-pq-tests-what-differs.md)).
A bypass is a deliberate act, not a default;
[NUC-main-only-via-pr §6](docs/adr/NUC-main-only-via-pr.md) says when an agent may. Each refusal
says what to do instead.
[`scripts/test-git-hooks.sh`](scripts/test-git-hooks.sh) exercises every row.

## Integration branches

A change reaches `main` through a pull request. Several branches may integrate first on a
`feat/` branch, each rebased onto it, and it stays the human's to rework until its pull request
into `main` merges ([NUC-main-only-via-pr §5](docs/adr/NUC-main-only-via-pr.md)). A `feat/`
branch carries no merge commit. Each step waits for a human's instruction
([NUC-main-only-via-pr §2](docs/adr/NUC-main-only-via-pr.md)).

1. Start it at the remote's `main`: `git fetch origin`, then
   `git switch -c feat/<topic> origin/main`.
2. Integrate a reviewed branch linearly. On it, `git rebase feat/<topic>`; then, on the `feat/`
   branch, `git merge --ff-only <branch>`, which moves it forward to the rebased commits. A
   rebase that stops on a conflict goes on, once resolved and staged, with
   `git rebase --continue`. The push of step 6 runs the checks. The branch's hand-off draft stays
   under `.scratch/` of the main checkout for the description of step 6. The dispatching session
   copies a ticket's draft there as `.scratch/<spec>-<NN>-<slug>.md` before it removes the
   ticket's worktree, as the `work-tickets` skill says.
3. Or test it in the pipelines first, so that they run what the local gate cannot, such as
   another platform or a service
   ([NUC-main-only-via-pr §5](docs/adr/NUC-main-only-via-pr.md)). Rebase it onto the `feat/`
   branch as in step 2, push both, and on the branch
   `gh pr create --base feat/<topic> --body-file .scratch/<hand-off>.md`. Once it is green, move
   the `feat/` branch forward to it by `git merge --ff-only` as in step 2, and push it. GitHub
   marks the pull request merged only when its current head reaches the base. If the `feat/`
   branch moved since the pull request opened, rebase the branch onto it again, push it with
   `git push --force-with-lease`, and wait for green before the fast-forward. Never merge it by
   `gh pr merge` or the web interface, which write a merge commit or new commits. Never use
   GitHub's "Update branch", which writes a merge; only "Update with rebase" keeps it linear.
4. Rework it as often as needed: rebase it, regroup its commits, or drop what did not hold,
   with `git rebase -i --autosquash`. `--autosquash` folds in the fixups a review leaves, as the
   `review` skill says. A pull request still open against the `feat/` branch is rebased onto the
   rework.
5. After a rework, review the whole branch at its head
   ([`AGENTS.md` §5](AGENTS.md#5-quality-bar--definition-of-done)) and name that commit on the
   `Reviewed at:` line of the pull request of step 6, which
   [`review-binding.yml`](.github/workflows/review-binding.yml) reads on every push and edit.
6. Test it in the pipelines: `git push -u origin feat/<topic>`, then open a draft pull request,
   `gh pr create --draft --base main --body-file .scratch/<hand-off>.md`, which runs them on every
   push against what the merge into `main` would produce. Its description is the hand-off of the
   whole branch: it gathers the summaries, the doubts, and what a derived project acts on from the
   hand-off drafts of the branches it integrates, which step 2 keeps under `.scratch/`. A branch
   kept without a pull request, such as an experiment, runs them by hand:
   `gh workflow run checks.yml --ref feat/<topic>`. A rework already pushed goes out with
   `git push --force-with-lease`.
7. Make the pull request ready. First rebuild the branch on `main` as one commit per topic:
   `git fetch origin`, then `git rebase -i --autosquash origin/main`. A topic that changes ADRs
   carries them in a commit of ADRs only, before its code. Each topic's message names the work it
   folds, such as the tickets and the reviewed branches.
   [`scripts/ready-for-main.sh`](scripts/ready-for-main.sh) then refuses a fixup the rework left,
   and rebases the branch onto the remote's `main` where it lacks it. The rebuild is a rework, so
   the review of step 5 follows; then the push the script names, and `gh pr ready`. What `main`
   gains later is taken up by the script again, and the review of step 5 follows it again. Never
   take `main` up by GitHub's "Update branch", which writes a merge into the branch.
8. Once the pull request into `main` has merged as a merge commit, take it up and drop the branch:
   on it, [`scripts/drop-merged-branch.sh`](scripts/drop-merged-branch.sh) refuses a branch
   `origin/main` lacks, takes up the remote's `main`, and deletes the local branch; then the
   `git push origin --delete feat/<topic>` it names.

## Repository settings

Some of this project's rules cannot be enforced by files in the repository
([NUC-main-only-via-pr §7](docs/adr/NUC-main-only-via-pr.md)). They are settings on the GitHub
repository itself, configured once by a maintainer and worth re-checking after a repository move
or transfer:

- a **ruleset on `main`** that requires pull requests and allows the merge method **merge commit**
  only, since squash folds the topics of a `feat/` branch into one, and rebase writes new
  commits in place of those a review saw
  ([NUC-main-only-via-pr §4](docs/adr/NUC-main-only-via-pr.md)); requires the
  <!-- required-checks begin — compared with the workflow's jobs by scripts/check-docs.sh -->
  `docs`, `traceability`, `devcontainer`, `actions`, `sensors`, `shell`, `rust`,
  `client-windows`, `client-macos`, `s3-store`, and `postgres-store`
  <!-- required-checks end -->
  jobs as required status checks: every job of the **Checks** workflow, the Client's Windows and
  macOS jobs and the S3 and PostgreSQL stores' tests against a real store among them (rulesets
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

[`scripts/sensor-repo-settings.sh`](scripts/sensor-repo-settings.sh) reads these settings
through `gh` and reports each one that differs from this list. It runs on a human's
instruction ([NUC-checks-are-bash §7](docs/adr/NUC-checks-are-bash.md)).

## License of contributions

This project is licensed under the [Apache License 2.0](LICENSE). By submitting a contribution, you
agree that it is provided under the terms of that License, without any additional terms or
conditions
(section 5 of the Apache License 2.0). Do not submit code you are not authorised to license this
way.

## Reporting security issues

Do **not** open a public issue for vulnerabilities. Follow [`SECURITY.md`](SECURITY.md).
