# Managed Processes under a process account

[← The Client](client.md) · [Installing and removing](client-install.md) · [User Manual](README.md)

Without a process account, every Managed Process runs as the Client's account. It may then read
the Client's private key `client-key.pem` and every Supervisor's `config/`, and rewrite the program
it runs. A **process account** separates them.

## At a glance

| | |
|---|---|
| Turn on | `service install --process-account <account>` |
| Turn off | `service install --no-process-account` |
| Default | none: the Client starts its programs itself |
| What it adds | a **second service**, `opamp-fleet-agents`, running under the process account |
| What it starts | every Managed Process, its version probe, and the preflight of a staged package |
| Scope | system services only: systemd, launchd (macOS 13 or later), the Windows SCM |
| Kept | every later install without the flag keeps it, package and MSI upgrades included |

```mermaid
---
config:
  look: handDrawn
---
flowchart LR
    SM["service manager"] --> C["opamp-fleet<br/>Client, its own account<br/>run --service …"]
    SM --> A["opamp-fleet-agents<br/>the process account<br/>run --agents …"]
    C <-->|"Unix socket / named pipe<br/>only the Client's account is admitted"| A
    A --> P1(["Managed Process"])
    A --> P2(["Managed Process"])
```

| Part | Runs as | Command line |
|---|---|---|
| `opamp-fleet` | the Client's own account | `supervisor run --service …` |
| `opamp-fleet-agents` | the process account | `supervisor run --agents …` |
| the channel between them | — | a Unix socket or a named pipe that admits only the Client's account |

The Client asks the second service to start, signal and stop each program. It starts none of them
itself.

## What it separates, and what it does not

| A Managed Process… | With a process account |
|---|---|
| reads the Client's key, certificates, package state, logs or environment | no |
| writes the program it runs | no |
| runs a command a Configuration names (a check, an exec input) | as the process account |
| reads another Managed Process's `config/` and environment | yes: they share the one account |
| takes the second service's place on its socket or pipe | no, as far as the platform tells processes apart |

**How the Client checks its peer.** A Managed Process may replace the socket in the process
account's directory, or on Windows create an instance of the pipe. So before it writes anything on
a connection, the Client reads the process at the other end. It asks the service manager which
process runs the second service: systemd's `MainPID`, launchd's `pid`, the SCM's process id. It
speaks only to that one.

- A process id that comes round again is told apart on Linux 6.5 and later. On Windows it is told
  apart once the Client holds the process the pipe names.
- Any other peer is told nothing. The Client closes the connection, its Supervisors report the
  second service unreachable, and it tries again every 200 ms.
- The same refusal follows where the service manager cannot be asked: on Linux that needs
  systemd's system bus, on macOS `launchctl print`.

```text
ERROR fleet_agent::supervisor::channel: refused a peer that is not the second service, before writing anything to it; no program starts until the service manager's second service serves the socket socket=/run/opamp-fleet-agents/agents.sock peer_pid=4711 error=/run/opamp-fleet-agents/agents.sock is served by process 4711, not by the second service (process 812) unlogged=0
```

Find the process with `ps -p <peer_pid>` or `tasklist /FI "PID eq <peer_pid>"`. End it, and restart
the second service, which binds again.

**Grants name the process account.** A `sudoers` rule, rights on an agent's directories, a group
such as `adm`. On Linux, what a Managed Process needs from systemd goes into a drop-in under
`/etc/systemd/system/opamp-fleet-agents.service.d/`. No install touches it.

## Rules on every platform

- **The operator creates the account.** An install naming a missing one is refused before it
  writes, with the command that creates it.
- **It is never root, `LocalSystem`, or the Client's account.** A host whose agents need root runs
  as root as a whole: `--run-as root` and no process account.
- **The Client runs under an account of its own.** A Client running as root, or as `LocalSystem`,
  is refused.
- **System scope only.** `--user` is refused with it.
- **It is kept**, read from `/etc/systemd/system/opamp-fleet-agents.service`,
  `/Library/LaunchDaemons/opamp-fleet-agents.plist`, or the SCM entry:

  ```console
  # opamp-fleet service install
  installed opamp-fleet
    …
    runs as:   opamp-fleet (kept from /etc/systemd/system/opamp-fleet.service)
    processes: opamp-fleet-agents (kept from /etc/systemd/system/opamp-fleet-agents.service), started by opamp-fleet-agents
  ```

