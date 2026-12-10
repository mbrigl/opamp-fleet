# Spec: The process candidates of the light revisions, triaged into tickets

## Problem

Light design revisions file each finding about a check, a convention, a script, CI or the record
as one line of the backlog entry `process-candidates-of-light-revisions.md`. Since 2026-12-06 it
has grown to 26 lines. Several describe the same failure seen again: self-tests that stub `cargo`
and pass while the real workspace fails, a sensor that reads a moved test as new, an ADR whose
*Enforcement* names a test that does not exist, review findings about comment width. Each recurs
because no check holds it.

## Solution

The human chose on 2026-12-10 to triage the lines into a few bundled tickets rather than one
ticket per line. After them, a recurring failure of the entry is caught by a check or stated as a
convention; the lines that belong to the template's fixed base are kept as template findings, and
the lines the post-quantum work makes moot leave the entry with it.

The triage, line by line of the entry (dates as they stand there):

| Line | Kind | Goes to |
|---|---|---|
| port method with no default answer (12-06) | convention | ticket 04 |
| rustls configuration for reqwest offers ALPN reqwest does not speak (12-06) | test | ticket 04 |
| SoftHSM skip check in the default build alone (12-06) | check | after `pq-one-place`: kept or dropped there |
| `x509-cert` 0.3 checked by name (12-06) | check | `pq-one-place` |
| check-all in a worktree builds another worktree's code (12-06) | tooling | ticket 01 |
| spec rule "existing tests pass unchanged" (12-06) | plan writing | template finding |
| "older release" instances of `instances.rs` are this build (12-06) | convention | ticket 04 |
| `oldest_server` of an additive migration (12-06) | convention | ticket 04 |
| cost of the `post-quantum` pass (12-06, 12-07) | check cost | `pq-one-place` |
| release artifacts with `post-quantum`, the store checks and others without (12-06) | check | `pq-one-place` |
| the Packages tab's JavaScript never executed (12-06) | test | stays in the backlog: it needs a browser or JS runner the Dev Container lacks, a decision of its own |
| an *Enforcement* names a test file without such a test (12-06) | check | ticket 02 |
| `test-check-all.sh` stubs `check-rust.sh`'s `cargo` (12-07, 12-10) | self-test | ticket 01 |
| a spec that changes a file names the tests reading it (12-07) | plan writing | template finding |
| `Measures:` lines read `tokens -` (12-07, 12-10) | measures | template finding |
| the timed-waits sensor reads a moved test as added (12-10) | sensor | ticket 02 |
| accepted ADRs link source files by path (12-10) | record | template finding |
| comment width in code and scripts (12-10) | convention and check | ticket 02 |
| `pq_crates` list beside the manifests (12-10) | check | `pq-one-place` |
| the stub `cargo` cannot show how Cargo takes `--features` (12-10) | self-test | ticket 01 |
| the platform-proxy check has no self-test of its failing branch (12-10) | self-test | ticket 01 |
| the `CONNECT` reader has no fuzz target (12-10, Q-2) | product test | ticket 03 |
| a test of a secret's absence searches for a prefix (12-10) | convention | ticket 04 |
| a hand-off claims an overview change it did not make (12-10) | review | template finding |
| a merge without a review of the heads after fixes (12-10) | review | template finding |
| a defect fixed without a regression test (12-10) | review | template finding |

A template finding is a line whose remedy changes `AGENTS.md`, a skill or a template of the fixed
base ([NUC-base-is-fixed](../../adr/NUC-base-is-fixed.md)). It stays in the entry, marked as such,
for the human to send or not.

## Existing behaviour

- The self-tests `scripts/test-check-all.sh` and `scripts/test-check-rust.sh` each stub `cargo`
  for `scripts/check-rust.sh`; both stubs change with every new `cargo` query of it.
- `scripts/sensor-timed-waits.sh` reads every added line of a test file in the range as new.
- No check reads the test names and files an ADR's *Enforcement* names; `check-traceability.sh`
  reads the `Verifies:` markers of tests.
- `scripts/check-docs.sh` holds Markdown prose at 100 columns; nothing holds code comments.
- `fuzz/fuzz_targets/` has no target for the proxy's answer to `CONNECT`.
- What must stay: every check passes on today's tree, and no check of the gate becomes slower by
  more than a few seconds.

## Goals served

- Q-1 and Q-2 (ticket 03: a parser of network bytes gets its fuzz target).
- The rest serves no criterion of the specification directly; it serves the record's process
  (NUC-checks-are-bash, NUC-decisions-cite-tests), as the light revisions asked.

## User stories

1. As an agent changing `scripts/check-rust.sh`, I want one self-test that owns its stub, so that a
   new `cargo` query fails one self-test I run, not the pre-push gate.
2. As an agent splitting a crate, I want the timed-waits sensor to see a moved test as moved, so
   that only a new wait asks for a reason.
3. As a reviewer, I want a check to hold every test an *Enforcement* names, so that a record never
   cites a test that is gone.
4. As a reviewer, I want comment width held by a check on the lines a change adds, so that I stop
   asking for it.
5. As the operator of a Client behind a proxy, I want the reader of the proxy's answer fuzzed, so
   that no answer can crash or stall the Client (Q-2).
6. As an agent writing a store migration or a security port, I want the conventions the reviews
   found stated, so that I meet them before review.

## Implementation decisions

- One self-test owns the stub of each script: the cases of `test-check-all.sh` that run
  `check-rust.sh` move into `test-check-rust.sh`, and the feature arguments of the scoped pass are
  held by a case on a small fixture workspace under the real `cargo`.
- The new checks report only on what a change adds, as the timed-waits sensor does, so today's
  tree passes them unchanged.
- The *Enforcement* check lives with the traceability check or beside it, in bash and awk as the
  other checks are.
- The fuzz target follows the existing targets and the check of
  `scripts/test-check-fuzz-targets.sh`.

## Testing decisions

- Each new or changed check gets cases in its own self-test, failing branch included, as
  "A self-test asserts what it builds" in the conventions asks.
- The fuzz target runs in the fuzz check's short pass; a corpus seed from the tunnel's tests.

## Out of scope

- The lines marked `pq-one-place`: that spec decides them.
- The template findings: they are not sent and not acted on here.
- The Packages tab's JavaScript.

## ADR impact

- Binding: NUC-checks-are-bash, NUC-decisions-cite-tests, DEV-timed-waits-need-reasons,
  DEV-local-pq-tests-what-differs, CLT-proxy-tunnel-in-fleet-transport (ticket 03).
- No new ADR: the checks enforce what these already decide, and the conventions state how. A
  check that a record must name (DEV-timed-waits-need-reasons §n for the sensor's change) is
  named in the ticket's hand-off, not by editing the accepted record.
