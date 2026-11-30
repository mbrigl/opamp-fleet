# Ticket: The Client's locked secrets cite their successor record

## What to build

Ticket 17 built the locked buffer in `fleet-agent` and left the Client's private key unlocked.
SEC-secrets-wiped-client-copies-locked records that. This ticket moves every marker and citation
of SEC-secrets-wiped-and-locked to it, and marks the shared-page test.

## Acceptance criteria

- [ ] Given the successor is accepted, when the ticket lands, then every `Verifies:` marker and
      every citation of SEC-secrets-wiped-and-locked outside `docs/adr/` names the successor.
- [ ] Given the successor's Enforcement, when the traceability check runs, then every test it
      names exists and carries its marker, `a_shared_page_is_unlocked_with_its_last_buffer`
      included.
- [ ] Given the successor is accepted, when the ticket lands, then the old record's status line
      and index row say superseded.

## Read first

- Touches: `crates/fleet-agent/src/locked.rs`, `crates/fleet-agent/tests/locked_pages.rs`,
  `crates/fleet-agent/src/tls.rs`, every file that cites SEC-secrets-wiped-and-locked
- ADRs: SEC-secrets-wiped-client-copies-locked (supersedes SEC-secrets-wiped-and-locked).
- Golden path: the marker moves of ticket 17.

## Blocked by

- None (can start immediately)

## Mode

with the human: the tickets of this spec are worked in sequence on the one branch
`feat/client-bounds`, after the human has accepted the commit of ADRs, and land in one pull
request (the human's choice). Stop: two failed attempts at a criterion hand off with the state
written here.
