# Ticket: Basic authentication to a proxy on the loopback

## What to build

`[proxy]` takes `username` and `password_file`. The Client reads the password at start into its
locked buffer under a new secret kind, builds the `Proxy-Authorization` value once, and hands it to
`opamp` in a wiped buffer. The WebSocket's `CONNECT` and every HTTPS client's tunnel carry it. Under
Q-1, the Client sends it only to a proxy whose host is a loopback IP literal. The manual says that
a remote proxy that demands authentication, Basic, NTLM or Kerberos, is reached through a relay on
the host's loopback, such as Cntlm or Px, and shows `[proxy] url` naming it. The changelog gets its
entry.

## Acceptance criteria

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

- Touches: `crates/opamp/src/client/connection.rs`, `crates/opamp/src/client/ws.rs`,
  `crates/fleet-agent/src/config.rs`, `crates/fleet-agent/src/locked.rs`,
  `crates/fleet-agent/tests/locked_pages.rs`, `docs/manual/client-connection.md`,
  `docs/manual/client-config-reference.md`, `CHANGELOG.md`.
- The record: [CLT-proxy-tunnels-by-connect §5](../../adr/CLT-proxy-tunnels-by-connect.md),
  [CLT-proxy-tunnels-by-connect §7](../../adr/CLT-proxy-tunnels-by-connect.md);
  [SEC-secrets-wiped-client-copies-locked §2](../../adr/SEC-secrets-wiped-client-copies-locked.md),
  [SEC-secrets-wiped-client-copies-locked §3](../../adr/SEC-secrets-wiped-client-copies-locked.md),
  [SEC-secrets-wiped-client-copies-locked §4](../../adr/SEC-secrets-wiped-client-copies-locked.md),
  [SEC-secrets-wiped-client-copies-locked §5](../../adr/SEC-secrets-wiped-client-copies-locked.md),
  [SEC-secrets-wiped-client-copies-locked §6](../../adr/SEC-secrets-wiped-client-copies-locked.md);
  the specification's Q-1.
- Golden path: `[packages] archive_key` in the locked buffer, and `SECRET_KEYS` for redaction.
- Seam: the recording proxy, which records the `Proxy-Authorization` it receives.

## Blocked by

- docs/plan/http-proxy/02-https-through-proxy-env-off.md

## Mode

with the human — nothing runs unattended
([DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)).
Q-1 stays (the human, 2026-12-06). Stop: if a copy of the password outside `reqwest` cannot be
wiped, the session hands off.
