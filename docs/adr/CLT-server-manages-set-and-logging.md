# CLT-server-manages-set-and-logging: The Server manages a Client's Supervisor set and may raise its log level, the host may keep it or one Supervisor's configuration, and a repeated offer is applied once

- **Status:** 🟢 accepted
- **Date:** 2026-12-03
- **Deciders:** Markus Brigl
- **Applies to:** crates/fleet-agent/src/reconfigure.rs (the Supervisor-set apply), crates/fleet-agent/src/config/mod.rs (the `server_manages_set` and `remote_config_disabled` keys), the capability set and the handling of a received or stored remote configuration of the Client Agent and of a Supervisor's Agent in crates/fleet-agent/src/supervisor/agent.rs and crates/fleet-agent/src/supervisor/agent/remote_config.rs, the delivered-block check (`check_delivered_block`) in crates/fleet-agent/src/supervisor/mod.rs and crates/fleet-agent/src/supervisor/delivered.rs and what each kind states for it, the stored `remote-config.pb` and entry files in crates/fleet-agent/src/platform/storage.rs, the `[supervisors]` section of supervisor.toml (`delivered_env`, `delivered_args`, `server_manages_set` and `remote_config_disabled`), and the `[logging]` table an offered entry may carry

## Context

This ADR decides three things:

- the Supervisor set the Server manages on a Client;
- the two switches by which a host narrows that, `server_manages_set` and
  `remote_config_disabled`;
- what a Client does with an offer of a configuration it already holds.

An offered entry may also carry a `[logging]` table, by which the Server raises the Client's log
level ([CLT-log-level-raised-remotely](CLT-log-level-raised-remotely.md)). The Client reads that
table from the offer and never writes it to the file.
[CLT-plugins-act-through-the-core](CLT-plugins-act-through-the-core.md) decides Supervisor Mode,
its kinds and the port they act through.

What the fleet needs to manage on a Client is which Supervisors it runs. Everything else in
`supervisor.toml` ([CLT-installed-service-capped-log](CLT-installed-service-capped-log.md)) is
host-local trust and wiring: the Server endpoint, the credential, the state directory and the
instance name. A Server that could rewrite it could cut a Client off with one bad delivery. The
specification allows an Agent's effective configuration to merge in local configuration. It bounds
a remote configuration to its Supervisor and the Client's list of Supervisors (Q-5).

The program a Supervisor spawns is itself a trust anchor. A Server that could name any program on
the host would have fleet-wide code execution that bypasses signature verification entirely. So
would anyone who compromised the Server without the package-signing key. Keeping a delivered block
to a program from its own directory, a program that arrived as a signed package, prevents that.

That is not enough on its own. A block's `env` and `args` would pass to that program unchecked,
with placeholders expanded in both
([CLT-plugins-act-through-the-core §31](CLT-plugins-act-through-the-core.md)). A Server could
deliver a shared object as a configuration entry and then a block with `LD_PRELOAD` pointing at it.
The loader would run that object as the account the Managed Process runs under
([CLT-accounts-network-and-sysusers](CLT-accounts-network-and-sysusers.md)). Any signed program
that loads a plugin or a script named in its arguments reaches as far. A kind setting that names a
file the Supervisor reads reaches as far as the host's files. A kind that reads such a file and
sends its content to a peer the block names sends whatever file a delivered block points it at, to
whatever peer that block names. [`HARDENING.md`](../HARDENING.md) lists the bound on both under
*What already holds*. The specification puts security before convenience. What a compromised
Server can make a Supervisor block do on a host must stop at the signature. What an Agent's own
configuration language allows its process to do stays the product's.

Who manages a host's Supervisor set is one question, answered for the fleet and, by a switch, for
one host (clauses 13 to 19). Which Supervisors take their configuration from the Server is a
question of the same host-local section, answered per Supervisor (clauses 20 to 27).

A remote configuration is one of the channels by which the Server causes code to run on a host
([`HARDENING.md`](../HARDENING.md), *The channels that put code on the host*). The Server can write
any files into a Supervisor's own `config/` directory and restart its process. What the agent's
configuration language allows, it allows as the process's account: a command a configuration
names, a Collector receiver bound to any port. Package delivery on the same channel stops at a
signature the operator's key makes
([PKG-signed-packages-and-delivery](PKG-signed-packages-and-delivery.md)). A remote configuration
has no such stop. An operator may run an agent whose configuration is too sensitive to take from a
compromised Server, or which another system already configures.

A switch per Supervisor binds a name, not an agent, while the Server manages the set. The Server
can remove a listed Supervisor and deliver the same agent under another name, which is not listed.
Through the set the Server adds, changes, restarts and purges Supervisors on the host. The Protocol
Baseline allows remote configuration to be switched off: *"Remote configuration capability can be
disabled if necessary"* (OpAMP specification, *Configuration*).

What the Server may change on a host is bounded by what the host takes, not by what the Server
sends. The Server manages the set of `[[supervisor]]` blocks through the Client Agent. Every other
key of `supervisor.toml`, the `[supervisors]` section among them, is host-local and out of its
reach (clause 1). A switch written inside a `[[supervisor]]` block would be one the Server can
delete by delivering the block again without it. The switches therefore live in `[supervisors]`.
The one per Supervisor is keyed by the Supervisor's `name`, which is unique across blocks and
names its directory ([CLT-plugins-act-through-the-core §15](CLT-plugins-act-through-the-core.md)).

The Client Agent is built by `AgentState::new` in `crates/fleet-agent/src/supervisor/agent.rs`. It
declares the constant `AGENT_CAPABILITIES`: `ReportsStatus`, `AcceptsRemoteConfig`,
`ReportsEffectiveConfig`, `ReportsRemoteConfig`, `ReportsHealth`,
`AcceptsOpAmpConnectionSettings`, `ReportsConnectionSettingsStatus`, `ReportsOwnMetrics`,
`ReportsOwnTraces` and `ReportsOwnLogs`. `build_engine` in
`crates/fleet-agent/src/supervisor/mod.rs` adds `ReportsHeartbeat` when heartbeats are enabled. It
adds `AcceptsPackages` with `ReportsPackageStatuses` when `[packages] self_update` consents and a
verification key is configured
([CLT-self-update-one-lifecycle](CLT-self-update-one-lifecycle.md)). The Client Agent's effective
configuration is the redacted text of `supervisor.toml`. Only `AcceptsRemoteConfig` and
`ReportsRemoteConfig` concern the set. `AgentState` can be restored without both bits. It then
ignores an offer that arrives anyway, and logs it once per hash in a bounded set
(`ignored_configs`).

The Client Agent stores an applied set too. Once the Supervisor-set apply succeeded,
`config_applied` writes it with `store_remote_config`: `remote-config.pb` and one copy of each
entry under `config/`, both in `state_dir`. Nothing runs on those files, since the set they carry
is already in `supervisor.toml` (clause 5). Restoring them at start reports `RemoteConfigStatus`
`APPLIED` with the stored hash, which tells the Server the Client runs that set. The Server offers
a set only while the reported hash differs
([SRV-configurations-compose-one-map §3](SRV-configurations-compose-one-map.md)).

