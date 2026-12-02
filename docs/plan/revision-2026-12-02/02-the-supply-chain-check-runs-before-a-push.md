# Ticket: The supply-chain check runs in the development container before a push

## What to build

`scripts/check-deny.sh` checks both lockfiles, `Cargo.lock` and `fuzz/Cargo.lock`. Without
`cargo-deny` it says so and skips, except in CI. The development container does not install
`cargo-deny`, so `scripts/check-all.sh` skipped it on every local run.

In #258, aa70d7fa1 moved the yanked `sha2` 0.11.2 to 0.11.3 in `Cargo.lock` alone. The audit job
then failed on `fuzz/Cargo.lock` (run 46770393715), and 848f1b191 followed. A local run of
`check-deny.sh` would have refused the first commit.

`.devcontainer/devcontainer.json` installs `cargo-deny` at a pinned version, as it installs
`cargo-xwin`. The version is the one `.github/workflows/audit.yml` installs.

## Acceptance criteria

- [ ] Given a rebuilt development container, when `scripts/check-all.sh` runs, then the
  supply-chain check runs on both lockfiles and does not print its skip line.
- [ ] Given a worktree at aa70d7fa1, when `scripts/check-deny.sh` runs in the container, then it
  fails on `fuzz/Cargo.lock`.
- [ ] Given the container and the audit job, when their `cargo-deny` versions are read, then they
  are the same.

## Read first

- Touches: `.devcontainer/devcontainer.json`, `.github/workflows/audit.yml`,
  `scripts/check-deny.sh`
- The ADR that decides the supply chain's checks, through `scripts/sensor-binding-adrs.sh`.

## Blocked by

- None (can start immediately)

## Mode

with the human: the development container is the harness the human keeps, and its rebuild is
the proof. The advisory database is fetched from the network on each run.
