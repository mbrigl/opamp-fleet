# CLT-self-update-probation-reports-installing: A version on probation reports its own package `Installing` and holds a self-update until it commits

- **Status:** 🟢 accepted
- **Date:** 2026-11-30
- **Deciders:** Markus Brigl
- **Applies to:** the held self-update and the report of the Client's own package in `crates/fleet-agent/src/engine.rs`, the answer to an offer the Client already has in `crates/fleet-agent/src/supervisor/agent/packages.rs`, the probation state of the self-update in `crates/fleet-agent/src/update/mod.rs`, the update marker in `crates/fleet-agent/src/update/installer.rs`, and every document that tells an operator when a Client updates itself or what it reports on probation
- **Supersedes:** [CLT-self-update-waits-for-probation](CLT-self-update-waits-for-probation.md)

## Context

This record restates
[CLT-self-update-waits-for-probation](CLT-self-update-waits-for-probation.md). It takes into
scope the report of an offer of the version on probation itself, which that record left out. It
adds clauses 7 to 9 and drops that item from *Out of scope*. Every other clause stands as it was,
with its number.

The review of the self-update path found the gap, and the review of its fixes found it still
open. Verified in code:

- A version on probation does not echo the offer's aggregate at its start. The Server's offer
  gate therefore offers the same set again.
- The Client's own Agent answers that offer as one it already has (`already_has` in
  `crates/fleet-agent/src/supervisor/agent/packages.rs`). It echoes the aggregate and reports the
  package `Installed`.
- Before
  [CLT-self-update-commits-with-supervisors §9](CLT-self-update-commits-with-supervisors.md)
  waited for the Supervisors, the same reply committed the version. Now the commit can wait until
  the probation deadline, and the version can still roll back.

A rollout that gates its waves on `Installed` then advances past a host that has not met the
commit's bar. The operator sees `Installed`, and then `InstallFailed` from the previous version.
The answer also departs from
[CLT-self-update-commits-via-record §10](CLT-self-update-commits-via-record.md): the
echo there follows a terminal status, and a probation is not one.

The human chose: a version on probation reports its own package `Installing` and names the
probation's deadline. It echoes the aggregate only at the commit. `Installed` then means the
version passed the commit's bar.

The rest of this section is the predecessor's context. Its words are unchanged. Where it cites a
rule in force, it names the record that now holds that rule.

[CLT-self-update-commits-via-record §9](CLT-self-update-commits-via-record.md) lets a
new Client version run on probation until it commits. Under the earlier rule of
[CLT-self-update-signed-package](CLT-self-update-signed-package.md), the first reply of the Server
committed it. The Engine records that reply before it routes an offer, so no offer reached a run
on probation.

The commit now needs two facts: the Server has replied, and every Supervisor the marker names is
healthy again. A run can therefore have a reply and still be on probation. The wait for the second
fact is bounded by the probation deadline
([CLT-self-update-deadline-server-fallback §4](CLT-self-update-deadline-server-fallback.md)), 30
minutes by default. An offer of another Client version can arrive in that window. A rollout that
ships a hotfix for a release that broke Collectors does exactly that.

The Engine installs such an offer today with no guard, verified in code:

- The install writes a new marker over the marker of the probation
  ([CLT-self-update-commits-via-record §7](CLT-self-update-commits-via-record.md)).
  Its previous version is the version on probation, which never committed.
- A rollback of the new version therefore returns to an unverified version. The version that
  reached the Server before is no longer a rollback target.
- The outcome of the first offer is never reported, so
  [CLT-self-update-commits-via-record §10](CLT-self-update-commits-via-record.md) loses
  it.
- The run's in-memory probation still acts on the old marker. A later commit or record of it can
  delete or overwrite the new marker.

[CLT-self-update-waits-for-installs](CLT-self-update-waits-for-installs.md) and
[CLT-self-update-waits-for-applies](CLT-self-update-waits-for-applies.md) already hold a verified
self-update while something on the host is unsettled. A probation is such a state, and the
deadline bounds it. So a wait for it ends. The human chose to hold the offer until the probation
settles, by its commit or by its rollback.

No accepted clause asks the Client to install an offer at once. A hold adds a wait to the ones
CLT-self-update-waits-for-installs and CLT-self-update-waits-for-applies define. It changes no
clause of theirs.

