# SEC-writes-held-to-pace-floor: What a listener writes to a peer is held to the pace floor of what it reads, and no wait for a peer holds a thread

- **Status:** 🟢 accepted
- **Date:** 2026-12-03
- **Deciders:** Markus Brigl
- **Applies to:** every write a listener of `hivevm-transport`'s server makes to a peer: the response bodies and the listener's settings in `crates/hivevm-transport/src/server/`, and the WebSocket sends and close frames of `serve_socket` in `crates/hivevm-opamp-connect/src/server.rs`; the package download (`read_chunks`) and the `Outbound` of the Server's `Session` in `crates/fleet-server/src/agent_plane/transport.rs` and `crates/fleet-server/src/agent_plane/agent_cases.rs`; the listeners `crates/fleet-server/src/listeners/listen.rs` builds; and the `write.stalled` audit event

## Context

[SEC-tls13-bounded-input-capped-waits](SEC-tls13-bounded-input-capped-waits.md) bounds what a
listener reads from a peer. This record bounds what it writes. The specification counts a member
taken over as a peer the Server bounds, and Q-2 asks that every wait a peer can grow is capped.
Two places of the Server wait on a peer: a response body and a WebSocket send. A peer that reads
nothing makes either wait last as long as its connection.

**The package download.** The Server streams an artifact in chunks of 64 KiB. hyper takes a chunk
only when the peer takes bytes. A download that waits for its peer in a thread of tokio's
blocking pool holds that thread, the chunks it read ahead, and an open store reader. The Server's
runtime is built with tokio's defaults, so the pool holds 512 threads. Over HTTP/2 one connection
carries 100 streams
([SEC-tls13-bounded-input-capped-waits §20](SEC-tls13-bounded-input-capped-waits.md)). About six
connections would therefore take the whole pool. Then every other `spawn_blocking` of the process
waits: the password hashes of the Operator plane, the package uploads, and the reads of other
instances' commits.

The read bounds miss this wait:

- the pace floor of
  [SEC-tls13-bounded-input-capped-waits §18](SEC-tls13-bounded-input-capped-waits.md) judges what
  arrives, not what leaves;
- the connection cap of
  [SEC-tls13-bounded-input-capped-waits §19](SEC-tls13-bounded-input-capped-waits.md) bounds the
  connections, not the streams on each;
- the HTTP/2 keep-alive of
  [SEC-tls13-bounded-input-capped-waits §20](SEC-tls13-bounded-input-capped-waits.md) ends a peer
  that stops reading the socket, since its pings go unanswered too. It misses a peer that answers
  pings and keeps a stream's flow-control window at zero. It misses every HTTP/1.1 download;
- the download's rate limit of
  [SEC-tls13-bounded-input-capped-waits §26](SEC-tls13-bounded-input-capped-waits.md) bounds how
  often a member starts a download, not how many it holds at once.

**What hyper does with a body it cannot send.** hyper 1.13 polls a response body only when it has
room for the next frame:

- over HTTP/1.1, the dispatcher stops polling the body once its write buffer is full. That buffer
  holds 417 792 bytes by default (`DEFAULT_MAX_BUFFER_SIZE`);
- over HTTP/2, `PipeToSendStream` keeps the chunk it polled until the stream's window opens. It
  polls nothing else of the body meanwhile. It watches only for the peer's `RST_STREAM`.

So an error the body would yield never reaches hyper while the peer takes nothing. A bound on a
stalled response must act from outside hyper's poll. A per-chunk deadline in a thread that fills a
channel frees that thread. It leaves the chunks in the channel, since their receiver sits in the
body hyper does not poll.

**A floor alone does not free the pool.** A thread per download that waits on the peer stays held
for as long as the peer keeps any pace above a floor. At 64 KiB a minute, a download of 100 MiB
takes about 27 hours. Six connections at that pace would hold the pool for a day. A bound on the
pace limits what a stalled peer holds. Only a download that holds no thread while it waits keeps
the pool free.

**The WebSocket send.** The session loop `serve_socket` in
`crates/hivevm-opamp-connect/src/server.rs` sends each reply and each message sent unasked through
`send_framed`. It sends four close frames itself: `1001` at a shutdown, `1008` below the pace,
`1009` past the limit, and an ended outbound side's close. A peer that sends reports and reads
nothing fills its TCP receive window. Each send then waits for as long as the connection stays open.
While a send waits, the loop polls nothing else:

