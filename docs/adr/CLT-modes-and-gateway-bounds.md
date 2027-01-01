# CLT-modes-and-gateway-bounds: Client modes, the Supervisor Endpoint, and a bounded Gateway that applies the Server's admission

- **Status:** 🟢 accepted
- **Date:** 2026-12-05
- **Deciders:** Markus Brigl
- **Applies to:** crates/fleet-agent/src/gateway/ (endpoint, downstream accept and its cap, upstream pool and its release, the hand-over of a Server message to a downstream peer in `registry.rs` and `pool.rs`, downstream admission, the buckets per downstream host, the enrolling peer, forwarding and routing, bindings in `policy.rs` and `cache.rs`, their store under `<state_dir>/gateway-packages/bindings`), the serving of a connection past the cap in crates/hivevm-transport/src/server/listen.rs, crates/fleet-agent/src/supervisor/endpoint.rs, the token threaded through `SupervisorContext` and `Runner` in crates/fleet-agent/src/supervisor/, the environment every Managed Process is started with, the `[gateway]`, `[gateway.tls]` and `[gateway.rate_limit]` sections of `supervisor.toml` and their parsing in crates/fleet-agent/src/config/mod.rs, the Gateway's refusal measure in crates/fleet-agent/src/observability/telemetry.rs, every place either end keeps per-Agent state, the renewal and enrolment CSR in crates/fleet-agent/src/connection/csr.rs and crates/fleet-agent/src/service/enrol.rs, the reading of a CSR and its renewal and bootstrap proofs in crates/fleet-protocol/ and crates/fleet-server/src/trust/ca.rs, the host and predecessor a CSR is issued to in crates/fleet-server/src/fleet/approval.rs, the requester an enrolment request is filed under in crates/fleet-server/src/trust/enrolment.rs and `crates/fleet-server/src/agent_plane/agent_cases.rs`, the admission throttle's buckets in `crates/fleet-server/src/agent_plane/agent_cases.rs` and crates/fleet-server/src/trust/agent_rate.rs, the revocation list a Gateway reads in `crates/fleet-protocol/src/revocation_list.rs`, the host derived for a certificate that names none in crates/fleet-protocol/src/host.rs, the `opampextension` configuration the documentation shows, and every document that lists the `[gateway]` keys or the Gateway's refusal reasons, or tells an operator what a Gateway passes on or keeps on disk, how it bounds what a host behind it sends, how an Agent behind one is bound to its host or renews its certificate, or how a host behind one enrols

## Context

The [specification](../SPECIFICATION.md) asks the Client to cover three shapes (G-14, G-15, G-16):

- it supervises local processes;
- it serves a Collector that speaks OpAMP itself;
- it acts as a Gateway that carries many other Clients upstream over a small Connection Pool.

The three are not peers.

**Supervising and serving an OpAMP-speaking Collector are inseparable.** The Collector's
`opampextension` is an OpAMP *client only*, so it needs something to connect to. The Supervisor
that owns the Collector is its natural counterpart: it holds the configuration to hand down and
the upstream connection to relay onto. An endpoint without a Supervisor has nothing to relay to.
A Supervisor without one cannot manage a Collector that carries the extension. Gatewaying for
other machines is independent: a host may supervise, gateway, or do both.

**The protocol provides for multiplexing.** The Baseline documents `ServerToAgent.instance_uid`:
*"When communication with multiple Agents is multiplexed into one WebSocket connection (for
example when a terminating proxy is used) the `instance_uid` field allows to distinguish which
Agent the ServerToAgent message is addressed to."* Over plain HTTP the same pooling follows from
each request carrying its own `instance_uid`. An end that keys Agent state on the connection
misroutes messages as soon as a Gateway sits in front of it.

**A Gateway terminates.** It terminates the downstream handshake and presents its own certificate
upstream. The Server never sees a downstream certificate and cannot refuse it. A certificate the
Server has revoked stays a member behind a Gateway until it expires, unless the Gateway refuses
it. The specification puts security before convenience (Strategy, *Security before convenience*).
G-17 admits an Agent only over a client certificate the fleet's client CA issued and that is not
revoked. Q-1 admits no Agent onto the Server or a Gateway without a client certificate.

**Behind a Gateway the handshake is the only proof of membership.** No per-Agent proof crosses a
terminating Gateway: the Server sees the Gateway's certificate, and the downstream one stays on
the downstream hop. A host an operator marked as a Gateway speaks for any Agent
([SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md)).
This ADR closes what follows from that:

- A CSR without a renewal proof renews the certificate its connection presented. Behind a Gateway
  that is the Gateway's certificate, whose host carries the Gateway mark. A member behind a
  Gateway could then obtain a certificate with the Gateway's powers: speak for any
  `instance_uid`, fetch every offered artifact, read every Gateway's revocation list. It could
  also fill the Gateway host's places and block its renewal.
- A member that reports under another host's `instance_uid` takes its route, unless routing
  consults the host the `instance_uid` is bound to. It then receives that Agent's configuration,
  which may carry secrets, and its certificate, and speaks in its name.
- A binding that lasts only until the Gateway restarts (an update, a reboot, a crash) lets
  whichever host reports an `instance_uid` first after that take over its Agent. The Server
  cannot see it. The same holds for a binding that gives way to another host's once the binding
  table is full. Trust on first use is only as good as the record of first use.
- A binding kept on disk and never given way to another host holds an `instance_uid` forever once
  its host stops reporting. It needs an end of its own: the host's ability to report, which ends
  with its certificate.
- A host that only a Gateway reaches must enrol through it (G-15). Enrolment rests on the
  bootstrap certificate of a direct connection's handshake, and a Gateway forwards no downstream
  certificate. A proof inside the CSR holds over any hop, because the Server checks it itself.
- Two PEM readers that may choose different blocks of one crafted input let a proof be checked
  against one request while the key of another is signed.

**A Gateway must not invent messages on an Agent's behalf.** The specification forbids resolving a
protocol gap with semantics of this project's own. When something fails on one side of a hop,
synthesising a message toward the other is the tempting fix, and it is exactly what is not
available. Nor is a connection an identity in either direction: upstream connection state says
nothing about whether a downstream Client is alive. The one answer a Gateway writes itself is the
Server's own answer to a throttled message (clause 30). It names no capabilities and speaks for
nobody.

**A pool that is a fixed cost is a pool nobody keeps small.** The prior art opens ten connections
at startup, and ten connections for a Gateway in front of three Agents are worse than three. A
place in the pool that outlives the Agent it was held for grows the pool's assignments for a peer
that polls under ever new `instance_uid`s.

**The Supervisor Endpoint is open to every local process unless it asks for a proof.** Every
Supervisor serves it on `127.0.0.1`, where a Collector's `opampextension` reports its description,
health and effective configuration. An endpoint that authenticates nothing lets any process on
the host report in the Collector's name. On a shared or multi-user host the fleet's view of that
Agent becomes forgeable from the inside. The Supervisor starts the process it supervises, so it
can hand that process a secret no other local process has. The environment of a child is
readable by the child and by root, not by other accounts. The `opampextension` sends configured
headers on its WebSocket, and a Collector configuration reads an environment variable with
`${env:…}`.

**Not every Managed Process connects to its Supervisor Endpoint.** A program that never connects
has no use for the token. Where that program runs what others send it, as an inventory agent's
task runs what its server sends, the token serves no connection and reaches whatever the program
starts.

**What a peer can grow is capped.** Q-2 asks that every parser of untrusted bytes enforce its
size limit before it allocates, and that every wait, connection count and queue a peer can grow be
capped. A Gateway reads certificates, reports and a revocation list from its peers and its Server.
It holds bindings, offers and places per host, which its downstream peers grow. Each of these is
bounded below, and a certificate the Gateway's list cannot judge is refused. Three more paths of a
Gateway need such a bound:

- **The number of downstream connections.** Clause 4 bounds the Agents one connection carries
  (`max_carried_agents`), not how many connections the Gateway holds.
  [SEC-tls13-transports-bounded §25](SEC-tls13-transports-bounded.md) caps the
  Server's planes and leaves a cap on the Gateway endpoint out of its scope. Every peer needs a
  certificate from the Gateway's client CA or bootstrap CA, so a stranger cannot open many. A
  misbehaving member host can: a crash loop of a downstream Client, or a script that opens
  connections and never closes them. Each holds a descriptor, a TLS session and its buffers. When
  the descriptors run out, the Gateway accepts nothing, and every host behind it loses the fleet.
- **The hand-over of a Server message.** The reader of an upstream connection decodes each
  message and hands it to the downstream peer it is for. That peer's queue holds 64 messages. A
  hand-over that waits for room stops the reader, and the upstream connection carries many
  Agents. One peer that reads slowly would stall the messages of every Agent on that connection.
- **The rate of one downstream host.** The Server counts what a Gateway forwards in two buckets
  (clause 26): one per Agent, keyed by the Gateway's host and the message's `instance_uid`, and
  the Gateway's aggregate, 500 messages a second with a burst of 10 000 by default. A message that
  finds either bucket empty is answered `Unavailable` with `RetryInfo`
  ([SEC-tls13-transports-bounded §44](SEC-tls13-transports-bounded.md)). Every
  host behind the Gateway shares the aggregate, and the Server cannot tell them apart. One host
  may speak for up to `max_carried_agents` `instance_uid`s (clause 15). Each of them has its own
  per-Agent bucket at the Server, so together they can drain the aggregate. Every other host
  behind that Gateway is then answered `Unavailable` until the aggregate refills. The same host
  can do the same with downloads, which the Server counts in the aggregate alone, and an enrolling
  peer with its one request. The Gateway knows each downstream host, since it binds every
  `instance_uid` to the host of the certificate that reported it (clause 15). It is therefore the
  one place that can hold a host behind it to a budget of its own before the host's messages reach
  the shared one. G-15 asks a Gateway to scale connections, not identities. The Gateway's table of
  buckets grows with the hosts behind it.

A connection past the downstream cap that is answered still costs something until it closes:

- a TLS handshake of up to 10 seconds, then a wait of up to 30 seconds for its first request;
- with no rate of new connections on the Gateway, nothing else bounds how many such connections
  are open at once.

ALPN does not keep HTTP/2 out of an answered connection. axum-server 0.9.2 serves a connection
with `serve_connection_with_upgrades` unless a version is set, and the auto builder of hyper-util
detects the HTTP/2 preface whatever ALPN chose. A peer that sends the preface therefore gets
HTTP/2, where `Connection: close` has no effect and the connection can stay open. This was read in
the library source, not reproduced.

A downstream peer whose connection ends reconnects with the backoff of
[SEC-tls13-transports-bounded §4](SEC-tls13-transports-bounded.md) and sends a
full status report. Neither end keys state on a connection (clause 3). So ending a connection
loses nothing the next one does not restore.

The human chose a default of 10 000 downstream connections, as the Server's Agent plane has, and
to disconnect a slow peer rather than drop its message. The human also chose a fixed budget for
the connections answered past the cap, held from accept, and HTTP/1.1 alone with one answer on
each.

## Decision

We will ship one Client binary with two independent modes, route by host-bound `instance_uid`,
and run the Gateway as a bounded hop applying the Server's admission and rate.

1. **Two modes, freely composable, neither implying the other.** Supervisor Mode (`[[supervisor]]`
   blocks) and Gateway Mode (`[gateway]`) run alone or together in one process. A mode is a
   composition of Ports, not a fork of the core. The supervision domain does not learn which mode
   it is in.

2. **Every Supervisor exposes a Supervisor Endpoint, unconditionally.**
   - It binds `127.0.0.1` on the block's `endpoint_port`
     ([CLT-plugins-act-through-the-core](CLT-plugins-act-through-the-core.md)) before the Managed
     Process starts, so a taken port fails startup.
   - It is WebSocket-only and declares `AcceptsStatus` and `AcceptsEffectiveConfig`.
   - It folds what the process reports into the owning Agent, whose `instance_uid` stays the
     Supervisor's.
   - For a Managed Process that speaks no OpAMP nothing ever connects, and that is the whole of
     the handling.

   The Supervisor Endpoint is not a mode. Clauses 38 to 41 decide its token.

