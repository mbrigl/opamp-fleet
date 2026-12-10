# Spec: Post-quantum code in `fleet-tls` and `fleet-pki` alone, chosen at run time by the products

## Problem

The `post-quantum` feature is a compile switch through eight crates. On 2026-12-10 the products
named it on 270 lines: 63 logic branches, 140 test lines, 27 refusals of a key or an option, and
the rest documentation, imports and manifest lines. So the local gate builds, tests and lints the
whole workspace a second time with the feature. The tests of that second pass took about two
minutes in a full run, and the second build and lint came on top. The two passes left about
150 GB in the target directory, and that fill of the disk failed the `pre-push` hook twice in one
day. An agent that changes a product also writes and reads each ML-DSA-65 branch twice, once per
build, and a refusal of a default build is tested only in the pass without the feature.

## Solution

After this work, only `fleet-tls` and `fleet-pki` change with `post-quantum`. The products ask
those two crates at run time whether the build carries ML-DSA-65 and the hybrid key exchange, and
decide by the answer. The three binaries keep a `post-quantum` feature that only forwards to the
two crates, so the release is built as today, and a default binary still carries no ML-KEM and no
ML-DSA code.

The products' tests run once, in one build in which their development dependencies turn the
feature on in `fleet-tls` and `fleet-pki`. A product tests the refusal of a default build by
passing the capability as absent. Besides that build, the gate tests `fleet-tls` and `fleet-pki`
without the feature, and checks that the three binaries compile without it. The second pass of
the workspace goes.

An operator sees no change: every key, option, refusal text and signature report behaves as
today, in a release build and in a default build.

## Existing behaviour

What changes:

- `fleet-core`, `fleet-transport` and `opamp-connect` declare a `post-quantum` feature; they lose
  it. The binaries' features forward to `fleet-core`, `fleet-transport` and `opamp-connect`; they
  then forward to `fleet-pki` and `fleet-tls` alone.
- `fleet-core` verifies the ML-DSA-65 half of a package or floor pair with `ml-dsa` itself;
  `fleet-server` builds the names and the PEM of its ML-DSA-65 client certificates with
  `x509-cert`; `opamp-fleetctl` makes package keys with `ml-dsa` and its ML-DSA-65 CAs with
  `x509-cert`, with a second copy of the Server's name building. All three go through `fleet-pki`.
- The public ML-DSA-65 items of `fleet-pki` and `fleet-tls` exist only with the feature. They then
  stand in every build and fail at run time without it.
- The gate's `post-quantum` pass, its own crate list, its choice of tests by the difference of two
  test lists, and the `post-quantum` lint sets of `opamp-connect` and `fleet-transport` go. The
  platform check and the interop check stop naming the feature per crate.
- The release's SBOM list of post-quantum features names the three binaries alone.

What must stay, and what pins it:

- Every refusal of a default build, with its text naming the feature: the Client's start and
  install with `verification_key_ml_dsa`, the Server's start with each `_ml_dsa` key, the
  transport's ML-DSA identity, and every ML-DSA option of `opamp-fleetctl`. Pinned today by the
  tests compiled only without the feature (about ten, named in the tickets); each becomes a test
  with the capability passed as absent, so it runs in every build.
- A Server without ML-DSA-65 still stores, offers and serves ML-DSA-65 signatures as bytes, each
  reported `unchecked`. Pinned by the Server's test of the pair offered as bytes.
- A default Server does not tell an ML-DSA CA in `client_ca_file` or an ML-DSA CSR apart by its
  OID: it treats each as a classical one, as today. No test pins the CA side today; the tickets
  that change it write one.
- Everything a release build does with ML-DSA-65 and X25519MLKEM768: pinned by the products'
  tests that today run only in the `post-quantum` pass (73 of them), which run in the one build
  after their ticket, and by the release workflow test.
- The dependency graph checks: a default normal and build graph without `ml-dsa` and
  `libcrux-ml-kem`, and the graph of the binaries' feature with both.

No data migrates. No configuration, protocol or file format changes.

## Goals served

- Q-1: a default build keeps carrying no unaudited ML-KEM code, and every refusal of such a
  build is tested in every run.
- Q-3: the dependency graph checks of the supply chain stay, and `ml-dsa` and `x509-cert` leave
  the normal dependencies of the products.
- The rest serves the gate's cost, which no criterion of the specification names: one test
  build instead of two.

## User stories

1. As an operator, I want a release build and a default build to behave exactly as today, so
   that this work changes nothing I configured.
2. As an operator who builds without the feature, I want every ML-DSA-65 key or option refused
   with the text I see today, so that I know which build I need.
3. As an agent changing a product, I want no `post-quantum` branch in its code, so that I write
   and test each path once.
4. As an agent running the local gate, I want the workspace built and tested once, so that the
   gate takes less time and disk and the `pre-push` hook stops failing on a full disk.
5. As a reviewer, I want the refusals of a default build tested in every run, so that a broken
   refusal fails the gate I run and not only a pass I might skip.
6. As a maintainer, I want only `fleet-tls` and `fleet-pki` to link `ml-dsa`, `x509-cert` and
   `libcrux-ml-kem`, so that the post-quantum code and its audit concern lie in two crates.
