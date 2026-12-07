# Spec: The Client and the Gateway reach their Server through an HTTP proxy

## Problem

A host whose network has no route out but an HTTP proxy cannot be managed. Its Client cannot open
its WebSocket to the Server, since the WebSocket never uses a proxy. On `https://` it may get
through by accident, when the service's environment happens to name `HTTPS_PROXY`, and then its
downloads and its own telemetry follow that variable too. Nothing in `supervisor.toml` says which
it is, so two hosts with the same file behave differently. A Gateway placed in such a network
cannot reach its upstream either. Worse, a proxy variable in the environment also catches a
plaintext loopback endpoint and sends it off the host in plaintext.

## Solution

The operator names the proxy in `supervisor.toml`, in a `[proxy]` section with its URL, a no-proxy
list, and, for a proxy on the loopback, a Basic username and a password file. From then on every
connection the Client or the Gateway opens to a host off the loopback goes through that proxy as a
`CONNECT` tunnel: OpAMP on both transports, enrolment, downloads from the Server and from mirrors,
the floors, the Gateway's fetches, and the Client's own telemetry. TLS 1.3, the client certificate
and the ML-DSA anchor rule hold inside the tunnel exactly as on a direct connection. No proxy comes
from the environment, the platform or the Server. The installers take the proxy, so a host behind
one enrols in one step. The decision and its reasons are
[CLT-proxy-tunnels-by-connect](../../adr/CLT-proxy-tunnels-by-connect.md).

## Existing behaviour

- **What changes:**
  - the WebSocket transport, which today resolves the endpoint and connects itself;
  - the one HTTPS client builder, which today leaves `reqwest`'s proxy default on and so reads the
    proxy variables of the environment;
  - `supervisor.toml`, which gains `[proxy]`;
  - `service install`, `service config`, the `.msi` and both install scripts, which gain the proxy
    options;
  - the manual, `CONFORMANCE.md` and the changelog.
- **What must stay:**
  - every connection of a Client without `[proxy]` keeps its path, its bounds and its errors;
  - TLS 1.3, mutual TLS, the trust of `[tls] ca_file`, the ML-DSA anchor rule, the loopback rule
    for plaintext, the bounds of an opening WebSocket, and the refusal of an offered `proxy`.
  - The tests that pin these are the transport tests of the `opamp` client (the WebSocket, the
    probe, the plaintext rule, the silence bounds), the Client's end-to-end tests over both
    transports, the connection-settings and telemetry offer tests, and the Gateway's end-to-end
    tests. They pass unchanged; a test that has to change is a sign that a slice broke a host in
    the field.
- **The one behaviour change on purpose:** a Client without `[proxy]` stops honouring
  `HTTPS_PROXY`, `HTTP_PROXY`, `ALL_PROXY` and `NO_PROXY`. A host that reaches its Server, a
  mirror or its telemetry receiver over `https://` only through such a variable loses that path on
  upgrade. The changelog names it under *Changed* with what to do: write the proxy into
  `[proxy]` before the upgrade, which an older Client refuses as an unknown section, so the
  operator writes it in the same step as the upgrade, or reinstalls with the new options.
- **Migration:** none for stored state. `connection-settings.pb` is untouched.
- **Between the tickets:** `[proxy]` is parsed from ticket 01 on but documented only once ticket
  02 has merged, so a release between them ships a key no operator is told about.

## Goals served

- G-1, G-10, G-11 — a host behind a proxy gets its configuration, its packages and its own update.
- G-15 — a Gateway behind a proxy reaches its upstream and carries its downstream Clients.
- G-17 — every connection through the proxy stays TLS 1.3 with the client certificate.
- Q-1 — nothing plaintext leaves the loopback for a proxy; the hole of the environment's
  `HTTP_PROXY` on a loopback endpoint closes.
- Q-2 — the `CONNECT` exchange is bounded in size and in time.

## User stories

1. As an operator of a network whose only egress is an HTTP proxy, I want to name the proxy in
   `supervisor.toml`, so that the Client reaches its Server over `wss://`.
2. As that operator, I want the same proxy used for `https://`, downloads, mirrors, the floors and
   own telemetry, so that one setting serves the whole host.
3. As that operator, I want to list hosts and networks the Client reaches directly, so that a
   Gateway or a receiver on the local network is not sent through the proxy.
4. As that operator, I want a loopback endpoint never to go through the proxy, so that a local
   Server or relay works without an entry.
5. As an operator with a relay on the host's loopback that demands Basic, I want to give a
   username and a password file, so that the password never stands in `supervisor.toml`.
6. As an operator, I want the Client to ignore the proxy variables of its environment, so that
   what `supervisor.toml` says is what the host does.
7. As an operator, I want a Server never able to set or change the proxy, so that a compromised
   Server cannot route the fleet through a host of its choosing.
8. As an operator, I want a proxy that refuses, demands credentials or intercepts TLS to fail the
   connection with a message that says so, so that I can tell it from a Server that is down.
9. As an operator rolling out with the `.msi` or an install script, I want to pass the proxy on
   the command line, so that the script fetches the release through it and the host enrols in one
   step.
10. As an operator of an installed host, I want `service config` to ask for the proxy, so that I
    can add or change it without editing the file by hand.
11. As an operator running a Gateway behind a proxy, I want its upstream pool and its fetches to
    go through the proxy, so that the Clients behind it are managed.
12. As an operator upgrading a host that used `HTTPS_PROXY`, I want the changelog to tell me what
    to write, so that the host does not drop off the fleet.

