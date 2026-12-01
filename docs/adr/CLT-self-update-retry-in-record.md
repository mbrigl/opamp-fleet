# CLT-self-update-retry-in-record: A rolled-back self-update is tried once more after a delay, its retry in the self-update record

- **Status:** 🟡 proposed
- **Date:** 2026-12-01
- **Deciders:** Markus Brigl
- **Applies to:** the self-update outcome, the update marker, the retry and the echo of `all_packages_hash` in the self-update record `self-update.json` and in `crates/fleet-agent/src/update/installer.rs`, `crates/fleet-agent/src/update/mod.rs`, `crates/fleet-agent/src/engine.rs` and `crates/fleet-agent/src/supervisor/agent/packages.rs`, the `[packages] rollback_retry_secs` key and its check in `crates/fleet-agent/src/config.rs`, the Server's offer gate `packages_offer` in `crates/fleet-server/src/fleet/delivery.rs` and the aggregate `aggregate_hash` in `crates/fleet-server/src/packages.rs` as far as they decide whether a set is offered again, and every document that tells an operator what a Client does after a rollback
- **Supersedes:** [CLT-self-update-marker-marks-retry](CLT-self-update-marker-marks-retry.md)

## Context

This record restates
[CLT-self-update-marker-marks-retry](CLT-self-update-marker-marks-retry.md). It changes only the
words that name a file, in clauses 3, 5, 6 and 8. The retry now lives in the self-update record
([CLT-self-update-state-one-record](CLT-self-update-state-one-record.md)). Clause 3 adds where
the write falls. Each clause keeps its number and its rule. That record's Context gives the
reasons and the evidence.

The rest of this section is the predecessor's context, unchanged.

This record restates [CLT-self-update-retries-once](CLT-self-update-retries-once.md). It changes
clause 5 and the *Out of scope*, and adds clauses 7 to 9. Every other clause stands as it was,
with its number. Two findings call for it.

**A retried offer can earn a second retry.** Verified in code, one order of events breaks clause 5:

1. A retried offer X is on probation. Its retry in `update-retry.json` is spent.
2. An offer Y of another aggregate arrives. Clause 6 removes `update-retry.json`. Y is held for
   the probation
   ([CLT-self-update-waits-for-probation](CLT-self-update-waits-for-probation.md)).
3. X rolls back at its deadline, and the held Y installs nothing.
4. The previous version starts and finds no retry file. `retry_at_start` in
   `crates/fleet-agent/src/update/installer.rs` records an unspent retry for X.

So X earns a second retry. That costs one more install and rollback, not a loop. Clause 5 decides
a second rollback by a file that clause 6 may remove first. The human chose to keep the fact in
the marker, which lives exactly as long as the run it describes.

**Offering the same version again does not retry it sooner.** Yet the predecessor's context tells
an operator to do so, and the changelog entry of 0.8.9 too. Verified in code:

- The Server offers a set only when the reported aggregate differs from the assigned one
  (`packages_offer` in `crates/fleet-server/src/fleet/delivery.rs`).
- The aggregate covers the Agent type and the package content, the version included
  (`aggregate_hash` in `crates/fleet-server/src/packages.rs`). A rollout adds nothing to it.
- A new rollout of the same version therefore yields the same aggregate. The Client echoes it, and
  the Server does not offer it again.

A new version has a new aggregate, so the Server offers it. The human chose that as the way to
retry sooner, and kept the Server's gate and the aggregate as they are. Clause 9 records it. One
sentence of the context below is corrected to match.

The rest of this section is the predecessor's context, unchanged but for that sentence.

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
offer a new version. The probation deadline makes this case more likely, and names the question
as its follow-up.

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
   - When it reports a rollback, the Client sets the retry of the self-update record
     ([CLT-self-update-state-one-record §3](CLT-self-update-state-one-record.md)).
   - The retry names the offer's aggregate, the time of the rollback in Unix seconds, and whether
     the retry was spent.
   - The write that hands on the outcome of the rollback sets the retry
     ([CLT-self-update-state-one-record §4](CLT-self-update-state-one-record.md)).
   - A start reads the record, so the delay holds across restarts.
4. **After the delay, the Client withdraws the echo once.**
   - When the delay has passed and the retry is not spent, the Client Agent stops reporting that
     aggregate. It reports the aggregate of the last offer it installed instead, or none.
   - The Client marks the retry spent before it reports.
   - An offer that then arrives is installed as any other.
5. **A second rollback is final.**
   - When the retried offer rolls back again, the Client echoes its aggregate for good.
   - It writes no new retry for that aggregate.
   - The marker decides it, as clause 7 says, whether or not the record still holds the retry.
6. **A different offer ends the retry.**
   - An offer of another aggregate drops the retry from the self-update record.
   - A committed self-update drops it too.
7. **The marker records the retry.**
   - When the Client installs the offer whose aggregate a spent retry names, it must record in
     the marker that this run is the retry.
   - A rollback of that run must carry the mark into its outcome.
   - The previous version then writes no retry and echoes the aggregate for good.
