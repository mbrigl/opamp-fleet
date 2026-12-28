# Installing and removing the Client

[← The Client](client.md) · [User Manual](README.md)

The Client registers *itself* with systemd, launchd or the Windows SCM. No package ships a unit
file of its own: every way to install ends in the same `service install`.

## At a glance

| | |
|---|---|
| Install | from a [package or script](client-install-packages.md), or by hand: `opamp-fleet service install` |
| Service | `opamp-fleet` on every platform; registered by the Client itself, left stopped |
| Account | `opamp-fleet` from the Linux packages; root by hand; `NT SERVICE\opamp-fleet` on Windows |
| Roots | layout `/opt/opamp-fleet` and data `/var/lib/opamp-fleet` on Linux; one root elsewhere ([layout](client-config-reference.md#on-disk-layout)) |
| An existing `supervisor.toml` | never overwritten by an install |
| Remove | `service uninstall` keeps the files; `--purge` removes both roots |

## Running it as an OS service

```console
$ opamp-fleet service install --config /etc/opamp/supervisor.toml   # root / Administrator
$ opamp-fleet service start
$ opamp-fleet service status
$ opamp-fleet service stop
$ opamp-fleet service uninstall           # deregisters; keeps the files
$ opamp-fleet service uninstall --purge   # deregisters, then removes both roots
```

| Flag | Applies to | Meaning |
|---|---|---|
| `--user` | every `service` action | The current user's service manager instead of the system one. The default is a system service that starts at boot. |
| `--root <dir>` | `install`, `config`, `uninstall --purge` | The layout root: `versions/` and `current`. Given alone, it takes the data too, and its file labels are yours to manage. |
| `--data-root <dir>` | `install`, `config`, `uninstall --purge` | The data root, `supervisor.toml` and `state/`, where it differs from the layout root. A packaged install passes neither flag. |
| `--interactive` | `install` | Ask what a fresh host cannot guess, write the file, enrol, then register. See [the questionnaire](#the-questionnaire---interactive-and-service-config). |
| `--endpoint <url>` | `install` | Write the file with this endpoint, without asking. Excludes `--interactive`. Keeps an existing file. |
| `--fleet-files <dir>` | `install` | Read the [fleet's files](#files-beside-the-program) from this directory instead of the program's. |
| `--bootstrap-password-file <path>` | `install` | The password of a `bootstrap.p12`, on the file's first line. |
| `--no-self-update` | `install` | Write `self_update = false` into a new file. |
| `--proxy <url>` | `install` | Write `[proxy] url` into a new file, and enrol through the proxy. Needs `--endpoint`. See [Behind a proxy](#behind-a-proxy). |
| `--no-proxy <list>` | `install` | Write `[proxy] no_proxy`, comma-separated. Needs `--proxy`. |
| `--proxy-username <name>` | `install` | Write `[proxy] username`, for Basic to a proxy on a loopback IP literal. Needs `--proxy-password-file`. |
| `--proxy-password-file <path>` | `install` | Copy the password on the file's first line into the data root, and write `[proxy] password_file` naming the copy. Needs `--proxy-username`. |
| `--run-as <account>` | `install` | Run the service as this account and hand its files over. System scope only. See [its own account](#running-it-under-its-own-account). |
| `--process-account <account>` | `install` | Run every Managed Process under this account. System scope only. See [Process account](client-process-account.md). |
| `--no-process-account` | `install` | Drop the process account; excludes `--process-account`. |

- After a crash or a panic the service manager restarts the service. After an explicit stop it
  stays down.
- On macOS `service status` is advisory, and `install` does not start the service.
- Without `--run-as` or `--process-account`, a new registration keeps the accounts the old one
  names.

### What the service is called

| Platform | Service | Display name | Ask it |
|---|---|---|---|
| Linux (systemd) | `opamp-fleet.service` | the unit name, as `Description` | `systemctl status opamp-fleet` |
| macOS (launchd) | `opamp-fleet` (job and plist) | — | `launchctl list opamp-fleet` |
| Windows (SCM) | `opamp-fleet` | **OpAMP Fleet Agent**, description **OpAMP Fleet Agent for Windows** | `sc query opamp-fleet` |

- The name is the **product's**, fixed when the program is built. No flag changes it.
- A second Client on one host is a second build with its own product name, service and
  directories.
- With a [process account](client-process-account.md), the second service is `opamp-fleet-agents`.
- On Windows the install sets the display name and description with `sc.exe config` and
  `sc.exe description`.

### Windows needs an elevated shell

A running process cannot raise its own rights. So `service install` asks the SCM first whether it
may register a service, and stops before its first write when it may not:

```console
C:\> opamp-fleet service install
the Windows service control manager denied access: registering a machine-wide service needs
Administrator, and a running process cannot raise its own rights. Open a shell with "Run as
administrator" — from PowerShell, `Start-Process powershell -Verb RunAs` — and run this command
again. Nothing has been installed or written.
```

An ordinary user may create folders under `%ProgramData%`. A refusal only at `sc create` would
leave half an install behind. `uninstall`, `start` and `stop` write nothing first and report the
SCM's own refusal.

## Files beside the program

`service install` looks for the fleet's files in the directory of the program it runs from. With
`--fleet-files <dir>` it looks there instead, never in both.

| File | Offered as | Without `--interactive`, the install… |
|---|---|---|
| `server-ca.pem` | the CA of the Server | copies it beside `supervisor.toml` and names it in `[tls] ca_file`. A file that holds the ML-DSA server CA holds the host's Server connections to the ML-DSA chain: give it only as [ML-DSA-65 certificates](setup.md#ml-dsa-65-certificates) says. |
| `bootstrap.pem` + `bootstrap-key.pem` | the bootstrap pair | enrols with them and waits for approval. One alone is ignored with a warning. |
| `bootstrap.p12` | the bootstrap pair in one file | enrols with it, under the password `--bootstrap-password-file` reads. Beside a PEM file, neither identity is used. |
| `package-signing-key.pub` | the package verification key | writes it as `[packages] verification_key`. A file without a 64-digit hex key is ignored with a warning. |
| `package-signing-key-ml-dsa.pub` | not asked: taken beside the package verification key it offered | writes it as `[packages] verification_key_ml_dsa` into a new file for a `wss://` or `https://` endpoint, and the Client requires [both signatures](client-packages.md#both-signatures). Without a usable `package-signing-key.pub` beside it, or without a hex ML-DSA-65 key in it, the install fails before it writes anything, naming the file. A kept file is not changed: the install warns where it lacks the key. |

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

Rules:

- A value in the existing configuration wins over a file beside the program.
- The CA and the key are taken only for a `wss://` or `https://` endpoint.
- The bootstrap pair is taken only while the host holds no certificate the Server issued.
- Ctrl-C stops the wait for approval and registers nothing.
- The files stay where they are. Remove the bootstrap pair once the host is enrolled.
- `service config` runs the installed program and does not look.

**The password of a `bootstrap.p12`** comes only from `--bootstrap-password-file`, never from the
command line or the environment. The install reads the file's first line once and leaves the file
as it is. The password is never written or sent. The install opens the `.p12` before it writes
anything. A missing flag, a wrong password, or the flag without a `.p12` stops it unchanged. The
decrypted key stays in memory for the enrolment and is never written.

## The questionnaire: `--interactive` and `service config`

A release artifact is the bare binary, so a fresh host has no `supervisor.toml`. The questionnaire
writes it. `--interactive` also enrols the host before it registers the service. It needs the
Server reachable and its [enrolment window](setup.md#5-enrol-the-client) open.

```console
$ opamp-fleet service install --interactive        # root / Administrator
No configuration at /var/lib/opamp-fleet/supervisor.toml — answering these writes it (everything else keeps its default).
Server OpAMP endpoint [wss://127.0.0.1:4320/v1/opamp]: wss://fleet.example.com/v1/opamp
This Agent's name (service.instance.name) [Supervisor Agent]: host-01
CA certificate of the Server — the CA that signed its certificate (PEM path): /etc/opamp/ca.pem
Bootstrap certificate this Client enrols with (PEM, or a PKCS#12 .p12 path): /etc/opamp/bootstrap.pem
Private key of the bootstrap certificate (PEM path): /etc/opamp/bootstrap-key.pem
Package verification key (hex Ed25519 public key; empty takes no packages): 3b6a27bc…
HTTP proxy to the Server (http://<host>:<port>; empty for none):
no proxy: this Client connects to its Server directly
copied /var/lib/opamp-fleet/server-ca.pem
wrote /var/lib/opamp-fleet/supervisor.toml
enrolling with wss://fleet.example.com/v1/opamp: an operator approves this host's request by the key fingerprint logged below (Ctrl-C stops waiting)
INFO certificate request generated; an enrolling host waits for an operator's approval key_fingerprint=3f9a…
enrolled: the issued certificate is in /var/lib/opamp-fleet/state
installed opamp-fleet
```

`service config` asks the same of an installed Client and registers nothing. Enter keeps the value
shown. Restart the service afterwards to apply the change:

```console
$ opamp-fleet service config                       # root / Administrator
Editing /var/lib/opamp-fleet/supervisor.toml — Enter keeps the value shown (everything not asked stays as it is).
Server OpAMP endpoint [wss://fleet.example.com/v1/opamp]:
This Agent's name (service.instance.name) [host-01]: web-01
CA certificate of the Server — the CA that signed its certificate (PEM path) [/var/lib/opamp-fleet/server-ca.pem]:
enrolled: this Client holds a certificate the Server issued
Package verification key (hex Ed25519 public key; - removes it) [3b6a27bc…]:
HTTP proxy to the Server (http://<host>:<port>; - removes it) [http://127.0.0.1:3128]:
Hosts and networks reached directly (comma-separated; - clears them) [fleet.lan]: fleet.lan, 10.0.0.0/8
copied /var/lib/opamp-fleet/server-ca.pem
wrote /var/lib/opamp-fleet/supervisor.toml
restart the service to apply: supervisor service stop && supervisor service start
```

| Question | Asked | Notes |
|---|---|---|
| endpoint | always | Suggests `wss://127.0.0.1:4320/v1/opamp`. Plaintext off `127.0.0.1` and `::1` is asked again. |
| the Agent's name | always | `name` in the file. |
| CA of the Server | for `wss://` and `https://` | Copied beside `supervisor.toml` as `server-ca.pem`, owner-only. The original may go afterwards. |
| certificate or token | only while the state directory holds no `client-cert.pem` and `client-key.pem` | `certificate` asks for the bootstrap identity, `token` for an enrolment token. The default is `token` where the file has `[enrolment]`. |
| bootstrap certificate and key | where `certificate` is answered | Used where they lie, never copied or written into the file. The questionnaire enrols and waits for approval. |
| enrolment token file and enrolment listener | where `token` is answered | The token is copied into the state directory and named in [`[enrolment]`](client-connection.md#with-an-enrolment-token), and a pair `[tls]` names is removed. The service enrols with it once it is started; nothing waits here. |
| package verification key | always | Empty: no package, the self-update included, until a key is set. `-` removes a key. A new file gets `self_update = true`. |
| HTTP proxy | always | `[proxy] url`, `http://<host>:<port>`. Empty writes none; `-` removes the section, and the copy of the password file the install wrote. |
| hosts reached directly | where a proxy is answered | `[proxy] no_proxy`, comma-separated. `-` clears the list. A `username` and `password_file` the file holds are kept, and the proxy must then be on a loopback IP literal. |

- **The enrolment wait.** Ctrl-C stops it. The file stays written and nothing is registered.
  Running the questionnaire again resumes the same request and prints its fingerprint.
- **A rejected request stays rejected for its key.** Stop the wait, delete
  `client-key.pending.pem` and `client-csr.pending.pem` from the state directory, and run it again.
- **A path that names no readable file** is asked for again.
- **A new file** gets every other key as a commented default.
- **An existing file** is edited in place. Only the keys asked change; comments, other keys, the
  `[[supervisor]]` blocks and the self-update consent stay.
- No question asks for a credential, the proxy's included. On Unix the file is mode `0600` and
  keeps its owner.
- `service config` finds the file like `install`: `--config`, else `supervisor.toml` in the data
  root. Pass the `--user`, `--root` and `--data-root` of the install. A file that does not parse
  stops it; correct it by hand.

Rules for scripts:

| Rule | Detail |
|---|---|
| Never assumed | Without the flag, `install` asks nothing and keeps an existing file. It warns when the file it names is missing or holds no client certificate. |
| Defaults are what is there | A second run offers every earlier answer and keeps what it does not ask. |
| No terminal, no questionnaire | It fails with a message instead of waiting for an answer nobody gives. |
| Validated before registering | A file that does not parse, or a plaintext endpoint off the loopback, fails the install. The file stays for you to correct. |

**`--endpoint`** writes the same file without a terminal, as in a provisioning run, an MSI dialog
or a `%post` script. It writes only the endpoint. The service is registered and refuses to start
until `[tls] cert_file` and `key_file` are set:

```console
$ opamp-fleet service install --endpoint wss://fleet.example.com/v1/opamp
wrote /var/lib/opamp-fleet/supervisor.toml for wss://fleet.example.com/v1/opamp
warning: /var/lib/opamp-fleet/supervisor.toml: [tls] cert_file and key_file are required — … The service is registered, and refuses to start until this is set (or re-run with --interactive).
installed opamp-fleet
```

### Behind a proxy

A host whose only way out is an HTTP proxy names it beside `--endpoint`. The install writes it as
[`[proxy]`](client-connection.md#proxy-through-an-http-proxy), and the enrolment it runs goes
through it:

```console
# opamp-fleet service install --endpoint wss://fleet.example.com/v1/opamp \
    --fleet-files /root/fleet \
    --proxy http://127.0.0.1:3128 --no-proxy fleet.lan,10.0.0.0/8 \
    --proxy-username fleet --proxy-password-file /root/fleet/proxy.pass
copied the proxy's password file to /var/lib/opamp-fleet/proxy-password
wrote /var/lib/opamp-fleet/supervisor.toml for wss://fleet.example.com/v1/opamp
```

- The options write a new file only. An existing file is kept as it is; edit its `[proxy]` with
  `service config`.
- `--no-proxy` takes the entries of `no_proxy`, separated by commas.
- `--proxy-username` and `--proxy-password-file` select Basic. They go together, and only to a
  proxy on a loopback IP literal, such as a relay like Cntlm or Px
  ([A proxy that demands authentication](client-connection.md#a-proxy-that-demands-authentication)).
- The install reads the password file's first line once and leaves the file as it is. It writes
  that line into `proxy-password` in the data root, owner-only, also where `--config` names a
  file elsewhere, and hands it to the service's account with the data root. `password_file`
  names that copy. A leading UTF-8 byte order mark is no part of the password.
- `service config` deletes that copy when it removes `[proxy]`.
- The password never stands on a command line, in the file, or in what the install prints.
- Proxy options the Client would refuse fail the install before anything is written.

### Enrolling with a token

A host can enrol with an [enrolment token](client-connection.md#with-an-enrolment-token) instead of
a bootstrap identity. Put the token an operator issued into a file, and name it beside `--endpoint`
with the Server's enrolment listener:

```console
# opamp-fleet service install --endpoint wss://fleet.example.com:4320/v1/opamp \
    --fleet-files /root/fleet \
    --enrolment-token-file /root/fleet/enrolment-token \
    --enrolment-endpoint wss://fleet.example.com:4322/v1/opamp
copied /var/lib/opamp-fleet/server-ca.pem
wrote /var/lib/opamp-fleet/supervisor.toml for wss://fleet.example.com:4320/v1/opamp
copied the enrolment token to /var/lib/opamp-fleet/state/enrolment-token: the service enrols with it once it is started, and an operator approves its request by the key fingerprint in the service's log
installed opamp-fleet
  …
start it with: supervisor service start
# opamp-fleet service start
```

- The two options go together, and only beside `--endpoint`. They write a new file only. An
  existing file is kept as it is, nothing is copied, and the install says so; enrol it with
  `service config`.
- The install reads the token file's first line once, at most 256 bytes, and leaves the file as it
  is. It writes the token into `enrolment-token` in the state directory, owner-only, after the
  state directory is cut off from other users on Windows, and hands it to the service's account
  with the state directory. `[enrolment] token_file` names that copy.
- The install neither starts the service nor waits for the approval. Start the service: it sends
  the request with the token, logs its key fingerprint, and deletes the copy once it connected
  with its issued certificate. `service uninstall` deletes the copy as well.
- A bootstrap identity among the fleet's files and a token are two ways in: the install refuses
  both, before anything is written. Remove the bootstrap files, or install without the token.
- A plaintext enrolment endpoint off the loopback fails the install before anything is written,
  naming `[enrolment] endpoint`.
- The token never stands on a command line, in the file, or in what the install prints. The
  `.msi`, `install.sh` and `install.ps1` do not pass a token yet: run `service install` itself.

## Running it under its own account

The service runs as one account. Without a [process account](client-process-account.md), so does
every Managed Process. The install hands the account the configuration file, the state directory
and the executable layout. The self-update runs inside the service, so the account must write the
layout.

| `service install` … | runs as |
|---|---|
| `--run-as <account>` | that account |
| `--run-as root` (Linux, macOS) | root, written as `User=root` / `UserName root`, so later installs keep it |
| `--run-as LocalSystem` (Windows) | `LocalSystem`; every install warns |
| no flag; the unit, plist or SCM entry names an account | that account, kept; on Windows `LocalSystem` too |
| no flag; no account named; the data root belongs to an account | the data root's owner, and the install says so |
| no flag; first registration | root (systemd, launchd), `NT SERVICE\opamp-fleet` (Windows) |

```console
# opamp-fleet service install
installed opamp-fleet
  …
  runs as:   opamp-fleet (kept from /etc/systemd/system/opamp-fleet.service)
```

- A kept account is read from `/etc/systemd/system/opamp-fleet.service` or
  `/Library/LaunchDaemons/opamp-fleet.plist`, never from a drop-in.
- **Linux and macOS:** the account must exist. The binary never creates one. The install refuses
  before it writes and names the file a kept account came from.
- **The hand-over follows no link.** Each directory is opened and re-owned through its handle. A
  link is re-owned as a link. A file with a second hard link stays and is named in a warning.
- Another `--run-as` re-registers and re-owns the same directories. A plain re-install does not
  return a host to root.

```console
# useradd --system --user-group --no-create-home --home-dir /var/lib/opamp-fleet \
    --shell /usr/sbin/nologin opamp-fleet
# opamp-fleet service install --run-as opamp-fleet
```

**Windows takes passwordless accounts only.** There is no password flag, because a flag shows in
the shell history and the process list.

| Account | Notes |
|---|---|
| `NT SERVICE\opamp-fleet` | the service's virtual account; recommended, and what a first registration and the MSI take |
| `DOMAIN\name$` | a group-managed service account (gMSA); gets *Log on as a service* from its domain's policy |
| `NT AUTHORITY\LocalService`, `NT AUTHORITY\NetworkService` | built-ins |
| `LocalSystem`, `NT AUTHORITY\SYSTEM` | every Managed Process the Client starts itself runs as `LocalSystem` too; each install warns |

```console
> opamp-fleet service install --run-as "NT SERVICE\opamp-fleet"
> net localgroup "Event Log Readers" "NT SERVICE\opamp-fleet" /add
> net localgroup "Performance Monitor Users" "NT SERVICE\opamp-fleet" /add
```

- The install grants the virtual account Modify on its directories, and no group or privilege.
- An agent that reads the Security log or performance counters needs the groups above.
- An agent that needs more, such as a full inventory or installing a service, needs
  `--run-as LocalSystem`.
- The install does not touch *Log on as a service*. The default policy grants it to
  `NT SERVICE\ALL SERVICES`. On a host hardened against that, restore it, or the service does not
  start.

Two consequences:

- **The account is a trust boundary.** It may replace the binary in the layout. The packaged
  `/usr/bin/opamp-fleet` resolves through that layout, so an administrator running the CLI runs
  account-owned code.
- **The account's limits are the fleet's.** Under an account other than root, these fail:
  - an inventory agent's full inventory and its deploy task;
  - an input without a `sudo` rule;
  - an Icinga 2 `check_icmp` from the delivered tree
    ([Icinga 2](icinga2.md#limits-worth-knowing-before-you-start));
  - a listener on a port below 1024;
  - a log receiver reading `root:adm` files.

  Grant what is missing: a `sudoers` entry, `usermod -aG adm opamp-fleet`, or a drop-in. Or use
  `--run-as root`.

### The systemd unit, and what a drop-in adds

The Client writes its unit itself. It quotes every word of `ExecStart=`, so a root with a space, a
`%` or a `$` works.

| Unit runs as | Carries |
|---|---|
| any account | `Wants=` and `After=network-online.target`, `ProtectControlGroups=yes` |
| root | also `ProtectKernelTunables=yes`, `LockPersonality=yes`, `RestrictRealtime=yes` |

- **Network first.** A boot starts the Client once the network is up, so its first connections
  reach the Server. The second service's unit has neither line: it opens no connection.
- **Little sandboxing.** Most sandboxing directives set `no_new_privs` for a non-root unit. Then
  `sudo` and setuid helpers stop working for the service and every Managed Process. So
  `NoNewPrivileges=`, `ProtectSystem=`, `ProtectHome=`, `PrivateTmp=`, `CapabilityBoundingSet=`
  and the rest are left out.
- **A drop-in survives.** Every install rewrites the unit but never touches
  `/etc/systemd/system/opamp-fleet.service.d/`.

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

- To undo a directive the unit sets, give it its default, such as `ProtectKernelTunables=no`.
- A `User=` in a drop-in moves the process but not the roots. Name the account with `--run-as`.

## Uninstalling

`service uninstall` deregisters the service, and the second service where one is registered. It
leaves the files. Stop the services first, as the package removal does:

```console
$ opamp-fleet service stop
$ opamp-fleet service uninstall
```

- **macOS:** the second service's socket directory goes with it.
- **Windows:** it stops both services itself, starts neither, and deregisters both in every case.
  It then removes `<layout-root>\current` from the machine `Path` and leaves every other entry. A
  failed change is a warning naming it.
- **Windows, a recorded withdrawal:** while it holds the install lock and both are stopped, it
  completes the withdrawal and removes the record. Otherwise the next `service install` or
  `service uninstall` completes it.

### `service uninstall --purge`

The purge removes an install from the archive or by hand for good. A host installed from a
package, `install.sh`, `install.ps1` or winget is removed by its package manager. The purge asks
nothing, so a script can use it.

```mermaid
---
config:
  look: handDrawn
---
flowchart TD
    P(["service uninstall --purge"]) --> G{"guard: both roots<br/>hold an install?"}
    G -- "no" --> R1["refuse: name the root and the reason<br/>nothing changed · exit failure"]
    G -- "yes" --> S["stop both services, wait"]
    S -- "a stop fails" --> R2["name the service<br/>remove nothing · exit failure"]
    S --> D["deregister both services"]
    D -- "fails" --> R3["remove nothing · exit failure"]
    D --> L["remove the layout root:<br/>versions/ and current"]
    L --> DR["remove the data root:<br/>configuration, identity, state, log"]
    DR --> N["name what stayed outside the roots<br/>and each path it could not remove"]
```

| Step | What happens |
|---|---|
| Guard | Links are resolved first. It refuses a filesystem, drive or share root (`/`, `C:\`, `\\server\share`) and your home directory. |
| | It refuses a layout root without `current` or `versions/`, and a data root without `supervisor.toml` or `state/`. |
| | It refuses a layout root other than the one the registered service runs. A root that does not exist passes. |
| Stop | Both services, waited for. A failed stop ends the purge. |
| Deregister | Both services. A failure ends the purge. |
| Remove | The layout root, then the data root. A state directory or Supervisors' root beneath either goes too. |
| Report | It names each configuration, state directory or Supervisors' root outside the roots, and each path it failed to remove. Any failure exits non-zero. |

- **No link is followed.** A link or junction inside a root goes as a link; its target stays. A
  configuration, state directory or Supervisors' root that was such a link is named as left.
- **The account and its group stay.**
- **Windows:** `supervisor` may run from `current` through the `Path`, and Windows deletes no
  running program. The purge moves its own program into `%TEMP%`, or beside the root, and marks it
  for deletion at restart. A failure names the program.
- **Windows:** it holds the install lock from the guard to the last removal. Without the lock it
  changes nothing.
- **Name the roots as the install did:** the same `--root` and `--data-root`, else the defaults.
- **The configuration** is the one `--config` names, else the registration's, else
  `supervisor.toml` in the data root.
- **A purge that failed half-way** may leave a root without `current` or `supervisor.toml`. A
  second run refuses it; remove the rest by hand.
- **The identity goes too.** A later install enrols anew, and the Server sees a new Agent. The
  audit record and the log go as well.

### What an uninstall leaves behind

| What you do | What goes | What stays |
|---|---|---|
| `service uninstall` | the registrations; on macOS the socket directory; on Windows the `Path` entry | everything on disk |
| `service uninstall --purge` | the same, then the layout root and the data root | what lies outside the two roots, named |
| `apt remove` / `dnf remove` | the registration, the layout root, the `PATH` link | the data root: configuration, state, every Agent's identity |
| `apt purge` | all of the above | nothing the package made |
| MSI uninstall: Add or Remove Programs, or `msiexec /x supervisor_1.2.3_windows_amd64.msi` | the registration, the `Path` entry, the installation folder | everything under `%ProgramData%\opamp-fleet` |

- **The process account stays** in every case. You created it; delete it once nothing uses it.
- A package removal never purges this way: it calls `service uninstall` without `--purge`.
- **Removing the program does not remove the host from the fleet.** A reinstall over a surviving
  data root comes back as the same Agent with the same certificate, and so do its Supervisors.
- So the data root lies outside `Program Files` and `/opt`, which an uninstall clears.
