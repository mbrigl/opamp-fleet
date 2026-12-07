# Spec: The transport layer in a crate of its own, `fleet-transport`

## Problem

The maintainer, and any Rust user who wants a hardened listener or a bounded connect, finds them in
the OpAMP crate, though the OpAMP specification defines none of it.

- The listener every OpAMP surface is served on, with its handshake and header-read bounds, its
  connection cap and rate, its pace floors and the peer certificate it carries, sits in `opamp`.
- The backoff with jitter sits in `opamp`, and the Client's Supervisor names the protocol crate to
  spread the restarts of a Managed Process.
- The bounded opening of a WebSocket and the bounds of a silent one sit in `opamp`'s WebSocket
  driver.
- The rule that plaintext goes to the loopback literals alone sits in the OpAMP endpoint module.
- The HTTP proxy is next. Two accepted records place its `CONNECT` tunnel in two different crates,
  `fleet-tls` and `opamp`, and it belongs in neither.

## Solution

The workspace holds nine crates, as
[DEV-nine-crates-transport-apart](../../adr/DEV-nine-crates-transport-apart.md) decides.
`fleet-transport` holds the listener and the connect every end shares, below any protocol: the
loopback rule, the listener with its pace floors, the backoff and the reading of `Retry-After`,
the bounded opening of a WebSocket and its silence bounds. `opamp` keeps the protocol and builds on
it. The HTTP proxy plan then builds its tunnel in `fleet-transport`. No behaviour changes: a host,
an operator and the Server see nothing of the split.

## Existing behaviour

- **What changes:** where the transport layer lives, the paths callers name it by, the features
  and dependencies of `opamp`, the workspace's member list, the crate lists of the checks, and the
  rules of the structural test.
- **What must stay, unchanged:** every behaviour of the moved code. The handshake and header-read
  bounds, the connection cap, the rate and its `503`, the bounded drain, the pace floors on bodies,
  messages and writes, the peer certificate and address in every request, the loopback rule on
  both ends, the backoff and its spread, the honoured `Retry-After`, the bounded opening of a
  WebSocket, and the ping and end of a silent one.
- **Which tests pin it:** the unit tests of the moved modules, `opamp`'s listener, endpoint and
  client-connection integration tests, the WebSocket driver's tests, the Server's connection-setup
  and transport tests, the Gateway's TLS, enrolment, cache and revocation tests, the Supervisor
  Endpoint's tests, the Supervisor's process tests, the download tests, and the interop test
  against opamp-go. Each ticket ends with all of them green.
- **A pure move.** No ticket changes an existing assertion. These mechanical changes are allowed,
  and each ticket lists in its hand-off the ones it made:
  - `use` paths and the paths in doc comments, as the map of
    [DEV-nine-crates-transport-apart §28](../../adr/DEV-nine-crates-transport-apart.md) has them;
  - the `Verifies:` markers and the citations of the superseded record, moved to the new
    identifier with every clause number kept;
  - a test module moving with its code, keeping its test names and markers;
  - a test of the listener that needs no item of `opamp` moving to `fleet-transport`'s tests with
    its name and assertions unchanged; a test that drives a WebSocket through `opamp`'s endpoint
    staying in `opamp`'s tests, because `fleet-transport` must not depend on `opamp`;
  - an item widened from crate-visible to public because it now crosses a crate. Each item of the
    list in [DEV-nine-crates-transport-apart §29](../../adr/DEV-nine-crates-transport-apart.md)
    that is public only because `opamp` or the Gateway still calls it carries `#[doc(hidden)]`;
  - two signatures, the exceptions the record names:
    - `open` of the WebSocket takes the endpoint, the headers of the upgrade request, the
      connector, the message limit, the bound and the local address, in place of `opamp`'s
      WebSocket settings, which carry the heartbeat;
    - `Silence::of` and `Silence::WITHOUT_HEARTBEAT` become `opamp`'s `silence_of` and
      `WITHOUT_HEARTBEAT`, since a method of `opamp` cannot stand on a type of `fleet-transport`;
  - the test that holds every WebSocket to one configuration splitting in two: its assertions on
    the configuration move with the configuration, and its scan that no source builds its own
    stays with the sources it reads, the path it searches for naming the new module.
