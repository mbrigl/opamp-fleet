# SRV-instances-share-one-database: Several Server instances share one PostgreSQL database, two versions run side by side, a group is placed again when its Client Agent is bound or arrives elsewhere, each instance opens the planes its configuration names, a certificate that names no host is a peer of its own, and a status the Agent reports ends a restart put back

- **Status:** 🟢 accepted
- **Date:** 2026-12-21
- **Deciders:** Markus Brigl
- **Applies to:** the in-memory fleet and its push in `crates/fleet-server/src/fleet.rs`, what one instance holds of it in `crates/fleet-server/src/fleet/ownership.rs`, the duplicate detection in `crates/fleet-server/src/fleet/session.rs`, the sessions in `crates/fleet-server/src/agent_plane/transport.rs` and their guard in `crates/fleet-server/src/agent_plane/agent_cases.rs`, the ports, the PostgreSQL adapters and the change signals of the enrolment window and its queue in `crates/fleet-server/src/trust/enrolment.rs` and of the certificate register, the revocation list and the Hosts in `crates/fleet-server/src/trust/revocation.rs`, the per-instance tables of `crates/fleet-server/src/trust/agent_rate.rs` and `crates/fleet-server/src/trust/throttle.rs`, the package floors in `crates/fleet-server/src/domain/floors.rs` and `crates/fleet-server-ha/src/stores/postgres/floors.rs`, the PostgreSQL adapters of Configurations, Deployments and Packages in `crates/fleet-server-ha/src/stores/postgres/`, the PostgreSQL adapters and their schema, the presence batches in `crates/fleet-server-ha/src/instance.rs`, the WebSocket driver in `crates/hivevm-opamp-connect/src/client/ws.rs` and the opening of a WebSocket in `crates/hivevm-transport/src/client/ws.rs`, the audit port in `crates/fleet-server/src/domain/audit.rs` and its PostgreSQL adapter where an instance closes the chain of a lapsed lease, the `[database]` section of `server.toml` and its parsing in `crates/fleet-server/src/config.rs` and `crates/fleet-server/src/stores/sections.rs`, `config/server.toml`, `docs/ARCHITECTURE.md`, the operator manual's sections on replication, load balancing and rolling updates in `docs/manual/server.md`, the `planes` key of `server.toml` and its parsing and startup checks in `crates/fleet-server/src/config.rs` and `crates/fleet-server/src/domain/lease.rs`, the binding, serving, closing and draining of the planes in `crates/fleet-server/src/instance.rs`, `crates/fleet-server/src/listeners/listen.rs` and `crates/fleet-server/src/program.rs`, the use-case modules the composition root builds, the lease record in `crates/fleet-server-ha/src/stores/postgres/lease.rs` and its schema, the startup log, `scripts/check-g20.sh` and `crates/fleet-server-ha/tests/g20.rs`, and every document that tells an operator how to run several instances or how to probe one, and, for a status that ends a restart put back, the take-up of a reported command status in `crates/fleet-server/src/fleet/session.rs`, `LastCommand::is_named_by` in `crates/fleet-server/src/domain/commands.rs`, `AgentStore::clear_restart_of` in `crates/fleet-server/src/domain/agent_store.rs` and its adapters in `crates/fleet-server/src/stores/fs/agents.rs` and `crates/fleet-server-ha/src/stores/postgres/agents.rs`, and the restart row of the operator manual in `docs/manual/server.md`

## Context

Several Server instances serve one fleet, each opening the planes its configuration names. Until
2026-12-11 a record of its own decided that, in the clauses this record carries under the same
numbers. This record changed the bullets of clause 8 on duplicates and the newest connection, for
the reasons below.

**An Agent whose certificate named no host lost its identity when it reconnected early.** The old
clause 8 took one host for one peer: an Agent that came back on a new connection of its host was
carried by the newest connection. It added "A connection that presented no host has no such
peer." `Carried::of` in `crates/fleet-server/src/fleet/ownership.rs` therefore took an Agent still
connected on another connection for a duplicate whenever either connection presented no host. The
Server answered the newcomer a new `instance_uid`, and the Client adopted it. Under it the Agent
had no labels and no assignment. Its old record kept both and stayed connected on the dead
connection, an orphan that counted toward `max_agents` until an operator forgot it.

- **Who is affected.** A connection presents no host where its client certificate names no
  `urn:opamp-fleet:host:<id>`. That is a certificate an operator provisioned in `supervisor.toml`
  ([SEC-admission-bootstrap-ca-optional §7](SEC-admission-bootstrap-ca-optional.md)), until its
  first renewal through a Server with `[client_ca]`. Without `[client_ca]` it lasts as long as the
  operator's PKI issues such certificates. A certificate the Server signed names its host and is
  not affected.
- **The window is long.** The Server ends no idle WebSocket of its own, and
  [SEC-tls13-transports-bounded §38](SEC-tls13-transports-bounded.md) sets no TCP keepalive. After
  a network loss without a FIN, the old connection stays connected on the Server until a write on
  it fails. That can take minutes. The defect is therefore not limited to a quick reconnect.
- **The old rule was stricter than its own principle.** It already let two clones with one host's
  certificate share one record. Within admission the host is the only bound between Agents
  ([SEC-admission-bootstrap-ca-optional §12](SEC-admission-bootstrap-ca-optional.md)). A
  certificate without a host binds no `instance_uid`, so any admitted peer may report under the
  Agent's `instance_uid` once the old connection ends. Refusing the same certificate the newest
  connection gains no security.
- **The precedent.** `crates/fleet-server/src/trust/agent_rate.rs` already counts a member's
  certificate that names no host by its issuer and serial number, as one subject beside the hosts.
- **What stays.** Duplicate detection is WebSocket-only. Plain HTTP offers nothing that tells two
  pollers apart, and this record changes nothing there. A connection that presented no certificate
  at all exists only in tests, since the Agent plane admits none
  ([SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md)). So does a
  Server without a revocation list, which reads no host from a certificate. Production always
  builds one. Such a connection stays without a peer.
- **A renewal and the reconnect it causes.** After a renewal the Client proves the new certificate
  by opening a WebSocket and closing it again, with no report on it (`probe` in
  `crates/hivevm-opamp-connect/src/client/connection.rs`). It then leaves its connection only once
  the Server answered its close, or after 1.5 seconds (`CLOSE_ANSWER` in
  `crates/hivevm-opamp-connect/src/client/ws.rs`). The Server has then normally ended the old
  connection before the new one reports. A renewal of a provisioned certificate brings a new serial
  number and a host, and so a new peer. Where the Server answers the close later than the bound, the
  new connection meets the old one still carrying the Agent, and the Agent is re-keyed once, as
  today.

**What the human decided on 2026-12-11.** Where a connection presents no host, its client
certificate, known by its issuer and serial number, is its peer. The rules of clause 8 for the
newest connection of one peer then apply as they do for a host. Clones that share one provisioned
certificate therefore share one record, as clones with one host's certificate already do.

The goals this serves:

- G-2 asks that the Server report every connected Agent's identity and state. An Agent re-keyed
  by its own reconnect shows twice, once as a dead connection that still reads connected.
- G-1 and G-9 ask that a rollout reach the Agents its Selector matches. A re-keyed Agent has lost
  its labels and its assignment, so no Selector matches it any more.
- G-17 asks that the Agent be identified by its client certificate. One certificate is then one
  peer whether it names a host or not.

Several Server instances serve one fleet from one PostgreSQL database and one object store. Each
opens the Agent plane, the Operator plane or both. G-20 sets the bounds:

- A fleet of up to about 100 000 Agents is served on when one of several instances stops without
  warning.
- Its Agents connect to the other instances within 90 seconds.
- A revocation committed on any instance ends its sessions on every instance within 10 seconds.
- Where the planes run on instances of their own, the Operator plane of an instance that did not
  stop answers each page of up to 100 Agents and each revocation within 2 seconds while the Agents
  reconnect.

The Strategy and the Vision have the instances run active-active, sharing state only through
PostgreSQL and the object store. One process alone is one point of failure and one machine's worth
of connections.

Q-2 asks that every wait, connection count and queue a peer can grow is capped. On an instance,
what it keeps of an Agent goes with the Agent's forget or re-key, and the notifications heard while
a read runs fold to one per Agent. Neither grows with what a peer does. The tests that decide this
carry `Verifies: Q-2`.

A Server process holds its fleet in memory (`AppState` in `crates/fleet-server/src/fleet.rs`). On
the filesystem store that is the whole fleet, loaded at startup. On PostgreSQL it is the Agents the
process carries (clause 8). Three in-process signals tell live sessions that something changed:

- the fleet's `push` channel, a `watch::Sender<u64>` bumped by a rollout, a Package or Deployment
  change, or a restart;
- the revocation list's `subscribe`, which every WebSocket session's guard waits on to end itself
  when its certificate is revoked
  ([SEC-admission-bootstrap-ca-optional §32](SEC-admission-bootstrap-ca-optional.md));
- the enrolment queue's `subscribe`, which hands an approved certificate to the connection that
  asked for it.

On the filesystem, `connected` is what one process knows of its own connections, and it is not
persisted. On PostgreSQL it is persisted with the id of the instance that holds the connection
([SRV-fleet-record-agents-hosts §3](SRV-fleet-record-agents-hosts.md),
[SRV-fleet-record-agents-hosts §6](SRV-fleet-record-agents-hosts.md)). The rate limits and the
admission throttle are tables in memory
([SEC-tls13-transports-bounded §47](SEC-tls13-transports-bounded.md),
[SEC-admission-bootstrap-ca-optional §19](SEC-admission-bootstrap-ca-optional.md)). Duplicate
detection tells two connections of one `instance_uid` apart by a connection id that only this
process hands out.

This decision stands on four others:

- [SRV-state-stores-contract-pair](SRV-state-stores-contract-pair.md) puts every store behind the
  ports into one PostgreSQL database, in whose schema every Server is an instance with a lease
  ([SRV-state-stores-contract-pair §23](SRV-state-stores-contract-pair.md));
- [SEC-audit-records-chained](SEC-audit-records-chained.md) gives each writing instance its
  own audit chain;
- [API-lists-paged-by-cursor](API-lists-paged-by-cursor.md) lets the Operator plane read the fleet a
  page at a time from the database;
- [SRV-groups-ranked-stores-behind-ports §4](SRV-groups-ranked-stores-behind-ports.md) has each
  plane reach state through its own use cases, so an instance can leave the other plane's unbuilt.

A CA key the Server holds is a file, which one instance alone can hold (clause 2). CA keys every
instance can reach are a decision of their own.

At a 30-second heartbeat, 10 000 Agents send about 330 messages a second and 100 000 about 3 300.
Writing `last_seen_ms` on every heartbeat would make the database the bottleneck for messages that
change nothing else.

A reader would expect two things this ADR decides against: a routing table that says which instance
carries which Agent, so an event goes only there; and rate limits shared across instances.

An instance that opens both planes serves the Agent plane on `4320` and the Operator plane on
`4321` ([SEC-tls13-transports-bounded §13](SEC-tls13-transports-bounded.md)). The
two planes share the instance's CPU, memory and database pool (`[database] pool_size`). Only their
connection caps are apart
([SEC-tls13-transports-bounded §25](SEC-tls13-transports-bounded.md)).
When an instance is lost, the planes compete most. Its Agents reconnect to the rest, and an operator
may have to act at once, to revoke a certificate or to hold a rollout. A heavy Operator-plane read
slows the sessions the same way. Instances of one plane each keep the reconnecting fleet off the
instances an operator acts through, which makes the 2-second bound of G-20 possible.

The planes meet only through the database. An operator's act on one instance reaches the sessions on
another by a notification (clause 9) or by the re-read after a missed one (clause 10). The Operator
plane reads the Agents from the database (clause 13). An instance that opens one plane alone
therefore needs no new channel between instances.

A certificate is signed where its request is decided. A renewal's host certificate is signed on the
Agent plane, on the connection its CSR came over. The certificate of an approved enrolment request
and a bootstrap certificate are signed through the REST API, on the Operator plane. Where several
instances run, clause 2 lets none of them hold a CA key in a file. Every instance reads and checks
`[client_ca]` and `[enrolment]` as an instance that opens both planes does (clause 25). It therefore
reaches the same CA key, whichever planes it opens. `planes` is set per instance.

Three things follow the planes an instance opens, each stated here or in the ADR that governs it:

- the lease's listeners, which open, close and drain together, and the documented probe
  (clauses 1 and 3);
- the listeners, their serving, their handshake deadline and their drain
  ([SEC-tls13-transports-bounded §13](SEC-tls13-transports-bounded.md),
  [SEC-tls13-transports-bounded §20](SEC-tls13-transports-bounded.md) to
  [SEC-tls13-transports-bounded §23](SEC-tls13-transports-bounded.md));
- the image's own statement of the probe
  ([OPS-releases-glibc-floor-installers §17](OPS-releases-glibc-floor-installers.md)).

**A status that ends a restart put back.** An instance that delivers a queued restart clears it
before the send, and puts it back when it sees the send fail (clause 8). A command can reach the
Agent although the Server saw its send fail. Such a command is sent again and restarts the Managed
Process twice.

Since 0.8.16 a restart carries an identifier, and an Agent that declares `ReportsCommandStatus`
reports its status under it (opamp-spec v0.21.0). A Client of 0.8.16 answers a repeat of the
identifier it handled last with its status and restarts nothing. A Client restarted in between
has forgotten that identifier and restarts again. The Server meanwhile kept the restart queued
even after the Agent had reported that it executed or completed it, and sent it on the next
exchange.

The review of the Server's command status (#346) left this as a doubt. The human chose on
2026-12-21 that a status the Agent reports for the command ends the restart put back for it
(clause 8).

## Decision

We will let any number of Server instances serve one fleet from one PostgreSQL database. Each holds
a lease and the sessions it carries, writes presence in batches, and tells the others of every
change that concerns a live session by one `NOTIFY`. Each opens the planes the `planes` key of its
configuration names, takes a client certificate that names no host for a peer of its own, and ends
a restart put back once the Agent reports a status for it.

