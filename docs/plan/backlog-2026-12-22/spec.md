# Spec: the backlog of 2026-12-22

## Problem

Two defects and eight process findings wait in the backlog:

- A Server that fails to start after its audit record began may exit while its signer is still on
  the token, and SoftHSM2 can crash such a process. The operator then sees a crash where the log
  names a taken port.
- `supervisor audit verify` beside a running Client may report a torn line or a file that is not
  found, in a record that is whole.
- Checks that read sources by a path written into them passed without code that had moved to
  another crate. The traceability check does not read a test placed in a list under its path. A
  test that needs S3 passes when no bucket is named. Some paths of an uninstall have no test.
- Mistakes a check finds in seconds are found only by the gate before the push, a run of 5 to 13
  minutes each time. The conventions say nothing of a commit that only moves files, and carry a
  rule for skills this project does not write.

## Solution

- A Server whose start fails ends with its exit code and its reason, never with a crash.
- An operator who verifies a Client's record while it runs gets the record's true state.
- A check that reads sources by path fails on a crate it neither reads nor exempts. The
  traceability check reads a test wherever an ADR places it. A run says how many store tests it
  skipped. The uninstall's remaining paths have tests.
- A contributor runs the fast checks on a staged change in seconds, before the commit.
- The conventions name moves as the one exception to "no commit red alone", and drop the rule for
  skills.

## Existing behaviour

- The shutdown's close of the audit record waits for the signer (#353). A failed start exits by
  `process::exit` without the close. `the_shutdowns_close_waits_for_the_signer_to_end` pins the
  close.
- `server audit-verify` reads a record again before it reports a break; the Client's command reads
  it once. The tests of both commands pin what a whole record and a broken one report.
- The four path-bound checks, the traceability check and the store check pass on `main` today and
  must stay green. Their self-tests pin what they decide.
- The pre-commit hook is the template's and stays as it is.

## Goals served

- Q-1 (an audit record an operator can trust), G-10 (an uninstall that is tested end to end).
- The process tickets serve no criterion. They serve the quality bar of
  [`AGENTS.md` §5](../../../AGENTS.md#5-quality-bar--definition-of-done), and the human chose them
  on 2026-12-22.

## User stories

1. As an operator, I want a Server that cannot start to exit with its reason, so that a service
   manager does not report a crash.
2. As an operator, I want `supervisor audit verify` to give the same answer whether the Client
   runs or not, so that I do not chase a break that is none.
3. As a maintainer, I want a check to fail on a crate it does not read, so that moving code does
   not hide it from the check.
4. As a maintainer, I want the traceability check to find a test wherever an ADR places it, so
   that a stale placement fails.
5. As a maintainer, I want a run to say how many store tests it skipped, so that a green run
   without a store is not read as a tested store.
6. As a maintainer, I want the uninstall's remaining paths under test, so that a regression in
   them fails locally.
7. As a contributor, I want the fast checks on my staged change in seconds, so that a mistake does
   not cost a gate run.

## Implementation decisions

- A failed start after the audit record began goes through one path that closes the record
  before the exit. The HA program's exits are looked at too.
- The Client's verify reads the record once more where the first read breaks or misses a listed
  file, as the Server's does.
- Each path-bound check lists the crates of the workspace and fails on one it neither reads nor
  names as exempt.
- The traceability check reads a test listed under a path as it reads "`name` in `path`". A
  placement the check then finds stale in an accepted ADR is listed for the next normalization
  and kept from failing until then, as the human decides.
- A store test that skips says so in a form the runner counts, and the runner prints the count.
- The fast checks on a staged change are one project script. The conventions tell a contributor
  to run it before a commit. No template file changes.
- The conventions: a commit that only moves files may be red alone, and its message says so; the
  rule "A skill points at the runner's sensor line" goes.
- The backlog line on Windows and macOS faults goes: CI stays the place for those platforms (the
  human's choice of 2026-12-22).

## Testing decisions

- The Server's failed start: an end-to-end test of the binary with a taken port, as the program
  tests start it, with a signer that holds the token past the exit.
- The Client's verify: a test that appends to the record during the verify, as the Server's
  `verify_in` test does.
- The checks: their self-tests, with a fixture crate the check neither reads nor exempts.
- The uninstall: the Supervisor process tests and the Engine tests, with a fake second service.

## Out of scope

- A change to the template's hooks, skills or scripts that the template pins.
- Running Windows or macOS locally.
- The idea of host and service secrets, which stays in the backlog.

## ADR impact

- SEC-audit-records-chained binds tickets 01 and 02. PKG-uninstall-explicit-until-put-back binds
  ticket 05. DEV-tests-nextest-sensor-chromium and the toolchain ADRs bind 03, 04 and 06.
- No new ADR: each ticket keeps a decision in force, and the conventions are the project's own
  document.
