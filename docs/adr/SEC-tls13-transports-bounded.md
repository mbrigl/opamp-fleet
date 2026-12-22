# SEC-tls13-transports-bounded: Both transports over TLS 1.3, two planes split by audience, and every input and wait bounded

- **Status:** 🟢 accepted
- **Date:** 2026-12-07
- **Deciders:** Markus Brigl
- **Applies to:** the OpAMP endpoint and both transports in `crates/fleet-server/src/agent_plane/transport.rs` and `crates/fleet-agent/src/connection/transport.rs`, TLS and the order of the cipher suites of `hivevm_tls::provider()` in `crates/hivevm-tls/src/lib.rs`, `crates/fleet-server/src/listeners/tls.rs` and `crates/fleet-agent/src/connection/tls.rs`, the plaintext rule in `crates/hivevm-transport/src/loopback.rs` and `crates/hivevm-opamp-connect/src/client/connection.rs`, the reconnect delays in `crates/hivevm-transport/src/client/backoff.rs` and `crates/hivevm-opamp-connect/src/client/ws.rs`, the wait an `Unavailable` names in `crates/hivevm-opamp/src/client/protocol.rs`, how every listener binds, serves, chooses its suite, reads a request body or a WebSocket message and writes to a peer in `crates/hivevm-transport/src/server/` (`ServerTls::rustls_config` and `Listener::with_tls` among it) and `crates/hivevm-opamp-connect/src/server.rs` (`serve_socket` with its sends and close frames), how long a WebSocket an Agent, a Client or a Gateway opens to a Server may stay silent in `crates/hivevm-opamp-connect/src/client/ws.rs` (`run`, `run_from` and `serve`), `crates/hivevm-transport/src/client/ws.rs` (the opening, `Silence` and `Liveness`) and the Gateway's upstream pool in `crates/fleet-agent/src/gateway/pool.rs`, the package upload in `crates/fleet-server/src/operator_plane/api.rs` and `crates/fleet-server/src/operator_plane/api/packages.rs`, the package download (`read_chunks`, `admit_download`) and the `Outbound` of the Server's `Session` in `crates/fleet-server/src/agent_plane/transport.rs` and `crates/fleet-server/src/agent_plane/agent_cases.rs`, `crates/fleet-server/src/listeners/listen.rs` and `crates/fleet-server/src/program.rs`, the `rustls` features in `Cargo.toml`, the `listen`, `max_connections`, `max_new_connections_per_sec`, `[rest]`, `[tls]`, `[rest.tls]` and `[agent_rate_limit]` keys of `server.toml` with their parsing, startup checks and warning in `crates/fleet-server/src/config.rs`, `crates/fleet-server/src/trust/sections.rs` and `crates/fleet-server/src/listeners/sections.rs`, the certificates `server pki status` lists and the running Server watches in `crates/fleet-server/src/trust/pki.rs`, `config/server.toml`, the message limit in `crates/fleet-server/src/trust/agent_rate.rs`, `on_message` and `on_unreadable` of the Server's handler, the enrolment refusals in `enrol` of `crates/fleet-server/src/agent_plane/agent_cases.rs`, every `Unavailable` reply in `crates/fleet-server/src/agent_plane/agent_cases.rs`, `crates/fleet-server/src/fleet/session.rs` and `crates/fleet-server/src/fleet/approval.rs`, the `agent_rate.throttled` and `write.stalled` audit events, every outbound connection the Server opens, and every document that names the TLS 1.3 suites or their order, or tells an operator which certificate the Operator plane serves or how a browser or `opamp-fleetctl` trusts it

## Context

A Server, or a Gateway in front of one, names a wait to a Client by `Retry-After` or by the
`retry_info` of an `Unavailable`. Both are whole numbers without an upper bound in the protocol. A
misconfigured Server that names a day would keep every Client that hears it away for a day. The
Client cannot tell such a value from a deliberate one, and a host that stays away is off the
fleet. Clause 4 therefore caps a named wait, so a Client comes back within a bounded time.

A Server instance opens the Agent plane, the Operator plane or both, as its `planes` key names
([SRV-instances-share-one-database](SRV-instances-share-one-database.md)). The listeners
(clause 20), the one place that builds them (clause 21), the drain (clause 23), the two planes of
clause 13 and the handshake deadline of clause 22 therefore concern the planes the instance opens.
Every instance still reads and checks the whole configuration, `[tls]` and `[rest.tls]` included
([SRV-instances-share-one-database §25](SRV-instances-share-one-database.md)), so the clauses on
them hold on every instance.

**Two transports.** The Baseline defines two transports: *"Server implementations SHOULD accept
both plain HTTP connections and WebSocket connections. OpAMP Client implementations may choose to
support either."* The [specification](../SPECIFICATION.md)'s strategy, to implement the protocol
as completely as it allows, turns that into an obligation on both ends. A Server that accepts one
transport locks out half the third-party clients, and a Client that speaks one cannot exercise both
faces of its own Server.

- **Plain HTTP:** the Client POSTs a protobuf `AgentToServer` with
  `Content-Type: application/x-protobuf` and receives a `ServerToAgent`. It polls, by default
  every 30 seconds. The Server MUST honour `Content-Encoding: gzip`. Server-initiated messages
  wait for the next poll.
- **WebSocket:** one persistent connection, either side sends at will, each message a varint
  header plus the protobuf body. It gives the control loop its "within seconds" property, and
  Gateway multiplexing is stated for it
  ([CLT-modes-and-gateway-bounds](CLT-modes-and-gateway-bounds.md)).
- **Detection:** one path (`/v1/opamp`, default port 4320). The Baseline describes the
  `Content-Type` header as how the Server tells the two apart.

**TLS.** TLS is part of the transport. G-17 requires every connection a Client opens to the Server
to be TLS 1.3, with a client certificate in its handshake. The Strategy *Security before
convenience* widens that to every connection that leaves the host, and accepts plaintext on the
loopback alone. Q-1 adds that a configuration breaking this is refused at startup, naming the
setting, and never warned about. The Dev Container
([NUC-container-hides-host-daemon](NUC-container-hides-host-daemon.md)) has neither OpenSSL headers
nor cmake, which rustls backed by `aws-lc-rs` needs.

In this ADR, **LOOPBACK** means the IP literals `127.0.0.1` and `::1`. A host name is never
LOOPBACK, `localhost` included: what it resolves to is a resolver's answer, not the
configuration's.

**The order of the suites.** The specification's threat model counts a recorded connection as
exposed. [`docs/HARDENING.md`](../HARDENING.md) records the move of the link's cryptography to
post-quantum algorithms as **H20**.
[SEC-post-quantum-hybrid](SEC-post-quantum-hybrid.md) decides the key exchange, the first of its
three steps. Clauses 6 to 10 take the symmetric part of the same link: clause 5 fixes the three
TLS 1.3 suites of the `ring` provider, and clauses 6 to 10 fix their order and who applies it.
They remove no suite. Five facts shape the order:

- **Grover's algorithm halves the strength of a key against exhaustive search.** A 128-bit key
  keeps about 64 bits of that strength against a large quantum computer, a 256-bit key about 128.
  AES-256-GCM and ChaCha20-Poly1305 both take a 256-bit key; AES-128-GCM takes a 128-bit one.
- **CNSA 2.0 requires AES-256.** NSA's Commercial National Security Algorithm Suite 2.0 names AES
  with 256-bit keys, by its TLS profile and public summaries; NSA's own documents were not read
  first-hand. The profile is an Internet-Draft from NSA's Center for Cybersecurity Standards. It
  requires a client to offer `TLS_AES_256_GCM_SHA384` first, and a server to select it when the
  client offers it.
- **NIST holds AES-128 to be safe for decades.** Its post-quantum FAQ argues that Grover's search
  parallelizes badly, so the speed-up is far smaller than the square root suggests. NIST asks for
  no move to longer keys today. This is the counterpoint, and it is why AES-128 stays rather than
  being dropped.
- **A rustls server honours the client's order by default.** rustls 0.23.46 picks the first suite
  of the client's list that it supports, unless `ServerConfig::ignore_client_order` is set. The
  first of a third-party client's list is often AES-128. Go's `crypto/tls` offers
  `TLS_AES_128_GCM_SHA256` first on hardware with AES instructions. opamp-go, and the OpenTelemetry
  Collector's OpAMP extension through it, speak Go's TLS. Without a server order, the preference
  would hold only between this project's own two ends.
- **`ring`'s own default list puts AES-256-GCM first, then AES-128-GCM.** A reader could reorder
  the provider's list to the common AES-128-first form, or to `ring`'s, without noticing a loss;
  clause 6 and its test keep the order.

The order costs no dependency. The `post-quantum` feature gates `libcrux-ml-kem` and the ML-DSA
code of `hivevm-pki`, and the order needs neither. So the order holds in every build, with the
feature and without.

**Two audiences.** The Server has two audiences with nothing in common but the process. Agents
connect from the whole estate, hold long-lived WebSocket sessions, speak protobuf, and prove fleet
membership ([SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md)).
Operators and portals connect from a few places, speak JSON over short requests, and act with
authority over every Agent: they read the fleet, rewrite Configurations, and upload and roll out
Packages. One address for both means one exposure, one TLS policy, and one answer to "who may
connect" for two questions with different answers. It also forces client-certificate checks into
route code, since a browser presents none. Beyond the loopback the Server authenticates the
operator's credential on the Operator plane, and the specification counts that credential among
what it protects (Non-Goal *Authorization and multi-tenancy*, *Threats & Forbidden Actions*).

One route crosses that line: the package download. Its path is under `/api/v1`, but its audience
is Agents, and the offered `download_url` is a path the Client resolves against its own OpAMP
endpoint. Where the route is served, and what protects the artifact, is decided by
[PKG-signed-packages-and-delivery](PKG-signed-packages-and-delivery.md).

**Two certificates.** `opamp-fleetctl pki` makes the Agent plane's certificate from the fleet's own
server CA ([OPS-operator-program-fleetctl](OPS-operator-program-fleetctl.md)). The Clients trust
that CA because their `[tls] ca_file` names it. A browser does not, unless the operator imports
the server CA into every browser that opens the UI. In an organization with its own PKI, the UI is
expected to present a certificate from that PKI, which every managed browser already trusts. The
Agent plane cannot take that certificate instead, because every Client trusts the fleet's server
CA and nothing else. One certificate for both planes also puts the key every Client's trust rests
on behind the listener that faces browsers. Both keys live in one process, so a compromise of the
process reaches both. What a second certificate separates is what an operator handles: the PKI's
certificate can be renewed, replaced or handed to the people who run the PKI without touching the
key the fleet trusts. An installation without a second certificate keeps starting unchanged.

**Connection setup.** Message size limits, admission, and on TLS listeners a handshake deadline
bound a connection, but none of these bounds the time before a request exists. A peer can open a
connection, send `GET /v1/opamp HTTP/1.1\r\n` and fall silent. That costs the Server a task and
hyper's read buffer per connection, before any route or credential check runs. hyper 1.x defaults
`header_read_timeout` to 30 s, but the default is inert unless a `Timer` is installed (its
`Time::check` warns and resolves to `None`), and configuring the timeout without a timer panics.
`axum::serve` installs no timer and exposes no builder. `axum_server` 0.9 installs one but turns
the timeout off, and exposes the builder as `axum_server::Server::http_builder()`. A per-request
timeout is the wrong instrument: the three routes that matter (the WebSocket, the download, and
the package upload with its body limit off) are meant to take long, and middleware runs only after
the headers are parsed.

Two more bounds are needed. Nothing else limits how many connections a peer may hold open at once,
and `max_agents` bounds the fleet, not the sockets. The TLS listeners offer `h2` by ALPN, and the
header-read timeout is HTTP/1 only, so an HTTP/2 peer would be bounded by the message size alone.

**The body.** Once the headers are in, the body needs a bound too. A peer can send the headers of
a `POST` and then nothing, or a byte a minute, and hold the connection and its task for as long as
it likes:

- on the Agent plane, which faces the estate, up to `max_message_size_bytes`;
- on the Operator plane up to axum's 2 MiB JSON limit, or `max_package_size_bytes` on the upload;
- on the Gateway endpoint and the Supervisor Endpoint the same as on the Agent plane.

A WebSocket message can be trickled the same way, frame by frame, before it is handed to the
handler. The connection cap bounds how many such peers there are, not how long each one stays. A
deadline is the wrong instrument, since a large upload over a slow link and a long-lived session
are both legitimate. A floor on the pace is not: a body that has started arriving must keep
arriving.

**What a listener writes.** Clauses 21 to 26 bound what a listener reads from a peer; clauses 27
to 33 bound what it writes. The specification counts a member taken over as a peer the Server
bounds, and Q-2 asks that every wait a peer can grow is capped. Two places of the Server wait on a
peer: a response body and a WebSocket send. A peer that reads nothing makes either wait last as
long as its connection.

The Server streams an artifact in chunks of 64 KiB. hyper takes a chunk only when the peer takes
bytes. A download that waits for its peer in a thread of tokio's blocking pool holds that thread,
the chunks it read ahead, and an open store reader. The Server's runtime is built with tokio's
defaults, so the pool holds 512 threads. Over HTTP/2 one connection carries 100 streams
(clause 26). About six connections would therefore take the whole pool. Then every other
`spawn_blocking` of the process waits: the password hashes of the Operator plane, the package
uploads, and the reads of other instances' commits.

The read bounds miss this wait:

- the pace floor of clause 24 judges what arrives, not what leaves;
- the connection cap of clause 25 bounds the connections, not the streams on each;
- the HTTP/2 keep-alive of clause 26 ends a peer that stops reading the socket, since its pings go
  unanswered too. It misses a peer that answers pings and keeps a stream's flow-control window at
  zero. It misses every HTTP/1.1 download;
- the download's rate limit of clause 45 bounds how often a member starts a download, not how many
  it holds at once.

hyper 1.13 polls a response body only when it has room for the next frame:

- over HTTP/1.1, the dispatcher stops polling the body once its write buffer is full. That buffer
  holds 417 792 bytes by default (`DEFAULT_MAX_BUFFER_SIZE`);
- over HTTP/2, `PipeToSendStream` keeps the chunk it polled until the stream's window opens. It
  polls nothing else of the body meanwhile. It watches only for the peer's `RST_STREAM`.

So an error the body would yield never reaches hyper while the peer takes nothing. A bound on a
stalled response must act from outside hyper's poll. A per-chunk deadline in a thread that fills a
channel frees that thread. It leaves the chunks in the channel, since their receiver sits in the
body hyper does not poll.

A floor alone does not free the pool. A thread per download that waits on the peer stays held for
as long as the peer keeps any pace above a floor. At 64 KiB a minute, a download of 100 MiB takes
about 27 hours. Six connections at that pace would hold the pool for a day. A bound on the pace
limits what a stalled peer holds. Only a download that holds no thread while it waits keeps the
pool free.

The session loop `serve_socket` in `crates/hivevm-opamp-connect/src/server.rs` sends each reply and
each message sent unasked through `send_framed`. It sends four close frames itself: `1001` at a
shutdown, `1008` below the pace, `1009` past the limit, and an ended outbound side's close. A peer
that sends reports and reads nothing fills its TCP receive window. Each send then waits for as
long as the connection stays open. While a send waits, the loop polls nothing else:

- the pace check of clause 24 stops;
- the `Guard`, which ends a session on revocation or expiry
  ([SEC-admission-bootstrap-ca-optional §32](SEC-admission-bootstrap-ca-optional.md),
  [SEC-admission-bootstrap-ca-optional §33](SEC-admission-bootstrap-ca-optional.md)), runs only
  inside `next_push`;
- `next_closing` stops, so only the drain's cut of clause 23 would end such a session.

Unbounded, such a peer keeps its place of the connection cap and stays counted as connected, and a
revoked certificate's session is never ended.

`Outbound::cut` ends a send from outside: `send_or_cut` races a send against it. The Gateway
implements `cut` and ends a downstream peer whose queue fills
([CLT-modes-and-gateway-bounds §34](CLT-modes-and-gateway-bounds.md)).
Clauses 34 to 40 end a peer that falls silent, not a send that waits; clauses 27 to 33 bound such
a send on the listeners `hivevm-transport` serves.

A deadline does not fit a send. The Server's message limit is 64 MiB by default. A deadline long
enough for such a message over a slow link leaves a stalled send in place for minutes. A shorter
one refuses a legitimate message. For the same reason, clause 24 chose a floor over a deadline per
body.

The Client cuts its own download below 64 KiB/s after a grace of 60 seconds
([PKG-resume-bound-counts-waits §8](PKG-resume-bound-counts-waits.md)). That floor judges the
Server's speed for the Client. The Server's floor judges the peer's, and holds for every peer of
every listener. The read floor of clause 24, 64 KiB within every 60 seconds, is the Server's own
judgement of a peer. The same floor for both directions is one rule to state, test and reason
about.

The listener already tells the application of each connection it answers past its cap, with the
peer address and certificate (`answering_past_the_cap`). The Server records each refusal in its
audit record, aggregated by event and peer address
([SEC-audit-records-chained §4](SEC-audit-records-chained.md)). The Server has no metrics of
its own. Its audit record is where a refusal is counted.

