# Ticket: OpAMP over `wss://` reaches the Server through the proxy `[proxy] url` names

## What to build

The tracer bullet. `supervisor.toml` gains `[proxy]` with `url` alone, parsed and refused as
clause 1 of the record says. `opamp`'s connection description gains the proxy, and one function
decides per URL whether it goes through it: a loopback IP literal never does. The WebSocket opens
TCP to the proxy, sends `CONNECT`, reads the bounded answer, and then runs TLS and the upgrade on
the same stream as today. The Client's runtime, the probe of an offered endpoint and the Gateway's
upstream pool all use it, since they all build from the same description. A test-support
`CONNECT` proxy that records its targets is written here and reused by every later ticket.
`CONFORMANCE.md` gives the new reason for refusing an offered `proxy`. The manual and the
changelog wait for ticket 02.

## Acceptance criteria

- [ ] Given a Client with `[proxy] url` naming the recording proxy and a `wss://` endpoint off the
      loopback, when it starts, then its Agents connect to the Server through the proxy, the proxy
      records `CONNECT <endpoint host as written>:<port>`, and the Server admits the Client by its
      certificate.
- [ ] Given that Client, when the TLS handshake runs, then its server name is the endpoint's host
      and the trust of `[tls] ca_file` and the ML-DSA anchor rule decide it as on a direct
      connection.
- [ ] Given a proxy that answers 407, another status, a head past 8 KiB, or bytes past the head,
      when the Client connects, then the attempt fails with a message naming that, and the next
      backoff step follows; a 407 says the proxy demands credentials.
- [ ] Given a proxy name with two addresses, the first of which never answers, when the Client
      connects, then the first gives way to the second within one interval, and an attempt to a
      proxy that never answers fails within the bound of API-silent-websocket-is-ended §3.
- [ ] Given a `ws://127.0.0.1` or `wss://[::1]` endpoint and `[proxy]`, when the Client
      connects, then the proxy records nothing.
- [ ] Given a Gateway with `[proxy]`, when its upstream pool opens a connection, then it goes
      through the proxy; given a connection-settings offer moving to another `wss://` endpoint,
      when the probe runs, then it goes through the proxy too.
- [ ] Given `[proxy] url` with `https://`, `socks5://`, user information, a path, a query, a
      fragment or no port, or a `[proxy]` without `url`, when the Client starts, then it fails,
      naming `[proxy] url`.
- [ ] Given a Client without `[proxy]`, when every existing WebSocket, probe and Gateway test
      runs, then it passes unchanged.

## Read first

- Touches: `crates/fleet-transport/src/client/` and `crates/fleet-transport/tests/` for the proxy
  decision, the `CONNECT` tunnel and the bounded opening it extends
  ([DEV-nine-crates-transport-apart §29](../../adr/DEV-nine-crates-transport-apart.md)),
  `crates/opamp/src/client/connection.rs` for the `Connection` description,
  `crates/opamp/src/client/ws.rs` for the driver that hands the proxy on,
  `crates/opamp/src/client/mod.rs`, `crates/opamp/tests/client_connection.rs`,
  `crates/opamp/tests/support/`, `crates/fleet-agent/src/config.rs`,
  `crates/fleet-agent/src/connection.rs`, `crates/fleet-agent/src/transport/mod.rs`,
  `crates/fleet-agent/src/gateway/pool.rs`, `crates/fleet-agent/src/test_support.rs`,
  `crates/fleet-agent/tests/e2e.rs`, `crates/fleet-agent/tests/gateway_e2e.rs`,
  `docs/CONFORMANCE.md`.
- The record:
  [CLT-proxy-tunnel-in-fleet-transport §1](../../adr/CLT-proxy-tunnel-in-fleet-transport.md),
  [CLT-proxy-tunnel-in-fleet-transport §2](../../adr/CLT-proxy-tunnel-in-fleet-transport.md),
  [CLT-proxy-tunnel-in-fleet-transport §3](../../adr/CLT-proxy-tunnel-in-fleet-transport.md),
  [CLT-proxy-tunnel-in-fleet-transport §5](../../adr/CLT-proxy-tunnel-in-fleet-transport.md),
  [CLT-proxy-tunnel-in-fleet-transport §6](../../adr/CLT-proxy-tunnel-in-fleet-transport.md),
  [CLT-proxy-tunnel-in-fleet-transport §8](../../adr/CLT-proxy-tunnel-in-fleet-transport.md),
  [CLT-proxy-tunnel-in-fleet-transport §9](../../adr/CLT-proxy-tunnel-in-fleet-transport.md);
  [API-silent-websocket-is-ended §3](../../adr/API-silent-websocket-is-ended.md);
  [DEV-nine-crates-transport-apart §8](../../adr/DEV-nine-crates-transport-apart.md);
  [SEC-tls13-bounded-input-capped-waits §6](../../adr/SEC-tls13-bounded-input-capped-waits.md);
  [DEV-timed-waits-need-reasons](../../adr/DEV-timed-waits-need-reasons.md) for the proxy that
  never answers.
- Golden path: `open` and `open_each` in `fleet-transport`'s WebSocket module, and how
  `check_url` of its loopback rule holds the plaintext rule.
- Seam: the WebSocket tests of the `opamp` client and its client-connection integration tests;
  the Client's end-to-end and Gateway end-to-end tests.

## Blocked by

- docs/plan/crate-split-transport/03-fleet-transport-takes-the-backoff-and-the-connect.md

## Mode

with the human — nothing runs unattended
([DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)).
Stop: if the tunnel cannot hand the WebSocket the same TCP stream, so that the public socket type
would change, or an existing transport test has to change, the session hands off with a note
under `.scratch/`.
