# CLT-self-update-one-lifecycle: The Client updates itself from a signed package of its Agent type, commits once the Server replied and its Supervisors run again, else rolls back, its state in one record

- **Status:** ⚪ superseded by CLT-leftovers-of-old-releases-dropped
- **Date:** 2026-12-10
- **Deciders:** Markus Brigl
- **Applies to:** crates/fleet-agent/src/packages/update/ (mod.rs and installer.rs) and the self-update record `self-update.json` in the state directory, the held self-update, the echo and the report of the Client Agent's package in crates/fleet-agent/src/engine.rs, the Client Agent in crates/fleet-agent/src/supervisor/ with agent.rs, agent/packages.rs and agent/remote_config.rs, the start of a run in crates/fleet-agent/src/service/runtime.rs, the `self_update`, `probation_deadline_secs` and `rollback_retry_secs` keys of `[packages]` and their checks in crates/fleet-agent/src/config/mod.rs, the refusal of a `[self_update]` section, the self-update flags of `service install`, the questionnaire's handling of the consent in crates/fleet-agent/src/config/init.rs, the MSI `SELFUPDATE` property, the startup notice on a missing `[packages] verification_key`, the audit entries that end a self-update, the Server's offer gate `packages_offer` in crates/fleet-server/src/fleet/delivery.rs and `aggregate_hash` in crates/fleet-server/src/packages.rs as far as they decide whether a set is offered again, and every document that tells an operator when a Client updates itself, what it reports, when it rolls back, and what the state directory holds about a self-update

## Context

The [specification](../SPECIFICATION.md) puts security before convenience (Strategy *Security
before convenience*, Q-1 *Secure by default*). No package is installed without a valid signature,
the Client's own included. The Server updates an agent's software, the Collector's and the
Client's own (G-10). The Client replaces its own binary in place, survives the service restart and
rolls back on failure (G-11).

Other ADRs decide the machinery around a self-update:

- the versioned side-by-side layout with its `current` pointer, the per-version `manifest.toml`
  and the restart-on-failure registration
  ([CLT-installed-service-capped-log §17](CLT-installed-service-capped-log.md),
  [CLT-accounts-network-and-sysusers §6](CLT-accounts-network-and-sysusers.md));
- the verified download and the archive handling of package delivery
  ([PKG-signed-packages-and-delivery §51](PKG-signed-packages-and-delivery.md) to
  [PKG-signed-packages-and-delivery §57](PKG-signed-packages-and-delivery.md));
- the per-Agent offer
  ([SRV-deployments-and-pinned-rollouts §7](SRV-deployments-and-pinned-rollouts.md));
- the apply grace that bounds a Supervisor's install and apply
  ([CLT-plugins-act-through-the-core](CLT-plugins-act-through-the-core.md)).

**Replacing the program that does the replacing** raises four problems.

- **Something on the wire has to represent the Client.** A Supervisor Agent cannot carry the
  Client's package beside its own. The Baseline knows *"normally only one top-level package, which
  implements the primary functionality of the Agent"*, and that one is the Managed Process's
  binary.
- **The health gate cannot be where package delivery puts it.** The Supervisor that outlives a
  Managed Process judges it. Here the process that installs the package has to exit for the install
  to take effect, so nothing is left to watch or roll back.
- **The restart cannot be self-issued.** `systemctl restart` on a unit from inside it waits on a
  job ordered against its own job, and deadlocks. A helper child inherits the unit's cgroup and dies
  with it under `KillMode=control-group`. Escaping that needs `systemd-run --scope`, which has no
  launchd or SCM equivalent.
- **The consent has to be both present and narrow.** A Client the fleet cannot update has to be
  patched by hand on every host, the work fleet management exists to end. But replacing the binary
  that manages every other binary on the host is the largest grant a Server holds. An offer meant
  for another program must never be written over the Client.

Three properties of the consent follow:

- **It is one decision.** A questionnaire that asked for the verification key and then whether the
  Server may update the Client would split it over two questions. A "yes" with no key updates
  nothing, and with a key a "yes" is what the default already says.
- **Only one package name can carry this Client:** the Agent type its Client Agent reports. A
  Server offers a package under the Agent type it is built for
  ([PKG-signed-packages-and-delivery §9](PKG-signed-packages-and-delivery.md)). Any other name
  points at another program's package or at none.
- **It belongs beside what it depends on.** The key that decides whether it takes effect sits in
  `[packages]`. A consent in a section of its own makes a reader join two sections.

Windows locks a running `.exe`. Side-by-side version directories make that moot on every platform,
because the new binary is never written over the old one. The OpenTelemetry `opampsupervisor`
updates the Collector and has no self-update section, so there is no upstream answer to copy.

**What the host runs while a self-update waits.** A rollout may offer the Client and a Managed
Process a package in the same round, or release a Configuration with a Client version. Each
download runs on its own. The Client's exit stops every Supervisor with it. An install or an apply
cut short by that exit leaves the Managed Process on whatever its files then hold. The Server then
hears no outcome for what it released, and G-1 asks that the loop closes. The Engine knows each
Agent's package status and remote configuration status, and the apply grace bounds both. A wait for
them ends.

A version on probation is unsettled too. A second offer that installed during a probation would
write its marker over the marker of the probation. Its previous version would be one that never
committed, and the first offer's outcome would be lost. The probation deadline bounds a probation,
so a wait for it ends too.

**What commits a version.** A version that connects but breaks the start of the Managed Processes
must not stay. So the commit needs the Server's reply and the Supervisors that ran before the
switch. A Supervisor that did not run before the switch does not count. A Managed Process that was
already broken thus cannot roll the Client back. The human chose that rule.

The attempt bound catches a version that crashes. It does not catch one that stays up and never
commits:

- a TLS or proxy regression in the new build;
- a configuration key the new version reads differently, so it dials the wrong endpoint;
- a build that hangs before its first exchange;
- a version whose Supervisors do not recover.

Such a run is never restarted, so no further attempt is counted. A deadline beside the bar rolls it
back. The previous version reached the Server before it installed the new one, so it is the better
bet. The human chose 30 minutes as the default and a key that changes it. The outcome names the
cause, so an operator looks for the fault in the right place.

A rollout that gates its waves on `Installed` must not pass a host that may still roll back. So a
version on probation reports its own package `Installing` until it commits.

**After a rollback.** The previous version echoes the offer's `all_packages_hash`, and the Server
then does not offer the set again. That guard against a loop of install and rollback also holds
after a rollback whose cause has passed, such as a Server outage longer than the deadline. The human
chose one more try after a configurable delay, then never again for that offer. The Server offers a
set only when the reported aggregate differs from the assigned one (`packages_offer`), and the
aggregate covers the Agent type and the package content (`aggregate_hash`). A rollout of the same
version therefore does not retry it sooner; a new version does.

An echo held only in memory is lost at the next restart. The Server would then offer the failed set
again, and every restart of the host would cost one more install and rollback. The echo therefore
outlasts a restart.

**Where the state lives.** The self-update's progress is a marker of the probation, an outcome the
Server is owed, a retry, and an echo. Kept in separate files, the order of their writes decides what
a crash leaves, and the reviews of the self-update path found several windows that order left open.
The human chose one record, written atomically through a temporary file and a rename.

A self-update from 0.8.8 can roll back to 0.8.8. Verified on the tag `version/0.8.8`: that version
writes and reads `update-marker.json` and `update-outcome.json`, and reads no record. Without a
file it reads, it starts as an ordinary run and echoes nothing, and the host loops. Clauses 25
and 35 close that.

