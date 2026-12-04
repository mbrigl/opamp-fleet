# Ticket: A new host requires both signatures from its first start

## What to build

The key reaches a host. `opamp-fleetctl` writes `package-signing-key-ml-dsa.pub` into the fleet
files when it is given the public key. Every installer that reads `package-signing-key.pub` today
— `install.sh`, the `.msi`, `install.ps1`, winget through the `.msi`, and the Linux packages —
reads the new file too and writes `verification_key_ml_dsa` into `supervisor.toml`. A fleet
directory without the file installs exactly as today. The manual tells an operator how to move an
existing host by an edit of its file, and H20 says this step is taken.

## Acceptance criteria

- [ ] Given the fleet-files command with the ML-DSA public key, when it runs, then the directory
      holds `package-signing-key-ml-dsa.pub` beside `package-signing-key.pub`.
- [ ] Given a fleet directory with both files, when `service install --fleet-files` runs, then
      `supervisor.toml` names both keys and the started Client reports the attribute.
- [ ] Given a fleet directory with the new file but not the old one, when it is installed, then the
      install fails naming the missing Ed25519 key.
- [ ] Given a fleet directory without the new file, when it is installed by any installer, then the
      result is what it is today.
- [ ] Given the `.msi` and `install.ps1` with `FLEETFILES`, when they install, then the new key is
      written as on Linux.
- [ ] Given the manual, when an operator looks up how to move an existing host, then the steps are
      there, and `docs/HARDENING.md` H20 and `docs/CONFORMANCE.md` name what this step changed.

## Read first

- Touches: `crates/fleet-tools/src/pki.rs`, `crates/fleet-agent/src/config_init.rs`,
  `crates/fleet-agent/src/cli.rs`, `packaging/install/`, `packaging/windows/supervisor.wxs`,
  `packaging/linux/postinst`, `docs/manual/setup.md`, `docs/manual/client-install-packages.md`,
  `docs/manual/client-config-reference.md`, `docs/HARDENING.md`, `docs/CONFORMANCE.md`,
  `CHANGELOG.md`.
- The record: [PKG-signatures-hybrid-ml-dsa](../../adr/PKG-signatures-hybrid-ml-dsa.md) clause 5;
  [CLT-install-script-and-winget](../../adr/CLT-install-script-and-winget.md),
  [CLT-msi-enrols-in-one-step](../../adr/CLT-msi-enrols-in-one-step.md).
- Golden path: how `package-signing-key.pub` travels from the fleet files into `supervisor.toml`.
- Seam: the `config_init` tests and the fleet-files tests of `opamp-fleetctl`; the installer
  checks the CI runs on Windows.

## Blocked by

- docs/plan/hybrid-package-signatures/01-hybrid-package-offer.md

## Mode

with the human — the Windows installers are checked on a Windows runner only, and a broken `.msi`
strands a host; the human sees the CI run before it merges.