- **Callers move in the same ticket as the code.** No crate keeps a module that re-exports a
  moved one, so no item has two paths in use.

## Goals served

- No `G-n` and no `Q-n` moves. The specification asks for neither logical separation nor
  publishability. The human decided on 2026-12-07 that the workspace serves both, and the record
  carries the reasons.
- Q-1 and Q-2 stay held by the same code: the loopback rule and the bounds move, they do not
  change.
- The split is the step before the HTTP proxy plan, which serves G-1, G-10, G-11, G-15 and G-17.

## User stories

1. As the maintainer, I want the listener, its floors, the backoff and the bounded connect in a
   crate named for them, so that a change to either lands where a reader looks for it.
2. As a Rust user outside this project, I want a TLS 1.3 listener with handshake, header-read and
   pace bounds without the OpAMP protocol, so that I can take `fleet-transport` alone.
3. As a Rust user outside this project, I want a jittered backoff and a bounded WebSocket connect
   without OpAMP, so that my own client gets the same bounds.
4. As the maintainer of the Client's Supervisor, I want its restart backoff to come from a crate
   about connections, so that a Managed Process's restarts name no protocol.
5. As the session that works the HTTP proxy plan, I want the `CONNECT` tunnel to have one crate
   before I write it, so that it lands once, beside the bounded opening it extends.
6. As a reviewer, I want a test to refuse a crate edge the record does not allow and a path into
   `opamp` from `fleet-transport`, so that the split stays as decided without my memory.
7. As the session that rebases a `feat/` branch, I want one map of old paths to new, so that the
   rebase is mechanical.

## Implementation decisions

- **Order.** Three tickets of the move before the HTTP proxy plan, as the human ordered on
  2026-12-07, and two after it.
  - 01, the tracer bullet: the crate with the loopback rule alone. It proves a new neutral crate,
    its place in the structural test, its per-feature lint, its neutrality, and the acceptance.
    The rule has callers at both ends, so the slice runs through the Server, the Client and
    `opamp`.
  - 02: the server side. The listener, the pace floors, the WebSocket configuration and the
    spread move, and every listener of both ends serves through the new path.
  - 03: the client side. The backoff, the reading of `Retry-After`, the bounded opening of a
    WebSocket and the bounds of `Silence` move, and the drivers, the Gateway's pool, the
    Supervisor and the downloads take them from the new crate.
  - 04: the stable API. A paced WebSocket upgrade, the protocol-neutral part of `opamp`'s
    WebSocket session, and a liveness helper that replaces the ping and end loop written twice, in
    `opamp`'s WebSocket driver and in the Gateway's upstream pool. `opamp` and the Gateway call
    them, and the items marked `#[doc(hidden)]` lose the mark or their public visibility. It is
    blocked by ticket 03 alone, and it is worked after the HTTP proxy plan, as the human ordered
    on 2026-12-07. It is a new interface, not a move, so its shape is settled with the human.
  - 05: the network helpers the products wrote again, as the human ordered on 2026-12-07: the
    read of a response body within a limit, written three times, and the reading of a response's
    `Retry-After`, taken out of a header map in three places, behind the feature `response`.
    Callers keep their wording. It is blocked by ticket 04. The human approved the record's wording
    for the feature and the two helpers on 2026-12-07.
- **The spread stands twice between tickets 02 and 03.** Ticket 02 moves the spread with the
  listener. The backoff still draws from `opamp`'s copy until ticket 03 moves it and deletes that
  copy. If the tickets land in one pull request, `main` never holds both.
