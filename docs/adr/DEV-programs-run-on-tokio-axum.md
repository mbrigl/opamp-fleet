# DEV-programs-run-on-tokio-axum: The programs run on `tokio`, `tracing` and `axum`, the UI is static files in the Server, the Client is a library under a thin binary, a configuration is parsed strictly, and CI builds, tests and lints on every platform a program ships on

- **Status:** 🟢 accepted
- **Date:** 2026-12-26
- **Deciders:** Markus Brigl
- **Applies to:** the runtime, the log and the HTTP stack of `crates/fleet-server/`, `crates/fleet-server-ha/` and `crates/fleet-agent/`, the bundled UI under crates/fleet-server/static/, crates/fleet-agent/src/lib.rs and main.rs, the visibility of an item in `crates/fleet-agent/`, the stubs under `crates/fleet-agent/src/bin/`, the strict parse of server.toml and supervisor.toml and of every file a binary reads at startup to restore its state, the `tokio`, `tracing` and `axum` entries of Cargo.toml, and the build, the tests and the lints of the workspace in `scripts/check-rust.sh` and `.github/workflows/ci.yml`
- **Supersedes:** [DEV-programs-on-tokio-and-axum](DEV-programs-on-tokio-and-axum.md)

## Context

**Why this successor.** OPS-product-checks-in-ci-workflow moves the jobs `rust`, `client-windows`
and `client-macos` from `checks.yml` to `ci.yml`, and DEV-tests-nextest-sensor-chromium supersedes
DEV-tests-nextest-events-chromium. This ADR restates DEV-programs-on-tokio-and-axum with that
change, and changes nothing else it decided. Its *Enforcement* names `ci.yml`, and clause 2 cites
DEV-tests-nextest-sensor-chromium. It cites DEV-shared-communication-libraries where it cited the
ADR DEV-shared-communication-libraries supersedes. It splits each sentence that ran past 25 words,
with its meaning kept.

The Server and the Client are network programs that hold many connections at once. Both serve OpAMP:
the Server on its Agent plane, the Client on the Gateway and the Supervisor Endpoint. The Server
also serves a REST API and a UI, which the specification's Non-Goal *Shipping a production UI* caps
at rudimentary. So the programs need a runtime, a log, an HTTP stack and a way to ship the UI.

The Client runs on Linux, Windows and macOS and writes to the host it manages. So the build and the
tests have to run on all three. The tests have to reach its modules from outside the crate and to
spawn real programs on all three platforms.

An operator writes `server.toml` and `supervisor.toml` by hand. A key with a typing error that is
ignored leaves a setting at its default without a word, and a setting here may be a security rule.

These choices came with the first record of the workspace and stood beside the cut of its crates
until the normalization of 2026-12-20. Which crates exist and what each holds is
[DEV-crates-cut-by-concern](DEV-crates-cut-by-concern.md)'s. The protocol's endpoint, the listener
and the TLS are [DEV-shared-communication-libraries](DEV-shared-communication-libraries.md)'s.

## Decision

We will run the programs on `tokio`, `tracing` and `axum`, and embed the UI in the Server as static
files. The Client is built as a library under a thin binary. CI holds the stack to the Definition of
Done on every platform a program ships on. The Client and both Server programs parse their
configuration strictly.

1. **`tokio` and `tracing`.** Both ends run the multi-threaded `tokio` runtime. They log with
   `tracing` and `tracing-subscriber`, structured. `serde` serves the REST API's JSON and the
   configuration files.

2. **`axum` is the workspace's HTTP server stack.**
   - The Server's OpAMP endpoint, REST API and UI are axum routes in one router, upgrades included.
   - The OpAMP endpoint's upgrade is an axum route whose connection `hivevm-transport`'s paced
     upgrade takes over through hyper for `hivevm-opamp-connect`
     ([DEV-shared-communication-libraries §4](DEV-shared-communication-libraries.md)). So
     axum's `ws` feature is off.
   - The OpAMP endpoint of the Server, of the Gateway and of the Supervisor Endpoint is
     `hivevm_opamp_connect::server`'s. The listener it is served on is `hivevm-transport`'s
     ([DEV-shared-communication-libraries §4](DEV-shared-communication-libraries.md) and
     [DEV-shared-communication-libraries §5](DEV-shared-communication-libraries.md)).
   - [SEC-tls13-transports-bounded §13](SEC-tls13-transports-bounded.md) and
     [SEC-tls13-transports-bounded §20](SEC-tls13-transports-bounded.md) decide which listeners
     exist.

3. **The bundled UI is static files embedded in the Server binary.** The UI is plain HTML, CSS and
   JS under `crates/fleet-server/static/`, embedded with `include_str!`. It needs no frontend
   toolchain. The REST API is the contract, and the UI is one client of it.

4. **CI enforces the Definition of Done on this stack.**
   - On Linux, CI builds the workspace and runs its tests under cargo-nextest and its doctests under
     `cargo test --doc` ([DEV-tests-nextest-sensor-chromium](DEV-tests-nextest-sensor-chromium.md)).
     It runs `cargo fmt --check` and `cargo clippy` with warnings denied.
   - CI also checks and tests the Client on Windows and macOS.
   - CI release-builds the Client on all three.
   - CI builds the Server on Linux only.

