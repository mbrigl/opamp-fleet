# Ticket: each program holds its audit chain's link, its error printer and its archive words

## What to build

The Client and the full Server each hold the link of their audit chain: the hash of a line, the
genesis, the read once more of a record that breaks while it is written, and the check of the entry
that closes a torn end. Each program holds its own printer of a library's error with the causes it
leaves. The Client and the operator tool each hold the words of an archive they cannot open.

## Acceptance criteria

- [ ] Given an audit record written before this change, when `audit verify` of the Client and of the
      Server reads it, then it verifies, and a record written after it verifies with the code
      before; a fixed record of each end pins it.
- [ ] Given a library error with causes, when each program prints it, then the words are today's.
- [ ] Given an archive the Client or the tool cannot open, when it says so, then the words are
      today's.
- [ ] Given the check that each program claims every library error that leaves a cause, when it
      runs, then it reads each program's own printer.
- [ ] Given the shared crate, when the structural tests run, then it holds no `audit_chain`, no
      `error` and no `archive`.

## Read first

- Touches: `crates/fleet-core/src/audit_chain.rs`, `crates/fleet-core/src/error.rs`,
  `crates/fleet-core/src/archive.rs`, `crates/fleet-agent/src/`, `crates/fleet-server/src/`,
  `crates/fleet-server-ha/src/`, `crates/fleet-tools/src/`,
  `crates/fleet-core/tests/dependency_direction.rs`, `docs/ARCHITECTURE.md`
- [SEC-audit-records-chained §3 and §21](../../adr/SEC-audit-records-chained.md),
  [DEV-client-server-own-repositories §5, §10 and §11](../../adr/DEV-client-server-own-repositories.md),
  [PKG-signed-packages-and-delivery](../../adr/PKG-signed-packages-and-delivery.md).
- The human decided on 2027-01-01 that the archive's words go to each program.

## Blocked by

- None (can start immediately)

## Mode

with the human:
[DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)
runs nothing unattended.
