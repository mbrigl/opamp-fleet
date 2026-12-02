# Ticket: The next normalization takes up what client-bounds left in the record

## What to build

Accepted ADRs change only by supersession outside a normalization
([NUC-decisions-are-proposed-then-accepted §6](../../adr/NUC-decisions-are-proposed-then-accepted.md)).
`client-bounds` left text in the record that only a normalization restates. A normalization runs
only on the human's instruction, and it changes no decision
([NUC-decisions-are-proposed-then-accepted §8](../../adr/NUC-decisions-are-proposed-then-accepted.md)).
This ticket is its list. The notes come from the PR of #252, its spec, and the design revision of
2026-11-30.

**Merges.** Seven accepted records decide one self-update's life:
CLT-self-update-commits-via-record, CLT-self-update-deadline-server-fallback,
CLT-self-update-retry-in-record, CLT-self-update-echo-in-record,
CLT-self-update-waits-for-installs, CLT-self-update-waits-for-applies and
CLT-self-update-probation-reports-installing. Each succeeds a record this list named before, which
the ADR index maps. Their set reads as one sentence: a self-update waits for the
Supervisors and for any probation, and commits once the Server replied and its Supervisors run
again. Otherwise it rolls back at a deadline that names its cause, is retried once, and echoes its
failure across restarts. Two defects arose between them: a second offer that overwrote the marker
(self-update review, finding 2), and a retried offer that earned a second retry
(ticket 14). Ticket 05 landed CLT-self-update-state-one-record, which keeps their state in one
record and supersedes none of them. The normalization merges the eight into one record with a new
identifier. The same holds for CLT-gateway-and-download-measures, or its successor, into
CLT-agent-reports-and-measures, as that record's *Follow-ups* name.

**Follow-ups that are settled.**

- SEC-tls13-bounded-input-capped-waits names "the Client's downloader honouring `Retry-After`" as
  a follow-up. The download already waits out a `429` or `503` with `Retry-After`.
- API-silent-websocket-is-ended names a bound on a blocked send as a follow-up.
  CLT-gateway-bounds-answered-downstreams settles it for the Gateway.
  [SEC-writes-held-to-pace-floor §4](../../adr/SEC-writes-held-to-pace-floor.md) settles it for
  the Server, accepted on 2026-12-01.

**Text that disagrees with its own record or with the tree.**

- [CLT-installed-service-capped-log §21](../../adr/CLT-installed-service-capped-log.md) says that
  `tracing-appender` does the rolling. Since
  [CLT-installed-service-capped-log §20](../../adr/CLT-installed-service-capped-log.md),
  `CappedFile` rolls, and `tracing-appender` gives only the non-blocking writer. If the human
  reads this as a decision, it takes a successor instead.
- CLT-gateway-and-download-measures lists four refusal reasons.
  CLT-gateway-bounds-answered-downstreams adds `connection_cap` and `slow_reader`. The successor
  CLT-gateway-counts-every-download-answer, accepted on 2026-11-30, settles it: its table points
  to the reasons the other record adds.
- SEC-writes-held-to-pace-floor says twice that the Gateway's download route holds a thread per
  download, as the Server's did: once in *Out of scope*, once in *Follow-ups*. It does not. The
  route reads its cached file through `tokio::fs::File`, one blocking read per chunk the response
  asks for. The test `a_download_its_peer_does_not_read_holds_no_blocking_thread` in
  `crates/fleet-agent/src/gateway/cache.rs` decides it. The normalization drops both statements.
- SEC-writes-held-to-pace-floor's *Consequences* cite the second clause of
  DEV-six-crates-tokio-axum-zeroize. That record is superseded by
  DEV-six-crates-tokio-axum-socket2, whose
  [DEV-six-crates-tokio-axum-socket2 §2](../../adr/DEV-six-crates-tokio-axum-socket2.md) says
  the same. The normalization cites the successor.
- 86 records write "clause N" where a linked `§N` is the form.
- CLT-self-update-state-one-record's *Enforcement* names
  `the_end_of_a_probation_leaves_its_outcome_and_no_probation` "in place of"
  `a_marker_left_beside_its_outcome_is_reported_once`. That test still stands in
  `crates/fleet-agent/src/update/installer.rs`. The normalization states which of the two the
  record names (design revision of 2026-12-02).
- CLT-self-update-commits-via-record opens its *Decision* with one sentence of 58 words. The
  merge of the self-update records restates it in sentences of 25 words or fewer.
- Two records name `Role: toolchain`: DEV-six-crates-tokio-axum, superseded, and its successor.
  The normalization deletes the superseded one.

**Tests that no Enforcement names.** Each carries a `Verifies:` marker of a record whose
*Enforcement* does not list it:

- `the_archive_key_is_redacted_in_debug` in `crates/fleet-agent/src/config.rs`;
- the tests of the macOS purge's wait in `crates/fleet-agent/src/service/manager.rs`;
- `a_tls_connection_past_the_rate_that_sends_the_http2_preface_is_closed` and
  `a_plain_connection_past_the_rate_that_sends_the_http2_preface_is_closed` in
  `crates/opamp/tests/server_listen.rs`;