- the pace check of
  [SEC-tls13-bounded-input-capped-waits §18](SEC-tls13-bounded-input-capped-waits.md) stops;
- the `Guard`, which ends a session on revocation or expiry
  ([SEC-admission-bootstrap-ca-optional §32](SEC-admission-bootstrap-ca-optional.md),
  [SEC-admission-bootstrap-ca-optional §33](SEC-admission-bootstrap-ca-optional.md)), runs only
  inside `next_push`;
- `next_closing` stops, so only the drain's cut of
  [SEC-tls13-bounded-input-capped-waits §17](SEC-tls13-bounded-input-capped-waits.md) would end
  such a session.

Unbounded, such a peer keeps its place of the connection cap and stays counted as connected, and a
revoked certificate's session is never ended.

`Outbound::cut` ends a send from outside: `send_or_cut` races a send against it. The Gateway
implements `cut` and ends a downstream peer whose queue fills
([CLT-gateway-bounds-answered-downstreams §3](CLT-gateway-bounds-answered-downstreams.md)).
[API-silent-websocket-is-ended](API-silent-websocket-is-ended.md) ends a peer that falls silent,
not a send that waits. This record bounds such a send on the listeners `hivevm-transport` serves.

**A deadline does not fit a send.** The Server's message limit is 64 MiB by default. A deadline
long enough for such a message over a slow link leaves a stalled send in place for minutes. A
shorter one refuses a legitimate message. For the same reason,
[SEC-tls13-bounded-input-capped-waits §18](SEC-tls13-bounded-input-capped-waits.md)
chose a floor over a deadline per body.

**The other floors.** The Client cuts its own download below 64 KiB/s after a grace of 60 seconds
([PKG-resume-bound-counts-waits §8](PKG-resume-bound-counts-waits.md)). That floor judges the
Server's speed for the Client. The Server's floor judges the peer's, and holds for every peer of
every listener. The read floor of
[SEC-tls13-bounded-input-capped-waits §18](SEC-tls13-bounded-input-capped-waits.md),
64 KiB within every 60 seconds, is the Server's own judgement of a peer. The same floor for both
directions is one rule to state, test and reason about.

**Measures.** The listener already tells the application of each connection it answers past its
cap, with the peer address and certificate (`answering_past_the_cap`). The Server records each
refusal in its audit record, aggregated by event and peer address
([SEC-append-only-audit-record §4](SEC-append-only-audit-record.md)). The Server has no metrics of
its own. Its audit record is where a refusal is counted.

**After a close.** The endpoint sends a close frame of its own at a shutdown, below the read floor,
past the limit, and when a revocation or an expiry cuts the session. A socket dropped while the peer
still sends is reset, and the peer then reads the reset instead of the close. RFC 6455 has a
server close the connection after the closing handshake, or after a time. A peer that keeps
sending after the close would otherwise hold its connection as long as it likes.

The words "nothing has a deadline" of
[SEC-tls13-bounded-input-capped-waits §18](SEC-tls13-bounded-input-capped-waits.md)
stand beside this record, since a floor is no deadline.

## Decision

We will hold what a listener writes to a peer to the read floor of
[SEC-tls13-bounded-input-capped-waits §18](SEC-tls13-bounded-input-capped-waits.md), and end a
connection that falls below it.

1. **The write floor.**
   - The listener judges a write while the peer has bytes waiting for it. These are:
     - a frame of a response body that hyper holds, one held for HTTP/2 flow control included;
     - a WebSocket message or close frame being sent.
   - From the first such byte, the peer must take at least `MIN_PACE_BYTES` (64 KiB) within every
     `PACE_WINDOW` (60 s) of waiting.
   - A window passes only when the peer took that many bytes in it. What the peer took before the
     first such byte does not count.
   - A window with nothing left waiting has no running clock, so it is not judged.
   - Each window is measured from the end of the one before. What a window takes beyond the floor
     does not carry over.
   - A window counts only the time in which bytes wait for the peer. Its clock pauses while a
     response body waits on its own source, and runs again when the body has a frame. The source
     is the store, the disk or the handler, and the floor judges the peer.
   - A body that waits on its source before every chunk is therefore judged by the time it waits
     for its peer.
   - The floor reuses the two constants of
     [SEC-tls13-bounded-input-capped-waits §18](SEC-tls13-bounded-input-capped-waits.md).
   - No constant of its own and no configuration key sets it. `with_pace` drives both floors in a
     test.
   - The floor holds on every listener where the read floor holds, on both HTTP versions.
