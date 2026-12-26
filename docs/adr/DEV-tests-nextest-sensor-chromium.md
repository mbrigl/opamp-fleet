# DEV-tests-nextest-sensor-chromium: Tests run under one pinned cargo-nextest, timed waits need reasons, UI tests drive Chromium

- **Status:** 🟢 accepted
- **Date:** 2026-12-26
- **Deciders:** Markus Brigl
- **Applies to:** the test runs of `scripts/check-rust.sh` and its self-test `scripts/test-check-rust.sh`, `.config/nextest.toml`, the installs of cargo-nextest and Chromium in `.devcontainer/devcontainer.json` and of the `rust` job of `.github/workflows/ci.yml`, the test commands of `README.md` (*Build, Test & Run*), `scripts/report-timed-waits.sh` and its self-test `scripts/test-report-timed-waits.sh` with their `[[check]]` tables in `nuc.toml`, the entry "A test waits for its event, never for a time" of `docs/CONVENTIONS.md`, every sleep and `Duration` literal a change adds to a Rust test under `crates/`, every test that runs the JavaScript of `crates/fleet-server/static/index.html`, the browser tests under `crates/fleet-server/tests/` and their helper, the CDP crate in `[workspace.dependencies]` of `Cargo.toml` and in the `[dev-dependencies]` of `crates/fleet-server/Cargo.toml`, and every document that says what the local gate needs installed
- **Supersedes:** [DEV-tests-nextest-events-chromium](DEV-tests-nextest-events-chromium.md)

## Context

**Why this successor.** Template release v0.15.0 removes the runner `scripts/check-all.sh`,
which ran the timed-waits sensor with `--require` and the pull request's base. `nuc gate` runs the
checks `nuc.toml` declares instead, each with the fixed arguments of its table, so the sensor reads
its default base, the merge base with `origin/main`. OPS-product-checks-in-ci-workflow moves the
`rust` job from `checks.yml` to `ci.yml`. This ADR restates DEV-tests-nextest-events-chromium with
that mechanism, and changes nothing else it decided: clauses 5, 8 and 16 name `nuc.toml` and
`ci.yml`.

This ADR decides how the workspace's tests run and what a test may lean on: the runner, the timed
waits, and the browser that runs the bundled UI.

**The runner.** `scripts/check-rust.sh` runs the workspace's tests in one pass, the `post-quantum`
feature of each crate that has it on
([SEC-post-quantum-hybrid §6](SEC-post-quantum-hybrid.md)). It runs the tests of
`hivevm-pki` and `hivevm-tls` once more without that feature. Locally it runs only the affected
crates under `--changed`
([DEV-local-gate-scopes-affected-crates](DEV-local-gate-scopes-affected-crates.md)), which
leaves the test runner out of scope. A measurement of 2026-12-07 took the runner up, with
cargo-nextest 0.9.152, `--retries 0` and `--no-fail-fast`, nothing in the repository changed:

| scope | `cargo test` (s) | `cargo nextest run` (s) | nextest result |
|---|---|---|---|
| workspace | 303 (326 in the parts run) | 72 to 73 | 2934 tests: 2924 passed, 10 failed, 14 skipped |
| `fleet-tools` alone | 2 | 1 | 133 passed |
| doctests, `cargo test --workspace --doc` | 2 | not run: nextest runs no doctests | - |

The workspace's tests take about a quarter of the time under cargo-nextest. The gain comes from
the parallelism across test binaries: `cargo test` runs one binary after the other, and
cargo-nextest runs each test in a process of its own, all binaries at once.

That process per test made ten tests fail under cargo-nextest that passed under `cargo test`. Each
leaned on state that another test of its binary left in the shared process or in a shared checkout:

- `fleet-agent`'s `gateway_tls` and `fleet-server`'s `packages`: reqwest panicked with "No rustls
  crypto provider is configured". Another test of the binary installed the process-wide provider.
- `fleet-agent`'s `self_update_e2e` (six tests): the tests raced on the shared checkout
  `target/tmp/newer-client/checkout` (`.git/shallow.lock: File exists`).
- `fleet-server`'s `audit_export` (one test): "the server never came up".

