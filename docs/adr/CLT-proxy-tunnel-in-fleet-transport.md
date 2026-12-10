# CLT-proxy-tunnel-in-fleet-transport: The Client reaches off the loopback through the one HTTP proxy `supervisor.toml` names, by `CONNECT` alone, decided once in `fleet-transport`

- **Status:** 🟢 accepted
- **Date:** 2026-12-07
- **Deciders:** Markus Brigl
- **Applies to:** every outbound connection of the Client and the Gateway: the proxy decision, the `CONNECT` exchange and the `Proxy-Authorization` value in `crates/fleet-transport/src/client/`, the proxy in the description of a connection in `crates/opamp/src/client/connection.rs` and the WebSocket driver in `crates/opamp/src/client/ws.rs` that hands it on, the HTTPS client builder in `crates/fleet-tls/src/client.rs`, the `[proxy]` section of `supervisor.toml` in `crates/fleet-agent/src/config/mod.rs`, the proxy options of `service install` and `service config` in `crates/fleet-agent/src/cli.rs` and `crates/fleet-agent/src/config/init.rs`, the `.msi` in `packaging/windows/`, the install scripts in `packaging/install/`, the refusal of an offered `proxy` in `docs/CONFORMANCE.md`, and every document that tells an operator how a Client reaches its Server through a proxy
- **Supersedes:** [CLT-proxy-tunnels-by-connect](CLT-proxy-tunnels-by-connect.md)

## Context

**Why this record restates
[CLT-proxy-tunnels-by-connect](CLT-proxy-tunnels-by-connect.md).** That record places the one
proxy decision and the `CONNECT` exchange in `opamp::client` (its clause 9).
[DEV-eight-crates-tls-pki-apart §25](DEV-eight-crates-tls-pki-apart.md) placed the tunnel in
`fleet-tls` instead. On 2026-12-07 the human decided that the protocol-neutral transport layer
leaves `opamp` for `fleet-transport`, and that the proxy lands there
([DEV-nine-crates-transport-apart §29](DEV-nine-crates-transport-apart.md)). No code of the proxy
exists yet, so the path map of
[DEV-nine-crates-transport-apart §28](DEV-nine-crates-transport-apart.md), which maps code that
moved, cannot carry it. An accepted clause changes only by supersession. This record restates
every clause of the old one under the same number. Clause 7 and clause 9 change, where they name
the crate that holds the `Proxy-Authorization` value and the decision. Nothing else changes.

The Context of the old record follows unchanged, except where it names this record's relation to
the others.

Many networks that hold the hosts of a fleet have no route to the outside but an HTTP proxy. A
Client on such a host cannot reach its Server, a Gateway cannot reach its upstream, and neither can
fetch a package or send its own telemetry. The specification asks for the fleet to be managed
(G-1, G-10, G-11, G-15) over connections that are TLS 1.3 with a client certificate (G-17), with
nothing sent unencrypted beyond the loopback (Q-1), and with every wait a peer can grow capped
(Q-2).

**What the code does today.** Verified against the tree at `1538bf39b` and the sources of the
locked crates:

- Every HTTPS client of the Client starts from one builder, `https_builder` in
  `crates/opamp/src/client/connection.rs`. It calls neither `proxy()` nor `no_proxy()`.
- `reqwest` 0.13.5 starts a builder with `auto_sys_proxy` on. Its `build()` then adds a matcher
  from `hyper_util::client::proxy::matcher::Matcher::from_system`. That matcher reads `ALL_PROXY`,
  `HTTPS_PROXY`, `HTTP_PROXY` and `NO_PROXY`, each in either case; `HTTP_PROXY` is skipped when
  `REQUEST_METHOD` is set. The platform's settings (the Windows registry, macOS System
  Configuration) are read only with `hyper-util`'s `client-proxy-system`, which `reqwest`'s
  `system-proxy` feature turns on. The workspace builds `reqwest` without default features and
  without it, and no dependency turns it on.
- So the HTTPS paths honour the proxy variables of the process's environment today: OpAMP over
  `https://`, the probe of an offered `https://` endpoint, package downloads, third-party mirrors,
  the floors, and the Gateway's package cache, revocation list and floor fetches. Own telemetry
  does too: the OTLP exporters send through a client from the same builder.