## Decision

We will have the Client update itself in one lifecycle, from a signed offer to a commit or a
rollback, its state in one record.

The Client presents a Client Agent. That Agent takes only the package named after its own Agent
type, and only signed. The consent stands unless the operator withdraws it. The Client stages a new
version beside the running one. It proves the new binary before it commits to it. The service
manager performs the restart. A self-update waits for the Supervisors and for any probation. It
commits once the Server replied and its Supervisors run again. Otherwise it rolls back at a deadline
that names its cause. A rolled-back offer is retried once. A failure is echoed across restarts.

**The Client Agent and the consent**

1. **The Client always presents a Client Agent.**
   - The Client Agent exists *alongside* the Supervisor Agents, not only when there are none.
   - It has its own `instance_uid`, health and `service.version`. The version is the baked one
     ([OPS-cargo-decides-product-version §5](OPS-cargo-decides-product-version.md)).
   - Its Agent type is `supervisor`
     ([CLT-installed-service-capped-log §4](CLT-installed-service-capped-log.md)).

   A Client that supervises something is thus visible in its own fleet. Nobody has to ask which
   Client version a host runs.

2. **The consent is `[packages] self_update`, it stands by default, and the one package it admits
   is the Client's own Agent type.** The key sits beside `verification_key`, which decides whether
   it takes effect:

   ```toml
   [packages]
   self_update = true
   verification_key = "<hex-encoded Ed25519 public key>"
   ```

   - `self_update` defaults to `true`. `false` withdraws the consent.
   - An absent key is consent, and so is an absent `[packages]`.
   - **The package name is not configurable.** It is the Agent type compiled into the binary,
     `supervisor` (clause 1). The Client Agent reports this constant as `service.name`.
   - A Server therefore offers this Client's package under the name the Client reports. That name
     is the same in every variant build, whatever its product name. One published Package serves
     them all ([CLT-installed-service-capped-log §3](CLT-installed-service-capped-log.md)).
   - While the consent stands and `verification_key` is set, the Client Agent declares
     `AcceptsPackages` and `ReportsPackageStatuses`.
   - The Client Agent then **refuses any offered top-level package whose name is not its Agent
     type**. It reports `InstallFailed` with that reason and installs nothing.
   - With `self_update = false`, the Client Agent declares no package capability, and no offer can
     reach it. The Supervisor Agents still take theirs.
   - **With the consent standing but no verification key, the Client Agent declares no package
     capability either.** The Client says so at startup, naming the missing
     `[packages] verification_key`. The consent is kept and takes effect once the key is set.
   - The key alone thus decides whether a consenting Client updates itself.

   **A `[self_update]` section fails the load**, whatever it holds. The message names
   `[packages] self_update` as the key that replaces it. Ignoring the section would turn a written
   `enabled = false` into consent the moment a key is set. Honouring it would keep two spellings of
   one decision alive for good.

3. **Every install path can withdraw the consent, none asks for a name, and the answer is written
   into the configuration.**
   - `service install --no-self-update` withdraws it on the non-interactive `--endpoint` path
     ([SEC-bootstrap-certificates-and-enrolment §17](SEC-bootstrap-certificates-and-enrolment.md)).
   - **The interactive questionnaire asks nothing about the consent.** It writes the consent. The
     verification key it asks for just before decides whether the consent takes effect (clause 2).
   - The questionnaire accepts an empty key. The install then says that the Client installs no
     package, its own update included, until a key is set.
   - The MSI shows a checkbox, checked by default, on its endpoint dialog. The public property
     `SELFUPDATE` (default `1`) backs it.
   - `SELFUPDATE=0` or an empty value withdraws the consent. `msiexec /qn … SELFUPDATE=0` is how
     Intune or Group Policy declines.
   - Whatever path wrote it, the first configuration carries `[packages] self_update = true` or
     `= false`. The decision is thus visible and editable on the host.
   - No installer holds state of its own.

**The offer and the staged version**

4. **An offer is checked before anything is staged.**
   - The offered version is Server-controlled and names a directory. It must parse as a version.
   - The directory it derives must be a direct child of `versions/`.
   - **The Client refuses an offer older than the running version.** The Ed25519 signature covers
     the artifact's bytes and carries no ordering. An old release therefore stays validly signed
     forever. A compromised Server would use it to send a known-vulnerable build back.
   - An offer of the release already running is not a failure and installs nothing
     ([SRV-deployments-and-pinned-rollouts §18](SRV-deployments-and-pinned-rollouts.md)).
   - A Client that does not run from a versioned layout refuses the offer with a message naming
     `supervisor service install`. A `cargo run` build and a loose binary are such Clients.

5. **An install is a staged version, never an overwrite, of a signed artifact.**
   - The Client verifies the artifact like any other package. Its SHA-256 must equal the offered
     content hash.
   - **Its Ed25519 signature must verify against `[packages] verification_key`.**
   - An artifact offered without a signature, or whose signature does not verify, fails the install
     with `InstallFailed` naming the reason. Nothing is staged.
   - The Client unpacks the verified artifact as package delivery unpacks one
     ([PKG-signed-packages-and-delivery §53](PKG-signed-packages-and-delivery.md)), into
     `<layout root>/versions/supervisor-<MAJOR.MINOR.PATCH>-<hash>/`.
   - The Client makes the binary executable. `manifest.toml` records the version and the binary's
     SHA-256. This is the same layout `service install` produces.
   - The Client never touches the running binary.

6. **The new binary is proved before the pointer moves.**
   - The Client runs the staged binary as `supervisor self-check`. Only this program answers it,
     with `supervisor self-check ok version=<version>`.
   - The probe must exit successfully and print that line.
   - The line must report the offered release. The Client compares it without build metadata but
     with the pre-release. It thus never accepts a `-dev` build as the release it heads for
     ([OPS-cargo-decides-product-version §10](OPS-cargo-decides-product-version.md)).
   - A binary that cannot exec is the one failure no mechanism after the restart can catch. Wrong
     architecture, a truncated artifact and a missing loader are such failures.
   - A program that runs but answers differently is not this Client.
   - A failed probe fails the install. The previous version stays current and running.

**The wait before the switch**

7. **A Supervisor is installing** from the hand-over of a verified package to its adapter until the
   adapter reports the package's outcome.
   - While any Supervisor of the Client installs, the Engine holds a verified self-update.
   - A Supervisor that is retired installs nothing more.
   - A Supervisor whose adapter has ended installs nothing more, though it reported no outcome.
     Otherwise a held self-update would wait for the rest of the run.

8. **A Supervisor is applying** while its Agent's remote configuration status is `APPLYING`.
   - While any Supervisor applies a remote configuration, the Engine holds a verified self-update.
   - A retired Supervisor holds nothing.
   - A Supervisor whose adapter has ended holds nothing.

9. **A run is on probation** from the start that counts its attempt (clause 27) until its probation
   settles.
   - While the running version is on probation, the Engine holds a verified self-update.
   - The probation settles when the Client commits the version, or rolls it back at the deadline
     (clause 30).
   - An ordinary run, one that found no probation, holds nothing for a probation.

10. **A held self-update keeps its staged artifact and names its wait.**
    - The Client Agent stays `Installing`.
    - Its status names one wait, the first of these that holds:
      - `waiting for the probation of <version>`, the version the running Client reports;
      - `waiting for the install of <Supervisor>`, the `[[supervisor]]` block's name;
      - `waiting for the apply of <Supervisor>`, the `[[supervisor]]` block's name.
    - The status clears the wait when the self-update proceeds.

