# PKG-resume-bound-counts-waits: An interrupted package download resumes by range within the same attempt, and its bound counts the waits and the requests

- **Status:** 🟢 accepted
- **Date:** 2026-11-30
- **Deciders:** Markus Brigl
- **Applies to:** the package download in `crates/fleet-agent/src/packages.rs`, the Gateway's fetch and its download route in `crates/fleet-agent/src/gateway/cache.rs` and `crates/fleet-agent/src/gateway/mod.rs`, the Server's download route in `crates/fleet-server/src/transport.rs`, the blob read in `crates/fleet-server/src/` behind it, and every document that tells an operator how a download behaves on a link that breaks

## Context

A Client downloads a package artifact from its own Server origin, streamed to a staging file and
hashed on the way
([PKG-signed-packages-and-delivery §51](PKG-signed-packages-and-delivery.md)). A Gateway fetches
the same way into its cache
([PKG-signed-packages-and-delivery §43](PKG-signed-packages-and-delivery.md)). The connection
has a read timeout of 60 seconds and no total timeout. An artifact may be up to 1 GiB.

Without a resume, a connection that breaks part-way fails the download. A failure leaves no
partial file ([PKG-signed-packages-and-delivery §51](PKG-signed-packages-and-delivery.md)), so
the next attempt starts from the first byte. On a link that drops every few minutes, a large
artifact never arrives, and the rollout stalls at that site.

HTTP has the means: a `Range: bytes=<n>-` request, answered `206 Partial Content` with a
`Content-Range`. The hash still decides at the end
([PKG-signed-packages-and-delivery §52](PKG-signed-packages-and-delivery.md)), so resumed bytes
cannot make a host install anything the whole download would not. The partial file lives only
within one attempt, while the attempt resumes. A reported failure still deletes it, so the rule
of [PKG-signed-packages-and-delivery §51](PKG-signed-packages-and-delivery.md) that a failure
leaves no partial file holds.

[PKG-signed-packages-and-delivery §47](PKG-signed-packages-and-delivery.md) bounds the asking of
a download at 30 minutes. It counts the requests and the waits, and says that the bound is on
asking, not on a transfer that has begun. It does not say how a download that resumes counts.
Counted from the first request of the attempt, the time spent receiving the body would count
too. A slow download that breaks after 30 minutes of transfer could then not resume, and its
bytes would be deleted. That would defeat the resume on the slow links it is made for.

This record narrows how that clause counts for a download that resumes. It does not supersede
PKG-signed-packages-and-delivery, and the human confirmed that reading on 2026-11-30:

- a download that does not resume counts exactly as that clause says, since no body arrives
  before its last answer;
- a download that resumes counts its asking only, as that clause's last sentences say.

Once the body no longer counts, other bounds keep it finite:

- the read timeout of 60 seconds
  ([PKG-signed-packages-and-delivery §51](PKG-signed-packages-and-delivery.md)) ends a transfer
  that stalls;
- the pace floor of the Gateway's fetch
  ([PKG-signed-packages-and-delivery §41](PKG-signed-packages-and-delivery.md)) ends one that
  trickles, and clause 8 gives a Client's download the same floor;
- `max_artifact_size_bytes` bounds the bytes, and clause 1 bounds the resumes to 5.

Downloaders such as curl stop when the flow stalls, not after a fixed total time. The human chose
to count the waits and the requests only, and to give a Client's download the Gateway's pace
floor (clause 8).
[PKG-signed-packages-and-delivery §51](PKG-signed-packages-and-delivery.md) sets no total
timeout, and a floor on the pace is none: a body that keeps the pace runs as long as it needs.

## Decision

We will resume an interrupted download by range within its attempt, and serve ranges on our
download routes.

1. **A download attempt resumes after a broken connection.**
   - When the body ends early or the read fails, the Client keeps the staging file. It asks for
     the rest with `Range: bytes=<bytes held>-`.
   - It resumes at most 5 times in one attempt.
   - A resume waits as the backoff of a reconnect does.
   - Its wait and its request count against the bound of
     [PKG-signed-packages-and-delivery §47](PKG-signed-packages-and-delivery.md), as clause 7
     counts it.
2. **Only a matching `206` continues the file.**
   - The Client appends the body only when the answer is `206` and its `Content-Range` starts at
     the bytes held and ends at the artifact's size.
   - On a `200` the Client truncates the file and takes the whole body.
   - Any other answer ends the attempt as a failure.
3. **The hash decides at the end.** The Client hashes the whole staging file, resumed bytes
   included, and verifies it as before.
4. **A failure leaves no partial file.** An attempt that fails, after its resumes, deletes the
   staging file, as [PKG-signed-packages-and-delivery §51](PKG-signed-packages-and-delivery.md)
   decides.