- The WebSocket never does. `tokio-tungstenite` 0.30 and `tungstenite` 0.30 read no proxy
  setting. `crates/opamp/src/client/ws.rs` resolves the endpoint's name and opens the TCP
  connection itself (`open`, `open_each`, `connect_from`). OpAMP over `wss://`, the default
  transport, and the Gateway's upstream pool therefore never reach a host that only a proxy can
  reach.
- An `HTTP_PROXY` in the environment also catches a plaintext `http://` endpoint on the loopback,
  since nothing exempts the loopback. `reqwest` then sends the request in absolute form to the
  proxy, in plaintext, wherever the proxy is. That breaks Q-1 today on any host whose service
  environment names such a proxy.
- [SRV-configuration-toml-and-environment §1](SRV-configuration-toml-and-environment.md) says the
  Client reads no setting from the environment. The implicit proxy variables contradict it.

**The human's decisions of 2026-12-06,** after the interrogation:

1. Every outbound connection of the Client and of the Gateway goes through the proxy, with
   exceptions by a no-proxy list.
2. The proxy is configured in `supervisor.toml` alone. The proxy variables of the environment are
   switched off on every transport, so the behaviour is explicit and the same everywhere.
3. Proxy authentication is none or Basic. Basic takes a username and a password read from a file,
   held in a wiped buffer. NTLM and Kerberos are out of scope.
4. An offered `ProxyConnectionSettings` stays refused. The proxy is the operator's local decision.

**Forces from the ADRs in force:**

- TLS stays end to end: TLS 1.3 on the `ring` provider
  ([SEC-tls13-bounded-input-capped-waits §5](SEC-tls13-bounded-input-capped-waits.md)), mutual TLS
  ([SEC-admission-by-client-certificate](SEC-admission-by-client-certificate.md)), and the ML-DSA
  anchor rule ([SEC-agent-plane-ml-dsa-chains §11](SEC-agent-plane-ml-dsa-chains.md)). A proxy that
  terminates TLS cannot present the Server's chain to a Client that trusts only its `[tls]
  ca_file`, nor the Client's certificate to the Server.
- Plaintext stays on the loopback IP literals
  ([SEC-tls13-bounded-input-capped-waits §6](SEC-tls13-bounded-input-capped-waits.md),
  `opamp::endpoint::check_url`).
- Opening a WebSocket is bounded address by address
  ([API-silent-websocket-is-ended §3](API-silent-websocket-is-ended.md)).
- `opamp::client::Connection` is the one description a connection is built from
  ([DEV-six-crates-tokio-axum-socket2 §8](DEV-six-crates-tokio-axum-socket2.md)). The `client`
  feature names its dependencies
  ([DEV-six-crates-tokio-axum-socket2 §3](DEV-six-crates-tokio-axum-socket2.md)).
- A password the Client keeps beyond one call is held in its locked buffer
  ([SEC-secrets-wiped-client-copies-locked §5](SEC-secrets-wiped-client-copies-locked.md)).
- `cargo deny` bans `aws-lc-rs`, `aws-lc-sys`, `openssl` and `native-tls`, and admits a list of
  permissive licences.
- No custom protocol extension: the proxy is ordinary HTTP of RFC 9110, outside OpAMP.

**How this record stands to the ADRs it touches.** It supersedes
[CLT-proxy-tunnels-by-connect](CLT-proxy-tunnels-by-connect.md) alone. The `Narrows` field serves a
clause of a `NUC-` ADR alone, and no `NUC-` clause is touched.

- [SEC-connection-settings-never-plaintext §8](SEC-connection-settings-never-plaintext.md) and
  [CLT-agent-and-gateway-measures §39](CLT-agent-and-gateway-measures.md) refuse an offered
  `proxy`. The refusal stands. Their reason, that nothing on the Client configures a proxy, no
  longer holds once this record is in force; clause 8 below gives the reason that does.
- [API-silent-websocket-is-ended §3](API-silent-websocket-is-ended.md) resolves the endpoint's
  name. Through a proxy the Client resolves the proxy's name instead, and the proxy resolves the
  endpoint's. The bounds stay the same, per address of the proxy (clause 6).
- [DEV-six-crates-tokio-axum-socket2 §8](DEV-six-crates-tokio-axum-socket2.md) lists what the
  description holds. The proxy joins that list (clause 9). `opamp` is not yet published, so the
  added field breaks no published interface.
- [SRV-configuration-toml-and-environment §1](SRV-configuration-toml-and-environment.md) becomes
  true for the proxy variables (clause 8).

**A conflict with the specification.** Q-1 says neither end sends a credential unencrypted beyond
the loopback. A Basic credential sent to a proxy over `http://` is a credential in plaintext. Under
[NUC-decisions-are-proposed-then-accepted §7](NUC-decisions-are-proposed-then-accepted.md) the
specification wins, so clause 7 sends a credential only to a proxy on a loopback IP literal. The
human confirmed on 2026-12-06 that Q-1 stays. A remote proxy that demands authentication is
reached through a relay on the host's loopback, such as Cntlm or Px. The relay takes the Client's
Basic or unauthenticated `CONNECT` and authenticates upstream itself.

