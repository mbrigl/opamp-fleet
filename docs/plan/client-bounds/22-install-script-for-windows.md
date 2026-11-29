# Ticket: Each release ships `install.ps1`, which checks and installs its `.msi`

## What to build

The release run renders `install.ps1` with the version and the `.msi`'s SHA-256. It downloads,
checks and installs the `.msi` silently, passing only `-Endpoint` and `-NoSelfUpdate`.

## Acceptance criteria

- [ ] Given a release, when it is rendered, then the script names its version and checksum.
- [ ] Given a file whose checksum differs, when the script runs, then it removes the file and exits
      non-zero.
- [ ] Given a matching file, when the script runs elevated, then `msiexec /qn` installs it.
- [ ] Given a truncated script, when it runs, then nothing runs.

## Read first

- Touches: `packaging/install/`, the release workflow, `scripts/`, `docs/manual/setup.md`
- ADRs: CLT-install-script-for-windows, CLT-install-script-and-winget.
- Golden path: `install.sh` and its tests.
- Seam: a script test of the render; Windows CI for the run.

## Blocked by

- None (can start immediately)

## Mode

with the human: the tickets of this spec are worked in sequence on the one branch
`feat/client-bounds`, after the human has accepted the commit of ADRs, and land in one pull
request (the human's choice). Stop: two failed attempts at a criterion hand off with the state
written here.
