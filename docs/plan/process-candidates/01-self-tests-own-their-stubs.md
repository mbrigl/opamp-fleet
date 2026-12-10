# Ticket: Each script's self-test owns its stub, and the feature arguments are held by the real `cargo`

## What to build

A change to `scripts/check-rust.sh` fails one self-test the author runs, never the pre-push gate
alone:

- The cases of `scripts/test-check-all.sh` that run `scripts/check-rust.sh` under a stub `cargo`
  move into `scripts/test-check-rust.sh`, so one stub serves them. `test-check-all.sh` keeps only
  what it decides itself, `check-rust.sh` stubbed as a whole.
- A case runs the scoped `post-quantum` pass on a small fixture workspace under the real `cargo`
  and holds the `--features` arguments it passes: a development dependency that needs the feature
  gets it, and no feature of a crate that is no direct dependency is named.
- The platform-proxy check of `check-rust.sh` gets a self-test case of its failing branch.
- `scripts/check-all.sh` run in a worktree that shares its target directory touches the
  worktree's sources first, so no build of another worktree is reused.

## Acceptance criteria

- [ ] Given a new `cargo tree` query added to `check-rust.sh` without a stub answer, when
  `scripts/test-check-rust.sh` runs, then it fails naming the query; and `test-check-all.sh` passes
  unchanged.
- [ ] Given the fixture workspace with a crate whose development dependency needs
  `post-quantum`, when the scoped pass's arguments are built, then the real `cargo` accepts them
  and the dependency's feature is on.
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
- Blocked work of `pq-one-place` changes the `post-quantum` pass; if it has landed, the fixture
  case holds what remains of the pass.

## Blocked by

- docs/plan/pq-one-place/05-one-test-build-in-the-gate.md, so it tests the gate as it stays.

## Mode

with the human. DEV-maintainer-decides-agents-implement §5 sets the cap on open unattended agent
work at zero, so no ticket may run unattended. Otherwise, the criteria are decidable by the
self-tests, and no decision of the human is open. Stop: a case that needs the real `cargo` to build
more than the fixture, or a self-test that grows by more than ten seconds, hands off with the state
written here.
