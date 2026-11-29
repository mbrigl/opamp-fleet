# Ticket: An install script and a winget manifest ship with each release

## What to build

Each release carries `install.sh`, which installs that release's `.deb` or `.rpm` after checking
it against checksums written into it, and three winget manifest files for its `.msi`. A job
`installers` renders both from templates; `publish` attests and releases them.
CLT-install-script-and-winget and OPS-releases-static-linux-installers clauses 3, 5 and 9 decide it.

## Acceptance criteria

- [ ] Given a rendered script and a stub `PATH` with `dpkg` and `apt-get`, when it runs as root on
  `x86_64`, then it downloads the `amd64` `.deb`, checks it and installs it with `apt-get`; with
  `rpm` alone, it installs the `.rpm` with `rpm -U`.
- [ ] Given a package whose bytes do not match the written checksum, when the script runs, then it
  removes the file, installs nothing and exits non-zero.
- [ ] Given `uname -m` other than `x86_64` or `aarch64`, or a user other than root, when the script
  runs, then it exits non-zero naming the reason before any download.
- [ ] Given `--endpoint`, `--fleet-files`, `--bootstrap-password-file` and `--no-self-update`, when
  the script has installed the package, then it runs `opamp-fleet service install` with exactly
  those flags; given any companion without `--endpoint`, it refuses before any download.
- [ ] Given a version, the `.msi`'s URL and its SHA-256, when the manifest is rendered, then the
  three files carry every field the 1.28.0 schema requires, `InstallerType: wix`, `Scope: machine`,
  `ElevationRequirement: elevationRequired` and the `.msi`'s `UpgradeCode`.
- [ ] Given the release workflow, when the release-workflow test reads it, then the `installers`
  job needs `build`, holds no write permission, and uploads its files with a `.sha256` each; and
  `publish` attests, verifies and releases `install.sh` and `*.yaml`.
- [ ] The release notes, the README and `docs/manual/client.md` show the one-line install and the
  winget command with `--custom`.

## Read first

- Touches: `packaging/install/`, `packaging/winget/`, `.github/workflows/release.yml`,
  `crates/fleet-tools/tests/install_script.rs`, `crates/fleet-tools/tests/release_workflow.rs`,
  `docs/manual/client.md`, `README.md`, `CHANGELOG.md`
- CLT-install-script-and-winget (whole); OPS-releases-static-linux-installers clauses 3, 5, 9, 10;
  CLT-self-update-signed-package §3; `packaging/linux/postinst` for what the package already does;
  `packaging/windows/supervisor.wxs` for `ENDPOINT`, `SELFUPDATE` and the `UpgradeCode`.
- Seam: a test that runs the rendered script with `sh` under a stub `PATH` in a temporary
  directory, with `file://` downloads through `OPAMP_FLEET_DOWNLOAD_BASE`.

## Blocked by

- docs/plan/client-hardening/03-static-linux-builds.md (both edit the release workflow and its test)

## Mode

with the human: only a dry run on GitHub proves the `installers` job, and the human starts it.
