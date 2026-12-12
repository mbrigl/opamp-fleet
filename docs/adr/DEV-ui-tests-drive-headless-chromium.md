# DEV-ui-tests-drive-headless-chromium: Rust tests drive the bundled UI in headless Chromium over the DevTools Protocol, against the real Operator plane, locally and in CI

- **Status:** 🟢 accepted
- **Date:** 2026-12-11
- **Deciders:** Markus Brigl
- **Applies to:** every test that runs the JavaScript of the bundled UI `crates/fleet-server/static/index.html`, the browser tests under `crates/fleet-server/tests/` and their helper, the CDP crate in `Cargo.toml` `[workspace.dependencies]` and the `[dev-dependencies]` of `crates/fleet-server/Cargo.toml`, the Chromium install of `.devcontainer/devcontainer.json`, the `rust` job of `.github/workflows/checks.yml`, and every document that says what the local gate needs installed

## Context

**The gap.** The bundled UI is one file, `crates/fleet-server/static/index.html`, about 2 900 lines
with its JavaScript inline. `crates/fleet-server/src/operator_plane/api.rs` serves it on the
Operator plane and names each inline script by its SHA-256 in the page's `Content-Security-Policy`.
Its tests fetch the page and search its text for strings ("needle tests"). No test has ever run its
JavaScript. The light design revision of 2026-12-06 recorded the gap in
`docs/backlog/process-candidates-of-light-revisions.md`. Its evidence is the hand-off of
`hybrid-package-signatures` in #266: "The Packages tab's JavaScript was never executed (no browser
or node); it was reviewed by reading."

**What the Packages tab's JavaScript does.** Tickets 03 and 04 of `hybrid-package-signatures`
(15dc101e3, 05a642fcd) changed it last:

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
`crates/fleet-server/tests/rest_api.rs` holds eight strings of that code and one attribute check
built from `fleet_core::package`. It passes when the code around them throws, is never reached, or
is refused by the page's policy.

**The goals it serves.** No criterion names the bundled UI. It serves one directly and touches
two:

- G-10, served: the Packages tab is the operator's bundled path to upload a Package and put its
  signatures on it. A broken import can write an Entry with its Ed25519 signature alone, and a
  host holding both keys then refuses the Package (PKG-signatures-hybrid-ml-dsa). Nothing unsigned
  reaches a host, so Q-1 holds either way; the update fails instead.
- Q-3, touched: the CDP crate enters the dependency graph that `deny.toml` checks.
- G-5, touched: the REST API is the contract for an external UI. The bundled UI is one more
  client of it ([DEV-ten-crates-drivers-apart §14](DEV-ten-crates-drivers-apart.md)).

The specification's non-goal "Shipping a production UI" keeps the UI rudimentary. It does not
release the UI from working.

**The human's decisions, interrogation round 1, 2026-12-11.**

1. The tests are Rust. They drive the browser over the Chrome DevTools Protocol (CDP) with a CDP
   crate. They run against the real `fleet-server` serving the UI, under cargo-nextest like the
   rest.
2. The browser is headless Chromium: the Debian package in the Dev Container, and the one GitHub's
   Ubuntu runners carry.
3. The tests run locally in `scripts/check-all.sh` and in CI. The local gate stays full. So the
   Dev Container installs Chromium.
4. The first scope is the Packages tab's JavaScript. Other tabs follow when a need shows.

**Forces from the record.**

- [DEV-ten-crates-drivers-apart §11](DEV-ten-crates-drivers-apart.md) fixes ten crates. A further
  crate needs a need a module cannot meet. `crates/fleet-core/tests/dependency_direction.rs` reads
  the members and every crate's `[dev-dependencies]`.
- [DEV-ten-crates-drivers-apart §14](DEV-ten-crates-drivers-apart.md) keeps the UI free of a
  frontend toolchain. [SRV-ui-colours-with-shiki](SRV-ui-colours-with-shiki.md) keeps CI and the
  Dev Container free of `node`.
- [DEV-tests-run-by-nextest](DEV-tests-run-by-nextest.md) runs each test in a process of its own,
  without retries.
- [DEV-timed-waits-need-reasons](DEV-timed-waits-need-reasons.md) fails a sleep added to a test
  without its reason.
- [DEV-local-pq-tests-what-differs](DEV-local-pq-tests-what-differs.md) runs locally only the
  tests of the crates a branch affects. A change to `index.html` affects `fleet-server`.
- `deny.toml` allows a closed list of licences and bans `openssl`, `native-tls` and `aws-lc-rs`.
  Its `[graph]` checks dev-dependencies too.
- The tests' support module serves the Operator plane on `127.0.0.1` in plain HTTP. A browser
  needs no certificate for it.
- The Dev Container is Debian 12 (`mcr.microsoft.com/devcontainers/base:debian12`), running as
  uid 1000. Its `/dev/shm` holds 64 MiB. chromiumoxide passes `--disable-dev-shm-usage` among its
  default arguments, unless a test turns them off.

