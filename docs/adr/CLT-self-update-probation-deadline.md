# CLT-self-update-probation-deadline: A new Client version that has not reached the Server by a deadline rolls back

- **Status:** ⚪ superseded by CLT-self-update-deadline-names-cause
- **Date:** 2026-11-29
- **Deciders:** Markus Brigl
- **Applies to:** the update marker, the start of a run on probation and the rollback in `crates/fleet-agent/src/update/installer.rs`, the self-update state in `crates/fleet-agent/src/update/mod.rs`, the run in `crates/fleet-agent/src/service/runtime.rs`, the `[packages] probation_deadline_secs` key and its check in `crates/fleet-agent/src/config.rs`, and every document that tells an operator when a Client rolls back

## Context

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
     ([CLT-self-update-signed-package §9](CLT-self-update-signed-package.md)).
4. **A run on probation that reaches the deadline rolls back.**
   - The run must watch the deadline from the switch the marker records.
   - When the deadline passes before a reply has committed the version, the run must point
     `current` back and end with the update's exit code.
   - A reply that arrives first commits the version as before, and the watch ends.
5. **The previous version reports why.**
   - The outcome names the deadline: `did not reach the Server within <n> s`.
   - The previous version reports the package as failed, as after a rollback for attempts.

**Out of scope:**

- the bar of the commit, which
  [CLT-self-update-commits-with-supervisors](CLT-self-update-commits-with-supervisors.md) decides;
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

## Sources / Prior art

- [CLT-self-update-signed-package §7](CLT-self-update-signed-package.md) to
  [CLT-self-update-signed-package §10](CLT-self-update-signed-package.md).
- Kubernetes Deployment, `progressDeadlineSeconds`: a rollout that makes no progress within the
  deadline is marked failed:
  <https://kubernetes.io/docs/concepts/workloads/controllers/deployment/#progress-deadline-seconds>.
- Android A/B system updates mark a slot successful only after boot completes, and fall back
  otherwise: <https://source.android.com/docs/core/ota/ab>.

## Consequences

- Positive: a Client release that starts but cannot reach the Server undoes itself on every host
  within the deadline.
- Negative / trade-offs: a Server outage longer than the deadline, during a rollout, rolls the
  updated hosts back. They then run the previous version, which works, and report the update
  failed. The operator offers it again. The deadline uses the wall clock across restarts, so a
  large clock step on the host moves it.
- Follow-ups: whether a rolled-back host retries the same version by itself after a while.

## Enforcement

These tests will carry `Verifies: CLT-self-update-probation-deadline`:

- [`crates/fleet-agent/src/update/installer.rs`](../../crates/fleet-agent/src/update/installer.rs):
  - `a_start_past_the_deadline_points_current_back` (clause 3);
  - `a_marker_without_a_switch_time_gets_one_on_start` (clause 2);
  - `the_outcome_of_a_deadline_rollback_names_the_deadline` (clause 5);
  - `the_watch_passes_when_the_deadline_runs_out` (clause 4), under a paused clock.
- [`crates/fleet-agent/src/update/mod.rs`](../../crates/fleet-agent/src/update/mod.rs):
  - `a_run_on_probation_without_a_reply_rolls_back_at_the_deadline` (clause 4);
  - `a_reply_before_the_deadline_commits_and_ends_the_watch` (clause 4).
- [`crates/fleet-agent/src/config.rs`](../../crates/fleet-agent/src/config.rs):
  `a_probation_deadline_of_zero_is_refused` (clause 1).
