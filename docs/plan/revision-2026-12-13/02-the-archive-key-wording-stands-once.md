# Ticket: The wording of an archive-key fault stands once

## What to build

The Client and the operator tool each map `hivevm_archive::ArchiveError` to the message that
names the setting an operator fixes, `[packages] archive_key`. The two functions
`unpack_error` hold the same two sentences, letter for letter:

- `crates/fleet-agent/src/packages/install.rs`, for an artifact the Client does not unpack;
- `crates/fleet-tools/src/package.rs`, for an artifact the tool wrote and reads back.

A change of the wording lands in one and drifts from the other. `fleet-core` may name no
workspace crate but `hivevm-pki`
([DEV-ten-crates-drivers-apart](../../adr/DEV-ten-crates-drivers-apart.md)), so it cannot take
the `ArchiveError` itself. This ticket puts the two sentences in one place both programs read,
for example as constants of `fleet-core`'s package module, and leaves each program's match
where it is.

## Acceptance criteria

- [ ] Given the sentence of a wrong key and the sentence of a missing key, when a search for
      either runs over `crates/`, then each stands in one source file outside the tests.
- [ ] Given `a_key_fault_names_the_archive_key_setting` and the tool's read-back tests that
      assert `archive_key is wrong` and `the archive is encrypted`, when they run, then they
      pass unchanged.
- [ ] Given `fleet-core`, when `cargo tree -p fleet-core -e normal` runs, then it names no
      `hivevm-archive`.
- [ ] `scripts/check-all.sh` is green.

## Read first

- Touches: `crates/fleet-agent/src/packages/install.rs`, `crates/fleet-tools/src/package.rs`,
  and the module of `crates/fleet-core/src/` that takes the sentences.
- [PKG-signed-packages-and-delivery](../../adr/PKG-signed-packages-and-delivery.md), which
  names the setting.
- Evidence: the *Doubts* of #310, under *Unsure*: "The `archive_key` wording stands twice".

## Blocked by

- None (can start immediately)

## Mode

with the human.
[DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)
caps open unattended work at zero. Without that cap, the ticket would qualify: the tests decide
it, and one revert undoes it.
