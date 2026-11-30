# A retried self-update can be retried twice

**Kind:** defect.

**Observed.** While building
[CLT-self-update-waits-for-probation](../adr/CLT-self-update-waits-for-probation.md), one order
of events grants a rolled-back offer a second retry.

1. A retried offer X is on probation. Its retry file is spent.
2. Offer Y of another aggregate arrives.
   [CLT-self-update-retries-once §6](../adr/CLT-self-update-retries-once.md) removes the retry
   file, and Y is held for the probation.
3. X rolls back at its deadline. The held Y is dropped, as
   [CLT-self-update-waits-for-probation §4](../adr/CLT-self-update-waits-for-probation.md)
   decides.
4. The previous version starts and finds no retry file. It records an unspent retry for X.

So X earns a second retry, though
[CLT-self-update-retries-once §5](../adr/CLT-self-update-retries-once.md) makes a second rollback
final.

- `crates/fleet-agent/src/update/mod.rs`: `offered` ends the retry for an offer of another
  aggregate.
- `crates/fleet-agent/src/update/installer.rs`: `retry_at_start` writes a new retry when none is
  recorded for the rolled-back aggregate.

No test covers this order.

**Idea.** The human decides later. Two directions are open:

- keep the spent retry file while a probation runs, and end it only once the probation settles;
- or let the rollback outcome carry whether its run was a retry, so `retry_at_start` needs no file.

Either changes [CLT-self-update-retries-once](../adr/CLT-self-update-retries-once.md) and needs
a successor of it.