2. **A write below the floor ends its connection.**
   - The listener must end a connection whose response body falls below the floor. It must do so
     while hyper does not poll the body.
   - Over HTTP/2 the listener ends the whole connection, every stream on it included.
   - Ending the connection drops each body on it, the chunks each holds and each store reader.
   - The endpoint must end a WebSocket session whose send falls below the floor. It sends no
     further close frame, since the peer takes none.
3. **A download holds no thread while it waits for the peer.**
   - The Server reads an artifact one chunk of 64 KiB at a time, when the response asks for the
     next chunk.
   - A read must hold a thread of the blocking pool only while it reads that chunk from the store.
   - A response must hold at most one chunk the Server has read and hyper has not taken.
   - The store's reader stays open until the response ends.
4. **Every send of a WebSocket session races the cut.**
   - The endpoint must race every send of `serve_socket` against `Outbound::cut`. This covers each
     reply, each message sent unasked, and each close frame: `1001`, `1008`, `1009` and the close
     of an ended outbound side.
   - The Server's `Session` must implement `cut`. It resolves when its `Guard` trips on a
     revocation or an expiry.
   - The Server records that end as `next_push` records it, as event `session.ended`.
   - A revocation or an expiry therefore ends a session while a send waits.
   - A session that waits in a send at a shutdown ends by the floor or by the drain's cut, whichever
     comes first.
   - The read floor judges the peer from the end of a send, as it does after any busy turn of the
     loop.
5. **Each cut is logged and recorded.**
   - The listener logs a warning for each cut of clause 2. The warning names the peer address and
     whether a response or a WebSocket send fell below the floor.
   - The listener tells the application of each such cut, with the peer address and certificate.
     This is a setting of the listener, beside `answering_past_the_cap`.
   - The Server records each cut on its listeners as a refusal in its audit record, as event
     `write.stalled` with outcome `cut`.
   - The entry carries the peer address, the plane, and `write`: `response` or `websocket`. For a
     member it carries `host`, or `serial` and the CA role, as
     [SEC-tls13-bounded-input-capped-waits §29](SEC-tls13-bounded-input-capped-waits.md) states.
   - The entries are aggregated under
     [SEC-append-only-audit-record §4](SEC-append-only-audit-record.md). A cut never waits for its
     entry.
6. **A blocked writer is woken as finely as the floor judges.**
   - The listener must set `TCP_NOTSENT_LOWAT` on every connection it holds, to `MIN_PACE_BYTES`.
   - It sets the option where `socket2` offers it without unsafe code: on Linux.
   - A socket that refuses the option is logged at debug level and kept.
7. **After its close frame, the endpoint reads on for a bounded time.**
   - The endpoint ends its side and discards what the peer still sends.
   - It drops the socket once the peer ends its side, after `CLOSE_DRAIN_BYTES` (4 MiB), or after
     `CLOSE_DRAIN_TIME` (1 s).
   - A cut that ended the session does not shorten this drain.

**Out of scope:**

- a connection with nothing to write, such as an idle keep-alive connection, which
  [SEC-tls13-bounded-input-capped-waits §18](SEC-tls13-bounded-input-capped-waits.md) leaves alone;
- how the Gateway's own download route in `crates/fleet-agent/src/gateway/cache.rs` reads its
  cached file, which clause 3 does not bind and
  [PKG-signed-packages-and-delivery](PKG-signed-packages-and-delivery.md) decides. Its writes are
  held to the floor by clause 1, since it is served on `hivevm-transport`'s listener;
- the Gateway's refusal measure for a cut on its endpoint
  ([CLT-agent-and-gateway-measures](CLT-agent-and-gateway-measures.md));
- recording the read floor's `408` and `1008` in the audit record;
- the Client's own floor on what it downloads
  ([PKG-resume-bound-counts-waits §8](PKG-resume-bound-counts-waits.md)).

## Latitude

None.

## Alternatives considered

