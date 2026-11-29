# Ticket: The Client warns before its certificate expires, and measures the time left

## What to build

The Client reports the seconds left on its client certificate as a gauge among its own measures,
and logs a warning on each renewal check once renewal is overdue.

## Acceptance criteria

- [ ] Given a Client with an offered metrics destination, when it exports, then a gauge carries the
      seconds until its certificate's end.
- [ ] Given a certificate past the renewal point by the overdue margin, when the renewal check runs,
      then a warning names the time left.
- [ ] Given a renewed certificate, when the gauge is next read, then it carries the new end.

## Read first

- Touches: `crates/fleet-agent/src/csr.rs` (`renewal_due`), `crates/fleet-agent/src/telemetry.rs`,
  `docs/manual/client.md`
- ADRs: CLT-certificate-expiry-measured (proposed with this spec),
  [CLT-agent-reports-and-measures §15](../../adr/CLT-agent-reports-and-measures.md),
  [SEC-admission-by-client-certificate §10](../../adr/SEC-admission-by-client-certificate.md).
- Seam: the telemetry module's in-process OTLP receiver.

## Blocked by

- None (can start immediately)

## Mode

with the human: the tickets of this spec are worked in sequence on the one branch
`feat/client-bounds`, after the human has reviewed the commit of ADRs, and land in one pull
request (the human's choice). Stop: two failed attempts at a criterion hand off with the state
written here.