The endpoint sends a close frame of its own at a shutdown, below the read floor, past the limit,
and when a revocation or an expiry cuts the session. A socket dropped while the peer still sends
is reset, and the peer then reads the reset instead of the close. RFC 6455 has a server close the
connection after the closing handshake, or after a time. A peer that keeps sending after the close
would otherwise hold its connection as long as it likes.

The words "nothing has a deadline" of clause 24 stand beside clauses 27 to 33, since a floor is no
deadline.

**A silent Server.** An Agent learns that its Server is gone when its connection closes.

- A Server killed by its kernel resets its connections, and its Agents reconnect as clause 4 says.
- A Server whose host loses power, whose process is frozen, or which a partition cuts off sends
  nothing and closes nothing. The Agent's heartbeats go into its socket's send buffer. The kernel
  retransmits them until it gives up: at Linux's default `tcp_retries2` of 15, after about fifteen
  minutes.
- A frozen process is worse. Its kernel keeps acknowledging what arrives until the receive buffer
  is full, so TCP sees nothing wrong at all.

G-20 asks that every Agent of a lost instance be connected to another within its lease time and
two heartbeat intervals, 90 seconds at the defaults. Q-2 asks that every wait and every queue a
peer can grow be capped. A connection on which a peer sends nothing is such a wait. The messages
a peer sends ahead of their answers form such a queue.

Without a bound of its own, nothing ends such a connection. The WebSocket driver of
`crates/hivevm-opamp-connect` sends a routine report per Agent every heartbeat interval and waits
for nothing. The Gateway's upstream pool forwards what its Agents send and waits for nothing either.
Opening a connection needs a bound too: a TCP connection that a frozen process's kernel accepted, or
that a balancer still sends to, waits for a TLS answer that never comes. Plain HTTP is bounded
already: every exchange has `HTTP_TIMEOUT`, 30 seconds.

Every conforming peer answers a WebSocket ping: RFC 6455 says an endpoint that receives a Ping must
send a Pong. It needs nothing of OpAMP. So it holds against any Server the `hivevm-opamp-connect`
crate talks to, with heartbeats or without. It also holds on a Gateway's pool connection, which
carries other Agents' reports and has no heartbeat of its own. The Server's rate limit counts
messages handed to its handler (clause 43). Its pace floor judges data frames (clause 24). A ping
is neither.

The heartbeat interval is the operator's measure of how often an Agent is heard from, and G-20 is
stated in it. A bound that follows it keeps the failover inside G-20 whatever the operator sets. It
costs one ping per connection per interval at most, since anything that arrives counts.

The driver's crate, `hivevm-opamp-connect`, carries the application's version, below 1.0
([DEV-crates-cut-by-concern §1](DEV-crates-cut-by-concern.md)). A new field on its public
settings would break its interface. The heartbeat is already a field of the driver's settings.

**An admitted peer's rate.** Admission on the Agent plane ends at the handshake
([SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md)). From there on,
none of these bounds how many messages an admitted peer sends:

- the connection cap (clause 25) bounds sockets;
- the message size limit (clause 3) bounds each message;
- the pace floor (clause 24) bounds how slowly a message may arrive;
- the throttle of failed admissions
  ([SEC-admission-bootstrap-ca-optional §19](SEC-admission-bootstrap-ca-optional.md)) counts
  failures per peer address, and a member never fails.

None of them bounds how often. One WebSocket session can send a full report as fast as the Server
decodes it. Each report takes the fleet lock, may write the Agent's record
([SRV-fleet-record-agents-hosts](SRV-fleet-record-agents-hosts.md)), may compose an offer, and may
ask for a certificate to be signed. A plain-HTTP poller can do the same with one request per
message. The package download route is the Agent plane's other member route, and it costs more:
each request scans the fleet under its lock to find an Agent the artifact is offered to
([PKG-signed-packages-and-delivery](PKG-signed-packages-and-delivery.md)).

The specification holds that no vulnerability can be ruled out (Strategy *Security before
convenience*). A host taken over, or a Client with a bug that loops, is still a member, and
without a bound it can take the Server's time from every other Agent. Q-2 asks that untrusted
input be bounded, and an admitted peer's message is still input from the network.

Forces that shape the rate limit:

- **The host is the unit admission knows.** A certificate names the host it was issued to as
  `urn:opamp-fleet:host:<id>`
  ([SEC-enrolment-bootstrap-or-token §17](SEC-enrolment-bootstrap-or-token.md)).
  `instance_uid` is self-asserted
  ([SEC-admission-bootstrap-ca-optional §12](SEC-admission-bootstrap-ca-optional.md)), so a limit
  keyed on it alone binds nothing: a peer chooses a new uid for each message. A certificate an
  operator provisioned outside the CSR flow names no host until it is first renewed. It is still
  one certificate, told apart by its issuer and serial (`CertId` in
  [`revocation.rs`](../../crates/fleet-server/src/trust/revocation.rs)).
- **A Gateway carries other hosts' Agents.** Behind a marked Gateway every Agent arrives under the
  Gateway's certificate
  ([SEC-admission-bootstrap-ca-optional §11](SEC-admission-bootstrap-ca-optional.md),
  [CLT-modes-and-gateway-bounds](CLT-modes-and-gateway-bounds.md)). A per-host limit there would put
  a whole site under one host's budget. A per-uid limit alone bounds nothing, because a downstream
  peer can cycle uids. The Gateway's `max_carried_agents` does not stop that either: it bounds one
  downstream connection, and a plain-HTTP downstream exchange is a connection of its own
  ([`gateway/mod.rs`](../../crates/fleet-agent/src/gateway/mod.rs) creates a `Downstream` per
  exchange).
- **The protocol has one retryable refusal.** `ServerErrorResponseType` has three types. Only
  `UNAVAILABLE` tells the Agent to retry, and `RetryInfo.retry_after_nanoseconds` says when.
  - On a WebSocket, the Baseline's *Throttling* section says a Server that cannot process an
    `AgentToServer` message *"SHOULD respond with an ServerToAgent message"* whose
    `error_response` type is `UNAVAILABLE`, and that *"The Client SHOULD disconnect, wait, then
    reconnect again"*.
  - On plain HTTP the Server *"MAY return HTTP 503 … or HTTP 429"* with `Retry-After`, a header
    that *"SHOULD be used only for the client's attempts to reconnect"*.
  - *"The minimum recommended retry interval is 30 seconds."*
  - This Server answers `Unavailable` with a `retry_info` of 30 s (`RETRY_AFTER` in
    [`fleet/approval.rs`](../../crates/fleet-server/src/fleet/approval.rs)) in four places besides
    the rate limit: at the Agent-record ceiling, when the enrolment queue is full, when no
    enrolment window is open
    ([SRV-state-stores-contract-pair §8](SRV-state-stores-contract-pair.md)), and
    when the audit record holds back a CSR
    ([SEC-audit-records-chained](SEC-audit-records-chained.md)).
- **The Client honours `Unavailable` on both transports.**
  [`hivevm_opamp::client::protocol`](../../crates/hivevm-opamp/src/client/protocol.rs) turns it into
  a wait, the `retry_info` or 30 s without one.
  - On a WebSocket the Client closes the connection, waits, and reconnects with a full report from
    every Agent it carries ([`ws.rs`](../../crates/hivevm-opamp-connect/src/client/ws.rs)).
  - On plain HTTP it waits and resumes its routine reports
    ([`http.rs`](../../crates/hivevm-opamp-connect/src/client/http.rs)).
- **A refused message loses nothing.** The Server detects a gap in `sequence_num` and answers the
  next message it processes with `ReportFullState` (`fleet/session.rs`). The Baseline's *Retrying
  Messages* section lets a Client keep one up-to-date message of each kind rather than a queue.
- **A reply reaches an Agent only when it carries that Agent's `instance_uid`.** This project's
  Client routes every reply by that field and drops one without it, on every connection
  (`Engine::handle` in [`engine.rs`](../../crates/fleet-agent/src/engine.rs)). A Gateway drops one
  too ([CLT-modes-and-gateway-bounds](CLT-modes-and-gateway-bounds.md),
  [`pool.rs`](../../crates/fleet-agent/src/gateway/pool.rs)). An `Unavailable` reply built
  without an `instance_uid` reaches no Agent, and the Client never waits as told.
- **A host speaks for at most 256 Agents**
  ([SEC-enrolment-bootstrap-or-token §17](SEC-enrolment-bootstrap-or-token.md)),
  and after a reconnect the Client sends one full report for each of them. At the Baseline's 30 s
  heartbeat or poll, 256 Agents send about 8.5 messages a second.
- **Refusals already have a bounded record.**
  [SEC-audit-records-chained §4](SEC-audit-records-chained.md) writes at most ten refusals
  of one event per peer address and second, and counts the rest. It counts every decision whose
  entry could not be queued in the next entry's `unrecorded_before`.

## Decision

We will carry OpAMP over both transports and TLS 1.3 alone, on two planes split by audience, and
bound every read, write, silence and named wait.

- Both ends implement both OpAMP transports over rustls with the `ring` provider and TLS 1.3
  alone.
- Every build orders the suites AES-256-GCM, ChaCha20-Poly1305, AES-128-GCM, and every listener
  chooses by that order.
- Plaintext is accepted only on LOOPBACK.
- The Server serves two TLS listeners split by audience: an Agent plane and an Operator plane.
- The Operator plane listens on the loopback by default and may serve a certificate of its own.
- Each instance opens the planes it names.
- One place builds each listener. It bounds connection setup, the number of connections, HTTP/2,
  and the pace of every request body and WebSocket message.
- A listener holds what it writes to a peer to the read floor, and ends a connection that falls
  below it.
- The end that opened a WebSocket to a Server ends it once nothing has arrived on it for one
  heartbeat interval. It sends a ping when nothing has arrived for half an interval, and
  reconnects as after a lost connection. The end that listens answers a ping while it handles a
  message.
- Token buckets limit what an admitted peer sends on the Agent plane.
- The Client caps every wait a Server names to it.

*The transports*

1. **One endpoint, both transports, detected per request.** The Server serves `/v1/opamp` on its
   Agent plane.
   - A WebSocket upgrade (`GET`) starts the WebSocket transport.
   - A `POST` carrying `Content-Type: application/x-protobuf` is one plain-HTTP exchange.
   - A `POST` without that type is answered `415`.

   Both transports hand every decoded report to the same processing, so transport is carriage,
   never semantics.

2. **The Client selects the transport by its endpoint's scheme.** `ws://` and `wss://` are
   WebSocket, `http://` and `https://` are polling. Any other scheme fails at startup. The Client
   accepts `ws://` and `http://` only when the endpoint's host is LOOPBACK. Any other host fails at
   startup with a message naming the endpoint. The default endpoint is
   `wss://127.0.0.1:4320/v1/opamp`, so WebSocket over TLS is the default: it is the only transport
   that delivers Server-initiated changes without polling latency.
   - `poll_interval_secs` (default 30) governs polling.
   - `heartbeat_interval_secs` (default 30) governs WebSocket. `0` disables heartbeats and
     undeclares `ReportsHeartbeat`.
   - A heartbeat the Server offers replaces both
     ([SEC-connection-settings-never-plaintext](SEC-connection-settings-never-plaintext.md)).

3. **Gzip and a message size limit on both transports.** The Server accepts gzip request bodies
   (a Baseline MUST). It enforces `max_message_size_bytes` (default 64 MiB, `0` refused at
   startup) in both directions and on both transports, applied after decompression:
   - an oversized request is answered `413` on plain HTTP;
   - an oversized message closes a WebSocket with `1009`;
   - an oversized reply is discarded rather than sent.

   The shared helpers that implement this live in `crates/hivevm-opamp`,
   `crates/hivevm-opamp-connect` and `crates/hivevm-transport`
   ([DEV-communication-in-shared-libraries](DEV-communication-in-shared-libraries.md)).

4. **Reconnection belongs to the Client's transport layer, and a fleet comes back spread out.**
   - The first reconnect after an established connection is lost — cut, or closed by a Server
     that shuts down — waits a delay drawn uniformly over `[0, 30 s)`. A failed attempt after it
     is retried with exponential backoff from one second, capped at one minute, with equal
     jitter. The Baseline asks for jitter so that the whole fleet does not hit a restarted Server
     on the same instants. The first draw starts at zero, unlike the equal jitter of the later
     steps. That jitter's floor would put a whole fleet into the same half second after a
     restart. Thirty seconds is the default heartbeat interval, and an Agent whose connection
     dropped alone waits 15 seconds on average.
   - The Server completes at most `max_new_connections_per_sec` (default 200) new Agent-plane
     connections a second, each a full TLS 1.3 handshake and admission; that is the rate it must
     absorb. It counts connections, not requests, so the routine polls of a large fleet are never
     refused. A connection past it completes its handshake and is offered HTTP/1.1 alone. Every
     request on it, a WebSocket upgrade before it completes, is answered `503`. The answer carries
     a `Retry-After` of whole seconds drawn uniformly from 1 to 30, and the connection is then
     closed. HTTP/2 has no way to close a connection after one answer, and a pooled one would be
     refused for as long as it lived. The refused peers come back spread rather than together. A
     fleet of more than 6 000 Agents meets the bound after a restart, and its `Retry-After`
     spreads it further. The bound limits the admissions, not the handshakes: a refused
     connection still costs one.
   - The Client honours `Retry-After` on a refused upgrade as it does on plain HTTP. A `429` or
     `503` waits the `Retry-After` it carries, or the next backoff step when it carries none,
     whichever is longer.
   - The Client must cap every wait a Server or a Gateway names at 300 seconds. The cap holds for
     a `Retry-After` and for the `retry_info` of an `Unavailable`, on both transports and in the
     Gateway's upstream pool. The backoff step stays the floor of a wait.
   - After a reconnect the Client sends a full status report. The Server keys no state on the
     connection ([CLT-modes-and-gateway-bounds §3](CLT-modes-and-gateway-bounds.md)).

*TLS 1.3, its suites, and plaintext*

5. **TLS is TLS 1.3 alone, on rustls with the `ring` provider, everywhere; no OpenSSL, no system
   TLS library.** `reqwest` requires the `tls12` feature of `rustls`, so the code holds the floor
   where it builds every configuration rather than in the build.
   - `hivevm_tls::provider()` is the `ring` provider with the three TLS 1.3 suites and nothing
     else: `TLS13_AES_256_GCM_SHA384`, `TLS13_CHACHA20_POLY1305_SHA256` and
     `TLS13_AES_128_GCM_SHA256`, in the order of clause 6.
   - In a build with `post-quantum`, the provider also offers the hybrid key exchange group
     X25519MLKEM768 first, with ML-KEM-768 from `libcrux-ml-kem`
     ([SEC-post-quantum-hybrid §11](SEC-post-quantum-hybrid.md)). `ring` provides
     every other group.
   - In a build with `post-quantum`, the provider also verifies and signs ML-DSA-65 with `ml-dsa`
     ([SEC-post-quantum-hybrid §32](SEC-post-quantum-hybrid.md)). `ring` makes and
     checks every other signature.
   - Every rustls configuration of both ends is built from it with the protocol versions pinned
     to TLS 1.3
     ([DEV-communication-in-shared-libraries](DEV-communication-in-shared-libraries.md)).
   - Each binary installs it process-wide at startup, and every `reqwest` client is built with a
     minimum of TLS 1.3.
   - This covers every connection: OpAMP, the REST API, downloads, mirrors, own telemetry and the
     Server's connections to its stores.
   - `axum-server` (`tls-rustls-no-provider`) terminates TLS on the Server, `tokio-tungstenite`
     (`rustls-tls-webpki-roots`) carries `wss://`, and `reqwest` (`rustls-no-provider`, `gzip`)
     carries `https://`. The `*-no-provider` features keep `aws-lc-rs` out of the build, so a
     missing provider is an error, never a silent fallback.
   - Without `[tls] ca_file` a Client trusts the built-in webpki roots on `wss://` and the
     platform's trust store on `https://`, the default `reqwest` takes. With it, that bundle
     replaces both, so self-signed installations work. Trust is the operator's file, never a
     Server's instruction.

6. **The suite order is AES-256-GCM, then ChaCha20-Poly1305, then AES-128-GCM.**
   - `hivevm_tls::provider()` must list `TLS13_AES_256_GCM_SHA384`,
     `TLS13_CHACHA20_POLY1305_SHA256` and `TLS13_AES_128_GCM_SHA256`, in this order.
   - The two suites with a 256-bit key stand before the one with a 128-bit key.
   - AES-256-GCM stands first, because CNSA 2.0 names it and ChaCha20-Poly1305 is not in CNSA 2.0.

7. **The suite order holds in every build.** The `post-quantum` feature must not change it.

8. **A listener chooses the suite by its own order.**
   - `Listener::with_tls` must set `ignore_client_order` on every configuration it is handed, so
     every TLS listener holds it by construction.
   - `ServerTls::rustls_config` must set it too, so its configuration says what the listener does.
   - So a Server plane and a Gateway take AES-256-GCM from every client that offers it, whatever
     order the client gives.
   - A client that offers no AES-256-GCM takes ChaCha20-Poly1305 when it offers it, and AES-128-GCM
     otherwise.

9. **Every suite stays.** A peer that offers only AES-128-GCM, or only ChaCha20-Poly1305, must
   still connect. Clauses 6 to 8 remove no suite of clause 5.

