# Ticket: Every HTTPS connection goes through the proxy, the no-proxy list sends some directly, and a loopback proxy takes Basic

## What to build

This ticket folds three slices that touch the same decision function and the same `[proxy]`
section into one session, at the human's request (2026-12-06), to save two reviews and their
checks.

### HTTPS through the proxy, the environment off

The one HTTPS client builder, `fleet-tls`'s, gets the proxy of ticket 01 from `fleet-transport`.
With a proxy, `fleet-transport` installs on it a custom `reqwest` proxy that calls the same
decision function, so only `https://` URLs
off the loopback tunnel, by `CONNECT`, and no plaintext request is ever forwarded. Without one it
switches `reqwest`'s proxies off. Every HTTPS path of the Client and the Gateway follows: OpAMP
over `https://` and its probe, package downloads from the Server and from mirrors, the floors, own
telemetry, and the Gateway's cache, revocation-list and floor fetches. The proxy variables of the
environment stop working on every path. The manual documents `[proxy] url`, and the changelog
gets its *Added* entry and the *Changed* entry for the environment, with what to do.

### The no-proxy list

`[proxy] no_proxy` takes the strict grammar of clause 4 of the record: exact names, dot-led
suffixes, address literals and CIDR networks, matched against the host as the URL writes it, with no
name resolved. The decision function of ticket 01 applies it, so the WebSocket, every HTTPS client,
the probe of an offered endpoint and an offered telemetry destination all honour it alike. The
manual documents the grammar with an example of a Gateway on the local network.

### Basic authentication to a proxy on the loopback

`[proxy]` takes `username` and `password_file`. The Client reads the password at start into its
locked buffer under a new secret kind, builds the `Proxy-Authorization` value once, and hands it to
`opamp` in a wiped buffer. The WebSocket's `CONNECT` and every HTTPS client's tunnel carry it. Under
Q-1, the Client sends it only to a proxy whose host is a loopback IP literal. The manual says that
a remote proxy that demands authentication, Basic, NTLM or Kerberos, is reached through a relay on
the host's loopback, such as Cntlm or Px, and shows `[proxy] url` naming it. The changelog gets its
entry.

## Acceptance criteria

### HTTPS through the proxy, the environment off

- [ ] Given a Client with `[proxy]` and an `https://` endpoint, when it runs, then its exchanges
      go through the proxy as `CONNECT` tunnels, and the probe of an offered `https://` endpoint
      does too.
- [ ] Given that Client, when it downloads a package from its Server, a package from a third-party
      mirror, and the floors, then each goes through the proxy; given an offered telemetry
      destination over `https://`, when it exports, then that goes through the proxy too.
- [ ] Given a Gateway with `[proxy]`, when it fills its package cache, fetches the revocation list
      and fetches the floors, then each goes through the proxy.
- [ ] Given a proxy that never answers the `CONNECT`, when a download starts, then it fails within
      the client's bound on connecting.
- [ ] Given an `http://127.0.0.1` endpoint or telemetry destination and `[proxy]`, when the Client
      sends, then the proxy records nothing.
- [ ] Given `HTTPS_PROXY`, `HTTP_PROXY` and `ALL_PROXY` naming a recording listener, in either
      case, and no `[proxy]`, when the Client builds and uses each HTTPS client, then the listener
      records nothing.
- [ ] Given the build, when the checks run, then `reqwest`'s `system-proxy` feature is off.
- [ ] Given the changelog, when an operator reads the *Changed* entry, then it names the four
      variables and says to write `[proxy]` in the same step as the upgrade.
- [ ] Given a Client without `[proxy]` and no proxy variable, when every existing HTTPS,
      download, floor, telemetry and Gateway fetch test runs, then it passes unchanged.

### The no-proxy list

- [ ] Given `no_proxy = ["fleet.example.com"]`, when the Client connects to
      `wss://fleet.example.com`, then it connects directly; and to `wss://a.fleet.example.com`,
      through the proxy.
- [ ] Given `no_proxy = [".corp.example"]`, when the Client connects to `gw.corp.example`, then
      it connects directly; and to `corp.example`, through the proxy.
- [ ] Given `no_proxy = ["10.0.0.0/8", "fd00::/8", "192.0.2.7"]`, when the endpoint is an address
      inside one of them, then the Client connects directly; when it is a name that resolves inside
      one, then through the proxy.
- [ ] Given an offered endpoint or telemetry destination the list names, when the probe or the
      exporter connects, then it connects directly.
- [ ] Given an entry that is empty, carries a port, brackets, `*` or a trailing dot, holds a
      character outside ASCII, has a prefix length out of range or bits set past its prefix, when
      the Client starts, then it fails, naming the entry; and `no_proxy` without `url` fails,
      naming `[proxy] no_proxy`.
- [ ] Given a Client without `no_proxy`, when the tests of ticket 01 and of the HTTPS part above
      run,
      then they pass unchanged.

### Basic authentication

- [ ] Given `[proxy] url = "http://127.0.0.1:<port>"` with `username` and `password_file`, when
      the Client connects over `wss://` and over `https://`, then each `CONNECT` carries
      `Proxy-Authorization: Basic` of the username and the file's first line.
- [ ] Given `username` with a proxy host that is no loopback IP literal, when the Client starts,
      then it fails, naming `[proxy] username` and the loopback rule.
- [ ] Given `username` without `password_file`, or the reverse, or an inline `password`, when the
      Client starts, then it fails, naming the missing or the right key.
- [ ] Given a running Client with Basic, when its log and its reported effective configuration are
      read, then neither holds the password or the header value.
- [ ] Given the password in the Client, when the locked-pages test runs, then the buffer of the
      new kind is locked and wiped on drop.
