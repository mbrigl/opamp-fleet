# The test of fleet-agent without a wrapped kind repeats the default pass where no kind exists

**Kind:** idea. Of the four check cycles recorded on 2026-12-09, this is the only one that is quick
to change and pays at once.

**Observed.** `scripts/check-rust.sh` lints `fleet-agent` once per wrapped kind and once without
any, and runs `cargo test -p fleet-agent --locked --no-default-features`. On `main`,
`crates/fleet-agent/Cargo.toml` declares `default = []` and no kind, so the lint and the test
without a kind build and run the same code as the default pass. They do it under `cargo test`,
its tests as threads of one process, and with a feature unification of their own, so with a
build of their own. The pass that failed once in `enrolment_e2e` on 2026-12-09 was this one
(`enrolment-e2e-fails-once-under-the-full-check.md`). The pass means something only on a branch
whose `fleet-agent` declares a kind, such as the `feat/` branches.

**Idea.** Run the lint without a kind and the test without a kind only when the kinds list of
`scripts/check-rust.sh` is not empty. On `main` both fall away; on a branch with a kind both run as
today. The change is one condition in the script and a case in `scripts/test-check-rust.sh`.

**Where.** `scripts/check-rust.sh` (the loop over `kinds` and the test after it) and its
self-test. The decision it changes is
[DEV-local-checks-scope-affected-crates §6](../adr/DEV-local-checks-scope-affected-crates.md),
which names the lint per kind and the test without any; an ADR that supersedes it records the
condition. CI keeps running the script without `--changed` and gains the same condition.

**Not verified.** The time it saves. The estimate is one to three minutes per run of
`fleet-agent` or a crate it depends on: a build and a test run of about 2000 tests.