The Server offers a remote configuration only to an Agent declaring `AcceptsRemoteConfig`
([SRV-configurations-compose-one-map §3](SRV-configurations-compose-one-map.md), `offer` in
`crates/fleet-server/src/fleet/rollout.rs`), as the Baseline requires. A Client's capabilities bind
what it reports and acts on
([SEC-connection-settings-never-plaintext §17](SEC-connection-settings-never-plaintext.md)). Read
the other way, an Agent that does not declare a capability does not act on it. A Client whose
Client Agent, or a Supervisor's Agent, does not declare the bit is therefore offered no remote
configuration, with no change on the Server.

What a Supervisor runs without a remote configuration follows from how each kind finds its
configuration. Every kind reads it from the Supervisor's own `config/` directory,
`<supervisor_dir>/<name>/config/`. There `store_remote_config` writes one file per entry and
records roles in `.supplementary`
([SRV-configurations-compose-one-map §6](SRV-configurations-compose-one-map.md)):

- `collector` passes every unroled file in `config/` as its own `--config`, then the block's
  `args`. With no such file it does not start, and reports *awaiting configuration*
  (`collector_spec`,
  [CLT-plugins-act-through-the-core §18](CLT-plugins-act-through-the-core.md)).
- `command` always starts with the block's `args` and `env`. Whatever configuration the Foreign
  Agent reads is the one those arguments name, `${config_dir}` included.
- A wrapped kind points its agent at the entry its own ADR names, or at a root it finds by a role
  its ADR defines. With no such entry it either does not start and reports what it awaits, or
  starts the agent and the Runner reports its exit, as its ADR decides. A setting of a wrapped kind
  that names a file the Supervisor reads is the block's, wherever it points.

No kind reads a Supervisor's stored `remote-config.pb` itself. At start it restores the
`RemoteConfigStatus` `APPLIED` with the stored hash, and the configuration the Agent echoes as its
effective one (`AgentState::new`). What a kind runs on is the entry files beside it. Ignoring the
`.pb` alone would leave a listed Supervisor running the Server's last configuration from those
files.

A `[[supervisor]]` block configures its process too, not only the files in `config/`, and the
Server delivers the blocks. A `collector` or `command` block does it through `args` and `env`. A
Collector reads a whole configuration from `--config=yaml:…` or `--config=env:VAR`. Where the
operator set `[supervisors] delivered_args` or `delivered_env`, a block the Server delivers may
bring new ones (clause 10). The other keys of a block configure the process as well. A setting a
wrapped kind keeps is a decision about how its agent runs
([CLT-plugins-act-through-the-core §22](CLT-plugins-act-through-the-core.md)): which peer it talks
to, under what name, which certificate it trusts. Clause 11 lets a delivered block point a file
setting at a file inside its own `config_dir`. For a listed Supervisor no remote configuration
writes that file, so it does not exist. A kind that falls back to a weaker default when a named
file is missing then runs the operator's agent on what the Server chose. For a listed Supervisor,
any key a delivered block may change is a remote configuration under another name.

**One offer of a configuration reaches a Client twice in the normal case.** After a rollout, a
heartbeat that left the Client before the Server's offer arrived still names the old hash. The
Server answers it with the offer again. A second apply would wait behind the first. It would
restart the Managed Process once more after the first had reported `APPLIED`: on a test host a
flaky end-to-end test, on a production host a needless restart. A package offer is treated the same
way: a repeat of the hash installed or in flight is ignored
([PKG-signed-packages-and-delivery §49](PKG-signed-packages-and-delivery.md)).

## Decision

We will let the Server manage a Client's Supervisor set within bounds the host sets, and apply each
offered configuration hash once.

- The Server replaces the set of `[[supervisor]]` blocks and nothing else in the file.
- The host stops that with `[supervisors] server_manages_set = false`.
- A delivered block brings no environment, arguments or host paths that reach past what its
  package's signature covers.
- The operator names Supervisors in `[supervisors] remote_config_disabled`. Their Agents neither
  declare nor act on remote configuration. They run only on what the operator placed on the host.
- An Agent takes an offer of the hash it is applying or has applied as a report, not a second
  apply.

1. **The Server manages the set through the Client Agent, and only the blocks are read.**
    - A remote configuration offered to the Client Agent is a Configuration stated for the Agent
      type `supervisor`
      ([SRV-configurations-compose-one-map](SRV-configurations-compose-one-map.md)).
      The Client parses it entry by entry as TOML.
    - The union of the entries' `[[supervisor]]` blocks, in entry-name order, is the offered set.
    - The Client ignores every other top-level key, except `[logging]`.
      [CLT-log-level-raised-remotely](CLT-log-level-raised-remotely.md) reads that table. Nothing
      writes it to the file.
    - What the Client takes enforces the boundary. The Client does not police what the Server
      sends.
    - The offer fails on a duplicate `name` within or across entries. It fails on an entry that is
      not TOML. It fails on a block the startup parser would refuse.

2. **An offered set is validated as startup would read it, before anything stops.**
    - The merge is the running file's globals with the offered blocks.
    - Each block passes the same checks startup applies:
      - kind known;
      - program key present and well-shaped;
      - `service_name`, `endpoint_port` and timing as this decision allows them;
      - retired keys refused;
      - the kind's strict settings parsed through the side-effect-free `Plugin::check`.
    - The Client reports a set that fails as `FAILED` with the reason. Nothing is stopped, nothing
      is written, and the running set stays in force.

3. **A delivered block may name only a Client-owned program.**
    - The apply path checks that every offered block's program resolves inside the Supervisor's
      own `program/`.
    - [CLT-plugins-act-through-the-core §27](CLT-plugins-act-through-the-core.md) already refuses
      every other shape for every principal. This check therefore cannot fire today.
    - It stays as defence in depth against a future shape. It lives in the apply path, which knows
      the block came from the Server.

4. **The apply is a diff keyed by Supervisor `name`, in a fixed order.** Comparing running and
    offered blocks yields removed, changed (any key differs), added and unchanged. Then:
    1. The removed and changed Supervisors stop. A removed one is uninstalled
       ([CLT-plugins-act-through-the-core §9](CLT-plugins-act-through-the-core.md)). A changed one
       is only stopped. Their Agents send `agent_disconnect`.
    2. The Client writes the merged document to `supervisor.toml`.
    3. The Client purges the removed Supervisors' directories
       ([PKG-versions-high-water-mark-floor §13](PKG-versions-high-water-mark-floor.md)).
    4. The changed and added Supervisors start from the file just written. An added one introduces
       itself as a new Agent on the running connection.

    Unchanged Supervisors keep running untouched. A failed write restarts the stopped Supervisors
    from the still-standing old file. A crash before the write restarts into the old file. A crash
    after it restarts into the new one. Both converge, because startup builds exactly what the file
    says.

5. **`supervisor.toml` remains the single truth.**
    - There is no overlay and no second file. After an apply the file is the configuration.
    - It is the same file the operator reads. The Client Agent reports it as its effective
      configuration, refreshed in the same step.
    - An offline restart runs the delivered Supervisors because they are in the file.
    - The Client replaces only the `[[supervisor]]` array, by editing the document with
      `toml_edit`. The operator's comments, ordering and formatting survive byte for byte. The
      offered blocks keep their text.
    - The write goes through a sibling temporary file renamed into place. On Unix the file keeps
      the existing file's mode. A file the write creates is `0600`, because it holds the
      credential.

6. **The status is honest.** The Client Agent reports:
    - `APPLYING` on receipt;
    - `APPLIED` once the file is written and the starts have succeeded;
    - `FAILED` when parsing, validation, the write or a start fails.

    A started Supervisor whose process later crashes is a health fact of that Supervisor's Agent.
    It is not a failed configuration.

