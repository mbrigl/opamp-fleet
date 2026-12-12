# DEV-post-quantum-in-tls-pki: The `post-quantum` feature lives in `fleet-tls` and `fleet-pki` alone, and the products ask those two crates at run time what the build can do

- **Status:** ⚪ superseded by [DEV-default-programs-compiled-once](DEV-default-programs-compiled-once.md)
- **Date:** 2026-12-12
- **Deciders:** Markus Brigl
- **Applies to:** the `post-quantum` feature and the `ml-dsa`, `x509-cert` and `libcrux-ml-kem` dependencies in the `Cargo.toml` of every workspace crate, every `cfg`, `cfg!` and `cfg_attr` on that feature under `crates/`, the public API of `crates/fleet-tls/` and `crates/fleet-pki/` with and without the feature, every check of a product that differs with the ML-DSA-65 or hybrid key exchange capability in `crates/fleet-core/`, `crates/fleet-transport/`, `crates/opamp-connect/`, `crates/fleet-server/`, `crates/fleet-agent/` and `crates/fleet-tools/`, the passes, test runs, lints and graph checks of `scripts/check-rust.sh` and its self-test, the post-quantum builds of `scripts/check-client-platform.sh` and `scripts/check-interop.sh`, the `PQ=` list of `.github/workflows/release.yml` and its test in `crates/fleet-tools/tests/release_workflow.rs`, and the structural test `crates/fleet-core/tests/dependency_direction.rs`

## Context

The `post-quantum` feature carries three decisions:
[SEC-key-exchange-hybrid-ml-kem](SEC-key-exchange-hybrid-ml-kem.md) (the hybrid key exchange
X25519MLKEM768), [PKG-signatures-hybrid-ml-dsa](PKG-signatures-hybrid-ml-dsa.md) (ML-DSA-65
package and floor signatures) and
[SEC-agent-plane-ml-dsa-chains](SEC-agent-plane-ml-dsa-chains.md) (ML-DSA-65 chains on the Agent
plane). A default build carries no ML-KEM and no ML-DSA code, because `libcrux-ml-kem` has had no
independent audit and its NEON code is not verified. The specification puts security first
(**Q-1**), and checks the supply chain before a merge (**Q-3**). The feature serves both, and this
record keeps what it keeps out of a default build.

**What the switch costs.** The feature is a compile switch through eight crates. On 2026-12-09,
`cfg(feature = "post-quantum")` stood at 209 places, 186 in `src/` and 23 in `tests/`. A count on
2026-12-10 (commit b1b0f63af) found 270 lines in the products that name the feature. Of these, 63
are logic branches, 140 tests, 27 refusals of a key or an option, 20 documentation, 6 imports or
module gates, and 14 manifest lines. `opamp` has none. `opamp-connect` has none in `src/`.

So `scripts/check-rust.sh` builds, tests and lints the workspace a second time with the feature.
On 2026-12-09 the default pass ran 3079 tests and the `post-quantum` pass 3106. In a full run, the
tests of the `post-quantum` pass took about 127 s
([DEV-local-pq-tests-what-differs](DEV-local-pq-tests-what-differs.md)). The second build and lint
came on top. The run left about 150 GB in `target/debug`, and that fill of the disk made the
`pre-push` hook fail twice the same day. Which share of it the second pass takes was estimated
from the two passes, not measured.
[DEV-local-pq-tests-what-differs](DEV-local-pq-tests-what-differs.md) slimmed the tests of
the pass and left where the post-quantum code lives to a decision of its own. This is that
decision.

**What the code needs from the feature.** The products' logic branches ask five questions of
the build:

- can it verify an ML-DSA-65 package or floor signature;
- can it make an ML-DSA-65 package key from a seed and sign with it;
- can it load an ML-DSA-65 TLS key and serve the second chain;
- can it read an ML-DSA-65 CSR and sign it with an ML-DSA client CA;
- can it make ML-DSA-65 CAs and server certificates.