## Decision

We will hold a verified self-update while the running version is on probation, and report that
version `Installing` until it commits.

1. **A run is on probation** from the start that counts its attempt
   ([CLT-self-update-commits-via-record §9](CLT-self-update-commits-via-record.md))
   until its probation settles.
   - The probation settles when the Client commits the version, or rolls it back at the deadline
     ([CLT-self-update-deadline-server-fallback §4](CLT-self-update-deadline-server-fallback.md)).
   - An ordinary run, one that found no marker, holds nothing for a probation.
2. **The held self-update names the wait.**
   - The Client's own Agent stays `Installing`.
   - Its status names the wait: `waiting for the probation of <version>`, the version the running
     Client reports.
   - When a Supervisor installs or applies during a probation, the status names the probation.
3. **The commit releases it.**
   - When the Client commits the version on probation, the status stops naming the probation.
   - The Engine installs the held self-update after the next reply of the Server, as
     [CLT-self-update-waits-for-installs §3](CLT-self-update-waits-for-installs.md) decides.
   - An install or an apply that still runs keeps it held, as CLT-self-update-waits-for-installs
     and CLT-self-update-waits-for-applies decide.
4. **A rollback installs nothing that was held.**
   - A probation that rolls back ends the run. The held self-update installs nothing, as
     [CLT-self-update-waits-for-installs §5](CLT-self-update-waits-for-installs.md) decides.
   - The previous version reports the rollback. The Server offers the held version again as its
     rollout decides.
5. **A held self-update leaves the probation alone.**
   - While a version is on probation, the Engine must not write a marker or move `current` for
     another version.
   - The marker of the probation stays the one the Client commits or rolls back.
6. **[CLT-self-update-waits-for-installs §4](CLT-self-update-waits-for-installs.md) holds for a
   probation as written.** A staged self-update takes no more Supervisor packages.
7. **An offer of the version on probation reports `Installing`.**
   - While a version is on probation, the Client's own Agent must not report its package
     `Installed`.
   - When the Server offers that same version, the Client's own Agent reports the package
     `Installing`, with the status `on probation until <time>`.
   - `<time>` is the probation deadline, in UTC, in RFC 3339 form.
   - The Client must not echo the offer's aggregate while the version is on probation.
   - The Client downloads and installs nothing for that offer.
8. **The commit reports `Installed`.**
   - When the Client commits the version, its own Agent reports the package `Installed`.
   - It then echoes the offer's aggregate, as
     [CLT-self-update-commits-via-record §10](CLT-self-update-commits-via-record.md)
     decides for a terminal status.
   - `Installed` therefore means that the version has met the commit's bar.
9. **A rollback reports the failure as before.** The previous version reports the package failed
   and echoes the aggregate, as
   [CLT-self-update-echo-in-record](CLT-self-update-echo-in-record.md) decides.

**Out of scope:**

- a bound on the wait beyond the probation deadline;
- a run on probation whose self-update is not armed, which takes no package;
- how the Server's rollout reads `Installing` and `Installed`.

## Latitude

None.

## Alternatives considered

- **Reporting `Installed` on probation, as today.** The code needs no change. A rollout that
  gates its waves on `Installed` advances past a host that may still roll back. The human rejected
  it for that reason.
- **Refusing the offer with an "on probation" failure.** The Client would report `InstallFailed`
  and echo the offer's aggregate
  ([CLT-self-update-echo-in-record](CLT-self-update-echo-in-record.md)). The echo
  stops the Server from offering it again, so the hotfix never arrives without an operator.
- **Letting a new install drop the old probation.** The new marker would name the version on
  probation as its previous version. A broken host could then roll back to a version that never
  proved itself.
- **Doing nothing.** A second offer during a probation corrupts the marker. A host can end up on
  an unproven version with no way back.

## Sources / Prior art

- [CLT-self-update-commits-via-record §7](CLT-self-update-commits-via-record.md),
  [CLT-self-update-commits-via-record §9](CLT-self-update-commits-via-record.md) and
  [CLT-self-update-commits-via-record §10](CLT-self-update-commits-via-record.md), the
  marker, the commit and the outcome.
