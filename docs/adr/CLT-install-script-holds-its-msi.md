# CLT-install-script-holds-its-msi: Each release ships `install.ps1`, which holds its checked `.msi` and installs it without a restart

- **Status:** 🟢 accepted
- **Date:** 2026-12-02
- **Deciders:** Markus Brigl
- **Applies to:** the `packaging/install/install.ps1` template and its render `packaging/install/render-ps1.sh`, its tests in `crates/fleet-tools/tests/install_script_windows.rs` and in the Windows job of `.github/workflows/checks.yml`, the release workflow that renders and attaches it, and every document that tells an operator how to install the Client on Windows

## Context

A Windows administrator installs the Client from the release's `.msi`. A script per release lets
that install run in one command and check what it installs, as `install.sh` does on Linux
([CLT-install-script-and-winget](CLT-install-script-and-winget.md)). Three forces shape it:

- **A file swapped after its check.** The `.msi` sits under the user's temporary directory. A
  process of the same user without elevation may write there. Between the hash and the moment
  `msiexec` opens the file, such a process can replace it. A check that ends before the install
  begins promises nothing.
- **An unprompted restart.** `msiexec /qn` without `/norestart` lets Windows Installer restart the
  host when a package asks for it. An operator who bootstraps a host from a remote shell loses the
  session and the host.
- **A property smuggled in by the endpoint.** An `-Endpoint` holding a quote ends `ENDPOINT="…"`,
  and the rest passes as further properties. The script must pass only the properties it was asked
  for ([CLT-msi-enrols-in-one-step §5](CLT-msi-enrols-in-one-step.md)).

The tests of the script live in `crates/fleet-tools/tests/`, beside the other tests of rendered
release files.

## Decision

We will ship with each release a PowerShell script that holds the release's checked `.msi` and
installs it without a restart.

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
   - The script downloads over HTTPS into a new directory under the user's temporary directory.
   - It opens the file so that no other process may write or delete it.
   - It hashes the file through that handle and compares the SHA-256 with the written one.
   - It holds the handle until `msiexec` returns.
   - A mismatch removes the file and exits non-zero.
4. **It installs silently and never restarts the host.**
   - It runs `msiexec /i <file> /qn /norestart`, waits, and exits with `msiexec`'s exit code.
   - It refuses an `-Endpoint` with a character that a URL does not hold, before it downloads.
     A quote, a space, and a control character are such characters, at any place.
   - The properties the script passes, and that it asks nothing, live in
     [CLT-msi-enrols-in-one-step §5](CLT-msi-enrols-in-one-step.md).
5. **A truncated script runs nothing.** The body is one function, called on the last line.

**Out of scope:**

- Windows on `arm64`, for which no `.msi` is built;
- signing the script;
- a restart that the operator wants after an install, which the operator starts.

## Latitude

None.

## Alternatives considered

- **Hash the file with `Get-FileHash`, then hand its path to `msiexec`.** One call, and no handle
  to hold. A process of the same user may replace the file between the hash and the install.
- **Keep `/qn` alone.** A package that asks for a restart then restarts the host unprompted. The
  Client's `.msi` asks for none today, so the flag costs nothing and guards a later package.
- **A private directory with an integrity label instead of a held handle.** It needs an ACL edit
  and a label that Windows PowerShell 5.1 sets only through `icacls`. A handle with
  `FileShare.Read` closes the same window with one call, and `msiexec` still reads the file.
- **Escaping a quote in `-Endpoint`.** Windows Installer has no escape inside a quoted property
  value. A refusal is the one safe answer.

## Sources / Prior art

- Microsoft, `msiexec` command-line options, `/norestart`:
  <https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/msiexec>.
- Microsoft, `FileShare` enumeration:
  <https://learn.microsoft.com/en-us/dotnet/api/system.io.fileshare>.
- Microsoft, regular expression anchors, `$` against `\z`:
  <https://learn.microsoft.com/en-us/dotnet/standard/base-types/anchors-in-regular-expressions>.

## Consequences

- Positive: the check holds until the install, the host stays up, and no property passes that the
  operator did not name.
- Negative / trade-offs: a package that needs a restart leaves the host pending one, with
  `msiexec`'s exit code `3010`. The operator restarts. An endpoint written with a character no URL
  holds must be percent-encoded first.
- Follow-ups: none.

## Enforcement

These tests carry `Verifies: CLT-install-script-holds-its-msi`:

- The tests of the rendered script, in
  [`install_script_windows.rs`](../../crates/fleet-tools/tests/install_script_windows.rs):
  - `the_rendered_script_names_the_release_and_its_checksum` (clause 1);
  - `the_body_is_one_function_called_on_the_last_line` (clause 5).
- The Windows job of [`checks.yml`](../../.github/workflows/checks.yml), step "install.ps1
  refuses a mismatching .msi and hands a matching one to msiexec" (clauses 2 to 4).
  - It runs the rendered script under Windows PowerShell 5.1 against a dummy `.msi`.
  - It asserts the refusal of a mismatch and the arguments `msiexec` gets, `/norestart` among
    them.
  - It asserts the refusal of an `-Endpoint` with a quote or a trailing line break.
