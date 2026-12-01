# Ticket: What an instance hears of other instances' commits is folded as it arrives

## What to build

Ticket 16 reviewed the Server for what a peer grows without a cap. Its review found one queue that
grows with the peers.

`follow` in [`instance.rs`](../../../crates/fleet-server/src/instance.rs) hands each notification
of another instance's commit to `take_up` through an unbounded channel. `take_up` drains the
channel only when it starts a read, and again after each retry wait of up to 10 seconds. A read
runs on a blocking thread and may catch up the whole fleet. Meanwhile every notification queues.

Peers drive those commits: an Agent's first report, a re-key, a take by another instance. So the
channel grows with the fleet's rate of commits times the length of a read. Only the `Due` that a
read folds the channel into is bounded by the fleet.

The fix needs no new decision. Each notification is folded into a shared `Mutex<Due>` when it is
heard, and a `tokio::sync::Notify` wakes the reader. The reader takes the `Due` whole when it
starts a read, and after each retry wait. What is held between two reads is then one `Due`,
bounded by the fleet. The behaviour stays as
[SRV-instance-opens-chosen-planes §9](../../adr/SRV-instance-opens-chosen-planes.md) states it:
everything heard by the time a read starts is answered by that read.

[`notify.rs`](../../../crates/fleet-server/src/postgres/notify.rs) needs no change. It hands each
notification on as it hears it.

## Acceptance criteria

- [ ] Given many notifications of the same Agent heard while a read is held, when the read ends,
  then the next read is handed that Agent once.
- [ ] Given notifications heard during a read, when the read ends, then the next read answers all
  of them. The existing tests of `follow` and `take_up` pass unchanged.
- [ ] Given that bound, when `scripts/check-traceability.sh` runs, then a test cites Q-2 for it,
  beside SRV-instance-opens-chosen-planes.

## Read first

- Touches: `crates/fleet-server/src/instance.rs`, its tests
- [`docs/SPECIFICATION.md`](../../SPECIFICATION.md), "Quality Goals", Q-2.
- ADRs: SRV-instance-opens-chosen-planes.

## Blocked by

- None (can start immediately)

## Mode

unattended: a test decides the bound, the existing tests pin the behaviour, and a revert undoes
the change. It touches nothing the harness ADR keeps with the human. Its stops:

- if two attempts leave an existing test of `follow` or `take_up` red, or need one changed, the
  session hands off with both attempts;
- a change to the *Decision* of an ADR hands off to the human.