5. **The Server serves one range.**
   - The Server's download route must answer a `Range: bytes=<n>-` with `206` and the rest of the
     artifact. It reads the rest from the blob store at that offset.
   - It answers any other range form with `200` and the whole artifact.
   - It answers a start at or past the end with `416`.
6. **The Gateway serves and asks the same way.**
   - The Gateway's download route serves one range from a cached artifact as clause 5 says.
   - The Gateway's own fetch into its cache resumes as clauses 1 to 4 say.
7. **The bound counts the asking of the attempt.**
   - A request counts from when it is sent until the first byte of its answer arrives.
   - A wait counts whole: a wait on `Retry-After`, and the backoff before a resume.
   - Nothing else counts: not the receipt of a body, and not a Gateway's wait for a slot of its
     own.
   - A wait that would end past 30 minutes so counted is not begun, and the attempt fails.
   - The read timeout of
     [PKG-signed-packages-and-delivery §51](PKG-signed-packages-and-delivery.md) and the pace
     floor of clause 8 bound the body.
8. **A Client's download keeps the Gateway's pace floor.**
   - Each answer's body must keep the pace that
     [PKG-signed-packages-and-delivery §41](PKG-signed-packages-and-delivery.md) sets for the
     Gateway's fetch.
   - After a grace of 60 seconds from the answer, the body must average at least 64 KiB/s since
     then.
   - The Client must cut the body at the first chunk that finds it below that pace.
   - A cut for the pace fails the attempt, as it fails the Gateway's fetch. It earns no resume,
     and the staging file goes as clause 4 says.
   - The floor and its grace are one pair of named constants, `PACE_FLOOR_BYTES_PER_SEC` and
     `PACE_GRACE`. Both the Client and the Gateway must read that one pair.
   - The pair lies beside the one resume loop that the Client and the Gateway share, in
     `crates/fleet-agent/src/packages.rs`. No configuration key sets it.

**Out of scope:**

- keeping a partial file across attempts or restarts, which
  [PKG-signed-packages-and-delivery §51](PKG-signed-packages-and-delivery.md) forbids;
- several ranges in one request, and `If-Range`, which the hash makes unnecessary;
- range requests from an origin other than the Client's own Server.

## Latitude

None.

## Alternatives considered

- **Keeping the partial file across attempts and restarts.** It saves more on a host that
  restarts mid-download. It contradicts
  [PKG-signed-packages-and-delivery §51](PKG-signed-packages-and-delivery.md), which keeps no
  partial file after a failure, and would supersede that record for a rarer case.
- **Resuming in the Client only.** A Server without range support answers `200`, and the resume
  degrades to a restart. The Server and the Gateway are this project's own, so they serve ranges.
- **Raising the read timeout.** A broken connection is not a slow one. The bytes already held
  are lost either way.
- **Counting the bound from the first request of the attempt, the body's receipt included.** The
  deadline is set once and a resume that would wait past it is refused. A slow download that
  breaks after 30 minutes of transfer cannot resume, and its bytes are deleted. It defeats the
  resume on the slow links it is made for.
- **Resetting the deadline on progress.** Each byte received would start the 30 minutes anew. The
  bound would then hang on what the body does, and a few bytes between long waits would renew it.
  The human rejected it. A sum of the asking alone is one number that a test decides.
- **Raising the bound.** A longer bound moves the failure to a slower link or a larger artifact. It
  also lets a Server that only answers `503` hold a download longer. The human rejected it.
- **Superseding PKG-signed-packages-and-delivery.**
  [PKG-signed-packages-and-delivery §47](PKG-signed-packages-and-delivery.md) already bounds
  asking and not a transfer. This record narrows how it counts for a download that resumes. A
  successor of that large record would restate dozens of clauses to clarify one sentence. The
  human rejected it.
- **A Client's download without a pace floor.** The read timeout alone ends only a stall. A body
  that trickles just inside it holds the attempt for hours, once the body no longer counts. The
  human rejected it.
- **A cut for the pace that resumes.** The next request would meet the same slow link, five times
  over. The Gateway fails its fetch on the cut, and the Client does the same.
- **Doing nothing.** A large artifact over a link that drops does not arrive.

## Sources / Prior art

- [PKG-signed-packages-and-delivery §43](PKG-signed-packages-and-delivery.md),
  [PKG-signed-packages-and-delivery §47](PKG-signed-packages-and-delivery.md),
  [PKG-signed-packages-and-delivery §51](PKG-signed-packages-and-delivery.md) and
  [PKG-signed-packages-and-delivery §52](PKG-signed-packages-and-delivery.md).
- RFC 9110, HTTP Semantics, section 14, Range Requests:
  <https://www.rfc-editor.org/rfc/rfc9110#section-14>.