1. **Every Server on PostgreSQL is an instance, and there is no switch for "several".**
   - With `[database] store = "postgres"`
     ([SRV-state-stores-contract-pair](SRV-state-stores-contract-pair.md)) a Server takes an
     instance id at startup, a random UUID that is not persisted.
   - It takes a lease in the database before it opens any listener of the planes it opens. It
     keeps those listeners open only while it holds a lease it can prove (clause 3).
   - Every line the instance logs carries its instance id. The take, the loss, the release and the
     takeover of a lease are logged with every instance id involved. The logs of several instances
     therefore say which one acted.
   - How many instances run is whatever the operator starts.
   - With `store = "fs"` there is one instance, no lease, and no instance id in the log.

2. **Several instances need shared blobs and no CA key in a file.**
   - An instance must be alone when its `[blobs] store` is `"fs"`, or when its client CA's or
     bootstrap CA's key is a file. Besides its lease, it takes an exclusive lock that says it is
     the only instance: a session-level advisory lock held on a connection of its own.
   - A second instance on the same database then fails startup, naming the key.
   - An instance that must be alone fails startup when another live lease exists already. It names
     the key and the number of live leases.
   - A lease records whether its holder must be alone. One that does, and whose exclusive lock is
     free, belongs to a process that is gone. The next instance that takes a lease takes such a
     lease over as clause 18 does, instead of failing, whether it must be alone or not. It closes
     the chain with `reason` `holder_gone`, since the lease has not lapsed
     ([SEC-audit-records-chained §7](SEC-audit-records-chained.md)).
   - When the lock's connection ends while the instance runs, the lock is gone with it. The
     instance logs an error naming the database, ends every session it carries, and refuses every
     call from then on. It therefore never writes beside a second instance. It takes the lock again
     only when it is started again.

   Where several instances serve one database, none holds a CA key in a file.
   - With `store = "s3"` every instance uses the same bucket and prefix.
   - Every sweep of unreferenced blobs and every removal of stale staging objects runs under an
     advisory lock, so one instance does them at a time. An upload takes that lock shared in the
     transaction that writes its entry.
     [SRV-state-stores-contract-pair §14](SRV-state-stores-contract-pair.md) decides it for the
     blob store.
   - An instance on PostgreSQL and S3 keeps nothing on its own disk
     ([SRV-state-stores-contract-pair §1](SRV-state-stores-contract-pair.md)). It reads its
     configuration, its TLS files and its secret files, all of them read-only. With no CA key
     on the Server, any instance can take its place.
   - The Server's image names no data directory, so such an instance runs from it as it stands
     ([OPS-releases-glibc-floor-installers §16](OPS-releases-glibc-floor-installers.md)).

3. **The lease.**
   - Each instance renews its lease every `[database] lease_renew_secs` (default 10). The lease
     lapses `[database] lease_secs` (default 30, at least three renewals) after the last renewal.
   - These two keys and `[database] presence_interval_secs`
     ([SRV-fleet-record-agents-hosts §4](SRV-fleet-record-agents-hosts.md)) apply to
     `store = "postgres"` alone. With `store = "fs"` each fails startup, naming it.
   - An instance measures its own lease from the moment it sent the last renewal the database
     confirmed. That moment is no later than the database's own time of that renewal. The instance
     therefore deems its lease lapsed no later than the database and every other instance do.
   - It measures on a clock that counts the time its host was suspended, on Linux
     `CLOCK_BOOTTIME`. A suspend therefore lapses its lease for it as it does for the database.
   - It reads that clock at least every 100 milliseconds, and before it answers each request on a
     plane it opens and each message of an Agent. While its lease is lapsed by that clock it answers
     `503` and nothing else.
   - An instance that runs again after a suspend serves nothing until it holds a new lease.
   - A virtual machine that its hypervisor pauses without the guest's clocks counting the pause is
     outside this. It serves on until its next renewal, at most `lease_renew_secs` later, finds its
     lease lapsed.
   - An instance that cannot renew before its own lease lapses ends every session it carries and
     closes the listeners it opens. Once the database answers again, it takes a new lease under a
     new instance id and opens them again.
   - It never serves on a lease it cannot prove, because it cannot learn of a revocation.
   - A closed listener is what a load balancer's or an orchestrator's probe sees. The image's probe
     serves liveness and readiness
     ([OPS-releases-glibc-floor-installers §17](OPS-releases-glibc-floor-installers.md)). It is a
     TCP connection to the Agent plane's port when the instance opens that plane. Otherwise it is
     one to the Operator plane's port.
     An instance without a lease is then neither live nor ready, so neither an Agent nor an
     operator's request is sent to it.

   An orderly shutdown, on `SIGTERM` among others, drains the instance:
   - It closes the listeners it opens at once, so no new connection reaches it. It answers the
     requests already in flight on the planes it opens.
   - It ends the WebSocket sessions it carries with close code `1001` (going away). It ends each at
     an instant drawn uniformly over `drain_secs` (default 20, from 0 to 300; 0 ends them all at
     once). Its Agents therefore reconnect to the other instances without arriving all at once.
   - Then it writes the presence of its Agents, closes its audit chain
     ([SEC-audit-records-chained §7](SEC-audit-records-chained.md)), and releases its lease.
   - The default leaves the rest of an orchestrator's usual grace period of 30 seconds for those
     writes.
   - `drain_secs` applies on the filesystem store as well, where the one Server drains the same
     way.

4. **[SRV-fleet-record-agents-hosts §3](SRV-fleet-record-agents-hosts.md) decides it: What a report
   or an operator decided persists; so does where an Agent is connected.**

5. **[SRV-fleet-record-agents-hosts §4](SRV-fleet-record-agents-hosts.md) decides it: The write
   discipline lives above the port, so no backend can get it wrong.** On PostgreSQL that clause
   writes presence in batches. A batch written later than its interval after it was due is logged
   as a warning naming how late it was. A database that cannot keep up with the fleet's presence
   therefore shows before an Agent reads as stale.

6. **[SRV-fleet-record-agents-hosts §6](SRV-fleet-record-agents-hosts.md) decides it: `connected`
   says a connection carrying the Agent is open, nothing more.**

7. **[SRV-fleet-record-agents-hosts §8](SRV-fleet-record-agents-hosts.md) decides it: The budget
   is three heartbeat intervals, and on PostgreSQL the presence interval besides.**

8. **On PostgreSQL an instance holds only the Agents it carries, and the newest connection takes an
   Agent.**
   - **What an instance holds.** On the filesystem store the one Server keeps the whole fleet in
     memory ([SRV-state-stores-contract-pair §3](SRV-state-stores-contract-pair.md)). On
     PostgreSQL each instance keeps in memory the records of the Agents whose connection it holds,
     loaded from the database when their first report arrives, and nothing of the rest.
   - **The take.** When an instance begins to carry an Agent, it takes the Agent at once, outside
     the batch. The take is one update under the row's lock that names the instance as the holder
     and returns the holder it replaced. The instance announces the take where it replaced another
     holder, whether or not that holder's lease is live (clause 9).
   - **Hearing of a take.** An instance that receives the announcement reads the holder again. It
     stops carrying the Agent, as it would on a closed connection, only when the row no longer
     names it. Two instances that take one Agent at once therefore never both drop it.
   - **The newest connection.** The newest connection is the one whose take commits last. A slower
     write may commit the take for an Agent's older connection after the take for its newer one.
     Then the older connection's instance holds the row. The other instance stops carrying the
     Agent and takes it back at the Agent's next report on it.
   - **The presence batch.** A batch names its instance as the holder anew only of a row that names
     no holder or an instance without a live lease
     ([SRV-fleet-record-agents-hosts §2](SRV-fleet-record-agents-hosts.md)). Where this instance
     was answered a count of takes for the Agent, the batch names it only while the row's count is
     still that one. It never names its instance over a live holder, nor, knowing its count, over a
     take counted since its own.
   - **A take whose answer was lost.** Such a take leaves the instance with no count for the Agent,
     except for the shutdown flush. The flush keeps the count the instance was answered before the
     take, or 0 where it created the record, and writes the record under it
     ([SRV-fleet-record-agents-hosts §2](SRV-fleet-record-agents-hosts.md)). An Agent with neither
     count is not flushed. Its row keeps what was last written of it, and the next instance to
     carry it finds a gap in its sequence numbers and asks for a full report.
   - A report takes nothing.
   - **The flush and sequence numbers.** A shutdown flush on PostgreSQL writes no record whose
     stored sequence number is higher than the one it writes, whichever holder the row names. A
     newer report another instance wrote meanwhile therefore stays. That holds also where the
     flushing instance still holds the row while it stops, its lease live. It holds where the
     record was forgotten and created again with a count that started over.
   - **An Agent that started again.** It counts its sequence numbers from the start, so a flush with
     a higher one can still write over the report of the instance that carries it now.
     - Until that instance is answered a count of takes for the Agent, it writes the record at every
       report of it, not only where what a report decides changed. A row such a flush made stale
       therefore holds the carrier's record again at the Agent's next report.
     - The carrier is answered a count by its next presence batch where no other instance with a
       live lease holds the row. Otherwise the first batch after that lease is gone answers one, or
       the take at the Agent's next connect does. From then on a report that changes nothing
       durable writes nothing again.
     - Where none of these comes, every report of the Agent keeps writing. That is the case with a
       duplicate of the Agent live on two live instances, the other of which holds the row.
     - A flush refused for a higher stored sequence number leaves its own Agent's newer sequence
       number unwritten. The next report to the instance that carries it writes it, or the full
       report a gap asks for does.
   - **The port.** The port of [SRV-fleet-record-agents-hosts §2](SRV-fleet-record-agents-hosts.md)
     has `write_report_unless_held_elsewhere` write, on a shared store, only a record whose stored
     sequence number is not higher than the record's. A store whose one Server is its only writer
     writes as `write_report` does.
   - **The disconnect after a lost take answer.** Before the instance writes the disconnect of an
     Agent whose take lost its answer, it reads the row's holder and count of takes through the
     port's `takes(uids)`. It reads them under a share lock on the row that waits for a take still
     in flight. It writes the disconnect under the count it read, where the row names it and it
     took the Agent no more since the read.
   - **Duplicates and the newest connection of a peer.**
     - Duplicate detection and the rekeying of a newcomer stay within one instance. They take for a
       duplicate only an Agent alive on a connection of another peer.
     - A connection's peer is the host its client certificate names. Where the certificate names no
       host, the peer is that certificate, known by its issuer and serial number.
     - A connection whose client certificate the Server did not check has no peer. That is a
       connection without a certificate, or one to a Server without a revocation list, and both
       occur only in tests.
     - A host peer is the record's host, as
       [SRV-fleet-record-agents-hosts §16](SRV-fleet-record-agents-hosts.md) keeps it.
     - Where the peer is a certificate, the instance keeps it in its memory beside the Agent's
       record. The store holds no copy of it.
     - A renewal gives a certificate that names no host a successor, which is a new peer. The peer
       does not follow the renewal.
     - An Agent may come back on a new connection of the peer its old connection presented. The
       newest connection takes it. While a newer connection carries it, the older connection's
       reports, its goodbye among them, no longer take it back or end it. Nor is a queued restart
       sent on that connection.
     - A newer connection that has carried no report of the Agent for one heartbeat interval carries
       it no more. The interval is the one this Server offers, or 30 seconds without an offer. The
       next report on an older connection of the peer then takes the Agent back, its goodbye ends it
       there, and it is asked there for what it is due.
     - A Gateway's pool moves an Agent between connections that all stay open, so this is how a
       Gateway's Agent follows it.
     - One host is one peer. Two Agents of one `instance_uid` on one host, a clone with the host's
       certificate, therefore share one record.
     - One certificate that names no host is one peer too. Two Agents of one `instance_uid` that
       present one such certificate therefore share one record.
     - An Agent whose holder changes more than ten times in a minute is logged as a likely
       duplicate.
   - **Acts through another instance.**
     - An Agent's labels stay in its record
       ([SRV-fleet-record-agents-hosts §21](SRV-fleet-record-agents-hosts.md)), and there is no
       other copy.
     - A label change, a rollout's assignments and a restart request made through any instance are
       written to their own columns of the record in the database and announced (clause 9).
     - The instance that carries the Agent writes only what a report decides
       ([SRV-fleet-record-agents-hosts §2](SRV-fleet-record-agents-hosts.md)). Its next write
       therefore keeps them whether or not the notification has reached it. It takes them into the
       record it holds when the notification arrives.
   - **Delivering a queued restart.**
     - The instance that delivers a queued restart clears it before the send. It puts it back when
       the command was not sent: a WebSocket frame the connection does not take, or a plain-HTTP
       answer past the size limit.
     - It puts it back on a lease that lapsed meanwhile too, since setting the restart again only
       restores what the operator asked for.
     - A put-back the store does not take is kept in the instance's memory and tried again, at
       intervals that grow to a minute, until it holds. A process that ends before then loses the
       restart.
     - These drop a kept put-back:
       - a request or a delivery of a restart for that Agent through this instance meanwhile, as two
         requests before a delivery are one restart;
       - the take-up of a request through another instance, which that instance announces
         (clause 9);
       - after a missed notification, a record that shows a restart queued;
       - the Agent's forget through this instance, or through another while this one holds the
         Agent.
     - A delivery through another instance is not announced; the request it delivered was.
     - A re-key of the Agent through this instance moves a kept put-back to the new identity. The
       re-key of a duplicate newcomer moves no row and leaves it.
     - Each try is decided under the lock that requests, deliveries and forgets of this instance
       take, so a try overtakes none of them.
     - Three cases are not seen:
       - A forget through another instance after this one stopped holding the Agent is seen only as
         its record gone when the put-back is tried. An Agent that came back under the same identity
         before that try is restarted for it.
       - A request through another instance delivered before this instance took up its
         announcement is not seen either. The Managed Process is then restarted once more.
       - A re-key of the Agent through another instance while this one tries is seen only as its
         record gone too, so the restart is not tried again.

       The instance logs a warning naming the Agent whenever a put-back finds its record gone.
     - On a WebSocket the restart is therefore delivered at least once wherever the Server sees the
       send fail, except for such a re-key. A frame lost after the connection took it is not seen.
     - On plain HTTP the answer goes out with the response's head. A poll whose answer is lost is
       not seen either, and the operator requests the restart again.
     - A command that reached the Agent although its send failed is sent again, unless the Agent
       reports a status for it first. Where it is sent again, it restarts the Managed Process
       twice. The manual says so.
   - **A status ends a restart put back.** The instance ends a restart put back for an Agent when
     that Agent reports a status under the identifier of the restart.
     - **Which status.** `EXECUTING`, `COMPLETED`, `FAILED` or `UNSUPPORTED`, under the identifier
       of the Agent's last command. `UNSET` and a status under another identifier end nothing.
     - **What ends.** The queued restart in what the instance holds and in the store, and a
       put-back the instance keeps for retry. The status ends them whether or not it moves the
       command's state, so a repeated status ends them too.
     - **A newer request stays.** The store clears the restart only while the stored last command
       carries that identifier. A restart requested meanwhile, through this instance or another,
       has an identifier of its own and stays queued.
     - **Nothing else moves.** An Agent that reports no status, one before 0.8.16 or one without
       `ReportsCommandStatus`, is sent the restart again as before. A clear the store does not
       take is logged, as the other clears of a restart are.
     - Commands other than a restart are out of scope; the Server sends no other command.
   - **Effective descriptions across instances.**
     - An effective description
       ([SRV-fleet-record-agents-hosts §18](SRV-fleet-record-agents-hosts.md)) may need the labels
       of a Client Agent this instance does not carry, or a Host's subject values. The instance
       then reads them from the database.
     - It finds that Client Agent among the Agents the host register binds to the Host. The
       register binds none to a Gateway's Host. Behind a Gateway the instance therefore finds it by
       a read of the Agents that arrived over that Host, through the port's `query_page` filtered
       on that Host ([API-lists-paged-by-cursor §9](API-lists-paged-by-cursor.md)).
     - So an Agent behind a Gateway inherits, in the memory of its own instance too, the labels of
       a Client Agent another instance carries.
   - **Placing a group.** An instance places such a group:
     - when it places one of its Agents;
     - again when the labels of the Client Agent it placed the group under change;
     - again when a notice that a binding of the group's Host changed reaches it;
     - again when a notice that a Client Agent first arrived over the group's Gateway reaches it;
     - every group, after a missed notification.

     Another instance may bind a Client Agent to the Host, or take one behind the Gateway. Once the
     notice of it arrives, a fellow Agent inherits that Client Agent's labels in this instance's
     memory too. What the Operator plane shows is read from the database and inherits them.

