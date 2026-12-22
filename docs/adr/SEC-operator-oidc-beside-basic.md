# SEC-operator-oidc-beside-basic: Both transports over TLS 1.3 with the 256-bit suites first, two planes split by audience, every input bounded, writes held to the pace floor, a silent WebSocket ended, capped waits, and admission by client certificate and revocation, with the Operator plane also signing in with OIDC beside Basic

- **Status:** 🟡 proposed
- **Date:** 2026-11-15
- **Deciders:** Markus Brigl
- **Applies to:** the OpAMP endpoint and both transports in `crates/fleet-server/src/agent_plane/transport.rs` and `crates/fleet-agent/src/connection/transport.rs`, TLS and the order of the cipher suites of `hivevm_tls::provider()` in `crates/hivevm-tls/src/lib.rs`, `crates/fleet-server/src/listeners/tls.rs` and `crates/fleet-agent/src/connection/tls.rs`, the plaintext rule in `crates/hivevm-transport/src/loopback.rs` and `crates/hivevm-opamp-connect/src/client/connection.rs`, the reconnect delays in `crates/hivevm-transport/src/client/backoff.rs` and `crates/hivevm-opamp-connect/src/client/ws.rs`, the wait an `Unavailable` names in `crates/hivevm-opamp/src/client/protocol.rs`, how every listener binds, serves, chooses its suite, reads a request body or a WebSocket message and writes to a peer in `crates/hivevm-transport/src/server/` (`ServerTls::rustls_config` and `Listener::with_tls` among it) and `crates/hivevm-opamp-connect/src/server.rs` (`serve_socket` with its sends and close frames), how long a WebSocket an Agent, a Client or a Gateway opens to a Server may stay silent in `crates/hivevm-opamp-connect/src/client/ws.rs` (`run`, `run_from` and `serve`), `crates/hivevm-transport/src/client/ws.rs` (the opening, `Silence` and `Liveness`) and the Gateway's upstream pool in `crates/fleet-agent/src/gateway/pool.rs`, the package upload in `crates/fleet-server/src/operator_plane/api.rs` and `crates/fleet-server/src/operator_plane/api/packages.rs`, the package download (`read_chunks`, `admit_download`) and the `Outbound` of the Server's `Session` in `crates/fleet-server/src/agent_plane/transport.rs` and `crates/fleet-server/src/agent_plane/agent_cases.rs`, `crates/fleet-server/src/listeners/listen.rs` and `crates/fleet-server/src/program.rs`, the `rustls` features in `Cargo.toml`, the `listen`, `max_connections`, `max_new_connections_per_sec`, `[rest]`, `[tls]`, `[rest.tls]` and `[agent_rate_limit]` keys of `server.toml` with their parsing, startup checks and warning in `crates/fleet-server/src/config.rs`, `crates/fleet-server/src/trust/sections.rs` and `crates/fleet-server/src/listeners/sections.rs`, the certificates `server pki status` lists and the running Server watches in `crates/fleet-server/src/trust/pki.rs`, `config/server.toml`, the message limit in `crates/fleet-server/src/trust/agent_rate.rs`, `on_message` and `on_unreadable` of the Server's handler, the enrolment refusals in `enrol` of `crates/fleet-server/src/agent_plane/agent_cases.rs`, every `Unavailable` reply in `crates/fleet-server/src/agent_plane/agent_cases.rs`, `crates/fleet-server/src/fleet/session.rs` and `crates/fleet-server/src/fleet/approval.rs`, the `agent_rate.throttled` and `write.stalled` audit events, every outbound connection the Server opens, and every document that names the TLS 1.3 suites or their order, or tells an operator which certificate the Operator plane serves or how a browser or `opamp-fleetctl` trusts it; admission on `/v1/opamp`, the package download route and `/v1/gateway/revocations` in `crates/fleet-server/src/agent_plane/transport.rs`, their guard and the list's composition in `crates/fleet-server/src/agent_plane/agent_cases.rs`, the list's path and body in `crates/fleet-core/src/revocation_list.rs`, `crates/fleet-server/src/listeners/tls.rs` and `crates/fleet-server/src/trust/ca.rs`, the Operator plane's credential and guard in `crates/fleet-server/src/operator_plane/credentials.rs`, `crates/fleet-server/src/operator_plane/api.rs` and `crates/fleet-server/src/operator_plane/operator_cases.rs`, admission throttling in `crates/fleet-server/src/trust/throttle.rs`, the WebSocket session loop and the close frame `crates/hivevm-opamp-connect/src/server.rs` sends, the serial numbers `crates/fleet-server/src/trust/ca.rs` assigns, the revocation list in `crates/fleet-server/src/trust/revocation.rs` and `crates/fleet-server/src/stores/fs/revocation.rs`, the `/api/v1/revocations` route, the reading of a CSR in `crates/fleet-server/src/trust/ca.rs` and its handling in `crates/fleet-server/src/fleet/approval.rs`, the Client's identity, CSR and renewal in `crates/fleet-agent/src/config/mod.rs`, `crates/fleet-agent/src/connection/tls.rs` and `crates/fleet-agent/src/connection/csr.rs`, the identity it presents on a download in `crates/fleet-agent/src/packages/mod.rs`, the `[tls]`, `[client_ca]`, `[enrolment]`, `[admission_throttle]` and `[rest.auth]` sections of `server.toml`, the `[tls]` section of `supervisor.toml`, an `[auth]` section in either file, the Server's `hash-credential` and `pki status` commands in `crates/fleet-server/src/program.rs`, the `CertificateSigner` port in `crates/fleet-server/src/trust/signing.rs` and every PKCS#11 adapter beside the local CA in `crates/fleet-server/src/trust/pkcs11.rs` and `crates/fleet-core/src/pkcs11.rs`, the signing of bootstrap certificates in `crates/fleet-server/src/trust/bootstrap.rs` and the reading of the bootstrap CA's key in `crates/fleet-server/src/program.rs`, the `[pkcs11]` section of `server.toml` and its parsing in `crates/fleet-server/src/trust/sections.rs`, `config/server.toml`, the `pki init`, `pki token-init` and `pki bootstrap-ca` commands in `crates/fleet-tools/src/pki.rs`, the `cryptoki` dependency of the Server and of `crates/fleet-tools` in `Cargo.toml` and `deny.toml`, SoftHSM2 with its `softhsm2.conf` and token directory in the Dev Container and on the CI runner, `docs/ARCHITECTURE.md`, and every document that tells an operator where the CA keys live, or which settings `[enrolment]` needs; the Operator plane's guard and its `401` in `crates/fleet-server/src/operator_plane/api.rs`, the token validation and the issuer's key cache beside it, the actor of every Operator-plane audit entry, the sign-in of the bundled UI under `crates/fleet-server/static/`, the Operator plane's Content Security Policy, the `[rest.auth.oidc]` section of `server.toml` and its parsing in `crates/fleet-server/src/operator_plane/sections.rs`, the `jsonwebtoken` dependency in `Cargo.toml` and `deny.toml`, the outbound connection to the issuer, and every document that tells an operator how to sign in
- **Supersedes:** [SEC-tls13-transports-bounded](SEC-tls13-transports-bounded.md), [SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md)

## Context

This ADR carries every clause of
[SEC-tls13-transports-bounded](SEC-tls13-transports-bounded.md) and
[SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md) and changes three of
them, so that the Operator plane also signs in with OpenID Connect beside Basic:

- the guard of the Operator plane
  ([SEC-admission-bootstrap-ca-optional §13](SEC-admission-bootstrap-ca-optional.md));
- the rule that its credential carries no rights
  ([SEC-admission-bootstrap-ca-optional §16](SEC-admission-bootstrap-ca-optional.md));
- the purposes the Server dials out for
  ([SEC-tls13-transports-bounded §12](SEC-tls13-transports-bounded.md)).

It adds five clauses: the bearer token, the issuer's keys, the library, the bundled UI's sign-in,
and the audit of who acted. The two fold into one ADR because two things change together: the
guard of the Operator plane, which SEC-admission-bootstrap-ca-optional decides, and the outbound
connection to the issuer, which SEC-tls13-transports-bounded bounds.

**Clause map.** SEC-tls13-transports-bounded's clauses keep their numbers, and
SEC-admission-bootstrap-ca-optional's follow them, each its old number plus 48. On acceptance, a
citation of SEC-tls13-transports-bounded §*n* moves to §*n* of this ADR, and one of
SEC-admission-bootstrap-ca-optional §*n* to §*n* + 48.

| Old clauses | Clauses here | Change |
|---|---|---|
| SEC-tls13-transports-bounded §1–§11 and §13–§48 | 1–11 and 13–48 | none |
| SEC-tls13-transports-bounded §12 | 12 | the issuer is a fourth purpose of the Server's outbound connections |
| SEC-admission-bootstrap-ca-optional §1–§12 | 49–60 | none |
| SEC-admission-bootstrap-ca-optional §13 | 61 | the Operator plane is guarded by Basic, OIDC or both |
| SEC-admission-bootstrap-ca-optional §14 and §15 | 62 and 63 | none |
| SEC-admission-bootstrap-ca-optional §16 | 64 | the operators' credentials, a Basic credential and a token, carry no rights |
| SEC-admission-bootstrap-ca-optional §17–§41 | 65–89 | none |
| none | 90–94 | new: the bearer token, the issuer's keys, the library, the bundled UI, the audit |

The Operator plane is guarded as a whole by `[rest.auth]`, Basic only
([SEC-admission-bootstrap-ca-optional §13](SEC-admission-bootstrap-ca-optional.md)).
Every route, the UI at `/` included, answers `401` with
`WWW-Authenticate: Basic realm="opamp"`, and the browser's native prompt is the login. The
operators' credential is the only one and carries no roles
([SEC-admission-bootstrap-ca-optional §16](SEC-admission-bootstrap-ca-optional.md)).
SEC-admission-bootstrap-ca-optional rejected pluggable authenticators for its own change and named
the plane's guard as the seam where one could be added later.

Companies that run a fleet sign their people in through an identity provider. Basic credentials
in `server.toml` are then a second list of people, kept apart from the one that decides who works
there, and the audit names a user name that nothing outside the Server knows. Keycloak is the
provider the project tests against; OpenID Connect is what it and every comparable provider speak.

Basic stays useful: `curl` and scripts send it without a token exchange, and it works while the
identity provider is down. The specification's Non-Goal "Authorization and multi-tenancy" stays as
it is: this change decides who gets in, not what a person may do. A later rights model will be
defined in the Server and must find each person again across sessions, so the person's key is the
token's issuer and subject, never a name or an e-mail address.

The build constrains the token library: TLS and signatures run on *ring*, and `deny.toml` bans
`aws-lc-rs` and OpenSSL
([SEC-tls13-transports-bounded §5](SEC-tls13-transports-bounded.md)).
`reqwest` is already a dependency and speaks TLS 1.3 alone.

A reader without this conversation would expect the UI's token in a cookie or browser storage, a
client secret in `server.toml`, and rights read from the token's roles. This ADR decides against
all three.

### Transport and the two planes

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
membership (clauses 49 to 89).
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
  (clause 80,
  clause 81), runs only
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
(clauses 53 and 54). From there on,
none of these bounds how many messages an admitted peer sends:

- the connection cap (clause 25) bounds sockets;
- the message size limit (clause 3) bounds each message;
- the pace floor (clause 24) bounds how slowly a message may arrive;
- the throttle of failed admissions
  (clause 67) counts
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
  (clause 60), so a limit
  keyed on it alone binds nothing: a peer chooses a new uid for each message. A certificate an
  operator provisioned outside the CSR flow names no host until it is first renewed. It is still
  one certificate, told apart by its issuer and serial (`CertId` in
  [`revocation.rs`](../../crates/fleet-server/src/trust/revocation.rs)).