- `object_store`, `GetOptions::range`, the range read of the blob store:
  <https://docs.rs/object_store/latest/object_store/struct.GetOptions.html>.
- `curl --continue-at -`, the common client-side resume. curl's `--speed-limit` and
  `--speed-time` end a transfer that falls below a pace, which is how it stops a stalled flow.
- The network review of the branch `feat/client-bounds`, which found the bound counting the body.

## Consequences

- Positive: a large artifact arrives over a link that drops, within one attempt.
- Positive: a slow download that breaks after 30 minutes of transfer still resumes.
- Negative / trade-offs: one attempt has no bound on its total time. A slow link that breaks five
  times takes as long as its transfer takes. The read timeout, the pace floor of clause 8 and the
  size bound keep it finite.
- Negative / trade-offs: a Client whose link stays below 64 KiB/s fails its downloads, as a
  Gateway on that link does. At that pace an artifact of 1 GiB takes over four hours.
- Negative / trade-offs: the Server and the Gateway parse a `Range` header, which is new input
  on the Agent plane. Each resume is one more download request, counted by the Server's rate
  limit.
- Follow-ups: keeping a partial file across attempts, if a real site needs it.

## Enforcement

These tests carry `Verifies: PKG-resume-bound-counts-waits`:

- [`crates/fleet-agent/src/packages.rs`](../../crates/fleet-agent/src/packages.rs):
  - `a_broken_body_resumes_with_a_range_and_verifies` (clauses 1 to 3);
  - `a_200_to_a_range_restarts_the_file` (clause 2);
  - `an_attempt_that_fails_after_its_resumes_leaves_no_file` (clause 4);
  - `a_refused_resume_ends_the_attempt_with_its_reason` (clause 2);
  - `the_one_loop_ends_each_answer_to_a_resume_as_decided` (clauses 2, 6). The loop the Client's
    download and the Gateway's fetch both run ends each answer to a resume as clause 2 says.
- [`crates/fleet-agent/src/gateway/cache.rs`](../../crates/fleet-agent/src/gateway/cache.rs):
  - `a_failed_fetch_resume_holds_nothing_and_leaves_no_file` (clause 6);
  - `a_200_to_a_resume_restarts_the_fetch` (clause 6);
  - `a_restart_longer_than_the_first_answer_fails_the_fetch` (clause 6);
  - `a_refused_fetch_resume_ends_the_fetch_with_its_reason` (clause 6).
- [`crates/fleet-server/src/transport.rs`](../../crates/fleet-server/src/transport.rs):
  `a_range_from_an_offset_is_answered_206_with_the_rest` and `a_range_past_the_end_is_416`
  (clause 5).
- [`crates/fleet-server/src/s3.rs`](../../crates/fleet-server/src/s3.rs):
  `a_blob_reads_from_an_offset_on_the_filesystem` and `a_blob_reads_from_an_offset_on_s3`
  (clause 5, the blob read at an offset). The S3 test runs in the `s3-store` job of CI, where a
  bucket is named.
- The suite
  [`crates/fleet-agent/tests/gateway_package_cache.rs`](../../crates/fleet-agent/tests/gateway_package_cache.rs):
  `the_gateway_serves_a_range_from_its_cache` and `the_gateways_fetch_resumes` (clause 6).

These tests carry the same marker and run under a paused clock:

- [`crates/fleet-agent/src/packages.rs`](../../crates/fleet-agent/src/packages.rs):
  - `a_download_that_transfers_past_the_bound_and_breaks_still_resumes` (clauses 1, 7). The body
    keeps arriving for longer than 30 minutes, then breaks. The resume is made, and the download
    completes.
  - `waits_and_requests_past_the_bound_end_the_attempt` (clause 7). The answers' first bytes and
    the backoffs add up past 30 minutes. The next resume is not begun, and the attempt fails.
  - `a_download_below_the_pace_floor_fails_the_attempt_without_a_resume` (clause 8). The body
    keeps under 64 KiB/s past its grace. The attempt fails with no resume request, and leaves no
    file.
- [`crates/fleet-agent/src/gateway/cache.rs`](../../crates/fleet-agent/src/gateway/cache.rs):
  - `a_fetch_that_transfers_past_the_bound_and_breaks_still_resumes` (clauses 6, 7);
  - `a_fetch_whose_waits_and_requests_pass_the_bound_fails` (clauses 6, 7);
  - `a_fetch_that_waits_past_the_bound_for_a_slot_still_resumes` (clauses 6, 7). The wait for a
    slot of the Gateway's own does not count against the bound;
  - `a_fetch_below_the_pace_floor_is_cut_after_a_resume` (clauses 7, 8).

A test that moves with the one resume loop keeps this marker where it goes.