9. **Every change that concerns a live session is one `NOTIFY` to every instance.**
   - The writing instance commits the change and, in the same transaction, sends one `NOTIFY` on
     one channel. The notice names the kind and the identifier, and the instance and the call that
     sent it, and nothing else.
   - The kinds:
     - an assignment changed;
     - a Configuration, Package or Deployment changed;
     - a restart requested;
     - a revocation added or lifted;
     - a certificate registered or removed;
     - a Host written or an `instance_uid` bound to it;
     - an enrolment request queued or decided;
     - the enrolment window opened or closed;
     - a package floor set or removed;
     - an Agent's labels set;
     - an Agent forgotten;
     - an Agent taken by another instance;
     - a Client Agent first arrived over a Gateway's Host.
   - Three writes announce their change right after its commit instead. They announce on the same
     connection, in a transaction of their own that does not wait for its WAL flush:
     - a binding a report makes;
     - a Host row made, or whose valid until moves forward, by a report, an issuance or a prune;
     - the record of a Client Agent that first arrives over a Gateway's Host, named by that Host.
   - The reason: PostgreSQL lets one transaction that sent a `NOTIFY` commit at a time,
     database-wide, and holds that turn until the commit's flush ends. A fleet whose new Agents
     each announced in their writing commit would connect no faster than one flush apiece.
   - The first two widen what a host speaks for, or how long it does, which the database decides at
     every binding (clause 19). The third only has the instances place the Gateway's groups again
     (clause 8). An instance that hears of them late therefore admits nothing it must not.
   - Every write that narrows trust keeps its `NOTIFY` in its transaction:
     - a revocation added;
     - a binding released or moved;
     - every binding of a Host released at once;
     - a Gateway's mark set or taken away;
     - a Host forgotten.

     Every register entry keeps it too.
   - A notice sent after its commit that fails is logged and sent again a few times. The call that
     wrote the change answers as it would without it. One never sent is taken up at the next lease
     renewal (clause 10), except for the placement it asks for. A group that a binding's or an
     arrival's lost notice was to place again (clause 8) is placed again at the next event that
     places it.
   - Each instance listens on a connection of its own and acts on the sessions it holds. It composes
     a new offer, ends a revoked session (clause 11), offers an approved certificate, closes its
     enrolment connections, takes up an Agent's labels, or drops the Agent.
   - There is no table of which instance holds which session, and no message addressed to one
     instance.

10. **A missed notification counts as every notification.** `NOTIFY` reaches only the sessions
    listening when it is committed.
    - When an instance's listening connection is lost and re-established, the instance acts as if
      everything had changed:
      - it drops its caches;
      - it re-reads the revocation list and checks every session against it;
      - it re-reads the record and the holder of every Agent it carries, and stops carrying each
        one another instance holds;
      - it re-reads the package floors, the enrolment window and the requests of its enrolment
        connections.
    - A notification of a kind the instance does not know counts as a missed one. A newer version
      sends such kinds while two versions run side by side (clause 16).
    - The instance does the same when a lease renewal finds the revocation list's version in the
      database ([SRV-state-stores-contract-pair §10](SRV-state-stores-contract-pair.md)) newer than
      the one it holds.
    - At every lease renewal it reads the ledger again besides, the Hosts and their bindings among
      it. A notice sent after its commit that never arrived is therefore taken up within one
      renewal, as when its instance ended between the two (clause 9).
    - That reads the ledger, not the groups. A group such a notice was to place again (clause 8)
      waits for the next event that places it. A lost notice of an arrival over a Gateway's Host is
      not taken up at a renewal at all.
    - **A write whose answer is lost counts as a notification of its own.**
      - A call that sent a `NOTIFY` may fail on a lost connection, its bound or an error of the
        database. The instance then cannot tell whether it committed.
      - It reads again what each notification of the call names, as it would on hearing it. It
        hears once more the notifications that call sent, told by the call they name from any other
        of its own. A commit that lands after that read is therefore taken up when it lands.
      - A notice that would follow its commit (clause 9) is read again at once where its call
        fails, as the others are. It is not heard once more, as none may be sent. A commit of it
        that lands after that read is taken up by the instance at its next report of the Agent,
        which the database answers. Every instance takes it up at its next lease renewal, except
        for the placement it asks for (clause 9).
    - **A re-key reads back where the row is before it answers.**
      - It reads under a share lock on the old row, which waits for the transaction that moves it,
        and then the new one. Moved, the re-key stands.
      - Where the read back fails, the instance keeps the pair. The next read of the old identity
        reads it back: at a report, at a notification of it, and wherever the instance finds its row
        gone.
      - A read back at a notification that fails is tried again until it holds. Until then the
        instance keeps the Agent under its old identity.
      - Where the move landed, the instance moves what it holds to the new identity and keeps the
        Agent's session. It assigns the new identity at the next report under the old one. A session
        that ended meanwhile has its disconnect written to the row the move landed in.
      - While the move is not known, a report under the old identity of which the instance holds no
        record is answered `Unavailable` and creates none.

11. **[SEC-admission-bootstrap-ca-optional §32](SEC-admission-bootstrap-ca-optional.md) decides it:
    A revocation ends the sessions it concerns, and only those, on every instance.**

12. **Caches are read again, not updated.**
    - Each instance may hold in memory Configurations, Deployments, Packages, the package floors,
      the revocation list, the certificate register and the Hosts, as the ports allow
      ([SRV-state-stores-contract-pair §2](SRV-state-stores-contract-pair.md)).
    - A notification of their kind has the instance read again at once what it concerns. For the
      revocation list, the register and the Hosts that is the whole ledger.
    - Nothing held is updated from the notification itself.

13. **On PostgreSQL the Operator plane reads the Agents from the database.**
    - What it shows of an Agent comes from the database, never from the memory of the instance that
      serves the request: its record, its presence, its staleness. So do the Agents each Host lists.
    - The Hosts, the certificates, the revocations and the pending enrolments it lists are the
      instance's copies. The instance reads them again on each notification of their kind and
      after a missed one (clauses 9, 10 and 12).
    - The four lists that grow with the fleet are answered a page at a time where a request asks
      for one ([API-lists-paged-by-cursor](API-lists-paged-by-cursor.md)).
    - An Agent's view names the instance that holds it, as read from the database:
      - `holder`, the instance id its presence names;
      - `holder_host`, the host name that instance's lease records.

      Both are empty for an Agent whose presence names no instance with a live lease. The Agent's
      detail shows them. The list of Agents filters by `holder`
      ([API-lists-paged-by-cursor §6](API-lists-paged-by-cursor.md)). Each lease records the host
      name of its instance for this.

14. **Rate limits and the admission throttle stay per instance.** Their buckets live in each
    instance's memory. A host that reconnects to another instance starts there with a full bucket.
    The manual tells operators to give the Agent plane's load balancer source-address affinity.
    That affinity keeps a peer on one instance and the throttle effective (clause 15).

15. **TLS ends at the instance, and the balancer keeps the peer's address.**
    - In front of the Agent plane sits a layer-4 load balancer with TLS passthrough. The client
      certificate in the handshake is admission, so TLS never terminates at the balancer.
    - The balancer must preserve the peer's source address, by client-IP preservation or direct
      server return.
    - The admission throttle, the aggregation of refusals and the affinity of clause 14 key on that
      address. Behind a balancer that rewrites it, every Agent is one address. A few refused hosts
      would then put the whole fleet into back-off.
    - The Server reads no PROXY protocol header.
    - The Operator plane may sit behind a balancer in the same way. Every request carries its
      credential, so no session state is shared.

16. **Two consecutive versions run side by side.** A rolling update replaces the instances one by
    one, so versions N and N+1 serve one database at once.
    - Each schema change is expand-then-contract over two releases. The migrations of N+1 name N
      as the oldest Server version that understands the schema they leave. The instances of N that
      still run therefore serve on it. What N+1 stops using is removed by N+2 at the earliest
      ([SRV-state-stores-contract-pair §22](SRV-state-stores-contract-pair.md)).
    - An instance fails its start, naming both versions and changing nothing, on a schema that
      names a version newer than its own as the oldest that understands it.
    - Each lease records the release of its instance. A lease of 0.8.0 holds no release, and the
      record names 0.8.0 by default.
    - An instance also fails its start while a live lease names a release older than the oldest
      Server version the schema names once the instance's own migrations are applied. It names its
      own release and the older one, and changes nothing. That lease's instance would serve on a
      schema it does not understand.
    - A lease that clause 2 takes over, whose process is gone, counts as none. With no such lease,
      as when every instance of an older release has stopped, the instance applies every migration
      it lacks. A Server on PostgreSQL may therefore skip releases while nothing older runs on its
      database.
    - An instance checks the schema and the live leases under the migrations' advisory lock
      ([SRV-state-stores-contract-pair §22](SRV-state-stores-contract-pair.md)) before it
      migrates. The transaction that takes its lease takes that lock too and checks the schema
      again. It does so at its start and whenever it takes a new lease after its own lapsed
      (clause 3). Of two instances that start at once, the later therefore sees the lease or the
      schema of the earlier.
    - On a schema that names a newer oldest Server version than its own, a start fails. An instance
      that finds one at a new lease stops as at a failed start, naming both versions. Its sessions
      ended with the lease it lost, and its Agents read as disconnected since that lease lapsed.
      Holding no lease, it writes nothing more, and it exits with a failure.
    - Instances of N and N+1 tell each other of their changes as clause 9 says. A kind N does not
      know counts as a missed notification (clause 10).
    - The one exception is the upgrade from 0.7.1, which holds no lease: it stops every Server of
      0.7.1 first ([SRV-state-stores-contract-pair §22](SRV-state-stores-contract-pair.md)).

    [SRV-state-stores-contract-pair §22](SRV-state-stores-contract-pair.md) decides how an instance
    applies the migrations it lacks.

17. **The database's durability is the operator's.** The manual states synchronous replication as
    an operating requirement: a failover must lose no audit entry and no revocation. Failover
    itself is the operator's infrastructure. An instance only reconnects, and clause 3 decides
    what it does in between.

18. **The instance that takes over the lease of a dead process closes its audit chain.**
    - A lease names the audit chain of the process that holds it
      ([SEC-audit-records-chained §3](SEC-audit-records-chained.md)).
    - At every renewal an instance looks for a lease that lapsed. It takes such a lease over in one
      transaction that locks the lease, so one instance alone takes it. In that transaction it:
      - appends `audit.chain_closed` to the chain the lease names, with `reason` `lease_lapsed`
        (or `holder_gone` for a lease clause 2 takes over before it lapsed) and `closed_by` the
        identifier of its own chain;
      - writes that entry's hash and the time into the chain record;
      - deletes the lease.
    - The store refuses an entry to a closed chain. A process that was cut off therefore cannot
      extend its chain afterwards.
    - An instance whose own lease lapsed takes its new lease (clause 3) with a new chain and writes
      nothing more to the old one.

