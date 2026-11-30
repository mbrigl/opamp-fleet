# Spec: Client bounds — waits, overload, probation, applies, panics, core dumps, certificates

## Problem

An operator who runs the Client unattended at scale meets seven ways in which one fault holds a host
or a site without bound, or without a sign:

- A Server or Gateway that names a long wait, by `Retry-After` or by the `retry_info` of an
  `Unavailable`, keeps a Client away for as long as it names. A misconfigured value of days keeps a
  host out of the fleet for days.
- A Gateway accepts any number of downstream connections. A runaway peer behind it can exhaust its
  descriptors and memory, and every host behind that Gateway loses the fleet.
- A Gateway hands a Server message to a downstream peer and waits while that peer's queue is full.
  The upstream connection carries many Agents, so one slow peer stalls the messages of all of them.
- A new Client version that starts but never reaches the Server stays on probation for ever. It is
  neither committed nor rolled back, and the host stays on a version that cannot connect.
- A self-update ends the run while a Supervisor is applying a configuration. The apply is cut short,
  and the Managed Process restarts on whatever its files then hold.
- A panic in one task of the Client can end that task alone. The Client then runs on with a part
  missing, and nothing tells the operator.
- The Client's main process holds its private key, the archive key and offered tokens, and can be
  dumped or traced by any process of its account, a Managed Process included.
- When the Client cannot renew its certificate, nothing warns before the certificate expires. The
  host then falls out of the fleet without a sign.
- A new version that connects but breaks the Managed Processes is committed on the first reply,
  and stays.
- The log is bounded by days, not by size. A Client in an error loop can fill its disk.
- On Windows each step of an install or a self-update opens the layout root anew. Between two
  steps a process of the account can swap the root for a junction.
- A local edit of the Supervisor blocks drifts silently: the Client reports the Server's set as
  applied, and the Server never sends it again.
- A large download over a link that drops starts from the first byte on every attempt.
- The Client's private key in the `opamp` crate's identity stays readable in freed memory.
- A rollback after a Server outage is final. The operator offers the version again, host by host.
- A panic shows only in the host's log. In the fleet view the Client looks reconnected.
- The Client's unit may start before the network is up, and the packages declare no account to
  `systemd-sysusers`.
- On Windows the command line on `Path`, if any, is not the binary the service runs.
- A swapped page can hold the Client's long-lived secrets on disk.
- Only the log tells of the Client's security decisions, and nothing shows an edit of it.
- A Gateway's package cache fills without a sign until artifacts stop fitting.
- A Client's log level changes only on the host, with a restart.
- Windows has no one-line checked install without winget, and an archive install has no clean
  removal.

## Solution

- Every wait a Server or Gateway names is capped, so a Client comes back within a bounded time.
- A Gateway refuses connections past a configurable number, and ends the connection of a downstream
  peer that cannot keep up instead of waiting for it.
- A new version on probation that has not reached the Server within a configurable deadline rolls
  back to the previous version.
- A self-update waits while a Supervisor applies a configuration, as it waits for an install.
- A panic is logged with its place and ends the Client, which the service manager restarts.
- The Client's main process is kept out of core dumps and out of reach of other processes of its
  account.
- The Client warns before its certificate expires, and measures how long it has left.
- A new version commits once the Server has replied and the Supervisors that ran before run again.
- The log is capped per file and in total, beside the days it keeps.
- On Windows the layout root is held from the first write to the last.
- A local edit of the Supervisor blocks is logged at start, and the Server's set returns once the
  Server answers.
- A broken download resumes by range within its attempt.
- The key of the `opamp` identity is wiped on drop.
- A rolled-back self-update is offered once more after a delay.
- The run after a panic reports it in the fleet view and counts it.
- The Client's unit waits for the network; the packages declare the account to `systemd-sysusers`.
- On Windows the machine `Path` names the Client through `current`.
- The Client locks the pages of its long-lived secrets against swap.
- The Client keeps a hash-chained record of its security decisions, which a subcommand checks.
- A Gateway reports how full its package cache is.
- The Server raises a Client's log level for a bounded time.
- `install.ps1` installs a checked `.msi`; `service uninstall --purge` removes an install for good.

## Existing behaviour

- Reconnect delays:
  [SEC-tls13-bounded-input-capped-waits §4](../../adr/SEC-tls13-bounded-input-capped-waits.md)
  decides the jitter and the
  backoff, and that a named wait is honoured as named. The backoff stays; only the named wait
  gets a cap. The tests of the opamp crate's backoff and WebSocket driver pin it.