## Implementation decisions

- **Order.** This plan starts after the plan `crate-split-transport`, as the human ordered on
  2026-12-07, so the tunnel lands in `fleet-transport` directly
  ([DEV-nine-crates-transport-apart §29](../../adr/DEV-nine-crates-transport-apart.md)).
- One proxy description belongs to `opamp`'s connection description and to the HTTPS clients the
  Client builds. One function in `fleet-transport` decides per URL; the WebSocket opening and
  `reqwest` call it, the latter through a custom proxy. The no-proxy grammar and the loopback rule
  live there, so both transports agree by construction.
- The WebSocket opens TCP to the proxy, runs its own small `CONNECT` exchange and hands the same
  TCP stream to the TLS and upgrade it uses today. The public socket type stays. The exchange
  adds no dependency to `fleet-transport`'s `client` feature.
- Without `[proxy]`, every HTTPS client is built with `reqwest`'s proxies switched off. With it,
  every HTTPS client is built with the custom proxy, which switches off the environment too.
- The URL grammar, the no-proxy grammar and every refusal are those of the record, clauses 1, 4
  and 7. The Client parses them at start and fails the start, naming the key or the entry.
- The Basic password is read at start into the Client's locked buffer under a new secret kind.
  The `Proxy-Authorization` value is built once, by the Client, and handed to `opamp` in a wiped
  buffer. The redaction of the reported configuration keeps covering `password`.
- The Q-1 rule of clause 7 stands: credentials go only to a loopback proxy (the human,
  2026-12-06). A remote proxy that demands authentication is reached through a relay on the
  loopback, such as Cntlm or Px; the manual says so.
- `install.sh` and `install.ps1` fetch the release through the proxy they are given, with a Basic
  credential only to a loopback proxy.
- `service install` copies the password file into the data root, readable by the Client's account
  alone, and writes `password_file` naming the copy. The `.msi` passes its four properties as it
  passes `BOOTSTRAPPASSWORDFILE`, never the password itself.
- `CONFORMANCE.md` states the new reason for refusing an offered `proxy`.

## Testing decisions

- A recording `CONNECT` proxy, written once as test support, sits between the test client and a
  test listener. It records each `CONNECT` target and can answer 200, 407, another status, an
  oversized head, bytes past the head, or nothing.
- The tunnel and the proxy decision are tested where the bounded opening is tested, in
  `fleet-transport`'s client module. The `opamp` client is tested at the seam its transport tests
  use today: the WebSocket tests in its client module and the client-connection integration
  tests.
- The proxy variables are tested in an integration test binary of their own, which sets them
  before it builds a client, since the environment is shared by the whole process.
- The Client's configuration is tested where `supervisor.toml` refusals are tested today.
- The end-to-end paths copy the Client's existing end-to-end tests over both transports, the
  package download test, the telemetry offer test and the Gateway's end-to-end tests, with the
  proxy in between.
- The installers copy the `.msi` command test and the tests of `service install` and the
  questionnaire.

## Out of scope

- NTLM, Kerberos, and Basic to a proxy off the loopback while Q-1 stands.
- A proxy reached over TLS, SOCKS, PAC and WPAD.
- More than one proxy, or one per destination.
- The Server's and `opamp-fleetctl`'s connections, and what a Managed Process opens itself.
- Reloading `[proxy]` without a restart.

## ADR impact

Binding: [CLT-proxy-tunnels-by-connect](../../adr/CLT-proxy-tunnels-by-connect.md) (proposed; it
must be accepted before ticket 01 starts),
[SEC-tls13-bounded-input-capped-waits](../../adr/SEC-tls13-bounded-input-capped-waits.md),
[SEC-connection-settings-never-plaintext](../../adr/SEC-connection-settings-never-plaintext.md),
[SEC-agent-plane-ml-dsa-chains](../../adr/SEC-agent-plane-ml-dsa-chains.md),
[SEC-secrets-wiped-client-copies-locked](../../adr/SEC-secrets-wiped-client-copies-locked.md),
[API-silent-websocket-is-ended](../../adr/API-silent-websocket-is-ended.md),
[CLT-agent-and-gateway-measures](../../adr/CLT-agent-and-gateway-measures.md),
[CLT-modes-and-gateway](../../adr/CLT-modes-and-gateway.md),
[CLT-msi-enrols-in-one-step](../../adr/CLT-msi-enrols-in-one-step.md),
[CLT-install-script-and-winget](../../adr/CLT-install-script-and-winget.md),
[CLT-installed-service-capped-log](../../adr/CLT-installed-service-capped-log.md),
[PKG-signed-packages-and-delivery](../../adr/PKG-signed-packages-and-delivery.md),
[SRV-configuration-toml-and-environment](../../adr/SRV-configuration-toml-and-environment.md),
[DEV-eight-crates-tls-pki-apart](../../adr/DEV-eight-crates-tls-pki-apart.md),
[DEV-timed-waits-need-reasons](../../adr/DEV-timed-waits-need-reasons.md),
[DEV-maintainer-decides-agents-implement](../../adr/DEV-maintainer-decides-agents-implement.md), and
the `NUC-` ADRs as the sensor lists them. The record touches the reasons of
SEC-connection-settings-never-plaintext §8 and CLT-agent-and-gateway-measures §39 and the list of
DEV-eight-crates-tls-pki-apart §8 without contradicting them; the next normalization folds the
new reason and the new field into them. No further ADR is needed.