**The two services together:**

| Event | Effect |
|---|---|
| `service install`, `start`, `stop`, `uninstall` | act on both; the second service starts first and stops last |
| the second service is down | the Client stays connected; its Supervisors report that their programs do not start |
| a package arrives meanwhile | it is staged and stays `Installing`, naming the second service |
| a Configuration arrives meanwhile | it stays `APPLYING`, naming the second service |
| the second service restarts | every Managed Process stops; the Client starts them again once it reaches the service |
| a self-update | both run the same program from `current`. Two different builds refuse each other. The one `current` no longer names exits and is restarted. |
| `service status` | reports the Client only. Ask `systemctl status opamp-fleet-agents`, `launchctl print system/opamp-fleet-agents` or `sc query opamp-fleet-agents`. |

At run time the Client logs `the second service is refused; no program starts until the process
account serves this build on its socket` when the second service does not admit it. It serves
another account or another build. Run `service install` again to write both registrations from one
decision.

## On Linux

The Client runs under its own account, `opamp-fleet` from the packages. The process account needs
a primary group of its own whose one member is the Client's account.

```console
# useradd --system --user-group --no-create-home --shell /usr/sbin/nologin opamp-fleet-agents
# usermod --append --groups opamp-fleet-agents opamp-fleet
# opamp-fleet service install --process-account opamp-fleet-agents
# opamp-fleet service stop && opamp-fleet service start
```

The running Client goes on starting its programs itself until it restarts, which the last line
does.

The install refuses:

- a group that is gid 0, the Client's primary group, another account's primary group, or one with
  another member;
- a process account that is a member of the Client's primary group;
- a data root or layout root that is, or lies in, the socket's directory.

What it registers:

| Where | What |
|---|---|
| `/etc/systemd/system/opamp-fleet-agents.service` | `User=opamp-fleet-agents`, `run --agents /run/opamp-fleet-agents/agents.sock --client-uid <uid>`, `RuntimeDirectory=opamp-fleet-agents`, `RuntimeDirectoryMode=0750`, `TimeoutStopSec=30`, `Restart=on-failure`, `ProtectControlGroups=yes` |
| the Client's unit | `Wants=` and `After=opamp-fleet-agents.service`, never `Requires=`; `--agents-socket <socket> --process-uid <uid>` |

- systemd creates the socket's directory at every start, owned by the process account, and removes
  it at the stop.
- The second service admits only the Client's uid and serves one connection at a time. When it
  closes, it stops every program it started, by process group.
- Its programs get its environment with `HOME`, `USER` and `LOGNAME` of the process account, then
  the block's `env`, then the Supervisor Endpoint's token. They keep its umask.
- **It marks itself not dumpable** before it parses its command line. No process of the process
  account then attaches to it, reads its memory or takes its descriptors. It writes no core dump,
  and its `/proc/<pid>/` belongs to root. The programs it starts stay dumpable.
- Where Yama is absent or `ptrace_scope` is 0, the moment before the mark stays open. A Managed
  Process may end the service and wait for its restart to use it.
- A second service traced at its start exits with `the second service is traced by process <pid>`,
  and systemd starts it again.

At its next start the Client lays out the state directory for the process account's group:

| Path | Owner : group | Mode |
|---|---|---|
| `state_dir`, the Supervisors' root, each Supervisor's directory | Client : process account's group | `0710` |
| the Client's key, certificates, `remote-config.pb`, `instance-uid`, package state and staging | Client | `0600` / `0700` |
| `program/` and its files, the preflight's staging | Client : process account's group | `0750`, no group or other write |
| `config/` and its files | Client : process account's group | `0750` / `0640` |
| a kind's data directories | Client : process account's group | `2770` |
| everything else under `state_dir`, the logs among them | Client | as before |

