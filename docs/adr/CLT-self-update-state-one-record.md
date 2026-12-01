# CLT-self-update-state-one-record: The self-update keeps its state in one record, replaced whole by every write

- **Status:** 🟢 accepted
- **Date:** 2026-12-01
- **Deciders:** Markus Brigl
- **Applies to:** the self-update record `self-update.json` in the state directory and its reads and writes in `crates/fleet-agent/src/update/installer.rs` and `crates/fleet-agent/src/update/mod.rs`, the start of a run in `crates/fleet-agent/src/service/runtime.rs`, the audit entries that end a self-update, and every document that tells an operator what the state directory holds about a self-update

## Context

The self-update keeps its progress in four files in the state directory:

- `update-marker.json`, the marker of a version on probation, which gained five fields over the
  branch `feat/client-bounds`;
- `update-outcome.json`, the terminal status the next process owes the Server;
- `update-retry.json`, the one retry a rollback earns;
- `update-echo.json`, the aggregate the Client Agent echoes after a failure.

Each file is written and removed on its own. The order of those writes decides what a crash
leaves. The reviews of the self-update path found what the order leaves open:

- a crash in `roll_back` between the pointer move and `finish` lost the cause and the retry
  (self-update review, finding 4);
- `finish` removed the marker before it stored the outcome, so a crash lost the outcome
  (finding 5);
- a second offer during a probation overwrote the marker (finding 2);
- a leftover outcome that matches a new marker takes that version off probation (fixes' review,
  note 6);