Each is the one capability "this build carries ML-DSA-65". The sixth, whether the provider offers
X25519MLKEM768 and verifies ML-DSA-65 in TLS, has no product site. It lies wholly inside
`fleet_tls::provider()`. rustls 0.23.48 makes a `CryptoProvider` run-time data with public
fields: `kx_groups`, `signature_verification_algorithms` and `key_provider`. No product names
`X25519MLKEM768` or `libcrux`. The products name `ml-dsa` or `x509-cert` directly in three places:
`fleet-core`'s package pair, `fleet-server`'s CA, and `fleet-tools`' package keys and `pki`.
`fleet-pki` already holds the ML-DSA-65 key, verification, requests, `Authority` and `Leaf`.

The binaries are built with the feature for a release. `.github/workflows/release.yml` passes
`--features post-quantum` to `fleet-agent`, `fleet-tools` and `fleet-server`, and its SBOM runs
name four features in `PQ=`: those of `fleet-core`, `fleet-agent`, `fleet-server` and
`fleet-tools`.
`scripts/check-release-build.sh` and `scripts/check-glibc-floor.sh` build the same way.

**What the human decided on 2026-12-10.**

1. **One test build.** The products' development dependencies turn the feature on in
   `fleet-tls` and `fleet-pki`. The product tests run once. A product tests the refusals of a
   default build by passing the capability as absent. What runs besides: the tests of `fleet-tls`
   and `fleet-pki` without the feature, and a `cargo check` of the three binaries without it. The
   `post-quantum` pass of `scripts/check-rust.sh` goes.
2. **A default binary recognises no ML-DSA CA or CSR.** Recognition by OID needs no ML-DSA code.
   It still waits on the run-time capability, so a default build behaves as today.
3. **`x509-cert` stays optional in `fleet-pki`,** behind the feature. `fleet-pki` gets subject
   and SAN types of its own, so no product names `x509-cert`.

The human keeps the local gate full. The human discarded moving the `post-quantum` pass or the
feature matrix to CI on 2026-12-09.

Cargo's feature resolver version 2, which the workspace sets, activates the features a
development dependency asks for only in a build of a target that needs it, such as a test. So the
development dependencies of clause 6 leave a release build and `cargo tree -e normal,build` as
they are. Inside a test build of the whole workspace, they turn the feature on in `fleet-tls` and
`fleet-pki` for every crate. That is why those two crates also need a test run of their own
without it.

### The clauses this record narrows

This record narrows clauses of six records and supersedes none, after the precedent of
[SEC-agent-plane-ml-dsa-chains](SEC-agent-plane-ml-dsa-chains.md). The template supersedes an ADR
whole ([NUC-adrs-are-named-by-category §4](NUC-adrs-are-named-by-category.md)), and
[DEV-maintainer-decides-agents-implement](DEV-maintainer-decides-agents-implement.md) declined a
supersession of single clauses. Each successor would restate a long record to change a sentence.
The next normalization consolidates them. Each clause stays in force for everything named under
it as staying.

- [DEV-ten-crates-drivers-apart §3](DEV-ten-crates-drivers-apart.md) gives `opamp-connect` a
  `post-quantum` feature and lints `opamp-connect` and `fleet-transport` with it. Both crates lose
  the feature and those lint sets (clause 2). The lints of `fleet-tls` and `fleet-pki` with
  `post-quantum`, and every other feature, stay.
- [DEV-ten-crates-drivers-apart §24](DEV-ten-crates-drivers-apart.md) reads "Behind
  `post-quantum`, `ml_dsa` holds …" and puts the ML-DSA-65 `Authority` and `Leaf` behind it. The
  module `ml_dsa`, those types, and the subject and SAN types of clause 4 stand in every build.
  Only the code that links `ml-dsa` and `x509-cert` stays behind the feature. "A default build of
  `fleet-pki` carries no ML-DSA code" stays.