3. **Neither end keys state on a connection.** The Server indexes Agents by `instance_uid` only.
   The Client maps Agents onto connections without assuming one-to-one. *n* Agents ride *m*
   connections (*n* ≥ *m* ≥ 1). The pool size is a deployment choice, not a consequence of the
   Agent count.

4. **`[gateway]` arms Gateway Mode.** Its keys:
   - `listen`: no default, required. A Gateway that binds nothing is a configuration error;
     loopback is the Supervisor Endpoint's job. A bind failure fails startup.
   - `upstream_connections`: default `10`. It is the pool's cap, not its size. The Client refuses
     `0` at load.
   - `max_carried_agents`: default `10000`. It is the most distinct Agents one downstream
     connection may carry. Past it the Gateway drops and logs a report for a *new* Agent; Agents
     already carried keep working. The Client refuses `0` at load.
   - `max_connections`: the cap on downstream connections of clause 32.
   - `[gateway.tls]`: no default, required, with `cert_file`, `key_file` and `client_ca_file` for
     the downstream hop. The Client refuses a Gateway without it, or without `client_ca_file`, at
     startup, on a loopback `listen` too. `cert_file_ml_dsa` and `key_file_ml_dsa`, both or
     neither, add the downstream ML-DSA chain and key
     ([SEC-post-quantum-hybrid §36](SEC-post-quantum-hybrid.md)).
   - `[gateway.rate_limit]`: the bucket per downstream host of clause 29.

   The Client's own `endpoint` must be `ws://` or `wss://` when `[gateway]` is present. A polling
   connection cannot carry what the Server sends unasked to the Agents behind the Gateway.

5. **The downstream endpoint serves both transports.**
   - A downstream Client picks its transport by the scheme of its endpoint
     ([SEC-tls13-transports-bounded](SEC-tls13-transports-bounded.md)).
   - The Gateway therefore serves a WebSocket upgrade and a plain-HTTP POST on `/v1/opamp`.
   - It enforces the Baseline's message size limit, protobuf media type and gzip rules per hop.
     It does so through the shared `hivevm_opamp::endpoint` helpers, which the
     `hivevm_opamp_connect::server` router applies
     ([DEV-shared-communication-libraries](DEV-shared-communication-libraries.md)).

6. **axum serves it, as an ordinary dependency of the Client crate behind no Cargo feature.**
   - The mode lives in `crates/fleet-agent/src/gateway/`, beside `supervisor/`: `mod.rs` the
     endpoint, `pool.rs` the upstream pool, `registry.rs` the downstream routes.
   - The HTTP engine under axum is linked through `reqwest` anyway; axum adds the routing layer.
   - TLS on the downstream hop uses the same `axum-server` rustls terminator as the Server.

7. **An Agent is assigned to the least-loaded live connection, and stays there while the Gateway
   carries it.**
   - Assignment is by `instance_uid`. It is sticky while that connection lives and the Gateway
     carries the Agent. That keeps an Agent's `sequence_num` stream and its `ReportFullState`
     exchanges on one upstream socket.
   - The Gateway carries an Agent while a downstream WebSocket that reported for it is open, or
     while its binding stands (clause 15). It carries an enrolling peer for its one exchange.
   - When the Gateway stops carrying an Agent, it releases the Agent's place and says nothing
     upstream on its behalf (clause 10). The Agent's next report is assigned anew, to the
     least-loaded live connection, which may be another one.
   - Any live upstream connection carries any downstream Agent. The pool is not divided by
     downstream peer, because nothing the Gateway sends upstream depends on which peer an Agent
     came through.

8. **The pool grows lazily to its cap, and never beyond.** The first Agent opens the first
   connection. A new connection opens only when every live connection already carries an Agent
   and the cap is not reached. Past the cap, Agents share. The Gateway does not re-balance
   existing Agents when it adds a connection.

9. **A dropped upstream connection re-homes its Agents and says nothing on their behalf.** The
   Gateway re-assigns an Agent whose connection is gone by clause 7, on its next report. That
   report is forwarded over the new connection. The Gateway sends no `agent_disconnect` for the
   Agent. The Server marks those Agents disconnected because their owning connection dropped, and
   their next report corrects that.

10. **A downstream Client that vanishes is reported by its absence, not by a message.** The Gateway
    forwards an `agent_disconnect` the Client sends like any other message. If the Client just goes
    away, the Gateway releases its routes and forwards nothing. Such an Agent stays connected in the
    fleet view with a `last_seen_ms` that stops advancing. It reads as stale once its staleness
    budget runs out, when it declared `ReportsHeartbeat`
    ([SRV-fleet-record-agents-hosts](SRV-fleet-record-agents-hosts.md)).

11. **The downstream handshake and the Server's revocation list are a downstream Agent's
    admission; the Gateway holds no policy of its own, and its own hop is its own.**
    - Mutual TLS is per hop and mandatory downstream. The handshake requires a client certificate
      that chains to `client_ca_file`, or to the bootstrap CA where `[gateway.tls]
      bootstrap_ca_file` names one (`ClientAuth::Required` in `hivevm-transport`). A peer without
      one never reaches OpAMP.
    - The downstream listener chooses its chain by the peer's `certificate_authorities`, and
      verifies an ML-DSA-65 client certificate as it verifies a classical one
      ([SEC-post-quantum-hybrid §38](SEC-post-quantum-hybrid.md),
      [SEC-post-quantum-hybrid §39](SEC-post-quantum-hybrid.md)). The Gateway holds no
      policy of its own for either.
    - `client_ca_file` must be the fleet's client CA, never a bootstrap CA. `bootstrap_ca_file`
      holds the public certificate of `[enrolment] bootstrap_ca_file` on the Server and no key. A
      CA that is in both fails startup, and the error names both keys. A peer whose certificate
      chains to the bootstrap CA alone is an **enrolling peer** (clause 24).
    - The Gateway admits a peer that passed the handshake unless its certificate is on the list
      of clause 14. That is the one admission refusal the Gateway makes beyond the handshake, and
      it is the Server's. The list holds the client CA's revocations. The Server refuses a
      revoked bootstrap certificate itself, because it checks every proof against its own list
      (clause 21).
    - Beyond admission the Gateway refuses three things:
      - a report for an `instance_uid` bound to another host, or one it cannot bind (clause 13);
      - from an enrolling peer, everything but what clause 24 allows;
      - an uploaded artifact from its package cache, except to a host whose Agent it relayed
        the Server's offer of that artifact to. It answers every other download request `404`
        (clause 15).

      What a host may receive is the Server's own bound, applied to what the Server sent through
      this Gateway. That bound is what a host's Agents inherit from it
      ([SRV-fleet-record-agents-hosts](SRV-fleet-record-agents-hosts.md)).
    - Four parts of these refusals are the Gateway's own
      ([PKG-signed-packages-and-delivery](PKG-signed-packages-and-delivery.md), the Gateway's
      package cache; clause 15):
      - it binds an `instance_uid` to the host of the first report for it;
      - it refuses a report under a binding that is another host's;
      - it answers `404` for an artifact too large for its cache or whose fetch failed;
      - it answers `503` while a fetch runs.
    - The bounds of clauses 27 to 37 refuse by rate and by load, never by who a peer is. They are
      no admission policy.
    - The client CA, the bootstrap CA and the list are the Server's. The Gateway thus applies the
      Server's admission policy and holds none of its own. Mutual TLS per hop is
      [SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md)'s. What a
      certificate proves is
      [SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md)'s.
    - Upstream the Gateway presents the Client's own identity, so every downstream Agent arrives
      as a member, under the Gateway's certificate. The Gateway forwards no `Authorization`. It
      ignores one a downstream peer sends, never refuses it, and sends nothing upstream in its
      place.
    - The downstream hop speaks TLS 1.3 only. The Gateway never forwards a downstream certificate
      and invents no header for it. There is no plaintext Gateway, on the loopback neither,
      because a Gateway admits Agents.

12. **The Gateway is its own Agent, and only its own.** The Client presents its own Agent upstream
    exactly as any Client does. It never presents itself as an Agent it carries.

13. **Routing is by `instance_uid`, for the host it is bound to.**
    - Every downstream report of a member first binds its `instance_uid` (clause 15). The Gateway
      forwards it upstream only when its `instance_uid` is bound to the host of the certificate
      that sent it. Only then does the connection or exchange that carried it become the Agent's
      route.
    - A report for an `instance_uid` bound to another host, or one the Gateway failed to bind, is
      not forwarded and creates no route:
      - over WebSocket the Gateway drops it;
      - over plain HTTP it answers `403`, with a message saying that the `instance_uid` is not
        this host's to report for.

      Either way the Gateway logs it as it logs every refusal
      ([PKG-signed-packages-and-delivery](PKG-signed-packages-and-delivery.md), the Gateway's log
      of what it refuses). It logs the first five per host and minute one by one, and counts the
      rest into one line.
    - A report of an enrolling peer binds nothing. The Gateway forwards it as clause 24 says. Its
      exchange is its route for its one reply, gone when the reply is sent or the exchange ends.
    - Upward a forwarded report goes out on its Agent's connection. Downward the Gateway looks up,
      per `instance_uid`, the downstream connection or pending plain-HTTP exchange that last
      carried the Agent. That is always one of the bound host's, or an enrolling peer's own
      exchange. The Gateway drops a `ServerToAgent` for an Agent it does not carry, with a log
      line, and never broadcasts it.

14. **The Gateway refuses what the Server revoked, and admits nobody while it cannot know.**
    - **Fetch.** The Gateway fetches the revoked certificates of the fleet's client CA from its
      Server, on the Server's revocation route for Gateways
      ([SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md)). It fetches
      over its own upstream origin, with its own certificate and no `Authorization`, every
      `REVOCATION_REFRESH` (30 s), conditionally on the list it holds. It keeps the list in memory
      only.
    - **Refusal.** The Gateway answers `401` to a downstream peer whose certificate is on the list,
      on both transports. It answers after the handshake and before anything is forwarded. It
      closes an open downstream WebSocket session whose certificate the list newly names with
      `1008` and the reason `revoked`, as the Server closes its own. It does not forward a report
      arriving on a session the list no longer admits.
    - **Start.** The Gateway starts serving once its first fetch has answered or failed. It
      starts at most `REVOCATION_FIRST_WAIT` (5 s) after it started, so its first peers are not
      refused for want of a list.
    - **Stale list.** While the Gateway holds no list fetched within `REVOCATION_MAX_AGE`
      (300 s), it answers every downstream request `503`. It also closes every downstream session
      with `1008` and the reason `revocation list stale`. That holds from the start until a first
      fetch succeeds, and whenever its Server has not answered for that long.
    - The three values are named constants. A Gateway the Server refuses the list to holds no
      list, and admits nobody.

