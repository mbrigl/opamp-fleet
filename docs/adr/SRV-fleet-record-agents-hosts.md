# SRV-fleet-record-agents-hosts: The fleet record of Agents and Hosts

- **Status:** 🟢 accepted
- **Date:** 2026-11-14
- **Deciders:** Markus Brigl
- **Applies to:** crates/fleet-server/src/fleet.rs, the construction and the stored reads in crates/fleet-server/src/fleet/placement.rs, crates/fleet-server/src/domain/agent_store.rs and its adapters, crates/fleet-server/src/domain/labels.rs, the host register in crates/fleet-server/src/trust/revocation.rs and its adapters, the /api/v1/agents and /api/v1/hosts routes of crates/fleet-server/src/operator_plane/api/agents.rs and crates/fleet-server/src/operator_plane/api/hosts.rs, stale_after_secs and [database] presence_interval_secs in server.toml, the Hosts and Agents tabs of the bundled UI in crates/fleet-server/static/index.html, and every document that tells an operator what a Host is, when it ends, or how labels and Selectors work

## Context

The Server holds one record per Agent. It holds what the Agent last reported; the hashes that keep
the Server from re-offering what already runs (`sequence_num`, remote-config, connection-settings,
and package statuses, G-3); and what an operator queued or decided for it. Several forces shape
that record.

**What survives a restart.** A fleet held only in memory starts empty after every restart. An Agent
that is not reporting at that moment vanishes: a laptop that is off, or a host under investigation
precisely because it went quiet. Every other Agent is demanded `ReportFullState` at once. The
Server's state therefore survives a restart, with only each Agent's status determined dynamically,
and the storage is replaceable
([SRV-state-stores-contract-pair](SRV-state-stores-contract-pair.md)). The record's access pattern
is narrow:

- loaded whole at startup, where one Server holds the fleet in memory;
- read from the store, one Agent or the list the Operator plane shows, where it does not;
- written and deleted one Agent at a time.

Its report-derived fields are prost-generated protobuf messages without serde. Write frequency is
the known scale trap: Elastic Fleet persists every check-in and documents the load as a problem.
Several Server instances may share one PostgreSQL database
([SRV-instances-share-one-database](SRV-instances-share-one-database.md)). Each then carries
only some Agents, and an act through one instance must survive the writes of another.

**What the Server knows about liveness.** `connected` is a fact about a connection, and behind a
Gateway it is the Gateway's. A plain-HTTP Agent has no socket to close. Silence means something
only from an Agent that promised to report periodically, which is what `ReportsHeartbeat` is.

**What "forget" can mean.** A client certificate is issued to a Host, never to an Agent
([SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md)). Nothing the Server
holds can stop one Agent from connecting again. A re-offered configuration is not free either: the
Collector plugin restarts its Managed Process when a configuration arrives, so dropping the gates of
a live Agent bounces its process.

**What a Host is.** The specification names the **Host**: what a client certificate the Server
issued identifies, one Client installation that connects directly, a Gateway included. Its id is
the SAN URI `urn:opamp-fleet:host:<id>` of its client certificate, and every renewal carries it on
([SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md)).

- Every Agent reaching the Server over that certificate belongs to it. The Agents behind a Gateway
  belong to the Gateway's Host, because the Server sees only the Gateway's certificate.
- A binding guards against one thing: another host taking over an Agent that a Host still speaks
  for.
- Once no certificate naming a host is valid, nobody can speak as that host again. Renewal needs a
  valid certificate, and a host that enrols again gets a new host id.
- The Server cannot always tell from its register alone whether a host still holds a valid
  certificate. A certificate an operator provisioned with a host id is valid without ever having
  been registered. What the Server does see is every certificate a host presents.
- Q-2 asks that what untrusted input makes the Server hold be bounded.

**Where rollout rings live.** A staged rollout wants an attribute an operator invents, such as
`rollout = "canary"`. On the host, moving between rings is a file edit plus a restart per host:
exactly the per-host wiring the project exists to remove. But reported attributes are
load-bearing. `os.type`, `host.arch`, and `service.name` decide which artifact fits a machine, and
anything that could rewrite them could hand a Windows binary to a Linux host. Reported attributes
are self-asserted, so they must never override what a certificate says either. The labels set on a
host's Client Agent hold for all its Agents, so labelling their Client Agent once places a
Gateway's downstream hosts. *Alternatives considered* lists the more elaborate models the human
rejected.

The decision serves G-2 (the Server knows the fleet's state), G-9 (targeting a subset), G-17 (the
Agent is identified), Q-1 and Q-2.

## Decision

We will hold the fleet record by these rules:

- the Server persists each Agent's record behind a storage port;
- connectedness is runtime-only, and staleness is derived on read;
- an operator may forget an Agent that has stopped reporting, without reaching its host;
- a Host stays for every client certificate's host id until no certificate naming it is valid;
- each Agent's effective description comes from its Host's subject values, its report, its own
  labels and its Client Agent's labels, in that order of precedence.

1. **One record per Agent, keyed by Instance UID.** It holds:
   - what the Agent last reported: `sequence_num`, capabilities, description, health, effective
     configuration, remote-config, connection-settings and package statuses, available components;
   - the transport of the last report, and `last_seen_ms`;
   - a queued restart (`restart_pending`), and the last command an operator gave the Agent with
     its identifier and where it stands;
   - the assignments rollout acts wrote
     ([SRV-deployments-and-pinned-rollouts](SRV-deployments-and-pinned-rollouts.md));
   - its labels, and the Host it last arrived over (clauses 16 and 21);
   - the runtime facts `connected` and the owning connection.

   `GET /api/v1/agents` returns the records as `AgentView`s.

