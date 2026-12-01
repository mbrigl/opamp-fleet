# CLT-self-update-waits-for-probation: A self-update waits while the running version is on probation

- **Status:** ⚪ superseded by CLT-self-update-probation-reports-installing
- **Date:** 2026-11-30
- **Deciders:** Markus Brigl
- **Applies to:** the held self-update in `crates/fleet-agent/src/engine.rs`, the probation state of the self-update in `crates/fleet-agent/src/update/mod.rs`, the update marker in `crates/fleet-agent/src/update/installer.rs`, and every document that tells an operator when a Client updates itself

## Context

[CLT-self-update-commits-with-supervisors §9](CLT-self-update-commits-with-supervisors.md) lets a
new Client version run on probation until it commits. Under the earlier rule of
[CLT-self-update-signed-package](CLT-self-update-signed-package.md), the first reply of the Server
committed it. The Engine records that reply before it routes an offer, so no offer reached a run
on probation.

The commit now needs two facts: the Server has replied, and every Supervisor the marker names is
healthy again. A run can therefore have a reply and still be on probation. The wait for the second
fact is bounded by the probation deadline
([CLT-self-update-deadline-names-cause §4](CLT-self-update-deadline-names-cause.md)), 30 minutes
by default. An offer of another Client version can arrive in that window. A rollout that ships a
hotfix for a release that broke Collectors does exactly that.

The Engine installs such an offer today with no guard, verified in code:

- The install writes a new marker over the marker of the probation
  ([CLT-self-update-commits-with-supervisors §7](CLT-self-update-commits-with-supervisors.md)).
  Its previous version is the version on probation, which never committed.
- A rollback of the new version therefore returns to an unverified version. The version that
  reached the Server before is no longer a rollback target.
- The outcome of the first offer is never reported, so
  [CLT-self-update-commits-with-supervisors §10](CLT-self-update-commits-with-supervisors.md) loses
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

We will hold a verified self-update in the Engine while the running version is on probation, as
CLT-self-update-waits-for-installs holds one for an install.

1. **A run is on probation** from the start that counts its attempt
   ([CLT-self-update-commits-with-supervisors §9](CLT-self-update-commits-with-supervisors.md))
   until its probation settles.
   - The probation settles when the Client commits the version, or rolls it back at the deadline
     ([CLT-self-update-deadline-names-cause §4](CLT-self-update-deadline-names-cause.md)).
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

**Out of scope:**

- the report of an offer of the version on probation itself, which the Client already runs;
- a bound on the wait beyond the probation deadline;
- a run on probation whose self-update is not armed, which takes no package.

## Latitude

None.

## Alternatives considered

- **Refusing the offer with an "on probation" failure.** The Client would report `InstallFailed`
  and echo the offer's aggregate
  ([CLT-self-update-echo-outlasts-restarts](CLT-self-update-echo-outlasts-restarts.md)). The echo
  stops the Server from offering it again, so the hotfix never arrives without an operator.
- **Letting a new install drop the old probation.** The new marker would name the version on
  probation as its previous version. A broken host could then roll back to a version that never
  proved itself.
- **Doing nothing.** A second offer during a probation corrupts the marker. A host can end up on
  an unproven version with no way back.

## Sources / Prior art

- [CLT-self-update-commits-with-supervisors §7](CLT-self-update-commits-with-supervisors.md),
  [CLT-self-update-commits-with-supervisors §9](CLT-self-update-commits-with-supervisors.md) and
  [CLT-self-update-commits-with-supervisors §10](CLT-self-update-commits-with-supervisors.md), the
  marker, the commit and the outcome.
- [CLT-self-update-deadline-names-cause](CLT-self-update-deadline-names-cause.md), the deadline
  that bounds the wait.
- [CLT-self-update-waits-for-installs](CLT-self-update-waits-for-installs.md) and
  [CLT-self-update-waits-for-applies](CLT-self-update-waits-for-applies.md), the shape of a held
  self-update.
- [CLT-self-update-retries-once](CLT-self-update-retries-once.md), the retry a refusal would
  forgo.
- The review of the self-update path on the branch `feat/client-bounds`, which traced the marker
  overwrite in `crates/fleet-agent/src/engine.rs` and `crates/fleet-agent/src/update/installer.rs`.

## Consequences

- Positive: a rollout may offer a new Client version at any time. A version on probation commits
  or rolls back before the next one installs, and its outcome reaches the Server.
- Negative / trade-offs: a self-update can wait for the whole probation deadline, 30 minutes by
  default. A hotfix for a broken release then reaches a host only after the broken one rolls back.
- Follow-ups: none.

## Enforcement

These tests will carry `Verifies: CLT-self-update-waits-for-probation`:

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