- A later install leaves what the process account owns, or what is in its group, as it is.
- A member of a `.tar.gz` package never lands writable by group or others, on every host: `0777`
  lands `0755`, `0666` lands `0644`.

## On macOS

The same rules, with launchd and macOS 13 or later. The Client runs under its own account, not
root. The process account is a role account whose name begins with `_`, with its own primary group
that the Client's account joins:

```console
# dseditgroup -o create -i <gid> _opamp-fleet-agents
# sysadminctl -addUser _opamp-fleet-agents -UID <uid> -GID <gid> -roleAccount
# dseditgroup -o edit -a <client account> -t user _opamp-fleet-agents
# opamp-fleet service install --run-as <client account> --process-account _opamp-fleet-agents
# opamp-fleet service stop && opamp-fleet service start
```

- `<gid>` and `<uid>` are ones no group or account holds.
- The install registers `/Library/LaunchDaemons/opamp-fleet-agents.plist` with `UserName` naming
  the process account.
- It creates `/Library/Application Support/opamp-fleet-agents/`, owned by the process account and
  its group, `0750`. The socket is `agents.sock` in it.
- It refuses where `/Library/Application Support` is writable by an account other than root.
- The directory goes with the second service's registration. Modes are those of Linux.

## On Windows

The Client runs under its own account, which a first registration gives it. A registration as
`LocalSystem`, named or kept, is refused; name the Client's account with `--run-as` on the same
install.

| Process account | Notes |
|---|---|
| `NT SERVICE\opamp-fleet-agents` | the second service's virtual account; recommended |
| `DOMAIN\name$` | a gMSA, looked up in its domain |
| `NT AUTHORITY\LocalService`, `NetworkService` | shared with other services, so they separate less |

```console
> opamp-fleet service install --run-as "NT SERVICE\opamp-fleet" ^
    --process-account "NT SERVICE\opamp-fleet-agents"
```

Where the Client ran, the install starts it again afterwards, and the second service before it.

| What the install sets | Detail |
|---|---|
| SCM entry `opamp-fleet-agents` | automatic start, under the process account, `run --agents \\.\pipe\opamp-fleet-agents --client-sid <SID>`, the Client's recovery actions. Its only privilege is `SeChangeNotifyPrivilege`, so no Managed Process holds `SeImpersonatePrivilege`. The Client's entry does not depend on it; `service start` starts it first. |
| named pipe `\\.\pipe\opamp-fleet-agents` | owned by the process account. Only the Client's account reads and writes on it. Only the process account creates instances. Remote clients are rejected. A pipe of that name made by anyone first fails the second service's start. Each end checks the other's account, and the Client holds the serving process open while it asks the SCM. |
| a protected DACL on the second service's process and threads | set before its program parses its command line. The process account, and for the process the Client's account, may only query and wait (`SYNCHRONIZE` and limited query). Only `LocalSystem` and Administrators may do more. A process or thread that reads back otherwise stops the start, and the SCM restarts it. A debugger has to run elevated. |
| a job object per program | every program and what it starts ends with its job when the Client's connection closes. A process a broker starts — WMI, a scheduled task — outlives it. A kind that reloads by a signal is restarted instead. |
| ACL grants to the process account | read and execute on `versions\`; at the Client's next start on `program/`, the preflight's staging and `config/`; modify without `DELETE` on a kind's data directories. Nothing on the state directory, a Supervisor's directory, the key or the logs. The Client's account gets `WRITE_DAC` with its Modify. |

**Every `service install` stops both services first**, an MSI upgrade among them. The Managed
Processes stop while it runs.

1. Before the stop it writes which of the two ran to `HKLM\SOFTWARE\opamp-fleet\WithdrawalPending`,
   value `Pending`.
2. After success it starts again what ran, the second service first, and strikes the record.
3. An install that fails after its stop leaves both stopped and says how the SCM reports them.
   The next successful install starts again what ran; `opamp-fleet service start` starts both.
4. Only this program's `service start` and `service stop` strike the record, not `sc.exe` or the
   Services console.

- The record's key is owned by the Administrators, with full control for `LocalSystem` and the
  Administrators only. A key with another owner or DACL stops every install until an Administrator
  removes it.
- `service install`, `uninstall`, `start` and `stop` run one at a time under the install lock. A
  second waits up to 300 seconds, then fails.
- The MSI stops and deregisters the services only on a real removal, never during an upgrade.

## Changing or dropping the process account

```console
# opamp-fleet service install --no-process-account
installed opamp-fleet
  …
  processes: started by the Client itself once it restarts; opamp-fleet-agents was stopped and removed