7. As a maintainer, I want a structural test to fail when a product names the feature in code or
   a post-quantum dependency in its normal graph, so that the spread does not grow back.

## Implementation decisions

- `fleet-pki` answers whether the build carries ML-DSA-65, and `fleet-tls` whether its provider
  offers X25519MLKEM768 and verifies and loads ML-DSA-65. Each public item of the two crates
  stands in both builds with the same signature; without the feature an operation that needs
  ML-DSA-65 returns an error saying so, and a verification fails. The uninhabited key type
  `opamp-fleetctl` uses today without the feature is the pattern.
- A product's check that differs with a capability takes the capability as a parameter.
  Production code passes the answer of `fleet-pki` or `fleet-tls`; a test passes "absent".
- The refusal texts stay in the products, since they name the products' keys and options.
- `fleet-pki` owns the types of a subject and of a subject alternative name that its ML-DSA-65
  `Authority`, `Leaf` and request take, and the PEM of what they build. The Server's and
  `opamp-fleetctl`'s name building collapse into it.
- Recognising an ML-DSA CA or CSR by its OID waits on the run-time answer, so a default Server
  behaves as today.
- `x509-cert` stays an optional dependency of `fleet-pki`, behind the feature.
- Each binary's feature becomes exactly the forwarding to `fleet-pki` and `fleet-tls`.
- The order of the work: package-pair verification first (the tracer), then the TLS side, then
  the Server's CA, then `opamp-fleetctl`, then the gate. Each ticket removes from the
  `post-quantum` pass and the platform check the crates it frees of the feature, so the workspace
  stays green and the pass shrinks at each step.
- The ticket that first turns `fleet-pki`'s feature on through development dependencies adds the
  test run of `fleet-pki` without the feature to the gate, since from then on the one build
  compiles its default code out; the TLS ticket adds `fleet-tls` to that run the same way.
- `fleet-tls`'s feature enters the products' development dependencies only with the TLS ticket:
  before it, a test of `opamp-connect` compiled without the feature asserts the default anchor
  rule of `fleet-tls`, and would fail once the feature is unified on.
- The process candidates the triage of 2026-12-10 gave this spec are settled with the gate
  ticket: the cost of the second pass and its crate list go with the pass; the SoftHSM skip
  check then sees the ML-DSA-65 token test, which runs in the one build; a graph check holds
  that the default graph has no `x509-cert` of the version `fleet-pki` needs; and the line on
  release artifacts built otherwise than the checks is cut to what stays open.

## Testing decisions

- The seams stay those of today: each product's own tests of its configuration, start, CA and
  commands, the end-to-end tests of packages, self-update, chains and `pki`, and the release
  workflow test. The tests compiled only with or only without the feature lose their switch; a
  test of a default build's refusal passes the capability as absent.
- `fleet-pki` and `fleet-tls` get unit tests of their answer and of each ML-DSA-65 operation's
  failure without the feature; they run in the gate's no-feature run. Two product tests that
  assert `fleet-tls`'s default behaviour itself move there.
- The structural test of the dependency direction gains the checks of the record's enforcement.
- The gate's self-test fails when the script runs a second workspace pass with the feature, or
  omits the no-feature run or the `cargo check` of the binaries.
- Each ticket runs targeted builds and tests of what it touches; the `pre-push` hook runs the
  whole gate.

## Out of scope

- Anything the three post-quantum records decide about the protocol, the keys and the
  certificates.
- Whether ML-DSA-65 or ML-KEM enters a default build.
- What CI runs beyond the gate script, and the platforms of the platform check.
- Where the products' tests take their ML-DSA-65 keys from; a product may keep `ml-dsa` or
  `x509-cert` as a development dependency.
- The rewording of other records' clauses the record lists for the next normalization.
- The self-test case of the scoped `post-quantum` pass in the process candidates' ticket 01: it
  waits for this spec and then tests what remains.

## ADR impact

- Implements DEV-post-quantum-in-tls-pki (accepted 2026-12-10). It narrows clauses of
  DEV-ten-crates-drivers-apart, SEC-key-exchange-hybrid-ml-kem, PKG-signatures-hybrid-ml-dsa,
  SEC-agent-plane-ml-dsa-chains and DEV-local-pq-tests-what-differs; the parts it names as staying
  bind as before.
- Binding besides, by the paths the tickets touch: DEV-tests-run-by-nextest,
  DEV-timed-waits-need-reasons, NUC-checks-are-bash, NUC-decisions-cite-tests,
  NUC-large-work-is-planned, OPS-operator-program-fleetctl, OPS-actions-pinned-by-sha,
  SEC-bootstrap-certificates-and-enrolment, SEC-client-certificate-life-bounded,
  SEC-admission-bootstrap-ca-optional, SEC-secrets-wiped-client-copies-locked,
  SEC-suites-prefer-256-bit-keys, SEC-tls13-bounded-input-capped-waits, and the others the sensor
  lists per ticket.
- No new ADR: the record decides the form, and the human decided its open questions on
  2026-12-10. The clauses it narrows are not edited; the next normalization consolidates them.