7. **No offer, no change.**
    - A Client to which no Supervisor set is offered runs its locally written blocks.
    - The first applied offer replaces the local set.
    - From then on the Server's set is authoritative for that Client's Supervisors, while
      `[supervisors] server_manages_set` is true (clauses 13 to 19).
    - The Client compares the offer against the file, not against the last offer.

8. **The purge never leaves the Supervisor root.**
    - The purge unlinks a symlink where a Supervisor's directory belongs, and never follows it.
    - It leaves alone, with a warning, a directory whose resolved path lies outside the root.

9. **A directory the purge cannot delete fails nothing.**
    - The Supervisor is already stopped and the file written, so the set the Server asked for is
      running.
    - A purge error is a warning naming the path. Examples are a file held open on Windows, or a
      permission.
    - The purge renamed the directory to a tombstone before deleting it. The next start and the
      next purge remove the tombstone again
      ([CLT-accounts-network-and-sysusers §25](CLT-accounts-network-and-sysusers.md)).

10. **A delivered block brings no environment and no arguments the operator did not allow.**
    - In the apply path, a delivered block's `env` entries, `args` and `version_args` must equal
      those of the running block of the same name. The operator may allow others.
    - The operator allows them in the `[supervisors]` section of `supervisor.toml`. The Server
      cannot change its keys (clause 1):
      - `delivered_env` is a list of variable names, each exact or ending in `*` as a prefix
        (`["OTEL_*", "GOMAXPROCS"]`). It defaults to none.
      - `delivered_args = true` lets delivered blocks state arguments. It defaults to `false`.
    - The Client compares names without regard to case, as Windows compares them.
    - Whatever the list says, the Client refuses a delivered `env` that adds or changes a variable
      steering which code a program loads. These are `PATH`, every `LD_*` and `DYLD_*`,
      `GCONV_PATH`, `GLIBC_TUNABLES`, `OPENSSL_CONF`, `OPENSSL_ENGINES`, `DOTNET_STARTUP_HOOKS`,
      `COR_PROFILER*`, `CORECLR_PROFILER*`, `NODE_OPTIONS`, `JAVA_TOOL_OPTIONS`, `_JAVA_OPTIONS`,
      `JDK_JAVA_OPTIONS`, `PYTHONPATH`, `PYTHONSTARTUP`, `PERL5LIB`, `PERL5OPT`, `RUBYOPT`,
      `BASH_ENV` and `ENV`.
    - The Client also refuses a new or changed value that contains `${config_dir}` or
      `${supervisor_dir}`. The Server delivers files there that no one signed. An allowed name
      such as `OTEL_JAVAAGENT_EXTENSIONS` would load one.
    - The list is a floor, not a guarantee. With `delivered_env = ["*"]`, only it stands between a
      delivered block and every other variable a program reads.
    - A block that breaks this fails the whole offer before anything stops (clause 2). The reason
      names the block and the variable or key.
    - A block the operator writes is unaffected. The rule bounds what the Server may add.

11. **A delivered block names no host path outside its own configuration directory.**
    - A kind states which of its settings name a file the Supervisor reads. It confines them in a
      delivered block (`Plugin::check_delivered`). By default a kind names none.
    - In a delivered block each such setting must be `${config_dir}/` followed by a relative path.
      That path has no `..`, `.` or root component.
    - The one exception: the setting equals the running block's value, and the settings that say
      where the file's content goes are unchanged.
    - The kind's own ADR names those settings. It also names what else a delivered block of the
      kind must state, so that the Server cannot choose whom the agent trusts. For an
      operator-written block that ADR stands as it is.

12. **What is checked is what is written.**
    - The Client renders the rewritten `supervisor.toml` before anything stops.
    - The rendering places every delivered table and its sub-tables in the order of the set.
    - The Client refuses the offer unless the rendered file reads back as exactly the set that
      passed clauses 2, 10 and 11.

13. **The key `server_manages_set`.**
    - `[supervisors] server_manages_set` is a boolean and defaults to `true`.
    - `true` is the behaviour clauses 1 to 12 describe. It includes the purge of a removed
      Supervisor ([PKG-versions-high-water-mark-floor §13](PKG-versions-high-water-mark-floor.md))
      and the orphaned directories of
      [CLT-accounts-network-and-sysusers §25](CLT-accounts-network-and-sysusers.md).
    - The Client reads it when the configuration is loaded, like every key of the file.
    - The Client never takes it from the Server, since the Supervisor-set apply replaces only the
      `[[supervisor]]` array (clauses 1 and 5).
    - A change takes effect at the next start of the Client.

14. **With `server_manages_set` false, the Client Agent declares neither remote-configuration
    capability.**
    - The Client builds it without `AcceptsRemoteConfig` and without `ReportsRemoteConfig`.
    - Every other capability stays as the context lists it:
      - `ReportsStatus`;
      - `ReportsEffectiveConfig`, with `supervisor.toml` as its effective configuration;
      - `ReportsHealth`;
      - the connection-settings bits and the own-telemetry bits;
      - `ReportsHeartbeat` where enabled;
      - `AcceptsPackages` with `ReportsPackageStatuses`, where `[packages] self_update` consents
        and a verification key is configured.
    - Self-update is a separate consent
      ([CLT-plugins-act-through-the-core §30](CLT-plugins-act-through-the-core.md)). The key does
      not touch it.
    - The Server then offers the Client no set
      ([SRV-configurations-compose-one-map §3](SRV-configurations-compose-one-map.md)).

15. **A set that arrives anyway is ignored.**
    - The Client does not store it, does not apply it, and reports no `RemoteConfigStatus`.
    - No Supervisor stops or starts, and the Client does not write `supervisor.toml`.
    - The Baseline's rule for a part of a message the Agent does not support is that it *"SHOULD
      ignore it"*.
    - The Client logs a warning naming the offered hash, once per hash it has seen since start.
    - It remembers at most as many hashes as it does for a Supervisor under clause 23, and then
      starts over.
    - The Supervisor-set apply itself refuses to run while the key is `false`. It logs the hash it
      was handed. No path that hands it a set gets past the key.

16. **A stored set from before is not restored, and is removed at start.** The key is `false`, and
    `remote-config.pb` exists in `state_dir`. Before it connects, the Client then:
    - does not restore it, so it reports no `RemoteConfigStatus` and no
      `last_remote_config_hash`;
    - deletes `remote-config.pb` first, so nothing that fails after it can leave the stored hash
      behind;
    - then deletes, as far as it can, each entry copy in `<state_dir>/config/` that the stored
      map still holds byte for byte, as clause 24 compares;
    - leaves every other file in `<state_dir>/config/`;
    - deletes a `remote-config.pb` that does not decode, and leaves `config/` as it is;
    - logs once, naming the stored hash and every copy it kept or failed to remove.

    Nothing runs on these files, and the set they carry is already in `supervisor.toml`. A file
    that cannot be read or deleted is therefore a warning naming the error, and startup continues.
    A kept `remote-config.pb` would be reported `APPLIED` again once the key returns to `true`. The
    Server would then not offer its set while that hash is unchanged. By then the file may hold the
    operator's blocks. The warning for `remote-config.pb` itself says so.