- **A send deadline per chunk of a download,** for example 60 seconds in the thread that fills the
  channel. It is the least code. It frees the thread only once a chunk stalls. A peer that keeps
  any pace above it holds the thread for the whole download. The chunks stay in the channel, whose
  receiver hyper does not poll. It bounds the download alone.
- **A send deadline per WebSocket message, past which the Server's `Session` cuts.** It fits
  `cut`, which starts anew with each send. A message of up to 64 MiB over a slow link needs a
  deadline of many minutes. That leaves the stall the deadline was meant to end. For the same
  reason, [SEC-tls13-bounded-input-capped-waits §18](SEC-tls13-bounded-input-capped-waits.md)
  chose a floor over a deadline per body.
- **The Client's floor of 64 KiB/s after a grace of 60 seconds for downloads.** It ends a slow
  peer sooner and holds less at once. It ties the Server's bound to one Client's policy, and to
  downloads alone. A floor that differs by route is a second rule to state and test.
- **A cap on the downloads held at once, per instance or per host.** It bounds the threads. A
  member at the floor fills it and holds back the rollouts the downloads serve. With no thread held
  while a download waits, nothing needs the cap.
- **A larger blocking pool.** It moves the number and costs a thread's stack per download held.
- **A floor on the connection's socket alone,** where the listener's stream wrapper sees writes
  wait. It covers HTTP/1.1 and a WebSocket. It misses an HTTP/2 stream whose window stays at zero,
  since no byte waits on the socket.
- **Resetting a stalled HTTP/2 stream rather than its connection.** hyper resets a stream only
  when it polls the body, and it does not poll a body whose window stays closed. Ending the
  connection is the one end the listener can reach.
- **Streaming without a thread per download, alone.** It frees the pool. A download nobody reads
  still holds its chunk, hyper's buffer and an open reader, 100 streams per connection. Clause 3
  takes it, with the floor of clause 1.
- **A configuration key for the write floor.**
  [SEC-tls13-bounded-input-capped-waits §18](SEC-tls13-bounded-input-capped-waits.md)
  keeps its floor a named constant until an installation needs another value. The write floor
  follows that rule.
- **Exempting a window in which a body waits on its own source.** It is the simplest rule. A body
  that reads each chunk on demand waits on its source before every chunk. So every window of it
  would be exempt, and a peer trickling far below the floor would never be judged.
- **No `TCP_NOTSENT_LOWAT`.** The floor would then measure what the kernel's send buffer took, not
  what the peer took. With a buffer of megabytes, a peer above the floor is cut.
- **Doing nothing.** Six HTTP/2 connections of one member take the blocking pool. A peer that
  reads nothing keeps a revoked certificate's session open.

## Sources / Prior art

- hyper 1.13.0, `src/proto/h2/mod.rs`, `PipeToSendStream::poll`: a chunk is held until the
  stream's window opens, and only `poll_reset` is watched meanwhile.
- hyper 1.13.0, `src/proto/h1/dispatch.rs`, `poll_write`: the body is polled only while
  `can_buffer_body` holds. `src/proto/h1/io.rs`: `DEFAULT_MAX_BUFFER_SIZE` is
  `8192 + 4096 * 100`.
- tokio 1.54, `runtime::Builder::max_blocking_threads`, 512 by default:
  <https://docs.rs/tokio/1.54.1/tokio/runtime/struct.Builder.html#method.max_blocking_threads>.
- `crates/hivevm-opamp-connect/src/server.rs`, `send_or_cut`, `next_cut` and the close frames of
  `serve_socket`; `crates/hivevm-transport/src/server/pace.rs`, the read floor and `FrameMeter`;
  `crates/hivevm-transport/src/server/listen.rs`, `answering_past_the_cap` and the stream wrapper
  `Counted`.
- [API-silent-websocket-is-ended](API-silent-websocket-is-ended.md), its follow-up on a blocked
  send; [CLT-gateway-bounds-answered-downstreams](CLT-gateway-bounds-answered-downstreams.md), the
  Gateway's `cut`.
- Linux, `tcp_notsent_lowat` in `Documentation/networking/ip-sysctl.rst`:
  <https://docs.kernel.org/networking/ip-sysctl.html>. In `include/net/tcp.h`,
  `tcp_stream_memory_free` wakes a writer once less than half the threshold waits unsent. In
  `net/core/stream.c`, `sk_stream_write_space` wakes it only once a third of the send buffer is
  free.
