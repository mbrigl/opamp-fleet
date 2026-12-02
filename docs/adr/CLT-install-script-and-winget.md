# CLT-install-script-and-winget: An install script and a winget manifest install the native packages

- **Status:** 🟢 accepted
- **Date:** 2026-12-02
- **Deciders:** Markus Brigl
- **Applies to:** `packaging/install/` (the install script's template and its renderer), `packaging/winget/` (the manifest templates and their renderer), the tests that run them in `crates/fleet-tools/tests/`, and every document that tells an operator how to install the Client with one command

## Context

The native installers are a `.deb`, an `.rpm` and an `.msi`
([CLT-installed-service-capped-log](CLT-installed-service-capped-log.md)). Each ships the binary
and calls `service install`, the one install path. By hand, an operator takes five steps:

1. Pick the file for the host's package format and architecture.
2. Download it.
3. Check it against `SHA256SUMS`.
4. Install it.
5. Run `service install --endpoint` to configure and enrol the host.

Provisioning scripts repeat these steps, and each repetition is a chance to skip the checksum.

Two conventions shorten this:

- **`curl … | sh`.** Tools such as rustup, k3s and the Tailscale client install with one line. The
  common form fetches a script over HTTPS and runs it as root. The trust anchor is the HTTPS origin
  of the script. A script that fetches a checksum from the same origin as the file adds nothing to
  that anchor.
- **winget.** Microsoft's package manager installs from manifests in the community repository
  `microsoft/winget-pkgs`. A manifest is three YAML files: version, installer and default locale.
  Its schema is version 1.28.0 today. A pull request to that repository publishes it. That pull
  request is outward-facing, and the maintainer keeps it.

Constraints from other decisions:

- Every install path can withdraw the self-update consent, and none asks for a name
  ([CLT-self-update-one-lifecycle §3](CLT-self-update-one-lifecycle.md)).
- No installer starts the service it registers, and no package ships a unit file
  ([CLT-accounts-network-and-sysusers §4](CLT-accounts-network-and-sysusers.md),
  [CLT-accounts-network-and-sysusers §9](CLT-accounts-network-and-sysusers.md)).
- [OPS-releases-glibc-floor-installers](OPS-releases-glibc-floor-installers.md) decides which
  files a release holds and how they are attested. This record decides what two of them do.
- The `.msi` takes its settings as public properties
  ([CLT-msi-enrols-in-one-step §1](CLT-msi-enrols-in-one-step.md)). So a silent install can
  configure the endpoint and withdraw the consent.
- [CLT-install-script-holds-its-msi](CLT-install-script-holds-its-msi.md) decides the PowerShell
  script that installs the `.msi`.

## Decision

We will ship with each release an install script that checks and installs its Linux packages,
and a winget manifest of its `.msi`.

### The install script

1. **One script per release, named `install.sh`, rendered by the release run.**
   - The release run writes the release's version and the SHA-256 of its four Linux packages into
     a template in the repository.
   - The script downloads from that release's URL, and from no other release.
   - The environment variable `OPAMP_FLEET_DOWNLOAD_BASE` may replace the base URL, for a mirror.
     The written checksums still decide.
2. **It runs on Linux on `amd64` and `arm64`, as root, and refuses everything else.**
   - It reads the architecture from `uname -m`.
   - On another system or architecture it exits non-zero and names the release's archives.
   - Run by another user, it exits non-zero and says to run it as root.
3. **It installs the `.deb` where `dpkg` exists, else the `.rpm` where `rpm` exists.**
   - It installs a `.deb` with `apt-get install`, which resolves the package's dependencies, and
     with `dpkg -i` where `apt-get` is missing.
   - It installs an `.rpm` with `rpm -U`.
   - Without either tool it exits non-zero and names the `.tar.gz`.
4. **Nothing is installed that does not match its written checksum.**
   - It downloads with `curl`, or with `wget` where `curl` is missing, over HTTPS.
   - It compares the file's SHA-256 with the written one before the package manager sees the file.
   - A mismatch removes the file and exits non-zero.
5. **It configures the host only when asked, through `service install`.**
   - `--endpoint <URL>` runs `opamp-fleet service install --endpoint <URL>` after the package.
   - `--fleet-files <dir>`, `--bootstrap-password-file <file>` and `--no-self-update` pass on to
     that command. Each needs `--endpoint`. Without it, the script refuses them before it
     downloads anything.
   - It asks nothing. It starts no service.
6. **A truncated script runs nothing.** The body is one function, called on the last line.

### The winget manifest

7. **One manifest per release, three files, rendered by the release run.**
   - The files are `OpAMPFleet.Agent.yaml`, `OpAMPFleet.Agent.installer.yaml` and
     `OpAMPFleet.Agent.locale.en-US.yaml`, under the package identifier `OpAMPFleet.Agent`.
   - Their `ManifestVersion` is `1.28.0`.
   - The release run writes the version, the `.msi`'s URL and its SHA-256 into templates in the
     repository.
8. **The manifest states what the `.msi` is.**
   - `InstallerType: wix`, `Scope: machine`, `ElevationRequirement: elevationRequired`, and the
     architecture `x64`.
   - `Publisher` and `PackageName` are the `.msi`'s `Manufacturer` and `Name`.
   - `AppsAndFeaturesEntries` names the `.msi`'s `UpgradeCode`. It names no `ProductCode`, because
     the `.msi` gets a new one with every build.
   - `License` is `Apache-2.0`.
9. *Lives in [CLT-msi-enrols-in-one-step §6](CLT-msi-enrols-in-one-step.md): what the manifest
   sets, and the properties the operator passes with `--custom`.*
10. **The maintainer submits it.**
    - The release run submits nothing to `microsoft/winget-pkgs`.
    - The maintainer copies the three files to
      `manifests/o/OpAMPFleet/Agent/<version>/`, runs `winget validate` on that directory and
      opens the pull request.

**Out of scope:**

- a PowerShell install script, which
  [CLT-install-script-holds-its-msi](CLT-install-script-holds-its-msi.md) decides;
- apt and yum repositories, Homebrew, Scoop and Chocolatey;
- installing the `.tar.gz` on a Linux host without `dpkg` or `rpm`;
- macOS in the install script;
- submitting the winget manifest from the release run, and the token it would need.

## Latitude

None.

## Alternatives considered

- **The script fetches `SHA256SUMS` and checks against it.** It needs no rendering. But the file
  comes from the same origin as the package, so it adds nothing to the HTTPS anchor. Written into
  the script, the checksums are attested with it.
- **The script verifies the attestation with `gh attestation verify`.** It is the stronger check.
  It needs `gh` and a GitHub token on every host, which a provisioning run rarely has. The release
  notes keep that path for an operator who wants it.
- **One script for every release, reading the version from the GitHub API.** The API is rate
  limited for anonymous callers, and the checksums cannot be written in. A script per release pins
  what it installs.
- **The script installs the `.tar.gz` everywhere.** It works without a package manager. It
  bypasses the account creation and the `/usr/bin` link of the post-install
  ([CLT-accounts-network-and-sysusers §3](CLT-accounts-network-and-sysusers.md),
  [CLT-accounts-network-and-sysusers §5](CLT-accounts-network-and-sysusers.md)), and `dpkg` and
  `rpm` would not know the host has the Client.
- **Submitting to winget from the release run with `wingetcreate`.** It needs a personal access
  token with write access to a fork, held by the release workflow. The maintainer chose to keep the
  submission by hand.
- **Validating the manifest with `winget validate` in the release run.** The GitHub Windows runner
  images do not list winget, and its presence there is not documented. A test checks the required
  fields instead, and the maintainer validates before the submission.

## Sources / Prior art

- winget manifest schema 1.28.0, its required fields and the multi-file form:
  <https://github.com/microsoft/winget-cli/tree/master/schemas/JSON/manifests/v1.28.0>,
  <https://github.com/microsoft/winget-pkgs/blob/master/doc/manifest/schema/1.28.0/installer.md>.
- winget-pkgs authoring, the manifest path, and validation:
  <https://github.com/microsoft/winget-pkgs/blob/master/doc/Authoring.md>,
  <https://github.com/microsoft/winget-pkgs/blob/master/doc/Validation.md>,
  <https://github.com/microsoft/winget-pkgs/blob/master/.github/PULL_REQUEST_TEMPLATE.md>.
- `winget install --custom` and `--override`:
  <https://github.com/microsoft/winget-cli/blob/master/doc/windows/package-manager/winget/install.md>.
- GitHub runner image software lists, which name no winget:
  <https://github.com/actions/runner-images/blob/main/images/windows/Windows2025-Readme.md>.

## Consequences

- Positive: a Linux host installs the Client with one line, and the line checks what it installs.
  A Windows administrator installs it with `winget`. Both end in the native package and in
  `service install`, the one install path.
- Negative / trade-offs: `curl … | sh` asks the operator to trust a script run as root. The script
  is short, attested, and readable before it runs. winget's validation scans an unsigned installer
  that registers a service. It may hold the submission for manual review.
- Follow-ups: reading the `.msi`'s `ProductCode` into the manifest; submitting from the release
  run once the maintainer wants it.

## Enforcement

These tests carry `Verifies: CLT-install-script-and-winget`, in
[`crates/fleet-tools/tests/install_script.rs`](../../crates/fleet-tools/tests/install_script.rs):

- `the_script_installs_the_deb_where_dpkg_exists_else_the_rpm` (clause 3);
- `a_package_that_does_not_match_its_checksum_is_not_installed` (clause 4);
- `the_script_refuses_another_architecture_and_a_user_other_than_root` (clause 2);
- `endpoint_and_its_companions_pass_on_to_service_install` (clause 5);
- `companions_without_an_endpoint_are_refused_before_any_download` (clause 5);
- `the_rendered_script_names_its_release_and_runs_only_on_its_last_line` (clauses 1 and 6);
- `the_winget_manifest_carries_every_required_field_and_the_msi_identity` (clauses 7 and 8).

**Not mechanically decidable:** clause 10, the maintainer's submission, is a step outside the
repository.