8. **A marker without the mark is no retry.**
   - A marker written by a version before this decision reads as not a retry.
   - Its rollback is final only when the retry of the self-update record names its aggregate, as
     before this decision.
9. **A retry sooner needs a new version.**
   - The Server offers a set again only when the reported aggregate differs from the assigned
     one.
   - The aggregate covers the Agent type and the package content. A rollout of the same version
     yields the same aggregate, so the Server does not offer it past the echo.
   - An operator who wants a rolled-back version sooner than the delay must offer a new version.

**Out of scope:**

- which version the Server's rollout assigns;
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
- **Keeping a spent retry file until the probation settles.** Clause 6 would wait for the
  probation before it removes the file. The fact would still live in a file whose life differs
  from the run's, and clause 6 would gain an exception. The human chose the marker.
- **A re-offer of the same version that works, by a rollout id in the aggregate.** An operator
  then retries sooner without a new build. It changes the aggregate of every Agent type and the
  Server's gate. Every rollout act would then re-offer a set to Agents that echo it. The human
  chose a new version instead.
- **Doing nothing.** A Server outage during a rollout leaves every updated host on the old
  version until someone offers a new one.

## Sources / Prior art

- [CLT-self-update-commits-with-supervisors §9](CLT-self-update-commits-with-supervisors.md),
  [CLT-self-update-commits-with-supervisors §10](CLT-self-update-commits-with-supervisors.md).
- [CLT-self-update-probation-deadline](CLT-self-update-probation-deadline.md), its follow-up.
- [CLT-self-update-waits-for-probation](CLT-self-update-waits-for-probation.md), the hold that
  lets an offer of another aggregate arrive during a probation.
- [CLT-self-update-echo-in-record §4](CLT-self-update-echo-in-record.md), the
  echo a second rollback writes for good.
- `packages_offer` in `crates/fleet-server/src/fleet/delivery.rs` and `aggregate_hash` in
  `crates/fleet-server/src/packages.rs`, read for the gate of a second offer.
- OpAMP specification, `PackageStatuses.server_provided_all_packages_hash`:
  <https://opentelemetry.io/docs/specs/opamp/>.
- systemd, `StartLimitIntervalSec=` and `StartLimitBurst=`: a bounded number of tries in a window.

## Consequences

- Positive: a rollout cut short by a Server outage completes by itself on each host, once.
- Positive: the retry's one chance holds whatever offer arrives during its probation.
- Negative / trade-offs: a build that fails only sometimes gets a second chance on every host it
  rolled back on. The Server sees each host report the package failed twice. The delay uses the
  wall clock across restarts, so a large clock step moves it.
- Negative / trade-offs: an operator cannot retry the same build sooner than the delay. A
  rebuild under a new version is the way.
- Follow-ups: none.

## Enforcement

These tests will carry `Verifies: CLT-self-update-retry-in-record`. The tests of
CLT-self-update-marker-marks-retry move to this marker:

- [`crates/fleet-agent/src/update/installer.rs`](../../crates/fleet-agent/src/update/installer.rs):
  - `a_rollback_writes_a_retry_and_a_failed_probe_does_not` (clauses 2, 3);
  - `a_rollback_cut_short_after_the_pointer_moved_still_reports_its_cause` (clause 2);
  - `a_second_rollback_of_the_same_offer_writes_no_retry` (clauses 5, 8).
- [`crates/fleet-agent/src/engine.rs`](../../crates/fleet-agent/src/engine.rs):
  - `the_echo_is_withdrawn_once_after_the_delay` (clause 4), under a paused clock;
  - `a_start_with_an_unspent_retry_echoes_its_aggregate` (clause 3);
  - `an_offer_of_another_aggregate_removes_the_retry` (clause 6).
- [`crates/fleet-agent/src/config.rs`](../../crates/fleet-agent/src/config.rs):
  `a_rollback_retry_of_zero_turns_the_retry_off` (clause 1).
- The suite
  [`crates/fleet-server/tests/packages.rs`](../../crates/fleet-server/tests/packages.rs):
  `a_withdrawn_echo_is_offered_the_set_again` (clause 4).

These tests carry the same marker:

- [`crates/fleet-agent/src/update/installer.rs`](../../crates/fleet-agent/src/update/installer.rs):
  - `an_install_of_a_spent_retrys_offer_marks_the_marker_as_the_retry` (clause 7);
  - `a_rollback_of_the_retry_is_final_though_its_retry_file_is_gone` (clauses 5, 7). An offer of
    another aggregate removed the file during the probation. The previous version records no
    retry and echoes the aggregate for good.
  - `a_marker_without_the_mark_reads_as_not_a_retry` (clause 8). The marker is one an older
    version wrote.
- The suite
  [`crates/fleet-server/tests/packages.rs`](../../crates/fleet-server/tests/packages.rs):
  - `the_same_version_assigned_again_is_not_offered_past_its_echo` (clause 9). A Client echoes
    the aggregate of a rolled-back version. A new rollout assigns the same version, and the
    Server offers nothing.
  - `a_new_version_is_offered_past_the_echo_of_a_rolled_back_one` (clause 9).
