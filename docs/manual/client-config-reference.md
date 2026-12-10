# Configuration reference

[← The Client](client.md) · [User Manual](README.md)

Every key of `supervisor.toml`, and every file the Client keeps on disk. The annotated example is
[`config/supervisor.toml`](../../config/supervisor.toml).

Rules of the file:

- **Required:** `[tls] cert_file` and `key_file`. Without them the Client refuses to start.
- **Everything else** is optional and has the default below.
- **An unknown key fails the start.** One exception: a leftover
  [`[auth]`](client-connection.md#a-leftover-auth) is ignored with a notice.
- **No environment fallbacks.** What the file says is what runs.
- **A key added in a release** is unknown to an earlier one, which then refuses the file. Add it
  once the host runs the release that knows it.
- **Stored state wins** in two places. An
  [issued certificate](client-connection.md#tls-trust-and-identity) wins over `[tls]`.
  [Offered settings](client-connection.md#server-offered-connection-settings) win over `endpoint`
  and the intervals.

## Every key at a glance

| Section | Key | Default | `0` |
|---|---|---|---|
| top level | [`endpoint`](#top-level) | `"wss://127.0.0.1:4320/v1/opamp"` | |
| | `name` | `"Supervisor Agent"` | |
| | `service_namespace` | unset | |
| | `poll_interval_secs` | `30` | |
| | `heartbeat_interval_secs` | `30` | disables heartbeats |
| | `max_message_size_bytes` | `67108864` (64 MiB) | fails startup |
| | `max_artifact_size_bytes` | `1073741824` (1 GiB) | fails startup |
| | `state_dir` | `"client-state"` | |
| | `supervisor_dir` | `<state_dir>/supervisors` | |
| [`[attributes]`](#attributes) | any key outside `supervisor.` | none | |
| [`[tls]`](client-connection.md#tls-trust-and-identity) | `ca_file` | unset: the built-in roots | |
| | `cert_file`, `key_file` | required, unless `[enrolment]` names a token | |
| [`[enrolment]`](client-connection.md#with-an-enrolment-token) | `token_file`, `endpoint` | required in the section | |
| [`[proxy]`](client-connection.md#proxy-through-an-http-proxy) | `url` | required in the section | |
| | [`no_proxy`](client-connection.md#the-no-proxy-list) | `[]` | |
| | [`username`, `password_file`](client-connection.md#a-proxy-that-demands-authentication) | unset | |
| [`[packages]`](#packages) | `self_update` | `true` | |
| | `verification_key` | unset: no package is taken | |
| | `verification_key_ml_dsa` | unset: Ed25519 alone | fails startup without `verification_key` |
| | `archive_key` | unset | |
| | `probation_deadline_secs` | `1800` (30 minutes) | fails startup |
| | `rollback_retry_secs` | `21600` (six hours) | turns the retry off |
| [`[logging]`](client-logging-audit.md#where-the-services-logs-are) | `enabled` | `true` | |
| | `dir` | `<state_dir>/logs` | |
| | `keep` | `7` | fails startup |
| | `max_file_bytes` | `104857600` (100 MiB) | fails startup |
| | `max_total_bytes` | `1073741824` (1 GiB) | fails startup |
| | `remote_level_secs` | `3600` (one hour) | fails startup |
| [`[supervisors]`](client-supervisors.md) | `stop_timeout_secs` | `10` | |
| | `apply_grace_secs` | `3` | acknowledges on start |
| | [`delivered_env`](client-supervisors.md#the-server-can-manage-the-set) | `[]` | |
| | [`delivered_args`](client-supervisors.md#the-server-can-manage-the-set) | `false` | |
| | [`remote_config_disabled`](client-supervisors.md#switching-remote-configuration-off-for-one-supervisor) | `[]` | |
| | [`server_manages_set`](client-supervisors.md#keeping-the-supervisor-set-on-the-host) | `true` | |
| [`[updates]`](client-packages.md#package-updates-rollback-and-retention) | `retain_previous_secs` | `86400` (one day) | deletes on success |
| [`[gateway]`](client-gateway.md) | `listen` | required | |
| | `upstream_connections` | `10` | fails startup |
| | `max_connections` | `10000` | fails startup |
| | `max_carried_agents` | `10000` | fails startup |
| | [`package_cache_bytes`](client-gateway.md#the-package-cache) | `10737418240` (10 GiB) | fails startup |
| `[gateway.tls]` | `cert_file`, `key_file`, `client_ca_file` | required | |
| | [`bootstrap_ca_file`](client-gateway.md#enrolment-through-a-gateway) | unset | |
| [`[gateway.rate_limit]`](client-gateway.md#how-often-a-host-behind-it-may-be-heard) | `messages_per_sec` | `10` | fails startup |
| | `burst` | `300` | fails startup |
| `[[supervisor]]` | [each block's keys](client-supervisors.md#keys-every-block-accepts) | | |

`[logging]`'s `keep`, `max_file_bytes` and `max_total_bytes` fail at zero only while `enabled` is
`true`.

## Top level

| Key | Meaning |
|---|---|
| `endpoint` | The Server's OpAMP endpoint. `wss://` for WebSocket, `https://` for polling, both TLS 1.3. `ws://` and `http://` only to the IP literal `127.0.0.1` or `::1`; any other host, `localhost` included, fails the start. |
| `name` | The Client Agent's `service.instance.name`: your name for this Client, shown in the fleet view and matched by a Selector. Its `service.name` is always `supervisor`. |
| `service_namespace` | Reported as `service.namespace`, which *identifies* the Agent. Unset reports nothing. |
| `poll_interval_secs` | How often `https://` polls. Ignored on WebSocket. |
| `heartbeat_interval_secs` | The WebSocket heartbeat. `0` disables it and undeclares the capability. On HTTP every poll is the report. |
| `max_message_size_bytes` | The largest OpAMP message sent or accepted, either way, the Supervisor Endpoint included. A larger one is never sent; one from the Server is refused. |
| `max_artifact_size_bytes` | The largest package or self-update artifact downloaded; the Server's own limit by default. A larger download fails before it fills the disk. A Gateway caches none larger. |
| `state_dir` | Where the Client keeps its identity, remote configuration and offered settings. A self-update artifact streams here first, so it needs room for one binary. |
| `supervisor_dir` | Where the per-Supervisor directories live. See below. |

**The heartbeat also bounds silence** on a WebSocket, a Gateway's upstream included:

| Nothing arrives for | Then |
|---|---|
| half an interval | the Client pings |
| a whole interval (30 s with heartbeats off) | the connection ends and reconnects, as after a loss |
| opening a connection (TLS handshake and upgrade) | one interval too; at `1`, a round trip above about 300 ms never connects |

**`supervisor_dir`.** Set it where the programs must not live with the state: `/var/lib` is often
`noexec`, and sized for state rather than Collectors.

- Where it is the state directory itself, some Supervisor names are refused, at start and in an
  offered set: `instance-uid`, `config`, `packages`, `logs`, `gateway-packages`, `supervisors`.
- No Supervisor's directory may be the state directory or hold it.
- Outside the data root, the layout root and the state directory, `service install` creates and
  hands over nothing. Create it yourself, writable by the service's account only.

> **Moving `supervisor_dir` on a running host leaves the old tree behind**, `instance-uid`
> included. Every Supervisor then registers as a **new** Agent. Nothing migrates.

## `[attributes]`

Operator-defined attributes every Agent of this Client reports, for the Server's Selectors:

```toml
[attributes]
env = "prod"
region = "eu-central"
```

- They describe the **host**. Every Agent carries them, a new one from its first message.
- They are non-identifying, never override what the code reports under the same key, and a Managed
  Process never overrides them.
- A key starting `supervisor.` fails the start, naming it: quoted, dotted, or under
  `[attributes.supervisor]`. That namespace holds the kinds (`supervisor.kind.*`) and
  `supervisor.package.version`. The Server refuses a label there too.
- `opamp_fleet.package.signature` fails the start too, quoted or dotted. The Client reports it
  from its keys ([`verification_key_ml_dsa`](#packages)), and the Server refuses a label with it.
- An entry for `service.name` or `service.instance.name` is ignored. The Supervisor reports both.
- To tag **one** Agent, set a Server label (`PUT /api/v1/agents/<uid>/labels`). It applies at once.
  A label on the Client Agent holds for all its Agents, below their own labels.
- A block's `[supervisor.attributes]` no longer exists and fails the start.

**What every Agent reports without configuration:**

| Attribute | From |
|---|---|
| `service.name` | the type: `supervisor` for the Client Agent; the block's `service_name` or program file name for a Supervisor |
| `service.instance.name` | `name` of the file or of the block |
| `service.instance.id`, `os.type`, `os.name`, `os.version`, `os.description`, `host.name`, `host.arch`, `host.id` | the host and the Agent |
| `service.version` | the Client's build version, or what the Managed Process reports about itself |
| `supervisor.package.version` | the Package version a Supervisor last installed; the Server holds the next Package against it |

- **An attribute the host cannot answer is left out**, never empty. A container without
  `/etc/machine-id` reports no `host.id`.
- **A Managed Process states only its own `service.*` attributes**, such as its version.
  `host.*`, `os.*`, `supervisor.*` and its own namespaces are dropped, such as a Collector's
  `agent_description.non_identifying_attributes` and resource attributes.
- Within `service.*` it cannot restate `service.instance.id`, `service.instance.name`, a set
  `service.namespace`, or a key `[attributes]` sets.
- **It never states the type.** A type it reports, such as a Collector's `dist.name`, is dropped.
  A warning names the Supervisor, both values and `service_name`.

## `[packages]`

```toml
[packages]
self_update = true
verification_key = "<hex-encoded Ed25519 public key>"
verification_key_ml_dsa = "<hex-encoded ML-DSA-65 public key>"
archive_key = "the key an encrypted .7z was packed with"
probation_deadline_secs = 1800
rollback_retry_secs = 21600
```

| Key | Meaning |
|---|---|
| `self_update` | Consent for the Server to replace this Client. An absent key or section consents. `false` withdraws it; Supervisors still take packages. Needs `verification_key`. [More](client-self-update.md). |
| `verification_key` | **Required to take any package.** Each artifact's Ed25519 signature must verify against it. Without it no Agent declares `AcceptsPackages`, and the start says so once. An offer anyway is refused before download, `InstallFailed`, naming the key. A malformed key fails the start. Make it with `opamp-fleetctl package keygen` ([the Server](server.md#packages-and-deployments-distributing-software)). |
| `verification_key_ml_dsa` | With it, each artifact's ML-DSA-65 signature must verify against it as well, the Client's own update included. Every Agent then reports `opamp_fleet.package.signature = ed25519+ml-dsa-65`, and an offer without both signatures is refused before download. Valid only beside `verification_key`. Set alone, or malformed, it fails the start naming the key. It needs a Client built with the `post-quantum` feature, as every release artifact is; built without it, the Client fails the start naming the feature, and an install fails on `package-signing-key-ml-dsa.pub` for a new file. A self-update to such a build fails each start and rolls back ([probation](client-self-update.md#probation-commit-or-rollback)): give a host with the key release artifacts, or a build with the feature. The Server never sets it. Make it with `opamp-fleetctl package keygen --ml-dsa` ([both signatures](client-packages.md#both-signatures)). |
| `archive_key` | Opens an encrypted `.7z`. One secret for the fleet. The Server never learns it; the artifact opens only on the host that runs it. |
| `probation_deadline_secs` | How long a new Client version has, from the switch, to commit. The new version reads it from its own file. |
| `rollback_retry_secs` | How long after a rollback the Client asks once more for the rolled-back version. A second rollback is final. |

**Not here:** which artifact a Supervisor gets is a Deployment's decision, and downloads come only
from the Client's own origin.

**Moving a host to both signatures.** An install writes `verification_key_ml_dsa` from
`package-signing-key-ml-dsa.pub` among the fleet's files
([Files beside the program](client-install.md#files-beside-the-program)); an installed host keeps
its file and moves by an edit of it:

1. Update the Server and every Gateway the host reaches, and sign each Package and floor it is to
   take with both keys ([both signatures](client-packages.md#both-signatures)). Until then the
   host takes no package and keeps no new floor.
2. Add the line under `[packages]`, beside `verification_key`, with the public key
   `opamp-fleetctl package keygen --ml-dsa` printed:

   ```toml
   [packages]
   verification_key = "<hex-encoded Ed25519 public key>"
   verification_key_ml_dsa = "<hex-encoded ML-DSA-65 public key>"
   ```

3. Restart the service. A key set alone, or malformed, fails the start naming it.

Its Agents then report `opamp_fleet.package.signature = ed25519+ml-dsa-65`, and the Server sends
them both signatures. Deleting the line and restarting returns the host to Ed25519 alone.

**Every install writes `self_update`** into the file it creates:

| Path | Writes |
|---|---|
| `service install --no-self-update`, the MSI's cleared checkbox, `SELFUPDATE=0` | `false` |
| `--interactive`, every other path | `true` |

**Removed keys and sections** fail the start with a message naming the replacement:

| Removed | Instead |
|---|---|
| `[packages] allowed_sources` | nothing: downloads come only from the Client's own origin. Delete it. |
| `[self_update]` | `[packages] self_update`. `enabled = false` becomes `self_update = false`; `package` has no replacement. Change it by hand before the host takes this release. |

## On-disk layout

Two roots. The **layout root** holds what a package can put back. The **data root** holds what
nothing can put back: the identity, the certificate and key, and the configuration from you and the
fleet.

```mermaid
---
config:
  look: handDrawn
---
flowchart LR
    subgraph L["layout root — replaceable"]
        V["versions/product-version-commit/supervisor"]
        CUR["current"] --> V
    end
    subgraph D["data root — irreplaceable"]
        T["supervisor.toml"]
        S["state/ (state_dir)"] --> SV["supervisors/name/"]
    end
    SVC["service"] -->|"runs current/supervisor"| CUR
    PATHL["opamp-fleet on PATH"] --> CUR
```

```
<layout-root>/                       the program, replaceable
  versions/<product>-<version>-<commit>/supervisor
  current -> versions/<product>-…/

<data-root>/                         everything a reinstall cannot recreate
  supervisor.toml
  state/
```

Directories carry the **product** name. The file inside is the **program**, `supervisor`. Two
products built from this source differ in the first and share the second, so one release updates
both.

### Where the roots are

| Platform | Scope | Layout root | Data root |
|---|---|---|---|
| Linux | system | `/opt/<product>` | `/var/lib/<product>` |
| Linux | user | `$XDG_DATA_HOME/<product>` (else `~/.local/share`) | *the same* |
| macOS | system | `/Library/Application Support/<product>` | *the same* |
| macOS | user | `~/Library/Application Support/<product>` | *the same* |
| Windows | system | `%ProgramData%\<product>` | *the same* |
| Windows | user | `%LOCALAPPDATA%\<product>` | *the same* |

- `--root` overrides the layout root. Given alone, both live in it, and its file labels and
  permissions are yours. `--data-root` names the other half. No path is compiled in.
- **Only Linux at system scope splits**, because of SELinux. A file under `/var/lib` has a type an
  enforcing policy will not let systemd execute. `/opt` is an entry point for third-party software,
  and files staged there later inherit it, so an update needs no relabeling.
- **Windows keeps one root** under `%ProgramData%`, MSI or not. The service's account writes the
  layout for the self-update. A writable tree under `Program Files` would be a privilege-escalation
  surface.
- The MSI's folder, `C:\Program Files\<product>` by default, is no root. It holds the delivered
  program alone.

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

- The service runs `<layout-root>/current/supervisor`. Switching versions never registers it again.
- A directory name carries the plain `MAJOR.MINOR.PATCH`, without pre-release, and the commit.
- `current` is a symlink on Linux and macOS, and a junction on Windows, which needs no privilege.
- On Windows `service install`, `config`, `uninstall` and a self-update hold the layout root open
  from their first write to their last. Nobody renames or deletes it meanwhile.

### Inside the data root

```
<data-root>/
  supervisor.toml           the file you edit
  server-ca.pem             the copy of the answered CA, if the questionnaire wrote the file
  state/                    the state directory, state_dir
    supervisors/            one directory per Agent
```

**`instance-uid` matters most.** It makes this host *the same* Agent across restarts and upgrades.
Delete it and the Server sees a new host, while the old row lingers. Nothing regenerates it.

**Which state directory.** The one `--state-dir` names, else the registration's, so an upgrade
never moves it. A first install takes `state_dir` from the file when it is an absolute path beneath
the data root or the layout root. It refuses one elsewhere. Left alone, it is `<data-root>/state`.

Each file is the Client's alone. Only the Supervisors' directories are shared with a process
account's group ([On Linux](client-process-account.md#on-linux)).

| Path in `state_dir` | What it holds | There while |
|---|---|---|
| `instance-uid` | the Client Agent's identity | always; nothing regenerates it |
| `client-cert.pem`, `client-key.pem` | the issued certificate and its key | from the enrolment on |
| `client-key.pending.pem`, `client-csr.pending.pem` | the key and request of an enrolment or renewal | until the Server answers |
| `client-cert.pending.pem` | an issued certificate being put in force | until a start completes the swap |
| `enrolment-token` | the enrolment token `service install` copied, `[enrolment] token_file` | until the Client connects with its issued certificate |
| `connection-settings.pb` | settings the Server offered; they override the file | from an accepted offer on; delete it to return to the file |
| `remote-config.pb` | the Supervisor set the Server delivered last | from the first applied set on |
| `config/` | that set's entries as written | as `remote-config.pb` |
| `installed-package.json` | the Client version a package installed | from the first committed self-update on |
| `package-high-water.json` | the highest version installed per Agent type | see [the high-water mark](client-packages.md#a-supervisor-never-goes-back) |
| `package-floors.json` | the highest signed floor per Agent type | see [A signed floor](client-packages.md#a-signed-floor) |
| `packages/` | staging for the Client's own update | during a download |
| `self-update.json` | the self-update record: a version on probation, the outcome the Server has not heard yet, the one retry a rollback earns, and the last failed offer | while any of the four stands |
| `last-panic.json` | the last panic of the running version | until a run of another version |
| `audit/` | the audit record, `audit.<n>.jsonl` | always, up to 100 MiB |
| `logs/` | the service's log | written by the service, up to 1 GiB |
| `gateway-packages/` | a Gateway's package cache and its `bindings` | with `[gateway]` |
| `supervisors/` | one directory per Agent, unless `supervisor_dir` is elsewhere | with `[[supervisor]]` blocks |

Where each is explained: [self-update](client-self-update.md),
[log](client-logging-audit.md#where-the-services-logs-are),
[panic](client-logging-audit.md#when-the-client-panics),
[audit record](client-logging-audit.md#the-audit-record).

A version before 0.8.9 keeps `update-marker.json` and `update-outcome.json` instead
([Going back to a version before 0.8.9](client-self-update.md#going-back-to-a-version-before-089)).
No release from 0.8.12 on reads or writes either.
A build of 0.8.9 from before its release may have left `update-retry.json` or `update-echo.json`.
No release reads either, and both may be removed.

### One directory per Agent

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

- **Staging sits beside the program**, so an install is a rename in one filesystem. A rename
  either happened or did not.
- **Removing a block removes the directory**, whole: program, packages, configuration, identity.
- **A directory no block names** is reported at start and never deleted. A typo costs a warning,
  not an identity.
- `config/` is what `${config_dir}` expands to. A Configuration with a role is written here too and
  named in `.supplementary`, so the program is not started with it.

**The tombstone.** Before deleting a removed Agent's directory, the Client renames it to
`.purge-<name>-<hex>` beside the others. An Agent added again under that name starts fresh.

- `<hex>` is 17 or more lowercase hex digits. `.purge-backup-20241001` is no tombstone.
- A tombstone that cannot be deleted stays, with a warning, and nothing in it is used again. A file
  held open, or one the process account wrote, may cause it.
- The Client removes it again at the next start and with the next removal of a Supervisor. Each
  start warns until it is gone.
- With a process account, each try waits for the second service as a purge does. A try that does
  not reach it warns.
- No other unnamed directory is touched.

### What the packages add

```
/usr/libexec/<product>/supervisor    the payload, off PATH
/usr/bin/<product>  ->  /opt/<product>/current/supervisor
```

- The `.deb` and `.rpm` deliver one file and let the program lay out the rest. The package manager
  owns the payload; the layout under `/opt` is the program's.
- The command on `PATH` resolves through `current`, so it is always the running version.
- The MSI delivers into its folder and runs the same install, so Windows ends up with the same
  structure.
- **On Windows** a system-scope `service install` adds `<layout-root>\current` to the machine
  `Path`, once. `supervisor --version` then answers for the running version.
- The entry is compared without case, quotes or a trailing backslash. Running programs are told the
  environment changed; a shell opened before may need reopening.
- A failed change still registers the service and warns, naming the entry; add it by hand.
- Two products on one host each add their own entry; `supervisor` runs the one listed first.
