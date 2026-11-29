# Spec: Client hardening — measures, a self-update that waits, static Linux builds, one-line installs

## Problem

An operator who runs the Client at scale meets four gaps:

- A Gateway is a black box. Its own metrics are those of any Client. Nothing counts the hosts it
  carries, what it refuses, or how its package cache serves. A package download is a span and
  nothing else, so its duration and size do not reach a dashboard.
- A self-update can land while a Supervisor of the same Client is installing a package. Two
  version swaps then overlap on one host, and the restart of the self-update cuts the other
  install short.
- The Linux release binaries link glibc dynamically, built on the newest Ubuntu runner. A local
  build already needs glibc 2.34. Hosts on RHEL 8, Debian 11, Ubuntu 20.04 or SLES 15 cannot start
  the Client at all.
- Installing the Client takes a download, a checksum and a package command per host. Windows
  administrators expect `winget install`, Linux administrators a `curl … | sh` one-liner.

## Solution

- The Client reports what its Gateway does and what its downloads cost, through the same own
  metrics it already sends to the destination the Server offers.
- A self-update that arrives while a Supervisor installs waits for that install to end. The
  Client's own Agent says what it waits for.
- The Linux Client and operator tool ship as static binaries. They run on any Linux of their
  architecture, whatever its C library.
- Each release carries an `install.sh`, which installs that release's `.deb` or `.rpm` after
  checking it against checksums written into the script. Each release also carries a winget
  manifest, which the maintainer submits to the winget community repository.

## Existing behaviour

- Own metrics: CLT-agent-reports-and-measures §15 decides five counted events. They stay as they
  are. The tests of that clause in the telemetry module pin them.
- Self-update: CLT-self-update-signed-package decides staging, proving, committing and rolling
  back. All of it stays. The self-update end-to-end test and the service smoke test pin it.
- Release: OPS-releases-image-probed-by-plane decides five targets, the file names and the
  attestations. The file names stay. The release-workflow test pins the workflow.
- Install: the `.deb` and `.rpm` post-install run `service install`. That stays the one install
  path. `install.sh` calls the package manager and then `service install`.
- Migration: a host on a GNU build self-updates to the static build like to any other version. The
  archive name does not change.

## Goals served

- G-11 — the Client runs and updates itself as an OS service, on every platform.
- G-15 — a Gateway scales connections; an operator sees it carrying them.
- Q-1 — nothing installs without a verified checksum.
- Q-3 — every new release file is attested like the rest.

## User stories

1. As an operator, I want to see how many connections a Gateway carries, so that I can size it.
2. As an operator, I want to see what a Gateway refuses, and why, so that I find a misconfigured
   host behind it.
3. As an operator, I want to see how a Gateway's package cache serves, so that I know a rollout
   reaches the hosts behind it.
4. As an operator, I want the duration and size of each package download, so that I can see a
   slow link before a rollout stalls.
5. As an operator, I want a self-update never to cut a Supervisor's install short, so that a
   rollout of both does not leave a host half-installed.
6. As an operator, I want the Client to run on my older Linux hosts, so that the whole fleet can be
   managed.
7. As an operator, I want to install the Client on a Linux host with one command, so that
   provisioning scripts stay short.
8. As a Windows administrator, I want to install the Client with `winget`, so that it fits my
   tooling.

## Implementation decisions

- The new measures join the counted events of the telemetry module, under the project's metric
  namespace. The Gateway and the download path count where the event happens, as the existing
  events do.
- The Engine holds a verified self-update while any Supervisor has a package installing. It
  installs it once none has. The status of the Client's own Agent names the wait. Once a
  self-update is staged, the Engine hands no further package to a Supervisor.
- The Linux rows of the release build the Client and the operator tool for the musl targets. They
  keep building the Server for the GNU targets, for its image.
- `install.sh` and the winget manifest are rendered from templates in the repository by the
  release run, after the checksums are known. Both are files of the release and subjects of its
  attestation.

## Testing decisions

- Measures: the telemetry module's existing seam, an in-process OTLP receiver, as the tests of
  CLT-agent-reports-and-measures §15 do; the Gateway's own tests for where each event is counted.
- Self-update wait: the Engine's unit seam with a fake Supervisor, and the self-update end-to-end
  test for the handover.
- Static builds: the release-workflow test reads the matrix. The release run asserts that each
  Linux binary is statically linked.
- `install.sh`: a test runs the rendered script under a stub `PATH` (package manager, `curl`) and
  checks the package it picks, the refusal of a bad checksum, and the flags it passes on.
- winget: a test renders the manifest and checks its fields; the release run validates it.

## Out of scope

- Submitting to the winget community repository from the release run.
- apt or yum repositories, Homebrew, Scoop, Chocolatey.
- A PowerShell installer.
- A musl build of the Server or its image.
- Windows on arm64 and 32-bit Linux.
- Supervisor-level resource metrics beyond what CLT-agent-reports-and-measures §15 already samples.

## ADR impact

- Binding: CLT-agent-reports-and-measures, CLT-self-update-signed-package,
  CLT-installed-service-and-state, CLT-modes-and-gateway, OPS-releases-image-probed-by-plane,
  OPS-actions-pinned-by-sha, PKG-signed-packages-and-delivery, and the `NUC-` ADRs the sensor lists.
- New, proposed before implementation:
  - CLT-gateway-and-download-measures, beside CLT-agent-reports-and-measures §15;
  - CLT-self-update-waits-for-installs, the follow-up CLT-self-update-signed-package names;
  - CLT-install-script-and-winget, two install paths beside the native packages;
  - OPS-releases-static-linux-installers, superseding OPS-releases-image-probed-by-plane for the
    musl targets and the two new release files.
