# CLT-supervisor-echo-outlasts-restarts: The echo of a failed Supervisor package outlasts a restart

- **Status:** 🟡 proposed
- **Date:** 2026-11-30
- **Deciders:** Markus Brigl
- **Applies to:** the echo of `all_packages_hash` and the package statuses of a Supervisor Agent in `crates/fleet-agent/src/supervisor/agent.rs` and `crates/fleet-agent/src/supervisor/agent/packages.rs`, the package records of a Supervisor Agent in `crates/fleet-agent/src/storage.rs` and `crates/fleet-agent/src/supervisor/ports.rs`, and every document that tells an operator what a Client does after a failed package

## Context

[PKG-signed-packages-and-delivery §50](PKG-signed-packages-and-delivery.md) decides that success
and failure both echo the offered `all_packages_hash`. The echo stops the Server from offering the
same bytes again: "a refusal is a report, not a loop". Only the installed package is kept in the
Agent's state.

The echo of a failure lives only in the process that reported it. A restarted Client loads the
installed record and nothing else. Its first report for that Supervisor Agent echoes no aggregate
and names no failure. The Server's offer gate compares the reported aggregate with the assigned
one and offers again. The Client finds the failed hash is not the installed one, downloads it and
installs it again. Each restart of the host costs one more download and failed install. A refused
offer, for a bad signature or a version under the floor, costs one more refusal report.

The restart also hides the failure. The report shows the last good install, or no package, and no
error. An operator who looks after the restart sees nothing failed.

[CLT-self-update-echo-outlasts-restarts](CLT-self-update-echo-outlasts-restarts.md) closes the
same gap for the Client's own Agent. It left the Supervisor Agents as a follow-up. A read of the
code confirmed the gap for them. The human chose to fix it in the same pull request.

## Decision

We will keep the echo and the status of a Supervisor Agent's failed package in that Agent's state,
so every start reports them until another offer arrives.

1. **The Client records the failure.**
   - When an offer to a Supervisor Agent ends in `InstallFailed` or a refusal, the Client must
     write `package-echo.json` into that Agent's state directory.
   - The file names the offer's aggregate, hex-encoded, and the package status the Client
     reports: the package's name, the offered version and hash, and the error message.
   - It writes the file before it reports, so a crash between the two leaves the record in place.
2. **Every start reports it.**
   - A start that finds the file must echo its aggregate from that Agent's first report.
   - The first report names the package as `InstallFailed` with the recorded error, beside the
     installed package it still runs.
3. **Another offer ends it.**
   - An offer of another aggregate to that Agent removes the file.
   - An installed package removes it too.
4. **An unreadable file is ignored.** The Client logs a warning and starts as if no file were
   there, as it does for an unreadable installed record.

**Out of scope:**

- the Client's own Agent, which CLT-self-update-echo-outlasts-restarts decides;
- a retry of a failed Supervisor package, which nothing does today;
- what the Server does with a reported failure.

## Latitude

None.

## Alternatives considered

- **A field in `installed-package.json`.** One file fewer. The record names what the Agent runs,
  and removing it means the Agent has no package. A failure beside it would change both meanings.
- **One file for every Agent of the Client.** The self-update file follows the update outcome
  and its retry. A Supervisor's failure follows its own offer and its own directory.
- **Keeping only the echo.** The loop ends, but the restart still hides the failure from the
  operator. The Server shows the old version as if nothing had happened.
- **Letting the Server stop offering after a reported failure.** The Server only records a
  reported failure today. A Server-side rule changes the rollout's state machine for every Agent
  type, and a Server restart or a lost report reopens the loop.
- **Doing nothing.** Every restart reinstalls a failed package once and hides its failure.

## Sources / Prior art

- [PKG-signed-packages-and-delivery §49](PKG-signed-packages-and-delivery.md),
  [PKG-signed-packages-and-delivery §50](PKG-signed-packages-and-delivery.md).
- [CLT-self-update-echo-outlasts-restarts](CLT-self-update-echo-outlasts-restarts.md).
- OpAMP specification, `PackageStatuses.server_provided_all_packages_hash`:
  <https://opentelemetry.io/docs/specs/opamp/>.
- The defect as found by a read of the code: the failure sets the echo and the error in memory
  only, the store keeps only an installed package, and the Server's gate `packages_offer` offers
  whenever the reported aggregate differs from the assigned one.

## Consequences

- Positive: a failed package stays failed across restarts until the Server offers something else.
  A host no longer reinstalls it on each boot, and the operator still sees the failure.
- Negative / trade-offs: one more file in each Supervisor Agent's state directory. An operator who
  wants the failed package tried again needs a new offer.
- Follow-ups: whether a failed Supervisor package should earn a retry, as a self-update does.

## Enforcement

These tests will carry `Verifies: CLT-supervisor-echo-outlasts-restarts`:

- [`crates/fleet-agent/src/supervisor/agent.rs`](../../crates/fleet-agent/src/supervisor/agent.rs):
  - `a_failed_package_writes_its_record_before_it_reports` (clause 1);
  - `a_refused_offer_writes_its_record` (clause 1);
  - `a_start_with_a_recorded_failure_echoes_it_and_reports_it` (clause 2);
  - `an_offer_of_another_aggregate_removes_the_recorded_failure` (clause 3);
  - `an_installed_package_removes_the_recorded_failure` (clause 3).
- [`crates/fleet-agent/src/storage.rs`](../../crates/fleet-agent/src/storage.rs):
  `an_unreadable_failure_record_is_ignored` (clause 4).
