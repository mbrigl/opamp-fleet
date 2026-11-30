# Ticket: A retried self-update is retried once, whatever arrives during its probation

## What to build

[CLT-self-update-retries-once §5](../../adr/CLT-self-update-retries-once.md) makes a second
rollback of an offer final. One order of events breaks it:

1. A retried offer X is on probation, and its retry file is spent.
2. Offer Y of another aggregate arrives.
   [CLT-self-update-retries-once §6](../../adr/CLT-self-update-retries-once.md) removes the retry
   file. Y is held for the probation
   ([CLT-self-update-waits-for-probation](../../adr/CLT-self-update-waits-for-probation.md)).
3. X rolls back at its deadline, and the held Y is dropped.
4. The previous version starts and finds no retry file. `retry_at_start` in
   `crates/fleet-agent/src/update/installer.rs` records an unspent retry for X.

So X earns a second retry. The consequence is one more install and rollback, not a loop.

The human chose this direction: the probation marker records that its run is the retry. A rollback
of such a run writes the final echo whether or not the retry file is still there. The fact then
lives in one place, the marker, and
[CLT-self-update-retries-once §6](../../adr/CLT-self-update-retries-once.md) may remove the file
as it does today.

This changes the text of CLT-self-update-retries-once. The session first proposes its successor
through `propose-adr` and waits for the human's acceptance. Then it builds the change and moves the
markers.

## Acceptance criteria

- [ ] Given a retried offer on probation and an offer of another aggregate during that probation,
  when the retried offer rolls back, then the previous version records no new retry and echoes the
  failed aggregate for good.
- [ ] Given a first attempt that rolls back, when the previous version starts, then it records the
  one retry as before.
- [ ] Given a marker written by a version before this change, when a newer version reads it, then
  it reads as not a retry.
- [ ] Given the successor is accepted, when the ticket lands, then every `Verifies:` marker and
  every citation of CLT-self-update-retries-once moves to it, and the old record reads superseded.

## Read first

- Touches: `crates/fleet-agent/src/update/installer.rs`, `crates/fleet-agent/src/update/mod.rs`,
  `docs/manual/client-self-update.md`
- ADRs: CLT-self-update-retries-once, CLT-self-update-waits-for-probation,
  CLT-self-update-echo-outlasts-restarts, CLT-self-update-deadline-names-cause.
- The proposed successor
  [CLT-self-update-marker-marks-retry](../../adr/CLT-self-update-marker-marks-retry.md), shared
  with ticket 13. Its clauses 5, 7 and 8 record this ticket's decision.
- Seam: the installer's marker tests, as the tests of `rolling_back` in the marker do.

## Blocked by

- None (can start immediately)

## Mode

with the human: the successor of CLT-self-update-retries-once is the human's to accept.
