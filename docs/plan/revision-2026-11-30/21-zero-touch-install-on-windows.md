# Ticket: A zero-touch install on Windows enrols the host in one step

## What to build

On Linux, `install.sh --endpoint <URL> --fleet-files <dir> --bootstrap-password-file <file>`
installs the package and enrols the host in one step
([CLT-install-script-and-winget §5](../../adr/CLT-install-script-and-winget.md)). Windows has no
such step. The `.msi` takes only `INSTALLFOLDER`, `ENDPOINT` and `SELFUPDATE`. An operator who
rolls out by Intune, Group Policy or `msiexec /qn` must enrol each host afterwards.

This ticket gives Windows the same one step:

- The `.msi` gains two public properties:
  - `FLEETFILES`, a directory, passed to its `service install` as `--fleet-files <dir>`;
  - `BOOTSTRAPPASSWORDFILE`, a file, passed as `--bootstrap-password-file <file>`.
- `install.ps1` gains `-FleetFiles <dir>` and `-BootstrapPasswordFile <file>`. It passes them to
  the `.msi` as `FLEETFILES` and `BOOTSTRAPPASSWORDFILE`.
- An Intune, Group Policy or `/qn` rollout that names `ENDPOINT`, `FLEETFILES` and, for a
  `bootstrap.p12`, `BOOTSTRAPPASSWORDFILE` then enrols the host in one step.

Two rules hold throughout:

- The bootstrap password never stands on a command line or in the value of an `.msi` property. It
  always comes as a file, and `BOOTSTRAPPASSWORDFILE` names that file.
- A bootstrap identity is never built into the binary. It always lies in the directory that
  `FLEETFILES` names.

The non-interactive install reads the fleet files and enrols as
[SEC-bootstrap-certificates-and-enrolment §18](../../adr/SEC-bootstrap-certificates-and-enrolment.md)
states. The `.msi` adds no enrolment of its own. It only passes the two flags on.

Four accepted records decide what this ticket changes. Each needs a proposed successor first:

- [CLT-install-script-holds-its-msi §4](../../adr/CLT-install-script-holds-its-msi.md) lets the
  script pass `-Endpoint` and `-NoSelfUpdate` alone. Its *Out of scope* leaves out the bootstrap
  files of an enrolment.
- [CLT-accounts-network-and-sysusers §10](../../adr/CLT-accounts-network-and-sysusers.md) lists
  the `.msi`'s properties and says that it asks for no client identity.
  [CLT-accounts-network-and-sysusers §4](../../adr/CLT-accounts-network-and-sysusers.md) names its
  `service install` command line.
- A packaged host enrols in a step after the package, so no package manager waits for an
  approval
  ([SEC-bootstrap-certificates-and-enrolment §19](../../adr/SEC-bootstrap-certificates-and-enrolment.md)).
  An `.msi` that enrols waits for that approval inside `msiexec`.
- [CLT-install-script-and-winget §9](../../adr/CLT-install-script-and-winget.md) names the
  properties that winget's `--custom` passes.

The human answered the open questions on 2026-12-02:

- The `.msi` does not wait for the approval. It registers and starts the service, and the service
  enrols in the background, as on Linux. A rollout reports success at once.
- The `.msi` passes the directory as `"[FLEETFILES]."`, so no backslash stands before the closing
  quote. `C:\dir\.` names the same directory.
- `install.ps1` refuses a quote, a control character or a line break in `-FleetFiles` and
  `-BootstrapPasswordFile`, as it does in `-Endpoint`. Each must name an absolute path that exists.
- `FLEETFILES` without `ENDPOINT` fails the install with a clear message, as `--fleet-files`
  without `--endpoint` fails `install.sh`.

## Acceptance criteria

- [ ] Given a directory with `bootstrap.p12` and a password file, when `msiexec /qn` installs with
  `ENDPOINT`, `FLEETFILES` and `BOOTSTRAPPASSWORDFILE`, then the host enrols. Once approved, it
  holds its client certificate.
- [ ] Given a directory holding the bootstrap pair, when the same install runs without
  `BOOTSTRAPPASSWORDFILE`, then the host enrols as well.
- [ ] Given `install.ps1 -Endpoint <URL> -FleetFiles <dir> -BootstrapPasswordFile <file>`, when it
  runs, then `msiexec` receives `ENDPOINT`, `FLEETFILES` and `BOOTSTRAPPASSWORDFILE`, and no other
  new property.
- [ ] Given any install, when its command lines, its `.msi` properties and its log are read, then
  none of them holds the bootstrap password.
- [ ] Given a `FLEETFILES` with a trailing backslash or a space, when `msi_exe_command.rs` splits
  the command line as the C runtime does, then `--fleet-files` receives the directory whole.
- [ ] Given an install without `FLEETFILES`, when it runs, then it behaves as it does today.
- [ ] Given a value that `install.ps1` refuses, when it runs, then it exits non-zero before the
  download.
- [ ] Given the successor ADRs, when `scripts/check-traceability.sh` runs, then a test cites each
  one with a `Verifies:` marker.
- [ ] Given `docs/manual/client-install-packages.md`, when an operator reads its Windows section,
  then it shows the one-step rollout with `FLEETFILES` and `BOOTSTRAPPASSWORDFILE`.

## Read first

- Touches: `packaging/windows/supervisor.wxs`, `packaging/install/install.ps1`,
  `crates/fleet-agent/tests/msi_exe_command.rs`,
  `crates/fleet-tools/tests/install_script_windows.rs`, the Windows job of
  `.github/workflows/checks.yml`, `docs/manual/client-install-packages.md`
- The Linux step it copies: `packaging/install/install.sh`, its options `--fleet-files` and
  `--bootstrap-password-file`.
- [`docs/SPECIFICATION.md`](../../SPECIFICATION.md), "Goals", G-11 and G-17; "Strategy",
  *Security before convenience*.
- [`docs/GLOSSARY.md`](../../GLOSSARY.md): Bootstrap certificate, Enrolment.
- ADRs: CLT-install-script-holds-its-msi, CLT-accounts-network-and-sysusers,
  SEC-bootstrap-certificates-and-enrolment, CLT-install-script-and-winget.

## Blocked by

- None (can start immediately)

## Mode

with the human: four accepted records change, and the human accepts each successor before any
code changes. The session proposes the successor ADRs first. It starts after the pull request of
`feat/server-write-bounds` lands, and before the next normalization.
