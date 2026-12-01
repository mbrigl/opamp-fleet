# CLT-self-update-echo-in-record: The echo of a failed self-update outlasts a restart in the self-update record

- **Status:** 🟢 accepted
- **Date:** 2026-12-01
- **Deciders:** Markus Brigl
- **Applies to:** the echo of `all_packages_hash` for the Client's own Agent in `crates/fleet-agent/src/engine.rs` and `crates/fleet-agent/src/supervisor/agent.rs`, the self-update outcome and the echo in the self-update record `self-update.json` in `crates/fleet-agent/src/update/installer.rs`, and every document that tells an operator what a Client does after a failed self-update
- **Supersedes:** [CLT-self-update-echo-outlasts-restarts](CLT-self-update-echo-outlasts-restarts.md)

## Context

This record restates
[CLT-self-update-echo-outlasts-restarts](CLT-self-update-echo-outlasts-restarts.md). It changes
only the words that name a file, in clauses 1 to 5, and the record of the retry that clause 4
and the *Out of scope* cite. Clause 1 adds where the write falls. The echo now lives in the
self-update record ([CLT-self-update-state-one-record](CLT-self-update-state-one-record.md)).
Each clause keeps its number and its rule. That record's Context gives the reasons and the
evidence.

The rest of this section is the predecessor's context, unchanged.

[CLT-self-update-commits-with-supervisors §10](CLT-self-update-commits-with-supervisors.md)
decides that the Client echoes the offered `all_packages_hash` once a self-update's status is
terminal. The echo stops the Server from offering the set again. The clause names it the reason a
refused or failed self-update does not become a loop.

The echo lives only in the process that reports the outcome. That process reads
`update-outcome.json`, reports it, sets the echo and removes the file. A later process starts with
no echo. Its first report echoes nothing, and the Server's offer gate compares the reported
aggregate with the assigned one. So after any restart the Server offers the failed set again. The
Client installs the version that rolled back, and it rolls back again. Each restart of the host
costs one more install and rollback, up to the probation deadline.

[CLT-self-update-retries-once](CLT-self-update-retries-once.md) closes this only while a retry is
unspent: a start that finds one echoes its aggregate. The loop stays open in three cases:

- `[packages] rollback_retry_secs = 0`;
- a spent retry whose second rollback was final;
- a failure that earns no retry, such as a refused signature or a failed check.

The human chose to fix it in the same pull request.

## Decision

We will keep the echo of a failed self-update in the state directory, so every start echoes it
until another offer arrives.

1. **The Client records the echo.**
   - When it reports a terminal failure of a self-update, the Client must set the echo of the
     self-update record
     ([CLT-self-update-state-one-record §3](CLT-self-update-state-one-record.md)).
   - The echo names the offer's aggregate, hex-encoded.
   - It sets the echo before it reports, so a crash between the two leaves the echo in place.
   - The write that ends a probation in a failure sets the echo with the outcome
     ([CLT-self-update-state-one-record §4](CLT-self-update-state-one-record.md)).
2. **Every start echoes it.**
   - A start that finds the echo must echo its aggregate from the Client Agent's first report.
   - This holds for every version from 0.8.9 on. 0.8.8 keeps no echo across a restart.
3. **Another offer ends it.**
   - An offer of another aggregate to the Client Agent drops the echo from the record.
   - A committed self-update drops it too.
4. **The retry withdraws it once.**
   - When a retry of
     [CLT-self-update-retry-in-record §4](CLT-self-update-retry-in-record.md) withdraws the echo,
     the Client drops the echo first. The write that marks the retry spent drops it.
   - A second rollback of the retried offer writes it again, for good.
5. **An installed outcome writes nothing.** A committed version echoes as before and keeps no echo.

**Out of scope:**

- the packages of Supervisor Agents, whose echo the Engine keeps by its own rule;
- what the Server does with a reported failure;
- the number of retries, which
  [CLT-self-update-retry-in-record](CLT-self-update-retry-in-record.md) decides.

## Latitude

None.

## Alternatives considered

- **Carrying the echo in `update-retry.json`.** One file fewer. The retry file exists only for a
  rollback, and only while `rollback_retry_secs` is not 0. A refused signature earns no retry and
  would still loop. It also needs a change to
  [CLT-self-update-retries-once §3](CLT-self-update-retries-once.md), which is accepted.
- **Keeping `update-outcome.json` after it is reported.** The next process would report the same
  outcome again on every start, and count it again.
- **Letting the Server stop offering after a reported failure.** The Server only audits a reported
  failure today. A Server-side rule changes the rollout's state machine for every Agent type, and
  a Server restart or a lost report reopens the loop.
- **Doing nothing.** A host with a failed self-update installs and rolls back on every restart.

## Sources / Prior art

- [CLT-self-update-commits-with-supervisors §10](CLT-self-update-commits-with-supervisors.md).
- [CLT-self-update-retries-once §3](CLT-self-update-retries-once.md),
  [CLT-self-update-retries-once §4](CLT-self-update-retries-once.md).
- OpAMP specification, `PackageStatuses.server_provided_all_packages_hash`:
  <https://opentelemetry.io/docs/specs/opamp/>.
- The defect as observed while implementing CLT-self-update-retries-once: the Server's offer gate
  in `packages_offer` offers whenever the reported aggregate differs from the assigned one.

## Consequences

- Positive: a failed self-update stays failed across restarts until the Server offers something
  else or the retry withdraws it. A host no longer reinstalls a broken version on each boot.
- Negative / trade-offs: one more file in the state directory. A host whose operator wants the
  failed version tried again needs a new offer, or a delay of the retry.
- Follow-ups: whether a Supervisor Agent's failed package has the same gap after a restart.

## Enforcement

These tests will carry `Verifies: CLT-self-update-echo-in-record`. They carry
`Verifies: CLT-self-update-echo-outlasts-restarts` today:

- [`crates/fleet-agent/src/update/installer.rs`](../../crates/fleet-agent/src/update/installer.rs):
  `a_failed_self_update_writes_its_echo_before_it_reports` (clause 1).
- [`crates/fleet-agent/src/engine.rs`](../../crates/fleet-agent/src/engine.rs):
  - `a_start_with_a_recorded_echo_echoes_it_in_the_first_report` (clause 2);
  - `an_offer_of_another_aggregate_removes_the_recorded_echo` (clause 3);
  - `the_retry_removes_the_recorded_echo_before_it_withdraws_it` (clause 4).
