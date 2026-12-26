# OPS-product-checks-in-ci-workflow: The checks that build the product are declared in nuc.toml and run in jobs of their own of the ci.yml workflow, which is no gate, while the checks job skips them

- **Status:** 🟢 accepted
- **Date:** 2026-12-26
- **Deciders:** Markus Brigl
- **Applies to:** the `[[check]]` tables of `nuc.toml` that build the product and its `not_gates` key, the jobs `rust`, `client-windows`, `client-macos`, `s3-store`, `postgres-store` and `actions` of `.github/workflows/ci.yml`, the gate step of `.github/workflows/checks.yml`, the scripts those checks run, and the required checks of `CONTRIBUTING.md`

## Context

**What template release v0.15.0 takes away.** Until v0.14.5 the runner `scripts/check-all.sh` held
the one list of checks. Its own lines marked the checks that build the product. In CI the runner
skipped them in the `checks` job, and each ran in a job of its own of `checks.yml` by
`bash scripts/check-all.sh --only "<label>"`. Template release v0.15.0 removes the runner. `nuc`
0.12.0 runs the template's list itself, and a project declares its own checks as `[[check]]`
tables of `nuc.toml`. A declared check is a program and fixed arguments. It takes no variable, and
`nuc gate` passes it no mode.

**What the rule github/check-lists holds from v0.15.0.** `nuc` 0.13.0 holds every job of a
workflow under `.github/workflows/` to one step, `nuc gate --ci "$INTO" "$BASE" "$HEAD_SHA"`, and to
no script of its own. A workflow that `nuc.toml` names under `not_gates` is exempt, as a
`# Not a gate:` line of the runner exempted one. `checks.yml` itself cannot be named there. A trial
on a copy of this repository on 2026-12-25 confirmed the refusal: each of the jobs `rust`,
`client-windows`, `client-macos`, `s3-store`, `postgres-store` and `actions` failed with
`[github/check-lists:inline]`, `rust` also with `:direct`. `nuc gate --ci` cannot stand in for them
either. It runs the whole list in each job, it takes no label, and a job on Windows keeps its step
from counting.

**What must stay.** The Definition of Done of `AGENTS.md` asks that a change builds, tests and
lints locally, so the hooks run the product's checks through `nuc gate`. CI runs the whole
workspace, the Client on Windows and macOS, and the stores against a real S3 and PostgreSQL on
every pull request. The repository's ruleset requires those jobs by their names. On 2026-12-25 the
human chose to move the jobs into `ci.yml` and to keep github/check-lists on.

## Decision

We will run the product's checks in CI in jobs of their own of `ci.yml`, and declare them in
`nuc.toml` for the local gate.

1. **Declared.** `nuc.toml` must declare each check that builds the product as a `[[check]]` table,
   with the label the runner gave it.
   - The labels are `Build, test and lint`, `Client on its platform`, `Release build of the
     Client`, `Release build of the Server`, `Release build of the HA Server`, `Glibc floor of the
     Client`, `Supply chain`, `Fuzzing`, `Interop with opamp-go and the Collector`, `Service smoke
     test`, `G-20 failover and load`, `S3 store` and `PostgreSQL store`.
   - So `nuc gate` runs them locally, and the hooks run them with it.
2. **Skipped in the checks job.** The gate step of the `checks` job must set the environment
   variable `FLEET_GATE_SKIPS_PRODUCT` to `1`.
   - Each script of clause 1 must then print `skipped — a job of its own runs it in CI` and exit
     0, before it does anything else.
   - No other step and no other job may set the variable.
3. **Jobs of their own.** The `ci.yml` workflow must hold the jobs `rust`, `client-windows`,
   `client-macos`, `s3-store`, `postgres-store` and `actions`, under these names.
   - Each job must run its script by one step `bash scripts/<script> [<argument>...]`, as the
     declared check names it, without the variable of clause 2.
   - The other checks of clause 1 keep their jobs and their workflows. These are the release
     builds, the glibc floor, the supply chain, the fuzzing, the interop, the service smoke test
     and the G-20 checks.
4. **Triggers.** The `ci.yml` workflow must run on every pull request, on `main` after each merge,
   by hand, and once a week, as `checks.yml` does.
