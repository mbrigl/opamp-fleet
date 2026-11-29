# Ticket: The Server raises a Client's log level for a bounded time

## What to build

An offered entry of the Client Agent may carry `[logging] level`. The Client applies it to its
filter for `[logging] remote_level_secs`, then falls back to the start level. Nothing writes it to
the file, and nothing restores it at start.

## Acceptance criteria

- [ ] Given an offer with `level = "debug"`, when it is applied, then `debug` lines are logged,
      and after the time they stop.
- [ ] Given an unknown level, or a level in two entries, when it is offered, then the offer is
      `FAILED` before anything stops.
- [ ] Given a stored offer with a level, when the Client starts, then the start level holds.
- [ ] Given an applied level, when the ticket's test reads `supervisor.toml`, then it is unchanged.
- [ ] Given `remote_level_secs = 0`, when the configuration loads, then it is refused.
- [ ] Given the successor is accepted, when the ticket lands, then every `Verifies:` marker and
      every citation of the superseded record moves to the successor, and the old record's status
      line and index row say superseded.

## Read first

- Touches: `crates/fleet-agent/src/main.rs`, `crates/fleet-agent/src/logging.rs`,
  `crates/fleet-agent/src/reconfigure.rs`, `crates/fleet-agent/src/config.rs`, `config/`,
  `docs/manual/client.md`
- ADRs: CLT-log-level-raised-remotely, CLT-server-manages-set-and-logging (supersedes
  CLT-server-manages-the-supervisor-set), CLT-supervisor-set-reconciled-at-start.
- Seam: the reconfigure module's unit tests with a reloadable filter, under a paused clock.

## Blocked by

- docs/plan/client-bounds/08-log-capped-by-size.md
- docs/plan/client-bounds/10-supervisor-set-reconciled.md

## Mode

with the human: the tickets of this spec are worked in sequence on the one branch
`feat/client-bounds`, after the human has accepted the commit of ADRs, and land in one pull
request (the human's choice). Stop: two failed attempts at a criterion hand off with the state
written here.
