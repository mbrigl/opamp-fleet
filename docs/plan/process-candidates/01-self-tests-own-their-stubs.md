# Ticket: Each script's self-test owns its stub, and the feature arguments are held by the real `cargo`

## What to build

A change to `scripts/check-rust.sh` fails one self-test the author runs, never the pre-push gate
alone:

- The cases of `scripts/test-check-all.sh` that run `scripts/check-rust.sh` under a stub `cargo`
  move into `scripts/test-check-rust.sh`, so one stub serves them. `test-check-all.sh` keeps only
  what it decides itself, `check-rust.sh` stubbed as a whole.
- A case runs `scripts/check-rust.sh` on a small fixture workspace of path crates under the real
  `cargo`, and holds the `--features` arguments it passes. Ticket 05 of `pq-one-place` removed the
  scoped `post-quantum` pass: the products' development dependencies now carry the feature, and
  what remains are the graph with the programs' feature, the runs of `fleet-pki` and `fleet-tls`
  without it, and the lints per feature. Each of these must be accepted by Cargo, and the graph
  with the programs' feature must have it on in `fleet-pki` and `fleet-tls`.
- The platform-proxy check of `check-rust.sh` gets a self-test case of its failing branch.
- `scripts/check-all.sh` run in a worktree that shares its target directory touches the
  worktree's sources first, so no build of another worktree is reused.

## Acceptance criteria

- [ ] Given a new `cargo tree` query added to `check-rust.sh` without a stub answer, when
  `scripts/test-check-rust.sh` runs, then it fails naming the query; and `test-check-all.sh` passes
  unchanged.
- [ ] Given the fixture workspace, when `check-rust.sh` runs on it whole and scoped under the real
  `cargo`, then Cargo accepts every feature argument it passes, and the graph with the programs'
  feature names the crates `fleet-pki` and `fleet-tls` bring with it; and given a fixture crate
  without a feature the script names, the run fails with Cargo's refusal.
- [ ] Given the platform-proxy check's failing input, when its case runs, then the check fails
  naming what it found.
- [ ] Given `check-all.sh` started in a worktree whose `CARGO_TARGET_DIR` is the main checkout's
  target, when it runs, then the worktree's tracked files were touched before the first build.
- [ ] `scripts/check-all.sh` passes; neither self-test runs more than a few seconds longer.

## Read first

- Touches: `scripts/test-check-all.sh`, `scripts/test-check-rust.sh`, `scripts/check-rust.sh`,
  `scripts/check-all.sh`.
- The spec's lines "`test-check-all.sh` stubs …", "the stub `cargo` cannot show …", "the
  platform-proxy check …" and "check-all in a worktree …" in
  `docs/backlog/process-candidates-of-light-revisions.md`.
- `docs/CONVENTIONS.md`: "A self-test asserts what it builds".
- Ticket 05 of `pq-one-place` (d295eb816, 8541ae4cb) removed the `post-quantum` pass; the fixture
  case holds what remains of the feature arguments.

## Blocked by

- docs/plan/pq-one-place/05-one-test-build-in-the-gate.md, so it tests the gate as it stays.

## Mode

with the human. DEV-maintainer-decides-agents-implement §5 sets the cap on open unattended agent
work at zero, so no ticket may run unattended. Otherwise, the criteria are decidable by the
self-tests, and no decision of the human is open. Stop: a case that needs the real `cargo` to build
more than the fixture, or a self-test that grows by more than ten seconds, hands off with the state
written here.