11. **The last install or apply outcome releases it.**
    - When the last installing Supervisor reports its outcome, the status stops naming that wait.
    - When the last applying Supervisor reports `APPLIED` or `FAILED`, the status stops naming that
      wait.
    - The Engine installs the held self-update after the next reply of the Server. Only after a
      reply may a staged self-update end the run. The outcome's report draws that reply.
    - A Supervisor's package that arrives while a self-update is held is handed over as usual. The
      self-update waits for it too.
    - A configuration that arrives while a self-update is held is applied as usual. The self-update
      waits for it too.

12. **The commit of a probation releases it.**
    - When the Client commits the version on probation, the status stops naming the probation.
    - The Engine installs the held self-update after the next reply of the Server, as clause 11
      decides.
    - An install or an apply that still runs keeps it held, as clauses 7 and 8 decide.

13. **A rollback installs nothing that was held.**
    - A probation that rolls back ends the run. The held self-update installs nothing, as clause 16
      decides.
    - The previous version reports the rollback. The Server offers the held version again as its
      rollout decides.

14. **A held self-update leaves the probation alone.**
    - While a version is on probation, the Engine must not write a marker or move `current` for
      another version.
    - The marker of the probation stays the one the Client commits or rolls back.

15. **A staged self-update takes no more Supervisor packages.**
    - Once a self-update has moved the `current` pointer, the Engine hands no package to a
      Supervisor.
    - It deletes the artifact and reports no outcome for it. The Server keeps offering the package,
      and the next version installs it.
    - This clause and clause 16 hold as written while a Supervisor applies and while a probation
      stands.

16. **A run that ends while a self-update is held installs nothing.**
    - The Engine deletes the staged artifact.
    - It reports no outcome. The Server offers the self-update again to the next run.

**The self-update record**

17. **The self-update record is one file.**
    - It is `self-update.json` in the state directory. It lies outside `versions/`, so it survives
      the switch.
    - Only the Client's account may read and write it, as every file of the Client in the state
      directory
      ([CLT-accounts-network-and-sysusers §21](CLT-accounts-network-and-sysusers.md)).
    - No other file holds the self-update's state. The Client writes no `update-marker.json`,
      `update-retry.json` or `update-echo.json`.
    - The Client writes `update-outcome.json` only as clause 35 says.

18. **Every write replaces the record whole and atomically.**
    - The Client writes the whole record to a new temporary file beside it.
    - It syncs the temporary file to disk.
    - It renames the temporary file over `self-update.json`.
    - It then syncs the state directory, where the platform allows it. On Windows NTFS journals
      the directory's entries, and no directory sync takes place.
    - A reader therefore finds the record as it was before a write or after it, never between.
    - When the record holds nothing, the Client removes the file. That removal is one step.
    - The Client must not edit the record in place.

19. **The record holds four parts.** Each part is absent while it holds nothing.
    - **`probation`** is the marker. It holds these fields:
      - the previous and the new version directory;
      - the version, the package hash and the offer's aggregate;
      - the attempts and the switch time;
      - the named Supervisors, the reply and the Supervisors down;
      - the cause of a rollback, the mark of the retry, and the trace.
    - **`outcome`** is the terminal status the Server is owed. It holds these fields:
      - the version, the package hash and the aggregate;
      - the error, whether it was a rollback, and whether the run was the retry;
      - the switch time.
    - **`retry`** is the retry a rollback earned. It holds the aggregate, the time of the rollback,
      and whether it is spent.
    - **`echo`** is the aggregate the Client Agent echoes after a failure.
    - A probation and an outcome never stand together.
    - Every accepted clause, of this record or another, that names the marker names the
      probation of this record.
    - A field added by a later version must be optional. A reader must ignore a field it does not
      know. A version rolled back to thus reads what a later version wrote.

20. **One write takes each step.** Each step below changes the record by exactly one write:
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

**The switch and the restart**

21. **A marker is written before the pointer moves.**
    - The marker is the probation of the self-update record (clause 19).
    - It records the previous version directory, the new one, the offered version, the offered
      package hash, an attempt counter and the install's trace
      ([CLT-agent-and-gateway-measures §27](CLT-agent-and-gateway-measures.md)).
    - It records the names of the Supervisors whose Agent reported healthy at the switch.
    - The Client then repoints `current`.
    - A crash between the two leaves a marker naming a switch that did not happen. The next start
      resolves it.

22. **The marker records the switch time.**
    - The installing run must write the time of the switch into the marker, in Unix seconds.
    - A run that finds a marker without that time must write the current time into it before it
      proceeds. That covers a marker that a version without this field wrote.

23. **The restart is the service manager's, triggered by a deliberate exit.**
    - Once `current` points at the new directory, the Client reports `Installing` and shuts down
      gracefully. It stops the Managed Processes and sends `agent_disconnect`.
    - It then exits with the distinguished code **10**.
    - No unit manipulates itself, and nothing has to survive the unit stopping.
    - Each manager must be told to restart on a non-zero exit:

    | | What makes the restart happen |
    |---|---|
    | Linux (systemd) | `Restart=on-failure` |
    | macOS (launchd) | `KeepAlive { SuccessfulExit = false }` |
    | Windows (SCM) | a `Restart` recovery action, **and** `fFailureActionsOnNonCrashFailures` set, **and** the run's exit code reported in the final `SERVICE_STOPPED` status as a service-specific code |

    On Windows all three are required:
    - the `sc.exe` backend of `service-manager` registers no recovery actions;
    - the SCM ignores a clean non-zero stop unless the non-crash flag is set;
    - a status of `Win32(0)` is a clean stop, whatever happened.

    The registration that sets them is
    [CLT-installed-service-capped-log §17](CLT-installed-service-capped-log.md)'s. **The Client
    must never crash on purpose to restart.** A crash throws away the graceful shutdown and the
    `agent_disconnect`. It also makes every self-update look like a fault.

**The start and the probation**

24. **A start reads the record once, before anything else runs.**
    - From that one read, the start resolves the probation, hands on the outcome, holds the retry
      and echoes the echo.
    - A start that finds a probation with a rollback cause ends the rollback. It does not decide
      the rollback again.

25. **A start reads the marker of 0.8.8 once.**
    - A start that finds `update-marker.json` reads it as the probation, whatever the record
      holds. The marker of 0.8.8 is the newer fact.
    - The start writes the record with that probation and its switch time. It then removes
      `update-marker.json`.
    - A crash between the two leaves both. The next start reads the marker again, as the same
      probation.
    - The probation keeps that it came from the marker of 0.8.8.
    - The Client reads no other file of an earlier version. `update-outcome.json`,
      `update-retry.json` and `update-echo.json` stay unread.

26. **An unreadable record counts as none.**
    - When the record does not parse, the Client logs a warning that names the file and the error.
    - It removes the file and starts as with no record.
    - A field the reader does not know is no parse error (clause 19).