19. **On PostgreSQL every act on shared state is one transaction on the rows it names.** Every
    instance shares these:
    - the certificate register, the revocation list and the Hosts;
    - the enrolment window with its queue;
    - the package floors;
    - the parts of a Configuration, a Package and a Deployment.

    No instance writes any of them whole from what it holds in memory.
    - These acts each change the rows they name and no other:
      - revoking or lifting one entry;
      - registering or removing one certificate;
      - writing one Host;
      - binding one `instance_uid` to a Host;
      - queueing, deciding or expiring one enrolment request;
      - opening or closing the window.
      - Each runs in one transaction that carries the notification of clause 9. The notification
        follows the transaction instead for two writes
        ([SRV-state-stores-contract-pair §8](SRV-state-stores-contract-pair.md) to
        [SRV-state-stores-contract-pair §10](SRV-state-stores-contract-pair.md),
        [SRV-state-stores-contract-pair §21](SRV-state-stores-contract-pair.md)):
        - a binding a report makes;
        - a Host row that a report, an issuance or a prune makes or moves forward.
      - An approval registers its certificate, writes the Host it mints and decides its request in
        one such transaction
        ([SRV-state-stores-contract-pair §9](SRV-state-stores-contract-pair.md)).
    - An `instance_uid` is bound to at most one Host, by a unique constraint. A binding that meets
      another Host's fails. The instance then reads the binding that holds and decides by it.
    - The bounds of the register, the revocation list, the bootstrap entries and the enrolment
      queue are counted in the transaction that would pass them. Each therefore holds for the fleet
      and not for one instance.
    - The ceiling on the Agents' records, `max_agents`, is counted from one row in the statement
      that creates a record
      ([SRV-state-stores-contract-pair §22](SRV-state-stores-contract-pair.md)).
      It therefore holds for the fleet too.
    - Admission reads the chain of a certificate to its root in the register, and the binding of an
      `instance_uid`, from the database. It may read them from a cache instead, which the
      notification of each change to them drops (clause 12).
    - An act that decides its write from what is stored reads it in the same transaction, under
      `SELECT … FOR UPDATE` on the row, and decides from what the database holds.
      - A package floor is set only when its version is not below the stored one
        ([PKG-versions-high-water-mark-floor §15](PKG-versions-high-water-mark-floor.md)). The
        Server compares them by SemVer precedence, as SQL does not order SemVer.
      - A Configuration's revisions, a Package's entries and a Deployment's members are rows of
        their own. An act adds or removes the ones it names. The transaction reckons the revisions
        a Configuration keeps from the rows and from the assignments that pin them
        ([SRV-state-stores-contract-pair §2](SRV-state-stores-contract-pair.md),
        [SRV-state-stores-contract-pair §21](SRV-state-stores-contract-pair.md)).
    - A Gateway's mark, set or taken away, is written only for a host the database knows, by its
      Host row or a register entry naming it. The transaction that writes the mark decides it, and
      refuses it otherwise, whatever the instance holds in memory
      ([SRV-fleet-record-agents-hosts §16](SRV-fleet-record-agents-hosts.md)).
      - So a Host another instance wrote is marked before this one hears of it. A host the database
        no longer knows is not marked from a stale copy.
      - An instance that held no copy of the Host reads the ledger again before it answers, so it
        holds the Host as stored.
    - A rollout holds the row of every Configuration, Package and Deployment its assignments pin
      `FOR KEY SHARE` until it commits. It fails when one is not stored, so it never writes a pin on
      what another instance deleted.
    - The deletion of a Configuration, a Package or a Deployment, and every write to a Package's
      entries, holds its row `FOR UPDATE` and counts the stored assignments that pin it. It
      therefore waits for such a rollout and is refused once the rollout committed.
    - An act that adds a Configuration or a Package to a Deployment holds the member's row
      `FOR KEY SHARE`, and is refused when the member is not stored. The deletion of a Configuration
      or a Package takes it out of every Deployment that holds it, in the transaction that deletes
      it.
      - So no Deployment names a member that another instance deleted, and no crash leaves one.
      - A member that a Server of 0.8.0 left in a Deployment after deleting it stays until it is
        taken out.

20. **A fleet that loses an instance comes back spread out.** The Agents of a lost instance
    reconnect as
    [SEC-tls13-transports-bounded §4](SEC-tls13-transports-bounded.md) says. That
    holds whether its connections were cut, closed as it drains, or ended by a lapsed lease. The
    first attempt is drawn over `[0, 30 s)`, and each instance is bounded to
    `max_new_connections_per_sec` new connections a second.
    - Thirty seconds is a third of G-20's 90 seconds: a lease time and two heartbeat intervals at
      the defaults, which leaves the rest for a lapsed lease and two heartbeats.
    - Of a fleet of 100 000 on three instances, the 33 000 Agents of a lost instance then arrive at
      about 1 100 a second across the two left, instead of within half a second.
    - The G-20 test sends the 3 300 Agents of one of three instances to the other two over 30
      seconds, about 56 a second each, below the bound of 200 each must absorb.
    - The WebSocket driver of `crates/hivevm-opamp` logs the delay it drew when a connection is
      lost. It may connect from a local address the application names. A Client names none. The G-20
      test names one per simulated host. A balancer keyed on the peer's address then tells the hosts
      apart, and the test sees that no Agent reconnected before its delay.

21. **A Gateway's pool keeps each downstream Agent on one instance while its connection lives.**
    - A Gateway's pool ([CLT-modes-and-gateway-bounds §7](CLT-modes-and-gateway-bounds.md)) reaches
      the Agent plane through the balancer as any peer does, so its connections may land on
      different instances.
    - A downstream Agent is assigned to one pool connection and stays on it while that connection
      lives. Every report of it therefore reaches one instance, and the takeover of clause 8
      happens only when that connection ends.
    - A downstream Agent therefore does not move between instances while its Gateway's connection
      stands. The Server needs no rule of its own for a Gateway's connections.
    - Under the affinity of clause 14 a Gateway's connections, which share its address, all land on
      one instance.
    - When the instance behind a pool connection is lost, that connection ends, and its downstream
      Agents stay connected to the Gateway.
      - Each is placed anew at its next report, on a live pool connection or on one the pool opens
        for it, and is taken over there once (clause 8).
      - The Agents behind a Gateway therefore reach another instance spread over one heartbeat
        interval, as they report.
      - The pool opens a replacement connection when a report needs one. The Gateway's own Client
        connection reconnects as
        [SEC-tls13-transports-bounded §4](SEC-tls13-transports-bounded.md) says.
    - Meanwhile the Gateway serves on what it holds:
      - its revocation list, refreshed every 30 seconds from whichever instance its fetch reaches
        and trusted for 300 seconds
        ([CLT-modes-and-gateway-bounds §14](CLT-modes-and-gateway-bounds.md));
      - its floors, fetched hourly
        ([PKG-versions-high-water-mark-floor §16](PKG-versions-high-water-mark-floor.md)).

      The list's version is the same on every instance
      ([SRV-state-stores-contract-pair §10](SRV-state-stores-contract-pair.md)). A fetch that
      reaches another instance is therefore answered `304`, and the list stays young enough to
      trust.
    - A Gateway is not refused for sending all its pool connections from one address:
      - the admission throttle counts failures only
        ([SEC-admission-bootstrap-ca-optional §19](SEC-admission-bootstrap-ca-optional.md)), and a
        Gateway's own certificate does not fail;
      - the rate limits key on its host and on each `instance_uid`
        ([SEC-tls13-transports-bounded §47](SEC-tls13-transports-bounded.md));
      - the bound on new connections a second counts every connection alike, and a pool of at most
        `upstream_connections` (default 10) is a handful within it.

      A pool connection refused under that bound waits its `Retry-After` as any Client does.

22. **One key, both by default.** `planes` in `server.toml` is an array of `"agent"` and
    `"operator"`, by default both.
    - An empty array, an unknown name or a name given twice fails startup, naming the key.
    - The environment sets it as every key, such as `FLEET_SERVER__PLANES='["agent"]'`
      ([SRV-configuration-toml-and-environment §3](SRV-configuration-toml-and-environment.md),
      [SRV-configuration-toml-and-environment §4](SRV-configuration-toml-and-environment.md)).
    - A release that does not know `planes` refuses it as an unknown key
      ([DEV-programs-on-tokio-and-axum §8](DEV-programs-on-tokio-and-axum.md)).
    - The operator must not set `planes` before every instance of the fleet runs a release that
      knows it. Until then every instance opens both planes, also during a rolling update
      (clause 16).

23. **An instance that must be alone opens both planes.**
    - With `[database] store = "fs"` there is one Server, and it must open both planes.
    - On PostgreSQL an instance must be alone where clause 2 says so: its `[blobs] store` is
      `"fs"`, or its client CA's or bootstrap CA's key is a file. Such an instance must open both
      planes too.
    - A `planes` that does not name both then fails startup. The message names `planes` and the key
      that makes the instance alone.

24. **What serves a plane's requests runs only where the instance opens that plane.**
    - Without the Agent plane an instance builds no `AgentCases`. It carries no Agent and writes no
      presence.
    - Without the Operator plane it builds no `OperatorCases`. It takes no act of an operator.
    - Every other task runs on every instance, whichever planes it opens. Among these
      tasks are:
      - its lease, and the takeover of a dead process's lease and chain;
      - its audit chain, with the pruning, the checkpoints and the export of the chains;
      - the notifications it listens for, and the caches it reads again;
      - the startup sweep of unreferenced blobs, and the removal of stale staging objects;
      - taking back, at start, the approvals the certificate register does not hold.

25. **Every instance reads and checks the whole configuration.**
    - Every instance reads and checks `server.toml` and its environment as one that opens both
      planes does, whichever planes it opens.
    - It requires the same keys and sections, checks the same values, and refuses what such an
      instance refuses.
    - This holds for `[tls]`
      ([SEC-tls13-transports-bounded §15](SEC-tls13-transports-bounded.md)) and for
      the files of `[rest.tls]`. It holds for the refusal of an Operator plane off the loopback
      without `[rest.auth]` too
      ([SEC-tls13-transports-bounded §14](SEC-tls13-transports-bounded.md)).
    - In what it reads and checks, a plane the instance does not open changes nothing. The
      instance checks that plane's keys and files as it checks those of a plane it opens.
    - The startup log names the planes the instance opens, and any plane it does not open.

    One `server.toml` therefore serves every instance of a fleet, with `planes` set per instance.

26. **An instance warns while a plane goes unserved.**
    - The lease records the planes its instance opens.
    - A lease written by a release that does not record planes counts as opening both. That holds
      for the older release's instances during a rolling update (clause 16).
    - When an instance takes its lease, and on each renewal, it reads the planes of every live
      lease.
    - For each plane that no live lease serves, it logs a warning naming the plane. It logs it once
      until a live lease serves the plane again.
    - It refuses nothing. How many instances serve each plane is the operator's.

**Out of scope:**

- the PostgreSQL schema and adapters themselves
  ([SRV-state-stores-contract-pair](SRV-state-stores-contract-pair.md));
- the audit chains, except for closing the chain of a process that died (clause 18)
  ([SEC-audit-records-chained](SEC-audit-records-chained.md)), and their checkpoints, a
  decision of their own;
- paging and filtering ([API-lists-paged-by-cursor](API-lists-paged-by-cursor.md));
- CA keys that every instance can reach;
- sharing rate limits across instances;
- a routing table or instance-to-instance messages;
- several databases or regions;
- the Agent plane's load balancer and the database cluster, which the operator runs;
- a database pool of each plane's own on an instance that opens both;
- a health endpoint;
- separate programs or images per plane;
- renaming the planes;
- the balancer, the orchestrator and how many instances of each plane a fleet runs.

## Latitude

None.

## Alternatives considered

- **A routing table of which instance holds which Agent.** An event would reach only the instance
  that needs it. The table must be written on every connect and reconnect, and it goes stale when
  an instance dies; a missed route is a missed revocation. A broadcast costs every instance one
  look per event.
- **Presence on every heartbeat.** It keeps `last_seen_ms` exact, at about 3 300 writes a second
  for 100 000 Agents, for a value the view shows to the second.
- **Shared rate limits in the database.** A token per message in PostgreSQL turns every message
  into a write. Per-instance buckets with source-address affinity keep the limit effective for the
  peers it is meant for.
- **An external message bus** (NATS, Redis). It is one more component to run and secure, and
  `NOTIFY` already commits with the change it announces, so no event leaves before its data.
- **A designated leader that alone handles events.** It brings back the single point of failure
  this ADR removes. What must not run twice at once runs under an advisory lock that any instance
  can take: the sweep of unreferenced blobs, the removal of stale staging objects, and pruning the
  closed audit chains.
- **Keep serving through a database outage.** An instance would admit with the revocation list it
  last saw and could not learn of a new revocation. Clause 3 fails closed once the lease lapses.
- **Duplicate detection across instances.** It would rekey an Agent that only reconnected to
  another instance after a lost connection, before the old instance noticed. The newest connection
  takes the Agent instead.
- **A connection that presented no host has no peer, as the old clause 8 decided.** One Agent
  whose certificate names no host is then re-keyed when it reconnects before the Server saw its old
  connection end. It loses its labels and its assignment, and leaves an orphan record. The rule
  guards nothing that admission does not already allow
  ([SEC-admission-bootstrap-ca-optional §12](SEC-admission-bootstrap-ca-optional.md)).
- **The newest connection always takes the Agent, whatever it presented.** Simplest. It drops the
  rekeying of every duplicate on another peer, clones on two hosts and two Gateways among them, so
  only the likely-duplicate log after ten holder changes a minute would remain. Two clones would
  then take one record from each other at every report. Rejected: it widens what one certificate
  takes from another beyond the case at hand.
- **On a conflict, ask the old connection with a ping and decide after its pong or a bound.** The
  most precise: a live old connection keeps the Agent, a dead one loses it. But the report path
  would wait inside the take and the fleet lock, and every conflicting report would wait up to the
  bound. Rejected for its cost and complexity.
- **The Server ends an idle WebSocket, for example after two heartbeat intervals.** It narrows the
  window after a silent network loss to that bound. It does not close the window of a reconnect
  within the bound, so it is at most a complement. It touches
  [SEC-tls13-transports-bounded](SEC-tls13-transports-bounded.md), and is a decision of its own.
- **Every member certificate must name its host.** Admission would refuse, or startup would warn
  about, a certificate without `urn:opamp-fleet:host:<id>`. It removes the case at its root. But it
  changes [SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md) and breaks
  every fleet whose operator provisioned certificates without the host.
- **The peer follows a renewal through the certificate register.** The register knows which
  certificate a renewal replaced, so a renewed certificate could count as its predecessor's peer.
  The Client waits for the Server's close before it reconnects after a renewal, so the two
  connections meet only where the Server answers later than 1.5 seconds. A look-up of the register
  on every conflicting report is not worth that case.
- **An update replaces every instance: the instances of the old version stop before the first of
  the new one starts.** Simpler, since no instance ever meets a record or a notification of the
  other version. But an update would stop the whole fleet's Server for as long as the new version
  takes to start. Clause 16 lets two consecutive versions serve one database side by side.