- `socket2` 0.6, `Socket::set_tcp_notsent_lowat`, offered on Linux and Android.
- RFC 6455, section 7.1.1: a server closes the TCP connection only after the closing handshake,
  or after a time (clause 7): <https://www.rfc-editor.org/rfc/rfc6455#section-7.1.1>.
- RFC 9113, section 6.9, HTTP/2 flow control: a receiver controls a stream's window:
  <https://www.rfc-editor.org/rfc/rfc9113#section-6.9>.

## Consequences

- Positive: Q-2 holds for writes. A peer holds a response or a session only while it takes 64 KiB
  a minute. Holding many costs it that bandwidth for each.
- Positive: the blocking pool stays free for the password hashes, the uploads and the reads of
  other instances' commits. A download costs a thread only while it reads from the store.
- Positive: a revoked or expired certificate's session ends while a send waits. Its place of the
  connection cap is free again.
- Negative / trade-offs: a response that stalls ends every stream of its HTTP/2 connection. A
  member whose download stalls loses its other requests on that connection and reconnects.
- Negative / trade-offs: a link slower than about 1 KiB/s cannot take a download or a large
  message. Such a link cannot take a Package at all.
- Negative / trade-offs: a stalled peer is cut only a window after its bytes first wait, a minute.
  Until then it holds its chunk, hyper's buffer and the kernel's send buffer.
- Negative / trade-offs: the listener keeps one timer for each connection with bytes waiting, since
  hyper does not poll a stalled body.
- Negative / trade-offs: without `TCP_NOTSENT_LOWAT`, the system wakes a blocked writer only once
  a third of the send buffer has drained. That buffer grows to megabytes on a fast connection. On
  Windows and macOS the listener does not set the option. There a peer that takes a little more
  than the floor may be cut when its connection's send buffer has grown, up to about 20 KiB/s.
- Negative / trade-offs: a chunk read on demand adds the latency of one read from the store to the
  download.
- Negative / trade-offs: `hivevm-transport`'s listener gains a setting for the cut's callback. It is
  an addition, not a break, under
  [DEV-ten-crates-drivers-apart §2](DEV-ten-crates-drivers-apart.md).
- Follow-ups: the Gateway's refusal measure has no reason for a write below the floor. The read
  floor's cuts reach no audit record.

## Enforcement

These tests carry `Verifies: SEC-writes-held-to-pace-floor, Q-2`:

-
  [`crates/hivevm-transport/tests/server_listen.rs`](../../crates/hivevm-transport/tests/server_listen.rs),
  against a listener whose floor `with_pace` drives short:
  - `a_response_its_peer_does_not_read_ends_with_its_connection` (clauses 1, 2). The peer speaks
    HTTP/1.1 and reads nothing of a large body.
  - `an_http2_stream_whose_window_stays_closed_ends_with_its_connection` (clauses 1, 2). The peer
    answers pings and keeps the stream's window at zero.
  - `a_response_its_peer_takes_at_the_floor_is_not_cut` (clauses 1, 6), with the socket's buffers
    as the system sizes them, on Linux;
  - `a_response_that_waits_on_its_own_source_is_not_cut` (clause 1);
  - `a_body_that_waits_on_its_source_before_each_chunk_is_judged_by_its_peer_time` (clauses 1,
    2). The peer opens an HTTP/2 stream's window far below the floor;
  - `the_last_slice_of_an_http2_body_its_peer_opens_a_byte_at_a_time_is_cut` (clauses 1, 2). A
    body of one slice is judged as every slice before the last.
-
  [`crates/hivevm-opamp-connect/tests/server_listen.rs`](../../crates/hivevm-opamp-connect/tests/server_listen.rs),
  against a listener whose floor `with_pace` drives short:
  - `a_websocket_peer_that_reads_nothing_is_cut_below_the_floor` (clauses 1, 2);
  - `a_close_frame_its_peer_does_not_take_ends_the_session_below_the_floor` (clauses 1, 2);
  - `each_cut_is_told_to_the_application_with_the_peer` (clause 5).