17. **The blocks in the file stay, and are the operator's.**
    - Setting the key rewrites nothing. Every `[[supervisor]]` block stays as it is, including
      blocks an earlier applied set wrote. The Client runs them as written.
    - From then on only the operator changes them. An operator who switches the key off reviews the
      blocks first, since some of them may be the Server's.
    - A Supervisor's own remote configuration is not affected. Each Supervisor's Agent keeps taking
      its configuration unless `remote_config_disabled` names it.
    - `delivered_args` and `delivered_env` keep their meaning. They have nothing to act on while
      the Server delivers no set.

18. **Together with `remote_config_disabled` it closes what that list leaves open.**
    - With the key `false` the Server can neither remove a listed Supervisor nor add the same agent
      under a name that is not listed.
    - The Server can still do the following:
      - install a signed package into a Supervisor;
      - restart a Managed Process;
      - offer connection settings;
      - configure every Supervisor not named in `remote_config_disabled`.
    - A command a configuration can run runs as the account its Managed Process runs under. Such a
      command is a check or exec entry an agent's configuration names. It is also the configuration
      a `command` kind's program reads.
      - Where a process account is registered, that is the process account. It cannot write
        `supervisor.toml`
        ([CLT-accounts-network-and-sysusers](CLT-accounts-network-and-sysusers.md)).
      - Where none is, it is the Client's account. What the key holds against the Server then holds
        only while `remote_config_disabled` names every Supervisor whose configuration language can
        run commands.
      - Otherwise the Server can configure such a Supervisor to rewrite `supervisor.toml`. The key
        then flips at the next start.
    - A signed Client build can also still replace the Client's own program where
      `[packages] self_update` consents
      ([CLT-self-update-one-lifecycle](CLT-self-update-one-lifecycle.md)). That program reads the
      key.

19. **Switching `server_manages_set` back on hands the set to the Server again.** The key returns
    to `true`. Then:
    - The next start declares both capabilities.
    - It reports no hash. The exception is an earlier start that warned it failed to remove
      `remote-config.pb` itself.
    - The Server offers it whatever set is released to the Client Agent
      ([SRV-deployments-and-pinned-rollouts](SRV-deployments-and-pinned-rollouts.md)).
    - The first applied offer replaces the `[[supervisor]]` array, the operator's blocks included.
    - That offer purges each Supervisor it removes (clause 7 and
      [PKG-versions-high-water-mark-floor §13](PKG-versions-high-water-mark-floor.md)).

20. **The key `remote_config_disabled`.**
    - `[supervisors] remote_config_disabled` is a list of Supervisor names and defaults to empty.
    - The Client reads it when the configuration is loaded, like every key of the file.
    - The Client never takes it from the Server. The Supervisor-set apply keeps the running file's
      globals and replaces only the `[[supervisor]]` array (clauses 1, 2 and 5).
    - A Server may delete a listed Supervisor's block and deliver it again under the same name. It
      then gets a Supervisor that is still listed.

21. **A name that matches no block is a notice, not a refusal.**
    - At startup the Client logs once, as a notice, each listed name that no `[[supervisor]]` block
      carries. The set may arrive later from the Server.
    - A listed name may equal the Client's own `name` and no block. The Client logs it with a
      notice that the Client Agent is not covered. Clauses 13 to 19 cover the Client Agent.
    - A value that breaks the instance-name grammar
      ([CLT-plugins-act-through-the-core §15](CLT-plugins-act-through-the-core.md)) fails startup.
      The failure names the key and the value, because no block can ever carry it.

22. **A listed Supervisor's Agent declares neither remote-configuration capability.**
    - The Client builds it without `AcceptsRemoteConfig` and without `ReportsRemoteConfig`.
    - Every other capability stays as it is: `ReportsEffectiveConfig`, `AcceptsRestartCommand`, and
      `AcceptsPackages` with `ReportsPackageStatuses` where a verification key is configured.
    - The Server then offers it no remote configuration
      ([SRV-configurations-compose-one-map §3](SRV-configurations-compose-one-map.md)). Nothing on
      the Server changes.

23. **A remote configuration that arrives anyway is ignored.**
    - The Client does not store it, writes no entry file, and hands nothing to the process adapter.
    - It reports no `RemoteConfigStatus`, since the Agent declares no `ReportsRemoteConfig`. The
      Baseline's rule for a part of a message the Agent does not support is that it *"SHOULD
      ignore it"*.
    - The Client logs a warning naming the Supervisor and the offered hash, once per hash it has
      seen since start. A Server that resends the same offer on every exchange thus does not flood
      the log.

24. **A stored remote configuration from before is removed at start, and the operator's files
    stay.** A listed Supervisor starts at Client startup, or when a delivered set adds or changes
    it. A `remote-config.pb` may then exist in its directory. Before the kind is started, the
    Client then:
    - deletes from `config/` each entry file the stored map names whose bytes are still the ones
      the map holds;
    - deletes `.supplementary` if its bytes are still the ones the map would write;
    - leaves every other file in `config/` untouched, since the operator wrote or overwrote it;
    - deletes `remote-config.pb`;
    - logs once, naming the Supervisor, the stored hash, and every file it kept because its content
      had changed.

    The Client deletes a `remote-config.pb` that does not decode, and leaves `config/` as it is.
    The warning then says that `config/` may still hold files the Server wrote. The Client restores
    no status. A listed Supervisor therefore reports no `RemoteConfigStatus` and no
    `last_remote_config_hash` after a restart.

    Storing an offer (`store_remote_config`) removes the previous entry files, writes the new ones,
    and writes `remote-config.pb` last.
    - A store cut short, by a crash or a failed write, therefore never leaves a new `.pb` beside the
      previous offer's files. The comparison above would keep those as the operator's.
    - What it can leave is the previous `.pb` beside some of the new offer's files. The previous map
      names none of those, so they stay in `config/`.
    - A stop after the first new entry file and before the `.pb` is thus the one window in which
      the drop cannot tell the Server's files from the operator's.

25. **What a listed Supervisor runs is the operator's.**
    - The kinds are unchanged. A listed Supervisor runs on the files the operator places in
      `<supervisor_dir>/<name>/config/`, under the names its kind reads (the context lists them).
    - Roles go in `.supplementary`, in the format `storage.rs` writes.
    - For `collector` and `command` the process also gets the block's `args` and `env`. Those are
      the operator's, as clause 26 keeps them.
    - With remote configuration switched off, nothing else writes into that directory.
    - A listed Supervisor with no such file does what its kind does before its first remote
      configuration. A `collector` waits and says so. A wrapped kind waits, or lets its agent exit
      and be reported, as its ADR decides.

