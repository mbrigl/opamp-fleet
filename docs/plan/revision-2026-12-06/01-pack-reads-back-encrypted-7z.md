# Ticket: `package pack` hands out no encrypted 7z that does not open

## What to build

On 2026-12-05 one run of `scripts/check-all.sh` failed in
`package::tests::a_packed_7z_opens_with_the_archive_key_and_not_without_it`
(`crates/fleet-tools/src/package.rs`), in the run with `post-quantum`. The artifact `pack` had just
written with an archive key did not open: `cannot read the archive: Other("Broken or unsupported
archive: no Header")`. 400 runs afterwards passed. The salt and IV of an encrypted 7z are drawn at
random, so the guess is that one value in a few hundred writes or reads a header that does not
open. Nothing has checked the guess.

If the guess holds, an operator can publish a Package whose artifact no Client opens. Every
Client that receives it fails the install, and the operator learns it only from the fleet. This
ticket closes that path whatever the cause:

- reproduce the failure, by packing and opening many encrypted 7z archives in a loop with the
  crate's own code, and name its cause: `pack_7z`, `fleet_util::archive::extract_7z`, or
  `sevenz-rust2` 0.27 with `aes256`;
- fix the cause where it is in this project's code, or take a release of `sevenz-rust2` that
  fixes it. A cause in `sevenz-rust2` without a fix is reported upstream, and the ticket names the
  report;
- in every case, `opamp-fleetctl package pack --format 7z` opens the artifact it wrote with the
  key it was given, through `fleet_util::archive` as the Client does, before it prints the
  SHA-256. One that does not open is deleted and the command fails, naming the file.

The entry `docs/backlog/packed-7z-test-fails-rarely.md`, the source of this ticket, is deleted in
the same commit that files it.

## Acceptance criteria

- [ ] Given a 7z that `pack` wrote with an archive key and that `fleet_util::archive` cannot open
      with that key, when `pack` finishes, then it exits non-zero, names the artifact, and leaves
      no artifact at the path it printed.
- [ ] Given a program and an archive key, when `pack --format 7z` runs and succeeds, then the
      artifact opens with that key through `fleet_util::archive` and yields the program's bytes.
- [ ] Given the reproduction loop of the hand-off, when it runs, then the hand-off states how many
      archives it packed, how many failed to open before the fix and after it, and the cause it
      found, or that it found none.
- [ ] Given the test `a_packed_7z_opens_with_the_archive_key_and_not_without_it`, when the
      workspace's tests run in both builds, then it passes unchanged.

## Read first

- Touches: `crates/fleet-tools/src/package.rs` (`pack_7z`, the `Pack` command),
  `crates/fleet-util/src/archive.rs` (`extract`, `extract_7z`), `Cargo.toml` and `Cargo.lock`
  only if `sevenz-rust2` moves
- The backlog entry `docs/backlog/packed-7z-test-fails-rarely.md` as it stood at the revision of
  2026-12-06
- `docs/CONVENTIONS.md`: *A test fails where what it decides is gone*
- The golden path: the existing tests of `pack` in `crates/fleet-tools/src/package.rs`; the seam
  for the read-back is the `pack` function those tests call

## Blocked by

- None (can start immediately)

## Mode

with the human: the cause is unknown, and if it lies in `sevenz-rust2` the human decides whether
to wait for its release, patch it, or keep the read-back alone. The session stops and hands off
after two hours of reproduction without a failure, with the loop and its count in the hand-off.