15. **Downstream, a host receives only what the Gateway relayed to its own Agents.**
    The Gateway serves `GET /api/v1/packages/{agent_type}/{version}/file` on its downstream
    listener. The route sits behind the handshake and the revocation verdict of its `/v1/opamp`
    (clauses 14, 11). It requires a certificate from `client_ca_file`, answers `401` to a revoked
    one, and answers every request `503` while it holds no current list.
    - **Binding.** The Gateway binds an `instance_uid` to the host of the certificate of the first
      downstream connection that reports for it. The Server binds an `instance_uid` to the host
      that first reports it in the same way
      ([SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md)).
      It keeps the binding across its restarts (clause 16) until the binding ends (clause 17).
      - The host is the one the certificate names (`urn:opamp-fleet:host:<id>`).
      - A certificate that names none is a host of its own. The Gateway computes that host as
        the Server derives it from the certificate's issuer and serial when it first renews it
        ([SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md)).
        So it neither shares a binding with another certificate nor takes one over, and the
        certificate its renewal brings names the same host.
      - The derived host binds for routing only. The Gateway records and serves offers and
        downloads only for a host a certificate names (*Offers*, *Requests*).
      - A host holds at most `max_carried_agents` bindings, the number clause 4 bounds a
        connection by.
      - Past that, the host's report for a new `instance_uid` takes the place of one of its own
        bindings. That binding is its least recently reported one whose `instance_uid` has
        neither a downstream route nor a current offer. A host whose Agents come and go is thus
        never shut out by its own past. When the host has no such binding, the report binds
        nothing, and the Gateway logs that.
      - The Gateway holds at most 1 000 000 bindings in all. Past that, a new binding takes the
        place of the reporting host's own binding as above, and never another host's. When the
        reporting host has none to give, the report binds nothing, and the Gateway logs that.
      - Each report refreshes when its binding was last reported. What a report that binds
        nothing does is clause 13's.
    - **Offers.** The Gateway records an offer relayed to an `instance_uid` only over a downstream
      connection of the bound host. That connection presents a certificate of the host the
      `instance_uid` is bound to. The Gateway does not record any other offer, and logs that.
      - An Agent's current offer is the files of the last recorded `packages_available` relayed to
        it ([PKG-signed-packages-and-delivery](PKG-signed-packages-and-delivery.md), what an offer
        is). A later one replaces it. One that names no Server-hosted file removes it. A message
        without `packages_available` leaves it standing, and a downstream disconnect does not end
        it.
      - The offers held are bounded by the offers the Server makes through the Gateway.
      - The Gateway keeps the offers in memory only, indexed by host; a restart ends them.
    - **Requests.** The Gateway serves a request only when it holds the artifact and a current
      offer of it. The offer must be to an `instance_uid` bound to the host the request's
      certificate names. It must name the same path and query, byte for byte.
      - A certificate that names no host receives nothing.
      - While an offered artifact is being fetched, or waits for a fetch slot, the Gateway answers
        the request `503` with `Retry-After: 30` instead of waiting. A Client's read timeout thus
        does not run out while the Gateway fetches.
      - On a request, the Gateway fetches an offered artifact that is neither held nor being
        fetched. It does so at most once per relayed offer of it, and the next relayed offer
        re-arms it. It answers that request `503` with `Retry-After: 30`.
      - After a failed fetch the Gateway does not fetch the artifact again until its package cache
        says so ([PKG-signed-packages-and-delivery](PKG-signed-packages-and-delivery.md)).
    - **Everything else** is answered `404`, with the same status, headers and body in each case:
      - no such offer was recorded;
      - it was recorded for another host;
      - the artifact's fetch or its verification failed;
      - it is too large for the cache;
      - the request names nothing the route knows.

    The bound on what a host receives is the Server's
    ([SRV-fleet-record-agents-hosts](SRV-fleet-record-agents-hosts.md)), applied to what the Server
    sent through the Gateway. The binding, the `404` for an artifact too large or not fetched, and
    the `503` while a fetch runs are the Gateway's own. Together they are the download refusal of
    clause 11.

16. **The bindings are kept in `<state_dir>/gateway-packages/bindings`, written before they are
    relied on.**
    The file lies in the Gateway's own directory, whose name no Supervisor may take. The package
    cache holds nothing under that name.
    - **What is kept.**
      - Each binding's `instance_uid` and host.
      - Per host, the end of its certificate: the latest `notAfter` among the valid certificates
        it has reported under.
      - With that end, the certificate's issuer and serial, as the revocation list names a
        certificate. The issuer is the SHA-256 of its DER name. The serial is lowercase hex
        without leading zeros.
      - When a binding was last reported. The Gateway writes this in batches, at most once a
        minute and at shutdown. A restart may lose the order of the last minute's reports, never
        a binding.
    - **What a binding relies on is durable before its report is forwarded.**
      - The Gateway appends a new binding to the store and syncs it before it forwards the report.
        It does the same for a host's certificate end where the report moves it forward.
      - Both happen before that report's connection or exchange becomes the Agent's route
        (clause 13).
      - A binding that cannot be written is not made. The report binds nothing and is treated as
        clause 13 treats such a report. The Gateway logs the failure.
      - The Gateway appends as a removal a binding given up for another of the same host's, and a
        binding that ends (clause 17). A removal lost to a crash only brings back a binding that
        its own host can give up again.
    - **The store is a journal, compacted and bounded.**
      - It begins with a line naming its format and version, and holds one entry per line, of at
        most 512 bytes.
      - The Gateway appends to it.
      - The Gateway rewrites the store whole from what it holds when it starts. It also rewrites
        it when the store has grown to twice as many lines as it holds live bindings and hosts. It
        writes the rewrite as a new file, synced and renamed over the old.
      - A store is at most 512 MiB.
      - The Gateway writes it as the Client writes into its state directory, without following a
        link ([CLT-service-accounts-sysusers-network](CLT-service-accounts-sysusers-network.md)). It
        is
        readable and writable by the Client's account alone: `0600` on Unix, under the restricted
        ACL the install gives the state directory on Windows.
    - **An unreadable store refuses every downstream Agent.** At start the Gateway reads the store
      without following a link. The store is unreadable where it:
      - is not a regular file: on Unix, one the Client's account owns with mode `0600`; on
        Windows, one that is not a reparse point;
      - is larger than its bound;
      - names a format or version this build does not read;
      - holds a line the Gateway cannot parse, other than a last line without its terminating
        newline. The Gateway drops such a last line as a write cut off by a crash.

      Then the Gateway carries no downstream Agent. It refuses every downstream WebSocket upgrade
      and answers every plain-HTTP report and every download `503`. It still relays an enrolling
      peer's one request, since that binds nothing (clause 24). It logs why, at its start and
      once an hour, and that removing the file and restarting the Client lets it start empty. Its
      own Supervisors and its upstream connection go on. A store that does not exist is an empty
      one.

17. **A host's bindings end with its certificate.**
    - A report under a certificate whose `notAfter` has passed binds nothing and moves no
      certificate end. The Gateway judges this by its own clock, the clock its handshake checks
      validity by.
    - Every binding of a host ends when the end the Gateway keeps for that host has passed. It
      also ends when the revocation list the Gateway holds (clause 11) lists that certificate. Its
      route, its current offer and its place upstream go with it, as with a binding that makes
      room (clause 7). The Gateway removes it from the store and logs the host and how many
      bindings went.
    - The Gateway checks at start, whenever its revocation list changes, and once an hour.
    - A host whose certificate is renewed reports under the new one, which moves the end forward.
      A host that can no longer report keeps no `instance_uid` bound, and the `instance_uid`'s
      next report binds it anew.
    - A binding loaded at start holds no place upstream until its Agent reports.

18. **A renewal proves which certificate it renews.**
    - A Client that holds a certificate and its key adds to its CSR the SAN URI
      `urn:opamp-fleet:renewal:v1:`. The URI goes on with the base64url, without padding, of two
      parts, each prefixed by its length as four big-endian bytes:
      - the certificate's DER;
      - a signature made with its key over
        `opamp-fleet-renewal-v1\n<SHA-256 of the new SubjectPublicKeyInfo, lowercase hex>\n`.
        The key may be classical or ML-DSA-65.
    - The Server accepts the proof only when the certificate meets all of these:
      - the client CA issued it;
      - it is valid now and not revoked;
      - its key verifies the signature;
      - when the register holds its issuer and serial, it carries the key the register holds.
        Otherwise the Server refuses the renewal.
    - The Server then issues the new certificate to that certificate's Host. For a certificate the
      register holds, the Host is the register entry's, not the one the certificate names. For a
      certificate the register does not hold, the Host is the one derived from its issuer and
      serial, never the one its SAN names. A move to ML-DSA follows
      [SEC-post-quantum-hybrid §43](SEC-post-quantum-hybrid.md). These rules hold in
      every build (human, 2026-12-05).
    - The Server enters that certificate as the predecessor in its register of what it signed
      ([SRV-state-stores-contract-pair §9](SRV-state-stores-contract-pair.md)). This holds through
      a Gateway, which presents its own certificate.
    - The Server answers a proof that does not hold `BadRequest`.
    - A CSR without a renewal proof, such as a third-party client's, renews the certificate its
      connection presented, and its Host by the same rules. A host marked as a Gateway is the
      exception, and for it:
      - a CSR that carries a bootstrap proof is an enrolment through the Gateway (clause 25);
      - the Server answers any other `BadRequest`, with a message saying that a certificate
        requested through a Gateway needs a renewal or a bootstrap proof. It signs nothing and
        records the refusal as it records every refused CSR
        ([SEC-audit-records-chained](SEC-audit-records-chained.md)).
    - This holds whatever `instance_uid` the message names, and for the Gateway's own Agent too.

19. **Behind a Gateway the Gateway refuses what the Server revoked.** An operator revokes a
    downstream Agent in one of two ways:
    - by revoking the Gateway's certificate, which ends every Agent the Gateway carries;
    - by revoking the Agent's own certificate, which the Gateway refuses from the list of
      clause 14, and whose proof renews nothing.

    No certificate is renewed from the Gateway's (clause 18). Revoking the Gateway's certificate
    therefore ends no certificate renewed through it.

20. **The bootstrap proof.**
    - An enrolling Client adds to its CSR the SAN URI `urn:opamp-fleet:bootstrap:v1:`. The URI
      goes on with the base64url, without padding, of two parts:
      - the bootstrap certificate's DER, prefixed by its length as four big-endian bytes, as in
        the renewal proof (clause 18);
      - a signature made with its key over
        `opamp-fleet-bootstrap-v1\n<SHA-256 of the new SubjectPublicKeyInfo, lowercase hex>\n`.
    - The statement differs from the renewal's, so neither proof can stand for the other.
    - The Client sends the proof on every enrolment, direct or not.

21. **The Server checks the proof itself.**
    - It reads the CSR once, from exactly one PEM block with nothing but white space around it. It
      takes the proof, the key it covers, the claims and the key it signs from that one encoding.
      It answers any other input `BadRequest`.
    - It accepts the proof only when the certificate:
      - was issued by the bootstrap CA of `[enrolment]`;
      - is a client-authentication leaf as the handshake requires one (`clientAuth`, not a CA);
      - is valid now and not revoked;
      - holds a key that verifies the signature over the CSR's own key.
    - It answers a proof that does not hold `BadRequest` and queues nothing.
    - It answers a CSR that carries both a renewal proof and a bootstrap proof `BadRequest`.

22. **The request is filed under the certificate it proves.**
    - The Server reads the requester of an enrolment request from the certificate the request
      proves. The requester is the bootstrap certificate's issuer and serial, its fingerprint, its
      subject, and the values an approval carries.
    - On an enrolment connection a request proves the certificate of the handshake. A bootstrap
      proof there must name that certificate, or the Server answers the request `BadRequest`. A
      request without a proof proves the handshake's certificate alone, so a client that sends no
      proof still enrols directly.
    - Where a request may arrive other than on an enrolment connection is a decision of its own.

23. **An approval copies the subject from the bootstrap certificate the request proves, and
    validates it again.**
    - The Server reads the six attributes from the bootstrap certificate the request proves
      (clause 22). That certificate may come from a foreign PKI. The Server therefore applies
      again the rules by which the operator names the six attributes
      ([SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md)).
    - The approval fails (`409`), with a message naming the attribute, when:
      - an attribute appears twice, or has the wrong encoding or length;
      - a `country` is not two upper-case letters;
      - an `organization` or `organizational_unit` is missing.

      The Server then signs nothing, and the request stays waiting until the operator rejects it.
    - The right encoding is `PrintableString` for `country`. For the other five it is
      `UTF8String`, or `PrintableString`, which older PKIs write and which is a subset of it. The
      host certificate carries them as `UTF8String`.
    - The Server checks a `country` by its shape, two upper-case letters, not against the
      ISO 3166-1 list. The Enrolments tab offers the list.
    - The Server copies no other attribute of the bootstrap certificate. It never copies the
      common name, because the host certificate's common name is its CA's, with `CA` turned into
      `Certificate` ([OPS-operator-program-fleetctl](OPS-operator-program-fleetctl.md)).

24. **An enrolling peer sends one thing, over plain HTTP.**
    - The Gateway refuses a WebSocket upgrade from an enrolling peer `403`, with a message saying
      that an enrolment through a Gateway is a plain-HTTP exchange.
    - It forwards a plain-HTTP report of an enrolling peer only when the report carries a CSR
      with a bootstrap proof (clause 20). The report must carry nothing a member reports. A member
      reports a description, health, effective configuration, package statuses, and connection
      settings beyond the CSR. It answers any other report `403` and logs it.
    - The Gateway reads the CSR by the Server's rule of one PEM block (clause 21). It forwards the
      CSR only when the certificate the proof embeds is, byte for byte, the one the peer presented
      in the handshake. It answers any other `403` and logs it. An enrolling peer thus proves only
      its own certificate, and spends no other certificate's tokens (clause 26).
    - The Gateway does not check the proof's signature; the Server does.
    - The Gateway records no offer for an enrolling peer and serves it no download.
    - The Client re-sends its request until it is answered, as on a direct enrolment connection
      ([SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md)).
      It collects its certificate in the reply to the request that finds it approved.
    - A Client that holds no issued certificate, and whose endpoint is `https://` or `http://`,
      sends its CSR alone from its first report on. A Gateway therefore relays it. Answered
      `BadRequest`, it falls back to the reports of a member until an exchange fails. A host that
      holds a provisioned member certificate is thus not held up.
    - A Client behind a Gateway names it with an `https://` endpoint while it enrols.