26. **A delivered block for a listed Supervisor repeats the running block whole.** The
    Supervisor-set apply checks each delivered block (`check_delivered_block` in
    `crates/fleet-agent/src/supervisor/mod.rs`, called from `apply_inner` in
    `crates/fleet-agent/src/reconfigure.rs`). It treats a block whose name is in
    `remote_config_disabled` apart. For that block it ignores `delivered_args` and `delivered_env`
    (the `SupervisorsConfig` fields of `crates/fleet-agent/src/config/mod.rs`). It holds the block
    to this:
    - **A block of that name runs:** the delivered block equals it entirely, compared as the parsed
      block.
      - That covers `type`, the core keys and every kind setting. The core keys are
        `service_name`, `endpoint_port`, `stop_timeout_secs`, `apply_grace_secs`,
        `retain_previous_secs` and `program_path`.
      - Among the kind settings are `args`, `version_args` and `env`, and every setting a wrapped
        kind keeps.
      - A key the running block lacks must not appear. A key it has must not change or go.
      - Absent and empty differ.
    - **No block of that name runs, because the block is added:** the delivered block carries
      nothing beyond what naming its program requires.
      - That is `type` and `name`, plus the kind's program key where the kind does not name its own
        program: `binary` for `collector` and `command` for `command`.
      - A wrapped kind's block carries `type` and `name` alone. A wrapped kind installs and names
        its own program and refuses the key
        ([CLT-plugins-act-through-the-core §20](CLT-plugins-act-through-the-core.md)).
      - A setting the kind keeps is then the operator's to write into the host's `supervisor.toml`.
        From then on the running block is the one a delivered block must equal.

    A block that breaks this fails the whole offer before anything stops, as clauses 2 and 10
    refuse a block. The Client reports the set `FAILED` with a reason naming the block and the key.
    Nothing is stopped, nothing is written, and the running set stays in force.

    Without this rule, the Server would configure a listed Supervisor through its block instead of
    its `config/`:
    - it would put a configuration on a Collector's command line or into its environment
      (`--config=yaml:…`, `--config=env:VAR`), where `delivered_args` or `delivered_env` allow it;
    - through the settings a wrapped kind keeps, it would change which peer the operator's agent
      talks to;
    - with a file setting pointed at a file no remote configuration writes, it would change what
      the agent trusts (the context describes how).

    Equality closes that route for every key, including keys a kind adds later. A list of the keys
    that matter would have to follow every kind. The Server can still remove a listed block or
    deliver it unchanged. A Server that manages the set keeps the block by delivering it unchanged.

27. **Switching it back on hands `config/` to the Server again.** A name leaves the list. Then:
    - The next start declares both capabilities and reports no hash.
    - The Server offers it whatever is released to that Agent
      ([SRV-deployments-and-pinned-rollouts](SRV-deployments-and-pinned-rollouts.md)).
    - The first stored offer replaces every file in `config/`, the operator's included
      ([SRV-configurations-compose-one-map §6](SRV-configurations-compose-one-map.md)).

28. **An offer of the hash applying or applied is a report, not an apply.**
    - The Agent may hold a status `APPLYING` or `APPLIED`. A remote configuration whose
      `config_hash` is the hash of that status is not stored.
    - The Agent hands it neither to the process adapter nor to the Supervisor-set apply. It
      restarts nothing.
    - The Agent reports the status it holds again in its next message.
    - This holds for a Supervisor's Agent and for the Client Agent alike.
    - A Server answers a heartbeat that left the Client before the offer arrived with the offer
      again. One offer reaching a Client twice is thus the normal case, not a fault.
    - The Agent takes an offer of another hash as before, after the one applying.
    - The Agent applies a hash whose apply `FAILED` again when it is offered again. A host repaired
      after the failure thus takes the offer once more.
    - A deliberate restart stays the `Restart` command.
    - [PKG-signed-packages-and-delivery §49](PKG-signed-packages-and-delivery.md) treats a package
      hash already installed or in flight the same way.

