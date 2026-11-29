# Ticket: The key of `opamp::tls::Identity` is wiped on drop

## What to build

`Identity::key_pem` becomes a `Zeroizing<Vec<u8>>`, and both features of `opamp` take
`zeroize`.

## Acceptance criteria

- [ ] Given the field, when the crate compiles, then a test binds it to `Zeroizing<Vec<u8>>`.
- [ ] Given `opamp` with no feature, with `client` and with `server`, when it is linted, then
      it passes.
- [ ] Given every caller in the workspace, when it builds an `Identity`, then it compiles without
      copying the key into a plain buffer.
- [ ] Given the successor is accepted, when the ticket lands, then every `Verifies:` marker and
      every citation of the superseded record moves to the successor, and the old record's status
      line and index row say superseded.

## Read first

- Touches: `crates/opamp/src/tls.rs`, `crates/opamp/Cargo.toml`, `Cargo.toml`, the callers of
  `Identity` in `crates/fleet-agent`, `crates/fleet-server` and `crates/fleet-tools`
- ADRs: DEV-six-crates-tokio-axum-zeroize (supersedes DEV-six-crates-tokio-axum),
  SEC-secrets-wiped-on-drop.
- Seam: the type-binding tests of SEC-secrets-wiped-on-drop.

## Blocked by

- None (can start immediately)

## Mode

with the human: the tickets of this spec are worked in sequence on the one branch
`feat/client-bounds`, after the human has accepted the commit of ADRs, and land in one pull
request (the human's choice). Stop: two failed attempts at a criterion hand off with the state
written here.
