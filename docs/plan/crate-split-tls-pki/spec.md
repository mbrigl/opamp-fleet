# Spec: TLS and certificates in crates of their own, `fleet-tls` and `fleet-pki`

## Problem

The maintainer, and any Rust user who wants a piece of this workspace, finds the TLS and the
certificate code in crates whose purpose they are not.

- The TLS of every end sits in the OpAMP crate, though the OpAMP specification defines none of it.
  The one HTTPS client builder every download, fetch and telemetry export uses sits there too.
- The operator tool depends on the OpAMP crate only for that TLS, so it links the protocol stack.
- The certificate code sits in the internal shared crate, though apart from the URI that names a
  host it knows nothing of this product. The Client links its issuing code and never issues.
- The ML-DSA-65 key code stands twice, once in each crate, because neither may call the other.
- The `CONNECT` tunnel of the HTTP proxy plan is next, and it would land in the OpAMP crate.

## Solution

The workspace holds eight crates, as
[DEV-eight-crates-tls-pki-apart](../../adr/DEV-eight-crates-tls-pki-apart.md) decides.
`fleet-pki` holds keys, certificate requests and certificates, with issuing behind the feature
`issue` that the Client does not turn on. `fleet-tls` holds the TLS of every end and builds every
HTTPS client, on `fleet-pki`'s ML-DSA-65 key. `opamp` keeps the protocol and the binding the OpAMP
specification defines, and builds its TLS with `fleet-tls`. The operator tool drops `opamp`. No
behaviour changes: a host, an operator and the Server see nothing of the split.

## Existing behaviour

- **What changes:** where the TLS and the certificate code live, the paths callers name them by,
  the dependencies and features of `opamp`, `fleet-core` and the operator tool, the workspace's
  member list, the crate lists of the checks, and the fuzz workspace's dependencies. The release
  workflow's post-quantum list names `fleet-core` and the crates of the shipped programs, no
  publishable crate, and it stays unchanged: each program's crate forwards `post-quantum` to
  `fleet-pki` and `fleet-tls`.
- **What must stay, unchanged:** every behaviour of the moved code. The TLS 1.3 floor, the order
  of the suites, the hybrid group, the ML-DSA-65 verification, key provider and anchor rule, the
  properties of every HTTPS client, the reading and verifying of certificates and requests, the
  proofs, and the issuing by the Server and the operator tool.
- **Which tests pin it:** the unit tests of the TLS module and of the client connection, the
  client-connection, listener and endpoint integration tests of `opamp`, the unit tests of the
  certificate modules of `fleet-core`, the Server's CA, mutual-TLS and enrolment tests, the
  Client's enrolment, Gateway and download end-to-end tests, the operator tool's `pki` tests, and
  the fuzz targets that read ML-DSA-65 keys, certificates and requests. Each ticket ends with all
  of them green.
- **A pure move.** No ticket changes an existing assertion. These mechanical changes are allowed,
  and each ticket lists in its hand-off the ones it made:
  - `use` paths and the paths in doc comments, as the map of
    [DEV-eight-crates-tls-pki-apart §28](../../adr/DEV-eight-crates-tls-pki-apart.md) has them;
  - the `Verifies:` markers and the citations of the superseded record, moved to the new
    identifier with every clause number kept;
  - a test module moving with its code, keeping its test names and markers;
  - a test that needs both a neutral crate and `fleet-core`, such as the one that reads a
    certificate's host, issuer and serial or the one that checks an ML-DSA-65 renewal proof,
    moving to `fleet-core`'s tests with its name and assertions unchanged, because a neutral crate
    must not depend on `fleet-core`;
  - an item widened from crate-visible to public because it now crosses a crate, such as the
    issuer reading the listener uses and the strict anchor verifier the client connection uses;
  - the error text of the ML-DSA-65 key loading, only if a test asserts none of it. If a test
    asserts it, the ticket stops instead.