2. **Records persist behind a port.** The trait `AgentStore: Send + Sync` is the only thing the
   fleet logic knows about persistence. Its surface is the access pattern:
   - `load()`: every record, once, at startup, for a Server that holds the fleet in memory.
   - `get(uid)`: one record, for an instance that holds only the Agents it carries.
   - `get_many(uids)`: the records of several Agents in one read.
     - It serves under the fleet lock where an instance reads again what another instance changed.
       The lock then waits for one round trip however many records changed.
     - It serves before that lock where a take-up reads the Agents a notice names.
   - `query(only)`: every stored record with its presence, or the records of the uids `only`
     names, in the order of their `instance_uid`. The Operator plane reads it where the fleet is
     not in memory.
   - `put(uid, &PersistedAgent)`: create one record, or replace the part of it a report decides.
     That part is clause 3's: what the Agent reported, the transport, `last_seen_ms` and the Host
     it arrived over. `put` leaves the labels, the assignments and `restart_pending` as they are.
     Setup and an import write through it; the fleet writes through `create_within` and
     `write_report`.
   - `create_within(uid, &PersistedAgent, max_records)`: create the record of an Agent first heard
     of, unless the store holds `max_records` already.
     - The count is taken where the records are stored, in the step that creates the record.
     - So the Agent-record ceiling `max_agents` holds for every instance.
       [SEC-tls13-transports-bounded §25](SEC-tls13-transports-bounded.md) counts
       it for the whole fleet.
     - A record stored already is answered as it is stored, and passes no bound.
   - `write_report(uid, &PersistedAgent)`: write the part of a stored record a report decides, as
     `put` does, and create none.
     - It answers whether there was a record.
     - On a shared store, none means the Agent was forgotten through another instance. The fleet
       then drops the Agent rather than create it again (clause 14).
   - `write_report_unless_held_elsewhere(uid, &PersistedAgent, holder, take)`: `write_report` at
     the graceful-shutdown flush.
     - On a shared store it writes a record only where one of two holds:
       - its stored holder is `holder`;
       - its stored holder is none, and its stored count of takes is still `take`.

       `take` is the count this instance was last answered.
     - So an Agent that moved to another instance keeps what that instance wrote of it, also once
       it disconnected there.
   - `write_presence(holder, presences)`: one batch of the presence of the Agents `holder`
     carries (clauses 3 and 4), in the order of their `instance_uid`. Each presence comes with the
     count of takes `holder` was last answered for it.
     - A connected Agent names `holder` only where the stored holder is `holder`, none, or an
       instance without a live lease. A batch therefore never undoes another instance's take.
     - Naming `holder` anew counts as a take, and the batch answers its count.
     - A disconnect is written only of a record whose stored holder is `holder` and whose stored
       count of takes is still the one it comes with. It therefore never undoes a take made since,
       by this instance or another.
   - `take(uid, holder, last_seen_ms)`: the take at a connecting report of
     [SRV-instances-share-one-database §8](SRV-instances-share-one-database.md).
     - It names `holder`, raises the record's count of takes by one, and answers that count.
     - It answers the holder it replaced, and whether this change of holder is the eleventh within
       a minute, counted on the database's clock.
     - It announces the take where it replaced another instance, whether or not that instance's
       lease is live.
     - The take that commits last holds the record.
   - `holders(uids)`: the stored holder of each. An instance that heard of a take reads it before
     it stops carrying the Agent.
   - `remove_if_silent(uid, silent_before_ms)`: forget one record of a shared store when its
     stored presence lets it go, read and removed in one step (clause 11).
   - `set_labels(uid, labels)` and `set_restart_pending(uid, pending)`: the acts that decide them.
     Each writes what it names alone.
     - The rollout operation of
       [SRV-state-stores-contract-pair §2](SRV-state-stores-contract-pair.md) writes the
       assignments.
     - The instance that delivers a restart clears `restart_pending` only while no later request
       set it again.
   - `queue_restart(uid, command)`: a restart request in one step. It makes `command` the last
     command, sets `restart_pending`, and announces the request; both are written or neither.
   - `clear_restart_of(uid, command_id)`: clears a queued restart only while the last command is
     the one of `command_id`
     ([SRV-instances-share-one-database §8](SRV-instances-share-one-database.md)).
   - `update_command(uid, command)`: writes where the last command stands. It writes only while
     the last command is the one of that identifier and has not ended, so its end is written and
     audited once.
   - `remove(uid)`: forget one record. Removing what is absent is not an error.
   - `rekey(old, new, &PersistedAgent)`: an identity reassignment, one operation, so an adapter
     with atomic rename or transactions can make it one step.

   The port speaks the **typed** record (`PersistedAgent`: scalars plus the prost message types),
   never an encoding.
   - On PostgreSQL each call writes the columns it names and no other. A write of the instance
     that carries an Agent therefore never undoes an act committed through another instance.
   - The filesystem adapter, whose one Server is its only writer, may write the whole file for
     each call.
   - `AppState` takes a `Box<dyn AgentStore>`. The binary wires the adapter. Another backend is a
     new adapter plus one wiring line.
   - Which reads a Server makes follows its store, by the one rule of
     [SRV-state-stores-contract-pair §3](SRV-state-stores-contract-pair.md). On the filesystem
     store it reads `load()` and the memory it fills. On PostgreSQL it reads `get` and `query`.

3. **What a report or an operator decided persists; so does where an Agent is connected.**
   - Persisted: `sequence_num`, `capabilities`, `description`, `health`, `effective_config`,
     `remote_config_status`, `connection_settings_status`, `package_statuses`,
     `available_components`, `transport` (informational), `last_seen_ms`, `restart_pending`, the
     assignments, the labels, and the Host the Agent last arrived over.
   - On PostgreSQL the Agent's presence is persisted beside them: `connected` and the id of the
     instance that holds its connection.
   - Not persisted: the owning connection, and on the filesystem `connected`.

4. **The write discipline lives above the port, so no backend can get it wrong.**
   - The fleet keeps a digest of each record's durable content as last written. It calls
     `write_report` only when that digest changed. `last_seen_ms` and `sequence_num` are outside
     the digest.
   - On the filesystem they ride along with whatever write happens. A heartbeat, which changes
     nothing else, therefore reaches no adapter. After a crash a record's last-seen dates from its
     last durable change.
   - On PostgreSQL each instance writes the presence of the Agents it carries in one batch every
     `[database] presence_interval_secs` (default 30, from 10 to 60). The presence is `connected`,
     `last_seen_ms` and the holding instance. A heartbeat therefore reaches the database at most
     once per interval and Agent.
   - A change of the holding instance and a disconnect are written in the next batch, except as
     [SRV-instances-share-one-database §8](SRV-instances-share-one-database.md) says.
   - On graceful shutdown every record and every presence is flushed, so an ordinary restart
     restores current values. On PostgreSQL the flush writes:
     - of the Agents this instance heard report, the records whose stored holder is this instance;
     - of the same Agents, the records with no stored holder whose stored count of takes is still
       the one this instance was last answered;
     - the presence, in a last batch.

     It writes no other record.
   - The count of takes decides whether a disconnect or a flush is written. Only the database
     raises it. Comparing `last_seen_ms`, which each instance writes by its own clock, never
     decides it.
   - A failed write is logged, never fatal. On PostgreSQL a presence batch that fails is retried
     with the next one.