- **A Gateway carries other hosts' Agents.** Behind a marked Gateway every Agent arrives under the
  Gateway's certificate
  (clause 59,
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

### Admission and revocation

**A fleet that enrols by token alone needs no bootstrap CA.**
[SEC-enrolment-bootstrap-or-token §9](SEC-enrolment-bootstrap-or-token.md) puts `token_listen` into
the `[enrolment]` section of `server.toml`. Were `bootstrap_ca_file` required there, an operator who
enrols every host by token would still have to make a bootstrap CA. The Agent plane would then trust
that CA in every handshake, though no host ever presents a certificate from it. A root that nobody
needs is still a root: whoever holds its key, or a certificate it issued, reaches the enrolment path
of the Agent plane. Q-1, *Secure by default*, asks for no more trust than a configuration uses.

**What the human decided on 2026-12-09.**

- `[enrolment]` needs `bootstrap_ca_file` or `token_listen`, or both. Without a bootstrap CA no
  bootstrap certificate passes the handshake, the Agent plane trusts the client CA alone, and a
  host enrols by token.
- Without a bootstrap CA, `POST /api/v1/bootstrap-certificates` answers `409`, naming
  `bootstrap_ca_file`, as it answers today for a missing key.
- A key setting of the bootstrap CA without `bootstrap_ca_file` fails startup, naming the setting.
- Without a bootstrap CA, a certificate that no CA of the client CA file issued directly fails
  admission, rather than becoming a member's (decided on 2026-12-10 with the acceptance).

G-17 asks that every connection a Client opens to the Server be TLS 1.3 with a client certificate
in its handshake. It asks that the Server admit an Agent only over an unrevoked certificate of the
fleet's client CA, and that a certificate speak only for the Agents of its own host. The
[specification](../SPECIFICATION.md)'s Strategy *Security before convenience* and Q-1 *Secure by
default* ask for a refusal that names the setting wherever a configuration would weaken this. TLS
(clause 5) protects the channel and authenticates nobody.

Q-2 asks that every wait, connection count and queue a peer can grow is capped. Admission keeps
such state per peer: the throttle's tables of addresses, the remembered Basic verifications, the
password hashes under way, the enrolment queue, the certificate register and what a host speaks
for. Each has a bound.

The Baseline treats authentication as transport-level: methods MAY be used and `401` MUST be
returned on failure. Its CSR flow keeps the private key on the host: a regular TLS connection, a
keypair and CSR generated by the Agent, a certificate issued by the Server as a local CA or by a
CA it proxies to, and `BadRequest` when issuance fails. It answers the bootstrap chicken-and-egg
with a bootstrap certificate the Server already trusts, and leaves the distribution of that
certificate out of scope. The specification forbids the Server to hand a host the private key of
its client certificate: that key is made on the host. The bootstrap key is the one key the Server
makes, and it is good only to ask for enrolment
([SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md)).

**The Agent plane.** The client certificate is issued per host, lives 30 days, is renewed
automatically and can be revoked one at a time. It proves both that a peer belongs to the fleet
and which host it is. A credential shared by the fleet beside it would prove less and cost more:
see *Alternatives considered*. Forces that shape admission:

- **Ecosystem practice is static headers, with client certificates optional.** `opamp-go` clients
  send static headers; the Collector's `opampextension` sets `headers` or delegates to
  `basicauthextension` or `bearertokenauthextension`. Every peer of the Agent plane presents a
  client certificate in the handshake, so admitting on it alone excludes no client.
- **Authorization and tenancy are non-goals** of the specification: *that* a peer belongs to the
  fleet is in scope, *which* Agent may do *what* is not (Non-Goal *Authorization and
  multi-tenancy*).
- **`instance_uid` is self-asserted.** An Agent chooses it, and the Server may re-key it at any
  time with `AgentIdentification`. A certificate whose validity depended on matching it would die
  on a re-key the Server itself initiated.
- **A Gateway terminates.** A Client in Gateway Mode reads OpAMP to fold many Agents onto few
  connections ([CLT-modes-and-gateway-bounds](CLT-modes-and-gateway-bounds.md)), so the certificate
  the Server sees belongs to the Gateway. The Gateway's own handshake is what proves a downstream
  peer.
- **A Client updates itself.** A Client may start with a `supervisor.toml` written for an earlier
  version, by the self-update of
  [CLT-self-update-one-lifecycle](CLT-self-update-one-lifecycle.md), with nobody at the host.
- **The Agent plane serves the package download besides `/v1/opamp`**
  ([PKG-signed-packages-and-delivery](PKG-signed-packages-and-delivery.md)). A handshake that
  requires a certificate requires it there too, so the Client's downloader must present one — to
  the Server, never to a mirror.
- **An approval means something only when the enrolling peer can be told apart.** A bootstrap
  certificate that chains to the same CA as an issued one is indistinguishable from it. A CA of its
  own makes an enrolment connection recognisable from its handshake.
- **The Baseline asks a Server to throttle.** `ServerErrorResponse` `Unavailable` with
  `retry_info`, and a plain-HTTP `429` or `503` with `Retry-After`, are its forms; the Client
  honours both.

**The Operator plane.** The Server authenticates *that* a request on the Operator plane carries the
operator's credential beyond the loopback, and does not distinguish *which* operator may do *what*
(Non-Goal *Authorization and multi-tenancy*). The specification counts that credential among what
it protects, and trusts the operator once authenticated (*Threats & Forbidden Actions*). A browser
cannot present a client certificate an operator does not already manage, and `server.toml` must
hold no credential that authenticates on its own. A Basic password is chosen by a person and needs
a password hash: Argon2id, at least the parameters OWASP names as its minimum (`m=19456`, `t=2`,
`p=1`), compared in constant time. The Server bundles only a rudimentary UI, one embedded page with
no frontend toolchain (Non-Goal *Shipping a production UI*). Whatever guards the API must guard
that page without a login form, a session store or a cookie. Tools whose UI is an operational page
(Prometheus, Alertmanager, Traefik's dashboard) use HTTP Basic behind TLS; tools whose UI is the
product (Grafana, BindPlane) ship sessions.

**A CSR's claim to an `instance_uid`.** The Baseline, in *Using instance_uid in the CSR*: *"The
Server MUST verify that the instance_uid field in AgentToServer message matches the instance_uid in
the CSR fields"*, so an Agent cannot ask for a certificate in another Agent's name. It prescribes
no field: the `instance_uid` may sit in *"one of the CSR fields (or part of the field)"*. The
subject of an issued certificate is descriptive
([SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md)): the
Server does not require it to match `instance_uid` and drops requested SANs. That alone would
leave the conditional MUST unmet, since a CSR that *does* carry an `instance_uid` would be signed
whatever it carries.
[`CONFORMANCE.md`](../CONFORMANCE.md#mutual-tls-and-the-two-fields-still-refused)
records how it is met. This project's Client puts its `service.instance.name` in the common name
and no `instance_uid` anywhere, so it never triggers that check. A peer implementation may, and
interoperability with one is a stated target
([API-protocol-checked-by-two-oracles](API-protocol-checked-by-two-oracles.md)). The difficulty is
recognising a claim without reading an ordinary descriptive subject as one. The Baseline's
`instance_uid` is 16 bytes and SHOULD be a UUID v7. Its textual form is the canonical
8-4-4-4-12 hexadecimal form of RFC 9562, which a host name or a product name does not take by
accident.

**Revocation.** With an Agent admitted by a client certificate and by nothing else, a certificate is
the one proof to revoke. Without a revocation list, a stolen certificate would stay good until it
expires. The certificate is checked once per WebSocket, at the upgrade, so a session could also
outlive its proof. G-17 and Q-1 ask that an identity the operator no longer trusts is not admitted,
however recently it was. The Baseline names the answer itself: *"Since the Server knows what
access headers and a client certificate the Client uses, the Server can revoke access to
individual Agents by marking the corresponding connection settings as 'revoked' and disconnecting
the Client."* The Server is the only party on this link that verifies anything, so revocation can
be Server state; there is no third party a CRL or OCSP responder would serve. Three facts shape the
list:

- **`rcgen` derives a serial from the SHA-256 of the public key when none is set.** A re-sent CSR
  for the same key would get the same serial twice, and such a serial says nothing the key
  fingerprint does not.
- **Renewal changes the key.** A Client renews at two thirds of its certificate's life with a new
  key (clause 58). A host that renewed shortly before its old certificate was revoked would carry
  on with the new one.
- **A Gateway hides its downstream certificates.** The Server sees the Gateway's certificate on a
  pooled upstream connection ([CLT-modes-and-gateway-bounds](CLT-modes-and-gateway-bounds.md)). The
  downstream certificate stays on the downstream hop, and nothing of the downstream Agent's proof
  reaches the Server.

**The CA keys.** The certificate is worth only what the key that signs it is worth. The Server
signs two kinds of certificate: as the local client CA it signs every host certificate (clause
56), and as the bootstrap CA it issues bootstrap certificates on request
([SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md)).

- A key kept as a file is a PKCS#8 PEM file that `opamp-fleetctl pki init` writes into the
  Server's directory and the Server reads unattended, unencrypted
  ([OPS-operator-program-fleetctl §7](OPS-operator-program-fleetctl.md),
  [OPS-operator-program-fleetctl §16](OPS-operator-program-fleetctl.md)). Whoever reads
  `client-ca-key.pem` once, from the host, from a backup or from a snapshot of its disk, can sign
  a member certificate for any host until the CA is replaced. Nothing in the fleet would tell that
  certificate from a real one.
- Several Server instances on one PostgreSQL database
  ([SRV-instances-share-one-database](SRV-instances-share-one-database.md)) each need the CA
  keys. Copying a key file to every instance multiplies the places it can be read from, so an
  instance whose CA key is a file runs alone
  ([SRV-instances-share-one-database §2](SRV-instances-share-one-database.md)).
- A key on a token is made there by `opamp-fleetctl pki token-init` on the Server host and never
  leaves it ([OPS-operator-program-fleetctl §8](OPS-operator-program-fleetctl.md),
  [OPS-operator-program-fleetctl §12](OPS-operator-program-fleetctl.md)).

The `CertificateSigner` port in `crates/fleet-server/src/trust/signing.rs` separates the signing of
a host certificate from the code that decides to sign it, and
`crates/fleet-server/src/trust/bootstrap.rs` signs the bootstrap certificates. The CA keys are ECDSA
P-256, which every PKCS#11 token supports. `rcgen` 0.14 signs with any key that implements its
`SigningKey` trait, so the same code builds the certificate and only the signature comes from
elsewhere. A hardware or cloud HSM costs money and operation that a first step does not need.
SoftHSM2 speaks the same PKCS#11 interface, is free, and runs wherever the Server runs. The Server
is built and tested against it and moves to a hardware token by naming another module. Whether the
Server keeps its records in files or in PostgreSQL does not change what a token protects.

## Decision

We will carry OpAMP over both transports and TLS 1.3 alone, on two planes split by audience. Every
read, write, silence and named wait is bounded.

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

We will admit a peer to the Agent plane on one proof, and guard the Operator plane beyond the
loopback:

- The proof is a client certificate, required in the TLS handshake. It is checked against a
  persisted revocation list that follows every renewal.
- The Operator plane takes Basic credentials kept only as a hash, a bearer token from an OpenID
  Connect provider, or both. The Server validates the token against the provider's keys.
- The bundled UI is a public client that holds its tokens in memory.
- Neither credential decides what an operator may do.
- A CSR whose `instance_uid` claims are not all its sender's is refused.
- Each WebSocket session ends once the certificate that admitted it is revoked or expires.
- Each CA key is in a file, or on a token the Server reaches over PKCS#11. There it is generated and
  never leaves the token. This is built and tested against SoftHSM2.
- A bootstrap CA is trusted only where the fleet enrols by bootstrap certificate.

LOOPBACK below means the IP literals `127.0.0.1` and `::1`. A host name is never loopback,
`localhost` included.

### Transport and the two planes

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
     connections a second. Each is a full TLS 1.3 handshake and admission, and that is the rate it
     must absorb. It counts connections, not requests, so the routine polls of a large fleet are
     never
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
    only to a loopback endpoint the configuration names. The ADRs in force give the Server four
    such purposes:
    - the S3 store ([SRV-state-stores-contract-pair §17](SRV-state-stores-contract-pair.md));
    - the PostgreSQL store
      ([SRV-state-stores-contract-pair §24](SRV-state-stores-contract-pair.md));
    - the audit export ([SEC-audit-records-chained §15](SEC-audit-records-chained.md));
    - the issuer `[rest.auth.oidc] issuer` names (clause 91). From the issuer the Server fetches
      the discovery document and the JSON Web Key Set that document names.

    The Server sends no request for a package anywhere
    ([PKG-signed-packages-and-delivery §4](PKG-signed-packages-and-delivery.md)). This clause and
    clause 5 bind the Server's own code. A library the operator has the Server load opens what its
    own configuration names, over its own stack. The ADR that has the Server load it decides
    whether it may.

*The two planes*

13. **Two planes, each on a listener of its own, split by audience rather than by path.**

    | Plane | Key | Default | TLS | Serves |
    |---|---|---|---|---|
    | Agent | `listen` | `127.0.0.1:4320` | always | `/v1/opamp`, the package download route, and the Gateways' revocation list (clause 82) |
    | Operator | `[rest] listen` | `127.0.0.1:4321` | always | `/api/v1/…`, `/api/v1/openapi.json`, `/api/v1/docs` with its vendored Redoc bundle, and the bundled UI at `/` |

    The bundled UI is the rudimentary one the specification's Non-Goal *Shipping a production UI*
    leaves to the Server. The Agent plane listens on LOOPBACK by default. Serving the estate is one
    deliberate line in `server.toml`, together with the TLS material it needs. `[rest]` is a table
    so that the plane's own settings live inside it: its authentication
    (clause 61) and its
    connection cap. Unknown keys are refused as everywhere
    ([DEV-programs-on-tokio-and-axum](DEV-programs-on-tokio-and-axum.md)). The router
    is split accordingly: `fleet_server::agent_app(state, admission)` and
    `fleet_server::operator_app(state, auth)`.

14. **The Operator plane is loopback by default.** Its reachability is its first protection; a
    network-open default would export the fleet's full control surface. Reaching it from elsewhere
    takes one deliberate line in `server.toml`, or an SSH tunnel. It serves TLS with the material
    clause 15 gives it, on every address. Off LOOPBACK it requires authentication as
    clause 61 states. A
    Server lacking it is refused at startup.

15. **`[tls]` is required and serves the Agent plane, and the Operator plane too unless
    `[rest.tls]` is present.**
    - `[tls] cert_file` and `key_file` serve the Agent plane, with ALPN `h2` and `http/1.1`.
    - A Server without `[tls]` is refused at startup with a message naming the section.
    - `[tls] client_ca_file` applies to the Agent plane alone, and what it requires is decided by
      clause 53.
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
    (clause 67).

    The Server does not close the connection. A WebSocket Client that honours the Baseline closes
    it itself and comes back after 30 s. Messages that arrive before it does are counted and
    answered the same way. A throttled message leaves `sequence_num` where it was, so the Server
    answers the next message it processes from that Agent with `ReportFullState`.

45. **What a download past the limit gets.** The download route is plain HTTP and not OpAMP, so it
    has no `ServerErrorResponse`. A request past the limit is answered `429` with
    `Retry-After: 30`, and the artifact is not read. This `429` differs from the one the
    failed-admission throttle
    (clause 67) sends:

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
    other `Unavailable` replies carry it too, within clauses 49 to 89
    and [SEC-audit-records-chained](SEC-audit-records-chained.md). Those replies are:
    - the Agent-record ceiling in `fleet/session.rs`;
    - a CSR held back for its audit record;
    - the full enrolment queue and the closed enrolment window in `enrol` of `agent_cases.rs`.

    An undecodable message has no `instance_uid`, so its throttled reply carries none, and no Agent
    receives it.

47. **The tables are bounded.** The buckets live in memory, and nothing persists them. They are
    kept in two tables:
    - Buckets keyed by host, by issuer and serial, or by an enrolling peer's address, and the
      Gateways' aggregates, hold at most `revocation::MAX_ISSUED` (100 000) entries. That is the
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

### Admission and revocation

49. **The Agent plane has no credential of its own.** `server.toml` has no `[auth]` section. The
   Server refuses one that is present at startup, with a message naming `[auth]` and saying that
   the Agent plane admits by client certificate alone. `/v1/opamp` and the download route read no
   `Authorization` header. The Server ignores one that is sent and never refuses it, so a Client
   that still sends one is admitted on its certificate. The Agent plane sends no
   `WWW-Authenticate` challenge.
50. **The Operator plane's credential primitive.**
   - The Server verifies a presented Basic password against the named user's Argon2id hash.
   - An unknown user costs the same verification, against a hash made at startup. That hash has
     the highest cost any user's hash has, so the answer's timing does not tell which users exist.
   - A password hash runs on a blocking thread, at most four at once. Past that the Server answers
     a request `503` with `Retry-After: 1`.
   - Before a credential is checked, the attempt is counted against the throttle of clause 67.
     Failures and attempts under way together must not exceed `max_failures`. An IPv6 peer is
     counted by its /64
     ([`credentials.rs`](../../crates/fleet-server/src/operator_plane/credentials.rs)).
   - The Server remembers a verification that succeeded for ten minutes, by the SHA-256 of the
     whole header value. The table holds at most 1 024 entries. The Server compares that value in
     constant time with `constant_time_eq`.
   - The Server never remembers a failed verification, and it counts toward the throttle of
     clause 67.
51. **The Client sends no credential.** `supervisor.toml` has no `[auth]` section.
   - The Client ignores one that is present, with one notice at startup naming the section, and
     sends nothing from it. A Client updated by the Server must keep connecting.
   - The Client drops an `Authorization` header persisted with connection settings when it loads
     them ([SEC-connection-settings-never-plaintext](SEC-connection-settings-never-plaintext.md)).
   - The Client logs a `401` as an admission failure and retries with the transport's backoff.
   - The communication layer refuses `ws://` and `http://` to a host that is not LOOPBACK
     ([DEV-communication-in-shared-libraries §7](DEV-communication-in-shared-libraries.md)).
52. **What the Server offers reaches only admitted members.** The Server sends a
   connection-settings offer, and a `[telemetry_offer]` carrying headers, only on a connection
   whose certificate the client CA issued. An enrolment connection
   ([SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md))
   receives no offer but the certificate it asked for.
53. **Client certificates on both transports, required in the TLS handshake.**
   - `[tls] client_ca_file` in `server.toml` is required. The Server refuses a configuration
     without it at startup, naming the key.
   - The Agent plane's listener verifies with `ClientAuth::Required` in `hivevm-transport`. Its
     roots are the client CA and, while `[enrolment]` names a `bootstrap_ca_file`, the bootstrap CA
     (clause 65).
   - The client CA file may hold a classical and an ML-DSA client CA
     ([SEC-post-quantum-hybrid §35](SEC-post-quantum-hybrid.md)).
   - A peer presenting no certificate, or one that chains to neither, fails the handshake and
     reaches no handler.
   - `PeerCertificate` carries the handshake's certificate into the request. `/v1/opamp` still
     answers `401` without one, a second line behind the handshake.
   - The Client presents its identity on `wss://` (its rustls `ClientConfig`) and on `https://` (a
     reqwest `Identity::from_pem`).
54. **The certificate is the whole of admission.** A connection is a member's when the client CA
   issued its certificate directly, and the certificate is valid and not revoked (clause 79). Any
   other certificate that passes the handshake makes an enrolment connection (clause 65). No
   configuration admits a peer without a certificate. Behind a Gateway, the Gateway's handshake
   proves the downstream peer (clause 59).
55. **A Client has two sources for its identity, and the issued one wins.**
   - An operator may provision one in the `[tls]` section of `supervisor.toml`: `cert_file` and
     `key_file`, both or neither, beside `ca_file`.
   - The Client stores a Server-issued pair in `state_dir` as `client-cert.pem` and
     `client-key.pem`.
   - The stored pair outranks the file, the same precedence persisted connection settings have.
     Deleting it reverts to what the operator wrote.
   - The Client writes the private key `0600` on Unix. On Windows it inherits the state
     directory's ACL ([CLT-installed-service-and-layout](CLT-installed-service-and-layout.md)).
56. **The Server signs CSRs as a local CA while `[client_ca]` is configured.**
   - `[client_ca]` names `cert_file`, `validity_days` and the CA's key.
   - `validity_days` defaults to 30. `0` is refused, and so is a value above 90
     ([SEC-enrolment-bootstrap-or-token §19](SEC-enrolment-bootstrap-or-token.md)).
   - A month bounds what a certificate stolen unnoticed is good for. Renewal starts at two thirds of
     the life (clause 58). So a host has the last ten days of a 30-day certificate to renew on its
     own.
   - The classical key is exactly one of `key_file`, a PKCS#8 PEM file, or `key_label`, the label
     of a private key object on the `[pkcs11]` token. Naming both or neither fails startup, naming
     the two keys.
   - `[client_ca]` may name an ML-DSA pair beside the classical key. The pair in its place waits
     for the deferred move of the fleet to ML-DSA
     ([SEC-post-quantum-hybrid §35](SEC-post-quantum-hybrid.md)).
   - The key is its own, never the listener's, because the CA key is the fleet's trust anchor.
   - The Server declares `AcceptsConnectionSettingsRequest` only while the section is present.
   - A Client that holds no Server-issued certificate, or holds one in its renewal window,
     generates a keypair and a PEM CSR locally. It sends the CSR as
     `ConnectionSettingsRequest.opamp.certificate_request`, and only once the Server has declared
     the capability (the pessimistic gate on sending in
     [SEC-connection-settings-never-plaintext](SEC-connection-settings-never-plaintext.md)).
   - The Server signs a CSR at once on a connection whose certificate chains to the client CA. A
     CSR on an enrolment connection waits for an operator
     ([SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md)).
   - A move to ML-DSA waits for an operator too, once the deferred move of the fleet is under way
     ([SEC-post-quantum-hybrid §43](SEC-post-quantum-hybrid.md)), in two cases:
     - its chain is not rooted in an approved enrolment;
     - it is not the Host's first move.
   - The Server refuses a renewal of either kind when the register holds the renewed certificate
     under another key. This holds in every build (the human, 2026-12-05).
   - The Server answers a CSR that does not parse, or that arrives while no `[client_ca]` is
     configured, with a `ServerErrorResponse` of type `BadRequest`.
   - The issued certificate travels back as an ordinary connection-settings offer with no private
     key in it.
57. **A bootstrap certificate carries a host to its first CSR, and an operator approves it.** The
   bootstrap CA issues it, never the client CA, and the Server tells it apart from an issued one by
   that issuer. The Server issues it
   ([SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md)). Any
   number may be valid at once, one per customer, site or batch as the operator chooses, because
   none opens anything on its own. It needs an open enrolment window
   ([SRV-state-stores-contract-pair §8](SRV-state-stores-contract-pair.md)) and an operator's
   approval
   ([SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md)).
   A short validity limits its reach. Handing it to a host is the operator's job.
58. **Renewal starts at two thirds of the validity, and the old certificate stays until the new
    one is proved.** The Client asks again once its certificate is two thirds through its life. It
    keeps presenting the old one until it has verified the candidate by connecting with it (the
    verification by connecting in
    [SEC-connection-settings-never-plaintext](SEC-connection-settings-never-plaintext.md)). On
    failure the previous certificate stays in force, and the Client reports the offer `FAILED`.
59. **Mutual TLS is per hop, and a Gateway's handshake admits the peers behind it.** Between an
    Agent and the Server through a Gateway there are two mutual-TLS connections, each proving the
    peer at that hop.
    - The Gateway holds its own client identity for the upstream leg, obtained through the same
      CSR flow.
    - It admits a downstream peer by its handshake against the fleet's client CA and the Server's
      revocation list.
    - Where it holds the bootstrap CA's certificate, it admits a peer presenting a bootstrap
      certificate as an enrolling peer.
    - [CLT-modes-and-gateway-bounds](CLT-modes-and-gateway-bounds.md) decides this admission and the
      Gateway's downstream TLS keys.
    - The Server admits the Gateway. The Gateway's mark
      ([SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md))
      lets its certificate speak for the Agents it carries.
60. **Admission is a fleet-wide trust boundary, and within it the host is the only bound between
    Agents.** A report's `instance_uid` is self-asserted. An admitted peer may report under any
    `instance_uid` its host speaks for
    ([SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md)),
    and through a Gateway under any at all. Per-Agent authorization is not added: binding a
    certificate to one `instance_uid` breaks Server-initiated re-keying, certificate renewal and
    Gateway Mode. Operators who need isolation between mutually distrusting Agents put them behind
    separate Servers or network segments. [`SECURITY.md`](../../SECURITY.md) and the Server's
    admission and identity module docs state this.
61. **The Operator plane is guarded by `[rest.auth]`, by Basic, OIDC or both, required beyond the
    loopback.** This is the authentication of the operator's credential that the specification's
    Non-Goal *Authorization and multi-tenancy* and its *Threats & Forbidden Actions* name.
    - `[rest.auth] basic_users` is a map of `user = "$argon2id$…"` (clause 69). Several users allow
      rotation and the withdrawal of one operator's credential.
    - `basic_users_file` names a file holding that map instead
      ([SRV-configuration-toml-and-environment §5](SRV-configuration-toml-and-environment.md)).
    - `[rest.auth.oidc]` names `issuer`, `client_id`, `required_claim` (a claim name and the value
      it must hold) and an optional `ca_file`. It names no client secret. Without `required_claim`
      it fails startup, naming the key: every account of the issuer would otherwise be an operator
      who can do everything (clause 64).
    - `[rest.auth]` holds Basic users, by `basic_users` or `basic_users_file`, `[rest.auth.oidc]`,
      or both. A section with neither, or an entry with an empty name or password, fails at
      startup.
    - The Server refuses at startup a `[rest] listen` that is not LOOPBACK without `[rest.auth]`,
      with a message naming both keys.
    - Without `[rest.auth.oidc]`, every route on that listener answers `401` with
      `WWW-Authenticate: Basic realm="opamp"` without a matching credential. That covers
      `/api/v1/…`, `/api/v1/openapi.json`, `/api/v1/docs` and the UI at `/`. The browser prompts
      natively and re-sends the header, so the UI needs no login page, session or cookie.
    - With `[rest.auth.oidc]`, the UI's shell at `/` and the files it loads, `/api/v1/docs` and its
      script, and `/api/v1/openapi.json` are served without a credential; none of them carries fleet
      data. Every other `/api/v1/…` route takes either a Basic credential or a bearer token. Its
      `401` carries `WWW-Authenticate: Bearer`, and the Basic challenge too when Basic users are
      configured and the request is not made by a page's script. The browser says which it is in
      `Sec-Fetch-Mode`, a header a page's script cannot set. A request with `cors`, `same-origin` or
      `no-cors` there gets no Basic challenge. One with `navigate` gets it, and so does one without
      the header, as `curl` and scripts send it. The browser's prompt therefore never opens over the
      UI's sign-in.
    - On a LOOPBACK `listen` the section stays optional, and the plane's loopback default
      (clause 14) is what protects it.
    - The section leaves the Agent plane, the package download included, untouched.
62. **A re-sent credential is not a cross-site licence.** The body-less `POST` acts on the Operator
    plane refuse a request whose `Sec-Fetch-Site` says it is cross-site (`403`). Every other
    mutating route is a JSON `PUT`/`DELETE`, which a browser sends only after a preflight. This
    Server answers that preflight for nobody.
63. **A cleartext operator password is refused, not warned about.** A `[rest] listen` that is not
    LOOPBACK must serve TLS. The Server refuses at startup a configuration that would serve that
    plane in plaintext, naming the setting. A TLS-terminating proxy in front reaches the plane on a
    LOOPBACK `listen`.
64. **The operators' credentials, a Basic credential and a token, are the only ones, and they carry
    no rights.** Neither reaches an Agent's host. Every authenticated operator can do everything the
    plane offers. The Server reads no role, group or scope from a token to decide what a request may
    do.
65. **Enrolment has a CA of its own, where hosts enrol by bootstrap certificate.**
    - `[enrolment]` in `server.toml` names `bootstrap_ca_file`, `token_listen`
      ([SEC-enrolment-bootstrap-or-token §9](SEC-enrolment-bootstrap-or-token.md)), or both. A
      section with neither fails startup, naming both keys.
    - `[enrolment] bootstrap_ca_file` names the CA that issues bootstrap certificates. Exactly one
      of `bootstrap_ca_key_file`, PKCS#8 PEM, or `bootstrap_ca_key_label`, a private key object on
      the `[pkcs11]` token, names its key.
    - The handshake accepts a certificate from the client CA or, while `bootstrap_ca_file` is set,
      from the bootstrap CA (clause 53).
    - A connection is a member's only when a CA in `client_ca_file` issued its certificate
      directly. While `bootstrap_ca_file` is set, any other is an enrolment connection, from the
      bootstrap CA or from an intermediate below either CA. So no chain lifts a bootstrap
      certificate into the fleet.
    - Without `bootstrap_ca_file`, a certificate that no CA in `client_ca_file` issued directly
      fails admission. A fleet whose members hold certificates below an intermediate lists that
      intermediate in `client_ca_file`.
    - The Server refuses to start on any of these:
      - a bootstrap CA that shares a certificate with `client_ca_file`;
      - a bootstrap CA key that is the client CA's key or does not match `bootstrap_ca_file`;
      - both or neither of the two key settings when the Server is to issue;
      - either key setting without `bootstrap_ca_file`, naming the key setting;
      - an `[enrolment]` with neither `bootstrap_ca_file` nor `token_listen`;
      - an `[enrolment]` without `[client_ca]`.
    - Without either key setting, enrolment works with bootstrap certificates made elsewhere. The
      Server then answers `POST /api/v1/bootstrap-certificates` with `409`, naming the missing key.
    - Without `bootstrap_ca_file`, the Agent plane trusts the client CA alone, as without
      `[enrolment]`, and no bootstrap certificate passes its handshake. A host enrols by token on
      the enrolment listener
      ([SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md)). The Server answers
      `POST /api/v1/bootstrap-certificates` with `409`, naming `bootstrap_ca_file`.
    - Without `[enrolment]` no bootstrap certificate passes the handshake, and a host gets its
      first certificate from an operator.
66. **The package download is reached with a client certificate.** Its route on the Agent plane
    sits behind the same handshake as `/v1/opamp`
    ([PKG-signed-packages-and-delivery](PKG-signed-packages-and-delivery.md)). The route requires a
    certificate from the client CA, and answers a bootstrap certificate `401`. The Client presents
    its certificate only to the Server's own origin, the scheme, host and port of its OpAMP
    endpoint. It presents none to any other host, or on a redirect hop that leaves that origin
    ([PKG-signed-packages-and-delivery](PKG-signed-packages-and-delivery.md)).
67. **Repeated admission failures from one peer address are throttled.**
    - `[admission_throttle]` in `server.toml` sets `max_failures` (default 10), `window_secs`
      (default 60) and `backoff_secs` (default 300).
    - Every `401` on `/v1/opamp` and on the download route counts as a failure of the peer's IP
      address.
    - A peer address with `max_failures` failures within `window_secs` is in back-off for
      `backoff_secs`. Each plain-HTTP request is answered `429` with `Retry-After` set to the
      remaining seconds. Each WebSocket upgrade `GET` is refused the same way before the upgrade
      completes.
    - A success clears nothing, so failures only age out of the window. Behind a shared address a
      member's success would otherwise wipe a guesser's count.
    - The Operator plane counts its own `401`s the same way, in a table of its own.
    - Each table holds a bounded number of addresses. When it is full, the Server drops first the
      address heard from least recently that is not in back-off.
    - On the Agent plane a `401` follows a handshake that succeeded: a revoked certificate, or a
      bootstrap certificate on the download route. So the throttle does not stop guessing. It
      bounds what a refused host that keeps retrying costs in handshakes, revocation lookups and
      audit entries ([SEC-audit-records-chained](SEC-audit-records-chained.md)).
68. **Enrolment reaches the Server directly or through a Gateway, and the Server decides it.** A
    host enrols by connecting to the Server, or through a Gateway that holds the bootstrap CA's
    certificate. That Gateway admits it as an enrolling peer and relays its one CSR, which carries
    a bootstrap proof, and nothing else it sends
    ([CLT-modes-and-gateway-bounds §24](CLT-modes-and-gateway-bounds.md)). The Server decides a
    relayed enrolment as any other
    ([SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md)). The
    Server signs as a renewal a CSR that a Gateway forwards from a peer that holds a client
    certificate. An operator may also provision a host with a client certificate.
69. **No credential in `server.toml` authenticates on its own.**
    - An entry of `[rest.auth] basic_users` is an Argon2id PHC string with at least `m=19456`,
      `t=2` and `p=1`, a 32-byte output and a 16-byte salt.
    - The Server refuses any other value at startup, with a message naming the section and the
      user. The message never echoes the value.
    - `server hash-credential --basic` reads the password from standard input, without echo on a
      terminal, and prints the line to paste.
    - The hashing adds the RustCrypto `argon2` crate and no system dependency.
70. **A claim is a canonical UUID in text.** A claim is thirty-two hexadecimal digits in groups of
    8, 4, 4, 4 and 12 joined by hyphens, in either case. It may stand alone or as part of a longer
    value, the Baseline's "part of the field". The Server reads the `urn:uuid:` prefix of RFC 9562
    the same way. A run of 32 hex digits without hyphens is not a claim: it is what a fingerprint
    or a hash looks like.
71. **Every value is searched.** The Server searches for claims in each attribute of the subject,
    read as text whichever string type encodes it. It searches each requested SAN of a type that
    carries text: DNS name, URI, e-mail address. The Server reads a SAN for this check only, and
    still drops it from the certificate
    ([SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md)).
72. **The sender is the message's `instance_uid`.** The Server compares each claim byte for byte
    with the `instance_uid` of the `AgentToServer` that carries the CSR. It takes that value as the
    message states it, before any re-key the same message causes. On an enrolment connection it is
    the same field.
73. **A mismatch is refused, a match or no claim is signed.**
    - The Server answers `BadRequest` to a CSR with one claim that differs from the sender's. The
      answer names the mismatch without echoing the CSR. Such a CSR never reaches the signer or the
      enrolment queue.
    - The Server signs a CSR whose claims all match as any other.
    - The Server signs a CSR with no claim as clause 56 and the renewal proof
      ([CLT-modes-and-gateway-bounds](CLT-modes-and-gateway-bounds.md)) decide. This project's
      Client sends such a CSR.
74. **The Server gives every certificate it signs a random serial.** The serial is 16 bytes from the
    system's secure random source, with the top bit cleared so that the encoding stays positive.
    Two certificates from one key have two serials.
75. **A revoked certificate is named by its CA and serial.** `POST /api/v1/revocations` with
    `{"certificate": {"authority": "client" | "bootstrap", "serial": "<hex>"}}` revokes one, under
    every certificate of that CA file. The client CA covers certificates the Server signed and
    those an operator provisioned from it. The bootstrap CA lets an operator revoke a lost
    bootstrap certificate. The Server answers `400` to an authority it does not have, so a typo
    cannot pass for a revocation.
76. **A revocation follows renewal.** A certificate is revoked when it, or any predecessor in its
    chain in the certificate register
    ([SRV-state-stores-contract-pair](SRV-state-stores-contract-pair.md)), is on the list. The
    Server refuses a connection that presents a revoked one before it reads its CSR. An open
    session re-checks its certificate before the Server signs a CSR it carries.
77. **There is no credential to revoke.** The Server answers `POST /api/v1/revocations` with
    `{"credential": …}` with `400`, naming the field and saying that the Agent plane admits by
    client certificate alone. The Server drops a credential entry on the persisted list when it
    loads the list. One log line names the number of entries dropped. The Server writes the list
    back without the entry, and starts either way.
78. **A revocation can be lifted.** `GET /api/v1/revocations` lists each entry with its id, kind,
    time, authority and serial. `DELETE /api/v1/revocations/{id}` removes one, and is answered
    `404` for an unknown id. Lifting one takes effect at the next connection; it reopens nothing.
79. **Admission checks the list after the handshake.** On `/v1/opamp` and on the download route,
    the Server answers a peer whose certificate is revoked `401` without a challenge. Every
    refusal behind the handshake is answered so. The failure counts toward its admission
    throttle. The answer does not say that the certificate was revoked.
80. **A revocation ends the sessions it concerns, and only those, on every instance.**
    - Each instance records, per WebSocket session, the issuer and serial of the certificate that
      admitted it.
    - On the filesystem store the one Server holds every session. A revocation reaches them in
      process as it is committed, through the revocation list's subscription.
    - On PostgreSQL a revocation committed on any instance reaches every instance by its
      notification ([SRV-instances-share-one-database §9](SRV-instances-share-one-database.md)).
      After a missed notification it arrives by the re-read of
      [SRV-instances-share-one-database §10](SRV-instances-share-one-database.md).
    - Either way the instance checks it against every open session there at once. A session checks
      itself once more as it starts, so a revocation landing during its admission is not missed.
    - The instance closes a session the revocation concerns with WebSocket close code `1008`
      (policy violation) and the reason `revoked`. It does not touch other sessions.
    - On plain HTTP the Server admits every request anew, against the list the instance holds, so
      it refuses the next poll.
81. **A session ends when its certificate expires.** The Server closes a WebSocket session with
    `1008` and the reason `certificate expired` at the `not_after` of the certificate that
    admitted it. A Client renews at two thirds of the life and reconnects to prove the new
    certificate, so a healthy fleet never meets this close. It ends what renewal did not replace.
82. **The list reaches the Gateways from a route of their own.**
    - `GET /v1/gateway/revocations` on the Agent plane is admitted as `/v1/opamp` is: the
      handshake's client certificate from the client CA, checked against the list.
    - The route answers only a certificate whose host an operator marked as a Gateway
      (`PUT /api/v1/hosts/{host}/gateway`,
      [SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md)). It
      answers any other `403`.
    - The body is JSON. It holds every certificate of the client CA that clause 76 revokes, by its
      own entry or a predecessor's. Each is named by the SHA-256 of its issuer's name and its
      serial, so the Gateway resolves no chain.
    - The body also holds a version that changes with every change to the list, carried as an
      `ETag`, so a fetch with `If-None-Match` is answered `304`.
    - With PostgreSQL the version is the list's one version in the database
      ([SRV-state-stores-contract-pair §10](SRV-state-stores-contract-pair.md)), the same on every
      instance. So another instance answers `304` to an `ETag` one instance gave.
    - Bootstrap certificates are not on it: a Gateway admits no bootstrap certificate.
    - The route is outside the OpenAPI document, as the package download is.
83. **One PKCS#11 token, named in `server.toml`.**
    - `[pkcs11]` names `module`, the path of the PKCS#11 library; `token_label`; and `pin_file`, a
      file that holds the user PIN.
    - Only the account that owns the PIN file and that file's group may read it. Only that
      account may write it. The same holds for `password_file`
      ([SRV-state-stores-contract-pair §24](SRV-state-stores-contract-pair.md)). A PIN file that
      others may read, or its group may write, fails startup naming it.
    - The PIN is never written into `server.toml` (clause 69).
    - The Server loads the module at startup through `cryptoki`. It keeps a pool of four sessions
      on the token, opened as they are needed. No setting changes the number.
    - PKCS#11 initialises a module once per process, so instances that share a process, as tests
      run them, share one `cryptoki` context.
    - A module that does not load, a token that is not found, or a PIN that is refused fails
      startup, naming the key.
84. **The token is optional, whichever store holds the records.** With `[pkcs11]` set, the
    configuration may name each key by its label; without it, by its file. `[database] store` does
    not decide it. A `key_label` while `[pkcs11]` is not set fails startup, naming both keys.
85. **The token signs; the Server builds.**
    - A PKCS#11 key implements `rcgen`'s `SigningKey`. The Server reads its public half from the
      token once.
    - Each signature is one `C_Sign` with `CKM_ECDSA` over the SHA-256 the Server computes. Its
      `r || s` is encoded as the DER `ECDSA-Sig-Value` X.509 asks for. That holds for every token
      key, because no ML-DSA key is on the token
      ([SEC-post-quantum-hybrid §34](SEC-post-quantum-hybrid.md)).
    - The Server makes the certificate's contents, its serial and its validity as with a key file.
    - The adapter sits behind the `CertificateSigner` port, and behind a signer port of the same
      shape for bootstrap certificates and audit checkpoints. A separate signing service may later
      take a port's place without a change to the use cases.
86. **The Server signs only what a use case justifies, and audits every signature.**
    - The Server signs a host certificate for a valid renewal proof, an approved enrolment request
      or a member's CSR on its own connection.
    - It signs a bootstrap certificate for an operator's request, and a checkpoint on the schedule
      of [SEC-audit-records-chained §11](SEC-audit-records-chained.md).
    - Every certificate signed with a token key writes the audit entry `pkcs11.signed`. The entry
      names the key's label as `key_label`, the certificate's `issuer` and `serial`, and as
      `use_case` the one that asked for it: `renewal`, `enrolment_approval`, `member_csr` or
      `bootstrap_issue`.
    - A checkpoint is its own signature's entry: it names the key and carries the signature, and
      no `pkcs11.signed` is written beside it.
    - The Server holds the entry's place in the record before it asks the token to sign, so without
      a record nothing is signed. The entry stands beside the entry the use case writes for its
      decision.
    - A signature made with a key file writes none.
87. **SoftHSM2 is the planned token, and says so.** The Server is built and tested against
    SoftHSM2. A hardware or cloud HSM is a change of `[pkcs11] module`, nothing else. SoftHSM2
    keeps its token in files on one host, so it serves the Server instances of that host alone
    (clause 89).
    - The module the `[pkcs11]` section loads is a library the operator has the Server load.
      clause 12 leaves
      such a library to the ADR that loads it. This clause decides that the module may open a
      connection of its own to a network HSM. It goes to the address the vendor's client
      configuration names, over the module's own TLS stack. The Server neither builds that
      connection nor sees it. That connection and the device's protection of it are the operator's.
    - When the module's `C_GetInfo` names `SoftHSM` as its manufacturer, the Server still starts.
      At every startup it then logs a warning that the keys have no hardware protection, and
      writes the audit entry `pkcs11.software_token`.
    - The Dev Container and the CI runner install SoftHSM2 for the tests, beside the packages they
      already install, within
      [NUC-container-hides-host-daemon](NUC-container-hides-host-daemon.md).
    - SoftHSM2 reads a configuration of its own, `softhsm2.conf`, from the path in `SOFTHSM2_CONF`
      or from `/etc/softhsm2.conf`. Its `directories.tokendir` names the directory that holds the
      tokens, encrypted under their PINs. The Server neither writes nor reads either. It loads the
      module, and the module finds its configuration as it always does.
    - In production `softhsm2.conf`, the token directory and the token's initialisation are the
      operator's, as an HSM's setup is. The token directory is the keys: it belongs in the backup,
      readable by the Server's account alone. A copy of it with the PIN file is a copy of every key
      on the token.
    - In the Dev Container and on the CI runner the project creates both. It creates a
      `softhsm2.conf` whose token directory lies outside the repository. It initialises a token for
      the tests, its PIN in a file beside it. Nothing of it is committed.
    - With a hardware or cloud HSM neither file exists; the vendor's client configures how the
      module reaches the device.
    - The Server's image carries no PKCS#11 module
      ([OPS-releases-glibc-floor-installers](OPS-releases-glibc-floor-installers.md)). An
      operator who runs the image with a token mounts the module into the container, with what it
      loads, and names its path in `[pkcs11] module`. With SoftHSM2 the operator also mounts its
      configuration, named by `SOFTHSM2_CONF`, and its token directory. A module that does not
      load in the container fails startup (clause 83).
88. **An existing fleet moves to new CA keys at its ordinary renewal.** A key file cannot be
    imported into a token without leaving a copy outside it.
    - So the move makes a new client CA on the token, with `opamp-fleetctl pki token-init` on the
      Server host.
    - For a transition, `client_ca_file` names the old and the new CA certificate. The handshake
      trusts both, and the Server signs every renewal with the new key.
    - The Server accepts a renewal proof when any CA in `client_ca_file` issued its certificate.
      So a host whose certificate the old CA signed renews to one the new key signs.
    - Once the last certificate the old CA signed has ended, the operator removes it from
      `client_ca_file`.
    - A new bootstrap CA takes the old one's place as
      [OPS-operator-program-fleetctl §12](OPS-operator-program-fleetctl.md) makes it.
89. **Instances that share the keys reach the same ones.** A key on the token is no file, so an
    instance whose CA keys are named by their labels need not be alone
    ([SRV-instances-share-one-database §2](SRV-instances-share-one-database.md)). Instances
    that sign with shared keys name the same labels on a token every one of them reaches. That
    token is a network HSM all of them reach, or one that the HSM's own replication keeps
    identical on each host.
    - SoftHSM2 keeps its token in files on one host, and the instances on that host may share it.
      That is redundancy of processes, not of hosts. Instances on several hosts need a network HSM,
      or no CA key on the Server at all, the certificates then being issued outside it. The Server
      cannot tell which host a token's files are on, so keeping a SoftHSM2 token's instances on its
      host is the operator's. The Server does not copy keys between tokens.
    - A certificate issued outside the Server is not in the register. Its first renewal by the
      Server lands under the Host derived from its issuer and serial. The Host its SAN names does
      not count (the human, 2026-12-05;
      [SEC-enrolment-bootstrap-or-token §17](SEC-enrolment-bootstrap-or-token.md)).
    - [SEC-audit-records-chained §16](SEC-audit-records-chained.md) decides the audit key's
      label, which every instance on one database names alike.

### Signing in with OpenID Connect

90. **A bearer token is a JWT the Server validates on every request.**
    - The signature is checked against the issuer's JSON Web Key Set, with an allow-list of RS256,
      PS256 and ES256. The algorithm in the header must match the family of the key the `kid` names;
      `none`, every HMAC algorithm and a key of another family are refused.
    - `iss` equals `issuer`; `exp` and `nbf` are required and checked with a leeway of at most 30
      seconds; a `typ` header, when present, is `JWT` or `at+jwt`. The claim `required_claim` names
      must hold the configured value.
    - The audience a token must name depends on the route. On `/mcp`, where
      [API-mcp-reads-never-distributes](API-mcp-reads-never-distributes.md)
      serves it, `aud` names that endpoint's canonical URI
      ([API-mcp-reads-never-distributes §3](API-mcp-reads-never-distributes.md)). On every other
      route `aud` names `client_id`, and a token whose `aud` names the canonical URI of `/mcp` is
      refused there, even when it names `client_id` too. `azp` stands in for `aud` on no route.
    - An ID token is never a bearer token. A token that carries `nonce`, `at_hash` or `c_hash`, the
      claims OpenID Connect gives an ID token and RFC 9068 gives no access token, is refused,
      whatever its `typ`. The bundled UI sends a `nonce` with every authorization request
      (clause 93), so every ID token issued to it carries one.
    - A token that fails any check is answered `401` and audited as a refusal, the reason named and
      the token never echoed.

91. **The issuer's keys are fetched lazily, bounded, and the Server starts without them.**
    - The JWKS URI comes from the issuer's discovery document. Both are fetched over `https://` on
      the outbound TLS 1.3 client, with a timeout and a size bound on each body. `ca_file` is an
      added root for a provider a company PKI signs. An `http://` issuer is accepted on LOOPBACK
      alone.
    - Clause 12 adds the issuer to the two stores and the audit export as a purpose of the Server's
      outbound connections. Signing in with OIDC adds no other.
    - The key set is cached. A token naming an unknown `kid` triggers a refetch at most once per
      minute.
    - While the keys cannot be loaded, the Server runs, Basic works, and a request with a bearer
      token is answered `503`. Nothing about the provider is checked at startup beyond the
      configuration's shape.

92. **The library is `jsonwebtoken` without a crypto backend, on *ring*.** The Server enables none
    of the crate's `aws_lc_rs` and `rust_crypto` features. It installs a `CryptoProvider` of its own
    whose verifiers are *ring*'s, for the three algorithms of clause 90. One `Validation` is built
    per key family and audience of clause 90, with `iss`, `aud`, `exp` and `nbf` required. The
    claims that mark an ID token are checked by the Server.

93. **The bundled UI is a public client.** It signs in with the authorization code flow and PKCE
    (`S256`, the verifier made with WebCrypto). Every authorization request carries a fresh `nonce`.
    It does so from its own script, with no script from elsewhere. It holds the access and the
    refresh token in memory only: no cookie, no `localStorage`, no `sessionStorage`. It refreshes
    them in the background, and sends `Authorization: Bearer` on every API call. A reload goes
    through the provider again, whose own session answers without a prompt.
    Signing out goes to the provider's end-session endpoint. The Operator plane's Content Security
    Policy adds the issuer's origin to `connect-src`, computed at startup; every other directive
    stays as it is.

94. **The audit names who acted, and how.** An act through a token records the person as the
    token's `iss` and `sub`, with `preferred_username` as the readable name; an act through Basic
    records the user name. Each entry says which of the two it was. The person's
    identity is taken from the validated token, never from the request header again.

**Out of scope:**

- Where the package download route is served and which hosts a Client downloads from
  ([PKG-signed-packages-and-delivery](PKG-signed-packages-and-delivery.md)); the certificate it
  requires is clause 66's.
- How the Gateway's own download route in `crates/fleet-agent/src/gateway/cache.rs` reads its
  cached file, which clause 29 does not bind and
  [PKG-signed-packages-and-delivery](PKG-signed-packages-and-delivery.md) decides. Its writes are
  held to the floor by clause 27, since it is served on `hivevm-transport`'s listener.
- Connection settings and the heartbeat offer
  ([SEC-connection-settings-never-plaintext](SEC-connection-settings-never-plaintext.md)).
- Which bucket a message or a download is counted in
  ([CLT-modes-and-gateway-bounds §26](CLT-modes-and-gateway-bounds.md)).
- The rate of successful admission attempts; repeated failures are throttled by clause 67.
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
  (clause 67).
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
- Of admission and revocation:
  - per-Agent identity beyond the host;
  - an opt-in strict mode binding certificate subject to `instance_uid` where Gateway Mode and
    re-keying are off;
  - proxying a CSR to an external CA (it would sit behind `[client_ca]`);
  - how an installer obtains and writes the bootstrap certificate, and the view of the pending
    requests in the bundled UI, which
    [SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md)
    decides;
  - counting failed TLS handshakes, and the `Unavailable` answer of an overloaded Server, which
    belong to the connection caps;
  - enrolment by a token, which
    [SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md) decides;
  - binding the issued certificate to the `instance_uid` (the certificate proves membership and its
    host, not an Agent's identity);
  - the Client putting its `instance_uid` into its own CSR;
  - claims in CSR extensions other than the SAN;
  - CRL and OCSP for third parties;
  - what a Gateway does with the list
    ([CLT-modes-and-gateway-bounds](CLT-modes-and-gateway-bounds.md));
  - shortening certificate validity;
  - a revocation view in the bundled UI;
  - the audit record of revocations and of the sessions they end, and the audit key with its
    checkpoints and the export, which
    [SEC-audit-records-chained](SEC-audit-records-chained.md) decides;
  - the server CA's key and the package signing key, which stay offline with the operator;
  - the TLS listener's own key;
  - a separate signing service behind the signer port;
  - keys on the Client.
- Of signing in:
  - a bearer token from any issuer but the one `[rest.auth.oidc]` names;
  - rights and levels of any kind, and the specification change they need;
  - service accounts and the client credentials flow;
  - a session cookie or a server-side confidential client;
  - OIDC on the Agent plane;
  - token introspection or revocation lists of the provider;
  - signing in `opamp-fleetctl` with a device flow. It would send a bearer token as the UI does,
    and automation would run through it on behalf of a person.

Local break-glass commands for an incident while the identity provider is down are not decided here:

- `server revoke <serial>`, which revokes a certificate and ends its sessions;
- `server enrolment close`, which closes the enrolment window.

They would stand beside `server audit-verify` and `server pki status`. They act on the database with
the Server's own configuration and credentials, so their authentication is shell access on a Server
host. The set stays that small because an incident needs a peer cut off, not a rollout. Two things
are decided with them:

- how each run is audited, since it holds no lease
  ([SEC-audit-records-chained](SEC-audit-records-chained.md));
- that a run which writes to the database sends the notification of
  [SRV-instances-share-one-database §9](SRV-instances-share-one-database.md), so that every
  instance ends the sessions a revocation concerns.

End-to-end tests against a real Keycloak are not decided here either. Component tests keep the
in-process test issuer with its own JWKS. Keycloak would run beside PostgreSQL and the object store
as a service of `observability/compose.yaml`, and as a workflow service in CI. That is the Compose
project on the host that is forwarded into the Dev Container.

## Latitude

None.

## Alternatives considered

### Signing in with OpenID Connect

- **OIDC replacing Basic.** One way in, but no access while the provider is down, and every
  script would need a token exchange. Rejected by the maintainer.
- **A server-side confidential client with a session cookie** (a backend for the frontend). The
  token would never reach JavaScript, but it brings a session store, CSRF defences and a cookie
  policy — what the login page with a session cookie below was rejected for — and a client secret in
  `server.toml`. Rejected.
- **A reverse proxy such as oauth2-proxy in front of the plane.** No code in the Server, but a
  second component to run and harden, and the audit would lose the person unless the Server
  trusted a header the proxy sets. Rejected.
- **Rights from the token's roles.** Levels are roles in the provider, read from a configurable
  claim (default `realm_access.roles`), and the Server stores no assignments and administers no
  users. `viewer` reads; `editor` also stores drafts, labels and Deployments, nothing that reaches
  an Agent; `releaser` also publishes, rolls out, revokes, restarts, approves enrolments, issues
  bootstrap certificates and reads the audit record. The levels are cumulative, so one role per
  person suffices, and a token carrying none of them is refused. The Non-Goal "Authorization and
  multi-tenancy" would narrow to "fine-grained authorization and multi-tenancy". It needs no store
  in the Server, but it fixes the rights model before it is decided and ties it to one provider's
  claim layout. Rejected; rights, once the specification has them, are the Server's.
- **`jsonwebtoken` with its `aws_lc_rs` or `rust_crypto` backend.** The first is banned; the second
  brings the `rsa` crate with an advisory that has no fix. Rejected in favour of a *ring* provider
  of our own.
- **`azp` standing in for `aud`.** It would admit a token issued to the UI's client for another
  resource, whose `aud` names that resource. RFC 9068 and RFC 8725 have a resource server accept
  only a token whose audience is its own; `azp` names the client a token was issued to, not the
  resource it is for. Rejected; the provider's audience mapper names `client_id` in `aud`.
- **Refusing every token whose `typ` is not `at+jwt`.** It is RFC 9068's own test, but not every
  provider issues that header by default: Auth0's default access token profile uses `JWT`.
  Rejected for the claims an ID token carries and an access token does not.
- **`biscuit`.** *ring*-native and enforcing the algorithm match itself, but a small community to
  depend on. Rejected.
- **`openidconnect`, `josekit`, `jwt-simple`, `aliri`.** ID tokens only, OpenSSL, BoringSSL, or
  OpenSSL for EC keys. Rejected.
- **No JWT crate, JWS verification with *ring* directly.** No new dependency, but the header and
  claim parsing and every claim check would be ours to write and keep correct. Rejected; the crate
  carries that part and the crypto stays ours.

### Transport and the two planes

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

### Admission and revocation

- **A fleet credential as a second required proof beside the client certificate.** Rejected. It
  is one value for every host, so it proves that a peer belongs to the fleet, never which host or
  Agent it is. Every host keeps it in clear beside its private key, so whoever takes a host takes
  both proofs at once. Behind a terminating Gateway a credential every Agent shares does not tell
  one Agent from another either. It would cost a configuration section on both ends, a secret in
  clear in `supervisor.toml`, its rotation through connection-settings offers, its revocation by
  hash, and a Gateway pool partitioned by the credential each peer presented. The certificate
  gives everything it gives.
- **The credential optional, checked when configured.** Rejected: two admission paths to test and
  document, and every piece of machinery the credential needs stays in the tree for a proof that
  still identifies nobody.
- **Per-Agent or per-group credentials.** Rejected: identity management that brushes against the
  authorization and tenancy non-goal, beside a certificate that is already per host, short-lived
  and renewed without an operator.
- **Removing a leftover `[auth]` section at install, or refusing the file there.** Rejected:
  `install` never rewrites a file that exists
  ([CLT-installed-service-and-layout](CLT-installed-service-and-layout.md)), and refusing the
  section would stop a self-updated Client, whose file still has it, from connecting on a host
  nobody watches.
- **Refusing a leftover `[auth]` on the Client at startup**, as the Server does. Rejected: a Client
  updated by the Server starts with the old file and nobody at the host, so the whole fleet would
  stop at once. A section that is ignored weakens nothing.
- **Ignoring a leftover `[auth]` on the Server too.** Rejected: an operator is present at a Server
  upgrade, and a section that silently does nothing would make that operator believe the fleet
  still needs the credential.
- **Refusing to start while a credential entry is on the persisted list.** Rejected: the entry
  names nothing the Server still accepts, so it guards nothing, and a Server that will not start
  after an upgrade would shut out the whole fleet for no gain in security.
- **A bootstrap token in a header instead of a bootstrap certificate.** Rejected: the token rides
  in HTTP, so the handshake would have to admit peers without a certificate. A listener has one
  client-certificate rule, so that means an optional certificate for the whole Agent plane or a
  third listener for enrolment. A token for the whole fleet has to be distributed exactly as the
  bootstrap certificate is. The human later chose the third listener, with a token per host
  ([SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md)).
- **A single-use token per host instead of the window and the approval.** Issuing the token would
  be the approval, and automation would fetch one per host. Not chosen: the handshake would again
  admit peers without a certificate, every host would need a secret of its own delivered to it, and
  a token intercepted on the way enrols a stranger unseen, where an approval shows the operator the
  key's fingerprint. It stays open as a follow-up.
- **Optional proofs, required only by being configured.** An open default is convenient in a lab
  and admits anyone wherever an operator forgot a section. The specification puts security before
  convenience and asks for a refusal that names the setting.
- **Warning instead of refusing an exposed Operator plane.** A warning is read after the plane has
  been reachable; the specification asks for a refusal.
- **A bootstrap certificate from the client CA.** It is indistinguishable from an issued one at the
  handshake, so no approval can be asked of it and every leaked bootstrap pair is a member.
- **Approval without a window.** A pending queue that accepts requests at any time is a standing
  invitation. A window that closes by itself bounds both the queue and an operator's attention.
- **An enrolment queue whose requests outlive their window.** A request would stay pending after
  the window it was made in closed. The queue is persisted with the window's end
  ([SRV-state-stores-contract-pair §8](SRV-state-stores-contract-pair.md)), and a closing window
  expires every request in it.
- **A download listener of its own instead of a certificate on the download.** A third listener
  serving artifacts to anyone who reaches it, where the Agent plane's handshake already proves the
  peer.
- **Rejecting a report whose `sequence_num` regresses.** An Agent restart legitimately resets it,
  and a forger can imitate a restart; it authorizes nothing.
- **Operator-provisioned certificates only, no CSR flow.** It leaves every host's certificate to be
  created, delivered and renewed by hand, the errand the specification exists to remove. It
  survives as the first source of clause 55.
- **The Server hands out certificate and private key.** Every Agent's key would exist on the
  Server, travel the wire and sit in its storage, and one compromised Server would yield the
  fleet's identities. The specification forbids handing a host the private key of its client
  certificate.
- **Binding the certificate subject to `instance_uid`, or trust-on-first-use pinning of the two.**
  A re-key, a renewal or an Agent moving between Gateways would read as impersonation, and one
  Gateway certificate legitimately carries many UIDs.
- **Plaintext operator passwords accepted with a warning.** The secret stays in backups and diffs,
  and a warning is read after the file has travelled; the specification asks for a refusal.
- **SHA-256 for Basic passwords.** A person's password falls to a dictionary run against a leaked
  fast hash in minutes.
- **Operator passwords only by file reference, unhashed.** It moves the secret out of
  `server.toml` but leaves it usable wherever that file travels; a hash is useless to whoever reads
  it.
- **Pluggable authenticators (OIDC, JWT, external IdP).** A validator can be added behind the
  Operator plane's seam later. Clause 61 adds one there, OpenID Connect from the one issuer
  `[rest.auth.oidc]` names, and no other.
- **A login page with a session cookie on the Operator plane.** A session store, logout, cookie
  policy and CSRF protection inside a Server whose UI is an operational page; Basic gives the same
  browser experience for none of it.
- **Bearer only on the Operator plane.** A browser cannot send one without JavaScript holding a
  token, which drags the UI into session management. Clause 93 takes that on for OIDC beside
  Basic, not instead of it.
- **Leaving operator authentication to a reverse proxy.** A property depending on a component this
  project neither ships nor tests.
- **Stripping a mismatched `instance_uid` claim and signing anyway.** Rejected: it does not meet the
  Baseline's MUST, and a peer that made a false claim learns nothing about why its identity does
  not hold.
- **Recognising a claim only in one agreed field, such as a `urn:uuid:` SAN.** Rejected: the
  Baseline names no field, and a peer that put its `instance_uid` in the common name would pass
  unchecked.
- **Recognising any 32 hex digits as a claim.** Rejected: key fingerprints and hashes take that
  form, and a descriptive subject carrying one would be refused for nothing.
- **Leaving the claim check undone.** Rejected: the MUST is conditional but unmet without it, and
  the cost is a parser over values the Server already reads.
- **A maximum session age instead of, or beside, targeted closing.** Rejected. A fixed age closes
  every session of the fleet on a clock, a reconnect storm's worth of handshakes for sessions whose
  proofs are fine, and still leaves a revoked one running until the age is reached. The
  certificate's own `not_after` is the bound that already exists and costs a healthy fleet nothing
  (clause 81).
- **Revocation by serial alone, without the renewal chain.** Rejected: a host that renewed shortly
  before the revocation keeps a valid certificate, and the operator has to revoke the successor
  they cannot see. The register costs one small entry per issued certificate, dropped on expiry.
- **Revocation by public key fingerprint.** Rejected: renewal changes the key, so it has the same
  hole as serial alone, and an operator reading a certificate with `openssl x509` sees the serial,
  not a key hash.
- **Naming the issuer by its distinguished name as text.** Rejected: RFC 4514 reverses the order
  of the parts and escapes commas, OpenSSL's default form does neither, and a parser's form is a
  third. A revocation typed in one would silently miss a certificate stored in another. The Server
  has two CAs at most, so their role names them without ambiguity.
- **Linking a renewal to the presented certificate only when the message names the Agent that
  holds it.** Rejected: the `instance_uid` a message names is self-asserted, so one message naming
  another value would lift a renewal out of its chain. Linking always revokes too much behind a
  Gateway, never too little.
- **Dropping a register entry at its own expiry.** Rejected: the revocation of an expired
  certificate would go with it, and a renewal of that certificate would be admitted again.
- **Revocation by Agent, from the fleet view.** Rejected as the primitive: `instance_uid` is
  self-asserted and re-keyable, and behind a Gateway the Server sees only the Gateway's
  certificate. It may come later as a convenience on top of clause 75, using the register's
  `instance_uid`.
- **CRL or OCSP.** Rejected: both serve relying parties other than the issuer. Here the issuer is
  the only relying party, and an online responder would be infrastructure guarding nothing extra.
- **Distributing the list to Gateways through a custom message.** Rejected: a `CustomMessage` is
  `[Development]` in the Baseline and not implemented here, and it would tie the list to an Agent's
  session rather than to the Gateway as a host. A route of its own on the plane the Gateway
  already reaches carries it with the admission that plane already has.
- **The list for every member, not only marked Gateways.** Rejected: only a Gateway acts on it, and
  every member able to fetch it would learn which certificates of the fleet were withdrawn.
- **Ending a session by a re-authentication the Server sends unasked.** Rejected: the Baseline has
  no message for it, and the specification forbids a private side channel.
- **A Gateway that trusts the fleet's client CA alone, and enrolment only directly against the
  Server.** A host that only a Gateway reaches would then join only with a client certificate an
  operator provisions, while G-15 asks that it enrol through the Gateway. A Gateway that holds the
  bootstrap CA's certificate admits an enrolling peer and relays its one CSR, and the Server
  decides that enrolment as any other
  ([CLT-modes-and-gateway-bounds §24](CLT-modes-and-gateway-bounds.md); clauses 59 and 68).
- **A revocation that reaches the sessions of one Server process alone, and a revocation list
  whose `ETag` is that process's own.** It holds while one Server instance holds every session.
  Where several instances serve one fleet
  ([SRV-instances-share-one-database](SRV-instances-share-one-database.md)), a session another
  instance holds would outlive the revocation, and a Gateway that fetches the list from another
  instance would download it again for an unchanged list. Rejected; clauses 80 and 82 reach every
  instance and give the list one version in the database.
- **The CA keys as key files alone.** `[client_ca] key_file` and `[enrolment]
  bootstrap_ca_key_file`, PKCS#8 PEM read unattended, are the simplest form and need no library
  beside the Server. It holds for one Server whose host and backups nobody else reads. But whoever
  reads the file once can mint members unseen until the CA is replaced, and several instances
  would each hold a copy. Rejected as the only form; a key file stays one of the two (clauses 56,
  65 and 84).
- **PKCS#11 required for every installation.** One signing path to test, but every Server that
  runs as a single instance would install and run at least SoftHSM2 for a key that sits on the
  same host either way. Rejected; it stays an option.
- **PKCS#11 required with the PostgreSQL store.** One Server on PostgreSQL keeps its key on one
  host as a Server on files does; the database does not make a key file more exposed. What needs
  shared keys is several instances, and
  [SRV-instances-share-one-database §2](SRV-instances-share-one-database.md) makes an instance
  with a CA key file the only one. Rejected.
- **Encrypted key files with a passphrase from a file.** It protects a backup, but the passphrase
  sits on the same host as the file, and every instance holds both. Rejected.
- **A separate signing service from the start.** It would check each justification against the
  database itself and survive a compromised Server, but it is a second process to run and secure,
  with its own transport and admission. The signer port keeps it possible. Rejected.
- **A cloud KMS API instead of PKCS#11.** It binds the Server to one provider's API and SDK.
  PKCS#11 is what HSMs, cloud HSM services and SoftHSM2 all speak. Rejected.
- **Importing the existing key files into the token.** It keeps every issued certificate valid,
  but the key has existed outside the token and may exist there still. Rejected; a new CA with a
  transition costs one renewal cycle (clause 88).
- **A hardware HSM from the start.** It protects the key in hardware, but every developer and CI
  run would need one, and the interface is the same as SoftHSM2's. Rejected for the first step.
- **SoftHSM2 refused in production.** It would force hardware on every installation that wants a
  token, including those whose operator accepts a software token for its other properties: keys
  that the Server cannot read and that no file copy carries. Rejected; the warning and the audit
  entry make the choice visible.
- **`cryptoki`'s alternatives** (`pkcs11`, `rust-pkcs11`). Older wrappers, unmaintained or with
  raw bindings only. Rejected for `cryptoki`.

- **`bootstrap_ca_file` required in every `[enrolment]`.** The record that
  SEC-admission-bootstrap-ca-optional replaced chose it on 2026-11-08, when `[enrolment]` held the
  bootstrap CA alone. Its handshake trusted the bootstrap CA while `[enrolment]` was set, and on
  2026-12-08 the human kept the key required and recorded the cost as a backlog entry. It did not
  stand once enrolment by token shared the section: a fleet that enrols by token trusts a root in
  every Agent-plane handshake that no host of it uses (Q-1). Rejected on 2026-12-09.
- **A section of its own for enrolment by token,** beside `[enrolment]`. Rejected by the human on
  2026-12-09: it separates the two ways more plainly, but moves `token_listen` and
  `max_pending_per_bootstrap`, which both ways share, and changes the configuration of every
  installation that enrols by token today.
- **`404` for `POST /api/v1/bootstrap-certificates` without a bootstrap CA,** as a route that does
  not exist. Rejected by the human on 2026-12-09: it tells the operator nothing about why, while
  the `409` for a missing key already names the setting to add.
- **A key setting without `bootstrap_ca_file` warned about and ignored.** Rejected by the human on
  2026-12-09: a key without its certificate is a mistake in the configuration, and every other
  check of clause 65 refuses startup and names the setting.

## Sources / Prior art

### Signing in with OpenID Connect

- The working note of 2026-10-15 on the Server, section C, its analysis points and the decisions
  of 2026-10-16, recorded outside the ADRs.
- [OpenID Connect Core 1.0](https://openid.net/specs/openid-connect-core-1_0.html) and
  [Discovery 1.0](https://openid.net/specs/openid-connect-discovery-1_0.html).
- [RFC 7636](https://www.rfc-editor.org/rfc/rfc7636) (PKCE),
  [RFC 8725](https://www.rfc-editor.org/rfc/rfc8725) (JWT best current practices: algorithm
  allow-lists, key-family checks), [RFC 9068](https://www.rfc-editor.org/rfc/rfc9068) (`at+jwt`
  access tokens, and its `typ` check that keeps an ID token from passing as one), OpenID Connect
  Core 1.0 section 2 (`nonce`, `at_hash` and `c_hash` as ID token claims), Auth0's
  [access token profiles](https://auth0.com/docs/secure/tokens/access-tokens/access-token-profiles)
  (`at+jwt` only in its RFC 9068 profile), and the IETF draft "OAuth 2.0 for Browser-Based
  Applications" on public clients and token storage.
- [Fetch Metadata Request Headers](https://www.w3.org/TR/fetch-metadata/) (W3C):
  `Sec-Fetch-Mode`, set by the browser and not by a page's script.
- `jsonwebtoken` 11.1.0 ([docs.rs](https://docs.rs/jsonwebtoken/11.1.0/jsonwebtoken/)), MIT: no
  backend in its default features, `CryptoProvider` with `verifier_factory` and `install_default`
  in `src/crypto/mod.rs`, the `JwtVerifier` trait.
- [Keycloak: audience support](https://www.keycloak.org/docs/latest/server_admin/#audience-support):
  an access token names `account` as audience unless an audience mapper adds the client; the setup
  guide must say so.
- The code as it stands: `authenticate` and `record_act` in
  `crates/fleet-server/src/operator_plane/api.rs`, which read the Basic user name from the header;
  the plane's security headers in the same file.

### Transport and the two planes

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

### Admission and revocation

- [OpAMP specification](https://github.com/open-telemetry/opamp-spec/blob/main/specification.md) —
  authentication MAY, `401` MUST; the client-certificate CSR flow, its `BadRequest` MUST, its
  restriction to the OpAMP connection, the bootstrap certificate, and the "header-based
  authorization … and optionally also client-side certificates" layering; `instance_uid` chosen by
  the Agent and assignable by the Server; throttling with `retry_info` and `Retry-After`.
- The vendored Baseline schema: `TLSCertificate`, `ConnectionSettingsRequest`.
- [`opamp-go`
  `StartSettings`](https://github.com/open-telemetry/opamp-go/blob/main/client/types/startsettings.go)
  — static `Header` and per-request `HeaderFunc`.
- The Collector's
  [`opampextension`](https://github.com/open-telemetry/opentelemetry-collector-contrib/tree/main/extension/opampextension),
  [`basicauthextension`](https://github.com/open-telemetry/opentelemetry-collector-contrib/tree/main/extension/basicauthextension)
  and
  [`bearertokenauthextension`](https://github.com/open-telemetry/opentelemetry-collector-contrib/tree/main/extension/bearertokenauthextension)
  — the ecosystem's static Basic and Bearer building blocks.
- [RFC 7617](https://datatracker.ietf.org/doc/html/rfc7617) (Basic),
  [RFC 9110 section 11](https://datatracker.ietf.org/doc/html/rfc9110#name-http-authentication)
  (`401`, `WWW-Authenticate`, `realm`),
  [RFC 6585 section 4](https://datatracker.ietf.org/doc/html/rfc6585#section-4) (`429`) and
  [RFC 9110 section 10.2.3](https://datatracker.ietf.org/doc/html/rfc9110#name-retry-after)
  (`Retry-After`).
- [`constant_time_eq`](https://crates.io/crates/constant_time_eq).
- [OWASP Password Storage Cheat
  Sheet](https://cheatsheetseries.owasp.org/cheatsheets/Password_Storage_Cheat_Sheet.html),
  *Argon2id*: "m=19456 (19 MiB), t=2, p=1" as the minimum configuration; [RFC
  9106](https://www.rfc-editor.org/rfc/rfc9106) (Argon2); the RustCrypto
  [`argon2`](https://crates.io/crates/argon2) crate and the [PHC string
  format](https://github.com/P-H-C/phc-string-format/blob/master/phc-sf-spec.md).
- [rcgen](https://docs.rs/rcgen/latest/rcgen/struct.CertificateSigningRequestParams.html) and its
  [feature flags](https://lib.rs/crates/rcgen/features); [`ring`'s
  build](https://docs.rs/crate/ring/latest);
  [`reqwest::tls::Identity`](https://docs.rs/reqwest/latest/reqwest/tls/struct.Identity.html)
  (`from_pem` under rustls takes key and certificate in one buffer);
  [`RustlsConfig::from_config`](https://docs.rs/axum-server/latest/axum_server/tls_rustls/struct.RustlsConfig.html)
  and the [`axum-server-mtls`](https://lib.rs/crates/axum-server-mtls) pattern for carrying the peer
  certificate into request extensions; rustls'
  [`WebPkiClientVerifier`](https://docs.rs/rustls/latest/rustls/server/struct.WebPkiClientVerifier.html)
  without `allow_unauthenticated`.
- [Kubernetes
  `certificates.k8s.io`](https://kubernetes.io/docs/reference/access-authn-authz/certificate-signing-requests/)
  and [`client-go` certificate
  rotation](https://github.com/kubernetes/client-go/blob/master/util/certificate/csr/csr.go) — local
  key, submitted CSR, bootstrap identity distinct from the issued one, renewal before expiry, and a
  pending request approved or denied by an operator.
- Shared-CA service meshes — a client CA proves membership, not per-caller identity, unless an
  identity document (SPIFFE SVID) is layered on.
- [Prometheus web configuration](https://prometheus.io/docs/prometheus/latest/configuration/https/),
  [Alertmanager](https://prometheus.io/docs/alerting/latest/configuration/), [Traefik's
  dashboard](https://doc.traefik.io/traefik/operations/dashboard/) — Basic in front of an
  operational UI;
  [Grafana](https://grafana.com/docs/grafana/latest/setup-grafana/configure-security/) and
  [BindPlane](https://docs.bindplane.com/) — session logins where the UI is the product.
- OpAMP specification v0.20.0, *Using instance_uid in the CSR* and *Revoking Access*
  ([opamp-spec](https://github.com/open-telemetry/opamp-spec/blob/v0.20.0/specification.md)).
- [RFC 9562 section 4](https://www.rfc-editor.org/rfc/rfc9562#section-4): the UUID string
  representation and the `urn:uuid:` namespace.
- [`HARDENING.md`](../HARDENING.md), *What already holds*: the entries on the certificate in the
  handshake and enrolment by approval, on a CSR's claim to an `instance_uid`, on the credential in
  `server.toml` and the Basic password's hash, on revocation, and on the audit record.
- [RFC 5280 section 4.1.2.2](https://www.rfc-editor.org/rfc/rfc5280#section-4.1.2.2): a serial is a
  positive integer of at most 20 octets, unique per issuer.
- [RFC 6455 section 7.4.1](https://www.rfc-editor.org/rfc/rfc6455#section-7.4.1): close code
  `1008`, *"an endpoint is terminating the connection because it has received a message that
  violates its policy"*.
- Kubernetes has no client-certificate revocation and relies on short lifetimes and rotation
  ([kubernetes#46287](https://github.com/kubernetes/kubernetes/issues/46287), [kubelet certificate
  rotation](https://kubernetes.io/docs/tasks/tls/certificate-rotation/)) — the position of admission
  without a revocation list, and the gap this closes.
- The working note "server split", sections D3 and D9, recorded outside the ADRs: the target of
  the CA keys on a token, and a separate signing service left for later.
- [`cryptoki`](https://docs.rs/cryptoki/0.12.1/cryptoki/) 0.12.1
  ([repository](https://github.com/parallaxsecond/rust-cryptoki)), Apache-2.0: `Pkcs11::new` loads
  the module at runtime through `libloading` from pre-generated bindings, so no `bindgen` and no
  system header enter the build; `Mechanism::EccKeyPairGen`, `Mechanism::Ecdsa` and
  `Mechanism::EcdsaSha256`; `Info::manufacturer_id` from `C_GetInfo`.
- `rcgen` 0.14.10 (the version in `Cargo.lock`): the `SigningKey` and `PublicKeyData` traits in
  `src/key_pair.rs`, and `Issuer::new(params, signing_key)` for any `SigningKey`.
- [PKCS #11 Specification Version
  3.1](https://docs.oasis-open.org/pkcs11/pkcs11-spec/v3.1/pkcs11-spec-v3.1.html)
  (OASIS): `CKA_EXTRACTABLE`, `CKA_SENSITIVE`, `CKM_ECDSA` and its `r || s` signature format.
- [SoftHSM2](https://github.com/softhsm/SoftHSMv2), which reports `SoftHSM` as its manufacturer.
- RFC 5480 and RFC 5758: the DER `ECDSA-Sig-Value` an X.509 signature carries.
- The code as it stands: `CertificateSigner` in `crates/fleet-server/src/trust/signing.rs`, the
  local CA in `crates/fleet-server/src/trust/ca.rs`, bootstrap issuance in
  `crates/fleet-server/src/trust/bootstrap.rs`, key generation in `crates/fleet-tools/src/pki.rs`.
- Read on 2026-12-09 at `c28797340`: `EnrolmentConfig` in `crates/fleet-server/src/config.rs`,
  `server_tls` and `Issuers::classify` in `crates/fleet-server/src/listeners/tls.rs`, and the
  bootstrap key in `crates/fleet-server/src/main.rs`, whose code is in
  `crates/fleet-server/src/program.rs` since 2026-12-20.
- The backlog entry *A fleet that enrols by token alone still needs a bootstrap CA*, recorded on
  2026-12-08, which SEC-admission-bootstrap-ca-optional closed.

## Consequences

### Signing in with OpenID Connect

- Positive: operators sign in with the account their company already manages, and leaving the
  company ends their access without touching `server.toml`.
- Positive: the audit names a person by a key the provider vouches for, which a later rights model
  in the Server can attach to.
- Positive: Basic keeps scripts and the incident path working when the provider is down.
- Negative / trade-offs: a new dependency, and a crypto provider of our own to keep correct; the
  negative tests of clause 90 carry that.
- Negative / trade-offs: a token held in the page is reachable by script injected into it. The
  Content Security Policy, which allows no inline script but hashed ones and no foreign origin but
  the issuer's for `connect-src`, is what stands against that.
- Negative / trade-offs: the UI's shell, the API document and its viewer become readable without a
  credential when OIDC is set. They hold no fleet data, and the API's shape is public in the source.
- Negative / trade-offs: the provider's client must be set up correctly — public client, PKCE,
  redirect URI, audience mapper — and a wrong setup shows as `401` until it is fixed.
- Negative / trade-offs: one ADR of 94 clauses replaces two, because the guard and the outbound
  connection it needs change together; the clause map in the Context says where each old clause
  went.
- Follow-ups: rights defined in the Server and keyed by `iss` and `sub`, with the specification
  change that narrows its Non-Goal; signing in `opamp-fleetctl` through a device flow; the glossary
  terms identity provider and bearer token.

### Transport and the two planes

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

### Admission and revocation

- Positive: G-17 holds for every configuration — an encrypted channel, a peer proved in the
  handshake by a certificate this project issues and renews, and no configuration that admits a
  peer without one.
- Positive: a configuration that would weaken admission fails loudly at startup, naming the
  setting, never silently as an open endpoint.
- Positive: the trust model is explicit — one fleet is one trust domain — and the Operator plane
  can be exposed to a network only behind TLS and a password.
- Positive: a copy of `server.toml` admits no host and signs in no operator.
- Positive: a peer without a certificate dies in the handshake, before any handler parses a byte
  of its request; the route check is a second line rather than the only one.
- Positive: no secret for the Agent plane exists anywhere. Nothing in `supervisor.toml` admits a
  host, and the Client holds no credential in clear; its only secret is the private key, which
  never leaves it.
- Positive: no machinery for a fleet credential exists — no Agent plane `[auth]`, no
  `hash-credential --bearer`, no credential in connection-settings offers
  ([SEC-connection-settings-never-plaintext](SEC-connection-settings-never-plaintext.md)), no
  revocation by hash (clause 77), no audit events for one
  ([SEC-audit-records-chained](SEC-audit-records-chained.md)), and no Gateway pool
  partitioned by credential ([CLT-modes-and-gateway-bounds](CLT-modes-and-gateway-bounds.md)).
- Positive: a compromised host reports only for its own Agents and holds at most three valid
  certificates; it cannot take over another host's Agent record or its renewals.
- Positive: the Baseline's conditional MUST on `instance_uid` in the CSR is met; a peer cannot ask
  for a certificate in another Agent's name; nothing changes for this project's Client.
- Positive: an operator can eject a host within seconds, not within a certificate's lifetime; a
  stolen bootstrap certificate can be withdrawn; a session cannot outlive its certificate.
  Validity can be shortened on evidence rather than as the only defence. The list holds one kind
  of entry, and no revocation shuts out the whole fleet at once.
- Positive: where the token is used, Q-1 rests on a key no one can copy. A stolen backup, disk
  image or database dump holds no CA key.
- Positive: the Server is written against PKCS#11 once; SoftHSM2 now and a hardware HSM later
  differ in configuration only.
- Negative / trade-offs: one proof. A stolen certificate and key admit until the certificate is
  revoked or expires.
- Negative / trade-offs: behind a Gateway the Server relies on the Gateway's handshake for the
  peers it carries. A compromised Gateway, or a compromised peer behind one, can poison the record
  of any Agent behind a Gateway. Accepted within one fleet; it is not a cross-fleet or
  unauthenticated exposure.
- Negative / trade-offs: a Server refuses to start while `server.toml` keeps `[auth]` or a
  credential key in `[connection_offer]`
  ([SEC-connection-settings-never-plaintext](SEC-connection-settings-never-plaintext.md)). An
  operator tool that posts `{"credential": …}` is answered `400`.
- Negative / trade-offs: an operator marks each Gateway by hand; until then the first Agents it
  carries bind to the Gateway's host, and the mark is the remedy.
- Negative / trade-offs: the Server is a CA, and its signing key can mint fleet members.
- Negative / trade-offs: no lab runs without setup. Every Server needs TLS material and a client
  CA, and every Client a certificate.
- Negative / trade-offs: an expired certificate locks a host out. A Client switched off longer than
  its validity comes back unable to connect. Recovery is the operator's — delete its stored pair so
  it presents a bootstrap certificate, open a window, approve its request — and is written in the
  manual.
- Negative / trade-offs: a bootstrap certificate still has to be distributed, mitigated by it
  opening nothing without a window and an approval.
- Negative / trade-offs: every first enrolment needs an operator at the API while a window is
  open; a request nobody approves expires with the window.
- Negative / trade-offs: throttling counts by IP address, so hosts behind one NAT or one Gateway
  share a count, and one misconfigured host can put its neighbours into back-off.
- Negative / trade-offs: a Gateway whose client CA names the bootstrap CA would turn enrolment
  through it into automatic issuance; the Server cannot see this, and the rule lives in the
  Gateway's configuration and the manual.
- Negative / trade-offs: browsers cache Basic credentials and offer no clean logout.
- Negative / trade-offs: a descriptive subject that happens to contain a canonical UUID other than
  the sender's is refused. An operator who names hosts after UUIDs must name them after the
  Agent's own.
- Negative / trade-offs: the Server keeps two persisted stores and a check per admission; the
  register grows with the fleet times its renewals within one validity period. Behind a Gateway a
  revocation takes effect when the Gateway next fetches the list, and a Gateway needs its host
  marked before it admits anyone; the list is the only way the Server's revocation of a downstream
  certificate reaches that Agent.
- Negative / trade-offs: the register's bounds turn an admitted member that loops CSRs into a
  refusal of renewals within its chain, and a host holds at most three valid certificates. A
  downstream Agent that renews with a proof renews in its own chain and host. One without a proof
  renews in the Gateway's, and can stop renewal for the Gateway and every Agent it carries until
  the certificates it obtained expire. The bounds keep the damage to one chain and away from
  enrolment.
- Negative / trade-offs: an installation that uses the token needs SoftHSM2 or an HSM, a PIN file,
  and a CA move at its first switch, which costs one renewal cycle with two trusted CAs.
- Negative / trade-offs: a C library loaded at runtime, the PKCS#11 module, runs inside the
  Server's process, and `cryptoki` is a dependency for `cargo-deny`.
- Negative / trade-offs: every signature waits for the token; a slow or unreachable HSM delays or
  refuses renewals and enrolments, and the Server reports it as it reports any signing error.
- Negative / trade-offs: a compromised Server can still have the token sign while it runs; the
  audit entries of clause 86 and the export of
  [SEC-audit-records-chained §15](SEC-audit-records-chained.md) are what show it afterwards.
- Positive: a fleet that enrols by token alone trusts the client CA alone on the Agent plane; no
  bootstrap CA it does not use can be lost or misused (Q-1).
- Negative / trade-offs: an operator who enrols by token and later wants bootstrap certificates
  too adds `bootstrap_ca_file` and restarts the Server; the Gateways that relay enrolment by
  bootstrap certificate need its public certificate too
  ([CLT-modes-and-gateway-bounds](CLT-modes-and-gateway-bounds.md)).
- Negative / trade-offs: a fleet without a bootstrap CA whose members hold certificates below an
  intermediate of the client CA loses them at the upgrade until it lists the intermediate in
  `client_ca_file`.
- Follow-ups: the operator manual's `[enrolment]` examples, which show `bootstrap_ca_file` beside
  `token_listen`, and a configuration example of a fleet that enrols by token alone.
- Follow-ups: the bootstrap CA's end that
  [OPS-operator-program-fleetctl §21](OPS-operator-program-fleetctl.md) reads and warns about holds
  only where `bootstrap_ca_file` is set.
- Follow-ups: a strict per-Agent identity mode; an external-CA
  backend; running the `instance_uid` claim check against opamp-go in the interoperability suite.
- Follow-ups: revocation by Agent as a convenience in the bundled UI; shortening certificate
  validity once renewal is proven; bounding issuance per Agent rather than per chain, which needs a
  per-Agent identity this decision leaves out.
- Follow-ups: a separate signing service behind the signer port; a glossary entry for the HSM and
  the token.

## Enforcement

### Signing in with OpenID Connect

Tests of signing in with OpenID Connect (clauses 61, 64 and 90 to 94) will carry `Verifies:` for
this ADR. They run against an in-process test issuer with its own keys, discovery document and JWKS
endpoint:

- A valid token on `/api/v1/agents` is admitted.
- Each of these is answered `401` and audited:
  - a token with a wrong `iss`;
  - one with an `aud` naming another audience while `azp` names `client_id`;
  - one with an `aud` naming the canonical URI of `/mcp` beside `client_id`;
  - an ID token of the UI's client with its `nonce`, or one with `at_hash` and no `nonce`;
  - one with an expired `exp`, a future `nbf`, or a `required_claim` that does not hold.
- A token signed with `none`, or with HS256 over the RSA key's bytes, is refused. So is one with
  RS256 against an EC key, or with ES256 on the wrong curve.
- A token naming an unknown `kid` refetches the key set once, and a second one within the minute
  does not.
- With the issuer unreachable, the Server starts, Basic is admitted, and a bearer request is
  answered `503`.
- With `[rest.auth.oidc]`, `/` and `/api/v1/openapi.json` answer without a credential, and
  `/api/v1/agents` answers `401` with a Bearer challenge. A Basic challenge stands beside it when
  Basic users are configured and the request carries no `Sec-Fetch-Mode`, or `navigate` there. For
  `Sec-Fetch-Mode: cors` there is none.
- Without `[rest.auth.oidc]`, `/` answers `401` with the Basic challenge.
- `[rest.auth]` with neither `basic_users` nor `[rest.auth.oidc]`, `[rest.auth.oidc]` without
  `required_claim`, and a non-loopback `listen` without `[rest.auth]`, fail startup naming the
  keys.
- An act through a token is audited with `iss`, `sub` and `preferred_username`; an act through
  Basic with the user name; each says which.
- The Content Security Policy names the issuer's origin in `connect-src` with OIDC and does not
  without it.
- `cargo tree` of the Server contains no `aws-lc-rs` and no `rsa`.

**Not mechanically decidable:** that the UI never writes a token to browser storage. A review of
`crates/fleet-server/static/` checks it, and the test above that refuses foreign origins in the
policy limits what a mistake reaches.

### Transport and the two planes

Every test named below carries `Verifies: SEC-tls13-transports-bounded` today. They decide the
clauses carried unchanged. On acceptance their markers move to
`Verifies: SEC-operator-oidc-beside-basic`. A test that also verifies Q-2 or
`CLT-modes-and-gateway-bounds` says so where it is listed.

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
  `a_plain_connection_past_the_rate_that_sends_the_http2_preface_is_closed`. A connection past the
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
  clause 67 (clauses 43,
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

### Admission and revocation

Where a test below also covers a clause another ADR carries, that ADR is named beside it.

The tests named below as carrying `Verifies: SEC-admission-bootstrap-ca-optional` carry it today.
On acceptance their markers move to `Verifies: SEC-operator-oidc-beside-basic`.

- [`crates/fleet-server/src/config.rs`](../../crates/fleet-server/src/config.rs):
  - `an_auth_section_is_refused_at_startup` (clause 49);
  - `the_client_ca_is_required_at_startup` (clauses 53, 65);
  - `an_enrolment_section_needs_a_bootstrap_ca_or_a_token_listener` and
    `a_bootstrap_ca_key_without_its_certificate_is_refused` (clause 65), added with
    SEC-admission-bootstrap-ca-optional;
  - `rest_auth_verifies_its_hashes_and_carries_the_basic_challenge`,
    `an_unusable_rest_auth_section_is_rejected`,
    `the_operator_plane_requires_authentication_off_the_loopback` (clause 61);
  - `a_server_without_tls_is_refused_at_startup` (clause 63);
  - `a_plaintext_credential_is_refused_naming_its_entry`, which holds the Basic cases alone, and
    `a_weak_argon2id_hash_is_refused` (clause 69).
- [`crates/fleet-server/tests/mutual_tls.rs`](../../crates/fleet-server/tests/mutual_tls.rs):
  - `a_member_is_admitted_on_its_certificate_alone` and `an_authorization_header_is_ignored`, over
    both transports (clauses 49, 54);
  - `a_client_certificate_is_required_in_the_handshake_on_the_agent_plane` (clauses 53, 66);
  - `a_csr_is_answered_with_an_issued_certificate`,
    `a_csr_to_a_server_that_signs_nothing_is_a_bad_request` (clause 56);
  - `a_bootstrap_ca_sharing_its_subject_with_the_client_ca_is_refused` (clause 65);
  - `without_a_bootstrap_ca_a_bootstrap_certificate_fails_the_handshake` and
    `without_a_bootstrap_ca_issuing_one_answers_409_naming_the_setting` (clauses 53, 65), added
    with SEC-admission-bootstrap-ca-optional;
  - `without_a_bootstrap_ca_a_certificate_below_an_intermediate_fails_admission` (clauses 54, 65),
    added with SEC-admission-bootstrap-ca-optional;
  - `a_bootstrap_certificate_is_refused_outside_an_enrolment_window` (clauses 57, 67; the enrolment
    connection,
    [SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md));
  - `an_enrolment_request_waits_for_an_operator_and_is_issued_on_approval` (clauses 52, 66; the
    window, [SRV-state-stores-contract-pair §8](SRV-state-stores-contract-pair.md); the enrolment
    connection and the pending list,
    [SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md));
  - `a_rejected_request_is_refused_and_closing_the_window_shuts_enrolment` (the window,
    [SRV-state-stores-contract-pair §8](SRV-state-stores-contract-pair.md); the enrolment
    connection,
    [SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md));
  - `an_unknown_request_is_not_approved_and_is_rejected_before_it_arrives` (the pending list,
    [SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md));
  - `repeated_failures_from_one_address_are_throttled`,
    `the_operator_plane_counts_its_failures_in_a_table_of_its_own` (clause 67);
  - `an_operator_sees_each_host_and_can_mark_a_gateway` (the host and its mark,
    [SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md)).
-
  [`crates/fleet-server/src/operator_plane/credentials.rs`](../../crates/fleet-server/src/operator_plane/credentials.rs):
  `a_basic_password_is_verified_against_its_argon2id_hash`,
  `an_unknown_user_costs_the_same_verification`, `a_basic_verification_is_remembered_and_bounded`,
  `password_hashes_are_bounded_and_off_the_async_workers`,
  `the_comparison_hash_matches_the_costliest_user` (clause 50).
- [`crates/fleet-server/src/trust/throttle.rs`](../../crates/fleet-server/src/trust/throttle.rs):
  `attempts_under_way_count_and_a_slash_64_is_one_peer` (clause 50);
  `a_peer_that_fails_too_often_waits_out_the_back_off`, `a_full_table_keeps_an_address_in_back_off`,
  `the_table_is_bounded_and_drops_the_oldest` (clause 67).
- [`crates/fleet-server/src/program.rs`](../../crates/fleet-server/src/program.rs):
  `hash_credential_hashes_a_basic_password_alone` (clause 69).
- [`crates/fleet-agent/src/config/mod.rs`](../../crates/fleet-agent/src/config/mod.rs):
  `a_leftover_auth_section_is_ignored_with_a_notice` (clause 51);
  [`crates/fleet-agent/src/config/file.rs`](../../crates/fleet-agent/src/config/file.rs):
  `admission_needs_a_client_identity_and_nothing_else` (clause 53).
- [`crates/fleet-server/src/listeners/tls.rs`](../../crates/fleet-server/src/listeners/tls.rs):
  `a_certificate_not_issued_by_the_client_ca_only_enrols` (clauses 54, 65; the enrolment connection,
  [SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md)).
- [`crates/fleet-server/src/trust/enrolment.rs`](../../crates/fleet-server/src/trust/enrolment.rs):
  `the_window_is_closed_by_default_and_bounded`, `closing_the_window_expires_every_request` (the
  window, [SRV-state-stores-contract-pair §8](SRV-state-stores-contract-pair.md));
  `a_request_waits_for_an_operator_and_is_answered_once_decided`, `the_queue_is_bounded` (the
  enrolment connection and the pending list,
  [SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md)).
- [`crates/fleet-server/src/trust/ca.rs`](../../crates/fleet-server/src/trust/ca.rs):
  - `signs_a_request_into_a_certificate`, `the_request_cannot_dictate_the_certificates_powers`,
    `refuses_a_request_that_does_not_parse` (clause 56; the issued certificate's subject,
    [SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md));
  - `a_renewal_proof_names_the_certificate_and_its_host` (the host,
    [SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md); the
    renewal proof, [CLT-modes-and-gateway-bounds](CLT-modes-and-gateway-bounds.md));
  - `a_canonical_uuid_anywhere_in_a_value_is_a_claim`, `hex_without_hyphens_is_no_claim`,
    `a_san_is_read_for_claims`, `a_claim_in_a_bmp_or_universal_string_is_read` (clauses 70, 71);
  - `two_certificates_from_one_key_have_two_serials` (clause 74).
- [`crates/fleet-server/src/fleet/session.rs`](../../crates/fleet-server/src/fleet/session.rs):
  `a_host_cannot_report_for_another_hosts_agent` (clause 60; the host,
  [SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md)).
-
  [`crates/fleet-agent/tests/certificate_renewal_e2e.rs`](../../crates/fleet-agent/tests/certificate_renewal_e2e.rs):
  `a_client_renews_each_certificate_before_it_expires` (clauses 56, 58; the renewal proof,
  [CLT-modes-and-gateway-bounds](CLT-modes-and-gateway-bounds.md)).
- [`crates/fleet-agent/src/connection/csr.rs`](../../crates/fleet-agent/src/connection/csr.rs):
  `a_client_without_a_certificate_asks_and_keeps_its_key` (clause 56; the enrolment connection,
  [SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md));
  `the_private_key_is_written_owner_only`, `an_issued_certificate_becomes_the_identity`,
  `a_certificate_without_a_pending_key_is_refused` (clause 55);
  `a_certificate_in_its_renewal_window_is_requested_again` (clause 58).
-
  [`crates/fleet-agent/tests/packages_download.rs`](../../crates/fleet-agent/tests/packages_download.rs):
  `the_client_certificate_goes_to_the_servers_origin_alone` (clause 66).
- [`crates/fleet-agent/tests/gateway_tls.rs`](../../crates/fleet-agent/tests/gateway_tls.rs):
  `a_downstream_agent_with_a_certificate_reaches_the_server_over_tls`,
  `a_downstream_peer_without_a_certificate_is_refused` (clause 59).
- [`crates/fleet-server/tests/rest_auth.rs`](../../crates/fleet-server/tests/rest_auth.rs):
  `a_request_without_credentials_is_answered_401_with_a_basic_challenge`,
  `the_configured_operator_reaches_the_api`, `the_ui_and_the_api_docs_are_guarded_too`,
  `the_agent_plane_is_untouched_by_the_operator_credential` (clauses 61, 64);
  [`crates/fleet-server/tests/rest_api.rs`](../../crates/fleet-server/tests/rest_api.rs):
  `a_cross_site_state_changing_post_is_refused` (clause 62).
- [`crates/fleet-server/tests/mutual_tls.rs`](../../crates/fleet-server/tests/mutual_tls.rs), the
  claim check: `a_csr_claiming_another_instance_uid_is_a_bad_request`,
  `a_csr_claiming_its_own_instance_uid_is_signed`, `a_csr_claiming_nothing_is_signed_as_before`,
  and `an_enrolment_csr_claiming_another_instance_uid_never_reaches_the_queue` (clauses 72, 73).
-
  [`crates/fleet-server/src/trust/revocation.rs`](../../crates/fleet-server/src/trust/revocation.rs):
  - `a_host_is_bounded_and_speaks_only_for_its_own_agents` (the host,
    [SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md));
  - `a_revocation_follows_every_renewal` (clause 76);
  - `the_list_survives_a_restart_and_can_be_lifted` (clause 78; the persisted list,
    [SRV-state-stores-contract-pair §10](SRV-state-stores-contract-pair.md));
  - `a_renewal_stays_revoked_after_its_revoked_ancestor_expires` (clause 76; the persisted list,
    [SRV-state-stores-contract-pair §10](SRV-state-stores-contract-pair.md));
  - `the_list_and_the_register_are_bounded`,
    `an_expired_register_entry_is_dropped_with_its_revocation` (the register and the persisted
    list, [SRV-state-stores-contract-pair](SRV-state-stores-contract-pair.md)).
-
  [`crates/fleet-server/src/stores/fs/revocation.rs`](../../crates/fleet-server/src/stores/fs/revocation.rs):
  - `the_ledger_survives_a_reopen` (the register and the persisted list,
    [SRV-state-stores-contract-pair](SRV-state-stores-contract-pair.md));
  - `a_persisted_credential_entry_is_dropped_on_load` (clause 77): a list holding a credential
    entry beside a certificate entry loads with the certificate entry alone. It is written back
    without the credential entry, and the drop is logged.
- [`crates/fleet-server/tests/mutual_tls.rs`](../../crates/fleet-server/tests/mutual_tls.rs),
  revocation:
  - `a_revoked_certificate_is_refused_on_both_transports_and_the_download` (clauses 75, 78, 79),
    which also asserts that the `401` carries no `WWW-Authenticate` header;
  - `a_revocation_closes_the_session_it_concerns_and_no_other` (clause 80);
  - `a_session_is_closed_when_its_certificate_expires` (clause 81);
  - `a_revocation_reaches_a_certificate_renewed_before_it` (clauses 74, 76; the register,
    [SRV-state-stores-contract-pair](SRV-state-stores-contract-pair.md));
  - `a_revocation_names_its_issuer_by_role_whatever_the_issuer_is_called` (clause 75);
  - `a_csr_for_another_agent_still_descends_from_the_presented_certificate` (the register,
    [SRV-state-stores-contract-pair](SRV-state-stores-contract-pair.md); revocation behind a
    Gateway, [CLT-modes-and-gateway-bounds](CLT-modes-and-gateway-bounds.md));
  - `a_marked_gateway_is_handed_the_revoked_certificates_with_their_renewals` (clause 82: an
    unmarked member is answered `403`, and an unchanged list `304`);
  - `a_bootstrap_certificate_is_not_handed_the_list` (clause 82);
  - `a_credential_revocation_is_answered_400` (clause 77): `{"credential": …}` is refused with
    `400`, and the list is unchanged.
-
  [`crates/fleet-agent/tests/gateway_revocation_e2e.rs`](../../crates/fleet-agent/tests/gateway_revocation_e2e.rs):
  `a_certificate_the_server_revokes_is_refused_behind_the_gateway` (clause 82; revocation behind a
  Gateway, [CLT-modes-and-gateway-bounds](CLT-modes-and-gateway-bounds.md)).
- The Server refuses to start on a bootstrap CA key that does not match `bootstrap_ca_file` or that
  is the client CA's key. Without `bootstrap_ca_key_file` it starts, admits a bootstrap certificate
  made elsewhere, and answers `POST /api/v1/bootstrap-certificates` with `409` (clause 65).
- A request carrying a bootstrap certificate the Server issued is listed with the
  `bootstrap_serial` that `GET /api/v1/bootstrap-certificates` lists for it.
  `PendingEnrolment` in the OpenAPI document carries the field (the pending list,
  [SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md)).
- The tests that [SRV-instances-share-one-database](SRV-instances-share-one-database.md) names
  verify clauses 80 and 82 across instances.

Tests that carry `Verifies: SEC-admission-bootstrap-ca-optional` verify the CA keys on a token
(clauses 56, 65 and 83 to 89), against SoftHSM2 where a token is needed:

- A host certificate and a bootstrap certificate signed through a SoftHSM2 token verify against the
  CA certificate on the token. Each signature wrote an audit entry naming the key label (clauses 56,
  65, 85, 86).
- A `pin_file` that others may read, or its group may write, fails startup naming it (clause 83).
- `[client_ca]` with both `key_file` and `key_label`, or a `key_label` without `[pkcs11]`, fails
  startup naming the keys. With either store, a `key_file` alone starts without a token (clauses
  56, 84).
- A module whose manufacturer is `SoftHSM` starts with the warning and the
  `pkcs11.software_token` audit entry (clause 87).
- The Server starts against a SoftHSM2 token whose `softhsm2.conf` is named only by
  `SOFTHSM2_CONF`, and `server.toml` holds no path of SoftHSM2's own beside `[pkcs11] module`
  (clause 87).
- `opamp-fleetctl pki token-init` creates the client CA's, the bootstrap CA's and the audit key on
  the token, none of them extractable. It signs both CA certificates through the token, writes no
  key file, and refuses a label the token already holds. `pki init --ca-keys-on-token` writes
  neither the client CA nor the bootstrap CA (the commands,
  [OPS-operator-program-fleetctl §7](OPS-operator-program-fleetctl.md),
  [OPS-operator-program-fleetctl §8](OPS-operator-program-fleetctl.md) and
  [OPS-operator-program-fleetctl §16](OPS-operator-program-fleetctl.md)).
- `client_ca_file` with two CA certificates admits a member of either. The Server accepts a renewal
  proof whose certificate the old CA signed, and the token's key signs the renewal (clause 88).
- Every certificate signed with a token key writes `pkcs11.signed` naming its label and use case.
  With no place in the record nothing is signed (clause 86).
- On PostgreSQL, two instances name their CA keys by their labels on one SoftHSM2 token. They
  share one `cryptoki` context in one test process. Both start, and both sign renewals (clauses
  83, 89). [SEC-audit-records-chained](SEC-audit-records-chained.md) carries the check of the
  audit key's label across instances.

Further tests carry `Verifies: SEC-admission-bootstrap-ca-optional`:

- [`crates/fleet-agent/src/config/file.rs`](../../crates/fleet-agent/src/config/file.rs):
  `redaction_masks_credential_values_and_keeps_everything_else`.
-
  [`crates/fleet-agent/src/connection/settings.rs`](../../crates/fleet-agent/src/connection/settings.rs):
  `verify_sends_no_authorization_even_when_one_is_offered`.
- [`crates/fleet-agent/src/connection/csr.rs`](../../crates/fleet-agent/src/connection/csr.rs):
  `a_stale_staged_certificate_is_never_paired_with_another_key`,
  `a_swap_cut_short_recovers_to_a_matching_pair`,
  `accept_cut_short_at_any_step_recovers_to_a_matching_pair` and
  `the_state_directory_a_request_creates_is_owner_only`.
- [`crates/fleet-agent/src/engine.rs`](../../crates/fleet-agent/src/engine.rs):
  `a_new_certificate_request_is_owed_at_once_and_a_repeated_one_is_not`.
-
  [`crates/fleet-agent/src/gateway/revocations.rs`](../../crates/fleet-agent/src/gateway/revocations.rs):
  `an_oversized_revocation_list_is_refused_like_an_unreadable_one` and
  `the_revocation_list_is_fetched_without_authorization`.
- [`crates/fleet-agent/tests/enrolment_e2e.rs`](../../crates/fleet-agent/tests/enrolment_e2e.rs):
  `an_enrolment_and_a_renewal_each_issue_one_certificate_over_http`,
  `an_enrolment_and_a_renewal_each_issue_one_certificate_over_websocket` and
  `an_enrolment_needs_no_heartbeat`.
-
  [`crates/fleet-agent/tests/gateway_revocation_e2e.rs`](../../crates/fleet-agent/tests/gateway_revocation_e2e.rs):
  `an_unmarked_gateway_admits_nobody`.
- [`crates/fleet-agent/tests/gateway_tls.rs`](../../crates/fleet-agent/tests/gateway_tls.rs):
  `a_downstream_authorization_header_is_ignored_and_not_forwarded` and
  `a_downstream_websocket_authorization_header_is_ignored_and_not_forwarded`.
-
  [`crates/fleet-agent/tests/interop_opamp_go.rs`](../../crates/fleet-agent/tests/interop_opamp_go.rs):
  `opamp_go_client_against_our_tls_and_admission` and
  `our_client_against_opamp_go_server_requiring_a_client_certificate`.
- [`crates/fleet-agent/tests/service_smoke.rs`](../../crates/fleet-agent/tests/service_smoke.rs):
  `an_install_enrols_with_a_bootstrap_p12_and_the_service_runs_on_the_issued_certificate`.
- [`crates/fleet-core/src/pkcs11.rs`](../../crates/fleet-core/src/pkcs11.rs):
  `a_raw_signature_becomes_der` and `the_point_is_read_wrapped_or_bare`.
- [`crates/fleet-core/src/renewal.rs`](../../crates/fleet-core/src/renewal.rs):
  `a_length_past_the_content_does_not_parse` and
  `a_proof_round_trips_and_a_torn_one_does_not_parse`.
- [`crates/hivevm-pki/src/csr.rs`](../../crates/hivevm-pki/src/csr.rs):
  `a_request_is_exactly_one_pem_block`.
- [`crates/hivevm-pki/src/lib.rs`](../../crates/hivevm-pki/src/lib.rs):
  `a_serial_is_named_one_way`.
-
  [`crates/fleet-server/src/agent_plane/agent_cases.rs`](../../crates/fleet-server/src/agent_plane/agent_cases.rs):
  `the_gateways_list_body_keeps_its_bytes`.
- [`crates/fleet-server/src/trust/ca.rs`](../../crates/fleet-server/src/trust/ca.rs):
  `a_certificate_carries_the_key_fingerprint_of_its_request`,
  `a_proof_and_the_key_it_signs_come_from_one_pem_block`,
  `a_proof_from_another_ca_holds_only_for_a_client_leaf_it_issued` and
  `no_code_reads_a_request_through_another_pem_reader`.
- [`crates/fleet-server/src/config.rs`](../../crates/fleet-server/src/config.rs):
  `a_ca_key_is_a_file_or_a_label_and_a_label_needs_the_token` and
  `keys_on_the_token_do_not_make_an_instance_alone`.
-
  [`crates/fleet-server/src/operator_plane/credentials.rs`](../../crates/fleet-server/src/operator_plane/credentials.rs):
  `one_address_holds_one_password_hash_at_a_time`.
- [`crates/fleet-server/src/trust/enrolment.rs`](../../crates/fleet-server/src/trust/enrolment.rs):
  `a_request_whose_bootstrap_certificate_is_revoked_is_withdrawn_unsigned` and
  `withdrawing_takes_only_the_waiting_requests_of_a_revoked_certificate`.
- [`crates/fleet-server/src/fleet/session.rs`](../../crates/fleet-server/src/fleet/session.rs):
  `a_report_refused_at_the_ceiling_binds_nothing`.
-
  [`crates/fleet-server-ha/src/stores/postgres/enrolment.rs`](../../crates/fleet-server-ha/src/stores/postgres/enrolment.rs):
  `an_approval_whose_bootstrap_certificate_the_list_names_signs_nothing`.
-
  [`crates/fleet-server-ha/src/stores/postgres/ledger.rs`](../../crates/fleet-server-ha/src/stores/postgres/ledger.rs):
  `an_approval_of_a_revoked_bootstrap_certificate_registers_nothing`,
  `one_list_version_never_names_two_gateway_bodies` and
  `the_prune_keeps_an_entry_a_valid_renewal_in_the_database_descends_from`.
-
  [`crates/fleet-server/src/trust/revocation.rs`](../../crates/fleet-server/src/trust/revocation.rs):
  `a_binding_being_written_counts_against_the_hosts_bound`,
  `a_check_does_not_rebuild_the_revoked_set`, `a_check_does_not_wait_for_a_host_write`,
  `a_check_does_not_wait_for_a_prune_to_write_the_hosts`,
  `a_failed_write_of_forgotten_hosts_fails_no_issuance_or_start`,
  `a_reload_keeps_each_chain_under_its_root`, `a_revocation_answers_the_same_through_every_change`
  and `an_approval_of_a_revoked_bootstrap_certificate_registers_nothing`.
- [`crates/fleet-server/src/listeners/tls.rs`](../../crates/fleet-server/src/listeners/tls.rs):
  `an_intermediate_named_like_the_client_ca_only_enrols`.
- [`crates/fleet-server-ha/tests/instances.rs`](../../crates/fleet-server-ha/tests/instances.rs):
  `a_duplicate_on_live_connections_of_different_peers_is_rekeyed`,
  `a_gateway_whose_instance_stopped_serves_the_list_and_the_floors_the_other_holds`,
  `a_revocation_committed_while_the_listening_connection_was_cut_ends_its_session_once_back`,
  `a_revocation_on_one_instance_ends_the_session_on_the_other`,
  `a_revocation_through_the_operator_plane_instance_ends_the_session_on_the_agent_plane_one`,
  `an_enrolment_approved_on_one_instance_is_handed_out_by_the_other`,
  `an_etag_one_instance_answered_is_answered_304_by_another`,
  `the_ceiling_on_agent_records_holds_across_instances` and
  `two_instances_on_one_token_both_sign_renewals`.
- [`crates/fleet-server/tests/mutual_tls.rs`](../../crates/fleet-server/tests/mutual_tls.rs):
  `a_certificate_whose_facts_do_not_read_is_refused_on_both_routes`,
  `a_kept_alive_connection_is_refused_once_its_certificate_expires`,
  `a_kept_alive_connection_reaches_the_download_no_further_once_its_certificate_expires`,
  `a_leaf_of_either_of_two_same_named_client_cas_is_admitted`,
  `a_renewal_request_is_read_from_exactly_one_pem_block`,
  `a_revocation_naming_no_certificate_is_answered_400`,
  `every_unavailable_reply_names_the_agent_it_answers` and
  `revoking_a_bootstrap_certificate_withdraws_the_requests_waiting_with_it`.
- [`crates/fleet-server/tests/pkcs11.rs`](../../crates/fleet-server/tests/pkcs11.rs):
  `a_bootstrap_key_on_the_token_is_its_own`,
  `a_host_moves_to_the_token_key_at_its_ordinary_renewal`, `a_label_two_tokens_carry_fails_startup`,
  `a_software_token_says_so`, `more_signers_than_sessions_take_turns_on_the_pool`,
  `the_server_starts_on_a_software_token_and_says_so`,
  `the_token_signs_and_every_signature_is_audited`, `what_is_not_there_fails_startup_naming_it` and
  `without_a_record_nothing_is_signed`.
- [`crates/fleet-server/tests/rest_api.rs`](../../crates/fleet-server/tests/rest_api.rs):
  `a_cross_site_enrolment_decision_is_refused` and
  `a_post_from_a_foreign_origin_without_fetch_metadata_is_refused`.
- [`crates/fleet-tools/src/pki.rs`](../../crates/fleet-tools/src/pki.rs):
  `init_with_the_ca_keys_on_the_token_leaves_both_cas_to_it` and
  `token_init_makes_the_keys_on_the_token_and_writes_none`.
- [`crates/fleet-tools/tests/token_init_e2e.rs`](../../crates/fleet-tools/tests/token_init_e2e.rs):
  `the_server_signs_with_what_token_init_made`.

These tests also carry `Verifies: Q-2`. Each holds a bound on state a peer can grow:

- [`credentials.rs`](../../crates/fleet-server/src/operator_plane/credentials.rs):
  `a_basic_verification_is_remembered_and_bounded`,
  `one_address_holds_one_password_hash_at_a_time` and
  `password_hashes_are_bounded_and_off_the_async_workers` (clause 50);
- [`throttle.rs`](../../crates/fleet-server/src/trust/throttle.rs):
  `the_table_is_bounded_and_drops_the_oldest` (clause 67);
- [`enrolment.rs`](../../crates/fleet-server/src/trust/enrolment.rs): `the_queue_is_bounded`;
- [`revocation.rs`](../../crates/fleet-server/src/trust/revocation.rs):
  `a_binding_being_written_counts_against_the_hosts_bound`,
  `a_host_is_bounded_and_speaks_only_for_its_own_agents` and
  `the_list_and_the_register_are_bounded`.

**Not mechanically decidable:** clauses 60 and 68. Review holds them.

- Clause 60 decides what is *not* built beyond the host. No test can show the absence of a
  per-Agent authorization the design rejects.
- Clause 68 rests on the CAs a Gateway trusts, which the Server cannot see.