- [DEV-ten-crates-drivers-apart §25](DEV-ten-crates-drivers-apart.md) puts `ml_dsa` behind
  `post-quantum`. Its public items and the run-time answer of clause 4 stand in every build. The
  hybrid group, the ML-DSA-65 algorithm and key provider, and the strict anchor rule stay behind
  the feature. "A default build of `fleet-tls` carries neither `ml-dsa` nor `libcrux-ml-kem`"
  stays.
- [DEV-ten-crates-drivers-apart §29](DEV-ten-crates-drivers-apart.md) reads "`post-quantum`
  turns on `post-quantum` of `fleet-tls`, so a listener serves a second, ML-DSA identity". The
  listener serves that identity where `fleet-tls` answers that ML-DSA-65 is in the build. It
  refuses the identity otherwise, naming the feature. Every other part of the clause stays.
- [SEC-key-exchange-hybrid-ml-kem §7](SEC-key-exchange-hybrid-ml-kem.md) reads "The
  `post-quantum` feature of `fleet-transport` and of `opamp-connect` turns on that of
  `fleet-tls`". Neither crate has the feature. The rest stays: the feature of `fleet-tls`, the
  binaries' feature that turns it on, a default build without ML-KEM, and the release built with
  the feature. Its *Applies to* names the feature in the `Cargo.toml` of `fleet-transport` and
  `opamp-connect`, which no longer declare one.
- [PKG-signatures-hybrid-ml-dsa §14](PKG-signatures-hybrid-ml-dsa.md) reads "which turns on the
  same feature of `fleet-core`" and "The checks build and test both the default build and the
  build with the feature". The binaries' feature turns on that of `fleet-pki` and `fleet-tls`
  (clause 3). The checks test as clause 6 says. Every refusal of a build without the feature
  stays, with its text.
- [SEC-agent-plane-ml-dsa-chains §3](SEC-agent-plane-ml-dsa-chains.md) reads "That of
  `fleet-core` adds `ml-dsa` and turns on `fleet-pki`'s". `fleet-core` has no such feature and
  names no `ml-dsa`. The rest stays: the features of `fleet-pki` and `fleet-tls`, `x509-cert` for
  every ML-DSA certificate, and a default build without ML-DSA code.
- [DEV-local-pq-tests-what-differs §6](DEV-local-pq-tests-what-differs.md) runs the build and
  the lint of the `post-quantum` pass on the affected crates. That pass goes (clause 6). The lints
  per feature set of `opamp-connect` and `fleet-transport` lose their `post-quantum` sets.
  Everything else in the clause stays. Its *Decision* sentence and
  [DEV-local-pq-tests-what-differs §10](DEV-local-pq-tests-what-differs.md) speak of both passes
  in CI. CI runs the same script, so it runs one pass and the runs of clause 6.
- [DEV-local-pq-tests-what-differs §11](DEV-local-pq-tests-what-differs.md) chooses the tests of
  the `post-quantum` pass. With the pass gone, it decides nothing.

Checked and left as they stand:

- [DEV-ten-crates-drivers-apart §26](DEV-ten-crates-drivers-apart.md): "`fleet-tls` names no
  workspace crate but `fleet-pki`. It names that one only behind `post-quantum`" stays true. The
  run-time answer of `fleet-tls`, the
  issuer of a certificate and the choice of a chain take rustls and DER alone.
- [SEC-agent-plane-ml-dsa-chains §6](SEC-agent-plane-ml-dsa-chains.md) and
  [SEC-agent-plane-ml-dsa-chains §7](SEC-agent-plane-ml-dsa-chains.md) refuse each `_ml_dsa` key
  "in a build without the feature, naming the feature". A default binary is still such a build,
  and its refusal still names the feature. Only the place of the test changes (clause 6).

## Decision

We will keep the `post-quantum` feature in `fleet-tls` and `fleet-pki` alone, and the products
will ask those two crates at run time what the build can do.

1. **Two crates carry the post-quantum code.**
   - `fleet-pki` and `fleet-tls` are the only crates whose code changes with `post-quantum`.
   - In `fleet-pki`, only `post-quantum` may bring `ml-dsa` and `x509-cert` into the graph.
   - In `fleet-tls`, only `post-quantum` may bring `libcrux-ml-kem` and the feature of `fleet-pki`.
   - `x509-cert` must stay an optional dependency of `fleet-pki`.
