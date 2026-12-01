# CLT-gateway-counts-every-download-answer: A Client counts what its Gateway does, every download answer included, and what its downloads cost

- **Status:** 🟢 accepted
- **Date:** 2026-11-30
- **Deciders:** Markus Brigl
- **Applies to:** the counted events in `crates/fleet-agent/src/telemetry.rs`, the downstream connections, refusals and download route of a Gateway in `crates/fleet-agent/src/gateway/mod.rs` and `crates/fleet-agent/src/gateway/cache.rs`, the package download in `crates/fleet-agent/src/packages.rs` and its caller in `crates/fleet-agent/src/transport/mod.rs`, and every document that lists the metrics a Client reports
- **Supersedes:** [CLT-gateway-and-download-measures](CLT-gateway-and-download-measures.md)

## Context

[CLT-gateway-and-download-measures](CLT-gateway-and-download-measures.md) counts a Gateway's
connections, refusals and download answers, and the duration and size of every package download.
Its clause 4 counts each answer of the Gateway's download route by one of three results:
`served`, `fetching` and `refused`, the last for a `404` to an artifact not offered.

[PKG-download-resumes-within-its-attempt](PKG-download-resumes-within-its-attempt.md) then gave
the route a `Range` and two answers that clause 4 does not name. Its successor,
[PKG-resume-bound-counts-waits](PKG-resume-bound-counts-waits.md), keeps them:

- a `206` with the rest of a held artifact;
- a `416` to a range that starts past the artifact's end.

The route also answers `404` when it holds the artifact but cannot read it, its size or its
position. A review of `feat/client-bounds` found these answers counted as `served` before the
route knew its answer. The fix counts `served` once bytes go out. It leaves a `416` and a failed
read uncounted, because no result of clause 4 fits them. That breaks the clause's own sentence:
each answer is counted. The pull request named the gap for the next normalization. A
normalization changes no decision
([NUC-decisions-are-proposed-then-accepted §8](NUC-decisions-are-proposed-then-accepted.md)), so
the gap needs a successor.

[CLT-gateway-bounds-answered-downstreams](CLT-gateway-bounds-answered-downstreams.md) adds the
refusal reasons `connection_cap` and `slow_reader` to the metric this record defines. The table of
clause 1 lists four reasons and does not point there.

## Decision

We will count every answer of a Gateway's download route by one of three results, and keep
the other measures as they stand.

1. **The new events join the table of
   [CLT-agent-reports-and-measures §15](CLT-agent-reports-and-measures.md), under its
   namespace:**

   | Metric | Instrument | Unit | Attributes |
   |---|---|---|---|
   | `opamp_fleet.gateway.connections` | up-down counter | `{connection}` | none |
   | `opamp_fleet.gateway.refusals` | counter | `{refusal}` | `refusal.reason`: those of clause 3, and those other records add |
   | `opamp_fleet.gateway.downloads` | counter | `{request}` | `download.result`: `served`, `fetching` or `refused` |
   | `opamp_fleet.package.download.duration` | histogram | `s` | the Agent's three, and `download.outcome`: `ok` or `failed` |
   | `opamp_fleet.package.download.size` | counter | `By` | the Agent's three |

2. **A Gateway connection is counted while it is open.**
   - The Gateway adds one when it accepts a downstream connection past the handshake.
   - It subtracts one when that connection closes, whichever side ends it.
   - A plain-HTTP exchange is a connection for as long as the exchange runs.
3. **A refusal is counted once, by its reason.**
   - `rate_limit`: a report, an unreadable message or a download past its host's rate limit
     ([CLT-gateway-rate-limits-hosts](CLT-gateway-rate-limits-hosts.md)).
   - `revoked`: a peer whose certificate the Server's revocation list names.
   - `foreign_agent`: a report for an Agent bound to another host, or past the host's bindings.
   - `enrolment`: an enrolling peer's message that is not one plain enrolment request.
   - [CLT-gateway-bounds-answered-downstreams](CLT-gateway-bounds-answered-downstreams.md) adds
     `connection_cap` and `slow_reader`.
4. **Each answer of the Gateway's download route is counted once, by its result.**
   - `served`: the Gateway sends bytes of a held artifact, the whole with `200` or the rest with
     `206`. It counts once the response is built.
   - `fetching`: it answers `503` while it fetches the artifact.
   - `refused`: it answers anything else. These answers are:
     - a `404`, because the artifact was not offered to that host through this Gateway;
     - a `404`, because it cannot read the held artifact, its size or its position;
     - a `416`, because the range starts past the artifact's end.
   - A download refused by the rate limit counts as a refusal under clause 3, not here.