- **Callers move in the same ticket as the code.** No crate keeps a module that re-exports a
  moved one, so no item has two paths in use.

## Goals served

- Q-3 — the Client's supply chain loses the CA code it never runs, and the TLS 1.3 floor stays in
  one crate that every end builds its TLS with.
- No `G-n`. The specification asks for neither logical separation nor publishability. The human
  decided on 2026-12-07 that the workspace serves both, and the record carries the reasons.
- The split brings no build time that anyone measured, and no ticket claims one.

## User stories

1. As the maintainer, I want the TLS and the certificate code in crates named after them, so that a
   change to either lands where a reader looks for it.
2. As a Rust user outside this project, I want a TLS 1.3 provider with ML-DSA-65 and the hybrid
   group without the OpAMP protocol, so that I can take `fleet-tls` alone.
3. As a Rust user outside this project, I want certificate reading and ML-DSA-65 requests without
   any product's naming rules, so that I can take `fleet-pki` alone.
4. As an operator who runs the Client, I want the Client binary to carry no CA code, so that what
   runs on every host is only what a host needs.
5. As the maintainer of the operator tool, I want it to build its HTTPS clients without linking
   OpAMP, so that its supply chain holds only what it uses.
6. As the session that works the HTTP proxy plan, I want the `CONNECT` tunnel to have its crate
   before I write it, so that it lands once, beside the HTTPS clients it serves.
7. As a reviewer, I want a test to refuse a crate edge the record does not allow and a check to
   refuse the Client linking `issue`, so that the split stays as decided without my memory.
8. As the session that rebases a `feat/` branch, I want one map of old paths to new, so that the
   rebase is mechanical.

## Implementation decisions

- **Order.** `fleet-pki` first, as the tracer bullet: it proves a new crate, its place in the
  structural test, its feature gate and its link check. `fleet-tls` second, since its ML-DSA-65 key
  provider is built on `fleet-pki`'s key.
- **Acceptance.** Both tickets wait for the human to accept the record. Accepting it supersedes
  [DEV-six-crates-tokio-axum-socket2](../../adr/DEV-six-crates-tokio-axum-socket2.md), and the
  traceability check refuses a `Verifies:` marker that cites a superseded record. So the change
  that writes the two status flips also moves every citation of the old identifier outside the
  ADR directory and the changelog to the new one: 204 lines in 88 files, measured on 2026-12-07.
  The clause numbers are the same in both records, so the map of the `normalize` skill's script
  is one line, old identifier to new. On the human's instruction, that change is the first commit
  of ticket 01. The record names two tests that ticket 01 writes, so the flip cannot land on
  `main` before them.
- **The links that the move breaks: the human's instruction.** Five accepted ADRs link a file
  that moves, and the documentation check fails on a broken link:
  - [SEC-admission-by-client-certificate](../../adr/SEC-admission-by-client-certificate.md), the
    root of the certificate module (ticket 01);
  - its reading module (ticket 01), in
    [SEC-bootstrap-certificates-and-enrolment](../../adr/SEC-bootstrap-certificates-and-enrolment.md)
    and [CLT-modes-and-gateway](../../adr/CLT-modes-and-gateway.md);
  - [SEC-connection-settings-never-plaintext](../../adr/SEC-connection-settings-never-plaintext.md)
    and
    [SEC-tls13-bounded-input-capped-waits](../../adr/SEC-tls13-bounded-input-capped-waits.md),
    the TLS module (ticket 02).

  Nobody may rewrite an accepted ADR outside a normalization
  ([NUC-decisions-are-proposed-then-accepted §6](../../adr/NUC-decisions-are-proposed-then-accepted.md)).
  A normalization cannot repoint them: it starts only with no ticket under `docs/plan/`, and before
  the move the new paths do not exist. The human instructed on 2026-12-07 that tickets 01 and 02
  repoint the link targets of these five links, and nothing else. The commit that moves the file
  repoints its links, changes no text of the ADR, and says that the human instructed it on
  2026-12-07. No other line of an accepted ADR changes.
