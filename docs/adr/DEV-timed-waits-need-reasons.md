# DEV-timed-waits-need-reasons: A sleep a change adds to a Rust test without its reason fails the checks

- **Status:** 🟢 accepted
- **Date:** 2026-12-02
- **Deciders:** Markus Brigl
- **Applies to:** `scripts/sensor-timed-waits.sh` and its self-test `scripts/test-sensor-timed-waits.sh`, its runs in `scripts/check-all.sh` and the `checks.yml` workflow, the entry "A test waits for its event, never for a time" of `docs/CONVENTIONS.md`, and every sleep and `Duration` literal a change adds to a Rust test under `crates/`

## Context

The convention "A test waits for its event, never for a time" of
[`docs/CONVENTIONS.md`](../CONVENTIONS.md) asks a test to wait for its event under a deadline only
a defect reaches. A wait that must be timed carries its reason as `// timed: <why>`, on its line
or on a comment line right above it.
[`scripts/sensor-timed-waits.sh`](../../scripts/sensor-timed-waits.sh)
lists each sleep and each `Duration` literal a change adds to a Rust test without such a reason.
Without `--require`, it never fails.

A sensor fails only where a decision turns it into a check
([NUC-checks-are-bash §4](NUC-checks-are-bash.md)). The plain-rules sensor took that step by
`--require`, decided in the *Enforcement* of the `NUC-` ADR whose clause it holds
([NUC-documents-are-fixed](NUC-documents-are-fixed.md)). No ADR holds the timed-waits convention.
A project ADR cannot supersede or edit a `NUC-` ADR ([NUC-base-is-fixed §1](NUC-base-is-fixed.md)).
This decision extends no `NUC-` clause either: it is the decision that
[NUC-checks-are-bash §4](NUC-checks-are-bash.md) waits for. So it stands alone.

A report that fails nothing reaches review unread:

- A bound of 200 ms in a test of the listener, then `crates/opamp/src/server/listen.rs` and now
  `crates/hivevm-transport/src/server/listen.rs`, reached review without its reason. The reviewer
  found it by running the sensor by hand (review of ticket 18 of 2026-11-30, finding 1).
- Two polls of the endpoint's tests, then `crates/opamp/tests/server_endpoint.rs` and now
  `crates/hivevm-opamp-connect/tests/server_endpoint.rs`, needed a review note too (review of ticket
  07 of 2026-11-30, note 7).

The sensor is a heuristic, and it reports false findings. Over the last 25 merges into `main`,
from #224 to #259, six pull requests added 72 findings. 20 were sleeps and 52 were `Duration`
literals. Most literals were values, not waits:

- a term or a delay a test hands to the code under test, such as a retry delay of 21 600 s or a
  lease's term;
- a field of a configuration, such as a download's `per_wait` and `total`;
- a deadline only a defect reaches, `Instant::now() + Duration::from_secs(10)`;
- a sleep on a paused tokio clock, or in a fake peer that plays a slow one.

The bound of 200 ms from that review was such a value. Its fix shows the form:
`// timed: the keep-alive interval and timeout the test drives short, not a wait.`
A sleep waits for a time by its form, even on a paused clock. A `Duration` literal is a wait only
now and then.

## Decision

We will fail the checks on a sleep that a change adds to a Rust test without its reason, by the
sensor's `--require`. A `Duration` literal without its reason stays a report.

1. **`--require`.** With `--require`, the sensor exits 1 when it lists a sleep without its reason.
   It names each finding by file and line, as it does without the flag.
   - A sleep is what the sensor's header names: a call of `thread::sleep(`, `time::sleep(` or
     `sleep_until(`.
   - A `Duration` literal without its reason is listed and never fails.
   - Without the flag, the sensor lists the same findings and exits 0.
   - Exit code 2 keeps its meaning. It answers a base or head that does not resolve, an argument
     the sensor does not read, and a root that is no directory.
   - With nothing to compare, the sensor exits 0 with or without the flag.
2. **Where it runs.** `scripts/check-all.sh` and the `checks.yml` workflow must run the sensor
   with `--require`. CI passes the pull request's base, as it does today.
3. **The reason.** A test author silences a finding with `// timed: <why>` on its line or on a
   comment line right above it.
   - The reason must say why the wait is timed, or why the value is no wait.
   - A `// timed:` with no text after it is no reason, and the line stays a finding.
4. **The change alone.** The check reads only the lines a change adds to a Rust test.
   - A line a rename carries over is not added.
   - A line a move carries into another file is not added, when its text changes only in the
     spaces around it.
   - A line the change does not touch never fails, so the existing tests need no reasons.
5. **The convention.** The entry "A test waits for its event, never for a time" of
   `docs/CONVENTIONS.md` must name this check. It must keep only what the check cannot decide:
   - whether a reason holds;
   - whether a reported `Duration` literal is a wait that needs its reason;
   - the timed waits the heuristic misses, such as a bare `sleep(` after a `use` or a `Duration`
     held in a constant.

