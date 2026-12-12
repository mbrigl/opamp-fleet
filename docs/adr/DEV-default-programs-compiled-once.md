# DEV-default-programs-compiled-once: The local gate compiles the default programs in its build alone, without a `cargo check` of their own

- **Status:** 🟢 accepted
- **Date:** 2026-12-12
- **Deciders:** Markus Brigl
- **Applies to:** the clause this decision hands to DEV-post-quantum-in-tls-pki: the `cargo check` of the programs without `post-quantum` in `scripts/check-rust.sh` and its cases in `scripts/test-check-rust.sh`
- **Supersedes:** [DEV-post-quantum-in-tls-pki](DEV-post-quantum-in-tls-pki.md)

## Context

[DEV-post-quantum-in-tls-pki §6](DEV-post-quantum-in-tls-pki.md) has `scripts/check-rust.sh` run a
`cargo check` of the libraries and binaries of `fleet-agent`, `fleet-server` and `fleet-tools`
without `post-quantum`. Its *Alternatives* give the reason: relying on the invariant API alone,
"nothing would then compile the default binaries in the local gate".

That reason does not hold. Before its tests, `scripts/check-rust.sh` runs `cargo build` of the
workspace, or in a scope of the affected crates. A plain `cargo build` compiles each crate's
library and binaries without development dependencies, so under Cargo's feature resolver 2 no
development dependency turns on `post-quantum` of `fleet-pki` or `fleet-tls` there, and no normal
dependency does by clause 2 of that record. That build is the default build of the three programs.
`cargo tree -p fleet-server -p fleet-agent -p fleet-tools -e normal,build -i ml-dsa` finds nothing
(2026-12-12). The `cargo check` compiles the same code a second time.

On 2026-12-10 the human kept the check until the next normalization and asked that it be decided
there. On 2026-12-12 the human chose to drop it.

This ADR is the vehicle of the normalization of 2026-12-12, after the precedents of 2026-12-03 and
2026-12-10. Once a human accepts it, the record step restates the record it supersedes with the
clause below, keeping its identifier and clause numbers, and deletes this ADR.

## Decision

We will compile the three programs without `post-quantum` only in the workspace build of
`scripts/check-rust.sh`, and drop their `cargo check`.

1. **No `cargo check` of the programs.** The bullet of
   [DEV-post-quantum-in-tls-pki §6](DEV-post-quantum-in-tls-pki.md) that asks for it goes. In its
   place, the clause says that the workspace build of `scripts/check-rust.sh`, which takes no
   development dependency, is the default build of the programs in scope.
2. **Its self-test follows.** `scripts/test-check-rust.sh` no longer expects the check, and fails
   when the workspace build of a program in scope takes a development dependency, such as
   `--all-targets` or `--tests`.

**Out of scope:** the rest of DEV-post-quantum-in-tls-pki, which stays as it reads.

## Latitude

None.

## Alternatives considered

- **Keep the check.** It compiles the libraries and binaries of the three programs a second time,
  for a build the workspace build already does.
- **Keep the check and drop the plain build.** The plain build compiles every affected crate, not
  only the programs, and its absence would leave the default code of the other crates to the tests,
  which carry the feature.

## Sources / Prior art

- `scripts/check-rust.sh` at 070eec9f0: the `cargo build` of the selection before the tests, and
  the `cargo check` of the programs after them.
- The Cargo Book, *Features*, section *Feature resolver version 2*
  (<https://doc.rust-lang.org/cargo/reference/features.html>): a development dependency activates
  features only in a build of a target that needs it. As cited by DEV-post-quantum-in-tls-pki.

## Consequences

- Positive: one compile of the three programs less in each run that has them in scope.
- Negative / trade-offs: the default build of the programs rests on the plain `cargo build`
  staying free of development dependencies; the self-test holds that.
- Follow-up: the restated DEV-post-quantum-in-tls-pki drops the check from its *Consequences* and
  *Enforcement*, and keeps "relying on the workspace build" as its reason.

## Enforcement

`scripts/test-check-rust.sh` carries `Verifies: DEV-post-quantum-in-tls-pki` once the record is
restated. It fails when `scripts/check-rust.sh`:

- runs a `cargo check` of the programs;
- builds the selection with `--all-targets`, `--tests` or another flag that takes development
  dependencies before the tests.