2. **The products carry no post-quantum code switch.** The products are `opamp`,
   `opamp-connect`, `fleet-transport`, `fleet-core`, `fleet-util`, `fleet-server`, `fleet-agent`
   and `fleet-tools`.
   - No source, test, example or build script of a product may name `feature = "post-quantum"`,
     in `cfg`, `cfg!` or `cfg_attr`.
   - `opamp`, `opamp-connect`, `fleet-transport`, `fleet-core` and `fleet-util` must declare no
     `post-quantum` feature.
   - No product may name `ml-dsa`, `x509-cert` or `libcrux-ml-kem` as a normal or build
     dependency.
   - No test target of a product may carry `required-features` with `post-quantum`.
3. **The binaries select the feature.**
   - `fleet-agent`, `fleet-server` and `fleet-tools` must each declare exactly
     `post-quantum = ["fleet-pki/post-quantum", "fleet-tls/post-quantum"]`.
   - That feature forwards and gates no code of its own crate.
   - Each release build of the three programs must pass `--features post-quantum`.
   - The `PQ=` list of the SBOM runs must name the three binaries' features and no other crate's.
   - A default build carries no ML-KEM and no ML-DSA code.
4. **`fleet-tls` and `fleet-pki` answer at run time.**
   - Every public item of each must stand in a build with and without `post-quantum`, with the
     same signature.
   - `fleet-pki` must answer whether the build carries ML-DSA-65.
   - `fleet-tls` must answer whether its provider offers X25519MLKEM768, and whether it verifies
     and loads ML-DSA-65.
   - Without the feature, an operation that needs ML-DSA-65 must return an error saying the build
     carries no ML-DSA-65. A verification must fail.
   - `fleet-pki` must own the types of a subject and of a subject alternative name that its
     ML-DSA-65 `Authority` and `Leaf` take, and the PEM of what they build. No product may name a
     type of `x509-cert`.
5. **The products decide by the answer, and every build behaves as today.**
   - A product's check that differs with a capability must take the capability as a parameter.
   - Production code must pass the answer of `fleet-pki` or `fleet-tls`.
   - Each refusal of a key or an option in a build without the feature must keep its text, which
     names the feature.
   - A Server without ML-DSA-65 must still store, offer and serve ML-DSA-65 signatures as bytes,
     each reported `unchecked`
     ([PKG-signatures-hybrid-ml-dsa §14](PKG-signatures-hybrid-ml-dsa.md)).
   - Without ML-DSA-65, the Server must not tell an ML-DSA CA in `client_ca_file` or an ML-DSA CSR
     apart by its OID. It must treat each as a build without the feature treats it today.
6. **One test build.**
   - Each product must turn on `post-quantum` of `fleet-tls` and of `fleet-pki` in its
     development dependencies, where it depends on that crate.
   - A product must test a refusal of a default build by passing the capability as absent.
   - `scripts/check-rust.sh` must test `fleet-tls` and `fleet-pki` without `post-quantum`.
   - `scripts/check-rust.sh` must run `cargo check` of the libraries and binaries of
     `fleet-agent`, `fleet-server` and `fleet-tools` without `post-quantum`.
   - `scripts/check-rust.sh` must not build, test or lint the workspace a second time with the
     feature.
   - Its dependency graph checks stay. The default normal and build graph names no `ml-dsa` and
     no `libcrux-ml-kem`. The graph with the three binaries' feature names both.

**Out of scope:**

- what the three post-quantum records decide about the protocol, the keys and the certificates,
  which this record leaves as they are;
- whether ML-DSA-65 enters a default build, which waits on the audit the key exchange record
  names;
- what CI runs beyond `scripts/check-rust.sh`, and the platforms of
  `scripts/check-client-platform.sh`;
- where the products' tests take their ML-DSA-65 keys from, through `fleet-pki` or a development
  dependency of their own.