## Decision

We will tunnel each connection the Client opens off the loopback through the HTTP proxy
`supervisor.toml` names, by `CONNECT`, and take no proxy from elsewhere.

- The Client in every mode does so, the Gateway included.
- A host the no-proxy list names is connected to directly.
- TLS 1.3 runs end to end inside the tunnel.
- The environment, the platform and the Server name no proxy.

1. **`[proxy]` names one HTTP proxy, or none.**
   - Without the section, the Client connects directly, as it does today on `wss://`.
   - The section requires `url`. A section without it fails the start, naming `[proxy] url`.
   - `url` has the form `http://<host>:<port>`. The host is a name or an IP literal, an IPv6
     literal in brackets. The port is explicit.
   - The Client refuses at start, naming `[proxy] url`, any other scheme, `https://` and
     `socks5://` included.
   - It refuses the same way a URL with user information, a path other than `/`, a query or a
     fragment.
   - The Client reads the section at start. A change takes effect at the next start.

2. **What goes through the proxy.** The Client's own code opens these connections. Each goes
   through the proxy unless its host is a loopback IP literal or the no-proxy list names it:
   - OpAMP over `wss://` and `https://` to the endpoint in force or a persisted one;
   - the probe of the candidate endpoint of a connection-settings offer;
   - enrolment and certificate renewal, which ride OpAMP;
   - package downloads from the Server's origin and from third-party mirrors, and the floors;
   - the Gateway's upstream pool, and its package cache, revocation list and floor fetches;
   - the Client's own telemetry over OTLP.

   The listeners of the Client receive and open nothing: the Supervisor Endpoint and the Gateway's
   endpoint are not proxied. What a Managed Process opens itself is its own configuration's.

3. **The loopback never goes through the proxy.**
   - The Client connects directly to a host that is a loopback IP literal: `127.0.0.0/8` or `::1`.
   - Plaintext `ws://` and `http://` stays on the loopback IP literals. So no plaintext request
     reaches the proxy; only the `CONNECT` request of clause 5 does.
   - A host name is not loopback, `localhost` included. It goes through the proxy unless the
     no-proxy list names it.

4. **`no_proxy` is a list of exact names, suffixes, addresses and networks.**
   - `no_proxy` is an array of strings. It requires `url`; without `url` the Client fails the start,
     naming `[proxy] no_proxy`.
   - An entry of the following forms matches as follows:
     - a host name, such as `fleet.example.com`, matches that name alone, ASCII case-insensitive;
     - a suffix that starts with a dot, such as `.corp.example`, matches every host name that ends
       with it, and not `corp.example` itself;
     - an IPv4 or IPv6 address, without brackets, matches a host that is that address;
     - a network in CIDR notation, such as `10.0.0.0/8` or `fd00::/8`, matches a host that is an
       address inside it.
   - The Client refuses at start, naming the entry, each of the following:
     - an empty entry;
     - an entry with a port, brackets, a wildcard, or a trailing dot;
     - an entry with a character outside ASCII;
     - a prefix length out of range, or a network with bits set past its prefix.
   - The Client matches the host as the URL writes it. It resolves no name to decide. A network
     matches only a host written as an address.

5. **The Client tunnels by `CONNECT` alone.**
   - For a connection through the proxy, the Client opens TCP to the proxy and sends
     `CONNECT <host>:<port> HTTP/1.1`, with a `Host` header of the same authority.
   - With Basic (clause 7), the request also carries `Proxy-Authorization`. It carries no other
     credential.
   - `<host>` is the host as the endpoint writes it. The proxy resolves the name. The port is the
     endpoint's, or 443 when it names none.
   - A status of 200 opens the tunnel. Any other status fails the attempt. A 407 fails it with a
     message that the proxy demands credentials.
   - The Client then runs TLS inside the tunnel as on a direct connection. TLS 1.3, the trust of
     `[tls] ca_file`, the client certificate and the ML-DSA anchor rule all hold. The TLS server
     name and the WebSocket `Host` stay the endpoint's.
   - The Client never sends the proxy a request in absolute form. It never asks the proxy to fetch
     a URL.
   - The Client supports no proxy that intercepts TLS. Such a proxy fails the handshake, and no
     setting trusts it.

