# Ticket: Every crate the Client builds from is tested on macOS and Windows

## What to build

`scripts/check-client-platform.sh` names by hand the crates it tests on macOS and Windows. The
`client-macos` and `client-windows` jobs of `.github/workflows/checks.yml` run it. `opamp` was
missing from that list until 88df16920. Once it joined, its tests failed in five CI runs of
#258, on macOS twice and on Windows three times. The causes were a held socket that did not
refuse on macOS and a loopback address macOS lacks. A transient `Pending`, Windows buffer
auto-tuning and a close reset on Windows failed too.

`fleet-core` is still missing, although `fleet-agent` depends on it.

The script derives the crates it tests from `cargo metadata`: `fleet-agent` and every workspace
crate it depends on. A crate that only the Server builds stays out. Its self-test decides the
derivation on a fixture workspace.

## Acceptance criteria

- [ ] Given the workspace, when the script lists the crates it tests, then the list holds
  `fleet-agent`, `fleet-util`, `opamp` and `fleet-core`, and no Server crate.
- [ ] Given a fixture in which the Client gains a workspace dependency, when the self-test runs the
  derivation, then the new crate is tested without an edit of the script.
- [ ] Given a push on the human's instruction, when `client-macos` and `client-windows` run, then
  both are green, or each failing test is named in the hand-off with its platform.

## Read first

- Touches: `scripts/check-client-platform.sh`, its self-test under `scripts/`,
  `.github/workflows/checks.yml`
- `docs/CONVENTIONS.md`, "A test asks only what every platform its crate's CI runs on gives".
- The hand-off `.scratch/swb-19b-windows-close.md`, for the failures #258 met, where it is still
  on the machine.

## Blocked by

- None (can start immediately)

## Mode

with the human: the proof is a CI run on macOS and Windows, which needs a push, and a push waits
for the human's instruction. `fleet-core`'s tests may fail on a runner. Each failure is a finding
for the hand-off, not a test to skip.
