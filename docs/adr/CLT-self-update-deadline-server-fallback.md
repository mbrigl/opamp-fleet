# CLT-self-update-deadline-server-fallback: A new Client version that has not committed by a deadline rolls back and says why, the Server when no Supervisor is named

- **Status:** 🟢 accepted
- **Date:** 2026-11-30
- **Deciders:** Markus Brigl
- **Applies to:** the update marker, the start of a run on probation and the rollback in `crates/fleet-agent/src/update/installer.rs`, the self-update state in `crates/fleet-agent/src/update/mod.rs`, the run in `crates/fleet-agent/src/service/runtime.rs`, the `[packages] probation_deadline_secs` key and its check in `crates/fleet-agent/src/config.rs`, and every document that tells an operator when a Client rolls back
- **Supersedes:** [CLT-self-update-deadline-names-cause](CLT-self-update-deadline-names-cause.md)

## Context

This record restates
[CLT-self-update-deadline-names-cause](CLT-self-update-deadline-names-cause.md). It changes
clause 5 only. Every other clause stands as it was, with its number. It also corrects one sentence
of the *Consequences* on how an operator gets a rolled-back version again.

Clause 5 of that record names two texts. With a recorded reply, the outcome names the Supervisors
that were not healthy again. The record does not say what the outcome reads when the marker
records a reply but names no Supervisor down. Its *Latitude* is None. Its words then yield
"its Supervisors  were not healthy", with no name.

The case occurs after a restart, verified in code:

- A run of the new version reaches the Server. The marker records the reply.
- The process restarts. The next run sees its Supervisors healthy, and the marker records none
  down.
- That run does not reach the Server before the deadline. No reply of its own commits it.

The run that rolled back did not reach the Server. So the Server is its cause. The code already
takes that fallback (`past_deadline` in `crates/fleet-agent/src/update/installer.rs`), and the
review of the self-update path named the gap. The human chose the Server's text for this case.

The rest of this section is the predecessor's context, unchanged. Its "this record" is
CLT-self-update-deadline-names-cause.

This record restates
[CLT-self-update-probation-deadline](CLT-self-update-probation-deadline.md) and changes what the
outcome of a deadline rollback says (clause 5). That record names one cause: the version did not
reach the Server. Since
[CLT-self-update-commits-with-supervisors §9](CLT-self-update-commits-with-supervisors.md), a
commit also waits for the Supervisors that were healthy at the switch. A version that reached the
Server, but whose Supervisors did not recover, then rolls back with a text that blames the Server.
An operator looks for the fault in the wrong place. The human chose two texts, one per cause.

[CLT-self-update-signed-package](CLT-self-update-signed-package.md) decides how a new Client
version proves itself (clause 9). The previous run writes a marker before it moves the `current`
pointer. Each start of the new version counts an attempt. Past three attempts the new version
points `current` back and exits, and the service manager starts the previous version. Otherwise
the run proceeds on probation, and the first reply from the Server commits it. The clause states
the bar: "it reached the Server", not "it survived a clock".

The attempt bound catches a version that crashes. It does not catch one that stays up and never
reaches the Server:

- a TLS or proxy regression in the new build;
- a configuration key the new version reads differently, so it dials the wrong endpoint;
- a build that hangs before its first exchange.

Such a run stays on probation for as long as it runs. The service manager never restarts it, so
no further attempt is counted. The host is off the fleet on a version that cannot connect, and
only a person on the host can bring it back.

A deadline adds a clock beside the bar, not instead of it. The commit still needs a reply. A
version that has had no reply within the deadline is treated as one that used up its attempts.
The previous version reached the Server before it installed the new one, so it is the better
bet.

The human chose 30 minutes as the default and a key that changes it.

## Decision

We will roll a Client version on probation back when no reply has committed it within a deadline.

1. **`[packages] probation_deadline_secs` sets the deadline.**
   - The default is 1 800 seconds.
   - The Client must refuse `0` when it loads its configuration.
   - The new version reads the key from its own configuration.
2. **The marker records the switch.**
   - The installing run must write the time of the switch into the marker, in Unix seconds.
   - A run that finds a marker without that time must write the current time into it before it
     proceeds. That covers a marker written by a version before this decision.
3. **A start past the deadline rolls back.**
   - When a start finds the deadline passed, the Client must point `current` back and exit, as a
     start past its attempts does
     ([CLT-self-update-commits-via-record §9](CLT-self-update-commits-via-record.md)).
4. **A run on probation that reaches the deadline rolls back.**
   - The run must watch the deadline from the switch the marker records.
   - When the deadline passes before a reply has committed the version, the run must point
     `current` back and end with the update's exit code.
   - A reply that arrives first commits the version as before, and the watch ends.
5. **The previous version reports why.**
   - The run on probation must record in the marker that a reply has come.
   - It must also record which named Supervisors were not healthy again when the deadline passed.
   - Without a recorded reply, the outcome reads `did not reach the Server within <n> s`.
   - With a recorded reply and a named Supervisor recorded down, the outcome reads
     `its Supervisors <names> were not healthy again within <n> s`. The names are comma-separated.
   - With a recorded reply and no named Supervisor recorded down, the outcome reads
     `did not reach the Server within <n> s`. The run that rolled back had no reply of its own.
   - The previous version reports the package as failed, as after a rollback for attempts.

