# Ticket: The Client's log is capped by size as well as by days

## What to build

A writer of the Client's own splits a day's log file into numbered parts at
`[logging] max_file_bytes` and deletes the oldest files once all exceed
`[logging] max_total_bytes`, beside the day count.

## Acceptance criteria

- [ ] Given a day's file at its cap, when the Client writes on, then the lines go to
      `supervisor.<date>.1.log`.
- [ ] Given files above the total, when a part is opened, then the oldest files are deleted until
      they fit, never the one being written.
- [ ] Given `max_file_bytes = 0`, `max_total_bytes = 0` or a total below a file, when the
      configuration loads, then it is refused.
- [ ] Given the panic hook of CLT-panic-ends-the-client, when it flushes, then the new writer
      flushes too.
- [ ] Given the successor is accepted, when the ticket lands, then every `Verifies:` marker and
      every citation of the superseded record moves to the successor, and the old record's status
      line and index row say superseded.

## Read first

- Touches: `crates/fleet-agent/src/logging.rs`, `crates/fleet-agent/src/config.rs`,
  `config/`, `docs/manual/client.md`
- ADRs: CLT-installed-service-capped-log (supersedes CLT-installed-service-and-state),
  CLT-panic-ends-the-client.
- Seam: the logging module's unit tests on a temporary directory.
- The third round amended
  [CLT-installed-service-capped-log §17](../../adr/CLT-installed-service-capped-log.md) and
  [CLT-installed-service-capped-log §19](../../adr/CLT-installed-service-capped-log.md) for
  `--purge` (docs/plan/client-bounds/19-uninstall-purges-on-request.md). Its flip waits until the
  human has accepted that amendment.

## Blocked by

- None (can start immediately)

## Mode

with the human: the tickets of this spec are worked in sequence on the one branch
`feat/client-bounds`, after the human has accepted the commit of ADRs, and land in one pull
request (the human's choice). Stop: two failed attempts at a criterion hand off with the state
written here.
