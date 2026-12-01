# Logs, audit and telemetry

[← The Client](client.md) · [User Manual](README.md)

A Client on a host nobody logs in to explains itself afterwards. It keeps three records, each its
own and by default under its state directory, and sends telemetry where the Server says.

## At a glance

| Record | Where | Bound | Read it with |
|---|---|---|---|
| [the log](#where-the-services-logs-are) | `<state_dir>/logs/supervisor.<date>.log` | 7 days, 100 MiB a file, 1 GiB in all | any text tool; also `journalctl -u opamp-fleet` |
| [the last panic](#when-the-client-panics) | `<state_dir>/last-panic.json` | one panic | the fleet view, after the restart |
| [the audit record](#the-audit-record) | `<state_dir>/audit/audit.<n>.jsonl` | 10 files of 10 MiB | `opamp-fleet audit verify` |
| [telemetry](#its-own-telemetry) | where the Server's offer names | queues drop rather than block | your OTLP backend |

| Default | Value |
|---|---|
| Level | `RUST_LOG`, else `info` |
| A level the Server raised | holds `remote_level_secs`, default 3600 (one hour) |
| Panic | exit code `101`; the service manager restarts the Client |
| Core dumps | none from any process of the program |
| Long-lived secrets | locked against swap |

## Where the service's logs are

A Client the service manager started writes **`<state_dir>/logs/`** on every platform. One file per
day, seven days kept. A day's file that reaches 100 MiB goes on in a numbered part:

```
<state_dir>/logs/supervisor.2026-08-09.log
<state_dir>/logs/supervisor.2026-08-09.1.log
```

- **All files stay within 1 GiB.** As each part opens beyond it, the oldest files go, never the
  one being written. So the files hold at most the total plus one part.
- Other files in the directory are neither counted nor deleted.
- **On Windows this is the only copy.** The SCM discards a service's stderr.
- On Linux and macOS the same lines are in `journalctl -u opamp-fleet` and in Console or `log show`.
- **In the foreground no file is written.** Stderr is in front of you.

```toml
[logging]
dir = "/var/log/opamp"          # default: <state_dir>/logs
keep = 7                        # days kept, then deleted; a day's parts count as one
max_file_bytes = 104857600      # a day's file goes on in its next part at this size
max_total_bytes = 1073741824    # the oldest files are deleted beyond this size
enabled = false                 # write nothing; for a host whose platform already collects stderr
```

| Rule | Detail |
|---|---|
| Each bound is required | While the log is enabled, `keep`, `max_file_bytes` or `max_total_bytes` at `0` fails the start, and so does a total below one file. Turn the log off with `enabled = false`. |
| A log that cannot be written stops nothing | An unwritable directory at start is reported, and the Client runs on. |
| A failed write is said once | A part that cannot be opened, or a failed write as on a full disk, puts one line on stderr. It names the directory and the error. Lines in between are lost. |
| Where that line goes | the journal and the system log on Linux and macOS; nowhere on Windows |

**With a process account**, a `dir` the process account's group passes through or writes is
refused, and the Client runs without a log file. That covers the state directory itself, the
Supervisors' root or anything above it, a Supervisor's directory or anything beneath it, and a
path with `..`. A directory beneath the state directory stays the Client's, `0700`. The default
stays usable even where `supervisor_dir` is the state directory, since no Supervisor may be named
`logs`.

### Raising the log level from the Server

To see `debug` lines from a host nobody logs in to, add a `[logging]` table to a Configuration
typed `service_name = "supervisor"`, beside its `[[supervisor]]` blocks:

```toml
[logging]
level = "debug"   # one of error, warn, info, debug, trace
```

The log file and stderr then log at that level. After `remote_level_secs` the start level returns.

| Rule | Detail |
|---|---|
| It falls back by itself | when the time runs out, when a later Configuration carries no level, or at a restart. The file never holds it. |
| Each change is logged | at `info`, with the level and the seconds left |
| A wrong level fails | a value outside the five, or a level in two entries: `FAILED` with the reason, before anything stops. Other keys of an offered `[logging]` are ignored. |
| The status stays `APPLIED` | after the time runs out. Change the Configuration to raise it again. |
| Not with `server_manages_set = false` | the Client then takes no Configuration of its own |

This differs from the Client's own telemetry (`ReportsOwnLogs`), which needs a Server it can
reach. A bad `supervisor.toml`, an unusable certificate or a refused endpoint shows only in the
file.

## When the Client panics

A panic is a bug. On any thread it ends the whole process with **exit code 101**. The Client does
not run on without the failed part.

| Where it shows | What |
|---|---|
| the log | An `ERROR` line starting `the Client panicked and ends with exit code 101`, with the message, the place in the source and the thread. Also on stderr. |
| the service manager | restarts the Client, which rebuilds every task from `supervisor.toml` and the state directory. The Managed Processes restart too. `systemctl status` shows `status=101`. |
| `last-panic.json` | in `state_dir`, once the configuration was read: UTC time, version, place, thread, the first 256 bytes of the message. Readable by the Client's account alone; a link at its name is never followed. |
| the fleet view | while the same version runs, the Client Agent's last error carries `panicked at <place>, <time>: <message>`, after other text, separated by `; `. The health status does not change. |
| the measure | the next run counts it once in `opamp_fleet.client.panics` |
| a self-update | a run on probation that panics is a failed attempt, so a version that keeps panicking rolls back ([Probation](client-self-update.md#probation-commit-or-rollback)) |

A run of another version removes `last-panic.json`; a new panic replaces it. A file that cannot be
read is removed with a warning. A Client restarting again and again with `101` is in a crash loop:
report the place the panic line names.

## The audit record

The Client records its security decisions in `state_dir/audit/`, one JSON line each. The log is
for reading and rotates. The record shows afterwards what the Client decided, in which order.

| `event` | When |
| --- | --- |
| `package.refused` | a package fails its name, signature, content hash, version or floor check |
| `package.refused` | an Agent refuses an offer before download; `check` is `type`, `version`, `downgrade`, `high_water`, `floor`, `name` or `top_level` |
| `self_update.staged` | a new Client version is staged and `current` points at it |
| `self_update.committed` | the new version commits; `switched_at` names the switch |
| `self_update.rolled_back` | the new version is rolled back, with the reason and `switched_at` |
| `self_update.retried` | the Client asks once more for a rolled-back offer |
| `self_update.failed` | a self-update fails before or after the switch; after it, `switched_at` names the switch |
| `remote_config.refused` | the Client refuses an offered Supervisor set |
| `remote_config.refused` | a Supervisor refuses an offered configuration, such as for an entry name no host can hold |
| `supervisor_set.edited` | at start, the blocks in `supervisor.toml` differ from the stored set |
| `enrolment.completed` | the first certificate the Server issued is in force |
| `certificate.renewed` | a renewed certificate is in force |
| `certificate.refused` | an issued certificate did not connect or could not be stored |
| `log_level.raised` | the Server raised the log level, with the level and the time |
| `log_level.fell_back` | the log level is back at the start level |
| `panic.found` | a start finds the record of an earlier run's panic |
| `audit.chain_broken` | a start found the record's last line cut short |
| `audit.file_dropped` | the oldest file of the record was removed |

- Every line holds `seq`, `time` in UTC, `event`, `outcome` and `agent` (a Supervisor's name, or
  `client`), then the event's fields.
- The last field, `prev`, is the SHA-256 of the line before, as written. The first line ever
  names 64 zeros.
- No line holds a secret. A text field holds at most 256 bytes.
- Each line also goes to the log at `info`, target `audit`.

| Rule | Detail |
|---|---|
| Files | `audit.<n>.jsonl`, owner-only. A file past 10 MiB closes; the next names the last hash before it. |
| Retention | the last 10 files, up to 100 MiB. The oldest goes after an `audit.file_dropped` line naming it and its last hash. |
| A cut line | A crash may cut the last line. The next start ends it with a newline and adds `audit.chain_broken`, whose `last_whole` is the hash of the last whole line. |
| A failed write | logs a warning starting `cannot write to the audit record`, and the decision goes ahead |

```console
# opamp-fleet audit verify --state-dir /var/lib/opamp-fleet/state
the audit record in /var/lib/opamp-fleet/state/audit holds: 42 entries in 1 files
```

`audit verify` takes the configuration or the state directory. It reads the files in order from the
first one kept.

- **Exit 0:** every `prev` and `seq` holds. A dropped file and a repaired cut line hold as above.
- **Exit 1:** it names the first file and line that break the chain, such as
  `audit.1.jsonl:3: prev … does not match the line before it, audit.1.jsonl:2`.

**What it does not stop.** The record shows a changed, removed or cut line. The host's
administrator may still remove the newest lines or files, rewrite the whole chain, or delete the
directory, without a trace. Keep a copy off the host to compare. The Client does not send the
record to the Server.

## Keeping its secrets on the host

The Client holds its private key, the archive key and its Supervisor Endpoint tokens in memory. Two
measures keep them on the host. Neither needs a setting.

### No core dumps, and debugging as root

Every process of the program stays out of core dumps from its first line: the service, the second
service, and every CLI command.

| Platform | What happens |
|---|---|
| Linux | `prctl(PR_SET_DUMPABLE, 0)`: no core dump; no process of its account without `CAP_SYS_PTRACE` attaches or reads its memory. Its `/proc/<pid>` belongs to root, so a monitoring agent of the same account sees less. |
| Linux, macOS | the soft core limit is zero; the hard limit stays as the service manager set it |
| Windows | nothing changes; Windows writes no service dump unless an administrator turns on local dumps in Windows Error Reporting |
| Managed Processes | keep the soft core limit the Client found, and stay dumpable. A `LimitCORE=` in a drop-in still reaches them. |

- A crash of the Client leaves no core file.
- To debug a running Client, attach as root: `sudo gdb -p <pid>`.
- Where a mark cannot be set, the Client logs a warning naming the call and runs on.

### Secrets locked against swap

The Client locks the memory of its long-lived secrets, so the kernel never writes them to swap:

- the bootstrap identity's private key, until the Client is enrolled;
- `[packages] archive_key`;
- each Supervisor Endpoint's token.

- It locks with `mlock` on Linux and macOS, `VirtualLock` on Windows.
- At the end of its use a secret is overwritten, then unlocked.
- The key of the Client's certificate is held by the TLS layer, and that copy is not locked.
- A lock counts against `RLIMIT_MEMLOCK` on Linux and macOS (often 64 KiB for a service account),
  and against the working set on Windows. The secrets fit in a few pages.
- **A failed lock stops nothing.** The secret stays unlocked, and one warning per process names its
  kind, never its value. On Windows it names no limit. Nothing needs to change on the host.

```text
WARN cannot lock [packages] archive_key in memory against swap (Cannot allocate memory
(os error 12)); the Client keeps it unlocked and runs on, and reports no further failed lock
— RLIMIT_MEMLOCK is 65536 bytes
```

The log writes it on one line.

## Its own telemetry

The Client reports on itself over OpenTelemetry only where the Server says. Nothing is set in
`supervisor.toml`. The Server offers a destination per signal in its `[telemetry_offer]`
([the Server](server.md#the-fleets-own-telemetry)). Without an offer the Client builds no exporter
and sends nothing.

| Signal | What |
|---|---|
| metrics | every 10 s, the memory, CPU and uptime of its own process and of each supervised process, under its Agent's identity. Also the counts below. |
| logs | its own log output, which holds every line a supervised process writes |
| traces | one per fleet operation: a package installed, a configuration applied, connection settings applied, a self-update |

| Metric | What it says |
|---|---|
| `opamp_fleet.agent.restarts` | A supervised process started again, per Agent, recorded at the next 10 s tick. `restart.cause`: `exit` (it ended on its own), `apply` (a configuration or package applied by restart), `command` (the Server's Restart command). |
| `opamp_fleet.apply.duration` | Seconds from handing a configuration or package to the Supervisor to its result, per Agent. `apply.kind`: `config` or `package`; `apply.outcome`: `ok` or `failed`. A download is not part of it. |
| `opamp_fleet.self_update.results` | A self-update ended. `update.outcome`: `committed`, `rolled_back` or `failed`. Counted by the version running afterwards, once a metrics destination is in force. |
| `opamp_fleet.connection.up` | `1` while the Client hears from the Server, `0` otherwise, every 10 s. |
| `opamp_fleet.client.panics` | The Client [panicked](#when-the-client-panics). Counted once by the next run, with a metrics destination in force. |
| `opamp_fleet.connection.reconnects` | The connection came up again: a new answered WebSocket, or on plain HTTP the first answer after a failed poll. |
| `opamp_fleet.package.download.duration` | Seconds from a download's first request to its verified artifact or its failure, per Agent, waits included. `download.outcome`: `ok` or `failed`. |
| `opamp_fleet.package.download.size` | Bytes a download received, per Agent, on success and failure. |
| `opamp_fleet.gateway.connections` | Downstream connections a [Gateway](client-gateway.md) holds now; a plain-HTTP exchange counts while it runs. Gateway only, as are the next four. |
| `opamp_fleet.gateway.refusals` | What the Gateway refused a host behind it. `refusal.reason`: `rate_limit`, `revoked`, `foreign_agent` (another host's Agent, or past the host's bindings), `enrolment` (not one enrolment request), `connection_cap`, `slow_reader`. The log names the host. |
| `opamp_fleet.gateway.downloads` | Answers of its download route. `download.result`: `served` (`200` with the whole artifact, or `206` with its rest), `fetching` (`503` while fetching) or `refused` (`404`, or `416` for a range past the end; [which answers](client-gateway.md#the-package-cache)). Every answer to a request whose certificate was admitted and that was within the host's rate limit counts once. |
| `opamp_fleet.gateway.cache.size` | Bytes the package cache holds now, summed at each export. |
| `opamp_fleet.gateway.cache.limit` | `[gateway] package_cache_bytes`. Alert as the size nears it. |
| `opamp_fleet.certificate.remaining` | Seconds until the end of a certificate the Client presents, negative once ended. `certificate.role`: `client` (to the Server) or `gateway` (from `[gateway.tls]`). Alert well before `0`. |

- **A supervised process's output.** Each line it writes on stdout or stderr is logged under its
  Supervisor's name with `stream=stdout` or `stream=stderr`. It reaches stderr, the log file and the
  `own_logs` destination.
- A filter above `info` (`RUST_LOG=warn`) drops those lines. A line over 16 KiB arrives in pieces.
- A program that writes a great deal fills the log destination's queue, which then drops records,
  the Client's own among them.
- **How:** OTLP over HTTP. A destination is `https://` in TLS 1.3, or `http://` to `127.0.0.1` or
  `::1` alone. Anything else is refused, and the offer reported `FAILED` naming why.
- **When the destination is down,** the Client runs on. Exports run on their own threads, queues
  drop rather than block, and each export gives up after 5 s.
- A destination is not checked by connecting, so one down now starts receiving once it is back.
- A new offer replaces the exporters at once. The old ones flush in the background; only a stop
  waits for that flush.
