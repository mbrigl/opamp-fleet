# CLT-gateway-and-download-measures: A Client counts what its Gateway does and what its downloads cost

- **Status:** ⚪ superseded by CLT-gateway-counts-every-download-answer
- **Date:** 2026-11-29
- **Deciders:** Markus Brigl
- **Applies to:** the counted events in `crates/fleet-agent/src/telemetry.rs`, the downstream connections, refusals and download route of a Gateway in `crates/fleet-agent/src/gateway/mod.rs` and `crates/fleet-agent/src/gateway/cache.rs`, the package download in `crates/fleet-agent/src/packages.rs` and its caller in `crates/fleet-agent/src/transport/mod.rs`, and every document that lists the metrics a Client reports

## Context

[CLT-agent-reports-and-measures §15](CLT-agent-reports-and-measures.md) decides the metrics a
Client reports: process levels per Agent, and five events the Client counts. Its table is the
vocabulary an operator's dashboard reads. Two parts of the Client count nothing:

- **The Gateway** ([CLT-modes-and-gateway](CLT-modes-and-gateway.md)). It runs in the Client's
  process, beside the Client's own Agent. Its process levels are the Client's. An operator sees
  neither how many downstream connections it carries, nor what it refuses, nor whether its
  package cache serves a rollout. G-15 asks a Gateway to scale connections, and nothing shows that
  it does.
- **A package download** ([PKG-signed-packages-and-delivery](PKG-signed-packages-and-delivery.md)).
  Its span records how long it took. A span is sampled, kept briefly, and read one at a time. A
  slow link across a fleet shows in a histogram, not in a trace.

The counting mechanism of CLT-agent-reports-and-measures §15 already fits:

- one process-wide slot, so an event is counted where it happens;
- no cost without a metrics destination;
- instruments built and dropped with the meter provider.

The Gateway's events have no Agent: they are the Client's own, as the connection's are. A download
has an Agent, the one whose package it fetches.

## Decision

We will count a Gateway's connections, refusals and download answers, and the duration and size
of every package download, beside the events of
[CLT-agent-reports-and-measures §15](CLT-agent-reports-and-measures.md).

1. **The new events join the table of CLT-agent-reports-and-measures §15, under its namespace:**

   | Metric | Instrument | Unit | Attributes |
   |---|---|---|---|
   | `opamp_fleet.gateway.connections` | up-down counter | `{connection}` | none |
   | `opamp_fleet.gateway.refusals` | counter | `{refusal}` | `refusal.reason`: `rate_limit`, `revoked`, `foreign_agent` or `enrolment` |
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
4. **Each answer of the Gateway's download route is counted by its result.**
   - `served`: the Gateway sends a held artifact.
   - `fetching`: it answers `503` while it fetches the artifact.
   - `refused`: it answers `404`, because the artifact was not offered to that host through this
     Gateway.
   - A download refused by the rate limit counts as a refusal under clause 3, not here.
5. **A package download is measured from its first request to its verified artifact or its
   failure.**
   - The duration includes the waits a `Retry-After` asks for and the verification of the
     signature.
   - The size is the bytes received, on success and on failure.
   - A download for the Client's own Agent carries that Agent's three names.
6. **Everything else of CLT-agent-reports-and-measures §15 holds for the new events, with one
   exception for the Gateway.**
   - They are counted where they happen.
   - The instruments are built and dropped with the meter provider.
   - A download's measure costs nothing without a metrics destination.
   - The Gateway keeps its three totals in process-wide atomics, with or without a destination.
     The instruments read them when the reader collects.
   - The open connections are a level that must outlive a change of destination. The refusals and
     answers are kept the same way, so one mechanism serves the three.
   - A Client that runs no Gateway reports none of the three.

**Out of scope:**

- a per-host or per-Agent attribute on the Gateway's events, whose cardinality grows with the
  fleet;
- the Gateway's upstream pool and its bindings as metrics;
- the size of the Gateway's package cache on disk;
- metrics of a Managed Process beyond what CLT-agent-reports-and-measures §15 samples.

## Latitude

None.

## Alternatives considered

- **A per-host attribute on the Gateway's refusals.** It names the misconfigured host at once.
  Its cardinality is the number of hosts behind the Gateway, up to thousands, and an OTLP backend
  charges by series. The Gateway's log already names the host of a refusal, once per minute
  ([CLT-gateway-rate-limits-hosts](CLT-gateway-rate-limits-hosts.md)).
- **Superseding CLT-agent-reports-and-measures to extend its table.** The new events change none
  of its clauses. A record of 1 100 lines restated for five table rows costs more than an ADR
  beside it. The next normalization folds the two.
- **Download size as a histogram.** It gives the distribution of artifact sizes, which the Server
  already knows. A counter gives the bytes a host or a rollout moved, which nothing else gives.
- **A gauge of the Gateway's bound Agents instead of connections.** Bindings outlive connections
  across restarts ([CLT-modes-and-gateway](CLT-modes-and-gateway.md)). A gauge of them measures
  the store, not the load.

## Sources / Prior art

- OpenTelemetry metrics API, instrument kinds and the guidance on attribute cardinality:
  <https://opentelemetry.io/docs/specs/otel/metrics/api/>,
  <https://opentelemetry.io/docs/specs/otel/metrics/supplementary-guidelines/>.
- OpenTelemetry semantic conventions for HTTP server metrics, the model of an up-down counter of
  active requests (`http.server.active_requests`):
  <https://opentelemetry.io/docs/specs/semconv/http/http-metrics/>.
- The units `{…}` and `By` follow the UCUM annotations the semantic conventions use.

## Consequences

- Positive: an operator sees a Gateway's load, its refusals by reason, and its cache's effect on a
  rollout. A slow download link shows as a distribution before a rollout stalls.
- Negative / trade-offs: five more names of this project's own, under the caveat of
  CLT-agent-reports-and-measures §15: no semantic convention covers them. The Gateway counts its
  refusals in two places, the log and the
  metric.
- Follow-ups: the size of the package cache on disk as a metric; folding this record into
  CLT-agent-reports-and-measures at the next normalization.

## Enforcement

These tests carry `Verifies: CLT-gateway-and-download-measures`:

- [`crates/fleet-agent/src/telemetry.rs`](../../crates/fleet-agent/src/telemetry.rs):
  - `gateway_and_download_measures_reach_the_destination_with_their_attributes` (clauses 1, 6).
    An in-process OTLP receiver gets each new metric with its attributes.
  - `an_unarmed_gateway_reports_nothing` (clause 1): a Client that runs no Gateway reports none of
    its three metrics.
- [`crates/fleet-agent/src/gateway/mod.rs`](../../crates/fleet-agent/src/gateway/mod.rs):
  - `a_downstream_connection_is_counted_while_it_is_open` (clause 2);
  - `each_refusal_is_counted_once_by_its_reason` (clause 3).
- [`crates/fleet-agent/src/gateway/cache.rs`](../../crates/fleet-agent/src/gateway/cache.rs):
  `each_download_answer_is_counted_by_its_result` (clauses 3, 4).
- [`crates/fleet-agent/src/transport/mod.rs`](../../crates/fleet-agent/src/transport/mod.rs):
  `a_download_is_measured_on_success_and_on_failure` (clause 5). The transport runs the download,
  so it measures it.