**Out of scope:**

- what the heuristic recognises as a timed wait, which the sensor's header states and its
  self-test holds;
- the timed waits of code outside the tests;
- the timed waits of tests in other languages than Rust.

## Latitude

None.

## Alternatives considered

- **Leave it a sensor.** Review then has to run it by hand. Two reviews of 2026-11-30 show that
  this slips.
- **Fail on every finding, sleeps and `Duration` literals alike.** It would catch a timed bound
  held in a literal, such as the 200 ms of that review. Its cost is the false findings. Over the
  merges #224 to #259, it fails 72 findings in 6 of 25 pull requests, up to 30 in one. 52 of them
  are `Duration` literals, and most of those are values, not waits. Each would take a comment line
  that says so.
- **Sharpen the heuristic first.** The sensor could pass a configuration field, a `const`, or an
  `Instant::now() +` deadline. Each rule adds code to a heuristic and lets real waits through
  under the same form. The reason in place costs one comment line and is read where the wait is.
- **A clippy lint.** `disallowed_methods` in `clippy.toml` refuses `std::thread::sleep` and
  `tokio::time::sleep`. It reads the whole crate, production code included, and every existing
  sleep would need an `#[allow]`. It sees no `Duration` literal, and it does not read a change.
- **An exemption list of files or tests.** It keeps the reason away from the wait and grows
  unread.
- **The reason in the pull request.** It is read once, away from the line, and lost to the next
  reader of the test.
- **Fail in CI alone.** The three lists of
  [NUC-checks-are-bash §5](NUC-checks-are-bash.md) must name the same checks, so a failure must
  show in `scripts/check-all.sh` first.

## Sources / Prior art

- [NUC-checks-are-bash §4](NUC-checks-are-bash.md) and
  [NUC-checks-are-bash §5](NUC-checks-are-bash.md): sensors, checks, and the three lists.
- [NUC-documents-are-fixed](NUC-documents-are-fixed.md), its *Enforcement*: the plain-rules sensor
  turned into a check by `--require`, the model for clauses 1 and 2.
- The convention "A test waits for its event, never for a time" in
  [`docs/CONVENTIONS.md`](../CONVENTIONS.md).
- A run of the sensor over the merges #224 to #259 of `main`, 2026-12-02: 72 findings in six pull
  requests, 20 of them sleeps and 52 `Duration` literals.
- Clippy's `disallowed_methods`:
  <https://rust-lang.github.io/rust-clippy/master/index.html#disallowed_methods>.

## Consequences

- Positive: a sleep without its reason fails before review, locally and in CI. The reviewer reads
  the reason in place and judges only whether it holds.
- Positive: a value that is no wait, such as a lease's term, takes no comment line. Of the 72
  findings over the merges above, 20 would have failed.
- Positive: the convention shrinks to the judgement no check makes.
- Negative / trade-offs: a sleep on a paused tokio clock, or in a fake slow peer, takes a comment
  line, though it holds on a loaded host.
- Negative / trade-offs: a timed bound held in a `Duration` literal still passes the check. The
  sensor lists it, and review judges whether it is a wait. The bound of 200 ms of that review was
  such a literal.
- Negative / trade-offs: an author may write a reason that does not hold to silence the check.
  Review judges the reason, as it judges every comment.
- Negative / trade-offs: the heuristic still misses a bare `sleep(` and a `Duration` held in a
  constant. The convention keeps those for review.
- Follow-ups: fail on `Duration` literals too, once a sharper heuristic tells a value from a wait.

## Enforcement

[`scripts/test-sensor-timed-waits.sh`](../../scripts/test-sensor-timed-waits.sh) carries
`Verifies: DEV-timed-waits-need-reasons` next to its marker for
[NUC-checks-are-bash](NUC-checks-are-bash.md). Its cases of `--require` decide these:

- With `--require`, a `std::thread::sleep(Duration::from_millis(10))` added to a test without a
  reason exits 1 and names its file and line (clause 1).
- With `--require`, the same line with `// timed: <why>` right above it exits 0 (clauses 1 and 3).
- With `--require`, a sleep under a `// timed:` with no text after it exits 1 (clause 3).
- With `--require`, a `Duration` literal without a reason, such as a lease's term, is listed and
  exits 0 (clause 1).
- Without `--require`, the finding of the first case exits 0 (clause 1).
- With `--require`, base and head the same commit exits 0 (clause 1).
- With `--require`, a sleep a rename carries over and a sleep outside the change exit 0
  (clause 4).
- With `--require`, a sleep a move carries into another file is not counted, but a changed or a
  copied one fails (clause 4).
- The line of `scripts/check-all.sh` and the step of `checks.yml` that run the sensor pass
  `--require` (clause 2).

**Not mechanically decidable:** review judges clause 5, whether the convention names the check
and keeps only what no check decides. Review judges whether a reason holds, too.
