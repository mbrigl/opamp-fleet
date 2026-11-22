# Supervisors: putting a process under management

[← The Client](client.md) · [User Manual](README.md)

Each `[[supervisor]]` block runs one Supervisor. It manages one local process and appears to the
Server as an Agent of its own. Without a block the Client presents only the Client Agent and
manages nothing.

## At a glance

| | |
|---|---|
| Kinds | `collector` for an OpenTelemetry Collector, `icinga2` for Icinga 2, `command` for any other program (a Foreign Agent) |
| Program | a bare file name in `<supervisor_dir>/<name>/program/`, delivered as a package |
| Who writes the blocks | you, and the Server through a Configuration for `supervisor`, unless `server_manages_set = false` |
| A local edit | lasts until the Server's next offer |
| Configuration of one Supervisor | from the Server, unless its name is in `remote_config_disabled` |
| Stop budget | `stop_timeout_secs`, default 10 s |
| Apply grace | `apply_grace_secs`, default 3 s; `0` acknowledges on start |
| Fleet-supplied environment and arguments | none, unless `delivered_env` or `delivered_args` allows them |

## Who owns the blocks

| Setting | The Server may change | You keep |
|---|---|---|
| default | the `[[supervisor]]` blocks, and each Supervisor's configuration | every other key of the file |
| `server_manages_set = false` | each Supervisor's configuration | the blocks too |
| a name in `remote_config_disabled` | the set, but not that Supervisor's block or configuration | that Supervisor's block and `config/` |
| both | nothing about a listed Supervisor | its block, its configuration, and the set |

## The Server can manage the set

A Configuration typed for the Client, `service_name = "supervisor"`, carries `[[supervisor]]`
blocks. A Client that its Deployment releases it to applies them as its new set.

- **Only the blocks are read.** Every other top-level key of the offer is ignored. Endpoint,
  identity and state directory never arrive over the wire. A duplicate `name` fails the offer.