29. **A delivered value naming a path under the Supervisors' root is refused like the
    placeholders.**
    - The Client refuses a new or changed `env` value that names the Supervisors' root or a path
      under it.
    - It finds the path in a path list, after an option, and with `.` and `..` resolved.
    - It matches the root as configured and as an absolute path.
    - On Windows it compares without regard to case, and `/` and `\` are one separator.
    - A sibling of the root, the same names further down another path, and a value the running
      block carries stand.

30. **An offered set whose entries cannot all be stored is refused before anything stops.**
    - The Client refuses the offer, naming the entry, where an entry's file name is a Windows
      device name or ends in a dot.
    - It refuses it, naming both, where two entries map to one file name without regard to case.

**Out of scope:**
- reconciling a locally edited `[[supervisor]]` set against the last applied offer at startup;
- an opt-in reaping of orphaned directories;
- keeping some blocks from the Server while it manages the others;
- how the fleet view or the REST API shows that a host keeps its set, beyond the capability set
  the Server already lists;
- any change on the Server, the REST API or the Server's rudimentary UI for either switch (a
  production UI is a Non-Goal of the [specification](../SPECIFICATION.md), *Shipping a production
  UI*);
- the restart command and package delivery to a listed Supervisor, which stay as they are;
- what a listed Supervisor reports as its effective configuration when its process reports none
  (the empty map, as for any Supervisor before its first remote configuration).

## Latitude

None.

## Alternatives considered

- **Apply every remote configuration received.** A heartbeat that crosses the Server's offer
  brings the same offer a second time. Its apply restarts the Managed Process once more after the
  first has reported `APPLIED`. An offer of the hash applying or applied is a report (clause 28).
- **The Server holds back the offer while it is in flight.** A heartbeat that crosses an offer is
  a race of the Baseline that any Server can produce, and the Server cannot know whether the offer
  arrived. Only the Client knows what it is applying, so it decides (clause 28).
- **A repeated offer of a hash that failed is a report too.** A host repaired after the failure
  would then need a new hash to try again, which only a changed Configuration gives. The repeat of
  a failed hash is applied again. What a Server re-offers after a failure is the Server's (clause
  28).
- **Compare the content of an offer, not its hash.** The hash is what the Server sends for the
  offer and what the status names. Two offers of one hash are one configuration (clause 28).
- **Ignore `[logging]` with every other top-level key of an offered entry.** The Server could then
  not raise a Client's log level through the offer it already sends. The Client reads that one
  table for [CLT-log-level-raised-remotely](CLT-log-level-raised-remotely.md), and still never
  writes it to the file (clause 1).
- **A denylist of dangerous variables alone.** `LD_PRELOAD` is one of many. `PYTHONPATH`,
  `NODE_OPTIONS`, `JAVA_TOOL_OPTIONS`, `BASH_ENV` and every program's own plugin variable reach as
  far, and the list never ends. An allow-list the operator writes ends it. The loader variables are
  refused on top, because no Managed Process needs them from the Server.
- **No delivered `env` or `args` at all.** Safe, but a fleet would lose steering its Collectors
  with `OTEL_*` variables, or a Fluent Bit's `-c ${config_dir}/…`, from the Server. The operator's
  allow-list keeps that where it is wanted.
- **Clearing the environment of every Managed Process.** The Client's own environment carries what
  the host's agents expect, such as proxies and locale. Clearing it breaks operator-written blocks
  to protect against delivered ones.
- **Letting the Server deliver absolute program paths, or allowlisting some per host.** The first
  hands a Server arbitrary code execution outside package signing. The second is host-local policy
  for a capability the fleet path does not need. Warning and applying anyway is not a control.
- **The Server delivering the whole `supervisor.toml`.** Endpoint, credential and state directory
  are the host's trust anchors. One bad delivery could leave the Client unreachable.
- **A separate overlay file for the delivered set** (the `opampsupervisor` model). Two files would
  answer "what does this Client run", and an offline restart would depend on state the operator
  never sees.
- **Restarting the Client, or every Supervisor, to apply.** It cycles every healthy Supervisor to
  change one.
- **Failing an offer that carries a non-Supervisor key.** One stray global key would block the
  Supervisors that came with it. The fleet view shows the file that actually runs.
- **Re-serialising the file with the ordinary `toml` writer.** It destroys the operator's comments
  and layout after the first apply.
- **Keeping a removed Supervisor's data, keeping only its identity, a retention window, or renaming
  it aside.** A re-added Supervisor would resurrect a disconnected Agent's identity and stale
  configuration. A split directory is unreasoned. Retention exists to roll back a living
  Supervisor, which a removed one is not. A renamed copy is a slower leak. The purge of
  [PKG-versions-high-water-mark-floor §13](PKG-versions-high-water-mark-floor.md) removes the
  directory whole.
- **Reaping orphaned directories at startup.** Startup cannot tell a leftover from a deliberate
  hand edit. The destructive reading deletes an identity that was not meant to go. The orphaned
  directories are reported as
  [CLT-accounts-network-and-sysusers §25](CLT-accounts-network-and-sysusers.md) decides.
- **Default `false` for `server_manages_set`.** Every existing Client would stop following the
  Server's set at upgrade, including hosts that took one. G-1's loop would no longer close for
  Supervisor sets until each host's file says so. The switch is an operator's narrowing of what
  the Server may do on one host. The default keeps the behaviour clauses 1 to 12 describe.
- **A reserved name in `remote_config_disabled`** (the Client's own `name`, or a fixed name such
  as `supervisor`). The list holds Supervisor names under the instance-name grammar, so any
  reserved literal is a name a block can carry. The Client's own `name` is the operator's to
  change. One key would mean two things: a Supervisor's configuration and the membership of the
  set. Clause 21 already answers the Client's own name in the list with a notice that it is not
  covered.
- **A key per `[[supervisor]]` block** (`managed_by_server = false`). The Server replaces the
  blocks (clause 1) and could drop the key by delivering the block without it. The decision is
  also about the set: adding a block is the change to stop, and no existing block can say that.
- **Keeping `AcceptsRemoteConfig` and answering every set, or every offer to a listed Supervisor,
  `FAILED`.** The Server would keep offering, and the fleet view would show a refusal on every
  rollout. The Agent would declare a capability it does not exercise.
- **Restoring the stored set, or leaving it on disk unrestored.** Restored, the Server sees a set
  reported `APPLIED` that the host no longer follows. Left on disk, switching back on restores its
  hash. The Server then does not offer an unchanged set to a file the operator may have changed
  since.
- **Failing startup when the stored set cannot be removed.** Clause 24 fails closed because a
  Supervisor runs on its files. Nothing runs on these, and a refusal would take the host off the
  fleet for an inert file.
- **A top-level key outside `[supervisors]`.** `[supervisors]` already holds what the host allows
  the Server for its Supervisors (`delivered_env`, `delivered_args`, `remote_config_disabled`).
  The Server never writes it.
- **A separate ADR for the switch.** It would make clause 7 untrue for some hosts without
  changing it. Who manages a host's set is one decision.
- **A key inside the `[[supervisor]]` block to switch off its remote configuration**
  (`accepts_remote_config = false`). The Server replaces the blocks (clause 1), so it could switch
  the setting back on by delivering the block without the key. A delivered-block check that
  refuses dropping the key would make the operator's choice depend on a rule in the apply path. It
  can depend instead on a section the apply path never writes.
- **A Client-wide switch of remote configuration for every Supervisor.** It is too coarse. A host
  that wants one agent's configuration kept local loses fleet configuration for every other agent
  it runs.
- **Ignoring only a listed Supervisor's `remote-config.pb` and leaving `config/` as it is.** The
  kinds read the entry files, not the `.pb`. The Server's last configuration would go on running
  under a switch that says it does not.
- **Wiping the whole `config/` directory at start.** It would delete the files an operator placed
  there before the restart that put the switch in force.
- **Moving the Server's stored files aside instead of deleting them.** They can carry secret
  material ([SRV-configurations-compose-one-map §6](SRV-configurations-compose-one-map.md)), and
  nothing needs them back. Switching back on reports no hash, so the Server offers again what is
  released.
- **A separate host path for a listed Supervisor's local configuration.** It would be a second
  place each kind reads from, and a block key the Server could rewrite. `config/` is already where
  every kind looks.
- **Letting `delivered_args` and `delivered_env` stand for a listed Supervisor.** They exist to let
  the fleet steer a Supervisor's process. For a listed one the same keys would let the Server
  deliver a configuration on the command line or in the environment. The switch would then not
  mean what it says.
- **Holding only `args`, `version_args` and `env` of a listed Supervisor's block to the running
  block.** It closes the command line and the environment, and leaves every other key to the
  bounds of clauses 10 and 11. The settings a wrapped kind keeps then stay deliverable, among them
  which peer its agent talks to. A file setting pointed at a file no remote configuration writes
  leaves the kind on whatever weaker default it falls back to, with a peer the Server chose. Any
  such list has to follow every kind, and equality needs no list.
- **Letting an added listed block carry kind settings within the bounds of clauses 10 and 11.** The
  same keys would reach the agent through the block that adds it, before the operator wrote
  anything. An added block carries what names its program, and the operator configures the rest on
  the host.
- **Refusing startup when a listed name matches no block.** A Server that delivers that block later
  is the normal case, and the refusal would stop the whole Client for it.
- **Leave a directory the purge cannot delete as an orphan.** The orphan stays beneath the
  Supervisors' root with nothing to remove it. The purge renames the directory to a tombstone
  first, which the next start and the next purge remove again
  ([CLT-accounts-network-and-sysusers §25](CLT-accounts-network-and-sysusers.md); clause 9).
- **Run every command a configuration can run as the Client's account.** Where a process account is
  registered, that puts a command a Server can deliver above the Managed Process it belongs to. It
  runs as its Managed Process's account instead
  ([CLT-accounts-network-and-sysusers](CLT-accounts-network-and-sysusers.md); clause 18).

## Sources / Prior art

- [OpenTelemetry
  `opampsupervisor`](https://github.com/open-telemetry/opentelemetry-collector-contrib/tree/main/cmd/opampsupervisor),
  its
  [specification](https://github.com/open-telemetry/opentelemetry-collector-contrib/blob/main/cmd/opampsupervisor/specification/README.md)
  and its [embedded extension
  template](https://github.com/open-telemetry/opentelemetry-collector-contrib/blob/main/cmd/opampsupervisor/supervisor/templates/opampextension.yaml)
  (`ws://127.0.0.1:{{.SupervisorPort}}/v1/opamp`). It shows:
  - a local server, configuration handling, restart and stop behaviour;
  - the generic `agent.executable` shape for a supervisor that does not install its agent;
  - a per-supervisor `storage.directory` beside an absolute `agent.executable`;
  - the remote-plus-local configuration merge;
  - that it manages only the agent it installs and has no Foreign-Agent path expansion
    (`opentelemetry-collector-contrib#36269`);
  - `capabilities.accepts_remote_config` as a per-supervisor setting in its local file, `false`
    unless set; without it the Collector runs on the local `agent.config_files` alone.