27. **The new version commits itself, or the host rolls back.** Before anything else runs, a
    starting Client resolves the marker:
    - **No marker:** an ordinary start.
    - **A marker, and this process is not the version it names:** the update did not take effect,
      and the Client reports it failed. The Client judges by the version the binary reports *and*
      the directory it runs from. A pointer alone says what was pointed at, not what started.
    - **A marker, attempts above 3:** the Client repoints `current` at the recorded previous
      directory and exits with code 10. The manager brings the previous version back.
    - **Otherwise:** the Client counts the attempt, and the run proceeds on probation.
    - **The commit needs two facts.** The Server has replied, and every Supervisor the marker names
      reports healthy again.
    - A named Supervisor that has left the set no longer counts. A Supervisor the marker does not
      name never counts.
    - Once both facts hold, the Client removes the marker and owes `Installed`. The bar is "it
      reached the Server, and what ran before runs again", not "it survived a clock".
    - The probation deadline bounds the wait for the second fact (clauses 28 to 30).

    A configuration the new version cannot read is a failed attempt like any other. The Client
    resolves the marker before the error ends the run. It takes the state directory from
    `--state-dir`, else from the file's own `state_dir`, else the default. One attempt is too few,
    because a loaded host loses a start to unrelated causes. Many attempts would leave a fleet
    crash-looping for minutes.

28. **`[packages] probation_deadline_secs` sets the deadline.**
    - The default is 1 800 seconds.
    - The Client must refuse `0` when it loads its configuration.
    - The new version reads the key from its own configuration.

29. **A start past the deadline rolls back.** When a start finds the deadline passed, the Client
    must point `current` back and exit, as a start past its attempts does (clause 27).

30. **A run on probation that reaches the deadline rolls back.**
    - The run must watch the deadline from the switch the marker records.
    - When the deadline passes before a reply has committed the version, the run must point
      `current` back and end with the update's exit code.
    - A reply that arrives first commits the version as before, and the watch ends.

31. **An offer of the version on probation reports `Installing`.**
    - While a version is on probation, the Client Agent must not report its package `Installed`.
    - When the Server offers that same version, the Client Agent reports the package `Installing`,
      with the status `on probation until <time>`.
    - `<time>` is the probation deadline, in UTC, in RFC 3339 form.
    - The Client must not echo the offer's aggregate while the version is on probation.
    - The Client downloads and installs nothing for that offer.

**The outcome**

32. **The commit reports `Installed`.**
    - When the Client commits the version, the Client Agent reports the package `Installed`.
    - It then echoes the offer's aggregate, as clause 36 decides for a terminal status.
    - `Installed` therefore means that the version has met the commit's bar.

33. **The previous version reports why.**
    - The run on probation must record in the marker that a reply has come.
    - It must also record which named Supervisors were not healthy again when the deadline passed.
    - Without a recorded reply, the outcome reads `did not reach the Server within <n> s`.
    - With a recorded reply and a named Supervisor recorded down, the outcome reads
      `its Supervisors <names> were not healthy again within <n> s`. The names are comma-separated.
    - With a recorded reply and no named Supervisor recorded down, the outcome reads
      `did not reach the Server within <n> s`. The run that rolled back had no reply of its own.
    - The previous version reports the package as failed, as after a rollback for attempts.

34. **A rollback reports the failure as before.** The previous version reports the package failed
    and echoes the aggregate, as clause 38 decides.

35. **A rollback to 0.8.8 leaves the outcome 0.8.8 reads.**
    - This holds for a probation that came from the marker of 0.8.8.
    - Before `current` moves back, the Client writes `update-outcome.json` as 0.8.8 reads it. It
      names the version, the package hash, the aggregate, the cause, and that it was a rollback.
    - Once `current` has moved, the Client removes the record. 0.8.8 reads none of it.

36. **The outcome is reported after the restart, by whichever version runs.**
    - `Installing` is the last thing the installing process says.
    - The next process reports the terminal status, through the outcome of the self-update record.
      The write that hands it on drops it (clause 20).
    - Either way, the Client echoes the offered `all_packages_hash` once the status is terminal.
      That stops the Server from offering it again.
    - Package delivery follows the same rule. That rule keeps a refused or failed self-update from
      becoming a loop.

37. **The audit entry that ends a self-update is written once.**
    - The entries `self_update.committed`, `self_update.rolled_back` and `self_update.failed` name
      the switch time of the probation they end.
    - Before it appends one, the Client reads the last self-update entry of the audit record.
    - The Client must not append the entry when that last entry names the same event and switch
      time.
    - The process that moves `current` back appends `self_update.rolled_back`. A start that ends a
      rollback cut short appends it only past that check.

**The echo and the retry**

38. **The Client records the echo of a failure.**
    - When it reports a terminal failure of a self-update, the Client must set the echo of the
      self-update record (clause 19).
    - The echo names the offer's aggregate, hex-encoded.
    - The Client sets the echo before it reports, so a crash between the two leaves the echo in
      place.
    - The write that ends a probation in a failure sets the echo with the outcome (clause 20).
    - An installed outcome writes no echo. A committed version echoes as clause 36 decides and
      keeps no echo.

39. **Every start echoes it.**
    - A start that finds the echo must echo its aggregate from the Client Agent's first report.
    - This holds for every version from 0.8.9 on. 0.8.8 keeps no echo across a restart.

40. **`[packages] rollback_retry_secs` sets the delay of the retry.**
    - The default is 21 600 seconds, six hours.
    - `0` turns the retry off. The Client then writes no retry and echoes a rollback's aggregate
      for good.

41. **Only a rollback earns a retry.**
    - A retry follows an outcome with `rolled_back` set: past the attempts, or past the probation
      deadline.
    - A failed check, signature or probe earns none. Those fail the same way again.

42. **The Client records the retry.**
    - When it reports a rollback, the Client sets the retry of the self-update record (clause 19).
    - The retry names the offer's aggregate, the time of the rollback in Unix seconds, and whether
      the retry was spent.
    - The write that hands on the outcome of the rollback sets the retry (clause 20).
    - A start reads the record, so the delay holds across restarts.

43. **The marker records the retry.**
    - When the Client installs the offer whose aggregate a spent retry names, it must record in
      the marker that this run is the retry.
    - A rollback of that run must carry the mark into its outcome.
    - The previous version then writes no retry and echoes the aggregate for good.

44. **After the delay, the Client withdraws the echo once.**
    - When the delay has passed and the retry is not spent, the Client Agent stops reporting that
      aggregate. It reports the aggregate of the last offer it installed instead, or none.
    - The Client marks the retry spent before it reports.
    - The Client drops the recorded echo first. The write that marks the retry spent drops it.
    - An offer that then arrives is installed as any other.

45. **A second rollback is final.**
    - When the retried offer rolls back again, the Client echoes its aggregate for good. It writes
      the echo again.
    - It writes no new retry for that aggregate.
    - The marker decides it, as clause 43 says, whether or not the record still holds the retry.

46. **A marker without the mark is no retry.**
    - A marker without the mark reads as not a retry. A version without the mark writes such a
      marker.
    - Its rollback is final only when the retry of the self-update record names its aggregate.

47. **Another offer or a commit ends the retry and the echo.**
    - An offer of another aggregate to the Client Agent drops the retry and the echo from the
      record.
    - A committed self-update drops them too.

48. **A retry sooner needs a new version.**
    - The Server offers a set again only when the reported aggregate differs from the assigned
      one.
    - The aggregate covers the Agent type and the package content. A rollout of the same version
      yields the same aggregate, so the Server does not offer it past the echo.
    - An operator who wants a rolled-back version sooner than the delay must offer a new version.

**Out of scope:**