25. **The Server decides an enrolment through a Gateway as any enrolment.**
    - A CSR that carries a bootstrap proof over the certificate of a host marked as a Gateway is
      an enrolment request. The Server:
      - checks the proof (clause 21);
      - files the request under the certificate it proves (clause 22);
      - holds it to an open window, the bound on the queue, and whatever share of the queue one
        bootstrap certificate may hold;
      - waits for an operator's approval, which mints a host of its own, never the Gateway's.
    - Without an open window the Server answers `Unavailable`, as on an enrolment connection.
    - The pending request names the Gateway's host instead of a peer address, in the queue and in
      every audit entry of it.
    - Through a Gateway the proof carries no chain, so its certificate must be issued directly by
      the bootstrap CA.
    - The Server answers `BadRequest` to a CSR with a bootstrap proof over the certificate of a
      host not marked as a Gateway. A member does not enrol.
    - A proof that names the certificate the connection presented proves that certificate itself,
      not a bootstrap certificate. A Client that cannot tell a provisioned member certificate from
      a bootstrap certificate sends such a proof. The Server then reads the CSR as one without a
      proof (clause 18).

26. **Which bucket of the Server a message or a download is counted in.** The key comes from the
    certificate admission proved (`Proofs` in
    [`transport.rs`](../../crates/fleet-server/src/agent_plane/transport.rs)):
    - **A certificate that names a host:** that host.
    - **A member's certificate that names no host** (one an operator provisioned that has not
      been renewed yet): its issuer and serial.
    - **A bootstrap certificate on an enrolment connection:** the peer address, an IPv6 one by its
      /64 (`throttle::peer_key`). A bootstrap certificate may be one for the whole fleet
      ([SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md)), so its
      issuer and serial would put every enrolling host in one bucket. The enrolment window
      ([SRV-state-stores-contract-pair §8](SRV-state-stores-contract-pair.md)), the bound on the
      queue and the operator's approval
      ([SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md))
      already bound what enrolment costs.
    - **A host marked as a Gateway** (`Revocations::is_gateway`), in two buckets. A message must
      take a token from both:
      - the bucket of the Agent the message names, keyed by the host and the message's
        `instance_uid` and sized by `messages_per_sec` and `burst`;
      - the Gateway's aggregate, keyed by the host and sized by `gateway_messages_per_sec` and
        `gateway_burst`.

      A message carrying an enrolment request (clause 25) takes from neither, so enrolments cannot
      spend what the Gateway's members need. The Server first checks the bootstrap certificate its
      proof embeds, as the handshake checks one. The certificate passes when a bootstrap CA issued
      it with a signature that verifies against it. It must also be valid now, not be a CA, and
      have `clientAuth` among its key usages where it names any.
      - A message that passes takes a token from a bucket keyed by the host and that certificate,
        sized by `messages_per_sec` and `burst`. It also takes one from the Gateway's **enrolment
        aggregate**, keyed by the host and sized by `gateway_messages_per_sec` and
        `gateway_burst`. One bootstrap certificate thus empties its own bucket long before the
        aggregate, and cannot spend another's tokens.
      - A message that fails takes a token from the Gateway's bucket for unchecked enrolments
        alone, keyed by the host and sized by `messages_per_sec` and `burst`. A forged certificate
        never makes a bucket of its own. Forged proofs spend neither the members' tokens nor the
        checked enrolments'.

      A message whose `instance_uid` is not 16 bytes, an undecodable message, and a download
      request through a Gateway name no Agent. They are counted in the aggregate alone. The
      Server reads the mark per message, so marking or unmarking a Gateway takes effect at the
      next message.

    A connection with no certificate exists only behind `Admission::open`, which no Server
    configuration serves
    ([SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md)). It is
    counted by its peer address.

27. **Each downstream host has one bucket at the Gateway.**
    - The key is the host the downstream certificate names.
    - For a certificate that names no host, the key is the host derived from its issuer and serial
      (clause 15).
    - The Gateway keys an enrolling peer on its one enrolment request by its address. It keys an
      IPv6 address by its /64. The Server keys it the same way (clause 26). The reason: one
      bootstrap certificate may serve the whole fleet.
    - A new connection, a new `instance_uid` or a renewed certificate of the same host takes from
      the same bucket.

28. **What the Gateway counts.** The Gateway counts each of the following as the Server counts it
    ([SEC-tls13-transports-bounded §43](SEC-tls13-transports-bounded.md)):
    - every `AgentToServer` message on the downstream `/v1/opamp`, over a WebSocket and over plain
      HTTP;
    - a message there that cannot be decoded;
    - every request on the downstream package download route;
    - an enrolling peer's request.

    Further:
    - Each takes one token once the downstream handshake and the revocation verdict have admitted
      it.
    - It takes the token before the Gateway does anything else with it. That means before the
      Gateway reads a CSR, binds an `instance_uid`, touches the package cache or forwards anything
      upstream.
    - The Gateway does not count its own Supervisors or its upstream connection.

29. **The bucket is set in `[gateway.rate_limit]`.**
    - `messages_per_sec` (default `10`) is the number of tokens added per second, continuously.
    - `burst` (default `300`) is the bucket's capacity.
    - These defaults are the values the Server gives a host
      ([SEC-tls13-transports-bounded §41](SEC-tls13-transports-bounded.md)).
    - A new bucket starts full.
    - The Client refuses `0` for either key at startup, naming the key. No value turns the limit
      off.
    - The Client refuses any other key of the section, as in every section.

30. **A message past the limit gets what the Server would answer.**
    - The Gateway does not forward a report or an enrolment request that finds no whole token, and
      the message binds nothing.
    - The Gateway answers it with a `ServerToAgent` that carries the message's own `instance_uid`
      and an `error_response` of type `Unavailable`.
    - The `error_response` carries an `error_message` saying that too many messages arrive, and a
      `RetryInfo` of 30 seconds, the Server's own
      ([SEC-tls13-transports-bounded §44](SEC-tls13-transports-bounded.md),
      [SEC-tls13-transports-bounded §46](SEC-tls13-transports-bounded.md)).
    - The Gateway answers a message that cannot be decoded the same way, without an `instance_uid`.
    - The reply names no capabilities, since the Gateway does not speak for the Server. A Client
      reads none from it.
    - The WebSocket stays open.
    - The Gateway answers a download past the limit with `429` and `Retry-After: 30`, and does not
      read the artifact
      ([SEC-tls13-transports-bounded §45](SEC-tls13-transports-bounded.md)).
    - The Gateway logs what it refuses once per host per minute, with the host and how many it
      refused.

31. **The buckets are bounded.**
    - They live in memory, and nothing persists them.
    - They hold at most 1 000 000 entries, the Gateway's total of bindings (clause 15).
    - When the table is full, a new key evicts the bucket used least recently. An eviction only
      grants tokens and never withholds them
      ([SEC-tls13-transports-bounded §47](SEC-tls13-transports-bounded.md)).

32. **`[gateway] max_connections` caps the downstream connections.**
    - The default is 10 000.
    - The Client must refuse `0` when it loads its configuration.
    - The Gateway counts a connection from its accept until it closes.

33. **A connection past the cap is answered and closed, within the budget of clause 36.**
    - The Gateway must answer a WebSocket upgrade or a plain HTTP request past the cap with `503`.
    - The answer must carry a `Retry-After` of whole seconds drawn uniformly from 1 to 30.
    - The Gateway then closes that connection, as clause 37 states.
    - The connections already open keep working.

34. **The hand-over of a Server message never waits.**
    - The Gateway must hand a message to a downstream peer's queue without waiting for room.
    - When the queue is full, the Gateway must end that peer's connection and drop the message.
    - The reader of the upstream connection then goes on with its next message.
    - The Gateway hands a reply to a plain HTTP exchange into that exchange's slot, which holds one
      reply. This clause leaves that hand-over as it is.

35. **Each refusal of clauses 33, 34 and 36 is logged and counted.**
    - The Gateway logs a warning that names the peer's host, and the Agent where one is known.
    - It counts the refusal in `opamp_fleet.gateway.refusals`
      ([CLT-client-measures §18](CLT-client-measures.md)).
    - `refusal.reason` has two values for them: `connection_cap` for clause 33 and `slow_reader`
      for clause 34.

36. **The answered connections have a budget of their own.**
    - The Gateway must answer at most 64 connections past the cap at once.
    - The budget is a named constant, not a configuration key.
    - An answered connection holds its place in the budget from its accept until it closes. The
      TLS handshake and the wait for the first request count.
    - The Gateway must close a connection that finds the budget full right after its accept,
      before the TLS handshake. It sends that connection no answer.
    - The Gateway logs and counts that refusal as clause 35 states, with the reason
      `connection_cap`. The warning names the peer's address, since no certificate is known yet.

37. **An answered connection is served HTTP/1.1 alone, and answered once.**
    - The Gateway must serve an answered connection with HTTP/1.1 alone, whatever ALPN chose and
      whatever the peer sends.
    - A peer that sends the HTTP/2 preface on it gets no HTTP/2. The Gateway closes the connection
      without an answer.
    - The Gateway must close an answered connection after its one `503`, whatever the request
      asked for.

38. **A Supervisor Endpoint token per start.** The Supervisor makes the token when it starts: 32
    bytes from the system's secure random source, in hex. It keeps the token in memory only. A
    restart of the Supervisor makes a new one.

39. **Handed to the process, last.** The Runner sets `OPAMP_SUPERVISOR_TOKEN` in the environment of
    every Managed Process it starts. It sets it after the block's own `env`, so no block can replace
    it. A kind whose program never connects to its Supervisor Endpoint may declare that the program
    gets no token. The Runner then sets none: the token would serve no connection and would reach
    whatever that program starts.

40. **Asked of every connection to the Supervisor Endpoint.** The endpoint compares the
    `Authorization` value of the upgrade request with `Bearer <token>` in constant time. It
    answers `401` before the upgrade when the two do not match. It logs a refusal at `warn`.

41. **The Collector presents it from its configuration.** A Collector configuration that reports
    through the endpoint names the header:
    `headers: { Authorization: "Bearer ${env:OPAMP_SUPERVISOR_TOKEN}" }`. A configuration without
    it loses the Collector's own reports, not its supervision.

**Out of scope:**
- re-balancing Agents across a grown pool;
- what the Server does with an Agent that moves to another upstream connection, which it keys by
  `instance_uid` alone;
- consolidating the three places TLS material is configured on a Client;
- authenticating the Supervisor to the Managed Process, and a Supervisor Endpoint token on disk;
- a cap on the connections of the Supervisor Endpoint, which carries the Supervisors of one host;
- binding at the Server the `instance_uid`s a Gateway carries, so that a member connecting
  directly cannot claim one first;
- a command to end a binding by hand;
- moving a binding to the identity the Server gives an Agent through `AgentIdentification`. The
  old `instance_uid` stays bound to its host until that host gives it up or its certificate ends;
- keeping the offers across a restart, which the Server does not offer again while the Agent's
  `all_packages_hash` stands
  ([PKG-signed-packages-and-delivery](PKG-signed-packages-and-delivery.md));