- **One exception:** `[logging] level` raises the log level for a while and is never written
  ([Raising the log level](client-logging-audit.md#raising-the-log-level-from-the-server)).
- **The apply is a diff by `name`.** Removed and changed Supervisors stop. The merged file is
  written. Changed and added ones start. An unchanged Supervisor's process is not touched.
- **A removed Supervisor is purged.** Its whole directory goes: identity, configuration, staged
  packages and program, through a tombstone. Adding the same name later starts a new Agent.
- **A changed Supervisor** restarts under its name and keeps its directory and program.
- **`supervisor.toml` stays the one truth.** The blocks are written into it; comments, order and
  formatting outside them stay. A Client restarting offline runs the delivered set from its file.
- **The outcome is a status.** `APPLYING`, then `APPLIED` once the file is written and the starts
  issued. `FAILED` with the reason when the offer does not parse or validate, or the write fails.
  Then nothing changes.
- A body that is not TOML, such as a Collector YAML typed for the Client by mistake, fails too.

A Client whose Server never rolls out such a Configuration runs its own blocks. Once one applied,
the Server's set rules, unless `server_manages_set = false`.

**A delivered block brings nothing past the package signature.** The whole offer is validated
before anything is written. A delivered block:

- names only a program the Client owns;
- sets environment and arguments only as the running block of that name has them, or as you allow;
- never sets a variable that steers which code loads: `PATH`, `PATHEXT`, `COMSPEC`, `LD_*`,
  `DYLD_*`, `JAVA_TOOL_OPTIONS`, `PYTHONPATH`, `PERL5LIB`, `RUBYLIB`, `NODE_PATH` and the like;
- never points into the Supervisors' own directories, by `${config_dir}`, `${supervisor_dir}` or
  a path under their root;
- names a file, such as Icinga's `ticket_file`, only inside its own `config/` directory, and pins
  the Icinga parent by `trusted_cert_file`.

```toml
[supervisors]
delivered_env = ["OTEL_*", "GOMAXPROCS"]   # names a delivered block may set; `*` ends a prefix
delivered_args = true                      # a delivered block may state its own arguments
```

Both default to nothing. Allow as little as you need. An allowed name may be set to anything
outside the refused list. `delivered_args = true` passes any argument to a signed program, so a
program that loads a plugin named on its command line loads what the Server says.

### A local edit lasts until the Server answers

At each start the Client compares the blocks in the file with the set the Server delivered last.

| Step | What happens |
|---|---|
| compare | Blocks are compared as read. Comments, formatting or order make no difference. |
| on a difference | A warning lists each Supervisor as `changed`, `added` or `gone`. The Client runs the file's blocks. The audit record notes `supervisor_set.edited`. |
| then | The Client reports no applied set. The Server's next offer, even the same set, is applied, and the differing blocks are written back. |
| a Supervisor only the file named | is removed, and its directory with its identity is purged |

- An edit made while the Server is down holds until the Client reconnects.
- An edit made while the Client runs is found at the next start.
- To keep an edit, set `server_manages_set = false`.

## Keeping the Supervisor set on the host

```toml
[supervisors]
server_manages_set = false   # default true
```

The key is read from this file only. The Server never writes `[supervisors]`. A change takes effect
at the next start.

| | With `server_manages_set = false` |
|---|---|
| What the Server sees | The Client Agent declares neither `AcceptsRemoteConfig` nor `ReportsRemoteConfig`, so it is offered no set. Status, health, effective configuration, connection settings and the self-update stay. |
| A set that arrives anyway | not stored, applied or answered; one warning per hash |
| The blocks | run as written, those a set wrote earlier included. Nothing in the file is rewritten. Review them before switching. |
| A set delivered earlier | At start the Client deletes `remote-config.pb`, then the unchanged copies of its entries in `<state_dir>/config/`, and logs the hash. A file it cannot delete is a warning. |
| Supervisors | Each still takes its own configuration unless it is in `remote_config_disabled`. |
| The raised log level | not taken either: the Client takes no Configuration of its own |

**What the key does not hold.** It holds against the Server only while every Supervisor whose
configuration can run commands as the Client's account is in `remote_config_disabled`. Otherwise
the Server can configure such a Supervisor to rewrite this file. With a
[process account](client-process-account.md) those commands run under it and cannot write the file.
A signed Client build may still replace the Client where `self_update` consents.

**Switching it back on.** Set `true`, or remove the key, and restart. The Client Agent declares
both capabilities again and reports no hash, unless an earlier start warned that it could not
remove `remote-config.pb`. The first set it applies replaces every block, yours included, and
purges each Supervisor it removes.

## Switching remote configuration off for one Supervisor

For an agent whose configuration can run commands, or one another system configures:

```toml
[supervisors]
remote_config_disabled = ["otelcol"]   # Supervisor names, by their block's `name`
```

- Read from this file only. A set that removes a listed block and delivers it again gets a listed
  Supervisor.
- Each value is a valid Supervisor name, or the start fails. A name no block carries yet is a
  notice: the block may arrive later.
- A name equal to the Client's own `name` earns a notice: the Client Agent is not covered. Use
  `server_manages_set = false` for it.
- A change takes effect at the next start.

| | For a listed Supervisor |
|---|---|
| What the Server sees | The Agent declares neither `AcceptsRemoteConfig` nor `ReportsRemoteConfig`. It still restarts on command and takes signed packages. |
| A configuration that arrives anyway | not stored, written, applied or answered; one warning per hash |
| What it runs on | your files in `<supervisor_dir>/<name>/config/`: any unroled file for `collector`, what `args` names for `command`. Roles go into `.supplementary`, one `<file> <role>` per line. A `collector` without a file waits and says so. |
| Its block | A delivered block repeats the running block exactly, whatever `delivered_args` and `delivered_env` allow. One that adds it carries only `type`, `name` and `binary` or `command`. Otherwise the set fails before anything stops. Any other key is remote configuration by another route: a Collector reads a whole configuration from `--config=yaml:…` or an environment variable. |
| A configuration delivered earlier | At its start the Client deletes its `remote-config.pb` and each unchanged file that configuration wrote, `.supplementary` included. Files you edited or added stay and are logged. |
| An unreadable `remote-config.pb` | deleted; `config/` stays as it is, with a warning |
| A file that must go and cannot | the Supervisor does not start; at Client start the Client stops with an error naming it |
| Switching back | Remove the name and restart. The first configuration stored replaces every file in `config/`, yours included. |

The switch binds a name, not an agent. While the Server manages the set, it can remove a listed
Supervisor and add the same agent under another name. Set `server_manages_set = false` too to close
that.

## Keys every block accepts

| Key | Default | Meaning |
|---|---|---|
| `type` | required | `"collector"`, `"command"` or `"icinga2"` |
| `name` | required | The Agent's `service.instance.name` and its directory. 1–32 lowercase letters, digits and `-`, unique in the file. A Managed Process never overwrites it. |
| `service_name` | the program's file name | The Agent type, `service.name`. A type the process reports, such as a Collector's `dist.name`, is dropped with a warning. May be a reverse FQDN; only empty is refused. |
| `endpoint_port` | `0` (ephemeral) | The Supervisor Endpoint's port on `127.0.0.1`. It always comes up; pin it when something connects. |
| `stop_timeout_secs` | `[supervisors]` value, `10` | Graceful-stop budget before a kill. |
| `apply_grace_secs` | `[supervisors]` value, `3` | How long a restarted process lives before a configuration is acknowledged `APPLIED`. `0` acknowledges on start. |
| `retain_previous_secs` | `[updates]` value, `86400` | How long the superseded version stays after an update. `0` deletes it on success. |
| `program_path` | unset: one file | Where the program sits in a package that is a tree ([more than one file](client-packages.md#agents-that-are-more-than-one-file)). |

### Wrapped and unwrapped kinds

`collector` and `command` know nothing about the agent they run, so their blocks say everything.
Every other kind is a **wrapper**: it knows its agent's program, layout and invocation. This release
carries one wrapper, [`icinga2`](#type--icinga2). Its block says which host runs it and little
else: two lines, and up to six for an Icinga 2 node that enrols.

- A block of a wrapper takes no key the wrapper supplies. Such a key is refused by name, in the file
  and in an offered set, before any process is touched.
- A wrapper corrects `stop_timeout_secs`, `apply_grace_secs` and `retain_previous_secs` where its
  agent needs it, and refuses them in a block. Icinga 2 needs sixty seconds to drain its checks and
  close its cluster connections, a property of Icinga and not of any host.
- The Client Agent reports one attribute per kind it carries, such as
  `supervisor.kind.collector = "true"`. A Deployment's Selector aims a set at Clients that run it.
- A block, or an offered set, naming a kind the build lacks fails as an unknown `type`, naming the
  kinds there are.

### Keys that were removed

Each fails at start with what to do instead, and is refused the same way in an offered set:

| Key | What answers it now |
|---|---|
| `package` | the Server aims packages by a Deployment's Selector |
| `accepts_packages` | every Agent consents; its program path decides |
| `working_dir` | the process starts in its program's directory |
| `reload_signal` | a kind that knows the agent; an unwrapped agent applies by restarting |
| `[supervisor.attributes]` | a Server label, keyed by the Agent's `instance_uid` |

## `type = "collector"`

| Key | Meaning |
|---|---|
| `binary` | The Collector program, a bare file name. |
| `args` | Extra arguments, appended after the `--config` flags the Supervisor builds. Placeholders expand. |
| `[supervisor.env]` | More environment, such as a value the configuration reads as `${env:VAR}`. Placeholders expand. |

- Every received entry is written to `config/` under its Configuration's name.
- Each **unroled** entry is passed as its own `--config`. A `supplementary` entry is written, never
  passed.
- A change restarts the Collector.
- The version is probed once with `--version`, so a Collector without the extension reports one.
- Distributions are on the
  [collector releases page](https://github.com/open-telemetry/opentelemetry-collector-releases/releases),
  one `.tar.gz` per platform, ready to upload as they are
  ([the walkthrough](rollout.md#2-build-the-artifact)). `binary` names the member:
  `otelcol-contrib`,
  `otelcol`.

**With the `opampextension`**, found only in the Contrib distribution, the Collector reports its own
description, health and effective configuration. Only its `service.*` attributes reach the Server,
never its type. Pin `endpoint_port` and point the extension at it:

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

The endpoint admits only the process its Supervisor started. At every start the Supervisor makes a
new token and hands it over as `OPAMP_SUPERVISOR_TOKEN`. A connection without
`Authorization: Bearer <token>` gets `401`. A configuration without the header loses its own
reports, not its supervision.

**Without the extension** no `endpoint_port` is needed:

```toml
[[supervisor]]
type = "collector"
name = "otelcol"
binary = "otelcol"
service_name = "otelcol"
```

## `type = "command"`

For a Foreign Agent: a program that speaks no OpAMP.

| Key | Meaning |
|---|---|
| `command` | The program, a bare file name. |
| `args` | Its arguments, verbatim apart from placeholders. |
| `[supervisor.env]` | More environment. |
| `version_args` | Arguments that print the version, such as `["--version"]`. The first SemVer 2.0.0 version in the output becomes `service.version`. Opt-in. **Also the preflight:** a staged package runs with them before the running one stops. A non-zero exit refuses the package with the program's message. |

- The process starts in its program's directory: `program/`, or the tree root of a tree package.
- It applies a configuration **by restarting**. A signal the process ignores looks like a working
  apply, so there is no `reload_signal`.
- Point it at the written entry with its own flag:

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

`fluent-bit-conf` is the name of the Configuration on the Server, and so the name of the file.

## `type = "icinga2"`

For Icinga 2 in the Agent role. It needs more than a program and arguments:

- it must be told where its state, its template library and its account are on **every**
  invocation;
- it creates none of those directories itself;
- it obtains a certificate from an Icinga master before it can do anything.

It is the one wrapper that keeps any keys. It keeps exactly the four that describe the
**installation this host is joining**. Nothing here can compute them: the ticket was minted on the
parent for one common name, and a node that differs from it does not enrol.

| Key | Meaning |
|---|---|
| `parent_host` | The Icinga master or satellite, as `host` or `host:port`; the port defaults to Icinga's 5665. Absent means a standalone node: no enrolment, no certificate, only local checks. |
| `node_name` | This node's `NodeName`, its certificate's common name and its Endpoint name. Icinga requires the three to be the same string. Defaults to this **host's FQDN**, which is what an operator following Icinga's own instructions feeds `pki ticket --cn`. Where no qualified name resolves, this Supervisor's name stands in. |
| `ticket_file` | The file holding this host's enrolment ticket, delivered as a `supplementary` Configuration in a Deployment aimed at this one Agent. Absent means the signing request waits for `icinga2 ca sign` on the parent. |
| `trusted_cert_file` | The parent's **own** certificate, not the CA that signed it, which the request compares against what the parent presents. Not named at all falls back to trust on first sight, which is logged as such. A named file that is not there makes enrolment wait for it, never fall back. |

Everything else is the kind's, because it is a property of the artifact or of Icinga:

- the daemon's name and place in the tree, and the Agent type it presents;
- its state, log, cache, spool and run directories beside the tree;
- the template library and check plugins inside it, and the `LD_LIBRARY_PATH` that makes the
  tree's own libraries win;
- the account it runs under and the console severity;
- the certificate renewal thirty days before expiry, and the sixty-second stop.

A block stating one of them is refused by name.

**Which delivered Configuration is Icinga's root** is stated by the fleet, not by this file. The
root Configuration carries `role = "main"`. Where the fleet marks none, the conventional name
`icinga2-conf` stands in. Two entries marked `main` are a reason not to start, naming both.

Listed in `remote_config_disabled`, it runs on the `role = "main"` entry or `icinga2-conf` you place
in its `config/` directory, and waits without one, saying so. A delivered block that adds it names
nothing beyond `type` and `name`: its other keys name the parent it enrols with and the
certificate it pins.

The recipe with everything around it is [Rolling out and managing Icinga 2](icinga2.md): building
the artifact, the ticket, the configuration, and what the fleet view shows. The artifact itself is
[`docs/artifacts/icinga2.md`](../artifacts/icinga2.md).

## How a block names its program

`binary` and `command` take a **bare file name**, such as `otelcol-contrib`. It names a file in
`<supervisor_dir>/<name>/program/`, which the Client creates and owns. So the Server may replace it,
and every Agent declares `AcceptsPackages` while `[packages] verification_key` is set.

- A path separator — `/usr/local/bin/otelcol`, `./x`, `bin/x` — fails the start, naming the rule.
- The name is **not** looked up in `$PATH`. The first copy arrives by package like every later one.
- To manage a program a package manager installed, repack it and deliver it from the Server. The
  [Icinga 2](icinga2.md) recipe shows that for a real agent.
- The start log names the program each Supervisor resolved to.

## Path placeholders

An absolute path in a command line goes stale when `supervisor_dir` moves or a Supervisor is
renamed. Placeholders expand in a `collector`'s or `command`'s `args` and `[supervisor.env]`, and
in the four keys of an `icinga2` block:

| Placeholder | Expands to |
|---|---|
| `${supervisor_dir}` | `<supervisor_dir>/<name>`, everything this Supervisor owns |
| `${config_dir}` | `<supervisor_dir>/<name>/config`, where received entries are written |

- **Any other `${…}` passes untouched.** Fluent Bit uses the same syntax. A misspelled placeholder
  such as `${config-dir}` passes too.
- **The program is never expanded**, in `binary` or `command`.
- **Expansion happens once, at start.**