10. **As a client, this project offers the order and leaves the choice to the server.** Every
    rustls client configuration built from the provider offers it, `reqwest`'s included. A
    third-party server that honours the client's order takes AES-256-GCM. One that applies its
    own order takes what that order gives.

11. **Plaintext on LOOPBACK alone, refused at startup elsewhere.** A listener without TLS is
    accepted only on a LOOPBACK address. `hivevm-transport`'s `Listener::serve` refuses a plaintext
    listener on any other address, and `hivevm_opamp_connect::client` refuses `ws://` or `http://`
    to any other host. Each end refuses such a configuration at startup with a message naming the
    setting. It never warns and continues.

12. **The Server dials only what its configuration names, for a purpose an ADR in force decides,
    over TLS 1.3.** Each outbound connection runs over the provider of clause 5. Plaintext goes
    only to a loopback endpoint the configuration names. The ADRs in force give the Server three
    such purposes:
    - the S3 store ([SRV-state-stores-contract-pair §17](SRV-state-stores-contract-pair.md));
    - the PostgreSQL store
      ([SRV-state-stores-contract-pair §24](SRV-state-stores-contract-pair.md));
    - the audit export ([SEC-audit-records-chained §15](SEC-audit-records-chained.md)).

    The Server sends no request for a package anywhere
    ([PKG-signed-packages-and-delivery §4](PKG-signed-packages-and-delivery.md)). This clause and
    clause 5 bind the Server's own code. A library the operator has the Server load opens what its
    own configuration names, over its own stack. The ADR that has the Server load it decides
    whether it may.

*The two planes*

13. **Two planes, each on a listener of its own, split by audience rather than by path.**

    | Plane | Key | Default | TLS | Serves |
    |---|---|---|---|---|
    | Agent | `listen` | `127.0.0.1:4320` | always | `/v1/opamp`, the package download route, and the Gateways' revocation list ([SEC-admission-bootstrap-ca-optional §34](SEC-admission-bootstrap-ca-optional.md)) |
    | Operator | `[rest] listen` | `127.0.0.1:4321` | always | `/api/v1/…`, `/api/v1/openapi.json`, `/api/v1/docs` with its vendored Redoc bundle, and the bundled UI at `/` |

    The bundled UI is the rudimentary one the specification's Non-Goal *Shipping a production UI*
    leaves to the Server. The Agent plane listens on LOOPBACK by default. Serving the estate is one
    deliberate line in `server.toml`, together with the TLS material it needs. `[rest]` is a table
    so that the plane's own settings live inside it: its authentication
    ([SEC-admission-bootstrap-ca-optional §13](SEC-admission-bootstrap-ca-optional.md)) and its
    connection cap. Unknown keys are refused as everywhere
    ([DEV-programs-on-tokio-and-axum](DEV-programs-on-tokio-and-axum.md)). The router is
    split accordingly: `fleet_server::agent_app(state, admission)` and
    `fleet_server::operator_app(state, auth)`.

14. **The Operator plane is loopback by default.** Its reachability is its first protection; a
    network-open default would export the fleet's full control surface. Reaching it from elsewhere
    takes one deliberate line in `server.toml`, or an SSH tunnel. It serves TLS with the material
    clause 15 gives it, on every address. Off LOOPBACK it requires authentication as
    [SEC-admission-bootstrap-ca-optional §13](SEC-admission-bootstrap-ca-optional.md) states. A
    Server lacking it is refused at startup.

15. **`[tls]` is required and serves the Agent plane, and the Operator plane too unless
    `[rest.tls]` is present.**
    - `[tls] cert_file` and `key_file` serve the Agent plane, with ALPN `h2` and `http/1.1`.
    - A Server without `[tls]` is refused at startup with a message naming the section.
    - `[tls] client_ca_file` applies to the Agent plane alone, and what it requires is decided by
      [SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md).
    - Without `[rest.tls]`, the Operator plane serves `[tls] cert_file` and `key_file` as well,
      with the same ALPN.

16. **`[rest.tls]` holds `cert_file` and `key_file`, both required, and nothing else.**
    `cert_file` is a PEM chain, the leaf first and any intermediates after it. `key_file` is its
    PEM private key. A `client_ca_file` or any other key in the section fails at startup: the
    Operator plane asks for no client certificate. The Operator plane serves the pair with ALPN
    `h2` and `http/1.1` and TLS 1.3 alone, as clause 5 decides for every listener.

17. **The `[rest.tls]` pair is checked at startup as `[tls]`'s is.** Each of the following refuses
    the start with a message naming the file:
    - a file that cannot be read;
    - a `cert_file` with no certificate;
    - a `key_file` with no usable private key;
    - a key that does not match the certificate.

    The Server checks nothing else about the certificate: not its names, not its issuer, and not
    its naming. The operator's PKI answers for those.

18. **A new `[rest.tls]` certificate takes effect when the Server restarts.** The Server reads the
    files once, at startup. Replacing them changes nothing that is served until the next start.

19. **`[rest.tls] cert_file` is a certificate the Server depends on.** `server pki status` lists
    it. The running Server warns before it ends, at startup and daily, under the expiry rule of
    [OPS-operator-program-fleetctl](OPS-operator-program-fleetctl.md). A file named in both
    `[tls]` and `[rest.tls]` is listed once.

20. **The listeners of the planes an instance opens; colliding addresses and a failed bind fail
    at startup.** There is no single-port mode.
    - An instance opens one listener for each plane it opens, and no other
      ([SRV-instances-share-one-database §22](SRV-instances-share-one-database.md)). An instance
      that opens both planes opens two listeners.
    - The Server refuses at load the same port on the same address, or on an address that covers
      every interface (`0.0.0.0:4320` and `127.0.0.1:4320`). Its message names both keys.
    - Every listener the instance opens is bound before any serves, and a bind failure names the
      plane.

*What a listener reads*

21. **Every plane's server is built in one place, and 30 seconds bound the time to a
    connection's first request and to each HTTP/1 header read.** `listen::plane` serves each
    plane an instance opens on `hivevm_transport::server::listen`
    ([DEV-communication-in-shared-libraries](DEV-communication-in-shared-libraries.md)), which
    serves plain and TLS through `axum_server`. Its `bounded` sets `HEADER_READ_TIMEOUT`, 30 seconds
    and hyper's own default, in two places on every listener:
    - as the HTTP/1 `header_read_timeout`, with `hyper_util::rt::TokioTimer` installed on the
      HTTP/1 builder;
    - as `axum_server`'s `first_request_timeout`, which bounds the time to a connection's first
      request. That time counts from the connection, or from the end of the TLS handshake on a
      TLS listener.

    `axum_server` 0.9 installs a timer itself but turns the header-read timeout off. So the
    listener sets the timer and both timeouts, and rests on no default of the library. The
    timeout is a setting of the listener, `with_header_read_timeout`, so a test can drive it short.
    `hyper-util` is a dependency of `hivevm-transport`'s `server` feature for this.

22. **The TLS handshake deadline is stated, not inherited.** `TLS_HANDSHAKE_TIMEOUT` is 10 seconds
    on the acceptor of each plane the instance opens. It is `axum_server`'s default value, named in
    this code so that it reads as a decision.

23. **Shutdown is one bounded drain for the planes an instance opens.** Their listeners share one
    `Handle`. A stop closes every listener the instance opens at once. It tells each WebSocket
    session to close at an instant drawn uniformly over `drain_secs`
    ([SRV-instances-share-one-database §3](SRV-instances-share-one-database.md)). Whatever has
    not ended 2 seconds after that window is cut. The Agent-record flush of
    [SRV-fleet-record-agents-hosts](SRV-fleet-record-agents-hosts.md) runs afterwards.

24. **No request timeout, but a floor on the pace of every body and every message; no
    `tower-http`, no `server.toml` key for these bounds.**
    - The long routes stay long: nothing has a deadline. This clause does not bound a connection
      with nothing in flight, such as an idle WebSocket session between messages or a keep-alive
      connection between requests.
    - A request body begins when its headers end, and a WebSocket message with its first byte.
      From then on it must deliver at least `MIN_PACE_BYTES` (64 KiB) within every `PACE_WINDOW`
      (60 s), or have ended. Each window is measured from the end of the one before. A body
      announced in the headers but never sent is therefore bounded as one that stops.
    - A body that falls behind is answered `408`, and whatever was staged from it is removed. A
      WebSocket message that falls behind closes its connection with `1008`.
    - The floor holds on every listener `hivevm-transport`'s server serves: the Agent plane, the
      Operator plane, the Gateway endpoint and the Supervisor Endpoint. It holds for every route,
      the package upload included, and on both HTTP versions.
    - The two values are named constants, the same everywhere. A knob is added when an
      installation needs a value other than these, not before.

25. **A connection cap per plane.** `max_connections` caps the Agent plane (default 10 000) and
    `[rest] max_connections` the Operator plane (default 256). `0` is refused at startup.
    - The accept loop of `hivevm-transport`'s listener applies the cap. A connection past the cap
      is closed on accept, before the TLS handshake, while the connections already established
      keep working.
    - A fleet larger than the default raises the key together with the process's file-descriptor
      limit.
    - Where several instances serve one fleet
      ([SRV-instances-share-one-database](SRV-instances-share-one-database.md)), each
      connection cap counts the connections of one instance. `max_agents` counts the Agent records
      stored, for the whole fleet. A fleet with more connections than one instance's cap is spread
      over enough instances, or the cap is raised.

26. **HTTP/2 is bounded on every listener.** `hivevm-transport`'s listener sets the HTTP/2 builder
    of every listener it serves, so every TLS listener, where ALPN offers `h2`, carries the bounds.
    - `H2_MAX_CONCURRENT_STREAMS` is 100 per connection.
    - A keep-alive ping is sent every `H2_KEEP_ALIVE_INTERVAL` (30 s).
    - A peer that leaves one unanswered for `H2_KEEP_ALIVE_TIMEOUT` (20 s) is dropped.

    They are named constants, not keys, as clause 24 states for the HTTP/1 bound.

*What a listener writes*

27. **The write floor.**
    - The listener judges a write while the peer has bytes waiting for it. These are:
      - a frame of a response body that hyper holds, one held for HTTP/2 flow control included;
      - a WebSocket message or close frame being sent.
    - From the first such byte, the peer must take at least `MIN_PACE_BYTES` (64 KiB) within every
      `PACE_WINDOW` (60 s) of waiting.
    - A window passes only when the peer took that many bytes in it. What the peer took before the
      first such byte does not count.
    - A window with nothing left waiting has no running clock, so it is not judged.
    - Each window is measured from the end of the one before. What a window takes beyond the floor
      does not carry over.
    - A window counts only the time in which bytes wait for the peer. Its clock pauses while a
      response body waits on its own source, and runs again when the body has a frame. The source
      is the store, the disk or the handler, and the floor judges the peer.
    - A body that waits on its source before every chunk is therefore judged by the time it waits
      for its peer.
    - The floor reuses the two constants of clause 24.
    - No constant of its own and no configuration key sets it. `with_pace` drives both floors in a
      test.
    - The floor holds on every listener where the read floor holds, on both HTTP versions.

28. **A write below the floor ends its connection.**
    - The listener must end a connection whose response body falls below the floor. It must do so
      while hyper does not poll the body.
    - Over HTTP/2 the listener ends the whole connection, every stream on it included.
    - Ending the connection drops each body on it, the chunks each holds and each store reader.
    - The endpoint must end a WebSocket session whose send falls below the floor. It sends no
      further close frame, since the peer takes none.

29. **A download holds no thread while it waits for the peer.**
    - The Server reads an artifact one chunk of 64 KiB at a time, when the response asks for the
      next chunk.
    - A read must hold a thread of the blocking pool only while it reads that chunk from the store.
    - A response must hold at most one chunk the Server has read and hyper has not taken.
    - The store's reader stays open until the response ends.

30. **Every send of a WebSocket session races the cut.**
    - The endpoint must race every send of `serve_socket` against `Outbound::cut`. This covers each
      reply, each message sent unasked, and each close frame: `1001`, `1008`, `1009` and the close
      of an ended outbound side.
    - The Server's `Session` must implement `cut`. It resolves when its `Guard` trips on a
      revocation or an expiry.
    - The Server records that end as `next_push` records it, as event `session.ended`.
    - A revocation or an expiry therefore ends a session while a send waits.
    - A session that waits in a send at a shutdown ends by the floor or by the drain's cut of
      clause 23, whichever comes first.
    - The read floor judges the peer from the end of a send, as it does after any busy turn of the
      loop.

31. **Each cut below the write floor is logged and recorded.**
    - The listener logs a warning for each cut of clause 28. The warning names the peer address
      and whether a response or a WebSocket send fell below the floor.
    - The listener tells the application of each such cut, with the peer address and certificate.
      This is a setting of the listener, beside `answering_past_the_cap`.
    - The Server records each cut on its listeners as a refusal in its audit record, as event
      `write.stalled` with outcome `cut`.
    - The entry carries the peer address, the plane, and `write`: `response` or `websocket`. For a
      member it carries `host`, or `serial` and the CA role, as clause 48 states.
    - The entries are aggregated under
      [SEC-audit-records-chained §4](SEC-audit-records-chained.md). A cut never waits for its
      entry.

32. **A blocked writer is woken as finely as the floor judges.**
    - The listener must set `TCP_NOTSENT_LOWAT` on every connection it holds, to `MIN_PACE_BYTES`.
    - It sets the option where `socket2` offers it without unsafe code: on Linux.
    - A socket that refuses the option is logged at debug level and kept.

33. **After its close frame, the endpoint reads on for a bounded time.**
    - The endpoint ends its side and discards what the peer still sends.
    - It drops the socket once the peer ends its side, after `CLOSE_DRAIN_BYTES` (4 MiB), or after
      `CLOSE_DRAIN_TIME` (1 s).
    - A cut of clause 30 that ended the session does not shorten this drain.

*A silent WebSocket*

34. **Anything that arrives counts.** This holds on a WebSocket an Agent, a Client or a Gateway
    opened to a Server.
    - A message, a pong, a ping or a close from the Server is a sign of life. The bounds run from
      the last one.
    - A ping goes out only when nothing has arrived for half an interval. At most one goes out
      until something arrives.
    - Its pong gets the rest of the interval from the moment the ping went out. So an end that was
      busy with its own work, reading nothing meanwhile, does not take its own delay for the
      Server's silence.

35. **The silence bound is the heartbeat interval.**
    - Without a heartbeat (`heartbeat_interval_secs = 0`, or no heartbeat in the driver's
      settings), the bound is 30 seconds, the default interval.
    - No key sets the bound apart from the heartbeat.

36. **Opening a WebSocket is bounded too, address by address.**
    - Resolving the endpoint's name gets one interval.
    - The opener then tries each address the name resolves to in turn, in the resolver's order.
      The TCP connection, the TLS handshake and the upgrade to one address together get one
      interval.
    - The TLS server name and the `Host` header stay the name.
    - An address not reached within its interval gives way to the next. So does an address whose
      TCP connection, TLS handshake or I/O fails.
    - An HTTP answer to the upgrade ends the attempt as it is. The first address that opens a
      WebSocket ends it too.
    - This holds wherever a WebSocket is opened: by the driver, by the Gateway's pool, and by the
      probe of an offered endpoint.
    - Through a proxy, the Client resolves the proxy's name, not the endpoint's. The bounds then
      hold for each address of the proxy
      ([CLT-proxy-tunnel-in-fleet-transport §6](CLT-proxy-tunnel-in-fleet-transport.md)).
    - An attempt that reaches no address fails with the last address's failure. It is retried with
      the next backoff step.

37. **A connection ended for silence is a lost one.**
    - The driver logs that nothing arrived, with the bound. It reconnects after the delay that
      clause 4 draws over `[0, 30 s)`.
    - The Gateway's pool marks the connection gone. Its Agents are placed anew at their next report
      ([CLT-modes-and-gateway-bounds §9](CLT-modes-and-gateway-bounds.md)).

38. **Nothing at the TCP level.** The code must set no TCP keepalive and no TCP user timeout.

39. **No existing interface changes for the silence bounds.**
    - No public function or setting of the driver's crate, `crates/hivevm-opamp-connect`, changes.
      The bounds come from the heartbeat already in the settings.
    - `hivevm_transport::client::ws::Silence` and `hivevm_opamp_connect::client::ws::silence_of`
      are public, so that the Gateway's pool derives the same bounds.
    - `hivevm_opamp_connect::client::ws::run_from` is public. It is `run` with every connection
      opened from a local address the caller names
      ([SRV-instances-share-one-database §20](SRV-instances-share-one-database.md)).
    - Both are additions, not breaks under
      [DEV-crates-cut-by-concern §1](DEV-crates-cut-by-concern.md).
    - `Connection::connect_websocket` keeps its signature. It fails once the bounds of clause 36
      have passed.

40. **The end that listens answers a ping while it handles a message.**
    - The Server, the Supervisor Endpoint and the Gateway's endpoint share the endpoint of
      `crates/hivevm-opamp-connect`. It reads a WebSocket on while it handles one of its messages.
      So a stall of the handling, on the disk, the database's pool or a lock, ends no connection
      for silence.
    - The messages read meanwhile wait. The endpoint hands them to the handler one at a time, in
      the order they arrived. Their replies go out in that order.
    - Once eight messages wait, or as many bytes as the message limit, the endpoint reads the
      connection no further until one is handled.
    - A reply to a message handled after the peer closed cannot go out. The endpoint hands it back
      to the handler as unsent.