- bindings shared between Gateways, so a host that reports through two keeps an end at each;
- a cap on the connections of one downstream host, which clauses 27 to 31 bound by rate instead;
- a bucket per `instance_uid` at the Gateway, which the Server keeps;
- a rate the Server tells the Gateway;
- a limit on the downstream fetch of the package floors;
- a change to the Server's aggregate;
- the length of a downstream peer's queue, 64 messages;
- a bound of its own on the Gateway's send of an upstream message, left open on purpose:
  - The send waits only while the endpoint upstream reads nothing of the connection.
  - `hivevm-opamp-connect`'s endpoint stops reading only while eight messages or the message limit
    wait, or while it sends ([SEC-tls13-transports-bounded §40](SEC-tls13-transports-bounded.md)).
  - A handling that stalls sends nothing and answers no ping. The silence bound of
    [SEC-tls13-transports-bounded §35](SEC-tls13-transports-bounded.md) then ends the connection.
  - A handling that goes on sends its replies and reads again. The send then waits on the
    Server's own pace.
  - While the endpoint sends, the Gateway reads on (clause 34). The write floor of
    [SEC-tls13-transports-bounded §27](SEC-tls13-transports-bounded.md) bounds that send.
  - A deadline on the send would refuse a large message on a slow link, the reason
    SEC-tls13-transports-bounded gives against one;
- the connections the Server answers past its rate of new connections, which
  [SEC-tls13-transports-bounded §4](SEC-tls13-transports-bounded.md) governs;
- a bootstrap certificate issued below an intermediate CA, which cannot enrol through a Gateway,
  since the proof carries no chain;
- a member certificate issued below an intermediate of the client CA. A Gateway with
  `bootstrap_ca_file` takes it for an enrolling peer, as the Server takes one for an enrolling
  host ([SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md));
- a proof for a bootstrap certificate from a CA other than `[enrolment]`'s;
- enrolment through nested Gateways, where the outer Gateway sees the inner one's certificate;
- telling an enrolling peer behind a Gateway of its approval over WebSocket, and telling a Gateway
  whether a window is open.

## Latitude

None.

## Alternatives considered

- **Separate deployables (a supervisor binary, a gateway binary).** Both shapes share their whole
  OpAMP stack. Separate binaries multiply packaging and release surface to express a startup
  choice, and they foreclose a machine that supervises its own processes and fronts others.
- **A third, independently selectable "local server" mode.** It lets an operator configure
  combinations that cannot work, and puts a conditional on a path that has no reason to vary.
- **Enable the Supervisor Endpoint only for Collector Supervisors, or per block.** More precise,
  but it buys that with a configuration surface and a branch to avoid an idle loopback listener.
  The `opampsupervisor` brings its local server up unconditionally too.
- **One connection per Agent, or multiplexing only in Gateway Mode.** The first makes Gateway Mode
  impossible and induces the connection-equals-agent assumption on the Server. The second leaves
  two routing models in the code while the Server must support the general one anyway.
- **An admission policy of the Gateway's own.** The specification places authentication policy on
  the Server. A Gateway with a policy of its own, such as an allow-list or a CA of its choosing,
  duplicates it and forces every change of it to reach every Gateway. The Gateway applies what is
  the Server's: the client CA the Server issues from, the bootstrap CA, and the revocation list.
- **A per-Agent proof of membership that travels end to end through the Gateway, or a fleet-wide
  credential forwarded in a header.** No proof of that kind exists on the Agent plane
  ([SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md)). A fleet-wide
  credential proves membership, which the downstream handshake already proves, identifies no
  Agent, and is held by every host.
- **Partitioning the upstream pool by downstream peer.** Nothing peer-specific travels upstream,
  so a partition buys nothing. It costs connections, and at the cap it refuses an Agent while
  connections of another partition sit idle.
- **Forwarding the downstream certificate to the Server in a header, and letting the Server
  decide.** It keeps every decision on the Server. But the Server would trust a certificate the
  Gateway asserts in a header of its own invention. A pooled upstream connection carrying many
  Agents could no longer be judged by one certificate, so the pool would have to split per
  certificate. It also leaves a revoked peer on the Gateway's downstream hop until the Server
  answers.
- **Using the last revocation list for as long as the Server is away.** A Gateway that cannot
  reach its Server forwards nothing anyway. A list kept indefinitely would admit a certificate
  revoked while the Server was away, from the moment the Server returns until the next fetch. A
  bound costs nothing a working Gateway does.
- **The list sent in an OpAMP message.** A `CustomMessage` is `[Development]` in the Baseline and
  not implemented here. A field of the connection-settings offer is meant for something else.
  Either ties the list to an Agent's session rather than to the Gateway as a host.
- **A plaintext or server-authenticated-only Gateway hop.** A Gateway admits Agents. The
  specification admits none without a client certificate in the handshake, and none over anything
  but TLS 1.3 beyond the loopback. A loopback exception would still let any local process ride the
  Gateway's upstream connections. A warning in place of a refusal leaves the insecure
  configuration running.
- **A fixed pool opened at startup.** The prior art's shape. It makes the pool a cost paid before
  any Agent arrives.
- **Round-robin instead of least-connections.** With sticky assignment it distributes arrivals
  rather than load, so a Gateway that loses and regains a connection stays lopsided.
- **Re-balancing Agents when a connection is added.** It trades stickiness for an even spread
  nobody asked for, and moving a stream between sockets mid-flight invites reordering.
- **Keeping an Agent's place for as long as its upstream connection lives.** A plain-HTTP peer
  opens no socket that closes. It could keep places for `instance_uid`s the Gateway no longer
  carries until the upstream connection drops, and grow the pool's assignments by polling under
  ever new `instance_uid`s.
- **Releasing a plain-HTTP Agent's place at the end of each exchange.** Its next poll could land
  on another connection every time, which breaks the one-socket stream clause 7 exists for.
- **Releasing a place after an idle timeout.** A new duration with effect outside the Gateway,
  unrelated to the bound clause 15 sets per host.
- **Capping the pool's assignments separately.** A second bound beside the bindings' would have to
  be chosen, configured and kept in step with them.
- **Synthesising `agent_disconnect` for a vanished downstream Client.** The message would say the
  Agent said goodbye when it did not. Server-side staleness is the honest signal.
- **A WebSocket-only downstream endpoint.** The Baseline lets a Client choose either transport. A
  Gateway that silently excludes polling Clients fails as a Client that connects to nothing.
- **Hand-rolling the plain-HTTP endpoint on `hyper`.** One route sounds small until the Baseline's
  `413`, `415` and gzip rules are counted.
- **Gateway Mode behind a Cargo feature.** The released binary must have it on (G-15, one binary
  for every shape), so it saves nothing where claimed. A default-off feature is a branch that
  `cargo test` and `cargo clippy` never compile.
- **A crate of its own for the Gateway.** It needs the configuration, TLS material, identity,
  transports and Agent state of the Client crate, so it would depend back on the Client crate. A
  crate is not a feature boundary either.
- **A Layer-4 passthrough Gateway.** It carries client certificates end to end but cannot read
  OpAMP, so it cannot fold *n* Agents onto *m* connections.
- **Reusing the Server crate for the downstream endpoint.** The Client would depend on the Server,
  and the downstream side forwards rather than processes.
- **Reading the download `404` as outside the Gateway's refusal set.** A clause that called a
  revoked certificate the one refusal beyond the handshake would leave a reader who meets the
  download bound in the code taking one of the two for a mistake. Clause 11 says what each refusal
  is, and which parts are the Server's, so the Gateway's whole refusal set stands in one place.
- **Routing by `instance_uid` alone, the last sender winning.** A member that reports under
  another host's `instance_uid` would take its route, its configuration and its certificate.
- **Forwarding an unbindable report.** That is the unbounded growth the per-host cap exists to
  stop, and an unbound `instance_uid` could later be bound by anyone.
- **Binding per connection instead of per host.** A reconnect would lose every binding. The host
  is what the certificate proves.
- **Keying a certificate without a host by its issuer and serial as such.** Its first renewal
  brings a certificate that names the derived host, which the Gateway would see as another host.
  The derived host is the key (clause 15).
- **A report over a certificate that names no host binds nothing.** Such a certificate could not
  be routed for at all. Binding it under its derived host keeps it apart from every other and
  carries it across its first renewal.
- **A host past `max_carried_agents` binds nothing new.** A host whose Agents come and go would be
  shut out by its own past. It gives up its own least recently reported idle binding instead.
- **Keeping the bindings in memory only.** It spares the Gateway a file it must defend. But every
  restart of a Gateway, a routine update included, opens every Agent behind it to whichever member
  host reports for it first, and the Server cannot see it. The state directory is defended as a
  whole, and already holds the Client's private key; a binding table is less to defend than that.
- **Letting a new binding take another host's idle binding at the Gateway's total.** That is the
  takeover path without a restart. The cost of refusing it is that a Gateway full of bindings
  binds nothing new for a host that has none of its own to give, which is logged.
- **Binding at the Server.** The Server would bind each `instance_uid` behind a Gateway to a
  downstream host, which closes the restart and the direct claim alike. But it has to learn the
  downstream host from the Gateway's word, a header the Server would have to trust, and it needs
  a protocol extension and a Server store. It stays a follow-up, and a Gateway that keeps its
  bindings does not stand in its way.
- **Keeping a binding for a fixed time without a report** (for example 60 days). A host's ability
  to report ends with its certificate, which the Gateway sees. A fixed time is either longer than
  that and holds an `instance_uid` for a host that cannot use it, or shorter and lets a quiet
  Agent's binding go.
- **Ending a binding only by an operator's command.** It needs a privileged interface on the
  Gateway host, and an `instance_uid` stays held until someone notices. A command stays possible
  later, beside the certificate's end.
- **Starting empty when the store cannot be read, with a warning.** It reopens the restart window
  that the store closes, at the moment an attacker who can damage the file chooses. The Gateway
  fails closed for downstream Agents alone.
- **Rewriting the whole store at every new binding.** At up to 1 000 000 bindings that is a large
  write per report that binds; an append and a sync is one line.
- **A database (SQLite) for the bindings.** One more dependency and file format to defend for one
  table with two operations.
- **Issuing a proofless CSR through a Gateway to a host of its own.** A third-party client behind
  a Gateway could still renew, but each such CSR would mint a host that no operator approved.
- **Issuing it to the Gateway's host, but without the mark.** The mark belongs to the host, and
  the certificate would still fill one of the Gateway host's three places.
- **A downstream Agent without a proof renews from the Gateway's certificate.** What it renews
  would descend from the Gateway's chain and host, and carry the Gateway's powers. Revoking the
  Gateway's certificate would have to end every certificate renewed through it.
- **Letting the Gateway refuse a CSR without a proof.** A Server that trusts the Gateway to do so
  is only as safe as the oldest Gateway in the fleet. The Server sees the presented certificate
  and decides on its own.
- **Reusing the renewal proof's statement for the bootstrap proof.** A statement of its own keeps
  the two apart by construction.
- **Requiring the bootstrap proof on direct enrolment too.** A third-party OpAMP client could no
  longer enrol at all, and the handshake already proves the certificate on a direct connection.
- **Copying the subject from the bootstrap certificate the enrolment connection presented.** It
  holds for a direct enrolment, but through a Gateway the connection presents the Gateway's
  certificate. The certificate the request proves is the requester's on either path.
- **A downstream handshake that admits `client_ca_file` alone, the revocation list the one refusal
  beyond it.** A host that only a Gateway connects could then never enrol. Its bootstrap
  certificate fails the handshake, and its only way in is a certificate the operator makes by
  hand.
- **A marked Gateway's buckets alone, with no buckets for enrolment.** An enrolment request
  through a Gateway would spend the tokens the Gateway's members need, and one bootstrap
  certificate could spend another's.
- **Admitting enrolling peers without a client certificate.** Anyone on the network would then
  reach the Gateway and, through it, the Server.
- **Letting the Gateway know whether a window is open; carrying enrolment over WebSocket; binding
  the enrolling peer and releasing the binding on approval.** Each needs state the Gateway does
  not hold.
- **Throttling enrolment by bootstrap certificate everywhere.** On a direct connection a
  fleet-wide bootstrap certificate would put every enrolling host in one bucket. The bucket per
  bootstrap certificate applies through a Gateway only.
- **A bucket per `instance_uid` at the Gateway too, as the Server keeps.** It repeats what the
  Server already does per Agent and leaves the host's sum unbounded.
- **A bucket per certificate at the Gateway, by issuer and serial.** A renewal would hand the host
  a fresh, full bucket. The host, which the bindings already key on, is the key instead.
- **Rate values the Server sends the Gateway.** One setting for the fleet, but it needs a path
  from the Server to the Gateway that does not exist.