5. **Stored records are secret-bearing, whatever the backend.** A reported effective configuration
   carries whatever the Managed Process runs, credentials included. Package statuses may carry
   download headers. The filesystem adapter answers with a directory readable by the Server's
   account alone. Any other adapter must answer with its own access control.

6. **`connected` says a connection carrying the Agent is open, nothing more.**
   - Every report sets it. Only the owning WebSocket closing, or the Agent's `agent_disconnect`,
     clears it.
   - Behind a Gateway it is the Gateway's connection. An Agent that stops polling plain HTTP
     without saying goodbye stays connected.
   - On PostgreSQL, an Agent whose presence names an instance without a live lease reads as
     disconnected, whatever its row says.
   - A restored record is disconnected with no owning connection until live evidence says
     otherwise.

7. **`stale` is derived on read, and only an Agent that promised a heartbeat can be stale.**
   - An Agent is stale when `now - last_seen_ms` exceeds its budget **and** it declares
     `ReportsHeartbeat`. An Agent that never promised to report periodically is never stale.
   - Nothing is stored and no timer runs.
   - `AgentView` carries `stale` beside `connected`, never in place of it. `connected: true,
     stale: true` is precisely the gatewayed Agent that stopped talking.

8. **The budget is three heartbeat intervals, and on PostgreSQL the presence interval besides.**
   - When the Server offers a heartbeat interval (`[connection_offer] heartbeat_interval_secs`,
     [SEC-connection-settings-never-plaintext](SEC-connection-settings-never-plaintext.md)), the
     budget is three times it.
   - Otherwise the budget is `stale_after_secs` in `server.toml`, default **90**, three times the
     Baseline's default heartbeat of 30 seconds. It is never zero.
   - On PostgreSQL the budget is that plus `presence_interval_secs`, since `last_seen_ms` in the
     database may be one interval old.

   One missed heartbeat is a lost packet. A view that flickers on every hiccup is one nobody
   trusts.

9. **Staleness changes nothing about how the Server treats an Agent.** A stale Agent keeps its
   configuration, its package state, and its identity. It is offered what it always would be, and
   its next report clears the flag. It is an observation, not a state transition.

10. **Forgetting drops what the Server knows and reaches no host.**
    - `DELETE /api/v1/agents/{instance_uid}` removes the record from the fleet and from the store.
      It releases the `instance_uid` from the Host it was bound to.
    - No process is stopped, no configuration withdrawn, no package removed, no credential revoked.
    - The word in the API description, the UI, and the manual is **forget**, never *delete*,
      *remove*, or *unenrol*.
    - An Agent still running comes back as a stranger. The Server demands `ReportFullState`, as for
      any unknown Agent. The row returns complete, re-offered its configuration, connection
      settings, and packages.
    - Its first report binds it again, to the host whose certificate carried that report.

11. **Only an Agent that is not reporting may be forgotten.**
    - The act succeeds when the record is **not connected**, or has been **silent for longer than
      the staleness budget**. It is refused otherwise.
    - Forgetting a live managed Agent restarts its Managed Process. An operator who wants that has
      `POST /api/v1/agents/{instance_uid}/restart`.
    - Silence here is the plain fact, **without** the `ReportsHeartbeat` gate of clause 7. With that
      gate, a polling Agent that declares no heartbeat would never be forgettable at all.

12. **The outcomes are `204`, `409`, `404`, `400`.**
    - `204` when the record is gone;
    - `409` when the Agent is still reporting, with the reason;
    - `404` when no such Agent is known, as the restart route answers;
    - `400` when the Instance UID does not parse.

13. **Nothing expires on its own.** There is no retention timer, no inactivity sweep, and no
    ephemeral marking: forgetting is one explicit act on one Agent. An automatic policy needs a
    duration, a scope, and an answer for the Agent that is merely on holiday. It is a decision of
    its own.

14. **The stored record follows the identity.**
    - Forgetting removes it (clause 10).
    - When the Server reassigns an identity (`RequestInstanceUid`, or the duplicate-UID rekey), the
      record moves through `rekey`.

    Forgetting that left a stored record behind would be a remembering under another name.

15. **A Host is created when its enrolment is approved, and ends when no certificate naming it is
    valid.**
    - The approval that mints a host id writes the Host. Its record holds:
      - the subject values of the client certificate it was issued: country, state, locality,
        organization, organizational unit, organization identifier. Which of them a certificate
        carries is
        [SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md)'s
        decision on carrying the bootstrap certificate's subject over; without it, none.
      - its Gateway mark;
      - the `instance_uid`s bound to it;
      - the time of the approval;
      - its **valid until**: the latest `not_after` of a certificate naming it that the Server
        issued or that it presented in a handshake. Every issuance and every admission moves it
        forward, never back.
    - A certificate an operator provisioned with a host id makes a Host at its first report.
    - A Host the approval failed to write is written with the next write of the host register. At
      the latest it is written at its first report, from the values its certificate carries. The
      approval is not refused for it: the certificate is signed and registered by then, and the
      values are in the certificate.
    - Once its valid until has passed, a Host that is not marked as a Gateway is removed. Every
      `instance_uid` bound to it is released.
    - A Gateway's Host stays until its mark is taken away, because its certificate may be one the
      operator provisioned and never presented.
    - A Host written before it had a valid until takes the latest `not_after` the register holds
      for it. When the register holds none, the Host stays until its next admission.

16. **What a certificate speaks for, and which Host an Agent belongs to.**
    - The host a member certificate names (`urn:opamp-fleet:host:<id>`) speaks for the
      `instance_uid`s bound to it in the host register.
    - A Host marked as a Gateway speaks for any Agent. The host register binds no `instance_uid` to
      it and lists none of the Agents a Gateway carries. A Gateway's certificate therefore may fetch
      what is offered to any Agent.
    - A certificate that names no host speaks for no Agent and fetches nothing.
    - A Client whose Server signs CSRs holds a host certificate after its first connection
      ([SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md)). An operator
      who provisions certificates by hand names the host with that SAN URI.
    - In addition, each Agent record names the Host it last arrived over. That is its own Host on a
      direct connection, and the Gateway's Host behind a Gateway. The record names it for the fleet
      view and for clause 19, and it grants nothing.
    - A Server without `[client_ca]` has no Hosts, and its Agent records name none. Such a Server
      logs one notice at startup: uploaded artifacts reach only hosts whose certificate names a host
      (`urn:opamp-fleet:host:<id>`).
    - A request that presents no certificate at all exists only behind `Admission::open`. That
      admission serves tests and loopback development, and no Server configuration serves it
      ([SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md)). Such a
      request is not tested for an offer, just as it is not tested at admission.

