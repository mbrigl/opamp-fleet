# OPS-each-program-stamps-its-version: Each program's version stands in one reviewed file of its own repository, its build script stamps it with git's provenance through `hivevm-release`, and the commit is compared nowhere

- **Status:** 🟡 proposed
- **Date:** 2026-12-30
- **Deciders:** Markus Brigl
- **Applies to:** `Cargo.toml` `[workspace.package] version` and the `version` of each library, the manifest a Client is built from, `crates/fleet-core/build.rs`, `crates/fleet-core/src/version.rs`, `crates/hivevm-release/`, the `build.rs` of every crate that produces a program (`crates/fleet-agent/`, `crates/fleet-server/`, `crates/fleet-server-ha/`, `crates/fleet-tools/` and the project the Client's builder writes), the `version` job of `.github/workflows/release.yml`, and every surface that states, compares or displays a version
- **Supersedes:** [OPS-cargo-decides-product-version](OPS-cargo-decides-product-version.md)

## Context

The version a binary carries bears load in several places at once:

- the OpAMP `service.version` identifying attribute tells the Server which build it talks to;
- every CLI prints it;
- the Client's install layout names its version directories after it
  ([CLT-installed-service-and-layout](CLT-installed-service-and-layout.md));
- the self-update compares an offered version with what a staged binary reports
  ([CLT-self-update-one-lifecycle](CLT-self-update-one-lifecycle.md)).

**What changed.** [DEV-client-server-own-repositories](DEV-client-server-own-repositories.md) splits
the workspace into five repositories and takes `fleet-core` away. The record this one replaces rests
on both:

- It has one number for every program. A Client and a Server that are released apart need a number
  each.
- It bakes the version in the build script of `fleet-core`, the one crate every program linked. That
  crate goes.
- It gives every library but `hivevm-opamp` the product's number. `fleet-protocol` needs a number
  that says what changed in the contract.
- It knows no Client built from a manifest, whose version its author chooses.

**What stays.** The number stands in a reviewed file, git says what is around it, and the commit is
compared nowhere. Clauses 1 to 14 keep the numbers they have in the replaced record.

Forces:

- **Every build must be identifiable**, not only releases. A fleet view, a bug report or an install
  directory must tell two development builds apart, and any development build from a release.
- **The number is decided once, in a reviewed file.** A tag typed by hand names a release forever,
  and the typing is the failure. But a file and a tag are two places a version appears. So their
  disagreement has to be refused, never resolved by silence.
- **The version must be baked in at compile time.** A lookup at run time would make it a property of
  the installation rather than of the binary.
- **`cargo:rustc-env` reaches only the crate whose build script emitted it.** With no crate shared
  by every program, each program needs a build script. The rule behind the scripts must still stand
  once.
- **A published library cannot bake a version.** Its sources from a registry lie in no git checkout.
- **One string carries three jobs.** *Which release is this?* needs `MAJOR.MINOR.PATCH` and the
  pre-release. *Which build is on that host?* needs the commit. *What goes in a column headed
  "Version"?* needs something scannable. The commit hash is also the one part an operator neither
  knows nor can type when uploading a release. And `+` in a URL query decodes to a space.

**What a trial showed on 2026-12-30.** A small workspace with resolver 2, as this one uses, held a
library that a program named twice: plainly, and as a build-dependency with a feature on.

- The feature and what it links did not reach the program.
- The program, built from a repository whose HEAD carried `version/1.2.3`, saw the tag. Built as a
  git dependency at that tag, it saw the commit and no tag.

## Decision

We will take each program's version number from one reviewed file of its own repository and stamp it
at compile time through `hivevm-release`:

- the file is `Cargo.toml`, or the manifest for a Client the builder builds;
- the string is the number, a `-dev` pre-release unless HEAD carries the matching `version/*` tag,
  and the commit as build metadata;
- the build script of each program calls the one function that resolves it;
- the release pipeline creates the tag from the file;
- the build metadata is provenance that is recorded everywhere and compared nowhere.

1. **One file decides the number.**
   - The base is `[workspace.package] version` of the program's repository, the release number of
     every program built there.
   - The base of a Client the builder builds is the version its manifest names
     ([DEV-client-server-own-repositories §13](DEV-client-server-own-repositories.md)). For the
     Client this project releases, the two numbers must be the same.
   - A library carries the number of its workspace, with two exceptions
     ([DEV-client-server-own-repositories §1](DEV-client-server-own-repositories.md)):
     - `hivevm-opamp` carries the Baseline's `MAJOR.MINOR`;
     - `fleet-protocol` has a semantic version of its own.
   - A bump of the workspace's `MAJOR` or `MINOR` raises the `version` of each library that carries
     its number under `[workspace.dependencies]` with it.
   - Bumping a number is an ordinary reviewed commit.
   - A program that moves to another repository goes on from its last number. Its first release
     there must have a higher one. A Client refuses a lower one as a downgrade, and `server-ha`
     refuses its database with it.
   - The grammar is strict semantic versioning: exactly three non-negative integers without leading
     zeros, no pre-release, no build metadata. A value that breaks it fails the build.
   - The environment variable `OPAMP_PRODUCT_VERSION` overrides the base. The same grammar holds
     for it.

2. **Git says only what is around the number.**

   | HEAD | Version string |
   |---|---|
   | carries `version/<base>` | `<base>+<hash>`, a release build |
   | carries no `version/*` tag | `<base>-dev+<hash>`, a build heading for `<base>` |
   | carries a `version/*` tag naming another version | **the build fails**: the file and the tag disagree and neither wins |

   - Only tags that point at HEAD itself count, lightweight or annotated.
   - A tag name is `version/` followed by three components in the grammar of clause 1. They are
     separated by `.` or `/`, mixed if need be, and normalised to dots.
   - So a development build names the release it heads for, and SemVer ordering `0.1.0-dev` before
     `0.1.0` is simply true.
   - The repository is the one the version's file stands in. All manifests in one repository must
     name one number, as its programs do.
   - A build outside a git repository fails. It can neither cite a commit nor tell a release from a
     development build.
   - Cargo checks a git dependency out without its tags. So a program built as a dependency of
     another repository's tests states `-dev`. No such build may be released.

3. **The build metadata is the commit and nothing else.**
   - `+<hash>` is the first 7 hex characters of HEAD's commit id.
   - Nothing time-dependent enters the string. So rebuilding a commit reproduces the byte-identical
     version.

4. **The resolution stands once, in `hivevm-release`, and runs in each program's build script.**
   - The function stands behind the feature `build` of `hivevm-release`. It takes:
     - the base;
     - the directory the version's file stands in;
     - the name of the variable that overrides the base;
     - the name of the variable it emits.
   - It reads the repository through `git2`, with no `git` binary: HEAD and the
     `refs/tags/version/*` references, upward from that directory.
   - For a program of this project it emits `cargo:rustc-env=OPAMP_PRODUCT_RELEASE=<full string>`.
   - It emits `rerun-if-changed` on the repository's `HEAD`, `refs` and `packed-refs`, and
     `rerun-if-env-changed` on the overriding variable.
   - Only a `[build-dependencies]` table may turn on `build`. So `git2` (libgit2, vendored and
     statically built) reaches no shipped binary, and nothing parses CLI output.
   - A crate that produces a program has a build script that calls the function. No build script may
     restate a part of it.
   - The project the Client's builder writes has such a build script. It hands over the manifest's
     version and the manifest's directory. The builder itself resolves nothing.

5. **A program states its version from one value.**
   - One function of each program's crate reads `OPAMP_PRODUCT_RELEASE`. Every surface that states a
     version uses its value, so all agree:
     - the OpAMP `service.version` attribute;
     - each CLI's `--version`. Clap's `version` is wired to it explicitly, because clap's default
       reports `CARGO_PKG_VERSION`;
     - the Client's version directories and their manifest;
     - the self-check token.
   - A library that a program of another crate builds on must bake no version. The program hands it
     the value where it starts it. Such are:
     - the library of `fleet-server`, later `fleet-server-ha-core`, which prints the version of
       `server` and of `server-ha`. It takes the value in its `Program`;
     - `fleet-client-core`, from step 6 of the split on.
   - No code may read `env!("CARGO_PKG_VERSION")` to state a version.

6. **The release pipeline creates the tag from the file.**
   - Each repository that releases a program has a release run and `version/*` tags of its own.
   - The release run reads the version with `cargo metadata`, or from the Client's manifest once the
     builder builds the released Client.
   - Before it builds, it creates `version/<version>` at the commit it releases, and writes the tag
     to the repository with the workflow's own token. So the build script finds the tag on HEAD.
   - A release of a library alone must take no `version/*` tag. Such a tag names a program's
     version.
   - Events from `GITHUB_TOKEN` start no second run.
   - The version job needs `contents: write` for this tag and for nothing else.

7. **A spent number and a disagreement are refused, never resolved.**
   - Before anything is built, the run fails if the tag `version/<version>` or a release of that
     name already exists. It asks for both, because either can exist without the other.
   - The one exception is the tag that started a run, made by hand: that tag alone does not count
     as spent. A release of that name still fails the run.
   - The guard runs on a dry run too. Whether a version can still be released is a property of the
     version.
   - A run that a human-made `version/*` tag started fails unless the tag and the version's file
     agree.
   - After building, the binary must report exactly `<version>+<hash>`.
   - So nobody runs a release again. A human finishes a run that dies after its tag exists, or the
     version is skipped.

8. **A dry run neither tags nor releases.**
   - `workflow_dispatch` takes a `dry_run` input, `true` by default.
   - A dry run builds and packs every target and stops.
   - A `-dev` version is expected there and only there.

9. **One parser, in `hivevm-release`.**
   - `hivevm_release::version::parse` splits a version string into its `MAJOR.MINOR.PATCH` base, an
     optional pre-release and optional build metadata.
   - It refuses a string that does not begin with three numeric components, and refuses leading
     zeros.
   - It refuses any pre-release or metadata that is not dot-separated, non-empty identifiers of
     `[0-9A-Za-z-]`. That is the gate that keeps a version from naming a path outside the install
     layout.
   - Beside it stand `identity` (clause 10), `same_release`, and `precedence`. `precedence` is
     SemVer ordering with build metadata ignored. The self-update's downgrade refusal
     ([CLT-self-update-one-lifecycle](CLT-self-update-one-lifecycle.md)) and the Rollout
     ([SRV-deployments-and-pinned-rollouts](SRV-deployments-and-pinned-rollouts.md)) order by it.
   - It names nothing of this project. A Client for any OpAMP server and a Plugin use it too.

10. **A version's identity is its base and its pre-release. The build metadata is compared
    nowhere.**
    - The self-update probe compares identities. `0.1.1` offered and `0.1.1+799e36a` reported
      match. `0.1.1` offered and `0.1.1-dev+799e36a` reported do not.
    - The pre-release stays in the comparison because a `-dev` build is not the release it heads
      for. The probe is the last gate that can say so before a fleet installs one.
    - Two builds that differ only by commit are the same release to the probe. The content hash is
      what distinguishes their bytes.

11. **An offered version with no parseable base fails the install**, naming the value. A value
    that is not a version cannot be compared to one.

12. **An operator names a release by its number.**
    - `0.1.1` is the expected spelling wherever a version is typed.
    - The full string is equivalent, since its identity is the same.
    - Nothing has to be percent-encoded.

13. **The Server shows the identity and keeps the rest.**
    - `AgentView.service_version` is the identity of what the Agent reported, or the raw value when
      it is not a version.
    - `service_build` holds the complete string as reported.
    - The bundled UI shows the former in its Version column and the latter on hover. It searches
      both.

14. **The full string is reported and recorded everywhere.**
    - `service.version` on the wire carries all of it. Provenance has to reach the Server for
      anyone to answer "which build is on that host".
    - The version directory's `manifest.toml`, the self-update marker and `--version` output keep
      the full string too.

15. **The change lands with the first two steps of the split.**
    - The parser and the function of clause 4 come with step 1 of
      [DEV-client-server-own-repositories §17](DEV-client-server-own-repositories.md).
    - The programs take their build scripts, and `crates/fleet-core/build.rs` goes, before step 2 is
      done. Until then that script calls the function and restates nothing, and
      `fleet_core::version::current()` states the version.
    - The string a program states must not change by it.

**Out of scope:**

- what a release builds and releases: targets, artifacts and installers
  ([OPS-releases-glibc-floor-installers](OPS-releases-glibc-floor-installers.md)), and the
  installed service
  ([CLT-installed-service-and-layout](CLT-installed-service-and-layout.md));
- which releases of a Client and a Server work together;
- the tag and the run by which a library goes to the registry;
- the form of the manifest a Client is built from;
- whether a Managed Process's package version, free-form and an upstream project's own numbering,
  is parsed beyond what ordering needs;
- release-candidate tags (`version/1.2.3-rc.1`), which the grammar refuses until a
  release-candidate flow is wanted.

## Latitude

None.

## Alternatives considered

- **The tag as the only source of the version.** Safe against drift, since nothing can disagree
  with it. But the number is then typed by hand into a ref nobody reviews, and `Cargo.toml` says
  something no binary reads.
- **`Cargo.toml` decides only what the pipeline releases, while `build.rs` derives the base from
  the nearest reachable tag.** With `Cargo.toml` at `0.1.0` and no tag yet, every binary would
  report `0.0.0-dev`. A version source no binary reads is not a version source. A `-dev` that names
  the release a build descends from sorts misleadingly before it.
- **The pipeline writes `Cargo.toml` from a tag.** The same coupling in the other direction. It
  needs the pipeline to commit to the branch during a release. A tag is immutable and inspectable.
  A commit changes the history a release was cut from.
- **Read `Cargo.toml` but leave tagging to a human.** It keeps exactly the hand-typed tag that is
  the failure, and adds the file that can disagree with it.
- **Running a release again by reusing a tag already on the commit.** Harmless in the ordinary
  case. But a green run can overwrite artifacts already downloaded. And it is the same tolerance
  under which a forgotten bump releases nothing and says nothing.
- **Raw `git describe` output** (`1.2.3-4-ga1b2c3d`). Its suffix lands in the pre-release position
  with surprising ordering, and duplicates what the `+` metadata carries.
- **Shelling out to `git` from `build.rs`.** It needs no build-dependency. But every build then
  depends on a `git` executable on `PATH` and on parsing localised output.
- **`vergen`.** A framework for stamping in `build.rs` that knows nothing of the `version/*`
  contract, which would still need custom code on top.
- **`gix`.** Pure Rust, but a large, fast-moving API. `git2`'s is small and stable. libgit2 is
  vendored into the build script only, so this project's posture of no system libraries holds.
- **A date in the build metadata.** The commit already pins the source state. A commit date
  lengthens every identifier and adds no identity. A build date breaks reproducibility.
- **Reading the version at runtime.** The reported version would describe the installation, and a
  copied binary would change identity.
- **The build script of a shared library bakes the version, as `fleet-core` did.** One script served
  every program while they shared one repository and one number. A library fetched from a registry
  is never inside a git checkout, and it would state its own number, not the program's.
- **A copy of the resolution in each program's build script, or an `include!`d fragment.** It
  duplicates the tag grammar and the failure modes where they can drift, now across repositories.
- **A crate holding only build support.** One more crate to release for one function.
  `hivevm-release` already holds what names a build.
- **The builder resolves the version and writes the string into the project.** The builder would
  link libgit2 into a released program, and a later commit would leave the string as it was.
- **A custom Client built outside git states its number alone.** It spares its author a repository.
  Two builds of one number could then not be told apart, and nothing would mark a development build.
- **A Client states the version of `fleet-client-core`.** Every Client built on one core would then
  state the same version, whatever its Plugins. An update of a Plugin alone could not be offered.
- **One number for all repositories.** Each release would wait for the others, which the split is to
  end.
- **Keep comparing the full string and document `%2B`.** It treats an unusable interface as a
  training problem.
- **Compare the base only, dropping the pre-release too.** An offer of `0.1.1` would be satisfied
  by a `0.1.1-dev` build, at the only gate that inspects a binary before a fleet runs it.
- **The Client reports only the base.** It throws away the answer to "which build is on that host".
- **Leave `service_version` holding the full string and add a base field beside it.** It leaves a
  field called `service_version` holding something nobody would call a version.
- **Name the variables for this project (`OPAMP_FLEET_VERSION`, `OPAMP_BUILD_VERSION`).** A variant
  build ([CLT-installed-service-and-layout §2](CLT-installed-service-and-layout.md)) would set a
  variable that names a product it is not. A *build* version beside a *fleet* version does not say
  which is the input and which the result. `OPAMP_PRODUCT_VERSION` and `OPAMP_PRODUCT_RELEASE` read
  as one pair.
- **No prefix (`PRODUCT_VERSION`).** Common in other toolchains, so an ambient value would set the
  version. `OPAMP_` is the prefix the build uses for `OPAMP_BASELINE`
  ([DEV-shared-communication-libraries §1](DEV-shared-communication-libraries.md)). It names
  the protocol, not the product, so it holds in every variant.

## Sources / Prior art

- [Semantic Versioning 2.0.0](https://semver.org/): the `MAJOR.MINOR.PATCH` grammar, pre-release
  ordering (rule 11), and rule 10: build metadata MUST be ignored when determining precedence.
- [Cargo build scripts](https://doc.rust-lang.org/cargo/reference/build-scripts.html):
  `cargo:rustc-env` sets a variable "for the compilation of the crate being built";
  `rerun-if-changed`, `rerun-if-env-changed`.
- [`cargo metadata`](https://doc.rust-lang.org/cargo/commands/cargo-metadata.html): reads the
  resolved package version, including `version.workspace = true`.
- [GitHub Actions: triggering a
  workflow](https://docs.github.com/en/actions/how-tos/write-workflows/choose-when-workflows-run/trigger-a-workflow):
  events triggered by `GITHUB_TOKEN` do not create a new workflow run.
- [`git2`](https://docs.rs/git2/) and [libgit2](https://libgit2.org/); the considered alternatives
  [gitoxide](https://github.com/GitoxideLabs/gitoxide) and [`vergen`](https://docs.rs/vergen/).
- [`git describe`](https://git-scm.com/docs/git-describe): the exact-match semantics the tag lookup
  reproduces.
- [Reproducible builds:
  `SOURCE_DATE_EPOCH`](https://reproducible-builds.org/docs/source-date-epoch/): why nothing
  embedded in a binary depends on the build clock.
- [RFC 3986 section 2.2](https://www.rfc-editor.org/rfc/rfc3986#section-2.2) and the
  `application/x-www-form-urlencoded` convention of `+` meaning a space in a query string.
- The trial of 2026-12-30 with a workspace of three crates, resolver 2 and a git dependency at a
  tag, as the *Context* tells it.
- [DEV-client-server-own-repositories](DEV-client-server-own-repositories.md) and
  [OPS-cargo-decides-product-version](OPS-cargo-decides-product-version.md), whose reasons carry
  over.

## Consequences

- Positive:
  - Each program is released under its own number, without waiting for another.
  - Every binary describes itself: number, `-dev` marker and commit, by one rule in every
    repository.
  - The same commit reproduces the same string.
- Positive: a custom Client is identified as well as the released one, and its author chooses its
  number.
- Positive: a commit rebuilds the packages that hold a program and what links them, and no other
  library.
- Positive: `-dev` is enforced where a binary is accepted, not merely displayed.
- Negative / trade-offs: equal numbers of a Client and a Server mean nothing any more. Which
  releases work together has to be written down elsewhere.
- Negative / trade-offs:
  - `git2` compiles vendored libgit2 for the build scripts. That lengthens cold builds and needs a C
    compiler on build hosts, which `ring` already needs. Who builds a custom Client needs one too.
  - A build outside a git checkout fails, a custom Client's included.
- Negative / trade-offs: the drift between file and tag is caught rather than prevented, and a
  forgotten bump is a failed run. A release cannot run again once its tag exists. Each release run
  holds `contents: write`.
- Negative / trade-offs: the version string is long and contains `+`. Any consumer that parses it
  must tolerate that, as SemVer-conformant parsers do. Two builds of one release are the same
  release to the self-update probe. Only the content hash tells their bytes apart.
- Follow-ups:
  - whether a Client also reports the version of `fleet-client-core` it was built with, so that an
    operator finds the Clients a defect of the core concerns;
  - whether CI checks that `Cargo.lock` carries the bumped version before a release is cut.

## Enforcement

The tests that stand in `crates/fleet-core/` today move with the code they decide.

- Each program reads `OPAMP_PRODUCT_RELEASE` through `env!`. So a crate without the build script, or
  with one that emits another name, fails the compilation (clauses 4 and 5).
- The function of clause 4 fails the build on a malformed base, on a tag that names another version,
  and outside a git repository. New tests in
  `crates/hivevm-release/` run it on repositories they make (clauses 1 to 4).
  `scripts/check-rust.sh` must lint and test `hivevm-release` with `build` on in a run of its own,
  since no run of the workspace turns it on. The tests are:
  - with the matching tag, without a tag, and with another version's tag;
  - with a base that breaks the grammar;
  - outside a repository.
- A new check in [`scripts/check-rust.sh`](../../scripts/check-rust.sh) fails when the normal
  dependency graph of a program holds `git2` (clause 4).
- A new test fails when a crate but `hivevm-release` names `git2`, or when a library of
  clause 5 names `OPAMP_PRODUCT_RELEASE` (clauses 4 and 5).
- The self-update end-to-end tests in `crates/fleet-agent/tests/self_update_e2e.rs` build their
  newer Client with `OPAMP_PRODUCT_VERSION`. They fail when the override is not read, because that
  Client then reports no upgrade. They are
  `the_client_installs_a_version_of_itself_and_reports_it_installed` and
  `managed_processes_stop_cleanly_on_the_self_update_restart`.
- The tests of `crates/fleet-core/src/version.rs`, which go to `hivevm-release` but for the first,
  which goes to each program:
  - `the_baked_version_has_the_prescribed_shape`;
  - `takes_apart_the_shapes_this_project_produces`;
  - `a_release_matches_the_build_that_carries_it`;
  - `a_development_build_is_not_the_release_it_heads_for`;
  - `different_releases_never_match`;
  - `what_is_not_a_version_is_refused`;
  - `a_version_that_would_escape_a_path_is_refused`;
  - `leading_zeros_are_not_a_version`;
  - `precedence_orders_versions_by_semver_rules`.
- These hold the CLIs to the baked version (clause 5):
  - `crates/fleet-server/tests/version_flag.rs`:
    `the_version_flag_prints_the_baked_version_and_nothing_of_its_own` and
    `the_baked_version_says_more_than_the_manifest_does`;
  - `crates/fleet-tools/src/main.rs`: `the_version_flag_reports_the_baked_version`;
  - `crates/fleet-agent/src/cli.rs`: `the_version_flag_reports_the_baked_in_version`. From step 6 on
    it stands in `fleet-client`;
  - a new test of `server-ha`, as `version_flag.rs` holds `server`.
- Once the builder builds the released Client, a test fails when the version of its manifest differs
  from `[workspace.package] version` (clause 1).
- `crates/fleet-agent/src/packages/update/installer.rs` probe tests:
  - `the_probe_ignores_the_commit_a_build_came_from`;
  - `the_probe_refuses_a_development_build_offered_as_a_release`;
  - `the_probe_refuses_a_client_of_the_wrong_version`;
  - `the_probe_refuses_an_offer_that_is_not_a_version`.
- `crates/fleet-server/src/domain/listing.rs`:
  `the_displayed_version_drops_the_commit_and_keeps_the_pre_release` (clause 13).
- `crates/fleet-server/src/fleet/views.rs`:
  `an_agents_listed_record_and_its_view_show_the_same_values` holds the listed version and the
  view's to one derivation (clause 13).
- The `version` job of [`.github/workflows/release.yml`](../../.github/workflows/release.yml)
  implements clauses 6 to 8 and fails the run on a violation. Its steps are *Read the version out
  of Cargo.toml*, *This version has not been released yet*, *Tag this commit* and *The binary
  agrees*.