- **A fixed rate with no keys.** A site whose hosts legitimately send more cannot raise it.
- **Closing the connection, or `429`, past the rate limit.** Only a WebSocket Agent with a backoff
  would behave well, and the protocol's one retryable answer would go unused.
- **Counting at the Server by a header the Gateway sets.** The Server would have to trust the
  Gateway's word about which host sent what. This ADR rejects that trust for the bindings too
  (*Binding at the Server*).
- **Closing every downstream connection past the cap on accept, before the TLS handshake, without
  an answer,** as the Server does
  ([SEC-tls13-transports-bounded §25](SEC-tls13-transports-bounded.md)). It
  saves the handshake and needs no budget. The refused peers lose the `Retry-After` hint and
  come back on their backoff ladder, together after a Gateway restart. The human rejected it for
  that reason. Clause 36 keeps it only for the connections past the budget.
- **Answered connections without a bound of their own.** A script that opens connections holds
  descriptors and handshakes the cap was meant to bound.
- **A budget as a configuration key.** No installation needs another value yet. The HTTP bounds
  of [SEC-tls13-transports-bounded §24](SEC-tls13-transports-bounded.md) are named
  constants for the same reason. A key is added when a site needs one.
- **A budget that grows with `max_connections`.** The budget bounds a burst of refusals, not the
  size of the site. A fixed number is simpler to reason about and to test.
- **A rate of new connections on the Gateway.** It bounds how fast connections arrive, not how
  many stay open. An answered connection that speaks HTTP/2 would still stay.
- **HTTP/2 kept out by ALPN alone.** The library serves HTTP/2 to a peer that sends the preface,
  whatever ALPN chose.
- **No default cap on downstream connections, set only by the operator.** It changes nothing for
  an operator who never reads the key, and the failure stays where it is.
- **Dropping the message for a slow peer and keeping its connection.** The peer stays connected
  and misses a message. A missed remote configuration or package offer then waits for the next
  full snapshot, and nothing tells the peer. Ending the connection makes it reconnect and report
  in full, and the Server sends it what it is owed.
- **A larger queue.** It moves the stall later and multiplies the memory per peer by the fleet.
- **A timeout on the hand-over.** It still stalls every Agent on the connection for the timeout,
  once per message.
- **Doing nothing about the downstream connections and the hand-over.** One runaway or slow host
  behind a Gateway can cut a site off from the fleet.
- **A written statement that single-purpose hosts are assumed, instead of the endpoint token.** It
  leaves shared hosts forgeable, where the specification asks for the secure default.
- **A Unix socket with file permissions for the Supervisor Endpoint.** The `opampextension` speaks
  WebSocket over TCP, and Windows has no equivalent with the same reach.
- **Mutual TLS on the loopback for the Supervisor Endpoint.** It needs a CA and certificates per
  Supervisor for a socket that never leaves the host. The token gives the same proof for a
  fraction of the setup.
- **Checking the peer's process ID.** Not portable, and a peer's PID says little once it can be
  reused.
- **Handing the Supervisor Endpoint token to every Managed Process without exception.** A program
  that never connects to its Supervisor Endpoint has no use for the token. Where that program runs
  what others send it, the token would reach whatever it starts. A kind may therefore declare
  that its program gets none (clause 39).

## Sources / Prior art

