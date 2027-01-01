# OpAMP Fleet

[![Release](https://img.shields.io/github/v/release/mbrigl/opamp-fleet?display_name=release&label=release)](https://github.com/mbrigl/opamp-fleet/releases/latest)
[![CI](https://github.com/mbrigl/opamp-fleet/actions/workflows/ci.yml/badge.svg)](https://github.com/mbrigl/opamp-fleet/actions/workflows/ci.yml)
[![Checks](https://github.com/mbrigl/opamp-fleet/actions/workflows/checks.yml/badge.svg)](https://github.com/mbrigl/opamp-fleet/actions/workflows/checks.yml)
[![Audit](https://github.com/mbrigl/opamp-fleet/actions/workflows/audit.yml/badge.svg)](https://github.com/mbrigl/opamp-fleet/actions/workflows/audit.yml)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue)](LICENSE)

**OpAMP Fleet** manages a fleet of telemetry agents over OpenTelemetry
[OpAMP](https://opentelemetry.io/docs/specs/opamp/), written in Rust: a **Server** that decides what
every agent runs, and a **Client** that runs the agents of a host and reports what they really run
— OpenTelemetry Collectors and agents that never spoke OpAMP alike.

> **📖 Running it? Read the [User Manual](docs/manual/README.md).** Setting up a fleet for the
> first time? Start with [Setting up a fleet](docs/manual/setup.md).

> Working on it? The rules for humans and coding agents alike are in [`AGENTS.md`](AGENTS.md).

## Overview

A fleet of agents, each configured by a local file, drifts: changing what a hundred agents do means
reaching a hundred machines, and nobody can say for certain what each one actually runs. OpAMP
closes that loop — an agent takes its configuration over the protocol and reports back what it
applied and how it is doing. OpAMP Fleet implements both ends:

- **Server** — an API-first control plane on Linux. It holds what the fleet should run, tracks what
  each agent reports, and reconfigures only an agent whose configuration differs. Its contract is
  an OpenAPI-described REST API, so any portal can drive it; the bundled UI is deliberately simple.
- **Client** — one process, installed as an OS service on Linux, macOS and Windows, that updates
  itself from a signed package. In **Supervisor Mode** it runs many Supervisors, each managing one
  process; in **Gateway Mode** it folds other Clients' connections onto a few upstream ones. Both
  modes combine on one host.
- **Kinds behind a hexagonal core** — a Supervisor's kind knows its agent: `collector` serves every
  OpenTelemetry Collector, `command` runs any other program and watches it from outside. A new kind
  of agent is a new kind behind the same ports; the core does not change.
- **The protocol on the record** — both ends implement OpAMP as completely as it allows, against a
  pinned version, and [`docs/CONFORMANCE.md`](docs/CONFORMANCE.md) states each capability's status.

The [specification](docs/SPECIFICATION.md) holds the goals, the vocabulary and the non-goals; the
[Architecture Decision Records](docs/adr/) hold the reasoning behind every structural choice.
[`docs/HARDENING.md`](docs/HARDENING.md) collects candidate hardening measures as a backlog.

## Architecture

![The Server with its Operator and Agent planes, the Client with Supervisor Mode and Gateway Mode, and the agents, Collectors and downstream Clients they serve](docs/images/architecture.png)

*The image carries its [Excalidraw](https://excalidraw.com) scene: open the PNG there to edit it,
and export it again with "Embed scene" switched on.*

The Server sees only **Agents**, told apart by `instance_uid` and never by the connection that
carried them: a Supervisor's process, a Collector reporting through its own `opampextension`, and a
Client several hops behind a Gateway look alike to it. Every connection to the **Agent plane** is
TLS 1.3 with a client certificate, which the Server's CA issues once an operator approves a host's
enrolment. The **Operator plane** — the REST API and the UI — is a listener of its own and stays on
the loopback unless it is published behind a password. How the code is cut into crates and modules
is in [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md).

## Prerequisites

- [VS Code](https://code.visualstudio.com/) with the
  [Dev Containers](https://marketplace.visualstudio.com/items?itemName=ms-vscode-remote.remote-containers)
  extension, or any DevContainer-compatible IDE
- Docker / Podman (rootless) available on the host
- Outside the Dev Container: [`nuc`](https://github.com/hivevm/nuc-tools/releases) for the git
  hooks ([NUC-hooks-and-index-run-nuc](docs/adr/NUC-hooks-and-index-run-nuc.md)), and bash 4.4 or
  later, which macOS does not ship, for the project's own scripts and their self-tests
  ([NUC-checks-run-by-nuc §6](docs/adr/NUC-checks-run-by-nuc.md))

## Getting Started

1. Open the repository in VS Code and choose **Reopen in Container**. The Dev Container and the
   preconfigured agent extensions build automatically, and the container enables the repository's
   git hooks with the merge settings they rely on ([Git hooks](CONTRIBUTING.md#git-hooks)). Working
   outside the container? Run the commands listed there yourself, once per clone.
2. Authenticate your coding agent inside the container (for Claude Code: `claude login`).
3. Start working with the agent. Drive the work from the specification and the ADRs.

## Build, Test & Run

One Cargo workspace on Rust stable, which the Dev Container provides; its twelve crates are
described in [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md). This section is the single source of
the build, test and run commands, for humans and agents alike.
[`scripts/check-rust.sh`](scripts/check-rust.sh) runs the build, test and lint commands and the
first three rows of the table below, locally through `nuc gate` before every push and in CI as the
`rust` job of [`ci.yml`](.github/workflows/ci.yml), which also release-builds the Client for Linux,
Windows and macOS and the Server for Linux. `check-rust.sh` runs the structural tests first, each as
`cargo test --workspace --test <name>`, then the build, the tests and the lints. A structural test
is a file of `crates/*/tests/` whose first line begins `//! Structural:`. A change those tests
refuse thus fails before the workspace's build.

Locally, `nuc gate` runs `check-rust.sh` with `--changed`, as [`nuc.toml`](nuc.toml) declares it
(DEV-local-gate-scopes-affected-crates). It then checks only the affected crates: the crates the
branch changed and every crate that depends on them. Their build, tests and lints run, and so do the
per-feature lints of `hivevm-opamp-connect`, `hivevm-pki`, `hivevm-tls` and `hivevm-transport`, the
runs of `hivevm-pki` and `hivevm-tls` without `post-quantum`, the check of the programs without it
and the per-kind lints of `fleet-agent` when those are affected, their token tests, and the fuzz
check when `fuzz/` or a crate it depends on is affected. `fleet-agent` is linted and tested without
a kind only when it declares a kind. The structural tests, the dependency-graph checks and the
format check run in every scope, and the other tests that read the tree run on their own where their
crate is not affected. The release builds of the Client and the Server run only when the program or
a crate it links changed. A change to the root `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`,
`.cargo/`, the check itself or a library it sources checks the whole workspace, and so does a run on
`main` or without a merge base. The first line of the run names the affected crates. CI checks the
whole workspace and builds all programs on every pull request
([DEV-local-gate-scopes-affected-crates](docs/adr/DEV-local-gate-scopes-affected-crates.md)).

- **Build:** `cargo build --workspace`
- **Test:** `cargo nextest run --workspace --retries 0 && cargo test --workspace --doc`. The tests
  run under cargo-nextest 0.9.152, which the Dev Container installs
  (`cargo install --locked cargo-nextest@0.9.152` elsewhere), each in a process of its own and
  without a retry. cargo-nextest runs no doctests, so `cargo test --doc` runs them.
  [`.config/nextest.toml`](.config/nextest.toml) declares the serial group
  [DEV-tests-nextest-sensor-chromium](docs/adr/DEV-tests-nextest-sensor-chromium.md) names, empty
  while no test needs it. The tests of the bundled UI drive headless Chromium, which the Dev
  Container installs (`sudo apt-get install --no-install-recommends chromium` elsewhere). They start
  `chromium` on `PATH`, or the executable `CHROME` names, and fail without it
  ([DEV-tests-nextest-sensor-chromium](docs/adr/DEV-tests-nextest-sensor-chromium.md)).
- **Lint:** `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings`
- **Package the libraries:** `scripts/check-libraries-package.sh` packages every crate whose
  manifest sets `publish = true` in one `cargo package --locked` run, builds each from its
  package, and checks the metadata a registry asks for. CI runs it as the `libraries-package` job
  of [`ci.yml`](.github/workflows/ci.yml). `nuc gate` runs its self-test and the check without
  `--package`, the metadata alone, since cargo reads the registry's index for the packaging
  ([DEV-libraries-packaged-before-published](docs/adr/DEV-libraries-packaged-before-published.md)).
- **Before a commit:** `scripts/check-staged.sh` reads what is staged, in seconds: the manual and
  the role of a new module. `nuc gate` does not run it, since it reads the index and not the
  commits a push sends; the gate runs each of those checks whole.
- **Make development certificates:** `scripts/dev-pki.sh` writes them, a `server.toml` and a
  `supervisor.toml` to `.dev-pki/`; `scripts/seed_test_configs.sh --enrol` approves the development
  Client's enrolment; `scripts/dev-pki.sh --repoint` repoints a set that moved with the checkout
- **Run the Server:** `cargo run -p fleet-server -- --config .dev-pki/server.toml`
- **Run the Client:** `cargo run -p fleet-agent -- --config .dev-pki/supervisor.toml`
- **Run the operator tool:** `cargo run --bin opamp-fleetctl -- package fetch` (a known agent's
  release, handed to the Server), `-- package --help` (build, hash and sign an artifact) or
  `-- pki --help` (the fleet's certificates), documented in [the manual](docs/manual/tools.md)

The checks beyond these, each for what the plain build cannot show:

| Check | Command | When, and what it needs |
|---|---|---|
| `hivevm-opamp-connect` per feature | `for f in "" client server; do cargo clippy -p hivevm-opamp-connect --all-targets --no-default-features --features "$f" -- -D warnings; done` | each feature stands alone; `hivevm-opamp` has no feature (DEV-communication-libraries-count-senders §2); run by `check-rust.sh` |
| `hivevm-pki` per feature | `for f in "" issue post-quantum issue,post-quantum; do cargo clippy -p hivevm-pki --all-targets --no-default-features --features "$f" -- -D warnings; done` | each feature stands alone, and a default build carries no ML-DSA code (DEV-communication-libraries-count-senders §2, DEV-libraries-packaged-before-published §7); run by `check-rust.sh` |
| `hivevm-pki` without `post-quantum` | `cargo nextest run -p hivevm-pki --no-default-features --features issue --retries 0` and `cargo test` with the same package and features and `--doc` | the products' development dependencies turn the feature on in every test build of the workspace, so the default code of `hivevm-pki` is tested in its own run (SEC-post-quantum-hybrid §6); run by `check-rust.sh` where `hivevm-pki` is affected |
| `hivevm-tls` without `post-quantum` | `cargo nextest run -p hivevm-tls --no-default-features --features client --retries 0` and `cargo test` with the same package and features and `--doc` | the products' development dependencies turn the feature on in every test build of the workspace, so the default code of `hivevm-tls` is tested in its own run (SEC-post-quantum-hybrid §6); run by `check-rust.sh` where `hivevm-tls` is affected |
| the Client issues nothing | `cargo tree -p fleet-agent -e normal --target all --all-features --format '{p} [{f}]'` shows `hivevm-pki` without `issue` | the Client links no issuing code; only its tests turn `issue` on, and a build of several packages unifies their features, so the graph of `fleet-agent` alone is read (DEV-libraries-packaged-before-published §7); run by `check-rust.sh` |
| `hivevm-tls` per feature | `for f in "" client post-quantum client,post-quantum; do cargo clippy -p hivevm-tls --all-targets --no-default-features --features "$f" -- -D warnings; done` | each feature stands alone, and a default build carries neither `ml-dsa` nor `libcrux-ml-kem` (DEV-communication-libraries-count-senders §2, DEV-communication-libraries-count-senders §10); run by `check-rust.sh` |
| `hivevm-opamp-connect` links no `hivevm-pki` | `cargo tree -p hivevm-opamp-connect -e normal --target all --no-default-features --features client,server --format '{p}'` names no `hivevm-pki` | `hivevm-tls` takes `hivevm-pki` only behind its own `post-quantum`, which `hivevm-opamp-connect` never turns on, and the graph of `hivevm-opamp-connect` alone is read, since a build of several packages unifies their features (DEV-communication-libraries-count-senders §10, DEV-libraries-packaged-before-published §8, SEC-post-quantum-hybrid §2); run by `check-rust.sh` |
| `hivevm-transport` per feature | `for f in "" response client server; do cargo clippy -p hivevm-transport --all-targets --no-default-features --features "$f" -- -D warnings; done` | each feature stands alone (DEV-communication-libraries-count-senders §2); run by `check-rust.sh` |
| `hivevm-transport` without a feature has no dependency | `cargo tree -p hivevm-transport -e normal,build --target all --format '{p}'` names `hivevm-transport` alone | a build without a feature is the loopback rule, and the graph of `hivevm-transport` alone is read (DEV-communication-libraries-count-senders §11); run by `check-rust.sh` |
| fewer Supervisor kinds | `cargo clippy -p fleet-agent --all-targets --no-default-features -- -D warnings`, the same with `--features <kind>` for each feature of its `[features]` table but `default`, and `cargo test -p fleet-agent --no-default-features` | each wrapped kind is a feature, all on by default, so only these show that a build leaving one out compiles and refuses its `type` (CLT-plugins-act-through-the-core); run by `check-rust.sh` |
| `post-quantum` feature | `cargo tree --workspace -e normal,build --target all` names neither `ml-dsa` nor `libcrux-ml-kem`, and with `--features fleet-agent/post-quantum,fleet-server/post-quantum,fleet-server-ha/post-quantum,fleet-tools/post-quantum` names both; for each `x509-cert` the first graph names, `cargo tree --workspace -e normal,build --target all -i x509-cert@<version> --depth 1` names no `hivevm-pki`; `cargo check -p fleet-agent -p fleet-server -p fleet-server-ha -p fleet-tools --lib --bins` | ML-DSA-65 and the hybrid TLS key exchange X25519MLKEM768 are only in a build with the feature, off by default and on in every release artifact (SEC-post-quantum-hybrid). Only `hivevm-pki` and `hivevm-tls` carry it, and the products' development dependencies turn it on there, so the workspace is built, tested and linted once, with it; the two rows on `hivevm-pki` and `hivevm-tls` without `post-quantum` test their default code, and the check compiles each program without it (SEC-post-quantum-hybrid §6); run by `check-rust.sh`, the check where a program is affected |
| Windows build | `cargo xwin clippy -p fleet-agent --all-targets --target x86_64-pc-windows-msvc -- -D warnings` | on a change to platform-gated code; needs `cargo install cargo-xwin`, `rustup target add x86_64-pc-windows-msvc`, and `llvm`, `clang` and `lld`, all of which the Dev Container installs; its first run downloads the Microsoft CRT and Windows SDK under Microsoft's licence terms; `scripts/check-client-platform.sh`, and so `nuc gate`, runs it on Linux where cargo-xwin and the target are installed; CI builds the Client on Windows |
| supply chain | `cargo deny check` | as [`deny.toml`](deny.toml) sets it, on the targets the release builds (SEC-post-quantum-hybrid); needs `cargo install cargo-deny`, which the Dev Container installs at the version CI installs; `scripts/check-deny.sh`, and so `nuc gate`, checks `Cargo.lock` and `fuzz/Cargo.lock`; the `Security audit` workflow runs it weekly and on lockfile changes |
| fuzz targets build | `cargo check --manifest-path fuzz/Cargo.toml` | `fuzz/` is a workspace of its own, which `--workspace` never compiles; stable suffices; run by `check-rust.sh` |
| fuzzing | `cargo +nightly fuzz run <target> fuzz/corpus/<target> fuzz/seeds/<target>` | the targets are in [`fuzz/Cargo.toml`](fuzz/Cargo.toml); needs `cargo install cargo-fuzz` and nightly; the `Fuzz` workflow runs them daily |
| interop with `opamp-go` | `cargo test -p fleet-agent --test interop_opamp_go -- --ignored --nocapture --test-threads=1` | needs a Go toolchain, which the Dev Container does not ship; the `Interop` workflow runs it weekly; see [`interop/README.md`](interop/README.md) |
| interop with the Collector | `OTELCOL_CONTRIB=<path> cargo test -p fleet-agent --test interop_collector -- --ignored --nocapture` | needs the `otelcol-contrib` that [`scripts/lib/otelcol.sh`](scripts/lib/otelcol.sh) pins, which `scripts/install_tools.sh` installs on instruction; without `OTELCOL_CONTRIB` the test looks on the `PATH`; `scripts/check-interop.sh` runs it beside `opamp-go`, and the `Interop` workflow weekly (API-protocol-held-by-two-oracles §21) |
| the stores | `scripts/check-store.sh s3` and `scripts/check-store.sh postgres` | against a real S3-compatible store and PostgreSQL, named by the `FLEET_TEST_S3_*` and `FLEET_TEST_POSTGRES_*` variables, and `postgres` against a bucket too, for a Server on both; [`observability/`](observability/README.md) provides them; `nuc gate` runs both when they are named, and so do the `s3-store` and `postgres-store` jobs on every pull request |
| service smoke | `FLEET_SMOKE_THROWAWAY=1 scripts/check-service-smoke.sh` | registers services and accounts, so a throwaway machine only; see [below](#the-service-smoke-test) |

Both binaries read a TOML file; every setting has a default except the TLS material. The annotated
examples are in [`config/`](config/).

### Releases

The version is `[workspace.package] version` in [`Cargo.toml`](Cargo.toml), so bumping it is a
reviewed commit. The `Release` workflow makes the `version/*` tag from it, then builds and publishes
the Client's archive and native packages per platform, the two install scripts and the winget
manifest, the operator tool, an SBOM beside each, `SHA256SUMS`, and the Server's images
`ghcr.io/mbrigl/opamp-fleet-server:<version>` and, of `server-ha`,
`ghcr.io/mbrigl/opamp-fleet-server-ha:<version>`, every one attested
(OPS-each-program-stamps-its-version, OPS-releases-glibc-floor-installers). Started with `dry_run`,
the default, it builds everything and publishes nothing. How an operator checks a
download is in [the manual](docs/manual/tools.md#getting-it), and the image in
[the Server's manual](docs/manual/server.md#in-a-container).

### The service smoke test

The `Service smoke` workflow installs the Client as a real service on Linux, macOS and Windows,
weekly and on demand: install, start, the Agent appearing in the fleet, its process killed and
restarted by the manager, a stop that stays stopped, uninstall, and an install that enrols with a
`bootstrap.p12`. Its test is `#[ignore]`d, so an ordinary `cargo test` installs nothing.

What still needs a human, per platform:

- starting at **boot**, the service's
  [log](docs/manual/client-logging-audit.md#where-the-services-logs-are), and the Agent in the
  fleet UI;
- an **SELinux-enforcing host**: the `.rpm` install must start, and a service dying with
  `status=203/EXEC` and an AVC denial is the failure CLT-installed-service-and-layout §12 prevents;
- each wrapped kind under the packaged account `opamp-fleet` and under `--run-as root`: it starts,
  reports, and its `sudo` or setuid helpers still work (CLT-service-accounts-sysusers-network).

## Usage

The [quick start](docs/manual/README.md#quick-start-a-closed-loop-on-one-machine) in the User Manual
closes the loop on one machine: a Server, a Client, a Configuration rolled out through a
Deployment, and the Agent reporting it applied. From there:

- [Setting up a fleet](docs/manual/setup.md) — the certificates, both configurations, enrolment;
- [Rollout walkthrough](docs/manual/rollout.md) — an artifact built, signed, uploaded, rolled out;
- [Running the Client as an OS service](docs/manual/client-install.md#running-it-as-an-os-service);
- [Several Server instances](docs/manual/server.md#several-instances) on PostgreSQL and S3, with
  the program `server-ha`, the records moved by its `migrate-to-postgres` and the artifacts by its
  `blobs-to-s3`;
- [the REST API](docs/manual/server.md#the-rest-api), whose contract is the OpenAPI document at
  `/api/v1/openapi.json`.

## Template

- **Template release:** v0.20.0 — the release of [NUC](https://github.com/hivevm/nuc) this
  repository carries; a project moves the line when it takes up a later one
  ([NUC-releases-are-semver-tags §5](docs/adr/NUC-releases-are-semver-tags.md)).

## Contributing

See [`CONTRIBUTING.md`](CONTRIBUTING.md) for the workflow (specification- and ADR-driven, small
reviewable changes), the project layout, the Dev Container, the coding agents, the git hooks, the
integration branches, and the repository settings, and [`CODE_OF_CONDUCT.md`](CODE_OF_CONDUCT.md)
for the community standards we expect of everyone taking part. Security issues: please follow
[`SECURITY.md`](SECURITY.md) instead of opening a public issue.

## License

Released under the Apache License 2.0 — see [`LICENSE`](LICENSE) and [`NOTICE`](NOTICE).