- rolling back on health after the update rather than on "did it come back";
- a Server-driven downgrade, which the Client refuses (clause 4) and the Server never offers
  ([SRV-deployments-and-pinned-rollouts §21](SRV-deployments-and-pinned-rollouts.md));
- a privileged updater helper for a low-privileged service account;
- closing the non-atomic Windows pointer switch, which needs a different Windows layout;
- holding a configuration while a self-update is held;
- a bound on a wait beyond the apply grace that bounds each install and apply, and beyond the
  probation deadline;
- the Client Agent's own configuration, which is its own file;
- coordinating installs across hosts;
- a deadline on a Supervisor's install;
- the number of attempts;
- a run on probation whose self-update is not armed, which takes no package;
- how the Server's rollout reads `Installing` and `Installed`, and which version it assigns;
- whether the Server offers the same version again after a failure, and what it does with a
  reported failure;
- more than one retry;
- a retry of a Supervisor's package;
- the packages of Supervisor Agents, whose echo the Engine keeps by its own rule;
- the audit record's own files, which
  [SEC-client-audit-record-chained](SEC-client-audit-record-chained.md) decides;
- the once-only writing of `self_update.staged` and `self_update.retried`;
- the files of a Supervisor's packages, such as `package-high-water.json`;
- the shape of the `SelfUpdater` port and of `installer::install`.

## Latitude

None.

## Alternatives considered

- **A separate watcher process, as Elastic Agent has** (the source of the marker). A watcher
  spawned from a systemd service dies with it under `KillMode=control-group`, and escaping the
  cgroup is Linux-only. "Prove before, count after" gets the same coverage from one process.
- **Overwrite the binary in place.** Windows locks a running `.exe`. The previous version on disk
  is what makes rollback a pointer move.
- **Leave self-update to the OS package manager.** A fleet that reaches its agents only through
  OpAMP then needs a second, per-platform channel to update the thing that speaks OpAMP.
- **Give the Client's package to a Supervisor Agent.** Its one top-level package is the Managed
  Process's binary, and a host's self-update would depend on it supervising something.
- **A dedicated package type or reserved name in the protocol.** The specification's Non-Goal
  *Forking or extending the protocol* rules it out. The name match is Client-side policy.
- **Self-update on the content hash alone.** The hash comes from the same Server that offers the
  package. A compromised Server would install a binary of its choosing on every consenting host.
  The signature binds the bytes to a key the operator keeps off the Server.
- **Consent with no name.** The first artifact meant for another program would be written over the
  Client, and that failure is not recoverable remotely.
- **A configurable package name, defaulting to the Agent type.** The only name that can
  legitimately carry this Client is its Agent type. The freedom can only misconfigure the
  narrowing.
- **The name from the product name.** Every variant build would need a Package of its own, where
  one serves them all. [CLT-installed-service-capped-log §3](CLT-installed-service-capped-log.md)
  keeps the product name off the Agent type for that reason.
- **The name from the running file's name.** Renaming or linking the binary would redirect the
  self-update to another package.
- **Ask for the consent in the questionnaire.** The question comes after the verification key, and
  its answer does nothing without one, so the operator answers one decision twice.
- **The consent in a `[self_update]` section of its own.** It names one decision whose effect
  hangs on a key in another section. Clause 2 refuses it.
- **Ignore a leftover `[self_update]` section with a notice, or honour its `enabled = false`.** The
  first updates a host that declined once a key is set. The second keeps a second spelling and its
  migration in the loader for good.
- **The questionnaire writes `self_update = false` when the key is left empty.** A key added later
  would then need a second edit, and the file would hold two answers that can disagree.
- **The key alone, with no withdrawal.** A host whose Client is updated through another channel
  needs a way to decline the self-update that does not cost it every other package.
- **The first reply alone commits.** It commits a version that breaks the Managed Processes.
  Clause 27 adds the Supervisors that ran before the switch.
- **Every configured Supervisor must run.** A Managed Process broken before the switch, for a
  reason of its own, would roll every Client update on that host back.
- **Roll back on health after the update.** It needs a definition of "degraded" that is not "it
  exited", a window to judge it over, and a guard against a fleet oscillating between two versions.
- **Committing a version that survives a time without a reply.** It commits exactly the version the
  deadline is about.
- **Ending a run on probation at the deadline as a failed attempt.** The rollback would come after
  three deadlines, an hour and a half at the default. A version that cannot connect does not
  connect on the next start either.
- **A fixed deadline without a key, or a deadline counted from each start.** The first rolls back
  every host of a site with long Server maintenance windows. The second lets a crashing version
  reset its own clock.
- **One cause text for every deadline rollback.** A version whose Supervisors did not recover would
  blame the Server, and the operator would look in the wrong place.
- **A third text for a reply in an earlier run.** The run that rolled back did not reach the Server,
  and its Supervisors were healthy, so the Server is still where to look.
- **Refusing a self-update while a Supervisor installs or applies.** The Client reports
  `InstallFailed`, and the operator has to re-offer it by hand. A wait that ends by itself costs
  nothing.
- **Holding Supervisor packages or configurations while a self-update is held.** It ends the
  self-update's wait sooner. They would then wait for a restart that may fail and roll back.
- **A lock file on the host shared by every install.** Only one process installs here, and the
  Engine already holds the facts in memory.
- **Letting the next run re-apply a configuration cut short.** The next run does not know an apply
  was cut short. The Server keeps waiting for an acknowledgement.
- **Letting a new install drop the old probation.** The new marker would name the version on
  probation as its previous version. A broken host could roll back to a version that never proved
  itself.
- **Reporting `Installed` on probation.** A rollout that gates its waves on `Installed` advances
  past a host that may still roll back.
- **Refusing an offer on probation with a failure.** The echo of the failure stops the Server from
  offering it again, so the hotfix never arrives without an operator.
- **Retrying with a growing delay, without a bound.** It heals a longer outage, but a broken build
  lands on every host again and again.
- **Retrying only when the Server sends a new aggregate.** Every rollback after an outage then
  needs an operator, and the deadline makes such rollbacks a normal event.
- **Replaying the stored offer in the Client.** The Client would install bytes the Server may no
  longer want. Withdrawing the echo lets the Server decide.
- **A re-offer of the same version by a rollout id in the aggregate.** It changes the aggregate of
  every Agent type and the Server's gate. Every rollout act would re-offer a set to Agents that echo
  it.
- **Keeping the retry or the echo apart from the probation.** A retry fact that ends apart from the
  run it describes let a retried offer earn a second retry. The marker lives exactly as long as
  the run.
- **Letting the Server stop offering after a reported failure.** It changes the rollout's state
  machine for every Agent type, and a Server restart or a lost report reopens the loop.
- **Keeping the outcome after it is reported.** The next process would report the same outcome on
  every start.
- **Separate files for the marker, the outcome, the retry and the echo, with one order of writes
  that a fault-injection test pins.** Each new field adds an order to keep. A window between two
  files stays open wherever no order helps. A test pins only the orders someone thought of.
- **Growing `update-marker.json` into the record.** A 0.8.8 rolled back to would read the record as
  its marker and fail to parse it. A new name keeps the two forms apart.
- **Refusing to start on an unreadable record, or keeping it aside for the operator.** The first
  stops the Client until an operator on the host starts it. No program reads a kept file, and
  nobody removes it.
- **Migrating `update-outcome.json` of 0.8.8 as well.** 0.8.8 removes it at the start that reports
  it, so it outlives a start only after a crash. The human asked for the marker alone.