- Gateway: CLT-modes-and-gateway decides the downstream endpoint, `max_carried_agents` per
  connection, the pool and the routing by `instance_uid`. All of it stays. The Gateway's own tests
  and the package-cache suite pin it. A peer whose connection ends reconnects and sends a full
  status report, as today.
- Self-update: CLT-self-update-commits-with-supervisors decides staging, the attempt bound and the
  commit; CLT-self-update-waits-for-installs decides the wait for an install. Both stay.
  The Engine's unit tests and the self-update end-to-end test pin them.
- Panics: the release profile keeps unwinding; no hook is set today.
- Core dumps:
  [CLT-accounts-network-and-sysusers §19](../../adr/CLT-accounts-network-and-sysusers.md)
  marks the second service not dumpable. It stays.
- Certificate renewal:
  [SEC-admission-by-client-certificate §10](../../adr/SEC-admission-by-client-certificate.md)
  decides renewal at two thirds
  of the validity. It stays. The own measures of CLT-agent-reports-and-measures and
  CLT-gateway-and-download-measures stay; a new one joins them.
- Migration: none. Every new key has a default, and no stored format changes.

## Goals served

- G-2 — the Server knows the fleet's state: a local edit of the set no longer hides.
- G-11 — the Client runs and updates itself as an OS service: a probation that ends, a self-update
  that waits for an apply, a panic that restarts.
- G-15 — a Gateway scales connections: it stays up under a runaway or slow peer.
- G-17 — the connection is secured: a certificate's end is seen before it cuts the host off.
- Q-1 — secure by default: secrets stay out of core dumps and out of swap.
- G-2, again: a panic, a cache filling up and the Client's own decisions become visible.
- Q-2 — untrusted input is bounded: a named wait and a downstream's backlog are bounded.

## User stories

1. As an operator, I want a Client to come back within a bounded time whatever wait a Server names,
   so that a misconfigured value cannot keep hosts out for days.
2. As an operator, I want a Gateway to refuse connections past a number I set, so that a runaway
   peer cannot take the site down.
3. As an operator, I want one slow Agent behind a Gateway not to stall the others, so that a rollout
   reaches the rest of the site.
4. As an operator, I want a new Client version that cannot reach the Server to roll back by itself,
   so that a broken release does not strand hosts.
5. As an operator, I want a self-update never to cut a configuration apply short, so that a rollout
   of both leaves no Managed Process half-configured.
6. As an operator, I want a Client that hit a bug to restart and say why in its log, so that it does
   not run on half-dead.
7. As a security officer, I want the Client's keys to stay out of core dumps and out of reach of
   Managed Processes, so that a crash or a compromised agent does not leak them.
8. As an operator, I want a warning and a metric before a Client's certificate expires, so that I
   repair renewal before the host falls out.
9. As an operator, I want a Client release that breaks my agents to roll back by itself, so that a
   bad release cannot take a site's telemetry down.
10. As an operator, I want the Client's log to stay within a size, so that a failing Client cannot
    fill the disk.
11. As a security officer, I want an install on Windows to write only into the root it checked, so
    that another program of the account cannot redirect it.
12. As an operator, I want a local edit of the Supervisor set to be logged and replaced by the
    Server's set, so that the fleet view tells the truth.
13. As an operator at a remote site, I want a large download to resume after a dropped link, so
    that a rollout reaches the site.
14. As a security officer, I want the Client's private key wiped when the library drops it, so that
    freed memory does not hold it.
15. As an operator, I want a rollout cut short by a Server outage to complete by itself, so that I
    do not offer it again per host.
16. As an operator, I want a Client's panic in the fleet view, so that a crashing host is seen.
17. As an operator, I want the Client to start once the network is up, and its account declared,
    so that boots and images behave.
18. As a Windows operator, I want `supervisor` on `Path` to be the running binary, so that I
    diagnose the right one.
19. As a security officer, I want the Client's long-lived secrets kept out of swap, and its
    decisions on a record that shows an edit, so that an incident can be traced.
20. As an operator, I want to see a Gateway's cache fill and to raise a Client's log level from the
    Server, so that I act before and during a fault.
21. As a Windows operator, I want a one-line checked install; as any operator, a removal that
    leaves nothing, so that both ends of a host's life are one command.

## Implementation decisions

