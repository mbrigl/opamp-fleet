# Ticket: The Client locks the pages of its long-lived secrets against swap

## What to build

One locked buffer type holds the Client's private key, the bootstrap key, the archive key and the
Supervisor Endpoint token. It locks the pages when the secret moves in, wipes and unlocks at drop,
and warns once when a lock fails.

## Acceptance criteria

- [ ] Given a secret moved into the locked buffer on Linux, when the test reads the page's lock
      state, then it is locked; after the drop it is wiped, then unlocked.
- [ ] Given a lock that fails, when the secret moves in, then the Client keeps it and logs one
      warning naming the kind and the limit.
- [ ] Given the holders of the four secrets, when they compile, then their types are the locked
      buffer.
- [ ] Given the successor is accepted, when the ticket lands, then every `Verifies:` marker and
      every citation of the superseded record moves to the successor, and the old record's status
      line and index row say superseded.

## Read first

- Touches: `crates/fleet-util/src/`, `crates/fleet-agent/src/tls.rs`,
  `crates/fleet-agent/src/supervisor/`, `crates/fleet-agent/src/config.rs`,
  `crates/fleet-agent/src/win32.rs`
- ADRs: SEC-secrets-wiped-and-locked (supersedes SEC-secrets-wiped-on-drop),
  SEC-client-out-of-core-dumps, DEV-six-crates-tokio-axum-zeroize.
- Seam: the new module's unit tests; Windows by CI.

## Blocked by

- docs/plan/client-bounds/12-identity-key-zeroized.md

## Mode

with the human: the tickets of this spec are worked in sequence on the one branch
`feat/client-bounds`, after the human has accepted the commit of ADRs, and land in one pull
request (the human's choice). Stop: two failed attempts at a criterion hand off with the state
written here.