-
  [`crates/hivevm-transport/src/server/listen.rs`](../../crates/hivevm-transport/src/server/listen.rs):
  - `a_held_connection_is_woken_for_writing_at_the_floor` (clause 6), on Linux;
  - `an_http2_stream_whose_peer_stops_reading_queues_about_two_slices` (clauses 1, 2). A stalled
    HTTP/2 stream holds less than two slices, not hyper's default of 400 KiB.
  - `an_http2_peer_that_strands_a_response_behind_a_lowered_window_is_cut`,
    `an_http2_peer_that_ends_its_request_and_strands_the_response_is_cut` and
    `an_http2_peer_that_strands_a_response_while_it_reads_another_is_cut` (clauses 1, 2). The peer
    leaves a response's tail stranded behind a stream window it keeps closed.
  - `an_http2_peer_that_takes_the_whole_response_keeps_its_connection` and
    `a_real_http2_client_reading_above_the_floor_keeps_its_connection` (clause 1).
- [`crates/hivevm-transport/src/server/pace.rs`](../../crates/hivevm-transport/src/server/pace.rs):
  - `bytes_taken_before_a_write_waits_do_not_count_for_its_first_window` (clause 1);
  - `a_body_window_paused_after_its_end_is_judged_without_its_clock` (clause 1). A window that ran
    whole is judged on the next turn, though its body then waits on its source.
  - `a_stranded_tail_is_cut_whatever_the_peer_takes_of_another_stream` (clauses 1, 2). Each
    blocked stream is judged on its own data.
- [`crates/hivevm-opamp-connect/src/server.rs`](../../crates/hivevm-opamp-connect/src/server.rs):
  - `a_1009_close_at_decode_its_peer_does_not_take_ends_when_the_connection_is_cut` (clause 4).
-
  [`crates/hivevm-opamp-connect/tests/server_endpoint.rs`](../../crates/hivevm-opamp-connect/tests/server_endpoint.rs):
  - `a_send_blocked_on_a_peer_that_reads_nothing_ends_when_the_connection_is_cut` (clause 4);
  - `a_close_frame_blocked_on_a_peer_that_reads_nothing_ends_when_the_connection_is_cut`
    (clause 4), for each of `1001`, `1008` and `1009`.
-
  [`crates/fleet-server/src/agent_plane/transport.rs`](../../crates/fleet-server/src/agent_plane/transport.rs):
  - `a_download_its_peer_does_not_read_holds_no_blocking_thread` (clause 3). The runtime has one
    blocking thread, and a `spawn_blocking` still runs while the download waits.
  - `a_download_reads_one_chunk_ahead_of_its_peer_at_most` (clause 3).
-
  [`crates/fleet-server/src/agent_plane/agent_cases.rs`](../../crates/fleet-server/src/agent_plane/agent_cases.rs):
  - `a_session_its_guard_ended_is_cut_at_once_and_its_end_recorded_once` (clause 4).
-
  [`crates/fleet-server/src/stores/audit_log.rs`](../../crates/fleet-server/src/stores/audit_log.rs):
  - `cuts_below_the_write_floor_are_aggregated_as_refusals` (clause 5).
- [`crates/fleet-server/src/fleet.rs`](../../crates/fleet-server/src/fleet.rs):
  - `a_stalled_write_names_the_serial_and_the_cas_role_where_no_host_is_named` (clause 5).
- [`crates/fleet-server/tests/mutual_tls.rs`](../../crates/fleet-server/tests/mutual_tls.rs):
  - `a_session_blocked_in_a_send_ends_when_its_certificate_is_revoked` (clause 4);
  - `a_session_blocked_in_a_send_ends_when_its_certificate_expires` (clause 4);
  - `a_stalled_download_leaves_one_write_stalled_entry_naming_the_peer` (clause 5);
  - `a_stalled_response_on_the_operator_plane_leaves_one_entry_naming_that_plane` (clause 5). The
    instance opens both planes, and the one entry names the Operator plane.

These tests carry `Verifies: SEC-tls13-bounded-input-capped-waits, SEC-writes-held-to-pace-floor`
and decide clause 7. They live
in [`crates/hivevm-opamp-connect/src/server.rs`](../../crates/hivevm-opamp-connect/src/server.rs):

- `a_peer_that_trickles_after_the_close_is_dropped_within_the_drain_time`: the drain ends after
  its time;
- `a_peer_that_floods_after_the_close_is_dropped_after_the_drain_bytes`: the drain ends after its
  bytes;
- `a_session_ended_by_a_revocation_reads_on_after_its_1008_close`: the cut of clause 4 does not
  shorten the drain.
