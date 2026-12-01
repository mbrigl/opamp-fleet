# CLT-self-update-retries-once: A rolled-back self-update is tried once more after a delay

- **Status:** ⚪ superseded by CLT-self-update-marker-marks-retry
- **Date:** 2026-11-29
- **Deciders:** Markus Brigl
- **Applies to:** the self-update outcome and the echo of `all_packages_hash` in `crates/fleet-agent/src/update/installer.rs`, `crates/fleet-agent/src/update/mod.rs`, `crates/fleet-agent/src/engine.rs` and `crates/fleet-agent/src/supervisor/agent/packages.rs`, the `[packages] rollback_retry_secs` key and its check in `crates/fleet-agent/src/config.rs`, and every document that tells an operator what a Client does after a rollback

## Context

A new Client version that does not come up, or does not reach the Server within the probation
deadline, rolls back
([CLT-self-update-commits-with-supervisors §9](CLT-self-update-commits-with-supervisors.md),
[CLT-self-update-probation-deadline](CLT-self-update-probation-deadline.md)). The previous version
then reports the package as failed and echoes the offer's `all_packages_hash`
([CLT-self-update-commits-with-supervisors §10](CLT-self-update-commits-with-supervisors.md)).
The Server gates a new offer on that echo, so it never offers the same bytes again. That is the
guard against a loop of install and rollback.

The guard also holds after a rollback whose cause has passed. A Server outage longer than the
probation deadline rolls every updated host back. The build was fine. The operator then has to
offer the version again, host by host or by a new rollout. The probation deadline makes this case
more likely, and names the question as its follow-up.

The code holds the needed facts. The outcome file records whether a failure was a rollback
(`rolled_back`) and the aggregate of the offer. The echo is the aggregate the Client Agent
reports. A Client that stops echoing a hash is offered the Server's current set again (V: the
Server's offer gate compares the reported aggregate with its own).

The human chose: one more try after a configurable delay, then never again for that offer. A
delay of `0` turns the retry off.

## Decision

We will withdraw the echo of a rolled-back self-update's offer once, after a delay, so the Server
offers it one more time.

1. **`[packages] rollback_retry_secs` sets the delay.**
   - The default is 21 600 seconds, six hours.
   - `0` turns the retry off. The Client then writes no retry and echoes a rollback's aggregate
     for good, as before this decision.
2. **Only a rollback earns a retry.**
   - A retry follows an outcome with `rolled_back` set: past the attempts, or past the probation
     deadline.
   - A failed check, signature or probe earns none. Those fail the same way again.
3. **The Client records the retry.**
   - When it reports a rollback, the Client writes `update-retry.json` into the state directory.
   - The file names the offer's aggregate, the time of the rollback in Unix seconds, and whether
     the retry was spent.
   - A start reads the file, so the delay holds across restarts.
4. **After the delay, the Client withdraws the echo once.**
   - When the delay has passed and the retry is not spent, the Client Agent stops reporting that
     aggregate. It reports the aggregate of the last offer it installed instead, or none.
   - The Client marks the retry spent before it reports.
   - An offer that then arrives is installed as any other.
5. **A second rollback is final.**
   - When the retried offer rolls back again, the Client echoes its aggregate for good.
   - It writes no new retry for that aggregate.
6. **A different offer ends the retry.**
   - An offer of another aggregate removes `update-retry.json`.
   - A committed self-update removes it too.

**Out of scope:**

- whether the Server offers the version again, which its rollout decides;
- more than one retry;
- a retry of a Supervisor's package.

## Latitude

None.

## Alternatives considered

- **Retrying with a growing delay, without a bound.** It heals a longer outage. A broken build
  then lands on every host again and again. The human chose one retry.
- **Retrying only when the Server sends a new aggregate.** No timer, but every rollback after an
  outage needs an operator. The probation deadline makes such rollbacks a normal event.
- **Replaying the stored offer in the Client.** The Client would install bytes the Server may no
  longer want. Withdrawing the echo lets the Server decide what to offer.
- **Doing nothing.** A Server outage during a rollout leaves every updated host on the old
  version until someone offers the new one again.

## Sources / Prior art

- [CLT-self-update-commits-with-supervisors §9](CLT-self-update-commits-with-supervisors.md),
  [CLT-self-update-commits-with-supervisors §10](CLT-self-update-commits-with-supervisors.md).
- [CLT-self-update-probation-deadline](CLT-self-update-probation-deadline.md), its follow-up.
- OpAMP specification, `PackageStatuses.server_provided_all_packages_hash`:
  <https://opentelemetry.io/docs/specs/opamp/>.
- systemd, `StartLimitIntervalSec=` and `StartLimitBurst=`: a bounded number of tries in a window.

## Consequences

- Positive: a rollout cut short by a Server outage completes by itself on each host, once.
- Negative / trade-offs: a build that fails only sometimes gets a second chance on every host it
  rolled back on. The Server sees each host report the package failed twice. The delay uses the
  wall clock across restarts, so a large clock step moves it.
- Follow-ups: none.

## Enforcement

These tests will carry `Verifies: CLT-self-update-retries-once`:

- [`crates/fleet-agent/src/update/installer.rs`](../../crates/fleet-agent/src/update/installer.rs):
  - `a_rollback_writes_a_retry_and_a_failed_probe_does_not` (clauses 2, 3);
  - `a_second_rollback_of_the_same_offer_writes_no_retry` (clause 5).
- [`crates/fleet-agent/src/engine.rs`](../../crates/fleet-agent/src/engine.rs):
  - `the_echo_is_withdrawn_once_after_the_delay` (clause 4), under a paused clock;
  - `an_offer_of_another_aggregate_removes_the_retry` (clause 6).
- [`crates/fleet-agent/src/config.rs`](../../crates/fleet-agent/src/config.rs):
  `a_rollback_retry_of_zero_turns_the_retry_off` (clause 1).
