# Ticket: A slow download resumes past thirty minutes

## What to build

The 30-minute bound of
[PKG-signed-packages-and-delivery §47](../../adr/PKG-signed-packages-and-delivery.md) runs from
the first request of a download. A resume counts against it
([PKG-download-resumes-within-its-attempt §1](../../adr/PKG-download-resumes-within-its-attempt.md)),
so the time spent receiving the body counts too. A slow download that breaks after 30 minutes of
transfer cannot resume, and its bytes are deleted. That defeats the resume on the slow links it
was made for. Both copies do it:

- `Waits::new` sets the deadline once per attempt in `crates/fleet-agent/src/packages.rs`;
- `resume_wait` refuses a wait that would end past that deadline;
- `crates/fleet-agent/src/gateway/cache.rs` does the same for the Gateway.

The human chose this direction: the 30-minute bound counts the waits and the requests only, that
is, the time until the first byte of each answer and the backoff between resumes. The existing
pace floor guards the body: a transfer slower than the floor ends. The size bound of an artifact
keeps the whole download finite. Downloaders such as curl stop when the flow stalls, not after a
fixed total time.

The human decided on 2026-11-30 that a Client's download gets a pace floor too. A Client has only
the read timeout today, so a body that trickles just inside it could run for hours. The floor is
the Gateway's, from the same pair of constants, and a cut for the pace fails the attempt as it
fails the Gateway's fetch.

This changes the decision of PKG-download-resumes-within-its-attempt. The session proposes its
successor through `propose-adr` and waits for the human's acceptance. It does not supersede
PKG-signed-packages-and-delivery: the successor narrows how
[PKG-signed-packages-and-delivery §47](../../adr/PKG-signed-packages-and-delivery.md) counts for a
download that resumes. If the record's rules require that supersession after all, the session
hands off.

## Acceptance criteria

- [ ] Given a download that keeps to the pace floor for more than 30 minutes and then breaks, when
  it resumes, then the resume is made and the download completes.
- [ ] Given waits and requests that add up past 30 minutes, when the next resume would start, then
  the attempt ends as before.
- [ ] Given a transfer below the pace floor, when it runs, then it ends as before.
- [ ] Given a Client's download whose body stays below the pace floor past its grace, when it
  runs, then the attempt fails without a resume and leaves no file, as the Gateway's fetch does.
- [ ] Given each case, when it runs through the Client and through the Gateway, then both end
  alike, through the one loop of ticket 04.
- [ ] Given the successor is accepted, when the ticket lands, then every `Verifies:` marker and
  every citation of the superseded record moves to it.

## Read first

- Touches: `crates/fleet-agent/src/packages.rs`, `crates/fleet-agent/src/gateway/cache.rs`,
  `docs/manual/client-packages.md`, `docs/manual/client-gateway.md`
- ADRs: PKG-download-resumes-within-its-attempt,
  [PKG-signed-packages-and-delivery §47](../../adr/PKG-signed-packages-and-delivery.md).
- The proposed successor
  [PKG-resume-bound-counts-waits](../../adr/PKG-resume-bound-counts-waits.md) of
  PKG-download-resumes-within-its-attempt.

## Blocked by

- docs/plan/revision-2026-11-30/04-one-resume-loop-for-client-and-gateway.md

## Mode

with the human: the successor of PKG-download-resumes-within-its-attempt is the human's to accept.