- tests ticket 16 added to `crates/opamp/tests/server_listen.rs`, each citing
  SEC-tls13-bounded-input-capped-waits:
  - `a_websocket_session_holds_its_place_of_the_cap`;
  - `an_http2_peer_is_offered_a_hundred_streams_at_most`. The record's *Enforcement* says that
    the workspace has no HTTP/2 client. This test writes the frames by hand;
- tests ticket 17 and 19 added beside those SEC-writes-held-to-pace-floor names:
  - `cuts_below_the_write_floor_are_aggregated_as_refusals` in
    `crates/fleet-server/src/audit_log.rs`;
  - `a_session_its_guard_ended_is_cut_at_once_and_its_end_recorded_once` in
    `crates/fleet-server/src/agent_cases.rs`;
  - `a_stalled_write_names_the_serial_and_the_cas_role_where_no_host_is_named` in
    `crates/fleet-server/src/fleet.rs`;
  - `a_download_its_peer_does_not_read_holds_no_blocking_thread` in
    `crates/fleet-agent/src/gateway/cache.rs`, which cites PKG-signed-packages-and-delivery and
    Q-2, since the Gateway's route is outside SEC-writes-held-to-pace-floor;
- `a_stalled_response_on_the_operator_plane_leaves_one_entry_naming_that_plane` in
  `crates/fleet-server/tests/mutual_tls.rs`, which ticket 06 of the revision of 2026-12-02 added.
  It cites SEC-writes-held-to-pace-floor and Q-2;
- tests ticket 08 of the revision of 2026-12-02 added, each citing SEC-writes-held-to-pace-floor:
  - `the_last_slice_of_an_http2_body_its_peer_opens_a_byte_at_a_time_is_cut` in
    `crates/opamp/tests/server_listen.rs`, with Q-2;
  - `a_session_ended_by_a_revocation_reads_on_after_its_1008_close` in
    `crates/opamp/src/server.rs`, with SEC-tls13-bounded-input-capped-waits;
  - `a_1009_close_at_decode_its_peer_does_not_take_ends_when_the_connection_is_cut` in
    `crates/opamp/src/server.rs`, with Q-2;
  - `a_body_window_paused_after_its_end_is_judged_without_its_clock` in
    `crates/opamp/src/server/pace.rs`, with Q-2;
  - `an_http2_stream_whose_peer_stops_reading_queues_about_two_slices` in
    `crates/opamp/src/server/listen.rs`, with Q-2, from the review's follow-up;
- `the_client_binary_records_a_panic_of_its_own` in `crates/fleet-agent/tests/panic_hook.rs`,
  which cites CLT-panic-ends-the-client;
- `an_http2_peer_that_answers_no_ping_is_dropped` in `crates/opamp/src/server/listen.rs`, which
  ticket 18 added. It decides the keep-alive of
  [SEC-tls13-bounded-input-capped-waits §20](../../adr/SEC-tls13-bounded-input-capped-waits.md),
  which that record's *Enforcement* counts as not mechanically decidable.

**Criteria the records do not cite.** On 2026-11-30 the human added a sentence to Q-2. Tests now
carry `Verifies: Q-2` beside the marker of their record, and ticket 16 marks more. Every record
whose tests carry `Verifies: Q-2` at normalization time is restated. It names Q-2 in its *Context*
and lists the marker in its *Enforcement*. Among them:

- SEC-tls13-bounded-input-capped-waits;
- CLT-gateway-bounds-answered-downstreams;
- CLT-modes-and-gateway;
- API-silent-websocket-is-ended;
- SEC-admission-by-client-certificate;
- SEC-append-only-audit-record;
- SEC-bootstrap-certificates-and-enrolment;
- SRV-fleet-record-agents-hosts;
- SRV-instance-opens-chosen-planes;
- SRV-state-stores-contract-pair;
- PKG-signed-packages-and-delivery.

Ticket 16 marked one test with Q-2 alone, since no record decides its cap. The normalization
names the cap in the record that holds the code, or leaves it to Q-2:
`the_plain_http_peers_remembered_as_recorded_are_bounded` in
`crates/fleet-server/src/agent_cases.rs`.

The human decided on 2026-11-30 that the normalization runs after the tickets that supersede the
records it merges.

## Acceptance criteria

- [ ] Given the human's instruction to normalize, when the normalization runs, then each item
  above is restated, merged, or named in its hand-off with the reason it was left.
- [ ] Given the normalized record, when `scripts/check-traceability.sh` runs, then each test above
  is named by the *Enforcement* of the record it cites.

## Read first

- Touches: `docs/adr/`, `docs/adr/README.md`, the `Verifies:` markers the merges move
- The `normalize` skill, and each record named above, in full.

## Blocked by

- None: the tickets it waited for have merged.

## Mode

with the human: the work starts once the human instructs a normalization, which runs only on
that instruction.