Each was a hidden order dependence, and so a defect by
[`AGENTS.md` §5](../../AGENTS.md#5-quality-bar--definition-of-done). All of them are fixed today,
and the serial group that held some of them holds no test.

The Dev Container and CI install cargo-deny at one pinned version: the Dev Container by
`cargo install --locked cargo-deny@<version>`, the workflows by the pinned `taiki-e/install-action`
with `tool: cargo-deny@<version>`. cargo-nextest follows that path. The Client's jobs on Windows
and macOS install cargo-nextest at the same version for their tests of `hivevm-pki` and
`hivevm-tls`; this ADR does not decide those jobs.

**The timed waits.** The convention "A test waits for its event, never for a time" of
[`docs/CONVENTIONS.md`](../CONVENTIONS.md) asks a test to wait for its event under a deadline only
a defect reaches. A wait that must be timed carries its reason as `// timed: <why>`.
[`scripts/report-timed-waits.sh`](../../scripts/report-timed-waits.sh) lists each sleep and each
`Duration` literal a change adds to a Rust test without such a reason. A sensor fails only where a
decision turns it into a check ([NUC-checks-run-by-nuc §4](NUC-checks-run-by-nuc.md)).
The plain-rules sensor took that step by `--require`, decided in the *Enforcement* of
[NUC-documents-are-fixed](NUC-documents-are-fixed.md). This ADR takes the same step for the
timed-waits sensor. It extends no `NUC-` clause, and a project ADR cannot edit a `NUC-` ADR
([NUC-base-is-fixed §1](NUC-base-is-fixed.md)).

A report that fails nothing reaches review unread:

- A bound of 200 ms in a test of the listener, now in
  `crates/hivevm-transport/src/server/listen.rs`, reached review without its reason. The reviewer
  found it by running the sensor by hand (review of ticket 18 of 2026-11-30, finding 1).
- Two polls of the endpoint's tests, now in
  `crates/hivevm-opamp-connect/tests/server_endpoint.rs`, needed a review note too (review of
  ticket 07 of 2026-11-30, note 7).

The sensor is a heuristic, and it reports false findings. Over the 25 merges into `main` from #224
to #259, six pull requests added 72 findings: 20 sleeps and 52 `Duration` literals. Most literals
were values, not waits:

- a term or a delay a test hands to the code under test, such as a retry delay of 21 600 s or a
  lease's term;
- a field of a configuration, such as a download's `per_wait` and `total`;
- a deadline only a defect reaches, `Instant::now() + Duration::from_secs(10)`;
- a sleep on a paused tokio clock, or in a fake peer that plays a slow one.

The bound of 200 ms was such a value. Its fix shows the form:
`// timed: the keep-alive interval and timeout the test drives short, not a wait.`
A sleep waits for a time by its form, even on a paused clock. A `Duration` literal is a wait only
now and then.

**The bundled UI.** The bundled UI is one file, `crates/fleet-server/static/index.html`, with its
JavaScript inline. `crates/fleet-server/src/operator_plane/api.rs` serves it on the Operator plane
and names each inline script by its SHA-256 in the page's `Content-Security-Policy`. Needle tests
fetch the page and search its text for strings. Before this decision no test ran its JavaScript.
The hand-off of `hybrid-package-signatures` in #266 said: "The Packages tab's JavaScript was never
executed (no browser or node); it was reviewed by reading."

The Packages tab's JavaScript does this (commits 15dc101e3 and 05a642fcd):

- it creates a Package and uploads an Entry's bytes from a file input, `PUT` as
  `application/octet-stream`;
- it writes the signing file `opamp-fleet-signing-v1` from what the page read;
- it imports a signing file, v1 or `opamp-fleet-signing-v2`, and writes each entry's signature,
  or its pair, through the entry's signature route;
- it skips an entry of another platform or another SHA-256, and names an entry that carries no
  ML-DSA-65 signature;
- it shows each entry's `signature_state` and `signature_ml_dsa_state`, and a "no ML-DSA-65"
  pill once some entry carries one.

The needle test `the_ui_imports_a_signing_file_with_both_signatures_and_shows_both_states` in
`crates/fleet-server/tests/rest_api.rs` holds strings of that code. It passes when the code around
them throws, is never reached, or is refused by the page's policy.

No criterion names the bundled UI. It serves one goal directly and touches two:

- G-10, served: the Packages tab is the operator's bundled path to upload a Package and sign it. A
  broken import can write an Entry with its Ed25519 signature alone, and a host holding both keys
  then refuses the Package (SEC-post-quantum-hybrid). Nothing unsigned reaches a host, so Q-1
  holds either way; the update fails instead.
- Q-3, touched: the CDP crate enters the dependency graph that `deny.toml` checks.
- G-5, touched: the REST API is the contract for an external UI, and the bundled UI is one more
  client of it ([DEV-programs-on-tokio-and-axum §3](DEV-programs-on-tokio-and-axum.md)).

The non-goal "Shipping a production UI" keeps the UI rudimentary. It does not release the UI from
working.

The human decided on 2026-12-11:

1. The tests are Rust. They drive the browser over the Chrome DevTools Protocol (CDP) with a CDP
   crate, against the real `fleet-server` serving the UI, under cargo-nextest like the rest.
2. The browser is headless Chromium: the Debian package in the Dev Container, and the one GitHub's
   Ubuntu runners carry.
3. The tests run locally in the gate and in CI. The local gate stays full, so the Dev
   Container installs Chromium.
4. The first scope is the Packages tab's JavaScript. Other tabs follow when a need shows.

Forces from the record:

- [DEV-crates-cut-by-concern §2](DEV-crates-cut-by-concern.md) fixes the workspace's crates.
  A further crate needs a need a module cannot meet.
  `crates/fleet-core/tests/dependency_direction.rs` reads the members and every crate's
  `[dev-dependencies]`.
- [DEV-programs-on-tokio-and-axum §3](DEV-programs-on-tokio-and-axum.md) keeps the UI free of a
  frontend toolchain. [SRV-ui-colours-with-shiki](SRV-ui-colours-with-shiki.md) keeps CI and the
  Dev Container free of `node`.
- A change to `index.html` affects `fleet-server`, so the local run takes its browser tests
  ([DEV-local-gate-scopes-affected-crates](DEV-local-gate-scopes-affected-crates.md)).
- `deny.toml` allows a closed list of licences and bans `openssl`, `native-tls` and `aws-lc-rs`.
  Its `[graph]` checks dev-dependencies too.
- The tests' support module serves the Operator plane on `127.0.0.1` in plain HTTP. A browser
  needs no certificate for it.
- The Dev Container is Debian 12 (`mcr.microsoft.com/devcontainers/base:debian12`), running as
  uid 1000. Its `/dev/shm` holds 64 MiB. chromiumoxide passes `--disable-dev-shm-usage` among its
  default arguments, unless a test turns them off.

The CDP crates, measured on 2026-12-11 from crates.io and GitHub. "New" counts the crates of the
normal graph that `Cargo.lock` did not hold yet, for `x86_64-unknown-linux-gnu`:

| crate | version, date | licence | runtime | new crates | cold debug build |
|---|---|---|---|---|---|
| chromiumoxide, no default features | 0.9.1, 2026-02-25 | MIT OR Apache-2.0 | async, tokio only | 10 | 35 s |
| headless_chrome | 1.0.22, 2026-06-11 | MIT | blocking, its own threads | 9 | 35 s |
| fantoccini, no default features | 0.22.2, 2026-11-15 | MIT OR Apache-2.0 | async, tokio | 11, `webdriver` under MPL-2.0 | not measured |

- chromiumoxide's new crates are `chromiumoxide` itself, `async-tungstenite`, `chromiumoxide_cdp`,
  `chromiumoxide_pdl`, `chromiumoxide_types`, `dunce`, `futures`, `futures-timer`, `utf-8` and
  `utf_types`. Each is under MIT, Apache-2.0, CC0-1.0 or MIT-0. It takes `reqwest` 0.13 without
  default features, the version the workspace has. Its `fetcher` feature downloads a browser.
- headless_chrome adds `derive_builder` and `darling`. It drives the browser from threads of its
  own, so a tokio test calls it through `spawn_blocking`.
- fantoccini speaks WebDriver and needs `chromedriver` beside the browser. Its default feature
  pulls `openssl`, and its `rustls-tls` feature pulls `aws-lc-rs`. Both are banned. Without either
  it still pulls `webdriver` 0.54.0 under MPL-2.0, which `deny.toml` does not allow.
- chromiumoxide's last commit is of 2026-04-03, headless_chrome's of 2026-06-11. Neither repository
  is archived.
- chromiumoxide 0.9.1 finds a browser through `CHROME`, then by name on `PATH`: `chrome`,
  `chrome-browser`, `google-chrome-stable`, and only then `chromium`. Without a profile directory
  named, every browser it starts shares one, `chromiumoxide-runner` under the temporary directory.
- chromiumoxide 0.9.1 carries the CDP commands and events a test needs:
  `DOM.setFileInputFiles`, `Runtime.exceptionThrown`, `Runtime.consoleAPICalled` and
  `Log.entryAdded`.

The browsers, on 2026-12-11:

- Debian 12 carries `chromium` 156.0.8078.129-1~deb12u1 from `bookworm-security`, 290 MB
  installed. A simulated `apt-get install --no-install-recommends chromium` in the Dev Container
  installs 150 packages, 621 MiB. Debian's `chromium-headless-shell`, the "old headless shell",
  installs 93 packages, 461 MiB.
- GitHub's `ubuntu-latest` is Ubuntu 26.04, image 20261129.15.1. It carries Google Chrome
  158.0.8127.88 and Chromium 158.0.8127.0. The runner's install script unpacks Chromium to
  `/usr/local/share/chromium` and links `/usr/bin/chromium` to it. `ubuntu-24.04` carries the same
  versions.
- Ubuntu 23.10 and later restrict unprivileged user namespaces through AppArmor. Chromium's
  primary sandbox needs them. Chromium's documentation names three ways out: the sysctl
  `kernel.apparmor_restrict_unprivileged_userns`, an AppArmor profile, or `--no-sandbox`. In the
  Dev Container, `unshare -U true` succeeds as uid 1000.

## Decision

We will hold the workspace's tests to one runner, to reasons for their timed waits, and to one
browser:

- The tests run under one pinned cargo-nextest without retries.
- A sleep that a change adds to a test fails without its reason.
- The bundled UI is tested in headless Chromium over CDP.

1. **Runner.**
   - The one pass of `scripts/check-rust.sh`, and its runs of `hivevm-pki` and `hivevm-tls`
     without `post-quantum` ([SEC-post-quantum-hybrid §6](SEC-post-quantum-hybrid.md)),
     must run their tests with `cargo nextest run`.
   - This holds in both modes: the whole workspace, and the affected crates under `--changed`.
   - Each run must select the same crates and features for cargo-nextest as for its build.
   - The variables that name a store or the G-20 stack must stay unset for these runs.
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
   - The group holds no test today. The tests of `gateway_tls` and `packages` install the rustls
     provider themselves since `cca3d8478`. `audit_export` takes a port reserved across processes
     since `7366316ab`. The seven tests of `self_update_e2e` hold their order across processes by
     lock files since `93296254b`.
   - `the_gateway_serves_no_artifact_it_relayed_no_offer_for` must not join the group. It must call
     `hivevm_tls::install_ring_provider` itself.
   - A test must not join the group to hide a new failure. Only an ADR may widen the group.
   - A test whose order dependence is fixed must leave the group in the same change.
5. **One pinned version.**
   - The Dev Container must install cargo-nextest with `cargo install --locked
     cargo-nextest@<version>`, as it installs cargo-deny.
   - The `rust` job of `ci.yml` must install cargo-nextest through the pinned
     `taiki-e/install-action` with `tool: cargo-nextest@<version>`, as the workflows install
     cargo-deny.
   - Both must name the same version, 0.9.152 when cargo-nextest was adopted.
6. **Missing runner.** Without cargo-nextest on `PATH`, `scripts/check-rust.sh` must fail and name
   the install command. It must not fall back to `cargo test`.
7. **The sensor's `--require`.** With `--require`, `scripts/report-timed-waits.sh` exits 1 when it
   lists a sleep without its reason. It names each finding by file and line, as it does without
   the flag.
   - A sleep is what the sensor's header names: a call of `thread::sleep(`, `time::sleep(` or
     `sleep_until(`.
   - A `Duration` literal without its reason is listed and never fails.
   - Without the flag, the sensor lists the same findings and exits 0.
   - Exit code 2 keeps its meaning. It answers a base or head that does not resolve, an argument
     the sensor does not read, and a root that is no directory.
   - With nothing to compare, the sensor exits 0 with or without the flag.
8. **Where the sensor runs.** `nuc.toml` must declare the sensor with `--require` as a
   `[[check]]` table. So `nuc gate` runs it, and the gate step of the `checks` job of `checks.yml`
   runs it in CI. Without a base, it reads the merge base with `origin/main`, and the checkout of
   CI holds the whole history.
9. **The reason.** A test author silences a finding with `// timed: <why>` on its line or on a
   comment line right above it.
   - The reason must say why the wait is timed, or why the value is no wait.
   - A `// timed:` with no text after it is no reason, and the line stays a finding.
10. **The change alone.** The check reads only the lines a change adds to a Rust test.
    - A line a rename carries over is not added.
    - A line a move carries into another file is not added, when its text changes only in the
      spaces around it.
    - A line the change does not touch never fails, so the existing tests need no reasons.
11. **The convention.** The entry "A test waits for its event, never for a time" of
    `docs/CONVENTIONS.md` must name this check. It must keep only what the check cannot decide:
    - whether a reason holds;
    - whether a reported `Duration` literal is a wait that needs its reason;
    - the timed waits the heuristic misses, such as a bare `sleep(` after a `use` or a `Duration`
      held in a constant.
12. **The driver.**
    - The browser tests must drive the browser with `chromiumoxide`, pinned once in
      `[workspace.dependencies]`.
    - `chromiumoxide` must be a dev-dependency of `fleet-server` alone, without default features.
    - No manifest may turn on its `fetcher` feature.
    - No test may download a browser.
13. **The place.**
    - The browser tests must live under `crates/fleet-server/tests/`, as test binaries of
      `fleet-server`.
    - The browser tests must not add a crate to the workspace.
14. **The Server.**
    - Each browser test must serve the real Operator plane through the tests' support module.
    - The browser must load the UI from that listener, on `127.0.0.1`.
    - A test must not stub `fetch`, a route, or the page's `Content-Security-Policy`.
    - A test must set the state it needs through the REST API or the store, as the other tests do.
15. **The browser.**
    - Each browser test must start its own headless Chromium, with a profile directory in its own
      temporary directory.
    - A test must name the executable to chromiumoxide itself: the path in `CHROME` when set, else
      `chromium` found on `PATH`.
    - A test must not rely on chromiumoxide's detection, which takes Google Chrome before Chromium.
    - Each test must start Chromium with `--no-sandbox`.
    - A test must keep chromiumoxide's default arguments, `--disable-dev-shm-usage` among them.
16. **The browser's install.**
    - `.devcontainer/devcontainer.json` must install Debian's `chromium` with the other system
      packages of `postCreateCommand`.
    - The `rust` job of `ci.yml` must use the runner's preinstalled `/usr/bin/chromium` and add
      no install step for it.
17. **A missing browser.**
    - Without Chromium, a browser test must fail and name the install command.
    - It must not skip, locally or in CI.
18. **Errors in the page.**
    - Each browser test must record every `Runtime.exceptionThrown` event.
    - Each browser test must record every `Runtime.consoleAPICalled` event of type `error`.
    - Each browser test must record every `Log.entryAdded` event of level `error` whose source is
      not `network`.
    - A test may expect a network error it names, such as the refusal of a write it provokes.
    - A test with a recorded error must fail and name each message.
    - A test that fails for another reason must name the recorded errors too.
19. **Waits in the browser.** A browser test follows the convention "A test waits for its event,
    never for a time" of `docs/CONVENTIONS.md`.
    - It must wait through a promise evaluated in the page, or through a CDP event.
    - One bound must cover the whole wait.
20. **The first scope.** The first browser tests must cover the Packages tab:
    - creating a Package and uploading an Entry from the file input;
    - importing an `opamp-fleet-signing-v1` file and an `opamp-fleet-signing-v2` file;
    - the states of both signatures and the "no ML-DSA-65" pill;
    - an import entry of another SHA-256, and a v2 entry without its ML-DSA-65 signature.

**Out of scope:**

- the other runs of `cargo test` in `scripts/check-rust.sh`:
  - the tests that read the tree;
  - the second run of the token tests, with their output shown;
  - the tests of `fleet-agent` without any kind;
- the test jobs of the Client on Windows and macOS, and every workflow other than the `rust` job
  of `ci.yml` and the gate step of `checks.yml`;
- the rewrite of a test in the serial group;
- a `cargo test` that a developer runs by hand;
- what the heuristic recognises as a timed wait, which the sensor's header states and its
  self-test holds;
- the timed waits of code outside the tests, and of tests in other languages than Rust;
- the other tabs of the bundled UI, each taken up when a need shows;
- whether a needle test of the Packages tab leaves once a browser test holds what it holds;
- screenshots and visual comparison;
- browsers other than Chromium, and the UI's look on them;
- the UI itself, its toolchain and its policy.

## Latitude

None.

## Alternatives considered

- **Stay on `cargo test`.** It needs no new tool and no fixes. It costs about 230 s on each run of
  the whole workspace, in CI and before every push that runs the whole workspace.
- **Fix the ten order-dependent tests first, then adopt cargo-nextest with no serial group.** The
  record would hold no known defect. The maintainer did not want the gain to wait for the rewrite
  of the `self_update_e2e` fixture and of `audit_export`. The serial group kept the tests running
  and named them, and the fixes followed one by one.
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
- **Leave the timed-waits sensor a report.** Review then has to run it by hand. Two reviews of
  2026-11-30 show that this slips.
- **Fail on every timed-waits finding, sleeps and `Duration` literals alike.** It would catch a
  timed bound held in a literal, such as the 200 ms of that review. Its cost is the false findings.
  Over the merges #224 to #259, it fails 72 findings in 6 of 25 pull requests, up to 30 in one. 52
  of them are `Duration` literals, and most of those are values, not waits. Each would take a
  comment line that says so.
- **Sharpen the heuristic first.** The sensor could pass a configuration field, a `const`, or an
  `Instant::now() +` deadline. Each rule adds code to a heuristic and lets real waits through
  under the same form. The reason in place costs one comment line and is read where the wait is.
- **A clippy lint.** `disallowed_methods` in `clippy.toml` refuses `std::thread::sleep` and
  `tokio::time::sleep`. It reads the whole crate, production code included, and every existing
  sleep would need an `#[allow]`. It sees no `Duration` literal, and it does not read a change.
- **An exemption list of files or tests.** It keeps the reason away from the wait and grows
  unread.
- **The reason in the pull request.** It is read once, away from the line, and lost to the next
  reader of the test.
- **Fail the timed waits in CI alone.** The three lists of
  [NUC-checks-run-by-nuc §3](NUC-checks-run-by-nuc.md) must name the same checks, so a failure must
  show in `nuc gate` first.
- **Keep the needle tests alone.** They cost nothing. They hold strings, not behaviour, and the
  import of #266 shipped never run.
- **headless_chrome.** It is MIT-licensed, released more recently than chromiumoxide, and adds
  nine crates. It is blocking and runs threads of its own. Every call from a tokio test then goes
  through `spawn_blocking`, beside a Server that runs on tokio in the same process.
- **fantoccini, or thirtyfour, over WebDriver.** WebDriver is a standard, and fantoccini is
  maintained. It needs `chromedriver` beside Chromium, a second binary to install and match. Its
  graph pulls `webdriver` under MPL-2.0, outside the licences `deny.toml` allows, and its TLS
  features pull banned crates.
- **A separate test crate for the browser tests.** It keeps the CDP crate out of `fleet-server`'s
  manifest. It is one more crate, which
  [DEV-crates-cut-by-concern §2](DEV-crates-cut-by-concern.md) allows only for a need a
  module cannot meet, and `dependency_direction.rs` would have to know it. A dev-dependency meets
  the need.
- **A JavaScript engine in Rust, such as boa or deno_core, without a browser.** It runs the
  script without a DOM, `fetch` or the page's policy. The tests would stub what the page uses most.
- **Node.js with Playwright or jsdom.** It is the common path for UI tests. It brings the Node
  toolchain that [SRV-ui-colours-with-shiki](SRV-ui-colours-with-shiki.md) keeps out of CI and the
  Dev Container, and a second test runner beside cargo-nextest.
- **Debian's `chromium-headless-shell`.** It installs 160 MiB less. It is the old headless mode,
  while the runners carry full Chromium, so the two ends would run different browsers.
- **Google Chrome.** The runners carry it. Debian does not, and its own repository adds a source
  outside Debian's signed archive to the Dev Container.
- **Firefox headless.** The runners carry it, and Debian does. The human chose Chromium, the
  browser the CDP crates target. This record did not verify how far Firefox speaks CDP.
- **The browser tests in CI only.** The human decided that the local gate stays full.
- **Skip a browser test when Chromium is missing, as the token tests skip without SoftHSM2.** The
  local gate then passes without running the UI. The human decided that the local gate stays full.
- **Chromium's sandbox on, with the sysctl turned off in CI.** It keeps the sandbox. It needs a
  `sudo sysctl` in the job, and it protects nothing the tests load: the page is the Server's own.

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
  workflows through `taiki-e/install-action`, and clause 8 of
  `scripts/host/github/check-build-hardening.sh`.
- [NUC-checks-run-by-nuc §4](NUC-checks-run-by-nuc.md) and
  [NUC-checks-run-by-nuc §3](NUC-checks-run-by-nuc.md): sensors, checks, and the three lists.
- [NUC-documents-are-fixed](NUC-documents-are-fixed.md), its *Enforcement*: the plain-rules sensor
  turned into a check by `--require`, the model for clauses 7 and 8.
- The convention "A test waits for its event, never for a time" in
  [`docs/CONVENTIONS.md`](../CONVENTIONS.md).
- A run of the timed-waits sensor over the merges #224 to #259 of `main`, 2026-12-02: 72 findings
  in six pull requests, 20 of them sleeps and 52 `Duration` literals.
- Clippy's `disallowed_methods`:
  <https://rust-lang.github.io/rust-clippy/master/index.html#disallowed_methods>.
- The UI gap: `docs/backlog/process-candidates-of-light-revisions.md`, entry of 2026-12-06, and the
  body of #266, "Could not confirm".
- The Packages tab: `crates/fleet-server/static/index.html`, commits 15dc101e3 and 05a642fcd; the
  needle test in `crates/fleet-server/tests/rest_api.rs`; the page's policy in
  `crates/fleet-server/src/operator_plane/api.rs`.
- crates.io API, read 2026-12-11: versions, dates, licences and dependencies of chromiumoxide,
  headless_chrome, fantoccini and thirtyfour. <https://crates.io/api/v1/crates/chromiumoxide>
- The dependency counts and build times: probe crates resolved and built in a temporary directory
  on 2026-12-11, on 24 cores, debug, without incremental builds.
- chromiumoxide 0.9.1 source: `src/detection.rs` (the search order), `src/browser/config.rs` (the
  shared profile directory, `no_sandbox`), and `chromiumoxide_cdp` 0.9.1 (the CDP types, revision
  1566079). README: "chromiumoxide only supports the tokio runtime."
  <https://github.com/mattsse/chromiumoxide>
- headless_chrome 1.0.22 source: `std::thread::spawn` in `src/browser/mod.rs` and
  `src/browser/transport/mod.rs`. <https://github.com/rust-headless-chrome/rust-headless-chrome>
- fantoccini 0.22.2 manifest: `default = ["native-tls"]`, `native-tls = ["hyper-tls", "openssl"]`.
  <https://github.com/jonhoo/fantoccini>
- GitHub runner images: the README maps `ubuntu-latest` to Ubuntu 26.04; the readmes of 26.04 and
  24.04 list the browsers; `install-google-chrome.sh` places Chromium.
  <https://github.com/actions/runner-images>
- Debian: `chromium` in bookworm. <https://packages.debian.org/bookworm/chromium>
- Chromium, "AppArmor User Namespace Restrictions vs. Chromium Developer Builds".
  <https://chromium.googlesource.com/chromium/src/+/main/docs/security/apparmor-userns-restrictions.md>
- Puppeteer, "Troubleshooting": `--no-sandbox` only for content that is trusted absolutely.
  <https://pptr.dev/troubleshooting>

## Consequences

- Positive: the tests of the whole workspace take about 73 s instead of about 303 s. This shortens
  CI's `rust` job and every local run of the whole workspace.
- Positive: cargo-nextest runs each test in a process of its own. A new test that leans on another
  test's state fails at once instead of hiding.
- Positive: a sleep without its reason fails before review, locally and in CI. The reviewer reads
  the reason in place and judges only whether it holds.
- Positive: a value that is no wait, such as a lease's term, takes no comment line. Of the 72
  findings over the merges #224 to #259, 20 would have failed.
- Positive: the convention on timed waits shrinks to the judgement no check makes.
- Positive: the Packages tab's import, upload and display run in a real browser against the real
  routes. A thrown error, a refused script or a renamed field fails a test (G-10, Q-1).
- Positive: a browser test also proves that the browser runs the page's scripts under its policy.
  `rest_api.rs` checks the script hashes with a parser of its own, not a browser.
- Positive: the browser tests stay in Rust under cargo-nextest, in the crate whose file they test.
  No Node toolchain and no second runner enter.
- Negative: the serial group is declared though it holds no test. Retiring the declaration is open.
- Negative: the toolchain carries cargo-nextest to keep current. Its version moves in several
  places at once, and a container created before a bump keeps its old binary.
- Negative: each run takes the tests in two steps, cargo-nextest and `cargo test --doc`.
- Negative: a sleep on a paused tokio clock, or in a fake slow peer, takes a comment line, though
  it holds on a loaded host.
- Negative: a timed bound held in a `Duration` literal still passes the check. The sensor lists it,
  and review judges whether it is a wait. The bound of 200 ms of that review was such a literal.
- Negative: an author may write a reason that does not hold to silence the check. Review judges
  the reason, as it judges every comment.
- Negative: the heuristic still misses a bare `sleep(` and a `Duration` held in a constant. The
  convention keeps those for review.
- Negative: the Dev Container grows by about 621 MiB and 150 Debian packages. A container created
  before Chromium entered has none, so its local gate fails until it is rebuilt or the package is
  installed.
- Negative: the browser is not pinned. Debian's security updates move it, and the runner image
  moves CI's. The two ends run different versions, 156 and 158 on 2026-12-11.
- Negative: chromiumoxide releases slowly; its last commit is of 2026-04-03. A CDP change in a newer
  Chromium can break it until a release follows.
- Negative: each browser test starts a browser. The time per test is not measured yet.
- Negative: `--no-sandbox` turns off Chromium's sandbox for the tests. The browser loads only the
  Server's own page from the loopback (clause 14), so no untrusted content reaches it.
- Negative: Chromium logs an error for a refused request. A test that provokes a refusal names the
  error it expects (clause 18).
- Relation to the record:
  - This ADR takes up the runner that
    [DEV-local-gate-scopes-affected-crates](DEV-local-gate-scopes-affected-crates.md) leaves out of
    scope. It keeps that ADR's scope, modes and gates as they stand.
  - [DEV-programs-on-tokio-and-axum §4](DEV-programs-on-tokio-and-axum.md) names this ADR's runner
    for CI's tests on Linux, and `cargo test --doc` for the doctests. This ADR decides the runner of
    the workspace's tests, not what they gate.
  - It adds a kind of test, the browser test, to what
    [DEV-programs-on-tokio-and-axum](DEV-programs-on-tokio-and-axum.md) decides. It adds no crate to
    the workspace, so [DEV-crates-cut-by-concern §2](DEV-crates-cut-by-concern.md) stands.
  - The install of cargo-nextest uses an action pinned by
    [OPS-actions-pinned-by-sha](OPS-actions-pinned-by-sha.md), which the workflows already use for
    cargo-deny. It adds no third-party GitHub Action.
  - It extends or narrows no `NUC-` clause. The timed-waits check is the decision that
    [NUC-checks-run-by-nuc §4](NUC-checks-run-by-nuc.md) waits for.
- Follow-ups:
  - whether the remaining `cargo test` runs of `scripts/check-rust.sh` move to cargo-nextest;
  - fail on `Duration` literals too, once a sharper heuristic tells a value from a wait;
  - whether a needle test of the Packages tab leaves once a browser test covers its strings;
  - browser tests for the other tabs, the Enrolments and Agents tabs first;
  - whether the Chromium version enters the hand-off of a change to the UI.

## Enforcement

The self-test `scripts/test-check-rust.sh` cites `DEV-tests-nextest-sensor-chromium` with a
`Verifies:` marker. It runs `scripts/check-rust.sh` with its stub `cargo` and asserts:

- that each run takes `cargo nextest run` with `--retries 0`, in both modes (clauses 1 and 3);
- that each run takes `cargo test --doc` on the same selection (clause 2);
- that the store and G-20 variables are unset for the cargo-nextest runs (clause 1);
- that a failing cargo-nextest run fails the check (clause 3);
- that a missing cargo-nextest fails the check and names the install command (clause 6);
- that `.config/nextest.toml` configures no retry, and declares the serial group with
  `max-threads = 1` (clauses 3 and 4);
- that `.devcontainer/devcontainer.json` and the `rust` job of `ci.yml` install cargo-nextest at
  the same version (clause 5).

[`scripts/test-report-timed-waits.sh`](../../scripts/test-report-timed-waits.sh) carries
`Verifies: DEV-tests-nextest-sensor-chromium` next to its marker for
[NUC-checks-run-by-nuc](NUC-checks-run-by-nuc.md). Its cases of `--require` decide these:

- With `--require`, a `std::thread::sleep(Duration::from_millis(10))` added to a test without a
  reason exits 1 and names its file and line (clause 7).
- With `--require`, the same line with `// timed: <why>` right above it exits 0 (clauses 7 and 9).
- With `--require`, a sleep under a `// timed:` with no text after it exits 1 (clause 9).
- With `--require`, a `Duration` literal without a reason, such as a lease's term, is listed and
  exits 0 (clause 7).
- Without `--require`, the finding of the first case exits 0 (clause 7).
- With `--require`, base and head the same commit exits 0 (clause 7).
- With `--require`, a sleep a rename carries over and a sleep outside the change exit 0
  (clause 10).
- With `--require`, a sleep a move carries into another file is not counted, but a changed or a
  copied one fails (clause 10).
- The `[[check]]` table of `nuc.toml` that runs the sensor passes `--require` (clause 8).

The browser tests in `crates/fleet-server/tests/ui_packages.rs` cite
`DEV-tests-nextest-sensor-chromium` with a `Verifies:` marker. They assert:

- the behaviour of clause 20, in
  `the_packages_tab_creates_a_package_and_uploads_an_entry_from_the_file_input`,
  `the_packages_tab_writes_the_signing_file_and_imports_it_signed_with_ed25519` and
  `the_packages_tab_imports_a_v2_signing_file_and_shows_both_signatures_states`;
- that no page error of clause 18 was recorded;
- in `with_chrome_naming_a_missing_path_the_start_fails_and_names_the_install_command`, with
  `CHROME` set to a missing path, that the start fails and names the install command (clause 17).

The browser test `every_head_of_the_agents_table_fits_its_column` in
`crates/fleet-server/tests/ui_agents.rs` cites the same marker. It drives the Agents tab through
the same helper, so it holds clauses 14, 15 and 18 for that tab too.

In `crates/fleet-core/tests/dependency_direction.rs`, the test
`chromiumoxide_is_a_dev_dependency_of_the_server_alone_without_fetcher` cites the same marker. It
asserts that `chromiumoxide` is a dev-dependency of `fleet-server` alone, without default features
and without `fetcher` (clause 12).

`crates/fleet-server/tests/browser_setup.rs` reads the repository, and its tests cite the same
marker:

- `the_dev_container_installs_chromium` asserts that `.devcontainer/devcontainer.json` installs
  `chromium` (clause 16);
- `the_browser_helper_names_chromium_itself_without_sandbox_and_with_the_default_arguments`
  asserts that the browser tests' helper passes `--no-sandbox`, keeps the default arguments, and
  names the executable itself (clause 15). It reads source text, as a needle test does.

CI's `rust` job runs the whole workspace under cargo-nextest on every pull request, the browser
tests among them.

**Not mechanically decidable:** review judges these clauses:

- whether a test that joins the serial group comes with an ADR that widens the group (clause 4);
- whether the convention names the timed-waits check and keeps only what no check decides
  (clause 11);
- whether a reason after `// timed:` holds (clause 9);
- that a browser test stubs nothing of clause 14;
- that the browser tests stay in `fleet-server` (clause 13);
- that the `rust` job adds no install step for Chromium (clause 16);
- that a browser test waits for a state of the page (clause 19). The timed-waits check of clause 7
  catches only a sleep without its reason.
