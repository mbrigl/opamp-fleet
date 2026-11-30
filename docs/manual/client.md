# The Client

[← User Manual](README.md) · [← The Server](server.md)

The Client is what runs on a managed host: one process, installed as a native operating-system
service on Linux, macOS, and Windows, that supervises local processes, applies the configuration the
Server sends them, reports back what they are doing, and can replace their binaries — and its own.

Everything about the Client is on this page. It says what the Client does and how it is built, how
to install and run it, what it records, where it puts things, and every configuration key. Gateway
Mode, in which a Client carries other Clients, is here too.

**Understand it**
- [What the Client does](#what-the-client-does)
- [How it is built](#how-it-is-built)

**Install and run it**
- [Running it](#running-it)
- [Running it as an OS service](#running-it-as-an-os-service): installing, the questionnaire, the
  packages and install scripts, the service's account, a process account, and uninstalling

**See what it did**
- [What the Client records](#what-the-client-records): the log, panics, and the audit record
- [Keeping its secrets on the host](#keeping-its-secrets-on-the-host)
- [On-disk layout](#on-disk-layout), with every file of the state directory

**Configure it**
- [Configuration reference](#configuration-reference), with every key and its default
- [Gateway Mode: carrying other Clients](#gateway-mode-carrying-other-clients)
- [Supervisors: putting a process under management](#supervisors-putting-a-process-under-management)
- [Path placeholders](#path-placeholders)

**Keep it current**
- [Package updates](#package-updates)
- [Agents that are more than one file](#agents-that-are-more-than-one-file)
- [Updating the Client itself](#updating-the-client-itself): probation, commit, rollback and retry

**When something is wrong**
- [Connecting to the Server](#connecting-to-the-server)
- [Its own telemetry](#its-own-telemetry)
- [Troubleshooting](#troubleshooting)

## What the Client does

- **Presents one or more Agents to the Server.** The Client is always its own Agent, whether or not
  it supervises anything, so the Server can see which version each host runs. Each configured
  Supervisor is an additional Agent. All of them share one connection. The Client's own Agent
  reports `supervisor.toml` itself as its effective configuration — with secret values masked as
  `***` (`[packages]`'s `archive_key`, and `bearer_token` and `password` should a leftover `[auth]`
  still hold them), since the Server persists what it receives.
- **Supervises processes**: starts them, watches them, restarts them on a configuration
  change or a Server-issued restart command, stops them gracefully on shutdown. Each restart
  command received restarts the process once; the Server sends one again when it saw its send
  fail, so a process may be restarted twice for one request.
- **Applies received Configurations**: writes each entry to disk under its Configuration's name,
  points the process at it, and reports the configuration applied or failed with the hash it
  applied.
- **Reports health, effective configuration, and version** of each Managed Process, and relays the
  `service.*` attributes a Collector carrying the `opampextension` reports about itself.
- **Installs Server-offered packages** over a Managed Process's binary — signed, verified,
  health-gated, and rolled back if the new version will not stay up. It takes packages only while
  `[packages] verification_key` is set.
- **Updates its own binary** from a signed package while it consents, which it does by default,
  staging the new version beside the running one and asking the service manager for a restart.
- **Accepts Server-offered connection settings**: a heartbeat interval, an endpoint, or a newly
  issued client certificate, which it verifies by connecting before it switches.
- **Keeps a record of itself**: a log file capped by size, a hash-chained record of its security
  decisions, and a note of its last panic
  ([What the Client records](#what-the-client-records)).

## How it is built
The sections below are the load-bearing ideas — what each buys and where each stops. Skip to
[Running it](#running-it) if you only need to operate a host; come back when something the Client
did surprised you and you want to know whether it was supposed to.

### One process, several Agents

The unit the Server manages is an **Agent**, and one host usually has more than one. The Client is
always an Agent itself; every process it supervises is another. All of them share a single
connection to the Server.

This is why the fleet view has more rows than you have machines, and why the thing you target with a
Selector is not "a host" but an Agent on it.

The multiplexing is possible because **`instance_uid` is the only routing key**. Nothing on either
end is keyed to a connection, which means a connection can drop and reappear, or an Agent can move
between connections, without anything having to be re-established. It is also what makes Gateway
Mode work at all: a Gateway forwards messages it does not interpret, over a pool of upstream
connections it grows lazily, each Agent sticky to one of them.

The two modes — supervising local processes, and carrying other Clients' traffic — are independent
and compose freely. One binary does both, or either, or neither.

### The Client is its own Agent

Not a special case, not a separate code path: the Client presents itself the same way it presents
anything it supervises, with its own identity, its own configuration, its own version.

Three things follow, and they are the reason for the design rather than side effects:

- You can see which version every host runs, whether or not it supervises anything.
- The Client can be sent configuration the same way anything else is.
- The Client can be **updated** the same way anything else is — the update mechanism did not have to
  be invented twice.

Its effective configuration is the configuration file itself, with secrets masked before it goes
out, because the Server stores what it receives.

### Two names, and they are not interchangeable

Every Agent reports two names that are easy to confuse:

| | means | example |
|---|---|---|
| **type** | what kind of thing this is — the same on every host running that kind | `otelcol-contrib`, `supervisor` |
| **instance name** | *your* name for this one Agent | `edge-collector-3` |

Aim at the type to reach every Agent of a kind; aim at the instance name to reach exactly one. A
package is built for a type and reaches no Agent of another, whatever Deployment holds it; a
Configuration stated for a type does the same.

The Client's own type is `supervisor` — the Agent that supervises the others. Its instance name
defaults to a display name, deliberately not equal to the type: if both columns of the fleet view
said the same word, the distinction they exist to draw would be invisible on exactly the hosts
nobody has named yet.

Under this the identity proper is `instance_uid`, which the Agent asserts itself. Admission to the
fleet is a trust boundary at the endpoint, not a per-Agent authorization — an Agent that gets in is
believed about who it is.

### The service points at a pointer

The operating-system service is registered against `<root>/current/supervisor`, never against a
version directory. `current` is a pointer; versions sit side by side beneath it.

That indirection is what makes an update a *pointer swap* instead of a re-registration. Registering
would need administrative rights every time, and on Windows the running executable is locked and
cannot be overwritten in place at all. Both problems disappear if the thing the service manager
knows never moves.

The same indirection carries the command on your `PATH`, which is a symlink through `current` — so
the installed command reports the running version rather than whichever one a package happened to
deliver. On Windows the machine `Path` names `<layout-root>\current` instead, so `supervisor`
answers for the running version there too.

That command is named after the **product**, while the file it resolves to is named after the
**program**: `opamp-fleet` on your `PATH`, `supervisor` on disk. The split is the same one the
directories make, and it is what lets two products built from this source sit on one host without
fighting over a single `/usr/bin` entry. From an unpacked archive there is no symlink and you run
the file itself.

Where those directories live, and why the program and the data are sometimes in different places, is
[On-disk layout](#on-disk-layout).

### The configuration file has two owners

The file is TOML, hand-edited, and it fails loudly: an unknown key is refused at startup rather than
ignored, so a typo is a stopped service instead of a setting silently not taking effect. There are
no environment-variable fallbacks — what the file says is what runs.

But the file is not entirely yours. The Server may send the `[[supervisor]]` blocks, and when it
does the Client rewrites that part of the file and leaves the rest alone. Your endpoint, your
client identity, your logging stay yours.

Three guards make that safe to have. The whole offer is **validated before anything is written** —
if one block is bad, nothing changes and the Client reports the failure naming the block. A
delivered block may name only a program the Client owns, so a Server cannot use configuration
delivery to run an arbitrary binary on your host. And a delivered block **brings nothing that
reaches past the package signature**: it may set environment variables and arguments only as the
running block of the same name already has them, or as you allow below; never a variable that
steers which code a program loads (`PATH`, `PATHEXT`, `COMSPEC`, `LD_*`, `DYLD_*`,
`JAVA_TOOL_OPTIONS`, `PYTHONPATH`, `PERL5LIB`, `RUBYLIB`, `NODE_PATH` and the like) and never a
value pointing into the Supervisors' own directories, whether by `${config_dir}`,
`${supervisor_dir}` or a path under the Supervisors' root.

```toml
[supervisors]
delivered_env = ["OTEL_*", "GOMAXPROCS"]   # names a delivered block may set; `*` ends a prefix
delivered_args = true                      # a delivered block may state its own arguments
```

Both default to nothing: without them the Server can change which programs run and with which
configuration, but not the environment or the command line they run with. Allow as little as you
need. A name you allow lets the Server set it to anything outside the refused list, and
`delivered_args = true` lets it pass any argument to a signed program — one that loads a plugin
named on its command line then loads what the Server says.

The first configuration is written by the install, not by you finding a template: `service install`
can ask for what a fresh host cannot guess, validates it, and only then registers the service. It
never overwrites a file that already exists.

### Supervising is a closed vocabulary

Every supervised process, whatever it is, is driven through the same seven operations: install,
uninstall, start, stop, update, reload, and apply-configuration. A plugin selected by the block's
`type` implements them for one kind of program.

The vocabulary being closed is the point. A new kind of agent adds an implementation, not a new
concept — so package delivery, health gating and rollback work for it without anyone extending them.
Kinds exist for OpenTelemetry Collectors and a generic one that runs a command; the
generic one covers most things without a plugin at all.

Each supervised process gets one directory holding everything about it: its identity, its
configuration, its program, and the staging its downloads pass through. Keeping them together is
what makes an install a rename inside one filesystem rather than a copy across two — a rename either
happened or did not.

Remove a block and that directory goes with it, whole. A directory no block names is reported at
startup and never deleted on its own, so a mistyped name costs you a warning rather than an Agent's
identity.

### The Client owns what it runs

A supervised program is always one the Client installed into that Agent's own directory, named by a
bare file name. An absolute path — a program the machine's package manager installed — is refused at
startup.

This is a real restriction and worth stating plainly: **the Client does not supervise software it
cannot replace.** A vendor agent installed by its own MSI or by `apt` is not managed here until it
has been repacked as a relocatable package and delivered by the fleet.

What it buys is that there is exactly one kind of Managed Process. Every capability — targeting,
version rules, the health gate, rollback — applies to all of them, and no feature has to be reasoned
about twice. The alternative was a second kind that the fleet could watch but never update, and the
seam between the two ran through every decision that touched packages.

### Packages, updates and connectivity, in one paragraph each
**Packages.** The Server decides which artifact an Agent is offered; the Client fetches it from its
own Server, verifies it by hash and by signature, unpacks it beside the running program,
swaps it in by rename, and watches whether it stays up. If it does not, the predecessor comes back.
The unit is a versioned **Package** — the Agent type it is built for and its version, each entry
signed — held by a **Deployment** that aims it at a channel; only that deployment is rolled out,
and a Package assigned to any Agent is immutable. In full: [Package updates](#package-updates).

**Versions.** An Agent reports two numbers that can disagree — the version its package record claims
and the version the program says it is. A Package must move the Agent forward from the **lower** of
the two and never below what the record claims, so each number is used only in the direction it is
trustworthy for. A version an Agent reports that cannot be ordered blocks nothing on its own. A
Package's own version is SemVer, and a Supervisor takes nothing below the highest version this
Client has installed for its type: [A Supervisor never goes back](#a-supervisor-never-goes-back).

**Updating itself.** The same machinery, with two differences that exist because the thing being
replaced is the thing doing the replacing: the staged binary is asked what version it is before
anything is committed, and the Client **does not restart itself** — it swings the pointer and exits,
leaving the restart to the service manager whose job that is. In full:
[Updating the Client itself](#updating-the-client-itself).

**Connectivity.** The URL scheme picks the transport, and every connection off the host is TLS 1.3.
The Client proves membership with one thing: a client certificate, whose private key never leaves
the host, presented in every TLS handshake. It sends no credential. The Server can move the fleet
to a new endpoint and renews the certificate before it expires, and the Client proves an offered
setting by connecting with it before it switches. In full:
[Connecting to the Server](#connecting-to-the-server).

### What the Client will not do

Knowing the edges is half of knowing the design.

- **It does not authorize per Agent.** Anything admitted to the endpoint is believed about who it
  is; the trust boundary is the endpoint, not the row.
- **It does not run programs it did not install.** See above — this is a deliberate narrowing.
- **It does not install an unsigned package**, and it takes none at all without a verification
  key.
- **It does not speak plaintext off the host.** `ws://` and `http://` are accepted only to
  `127.0.0.1` and `::1`; anything else is refused at startup, never warned about.
- **It does not restart itself**, on any platform.
- **It does not invent telemetry semantics.** Its own metrics and logs go out over OTLP as the
  OpenTelemetry conventions define them, and nothing beyond. Its traces are the one place with no
  convention to follow — the standard names none for an agent's own lifecycle — so the spans are
  named after the operations this project already has a vocabulary for, and their status is the
  standard's, not one of ours.
- **It does not keep state keyed to a connection**, which is what makes reconnection and gateways
  uneventful.
- **It does not silently accept a configuration it does not understand** — an unknown key stops the
  start.

On the last point, a related one worth knowing: a Client that cannot find its configuration file
does not carry on with the defaults. The defaults hold no client
certificate, so it refuses to start and names `[tls] cert_file` and `key_file`. Coming up anyway
would mean dialling a
development endpoint and managing nothing, which is the failure hardest to notice.

## Running it

```console
$ supervisor --config /etc/opamp/supervisor.toml     # foreground; `run` is implied
$ supervisor run --config /etc/opamp/supervisor.toml # the same thing, said explicitly
$ opamp-fleet --version
```

| Global flag | Meaning |
|---|---|
| `--config <path>` | The TOML configuration file. Defaults to `supervisor.toml`. A missing file means the defaults, which hold no client certificate, so `run` refuses to start. `service install` is the one place where "not given" means something else: there the file is `supervisor.toml` inside the data root, because a path resolved against this shell's working directory is not one the service manager shares. |
| `--state-dir <dir>` | Overrides the configuration file's `state_dir`. `service install` bakes this into the unit, so an installed service never depends on a relative path, and every later `service install` keeps the state directory the unit names unless this flag names another. It is how to place the state directory outside the data root and the layout root. |

There are no environment-variable fallbacks for configuration — the flags say only where
the file is and which instance is meant. Logging goes to stderr and is controlled by `RUST_LOG`
(default `info`). The Server may raise the level for a while
([Raising the log level from the Server](#raising-the-log-level-from-the-server)).

The Client stops on `SIGTERM`/`Ctrl-C` (an SCM stop control on Windows) and sends the OpAMP
`agent_disconnect` goodbye before it goes, so the fleet view shows it as deliberately gone rather
than as a host that fell off the network.

## Running it as an OS service

The Client registers *itself* with systemd, launchd, or the Windows SCM — there is no
packaging step and no unit file to write:

```console
$ opamp-fleet service install --config /etc/opamp/supervisor.toml   # root / Administrator
$ opamp-fleet service start
$ opamp-fleet service status
$ opamp-fleet service stop
$ opamp-fleet service uninstall      # deregisters; keeps the install layout and state
$ opamp-fleet service uninstall --purge   # deregisters, then removes both roots
```

| Flag | Applies to | Meaning |
|---|---|---|
| `--user` | every `service` action | Target the current user's service manager instead of the system one. Useful in development; the default is a system service that starts at boot. |
| `--root <dir>` | `service install`, `service config`, `service uninstall --purge` | The layout root: `versions/` and the `current` pointer. Given alone it also takes the data — `supervisor.toml` and `state/` — so everything lands under the one directory you named, whose file labeling is then yours to manage. Without it the defaults apply per platform and scope, and on Linux system installs they are two directories: `/opt/opamp-fleet` for the layout, `/var/lib/opamp-fleet` for the data, because SELinux never lets systemd start a binary labeled for `/var/lib`. macOS uses `/Library/Application Support/opamp-fleet`, Windows `%ProgramData%\opamp-fleet`, and user scope the user's own data directory — one directory each. No path is ever fixed. See [On-disk layout](#on-disk-layout). |
| `--data-root <dir>` | `service install`, `service config`, `service uninstall --purge` | The data root — `supervisor.toml` and `state/` — when it is to differ from the layout root. A packaged install, the MSI included, passes neither flag and takes the platform defaults. |
| `--interactive` | `service install` | Ask for the settings a fresh host cannot guess, write or edit the configuration file, and enrol a host that holds no certificate yet, before registering the service. See below. |
| `--endpoint <url>` | `service install` | Write the configuration file with this endpoint instead of asking for it — the same file, from an answer given rather than typed at a prompt. Mutually exclusive with `--interactive`, and it keeps an existing file untouched. `ws://` and `http://` are refused unless the host is `127.0.0.1` or `::1`. It has no siblings for the CA file or the client identity: it takes them from [beside the program](#files-beside-the-program), or they are files the operator names in the file. |
| `--run-as <account>` | `service install` | Run the service as this account, and hand its files over to it. Without it, a re-registration keeps the account the existing registration names. `--run-as root` chooses root, `--run-as LocalSystem` `LocalSystem`. See [Running it under its own account](#running-it-under-its-own-account). System scope only — a `--user` service already runs as its user. |
| `--process-account <account>` | `service install` | Run every Managed Process under this account, through a second service that runs under it. Without it, a re-registration keeps the account the second service's registration names. See [Managed Processes under a process account](#managed-processes-under-a-process-account). System scope only. |
| `--no-process-account` | `service install` | Stop and deregister the second service; the Client starts its Managed Processes itself again. Mutually exclusive with `--process-account`. |

After a crash or a panic the service manager restarts the service; after an explicit stop it stays
down. A known platform gap: on macOS `service status` is advisory and `install` does not
auto-start.

### What the service is called

One name on every platform, and it is the **product's** name — not the program's:

| Platform | Service |
|---|---|
| **Linux** (systemd) | `opamp-fleet.service` |
| **macOS** (launchd) | `opamp-fleet` (job and plist) |
| **Windows** (SCM) | `opamp-fleet` |

So the same command works everywhere it exists: `systemctl status opamp-fleet`,
`launchctl list opamp-fleet`, `sc query opamp-fleet`. Where a
[process account](#managed-processes-under-a-process-account) is registered, the second service
is `opamp-fleet-agents` on every platform.

The name is fixed when the program is built, which is why there is no flag to change it. A second
Client on one host is a second build with its own product name, and it therefore has its own
service, its own package and its own directories — nothing about it collides with the first.

Where a platform has a second, human-readable name, it is **OpAMP Fleet Agent**. That is the Windows
services list; systemd shows the unit name as its `Description`, and a launchd job has no name
besides its label.

On Windows the services list also has a **Description** column. The install fills it with
**OpAMP Fleet Agent for Windows**. The display name says what the service is, and the description
says what it is for. It sets both right after the registration, with `sc.exe config` and
`sc.exe description`.

### Windows needs an elevated shell, and says so before it writes

Registering a machine-wide service needs Administrator, and a running process cannot raise its own
rights — there is no UAC prompt to be had from inside a command that has already started. So
`service install` asks the service control manager up front whether this process may register a
service at all, and stops with a message naming the fix if it may not:

```console
C:\> opamp-fleet service install
the Windows service control manager denied access: registering a machine-wide service needs
Administrator, and a running process cannot raise its own rights. Open a shell with "Run as
administrator" — from PowerShell, `Start-Process powershell -Verb RunAs` — and run this command
again. Nothing has been installed or written.
```

That the check comes *before* the first write is the point of it: `%ProgramData%` lets an ordinary
user create folders, so an install refused only at `sc create` had already staged a version
directory
and pointed `current` at it, leaving half an install behind. `uninstall`, `start`, and `stop` write
nothing beforehand and simply report the manager's own refusal.

### Files beside the program

`service install` looks in the directory of the program it runs from for the fleet's files, under
the names the operator tools give them — or, with `--fleet-files <dir>`, in that directory instead,
never in both:

| File | What the install does with it |
|---|---|
| `server-ca.pem` | offers it as the CA certificate of the Server; without `--interactive`, copies it beside `supervisor.toml` and names it in `[tls] ca_file` |
| `bootstrap.pem` and `bootstrap-key.pem` | offers them as the bootstrap pair; without `--interactive`, enrols with them and waits for an operator's approval. Both or neither: one alone is named in a warning and ignored |
| `bootstrap.p12` | the bootstrap certificate and its key in one file under a password, as the Server hands it out; offered as the bootstrap certificate, and the password is asked with input hidden. Without `--interactive`, it enrols with it under the password `--bootstrap-password-file` reads. Lying beside `bootstrap.pem` or `bootstrap-key.pem`, neither identity is used, with a warning |
| `package-signing-key.pub` | offers its content as the package verification key; without `--interactive`, writes it as `[packages] verification_key`. A file that holds no 64-digit hex key is named in a warning and ignored |

So a host is set up by copying the program and these four files into one directory and running,
from there:

```console
$ cd /root/fleet-files && sudo ./opamp-fleet service install --endpoint wss://fleet.example.com:4320/v1/opamp
took the package verification key 3b6a27bc… from beside the program
copied /var/lib/opamp-fleet/server-ca.pem
wrote /var/lib/opamp-fleet/supervisor.toml for wss://fleet.example.com:4320/v1/opamp
enrolling with /root/fleet-files/bootstrap.pem and /root/fleet-files/bootstrap-key.pem from beside the program
enrolling with wss://fleet.example.com:4320/v1/opamp: an operator approves this host's request by the key fingerprint logged below (Ctrl-C stops waiting)
INFO certificate request generated; an enrolling host waits for an operator's approval key_fingerprint=3f9a…
enrolled: the issued certificate is in /var/lib/opamp-fleet/state
installed opamp-fleet
```

A value the configuration file already holds wins over a file beside the program, and an existing
configuration is never overwritten. The CA and the verification key are taken only for a `wss://`
or `https://` endpoint, and the bootstrap pair only while the host holds no certificate the Server
issued. An install run from a directory that holds a bootstrap pair waits for the approval; Ctrl-C
stops it and registers nothing. The files stay where they are: remove the bootstrap pair once the
host is enrolled. `service config` runs the installed copy of the program and does not look.

**A `bootstrap.p12` needs its password.** `--bootstrap-password-file <path>` names a file whose
first line is the password; it is read once and left as it is, and the password is never written
and never sent — it only opens the file on this host. There is no way to give it on the command
line or in the environment, where other processes could read it. The install opens the file before
it writes anything, so a missing flag, a password that does not open the file, or the flag with no
`bootstrap.p12` to open stops it with nothing changed:

```console
$ sudo ./opamp-fleet service install --endpoint wss://fleet.example.com:4320/v1/opamp \
    --bootstrap-password-file /root/fleet-files/bootstrap.pass
…
enrolling with /root/fleet-files/bootstrap.p12
```

The key it decrypts is held in memory for the enrolment and never written to disk; what the host
keeps is the key it makes for its own certificate.

### The questionnaire: `--interactive` and `service config`

A release artifact is the bare binary, so a freshly downloaded Client has no `supervisor.toml` to
edit. Without one it still installs, but the service refuses to start: the defaults hold no client
certificate. `--interactive` is the way past that. It needs the Server reachable and its
[enrolment window](setup.md#5-enrol-the-client) open, because it enrols the host before it
registers the service:

```console
$ opamp-fleet service install --interactive        # root / Administrator
No configuration at /var/lib/opamp-fleet/supervisor.toml — answering these writes it (everything else keeps its default).
Server OpAMP endpoint [wss://127.0.0.1:4320/v1/opamp]: wss://fleet.example.com/v1/opamp
This Agent's name (service.instance.name) [Supervisor Agent]: host-01
CA certificate of the Server — the CA that signed its certificate (PEM path): /etc/opamp/ca.pem
Bootstrap certificate this Client enrols with (PEM, or a PKCS#12 .p12 path): /etc/opamp/bootstrap.pem
Private key of the bootstrap certificate (PEM path): /etc/opamp/bootstrap-key.pem
Package verification key (hex Ed25519 public key; empty takes no packages): 3b6a27bc…
copied /var/lib/opamp-fleet/server-ca.pem
wrote /var/lib/opamp-fleet/supervisor.toml
enrolling with wss://fleet.example.com/v1/opamp: an operator approves this host's request by the key fingerprint logged below (Ctrl-C stops waiting)
INFO certificate request generated; an enrolling host waits for an operator's approval key_fingerprint=3f9a…
enrolled: the issued certificate is in /var/lib/opamp-fleet/state
installed opamp-fleet
…
```

`service config` asks the same questions of an installed Client and registers nothing. Each
question offers what the file holds as its default, so Enter keeps it; afterwards restart the
service to apply what changed:

```console
$ opamp-fleet service config                       # root / Administrator
Editing /var/lib/opamp-fleet/supervisor.toml — Enter keeps the value shown (everything not asked stays as it is).
Server OpAMP endpoint [wss://fleet.example.com/v1/opamp]:
This Agent's name (service.instance.name) [host-01]: web-01
CA certificate of the Server — the CA that signed its certificate (PEM path) [/var/lib/opamp-fleet/server-ca.pem]:
enrolled: this Client holds a certificate the Server issued
Package verification key (hex Ed25519 public key; - removes it) [3b6a27bc…]:
copied /var/lib/opamp-fleet/server-ca.pem
wrote /var/lib/opamp-fleet/supervisor.toml
restart the service to apply: supervisor service stop && supervisor service start
```

It finds the file the way `install` does: `--config` when you name one, and otherwise
`supervisor.toml` in the data root of the scope — pass the `--user`, `--root` and `--data-root`
the Client was installed with. The file has to load before anything is asked; one that does not
parse is corrected by hand, and the error names it.

What the questionnaire asks about is only what has no useful default on a fresh host:

- **the endpoint**, suggesting `wss://127.0.0.1:4320/v1/opamp`. A `ws://` or `http://` endpoint is
  refused unless its host is `127.0.0.1` or `::1`, and the question is asked again;
- **the Agent's name**;
- **the CA certificate of the Server**, the CA that signed its certificate, whenever the endpoint
  is `wss://` or `https://` ([`[tls]`](#tls)). It is copied beside `supervisor.toml` as
  `server-ca.pem`, owner-only, and the file names the copy; the original can be removed
  afterwards;
- **the bootstrap certificate and its private key, only while the host is not enrolled** — while
  its state directory holds no `client-cert.pem` and `client-key.pem`. They are neither copied nor
  written into the file: the questionnaire [enrols](#enrolment-the-first-certificate) with them
  where they lie, logs the request's key fingerprint and waits until an operator approves it, then
  stores the issued certificate in the state directory. Ctrl-C stops the wait; the file stays
  written, nothing is registered, and running the questionnaire again asks again and resumes the
  same request, printing its fingerprint. A request an operator rejected stays rejected for its
  key, in every later window too: the Server's refusal is logged and the wait goes on, so stop it,
  delete `client-key.pending.pem` and `client-csr.pending.pem` from the state directory, and run
  the questionnaire again for a fresh request with a new key. A path that names no readable file,
  here or for the CA, is asked for again;
- **the package verification key** ([`[packages]`](#packages)). It also decides whether the Server
  may update this Client: a new file is written with `self_update = true`, which takes effect once
  a key is set. An empty answer is accepted, and the questionnaire then says that this Client
  installs no package, its own update included, until a key is set. Where the file holds a key,
  `-` removes it.

A new file gets everything else as commented defaults. An existing file is edited in place: only
the keys asked about change, and every other key, every comment, the `[[supervisor]]` blocks and
the self-update consent stay as you wrote them. No question asks for a credential, and the
questionnaire writes no `[auth]` section; on Unix the file is mode `0600` and keeps its owner.

Four rules worth knowing before you script around it:

- **Interactivity is never assumed.** Without the flag, `install` asks nothing and never touches
  an existing file. It prints a warning when the path it is about to bake into the unit holds no
  file, or a file without a client certificate.
- **Defaults are what is there.** Re-running `--interactive` or `service config` on a configured
  host offers every answer typed into the first one, or edited since, and keeps whatever it does
  not ask about.
- **No terminal, no questionnaire.** `--interactive` or `service config` in a provisioning run, a
  container build, or a pipeline fails with a message instead of blocking forever on an answer
  nobody can give.
- **Where it writes:** the path from `--config` when you name one, and otherwise
  `supervisor.toml` inside the data root. The file is validated by the ordinary loader before the
  service is registered; a file that does not parse, or a plaintext endpoint off the loopback,
  fails the install, and the file stays on disk for you to correct.

Where there is an answer but no terminal — a provisioning run, an MSI dialog, a `%post` script —
`--endpoint` writes the same file without asking:

```console
$ opamp-fleet service install --endpoint wss://fleet.example.com/v1/opamp
wrote /var/lib/opamp-fleet/supervisor.toml for wss://fleet.example.com/v1/opamp
warning: /var/lib/opamp-fleet/supervisor.toml: [tls] cert_file and key_file are required — … The service is registered, and refuses to start until this is set (or re-run with --interactive).
installed opamp-fleet
…
```

It writes only the endpoint; everything else keeps its default. The service is registered, and it
refuses to start until you add the client certificate and its key ([`[tls]`](#tls)) to the
file. All four rules above hold unchanged — in particular, an existing file
is kept.

### Installing from a native package

A release also ships a `.deb`, an `.rpm` and an `.msi`. They deliver the binary to
`/usr/libexec/opamp-fleet` (Windows: the folder you choose) and then run `service install`
themselves — the layout, the unit and the SCM entry are the same ones this page describes, because
they are made by the same command. No package ships a unit file of its own. What lands on `PATH` —
`/usr/bin/opamp-fleet` — is a symlink through the layout's `current` pointer, so
the command you type is always the binary the service runs.

```console
$ sudo apt install ./supervisor_1.2.3_linux_amd64.deb
$ sudo dnf install ./supervisor_1.2.3_linux_amd64.rpm
```

Each release also carries `install.sh` for Linux and `install.ps1` for Windows, which download the
package, check it and install it in one step. winget installs the `.msi` too. macOS has no native
installer; there, unpack the `.tar.gz` and run `service install` yourself.

#### The `.deb` and the `.rpm`

**The Linux program needs glibc 2.28 or newer.** The Client and `opamp-fleetctl` for Linux are
built against glibc 2.28, so they run on RHEL 8, Debian 10, Ubuntu 20.04, SLES 15 SP4 and newer
releases. They do not run on a Linux without glibc, such as Alpine. The `.deb` names the glibc
it needs and depends on `passwd`, for the account the post-install creates.

**The service is registered and left stopped.** That is deliberate: a Client with no configuration
holds no client certificate, and it is refused at startup. Two steps remain:

```console
$ sudo opamp-fleet service install --interactive
$ sudo systemctl start opamp-fleet
```

The first asks for the endpoint, the client certificate and its key, and the verification key.
`--endpoint` alone writes a file the Client refuses until you add the certificate and its key. An
upgrade of a host whose service was running restarts it on the delivered
binary.

**The `.deb` and the `.rpm` run the service under the system account `opamp-fleet`.** The
post-install creates it where it is missing — no password, `/usr/sbin/nologin`, the data root as its
home. Both packages declare the account in `/usr/lib/sysusers.d/opamp-fleet.conf`. Where
`systemd-sysusers` is present, the post-install applies that file; elsewhere it runs `useradd`.
When `systemd-sysusers` fails, the post-install warns on stderr and runs `useradd` instead. It
passes `--run-as opamp-fleet` only when no unit is registered yet. Every upgrade runs
`service install` without the flag, which keeps the account the unit names, so a host moved to
another account or to root with `--run-as` stays there. A host that already ran as root before the
packages created the account stays root; move it with
`sudo opamp-fleet service install --run-as opamp-fleet` and a restart. No removal, not even a purge,
deletes the account. See [Running it under its own account](#running-it-under-its-own-account) for
what an account cannot do and how to grant it.

**Without a terminal**, as configuration management installs a host, the package is installed first
and the host enrolled in a step after it — the package's own install never enrols, so `apt` and
`dnf` never wait for an approval. Put the fleet's files in a directory and name it:

```console
$ sudo dnf install -y ./supervisor_1.2.3_linux_amd64.rpm
$ sudo opamp-fleet service install --endpoint wss://fleet.example.com:4320/v1/opamp \
    --fleet-files /root/fleet --bootstrap-password-file /root/fleet/bootstrap.pass
$ sudo systemctl start opamp-fleet
```

The second step waits for an operator's approval, as every enrolment does; run it as a task that may
wait, such as an asynchronous task in Ansible, while the enrolment window is open. Remove the
directory afterwards. With a PEM pair in it, `--bootstrap-password-file` is left out.

#### `install.sh`: one line on Linux

Each release carries `install.sh`. It picks that
release's `.deb` or `.rpm` for the host's package manager and architecture, checks it against the
SHA-256 the release wrote into the script, and installs it; nothing that does not match is
installed. With `--endpoint` it then runs `service install` with `--fleet-files`,
`--bootstrap-password-file` and `--no-self-update` as given, which is the step above. It runs as
root, on Linux on amd64 and arm64, and starts no service:

```console
$ curl -fsSL https://github.com/mbrigl/opamp-fleet/releases/latest/download/install.sh | sudo sh
$ curl -fsSL https://github.com/mbrigl/opamp-fleet/releases/latest/download/install.sh \
    | sudo sh -s -- --endpoint wss://fleet.example.com:4320/v1/opamp --fleet-files /root/fleet
```

`latest` takes the newest release's script, which installs that release; a release's own URL,
`…/releases/download/version/<version>/install.sh`, pins it. Read the script before you pipe it
into a root shell, or check it first: it is a file of the release like the others, in `SHA256SUMS`
and attested. `OPAMP_FLEET_DOWNLOAD_BASE` points it at a mirror of the release's files; the
checksums in the script still decide.

#### On Windows: the `.msi`, `install.ps1` and winget

**The `.msi`** asks for the installation folder, the endpoint, and the self-update consent. The
endpoint field is prefilled with `wss://127.0.0.1:4320/v1/opamp` in the interactive install only.
The folder holds only the delivered program; `service install` puts the layout, `supervisor.toml`
and the state under `%ProgramData%\opamp-fleet`. The same file installs unattended with the same
answers, which is how Intune, Group Policy and SCCM deploy it:

```console
C:\> msiexec /i supervisor_1.2.3_windows_amd64.msi /qn ^
       INSTALLFOLDER="C:\Program Files\opamp-fleet" ^
       ENDPOINT="wss://fleet.example.com/v1/opamp"
```

A silent install that names no `ENDPOINT` writes no configuration. The MSI asks for no client
identity, because the certificate and its key are files you put on the host, and it starts no
service. Name them as `cert_file` and `key_file` under `[tls]` in
`%ProgramData%\opamp-fleet\supervisor.toml`, then start the service.

The MSI's `service install` also adds `<layout-root>\current` to the machine `Path`, so
`supervisor` answers for the version the service runs
([What the packages add](#what-the-packages-add)).

**`install.ps1`** is the one-step install. Each release carries it. It downloads that release's
`.msi` and checks it against the SHA-256 the release wrote into the script. A file that does not
match is removed, and nothing is installed. A matching file goes to
`msiexec /qn /norestart`, and the script exits with `msiexec`'s exit code. The script holds the
file open from the check until `msiexec` returns, so nothing can change it in between.
`-Endpoint <URL>` passes `ENDPOINT`, and `-NoSelfUpdate` passes `SELFUPDATE=0`. It passes no
other property and asks nothing. An `-Endpoint` with a character no URL holds, such as a quote or
a space, is refused before the download. Run it from an elevated PowerShell, on 64-bit Windows on
x64:

```console
PS C:\> Invoke-WebRequest -UseBasicParsing -OutFile install.ps1 `
          https://github.com/mbrigl/opamp-fleet/releases/latest/download/install.ps1
PS C:\> powershell -ExecutionPolicy Bypass -File .\install.ps1 `
          -Endpoint wss://fleet.example.com:4320/v1/opamp
```

The script is not signed, so an execution policy may refuse it; `-ExecutionPolicy Bypass` runs it
once. It needs no more than the Windows PowerShell 5.1 every supported Windows carries.
`OPAMP_FLEET_DOWNLOAD_BASE` points it at a mirror, as for `install.sh`. This is the one-step install
for a host without winget, such as Windows Server before 2025.

**With winget**, once a release's manifest is in the winget community repository, the `.msi`
installs as `OpAMPFleet.Agent`, and its properties pass with `--custom`. `SELFUPDATE=0` withdraws
the self-update consent here as on `msiexec`:

```console
C:\> winget install OpAMPFleet.Agent --custom "ENDPOINT=wss://fleet.example.com/v1/opamp"
```

#### Living with a packaged install

- **`dpkg -l` reports the version it *delivered*, not the one that is running.** After a fleet
  self-update ([Updating the Client itself](#updating-the-client-itself)) the service runs the
  binary
  under `<root>/current/`, which no package manager owns — that separation is what keeps the next
  `apt upgrade` from silently reverting the Server's decision. `opamp-fleet --version` goes
  through `current` and answers for the running binary, as does the fleet view; those two
  are the truth.
- **Removing the package stops and unregisters the service and uninstalls every staged version.**
  `versions/` and the `current` pointer go with the package; the state directory and
  `supervisor.toml` stay, for the same reason an install never overwrites a configuration: it holds
  what you wrote, and the host's identity. `apt purge` deletes those too — the instance directory
  whole. A reinstall
  after a plain remove keeps the host's identity and configuration and stages its own binary fresh.

### Running it under its own account

The system service — and, unless a [process account](#managed-processes-under-a-process-account)
is registered, every Managed Process its Supervisors spawn — runs as one account, and the
install hands its files over to it: the configuration file, the state directory, **and the
executable layout**. The layout too because the self-update runs *inside* the service — a layout the
account cannot write would silently end [server-driven updates](#updating-the-client-itself) for
that host. The account is the most a Server-delivered command, such as one a Configuration names,
reaches on the host.

Which account it is:

| `service install` … | runs as |
|---|---|
| `--run-as <account>` | that account |
| `--run-as root` (Linux, macOS) | root, written as `User=root` / `UserName` `root`, so the next re-registration keeps root |
| `--run-as LocalSystem` (Windows) | `LocalSystem`, and the install warns at every registration |
| no flag, the unit, plist or SCM entry names an account | that account, kept — on Windows `LocalSystem` too |
| no flag, the unit names none, the data root belongs to an account | the data root's owner, and the install says so |
| no flag, first registration | root (systemd, launchd), the service's own virtual account `NT SERVICE\opamp-fleet` (Windows) |

The Linux packages create the account `opamp-fleet` and name it on a first installation — see
[Installing from a native package](#installing-from-a-native-package). A re-registration reads the
account from the file the Client wrote, `/etc/systemd/system/opamp-fleet.service` or
`/Library/LaunchDaemons/opamp-fleet.plist`, not from a drop-in. Windows keeps the logon account the
SCM holds, `LocalSystem` included: a host registered as `LocalSystem` stays so until an operator
moves it. The install prints the account and where it came from:

```console
# opamp-fleet service install
installed opamp-fleet
  …
  runs as:   opamp-fleet (kept from /etc/systemd/system/opamp-fleet.service)
```

On Linux and macOS the account must already exist, named or kept; the install refuses before it
writes anything if it does not, and names the file a kept account came from. The binary never
creates an account:

```console
# useradd --system --user-group --no-create-home --home-dir /var/lib/opamp-fleet \
    --shell /usr/sbin/nologin opamp-fleet
# opamp-fleet service install --run-as opamp-fleet
```

The hand-over never follows a link: each directory is opened as itself and re-owned through that
handle, a symbolic link is re-owned as a link, and a file with a second hard link is left as it is
and named in a warning.

On Windows only **passwordless** account forms are accepted — there is deliberately no password
flag: a flag stands in the shell history and the process list. The recommended form, and the one a
first registration takes, the MSI's included, is the service's own virtual account, which Windows
provisions and password-manages by itself. The same line moves a host that runs as `LocalSystem`:

```console
> opamp-fleet service install --run-as "NT SERVICE\opamp-fleet"
```

A group-managed service account (`DOMAIN\name$`) and the built-ins `NT AUTHORITY\LocalService` /
`NT AUTHORITY\NetworkService` are accepted as well, and `LocalSystem` (or `NT AUTHORITY\SYSTEM`) for
a host whose agents need it. Under `LocalSystem` every Managed Process the Client starts itself runs
as `LocalSystem` too, and the install says so each time:

```console
> opamp-fleet service install --run-as LocalSystem
installed opamp-fleet
  …
  runs as:   LocalSystem (named with --run-as)
warning: the Client runs as LocalSystem, and so does every Managed Process it starts itself. …
```

The install grants the virtual account no group and no privilege. An agent that reads the Security
event log or performance counters needs the account in the group that allows it, which the
operator adds:

```console
> net localgroup "Event Log Readers" "NT SERVICE\opamp-fleet" /add
> net localgroup "Performance Monitor Users" "NT SERVICE\opamp-fleet" /add
```

An agent that needs more than a group gives — a full inventory, a Windows service it installs —
runs on a host registered with `--run-as LocalSystem`. The install grants the account Modify on its
directories; it does not touch the *Log on as a service* right — the default security
policy grants it to `NT SERVICE\ALL SERVICES` (covering the virtual account), the built-ins carry
it inherently, and a gMSA gets it from its domain's group policy. On a host hardened to remove
that default grant, restore the right for the account or the service will not start.

Two consequences to weigh before using it:

- **The account is a trust boundary.** Whoever holds it can replace the binary in the layout, and
  the packaged `/usr/bin/opamp-fleet` symlink resolves through that layout's `current`
  pointer — an administrator invoking the CLI executes account-owned code.
- **The account's limits are the fleet's.** Under an account other than root, an inventory
  agent's full inventory and its deploy task, an input without a `sudo` rule, a listener on a port
  below 1024, and a log receiver reading `root:adm` files fail — that trade-off is the point. Grant
  what is missing (a `sudoers` entry, `usermod -aG adm opamp-fleet`, or a drop-in, below), or
  choose root with `opamp-fleet service install --run-as root`.

Re-running `install` with a different `--run-as` re-registers and re-owns the same directories.
Without the flag it keeps the account; a plain re-install does not return a host to root.

#### The systemd unit, and what a drop-in adds

On Linux the Client writes its system unit itself. It quotes every word of `ExecStart=`, so a root
holding a space, a `%` or a `$` works, and it carries only the sandboxing that leaves `sudo`,
setuid helpers and every supported agent working. Most of systemd's sandboxing directives set
`no_new_privs` for a unit that does not run as root, and with it set `sudo` and every setuid
helper stop working for the service and every Managed Process.

The unit holds `Wants=network-online.target` and `After=network-online.target`, so a boot starts
the Client once the network is up. Its first connections then reach the Server, instead of failing
into a growing backoff. The unit of the [second service](#managed-processes-under-a-process-account)
holds neither, because that service opens no connection.

| unit runs as | carries |
|---|---|
| any account | `ProtectControlGroups=yes` |
| root | also `ProtectKernelTunables=yes`, `LockPersonality=yes`, `RestrictRealtime=yes` |

`NoNewPrivileges=`, `ProtectSystem=`, `ProtectHome=`, `PrivateTmp=`, `CapabilityBoundingSet=` and
the rest are left out, because a supported agent needs what each takes away. A re-registration
rewrites the unit; `service install` never touches `/etc/systemd/system/opamp-fleet.service.d/`, so
what a host can take, or must not have, goes into a drop-in there and survives every upgrade:

```ini
# /etc/systemd/system/opamp-fleet.service.d/host.conf
[Service]
# Nothing on this host uses sudo or a setuid helper:
NoNewPrivileges=yes
# A receiver listens on a port below 1024:
AmbientCapabilities=CAP_NET_BIND_SERVICE
# Log files readable by group adm:
SupplementaryGroups=adm
```

```console
# systemctl daemon-reload && systemctl restart opamp-fleet
```

A drop-in that removes a directive the unit sets assigns it its default, for example
`ProtectKernelTunables=no`. A `User=` in a drop-in governs the process, but the install hands the
roots to the account the unit names; name the account with `--run-as` instead.

### Managed Processes under a process account

Without a process account, every Managed Process runs as the Client's account and can read what the
Client can: its private key `client-key.pem`, every other Supervisor's `config/`, and the program it
runs, which it can also rewrite. A **process account** separates them. `service install
--process-account <account>` registers a **second service**, `opamp-fleet-agents`, that runs under
that account and starts, signals and stops every program a Supervisor starts — the Managed Process,
its version probe, and the preflight of a staged package — on the Client's request. The Client
starts none of them itself.

```text
service manager ─┬─ opamp-fleet         Client, its own account   (supervisor run --service …)
                 └─ opamp-fleet-agents  the process account        (supervisor run --agents …)
                        ▲
                        └── Unix socket / named pipe; only the Client's account is admitted
```

What the separation gives and what it does not:

- A Managed Process, and anything it starts, cannot read the Client's key, certificates,
  package state, logs or environment, nor write the program it runs. A command a Configuration
  makes it run — a check, an exec input — runs as the process account.
- All Managed Processes share the one process account, so they still read one another's `config/`
  and environment.
- None of them can take the second service's place through its socket or pipe, as far as the
  platform tells processes apart: a process id that comes round again is told apart on Linux 6.5
  and later, and on Windows once the Client holds the process the pipe names. On Windows a Managed
  Process can open the second service's process and threads only to ask about them and wait for
  them ([On Windows](#on-windows) below). A Managed Process can replace the socket in the
  directory the process account owns, or on Windows create an instance of the pipe, but before
  the Client writes anything on a connection it reads the process at the other end and asks the
  service manager which process it runs as the second service — systemd's `MainPID`, launchd's
  `pid`, the SCM's process id — and speaks only to that one. Any other is told nothing: the Client
  closes the connection, its Supervisors report that the second service cannot be reached, and it
  tries again, on a new connection checked anew, as for a second service that is down; it asks
  the service manager again at each of those tries, every 200 ms. The log names the socket or
  pipe and the process that served it:

  ```text
  ERROR fleet_agent::supervisor::channel: refused a peer that is not the second service, before writing anything to it; no program starts until the service manager's second service serves the socket socket=/run/opamp-fleet-agents/agents.sock peer_pid=4711 error=/run/opamp-fleet-agents/agents.sock is served by process 4711, not by the second service (process 812) unlogged=0
  ```

  Find the process with `ps -p <peer_pid>`, or on Windows `tasklist /FI "PID eq <peer_pid>"`, end
  it, and restart the second service, which binds its socket or pipe again. The same refusal, with
  the reason in `error`, follows where the service manager cannot be asked: on Linux that needs
  systemd's system bus, on macOS `launchctl print`.
- A grant an agent needs names the process account, not the Client's: a `sudoers` rule for
  an input that runs through `sudo`, the rights an agent needs on its directories, a supplementary
  group such as `adm`. On Linux, what a Managed Process needs from
  systemd — a capability for a port below 1024, a supplementary group — goes into a drop-in for
  the second service, `/etc/systemd/system/opamp-fleet-agents.service.d/`, which `service install`
  never touches either.
- A restart of the second service stops every Managed Process; the Client starts them again once
  it reaches the service.

The rules every platform holds the account to:

- **The operator creates it.** The binary never creates an account, and an install naming one
  that does not exist is refused before anything is written, with the command that creates it.
- **It is never root or `LocalSystem`, and never the Client's account.** A host whose agents need
  root runs as root as a whole: `--run-as root` and no `--process-account`, with no second service.
- **The Client runs under an account of its own.** On Linux and macOS a Client that runs as root is
  refused; on Windows one that runs as `LocalSystem` is.
- **System scope only**: systemd on Linux, launchd on macOS, the SCM on Windows. `--user` is
  refused with it.
- **It is kept.** A re-registration without the flag — every package upgrade, every MSI upgrade —
  keeps the account the second service's registration names:
  `/etc/systemd/system/opamp-fleet-agents.service`,
  `/Library/LaunchDaemons/opamp-fleet-agents.plist`,
  or the SCM's entry. The install prints it:

  ```console
  # opamp-fleet service install
  installed opamp-fleet
    …
    runs as:   opamp-fleet (kept from /etc/systemd/system/opamp-fleet.service)
    processes: opamp-fleet-agents (kept from /etc/systemd/system/opamp-fleet-agents.service), started by opamp-fleet-agents
  ```

`service install`, `start`, `stop` and `uninstall` act on both services. The second service is
started first and stopped last. The Client does not depend on it: while it is down the Client stays
connected, its Supervisors report that their programs do not start, and they start again once it
is back. A package offered meanwhile is staged and stays `Installing`, and a Configuration stays
`APPLYING`, each naming the second service as the reason, until it is reached again. `service
status` reports the Client; ask the service manager for the second service
(`systemctl status opamp-fleet-agents`, `launchctl print system/opamp-fleet-agents`,
`sc query opamp-fleet-agents`).

Both services run the same program from the same `current` pointer, and a self-update restarts the
one that is behind: two ends of different builds refuse each other, and the one whose version
`current` no longer names exits and is started again by its service manager.

#### On Linux

The Client must run under its own account, which the `.deb` and `.rpm` make `opamp-fleet`. The
process account needs a primary group of its own whose one member is the Client's account: the
install refuses a group that is gid 0, that is the Client's primary group, that has another member,
or that is another account's primary group, and a process account that is a member of the Client's
primary group. Create it, put the Client's account into its group, and register:

```console
# useradd --system --user-group --no-create-home --shell /usr/sbin/nologin opamp-fleet-agents
# usermod --append --groups opamp-fleet-agents opamp-fleet
# opamp-fleet service install --process-account opamp-fleet-agents
# opamp-fleet service stop && opamp-fleet service start
```

Adding a process account where there was none stops nothing; the Client that runs goes on starting
its programs itself until it is restarted, which the last line does.

What the install registers:

- `/etc/systemd/system/opamp-fleet-agents.service`, `User=opamp-fleet-agents`, running
  `run --agents /run/opamp-fleet-agents/agents.sock --client-uid <uid>`, with
  `RuntimeDirectory=opamp-fleet-agents`, `RuntimeDirectoryMode=0750`, `TimeoutStopSec=30`,
  `Restart=on-failure` and `ProtectControlGroups=yes`. systemd creates the socket's directory at
  every start, owned by the process account, and removes it at the stop.
- In the Client's unit, `Wants=opamp-fleet-agents.service` and `After=opamp-fleet-agents.service`,
  never `Requires=`, and `--agents-socket <socket> --process-uid <uid>` on its command line.

No data root or layout root may be, or lie in, the socket's directory. The second service admits
only a peer whose uid is the Client's, serves one connection at a time, and when that connection
closes stops every program it started, by its process group. Its programs get its own
environment, with `HOME`, `USER` and `LOGNAME` of the process account, then the block's `env`, then
the Supervisor Endpoint's token; they keep its umask.

The second service's program marks itself not dumpable (`PR_SET_DUMPABLE`) before it parses its
command line or sets up its log, so from then on no process of the process account can attach a
debugger to it, read its memory or take its file descriptors, whatever `kernel.yama.ptrace_scope`
says. It therefore writes no core dump, and the files under `/proc/<pid>/` belong to root. The
programs it starts are dumpable as usual. Where Yama is absent or `ptrace_scope` is 0, the moment
between its start and the mark remains open to a Managed Process that ends it and waits for
systemd to start it again. A second service that
is traced at its start does not listen: it exits with `the second service is traced by process
<pid>`, and systemd starts it again.

At its next start the Client lays out what it keeps for the process account's group; everything
else under `state_dir`, its logs among them, stays its own:

| Path | Owner : group | Mode |
|---|---|---|
| `state_dir`, the Supervisors' root, each Supervisor's directory | Client : process account's group | `0710` |
| the Client's key, certificates, `remote-config.pb`, `instance-uid`, package state and staging | Client | `0600` / `0700` |
| `program/` and its files, the preflight's staging | Client : process account's group | `0750`, no group or other write |
| `config/` and its files | Client : process account's group | `0750` / `0640` |
| a kind's data directories | Client : process account's group | `2770` |

A re-registration leaves what the process account owns, and what is in its group, as it is. A
member of a `.tar.gz` package never lands writable by group or others, on every host: `0777` lands
`0755`, `0666` lands `0644`.

#### On macOS

The same rules, with launchd: macOS 13 or later, the Client under an account of its own (not root),
and the process account a role account whose name begins with `_`, with a primary group of its own
that the Client's account joins:

```console
# dseditgroup -o create -i <gid> _opamp-fleet-agents
# sysadminctl -addUser _opamp-fleet-agents -UID <uid> -GID <gid> -roleAccount
# dseditgroup -o edit -a <client account> -t user _opamp-fleet-agents
# opamp-fleet service install --run-as <client account> --process-account _opamp-fleet-agents
# opamp-fleet service stop && opamp-fleet service start
```

`<gid>` and `<uid>` are ones no group or account holds. The install registers
`/Library/LaunchDaemons/opamp-fleet-agents.plist` with `UserName` naming the process account, and
creates the socket's directory `/Library/Application Support/opamp-fleet-agents/`, owned by the
process account and its group, `0750`; the socket is `agents.sock` in it. The install refuses to
create it where `/Library/Application Support` is writable by an account other than root, and it
removes the directory with the second service's registration. Modes and ownership are those of the
Linux table.

#### On Windows

The Client must run under an account of its own, which a first registration gives it; a
registration that runs as `LocalSystem`, named or kept from an earlier install, is refused, and
`--run-as` on the same install names the Client's account.
The process account is passwordless, as `--run-as` is: the second service's own virtual account
`NT SERVICE\opamp-fleet-agents` (recommended), a gMSA (`DOMAIN\name$`), which is looked up in its
domain, or `NT AUTHORITY\LocalService` / `NetworkService`, which other services share and so
separate less. From an elevated prompt:

```console
> opamp-fleet service install --run-as "NT SERVICE\opamp-fleet" ^
    --process-account "NT SERVICE\opamp-fleet-agents"
```

Where the Client ran, the install starts it again afterwards, and the second service before it.

What the install registers and sets:

- The SCM entry `opamp-fleet-agents`, automatic start, under the process account, running
  `run --agents \\.\pipe\opamp-fleet-agents --client-sid <SID>`, with the Client's recovery
  actions. Its required privileges are `SeChangeNotifyPrivilege` alone, so no Managed Process holds
  `SeImpersonatePrivilege`. The Client's entry does not depend on it: `service start` starts the
  second service first, then the Client.
- The named pipe `\\.\pipe\opamp-fleet-agents`, owned by the process account. Only the Client's
  account may read and write data on it, and nobody may create an instance of it but the process
  account; it rejects remote clients, and a pipe of that name made by anyone first fails the second
  service's start. Each end checks the other's account. The Client also checks that the process
  serving the pipe is the one the SCM runs as the second service, and holds that process open
  while it asks, so a process that ends in between is refused.
- A protected DACL on the second service's process and on every one of its threads, set before
  its program parses its command line: the process account, and for the process the Client's
  account, may only ask about it and wait for it (`SYNCHRONIZE` and the limited query right), and
  only `LocalSystem` and the Administrators may do more. A Managed Process can therefore neither
  read the second service's memory, run code in it or take its handles, nor suspend or end it. The
  second service does not start to listen while its process or a thread reads back otherwise; it
  exits with an error naming which, and the SCM starts it again. A debugger or a process explorer
  that opens the second service has to run elevated.
- A job object per program. Every program, and everything it starts, ends with its job when the
  Client's connection closes; a program that has a broker start a process for it — a WMI process
  creation, a scheduled task — outlives that. Windows has no signals: a kind that reloads by a
  signal is restarted instead.
- ACL grants to the process account's SID. The install grants it read and execute on the layout's
  `versions\`. At its next start the Client grants it read and execute on `program/`, the
  preflight's staging and `config/`, and modify without `DELETE` on a kind's data directories. It
  gets nothing on the state directory or a Supervisor's directory, which it passes by
  `SeChangeNotifyPrivilege` alone, and nothing on the Client's key or logs. The Client's own
  account gets `WRITE_DAC` with its Modify, so it can make these grants.

**Every `service install` stops both services first**, with a process account or without one, and
every MSI upgrade among them: the Managed Processes stop for as long as the install runs. Before it
stops anything it writes which of the two ran to `HKLM\SOFTWARE\opamp-fleet\WithdrawalPending`
(the value `Pending`), and once it has succeeded it starts again what ran, the second service
first, and strikes the record. A first install finds nothing to stop and starts nothing. An install
that fails after its stop leaves both stopped and says how the SCM reports them; the next `service
install` that succeeds starts again what ran, and `opamp-fleet service start` starts both at once.
Only this program's `service start` and `service stop` strike the record — `sc.exe` and the
Services console do not.

The record's key is created owned by the Administrators, with full control for `LocalSystem` and
the Administrators and nothing for anyone else. An install that finds the key owned by anyone but
`LocalSystem` or the Administrators, or carrying another DACL, changes nothing until an
Administrator has looked at it and removed it.

`service install`, `uninstall`, `start` and `stop` run one at a time, under the install lock: a
second waits for the first, for up to 300 seconds, then fails.

The MSI passes no `--process-account`: register one with `service install` after the MSI, and every
later MSI upgrade keeps it. The MSI stops and unregisters the services only on a real removal from
Add or Remove Programs or `msiexec /x`, never in the middle of an upgrade.

#### Changing or dropping the process account

`service install --process-account <other>` names another account; `service install
--no-process-account` stops and deregisters the second service, and the Client starts its programs
itself again:

```console
# opamp-fleet service install --no-process-account
installed opamp-fleet
  …
  processes: started by the Client itself once it restarts; opamp-fleet-agents was stopped and removed
```

Either way the former account keeps nothing in the roots the install acts on — the layout root,
the data root and the state directory, with a Supervisors' root that lies beneath them. A
Supervisors' root outside them is yours: the install leaves it as it is and names it in a warning,
and you grant or withdraw the process account's rights there yourself — on Linux and macOS by
re-owning what the former account wrote (`chown -R`). The account itself is never removed; delete
it once nothing else uses it.

- **On Linux and macOS** the withdrawal is a change of owner: what the former account owns, and
  what is in its group, goes to the Client's account and group. An install that changes or drops
  the process account, or names another `--run-as`, first stops the Client and then the second
  service, waiting up to 60 seconds for each process to end, and once it has succeeded starts
  again what ran, the second service first. Where a service cannot be stopped, the install starts
  again what it stopped and changes nothing but the configuration it wrote. An install that fails
  after the stop leaves the
  services stopped and names them; nothing records them, so no later install starts them —
  `opamp-fleet service start` does.
- **On Windows** every entry that allows the former account anything is removed from the layout
  root, the data root, the state directory, `supervisor.toml` and the fleet files copied beside
  it, and what it owns there is given to the Administrators; an entry that denies it stays, and
  `LocalSystem` is never withdrawn. The former accounts are resolved before anything changes — a
  gMSA whose domain cannot be reached fails the install there — and written to the record before
  the stop; an install that finds a withdrawal recorded completes it.

A file with a second hard link is never re-owned or withdrawn; the install names it in a warning.

#### Before going back to an older release

A release before the second service knows nothing of it: its `service install` rewrites the
Client's registration without the second service, but neither stops, rewrites nor removes
`opamp-fleet-agents`, withdraws nothing from the process account, and leaves a Windows record
unread. The second service then runs a program that does not know `run --agents` and fails at every
start. Before installing such a release, drop the process account with the release you run —
`opamp-fleet service install --no-process-account` — and then install the older one.

#### When the install refuses

Every refusal comes before anything is written and names the way out. The ones you will meet:

| Message about | What to do |
|---|---|
| `… does not exist on this host. Create it first (…)` | Linux and macOS: create the account with the command it shows, or name another. |
| `… cannot be found on this host or its domain` | Windows: name an account that exists, or a gMSA whose domain is reachable. |
| `… is root, and a process account never is` / `it is LocalSystem` | Run everything as root (`--run-as root`, no `--process-account`), or name an account of its own. |
| `the Client runs as root` / `the Client runs as LocalSystem` | Name the Client's account with `--run-as`; on Windows `NT SERVICE\opamp-fleet`. |
| `… is the account the Client runs as` | Name another account for the processes. |
| `… has the primary group …, and the Client's account … is not in it` | Add the Client's account to the group with the command it shows. |
| `… is a member of it beside the Client's account`, `… also the primary group of …`, `(gid 0)` | Give the process account a group of its own whose one member is the Client's account. |
| `… is a member of the primary group of the Client's account` | Take the process account out of that group with the command it shows (`gpasswd --delete`, `dseditgroup -d`). |
| `… names no account for the second service` | The unit or plist was edited: name one with `--process-account`, or drop it with `--no-process-account`. |
| `a process account needs the second service, which only a system service under systemd …` | Not available at user scope or under another service manager. |
| `… is, or lies in, …, the directory of the second service's socket` | Name a data root and a layout root outside it. |
| `would need a password` / `belongs to another service` | Use a passwordless form: `NT SERVICE\opamp-fleet-agents`, a gMSA, `LocalService`, `NetworkService`. |
| `what the former account … was granted cannot be withdrawn` | Windows: the former account, a gMSA among them, cannot be resolved. Run the install again once its domain is reachable. |
| `… records what an install left to finish and cannot be read` | Windows: the record's key is not the install's own. Look at it, remove it, and install again. |
| `another install, uninstall, start or stop still holds the install lock` | Windows: wait for the other run, or end it. |
| `cannot hold the layout root …` | Windows: the layout root is a junction or a symbolic link. Remove the link, or name a plain directory with `--root`. |

At run time, the Client logs `the second service is refused; no program starts until the process
account serves this build on its socket` when the second service does not admit it: it serves
another account than the one the Client runs as, or another build. `service install` again writes
both registrations from one decision.

### Uninstalling

`service uninstall` deregisters the service, and the second service where a
[process account](#managed-processes-under-a-process-account) is registered. It leaves the files on
disk. Stop the services first, as the `.deb` and `.rpm` removal does: `opamp-fleet service stop`,
then `opamp-fleet service uninstall`. On
macOS the socket's directory goes with the second service. On Windows `service uninstall` stops both
itself and starts neither again; where it holds the install lock and both are stopped it completes
a recorded withdrawal and removes the record, otherwise it says that the next `service install` or
`service uninstall` completes it. It deregisters both services in every case. Once the service is
deregistered, it removes `<layout-root>\current` from the machine `Path` and leaves every other
entry. Where that change fails, it warns and names the entry; remove it by hand.

`service uninstall --purge` removes an install for good. It suits an install from the archive or by
hand, which has no package to purge. A host installed from a package, by `install.sh`,
`install.ps1` or winget as well, is removed by its package manager. The purge asks nothing, so a
script can use it.

- It first checks that both roots hold an install, and refuses otherwise. It refuses:
  - a filesystem, drive or share root, such as `/`, `C:\` or `\\server\share`;
  - your own home directory;
  - a layout root that holds neither `current` nor `versions/`;
  - a data root that holds neither `supervisor.toml` nor `state/`;
  - a layout root other than the one whose `current/supervisor` the registered service runs.

  It resolves links first, so a link to `/` counts as `/`. A root that does not exist passes. A
  refusal names the root and the reason, exits with a failure, and changes nothing.
- It then stops both services and waits for them. Where a stop fails, it deregisters and removes
  nothing, names the service, and exits with a failure.
- It then deregisters both services. Where that fails, it removes nothing.
- It then removes the layout root, with every staged version and `current`.
- It then removes the data root, with the configuration, the identity, the state and the log.
- A state directory or Supervisors' root beneath either root goes with it.
- It removes nothing outside the two roots. It names each configuration, state directory or
  Supervisors' root it left there.
- It follows no link. A symbolic link or a junction inside a root goes as a link, and its target
  stays. Where the configuration, the state directory or the Supervisors' root was such a link, it
  names the target as left in place.
- It removes what it can and names each path it failed to remove. It then exits with a failure.
- It never removes the service's account or its group.
- On Windows `supervisor` may run from `<layout-root>\current` through the machine `Path`. Windows
  deletes no program that runs. So the purge moves its own program into `%TEMP%`, or beside the
  root, and marks it for deletion at the next restart. Where that fails, it names the program.
- On Windows it holds the install lock from the check to the last removal. Where it cannot take
  the lock, it changes nothing.

Name the roots as the install named them: pass the same `--root` and `--data-root`. Without them the
platform defaults apply. A purge that failed half-way can leave a root without `current` or
`supervisor.toml`. A second run then refuses that root; remove the rest by hand. The
configuration is the one `--config` names, else the one the registration names, else
`supervisor.toml` in the data root.

The purge takes the host's identity with it. A later install enrols anew, and the Server sees a new
Agent. The audit record and the log go too. A package removal never purges this way: it calls
`service uninstall` without `--purge`.

#### What an uninstall leaves behind

| What you do | What goes | What stays |
|---|---|---|
| `service uninstall` | the service registration, and the second service's where a process account is registered; on macOS the directory of its socket; on Windows the machine `Path` entry | everything on disk |
| `service uninstall --purge` | all of the above, then the layout root and the data root | whatever lies outside the two roots, which it names |
| `apt remove` / `dnf remove` | the registration, the layout root, the `PATH` symlink | the data root: configuration, state, every Agent's identity |
| `apt purge` | all of the above | nothing the package made |
| MSI uninstall | the registration, the machine `Path` entry and the installation folder | everything under `%ProgramData%\<product>`: layout, configuration, state |

The process account stays in every case, after `apt purge` too: you created it, and you delete it
once nothing else uses it. On Windows an uninstall that did not hold the install lock leaves
`HKLM\SOFTWARE\opamp-fleet\WithdrawalPending` in place and says so; the next `service install`
or `service uninstall` completes it (see [Uninstalling](#uninstalling)).

The pattern is the same everywhere: **removing the program is not removing the host from the
fleet.** A reinstall over a surviving data root comes back as the same Agent, with the same identity
and the same client certificate, and the Agents it supervises come back as themselves too.

This is also why the data root is not under `Program Files` on Windows or under `/opt` on Linux: an
uninstall clears those, and a host's identity and the configuration someone wrote are not things an
uninstall should quietly take with it.

## What the Client records

A Client on a host nobody logs in to has to explain itself afterwards. It keeps three records,
each the Client's alone and, by default, under its state directory:

- **the log file**, capped by days and by size, which the Server can make more detailed for an
  hour;
- **the note of its last panic**, which the next run reports to the Server;
- **the audit record**, a hash-chained list of its security decisions.

Its own telemetry, which goes to a destination the Server offers, is a separate channel:
[Its own telemetry](#its-own-telemetry).

### Where the service's logs are

A Client started by the service manager writes its own log to **`<state_dir>/logs/`** on every
platform, one file per day, seven days kept. A day's file that reaches 100 MiB goes on in a part of
its own, numbered from 1:

```
<state_dir>/logs/supervisor.2026-08-09.log
<state_dir>/logs/supervisor.2026-08-09.1.log
```

All the files together stay within 1 GiB: when the Client opens a part beyond that, it deletes the
oldest files until they fit, never the one it writes. That check runs as each part opens, so the
files hold at most the total plus one part. A Client in an error loop thus cannot fill the disk
within the days it keeps. Other files in the directory are neither counted nor deleted.

**On Windows this is the only copy there is** — the SCM discards a service's stderr, so `sc query`
telling you the service will not start is all the platform itself offers. On Linux and macOS the
same lines are also in `journalctl -u opamp-fleet` and Console/`log show`; the file is
written anyway so the answer to "where are the logs" is the same everywhere, including in a
container where neither exists.

Running the Client **in the foreground writes no file** — stderr is right there in front of you.

The `[logging]` section moves it, changes how much is kept, or turns it off:

```toml
[logging]
dir = "/var/log/opamp"          # default: <state_dir>/logs
keep = 7                        # days kept, then deleted; a day's parts count as one
max_file_bytes = 104857600      # a day's file goes on in its next part at this size
max_total_bytes = 1073741824    # the oldest files are deleted beyond this size
enabled = false                 # write nothing; for a host whose platform already collects stderr
```

- **Each bound is required.** While the log is enabled, `keep = 0`, `max_file_bytes = 0` and
  `max_total_bytes = 0` are **refused at startup**, and so is a `max_total_bytes` below
  `max_file_bytes`. On a fleet host the unbounded setting is the one that eventually fills a disk,
  so turning the log off is spelled `enabled = false` and cannot be reached by typing a zero.
- **A log that cannot be written stops nothing.** If the directory cannot be written at start, the
  Client says so and runs anyway: a monitoring agent that refuses to start because of its own log
  file has turned a diagnostic into an outage.
- **A failed write is said once, on stderr.** When a later part cannot be opened, or a write fails
  as on a full disk, the Client writes one line to stderr that names the directory and the error.
  It writes the line once until a write succeeds again. The lines in between are lost. On Linux
  and macOS stderr reaches the journal and the system log. On Windows the SCM discards stderr, so
  the line reaches nobody there.

Where a process account is registered, a `dir` the process account's group passes through or
writes is refused the same way, and the Client runs without a log file: the state directory itself,
the Supervisors' root or anything above it, a Supervisor's directory or anything beneath it, and a
path named with `..`. A directory beneath the state directory is kept the Client's alone, `0700`.
The default `<state_dir>/logs` stays usable where `supervisor_dir` is the state directory itself,
where no Supervisor can be named `logs`.

#### Raising the log level from the Server

To see `debug` lines from a host nobody logs in to, add a `[logging]` table to a Configuration
typed for the Client itself, `service_name = "supervisor"`, beside its `[[supervisor]]` blocks:

```toml
[logging]
level = "debug"   # one of error, warn, info, debug, trace
```

Once the Client applies it, its log file and stderr both log at that level. After
`remote_level_secs` the level the process started with returns by itself. That is `RUST_LOG`, or
`info`. The key is in the host's file:

```toml
[logging]
remote_level_secs = 3600   # default; 0 is refused at startup
```

- **It falls back by itself.** The start level returns when the time runs out, when a later
  Configuration carries no level, or when the Client restarts. A restart never raises the level
  again, and the file never holds it.
- **The Client logs each change** at `info`, with the level and the seconds left.
- **A wrong level fails the Configuration.** A value outside the five, or a level in two entries,
  is reported `FAILED` with the reason before anything stops. Every other key of an offered
  `[logging]` is ignored.
- **The status stays `APPLIED`** after the time runs out. To raise the level again, change the
  Configuration, so that the Server offers it anew.
- **A host that keeps its Supervisor set takes no level either.** With
  `server_manages_set = false` the Client takes no Configuration of its own.

This is a different thing from the Client's own telemetry (`ReportsOwnLogs`), which ships
log records to a destination the **Server** offers. That needs a Server it can already reach — which
is exactly what a bad `supervisor.toml`, an unusable certificate, or a refused endpoint does not
give
it. The file on disk is what explains those.

### When the Client panics

A panic is a bug in the Client. On any thread, it ends the whole process with **exit code 101**.
The Client does not run on without the part that failed, such as a Supervisor's watchdog or the
connection's reconnect.

- **The log says where.** The panic's message, its place in the source and the thread go to stderr
  and to the Client's log file, as an `ERROR` line that starts with
  `the Client panicked and ends with exit code 101`. On Windows the log file is the only copy.
- **The service manager restarts it,** as after any failure exit. The restart rebuilds every task
  from `supervisor.toml` and the state directory. The Managed Processes restart with it.
- **A new version that panics rolls back.** During probation after a self-update, a run that
  panics counts as a failed attempt, so a version that keeps panicking is replaced by the previous
  one ([Probation: commit or rollback](#probation-commit-or-rollback)).
- **The fleet view shows it after the restart.** Once the Client has read its configuration, a
  panic also leaves `last-panic.json` in `state_dir`. It holds the time in UTC, the version, the
  place, the thread and the first 256 bytes of the message. The next run counts the panic once in
  `opamp_fleet.client.panics`. While the same version runs, the Client Agent's health carries
  `panicked at <place>, <time>: <message>` in its last error, after any other text there, separated
  by `; `. The health status itself does not change. A run of another version removes the file,
  and a new panic replaces it. The file is readable by the Client's account alone, and a link at
  its name is never followed. A file that cannot be read is removed with a warning.

A Client that keeps restarting with exit code 101 (`status=101` in `systemctl status`) is in a
crash loop. The panic line in the log names the place to report.

### The audit record

The Client keeps a record of its own security decisions in `state_dir/audit/`. The log is for
reading and rotates. The record is for showing afterwards what the Client decided, and in which
order. Each decision is one JSON line:

| `event` | When |
| --- | --- |
| `package.refused` | A package fails its name, signature, content hash, version or floor check. |
| `package.refused` | An Agent refuses a package offer before any download. `check` names the reason: `type`, `version`, `downgrade`, `high_water`, `floor`, `name` or `top_level`. |
| `self_update.staged` | A new Client version is staged and `current` points at it. |
| `self_update.committed` | The new version commits itself. |
| `self_update.rolled_back` | The new version is rolled back, with the reason. |
| `self_update.retried` | The Client asks the Server once more for a rolled-back offer. |
| `self_update.failed` | A self-update fails before or after the switch. |
| `remote_config.refused` | The Client refuses an offered Supervisor set. |
| `remote_config.refused` | A Supervisor refuses an offered configuration, such as for an entry name no host can hold. |
| `supervisor_set.edited` | At start, the blocks in `supervisor.toml` differ from the stored set. |
| `enrolment.completed` | The first certificate the Server issued is in force. |
| `certificate.renewed` | A renewed certificate is in force. |
| `certificate.refused` | An issued certificate did not connect or could not be stored. |
| `log_level.raised` | The Server raised the log level, with the level and the time. |
| `log_level.fell_back` | The log level is back at the start level. |
| `panic.found` | A start finds the record of an earlier run's panic. |
| `audit.chain_broken` | A start found the record's last line cut short. |
| `audit.file_dropped` | The oldest file of the record was removed. |

Every line holds `seq`, `time` in UTC, `event`, `outcome` and `agent`. The `agent` field names the
Supervisor, or `client` for the Client itself. Fields of the event follow. The last field, `prev`,
is the SHA-256 of the line before it, as written. The first line ever names 64 zeros. No line holds
a secret, and a text field holds at most 256 bytes. Each line also goes to the log at `info`, with
the target `audit`.

The record is written in files `audit.<n>.jsonl`, owner-only like the state directory's other
private files:

- **A file past 10 MiB is closed.** The next line starts `audit.<n+1>.jsonl`, and it names the
  hash of the last line before it.
- **The Client keeps the last 10 files,** up to 100 MiB. It removes the oldest after an
  `audit.file_dropped` line that names the file and its last hash.
- **A crash can cut the last line short.** The next start keeps the cut line and ends it with a
  newline. An `audit.chain_broken` line follows it. Its `last_whole` is the hash of the last whole
  line before the cut one.
- **A failed write costs nothing.** The Client logs a warning that starts
  `cannot write to the audit record` and takes the decision anyway.

To check the record, run `opamp-fleet audit verify` with the configuration or the state directory
of the Client:

```console
# opamp-fleet audit verify --state-dir /var/lib/opamp-fleet/state
the audit record in /var/lib/opamp-fleet/state/audit holds: 42 entries in 1 files
```

It reads the files in order, from the first one kept. It exits 0 when every `prev` and every `seq`
holds. A removed file and a repaired cut line hold as described above. Otherwise it exits 1 and
names the first file and line that break the chain. An edited second line, for example, reads
`audit.1.jsonl:3: prev … does not match the line before it, audit.1.jsonl:2`.

The record shows a changed, removed or cut-off line. It does not stop the host's administrator.
Whoever removes the newest lines or files, rewrites the whole chain from its first kept file, or
deletes the directory, leaves no trace. Keep a copy off the host to compare against. The Client
does not send the record to the Server.

## Keeping its secrets on the host

The Client holds its private key, the archive key and the tokens of its Supervisor Endpoints in
memory. Two measures keep them from leaving the host by a side door: no core dump, and no swap.
Neither needs a setting.

### No core dumps, and debugging as root

Every process of the program keeps itself out of core dumps from its first line: the service, the
second service and every CLI command alike. The Client holds its
private key and its tokens in memory, and a core dump or a process of its own account could carry
them off the host.

- **On Linux the process is not dumpable** (`prctl(PR_SET_DUMPABLE, 0)`). It writes no core dump,
  and no process of its account without `CAP_SYS_PTRACE` attaches to it or reads its memory. Its
  files under `/proc/<pid>` belong to root, so a monitoring agent of the same account reads less
  about the Client there.
- **On Linux and macOS the soft core limit is zero.** The hard limit stays as the service manager
  set it.
- **The Managed Processes keep their own settings.** Each starts with the soft core limit the Client
  found, and is dumpable as usual. A `LimitCORE=` in a systemd drop-in still reaches them.
- **On Windows** nothing changes: Windows writes no dump of a service unless an administrator turns
  on Windows Error Reporting's local dumps.

A crash of the Client therefore leaves no core file. To debug a running Client, attach as root,
for example `sudo gdb -p <pid>`; root is not kept out. Where a mark cannot be set, the Client logs a
warning that names the call and runs on.

### Secrets locked against swap

The Client locks the memory of its long-lived secrets, so the kernel never writes them to swap:

- the private key of the bootstrap identity, until the Client is enrolled;
- `[packages] archive_key`;
- the token of each Supervisor Endpoint.

It locks with `mlock` on Linux and macOS and with `VirtualLock` on Windows. At the end of a
secret's use the Client overwrites it, then unlocks it. The key of the Client's certificate is
held by the TLS layer, and that copy is not locked.

A locked page counts against the memory-lock limit of the process. On Linux and macOS this is
`RLIMIT_MEMLOCK`, often 64 KiB for a service account; on Windows it is the working set. The
secrets fit in a few pages. When a lock fails, the Client keeps the secret unlocked and runs on.
It logs one warning per process, the first time a lock fails:

```text
WARN cannot lock [packages] archive_key in memory against swap (Cannot allocate memory
(os error 12)); the Client keeps it unlocked and runs on, and reports no further failed lock
— RLIMIT_MEMLOCK is 65536 bytes
```

The log writes it on one line. The warning names the kind of the secret, never its value. On
Windows it names no limit. Nothing needs to change on the host.

## On-disk layout

Where a managed host keeps things: the program, its configuration, its state, and the Agents it
supervises. One structure everywhere — only the root differs, and on two platforms there are two of
them.

### The shape

Two roots, and everything hangs off them:

```
<layout-root>/                       the program, replaceable
  versions/<product>-<version>-<commit>/supervisor
  current -> versions/<product>-…/

<data-root>/                         everything a reinstall cannot recreate
  supervisor.toml
  state/
```

The split is worth reading twice, because it is the rule the rest of this page follows. The
**layout root holds what a package can put back**: program files, one directory per version, and a
pointer at the live one. The **data root holds what nothing can put back**: the identity this host
reports to the Server, its client certificate and key, the configuration an operator wrote, and the
configuration the fleet sent.

Directories are named after the **product**; the file inside is the **program**. They are not the
same name and are not meant to be — two products built from this source differ in the first and
share the second, which is what lets one published release update both.

### Where the roots are

| Platform | Scope | Layout root | Data root |
|---|---|---|---|
| Linux | system | `/opt/<product>` | `/var/lib/<product>` |
| Linux | user | `$XDG_DATA_HOME/<product>` | *the same* |
| macOS | system | `/Library/Application Support/<product>` | *the same* |
| macOS | user | `~/Library/Application Support/<product>` | *the same* |
| Windows | system | `%ProgramData%\<product>` | *the same* |
| Windows | user | `%LOCALAPPDATA%\<product>` | *the same* |

On Linux, `$XDG_DATA_HOME` falls back to `~/.local/share` when it is unset.

`--root` overrides the layout root and, given alone, collapses both into the one directory it
names — whose file labeling and permissions are then yours to manage. `--data-root` names the other
half. A packaged install passes neither. No path is ever compiled in.

The MSI's installation folder, `C:\Program Files\<product>` by default, is not a root. It holds
the delivered program alone; the MSI then runs `service install`, which builds the layout and the
data under `%ProgramData%\<product>`.

### Why two roots, and only sometimes

Only Linux at system scope splits, and it has a reason the other platforms lack.

**Linux at system scope** splits because of SELinux. A file created under `/var/lib` carries a type
that an enforcing policy will not let the init system execute — the service would register cleanly
and then die at its first start. `/opt` carries a type the policy treats as an entry point for
third-party software, and files staged there later inherit it. This is why an update can put a new
version in place without any relabeling step.

**Everywhere else there is one root**, because that reason does not apply: macOS has no equivalent
restriction, and a user-scope service runs in the user's own context. **Windows keeps one root too,
whether the MSI installed it or not.** The service's own account must be able to write the layout,
because the self-update stages into it. Granting a low-privileged account write access to a tree
under `Program Files` that it executes from would be a privilege-escalation surface. So the layout
stays under `%ProgramData%`, beside the data, and the MSI's folder under `Program Files` holds only
the program it delivered.

What each kind of uninstall removes, and what it leaves, is in [Uninstalling](#uninstalling).

### Inside the layout root

```
<layout-root>/
  versions/
    <product>-1.2.3-a1b2c3d/
      supervisor              (supervisor.exe on Windows)
      manifest.toml           the full version string and the program's hash
    <product>-1.2.2-9f8e7d6/
  current -> versions/<product>-1.2.3-a1b2c3d/
```

Every version sits beside the ones before it, and `current` points at the live one. The service is
registered against `<layout-root>/current/supervisor`, never against a version directory — which is
why switching versions never re-registers the service.

The version part of a directory name is the plain `MAJOR.MINOR.PATCH`; a pre-release suffix is not
in the name. The trailing part is the commit the build came from. `current` is a symlink on Linux
and macOS, and a directory junction on Windows, where junctions need no special privilege.

On Windows, `service install`, `service config`, `service uninstall` and a self-update hold the
layout root open from their first write beneath it to their last. Meanwhile nobody can rename or
delete it: an administrator who removes the layout root waits until the run ends.

### Inside the data root

```
<data-root>/
  supervisor.toml           the file you edit
  server-ca.pem             the copy of the answered CA, if the questionnaire wrote the file
  state/                    the state directory, state_dir — see the table below
    supervisors/            one directory per Agent — see "One directory per Agent"
```

`instance-uid` is the file that matters most. It is what makes this host *the same* Agent across
restarts and upgrades; delete it and the Server sees a host it has never met, while the old row
lingers. Nothing regenerates it, which is why the data root survives an uninstall.

The state directory is the one `--state-dir` names, else the one the existing service registration
names, so an upgrade never moves it. A first install takes `state_dir` from the configuration file
when that names an absolute path beneath the data root or the layout root, and refuses one
elsewhere: the service's account may rewrite the file, and the install hands the state directory
over to that account. Left alone, it is `<data-root>/state`.

Everything the Client itself keeps lies in the state directory. Each file is the Client's alone;
only the Supervisors' directories are shared with a process account's group (see
[On Linux](#on-linux)):

| Path in `state_dir` | What it holds | There while |
|---|---|---|
| `instance-uid` | this Client's own Agent identity | always; nothing regenerates it |
| `client-cert.pem`, `client-key.pem` | the certificate the Server issued, and its key | from the enrolment on |
| `client-key.pending.pem`, `client-csr.pending.pem` | the key and the request of an enrolment or a renewal | until the Server answers |
| `client-cert.pending.pem` | an issued certificate while it is put in force | a start completes the swap |
| `connection-settings.pb` | settings the Server offered | from an accepted offer on |
| `remote-config.pb` | the Supervisor set the Server delivered last | from the first applied set on |
| `config/` | that set's entries as written | as `remote-config.pb` |
| `installed-package.json` | the Client version a package installed | from the first committed self-update on |
| `package-high-water.json` | the highest version installed per Agent type | see [A Supervisor never goes back](#a-supervisor-never-goes-back) |
| `package-floors.json` | the highest floor the operator signed per Agent type | see [A signed floor](#a-signed-floor) |
| `packages/` | staging for the Client's own update | during a download |
| `update-marker.json` | a new version on probation: the switch time, the Supervisors it waits for, its attempts | from the switch to the commit or the rollback |
| `update-outcome.json` | the outcome of a self-update the Server has not heard yet | until it is reported |
| `update-echo.json` | the last failed self-update offer | until another version is offered or one commits |
| `update-retry.json` | the one retry a rollback earns | from the rollback to the retry |
| `last-panic.json` | the last panic of the running version | until a run of another version |
| `audit/` | the audit record, `audit.<n>.jsonl` | always, up to 100 MiB |
| `logs/` | the service's log, `supervisor.<date>.log` and its parts | written by the service, up to 1 GiB |
| `gateway-packages/` | a Gateway's package cache and its `bindings` | with `[gateway]` |
| `supervisors/` | one directory per Agent, unless `supervisor_dir` is elsewhere | with `[[supervisor]]` blocks |

The update files are explained in [Updating the Client itself](#updating-the-client-itself), the
log in [Where the service's logs are](#where-the-services-logs-are), the panic note in
[When the Client panics](#when-the-client-panics), and the record in
[The audit record](#the-audit-record).

### One directory per Agent

Every `[[supervisor]]` block gets a directory of its own, holding everything about that Agent:

```
state/supervisors/<name>/
  instance-uid              this Agent's own identity
  remote-config.pb          the last configuration it received
  installed-package.json    the package its program currently is
  package-echo.json         the last failed or refused package offer, if any
  config/                   one file per Configuration it matched
  program/                  its program
  program/tree/             …or the whole unpacked package, for a multi-file one
  packages/                 staging its downloads pass through
```

Two things follow from keeping them together.

**The staging directory sits beside the program**, so installing an update is a rename inside one
filesystem rather than a copy across two. A rename either happened or did not; a copy can be
interrupted halfway.

**Removing an Agent removes the directory**, whole. Take a block out of the configuration and the
Client stops the process and deletes everything above — program, packages, configuration and
identity. A directory that no block names is reported at startup and never deleted on its own, so a
typo in a name does not destroy an Agent's identity.

Before it deletes a removed Agent's directory, the Client renames it to a tombstone,
`.purge-<name>-<hex>`, beside the others, so an Agent added again under the same name starts in a
fresh directory. `<hex>` is 17 lowercase hexadecimal digits or more; a directory named alike with
a shorter suffix, such as `.purge-backup-20241001`, is no tombstone. A tombstone that could not be
deleted — a file held open, or one the process
account wrote that the second service could not remove — stays, with a warning, and nothing in it
is used again. The Client removes it again at the next start, beside the start, and with the next
removal of a Supervisor. Where a process account is registered, each try waits for the second
service as long as a purge does; a try that does not reach it warns, and the next start or removal
tries again. Until it is gone, each startup warns about it. No other directory that no block names
is touched.

`config/` is what `${config_dir}` expands to in a process's arguments, which is how a program is
pointed at its own configuration without anyone writing an absolute path into a block. Where a
Configuration carries a role rather than configuration text, it is written here too and named in a
`.supplementary` file beside the entries, so a program is not started with content it is only meant
to read.

### What the packages add

The `.deb` and `.rpm` deliver exactly one file and let the program lay out the rest:

```
/usr/libexec/<product>/supervisor    the payload, off PATH
/usr/bin/<product>  ->  /opt/<product>/current/supervisor
```

The command on your `PATH` resolves through `current`, so it is always the running version rather
than whichever one the package delivered. The payload keeps a separate copy under `/usr/libexec`
because the package manager needs a file it owns — the layout under `/opt` is the program's, not
the package's.

The MSI delivers its program into its installation folder and then runs the same install the
command line would, so a Windows host ends up with the same structure by a different route.

On Windows a system-scope `service install` adds `<layout-root>\current` to the machine `Path`,
once. `supervisor --version` so answers for the version the service runs, not for the MSI's copy.
The entry is compared without regard to case, quotes or a trailing backslash. The install then
tells running programs that the environment changed. A shell opened before the install may still
need to be opened anew. Where the change fails, the service is registered all the same, and a
warning names the entry. Add it by hand then. Two products built from this source on one host each
add their own entry; `supervisor` runs the one listed first.

### Persisted connection settings override the file

`<data-root>/state/connection-settings.pb` takes precedence over `endpoint` and the
intervals in `supervisor.toml`. Delete it to revert to what the file says.

## Configuration reference

The full annotated example is [`config/supervisor.toml`](../../config/supervisor.toml). Every key is
shown below with its default. A client certificate in [`[tls]`](#tls) is required, and the Client
refuses to start without one; every other key is optional. An unknown key fails startup rather
than being ignored, with one exception: a leftover [`[auth]`](#a-leftover-auth) is ignored with a
notice.

### Every key at a glance

Each key, its default and what a zero does. The sections below, and the sections they link to,
explain each key.

| Section | Key | Default | `0` |
|---|---|---|---|
| top level | `endpoint` | `"wss://127.0.0.1:4320/v1/opamp"` | |
| | `name` | `"Supervisor Agent"` | |
| | `service_namespace` | unset | |
| | `poll_interval_secs` | `30` | |
| | `heartbeat_interval_secs` | `30` | disables heartbeats |
| | `max_message_size_bytes` | `67108864` (64 MiB) | fails startup |
| | `max_artifact_size_bytes` | `1073741824` (1 GiB) | fails startup |
| | `state_dir` | `"client-state"` | |
| | `supervisor_dir` | `<state_dir>/supervisors` | |
| [`[attributes]`](#attributes) | any key outside `supervisor.` | none | |
| [`[tls]`](#tls) | `ca_file` | unset: the built-in roots | |
| | `cert_file`, `key_file` | required | |
| [`[packages]`](#packages) | `self_update` | `true` | |
| | `verification_key` | unset: no package is taken | |
| | `archive_key` | unset | |
| | `probation_deadline_secs` | `1800` (30 minutes) | fails startup |
| | `rollback_retry_secs` | `21600` (six hours) | turns the retry off |
| [`[logging]`](#where-the-services-logs-are) | `enabled` | `true` | |
| | `dir` | `<state_dir>/logs` | |
| | `keep` | `7` | fails startup |
| | `max_file_bytes` | `104857600` (100 MiB) | fails startup |
| | `max_total_bytes` | `1073741824` (1 GiB) | fails startup |
| | `remote_level_secs` | `3600` (one hour) | fails startup |
| [`[supervisors]`](#timing-is-the-fleets-then-the-agents) | `stop_timeout_secs` | `10` | |
| | `apply_grace_secs` | `3` | acknowledges on start |
| | [`delivered_env`](#the-configuration-file-has-two-owners) | `[]` | |
| | [`delivered_args`](#the-configuration-file-has-two-owners) | `false` | |
| | [`remote_config_disabled`](#switching-remote-configuration-off-for-one-supervisor) | `[]` | |
| | [`server_manages_set`](#keeping-the-supervisor-set-on-the-host) | `true` | |
| [`[updates]`](#package-updates-rollback-and-retention) | `retain_previous_secs` | `86400` (one day) | deletes on success |
| [`[gateway]`](#gateway-mode-carrying-other-clients) | `listen` | required | |
| | `upstream_connections` | `10` | fails startup |
| | `max_connections` | `10000` | fails startup |
| | `max_carried_agents` | `10000` | fails startup |
| | [`package_cache_bytes`](#the-package-cache) | `10737418240` (10 GiB) | fails startup |
| `[gateway.tls]` | `cert_file`, `key_file`, `client_ca_file` | required | |
| | [`bootstrap_ca_file`](#enrolment-through-a-gateway) | unset | |
| [`[gateway.rate_limit]`](#how-often-a-host-behind-it-may-be-heard) | `messages_per_sec` | `10` | fails startup |
| | `burst` | `300` | fails startup |
| `[[supervisor]]` | [each block's keys](#keys-every-block-accepts) | | |

`[logging]`'s `keep`, `max_file_bytes` and `max_total_bytes` fail at zero only while `enabled` is
`true`. A key added in a release is unknown to an earlier one, which then refuses the file. Add a
new key only once the host runs the release that knows it.

### Top level

| Key | Default | Meaning |
|---|---|---|
| `endpoint` | `"wss://127.0.0.1:4320/v1/opamp"` | The Server's OpAMP endpoint. The scheme selects the transport: `wss://` for WebSocket, `https://` for polling, both TLS 1.3. `ws://` and `http://` are accepted only when the host is the IP literal `127.0.0.1` or `::1`; to any other host, the name `localhost` included, the Client refuses to start. |
| `name` | `"Supervisor Agent"` | The Agent's `service.instance.name` — your name for *this* Client, shown in the fleet view and matchable by a Selector. Its `service.name` is the constant type `supervisor`, the same on every host. |
| `poll_interval_secs` | `30` | How often the plain-HTTP transport polls. Ignored on WebSocket. |
| `heartbeat_interval_secs` | `30` | Heartbeat interval on WebSocket. `0` disables heartbeats and undeclares the capability; on plain HTTP every poll already is the periodic report. It also bounds the silence of a WebSocket, a Gateway's upstream connections included: one on which nothing arrives for half an interval is pinged, one on which nothing arrives for a whole interval (30 seconds with heartbeats disabled) is ended and reconnected as after a lost connection. Opening a connection, the TLS handshake and the upgrade included, gets one interval too: at `1`, a link whose round trip is above about 300 ms cannot connect at all. |
| `max_message_size_bytes` | `67108864` (64 MiB) | The largest OpAMP message sent or accepted, in either direction — including on the Supervisor Endpoint. A message past it is never sent, and an oversized one from the Server is refused. |
| `max_artifact_size_bytes` | `1073741824` (1 GiB) | The largest package or self-update artifact the Client downloads, the Server's own limit by default. A larger download fails before it fills the disk. A Gateway stores no larger artifact in its cache. `0` fails startup. |
| `state_dir` | `"client-state"` | Where the Client persists its own Agent's identity, its remote configuration, and any Server-offered connection settings. A self-update artifact is streamed here first, so it needs room for one agent binary. |
| `supervisor_dir` | `<state_dir>/supervisors` | Where the per-Supervisor directories live. Set it when the programs must not live where the state does — `/var/lib` is often mounted `noexec`, and sized for state rather than for a few hundred megabytes of Collector. Where it is the state directory itself, a Supervisor named after what the Client keeps there — `instance-uid`, `config`, `packages`, `logs`, `gateway-packages`, `supervisors` — is refused at startup and in a set the Server offers, and no Supervisor's directory may be the state directory or hold it. Outside the data root, the layout root and the state directory, `service install` creates and hands over nothing for it: create it yourself, writable by the service's account only. |

> **Moving `supervisor_dir` on a running host leaves the old tree behind**, `instance-uid` included,
> so every Supervisor re-registers as a **new** Agent on the Server. Nothing migrates automatically.

### `[attributes]`

Operator-defined attributes reported by every Agent this Client presents, so the Server's Selectors
can target them. They are reported as non-identifying attributes, and they never override
what the code reports under the same key; a Managed Process never overrides them.

```toml
[attributes]
env = "prod"
region = "eu-central"
```

These describe the **host**, and every Agent this Client presents carries them — including a fresh
one, in its very first message, before the Server has ever seen it.

A key that starts with `supervisor.` fails startup with a message naming it, whether it is quoted
(`"supervisor.kind.x" = "true"`), dotted (`supervisor.kind.x = "true"`), or under
`[attributes.supervisor]`. That namespace is the Supervisor's own statement — the kinds the Client
carries (`supervisor.kind.*`) and the version of the Package a Supervisor installed
(`supervisor.package.version`) — and an entry there could make every Agent of the host look like a
Client's own Agent, or choose the version the next Package is held against. The Server refuses a
label in that namespace for the same reason.

To tag **one** Agent among several on a host, use a Server **label** instead
(`PUT /api/v1/agents/<uid>/labels`): it is keyed by that Agent's `instance_uid`, matched by the
same Selectors, and takes effect at once without editing a file on the host. A label on the
Client's own Agent holds for every Agent of that Client, below their own labels. A block's own
`[supervisor.attributes]` table used to do this and no longer exists; a block carrying one fails at
startup with that sentence.

Every Agent additionally reports, without configuration, everything the protocol names to describe
an Agent and where it runs: `service.name`, `service.instance.name`, `service.instance.id`,
`os.type`, `os.name`, `os.version`, `os.description`, `host.name`, `host.arch`, and `host.id` — plus
`service.version`, which for the Client's own Agent is the Client's baked-in version and for a
Supervisor-backed Agent is whatever the Managed Process reports about itself. A Supervisor-backed
Agent also reports `supervisor.package.version`, the version of the Package its Supervisor last
installed, once it has installed one; the Server holds the next Package against it.

A Managed Process states only its own `service.*` attributes, such as its version, which replaces
what the Supervisor reports. It never states the Agent's type: `service.name` is the Supervisor's,
taken from the block's `service_name` or the program's file name, and a type the process reports,
such as a Collector's `dist.name`, is dropped with a warning in the Client log that names the
Supervisor, both values and `service_name`. Everything else it reports is dropped — `host.*`,
`os.*` and `supervisor.*`, and keys in a namespace of its own such as a
Collector's `agent_description.non_identifying_attributes` and resource attributes. Where the Agent
runs is the Supervisor's statement, since it decides which Selectors match and which
artifact is offered. Within `service.*` the process cannot restate `service.instance.id`,
`service.instance.name`, `service.namespace` while `service_namespace` is set, or a key
`[attributes]` sets. To tag a Collector, use a Server label, or `[attributes]` for the whole host.

The first two are the pair to keep apart: `service.name` is *what* this Agent is — the
type, shared by every Agent of that kind — and `service.instance.name` is *which* one it is, the
name you gave it. Neither is settable through `[attributes]`: a table entry under either key is
ignored, since the Supervisor already reports both.

An attribute the host cannot answer is **left out, never reported empty** — a container without
`/etc/machine-id` reports no `host.id` at all rather than a blank one a Selector could match. So a
Selector on `host.id` reaches exactly the hosts that have one.

One attribute is configured rather than detected, because only an operator knows it — the protocol
asks for `service.namespace` "if it is used in the environment where the Agent runs":

```toml
service_namespace = "telemetry"
```

Unlike `[attributes]`, it *identifies* the Agent rather than tagging it, which is where the protocol
puts it. Leave it out and nothing is reported.

### `[tls]`

```toml
[tls]
ca_file = "ca.pem"             # trust: replaces the built-in roots
cert_file = "client.pem"       # identity: what this Client presents
key_file = "client-key.pem"
```

`ca_file` is the trust override for `wss://`/`https://` endpoints whose certificate comes from a
private CA, and it replaces the default trust. Without it the Client trusts the built-in web PKI
roots on `wss://` and the system's trust store on `https://`. Trust is this file's, never a
Server's instruction.

`cert_file` and `key_file` are this Client's own certificate, and they go together or not at all.
The Server asks for a client certificate in every TLS handshake, so the Client refuses to start
without one. The pair
written here is the identity an operator provisions: a certificate the client CA issued, or the
**bootstrap certificate** a fresh host enrols with. A certificate the Server issued outranks it:
the Client stores that pair in its state directory as `client-cert.pem` and `client-key.pem` and
prefers it, the same precedence persisted connection settings have over `supervisor.toml`. Deleting
the stored pair reverts to what is written here. The Client presents its certificate on both
transports, to its Server's own origin and to no other host.

#### Enrolment: the first certificate

A fresh host is given a bootstrap certificate and its key, as two PEM files or as one
`bootstrap.p12` under a password. The Server issues them on an operator's request (see [the
Server](server.md#bootstrap-certificates-issued-by-the-server)), from
the CA it names in `[enrolment] bootstrap_ca_file`. The
[questionnaire](#the-questionnaire---interactive-and-service-config)
enrols with the pair where it lies before the service is registered, and copies neither file; a
file written by hand names the pair as `cert_file` and `key_file`, and the service enrols when it
starts. Enrolment runs the same either way:

1. An operator opens the Server's enrolment window (see
   [the Server](server.md#enrolment-a-new-host-approved-by-an-operator)).
2. The Client connects with the bootstrap certificate. It generates a key,
   which never leaves the host, and sends a certificate signing request for it as soon as the
   Server's first answer says it signs certificates. The request proves the bootstrap certificate
   with a signature made with its key, and the Server files it under that certificate.
3. The Client logs the SHA-256 fingerprint of that key:

   ```text
   INFO certificate request generated; an enrolling host waits for an operator's approval key_fingerprint=3f9a…
   ```

4. The operator finds the pending request whose `id` is that fingerprint and approves it.
5. The certificate arrives through the ordinary offer flow. The Client proves it by connecting,
   stores it, and uses it from then on.

Until the request is answered, the Client keeps its pending key and re-sends the same request. A
rejected request stays rejected for its key, beyond the window; a fresh request with a new key
starts once `client-key.pending.pem` and `client-csr.pending.pem` are deleted from the state
directory. A closed window is answered `503`, which the Client retries with its usual backoff and
which does not count toward the Server's admission throttle. The issued certificate is renewed the
same way once it is two thirds through its validity, with no operator involved. A Client whose
certificate has less than a sixth of its validity left logs a warning at start and once an hour.
The warning names the certificate's role, its end and the time left. For an issued certificate it
means renewal has not succeeded since it fell due; check the Server's signer and the request in the
Server's queue. The same warning covers a certificate from `[tls]` and a Gateway's, which nothing
renews. The private key is written `0600`; on Windows the state directory's ACL is what protects
it. Over an `https://` endpoint the enrolling Client sends its request alone, before the Server's
first answer, and re-sends it at every poll. A host behind a Gateway enrols through it over
`https://` (see [Enrolment through a Gateway](#enrolment-through-a-gateway)).

### A leftover `[auth]`

The Client has no credential to configure: the Server admits it by its client certificate alone,
and it sends no `Authorization` header on either transport, on the verification of an offered
setting, or to anything else upstream. A `supervisor.toml` may still hold an `[auth]` section. The
Client ignores it, whatever keys it holds, sends nothing from it, and says so once at startup:

```text
WARN [auth] is ignored: the Server admits this Client by its client certificate alone, and nothing from the section is sent — it can be deleted from the file config=/var/lib/opamp-fleet/supervisor.toml
```

It is not refused, because a Client the Server updates starts with the file it already has and
nobody at the host. Its values stay masked in the effective configuration the Client reports. Delete
the section when convenient.

The Server is upgraded before its Clients: a Server that demands a credential answers this Client
`401`, because it sends none. See
[Upgrading to admission by certificate alone](server.md#upgrading-to-admission-by-certificate-alone).

### `[packages]`

```toml
[packages]
self_update = true
verification_key = "<hex-encoded Ed25519 public key>"
archive_key = "the key an encrypted .7z was packed with"
probation_deadline_secs = 1800
rollback_retry_secs = 21600
```

| Key | Meaning |
|---|---|
| `self_update` | Consent for the Server to replace this Client's own binary. `true` by default, and an absent key or `[packages]` section is the consent; `false` withdraws it, and the Supervisors keep taking their packages. It takes effect only while `verification_key` is set. See [Updating the Client itself](#updating-the-client-itself). |
| `verification_key` | **Required to take any package.** Every Server-offered package must carry a valid Ed25519 signature over its artifact, and the signature must verify against this key. Without it, no Agent of this Client declares `AcceptsPackages` — neither a Supervisor nor the Client's own Agent — and the Client says so once at startup. A package offered regardless is refused before anything is downloaded and reported `InstallFailed`, naming the key. A malformed key fails startup. Generate the key with `opamp-fleetctl package keygen` (see [the Server](server.md#packages-and-deployments-distributing-software)). |
| `archive_key` | Opens an encrypted `.7z` artifact. One secret for the fleet — a single archive serves every Agent. The Server never learns this key; the artifact stays encrypted wherever it is stored and is opened only on the host that runs it. |
| `probation_deadline_secs` | How long a new version of this Client has, from the switch, to commit: to reach the Server and see its Supervisors healthy again. `1800` (30 minutes) by default. A version that has not committed by then rolls back to the previous one. The new version reads the key from its own file. `0` fails startup. See [Updating the Client itself](#updating-the-client-itself). |
| `rollback_retry_secs` | How long after a rollback this Client asks the Server once more for the version that rolled back. `21600` (six hours) by default. It asks once; a second rollback of the same offer is final. `0` turns the retry off. See [Updating the Client itself](#updating-the-client-itself). |

Note what is *not* here: which artifact a Supervisor receives is the Server's decision, expressed as
the Deployment that holds the package, never a key in this file — and where it comes from is not
configurable either. `allowed_sources` no longer exists, and a file that still names it fails
startup naming the key; remove it.

#### Where a download may come from

A download goes to this Client's own Server origin — the scheme, host and port of its OpAMP
endpoint, `wss` mapped to `https` (and `ws` to `http`, which the endpoint may only be on the
loopback) — and nowhere else. Every artifact is uploaded to the Server, so there is no other
source to allow.

- **A path is resolved against that origin.** It is what the Server offers for every artifact,
  and what a Gateway relays.
- **An absolute URL is accepted only when its origin is that origin.** Any other is refused
  without a byte fetched and reported `InstallFailed`, naming its origin.
- **Redirects are followed up to 5**, and only while every hop stays on that origin. A hop that
  leaves it fails the download, naming the origin it pointed at.
- **The offer's headers, if any, go only to that origin**, and are never logged.
- **The client certificate is presented there**, which is the only place a download goes.
- **A `429` or `503` with `Retry-After` from the Server's own origin is waited out**. That origin
  answers so when its rate limit is reached, or —
  for a Client behind a Gateway — while the Gateway is still fetching the artifact. Each wait is
  the `Retry-After`, at least 1 and at most 60 seconds, and the asking stops 30 minutes after the
  download's first request; the status stays `Downloading` meanwhile, and a shutdown ends it. Past
  that, or for such an answer from any
  other host, the download fails and is reported `InstallFailed`.
- **A download that breaks off resumes where it stopped.** When the body ends early or a read
  fails, the Client keeps the bytes it holds and asks for the rest with `Range: bytes=<held>-`.
  It resumes at most 5 times in one download. Each resume waits a backoff step of 1 second and
  more, at most 60 seconds, within the same 30 minutes. A `206` that continues the bytes held is
  appended. A `200` starts the file again. Any other answer fails the download. So does a
  refused resume request, such as a redirect to another host, at once and with its own reason.
  The hash covers the whole file at the end, and a failed download leaves no file behind.

Every download is TLS 1.3, on this Client's trust: `[tls] ca_file` when it is set, the system's
trust store otherwise.

Every install path writes `self_update` into the file it creates: `service install
--no-self-update` and the MSI's cleared checkbox, or `SELFUPDATE=0` on a silent deploy, write
`false`; the `--interactive` questionnaire, which does not ask, and every other path write `true`.

A `[self_update]` section, which earlier releases wrote, fails startup with a message naming
`[packages] self_update` as its replacement. Replace it by hand
before such a host takes this release: `enabled = false` becomes `self_update = false`, and
`package` has no replacement.

## Gateway Mode: carrying other Clients

A Client can stand at a network boundary and carry other Clients' Agents upstream over a small pool
of connections — for a segmented network the Server cannot reach into, or simply for a
fleet too large to give every Agent its own connection. The Gateway admits Agents, so it serves
them over mutual TLS 1.3 only, and `[gateway.tls]` with its `client_ca_file` is required:

```toml
[gateway]
listen = "0.0.0.0:4320"
upstream_connections = 10          # a cap, not a count
max_carried_agents = 10000         # instance_uids one host behind it may bind
max_connections = 10000            # downstream connections held at once; 0 fails startup
package_cache_bytes = 10737418240  # the package cache's bound, 10 GiB
[gateway.tls]
cert_file = "gateway.pem"          # what this Gateway presents to its Agents
key_file = "gateway-key.pem"
client_ca_file = "client-ca.pem"   # the CA every downstream Agent's certificate chains to
# bootstrap_ca_file = "bootstrap-ca.pem"  # optional: relays enrolments, see below
```

A Gateway without `[gateway.tls]`, or without `client_ca_file`, is refused at startup, on a
loopback `listen` too. There is no plaintext Gateway. The downstream handshake requires a client
certificate that chains to `client_ca_file`, or to `bootstrap_ca_file` where it is set, so a peer
without one never reaches OpAMP.

Point the Clients behind it at this address instead of the Server's, as a `wss://` or `https://`
endpoint. Each of them still needs its client certificate. Nothing else about
them changes: the Server tells Agents apart by `instance_uid`, never by the connection that carried
them,
so an Agent behind a Gateway is as manageable as one in front of it. Both transports are served
downstream, so a polling Client works as well as a WebSocket one.

![An Agent talking to the Server through a Gateway: the Gateway fetches the revocation list, checks each report's binding, forwards it unchanged under its own certificate, routes replies and pushes back by instance_uid, and serves packages from its cache](../images/communication-gateway.png)

**Each Agent belongs to the host that first reported it.** An Agent's `instance_uid` is bound to
the host of the certificate of the first report for it — the host the certificate names
(`urn:opamp-fleet:host:<id>`), or, for a certificate an operator made without one, the host the
Server will give it at its first renewal, so its Agents stay bound across that renewal. A report
for an `instance_uid` bound to another host is not forwarded: over WebSocket it is dropped, over
plain HTTP it is answered `403`, and the log says so, the first five per host and minute one by
one, the rest counted into one line. So one host behind a Gateway cannot take over another host's
Agent, receive its configuration or its certificate, or speak in its name. The binding outlasts a
restart of the Gateway: it is written to the Gateway's directory before the report that made it is
forwarded (see [What a Gateway keeps on disk](#what-a-gateway-keeps-on-disk)). A host binds at most
`max_carried_agents` `instance_uid`s, and the Gateway at most 1 000 000; past either, a report for a
new one takes the place of that host's own least recently reported Agent that has neither a
connection nor an offer — never another host's — and when it has none, the report is not
forwarded and the log says so.

**A binding ends with its host's certificate.** The Gateway keeps, per host, the latest `notAfter`
among the certificates the host reported under. Once that has passed by the Gateway's clock, or
the revocation list the Gateway fetches names that certificate, every binding of the host ends,
with its connection and its offer, and the log names the host and how many went; the Gateway
checks at start, whenever it takes a new list, and once an hour. A report under an expired
certificate binds nothing. A host that keeps renewing keeps its Agents. So an Agent moved to a new
host behind the same Gateway is refused there until the old host's certificate expires; to free it
at once, revoke the old host's certificate, which ends every binding that host holds. A
certificate renewed through a Gateway is renewed with a renewal proof, which this Client always
sends; the Server refuses a request without one there.

### Connections, upstream and downstream

`upstream_connections` is a **ceiling**. Connections are opened as Agents appear, so a Gateway in
front of three Agents holds three, and each Agent stays on its connection while that lives. Any
connection carries any Agent: every one presents this Gateway's own certificate upstream, so
nothing the Gateway sends depends on which downstream peer an Agent came through.

`max_connections` caps the **downstream** connections the Gateway holds at once, 10 000 by
default; `0` fails startup. A connection counts from its accept until it closes. Past the cap:

- **A connection is answered `503`.** It completes its TLS handshake and gets a `Retry-After` of 1
  to 30 seconds, drawn at random, so the hosts behind a restarted Gateway come back spread out.
  The answer is HTTP/1.1 alone, and the connection closes after it. A peer that sends HTTP/2 there
  is closed without an answer.
- **At most 64 such answers run at once**, each from its accept until it closes. A connection past
  those 64 is closed right after its accept, before the handshake, with no answer.
- **The connections already open keep working.**
- **Each refusal is logged** with the peer's host, or with its address alone when it was closed
  before the handshake. It is counted in `opamp_fleet.gateway.refusals` under `connection_cap`.

A site larger than 10 000 connections behind one Gateway raises the key together with the
process's limit on open files.

The Gateway never waits for a downstream peer that reads slowly. Each WebSocket peer has a queue
of 64 Server messages. When it is full, the Gateway ends that peer's connection and drops the
message, and the other Agents on the upstream connection keep receiving theirs. The peer
reconnects with its backoff and sends a full status report, so the Server sends it what it missed.
Each such end is logged with the peer's host and the Agent. It is counted in
`opamp_fleet.gateway.refusals` under `slow_reader`. A reply to a plain-HTTP exchange is not
affected.

The upstream endpoint must be `wss://`, or `ws://` to `127.0.0.1` or `::1`. A polling connection
cannot carry the Server's pushes to the Agents behind a Gateway, and the configuration refuses it
at startup rather than leaving you to notice that configuration changes never arrive.

This mode composes with `[[supervisor]]` blocks: one host may supervise its own processes *and*
gateway for others.

### Enrolment through a Gateway

A host that reaches the Server only through a Gateway enrols through it. Give the Gateway the
public certificate of the Server's bootstrap CA, the file `[enrolment] bootstrap_ca_file` names on
the Server, and never its key:

```toml
[gateway.tls]
bootstrap_ca_file = "bootstrap-ca.pem"
```

A CA that is in both `client_ca_file` and `bootstrap_ca_file` fails startup naming both keys. A
peer whose certificate chains to the bootstrap CA alone is an **enrolling peer**, and the Gateway
relays one thing for it: a plain-HTTP report carrying its certificate signing request with the
bootstrap proof (see [Enrolment](#enrolment-the-first-certificate)) and nothing a member reports,
no description, health, configuration status, package statuses or connection-settings status.
The proof must embed, byte for byte, the certificate the peer presented in the handshake: a
request whose proof names another certificate is answered `403` and logged, so one bootstrap
certificate's holder spends no other's share at the Server. Anything else is answered `403` and
logged too, a WebSocket upgrade included, with a message that an enrolment through a Gateway is a
plain-HTTP exchange. The Gateway does not check the proof's signature; the Server does, and decides
the request as any enrolment: in an open window, against the queue and
its bootstrap certificate's share, and by an operator's approval, which mints a host of its own.
Outside a window the request is answered `Unavailable`, which the Client waits out. The request
binds nothing at the Gateway: its exchange is its route for its one reply, and it is offered
nothing and served no download. So once its certificate arrives, the host reports through the
Gateway as a member under its own `instance_uid`. The enrolling Client polls, so it collects its
certificate at its next request after the approval.

Point an enrolling host behind a Gateway at an `https://` endpoint. The Client enrols over plain
HTTP whenever its endpoint is `https://` and it holds no certificate the Server issued: it then
sends its request alone until the certificate arrives. Over `wss://` it enrols as before, which
reaches a Server directly but not through a Gateway. Switch it to `wss://` once it is enrolled, if
it should hear the Server's pushes at once. An enrolment through a Gateway behind another Gateway
is not relayed.

### The package cache

A Gateway delivers the packages the Server hosts to the Agents behind it, so that one artifact
crosses the Gateway's upstream link once instead of once per Agent:

- **What it fetches.** When the Gateway relays a package offer whose `download_url` is a path on
  the Server's download route — what the Server offers for every artifact — it fetches that artifact
  once, before any Agent asks, with this
  Client's own certificate. A request for it while that fetch runs is answered `503` with
  `Retry-After: 30`, which the Client behind the Gateway waits out (see
  [Where a download may come from](#where-a-download-may-come-from)). At most four fetches run at
  a time, and a fetch that falls below 64 KiB/s on average after its first minute is cut. The
  Server serves a Gateway's certificate only once the operator has marked its host as a Gateway;
  until then the fetch is refused and the log says so. Each fetch costs one request of the
  Gateway's rate at the Server; a `429` from it is waited out, and the fetch gives its slot back
  while it waits. A fetch whose body breaks off resumes by range, as a Client's download does,
  and the pace floor counts from each resumed request. A fetch that fails — refused,
  interrupted, or bytes that do not match — is not repeated by the Agents' requests, which are
  answered `404`, nor by the same offer relayed again; the Gateway fetches it again when the
  artifact newly appears in an Agent's offer.
- **What it does not fetch.** An offer with an absolute URL, which only a foreign Server would
  send, is left alone: the Client's own origin is the Gateway, and it refuses a download from any
  other.
- **What it holds.** Only bytes whose SHA-256 is the one the offer names: a download is staged,
  hashed as it arrives and renamed into place only when it matches. The Agent behind it still
  checks the hash and the signature itself before it installs anything.
- **Who receives it.** The Gateway serves the download route on its own `listen` address, behind
  the same handshake and revocation list as its OpAMP endpoint. A downstream Client is served an
  artifact only when the Gateway relayed an offer of it to an Agent carried over a connection whose
  certificate names the same host (`urn:opamp-fleet:host:<id>`) as the requesting certificate. It
  serves one range as the Server does: `bytes=<n>-` is answered `206` with the rest, a start at or
  past the end `416`, and any other range form `200` with the whole artifact. An
  Agent's `instance_uid` belongs to the host of the first report for it, as above; an offer
  relayed for it over another host's connection is not recorded, and the log says so. An offer
  relayed over a certificate that names no host serves nobody and is not fetched. Everything else is
  answered `404`, the same answer whatever the reason, and logged with
  the host, the certificate's serial and the path — the first five per host and minute one by one,
  the rest counted into one line.
- **Where, and how much.** `<state_dir>/gateway-packages`, owner-only, emptied of artifacts when
  the Gateway starts. `[gateway] package_cache_bytes` (default `10737418240`, 10 GiB; `0` fails
  startup) bounds
  what it holds and what it is fetching: before a fetch writes a byte it reserves the artifact's
  size. To make room it deletes artifacts no current offer names first, then the least recently
  used. An offered artifact deleted this way is fetched again by the next request for it, once per
  relayed offer. An artifact larger than `package_cache_bytes` or `max_artifact_size_bytes` is not
  stored and not delivered through the Gateway: the log names it, and the Agent behind the Gateway
  reports its download as failed. Raise `package_cache_bytes` before rolling out such an artifact
  behind a Gateway.

The offers the cache serves are kept in memory. After the Gateway restarts, an Agent whose install
is still under way re-draws its offer when it reconnects. One that already reported a failed
install and retries is answered `404` until the Server offers it another version; rolling out the
same version again does not re-send the offer.

How full the cache is shows in two gauges: [Watching a Gateway](#watching-a-gateway).

### How often a host behind it may be heard

The Server counts everything a Gateway forwards in one aggregate for all the hosts behind it. So
that one host cannot drain it for the others, the Gateway counts what each host sends in a bucket
of its own, sized as the Server sizes a host's:

```toml
[gateway.rate_limit]
messages_per_sec = 10  # tokens a host's bucket gains per second; 0 fails startup
burst = 300            # the bucket's capacity, a new one starts full; 0 fails startup
```

- **What is counted.** Every report on the downstream `/v1/opamp`, over a WebSocket and over plain
  HTTP, one it cannot decode, every download request and an enrolling peer's request take one
  token, as the Server counts them, before the Gateway
  reads a signing request, binds an `instance_uid`, looks at its package cache or forwards
  anything. The Gateway's own Supervisors and its upstream connection are not counted.
- **Whose bucket.** The host the downstream certificate names, or for a certificate that names
  none, the host the Server derives from its issuer and serial. Every connection, every
  `instance_uid` and a renewed certificate of one host take from the same bucket. An enrolling
  peer is counted by its address, an IPv6 one by its /64, since a bootstrap certificate may be one
  for the whole fleet.
- **Past the limit.** A report or an enrolment request is not forwarded and binds nothing. It is
  answered `Unavailable`, for the `instance_uid` it names, with a retry after 30 seconds, as the
  Server answers it; a WebSocket stays open. A download is answered `429` with `Retry-After: 30`,
  and the artifact is not read. The log says it once per host and minute, with the host and how
  many were refused.
- **How much memory.** The buckets live in memory, at most 1 000 000 of them; when the table is
  full a new host takes the place of the one heard from least recently.

The section is optional, and no value turns the limit off; any other key in it fails startup. A
host whose Agents legitimately send more needs it raised at each Gateway it reports through, and a
host that reports through two Gateways has a bucket at each.

### What a Gateway keeps on disk

Beside the artifacts of its package cache, a Gateway keeps the bindings of the Agents behind it in
`<state_dir>/gateway-packages/bindings`: each `instance_uid` with its host, each host's certificate
end, and the order in which the bindings were last reported. The file is a journal: a new binding
is appended and synced before the report that made it is forwarded, a removal is appended, the order
of reports at most once a minute and at shutdown, and the whole file is rewritten when the Gateway
starts and whenever it has grown to twice the bindings and hosts it holds. It is at most 512 MiB,
`0600` and owned by the Client's account on Linux and macOS, and lies under the state directory's
restricted ACL on Windows. The offers are kept in memory only (see above).

**When the file cannot be read, the Gateway carries no Agent.** At start the Gateway refuses a
file that is a link, is no regular file, on Linux and macOS is not `0600` or not owned by the
Client's account, is larger than 512 MiB, names a format or version this Client does not read, or
holds a line it cannot parse before its last, and one it cannot rewrite at start, as on a full
disk; a last line cut off without its newline, as a crash leaves it, is dropped. While it refuses
the file, the Gateway answers every WebSocket upgrade, every
plain-HTTP report and every download from the Clients behind it `503`, and still relays an enrolling
peer's one request. It does not change a file it cannot read — one it could read but not rewrite
may already have been replaced by a copy of the same bindings — and it logs why at start and once
an hour. The
Client's own connection and its Supervisors go on. To recover, look at why the file was refused,
then
remove it and restart the Client: the Gateway starts with no binding, and each Agent behind it is
bound again by the next report for it — by whichever host sends that report first, which is what the
file was protecting. A missing file is an empty one.

### What a Gateway does not do

- **It makes no authentication decision of its own.** A downstream peer is admitted by its
  handshake against `client_ca_file`, which must be the fleet's client CA, never a bootstrap CA,
  or against `bootstrap_ca_file` as an enrolling peer.
  The Gateway forwards no `Authorization` header: one a downstream peer sends is ignored, never
  refused, and nothing is sent upstream in its place. The one admission refusal it makes beyond
  its handshake is the Server's: it fetches the revoked certificates every 30 seconds and refuses a
  peer whose certificate is on that list with
  `401`. Until it has a list younger than 300 seconds — at startup, while its Server is away, or
  while the operator has not marked its host as a Gateway — it answers every peer `503`.
- **It never speaks for an Agent.** If a downstream Client disappears without sending
  `agent_disconnect`, the Gateway forwards nothing — inventing that message would tell the Server
  the Agent said something it did not. What makes such an Agent visible instead is the Server's
  staleness flag: the connection stays up, because it is the Gateway's, and the row reads
  **Connected + Stale**. It needs a heartbeat configured on the Agent to work, since staleness only
  applies to Agents that promised to report periodically.
- **It does not carry a downstream client certificate upstream.** Mutual TLS is per hop:
  `[gateway.tls]` verifies the Agents connecting here, and the identity presented to the Server is
  this Client's own, from the top-level `[tls]` or issued through the CSR flow.
- **It does not vouch for an enrolment.** It relays an enrolling peer's request, with the proof
  in it, once that proof names the certificate the peer presented, and the Server checks the
  proof and decides; a revoked bootstrap certificate is refused
  by the Server. Without `bootstrap_ca_file` its handshake refuses every bootstrap certificate.

### Watching a Gateway

A Gateway reports these besides the Client's own metrics, where the Server offers a metrics
destination. [Its own telemetry](#its-own-telemetry) defines each. Nothing is configured on the
Gateway; add the alert rules where the metrics arrive.

| Metric | Watch for |
|---|---|
| `opamp_fleet.gateway.connections` | the count nearing `max_connections` |
| `opamp_fleet.gateway.refusals` | `connection_cap` and `slow_reader` above, and the refusals of a host behind it |
| `opamp_fleet.gateway.downloads` | `refused` answers of the package cache |
| `opamp_fleet.gateway.cache.size`, `opamp_fleet.gateway.cache.limit` | the size nearing the limit, before artifacts stop fitting |
| `opamp_fleet.certificate.remaining`, `certificate.role` `gateway` | the certificate of `[gateway.tls]` nearing its end; nothing renews it |

The Gateway also logs a warning at start and once an hour once that certificate has less than a
sixth of its validity left.

## Supervisors: putting a process under management

Each `[[supervisor]]` block runs one Supervisor managing one local process, and appears to the
Server as its own Agent. Without any block the Client presents itself as a single Agent and manages
nothing.

**`collector` and `command` know nothing about the agent they run**, so their blocks say
everything: `collector` for an OpenTelemetry Collector, and `command` for any other process — a
**Foreign Agent** that speaks no OpAMP.

**Every other kind is a wrapper**, knowing one agent's program, its layout on each platform and its
invocation, so its block says which host runs it and little else. Each has a `type = "…"` section
below.

A new kind of process means a new plugin, not a change to the core.

### The Server can manage the set

The `[[supervisor]]` blocks are the fleet-manageable half of `supervisor.toml`. A
Configuration typed for the Client itself — `service_name = "supervisor"` —
carries `[[supervisor]]` blocks in its body, and a Client its Deployment releases it to applies them
as its new set:

- **Only the blocks are read.** Every other top-level key in the offered document is ignored —
  the endpoint, the client identity, the state directory stay the host's, and can never arrive over
  the wire. You may roll out a full `supervisor.toml`-shaped document; exactly its supervisor half
  takes effect. A duplicate `name` fails the offer, as it would fail the file. The one exception
  is `[logging] level`, which raises the log level for a while and is never written
  ([Raising the log level from the Server](#raising-the-log-level-from-the-server)).
- **The apply is a diff, keyed by `name`.** Removed and changed Supervisors are stopped, the
  merged file is written, changed and added ones are started from it. An unchanged Supervisor's
  process is not touched — a fleet-wide change to one collector does not cycle its neighbours.
- **A removed Supervisor is purged**. Once the rewritten file no longer names it, its
  whole directory `<supervisor_dir>/<name>/` is deleted — identity, written configuration,
  staged packages, and the Client-owned program — by way of a tombstone
  ([one directory per Agent](#one-directory-per-agent)). A changed Supervisor restarts under its
  name and keeps its directory; the program itself is
  never touched. Removal is destructive on the host: re-adding the same name later starts a
  genuinely fresh Agent, restoring service, not history.
- **`supervisor.toml` stays the single truth.** The blocks are written into the file itself,
  surgically: your comments, ordering, and formatting outside them survive. A Client restarting
  offline starts the Server-delivered set, because it is in its file.
- **The outcome is a status, not a silence.** The Client acknowledges `APPLYING`, then `APPLIED`
  once the file is written and the starts are issued — or `FAILED` with the reason when the
  offer does not parse, a block does not validate against this host's globals, or the write
  fails (then nothing is applied and the running set stays in force). A body that is not TOML —
  say, a Collector YAML typed for the Client by mistake — is refused the same way.

A Client whose Server never rolls such a Configuration out runs its locally written blocks
exactly as before. Note that once one applied, the Server's set is authoritative, unless
`server_manages_set = false`
([Keeping the Supervisor set on the host](#keeping-the-supervisor-set-on-the-host)).

**A local edit lasts until the Server answers.** At each start, the Client compares the
`[[supervisor]]` blocks with the set the Server delivered last:

- It compares the blocks as it reads them. A comment, other formatting or another order of the
  same blocks is no difference.
- On a difference, the Client logs a warning that lists each Supervisor whose block changed
  (`changed`), was added (`added`) or is gone (`gone`). It runs the blocks of the file. The audit
  record notes `supervisor_set.edited`.
- The Client then reports no applied set. The Server's next offer, even of the same set, is
  applied, and the blocks that differ are written back. A Supervisor that only the file named is
  removed, and its directory with its identity is purged.

An edit made while the Server is down holds until the Client reconnects. An edit made while the
Client runs is found at the next start. To keep an edit, set `server_manages_set = false`. A
Supervisor listed in `remote_config_disabled` keeps its block too: a set that carries it with
another block fails. A set without it still removes it.

### Keeping the Supervisor set on the host

A host whose Supervisors only its operator should add, change or remove takes no set from the
Server:

```toml
[supervisors]
server_manages_set = false   # default true
```

The key is read from this file only, and the Server never writes `[supervisors]`. A change takes
effect when the Client next starts.

- **What the Server sees.** The Client's own Agent declares neither `AcceptsRemoteConfig` nor
  `ReportsRemoteConfig`, so the Server offers it no set, whatever a rollout is aimed at. Everything
  else it declares stays, self-update included: it still reports its status, its health and this
  file as its effective configuration, takes connection settings, and takes a signed Client
  package where `[packages] self_update` consents. A set that arrives anyway is not stored, not
  applied and
  not answered; the Client logs one warning per hash.
- **The blocks stay yours.** Nothing in this file is rewritten when you set the key. Every
  `[[supervisor]]` block runs as written, **including blocks a set the Server delivered earlier
  wrote**, and from then on only you change them. Review the blocks before you switch the key off.
- **What happens to a set delivered earlier.** At start the Client deletes the `remote-config.pb`
  in its `state_dir` first, then the unchanged copies of that set's entries in
  `<state_dir>/config/`, and logs the stored hash. Nothing runs on those files, so one that cannot
  be deleted is a warning and the Client starts; it is not reported either way.
- **Supervisors are not affected.** Each Supervisor's Agent keeps taking its own configuration
  unless it is named in `remote_config_disabled`. With both set, the Server can no longer remove a
  listed Supervisor and add the same agent under a name that is not listed.
- **What the key holds, and what it does not.** It holds against the Server only while every
  Supervisor whose configuration language can run commands as the Client's account — a command
  an agent's configuration names, or whatever the configuration a `command` Supervisor's program
  reads makes it run — is named in `remote_config_disabled`. Otherwise the Server can configure
  such a Supervisor to rewrite this file, and the key changes at the next start. Where a
  [process account](#managed-processes-under-a-process-account) is registered, those commands run
  under it, and it cannot write this file. A signed Client build
  can still replace the Client itself where `[packages] self_update` consents, and that build reads
  the
  key.
- **Switching it back on.** Set the key to `true`, or remove it, and restart the Client. Its own
  Agent declares both capabilities again, reports no hash — unless that earlier start warned that
  it could not remove `remote-config.pb` itself — and is offered whatever set is released to it. The
  first set it applies replaces every `[[supervisor]]` block, yours included,
  and purges each Supervisor it removes.

### Switching remote configuration off for one Supervisor

Some agents should not take their configuration from the fleet: one whose configuration language
can run commands, such as an entry that runs a program, or whatever the configuration a
`command` Supervisor's program reads makes it run, or one another system already configures. Name
them in `[supervisors]`:

```toml
[supervisors]
remote_config_disabled = ["otelcol"]   # Supervisor names, by their block's `name`
```

The key is read from this file only. The Server never writes `[supervisors]`, so a Supervisor set
that removes a listed block and delivers it again under the same name gets a Supervisor that is
still listed. Each value must be a valid Supervisor name, or the Client does not start. A listed
name that no block carries yet is a startup notice, not an error, since the block may arrive later
from the Server. The switch covers Supervisors only: a listed name equal to the Client's own
`name` earns a notice that the Client's own Agent is not covered. That Agent takes its Supervisor
set unless `server_manages_set = false`
([Keeping the Supervisor set on the host](#keeping-the-supervisor-set-on-the-host)).

- **What the Server sees.** A listed Supervisor's Agent declares neither `AcceptsRemoteConfig` nor
  `ReportsRemoteConfig`, so the Server offers it no configuration, whatever a rollout is aimed at.
  It still restarts on command and still takes signed packages. A configuration that arrives anyway
  is not stored, not written, not applied and not answered; the Client logs one warning per hash.
- **What it runs on.** The files you place in `<supervisor_dir>/<name>/config/`, under the names its
  kind reads: any unroled file for `collector`, whatever its `args` name for `command`, and the
  names its section below states for a wrapped kind. Roles go into `.supplementary`, one
  `<file> <role>` per line. Nothing else writes into that directory while the switch is on.
  Without such a file a `collector` waits and says so, and a wrapped kind does what its section
  states.
- **The block stays yours.** A delivered block for a listed Supervisor must repeat its running
  block exactly, every key included, whatever `delivered_args` and `delivered_env` allow. A
  delivered block that adds a listed Supervisor carries only `type`, `name` and the key naming its
  program where the kind does not name its own: `binary` for `collector`, `command` for `command`,
  and nothing more for a wrapped kind. Otherwise the whole set is refused before
  anything stops. Any other key would be remote configuration by another route: a Collector reads
  a whole configuration from `--config=yaml:…` or an environment variable.
- **What happens to a configuration delivered earlier.** When a listed Supervisor starts, the
  Client deletes the `remote-config.pb` in its directory, and from `config/` each file that stored
  configuration wrote whose content is unchanged, `.supplementary` included. A file you edited
  since, or added yourself, stays; the log names the kept files. A `remote-config.pb` that cannot
  be read is deleted and `config/` is left as it is, with a warning that it may still hold files
  the Server wrote. The Supervisor then reports no configuration status and no hash. When a file
  that has to go cannot be read or deleted, the Supervisor does not start; at Client startup that
  stops the whole Client with an error naming the Supervisor, so it fails closed rather than run
  the Server's configuration under the switch.
- **Switching it back on.** Remove the name and restart the Client. The Agent declares both
  capabilities again, reports no hash, and is offered whatever is released to it. The first
  configuration it stores replaces every file in `config/`, yours included, so move anything you
  want to keep before switching back.

The switch binds a name, not an agent: while the Server manages the set, it can remove a listed
Supervisor and add the same agent under a name that is not listed. Set `server_manages_set =
false` as well to close that. A change to the list takes effect when the Client next starts.

### Keys every block accepts

| Key | Default | Meaning |
|---|---|---|
| `type` | — | `"collector"`, `"command"`, or a wrapped kind's type — one section each below. Required. |
| `name` | — | This Agent's `service.instance.name` — your name for it — and the directory name it owns. Required; 1–32 lowercase letters, digits, and `-`. Must be unique in the file. A Managed Process can never overwrite it. |
| `service_name` | the program's file name | This Agent's `service.name`: the Agent **type** it presents. A Managed Process never overrides it: a type the process reports — a Collector with the `opampextension` states the `dist.name` it was built with — is dropped and named in a warning, so set this key to present that value as the type. Unlike `name` it may be a reverse FQDN, as the protocol recommends; only an empty value is refused. |
| `endpoint_port` | `0` (ephemeral) | The port of the Supervisor Endpoint on `127.0.0.1`. The endpoint always comes up; pin the port when something is meant to connect to it. |
| `stop_timeout_secs` | global `[supervisors]` value | Graceful-stop budget before the process is killed. **Unwrapped kinds only.** |
| `apply_grace_secs` | global `[supervisors]` value | How long a restarted process must survive before a received configuration is acknowledged `APPLIED`. `0` acknowledges on start. **Unwrapped kinds only.** |
| `retain_previous_secs` | global `[updates]` value | How long the version a successful update supersedes is kept before deletion. `0` deletes it on success. **Unwrapped kinds only.** See [Package updates: rollback and retention](#package-updates-rollback-and-retention). |
| `program_path` | unset | Where the program sits *inside* a package that is a whole directory tree, e.g. `bin/fluent-bit`. Unset means the package is a single file. **Unwrapped kinds only** — a wrapper knows its own tree. See [Agents that are more than one file](#agents-that-are-more-than-one-file). |

#### Wrapped and unwrapped kinds

`collector` and `command` know nothing about the agent they run, so their blocks say everything.
Every other kind is a **wrapper**: it knows its agent's program, its layout and
its invocation, so its block says which host runs it and little else — two lines.

A key a wrapper supplies is **refused by name** rather than silently overridden, and the message
says what supplies the value now. The same check runs on a Supervisor set the Server offers, so a
block that would not work is refused *before* any running process is touched.

This Client reports the kinds it was compiled with as attributes of its own Agent — one key per
kind, `supervisor.kind.collector = "true"` — so a Supervisor set can be aimed, by the Selector of
the Deployment that holds it, at the Clients that can actually run it.

The published build carries every kind. Each wrapper is a Cargo feature named after its `type`, so
a build for hosts that run only some of them leaves the others out:

```sh
cargo build --release -p fleet-agent --no-default-features --features <type>
```

`collector` and `command` are always there. A block naming a kind the build does not carry fails
startup, and an offered set naming one is refused, as an unknown `type` naming the kinds that are
there. Such a build carries the same Agent type as the full one, `supervisor`, and a Package is
identified by type and version alone, so its hosts take the full build at their next self-update.
Withdraw the consent on them (`self_update = false` under [`[packages]`](#packages)) and update
them through their own channel. A full-build host that took the smaller one keeps running it,
reporting fewer kinds, or, when one of its blocks names a
kind the smaller build lacks, fails its start and rolls back.

#### Timing is the fleet's, then the agent's

Three keys describe *time*, and all three are the deployment's policy first:

```toml
[supervisors]
stop_timeout_secs = 10   # graceful-stop budget before the process is killed
apply_grace_secs = 3     # how long a restart must hold before an apply is acknowledged

[updates]
retain_previous_secs = 86400
```

A **wrapped kind corrects them** where its agent's own behaviour demands it.
Only a block of an **unwrapped** kind may state its own, because there no kind
exists to hold the value.

#### Keys that were removed

Each fails at startup with a message saying what to do instead, and each is refused the same way in
a set the Server offers:

| Key | What answers it now |
|---|---|
| `package` | the Server aims packages by a Deployment's Selector |
| `accepts_packages` | every Agent's program path decides |
| `working_dir` | the process starts in the directory its program lives in |
| `reload_signal` | a kind that knows the agent holds it; an unwrapped agent applies by restarting |
| `[supervisor.attributes]` | a Server label, keyed by the Agent's `instance_uid` |

### `type = "collector"`

| Key | Meaning |
|---|---|
| `binary` | The Collector program, named by a bare file name. See [How a block names its program](#how-a-block-names-its-program). |
| `args` | Extra arguments, appended **after** the `--config` flags the Supervisor builds — with [placeholder expansion](#path-placeholders). |
| `[supervisor.env]` | Additional environment for the Collector process — the natural home for a value the config reads as `${env:VAR}`, e.g. a per-host endpoint. Expanded through the same placeholders. |

The Supervisor writes every received config-map entry into its own `config/` directory under the
Configuration's name and passes each **unroled** entry as its own `--config`; a `supplementary`
entry is written but never passed. A change restarts the Collector so it re-reads them.
The version is probed once with `--version`, so even a Collector without the extension reports one.

Prebuilt Collector distributions are published on the
[collector releases page](https://github.com/open-telemetry/opentelemetry-collector-releases/releases),
one `.tar.gz` per platform — ready to upload as a package as they are; the
[rollout walkthrough](rollout.md#2-build-the-artifact) shows the download and what to check before
uploading. Mind the member name: the binary inside is called after the distribution
(`otelcol-contrib`, `otelcol`), and `binary` must say the same.

A Collector **with** the `opampextension` reports its own description, health, and effective
configuration through the Supervisor Endpoint instead of being watched from outside. Of its
description, only its `service.*` attributes reach the Server, and not its type (see
[`[attributes]`](#attributes)): the Agent's type is the block's `service_name`, else the program's
file name, and a `dist.name` that differs is named in a warning in the Client log. The extension
ships only in the Contrib distribution. Pin `endpoint_port` and make sure the configuration the
Server distributes carries the extension pointing at it:

```toml
[[supervisor]]
type = "collector"
name = "otelcol-contrib"
binary = "otelcol-contrib"
endpoint_port = 4321
```

```yaml
extensions:
  opamp:
    server:
      ws:
        endpoint: ws://127.0.0.1:4321/v1/opamp
        headers:
          Authorization: "Bearer ${env:OPAMP_SUPERVISOR_TOKEN}"
        tls:
          insecure: true
service:
  extensions: [opamp]
```

The endpoint admits only the process its Supervisor started: at every start the Supervisor makes a
new token, hands it to the process as `OPAMP_SUPERVISOR_TOKEN`, and answers any connection without
`Authorization: Bearer <token>` with `401`. Another program on the host therefore cannot report in
the Collector's name. A Collector configuration without the header loses its own reports, not its
supervision.

A Collector **without** the extension needs no `endpoint_port`: the endpoint still comes up on an
ephemeral port, and nothing ever connects to it. The Agent type is the block's either way:
`service_name`, or the program's file name when it is left out.

```toml
[[supervisor]]
type = "collector"
name = "otelcol"
binary = "otelcol"
service_name = "otelcol"
```

### `type = "command"`

For a Foreign Agent — anything that speaks no OpAMP and is brought into the fleet by translating its
lifecycle into the protocol.

| Key | Meaning |
|---|---|
| `command` | The program, named by a bare file name. See [How a block names its program](#how-a-block-names-its-program). |
| `args` | Its arguments, verbatim — apart from [placeholder expansion](#path-placeholders). |
| `[supervisor.env]` | Additional environment for the process. |
| `version_args` | Arguments that make the program print its version, e.g. `["--version"]`. The program is invoked once with exactly these, and the first SemVer 2.0.0 version in its output becomes the Agent's `service.version`. Opt-in, because a Foreign Agent's version flag is its own convention. **They are also the preflight**: a package's staged program is run with them before what runs is stopped, and a non-zero exit refuses the package with the program's own message — so a build this host cannot run costs a refusal instead of a stop, a swap, a failed start and a rollback. |

The process starts in **the directory its program lives in** — this Supervisor's own `program/`, or
the tree root for a tree package. There is no `working_dir` key: the old default was whatever
directory the service manager left this Client in, usually `/`, which nobody chose.

There is no `reload_signal` key either. Whether a program re-reads its configuration on a signal is
the program's own convention, and a wrong value here is the one that stays invisible — a signal the
process ignores looks exactly like an apply that worked. An agent under this kind therefore applies
a configuration **by restarting**; an agent whose in-place reload is worth having is an agent worth
a kind of its own.

The Supervisor writes the received configuration entries the same way a Collector's does, but it
cannot know what to do with them — a Foreign Agent reads its own configuration file. So you point it
at the written entry with its own flag, and the Supervisor restarts the process on a change so it
re-reads it:

```toml
[[supervisor]]
type = "command"
name = "fluent-bit"
command = "fluent-bit"
args = ["-c", "${config_dir}/fluent-bit-conf"]
version_args = ["--version"]
[supervisor.env]
FLB_LOG_LEVEL = "info"
```

Here `fluent-bit-conf` is the *name of the Configuration on the Server* — that is what the entry
file
is called.

## How a block names its program

`binary` and `command` take a **bare file name** — `otelcol-contrib`, not a path. It names a file in
`<supervisor_dir>/<name>/program/`, a directory this Client creates and owns, which is what lets the
Server replace what is in it. Every Agent therefore consents to package updates, and declares
`AcceptsPackages` while [`[packages] verification_key`](#packages) is set.

Anything with a path separator in it — `/usr/local/bin/otelcol`, `./x`, `bin/x` — is a startup error
naming the rule, rather than a guess. A program the machine's package manager installed is not
something this Client supervises; to bring one under management, repack it as a package and deliver
it from the Server.

One thing to know about a bare name: it is **not** searched for in `$PATH`. It names a file in that
one directory, and the first copy arrives by package like every later one.

The startup log states, per Supervisor, which program it resolved to.

## Path placeholders

A Foreign Agent is told where its configuration is *through its own command line*, and an absolute
path written there drifts the moment `supervisor_dir` moves or the Supervisor is renamed —
silently, because the process then starts happily on a file nobody writes to. Two placeholders
close that, in a Supervisor's operator-written strings — a `command`'s `args` and
`[supervisor.env]`, and a `collector`'s `args` and `[supervisor.env]`. A wrapped kind builds its own
paths and needs no placeholder:

| Placeholder | Expands to |
|---|---|
| `${supervisor_dir}` | `<supervisor_dir>/<name>` — everything this Supervisor owns |
| `${config_dir}` | `<supervisor_dir>/<name>/config` — where the received configuration's entries are written |

Three rules go with them:

- **Any other `${…}` is passed to the process untouched.** A Foreign Agent's own configuration
  language may use the same syntax — Fluent Bit's does — and a Client that ate or refused those
  would break a working deployment to catch a typo. The flip side is that a *misspelled* placeholder
  (`${config-dir}`) is handed over rather than refused, unlike an unknown TOML key.
- **The program itself is never substituted**, in `binary` or `command`. It is a bare file name in a
  directory this Client owns, so there is no path to expand — and what a block runs must be readable
  in the file itself.
- **Expansion happens once, at startup.** None of these paths change while the Client runs.

## Package updates

Every Supervisor accepts packages while `[packages] verification_key` is set, and the Server
offers it one built for the Agent type it reports, released through the Deployment that claims it,
with the signature of the entry for its platform — so a Supervisor reporting `promtail` is never
handed the Collector's
binary, whatever anyone forgot to aim. What then happens on the host:

1. The artifact is **streamed to disk** in that Supervisor's `packages/` directory — never held in
   memory — over TLS 1.3, from this Client's own Server origin and nowhere else (see
   [Where a download may come from](#where-a-download-may-come-from)). A connection that breaks
   off resumes by range up to 5 times.
2. It is **verified** before anything is unpacked: the content hash, and the Ed25519 signature
   against `[packages] verification_key`, always. An offer without a signature is refused before
   anything is downloaded, and an invalid signature refuses the artifact.
3. It is **unpacked** when it is a `.tar.gz`, a `.7z`, or a `.zip` — the one regular file whose
   file name matches the configured program, or, for a kind that names where its archive holds
   the program, the one at that place, so an upstream release can be uploaded exactly as
   published. A directory, a link or a 7z anti-item of that name is never the member, and an
   archive holding the program more than once is refused, naming each place. An encrypted `.7z`
   opens with `[packages] archive_key`; an encrypted `.zip` is refused, because encryption is
   what `.7z` is for. A bare program artifact is moved into place rather than copied.
4. It is **swapped** over the program in `program/`, the process restarted, and the new version
   **health-gated** on `apply_grace_secs` — one that will not stay up is **rolled back**.
5. Progress is reported throughout: `Downloading` (with percent and bytes per second, repeated every
   5 s, so a transfer of hundreds of megabytes stays distinguishable from a stuck install), then
   `Installing`, then `Installed` or `InstallFailed`.

[The rollout walkthrough](rollout.md) runs this end to end, from packing the artifact to watching it
land.

One limit worth knowing before you plan a rollout: only a **top-level** package is installed. An
addon is something a Supervisor has no way to apply, so it is refused with `InstallFailed` rather
than written over the binary it was meant to extend.

### A Supervisor never goes back

A signature binds an artifact to its version, but says nothing about how that version orders
against another, and an old build stays validly signed forever. So before anything is downloaded a
Supervisor refuses an offer:

- for another Agent type than its own;
- whose version is not SemVer 2.0.0 (`1.19`, `24.04.1`, `nightly`);
- whose version is below the one its `installed-package.json` names;
- whose version is below the **high-water mark** of its Agent type: the highest version this
  Client has ever installed for that type.

An offer equal to either is taken. Each refusal is reported in the Agent's package status, naming
the offered version and the one it was compared against.

The marks live in `<state_dir>/package-high-water.json`, a JSON object from Agent type to version,
written owner-only. They are kept per Agent type, not per Supervisor, so every Supervisor of a type
on this Client shares one mark, and removing a Supervisor and adding it back — under its old name
or a new one — does not reset it: the purge deletes the Supervisor's directory and never this file.
A mark rises when a Supervisor reports a package `Installed`, after its apply grace; a failed apply
and its rollback move nothing. At every start each Supervisor's installed record raises its type's
mark again, so a Client upgraded from a release without the file, or one whose file was deleted,
starts with the marks its Supervisors already run. An installed record whose version is not SemVer
is dropped at startup with a warning; the program keeps running, and the Agent reports no version
for it.

A mark file that exists but does not parse, or that maps a type to a value that is not SemVer, is
never read as empty: the startup logs an error naming it, and every Supervisor package offer is
refused, naming the file, until you repair or delete it. The connection, the configurations and the
Client's own update are unaffected. The Client's own Agent keeps no mark: its floor is the binary
that runs, or the signed floor of its type where that is higher
([Updating the Client itself](#updating-the-client-itself)).

**Only the host lowers a mark.** To move a Supervisor to an older version on purpose: stop the
Client, remove that type's entry from `package-high-water.json` (or delete the file, which resets
every type no remaining record names), delete `installed-package.json` of every Supervisor of that
type, and start the Client. The path that needs no host access is to publish the old content as a
new, greater version.

### A signed floor

The mark only knows what *this* host installed, so an old build the operator once signed under a
version above it — a long-ago `2.0.0-rc.1` while the fleet runs `1.9.4` — is still taken by a host
that never ran it. A **floor** closes that: the operator signs, per Agent type, the version below
which nothing of the type is taken any more (`opamp-fleetctl package floor`, see
[the tools](tools.md#packing-and-signing)), and stores it on the Server.

The Client fetches the floors from its endpoint — the Server, or the Gateway it sits behind — on
its first reply after starting, once an hour, and before it decides a package offer when its last
fetch is more than a minute old. Behind a Gateway it fetches the Gateway's copy, which the Gateway
refreshes from its Server when it starts and once an hour: a new floor reaches it only after the
Gateway's next fetch, and while the Gateway's fetches fail it keeps the floors it holds. It verifies
each against `[packages]
verification_key` and keeps, per Agent type, the highest that verifies in
`<state_dir>/package-floors.json`, owner-only. A floor that does not verify, or that is lower than
the one kept, is ignored and logged; a fetch that fails keeps the floors held, and offers are
decided against them:

- a Supervisor refuses an offer whose version is below its type's floor before anything is
  downloaded, and reports the package `InstallFailed`, naming the version and the floor. The floor
  stands beside the high-water mark; the stricter one decides. An offer of the package it already
  runs is answered as installed, even below the floor;
- the Client's own update refuses a version below the floor of its own Agent type before the
  downloaded build is staged.

**What is installed stays.** A Managed Process whose installed version lies below its floor keeps
running, and so does the Client; a Supervisor's Agent says in its health that it runs below the
floor, naming both versions, until it takes an offer at or above it. The Client's own Agent says
nothing of it: its next update at or above the floor replaces the running build. A rollback after a
failed update puts the predecessor back whatever the floor says.

A floor file that exists but does not parse, or that maps a type to a version that is not SemVer,
is never read as empty: every package offer, the Client's own update included, is refused, naming
the file, until you repair or delete it. A floor kept once is not verified again when the file is
read, so a later change of the key does not undo it.

**Only the host lowers a floor.** Removing a floor on the Server only stops serving it to the
Clients that have not kept it. To take a Client below a floor: stop it, remove that type's entry
from `package-floors.json` (or delete the file), and start it. The path that needs no host access
is to publish the old content as a new, greater version.

### Package updates: rollback and retention

What happens when step 4's health gate is *not* passed:

- **A failed update rolls back to the version it replaced** — but only when there *is* one. A
  **first** install with nothing behind it is not rolled back to nothing: the verified program is
  **kept in place** and reported `InstallFailed`, so `program/` never goes empty and the Server does
  not re-offer the same artifact in a loop.
- **A failed package is not installed again after a restart.** When an install fails or an offer
  is refused, the Supervisor records the offer in `package-echo.json` in its own directory. It
  writes the file before it reports the failure. Every start then reports the package
  `InstallFailed` with the recorded error, beside the version it still runs. It also tells the
  Server that the offer is answered, so the Server does not offer it again. An offer of another
  package set, or a successful install, removes the file. An unreadable file is ignored with a
  warning.
- **A program that keeps failing to start is held, not restarted forever.** After a few attempts in
  a row the Supervisor stops trying and waits for a change — a new configuration, a new package, or
  a restart — rather than spinning (which would hammer the Server with re-downloads). A rolled-back
  predecessor that also will not start is held the same way. The Agent reports it plainly
  (`not restarting: the program keeps failing to start`).
- **A successful update keeps the version it superseded for a window, then deletes it**, so an
  operator has a fallback if the new version proves subtly wrong. The window is
  `retain_previous_secs`: global in `[updates]`, **one day** by default, overridable in a block of
  an unwrapped kind and by a wrapper that has a reason to. `0` deletes on success. Each Supervisor
  keeps at most the immediately previous version.

```toml
# Global default for every Supervisor (one day shown; the built-in default):
[updates]
retain_previous_secs = 86400
```

## Agents that are more than one file

An executable plus the shared objects it loads — Fluent Bit is the usual example — is delivered by
naming where the program sits inside the package:

```toml
[[supervisor]]
type = "command"
name = "fluent-bit"
command = "fluent-bit"            # bare: consent, exactly as everywhere else
program_path = "bin/fluent-bit"   # where the program sits inside the package
args = ["-c", "${config_dir}/fluent-bit-conf"]
```

With `program_path` set, the whole archive is unpacked into
`<supervisor_dir>/<name>/program/tree/`, keeping its own structure, and the program is
`program/tree/bin/fluent-bit`. Without it, nothing changes: one member, one file, as before.

**The path is matched from its end.** An upstream release wraps everything in a version-named
directory — `fluent-bit-3.1.0/bin/fluent-bit` — and that prefix is dropped, so `bin/fluent-bit`
keeps being right at the next release instead of naming a version. If it matches several members
the install is refused and they are listed; write more of the path to say which.

**The tree that was running is kept whole** as `program/tree.rollback` until the new one has
survived `apply_grace_secs`, and put back whole if it has not — a rollback of half a tree would run
nothing.

What an archive may contain is checked before anything is written, and one bad member refuses the
whole archive:

| Refused | Why |
|---|---|
| a member with `..` in its path, or an absolute path | It names somewhere outside the directory being unpacked into. |
| a symbolic or hard link, except an absolute link the Supervisor's kind names by its exact path and target | What it points at is not where it sits, which is the one thing a path check cannot judge. A kind that names one keeps it in a `.tar.gz` tree only, and nothing may sit at or beneath it. |
| more than 10 000 members, or more than 2 GiB unpacked | An archive that expands without end. |

Members outside the program's own directory — a `LICENSE` beside the wrapper — are not written, and
the count is logged rather than passed over in silence.

Two more things worth knowing. **A `.tar.gz` carries file modes and is the right format for a
tree** on Unix; a `.7z` and a `.zip` are opened too, but both store Windows attributes rather than
Unix modes, so only the program is made executable and a helper binary beside it would not be —
which costs nothing for a tree that runs on Windows.

## Updating the Client itself

The Client is always its own Agent, so the Server can always see which version a host runs. Letting
the Server *replace* that version is a consent that stands by default. It takes one package, named
after this Client's own Agent type, `supervisor`:

```toml
[packages]
self_update = true                 # the default
verification_key = "<hex-encoded Ed25519 public key>"
probation_deadline_secs = 1800     # the default: a new version has 30 minutes to commit
rollback_retry_secs = 21600        # the default: a rolled-back version is tried once more after 6 h
```

Self-update requires an installed service, because the service manager performs the restart. This
section follows one update from its offer to its end:

1. [Which offers it takes](#which-offers-it-takes)
2. [From the offer to the switch](#from-the-offer-to-the-switch), with the waits that hold it
3. [Probation: commit or rollback](#probation-commit-or-rollback)
4. [After a failure: the echo and the one retry](#after-a-failure-the-echo-and-the-one-retry)
5. [Going back to a version before 0.8.9](#going-back-to-a-version-before-089)

Two more sections say [which version it reports](#the-version-it-reports) and how to
[publish a release as a Package](#publishing-a-release-as-a-package).

### Which offers it takes

The consent takes effect only while `verification_key` is set, and the artifact must
carry a signature that verifies against it. An offer without a
signature, or with one that does not verify, is reported `InstallFailed` and nothing is staged. An
offer older than the running version is refused too: a signature carries no ordering, so an old
release stays validly signed forever. So is a version that is not SemVer, and one below the floor
the operator signed for `supervisor` ([A signed floor](#a-signed-floor)).

An offer under any other name is refused and reported, never applied. That is one of two independent
guards, and it is the one on this side of the wire: the Server will not offer a package built for
another Agent type either, and this Client's type is the constant `supervisor`, compiled into the
binary and not configurable — which is why the Package that carries the Client is typed with it. The
Agent type *is* the name a
Package carries on the wire, so the two cannot drift apart.
Neither guard replaces the other — an operator who types a Collector artifact as `supervisor` gets
past the Server, and this name is what is left.

### From the offer to the switch

On an accepted offer the artifact is downloaded and verified like any other. It is staged as a new
version *beside* the running one in the install layout. The Client then runs
`supervisor self-check` on it, before the `current` pointer moves. That asks two things at once:
does this binary run at all on this host, and is it an OpAMP Fleet Agent at the version offered.

**It waits while something else is under way.** The Client holds a verified artifact while one of
these lasts. Its package stays `Installing`, and its message names the first that applies, in this
order:

| Message | The Client holds the update while |
|---|---|
| `waiting for the probation of <version>` | the version it runs is still on probation, as when a hotfix follows a release |
| `waiting for the install of <supervisor>` | a Supervisor still installs a package of its own |
| `waiting for the apply of <supervisor>` | a Supervisor reports its configuration `APPLYING` |

- Once nothing holds it, the self-update goes ahead after the Server's next reply.
- A Configuration or a package that arrives meanwhile is handled as usual. The self-update waits
  for it too.
- A Supervisor removed from the set, or one whose supervision has ended, holds nothing.
- The wait for a probation lasts up to `probation_deadline_secs`. A version that rolls back
  installs nothing it held. The previous version reports the rollback, and the Server offers the
  held version again as its rollout decides.
- A run that ends while the self-update waits installs nothing, and the Server offers it again.
- The other way round, a Supervisor's package verified after the self-update has moved `current` is
  not installed. The Server keeps offering it, and the new version installs it.

**Then it switches.** The Client writes a marker, `update-marker.json` in `state_dir`, and moves
`current`. The audit record notes `self_update.staged`. The process then shuts down exactly as an
ordinary stop does: Managed Processes stopped gracefully, the goodbyes sent. It exits and asks the
service manager for the restart; it does not restart itself.

### Probation: commit or rollback

The new version starts on probation. The marker carries it across every restart. It holds the time
of the switch and each Supervisor whose program was healthy at the switch.

**The new version commits** once both of these hold:

- the Server has replied to it;
- each Supervisor the marker names, and still in the set, reports healthy again.

Until then its package stays `Installing`. A Supervisor already down at the switch is not named and
holds nothing. A named Supervisor that the Server removes from the set no longer counts. On the
commit the package reports `Installed`, and the audit record notes `self_update.committed`.

**The new version rolls back** to its predecessor in two cases:

- **It does not stay up.** Each start counts as an attempt, and a run that ends in a
  [panic](#when-the-client-panics) is a failed one. After three attempts it rolls back.
- **It does not commit in time.** It has `[packages] probation_deadline_secs` from the switch,
  30 minutes by default. A restart does not reset the deadline. Past it, the version points
  `current` back and exits as for an update.

The previous version then starts and reports the package failed, with the cause:

- `the new version <version> did not stay up after 3 attempts` after its attempts;
- `did not reach the Server within <n> s` when no reply came by the deadline;
- `its Supervisors <names> were not healthy again within <n> s` when a reply came, but the named
  Supervisors were still down.

The marker records the reply and the Supervisors still down. It also records the rollback before
`current` moves back. So the cause survives a restart, and a crash in the middle of the rollback.
Every rollback counts with `update.outcome` `rolled_back` in `opamp_fleet.self_update.results`. The
`reason` of the `self_update.rolled_back` entry in the audit record carries the same text.

**A Server outage longer than the deadline rolls hosts back.** A host updated during a rollout that
cannot reach the Server for 30 minutes rolls back, though the build was fine. The retry below takes
it to the new version once more after six hours. Raise `probation_deadline_secs` where outages of
that length are routine.

### After a failure: the echo and the one retry

**A failed update is not installed again after a restart.** When a self-update fails or is refused,
the Client records the offer in `update-echo.json` in `state_dir`. It writes the file before it
reports the failure. Every start then tells the Server that the offer is answered, so the Server
does not offer it again. This holds for a rollback, a refused signature or check, and an update
that did not take over. An offer of another version, or a committed update, removes the file.

**A rolled-back version is tried once more.** After a rollback, the previous version also records
the retry in `update-retry.json` in `state_dir`. Once `[packages] rollback_retry_secs` has passed,
six hours by default, the Client removes `update-echo.json` and asks the Server for its offer once
more. The audit record notes `self_update.retried`. The Server then offers what the rollout assigns
this host, and the Client installs it as any other offer.

- The delay counts from the rollback, across restarts.
- A second rollback of the same offer is final. It writes the echo again, and the host stays on the
  previous version until the Server offers another.
- Only a rollback earns the retry. A refused signature or check, or a failed self-check, earns none,
  since it fails the same way again.
- An offer of another version, or a committed update, removes the file.
- `rollback_retry_secs = 0` turns the retry off.

The Server does not offer the same bytes to a host that echoes them. A new rollout of the same
version does not change that. To try sooner than the retry, offer a new version.

### Going back to a version before 0.8.9

The retry, the echo across restarts and the record of a rollback's cause are kept by the *previous*
version. A version before 0.8.9 has none of them. So a rollback to such a version:

- earns no retry;
- forgets the failed offer at its next restart. The Server then offers the new version again, and
  the host installs it once more;
- reports an update that did not take over, without the cause, where a crash cuts the rollback
  short.

The other way round, a version before 0.8.9 that installs this one writes a marker without a switch
time and without Supervisors. The new version then commits on the Server's first reply, and its
deadline counts from its first start.

A version before 0.8.9 also refuses a key it does not know, such as `probation_deadline_secs`. A
host taken back to it by hand needs those keys removed from its file first. A host with a process
account needs one more step: [Before going back to an older
release](#before-going-back-to-an-older-release).

### The version it reports

**What the Client says it has is the version it runs**, whether a package put it there or a `.deb`,
an `.rpm`, an MSI or a hand did. It reports that under its Agent type, the name the consent takes,
from its
very first report, which is what lets the Server hold a Package against it: a Package reaches an
Agent only as an **upgrade**, so a Client is never offered the version it already runs, and never an
older one.
The practical consequence: a Client installed by hand is not taken over by the fleet's package the
moment one is published at the version it already is — it comes under package management with the
next release that is actually newer.

**Replacing the binary by hand does not fool it.** What the Client installed is recorded in
`<state_dir>/installed-package.json`, and `service uninstall` without `--purge` deletes neither the
install layout nor the state — so installing an older Client afterwards comes up on top of that
record. A record that does not name the version the running binary *is* is discarded at startup,
with a warning naming both versions. The Client then reports the version it actually runs, the
Server sees its published package as the upgrade it now is, and the host is updated back to it. To
hold a host on an older Client, withdraw its consent with `self_update = false` under `[packages]`.

### Publishing a release as a Package

**Where the artifact comes from.** Every release publishes one archive per platform, named
`supervisor_<version>_<os>_<arch>.tar.gz` — and
that file *is* a package artifact: it holds the Client under the name the install layout gives
it, so it is uploaded exactly as downloaded, and the SHA-256 the release published is the one the
Agent verifies. Nothing repacks it. The files are named after the **Package** they become, not after
the product inside them:
the member is `supervisor`, which is what a Client looks for, while the file says which
package it is. The fields are separated by `_` because two of them carry `-` — a package name and a
prerelease version (`1.2.3-dev`) — so the last two fields are the platform and can be read off the
name.

**The version in the path is the release number** — the one in the file name — and the
platform is the entry's, spelled as the Agent reports it. The Package is typed `supervisor`, the
Client's own Agent type, each entry is signed, and it reaches a Client only through a Deployment
that holds it.

**In the UI:** on the **Packages** tab, press **＋ Create** and choose the first release archive:
a file named `supervisor_<version>_<os>_<arch>.tar.gz` fills the agent type, the version and the
platform by itself. Press **OK**, add each further platform's archive with **＋ Add entry**, then
press **Signing info** and sign the downloaded file with
`opamp-fleetctl package sign --signing-info` ([Signing a whole Package at
once](tools.md#signing-a-whole-package-at-once)), then **Import signing file** on the same tab. On
the **Deployments** tab, add the Package to the channel, press **OK**, and press the row's
**Roll out**.

**Over the API**, the same steps:

```console
$ curl --cacert ca.pem -X PUT -H 'Content-Type: application/json' -d '{}' \
       https://<server>:4321/api/v1/packages/supervisor/1.2.3
$ curl --cacert ca.pem -X PUT --data-binary @supervisor_1.2.3_linux_amd64.tar.gz \
       https://<server>:4321/api/v1/packages/supervisor/1.2.3/entries/linux/amd64
$ curl --cacert ca.pem -X PUT -H 'Content-Type: application/json' -d "{\"signature\": \"$sig\"}" \
       https://<server>:4321/api/v1/packages/supervisor/1.2.3/entries/linux/amd64/signature
$ curl --cacert ca.pem -X PUT https://<server>:4321/api/v1/deployments/stable/packages/supervisor/1.2.3
```

The type **is** the name the consent takes, because a Package carries its Agent type on the wire
and has no separate name. The *file* keeps its published name. The rollout act that releases it is
the Deployment's, as for any Package (see
[the rollout walkthrough](rollout.md#6-roll-it-out)).

The staged binary's `self-check` compares that against what it reports, ignoring the commit the
build came from — `1.2.3` and `1.2.3+a1b2c3d` are the same release, and the content hash is what
pins *which* bytes arrived. What is **not** ignored is the pre-release: a `1.2.3-dev` build offered
as `1.2.3` is refused, because a build heading for a release is not that release.

`opamp-fleet --version` prints the full string on any host, which is what to quote when asking
which build a host runs.

## Connecting to the Server

**Choosing a transport.** `wss://` gets configuration changes pushed within a second. `https://`
polls every `poll_interval_secs`, which is the option for a host that cannot hold a long-lived
connection. Nothing else differs: both carry the same messages, and the Server accepts both at
once.

![A Client talking to the Server directly: the handshake with the host certificate, a report and its reply, push and heartbeat over WebSocket, polling over plain HTTP, a package download, and a revocation closing the session](../images/communication-direct.png)

**TLS 1.3, and plaintext on the loopback alone**. Every
connection the Client makes off the host is TLS 1.3, so a peer that speaks only TLS 1.2 cannot
be reached. `ws://` and `http://` are accepted only when the endpoint's host is the IP literal
`127.0.0.1` or `::1`. A host name is never the loopback, `localhost` included, and a private
address is not either. Any other plaintext endpoint fails at startup with a message naming it.

**One proof on every connection**. The Client presents its
client certificate in the TLS handshake, on both transports, and the Server admits it on that
alone. It sends no `Authorization` header. A `401` after the handshake means the Server refused
the certificate — revoked, or a bootstrap certificate where an issued one is needed; it is logged
as `admission failed` and retried with the usual backoff, so fixing it on either side needs no
restart. A `429` means the Server is throttling this host's address after repeated failed
admissions; fix the certificate, and the back-off ends by itself.

**Reconnecting.** A dropped connection is retried with capped exponential backoff, and the Client
honours the Server's `UNAVAILABLE` retry hints and a `Retry-After`. It waits at most five minutes
for either, however long the Server or a Gateway names, and never less than the next backoff
step.

**Server-offered connection settings**. When
the Server offers a new heartbeat interval, endpoint, or certificate, the Client
**verifies the offer by actually connecting with it**, persists it, and only then switches —
across transports if the offered endpoint demands it. An offer that moves the Client to a
`ws://` or `http://` endpoint is refused without connecting, on `127.0.0.1` and `::1` too, and the
offer is reported `FAILED` naming it: on plaintext no certificate proves the Server. A plaintext
endpoint on the loopback is one you write into `supervisor.toml` yourself. A persisted plaintext
endpoint that `supervisor.toml` does not name is not applied at startup;
the Client connects to the configured endpoint and logs a warning naming both. A failed verification
leaves the current settings in force and is reported as
such, so a bad offer cannot strand the fleet. An offered `certificate` is how an issued client
certificate arrives. The `tls`, `proxy` and `headers` fields are not honoured: the Client applies
everything else and reports the offer `FAILED`, naming the dropped fields, offered headers by their
keys and never their values. Trust stays the operator's file, never a Server's instruction, and an
offered header would be a value the Server plants on every connection with no reader on the Agent
plane. An `Authorization` header persisted in `connection-settings.pb` is dropped when the file is
loaded, with one log line naming the header keys, and the file is rewritten without it. See
[`docs/CONFORMANCE.md`](../CONFORMANCE.md).

## Its own telemetry

The Client reports on itself over OpenTelemetry, but only where the Server tells it to. There is
nothing to configure in `supervisor.toml`: the Server offers a destination per signal in its
`[telemetry_offer]` ([the Server](server.md#the-fleets-own-telemetry)), and without an offer the
Client builds no exporter and sends nothing.

- **What it sends:** every 10 seconds the memory, CPU and uptime of its own process and of every
  process it supervises, each under that Agent's identity; its own log output, which includes every
  line a supervised process writes; and a trace for each fleet operation — a package installed, a
  configuration applied, connection settings applied, a self-update.
- **What it counts:** beside those levels, the Client counts what happens, as it happens:

  | Metric | What it says |
  |---|---|
  | `opamp_fleet.agent.restarts` | A supervised process was started again, per Agent, recorded at the next 10-second tick; `restart.cause` is `exit` (it ended on its own), `apply` (a configuration or a package was applied by restarting it) or `command` (the Server sent the Restart command). |
  | `opamp_fleet.apply.duration` | Seconds from handing a configuration or a package to the Supervisor to its result, per Agent; `apply.kind` is `config` or `package`, `apply.outcome` is `ok` or `failed`. A package's download is not part of it. |
  | `opamp_fleet.self_update.results` | A self-update ended; `update.outcome` is `committed`, `rolled_back` or `failed`. It is counted by the version that runs afterwards, once a metrics destination is in force. |
  | `opamp_fleet.connection.up` | `1` while the Client hears from the Server, `0` otherwise, recorded every 10 seconds. |
  | `opamp_fleet.client.panics` | The Client [panicked](#when-the-client-panics). The run after the panic counts it once, when a metrics destination is in force. |
  | `opamp_fleet.connection.reconnects` | The connection came up again after it was down: a new WebSocket connection that is answered, or on plain HTTP the first answer after a failed poll. |
  | `opamp_fleet.package.download.duration` | Seconds from a package download's first request to its verified artifact or its failure, per Agent, waits on `Retry-After` included; `download.outcome` is `ok` or `failed`. |
  | `opamp_fleet.package.download.size` | Bytes a package download received, per Agent, on success and on failure. |
  | `opamp_fleet.gateway.connections` | Downstream connections a [Gateway](#gateway-mode-carrying-other-clients) holds open now; a plain-HTTP exchange counts while it runs. Only a Client that runs a Gateway reports it, and the next two. |
  | `opamp_fleet.gateway.refusals` | What the Gateway refused a host behind it; `refusal.reason` is `rate_limit` (past the host's rate limit), `revoked` (a revoked certificate), `foreign_agent` (a report for another host's Agent, or past the host's bindings), `enrolment` (an enrolling peer's message that is not one enrolment request) `connection_cap` (a connection past `[gateway] max_connections`) or `slow_reader` (a WebSocket peer whose queue was full, whose connection was ended). The log names the host. |
  | `opamp_fleet.gateway.downloads` | Answers of the Gateway's download route; `download.result` is `served`, `fetching` (`503` while it fetches the artifact) or `refused` (`404`, not offered to that host through this Gateway). |
  | `opamp_fleet.gateway.cache.size` | Bytes the Gateway's package cache holds now, summed at each export. Only a Client that runs a Gateway reports it, and the next one. |
  | `opamp_fleet.gateway.cache.limit` | Bytes the package cache may hold, the value of `[gateway] package_cache_bytes`. Alert as the size nears it, before artifacts stop fitting. |
  | `opamp_fleet.certificate.remaining` | Seconds until the end of a certificate the Client presents, negative once it has ended; `certificate.role` is `client` (the certificate it presents to the Server, issued or from `[tls]`) or `gateway` (the one a Gateway serves from `[gateway.tls]`, only with `[gateway]`). Alert well before it reaches `0`. |

- **A supervised process's output:** what it writes on its standard output and standard error is
  logged by the Client, one event per line, under its Supervisor's name with `stream=stdout` or
  `stream=stderr`. It therefore lands in stderr, in the log file and at the `own_logs` destination
  like the Client's own lines, and a log filter above `info` (`RUST_LOG=warn`) drops them. A line
  longer than 16 KiB arrives in pieces. A program that writes a
  great deal fills the log destination's queue, which then drops records, the Client's own among
  them.
- **How:** OTLP over HTTP. A destination is `https://`, in TLS 1.3, or `http://` to `127.0.0.1` or
  `::1` alone; anything else is refused, and the offer is reported `FAILED` naming why.
- **When the destination is down:** the Client runs on. Exports leave on threads of their own,
  their queues drop rather than block, and each export gives up after 5 seconds. Nothing about a
  destination is checked by connecting to it, so one that is down at the moment is applied as
  offered and starts receiving once it is back. A new offer replaces the exporters at once; the
  old ones flush in the background, and only stopping the Client waits for that flush.

## Troubleshooting

**The Client will not start.** Configuration errors are deliberately fatal and name the key.
The ones you are most likely to meet:

| Message about | What to do |
|---|---|
| `accepts_packages` / `package` in a `[[supervisor]]` block | Both keys were removed. Delete them; every Agent consents to packages, and the Server's Deployment decides which artifact. See [`CHANGELOG.md`](../../CHANGELOG.md) for the per-host migration. |
| a program that is not a bare file name | `binary`/`command` name a file in the Supervisor's own `program/` directory, never a path. See [How a block names its program](#how-a-block-names-its-program). |
| an unknown key | Every key is checked; a typo is refused rather than ignored. |
| `[tls] cert_file and key_file are required` | Give the Client its certificate and key: one the client CA issued, or a bootstrap certificate to [enrol](#enrolment-the-first-certificate) with. |
| an endpoint refused as plaintext | `ws://` and `http://` are accepted only to `127.0.0.1` or `::1`. Use `wss://` or `https://`, and set `[tls] ca_file` for a private CA. |
| `[gateway.tls] is required`, or its `client_ca_file` | A Gateway serves its Agents over mutual TLS only; give it `cert_file`, `key_file` and `client_ca_file`. |
| `[packages] allowed_sources is removed` | The key no longer exists: a Client downloads only from its own Server's origin. Delete it. |

**The Client restarts with exit code 101.** It panicked. The `ERROR` line in its log names the
place to report, and the fleet view shows it after the restart (see
[When the Client panics](#when-the-client-panics)).

**The Client's own package stays `Installing`.** Its message says what it waits for: a probation, a
Supervisor's install, or a Supervisor's apply. A new version on probation stays `Installing` too,
until the Server has replied and its Supervisors run again. See
[Updating the Client itself](#updating-the-client-itself).

**A Client version rolled back, naming `did not reach the Server` or its Supervisors.** The new
version did not commit within `probation_deadline_secs`. Fix the cause the message names. The host
tries the version once more after `rollback_retry_secs` (see
[Probation: commit or rollback](#probation-commit-or-rollback)).

**The Server's set replaced blocks edited on the host.** A local edit lasts only until the Server's
next offer. The start logs a warning naming each changed block. To keep edits on a host, set
`[supervisors] server_manages_set = false` (see
[The Server can manage the set](#the-server-can-manage-the-set)).

**The log file stopped growing.** The log directory is full or cannot be written. The Client said
so once on stderr, which `journalctl -u opamp-fleet` shows on Linux (see
[Where the service's logs are](#where-the-services-logs-are)).

**Clients behind a Gateway are answered `503` with a `Retry-After`.** The Gateway holds
`max_connections` downstream connections. Raise the key with the process's limit on open files (see
[Connections, upstream and downstream](#connections-upstream-and-downstream)).

**Every Client behind a Gateway is answered `503`.** Either the Gateway holds no current
revocation list, or it cannot read the file of its bindings; its log says which, the second at
start and once an hour. See [What a Gateway keeps on disk](#what-a-gateway-keeps-on-disk).

**A Foreign Agent runs but never gets new configuration.** Its command line is pointing somewhere
the Client does not write. Use `${config_dir}` (see [Path placeholders](#path-placeholders)) and
check that the file name matches the *Configuration's* name on the Server.

**An Agent shows as connected but out of sync.** Look at `remote_config_status` and
`remote_config_error` on its row in `GET /api/v1/agents` — the Client reports why it rejected a
configuration.

**An Agent is offered no package.** Look at three things. The Client's startup log says when
`[packages] verification_key` is missing, and without it no Agent declares `AcceptsPackages`. Two
Deployments may claim the Agent, which `package_conflict` on its fleet row names. Or the entry for
its platform carries no signature, and the Server offers no unsigned entry.

**A download fails naming an origin.** The offered URL, or a redirect hop, leads off this Client's
own Server origin (see [Where a download may come from](#where-a-download-may-come-from)). This
Server offers only paths, so the URL comes from a redirect or from a foreign Server.

**An install refuses the process account, or no program starts behind it.** See
[When the install refuses](#when-the-install-refuses).

**Everything re-registered as new Agents after a move.** `supervisor_dir` changed, and the
`instance-uid` files stayed behind in the old tree. That is expected; nothing migrates
automatically.