6. **The `CONNECT` exchange is bounded.**
   - The Client reads the proxy's response head up to 8 KiB. A longer head fails the attempt.
   - A byte that arrives past the head before the TLS handshake fails the attempt.
   - On a WebSocket, the Client resolves the proxy's name within one interval of
     [API-silent-websocket-is-ended §3](API-silent-websocket-is-ended.md). It tries each address
     of the proxy in turn.
   - The TCP connection, the `CONNECT` exchange, the TLS handshake and the upgrade to one address
     of the proxy together get one interval.
   - On HTTPS, the `CONNECT` exchange falls within the client's bound on connecting, or within its
     bound on the whole request.
   - A failed attempt waits the next backoff step, as any failed attempt does.

7. **Proxy authentication is Basic or nothing.**
   - `username` and `password_file` together select Basic. Either one alone fails the start,
     naming the other.
   - The Client reads the password from the first line of `password_file` at start.
   - An inline `password` in `[proxy]` fails the start, naming `password_file`.
   - The Client holds the password in its locked buffer
     ([SEC-secrets-wiped-client-copies-locked §5](SEC-secrets-wiped-client-copies-locked.md)) for
     the life of the process.
   - `fleet-transport` holds the `Proxy-Authorization` value in a `Zeroizing` buffer. The copy
     `reqwest` keeps is a library's
     ([SEC-secrets-wiped-client-copies-locked §4](SEC-secrets-wiped-client-copies-locked.md)).
   - The Client sends a credential only to a proxy whose host is a loopback IP literal (Q-1). A
     `username` with any other proxy host fails the start, naming `[proxy] username` and the
     loopback rule.
   - A remote proxy that demands authentication is reached through a relay on the loopback, such
     as Cntlm or Px, which `[proxy] url` names.
   - The Client never logs the credential, and the effective configuration it reports never holds
     the password.

8. **The Client takes no proxy from the environment, the platform, or the Server.**
   - The Client reads none of `ALL_PROXY`, `HTTPS_PROXY`, `HTTP_PROXY` and `NO_PROXY`, in either
     case, on any transport.
   - It reads no proxy setting of the platform.
   - Every HTTPS client of the Client is built with the proxy of clause 1, or with no proxy at all.
     None is built with the defaults of `reqwest`.
   - The Client refuses an offered `ProxyConnectionSettings` on the OpAMP settings and on every
     telemetry destination, and reports it by name. A Server that set the proxy would route the
     fleet's connections through a host of its choosing. The proxy is the operator's local
     decision.

9. **One decision in `fleet-transport` serves both transports.**
   - The proxy, its no-proxy list and its `Proxy-Authorization` value are part of the description
     of a connection, `opamp::client::Connection`, and of every HTTPS client of the Client.
   - One function of `fleet-transport` decides, for a URL, whether it goes through the proxy. The
     WebSocket opening and every HTTPS client call it. On HTTPS it is the function of a
     `reqwest::Proxy::custom`, which `fleet-transport` sets on the builder `fleet-tls` hands out.
   - The `CONNECT` exchange of the WebSocket is a part of `fleet-transport`'s opening of a
     WebSocket. It adds no dependency to the `client` feature of `fleet-transport` or `opamp`.
   - The tunnel hands the WebSocket the same TCP stream a direct connection does. The type of the
     socket does not change.

10. **The installers take the proxy.**
    - `service install` takes `--proxy`, `--no-proxy`, `--proxy-username` and
      `--proxy-password-file`. It writes them as `[proxy]` into a file it creates, as it writes
      `--endpoint`.
    - `service install --interactive` and `service config` ask for the proxy URL and the no-proxy
      list. They offer what the file holds as each default.
    - The `.msi` takes the properties `PROXY`, `NOPROXY`, `PROXYUSERNAME` and `PROXYPASSWORDFILE`,
      and passes them to `service install`.
    - `install.sh` and `install.ps1` pass the same options on.
    - `install.sh` and `install.ps1` fetch the release through the same proxy: `curl --proxy`, or
      `wget` with the proxy set, and `Invoke-WebRequest -Proxy`.
    - The scripts send a Basic credential for their own fetch only to a loopback proxy, as clause
      7 says for the Client.
    - The password is never a command-line value, an installer property, or an answer echoed to the
      terminal.
    - The install copies the password file into the data root, readable by the Client's account
      alone. `password_file` names the copy.
    - An enrolment that the install runs goes through the proxy.

