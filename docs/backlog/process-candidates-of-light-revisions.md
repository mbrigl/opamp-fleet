# Process candidates of light design revisions

**Kind:** process.

**Observed.** A light design revision files a ticket only for a finding that prevents a defect of
the product
([DEV-design-revision-light-by-default §1](../adr/DEV-design-revision-light-by-default.md)).
Each finding about a check, a convention, a script, CI, or the record goes here as one line, with
its evidence and the date of the revision that found it.

The deep revision of 2026-12-13 took up each line before it, and ticket 07 of
`backlog-2026-12-22` the lines of 2026-12-20 and 2026-12-21. Open since:

- 2026-12-26, rule to drop: the template's `ShellCheck` table of `nuc.toml` lints eleven scripts
  under `.agents/` and `.github/scripts/`, each of which the project's `Shell lint` lints too; the
  header of `scripts/check-shell-lint.sh` says so. It found nothing since 2026-12-20 that the
  `Shell lint` did not. It goes only if a template take-up keeps it out.
- 2026-12-26, convention: under Cargo 1.100 every test of the Supervisor kinds failed, because
  their harness looked for `stub_agent` beside the test binary, while the end-to-end tests
  already read `CARGO_BIN_EXE_stub_agent` (c7a9ede33, #358, whose checks took 791 s). No other
  test finds a binary of the workspace by its own path now. A convention could say that a test
  reaches such a binary by `CARGO_BIN_EXE_<name>` alone.
- 2026-12-26, checks: `the_product_checks_run_in_jobs_of_ci_yml` reads a step whose arguments come
  from a matrix as running a table's arguments; `scripts/test-check-release-build.sh` holds the
  release-build matrix instead (the review's doubt in 9f8b26a26).
- 2026-12-26, CI: the `checks` job of `checks.yml` reports the product checks passed while it skips
  them by `FLEET_GATE_SKIPS_PRODUCT`, and the ruleset of `main` must name the jobs of `ci.yml` by
  hand (9f8b26a26, OPS-product-checks-in-ci-workflow). Nothing compares the required checks with the
  jobs of `ci.yml`.
- 2026-12-26, record: no criterion of `docs/SPECIFICATION.md` names what the audit records give an
  operator. Spec `backlog-2026-12-22` claims Q-1 for them, and SEC-audit-records-chained decides
  23 clauses on them; of the tests that cite it, five cite Q-2 and one cites Q-6. A goal such as
  "Q-9 — A security decision leaves a trace" is the human's to draft
  (NUC-documents-are-fixed §2).
