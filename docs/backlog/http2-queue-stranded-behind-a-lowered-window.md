# An HTTP/2 stream's queue can be stranded behind a lowered window

**Kind:** defect.

**Observed.** [SEC-writes-held-to-pace-floor §1](../adr/SEC-writes-held-to-pace-floor.md)
counts a frame held for HTTP/2 flow control as a write the floor judges. After a body ends, a
peer can still strand frames in h2's queue, outside the floor's measure:

1. The peer opens a wide stream window and a wide connection window.
2. It stops reading the socket. The writes wait, and only the socket window runs.
3. hyper hands the body's frames to h2, each within the window. The body ends.
4. The peer sends a SETTINGS frame that lowers `SETTINGS_INITIAL_WINDOW_SIZE`.
5. It reads again. h2 applies the SETTINGS before it pops the queued frames, and takes back the
   stream's capacity. The frames left in the queue wait for a window the peer need never open.

Nothing then waits on the socket, so the socket window pauses. The body window ended with the
body. The peer answers pings and holds the connection for as long as it likes.

The bound, since the cap of 2026-12-02:

- `crates/opamp/src/server/listen.rs` (`bounded`) sets hyper's `max_send_buf_size` to one
  slice, 16 KiB at the default floor. hyper's default was 400 KiB.
- hyper hands a frame while less than a slice waits, so about two slices wait per stream.
- That is about 32 KiB per stream, and about 3.2 MiB per connection at 100 streams.
- One peer that holds connections up to a listener's default cap, `DEFAULT_MAX_CONNECTIONS` of
  10 000, can strand about 32 KiB × 100 streams × 10 000 ≈ 31 GiB per listener.
- The body, its store reader and its thread are freed when the body ends. What stays is the
  queued bytes and the connection's slot.

Why the code cannot close it:

- The floor would need to know when a stream's queue drained after the body ended. hyper 1.13 and
  h2 0.4.20 give no such signal.
- h2 applies a peer's SETTINGS only once the codec has room: `poll_send` waits on
  `dst.poll_ready` in h2 0.4.20 `src/proto/settings.rs:124`.
- It applies them before it pops queued frames, in `src/proto/connection.rs`. `poll2` (`:356`)
  calls `poll_ready` (`:218`), which applies the SETTINGS. `poll` pops the streams' frames in
  `streams.poll_complete` (`:325`) only once `poll2` waits.
- The application takes back assigned capacity above the new window:
  `src/proto/streams/send.rs:564-583`.
- hyper hands a frame once `capacity() > 0`: `PipeToSendStream` in hyper 1.13.0
  `src/proto/h2/mod.rs:165` and `:237`. `capacity()` is `min(available, max_buffer_size) -
  buffered`, in h2 0.4.20 `src/proto/streams/stream.rs:275`.
- Measuring the tail at the socket instead is approximate, since other streams' bytes count too.

The human decided on 2026-12-02 to cap the queue and to record the rest here.

**Idea.** The human decides later whether this becomes a ticket. A fix becomes possible once a
hyper or h2 release gives a signal for a stream's queue after its body ended. Such a signal is a
future that resolves once the last frame is written or reset. The floor could then measure the
queue to its end.