*An admitted peer's rate*

41. **`[agent_rate_limit]` in `server.toml`.** The rate limit covers an admitted peer's
    `AgentToServer` messages on `/v1/opamp` over both transports and its requests on the package
    download route. The section is optional, and its defaults are in force when it is absent. Any
    other key is refused, as in every section. No value switches the limit off.

    | Key | Default | Rule |
    |---|---|---|
    | `messages_per_sec` | `10` | Tokens added to a host's or an Agent's bucket per second, continuously. `0` is refused at startup with a message naming the key. |
    | `burst` | `300` | That bucket's capacity, enough for one full report from each of the 256 Agents a host may speak for ([SEC-enrolment-bootstrap-or-token §17](SEC-enrolment-bootstrap-or-token.md)) after a reconnect. A new bucket starts full. `0` is refused at startup with a message naming the key. |
    | `gateway_messages_per_sec` | `500` | Tokens added per second to the aggregate bucket of a host marked as a Gateway. `0` is refused at startup with a message naming the key. |
    | `gateway_burst` | `10000` | The aggregate bucket's capacity: one full report from each Agent at the default `max_carried_agents` ([CLT-modes-and-gateway-bounds](CLT-modes-and-gateway-bounds.md)). `0` is refused at startup with a message naming the key. |

42. **The Server warns when the limit is below what the fleet's heartbeat needs.**
    `messages_per_sec` times the offered `[connection_offer] heartbeat_interval_secs` is the number
    of Agents one host can report for at that interval. Without an offer, the Server uses the
    Baseline's 30 s. When that product is below 256, the Server logs a warning at startup naming
    both keys. It is a warning, not a refusal: a limit set too low costs availability, not
    security. At the defaults the product is 300.

43. **What is counted.** Each of the following costs one token, on every connection that passed
    admission:
    - every message the endpoint hands to the Server's handler on `/v1/opamp`, on both
      transports. That covers a member's connection and an enrolment connection, a plain-HTTP
      request (one message each), and every message on a WebSocket session;
    - a message that cannot be decoded (`on_unreadable`);
    - every request on the package download route that admission let through.

    On `/v1/opamp` the check runs first in `on_message`: before enrolment, before a CSR is read,
    and before `process_presented` takes the fleet lock. On the download route it runs in
    `admit_download` once the certificate is admitted, before the route's handler.
    [CLT-modes-and-gateway-bounds §26](CLT-modes-and-gateway-bounds.md) decides which bucket a
    message or a download is counted in.

    Not counted: a WebSocket upgrade that sends nothing, which the connection cap bounds, and the
    Gateways' revocation list.

44. **What a message past the limit gets.** A message that finds no whole token in a bucket it
    must pass is not processed. No record is created or updated, `last_seen_ms` does not move, no
    CSR is read, and nothing is offered. Its reply is a `ServerToAgent` with:
    - the message's own `instance_uid` (clause 46);
    - the Server's capabilities;
    - `error_response` of type `Unavailable`, with an `error_message` saying that too many
      messages arrive;
    - `retry_info.retry_after_nanoseconds` of 30 s, the `RETRY_AFTER` every other `Unavailable`
      of this Server carries and the Baseline's minimum recommended retry interval.

    On plain HTTP the reply is the protobuf body of a `200`, never a `429` or a `503`. The
    Baseline gives `Retry-After` to reconnect attempts, and this keeps the OpAMP answer apart from
    the failed-admission throttle
    ([SEC-admission-bootstrap-ca-optional §19](SEC-admission-bootstrap-ca-optional.md)).

    The Server does not close the connection. A WebSocket Client that honours the Baseline closes
    it itself and comes back after 30 s. Messages that arrive before it does are counted and
    answered the same way. A throttled message leaves `sequence_num` where it was, so the Server
    answers the next message it processes from that Agent with `ReportFullState`.

45. **What a download past the limit gets.** The download route is plain HTTP and not OpAMP, so it
    has no `ServerErrorResponse`. A request past the limit is answered `429` with
    `Retry-After: 30`, and the artifact is not read. This `429` differs from the one the
    failed-admission throttle
    ([SEC-admission-bootstrap-ca-optional §19](SEC-admission-bootstrap-ca-optional.md)) sends:

    | | The failed-admission throttle | This clause |
    |---|---|---|
    | When it is sent | Before the certificate is judged | After the certificate is admitted |
    | Who gets it | A peer address in back-off for failed admissions | A member over its rate |
    | `Retry-After` | The seconds of back-off left | 30 |
    | Feeds the failure count | — | No, it is no failure |
    | Recorded as | `download.throttled` | `agent_rate.throttled` with `route` `download` (clause 48) |

    How the Client's downloader answers either one is
    [PKG-signed-packages-and-delivery §47](PKG-signed-packages-and-delivery.md)'s.

46. **Every `Unavailable` reply carries the `instance_uid` of the message it answers.** The Client
    and a Gateway route replies by that field alone and drop a reply without it. The throttled
    reply of clause 44 therefore names the Agent that sent the message, and only that Agent. The
    other `Unavailable` replies carry it too, within
    [SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md) and
    [SEC-audit-records-chained](SEC-audit-records-chained.md). Those replies are:
    - the Agent-record ceiling in `fleet/session.rs`;
    - a CSR held back for its audit record;
    - the full enrolment queue and the closed enrolment window in `enrol` of `agent_cases.rs`.

    An undecodable message has no `instance_uid`, so its throttled reply carries none, and no Agent
    receives it.

47. **The tables are bounded.** The buckets live in memory, and nothing persists them. They are
    kept in two tables:
    - Buckets keyed by host, by issuer and serial, or by an enrolling peer's address, and the
      Gateways' aggregates, hold at most `revocation::MAX_ISSUED` (100 000) entries, the
      certificate register's own capacity.
    - Buckets keyed by a Gateway's host and an `instance_uid` hold at most `max_agents` entries
      (default 100 000), the fleet's own ceiling.

    When a table is full, a new key evicts the bucket used least recently. Eviction can only grant
    tokens, never withhold them, because a new bucket starts full. Its worst case is a peer that
    refills its own bucket early. Filling a table to that end takes as many keys in use as the
    table holds.

48. **The audit records every throttled message and download as a refusal.** Each one is passed
    to the audit record ([SEC-audit-records-chained](SEC-audit-records-chained.md)) as event
    `agent_rate.throttled` with outcome `throttled`. The entry carries:
    - the peer address;
    - `host`, or `serial` and the CA role where the certificate names no host;
    - `instance_uid`, hex, where the message carries a valid one;
    - `bucket`: `agent`, `host` or `gateway`, naming the bucket that was empty;
    - `route`: `hivevm-opamp` with the `transport`, or `download`.

    The entries are aggregated by event and peer address under the bound on refusals of
    [SEC-audit-records-chained §4](SEC-audit-records-chained.md). A host that floods costs at
    most ten entries and one `agent_rate.throttled.aggregated` count per address and second. The
    refusal never waits for its entry. A refusal that finds the audit channel full is counted in
    the next entry's `unrecorded_before`
    ([SEC-audit-records-chained §5](SEC-audit-records-chained.md)). Nothing new records a
    message or download the limit lets through.

**Out of scope:**

- Authentication on either plane and what a client certificate must prove, including whether the
  Agent plane's handshake requires it
  ([SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md)).
- Where the package download route is served and what it requires, and which hosts a Client
  downloads from ([PKG-signed-packages-and-delivery](PKG-signed-packages-and-delivery.md)).
- How the Gateway's own download route in `crates/fleet-agent/src/gateway/cache.rs` reads its
  cached file, which clause 29 does not bind and
  [PKG-signed-packages-and-delivery](PKG-signed-packages-and-delivery.md) decides. Its writes are
  held to the floor by clause 27, since it is served on `hivevm-transport`'s listener.
- Connection settings and the heartbeat offer
  ([SEC-connection-settings-never-plaintext](SEC-connection-settings-never-plaintext.md)).
- Which bucket a message or a download is counted in
  ([CLT-modes-and-gateway-bounds §26](CLT-modes-and-gateway-bounds.md)).
- The rate of admission attempts.
- Where the Client's own telemetry goes
  ([CLT-client-measures](CLT-client-measures.md)).
- The Gateway's refusal measure for a cut on its endpoint
  ([CLT-client-measures](CLT-client-measures.md)).
- Response compression on plain HTTP.
- A connection cap on the Client's own listeners. The Gateway endpoint's cap is
  [CLT-modes-and-gateway-bounds](CLT-modes-and-gateway-bounds.md)'s. The
  Supervisor Endpoint carries the bounds of `hivevm-transport`'s listener and no cap.
- A rate limit on the Operator plane, guarded by the Operator plane's authentication and the
  failed-admission throttle
  ([SEC-admission-bootstrap-ca-optional §19](SEC-admission-bootstrap-ca-optional.md)).
- A rate limit of the Server on the Gateway's downstream endpoint. The Gateway forwards the
  Server's `Unavailable` unchanged; its own limit is
  [CLT-modes-and-gateway-bounds](CLT-modes-and-gateway-bounds.md)'s.
- Limits per message kind, or limits that weigh a message by its cost.
- The rate of WebSocket upgrades and TLS handshakes.
- How the Client's downloader waits on `Retry-After`
  ([PKG-signed-packages-and-delivery §47](PKG-signed-packages-and-delivery.md)).
- The Client's own floor on what it downloads
  ([PKG-resume-bound-counts-waits §8](PKG-resume-bound-counts-waits.md)).
- A connection with nothing to write, such as an idle keep-alive connection, which clause 24 leaves
  alone.
- Recording the read floor's `408` and `1008` in the audit record.
- How the Server notices an Agent that stopped answering.
- A silence bound on plain HTTP, which `HTTP_TIMEOUT` already bounds.
- Ending a silent connection on the Supervisor Endpoint and the Gateway's endpoint. There the
  Agent's end is the one that listens, and it answers pings as clause 40 says.
- A bound on the Gateway's send of an upstream message while something still arrives on that
  connection, which
  [CLT-modes-and-gateway-bounds](CLT-modes-and-gateway-bounds.md) leaves
  open on purpose.
- Removing AES-128-GCM or ChaCha20-Poly1305, which would lock out a peer and needs a record of its
  own.
- The key exchange, which [SEC-post-quantum-hybrid](SEC-post-quantum-hybrid.md)
  decides.
- The certificates' algorithms and keys, which clauses 6 to 10 do not touch.
- Reloading a certificate without a restart.
- A client certificate for operators on the Operator plane.
- A certificate from `opamp-fleetctl` for the Operator plane. Its `pki server-cert` makes one from
  the server CA, which `[rest.tls]` may name like any other. This ADR does not decide whether such
  a certificate is for development only. If it were, the Operator plane's certificate would always
  be the operator's own, from their PKI or a public CA. Browsers and MCP clients trust such a
  certificate without extra setup.
- Selecting a certificate by SNI on one listener.

## Latitude

None.

## Alternatives considered

The transports and TLS:

- **One transport.** WebSocket-only would put a deviation in `CONFORMANCE.md` for the simpler of
  the two transports and lock out HTTP-polling clients. HTTP-only caps the control loop at poll
  latency, and Gateway multiplexing is specified in WebSocket terms.
- **Separate endpoints or ports per transport.** The Baseline's default is one path, one port,
  per-request detection; splitting would be a deviation with no gain.
- **`native-tls`/OpenSSL.** System headers on Linux plus SChannel/SecureTransport variance on the
  Windows and macOS builds, against one pure-Rust stack identical everywhere.
- **rustls with the default `aws-lc-rs` provider.** It needs cmake, which the Dev Container
  deliberately lacks. Revisit if FIPS becomes a requirement.
- **A hand-rolled HTTP client on raw hyper instead of `reqwest`.** Polling with gzip, TLS and
  timeouts is reqwest's job; it is client-side only.
- **The weaker posture: TLS 1.2 and 1.3, optional TLS, plaintext on any address, an Agent plane on
  `0.0.0.0:4320` and `ws://` as the Client's default.** A Server that starts with no configuration
  and a fleet that connects without certificates are convenient. Rejected: security comes before
  convenience, and Q-1 asks for a refusal at startup, not a working insecure default.
- **Plaintext allowed with a warning off LOOPBACK.** A warning is read after the credential has
  crossed the network. Q-1 asks for a refusal that names the setting.
- **`localhost` and private ranges as loopback.** A host name is whatever the resolver answers,
  and an RFC 1918 address leaves the host. Only the two literals cannot.
- **The Server's outbound connections as a list in this ADR, its stores alone.** Every further
  purpose would have to change this ADR, although the ADR that decides the purpose already decides
  whether the Server dials for it. Rejected; clause 12 states the rule, and names the stores as
  the purposes the ADRs in force give it.
- **Probe a package source over `https://`, with `http://` on the loopback alone.** It sets rules
  for an outbound request the Server does not make: the Server sends no request for a package
  anywhere ([PKG-signed-packages-and-delivery §4](PKG-signed-packages-and-delivery.md)), and its
  outbound connections are those clause 12 names.

The order of the suites:

- **Keep the order and honour the client's order on the listener.** The two ends of this project
  would agree on AES-256-GCM already. A Go client, every opamp-go Agent among them, would get
  AES-128-GCM. The preference would then hold for the peers this project controls and fail for the
  ones it does not.
- **AES-256-GCM, AES-128-GCM, ChaCha20-Poly1305, `ring`'s default.** It puts a 128-bit key before a
  256-bit one. Against the reason of clause 6, ChaCha20-Poly1305 has the same 256-bit margin as
  AES-256-GCM.
- **ChaCha20-Poly1305 first.** It keeps the 256-bit margin and runs faster on hardware without AES
  instructions. CNSA 2.0 does not name it. On hardware with AES instructions, most of the fleet,
  AES-256-GCM is the faster of the two.
- **AES-256-GCM alone, as the CNSA 2.0 profile asks of a CNSA server.** It would lock out a peer
  that offers no AES-256-GCM. NIST's position, that AES-128 is safe for decades, does not warrant
  that loss. The order gives every peer that can the stronger suite, and leaves the others
  connected.
- **Server order, but honour a client whose first suite is ChaCha20-Poly1305.** Such a client
  signals hardware without AES instructions; Go orders ChaCha20-Poly1305 first exactly then. rustls
  0.23.46 has no such setting, and a `ResolvesServerCert` sees the ClientHello but chooses only the
  certificate, never the suite. The change would sit in one place, the single TLS acceptor in
  `Listener::serve`, which both planes and the Gateway share. It would cost:
  - swapping `axum-server`'s `RustlsAcceptor` for `tokio_rustls::LazyConfigAcceptor`, which reads
    the ClientHello before it picks a configuration;
  - a direct dependency on `tokio-rustls`, today only beneath `axum-server`;
  - holding the handshake deadline again, which `RustlsAcceptor` holds today.

  That cost is not warranted before a fleet reports such hosts.
- **The order only with the `post-quantum` feature.** The feature exists to keep a dependency out
  of a default build. The order adds none. Tying it to the feature would make a default build and a
  release artifact disagree on the suite for no saving.

The two planes and their certificates:

- **One listener, authenticated by path prefix.** It leaves both audiences on one exposure and one
  TLS policy, and the port, the only thing a firewall can act on, says nothing about who is
  talking.
- **Split strictly by path, everything under `/api/v1` on the Operator plane.** It puts the
  download on a port an Agent cannot derive from its endpoint, while the offered `download_url` is
  a path resolved against that endpoint.
- **Three listeners (OpAMP, downloads, Operator).** A moving part nothing needs.
- **A reverse proxy that splits the planes.** It makes a security property depend on a component
  this project does not ship or test, and a TLS-terminating proxy cannot give the Agent plane a
  handshake-level client-certificate requirement.
- **Operator plane on `0.0.0.0:4321` by default, or a merged single-port mode.** The first is the
  same exposure on a new port; the second is two operating modes, one of which is the one the
  split exists to avoid.
- **Plaintext on the Operator plane on LOOPBACK.** The loopback does not leave the host. Not
  chosen: `[tls]` is required anyway, and one rule for both planes leaves nothing to get wrong. A
  browser on the host reaches the plane by the Server's name over an SSH tunnel, or trusts a
  certificate that names `127.0.0.1`.
- **Every Server instance opens both planes.** Each instance would bind both listeners, serve
  both on `listen::plane` and drain them together. An instance could then not serve one audience
  alone, and the Operator plane could not stay usable while the Agents of a lost Agent-plane
  instance reconnect (G-20). The planes an instance opens are its own
  ([SRV-instances-share-one-database](SRV-instances-share-one-database.md)).
- **One certificate for both planes, with no per-listener certificates.** Every browser has to
  trust the fleet's server CA, and the UI cannot present the organization's own certificate.
- **`[rest.tls]` required whenever `[rest] listen` is beyond the loopback.** It would enforce the
  separation where browsers reach the UI, but an installation that serves the UI beyond the
  loopback would not start until the section is added. The section stays optional.
- **The UI certificate from `opamp-fleetctl`, signed by the fleet's server CA.** The keys would be
  separated, but browsers would still have to trust the fleet's server CA.
- **One certificate naming both audiences, from the organization's PKI.** The Clients would then
  have to trust the organization's PKI, which widens what a Client accepts as the Server to
  whatever that PKI signs.