- **Acceptance.** The human accepted both records on 2026-12-07. Their status lines flip in the
  first commit of ticket 01, as planned, and not before. Accepting
  [DEV-nine-crates-transport-apart](../../adr/DEV-nine-crates-transport-apart.md) supersedes
  [DEV-eight-crates-tls-pki-apart](../../adr/DEV-eight-crates-tls-pki-apart.md), and accepting
  [CLT-proxy-tunnel-in-fleet-transport](../../adr/CLT-proxy-tunnel-in-fleet-transport.md)
  supersedes [CLT-proxy-tunnels-by-connect](../../adr/CLT-proxy-tunnels-by-connect.md). The
  traceability check refuses a `Verifies:` marker that cites a superseded record. So the change
  that writes the four status flips also moves every citation of the old identifiers outside the
  ADR directory and the changelog to the new ones, measured on 2026-12-07:
  - 272 lines in 102 files for the crate record;
  - 28 lines in 7 files, all under `docs/plan/`, for the proxy record, which no code cites yet.

  Each new record keeps the clause numbers of the one it supersedes, so the map of the `normalize`
  skill's script is two lines, old identifier to new. On the human's instruction, that change is the
  first commit of ticket 01. The record names tests that ticket 01 extends, so the flip cannot land
  on `main` before them.
- **The links that the move breaks.** Two accepted ADRs link a file that moves away, and the
  documentation check fails on a broken link:
  - [SEC-tls13-bounded-input-capped-waits](../../adr/SEC-tls13-bounded-input-capped-waits.md):
    the listener module twice and the WebSocket configuration (ticket 02), and the backoff module
    (ticket 03);
  - [SEC-writes-held-to-pace-floor](../../adr/SEC-writes-held-to-pace-floor.md): the listener
    module and the pace module (ticket 02).

  The links to the WebSocket driver, the client connection and the endpoint module stay true, since
  those files stay. Nobody may rewrite an accepted ADR outside a normalization
  ([NUC-decisions-are-proposed-then-accepted §6](../../adr/NUC-decisions-are-proposed-then-accepted.md)).
  A normalization cannot repoint them: it starts only with no ticket under `docs/plan/`, and before
  the move the new paths do not exist. The human instructed on 2026-12-07 that tickets 02 and 03
  repoint the link targets of these six links, and nothing else. The commit that moves a file
  repoints its links, changes no text of the ADR, and names the human's instruction of 2026-12-07.
- **`fleet-transport`** has the features `response`, `client`, `server` and `post-quantum`, none on
  by default. A default build is the loopback rule and has no dependency. `post-quantum` turns on
  `fleet-tls`'s, so a listener serves its second, ML-DSA identity. The crate names no workspace
  crate but `fleet-tls`, and that one behind `server` alone until the proxy plan needs it behind
  `client`.
- **What stays in `opamp`:** the protobuf messages, the framing, the endpoint's body rules and path,
  the WebSocket upgrade until ticket 04 and the session loop around the handler, both transports'
  drivers, the connection description and the probe, what a refusal, its `Retry-After` and an
  `Unavailable` mean to a session, the heartbeat, the poll and the capabilities.
- **`opamp`'s features.** `server` names `fleet-transport` with its `server` feature and drops the
  listener's dependencies. `client` names `fleet-transport` with its `client` feature and keeps
  `fleet-tls`, whose client TLS the connection description holds. `post-quantum` forwards to both.
- **Manifests.** The crate sets `publish = true`, carries its own version below 1.0, a
  description, the workspace's licence, its `LICENSE` and `NOTICE`, a README and an `include`
  list, as `fleet-tls` and `fleet-pki` do. Nobody runs `cargo publish`; the maintainer decides the
  first.
- **The structural test** gives every module of the crate a role, lets a core module of the
  workspace name it as it names `opamp`, adds its edges, and adds it to the neutral crates, so a
  path into `opamp` from its shipped code fails.
- **The checks** take the new crate where they name crates: the per-feature lint and the
  post-quantum crate list of the Rust check, the Client platform check's feature list, the
  build-hardening check's crate roots, the changelog sensor's shipped paths, and each one's
  self-test where it has one. The release workflow's post-quantum list names no publishable crate
  and stays unchanged; each program's crate forwards `post-quantum`.
- **The architecture overview** describes nine crates and names every module with a role, since
  the structural test fails on one it does not name. Each ticket updates it for what it moved, and
  `opamp`'s README and the security hardening guide name the new paths.
