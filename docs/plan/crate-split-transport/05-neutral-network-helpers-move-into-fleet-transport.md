# Ticket: the network helpers the products wrote again come from `fleet-transport`

## What to build

The human's instruction of 2026-12-07: the protocol-neutral mechanisms that the product crates
wrote again join `fleet-transport`, and their callers use them. Checked against the tree at
`c9aa50329`, two mechanisms qualify:

- **The read of a response body within a limit.** Three definitions hold a body in memory and
  refuse it past a limit, each with its own wording:
  - `read_within` in `opamp`'s plain-HTTP driver, which counts the chunks;
  - `read_within` in the Gateway's revocation module, which also refuses a stated
    `Content-Length` past the limit up front, and which the floors module calls too;
  - `read_within` in the operator tool's fetch module, which also refuses a stated
    `Content-Length` up front, and names the URL.

  `fleet-transport` gains one read that refuses a stated length past the limit up front and stops
  at the first chunk past it. It returns a neutral error that says which of the two it was, or
  that the read failed. Each caller keeps its own wording by mapping that error, so no asserted
  message changes.
- **The `Retry-After` of a response.** `fleet-transport` reads the value in delta-seconds
  (`response::retry_after_seconds`, moved there by ticket 03). Three places take the header out of a
  header map around it:
  - `retry_after` in `opamp`'s plain-HTTP driver;
  - the refused upgrade in `opamp`'s WebSocket driver, inline;
  - `retry_after` in the Client's package download.

  `fleet-transport` gains one function that reads the `Retry-After` of a header map. All three
  call it. Both libraries carry the same `http` crate, version 1.5.0 in the lockfile, so one
  header map type serves both.

These do not qualify, and stay where they are:

- the same-origin check and the redirect target of the package download: one copy each, and
  where a download may go is the policy of
  [PKG-signed-packages-and-delivery](../../adr/PKG-signed-packages-and-delivery.md);
- the package download's chunk loop: it streams to disk under a pace floor and a resume bound, a
  product flow ([PKG-resume-bound-counts-waits](../../adr/PKG-resume-bound-counts-waits.md));
- the operator tool's `download_within`: one copy, streaming to disk;
- the Gateway's cache, the floors and the revocation semantics, the OTLP export, PostgreSQL and
  S3, and the Client's `transport` module;
- the WebSocket liveness loop, which is ticket 04's.

The operator tool builds HTTPS clients and opens no WebSocket. So the two helpers sit behind the
feature `response`, which adds `reqwest` alone, and the tool names `fleet-transport` with that
feature only. The human approved this wording of
[DEV-nine-crates-transport-apart §3](../../adr/DEV-nine-crates-transport-apart.md),
[DEV-nine-crates-transport-apart §22](../../adr/DEV-nine-crates-transport-apart.md),
[DEV-nine-crates-transport-apart §28](../../adr/DEV-nine-crates-transport-apart.md) and
[DEV-nine-crates-transport-apart §29](../../adr/DEV-nine-crates-transport-apart.md) on
2026-12-07, before PR #281 merged: `response::read_within`, `response::retry_after` and
`response::retry_after_seconds` are stable API.

## Acceptance criteria

- [ ] Given the tree before this ticket, when it is searched, then three definitions read a body
      within a limit and three places take `Retry-After` out of a header map; given the tree after
      it, then each stands once, in `fleet-transport`, and the hand-off states both counts.
- [ ] Given a response whose `Content-Length` states more than the limit, when `opamp`'s
      plain-HTTP driver, the Gateway's revocation or floor fetch, or the operator tool reads it,
      then it is refused before its body is read, and each caller's message is as before.
- [ ] Given a response without a `Content-Length` whose body grows past the limit, when any of
      those callers reads it, then the read stops at the first chunk past the limit, and each
      caller's message is as before.
- [ ] Given a `503` or `429` with a `Retry-After` in delta-seconds, an HTTP date, or no header,
      when the plain-HTTP driver, the WebSocket driver or the package download reads it, then
      each waits as before.
- [ ] Given the workspace after this ticket, when the Rust check runs with and without
      `post-quantum`, then every test passes, none of them with a changed assertion.
- [ ] Given the operator tool, when its graph is read, then it names `fleet-transport` with the
      `response` alone and links no `tokio-tungstenite`, `axum` or `hyper` through it; its
      dependency test still refuses `opamp`.
- [ ] Given `fleet-transport` with `response` alone, when it is linted and its neutrality and
      edge tests run, then they pass.

## Read first

- Touches: `crates/fleet-transport/src/`, `crates/fleet-transport/Cargo.toml`,
  `crates/opamp/src/client/http.rs`, `crates/opamp/src/client/ws.rs`,
  `crates/fleet-agent/src/packages.rs`, `crates/fleet-agent/src/gateway/revocations.rs`,
  `crates/fleet-agent/src/floors.rs`, `crates/fleet-tools/src/fetch.rs`,
  `crates/fleet-tools/Cargo.toml`, `crates/fleet-tools/tests/depends_on_neither_end.rs`,
  `crates/fleet-core/tests/dependency_direction.rs`, `scripts/check-rust.sh`,
  `docs/ARCHITECTURE.md`.
- The record: [DEV-nine-crates-transport-apart §3](../../adr/DEV-nine-crates-transport-apart.md),
  [DEV-nine-crates-transport-apart §16](../../adr/DEV-nine-crates-transport-apart.md),
  [DEV-nine-crates-transport-apart §22](../../adr/DEV-nine-crates-transport-apart.md) and
  [DEV-nine-crates-transport-apart §29](../../adr/DEV-nine-crates-transport-apart.md);
  [SEC-tls13-bounded-input-capped-waits §4](../../adr/SEC-tls13-bounded-input-capped-waits.md)
  for the named wait; [OPS-operator-program-fleetctl](../../adr/OPS-operator-program-fleetctl.md)
  for the tool's caps (Q-2).
- Golden path: the operator tool's `read_within` with `refuse_stated_length` and `passes_cap`,
  which holds both refusals already.
- Seam: the unit tests of the three readers and of the download's `Retry-After`; the plain-HTTP
  driver's tests; the tool's fetch tests that assert the refusal messages.

## Blocked by

- docs/plan/crate-split-transport/04-paced-upgrade-and-liveness-helper.md

## Mode

with the human — nothing runs unattended
([DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)),
and this ticket adds stable items to a published crate. Ticket 04 blocks it, not ticket 03 alone:
ticket 04 rewrites `opamp`'s WebSocket driver, and the HTTP proxy plan, worked before ticket 04,
gives `fleet-transport`'s `client` its `reqwest` and changes the package download. Worked after
both, it touches settled code. Stop: if a caller's asserted message would have to change, if the two
header map types differ after all, or if the tool would link more than `reqwest` through `response`,
the session hands off with a note under `.scratch/`.
