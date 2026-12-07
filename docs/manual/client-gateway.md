# Gateway Mode: carrying other Clients

[← The Client](client.md) · [User Manual](README.md)

A Client at a network boundary may carry other Clients' Agents upstream over a small pool of
connections. Use it for a network the Server cannot reach into, or for a fleet too large to give
every Agent a connection of its own.

## At a glance

| | |
|---|---|
| Turn on | a `[gateway]` section with `listen` and `[gateway.tls]` |
| Downstream | mutual TLS 1.3 only, `wss://` and `https://` both served |
| Upstream | `wss://` only (or `ws://` to the loopback); under this Client's own certificate |
| Upstream connections | at most `upstream_connections`, default 10, opened as Agents appear |
| Downstream connections | at most `max_connections`, default 10 000; past it, `503` |
| Agents per host behind it | `max_carried_agents`, default 10 000; 1 000 000 in all |
| Rate per host behind it | 10 messages a second, burst 300 |
| Package cache | `<state_dir>/gateway-packages`, at most `package_cache_bytes`, default 10 GiB |
| Revocation list | fetched every 30 s; without one younger than 300 s every peer gets `503` |
| Package floors | `/v1/package-floors` and `/v1/package-floors/ml-dsa-65`, each fetched at its start and hourly ([below](#package-floors)) |
| Enrolment | relayed for hosts on `https://`, with `bootstrap_ca_file` set |

Every key, default and zero: [the reference](client-config-reference.md#every-key-at-a-glance).

```toml
[gateway]
listen = "0.0.0.0:4320"
upstream_connections = 10          # a cap, not a count
max_carried_agents = 10000         # instance_uids one host behind it may bind
max_connections = 10000            # downstream connections held at once; 0 fails startup
package_cache_bytes = 10737418240  # the package cache's bound, 10 GiB
[gateway.tls]
cert_file = "gateway.pem"          # what this Gateway presents to its Agents
key_file = "gateway-key.pem"
client_ca_file = "client-ca.pem"   # the CA every downstream Agent's certificate chains to
# bootstrap_ca_file = "bootstrap-ca.pem"  # optional: relays enrolments, see below
```

- Without `[gateway.tls]` or its `client_ca_file`, the start fails, on a loopback `listen` too.
  There is no plaintext Gateway.
- A downstream handshake requires a certificate that chains to `client_ca_file`, or to
  `bootstrap_ca_file` where set. A peer without one never reaches OpAMP.
- Point the Clients behind it at this address, as `wss://` or `https://`. Each still needs its own
  client certificate. Nothing else changes for them.
- A host may supervise its own processes *and* be a Gateway.

![An Agent talking to the Server through a Gateway: the Gateway fetches the revocation list, checks each report's binding, forwards it unchanged under its own certificate, routes replies and pushes back by instance_uid, and serves packages from its cache](../images/communication-gateway.png)

## Each Agent belongs to one host

An Agent's `instance_uid` is **bound** to the host of the first report for it. The host is the one
the certificate names (`urn:opamp-fleet:host:<id>`). A certificate without one binds to the host the
Server gives it at its first renewal, so its Agents stay bound across it.

| Situation | The Gateway |
|---|---|
| a report for an Agent bound to another host | does not forward it: dropped on WebSocket, `403` on plain HTTP, logged |
| a host past `max_carried_agents`, or the Gateway past 1 000 000 | replaces that host's least recently heard Agent without connection or offer; with none, refuses and logs |
| a host's latest certificate end (`notAfter`) passed | ends every binding of the host, its connections and offers, and logs the count |
| the revocation list names the host's certificate | the same |
| a report under an expired certificate | binds nothing |

- The log names the first five refusals per host and minute, then counts the rest in one line.
- The Gateway checks the ends at start, at each new revocation list, and hourly.
- A host that keeps renewing keeps its Agents.
- **Moving an Agent to another host behind the same Gateway** is refused until the old host's
  certificate ends. To free it at once, revoke the old host's certificate.
- A certificate renewed through a Gateway carries a renewal proof. This Client always sends one,
  and the Server refuses a request without it there.

## Connections, upstream and downstream

**Upstream.** `upstream_connections` is a ceiling. A Gateway in front of three Agents holds three.
Each Agent stays on its connection while it lives. Every connection presents this Gateway's
certificate, so any connection carries any Agent. A polling upstream cannot carry the Server's
messages to the Agents, so the configuration refuses it.

**Through a proxy.** A Gateway with [`[proxy]`](client-connection.md#proxy-through-an-http-proxy)
opens its upstream connections, and fetches its package cache, its revocation list and its floors,
through the proxy. A Client behind a Gateway on the same network names the Gateway in its own
[`no_proxy`](client-connection.md#the-no-proxy-list), or its connection to the Gateway goes
through the proxy too:

```toml
[proxy]
url = "http://proxy.corp.example:3128"
no_proxy = ["gw.corp.example"]
```

**Downstream.** `max_connections` counts each connection from its accept until it closes. Past it:

| What | Detail |
|---|---|
| answer | `503` after the TLS handshake, with a `Retry-After` of 1 to 30 s drawn at random, so hosts behind a restarted Gateway return spread out. HTTP/1.1 only; the connection then closes. An HTTP/2 peer is closed without an answer. |
| at most 64 such answers at once | a connection past them is closed right after its accept, before the handshake |
| open connections | keep working |
| log and measure | the peer's host, or its address when closed before the handshake; `opamp_fleet.gateway.refusals`, `connection_cap` |

A site past 10 000 connections raises the key together with the process's limit on open files.

**A slow reader.** Each WebSocket peer has a queue of 64 Server messages. When it is full, the
Gateway ends that peer's connection and drops the message. Other Agents on the same upstream keep
theirs. The peer reconnects with backoff and sends a full status report, so the Server resends what
it missed. Each end is logged and counted under `slow_reader`. A plain-HTTP reply is not affected.

**A peer that stops reading.** While bytes wait for a downstream peer, it must take 64 KiB of them
in each minute of waiting. Time in which nothing waits does not count. This holds for a reply, a
download from the cache, and a WebSocket session's messages. Below that the Gateway ends the
connection and logs a warning with the peer's address. A WebSocket session ends there without a
close frame. No measure counts it yet. A download from the cache reads its next 64 KiB only when
the peer's connection can take it, so a peer that reads nothing holds no thread of the Gateway.

## Enrolment through a Gateway

Give the Gateway the public certificate of the Server's bootstrap CA, the file its
`[enrolment] bootstrap_ca_file` names. Never give it the key.

```toml
[gateway.tls]
bootstrap_ca_file = "bootstrap-ca.pem"
```

- A CA in both `client_ca_file` and `bootstrap_ca_file` fails the start, naming both keys.
- A peer whose certificate chains to the bootstrap CA alone is an **enrolling peer**.
- The Gateway relays one thing for it: a plain-HTTP report with its certificate request and
  bootstrap proof, and nothing a member reports.
- **The proof must embed, byte for byte, the certificate of the handshake.** Otherwise `403`,
  logged.
  So one bootstrap certificate's holder spends no other's share at the Server.
- Anything else, a WebSocket upgrade included, gets `403` and a log line.
- The Gateway does not check the proof's signature. The Server does, and decides as for any
  enrolment. Outside a window the answer is `Unavailable`, which the Client waits out.
- The request binds nothing, is offered nothing, and is served no download. Once its certificate
  arrives, the host reports as a member under its own `instance_uid`.
- Point an enrolling host at an `https://` endpoint. Switch it to `wss://` once enrolled, if it is
  to receive the Server's messages at once.
- An enrolment through two Gateways in a row is not relayed.

The sequence: [Enrolment](client-connection.md#enrolment-the-first-certificate).

## The package cache

One artifact crosses the upstream link once, not once per Agent.

| | |
|---|---|
| **What it fetches** | An offer whose `download_url` is a path on the Server's download route. It fetches once, before any Agent asks, with this Client's certificate. |
| **While fetching** | A request for it gets `503` with `Retry-After: 30`, which the Client behind waits out. |
| **At most** | four fetches at once |
| **Pace floor** | a fetch below 64 KiB/s on average after the first minute of a request fails. It does not resume. |
| **A body that breaks off** | resumes by range, up to 5 times, as a Client's download does. The pace floor counts from each resumed request. |
| **Rate at the Server** | each fetch costs one request of the Gateway's rate. A `429` is waited out, and the fetch frees its slot meanwhile. |
| **Not marked as a Gateway** | the Server refuses the fetch until the operator marks the host as a Gateway; the log says so |
| **A failed fetch** | refused, interrupted or wrong bytes. The Agents' requests get `404`, and relaying the same offer again does not retry. The artifact is fetched again when it newly appears in an Agent's offer. |
| **What it does not fetch** | an offer with an absolute URL, which only a foreign Server sends. The Client refuses such a download anyway. |
| **What it holds** | only bytes whose SHA-256 is the offer's: staged, hashed, renamed when they match. The Agent still checks hash and signature itself. |

```mermaid
---
config:
  look: handDrawn
---
flowchart TD
    O(["offer relayed: a path on the download route"]) --> S{"a free slot of four?"}
    S -- "no: wait" --> S
    S -- "yes" --> Q["request from the Server"]
    Q --> A{"answer"}
    A -- "429" --> W["wait it out, slot freed"] --> S
    A -- "refused" --> F["fetch fails:<br/>Agents get 404 until the<br/>artifact newly appears in an offer"]
    A -- "200 or 206" --> B["stream to the cache"]
    B -- "below 64 KiB/s on average<br/>after the request's first minute" --> F
    B -- "body broke off,<br/>fewer than 5 resumes" --> R["resume by range"] --> Q
    B -- "body broke off, 5 resumes used" --> F
    B -- "complete" --> H{"SHA-256 is the offer's?"}
    H -- "no" --> F
    H -- "yes" --> C["rename into the cache, serve"]
```

While the fetch runs, a Client asking for the artifact gets `503` with `Retry-After: 30`. The
table above says each step in words.

**Who receives it.** The download route listens on `listen`, behind the same handshake and
revocation list.

- A Client gets an artifact only when the Gateway relayed its offer over a connection whose
  certificate names the same host as the request's.
- An offer relayed for an Agent over another host's connection is not recorded, and logged.
- An offer relayed over a certificate without a host serves nobody and is not fetched.
- Ranges: `bytes=<n>-` gets `206` with the rest, a start at or past the end `416`, any other form
  `200` with the whole artifact.
- Everything else gets `404`, the same whatever the reason. A cached artifact the Gateway cannot
  read gets it too, and is logged as a warning with its error.
- The log names the host, the serial and the path of each `404` and `416`: five per host and
  minute, the rest counted.

**Where, and how much.**

- `<state_dir>/gateway-packages`, owner-only, emptied of artifacts at start.
- `package_cache_bytes` bounds what it holds and what it fetches. A fetch reserves the artifact's
  size before its first byte.
- To make room it deletes artifacts no current offer names, then the least recently used. A deleted
  offered artifact is fetched again by the next request, once per relayed offer.
- An artifact over `package_cache_bytes` or `max_artifact_size_bytes` is not stored or delivered.
  The log names it, and the Agent reports its download failed. Raise the bound before such a
  rollout.

**Offers live in memory.** After a restart, an Agent still installing draws its offer again when it
reconnects. One that already reported a failure and retries gets `404` until the Server offers
another version. Rolling out the same version again sends no new offer.

## How often a host behind it may be heard

The Server counts all a Gateway forwards in one bucket. So the Gateway gives each host behind it a
bucket of its own, sized as the Server sizes a host's:

```toml
[gateway.rate_limit]
messages_per_sec = 10  # tokens a host's bucket gains per second; 0 fails startup
burst = 300            # the bucket's capacity, a new one starts full; 0 fails startup
```

| | |
|---|---|
| Counted | every downstream report on `/v1/opamp`, WebSocket or HTTP, one it cannot decode, every download request, and an enrolling peer's request; before anything else is read |
| Not counted | the Gateway's own Supervisors and its upstream connection |
| Whose bucket | the host the certificate names, else the host the Server derives from issuer and serial. An enrolling peer by its address, IPv6 by its /64. |
| Past the limit | A report or enrolment request is not forwarded and binds nothing. It gets `Unavailable` with a retry after 30 s; a WebSocket stays open. A download gets `429` with `Retry-After: 30`. |
| Logged | once per host and minute, with the count |
| Memory | at most 1 000 000 buckets; a new host replaces the least recently heard |

- No value turns the limit off. Any other key in the section fails the start.
- A host whose Agents send more needs the limit raised at every Gateway it reports through. A host
  behind two Gateways has a bucket at each.

## What a Gateway keeps on disk

`<state_dir>/gateway-packages/bindings` holds each `instance_uid` with its host, each host's
certificate end, and the order the bindings were last heard.

- A new binding is appended and synced before the report that made it is forwarded.
- A removal is appended. The order is written at most once a minute and at shutdown.
- The file is rewritten at start, and whenever it has grown to twice what it holds.
- It is at most 512 MiB. On Linux and macOS it is `0600` and the Client's. On Windows the state
  directory's ACL covers it.
- A missing file is an empty one. A last line cut off by a crash is dropped.

**When the file cannot be read, the Gateway carries no Agent.** At start it refuses a file that:

- is a link, or no regular file;
- on Linux and macOS is not `0600` or not the Client's;
- is larger than 512 MiB, or names a format or version it does not read;
- holds a line it cannot parse before the last;
- cannot be rewritten at start, as on a full disk.

While it refuses the file, the Gateway answers every WebSocket upgrade, HTTP report and download
`503`. It still relays an enrolling peer's request. It leaves the file as it is and logs why at
start and hourly. The Client's own connection and Supervisors go on.

**To recover:** find out why it was refused. Remove the file and restart the Client. Each Agent is
then bound again by the next report for it, from whichever host sends one first.

## Package floors

A Gateway hands the hosts behind it the signed floors of its Server
([A signed floor](client-packages.md#a-signed-floor)). It serves two routes, each from its own
fetch.

| Route | Holds | Asked by |
|---|---|---|
| `/v1/package-floors` | every floor, with its Ed25519 signature | a Client with `verification_key` alone |
| `/v1/package-floors/ml-dsa-65` | the floors that carry both signatures | a Client that also names `verification_key_ml_dsa` |

- It fetches each route from its Server at its start and once an hour. Each route answers what the
  Gateway last fetched from that route. A failed fetch keeps what it held, and is logged.
- Both stand behind the handshake and the revocation verdict of `/v1/opamp`. An enrolling peer gets
  `403`. Before its first fetch, a route answers `503`.
- It checks no signature. Each host checks its own.
- **Update the Gateway before its hosts get the ML-DSA-65 key.** A Gateway of 0.8.10 or older
  answers `/v1/package-floors/ml-dsa-65` with `404`. A host with both keys behind it then keeps no
  new floor until the Gateway is updated. The floors it holds stay.

## What a Gateway does not do

- **It makes no authentication decision of its own.** A peer is admitted by its handshake. The
  `client_ca_file` is the fleet's client CA, never a bootstrap CA.
- It forwards no `Authorization` header. One a peer sends is ignored, and nothing replaces it.
- **The one refusal beyond the handshake is the Server's:** a certificate on the revocation list
  gets `401`. The list is fetched every 30 s. Without a list younger than 300 s every peer gets
  `503`. That happens at start, while the Server is away, and until the host is marked as a Gateway.
- **It never speaks for an Agent.** A peer that vanishes without `agent_disconnect` gets nothing
  sent in its name. The Server shows it **Connected + Stale**, once the Agent has a heartbeat.
- **It does not carry a downstream certificate upstream.** Mutual TLS is per hop. Upstream it
  presents its own `[tls]` or issued certificate.
- **It does not vouch for an enrolment.** The Server checks the proof and refuses a revoked
  bootstrap certificate. Without `bootstrap_ca_file` the handshake refuses every one.

## Watching a Gateway

These come beside the Client's own metrics, where the Server offers a metrics destination
([definitions](client-logging-audit.md#its-own-telemetry)). Add the alert rules where they arrive.

| Metric | Watch for |
|---|---|
| `opamp_fleet.gateway.connections` | the count nearing `max_connections` |
| `opamp_fleet.gateway.refusals` | `connection_cap`, `slow_reader`, and a host's refusals |
| `opamp_fleet.gateway.downloads` | `refused` answers of the cache: a host asking for what it was not offered, a range past the end, or a cached artifact it cannot read |
| `opamp_fleet.gateway.cache.size`, `.limit` | the size nearing the limit |
| `opamp_fleet.certificate.remaining`, `certificate.role` `gateway` | the `[gateway.tls]` certificate nearing its end; nothing renews it |

The Gateway also warns at start and hourly once that certificate has less than a sixth of its
validity left.