- **A reverse proxy in front of the Operator plane that terminates TLS with the PKI's
  certificate.** It needs no change to the Server, but adds a component to run and harden. Unless
  the Server trusts a forwarded header, the audit and the throttling see the proxy's address in
  place of the operator's. An operator may still run one; clauses 15 to 19 make it unnecessary for
  the certificate alone.
- **Reloading the certificate files when they change.** It suits short-lived PKI certificates,
  but needs a file watch or a signal and a resolver that swaps the key at run time. A restart is
  enough; reloading stays open (see *Out of scope*).

Named waits and reconnection:

- **Honouring a named wait as named, without a cap.** It obeys the Server exactly. A wrong value
  then keeps a fleet away for as long as it says, and nothing on the host can shorten it. Not
  chosen; clause 4 caps the wait.
- **A cap of one minute, the backoff's own ceiling.** A Server past its rate names up to 30
  seconds, and its `Unavailable` 30 seconds. One minute leaves room for both. A Server that needs
  longer pauses would get none. Five minutes leaves room for a deliberate pause and still brings a
  host back the same hour.
- **A cap the operator sets in the Client's configuration.** It adds a key for a value nobody has
  asked to tune. Not taken now.
- **The first reconnect after a lost connection on the backoff's first step, one second with equal
  jitter, and no bound on the Server's new connections.** After a restart every Agent of a fleet
  would come back within the same half second, the floor of that jitter, and the Server would have
  to complete every handshake and admission at once. Rejected; clause 4 draws the first reconnect
  over thirty seconds and bounds the new connections a second.
- **One fixed drain of ten seconds in which every WebSocket session may end as it ends.** A stopped
  instance would send all its Agents to the others in the same moment. Rejected; clause 23 closes
  each session at an instant drawn over `drain_secs`.

What a listener reads:

- **A `tower-http` `TimeoutLayer`.** Middleware runs after hyper has parsed the request line and
  headers, so it cannot see the phase at issue, and it would need exclusions for the WebSocket,
  the download and the upload.
- **A deadline per body.** It refuses the large upload over a slow link, which is legitimate; any
  value long enough for it leaves the trickle in place.
- **An idle timeout between chunks.** It catches a body that stops, not one that sends a byte just
  inside the timeout, which is the cheaper attack.
- **The floor on the package upload alone.** The upload is the longest body, not the only one: the
  Agent plane's `POST`, which faces the estate, and the Operator plane's JSON routes can be
  trickled the same way.
- **A sliding window.** It bounds the gap between two bytes more tightly, at the price of keeping
  the arrival times of every chunk; consecutive windows bound the same attack to twice the window.
- **A `server.toml` and `supervisor.toml` key for the floor.** The value depends on what a link
  can carry, which is the same everywhere a program can be delivered at all.
- **Waiting for an axum release that installs the timer.** It fixes only `axum::serve`; the TLS
  listeners run on `axum_server` anyway.
- **Keeping `axum::serve` and hand-rolling the accept loop on `hyper-util`.** The same knob for
  the price of owning connection tracking and shutdown, which `axum_server` implements.
- **A per-plane `header_read_timeout_secs` key.** A key whose only sensible value is the framework
  default is a knob nobody turns.
- **The bound as a shared layer in `crates/hivevm-opamp`.** It is one framework's builder knob in
  one binary; the Client's outbound transports have no counterpart
  ([DEV-communication-in-shared-libraries](DEV-communication-in-shared-libraries.md)).
- **HTTP/2 bounds and connection caps as `server.toml` keys alike.** A cap depends on the size of
  the fleet, so an operator must be able to raise it. The HTTP/2 numbers depend on the protocol's
  use, which is the same in every installation.

What a listener writes:

- **A send deadline per chunk of a download,** for example 60 seconds in the thread that fills the
  channel. It is the least code. It frees the thread only once a chunk stalls. A peer that keeps
  any pace above it holds the thread for the whole download. The chunks stay in the channel, whose
  receiver hyper does not poll. It bounds the download alone.
- **A send deadline per WebSocket message, past which the Server's `Session` cuts.** It fits
  `cut`, which starts anew with each send. A message of up to 64 MiB over a slow link needs a
  deadline of many minutes. That leaves the stall the deadline was meant to end. For the same
  reason, clause 24 chose a floor over a deadline per body.
- **The Client's floor of 64 KiB/s after a grace of 60 seconds for downloads.** It ends a slow
  peer sooner and holds less at once. It ties the Server's bound to one Client's policy, and to
  downloads alone. A floor that differs by route is a second rule to state and test.
- **A cap on the downloads held at once, per instance or per host.** It bounds the threads. A
  member at the floor fills it and holds back the rollouts the downloads serve. With no thread held
  while a download waits, nothing needs the cap.
- **A larger blocking pool.** It moves the number and costs a thread's stack per download held.
- **A floor on the connection's socket alone,** where the listener's stream wrapper sees writes
  wait. It covers HTTP/1.1 and a WebSocket. It misses an HTTP/2 stream whose window stays at zero,
  since no byte waits on the socket.
- **Resetting a stalled HTTP/2 stream rather than its connection.** hyper resets a stream only
  when it polls the body, and it does not poll a body whose window stays closed. Ending the
  connection is the one end the listener can reach.
- **Streaming without a thread per download, alone.** It frees the pool. A download nobody reads
  still holds its chunk, hyper's buffer and an open reader, 100 streams per connection. Clause 29
  takes it, with the floor of clause 27.
- **A configuration key for the write floor.** Clause 24 keeps its floor a named constant until an
  installation needs another value. The write floor follows that rule.
- **Exempting a window in which a body waits on its own source.** It is the simplest rule. A body
  that reads each chunk on demand waits on its source before every chunk. So every window of it
  would be exempt, and a peer trickling far below the floor would never be judged.
- **No `TCP_NOTSENT_LOWAT`.** The floor would then measure what the kernel's send buffer took, not
  what the peer took. With a buffer of megabytes, a peer above the floor is cut.
- **Doing nothing about writes.** Six HTTP/2 connections of one member take the blocking pool. A
  peer that reads nothing keeps a revoked certificate's session open.

A silent WebSocket:

- **An answer awaited for each heartbeat.** Our Server answers every message. But nobody has
  established that every OpAMP Server answers every message on a WebSocket, and the
  `hivevm-opamp-connect` crate talks to any Server. Without heartbeats there would be no check at
  all. A Gateway's pool connection has no heartbeat of its own to await an answer to.
- **Fixed values.** Ten seconds to the ping and twenty to the end notice a frozen instance sooner.
  But they also end the connections of an instance that is merely slow, and send a fleet that is
  already under load back as a reconnect wave. Fifteen and thirty match the defaults but drift
  from G-20 when the operator changes the interval. Following the heartbeat gives the same values
  at the defaults and keeps the failover inside G-20 at any interval.
- **A key of its own in the Client's configuration.** A knob is added when an installation needs a
  value other than the heartbeat's, not before, as clause 24 does for its bounds.
- **TCP keepalive, or `TCP_USER_TIMEOUT`.** Neither notices a frozen process, whose kernel keeps
  acknowledging. Keepalive's interval needs `socket2`, a dependency added for nothing the ping does
  not do. The user timeout is Linux's alone. The connect path of `tokio-tungstenite` does not hand
  out the socket before it is connected.
- **One interval for the whole opening.** A name whose first address is not reached never connects
  at a short interval. On Windows a refused connection to `::1` takes about two seconds. So at a
  heartbeat of one second every attempt ends before `127.0.0.1` is tried.
- **The addresses raced, as Happy Eyeballs does (RFC 8305).** A dead first address costs less than
  an interval. But each attempt opens several connections at once and needs a staggering of its
  own. Trying the addresses in turn is simpler and bounded too.
- **A new field on the driver's settings.** It would break the `hivevm-opamp-connect` crate's
  interface ([DEV-crates-cut-by-concern §1](DEV-crates-cut-by-concern.md)) and gives nothing
  the heartbeat does not.

An admitted peer's rate:

- **A rate-limit bucket per peer address.** Hosts behind one NAT, or every Agent behind a Gateway,
  would share one budget, and one busy neighbour would throttle the rest. The certificate names
  the host exactly, and admission has already proved it.
- **A bucket per `instance_uid` for every peer.** The uid is self-asserted, so a peer that wants
  more messages names a fresh uid for each one, and the limit binds nothing.
- **Behind a Gateway, per-uid buckets alone.** A downstream peer that cycles uids gets a fresh,
  full bucket each time. `max_carried_agents` does not bound that, because each plain-HTTP
  exchange is a downstream connection of its own. The aggregate is what bounds the Gateway.
- **Behind a Gateway, one bucket for the host alone.** A whole site would share one host's budget,
  and one looping Agent behind the Gateway would throttle every other Agent it carries. The
  per-uid bucket inside the aggregate keeps that to the Agent that loops.
- **A bucket per connection.** A peer opens another connection, up to the cap. A poller has no
  connection that outlives one exchange, so there would be nothing to count it on.
- **`429` or `503` with `Retry-After` on `/v1/opamp` over plain HTTP.** The Baseline gives these
  to refusing a connection, and `Retry-After` to reconnect attempts. One protocol-level answer on
  both transports keeps an over-rate member apart from the failed-admission throttle. The download
  route has no protocol-level answer, so `429` is its answer (clause 45).
- **Leaving the download route uncounted.** The connection cap and the pace floor bound how many
  downloads are open and how slowly they run, but not how often a member asks. Each request scans
  the fleet under its lock, so a member asking in a loop holds that lock from every Agent.
- **Closing the WebSocket on the first message over the limit.** The Baseline leaves the
  disconnect to the Client, and closing gives the Agent no `retry_info`, only a reconnect at its
  backoff.
- **`retry_info` as the time until the next token.** That is at most 100 ms at the defaults, and
  a WebSocket Client reconnects at that pace. Every reconnect costs a TLS handshake and an
  admission entry, and it brings a full report from every Agent at once, which can run into the
  limit again. 30 s is the Baseline's recommended minimum and what every other `Unavailable` of
  this Server says.
- **A small `burst`, such as 50.** A host speaking for more Agents than `burst` would never get
  the full reports it sends after a reconnect through.
- **An enrolment connection counted by its bootstrap certificate's issuer and serial.** One
  bootstrap certificate may serve the whole fleet, so every enrolling host would share one bucket,
  and enrolment is already bounded by the window, the queue and the approval.
- **Refusing a `messages_per_sec` that cannot carry 256 Agents at the heartbeat.** A limit set too
  low costs availability, not security, and a fleet whose hosts carry few Agents may want it low.
  A warning names the keys.
- **Evicting a full bucket before any other.** Evicting a bucket that is not full only grants
  tokens, so there is nothing to protect.
- **Dropping the message silently.** The Agent would not learn that it is to slow down, and on
  plain HTTP an exchange always has a reply.
- **`0` to switch the limit off.** A limit that one line disables is not a default an operator can
  rely on (Q-1). A fleet that needs more raises the numbers.

## Sources / Prior art

