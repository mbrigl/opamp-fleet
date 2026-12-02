# Ticket: The write floor's known gaps are closed or decided

## What to build

The pull request of #258 lists gaps in the write floor of
[SEC-writes-held-to-pace-floor](../../adr/SEC-writes-held-to-pace-floor.md). None of them is a
ticket or a backlog entry.

1. **The last slice of an HTTP/2 body.** At most 16 KiB per stream escapes the body measure. It
   escapes once the peer opens its window by a byte.
   [SEC-writes-held-to-pace-floor §1](../../adr/SEC-writes-held-to-pace-floor.md) counts a frame
   held for HTTP/2 flow control. The code departs from that clause.
2. **A revoked or expired session's cut skips the close drain.** A Windows peer that still sends
   then sees a reset instead of `1008`. No clause asks for the drain there.
3. **The `1009` close at decode** is raced against the cut, and no test decides it.
4. **A paused window past its clock.** A body window paused on its source after its clock passed
   is judged only when the clock next runs. The review of part A named this race (note 14).

For item 1, `docs/CONVENTIONS.md` says a departure waits for its successor, never for a
normalization. The session either holds the slice to the floor, or proposes a successor that
narrows the clause. The human picks. Items 2 to 4 are fixed with a test each, or named in the
hand-off with the reason they stay.

## Acceptance criteria

- [ ] Given an HTTP/2 peer that opens its window by one byte at a time below the floor, when the
  body's last slice waits, then the connection is cut, or a proposed successor says why not.
- [ ] Given a session ended by a revocation on a peer that still sends, when the cut runs, then
  the peer reads `1008`, or the hand-off names the reason it does not.
- [ ] Given a message past the limit while a send waits, when the endpoint decodes it, then a test
  decides that `1009` goes out or the cut wins.

## Read first

- Touches: `crates/opamp/src/server.rs`, `crates/opamp/src/server/pace.rs`,
  `crates/opamp/src/server/listen.rs`, `crates/opamp/tests/server_listen.rs`,
  `crates/opamp/tests/server_endpoint.rs`
- [SEC-writes-held-to-pace-floor](../../adr/SEC-writes-held-to-pace-floor.md), in full.
- `docs/CONVENTIONS.md`, "A test asks only what every platform its crate's CI runs on gives".

## Blocked by

- None (can start immediately)

## Mode

with the human: item 1 is a choice between code and a successor record, which the human makes.
The tests of items 2 and 3 run on macOS and Windows in CI, which needs a push on the human's
instruction.
