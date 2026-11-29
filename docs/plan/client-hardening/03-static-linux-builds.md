# Ticket: The Linux Client and operator tool ship as static musl binaries

## What to build

A release builds the Linux Client and operator tool for `x86_64-unknown-linux-musl` and
`aarch64-unknown-linux-musl`, checks that both are static, and keeps building the Server for the
GNU targets for its image. File names do not change. OPS-releases-static-linux-installers decides
it.

## Acceptance criteria

- [ ] Given the release workflow, when the release-workflow test reads it, then both Linux rows
  build the Client and the operator tool for a `-unknown-linux-musl` target, install `musl-tools`,
  and run the static check.
- [ ] Given a Linux row, when the static check runs, then it fails on a dynamic dependency of
  either binary.
- [ ] Given the Linux rows, when they build the Server, then they name the GNU target of their
  architecture, and the `sbom` job describes the Server from the GNU target and the Client and the
  operator tool from the musl target.
- [ ] Given a `workflow_dispatch` dry run on GitHub, when it ends, then every row is green. The
  human starts it.
- [ ] The manual names the Linux distributions the static build runs on, and `CHANGELOG.md` names
  the change.
- [ ] Tests that cite OPS-releases-image-probed-by-plane cite OPS-releases-static-linux-installers.

## Read first

- Touches: `.github/workflows/release.yml`, `crates/fleet-tools/tests/release_workflow.rs`,
  `crates/fleet-server/src/config.rs` (the citation of clause 16), `docs/manual/`, `CHANGELOG.md`,
  `README.md`
- OPS-releases-static-linux-installers clauses 1, 7, 9, 14 and *Enforcement*.
- Golden path: the `build` matrix and the `sbom` job's target list.
- Seam: `crates/fleet-tools/tests/release_workflow.rs`, which reads the workflow as text.

## Blocked by

- None (can start immediately)

## Mode

with the human: only a dry run on GitHub proves the workflow, and the human starts it.