17. **`PUT /api/v1/agents/{instance_uid}/labels` sets an Agent's labels, whole.**
    - The body is `{"labels": {…}}`, string to string, replacing what was there. An empty map
      clears them.
    - An empty key or value is refused (`400`), an unknown Agent `404`. The answer is the Agent's
      view.
    - Whole-map replacement keeps the write idempotent and lets an operator see the resulting state
      in the request sent.
    - `AgentView` carries `labels`.

18. **Selectors match an effective description, the same for every Selector.** For each key the
    description takes the first source that has it:
    1. `fleet.host.country`, `fleet.host.state`, `fleet.host.locality`,
       `fleet.host.organization`, `fleet.host.site` (the organizational unit) and
       `fleet.host.organization_id`, from the subject values of the Host the Agent arrived over
       directly. An Agent behind a Gateway has no `fleet.host.*`: its own certificate is not seen.
    2. What the Agent reported: identifying attributes, then non-identifying ones.
    3. The Agent's own labels.
    4. The labels of its Client Agent (clause 19).

19. **An Agent inherits the labels of its Client Agent.**
    - The Client Agent is the Agent a Client presents for itself, recognised by the
      `supervisor.kind.*` attributes it alone reports
      ([CLT-plugins-act-through-the-core §24](CLT-plugins-act-through-the-core.md)).
    - Its labels hold for the other Agents of the same Client:
      - on a direct connection, the Agents bound to the same Host;
      - behind a Gateway, the Agents arriving over the same Gateway Host that report the same
        `host.id`. An Agent that reports no `host.id` is grouped by its `host.name`, apart from the
        groups keyed by `host.id`.
    - Where that grouping finds more than one Client Agent, nothing is inherited. The fleet view
      marks the Agents as ambiguous.
    - The grouping behind a Gateway rests on what Agents report. It places Agents for convenience
      inside the trust the Gateway already has. It never decides admission.

20. **`fleet.*` and `supervisor.*` are reserved, and a label never overrides a reported attribute
    or a Host value.**
    - A label whose key starts with `fleet.` is refused (`400`), naming the key.
    - A label whose key starts with `supervisor.` is refused (`400`) the same way, naming the key.
      That space is a Supervisor's own statement: the kinds its Client carries and the version of
      the Package it installed. See
      [CLT-client-measures §5](CLT-client-measures.md)
      and
      [CLT-client-measures §10](CLT-client-measures.md).
      A label there would let a Selector match an Agent as if it stated one.
    - A label the record already holds in either space is ignored:
      - it enters no effective description (clause 18), so no Selector and no package match reads
        it;
      - no Agent inherits it (clause 19);
      - the fleet row lists it in `ignored_labels`.

      The next label set put without it removes it.
    - A label whose key the Agent reports is refused (`409`), naming it. An Agent may later start
      reporting a key it was labelled with before. Then the reported value wins, and the fleet row
      lists the label in `shadowed_labels` rather than dropping it in silence.
    - A reported attribute whose key starts with `fleet.` is left out of the effective description
      and listed in `ignored_attributes` on the fleet row. An Agent therefore cannot claim another
      Host's subject values.

21. **Labels are part of the Agent's record and go with it.**
    - Labels are stored in the Agent's persisted record. There is no separate label store.
    - They follow a re-key as the record does (clause 14), and forgetting an Agent removes them.
    - They never travel to the Agent: no capability, no message and nothing the Client reports
      carries them.

22. **A label change moves what is proposed, never what is offered.** Setting labels changes which
    Configurations and Deployments are candidates for the Agent. Nothing reaches it until a rollout
    act ([SRV-deployments-and-pinned-rollouts](SRV-deployments-and-pinned-rollouts.md)).

23. **The bundled UI puts each remedy beside its diagnosis.**
    - A stale Agent shows a *Stale* pill beside its connection pill.
    - The UI offers the forget action on every row, not pre-filtered by the row's fields. The
      Server holds the one rule of clause 11, and the UI shows its `409` reason.
    - Labels appear as their own chips, a shadowed one marked. They are searched beside the
      reported attributes.

24. **The Hosts tab.** The bundled UI has a tab that lists the Hosts:
    - Each row shows the Host's display name, its subject values, and whether it is a Gateway. It
      shows the Host's valid certificates and their ends, and the number of its Agents.
    - The display name is the `host.name` its Client Agent reports when the Host has exactly one
      Client Agent, else the host id. A Gateway always shows its host id: its own Client Agent
      arrives over the same Host as the Client Agents behind it. The name is shown only and decides
      nothing.
    - The current Host's detail shows its Agents, grouped by their Client Agent with that Client's
      Supervisor Agents beneath it. For a Gateway this covers the Agents behind it, grouped as
      clause 19 groups them. The grouping is presentation only.
    - The Gateway mark and a revocation of the Host's certificates are acts on the row. Labels stay
      on the Agents tab, where the Client Agent's labels are marked as inherited by the others.
    - `GET /api/v1/hosts` lists each Host with its subject values and its Agents, beside what else
      it lists.

**Out of scope:**

- a configuration surface for choosing a storage backend, and where Agent records and Hosts are
  stored ([SRV-state-stores-contract-pair](SRV-state-stores-contract-pair.md));
- a retention policy for Agents nobody claims;
- acting on staleness (alerts, webhooks, filters);
- bulk labelling;
- the exact topology behind a Gateway;
- a Host for a machine the Server sees no certificate of;
- labels or editable fields on a Host itself;
- which subject values a certificate carries
  ([SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md));
- writing the host register incrementally instead of whole;
- a global bound on the number of Hosts, which approvals and provisioned certificates already
  limit.

## Alternatives considered

- **Keep the fleet in memory.** It loses the inventory exactly when a host cannot repeat it, and
  turns every restart into a fleet-wide `ReportFullState` stampede.
- **A concrete filesystem store, no port.** The simplest thing that persists, but the storage is to
  be replaceable, and retrofitting a port rewrites the call sites it protects. A few operations
  keep the abstraction cheap.
- **A generic key-value port (`uid → bytes`).** It decides the encoding above the port, so a
  database adapter degenerates into a blob table.
- **Persist every report, heartbeats included.** Write amplification with near-zero information,
  documented as a scale problem by Elastic Fleet.
- **One periodic snapshot file.** It rewrites the world on every change or waits for a timer, and a
  crash loses the tail.
- **Serde derives on the generated protobuf types.** They weld the stored format to prost's field
  names, and JSON of generated types drops unknown fields anyway.