```

`--process-account <other>` names another account. Either way the former account keeps nothing in
the layout root, the data root or the state directory, and a Supervisors' root beneath them.

| Platform | The withdrawal |
|---|---|
| Linux, macOS | What the former account owns, or what is in its group, goes to the Client's account and group. The install stops the Client, then the second service, waiting up to 60 seconds each. After success it starts again what ran, the second service first. |
| Linux, macOS, a failure | A service that does not stop: it starts again what it stopped and changes only the configuration it wrote. A failure after the stop leaves the services stopped and named; `opamp-fleet service start` starts them. |
| Windows | Every entry allowing the former account anything goes from the layout root, the data root, the state directory, `supervisor.toml` and the fleet files beside it. What it owns goes to the Administrators. A denying entry stays; `LocalSystem` is never withdrawn. |
| Windows, a failure | The former accounts are resolved first, and an unreachable gMSA domain fails the install there. They are recorded before the stop; an install that finds a recorded withdrawal completes it. |

- The same stop and restart applies when another `--run-as` is named.
- A Supervisors' root outside the three roots is yours. The install names it in a warning; re-own
  it yourself (`chown -R`).
- A file with a second hard link is never re-owned or withdrawn; it is named in a warning.
- The account itself is never removed. Delete it once nothing uses it.

## Before going back to an older release

A release before the second service knows nothing of it. Its `service install` rewrites the
Client's registration but leaves `opamp-fleet-agents` running a program that does not know
`run --agents`, which fails at every start. It withdraws nothing and leaves a Windows record
unread.

Before installing such a release, drop the process account with the release you run:

```console
# opamp-fleet service install --no-process-account
```

## When the install refuses

Every refusal comes before the first write and names the way out.

| Message about | What to do |
|---|---|
| `… does not exist on this host. Create it first (…)` | Linux, macOS: create the account with the command shown, or name another. |
| `… cannot be found on this host or its domain` | Windows: name an account that exists, or a gMSA whose domain is reachable. |
| `… is root, and a process account never is` / `it is LocalSystem` | Run everything as root (`--run-as root`, no `--process-account`), or name an account of its own. |
| `the Client runs as root` / `the Client runs as LocalSystem` | Name the Client's account with `--run-as`; on Windows `NT SERVICE\opamp-fleet`. |
| `… is the account the Client runs as` | Name another account for the processes. |
| `… has the primary group …, and the Client's account … is not in it` | Add the Client's account to the group with the command shown. |
| `… is a member of it beside the Client's account`, `… also the primary group of …`, `(gid 0)` | Give the process account a group of its own whose one member is the Client's account. |
| `… is a member of the primary group of the Client's account` | Take it out of that group with the command shown (`gpasswd --delete`, `dseditgroup -d`). |
| `… names no account for the second service` | The unit or plist was edited. Name one with `--process-account`, or drop it with `--no-process-account`. |
| `a process account needs the second service, which only a system service under systemd …` | Not available at user scope or under another service manager. |
| `… is, or lies in, …, the directory of the second service's socket` | Name a data root and a layout root outside it. |
| `would need a password` / `belongs to another service` | Use a passwordless form: `NT SERVICE\opamp-fleet-agents`, a gMSA, `LocalService`, `NetworkService`. |
| `what the former account … was granted cannot be withdrawn` | Windows: the former account cannot be resolved. Run the install again once its domain is reachable. |
| `… records what an install left to finish and cannot be read` | Windows: the record's key is not the install's own. Look at it, remove it, and install again. |
| `another install, uninstall, start or stop still holds the install lock` | Windows: wait for the other run, or end it. |
| `cannot hold the layout root …` | Windows: the layout root is a junction or a link. Remove it, or name a plain directory with `--root`. |