## Latitude

None.

## Alternatives considered

- **A second build with end-to-end targets that require the feature.** Product tests run on the
  default build, and the tests that need ML-DSA-65 become targets with
  `required-features = ["post-quantum"]`. The human rejected it on 2026-12-10. Every dependent of
  `fleet-tls` is built a second time, and the disk and the time of that build remain.
- **A default binary that recognises ML-DSA CAs and CSRs by OID** and refuses them with a clearer
  message. Recognition needs no ML-DSA code. The human rejected it on 2026-12-10: it changes what a
  default build does.
- **`x509-cert` as a normal dependency of `fleet-pki`.** It carries no ML-DSA, and the subject and
  SAN types could stay those of `x509-cert`. The human rejected it on 2026-12-10: it adds a
  dependency to every default build, and
  [SEC-agent-plane-ml-dsa-chains §3](SEC-agent-plane-ml-dsa-chains.md) would change.
- **The post-quantum code always compiled in and switched off by default.** One build and one
  test run, the simplest form. A default binary would then carry the unaudited ML-KEM code,
  against [SEC-key-exchange-hybrid-ml-kem](SEC-key-exchange-hybrid-ml-kem.md).
- **One new crate for all post-quantum code.** The backlog entry named it beside the chosen form.
  It splits the provider of `fleet-tls` and the key code of `fleet-pki` across a third crate, and
  adds an eleventh crate. `fleet-tls` and `fleet-pki` already hold that code.
- **No feature on the binaries.** The release would name the features of `fleet-tls` and
  `fleet-pki` on its command lines. The refusal texts name the program's feature
  `post-quantum`, which an operator builds with, and the release commands and their test would
  change for no gain. Not tried with Cargo here.
- **Relying on the invariant API instead of a `cargo check` of the binaries.** It saves a second
  feature set for the dependents of `fleet-tls`. Nothing would then compile the default binaries
  in the local gate. The human chose the check.
- **The `post-quantum` pass or the feature matrix in CI only.** The human discarded it on
  2026-12-09. The local gate stays full.
- **No decision.** The 209 places and the second pass stay, and so does the disk the second
  pass fills.

## Sources / Prior art