- [OpAMP specification
  v0.19.0](https://github.com/open-telemetry/opamp-spec/blob/v0.19.0/specification.md)
  and [v0.20.0](https://github.com/open-telemetry/opamp-spec/blob/v0.20.0/specification.md):
  - `EffectiveConfig` may merge local configuration; `RemoteConfigStatuses`; `agent_disconnect` as
    an Agent's last word; `AcceptsPackages` as a per-Agent capability;
  - for the switches, v0.20.0 *Configuration* (*"Remote configuration capability can be disabled
    if necessary"*; *"If the bit is not set the Server MUST not offer a remote configuration to the
    Agent"*) and *AgentToServer.capabilities* (an Agent that does not support a capability
    *"SHOULD ignore"* the part of a message that belongs to it);
  - further in v0.20.0: the Client MUST set `AcceptsRemoteConfig` if the Agent can accept a remote
    configuration; an Agent MAY update its capabilities; the `AgentCapabilities` enum
    (`AcceptsRemoteConfig`, `ReportsRemoteConfig`, `ReportsEffectiveConfig`); *Interoperability of
    Partial Implementations*.
- [`toml_edit`](https://docs.rs/toml_edit): format- and comment-preserving TOML editing, what
  `cargo add` edits manifests with.
- [Debian FAQ: remove vs purge](https://www.debian.org/doc/manuals/debian-faq/uptodate.en.html):
  purge semantics, chosen because no operator is present after a Server-driven removal.
- [`HARDENING.md`](../HARDENING.md): the bound on a delivered block's environment, arguments and
  file settings under *What already holds*, and *The channels that put code on the host*.
- The code that carries the switches:
  - `AGENT_CAPABILITIES`, `AgentState::new`, `restore`, `handle`, `apply` and `config_applied` in
    `crates/fleet-agent/src/supervisor/agent.rs`;
  - `build_engine`, `start_supervisor` and `remote_config_disabled_notices` in
    `crates/fleet-agent/src/supervisor/mod.rs`;
  - `SupervisorsConfig` in `crates/fleet-agent/src/config/mod.rs`;
  - `store_remote_config`, `drop_remote_config` and `config_entries` in
    `crates/fleet-agent/src/platform/storage.rs`;
  - the self-Agent dispatch in `crates/fleet-agent/src/engine.rs`;
  - `apply_inner` in `crates/fleet-agent/src/reconfigure.rs`;
  - each kind's configuration source in `collector.rs` and `command.rs`;
  - the `AcceptsRemoteConfig` gate, `offer`, in `crates/fleet-server/src/fleet/rollout.rs`.

## Consequences

- Positive: Supervisors are fleet-manageable end to end, with the same rollout and Selector scoping
  as every Configuration. Unchanged Supervisors ride through an apply. A delivered set can only run
  programs that arrive as verified packages.
- Positive: a removal is complete, with no program-sized leftovers and no stale identity.
- Positive: an operator can stop the Server from adding, changing or purging Supervisors on a host
  with one line the Server does not write (Q-1). With `remote_config_disabled`, a listed agent can
  no longer reach the Server's configuration under another name. A host that sets both closes
  what the list alone leaves open.
- Positive: either switch needs no change on the Server. The fleet view shows it through the
  capability set, which lacks `AcceptsRemoteConfig`. The Server offers such an Agent nothing,
  however a rollout is aimed.
- Positive: an operator can close the configuration channel for one agent with one line the Server
  cannot change. A compromised Server can then no longer write that agent's configuration or run
  what its configuration language allows (Q-1). Signed package updates still reach it.
- Positive: switching off takes the Server's last configuration out of force at the next start,
  without destroying what the operator put in its place.
- Negative / trade-offs: after the first applied offer, while the Server manages the set, a local
  edit to the blocks drifts silently until the next rollout overwrites it.
- Negative / trade-offs: removal is destructive and final. A Supervisor removed by a mis-scoped
  rollout loses its identity and its program. A crash between write and purge leaves an orphan
  only a human removes.
- Negative / trade-offs: `server_manages_set = false` holds against the Server only while
  `remote_config_disabled` names every Supervisor whose configuration language can run commands as
  the Client's account. A signed Client build can still replace the program that reads it where
  `[packages] self_update` consents (clause 18).
- Negative / trade-offs: a host that keeps its set is managed by hand. A Supervisor set released to
  it reaches nothing, and G-1's loop does not close for the Client Agent there by design.
- Negative / trade-offs: the blocks an earlier set wrote stay in force without notice when the
  switch goes off. The operator has to review them, and the manual says so. Switching back on
  replaces the operator's blocks with the first applied set.
- Negative / trade-offs: a listed Supervisor is configured by hand on its host. A rollout aimed at
  it releases nothing it receives, and G-1's loop does not close for that Agent by design.
- Negative / trade-offs: `remote_config_disabled` binds a name, not an agent. While the Server
  still manages the set it can remove a listed Supervisor and add the same agent under a name that
  is not listed. That Agent is new, installed afresh from a signed package and visible as such in
  the fleet, but its configuration is the Server's. `server_manages_set = false` closes that.
- Negative / trade-offs: a change to either key takes effect at the next start of the Client, like
  every other key of the file.
- Negative / trade-offs: the per-Agent capability set is not the same on every host, for the
  Client Agent or for every Supervisor. The [`CONFORMANCE.md`](../CONFORMANCE.md) rows for
  `AcceptsRemoteConfig` and `ReportsRemoteConfig` must say they can be withdrawn, for the Client
  Agent and per Supervisor (G-12).
- Negative / trade-offs: a Server that manages the set must deliver a listed block exactly as it
  runs. A change the operator makes to it on the host has to reach the Server's copy before the
  next delivered set, or that set fails.
- Follow-ups (by topic):
  - startup reconciliation of a locally edited set;
  - an editor for Supervisor sets in the Server's rudimentary UI;
  - an opt-in reap of orphaned directories;
  - a purge option on `service uninstall`;
  - keeping chosen blocks from the Server while it manages the rest;
  - showing in the fleet view that a host keeps its set;
  - reporting a listed Supervisor's local files as its effective configuration when its process
    reports none;
  - storing an offer so that a stop part-way leaves no file the drop of clause 24 cannot
    attribute.

## Enforcement

- The offered set and its validation (clauses 1 to 3), in
  [`crates/fleet-agent/src/reconfigure.rs`](../../crates/fleet-agent/src/reconfigure.rs):
  - `foreign_top_level_keys_are_ignored`;
  - `a_delivered_set_writes_nothing_beyond_the_supervisor_blocks`;
  - `duplicate_supervisor_names_fail_the_offer`;
  - `a_malformed_block_names_its_entry`;
  - `blocks_are_collected_across_entries_in_name_order`;
  - `a_delivered_block_of_an_unknown_type_is_refused`;
  - `a_server_delivered_block_may_not_name_an_absolute_program`;
  - `a_server_delivered_block_naming_a_bare_program_is_accepted`;
  - `a_delivered_collector_binary_must_be_owned_too`;
  - `a_delivered_name_or_program_that_traverses_is_refused`.
- The apply, the file and the purge (clauses 4, 5, 7 and 8), in
  `crates/fleet-agent/src/reconfigure.rs`:
  - `the_write_replaces_blocks_and_keeps_the_operators_file`;
  - `the_rewrite_keeps_the_files_restrictive_mode`;
  - `a_freshly_created_file_is_owner_only`;
  - `an_apply_keeps_the_operators_mode_and_writes_through_no_link`;
  - `the_plan_is_a_diff_by_name_and_unchanged_blocks_ride_through`;
  - `the_purge_deletes_exactly_the_removed_supervisors_directory`, the purge of
    [PKG-versions-high-water-mark-floor §13](PKG-versions-high-water-mark-floor.md);
  - `the_purge_does_not_follow_a_symlink_out_of_the_supervisors_root`;
  - `a_root_reached_through_a_link_of_the_clients_own_is_purged`;
  - `an_empty_offer_removes_every_block`.
- The apply, elsewhere:
  - `retiring_uninstalls_the_removed_and_only_stops_the_changed` in
    `crates/fleet-agent/src/engine.rs` (clause 4);
  - end to end in `crates/fleet-agent/tests/e2e.rs`:
    `a_config_change_reaches_both_supervised_agents_over_one_connection`, which adds, keeps and
    removes a Supervisor through a delivered set and checks the purge;
  - end to end in `crates/fleet-agent/tests/e2e.rs`:
    `a_refused_supervisor_set_leaves_the_running_supervisors_untouched` (clause 2).
- Delivered environment, arguments and rendering (clauses 10 to 12), in
  `crates/fleet-agent/src/reconfigure.rs`:
  - `a_delivered_block_may_not_add_environment_the_operator_did_not_allow`;
  - `a_loader_variable_is_refused_whatever_the_operator_allowed`;
  - `an_interpreter_or_shell_loader_variable_is_refused_whatever_the_operator_allowed`;
  - `a_delivered_block_keeps_the_environment_it_already_runs_with`;
  - `delivered_arguments_need_the_operators_consent`;
  - `a_delivered_value_may_not_point_into_its_own_directories`;
  - `delivered_tables_from_two_entries_keep_their_sub_tables` (clause 12).
- A path under the Supervisors' root (clause 29):
  - `a_delivered_value_may_not_name_a_path_under_the_supervisors_root` in
    `crates/fleet-agent/src/reconfigure.rs`;
  - `a_path_is_under_the_root_only_when_it_starts_there` and
    `a_windows_path_under_the_root_is_found_without_regard_to_case_or_slash` in
    `crates/fleet-agent/src/supervisor/delivered.rs`.
- Entries that cannot all be stored (clause 30):
  `an_offer_whose_entries_cannot_all_be_stored_is_refused` in
  `crates/fleet-agent/src/reconfigure.rs`.
- The kind that states a file setting tests the confinement of clause 11 by the tests its ADR
  names.
- The switch `server_manages_set` (clauses 13 to 19):
  - `server_manages_set_defaults_to_true_and_reads_false` (`crates/fleet-agent/src/config/mod.rs`,
    clause 13);
  - `the_own_agent_of_a_host_that_keeps_its_set_declares_neither_remote_config_capability`,
    `a_set_offered_anyway_to_a_host_that_keeps_it_is_neither_stored_nor_applied_nor_reported` and
    `a_set_ignored_by_a_host_that_keeps_it_is_logged_once_per_hash`
    (`crates/fleet-agent/src/supervisor/agent.rs`, clauses 14 and 15);
  - `the_supervisor_set_apply_refuses_to_run_on_a_host_that_keeps_its_set`
    (`crates/fleet-agent/src/connection/transport.rs`, clause 15);
  - `a_host_that_keeps_its_set_drops_the_stored_set_and_reports_no_status`,
    `a_stored_set_that_cannot_be_removed_does_not_stop_startup`,
    `a_copy_that_cannot_be_removed_still_leaves_no_hash_to_report`,
    `an_undecodable_stored_set_is_deleted_and_config_is_left_alone` and
    `the_removed_stored_set_is_logged_naming_its_hash`
    (`crates/fleet-agent/src/supervisor/mod.rs`, clauses 14, 16 and 19);
  - end to end `a_server_offers_no_supervisor_set_to_a_host_that_keeps_it`
    (`crates/fleet-agent/tests/e2e.rs`, clauses 14, 17 and 19).
- The switch per Supervisor (clauses 20 to 27):
  - `crates/fleet-agent/src/config/mod.rs`:
    - `remote_config_disabled_defaults_to_empty_and_lists_supervisor_names` (clause 20);
    - `a_remote_config_disabled_name_outside_the_instance_name_grammar_fails_startup` (clause 21).
  - `crates/fleet-agent/src/supervisor/agent.rs`:
    - `a_supervisor_with_remote_config_disabled_declares_neither_remote_config_capability`
      (clause 22). The report's `capabilities` lack both bits and keep `ReportsEffectiveConfig`,
      `AcceptsRestartCommand` and the package bits.
    - `a_remote_config_offered_anyway_is_neither_stored_nor_applied_nor_reported` (clause 23).
      The test finds no `remote-config.pb`, no entry file, no pending apply and no
      `remote_config_status` in the next report.
    - `an_ignored_remote_config_is_logged_once_per_hash` (clause 23).
    - `what_ignored_remote_configs_leave_behind_is_bounded` (clauses 15 and 23).
  - `crates/fleet-agent/src/supervisor/mod.rs`:
    - `a_listed_name_without_a_block_is_a_notice_not_a_refusal` (clause 21);
    - `the_own_name_notice_points_at_server_manages_set` (clause 21);
    - `the_clients_own_agent_keeps_accepting_its_supervisor_set_when_its_name_is_listed`
      (clause 21);
    - `a_listed_supervisor_drops_the_stored_remote_config_and_keeps_the_operators_files`
      (clause 24). Unchanged entries and `.supplementary` are deleted. An overwritten entry and an
      operator's extra file are kept. `remote-config.pb` is gone before the kind starts.
    - `an_undecodable_stored_remote_config_is_deleted_and_config_is_left_alone` (clause 24);
    - `a_listed_supervisor_reports_no_remote_config_status_after_a_restart` (clause 24);
    - `a_stored_remote_config_that_cannot_be_removed_fails_startup` (clause 24).
  - `crates/fleet-agent/src/reconfigure.rs`:
    - `a_delivered_set_cannot_switch_remote_config_back_on_for_a_listed_name` (clause 20). A set
      that removes and re-adds the listed block leaves the started Agent without
      `AcceptsRemoteConfig`. The written file keeps `[supervisors]` byte for byte.
    - `a_delivered_block_for_a_listed_supervisor_must_equal_the_running_block_whole` (clause 26).
      The test sets `delivered_args = true` and `delivered_env = ["*"]`. A delivered block for a
      listed name fails the offer, naming the block and the key, when it changes `args`,
      `version_args`, an `env` entry or a core key. It fails as well when it adds or drops a key.
      The running block delivered back passes.
    - `an_added_listed_supervisor_carries_only_what_names_its_program` (clause 26). With no
      running block, `type`, `name` and `binary` pass for a `collector`, and `command` for a
      `command`. Any further key fails the offer naming it, an empty `args` or `env` among them.
  - `crates/fleet-agent/src/platform/storage.rs`:
    `a_store_cut_short_leaves_no_previous_entry_file_beside_a_new_pb` (clause 24). A store cut
    short while it writes the new entry files leaves the previous `remote-config.pb` beside no
    previous entry file. Nothing of the previous offer stays unattributed.
  - `crates/fleet-agent/tests/supervisor.rs`:
    `a_listed_collector_runs_on_the_entries_the_operator_placed` (clause 25).
  - `crates/fleet-agent/tests/e2e.rs`:
    `a_server_offers_no_configuration_to_a_listed_supervisor` (clauses 22 and 27). A released
    Configuration reaches the unlisted Supervisor and not the listed one over the same connection.
- Clause 28, in `crates/fleet-agent/src/supervisor/agent.rs`:
  - `a_repeated_offer_of_the_hash_applying_is_reported_not_applied`;
  - `a_repeated_offer_of_the_hash_applied_restarts_nothing`;
  - `the_client_agent_applies_a_repeated_offer_of_its_set_once`;
  - `an_offer_of_another_hash_is_applied_after_the_one_applying`;
  - `a_repeated_offer_of_a_hash_that_failed_is_applied_again`.
- Clause 28 end to end, in `crates/fleet-agent/tests/e2e.rs`:
  `a_config_change_reaches_both_supervised_agents_over_one_connection`, whose Server's offer is
  delayed past a heartbeat.
