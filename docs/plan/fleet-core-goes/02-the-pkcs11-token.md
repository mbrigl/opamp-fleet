# Ticket: what the Server and the operator tool do on a PKCS#11 token comes from hivevm-pki

## What to build

The Server's token adapter and the operator tool load the PKCS#11 module, find a token's slot by
its label, log in and read a P-256 key through `hivevm-pki` behind its `pkcs11` feature. The Client
still builds no `cryptoki`.

## Acceptance criteria

- [ ] Given a token that is missing, a wrong PIN or a module that does not load, when the Server or
      the tool uses it, then it is refused with today's words; a pin of each message exists before
      the move.
- [ ] Given `hivevm_pki::pkcs11`, when it fails, then it returns an error type of `hivevm-pki`, and
      no public function returns a `String` as its error.
- [ ] Given the Client's dependency graph, when `scripts/check-rust.sh` runs, then it holds no
      `cryptoki`.
- [ ] Given the test that holds the PKCS#11 code written once, when it runs, then it reads the code
      at its new path and passes.
- [ ] Given the shared crate, when the structural tests run, then it holds no `pkcs11`.

## Read first

- Touches: `crates/fleet-core/src/pkcs11.rs`, `crates/fleet-core/tests/pkcs11_written_once.rs`,
  `crates/hivevm-pki/`, `crates/fleet-server/src/trust/pkcs11.rs`, `crates/fleet-tools/src/`,
  `crates/fleet-core/tests/dependency_direction.rs`, `scripts/check-rust.sh`, `docs/ARCHITECTURE.md`
- [SEC-admission-bootstrap-ca-optional](../../adr/SEC-admission-bootstrap-ca-optional.md),
  [OPS-operator-program-fleetctl §5](../../adr/OPS-operator-program-fleetctl.md),
  [DEV-client-server-own-repositories §4 and §11](../../adr/DEV-client-server-own-repositories.md).

## Blocked by

- None (can start immediately)

## Mode

with the human:
[DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)
runs nothing unattended.