- **The `feat/` branches** (`feat/glpi`, `feat/icinga2`, `feat/telegraf`, `feat/server-drafts`) take
  the map of [DEV-nine-crates-transport-apart §28](../../adr/DEV-nine-crates-transport-apart.md) and
  the identifier map of the acceptance at their next rebase.
- **The HTTP proxy plan waits for this one.** Its ticket 01 starts after this plan's ticket 03. Its
  tickets 01 and 02 name `fleet-transport` for the tunnel, the proxy decision and the bounded
  opening, `fleet-tls` for the HTTPS client builder, and `opamp` where the connection description
  changes.
- **Tickets 01 to 03 land in one pull request,** as the human decided on 2026-12-07. Each still
  ends green on its own. Tickets 04 and 05 land in pull requests of their own after the HTTP proxy
  plan.
- **The human's decisions of 2026-12-07,** after the first draft of the records:
  - the name stays `fleet-transport`;
  - one crate, and the record supersedes the eight-crate record;
  - tickets 01 to 03 stay a pure move, and the widened items carry `#[doc(hidden)]` until ticket
    04 lands the stable API;
  - tickets 02 and 03 repoint the six broken link targets;
  - ticket 05 moves the network helpers the products wrote again into `fleet-transport`.

## Testing decisions

- The existing suites are the contract. Each ticket ends with the whole workspace green, with the
  `post-quantum` feature and without, and with the fuzz workspace compiling.
- The listener's tests split by what they need: a test that serves a plain router moves to
  `fleet-transport`'s integration tests, and a test that drives a WebSocket through `opamp`'s
  endpoint stays in `opamp`'s. The names stay, so the record and the other ADRs find them by name.
- Ticket 04 tests the paced upgrade and the liveness helper in `fleet-transport` with a plain
  WebSocket server and client of the test. The WebSocket tests of the floors, the session cap and
  the drain that stay in `opamp` during the move keep passing unchanged, and may then move to
  `fleet-transport` under their names.
- The structural rules for the new crate sit in the structural test beside those of `fleet-tls` and
  `fleet-pki`, and copy their way of reading manifests and shipped code.
- `cargo publish --dry-run` of the four publishable crates together builds them from the packaged
  sources. Ticket 01 runs it and states the result in its hand-off.
- Ticket 01 measures the crate count of `opamp` with `server` before and after the split, and
  states the numbers in its hand-off. The record claims none.

## Out of scope

- Any change of behaviour, a renamed item beyond its new path, or a new public item beyond what a
  crate edge needs.
- Moving the client TLS and the HTTPS client builder from `fleet-tls` into `fleet-transport`, which
  the record rejects for good.
- The product flows that read or stream bodies of their own: the package download, the
  Gateway's cache, the floors and the revocation semantics, the OTLP export, PostgreSQL and S3.
- The `CONNECT` tunnel itself, which the HTTP proxy plan builds.
- Running `cargo publish`, a release routine for the crate, and registry metadata beyond the
  manifest.
- The normalization that restates the ADRs with stale paths.

## ADR impact

