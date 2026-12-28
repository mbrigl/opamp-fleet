# Changelog

Operator-facing changes to the Server and the Client — what a running deployment has to be told
about, in particular anything that must be edited or moved before an upgrade. The reasoning behind
each change lives in the ADR it names ([`docs/adr/`](docs/adr/)); this file says only what to do.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). A version is the one
`[workspace.package] version` in `Cargo.toml` names, which the release pipeline creates the
`version/*` tag from
([OPS-cargo-decides-product-version](docs/adr/OPS-cargo-decides-product-version.md)). A section
carries a date once its tag exists.

> **Where this file starts.** Entries begin with release 0.1.0. The work before it — package
> delivery, Selector-targeted packages and Configurations, the Client's own self-update, and the
> rest — is not backfilled here; it is in the git log and in the ADRs. The first four releases were
> all cut on 2026-08-09, so the dates below say less than the order does.

## [0.8.19]

### Added

- **Icinga 2 is managed by the fleet, end to end** — a new Supervisor kind `icinga2`, compiled into
  the Client by default as the `icinga2` feature
  ([CLT-icinga2-repacked-kind](docs/adr/CLT-icinga2-repacked-kind.md)). The fleet ships the program,
  creates its directories, enrols it with an Icinga master, distributes its configuration, and
  updates and rolls it back — with nothing installed through `apt`, `dnf` or an MSI — and the
  artifact carries the check plugins, so a rolled-out Agent can actually check something. The daemon
  is stopped as a process group with Icinga's own 60 seconds, and every configuration is validated
  before it is applied. The recipe is [docs/manual/icinga2.md](docs/manual/icinga2.md). The kind
  0.5.3 removed is back in this shape. **What to do:** nothing, unless you run Icinga; to bring an
  Icinga host back under a Supervisor, write the block below into its `supervisor.toml` or the
  Supervisor set again.
  - **A block holds only the enrolment:** `type = "icinga2"`, `name`, and at most `parent_host`,
    `node_name`, `ticket_file` and `trusted_cert_file`. `node_name` defaults to the host's FQDN,
    taken only when the resolved name contains a dot. Icinga's root file is the Configuration
    marked `role = "main"` on the Server; where nothing is marked, `icinga2-conf` stands in. The
    per-host ticket travels as a `supplementary` Configuration in a Deployment that claims that one
    Agent.
  - **A named parent certificate is waited for, never trusted on sight.** Once `trusted_cert_file`
    names a file, enrolment waits until it arrives and the Agent stays unhealthy, naming the path.
    Only a block that names no `trusted_cert_file` trusts the parent on first contact, once per
    parent, and logs that it did. A named `ticket_file` is waited for the same way; a request
    without a ticket waits in the master's queue and is asked again with the same key until it is
    signed. A block that names a parent starts the daemon only on a certificate enrolled for that
    parent and `node_name`, so a changed parent waits for its new certificate. A block the Server
    delivers reads `ticket_file` and `trusted_cert_file` only from `${config_dir}/`, unless it
    keeps the operator's file with the same `parent_host`, `node_name` and `trusted_cert_file`.
    One that names a `parent_host` must name `trusted_cert_file` too
    ([CLT-icinga2-repacked-kind §25](docs/adr/CLT-icinga2-repacked-kind.md)).
  - **`opamp-fleetctl package fetch --agent icinga2`** repacks the vendor's Debian packages into one
    tree for **Linux amd64**, with the check plugins and every shared library the programs link
    taken as packages from Debian's archive of the same release — nothing from the host the tool
    runs on, so any host repacks any of `bullseye`, `bookworm` and `trixie`
    (`--distro`, by default the host's own). Repacked from the oldest release you serve, it reaches
    Debian, Ubuntu and Red Hat hosts alike, and the tool prints that reach, the highest glibc floor
    the packages state: 2.36 for bookworm. A file `deb.debian.org` answers `404` for, as it does for
    packages of the ended bullseye, is read from `archive.debian.org` at the same path and verified
    alike. The upload also stores `icinga2-conf` and `icinga2-zones` from `config/examples/`, left
    untouched where the Server already holds them; the per-host ticket and parent certificate are
    not among them. An `InRelease` is read within 4 MiB, and an index and a package within the size
    the signed text states for it. Every index is read only once its signed `InRelease` verifies
    with `gpgv` against the keys the tool carries — Icinga's, and Debian's for Debian 11, 12 and 13,
    its security keys alone for a `-security` suite — by a pinned primary key, names the suite it
    was fetched for and is within its `Valid-Until`, so `gpgv`, `xz` and `dpkg-deb` must be
    installed. A later repack of the same version is named with `--repack <n>` and uploaded as a
    pre-release of the next patch: the second repack of `2.14.3` is Package `2.14.4-0.r.2`, offered
    to the hosts on `2.14.3`, whose Supervisor reports the Package version rather than the daemon's,
    and replaced by `2.14.4`. **Linux only:** no Windows artifact is built until a repacked tree has
    run on a Windows host, and the kind refuses to start there — keep Windows hosts on their MSI
    installation and outside the fleet. The Package is named by Icinga's release number, which is
    SemVer already: `--version 2.16.5` uploads Package `2.16.5`.
  - **Under the packaged service account**, the delivered check plugins run unprivileged:
    `check_icmp` and its setuid relatives fail from the tree, while a setuid helper the host
    installed still works, since the unit sets no `NoNewPrivileges=`. Where the delivered plugins
    must run privileged, choose root with `service install --run-as root`
    ([CLT-service-accounts-sysusers-network §1](docs/adr/CLT-service-accounts-sysusers-network.md)).
  - **Under a process account too.** Where one is registered, the daemon, its checks and every
    `pki` and `daemon -C` the kind runs are started by the second service under that account
    ([CLT-service-accounts-sysusers-network §18](docs/adr/CLT-service-accounts-sysusers-network.md)),
    and Icinga's state lies in the Supervisor's `data/`, which that account may write.
  - **`ticket_file` and `trusted_cert_file` name Configuration entries**, `${config_dir}/<entry>`;
    a block naming a file elsewhere on the host is refused.
  - **Without a process account, a delivered Icinga configuration runs commands as the Client's
    account**, root on many hosts: a `CheckCommand` names a program, and `accept_commands` lets the
    parent run what it defines. Where a host must hold against the Server, name the Supervisor in
    `remote_config_disabled` ([docs/manual/icinga2.md](docs/manual/icinga2.md)).
  - **A repack follows no link out of the unpacked packages**
    ([OPS-operator-program-fleetctl §27](docs/adr/OPS-operator-program-fleetctl.md)): one that leads
    out fails it, naming the link.

## [0.8.17] - 2026-12-27

### Fixed

- **A Server that fails to start closes its audit record before it exits**
  ([SEC-audit-records-chained §11](docs/adr/SEC-audit-records-chained.md)). A start that failed
  after the record began, on a taken port for instance, exited at once. What was queued for the
  record was lost, and a thread signing on a token could crash the process as it exited. The start
  now closes the record as a shutdown does, within five seconds, and then exits with code 1 and its
  reason. **What to do:** nothing.
- **`supervisor audit verify` beside a running Client no longer reports a break that is none**
  ([SEC-audit-records-chained §22](docs/adr/SEC-audit-records-chained.md)). The command reads the
  Client's record without a lock, so a read could meet the last line half written, or a file the
  Client dropped meanwhile, and report a torn line or "not found" in a record that is whole. A
  record that breaks, or that lists a file it then cannot read, is now read once more a tenth of a
  second later, as `server audit-verify` does, and what that read finds is reported. **What to
  do:** nothing.

## [0.8.16] - 2026-12-21

### Added

- **A restart is followed to its end**
  ([API-protocol-held-by-two-oracles](docs/adr/API-protocol-held-by-two-oracles.md)).
  `POST /api/v1/agents/{instance_uid}/restart` answers `202` with a `command_id`, a UUID the command
  carries as `opamp-spec` `v0.21.0` provides. The Agent's view shows its `last_command`: `queued`,
  `sent`, then the status the Agent reports, with its reason and time, in the REST API and on the
  Agents tab. Its end is recorded in the audit record as `command.outcome`. Nothing is sent again
  for want of a status, and a restart the Server queued again after a send it saw fail is not sent
  again once the Agent reports a status under its identifier
  ([SRV-instances-share-one-database](docs/adr/SRV-instances-share-one-database.md)). On PostgreSQL
  the Agents' table gains the column `last_command` (migration 26, which names 0.8.10 as the oldest
  Server). **What to do:** nothing; a client that read the empty body of the `202` reads it as
  before.
- **The Client reports how a restart went**
  ([API-protocol-held-by-two-oracles](docs/adr/API-protocol-held-by-two-oracles.md)).
  Supervisor-backed Agents declare `ReportsCommandStatus` (`opamp-spec` `v0.21.0`,
  `[Development]`) and report a restart `EXECUTING` once it is handed over, then `COMPLETED` once
  the Managed Process runs again, or `FAILED` with the reason it could not be started. A restart
  repeated under the identifier handled last restarts nothing and is answered with its status.
  **What to do:** nothing; a Server that does not read the status ignores it. A program built on
  the crate `hivevm-opamp` reads `client::protocol::Received::command` as the whole
  `ServerToAgentCommand` where it read its type, `command.r#type`.
- **The operator uninstalls a Package from a Deployment**
  ([PKG-uninstall-explicit-until-put-back](docs/adr/PKG-uninstall-explicit-until-put-back.md)).
  `PUT /api/v1/deployments/{name}/removals/{agent_type}`, or the **Uninstall** button on the
  Deployments tab, takes the type's Package out of the channel and marks it; the next press offers
  each Agent of that type it moves a package set without the package. Taking a Package out of a
  channel still uninstalls nothing. Putting a Package of the type in again ends the mark, and at
  once the removal of each Agent a press offered it to, so a host that has not deleted yet keeps
  its program
  ([PKG-uninstall-explicit-until-put-back](docs/adr/PKG-uninstall-explicit-until-put-back.md)).
  Each uninstall that completes or fails is recorded in the audit record as `package.outcome`
  `uninstalled` or `uninstall_failed`. The Client's own type is refused. On PostgreSQL the Server
  adds the table `deployment_removals` and the Agents' columns `removal_agent_type` and
  `removal_deployment` (migration 27, which names 0.8.10 as the oldest Server). An instance of an
  earlier release beside this one names none of them; a Package it puts into a channel ends the
  channel's mark and the Agents' removals as this release's does, and a press of it that changes an
  Agent's assignment ends the Agent's removal, all in the database.

  **What to do:** on the file stores, before you go back to an earlier release, put a Package back
  into every channel that uninstalls a type and press it: an earlier release refuses a Deployment
  with a mark and an assignment that pins a removal.

- **The Client uninstalls a Package it is no longer offered**
  ([PKG-uninstall-explicit-until-put-back](docs/adr/PKG-uninstall-explicit-until-put-back.md)). A
  Supervisor offered a package set without its package reports `Uninstalling`, stops the Managed
  Process, and deletes the program, the version it kept and the kind's `data` directory; the
  second service deletes what a process account wrote. It then omits the package and reports
  itself unhealthy, `no process installed`, and starts nothing until a package is installed
  again. A deletion that fails reports `UninstallFailed` with the reason, kept across a restart,
  and the next start deletes what was moved aside. The Client's own Agent never uninstalls itself.
  **What to do:** nothing; a Client uninstalls only where the operator marked a channel.

### Changed

- **The fleet speaks OpAMP `v0.21.0`**
  ([API-protocol-held-by-two-oracles](docs/adr/API-protocol-held-by-two-oracles.md)). The
  Server and the Client move from `opamp-spec` `v0.20.0`; nothing on the wire changes for a fleet
  of this release, since neither end declares the new bits yet. The Server now shows a package
  another agent reports as `Uninstalling` or `UninstallFailed`, with the version it still has and
  the reason, where it showed `Unknown`. **What to do:** nothing; upgrade the Server and the Clients
  in any order.

### Fixed

- **`server audit-verify` reads a record again before it reports a break**
  ([SEC-audit-records-chained §8](docs/adr/SEC-audit-records-chained.md)). Beside a running Server
  it could, in rare cases, read the last line half written, or miss a file a rotation deleted as it
  read, and say that a whole chain breaks. **What to do:** nothing.
- **A Server that signs its audit record on a token lets go of the token before it exits**
  ([SEC-audit-records-chained §11](docs/adr/SEC-audit-records-chained.md)). At an orderly shutdown
  the thread that signs the checkpoints could still be in the PKCS#11 module as the process exited.
  SoftHSM2 can crash the process then, after the record is closed, and a service manager reports a
  failed service. The shutdown's close now waits for that thread, within its five seconds. A token
  that does not answer by then is logged, and the process exits all the same. **What to do:**
  nothing.

## [0.8.15] - 2026-12-20

### Changed

- **A Server locks its `data_dir`, and a second one on the same directory fails its start**
  ([SRV-one-server-per-data-dir](docs/adr/SRV-one-server-per-data-dir.md)). Two Servers on one
  directory undid each other's revocations and broke the audit record. The lock is on a new file,
  `data_dir/server.lock`, and ends with the process. `server migrate`, `server-ha
  migrate-to-postgres` and `server-ha blobs-to-s3` take it too, and fail beside a running Server.
  **What to do:**
  - Stop the old Server before the new one starts. The Server you update from takes no lock, so the
    new one does not notice it. Set an orchestrator to stop the old container before it starts the
    new one.
  - Before you go back to an earlier release, stop the Server and delete `data_dir/server.lock`:
    an earlier release refuses the file.
  - If your systemd unit comes from the manual, add `StartLimitIntervalSec=0` under `[Unit]` and
    `RestartSec=5` under `[Service]`, then run `systemctl daemon-reload`. A refused
    start ends at once, and without them systemd gives up after five starts, so the Server stays
    down until you start it by hand
    ([the unit](docs/manual/setup.md#2-configure-and-start-the-server)).
  - A `data_dir` on a filesystem without locks no longer works; move it to one that has them
    ([One Server per data directory](docs/manual/server.md#one-server-per-data-directory)).

- **The 7z reader takes up `sevenz-rust2` 0.28**
  ([PKG-signed-packages-and-delivery §54](docs/adr/PKG-signed-packages-and-delivery.md)). It checks
  the CRC that 7-Zip and earlier releases of `opamp-fleetctl` store for an encrypted header, so a
  wrong `[packages] archive_key` is still named as one, without the reader's own complaint in
  parentheses behind it. It also refuses some malformed `.7z` artifacts that 0.27 took, such as a
  block whose inner coder declares far more output than the block. **What to do:** nothing.

- **The Server and a Gateway no longer offer P-384 for the TLS key exchange**
  ([SEC-post-quantum-hybrid §11](docs/adr/SEC-post-quantum-hybrid.md)). `rustls` 0.23.49 would
  otherwise choose P-384 for every peer that offers it without X25519MLKEM768, at the cost of a
  HelloRetryRequest. Such a peer gets X25519 or P-256, whichever it lists first. A peer that offers
  P-384 alone can no longer connect. The Client and `opamp-fleetctl` still offer P-384, and P-384
  certificates verify as before. **What to do:** nothing, unless a foreign agent, a browser or a
  proxy in front of the Server is restricted to P-384; allow it X25519 or P-256.

- **A Server on PostgreSQL or S3 is the program `server-ha`, with an image of its own**
  ([SRV-ha-server-own-crate](docs/adr/SRV-ha-server-own-crate.md)). `server`, in the image
  `ghcr.io/mbrigl/opamp-fleet-server`, now keeps its state in files alone. Started with
  `[database] store = "postgres"`, `[database.postgres]`, `[blobs] store = "s3"` or `[blobs.s3]`, it
  exits before it opens anything, and names the key and `server-ha`. The commands
  `migrate-to-postgres`, `blobs-to-s3` and `audit-verify --config` are `server-ha`'s. Both programs
  read the same configuration and serve the same API and UI. **What to do:**
  - On files: nothing.
  - On PostgreSQL or S3: run the image `ghcr.io/mbrigl/opamp-fleet-server-ha`, whose program is
    `/usr/local/bin/server-ha`. Data and configuration stay as they are
    ([A Server on PostgreSQL or S3](docs/manual/upgrade.md#a-server-on-postgresql-or-s3)).

- **Lines of the Server have a new log target**
  ([SRV-ha-server-own-crate](docs/adr/SRV-ha-server-own-crate.md)). The default `info` shows every
  line as before. Two groups moved:
  - The lines of the start and the shutdown carried `server` and now carry `fleet_server::program`.
    Among them are the line that says which planes are served and the errors of a shutdown that lost
    audit entries.
  - On `server-ha`, the lines of PostgreSQL, S3, the lease and the presence carried targets under
    `fleet_server::stores` and `fleet_server::instance`, and now carry the same under
    `fleet_server_ha`.

  **What to do:** a `RUST_LOG` or a log filter that names `server` names `fleet_server` instead, and
  on `server-ha` one that names `fleet_server` names `fleet_server_ha` beside it.

### Fixed

- **`migrate-to-postgres` refuses a `--data-dir` inside the old `data_dir`**
  ([SRV-state-stores-contract-pair §27](docs/adr/SRV-state-stores-contract-pair.md)). It left a
  directory in the old one, which then no Server opened. **What to do:** nothing, unless an earlier
  copy put its new `data_dir` there. That Server runs on as before, but the old directory, your
  backup, does not open. To mend it, stop the Server, move the new `data_dir` out, and name its new
  place in `server.toml` or `FLEET_SERVER__DATA_DIR`. Where the old one is a whole volume, as in a
  container, the new one needs a volume of its own.

- **`migrate-to-postgres` no longer says that nothing was written where it cannot know**
  ([SRV-state-stores-contract-pair §27](docs/adr/SRV-state-stores-contract-pair.md)). Where the
  connection ended before the database answered the commit, the records could be in the database
  while the message denied it. The message now says that the outcome is not known, how to tell, and
  what to do. **What to do:** nothing.

## [0.8.14] - 2026-12-14

### Fixed

- **A Gateway restarted while it starts opens its store and carries its Agents.** New connection
  settings restart a Client's Gateway; when that came while the Gateway was still opening the
  store of its bindings, the open it left went on and the new one emptied the directory under it.
  The store's rewrite then failed, and the Gateway refused every Agent behind it until the Client
  was restarted. The second open now waits for the first
  ([CLT-modes-and-gateway-bounds](docs/adr/CLT-modes-and-gateway-bounds.md)). **What to do:**
  nothing.

## [0.8.13] - 2026-12-13

### Changed

- **The Client's unpacking logs under `hivevm_archive`, and the directories it and the Server
  create privately are owner-only up from the first one created**
  ([DEV-crates-cut-by-concern](docs/adr/DEV-crates-cut-by-concern.md)).
  A member the Client leaves outside a program's directory is logged at `debug` under
  `hivevm_archive` instead of `fleet_util::archive`. Where the Server's file store or the Client's
  state creates a missing parent of a private directory, the parent is `0700` rather than the
  umask's mode. **What to do:** a `RUST_LOG` or a log filter that names `fleet_util` names
  `hivevm_archive`.

- **The libraries' log targets carry their new names**
  ([DEV-crates-cut-by-concern](docs/adr/DEV-crates-cut-by-concern.md)).
  The libraries the Server, the Client and `opamp-fleetctl` are built on are renamed: `opamp` to
  `hivevm-opamp`, `opamp-connect` to `hivevm-opamp-connect`, `fleet-transport` to
  `hivevm-transport`, `fleet-tls` to `hivevm-tls` and `fleet-pki` to `hivevm-pki`. A line they
  log, such as one of the listener, is logged under `hivevm_transport::server::listen` instead of
  `fleet_transport::server::listen`. **What to do:** a `RUST_LOG` or a log filter that names
  `opamp`, `opamp_connect`, `fleet_transport`, `fleet_tls` or `fleet_pki` names `hivevm_opamp`,
  `hivevm_opamp_connect`, `hivevm_transport`, `hivevm_tls` or `hivevm_pki`.
- **The Server's log targets name its modules by their new places**
  ([SRV-groups-ranked-stores-behind-ports](docs/adr/SRV-groups-ranked-stores-behind-ports.md)). The
  Server's modules are grouped by concern, so a line logged under `fleet_server::postgres::lease` is
  now logged under `fleet_server::stores::postgres::lease`. The groups: `configs`, `deployments`,
  `packages`, `floors`, `labels`, `listing`, `changed`, `blobs`, `agent_store` and `audit` under
  `domain::`; `ca`, `pki`, `pkcs11`, `bootstrap`, `enrolment`, `enrolment_token`, `revocation`,
  `throttle`, `agent_rate` and `token_secrets` under `trust::`; `fs`, `postgres`, `s3`, `bridge`,
  `audit_log`, `audit_export` and `checkpoint` under `stores::`; `tls`, `listen` and `answers` under
  `listeners::`; `transport` and `agent_cases` under `agent_plane::`; `api`, `operator_cases` and
  `credentials` under `operator_plane::`. **What to do:** a `RUST_LOG` or a log filter that names
  one of these modules by its path names the new path.

### Fixed

- **The Server answers a Client's close with a close frame.** It ended the connection without
  one, so a Client leaving a connection, as after a renewal or new connection settings, read the
  connection's end instead, which a TLS stack reports as an end without `close_notify`. The
  Server now sends the close frame RFC 6455 asks for, once it has let go of the Agents the
  connection carried. A Gateway's downstream endpoint and the Supervisor Endpoint answer the same
  way. A session whose peer does not read the answer lingers up to two seconds before it ends,
  unless the connection is cut first. **What to do:** nothing.

## [0.8.12] - 2026-12-12

### Changed

- **The Client's log targets name its modules by their new places.** The Client's modules are
  grouped by concern, so a line logged under `fleet_agent::transport` is now logged under
  `fleet_agent::connection::transport`. The others: `config_file` and `config_init` under
  `config::`; `connection`, `csr` and `tls` under `connection::` (`connection` as
  `connection::settings`); `floors`, `install` and `update` under `packages::`; `telemetry`,
  `logging`, `audit` and `span` under `observability::`; `host`, `locked`, `process_marks`,
  `storage` and `win32` under `platform::`. **What to do:** a `RUST_LOG` or a log level the Server
  sends that names one of these modules by its path names the new path.

### Removed

- **The bundled UI has one look, the quiet one.** The GitKraken and Carbon looks and the style
  combo that chose between them are gone, and the Operator plane no longer serves `/ui-carbon.css`
  or `/ui-quiet.css`; `/ui.css` is now the quiet look, in warm ivory and ink with a clay accent
  for what is selected and blue links. Light, dark or the system's is chosen as before. **What to
  do:** nothing. A browser that kept another look opens in the quiet one; a
  proxy or bookmark that names one of the two paths gets a 404.
- **A Client no longer takes over a self-update that 0.8.8, or any earlier release, started**
  ([CLT-self-update-one-lifecycle §25](docs/adr/CLT-self-update-one-lifecycle.md)). It reads no
  `update-marker.json` and writes no `update-outcome.json` for a rollback to 0.8.8. Every release
  from 0.5 to 0.8.8 leaves that marker. **What to do:** take a host still on 0.8.8 or earlier to a
  release from 0.8.9 to 0.8.11 first
  ([Upgrading](docs/manual/upgrade.md)).
- **A Client no longer refuses to start when it finds a `client.toml` beside a missing
  `supervisor.toml`**
  ([CLT-installed-service-and-layout §8](docs/adr/CLT-installed-service-and-layout.md)). It comes
  up on defaults and manages nothing, as with any missing configuration. **What to do:** a host
  that still has only a `client.toml` renames it to `supervisor.toml` before it takes this release.
- **A `[self_update]` section fails the load with the message of any unknown section**
  ([CLT-self-update-one-lifecycle §2](docs/adr/CLT-self-update-one-lifecycle.md)), rather than one
  naming `[packages] self_update`. The section is refused as before. **What to do:** nothing; a
  configuration that loads today loads on.

### Fixed

- **The heads of the Agents table no longer run into each other.** Twelve columns shared a page
  of at most 1280 px, so heads such as "Operating System" and "Effective config" were wider than
  their columns and wrote across the next, and Rollout, Effective config and Health had about
  55 px for their badges. The page now grows to 1600 px, a head of two words takes a second
  line, and the table keeps at least 1360 px, scrolling sideways in a narrower window.
  **What to do:** nothing.
- **An Agent whose certificate names no host keeps its identity when it reconnects early**
  ([SRV-instances-share-one-database §8](docs/adr/SRV-instances-share-one-database.md)). An Agent
  on a certificate an operator provisioned without `urn:opamp-fleet:host:<id>` that came back on
  a new connection before the Server noticed its old connection end was taken for a duplicate of
  itself. The Server gave it a new `instance_uid` without its labels and its assignment, and left
  the old record behind, still connected. The certificate is now a peer of its own, as a host is,
  and the newest connection of it carries the Agent. Clones that share one such certificate and
  an `instance_uid` share one record, as clones of one host do. **What to do:** nothing. A record
  such a reconnect left behind reads disconnected and counts toward `max_agents` until you forget
  it.

## [0.8.11] - 2026-12-10

### Added

- **A host enrols with an enrolment token, still approved by an operator**
  ([SEC-enrolment-bootstrap-or-token](docs/adr/SEC-enrolment-bootstrap-or-token.md)).
  `[enrolment] token_listen` in `server.toml` opens the enrolment listener, a third port beside the
  Agent plane and the Operator plane. It serves `/v1/opamp` alone, with the Agent plane's
  certificate, asks for no client certificate, and admits nothing but a certificate request carrying
  `Authorization: Bearer ofe1.<id>.<secret>`, inside an open window. A missing, wrong, ended,
  deleted or full token is answered `401` and counts in the admission throttle. The Enrolments tab
  issues a token with the six subject values, 1 to 90 days and 1 to 1024 hosts, shows it once with a
  copy button, lists and deletes tokens, and names a pending request's token and its subject values;
  the API is `POST`, `GET` and `DELETE /api/v1/enrolment-tokens`. `GET /api/v1/enrolments` lists
  `token` and `token_subject` on a request by token, whose `bootstrap_*` fields are absent. The
  Server keeps only the SHA-256 of a token's secret: in `data_dir/enrolment-tokens.json`, or in the
  table `enrolment_tokens` of PostgreSQL (migration 25, which names 0.8.10 as the oldest Server;
  `migrate-to-postgres` carries the tokens). On the Client, `[enrolment] token_file` and
  `endpoint` in `supervisor.toml` enrol by the token in that file, sent to the enrolment listener
  alone; `[tls] cert_file` and `key_file` are then not needed, and naming both fails the start.
  The Client deletes the file once it connected with its issued certificate. `service install
  --enrolment-token-file <path> --enrolment-endpoint <URL>` writes the section and copies the token
  into the state directory; it starts no service, and the service enrols once you start it. The
  questionnaire asks *certificate or token*. **What to do:**
  nothing, unless you want hosts to enrol by token; then see
  [Enrolment tokens](docs/manual/server.md#enrolment-tokens) and open the listener's port to the
  hosts.

- **A fleet that enrols by token alone needs no bootstrap CA**
  ([SEC-admission-bootstrap-ca-optional §17](docs/adr/SEC-admission-bootstrap-ca-optional.md)).
  `[enrolment] bootstrap_ca_file` is optional; the section needs it, `token_listen` or both, and
  with neither the Server does not start. Without it the Agent plane trusts the client CA alone,
  no bootstrap certificate passes the handshake, and `POST /api/v1/bootstrap-certificates` answers
  `409` naming `bootstrap_ca_file`. `bootstrap_ca_key_file` or `bootstrap_ca_key_label` without
  `bootstrap_ca_file` fails startup, naming the key setting. **What to do:** nothing; a fleet that
  enrols by token alone may drop `bootstrap_ca_file` and the bootstrap CA's key.

- **The Client and the Gateway reach their Server through an HTTP proxy**
  ([CLT-proxy-tunnel-in-fleet-transport](docs/adr/CLT-proxy-tunnel-in-fleet-transport.md)).
  `[proxy] url = "http://<host>:<port>"` sends every connection off the loopback through that
  proxy as a `CONNECT` tunnel: OpAMP over `wss://` and `https://`, enrolment, the probe of an
  offered endpoint, package downloads, the floors, own telemetry, and a Gateway's upstream, cache,
  revocation-list and floor fetches. TLS 1.3 and the client certificate run end to end inside it.
  A host that is an IP literal in `127.0.0.0/8` or `::1` is reached directly, and nothing
  plaintext reaches the proxy. `[proxy] no_proxy` lists the hosts reached directly: exact names,
  suffixes with their dot, addresses and CIDR networks, matched as the URL writes the host, with
  no name resolved. `[proxy] username` and `password_file` send Basic, to a proxy on the loopback
  alone; a remote proxy that demands authentication is reached through a relay there, such as Cntlm
  or Px. Every other form fails the start, naming the key or the entry. **What to do:** nothing,
  unless the host reaches out only through a proxy; then see
  [`[proxy]`](docs/manual/client-connection.md#proxy-through-an-http-proxy).

- **`service install`, the `.msi` and `install.sh` take the proxy**
  ([CLT-proxy-tunnel-in-fleet-transport §10](docs/adr/CLT-proxy-tunnel-in-fleet-transport.md)).
  `service install --endpoint` takes `--proxy`, `--no-proxy`, `--proxy-username` and
  `--proxy-password-file`, writes them as `[proxy]` into a file it creates, and enrols through the
  proxy. It copies the password file's first line into `proxy-password` in the data
  root, owner-only, and `password_file` names the copy; an existing file is kept, as
  for `--endpoint`. `--interactive` and `service config` ask for the proxy and the hosts reached
  directly. The `.msi` takes `PROXY`, `NOPROXY`, `PROXYUSERNAME` and `PROXYPASSWORDFILE`, and
  `install.sh` and `install.ps1` take the four options; both scripts pass them on. `install.sh
  --proxy` also fetches the package through the proxy, with Basic only to a proxy on a loopback IP
  literal and only with `curl`, which reads the credential from its standard input;
  `install.ps1 -Proxy` downloads the `.msi` with `Invoke-WebRequest -Proxy`, under the same
  loopback rule. **What to do:** nothing; see
  [Behind a proxy](docs/manual/client-install.md#behind-a-proxy).

- **The Agent plane serves and signs ML-DSA-65 chains beside the classical ones**
  ([SEC-post-quantum-hybrid](docs/adr/SEC-post-quantum-hybrid.md)), in a build with
  the `post-quantum` feature, as the release artifacts are. `[tls] cert_file_ml_dsa` and
  `key_file_ml_dsa` name the Agent plane's ML-DSA chain and key, which it presents to a Client
  that names the ML-DSA server CA. Every other peer, opamp-go included, gets the classical chain as
  before. `[client_ca] cert_file_ml_dsa` and `key_file_ml_dsa` name the ML-DSA client CA, which
  signs a request for an ML-DSA-65 key. Put that CA into `[tls] client_ca_file` beside the
  classical one. Each pair is named both or neither. The Server refuses to start, naming the keys:
  - an `_ml_dsa` key in a build without the feature;
  - a key that is not ML-DSA-65 or not its certificate's;
  - `[tls] cert_file_ml_dsa` while `client_ca_file` holds no ML-DSA CA or `[client_ca]` names no
    ML-DSA pair;
  - a CA it signs with that `client_ca_file` does not hold, while `[client_ca]` names its ML-DSA
    pair;
  - an ML-DSA CA in `client_ca_file` that shares its subject with a classical CA there.

  A request for an ML-DSA-65 key without an ML-DSA client CA, or for an ML-DSA-44 or ML-DSA-87
  key, is answered `BadRequest`. A member moves to ML-DSA at once only from a certificate the
  Server signed, in a chain that goes back to an approved enrolment, and only once per Host. Every
  other move is answered `BadRequest` for now. `server pki status` and the daily check read every
  CA of a bundle and the ML-DSA files. Nothing changes for a configuration without the new keys.
  The PostgreSQL store gains an index on the certificates' host and issuer at startup
  (migration 24), by which a move asks whether its Host has moved. The migration names 0.8.10 as
  the oldest Server, which reads and writes the same rows through it.

- **A Client can require an ML-DSA-65 signature beside the Ed25519 one**
  ([SEC-post-quantum-hybrid](docs/adr/SEC-post-quantum-hybrid.md)). A quantum computer
  forges Ed25519; it cannot forge ML-DSA-65 of FIPS 204. Make a second key with
  `opamp-fleetctl package keygen --ml-dsa`, and sign each artifact with both keys:
  `opamp-fleetctl package sign --ml-dsa-key <file>` prints the ML-DSA-65 signature on a second
  line. Give it to the entry as `signature_ml_dsa` beside `signature` on
  `PUT …/entries/{os}/{arch}/signature`; a write without it removes a stored one. A Client whose
  `[packages]` names `verification_key_ml_dsa` beside `verification_key` takes a package, its own
  update included, only when both signatures verify. Its Agents report
  `opamp_fleet.package.signature = ed25519+ml-dsa-65`, and the Server offers them both
  signatures. An entry without the ML-DSA-65 one is no candidate for them, and the fleet view's
  `package_signature_missing` says so. The key set alone, or malformed, fails the start. A Client
  without it, and every Agent without the attribute, sees nothing change. Neither `[attributes]`
  nor a Server label may set the attribute: the Client's start fails, and the label is refused.
  The PostgreSQL store gains a nullable column, `package_entries.signature_ml_dsa`, at startup.
  **What to do:** nothing, unless a host is to require both signatures: then sign every entry with
  both keys first, and add the public key to that host's `supervisor.toml` after. A Server of
  0.8.10 or older offers such a host the Ed25519 signature alone, which it refuses. During a
  rolling update, an instance of 0.8.10 that replaces an entry's bytes or Ed25519 signature
  leaves its ML-DSA-65 signature as it was. A host with both keys then refuses that install, and
  nothing else changes. A Server that holds `[packages] verification_key_ml_dsa` reports an
  ML-DSA-65 signature over bytes the entry no longer holds as `signature_ml_dsa_state` `invalid`;
  without that key nothing flags it. Write both signatures of such an entry again once every
  instance runs 0.8.11. A PostgreSQL row with an ML-DSA-65 signature but no Ed25519 one is read
  without it. A Server rolled back to 0.8.10 on PostgreSQL ignores the column. On the filesystem
  store it fails to open a store that holds an ML-DSA-65 signature: remove those signatures first.
- **A floor can carry an ML-DSA-65 signature, and a Client with both keys keeps only such a floor**
  ([SEC-post-quantum-hybrid §24](docs/adr/SEC-post-quantum-hybrid.md),
  [SEC-post-quantum-hybrid §27](docs/adr/SEC-post-quantum-hybrid.md)).
  `opamp-fleetctl package floor --ml-dsa-key <file>` prints the ML-DSA-65 signature on a second
  line. Give it as `signature_ml_dsa` beside `signature` on
  `PUT /api/v1/package-floors/{agent_type}`; a write without it leaves the floor without one, and
  the list shows it. The Agent plane, and each Gateway, serves
  `GET /v1/package-floors/ml-dsa-65` with the floors that carry both signatures.
  `GET /v1/package-floors` answers exactly as before. A Client that names
  `verification_key_ml_dsa` fetches the new route and keeps a floor only when both signatures
  verify. Its `package-floors.json` keeps its format, so a Client rolled back reads it. The
  PostgreSQL store gains a nullable column, `package_floors.signature_ml_dsa`, at startup.
  **What to do:** update the Server and every Gateway, and sign each floor with both keys, before a
  host is given the ML-DSA-65 key. Such a host keeps no floor signed with Ed25519 alone. A Server
  or Gateway of 0.8.10 or older answers the new route `404`, and the host then keeps no new floor
  until that hop is updated; the floors it holds stay. During a rolling update, an instance of
  0.8.10 that raises a floor leaves the ML-DSA-65 signature of the version before. A host with both
  keys then keeps its old floor, and nothing else changes. A Server that holds
  `[packages] verification_key_ml_dsa` reports that floor's `signature_ml_dsa_state` `invalid`.
  Write that floor again with both
  signatures once every instance runs 0.8.11. A Server rolled back to 0.8.10 on PostgreSQL ignores
  the column. On the filesystem store it fails to open a floors file that holds an ML-DSA-65
  signature: write those floors again without it first. A floor signature that is not 64 bytes,
  which no release writes, fails the filesystem store's open; PostgreSQL skips that floor and
  warns.
- **A whole Package is signed with both keys at once, and the Server checks the second signature**
  ([SEC-post-quantum-hybrid §21](docs/adr/SEC-post-quantum-hybrid.md),
  [SEC-post-quantum-hybrid §28](docs/adr/SEC-post-quantum-hybrid.md)).
  `opamp-fleetctl package sign --key <file> --ml-dsa-key <file> --signing-info <file>` signs
  every entry of a signing file with both keys and writes it as `opamp-fleet-signing-v2`, with
  `signature_ml_dsa` beside `signature`. Without `--ml-dsa-key` it reads and writes
  `opamp-fleet-signing-v1` exactly as before, and refuses a v2 file. The Packages tab imports both
  formats, writes each entry's pair, and shows each entry's ML-DSA-65 state beside the Ed25519
  one; its Sign field takes an ML-DSA-65 signature beside the Ed25519 one. The Agents tab marks an
  Agent that requires both signatures. `server.toml` may name `[packages] verification_key_ml_dsa`,
  the hex ML-DSA-65 public key. With it, each entry and each floor reports
  `signature_ml_dsa_state` `valid` or `invalid`; without it, `unchecked`, and `missing` where
  there is no such signature. An entry's is checked when it is written and when the store is
  loaded, a floor's when it is written and when it is listed. An `invalid` one is stored and
  offered all the same. The log warns when one is written, and for an entry when the store is
  loaded too. A floor's `package_floor.set` audit entry names the state when an ML-DSA-65
  signature was written. A malformed key fails the start naming it. **What to do:** nothing; to
  have the Server check the second signature, add the ML-DSA-65 public key to its `[packages]`.
- **A new host can require both signatures from its first start**
  ([SEC-post-quantum-hybrid §20](docs/adr/SEC-post-quantum-hybrid.md)). The fleet's files
  may hold `package-signing-key-ml-dsa.pub`, the hex ML-DSA-65 public key, beside
  `package-signing-key.pub`. `service install --endpoint`, and with it `install.sh`, the `.msi`
  with `FLEETFILES`, `install.ps1 -FleetFiles` and winget, writes it into the new
  `supervisor.toml` as `[packages] verification_key_ml_dsa`, so the Client requires both
  signatures when it first starts. `--interactive` takes it unasked beside the Ed25519 key it
  offered from the same directory. The file without a usable `package-signing-key.pub` beside it,
  or holding no ML-DSA-65 key, fails the install before anything is written, naming the file. An
  install that keeps an existing `supervisor.toml` leaves it unchanged and only warns. A key file
  may start with a UTF-8 byte order mark; UTF-16 text is named as such. `opamp-fleetctl pki init
  --ml-dsa` makes the ML-DSA-65 key pair with the rest, its seed and its public key in the offline
  directory, and names the key in `supervisor.toml.fragment`. `opamp-fleetctl package keygen --out
  <dir>` writes the private key and the public key into a directory under the fleet files' names.
  An answer that removes the Ed25519 key in the questionnaire now removes
  `verification_key_ml_dsa` with it. **What to do:** nothing; a fleet directory without the file
  installs as before. Before a host gets the key, update the Server and every Gateway and sign
  every entry and floor with both keys: such a host refuses an offer without both, its own update
  included. To move a host installed before, add the key to its `supervisor.toml` and restart it.
- **ML-DSA-65 is in a build only with the `post-quantum` feature, and every release artifact has
  it** ([SEC-post-quantum-hybrid §29](docs/adr/SEC-post-quantum-hybrid.md)). The Cargo
  feature `post-quantum` of `fleet-agent`, `fleet-server` and `fleet-tools` is off by default; a
  build without it carries no ML-DSA code. The released Client, Server image, `opamp-fleetctl`
  and installers are built with it. Built without it, the Client fails its start on `[packages]
  verification_key_ml_dsa` naming the feature, never reports `opamp_fleet.package.signature` and
  fetches `GET /v1/package-floors` alone; `service install` fails on
  `package-signing-key-ml-dsa.pub` for a new `supervisor.toml` and only warns for a kept one. The
  Server built without it fails its start on its own `verification_key_ml_dsa`, and still stores,
  offers and serves ML-DSA-65 signatures, each reported `unchecked`. `opamp-fleetctl` built
  without it refuses `keygen --ml-dsa`, `sign --ml-dsa-key`, `floor --ml-dsa-key` and `pki init
  --ml-dsa`. **What to do:** nothing with the released artifacts. A program built from source
  needs `--features post-quantum` to hold or check an ML-DSA-65 key.
- **Outbound connections offer a post-quantum key exchange first, and the Server takes it from a
  peer that lists it first**
  ([SEC-post-quantum-hybrid](docs/adr/SEC-post-quantum-hybrid.md)). A build with
  the `post-quantum` feature, as every release artifact is, offers the hybrid TLS 1.3 key exchange
  X25519MLKEM768 of RFC 10024 before X25519, P-256 and P-384: ML-KEM-768 beside X25519, so a
  connection recorded today stays confidential against a later quantum computer. The Client, the
  Gateway, `opamp-fleetctl` and the Server's connections to its stores, mirrors and telemetry
  offer it first. The Agent plane, the Operator plane and a Gateway's listener take the group in
  the peer's order, so a peer that lists the hybrid first gets it: a Client of this release,
  Chrome from version 131, Go from 1.24. Every other peer gets the classical group it got before
  and none is refused; one that takes X25519 needs no HelloRetryRequest. A ClientHello of such a
  build is about 1.2 KB larger until rustls remembers the group the server took. The aarch64
  builds take ML-KEM's formally verified portable code in place of its NEON code. `cargo deny` now
  checks the five targets the release builds alone. **What to do:** nothing. A program built from
  source needs `--features post-quantum` to offer the hybrid, and has to be built from the checkout
  so it takes `.cargo/config.toml`. A peer that cannot read a ClientHello split over several TCP
  reads fails such a handshake ([tldr.fail](https://tldr.fail/)): fix or bypass it, or run a build
  without the feature, since no setting turns the hybrid off.

### Changed

- **Without a bootstrap CA, a certificate the client CA did not issue directly is refused**
  ([SEC-admission-bootstrap-ca-optional §17](docs/adr/SEC-admission-bootstrap-ca-optional.md)).
  A certificate below an intermediate of the client CA passed the handshake and was admitted as a
  member's where `server.toml` named no bootstrap CA. It now fails admission, as it only enrolled
  where a bootstrap CA was named. **What to do:** where hosts hold certificates from an
  intermediate below the client CA, add that intermediate to `[tls] client_ca_file` before the
  upgrade. That includes a `[client_ca] cert_file` that `client_ca_file` does not hold: the
  certificates this Server issued with it are refused until it is there. A CA set up by
  `opamp-fleetctl pki init` is in `client_ca_file` already.

- **The Client no longer takes a proxy from its environment**
  ([CLT-proxy-tunnel-in-fleet-transport §8](docs/adr/CLT-proxy-tunnel-in-fleet-transport.md)).
  `HTTPS_PROXY`, `HTTP_PROXY`, `ALL_PROXY` and `NO_PROXY`, in either case, are ignored on every
  connection. Before, they steered the Client's `https://` OpAMP, its downloads and its own
  telemetry, and could send a plaintext loopback endpoint to a proxy. **What to do:** a host that
  reaches its Server, or its telemetry receiver, over `https://` only through such a variable loses
  that path on upgrade. Write the proxy into `[proxy] url`, and the exemptions into `no_proxy`, in
  the same step as the upgrade: an older Client refuses `[proxy]` as an unknown section.

- **`opamp-fleetctl pki init --ml-dsa` now also makes the ML-DSA-65 CAs and server certificate**
  ([SEC-post-quantum-hybrid §45](docs/adr/SEC-post-quantum-hybrid.md)). Beside the
  ML-DSA-65 package signing key, it makes the ML-DSA server CA, the ML-DSA client CA and the
  ML-DSA server certificate. `server-ca.pem` then holds both server CAs, the classical one first,
  and `client-cas.pem` both client CAs; the fragments name the `_ml_dsa` keys. A host given that
  `server-ca.pem` accepts only the ML-DSA chain from its Server. With `--ml-dsa` the product takes
  at most 38 characters. `pki token-init --ml-dsa` makes the ML-DSA client CA as files beside the
  token's classical one, and `pki server-cert --ml-dsa` signs an ML-DSA server certificate. `pki
  add-ml-dsa` adds the set to an existing fleet: `server-cas.pem`, `client-cas.pem`, the ML-DSA
  files and two fragments, overwriting nothing. `pki status` lists every CA of `server-ca.pem`.
  A build without the `post-quantum` feature refuses every one of these, naming the feature.
  **What to do:** nothing for a fleet without ML-DSA. To add it, follow the order of
  [ML-DSA-65 certificates](docs/manual/setup.md#ml-dsa-65-certificates): the Server first, then
  the hosts that reach it directly. A Gateway serves no ML-DSA chain yet, so give no host behind
  one the ML-DSA server CA. A Client does not move to an ML-DSA certificate yet. Before a Server
  rollback, take the ML-DSA server CA out of every host's `server-ca.pem`: a Server without the
  `_ml_dsa` keys cuts those hosts off.
- **A Client's own telemetry keeps the classical chain beside an ML-DSA anchor**
  ([SEC-post-quantum-hybrid §40](docs/adr/SEC-post-quantum-hybrid.md)). A Client
  whose `[tls] ca_file` holds the ML-DSA server CA accepts only the ML-DSA chain from its Server,
  and still accepts a telemetry collector's classical chain. Packages come only from the Server's
  origin, so they are held to the ML-DSA chain too; the exempt form waits for a mirror path, which
  a Client does not have yet. **What to do:** nothing.
- **Every TLS connection prefers AES-256-GCM, and the Server and the Gateway choose the suite**
  ([SEC-tls13-transports-bounded](docs/adr/SEC-tls13-transports-bounded.md)). The suites with
  a 256-bit key now come first: AES-256-GCM, then ChaCha20-Poly1305, then AES-128-GCM. A quantum
  computer halves the strength of a key against search, and a 256-bit key keeps 128 bits of it.
  Both planes and a Gateway's endpoint now choose by this order rather than by the client's, so a
  client that lists AES-128-GCM first, as Go's TLS does, gets AES-256-GCM. This holds in every
  build, with `post-quantum` and without. **What to do:** nothing. No suite was removed, and a peer
  that offers only AES-128-GCM or only ChaCha20-Poly1305 connects as before.
- **Security: a renewal carries on what the register holds, not what the certificate claims**
  ([SEC-post-quantum-hybrid §43](docs/adr/SEC-post-quantum-hybrid.md)). Whoever
  recovers the client CA's key can mint a certificate with the issuer and serial of a real host's
  certificate under a key of their own, or one that names a real host. Three rules now hold for
  every renewal, in every build. A renewal of a certificate whose issuer and serial the register
  holds under another key is refused with `BadRequest`, and nothing is signed. A renewal of a
  registered certificate takes its host and subject values from the register. A renewal of a
  certificate the register does not hold takes the host derived from its issuer and serial, even
  when the certificate names a host, so it neither lands under that host nor counts toward its
  three certificates. On PostgreSQL the database is asked before a certificate counts as outside
  the register, and a renewal is answered `Unavailable`, which the Client retries, while it cannot
  be read. **What to do:** nothing for hosts whose certificates the Server signed. A
  certificate you provisioned yourself that names a host id lands under a new host at its first
  renewal, a new entry in the fleet view. A Gateway on such a certificate admits nobody after that
  renewal until you mark its new host as a Gateway; mark it at once, or have the Gateway enrol
  before the upgrade.
- **The Server refuses a client certificate life above 90 days**
  ([SEC-enrolment-bootstrap-or-token](docs/adr/SEC-enrolment-bootstrap-or-token.md)).
  `[client_ca] validity_days` now runs from 1 to 90, for the classical and the ML-DSA-65 client
  certificate alike. A longer life stops the Server at startup, naming `[client_ca] validity_days`
  and the bound. An earlier release started with any value, so a `server.toml` with
  `validity_days = 3650` issued host certificates that lived ten years. **What to do:** before
  the upgrade, lower `validity_days` to 90 or less where it names more; the default of 30 is not
  affected. An earlier Server starts with the lowered value too, and a rollback needs no change.
  Certificates already issued keep their life until they are renewed.
- **A leftover `[packages] allowed_sources` is refused as an unknown key**
  ([PKG-signed-packages-and-delivery §51](docs/adr/PKG-signed-packages-and-delivery.md)). The
  Client's start still fails on it, now with ``unknown field `allowed_sources` `` in place of a
  message of its own. **What to do:** nothing; a file without the key is not affected.

### Fixed

- **On Windows, a process account the system writes by alias is granted and withdrawn once**
  ([CLT-service-accounts-sysusers-network §1](docs/adr/CLT-service-accounts-sysusers-network.md)).
  The
  system writes some accounts in a DACL by an alias, `LA` for the built-in Administrator, `LG` for
  the Guest, and the domain aliases. The Client compared the account as written, so for such a
  process account it added a new entry beside the old one on every start and never found the
  grant in place, and a withdrawal left the account's entries behind. It now reads an alias as the
  account it names. **What to do:** nothing.

- **`server audit-verify` on the record of a running Server passes over a file its rotation
  deleted** ([SEC-audit-records-chained](docs/adr/SEC-audit-records-chained.md)). The files
  are listed, then read, and a rotation between the two failed the run with `No such file or
  directory`. The record is now read as it stands after the rotation. **What to do:** nothing.

- **A backslash no longer hides a remote host behind the loopback rule**
  ([SEC-connection-settings-never-plaintext](docs/adr/SEC-connection-settings-never-plaintext.md),
  Q-1). `ws://` and `http://` are allowed to `127.0.0.1` and `::1` alone, but the check ended a
  URL's host at `/`, `?` or `#` only, while the HTTP client of the Server's `[audit.export]` and
  `[blobs.s3]` and of the Client's `http://` endpoint, for OpAMP or for enrolment, also ends it at
  `\`. So `http://evil.example\@127.0.0.1/` passed as loopback there, and the connection went in
  plaintext to `evil.example`. A `ws://` endpoint and the telemetry endpoints refused such a URL
  when connecting already. The check now ends the host where those clients do. **What to do:**
  nothing; a configuration that writes such a URL fails at start now, naming it.

- **An HTTP/2 response its peer strands behind a lowered window ends its connection**
  ([SEC-tls13-transports-bounded §27](docs/adr/SEC-tls13-transports-bounded.md)). After a
  response body ended, h2 could still queue its last frames. A peer that then lowered its stream
  window by a SETTINGS frame left them waiting for a window it never opened, and held the
  connection with them for as long as it liked. Each listener now reads the HTTP/2 frames it
  writes and the flow-control windows its peer sets. A stream whose body has ended is held to the
  write floor on its own until its last frame is written. The connection ends a window after its
  peer stops taking that stream, however much it takes of the others.
- **Every key the fleet makes stays ECDSA P-256**
  ([OPS-operator-program-fleetctl §5](docs/adr/OPS-operator-program-fleetctl.md),
  [SEC-enrolment-bootstrap-or-token §3](docs/adr/SEC-enrolment-bootstrap-or-token.md)).
  rcgen 0.14.11 makes P-384 keys by default, where 0.14.10 made P-256 keys. `opamp-fleetctl pki`,
  the Server's bootstrap certificates, and the Client's certificate request now name P-256. A key
  made by an earlier release was P-256 already, so nothing has to be done.
- **`opamp-fleetctl package pack --format 7z` reads back the artifact it wrote**
  ([PKG-signed-packages-and-delivery](docs/adr/PKG-signed-packages-and-delivery.md)). It opens the
  `.7z` with the archive key given, as a Client does, before it prints the SHA-256. An artifact
  that does not open, or that yields another program, is deleted, and the command fails naming
  it. None did in a million packs; the check keeps a package no Client can install from being
  signed. **What to do:** nothing.
- **A Client with the wrong `[packages] archive_key` says so for every encrypted `.7z`**
  ([PKG-signed-packages-and-delivery §54](docs/adr/PKG-signed-packages-and-delivery.md)). About one
  wrong key in four thousand failed as a broken archive, `Broken or unsupported archive: no
  Header`, because sevenz-rust2 0.27 checks no CRC over the header it decrypts. Such a failure now
  names the wrong key, as every other one does.

## [0.8.10] - 2026-12-03

Nothing a running deployment sees changed. The release carries the decision record restated, and
a test dependency updated. **What to do:** nothing.

## [0.8.9] - 2026-12-02

### Added

- **A new Client version that never reaches the Server rolls back**
  ([CLT-self-update-one-lifecycle](docs/adr/CLT-self-update-one-lifecycle.md)).
  A self-updated Client that stayed up without a reply used to stay on probation for as long as it
  ran, off the fleet until someone logged in. Now it has 30 minutes from the switch. Without a
  reply by then it points `current` back and exits, and the previous version reports the package
  failed with `did not reach the Server within <n> s`, counted as `rolled_back`. A version that
  reached the Server, but whose Supervisors did not recover, reports
  `its Supervisors <names> were not healthy again within <n> s` instead. A version that reached
  the Server in an earlier run, with no named Supervisor down, reports
  `did not reach the Server within <n> s` too. A restart does not reset the deadline. The new key
  `[packages] probation_deadline_secs` changes it; `0` fails startup. A Server outage longer than
  the deadline during a rollout rolls the updated hosts back. Each tries the version once more
  after the retry delay below. To retry sooner, offer a new version.
- **A rolled-back Client version is tried once more after six hours**
  ([CLT-self-update-one-lifecycle](docs/adr/CLT-self-update-one-lifecycle.md)). A
  rollback used to hold the host on the previous version until the operator offered a newer one,
  even when the cause had passed, such as a Server outage longer than the probation deadline. Now
  the previous version records the retry in `self-update.json` in `state_dir`. After the delay it
  asks the Server for its offer once more, and the Server offers what the rollout assigns. A second
  rollback of the same offer is final, even when another offer arrived during its probation. A
  refused signature, check or self-check earns no retry.
  The new key `[packages] rollback_retry_secs` sets the delay, 21 600 seconds by default; `0` turns
  the retry off. The previous version keeps the retry, so a rollback to 0.8.8 or older earns none.
  Such a version also loses the cause where a crash cuts the rollback short. It then reports an
  update that did not take over.
- **A Client that panicked says so in the fleet view**
  ([CLT-panic-logged-ended-reported](docs/adr/CLT-panic-logged-ended-reported.md)). A panic
  used to show only in the host's log; in the fleet view the Client merely reconnected. Now the
  panic hook writes `last-panic.json` into `state_dir`. The next run counts the panic in the new
  metric `opamp_fleet.client.panics`. While the same version runs, the Client Agent's last error
  reads `panicked at <place>, <time>: <message>`, with the message cut at 256 bytes. An update to
  another version clears it. The first 256 bytes of a panic message thus reach the Server.
- **A Client warns before its certificate ends, and measures the time left**
  ([CLT-client-measures](docs/adr/CLT-client-measures.md)). A Client whose
  renewal stalled kept presenting its certificate until it ended, with no sign before the host
  fell out of the fleet. Now the new gauge `opamp_fleet.certificate.remaining` reports the seconds
  left, with `certificate.role` `client` or, on a Gateway, `gateway`. With less than a sixth of
  the validity left, the Client logs a warning at start and once an hour. Nothing is configured;
  add an alert rule on the gauge.
- **The Server raises a Client's log level for an hour**
  ([CLT-supervisor-set-and-log-level](docs/adr/CLT-supervisor-set-and-log-level.md)). Seeing
  `debug` lines used to take a login to the host, a changed `RUST_LOG` and a restart. Now a
  Configuration for the Client itself may carry `[logging] level`, one of `error`, `warn`,
  `info`, `debug` and `trace`. The log file and stderr take it until the new key
  `[logging] remote_level_secs` runs out, 3 600 seconds by default; `0` fails startup. Then the
  start level returns. A later Configuration without a level and a restart end it too, and the
  file never holds it. An unknown level, or one in two entries, fails the Configuration before
  anything stops. A host with `server_manages_set = false` takes no level.
- **A Gateway reports how full its package cache is**
  ([CLT-client-measures](docs/adr/CLT-client-measures.md)). A full cache
  used to show only as warnings once artifacts stopped fitting, in the middle of a rollout. Now
  the new gauge `opamp_fleet.gateway.cache.size` reports the bytes the cache holds. The new gauge
  `opamp_fleet.gateway.cache.limit` reports `[gateway] package_cache_bytes`. Both are in bytes.
  A Client without `[gateway]` reports neither. Nothing is configured; add an alert rule on the
  two.
- **`service uninstall --purge` removes an install for good**
  ([CLT-install-uninstall-scripts](docs/adr/CLT-install-uninstall-scripts.md)). An install
  from the archive or by hand has no package to purge. Removing it used to
  mean finding the layout, the configuration, the state and the log by hand. Now `--purge`
  deregisters the services, then removes the layout root and the data root. It asks nothing. It
  removes nothing outside the two roots and names what it left there. It follows no link. It names
  each path it failed to remove and then fails. Pass the `--root` and `--data-root` the install
  took. The identity goes too, so a later install enrols as a new Agent. Without `--purge`
  nothing changes.
- **`service uninstall --purge` stops the services first, and refuses a root that is no install**
  ([CLT-install-uninstall-scripts](docs/adr/CLT-install-uninstall-scripts.md)). On Linux
  the purge used to empty the roots under a Client that kept running. A mistyped `--root` emptied
  whatever tree it named. Now the purge refuses a filesystem, drive or share root, and the home
  directory. It refuses a layout root without `current` or `versions/`, and a data root without
  `supervisor.toml` or `state/`. It refuses a layout root the registered service does not run from.
  Links are resolved first. A refusal names the root and the reason, and changes nothing. The purge
  then stops both services; a failed stop deregisters and removes nothing. On Windows it holds the
  install lock throughout. It moves its own running program out of the root and has it deleted at
  the next restart.
- **On Windows the machine `Path` names the Client through `current`**
  ([CLT-install-uninstall-scripts](docs/adr/CLT-install-uninstall-scripts.md)). Nothing
  added a directory to `Path` on Windows. An operator typed a full path and often ran the MSI's
  copy, which is the old version after a self-update. Now a system-scope `service install` adds
  `<layout-root>\current` to the machine `Path` once. `service uninstall` removes that entry and
  leaves the others. A failed change is a warning that names the entry. A shell opened before the
  install sees the entry once it is opened anew.
- **Each release ships `install.ps1`, which checks and installs its `.msi`**
  ([CLT-install-uninstall-scripts](docs/adr/CLT-install-uninstall-scripts.md)). A Windows host
  without winget had no one-step install. An operator downloaded the `.msi`, checked it by hand or
  not at all, and typed the `msiexec` line. Now the release writes its version and the `.msi`'s
  SHA-256 into `install.ps1`. Run elevated, the script downloads the `.msi` and checks it. A file
  that does not match is removed, and the script fails. A match installs with
  `msiexec /qn /norestart`, and the script exits with its code. The script holds the file open,
  for reads only, from the check until `msiexec` returns. `-Endpoint` passes `ENDPOINT` and
  `-NoSelfUpdate` passes `SELFUPDATE=0`; no other property passes. An `-Endpoint` with a quote, a
  space or another character no URL holds is refused. `OPAMP_FLEET_DOWNLOAD_BASE` names a mirror.
  The script is unsigned; run it with `-ExecutionPolicy Bypass`.
- **The Client keeps a hash-chained record of its security decisions**
  ([SEC-audit-records-chained](docs/adr/SEC-audit-records-chained.md)). Only the log
  told of a refused package, a rollback, a refused Supervisor set or a renewal, and nothing showed
  a line changed or removed. Now each decision is a JSON line in `state_dir/audit/audit.<n>.jsonl`.
  Each line names the SHA-256 of the line before it. A file past 10 MiB starts the next one, and
  the last 10 files are kept, up to 100 MiB. A Supervisor that refuses a package offer before any
  download writes a `package.refused` entry with its `check`. One that refuses an offered
  configuration writes a `remote_config.refused` entry with the configuration's hash. Both name the
  Supervisor. A refusal by the Client's own Agent at offer time is recorded too.
  `supervisor audit verify` walks the chain. It exits 1 naming the first file and line that break
  it. A failed write is a warning, and the decision stands. Nothing to change before the upgrade.
- **A Windows rollout enrols each host in one step**
  ([CLT-install-uninstall-scripts](docs/adr/CLT-install-uninstall-scripts.md)). An Intune, Group
  Policy or `msiexec /qn` rollout used to leave each host to be enrolled by hand afterwards. Now
  the `.msi` takes `FLEETFILES`, the directory of the fleet's files, and `BOOTSTRAPPASSWORDFILE`,
  the file holding a `bootstrap.p12`'s password. With `ENDPOINT` and a bootstrap identity in that
  directory, the install leaves the opened identity in the state directory, starts the service and
  returns. The service enrols in the background and logs the request's key fingerprint; approve it
  as for any host. Once the certificate is stored, the service deletes the identity and starts its
  Supervisors. `install.ps1` passes them as `-FleetFiles` and `-BootstrapPasswordFile`, and winget
  as `--custom "ENDPOINT=<URL> FLEETFILES=<dir> BOOTSTRAPPASSWORDFILE=<file>"`. Only paths pass;
  the password stands in no property, command line or log. `FLEETFILES` without `ENDPOINT`, or
  `BOOTSTRAPPASSWORDFILE` without `FLEETFILES`, fails the install. `service install --no-wait` is
  the new flag behind it. `service uninstall` deletes an identity the service has not taken up
  yet. An install without `FLEETFILES` behaves as before.

### Changed

- **A Client's download slower than 64 KiB/s fails**
  ([PKG-resume-bound-counts-waits](docs/adr/PKG-resume-bound-counts-waits.md)). A Client's
  download used to have only the read timeout of 60 seconds. A body that trickled just inside it
  could run for hours. Now each answer's body must average 64 KiB/s after its first minute, as a
  Gateway's fetch must. A slower body fails the download without a resume, and the error names
  the source. This holds for every package, the Client's own self-update included. Nothing is
  configured. **What to do:** check that each host reaches its Server or Gateway at 64 KiB/s or
  more. A host on a slower link fails its next self-update. It can still be updated by hand: the
  release's `.deb`, `.rpm` or `.msi`, or `install.sh` or `install.ps1`, which download without a
  pace floor.
- **A new Client version commits only once its Supervisors run again**
  ([CLT-self-update-one-lifecycle](docs/adr/CLT-self-update-one-lifecycle.md)).
  A self-updated Client used to commit on the Server's first reply. A version that reached the
  Server but broke the start of the supervised programs stayed. Now the update marker names the
  Supervisors that were healthy at the switch. The new version commits once the Server has
  replied and each of them still in the set is healthy again. Until then its package stays
  `Installing` with `on probation until <time>`, the deadline in UTC
  ([CLT-self-update-one-lifecycle](docs/adr/CLT-self-update-one-lifecycle.md)).
  It used to report `Installed` before its commit, so a rollout that waits for `Installed` moved
  past a host that could still roll back. The Client now acknowledges the Server's repeated offer
  only at the commit, and then reports `Installed`. A version that does not commit within
  `[packages] probation_deadline_secs` rolls back. A Supervisor already down at the switch holds
  nothing. Nothing is configured. **What to do:** nothing. `Installed` for a Client's own package
  now means the new version has committed.
- **The Client keeps a self-update's state in one file, `self-update.json`**
  ([CLT-self-update-one-lifecycle](docs/adr/CLT-self-update-one-lifecycle.md)). The Client
  kept a self-update's progress in several files in `state_dir`, each written on its own. A crash
  between two writes could leave them out of step. Now the probation, the outcome owed to the
  Server, the retry and the echo live in `self-update.json`. Each step replaces the file whole,
  through a temporary file and a rename. A file that does not parse is logged as a warning and
  removed. A Client updated from 0.8.8 reads the `update-marker.json` of 0.8.8 once. A rollback to
  0.8.8 leaves that version `update-outcome.json`, so it still reports the failure. **What to
  do:** nothing.
- **The Client's log file is capped by size as well as by days**
  ([CLT-installed-service-and-layout](docs/adr/CLT-installed-service-and-layout.md)). The log
  used to be bounded by days alone. A Client in an error loop logs on every attempt and could fill
  the disk of its log directory within the seven days it keeps. Now a day's file that reaches
  `[logging] max_file_bytes`, 100 MiB by default, goes on in `supervisor.<date>.<n>.log`. When all
  the files exceed `[logging] max_total_bytes`, 1 GiB by default, the Client deletes the oldest,
  never the one it writes. A zero in either key fails startup, and so does a total below a file.
  When a new file cannot be opened, or a write fails as on a full disk, the Client writes one line
  to stderr naming the directory and the error. It writes it once until a write succeeds again.
  The lines in between are lost.
- **A self-update waits while a Supervisor applies a configuration**
  ([CLT-self-update-one-lifecycle](docs/adr/CLT-self-update-one-lifecycle.md)). A
  rollout that released a Configuration and a Client version in one round could restart the
  Client in the middle of an apply. The apply then never reported `APPLIED` or `FAILED`. Now a
  verified self-update waits while any Supervisor reports its configuration `APPLYING`. The
  Client's own package stays `Installing` with `waiting for the apply of <supervisor>`, and goes
  ahead after the Server's next reply once the last apply has reported. Nothing is configured.
- **A Client waits at most five minutes for a wait the Server names**
  ([SEC-tls13-transports-bounded](docs/adr/SEC-tls13-transports-bounded.md)). A
  `Retry-After` on a refused connection or poll, and the retry hint of an `Unavailable`, used to
  be waited as long as they named. A Server or a Gateway that named a day kept its Clients away
  for a day. Now the Client waits at most 300 seconds, on both transports, and never less than
  its next backoff step. Nothing is configured.
- **A panic ends the Client with exit code 101, logged first**
  ([CLT-panic-logged-ended-reported](docs/adr/CLT-panic-logged-ended-reported.md)). A panic on any
  thread of the Client used to end only the task it happened in, and the Client ran on without it.
  Now the panic's message, place and thread are written to stderr and to the Client's log file, and
  the process exits with code 101. The service manager restarts the Client, as after any failure
  exit. During probation after a self-update, such a run counts as a failed attempt. A Client that
  restarts with exit code 101 has hit a bug; the log line names the place to report.
- **A broken package download resumes by range**
  ([PKG-resume-bound-counts-waits](docs/adr/PKG-resume-bound-counts-waits.md)).
  A download whose connection broke off used to fail and start from the first byte next time. On
  a link that drops every few minutes, a large artifact never arrived. Now the Client keeps the
  bytes it holds and asks for the rest with `Range: bytes=<n>-`, up to 5 times in one download.
  Only a broken link resumes. A refused resume request, such as a redirect to another host, fails
  the download at once with its own reason.
  A Gateway's fetch into its cache resumes the same way. The Server's download route and the
  Gateway's answer such a range with `206` and the rest, and a start past the end with `416`. The
  hash still covers the whole file, and a failed download still leaves no file. Each resume is
  one more request against the host's rate. Nothing is configured.
  The 30 minutes of asking count the waits and each request until its answer's first byte. The
  body does not count, so a slow download that breaks after 30 minutes of transfer still resumes.
- **The Client's service waits for the network, and the packages declare its account**
  ([CLT-service-accounts-sysusers-network](docs/adr/CLT-service-accounts-sysusers-network.md)). At
  boot
  the Client could start before the network was up. Its first connections failed, and its backoff
  grew before the network came. Now its systemd unit holds `Wants=` and
  `After=network-online.target`; the second service's unit does not. The next `service install`
  or package upgrade writes it. The `.deb` and the `.rpm` now ship
  `/usr/lib/sysusers.d/opamp-fleet.conf` for the account `opamp-fleet`. Where `systemd-sysusers`
  is present, the post-install applies that file; elsewhere it runs `useradd` as before. A failing
  `systemd-sysusers` warns on stderr and falls back to `useradd`.
- **A locally edited Supervisor set is reported at start, and the Server's set wins**
  ([CLT-supervisor-set-and-log-level](docs/adr/CLT-supervisor-set-and-log-level.md)).
  A Client whose `[[supervisor]]` blocks were edited on the host ran them and still reported the
  Server's set as applied. The Server never sent its set again. Now the Client compares the
  blocks with the stored set at start; comments and formatting do not count. On a difference it
  logs a warning naming each Supervisor that `changed`, was `added` or is `gone`, and runs the
  file. It reports no applied set, so the Server's next offer rewrites the blocks. To keep a local
  edit, set `[supervisors] server_manages_set = false`.

### Fixed

- **A failed Client update is not installed again after a restart**
  ([CLT-self-update-one-lifecycle](docs/adr/CLT-self-update-one-lifecycle.md)).
  The Client acknowledged the offer of a failed self-update only until its next restart. After
  any restart the Server offered it again, and the host installed and rolled back once more. Now
  the Client records the offer in `self-update.json` in `state_dir` before it reports the failure.
  Every start acknowledges it, until the Server offers another version or an update commits. The
  retry after a rollback drops it, and a second rollback records it again. **What to
  do:** nothing. The fix lies in the version that reports the failure.
- **A failed Supervisor package is not installed again after a restart**
  ([CLT-supervisor-set-and-log-level](docs/adr/CLT-supervisor-set-and-log-level.md)).
  A Supervisor acknowledged a failed or refused package offer only until the Client restarted.
  After a restart the Server offered it again, and the host downloaded and installed it once more.
  The report after the restart also showed no failure. Now the Supervisor records the offer in
  `package-echo.json` in its directory before it reports the failure. Every start reports the
  package `InstallFailed` with the recorded error and acknowledges the offer. An offer of another
  package set, or a successful install, removes the file. **What to do:** nothing.
- **A Client version offered during a probation waits for it**
  ([CLT-self-update-one-lifecycle](docs/adr/CLT-self-update-one-lifecycle.md)).
  A version on probation waits for its Supervisors after the Server's reply. A second version
  offered in that window was installed at once. Its marker replaced the probation's, so a rollback
  went to the version that never committed. Now the Client holds the second version. Its package
  stays `Installing` with `waiting for the probation of <version>`. Once the running version
  commits, the held one installs after the Server's next reply. A rollback installs nothing that
  was held. When the Server goes back to offering the version on probation, the held one is
  dropped and its artifact deleted. **What to do:** nothing.
- **A Gateway counts every answer of its download route**
  ([CLT-client-measures](docs/adr/CLT-client-measures.md)).
  A cached artifact whose size the Gateway could not read was answered `200` with no length. It
  was counted as `served` in `opamp_fleet.gateway.downloads`. Now it is answered `404` and counted
  as `refused`. Such an artifact, and one the Gateway cannot open, is logged as a warning with the
  host, the path and the error. A `416` for a range past the artifact's end counts as `refused`
  too, and a `206` with the rest of an artifact as `served`. Every answer to an admitted request
  within the host's rate limit now counts once. **What to do:** nothing.
- **A peer whose WebSocket message was too large reads the `1009` close.** The Server, a Gateway
  and a Supervisor Endpoint closed such a connection while most of the message was still unread.
  On Windows that reset the connection, and the peer saw the reset instead of the close. Now each
  ends its side after any close frame it sends. It reads on until the peer closes, for at most one
  second and 4 MiB. **What to do:** nothing.
- **Two Server messages read as one sentence again.** The startup error on a `[telemetry_offer]`
  section and the line `server migrate` prints for an untyped Configuration held a gap of
  many spaces mid-sentence. Now each reads without it. **What to do:** nothing.
- **A Server instance on PostgreSQL holds what it hears of other instances in one place.** It
  queued each notice of another instance's commit while it read the database again. A busy fleet
  and a long read let that queue grow without a bound. Now each notice is merged at once into
  what the next read covers, so it holds at most the fleet. **What to do:** nothing.

### Security

- **A Gateway caps its downstream connections**
  ([CLT-modes-and-gateway-bounds](docs/adr/CLT-modes-and-gateway-bounds.md)).
  The new key `[gateway] max_connections` caps the connections a Gateway holds at once, 10 000 by
  default; `0` fails startup. A connection past the cap completes its handshake and is answered
  `503` with a `Retry-After` drawn from 1 to 30 seconds, then closed. The connections already open
  keep working. Each refusal is logged with the peer's host and counted in
  `opamp_fleet.gateway.refusals` with `refusal.reason` `connection_cap`. A Gateway used to hold as
  many connections as its process could open, so one runaway host behind it could exhaust its
  descriptors. A site larger than 10 000 connections raises the key with the process's limit on open
  files.
- **A Gateway bounds the connections it answers past its cap**
  ([CLT-modes-and-gateway-bounds](docs/adr/CLT-modes-and-gateway-bounds.md)).
  It answers at most 64 of them at once, each from its accept until it closes. One past those 64
  is closed right after its accept, before the handshake, with no answer; it is logged with the
  peer's address and counted under `connection_cap`. An answered connection is served HTTP/1.1
  alone and closed after its one `503`, and a peer that sends the HTTP/2 preface on it is closed
  without an answer. Answered connections used to count nowhere, and one that spoke HTTP/2 could
  stay open.
- **A Gateway disconnects a downstream peer that cannot keep up**
  ([CLT-modes-and-gateway-bounds](docs/adr/CLT-modes-and-gateway-bounds.md)).
  A Gateway used to wait for room when a peer's queue of 64 Server messages was full. Meanwhile it
  read nothing else from that upstream connection, so one slow host stalled every Agent carried on
  it. Now the Gateway ends that peer's connection and drops the message, and the other Agents keep
  receiving. The peer reconnects with its backoff and sends a full status report. Each such end is
  logged with the peer's host and the Agent, and counted in `opamp_fleet.gateway.refusals` with
  `refusal.reason` `slow_reader`. Nothing is configured.
- **The Server and a Gateway end a connection whose peer stops reading what they write**
  ([SEC-tls13-transports-bounded](docs/adr/SEC-tls13-transports-bounded.md)). A peer that
  stopped reading a response or a WebSocket session's messages used to hold its connection for as
  long as it stayed open. That includes a download whose HTTP/2 window stays closed. Now, while
  bytes wait for a peer, it must take 64 KiB of them in each minute of waiting. Time in which
  nothing waits does not count, nor does time a response waits on its own source. Below that the
  listener ends the connection, with every HTTP/2 stream on it, and logs a warning with the peer's
  address. A WebSocket session ends there without a close frame. A link slower than about 1 KiB/s
  cannot take a large download any more. Nothing is configured. A Server's download holds a thread
  only while it reads the next 64 KiB from the store. A member that held downloads open used to
  take every thread of the Server's blocking pool. Password checks, uploads and reads of other
  instances' commits then waited. A revoked or expired certificate's WebSocket session now ends
  even while a send to its peer waits, and the end is recorded as `session.ended`. Such a session
  used to stay open for as long as its connection did. The Server records each connection it ends
  below the floor in the audit record as `write.stalled` with the outcome `cut`. The entry names the
  peer, the plane and the stalled write, and on the Agent plane the host or the certificate. Past
  ten a second from one address, these entries are aggregated like every refusal.
- **Every process of the Client keeps itself out of core dumps**
  ([SEC-client-secrets-kept-close](docs/adr/SEC-client-secrets-kept-close.md)). On Linux the
  service, the second service and every CLI command mark themselves not dumpable at their start,
  so no process of the same account attaches to them or reads their memory. On Linux and macOS the
  soft core limit is zero. A crash of the Client leaves no core file; debug a running Client as
  root. The Managed Processes start with the core limit the Client found, and stay dumpable.
  Nothing is configured on the host.
- **The Client locks its long-lived secrets against swap**
  ([SEC-client-secrets-kept-close](docs/adr/SEC-client-secrets-kept-close.md)).
  The bootstrap identity's private key, `[packages] archive_key` and each Supervisor Endpoint token
  used to lie in pages the kernel was free to write to swap. A swapped page lies beyond the reach of
  the wipe at drop. Now the Client locks their pages with `mlock` on Linux and macOS and
  `VirtualLock` on Windows. At drop it wipes each secret, then unlocks it. A lock over the
  memory-lock limit keeps the secret unlocked, and the Client runs on. It logs one warning per
  process, naming the kind and, on Linux and macOS, `RLIMIT_MEMLOCK`. The key the TLS layer holds
  stays unlocked. Nothing is configured.
- **On Windows the layout root is held for a whole install or self-update**
  ([CLT-installed-service-and-layout](docs/adr/CLT-installed-service-and-layout.md)).
  `service install`, `service config`, `service uninstall` and the self-update opened the layout
  root anew for each step. Between two steps, a process of the service's account could rename the
  root and put a junction in its place. Now each of them holds the root from its first write
  beneath it to its last. Nobody can rename or delete the root meanwhile. A root that cannot be
  held fails the run with `cannot hold the layout root <root>`, before anything is written beneath
  it. Nothing is to be done before the upgrade.
- **The private key a connection presents is wiped from memory when it is dropped**
  ([DEV-shared-communication-libraries](docs/adr/DEV-shared-communication-libraries.md)). The
  key the Client, the Gateway and the Server hand to the OpAMP layer used to sit in a plain buffer.
  The Client keeps that key for as long as it runs. Now the buffer is overwritten when it is freed,
  as the other secrets already were. Nothing is configured.

## [0.8.8] - 2026-11-29

### Added

- **The Client counts restarts, applies, its self-update and its connection**
  ([CLT-client-measures §15](docs/adr/CLT-client-measures.md)). Where the
  Server offers an `own_metrics` destination, five metrics join the process metrics:
  `opamp_fleet.agent.restarts` by cause, `opamp_fleet.apply.duration` by kind and outcome,
  `opamp_fleet.self_update.results`, `opamp_fleet.connection.up` and
  `opamp_fleet.connection.reconnects`. Nothing is configured on the host.
- **The Client installs on Linux in one line, and a release carries a winget manifest**
  ([CLT-install-uninstall-scripts](docs/adr/CLT-install-uninstall-scripts.md)). Each release
  holds `install.sh`, which installs that release's `.deb` or `.rpm` after checking it against
  the SHA-256 written into the script, and with `--endpoint` runs `service install`:
  `curl -fsSL https://github.com/mbrigl/opamp-fleet/releases/latest/download/install.sh | sudo sh`.
  It also holds `OpAMPFleet.Agent.yaml`, `OpAMPFleet.Agent.installer.yaml` and
  `OpAMPFleet.Agent.locale.en-US.yaml`, the winget manifest of its `.msi`. Both are named outside
  the `supervisor_` grammar, so an upload loop over that stem does not take them.
- **A Gateway counts its connections, refusals and download answers, and every download its
  duration and size**
  ([CLT-client-measures](docs/adr/CLT-client-measures.md)).
  Under the same `own_metrics` destination: `opamp_fleet.gateway.connections`,
  `opamp_fleet.gateway.refusals` by reason and `opamp_fleet.gateway.downloads` by result, from a
  Client that runs a Gateway, and `opamp_fleet.package.download.duration` and
  `opamp_fleet.package.download.size` per Agent from every Client.

### Changed

- **The Linux Client and `opamp-fleetctl` need glibc 2.28, not 2.34**
  ([OPS-releases-glibc-floor-installers §1](docs/adr/OPS-releases-glibc-floor-installers.md)).
  They did not start on RHEL 8, Debian 10 or 11, Ubuntu 20.04 or SLES 15 SP4 and later; they
  now run there and on every newer glibc. SLES 15 before SP4 ships glibc 2.26 and stays out, and
  so does a Linux without glibc, such as Alpine. The
  file names do not change, and a host that self-updates moves to this build like to any other
  version. The Server and its image stay as they were.
- **A self-update waits while a Supervisor installs**
  ([CLT-self-update-one-lifecycle](docs/adr/CLT-self-update-one-lifecycle.md)). A
  self-update verified while a Supervisor of the same Client installs a package used to restart
  the Client at once and cut that install short. It now waits, its status naming the Supervisor,
  and installs after the last install has ended. A Supervisor's package that arrives after the
  self-update is staged is installed by the new version.
- **A supervised process's output is logged by the Client, whoever started the process**
  ([CLT-client-measures §29](docs/adr/CLT-client-measures.md)). A program
  the Client started itself wrote to the Client's stderr raw. Every line it writes is now an event
  of the Client's log under its Supervisor's name, as for a program behind a process account, and
  reaches an `own_logs` destination with the rest of the log. A log pipeline that parsed those raw
  lines out of the journal now finds them in the field `line` of the Client's `output` events.

### Fixed

- **A self-update that is rolled back is not installed again**
  ([CLT-self-update-one-lifecycle §36](docs/adr/CLT-self-update-one-lifecycle.md)). A new Client
  version that did not stay up was rolled back and reported `InstallFailed`, but the version the
  host went back to then took the same offer again, installed it again, and rolled back again: the
  host stayed in that loop until the Package left its ring. The version that reports the failure
  now acknowledges the offer, and the Server offers it no more. **What to do:** nothing. The fix
  lies in the version that reports the failure, so it holds for a host that runs 0.8.8 or later
  when the update arrives; a host on an older release still loops until the Package leaves its
  ring.
- **A new Client version that fails early in its start is rolled back**
  ([CLT-self-update-one-lifecycle §27](docs/adr/CLT-self-update-one-lifecycle.md)). A version that
  failed after reading its configuration but before it resolved the update marker, for example on
  the process account's group, a certificate swap to complete, or the client certificate, ended
  without counting the attempt. The service manager restarted it for ever, and the host never went
  back to the previous version. Such a failure now counts as a failed attempt. **What to do:**
  nothing. The fix lies in the new version, so it holds for an update to 0.8.8 or later.
- **A Client that cannot read its identity no longer becomes a new Agent**
  ([CLT-service-accounts-sysusers-network](docs/adr/CLT-service-accounts-sysusers-network.md)). Any
  failure
  to read `instance-uid`, such as a denied access or an I/O error, made the Client write a fresh
  identity, and the Server then listed the host twice. So did a file that held no identity. Only a
  missing file, or a link at its name, now makes a fresh identity. Any other failure stops the
  start and names the file. **What to do:** if a Client refuses to start on `instance-uid`, find
  what holds or damaged the file: its access, the disk, or on Windows a scanner or backup tool that
  keeps it open. Restore the file from a backup to keep the host's Agent. Remove it only to make
  the host a new Agent.
- **A changed own-telemetry offer takes effect without a restart**
  ([CLT-client-measures §41](docs/adr/CLT-client-measures.md)). The Client
  rebuilt its exporters only when an offered endpoint changed. A rotated header in
  `[telemetry_offer.headers]` or a new offered certificate on the same endpoint waited for the next
  restart, and the destination refused the old credentials in the meantime. Any change to an
  offered destination now rebuilds the exporters. Like a moved endpoint, the rebuild starts the
  Client's cumulative metrics again from zero. **What to do:** nothing.
- **The archive key no longer shows in the configuration's debug form**
  ([SEC-client-secrets-kept-close](docs/adr/SEC-client-secrets-kept-close.md)).
  `[packages] archive_key` appeared in plain text wherever the configuration was formatted for
  debugging. No log line of the
  Client did that. **What to do:** nothing.

## [0.8.7] - 2026-11-25

### Added

- **An instance opens the planes `planes` names**
  ([SRV-instances-share-one-database §22–§26](docs/adr/SRV-instances-share-one-database.md),
  [SEC-tls13-transports-bounded §20](docs/adr/SEC-tls13-transports-bounded.md)).
  The new key `planes` in `server.toml`, `["agent", "operator"]` by default, lets an instance on
  PostgreSQL with its blobs in S3 and no CA key in a file open the Agent plane or the Operator
  plane alone. Such an instance binds, serves and drains that plane's listener alone, and builds
  nothing of the other plane. It still takes its lease, keeps its audit chain and runs every task
  of the database. It checks the whole configuration as an instance of both planes does. An empty
  `planes`, an unknown or repeated name, or one plane on an instance that must be alone fails
  startup, naming the key. The startup log names the planes an instance opens. Each lease records
  its planes, in a column `planes` that the Server adds to `leases` at startup, and an instance
  warns while no live lease serves a plane. An instance of the Operator plane alone has nothing
  listening on `4320`: probe it on `4321`
  ([OPS-releases-glibc-floor-installers §17](docs/adr/OPS-releases-glibc-floor-installers.md)).
  **What to do:**
  nothing; without `planes` every instance opens both planes as before. Set `planes` only once
  every instance of the fleet runs this release, since an older one refuses the key.

### Security

- **`opamp-fleetctl package fetch` reads every download within a ceiling** (specification Q-2).
  It read a checksum file and an answer of GitHub's API whole, and streamed an artifact to disk,
  however large. It now refuses an artifact over 1 GiB, a checksum file over 64 KiB, and an answer
  of GitHub's API over 16 MiB. A download that states a larger size is refused before its body is
  read. One that does not is refused as soon as it passes the ceiling, and a partial artifact is
  removed. **What to do:** nothing; every artifact published today is far below its ceiling.
- **`url` 2.5.9 (RUSTSEC-2026-0592).** `Url::origin()` of 2.5.8 overflows the stack on nested
  `blob:` URLs. The project's own code calls it in one place, in the Client, to name two origins in
  a refusal: a download's URL, which has just passed the transport check (`https://` or `wss://`,
  plaintext only to the loopback address), and the Client's own Server URL, which the same check
  passed when the configuration loaded. No `blob:` URL reaches it. **What to do:** nothing.

## [0.8.6] - 2026-11-19

### Fixed

- **A Configuration fits an Agent by the type the list shows**
  ([CLT-client-measures §1](docs/adr/CLT-client-measures.md),
  [SRV-deployments-and-pinned-rollouts §4](docs/adr/SRV-deployments-and-pinned-rollouts.md)).
  A Configuration fitted an Agent whose `service.name` was reported only among its
  non-identifying attributes, while the list showed that Agent with no type, the `service_name`
  filter missed it, and no Package reached it. A Configuration now reads the type where the other
  paths do, in the identifying attributes alone. An Agent that reports `service.name`,
  `service.version` or `service.instance.name` twice is now listed and shown by the first value,
  as a Package is offered by it, not the last; one of these keys with a value that is no string,
  a number or a list, is now shown empty rather than as its text. **What to do:** a
  foreign Agent that reports `service.name` only as non-identifying receives no Configuration
  after the upgrade; report it as identifying, as the OpAMP specification asks.

### Removed

- **The contract pair is dropped**
  ([SRV-state-stores-contract-pair §22](docs/adr/SRV-state-stores-contract-pair.md)).
  On PostgreSQL, migration 20 drops the Deployments' `packages` and `configurations` columns and
  the Hosts' `instance_uids` arrays, which no statement of 0.8.5 names. Each `ALTER TABLE` takes an
  `ACCESS EXCLUSIVE` lock on `deployments` and `hosts` for the moment it changes the catalogue and
  rewrites no row. The migration names 0.8.5 as the oldest Server, so an instance of 0.8.6 refuses
  to start beside a live lease of 0.8.4 or older, naming both releases. **What to do:** update from
  0.8.5 by a rolling update, at a quiet moment; from an older release, scale its instances to zero
  first.

## [0.8.5] - 2026-11-19

### Fixed

- **The Hosts view shows an Agent's names as the list does**
  ([CLT-client-measures §1 and §2](docs/adr/CLT-client-measures.md)).
  The Hosts view looked up an Agent's `service.name` and
  `service.instance.name` in both attribute sets, the list only in the one each belongs to: the
  service name in the identifying attributes, the instance name in the non-identifying ones. An
  Agent that reported either in the other set showed a name in the Hosts view and none in the
  list. Both now show the list's. **What to do:** nothing; a foreign Agent that reports
  `service.instance.name` as identifying shows no instance name in the Hosts view either.

### Changed

- **A delete counts what pins it by index**
  ([SRV-state-stores-contract-pair §22](docs/adr/SRV-state-stores-contract-pair.md)).
  On PostgreSQL, every delete of a Package, a Deployment or a Configuration counts,
  under the row lock of what it deletes, the Agents that pin it, or for a Configuration their
  assignments, and the count read the whole table. Migration 18 adds an index for each of the three
  counts; it names 0.8.0 as the oldest Server, so the instances of 0.8.4 serve beside it. **What
  to do:** start the first instance of 0.8.5 while no rollout runs. It builds the indexes at
  startup and waits for the lock on the Agents at most 5 seconds; a rollout of 0.8.4 that holds
  them longer fails that start, and a second start succeeds once the rollout is done. The build
  holds the Agents' writes while it lasts, under a second at 100 000 Agents.
- **Each WebSocket reads into a 4 KiB buffer**
  ([SEC-tls13-transports-bounded §3](docs/adr/SEC-tls13-transports-bounded.md)).
  The Server's Agent-plane endpoint, the Client's upstream connection and the Gateway's pool held a
  read buffer of 128 KiB for every WebSocket, `tungstenite`'s default, allocated when the connection
  opened and kept while nothing arrived. They now hold 4 KiB, enough for an Agent's routine
  messages; a larger message still arrives whole, read 4 KiB at a time. The message size limit is
  unchanged. What this saves an instance's memory was not measured. **What to do:** nothing.
- **A presence batch is written in pieces of 1 000 Agents**
  ([SRV-fleet-record-agents-hosts §4](docs/adr/SRV-fleet-record-agents-hosts.md)). On PostgreSQL, an
  instance wrote the presence of every Agent it holds in one statement, and each database
  connection kept its buffers at the size of the largest batch it had written: up to about 4.5 KiB
  for each Agent of the most the instance had held at once, at the default `pool_size`. The batch
  is now written in pieces of 1 000 Agents, still in one transaction and in the order of
  `instance_uid`, so the buffers no longer follow the Agents an instance holds. What that saves an
  instance's memory was not measured. **What to do:** nothing.
- **The contract pair has defaults, and the Server names it no more**
  ([SRV-state-stores-contract-pair §22](docs/adr/SRV-state-stores-contract-pair.md)).
  On PostgreSQL, migration 19 gives the Deployments' `packages` and `configurations`
  columns and the Hosts' `instance_uids` arrays a default, which changes no stored row, and no
  statement 0.8.5 runs while serving names them: a Host's array no longer loses an Agent that is
  released, nor is it emptied on a Gateway's mark. The migration names 0.8.4 as the oldest Server,
  so an instance of 0.8.5 refuses to start beside a live lease of 0.8.3 or older, naming both
  releases. The release after 0.8.5 drops the three columns. **What to do:** update from 0.8.4 by
  a rolling update; from an older release, scale its instances to zero first. Start the first
  instance of 0.8.5 at a quiet moment: its `ALTER TABLE`s take an `ACCESS EXCLUSIVE` lock on
  `deployments` and `hosts` for the moment they change the catalogue, and every read and write of
  a Deployment or a Host waits for it. They wait for the lock at most 5 seconds, as migration 18
  does; a start that a longer transaction of 0.8.4 fails succeeds once started again.

## [0.8.4] - 2026-11-18

### Fixed

- **A peer that sends no request is hung up on after 30 seconds**
  ([SEC-tls13-transports-bounded §21](docs/adr/SEC-tls13-transports-bounded.md)).
  On both planes of the Server, a Client's Gateway and a Supervisor Endpoint, a peer that completed
  the TCP connection, or the TLS handshake, and then sent no request held its place under the
  connection cap until it closed or the listener stopped; enough such peers filled the cap, and
  every new connection was refused. The 30 seconds a peer has for its request headers now also bound
  the time to its first request, counted from the connection, or from the end of the TLS handshake
  on a TLS listener. **What to do:** nothing.
- **`libz-sys` 1.1.33 (RUSTSEC-2026-0544).** The heap buffer overflow lies in a crate only the
  build script of `fleet-core` links, through `git2`, to stamp the version with git's provenance;
  no shipped binary contains it. `chrono` and `humantime`, flagged as unmaintained on the same day
  (RUSTSEC-2026-0543, RUSTSEC-2026-0542), come only through `object_store`, which has no release
  without them, and are recorded as reviewed in `deny.toml`. **What to do:** nothing.

## [0.8.3] - 2026-11-15

### Added

- **The Server warns about a token key that could leave the token, and about a PKCS#11 module
  others may replace.** At startup it names a key loaded by its label that is not sensitive, is
  extractable, or was extractable once, and a `[pkcs11] module`, or a directory above it, that its
  group or others may write. Keys made by `opamp-fleetctl pki token-init` raise neither. **What to
  do:** nothing, unless the log shows the warning; then replace the key, or tighten the modes.
- **`opamp-fleetctl package fetch --repack <n>` numbers a later repack of one version**
  ([OPS-operator-program-fleetctl §28](docs/adr/OPS-operator-program-fleetctl.md)),
  for an agent whose artifact the tool repacks; an agent the tool uploads as upstream
  publishes it refuses a number above 1. The second repack of `2.14.3` is
  uploaded as Package `2.14.4-0.r.2`, above every earlier repack and below the next release, and
  `r.10` orders above `r.9`. `--repack 1`, the default, is the version itself.
  **What to do:** nothing.

- **An artifact document per wrapped agent**, under [`docs/artifacts/`](docs/artifacts/README.md):
  what the artifact is, per platform — source, assets, integrity, repack, the delivered tree, and
  what the Client derives from it. Each is pinned by two tests, one on the packing side and one in
  the kind, so an upstream release that moves a path turns a test red instead of a rollout.
  **What to do:** nothing.

### Changed

- **The 7z reader takes up `sevenz-rust2` 0.25.** It bounds each decoded entry by its declared
  size, rejects an entry that ends short of it and checks the block's CRC where 0.24 skipped it, so
  a malformed `.7z` artifact is refused rather than unpacked short. **What to do:** nothing.
- **An instance on PostgreSQL takes up the Agents a notice names in one read**
  ([SRV-instances-share-one-database §8 and §9](docs/adr/SRV-instances-share-one-database.md)).
  When another instance changes the records of Agents this instance holds, it
  read them one database round trip per Agent before it took them up; a rollout over many Agents
  cost as many round trips. It now reads them in one, then reads again under its lock only those
  that changed meanwhile.
  **What to do:** nothing.

- **A Supervisor reports the version of the Package it installed, and the Server holds the next
  Package against it**
  ([SRV-deployments-and-pinned-rollouts §14](docs/adr/SRV-deployments-and-pinned-rollouts.md) and
  25). A Supervisor-backed Agent reports `supervisor.package.version` once its Supervisor has
  installed a Package, and the Server's candidate, reach count, fleet view and rollout act compare
  a Package with it, falling back to `service.version` where it is not reported. A host that
  installed a repack, whose program reports the upstream version, is no longer a candidate for the
  same Package on every press, and a program numbered below its Package can no longer be moved
  backwards once its Supervisor installed one.
  **What to do:** nothing.

- **A single-file package installs one regular file, never a directory, and an archive holding
  its program twice is refused**
  ([PKG-signed-packages-and-delivery §55](docs/adr/PKG-signed-packages-and-delivery.md)).
  The Client took the first entry whose file name was the program's, so an archive
  that also held a directory or another file of that name installed whichever came first. It now
  takes only a regular file, never a directory, a link or a 7z anti-item, and refuses an archive in
  which the program matches more than once, naming every place it found it, as `InstallFailed`. A
  kind may name where its archive holds the program, matched by trailing path components as
  `program_path` is. A `.tar.gz` is read to its end to find a second match, and what is read past
  the program counts toward the 2 GiB the Client unpacks at most.
  **What to do:** nothing, unless a package of yours holds its program twice: repack it to hold it
  once.

- **Every repack `opamp-fleetctl package fetch` makes stores normalized modes**
  ([OPS-operator-program-fleetctl §27](docs/adr/OPS-operator-program-fleetctl.md)):
  `0o755` for directories and executables and `0o644` for every other file, so no group
  or world write bit and no setuid bit upstream set reaches the signed artifact.
  **What to do:** nothing.

- **Breaking: the Client refuses an `[attributes]` key in the `supervisor.` namespace**
  ([CLT-client-measures §10](docs/adr/CLT-client-measures.md)).
  The namespace is
  the Supervisor's own statement. A `supervisor.kind.*` entry made every Agent of the host look
  like a Client's own Agent to the Server. A `supervisor.package.version` entry chose the version
  the next Package is held against: on a Supervisor's Agent until its first install, and on the
  Client's own Agent, which reports none of its own, for as long as the entry stood, so its
  self-update Packages were held against it. Startup now fails with a message naming the key,
  whether the file quotes it (`"supervisor.kind.x"`), writes it dotted (`supervisor.kind.x`), or
  puts it under `[attributes.supervisor]`. **What to do:** remove every such entry from
  `supervisor.toml` before upgrading, or the Client does not start.

- **The Server refuses a label in the `supervisor.` namespace**
  ([SRV-fleet-record-agents-hosts §20](docs/adr/SRV-fleet-record-agents-hosts.md)).
  `PUT /api/v1/agents/{uid}/labels`, which the UI's label editor uses, answers `400` naming the
  key, as it does for `fleet.`: a Selector would otherwise match such a label as if a Supervisor
  had stated it. A label already stored in that namespace is ignored: no Selector and no package
  match reads it, nothing inherits it, and the fleet row lists it in `ignored_labels`. The next
  label set put without it, as the UI's label editor puts one, removes it. **What to do:**
  nothing.

- **A tree package may keep the absolute links its Supervisor's kind names, and no other link**
  ([PKG-signed-packages-and-delivery §57](docs/adr/PKG-signed-packages-and-delivery.md),
  [OPS-operator-program-fleetctl §27](docs/adr/OPS-operator-program-fleetctl.md)).
  A kind may name a link by its exact path in the tree and its exact absolute target;
  `opamp-fleetctl package fetch` packs it as that link, and the Client creates it when it unpacks
  a `.tar.gz` tree for that kind. Every other link still fails the repack, and still refuses the
  archive on the Client, which now names the link and its target. No kind of the core names one.
  **What to do:** nothing.

- **A Server with `[blobs] store = "s3"` refuses to start with `max_package_size_bytes` above
  5 GiB**
  ([SRV-state-stores-contract-pair](docs/adr/SRV-state-stores-contract-pair.md)).
  An upload is placed in the bucket with one copy, and S3 copies at most 5 GiB (5368709120 bytes)
  at once, so a larger bound named an artifact the Server could not place. The refusal names the
  key and the bound.
  **What to do:** before the upgrade, lower `max_package_size_bytes` to at most 5368709120 where
  the blobs are on S3.

### Fixed

- **The fleet search finds an Agent under the platform its package is offered for**
  ([API-lists-paged-by-cursor §6](docs/adr/API-lists-paged-by-cursor.md),
  [PKG-signed-packages-and-delivery §6 and §14](docs/adr/PKG-signed-packages-and-delivery.md)). The
  search text held `os.type` and `host.arch` as reported, and only from the non-identifying
  attributes. An Agent that reports `linux` and `x86_64` is now found by `linux-amd64`, and an
  Agent that reports its platform only among its identifying attributes by its platform too. A
  search for `linux-x86_64` no longer finds it; `x86_64` still does. The OS column of the Agents
  tab shows the same platform, so what a row shows is what finds it, and an Agent that reports
  its platform only among its identifying attributes no longer shows "no platform reported".
  `GET /api/v1/agents` names it in the new field `platform`, empty when the Agent reports none.
  On PostgreSQL, an Agent's search text takes the new platform with the next write of its record.
  **What to do:** nothing.

- **`opamp-fleetctl package fetch` names a platform as the Server does**
  ([PKG-signed-packages-and-delivery §6](docs/adr/PKG-signed-packages-and-delivery.md)). The tool
  kept a platform table of its own: it passed over an asset named `osx`, `win64` or `x64`, and every
  platform it had no name for, such as `linux/s390x`. It now folds an asset's platform through the
  table the Server stores an entry under, and offers a platform the table does not know under its
  own name. `--platform macos/x86_64` now picks the artifact listed as `darwin/amd64`. A 32-bit
  ARM build is spelled `arm32`, the semantic conventions' `host.arch` value, on both sides: a
  Collector's `linux_armv7` asset is listed as `linux/arm32` and offered to an Agent that reports
  `arm`, and a Client on 32-bit ARM reports `arm32`
  ([PKG-signed-packages-and-delivery §6](docs/adr/PKG-signed-packages-and-delivery.md)).
  `armv6` keeps its own name. **What to do:** nothing, unless a Package holds an entry
  uploaded as `linux/arm` or `linux/armv7`. Such an entry is served as `linux/arm32`, but it can
  no longer be removed or signed on its own, and of two such entries in one Package only one is
  served. The Server names each at startup; delete that Package and upload it again, and its
  entries are stored under `arm32`. A release with such assets now lists them in the platform
  menu.

- **An Agent inherits the labels of a Client Agent that another instance binds or takes at once**
  ([SRV-instances-share-one-database §8 and §9](docs/adr/SRV-instances-share-one-database.md)).
  On PostgreSQL, an instance that placed an Agent before another instance bound
  the Client Agent of its Host, or before the Client Agent first arrived behind the same Gateway on
  another instance, held the Agent without the Client Agent's labels in its memory until the group
  was placed again for another reason. The notice of a binding now places that Host's group again,
  and a new notice that a Client Agent arrived behind a Gateway, sent after its commit, places that
  Gateway's groups again. The fleet view, the reach counts and what a rollout releases read the
  database and were not affected. An instance of 0.8.2 or earlier beside this release reads
  everything again at each such arrival, as for any notice it does not know.
  **What to do:** nothing.
- **A Host's bound of 256 Agents holds across instances**
  ([SRV-instances-share-one-database](docs/adr/SRV-instances-share-one-database.md)).
  Two instances binding new Agents of one Host at once could pass it; the binding's own
  transaction now counts it.
  **What to do:** nothing.
- **A restart requested through one instance while another delivers one is sent**
  ([SRV-instances-share-one-database](docs/adr/SRV-instances-share-one-database.md)).
  A request that landed between the delivery's clear and its end stayed queued in the database
  until a later take-up; the carrying instance now holds it when its announcement arrives, and
  when it takes up every Agent after a missed notification.
  **What to do:** nothing.
- **The blob and prune locks are let go when their holder ends**
  ([SRV-instances-share-one-database](docs/adr/SRV-instances-share-one-database.md)).
  A dropped blob hold, or a prune round cut off by its bound, kept its lock until its database
  session ended.
  **What to do:** nothing.
- **A deletion on a shared store is decided by the database, not by an instance's pin cache**
  ([SRV-instances-share-one-database](docs/adr/SRV-instances-share-one-database.md)).
  A Configuration, a Deployment or a Package an instance's stale cache held pinned was refused
  although no assignment pinned it any more.
  **What to do:** nothing.
- **A Package refusal on PostgreSQL keeps its status**
  ([PKG-signed-packages-and-delivery](docs/adr/PKG-signed-packages-and-delivery.md)).
  The REST API answers a missing, conflicting or invalid Package by its kind (`404`, `409`,
  `400`), where on PostgreSQL it could answer by the wording of the message.
  **What to do:** nothing.
- **A plain-HTTP Client told to wait zero backs off**
  ([CLT-modes-and-gateway-bounds](docs/adr/CLT-modes-and-gateway-bounds.md)).
  After `Unavailable`, `503` or `429` it waits the named wait or its next backoff step, whichever
  is longer, where a wait of zero had it ask again at once.
  **What to do:** nothing.
- **A Client reconnecting on verified connection settings waits up to 1.5 s for the Server's
  close**
  ([CLT-modes-and-gateway-bounds](docs/adr/CLT-modes-and-gateway-bounds.md)).
  So the Server ends the connection the Client leaves before the new one arrives, and an Agent
  without a host is not re-keyed by its own reconnect.
  **What to do:** nothing.
- **A configuration offered twice restarts its Managed Process once**
  ([CLT-supervisor-set-and-log-level §15](docs/adr/CLT-supervisor-set-and-log-level.md)).
  A heartbeat that left the Client before the Server's push of a rollout arrived still
  named the old hash, the Server answered it with the offer again, and the Client applied both:
  the Managed Process restarted once more after reporting `APPLIED`, and the Client's own Agent
  applied its Supervisor set twice. An offer of the hash an Agent is applying or has applied is now
  answered with the status it holds, and nothing is stored or restarted; a hash whose apply
  `FAILED` is applied again when offered again. A restart on purpose stays the `Restart` command.
  **What to do:** nothing; a rollout restarts each Managed Process once.

## [0.8.2] - 2026-11-08

### Added

- **The CA keys and the audit key may live on a PKCS#11 token, and instances that reach it serve
  side by side**
  ([SEC-admission-bootstrap-ca-optional](docs/adr/SEC-admission-bootstrap-ca-optional.md),
  [SEC-admission-bootstrap-ca-optional §8 and §17](docs/adr/SEC-admission-bootstrap-ca-optional.md)).
  `[pkcs11]` names the token by `module`, `token_label` and `pin_file`, and `[client_ca] key_label`,
  `[enrolment] bootstrap_ca_key_label` and `[audit] key_label` name its keys in place of the key
  files; a key is named by a file or a label, never both. The token signs and the Server builds
  every certificate, so no CA key is on the Server's disk, its backups or its database dumps. Every
  signature with a key on the token holds its place in the audit record first and writes
  `pkcs11.signed` with `key_label`, `issuer`, `serial` and `use_case`; the token signs nothing the
  record cannot take. SoftHSM2 is the token the Server is built and tested against: it serves the
  instances of one host, and a Server on it warns at every start and writes `pkcs11.software_token`.
  Instances on several hosts need a network HSM, which is a change of `module` alone. A PIN file
  others may read or its group may write, a module that does not load, a token no slot carries, a
  PIN the token refuses, a label it does not hold, and a label without `[pkcs11]` each stop the
  Server at startup, naming it. The image carries no module.
  - **Side by side.** A key on the token is no file, so an instance whose CA keys are named by
    their labels need not be alone: instances that name the same labels on a token each of them
    reaches serve at once, where a CA key in a file still means a standby
    ([the manual](docs/manual/server.md#from-a-standby-to-side-by-side)).
  - **One audit key.** Every instance on one database names the same `[audit] key_label`, or none.
    Each lease records it (migration 16), and an instance whose label differs from that of a live
    lease, a label against none included, refuses its start naming the key; one that finds a
    differing label when it takes a new lease after a lapse stops.
  - **Moving a fleet to the token.** A key in a file does not move onto a token without a copy
    left outside it, so the move makes a new client CA and bootstrap CA on the token, and every
    host moves to the new client CA at its ordinary renewal, with both client CAs in
    `[tls] client_ca_file` meanwhile
    ([the manual](docs/manual/server.md#moving-the-ca-keys-to-the-token)).

  The schema gains migrations 16 and 17, which name 0.8.0 as the oldest Server that serves on it.
  **What to do:**
  - **From 0.8.1 with several instances:** replace the instances one at a time, as
    [A rolling update](docs/manual/server.md#a-rolling-update) says, without `[audit] key_label`.
    The first instance of this release builds an index over the audit record's table while it
    migrates, and the record's writes wait for it; start it at a quiet moment. Every instance
    without `[audit] key_label` now warns at its start that the heads of the audit record are not
    signed.
  - **From 0.8.1 with one Server:** stop it and start this release. Nothing else.
  - **To sign with the token afterwards:** read
    [CA keys on a PKCS#11 token](docs/manual/server.md#ca-keys-on-a-pkcs11-token). An instance with
    `[audit] key_label` refuses to start beside a live lease that names none, as every lease of
    0.8.0 and 0.8.1 does: stop every instance, then start them all naming the same label. With the
    label, allow the database's `max_connections` one more connection for each instance, for the
    lock of the instance that signs. Once checkpoints are written, run no 0.8.x Server on the
    database again: see *The heads of the audit chains are signed* below.
  - **From 0.8.0 or earlier:** do what the *What to do* of 0.8.1 below says as well.

- **The heads of the audit chains are signed, and `server audit-verify` checks them**
  ([SEC-audit-records-chained](docs/adr/SEC-audit-records-chained.md)).
  With `[audit] key_label`, the Server signs with the audit key on the token, at its start, about
  once a minute while a chain grew, and at an orderly shutdown, a checkpoint naming the head of
  every chain: the entry `audit.checkpoint`, on the files and on PostgreSQL alike. A token that
  refuses to sign, or does not sign within 2 seconds, leaves `audit.checkpoint_failed`, and
  decisions go on. On PostgreSQL one instance signs at a time, through a lock on a database
  session of its own; migration 17 holds the checkpoints in order. A rotation or prune that removes
  checkpoints names the last one, and a prune removes no checkpoint while an older one is held in
  a chain it does not prune, so entries around newer checkpoints may outlive `retain_days` by up
  to a day for each change of the signer since the oldest checkpoint left.
  `server pki status` prints the audit key's label, its SHA-256 and its public half as PEM.
  `server audit-verify` takes `--audit-key <PEM file>` and `--since <file>`, on the files and with
  `--config`: it checks every checkpoint's signature and order, every head a checkpoint names, and
  that nothing was written more than three minutes past the newest checkpoint unexcused, honours a
  rotation or prune only once a checkpoint covers it, and prints the newest checkpoint after
  `checkpoint: ` for the next `--since`. A record without any checkpoint fails. Without
  `--audit-key` it says that it checked no signature. Without `[audit] key_label` no checkpoint is
  written ([the manual](docs/manual/server.md#signed-checkpoints-of-the-chain-heads)).
  **What to do:** with an audit key, keep the PEM `pki status` prints and the checkpoint line
  `audit-verify` prints where the Server cannot rewrite them, and verify against them. Do not run
  a Server of 0.8.x on a database whose record holds checkpoints. An instance that signs refuses
  to start beside one, but nothing stops a 0.8.x instance starting beside signers or after a
  downgrade: its prunes neither hold back from checkpoints nor name those they remove, so
  `audit-verify --audit-key` fails until a prune by a current Server removes a later checkpoint
  and names it, and a closed chain whose naming checkpoint it pruned is named by no checkpoint
  again.

- **The audit record may be exported as OTLP log records**
  ([SEC-audit-records-chained §15](docs/adr/SEC-audit-records-chained.md)).
  `[audit.export]` with `endpoint`, the full OTLP/HTTP URL with its path, and an
  optional `ca_file` sends every entry, once the store has written it, to a receiver of your own,
  such as an OpenTelemetry Collector that forwards it to write-once storage. Each record's body is
  the line as the store holds it, with `seq`, `time` and `prev`; its attribute `audit.event` names
  the event.
  The connection is TLS 1.3, `http://` only to `127.0.0.1` or `::1`; it follows no redirect, takes
  no proxy, presents no credential, and takes no setting from an `OTEL_*` variable. A receiver that
  is down never holds up a decision: up to 2048 entries wait, a batch is sent again until taken,
  and an entry that finds the queue full is dropped and counted as `audit.export_dropped` with
  `count`, about once a minute and at shutdown. Off by default: without the section the Server
  opens no such connection ([the manual](docs/manual/server.md#exporting-the-record)).
  **What to do:** nothing; to keep a copy the Server cannot rewrite, name a receiver.

- **`opamp-fleetctl pki token-init` makes the CA keys and the audit key on the token**
  ([OPS-operator-program-fleetctl §6, §8, §12 and §16](docs/adr/OPS-operator-program-fleetctl.md)).
  Run on the Server host with `--pkcs11-module`, `--token-label`, `--pin-file` and `--out`, it makes
  the client CA's, the bootstrap CA's and the audit key on the token, labelled `client-ca`,
  `bootstrap-ca` and `audit`, none of them extractable, refuses a label the token holds already,
  signs both CA certificates through the token, and writes `client-ca.pem`, `bootstrap-ca.pem` and
  `token.toml.fragment`, no key file. One that fails partway destroys the keys it made again and
  says so, or names the labels it could not destroy, so a rerun on the same token works.
  `pki init --ca-keys-on-token` makes neither the client CA nor the bootstrap CA and leaves both to
  it. `pki bootstrap-ca --pkcs11-module` makes the new bootstrap CA's key on the token under a new
  label, which it prints for `bootstrap_ca_key_label`, and writes `bootstrap-ca.pem` alone, with
  the same cleanup ([the manual](docs/manual/tools.md#pki)).
  **What to do:** nothing.

### Changed

- **A renewal proof may come from any client CA in `[tls] client_ca_file`, and from a client leaf
  alone**
  ([SEC-admission-bootstrap-ca-optional §40](docs/adr/SEC-admission-bootstrap-ca-optional.md)).
  A renewal was accepted only from a certificate the client CA of `[client_ca]` signed.
  It is now accepted from a certificate any CA of `client_ca_file` issued directly, named as its
  issuer and signed with its key, so a host renews across a move to new CA keys; a certificate
  that is no client-authentication leaf, a server-only leaf or a CA certificate among them, is
  refused as a proof.
  **What to do:** nothing; while an old CA is in `client_ca_file`, the hosts it signed renew to
  the current client CA.

## [0.8.1] - 2026-11-07

### Added

- **Several Server instances serve the fleet on when one of them is lost**
  ([SRV-instances-share-one-database](docs/adr/SRV-instances-share-one-database.md),
  [SEC-tls13-transports-bounded](docs/adr/SEC-tls13-transports-bounded.md),
  G-20 in [the specification](docs/SPECIFICATION.md)). Two or more instances on one PostgreSQL
  database and one bucket, with no CA key in a file, serve a fleet of up to about 100 000 Agents:
  - **An instance lost.** Every Agent it carried is connected to another instance within
    `lease_secs` and two heartbeat intervals, 90 seconds at the defaults, each after the delay it
    drew. An instance that froze, lost its power or was cut off counts as lost: an Agent leaves a
    Server from which nothing has arrived for one heartbeat interval.
  - **A revocation** committed on any instance ends the sessions it concerns on every instance
    within `lease_renew_secs`, 10 seconds at the defaults.
  - **A rolling update.** Instances of 0.8.0 serve on beside those of this release, so the
    instances are replaced one at a time while the others serve the fleet.
  - **The lists that grow with the fleet** page and filter on the Server, and each Agent names the
    instance that carries it.
  - **A rejected key stays refused** on every instance, beyond the window it was rejected in.
  - **The fleet at scale.** A report no longer waits behind other Agents' calls to the database,
    new Agents are no longer committed one at a time, and an instance's memory levels off.

  Two tests in `crates/fleet-server/tests/g20.rs` decide G-20, and both passed on three instances
  on one host with 8 CPUs. In the failover, 10 000 simulated hosts and a Gateway of ten connections
  carrying ten Agents each connect, and one instance is killed, in another run frozen: every Agent
  it carried was connected to another instance within the bound, at about 435 new Agents a second.
  In the load test, three instances carry 100 000 Agents, ten on each connection, for ten minutes,
  with no presence batch written late and no notification left unread. `scripts/check-g20.sh` runs
  both on a machine with 8 CPUs and 8 GiB of memory, as does the *G-20* workflow on demand, which
  has not yet run on a hosted runner
  ([the manual](docs/manual/server.md#a-third-instance)).

  The bounds of this release:
  - **G-20 holds while the database and the bucket are served on.** Making them redundant is the
    operator's, as [the manual](docs/manual/server.md#the-database-and-the-bucket) says.
  - **A CA key in a file means a standby**, as in 0.8.0
    ([the manual](docs/manual/server.md#a-ca-key-in-a-file-means-a-standby)).
  - **Two cases inherit labels in an instance's memory only once their group is placed again**:
    a Client Agent bound to its Host just before another instance first places a fellow Agent of
    that Host, and a Client Agent that arrives behind a Gateway after another instance placed a
    fellow Agent behind it. Both are placed again at once since 0.8.3.
  - **Beside 0.8.0** four things differ until its last instance stops: `max_agents` may be passed
    by records the two releases create at the same moment, a creation of the same new Agent by
    both may end one of them as a deadlock, answered `Unavailable`, and an instance of 0.8.0
    decides a Gateway's mark from its own copy and reads no rejected key.
  - **A virtual machine paused by its hypervisor** serves on until its next renewal finds its
    lease lapsed.

  The schema gains migrations 11 to 15, which name 0.8.0 as the oldest Server that serves on it.
  **What to do:**
  - **From 0.8.0 with several instances:** read the *What to do* of each entry below and back the
    database up. Give the database role PostgreSQL's `CREATE` right on its schema, and allow the
    database's `max_connections` for `[database] pool_size` connections of each instance, 16 by
    default where it was 8. Then replace the instances one at a time, as
    [A rolling update](docs/manual/server.md#a-rolling-update) says, at a quiet moment: the first
    instance of this release builds three indexes over the Agents' table while it migrates, and
    every write of an Agent's record waits for it. Until the last instance of 0.8.0 has stopped,
    approve enrolment requests and make Gateway marks through instances of this release.
  - **From 0.8.0 with one Server:** on PostgreSQL, give the database role the `CREATE` right on its
    schema, then stop the Server and start this release at a quiet moment. On files, nothing.
  - **From 0.7.1 or earlier:** stop every Server first, since an instance of this release starts
    only once no Server holds the database alone, and do what the *What to do* of each entry of
    0.8.0 below says as well.

- **The lists that grow with the fleet page, filter on the Server, and name the holder**
  ([API-lists-paged-by-cursor](docs/adr/API-lists-paged-by-cursor.md)).
  `GET /api/v1/agents`, `/hosts`, `/certificates` and `/revocations` take `limit` (1 to 1000)
  and answer one page with `X-Total-Count` and a `Link` to the next; the Agents take `q`,
  `selector`, `connected`, `stale`, `service_name`, `sort`, `order` and, on PostgreSQL, `holder`.
  A parameter a route does not take is answered `400`. Each Agent's view carries `holder` and
  `holder_host`, the instance that carries it on PostgreSQL, empty on files.
  `GET /api/v1/agents/attributes` answers the pairs and types the forms suggest. The Agents tab
  asks for one page at a time, and selecting all selects that page. On PostgreSQL an Agent behind
  a Gateway now inherits the labels of its Client Agent in the memory of its instance too,
  whichever instance carries the Client Agent, and follows a change of them. A Client Agent that
  arrives behind the Gateway after its fellow Agent was placed is still inherited only once the
  group is placed again, as the manual's *Labels on several instances* says. The schema gains
  migration 11, which a Server of 0.8.0 serves on; the rows such a Server writes are read
  correctly by this release.
  **What to do:** a script that reads one of the four lists whole keeps working while it holds at
  most 10 000 entries after its filters; past that it is answered `400` naming `limit`, and must
  page by `limit` and the `Link` header. A script that sends a query parameter these routes do not
  name gets `400` now.

- **Two consecutive releases serve one PostgreSQL database side by side**
  ([SRV-instances-share-one-database §16](docs/adr/SRV-instances-share-one-database.md)).
  The instances of 0.8.0 keep serving beside those of this release, so a rolling
  update may replace them one at a time. Migration 12 records the release of each lease; a lease
  of 0.8.0 counts as 0.8.0. An instance refuses its start, naming both releases and changing
  nothing, while a live lease is of a release older than the oldest Server the schema names once
  its migrations are applied. An instance whose lease lapsed while a newer release migrated stops
  when it takes its new lease and exits with a failure.
  **What to do:** nothing for the step from 0.8.0. To skip a release, stop every instance of the
  older one first.

- **The `opamp` crate's WebSocket driver may connect from a named address, and logs the delay it
  drew after a lost connection**
  ([SRV-instances-share-one-database §20](docs/adr/SRV-instances-share-one-database.md)).
  `ws::run_from` and `ws::connect_from` take a local address; `ws::run` and
  `ws::connect` are unchanged and name none. The line *connection lost; reconnecting* carries
  `delay_ms`, the wait before the first attempt.
  **What to do:** nothing.

- **A presence batch written late is logged**
  ([SRV-instances-share-one-database §5](docs/adr/SRV-instances-share-one-database.md)).
  On PostgreSQL an instance warns, with `late_ms`, when a batch is written later than
  `presence_interval_secs` after it was due.
  **What to do:** nothing; the warning says the database is not keeping up with the fleet.

### Changed

- **A rejected key stays refused beyond its window, and a key may be rejected before its request
  arrives**
  ([SEC-enrolment-bootstrap-or-token §16 and §27](docs/adr/SEC-enrolment-bootstrap-or-token.md)).
  A rejection no longer ends with the window: the Server keeps the rejected keys, in
  `enrolment.json` on files and in a table of their own on PostgreSQL, and a request for one is
  answered as rejected and not listed in every later window, on every instance. An approval never
  signs a rejected key. `POST /api/v1/enrolments/{id}/reject` of an `id` the queue does not hold now
  answers `204` instead of `404`, with the window open or closed, and its request is refused when it
  arrives; an `id` that is not 64 lowercase hexadecimal digits answers `400`. The
  `enrolment.rejected` audit line carries `queued`, false for such a rejection. No route lifts a
  rejection. The schema gains migration 15, which a Server of 0.8.0 serves on; such a Server reads
  no rejected key. **What to do:** a host rejected by mistake enrols with a new key: delete
  `client-key.pending.pem` and `client-csr.pending.pem` from its state directory. A script that
  took `404` from a rejection to mean that the request is gone now gets `204`. While instances of
  0.8.0 still run, approve through instances of this release: one of 0.8.0 reads no rejected key,
  so through it a rejected key waits again and may be approved. After a
  database restore, keep the window closed and reject the ids decided since the backup before
  opening it, as the manual's restore now says. A Server of 0.8.0 on files does not start on an
  `enrolment.json` that holds a rejected key; to go back to 0.8.0, delete its `rejected` field,
  which ends those rejections.

### Fixed

- **An instance's memory no longer grows with every read of the whole fleet.** On Linux the Server
  gave each of its threads a malloc arena of its own, up to eight for each CPU, and each arena kept
  what was freed in it, so an instance's resident memory grew with every read of the whole fleet, as
  a rollout makes, long after the memory in use had levelled off: under the G-20 load test an
  instance of 10 000 Agents held 1.3 GiB after 15 minutes, still growing. The Server now allocates
  from two arenas: the same instance held about 370 MiB after 15 minutes, three instances carrying
  100 000 Agents held about 1 GiB each where they held 3.4 to 4 GiB before. What still grows under a
  steady fleet ends at a bound: the database connections' buffers, sized to the largest presence
  batch each has written, up to about 4.5 KiB for each Agent of the most an instance has held at
  once (after a failover, its larger share) at the default `pool_size`, and about 0.5 KiB for each
  Agent labelled. `MALLOC_ARENA_MAX` sets another count.
  **What to do:** nothing.
- **A connecting fleet's new Agents no longer commit one at a time across the database**
  ([SRV-instances-share-one-database §9 and §10](docs/adr/SRV-instances-share-one-database.md)).
  On PostgreSQL each new Agent's binding to its Host announced itself in its
  commit, and PostgreSQL lets such commits through one at a time, each waiting for the flush of the
  one ahead: a fleet of 10 000 connected at about 120 to 210 new Agents a second, and other calls
  gave up on the pool meanwhile. A binding a report makes, and a Host a report, an issuance or a
  prune makes or moves forward, are now announced right after the commit, and every lease renewal
  reads the register, the revocation list and the Hosts again, so another instance holds them within
  one renewal even where the announcement was lost. Revocations, releases, re-keys, a Gateway's
  mark, a Host forgotten and certificates registered or removed are announced in their commit as
  before.
  **What to do:** nothing.

- **A Gateway's mark finds a Host another instance wrote**
  ([SRV-instances-share-one-database §19](docs/adr/SRV-instances-share-one-database.md)).
  On PostgreSQL `PUT /api/v1/hosts/{host}/gateway` decided whether the host is known
  from the instance's copy of the Hosts and the register, so a Host whose first report reached
  another instance was answered `404` until this instance had heard of it, and a Host the database
  had forgotten could be marked from a stale copy. The database now decides it in the transaction
  that writes the mark: a Host row or a register entry naming the host makes it known, and any
  other host is answered `404` with nothing written. On files the Server decides from what it
  holds, as before.
  **What to do:** while instances of 0.8.0 run beside this release, make marks through an
  instance of this release: 0.8.0 still decides from its copy.

- **A new Agent is not sent away while a connecting fleet holds the database's pool**
  ([SRV-state-stores-contract-pair §24](docs/adr/SRV-state-stores-contract-pair.md)).
  On PostgreSQL, a new Agent's first report gave up after 5 s without a pooled
  connection and was answered `Unavailable`, which kept an Agent away 30 to 60 s; while a large
  fleet connected, the pool was held that long at times. Creating an Agent's record now waits up to
  the 15 s bound of its call for a connection; every other call keeps its 5 s.
  **What to do:** nothing.

- **A Client the Server answered `Unavailable` on a WebSocket comes back after the wait it was
  told**
  ([SEC-tls13-transports-bounded](docs/adr/SEC-tls13-transports-bounded.md), its
  *Context*: the Client closes the connection, waits, and reconnects). It closed the connection,
  waited the wait the Server named and then drew the delay of a lost connection, up to 30 s more, on
  top: an Agent told 30 s stayed away 30 to 60 s. It now waits the named wait, or the next backoff
  step when that is longer, as after a refused upgrade, and nothing on top. `Unavailable`s in a row
  grow along the backoff, up to a minute, until a connection handles a reply, so a named wait of
  zero is no reconnect a second. Agents told `Unavailable` at the same moment now come back at the
  same moment, no longer spread over 30 s. Plain HTTP waited the named wait already. **What to do:**
  nothing.

- **An Agent that comes back on a new connection of its host keeps its identity**
  ([SRV-instances-share-one-database §8](docs/adr/SRV-instances-share-one-database.md)).
  A peer whose reports waited for the database longer than one heartbeat interval
  ended its connection for silence and came back while the Server still handled the old one's
  reports; its Agents were taken for duplicates of themselves and re-keyed, each into a record of
  its own without the labels and assignments of the old one. Now only an Agent alive on a
  connection of another peer is a duplicate. On a new connection of the host whose certificate its
  old connection presented, the newest connection takes the Agent. While it carries the Agent, the
  older one's reports are taken up but take it no more, its goodbye does not end the Agent's
  connection, it is not asked for the component map, and a queued restart, in a reply or pushed,
  goes out only on the connection that carries the Agent. A newer connection that has carried
  none of the Agent's reports for one heartbeat interval (the one the Server offers, else 30 s)
  carries it no more: the next report on an older connection takes it back, so an Agent a
  Gateway's pool moved to another of its open connections follows it there. A connection that
  presented no host is re-keyed as before.
  Two Agents of one `instance_uid` on one host, a clone with the host's certificate, now share one
  record rather than being told apart.
  **What to do:** nothing; give a cloned host a certificate of its own.

- **A revocation is made only with its certificate on the audit record**
  ([SEC-audit-records-chained §1 and §5](docs/adr/SEC-audit-records-chained.md)).
  The `revocation.revoked` that names a revoked certificate followed the
  revocation and was dropped when the audit record's queue filled, or a write failed, after the
  revocation's `operator.act` was queued: the revocation took effect, and the record did not say
  which certificate it revoked, so a restore of the database could not set it again. A
  revocation now holds a place in the queue before it runs, is answered `503` and not made where
  none is free, and writes its entry into that place once made. A bootstrap certificate's
  revocation whose PKCS#12 file could not be removed, answered `500`, left no `revocation.revoked`
  at all; it now leaves one. A revocation whose store answered an error, which may have made it
  all the same, leaves one with the outcome `unknown`, which a restore sets again.
  **What to do:** nothing; a `503` to a revocation is retried like any other.

- **Every act a restore repeats is made only with its entry on the audit record**
  ([SEC-audit-records-chained §1 and §5](docs/adr/SEC-audit-records-chained.md)).
  A Gateway mark set or cleared, a floor set, a request rejected and the
  enrolment window closed by an operator wrote their entries after the act, and lost them when
  the queue filled or a write failed in between, so a restore of the database did not repeat
  them: a Host carried other hosts' Agents again, a floor came back lower, or a rejected request
  came back pending. Each now holds a place in the queue before it runs, as a revocation does, is
  answered `503` and not made where none is free, and writes its entry into that place once made.
  `host.gateway` now names, as `gateway`, whether the mark is set. An act whose store answered an
  error leaves its entry with the outcome `unknown`, which a restore repeats; for a Gateway mark,
  it clears the mark whichever was asked for.
  **What to do:** nothing; a `503` to one of these acts is retried like any other.

- **An instance on PostgreSQL takes up its Agents without waiting one database round trip at a
  time**
  ([SRV-instances-share-one-database §8](docs/adr/SRV-instances-share-one-database.md),
  [SRV-state-stores-contract-pair §22](docs/adr/SRV-state-stores-contract-pair.md)).
  Each Agent's report held one lock of the whole instance across its calls to the
  database, on a worker of the runtime, so an instance served one round trip at a time: TLS
  handshakes and the heartbeats of connected Agents waited behind it, and an instance took up about
  two new Agents a second. A report now runs off the runtime's workers, makes its calls to the
  database under a lock of its own Agent, and takes the instance's lock only to take what it read
  and wrote into memory. The binding of an Agent to its Host and the write of the Host are made
  with the host register's lock let go too, so a handshake and another report no longer wait for
  them. The ceiling `max_agents` is decided from a count the database keeps,
  migration 14, a table and a trigger on the Agents' table that counts what a Server of 0.8.0 adds
  and removes too, in the one statement that creates a record, rather than by counting every
  record under a lock held across several round trips. While an instance of 0.8.0 runs beside
  those of this release, the ceiling may be passed by the records created at the same moment. That
  creation does not wait for the database's disk, so a crash of the database may lose the records
  created last; each such Agent's next report creates its record again. Each
  statement is prepared once per pooled connection, so running it again costs one round trip. A
  report whose Agent is forgotten through another instance while it runs starts again, and is
  answered `Unavailable` after three such rounds.
  An instance's pool holds `[database] pool_size` connections, 16 by default (it held 8), and at
  most half of them create new Agents' records at once.
  The Server and a Gateway now read an Agent's WebSocket on while they handle one of its
  messages and answer its pings meanwhile, so a slow database ends no Agent's connection for
  silence; the messages read meanwhile are handled in the order they arrived, at most eight, or
  the message limit in bytes, waiting behind the one in hand before the connection is read no
  further.
  **What to do:** the database role needs the right to create functions in its schema as well as
  tables; PostgreSQL's `CREATE` right on the schema gives both. Allow the database's
  `max_connections` for `pool_size` connections of each instance.

- **An Agent leaves a Server that stopped answering within one heartbeat interval**
  ([SEC-tls13-transports-bounded](docs/adr/SEC-tls13-transports-bounded.md)).
  A Server that was frozen, lost its power or was cut off closed nothing, and its Agents stayed on
  it until TCP gave up, about fifteen minutes. The Client, a Gateway's upstream connections and the
  `opamp` crate's WebSocket driver now send a WebSocket ping once nothing has arrived for half a
  heartbeat interval, end the connection once nothing has arrived for a whole one, and reconnect
  after the delay drawn over `[0, 30 s)`; a pong gets the rest of the interval from when its ping
  went out, so an Agent busy with an install does not drop a live Server. Opening a connection
  is bounded too, the probe of an offered endpoint among them: resolving the name gets one
  interval, and each address it resolves to, tried in turn, gets one for the TCP connection, the
  TLS handshake and the upgrade together, so a name whose first address is dead, as `::1` is to a
  Server listening on `127.0.0.1` only, still connects. An address that answers the upgrade
  with anything but a WebSocket, an HTTP refusal among them, ends the attempt. With heartbeats
  disabled the bound is 30 seconds. The line *nothing arrived from the server within the bound;
  ending the connection* carries `bound_ms`.
  `opamp::client::ws::Silence` names the bounds; the crate's other functions and settings are
  unchanged, but `Connection::connect_websocket` now fails once those bounds have passed.
  **What to do:** nothing. A Client whose `heartbeat_interval_secs` is very short now also ends a
  connection that is silent that long. A Server instance that handles no message for a whole
  interval, overloaded rather than lost, now loses its Agents to the other instances, which
  reconnect spread by the drawn delay; a message that takes longer than an interval to arrive
  whole ends the connection and is sent again; and when a Gateway's upstream freezes, the Agents
  behind that Gateway may reconnect to it as well.

- **An approval records its certificate only with its decision**
  ([SRV-state-stores-contract-pair](docs/adr/SRV-state-stores-contract-pair.md)).
  This removes the 0.8.0 bound *An approval whose commit fails leaves its certificate recorded*.
  On PostgreSQL the register entry and the Host an approval mints are written in the transaction
  that decides the request. When that commit fails, nothing is registered, the request still
  waits, and approved again it is signed once more, so one certificate for its key is valid. An
  approval that cannot tell whether its commit landed reads the request back under a lock on its
  row. On files the decision is written first and taken back when the register entry cannot be
  written, and a start puts a decided request whose certificate the register does not hold back
  to waiting. In the audit record `issuance.signed` names the request under `request`,
  `enrolment.approved` names the certificate under `serial` and is recorded before the approval
  is answered, and a signature whose decision was not written is recorded as
  `issuance.undecided` with the outcome `rolled_back`, or `unknown` when the outcome could not be
  read back.
  **What to do:** nothing. A certificate of an enrolment was issued where `enrolment.approved`
  names its serial, and not where `issuance.undecided` names it `rolled_back`; for a signature
  neither names, or one named `unknown`, `GET /api/v1/certificates` answers while the
  certificate is valid.
- **A presence row ends with its connection**
  ([SRV-instances-share-one-database §8](docs/adr/SRV-instances-share-one-database.md)).
  On PostgreSQL an Agent's row could keep naming an instance as connected after the
  connection ended, until the silence bound, so the fleet list and the holder named an instance
  that no longer carried the Agent. That happened when a connect's take was written but its
  answer was lost, after a re-key, when a batch named its instance again over a take another
  instance counted since, or when a batch's late answers replaced a newer take's count. Such an
  Agent's goodbye is now written with the next batch. An Agent that disconnected under a lease the
  instance later lost is flushed at shutdown again, and so is one whose connect's take was not
  written, where the instance was answered a count of takes for it before or created its record,
  and no instance took it since.
  **What to do:** nothing.
- **A shutdown flush keeps what a newer carrier wrote**
  ([SRV-instances-share-one-database §8](docs/adr/SRV-instances-share-one-database.md)).
  On PostgreSQL an instance stopping could write its older record of an Agent over the
  report of the instance that carried the Agent next, when that instance's take was not written:
  the Operator plane then showed the older sequence number, description and health. A shutdown
  flush now writes no record whose stored sequence number is higher than its own, also where the
  stopping instance still holds the Agent. An instance whose take was not written writes the
  record at every report of the Agent until a count of takes is answered for it, at its next
  presence batch at the latest once no other live instance holds the Agent, so a record an older
  flush wrote over an Agent that started again with lower sequence numbers is written again at the
  Agent's next report.
  **What to do:** nothing.
- **A Deployment keeps no deleted member**
  ([SRV-instances-share-one-database §19](docs/adr/SRV-instances-share-one-database.md)).
  On PostgreSQL a Deployment could keep naming a Configuration or a Package that was
  deleted: when an instance that had not yet heard of the deletion added it, when an add met the
  deletion, or when a crash cut the deletion off before it took the member out of the
  Deployments. The deletion now takes the member out of every Deployment in the transaction that
  deletes it, and an add reads the member it adds in its own transaction and answers `404` when it
  is gone. An instance of 0.8.0 beside this release still adds and deletes as before.
  **What to do:** nothing. A member a Deployment named before the update, or one an add through an
  instance of 0.8.0 left while both releases ran, stays until it is taken out of the Deployment,
  by `DELETE /api/v1/deployments/{name}/configurations/{configuration}` or
  `DELETE /api/v1/deployments/{name}/packages/{agent_type}/{version}`.
- **A sweep stops once its lock is lost**
  ([SRV-state-stores-contract-pair §14](docs/adr/SRV-state-stores-contract-pair.md)).
  On PostgreSQL a sweep whose database session ended after it had read which artifacts
  the entries name could still delete one that an upload through another instance had just
  stored, and the new entry named a missing artifact. A sweep now marks, on the session that holds
  its lock, the artifacts it deletes, renews each mark before its deletion, and deletes nothing
  more once the lock is lost, saying so in the log. An upload of a marked artifact is refused until
  the sweep has taken its marks away; marks it could not take away its instance tries again every
  `lease_renew_secs`, and those of an instance whose lease is no longer live go with any sweep
  once 130 seconds old. The schema gains migration 13, which a Server of 0.8.0 serves on; such a
  Server neither marks nor reads a mark.
  **What to do:** nothing. An upload refused with *the artifact was removed while it was uploaded;
  upload it again* is uploaded again. A start that fails naming an entry whose artifact *is not
  stored* is mended by uploading that artifact again, or by restoring it from a backup: a sweep
  through an instance of 0.8.0 while both releases ran, an instance suspended for more than 130
  seconds while a sweep's call to the bucket was in flight, or a failover to an asynchronous
  replica the marks had not reached can leave one.
- **A suspended instance serves nothing on a lease that lapsed meanwhile**
  ([SRV-instances-share-one-database §3](docs/adr/SRV-instances-share-one-database.md),
  [SRV-state-stores-contract-pair §14](docs/adr/SRV-state-stores-contract-pair.md)).
  On PostgreSQL an instance measured its lease on a clock that does not count the time
  its host was suspended. After a suspend it served on until its next renewal, up to
  `lease_renew_secs`, while its lease had lapsed for every other instance: it could admit an Agent
  against a revocation list it no longer followed. It now measures on `CLOCK_BOOTTIME`, which
  counts a suspend, and reads that clock before each answer: a request on either plane and a
  message of an Agent are answered `503` while the lease is lapsed by it, and within 100
  milliseconds it ends its sessions and closes both listeners until it holds a new lease. A sweep
  likewise deletes nothing more once more than 15 seconds have passed, a suspend included, since it
  renewed the mark of the artifact it deletes next.
  **What to do:** nothing. A virtual machine paused by its hypervisor, whose clocks do not count
  the pause, is not covered: such an instance serves on until its next renewal finds its lease
  lapsed, as before.
- **An Agent is read in one snapshot**
  ([SRV-fleet-record-agents-hosts](docs/adr/SRV-fleet-record-agents-hosts.md)). On PostgreSQL an
  instance read an Agent's Configurations and then its row as two statements, when it read the fleet
  whole, a few Agents, the assignments at its start, or an Agent it was about to create and found
  stored. A rollout that committed between them paired its revisions with another rollout's
  Deployment, and the instance could offer the Agent an assignment no rollout made until its next
  read. Each of these reads is now one statement, which reads one committed state.
  **What to do:** nothing.
- **An act whose answer is lost is taken up once it commits**
  ([SRV-instances-share-one-database §8 and §10](docs/adr/SRV-instances-share-one-database.md)).
  On PostgreSQL an act whose commit landed while its answer was lost, on a
  dropped connection or the bound of a call, was taken as failed, and the instance that made it
  passed its own notification over. Its memory kept what was there before until its listening
  connection was made again, or, for a revocation, until its next renewal. A re-key left the
  Agent's row under the new identity, connected and held by this instance, while the Agent was
  created again under its old one; that row counted against `max_agents` until it was forgotten.
  An instance now reads again what such an act names, at once and again when the act's own
  notification arrives. A re-key reads the row back before it answers, and assigns the new
  identity where the move landed. Where that read back fails, the move's own notification, the
  Agent's next report or a write that finds the old row gone reads it back, again until it holds;
  the Agent and its session are kept under the old identity meanwhile, a session that ended is
  written disconnected on the new row once it holds, and the new identity is assigned at the next
  report. Until then a report under the old identity of which the instance holds no record is
  answered `Unavailable`.
  **What to do:** nothing. An act answered `500` may have landed: read it back, or make it again;
  setting a label or a floor and adding a revocation again changes nothing more. An extra row of
  an Agent a re-key left, before this release or because the Agent reconnected to another
  instance before it was assigned its new identity, reads as disconnected, at the latest once the
  instance that re-keyed it has stopped and its lease lapsed, and is forgotten by the silence
  bound, or at once through `DELETE /api/v1/agents/{uid}`.
- **A queued restart survives a failed send**
  ([SRV-instances-share-one-database §8](docs/adr/SRV-instances-share-one-database.md)).
  The Server cleared an Agent's queued restart before it sent the command, so a send
  that failed lost a restart the Operator plane had accepted, on files and on PostgreSQL alike. A
  command whose WebSocket frame the connection does not take, or whose plain-HTTP answer is past
  the size limit, is now queued again and sent at the Agent's next exchange, on a lease that
  lapsed meanwhile too. Where the store cannot take it back, the Server tries again at intervals
  that grow to a minute until it holds; a Server that stops first loses it, and a restart
  requested or delivered meanwhile, or the Agent's forget, ends the tries. A re-key of the Agent
  through this instance takes the tries to its new `instance_uid`; one through another instance
  ends them, and the Server warns `the restart is no longer tried, the Agent's row is gone`
  naming the Agent, as it does where the Agent was forgotten. A command that reached
  the Agent although its send failed restarts the Managed Process twice, and so may a restart
  requested and delivered through another instance before this one heard of the request. A frame
  lost after the connection took it, and on plain HTTP a lost answer to a poll, is still not seen.
  **What to do:** nothing. Request a restart that did not happen again, and one the warning names.
- **The audit record names the lease of each decision**
  ([SEC-audit-records-chained §7](docs/adr/SEC-audit-records-chained.md),
  [SEC-audit-records-chained §5](docs/adr/SEC-audit-records-chained.md)).
  On PostgreSQL a decision an instance took while it held no lease, such as an
  enrolment window running out after its lease lapsed, was written into the chain of its next
  lease as if taken under that lease. It now carries `taken_under` `none`, as does one taken while
  the lease is lapsed by the instance's clock. The chain of a lease that an instance which must be
  alone takes over before it lapses, its holder gone, is closed with `reason` `holder_gone`
  instead of `lease_lapsed`. A shutdown whose closing write landed while its answer was lost read
  as failed and left its lease to lapse; it now reads the chain back, and releases the lease when
  the chain holds its closing entry. After the close a decision is refused, and the shutdown logs
  at `error` how many went unrecorded.
  **What to do:** nothing. A tool that reads `taken_under` as a chain identifier treats `none` as
  no lease, and one that reads `reason` knows `holder_gone`.
- **A renewal stays revoked with its predecessor on every instance**
  ([SRV-state-stores-contract-pair §10](docs/adr/SRV-state-stores-contract-pair.md)).
  On PostgreSQL an instance that missed the notification of a renewal another
  instance registered, and then revoked the certificate it renewed, admitted the renewal, and so
  did its Gateways' list, until another instance changed the list. Every change to the register
  now moves the revocation list's version, so such an instance reads the register again by its
  next lease renewal. An instance that pruned an expired certificate could remove it while a
  renewal of it it had not taken up was still valid, and a later revocation of the expired one
  then left the renewal admitted; the database now keeps such an entry. A Gateway fetches the
  list in full after each renewal or enrolment rather than being answered `304`.
  **What to do:** nothing. While instances of 0.8.0 serve beside this release, a renewal one of
  them registers still moves no version, and one pruning beside this one removes an expired entry
  regardless of its renewals; replace them to close both.

## [0.8.0] - 2026-11-02

### Added

- **Several Server instances serve one fleet on one PostgreSQL database and one bucket**
  ([SRV-instances-share-one-database](docs/adr/SRV-instances-share-one-database.md)).
  Every Server on PostgreSQL is an instance:
  - **The lease.** Before it opens either listener, an instance takes a lease in the database
    under an instance id of its own. It renews the lease every `[database] lease_renew_secs`
    (default 10), and the lease lapses `lease_secs` (default 30) after its last renewal.
  - **Losing the database.** An instance that cannot renew in time ends every session and closes
    both listeners. Once the database answers again, it takes a new lease under a new id.
  - **What is shared.** Every change one instance makes is decided in the database and reaches
    every other: a revocation ends the session on the instance that carries it. The newest
    connection takes an Agent. The enrolment queue and the bootstrap certificates are counted for
    all instances together.
  - **One enrolment request, two decisions.** Of two instances approving or rejecting one
    request at once, one decides it. The other answers `404`, or `409` when it waited five
    seconds and the first still holds the request, as on a slow database; asked again once
    it is decided, it answers `404`.
  - **The log.** Each line names `instance_id=<id>`.
  - **A failover.** An instance that stops in order drains its sessions and releases its lease,
    and its Agents reconnect to another. The lease of one that ends without stopping is taken
    over once it lapses, and its audit chain is closed.

  The bounds of this release:
  - **Upgrade the instances together.** Stop every instance and start each on the new release;
    two releases side by side are not supported yet.
  - **No load is proven.** How many Agents several instances carry, and how long a failover of a
    large fleet takes, are not yet measured.
  - **A CA key in a file means a standby.** An instance whose configuration names `[client_ca]`
    or `[enrolment] bootstrap_ca_key_file`, or that keeps its artifacts as files, runs alone. A
    second instance started beside it stops, naming the key. Failover is then a standby, started
    again until it starts: its service manager must keep restarting it, as systemd does with
    `StartLimitIntervalSec=0` and `RestartSec=5`. It takes over once the database has ended the
    first instance's session, which for a host that is gone the database's
    `tcp_keepalives_idle`, `tcp_keepalives_interval` and `tcp_keepalives_count`, or
    `tcp_user_timeout`, bound.
  - **Two cases inherit labels only in the database.** The fleet view and the rollouts read the
    database, where every Agent inherits its Client Agent's labels. The instance that carries an
    Agent does not inherit them in its memory in two cases:
    - an Agent behind a Gateway does not inherit the labels of a Client Agent another instance
      carries;
    - a Client Agent bound to its Host on one instance just before another instance first places
      a fellow Agent of that Host is inherited there only once that group is placed again: at a
      change of the Client Agent's labels, a forget, a change of the Agent's report, or a missed
      notification.
  - **An approval whose commit fails leaves its certificate recorded.** An approval signs the
    certificate and records it in the register and the audit record before its decision
    commits. When that commit fails, on a lost connection, a timeout, or a commit of another
    database that holds the notification lock for more than five seconds, the request still
    waits, and approving it again signs a second certificate for the same key. The first is
    never handed to the host, so no one holds it; it stays in the register, valid, beside a Host
    with no binding. Revoke it by its serial when the audit record shows two `issuance.signed`
    entries with one `key_fingerprint`.

  The Server adds the table `leases` at its first start (migration 3).
  **What to do:** nothing to stay on one Server. To run several, follow
  [the manual](docs/manual/server.md#several-instances), from one Server on files to two
  instances.

- **`server blobs-to-s3` moves the artifacts of a Server already on PostgreSQL into a bucket**
  ([SRV-state-stores-contract-pair](docs/adr/SRV-state-stores-contract-pair.md)).
  `server blobs-to-s3 --data-dir <data_dir> --config <server.toml>` takes the `server.toml` the
  Server will start with: the bucket, and no `data_dir`. It then:
  - refuses while any instance holds a live lease;
  - uploads every artifact a Package entry names that the bucket lacks;
  - checks that the bucket holds the artifact of every entry, and fails naming one it does not.

  It only reads the directory, and does not bring the schema up to this release.
  **What to do:** nothing to upgrade. To move the artifacts of a Server on PostgreSQL, start this
  release once on the old `server.toml`, the one that names `data_dir`, and stop it. That start
  migrates the schema and links the audit files under `data_dir/audit/` as the archive. Only then
  change `server.toml` to S3 without `data_dir` and run `blobs-to-s3`, as
  [the manual](docs/manual/server.md#blobs) shows.

- **On PostgreSQL the audit record is kept for `[audit] retain_days`**
  ([SRV-state-stores-contract-pair](docs/adr/SRV-state-stores-contract-pair.md)).
  The key's default is 365 days, from 1 to 36 500.
  - At its start and once a day, each instance prunes what the database stored longer ago than
    that. It prunes its own chain, and, one instance at a time, the closed chains.
  - Before it deletes anything, it writes an `audit.pruned` naming the last entry removed.
    `server audit-verify --config` checks that what is left of each chain begins right after it.
  - The Server adds the column `audit_entries.recorded_at` at its first start (migration 10),
    filled from each entry's time.

  **What to do:** set `retain_days` if a year is not what you keep. The first start after the
  upgrade prunes what is older at once.

### Changed

- **A Server of 0.7.1 refuses a database this release has started on**
  ([SRV-state-stores-contract-pair](docs/adr/SRV-state-stores-contract-pair.md)).
  The migrations this release applies at its first start on PostgreSQL, 3 to 10, name 0.8.0 as the
  oldest Server that understands the schema. A Server of 0.7.1 started on that database stops,
  naming both versions, and changes nothing: it holds no lease, keeps its audit record in files
  and leaves the revocation list's version where it was, so it must not serve beside an instance
  of this release. An instance of this release that shares the database applies no migration and
  stops, naming it, while a Server of 0.7.1 still runs on the database.
  **What to do:** back up the database before the upgrade, and stop the 0.7.1 Server before the
  first instance of this release starts; a rolling update that starts the new one first is
  refused. A rollback to 0.7.1 after the upgrade needs the database restored from that backup.
- **With PostgreSQL and S3, a `data_dir` fails startup, and the image names no data directory**
  ([SRV-state-stores-contract-pair](docs/adr/SRV-state-stores-contract-pair.md),
  [OPS-releases-glibc-floor-installers](docs/adr/OPS-releases-glibc-floor-installers.md)).
  - A Server on PostgreSQL and S3 keeps nothing on its disk. A `data_dir` named in `server.toml` or
    as `FLEET_SERVER__DATA_DIR` stops the start, naming the key.
  - `server migrate-to-postgres` with S3 takes no `--data-dir` and refuses one. It uploads the
    artifacts into the bucket and reads the old `data_dir` in place, copying no record anywhere.
  - The image no longer sets `FLEET_SERVER__DATA_DIR`. A Server in a container that keeps state
    on its disk falls back to `fleet-data` under `/`, which it cannot write, and stops naming
    `data_dir`.
  - Uploads in progress are staged in the bucket under `<prefix>staging/<lease>/`.

  **What to do:** on PostgreSQL and S3, remove `data_dir` from `server.toml` and from the
  environment before the upgrade. In a container on the filesystem store, or with file blobs, set
  `data_dir = "/var/lib/opamp-fleet"` or `FLEET_SERVER__DATA_DIR=/var/lib/opamp-fleet`. With S3,
  add a lifecycle rule that aborts incomplete multipart uploads under `<prefix>staging/`, as
  [the manual](docs/manual/server.md#blobs) shows.
- **Each `[audit]` key applies to its own store**
  ([SRV-state-stores-contract-pair](docs/adr/SRV-state-stores-contract-pair.md)).
  `max_file_bytes` and `keep_files` apply to the filesystem store alone, and `retain_days` to
  PostgreSQL alone. A key set for the other store stops the start, naming `[audit] <key>`.
  **What to do:** on PostgreSQL, remove `[audit] max_file_bytes` and `keep_files` from
  `server.toml` before the upgrade.
- **With PostgreSQL, an `instance_uid` is bound to one Host by a row of its own**
  ([SRV-fleet-record-agents-hosts](docs/adr/SRV-fleet-record-agents-hosts.md)).
  The Server adds the table `host_bindings` at its first start (migration 4), filled from the
  Hosts, and still writes the Hosts' arrays.
  - An `instance_uid` that two Hosts hold fails the migration with `the instance_uid <uid> is
    bound to the Hosts <hosts>; release it from all but one before this release starts`, and
    changes nothing.
  - A report that would bind an `instance_uid` another Host holds is refused, naming that Host.

  **What to do:** on such a failure, release that `instance_uid` from all but one Host, and start
  again.
- **On PostgreSQL the audit record is in the database, one hash chain per lease**
  ([SEC-audit-records-chained](docs/adr/SEC-audit-records-chained.md)).
  Each instance opens a chain with each lease, closes it at an orderly shutdown, and closes the
  chain of every lapsed lease it takes over; entries queued under a lease that lapsed land in the
  next chain, marked `taken_under`. `server audit-verify --config <server.toml>` walks every
  chain and lists the open ones. `server migrate-to-postgres` no longer copies `audit/` into the
  new `data_dir`: the old one stays as the archive, the first chain names its last entry as
  `predecessor`, and `audit-verify --archive <dir>` checks the link. The Server adds the tables
  `audit_chains`, `audit_entries` and `audit_archive` at its first start (migration 7).
  A Server already on PostgreSQL kept its record in `data_dir/audit/`: its first start records the
  last entry there as the archive, which the first chain names the same way.
  **What to do:** on PostgreSQL, verify with `server audit-verify --config` from now on, and keep
  the files under `data_dir/audit/` as the archive of the record before the upgrade. Start the
  Server that holds that `data_dir` first, and alone: only the start that opens the first chain
  links the archive.

- **With PostgreSQL, the revocation list has one version, and it is the Gateways' `ETag`**
  ([SRV-state-stores-contract-pair](docs/adr/SRV-state-stores-contract-pair.md)).
  Every revocation and every lift moves a counter in the database, in its own transaction, and
  `GET /v1/gateway/revocations` answers `ETag: "list-<version>-<SHA-256 of the body>"`. Every
  Server instance on one database therefore answers the same `ETag` for the same list, and each
  renewal of an instance's lease compares the version with the one the instance holds. At its
  first start the Server adds the table `revocation_list_version` (migration 6). With the
  filesystem store the `ETag` is still the SHA-256 of the list.
  **What to do:** nothing. A Gateway fetches the list once in full after the upgrade, because
  the `ETag` it holds no longer matches.

- **With PostgreSQL, a Configuration's revisions, a Package's entries and a Deployment's members are
  written one row at a time**
  ([SRV-instances-share-one-database](docs/adr/SRV-instances-share-one-database.md)).
  Every act writes the rows it names and decides from what is stored, so two Server instances on
  one database that edit one Configuration, Package or Deployment at once keep both changes, and a
  revision another instance's rollout pins is never collected. At its first start the Server adds
  the tables `deployment_packages` and `deployment_configurations` (migration 5) and fills them from
  the `packages` and `configurations` columns of `deployments`, which it keeps writing. A signature
  written onto an entry another instance has replaced or removed since is answered `409`, naming the
  entry; the Package read again through the same instance shows what it holds now. The filesystem
  store is unchanged.
  **What to do:** nothing to upgrade. On a `409` that says an entry has changed, read the Package
  again and sign the bytes it holds.

- **Forgetting an Agent ends its session, and with PostgreSQL any instance may forget it**
  ([SRV-fleet-record-agents-hosts](docs/adr/SRV-fleet-record-agents-hosts.md)).
  A WebSocket that carried only the forgotten Agent is closed with code `1000` and the reason
  `forgotten`; one that carries other Agents too stays open. With PostgreSQL each instance writes
  where the Agents it carries are connected, and which instance holds them, in one batch every
  `[database] presence_interval_secs` (default 30, from 10 to 60), and a heartbeat reaches the
  database at most once per batch; the report that connects an Agent writes it at once.
  Forgetting through any instance is decided from that stored presence, and the staleness budget
  adds the interval. `max_agents` bounds the Agent records in the database, for all instances
  together. Migration 8 adds two columns to the Agents' table.
  **What to do:** with PostgreSQL, set `max_agents` alike on every instance. Set
  `presence_interval_secs` only with PostgreSQL: with the filesystem store it fails startup.

- **With PostgreSQL the newest connection takes an Agent, and an Agent two instances take in turn
  is logged as a likely duplicate**
  ([SRV-instances-share-one-database](docs/adr/SRV-instances-share-one-database.md)).
  The instance an Agent connects to names itself as the Agent's holder at once, and the instance
  that held it before stops carrying it; a presence batch of that instance written afterwards no
  longer names it again. Whether a disconnect is written depends no more on the instances' clocks
  agreeing, and an Agent that reconnects within the same millisecond stays connected. An Agent
  whose holder changes more than ten times within a minute is logged as a likely duplicate, with
  the warning `the agent's holder changed more than ten times within a minute; likely a duplicate
  instance_uid on two connections`. Migration 9 adds two columns to the Agents' table.
  **What to do:** nothing. On that warning, look for two hosts that run an Agent with one
  `instance_uid`, such as a cloned VM.

- **With PostgreSQL, an Agent's report, its labels, a restart request and a rollout each write
  their own columns of its record**
  ([SRV-fleet-record-agents-hosts](docs/adr/SRV-fleet-record-agents-hosts.md)).
  The Server instance that carries an Agent writes only what a report decides, so labels, a
  restart or a release made through another instance on the same database stay, and that
  instance takes them up from the database at once; a restart is sent once, by the instance that
  clears it. A rollout writes its Agents in the order of their `instance_uid`, so two rollouts
  over the same Agents on two instances never deadlock. An Agent an instance has not held is read
  from the database at its first report there. With the filesystem store too, a label change and a
  restart request are written to the Agent's record before they are answered: a request that cannot
  be written is answered `500`, where it was logged and answered as done; an Agent whose record has
  no file yet, because its first write failed, is answered `404` until its next report writes it;
  and a queued restart whose record cannot be read is sent once it can.
  **What to do:** nothing.

- **On PostgreSQL an instance loads no fleet, and the Operator plane reads it from the database**
  ([SRV-fleet-record-agents-hosts](docs/adr/SRV-fleet-record-agents-hosts.md)).
  - An instance holds in memory the Agents connected to it, each read at its first report.
  - The fleet list, an Agent's view, the Hosts, the reach counts, both rollout acts and the
    download check read the records from the database, each Agent connected as its stored
    presence says.
  - A read that fails is answered `500`.

  **What to do:** nothing.
- **With PostgreSQL, what an assignment pins is decided in the transaction, under the blob store's
  lock**
  ([SRV-state-stores-contract-pair](docs/adr/SRV-state-stores-contract-pair.md)).
  These acts count the assignments stored, under the row's lock:
  - deleting a Configuration, a Package or a Deployment;
  - every write to a Package.

  So a revision or a Package another instance's rollout pins is refused `409` there. For the
  blob store's lock:
  - every sweep of unreferenced artifacts, and every cleanup of the staging objects, holds the
    lock alone;
  - an upload holds it shared until its entry commits, waiting at most 5 seconds;
  - an upload whose artifact a sweep deleted first is refused: upload it again;
  - a sweep waits at most 60 seconds, and a start whose sweep cannot have the lock fails, naming
    it.

  Each sweep in progress holds a database session of its own, beside the pool's eight.
  **What to do:** let the database's `max_connections` allow, per instance, the pool's eight, its
  listening connection, one per sweep, one for the audit prune, and, on an instance that runs
  alone, its lock's.
- **A stop spreads the closing of the sessions over `drain_secs`, and the Agent plane takes at most
  `max_new_connections_per_sec` new connections**
  ([SEC-tls13-transports-bounded](docs/adr/SEC-tls13-transports-bounded.md)).
  - An orderly stop closes both listeners at once. It closes each WebSocket session at an instant
    drawn over `drain_secs` (default 20, from 0 to 300) and cuts what is still open 2 seconds
    later. This replaces the fixed ten-second drain.
  - A new connection past `max_new_connections_per_sec` (default 200) is answered `503`, with a
    `Retry-After` of 1 to 30 seconds.
  - A Client's first reconnect after a lost WebSocket connection is drawn over 30 seconds.
  - A Client refused with `429` or `503` waits the `Retry-After` it is given.

  **What to do:** give the Server's stop more than `drain_secs` and 2 seconds, such as
  `docker run --stop-timeout 30` or an orchestrator's grace period of 30 seconds. Shorter, it is
  killed before it has written the fleet's records.

### Fixed

- **`server audit-verify <dir>` holds a record the Server repaired after a crash, and binds the
  repair to the entries before it.** A crash mid-write leaves a torn last line, and the next start
  follows it with `audit.chain_broken` chained on its hash
  ([SEC-audit-records-chained](docs/adr/SEC-audit-records-chained.md)).
  `audit-verify` failed on that torn line as not an entry, and on a torn line cut inside a
  character could not read the file at all. It now takes the repair as holding, and still fails a
  torn line nothing follows. `audit.chain_broken` now also names as `last_whole` the hash of the
  last whole entry before the torn line, and `audit-verify` fails a repair whose `last_whole`
  does not match it, so the entries before a repair can no longer be replaced unseen. A repair
  written before this release names no `last_whole`: `audit-verify` holds it and names it as a
  repair without a link, since the entries before it are not bound by those after it. A crash
  during the repair itself, which left two torn lines that `audit-verify` refused for good, is
  now closed by one linked `audit.chain_broken` at the next start, and holds. A line with bytes
  that are not UTF-8 anywhere but in a character cut short at its end fails, naming the line.
  **What to do:** nothing. Where `audit-verify` names a repair without a link, compare the entries
  before it against a copy taken earlier.

- **A stop right after the Server starts drains it.** The Server installs its shutdown handlers
  before it binds its listeners and logs its planes.
  **What to do:** nothing.

## [0.7.1] - 2026-10-31

### Added

- **A signed floor per Agent type keeps every older build off the fleet**
  ([PKG-versions-high-water-mark-floor](docs/adr/PKG-versions-high-water-mark-floor.md)).
  `opamp-fleetctl package floor --agent-type <type> --version <version>` signs the version below
  which no package of the type is taken any more, and `PUT /api/v1/package-floors/{agent_type}`
  stores it on the Server, which serves it on the Agent plane at `/v1/package-floors`, through
  Gateways too. Each Client keeps the highest floor that verifies against its `[packages]
  verification_key` in `<state_dir>/package-floors.json`, refuses an offer below it — a
  Supervisor's before downloading, as `InstallFailed`, its own update before it is staged — and
  says in a Supervisor's health when what it already runs lies below it. A `PUT` below the stored
  floor is answered `409`, and removing a floor on the Server lowers none a Client has kept. With
  PostgreSQL the Server adds the table `package_floors` at its first start; the release before
  runs on that schema. With the filesystem store the Server keeps them in
  `<data_dir>/package-floors.json`, which a Server of an earlier release refuses at startup as a
  file its layout does not name: move it away before going back to one. The Client's own update
  now also refuses a version that is not SemVer.
  **What to do:** nothing to upgrade. To withdraw old builds of a type, sign a floor above them
  and store it, as [the manual](docs/manual/tools.md#keeping-old-builds-off-the-fleet) shows. To
  take a host below a floor, stop its Client, remove that type's entry from
  `package-floors.json`, and start it.

### Changed

- **The UI colours as TOML only the Client's own configuration**
  ([SRV-ui-colours-with-shiki](docs/adr/SRV-ui-colours-with-shiki.md)). The core's UI chooses a
  grammar for `otelcol*`, the Client's own type and `fluent-bit` alone. An Agent of the one other
  type an earlier release also coloured as TOML is now shown as plain text, whichever Client build
  it reports through; a Server built with that Agent's kind colours it again. **What to do:**
  nothing; the text shown is the same.

### Fixed

- **A Collector that reports its components as a hash no longer trips the per-host rate limit.**
  The Collector's `opampextension` reports its available components as a hash and sends the map
  only when asked. The Supervisor Endpoint never asked, the Collector's Agent declared
  `ReportsAvailableComponents` on the hash alone, and the Server asked for the map on every reply,
  which the Agent answered with the hash again until the Server throttled the host. Now the
  Supervisor Endpoint asks the process for the map, the Agent declares the capability only once
  it holds the map, and the Server asks once per hash on a connection, and again only after the
  Agent reconnects or restarts. Either end alone stops the exchange, so a fleet may upgrade the
  Server and the Clients in either order.
  **What to do:** nothing. A Configuration that sets `reports_available_components: false` under
  `extensions.opamp.capabilities` to work around this can drop the setting.

- **A stop right after the Client starts ends it cleanly.** Its `SIGTERM` and `SIGINT` handlers
  were installed only once the task waiting for them first ran; a stop before that ended the Client
  by the signal itself. The handlers are now in place before the Client starts anything.

### Security

- **`service config` and `service install --interactive` copy only certificates beside the
  configuration**
  ([CLT-service-accounts-sysusers-network §11](docs/adr/CLT-service-accounts-sysusers-network.md)).
  The copy
  `server-ca.pem` is handed to the service's account, which owns the data root and could put a link
  where the file names its CA: a root-only file behind it was read and handed over. The copy now
  holds the CA file's certificates, encoded again, and a file that holds none is refused before
  anything is written. The configuration and the copy are written through the held data root, synced
  before the rename; a state directory an install creates beneath a root, and the `current` pointer
  it switches, are reached without following a link. Upgrade: nothing to do; a `server-ca.pem` that
  is no PEM certificate file fails the next `service config` with its name.

- **On Windows a first install runs the Client under its own virtual account, not `LocalSystem`**
  ([CLT-service-accounts-sysusers-network](docs/adr/CLT-service-accounts-sysusers-network.md)).
  `service install`, the MSI's included, registers `NT SERVICE\<product>` where no service is
  registered yet, so a Managed Process the Client starts itself no longer holds `LocalSystem`. A
  re-registration — every MSI upgrade — keeps the account the SCM holds, `LocalSystem` included.
  `--run-as LocalSystem` names it for a host whose agents need it, and every install under it
  warns. The install adds the account to no group: an agent that reads the Security event log or
  performance counters needs it in *Event Log Readers* or *Performance Monitor Users*, which the
  manual shows. Upgrade: nothing changes on a running host; `service install --run-as
  "NT SERVICE\<product>"` moves one off `LocalSystem`.

- **A Gateway rate-limits each host behind it as the Server limits a host**
  ([CLT-modes-and-gateway-bounds](docs/adr/CLT-modes-and-gateway-bounds.md)).
  The Server counts what a Gateway forwards in one aggregate for all the hosts behind it, so a
  single host speaking for many `instance_uid`s, or looping downloads or enrolment requests, could
  drain it and leave every other host behind that Gateway answered `Unavailable`. A Gateway now
  counts every downstream report, enrolment request and package download in a bucket of the host
  that sent it, an enrolling peer by its address and an IPv6 one by its /64, before it does
  anything else with it. Past the limit a report or an enrolment request is not forwarded and is
  answered `Unavailable` with a retry after 30 seconds, over a WebSocket that stays open, and a
  download is answered `429` with `Retry-After: 30`; the Gateway logs it once per host and minute
  with the count. The new `[gateway.rate_limit]` section of `supervisor.toml` sets
  `messages_per_sec` (default `10`) and `burst` (default `300`), the values the Server gives a
  host; `0` fails startup. **What to do:** nothing on upgrade. A host whose Agents legitimately
  send more through a Gateway than the defaults allow needs the section raised on each Gateway it
  reports through.

- **On Windows a Managed Process can no longer reach into the second service**
  ([CLT-service-accounts-sysusers-network](docs/adr/CLT-service-accounts-sysusers-network.md)).
  The second service's process kept the default security its account gives it, so a Managed
  Process under the same process account could open it to read its memory — what the Client sends
  it, the Supervisor Endpoint's token among it — run code in it, or duplicate its pipe handle and
  answer the Client in its place. As the first thing its program does, the second service now gives
  its process and every one of its threads a protected DACL that leaves the process account, and
  for the process the Client's account, only the right to ask about it and wait for it, and it does
  not listen while its process or a thread reads back otherwise. The Client holds the pipe server's
  process open while it asks the SCM, so a process id passed on in between no longer passes its
  check. **What to do:** nothing on upgrade. An administrator's tool that opens the second
  service's process, a debugger or a process explorer, has to run elevated.

- **A Gateway refuses a certificate whose serial is longer than 20 octets, as the Server does**
  ([CLT-modes-and-gateway-bounds](docs/adr/CLT-modes-and-gateway-bounds.md)). RFC 5280 allows a
  serial of at most 20 octets, and the Server's register and the revocation list every Gateway
  fetches are bounded on that length, so the Server already refused such a certificate; a Gateway
  admitted one its list could not name. A downstream peer presenting one is now answered `401` on
  `/v1/opamp`, on both transports, on the download route and on `/v1/package-floors`, and binds
  nothing. Only a foreign CA issues such a certificate. **What to do:** nothing on upgrade. A host
  behind a Gateway whose certificate has a longer serial was already refused by the Server directly;
  give it a certificate of the fleet's client CA.

## [0.7.0] - 2026-10-25

### Added

- **Managed Processes can run under a process account of their own**
  ([CLT-service-accounts-sysusers-network](docs/adr/CLT-service-accounts-sysusers-network.md)).
  `service install --process-account <account>` registers a second service,
  `<PRODUCT_NAME>-agents`, that runs under that account and starts every Managed Process, its
  version probe and a package's preflight on the Client's request, over a Unix socket on Linux and
  macOS and a named pipe on Windows that admit the Client's account alone. A Managed Process then
  reads neither the Client's key nor its own state, logs or environment, and cannot rewrite its own
  program. It is opt-in, for system services under systemd, launchd (macOS 13 or later) and the
  SCM; a re-registration keeps the account, and `--no-process-account` drops it, withdrawing what
  it was granted. The operator creates the account, never root and never the Client's, and on
  Linux and macOS gives it a primary group of its own whose one member is the Client's account; the
  Client runs under an account of its own, on Windows named with `--run-as`. **What to do:** to use
  it, follow [the manual](docs/manual/client.md#managed-processes-under-a-process-account). A grant
  an agent needs — a `sudoers` rule for Telegraf's `use_sudo`, the rights Icinga 2 needs on its
  directories, a systemd drop-in — then names the process account instead of the Client's. Before
  going back to a release without the second service, run `service install --no-process-account`.

### Changed

- **An Agent's type is always its Supervisor's**
  ([CLT-client-measures](docs/adr/CLT-client-measures.md)):
  the kind's type, the block's `service_name`, or the program's file name. A `service.name` a
  Managed Process reports — a Collector's `dist.name` among them — no longer decides which
  Configurations and Deployments reach its Agent; the Client names a differing one in a warning.
  **What to do:** a Collector whose `dist.name` differs from its program's file name now reports
  the file name. If your Configurations, Deployments or packages are made for the `dist.name`,
  set `service_name = "<dist.name>"` in its `[[supervisor]]` block before upgrading. A key a
  Managed Process states in both attribute lists is now reported among the identifying ones, so
  its `service.version` reaches the fleet view.

- **A Supervisor is never named after an entry the Client keeps in its state directory**
  ([CLT-service-accounts-sysusers-network §24](docs/adr/CLT-service-accounts-sysusers-network.md)).
  Where `supervisor_dir` is `state_dir`, a Supervisor named `instance-uid`, `config`,
  `packages`, `logs`, `gateway-packages` or `supervisors` took the Client's own entry of that name
  as its directory: removing the Supervisor deleted it, and a process account's group could read
  it. Such a name is now refused on every host, with a process account or without one: a
  `supervisor.toml` that carries one fails the Client's startup, naming the Supervisor and the
  entry, and an offered set that carries one is reported `FAILED` whole before anything stops. A
  Supervisor whose directory would be `state_dir` or hold it is refused the same way.
  **What to do:** on a host whose `supervisor_dir` is `state_dir`, rename a Supervisor of one of
  these names before the update, in `supervisor.toml` and in the set the Server offers; on any
  host, rename a Supervisor whose directory would be `state_dir` or hold it, or move
  `supervisor_dir`. Otherwise the Client does not start, or the set is reported `FAILED`. A
  renamed Supervisor registers as a new Agent. The default `supervisor_dir`,
  `<state_dir>/supervisors`, is not affected.

- **On Windows every `service install` stops both services first, and starts again what ran**
  ([CLT-service-accounts-sysusers-network §9](docs/adr/CLT-service-accounts-sysusers-network.md)),
  with a process account or without one, every MSI upgrade among them: the Client and
  its Managed Processes are stopped for as long as the install runs. What ran is recorded under
  `HKLM\SOFTWARE\<PRODUCT_NAME>\WithdrawalPending` before the stop, so an install that fails or an
  MSI that rolls back leaves both stopped until the next `service install` succeeds or
  `service start` starts them. `service install`, `uninstall`, `start` and `stop` run one at a time.
  **What to do:** schedule MSI upgrades as the short outage they are.

- **A package's `.tar.gz` members never land writable by group or others**
  ([CLT-service-accounts-sysusers-network §23](docs/adr/CLT-service-accounts-sysusers-network.md)),
  on every host: a member written `0777` or `0666` lands `0755` or `0644`.
  **What to do:** nothing, unless an agent relies on a group-writable file from its package; it
  then creates that file at run time.

- **On Linux and macOS a `service install` that changes an account stops both services first**
  ([CLT-service-accounts-sysusers-network §26](docs/adr/CLT-service-accounts-sysusers-network.md)):
  another `--run-as`, or a process account changed or dropped. It waits up to 60
  seconds for each, starts again what ran once it has succeeded, and leaves the services stopped
  if it fails, naming them. An install that changes no account stops nothing beyond what it did.
  **What to do:** after a failed install, `service start`.

### Fixed

- **An MSI upgrade no longer unregisters the services halfway**
  ([CLT-service-accounts-sysusers-network §10](docs/adr/CLT-service-accounts-sysusers-network.md)).
  The MSI stops and unregisters only on a real removal, never while a major upgrade
  removes the product it replaces.

- **A stop right after the second service starts ends it cleanly.** Its `SIGTERM` handler was
  installed only once it began to serve, after its socket was bound; a stop in between ended it by
  the signal itself and left the socket behind. The handler is now in place before the socket is
  bound.

### Security

- **The Client speaks only to the process its service manager runs as the second service**
  ([CLT-service-accounts-sysusers-network §19](docs/adr/CLT-service-accounts-sysusers-network.md)).
  Where a process account is registered, any Managed Process under it could replace the second
  service's socket, or on Windows create an instance of its pipe, and be told every program, its
  environment and the Supervisor Endpoint's token at the Client's next connection. Before it writes
  anything, the Client now reads the process at the other end and asks systemd, launchd or the SCM
  which process runs as the second service; any other is refused before the handshake, logged as
  an error naming the socket or pipe and its process id, and waited out as a second service that is
  down. On Linux the second service marks itself not dumpable, so no process of the process account
  attaches to it, reads its memory or takes its descriptors, and it does not listen while it is
  traced; it writes no core dump. **What to do:** nothing on upgrade. On Linux the Client asks
  systemd over its system bus, and on macOS reads `launchctl print`: where that fails, no Managed
  Process starts and the log says why. Should the log name a process that is not the second
  service, end that process and restart the second service, as
  [the manual](docs/manual/client.md#managed-processes-under-a-process-account) says.

- **A Gateway's bindings outlast its restart and end with their host's certificate**
  ([CLT-modes-and-gateway-bounds](docs/adr/CLT-modes-and-gateway-bounds.md)).
  A Gateway bound each `instance_uid` to the host of the first report for it only since it
  started, so after an update, a reboot or a crash any member host could report another host's
  Agent first and take it over; at its total of 1 000 000 bindings another host's idle binding
  gave way too. The bindings are now kept in `<state_dir>/gateway-packages/bindings`, written
  before the report that made one is forwarded, and give way only to another of the same host's.
  A host's bindings end once the latest certificate it reported under has expired or is revoked; a
  report under an expired certificate binds nothing. While that file cannot be read — a link, not
  `0600` or not the Client's on Linux and macOS, larger than 512 MiB, of an unknown version, or
  damaged before its last line — or cannot be rewritten at start, as on a full disk, the Gateway
  answers every Client behind it `503` and logs why, while its own Supervisors go on.
  **What to do:** nothing on upgrade; the first start writes the
  file. An Agent that moves to another host behind the same Gateway is refused there until the old
  host's certificate expires: revoke that certificate to free it at once. Should the Gateway
  refuse the file, follow [the manual](docs/manual/client.md#what-a-gateway-keeps-on-disk): remove
  it and restart the Client.

- **A repack carries nothing from outside its tree**
  ([OPS-operator-program-fleetctl](docs/adr/OPS-operator-program-fleetctl.md)).
  `opamp-fleetctl package fetch` resolves links inside the upstream tree alone: a link with an
  absolute target, or one that climbs above the tree's root, fails the repack, naming it, instead of
  packing files of the operator's host into the signed artifact. A pipe, socket or device in the
  tree fails it too, the walk stops as soon as the tree passes the 10 000-member cap, a link back to
  the tree's root is no longer packed as a second copy, and the names it reports are quoted.

- **Secrets are wiped from memory when they are dropped**
  ([SEC-client-secrets-kept-close](docs/adr/SEC-client-secrets-kept-close.md)):
  private keys, passwords, the bytes of a `bootstrap.p12` while it is read, the Supervisor Endpoint
  token,
  `[packages] archive_key` and the text of `supervisor.toml` where the Client rewrites it, on the
  Client, the Server and in `opamp-fleetctl`, and the Server's PostgreSQL password and S3 secret
  access key as `[database.postgres] password_file` and `[blobs.s3] secret_access_key_file` are
  read. What libraries keep, the key in `opamp::tls::Identity` and the copies `tokio-postgres` and
  `object_store` hold among it, is not wiped.

- **A Gateway holds a place upstream only for an Agent it carries**
  ([CLT-modes-and-gateway-bounds](docs/adr/CLT-modes-and-gateway-bounds.md)). A
  plain-HTTP Agent's place in the upstream pool now goes when its binding makes room for another,
  so a peer that polls under ever new `instance_uid`s holds no more places than its host's
  `max_carried_agents` bindings. An Agent whose binding gave way may be placed on another upstream
  connection when it reports again.

- **The audit record syncs what is queued together once**
  ([SEC-audit-records-chained](docs/adr/SEC-audit-records-chained.md),
  [SRV-state-stores-contract-pair §12](docs/adr/SRV-state-stores-contract-pair.md)).
  The Server synced
  the disk after every audit entry, so it recorded no more decisions a second than the disk
  synced, and a burst of them, such as refusals from many addresses, could fill the 10 000-entry
  channel and have every admission, CSR and operator act refused with `503` until it drained.
  Entries queued together, up to 1 024, are now written in one append and synced once. Each still
  counts as recorded only once it is synced, and a write that fails loses all of them, each counted
  in the next entry's `unrecorded_before`.

## [0.6.2] - 2026-10-24

### Security

- **An install acts only on a state directory an administrator named**
  ([CLT-installed-service-and-layout](docs/adr/CLT-installed-service-and-layout.md)).
  `service install` and `service config` run as root or an Administrator, on every package
  upgrade too, and took the state directory from `supervisor.toml`, a file the service's account
  may rewrite. A compromised Client could name any directory and have the next install hand it
  over (Linux and macOS: ownership; Windows: Modify) and write the enrolment's files into it. The
  state directory now comes from `--state-dir`, else from the existing service registration, else
  from `supervisor.toml` only beneath the data root or the layout root, else `<data root>/state`;
  a link or junction beneath a root is refused. On Windows the hand-over and the cut act on a link
  or junction itself, and a `supervisor_dir` outside the data root, the layout root and the state
  directory is no longer created or handed over by the install. **What to do:** upgrade. A host
  whose state directory lies outside the data root keeps the one its registration names; check
  that `service install` prints the one you chose, and name another with `--state-dir` if not. A
  first install whose `supervisor.toml` names a `state_dir` outside the roots needs `--state-dir`.
  On Windows, create a `supervisor_dir` outside the roots yourself.

- **No privileged install step follows a link the service's account placed**
  ([CLT-service-accounts-sysusers-network](docs/adr/CLT-service-accounts-sysusers-network.md)).
  `service install` and `service config`, which run as root or an Administrator, wrote, truncated,
  changed the mode of and re-owned files in the state directory and the layout root through a
  symbolic link, junction or hard link the service's account placed there — for example after the
  account deleted its own issued certificate to force a new enrolment — and so could be made to
  overwrite or re-own an arbitrary file. They now follow no such link, and the Client keeps its
  state through the same no-follow paths at run time. A state directory that is itself a symbolic
  link is refused at install and at start, a link at a file the Client writes there is replaced,
  a file with a second hard link is skipped and named, and on Windows a data or layout root that
  is a reparse point is refused. **What to do:** move such a directory to its real path, or name
  the real path with `--state-dir`, `--root` or `--data-root`, before upgrading.

- **A secret written as a multi-line TOML string is masked whole.** The effective configuration
  the Client reports carried the rest of an `archive_key = """…"""` or `'''…'''` value, and the
  Server stored it. Every value of `archive_key`, `bearer_token` and `password` is now masked
  whatever its spelling, every value of a leftover `[auth]` section is masked, and a configuration
  text that does not parse is reported as a placeholder.

### Fixed

- **An `rpm -U` beside a second installed instance no longer stops the Client.** The `.rpm`'s
  pre-removal took any count but `1` for a removal, so an upgrade while another instance of the
  package stayed installed stopped the Client and removed the unit the new package had just
  registered. Only `0` is a removal now.

## [0.6.1] - 2026-10-23

### Added

- **The Server ships as a container image**
  ([OPS-releases-glibc-floor-installers](docs/adr/OPS-releases-glibc-floor-installers.md)).
  Every release pushes `ghcr.io/mbrigl/opamp-fleet-server:<version>` for `linux/amd64` and
  `linux/arm64`: the Server binary the release built and checked for its version, on
  `gcr.io/distroless/cc-debian13:nonroot` pinned by digest, with no shell, running as UID and GID
  `65532`, its data directory the volume `/var/lib/opamp-fleet`, and `4320` and `4321` exposed on
  `0.0.0.0`. It carries no configuration, certificate, key or secret, so started with nothing
  mounted it refuses to start and names the missing `[tls]`. It is tagged with the exact version
  only after its build-provenance attestation verifies; there is no `latest` tag and no
  `HEALTHCHECK`. The release adds `server_<version>_linux_<arch>.cdx.json`, the SBOM of the binary
  in each image. **What to do:** to run the Server from the image, deploy it by the digest the
  release notes name, after `gh attestation verify oci://ghcr.io/mbrigl/opamp-fleet-server@<digest>
  --repo mbrigl/opamp-fleet --signer-workflow mbrigl/opamp-fleet/.github/workflows/release.yml`;
  mount the certificates, keys and secret files read-only and the data directory as a volume
  writable by UID `65532`, and probe `4320` over TCP. A Server built from source and run as before
  needs nothing. A script that downloads a release's `*.cdx.json` now also gets the Server's two.

- **The Server's records may live in PostgreSQL**
  ([SRV-state-stores-contract-pair](docs/adr/SRV-state-stores-contract-pair.md)).
  `[database] store = "postgres"` with a `[database.postgres]` section (`host`, `port`, `dbname`,
  `user`, `password_file`, optional `ca_file` and `tls`) keeps the Configurations, Deployments,
  Package records, Agents, Hosts, the certificate register, the revocation list, the bootstrap
  certificates with their PKCS#12 files and the enrolment window in one database instead of files
  under `data_dir`; the audit record and, with the filesystem blob store, the artifacts stay under
  `data_dir`. The connection is TLS 1.3 with the database's certificate and host name verified;
  `tls = false` is accepted to `127.0.0.1` or `::1` alone, and no `PG*` variable changes the
  connection. The Server applies its own schema at startup and holds a lock so one Server runs per
  database; it creates no database and no role. The default stays `"fs"`.
  **What to do:** nothing to keep a deployment running. To move to PostgreSQL, create the database
  and a role that may create tables in it, put the password into a file only the Server's account
  can read, stop the Server, copy the records with `server migrate-to-postgres --from <data_dir>
  --data-dir <new>`, point `data_dir` at the new directory, set `[database]`, and start it. Back up
  the database and `data_dir` together.

- **The Server's configuration may come from its environment**
  ([SRV-configuration-toml-and-environment](docs/adr/SRV-configuration-toml-and-environment.md)).
  Every key of `server.toml` can be set by a variable `FLEET_SERVER__` followed by the key's path,
  its segments joined by `__` and upper-cased — `FLEET_SERVER__REST__TLS__CERT_FILE` sets
  `[rest.tls] cert_file` — and the variable wins over the file. The value is TOML, and what is not
  TOML is a string. The Server logs the name of every key its environment set, never a value.
  Without `--config`, `FLEET_SERVER_CONFIG` names the file, and without either the Server reads
  `server.toml` in the working directory when it exists and otherwise starts from its defaults and
  its environment; `server pki status` reads the same configuration, and its `--config` is
  optional. `[rest.auth] basic_users_file` and `[telemetry_offer] headers_file` name a TOML file
  holding the `basic_users` or the `headers` table, the one way the environment reaches either.
  **What to do:** nothing to keep a deployment running. To configure a container without a file,
  set the variables; keep secrets in files and set their `*_file` keys to the paths.

- **Artifacts may live in an S3-compatible object store**
  ([SRV-state-stores-contract-pair](docs/adr/SRV-state-stores-contract-pair.md)).
  `[blobs] store = "s3"` with a `[blobs.s3]` section (`endpoint`, `bucket`, `region`, optional
  `prefix` and `ca_file`) keeps one object per artifact in that bucket instead of a file under
  `data_dir/blobs/`, streamed through the Server both ways over TLS 1.3. The endpoint is `https://`,
  `http://` only on the loopback. Credentials are `access_key_id` with `secret_access_key_file`, or
  the platform's workload identity; no `AWS_*` variable changes the endpoint, bucket or TLS. The
  Server creates no bucket, and copies every referenced artifact the bucket lacks from
  `data_dir/blobs/` at its first start on it, leaving the files in place. The default stays
  `"fs"`. **What to do:** nothing to keep a deployment running. To move the artifacts into a
  bucket, create it, set `[blobs]` and `[blobs.s3]`, and restart; once the Server has started on
  it, `data_dir/blobs/` may be removed — keep it until a backup of the bucket exists.

### Changed

- **A configuration file the Server is told to read has to exist**
  ([SRV-configuration-toml-and-environment](docs/adr/SRV-configuration-toml-and-environment.md)). A
  `--config` path that does not exist stopped nothing: the Server ran on its defaults. It now
  fails startup, naming the path, and so does one `FLEET_SERVER_CONFIG` names. A
  `FLEET_SERVER__…` variable that names no key, or holds a value of the wrong type, fails startup
  naming the variable, and so does one that sets `[rest.auth.basic_users]` or
  `[telemetry_offer.headers]`; a `basic_users_file` beside `basic_users`, or a `headers_file`
  beside `headers`, fails startup naming both. **What to do:** check that every `--config` names a
  file that exists, and that no `FLEET_SERVER__…` variable is left in the Server's environment
  that is not meant for it.

## [0.6.0] - 2026-10-20

### Added

- **A host behind a Gateway enrols through it**
  ([CLT-modes-and-gateway-bounds](docs/adr/CLT-modes-and-gateway-bounds.md)). A Gateway with
  `[gateway.tls] bootstrap_ca_file` admits a bootstrap certificate in its handshake and relays one
  thing for it: a plain-HTTP report carrying a certificate signing request with a bootstrap proof
  and nothing else. A WebSocket upgrade or any other report of such a peer is answered `403`, and
  it binds no `instance_uid`, is offered nothing and served no download. The Server decides the
  request as any enrolment — window, queue, the bootstrap certificate's share, approval, a new
  host — and lists it with the Gateway's host in place of a peer address, as `gateway` in
  `GET /api/v1/enrolments` and in every audit entry of it. The Gateway relays a request only when
  its bootstrap proof embeds the very certificate the peer presented in its handshake; one naming
  another certificate is answered `403` and logged. Enrolment requests through a Gateway never
  spend the aggregate its members are counted in. One whose bootstrap certificate a bootstrap CA
  of `[enrolment]` issued takes a token from that certificate's bucket, sized by
  `messages_per_sec` and `burst`, and one from the Gateway's enrolment aggregate, sized by
  `gateway_messages_per_sec` and `gateway_burst`; one whose certificate fails that check takes a
  token from the Gateway's bucket for unchecked enrolments alone, sized by `messages_per_sec` and
  `burst`, and is answered `BadRequest`. A throttled one is audited as `agent_rate.throttled`
  with `bucket` `bootstrap`, `enrolment` or `unchecked_enrolment`, naming the bucket that was
  empty. **What to do:** to let hosts
  behind a Gateway enrol, copy the Server's `[enrolment] bootstrap_ca_file` — the certificate,
  never its key — to the Gateway, name it as `[gateway.tls] bootstrap_ca_file`, and point those
  hosts at the Gateway with an `https://` endpoint. A CA that is in both `client_ca_file` and
  `bootstrap_ca_file` fails the Gateway's startup.

### Security

- **A signing request is read from exactly one PEM block**
  ([CLT-modes-and-gateway-bounds §18 and §21](docs/adr/CLT-modes-and-gateway-bounds.md)). The Server
  read one signing request with two PEM readers that can pick different blocks out of one crafted
  input: the proof was checked against one request and the key of another was signed. Every
  release from 0.5.0 to 0.5.5 is affected, in renewal: whoever held any client certificate and a
  renewal request another host had sent, while that host's certificate was still valid, obtained
  a certificate for that host over a key of their own, without approval. A Gateway sees every
  renewal request its members send and holds a client certificate, so a compromised or hostile
  Gateway is the most likely attacker. A request is now exactly one `CERTIFICATE REQUEST` block
  with a line break after its first boundary and before its last and nothing but whitespace
  around it, and everything is read from that one block; anything else is answered `BadRequest`
  and nothing is signed or queued. **What to do:** upgrade.

- **Through a Gateway a certificate is renewed only with a renewal proof**
  ([CLT-modes-and-gateway-bounds](docs/adr/CLT-modes-and-gateway-bounds.md)).
  Behind a Gateway the Server sees the Gateway's certificate. A signing request without a renewal
  proof was issued to the Gateway's host, so any member behind a Gateway could obtain a
  certificate with the Gateway's powers and use it directly against the Server. Such a request is
  now refused, nothing is signed, and the refusal is audited as `issuance.refused`. This Client
  always sends a proof. **What to do:** nothing for Clients of this project. A third-party OpAMP
  client behind a Gateway gets its next certificate by enrolling directly or from the operator.

- **A Gateway forwards a report only for an Agent of the host that sent it**
  ([CLT-modes-and-gateway-bounds](docs/adr/CLT-modes-and-gateway-bounds.md)).
  Until now any host behind a Gateway could report under another host's `instance_uid`, take
  over its route and receive its configuration and its certificate. The binding that already
  guarded downloads now guards every message: a report for an `instance_uid` bound to another
  host is dropped over WebSocket, answered `403` over plain HTTP, and logged. A host past
  `max_carried_agents` makes room among its own idle Agents and never takes another host's. A
  certificate without a host URI is bound
  under the host the Server derives for it, so its Agents stay bound across its first renewal.
  **What to do:** nothing. If a host was locked out of its own Agent, restart the Gateway; the
  real host's next report then binds it.

- **A connection-settings offer never moves a Client to plaintext**
  ([SEC-connection-settings-never-plaintext](docs/adr/SEC-connection-settings-never-plaintext.md)).
  An offer could move a Client to `ws://` or `http://` on the loopback, where whoever listens on
  that port became its Server, with no certificate to prove it. The Server now refuses a `ws://`
  or `http://` `[connection_offer] endpoint` at startup, the Client refuses such an offer and
  reports it `FAILED`, and a persisted plaintext endpoint that `supervisor.toml` does not name is
  not applied at startup. **What to do:** a `server.toml` whose `[connection_offer] endpoint` is
  `ws://` or `http://` no longer starts; set a `wss://` or `https://` endpoint or remove the key.
  A development setup on the loopback names its plaintext endpoint in `supervisor.toml`.

- **A Package version is SemVer, and a Supervisor never installs one below its high-water mark**
  ([PKG-versions-high-water-mark-floor](docs/adr/PKG-versions-high-water-mark-floor.md)).
  A compromised Server could move a Supervisor back to an old, validly signed build: by offering
  it under a version that cannot be ordered, such as `1.19`, or by purging the Supervisor and
  adding it back, which deleted the record its floor was read from. A Package version must now
  be SemVer on the Server (`400` otherwise), in `opamp-fleetctl package sign` (refused before the
  key is read) and on the Client. Each Client keeps the highest version it has installed per
  Agent type in `<state_dir>/package-high-water.json`, which no purge touches, and every
  Supervisor of that type refuses an offer below it. `package fetch` names the Package of an
  upstream `1.19` as `1.19.0`. The Client's own update keeps its own rules. **What to do:** a
  Server holding a Package under a version that is not SemVer starts, warns about each one, and
  writes nothing to it; such a Package is no candidate, and an upgraded Client refuses its offer.
  Republish its content under a SemVer version (`1.19` becomes `1.19.0`), sign it again and roll
  that out; an Agent whose installed record named the old version takes it as a first rollout.
  Scripts that create Packages under non-SemVer versions get `400`. To move a Supervisor to an
  older version on purpose, stop the Client, remove that type's entry from
  `package-high-water.json`, delete `installed-package.json` of every Supervisor of that type,
  and start the Client — or publish the old content under a new, greater version.

- **The Operator plane sends HSTS.** Every response carries `Strict-Transport-Security:
  max-age=31536000`, without `includeSubDomains`, so a browser that reached the plane once by its
  name never tries `http://` for it again, where an attacker on the network could answer and ask for
  the
  Basic credentials. **What to do:** nothing; the plane serves TLS on every address already.

- **A certificate serial is at most 20 octets.** `POST /api/v1/revocations` answers a longer serial
  `400`, and a certificate whose serial is longer is neither admitted nor registered, as RFC 5280
  allows no more. Every Gateway reads the revocation list within a bound that assumes this length,
  so megabyte-long serials could have pushed the list past it and left every Gateway admitting
  nobody. **What to do:** nothing; no certificate this Server or `opamp-fleetctl` makes has a
  longer serial.

- **A Managed Process states only its own `service.*` attributes**
  ([CLT-client-measures](docs/adr/CLT-client-measures.md)).
  What a Managed Process reported about itself was laid over the Supervisor's description for
  every key but its identity and name. A process running a command from its configuration could
  report another host's `host.name` or `host.id` and draw that host's Configurations, report
  another platform and be offered another machine's binary, report a `supervisor.kind.*` key and
  make every Agent of its host ambiguous, or overwrite an `[attributes]` entry such as `channel`.
  The Client now takes only the process's `service.*` attributes, never `service.instance.id`,
  `service.instance.name`, `service.namespace` while `service_namespace` is set, or a key
  `[attributes]` sets, and drops every other key it reports. A Collector's type and version still
  arrive; its own `agent_description.non_identifying_attributes`, its resource attributes and its
  own `host.name` no longer do. **What to do:** if a Selector matched an attribute that only a
  Collector reported, move that tag to a Server label, or to `[attributes]` for the whole host.

- **The Linux packages run the Client under its own account, and an upgrade keeps the account it
  finds**
  ([CLT-service-accounts-sysusers-network](docs/adr/CLT-service-accounts-sysusers-network.md)).
  Every packaged Linux host ran the Client, and every command a Server-delivered configuration
  names, as root. A host installed with `--run-as` went back to root at its next package upgrade,
  without a word, because the post-install re-registered without the flag. The `.deb` and the
  `.rpm` now create the system account `opamp-fleet` where it is missing (no password,
  `/usr/sbin/nologin`, home `/var/lib/opamp-fleet`) and run a first installation under it. A
  `service install` without `--run-as` keeps the account its unit or plist names; a unit that lost
  its account, on a data root an account owns, gets that owner back. A kept account that no longer
  exists stops the install before it writes anything, naming the unit. No package removal deletes
  the account. **What to do:** an existing root install stays root, and the account is created on
  it but unused. Move such a host with
  `sudo opamp-fleet service install --run-as opamp-fleet` and
  `sudo systemctl restart opamp-fleet`, after checking that its Agents work without root (GLPI
  Agent's inventory and Deploy, Telegraf inputs that need `sudo`, ports below 1024, logs readable
  only by `adm`). A file the service reads outside the data root must be readable by the account.

- **A third-party GitHub Action is pinned to a commit SHA**
  ([OPS-actions-pinned-to-commit-sha](docs/adr/OPS-actions-pinned-to-commit-sha.md)). The workflows
  that build, test and release the project ran `Swatinem/rust-cache` and `taiki-e/install-action`
  on their mutable `v2` tag, so whoever could move that tag chose what the next run executed,
  including the `cargo-deny` that gates every release. Both are now pinned to the commit of a named
  release, `# vX.Y.Z` beside it, and every pull request checks that the named tag still points to
  that commit. GitHub's own `actions/*` stay on their major tag. **What to do:** nothing; the
  release assets are unchanged by this.

- **Every release asset is attested, and every shipped program has an SBOM**
  ([OPS-releases-glibc-floor-installers](docs/adr/OPS-releases-glibc-floor-installers.md)).
  Until now `SHA256SUMS` proved only that a download matched the file beside it on the same
  release page. Every asset of a release, `SHA256SUMS` included, is now a subject of one SLSA
  build-provenance attestation, signed through Sigstore by the release workflow and recorded in
  its public log, and the workflow verifies each asset before the release is created. A release
  also carries nine more assets: one CycloneDX 1.5 SBOM per program and target,
  `supervisor_<version>_<os>_<arch>.cdx.json` (five) and
  `opamp-fleetctl_<version>_<os>_<arch>.cdx.json` (four), each listing the crates its binary is
  built from on that target; the `.deb`, `.rpm` and `.msi` of a stem are described by its
  archive's SBOM. **What to do:** verify a download with
  `gh attestation verify SHA256SUMS --repo mbrigl/opamp-fleet --signer-workflow
  mbrigl/opamp-fleet/.github/workflows/release.yml`,
  then `sha256sum -c --ignore-missing SHA256SUMS`; the same `gh attestation verify` checks any
  single asset. A script that downloads `supervisor_<version>_*` or `opamp-fleetctl_<version>_*`
  without an extension now also picks up the `.cdx.json`; select `.tar.gz`. No asset carries a
  code signature.

- **One bootstrap certificate holds at most a quarter of the enrolment queue**
  ([SEC-enrolment-bootstrap-or-token](docs/adr/SEC-enrolment-bootstrap-or-token.md)).
  Whoever held one bootstrap certificate could fill all 1024 places of the pending queue with
  requests for fresh keys, and every other host was refused until the window closed. The requests
  of one bootstrap certificate now hold at most `[enrolment] max_pending_per_bootstrap` places,
  256 by default; a request beyond that is answered `Unavailable`, and audited as
  `enrolment.refused` once per certificate and window. A re-sent request that already waits is
  never refused. **What to do:** nothing, unless one bootstrap certificate enrols more than 256
  hosts in one window: then approve them in batches, or set `max_pending_per_bootstrap` (1 to
  1024) in `[enrolment]`.

- **A bootstrap PKCS#12 password is 8 to 128 characters**
  ([SEC-enrolment-bootstrap-or-token](docs/adr/SEC-enrolment-bootstrap-or-token.md)).
  A leaked `bootstrap.p12` under a password of four characters opened offline within hours of GPU
  time, and whoever opened it could take places in the enrolment queue. `POST
  /api/v1/bootstrap-certificates` and the **Enrolments** tab now take 8 to 128 characters without
  a control character, and answer anything shorter `400`. **What to do:** choose a password of at
  least 8 characters for the next bootstrap certificate you issue, and update any script that
  issues one with a shorter password. A file issued before keeps the password it was issued under
  and opens with it.

### Changed

- **An enrolment request proves its bootstrap certificate**
  ([CLT-modes-and-gateway-bounds](docs/adr/CLT-modes-and-gateway-bounds.md)).
  The Client adds a bootstrap proof to every enrolment request: the bootstrap certificate it
  enrols with and a signature with its key over the requested key, about 1 KiB more in the
  request. The Server checks the proof and files the request under the certificate it names. On
  a direct connection that must be the certificate the connection presented; a request whose proof
  names another or does not verify, and one carrying a renewal proof beside it, is answered
  `BadRequest` and not queued. **What to do:** nothing. A Client of an earlier release, and a
  third-party OpAMP client, enrols as before without the proof.

- **An enrolling Client on `https://` sends its request alone, and a member does not enrol**
  ([CLT-modes-and-gateway-bounds](docs/adr/CLT-modes-and-gateway-bounds.md)). A Client that holds
  no certificate the Server issued and polls over `https://` now sends its certificate signing
  request as its only report, before the Server's first answer, and re-sends it at every poll until
  the certificate arrives. The Server refuses a request with a bootstrap proof over a member's
  certificate whose host is not marked as a Gateway, unless the proof names that very certificate,
  as a Client on a certificate an operator provisioned sends it; through a Gateway, a request with
  neither a renewal proof nor a bootstrap proof is refused naming both. **What to do:** nothing. A
  Client on a provisioned certificate whose request the Server refuses reports as a member again
  until an exchange fails.

- **A plain `service install` no longer returns a host to root**
  ([CLT-service-accounts-sysusers-network](docs/adr/CLT-service-accounts-sysusers-network.md)).
  Without `--run-as` a re-registration keeps the account the registration names. Root is chosen
  with `--run-as root`, which the unit records as `User=root`. The install prints the account and
  where it came from, and on every system registration under Linux and macOS, root included, hands
  both roots over to that account. **What to do:** a host you returned to root with a plain
  re-install while its data root still belonged to the account comes back up under the account at
  its next re-registration; run `sudo opamp-fleet service install --run-as root` to keep it root.
  Windows is unchanged: the SCM keeps the logon account it holds.

- **The Client writes its systemd unit itself**
  ([CLT-service-accounts-sysusers-network](docs/adr/CLT-service-accounts-sysusers-network.md)).
  `ExecStart=` now quotes every word, so a root holding a space, a `%` or a `$` names the right
  program. Every system unit carries `ProtectControlGroups=yes`; a unit running as root also
  carries `ProtectKernelTunables=yes`, `LockPersonality=yes` and `RestrictRealtime=yes`. Nothing
  that sets `no_new_privs` under an account is added, so `sudo` and setuid helpers keep working.
  **What to do:** nothing, the next upgrade rewrites the unit. A host that needs more or less puts
  it in a drop-in under `/etc/systemd/system/opamp-fleet.service.d/`, which no install touches. An
  archive install that only self-updates gets the new unit at its next `service install`.

### Fixed

- **A Host and its bindings end with its last valid certificate, and forgetting an Agent releases
  its binding**
  ([SRV-fleet-record-agents-hosts](docs/adr/SRV-fleet-record-agents-hosts.md)).
  A Host with a bound Agent was never removed, even long after its last certificate expired, and
  forgetting an Agent left its `instance_uid` bound, so the host register only ever grew. Each
  Host now records its valid until — the latest end of a certificate naming it that the Server
  issued or that the host presented — and a Host not marked as a Gateway is removed once it has
  passed, its Agents released. `DELETE /api/v1/agents/{instance_uid}` releases the Agent's
  binding, so whichever host reports it next binds it. Host files under `data_dir/hosts/` gain a
  `valid_until_ms` field; files without it still load, take the latest end the register holds for
  their Host, and stay until the host next connects when the register holds none. **What to do:**
  nothing. Forget an Agent only once it no longer runs, or accept that the next host reporting it
  takes it.

- **The audit record is written out before the Server exits.** Entries still queued for the audit
  writer at shutdown were lost with the process, without a trace in the record. The Server now
  waits up to five seconds for them after both planes have drained, and logs an error if they
  could not be written, or if the record was failing. The audit directory and a new audit file's
  name are synced when they are created, so a crash cannot take the file and the entries already
  synced into it.

## [0.5.5] - 2026-10-18

### Added

- **Two more looks for the UI:** a style combo chooses between the GitKraken look, a Carbon look —
  IBM's Carbon Design System as Würth Phoenix's NetEye wears it, Gray 100 with its purple — or a
  quiet look where colour says only state and selection. Beside it, three buttons choose light,
  dark or System, which follows the operating system's preference as it changes. The two are
  independent: a theme holds across every look. A first visit follows the system; a light or dark
  chosen before in this browser still holds.

- **Coloured effective configurations**
  ([SRV-ui-colours-with-shiki](docs/adr/SRV-ui-colours-with-shiki.md)). The
  Agents tab colours an Agent's effective configuration, in its cell and in the dialog, with the
  TextMate grammars VS Code uses, in the colours of the look and theme chosen: YAML for
  `otelcol*`, TOML for the fleet's own Client and Telegraf, INI for Fluent Bit; any other type stays
  plain. TOML table headers and keys and INI section headers take the same colours as YAML's keys
  and values, so the three languages look alike. The colouring runs in the browser from a script the
  Server serves itself as `/shiki.js`,
  so nothing is loaded from elsewhere and the page's policy is unchanged. Nothing to configure.

- **The UI can present a certificate of its own**
  ([SEC-tls13-transports-bounded](docs/adr/SEC-tls13-transports-bounded.md)). An
  optional `[rest.tls]` with `cert_file` and `key_file` gives the Operator plane — the UI, the REST
  API and its docs — a certificate of its own, for example from your organization's PKI, so browsers
  trust it without importing the fleet's server CA. The Agent plane keeps `[tls]`'s, and nothing
  changes for the Clients. Without the section the Operator plane serves `[tls]`'s as before, so no
  `server.toml` has to change. `server pki status` and the expiry warnings include it.

- **The Server checks package signatures, as feedback**
  ([PKG-signed-packages-and-delivery](docs/adr/PKG-signed-packages-and-delivery.md)). An optional
  `[packages] verification_key` in `server.toml` — the same hex public key the Clients hold —
  makes the Server check each entry's signature when it is written and when it starts, and the
  Packages tab and `GET /api/v1/packages` show it as `valid` or `invalid` (`unchecked` without the
  key, `missing` with none). An invalid signature is shown as a warning and kept; each Client's own
  check still decides what is installed. A malformed key fails startup.

- **Hosts, and a Hosts tab**
  ([SRV-fleet-record-agents-hosts](docs/adr/SRV-fleet-record-agents-hosts.md)). A Host is what a
  client certificate of this Server names: the Server writes it when you approve its enrolment, or
  at the first report of a provisioned certificate that names a host id, with the certificate's
  subject values. The new Hosts tab lists each Host — its name (the `host.name` its Client's own
  Agent reports, else the host id), its subject values, the Gateway mark, its valid certificates
  and when each ends, and its Agents — and marks a Gateway or revokes a Host's certificates from
  its row. Selecting a Host shows its Agents grouped by Client; for a Gateway, the Agents behind
  it. `GET /api/v1/hosts` adds `name`, `subject`, `approved_ms` and `agents`, and each Agent in
  `GET /api/v1/agents` names its `host`.

- **Selectors can match the Host's certificate, and a Client's own Agent labels its whole Client**
  ([SRV-fleet-record-agents-hosts](docs/adr/SRV-fleet-record-agents-hosts.md)). An Agent on a direct
  connection carries its Host's subject values as `fleet.host.country`, `fleet.host.state`,
  `fleet.host.locality`, `fleet.host.organization`, `fleet.host.site` (the organizational unit)
  and `fleet.host.organization_id`, which no Agent can report over; an Agent behind a Gateway
  carries none. A host certificate carries the values of the bootstrap certificate it enrolled
  with (see *A bootstrap certificate's subject* below). The labels of a Client's own Agent — the one
  reporting
  `supervisor.kind.*` — hold for that Client's Supervisor Agents below their own labels; behind a
  Gateway the Agents are grouped by the `host.id` (else `host.name`) they report, and a group with
  two Client Agents inherits nothing and is marked `ambiguous`. The Agents tab marks inherited
  labels. **What to do:** label a Client's own Agent once instead of each of its Agents.

### Changed

- **Every field of the UI's forms says whether it is required or optional.** A caption above
  each field names it and says *required* or *optional* in words — the placeholder that said it
  before vanished as soon as something was typed — and a required field is announced as such to
  screen readers. Nothing about what the Server accepts changed.

- **All of the Server's state lives under one data directory, and `server migrate` moves an
  installation there**
  ([SRV-state-stores-contract-pair](docs/adr/SRV-state-stores-contract-pair.md)).
  `server.toml` names `data_dir` (default `fleet-data`) instead of `config_dir` and `packages_dir`;
  a file still naming either fails the start, naming `server migrate`. Under it each domain has a
  directory of its own — `configurations/`, `deployments/`, `packages/`, `blobs/`, `agents/`,
  `hosts/`, `certificates/`, `bootstrap/`, `audit/` — beside `revocations.json` and
  `enrolment.json`, every directory `0700` and every file `0600`; anything else in it, or a file
  whose name disagrees with what it holds, fails the start naming the path. An artifact is kept
  once by its SHA-256 in `blobs/`, hashed again at every start, and deleted with the last entry
  naming it; identical artifacts count once against `max_total_package_bytes`. The audit is
  checked with `server audit-verify <data_dir>/audit`.
  **What to do**, once, with the Server stopped:
  1. Run `server migrate --config-dir <config_dir> --packages-dir <packages_dir> --data-dir <new,
     empty directory>` as the Server's account. It copies — the old directories stay as your
     backup — and prints what it carried, dropped and listed; it exits non-zero when it could not
     carry the register, the revocation list, the Hosts, the bootstrap certificates or the audit.
  2. In `server.toml`, remove `config_dir` and `packages_dir` and set `data_dir` to the new
     directory. Under systemd's `ProtectSystem=strict`, a `data_dir` outside the unit's
     `StateDirectory` needs a `ReadWritePaths=` line.
  3. Start the Server. Put each Configuration the migration listed into a Deployment, sign each
     entry it named unsigned, upload each artifact it dropped, and roll the Deployments out.
  4. Keep the old directories until you are satisfied, then delete them.
  The steps, and what the migration does with each kind of data, are in the Server's manual
  ([Upgrading to one data directory](docs/manual/server.md#upgrading-to-one-data-directory)).

- **The enrolment window and its queue survive a restart**
  ([SRV-state-stores-contract-pair](docs/adr/SRV-state-stores-contract-pair.md)).
  They are written to `enrolment.json` before the act that changes them is answered, so an open
  window stays open until its end and a host whose approval it had not collected yet is handed its
  certificate after the restart; a window whose end passed while the Server was down is closed
  when it starts. Opening the window, approving and rejecting answer `500` when that cannot be
  written, and change nothing.

- **A bootstrap certificate's subject names up to six values, and every host certificate issued
  from it carries them**
  ([SEC-enrolment-bootstrap-or-token](docs/adr/SEC-enrolment-bootstrap-or-token.md)).
  `subject` in `POST /api/v1/bootstrap-certificates` takes `country` (two upper-case letters, ISO
  3166-1 alpha-2), `state`, `locality`, `organization`, `organizational_unit` and
  `organization_identifier` (a customer or contract number); `organization` and
  `organizational_unit` are required, and a request without either is answered `400` naming it, so
  every Host names a customer and a site. The Enrolments tab has a field for each, marks the two
  required and offers the countries as a list. Approving an enrolment copies these values
  from the bootstrap certificate the host enrolled with into its host certificate, and every
  renewal carries them on, so its Agents carry them as `fleet.host.*`; the CSR's subject is never
  copied. `GET /api/v1/enrolments` lists the bootstrap certificate's values as the object
  `bootstrap_subject` and no longer lists the request's `subject`. An approval whose bootstrap
  certificate has a malformed subject — an attribute twice, a value of the wrong string type or
  length, a country that is not two upper-case letters, no organization or no organizational
  unit — is answered `409` naming the attribute,
  and nothing is signed; the queue lists such a request with `subject_refusal` giving that reason
  instead of `bootstrap_subject`, and the Enrolments tab shows it on the row. **What to do:** a
  script that reads `subject` or the text
  `bootstrap_subject` of `GET /api/v1/enrolments` reads the `bootstrap_subject` object instead.
  Host certificates issued before carry no values, and their Hosts have none until the host enrols
  again with a bootstrap certificate that names them. A bootstrap CA of your own PKI must write
  an organization and an organizational unit, the country as a `PrintableString` and every other
  value as a `UTF8String` or a `PrintableString`, each at most once; replace a bootstrap
  certificate that does not. A script that issues bootstrap certificates names `organization` and
  `organizational_unit` in every request.

- **Labels are part of the Agent's record, and forgetting an Agent removes them**
  ([SRV-fleet-record-agents-hosts](docs/adr/SRV-fleet-record-agents-hosts.md)). Labels follow an
  Agent the Server re-keys, and are gone with an Agent you forget; one that comes back starts with
  only what its Client Agent's labels give it. A label key
  starting `fleet.` is refused `400`, and a reported attribute starting `fleet.` is left out of what
  Selectors match and listed in `ignored_attributes` on the Agent. A label that cannot be written
  is answered `500`. **What to do:** nothing beyond `server migrate` (see *All of the Server's
  state lives under one data directory* above), which moves each Agent's labels into its record.

- **A Deployment carries Configurations, and is the one thing rolled out**
  ([SRV-deployments-and-pinned-rollouts](docs/adr/SRV-deployments-and-pinned-rollouts.md)). A
  Deployment holds any number of Configurations beside its Packages
  (`PUT|DELETE /api/v1/deployments/{name}/configurations/{configuration}`, or the Deployments
  tab), and one press of its rollout releases both: each Agent it claims gets the Package for its
  type and every Configuration that fits its type, and the hash gates send only what changed. A
  Configuration is content only — `{"body", "service_name", "role"}`; a `PUT` naming a `selector`
  is refused `400`, `GET` lists the Deployments holding each one, and an Agent in no Deployment is
  offered no Configuration. The per-Agent rollout takes an empty body or
  `{"deployment": "<the one that claims it>"}`; naming a Configuration or a Package is refused.
  A Deployment stays editable in every state: taking a Package out of a channel that released it
  is no longer refused. The fleet view shows per Configuration and for the Package what the next
  press would change, including what it drops (`change: "remove"`) and what the Agent keeps
  running because the press leaves it with no assignment (`change: "kept"`), and in
  `pending_deployment` the Deployment the press releases through when the assignment names
  another one. The Configurations tab edits
  content only; the Deployments tab holds the Selector, the Packages and the Configurations.
  **What to do:** `server migrate` (see *All of the Server's state lives under one data
  directory* above) drops each Configuration's Selector and lists it with the Selector it had.
  After the upgrade, put each Configuration into a Deployment whose Selector reaches the Agents it
  was aimed at — an Agent belongs to at most one Deployment, so a fleet-wide Configuration goes
  into every channel — and roll the Deployments out. An Agent keeps the Package it was released
  through a Deployment until then. Every Configuration an Agent was given was released without a
  Deployment, so the migration drops each Agent's Configuration pins and lists them per Agent; the
  Agent keeps running them until a Deployment holding them reaches it.
  `opamp-fleetctl package fetch` stores its default Configurations typed for their Collector, and
  `scripts/seed_test_configs.sh` puts each into a Deployment of that Collector's name.

- **Nothing an Agent's assignment pins can be deleted**
  ([SRV-deployments-and-pinned-rollouts](docs/adr/SRV-deployments-and-pinned-rollouts.md)). Deleting
  a Configuration, a Package or a Deployment that any Agent's assignment pins answers `409`, saying
  how many Agents pin it, where deleting a Configuration or a Package used to take it out of every
  assignment. A deleted Configuration or Package leaves every Deployment that held it. **What to
  do:** roll the Agents out through a Deployment without it — or forget them — and delete it then.

- **Every Configuration names its Agent type**
  ([SRV-deployments-and-pinned-rollouts](docs/adr/SRV-deployments-and-pinned-rollouts.md)).
  `service_name` is required: a `PUT /api/v1/configurations/{name}` without it, or with an empty
  one, is answered `400` naming it, and the Configurations tab marks the Agent type required. A
  Configuration reaches only the Agents of its Deployment that report that `service.name`; one
  without a type no longer reaches every Agent, and an Agent that reports no `service.name`
  receives no Configuration. A stored Configuration without a type stops the Server at startup,
  naming its file, and `server migrate` does not carry one: it lists it by name and leaves its file
  in the old directory. **What to do:** give every Configuration a type before the upgrade — save
  it again with `service_name` — and split content meant for several Agent types, a certificate
  bundle for instance, into one Configuration per type; one the migration listed, save again from
  its old file with a type.

- **A package's signature lives on its entry, not on the Deployment**
  ([PKG-signed-packages-and-delivery](docs/adr/PKG-signed-packages-and-delivery.md)). Sign each
  entry once, with `PUT /api/v1/packages/{agent_type}/{version}/entries/{os}/{arch}/signature`
  (`{"signature": "<hex>"}`) or on the Packages tab, where the signing-file import now lives too;
  every Deployment that holds the Package offers that signature. Uploading new bytes to an entry
  removes its signature, and a signature write on a Package rolled out to an Agent is refused
  (`409`) like any other change to its entries. The Deployment signature routes
  (`…/deployments/{name}/signatures/…`) answer `404`, the Deployment view no longer reports
  `signed_platforms`, and the Deployments tab only shows each entry's signature state. Signatures
  stored on a Deployment are not read any more. **What to do:** `server migrate` moves the
  signature the Deployments held onto each entry. An entry two Deployments held different
  signatures for is carried unsigned and named: sign it again, on the Packages tab (import the
  signed signing file there) or through the entry route — until then it is offered to nobody, and
  a rollout of a Deployment holding it is refused naming it.

- **A Client downloads packages only from its own Server's origin**
  ([PKG-signed-packages-and-delivery](docs/adr/PKG-signed-packages-and-delivery.md)). A path is
  resolved against the origin of its OpAMP endpoint; an absolute URL on any other origin, or a
  redirect off it, is refused before a byte is fetched and reported `InstallFailed` naming that
  origin.

- **The UI's look follows GitKraken Dark as GitKraken Desktop 12.6 ships it:** charcoal panels,
  GitKraken's blue for buttons and the selected row, and its purple for what is selected. Light
  follows GitKraken Light. The theme button and a browser's remembered choice work as before.

- **The enrolment queue names a request's bootstrap certificate by what it was issued for.** The
  Enrolments tab leads with its customer and site, then its serial and end, and marks a revoked
  one; the full subject, issue date and fingerprint are in the tooltip, so the only fingerprint
  beside a request is the key fingerprint you compare. The bootstrap-certificate list counts the
  requests waiting with each certificate.

### Removed

- **Issuing a bootstrap certificate without a password, and its key as PEM**
  ([SEC-enrolment-bootstrap-or-token](docs/adr/SEC-enrolment-bootstrap-or-token.md)).
  `password` is required in `POST /api/v1/bootstrap-certificates`: a request without it is
  answered `400` naming it, every bootstrap certificate is kept as a PKCS#12 file for download, and
  the answer never carries `private_key_pem`. The Enrolments tab requires the password, typed
  twice, and offers **Save bootstrap.p12** on every certificate; its **Save bootstrap.pem** and
  **Save bootstrap-key.pem** are gone, and the page holds no private key. **What to do:** issue
  bootstrap certificates with an organization, an organizational unit and a password, and download
  `bootstrap.p12`; where a host needs the pair as PEM, take it out of the file with
  `opamp-fleetctl pki p12-extract bootstrap.p12 --out <dir>`. A script that read
  `private_key_pem` downloads `GET /api/v1/bootstrap-certificates/{serial}/p12` instead;
  `scripts/seed_test_configs.sh --enrol` does so.

- **A Configuration's own Selector and its rollout route**
  ([SRV-deployments-and-pinned-rollouts](docs/adr/SRV-deployments-and-pinned-rollouts.md)).
  `POST /api/v1/configurations/{name}/rollout` answers `404`, and the Configurations tab has no
  Selector and no rollout press. **What to do:** aim through a Deployment and press its rollout
  (see *A Deployment carries Configurations* above); a script that calls the route or sends a
  `selector` has to change the same way.

- **Referenced package entries**
  ([PKG-signed-packages-and-delivery](docs/adr/PKG-signed-packages-and-delivery.md)). An entry is an
  uploaded artifact and nothing else: `PUT …/entries/{os}/{arch}/source`, its `url`, `sha256` and
  `headers`, and the Server's probe of the URL are gone (the route answers `404`), and the Packages
  tab takes files only. The Server sends no request for a package anywhere. **What to do:** before
  upgrading, upload every referenced artifact as a file to its
  entry (`opamp-fleetctl package fetch` does it for the agents it knows) and sign it; `server
  migrate` drops a referenced entry it still finds, naming it — upload that artifact afterwards.

- **`[packages] allowed_sources` in `supervisor.toml`**
  ([PKG-signed-packages-and-delivery](docs/adr/PKG-signed-packages-and-delivery.md)). There is no
  other download source than the Client's own Server, and a file that still names the key fails the
  Client's start, naming it. **What to do:** delete `allowed_sources` from every `supervisor.toml`
  before the Client is upgraded.

- **`advertised_url` in `server.toml`**
  ([PKG-signed-packages-and-delivery](docs/adr/PKG-signed-packages-and-delivery.md)). Every package
  is offered as a path the Client
  resolves against its own Server, and a Client downloads from no other host, so a URL naming a
  mirror reached no Client. A file that still names the key fails the Server's start, naming it.
  **What to do:** delete `advertised_url` from `server.toml` before the Server is upgraded.

### Fixed

- **The expiry warnings follow the certificate the Server serves.** The daily check read each
  certificate file anew, so a file replaced without a restart silenced the warning while the
  Server still served the old, ending certificate. It now judges what the Server read at startup,
  and says when a file holds another certificate than the one served: restart the Server to serve
  it ([OPS-operator-program-fleetctl §21](docs/adr/OPS-operator-program-fleetctl.md)).
- **An Agent that asks the Server for a new `instance_uid` keeps its labels**
  ([SRV-fleet-record-agents-hosts](docs/adr/SRV-fleet-record-agents-hosts.md)). The record moved to
  the new identity but its
  labels stayed under the old one, so after the next restart the Agent had none and fell out of
  the Deployment its labels put it in. Labels now live in the Agent's record and follow it.
  **What to do:** `server migrate` lists the labels it drops because no Agent record of their
  Instance UID exists — those are the leftovers; set them again on the re-keyed Agent.
- **A deleted Package leaves the Deployments that held it**
  ([PKG-signed-packages-and-delivery](docs/adr/PKG-signed-packages-and-delivery.md)).
  The Deployment kept the Package and its signatures, so the Deployment still passed the check for
  unsigned Packages, and a Package created again under the same type and version reappeared in it
  with the old signatures. **What to do:** nothing — `server migrate` drops such a name from its
  Deployment and lists it.

### Security

- **Revoking a bootstrap certificate withdraws the enrolment requests waiting with it.** Until
  now such a request stayed in the queue until the window closed, and approving it still signed a
  certificate for its key. The revocation now takes it out of the queue, and an approval of a
  request whose bootstrap certificate is revoked is refused (`409`) with nothing signed. The
  revocation's audit entry counts the withdrawn requests as `withdrawn_requests`
  ([SEC-admission-bootstrap-ca-optional §28](docs/adr/SEC-admission-bootstrap-ca-optional.md)).

## [0.5.4] - 2026-10-15

### Added

- **A bootstrap certificate as one file under a password**
  ([SEC-enrolment-bootstrap-or-token](docs/adr/SEC-enrolment-bootstrap-or-token.md)).
  Issued with a `password` — in the Enrolments tab, typed twice — the Server hands out no PEM key:
  it keeps `bootstrap.p12`, the certificate and its key encrypted under that password, and offers it
  for download (`GET /api/v1/bootstrap-certificates/{serial}/p12`, **Save bootstrap.p12**) until the
  certificate ends or is revoked. The password is 4 to 128 characters
  ([SEC-enrolment-bootstrap-or-token](docs/adr/SEC-enrolment-bootstrap-or-token.md))
  and is kept nowhere.
  A short password is quick to break offline should the file leak; an operator's approval of each
  enrolment request is then what stands in the way. Each download is audited as
  `enrolment.bootstrap_p12_downloaded`. Without a password nothing changes.
- **The Client enrols with a `bootstrap.p12`.** `service install` finds it beside its program, and
  the questionnaire takes a `.p12` path, asking its password with input hidden. Without a terminal,
  `--bootstrap-password-file <file>` gives the password; an install that would take a
  `bootstrap.p12` without it stops before writing anything.
- **`service install --fleet-files <dir>`** looks for the fleet's files in that directory instead of
  beside the program — what a host installed from a `.deb` or `.rpm` needs to enrol from a script:
  install the package, then run `service install --endpoint <URL> --fleet-files <dir>` and approve
  the request.

- **A revoked bootstrap certificate can be deleted from the list**
  ([SEC-enrolment-bootstrap-or-token §7](docs/adr/SEC-enrolment-bootstrap-or-token.md)):
  **Delete** in its row of the Enrolments tab, or `DELETE /api/v1/bootstrap-certificates/{serial}`.
  The entry and any `bootstrap.p12` go; the revocation stays, so the certificate is still refused. A
  valid certificate is not deleted.
- **`opamp-fleetctl pki p12-extract <bootstrap.p12> --out <dir>`**
  ([OPS-operator-program-fleetctl](docs/adr/OPS-operator-program-fleetctl.md)) writes
  the file's certificate as `bootstrap.pem` and its key, unencrypted and owner-only, as
  `bootstrap-key.pem`: the pair a Client's install takes, without OpenSSL. The password is asked
  for with input hidden, or read from the first line of `--password-file`; neither file is
  overwritten.

### Security

- **A Windows `service install` takes the default data root over.** `%ProgramData%\<product>`
  and everything in it now belong to the Administrators, and every right in it that the install
  does not grant is removed — a directory a local user created there before the install included;
  a `--run-as` account is granted its rights again by the same install. A `supervisor_dir` outside
  the data root and the state directory that the install creates is cut off from inherited rights
  and granted to the `--run-as` account, as a state directory outside the data root is; one that
  already exists is left as it is, and the install warns about it. **What to do:** restrict such an
  existing `supervisor_dir` to LocalSystem, the Administrators and the service account yourself.
- **rustls 0.23.46**, for RUSTSEC-2026-0346 to -0349. None of the four is reachable in this build:
  it enables no `brotli` certificate compression, uses no Encrypted Client Hello and no session
  store of its own, and its *ring* provider offers no post-quantum hybrid group to be downgraded
  from. **What to do:** nothing beyond the upgrade.
- **Release builds check integer overflow.** An arithmetic overflow in the Server, the Client or
  `opamp-fleetctl` panics instead of wrapping into a wrong value. **What to do:** nothing.
- **The Server's systemd unit in [the setup guide](docs/manual/setup.md) is sandboxed**: no new
  privileges, no capabilities, a read-only file system but for its state directory, and no access
  to home directories, devices or kernel settings. **What to do:** a unit copied from an earlier
  guide can take the new lines; a `config_dir` or `packages_dir` outside
  `/var/lib/opamp-fleet-server` then needs a `ReadWritePaths=` line naming it.
- **A client certificate past its end is refused on every request**, not only in the TLS
  handshake: a kept-alive HTTP or HTTP/2 connection gets `401` on `/v1/opamp` and on the download
  route once its certificate has expired
  ([SEC-admission-bootstrap-ca-optional](docs/adr/SEC-admission-bootstrap-ca-optional.md)).
  **What to do:** nothing; a Client that renews on time never meets it.
- **A peer is a fleet member only when its certificate verifies against a client CA's key**, not
  when its issuer merely carries a client CA's name. **What to do:** nothing.
- **A revocation is on disk before it is answered**: the Server syncs the file and its directory.
  **What to do:** nothing.
- **A report refused at `max_agents` binds no `instance_uid` to its host**, and the host register
  forgets a host that holds no valid certificate, no Agent and no Gateway mark. **What to do:**
  nothing.
- **The Operator plane answers with security headers**: a Content-Security-Policy that forbids
  framing and runs only the UI's own scripts, `X-Frame-Options: DENY`, `nosniff`, `no-referrer`
  and `Cache-Control: no-store` on `/api/v1`. **What to do:** nothing, unless a proxy in
  front adds headers of its own that conflict.
- **A body-less `POST` whose `Origin` is not the plane's own is refused** (`403`) when the browser
  sends no Fetch Metadata. **What to do:** a TLS-terminating proxy in front keeps the `Host` the
  browser sent.
- **A package source is checked before it is probed**, so a URL the Server refuses never receives
  its headers, and the probe refuses an IPv6 address that carries a blocked IPv4 one (NAT64, 6to4,
  IPv4-compatible) and AWS's `fd00:ec2::254`. **What to do:** nothing.
- **An upload still arriving counts against `max_total_package_bytes`**: one that would take the
  store past it is answered `507` while it streams, and an upload that ends without being stored
  leaves no file behind. **What to do:** nothing.
- **One password check at a time per address on the Operator plane** (an IPv6 address by its
  /64): a second sign-in from the same address waits for the first. Behind a proxy every
  operator shares one address, so first sign-ins are checked one after another. **What to do:**
  nothing.
- **Refused requests cannot crowd out the audit record** (SEC-audit-records-chained): refusals
  are counted per peer before they are queued and hold at most half of the queue, so admissions and
  operator acts are still recorded under a flood. **What to do:** nothing.
- **A Gateway reads the revocation list within 128 MiB** (CLT-modes-and-gateway-bounds,
  SEC-admission-bootstrap-ca-optional). A larger list is refused as unreadable, and a Gateway that
  holds no list younger than 300 s admits nobody. The bound holds every list the Server names with
  up to eight client CA subjects and serials of the length RFC 5280 allows. **What to do:** keep
  `client_ca_file` to eight certificates or fewer, and revoke only serials of real certificates.
- **A Gateway frees what it kept for an Agent once that Agent is gone**: a departed socket's pool
  places and routes, and the route of an exchange that ends without its reply. A plain-HTTP
  Agent's pool place still lasts until its upstream connection drops. **What to do:** nothing.
- **A delivered Supervisor block is held to more of CLT-supervisor-set-and-log-level §5's
  rule.** The
  clause refuses, whatever `[supervisors] delivered_env` allows, a variable that steers which code a
  program loads and a value pointing where the Server delivers files no one signed. Beyond the names
  and placeholders the clause lists, the Client now applies that rule to `PATHEXT`, `COMSPEC`,
  `NODE_PATH`, `PYTHONHOME`, `PERLLIB`, `PERL5DB` and `RUBYLIB`, and to a new or changed value that
  starts with a path under the Supervisors' root. A value the running block already carries still
  passes. **What to do:** an offered set that brings such a variable or value is refused whole;
  write it into the host's `supervisor.toml` by hand instead.
- **A `.tar.gz` package is decompressed no further than its bound**
  (PKG-signed-packages-and-delivery): the members' 2 GiB plus 64 MiB for the tar's own headers, GNU
  long names and PAX records. Memory is not bounded per record below that: the tar parser holds a
  single long-name or PAX record in memory whole, up to the same bound. **What to do:** nothing; a
  real release stays far below it.

## [0.5.3] - 2026-10-13

### Removed

- **The Supervisor kinds `icinga2`, `glpi` and `telegraf`** are no longer in the Client, and
  `opamp-fleetctl package fetch` no longer offers `--agent icinga2`, `glpi-agent` or `telegraf`.
  A `[[supervisor]]` block of one of these types is an unknown type now: the Client refuses to
  start on it, and a Supervisor set the Server delivers with one is refused. **What to do:** before
  upgrading, remove those blocks from `supervisor.toml` and from every Supervisor set on the Server.
  An agent that has to stay under management runs under a `command` block instead.

## [0.5.2] - 2026-10-13

### Added

- **`opamp-fleetctl package fetch --cacert <file>`** uploads to a Server whose certificate a
  fleet's own CA signed — for a fleet made with `pki init`, its `server-ca.pem`. Without it, such a
  Server was refused with `invalid peer certificate: UnknownIssuer`, since only the system's roots
  were trusted. The CA replaces those roots for the calls to the Server alone; downloads from
  upstream keep them.
- **A whole Package signed in one go**
  ([PKG-signed-packages-and-delivery](docs/adr/PKG-signed-packages-and-delivery.md)).
  The Packages tab lists each entry with its size and full SHA-256 and downloads the Package's
  **Signing info** (`opamp-fleet-signing-v1`); `opamp-fleetctl package sign --signing-info <file>`
  signs every entry from its hash, without the artifacts; the Deployments tab imports the signed
  file into the Deployment's signatures. The tool checks the hashes against nothing: compare them
  with upstream's checksums or `package sha256` over the files before signing.
- **Bootstrap certificates issued and revoked from the Enrolments tab**
  ([SEC-enrolment-bootstrap-or-token](docs/adr/SEC-enrolment-bootstrap-or-token.md)).
  The tab issues a bootstrap certificate for a customer (O) and site (OU) and lists the valid ones
  with a **Revoke** press; the row of each certificate issued in the open page offers its pair as
  `bootstrap.pem` and `bootstrap-key.pem` until the page is reloaded or closed. Each
  waiting request names the bootstrap certificate it carries by customer, site, serial and end;
  `GET /api/v1/enrolments` carries the serial as `bootstrap_serial`.

### Changed

- **The Client's install takes the fleet's files it finds beside its program**
  ([CLT-installed-service-and-layout](docs/adr/CLT-installed-service-and-layout.md)).
  `service install` looks in its program's directory for `server-ca.pem`, `bootstrap.pem`,
  `bootstrap-key.pem` and `package-signing-key.pub`. `--interactive` offers them as the answers;
  `--endpoint` copies the CA and writes the verification key, and an install without
  `--interactive` enrols with a bootstrap pair it finds and waits for the operator's approval.
  **What to do:** nothing; to use it, copy the four files beside the program before installing.
  An installer run from a directory that holds a bootstrap pair now waits for an approval.
- **`pki init` makes the package signing key too.** Next to the server CA it writes
  `package-signing-key.pk8` and its public half, `package-signing-key.pub`, into `--offline-dir`,
  and `supervisor.toml.fragment` names that public half as `[packages] verification_key`, so a
  Client set up from the fragment takes signed packages from the start. `package keygen` remains
  for a fleet set up otherwise or to replace the key. **What to do:** nothing; a fleet that has a
  key keeps it.
- **Breaking: every certificate is named by its product and its role, with your organization**
  ([OPS-operator-program-fleetctl](docs/adr/OPS-operator-program-fleetctl.md)).
  `opamp-fleetctl pki init` and `pki bootstrap-ca` take `--product` (default `OpAMP Fleet`) in
  place of `--fleet`, and `--organization` and `--organizational-unit` for an O and an OU: the CAs
  are `<product> Server CA`, `Client CA` and `Bootstrap CA`, the server certificate
  `<product> Server Certificate` with its names in the SAN alone. `pki server-cert` carries the
  server CA's O and OU, and its own flags replace either. The Server names the certificates it
  signs from their CA, ` CA` turned into ` Certificate`: a host certificate carries that common
  name and nothing of its request, a bootstrap certificate that and the O and OU asked for. It
  refuses to start on a client CA or bootstrap CA whose certificates' name would exceed 64
  characters. `scripts/dev-pki.sh` names its set `OpAMP Fleet Dev`, `O=Development`. **What to
  do:** replace `--fleet` with `--product` in scripts. Existing CAs keep working; their
  certificates are named from them, `opamp-fleet client CA` giving `opamp-fleet client
  Certificate`.
- **Breaking: the Server issues bootstrap certificates, and the bootstrap CA lives a year**
  ([SEC-enrolment-bootstrap-or-token](docs/adr/SEC-enrolment-bootstrap-or-token.md),
  [OPS-operator-program-fleetctl](docs/adr/OPS-operator-program-fleetctl.md)).
  With `[enrolment] bootstrap_ca_key_file` set, `POST /api/v1/bootstrap-certificates` issues a
  bootstrap certificate with the organization and unit an operator names — the customer and the
  site, say — and a common name the Server sets, for 10 days or up to 90, and hands out its private
  key in that answer
  only; `GET /api/v1/bootstrap-certificates` lists the valid ones, each revocable by its serial,
  and every issuance is recorded as `enrolment.bootstrap_issued`. The approver sees the subject on
  every enrolment request it carries. `opamp-fleetctl pki init` now puts the bootstrap CA and its
  key into `--server-dir`, makes no bootstrap certificate, and gives the bootstrap CA 365 days
  (`--bootstrap-ca-days`) while `--ca-days` sets the server CA's and the client CA's;
  `pki bootstrap-cert` and `init --bootstrap-days` are gone, and `pki bootstrap-ca` makes a new
  bootstrap CA to replace the Server's. `pki status --offline-dir` lists the server CA alone.
  `scripts/seed_test_configs.sh --enrol` now asks the Server for the development Client's
  bootstrap pair before it opens the window, so start the Client while it waits. **What to do:**
  nothing for enrolment to keep working. To issue from the Server, copy the bootstrap CA's key
  from the offline directory to the Server host and name it in `[enrolment]
  bootstrap_ca_key_file`; replace a script that calls `pki bootstrap-cert` with the route.
- **A Deployment is made and signed in one form.** The Deployments tab lists every binary of each
  Package it holds, with platform, size and full SHA-256, and gives each unsigned one a signature
  field. A new Deployment takes its Packages and signatures with **OK**. **Import signing file**
  matches each signature to the binary with its platform and SHA-256 and skips one whose hash
  differs; the free-text signature fields are gone.
- **Breaking: the build's product variables are named for the product**
  ([OPS-cargo-decides-product-version §1 and §4](docs/adr/OPS-cargo-decides-product-version.md),
  [CLT-installed-service-and-layout §2](docs/adr/CLT-installed-service-and-layout.md)).
  `OPAMP_FLEET_PRODUCT_NAME` is now `OPAMP_PRODUCT_NAME`, `OPAMP_FLEET_PRODUCT_DISPLAY_NAME` is
  `OPAMP_PRODUCT_TITLE` and `OPAMP_FLEET_VERSION` is `OPAMP_PRODUCT_VERSION`; the version the build
  resolves is emitted as `OPAMP_PRODUCT_RELEASE`. The old names are no longer read: a build that
  still sets one gets the default product name, title or version without a word. **What to do:**
  rename the variables in every script or pipeline that builds a variant or states a version.

## [0.5.1] - 2026-10-12

### Added

- **The fleet's certificates without `openssl`, and a warning before one ends**
  ([OPS-operator-program-fleetctl](docs/adr/OPS-operator-program-fleetctl.md)).
  `opamp-fleetctl pki init` makes the server CA, the client CA and the bootstrap CA, the Server's
  certificate and a bootstrap certificate valid for 10 days, split into a directory for the Server
  host and one that stays offline, with `server.toml` and `supervisor.toml` fragments naming them.
  `opamp-fleetctl pki server-cert` and `pki bootstrap-cert` make the next server or Gateway
  certificate and the next bootstrap certificate from the offline CAs; `opamp-fleetctl pki status
  --offline-dir <dir>` and the Server's `pki status --config <server.toml>` list when each
  certificate ends, with an exit code for monitoring. The running Server warns,
  logs and records `pki.expiring` 30 days before its own certificate or a CA it depends on ends,
  and `pki.expired` once one has. `scripts/dev-pki.sh` no longer needs `openssl`; its development
  Client enrols with the bootstrap certificate, and `scripts/seed_test_configs.sh --enrol`
  approves it. **What to do:** nothing for an existing fleet, whose certificates keep working. A
  development set made before is replaced by deleting `.dev-pki/` and running the script again.

- **Admitted Agents are rate-limited per host**
  ([SEC-tls13-transports-bounded](docs/adr/SEC-tls13-transports-bounded.md)).
  Every OpAMP message and every package download takes a token from the bucket of the host the
  certificate names — for a host marked as a Gateway, from the bucket of the Agent the message names
  and from the Gateway's aggregate. A message past the limit is answered `Unavailable` with
  `retry_info` of 30 seconds and is not processed; a download past it is answered `429` with
  `Retry-After: 30`. Each refusal is recorded as `agent_rate.throttled`. `[agent_rate_limit]` sets
  `messages_per_sec` (10), `burst` (300), `gateway_messages_per_sec` (500) and `gateway_burst`
  (10 000); `0` is refused. **What to do:** nothing at the defaults. A fleet whose offered
  `heartbeat_interval_secs` is short raises `messages_per_sec`; the Server warns at startup when
  one host cannot report for 256 Agents at that interval.
- **Remote configuration can be switched off per Supervisor**
  ([CLT-supervisor-set-and-log-level](docs/adr/CLT-supervisor-set-and-log-level.md)).
  `[supervisors] remote_config_disabled` in `supervisor.toml` lists Supervisor names whose Agents
  declare neither `AcceptsRemoteConfig` nor `ReportsRemoteConfig` and run only on the files placed
  in `<supervisor_dir>/<name>/config/`. A delivered block brings a listed Supervisor no `args`,
  `version_args` or `env`, whatever `delivered_args` and `delivered_env` allow. At its next start a
  listed Supervisor deletes its stored `remote-config.pb` and the unchanged files that
  configuration wrote, and keeps every file edited or added on the host. A value outside the name
  grammar fails startup. **What to do:** nothing unless you want it. Before listing a Supervisor,
  place the configuration it should run in its `config/` directory; before switching one back on,
  move anything there you want to keep, since the first delivered configuration replaces every
  file in it.
- **A host can keep its Supervisor set from the Server**
  ([CLT-supervisor-set-and-log-level](docs/adr/CLT-supervisor-set-and-log-level.md)).
  `[supervisors] server_manages_set = false` in `supervisor.toml` builds the Client's own Agent
  without `AcceptsRemoteConfig` and `ReportsRemoteConfig`, so the Server offers it no Supervisor
  set; one that arrives anyway is ignored and logged once per hash. Every other capability stays,
  self-update included. The `[[supervisor]]` blocks in the file are then the operator's alone. At
  its next start the Client deletes the `remote-config.pb` in its `state_dir` and the unchanged
  entry copies in `<state_dir>/config/`. Together with `remote_config_disabled`, the Server can no
  longer bring a listed agent back under another name. **What to do:** nothing at the default
  `true`. Before switching it off, review the `[[supervisor]]` blocks, since a set the Server
  delivered earlier may have written some of them; switching it back on lets the first released
  set replace every block.
- **A Gateway delivers uploaded packages to the Clients behind it**
  ([PKG-signed-packages-and-delivery](docs/adr/PKG-signed-packages-and-delivery.md)). When it relays
  an offer of an artifact the Server hosts, the Gateway fetches it once with its own certificate,
  checks its SHA-256 against the offer, and serves it on its own listener at the path the offer
  names, only to a host whose Agent it relayed that offer to; everything else is answered `404`. It
  holds the artifacts in `<state_dir>/gateway-packages`, emptied at startup and bounded by
  `[gateway] package_cache_bytes` (10 GiB; `0` is refused). An artifact larger than that is not
  delivered through the Gateway. While the Gateway is still fetching, a request is answered `503`
  with `Retry-After: 30`. Referenced artifacts are fetched from their host directly as before. With
  the Server's `advertised_url` set, uploaded artifacts are not delivered behind a Gateway at all.
  **What to do:** mark the Gateway's host as a Gateway on the Server if it is not yet, leave
  `advertised_url` unset in a fleet with Gateways, and give the Gateway's `state_dir` room for the
  cache.
- **A download waits out `Retry-After` from the Server's own origin**
  ([PKG-signed-packages-and-delivery §47](docs/adr/PKG-signed-packages-and-delivery.md)). A `429` or
  `503` with `Retry-After` in seconds — the Server's rate limit, or a Gateway still fetching — is
  waited out, each wait at most 60 seconds and all waits of one download at most 30 minutes, before
  the download is reported failed. **What to do:** nothing.
- **Every `Unavailable` names the Agent it answers**
  ([SEC-tls13-transports-bounded §46](docs/adr/SEC-tls13-transports-bounded.md)):
  the Agent-record ceiling, a certificate request held back for its audit record, the full enrolment
  queue and the closed enrolment window now carry the message's `instance_uid`, so the Client and
  a Gateway route the reply to its Agent and the Agent waits as told.
- **A refused request for the Gateways' revocation list is recorded**
  ([SEC-audit-records-chained §1](docs/adr/SEC-audit-records-chained.md)):
  a member
  whose host is not marked as a Gateway leaves a `gateway_list.refused` line naming its host.
- **`Unavailable` tells the Agent when to retry**
  ([SEC-enrolment-bootstrap-or-token §14](docs/adr/SEC-enrolment-bootstrap-or-token.md),
  [SEC-audit-records-chained §5](docs/adr/SEC-audit-records-chained.md)): a full
  enrolment queue, the Agent-record ceiling and a certificate request held back while the audit
  record cannot be written are answered with `retry_info` of 30 seconds; the last was answered
  `BadRequest`, which told the Agent to give up.
- **A certificate names its host, and a host speaks only for its own Agents**
  ([SEC-enrolment-bootstrap-or-token §17](docs/adr/SEC-enrolment-bootstrap-or-token.md),
  [SEC-admission-bootstrap-ca-optional §12](docs/adr/SEC-admission-bootstrap-ca-optional.md), and
  [CLT-modes-and-gateway-bounds §18](docs/adr/CLT-modes-and-gateway-bounds.md)). Every certificate
  the Server signs carries `urn:opamp-fleet:host:<id>`; a connection
  reporting for an Agent another host reported first is re-keyed, and a host holds at most three
  valid certificates. A Client's renewal proves, with its current key, which certificate it renews.
  `GET /api/v1/hosts` lists the hosts, and `PUT /api/v1/hosts/{host}/gateway` with
  `{"gateway": true}` marks a Gateway, whose certificate then speaks for any Agent. **What to do:**
  mark each Gateway once its certificate has been renewed; until then the first Agents it carries
  are bound to it.

- **The Supervisor Endpoint admits only the process its Supervisor started**
  ([CLT-modes-and-gateway-bounds](docs/adr/CLT-modes-and-gateway-bounds.md)). Every
  Managed Process finds a token in `OPAMP_SUPERVISOR_TOKEN`, and the endpoint answers any
  connection without `Authorization: Bearer <token>` with `401`. **What to do:** add
  `headers: { Authorization: "Bearer ${env:OPAMP_SUPERVISOR_TOKEN}" }` to the `opampextension`'s
  `server.ws` in every Collector configuration that reports through the endpoint.

- **An audit record of every security decision**
  ([SEC-audit-records-chained](docs/adr/SEC-audit-records-chained.md)):
  admissions and
  refusals, enrolment, issuance, revocation and the sessions it ends, operator acts with the
  operator's name, and package outcomes, as JSON lines in `config_dir/audit/`, each
  chained to the one before by its hash. `server audit-verify <dir>` checks the chain. A Server
  that cannot write the record admits no one and runs no operator act until it can. **What to
  do:** keep `config_dir/audit/` on a disk with room for `[audit] max_file_bytes` times
  `keep_files` (1 GiB by default), and copy it off the host if an intruder must not be able to
  rewrite it unseen.

- **`server.toml` holds no credential that authenticates on its own**
  ([SEC-admission-bootstrap-ca-optional §21](docs/adr/SEC-admission-bootstrap-ca-optional.md)).
  An
  operator's
  Basic password in `[rest.auth]` is listed as an Argon2id hash; `server hash-credential --basic`
  makes the entry. **What to do:** before upgrading, replace every password in `[rest.auth]` with
  the entry `hash-credential --basic` prints; a Server with a password in clear refuses to start,
  naming the entry.

- **A Server-delivered `[[supervisor]]` block brings nothing that reaches past the package
  signature**
  ([CLT-supervisor-set-and-log-level](docs/adr/CLT-supervisor-set-and-log-level.md)).
  It may set `env`, `args` and `version_args` only as the running block of the same name already
  has them, or as the new `[supervisors] delivered_env` and `delivered_args` allow; never `PATH`,
  `LD_*` or `DYLD_*`.
  **What to do:** where the Server delivers blocks
  with environment or arguments, allow them in each Client's `supervisor.toml`; otherwise the set
  is refused, naming the block and the key, and the running set stays as it is.

- **Revocation that takes effect at once**
  ([SEC-admission-bootstrap-ca-optional](docs/adr/SEC-admission-bootstrap-ca-optional.md)).
  `POST /api/v1/revocations` revokes a certificate, by issuing CA (`client` or `bootstrap`) and
  serial and with every renewal of it; the Server refuses it and closes every session it admitted.
  `GET /api/v1/certificates` lists what the client CA signed. Every certificate the client CA
  signs now carries a random serial. A WebSocket session ends when its certificate expires. The
  list is kept in `config_dir/revocation/`. **What to do:** nothing; back that directory up with
  the rest of `config_dir`.
- **A CSR naming another Agent's `instance_uid` is refused**
  ([SEC-admission-bootstrap-ca-optional](docs/adr/SEC-admission-bootstrap-ca-optional.md)).
  The Client of
  this project names none and is not affected.
- **`service config` asks the questionnaire of `install --interactive` again on an installed
  Client** — each question offers what `supervisor.toml` holds, only the asked keys change, and a
  host that holds no certificate yet is enrolled with the Server on the spot; nothing is
  registered. It takes the `--user`, `--root` and `--data-root` the Client was installed with
  ([CLT-installed-service-and-layout](docs/adr/CLT-installed-service-and-layout.md)).
  **What to do:** nothing; restart the service after it to apply the change.

### Changed

- **The development observability stack runs on the host, from `observability/`,** apart from
  the Dev Container, and keeps the fleet's own telemetry in ClickHouse and Apache Doris side by
  side. `config/server.toml` and the `server.toml` that `scripts/dev-pki.sh` writes carry the
  `[telemetry_offer]` that points at it, commented out, so a development fleet without the stack
  running does not report into nothing. **What to do:** start the stack with
  `docker compose -f observability/compose.yaml up -d`, then uncomment the section.
- **Breaking: a host fetches from the download route only the artifact offered to its own
  Agents** ([PKG-signed-packages-and-delivery](docs/adr/PKG-signed-packages-and-delivery.md)).
  An uploaded artifact is served only to a certificate whose host speaks for an Agent that a
  rollout assigned it to — the Agents that reported with that certificate, or any Agent for a host
  marked as a Gateway. Everything else is answered `404`, exactly as an artifact the store does
  not hold, and recorded as `download.refused` with `check` `not offered`. A version saved in a
  Deployment but not yet rolled out can no longer be fetched by anyone. An Agent that reports
  another Agent type than its assigned Package's is no longer offered that Package. **What to do:**
  nothing where the Server signs certificates (`[client_ca]`). Without `[client_ca]`, give every
  hand-provisioned certificate the URI SAN `urn:opamp-fleet:host:<id>`; a certificate that names
  no host gets `404` for uploaded artifacts, and the Server says so at startup. Referenced
  artifacts are unaffected.
- **Breaking: the Agent plane admits by a client certificate alone, and the fleet credential is
  gone**
  ([SEC-admission-bootstrap-ca-optional](docs/adr/SEC-admission-bootstrap-ca-optional.md),
  [SEC-connection-settings-never-plaintext](docs/adr/SEC-connection-settings-never-plaintext.md),
  [CLT-installed-service-and-layout](docs/adr/CLT-installed-service-and-layout.md),
  [SEC-audit-records-chained](docs/adr/SEC-audit-records-chained.md),
  [CLT-modes-and-gateway-bounds](docs/adr/CLT-modes-and-gateway-bounds.md)).
  The Server reads no `Authorization` header on `/v1/opamp` or the download route; one an older
  Client sends is ignored. It refuses to start with an `[auth]` section, and with
  `bearer_token_file`, `username`, `password_file`, `bearer_token` or `password` in
  `[connection_offer]`, naming each. The connection-settings offer carries no credential and no
  headers; `POST /api/v1/revocations` with `"credential"` is answered `400`, and a credential
  entry in the persisted revocation list is dropped on load; the audit record has no rotation
  events. The Client sends no `Authorization`, ignores a leftover `[auth]` in `supervisor.toml`
  with one warning at startup, refuses offered `headers` (reporting the offer `FAILED` by their
  keys), and drops an `Authorization` header persisted in `connection-settings.pb`.
  `service install --interactive`, the post-install text and the MSI ask for no credential. A
  Gateway forwards no `Authorization`, and its upstream connections carry any Agent.
  `server hash-credential --bearer` is gone; `--basic` stays. **What to do:** upgrade the Server
  first — a Server of an earlier version answers a Client of this version `401`. Before starting
  it, delete `[auth]` from `server.toml` and the credential keys from `[connection_offer]`,
  deleting the section if neither `heartbeat_interval_secs` nor `endpoint` is left. Then upgrade
  the Clients and Gateways. Delete `[auth]` from each `supervisor.toml` when convenient; every
  Client needs a client certificate.
- **A Gateway refuses a certificate the Server revoked, and admits nobody until its host is
  marked** ([CLT-modes-and-gateway-bounds](docs/adr/CLT-modes-and-gateway-bounds.md),
  [SEC-admission-bootstrap-ca-optional](docs/adr/SEC-admission-bootstrap-ca-optional.md)).
  A host
  marked as a Gateway fetches the revoked certificates of the client CA from
  `GET /v1/gateway/revocations` every 30 s and refuses them downstream with `401`, closing their
  sessions with `1008`. A Gateway with no list younger than 300 s answers every downstream peer
  `503`. **What to do:** upgrade the Server before its Gateways — an older Server has no list to
  hand out. Give each Gateway a certificate the Server issued, by enrolment or by a renewal, since
  only such a certificate names the host there is to mark; then mark that host with
  `PUT /api/v1/hosts/<host>/gateway` before the Gateway is upgraded. An unmarked Gateway admits
  nobody.
- **A package signature now covers the Agent type, the version and the SHA-256**
  ([PKG-signed-packages-and-delivery](docs/adr/PKG-signed-packages-and-delivery.md)), and a
  Supervisor refuses a package for another Agent type or older than the one it runs. **What to
  do:** sign every Deployment's entries again with `opamp-package-sign sign --agent-type <type>
  --version <version> <artifact>` and `PUT` the new signatures; signatures over the bytes alone no
  longer verify.

- **Client certificates live 30 days by default, not 90**
  ([SEC-admission-bootstrap-ca-optional §8](docs/adr/SEC-admission-bootstrap-ca-optional.md));
  a Client renews at two thirds of the life. **What to do:** nothing, unless a host is offline
  longer than about 20 days; then set `[client_ca] validity_days` higher.
- **A Client moves to an offered endpoint only when its own `[tls] ca_file` vouches for it**
  ([SEC-connection-settings-never-plaintext §5](docs/adr/SEC-connection-settings-never-plaintext.md)).
  **What to do:** set `ca_file` on every Client before offering a new endpoint.

- **Every connection off the loopback is TLS 1.3, and plaintext elsewhere is refused at startup**
  ([SEC-tls13-transports-bounded](docs/adr/SEC-tls13-transports-bounded.md)).
  `ws://` and `http://` are accepted only to `127.0.0.1` or `::1` — not to `localhost`, not to a
  private address. That covers the Client's `endpoint`, a `[connection_offer] endpoint`
  ([SEC-connection-settings-never-plaintext](docs/adr/SEC-connection-settings-never-plaintext.md)),
  a referenced package `url`
  ([PKG-signed-packages-and-delivery](docs/adr/PKG-signed-packages-and-delivery.md))
  and an own-telemetry destination
  ([CLT-client-measures](docs/adr/CLT-client-measures.md)). A
  peer that speaks only TLS 1.2 can no longer connect. **What to do:** move every such URL to
  `wss://` or `https://`, and put TLS 1.3 in front of any Collector or mirror that lacks it.
- **The Server requires `[tls]` and listens on the loopback by default.** Without `[tls]` it does
  not start; `listen` defaults to `127.0.0.1:4320`, and the Operator plane serves TLS too.
  `[rest] listen` off the loopback now requires `[rest.auth]`. **What to do:** add `[tls]`
  (`scripts/dev-pki.sh` makes a development set), set `listen = "0.0.0.0:4320"` to serve the
  fleet, and point clients of the REST API at `https://`.
- **The Client's default endpoint is `wss://127.0.0.1:4320/v1/opamp`**, and so is the MSI's
  prefill ([CLT-installed-service-and-layout](docs/adr/CLT-installed-service-and-layout.md)).
  **What to do:** a Client that relied on the old `ws://` default needs `[tls] ca_file` for the
  Server's certificate.
- **Nothing is installed without a signature**
  ([PKG-signed-packages-and-delivery](docs/adr/PKG-signed-packages-and-delivery.md),
  [CLT-self-update-one-lifecycle](docs/adr/CLT-self-update-one-lifecycle.md)). A Client without
  `[packages] verification_key` takes no packages and no self-update. The Server offers no entry
  its Deployment has not signed, and refuses (`409`) to roll out a Deployment with an unsigned
  entry. A download goes only to the Server's own origin or to an https prefix in `[packages]
  allowed_sources`, every redirect hop included. **What to do:** set `verification_key` on every
  Client, sign every entry of every Deployment before rolling it out, and list any mirror in
  `allowed_sources`.
- **Every Agent is admitted by a client certificate, and a new host is approved by an operator**
  ([SEC-admission-bootstrap-ca-optional](docs/adr/SEC-admission-bootstrap-ca-optional.md),
  [CLT-modes-and-gateway-bounds](docs/adr/CLT-modes-and-gateway-bounds.md),
  [CLT-installed-service-and-layout](docs/adr/CLT-installed-service-and-layout.md)).
  The Server requires `[tls] client_ca_file`, and asks for the client certificate in
  the TLS handshake — the package download included. A fresh host enrols with a bootstrap
  certificate from `[enrolment] bootstrap_ca_file`, only while an operator holds the enrolment
  window open (`POST /api/v1/enrolment/window`), and only once an operator approves its request
  (`POST /api/v1/enrolments/<id>/approve`). Repeated admission failures from one address are
  answered `429` (`[admission_throttle]`). A Gateway requires `[gateway.tls]` with
  `client_ca_file`. The Client refuses to start without a client certificate.
  **What to do:** give the Server `client_ca_file`, `[client_ca]` and, to enrol hosts,
  `[enrolment]`; give every Client a certificate — an issued one, or a bootstrap certificate to
  enrol with — and every Gateway its client CA.
- **Connection caps:** `max_connections` (10 000) and `[rest] max_connections` (256) bound each
  plane; HTTP/2 is limited to 100 concurrent streams per connection and pings a silent peer away.
  **What to do:** raise `max_connections` for a larger fleet, together with the file-descriptor
  limit.

- **Deleting a Deployment that has released a package is refused** (`409`). Its Agents' offer
  travels with that Deployment's signatures, and deleting it used to leave them offered the
  package unsigned. Roll those Agents out through another Deployment, or delete the package,
  first; the refusal says how many Agents it concerns.
- **The Cargo packages are renamed:** `client` is `fleet-agent`, `server` is `fleet-server`,
  `fleet-common` is `fleet-core` and `package-tools` is `fleet-tools`, each in `crates/` under its
  new name. The programs keep theirs — `supervisor`, `server`, `opamp-package-fetch` and
  `opamp-package-sign`. **What to do:** nothing, unless you build by package — `cargo build -p
  client` becomes `-p fleet-agent`, `-p server` becomes `-p fleet-server`.
- **The Gateway's downstream endpoint and the Supervisor Endpoint bound connection setup** as the
  Server's two planes do: a peer has 30 seconds to send its request headers, and on a TLS Gateway
  10 seconds to complete the handshake
  ([DEV-shared-communication-libraries](docs/adr/DEV-shared-communication-libraries.md)). A
  plaintext Gateway now drains for at most 35 seconds on shutdown, as a TLS one already did.
  **What to do:** nothing.

- **The operator tools are one program, `opamp-fleetctl`, and every release publishes it for Linux
  and macOS**
  ([OPS-operator-program-fleetctl](docs/adr/OPS-operator-program-fleetctl.md)).
  `opamp-fleetctl package` holds `fetch`, `pack`, `sha256`, `sign`, `keygen` and `public-key`,
  with the options and output they had; `opamp-fleetctl pki` holds the certificate commands
  above. A release now carries `opamp-fleetctl_<version>_<os>_<arch>.tar.gz` for `linux` and
  `darwin` on `amd64` and `arm64`, covered by `SHA256SUMS`; it is downloaded, not uploaded to a
  Server. **What to do:** every script that calls the old names breaks, with no alias:
  `opamp-package-fetch …` becomes `opamp-fleetctl package fetch …`, and
  `opamp-package-sign <command> …` becomes `opamp-fleetctl package <command> …`. Keys and
  signatures made before keep working. An upload loop over a release's assets selects
  `supervisor_<version>_*.tar.gz`,
  not `*_<version>_*.tar.gz`, or it puts an `opamp-fleetctl` archive into the `supervisor`
  Package.
- **Breaking: the self-update consent is `[packages] self_update`, and `[self_update]` fails
  startup** — the consent sits beside the `verification_key` that decides whether it takes effect,
  is `true` by default and `false` withdraws it. The package it takes is always the Client's own
  Agent type, `supervisor`; `[self_update] package` and `service install --self-update-package`
  are gone, and `--interactive` no longer asks about the self-update
  ([CLT-self-update-one-lifecycle](docs/adr/CLT-self-update-one-lifecycle.md)).
  **What to do:** on every host, before this release reaches it, replace the
  `[self_update]` section of `supervisor.toml`: `enabled = false` becomes `self_update = false`
  under `[packages]`, and anything else is deleted. A host whose file still has the section does not
  start, and one that takes this release by self-update rolls back to the previous version. A
  reduced build can no longer be told apart by package name; withdraw the consent on its hosts.
- **The development `server.toml` serves the Agent plane on every interface** —
  `scripts/dev-pki.sh` now writes `listen = "0.0.0.0:4320"`, so a Client on another machine
  reaches a development Server. **What to do:** add the line at the top of an existing
  `.dev-pki/server.toml`, or delete `.dev-pki/` and run the script again.
- **`service install --interactive` enrols the host itself, and edits an existing
  `supervisor.toml` instead of keeping it** — the CA is asked for on every `wss://` or `https://`
  endpoint and copied beside the file as `server-ca.pem`. The bootstrap certificate and its key are
  asked for only while the host holds no issued certificate, are neither copied nor written into
  the file, and are used at once: the install sends the enrolment request, logs its key
  fingerprint and waits for an operator's approval before it registers the service. On a
  configured host every question offers what the file holds, and only the asked keys change
  ([CLT-installed-service-and-layout](docs/adr/CLT-installed-service-and-layout.md)).
  **What to do:** open the enrolment window before running `--interactive` on a new host, and
  approve the request it waits for. A file that names a bootstrap pair keeps it, and a service
  started on it enrols as before.

### Fixed

- **A Client offered its first own-telemetry destination over a running connection reports
  metrics at once**
  ([CLT-client-measures](docs/adr/CLT-client-measures.md)).
  The sampler decided once per connection whether a destination was in force, so a Client that
  learned of one over the connection already open — a Server given `[telemetry_offer]` and
  restarted after the Client was up — sent logs and traces but no metrics until it next
  reconnected. It now checks at every sample. **What to do:** nothing; a Client restarted after the
  offer was not affected.
- **A new own-telemetry destination no longer holds up the Client's connection**
  ([CLT-client-measures](docs/adr/CLT-client-measures.md)).
  Applying an offer shut the exporters it replaced down in place, and their flush to a destination
  that had gone silent held the OpAMP connection for up to the export timeout per signal. The
  replaced exporters are now detached at once and flushed on a thread of their own; only stopping
  the Client waits for them. **What to do:** nothing.
- **The Server shuts down gracefully on `SIGTERM`**
  ([SEC-tls13-transports-bounded §23](docs/adr/SEC-tls13-transports-bounded.md),
  [SRV-fleet-record-agents-hosts §4](docs/adr/SRV-fleet-record-agents-hosts.md)). It took
  only `SIGINT` (Ctrl-C) as a shutdown,
  so a service manager's stop, which sends `SIGTERM`, ended the process without draining the
  planes or saving the Agent records. Both signals now drain and save. **What to do:** nothing.
- **The Server writes its log to stderr**, as the manual says, and stdout carries only what a
  command prints as its result. **What to do:** a log collector that read the Server's stdout reads
  its stderr instead; under systemd both reach the journal unchanged.
- **A Server that shuts down closes its WebSocket sessions before it saves the fleet**
  ([SEC-tls13-transports-bounded §23](docs/adr/SEC-tls13-transports-bounded.md),
  [SRV-fleet-record-agents-hosts §4](docs/adr/SRV-fleet-record-agents-hosts.md)). The
  shutdown drain counted
  HTTP connections only, so an Agent's WebSocket session kept being served after the drain and
  after the Agent records were flushed, and ended without a close frame when the process exited.
  A shutdown now tells every session at once, with the close code `1001` (going away), cuts what is
  still open at the end of the drain, and only then saves the records. The Gateway's downstream
  endpoint closes its sessions the same way. **What to do:** nothing; Agents reconnect as before.
- **A re-keyed Agent takes its new identity, instead of leaving an empty record every heartbeat**
  ([SEC-enrolment-bootstrap-or-token §17](docs/adr/SEC-enrolment-bootstrap-or-token.md)).
  When the Server gave a reporter a new `instance_uid` — an identity bound to another host's
  certificate, a duplicate on a second connection, or one the Agent asked for — it addressed the
  reply to the new identity rather than to the one the Agent had sent. The Client routes replies by
  that field, so it dropped the reply, never adopted the new identity, and reported under the old
  one again; each report was re-keyed once more. After a certificate was re-issued to a new host,
  this left a record with no type and no platform every heartbeat. The reply now names the identity
  the Agent sent. **What to do:** forget the empty records such a host left behind; its Agent is
  re-keyed once more and keeps the new identity.

- **A request body or a WebSocket message that stalls is cut off**
  ([SEC-tls13-transports-bounded](docs/adr/SEC-tls13-transports-bounded.md)).
  Once its headers had arrived, a peer could hold any connection of the Server, a Gateway or a
  Supervisor Endpoint by sending its body, or a WebSocket message, a byte at a time or not at all.
  Every body and message that has begun must now deliver 64 KiB within each minute: a body that
  falls behind is answered `408`, a message closes its connection with `1008`. Nothing has a
  deadline, so a large upload over a slow link still completes, and an idle connection is left
  alone. **What to do:** nothing.
- **An enrolment and a renewal each issue one certificate, not two**
  ([SEC-admission-bootstrap-ca-optional](docs/adr/SEC-admission-bootstrap-ca-optional.md)).
  A
  Client that received its certificate sent the request it had just been answered for once more
  on its next connection, and the Server signed it again, so every host held a second valid
  certificate it never used. **What to do:** nothing; a duplicate already issued expires with its
  life, or can be revoked by its serial from `GET /api/v1/certificates`.
- **A certificate request goes out at once, with or without heartbeats.** A Client sent a new
  request only with its next heartbeat or poll, so an enrolment waited up to 30 s for its request
  to be listed, and a Client with `heartbeat_interval_secs = 0` on WebSocket never sent it. **What
  to do:** nothing.
- **The certificate register lists a key by the fingerprint its enrolment request carried.**
  `key_fingerprint` in `GET /api/v1/certificates` and in the audit record's issuance lines is now
  the SHA-256 of the public key, as the Client logs it and `GET /api/v1/enrolments` lists it, not
  of the key's SubjectPublicKeyInfo. **What to do:** nothing; certificates registered before keep
  the old value.

- **On Windows, a system-scope install no longer leaves its secrets readable by every local user.**
  Every folder under `%ProgramData%` grants `BUILTIN\Users` read access by inheritance, so
  `supervisor.toml`, the private key and the stored connection settings were readable by any
  account on the host. `service install` now removes the inherited rights
  from the data root and leaves it to LocalSystem, the Administrators and the service account
  ([CLT-installed-service-and-layout §25](docs/adr/CLT-installed-service-and-layout.md)).
  **What to do:** re-run `service install` on every Windows host, or apply the same
  with `icacls "%ProgramData%\<product>" /inheritance:r /grant:r *S-1-5-18:(OI)(CI)F /grant:r
  *S-1-5-32-544:(OI)(CI)F` followed by a grant to the service account. Revoke the certificate of
  a host other people can log on to, and let it enrol again.
- **A configuration entry named only with dots (`.`, `...`) is stored** as the entry file `config`,
  as an empty name already was. It used to fail the whole configuration with an I/O error.
- **A package is no longer refused as one that "cannot be run" when another program starts at the
  same moment.** The check that runs a staged package before it replaces the running one, and the
  version probe, now wait out the moment Linux refuses to run a freshly written file, as a start
  already did.
- **`service install` keeps the state directory under the data root** — a configuration that
  names no absolute `state_dir` now gets `<data root>/state`, as
  [CLT-installed-service-and-layout](docs/adr/CLT-installed-service-and-layout.md)
  states; before, the install took `client-state` in the working directory of the shell it ran
  from, typically the operator's home directory. **What to do:** on a host installed that way,
  uninstall, delete that `client-state` directory and install again; the host enrols anew.

## [0.4.5] - 2026-08-24

### Changed

- **A package is now `(Agent type, version)`, and a new object — the **Deployment** — carries the
  aim, the signature and the rollout act**
  ([PKG-signed-packages-and-delivery](docs/adr/PKG-signed-packages-and-delivery.md)). The free-form
  package name is gone; the Agent type is the identity and the name a package carries on the wire.

  **What you must do before starting the upgraded Server:**

  1. **Clear `<config_dir>/agents/`.** The Agent record format changed and there is no reader for
     the old one — the Server refuses to start and names the file. Every Agent re-enrols and
     re-reports on its next message; what is lost is the rollouts you had made, which step 3
     restores.
  2. **Clear `<packages_dir>/`** if it holds anything. There is no migration: the Server refuses to
     start on a directory in the old `<name>@<version>@<type>` layout rather than reading it as an
     empty store.
  3. **Re-upload, then put each package in a deployment and roll it out.** Nothing reaches a host
     until a deployment holds a package and its rollout is pressed.

  **The rule that changes how a rollout is aimed:** an Agent belongs to at most one Deployment, and
  a Deployment's Selector may never be empty. The fleet-wide-package-plus-narrower-canary shape is
  gone — a Selector is equality and cannot express "everyone except", so channels are a
  **partition**
  over an attribute every Agent carries (`channel = "stable"`, `region = "eu-central"`,
  `tenant = "acme"` — the key is yours, the Server prescribes none), set in the host's
  `[attributes]` or as
  a Server label. **There is no "roll out to everyone" any more**, and a host carrying no such value
  belongs to no deployment until it is labelled.

  **Route changes** (old → new):

  | before | now |
  |---|---|
  | `PUT /api/v1/packages/{name}/{type}/{version}` | `PUT /api/v1/packages/{agent_type}/{version}` —
  body `{}` |
  | `PUT …/{name}/{type}/{version}/entries/{os}/{arch}?signature=` | `PUT
  /api/v1/packages/{agent_type}/{version}/entries/{os}/{arch}` — the signature moved (below) |
  | `PUT …/selector` | `PUT /api/v1/deployments/{name}` — body `{"selector": {…}}`, never empty |
  | `POST …/packages/…/rollout` | `POST /api/v1/deployments/{name}/rollout` |
  | `{"package": {…}}` in a per-Agent rollout | `{"deployment": "<name>"}` |
  | — | `PUT /api/v1/deployments/{name}/packages/{agent_type}/{version}` |
  | — | `PUT /api/v1/deployments/{name}/signatures/{agent_type}/{version}/{os}/{arch}` |

  **The signature moved to the Deployment**, because what an operator signs off on is a release to a
  set of machines. Passing one on the artifact upload is refused `400` naming the new route rather
  than ignored. A channel holding no signature offers the artifact unsigned; a Client with
  `[packages] verification_key` set refuses it on arrival, as it always has.

  **`[self_update] package` on the Client must be the Client's own Agent type** — `supervisor`, the
  default. There is no separate package name for it to differ from any more, so a value that is not
  the Agent type refuses every offer that Client will ever get, visibly on its fleet row.

  Addons are no longer offered: an Agent has one binary to replace and its Deployment holds one
  package for its type, so the Baseline's "normally only one top-level package" is structural here.
  No Client this project ships ever installed one.

## [0.4.4] - 2026-08-22

### Changed

- **`working_dir` and `reload_signal` are gone from every block.** A Managed Process now starts in
  the directory its program lives in — this Supervisor's `program/`, or the tree root — instead of
  inheriting whatever directory the service manager left the Client in, usually `/`. And whether a
  program re-reads its configuration on a signal is the program's own convention, which a kind
  holds: it is the one setting whose wrong value stays invisible, because a signal the process
  ignores looks exactly like an apply that worked. **What to do:** delete both lines. An agent
  under `command` now applies a configuration by restarting; if its in-place reload matters, it
  wants a kind of its own.

- **Timing is the fleet's policy, then the agent's correction of it.** `stop_timeout_secs` and
  `apply_grace_secs` join `retain_previous_secs` as fleet-wide settings, in a new `[supervisors]`
  section; a wrapped kind (when a build carries one) overrides them where its agent demands it,
  and only a block of an unwrapped kind may state its own. **What to do:** move a
  value you set on several blocks into `[supervisors]`; delete it from a wrapped block, where the
  kind now holds it.

  ```toml
  [supervisors]
  stop_timeout_secs = 10
  apply_grace_secs = 3
  ```

- **`[supervisor.attributes]` is gone.** Tagging one Agent among several on a host is a Server
  **label**: keyed by that Agent's `instance_uid`, matched by the same Selectors, set with one API
  call and effective at once. **What to do:** delete the table and
  `PUT /api/v1/agents/<uid>/labels` instead. The Client-wide `[attributes]` are unchanged — they
  describe the host, and every Agent on it still carries them.

### Added

- **A Client reports the Supervisor kinds it carries**, one non-identifying attribute per kind
  (`supervisor.kind.collector = "true"`), so a Supervisor set can be aimed with a Selector at the
  Clients that can actually run it — rather than a Server learning from a `FAILED` that it aimed at
  a Client too old to have the plugin.

- **The Client makes the directories a delivered agent writes into.** An agent the fleet installs
  arrives on a host nobody prepared, and some create nothing themselves. A kind now names those
  directories
  and the Client makes them **before every spawn**, owner-only, so an installation cannot end in a
  crash loop over a missing directory and one removed under a running fleet comes back on the next
  restart. **What to do:** nothing.

### Fixed

- **A Client that updates itself into a configuration it cannot read now rolls back.** The
  self-update's probation
  ([CLT-self-update-one-lifecycle](docs/adr/CLT-self-update-one-lifecycle.md)) counts a failed
  start
  and returns the host to the previous version after three attempts — but it never saw this one: a
  run resolved its configuration *before* it resolved the update in flight, so a new version that
  refuses the file on this host exited before the attempt was counted. The service manager then
  restarted that version for ever, and the Server heard nothing, because the Client never reached
  it. The resolution now also runs on the failing path, finding the marker through `--state-dir`
  (which an installed service always passes) or the file's own `state_dir`. **What to do:** nothing.
  A host in that state today recovers as soon as it runs a version carrying this fix — and until
  then, the way out is to correct the file or to point `current` back by hand.

## [0.4.3] - 2026-08-21

### Added

- **An Agent reports its own traces.** The `own_traces` destination has been offered, persisted and
  exported to since 0.4.x, with nothing to export: no code created a span, and the bridge in force
  converts `tracing` events rather than spans. Five fleet operations are now traces
  ([CLT-client-measures](docs/adr/CLT-client-measures.md)) — installing a
  package, applying a configuration (a Managed Process's, and the Supervisor set), applying offered
  connection settings, and the Client's own self-update — each with its phases as child spans and
  the outcome the Server is told as the span's status. A failed rollout is one trace naming the
  phase that failed, instead of a hunt through a day of log lines. A self-update stays **one** trace
  across its restart: the trace it belongs to rides in the update marker, so the commit or the
  rollback that a later process performs continues what an earlier one began.

  Two consequences worth knowing before an upgrade. **Exported log records now carry a `TraceId`**
  where they were written inside one of those operations, which is what makes the cross-signal join
  in the development stack answerable. And **stderr and the log file gain a span prefix** on those
  lines — `config.apply{hash=…}: supervisor set applied` — so anything parsing that output by
  column will see a shape it has not seen before. **What to do:** nothing. With no `own_traces`
  destination offered the spans are inert, and the transport's own message handling is deliberately
  *not* traced, so no fleet-wide volume appears where none was asked for.

### Changed

- **An Agent's own metrics now say what the Agent is and where it runs.** Every sample already
  carried the Agent's `service.instance.id` and the operator's name for it; it now also carries
  `service.name` — the Agent *type*
  ([CLT-client-measures](docs/adr/CLT-client-measures.md)), which
  differs per Agent within one Client and therefore belongs on the sample rather than on the
  Resource — while the OTLP Resource carries `os.type`, `host.arch` and `os.description` beside
  what identifies the Client. A series can be read as "this Agent, of this type, on this platform"
  without a lookup elsewhere. Nothing else from the Agent description is sent: not the host's
  addresses, not the operator's own `[attributes]`. **What to do:** nothing — the attributes that
  were there are unchanged, these are additional.

- **The Client says what it is at startup, and what its TLS will use.** Two lines before any work:
  the running version, the configuration file, the state directory, the endpoint and the number of
  Supervisors — the version appeared in no log line until now, so a file a self-update left behind
  ([CLT-self-update-one-lifecycle](docs/adr/CLT-self-update-one-lifecycle.md),
  [CLT-installed-service-and-layout](docs/adr/CLT-installed-service-and-layout.md)) could not be
  attributed to the version that wrote it — and then the trust and the client certificate actually
  in force, which is a Server-issued one no `supervisor.toml` mentions when there is one
  ([SEC-admission-bootstrap-ca-optional](docs/adr/SEC-admission-bootstrap-ca-optional.md)).
  A
  configuration file that is not there is now said out loud as well, because a mistyped `--config`
  otherwise starts cleanly on defaults and supervises nothing. **What to do:** nothing; anything
  parsing the log gains lines, and loses none.

- **More is visible at `debug` when an install or a Managed Process misbehaves.** A tree member left
  unpacked because it sits outside the program's own directory
  ([PKG-signed-packages-and-delivery](docs/adr/PKG-signed-packages-and-delivery.md)) is now named,
  not only counted; the Collector
  Supervisor states which config-map entries it hands the Collector on every (re)start; and the
  `command` Supervisor states the fully expanded invocation of its Foreign Agent
  ([CLT-plugins-act-through-the-core](docs/adr/CLT-plugins-act-through-the-core.md)) — its
  environment by variable name only, never by value. **What to do:** nothing, unless you are
  chasing one of those, in which case `RUST_LOG=debug` now answers it.

## [0.4.2] - 2026-08-21

### Added

- **`opamp-package-fetch` can fetch the Client itself** — `--agent supervisor` reads this project's
  own releases, verifies each `.tar.gz` against the `SHA256SUMS` the release publishes, and uploads
  the five platforms into one Set named and typed `supervisor`
  ([OPS-releases-glibc-floor-installers](docs/adr/OPS-releases-glibc-floor-installers.md) is
  what made this possible: the Client's release is now an ordinary fleet package). It replaces the
  download, checksum and `curl` loop from the release notes, and it is the same tool and the same
  questions as for every other agent — with one difference at the end, since nothing supervises a
  Client: it prints the `[self_update] package = "supervisor"` consent rather than a
  `[[supervisor]]` block, and uploads no default configuration, because a Client's own configuration
  is its host's. **What to do:** nothing. The manual procedure still works.

### Changed

- **A `[telemetry_offer]` now says what an Agent reports — and can take a destination away**
  ([CLT-client-measures](docs/adr/CLT-client-measures.md)). Own telemetry
  could be switched on and moved from the Server, and never switched off: a destination once in
  force survived reconnects and restarts, and every message that would have ended it was read as
  "unchanged". An offer that names any of the three signals is now the whole truth about own
  telemetry — a signal it leaves out is **stopped** rather than carried forward — and an endpoint
  set
  to the empty string is an explicit withdrawal, honoured and acknowledged like any other offer. An
  offer that says nothing about telemetry (an endpoint move, a credential rotation, a certificate)
  still leaves all three alone. **What to do:** if you offer fewer than three signals, check what
  your Agents are reporting before upgrading the Server — under the old reading an Agent could still
  be exporting a signal you removed from the file long ago, and after it that signal stops. To stop
  a fleet entirely, set the endpoints to `""`, restart the Server, and let the Agents acknowledge
  before removing the section: deleting it withdraws nothing, deliberately, so that a Server with no
  telemetry of its own cannot tear down a fleet another Server configured. This departs from the
  Baseline's own wording twice over and is recorded, with the reasoning, in
  [`CONFORMANCE.md`](docs/CONFORMANCE.md#deviations) — it follows the reference implementation
  rather than the schema comment, because the two disagree and only one of them can turn telemetry
  off.

- **Own telemetry now carries the operator's name for the Agent it came from.**
  `service.instance.name`
  ([CLT-client-measures](docs/adr/CLT-client-measures.md)) is
  non-identifying, so it was filtered out of the OTLP Resource and every series arrived labelled
  with
  a `service.instance.id` uuid and nothing an operator could place against the fleet view they had
  searched by. The Resource now carries it beside the identifying attributes, and each
  process-metric
  data point carries the *sampled* Agent's uid and name — so a Supervisor's Managed Process is no
  longer labelled with the Client's identity. **What to do:** nothing on the Agent side. Dashboards
  and alerts keyed on `service.instance.id` keep working unchanged; queries can now group by
  `service.instance.name` instead.

- **The version an Agent reports *running* now decides which packages reach it, and the version its
  package status claims is no longer read beside it**
  ([SRV-deployments-and-pinned-rollouts](docs/adr/SRV-deployments-and-pinned-rollouts.md)). A Set
  had to be greater than the lower of the
  two versions an Agent reports *and* never lower than the one its package status claimed. That
  second guard stranded hosts whose record was simply wrong: a Client whose `installed-package.json`
  named `supervisor 0.4.2` after a self-update that staged and did not take, while its program
  reported 0.4.0, was refused a rollout of 0.4.1 as a downgrade — for good. A package status is
  derived from what an install once wrote and outlives the binary it describes; `service.version` is
  the running program's own word. The running one now decides in both directions, and the claim is
  consulted only where no running version can be ordered. **What to do:** nothing, unless you run an
  Agent that reports a `service.version` numbered in a different space than the Set that carries it
  — which means the Client itself, or an OpAMP-aware Managed Process such as a Collector carrying
  `opampextension`; an Icinga 2 or GLPI Agent reports none and is unaffected. For those, a Set
  numbered *below* the program no longer reaches it at all, and one *between* the program's number
  and the claim can now move the package backwards. Number a Set the way the program it carries
  numbers itself and neither arises. A refusal names the version that decided and says whether the
  claim was consulted.

- **An Agent now accepts a cleartext OTLP destination anywhere in the private address space, not
  only on loopback.** `http://` was refused beyond the loopback interface, which meant a Collector
  one hop away on the LAN needed TLS and a certificate in front of it before any Agent would report
  to it. `http://` is now accepted to loopback and to `10.0.0.0/8`, `172.16.0.0/12`,
  `192.168.0.0/16` and `fc00::/7`, and refused everywhere else — reported back with the reason, as
  before, never warned about and never downgraded
  ([CLT-client-measures](docs/adr/CLT-client-measures.md)). The
  judgement is made on the **address**, so a cleartext *host name* is still refused whatever it
  resolves to: an admission test a later DNS change can flip is not one an offer can be trusted
  against. Link-local and carrier-grade NAT are private but not the operator's, and stay refused.
  Bracketed IPv6 loopback (`http://[::1]:4318/…`) was refused by a string comparison that could
  never match it, and now works as it was always documented to.
  **What to do:** a `[telemetry_offer]` may now name the Collector's LAN address directly — for
  example `metrics_endpoint = "http://192.168.10.5:4318/v1/metrics"` — and the TLS terminator put in
  front of it only to satisfy the old rule can go. Name it by address, not by name; a
  `http://collector.lan:4318/…` that worked nowhere before still works nowhere. Nothing already
  configured changes meaning: every destination accepted before is accepted now.

- **A fresh Client calls itself `Supervisor Agent`.** The top-level `name` — your name for *this*
  Client, reported as `service.instance.name` — defaulted to the program's own name, which since
  [CLT-installed-service-and-layout](docs/adr/CLT-installed-service-and-layout.md) reads exactly
  like the Agent *type* it sits beside in the fleet view. It is now a display name instead: spaces
  and capitals, because nothing resolves a path or a service from this key.
  **What to do:** nothing. A host whose configuration names this Client keeps that name; only a
  Client that never had one changes what it calls itself, and the questionnaire still asks for a
  name of yours first.

- **Release artifacts are `.tar.gz` and are named `supervisor_…`**
  ([OPS-releases-glibc-floor-installers](docs/adr/OPS-releases-glibc-floor-installers.md)).
  A release published `opamp-fleet-client_<version>_<os>_<arch>.7z`; it now publishes
  `supervisor_<version>_<os>_<arch>.tar.gz`, and the `.deb`, `.rpm` and `.msi` beside it take the
  same name. `.tar.gz` is what every other agent's package already ships as — the only container
  that carries the executable bit, unpacked the same way on every platform — and `supervisor` is the
  name of the Set these files become since
  [CLT-installed-service-and-layout](docs/adr/CLT-installed-service-and-layout.md). The documented
  upload procedure was building its Set at `.../packages/opamp-fleet-client/opamp-fleet-client/...`,
  whose second field is the Agent type: since CLT-installed-service-and-layout no Client reports
  that type, so the Set fitted nobody and the release was publishing a package the fleet could not
  install. **What to do:** three things, and the second is the one that bites.
  1. Scripts that fetch release assets by name need the new name and extension. There is no
     transition window — the old name published a package that no longer installs.
  2. **A Client already in the field will refuse the renamed package** until its `client.toml`
     agrees. The self-update gate is the package name, so a host configured before
     CLT-installed-service-and-layout reports *"this Agent installs only the package
     "opamp-fleet-client"; the Server offered "supervisor""* and stays on its version — loud,
     harmless, and stuck. Fix it on the host before rolling out: set `package = "supervisor"` under
     `[self_update]`, or delete the section and take the default, which is now that same string.
  3. Nothing else moved. The binary, the service and its display name, the install layout, the dpkg
     and rpm package identity and the MSI's ProductName are all still `opamp-fleet-client`, so an
     `apt`, `dnf` or MSI upgrade across this release is an ordinary upgrade and not a second package
     beside the first.
- **A package Set now reaches an Agent only as an upgrade**
  ([SRV-deployments-and-pinned-rollouts](docs/adr/SRV-deployments-and-pinned-rollouts.md), amending
  [PKG-signed-packages-and-delivery](docs/adr/PKG-signed-packages-and-delivery.md) and
  [SRV-deployments-and-pinned-rollouts](docs/adr/SRV-deployments-and-pinned-rollouts.md)). What an
  Agent reports installed for a package is now part of matching, beside its type, its platform and
  the Selector: a Set reaches it only if the Set's version is **greater**, compared as SemVer. Equal
  does not count, and a reported version that cannot be ordered is refused rather than guessed at.
  Agents that report no package status at all are unaffected — they have nothing installed to be
  held against. **What to do:** stop using an older Set's rollout as the fleet-wide undo — it now
  answers `{"assigned_agents": 0}`, and the per-Agent act answers `409`. A bad version is taken back
  on the host (the health gate and `retain_previous_secs`, unchanged), or by publishing the old
  content as a new, greater version. Scripts reading `GET /api/v1/packages` get one new field beside
  `targeted_agents`: `matching_agents`, whom the Set aims at regardless of version.
  `targeted_agents` keeps its name and now counts only the Agents an act would actually upgrade —
  a `0` there with a non-zero `matching_agents` means the fleet is already up to date, not that
  the aim missed.

- **The program, the service and the configuration file are now called `supervisor`** — the binary
  `opamp-fleet-client` is `supervisor` (`supervisor.exe` on Windows), the service is `supervisor`
  (`supervisor-prod` for a named instance) on systemd, launchd and the SCM, the version directories
  are `supervisor-<version>-<hash>`, the `PATH` symlink is `/usr/bin/supervisor`, the log file is
  `supervisor.<date>.log`, and `client.toml` is **`supervisor.toml`**
  ([CLT-installed-service-and-layout](docs/adr/CLT-installed-service-and-layout.md) on the two
  names). It completes what CLT-installed-service-and-layout began: one word from the
  Agent type in the fleet view down to the unit you restart. The top-level `name` default follows
  it; a host that set one of its own keeps it.

  **This release cannot be delivered by self-update, and that is not a bug.** A Client extracts its
  own program from an artifact *by name*, so a host on any earlier release asks for
  `opamp-fleet-client`, does not find it, and stays exactly where it is — loud, and harmless. There
  is no compatibility
  name: carrying both would re-create the two-names-for-one-file problem
  CLT-installed-service-and-layout removed.

  **What to do on every host**, in this order:

  1. Upgrade with the `.deb`, `.rpm` or MSI (or unpack the archive and run `service install` by
     hand). The Linux post-install retires the old registration for you — it stops and removes the
     `opamp-fleet-client` unit, the old `PATH` symlink and the orphaned version directories, because
     that unit runs a file the new layout no longer has.
  2. **Rename the configuration**: `mv /var/lib/opamp-fleet/client/default/client.toml
     /var/lib/opamp-fleet/client/default/supervisor.toml`. Nothing inside it changes. The installer
     deliberately does not do this for you — a host updated by hand would then be the one left
     without a configuration while the notes said otherwise.
  3. `supervisor service install && systemctl start supervisor`. The post-install skips the
     registration when it finds a configuration still carrying the old name, and prints these two
     commands.

  A host that is upgraded and not renamed **does not start**, by design: the Client refuses a
  missing `supervisor.toml` with a `client.toml` beside it, naming both paths, instead of coming up
  on the development default and managing nothing — which is the failure nobody would notice.

  What keeps its name: the install roots (`/opt/opamp-fleet/client/<instance>` and
  `/var/lib/opamp-fleet/client/<instance>`, so the instance identity and your credential survive),
  the dpkg/rpm package identity and the MSI ProductName (so this stays an upgrade rather than a
  second product beside the first), and the OTLP instrumentation scope.

- **The Client's own Agent now reports the type `supervisor`, and takes its own updates under that
  name** — it used to report and consent to `opamp-fleet-client`
  ([CLT-installed-service-and-layout](docs/adr/CLT-installed-service-and-layout.md), changing one
  value of [CLT-client-measures](docs/adr/CLT-client-measures.md)). Two
  strings change, and they are the same string: the `service.name` every Client reports, and the
  default
  `[self_update] package` it consents to. The program, its service and its configuration file take
  the same name in this release — see *The program, the service and the configuration file are now
  called `supervisor`* below, which is the entry that tells you what to do on each host.
  **What to do** on the Server, once the hosts are on this version:

  1. Re-type anything on the Server that aims at the Client's own Agents: Selectors written as
     `service.name = "opamp-fleet-client"`, and Configurations carrying `[[supervisor]]` blocks
     (`"service_name": "supervisor"`).
  2. Publish the Set that carries the Client under the new name *and* type — upload the same
     artifact to `PUT /api/v1/packages/supervisor?version=…`, then
     `PUT /api/v1/packages/supervisor/type` with `{"service_name": "supervisor"}`. Nothing is
     repacked; only the Set's label changes.
  3. In the configuration you are renaming to `supervisor.toml` anyway, fix a package name spelled
     out under `[self_update]`: `package = "opamp-fleet-client"` now matches nothing and must become
     `package = "supervisor"`. Hosts that never wrote the section (the common case) need nothing.

  **Mind the order for the self-update itself:** the Set that delivers *this* version must still be
  named and typed `opamp-fleet-client`, since that is what a host reports and consents to while it
  is being offered; every later one is `supervisor`. Getting any of this wrong delivers nothing
  rather than the wrong thing — an Agent whose type does not fit is offered nothing, and a package
  whose name does not match is refused and reported — but a host in that state is one the fleet has
  quietly stopped updating.

- **The Client now consents to its own updates unless you say otherwise** — a behaviour change on
  hosts that are already installed
  ([CLT-self-update-one-lifecycle](docs/adr/CLT-self-update-one-lifecycle.md), superseding
  [CLT-installed-service-and-layout](docs/adr/CLT-installed-service-and-layout.md) point 4). Until
  now an absent `[self_update]` section meant *no consent*, so a Client installed the documented way
  declared no package capability at all and the Server could never replace its binary — which made
  the Client the one program in the fleet left to patch by hand on every host. That is now the wrong
  way round: **an absent section is the consent**, narrowed to `package = "opamp-fleet-client"`,
  this
  Client's own Agent type. An offer under any other name is still refused and reported, and nothing
  is offered at all until an explicit rollout act assigns it
  ([SRV-deployments-and-pinned-rollouts](docs/adr/SRV-deployments-and-pinned-rollouts.md)).
  **What to do:** if you want a host to keep managing its own Client binary, write this into its
  `client.toml` **before** upgrading — a host that has no `[self_update]` section today starts
  accepting self-update offers once it comes up on this version:

  ```toml
  [self_update]
  enabled = false
  ```

  Hosts that already name a package are unaffected. Every install path can now answer the question:
  `service install --no-self-update` and `--self-update-package <NAME>` for scripted installs, the
  `--interactive` questionnaire (which asks, defaulting to yes), and on Windows a checked-by-default
  checkbox on the MSI's endpoint page or `msiexec /qn … SELFUPDATE=0` for Intune and Group Policy.
  An empty `package` with the consent standing now fails at startup instead of widening the consent.
- **The installer writes its commented defaults above the sections, not below them.** A
  `supervisor.toml` written by `service install` listed `poll_interval_secs` and its neighbours as
  comments *after*
  `[auth]`, `[tls]` and `[self_update]` — so uncommenting one put a top-level key inside whichever
  section preceded it, and the Client then refused the whole file at startup. **What to do:**
  nothing; files already on disk are untouched, and the fix only affects newly written ones. If you
  hit this, move the uncommented key above the first `[section]`.
- **Both of the Server's listeners now hang up on a connection that never finishes its request**
  ([SEC-tls13-transports-bounded](docs/adr/SEC-tls13-transports-bounded.md)). A
  peer gets 30 seconds for its request line and headers and 10 seconds for the TLS handshake; until
  now it got forever, because hyper's own 30-second default is silently discarded while no timer is
  installed and neither axum nor axum-server installs one. The bound is on connection *setup* only:
  an established WebSocket session, a package download, and a package upload are all unaffected,
  whatever they take.
  Shutdown also drains both planes within ten seconds instead of dropping them (TLS) or waiting on
  every open Agent connection (plain). **What to do:** nothing — no configuration key changed. Only
  a client that needs more than 30 seconds to send its *headers* would notice, and none exists here.
- **A package is proved to run before it replaces what runs**, on every kind that has a way to ask.
  The *staged* program must pass a cheap check before anything is stopped, so a package that cannot
  run on the host is refused with the dynamic linker's own message
  (`version 'GLIBC_2.39' not found`) instead of costing a stop, a swap, a failed start and a
  rollback. The Collector uses its own `--version`; the `command` kind uses
  `version_args`, the arguments an operator has already declared safe to invoke the program with,
  and without that key it keeps no preflight at all. The health gate and rollback of
  [PKG-signed-packages-and-delivery](docs/adr/PKG-signed-packages-and-delivery.md) are unchanged
  behind it. **What to do:** nothing, unless a program you supervise cannot answer the arguments you
  gave it — a Collector that does not respond to `--version` within five seconds, or a `command`
  whose `version_args` exit non-zero, now has its *packages* refused as well as reporting no
  version. Nothing that already runs is touched either way.
- **`opamp-package-fetch` names the systems each agent is published for**, in the agent menu
  itself, so a choice is no longer made blind — the Collectors by operating system (their
  architectures come from the release). **What to do:** nothing.
- **`opamp-package-fetch` offers release *series*.** The
  version question used to list the five newest tags, which for an agent that patches often was five
  patches of one line, so the
  one thing an operator looks for there — a version to go back to — was not in it. It now lists the
  **three newest `major.minor` series with the newest patch of each**.
  **What to do:** nothing. To
  fetch a version older than the three offered, pass `--version` directly; it is not restricted to
  the list.
- **A failing Agent no longer takes twenty rows of the fleet view.** The *Health* and
  *Configuration* columns printed the error under their red badge, and an error is a paragraph — a
  Supervisor's whole validation command line, a linker's complaint — so a single broken Agent grew
  its row until the rest of the fleet was off the screen. The badge now carries the finding alone
  and a click opens the reason in a dialog, the way the effective-configuration column already
  worked. **What to do:** nothing; no field of `GET /api/v1/agents` changed, and `health_error` and
  `remote_config_error` are still there for anything reading the API.
- **A Managed Process may be stopped as a process group.** A daemon that runs a worker of its own
  otherwise leaves that worker running when the bounded stop escalates to a kill.
  Opt-in per kind; the existing kinds are unaffected.
- **`opamp-package-fetch` uploads the agent's default configuration with the package.** A package
  alone leaves an Agent with nothing to run — the Supervisor holds at *awaiting configuration*
  until a Configuration of the name its block reads arrives — so an upload now stores that default
  too: the two Collector ones.
  The bodies are the ones in `config/examples/`, compiled into the tool.
  **What to do:** nothing. A Configuration the Server already holds is asked for first and **left
  untouched**, edits included, so a second upload changes nothing; and saving still distributes
  nothing ([SRV-deployments-and-pinned-rollouts](docs/adr/SRV-deployments-and-pinned-rollouts.md)) —
  read the default over and roll it out yourself, since it carries example values.

- **The install path lost two levels, and `--instance` is gone.** The Client installed under
  `<base>/opamp-fleet/client/<instance>` — a product level, a component level asserting `client`
  where the program is called `supervisor`, and an instance level holding the constant `default` on
  every host anyone ever installed. It now installs under `<base>/<product>` alone:
  `/opt/opamp-fleet` and `/var/lib/opamp-fleet` on Linux, `%ProgramData%\opamp-fleet` on Windows,
  `/Library/Application Support/opamp-fleet` on macOS
  ([CLT-installed-service-and-layout](docs/adr/CLT-installed-service-and-layout.md)). The product's
  name is fixed at build time (`OPAMP_FLEET_PRODUCT_NAME`, default `opamp-fleet`), and a second
  installation on one host is a **second build** rather than a runtime flag — the flag was
  reachable from no delivery path we ship, was read by nothing at runtime, and could not be
  recovered by anything once typed.
  **What to do:** nothing, on any host installed from a published release — there are none. The
  service is now called `opamp-fleet` rather than `supervisor`, so `systemctl start supervisor`
  becomes `systemctl start opamp-fleet`; `service uninstall|start|stop|status` take no name at all;
  and the `PATH` command is `opamp-fleet`. `--instance` is refused outright rather than ignored.

- **`service install` takes `--data-root`.** `--root` still names one directory and, given alone,
  still collapses the layout and the data into it. `--data-root` names the second half, which is
  what the Linux system-scope split needs — the executable layout under `/opt` because SELinux
  never lets systemd execute a binary labelled `var_lib_t`, the configuration and state under
  `/var/lib`.

- **The MSI puts the program in `Program Files` and everything else under `%ProgramData%`.**
  `INSTALLFOLDER` is now `C:\Program Files\opamp-fleet` and holds the delivered `supervisor.exe`
  and nothing more; the versioned layout, `supervisor.toml` and `state/` go to
  `%ProgramData%\opamp-fleet`. This is the Windows form of the line the `.deb` and `.rpm` already
  drew between `/usr/libexec` and `/opt`: the self-update rewrites the layout at runtime, and
  `Program Files` is not a tree a service account should be able to write — which it would have had
  to, since `--run-as` hands the layout to the account the service runs as. A host installed by the
  MSI and one unpacked from the archive now put the same things in the same places.

- **The `.deb`, `.rpm` and MSI are named after the product.** The package identity is `opamp-fleet`
  and the payload lands in `/usr/libexec/opamp-fleet/supervisor`, so two variant builds can be
  installed side by side without claiming one another's files.

### Removed

- **A `[[supervisor]]` block can no longer name a program on the machine.** `binary` and `command`
  take a bare file name and nothing else; an absolute path — and the Windows drive-relative form
  with it — is refused at startup with a message naming the way across
  ([CLT-plugins-act-through-the-core](docs/adr/CLT-plugins-act-through-the-core.md)). A Managed
  Process is
  always one this Client installed, so every Supervisor now declares `AcceptsPackages` and the
  capability is a constant of the Client rather than something derived from a path.
  **What to do:** an agent the machine carries
  is brought under management by repacking it and uploading it as a
  Set. A block naming an
  absolute path will stop the Client at startup rather than starting without it.

### Fixed

- **A package behind an authenticated mirror could not be downloaded.** The Server has always passed
  a referenced Set entry's headers to the Agent verbatim — the credential an operator configures for
  a private source
  ([PKG-signed-packages-and-delivery](docs/adr/PKG-signed-packages-and-delivery.md)) — and the
  Client dropped them, so the fetch came back `401` and the rollout failed with an opaque transport
  error. The headers now ride the `GET`, as the protocol asks. Because such a header is a credential
  given for *one* host, a download that carries any now follows its redirect chain itself and
  re-attaches them only while scheme, host and port are unchanged: HTTP clients strip only
  `Authorization`, `Cookie` and `Proxy-Authorization` across origins, so a custom token would
  otherwise have been handed to wherever a mirror redirected. Values are never logged, and a header
  that is not a valid HTTP header now fails the download naming its key. **What to do:** nothing,
  unless a referenced entry's download was failing — upgrade the Client and retry the rollout.
  Ordinary uploaded packages are unaffected; a CDN mirror that redirects to signed
  storage keeps working, since a download with no headers follows redirects exactly as before.

- **Own telemetry crashed its exporter thread instead of exporting.** The first export panicked with
  `there is no reactor running, must be called from the context of a Tokio 1.x runtime`, and the
  signal died with the thread. The SDK does not export on the async runtime: each batch processor
  and the metrics reader run on a **dedicated OS thread** and block on the export there, so the
  asynchronous HTTP client the exporters were given had no reactor to work with. That was true from
  the day own telemetry landed — it simply could not be reached until a destination was actually
  offered. The exporters now dispatch each request onto this process's runtime and await the
  result, so the socket work happens where the reactor is.
  **What to do:** nothing. If own telemetry appeared to do nothing before, it should now arrive —
  verified end to end against a local OTLP receiver: logs and metrics both, metrics on their 10 s
  interval, no panic.

- **Own telemetry stopped for good when a destination went silent.** Nothing on the export path
  bounded a request. The SDK's periodic reader documents that it enforces no export timeout and
  stops exporting new metrics if one never returns; the batch processors behind traces and logs
  block on their export the same way and then drop records once their queue fills; and
  `opentelemetry-otlp` applies the timeout it resolves only to an HTTP client it builds itself, not
  to the one this Client hands it. A destination that *refused* always recovered by itself, since
  OTLP/HTTP is a fresh request per interval and the next one simply succeeds. One that accepted the
  connection and then said nothing — a host asleep, a NAT that dropped its mapping, a network gone
  dark — held the exporter thread on a socket that never closed, and that signal stayed dead until
  the Client was restarted. An export now gives up after five seconds, half the reporting interval,
  in time for the next one to be tried on schedule.
  **What to do:** nothing. Telemetry that disappears during a network interruption now comes back by
  itself once the destination answers again. What the outage produced is still lost — there is no
  retry buffer, so expect a gap rather than a backfill.

- **A Server offering only telemetry destinations was ignored, and re-offered for ever.** With a
  `[telemetry_offer]` and no `[connection_offer]`, the Server sends a connection-settings message
  carrying no OpAMP settings — which is what the protocol asks it to do, and what its own test
  asserts. The Client required OpAMP settings to be present and dropped the message whole: no
  acknowledgement, so the Server's hash gate never closed and it re-sent the offer on every
  exchange, while own metrics, traces and logs never started. Such an offer is now applied in place
  and acknowledged, without a verification connection and without a reconnect — the protocol names
  three classes of destination with deliberately different sequences, and scopes its
  verify-by-connecting requirement to the OpAMP settings alone
  ([SEC-connection-settings-never-plaintext](docs/adr/SEC-connection-settings-never-plaintext.md)).
  A telemetry endpoint change no longer disconnects the fleet either.
  **What to do:** `[telemetry_offer]` alone is now enough; a `[connection_offer]` added only to work
  around this can be removed. A Server that can offer anything at all — settings, telemetry, or a
  `[client_ca]` — now declares `OffersConnectionSettings`, where before it declared the bit only for
  `[connection_offer]` and exercised the capability undeclared for the other two.

- **The Client kept reporting what a Server said it could not accept.** Capability negotiation is a
  MUST in both directions, and only two of the seven Server bits changed any behaviour here: package
  status went to Servers without `AcceptsPackagesStatus`, connection-settings status to Servers
  without `OffersConnectionSettings`. Both are now gated by one stated rule — optimistic until the
  Server has declared anything, binding once it has
  ([SEC-connection-settings-never-plaintext](docs/adr/SEC-connection-settings-never-plaintext.md)).
  A Server that has actually *sent* an offer still gets its acknowledgement whatever its bitmask
  says, because withholding it would leave that Server re-offering for ever. `remote_config_status`
  is deliberately never gated; the reasons are recorded at the code and in the conformance matrix so
  the non-gate is not mistaken for an omission.
  **What to do:** nothing against this project's Server, which declares what it exercises. This
  matters for third-party Servers (API-protocol-held-by-two-oracles): one implementing only the
  two mandatory bits now sees a Client that respects that.

- **A refused own-telemetry destination was acknowledged as applied.** A destination the Client
  would
  not use — cleartext beyond loopback, or one carrying `tls`/`proxy` settings — was written to the
  log and the offer was still reported `APPLIED`, so the fleet showed telemetry flowing that was
  not.
  The refusal now reaches the Server as a `FAILED` status naming what was dropped, including one
  found at startup when persisted settings are put back in force. An offered client `certificate` is
  now honoured rather than ignored
  ([CLT-client-measures](docs/adr/CLT-client-measures.md)):
  the exporter presents it, paired with the key this Client generated for its signing request. A
  `private_key` *in the offer* is refused by name — this Client's private key never leaves its host
  and is never accepted from the Server.
  **What to do:** check the fleet view after upgrading. A destination that was quietly refused will
  now show as `FAILED` with the reason; that is the gap becoming visible, not a new failure.

- **Own metrics were reported six times more slowly than the protocol recommends.** The Baseline's
  recommended reporting interval for own metrics is 10 seconds; this Client sampled every 30 s and
  left the OpenTelemetry SDK's periodic reader at its 60 s default, so a backend saw a value once a
  minute. Both are now 10 s, driven by one constant — exporting more often than sampling would only
  ship each value repeatedly.
  **What to do:** expect roughly six times the metric volume per Agent from a fleet that has an
  `own_metrics` destination offered. Traces and logs are unaffected; neither is on an interval.

- **Buffered spans and log records were lost on every stop.** The daemon returned without flushing
  its OTLP exporters, so the records explaining a shutdown — the ones that matter after a crash and
  restart — never left the host. Both exit paths now flush first.

- **Throttling and backoff follow the protocol.** A `503` or `429` on plain HTTP was treated as a
  generic error and the next poll went out on the ordinary interval; `Retry-After` is now waited out
  (30 s when the Server names no interval). A `413` no longer arms a full state report, which had
  made the *next* request larger than the one just refused. And the reconnect backoff now carries
  jitter, so a fleet coming back after a Server restart spreads over each interval instead of
  arriving on the same instants.
  **What to do:** nothing. A Server that never throttles sees no change.

- **An agent that claims a package version it is not running is offered that version again.** Until
  now the version an Agent reported *installed* for a package settled the matter, so a host whose
  record outlived its binary — a version switch that did not take effect, or an older Client
  reinstalled on top of the state directory — was held back for good: the fleet view showed
  `pkg: supervisor 0.4.1` on an agent reporting 0.4.0, and neither the rollout act nor the waiting
  list would offer it anything. A Set is now held against **both** versions an Agent reports
  ([SRV-deployments-and-pinned-rollouts](docs/adr/SRV-deployments-and-pinned-rollouts.md)): it must
  be greater than the lower of the two, and never lower than the version the package status claims —
  so what a program says it is running can admit a package, and can never propose moving one
  backwards. The Client side matches: an offer for its own package is settled by the version this
  process runs rather than by a hash in its record, and a self-update is only reported as installed
  by the version that actually came up.
  **What to do:** upgrade the Server — this reaches the agents already out there without touching
  them. Expect an agent whose program numbers itself below its package (a Collector calling itself
  `0.98.0` under an `otelcol` Set at `2.0.0`) to appear as waiting for that Set; rolling it out
  re-installs bytes it already has, and the per-agent refusal now names both versions it read.

- **A Client is no longer offered the version it already runs — or an older one.** A Set reached
  Clients that were already running its version, and a Client running a newer development build was
  offered the older release — a downgrade of the program that manages the host. Both came from the
  same gap: since
  [SRV-deployments-and-pinned-rollouts](docs/adr/SRV-deployments-and-pinned-rollouts.md) a Set
  reaches an Agent only as an upgrade over what that Agent reports *installed*, and a Client that
  arrived by `.deb`, `.rpm`, MSI or by hand had installed no package, so it reported nothing and
  there was nothing to hold the Set against. A Client now reports the version it runs under the name
  `[self_update]` consents to, from its first report, whatever put the binary there.
  **What to do:** nothing — the fleet view simply gains a package line for every Client, reading
  `Installed` at the version that host runs. One behaviour changes with it: a hand-installed Client
  is no longer taken over by a package published at the version it already is; it comes under
  package management with the next release that is genuinely newer.

- **…and the Server catches the Clients that cannot report it.** The fix above only reaches a host
  once it runs this version — a Client already in the field will never report a package version,
  because the code that would report it is the code it does not have. So the Server now measures
  such an Agent by the version it reports *running*, its `service.version`
  ([SRV-deployments-and-pinned-rollouts](docs/adr/SRV-deployments-and-pinned-rollouts.md),
  amending [SRV-deployments-and-pinned-rollouts](docs/adr/SRV-deployments-and-pinned-rollouts.md)
  point 2). A version reported for the package itself still wins over it, and one nothing can order
  — a GLPI Agent's `1.19`, an appliance's `24.04.1` — says nothing rather than blocking, so no Agent
  becomes unreachable by numbering itself its own way.
  **What to do:** upgrade the Server and your existing fleet stops being proposed what it already
  runs. One door closes: a program that reports its version cannot be replaced by the fleet's
  package of that *same* version — publish the artifact under the next version to adopt it. Taking
  a host over from a machine-installed program is unaffected: that route declares no packages at
  all, and the fleet-owned form starts from an empty program directory.

## [0.3.2] - 2026-08-17

### Added

- **Basic authentication for the REST API and the UI**
  ([SEC-admission-bootstrap-ca-optional](docs/adr/SEC-admission-bootstrap-ca-optional.md)).
  `[rest.auth.basic_users]`
  in `server.toml` — `user = "password"`, several allowed — guards the **whole** Operator plane:
  `/api/v1/…`, the OpenAPI document, `/api/v1/docs`, and the UI at `/`. A request without a matching
  credential is answered `401` with a `WWW-Authenticate: Basic` challenge, which is what makes a
  browser ask for the password, so the bundled UI needs no login page and no session. Absent, the
  plane stays open exactly as before — the loopback default of SEC-tls13-transports-bounded
  is what protects it then. **What to do:** nothing, unless you publish that plane. If you do, add
  the section — and pair it with `[tls]` or a TLS-terminating proxy, since Basic sends the password
  on every request; the Server warns at startup if you have not. Existing tooling needs no new flag:
  the credential rides the URL (`curl -u user:pass …`, `--server http://user:pass@host:4321`). Two
  limits, stated plainly: everyone listed can do everything (authentication, not authorization), and
  passwords sit in `server.toml` verbatim, as `[auth]`'s already do. The Agent plane is untouched —
  Agents and package downloads carry no operator credential and never will.

### Changed

- **The REST API and the UI moved to their own port, on loopback**
  ([SEC-tls13-transports-bounded](docs/adr/SEC-tls13-transports-bounded.md),
  superseding the single-listener decision of
  [DEV-programs-run-on-tokio-axum](docs/adr/DEV-programs-run-on-tokio-axum.md)). The Server
  now serves two planes, split by audience. The **Agent plane** keeps `listen` (`0.0.0.0:4320`): the
  OpAMP endpoint
  and the package download an offer's `download_url` points at. The **Operator plane** is new —
  `[rest] listen`, `127.0.0.1:4321` by default — and carries the REST API, the API docs, and the
  bundled UI. Nothing authenticates that plane yet ([`[auth]`](config/server.toml) guards the OpAMP
  endpoint and nothing else), so its reachability is its only protection, and it carries the
  authority to reconfigure and re-package the whole fleet: hence loopback. Authenticating it is now
  a decision about one listener instead of a per-path exemption on a shared one — which is the point
  of the move.
  **What to do:** change the address in every operator tool, script, and bookmark from
  `:4320/api/v1/…` to `:4321/api/v1/…`, and open the UI at `http://<server>:4321/`. To reach it from
  another host, either tunnel (`ssh -L 4321:127.0.0.1:4321 <server-host>`) or put
  `[rest]` / `listen = "0.0.0.0:4321"` in `server.toml` deliberately. **Clients need no change at
  all** — the endpoint, the offered `download_url`, and `advertised_url` all keep working as they
  are. The two addresses must differ; equal ones are refused at startup by name.

### Fixed

- **`opamp-package-fetch` says why an upload was refused, instead of "cannot reach".** The Server
  decides some uploads before it reads a byte of the artifact — an identity nobody created, a Set
  already rolled out and therefore immutable
  ([SRV-deployments-and-pinned-rollouts](docs/adr/SRV-deployments-and-pinned-rollouts.md)), a
  package store at its ceiling
  ([PKG-signed-packages-and-delivery](docs/adr/PKG-signed-packages-and-delivery.md)). With hundreds
  of megabytes already in flight that answer races the upload, the connection resets, and what the
  tool could report was a transport error naming the one thing that was *not* the problem: the
  Server had answered, and said why. It now asks a second time with an empty artifact — refused in
  its own right, so the probe can store nothing — and reports the Server's status and message.
  Transport errors that are genuine read better too: the cause beneath `reqwest`'s own layer is
  printed rather than swallowed, on downloads as well as uploads. **What to do:** nothing. An upload
  that has been failing with `cannot reach …` will name its reason on the next run.

## [0.3.0] - 2026-08-15

### Changed

- **Publication is gone; a rollout is an explicit act, per Agent or per resource**
  ([SRV-deployments-and-pinned-rollouts](docs/adr/SRV-deployments-and-pinned-rollouts.md)). Saving a
  Configuration or a package Set never distributes anything, and there is no draft/published state
  any more: what an Agent runs is its **assignment**, written only by a rollout act — `POST
  /api/v1/configurations/{name}/rollout` or `POST /api/v1/packages/{name}/{type}/{version}/rollout`
  for every currently matching Agent, or `POST /api/v1/agents/{uid}/rollout` for one. An act pins
  the content as of that press; later saves wait, visible per Agent in the fleet view
  (`pending_configurations`, `pending_packages`), as does an Agent that enrols or starts matching
  later. Selector edits and label moves no longer distribute either. Deleting a Configuration or
  a Set removes it from every assigned Agent. Package rollback is the same act pointed at the
  older version.
  **What to do:** replace every `PUT …/publication` call with the matching `POST …/rollout`;
  after adding hosts, press the resource's rollout (or the new host's) — nothing reaches them by
  itself any more. Existing stores migrate as "rolled out to what was published", so a running
  fleet is not changed by the upgrade. The `published`/`pending_changes` fields left the API.

### Added

- **A package artifact may be a `.zip`.**
  The
  Client now opens three containers, still decided by leading bytes: `.tar.gz`, `.7z`, and
  `.zip` — as a single-file package and as a tree (`program_path`), held to the same member
  rules as the others (no links, no paths climbing out, the same member and size bounds). Zip
  support is **read-only and unencrypted**: an encrypted member is refused with a message
  pointing at `.7z`, which is what `[packages] archive_key` opens. This exists so an upstream
  build published as a zip can be uploaded or
  referenced exactly as published, with upstream's own SHA-256 as the hash every Agent verifies.
  **What to do:** nothing, unless you relied on a `.zip` artifact being installed *as* the
  program. That was never useful — the agent would not start — but it did leave the file in
  place; such an artifact is now unpacked instead. Nothing else changes: `.tar.gz` stays the
  right container for a tree on Unix, being the one that carries file modes.
- **The operator tools moved to their own crate**
  ([DEV-crates-cut-by-concern](docs/adr/DEV-crates-cut-by-concern.md)).
  `opamp-package-sign` and the new `opamp-package-fetch` are `crates/package-tools`, not binaries
  of the Client: the crate that runs on every managed host no longer carries tooling that never
  runs there. The binaries keep their names and their behaviour.
  **What to do:** nothing, unless you build them by crate — `cargo build -p client --bin
  opamp-package-sign` becomes `-p package-tools`. `cargo run --bin opamp-package-sign` is
  unchanged, because `--bin` resolves across the workspace. A release ships neither tool, as
  before.
- **`opamp-package-fetch`, an operator tool that fetches an upstream release and makes it a
  package.** It knows where the OpenTelemetry Collector (`otelcol`, `otelcol-contrib`)
  publishes, offers the last five versions and the platforms that release
  actually carries, verifies every download against the SHA-256 upstream published, and uploads
  each artifact as its platform's entry when told to. Interactive by default; `--agent`,
  `--version`, `--platform`, `--out-dir`, `--server` and `--no-upload` make it scriptable.
  Artifacts travel **as published** wherever upstream's container is one a Client can open, so
  the hash the fleet verifies is the one on the release page. See
  [the tools page](docs/manual/tools.md#package-fetch).
  **What to do:** nothing; it is a new tool beside `opamp-package-sign`, which still builds an
  artifact out of any program you have.
- **A `command` Supervisor can reload instead of restart**
  ([CLT-plugins-act-through-the-core](docs/adr/CLT-plugins-act-through-the-core.md)). A
  `[[supervisor]]`
  block of `type = "command"` may set `reload_signal = "HUP"` (`"USR1"` and `"USR2"` are also
  accepted, with or without a `SIG` prefix): a configuration change is then applied by sending that
  signal, and the process keeps running with its in-flight state. If the signal cannot be delivered
  or the process dies on it, the Supervisor falls back to the restart, so the apply still lands.
  Linux/macOS only — on Windows a set key is refused at startup.
  **What to do:** nothing; the key is opt-in. Set it only for a program that genuinely re-reads
  its configuration on the signal.

### Changed

- **Removing a Supervisor now deletes its directory**
  ([CLT-supervisor-set-and-log-level](docs/adr/CLT-supervisor-set-and-log-level.md)). When
  an applied Supervisor set removes a Supervisor, the Client stops it as before and then deletes
  `<supervisor_dir>/<name>/` whole — the Client-owned program, staged packages, written
  configuration entries, and the `instance-uid`. Re-adding the same name later starts a genuinely
  fresh Agent with a new identity; the Server keeps the old Agent's record as disconnected. A
  program named by an absolute path is the machine's file and stays untouched — only the state
  directory goes. A directory the Client cannot delete, or one orphaned by editing
  `client.toml` by hand while the Client was down, is reported in the log at startup and never
  deleted automatically.
  **What to do:** nothing before the upgrade. Be aware that removing a Supervisor from a Client
  is now destructive on that host — re-adding it restores service, not history.

- **The OpAMP Protocol Baseline moved to `v0.20.0`** ([PR
  #385](https://github.com/open-telemetry/opamp-spec/pull/385)).
  Upstream renamed the `AgentConfigFile` message to `AgentConfigObject` and clarified that an empty
  configuration-map key is always allowed. This is a **wire-compatible** change — the field numbers
  and the `config_map` shape are unchanged, so a Server and Client on either version interoperate,
  and this project already keyed the map by the Configuration name and never rejected an empty one.
  The vendored schema now lives at `crates/opamp/proto/v0.20.0/`, and the generated Rust type is
  `opamp::proto::AgentConfigObject`. See [`docs/CONFORMANCE.md`](docs/CONFORMANCE.md).
  **What to do:** nothing — no operator action, and nothing changes on the wire.

### Fixed

- **The Client stops its Managed Processes cleanly when it updates itself.** The self-update
  restart path exited without running the graceful shutdown CLT-self-update-one-lifecycle
  specifies, so the Managed Processes were left to the service manager. On systemd the unit's cgroup
  reaped them; on a manager that does not (launchd, the Windows SCM, a foreground or non-cgroup
  container run) they were orphaned, and the restarted Client spawned duplicates that fought over
  their ports. The self-update
  exit now stops the Managed Processes and sends the goodbyes first, on both transports, exactly as
  an ordinary shutdown does.
  **What to do:** nothing.

### Changed

- **A Managed Process's package updates no longer loop, and keep a fallback**
  ([PKG-signed-packages-and-delivery](docs/adr/PKG-signed-packages-and-delivery.md)). Three changes
  to how a Supervisor applies a package (PKG-signed-packages-and-delivery):
  - A **first** install that will not start is no longer discarded — the verified program is kept in
    place and reported `InstallFailed`. Previously it was removed, which emptied `program/` and set
    the Server re-offering the same artifact in a download-crash-rollback loop.
  - A program that **keeps failing to start** is held after a few attempts instead of being
    restarted forever (the give-up the Client's own self-update already uses). The Agent reports
    `not restarting: the program keeps failing to start`.
  - A **successful** update keeps the version it superseded for a window before deleting it, so an
    operator has a fallback. New `[updates] retain_previous_secs` (default one day), overridable per
    `[[supervisor]]` block with `retain_previous_secs`; `0` restores the old delete-on-success.

  **What to do:** nothing to keep working. If a rollout of a package that crashes on start had been
  looping, it now stops on its own; and a superseded version now occupies disk for up to a day per
  Supervisor — lower `retain_previous_secs`, globally or per block, on a host that cannot spare it.

## [0.2.6]

### Added

- **The fleet table shows each Agent's reported health.** A new *Health* column carries the
  Agent's own status string (e.g. `no process installed`) with the reported reason beneath it,
  so a Supervisor whose Managed Process will not start is visible at a glance instead of hiding
  behind a green *Connected* — which only ever said the connection is open. Agents that report
  no health show a neutral `—`. For API consumers, `GET /api/v1/agents` gains `health_error`
  (`ComponentHealth.last_error`) beside the existing `healthy` and `health_status`.
  **What to do:** nothing — the column and field appear on upgrade.

### Security

- **A Server-delivered `[[supervisor]]` block may name only a program the Client owns**
  ([CLT-supervisor-set-and-log-level](docs/adr/CLT-supervisor-set-and-log-level.md)).
  A Configuration typed `opamp-fleet-client` that pushes a Supervisor set
  (CLT-supervisor-set-and-log-level) is now refused (`FAILED`, nothing stopped or written) if
  any block
  names its program by an **absolute path** — that would let the Server spawn a machine binary that
  never passed through package signing. A bare file name — the Client-owned, package-updatable case
  — is unaffected, as is an absolute-path Supervisor an operator writes in `client.toml` by hand.
  **What to do:** if you deliver a Supervisor set over the wire, name each program with a bare file
  name (delivered by package); machine binaries stay in the host's local `client.toml`.

- **The Server bounds how many Agent records it holds** — a new `max_agents` in `server.toml`
  (default 100 000). A report bearing a *new* `instance_uid` past the ceiling is answered
  `Unavailable` (retry later) instead of admitted, so a peer minting fresh self-asserted UIDs
  (SEC-admission-bootstrap-ca-optional) cannot exhaust memory and disk; Agents already known keep
  reporting. **What to do:** nothing for a normal fleet. A very large deployment can raise
  `max_agents`; the real defence against an anonymous flood is `[auth]`
  (SEC-admission-bootstrap-ca-optional), and this is the backstop while it is off.

- **The Server warns at startup when a credential-bearing offer runs without `[auth]`.** A
  `[connection_offer]` credential (SEC-connection-settings-never-plaintext) or `[telemetry_offer]`
  headers (CLT-client-measures) are handed to any Agent that connects; with the OpAMP
  endpoint open (no `[auth]`), that means any anonymous peer. The offer still works — this is a loud
  log
  line, not a refusal, so zero-config operation is unchanged.
  **What to do:** set `[auth]` to gate credential delivery, or accept the exposure knowingly.

- **Hardening, no operator action.** A Server-offered package whose name could escape the staging
  directory is refused (path traversal); `client.toml` keeps its `0600` mode when a Supervisor set
  is rewritten, so the OpAMP credential is not left world-readable; archive listing and member
  skipping are bounded against a decompression bomb; the certificate the Server issues to an Agent
  is forced to a client-auth leaf regardless of what the CSR requested (no CA certificate from a
  crafted request); and the bundled UI escapes `'` and `` ` `` so agent-reported strings cannot
  break out of an HTML attribute.

## [0.2.5] - 2026-08-12

### Changed

- **Saving a Configuration no longer distributes it**
  ([SRV-deployments-and-pinned-rollouts](docs/adr/SRV-deployments-and-pinned-rollouts.md)).
  `PUT /api/v1/configurations/{name}` now stores a **draft**; releasing it is its own act,
  `PUT /api/v1/configurations/{name}/publication` with `{"published": true}`, and editing a
  published Configuration stages the change (`pending_changes: true`) until the next publication.
  In the bundled UI the button that used to read *Save & distribute* is now *Save*, and *Publish*
  is what changes the fleet. Retracting (`{"published": false}`) removes the entry from every
  composed config map, which matching Agents apply.
  **What to do:** Configurations stored before the upgrade load as published and stay in force —
  running fleets are untouched. Scripts that `PUT` a Configuration and expect delivery need the
  one extra publication call.

- **A configuration offered to the Client's own Agent now means something — its Supervisor set**
  ([CLT-supervisor-set-and-log-level](docs/adr/CLT-supervisor-set-and-log-level.md)). A
  Configuration typed `opamp-fleet-client` carries `[[supervisor]]` blocks; a matching Client
  stops what left the set, writes the blocks into its own `client.toml` (preserving the
  operator's comments and everything outside them), and starts what arrived — unchanged
  Supervisors are not touched. Every other top-level key in the offered document is ignored: the
  endpoint, credentials, and state directory can never arrive over the wire. Previously the
  Client's Agent stored any offered configuration and reported `APPLIED` without doing anything.
  **What to do:** state whom your Configurations are for
  (`service_name`,
  [SRV-configurations-compose-one-map](docs/adr/SRV-configurations-compose-one-map.md)). An
  *untyped* Configuration with a Selector the Client matches now reaches its Agent too, and a body
  that is not TOML `[[supervisor]]` blocks is reported `FAILED` instead of a hollow `APPLIED` — the
  fleet view shows the reason. Nothing changes for the Supervisors' own configurations, and a fleet
  that never publishes a `opamp-fleet-client`-typed Configuration keeps running its locally written
  blocks.

### Added

- **A Configuration can state the Agent type it is for**
  ([SRV-configurations-compose-one-map](docs/adr/SRV-configurations-compose-one-map.md)). The
  optional `service_name` field is compared raw against the `service.name` an Agent reports, before
  the Selector; unset keeps today's meaning, every type. The bundled UI offers the types the fleet
  currently reports as suggestions.
  **What to do:** nothing — existing Configurations are untyped and match as before. Prefer the
  field over a `service.name` Selector pair when creating new ones.

## [0.2.4] - 2026-08-12

### Added

- **The Client's own configuration is visible in the fleet view.** The Client's own Agent now
  reports its `client.toml` as its effective configuration — previously the column stayed empty
  for every Client. Credential values (`[auth]`'s `bearer_token` and `password`, `[packages]`'s
  `archive_key`) are masked as `***` before the file leaves the host, since the Server persists
  what it receives. In the fleet table, clicking an Effective-config cell opens the whole
  configuration in a dialog.
  **What to do:** nothing. Note that the redacted file is now part of the Agent record the Server
  stores under `agents/`.

### Changed

- **The Linux service executes from `/opt`.** A default system install's executable layout —
  `versions/` and the `current` pointer — now lives at `/opt/opamp-fleet/client/<instance>`
  instead of under `/var/lib`, where SELinux-enforcing hosts (Fedora, RHEL, SUSE 16) never let
  systemd start it (`status=203/EXEC`); `client.toml` and `state/` stay at
  `/var/lib/opamp-fleet/client/<instance>`, and `--root` still puts everything under the one
  directory it names
  ([CLT-installed-service-and-layout](docs/adr/CLT-installed-service-and-layout.md)). **What to
  do:** nothing on a packaged (`.deb`/`.rpm`) host — the upgrade re-registers the unit against
  `/opt`,
  restarts the service if it was running, moves no data, and cleans the orphaned binaries out of
  `/var/lib`. A *manual* Linux system install (`.7z`, no `--root`) should re-run
  `opamp-fleet-client service install` once after the update, then delete the leftover `versions/`
  and `current` under `/var/lib/opamp-fleet/client/<instance>`.

## [0.2.3] - 2026-08-12

### Added

- **The fleet survives a Server restart.** Agent records now persist — one JSON file per Agent
  under `<config_dir>/agents/`, behind a storage port a database or external store can replace
  ([SRV-fleet-record-agents-hosts](docs/adr/SRV-fleet-record-agents-hosts.md)). After a restart
  every Agent the Server knew keeps its row, its last-reported build, health, and configuration
  state, shown as disconnected until it reports again; a reconnecting Agent's compressed heartbeat
  is accepted without a fleet-wide `ReportFullState`, and a queued restart survives. Only
  connectedness stays runtime-only — it is derived from live evidence, never restored. A heartbeat
  writes nothing to disk; a graceful stop (Ctrl-C/SIGINT) flushes current timestamps.
  **What to do:** nothing. Note that forgetting an Agent (`DELETE /api/v1/agents/{uid}`) is now
  also what frees its stored record, and that reported effective configurations — which may embed
  credentials — now persist under the owner-only `agents/` directory.

### Changed

- **A package is now a versioned Set, and the package API changed shape for it.** A Set is
  identified by *name, Agent type, and version* — stated at creation, never edited; it may define
  a Selector, holds one entry per platform (an upload, or a source URL + sha256, optionally
  signed), and **saving never distributes**: every Set is a draft until
  `PUT …/publication` releases it, and a published Set's entries are immutable
  ([PKG-signed-packages-and-delivery](docs/adr/PKG-signed-packages-and-delivery.md)). Among Sets of
  one name the most specific Selector wins and, at equal specificity, the greater version — so a
  canary ring is one Selector edit, and a rollback is retracting the newest version (the hidden
  one-step history of PKG-signed-packages-and-delivery is gone; old `previous` artifacts migrate to
  unpublished Sets of their version). The routes moved to
  `/api/v1/packages/{name}/{agent_type}/{version}` with `…/entries/{os}/{arch}` beneath; `…/type`
  and `…/rollback` are gone. The Packages tab is now a master–detail view: a table of Sets, a detail
  form for the selected one (Create/OK/Cancel/Delete, publish as its own button), hidden while
  nothing is selected. **What to do:** rewrite any script against the old package routes (see
  `config/server.toml` and the release notes for the new upload loop). The store migrates itself at
  first start — one Set per stored variant version — **except** a package that never got an Agent
  type: the Server refuses to start and names the file; delete it or re-create it as a Set.

- **The web UI is three tabs, and an Agent's details unfold on selection.** Agents, Packages, and
  Configurations each manage from their own tab; the active tab lives in the URL hash
  (`#packages`), so a reload — or a link handed to a colleague — comes back to it, and each tab
  carries its count. The fleet table shows one line per Agent (columns now: Name, Version,
  Operating System, Network, Configuration, Matched configs, Effective config, Seq, Last seen,
  Status); pressing a row makes that Agent the current one and unfolds its attribute chips,
  capabilities, and per-Agent actions beneath it. A Disconnected Agent now reads soft red instead
  of gray, and its badge carries a ✕ that forgets the Agent in place (SRV-fleet-record-agents-hosts)
  — the forget chip in the details stays, since an Agent behind a Gateway reads Connected however
  dead its host is. No operator action required.

## [0.2.2] - 2026-08-11

### Added

- **Agents report the host's network addresses, CPU model, and OS build.** Every Agent a Client
  presents now carries the OpenTelemetry `host.ip` and `host.mac` attributes — loopback excluded,
  deduplicated, IPv6 in RFC 5952 form, MACs hyphen-separated uppercase — plus
  `host.cpu.model.name` and, where the platform stamps one, `os.build_id`. The fleet table gains a
  **Network** column — the first address of each kind at a glance, the full lists in the tooltip
  and the attribute chips — and everything stays searchable like any other reported attribute
  ([CLT-client-measures](docs/adr/CLT-client-measures.md)). Addresses are
  re-read on each description, so a DHCP move shows up. No operator action required; note that host
  addresses
  are now visible to anyone who can read the fleet API.

### Changed

- **The Linux packages put a symlink on `PATH`, and removing them uninstalls every staged
  version.** The `.deb` and `.rpm` now deliver the binary to `/usr/libexec/opamp-fleet-client`;
  `/usr/bin/opamp-fleet-client` becomes a symlink through the install layout's `current` pointer
  ([CLT-installed-service-and-layout](docs/adr/CLT-installed-service-and-layout.md)), so
  `opamp-fleet-client --version` — and every other CLI call — answers for the binary the service
  actually runs, even after a fleet self-update or a hand-reinstalled older package. A real removal
  (`apt remove`, `dnf remove`) now also deletes the staged `versions/` and the `current` pointer,
  so a later install comes up on its own binary instead of a surviving newer one; the state
  directory and `client.toml` stay. `apt purge` deletes those too — the instance directory whole.
  **What to do:** nothing on upgrade — the package lays the link itself. Only automation that
  depended on the *delivered* file sitting at `/usr/bin/opamp-fleet-client` must switch to
  `/usr/libexec/opamp-fleet-client`.

- **The MSI's endpoint page comes prefilled with the development default**
  (`http://localhost:4320/v1/opamp`) instead of empty, so a local evaluation install is a
  click-through (CLT-installed-service-and-layout). Interactive installs only: clearing the field
  still means "configure later", a value passed as `ENDPOINT=` on the `msiexec` command line still
  wins, and a silent install (`/qn`) without one still writes no configuration — unattended
  deployments are unaffected.

### Fixed

- **The Windows MSI installs.** Every install from the `.msi` failed at the end of the progress
  bar with "A program run as part of the setup did not finish as expected" (error 1722) and rolled
  back. The custom action running `service install` quoted `[INSTALLFOLDER]` directly, and a
  directory property always resolves with a trailing backslash — which the C runtime reads as
  escaping the closing quote, so the root argument swallowed the rest of the command line and the
  install staged into an impossible path. The failed installs rolled back cleanly and left nothing
  behind; no cleanup is needed — install this version's `.msi`.

## [0.2.1] - 2026-08-11

### Fixed

- **The package-source probe can no longer be aimed at internal addresses (SSRF).** `PUT
  /api/v1/packages/{name}/source` probes the operator-supplied URL once; that URL and its headers
  are entirely caller-supplied, so the probe could be pointed at the cloud metadata endpoint
  (`169.254.169.254`) or other internal services and the answer reflected back. The probe now
  refuses a URL that resolves to a link-local, shared/CGNAT, or other never-routable address, and it
  no longer follows redirects (which could bounce a public URL onto such an address). Loopback and
  RFC 1918 / unique-local addresses stay reachable on purpose — an operator's mirror
  (PKG-signed-packages-and-delivery) legitimately lives on an internal network. No operator action
  required unless a source URL deliberately used a link-local or CGNAT host.

- **The body-less state-changing `POST` routes reject cross-site browser requests (CSRF).**
  `POST …/restart` and `POST …/rollback` are CORS "simple requests" a cross-origin page could fire
  at a logged-in operator's browser without a preflight. They now require Fetch Metadata to mark the
  request same-origin — a browser stamps `Sec-Fetch-Site` and forbids page scripts from forging it,
  so a cross-site call is refused with `403`. Non-browser clients (`curl`, a portal) send no such
  header and are unaffected; no API client or token changes. This is not operator authentication,
  which remains a separate decision (SEC-admission-bootstrap-ca-optional).

- **The package store has a whole-store size ceiling.** The upload route bounded a single artifact
  by `max_package_size_bytes` but nothing bounded the *store*, so a caller could fill the disk by
  uploading artifact after artifact under distinct names. Uploads are now also refused (`507`) once
  the stored artifacts reach the new `max_total_package_bytes` (default 16 GiB). **What to do:**
  nothing, unless a fleet's package set legitimately exceeds 16 GiB — then raise
  `max_total_package_bytes` in `server.toml`.

- **A Gateway now serves its downstream hop over TLS, and `[gateway.tls] client_ca_file` gates who
  may connect.** The `[gateway.tls]` section
  ([CLT-modes-and-gateway-bounds](docs/adr/CLT-modes-and-gateway-bounds.md),
  [SEC-admission-bootstrap-ca-optional](docs/adr/SEC-admission-bootstrap-ca-optional.md))
  was read and
  then ignored: the endpoint stayed plaintext and the client CA verified nobody, so the downstream
  `Authorization` credential travelled in the clear and any peer could connect and report under any
  `instance_uid`. The section now takes effect — the Gateway presents its `cert_file`/`key_file`,
  and
  when `client_ca_file` is set a downstream Agent **must** present a certificate that chains to it
  or
  the handshake is refused. **What to do:** an operator relying on that section for security must
  confirm downstream Agents now dial `wss://`/`https://` and, if a client CA is configured, carry a
  client certificate — connections that worked only because the boundary was silently off will now
  fail. A Gateway left without a `[gateway.tls]` section still serves plaintext, and now logs a
  warning saying so.

- **A Server-offered self-update version can no longer escape the install layout.** The offered
  version string becomes a directory name under `versions/` (CLT-installed-service-and-layout); a
  crafted value carrying `..` or a path separator (e.g. `1.0.0+../../../…`) could place the staged
  binary outside the layout
  and repoint `current` at it — an escape the package hash and signature never covered, because they
  sign the bytes, not the destination. The version is now validated before it names a path, and the
  staged directory is asserted to stay directly under `versions/`. No operator action required.

- **The Server-rotated connection credential is no longer left world-readable.** The
  `connection-settings.pb` in the state directory holds the `Authorization` value the Server rotates
  in (SEC-connection-settings-never-plaintext), which outranks the one in `client.toml`. It was
  written at the umask default (typically `0644`), so on a multi-user host any local user could read
  the live fleet credential. It is now written `0600` and its state directory `0700`. No operator
  action required.

- **The enrolment private key is written owner-only from the start.** `client-key.pem`
  (SEC-admission-bootstrap-ca-optional) was created at the umask default and narrowed to `0600` only
  afterwards, leaving a brief window in which another local user could read it. The mode is now set
  in the open call, closing the window. No operator action required.

- **A referenced package's private-source token is stored owner-only on the Server.** A referenced
  source (PKG-signed-packages-and-delivery) can carry headers — a bearer token for a private
  artifact host — that were persisted in the package store at the umask default, readable by other
  local users on the Server host. The store directory is now `0700` and its metadata files `0600`.
  The token remains, by design, cleartext at rest and delivered to every targeted Agent; the API and
  store docs now say so.
  **What to do:** prefer a narrowly-scoped, rotatable token for a private source.

- **The Client's OpAMP endpoint no longer follows HTTP redirects; artifact downloads follow a
  bounded
  chain.** The OpAMP endpoint is a fixed, operator-configured address, so its HTTP transport and the
  connection-settings probe now refuse redirects — a redirect there could only bounce an
  authenticated session elsewhere. Artifact downloads still follow redirects (a mirror is often a
  CDN
  that bounces to signed storage, PKG-signed-packages-and-delivery) but are now bounded to a short
  chain; integrity still rests on the content hash and signature, never on where the bytes came
  from. No operator action required unless an OpAMP endpoint was, unusually, served behind an HTTP
  redirect.

- **The Agent's state and configuration directories are kept owner-only.** The persisted state
  directory and the `config/` directory the Managed Process reads from were created at the umask
  default, and a config-map entry read by path (a `${file:...}` reference,
  SRV-configurations-compose-one-map) can be a certificate or a key — so on a multi-user host that
  material was world-readable. The directories are now `0700` and the stored configuration protobuf
  and each entry file `0600`; the Managed Process runs as the same user and still reads its own
  config. No operator action required.

- **The artifact staging directory is kept owner-only.** A downloaded artifact is verified and then
  re-opened by the installer; the staging directory was created at the umask default, so on a
  multi-user host another local user could swap the file in that window and defeat the hash and
  signature check it had already passed (TOCTOU). The directory (`packages/` under the Agent's state
  or supervisor directory) is now `0700`. No operator action required.

- **A Client that installs packages without a verification key now says so at startup.** Package
  signing is opt-in (PKG-signed-packages-and-delivery): with no `[packages] verification_key`, an
  offered package or self-update is accepted on the Server-supplied content hash alone, with no
  signature binding the bytes to a key the operator holds. That is unchanged — but a Client that
  accepts packages (a managed process's, or its own self-update) without a key now logs a warning at
  startup, so the weaker posture is a knowing choice rather than a silent default. **What to do:**
  to require an Ed25519 signature, set `[packages] verification_key` (see `opamp-package-sign`);
  otherwise nothing.

- **A package or self-update download now has a size ceiling.** The artifact was streamed to disk
  with no bound, so a malicious or compromised Server could answer the download with an endless body
  and fill the staging filesystem before the content hash — checked only once the whole stream lands
  — could reject it. The download is now capped at the new `max_artifact_size_bytes` (default one
  gibibyte, matching the Server's own per-package limit), enforced against an over-large
  `Content-Length` up front and while a chunked body streams in. **What to do:** nothing, unless a
  fleet distributes artifacts larger than 1 GiB — then raise `max_artifact_size_bytes` in
  `client.toml`.

- **A self-update can no longer be talked into a downgrade.** The install decision was "is the
  offered version different from the running one", so a compromised Server could offer an older,
  still-validly-signed release with a known vulnerability and the Client would install it — the
  Ed25519 signature is over the artifact bytes only and carries no version ordering. The Client now
  refuses an offer whose version has lower SemVer precedence than the one running; a rebuild of the
  same release and any newer version still install, and rollback to the *previous* version stays the
  crash-loop mechanism it always was. No operator action required.

- **A single downstream Gateway connection can no longer grow the routing state without bound.** For
  every distinct `instance_uid` a downstream peer reported, the Gateway grew its per-connection,
  registry, and pool maps; one hostile or buggy peer streaming endless fabricated `instance_uid`s
  was an unbounded-memory denial of service. A connection is now capped at the new
  `[gateway] max_carried_agents` (default 10000): past it a report for a *new* Agent is dropped
  while
  the Agents already carried keep being served. **What to do:** nothing, unless a single nested
  Gateway carries more than 10000 Agents on one connection — then raise `max_carried_agents`.

- **The WebSocket transport marks the `Authorization` header sensitive.** The HTTP transport already
  flagged the credential so it is redacted from any debug formatting of the request; the WebSocket
  path did not, so the value could surface in a log line. It now matches. No operator action
  required.

## [0.2.0] - 2026-08-10

### Added

- **A release now ships native installers: `.deb`, `.rpm` and `.msi`**
  ([CLT-installed-service-and-layout](docs/adr/CLT-installed-service-and-layout.md)). They sit
  *beside* the five `.7z`
  archives, which are unchanged and are still the artifact a Server offers for a Client self-update
  —
  the Client cannot open a `.deb`. Which to take: the installer to put the Client on a host, the
  archive to update a fleet.

  Each installer delivers the binary and then runs `opamp-fleet-client service install` itself, so
  the layout, the systemd unit and the SCM entry are the ones the Client has always made. No package
  ships a unit file of its own.

  Two behaviours to expect, both deliberate:

  - **`apt install` leaves the service registered and stopped.** This departs from the usual Debian
    enable-and-start. A Client with no configuration dials the development default and manages
    nothing, and a package must not manufacture that state on every host it touches. The
    post-install
    prints the two remaining steps: `service install --endpoint …`, then `systemctl start`.
  - **After a fleet self-update, `dpkg -l` reports the version the *package* delivered, not the one
    running.** The service runs the binary under `<root>/current/`, which no package manager owns —
    which is exactly what keeps the next `apt upgrade` from reverting a Server-driven update.
    `opamp-fleet-client --version` and the fleet view are the truth.

  The `.msi` asks for the installation folder and the Server endpoint, and takes the same two as
  properties for an unattended install:
  `msiexec /i … /qn INSTALLFOLDER="…" ENDPOINT="wss://…/v1/opamp"`. Nothing is signed yet, so
  Windows
  shows an unknown publisher and `rpm` reports no signature. macOS keeps the archive only.

- **`service install --endpoint <url>`** writes the first configuration file without asking
  ([CLT-installed-service-and-layout](docs/adr/CLT-installed-service-and-layout.md)).
  It is what the installers above use, and what a provisioning run that has an endpoint but no
  terminal needs — `--interactive` is an error without one, on purpose. It writes the same file, is
  mutually exclusive with `--interactive`, and keeps an existing configuration rather than
  overwriting it. It takes **no** credential: a flag would stand in the shell history and the
  process
  list, which is why `--interactive` hides that prompt in the first place.

### Fixed

- **A Gateway now says why it hung up on an oversized message.** The Baseline answers a message past
  the size limit with a WebSocket close of `1009 Message Too Big`, and
  [`docs/CONFORMANCE.md`](docs/CONFORMANCE.md) claims it as implemented. The Server's endpoint did
  it; the Gateway's dropped the connection with no status at all, so a downstream Client saw a reset
  socket and could not tell an oversized report from a Gateway that had died — and retried into the
  same wall. An oversized frame is also a close now rather than a message quietly dropped while the
  socket read on.

- **A Gateway now accepts a gzipped report.** Accepting `Content-Encoding: gzip` is a Baseline MUST
  for anything serving OpAMP, and a Client in Gateway Mode
  ([CLT-modes-and-gateway-bounds](docs/adr/CLT-modes-and-gateway-bounds.md)) *is* an OpAMP server to
  the Agents behind it. The
  Server's endpoint implemented the rule; the Gateway's did not, and handed the compressed bytes
  straight to the protobuf decoder — so an Agent that compressed its reports worked against the
  Server and was answered `400 unreadable report` the moment a Gateway was put in front of it.

  The size limit applies **after** decompression, which is the other half of that MUST: a few
  kilobytes of gzip must not buy the hop gigabytes of memory. A body that decompresses past
  `max_message_size_bytes` is refused with `413`, and decompression stops at the limit rather than
  running to completion first.

  Both endpoints now read one implementation of the rule
  ([DEV-shared-communication-libraries](docs/adr/DEV-shared-communication-libraries.md)).
  Nothing to change on any host — an affected Agent works through a Gateway as soon as it runs this
  version.

- **`server --version` now names the build it is, not the release it is heading for.** It printed
  the
  bare number from `Cargo.toml` — `server 0.1.3` — where the Client on the same commit reported
  `0.1.3-dev+ade2775`. So a Server binary could not be told apart from the release it was on its way
  to, and named no commit; two binaries of one workspace disagreed about their own version.

  Both ends now read the same helper, `opamp::version::current()`, which
  [OPS-cargo-decides-product-version](docs/adr/OPS-cargo-decides-product-version.md) always required
  and the Server had opted out of
  ([OPS-cargo-decides-product-version](docs/adr/OPS-cargo-decides-product-version.md)). A
  development build reports `0.2.0-dev+<commit>` and a released one `0.2.0+<commit>`.

  **Anything matching the Server's `--version` output exactly has to be relaxed** — a check for
  `server 0.2.0` no longer matches a development build. Nothing else changes: the Client's string is
  what it always was, and no Agent, configuration or stored file is touched.

- **The fleet view shows an Agent's Instance UID again.** It had been the line under the agent name
  until [CLT-client-measures](docs/adr/CLT-client-measures.md) gave a
  row both the operator's name for an Agent and the type it reports, and the UID moved into the name
  link's tooltip — where nothing on a printed, screenshotted or scrolled-past row carried it. It is
  a
  third line in the name cell now, below the type, and one click selects the whole of it.

  That UID is what every REST call names an Agent by (`/api/v1/agents/{instance_uid}/…`), so reading
  a row in order to act on it needed the value in front of you rather than under the pointer.
  Nothing
  else changed: the fleet filter already searched the UID, and the row actions already carried it.

## [0.1.3] - 2026-08-09

### Changed

- **Delete in the package form removes one artifact, not the whole package.** It deletes the
  platform named in the form — the artifact the selected chip stands for — and leaves the other
  platforms of that name alone. Before, one press on a form filled from a `linux-amd64` chip took
  the `darwin-arm64` and `windows-amd64` builds with it.

  The package itself goes when its last artifact does, so nothing is left behind either. Deleting
  uninstalls nothing: an Agent keeps running what it took, exactly as retracting does
  ([SRV-deployments-and-pinned-rollouts](docs/adr/SRV-deployments-and-pinned-rollouts.md)).

  `DELETE /api/v1/packages/{name}` is unchanged and still deletes the whole package; the form now
  sends the `?os=…&arch=…` form of it that
  [PKG-signed-packages-and-delivery](docs/adr/PKG-signed-packages-and-delivery.md) added.

### Removed

- **The ↩ Roll back button is gone from the package form.** The store still remembers the version
  each artifact replaced
  ([PKG-signed-packages-and-delivery](docs/adr/PKG-signed-packages-and-delivery.md)) and
  `POST /api/v1/packages/{name}/rollback?os=…&arch=…` still puts it back — only the button is
  removed. The package list still shows `0.157.0 ← 0.156.0`, so what "back" would be is still on
  screen; asking for it is now a request rather than a press.

## [0.1.2] - 2026-08-09

### Added

- **The Server can label an Agent**
  ([SRV-fleet-record-agents-hosts](docs/adr/SRV-fleet-record-agents-hosts.md)).
  `PUT /api/v1/agents/{instance_uid}/labels` sets key/value pairs that join what a Selector matches,
  and the bundled UI has a `🏷 labels…` action on every fleet row.

  This removes the last per-host wiring. The attribute a staged rollout wants — `rollout = "canary"`
  — could only live in `[attributes]` in `client.toml`, so moving a host between rings meant editing
  a file on that host and restarting it. Now it is one API call, and it aims **both** halves of the
  targeting: the Configuration an Agent is sent and the package it is offered. A canary rollout of a
  new binary is a Selector of `rollout = canary` on the package plus a label on the hosts that
  should
  get it first.

  It takes effect immediately — a connected Agent is pushed what its new ring gets.

  **A label may not restate an attribute the Agent reports**; that is refused with `409`, naming the
  key. `os.type` and `host.arch` decide which artifact fits a machine and `service.name` decides
  which packages fit it at all, so a label that could outrank them would let a slip offer a host a
  binary built for another one. Fix a wrong reported value where it comes from, in that host's
  `client.toml`.

  Labels never travel to the Agent, are stored on the Server, and survive a restart. **Forgetting an
  Agent does not clear them**, so a host that comes back is in the ring it was put in; clearing them
  is its own call with an empty map. They are keyed by Instance UID, so an Agent the Server re-keys
  starts with none.

### Changed

- **A package is published before it is offered — uploading only stages it**
  ([SRV-deployments-and-pinned-rollouts](docs/adr/SRV-deployments-and-pinned-rollouts.md)). A newly
  created package is a **draft**: its artifact is stored, its type and Selector can be set, and it
  reaches no Agent until it is released.

  ```console
  $ curl -X PUT -H 'Content-Type: application/json' -d '{"published": true}' \
         http://<server>:4320/api/v1/packages/otelcol/publication
  ```

  Uploading used to *be* the rollout: the next Agent that fitted took the artifact, even while the
  package was still half described. Five platforms' artifacts can now be uploaded, typed and aimed,
  and then released together — and the moment a rollout starts is one named act rather than the side
  effect of a file transfer.

  `{"published": false}` **retracts** it: the offer stops for Agents that have not taken the
  package,
  and **nothing is uninstalled** — an Agent keeps running what it installed, exactly as when a
  Selector stops matching it (PKG-signed-packages-and-delivery). The protocol has no revert; this is
  not a recall.

  **Nothing that is already running stops.** A package stored before this state existed loads as
  published, so an upgrade withdraws no rollout in flight. And **replacing the artifact of a
  published package still distributes on upload** — that is the ordinary in-place upgrade; stage a
  replacement by retracting first.

  What changes for scripts: creating a *new* package now needs one more call. `targeted_agents`
  keeps counting what a package would reach, drafts included, because checking the aim before
  starting is what staging is for — `published` beside it is where "may the fleet have it" is read.
  In the UI, *Upload* and *Update* leave a package staged and **Offer** releases it; on a released
  package that button reads *Retract*, and the package list marks a draft.

- **The package form in the UI is one intent per button, and every one of them states the Agent
  type.** A package with no type is stored, looks uploaded, and is offered to nobody
  (PKG-signed-packages-and-delivery) — the form used to make that the easiest state to produce by
  hand, with the type one optional-looking
  field among several and a separate button to remember afterwards.

  Three actions replace *Upload & offer*, *Use source url*, *Set selector* and *Set agent type*:

  | | what it sends |
  | --- | --- |
  | **Upload** | the chosen file as the artifact for the platform named, then the Agent type and the
  Selector — a complete package from one press, created if the name is new |
  | **Update** | the same without new bytes: a source url replaces the artifact with one hosted
  elsewhere ([PKG-signed-packages-and-delivery](docs/adr/PKG-signed-packages-and-delivery.md)), and
  the type and Selector are set either way |
  | **Offer** | whom the package reaches, and nothing else: the type that arms it and the Selector
  that aims it. No upload, so correcting a rollout that reached nobody is one press |

  None of them runs without an Agent type, so the UI can no longer create a package that reaches
  nobody. *Close* is gone — the **Packages** button that opens the card also closes it.

  **A package chip toggles.** Clicking one fills the form from it; clicking the selected one again
  lets go, and the form describes no package in particular. Nothing is sent and nothing is deleted
  either way. The selection lives in the list, so undoing it is a press in the list rather than a
  button standing among the ones that write.

  The **Agent type** field now offers the types the fleet actually reports, with how many Agents
  report each. The comparison is raw and has no canonical set to fall back on
  (PKG-signed-packages-and-delivery), so a typo is a rollout that silently never starts — picking
  from the list is the spelling that matches. A type no Agent has reported yet can still be typed
  in.

  The **name** now stands alone on the first line, and is filled in rather than asked for: from the
  chosen artifact's file name, which states the package it belongs to
  (CLT-installed-service-and-layout), else a source url's last segment, else the Agent type folded
  into the CLT-installed-service-and-layout name grammar. It is derived again when a request is
  actually sent, so an artifact chosen and uploaded in one motion is named after itself. A name
  typed by hand outranks all three, and one that names a package that exists is not renamed by a
  correction to that package's type.

  Nothing about the API changed: the artifact, the source, the type and the Selector are still four
  requests over four sub-resources, and a package uploaded by script is still untyped until
  `PUT /api/v1/packages/{name}/type` is called. The type is never guessed from a name or a file
  name — that is the alternative PKG-signed-packages-and-delivery weighed and rejected.

### Fixed

- **A Client that was downgraded by hand went on reporting the version it had been updated to.**
  After a self-update, `service uninstall` followed by installing an *older* Client left the fleet
  view showing the package pill of the newer version — beside a **Version** column that correctly
  named the old one. The record of what the Client installed lives in
  `<state_dir>/installed-package.json`, and `service uninstall` deliberately deletes neither the
  install layout nor the state, so the older Client came up on top of the record its successor
  wrote.

  The wrong line in the view was the smaller half. The Server gates re-offering on the hash inside
  that record, so the host was **silently out of the rollout for good**: it believed it already ran
  the offered package and would never take it again.

  A record that does not name the version this binary *is* is now discarded at startup, with a
  warning in the log naming both versions. The Client then reports no package, the Server offers it
  again, and **the host is updated back to the published version.** That is the point — the Server
  decides what the fleet runs. To keep a host on an older Client, retract the package first
  (`PUT /api/v1/packages/{name}/publication` with `{"published": false}`,
  [SRV-deployments-and-pinned-rollouts](docs/adr/SRV-deployments-and-pinned-rollouts.md));
  retracting uninstalls nothing, so the host stays where it is.

  This is the Client's own package only. A Managed Process's package record is unchanged: only the
  program itself knows its version there, and it is reported by the version probe.

## [0.1.1] - 2026-08-09

### Added

- **A Client running as a service now writes its own log to disk**
  ([CLT-installed-service-and-layout](docs/adr/CLT-installed-service-and-layout.md)), at
  `<state_dir>/logs/`, one file per day with seven days kept.

  **On Windows this closes a hole**: the SCM discards a service's stderr, so a Client installed
  there had no readable log at all — a service that would not start left nothing behind to explain
  why. The file is written on Linux and macOS too, where it duplicates `journalctl` and
  Console/`log show`, so that the answer to "where are the logs" is the same on every platform and
  in a container, where neither exists.

  Running the Client in the foreground writes no file; stderr is already in front of you.

  It is not a replacement for `ReportsOwnLogs` (CLT-client-measures): that ships to a
  destination the Server offers, over a connection that must already work, and the failures most
  worth reading are the ones where it does not.

  The new `[logging]` section moves the directory, changes the retention, or switches it off:

  ```toml
  [logging]
  dir = "/var/log/opamp"   # default: <state_dir>/logs
  keep = 7                 # daily files kept, then deleted
  enabled = false          # write nothing
  ```

  **`keep = 0` is refused at startup** rather than read as "keep everything": on a fleet host the
  unbounded setting is the one that fills a disk, so switching the log off is spelled
  `enabled = false`. A log directory that cannot be written is reported and the Client runs anyway.

- **A package says how many Agents it reaches.** `GET /api/v1/packages` gains `targeted_agents`,
  and the package list in the UI shows `⚠ reaches no agent` when it is zero.

  This closes a silent failure the follow-ups of PKG-signed-packages-and-delivery and
  CLT-client-measures both named: a package can target nobody — through an Agent type
  that is unset or misspelled, artifacts for platforms nobody runs, or a Selector that matches no
  one — and
  none of those is an upload error. The package stored fine and reached no one, and nothing said so
  until somebody noticed the version had not moved.

  The count is the Server's own resolution of the offer, not a second calculation beside it, so it
  cannot claim a reach the fleet does not get. It counts the fleet **as reported so far**: a package
  staged ahead of the hosts it is meant for reads `0` legitimately, which is why it is a number to
  read rather than a rejected upload.

## [0.1.0] - 2026-08-09

### Added

- **An Agent can be forgotten**
  ([SRV-fleet-record-agents-hosts](docs/adr/SRV-fleet-record-agents-hosts.md)).
  `DELETE /api/v1/agents/{instance_uid}` drops what the Server knows about one Agent, and the
  bundled UI has a `✕ forget` action on every fleet row. A decommissioned host no longer occupies a
  row forever.

  **It reaches no host.** Nothing is stopped, nothing is uninstalled, and no credential is revoked —
  a credential here proves fleet membership, not one Agent's identity, so there is none to revoke.
  A Client that is still configured for this Server therefore reappears on its next report. To
  remove an agent for good, stop it on the machine; forgetting only tidies the view.

  It is refused with `409` while the Agent is still reporting — that is, while it is connected *and*
  something has been heard from it within the staleness budget. Forgetting drops the hashes that
  stop
  the Server re-offering, so a live Agent would be sent its configuration again, and a managed
  process restarts when one arrives. Stop the agent, or wait for it to fall silent.

  An Agent that was forgotten and comes back is offered its configuration, its connection settings,
  and its packages again. Packages cost nothing — the Client re-installs nothing it already has —
  but the configuration is applied again, which for a managed agent is one restart.

- **A fleet row now says when an Agent stopped talking**
  ([SRV-fleet-record-agents-hosts](docs/adr/SRV-fleet-record-agents-hosts.md)). `AgentView` gains
  `stale`, and the bundled UI shows it beside the connection pill.

  It is a second fact, not a replacement: `connected` still means "a connection carrying this Agent
  is open" — behind a Gateway, the *Gateway's* — and `stale` means nothing has been heard from the
  Agent itself for longer than its budget. `connected: true, stale: true` is exactly the gatewayed
  case, and it was invisible before.

  Only an Agent declaring `ReportsHeartbeat` can go stale: that capability is the promise that makes
  silence meaningful. The budget is the offered `heartbeat_interval_secs` times three, or
  `stale_after_secs` in `server.toml` (default 90) when no interval is offered.

  Nothing changes for a stale Agent — it keeps its configuration, its packages, and its identity,
  and its next report clears the flag. Nothing is stored and no timer runs.

- **Gateway Mode** ([CLT-modes-and-gateway-bounds](docs/adr/CLT-modes-and-gateway-bounds.md)): a
  Client can now stand at a network
  boundary, accept OpAMP from other Clients, and carry them upstream over a small pool of
  connections. This is the last of the specification's goals to be built.

  ```toml
  [gateway]
  listen = "0.0.0.0:4320"
  upstream_connections = 10       # a cap, not a count
  [gateway.tls]                   # optional; the downstream hop's own TLS
  cert_file = "gateway.pem"
  key_file = "gateway-key.pem"
  client_ca_file = "client-ca.pem"
  ```

  Point the Clients behind it at the Gateway's address instead of the Server's — nothing else about
  them changes, and the Server sees them as the Agents they are. Both transports are served
  downstream, so a polling Client works as well as a WebSocket one.

  **The pool costs what it uses.** `upstream_connections` is a ceiling: connections are opened as
  Agents appear, so a Gateway in front of three Agents holds three. Each Agent sticks to its
  connection for as long as it lives.

  **A Gateway makes no authentication decisions.** It forwards each peer's credential upstream
  untouched. Mutual TLS is per hop: `[gateway.tls]` verifies the Agents connecting *to* it, while
  the identity it presents *to the Server* is its own, from the top-level `[tls]` or the CSR flow.
  The Gateway's upstream endpoint must be `ws://` or `wss://` — a polling connection could not carry
  the Server's pushes to the Agents behind it, and the configuration says so at startup.

  **Two limits to know.** An Agent whose Client vanishes without saying goodbye stays "connected" in
  the fleet view until someone notices: the Gateway forwards no `agent_disconnect` it did not
  receive, because that would put words in an Agent's mouth. And when a pooled connection drops, the
  Server marks every Agent that rode it disconnected until each reports again — one heartbeat
  interval where one is configured.

- **Every Agent can now report its own telemetry** — metrics, logs, and traces — to a destination
  the **Server** names
  ([CLT-client-measures](docs/adr/CLT-client-measures.md)).

  Add a `[telemetry_offer]` section to `server.toml` with any of `metrics_endpoint`,
  `traces_endpoint`, `logs_endpoint` — full OTLP/HTTP URLs **with path**, e.g.
  `https://collector.example:4318/v1/metrics` — plus optional `[telemetry_offer.headers]` for an
  access token. Each signal is offered independently, and only to Agents that declare it.

  Nothing is configured on the Client, and that is deliberate: the capability means "report to the
  destination the Server specifies", so a destination in `client.toml` would be a private extension
  wearing its name. With no offer, nothing is sent and nothing is built.

  **What it sends.** Process metrics every 30 seconds — CPU, memory, uptime — for the Client's own
  process and for each Managed Process it started; the Client's own log output as OTLP records, with
  stderr unchanged; and one span per control-loop operation that already has a lifecycle (a
  configuration being applied, a package being installed, a self-update). The OTLP Resource carries
  the Agent's identifying attributes, so one host's several Agents stay apart at the receiving end.

  **What it does not send:** a Collector's *internal* telemetry. This Client must not touch a
  Managed Process's configuration (CLT-plugins-act-through-the-core), so what it reports is what it
  observes from the outside. Configure the Collector for its own internals as you would without
  OpAMP.

  **A cleartext destination is refused, not warned about.** `http://` beyond the loopback interface
  is rejected and reported back to the Server, because the stream carries identifying attributes and
  whatever the Client logs. The protocol explicitly permits this refusal.

- **Mutual TLS, with client certificates this Server issues itself**
  ([SEC-admission-bootstrap-ca-optional](docs/adr/SEC-admission-bootstrap-ca-optional.md)).
  Goal 17 is
  complete: the connection is encrypted, and the peer at each end can now be proved.

  **On the Server**, `[tls]` gains an optional `client_ca_file`. With it set, every request to
  `/v1/opamp` must arrive over a connection carrying a client certificate that bundle verifies.
  Client authentication stays optional at the TLS layer, because the same listener serves the REST
  API and the UI — a browser presents nothing and is unaffected.

  **Every configured proof must succeed** — this is the rule to read twice. `[auth]` alone behaves
  exactly as before. `client_ca_file` alone makes the endpoint certificate-only. **Both configured
  means both required**, not either one. So switching mutual TLS on can never widen admission; what
  it can do is lock out a host that has no certificate yet, which is why the order is: let the fleet
  enrol first, then set `client_ca_file`.

  **On the Client**, `[tls]` gains `cert_file` and `key_file` for an operator-provisioned identity —
  including the bootstrap certificate a fresh host enrols with. `ca_file` is now optional, so a
  `[tls]` section may carry only an identity and keep the public roots.

  **The Server can issue the certificates.** A new `[client_ca]` section in `server.toml`
  (`cert_file`, `key_file`, `validity_days`, default 90) makes the Server a local CA. A Client that
  has no certificate — or holds one two thirds through its life — generates a key **that never
  leaves the host**, sends a signing request, and receives the certificate as an ordinary
  connection-settings offer, which it proves by connecting with before the old one is replaced. It
  asks only when the Server declares that it signs, so a Server without `[client_ca]` is never
  asked.

  **Enrolling before enforcing** is therefore the migration: add `[client_ca]`, let the fleet come
  back with certificates (they appear in each Client's state directory as `client-cert.pem`), then
  add `client_ca_file` and, when every host is on a certificate, delete `[auth]`. A fleet that will
  run Gateways keeps `[auth]`: a Gateway terminates TLS, so the credential is the only per-Agent
  proof that survives the hop.

  **There is no revocation.** Short validity and renewal are what bound a certificate; ejecting a
  host faster than its certificate expires means rotating the CA. And an expired certificate locks
  a host out even with a valid credential — a Client switched off longer than its validity needs
  `client_ca_file` unset for as long as it takes to re-enrol.

- **A released `.7z` unpacks as an executable on Linux and macOS.** The member is packed with a
  Unix mode of `0755` (7-Zip's Unix-attribute convention), so `7z x` yields a binary that runs
  instead of one that needs a `chmod +x` nobody wrote down. `--format tar.gz` already did this in
  its tar header; the two containers now agree. Nothing changes for a package the Server delivers —
  the Client sets the mode itself when it installs one — and nothing changes for the Windows
  artifact, where the bit means something else and 7-Zip does not write it either.

- **`opamp-fleet-client service install --interactive` writes the first configuration.** A freshly
  downloaded
  Client has no `client.toml` — the release artifact is the bare binary — and installing without one
  produced a service that started, dialled `127.0.0.1`, and managed nothing. The flag asks for what
  a fresh host cannot guess (endpoint, Agent name, credential, a private CA when the endpoint is
  `wss://`/`https://`, and last, defaulting to *no*, consent for the Server to update this Client's
  own binary), writes the file, and validates it before registering the service
  ([CLT-installed-service-and-layout](docs/adr/CLT-installed-service-and-layout.md)).

  Nothing about existing invocations changes: the flag is opt-in, an existing file is kept rather
  than overwritten, and `--interactive` without a terminal on stdin fails instead of blocking a
  provisioning run. The credential is typed into a hidden prompt, so it stays out of the shell
  history and the process list, and on Unix the file is created mode `0600`. Installing *without*
  the flag now prints a warning when the configured path holds no file — the silence was the bug.

- **Released builds of the Client, one archive per platform.** A release publishes
  `opamp-fleet-client-<version>-<os>-<arch>.7z` for Linux and macOS on `x86_64` and `aarch64`, and
  Windows
  on `x86_64`, together with `SHA256SUMS`
  ([OPS-releases-glibc-floor-installers](docs/adr/OPS-releases-glibc-floor-installers.md)).
  Until now there was nothing to install but a build of your own.

  **The version is `[workspace.package] version` in `Cargo.toml`**, and the pipeline creates the
  `version/*` tag from it
  ([OPS-cargo-decides-product-version](docs/adr/OPS-cargo-decides-product-version.md)) — so a
  release is "merge the bump, run the workflow", and no tag is typed by hand. It refuses rather than
  guesses: a version that already has a tag or a release is spent, and the run says so before it
  builds anything — including a dry run, which is the run meant to catch a forgotten bump — and a
  binary that does not report the version its artifacts are named after fails the run.

  **Each archive is also a package artifact**: it holds the Client under the name the install layout
  gives it, so the file is uploaded exactly as downloaded and the published SHA-256 is the one an
  Agent verifies. When you hand one to a Server for a Client self-update, `?version=` takes the
  release number — the one in the file name.

- **`supervisor_dir`** (optional, top-level) places the per-Supervisor directories; the default is
  `<state_dir>/supervisors`, which is where they have always been. Set it to keep the Managed
  Processes' programs off a `noexec` mount, or off a volume sized for state rather than for a few
  hundred megabytes of Collector. Moving it on a running host leaves the old tree behind —
  `instance-uid` included — so each Supervisor re-registers as a **new** Agent on the Server;
  nothing migrates automatically.

- **`${supervisor_dir}` and `${config_dir}` in a `command` Supervisor's `args`, `working_dir`, and
  `env` values**
  ([CLT-plugins-act-through-the-core](docs/adr/CLT-plugins-act-through-the-core.md)),
  so a Foreign Agent's command line is derived from the same place the Client derives it from:

  ```toml
  args = ["-c", "${config_dir}/fluent-bit-conf"]
  ```

  An absolute path still works and is still wrong the moment `supervisor_dir` moves or the
  Supervisor is renamed — the process then starts happily on a file nobody writes to, with nothing
  reporting a problem. The shipped example carried exactly that mistake and now uses the
  placeholder. Any other `${…}` is passed to the process untouched, so an agent's own variable
  syntax keeps working; the flip side is that a misspelled placeholder is handed over rather than
  refused. The program itself (`binary`, `command`) is never substituted.

- **`opamp-package-sign pack`** builds a package artifact from a single-file program and prints its
  SHA-256, and **`opamp-package-sign sha256`** hashes an existing one — the value
  `PUT /api/v1/packages/{name}/source` needs for an artifact the Server will not hold
  ([PKG-signed-packages-and-delivery](docs/adr/PKG-signed-packages-and-delivery.md)). Until now the
  project could open the
  two container formats but gave an operator no supported way to produce one, and an encrypted
  `.7z` in particular had no answer at all.

  ```console
  $ opamp-package-sign pack --out promtail-3.0.0.tar.gz ./promtail
  $ opamp-package-sign pack --format 7z --archive-key "$KEY" --out promtail-3.0.0.7z ./promtail
  ```

  The member inside the archive is named after the packed file, which is what a Supervisor looks
  for; `--program-name` covers an upstream build whose file name differs. A `.tar.gz` is
  reproducible — modification time, owner, and group are zeroed — so repacking the same program
  does not produce a new hash and therefore no rollout. **There is no `zip`, and adding one is not
  a matter of a flag:** an artifact that is neither gzip nor 7z is taken to *be* the program, so a
  `.zip` would be installed over the binary unopened.

- **A user manual** at [`docs/manual/`](docs/manual/README.md) — Server and Client documented
  option by option, plus an end-to-end [rollout walkthrough](docs/manual/rollout.md) that installs
  and configures a Foreign Agent entirely from the Server.

- **`program_path` in a `[[supervisor]]` block delivers an agent that is more than one file**
  ([PKG-signed-packages-and-delivery](docs/adr/PKG-signed-packages-and-delivery.md)). An executable
  plus the shared objects it
  loads — Fluent Bit is the case — could not be a package before, because exactly one archive
  member was installed. Naming where the program sits inside the package unpacks the whole archive
  instead:

  ```toml
  [[supervisor]]
  type = "command"
  name = "fluent-bit"
  command = "fluent-bit"            # unchanged: the bare name is still the consent
  program_path = "bin/fluent-bit"   # where the program sits inside the package
  ```

  The tree lands in `<supervisor_dir>/<name>/program/tree/`, and the one it replaced is kept as
  `program/tree.rollback` until the new one has survived `apply_grace_secs` — put back **whole** if
  it has not. The path is matched from its end, so the version-named directory a release wraps
  everything in needs no mention and the value stays right at the next release.

  **Without `program_path` nothing changes**: one member, one file, same layout, same rollback.

  Unpacking a tree means the archive names paths, so every member is checked before anything is
  written and one bad member refuses the whole archive: a `..` or absolute path, a symbolic or hard
  link, more than 10 000 members, or more than 2 GiB unpacked. A `.tar.gz` carries file modes and
  is the right format for a tree; a `.7z` is opened too, but only the program is made executable.

### Changed

- **The connection-settings hash now covers the whole offer**, not just its OpAMP part — it has to,
  now that one offer can also carry telemetry destinations
  ([CLT-client-measures](docs/adr/CLT-client-measures.md)).

  One consequence on upgrade: every Agent's stored hash stops matching, so the Server sends its
  standing offer once more and each Agent verifies and re-applies it. That is one extra exchange per
  Agent, no reconnect and no downtime, and it settles by itself.

- **A connection-settings offer carrying `tls` or `proxy` is no longer acknowledged `APPLIED`.**
  The Client never implemented those two fields and dropped them silently while reporting success,
  so a Server offering either was told the settings were in force when they were not. It now applies
  everything it does honour — endpoint, credential, heartbeat, certificate — and reports `FAILED`
  with an `error_message` naming what it dropped
  ([SEC-admission-bootstrap-ca-optional](docs/adr/SEC-admission-bootstrap-ca-optional.md)).

  Nothing to do on any host. A Server whose `[connection_offer]` never carried those fields — this
  project's Server cannot — sees no change at all.

- **The Windows services list now shows a description**: **OpAMP Fleet Client for Windows**. It is a
  field of its own beside the display name, and nothing that registers a service fills it — so the
  Client had a display name and an empty Description column. It is the same text on every instance;
  the display name beside it (`OpAMP Fleet Client (prod)`) is what distinguishes them.

  An already-installed service keeps its empty description until it is registered again — the field
  is written at install time. `service uninstall` then `service install` fills it.

- **A Windows install without Administrator now says so before it writes anything.** `service
  install` asks the service control manager up front whether this process may register a service at
  all, and stops with the one thing that fixes it — open a shell with "Run as administrator" — if it
  may not.

  Before, the refusal came from `sc create` in the middle of the install, as a bare (and localised)
  `OpenSCManager` access-denied error, and only *after* the layout had been written: `%ProgramData%`
  lets an ordinary user create folders, so a staged version directory and a `current` junction were
  left behind by an install that had registered nothing. Delete such a root, or just re-run the
  install from an elevated shell.

  There is no UAC prompt, on any `service` verb: a running process cannot raise its own rights, so
  an elevated shell is the way in. The earlier, unreleased retry of a refused `sc.exe` call through
  `Start-Process -Verb RunAs` is gone — it sat *after* the registration, which is what gets refused
  first, so it could never fire.

- **Every Agent now reports the attributes the protocol names.** Alongside `os.type` and
  `host.arch`, an Agent reports `os.name`, `os.version`, `host.name`, and `host.id` — so a Selector
  can target a distribution release, or pin one machine by its host name.

  **`host.name` in particular was promised and missing.**
  [PKG-signed-packages-and-delivery](docs/adr/PKG-signed-packages-and-delivery.md) offers "a
  Selector matching that host's
  `host.name`" as *the* way to hold one host to one artifact; no Agent reported it, so such a
  Selector silently matched nothing. It works now.

  An attribute the host cannot answer is **left out rather than reported empty** — a container
  without `/etc/machine-id` reports no `host.id` — so a Selector on one reaches exactly the hosts
  that have it. Nothing has to be changed on any host; the new attributes appear on the next
  connection.

- **`service_namespace` in `client.toml`**, for the one attribute the protocol makes conditional on
  the environment ("if it is used in the environment where the Agent runs"). It is reported as an
  *identifying* attribute of every Agent this Client presents, which is where the protocol puts it —
  unlike `[attributes]`, which tags an Agent. Optional; absent reports nothing.

- **`opamp-fleet-client service install` without `--config` now bakes `<root>/client.toml` into the
  unit**,
  inside the install root, instead of `client.toml` resolved against whatever the working directory
  happened to be
  ([CLT-installed-service-and-layout](docs/adr/CLT-installed-service-and-layout.md)). A service
  manager's working directory is `/` or `System32`, so the old default pointed at a file the
  service could not have been relying on unless the install was run from exactly the right
  directory. **If you installed by running `install` from the directory holding your
  `client.toml`,** name it explicitly —
  `opamp-fleet-client service install --config /etc/opamp/client.toml` —
  or move the file to `<root>/client.toml`; the install prints the path it registered either way.

- **What a Client reports as its version now names the release it is heading *for*, not the one it
  descends *from*.** The base comes from `Cargo.toml` and git decides only the rest
  ([OPS-cargo-decides-product-version](docs/adr/OPS-cargo-decides-product-version.md)): a build with
  no release tag on its commit reports `0.1.0-dev+<hash>` where it used to report
  `0.0.0-dev+<hash>`. Nothing to do — but the fleet view, `opamp-fleet-client --version`, and the
  name of the versioned install directory all shift with it,
  so a host that has not changed will still look different after an upgrade. A commit carrying a
  `version/*` tag that names a *different* version than `Cargo.toml` no longer builds at all, rather
  than producing a binary that disagrees with its own tag.

- A Supervisor's package downloads are staged in its own directory
  (`<supervisor_dir>/<name>/packages/`) instead of `<state_dir>/packages/`, which the Client's own
  Agent keeps using. Any `*.staged` file left in the old location by an interrupted download is
  orphaned and can be deleted.
- A package artifact that is a bare program is now **moved** into place rather than copied, saving a
  second full write of it. An artifact that is an archive is still unpacked, so an upstream
  Collector release (`.tar.gz`) is unaffected.

### Fixed

- **An Agent that installed a package went on reporting the version it replaced.** The package
  itself was reported correctly — `Installed`, with the new version, in the fleet view's package
  pill — but the Agent's own `service.version`, which is the fleet table's **Version** column, still
  named the old one. On a first install onto an empty `program/` it named nothing at all, and the
  column stayed empty beside a package the Server had just seen installed.

  Only the program knows its own version, so the Client asks it: it runs the Managed Process's
  version flag (a Collector's `--version`, or a `command` Supervisor's configured `version_args`)
  and reports what it prints. That question was asked once, when the Supervisor started — never
  again after a swap replaced the binary it had asked. A Collector carrying the `opampextension`
  corrected itself the moment it next started and self-reported; one without the extension, and one
  with no configuration to run on yet, had nothing that ever would. Restarting the Client was the
  only cure.

  The program is now asked again after every successful swap, and the two sources — the probe and
  the extension's self-report — are merged per attribute instead of each replacing the other.
  Nothing to change on a host: an affected Agent reports its version within seconds of the next
  install, and a Client restart still fixes an Agent that installed before this version.

- **On macOS, a Client installed as a service could never update itself** — every offer was refused
  with "this Client does not run from a versioned install layout", and a torn `current` pointer was
  never repaired either. The service is registered against `<root>/current/client`
  (CLT-installed-service-and-layout), and asking the operating system what is running answers with
  that path on macOS and with the version directory behind it on Linux; only the second shape says
  where in the layout the binary sits. The path is now resolved before the layout is looked for, so
  both platforms answer the same. Nothing to change on a host: an affected Client picks its updates
  up as soon as it runs this version.

- **A Client that had just updated itself reported the update as failed, and then downloaded the
  artifact again — over and over.** After the restart the Server keeps offering the package until
  the Agent reports a terminal status for it; the Client answered "the offered version is the one
  already running" as an *error*, which is not terminal, so the offer came back and the whole
  artifact was fetched again every couple of seconds for as long as both ends were up. On a fleet
  that is a self-inflicted flood against the Server, and a successful self-update that shows as
  `InstallFailed` in the fleet view. The version already running is now reported `Installed`, which
  is both true and what the Baseline asks for: an Agent that already has the offered version "does
  not need to do anything". No configuration changes; a Client that was in this state leaves it as
  soon as it runs this version.

- **The fleet view now shows why an Agent refused a package offer**, in the new `package_error`
  field of `GET /api/v1/agents`. An offer refused outright has no package status to carry the
  reason — which is exactly what happens when the Client's own Agent is offered a package
  `[self_update]` did not name (CLT-self-update-one-lifecycle) — so the reason was reported by the
  Client, stored by the Server, and shown nowhere. It is now also logged.

### Changed — breaking

- **A package now states the Agent type it is built for, and reaches no Agent of another**
  ([PKG-signed-packages-and-delivery](docs/adr/PKG-signed-packages-and-delivery.md)).
  PKG-signed-packages-and-delivery made the Server refuse to send an artifact to a machine it cannot
  run on; this does the same for an Agent it
  was not built for. A Promtail artifact can no longer be swapped over a Collector because someone
  forgot the Selector.

  **Every existing package is inert until its type is set**, including one in the middle of a
  rollout. The Server starts normally and logs each untyped package by name; the package view marks
  it. Set the type to the `service.name` its Agents report:

  ```console
  $ curl -X PUT -H 'Content-Type: application/json' \
         -d '{"service_name": "otelcol-contrib"}' \
         http://<server>:4320/api/v1/packages/otelcol/type
  ```

  The value is compared **raw** — there is no canonical set of Agent types to normalise against — so
  a typo is a rollout that never starts rather than an error. Read the type off the Agent's fleet
  row
  before typing it. It belongs to the package name, not to an artifact, so it is set once for all
  platforms.

  An Agent that reports no `service.name` at all is now offered no package, the same rule
  PKG-signed-packages-and-delivery applies to a missing platform. Every Client this project ships
  reports one.

  **New route** `PUT /api/v1/packages/{name}/type`; `PackageView` gains `service_name`.

- **`service.name` now reports the Agent *type*, not the Agent's name**
  ([CLT-client-measures](docs/adr/CLT-client-measures.md)). The name an
  operator gives an Agent moved to a new attribute, `service.instance.name`. Before, a
  `[[supervisor]]` block's `name` was reported as `service.name` — the slot the protocol reserves
  for "a reverse FQDN that uniquely identifies the Agent type" — and a Collector carrying the
  `opampextension` overwrote it with its own type the moment it connected, so every Collector of one
  distribution collapsed onto one name in the fleet view.

  **Any Selector matching `service.name` must be checked.** It now matches a type
  (`otelcol-contrib`, `opamp-fleet-client`), not a Supervisor's name, so one written against a name
  silently stops matching and its Configuration or package quietly stops being delivered. Nothing
  detects this for you. Point it at the new attribute instead:

  ```console
  $ curl -X PUT -H 'Content-Type: application/json' \
         -d '{"selector": {"service.instance.name": "otelcol-edge-01"}}' \
         http://<server>:4320/api/v1/configurations/edge-config/selector
  ```

  Aiming at *what an Agent is* is what `service.name` is now good for — one Selector of
  `{"service.name": "otelcol-contrib"}` reaches every Collector of that distribution, with nothing
  to
  configure per host.

  The interactive install asks for the same value it always did, under the name it actually
  reports now: `This Agent's name (service.instance.name)`.

  **`client.toml` needs no change**, and no Agent changes its identity: `instance_uid` and
  `service.instance.id` are untouched, so nothing is re-registered. A Managed Process that reports
  no
  type of its own now presents its program's file name as one; the new optional `service_name` key
  in
  a `[[supervisor]]` block states a better one.

  **The REST API's `AgentView` gained `service_instance_name`**, and `service_name` keeps its key
  while changing what it holds. Anything reading `service_name` as a display name should read
  `service_instance_name` and fall back to `service_name`, which is what the bundled UI now does.

- **A package now holds one artifact per platform, and `os`/`arch` are required**
  ([PKG-signed-packages-and-delivery](docs/adr/PKG-signed-packages-and-delivery.md)). An Agent is
  offered only the artifact
  built for the operating system and architecture it reported, and never another — so uploading a
  Windows build no longer installs it over every Linux host in the fleet.

  **Every Server has to be migrated before it will start.** A package stored without a platform is
  refused at startup, naming the file. For each one, upload it again with its platform, or delete
  it:

  ```console
  $ curl -X PUT --data-binary @otelcol-linux-amd64.tar.gz \
         "http://<server>:4320/api/v1/packages/otelcol?version=0.109.0&os=linux&arch=amd64"
  ```

  **Four routes change.** `PUT /api/v1/packages/{name}` and `PUT …/{name}/source` require `os` and
  `arch`; `POST …/{name}/rollback` and `GET …/{name}/file` require them in the query. `DELETE
  …/{name}` still deletes the whole package, and now takes an optional `?os=…&arch=…` for one
  artifact. Generated clients must be regenerated.

  **`GET /api/v1/packages` answers a new shape.** `version`, `addon`, `source_url` and
  `previous_version` moved out of the package and into a `variants` array, one entry per platform,
  each with its own `os`, `arch` and rollback history. `selector` stays on the package: the Selector
  aims, the platform fits.

  A rollback names one platform and moves only that one — a canary taken back on Linux must not push
  macOS off a version it never left.

- **The Client reports `host.arch` as `amd64`/`arm64`**, the semantic-convention values the protocol
  points at, where it used to report Rust's `x86_64`/`aarch64`
  ([PKG-signed-packages-and-delivery](docs/adr/PKG-signed-packages-and-delivery.md)).

  **A Selector written against `host.arch` must be edited on the Server** — `{"host.arch":
  "x86_64"}`
  now matches nothing. Change it to `amd64` (or `aarch64` → `arm64`); nothing changes on any host.

  This also closes a quiet defect: a Managed Process's attributes are folded over the Supervisor's,
  and the Collector's `opampextension` already reported `amd64`. The same machine therefore changed
  architecture depending on whether a Collector happened to run on it, and Selectors written against
  either spelling broke without anything having changed.

- **Release artifacts are named `<name>_<version>_<os>_<arch>.7z`** —
  `opamp-fleet-client_1.2.3_linux_amd64.7z`, `opamp-fleet-client_1.2.3_darwin_arm64.7z`. Both halves
  of that changed: the platform tokens, which used to say `macos` and `x86_64`
  ([PKG-signed-packages-and-delivery](docs/adr/PKG-signed-packages-and-delivery.md)), and the
  separator between the four
  fields, which used to be `-`
  ([OPS-releases-glibc-floor-installers](docs/adr/OPS-releases-glibc-floor-installers.md)) —
  both as
  [OPS-releases-glibc-floor-installers](docs/adr/OPS-releases-glibc-floor-installers.md) names
  them now.

  **Anything scripted against the old names breaks**, including a glob like `*-linux-amd64.7z`;
  releases already published keep the names they have, and nothing is renamed.

  The gain is that the name says what it holds without being guessed at. The two platform fields are
  exactly the pair an Agent reports, so uploading a release needs no translation table — and because
  neither a package name (`[a-z0-9-]`) nor a version (`1.2.3-dev`) can contain `_` while both
  contain
  `-`, the four fields can be read off the file name by splitting it. That is what lets the release
  notes publish an upload loop that takes `os` and `arch` out of each file rather than being handed
  the name and version it has to strip first.

- **The service is registered as `opamp-fleet-client` on every platform**
  ([CLT-installed-service-and-layout](docs/adr/CLT-installed-service-and-layout.md)). It used to be
  `opamp-fleet-client.default.service` on systemd and `io.opamp-fleet.client.default` on launchd and
  the Windows SCM — two names nobody chose, both falling out of how a reverse-DNS label happens to
  be split. Now: `systemctl status opamp-fleet-client`, `launchctl list opamp-fleet-client`,
  `sc query opamp-fleet-client`. A named instance appends its own name
  (`opamp-fleet-client-prod`); the default instance carries the bare one.

  **An already-installed service is not found under the new name.** Run
  `service uninstall` with the *old* binary, then `service install` with the new one. The install
  layout and the state directory are untouched by either.

  On Windows the services list now shows **OpAMP Fleet Client** — the readable name
  CLT-installed-service-and-layout promised and never actually set.

- **A version is compared and shown without its build metadata**
  ([OPS-cargo-decides-product-version](docs/adr/OPS-cargo-decides-product-version.md)). Two
  things change, and one of them is an API break.

  **Uploading a Client package now takes the release number.** `?version=1.2.3` matches a binary
  reporting `1.2.3+a1b2c3d`, because the commit a build came from is provenance, not identity — and
  it is the one part of the string nobody can type at upload time. (A `+` in a URL query decodes to
  a space, so the old requirement to pass the full string could only be met as `%2B`. That trap is
  gone.) The pre-release is **not** ignored: a `1.2.3-dev` build offered as `1.2.3` is still
  refused. The full string keeps working where you already pass it.

  **`AgentView.service_version` now holds the release, not the build.** It is
  `MAJOR.MINOR.PATCH`, with the pre-release when there is one; what the Agent reported verbatim
  moved to the new **`service_build`** field beside it. **If you read `service_version` from
  `/api/v1/fleet/agents` and need the commit, read `service_build`.** The bundled UI shows the
  release in its Version column, the build on hover, and searches both. An Agent whose reported
  version is not a version at all — a Foreign Agent numbering itself its own way — is shown
  unchanged in both fields.

- **The Client ships as `opamp-fleet-client`.** The release artifact is
  `opamp-fleet-client-<version>-<os>-<arch>.7z`, the file it installs is `opamp-fleet-client`
  (`.exe` on Windows), and the version directory beside it is
  `versions/opamp-fleet-client-<version>-<commit>/`
  ([CLT-installed-service-and-layout](docs/adr/CLT-installed-service-and-layout.md)). One name from
  the download to the process in `ps` to the Agent in the fleet view.

  **Nothing in a fleet has to be migrated, because nothing has been released yet** — this is the one
  moment the change is free. A *development* service installed under the old layout does have to be
  re-registered: its unit points at `<root>/current/client`, which the new build no longer produces.
  Run `opamp-fleet-client service uninstall` with the old binary, then
  `opamp-fleet-client service install` with the new one.

  The Cargo package stays `client`, so `cargo run -p client` and `cargo build -p client` are
  unchanged — only the binary they produce is renamed. The service label
  (`io.opamp-fleet.client.<instance>`) is unchanged too.

- **`accepts_packages` is no longer a `[[supervisor]]` key** and a configuration still carrying it
  **fails at startup**. Whether a Managed Process takes Server-offered package updates is now
  decided by how its program is named
  ([CLT-plugins-act-through-the-core](docs/adr/CLT-plugins-act-through-the-core.md)):

  | `binary` / `command` | Meaning |
  |---|---|
  | a bare file name (`otelcol-contrib`) | the program lives in `<supervisor_dir>/<name>/program/`,
  a directory the Client owns — it **takes** package updates |
  | an absolute path (`/usr/local/bin/otelcol`) | the machine's program — it is supervised but never
  written to |
  | anything else (`./x`, `bin/x`) | a startup error |

  **To keep updates working on a host that had `accepts_packages = true`:** move the program into
  `<supervisor_dir>/<name>/program/`, reduce the configured path to its bare file name, and delete
  the `accepts_packages` line. **To stop at supervision instead:** delete the line and leave the
  absolute path. Either way it is one edit per host — the Client will not start until it is made.

  This also fixes the case that motivated the change: with an absolute path into a directory the
  Client cannot write (`/usr/local/bin` under a non-root Client), an update could be configured but
  never succeed, and it failed at rollout time on every matched host rather than at startup on one.

  **On Windows, "absolute" means the path names a drive.** `\Program Files\otelcol\otelcol.exe`
  carries a root but no drive, so it resolves against whichever drive the process happens to be
  on — it used to be spawned that way and is now refused at startup, with a message saying what is
  missing. Write `C:\Program Files\otelcol\otelcol.exe`.

- **A bare program name is no longer looked up in `$PATH`.** `command = "fluent-bit"` used to mean
  "find it on the path" and now names a file in that Supervisor's `program/` directory. This is
  silent — the process starts from a different path rather than erroring — so check any block whose
  program is not an absolute path. The startup log states, per Supervisor, which program it resolved
  to and whether packages are accepted.
