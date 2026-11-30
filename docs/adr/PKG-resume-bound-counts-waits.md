# PKG-resume-bound-counts-waits: An interrupted package download resumes by range within the same attempt, and its bound counts the waits and the requests

- **Status:** 🟡 proposed
- **Date:** 2026-11-30
- **Deciders:** Markus Brigl
- **Applies to:** the package download in `crates/fleet-agent/src/packages.rs`, the Gateway's fetch and its download route in `crates/fleet-agent/src/gateway/cache.rs` and `crates/fleet-agent/src/gateway/mod.rs`, the Server's download route in `crates/fleet-server/src/transport.rs`, the blob read in `crates/fleet-server/src/` behind it, and every document that tells an operator how a download behaves on a link that breaks
- **Supersedes:** [PKG-download-resumes-within-its-attempt](PKG-download-resumes-within-its-attempt.md)

## Context

This record restates
[PKG-download-resumes-within-its-attempt](PKG-download-resumes-within-its-attempt.md). It
changes what clause 1 counts against the bound of
[PKG-signed-packages-and-delivery §47](PKG-signed-packages-and-delivery.md), and adds clauses 7
and 8. Every other clause stands as it was, with its number.

Clause 1 counts a resume against that bound. The code sets the deadline once, at the first request
of the attempt (`Waits::new` in `crates/fleet-agent/src/packages.rs`). `resume_wait` refuses a
wait that would end past it. The Gateway's fetch in `crates/fleet-agent/src/gateway/cache.rs` does
the same. So the time spent receiving the body counts too. A slow download that breaks after 30
minutes of transfer cannot resume, and its bytes are deleted. That defeats the resume on the slow
links it was made for.

[PKG-signed-packages-and-delivery §47](PKG-signed-packages-and-delivery.md) bounds the asking of a
download. It counts the requests and the waits, and says that the bound is on asking, not on a
transfer that has begun. It predates the resume, so it does not say how a download that resumes
counts. This record narrows how that clause counts for a download that resumes, which its
predecessor brought into the bound. It does not supersede PKG-signed-packages-and-delivery, and the
human confirmed that reading on 2026-11-30:

- a download that does not resume counts exactly as before, since no body arrives before its last
  answer;
- a download that resumes counts its asking only, as that clause's last sentences say.

Once the body no longer counts, other bounds must keep it finite. Verified in code, the two copies
differ:

- the read timeout of 60 seconds
  ([PKG-signed-packages-and-delivery §51](PKG-signed-packages-and-delivery.md)) ends a transfer
  that stalls, in both;
- the Gateway's fetch also has a pace floor
  ([PKG-signed-packages-and-delivery §41](PKG-signed-packages-and-delivery.md)), which ends one
  that trickles;
- a Client's download has no pace floor. A body that trickles just inside the read timeout can take
  hours;
- `max_artifact_size_bytes` bounds the bytes, and clause 1 bounds the resumes to 5.

Downloaders such as curl stop when the flow stalls, not after a fixed total time. The human chose
to count the waits and the requests only. The human also chose to give a Client's download the
Gateway's pace floor (clause 8). Clause 51 sets no total timeout, and a floor on the pace is
none: a body that keeps the pace runs as long as it needs.

The rest of this section is the predecessor's context, unchanged.

A Client downloads a package artifact from its own Server origin, streamed to a staging file and
hashed on the way
([PKG-signed-packages-and-delivery §51](PKG-signed-packages-and-delivery.md)). A Gateway fetches
the same way into its cache
([PKG-signed-packages-and-delivery §43](PKG-signed-packages-and-delivery.md)).
The connection has a read timeout of 60 seconds and no total timeout. An artifact may be up to
1 GiB.

When the connection breaks part-way, the download fails. A failure leaves no partial file
([PKG-signed-packages-and-delivery §51](PKG-signed-packages-and-delivery.md)).
The next attempt starts from the first byte. On a link that drops every few minutes, a large
artifact never arrives, and the rollout stalls at that site. That record names range-request
resumption as a follow-up and leaves it out of its scope.

HTTP has the means: a `Range: bytes=<n>-` request, answered `206 Partial Content` with a
`Content-Range`. The hash still decides at the end
([PKG-signed-packages-and-delivery §52](PKG-signed-packages-and-delivery.md)),
so resumed bytes cannot make a host install anything the whole download would not.

This record keeps the rule of
[PKG-signed-packages-and-delivery §51](PKG-signed-packages-and-delivery.md)
that a failure leaves no partial file. The partial file lives only within one attempt, while the
attempt resumes. A reported failure still deletes it.

## Decision

We will resume an interrupted download by range within its attempt, and serve ranges on our
download routes.

1. **A download attempt resumes after a broken connection.**
   - When the body ends early or the read fails, the Client keeps the staging file and asks for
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
   staging file, as
     [PKG-signed-packages-and-delivery §51](PKG-signed-packages-and-delivery.md) decides.
5. **The Server serves one range.**
   - The Server's download route must answer a `Range: bytes=<n>-` with `206` and the rest of the
     artifact, read from the blob store at that offset.
   - It answers any other range form with `200` and the whole artifact.
   - It answers a start at or past the end with `416`.