- **No instance holds a CA key on the Server, rather than in a file.** While a file is the only
  form of a CA key, the two rules are one. The wider rule would also forbid a key every instance
  reaches without holding it in a file. Clause 2 forbids the file.
- **A notification drops the cached entry, and its next use reads it again.** The revocation list
  ends the sessions it concerns as it changes
  ([SEC-admission-bootstrap-ca-optional §32](SEC-admission-bootstrap-ca-optional.md)). A list read
  only on its next use would leave a revoked session open until some admission or request reads it.
  Clause 12 reads again at once what a notification concerns.
- **A kept put-back follows a re-key through another instance.** The instance that keeps it cannot
  learn the new identity. The store records no move, a notice names the old identity alone
  (clause 9), and only the instance that made a re-key holds both. A record of the move, a notice
  naming both, or the put-back on the Agent's row would each need a migration or a wider notice.
  The case stays not seen and is logged (clause 8).
- **Leave a group to its next placement.** No notice would name a binding of a group's Host or a
  Client Agent's first arrival over a Gateway. A fellow Agent would inherit a Client Agent bound or
  taken through another instance only once the group is placed again for a reason of its own: a
  label change, a report that changes, a missed notification. Its effective description in that
  instance's memory would lag behind the fleet view for as long, and the operator manual would have
  to explain the lag. The two notices cost one `NOTIFY` each after a commit that widens nothing an
  instance admits (clause 9), and clause 8 places the group again when they arrive.
- **Carry the Client Agent's labels in the notice.** No read would follow the notice. But the notice
  would become a carrier of data, which clause 9 keeps out of it: the notice names a kind and an
  identifier, and what changed is read.
- **Separate programs per plane.** An OpAMP server and a control server isolate the planes as a
  role per instance does, but add a second artifact, image and release path, for no isolation one
  program cannot give. Rejected, as
  [SRV-groups-ranked-stores-behind-ports](SRV-groups-ranked-stores-behind-ports.md) rejects it.
- **A command-line flag**, such as `serve --plane agent`. The role would stand in the start
  command rather than in the configuration, against
  [SRV-configuration-toml-and-environment §1](SRV-configuration-toml-and-environment.md), which
  configures the Server from TOML and its environment, and the startup log of keys would not show
  it. Rejected.
- **The role read from the listen keys**, a plane opened only when its address is set. It needs no
  new key, but both addresses have defaults, and an Operator plane that disappears because a
  key is missing is a surprise. Rejected.
- **Each instance requires and checks only the keys of the planes it opens.** An instance of the
  Agent plane alone would need no Operator-plane certificate or credential. But a table of which
  key binds which plane would have to follow every new key. A configuration one instance accepts
  could also fail another, or the same one once its role changes. Rejected; clause 25 has every
  instance check the whole configuration.
- **A database pool, or a runtime, of each plane's own inside one instance.** It keeps a
  reconnecting fleet from starving the operator of connections on every instance, without roles.
  It does not isolate memory, CPU or the loss of a host, and adds a second pool size to set.
  Rejected for now; it stays open (see *Out of scope*).
- **A health endpoint.** A probe could ask whether the lease is held rather than whether a port is
  open. The closed listener of a lapsed lease already answers that (clause 3), and an endpoint is a
  route more on a plane. Rejected;
  [OPS-releases-glibc-floor-installers §17](OPS-releases-glibc-floor-installers.md) leaves it to a
  later decision, and that ADR's *Alternatives considered* and *Consequences* defer it too.
- **Every instance serves both planes.** Its lease would gate, close and drain both listeners,
  and the image would be probed on `4320` alone. The operator would size the instances for the
  reconnecting fleet and the console together. The planes would compete for one instance's CPU,
  memory and pool at the moment G-20 asks the Operator plane to stay usable: when the Agents of a
  lost instance reconnect. A heavy read or a reconnect storm would reach both. Rejected for the
  `planes` key (clause 22).
- **Send a restart put back again whatever the Agent reported.** A Client of 0.8.16 restarts
  nothing on the repeat, but one restarted in between restarts again, and the operator sees the
  restart queued after the Agent reported it completed.
- **End it only on `COMPLETED`.** `EXECUTING` already tells that the command arrived; waiting for
  the end leaves the window in which the restart goes out again.
- **Clear it whatever the stored last command is.** A request made through another instance
  between the status and the clear would be lost.
- **A record of its own that narrows clause 8.** The status was first decided so, in an ADR of
  its own on 2026-12-21, and the normalization of 2026-12-22 folded it into clause 8.

## Sources / Prior art