- [OpAMP specification,
  `ServerToAgent.instance_uid`](https://github.com/open-telemetry/opamp-spec/blob/main/specification.md)
  — the protocol's own provision for multiplexing through a terminating proxy; its
  Agent-initiated CSR flow, in which the Agent requests and the Server decides what it signs.
- [OpAMP specification](https://opentelemetry.io/docs/specs/opamp/) — the full status report after
  a reconnect; *Throttling*: a Server answers `UNAVAILABLE` with `RetryInfo`, and an Agent retries
  no sooner than it says. The throttling passage was recalled, not re-read for this record. The
  answer the Gateway gives is the one
  [SEC-tls13-transports-bounded](SEC-tls13-transports-bounded.md) decides for the
  Server.
- [OpAMP Gateway
  Extension](https://bindplane.com/blog/opamp-for-opentelemetry-managing-collector-fleets-and-introducing-the-new-opamp-gateway-extension)
  — an OpAMP server downstream and a client upstream, a pool of ten by default with
  least-connections balancing, messages forwarded unchanged, authentication delegated to the
  Server. Alpha; a design reference, not a dependency.
- [`opampsupervisor`
  specification](https://github.com/open-telemetry/opentelemetry-collector-contrib/blob/main/cmd/opampsupervisor/specification/README.md),
  [`supervisor/supervisor.go`](https://github.com/open-telemetry/opentelemetry-collector-contrib/blob/main/cmd/opampsupervisor/supervisor/supervisor.go)
  and
  [`supervisor/config/config.go`](https://github.com/open-telemetry/opentelemetry-collector-contrib/blob/main/cmd/opampsupervisor/supervisor/config/config.go)
  — a local OpAMP server started unconditionally on `localhost:<port>`
  (`agent::opamp_server_port`, random free port when unset), with the extension's configuration
  injected from an embedded template.
-
  [`opampextension`](https://github.com/open-telemetry/opentelemetry-collector-contrib/tree/main/extension/opampextension)
  — a client only, with a deliberately small capability set; its configuration sends
  `server.ws.headers`.
- RFC 4210 section 5.3.1 (CMP): proof of possession by a signature with the key of the certificate
  a request rests on.
- RFC 5280 section 4.1.2.5 (*Validity*) and RFC 5280 section 5 (CRLs): a certificate past
  `notAfter` or on the issuer's list is not to be relied on, so neither is anything bound to it.
- OpenSSH `known_hosts` (`ssh(1)`, *VERIFYING HOST KEYS*): trust on first use is only as good as
  the record of first use; a record that is forgotten makes every connection the first.
- RFC 7435 (*Opportunistic Security*), which names trust on first use: a binding made at first
  contact protects only after that contact, and only as long as it is kept.
- The append-only journal with periodic compaction of Redis' AOF rewrite and of LevelDB's log;
  the sync before acknowledging is the write-ahead rule of PostgreSQL's WAL (*Reliability and the
  Write-Ahead Log*).
- axum-server 0.9.2, `src/server.rs`: `serve_connection_with_upgrades` when no HTTP version is
  set.
- hyper-util 0.1.21, `src/server/conn/auto/mod.rs`: the auto builder reads the HTTP/2 preface to
  choose the version.
- Tokio, `mpsc::Sender::try_send`, which hands over without waiting and names a full queue:
  <https://docs.rs/tokio/latest/tokio/sync/mpsc/struct.Sender.html#method.try_send>.
- This repository:
  - [SEC-tls13-transports-bounded §4](SEC-tls13-transports-bounded.md), the spread
    `Retry-After` and HTTP/1.1 alone past the rate;
    [SEC-tls13-transports-bounded §25](SEC-tls13-transports-bounded.md), the
    Server's cap closed on accept;
    [SEC-tls13-transports-bounded §41](SEC-tls13-transports-bounded.md) and
    [SEC-tls13-transports-bounded §43](SEC-tls13-transports-bounded.md) to
    [SEC-tls13-transports-bounded §47](SEC-tls13-transports-bounded.md), the
    Server's buckets, their answers and their bound.
  - [SEC-tls13-transports-bounded](SEC-tls13-transports-bounded.md), the bound on a blocked
    send, which clause 34 settles for the Gateway.
  - `crates/fleet-agent/src/gateway/pool.rs` (stickiness by `instance_uid` and the release that
    skips an Agent still routed), `crates/fleet-agent/src/gateway/mod.rs` (the places released at
    the end of an enrolment exchange and when a downstream WebSocket closes),
    `crates/fleet-agent/src/gateway/policy.rs` (the bindings), and
    `crates/fleet-server/src/trust/agent_rate.rs` (the Server's buckets).
  - [`docs/HARDENING.md`](../HARDENING.md), the Supervisor Endpoint's token under *What already
    holds* and the Gateway entry of *Where each bound applies today*.

## Consequences

- Positive: one deployable to build, sign, install and update on every platform. A fleet scales
  connections independently of its Agent count, and the Server needs no change to sit behind a
  Gateway.
- Positive: the pool costs what it uses, so the default cap needs no tuning for small deployments
  and still bounds large ones. Every connection serves every Agent, so the cap is never reached
  with connections idle for want of the right peer. A place in the pool lasts no longer than the
  Gateway carries its Agent, so a host holds at most `max_carried_agents` places, as it holds at
  most that many bindings.
- Positive: binding the Supervisor Endpoint to the Supervisor removes a class of invalid
  configurations instead of validating against it. Another local account cannot report in a
  Managed Process's name.
- Positive: a peer without a certificate from the Gateway's client CA, or from its bootstrap CA
  where it names one, is turned away in the handshake, before it reaches OpAMP or the upstream
  pool. An insecure Gateway configuration cannot start.
- Positive: a revoked certificate is refused behind a Gateway within one refresh, and the session
  it holds there is ended, as it is on the Server.
- Positive: a member behind a Gateway cannot obtain a certificate that carries the Gateway's
  powers. It cannot take over another host's Agent, after a Gateway restart or by filling the
  binding table, nor fill the Gateway host's places. Every certificate renewed through a Gateway
  stays in its own chain. A host that leaves the fleet frees its `instance_uid`s when its
  certificate ends, at the latest after one certificate life (30 days by default,
  [SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md)), and at once
  when it is revoked.
- Positive: a host that only a Gateway reaches can enrol, with the same window, queue and approval
  as one that connects directly, and its certificate is its own host's. A proof and the key the
  Server signs always come from the same request.
- Positive: one host behind a Gateway cannot exhaust the aggregate the Server gives the Gateway,
  so the other hosts keep reaching the Server. A host behind a Gateway gets the budget a directly
  connected one gets.
- Positive: one host behind a Gateway can neither exhaust its descriptors nor stall the other
  Agents on an upstream connection. The Gateway holds at most `max_connections` plus 64
  downstream connections. A burst of peers past the cap still learns when to come back, up to the
  budget.
- Negative / trade-offs: behind a Gateway the Server judges no proof of a downstream Agent's
  membership; the Gateway's handshake and the list are the whole admission. A compromised Gateway
  speaks for any Agent, which the admission decision already accepts for a marked Gateway
  ([SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md)). A
  Gateway whose `client_ca_file` names anything but the fleet's client CA admits what the Server
  never issued, and the Server cannot see that file; the manual and review hold it. An unmarked
  Gateway is refused the list and so admits nobody, which keeps that reliance to the hosts an
  operator marked.
- Negative / trade-offs: every Supervisor binds a loopback port whether or not its Managed Process
  uses it.
- Negative / trade-offs: losing one pooled connection marks every Agent riding it disconnected
  until each reports again: one heartbeat interval with a heartbeat configured, otherwise until
  the Agent has something to say. An Agent whose binding gave way and that reports again may move
  to another upstream connection while the old one lives. Its `sequence_num` stream then continues
  on another socket, which the Server accepts by `instance_uid`.
- Negative / trade-offs: a downstream Client that vanishes without a goodbye stays connected in the
  fleet view. Only staleness tells, and only for an Agent that declared `ReportsHeartbeat`.
- Negative / trade-offs: a revocation reaches a Gateway up to `REVOCATION_REFRESH` late. A Gateway
  whose host the operator has not marked as a Gateway, or whose Server is away for more than
  `REVOCATION_MAX_AGE`, admits nobody.
- Negative / trade-offs: every Gateway needs a server certificate and a client CA, and every Client
  behind it a certificate chaining to that CA, even on a single host or in a test.
- Negative / trade-offs: the binary carries an HTTP routing layer it uses only in Gateway Mode, and
  Supervisor Mode plus Gateway Mode in one process is a real test surface.
- Negative / trade-offs: the Gateway refuses a download request beyond admission. What a host may
  receive is the Server's bound applied to the offers the Server sent through the Gateway, and the
  `404` reads as the Server's for an artifact it does not hold. The binding, and the answers for
  an artifact too large, not fetched or still being fetched, are the Gateway's own decisions.
- Negative / trade-offs: the Gateway keeps a file of up to 512 MiB it must defend. It writes and
  syncs one line per new binding, and refuses every downstream Agent while that file is damaged,
  until an administrator removes it and restarts the Client.
- Negative / trade-offs: an Agent that moves to a new host behind the same Gateway is refused there
  until the old host's certificate ends or is revoked. While the old host keeps renewing, revoking
  its certificate, which ends all of its Agents, is the only way. Hosts that together fill the
  total keep every new host out, across restarts, until their certificates end. A host whose
  `max_carried_agents` Agents are all connected or offered something cannot bring in another until
  one goes idle. Offers end with a restart, and an Agent behind the Gateway gets `404` for a
  download until the Server offers it something new.
- Negative / trade-offs: a third-party OpAMP client behind a Gateway renews only with a proof,
  which it cannot send. It enrols directly or gets its certificate from the operator. A Gateway
  with `bootstrap_ca_file` lets a holder of a bootstrap certificate reach the Server through it
  outside a window too; the Server answers `Unavailable`, and the throttle bounds the cost. An
  enrolling host behind a Gateway learns of its approval at its next poll. Hosts that enrol
  through one Gateway with one bootstrap certificate share that certificate's bucket, as hosts
  behind one address share one on a direct connection.
- Negative / trade-offs: every Collector configuration that reports through the Supervisor
  Endpoint must name the header; one that does not stops reporting its own state. A process
  running as root, or as the Client's own account, can still read the token from the child's
  environment.
- Negative / trade-offs: one more section of `supervisor.toml` and one more table in the Gateway's
  memory. A host whose Agents legitimately send more than its bucket allows needs it raised at
  each Gateway it reports through. A host that reports through two Gateways has a bucket at each.
- Negative / trade-offs: a peer that is slow for a moment, under a burst of offers, is
  disconnected and reconnects. That costs a handshake and a full report. A site larger than
  10 000 connections behind one Gateway raises `max_connections` together with the process's
  descriptor limit.
- Negative / trade-offs: a flood past the budget of answered connections writes one warning per
  connection, as clause 35 states for every refusal.
- Follow-ups: re-balancing when the pool grows, if a real fleet is ever lopsided enough;
  consolidating TLS material on the Client if a fourth place appears; binding at the Server what a
  Gateway carries; a command to end a binding by hand; moving a binding with a re-keyed
  `instance_uid`; offers that outlast a restart; enrolment through nested Gateways; telling an
  enrolling peer of its approval without a poll; rate values the Server tells its Gateways; a cap
  per downstream host, if a real site needs one beside the rate limit; whether the Server's
  connections past its rate meet the same HTTP/2 preface.

## Enforcement

These tests carry `Verifies: CLT-modes-and-gateway-bounds`. Those marked Q-2 also carry
`Verifies: Q-2`.

- The modes and the Client's configuration:
  -
    [`crates/fleet-agent/tests/gateway_and_supervisor_e2e.rs`](../../crates/fleet-agent/tests/gateway_and_supervisor_e2e.rs):
    `a_host_supervises_and_gateways_at_the_same_time`,
    `a_verified_offer_restarts_the_gateway_and_leaves_the_supervisors_running` and
    `a_gateway_that_cannot_bind_is_loud` (clauses 1, 4);
    `an_unreadable_store_of_bindings_refuses_downstream_and_the_host_goes_on` (clause 16).
  - [`crates/fleet-agent/src/config/mod.rs`](../../crates/fleet-agent/src/config/mod.rs):
    `the_gateway_agent_cap_defaults_and_rejects_zero` (clause 4);
    `a_gateway_without_mutual_tls_is_refused_at_load`, with no `[gateway.tls]` and with a section
    without `client_ca_file` (clause 4);
    `a_gateway_max_connections_of_zero_is_refused` (clause 32);
    `the_gateway_rate_limit_defaults_and_refuses_zero_and_unknown_keys` (clause 29).
    `[gateway.rate_limit]` with `0` for either key, or with another key, fails startup naming it.
    The defaults are `10` and `300`.
- The Supervisor Endpoint and its token:
  -
    [`crates/fleet-agent/src/supervisor/endpoint.rs`](../../crates/fleet-agent/src/supervisor/endpoint.rs):
    `extension_reports_are_folded_into_process_events` and `shutdown_stops_the_endpoint`
    (clause 2); `the_endpoint_admits_only_the_token_it_handed_out` (clauses 38, 40).
  -
    [`crates/fleet-agent/tests/collector_extension_e2e.rs`](../../crates/fleet-agent/tests/collector_extension_e2e.rs):
    `a_collector_extensions_own_report_reaches_the_fleet_as_its_supervisors_agent` (clauses 2,
    41).
  -
    [`crates/fleet-agent/tests/supervisor_process.rs`](../../crates/fleet-agent/tests/supervisor_process.rs):
    `the_managed_process_is_handed_the_endpoint_token` and
    `a_managed_process_whose_kind_declares_no_token_finds_none` (clause 39).
  - [`crates/fleet-agent/src/supervisor/host.rs`](../../crates/fleet-agent/src/supervisor/host.rs):
    `a_manifest_that_declares_no_connection_hands_no_token` (clause 39).
  -
    [`crates/fleet-agent/src/supervisor/process.rs`](../../crates/fleet-agent/src/supervisor/process.rs):
    `a_start_through_the_second_service_carries_only_the_blocks_env_and_the_token`. A Runner
    holding no token sets none (clause 39).
- Routing by `instance_uid` and the downstream endpoint:
  - [`crates/fleet-agent/tests/gateway_e2e.rs`](../../crates/fleet-agent/tests/gateway_e2e.rs):
    `two_agents_reach_the_server_over_one_folded_connection` (clauses 3, 13);
    `one_agent_opens_one_upstream_connection` (clause 8);
    `a_downstream_connection_carries_no_more_than_its_agent_cap` (clause 4);
    `a_downstream_peer_without_the_protobuf_content_type_is_refused`,
    `a_downstream_peer_may_gzip_its_report`, `a_gzip_bomb_is_refused_by_the_gateway` and
    `an_oversized_downstream_message_closes_with_1009` (clause 5).
  - [`crates/fleet-server/tests/ws_transport.rs`](../../crates/fleet-server/tests/ws_transport.rs):
    `two_agents_share_one_connection` (clause 3).
  - [`crates/fleet-agent/tests/e2e.rs`](../../crates/fleet-agent/tests/e2e.rs):
    `a_config_change_reaches_both_supervised_agents_over_one_connection` (clause 3).
  - [`crates/fleet-server-ha/tests/instances.rs`](../../crates/fleet-server-ha/tests/instances.rs):
    `a_gateway_keeps_its_agents_on_one_instance_and_moves_those_of_a_stopped_one_once`
    (clauses 7, 9);
    `a_gateway_whose_instance_stopped_serves_the_list_and_the_floors_the_other_holds`
    (clause 14).
- The downstream handshake and the revocation list:
  - [`crates/fleet-agent/tests/gateway_tls.rs`](../../crates/fleet-agent/tests/gateway_tls.rs),
    through the real Gateway and Server:
    - `a_downstream_agent_with_a_certificate_reaches_the_server_over_tls`,
      `a_downstream_peer_without_a_certificate_is_refused` and
      `the_tls_endpoint_does_not_answer_plaintext` (clause 11);
    - `a_gateway_without_tls_on_loopback_does_not_start`,
      `a_gateway_without_a_client_ca_does_not_start` and
      `a_downstream_peer_with_a_certificate_from_another_ca_is_refused` (clauses 4, 11);
    - `downstream_peers_with_different_certificates_share_one_upstream_connection` (clauses 7,
      11). Two peers and an `upstream_connections` of `1`, and both Agents reach the Server.
    - `a_downstream_authorization_header_is_ignored_and_not_forwarded` and
      `a_downstream_websocket_authorization_header_is_ignored_and_not_forwarded` (clause 11). The
      Gateway admits a peer that sends one, and the Server receives none.
    - `a_downstream_connection_that_never_finishes_its_headers_is_hung_up_on` (clause 5). The
      downstream endpoint holds the header bound of the Server's Agent plane.
  -
    [`crates/hivevm-transport/tests/server_listen.rs`](../../crates/hivevm-transport/tests/server_listen.rs):
    `a_client_offering_only_tls_1_2_is_refused`, against the listener and `ServerTls` the
    downstream endpoint is served with (clause 11).
  - [`crates/fleet-agent/src/gateway/mod.rs`](../../crates/fleet-agent/src/gateway/mod.rs):
    `a_bootstrap_ca_makes_its_peers_enrolling_and_may_not_be_the_client_ca` (clause 11);
    `a_certificate_with_a_serial_past_twenty_octets_is_refused_as_the_server_refuses_it`
    (clauses 11, 14; Q-2).
  -
    [`crates/fleet-agent/tests/gateway_revocation_e2e.rs`](../../crates/fleet-agent/tests/gateway_revocation_e2e.rs),
    against a Server that reads no `Authorization`:
    `a_certificate_the_server_revokes_is_refused_behind_the_gateway` (clauses 14, 19),
    `an_unmarked_gateway_admits_nobody` and `a_gateway_whose_list_goes_stale_admits_nobody`
    (clause 14); `a_throttled_agent_behind_a_gateway_hears_unavailable_and_its_neighbour_does_not`
    (clause 26).
  -
    [`crates/fleet-agent/src/gateway/revocations.rs`](../../crates/fleet-agent/src/gateway/revocations.rs):
    `the_verdict_follows_the_list_and_its_age`,
    `an_oversized_revocation_list_is_refused_like_an_unreadable_one` and
    `the_revocation_list_is_fetched_without_authorization`, even with an `[auth]` section left in
    `supervisor.toml` (clause 14).
- The download bound, beside
  [PKG-signed-packages-and-delivery](PKG-signed-packages-and-delivery.md):
  -
    [`crates/fleet-agent/tests/gateway_package_cache.rs`](../../crates/fleet-agent/tests/gateway_package_cache.rs):
    `another_host_and_a_certificate_naming_no_host_are_answered_as_for_an_artifact_not_held` and
    `a_revoked_certificate_is_refused_on_the_download_route` (clauses 11, 15);
    `the_download_route_answers_503_while_the_gateway_holds_no_revocation_list` (clauses 14,
    15); `a_host_reporting_another_hosts_instance_uid_before_the_reply_is_not_served`
    (clause 15).
  - [`crates/fleet-agent/src/gateway/cache.rs`](../../crates/fleet-agent/src/gateway/cache.rs):
    `an_offer_over_a_certificate_naming_no_host_records_nothing_and_fetches_nothing`,
    `an_offer_is_recorded_only_for_a_binding_the_store_holds`,
    `at_the_total_a_new_binding_never_takes_another_hosts_place` and
    `only_the_bound_hosts_report_orders_its_binding` (clause 15).
- The pool and the bindings:
  - [`crates/fleet-agent/src/gateway/mod.rs`](../../crates/fleet-agent/src/gateway/mod.rs):
    - `the_agents_a_departed_peer_carried_are_released_from_the_pool`,
      `an_exchange_that_ends_without_its_reply_leaves_no_route`,
      `a_polling_peer_under_new_instance_uids_holds_no_more_places_than_bindings` and
      `a_binding_a_socket_makes_room_with_frees_the_place_of_the_agent_it_displaced` (clauses 7,
      13, 15);
    - `a_report_for_another_hosts_instance_uid_is_not_forwarded` and
      `a_report_past_the_hosts_bindings_is_not_forwarded` (clauses 13, 15). Over WebSocket the
      report is dropped, over plain HTTP it gets `403`.
    - `a_renewal_naming_the_derived_host_keeps_the_agents_bound` (clause 15);
    - `a_binding_outlasts_a_gateway_restart`,
      `a_new_binding_is_stored_before_its_report_is_forwarded`,
      `a_report_waits_for_its_hosts_end_another_report_is_writing`,
      `an_unreadable_store_refuses_every_downstream_agent` and
      `a_store_cut_off_mid_line_keeps_the_bindings_before_it` (clause 16);
    - `a_revoked_hosts_bindings_end_with_their_route_offer_and_place`,
      `a_hosts_bindings_end_with_the_last_certificate_it_reported_under` and
      `an_ended_hosts_route_is_gone_before_another_host_binds_its_instance_uid` (clause 17).
  - [`crates/fleet-agent/src/gateway/policy.rs`](../../crates/fleet-agent/src/gateway/policy.rs):
    `past_its_share_a_host_gives_up_its_own_idle_binding` and
    `at_the_total_only_the_reporting_hosts_own_idle_binding_makes_room` (clause 15);
    `a_new_binding_waits_for_the_store` and `a_moved_end_is_pending_until_written` (clause 16);
    `a_replayed_binding_keeps_its_hosts_last_end` (clauses 16, 17);
    `a_hosts_bindings_end_with_its_certificate` and
    `giving_up_its_last_binding_keeps_the_hosts_end` (clause 17).
  - [`crates/fleet-agent/src/gateway/cache.rs`](../../crates/fleet-agent/src/gateway/cache.rs),
    the store as the cache writes it (clause 16):
    `the_cache_is_emptied_at_start_and_owner_only`,
    `the_store_is_compacted_at_start_and_at_twice_its_live_lines`,
    `the_order_of_reports_outlasts_a_restart`,
    `an_unreadable_store_answers_every_download_unavailable`,
    `a_failed_append_falls_back_to_a_rewrite`,
    `a_rewrite_that_fails_after_its_rename_binds_nothing_and_appends_nothing`,
    `a_store_that_cannot_be_rewritten_at_start_carries_no_agent`,
    `a_moved_end_the_store_cannot_take_is_undone`,
    `a_cache_that_replaces_another_alone_writes_the_store`,
    `reports_are_rewritten_by_a_bound_of_their_own` and `the_stores_writer_ends_with_its_cache`.
  - [`crates/fleet-agent/src/gateway/store.rs`](../../crates/fleet-agent/src/gateway/store.rs)
    (clause 16): `every_change_reads_back_as_written`, `a_missing_store_is_empty`,
    `only_a_last_line_without_its_newline_is_dropped`, `a_store_past_its_bound_is_unreadable`,
    `a_store_that_is_no_private_regular_file_is_unreadable`,
    `a_compacted_store_loads_to_the_same_bindings`, `a_change_too_long_for_a_line_is_not_written`,
    `a_rewrite_that_fails_after_its_rename_appends_nothing_until_rewritten` and
    `a_failed_append_is_cut_back`.
  - [`crates/fleet-protocol/src/host.rs`](../../crates/fleet-protocol/src/host.rs):
    `a_host_is_derived_from_issuer_and_serial_alone` (clause 15).
  - [`crates/fleet-server/src/fleet.rs`](../../crates/fleet-server/src/fleet.rs):
    `a_derived_host_is_the_one_the_register_already_holds` (clause 15).
- The proofs and the enrolment through a Gateway:
  -
    [`crates/fleet-protocol/src/bootstrap_proof.rs`](../../crates/fleet-protocol/src/bootstrap_proof.rs):
    `a_proof_round_trips_and_a_torn_one_does_not_parse` and
    `its_statement_differs_from_the_renewal_proofs` (clause 20).
  - [`crates/fleet-protocol/src/csr.rs`](../../crates/fleet-protocol/src/csr.rs):
    `a_requested_uri_is_found_by_its_prefix` (clauses 18, 20);
    `a_request_with_both_proofs_is_refused_whichever_is_read` (clause 21).
  - [`crates/hivevm-pki/src/csr.rs`](../../crates/hivevm-pki/src/csr.rs):
    `a_request_is_exactly_one_pem_block` (clause 21).
  - [`crates/hivevm-pki/src/read.rs`](../../crates/hivevm-pki/src/read.rs):
    `a_ca_issued_only_what_it_signed_directly` (clauses 21, 25).
  - [`crates/fleet-agent/src/connection/csr.rs`](../../crates/fleet-agent/src/connection/csr.rs):
    `an_enrolment_request_proves_its_bootstrap_certificate` (clause 20).
  - [`crates/fleet-agent/src/gateway/mod.rs`](../../crates/fleet-agent/src/gateway/mod.rs):
    `an_enrolment_request_is_exactly_one_pem_block`,
    `an_enrolling_peer_proves_the_certificate_it_presented` and
    `an_enrolling_peer_relays_one_enrolment_request_and_binds_nothing` (clause 24).
  - [`crates/fleet-agent/tests/enrolment_e2e.rs`](../../crates/fleet-agent/tests/enrolment_e2e.rs):
    `an_enrolment_and_a_renewal_each_issue_one_certificate_over_websocket` and
    `an_enrolment_and_a_renewal_each_issue_one_certificate_over_http` (clauses 18, 20).
  -
    [`crates/fleet-agent/tests/gateway_enrolment_e2e.rs`](../../crates/fleet-agent/tests/gateway_enrolment_e2e.rs):
    `a_gateway_admits_a_bootstrap_certificate_for_one_enrolment_request` (clauses 11, 24);
    `a_gateway_without_a_bootstrap_ca_refuses_a_bootstrap_certificate` (clause 11);
    `the_client_enrols_through_a_gateway_and_then_reports_through_it` (clauses 24, 25). The
    enrolment waits in the queue naming the Gateway's host, and its approval mints a new host.
  - [`crates/fleet-server/src/trust/ca.rs`](../../crates/fleet-server/src/trust/ca.rs):
    `a_request_with_both_proofs_is_refused_by_every_reader` and
    `a_proof_and_the_key_it_signs_come_from_one_pem_block` (clause 21).
  - [`crates/fleet-server/tests/mutual_tls.rs`](../../crates/fleet-server/tests/mutual_tls.rs):
    - `a_csr_over_a_gateways_certificate_needs_a_renewal_proof` (clause 18). The answer names
      both proofs, signs nothing, and records `issuance.refused`.
    - `a_revoked_bootstrap_certificates_request_is_refused` and
      `an_enrolment_request_is_read_from_exactly_one_pem_block` (clause 21);
    - `an_enrolment_request_proves_the_handshakes_bootstrap_certificate` (clause 22);
    - `an_enrolment_through_a_gateway_is_decided_as_any_enrolment` and
      `an_enrolment_through_a_gateway_is_refused_as_any_enrolment` (clause 25);
    - `a_member_does_not_enrol_and_a_gateway_needs_a_proof` (clauses 18, 25);
    - `a_gateways_own_request_with_both_proofs_stays_on_its_route` (clauses 21, 25);
    - `two_certificates_of_one_host_share_a_bucket_and_two_hosts_do_not`,
      `a_bootstrap_certificate_shared_by_two_addresses_is_two_buckets`,
      `enrolments_through_a_gateway_cannot_starve_its_members` and
      `a_proof_copying_the_gateways_issuer_and_serial_spends_no_members_tokens` (clause 26).
- The Server's buckets of clause 26:
  -
    [`crates/fleet-server/src/trust/agent_rate.rs`](../../crates/fleet-server/src/trust/agent_rate.rs):
    `a_host_is_one_bucket_whatever_its_agents_report`,
    `a_member_certificate_without_a_host_is_counted_by_issuer_and_serial`,
    `an_enrolment_connection_is_counted_by_its_peer_address`,
    `marking_a_gateway_takes_effect_at_the_next_message`,
    `behind_a_gateway_a_message_passes_its_agents_bucket_and_the_aggregate`,
    `a_message_naming_no_agent_behind_a_gateway_counts_in_the_aggregate_alone` and
    `enrolments_through_a_gateway_are_counted_in_an_aggregate_of_their_own`.
  - [`crates/fleet-server/src/listeners/tls.rs`](../../crates/fleet-server/src/listeners/tls.rs):
    `a_proven_bootstrap_certificate_is_checked_as_the_handshake_checks_it`.
- The Gateway's bucket per downstream host:
  - [`crates/fleet-agent/src/gateway/mod.rs`](../../crates/fleet-agent/src/gateway/mod.rs):
    - `a_host_past_its_burst_is_answered_unavailable_and_another_is_forwarded` (clauses 28, 30).
      A host past its burst gets `Unavailable` with `RetryInfo`, over a WebSocket and over plain
      HTTP. Its report is not forwarded and binds nothing, and the WebSocket stays open. Another
      host behind the same Gateway is forwarded.
    - `every_connection_uid_and_renewed_certificate_of_a_host_takes_from_one_bucket` (clause 27).
    - `an_enrolling_peer_is_counted_by_its_address_before_its_request_is_read` (clauses 27, 28).
  - [`crates/fleet-agent/src/gateway/cache.rs`](../../crates/fleet-agent/src/gateway/cache.rs):
    `a_download_past_the_hosts_limit_is_answered_429_and_reads_no_artifact` (clause 30).
  - [`crates/fleet-agent/src/gateway/rate.rs`](../../crates/fleet-agent/src/gateway/rate.rs):
    - `a_hosts_bucket_holds_its_burst_and_refills_at_its_rate` (clause 29);
    - `an_enrolling_peer_is_keyed_by_its_address_an_ipv6_one_by_its_64` (clause 27);
    - `a_full_table_evicts_the_bucket_used_least_recently` (clause 31);
    - `refusals_are_logged_once_per_host_per_minute_with_their_count` (clause 30);
    - `a_refusal_names_its_own_agent_says_unavailable_and_when_to_retry` (clause 30).
  - [`crates/hivevm-transport/src/rate.rs`](../../crates/hivevm-transport/src/rate.rs), the buckets
    the
    Gateway shares with the Server (clauses 27, 29, 31):
    - `a_bucket_starts_full_refills_continuously_and_holds_no_more_than_its_burst`;
    - `a_full_table_forgets_the_bucket_used_least_recently`;
    - `an_ipv6_peer_is_counted_by_its_64_and_a_mapped_one_as_ipv4`.
  -
    [`crates/fleet-server/src/trust/agent_rate.rs`](../../crates/fleet-server/src/trust/agent_rate.rs),
    the Server's table built on the same buckets:
    `a_full_table_evicts_the_bucket_used_least_recently` (clause 31; Q-2).
- The downstream connection cap and the hand-over:
  - [`crates/fleet-agent/tests/gateway_tls.rs`](../../crates/fleet-agent/tests/gateway_tls.rs),
    against a running Gateway over mutual TLS:
    - `a_connection_past_the_cap_is_answered_503_with_a_spread_retry_after` (clauses 32, 33, 35;
      Q-2);
    - `a_closed_connection_makes_room_for_a_new_one` (clause 32; Q-2);
    - `an_answered_connection_holds_its_place_until_it_closes` (clause 36; Q-2). Peers past the
      cap stall before the handshake and fill the budget.
    - `a_connection_past_the_budget_is_closed_before_the_handshake` (clauses 35, 36; Q-2);
    - `an_answered_connection_that_sends_the_http2_preface_is_closed` (clause 37);
    - `an_answered_connection_is_closed_after_its_one_answer` (clause 37). The peer sends a
      second request with keep-alive on the same connection.
  - [`crates/fleet-agent/src/gateway/mod.rs`](../../crates/fleet-agent/src/gateway/mod.rs):
    `a_slow_downstream_is_disconnected_and_the_others_keep_receiving` (clauses 34, 35; Q-2). Two
    Agents share one upstream connection. One downstream peer reads nothing. The other keeps
    receiving while the first one's queue fills, and the first one's connection ends.
  -
    [`crates/hivevm-opamp-connect/tests/server_endpoint.rs`](../../crates/hivevm-opamp-connect/tests/server_endpoint.rs):
    `a_send_blocked_on_a_peer_that_reads_nothing_ends_when_the_connection_is_cut` (clause 34;
    Q-2). The endpoint's session is blocked in a send to a peer that reads nothing. Its outbound
    side cuts it, and the session closes.
  -
    [`crates/hivevm-transport/tests/server_listen.rs`](../../crates/hivevm-transport/tests/server_listen.rs):
    `a_plain_listener_answers_past_its_cap_over_http1_within_its_budget` (clauses 36, 37; Q-2).
    The listener the Gateway is served with answers past its cap over HTTP/1.1 alone, and at most
    the budget at once.

Clause 23 is decided by `a_bootstrap_subject_is_carried_only_when_well_formed` in
[`crates/fleet-server/src/trust/ca.rs`](../../crates/fleet-server/src/trust/ca.rs). It carries this
record's marker and that of
[SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md).

**Not mechanically decidable:** that no message is synthesised on an Agent's behalf (clauses 9,
10) is an absence; review holds it.
