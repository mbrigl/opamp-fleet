# Ticket: The four self-tests without inputs name them

## What to build

The self-tests of the build hardening check, of the action references check, and of the Protocol
Baseline check, and the fixture isolation test, carry an `# Inputs:` line. The changed mode of the
check runner then skips each on a branch that left its inputs alone, as it skips the others. CI
still runs each. All four are the project's own: none is in the template release v0.11.1.

## Acceptance criteria

- [ ] Given each of the four, when a session reads its header, then an `# Inputs:` line names the
      script it tests, the libraries under `scripts/` it sources, and each file or directory its
      fixtures copy from the repository.
- [ ] Given the fixture isolation test, when its line is read, then it names each self-test it
      runs and what those read, so that a change to any of them runs it.
- [ ] Given a branch that changed only `docs/plan/`, when `scripts/check-all.sh --changed` runs,
      then the four show as skipped.
- [ ] Given a branch that changed a named input of one of them, when the changed mode runs, then
      that one runs.

## Read first

- Touches: `scripts/test-check-build-hardening.sh`, `scripts/test-check-action-refs.sh`,
  `scripts/test-check-protocol-baseline.sh`, `scripts/test-fixture-isolation.sh`.
- The record: [NUC-checks-are-bash §6](../../adr/NUC-checks-are-bash.md);
  [OPS-actions-pinned-by-sha](../../adr/OPS-actions-pinned-by-sha.md) and
  [API-protocol-pinned-interop-checked](../../adr/API-protocol-pinned-interop-checked.md) for the
  checks they test.
- Golden path: the `# Inputs:` line of the check runner's self-test, and of the other self-tests.
- Seam: `scripts/check-all.sh --changed` on a branch; the check runner's self-test holds the
  changed mode.

## Blocked by

- None (can start immediately)

## Mode

with the human — nothing runs unattended
([DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)).
Stop: if an input list cannot be closed, because a self-test reads paths it builds at run time, the
session leaves that self-test without the line and names it in the hand-off.