- PostgreSQL documentation: [`NOTIFY`](https://www.postgresql.org/docs/current/sql-notify.html)
  (delivered on commit, only to sessions listening at that moment, payload below 8000 bytes) and
  [advisory locks](https://www.postgresql.org/docs/current/explicit-locking.html#ADVISORY-LOCKS).
- [Patroni](https://patroni.readthedocs.io/) and [CloudNativePG](https://cloudnative-pg.io/) for
  synchronous replication and failover run beside the application.
- The code: `AppState` and its `push` channel in `crates/fleet-server/src/fleet.rs`; the duplicate
  detection in `crates/fleet-server/src/fleet/session.rs` and
  `crates/fleet-server/src/fleet/ownership.rs`; the session guard in
  `crates/fleet-server/src/agent_plane/agent_cases.rs`; `subscribe` in
  `crates/fleet-server/src/trust/revocation.rs` and `crates/fleet-server/src/trust/enrolment.rs`.
- The specification's goal G-20 and its success criteria.
- The code: `instance::serve` and `Planes` in `crates/fleet-server/src/instance.rs`, which bind,
  gate and drain the planes an instance opens; `pool_size` in
  `crates/fleet-server/src/stores/sections.rs`; the signing of a CSR in
  `crates/fleet-server/src/fleet/approval.rs` and of a bootstrap certificate in
  `crates/fleet-server/src/trust/bootstrap.rs`.
- The code of the defect: `Carried::of` in `crates/fleet-server/src/fleet/ownership.rs`, its use in
  `report_round` in `crates/fleet-server/src/fleet/session.rs`, `Subject::Certificate` in
  `crates/fleet-server/src/trust/agent_rate.rs`, `probe` in
  `crates/hivevm-opamp-connect/src/client/connection.rs`, `CLOSE_ANSWER` in
  `crates/hivevm-opamp-connect/src/client/ws.rs`, and the offer's handling in
  `crates/fleet-agent/src/connection/transport.rs`.
- The OpAMP specification's `AgentIdentification` and its duplicate `instance_uid` detection, a
  SHOULD of the Baseline, which names no way to tell a duplicate from a reconnect.
- Kubernetes, [Configure liveness, readiness and startup
  probes](https://kubernetes.io/docs/tasks/configure-pod-container/configure-liveness-readiness-startup-probes/):
  a TCP probe per container port, which clause 3 sets per role.
- The OpAMP specification v0.21.0, `CommandStatus` and the capability `ReportsCommandStatus`.
- The review of the Server's command status (#346), which left the doubt that clause 8's status
  answers.

## Consequences

- Positive: G-20. Losing an instance loses its sessions, whose Agents reconnect to another, spread
  out, and the fleet is served on. Capacity grows by adding instances.
- Positive: no routing state to keep correct. Every instance runs the same code on the same data.
- Positive: a floor set from a stale view cannot lower the stored one (clause 19). A floor stored
  too low would still not lower a Client: each Client keeps the highest floor it verified
  ([PKG-versions-high-water-mark-floor §17](PKG-versions-high-water-mark-floor.md)). The harm of a
  floor served late is therefore bounded by the Clients that never saw the higher one.
- Positive: the Agent plane and the Operator plane can each run on instances of their own, scaled
  and kept available apart. A reconnecting fleet does not slow the instances an operator acts
  through, and a heavy Operator-plane read does not slow the sessions.
- Positive: the Operator plane can run in an internal network only.
- Positive: one `server.toml` serves every instance, and a role changes by one key alone.
- Positive: nothing changes for an installation that sets no `planes`.
- Negative / trade-offs: a database outage longer than a lease stops admission on every instance.
  That is the price of never admitting against a stale revocation list.
- Negative / trade-offs: `last_seen_ms` in the view may be one presence interval old, and the
  staleness budget grows by that interval.
- Negative / trade-offs: every instance wakes on every event, and an instance whose listening
  connection drops re-reads everything it holds.
- Negative / trade-offs: a peer spread across instances meets a rate limit per instance. The
  manual's source-address affinity is what keeps the limit as tight as on one instance.
- Negative / trade-offs: the one database and the one object store are what every instance stands
  on. G-20 holds only while they are made redundant, which is the operator's (clause 17).
- Negative / trade-offs: a Server that holds a CA key in a file runs alone. Several instances serve
  a fleet whose certificates are issued outside the Server, or by keys every instance reaches,
  which are a decision of their own. A Server with a CA key in a file gains a standby at most: an
  instance its service manager starts again until the database has ended the session of the one it
  replaces, whose lease it then takes over (clause 2).
- Negative / trade-offs: every schema change takes two releases. An instance does not start while a
  lease is live whose release is older than the oldest Server version its migrations leave, so an
  upgrade that skips a release waits until those leases are gone (clause 16). The upgrade onto the
  first release of several instances stops every Server.
- Negative / trade-offs: cloned machines that share an `instance_uid` are rekeyed when both reach
  one instance, and only logged as a likely duplicate when they reach two (clause 8).
- Positive: an Agent whose certificate names no host keeps its identity, its labels and its
  assignment when it reconnects before the Server saw its old connection end. No orphan record is
  left behind (clause 8).
- Negative / trade-offs: clones that present one certificate without a host share one record, as
  clones with one host's certificate do. They are no longer re-keyed, and only the likely-duplicate
  log names them (clause 8).
- Negative / trade-offs: the first renewal of a provisioned certificate gives the Agent a new peer.
  Where the Server answers the Client's close later than 1.5 seconds, the reconnect after it is
  re-keyed once (clause 8).
- Follow-ups: a bound on idle WebSockets on the Server, which would shorten how long a dead
  connection reads connected.
- Follow-ups: a test whose Server checks no client certificate still re-keys an Agent that
  reconnects early. `a_config_change_reaches_both_supervised_agents_over_one_connection` in
  `crates/fleet-agent/tests/e2e.rs`, where the defect was first seen, is such a test. It needs a
  fix of its own, such as a Server that checks a client certificate, or a wait for the old
  connection's end.
- Negative / trade-offs: a load balancer that rewrites the peer's address cannot be used in front of
  the Agent plane (clause 15).
- Negative / trade-offs: a fleet with roles needs at least two instances of each plane to keep
  both available, so four instances where two served before.
- Negative / trade-offs: an instance that must be alone opens both planes (clause 23). An
  installation with a CA key in a file, or with blobs on the filesystem, therefore runs no roles.
- Negative / trade-offs: one more key, and a probe that depends on it; a lease record with a new
  column, which a migration adds.
- Negative / trade-offs: every instance needs every file its configuration names, those of the
  plane it does not open among them (clause 25).
- Negative / trade-offs: a fleet takes up roles in two steps. Every instance first runs a release
  that knows `planes`, and only then may the operator set it (clause 22).
- Follow-ups: CA keys every instance can reach; a pool of each plane's own, where combined
  instances need it; a health endpoint.
- Positive: a restart the Agent reported is not sent again, and the operator does not see it
  queued after it completed (clause 8).
- Negative / trade-offs of that status:
  - A status report that ends a put-back writes the store once more, after the fleet lock is let
    go.
  - Where that write fails, the instance holds the restart as ended while the store still queues
    it; a catch-up may deliver it again.

## Enforcement

The tests of clauses 1 to 21 carry `Verifies: SRV-instances-share-one-database`. They run against
the PostgreSQL that the `FLEET_TEST_POSTGRES_*` variables name
([SRV-state-stores-contract-pair §25](SRV-state-stores-contract-pair.md)). They run with two
instances in one test process, or three where a bullet says so. Most stand in
[`crates/fleet-server-ha/tests/instances.rs`](../../crates/fleet-server-ha/tests/instances.rs),
[`crates/fleet-server/src/fleet/ownership.rs`](../../crates/fleet-server/src/fleet/ownership.rs) and
the adapters under
[`crates/fleet-server-ha/src/stores/postgres/`](../../crates/fleet-server-ha/src/stores/postgres/).
They decide:

- A rollout on instance A reaches an Agent connected to instance B. A revocation on A closes B's
  session of that certificate with `1008` and `revoked`.
- An enrolment approved on A is offered on B's enrolment connection.
- A fellow Agent B placed before A bound the Host's Client Agent inherits that Client Agent's
  labels in B's memory once the binding's notice reaches B. Afterwards A takes a Client Agent behind
  a Gateway. A fellow Agent behind that Gateway that B placed inherits its labels once that notice
  reaches B (clauses 8 and 9). A Client Agent that first arrives over a Gateway's
  Host is announced after its commit.
- Every line A and B log carries the instance id of the one that wrote it. When A takes over B's
  lapsed lease, A logs its own id and B's. A Server on the filesystem store logs no instance id.
- B answers `304` to the `ETag` of the Gateways' revocation list that A answered. A revocation on
  either moves it on both.
- When B's lease lapses, B's Agents read as disconnected through A's Operator plane. B ends its
  sessions and refuses TCP connections on the planes it opens until it holds a new lease, then
  accepts them again. With its renewals held back, B stops serving no later than A reads its lease
  as lapsed.
- An instance whose clock jumps past its lease's lapse while it was not running answers its next
  request `503`, closes the listeners it opens, and opens them again under a new lease. A message
  its open session carries then is not answered. While the lease is lapsed by the instance's clock,
  a request on a plane it opens and an Agent's message are answered `503`, though no listener is
  closed yet. Nothing is sent to an Agent unasked then: a restart requested meanwhile stays queued.
- A queued restart whose command a WebSocket connection does not take, or whose plain-HTTP answer
  is past the size limit, stays queued, and the Agent's next connection is sent it. A put-back the
  store refuses is tried again, at growing intervals, until it holds.
- A Gateway whose pool reaches both A and B keeps the holder of each downstream Agent unchanged
  while the Agent's pool connection lives.
- When A stops, B takes over each Agent behind that Gateway that A held once, at its next report,
  and the Agent stays connected to the Gateway. The Gateway's revocation list fetched from B is
  answered `304` and stays trusted, and its floors are served on.
- During the 10 000-Agent failover below, no admission throttle refuses a Gateway's ten pool
  connections from one address. The bound on new connections refuses them no more than any peer.
- A's Operator plane names B as the holder of an Agent B carries, with B's host name. It names none
  once B's lease has lapsed. `holder=<B>` lists exactly the Agents B holds.
- An Agent behind a Gateway that B carries inherits in B's memory the labels of its Client Agent,
  which A carries.
- On `SIGTERM` an instance refuses new connections at once and answers a request in flight. It
  closes its WebSocket sessions with `1001` spread over `drain_secs`. It exits once its presence,
  its chain's close and its lease's release are written. `drain_secs` outside 0 to 300 fails
  startup naming the key.
- After B's listening connection is dropped and restored, a revocation committed in between still
  ends B's session.
- A second instance fails startup naming the key on a database where the first runs with
  `[blobs] store = "fs"`, with a `[client_ca] key_file`, or with an
  `[enrolment] bootstrap_ca_key_file`. So does an instance with either of them on a database where
  another instance holds a live lease. An instance that must be alone and loses its lock's
  connection logs it, ends its sessions and refuses every call.
- Two instances revoking two certificates at once leave both revoked. Two instances lifting and
  adding revocations at once leave the list both acts decided.
- A certificate renewed on A, whose predecessor is revoked later on A, is refused on B, whose
  register held neither the renewal nor the revocation before.
- Two instances binding one `instance_uid` to two Hosts at once leave one binding, and the second
  instance decides by it.
- Two instances queueing an enrolment request each keep both requests. The queue's bound counts the
  requests of every instance.
- B serves a floor set on A at once. B refuses a floor below the stored one, though B's memory holds
  an older, lower floor.
- Two instances saving one Configuration at once keep both revisions. Two instances uploading two
  entries of one Package keep both. Two instances adding two members to one Deployment keep both.
- B does not delete a Configuration whose revision a rollout through A pins, though B's memory
  holds no such pin. B neither changes nor deletes a Package A pins, and does not delete a
  Deployment A released through. A deletion through B while A's rollout has not committed waits
  for it and is then refused.
- A Configuration or a Package deleted through B is refused when A adds it to a Deployment before
  taking up the deletion. An add through A that holds the Deployment while B deletes the member
  leaves no Deployment naming it.
- B's sweep keeps a blob that an entry written through A names, though B has not read the entry.
  The staging object of a lease released at an orderly shutdown goes with the next sweep on any
  instance. Two instances sweeping at once delete it once.
- One hundred heartbeats of one Agent within one presence interval write its presence once.
- An Agent that reconnects from B to A is held by A, and B stops carrying it.
- An Agent no instance carries is in no instance's memory. A's Operator plane lists it, with its
  record and presence, from the database. A Server on the filesystem store lists the same Agent
  from memory.
- Labels and an assignment set through A on an Agent B carries survive B's next write of that
  record while A's notification is held back from B. B holds them once it arrives.
- A notification is never received before the change it announces can be read. A change whose
  transaction rolls back sends none.
- A binding a report makes, and a Host row a report, an issuance or a prune makes or moves forward,
  are announced after their commit:
  - another instance hears of them;
  - one whose notice was lost between the commit and the `NOTIFY` holds them after its next lease
    renewal;
  - a notice that fails is sent again, and the write answers as made.

  Every notice sent after a commit may be lost. Another instance still hears each of these: a
  revocation, a release, a re-key, the release of every binding of a Host, a Gateway's mark, a Host
  forgotten, a register entry.
  A call that fails after a binding has its instance read the ledger again at once.
- A Gateway's mark through A of a Host B wrote, which A has not taken up, is written. A then holds
  the Host as stored, and B holds the mark once it hears of it. A host neither the Hosts nor the
  register names is refused through any instance, one that still holds it in memory included, and
  nothing is written.
- A notification of a Configuration, a Deployment, a Package or a revocation has the instance read
  the database's again at once.
- After B's listening connection is restored, B holds the labels set and the Agents taken in
  between. An approval decided in between reaches B's enrolment connection. A notification of an
  unknown kind makes B re-read as after a lost connection.
- Two instances taking one Agent at once leave it carried by one of them, never by none.
- An instance whose take of an Agent another instance's take overtakes, before it holds the Agent in
  memory, stops carrying it once it hears of that take.
- A report whose call to the database is held leaves the fleet lock free. Another Agent's report is
  answered meanwhile, and another peer's TLS handshake completes.
- An Agent whose report's call to the database is held is answered a ping on the same connection
  meanwhile.
  - The messages of one connection are handled one at a time and answered in the order they
    arrived.
  - A connection with eight messages, or the message limit in bytes, waiting is read no further
    until one is handled.
  - Of the 10 000-Agent fleet below, connecting locally, every Agent is held within 60 seconds of
    the last connection opened, at least 150 new Agents a second. None is re-keyed as a duplicate,
    as an Agent whose connection was ended for silence is.
- Many Agents created at once through twelve instances leave no more records than `max_agents`.
- A presence row ends with its connection. The row names no holder once the Agent disconnected and
  the next batch ran, for each of these Agents:
  - one whose take's answer was lost;
  - one re-keyed;
  - one taken by B and disconnected there before A hears of the take, whose holder's lease may have
    lapsed;
  - one whose batch is held between its commit and its answers while it is taken again.

  An Agent that disconnected under a lease that was then lost has its record flushed at shutdown.
- B carried an Agent and wrote its disconnect. A then carries it with a take that was not written.
  The Agent keeps the report A wrote at B's shutdown flush. That holds also where the record was
  forgotten and created again through B. It holds where B still holds the row with a live lease as
  it stops.
- An Agent may start again with lower sequence numbers, and B's flush may write its older record
  over A's report. The Agent has A's record again at A's next report, whether or not B still holds
  the row.
- An Agent whose holder changes eleven times within a minute is logged once as a likely duplicate.
- A peer of ten Agents whose first reports wait longer than one heartbeat interval keeps its Agents'
  identities when it comes back on a new connection.
  - The older connection's reports and goodbye do not take them back or end them while the newer
    one carries them.
  - A duplicate on a connection of another peer is re-keyed. Two certificates that name no host
    are two peers.
  - An Agent may come back on a new connection with the same certificate without a host. The new
    connection carries it, and the Agent keeps its identity and its labels.
  - A duplicate on a connection that presented no client certificate is still re-keyed.
  - A queued restart is handed out, in a reply or sent unasked, only on the connection that carries
    the Agent.
  - An Agent on two connections of one Gateway may move to the older one. Its report there takes it
    once the newer one has carried none of its reports for a heartbeat interval, and not before.
    Its goodbye there ends it, and it is asked for its component map there.
- A re-key, a revocation, a label and a floor whose commit lands after the call's answer was lost
  are held in the instance's memory once the commit lands.
  - The re-keyed Agent is one row under its new identity, and no record is created for its old one.
  - A re-key whose read back failed keeps the Agent's session in three cases:
    - when its own notification arrives;
    - when its read back there fails first;
    - when a report or a rollout finds the old row gone.
  - It writes the disconnect of a session that ended meanwhile to the new row. It assigns the same
    new identity at the next report.
  - A report under the old identity is refused as long as the move is not known.
  - A notification of an earlier call of the instance's own is not taken for that of a call whose
    answer was lost.
  - The read back of a take still in flight waits for it, so the row ends with the connection once
    the Agent disconnected.
- On an orderly shutdown an instance writes the presence of its Agents and releases its lease.
  Another instance reads them as disconnected at once.
- An instance that must be alone, started within `lease_secs` of the crash of the process it
  replaces, takes that process's lease over and starts.
- Instances of version N and N+1 on one database both serve the Agents that report to either. A
  notification of a kind only N+1 sends makes the instance of N re-read as after a lost connection.
- An instance fails its start, naming both versions and leaving the schema as it was, in two cases:
  - on a schema whose oldest Server version is newer than its own;
  - while a live lease names a release older than the oldest Server version the schema names once
    its own migrations are applied, whether those migrations are applied already or not.

  A lease of 0.8.0 records 0.8.0 by the default. A lease clause 2 takes over counts as none. With
  no such lease the instance migrates the schema it finds and starts.
- An instance of N that starts while one of N+2 migrates either is seen by it, which then fails, or
  sees N+2's schema and fails. An instance of N whose lease lapsed while N+2 migrated stops when it
  takes its new lease
  ([`stateless_instance.rs`](../../crates/fleet-server-ha/tests/stateless_instance.rs)
  `an_instance_whose_lease_lapsed_on_a_newer_schema_exits_naming_both_versions`).
- The two G-20 tests of [`g20.rs`](../../crates/fleet-server-ha/tests/g20.rs) run three Server
  processes at the defaults, `max_connections` and `max_agents` raised for the fleet.
  - They run behind a layer-4 balancer of the test's own. It hashes the peer's address over the
    instances that answer its probe. It connects to the instance from the peer's own address, which
    on the loopback every test address is, so the instances see the peer's address.
  - Each simulated host has a certificate and an address of its own and carries `k` Agents on one
    connection through the `crates/hivevm-opamp` client.
  - The tests name `k`, and the time the fleet took to connect, which neither bound counts.
- A fleet of 10 000 simulated Agents, one on each connection, across three instances, one of them
  killed (`SIGKILL`), is carried by the other two within `lease_secs` plus two heartbeat intervals
  (`g20_a_killed_instance_s_agents_are_carried_by_the_others_within_the_bounds`).
  - Each Agent taken over costs one holder write, and no notification is left unread once they are
    carried.
  - A revocation committed during the takeover ends its session within `lease_renew_secs`.
  - No Agent of the stopped instance reconnects before the delay clause 20 drew for it.
  - The test names its fleet size, its instance count and its timings, and fails when a bound is
    missed (G-20).
- The presence batches and notifications of 100 000 simulated Agents run for ten minutes
  (`g20_three_instances_carry_the_presence_and_notifications_of_100_000_agents`).
  - The Agents report at the default heartbeat, ten on each connection, so that one machine holds
    the simulated fleet. That is about 3 300 reports a second, across three instances on one
    database.
  - No presence batch is written later than its interval after it was due, and no notification is
    left unread (G-20).
  - Meanwhile one Agent in a hundred reconnects each minute, and labels are set on 100 Agents every
    five seconds. Once a minute a Configuration is rolled out to 10 000 Agents and a certificate is
    revoked. A page of the Agents is read every ten seconds.
- `[database] lease_secs`, `lease_renew_secs` or `presence_interval_secs` with `store = "fs"` fails
  startup naming the key.
- When B stops without an orderly shutdown, A takes over B's lease once it lapsed. A closes B's
  chain with `audit.chain_closed`, `reason` `lease_lapsed` and `closed_by` A's chain.
  `audit-verify` reports B's chain as closed, and the store refuses an entry B appends to it
  afterwards.

Tests that carry `Verifies: SRV-instances-share-one-database` decide clauses 22 to 26, and
what clauses 1 and 3 say of the planes an instance opens:

- The configuration's tests:
  - An empty `planes`, an unknown name and a duplicate fail startup. Without the key both planes
    are opened (clause 22).
  - `FLEET_SERVER__PLANES='["agent"]'` in the environment opens the Agent plane alone, as
    `planes = ["agent"]` in `server.toml` does (clause 22).
  - A `planes` without both fails startup on the filesystem store. It fails too on PostgreSQL with
    `[blobs] store = "fs"`, with a `[client_ca] key_file`, or with an
    `[enrolment] bootstrap_ca_key_file`. Each message names `planes` and that key (clause 23).
  - An instance with `["agent"]`, and one with `["operator"]`, refuses each invalid configuration
    that an instance with both planes refuses, with the same message (clause 25).
  - Among these configurations are one without `[tls]`, one whose `[rest.tls]` key file cannot be
    read, and one with `[rest] listen` off the loopback and no `[rest.auth]`.
  - Each kind starts with the same valid configuration as an instance with both planes. Its
    startup log names the plane it opens and the plane it leaves closed (clause 25).
- An instance test on PostgreSQL:
  - With `["agent"]` nothing listens on the Operator plane's address. With `["operator"]` nothing
    listens on the Agent plane's.
  - A lapsed lease closes only the listeners opened, and a drain ends only those (clauses 1 and 3).
- A test of the composition root decides clause 24:
  - An instance without the Agent plane builds no `AgentCases`. It carries no Agent and writes no
    presence batch.
  - An instance without the Operator plane builds no `OperatorCases`.
  - Both kinds hold a lease and an audit chain, and take over a lapsed lease.
- An instance test on PostgreSQL runs one instance of each plane. A revocation committed through
  the Operator-plane instance ends the session on the Agent-plane instance within one lease
  renewal interval, as G-20 asks.
- A G-20 test in [`g20.rs`](../../crates/fleet-server-ha/tests/g20.rs) runs another topology than
  the two G-20 tests above, whose arithmetic clause 20 states:
  - Three Server processes open the Agent plane alone, and a fourth opens the Operator plane
    alone. They carry the 10 000 simulated Agents of the failover test.
  - One Agent-plane instance is killed (`SIGKILL`), and its Agents reconnect to the other two.
  - The window opens with the kill. It closes once the lost instance's Agents are all carried
    again.
  - In the window the test walks the list of the Agents through the Operator-plane instance, 100
    Agents a page. A walk reads the list from its first page to its last.
  - In the same window it sends revocations to the Operator-plane instance.
  - Each page must be answered `2xx` with its entries within 2 seconds.
  - Each revocation must be committed and answered `2xx` within 2 seconds.
  - At least one whole walk and one revocation must complete inside the window. The test fails
    when no whole walk or no revocation does.
  - The test fails when any of these is missed (G-20).
- A lease test:
  - An instance logs the warning of clause 26 while no live lease serves a plane. It does not log
    it again until one has served it.
  - A lease of a release that records no planes counts as serving both.

**The tests.** Each test below carries `Verifies: SRV-instances-share-one-database`. Those
marked Q-2 carry `Verifies: Q-2` besides.

- in `crates/fleet-server/src/agent_plane/agent_cases.rs`:
  - `a_restart_command_reported_unsent_is_queued_again`;
- in `crates/fleet-server/src/config.rs`:
  - `the_new_connection_rate_and_the_drain_are_bounded`;
  - `an_instance_with_files_of_its_own_must_be_alone`;
  - `planes_opens_both_by_default_and_refuses_an_empty_unknown_or_repeated_name`;
  - `planes_from_the_environment_opens_what_the_file_would`;
  - `an_instance_that_must_be_alone_refuses_planes_without_both`;
  - `an_instance_of_one_plane_refuses_what_one_of_both_refuses_with_the_same_message`;
  - `the_lease_keys_apply_to_postgresql_alone`;
- in `crates/fleet-server/src/trust/enrolment.rs`:
  - `two_instances_on_one_store_answer_a_request_as_the_store_holds_it`;
  - `a_decision_on_a_request_another_instance_is_deciding_is_answered_so`;
- in `crates/fleet-server/src/fleet/ownership.rs`:
  - `a_restart_whose_send_failed_is_queued_again_on_files`;
  - `a_kept_put_back_is_dropped_by_a_request_or_a_delivery_meanwhile`;
  - `a_kept_put_back_goes_with_its_agents_forget`;
  - `a_try_found_due_is_not_made_once_a_request_and_its_delivery_dropped_it`;
  - `a_request_announced_by_another_instance_drops_a_kept_put_back`;
  - `a_put_back_the_store_refuses_is_tried_again_until_it_holds`;
  - `what_is_kept_of_an_agent_moves_whole_with_a_rekey` (Q-2);
  - `a_rekey_on_the_same_instance_leaves_nothing_under_the_old_identity_on_files`;
  - `a_forgotten_agent_leaves_nothing_behind_on_files` (Q-2);
  - `a_kept_put_back_follows_a_rekey_the_agent_asks_for_on_files`;
  - `a_kept_put_back_whose_row_another_instance_rekeyed_is_logged`;
  - `a_kept_put_back_stays_with_its_agent_when_a_duplicate_is_rekeyed`;
  - `an_agent_on_a_new_connection_of_its_host_is_carried_by_it_and_not_rekeyed`;
  - `an_agent_whose_certificate_names_no_host_keeps_its_identity_on_an_early_reconnect`;
  - `a_goodbye_on_an_older_connection_of_the_host_leaves_the_agent_with_the_newer`;
  - `a_queued_restart_is_not_sent_on_an_older_connection_of_the_host`;
  - `an_older_connection_of_the_host_is_not_asked_for_the_component_map`;
  - `a_gateway_s_agent_moved_to_an_older_connection_is_taken_there_after_an_interval`;
  - `within_an_interval_an_older_connection_of_a_gateway_does_not_take_the_agent_back`;
  - `the_offered_heartbeat_interval_decides_when_a_carrier_is_stale`;
  - `a_carrier_whose_report_waited_an_interval_is_not_stale_once_it_took_the_agent`;
  - `an_older_connection_takes_the_agent_back_when_the_newer_closes_meanwhile`;
  - `what_another_server_wrote_is_taken_up_and_places_the_group_again`;
- in `crates/fleet-server-ha/src/fleet_tests/ownership.rs`:
  - `an_agent_taken_back_here_while_its_holder_is_read_stays_carried`;
  - `a_record_another_instance_created_is_taken_as_stored_and_never_removed`;
  - `a_take_up_never_undoes_a_newer_act_of_its_own_instance`;
  - `a_take_up_reads_again_what_differs_in_one_read`;
  - `a_catch_up_reads_the_records_once_and_the_holders_once`;
  - `the_goodbye_of_an_agent_whose_take_lost_its_answer_is_written`;
  - `a_lost_take_whose_row_was_taken_since_writes_no_goodbye`;
  - `the_goodbye_of_an_agent_rekeyed_is_written_under_its_new_identity`;
  - `a_label_whose_answer_was_lost_is_taken_up_once_it_commits`;
  - `a_floor_whose_answer_was_lost_is_taken_up_once_it_commits`;
  - `a_revocation_whose_answer_was_lost_is_taken_up_once_it_commits`;
  - `a_rekey_whose_answer_was_lost_is_read_back_and_stands`;
  - `a_rekey_whose_read_back_failed_is_read_back_at_the_next_report`;
  - `a_rekey_whose_read_back_failed_is_taken_up_when_its_commit_lands`;
  - `a_rekey_whose_read_back_fails_at_its_notification_keeps_the_agent_until_it_holds`;
  - `a_report_that_finds_the_old_row_gone_keeps_a_rekey_not_known`;
  - `the_read_back_of_a_take_waits_for_a_take_still_in_flight`;
  - `a_batch_answered_after_a_newer_take_keeps_that_takes_count`;
  - `a_batch_names_its_instance_over_no_take_counted_since_its_own`;
  - `an_agent_disconnected_under_a_lost_lease_is_flushed_at_shutdown`;
  - `an_agent_taken_again_after_the_batch_read_its_row_is_read_again`;
  - `a_connect_whose_take_was_not_written_is_named_by_the_next_batch`;
  - `the_shutdown_flush_writes_an_agent_whose_take_was_not_written`;
  - `the_shutdown_flush_of_a_lost_take_keeps_a_take_counted_since`;
  - `the_shutdown_flush_writes_an_agent_created_here_whose_take_was_not_written`;
  - `a_report_whose_take_was_not_written_takes_no_agent_a_live_instance_holds`;
  - `a_record_an_older_flush_wrote_over_a_restarted_agent_heals_at_its_next_report`;
  - `a_record_a_stopping_holders_flush_wrote_over_a_restarted_agent_heals_at_its_next_report`;
  - `the_shutdown_flush_keeps_a_newer_carriers_record_after_a_record_created_again`;
  - `a_lost_take_under_an_old_lease_is_named_by_the_batch_under_the_new_one`;
  - `a_batch_never_names_its_instance_over_a_live_take_of_a_record_created_again`;
  - `a_batch_that_meets_a_change_of_lease_keeps_the_counts_it_was_answered`;
  - `an_instance_whose_take_is_overtaken_before_it_holds_the_agent_stops_carrying_it`;
  - `what_another_instance_commits_to_a_new_agent_while_its_report_runs_is_held`;
  - `a_new_agents_record_is_held_from_its_creation_but_not_carried_before_its_report_ends`;
  - `a_new_agents_report_the_register_refuses_leaves_no_record_held_or_stored`;
  - `a_rekey_a_read_again_finds_before_the_report_holds_it_keeps_the_agent`;
  - `a_restart_whose_send_failed_is_queued_again_on_postgres`;
  - `a_request_announced_by_another_instance_drops_a_kept_put_back_on_postgres`;
  - `a_rekey_on_the_same_instance_leaves_nothing_under_the_old_identity_on_postgres`;
  - `a_forgotten_agent_leaves_nothing_behind_on_postgres` (Q-2);
  - `a_kept_put_back_follows_a_rekey_the_agent_asks_for_on_postgres`;
  - `a_kept_put_back_follows_a_rekey_read_back_as_moved`;
  - `a_kept_put_back_tried_before_its_rekey_is_read_back_follows_it`;
  - `an_instance_on_postgres_loads_no_fleet_and_reads_again_only_what_it_holds`;
- in `crates/fleet-server-ha/src/fleet_tests/placement.rs`:
  - `a_fellow_agent_inherits_once_the_notice_of_its_client_agents_binding_arrives`;
  - `a_fellow_agent_behind_a_gateway_inherits_from_a_client_agent_arriving_on_another_instance`;
- in `crates/fleet-server-ha/src/fleet_tests/rollout.rs`:
  - `a_member_deleted_through_one_instance_is_refused_by_another_that_has_not_taken_it_up`;
  - `an_add_held_while_another_instance_deletes_the_member_leaves_no_deployment_naming_it`;
- in `crates/fleet-server/src/fleet/session.rs`:
  - `a_pushed_restart_goes_out_only_on_the_connection_that_carries_the_agent`;
  - `another_agents_report_is_answered_while_one_agents_write_waits`;
  - `a_restart_requested_while_a_delivery_clears_one_stays_queued`;
- in `crates/fleet-server-ha/src/fleet_tests/session.rs`:
  - `an_agent_bound_to_a_direct_host_and_arriving_over_a_gateway_is_placed_by_the_gateway`;
  - `a_report_that_rekeyed_its_agent_does_not_start_again`;
  - `a_report_holds_the_fleet_lock_across_no_call_to_the_database`;
  - `a_new_agent_forgotten_while_its_report_runs_is_created_anew`;
  - `a_restart_requested_between_a_deliverys_clear_and_its_end_is_sent_next`;
  - `a_restart_requested_between_a_deliverys_clear_and_its_end_is_sent_after_a_missed_notification`;
  - `a_restart_requested_through_one_instance_while_another_delivers_one_stays_until_sent`;
  - `a_label_set_while_a_report_reads_the_record_is_not_undone`;
  - `a_report_whose_agent_leaves_memory_meanwhile_starts_again`;
  - `a_report_whose_agent_leaves_memory_in_every_round_is_answered_unavailable`;
- in `crates/fleet-server-ha/src/fleet_tests/views.rs`:
  - `an_agents_view_and_a_rollout_to_it_read_its_host_and_not_the_fleet`;
- in `crates/fleet-server/src/instance.rs`:
  - `a_request_is_answered_503_once_the_leases_clock_has_passed_its_lapse`;
  - `each_line_names_the_instance_id_of_the_lease_held`;
  - `the_logged_id_follows_the_lease`;
- in `crates/fleet-server-ha/src/instance.rs`:
  - `a_presence_batch_written_late_is_logged_with_how_late`;
  - `a_presence_batch_written_in_time_logs_no_lateness`;
  - `a_plane_no_live_lease_serves_is_warned_of_once_until_one_serves_it`;
  - `what_is_heard_at_once_is_answered_by_one_read_of_what_it_concerns`;
  - `a_missed_or_unknown_notification_has_everything_read_again`;
  - `a_request_announced_with_a_missed_notification_drops_a_put_back_its_delivery_left`;
  - `a_read_that_fails_is_tried_again_until_one_holds`;
  - `many_notifications_of_one_agent_heard_during_a_read_are_handed_to_the_next_read_once` (Q-2);
  - `the_reader_waits_for_what_is_heard_and_ends_when_nothing_more_can_be`;
  - `what_is_heard_while_a_read_fails_is_answered_by_the_read_tried_again`;
- in `crates/fleet-server/src/os.rs`:
  - `the_leases_clock_is_the_one_that_counts_a_suspend`;
- in `crates/fleet-server/src/domain/packages.rs`:
  - `a_signature_on_bytes_another_instance_replaced_is_refused_and_signed_anew`;
- in `crates/fleet-server-ha/src/stores/postgres/agents.rs`:
  - `a_forget_answers_what_the_stored_assignment_named`;
  - `a_report_written_on_postgres_keeps_what_the_acts_wrote`;
  - `an_agent_is_read_in_one_snapshot_whatever_commits_while_it_waits`;
  - `a_creation_that_finds_the_agent_reads_it_in_one_snapshot`;
  - `two_releases_over_the_same_agents_in_opposite_orders_both_commit`;
  - `a_presence_batch_names_the_holder_and_forgetting_decides_from_it`;
  - `a_batch_read_before_another_instance_took_the_agent_does_not_undo_the_take`;
  - `a_disconnect_is_written_under_the_take_it_was_carried_by_whatever_the_clocks_say`;
  - `a_client_agent_arriving_over_a_gateway_is_announced_after_its_commit`;
  - `a_take_that_replaces_another_holder_is_announced_whatever_its_lease`;
  - `the_eleventh_change_of_holder_within_a_minute_is_a_likely_duplicate`;
  - `the_records_are_bounded_where_they_are_stored`;
  - `two_creations_at_once_with_one_place_left_create_one_record`;
  - `a_release_and_a_presence_batch_over_the_same_agents_at_once_both_commit`;
- in `crates/fleet-server-ha/src/stores/postgres/audit.rs`:
  - `a_close_committed_during_audit_verify_is_not_seen_by_it`;
  - `the_instance_that_takes_over_a_lapsed_lease_closes_its_chain`;
- in `crates/fleet-server-ha/src/stores/postgres/bootstrap.rs`:
  - `an_issuance_within_the_bound_holds_on_postgres`;
  - `two_issuers_at_the_bound_keep_one_certificate_between_them`;
- in `crates/fleet-server-ha/src/stores/postgres/configs.rs`:
  - `a_configuration_deleted_between_the_reads_of_load_is_held_whole_or_not_at_all`;
  - `a_configuration_committed_between_the_reads_of_load_is_read_whole_or_not_at_all`;
  - `the_configuration_port_contract_holds_on_postgres`;
  - `a_collection_on_postgres_keeps_what_a_stored_assignment_pins`;
  - `a_collection_keeps_a_stored_revision_a_rollout_pins_meanwhile`;
  - `a_deletion_waits_for_a_rollout_that_pins_the_configuration_and_is_refused`;
- in `crates/fleet-server-ha/src/stores/postgres/deployments.rs`:
  - `the_deployment_port_contract_holds_on_postgres`;
  - `a_deployment_committed_between_the_reads_of_load_is_read_whole_or_not_at_all`;
  - `the_members_move_out_of_the_deployments_columns`;
  - `two_packages_of_one_type_added_at_once_add_one`;
  - `a_deleted_member_leaves_every_deployment_in_the_transaction_that_deletes_it`;
  - `a_deletion_waits_for_a_rollout_through_the_deployment_and_is_refused`;
- in `crates/fleet-server-ha/src/stores/postgres/enrolment.rs`:
  - `the_enrolment_acts_hold_on_postgres`;
  - `two_takers_at_the_queues_bound_take_one_request_between_them`;
  - `an_enrolment_committed_between_the_reads_of_load_is_read_whole_or_not_at_all`;
  - `two_approvers_of_one_request_sign_it_once`;
  - `a_withdrawal_whose_commit_lost_its_answer_is_handed_on`;
  - `two_instances_approving_one_request_record_one_certificate`;
  - `a_take_does_not_land_in_a_window_closed_meanwhile`;
  - `a_decision_on_a_request_another_instance_holds_long_is_answered_deciding`;
  - `a_rejection_after_a_failed_approval_finds_the_request_waiting`;
- in `crates/fleet-server-ha/src/stores/postgres/lease.rs`:
  - `instances_that_share_the_database_each_hold_a_lease`;
  - `a_lease_records_its_planes_and_reads_the_planes_the_live_leases_serve`;
  - `an_instance_that_must_be_alone_is_alone`;
  - `a_lapsed_lease_is_taken_over_and_named`;
  - `a_take_names_a_lapsed_lease_as_a_takeover_or_as_its_own`;
- in `crates/fleet-server-ha/src/stores/postgres/ledger.rs`:
  - `the_register_write_decides_from_the_filesystem`;
  - `the_register_write_decides_from_postgres`;
  - `two_writers_at_the_registers_bound_write_one_entry_between_them`;
  - `a_stale_instance_cannot_register_the_renewal_of_a_revoked_certificate`;
  - `two_adders_at_the_bound_add_one_entry_between_them`;
  - `the_bindings_move_out_of_the_hosts_arrays`;
  - `two_binders_of_one_instance_uid_bind_it_once`;
  - `two_binders_of_one_host_bind_both_without_a_deadlock`;
  - `a_hosts_bound_of_agents_is_counted_in_the_database`;
  - `two_instances_binding_to_one_host_at_once_stop_at_the_bound`;
  - `a_binding_is_made_with_its_hosts_row`;
  - `a_stale_instance_cannot_bind_an_agent_another_host_holds`;
  - `a_binding_another_instance_changes_reaches_an_instance_that_follows`;
  - `a_binding_and_a_host_a_report_writes_are_announced_after_their_commit`;
  - `a_notice_after_its_commit_that_fails_is_sent_again_and_the_write_answers_as_made`;
  - `the_writes_that_narrow_trust_are_heard_although_every_notice_after_a_commit_is_lost`;
  - `a_renewal_another_instance_registers_is_revoked_with_its_root_on_an_instance_that_follows`;
  - `an_approval_survives_a_first_report_on_an_instance_that_never_heard_of_it`;
  - `a_gateway_mark_finds_a_host_another_instance_wrote`;
  - `a_gateway_mark_of_a_host_the_database_does_not_know_writes_nothing`;
  - `a_gateway_mark_made_while_its_host_is_forgotten_writes_no_row_back`;
  - `a_gateway_mark_made_while_its_last_register_entry_is_removed_makes_no_row`;
- in `crates/fleet-server-ha/src/stores/postgres/mod.rs`:
  - `an_instance_that_must_be_alone_lets_go_of_its_lock_as_it_is_dropped`;
  - `a_second_instance_that_must_be_alone_fails_startup_naming_it`;
  - `an_instance_refuses_its_start_while_a_live_lease_is_older_than_the_schema_it_leaves`;
  - `a_patch_release_serves_beside_a_lease_of_the_release_its_migrations_name`;
  - `a_lease_taken_while_a_newer_server_migrates_sees_its_schema_and_is_refused`;
  - `one_function_builds_the_read_only_snapshot`;
- in `crates/fleet-server-ha/src/stores/postgres/notify.rs`:
  - `a_committed_change_is_heard_by_every_other_instance`;
  - `every_kind_travels_under_its_name_and_reads_back`;
  - `a_notice_from_this_instance_is_passed_over_and_an_unreadable_one_is_unknown`;
  - `the_notifications_of_a_call_whose_answer_was_lost_are_handed_on_and_heard_once_more` (Q-2);
  - `the_notices_to_follow_a_commit_whose_answer_was_lost_are_read_again_and_not_awaited`;
  - `a_call_that_fails_after_its_commit_has_the_notice_to_follow_it_read_at_once`;
- in `crates/fleet-server-ha/src/stores/postgres/packages.rs`:
  - `a_package_committed_between_the_reads_of_load_is_read_whole_or_not_at_all`;
  - `a_deletion_waits_for_a_rollout_that_pins_the_package_and_is_refused`;
  - `a_sweep_keeps_a_blob_an_entry_stored_through_another_writer_names`;
- in `crates/fleet-server-ha/src/stores/postgres/schema.rs`:
  - `the_migrations_are_numbered_and_this_server_understands_them`;
- in `crates/fleet-server/src/trust/revocation.rs`:
  - `a_check_does_not_wait_for_a_reloads_read`;
  - `a_revocation_made_during_a_reload_holds`;
  - `a_lift_made_during_a_reload_holds`;
  - `a_binding_made_during_a_reload_holds`;
  - `a_valid_until_moved_during_a_reload_holds`;
  - `a_register_write_made_during_a_reload_holds`;
  - `a_release_made_during_a_reload_holds`;
  - `a_rekey_made_during_a_reload_holds`;
  - `a_gateway_mark_made_during_a_reload_holds`;
  - `a_reload_that_read_before_a_binding_was_written_does_not_undo_it`;
  - `a_reload_that_read_before_a_valid_until_was_written_does_not_move_it_back`;
  - `a_check_does_not_wait_for_a_binding_or_a_host_to_be_written`;
  - `a_reload_crossed_by_own_acts_ends_after_its_bounded_reads`;
  - `a_reload_never_swaps_an_older_read_over_a_newer_one`;
  - `a_reload_after_one_that_panicked_still_swaps`;
- in `crates/fleet-server-ha/src/stores/s3/wired.rs`:
  - `the_next_sweep_on_any_instance_deletes_a_released_leases_staging_object_once`;
  - `two_staging_cleanups_at_once_delete_a_released_leases_staging_object_once`;
- in `crates/fleet-server-ha/tests/g20.rs`:
  - `g20_a_killed_instance_s_agents_are_carried_by_the_others_within_the_bounds`;
  - `g20_a_frozen_instance_s_agents_are_carried_by_the_others_within_the_bounds`;
  - the topology of one Operator-plane instance:
    `g20_the_operator_plane_answers_within_2_s_while_a_killed_agent_plane_instance_s_agents_reconnect`;
  - `g20_three_instances_carry_the_presence_and_notifications_of_100_000_agents`;
- in `crates/fleet-server-ha/tests/instances.rs`:
  - `a_revocation_on_one_instance_ends_the_session_on_the_other`;
  - `an_instance_without_a_lease_closes_its_listeners_until_it_holds_a_new_one`;
  - `an_instance_of_one_plane_opens_closes_and_drains_that_plane_alone`;
  - `a_revocation_through_the_operator_plane_instance_ends_the_session_on_the_agent_plane_one`;
  - `a_new_lease_whose_take_removes_a_lapsed_one_runs_the_staging_cleanup`;
  - `an_instance_whose_clock_jumps_past_its_lapse_serves_nothing_until_it_holds_a_new_lease`;
  - `two_revocations_committed_at_once_on_two_instances_are_both_kept`;
  - `an_instance_with_an_older_floor_in_memory_cannot_lower_the_stored_one`;
  - `two_revisions_rolled_out_at_once_on_two_instances_are_both_kept`;
  - `two_entries_added_at_once_on_two_instances_are_both_kept`;
  - `two_members_added_at_once_on_two_instances_are_both_kept`;
  - `a_revocation_committed_while_the_listening_connection_was_cut_ends_its_session_once_back`;
  - `an_assignment_committed_while_the_listening_connection_was_cut_is_held_once_back`;
  - `a_restart_requested_while_the_listening_connection_was_cut_is_sent_once_back`;
  - `labels_set_while_the_listening_connection_was_cut_are_held_once_back`;
  - `a_client_agents_labels_set_while_the_listening_connection_was_cut_are_inherited_once_back`;
  - `an_agent_taken_while_the_listening_connection_was_cut_is_released_once_back`;
  - `a_notification_of_an_unknown_kind_has_everything_read_again`;
  - `an_etag_one_instance_answered_is_answered_304_by_another`;
  - `a_floor_set_on_one_instance_is_served_by_the_other`;
  - `an_enrolment_approved_on_one_instance_is_handed_out_by_the_other`;
  - `a_decision_asked_through_one_instance_while_another_decides_is_answered_409`;
  - `the_bound_of_the_enrolment_queue_counts_the_requests_of_every_instance`;
  - `an_instance_reads_nothing_again_for_its_own_notifications`;
  - `a_rollout_on_one_instance_is_offered_by_the_instance_that_carries_the_agent`;
  - `a_package_published_on_one_instance_is_listed_by_the_other`;
  - `a_member_deleted_through_one_instance_leaves_the_deployments_the_other_holds`;
  - `a_revocation_whose_notification_is_missed_is_caught_at_the_next_renewal`;
  - `a_binding_whose_notice_after_its_commit_is_lost_is_taken_up_at_the_next_renewal`;
  - `a_renewal_whose_notification_is_missed_is_refused_once_its_predecessor_is_revoked`;
  - `a_running_instance_closes_the_chain_of_one_killed_at_its_renewal`;
  - `labels_set_through_one_instance_stay_and_reach_the_instance_that_carries_the_agent`;
  - `a_restart_requested_through_one_instance_stays_until_the_carrying_instance_sends_it`;
  - `the_ceiling_on_agent_records_holds_across_instances`;
  - `many_creations_at_once_on_many_instances_never_pass_the_ceiling`;
  - `an_agent_forgotten_through_one_instance_has_its_session_ended_by_the_one_that_carries_it`;
  - `a_disconnect_is_written_after_an_instance_whose_clock_runs_ahead_held_the_agent`;
  - `a_batch_that_names_its_instance_anew_counts_as_a_take`;
  - `an_instance_displaced_by_a_take_that_commits_later_takes_the_agent_back_at_its_next_report`;
  - `an_agent_whose_connection_moves_is_held_by_the_new_instance_and_no_longer_by_the_old`;
  - `of_two_instances_that_take_one_agent_at_once_only_the_one_the_row_names_carries_it`;
  - `an_agent_whose_holder_changes_eleven_times_in_a_minute_is_logged_once_as_a_likely_duplicate`;
  - `a_peer_whose_first_reports_wait_keeps_its_agents_identities_on_its_new_connection`;
  - `a_duplicate_on_live_connections_of_different_peers_is_rekeyed`, whose case "two
    certificates without a host" presents two certificates that name no host;
  - `an_agent_on_a_new_connection_of_its_certificate_without_a_host_is_carried_by_it`;
  - `a_gateway_keeps_its_agents_on_one_instance_and_moves_those_of_a_stopped_one_once`;
  - `a_gateway_whose_instance_stopped_serves_the_list_and_the_floors_the_other_holds`;
  - `a_configuration_pinned_through_one_instance_is_not_deleted_through_another`;
  - `a_package_pinned_through_one_instance_is_not_changed_through_another`;
  - `a_deployment_released_through_on_one_instance_is_not_deleted_through_another`;
  - `a_package_released_away_through_one_instance_is_deleted_through_another`;
  - `an_agent_carried_by_one_instance_is_read_through_another_that_holds_none_of_it`;
  - `an_agent_inherits_the_labels_of_its_client_agent_that_another_instance_carries`;
  - `an_agents_view_names_its_holder_and_the_list_filters_by_it`;
  - `an_agent_behind_a_gateway_inherits_the_labels_of_its_client_agent_another_instance_carries`;
  - `this_release_starts_beside_a_live_lease_of_0_8_0_and_migrates_once`;
  - `two_versions_serve_side_by_side_and_the_newer_migrates_once`;
  - `an_instance_whose_lease_lapsed_while_a_newer_server_migrated_stops_at_its_new_lease`;
- in `crates/fleet-server/tests/mutual_tls.rs`:
  - `a_handshake_completes_and_a_report_is_answered_while_another_reports_store_call_waits`;
  - `a_ping_is_answered_on_a_connection_whose_report_waits_for_its_store_call`;
- in `crates/fleet-server-ha/tests/stateless_instance.rs`:
  - `a_server_on_postgresql_and_s3_serves_from_a_directory_it_cannot_write`;
  - `a_bucket_that_fails_startup_leaves_no_lease_behind`;
  - `an_instance_whose_lease_lapsed_on_a_newer_schema_exits_naming_both_versions`;
  - `an_instance_of_one_plane_serves_that_plane_alone_and_runs_every_other_task`;
- in `crates/fleet-server/tests/ws_transport.rs`:
  - `a_message_is_not_answered_while_the_lease_is_lapsed_by_its_clock`;
  - `nothing_is_pushed_while_the_lease_is_lapsed_by_its_clock`;
- in `crates/hivevm-transport/src/client/ws.rs`:
  - `a_connection_from_a_named_address_reaches_the_server_from_it`;
- in `crates/hivevm-opamp-connect/src/client/ws.rs`:
  - `a_lost_connection_logs_the_delay_it_drew_and_waits_it`;
  - `a_reconnect_on_verified_settings_waits_for_the_servers_close`;
  - `a_reconnect_waits_no_longer_than_the_bound_for_a_silent_server`;
- in `crates/hivevm-opamp-connect/tests/server_endpoint.rs`:
  - `a_plain_http_reply_past_the_limit_is_reported_unsent`.

**Not mechanically decidable:** the operator's side of clauses 14, 15 and 17: the balancer's
affinity and its preservation of the peer's address, the database's synchronous replication and
its failover. The Server cannot see them. The manual states each as an operating requirement, and
the load test above runs with a balancer that preserves the address. Clause 16 is decided at each
instance's start and at each new lease, by the schema and by the releases the live leases record.
Clause 3 names the probe the documentation tells an operator to use, and review holds it. The
instance tests above hold that an instance listens on the port of each plane it opens and on no
other. Clause 22 says that the operator must not set `planes` before every instance of the fleet
runs a release that knows it. The Server cannot decide it. The manual states it, and review holds
it.

The status that ends a restart put back (clause 8):

- `a_status_of_a_put_back_restart_clears_it_on_files` in
  `crates/fleet-server/src/fleet/ownership.rs` and
  `a_status_of_a_put_back_restart_clears_it_on_postgres` in
  `crates/fleet-server-ha/src/fleet_tests/ownership.rs` decide which status ends it, what ends,
  and what else stays as it was: an Agent that reports no status is sent the restart again, and a
  refused clear is logged.
- The agent port contract, `the_agent_port_contract_holds_on_the_filesystem` and
  `the_agent_port_contract_holds_on_postgres` in
  `crates/fleet-server-ha/src/stores/postgres/agents.rs`, decides in both stores that a newer
  request stays.
