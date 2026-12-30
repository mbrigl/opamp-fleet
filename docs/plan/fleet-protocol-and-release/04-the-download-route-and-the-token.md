# Ticket: the download route and the form of an enrolment token stand once

## What to build

The Server, the Client and the Gateway take the route of an artifact, the range it is asked for and
served in, and the form `ofe1.<id>.<secret>` from `fleet-protocol`. An operator sees no difference:
the same offers, the same downloads and resumes, the same tokens and the same refusals.

## Acceptance criteria

- [ ] Given an offered package, when the Server states its URL, then the URL is the fixed example's,
      and the Server's router, the Gateway's router and the Gateway's test of an offered path take
      the route from `fleet-protocol`.
- [ ] Given a broken download, when the Client or the Gateway resumes it, then the request's range
      and the answer's `Content-Range` are written and read by `fleet-protocol`, and the tests of
      resuming pass unchanged.
- [ ] Given a token the Server issued, when a host presents it, then it is admitted as today. A
      token with a wrong prefix, another number of parts, or parts of another length is refused as
      today.
- [ ] Given a token file, when the Client reads it, then it takes and refuses what it does today,
      with the same messages, and no message holds the token.
- [ ] Given a crate but `fleet-protocol` whose shipped code spells the route or the token's prefix,
      when the structural tests run, then they fail. A help text or an error message that shows the
      form is exempt by name in the test.
- [ ] Given `fleet_core::package`, when the structural tests run, then the range items are gone from
      it and not re-exported.

## Read first

- Touches: `crates/fleet-protocol/`, `crates/fleet-core/src/package.rs`,
  `crates/fleet-core/tests/dependency_direction.rs`,
  `crates/fleet-server/src/agent_plane/transport.rs`,
  `crates/fleet-server/src/agent_plane/agent_cases.rs`,
  `crates/fleet-server/src/domain/packages.rs`, `crates/fleet-server/src/trust/enrolment_token.rs`,
  `crates/fleet-agent/src/gateway/cache.rs`, `crates/fleet-agent/src/packages/mod.rs`,
  `crates/fleet-agent/src/config/`
- [PKG-resume-bound-counts-waits §2](../../adr/PKG-resume-bound-counts-waits.md),
  [SEC-enrolment-bootstrap-or-token](../../adr/SEC-enrolment-bootstrap-or-token.md) and
  [SEC-client-secrets-kept-close](../../adr/SEC-client-secrets-kept-close.md), since a token is a
  secret and is held in a buffer wiped on drop.
- The Operator plane's routes under `/api/v1/packages/` are no part of the contract.
- The Client checks less of a token than the Server does, and takes one with an empty part. The
  shared function takes it too, and the Server goes on checking the lengths.
- Tickets 04 to 07 each add rows to `crates/fleet-core/tests/dependency_direction.rs`. The later one
  rebases on whichever lands first.

## Blocked by

- docs/plan/fleet-protocol-and-release/03-the-protocol-crate-with-the-floors.md

## Mode

with the human:
[DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)
runs nothing unattended. Stop after two red runs of the gate on the same cause, and hand off with
the state here.
