# Ticket: a certificate's end comes from hivevm-pki, and the line pki status prints from fleet-protocol

## What to build

The Server's and the tool's `pki status`, and the running Server's warning, judge a certificate's
end by the rule of `hivevm-pki` behind its `ending` feature, with the days of the warning handed in
by the program. The line `pki status` prints, and its exit code, stand in
`fleet_protocol::pki_status`, with a fixed example. This closes the one item of the contract that
step 1 left.

## Acceptance criteria

- [ ] Given a certificate that is valid, ending within the warning or past its end, when `pki
      status` of the Server or of the tool lists it, then the line and the exit code are today's;
      a pin of each exists before the move.
- [ ] Given the fixed example of a `pki status` line, when the contract's crate writes the line of
      the example's certificate at the example's time, then it equals the example byte for byte.
- [ ] Given `crates/fleet-protocol/tests/examples.rs`, when it runs, then it names `pki_status`
      an item, and no item of the contract is left out.
- [ ] Given `hivevm_pki::ending`, when it fails to read a certificate's end, then it returns an
      error type of `hivevm-pki`, which each program claims.
- [ ] Given the contract's crate, when the structural tests run, then it still reads no clock and
      opens no file.
- [ ] Given the shared crate, when the structural tests run, then it holds no `ending`.

## Read first

- Touches: `crates/fleet-core/src/ending.rs` and its directory, `crates/hivevm-pki/`,
  `crates/fleet-protocol/`, `crates/fleet-server/src/` (its `pki status` and the startup warning),
  `crates/fleet-tools/src/pki.rs`, `crates/fleet-core/tests/dependency_direction.rs`,
  `crates/fleet-core/tests/contract_spelled_once.rs`, `docs/ARCHITECTURE.md`
- [OPS-operator-program-fleetctl §6 and §21](../../adr/OPS-operator-program-fleetctl.md),
  [DEV-client-server-own-repositories §4, §12 and §16](../../adr/DEV-client-server-own-repositories.md),
  [SEC-post-quantum-hybrid §33](../../adr/SEC-post-quantum-hybrid.md).
- The golden path: how the fixed examples of step 1 were proven against the old code first.

## Blocked by

- None (can start immediately)

## Mode

with the human:
[DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)
runs nothing unattended.