**The crates measured, 2026-12-11.** Versions and dates are from crates.io and GitHub. "New" counts
the crates of the normal graph that `Cargo.lock` does not hold yet, for `x86_64-unknown-linux-gnu`.

| crate | version, date | licence | runtime | new crates | cold debug build |
|---|---|---|---|---|---|
| chromiumoxide, no default features | 0.9.1, 2026-02-25 | MIT OR Apache-2.0 | async, tokio only | 10 | 35 s |
| headless_chrome | 1.0.22, 2026-06-11 | MIT | blocking, its own threads | 9 | 35 s |
| fantoccini, no default features | 0.22.2, 2026-11-15 | MIT OR Apache-2.0 | async, tokio | 11, `webdriver` under MPL-2.0 | not measured |

- chromiumoxide's new crates are `chromiumoxide` itself, `async-tungstenite`, `chromiumoxide_cdp`,
  `chromiumoxide_pdl`, `chromiumoxide_types`, `dunce`, `futures`, `futures-timer`, `utf-8` and
  `utf_types`. Each is under MIT, Apache-2.0, CC0-1.0 or MIT-0. It takes `reqwest` 0.13 without
  default features, the version the workspace has. Its `fetcher` feature downloads a browser and
  stays off.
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

**The browsers.**

- Debian 12 carries `chromium` 156.0.8078.129-1~deb12u1 from `bookworm-security`, 290 MB
  installed. A simulated `apt-get install --no-install-recommends chromium` in the Dev Container
  installs 150 packages, 621 MiB. Debian's `chromium-headless-shell`, the "old headless shell",
  installs 93 packages, 461 MiB.
- GitHub's `ubuntu-latest` is Ubuntu 26.04, image 20261129.15.1. It carries Google Chrome
  158.0.8127.88 and Chromium 158.0.8127.0. The runner's install script unpacks Chromium to
  `/usr/local/share/chromium` and links `/usr/bin/chromium` to it. `ubuntu-24.04` carries the same
  versions.
- Ubuntu 23.10 and later restrict unprivileged user namespaces through AppArmor. Chromium's
  primary sandbox needs them. Chromium's own documentation names three ways out: the sysctl
  `kernel.apparmor_restrict_unprivileged_userns`, an AppArmor profile, or `--no-sandbox`. In the
  Dev Container, `unshare -U true` succeeds as uid 1000.

## Decision

We will test the bundled UI's JavaScript in headless Chromium, driven from Rust over CDP with
chromiumoxide, against the real Operator plane. The tests run locally and in CI.

1. **The driver.**
   - The tests must drive the browser with `chromiumoxide`, pinned once in
     `[workspace.dependencies]`.
   - `chromiumoxide` must be a dev-dependency of `fleet-server` alone, without default features.
   - No manifest may turn on its `fetcher` feature.
   - No test may download a browser.
2. **The place.**
   - The browser tests must live under `crates/fleet-server/tests/`, as test binaries of
     `fleet-server`.
   - The browser tests must not add a crate to the workspace.
3. **The Server.**
   - Each test must serve the real Operator plane through the tests' support module.
   - The browser must load the UI from that listener, on `127.0.0.1`.
   - A test must not stub `fetch`, a route, or the page's `Content-Security-Policy`.
   - A test must set the state it needs through the REST API or the store, as the other tests do.
4. **The browser.**
   - Each test must start its own headless Chromium, with a profile directory in its own temporary
     directory.
   - A test must name the executable to chromiumoxide itself: the path in `CHROME` when set, else
     `chromium` found on `PATH`.
   - A test must not rely on chromiumoxide's detection, which takes Google Chrome before Chromium.
   - Each test must start Chromium with `--no-sandbox`.
   - A test must keep chromiumoxide's default arguments, `--disable-dev-shm-usage` among them.
5. **The install.**
   - `.devcontainer/devcontainer.json` must install Debian's `chromium` with the other system
     packages of `postCreateCommand`.
   - The `rust` job of `checks.yml` must use the runner's preinstalled `/usr/bin/chromium` and add
     no install step for it.
6. **A missing browser.**
   - Without Chromium, a browser test must fail and name the install command.
   - It must not skip, locally or in CI.
7. **Errors in the page.**
   - Each test must record every `Runtime.exceptionThrown` event.
   - Each test must record every `Runtime.consoleAPICalled` event of type `error`.
   - Each test must record every `Log.entryAdded` event of level `error` whose source is not
     `network`.
   - A test may expect a network error it names, such as the refusal of a write it provokes.
   - A test with a recorded error must fail and name each message.
   - A test that fails for another reason must name the recorded errors too.
8. **Waits.** A browser test follows the convention "A test waits for its event, never for a
   time" of `docs/CONVENTIONS.md`.
   - It must wait through a promise evaluated in the page, or through a CDP event.
   - One bound must cover the whole wait.
9. **The first scope.** The first browser tests must cover the Packages tab:
   - creating a Package and uploading an Entry from the file input;
   - importing an `opamp-fleet-signing-v1` file and an `opamp-fleet-signing-v2` file;
   - the states of both signatures and the "no ML-DSA-65" pill;
   - an import entry of another SHA-256, and a v2 entry without its ML-DSA-65 signature.

