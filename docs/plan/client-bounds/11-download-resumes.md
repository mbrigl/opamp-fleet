# Ticket: An interrupted package download resumes by range within its attempt

## What to build

The Client and the Gateway's fetch resume a broken download with `Range: bytes=<n>-` up to five
times within one attempt. The Server's and the Gateway's download routes answer such a range with
`206`. The hash still decides at the end; a failed attempt leaves no file.

## Acceptance criteria

- [ ] Given a download whose body breaks half-way, when the Client resumes, then it receives the
      rest with a range and the artifact verifies.
- [ ] Given a `200` to a range, when the Client reads it, then it restarts the file.
- [ ] Given an attempt that fails after five resumes, when it ends, then no staging file is left.
- [ ] Given the Server's download route, when a range from an offset arrives, then it answers
      `206` with the rest, from the filesystem store and from S3; past the end, `416`.
- [ ] Given a Gateway with a cached artifact, when a range arrives, then it serves it; and its own
      fetch resumes.

## Read first

- Touches: `crates/fleet-agent/src/packages.rs`, `crates/fleet-agent/src/gateway/cache.rs`,
  `crates/fleet-agent/src/gateway/mod.rs`, `crates/fleet-server/src/transport.rs`, the blob
  store of `crates/fleet-server/src/`
- ADRs: PKG-download-resumes-within-its-attempt,
  [PKG-signed-packages-and-delivery §51](../../adr/PKG-signed-packages-and-delivery.md).
- Seam: the download tests of `packages.rs`, the transport tests of the Server, the Gateway's
  package-cache suite.

## Blocked by

- None (can start immediately)

## Mode

with the human: the tickets of this spec are worked in sequence on the one branch
`feat/client-bounds`, after the human has accepted the commit of ADRs, and land in one pull
request (the human's choice). Stop: two failed attempts at a criterion hand off with the state
written here.
