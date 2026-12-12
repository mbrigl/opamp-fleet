# DEV-tests-run-by-nextest: The Rust check runs the workspace's tests under cargo-nextest at one pinned version, the doctests under `cargo test --doc`, without retries, and a named group of order-dependent tests one at a time

- **Status:** 🟢 accepted
- **Date:** 2026-12-08
- **Deciders:** Markus Brigl
- **Applies to:** the test runs of `scripts/check-rust.sh`, the one pass and the runs of `hivevm-pki` and `hivevm-tls` without `post-quantum`, and its self-test `scripts/test-check-rust.sh`, `.config/nextest.toml`, the cargo-nextest install of `.devcontainer/devcontainer.json` and of the `rust` job of `.github/workflows/checks.yml`, and the test commands of `README.md` (*Build, Test & Run*)

## Context

`scripts/check-rust.sh` ran the workspace's tests with `cargo test`, in two passes: once as the
workspace stood, and once with the `post-quantum` feature of each crate that had it; since
2026-12-10 one pass runs them
([DEV-post-quantum-in-tls-pki §6](DEV-post-quantum-in-tls-pki.md)). The local run
was scoped to the affected crates on 2026-12-07
([DEV-local-pq-tests-what-differs](DEV-local-pq-tests-what-differs.md)). That scope left the test
runner out, as a later decision after a measurement. Ticket 01 of the plan for fast local checks
took that measurement on 2026-12-07, with cargo-nextest 0.9.152, `--retries 0` and `--no-fail-fast`,
nothing in the repository changed:

| scope | `cargo test` (s) | `cargo nextest run` (s) | nextest result |
|---|---|---|---|
| workspace | 303 (326 in the parts run) | 72 to 73 | 2934 tests: 2924 passed, 10 failed, 14 skipped |
| `fleet-tools` alone | 2 | 1 | 133 passed |
| doctests, `cargo test --workspace --doc` | 2 | not run: nextest runs no doctests | - |

The workspace's tests take about a quarter of the time under cargo-nextest. The gain comes from
the parallelism across test binaries: `cargo test` runs one binary after the other, and
cargo-nextest runs each test in a process of its own, all binaries at once.

That process per test is also why ten tests fail under cargo-nextest that pass under `cargo test`.
Each leans on state that another test of its binary leaves in the shared process or in a shared
checkout:

- `fleet-agent`'s `gateway_tls` and `fleet-server`'s `packages`: reqwest panics with "No rustls
  crypto provider is configured". Another test of the binary installs the process-wide provider,
  and these tests do not install it themselves.
- `fleet-agent`'s `self_update_e2e` (six tests): the tests race on the shared checkout
  `target/tmp/newer-client/checkout` (`.git/shallow.lock: File exists`). An in-process guard
  serialises them under `cargo test` and cannot under cargo-nextest.
- `fleet-server`'s `audit_export` (one test): "the server never came up".