5. **A package download is measured from its first request to its verified artifact or its
   failure.**
   - The duration includes the waits a `Retry-After` asks for and the verification of the
     signature.
   - The size is the bytes received, on success and on failure.
   - A download for the Client's own Agent carries that Agent's three names.
6. **Everything else of
   [CLT-agent-reports-and-measures §15](CLT-agent-reports-and-measures.md)
   holds for the new events, with one exception for the Gateway.**
   - They are counted where they happen.
   - The instruments are built and dropped with the meter provider.
   - A download's measure costs nothing without a metrics destination.
   - The Gateway keeps its three totals in process-wide atomics, with or without a destination.
     The instruments read them when the reader collects.
   - The open connections are a level that must outlive a change of destination. The refusals and
     answers are kept the same way, so one mechanism serves the three.
   - A Client that runs no Gateway reports none of the three.

**Out of scope:**

- an answer the Gateway gives before its download route runs, such as a `503` while its
  revocation list is stale;
- a fourth result for a `416` or a failed read;
- a per-host or per-Agent attribute on the Gateway's events, whose cardinality grows with the
  fleet;
- the Gateway's upstream pool and its bindings as metrics;
- metrics of a Managed Process beyond what
  [CLT-agent-reports-and-measures §15](CLT-agent-reports-and-measures.md) samples.

## Latitude

None.

## Alternatives considered

- **A fourth result, such as `unsatisfiable`, for a `416` and a failed read.** A dashboard then
  tells a broken resume from a host that asks for what it was not offered. Each value is a series
  in an OTLP backend, and a `416` is rare: the Client asks for the bytes after the ones it holds.
  The Gateway's log names the host and the path of each `404`. The human may prefer this.
- **Leaving a `416` and a failed read uncounted, and the record as it stands.** The code then
  breaks clause 4 of a binding record, and the sum of the results undercounts the requests.
- **Counting a `206` apart from a `200`.** The bytes a resume moves are the bytes a host needed.
  The download's own size counter, clause 5, already shows the bytes.
- **The choices of the superseded record.** A per-host attribute, extending the table of
  CLT-agent-reports-and-measures in place, a size histogram, and a gauge of bound Agents stay
  declined, for the reasons
  [CLT-gateway-and-download-measures](CLT-gateway-and-download-measures.md) gives.

## Sources / Prior art

- [CLT-gateway-and-download-measures](CLT-gateway-and-download-measures.md), its clause 4, and
  the review of `feat/client-bounds` that moved the count of `served`.
- [PKG-resume-bound-counts-waits §5](PKG-resume-bound-counts-waits.md) and
  [PKG-resume-bound-counts-waits §6](PKG-resume-bound-counts-waits.md), the `206` and `416`
  answers.
- RFC 9110, sections 15.3.7 (`206 Partial Content`) and 15.5.17 (`416 Range Not Satisfiable`):
  <https://www.rfc-editor.org/rfc/rfc9110>.
- OpenTelemetry metrics, guidance on attribute cardinality:
  <https://opentelemetry.io/docs/specs/otel/metrics/supplementary-guidelines/>.

## Consequences

- Positive: the results sum to the requests the route answered. The table names where the other
  refusal reasons come from.
- Negative / trade-offs: `refused` now mixes a host asking for what it was not offered with a
  Gateway that cannot read its own cache. The log tells them apart.
- Follow-ups: the code counts a `416` and a failed read as `refused`; folding this record into
  CLT-agent-reports-and-measures at the next normalization.

## Enforcement

These tests carry `Verifies: CLT-gateway-counts-every-download-answer`:

- [`crates/fleet-agent/src/telemetry.rs`](../../crates/fleet-agent/src/telemetry.rs):
  - `gateway_and_download_measures_reach_the_destination_with_their_attributes` (clauses 1, 6).
    An in-process OTLP receiver gets each new metric with its attributes.
  - `an_unarmed_gateway_reports_nothing` (clause 1): a Client that runs no Gateway reports none of
    its three metrics.
- [`crates/fleet-agent/src/gateway/mod.rs`](../../crates/fleet-agent/src/gateway/mod.rs):
  - `a_downstream_connection_is_counted_while_it_is_open` (clause 2);
  - `each_refusal_is_counted_once_by_its_reason` (clause 3).
- [`crates/fleet-agent/src/gateway/cache.rs`](../../crates/fleet-agent/src/gateway/cache.rs):
  - `each_download_answer_is_counted_by_its_result` (clauses 3, 4);
  - a new test, `a_range_past_the_end_and_an_unreadable_artifact_count_as_refused` (clause 4).
- [`crates/fleet-agent/src/transport/mod.rs`](../../crates/fleet-agent/src/transport/mod.rs):
  `a_download_is_measured_on_success_and_on_failure` (clause 5). The transport runs the download,
  so it measures it.
