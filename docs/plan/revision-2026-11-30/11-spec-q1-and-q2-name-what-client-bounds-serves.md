# Ticket: Q-1 and Q-2 name what the Client's bounds serve

## What to build

This is a drafted change of the specification. The specification is the human's
([NUC-documents-are-fixed §2](../../adr/NUC-documents-are-fixed.md)), so the session lands
nothing without the human.

The feature spec `client-bounds` named Q-1 and Q-2 as served. Their text no longer says what the
tests of the work decide:

- **Q-1** names credentials sent unencrypted, admission without a client certificate, and an
  unsigned package. The work kept the Client's secrets out of core dumps, out of swap, and out of
  freed memory. No test cites Q-1 for it.
  [SEC-client-out-of-core-dumps](../../adr/SEC-client-out-of-core-dumps.md) and
  [SEC-secrets-wiped-client-copies-locked](../../adr/SEC-secrets-wiped-client-copies-locked.md)
  decide it.
- **Q-2** names a parser's size limit before it allocates, and a fuzz target. The work capped
  every wait a peer names, the Gateway's connections, and a downstream's queue. No test cites
  Q-2 for it.
  [SEC-tls13-bounded-input-capped-waits](../../adr/SEC-tls13-bounded-input-capped-waits.md) and
  [CLT-gateway-bounds-answered-downstreams](../../adr/CLT-gateway-bounds-answered-downstreams.md)
  decide it.

Two drafts for the human, to take, change or decline:

- Q-1, added: "Neither end keeps a long-lived secret where another process of its account, a core
  dump, or swap reads it."
- Q-2, added: "Every wait, connection count and queue that a peer can grow is capped."

Each sentence the human takes moves the accepted ADRs above. They then cite the criterion, and
their tests carry its `Verifies:` marker.

The human took both sentences on 2026-11-30, as drafted.

## Acceptance criteria

- [ ] Given the human's answer, the specification's Q-1 and Q-2 read as the human wrote them, in
  a change the human makes or instructs.
- [ ] Given a sentence taken, when `scripts/check-traceability.sh` runs, then at least one test
  cites the criterion for it.
- [ ] Given a sentence declined, this ticket is deleted with the reason in its commit.

## Read first

- Touches: `docs/SPECIFICATION.md`, the four ADRs above, the tests their *Enforcement* names
- `docs/SPECIFICATION.md`, "Quality Goals".

## Blocked by

- None (can start immediately)

## Mode

unattended: the human took the text. The session lands the two sentences as drafted, moves the
records and markers, and changes no other word of the specification. Its stop: a criterion whose
text needs any other change hands off.
