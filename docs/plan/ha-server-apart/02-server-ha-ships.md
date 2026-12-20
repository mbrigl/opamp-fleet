# Ticket: `server-ha` ships as an image of its own

## What to build

The release builds `server-ha` for the targets of `server`, puts it into
`ghcr.io/mbrigl/opamp-fleet-server-ha`, and gives it its SBOMs and its attestation. It ships before
`server` loses anything, so no state of the branch leaves an operator without a program.

## Acceptance criteria

- [ ] Given the one Containerfile, when each of its two targets is built, then the images differ in
      the program, its path and their title alone, and each runs its program as `65532` without a
      shell.
- [ ] Given the release workflow, when its test reads it, then it finds for `server-ha` the build
      with `post-quantum` on both architectures, the checked version, the push by digest, the
      attestation, its verification before the tag, and
      `server-ha_<version>_linux_<arch>.cdx.json`.
- [ ] Given the Server's image and its SBOMs, when the same test reads the workflow, then their
      names and steps are as before.
- [ ] Given the checks of the release build and of its hardening, when they run, then they cover
      `server-ha` as they cover `server`.
- [ ] Given the release notes, when an operator reads them, then they name both images and say
      which one an installation on PostgreSQL or S3 takes.
- [ ] Given a dry run of the release workflow on the branch, when it ends, then both images are
      built and checked.

## Read first

- Touches: `.github/workflows/release.yml`, `.github/workflows/checks.yml`,
  `packaging/container/Containerfile`, `crates/fleet-tools/tests/release_workflow.rs`,
  `scripts/check-release-build.sh`, `scripts/test-check-release-build.sh`,
  `scripts/check-build-hardening.sh`, `scripts/check-all.sh`.
- SRV-ha-server-own-crate, clauses 7 and 10; OPS-releases-glibc-floor-installers, the clauses
  named there; SEC-post-quantum-hybrid §29; OPS-actions-pinned-by-sha.
- The golden path: the steps of `opamp-fleet-server` in the same workflow.
- The seam: `release_workflow.rs`.

## Blocked by

- docs/plan/ha-server-apart/01-server-ha-starts.md

## Mode

with the human: the dry run of the release is the human's to start.
