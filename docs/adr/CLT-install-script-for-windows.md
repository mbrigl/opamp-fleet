# CLT-install-script-for-windows: Each release ships `install.ps1`, which checks and installs its `.msi`

- **Status:** ⚪ superseded by CLT-install-script-holds-its-msi
- **Date:** 2026-11-29
- **Deciders:** Markus Brigl
- **Applies to:** a new `packaging/install/install.ps1` template and its render, the release workflow that renders and attaches it, and every document that tells an operator how to install the Client on Windows

## Context

Each release ships `install.sh`, which checks and installs its Linux packages, and a winget
manifest of its `.msi`
([CLT-install-script-and-winget](CLT-install-script-and-winget.md)). That record decides one script
for Linux and names a PowerShell counterpart as a follow-up.

On Windows the operator installs the `.msi` by hand, through winget, or through a software
distribution tool. A host without winget, such as Windows Server before 2025 (V), or a bootstrap
from a remote shell, has no one-line install. The operator downloads the `.msi`, checks it by hand
or not at all, and types the `msiexec` line with its properties.

The `.msi` already takes the endpoint and the self-update consent as properties, and runs
`service install` itself
([CLT-accounts-network-and-sysusers §4](CLT-accounts-network-and-sysusers.md)). A script needs to
download, check and pass the properties on.

## Decision

We will ship with each release a PowerShell script that checks and installs that release's `.msi`.

1. **One script per release, named `install.ps1`, rendered by the release run.**
   - The release run writes the release's version and the SHA-256 of its `.msi` into a template in
     the repository.
   - The script downloads from that release's URL, and from no other release.
   - The environment variable `OPAMP_FLEET_DOWNLOAD_BASE` may replace the base URL, for a mirror.
     The written checksum still decides.
2. **It runs on 64-bit Windows, elevated, and refuses everything else.**
   - On another architecture it exits non-zero and names the release's archives.
   - Run without elevation, it exits non-zero and says to run it as an administrator.
3. **Nothing is installed that does not match its written checksum.**
   - It downloads over HTTPS into a new directory under the user's temporary directory.
   - It compares the file's SHA-256 with the written one before `msiexec` sees the file.
   - A mismatch removes the file and exits non-zero.
4. **It installs silently, and passes only the properties it was asked for.**
   - It runs `msiexec /i <file> /qn`, waits, and exits with `msiexec`'s exit code.
   - `-Endpoint <URL>` passes `ENDPOINT=<URL>`. `-NoSelfUpdate` passes `SELFUPDATE=0`.
   - It passes no other property. It asks nothing.
5. **A truncated script runs nothing.** The body is one function, called on the last line.

**Out of scope:**

- Windows on `arm64`, for which no `.msi` is built;
- the bootstrap files of an enrolment, which the `.msi` does not take;
- signing the script.

## Latitude

None.

## Alternatives considered

- **winget alone.** It needs winget on the host, and the operator still checks nothing beyond
  winget's own hash.
- **One script for both systems.** `sh` and PowerShell share no syntax that runs both safely.
- **Doing nothing.** A Windows host without winget keeps a manual download and an unchecked file.

## Sources / Prior art

- [CLT-install-script-and-winget](CLT-install-script-and-winget.md), its clauses on `install.sh`
  and its follow-up.
- Microsoft, `msiexec` command-line options:
  <https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/msiexec>.
- Microsoft, `Get-FileHash`:
  <https://learn.microsoft.com/en-us/powershell/module/microsoft.powershell.utility/get-filehash>.
- The Rust and Deno PowerShell installers, which download, check and install in one script.

## Consequences

- Positive: a Windows host installs a checked release with one line, without winget.
- Negative / trade-offs: one more rendered release file, whose template is tested only by its
  render and by Windows CI. A host's execution policy may refuse an unsigned script. The operator
  then runs it with `-ExecutionPolicy Bypass`, which the documentation shows.
- Follow-ups: none.

## Enforcement

These tests will carry `Verifies: CLT-install-script-for-windows`:

- a new script test under `scripts/`, beside the tests of `install.sh`:
  - `the_rendered_script_names_the_release_and_its_checksum` (clause 1);
  - `the_body_is_one_function_called_on_the_last_line` (clause 5).
- the Windows CI job: `install.ps1` refuses a file whose checksum does not match, and installs one
  that matches (clauses 2 to 4).
