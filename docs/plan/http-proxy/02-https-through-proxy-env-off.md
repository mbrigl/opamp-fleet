# Ticket: Every HTTPS connection goes through the proxy, and the environment names none

## What to build

The one HTTPS client builder of `opamp` takes the proxy description of ticket 01. With a proxy it
installs a custom `reqwest` proxy that calls the same decision function, so only `https://` URLs
off the loopback tunnel, by `CONNECT`, and no plaintext request is ever forwarded. Without one it
switches `reqwest`'s proxies off. Every HTTPS path of the Client and the Gateway follows: OpAMP
over `https://` and its probe, package downloads from the Server and from mirrors, the floors, own
telemetry, and the Gateway's cache, revocation-list and floor fetches. The proxy variables of the
environment stop working on every path. The manual documents `[proxy] url`, and the changelog
gets its *Added* entry and the *Changed* entry for the environment, with what to do.

## Acceptance criteria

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

## Read first

- Touches: `crates/opamp/src/client/connection.rs`, `crates/opamp/src/client/http.rs`,
  `crates/opamp/tests/`, `crates/fleet-agent/src/packages.rs`, `crates/fleet-agent/src/floors.rs`,
  `crates/fleet-agent/src/telemetry.rs`, `crates/fleet-agent/src/gateway/cache.rs`,
  `crates/fleet-agent/src/gateway/revocations.rs`, `crates/fleet-agent/src/gateway/floors.rs`,
  `crates/fleet-agent/tests/http_transport_e2e.rs`, `crates/fleet-agent/tests/packages_download.rs`,
  `crates/fleet-agent/tests/gateway_package_cache.rs`, `scripts/check-rust.sh`,
  `docs/manual/client-connection.md`, `docs/manual/client-config-reference.md`,
  `docs/manual/client-gateway.md`, `docs/manual/client-troubleshooting.md`,
  `config/supervisor.toml`, `CHANGELOG.md`.
- The record: [CLT-proxy-tunnels-by-connect §2](../../adr/CLT-proxy-tunnels-by-connect.md),
  [CLT-proxy-tunnels-by-connect §3](../../adr/CLT-proxy-tunnels-by-connect.md),
  [CLT-proxy-tunnels-by-connect §5](../../adr/CLT-proxy-tunnels-by-connect.md),
  [CLT-proxy-tunnels-by-connect §6](../../adr/CLT-proxy-tunnels-by-connect.md),
  [CLT-proxy-tunnels-by-connect §8](../../adr/CLT-proxy-tunnels-by-connect.md),
  [CLT-proxy-tunnels-by-connect §9](../../adr/CLT-proxy-tunnels-by-connect.md);
  [SEC-tls13-bounded-input-capped-waits §5](../../adr/SEC-tls13-bounded-input-capped-waits.md);
  [PKG-signed-packages-and-delivery](../../adr/PKG-signed-packages-and-delivery.md) for where a
  download may go;
  [SRV-configuration-toml-and-environment §1](../../adr/SRV-configuration-toml-and-environment.md).
- Golden path: `https_builder` and `ClientTls::https_client`; the Server's `no_proxy()` in its
  audit export and S3 clients.
- Seam: the recording proxy of ticket 01; a test binary of its own for the environment.

## Blocked by

- docs/plan/http-proxy/01-websocket-through-proxy.md

## Mode

with the human — nothing runs unattended
([DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)).
Stop: if `reqwest`'s custom proxy forwards a plaintext request, or its connect bound does not
cover the `CONNECT` exchange, the session hands off with what it found.
