# CLT-certificate-expiry-measured: A Client measures how long its certificates have left and warns before they end

- **Status:** 🟡 proposed
- **Date:** 2026-11-29
- **Deciders:** Markus Brigl
- **Applies to:** the measured certificates in `crates/fleet-agent/src/telemetry.rs`, the reading of a certificate's end in `crates/fleet-agent/src/csr.rs` and `crates/fleet-agent/src/tls.rs`, the Gateway's downstream certificate in `crates/fleet-agent/src/gateway/mod.rs`, and every document that lists the metrics a Client reports or tells an operator how to watch a certificate

## Context

A Client presents a client certificate upstream. The Server issues it, and the Client renews it
at two thirds of its validity
([SEC-admission-by-client-certificate §10](SEC-admission-by-client-certificate.md)). An operator
may also provision one under `[tls]`, which the Client does not renew. A Gateway serves a
certificate of its own to the hosts behind it (`[gateway.tls]`,
[CLT-modes-and-gateway](CLT-modes-and-gateway.md)).

Renewal can stall: the Server's signer or HSM is down, a renewal is refused, or the Server never
answers the request. The Client then keeps presenting the old certificate until it ends. Today
nothing tells the operator before that:

- The Client decides renewal by reading the certificate's validity, and logs nothing while
  renewal is due but unanswered.
- None of the Client's measures
  ([CLT-agent-reports-and-measures §15](CLT-agent-reports-and-measures.md),
  [CLT-gateway-and-download-measures](CLT-gateway-and-download-measures.md)) carries a
  certificate's end.

When the client certificate ends, the host falls out of the fleet. When a Gateway's certificate
ends, every host behind it does. Either needs a person on the host. G-17 asks that the
connection be secured, and an operator needs to see its credential's end coming.

The measuring mechanism of CLT-agent-reports-and-measures §15 fits: a process-wide slot, no cost
without a metrics destination, instruments built and dropped with the meter provider.

## Decision

We will measure the seconds left on each certificate the Client presents, and warn near the end.

1. **The gauge joins the table of CLT-agent-reports-and-measures §15, under its namespace:**

   | Metric | Instrument | Unit | Attributes |
   |---|---|---|---|
   | `opamp_fleet.certificate.remaining` | gauge | `s` | `certificate.role`: `client` or `gateway` |

2. **The measured certificates.**
   - `client` is the certificate the Client presents upstream, issued or provisioned.
   - `gateway` is the certificate a Gateway serves downstream. A Client without `[gateway]`
     reports no `gateway` point.
   - The value is the certificate's end minus the time of the reading. It is negative once the
     certificate has ended.
3. **The Client reads each end when it loads or accepts the certificate.**
   - It keeps the end in memory, so a reading reads no file.
   - A renewed certificate replaces the end it keeps.
4. **The Client warns when a certificate has less than a sixth of its validity left.**
   - It checks at start and then once an hour.
   - The warning names the role, the end, and the time left.
   - For an issued certificate, a sixth left means that renewal at two thirds has not succeeded
     for half of the time since.

**Out of scope:**

- the CA certificates the Client trusts;
- showing a certificate's end in the Server's fleet view;
- a change to when the Client renews.

## Latitude

None.

## Alternatives considered

- **A warning without a metric.** It reaches the host's log, which nobody reads across a fleet.
  The gauge reaches the dashboard and an alert rule.
- **A counter of failed renewals.** It counts the cause, not the deadline. A provisioned or a
  Gateway certificate has no renewal to count.
- **The end as a timestamp gauge.** It is equally exact, and an alert rule then subtracts the
  current time. The seconds left are what the rule compares, as the Prometheus convention of
  `probe_ssl_earliest_cert_expiry` minus `time()` shows. A gauge of seconds left reads the same
  in every backend.
- **Reporting it through the Agent's health to the Server.** The Server then has to show it.
  That is a change of the fleet view, left out here.
- **Doing nothing.** A stalled renewal stays invisible until hosts fall out of the fleet.

## Sources / Prior art

- [CLT-agent-reports-and-measures §15](CLT-agent-reports-and-measures.md), the table and its
  mechanism; [CLT-gateway-and-download-measures](CLT-gateway-and-download-measures.md), the
  precedent of a record beside it.
- Prometheus `blackbox_exporter`, `probe_ssl_earliest_cert_expiry`:
  <https://github.com/prometheus/blackbox_exporter>.
- cert-manager, `certmanager_certificate_expiration_timestamp_seconds`:
  <https://cert-manager.io/docs/devops-tips/prometheus-metrics/>.
- OpenTelemetry semantic conventions, units in UCUM (`s`):
  <https://opentelemetry.io/docs/specs/semconv/general/metrics/>.

## Consequences

- Positive: an operator can alert on certificates near their end across the fleet, and a host's
  log says it before the host falls out.
- Negative / trade-offs: one more series per Client, two on a Gateway. The hourly warning repeats
  until the certificate is renewed or replaced.
- Follow-ups: a certificate's end in the fleet view.

## Enforcement

These tests will carry `Verifies: CLT-certificate-expiry-measured`:

- [`crates/fleet-agent/src/telemetry.rs`](../../crates/fleet-agent/src/telemetry.rs):
  `the_client_certificates_remaining_seconds_are_exported` (clauses 1, 2), through the in-process
  OTLP receiver the tests of CLT-agent-reports-and-measures §15 use.
- [`crates/fleet-agent/src/csr.rs`](../../crates/fleet-agent/src/csr.rs):
  - `a_certificate_with_less_than_a_sixth_left_is_warned_about` (clause 4);
  - `an_accepted_certificate_replaces_the_kept_end` (clause 3).
- [`crates/fleet-agent/src/gateway/mod.rs`](../../crates/fleet-agent/src/gateway/mod.rs):
  `a_gateway_reports_its_downstream_certificate_end` (clause 2).