- **`fleet-pki`** takes the certificate module of `fleet-core` whole, and the strict decode of a
  request and the reading of a requested URI from its request module. The proofs, their URIs and
  the choice between them stay in `fleet-core`. The URI that names a host, and its reading from a
  certificate, move into `fleet-core`'s host module, the reading as an adapter beside the core
  rule, as the ending rule and its reading stand. Issuing, classical and ML-DSA-65, is behind
  `issue`. The Server, the operator tool, the fuzz workspace and the Client's tests turn it on.
- **`fleet-tls`** takes the TLS module of `opamp` with its two post-quantum modules, and the
  client TLS, the timeouts and the HTTPS client builder from `opamp`'s client connection. The
  `Connection` description, the scheme, the headers, the run, the probe and the single WebSocket
  stay in `opamp`. `fleet-tls` has the features `client` and `post-quantum`, and names `fleet-pki`
  only behind `post-quantum`, so a classical `opamp` links no certificate code.
- **The duplicate goes.** `fleet-tls`'s ML-DSA-65 key provider loads and signs with `fleet-pki`'s
  key and its system-random adapter. Its own copy of both goes, and the backlog entry that records
  the duplicate is deleted in the same commit
  ([NUC-large-work-is-planned §8](../../adr/NUC-large-work-is-planned.md)). That entry was the
  human's to triage; the human's decision of 2026-12-07 to split the crates is the triage. The
  two verifications of an ML-DSA-65 signature stay as they are; they are a follow-up.
- **The human's decisions of 2026-12-07**, after the first draft of the record:
  - `opamp` depends on `fleet-tls` directly. The abstraction of the TLS stays a rejected
    alternative in the record, open to a later ADR if a registry user asks for it.
  - `fleet-tls` has the feature `client`, which holds `ClientTls`, the timeouts and the HTTPS
    client builder, so `opamp`'s `server` feature links no `reqwest`.
  - The operator tool depends on no `opamp`.
  - The host URI, the reading of a host from a certificate and the proofs stay in `fleet-core`;
    the strict decode of a request and the reading of a requested URI move to `fleet-pki`.
  - A test that needs both halves moves to `fleet-core`'s tests with its name and assertions
    unchanged.
- **The operator tool** drops `opamp` and builds its HTTPS clients with `fleet-tls` (ticket 02).
- **Manifests.** The two crates set `publish = true`, carry their own version below 1.0, a
  description, the workspace's licence and a README. Nobody runs `cargo publish`; the maintainer
  decides the first.
- **The structural test** gives every module of the two crates a role, lets a core module of the
  workspace name them as it names `opamp`, and gains the two tests the record names: the crate
  edges and the neutrality of the two crates. Ticket 01 writes both tests and the rules for
  `fleet-pki`; ticket 02 adds the rules for `fleet-tls`.
- **The checks** take the new crates where they name crates: the post-quantum crate list and the
  per-feature lint of the Rust check, its two new link checks, the Client platform check's
  feature list, the build-hardening check's crate roots, the changelog sensor's shipped paths, and
  each one's self-test where it has one. The release workflow's post-quantum list names no
  publishable crate and stays unchanged, as the human decided on 2026-12-07.
- **The architecture overview** describes eight crates and names every module with a role, since
  the structural test fails on one it does not name. Each ticket updates it for what it moved.
- **The `feat/` branches** (`feat/glpi`, `feat/icinga2`, `feat/telegraf`, `feat/server-drafts`)
  take the map of [DEV-eight-crates-tls-pki-apart §28](../../adr/DEV-eight-crates-tls-pki-apart.md)
  and the identifier map of the acceptance at their next rebase.
