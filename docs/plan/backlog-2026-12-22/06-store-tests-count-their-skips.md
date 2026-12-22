# Ticket: a run says how many store tests it skipped

## What to build

A test that needs a store and finds none says so in a form the runner counts. The runner prints how
many it skipped, and fails on a skip once a store is named, as `check-store.sh` does today. This
lands the third line of `docs/backlog/process-candidates-of-light-revisions.md` and deletes it.

## Acceptance criteria

- [ ] Given no S3 store named, when the checks run, then the run prints how many S3 tests skipped.
- [ ] Given an S3 store named, when a test skips anyway, then the run fails naming it.

## Read first

- Touches: `crates/fleet-server-ha/src/stores/s3.rs` and the store tests that skip,
  `scripts/check-store.sh`, `scripts/test-check-store.sh`
- DEV-tests-nextest-events-chromium.

## Blocked by

- None (can start immediately)

## Mode

unattended: decidable by the script's self-test; stop after two red gate runs on the same cause.