- **Every record loaded at startup and answered from memory with any store, connectedness never
  persisted, and the port's writes whole records.** It holds while one Server is the store's only
  writer. Where several instances serve one fleet
  ([SRV-instances-share-one-database](SRV-instances-share-one-database.md)), an instance would
  answer from a copy another instance has changed and would not know which instance carries an
  Agent. A whole-record write would undo an act committed through another instance. Clauses 2, 3,
  4, 6 and 8 therefore read and write per call on PostgreSQL and persist an Agent's presence there.
- **Mark a stale Agent disconnected.** `connected` is a fact about a connection, which behind a
  Gateway is up. Overwriting it makes the field ambiguous.
- **The Gateway synthesises `agent_disconnect` for a vanished peer.** It asserts a goodbye that
  never happened.
- **Staleness for every Agent, heartbeat or not**, or **inferring the period from the Agent's
  rhythm.** It flags Agents that promised nothing, or guesses, and the first slow fleet-wide restart
  makes every Agent look late.
- **A background sweeper flipping a stored `stale` flag.** A task and a stored state that can
  disagree with the timestamp, for an event nobody consumes.
- **Hide the row instead of dropping the record** (Elastic's *inactive*). It frees nothing, and
  `stale` is already the visible signal such a model exists to produce.
- **Forget unconditionally** (Bindplane). It turns a tidy-up into an unannounced restart on a
  healthy host.
- **Gate forgetting on the `stale` flag.** `stale` is false by construction without a heartbeat,
  and `connected` never clears for a silent poller, so such an Agent would be unforgettable.
- **Keep the re-offer gates across a forget in a side table.** A record of the Agent under another
  name, which nothing ever removes.
- **Revoke on forget.** There is no per-Agent credential, and an Instance UID is not an
  authenticator. A deny-list of them would be theatre.
- **`POST …/forget` instead of `DELETE`.** The record is the resource the collection returns. The
  API description and the UI label answer the naming worry.
- **Keep a forgotten Agent's binding to its Host.** A Host with a bound Agent would never be
  removed, even long after its last certificate expired. The register would grow with every
  approval for the life of the installation, up to 256 bindings per host.
- **Judge a Host's validity by the register alone.** A Host with a provisioned certificate that the
  register never held would lose its bindings while its certificate is still valid, and another
  host could take over its Agents.
- **Release bindings only on forget.** Bindings of hosts that are gone for good would stay until an
  operator forgets every one of their Agents. It stands as the second rule, not the only one.
- **Expire bindings after a time without a report.** A host that is off for a while would lose its
  Agents to whoever reports them first while its certificate is still valid.
- **Keep every Host and binding.** The register grows for the life of the installation.
- **Hosts from the Agents' `host.*` attributes.** These work behind a Gateway and without
  certificates. But they are self-asserted, cloned machines share `host.id`, and they cannot carry
  values a Selector may trust.
- **A host proof: the Client adds its certificate and a signature over its `instance_uid` to each
  Agent's description**, after the renewal proof. It would identify hosts behind a Gateway with a
  Server-verifiable proof. The human rejected it as more than needed.
- **The Gateway adds the downstream host's id to what it forwards**, or **Gateway-set
  attributes.** This gives an exact, verified topology. But the Gateway would process instead of
  forward, which costs efficiency and the Gateway's simplicity
  ([CLT-modes-and-gateway-bounds](CLT-modes-and-gateway-bounds.md)). The human rejected it.
- **Virtual hosts behind a Gateway, keyed by Gateway and `host.id`.** They would give an
  approximate host list. Label inheritance covers the need without a second kind of Host, so the
  human dropped them.
- **`fleet.gateway.*`: the Gateway's subject values on the Agents behind it.** These would be
  verified, but they describe the path, not the host. The human rejected them.
- **Reported attributes win over Host values, as they win over labels.** This would let any Agent
  report `fleet.host.organization` and be selected by another customer's Deployment.
- **Labels that win over reported attributes** (Bindplane's bootstrapped labels). Here reported
  attributes choose the binary, so a mislabelling would become a mis-installation.
- **Labels in a store of their own, keyed by Instance UID, that outlive a forget.** A forgotten host
  would come back in its ring. But a second store can leave the labels of an Agent re-keyed on its
  own request under the old identity. Labels of a forgotten Agent could not be cleared through the
  API either, because the label route needs a known Agent. Inheritance from the Client Agent covers
  most placements.
- **Keep an Agent's labels in a store of their own, mirrored into its record.** Two places would
  hold one fact, while the record already carries the labels (clause 21).
- **A separate `labels_dir` setting.** A third path to know and back up, for data that belongs with
  the Agent's record.
- **Flat tags** (Elastic). A second matching rule beside the key/value Selector that exists.
- **Add/remove operations** (`tagsToAdd` / `tagsToRemove`). Better for bulk work, which deserves
  its own decision.
- **Send labels to the Client to report.** It makes an Agent report as observed what it was told,
  and puts a round trip between labelling a host and targeting it.
- **Key labels by `service.instance.name`.** It is not unique across hosts, so labelling one host
  would label its namesakes.
- **Reserve `fleet.` alone, and match every label the record holds.** A label in the `supervisor.`
  space would then be set like any other and matched where the Agent reports no such key. That
  space is a Supervisor's own statement
  ([CLT-client-measures §5](CLT-client-measures.md)
  and
  [CLT-client-measures §10](CLT-client-measures.md)).
  A label there would let a Selector or a package match take an Agent for one that states a kind
  or a version it never stated.

## Sources / Prior art

- [OpAMP specification](https://github.com/open-telemetry/opamp-spec/blob/main/specification.md):
  `ReportsHeartbeat` and its 30-second default; `ReportFullState` as the recovery for lost server
  state. It is silent on server-side record lifetime, and its "revoke access" is per-connection
  credentials, an operation this project cannot perform per Agent.
- [Elastic Fleet agent
  monitoring](https://www.elastic.co/docs/reference/fleet/monitor-elastic-agent)
  — a persisted inventory with *offline* derived from `last_checkin`; and
  [fleet-server#749](https://github.com/elastic/fleet-server/issues/749), the write load of
  persisting every check-in.
- [Elastic inactivity timeout](https://www.elastic.co/docs/reference/fleet/set-inactivity-timeout)
  and [unenrolment](https://www.elastic.co/docs/reference/fleet/unenroll-elastic-agent): the
  hide-then-revoke model, whose second stage rests on per-Agent credentials.
- [Bindplane ephemeral
  collectors](https://docs.bindplane.com/how-to-guides/collector-management/golden-images-and-ephemeral-collectors):
  a forgotten collector that returns "will just be treated as a new agent".
- [Bindplane Bolt
  Store](https://bindplane.com/docs/advanced-setup/backup-and-disaster-recovery/bolt-store) and
  [Postgres Store](https://docs.bindplane.com/how-to-guides/postgres/postgres-store): one store
  interface, interchangeable backends.
- [Bindplane agents API](https://docs.bindplane.com/cli-and-api/api/agents) and
  [progressive
  rollouts](https://docs.bindplane.com/feature-guides/deployment-and-management/progressive-rollouts):
  key/value labels, the opposite collision rule, and stage matching by "every label specified".
- [Elastic agent tags](https://www.elastic.co/docs/reference/fleet/filter-agent-list-by-tags) and
  the [bulk tag
  update](https://www.elastic.co/docs/api/doc/kibana/operation/operation-post-fleet-agents-bulk-update-agent-tags):
  flat tags, added and removed in bulk.
- [Hexagonal architecture](https://alistair.cockburn.us/hexagonal-architecture/) (Cockburn): the
  ports-and-adapters pattern behind clause 2 ([DEV-ports-and-adapters](DEV-ports-and-adapters.md)).
- [opamp-go](https://github.com/open-telemetry/opamp-go) example server: it keeps its agent map in
  memory and offers no persistence design to follow.
- On the host a certificate names, renewal, and that a Gateway hides its downstream certificates:
  [SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md);
  [CLT-plugins-act-through-the-core](CLT-plugins-act-through-the-core.md) on `supervisor.kind.*`;
  [CLT-client-measures](CLT-client-measures.md): `host.name`, `host.id`,
  `host.ip` and `host.mac` are reported attributes.
- The code: `check_report` and `prune` in `crates/fleet-server/src/trust/revocation.rs`, the host
  minted at approval in `crates/fleet-server/src/fleet/approval.rs`, and `forget_agent` in
  `crates/fleet-server/src/fleet/session.rs`.

## Consequences

- Positive: the fleet view survives a restart, including the Agents not reporting, shown honestly
  as disconnected. Restored gates mean a reconnecting Agent's compressed report is accepted and
  nothing that already runs is re-offered. A queued restart survives.
- Positive: storage is a deployment choice behind one trait shaped by the access pattern, and tests
  get an in-memory fake for free.
- Positive: the fleet view stops asserting what it does not know. Gatewayed, polling, and wedged
  Agents become visible by one rule, and a decommissioned host's row can be removed.
- Positive: a rollout ring is a Server-side decision, one API call instead of an edit and a restart
  on the host, at no protocol cost. Labelling a Client Agent once places all its Supervisors.
- Positive: an operator sees which Agents run on which Host and behind which Gateway, and acts on
  certificates and Gateway marks where the Host is shown. A Selector can target a customer or site
  by values the Server issued, which no Agent can forge.
- Positive: the host register shrinks with the fleet. A forgotten Agent can be reported by
  whichever host runs it now.
- Negative / trade-offs: a forgotten Agent that returns costs one re-apply, and for a managed Agent
  one restart of its Managed Process. A disconnected Agent is forgettable at once, so a flapping
  one can be forgotten between two connections.
- Negative / trade-offs: forgetting is not unenrolling. A still-configured Client reappears, and
  only the host can stop it. Forgetting an Agent that still runs lets the next host that reports
  its `instance_uid` bind it; the operator's act decides that, as it decides the forgetting.
- Negative / trade-offs: forgetting an Agent drops its labels. A host that comes back starts
  unlabelled unless its Client Agent is labelled.
- Negative / trade-offs: the store grows with every Agent ever seen and nothing prunes it. An Agent
  that declares no heartbeat is never stale. After a crash an idle-but-alive Agent can read as
  silent, and so forgettable, until its next report.
- Negative / trade-offs: targeting depends on Server-side state no Agent reports. An operator who
  wants to correct a badly reported attribute must do it on the host.
- Negative / trade-offs: Agents behind a Gateway carry no `fleet.host.*`. A Deployment reaches them
  by labels on their Client Agents. The grouping behind a Gateway is approximate: two Clients on one
  machine behind one Gateway are shown as ambiguous and inherit nothing.
- Follow-ups: a retention policy for Agents; bulk forgetting and bulk labelling; staged rollouts as
  a first-class object on top of labels; observability of the store's size; writing the host
  register incrementally.

## Enforcement

Every test below carries `Verifies: SRV-fleet-record-agents-hosts`. Two of them also carry
`Verifies: Q-2`; they bound the Agent records an untrusted report can create (clause 2):

- [`fleet/session.rs`](../../crates/fleet-server/src/fleet/session.rs)
  `a_new_agent_past_the_ceiling_is_refused`;
- [`postgres/agents.rs`](../../crates/fleet-server-ha/src/stores/postgres/agents.rs)
  `the_count_of_agents_follows_every_addition_and_removal_and_decides_the_ceiling`.

Staleness, the effective description and label inheritance (clauses 6 to 9, 18 and 19):

- [`fleet.rs`](../../crates/fleet-server/src/fleet.rs):
  `an_agent_that_stopped_reporting_is_stale_while_its_connection_is_up`,
  `an_agent_inside_its_budget_is_not_stale`, `an_agent_that_promised_no_heartbeat_never_goes_stale`,
  `an_offered_heartbeat_interval_sets_the_budget`,
  `a_direct_agent_matches_its_hosts_values_and_none_it_reports_itself`,
  `a_supervisor_agent_inherits_its_client_agents_labels_below_its_own`,
  `a_stored_label_in_the_supervisors_space_matches_nothing`,
  `behind_a_gateway_agents_sharing_a_host_id_inherit_unless_ambiguous`,
  `a_client_agent_rekeyed_without_a_description_keeps_its_group_inheriting`.
- [`fleet/placement.rs`](../../crates/fleet-server/src/fleet/placement.rs):
  `a_group_is_placed_by_its_one_client_agent_and_by_no_other`,
  `the_agents_of_one_host_are_placed_by_their_group`.
- [`fleet_tests/placement.rs`](../../crates/fleet-server-ha/src/fleet_tests/placement.rs):
  `a_fellow_agent_inherits_once_the_notice_of_its_client_agents_binding_arrives`,
  `a_fellow_agent_behind_a_gateway_inherits_from_a_client_agent_arriving_on_another_instance`.
- [`labels.rs`](../../crates/fleet-server/src/domain/labels.rs):
  `a_label_is_matched_like_a_reported_attribute`, `a_label_never_overrides_what_the_agent_reports`,
  `an_agent_that_reported_nothing_can_still_be_labelled`,
  `empty_keys_and_values_and_fleet_keys_are_refused`,
  `a_stored_label_in_the_supervisors_space_is_ignored`,
  `the_effective_description_takes_each_key_from_the_first_source_that_has_it`.

The record, its port, forgetting and re-keying (clauses 1 to 5, 10 to 14 and 21):

- [`fleet/session.rs`](../../crates/fleet-server/src/fleet/session.rs):
  `a_disconnected_agent_is_forgotten`, `an_agent_that_is_still_reporting_is_refused`,
  `a_connected_agent_that_went_quiet_is_forgotten`,
  `a_silent_agent_is_forgotten_although_it_can_never_be_stale`,
  `forgetting_an_agent_that_was_never_known_says_so`,
  `the_fleet_is_restored_disconnected_after_a_restart`,
  `a_restored_agent_is_not_demanded_a_full_report`, `a_heartbeat_writes_nothing`,
  `forgetting_an_agent_removes_its_stored_record`, `a_rekeyed_agent_moves_its_stored_record`,
  `forgetting_an_agent_releases_its_binding`,
  `forgetting_an_agent_removes_its_labels_and_a_rekey_keeps_them`,
  `a_report_refused_at_the_ceiling_binds_nothing`.
- [`fleet_tests/session.rs`](../../crates/fleet-server-ha/src/fleet_tests/session.rs):
  `an_agent_bound_to_a_direct_host_and_arriving_over_a_gateway_is_placed_by_the_gateway`,
  `a_record_that_does_not_decode_can_be_forgotten`,
  `a_rekey_whose_move_fails_keeps_the_agent_under_its_identity`,
  `a_report_that_rekeyed_its_agent_does_not_start_again`,
  `a_report_holds_the_fleet_lock_across_no_call_to_the_database`,
  `a_new_agent_forgotten_while_its_report_runs_is_created_anew`,
  `a_report_whose_agent_leaves_memory_meanwhile_starts_again`.
- [`fleet/rollout.rs`](../../crates/fleet-server/src/fleet/rollout.rs):
  `a_queued_restart_survives_a_restart`, `a_restart_is_sent_only_while_the_store_holds_it_queued`.
- [`agent_store.rs`](../../crates/fleet-server/src/domain/agent_store.rs):
  `a_heartbeat_does_not_change_the_durable_digest`.
- [`fs/agents.rs`](../../crates/fleet-server/src/stores/fs/agents.rs):
  `a_record_survives_the_round_trip`, `remove_deletes_and_tolerates_absence`,
  `rekey_moves_the_record`, `a_corrupt_record_fails_the_load_by_name`,
  `labels_and_host_live_in_the_record_and_an_older_envelope_is_refused`.
- [`postgres/agents.rs`](../../crates/fleet-server-ha/src/stores/postgres/agents.rs):
  `the_query_reads_the_stored_presence_and_opening_reads_the_assignments_alone`,
  `a_label_change_committed_during_a_rekey_moves_with_the_row`,
  `a_rekey_on_postgres_moves_every_column`, `a_release_on_postgres_writes_the_assignment_alone`,
  `an_agent_is_read_in_one_snapshot_whatever_commits_while_it_waits`,
  `a_creation_that_finds_the_agent_reads_it_in_one_snapshot`.
- [`tests/rest_api.rs`](../../crates/fleet-server/tests/rest_api.rs):
  `forgetting_an_agent_that_is_still_reporting_is_refused`,
  `a_silent_agent_is_forgotten_and_returns_as_a_stranger`,
  `forgetting_what_is_not_there_is_reported`, `a_label_moves_an_agent_into_a_rollout_ring`,
  `a_label_may_not_restate_what_the_agent_reports`, `a_label_in_the_fleet_space_is_refused`,
  `a_label_in_the_supervisors_space_is_refused`, `forgetting_an_agent_removes_its_labels`,
  `the_ui_lists_hosts_and_marks_inherited_labels`,
  `a_nul_is_refused_in_a_list_parameter_a_cursor_and_a_label`.
- [`tests/ws_transport.rs`](../../crates/fleet-server/tests/ws_transport.rs):
  `forgetting_an_agent_ends_its_session`,
  `a_shutdown_closes_the_websocket_sessions_before_serve_returns`;
  [`tests/shutdown_signal.rs`](../../crates/fleet-server/tests/shutdown_signal.rs):
  `sigterm_shuts_the_server_down_gracefully`.
- [`tests/packages.rs`](../../crates/fleet-server/tests/packages.rs):
  `a_label_aims_a_set_at_part_of_the_fleet`.

Presence, takes and the shutdown flush on PostgreSQL (clauses 2 to 4, 6 and 8):

- [`fleet/ownership.rs`](../../crates/fleet-server/src/fleet/ownership.rs):
  `presence_is_written_in_batches_and_never_once_per_heartbeat`,
  `what_is_kept_of_an_agents_presence_follows_its_takes`,
  `the_first_presence_batch_writes_only_the_agents_carried`.
- [`fleet_tests/ownership.rs`](../../crates/fleet-server-ha/src/fleet_tests/ownership.rs):
  `what_was_written_of_an_agents_presence_leaves_with_it`,
  `the_shutdown_flush_keeps_a_newer_carriers_record_whose_take_was_not_written`,
  `a_record_an_older_flush_wrote_over_a_restarted_agent_heals_at_its_next_report`,
  `a_record_a_stopping_holders_flush_wrote_over_a_restarted_agent_heals_at_its_next_report`,
  `the_shutdown_flush_keeps_a_newer_carriers_record_after_a_record_created_again`,
  `a_batch_never_names_its_instance_over_a_live_take_of_a_record_created_again`,
  `a_rekey_a_read_again_finds_before_the_report_holds_it_keeps_the_agent`.
- [`instance.rs`](../../crates/fleet-server-ha/src/instance.rs):
  `stopping_the_presence_batches_waits_for_the_one_being_written`;
  [`config.rs`](../../crates/fleet-server/src/config.rs):
  `the_lease_keys_apply_to_postgresql_alone`.
- [`postgres/agents.rs`](../../crates/fleet-server-ha/src/stores/postgres/agents.rs):
  `a_presence_batch_names_the_holder_and_forgetting_decides_from_it`,
  `a_disconnect_is_written_under_the_take_it_was_carried_by_whatever_the_clocks_say`,
  `two_presence_batches_over_the_same_agents_in_opposite_orders_both_commit`,
  `presence_batches_in_pieces_over_the_same_agents_in_opposite_orders_both_commit`,
  `a_presence_batch_larger_than_a_piece_writes_every_agent`,
  `a_presence_batch_failing_in_a_later_piece_writes_nothing`,
  `a_release_and_a_presence_batch_over_the_same_agents_at_once_both_commit`.
- [`tests/instances.rs`](../../crates/fleet-server-ha/tests/instances.rs), across instances:
  `labels_set_while_the_listening_connection_was_cut_are_held_once_back`,
  `a_client_agents_labels_set_while_the_listening_connection_was_cut_are_inherited_once_back`,
  `labels_set_through_one_instance_stay_and_reach_the_instance_that_carries_the_agent`,
  `many_creations_at_once_on_many_instances_never_pass_the_ceiling`,
  `an_agent_forgotten_through_one_instance_has_its_session_ended_by_the_one_that_carries_it`,
  `an_agent_forgotten_through_one_instance_is_not_written_again_by_another`,
  `an_agent_rekeyed_at_its_request_keeps_its_stored_record`,
  `an_agent_rekeyed_through_one_instance_is_dropped_under_its_old_identity_by_another`,
  `a_rollout_counts_only_the_agents_it_released_to`,
  `the_shutdown_flush_writes_only_the_agents_this_instance_heard_from`,
  `the_shutdown_flush_leaves_an_agent_that_moved_to_another_instance_as_that_one_wrote_it`,
  `the_shutdown_flush_leaves_an_agent_that_moved_away_and_disconnected_as_last_written`,
  `a_disconnect_is_written_after_an_instance_whose_clock_runs_ahead_held_the_agent`,
  `a_batch_that_names_its_instance_anew_counts_as_a_take`,
  `the_goodbye_of_an_agent_forgotten_and_connected_again_is_written`,
  `the_goodbye_of_an_agent_forgotten_through_another_instance_is_written_where_it_connects_again`,
  `an_agent_just_connected_is_not_forgotten_through_another_instance`,
  `an_agent_carried_by_one_instance_is_read_through_another_that_holds_none_of_it`,
  `an_agent_inherits_the_labels_of_its_client_agent_that_another_instance_carries`,
  `a_stored_label_in_the_supervisors_space_matches_nothing_in_the_list`,
  `an_agent_behind_a_gateway_inherits_the_labels_of_its_client_agent_another_instance_carries`.

Hosts and the host register (clauses 15, 16 and 24):

- [`revocation.rs`](../../crates/fleet-server/src/trust/revocation.rs):
  `an_approval_writes_the_host_before_its_first_report`,
  `a_provisioned_certificate_makes_its_host_at_its_first_report`,
  `an_approval_whose_host_cannot_be_written_is_not_refused`,
  `a_host_whose_last_certificate_has_expired_ends_with_its_bindings`,
  `a_host_with_a_valid_presented_certificate_keeps_its_bindings`,
  `a_host_written_before_its_valid_until_takes_the_registers`,
  `a_hosts_valid_until_only_moves_forward`, `a_released_instance_uid_can_be_bound_by_another_host`.
- [`fs/revocation.rs`](../../crates/fleet-server/src/stores/fs/revocation.rs):
  `a_host_file_without_a_valid_until_still_loads`;
  [`ca.rs`](../../crates/fleet-server/src/trust/ca.rs):
  `a_certificates_subject_values_are_read_by_attribute`;
  [`fleet/views.rs`](../../crates/fleet-server/src/fleet/views.rs):
  `the_hosts_view_shows_an_agents_names_as_its_listed_record`.
- [`postgres/ledger.rs`](../../crates/fleet-server-ha/src/stores/postgres/ledger.rs):
  `a_gateway_mark_and_a_binding_at_once_leave_the_gateway_bound_none`,
  `an_approvals_host_is_written_with_its_register_entry_or_not_at_all`,
  `a_release_a_rekey_and_a_gateway_mark_hold_for_every_instance`,
  `a_stale_rekey_binds_nothing_another_instance_released`,
  `the_bindings_leave_a_gateways_array_behind`, `an_import_binds_nothing_to_a_gateways_host`,
  `a_stale_instance_does_not_write_a_gateways_mark_back`,
  `a_stale_instance_binds_nothing_to_a_gateways_host`.
- [`tests/mutual_tls.rs`](../../crates/fleet-server/tests/mutual_tls.rs):
  `an_approval_writes_the_host_before_its_first_report`,
  `the_hosts_list_carries_subject_values_and_the_agents_behind_a_gateway`.

The writes of clause 2 that leave the rest of a record:

- [`postgres/agents.rs`](../../crates/fleet-server-ha/src/stores/postgres/agents.rs)
  `a_report_written_on_postgres_keeps_what_the_acts_wrote` decides on PostgreSQL that `put` and
  `write_report` leave the labels, the assignment and a pending restart as they are stored.
  `put` writes a stored record through the same statement as `write_report`.
- [`postgres/agents.rs`](../../crates/fleet-server-ha/src/stores/postgres/agents.rs)
  `the_agent_port_contract_holds_on_the_filesystem` and
  `the_agent_port_contract_holds_on_postgres` decide on both stores that `set_labels` and
  `set_restart_pending` write what they name alone.
- [`fleet/session.rs`](../../crates/fleet-server/src/fleet/session.rs)
  `a_restart_requested_while_a_delivery_clears_one_stays_queued` decides on the filesystem store
  that a restart requested during another's delivery stays pending.
- [`fleet_tests/session.rs`](../../crates/fleet-server-ha/src/fleet_tests/session.rs)
  `a_restart_requested_between_a_deliverys_clear_and_its_end_is_sent_next` and
  `a_restart_requested_between_a_deliverys_clear_and_its_end_is_sent_after_a_missed_notification`
  decide that a request between a delivery's clear and its end is sent.
- [`tests/instances.rs`](../../crates/fleet-server-ha/tests/instances.rs)
  `a_restart_requested_through_one_instance_stays_until_the_carrying_instance_sends_it` decides
  across two instances on PostgreSQL that a request stays queued until the carrying instance
  sends it. It also decides that a request made after the send is queued again.
- [`fleet_tests/session.rs`](../../crates/fleet-server-ha/src/fleet_tests/session.rs)
  `a_restart_requested_through_one_instance_while_another_delivers_one_stays_until_sent` races a
  request through one instance against a delivery through another. It decides that the request is
  not lost, whether it comes before or after the delivery's clear.