- [ ] Given the manual's proxy chapter, when an operator with an authenticating remote proxy
      reads it, then it names a relay on the loopback, such as Cntlm or Px, and shows the
      `[proxy]` that points at it.
- [ ] Given a proxy that answers 407 to the credential, when the Client connects, then the attempt
      fails, saying the proxy refused the credentials.

## Read first

- Touches: `crates/fleet-tls/src/client.rs` for the HTTPS client builder,
  `crates/fleet-transport/src/client/` for the proxy it sets on that builder and the
  `Proxy-Authorization` value
  ([DEV-nine-crates-transport-apart §29](../../adr/DEV-nine-crates-transport-apart.md)),
  `crates/opamp/src/client/connection.rs`, `crates/opamp/src/client/http.rs`,
  `crates/opamp/tests/`, `crates/fleet-agent/src/packages.rs`, `crates/fleet-agent/src/floors.rs`,
  `crates/fleet-agent/src/telemetry.rs`, `crates/fleet-agent/src/gateway/cache.rs`,
  `crates/fleet-agent/src/gateway/revocations.rs`, `crates/fleet-agent/src/gateway/floors.rs`,
  `crates/fleet-agent/tests/http_transport_e2e.rs`, `crates/fleet-agent/tests/packages_download.rs`,
  `crates/fleet-agent/tests/gateway_package_cache.rs`, `scripts/check-rust.sh`,
  `docs/manual/client-connection.md`, `docs/manual/client-config-reference.md`,
  `docs/manual/client-gateway.md`, `docs/manual/client-troubleshooting.md`,
  `config/supervisor.toml`, `CHANGELOG.md`, `crates/fleet-agent/src/config.rs`,
  `crates/fleet-agent/tests/connection_settings_e2e.rs`, `crates/opamp/src/client/ws.rs`,
  `crates/fleet-agent/src/locked.rs`, `crates/fleet-agent/tests/locked_pages.rs`.
- The record, for the HTTPS part:
  [CLT-proxy-tunnel-in-fleet-transport §2](../../adr/CLT-proxy-tunnel-in-fleet-transport.md),
  [CLT-proxy-tunnel-in-fleet-transport §3](../../adr/CLT-proxy-tunnel-in-fleet-transport.md),
  [CLT-proxy-tunnel-in-fleet-transport §5](../../adr/CLT-proxy-tunnel-in-fleet-transport.md),
  [CLT-proxy-tunnel-in-fleet-transport §6](../../adr/CLT-proxy-tunnel-in-fleet-transport.md),
  [CLT-proxy-tunnel-in-fleet-transport §8](../../adr/CLT-proxy-tunnel-in-fleet-transport.md),
  [CLT-proxy-tunnel-in-fleet-transport §9](../../adr/CLT-proxy-tunnel-in-fleet-transport.md);
  [SEC-tls13-bounded-input-capped-waits §5](../../adr/SEC-tls13-bounded-input-capped-waits.md);
  [PKG-signed-packages-and-delivery](../../adr/PKG-signed-packages-and-delivery.md) for where a
  download may go;
  [SRV-configuration-toml-and-environment §1](../../adr/SRV-configuration-toml-and-environment.md).
- The record, for the no-proxy list:
  [CLT-proxy-tunnel-in-fleet-transport §3](../../adr/CLT-proxy-tunnel-in-fleet-transport.md),
  [CLT-proxy-tunnel-in-fleet-transport §4](../../adr/CLT-proxy-tunnel-in-fleet-transport.md),
  [CLT-proxy-tunnel-in-fleet-transport §9](../../adr/CLT-proxy-tunnel-in-fleet-transport.md);
  [SEC-connection-settings-never-plaintext §5](../../adr/SEC-connection-settings-never-plaintext.md).
- The record, for Basic authentication:
  [CLT-proxy-tunnel-in-fleet-transport §5](../../adr/CLT-proxy-tunnel-in-fleet-transport.md),
  [CLT-proxy-tunnel-in-fleet-transport §7](../../adr/CLT-proxy-tunnel-in-fleet-transport.md);
  [SEC-secrets-wiped-client-copies-locked §2](../../adr/SEC-secrets-wiped-client-copies-locked.md),
  [SEC-secrets-wiped-client-copies-locked §3](../../adr/SEC-secrets-wiped-client-copies-locked.md),
  [SEC-secrets-wiped-client-copies-locked §4](../../adr/SEC-secrets-wiped-client-copies-locked.md),
  [SEC-secrets-wiped-client-copies-locked §5](../../adr/SEC-secrets-wiped-client-copies-locked.md),
  [SEC-secrets-wiped-client-copies-locked §6](../../adr/SEC-secrets-wiped-client-copies-locked.md);
  the specification's Q-1.
- Golden path: `https_builder` and `ClientTls::https_client`; the Server's `no_proxy()` in its
  audit export and S3 clients.; the decision function of ticket 01; the refusals of
  `supervisor.toml` that name
  their key.; `[packages] archive_key` in the locked buffer, and `SECRET_KEYS` for redaction.
- Seam: the recording proxy of ticket 01; a test binary of its own for the environment.; unit tests
  of the decision function; the recording proxy for one direct and one proxied
  connection per transport.; the recording proxy, which records the `Proxy-Authorization` it
  receives.

## Blocked by

- docs/plan/http-proxy/01-websocket-through-proxy.md

## Mode

with the human — nothing runs unattended
([DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)).
Q-1 stays (the human, 2026-12-06). Stop, and hand off with what was found: if `reqwest`'s custom
proxy forwards a plaintext request, or its connect bound does not cover the `CONNECT` exchange; if
a form of the no-proxy grammar cannot be decided without resolving a name; or if a copy of the
password outside `reqwest` cannot be wiped.