- The backlog entry
  [`docs/backlog/post-quantum-in-one-place.md`](https://github.com/mbrigl/opamp-fleet/blob/0d020bca9/docs/backlog/post-quantum-in-one-place.md):
  the count of 2026-12-09, the test counts, and the direction the human agreed with.
- A research session on commit b1b0f63af, 2026-12-10, read-only: the sites per crate and class,
  the capabilities, the dependencies, the tests of the products under the feature, and the
  scripts and the release. Its notes stay outside the tree.
- rustls 0.23.48, `src/crypto/mod.rs`: `CryptoProvider` with public fields `kx_groups`,
  `signature_verification_algorithms` and `key_provider`, read in the vendored source.
- The Cargo Book, *Features*, section *Feature resolver version 2*
  (<https://doc.rust-lang.org/cargo/reference/features.html>): a development dependency activates
  features only in a build of a target that needs it. Read on 2026-12-10.
- [DEV-local-pq-tests-what-differs](DEV-local-pq-tests-what-differs.md): the time of the tests of
  the `post-quantum` pass.

## Consequences

- Positive: the products lose their `cfg` branches. Their tests run once, in one build. The second
  build, test run and lint of the workspace go from the local gate and from CI.
- Positive: the refusals of a default build are tested in every run, not only in the default
  pass.
- Positive: `fleet-core` drops `ml-dsa`, `fleet-server` and `fleet-tools` drop `x509-cert`, and
  the two copies of the ML-DSA name building in `fleet-server` and `fleet-tools` become one in
  `fleet-pki`.
- Negative / trade-offs: the public API of `fleet-tls` and `fleet-pki` holds ML-DSA-65 items in a
  build that cannot use them. A caller learns at run time, not at compile time, that the build
  lacks the capability.
- Negative / trade-offs: no test runs a default binary's wiring of the run-time answer. The tests
  with the capability passed as absent, the tests of `fleet-tls` and `fleet-pki` without the
  feature, and the `cargo check` of the binaries hold it between them.
- Negative / trade-offs: the no-feature test run of `fleet-tls` and `fleet-pki` and the
  `cargo check` of the binaries are two small builds of their own.
- Negative / trade-offs: the saving on the disk is not measured. The 127 s of tests of the second
  pass are the only evidenced number.
- Follow-ups, cut by topic:
  - the tracer: verifying an ML-DSA-65 package and floor pair end to end through `fleet-pki`,
    with `fleet-core` free of the feature;
  - the TLS side: the second chain of the listener and the Server's TLS material free of the
    feature, `fleet-transport` and `opamp-connect` without it;
  - the Server's CA signing ML-DSA-65 requests on the subject and SAN types of `fleet-pki`;
  - `opamp-fleetctl`'s package keys and `pki` commands on `fleet-pki`;
  - the gate: the `post-quantum` pass out of `scripts/check-rust.sh`, the two small runs in, the
    simpler post-quantum builds of `scripts/check-client-platform.sh` and
    `scripts/check-interop.sh`, and the structural test of the enforcement.
- Follow-ups, wording at the next normalization:
  - [SEC-bootstrap-certificates-and-enrolment §13](SEC-bootstrap-certificates-and-enrolment.md)
    names `x509-cert` and `ml-dsa` among the Server's issuance crates. The Server reaches them
    through `fleet-pki`.
  - [DEV-tests-run-by-nextest §1](DEV-tests-run-by-nextest.md) speaks of the default pass and the
    `post-quantum` pass. One pass and the no-feature run of `fleet-tls` and `fleet-pki` remain.
  - The *Enforcement* of
    [SEC-client-certificate-life-bounded](SEC-client-certificate-life-bounded.md) names tests "in
    a build with `post-quantum`". They run in every test build.
  - The *Consequences* and *Enforcement* of
    [DEV-ten-crates-drivers-apart](DEV-ten-crates-drivers-apart.md) speak of `opamp-connect`
    "with `post-quantum`". The graph check then holds that `opamp-connect` never links
    `fleet-pki`.
- Follow-up: the backlog entry goes with the last ticket that implements this record.

## Enforcement

The tests below will carry `Verifies: DEV-post-quantum-in-tls-pki`. They land with the
tickets that implement it.

- A structural test in `crates/fleet-core/tests/dependency_direction.rs` fails when:
  - a source, test, example or build script of a product names `feature = "post-quantum"`
    (clause 2);
  - a product other than the three binaries declares a `post-quantum` feature (clause 2);
  - the `post-quantum` feature of a binary names anything but `fleet-pki/post-quantum` and
    `fleet-tls/post-quantum` (clause 3);
  - a product names `ml-dsa`, `x509-cert` or `libcrux-ml-kem` as a normal or build dependency
    (clause 2);
  - a test target of a product requires `post-quantum` (clause 2).
- The refusal tests of the products, each with the capability passed as absent (clause 5):
  - the Client's start and install refusing `verification_key_ml_dsa`, and its floors fetched
    from `GET /v1/package-floors` alone;
  - the Server's start refusing each `_ml_dsa` key, its pairs offered as bytes and reported
    `unchecked`, and an ML-DSA CA and CSR treated as today;
  - `opamp-fleetctl` refusing every ML-DSA option.
- In `fleet-tls` and `fleet-pki`, tests run without the feature that their run-time answer is
  "absent" and each ML-DSA-65 operation fails as clause 4 says.
- `crates/fleet-tools/tests/release_workflow.rs` holds the release builds and the `PQ=` list of
  clause 3.
- `scripts/check-rust.sh` holds clause 6. Its self-test `scripts/test-check-rust.sh` fails when
  the script does one of these:
  - runs a second workspace pass with the feature;
  - omits the test run of `fleet-tls` and `fleet-pki` without the feature;
  - omits the `cargo check` of the binaries without the feature.