Binding: [DEV-nine-crates-transport-apart](../../adr/DEV-nine-crates-transport-apart.md) and
[CLT-proxy-tunnel-in-fleet-transport](../../adr/CLT-proxy-tunnel-in-fleet-transport.md) (the human
accepted both on 2026-12-07, their status lines flip in ticket 01, and they supersede
[DEV-eight-crates-tls-pki-apart](../../adr/DEV-eight-crates-tls-pki-apart.md) and
[CLT-proxy-tunnels-by-connect](../../adr/CLT-proxy-tunnels-by-connect.md)),
[DEV-ports-and-adapters](../../adr/DEV-ports-and-adapters.md),
[DEV-maintainer-decides-agents-implement](../../adr/DEV-maintainer-decides-agents-implement.md),
[DEV-local-checks-scope-affected-crates](../../adr/DEV-local-checks-scope-affected-crates.md),
[DEV-timed-waits-need-reasons](../../adr/DEV-timed-waits-need-reasons.md),
[SEC-tls13-bounded-input-capped-waits](../../adr/SEC-tls13-bounded-input-capped-waits.md),
[SEC-writes-held-to-pace-floor](../../adr/SEC-writes-held-to-pace-floor.md),
[SEC-suites-prefer-256-bit-keys](../../adr/SEC-suites-prefer-256-bit-keys.md),
[SEC-agent-plane-ml-dsa-chains](../../adr/SEC-agent-plane-ml-dsa-chains.md),
[SEC-admission-by-client-certificate](../../adr/SEC-admission-by-client-certificate.md),
[SEC-connection-settings-never-plaintext](../../adr/SEC-connection-settings-never-plaintext.md),
[API-silent-websocket-is-ended](../../adr/API-silent-websocket-is-ended.md),
[CLT-gateway-bounds-answered-downstreams](../../adr/CLT-gateway-bounds-answered-downstreams.md),
[CLT-agent-and-gateway-measures](../../adr/CLT-agent-and-gateway-measures.md),
[SRV-instance-opens-chosen-planes](../../adr/SRV-instance-opens-chosen-planes.md), and the `NUC-`
ADRs as the sensor lists them, [NUC-large-work-is-planned](../../adr/NUC-large-work-is-planned.md)
among them. No further ADR is needed.

**The binding sensor after the move.** The sensor matches the paths an ADR's *Applies to* names.
The moved files sit under the new crate's directory, which only the new record names. So a session
on them gets the new record from the sensor and loses the ADRs of the old paths. The new record
answers it in [DEV-nine-crates-transport-apart §28](../../adr/DEV-nine-crates-transport-apart.md):
an ADR that names an old path governs the new one, and a session on a new path reads the ADRs of
the old one. Each ticket's *Read first* names the old paths for the sensor as well as the new ones.
The next normalization ends the gap.

**For the next normalization:** these accepted ADRs name a moved path or item. None is edited
here.

- *Applies to* stale:
  - [SEC-tls13-bounded-input-capped-waits](../../adr/SEC-tls13-bounded-input-capped-waits.md): the
    plaintext rule in the client connection, the reconnect delays in the backoff module and the
    WebSocket driver, and how every listener binds and serves in `opamp`'s server directory;
  - [SEC-writes-held-to-pace-floor](../../adr/SEC-writes-held-to-pace-floor.md): the listener's
    settings in `opamp`'s server directory;
  - [CLT-gateway-bounds-answered-downstreams](../../adr/CLT-gateway-bounds-answered-downstreams.md),
    [SEC-suites-prefer-256-bit-keys](../../adr/SEC-suites-prefer-256-bit-keys.md) and
    [SEC-agent-plane-ml-dsa-chains](../../adr/SEC-agent-plane-ml-dsa-chains.md): the listener
    module of `opamp`;
  - [CLT-agent-and-gateway-measures](../../adr/CLT-agent-and-gateway-measures.md): the backoff
    module and the WebSocket driver of `opamp`;
  - [API-silent-websocket-is-ended](../../adr/API-silent-websocket-is-ended.md): the opening of a
    WebSocket, which its *Applies to* reaches through the driver's module.
- Clauses and *Enforcement* stale, links included:
  - [SEC-tls13-bounded-input-capped-waits](../../adr/SEC-tls13-bounded-input-capped-waits.md) and
    [SEC-writes-held-to-pace-floor](../../adr/SEC-writes-held-to-pace-floor.md): the links of
    *The links that the move breaks*, and the tests that move with the listener;
  - [API-silent-websocket-is-ended](../../adr/API-silent-websocket-is-ended.md): `ws::Silence` by
    its `opamp` path, and the tests of the bounded opening;
  - [SEC-connection-settings-never-plaintext](../../adr/SEC-connection-settings-never-plaintext.md):
    `check_url` in `opamp`'s endpoint module;
  - [DEV-timed-waits-need-reasons](../../adr/DEV-timed-waits-need-reasons.md): its *Context* names
    a test of `opamp`'s listener module.
