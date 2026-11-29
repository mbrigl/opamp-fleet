# Ticket: The Client keeps a hash-chained record of its security decisions

## What to build

Each security decision of the Client appends a JSON line to `<state dir>/audit/`, chained by the
hash of the entry before it. `supervisor audit verify` walks the chain and names the first line
that breaks it.

## Acceptance criteria

- [ ] Given two decisions, when they are recorded, then the second entry's `prev` is the hash of
      the first.
- [ ] Given a file past 10 MiB, when the next entry comes, then a new file chains on, and dropping
      the eleventh file is on the record.
- [ ] Given a torn last line, when the Client starts, then it is kept and an
      `audit.chain_broken` entry names the last whole entry.
- [ ] Given an edited line, when `supervisor audit verify` runs, then it exits 1 naming the line.
- [ ] Given a rollback, a refused signature, a refused configuration, a drift at start, a renewal,
      a raised level and a found panic, when each happens, then it is on the record.

## Read first

- Touches: a new audit module in `crates/fleet-agent/src/`, `crates/fleet-agent/src/cli.rs`,
  `crates/fleet-agent/src/main.rs`, the places that take the decisions, `docs/manual/client.md`
- ADRs: SEC-client-audit-record-chained, SEC-append-only-audit-record.
- Golden path: the Server's filesystem chain and `server audit-verify`.
- Seam: the audit module's unit tests on a temporary state directory.

## Blocked by

- docs/plan/client-bounds/10-supervisor-set-reconciled.md
- docs/plan/client-bounds/14-self-update-retries-once.md
- docs/plan/client-bounds/15-panic-reported-after-restart.md
- docs/plan/client-bounds/16-log-level-raised-remotely.md

## Mode

with the human: the tickets of this spec are worked in sequence on the one branch
`feat/client-bounds`, after the human has accepted the commit of ADRs, and land in one pull
request (the human's choice). Stop: two failed attempts at a criterion hand off with the state
written here.