- [CLT-self-update-deadline-server-fallback](CLT-self-update-deadline-server-fallback.md), the
  deadline that bounds the wait.
- [CLT-self-update-waits-for-installs](CLT-self-update-waits-for-installs.md) and
  [CLT-self-update-waits-for-applies](CLT-self-update-waits-for-applies.md), the shape of a held
  self-update.
- [CLT-self-update-retry-in-record](CLT-self-update-retry-in-record.md), the retry a refusal would
  forgo.
- [CLT-self-update-echo-in-record](CLT-self-update-echo-in-record.md), the echo
  of a rollback.
- The review of the self-update path on the branch `feat/client-bounds`, which traced the marker
  overwrite in `crates/fleet-agent/src/engine.rs` and `crates/fleet-agent/src/update/installer.rs`.
  Its finding on the early `Installed`, and the review of its fixes, which found it still open.
- OpAMP specification, `PackageStatusEnum` and
  `PackageStatuses.server_provided_all_packages_hash`: <https://opentelemetry.io/docs/specs/opamp/>.

## Consequences

- Positive: a rollout may offer a new Client version at any time. A version on probation commits
  or rolls back before the next one installs, and its outcome reaches the Server.
- Positive: `Installed` for the Client's own package means the version passed the commit's bar. A
  rollout that gates its waves on it advances only past hosts that will not roll back.
- Negative / trade-offs: a self-update can wait for the whole probation deadline, 30 minutes by
  default. A hotfix for a broken release then reaches a host only after the broken one rolls back.
- Negative / trade-offs: without an echo, the Server's gate repeats its offer in its replies until
  the commit. The Client answers each one with the same status and downloads nothing.
- Follow-ups: none.

## Enforcement

These tests will carry `Verifies: CLT-self-update-probation-reports-installing`. The tests of
CLT-self-update-waits-for-probation move to this marker:

- [`crates/fleet-agent/src/engine.rs`](../../crates/fleet-agent/src/engine.rs):
  - `a_self_update_offered_on_probation_waits_and_names_it` (clauses 1, 2);
  - `an_ordinary_run_holds_no_self_update_for_a_probation` (clause 1);
  - `a_probation_is_named_before_an_install_or_an_apply` (clause 2);
  - `the_commit_of_a_probation_releases_a_held_self_update` (clause 3);
  - `a_probation_that_rolls_back_installs_no_held_self_update` (clause 4);
  - `a_self_update_held_on_probation_leaves_the_marker_alone` (clause 5).
- The end-to-end test
  [`crates/fleet-agent/tests/self_update_e2e.rs`](../../crates/fleet-agent/tests/self_update_e2e.rs):
  `a_version_offered_on_probation_installs_after_the_commit` (clauses 2, 3). A real Server offers
  a second version while the first waits for a named Supervisor. The Client's log shows the wait,
  the commit, then the second install.

New tests with the same marker:

- [`crates/fleet-agent/src/engine.rs`](../../crates/fleet-agent/src/engine.rs), with the Engine's
  probation fixture:
  - `an_offer_of_the_version_on_probation_reports_installing_until_its_deadline` (clause 7);
  - `an_offer_of_the_version_on_probation_echoes_nothing_and_downloads_nothing` (clause 7);
  - `the_commit_reports_installed_and_echoes_the_offers_aggregate` (clause 8);
  - `an_offer_on_probation_that_rolls_back_is_never_installed_or_echoed` (clauses 7, 9).
- [`crates/fleet-agent/src/update/installer.rs`](../../crates/fleet-agent/src/update/installer.rs):
  - `a_rollback_after_an_offer_on_probation_reports_the_failure_and_its_echo` (clause 9);
  - `the_deadline_of_a_probation_is_its_switch_plus_the_deadline_in_utc` (clause 7).
- The end-to-end test
  [`crates/fleet-agent/tests/self_update_e2e.rs`](../../crates/fleet-agent/tests/self_update_e2e.rs):
  `a_version_offered_again_on_probation_reports_installing_until_the_commit` (clauses 7, 8). A
  real Server offers the version on probation again while it waits for a named Supervisor. The
  Server's view shows `Installing` with the deadline until the commit, then `Installed`. The
  Server's view does not show the echo, so the Engine's tests above decide that nothing is echoed
  until the commit.