Each is a hidden order dependence, and so a defect by
[`AGENTS.md` §5](../../AGENTS.md#5-quality-bar--definition-of-done).
One of them, `the_gateway_serves_no_artifact_it_relayed_no_offer_for` in `gateway_tls`, needs only
the call to `hivevm_tls::install_ring_provider` that its neighbours already make. The others need a
rewrite of their fixtures, which the maintainer does not want to wait for.

The Dev Container and CI already install one Cargo tool at one pinned version: cargo-deny. The Dev
Container runs `cargo install --locked cargo-deny@<version>`. The workflows install it with the
pinned `taiki-e/install-action` and `tool: cargo-deny@<version>`. `scripts/check-build-hardening.sh`
fails where the versions differ.

The maintainer decided for cargo-nextest on these numbers on 2026-12-07 and 2026-12-08.

## Decision

We will run the workspace's tests in every test run of `scripts/check-rust.sh` under cargo-nextest
at one pinned version, the doctests under `cargo test --doc`.

1. **Runner.**
   - The one pass, and the runs of `hivevm-pki` and `hivevm-tls` without `post-quantum`
     ([DEV-post-quantum-in-tls-pki §6](DEV-post-quantum-in-tls-pki.md)), must run their tests with
     `cargo nextest run`.
   - This holds in both modes: the whole workspace, and the affected crates under `--changed`.
   - Each run must select the same crates and features for cargo-nextest as for its build.
   - The variables that name a store or the G-20 stack must stay unset for these runs, as for the
     runs they replace.
2. **Doctests.**
   - Each run must run the doctests of its selection with `cargo test --doc`.
   - cargo-nextest runs no doctests, so no doctest is left out.
3. **No retries.**
   - Every run of cargo-nextest must pass `--retries 0`.
   - `.config/nextest.toml` must not configure a retry.
   - A test that fails once fails the run.
4. **The serial group.**
   - `.config/nextest.toml` must declare one test group with `max-threads = 1`.
   - The group must hold the tests that fail under cargo-nextest when run beside the others, each
     named by its binary and its name.
   - The tests of `gateway_tls` and `packages` that installed no rustls provider install it
     themselves since `cca3d8478`, and `audit_export` takes a port reserved across processes since
     `7366316ab`. The group held the seven tests of `self_update_e2e` from the adoption of
     cargo-nextest. They left it in `93296254b`, holding their order across processes by lock files.
     The group holds no test since then.
   - `the_gateway_serves_no_artifact_it_relayed_no_offer_for` must not join the group. It must call
     `hivevm_tls::install_ring_provider` itself.
   - A test must not join the group to hide a new failure. Only an ADR may widen the group.
   - A test whose order dependence is fixed must leave the group in the same change.
5. **One pinned version.**
   - The Dev Container must install cargo-nextest with `cargo install --locked
     cargo-nextest@<version>`, as it installs cargo-deny.
   - The `rust` job of `checks.yml` must install cargo-nextest through the pinned
     `taiki-e/install-action` with `tool: cargo-nextest@<version>`, as the workflows install
     cargo-deny.
   - Both must name the same version, 0.9.152 when this ADR is accepted.
6. **Missing runner.** Without cargo-nextest on `PATH`, `scripts/check-rust.sh` must fail and name
   the install command. It must not fall back to `cargo test`.

**Out of scope:**

- the other runs of `cargo test` in `scripts/check-rust.sh`:
  - the tests that read the tree;
  - the second run of the token tests, with their output shown;
  - the tests of `fleet-agent` without any kind;
- the test jobs of the Client on Windows and macOS, and every other workflow;
- the rewrite of the tests in the serial group;
- a `cargo test` that a developer runs by hand.

## Latitude

None.

## Alternatives considered

- **Stay on `cargo test`.** It needs no new tool and no fixes. It costs about 230 s on each run of
  the whole workspace, in CI and before every push that runs the whole workspace.
- **Fix the ten tests first, then adopt cargo-nextest with no serial group.** The record would hold
  no known defect. The maintainer did not want the gain to wait for the rewrite of the
  `self_update_e2e` fixture and of `audit_export`. The serial group keeps the tests running and
  names them, and the fixes can follow one by one.
- **Put the four binaries whole into the serial group.** It is the shortest filter. It would run
  the tests of `packages` and `gateway_tls` that are not order-dependent one at a time, too. A
  filter by test name keeps the group to the defects.
- **Retries on, such as `--retries 2`.** A retry turns a flaky test green. A flaky test is a defect,
  and [`AGENTS.md` §5](../../AGENTS.md#5-quality-bar--definition-of-done) forbids re-running one
  until it passes.
- **Install cargo-nextest unpinned, or let each developer install it.** A local run and CI could
  then disagree on a version. cargo-deny already shows the pinned path.
- **cargo-nextest only in CI, `cargo test` locally.** The local gate is where the time hurts most,
  and two runners would let a test pass locally that fails in CI.

## Sources / Prior art

- The measurement of ticket 01 of the plan for fast local checks, 2026-12-07, above.
- cargo-nextest, "How nextest works": "cargo-nextest then executes each individual test in a
  separate process, in parallel." <https://nexte.st/docs/design/how-it-works/>
- cargo-nextest, "Running tests": "Doctests are currently not supported because of limitations in
  stable Rust. For now, run doctests in a separate step with `cargo test --doc`." Also the option
  `--retries`. <https://nexte.st/docs/running/>
- cargo-nextest, "Test groups": a group declared in `[test-groups]` of `.config/nextest.toml` with
  `max-threads`, and tests assigned to it by a `filter` in `[[profile.default.overrides]]`.
  <https://nexte.st/docs/configuration/test-groups/>
- The golden path for a pinned Cargo tool: cargo-deny in `.devcontainer/devcontainer.json`, in the
  workflows through `taiki-e/install-action`, and clause 8 of `scripts/check-build-hardening.sh`.

## Consequences

- Positive: the tests of the whole workspace take about 73 s instead of about 303 s. This shortens
  CI's `rust` job and every local run of the whole workspace.
- Positive: cargo-nextest runs each test in a process of its own. A new test that leans on another
  test's state fails at once instead of hiding.
- Negative: the serial group is a known defect that the record carries. The group is to be retired
  test by test, and the whole group with the last fix. The last test left it in `93296254b`; the
  declaration of clause 4 still stands, and retiring it is open.
- Negative: the toolchain gains a tool to keep current. Its version has to move in two places at
  once, and a container created before a bump keeps its old binary.
- Negative: each run takes the tests in two steps, cargo-nextest and `cargo test --doc`.
- Relation to the record:
  - This ADR takes up the runner that
    [DEV-local-pq-tests-what-differs](DEV-local-pq-tests-what-differs.md) leaves out of scope. It
    keeps that ADR's scope, modes and gates as they stand.
  - [DEV-ten-crates-drivers-apart §15](DEV-ten-crates-drivers-apart.md) names this ADR's runner for
    CI's tests on Linux, and `cargo test --doc` for the doctests. This ADR changes the runner of the
    workspace's tests, not what they gate.
  - The install in the `rust` job uses an action pinned by
    [OPS-actions-pinned-by-sha](OPS-actions-pinned-by-sha.md), which the workflows already use for
    cargo-deny. It adds no new third-party action.
  - It extends or narrows no `NUC-` clause.
- The fixes the measurement asked for have landed, so the follow-ups it named are done: the
  providers, the lock files of `self_update_e2e` and the port of `audit_export` (clause 4).
- Follow-ups:
  - whether `scripts/check-build-hardening.sh` compares the cargo-nextest version of the two
    installs, as its clause 8 does for cargo-deny;
  - whether the remaining `cargo test` runs of `scripts/check-rust.sh` move to cargo-nextest.

## Enforcement

The self-test `scripts/test-check-rust.sh` cites this ADR with a `Verifies:` marker. It runs
`scripts/check-rust.sh` with its stub `cargo` and asserts:

- that each run takes `cargo nextest run` with `--retries 0`, in both modes (clause 1, clause 3);
- that each run takes `cargo test --doc` on the same selection (clause 2);
- that the store and G-20 variables are unset for the cargo-nextest runs (clause 1);
- that a failing cargo-nextest run fails the check (clause 3);
- that a missing cargo-nextest fails the check and names the install command (clause 6);
- that `.config/nextest.toml` configures no retry, and declares the serial group with
  `max-threads = 1` (clause 3, clause 4);
- that `.devcontainer/devcontainer.json` and the `rust` job of `checks.yml` install cargo-nextest at
  the same version (clause 5).

CI's `rust` job runs the whole workspace under cargo-nextest on every pull request.

**Not mechanically decidable:** the review judges whether a test that joins the serial group comes
with an ADR that widens the group (clause 4).