5. **Not a gate.** `nuc.toml` must name under `not_gates` each workflow but `checks.yml`.
   - These are `ci.yml`, `audit.yml`, `fuzz.yml`, `g20.yml`, `interop.yml`, `service-smoke.yml`
     and `release.yml`.
   - `checks.yml` must hold the `checks` job alone.
6. **Required checks.** The markers `required-checks` of `CONTRIBUTING.md` must name the `checks`
   job alone, as github/check-lists holds them to the jobs of `checks.yml`.
   - The ruleset must still require the jobs of clause 3, by their names.
   - `CONTRIBUTING.md` must name them outside the markers.

**Out of scope:**

- what each script checks, which the ADRs of its topic decide;
- how the Rust check scopes its local run, which DEV-local-gate-scopes-affected-crates decides;
- the self-tests of the scripts, which `nuc.toml` declares as checks of the gate and the `checks`
  job runs;
- the release workflow, which publishes and stays no gate.

## Latitude

The steps before a job's script, such as the install of a toolchain or a store, are each job's
own. A job may run a matrix, as the release builds do.

## Alternatives considered

- **Turn github/check-lists off and keep the jobs in `checks.yml`.** The notes of v0.15.0 allow it
  until `nuc` reads `not_gates`. It also turns off the comparison of the required checks with the
  jobs. With `nuc` 0.13.0 the key exists, so the rule stays on.
- **Run `nuc gate --ci` in every job of `checks.yml`, with a variable that selects the one product
  check.** Each job would run the template's whole list again. A job on Windows keeps the step
  from counting, so `client-windows` would still fail the rule.
- **Do not declare the product checks.** CI would run them, and the local gate would build and
  test nothing. The Definition of Done asks for both.
- **A new workflow beside `ci.yml`.** It would hold the same jobs under another file. The human
  chose `ci.yml`, which already builds the product.
- **Stay on template release v0.14.5.** `nuc` would keep the runner, and the project would miss
  every later release of the template.

## Sources / Prior art

- The notes of NUC template release v0.15.0, *What a project acts on beyond the steps*, and of
  nuc-tools v0.12.0 and v0.13.0, *Upgrading*: <https://github.com/hivevm/nuc/releases/tag/v0.15.0>,
  <https://github.com/hivevm/nuc-tools/releases/tag/v0.13.0>.
- The README of nuc-tools v0.13.0, sections on `nuc.toml` and `nuc gate`, and
  `nuc explain github/check-lists` and `nuc explain checks/declared` of nuc 0.13.0.
- The trial of `nuc upgrade v0.15.0` and `nuc check` on a copy of this repository, 2026-12-25.

## Consequences

- Positive: the rule github/check-lists stays on, and with it the comparison of the required
  checks.
- Positive: the jobs keep their names, so the ruleset keeps requiring them.
- Positive: locally `nuc gate` runs every check the runner ran, the product's included.
- Negative: the `checks` job reports the product checks as passed while it skips them. The jobs of
  `ci.yml` are what decides them.
- Negative: the weekly run of `ci.yml` also builds the release programs, which only ran on a pull
  request and on `main` before.
- Negative: CI's run differs from `nuc gate` in one variable, which clause 2 confines to one step.
- Follow-ups: a later `nuc` that runs one declared check by its label in CI would let the jobs run
  `nuc gate` instead of their scripts.

## Enforcement

The test `the_product_checks_run_in_jobs_of_ci_yml` in
`crates/fleet-tools/tests/product_checks.rs`
cites this ADR with a `Verifies:` marker. It reads `nuc.toml`, the workflows, `CONTRIBUTING.md`
and the scripts, and asserts:

- each label of clause 1 as a `[[check]]` table;
- each such table's script among the steps of clause 3, or of the workflows the clause names;
- that the gate step of `checks.yml` sets the variable of clause 2, and no other step does;
- that each script of clause 1 skips on the variable before anything else;
- the jobs and the triggers of clauses 3 and 4;
- the `not_gates` of clause 5, and the one job of `checks.yml`;
- the markers of clause 6.

The rule github/check-lists of `nuc check` holds the rest of clause 5 and clause 6.