**Out of scope:**

- the other tabs, each taken up when a need shows;
- whether a needle test of the Packages tab leaves once a browser test holds what it holds;
- screenshots and visual comparison;
- browsers other than Chromium, and the UI's look on them;
- the UI itself, its toolchain and its policy;
- the test jobs of the Client on Windows and macOS, which build no test of `fleet-server`.

## Latitude

None.

## Alternatives considered

- **Keep the needle tests alone.** They cost nothing. They hold strings, not behaviour, and the
  import of #266 shipped never run.
- **headless_chrome.** It is MIT-licensed, released more recently than chromiumoxide, and adds
  nine crates. It is blocking and runs threads of its own. Every call from a tokio test then goes
  through `spawn_blocking`, beside a Server that runs on tokio in the same process.
- **fantoccini, or thirtyfour, over WebDriver.** WebDriver is a standard, and fantoccini is
  maintained. It needs `chromedriver` beside Chromium, a second binary to install and match. Its
  graph pulls `webdriver` under MPL-2.0, outside the licences `deny.toml` allows, and its TLS
  features pull banned crates.
- **A separate test crate.** It keeps the CDP crate out of `fleet-server`'s manifest. It is an
  eleventh crate, which
  [DEV-ten-crates-drivers-apart §11](DEV-ten-crates-drivers-apart.md) allows only for a need a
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

- The gap: `docs/backlog/process-candidates-of-light-revisions.md`, entry of 2026-12-06, and the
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

- Positive: the Packages tab's import, upload and display run in a real browser against the real
  routes. A thrown error, a refused script or a renamed field fails a test (G-10, Q-1).
- Positive: a browser test also proves that the browser runs the page's scripts under its policy.
  Today `rest_api.rs` checks the script hashes with a parser of its own, not a browser.
- Positive: the tests stay in Rust under cargo-nextest, in the crate whose file they test. No Node
  toolchain and no second runner enter.
- Negative: the Dev Container grows by about 621 MiB and 150 Debian packages. A container created
  before the change has no Chromium, so its local gate fails until it is rebuilt or the package is
  installed.
- Negative: the browser is not pinned. Debian's security updates move it, and the runner image
  moves CI's. The two ends run different versions, 156 and 158 on 2026-12-11.
- Negative: chromiumoxide releases slowly; its last commit is of 2026-04-03. A CDP change in a newer
  Chromium can break it until a release follows.
- Negative: each browser test starts a browser. The time per test is not measured yet.
- Negative: `--no-sandbox` turns off Chromium's sandbox for the tests. The browser loads only the
  Server's own page from the loopback (clause 3), so no untrusted content reaches it.
- Negative: Chromium logs an error for a refused request. A test that provokes a refusal names the
  error it expects (clause 7).
- Relation to the record:
  - It adds a kind of test to what the toolchain ADR,
    [DEV-ten-crates-drivers-apart](DEV-ten-crates-drivers-apart.md), decides, as
    [DEV-tests-run-by-nextest](DEV-tests-run-by-nextest.md) added the runner. It supersedes nothing.
  - It adds no crate to the workspace, so
    [DEV-ten-crates-drivers-apart §11](DEV-ten-crates-drivers-apart.md) stands.
  - It adds no third-party GitHub Action.
  - It extends or narrows no `NUC-` clause.
- Follow-ups:
  - whether a needle test of the Packages tab leaves once a browser test covers its strings;
  - browser tests for the other tabs, the Enrolments and Agents tabs first;
  - whether `scripts/check-build-hardening.sh` or a test holds `chromium` in the Dev Container's
    package list;
  - whether the Chromium version enters the hand-off of a change to the UI.

## Enforcement

The browser tests of the Packages tab cite this ADR with a `Verifies:` marker. They live in a new
test binary under `crates/fleet-server/tests/`. They assert:

- the behaviour of clause 9;
- that no page error of clause 7 was recorded;
- with `CHROME` set to a missing path, that the start fails and names the install command
  (clause 6).

`crates/fleet-core/tests/dependency_direction.rs` reads every crate's `[dev-dependencies]`. A test
there cites this ADR. It asserts that `chromiumoxide` is a dev-dependency of `fleet-server` alone,
without default features and without `fetcher` (clause 1).

A test under `crates/fleet-server/tests/` reads the repository and cites this ADR. It asserts:

- that `.devcontainer/devcontainer.json` installs `chromium` (clause 5);
- that the browser tests' helper passes `--no-sandbox`, keeps the default arguments, and names the
  executable itself (clause 4). This reads source text, as a needle test does.

CI's `rust` job runs the browser tests on every pull request.

**Not mechanically decidable:** the review judges these clauses:

- that a test stubs nothing of clause 3;
- that the tests stay in `fleet-server` (clause 2);
- that the `rust` job adds no install step for Chromium (clause 5);
- that a test waits for a state of the page (clause 8).
  [DEV-timed-waits-need-reasons](DEV-timed-waits-need-reasons.md) catches only a sleep without its
  reason.
