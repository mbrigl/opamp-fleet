# Ticket: what a certificate request proves comes from `fleet-protocol`

## What to build

The host's URI, the proofs of a renewal and of an enrolment by a bootstrap certificate, and the list
of revoked certificates a Gateway reads come from one crate with fixed examples. A host that
enrolled or renews with a Client from before this change is admitted by a Server from after it, and
the other way round.

## Acceptance criteria

- [ ] Given a fixed request with each proof, when a Server or a Gateway reads it, then it reads the
      proof as today, and the example passed against the code before the move. An ML-DSA-65 request
      is among them.
- [ ] Given a request with both proofs, a torn proof or a proof under the other's prefix, when it is
      read, then it is refused with today's message.
- [ ] Given a certificate that names a host, and one that names none, when either end reads its
      host, then the answer is the fixed example's.
- [ ] Given the fixed revocation list, when a Gateway reads it, then it holds the example's
      certificates. The body a Server writes for them is byte for byte the example. A list with a
      field the Gateway does not know is read.
- [ ] Given a crate but `fleet-protocol` whose shipped code spells a URI of a host or a proof, a
      statement's prefix or the list's path, when the structural tests run, then they fail.
- [ ] Given the fuzz targets that name the moved items, when `scripts/check-fuzz.sh` runs, then it
      passes.
- [ ] Given `fleet-core`, when the structural tests run, then `host`, `csr`, `renewal`,
      `bootstrap_proof` and `revocation_list` are gone from it and not re-exported.

## Read first

- Touches: `crates/fleet-protocol/`, `crates/fleet-core/src/host.rs` and its directory,
  `crates/fleet-core/src/csr.rs`, `crates/fleet-core/src/renewal.rs`,
  `crates/fleet-core/src/bootstrap_proof.rs`, `crates/fleet-core/src/revocation_list.rs`,
  `crates/fleet-core/tests/ml_dsa.rs`, `crates/fleet-core/tests/dependency_direction.rs`,
  `crates/fleet-agent/src/`, `crates/fleet-server/src/`, `crates/fleet-server-ha/src/`, `fuzz/`
- [SEC-admission-bootstrap-ca-optional](../../adr/SEC-admission-bootstrap-ca-optional.md),
  [SEC-enrolment-bootstrap-or-token](../../adr/SEC-enrolment-bootstrap-or-token.md) and
  [CLT-modes-and-gateway-bounds](../../adr/CLT-modes-and-gateway-bounds.md).
- Two callers tell a refusal by what it is, not by its text: `docs/CONVENTIONS.md`, "A caller tells
  errors apart by their kind, never by their text".
- The paths and links to a moved file in an accepted ADR move with it, as the spec's *Existing
  behaviour* says.
- Tickets 04 to 07 each add rows to `crates/fleet-core/tests/dependency_direction.rs`. The later one
  rebases on whichever lands first.
- `bootstrap_proof` re-exports two functions of `renewal`. Both move, and the re-export stays within
  the crate.

## Blocked by

- docs/plan/fleet-protocol-and-release/03-the-protocol-crate-with-the-floors.md

## Mode

with the human:
[DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)
runs nothing unattended. Stop after two red runs of the gate on the same cause, and hand off with
the state here.
