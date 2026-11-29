# CLT-self-update-waits-for-installs: A self-update waits while a Supervisor installs

- **Status:** 🟡 proposed
- **Date:** 2026-11-29
- **Deciders:** Markus Brigl
- **Applies to:** the hand-over of a verified package in `crates/fleet-agent/src/engine.rs`, the self-update state in `crates/fleet-agent/src/update/mod.rs`, the package status of an Agent in `crates/fleet-agent/src/supervisor/agent/packages.rs`, and every document that tells an operator when a Client updates itself

## Context

[CLT-self-update-signed-package](CLT-self-update-signed-package.md) decides how the Client installs
a new version of itself. It stages the version, proves it, moves the `current` pointer and exits.
The service manager then starts the new version (clause 8). Its follow-ups name one gap:
*deferring a self-update while a Managed Process is mid-install, so two swaps never overlap on one
host*.

A rollout may offer the Client and a Managed Process a package in the same round. Each download
runs on its own, and either may finish first. Today the Engine installs a verified self-update at
once. Two cases go wrong:

- **A Supervisor is installing.** The Client's exit stops every Supervisor with it. The other
  install is cut short between its own swap and its apply grace
  ([CLT-plugins-act-through-the-core](CLT-plugins-act-through-the-core.md)). The next process
  starts the Managed Process on whatever its pointer then names.
- **A Supervisor's package arrives after the self-update is staged.** The Engine hands it to the
  Supervisor, and the run ends while it installs.

The Engine already knows both facts. Each Agent's package status says whether it is `Installing`.
The self-update state says whether the run must end. A Supervisor's install is bounded by its own
apply grace. So a wait for it ends.

An Agent whose package waits says so in its status. The Client already names a wait for the second
service there ([CLT-accounts-service-runs-under §17](CLT-accounts-service-runs-under.md)).

## Decision

We will hold a verified self-update in the Engine while any Supervisor of the Client has a package
installing, and install it once none has.

1. **A Supervisor is installing** from the hand-over of a verified package to its adapter until the
   adapter reports the package's outcome.
   - A Supervisor that is retired installs nothing more.
   - A Supervisor whose adapter has ended installs nothing more, though it reported no outcome.
     Otherwise a held self-update would wait for the rest of the run.
2. **A held self-update keeps its staged artifact.**
   - The Client's own Agent stays `Installing`.
   - Its status names the wait: `waiting for the install of <Supervisor>`, the `[[supervisor]]`
     block's name.
   - The status clears the wait when the self-update proceeds.
3. **The last outcome releases it.**
   - When the last installing Supervisor reports its outcome, the status stops naming a wait.
   - The Engine installs the held self-update after the next reply of the Server, as
     [CLT-self-update-signed-package](CLT-self-update-signed-package.md) decides. Only after a
     reply may a staged self-update end the run. The outcome's report draws that reply.
   - A Supervisor's package that arrives while a self-update is held is handed over as usual. The
     self-update waits for it too.
4. **A staged self-update takes no more Supervisor packages.**
   - Once a self-update has moved the `current` pointer, the Engine hands no package to a
     Supervisor.
   - It deletes the artifact and reports no outcome for it. The Server keeps offering the package,
     and the next version installs it.
5. **A run that ends while a self-update is held installs nothing.**
   - The Engine deletes the staged artifact.
   - It reports no outcome. The Server offers the self-update again to the next run.

**Out of scope:**

- a self-update that waits for anything but a Supervisor's install, such as a configuration
  apply;
- a bound on the wait beyond the apply grace that bounds each install;
- coordinating installs across hosts.

## Latitude

None.

## Alternatives considered

- **Refusing a self-update while a Supervisor installs.** The Client reports `InstallFailed`, and
  the Server stops offering the package for that offer. The operator has to re-offer it by hand.
  A wait that ends by itself costs nothing.
- **Holding Supervisor packages while a self-update is held.** It ends the self-update's wait
  sooner. A Supervisor's package then waits for a restart that may fail and roll back. Installs
  that are already running are bounded, and new ones arriving during the wait are rare.
- **A lock file on the host shared by every install.** It would order swaps across processes, but
  only one process installs here. The Engine already holds both facts in memory.
- **Doing nothing.** A rollout that updates the Client and a Managed Process in one round leaves
  some hosts with a cut-short install, depending on which download finished first.

## Sources / Prior art

- [CLT-self-update-signed-package](CLT-self-update-signed-package.md), its follow-up and clauses
  8 to 10.
- OpAMP specification, `PackageStatus` with `Installing` and `error_message`, the status that
  carries a wait: <https://opentelemetry.io/docs/specs/opamp/>.
- [CLT-accounts-service-runs-under §17](CLT-accounts-service-runs-under.md), the wait an
  `Installing` status already names.

## Consequences

- Positive: a rollout may offer the Client and its Managed Processes packages in one round. No
  install is cut short by the Client's restart.
- Negative / trade-offs: a self-update can wait as long as the slowest Supervisor's apply grace.
  A Supervisor package dropped under clause 4 is downloaded twice.
- Follow-ups: whether a configuration apply should hold a self-update too.

## Enforcement

These tests carry `Verifies: CLT-self-update-waits-for-installs`:

- [`crates/fleet-agent/src/engine.rs`](../../crates/fleet-agent/src/engine.rs):
  - `a_self_update_waits_for_an_installing_supervisor_and_names_it` (clauses 1, 2);
  - `a_supervisor_whose_adapter_ended_holds_no_self_update` (clause 1);
  - `the_last_supervisor_outcome_releases_a_held_self_update` (clause 3);
  - `a_staged_self_update_hands_no_package_to_a_supervisor` (clause 4);
  - `a_run_ending_with_a_held_self_update_installs_nothing` (clause 5).
- [`crates/fleet-agent/src/transport/mod.rs`](../../crates/fleet-agent/src/transport/mod.rs):
  `a_held_self_update_installs_after_the_reply_that_follows_the_last_outcome` (clause 3). The
  transport's step after a reply installs the held self-update and ends the run.
- The end-to-end test
  [`crates/fleet-agent/tests/self_update_e2e.rs`](../../crates/fleet-agent/tests/self_update_e2e.rs):
  `a_self_update_offered_with_a_supervisor_package_installs_after_it` (clauses 1, 3). A real Server
  offers a Supervisor's package and then the Client's own while the first installs. The Client's
  log shows the wait, the Supervisor's install, then the staged self-update.
