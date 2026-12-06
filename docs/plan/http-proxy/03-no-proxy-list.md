# Ticket: The no-proxy list sends the hosts it names directly

## What to build

`[proxy] no_proxy` takes the strict grammar of clause 4 of the record: exact names, dot-led
suffixes, address literals and CIDR networks, matched against the host as the URL writes it, with no
name resolved. The decision function of ticket 01 applies it, so the WebSocket, every HTTPS client,
the probe of an offered endpoint and an offered telemetry destination all honour it alike. The
manual documents the grammar with an example of a Gateway on the local network.

## Acceptance criteria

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
- [ ] Given a Client without `no_proxy`, when the tests of tickets 01 and 02 run, then they pass
      unchanged.

## Read first

- Touches: `crates/opamp/src/client/connection.rs`, `crates/opamp/tests/`,
  `crates/fleet-agent/src/config.rs`, `crates/fleet-agent/tests/connection_settings_e2e.rs`,
  `docs/manual/client-connection.md`, `docs/manual/client-config-reference.md`,
  `docs/manual/client-gateway.md`, `CHANGELOG.md`.
- The record: [CLT-proxy-tunnels-by-connect §3](../../adr/CLT-proxy-tunnels-by-connect.md),
  [CLT-proxy-tunnels-by-connect §4](../../adr/CLT-proxy-tunnels-by-connect.md),
  [CLT-proxy-tunnels-by-connect §9](../../adr/CLT-proxy-tunnels-by-connect.md);
  [SEC-connection-settings-never-plaintext §5](../../adr/SEC-connection-settings-never-plaintext.md).
- Golden path: the decision function of ticket 01; the refusals of `supervisor.toml` that name
  their key.
- Seam: unit tests of the decision function; the recording proxy for one direct and one proxied
  connection per transport.

## Blocked by

- docs/plan/http-proxy/02-https-through-proxy-env-off.md

## Mode

with the human — nothing runs unattended
([DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)).
Stop: if a form of the grammar cannot be decided without resolving a name, the session hands off.
