# The Client

[← User Manual](README.md) · [← The Server](server.md)

The Client runs on every managed host. It is one process, installed as an operating-system
service on Linux, macOS and Windows. It supervises local programs, applies the configuration the
Server sends them, reports what they do, and replaces their binaries and its own. In Gateway Mode
it also carries other Clients to the Server.

## At a glance

| | |
|---|---|
| Program | `supervisor` on disk; `opamp-fleet` on `PATH`, through the `current` pointer |
| Service | `opamp-fleet` under systemd, launchd and the Windows SCM |
| Configuration | `supervisor.toml`, TOML, edited by hand; an unknown key stops the start |
| Proof of membership | a client certificate in every TLS handshake, and nothing else |
| Transport | `wss://` (the Server sends at once) or `https://` (polled); TLS 1.3 off the host, plaintext only to the loopback ([more](client-connection.md#transport-and-tls)) |
| Agents it presents | the Client Agent, always, and one more per `[[supervisor]]` block |
| Packages | signed ones only, and only while `[packages] verification_key` is set |
| Self-update | consented by default; needs the verification key and an installed service |
| Exit codes | `10`: a self-update switched or rolled back, and the service manager restarts it; `101`: a panic. The Client never restarts itself. |

## The pages

| Page | Read it to |
|---|---|
| [Installing and removing](client-install.md) | install by hand, answer the questionnaire, run the service under an account; uninstall and purge |
| [Native packages and scripts](client-install-packages.md) | install from a `.deb`, `.rpm` or `.msi`, with `install.sh`, `install.ps1` or winget |
| [Process account](client-process-account.md) | run the Managed Processes under an account apart from the Client's |
| [Connecting and enrolment](client-connection.md) | choose a transport, enrol a new host, and see what the Server may change |
| [Why a client certificate](client-identity.md) | understand why TLS alone is not enough, why no token stands in for the certificate, and what its renewal buys |
| [Supervisors](client-supervisors.md) | put a Collector or any other program under management, and decide who owns the blocks |
| [Package updates](client-packages.md) | follow a package from the offer to the swap, with resume, floors and rollback |
| [Updating the Client itself](client-self-update.md) | follow one self-update: hold, switch, probation, commit or rollback, retry |
| [Gateway Mode](client-gateway.md) | carry other Clients across a network boundary |
| [Logs, audit and telemetry](client-logging-audit.md) | find the log, raise its level, read a panic, verify the audit record |
| [Configuration reference](client-config-reference.md) | look up every key, its default and what a zero does, and every file on disk |
| [Troubleshooting](client-troubleshooting.md) | go from a symptom to its cause and fix |

## What the Client does

```mermaid
---
config:
  look: handDrawn
---
flowchart LR
    SM["service manager<br/>systemd · launchd · SCM"] -->|"starts current/supervisor"| C
    subgraph host["managed host"]
        C["Client<br/>(Client Agent)"] --> S1["Supervisor otelcol"] --> P1(["Collector"])
        C --> S2["Supervisor fluent-bit"] --> P2(["Foreign Agent"])
    end
    C <-->|"one TLS 1.3 connection,<br/>every Agent on it"| SRV[("Server")]
    C -.->|"or through"| GW["Gateway"] -.-> SRV
```

| It… | How |
|---|---|
| presents Agents | The Client Agent reports the version the host runs. Each Supervisor is one more Agent. All share one connection. |
| supervises processes | It starts, watches and restarts them, and stops them gracefully on shutdown. |
| restarts on command | Each restart command restarts the process once, and the Agent reports how it went: executing, then completed once the process runs again, or failed with the reason. A command sent again under the identifier it handled last restarts nothing and is answered with its status. |
| applies Configurations | It writes each entry under its Configuration's name, points the process at it, and reports `APPLIED` or `FAILED` with the hash. |
| reports | Health, effective configuration and version of each Managed Process. It relays the `service.*` attributes a Collector with the `opampextension` reports. |
| installs packages | Signed, verified, health-gated, rolled back if the new version does not stay up. See [Package updates](client-packages.md). |
| updates itself | It stages the new version beside the running one and asks the service manager for a restart. See [Updating the Client itself](client-self-update.md). |
| takes connection settings | A heartbeat interval, an endpoint or an issued certificate, each proved by connecting first. See [Connecting](client-connection.md#server-offered-connection-settings). |
| keeps records | A capped log, a hash-chained audit record and a note of its last panic. See [Logs, audit and telemetry](client-logging-audit.md). |

The Client Agent reports `supervisor.toml` as its effective configuration. Secret values are
masked as `***`: `[packages] archive_key`, and `bearer_token` and `password` of a leftover `[auth]`.
The Server stores what it receives.

## How it is built

| Idea | What it buys | Where it stops |
|---|---|---|
| **One connection, several Agents.** `instance_uid` is the only routing key. | A connection may drop, and an Agent may move between connections, with nothing to re-establish. A Gateway forwards without reading. | The fleet view has more rows than hosts. A Selector aims at an Agent, not a host. |
| **The Client is its own Agent**, type `supervisor`. | Every host shows its version. The Client takes configuration and updates the same way as anything else. | — |
| **Two names per Agent**: the type (`service.name`) and the instance name (`service.instance.name`). | Aim at the type to reach every Agent of a kind, at the instance name to reach one. | A package or Configuration for one type reaches no Agent of another. |
| **The service runs `<root>/current/supervisor`.** `current` is a pointer to one of several version directories. | An update moves the pointer. Nothing is registered again, and a locked Windows executable never has to be overwritten. | — |
| **The configuration file has two owners.** You own the file; the Server may send the `[[supervisor]]` blocks. | Your endpoint, identity and logging stay yours. | See [Who owns the blocks](client-supervisors.md#the-server-can-manage-the-set). |
| **Seven operations for every kind**: install, uninstall, start, stop, update, reload, apply-configuration. | A new kind adds a plugin, not a concept. Delivery, health gate and rollback work for it unchanged. | This release carries three kinds: `collector`, `command` and `icinga2`. |
| **One directory per Supervisor**: identity, configuration, program, staging. | An install is a rename inside one filesystem. Removing a block removes its directory whole. | A directory no block names is reported, never deleted. |
| **The Client owns what it runs.** A program is a bare file name in that directory. | Targeting, version rules, health gate and rollback apply to every Managed Process. | It does not supervise software it cannot replace. Repack a vendor agent as a package first. |

The instance name of the Client Agent defaults to `Supervisor Agent`. It is not the type on purpose,
so the two columns of the fleet view differ on hosts nobody has named yet. Admission is a trust
boundary at the endpoint: an Agent that gets in is believed about who it is.

The command on `PATH` is named after the **product** (`opamp-fleet`). The file it resolves to is
named after the **program** (`supervisor`). Two products built from this source therefore share a
host without a clash. From an unpacked archive there is no link; run the file itself.

### What the Client does not do

| It does not… | Because |
|---|---|
| authorize per Agent | The trust boundary is the endpoint, not the row. |
| run a program it did not install | An absolute path in a block fails the start. |
| install an unsigned package | Without a verification key it takes none at all. |
| invent telemetry semantics | Metrics and logs follow the OpenTelemetry conventions. Spans carry this project's operation names and the standard's status. |
| keep state keyed to a connection | So a reconnect, or a Gateway, changes nothing. |
| start without its configuration file | The defaults hold no client certificate. Coming up anyway would dial a development endpoint and manage nothing, unnoticed. |

## Running it in the foreground

```console
$ supervisor --config /etc/opamp/supervisor.toml     # foreground; `run` is implied
$ supervisor run --config /etc/opamp/supervisor.toml # the same, said explicitly
$ opamp-fleet --version                              # the full version string of the running build
```

| Global flag | Meaning |
|---|---|
| `--config <path>` | The configuration file. Default `supervisor.toml` in the working directory. `service install` alone reads "not given" as `supervisor.toml` in the data root. |
| `--state-dir <dir>` | Overrides the file's `state_dir`. `service install` writes it into the unit. A later install keeps it unless this flag names another. |

- The Client reads no setting from its environment. The flags say only where the file is.
- Logging goes to stderr at the level `RUST_LOG` names, default `info`. In the foreground no log
  file is written.
- `SIGTERM`, `Ctrl-C` or an SCM stop ends it. It sends the OpAMP `agent_disconnect` first, so the
  fleet view shows a deliberate stop.

To run it as a service, see [Installing and removing](client-install.md).

## Sections that moved

Links from earlier releases point at these places. The text now lives on the topic pages.

### Managed Processes under a process account

See [Process account](client-process-account.md).

### What a Gateway keeps on disk

See [Gateway Mode](client-gateway.md#what-a-gateway-keeps-on-disk).
