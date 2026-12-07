# Ticket: Scope the post-quantum pass, the feature matrices, the token tests and the fuzz check

## What to build

The rest of the record's clause 6. In its changed mode the Rust check runs the `post-quantum`
pass, build, tests and clippy, on the affected crates that have the feature, read from their
manifests. It lints `opamp` per feature set only when `opamp` is affected, and lints and tests
`fleet-agent` without and per kind only when `fleet-agent` is affected. It runs the token tests of
`fleet-server` and of `fleet-tools` each when that crate is affected, its skip still held. It
checks the fuzz targets when `fuzz/` changed or an affected crate is one `fuzz/` depends on, read
from the fuzz manifest. The README's *Build, Test & Run*, the check runner's line in the
contributing guide and the hooks' table there say that a local run checks the affected crates and
that CI checks the whole workspace.

## Acceptance criteria

- [ ] Given a branch that changed `fleet-util` alone, when the check runs in its changed mode,
      then the `post-quantum` pass covers `fleet-agent`, `fleet-server` and `fleet-tools`, and not
      `fleet-util`, which has no such feature.
- [ ] Given a branch that changed `fleet-tools` alone, when the check runs in its changed mode,
      then neither the `opamp` feature lints, the `fleet-agent` kind lints, the token test of
      `fleet-server`, nor the fuzz check runs, and the token test of `fleet-tools` runs.
- [ ] Given a branch that changed a file under `fuzz/` alone, when the check runs in its changed
      mode, then the fuzz check runs.
- [ ] Given a branch that changed `opamp`, when the check runs in its changed mode, then the six
      `opamp` feature lints run.
- [ ] Given the check without its changed mode, when it runs with a stub `cargo`, then the stub
      receives exactly the commands of today.
- [ ] Given the README and the contributing guide, when a reader looks up what the local gate
      runs, then they name the affected crates locally and the whole workspace in CI.

## Read first

- Touches: `scripts/check-rust.sh`, `scripts/test-check-rust.sh`, `README.md` (*Build, Test &
  Run*), `CONTRIBUTING.md` (the check runner's line and *Git hooks*).
- The record:
  [DEV-local-checks-scope-affected-crates](../../adr/DEV-local-checks-scope-affected-crates.md);
  [PKG-signatures-hybrid-ml-dsa §14](../../adr/PKG-signatures-hybrid-ml-dsa.md);
  [SEC-key-exchange-hybrid-ml-kem §7](../../adr/SEC-key-exchange-hybrid-ml-kem.md);
  [CLT-plugins-act-through-the-core §14](../../adr/CLT-plugins-act-through-the-core.md).
- Golden path: the scoped default pass of ticket 01.
- Seam: the self-test of the Rust check with its stub `cargo`.

## Blocked by

- docs/plan/fast-local-checks/01-scope-default-pass-to-affected-crates.md

## Mode

with the human — nothing runs unattended
([DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)),
and the ticket changes the local gate. Stop: if a crate's `post-quantum` feature cannot be read
from its manifest in the form the others use, the session hands off with a note under `.scratch/`.