**Out of scope:**

- NTLM, Kerberos and every other proxy authentication but Basic.
- A proxy reached over TLS, an `https://` proxy URL.
- SOCKS proxies.
- Proxy auto-configuration: PAC files and WPAD.
- More than one proxy, or a proxy per destination.
- The Server's own outbound connections, which take no proxy today.
- `opamp-fleetctl`, and what a Managed Process opens itself.
- Reloading `[proxy]` without a restart.

## Latitude

None.

## Alternatives considered

- **Honour the environment's proxy variables, as `reqwest` does by default.** It is today's
  behaviour on HTTPS alone. A service gets its environment from its service manager, so one host
  can differ from the next without a line in `supervisor.toml`. It also sends a loopback
  `http://` endpoint to a remote proxy in plaintext. Rejected by the human's second decision.
- **The environment's variables as a fallback without `[proxy]`.** Keeps the hidden source the
  human chose to remove, and still needs the WebSocket to read them.
- **The platform's proxy settings (`reqwest`'s `system-proxy`).** On Windows they are per user
  or per WinHTTP, and a service's virtual account sees neither the operator's settings nor the
  operator's view of them. It adds `system-configuration` and `windows-registry` to the build.
  Hidden for the same reason as the environment.
- **An `https://` proxy, TLS to the proxy.** `reqwest` 0.13.5 builds the TLS to the proxy from a
  clone of the client's own rustls configuration (`connect.rs`, `tls_proxy`). The proxy would see
  the fleet's trust anchors, the client certificate, and the ML-DSA rule. A corporate proxy's
  certificate does not chain to the fleet's CA. Adding that CA to `[tls] ca_file` would let it
  impersonate the Server. A connector of the project's own would be needed for HTTPS. It would also
  carry Basic over TLS, which clause 7 cannot offer today; the human may take it up as a follow-up.
- **SOCKS5.** Another protocol, not asked for. `reqwest`'s `socks` feature adds `tokio-socks`.
- **NTLM, and Kerberos by Negotiate.** Multi-round challenge and response, and SSPI or GSSAPI,
  or an NTLM implementation, on three platforms. NTLM is weak. A relay on the host's loopback,
  such as Cntlm or Px, speaks them upstream and takes the Client's plain `CONNECT`.
- **A proxy that intercepts TLS, with its CA trusted.** It breaks mutual TLS: the Server never
  sees the Client's certificate. It breaks the ML-DSA anchor rule. A Server's identity would rest
  on the proxy's CA. Refused.
- **A proxy offered by the Server.** Refused by the human's fourth decision and by clause 8's
  reason.
- **A crate for the WebSocket's `CONNECT`.** `hyper-util`'s `Tunnel` is already in the lock
  through `reqwest`, and it caps the response head at 8 KiB. It is a `tower` service over
  `hyper`'s I/O traits. Its stream is not the `TcpStream` that `ws::Socket` is built on, so the
  public socket type would change, and `client` would name `hyper-util`. Another crate would
  need a licence and advisory review for what about a hundred lines of `fleet-transport` do.
- **`reqwest`'s `NoProxy` grammar.** It follows curl: `example.com` also matches every subdomain,
  and an entry that does not parse silently becomes a domain. The WebSocket needs its own matcher
  anyway. One strict grammar of the project's own decides both transports alike.
- **Any 2xx status opens the tunnel, as RFC 9110 allows.** `hyper-util`'s tunnel, and so every
  HTTPS client, accepts 200 alone. Both transports accept 200 alone, so they agree.
- **Loopback through the proxy too.** Sends plaintext off the host. Rejected under Q-1.
- **Basic to any proxy over `http://`.** It sends the credential in plaintext beyond the
  loopback, which Q-1 forbids. The human kept Q-1 on 2026-12-06. A relay on the loopback, such as
  Cntlm or Px, serves an authenticating remote proxy instead.

## Sources / Prior art

- `reqwest` 0.13.5 source: `src/async_impl/client.rs` (`auto_sys_proxy`, `build`, `proxy`,
  `no_proxy`), `src/proxy.rs` (`Proxy::custom`, `custom_http_auth`, `Matcher::system`),
  `src/connect.rs` (the tunnel and `tls_proxy`), `Cargo.toml` (`system-proxy`).