- **The HTTP proxy plan waits for this one.** The human set the order: its ticket 01 starts after
  this plan's ticket 02. Its tickets 01 and 02 name the `fleet-tls` path where they named the
  client connection of `opamp` for the TLS and the HTTPS clients, and keep the `opamp` path where
  the `Connection` description changes.
- **The plan `fast-local-checks`,** written on its own branch, scopes the checks by the crates a
  change affects. Whichever lands second must know the two new crates and their edges.
- **The tickets may land in one pull request,** as the human prefers few. Each still ends green on
  its own.

## Testing decisions

- The existing suites are the contract. Each ticket ends with the whole workspace green, with the
  `post-quantum` feature and without, and with the fuzz workspace compiling.
- The new structural tests sit in the structural test that already decides the module roles, and
  copy its way of reading manifests and shipped code. Each gets a case that shows it fails, as the
  rules beside it have.
- The link checks sit in the Rust check, beside the one that holds `ml-dsa` out of the default
  build, and read `cargo tree` for one package at a time, since a workspace build unifies features.
- Ticket 01 measures again the crate counts the record states, and states the numbers in its
  hand-off.

## Out of scope

- Any change of behaviour, a renamed item beyond its new path, or a new public item beyond what a
  crate edge needs.
- Running `cargo publish`, a release routine for the crates, and their registry metadata beyond
  the manifest.
- An abstraction of the TLS in `opamp`.
- Merging the two ML-DSA-65 verifications.
- Moving the Client's CSR flow or the Server's CA use cases out of their ends.
- The `CONNECT` tunnel itself, which the HTTP proxy plan builds.
- The normalization that restates the ADRs with stale paths.

## ADR impact

Binding: [DEV-eight-crates-tls-pki-apart](../../adr/DEV-eight-crates-tls-pki-apart.md) (proposed;
the human accepts it before ticket 01 starts, and it supersedes
[DEV-six-crates-tokio-axum-socket2](../../adr/DEV-six-crates-tokio-axum-socket2.md)),
[DEV-ports-and-adapters](../../adr/DEV-ports-and-adapters.md),
[DEV-maintainer-decides-agents-implement](../../adr/DEV-maintainer-decides-agents-implement.md),
[SEC-tls13-bounded-input-capped-waits](../../adr/SEC-tls13-bounded-input-capped-waits.md),
[SEC-suites-prefer-256-bit-keys](../../adr/SEC-suites-prefer-256-bit-keys.md),
[SEC-key-exchange-hybrid-ml-kem](../../adr/SEC-key-exchange-hybrid-ml-kem.md),
[SEC-agent-plane-ml-dsa-chains](../../adr/SEC-agent-plane-ml-dsa-chains.md),
[SEC-secrets-wiped-client-copies-locked](../../adr/SEC-secrets-wiped-client-copies-locked.md),
[SEC-admission-by-client-certificate](../../adr/SEC-admission-by-client-certificate.md),
[SEC-bootstrap-certificates-and-enrolment](../../adr/SEC-bootstrap-certificates-and-enrolment.md),
[CLT-modes-and-gateway](../../adr/CLT-modes-and-gateway.md),
[CLT-agent-and-gateway-measures](../../adr/CLT-agent-and-gateway-measures.md),
[CLT-proxy-tunnels-by-connect](../../adr/CLT-proxy-tunnels-by-connect.md),
[OPS-operator-program-fleetctl](../../adr/OPS-operator-program-fleetctl.md),
[PKG-signatures-hybrid-ml-dsa](../../adr/PKG-signatures-hybrid-ml-dsa.md),
[DEV-timed-waits-need-reasons](../../adr/DEV-timed-waits-need-reasons.md), and the `NUC-` ADRs as
the sensor lists them, [NUC-large-work-is-planned](../../adr/NUC-large-work-is-planned.md) among
them. No further ADR is needed.

