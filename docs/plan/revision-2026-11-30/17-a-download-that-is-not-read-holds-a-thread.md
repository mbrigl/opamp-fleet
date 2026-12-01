# Ticket: A download its peer stops reading holds a blocking thread without a bound

## What to build

Ticket 16 reviewed the Server for what a peer grows without a cap. It found one such place on the
Agent plane: the package download.

`read_chunks` in [`transport.rs`](../../../crates/fleet-server/src/transport.rs) streams an
artifact through a channel of four chunks. A thread of tokio's blocking pool fills the channel,
one 64 KiB chunk at a time. hyper takes a chunk only when the socket takes bytes. A member that
stops reading its download, or reads it a byte a minute, therefore keeps that thread blocked in
`blocking_send`. Nothing ends the wait while the connection stays open:

- the pace floor of
  [SEC-tls13-bounded-input-capped-waits §18](../../adr/SEC-tls13-bounded-input-capped-waits.md)
  bounds what the Server reads, not what it writes;
- the HTTP/2 keep-alive of
  [SEC-tls13-bounded-input-capped-waits §20](../../adr/SEC-tls13-bounded-input-capped-waits.md)
  ends an HTTP/2 peer that stops reading the socket, since it stops answering pings too, after
  about 50 seconds. It misses an HTTP/2 peer that answers pings but keeps its flow-control window
  at zero, and every HTTP/1.1 download;
- the connection cap of
  [SEC-tls13-bounded-input-capped-waits §19](../../adr/SEC-tls13-bounded-input-capped-waits.md)
  bounds the connections, 10 000 by default;
- the download's rate limit of
  [SEC-tls13-bounded-input-capped-waits §26](../../adr/SEC-tls13-bounded-input-capped-waits.md)
  bounds how often a member starts one, not how many it holds at once.

tokio's blocking pool holds 512 threads unless the runtime states another number. A member that
holds that many downloads open takes every thread of the pool. Over HTTP/2 one connection carries
100 streams, so about six connections are enough, and the connection cap does not help. Then each
other `spawn_blocking` of the process waits: the password hashes of the Operator plane, the
package uploads, and the reads that take up other instances' commits. Past 512, each new download
queues for a thread without a bound. Each queued download holds an open file or store reader, so
the open file descriptors grow too. The download route admits members alone. But the
specification counts a member taken over as a peer the Server bounds (Strategy *Security before
convenience*, Q-2).

The fix needs a decision no ADR holds. The human chooses among, for example:

- a floor on the pace of every response body the Server writes, like the floor on the bodies it
  reads. A floor may end a download over a very slow link, which is legitimate;
- a cap on the downloads a host or a peer address holds at once;
- streaming the artifact without a blocking thread per download. This alone bounds nothing: an
  unread download still holds four chunks of 64 KiB and an open reader. With 100 streams on each
  of 10 000 connections, that is hundreds of GiB and a million readers. So this option needs one
  of the two bounds above as well.

A test then decides the bound the human chose.

## Acceptance criteria

- [ ] Given a member that stops reading a download, when the bound the human chose passes, then
  the download ends and its blocking thread is free again.
- [ ] Given that bound, when `scripts/check-traceability.sh` runs, then a test cites Q-2 for it,
  beside the marker of the ADR that decides it.

## Read first

- Touches: `crates/fleet-server/src/transport.rs`, `crates/opamp/src/server/`, their tests
- [`docs/SPECIFICATION.md`](../../SPECIFICATION.md), "Quality Goals", Q-2.
- ADRs: SEC-tls13-bounded-input-capped-waits, PKG-signed-packages-and-delivery,
  PKG-resume-bound-counts-waits.
- The proposed record that decides the bound:
  [SEC-writes-held-to-pace-floor](../../adr/SEC-writes-held-to-pace-floor.md).

## Blocked by

- None (can start immediately)

## Mode

with the human: the bound is a decision that an ADR records before any code changes.
