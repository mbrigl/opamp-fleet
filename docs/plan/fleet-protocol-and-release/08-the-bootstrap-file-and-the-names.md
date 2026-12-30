# Ticket: the bootstrap file and the certificates' names come from `fleet-protocol`, and step 1 closes

## What to build

A bootstrap file that `opamp-fleetctl` or a Server writes opens in the Client through one crate, and
the rules for a certificate's names stand there too. With this the contract is whole but for
`pki status`, which step 2 brings, and a test says what `fleet-core` may still hold.

## Acceptance criteria

- [ ] Given a fixed bootstrap file, when it is opened under its password, then the certificate and
      the key are the example's. A wrong password, a legacy file and a file past the size limit are
      refused with today's messages.
- [ ] Given a file sealed by the code after this change, when the code before it opens it, then it
      opens.
- [ ] Given a product, an organisation or a common name at and past its bound, when a Server or
      `opamp-fleetctl` checks it, then it decides and words it as today.
- [ ] Given the key a file opens to, when it is dropped, then its buffer is wiped, as the test that
      reads this requires at the new path.
- [ ] Given `fleet-core`, when the structural tests run, then it holds `audit_chain`, `ending`,
      `error`, `password`, `pkcs11`, `rate` and `version::current` alone. A further module fails the
      test.
- [ ] Given each item
      [DEV-client-server-own-repositories §12](../../adr/DEV-client-server-own-repositories.md)
      lists but `pki_status`, when the crate's tests run, then a test reads a fixed example of it,
      and an example that no test reads fails.
- [ ] Given `crates/fleet-protocol/README.md`, when an author of another end reads it, then it names
      each example, what it holds and how to test against it.

## Read first

- Touches: `crates/fleet-protocol/`, `crates/fleet-core/src/pkcs12.rs` and its directory,
  `crates/fleet-core/src/identity.rs` and its directory, `crates/fleet-core/src/naming.rs`,
  `crates/fleet-core/tests/pkcs12_openssl.rs` with `crates/fleet-core/tests/data/`,
  `crates/fleet-core/tests/dependency_direction.rs`, `crates/fleet-agent/src/`,
  `crates/fleet-server/src/`, `crates/fleet-tools/src/`, `fuzz/`, `docs/ARCHITECTURE.md`
- [SEC-enrolment-bootstrap-or-token §4](../../adr/SEC-enrolment-bootstrap-or-token.md) and
  [SEC-enrolment-bootstrap-or-token §26](../../adr/SEC-enrolment-bootstrap-or-token.md),
  [SEC-client-secrets-kept-close](../../adr/SEC-client-secrets-kept-close.md),
  [OPS-operator-program-fleetctl](../../adr/OPS-operator-program-fleetctl.md).
- The paths and links to a moved file in an accepted ADR move with it, as the spec's *Existing
  behaviour* says.
- The password file's reader stays in `fleet-core` until step 2.
- The spec closes after this ticket through `design-revision`.

## Blocked by

- docs/plan/fleet-protocol-and-release/02-the-version-stamp.md
- docs/plan/fleet-protocol-and-release/06-the-package-statements-and-the-attributes.md
- docs/plan/fleet-protocol-and-release/07-the-proofs-and-the-revocation-list.md

## Mode

with the human:
[DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)
runs nothing unattended. Stop after two red runs of the gate on the same cause, and hand off with
the state here.
