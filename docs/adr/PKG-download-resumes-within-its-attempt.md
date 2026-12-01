# PKG-download-resumes-within-its-attempt: An interrupted package download resumes by range within the same attempt

- **Status:** ⚪ superseded by PKG-resume-bound-counts-waits
- **Date:** 2026-11-29
- **Deciders:** Markus Brigl
- **Applies to:** the package download in `crates/fleet-agent/src/packages.rs`, the Gateway's fetch and its download route in `crates/fleet-agent/src/gateway/cache.rs` and `crates/fleet-agent/src/gateway/mod.rs`, the Server's download route in `crates/fleet-server/src/transport.rs`, the blob read in `crates/fleet-server/src/` behind it, and every document that tells an operator how a download behaves on a link that breaks

## Context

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
   - A resume waits as the backoff of a reconnect does, and counts against the bound of
     [PKG-signed-packages-and-delivery §47](PKG-signed-packages-and-delivery.md).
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
- `curl --continue-at -`, the common client-side resume.

## Consequences

- Positive: a large artifact arrives over a link that drops, within one attempt.
- Negative / trade-offs: the Server and the Gateway parse a `Range` header, which is new input
  on the Agent plane. Each resume is one more download request, counted by the Server's rate
  limit.
- Follow-ups: keeping a partial file across attempts, if a real site needs it.

## Enforcement

These tests will carry `Verifies: PKG-download-resumes-within-its-attempt`:

- [`crates/fleet-agent/src/packages.rs`](../../crates/fleet-agent/src/packages.rs):
  - `a_broken_body_resumes_with_a_range_and_verifies` (clauses 1 to 3);
  - `a_200_to_a_range_restarts_the_file` (clause 2);
  - `an_attempt_that_fails_after_its_resumes_leaves_no_file` (clause 4).
- [`crates/fleet-server/src/transport.rs`](../../crates/fleet-server/src/transport.rs):
  `a_range_from_an_offset_is_answered_206_with_the_rest` and `a_range_past_the_end_is_416`
  (clause 5).
- [`crates/fleet-server/src/s3.rs`](../../crates/fleet-server/src/s3.rs):
  `a_blob_reads_from_an_offset_on_the_filesystem` and `a_blob_reads_from_an_offset_on_s3`
  (clause 5, the blob read at an offset). The S3 test runs in the `s3-store` job of CI, where a
  bucket is named.
- the suite
  [`crates/fleet-agent/tests/gateway_package_cache.rs`](../../crates/fleet-agent/tests/gateway_package_cache.rs):
  `the_gateway_serves_a_range_from_its_cache` and `the_gateways_fetch_resumes` (clause 6).
