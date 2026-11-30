# Ticket: The successor of the Windows install script's record takes its markers

## What to build

[CLT-install-script-holds-its-msi](../../adr/CLT-install-script-holds-its-msi.md), proposed by
the design revision of 2026-11-30, supersedes
[CLT-install-script-for-windows](../../adr/CLT-install-script-for-windows.md). The code already
does what the successor says since #252: it holds the checked `.msi`, passes `/norestart`, and
refuses an `-Endpoint` with a character no URL holds. Once the human accepts the successor, this
ticket moves every `Verifies:` marker and every citation of the old record to the new one.

## Acceptance criteria

- [ ] Given the successor accepted, when `scripts/check-traceability.sh` runs, then no marker
  names CLT-install-script-for-windows, and the successor is cited by the two tests of
  `install_script_windows.rs` and the Windows job of `checks.yml`.
- [ ] Given the change, when the tree is searched for `CLT-install-script-for-windows`, then only
  the superseded record, its index row, the successor's `Supersedes`, history, and
  `CHANGELOG.md` name it.
- [ ] Given the change, when `scripts/check-all.sh --changed` runs, then it passes.

## Read first

- Touches: `crates/fleet-tools/tests/install_script_windows.rs`,
  `.github/workflows/checks.yml`, `.github/workflows/release.yml`,
  `packaging/install/install.ps1`, `docs/ARCHITECTURE.md`, `docs/manual/`
- The successor's *Enforcement*, and the chore commits of `client-bounds` that moved markers to a
  successor, such as b0ed79000.

## Blocked by

- None (can start immediately)

## Mode

with the human: the work starts once the human accepts the successor. The acceptance and the
status flip are the human's
([NUC-decisions-are-proposed-then-accepted §5](../../adr/NUC-decisions-are-proposed-then-accepted.md)).
After the flip, the marker move may run unattended. A test decides it, the scope is one commit,
and a revert undoes it. Its stop is a red `check-all` that the move did not cause.