5. **The Client is a library with a thin binary on top.** `crates/fleet-agent/src/lib.rs` declares
   the module tree. `src/main.rs` keeps only what starting a process needs: parsing the command
   line, handing off to the daemon or the `service` verbs, and the exit code.

6. **Visibility is widened by need.** An item becomes `pub` when a test or another workspace target
   has to reach it. `pub` in the Client means "another target here reaches it", not a published
   interface. An item stays private where widening would expose an invariant only its module can
   hold. Then the test moves to where it can see the item.

7. **Tests reach what they test through the library.**
   - Integration tests import constants rather than restating them.
   - A test that spawns a real program spawns the Client's own cross-platform stubs instead of a
     shell: `stub_agent` and `stub_crasher`, under `crates/fleet-agent/src/bin/`. So the test runs
     on all three platforms.
   - A `#[cfg(unix)]` gate sits only on what is genuinely a Unix fact, such as a file mode.
   - The stubs stay in `fleet-agent`, because `CARGO_BIN_EXE_*` resolves only inside the crate that
     declares them.

8. **A configuration that does not parse fails startup, loudly.**
   - Every setting has a documented default.
   - The parse rejects unknown keys, with `deny_unknown_fields` or the equivalent strict parse for a
     `[[supervisor]]` block's kind-specific keys.
   - An invalid value or a half-written setting is an error that names it.
   - The same holds for a file a binary reads at startup to restore its state. One that does not
     parse fails startup rather than being skipped or silently defaulted.

**Out of scope:**

- how each binary finds its configuration file and whether its environment adds to it
  ([SRV-configuration-toml-and-environment](SRV-configuration-toml-and-environment.md));
- where an installed service looks for its configuration file on each OS
  ([CLT-installed-service-and-layout](CLT-installed-service-and-layout.md)).

## Latitude

None.

## Alternatives considered

- **`actix-web`.** Its own runtime flavour and actor heritage; axum is plain `tokio` and `tower`,
  and is where the OpenTelemetry Rust ecosystem sits.
- **Raw `hyper`.** We would hand-write routing, upgrades and extractors that axum provides as a thin
  layer over hyper anyway.
- **A frontend framework and bundler for the UI.** A Node.js toolchain in the Dev Container and CI
  is a large standing cost for a page the Non-Goal *Shipping a production UI* caps at rudimentary.
- **Resolving the stub from the test binary's directory.** The suite would pass or fail depending on
  the command that ran it.
- **Moving the supervision core into its own crate for testability.** A library target meets the
  need without turning every internal seam into a crate API.
- **YAML.** The OpenTelemetry ecosystem's format, but with indentation and implicit-typing failure
  modes in hand-edited files, and `serde_yaml` is unmaintained.
- **JSON, or environment variables and flags only.** JSON has no comments. Flags cannot carry the
  Client's per-Supervisor structure, and a file is what an installer lays down and an operator
  diffs.

## Sources / Prior art

- The record this one was cut from on 2026-12-20, and the six-, eight- and nine-crate records before
  it, with their sources. They stand in the history of `docs/adr/`.

## Consequences

- Positive: one runtime, one HTTP stack and one logging library serve both ends.
- Positive: each program of the Server is one binary that embeds the UI. The operations that write
  to a host are tested on all three platforms. `crates/fleet-agent` is what runs on a managed host,
  and its manifest says so.
- Negative / trade-offs: `tokio` and axum are a deep commitment; reversing them touches every I/O
  boundary. A UI change needs a Server rebuild.
- Negative / trade-offs: `pub` inside the Client does not mean "interface", and the compiler does
  not warn about a `pub` item nothing uses. Operators coming from OpenTelemetry meet a second format
  for the fleet tooling itself.

## Enforcement

The two tests of the configuration below carry `Verifies: DEV-programs-run-on-tokio-axum`.

- [`.github/workflows/ci.yml`](../../.github/workflows/ci.yml) runs `rust` on Linux and
  `client-windows` and `client-macos` on Windows and macOS (clause 4), and `release-build`
  (clauses 4 and 7).
- The test
  [`crates/fleet-agent/tests/supervisor_process.rs`](../../crates/fleet-agent/tests/supervisor_process.rs)
  spawns `stub_agent` through `CARGO_BIN_EXE_stub_agent` (clause 7). The test
  [`crates/fleet-agent/tests/self_update_e2e.rs`](../../crates/fleet-agent/tests/self_update_e2e.rs)
  imports `fleet_agent::packages::update::EXIT_RESTART_FOR_UPDATE` (clauses 5 and 7).
- `crates/fleet-server/src/config.rs` `rejects_unknown_keys` and
  `crates/fleet-agent/src/config/mod.rs` `rejects_an_unknown_scheme_and_unknown_keys` hold clause 8.

**Not mechanically decidable:** whether a widened item is needed (clause 6). Review judges it.