**Out of scope:**

- the bar of the commit, which
  [CLT-self-update-commits-via-record](CLT-self-update-commits-via-record.md) decides;
- the number of attempts;
- whether the Server offers the same version again after a failure;
- a deadline on a Supervisor's install.

## Latitude

None.

## Alternatives considered

- **Ending a run on probation at the deadline as a failed attempt.** The service manager starts
  the same version again, and the rollback comes after three deadlines, an hour and a half at
  the default. A version that cannot connect does not connect on the next start either.
- **Committing a version that survives a time without a reply.** It commits exactly the version
  this decision is about. CLT-self-update-signed-package rejects "it survived a clock" for that
  reason.
- **A fixed deadline without a key.** A site with long maintenance windows of the Server would
  roll every updated host back. The key lets it widen the deadline.
- **Counting the deadline from each start.** A version that crashes and restarts would reset its
  own clock.
- **Doing nothing.** A build that cannot connect strands every host it reaches until someone logs
  in to each.
- **A third text for a reply in an earlier run,** such as `reached the Server in an earlier run,
  but not within <n> s`. It tells the operator the version once reached the Server. The run that
  rolled back did not, and its Supervisors were healthy, so the Server is still where to look. The
  human rejected a third text for one more branch with no other remedy.
- **The predecessor's words read as written.** The outcome would read `its Supervisors  were not
  healthy again`, with no name. It blames Supervisors that were healthy.

## Sources / Prior art

- [CLT-self-update-commits-via-record §7](CLT-self-update-commits-via-record.md) to
  [CLT-self-update-commits-via-record §10](CLT-self-update-commits-via-record.md).
- Kubernetes Deployment, `progressDeadlineSeconds`: a rollout that makes no progress within the
  deadline is marked failed:
  <https://kubernetes.io/docs/concepts/workloads/controllers/deployment/#progress-deadline-seconds>.
- Android A/B system updates mark a slot successful only after boot completes, and fall back
  otherwise: <https://source.android.com/docs/core/ota/ab>.
- The review of the self-update path on the branch `feat/client-bounds`, its note on a reply
  recorded with no Supervisor down.

## Consequences

- Positive: a Client release that starts but cannot reach the Server undoes itself on every host
  within the deadline.
- Negative / trade-offs: a Server outage longer than the deadline, during a rollout, rolls the
  updated hosts back. They then run the previous version, which works, and report the update
  failed. The retry of
  [CLT-self-update-retry-in-record](CLT-self-update-retry-in-record.md) offers the version once
  more after its delay. To get it sooner, the operator offers a new version. The deadline uses the
  wall clock across restarts, so a large clock step on the host moves it.
- Follow-ups: none.
  [CLT-self-update-retry-in-record](CLT-self-update-retry-in-record.md) decides the retry of a
  rolled-back version.

## Enforcement

These tests will carry `Verifies: CLT-self-update-deadline-server-fallback`. The tests of
CLT-self-update-deadline-names-cause move to this marker:

- [`crates/fleet-agent/src/update/installer.rs`](../../crates/fleet-agent/src/update/installer.rs):
  - `a_start_past_the_deadline_points_current_back` (clause 3);
  - `a_marker_without_a_switch_time_gets_one_on_start` (clause 2);
  - `the_outcome_of_a_deadline_rollback_names_the_deadline` (clause 5);
  - `a_deadline_rollback_after_a_reply_names_the_supervisors` (clause 5);
  - `a_rollback_cut_short_after_the_pointer_moved_still_reports_its_cause` (clause 5);
  - `a_rollback_cut_short_before_the_pointer_moved_is_done_again` (clause 5);
  - `a_marker_left_beside_its_outcome_is_reported_once` (clause 5);
  - `the_watch_passes_when_the_deadline_runs_out` (clause 4), under a paused clock.
- [`crates/fleet-agent/src/update/mod.rs`](../../crates/fleet-agent/src/update/mod.rs):
  - `the_marker_records_the_reply_and_the_supervisors_down_until_the_deadline` (clause 5);
  - `a_run_on_probation_without_a_reply_rolls_back_at_the_deadline` (clause 4);
  - `a_reply_before_the_deadline_commits_and_ends_the_watch` (clause 4).
- [`crates/fleet-agent/src/engine.rs`](../../crates/fleet-agent/src/engine.rs):
  - `the_marker_records_the_named_supervisors_still_down_after_a_reply` (clause 5);
  - `a_graceful_stop_on_probation_neither_commits_nor_records` (clause 5).
- [`crates/fleet-agent/src/config.rs`](../../crates/fleet-agent/src/config.rs):
  `a_probation_deadline_of_zero_is_refused` (clause 1).
- The end-to-end test
  [`crates/fleet-agent/tests/self_update_e2e.rs`](../../crates/fleet-agent/tests/self_update_e2e.rs):
  `a_new_version_that_never_reaches_the_server_rolls_back_at_its_deadline` (clauses 4, 5).

A new test with the same marker, in
[`crates/fleet-agent/src/update/installer.rs`](../../crates/fleet-agent/src/update/installer.rs):
`a_deadline_rollback_after_a_reply_with_no_supervisor_down_names_the_server` (clause 5). The
marker records a reply and no Supervisor down. The outcome names the Server and no Supervisor.