- The cap on a named wait lives in the opamp crate's reconnect delay, so both transports and the
  Gateway's upstream pool get it. The backoff's own steps stay.
- The Gateway counts its open downstream connections. Past its cap it answers the upgrade or the
  request `503` with a `Retry-After` drawn from a range, as the Server does past its rate.
- The Gateway hands a Server message to a downstream peer without waiting. When the peer's queue is
  full, it ends that peer's connection and logs it. The upstream reader goes on at once.
- The probation deadline is measured from the switch the marker records. A run on probation past
  it rolls back as a fourth attempt does.
- The Engine treats a Supervisor whose remote configuration is applying like one that is
  installing, with the same exclusions, and the Client's own Agent names the wait.
- The panic hook writes the panic through the log and ends the process with a code the service
  manager restarts. During probation the next start counts it as an attempt.
- The main process marks itself not dumpable and sets its core limit to zero at the start, on the
  platforms that have them.
- The Client reads its certificate's end where it decides renewal, warns once renewal is overdue,
  and reports the time left as a gauge among its own measures.
- Clarified by the human: one branch and one pull request; the deadline is 30 minutes and
  configurable; a panic is logged and ends the process; a slow downstream is disconnected; the
  Gateway's connection cap defaults to 10 000.
- Clarified by the human, second round: the commit counts only the Supervisors healthy at the
  switch; the log uses a writer of the Client's own with parts at 100 MiB and a total of 1 GiB,
  both configurable; a local edit runs until the Server answers, then the Server's set wins.
- A download resumes within its attempt only, so a failure still leaves no partial file.
- Clarified by the human, third round: a rolled-back self-update is retried once after a delay of
  six hours by default, then never for that offer, and a delay of 0 turns it off; a panic is
  reported in `last_error` until the next update, and counted; the Server raises the log level
  through the Client Agent's remote configuration, and it falls back after an hour by default; the
  audit record is a local hash-chained file with a subcommand that checks it; the key buffers are
  locked and a failed lock warns; `--purge` is an opt-in flag without a prompt; all of it lands in
  the same pull request. The log level is not raised remotely on a Client whose
  `server_manages_set` is false.
- The retry withdraws the echo of the offer's aggregate, so the Server decides what it offers again.
- The raised level is not written to the file and not restored at start.
- Clarified by the human, fourth round: a deadline rollback names its cause, the Server or the
  Supervisors that were not healthy again; the echo of a failed self-update outlasts a restart, a
  defect found while the retry was built; after a local drift, a Server set that changes a
  Supervisor in `remote_config_disabled` is refused whole, as documented.
- Clarified by the human, fifth round: the echo and the status of a failed Supervisor package
  outlast a restart too, confirmed by a read of the code; a refused offer counts as a failure.
  The Client's private key stays unlocked, since `opamp` keeps its long-lived copy; the locked
  buffer lives in `fleet-agent`, and the core modules may name it.

## Testing decisions

- Named waits: the opamp crate's existing tests of the reconnect delay.
- Gateway cap and slow peers: the Gateway's in-process tests with real sockets, as the existing
  pool and registry tests do.
- Probation deadline and the wait for an apply: the installer's marker tests under a paused clock
  and the Engine's unit seam with a fake Supervisor, as the tests of the wait for an install do.
- Panic hook: a test binary that panics in a spawned task and asserts the exit code and the log
  line.
- Core dumps: a Linux test that reads the dumpable flag and the core limit of the process.
- Certificate expiry: the telemetry module's in-process OTLP receiver, as the existing measures'
  tests do, and the renewal check with generated certificates.
- Retry, panic report and audit record: the installer's and the Engine's unit seams under a paused
  clock, with a temporary state directory.
- Log level: the reconfigure module's unit tests with a reloadable filter.
- Unit, `sysusers.d` and `Path`: the rendered text and string tests, as the unit's tests do; the
  Windows `Path` and `install.ps1` by Windows CI.
- Locked buffers: a test that reads the lock state of the pages on Linux, and a forced failure.

## Out of scope

- Locking the whole process in memory (`mlockall`), and Windows error reporting dumps.
- A deadline or bound on an install's or an apply's own duration beyond what bounds it today.
- Showing a certificate's end, or a held self-update, in the Server's fleet view.
- A connection cap per downstream host; CLT-gateway-rate-limits-hosts bounds each host's rate.
- Panic behaviour of the Server and the operator tool.
- Keeping a partial download across attempts or restarts.
- A connection cap per Supervisor Endpoint, and job objects on Windows without a process account.