6. **The Gateway serves and asks the same way.**
   - The Gateway's download route serves one range from a cached artifact as clause 5 says.
   - The Gateway's own fetch into its cache resumes as clauses 1 to 4 say.
7. **The bound counts the asking of the attempt.**
   - A request counts from when it is sent until the first byte of its answer arrives.
   - A wait counts whole: a wait on `Retry-After`, and the backoff before a resume.
   - Nothing else counts: not the receipt of a body, and not a Gateway's wait for a slot of its own.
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
   - The pair lies today in `crates/fleet-agent/src/gateway/cache.rs`. It moves beside the one
     resume loop when the Client and the Gateway share it. No configuration key sets it.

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
  [PKG-signed-packages-and-delivery §51](PKG-signed-packages-and-delivery.md),
  which keeps no partial file after a failure, and would supersede that record for a rarer case.
- **Resuming in the Client only.** A Server without range support answers `200`, and the resume
  degrades to a restart. The Server and the Gateway are this project's own, so they serve ranges.
- **Raising the read timeout.** A broken connection is not a slow one. The bytes already held
  are lost either way.
- **Resetting the deadline on progress.** Each byte received would start the 30 minutes anew. The
  bound would then hang on what the body does, and a few bytes between long waits would renew it.
  The human rejected it. A sum of the asking alone is one number that a test decides.
- **Raising the bound.** A longer bound moves the failure to a slower link or a larger artifact. It
  also lets a Server that only answers `503` hold a download longer. The human rejected it.
- **Superseding PKG-signed-packages-and-delivery.** Its clause 47 already bounds asking and not a
  transfer. This record narrows how it counts for a download that resumes. A successor of that
  large record would restate dozens of clauses to clarify one sentence. The human rejected it.
- **A Client's download without a pace floor.** The read timeout alone ends only a stall. A body
  that trickles just inside it holds the attempt for hours, once the body no longer counts. The
  human rejected it.
- **A cut for the pace that resumes.** The next request would meet the same slow link, five times
  over. The Gateway fails its fetch on the cut, and the Client does the same.
- **Doing nothing.** A large artifact over a link that drops does not arrive.

## Sources / Prior art

- [PKG-signed-packages-and-delivery §43](PKG-signed-packages-and-delivery.md),
  [PKG-signed-packages-and-delivery §47](PKG-signed-packages-and-delivery.md),
  [PKG-signed-packages-and-delivery §51](PKG-signed-packages-and-delivery.md),
  [PKG-signed-packages-and-delivery §52](PKG-signed-packages-and-delivery.md),
  and its follow-up.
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
- Negative / trade-offs: a Client whose link stays below 64 KiB/s now fails its downloads, as a
  Gateway on that link does. At that pace an artifact of 1 GiB takes over four hours.
- Negative / trade-offs: the Server and the Gateway parse a `Range` header, which is new input
  on the Agent plane. Each resume is one more download request, counted by the Server's rate
  limit.
- Follow-ups: keeping a partial file across attempts, if a real site needs it.

## Enforcement

These tests will carry `Verifies: PKG-resume-bound-counts-waits`. The tests of
PKG-download-resumes-within-its-attempt move to this marker:

- [`crates/fleet-agent/src/packages.rs`](../../crates/fleet-agent/src/packages.rs):
  - `a_broken_body_resumes_with_a_range_and_verifies` (clauses 1 to 3);
  - `a_200_to_a_range_restarts_the_file` (clause 2);
  - `an_attempt_that_fails_after_its_resumes_leaves_no_file` (clause 4);
  - `a_refused_resume_ends_the_attempt_with_its_reason` (clause 2).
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

The one resume loop that the Client and the Gateway are to share may move the unit tests of both
files into one place. They keep this marker where they go.

New tests with the same marker, each under a paused clock:

- [`crates/fleet-agent/src/packages.rs`](../../crates/fleet-agent/src/packages.rs):
  - `a_download_that_transfers_past_the_bound_and_breaks_still_resumes` (clauses 1, 7). The body
    keeps arriving for longer than 30 minutes, then breaks. The resume is made, and the download
    completes.
  - `waits_and_requests_past_the_bound_end_the_attempt` (clause 7). The answers' first bytes and
    the backoffs add up past 30 minutes. The next resume is not begun, and the attempt fails.
- [`crates/fleet-agent/src/gateway/cache.rs`](../../crates/fleet-agent/src/gateway/cache.rs):
  - `a_fetch_that_transfers_past_the_bound_and_breaks_still_resumes` (clauses 6, 7);
  - `a_fetch_whose_waits_and_requests_pass_the_bound_fails` (clauses 6, 7);
  - `a_fetch_below_the_pace_floor_is_cut_after_a_resume` (clauses 7, 8).

A new test with the same marker, in
[`crates/fleet-agent/src/packages.rs`](../../crates/fleet-agent/src/packages.rs), under a paused
clock: `a_download_below_the_pace_floor_fails_the_attempt_without_a_resume` (clause 8). The body
keeps under 64 KiB/s past its grace. The attempt fails with no resume request, and leaves no file.
The one resume loop may move it, with the marker.