- **Appending the audit entry after the record's write, or flagging it in the record.** The first
  loses the entry on a crash in between. The second still doubles or loses it, since the two are
  separate files.
- **An embedded database for the state.** It brings a dependency and a file format for a few
  hundred bytes that change a handful of times per update.

## Sources / Prior art

- [Elastic Agent upgrade
  documentation](https://github.com/elastic/elastic-agent/blob/main/docs/upgrades.md)
  — the update marker, the watcher and the symlink flip.
- [OpAMP Supervisor
  specification](https://github.com/open-telemetry/opentelemetry-collector-contrib/blob/main/cmd/opampsupervisor/specification/README.md)
  — Collector executable updates, no self-update section, no consent switch.
- [OpAMP specification
  `v0.19.0`](https://github.com/open-telemetry/opamp-spec/blob/v0.19.0/specification.md)
  — one top-level package per Agent; `PackageAvailable` as an upgrade or downgrade offer;
  `PackageStatus` with `Installing`; `RemoteConfigStatus` with `APPLYING`;
  `PackageStatuses.server_provided_all_packages_hash`.
- [systemd-devel on self-restart
  deadlocks](https://lists.freedesktop.org/archives/systemd-devel/2015-February/027966.html).
- [Microsoft: replacing an in-use
  file](https://learn.microsoft.com/en-us/sysinternals/downloads/pendmoves).
-
  [`SERVICE_FAILURE_ACTIONS_FLAG`](https://learn.microsoft.com/en-us/windows/win32/api/winsvc/ns-winsvc-service_failure_actions_flag)
  — failure actions on a non-zero `SERVICE_STOPPED` only with `fFailureActionsOnNonCrashFailures`,
  false by default; and
  [Elastic Agent shipping without it](https://discuss.elastic.co/t/elastic-agent-service-installed-on-windows-without-noncrash-failure-flag/374043).
- [`launchd.plist(5)`](https://www.manpagez.com/man/5/launchd.plist/) — `KeepAlive` with
  `SuccessfulExit = false`.
- [`windows-service`
  crate](https://docs.rs/windows-service/0.8.0/windows_service/service/struct.Service.html)
  — `update_failure_actions`, `set_failure_actions_on_non_crash_failures`.
- `service-manager` 0.11, `src/sc.rs`, read directly: the Windows `install` only logs a warning
  about the restart policy and configures no failure actions.
- Kubernetes Deployment, `progressDeadlineSeconds`: a rollout that makes no progress within the
  deadline is marked failed:
  <https://kubernetes.io/docs/concepts/workloads/controllers/deployment/#progress-deadline-seconds>.
- Android A/B system updates mark a slot successful only after boot completes, and fall back
  otherwise: <https://source.android.com/docs/core/ota/ab>.
- systemd, `StartLimitIntervalSec=` and `StartLimitBurst=`: a bounded number of tries in a window.
- `packages_offer` in `crates/fleet-server/src/fleet/delivery.rs` and `aggregate_hash` in
  `crates/fleet-server/src/packages.rs`, read for the gate of a second offer.
- `crates/fleet-util/src/nofollow.rs`, read: `HeldDir::write` writes a temporary file, syncs it
  and renames it over the name; `HeldDir::sync` syncs the directory on Unix and does nothing on
  Windows.
- The tag `version/0.8.8`, `crates/fleet-agent/src/packages/update/installer.rs`: the marker and the
  outcome that version writes and reads.
- POSIX `rename()`, which replaces the target in one step for a reader of the directory. Recalled,
  not read again for this record.
- The review of the self-update path on the branch `feat/client-bounds` and the review of its
  fixes, which traced the windows between the files, the marker overwritten by a second offer, and
  the early `Installed`.

## Consequences

- Positive: the fleet patches its own agent, and the Client is visible in its own fleet (version,
  health, connection) on every host. The verification key answers the consent once, and the answer
  stays visible.
- Positive: the narrowing cannot be misconfigured. The package a Server offers this Client is the
  Agent type the fleet view shows for it.
- Positive: a compromised Server cannot install a binary of its own making over the Client. It can
  offer only what the holder of the signing key has signed.
- Positive: a rollout may offer the Client, its Managed Processes and their Configurations in one
  round, and a new Client version at any time. No install or apply is cut short by the restart, and
  a version on probation settles before the next one installs.
- Positive: `Installed` for the Client's own package means the version passed the commit's bar.
- Positive: a Client release that starts but cannot reach the Server, or breaks its Supervisors,
  undoes itself on every host within the deadline, and the outcome names the cause.
- Positive: a rollout cut short by a Server outage completes by itself on each host, once. A failed
  self-update stays failed across restarts until the Server offers something else or the retry
  withdraws it.
- Positive: a crash leaves the record before or after one step, and each step is whole. An operator
  finds the self-update's state in one file.
- Negative / trade-offs: an operator who wants to decline the self-update interactively edits the
  file after the install. The questionnaire offers no "no".
- Negative / trade-offs: **a configuration that carries a `[self_update]` section fails to load.**
  A host that receives a release by self-update with such a file counts failed attempts and rolls
  back (clause 27), and the Server sees the update fail. Each such file needs the section replaced
  by hand. A host upgraded through its OS package manager does not start until then.
- Negative / trade-offs: **a reduced build cannot be kept apart by package name.** A build that
  leaves kinds out carries the same Agent type as the full one, so the two cannot both be published
  at one version. Such hosts withdraw the consent and are updated through their own channel.
- Negative / trade-offs: every Client is an extra Agent, not opt-in. Fleet counts and anything
  aimed at "every Agent" grow by one row per host.
- Negative / trade-offs: an operator who never chose is in the larger position. The package name,
  the signature and the explicit act that releases a package
  ([SRV-deployments-and-pinned-rollouts §9](SRV-deployments-and-pinned-rollouts.md)) bound it. But
  a compromised Server can roll a consenting host forward to any signed release.
- Negative / trade-offs: a host with the consent but no verification key does not update itself
  until the key is set. The startup notice is the only sign of it on the host.
- Negative / trade-offs: between `Installing` and the new version connecting, a Client that never
  comes back looks like a host that went down. The attempt bound trades a crash loop against a
  premature rollback of a version slow to start.
- Negative / trade-offs: **the pointer switch is atomic on Unix and not on Windows.** A junction
  cannot be renamed over `current`; the Client removes and recreates it. The still-running process
  recovers from a failed recreate. A process killed inside that window of milliseconds leaves a
  service with no program to start. Accepted and named.
- Negative / trade-offs: a self-update can wait as long as the slowest Supervisor's apply grace, or
  the whole probation deadline, 30 minutes by default. A Supervisor package dropped under clause 15
  is downloaded twice.
- Negative / trade-offs: without an echo on probation, the Server's gate repeats its offer until the
  commit. The Client answers each one with the same status and downloads nothing.
- Negative / trade-offs: a Server outage longer than the deadline, during a rollout, rolls the
  updated hosts back. The retry offers the version once more after its delay; sooner takes a new
  version. A build that fails only sometimes gets a second chance on every host.
- Negative / trade-offs: the deadline and the delay use the wall clock across restarts, so a large
  clock step on the host moves them.
- Negative / trade-offs: every step rewrites the whole record, with two syncs. A record that does
  not parse ends a probation without a word to the Server; the warning in the log is the only sign.
- Negative / trade-offs: clauses 25 and 35 keep a path for 0.8.8 in the code until no host updates
  from it. A crash after a rollback to 0.8.8 and before the record's removal leaves a record 0.8.8
  ignores, and a later version reports that rollback once more.
- Negative / trade-offs: a host that ran a build of 0.8.9 before its release keeps a stray
  `update-retry.json` or `update-echo.json`. Nothing reads or removes it.
- Follow-ups: whether a Supervisor Agent's failed package has the same gap after a restart; removing
  clauses 25 and 35 once 0.8.8 is no longer a source of a self-update.

## Enforcement

The tests carry `Verifies: CLT-self-update-one-lifecycle`.

- The Client Agent and the consent (clauses 1 to 3):
  - `self_update_consent_stands_by_default_and_is_narrowed_to_the_agent_type` and
    `a_self_update_section_fails_the_load_naming_the_packages_key`
    ([`config/mod.rs`](../../crates/fleet-agent/src/config/mod.rs));
  - `the_self_agent_refuses_a_package_not_named_after_its_agent_type`
    ([`supervisor/agent.rs`](../../crates/fleet-agent/src/supervisor/agent.rs));
  - `without_a_verification_key_no_agent_takes_packages`
    ([`supervisor/mod.rs`](../../crates/fleet-agent/src/supervisor/mod.rs));
  - `install_carries_the_self_update_answer_without_a_terminal`
    ([`cli.rs`](../../crates/fleet-agent/src/cli.rs));
  - `declined_sections_are_absent_rather_than_empty_and_the_consent_is_always_written` and
    `an_installer_can_withhold_the_self_update_consent`
    ([`config/init.rs`](../../crates/fleet-agent/src/config/init.rs));
  - `the_self_update_answer_rides_both_register_actions` and
    `the_withdrawal_condition_reads_both_spellings_of_off`
    ([`tests/msi_exe_command.rs`](../../crates/fleet-agent/tests/msi_exe_command.rs)).
- The offer, the signature and the probe (clauses 4 to 6):
  - `install_refuses_a_downgrade`, `install_refuses_a_version_that_would_escape_the_layout`, the
    `the_probe_refuses_*` tests and `the_probe_ignores_the_commit_a_build_came_from`
    ([`update/installer.rs`](../../crates/fleet-agent/src/packages/update/installer.rs));
  - `signature_policy_is_enforced` ([`packages/mod.rs`](../../crates/fleet-agent/src/packages/mod.rs));
  - `an_unsigned_offer_or_an_unkeyed_client_fetches_nothing`
    ([`tests/packages_download.rs`](../../crates/fleet-agent/tests/packages_download.rs));
  - `a_set_at_the_running_version_reaches_nobody` and
    `a_self_update_whose_signature_does_not_verify_is_refused_and_the_client_keeps_running`
    ([`tests/self_update_e2e.rs`](../../crates/fleet-agent/tests/self_update_e2e.rs)).
- The wait before the switch (clauses 7 to 16), in
  [`engine.rs`](../../crates/fleet-agent/src/engine.rs):
  - `a_self_update_waits_for_an_installing_supervisor_and_names_it` (clauses 7, 10);
  - `a_supervisor_whose_adapter_ended_holds_no_self_update` (clause 7);
  - `a_self_update_waits_for_an_applying_supervisor_and_names_it` (clauses 8, 10);
  - `a_supervisor_whose_adapter_ended_holds_no_self_update_while_applying` (clause 8);
  - `a_self_update_offered_on_probation_waits_and_names_it` (clauses 9, 10);
  - `an_ordinary_run_holds_no_self_update_for_a_probation` (clause 9);
  - `an_install_is_named_before_an_apply` and `a_probation_is_named_before_an_install_or_an_apply`
    (clause 10);
  - `the_last_supervisor_outcome_releases_a_held_self_update` and
    `the_last_apply_outcome_releases_a_held_self_update` (clause 11);
  - `the_commit_of_a_probation_releases_a_held_self_update` (clause 12);
  - `a_probation_that_rolls_back_installs_no_held_self_update` (clause 13);
  - `a_self_update_held_on_probation_leaves_the_marker_alone` (clause 14);
  - `a_staged_self_update_hands_no_package_to_a_supervisor` (clause 15);
  - `a_run_ending_with_a_held_self_update_installs_nothing` (clause 16).
- The release after a reply (clause 11):
  `a_held_self_update_installs_after_the_reply_that_follows_the_last_outcome` in
  [`connection/transport.rs`](../../crates/fleet-agent/src/connection/transport.rs).
- The record (clauses 17 to 20, 24 to 26, 35, 37). Each test of a former crash window writes the
  record as one step leaves it and calls `on_start_as`, the start's seam. The tests live in
  [`update/installer.rs`](../../crates/fleet-agent/src/packages/update/installer.rs):
  - `the_self_update_record_is_owner_only` (clause 17);
  - `a_write_cut_short_before_the_rename_leaves_the_record_as_it_was` (clause 18);
  - `the_end_of_a_probation_leaves_its_outcome_and_no_probation` (clauses 19, 20): one write ends a
    probation, for a commit, a rollback, and a version that did not take over;
  - `a_marker_left_beside_its_outcome_is_reported_once` (clauses 20, 36): the hand-over drops the
    outcome, so a later start is ordinary;
  - `an_install_over_a_standing_probation_writes_nothing` (clauses 14, 20);
  - `the_switch_drops_an_outcome_left_from_an_earlier_update` (clause 20);
  - `a_failure_sets_its_echo_in_the_write_that_ends_the_probation` (clauses 20, 38);
  - `the_hand_over_of_a_rollback_sets_its_retry_in_the_same_write` (clauses 20, 42);
  - `spending_the_retry_drops_the_echo_in_the_same_write` (clauses 20, 44);
  - `a_commit_whose_write_fails_is_written_again_by_the_run` (clause 20);
  - `a_rollback_cut_short_after_the_pointer_moved_still_reports_its_cause` (clauses 24, 33, 41);
  - `a_start_reads_the_marker_of_0_8_8_once` and
    `a_marker_of_0_8_8_beside_a_record_is_read_again` (clause 25);
  - `an_unreadable_record_is_removed_and_the_start_is_ordinary` and
    `a_record_that_cannot_be_read_is_not_written_over` (clause 26);
  - `a_record_with_a_field_it_does_not_know_still_reads` (clauses 19, 26);
  - `a_rollback_of_a_probation_from_0_8_8_leaves_the_outcome_0_8_8_reads` (clause 35);
  - `a_rollback_cut_short_after_its_audit_entry_writes_no_second_one` and
    `a_commit_cut_short_after_its_audit_entry_writes_no_second_one` (clause 37).
- The switch, the restart and the commit (clauses 21 to 23, 27):
  - `the_marker_names_the_supervisors_healthy_at_the_switch`,
    `taking_over_needs_the_binary_to_be_the_version_the_marker_names`,
    `the_old_version_finding_a_marker_reports_the_update_as_failed`,
    `a_new_version_that_does_not_stay_up_is_rolled_back`,
    `committing_replaces_the_marker_with_an_installed_outcome` and
    `a_marker_without_a_switch_time_gets_one_on_start` (clause 22)
    ([`update/installer.rs`](../../crates/fleet-agent/src/packages/update/installer.rs));
  - `a_reply_alone_does_not_commit_while_a_named_supervisor_is_down`,
    `the_commit_follows_once_every_named_supervisor_is_healthy` and
    `a_supervisor_not_named_in_the_marker_never_holds_the_commit`
    ([`engine.rs`](../../crates/fleet-agent/src/engine.rs));
  - `an_unreadable_configuration_resolves_the_update_in_flight` and
    `a_start_that_fails_before_probation_resolves_the_update_in_flight`
    ([`service/runtime.rs`](../../crates/fleet-agent/src/service/runtime.rs));
  - `a_panic_on_probation_counts_as_a_failed_attempt`
    ([`tests/panic_hook.rs`](../../crates/fleet-agent/tests/panic_hook.rs));
  - `the_client_installs_a_version_of_itself_and_reports_it_installed`,
    `managed_processes_stop_cleanly_on_the_self_update_restart` and
    `a_new_version_that_does_not_stay_up_is_rolled_back_and_reported_failed` (also clauses 17,
    20) ([`tests/self_update_e2e.rs`](../../crates/fleet-agent/tests/self_update_e2e.rs));
  - the real service manager's restart (clause 23):
    `the_installed_service_starts_comes_back_from_a_crash_and_stays_down_after_a_stop` and
    `the_installed_service_updates_itself_in_place_and_rolls_back_a_version_that_does_not_stay_up`
    in [`tests/service_smoke.rs`](../../crates/fleet-agent/tests/service_smoke.rs). They run weekly
    on Windows via [`service-smoke.yml`](../../.github/workflows/service-smoke.yml).
- The deadline and its cause (clauses 28 to 30, 33):
  - `a_probation_deadline_of_zero_is_refused` (clause 28)
    ([`config/mod.rs`](../../crates/fleet-agent/src/config/mod.rs));
  - `a_start_past_the_deadline_points_current_back` (clause 29),
    `the_watch_passes_when_the_deadline_runs_out` (clause 30) under a paused clock,
    `the_outcome_of_a_deadline_rollback_names_the_deadline`,
    `a_deadline_rollback_after_a_reply_names_the_supervisors`,
    `a_deadline_rollback_after_a_reply_with_no_supervisor_down_names_the_server` and
    `a_rollback_cut_short_before_the_pointer_moved_is_done_again` (clause 33)
    ([`update/installer.rs`](../../crates/fleet-agent/src/packages/update/installer.rs));
  - `the_marker_records_the_reply_and_the_supervisors_down_until_the_deadline` (clause 33),
    `a_run_on_probation_without_a_reply_rolls_back_at_the_deadline` and
    `a_reply_before_the_deadline_commits_and_ends_the_watch` (clause 30)
    ([`update/mod.rs`](../../crates/fleet-agent/src/packages/update/mod.rs));
  - `the_marker_records_the_named_supervisors_still_down_after_a_reply` and
    `a_graceful_stop_on_probation_neither_commits_nor_records` (clause 33)
    ([`engine.rs`](../../crates/fleet-agent/src/engine.rs));
  - `a_new_version_that_never_reaches_the_server_rolls_back_at_its_deadline` (clauses 30, 33)
    ([`tests/self_update_e2e.rs`](../../crates/fleet-agent/tests/self_update_e2e.rs)).
- The report on probation and the outcome (clauses 31, 32, 34, 36):
  - `an_offer_of_the_version_on_probation_reports_installing_until_its_deadline`,
    `an_offer_of_the_version_on_probation_echoes_nothing_and_downloads_nothing` and
    `an_offer_of_the_version_on_probation_drops_a_held_self_update` (clause 31),
    `the_commit_reports_installed_and_echoes_the_offers_aggregate` (clause 32) and
    `an_offer_on_probation_that_rolls_back_is_never_installed_or_echoed` (clauses 31, 34)
    ([`engine.rs`](../../crates/fleet-agent/src/engine.rs));
  - `the_deadline_of_a_probation_is_its_switch_plus_the_deadline_in_utc` (clause 31) and
    `a_rollback_after_an_offer_on_probation_reports_the_failure_and_its_echo` (clause 34)
    ([`update/installer.rs`](../../crates/fleet-agent/src/packages/update/installer.rs));
  - `an_outcome_of_an_earlier_process_echoes_the_offer_it_was_made_on` (clause 36)
    ([`supervisor/agent.rs`](../../crates/fleet-agent/src/supervisor/agent.rs));
  - `a_version_offered_on_probation_installs_after_the_commit` (clauses 10, 12) and
    `a_version_offered_again_on_probation_reports_installing_until_the_commit` (clauses 31, 32)
    ([`tests/self_update_e2e.rs`](../../crates/fleet-agent/tests/self_update_e2e.rs)). The
    Server's view does not show the echo. The Engine's tests decide that nothing is echoed until
    the commit.
- The echo and the retry (clauses 38 to 48):
  - `a_failed_self_update_writes_its_echo_before_it_reports` (clause 38),
    `a_rollback_writes_a_retry_and_a_failed_probe_does_not` (clauses 41, 42),
    `an_install_of_a_spent_retrys_offer_marks_the_marker_as_the_retry` (clause 43),
    `a_second_rollback_of_the_same_offer_writes_no_retry` (clauses 45, 46),
    `a_rollback_of_the_retry_is_final_though_its_retry_file_is_gone` (clauses 43, 45) and
    `a_marker_without_the_mark_reads_as_not_a_retry` (clause 46)
    ([`update/installer.rs`](../../crates/fleet-agent/src/packages/update/installer.rs));
  - `a_start_with_a_recorded_echo_echoes_it_in_the_first_report` (clause 39),
    `a_start_with_an_unspent_retry_echoes_its_aggregate` (clause 42),
    `the_echo_is_withdrawn_once_after_the_delay` (clause 44) under a paused clock,
    `the_retry_removes_the_recorded_echo_before_it_withdraws_it` (clause 44),
    `an_offer_of_another_aggregate_removes_the_retry` and
    `an_offer_of_another_aggregate_removes_the_recorded_echo` (clause 47)
    ([`engine.rs`](../../crates/fleet-agent/src/engine.rs));
  - `the_client_echoes_the_recorded_failure_from_its_first_report` (clause 39)
    ([`tests/runtime_wiring.rs`](../../crates/fleet-agent/tests/runtime_wiring.rs));
  - `a_rollback_retry_of_zero_turns_the_retry_off` (clause 40)
    ([`config/mod.rs`](../../crates/fleet-agent/src/config/mod.rs));
  - `a_withdrawn_echo_is_offered_the_set_again` (clause 44),
    `the_same_version_assigned_again_is_not_offered_past_its_echo` and
    `a_new_version_is_offered_past_the_echo_of_a_rolled_back_one` (clause 48)
    ([`crates/fleet-server/tests/packages.rs`](../../crates/fleet-server/tests/packages.rs)).

**Not mechanically decidable:** these rest on a timing window, a log line, a terminal or a power
cut that no test reaches.

- No test can hit the window of the non-atomic Windows pointer switch on purpose.
- The Client names the missing `[packages] verification_key` at startup (clause 2). That is a log
  line in [`service/runtime.rs`](../../crates/fleet-agent/src/service/runtime.rs) that no test
  reads.
- The questionnaire asks nothing about the consent (clause 3). That is a review question on `ask`
  in [`config/init.rs`](../../crates/fleet-agent/src/config/init.rs). `ask` reads a terminal that
  `cargo test` does not have.
- No test can cut power between the rename and the directory sync (clause 18). The review checks
  that every write of the record goes through `HeldDir::write` and `HeldDir::sync` of
  [`crates/fleet-util/src/nofollow.rs`](../../crates/fleet-util/src/nofollow.rs).