- `hyper-util` 0.1.21 source: `src/client/proxy/matcher.rs` (`from_env`, `from_system`,
  `NoProxy::from_string`, `DomainMatcher`), `src/client/legacy/connect/proxy/tunnel.rs` (the 8 KiB
  head and the 200 rule).
- `tokio-tungstenite` 0.30.0 and `tungstenite` 0.30.0 source: no proxy setting is read.
- RFC 9110, *HTTP Semantics*: sections 9.3.6 (`CONNECT`), 11.7.2 (`Proxy-Authorization`) and
  15.5.8 (407).
- RFC 7617, *The 'Basic' HTTP Authentication Scheme*.
- curl's `CURLOPT_NOPROXY`, the grammar `hyper-util` follows.
- `deny.toml` of this repository: the banned crates and the admitted licences.

## Consequences

- Positive: a host whose only egress is an HTTP proxy can be enrolled and managed, on both
  transports, with mutual TLS and the ML-DSA rule intact (G-1, G-11, G-15, G-17).
- Positive: what a Client connects through stands in `supervisor.toml` and nowhere else. The
  loopback endpoint no longer leaks to a proxy of the environment (Q-1).
- Positive: the `CONNECT` exchange is bounded on both transports (Q-2).
- Negative: a host that relies on `HTTPS_PROXY` today, for an `https://` endpoint, downloads,
  mirrors or own telemetry, loses that path on upgrade until its `supervisor.toml` names the
  proxy. The changelog says what to do.
- Negative: a Client behind a Gateway on the same network goes through the proxy unless its
  no-proxy list names the Gateway.
- Negative: a remote proxy that demands authentication works only through a relay on the
  loopback, such as Cntlm or Px. NTLM and Kerberos need such a relay in any case.
- Negative: the proxy sees which host and port each Client connects to, and when, as any proxy
  does. TLS hides the rest.
- Follow-ups:
  - The next normalization folds this record's reasons and fields into the clauses it touches, and
    supersedes nothing before then: the new reason for refusing an offered `proxy` into the
    connection-settings record and into the own-telemetry record, the proxy in the description of
    a connection into the record of the six crates, and the proxied opening into the record of the
    silent WebSocket.
  - A proxy reached over TLS.
  - A proxy for a Managed Process the Client starts.

## Enforcement

Tests that will cite this record with `Verifies: CLT-proxy-tunnel-in-fleet-transport`:

- in `crates/fleet-transport/src/client/` and `crates/opamp/tests/client_connection.rs`, against a
  recording `CONNECT` proxy in the test:
  - a `wss://` connection and an `https://` exchange reach the Server through the proxy, and the
    proxy sees the endpoint's host as written (clauses 2, 5);
  - the TLS server name is the endpoint's, and the client certificate reaches the Server (clause 5);
  - a 407, any status but 200, a head past 8 KiB, and a byte past the head each fail the attempt
    (clauses 5, 6);
  - a proxy that never answers fails the attempt within the bound, and the next address of the
    proxy is tried (clause 6);
  - a loopback endpoint and a host the no-proxy list names never reach the proxy (clauses 3, 4);
- in a test binary of its own, since the environment belongs to the process: no client contacts a
  recording listener that `HTTPS_PROXY`, `HTTP_PROXY` and `ALL_PROXY` name (clause 8);
- in `crates/fleet-agent/src/config/mod.rs`: each refusal of clauses 1, 4 and 7 fails the start,
  naming its key or entry. Each form of clause 4 matches as written;
- in the Client's end-to-end tests, each through the proxy (clause 2):
  - enrolment, a package download, a floor fetch and own telemetry;
  - a Gateway's upstream connection and cache fetch;
- in `crates/fleet-agent/tests/msi_exe_command.rs` and the tests of `service install` (clause
  10): the options and properties land as `[proxy]`. The password never stands on a command line;
- in `crates/fleet-tools/tests/install_script.rs` (clause 10): the scripts' own fetch goes through
  the proxy.

A check asserts that `reqwest`'s `system-proxy` feature stays off, by the feature list `cargo
tree` prints (clause 8).

**Not mechanically decidable:** that no new outbound connection of the Client bypasses the one
decision of clause 9. A test covers the connections that exist. Review checks that a new one is
built through the decision of `fleet-transport`.