- The OpAMP transports:
  [OpAMP specification — Transport, Plain HTTP Transport, WebSocket Transport](https://github.com/open-telemetry/opamp-spec/blob/v0.18.0/specification.md):
  the dual-transport SHOULD, `Content-Type: application/x-protobuf` and its use for detection, the
  gzip MUST, the 30 s default poll, port 4320 and `/v1/opamp`, varint framing, backoff with
  jitter; and the 64 MiB message-size recommendation recorded in
  [`CONFORMANCE.md`](../CONFORMANCE.md).
- [`opamp-go`](https://github.com/open-telemetry/opamp-go): both transports behind one client
  interface (`NewWebSocket`/`NewHTTP`); its `internal/examples/server` runs the OpAMP endpoint and
  the demo UI as two separate servers; its
  [`server/serverimpl.go`](https://github.com/open-telemetry/opamp-go/blob/main/server/serverimpl.go)
  sets no timeouts, so the connection bound goes beyond the oracle without diverging from it.
- [`tokio-tungstenite`](https://crates.io/crates/tokio-tungstenite),
  [`reqwest`](https://crates.io/crates/reqwest),
  [`axum-server`](https://crates.io/crates/axum-server),
  [`rustls`](https://crates.io/crates/rustls): the stack; the `ring` provider avoids cmake and
  aws-lc builds.
- The rustls provider:
  [`rustls::crypto::CryptoProvider`](https://docs.rs/rustls/0.23/rustls/crypto/struct.CryptoProvider.html)
  and the `tls12` crate feature: a provider without a TLS 1.2 suite cannot negotiate TLS 1.2;
  [`reqwest::ClientBuilder::min_tls_version`](https://docs.rs/reqwest/0.13/reqwest/struct.ClientBuilder.html#method.min_tls_version).
- rustls 0.23.46, `CertifiedKey::from_der` in `src/crypto/signer.rs`: loading a certificate and
  key compares the key's SubjectPublicKeyInfo with the certificate's and refuses a mismatch, which
  makes clause 17's mismatch a startup failure. Read in the crate's source.
- rustls 0.23.46, read in the registry source: `ServerConfig::ignore_client_order`, `false` by
  default (`src/server/builder.rs`), and the suite selection in `src/server/hs.rs`, which walks the
  client's list unless the flag is set. `ring`'s `DEFAULT_CIPHER_SUITES` list AES-256-GCM,
  AES-128-GCM, ChaCha20-Poly1305 for TLS 1.3 (`src/crypto/ring/mod.rs`).
- [RFC 8446](https://www.rfc-editor.org/rfc/rfc8446): TLS 1.3 and its five suites, three of which
  the `ring` provider implements. Section 4.1.2 lists the client's suites "in descending order of
  client preference", and section 4.1.3 has the server select one. Section 9.1: an application
  must implement AES-128-GCM and should implement AES-256-GCM and ChaCha20-Poly1305.
  [RFC 8996](https://www.rfc-editor.org/rfc/rfc8996) deprecates TLS 1.0 and 1.1.
- NSA, *Announcing the Commercial National Security Algorithm Suite 2.0* (CSA, September 2022) and
  *The Commercial National Security Algorithm Suite 2.0 and Quantum Computing FAQ* (CSI, version of
  December 2024),
  [media.defense.gov](https://media.defense.gov/2022/Sep/07/2003071836/-1/-1/0/CSI_CNSA_2.0_FAQ_.PDF).
  The server refused the automated fetch on 2026-12-05 (HTTP 403), so neither was read
  first-hand. That CNSA 2.0 asks for AES with 256-bit keys at every classification level is taken
  from the TLS profile below and from the suite's public summaries, not from NSA's wording.
- A. Becker (contributed while employed at NSA's Center for Cybersecurity Standards), M. Jenkins
  (NSA Center for Cybersecurity Standards),
  [*Commercial National Security Algorithm (CNSA) Suite Profile for TLS 1.3*](https://www.ietf.org/archive/id/draft-becker-cnsa2-tls-profile-06.html),
  draft-becker-cnsa2-tls-profile-06, 30 October 2026, Informational, read 2026-12-05. Section 4
  names AES with 256-bit keys in GCM. Section 7.1: a client must offer `TLS_AES_256_GCM_SHA384`
  first, and a server must select it when the client offers it. A CNSA server accepts no other
  suite.
- NIST,
  [Post-Quantum Cryptography FAQs](https://csrc.nist.gov/projects/post-quantum-cryptography/faqs),
  "should we double the key length for AES now?", read 2026-12-05: Grover's speed-up parallelizes
  badly, "AES 128 will remain secure for decades to come", and current applications can keep
  128, 192 or 256-bit keys.
- Go,
  [`crypto/tls/defaults.go`](https://github.com/golang/go/blob/master/src/crypto/tls/defaults.go),
  read 2026-12-05: TLS 1.3 offers AES-128-GCM, AES-256-GCM, ChaCha20-Poly1305 with AES hardware,
  and ChaCha20-Poly1305 first without it. [`crypto/aes`](https://pkg.go.dev/crypto/aes): "The AES
  operations in this package are not implemented using constant-time algorithms", except on
  hardware with AES support.
- ring 0.17.14, read in the registry source: without AES instructions it uses vector-permutation
  AES or `aes_nohw.c`, "a constant-time implementation of AES, bitsliced".
- The HTTP/2 bounds:
  [`hyper::server::conn::http2::Builder`](https://docs.rs/hyper/1/hyper/server/conn/http2/struct.Builder.html):
  `max_concurrent_streams`, `keep_alive_interval` and `keep_alive_timeout`, the last two needing
  the same `Timer` as the HTTP/1 bound.
- Several listeners:
  [HashiCorp Vault — TCP listener configuration](https://developer.hashicorp.com/vault/docs/configuration/listener/tcp):
  several listeners, each with its own client-certificate policy.
- [etcd — transport security model](https://etcd.io/docs/v3.6/op-guide/security/) and
  [configuration flags](https://etcd.io/docs/v3.4/op-guide/configuration/): client and peer
  listeners separated by audience, trust material following the audience.
- Loopback control surfaces:
  [Kubernetes — securing control-plane components](https://kubernetes.io/docs/tasks/administer-cluster/configure-upgrade-etcd/)
  and
  [Kubernetes API security fundamentals (Datadog Security
  Labs)](https://securitylabs.datadoghq.com/articles/kubernetes-security-fundamentals-part-2/):
  unauthenticated control surfaces (`kube-controller-manager`, `kube-scheduler`) bind loopback.
- One port elsewhere:
  [Bindplane — networking requirements](https://docs.bindplane.com/production-checklist/bindplane/networking-requirements):
  REST and OpAMP on one port, defensible there because that REST API is authenticated.
- [axum PR #3478](https://github.com/tokio-rs/axum/pull/3478), the
  [axum changelog](https://github.com/tokio-rs/axum/blob/main/axum/CHANGELOG.md) and
  [axum issue #2741](https://github.com/tokio-rs/axum/issues/2741): upstream installs the timer
  and applies hyper's 30 s default; an incomplete request costs about 1 MB per connection against
  about 2.5 kB for an idle one.
- The HTTP/1 header bound:
  [`hyper::server::conn::http1::Builder::header_read_timeout`](https://docs.rs/hyper/1.11.0/hyper/server/conn/http1/struct.Builder.html#method.header_read_timeout):
  requires a `Timer`, panics if configured without one; `axum-server` 0.9 `http_builder`, its
  timer with the timeout off, and its 10-second rustls handshake default, read from the vendored
  0.9.2 sources.
- Header timeouts elsewhere:
  [Diving into Go's HTTP server timeouts](https://adam-p.ca/blog/2022/01/golang-http-server-timeouts/)
  and nginx's `client_header_timeout` (60 s): the range 30 s sits in.
- [`cargo-deny` — `bans.features`](https://embarkstudios.github.io/cargo-deny/checks/bans/cfg.html):
  denies a crate feature anywhere in the graph.
- A body timeout:
  [nginx `client_body_timeout`](https://nginx.org/en/docs/http/ngx_http_core_module.html#client_body_timeout):
  a timeout between two successive reads of the body, not for the whole body; the same shape
  without a floor on the amount.
- [Apache `mod_reqtimeout`](https://httpd.apache.org/docs/2.4/mod/mod_reqtimeout.html):
  `body=20,MinRate=500`, a minimum data rate for the body, the measure clause 24 takes.
- [`HARDENING.md`](../HARDENING.md), *Where each bound applies today*: the handshake deadline,
  the header bound, the connection cap and the HTTP/2 bounds per listener, the Client's own
  listeners among them.
- hyper 1.13.0, `src/proto/h2/mod.rs`, `PipeToSendStream::poll`: a chunk is held until the
  stream's window opens, and only `poll_reset` is watched meanwhile.
- hyper 1.13.0, `src/proto/h1/dispatch.rs`, `poll_write`: the body is polled only while
  `can_buffer_body` holds. `src/proto/h1/io.rs`: `DEFAULT_MAX_BUFFER_SIZE` is
  `8192 + 4096 * 100`.
- tokio 1.54, `runtime::Builder::max_blocking_threads`, 512 by default:
  <https://docs.rs/tokio/1.54.1/tokio/runtime/struct.Builder.html#method.max_blocking_threads>.
- `crates/hivevm-opamp-connect/src/server.rs`, `send_or_cut`, `next_cut` and the close frames of
  `serve_socket`; `crates/hivevm-transport/src/server/pace.rs`, the read floor and `FrameMeter`;
  `crates/hivevm-transport/src/server/listen.rs`, `answering_past_the_cap` and the stream wrapper
  `Counted`.
- [CLT-modes-and-gateway-bounds](CLT-modes-and-gateway-bounds.md), the
  Gateway's `cut`.
- Linux, `tcp_notsent_lowat` in `Documentation/networking/ip-sysctl.rst`:
  <https://docs.kernel.org/networking/ip-sysctl.html>. In `include/net/tcp.h`,
  `tcp_stream_memory_free` wakes a writer once less than half the threshold waits unsent. In
  `net/core/stream.c`, `sk_stream_write_space` wakes it only once a third of the send buffer is
  free.
- `socket2` 0.6, `Socket::set_tcp_notsent_lowat`, offered on Linux and Android.
- RFC 6455 *The WebSocket Protocol*:
  - section 7.1.1: a server closes the TCP connection only after the closing handshake, or after
    a time (clause 33): <https://www.rfc-editor.org/rfc/rfc6455#section-7.1.1>;
  - [section 5.5.2 Ping](https://www.rfc-editor.org/rfc/rfc6455#section-5.5.2) and section 5.5.3
    Pong: a Pong is sent in response to a Ping unless a Close was already received.
- RFC 9113, section 6.9, HTTP/2 flow control: a receiver controls a stream's window:
  <https://www.rfc-editor.org/rfc/rfc9113#section-6.9>.
- `tungstenite` 0.30 `WebSocket::read` documentation (in the registry source this repository
  builds): a received Ping queues a Pong, written and flushed by the next `read`, `write` or
  `flush`. A server that keeps reading therefore answers without code of its own.
- Linux `tcp(7)`: `tcp_retries2` (default 15) bounds retransmission of unacknowledged data, about
  924 seconds. `TCP_USER_TIMEOUT` (RFC 5482) shortens it per socket, on Linux.
- RFC 8305 *Happy Eyeballs Version 2: Better Connectivity Using Concurrency*: the addresses of a
  name tried with staggered parallel attempts, the alternative to trying them in turn.
- gRPC keepalive (`GRPC_ARG_KEEPALIVE_TIME_MS`, `GRPC_ARG_KEEPALIVE_TIMEOUT_MS`): a ping after a
  quiet time, and the connection closed when no answer comes within a timeout. The same shape.
- The rate limit's protocol:
  [OpAMP specification v0.20.0](https://github.com/open-telemetry/opamp-spec/blob/v0.20.0/specification.md):
  - *Throttling*, its WebSocket and Plain HTTP Transport subsections, with the `RetryInfo` message
    and the *"minimum recommended retry interval"* of 30 seconds;
  - `ServerErrorResponse.type`
    (`UNAVAILABLE: The Server is overloaded and unable to process the request`);
  - `ServerErrorResponse.retry_info`;
  - *Retrying Messages*.
- The vendored Baseline schema,
  [`opamp.proto`](../../crates/hivevm-opamp/proto/v0.21.0/opamp/v1/opamp.proto):
  `ServerErrorResponse`, `ServerErrorResponseType`, `RetryInfo`.
- [RFC 6585 section 4](https://datatracker.ietf.org/doc/html/rfc6585#section-4) (`429`).
- The code the rate limit builds on:
  - [`transport.rs`](../../crates/fleet-server/src/agent_plane/transport.rs): the routes' `admit`
    and `admit_download`;
  - [`agent_cases.rs`](../../crates/fleet-server/src/agent_plane/agent_cases.rs): the use cases'
    `admit`, `admit_download`, `Proofs` and `enrol`;
  - [`throttle.rs`](../../crates/fleet-server/src/trust/throttle.rs): the per-address throttle and
    its bounded table;
  - [`fleet/approval.rs`](../../crates/fleet-server/src/fleet/approval.rs): `unavailable` and
    `RETRY_AFTER`;
  - [`fleet/session.rs`](../../crates/fleet-server/src/fleet/session.rs): the `sequence_num` gap;
  - [`audit_log.rs`](../../crates/fleet-server/src/stores/audit_log.rs): the `unrecorded_before`
    count;
  - [`server.rs`](../../crates/hivevm-opamp-connect/src/server.rs): the `Handler` dispatch;
  - the Client's handling of `Unavailable` in
    [`protocol.rs`](../../crates/hivevm-opamp/src/client/protocol.rs),
    [`ws.rs`](../../crates/hivevm-opamp-connect/src/client/ws.rs) and
    [`http.rs`](../../crates/hivevm-opamp-connect/src/client/http.rs);
  - its routing by `instance_uid` in [`engine.rs`](../../crates/fleet-agent/src/engine.rs);
  - the Gateway's per-exchange `Downstream` in
    [`gateway/mod.rs`](../../crates/fleet-agent/src/gateway/mod.rs) and its downward routing in
    [`pool.rs`](../../crates/fleet-agent/src/gateway/pool.rs).
- [`CONFORMANCE.md`](../CONFORMANCE.md), the *Retrying, throttling, bad request* row.
- [`docs/manual/setup.md`](../manual/setup.md): the server CA in the browser's trust store, which
  `[rest.tls]` makes optional.

## Consequences

- Positive: full transport conformance on both ends. Any third-party client or server pairs with
  this project regardless of its transport choice. One TLS stack, identical on Linux, macOS and
  Windows, and the client cross-builds need no system TLS library.
- Positive: no credential, configuration or package crosses the network unencrypted, and nothing
  older than TLS 1.3 is negotiated. A configuration that would break this does not start, and its
  message names the setting to fix.
- Positive: every connection between this project's ends, and every connection a third-party client
  makes to a listener of this project, keeps a 128-bit margin against Grover's search when the peer
  offers AES-256-GCM. The link meets the symmetric part of CNSA 2.0 without a new dependency.
- Positive: every peer that connects with one of the three suites connects. No suite leaves.
- Positive: the default exposes neither plane on the network. Authenticating the Operator plane is
  a decision about one listener, with no per-path exemption for Agent traffic.
- Positive: browsers trust the UI through the organization's PKI, with no fleet CA to import, when
  `[rest.tls]` names its certificate. The key every Client trusts is then not the one that the
  people who run the UI's certificate handle and renew. A `server.toml` without the section
  starts as it is.
- Positive: an unauthenticated peer cannot pin a connection open indefinitely on either plane,
  cannot hold more connections than the cap, and cannot hold an HTTP/2 connection with silent or
  unbounded streams. The planes an instance opens drain on shutdown within a bound.
- Positive: no peer holds a connection by stalling or trickling a body or a message, on any
  listener, while a large upload over a slow link and an idle session are left alone.
- Positive: Q-2 holds for writes. A peer holds a response or a session only while it takes 64 KiB
  a minute. Holding many costs it that bandwidth for each.
- Positive: the blocking pool stays free for the password hashes, the uploads and the reads of
  other instances' commits. A download costs a thread only while it reads from the store.
- Positive: a revoked or expired certificate's session ends while a send waits. Its place of the
  connection cap is free again.
- Positive: an Agent of a frozen, powerless or cut-off instance reconnects within one heartbeat
  interval and its drawn delay. That is 60 seconds at most at the defaults, inside G-20's 90.
- Positive: a Server, a balancer or a Gateway's upstream that accepts a connection and never
  answers does not hold the Agent forever.
- Positive: one host, one Agent behind a Gateway, or one Gateway as a whole cannot take the
  Server's time from the rest of the fleet, on `/v1/opamp` or on the download route. Numbers in
  `server.toml` bound what a looping or compromised member costs (Q-2, Strategy *Security before
  convenience*).
- Positive: the rate limit's answer is the protocol's own on both transports, and this project's
  Client honours it because the reply names its Agent. A throttled message loses nothing, because
  `ReportFullState` recovers the Agent's state at its next processed message.
- Positive: the limit follows the identity admission proved. Hosts behind one NAT do not share a
  budget, and a site behind a Gateway is not throttled as one host.
- Positive: every `Unavailable` reply of this Server reaches its Agent, directly and behind a
  Gateway, so the Client waits as it is told.
- Positive: the Server emits throttling itself, so the *Retrying, throttling, bad request* row and
  the Deviations table of `CONFORMANCE.md` follow the implementation.
- Negative / trade-offs: a Server with no configuration does not start. The operator provides a
  certificate and key before the first start, and sets `listen` before an Agent from another host
  can connect.
- Negative / trade-offs: a third-party client or server that speaks only TLS 1.2 cannot pair with
  this project. A Client whose configuration names a `ws://` or `http://` endpoint off LOOPBACK,
  or a host name such as `localhost`, stops at startup until the endpoint is changed.
- Negative / trade-offs: two transports mean two code paths and reconnect behaviour to test on
  each end; `reqwest` is a sizeable dependency for a poll loop.
- Negative / trade-offs: AES-256 runs 14 rounds to AES-128's 10, about 40 % more work per byte of
  AES. On hardware with AES instructions this is far below the cost of the handshake for the
  traffic of an Agent.
- Negative / trade-offs: a Go client on hardware without AES instructions prefers ChaCha20-Poly1305
  and gets AES-256-GCM. Go's software AES is not constant time, so such a client is open to a
  timing side channel on its own host that ChaCha20-Poly1305 would have avoided. This project's own
  Client uses `ring`'s constant-time software AES on such hardware, and so is not affected. The
  human chose the listener's own order on 2026-12-05 and accepted this trade-off.
- Negative / trade-offs: every operator entry point is on port 4321, and driving the API from
  another host takes a deliberate `[rest] listen` with TLS and authentication.
- Negative / trade-offs: an operator who uses `[rest.tls]` renews two certificates on two
  schedules; the expiry warnings name both. A PKI certificate rarely names `127.0.0.1`, so an
  operator who reaches a loopback Operator plane through an SSH tunnel dials the certificate's host
  name, for example through an `/etc/hosts` entry; the manual says so.
  `opamp-fleetctl package fetch --cacert` names the CA that the Operator plane's certificate
  chains to. With a PKI certificate that is the PKI's CA, or nothing when the system's roots hold
  it.
- Negative / trade-offs: a body or a message over a link slower than about a kilobyte a second is
  refused. A peer that holds the floor exactly still holds its connection for as long as its body
  lasts (about eleven days for a 1 GiB upload), bounded by the connection cap alone.
- Negative / trade-offs: a peer needing more than 30 s for its headers is hung up on. A fleet
  reconnecting after a restart meets the connection cap if it is larger than the cap. The HTTP/2
  numbers are chosen, not yet measured against a real fleet.
- Negative / trade-offs: a response that stalls ends every stream of its HTTP/2 connection. A
  member whose download stalls loses its other requests on that connection and reconnects.
- Negative / trade-offs: a link slower than about 1 KiB/s cannot take a download or a large
  message. Such a link cannot take a Package at all.
- Negative / trade-offs: a stalled peer is cut only a window after its bytes first wait, a minute.
  Until then it holds its chunk, hyper's buffer and the kernel's send buffer.
- Negative / trade-offs: the listener keeps one timer for each connection with bytes waiting, since
  hyper does not poll a stalled body.
- Negative / trade-offs: without `TCP_NOTSENT_LOWAT`, the system wakes a blocked writer only once
  a third of the send buffer has drained. That buffer grows to megabytes on a fast connection. On
  Windows and macOS the listener does not set the option. There a peer that takes a little more
  than the floor may be cut when its connection's send buffer has grown, up to about 20 KiB/s.
- Negative / trade-offs: a chunk read on demand adds the latency of one read from the store to the
  download.
- Negative / trade-offs: `hivevm-transport`'s listener has a setting for the cut's callback, an
  addition under [DEV-crates-cut-by-concern §1](DEV-crates-cut-by-concern.md).
- Negative / trade-offs: an instance that reads nothing for a whole interval, overloaded rather
  than lost, loses its Agents to the others. Its connections come back spread by the drawn delay.
  A stall of the Server's handling is not such a case (clause 40). But a peer that sends eight
  messages or the message limit ahead of its answers is read no further, and answered no ping,
  until one is handled.
- Negative / trade-offs: a message counts only once it has arrived whole. A `ServerToAgent` that
  takes longer than an interval to arrive, near the message limit on a slow link, ends the
  connection before it is complete. It is sent again after the reconnect.
- Negative / trade-offs: an upstream that freezes holds a Gateway's forward of a downstream Agent's
  report for up to an interval. The Gateway reads that Agent's connection on meanwhile and answers
  its pings, as the Server does. So the Agents behind it keep their connections to it, unless they
  send more than the eight messages the Gateway lets wait.
- Negative / trade-offs: a heartbeat interval set very short makes the silence bound as short. One
  second means a connection that is silent for a second ends.
- Negative / trade-offs: opening gets one interval per address and no more.
  - At a heartbeat of one second, a link whose round trip is above about 300 milliseconds cannot
    finish the TCP connection, the TLS handshake and the upgrade in time. No connection comes up.
  - Each address not reached delays the connection by an interval.
  - An attempt that reaches none takes one interval for the resolution and one per address before
    it fails.
- Negative / trade-offs: a connection that is quiet in both directions carries a ping and a pong
  every half interval, a few bytes each.
- Negative / trade-offs: a throttled WebSocket Client disconnects and returns after 30 s, as the
  Baseline asks, so throttling costs a host up to 30 s of reports from every Agent on that
  connection. On its return a `burst` of 300 lets one full report from each Agent through.
- Negative / trade-offs: the rate-limit defaults leave little headroom: 256 Agents at a 30 s
  heartbeat send about 8.5 messages a second against 10. A shorter offered heartbeat on a host
  near 256 Agents needs a higher `messages_per_sec`, and the startup warning says so.
- Negative / trade-offs: a downstream peer behind a Gateway that names a neighbour's
  `instance_uid` drains that Agent's bucket, and the neighbour is throttled. This is no worse than
  what [CLT-modes-and-gateway-bounds](CLT-modes-and-gateway-bounds.md) accepts behind a Gateway,
  where such a peer takes over the neighbour's route. The Gateway's aggregate, which every Agent
  behind that Gateway shares, bounds a peer that cycles uids.
- Negative / trade-offs: an over-limit download waits on the Client before it asks again
  ([PKG-signed-packages-and-delivery §47](PKG-signed-packages-and-delivery.md)), so a member over
  its rate receives its Package later.
- Negative / trade-offs: a throttled `agent_disconnect` is not processed. Over a WebSocket the
  record is marked disconnected when the socket closes. Over plain HTTP it stays connected until
  it goes stale.
- Negative / trade-offs: the Baseline describes `UNAVAILABLE` as an overloaded Server, and here it
  answers one host or Gateway over its rate while the Server has time to spare. The Agent sees no
  difference, and the protocol has no other retryable answer.
- Negative / trade-offs: an aggregate audit entry names the peer address, not the host, because
  SEC-audit-records-chained aggregates by address. Behind a NAT or a Gateway only the first ten
  entries of each second name the host or the Agent.
- Follow-ups:
  - measuring the HTTP/2 bounds against a real fleet;
  - reducing clauses 21 and 22 to the framework's defaults once axum installs the timer;
  - rate limits weighted by message kind;
  - the running Server's daily expiry check reads the file, not the certificate it serves, so a
    file replaced without a restart silences the warning while the old certificate is still
    served; this holds for `[tls]` and `[rest.tls]` alike, and is a fix within the expiry rule of
    OPS-operator-program-fleetctl;
  - whether to reload certificates without a restart;
  - whether operators present client certificates on the Operator plane;
  - whether a listener honours a client whose first suite is ChaCha20-Poly1305, once rustls offers
    such a setting or a fleet reports hosts without AES instructions;
  - whether the CNSA 2.0 profile, once it is a standard, warrants a mode that offers AES-256-GCM
    alone;
  - the Gateway's refusal measure has no reason for a write below the floor;
  - the read floor's cuts reach no audit record.

  A send blocked on a peer that reads nothing has its bound in this ADR, elsewhere, or none:
  - on the Server's endpoint, every send races the cut (clause 30);
  - on the Gateway, the hand-over of a Server message to a downstream peer never waits
    ([CLT-modes-and-gateway-bounds §34](CLT-modes-and-gateway-bounds.md));
  - the Gateway's send of an upstream message ends with its connection once nothing arrives for
    an interval (clause 34). No bound of its own ends it while something still arrives.
    [CLT-modes-and-gateway-bounds](CLT-modes-and-gateway-bounds.md) leaves
    that bound open on purpose.

## Enforcement

Every test named below verifies this ADR. A test that also verifies Q-2
or `CLT-modes-and-gateway-bounds` says so where it is listed.

The transports and the message size limit (clauses 1 to 3):

-
  [`crates/fleet-server/tests/http_transport.rs`](../../crates/fleet-server/tests/http_transport.rs):
  `gzip_request_bodies_are_accepted`, `an_oversized_request_body_is_refused_with_413`,
  `a_gzip_body_that_inflates_past_the_limit_is_refused_with_413`,
  `transport_detection_rejects_a_missing_protobuf_content_type` (clauses 1, 3).
- [`crates/fleet-server/tests/ws_transport.rs`](../../crates/fleet-server/tests/ws_transport.rs):
  `a_framed_report_is_answered`, `an_oversized_frame_closes_the_connection_with_1009`
  (clauses 1, 3).
- [`crates/fleet-agent/src/config/mod.rs`](../../crates/fleet-agent/src/config/mod.rs):
  `scheme_selects_the_transport`, `rejects_an_unknown_scheme_and_unknown_keys` (clause 2);
  [`crates/fleet-agent/tests/http_transport_e2e.rs`](../../crates/fleet-agent/tests/http_transport_e2e.rs):
  `a_configuration_rollout_reaches_a_polling_client` (clause 2).
- [`crates/hivevm-transport/src/websocket.rs`](../../crates/hivevm-transport/src/websocket.rs):
  `every_websocket_reads_into_a_small_buffer_under_the_configured_limit` (clause 3). Both ends
  build their WebSocket configuration there, with the configured limit.
-
  [`crates/hivevm-opamp-connect/tests/client_connection.rs`](../../crates/hivevm-opamp-connect/tests/client_connection.rs):
  `a_websocket_message_larger_than_the_read_buffer_arrives_whole` (clause 3).
-
  [`crates/hivevm-opamp-connect/tests/server_endpoint.rs`](../../crates/hivevm-opamp-connect/tests/server_endpoint.rs):
  `an_oversized_message_left_unread_is_answered_by_a_graceful_close` (clause 3). The peer reads
  the `1009` close, not a reset.
-
  [`crates/fleet-agent/tests/interop_opamp_go.rs`](../../crates/fleet-agent/tests/interop_opamp_go.rs),
  in the interop job: `opamp_go_client_against_our_tls_and_admission`, on `wss` and `https`, and
  `our_client_against_opamp_go_server_requiring_a_client_certificate` (clauses 1, 5).

Reconnection, the cap on a named wait, and the bound on new connections (clause 4):

-
  [`crates/hivevm-transport/src/client/backoff.rs`](../../crates/hivevm-transport/src/client/backoff.rs):
  `backoff_doubles_and_caps_within_its_jittered_bounds`,
  `two_backoffs_do_not_produce_the_same_ladder`,
  `the_first_reconnect_after_a_lost_connection_is_drawn_over_thirty_seconds` and
  `a_named_wait_is_floored_at_the_next_step`;
-
  [`crates/hivevm-opamp-connect/src/client/ws.rs`](../../crates/hivevm-opamp-connect/src/client/ws.rs):
  `a_refused_upgrade_waits_its_retry_after_or_the_next_step`,
  `a_named_wait_past_the_cap_waits_the_cap`, `an_unavailable_of_a_day_waits_the_cap`,
  `an_honoured_unavailable_waits_the_named_wait_and_draws_nothing_on_top` and
  `consecutive_unavailables_grow_along_the_backoff_until_a_reply_is_handled`;
-
  [`crates/hivevm-opamp-connect/src/client/http.rs`](../../crates/hivevm-opamp-connect/src/client/http.rs):
  `refusals_that_name_no_wait_are_polled_at_growing_intervals`;
-
  [`crates/hivevm-transport/tests/server_listen.rs`](../../crates/hivevm-transport/tests/server_listen.rs):
  `new_connections_past_the_rate_are_answered_503_with_a_spread_retry_after`, at a rate of 20;
  `a_tls_connection_past_the_rate_is_answered_503_over_http_1_1`;
  `a_tls_connection_past_the_rate_that_sends_the_http2_preface_is_closed` and
  `a_plain_connection_past_the_rate_that_sends_the_http2_preface_is_closed`: a connection past the
  rate that speaks HTTP/2 anyway gets no answer and is closed;
-
  [`crates/hivevm-transport/src/server/listen.rs`](../../crates/hivevm-transport/src/server/listen.rs):
  `the_bucket_takes_its_rate_and_refills_at_it`, the rate of 200 a second without a listener;
- [`crates/fleet-server/src/config.rs`](../../crates/fleet-server/src/config.rs):
  `the_new_connection_rate_and_the_drain_are_bounded`, the default of 200 and the refused `0`.

No test drives a real listener at the default rate for a sustained period.

TLS 1.3 alone, the suite order, and plaintext on LOOPBACK alone (clauses 2 and 5 to 11):

- The build holds clause 5 as well. reqwest's `rustls-no-provider` feature refuses to build a
  client without the process-wide `ring` provider. A dependency that pulls `aws-lc-rs` fails to
  build in the Dev Container, which has no cmake.
  [`crates/fleet-server/tests/mutual_tls.rs`](../../crates/fleet-server/tests/mutual_tls.rs)
  exercises the rustls stack on both ends.
- [`crates/hivevm-tls/src/lib.rs`](../../crates/hivevm-tls/src/lib.rs):
  `the_provider_offers_tls_1_3_suites_alone` (clause 5);
  `the_provider_prefers_the_suites_with_256_bit_keys`: `provider()` lists AES-256-GCM,
  ChaCha20-Poly1305 and AES-128-GCM in this order, in a build with the feature and without
  (clauses 6, 7).
- In
  [`crates/hivevm-transport/src/server/listen.rs`](../../crates/hivevm-transport/src/server/listen.rs)
  (clauses 8 to 10). Each runs this project's client configuration or a client of a given suite
  list against a listener of `ServerTls::rustls_config`, the handshake in memory:
  - `this_projects_client_and_listener_negotiate_aes_256_gcm`: this project's client and listener
    negotiate `TLS13_AES_256_GCM_SHA384`;
  - `a_client_preferring_aes_128_gcm_gets_aes_256_gcm`: a client offering AES-128-GCM first, as Go
    does, still gets `TLS13_AES_256_GCM_SHA384`;
  - `a_client_without_aes_256_gcm_gets_chacha20_poly1305_before_aes_128_gcm`: a client offering
    ChaCha20-Poly1305 and AES-128-GCM gets ChaCha20-Poly1305;
  - `a_client_offering_aes_128_gcm_alone_still_connects`: a client offering only AES-128-GCM
    connects with `TLS13_AES_128_GCM_SHA256`;
  - `a_tls_listener_chooses_by_its_own_order_whatever_configuration_it_is_given`: a listener served
    by `Listener::with_tls` with a configuration that follows the client's order still gives a
    client in Go's order `TLS13_AES_256_GCM_SHA384`, over TCP.
- [`crates/hivevm-transport/src/loopback.rs`](../../crates/hivevm-transport/src/loopback.rs):
  `only_the_loopback_literals_are_loopback` (clause 11).
-
  [`crates/hivevm-transport/tests/server_listen.rs`](../../crates/hivevm-transport/tests/server_listen.rs):
  `a_client_offering_only_tls_1_2_is_refused` (clause 5),
  `a_plaintext_listener_off_the_loopback_is_refused` (clause 11).
-
  [`crates/hivevm-opamp-connect/tests/client_connection.rs`](../../crates/hivevm-opamp-connect/tests/client_connection.rs):
  `a_tls12_only_server_fails_the_handshake` (clause 5).
-
  [`crates/hivevm-opamp-connect/src/client/connection.rs`](../../crates/hivevm-opamp-connect/src/client/connection.rs):
  `plaintext_is_refused_off_the_loopback_literals` and
  `plaintext_off_the_loopback_is_refused_before_connecting` (clauses 2, 11).
- [`crates/fleet-agent/src/config/mod.rs`](../../crates/fleet-agent/src/config/mod.rs):
  `the_default_endpoint_is_wss_on_the_loopback`,
  `a_plaintext_endpoint_off_the_loopback_is_refused_at_startup` (clause 2).
- [`crates/fleet-server/src/config.rs`](../../crates/fleet-server/src/config.rs):
  `the_agent_plane_defaults_to_the_loopback`, `a_server_without_tls_is_refused_at_startup`
  (clauses 13, 15), `the_operator_plane_requires_authentication_off_the_loopback` (clause 14).
- [`crates/fleet-tools/src/fetch.rs`](../../crates/fleet-tools/src/fetch.rs):
  `a_server_signed_by_the_named_ca_is_trusted_and_only_then` (clause 5). `opamp-fleetctl` trusts
  the CA its `--cacert` names, and refuses the same Server without it.

The Server's outbound connections (clause 12):

- [SRV-state-stores-contract-pair §17](SRV-state-stores-contract-pair.md) and
  [SRV-state-stores-contract-pair §24](SRV-state-stores-contract-pair.md) name the tests of the
  store connections.
- [`crates/fleet-server/src/config.rs`](../../crates/fleet-server/src/config.rs):
  `the_audit_export_is_off_unless_named_and_never_plaintext_off_the_loopback`.
- [`crates/fleet-server/tests/audit_export.rs`](../../crates/fleet-server/tests/audit_export.rs):
  `without_an_export_section_the_server_opens_no_export_connection` and
  `over_https_the_export_trusts_ca_file_and_speaks_tls_1_3_alone`. The Server dials the receiver
  `[audit.export]` names, and nothing its environment names.

The two planes (clauses 13, 14, 15 and 20):

- [`crates/fleet-server/src/config.rs`](../../crates/fleet-server/src/config.rs):
  `the_operator_plane_defaults_to_loopback_and_is_configurable`,
  `two_planes_on_one_address_are_refused` (clauses 13, 14, 20), and
  `an_instance_of_one_plane_refuses_what_one_of_both_refuses_with_the_same_message`: an instance
  of one plane checks `[tls]`, `[rest.tls]` and the Operator plane's authentication as one of both
  does (clauses 14 to 17).
- [`crates/fleet-server/tests/packages.rs`](../../crates/fleet-server/tests/packages.rs):
  `the_artifact_is_served_where_the_agents_are_and_not_on_the_operator_plane`;
  [`crates/fleet-server/tests/auth.rs`](../../crates/fleet-server/tests/auth.rs):
  `the_rest_api_stays_open_on_its_own_listener_when_the_opamp_endpoint_is_guarded` (clause 13).
- [`crates/fleet-server/tests/mutual_tls.rs`](../../crates/fleet-server/tests/mutual_tls.rs):
  `a_client_certificate_is_required_in_the_handshake_on_the_agent_plane`. The Operator plane on
  its own listener serves a browser that presents no certificate (clauses 13, 15).
- [`crates/fleet-server-ha/tests/instances.rs`](../../crates/fleet-server-ha/tests/instances.rs), on
  PostgreSQL: `an_instance_of_one_plane_opens_closes_and_drains_that_plane_alone`. The instance
  binds that plane's address alone (clause 20). On a stop it closes that listener and ends its
  sessions with `1001` (clause 23).
-
  [`crates/fleet-server-ha/tests/stateless_instance.rs`](../../crates/fleet-server-ha/tests/stateless_instance.rs):
  `an_instance_of_one_plane_serves_that_plane_alone_and_runs_every_other_task`. Each instance
  listens on its own plane's port alone, and a failed bind names the plane (clause 20).

The Operator plane's own certificate (clauses 15 to 19):

- [`crates/fleet-server/tests/mutual_tls.rs`](../../crates/fleet-server/tests/mutual_tls.rs):
  `the_operator_plane_serves_its_own_certificate_and_the_agent_plane_keeps_the_fleets`. With
  `[rest.tls]`, the Operator plane presents that certificate and the Agent plane presents
  `[tls]`'s. Without it, both present `[tls]`'s (clauses 15, 16).
- [`crates/fleet-server/src/config.rs`](../../crates/fleet-server/src/config.rs):
  `rest_tls_takes_a_certificate_and_its_key_and_nothing_else`. A `[rest.tls]` missing `key_file`
  and one carrying `client_ca_file` are refused at startup, naming the key (clause 16).
- [`crates/fleet-server/src/listeners/tls.rs`](../../crates/fleet-server/src/listeners/tls.rs):
  `a_rest_tls_pair_is_checked_at_startup_and_served_on_the_operator_plane_alone`. A key that does
  not match its certificate, or a file that cannot be read, refuses the start, naming the file
  (clause 17).
- [`crates/fleet-server/src/trust/pki.rs`](../../crates/fleet-server/src/trust/pki.rs):
  `the_operator_planes_certificate_is_watched_once`. `pki::depended_on` lists
  `[rest.tls] cert_file`, and lists a file named in both sections once (clause 19).

Connection setup, the drain, the read floor, the connection cap and HTTP/2 (clauses 21 and 23 to
26):

-
  [`crates/fleet-server/tests/connection_setup.rs`](../../crates/fleet-server/tests/connection_setup.rs):
  `a_connection_that_never_finishes_its_headers_is_hung_up_on`,
  `an_established_session_outlives_the_header_bound` (clauses 21, 24).
- Clause 21's first-request bound, with the bound driven short, in
  [`crates/hivevm-transport/tests/server_listen.rs`](../../crates/hivevm-transport/tests/server_listen.rs):
  `a_peer_silent_before_its_first_request_is_hung_up_on`,
  `a_peer_silent_after_the_tls_handshake_is_hung_up_on`.
- Clause 24's floor, over real connections to `hivevm-transport`'s listener with the floor driven
  short. The tests run in real time, since a paused clock fires a socket's timeouts at once.
  [`crates/hivevm-transport/tests/server_listen.rs`](../../crates/hivevm-transport/tests/server_listen.rs):
  `a_body_that_never_arrives_is_answered_408`, `a_body_that_trickles_is_answered_408`,
  `a_slow_body_above_the_floor_is_taken_whole`;
  [`crates/hivevm-opamp-connect/tests/server_listen.rs`](../../crates/hivevm-opamp-connect/tests/server_listen.rs):
  `a_websocket_message_that_trickles_closes_with_1008`,
  `a_message_kept_open_by_pings_between_its_fragments_closes_with_1008`,
  `an_idle_websocket_stays_open`;
  [`crates/fleet-server/tests/packages.rs`](../../crates/fleet-server/tests/packages.rs):
  `an_upload_that_stops_is_answered_408_and_leaves_nothing_staged`, on the Operator plane.
- Clause 23, in
  [`crates/hivevm-opamp-connect/tests/server_listen.rs`](../../crates/hivevm-opamp-connect/tests/server_listen.rs):
  `a_spread_drain_closes_the_sessions_over_its_window` and
  `a_drain_cuts_a_stuck_websocket_session_at_its_deadline`;
  [`crates/fleet-server/tests/ws_transport.rs`](../../crates/fleet-server/tests/ws_transport.rs):
  `a_shutdown_closes_the_websocket_sessions_before_serve_returns`;
  [`crates/fleet-server/tests/shutdown_signal.rs`](../../crates/fleet-server/tests/shutdown_signal.rs):
  `sigterm_shuts_the_server_down_gracefully`.
- Clause 25: in
  [`crates/hivevm-transport/tests/server_listen.rs`](../../crates/hivevm-transport/tests/server_listen.rs),
  `connections_past_the_cap_are_refused_while_established_ones_keep_working`;
  in
  [`crates/hivevm-opamp-connect/tests/server_listen.rs`](../../crates/hivevm-opamp-connect/tests/server_listen.rs),
  `a_websocket_session_holds_its_place_of_the_cap`;
  in [`crates/fleet-server/src/config.rs`](../../crates/fleet-server/src/config.rs),
  `max_connections_defaults_per_plane_and_zero_is_refused`.
- Clause 26, with the frames written by hand, since the workspace has no HTTP/2 client:
  - `an_http2_peer_is_offered_a_hundred_streams_at_most` in
    [`crates/hivevm-transport/tests/server_listen.rs`](../../crates/hivevm-transport/tests/server_listen.rs):
    the listener's `SETTINGS` frame carries `SETTINGS_MAX_CONCURRENT_STREAMS` of 100;
  - `an_http2_peer_that_answers_no_ping_is_dropped` in
    [`crates/hivevm-transport/src/server/listen.rs`](../../crates/hivevm-transport/src/server/listen.rs),
    with both keep-alive bounds driven short;
  - `a_listener_pings_http2_every_thirty_seconds_and_waits_twenty` in the same file: a listener
    built without the test's seam carries the stated keep-alive bounds.

The write floor and the end of a session (clauses 27 to 33). Each of these tests also verifies
Q-2, except the three that decide clause 33:

-
  [`crates/hivevm-transport/tests/server_listen.rs`](../../crates/hivevm-transport/tests/server_listen.rs),
  against a listener whose floor `with_pace` drives short:
  - `a_response_its_peer_does_not_read_ends_with_its_connection` (clauses 27, 28). The peer speaks
    HTTP/1.1 and reads nothing of a large body.
  - `an_http2_stream_whose_window_stays_closed_ends_with_its_connection` (clauses 27, 28). The peer
    answers pings and keeps the stream's window at zero.
  - `a_response_its_peer_takes_at_the_floor_is_not_cut` (clauses 27, 32), with the socket's
    buffers as the system sizes them, on Linux;
  - `a_response_that_waits_on_its_own_source_is_not_cut` (clause 27);
  - `a_body_that_waits_on_its_source_before_each_chunk_is_judged_by_its_peer_time` (clauses 27,
    28). The peer opens an HTTP/2 stream's window far below the floor;
  - `the_last_slice_of_an_http2_body_its_peer_opens_a_byte_at_a_time_is_cut` (clauses 27, 28). A
    body of one slice is judged as every slice before the last.
-
  [`crates/hivevm-opamp-connect/tests/server_listen.rs`](../../crates/hivevm-opamp-connect/tests/server_listen.rs),
  against a listener whose floor `with_pace` drives short:
  - `a_websocket_peer_that_reads_nothing_is_cut_below_the_floor` (clauses 27, 28);
  - `a_close_frame_its_peer_does_not_take_ends_the_session_below_the_floor` (clauses 27, 28);
  - `each_cut_is_told_to_the_application_with_the_peer` (clause 31).
-
  [`crates/hivevm-transport/src/server/listen.rs`](../../crates/hivevm-transport/src/server/listen.rs):
  - `a_held_connection_is_woken_for_writing_at_the_floor` (clause 32), on Linux;
  - `an_http2_stream_whose_peer_stops_reading_queues_about_two_slices` (clauses 27, 28). A stalled
    HTTP/2 stream holds less than two slices, not hyper's default of 400 KiB.
  - `an_http2_peer_that_strands_a_response_behind_a_lowered_window_is_cut`,
    `an_http2_peer_that_ends_its_request_and_strands_the_response_is_cut` and
    `an_http2_peer_that_strands_a_response_while_it_reads_another_is_cut` (clauses 27, 28). The
    peer leaves a response's tail stranded behind a stream window it keeps closed.
  - `an_http2_peer_that_takes_the_whole_response_keeps_its_connection` and
    `a_real_http2_client_reading_above_the_floor_keeps_its_connection` (clause 27).
- [`crates/hivevm-transport/src/server/pace.rs`](../../crates/hivevm-transport/src/server/pace.rs):
  - `bytes_taken_before_a_write_waits_do_not_count_for_its_first_window` (clause 27);
  - `a_body_window_paused_after_its_end_is_judged_without_its_clock` (clause 27). A window that ran
    whole is judged on the next turn, though its body then waits on its source.
  - `a_stranded_tail_is_cut_whatever_the_peer_takes_of_another_stream` (clauses 27, 28). Each
    blocked stream is judged on its own data.
- [`crates/hivevm-opamp-connect/src/server.rs`](../../crates/hivevm-opamp-connect/src/server.rs):
  - `a_1009_close_at_decode_its_peer_does_not_take_ends_when_the_connection_is_cut` (clause 30);
  - `a_peer_that_trickles_after_the_close_is_dropped_within_the_drain_time`: the drain ends after
    its time, after the `1009` close of clause 3 (clause 33);
  - `a_peer_that_floods_after_the_close_is_dropped_after_the_drain_bytes`: the drain ends after
    its bytes, after the `1009` close of clause 3 (clause 33);
  - `a_session_ended_by_a_revocation_reads_on_after_its_1008_close`: the cut of clause 30 does not
    shorten the drain (clause 33).
-
  [`crates/hivevm-opamp-connect/tests/server_endpoint.rs`](../../crates/hivevm-opamp-connect/tests/server_endpoint.rs):
  - `a_send_blocked_on_a_peer_that_reads_nothing_ends_when_the_connection_is_cut` (clause 30);
  - `a_close_frame_blocked_on_a_peer_that_reads_nothing_ends_when_the_connection_is_cut`
    (clause 30), for each of `1001`, `1008` and `1009`.
-
  [`crates/fleet-server/src/agent_plane/transport.rs`](../../crates/fleet-server/src/agent_plane/transport.rs):
  - `a_download_its_peer_does_not_read_holds_no_blocking_thread` (clause 29). The runtime has one
    blocking thread, and a `spawn_blocking` still runs while the download waits.
  - `a_download_reads_one_chunk_ahead_of_its_peer_at_most` (clause 29).
-
  [`crates/fleet-server/src/agent_plane/agent_cases.rs`](../../crates/fleet-server/src/agent_plane/agent_cases.rs):
  - `a_session_its_guard_ended_is_cut_at_once_and_its_end_recorded_once` (clause 30).
-
  [`crates/fleet-server/src/stores/audit_log.rs`](../../crates/fleet-server/src/stores/audit_log.rs):
  - `cuts_below_the_write_floor_are_aggregated_as_refusals` (clause 31).
- [`crates/fleet-server/src/fleet.rs`](../../crates/fleet-server/src/fleet.rs):
  - `a_stalled_write_names_the_serial_and_the_cas_role_where_no_host_is_named` (clause 31).
- [`crates/fleet-server/tests/mutual_tls.rs`](../../crates/fleet-server/tests/mutual_tls.rs):
  - `a_session_blocked_in_a_send_ends_when_its_certificate_is_revoked` (clause 30);
  - `a_session_blocked_in_a_send_ends_when_its_certificate_expires` (clause 30);
  - `a_stalled_download_leaves_one_write_stalled_entry_naming_the_peer` (clause 31);
  - `a_stalled_response_on_the_operator_plane_leaves_one_entry_naming_that_plane` (clause 31). The
    instance opens both planes, and the one entry names the Operator plane.

A silent WebSocket (clauses 34 to 40):

-
  [`crates/hivevm-opamp-connect/src/client/ws.rs`](../../crates/hivevm-opamp-connect/src/client/ws.rs):
  - `a_connection_on_which_nothing_arrives_for_a_heartbeat_interval_is_ended` (clauses 34, 37);
  - `a_server_that_answers_only_pings_keeps_the_connection` (clauses 34, 35);
  - `the_bounds_follow_the_heartbeat_and_are_thirty_seconds_without_one` (clause 35);
  - `a_session_busy_for_longer_than_an_interval_keeps_a_live_connection` (clause 34).
- [`crates/hivevm-transport/src/client/ws.rs`](../../crates/hivevm-transport/src/client/ws.rs):
  - `the_pong_is_given_the_rest_of_the_interval_from_its_ping` (clause 34);
  - `an_upgrade_that_is_never_answered_fails_within_the_bound`,
    `an_address_not_reached_within_its_interval_gives_way_to_the_next`,
    `a_first_address_that_refuses_gives_way_to_the_next`,
    `an_http_answer_on_the_first_address_ends_the_attempt`,
    `an_answer_that_is_no_http_on_the_first_address_ends_the_attempt` and
    `the_tls_server_name_is_the_endpoints_name` (clause 36).
- `a_probe_of_an_endpoint_that_never_answers_fails_within_the_bound` (clause 36), in
  [`crates/hivevm-opamp-connect/src/client/connection.rs`](../../crates/hivevm-opamp-connect/src/client/connection.rs).
- [`crates/fleet-agent/src/gateway/mod.rs`](../../crates/fleet-agent/src/gateway/mod.rs):
  - `an_upstream_connection_on_which_nothing_arrives_is_ended_and_its_agents_placed_anew`
    (clauses 34, 37);
  - `an_upstream_that_answers_pings_keeps_its_connection` (clause 34);
  - `an_upstream_that_never_answers_the_upgrade_fails_the_forward_within_the_bound` (clause 36);
  - `an_ended_upstream_connection_is_closed_towards_the_server` (clause 37).
- [`crates/fleet-server/tests/ws_transport.rs`](../../crates/fleet-server/tests/ws_transport.rs):
  `the_server_answers_a_ping_with_a_pong` (the Server's side of clause 34).
- [`crates/hivevm-opamp-connect/src/server.rs`](../../crates/hivevm-opamp-connect/src/server.rs)
  (clause 40):
  - `a_ping_is_answered_while_a_message_is_handled`;
  - `the_messages_of_one_connection_are_handled_one_at_a_time_and_answered_in_order`;
  - `a_connection_with_eight_messages_waiting_is_read_no_further_until_one_is_handled` (Q-2);
  - `a_connection_with_the_limit_in_bytes_waiting_is_read_no_further_until_one_is_handled` (Q-2);
  - `messages_before_a_peers_close_are_handled_and_their_replies_reported_unsent`.
- [`crates/fleet-server-ha/tests/g20.rs`](../../crates/fleet-server-ha/tests/g20.rs):
  `g20_a_frozen_instance_s_agents_are_carried_by_the_others_within_the_bounds`. It runs the
  failover with the instance stopped by `SIGSTOP` rather than killed, under G-20's bounds.

The rate limit (clauses 41 to 48):

- `crates/fleet-server/src/trust/agent_rate.rs`:
  - `a_bucket_starts_full_and_refills_at_the_configured_rate` (clause 41);
  - `a_full_table_evicts_the_bucket_used_least_recently` and `both_tables_are_bounded`
    (clause 47).
- `crates/fleet-core/src/rate.rs`, the buckets and tables the Server and the Gateway share, each
  also verifying `CLT-modes-and-gateway-bounds`:
  `a_bucket_starts_full_refills_continuously_and_holds_no_more_than_its_burst` (clause 41),
  `a_full_table_forgets_the_bucket_used_least_recently` and
  `an_ipv6_peer_is_counted_by_its_64_and_a_mapped_one_as_ipv4` (clause 47).
- `crates/fleet-server/src/config.rs`:
  - `the_agent_rate_limit_defaults_and_refuses_zero`: the defaults are 10, 300, 500 and 10 000, a
    `0` in any key is refused naming it, and an unknown key is refused (clause 41);
  - `a_limit_below_the_heartbeat_for_256_agents_warns_naming_both_keys`: `messages_per_sec = 5`
    with `heartbeat_interval_secs = 30` warns, naming both keys, and starts. The defaults do not
    warn (clause 42).
- `crates/fleet-server/tests/ws_transport.rs`:
  `a_session_past_its_burst_is_answered_unavailable_with_retry_info`. A member sends `burst + 1`
  messages, and the last reply carries `Unavailable`, a `retry_info` of exactly 30 s and the
  message's `instance_uid`. The connection stays open, and the Agent's record is unchanged. Once
  the bucket refills, the Server processes the next message with `ReportFullState` set (clauses
  43, 44, 46).
- `crates/fleet-server/tests/http_transport.rs`:
  `a_poller_past_its_burst_is_answered_unavailable_in_the_body`: a `200` carrying the same
  `ServerToAgent`, never a `429` or a `503` (clause 44).
- `crates/fleet-server/src/fleet/session.rs`: `unavailable_tells_the_agent_when_to_retry`. Every
  `Unavailable` of this Server carries a `retry_info` of `RETRY_AFTER` and the `instance_uid` it
  answers (clauses 44, 46).
- `crates/fleet-server/tests/packages.rs`:
  `a_download_past_the_limit_is_answered_429_after_thirty_seconds`. A member over its rate gets
  `429` with `Retry-After: 30`, and its next download is admitted once the bucket refills. The
  refusal counts no failure toward the failed-admission throttle of
  [SEC-admission-bootstrap-ca-optional §19](SEC-admission-bootstrap-ca-optional.md) (clauses 43,
  45).
- `crates/fleet-server/tests/mutual_tls.rs`:
  - `a_download_costs_a_token_of_the_hosts_bucket` (clause 43);
  - `a_throttled_message_leaves_an_aggregated_refusal_naming_the_host`: beyond ten a second, the
    entries are counted in `agent_rate.throttled.aggregated` (clause 48);
  - `every_unavailable_reply_names_the_agent_it_answers`: each of these carries the message's
    `instance_uid` (clause 46):
    - the throttled reply;
    - the Agent-record ceiling;
    - a CSR held back for its audit record;
    - the full enrolment queue;
    - the closed enrolment window.
- `crates/fleet-server/src/stores/audit_log.rs`:
  `a_throttle_refusal_that_finds_the_channel_full_is_counted_unrecorded` (clause 48).
- `crates/fleet-agent/tests/gateway_revocation_e2e.rs`:
  `a_throttled_agent_behind_a_gateway_hears_unavailable_and_its_neighbour_does_not`. Two Agents
  ride one folded connection to a marked Gateway, and one floods. It alone receives the
  `Unavailable`, routed by its `instance_uid`. The Server keeps processing the other's reports
  (clauses 44, 46, and the bucket rule of
  [CLT-modes-and-gateway-bounds §26](CLT-modes-and-gateway-bounds.md)).

These tests verify the bucket a message is counted in, which
[CLT-modes-and-gateway-bounds §26](CLT-modes-and-gateway-bounds.md) decides, and so also verify
`CLT-modes-and-gateway-bounds`. They pin what clause 43 counts as well:

- in `crates/fleet-server/src/trust/agent_rate.rs`:
  `a_host_is_one_bucket_whatever_its_agents_report`,
  `a_member_certificate_without_a_host_is_counted_by_issuer_and_serial`,
  `an_enrolment_connection_is_counted_by_its_peer_address`,
  `marking_a_gateway_takes_effect_at_the_next_message`,
  `behind_a_gateway_a_message_passes_its_agents_bucket_and_the_aggregate` and
  `a_message_naming_no_agent_behind_a_gateway_counts_in_the_aggregate_alone`;
- in `crates/fleet-server/tests/mutual_tls.rs`:
  `two_certificates_of_one_host_share_a_bucket_and_two_hosts_do_not` and
  `a_bootstrap_certificate_shared_by_two_addresses_is_two_buckets`.

These tests of the transports, the read bounds and the rate limit also verify Q-2:

- `a_full_table_evicts_the_bucket_used_least_recently` and `both_tables_are_bounded`;
- `a_throttle_refusal_that_finds_the_channel_full_is_counted_unrecorded`;
- `a_connection_that_never_finishes_its_headers_is_hung_up_on` and
  `a_peer_silent_before_its_first_request_is_hung_up_on`;
- `an_upload_that_stops_is_answered_408_and_leaves_nothing_staged`,
  `a_body_that_trickles_is_answered_408` and `a_websocket_message_that_trickles_closes_with_1008`;
- `an_unavailable_of_a_day_waits_the_cap` and `a_named_wait_past_the_cap_waits_the_cap`;
- `connections_past_the_cap_are_refused_while_established_ones_keep_working` and
  `a_websocket_session_holds_its_place_of_the_cap`;
- `an_http2_peer_is_offered_a_hundred_streams_at_most`,
  `an_http2_peer_that_answers_no_ping_is_dropped` and
  `a_listener_pings_http2_every_thirty_seconds_and_waits_twenty`.

**Not mechanically decidable:** clause 22, the one place of clause 21, the one `Handle` of
clause 23, and clause 38.

- Clause 21: review keeps every plane an instance opens on `listen::plane`.
- Clauses 21 and 26: review checks that every listener goes through `Listener::serve`, so every
  listener carries the bounds.
- Clause 22: the 10-second handshake deadline is a named constant in `listen.rs`, and no test
  waits it out.
- Clause 23: review keeps the listeners an instance opens on one `Handle`.
- Clause 38: a test cannot observe the absence of a socket option without asserting on the
  implementation. Review checks that no keepalive or user timeout is set.