## ADR impact

- Binding: the ADRs `scripts/sensor-binding-adrs.sh` lists for the Client crate and the opamp
  crate's client, among them SEC-tls13-bounded-input-capped-waits, CLT-modes-and-gateway,
  API-silent-websocket-is-ended, CLT-self-update-commits-with-supervisors,
  CLT-self-update-waits-for-installs,
  CLT-accounts-service-runs-under, SEC-secrets-wiped-on-drop, SEC-admission-by-client-certificate,
  CLT-agent-reports-and-measures, CLT-gateway-and-download-measures, and the `NUC-` ADRs.
- New, proposed before implementation:
  - a successor of SEC-tls13-bounded-input-chosen-planes that caps a named wait and caps the
    Gateway's downstream connections, since its clause 4 honours a named wait as named;
  - a record beside API-silent-websocket-is-ended that disconnects a slow downstream peer;
  - a record beside CLT-self-update-commits-with-supervisors that ends probation at a deadline;
  - a record beside CLT-self-update-waits-for-installs that waits for an apply too;
  - a record that a panic ends the Client's process;
  - a record beside SEC-secrets-wiped-on-drop that keeps the main process out of core dumps;
  - a record beside CLT-agent-reports-and-measures that measures the certificate's end.
- New in the second round, proposed before implementation:
  - CLT-self-update-commits-with-supervisors, superseding CLT-self-update-signed-package;
  - CLT-installed-service-capped-log, superseding CLT-installed-service-and-state;
  - CLT-layout-root-held-on-windows, beside CLT-accounts-service-runs-under;
  - CLT-supervisor-set-reconciled-at-start, beside CLT-server-manages-the-supervisor-set;
  - PKG-download-resumes-within-its-attempt, beside PKG-signed-packages-and-delivery;
  - DEV-six-crates-tokio-axum-zeroize, superseding DEV-six-crates-tokio-axum.
- New in the third round, proposed before implementation:
  - CLT-self-update-retries-once, beside CLT-self-update-commits-with-supervisors;
  - CLT-panic-reported-after-restart, beside CLT-panic-ends-the-client;
  - CLT-log-level-raised-remotely, with CLT-server-manages-set-and-logging superseding
    CLT-server-manages-the-supervisor-set, whose clause 1 ignores every key but the blocks;
  - SEC-client-audit-record-chained, beside SEC-append-only-audit-record;
  - SEC-secrets-wiped-and-locked, superseding SEC-secrets-wiped-on-drop, whose clause 2 admits no
    wrapper type;
  - CLT-gateway-cache-size-measured, beside CLT-gateway-and-download-measures;
  - CLT-uninstall-purges-on-request, with CLT-installed-service-capped-log, still proposed, amended
    in its clauses 17 and 19;
  - CLT-accounts-network-and-sysusers, superseding CLT-accounts-service-runs-under, whose clause 4
    ships no `sysusers.d` entry and whose clause 7 fixes the unit's text;
  - CLT-windows-path-through-current and CLT-install-script-for-windows.
- New in the fourth round, proposed before implementation:
  - CLT-self-update-deadline-names-cause, superseding CLT-self-update-probation-deadline, whose
    clause 5 names one cause;
  - CLT-self-update-echo-outlasts-restarts, beside CLT-self-update-commits-with-supervisors.
- New in the fifth round, proposed before implementation: CLT-supervisor-echo-outlasts-restarts,
  beside PKG-signed-packages-and-delivery.
- New in the fifth round, after ticket 17: SEC-secrets-wiped-client-copies-locked, superseding
  SEC-secrets-wiped-and-locked, whose clause 5 names the private key and `fleet-util`.
- Each ticket that lands a successor moves the `Verifies:` markers and citations of the record it
  supersedes.
- Notes for the next normalization, since accepted records change only by supersession:
  - SEC-tls13-bounded-input-capped-waits names the downloader honouring `Retry-After` as a
    follow-up. The Client's download already waits out a `429` or `503` with `Retry-After`.
  - API-silent-websocket-is-ended names a bound on `deliver` as a follow-up.
    CLT-gateway-bounds-downstreams settles it.
  - CLT-gateway-and-download-measures lists four refusal reasons. CLT-gateway-bounds-downstreams
    adds `connection_cap` and `slow_reader`, and CLT-gateway-cache-size-measured two gauges.
