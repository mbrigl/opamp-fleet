# Ticket: The libraries' errors carry their causes as sources, not as text

## What to build

Since #310 every fallible `pub fn` of the `hivevm-` libraries returns a typed error, but two
shapes keep a caller of another project from using it as the spec of `libraries-by-concern`
meant (user story 2):

- Variants that flatten a cause to a `String`, so a caller can print it but not match on it or
  walk to it: `hivevm_archive::pack::PackError::{Write, Pack, Finish}`,
  `hivevm_archive::ArchiveError::{Unreadable, Refused}`, hivevm-pki's `Pkcs12Key`,
  `Pkcs12Certificate`, `LifeOutOfRange`, `Name`, `Encode.reason` and `pkcs12::OpenError::Invalid`,
  hivevm-transport's `HttpsError::ProxyUrl.reason`, and hivevm-opamp-connect's
  `Connect::{InvalidEndpoint, Tunnel}`.
- Variants that carry a cause as `#[source]` and print it in their own message as `{0}` too, so
  a caller that prints the chain, as `anyhow`'s `{:#}` does, shows the cause twice.

This ticket types the flattened causes where a dependency's error type stands behind them, and
settles one form for a sourced cause across the five libraries. Every message the Server, the
Client and the operator tool print reads as before: where a library's `Display` stops printing
its cause, the program that prints it adds the cause back.

## Acceptance criteria

- [ ] Given each variant listed above whose cause is an error of a dependency, when the
      library returns it, then the variant holds that error as a `#[source]`, not its text. A
      variant whose cause is the library's own wording, such as a member name, may stay a
      string, and the hand-off names each.
- [ ] Given a sourced cause, when the error is displayed, then the cause appears once in the
      chain: either the variant's message omits it, or the variant is `#[error(transparent)]`.
      One form holds for all five libraries, and the hand-off says which.
- [ ] Given the existing tests that pin the programs' messages, when they run, then they pass
      unchanged.
- [ ] Given a library variant that prints a `#[source]` field again in its message, when
      `crates/fleet-core/tests/dependency_direction.rs` runs, then it fails, if the form chosen
      is the one that omits the cause; its self-test shows the check finds one.
- [ ] `scripts/check-all.sh` is green.

## Read first

- Touches: `crates/hivevm-archive/src/`, `crates/hivevm-pki/src/`,
  `crates/hivevm-transport/src/`, `crates/hivevm-opamp-connect/src/`, the programs' mappings
  in `crates/fleet-agent/src/`, `crates/fleet-server/src/` and `crates/fleet-tools/src/`,
  and `crates/fleet-core/tests/dependency_direction.rs`.
- [DEV-ten-crates-drivers-apart](../../adr/DEV-ten-crates-drivers-apart.md), its clauses on a
  library's error types.
- The *Doubts* of #310, under *Unsure*: the `#[source]` fields and the errors flattened to a
  string.
- Evidence: the lesser finding `#[source]` of the first review of #310, left under *Doubts*.

## Blocked by

- None (can start immediately)

## Mode

with the human.
[DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)
caps open unattended work at zero. Stop for the human's choice of the form of the second
criterion before the code, since it changes what a caller of every library sees.