- a rollback cut short writes its audit entry twice (fixes' review, note 5);
- a retried offer earned a second retry, because the retry file and the probation ended apart.
  [CLT-self-update-marker-marks-retry](CLT-self-update-marker-marks-retry.md) moved that fact
  into the marker.

Reading `crates/fleet-agent/src/service/runtime.rs` adds one more window. A start hands on the
outcome and removes its file before it writes the retry. A crash in between loses the retry.
`SelfUpdate::spend_retry` in `crates/fleet-agent/src/update/mod.rs` removes the echo file before
it marks the retry spent, a third order to keep.

The human decided on 2026-11-30: one record, written atomically through a temporary file and a
rename. It replaces the four files. 0.8.9 is not released, so the files new in it need no
migration. A start reads the `update-marker.json` of 0.8.8 once. The change lands before the
release of 0.8.9.

**What 0.8.8 reads.** Verified on the tag `version/0.8.8`: 0.8.8 writes `update-marker.json` and
`update-outcome.json`, and reads both at start. A self-update from 0.8.8 to 0.8.9 can roll back.
The version that then starts is 0.8.8, and it reads no record. Without a file it reads, it starts
as an ordinary run and echoes nothing. The Server then offers 0.8.9 again, and the host loops.
Clause 7 closes that.

**How the record is recorded.** Three accepted records name the files in their clauses:

- [CLT-self-update-commits-with-supervisors](CLT-self-update-commits-with-supervisors.md), in
  clauses 7 and 10;
- [CLT-self-update-echo-outlasts-restarts](CLT-self-update-echo-outlasts-restarts.md), in clauses
  1, 3 and 4;
- [CLT-self-update-marker-marks-retry](CLT-self-update-marker-marks-retry.md), in clauses 3, 5, 6
  and 8.

Each gets a successor that carries all its clauses with unchanged numbers. Only what names a file
changes. This record decides the file itself.

- The code cites these records by clause in about forty places. With the numbers kept, the
  implementation moves each citation by identifier alone.
- One consolidating successor would number every clause anew. It would also merge the consent,
  the MSI property and the signature of CLT-self-update-commits-with-supervisors with the storage
  of the state. Those decisions have not grown into one.
- The merge of the self-update records belongs to the next normalization, which the ticket on the
  normalization notes from `client-bounds` proposes.

Other records in force name the marker or its fields, not a file:

- [CLT-self-update-deadline-names-cause](CLT-self-update-deadline-names-cause.md) and its
  proposed successor
  [CLT-self-update-deadline-server-fallback](CLT-self-update-deadline-server-fallback.md);
- [CLT-self-update-waits-for-probation](CLT-self-update-waits-for-probation.md) and its proposed
  successor
  [CLT-self-update-probation-reports-installing](CLT-self-update-probation-reports-installing.md).

Clause 3 makes the marker the record's probation, so their clauses stand as they are.

## Decision

We will keep the self-update's state in one self-update record, which every step of a self-update
replaces whole by an atomic write.

1. **The self-update record is one file.**
   - It is `self-update.json` in the state directory. It lies outside `versions/`, so it survives
     the switch.
   - Only the Client's account may read and write it, as every file of the Client in the state
     directory
     ([CLT-accounts-network-and-sysusers §21](CLT-accounts-network-and-sysusers.md)).
   - No other file holds the self-update's state. The Client writes no `update-marker.json`,
     `update-retry.json` or `update-echo.json`.
   - The Client writes `update-outcome.json` only as clause 7 says.
2. **Every write replaces the record whole and atomically.**
   - The Client writes the whole record to a new temporary file beside it.
   - It syncs the temporary file to disk.
   - It renames the temporary file over `self-update.json`.
   - It then syncs the state directory, where the platform allows it. On Windows NTFS journals
     the directory's entries, and no directory sync takes place.
   - A reader therefore finds the record as it was before a write or after it, never between.
   - When the record holds nothing, the Client removes the file. That removal is one step.
   - The Client must not edit the record in place.
3. **The record holds four parts.** Each part is absent while it holds nothing.
   - **`probation`** is the marker. It holds the fields the marker holds today:
     - the previous and the new version directory;
     - the version, the package hash and the offer's aggregate;
     - the attempts and the switch time;
     - the named Supervisors, the reply and the Supervisors down;
     - the cause of a rollback, the mark of the retry, and the trace.
   - **`outcome`** is the terminal status the Server is owed. It holds these:
     - the version, the package hash and the aggregate;
     - the error, whether it was a rollback, and whether the run was the retry;
     - the switch time.
   - **`retry`** is the retry a rollback earned. It holds the aggregate, the time of the rollback,
     and whether it is spent.
   - **`echo`** is the aggregate the Client Agent echoes after a failure.
   - A probation and an outcome never stand together.
   - Every accepted clause that names the marker names the probation of this record.
   - A field added by a later version must be optional. A reader must ignore a field it does not
     know. A version rolled back to thus reads what a later version wrote.
4. **One write takes each step.** Each step below changes the record by exactly one write:
   - **The switch.** One write sets the probation and drops any outcome. The retry and the echo
     stay. `current` moves after it.
   - **An install while a probation stands.** It writes nothing and fails. `current` stays.
   - **A start on probation.** One write counts the attempt and sets a missing switch time.
   - **A reply or a Supervisor down.** One write records it in the probation.
   - **A rollback.** One write records its cause in the probation before `current` moves back.
   - **The end of a probation.** One write drops the probation and sets the outcome. A failure
     sets the echo in the same write. A commit drops the retry and the echo in the same write.
     This holds for a commit, for a rollback, and for a version that did not take over.
   - **The hand-over of an outcome.** One write drops the outcome. A rollback that earns a retry
     sets the retry in the same write.
   - **The retry spent.** One write marks the retry spent and drops the echo.
   - **An offer of another aggregate.** One write drops the retry and the echo.
   - **A failure at the offer.** A refusal or a failed check sets the echo by one write, before
     the report.
5. **A start reads the record once, before anything else runs.**
   - From that one read, the start resolves the probation, hands on the outcome, holds the retry
     and echoes the echo.
   - A start that finds a probation with a rollback cause ends the rollback. It does not decide
     the rollback again.
6. **A start reads the marker of 0.8.8 once.**
   - A start that finds `update-marker.json` reads it as the probation, whatever the record
     holds. The marker of 0.8.8 is the newer fact.
   - The start writes the record with that probation and its switch time. It then removes
     `update-marker.json`.
   - A crash between the two leaves both. The next start reads the marker again, as the same
     probation.
   - The probation keeps that it came from the marker of 0.8.8.
   - The Client reads no other file of an earlier version. `update-outcome.json`,
     `update-retry.json` and `update-echo.json` stay unread.
7. **A rollback to 0.8.8 leaves the outcome 0.8.8 reads.**
   - This holds for a probation that came from the marker of 0.8.8.
   - Before `current` moves back, the Client writes `update-outcome.json` as 0.8.8 reads it. It
     names the version, the package hash, the aggregate, the cause, and that it was a rollback.
   - Once `current` has moved, the Client removes the record. 0.8.8 reads none of it.
8. **An unreadable record counts as none.**
   - When the record does not parse, the Client logs a warning that names the file and the error.
   - It removes the file and starts as with no record.
   - A field the reader does not know is no parse error (clause 3).
9. **The audit entry that ends a self-update is written once.**
   - The entries `self_update.committed`, `self_update.rolled_back` and `self_update.failed` name
     the switch time of the probation they end.
   - Before it appends one, the Client reads the last self-update entry of the audit record.
   - The Client must not append the entry when that last entry names the same event and switch
     time.
   - The process that moves `current` back appends `self_update.rolled_back`. A start that ends a
     rollback cut short appends it only past that check.

**Out of scope:**

- the audit record's own files, which
  [SEC-client-audit-record-chained](SEC-client-audit-record-chained.md) decides;
- the once-only writing of `self_update.staged` and `self_update.retried`;
- the files of a Supervisor's packages, such as `package-high-water.json`;
- the non-atomic pointer switch on Windows, which
  [CLT-self-update-commits-with-supervisors](CLT-self-update-commits-with-supervisors.md) names;
- the shape of the `SelfUpdater` port and of `installer::install`.

## Latitude

None.

## Alternatives considered

- **The four files, with one order of writes that a fault-injection test pins.** The human
  rejected it. Each new field of the self-update adds an order to keep and a test to pin it. A
  window between two files stays open wherever no order helps, such as the hand-over of an
  outcome and the write of the retry. A test pins only the orders someone thought of.
- **Postponing the change.** The human rejected it. 0.8.9 would ship `update-retry.json`,
  `update-echo.json` and their windows. A later change would then migrate three more files.
- **One consolidating successor of the three records.** It would number every clause anew and
  merge the consent and the signature with the storage of the state. The Context says why the
  successors keep the numbers instead.
- **Growing `update-marker.json` into the record.** One name fewer. A 0.8.8 rolled back to would
  read the record as its marker and fail to parse it. A new name keeps the two forms apart.
- **Refusing to start on an unreadable record.** A few corrupt bytes would stop the Client on the
  host, and only an operator on the host could start it again. Today every one of the four files
  is dropped with a warning when it does not parse. Clause 8 keeps that.
- **Keeping an unreadable record aside for the operator.** No program reads the kept file, and a
  host gains a file nobody removes.
- **Migrating `update-outcome.json` of 0.8.8 as well.** 0.8.8 removes it at the start that reports
  it. It outlives a start only after a crash in that start. The human asked for the marker alone.
- **Appending the audit entry after the record's write.** A crash in between then loses the entry
  instead of doubling it. The audit record exists to hold each decision.
- **A flag in the record that the audit entry was written.** The audit record and the self-update
  record are two files. A crash between them still doubles or loses the entry.
- **An embedded database for the state.** It brings a dependency and a file format for a few
  hundred bytes that change a handful of times per update.

## Sources / Prior art

- Ticket `docs/plan/revision-2026-11-30/05-the-self-updates-state-on-disk.md`, the human's
  decision of 2026-11-30.
- The review of the self-update path on the branch `feat/client-bounds`, findings 2, 4 and 5, and
  the review of its fixes, notes 5 and 6.
- `crates/fleet-agent/src/update/installer.rs`, read for `on_start_as`, `roll_back`, `finish`,
  `commit`, `retry_at_start`, `spend_retry` and the loaders of the four files.
- `crates/fleet-agent/src/update/mod.rs`, read for `SelfUpdate::spend_retry`, `failed` and
  `offered`, and `crates/fleet-agent/src/service/runtime.rs` for the order of a start.
- `crates/fleet-util/src/nofollow.rs`, read: `HeldDir::write` writes a temporary file, syncs it
  and renames it over the name; `HeldDir::sync` syncs the directory on Unix and does nothing on
  Windows.
- The tag `version/0.8.8`, `crates/fleet-agent/src/update/installer.rs`: the marker and the
  outcome that version writes and reads.
- POSIX `rename()`, which replaces the target in one step for a reader of the directory. Recalled,
  not read again for this record.
- [Elastic Agent upgrade
  documentation](https://github.com/elastic/elastic-agent/blob/main/docs/upgrades.md), the update
  marker this design began from.

## Consequences

- Positive: each crash window between two files is gone. A crash leaves the record before or
  after one step, and each step is whole.
- Positive: an operator finds the self-update's state in one file. The manual lists one file
  instead of four.
- Positive: the leftover outcome of note 6 cannot take a version off probation. The switch drops
  any outcome.
- Negative / trade-offs: every step rewrites the whole record, with two syncs. The record is a
  few hundred bytes, and a self-update takes a handful of steps.
- Negative / trade-offs: a record that does not parse ends a probation without a word to the
  Server. The new version then runs as an ordinary start and never commits. The warning in the
  log is the only sign.
- Negative / trade-offs: clauses 6 and 7 keep a path for 0.8.8 in the code until no host updates
  from it.
- Negative / trade-offs: a host that ran a build of 0.8.9 before its release keeps a stray
  `update-retry.json` or `update-echo.json`. Nothing reads or removes it.
- Negative / trade-offs: a crash after a rollback to 0.8.8 and before the record's removal leaves
  a record 0.8.8 ignores. A later version that starts without a marker reports that rollback once
  more.
- Follow-ups: the table of the state directory in the manual, the changelog entries that name the
  files, and the overview's sentence on `update-echo.json`; removing clauses 6 and 7 once 0.8.8 is
  no longer a source of a self-update.

## Enforcement

These tests will carry `Verifies: CLT-self-update-state-one-record`. Each test of a former crash
window writes the record as one step leaves it and calls `on_start_as`, the start's seam in
[`crates/fleet-agent/src/update/installer.rs`](../../crates/fleet-agent/src/update/installer.rs).

- [`crates/fleet-agent/src/update/installer.rs`](../../crates/fleet-agent/src/update/installer.rs):
  - `the_self_update_record_is_owner_only` (clause 1), in place of the test that kept the
    marker and the outcome to the Client's account;
  - `a_write_cut_short_before_the_rename_leaves_the_record_as_it_was` (clause 2). A temporary
    file stands beside the record, and the start reads the record;
  - `a_rollback_cut_short_after_the_pointer_moved_still_reports_its_cause` (clause 4,
    finding 4);
  - `the_end_of_a_probation_leaves_its_outcome_and_no_probation` (clauses 3, 4, finding 5), in
    place of `a_marker_left_beside_its_outcome_is_reported_once`;
  - `an_install_over_a_standing_probation_writes_nothing` (clause 4, finding 2);
  - `the_switch_drops_an_outcome_left_from_an_earlier_update` (clause 4, note 6);
  - `a_failure_sets_its_echo_in_the_write_that_ends_the_probation` (clause 4);
  - `the_hand_over_of_a_rollback_sets_its_retry_in_the_same_write` (clause 4);
  - `a_start_reads_the_marker_of_0_8_8_once` (clause 6);
  - `a_marker_of_0_8_8_beside_a_record_is_read_again` (clause 6);
  - `a_rollback_of_a_probation_from_0_8_8_leaves_the_outcome_0_8_8_reads` (clause 7);
  - `an_unreadable_record_is_removed_and_the_start_is_ordinary` (clause 8);
  - `a_record_with_a_field_it_does_not_know_still_reads` (clauses 3, 8);
  - `spending_the_retry_drops_the_echo_in_the_same_write` (clause 4);
  - `a_rollback_cut_short_after_its_audit_entry_writes_no_second_one` (clause 9, note 5).
- The suite
  [`crates/fleet-agent/tests/self_update_e2e.rs`](../../crates/fleet-agent/tests/self_update_e2e.rs)
  kills and restarts children of the real binary. Its test
  `a_new_version_that_does_not_stay_up_is_rolled_back_and_reported_failed` checks
  `self-update.json` in place of `update-marker.json` (clauses 1, 4).

**Not mechanically decidable:** no test can cut power between the rename and the directory sync.
The review checks that every write of the record goes through `HeldDir::write` and
`HeldDir::sync` of `crates/fleet-util/src/nofollow.rs` (clause 2).