**The binding sensor after the move.** The sensor matches the paths an ADR's *Applies to* names in
backticks, a path naming everything under it. The moved files sit under the two new crate
directories, which only the new record names. So a session on them gets the new record from the
sensor and loses the ADRs of the old paths. The new record answers it in
[DEV-eight-crates-tls-pki-apart §28](../../adr/DEV-eight-crates-tls-pki-apart.md): an ADR that names
an old path governs the new one, and a session on a new path reads the ADRs of the old one. Each
ticket's *Read first* names the old paths for the sensor as well as the new ones. The next
normalization ends the gap.

**For the next normalization:** these accepted ADRs name a moved path or item. None is edited
here.

- *Applies to* stale:
  - [SEC-agent-plane-ml-dsa-chains](../../adr/SEC-agent-plane-ml-dsa-chains.md): the TLS module
    of `opamp` and its directory, the trust of the client connection, the `ml-dsa` dependency of
    `opamp`, and the certificate module of `fleet-core` with its directory;
  - [SEC-key-exchange-hybrid-ml-kem](../../adr/SEC-key-exchange-hybrid-ml-kem.md): the provider's
    groups in the TLS module of `opamp` and its directory, and the `post-quantum` feature of
    `opamp`, which now only forwards;
  - [SEC-suites-prefer-256-bit-keys](../../adr/SEC-suites-prefer-256-bit-keys.md): the provider
    in the TLS module of `opamp`;
  - [SEC-tls13-bounded-input-capped-waits](../../adr/SEC-tls13-bounded-input-capped-waits.md):
    TLS in the TLS module of `opamp`;
  - [CLT-proxy-tunnels-by-connect](../../adr/CLT-proxy-tunnels-by-connect.md): the HTTPS clients in
    the client connection of `opamp`, which now sit in `fleet-tls`;
  - [SEC-secrets-wiped-client-copies-locked](../../adr/SEC-secrets-wiped-client-copies-locked.md):
    the manifests that carry `zeroize` lack the two new crates, the key `Identity` carries is now
    `fleet-tls`'s, and the ML-DSA-65 key wiped on drop is now `fleet-pki`'s;
  - [OPS-operator-program-fleetctl](../../adr/OPS-operator-program-fleetctl.md): it matches the
    certificate module only through the directory of `fleet-core`, and its clauses read a
    certificate's PEM through `opamp`'s TLS module.
- Clauses and *Enforcement* stale, links included:
  - [SEC-admission-by-client-certificate](../../adr/SEC-admission-by-client-certificate.md),
    [SEC-bootstrap-certificates-and-enrolment](../../adr/SEC-bootstrap-certificates-and-enrolment.md)
    and [CLT-modes-and-gateway](../../adr/CLT-modes-and-gateway.md): the link to the certificate
    module and the test the host reading moved with;
  - [SEC-connection-settings-never-plaintext](../../adr/SEC-connection-settings-never-plaintext.md)
    and
    [SEC-tls13-bounded-input-capped-waits](../../adr/SEC-tls13-bounded-input-capped-waits.md): the
    link to the TLS module;
  - [SEC-agent-plane-ml-dsa-chains](../../adr/SEC-agent-plane-ml-dsa-chains.md),
    [SEC-key-exchange-hybrid-ml-kem](../../adr/SEC-key-exchange-hybrid-ml-kem.md) and
    [SEC-suites-prefer-256-bit-keys](../../adr/SEC-suites-prefer-256-bit-keys.md): the provider
    named by its `opamp` path in the Decision and the Enforcement;
  - [SRV-state-stores-contract-pair](../../adr/SRV-state-stores-contract-pair.md): the provider by
    its `opamp` path;
  - [CLT-proxy-tunnels-by-connect](../../adr/CLT-proxy-tunnels-by-connect.md): the HTTPS client
    builder by its `opamp` path, in its Context and Enforcement.
- Beside the record: the security hardening guide and `opamp`'s README name the provider by its
  `opamp` path. Ticket 02 updates both, since neither is an ADR.
