# SEC-post-quantum-hybrid: A `post-quantum` build adds ML-KEM to the key exchange and ML-DSA-65 to signatures and chains

- **Status:** 🟢 accepted
- **Date:** 2026-12-16
- **Deciders:** Markus Brigl
- **Applies to:** the `post-quantum` feature and the `ml-dsa`, `x509-cert` and `libcrux-ml-kem` dependencies in the `Cargo.toml` of every workspace crate and every `cfg`, `cfg!` and `cfg_attr` on that feature under `crates/`, the public API of `crates/hivevm-tls/` and `crates/hivevm-pki/` with and without the feature, the key exchange groups, signature verification algorithms, key provider and certificate choice of `hivevm_tls` in `crates/hivevm-tls/src/lib.rs`, `crates/hivevm-tls/src/x25519_mlkem768.rs`, `crates/hivevm-tls/src/ml_dsa.rs` and `crates/hivevm-tls/src/client.rs`, every rustls server configuration of production code under `crates/`, the `rustls` version in `Cargo.lock` and `fuzz/Cargo.lock`, the reading, issuing and verification of ML-DSA keys, certificates and CSRs in `crates/hivevm-pki/src/`, every check of a product that differs with the ML-DSA-65 or hybrid key exchange capability in `crates/fleet-core/`, `crates/hivevm-transport/`, `crates/hivevm-opamp-connect/`, `crates/fleet-server/`, `crates/fleet-server-ha/`, `crates/fleet-agent/` and `crates/fleet-tools/`, the listener's identities in `crates/hivevm-transport/src/server/listen.rs` and the Client's trust and identity in `crates/hivevm-opamp-connect/src/client/connection.rs`, the CSRs and proofs in `crates/fleet-protocol/src/csr.rs` and `crates/fleet-protocol/src/renewal.rs`, the Server's listener material and listeners in `crates/fleet-server/src/listeners/tls.rs` and `crates/fleet-server/src/listeners/listen.rs`, its signing CAs in `crates/fleet-server/src/trust/ca.rs`, the renewal and move paths in `crates/fleet-server/src/fleet/approval.rs`, the pending queue in `crates/fleet-server/src/trust/enrolment.rs` with its adapters in `crates/fleet-server/src/stores/fs/enrolment.rs`, `crates/fleet-server-ha/src/stores/postgres/enrolment.rs` and `crates/fleet-server-ha/src/stores/postgres/schema.rs`, the CSR's handling in `crates/fleet-server/src/agent_plane/agent_cases.rs`, `GET /api/v1/enrolments` in `crates/fleet-server/src/operator_plane/api/enrolment.rs`, the register of signed certificates in `crates/fleet-server/src/trust/revocation.rs`, `pki status` and the certificate watch in `crates/fleet-server/src/trust/pki.rs`, `crates/fleet-server/src/program.rs` and `crates/hivevm-pki/src/ending.rs`, the entry signatures and the offer in `crates/fleet-server/src/domain/packages.rs` and the floors in `crates/fleet-server/src/domain/floors.rs` with their stores, the signature and floor routes of `crates/fleet-server/src/operator_plane/api/packages.rs` and `crates/fleet-server/src/agent_plane/transport.rs`, the `[tls]`, `[client_ca]` and `[packages]` sections of `server.toml` and their parsing in `crates/fleet-server/src/trust/sections.rs` and `crates/fleet-server/src/config.rs`, the Packages and Enrolments tabs of `crates/fleet-server/static/index.html`, the Client's package and self-update checks and floors in `crates/fleet-agent/src/packages/`, the `[packages]` and `[gateway.tls]` sections of `supervisor.toml` in `crates/fleet-agent/src/config/mod.rs` and the fleet files read in `crates/fleet-agent/src/config/init.rs`, the Agent description a Client reports, the Client's key and CSR in `crates/fleet-agent/src/connection/csr.rs` and its trust in `crates/fleet-agent/src/connection/tls.rs`, its OpAMP connections, its downloads from the Server and the exemption of its own telemetry in `crates/fleet-agent/src/observability/telemetry.rs`, the Gateway's downstream listener, admission, fetches and floor routes in `crates/fleet-agent/src/gateway/`, the signing files, the `package keygen`, `package sign` and `package floor` commands and the `pki` commands and fleet files of `crates/fleet-tools/`, the fuzz targets under `fuzz/` that read ML-DSA keys, certificates and CSRs, the `LIBCRUX_DISABLE_SIMD128` setting of `.cargo/config.toml`, `deny.toml` and its `[graph] targets`, the passes, test runs, lints and graph checks of `scripts/check-rust.sh` and its self-test, the post-quantum builds of `scripts/check-client-platform.sh` and `scripts/check-interop.sh`, the workflows that build and release the binaries with the `PQ=` list of `.github/workflows/release.yml` and its test in `crates/fleet-tools/tests/release_workflow.rs`, the structural test `crates/fleet-protocol/tests/dependency_direction.rs`, and every document that names the TLS key exchange, tells an operator how to make, distribute or check a package signing key, or how a host or a Gateway moves to ML-DSA certificates and the classical client CA is retired

## Context

The [specification](../SPECIFICATION.md) puts the security of the fleet first: **Q-1** *Secure
by default* installs no package without a valid signature, and its threat model counts a recorded
connection as exposed. **Q-6** *No downgrade* rests on a floor only the operator can sign, **G-17**
requires every connection to authenticate both ends, and **Q-3** checks the supply chain before a
merge. A large quantum computer breaks all of the
classical cryptography the fleet used:

- **Key exchange.** Every connection negotiated X25519, P-256 or P-384. Traffic recorded now can
  later be decrypted: the configurations a Server delivers, the CSRs and certificates of enrolment,
  the Operator plane's credentials, and what the Server sends to its stores (*harvest now,
  decrypt later*).
- **Package and floor signatures.** Both rest on one Ed25519 key
  ([PKG-signed-packages-and-delivery §52](PKG-signed-packages-and-delivery.md),
  [PKG-versions-high-water-mark-floor §14](PKG-versions-high-water-mark-floor.md)), and the
  self-update rests on the same check
  ([CLT-self-update-one-lifecycle](CLT-self-update-one-lifecycle.md)). A forged signature runs
  code as the Client's service account, its own binary included.
- **Certificates.** A quantum computer recovers an ECDSA private key from its public key. Whoever
  holds one can sign as the client CA and mint a member certificate, or sign as the server CA and
  stand in for the Server. Admission on the Agent plane is membership alone
  ([SEC-admission-bootstrap-ca-optional §6](SEC-admission-bootstrap-ca-optional.md)), so a forged
  member certificate opens the fleet.

[`docs/HARDENING.md`](../HARDENING.md) records this as **H20** and cuts the move into three hybrid
steps: the TLS key exchange, the package and floor signatures, the certificates. This record
decides all three, and where their code lives. The signatures came first: they are pure Rust,
both ends are this project's, and they guard the path that puts code on a host. OpAMP leaves the
signature to the Agent (`DownloadableFile.signature`, *Code Signing*), so no peer has to support
anything. A key pinned on every host before the computer exists cannot be talked around
afterwards.

The binaries are built with the feature for a release. `.github/workflows/release.yml` passes
`--features post-quantum` to `fleet-agent`, `fleet-tools`, `fleet-server` and `fleet-server-ha`,
and its SBOM runs name those four features in `PQ=`. `scripts/check-release-build.sh` and
`scripts/check-glibc-floor.sh` build the same way.

### The libraries

- **ring has no ML-KEM and no ML-DSA.** The `ring` provider of rustls offers X25519, P-256 and
  P-384 alone.
- **rustls and webpki ship the hybrid and ML-DSA only with `aws-lc-rs`.** That provider brings
  AWS-LC's C, assembly and cmake into every build.
  [SEC-tls13-transports-bounded §5](SEC-tls13-transports-bounded.md) keeps it out,
  `deny.toml` bans it, and the human declined it on 2026-12-04 and again on 2026-12-05. rustls
  0.23.46 names the scheme `ML_DSA_65` as `0x0905` in `enums.rs`. `rustls-pki-types` 1.15.1 names
  its algorithm identifier in `alg_id.rs`. `rustls-webpki` 0.103.16 lists its ML-DSA verifiers
  under `aws-lc-rs` alone.
- **rustls takes a key exchange group, a verifier and a key loader from outside.** A
  `CryptoProvider` lists its groups as `SupportedKxGroup` values, takes its signature
  verification algorithms as a `WebPkiSupportedAlgorithms` and its key loading as a
  `KeyProvider`. A listener takes a `ResolvesServerCert`, a client a `ServerCertVerifier` and a
  `ResolvesClientCert`. rustls 0.23.49, which the workspace takes, makes a `CryptoProvider`
  run-time data with the public fields `kx_groups`, `signature_verification_algorithms` and
  `key_provider`. So the `ring` provider stays for the suites and the classical signatures and
  gains one group, one verifier and one key loader.
- **A rustls server ranks the groups itself.** Since 0.23.49 it takes a hybrid both sides list, then
  P-384, then X25519 or P-256. The client's order decides only within a rank, and no setting
  changes the rank. Until 0.23.48 the client's order decided alone. A client that offers P-384 and
  no hybrid would therefore get P-384 from a server that offers it, after a HelloRetryRequest.
  Measured on 2026-12-16, such a handshake costs the server 0.96 ms, and one over X25519 0.16 ms.
  That matters most where many peers connect at once, as the Agents of a lost instance do
  (**G-20**). A rustls client remembers the group, so only its first handshake costs the retry.
  Go 1.23, whose default groups lack X25519MLKEM768 and include P-384, pays it on every full
  handshake.
- **A client can name its trust anchors, and a listener can read them.** A `ServerCertVerifier`
  returns `root_hint_subjects`. rustls sends them as the `certificate_authorities` extension of
  RFC 8446, section 4.2.4, and a listener reads them as `ClientHello::certificate_authorities()`.
  rustls does not show the listener `signature_algorithms_cert` (rustls issue #3214, found by an
  earlier agent session and not reread).
- **The hybrid group is a standard, and the peers speak it.** RFC 10024 names X25519MLKEM768 with
  the codepoint `0x11EC`. Chrome offers it by default from version 131, and Go from 1.24 when the
  application names no curves.
- **Cryspen's `libcrux-ml-kem` is the pure-Rust ML-KEM with proofs.** The portable and the AVX2
  code is formally verified with hax and F\*: panic freedom and functional correctness against
  FIPS 203. The NEON code for aarch64 is not. Constant time is best-effort. The crate has not been
  independently audited. It compiles no C. The build scripts of `libcrux-ml-kem`,
  `libcrux-intrinsics` and `libcrux-sha3` turn on the NEON code for every aarch64 build, unless
  `LIBCRUX_DISABLE_SIMD128` is `1`. The release ships two aarch64 builds: Linux and macOS.
- **RustCrypto's `ml-dsa` is young.** It has never been independently audited. In January 2026
  its verification accepted signatures it had to refuse (CVE-2026-24850, fixed in 0.1.0-rc.4).
  The workspace takes 0.1.2, which writes and reads its PKCS#8 key in the `seed` form; a key in
  the `expandedKey` or `both` form of RFC 9881 does not load.
- **`rcgen` 0.14 signs ML-DSA only with `aws-lc-rs`, and cannot read an ML-DSA CSR.** Its CSR
  reader verifies the request's signature through `x509-parser` with `ring`. `x509-cert` 0.3
  builds certificates and requests from a signer of the RustCrypto `signature` traits, and shares
  `der` 0.8 and `spki` 0.8 with `ml-dsa`.
- **reqwest builds from the process provider.** reqwest 0.13.5 takes
  `CryptoProvider::get_default()` for its verifier and for a client identity, and also takes a
  rustls configuration built elsewhere.
- **`cargo deny` checks every target by default.** `libcrux-intrinsics` names `core-models` 0.0.7
  under `cfg(hax)`. Through `hax-lib` 0.3.7 and `hax-lib-macros` 0.3.7 it pulls
  `proc-macro-error2`, unmaintained under RUSTSEC-2026-0173. Only the hax verification toolchain
  sets `cfg(hax)`, so no `cargo build` compiles that code, but it stands in `Cargo.lock`. The
  human chose on 2026-12-05 to gate the targets the project ships.
- **Go is reported to support ML-DSA in `crypto/x509` and `crypto/tls` from 1.27.** An earlier
  agent session found it, and it was not reread. Whether a Go agent offers ML-DSA by default, or
  makes an ML-DSA key for its own request, was not checked.
- **The PKCS#11 token signs ECDSA P-256 alone**
  ([SEC-admission-bootstrap-ca-optional §37](SEC-admission-bootstrap-ca-optional.md)). Whether
  SoftHSM2 or `cryptoki` handle ML-DSA was not checked.

### The fleet

- **An installed Client checks exactly 64 bytes of package signature.** `ring` verifies Ed25519
  over 64 bytes, and the Server refused any other length
  ([PKG-signed-packages-and-delivery §18](PKG-signed-packages-and-delivery.md)). A Client already
  in the field refuses a longer signature, the self-update that would bring it the new check
  included.
- **An installed Client refuses an unknown floor field.** `Floor` is read with
  `deny_unknown_fields`, and a body that does not parse refuses every package offer
  ([PKG-versions-high-water-mark-floor §17](PKG-versions-high-water-mark-floor.md)).
- **The package verification key is the host's trust anchor.** The Server never sets
  `[packages]` ([CLT-supervisor-set-and-log-level](CLT-supervisor-set-and-log-level.md)), so a
  second key reaches a host the way the first one does.
- **Trust anchors reach a host through its files alone.** A Client refuses offered TLS settings
  ([SEC-connection-settings-never-plaintext §8](SEC-connection-settings-never-plaintext.md)). The
  server CA reaches a host as `server-ca.pem` among the fleet's files
  ([SEC-enrolment-bootstrap-or-token §6](SEC-enrolment-bootstrap-or-token.md)).
  An install copies it beside the configuration, and the Client reads that copy.
- **The verifier of a client certificate is always this project's.** The Server and a Gateway
  verify it. Foreign software only verifies a server chain.
- **The sizes grow.** An ML-DSA-65 signature is 3 309 bytes and its public key 1 952, where
  Ed25519 takes 64 and 32. An ML-DSA-65 certificate is about 5.5 KB.

### The human's choices for the certificates (2026-12-05)

- This project's Clients, Gateways and Server authenticate one another with ML-DSA. Foreign OpAMP
  agents keep the classical chain. The Operator plane keeps its classical certificate until
  browsers offer post-quantum authentication.
- A chain is pure ML-DSA-65, with the TLS 1.3 codepoint of the IETF draft for ML-DSA in TLS and
  the X.509 identifier of RFC 9881. The authentication of such a connection then rests on ML-DSA
  alone, and the human accepts that. A composite signature waits until TLS has codepoints for one.
- A Host moves to ML-DSA at once only from a chain the Server signed back to an enrolment an
  operator approved, and only once. Any other move waits for an operator.
- The strict anchor rule covers OpAMP, downloads from the Server, and a Gateway's fetches from the
  Server. A Client's own telemetry flows outward only, and a package carries its own hybrid
  signatures, so both keep accepting the classical chain.
- The operator retires the classical client CA.

### Where the code lives

The `post-quantum` feature keeps unaudited ML-KEM and ML-DSA code out of a default build. It was a
compile switch through eight crates: on 2026-12-10, 270 lines in the products named it, 63 of
them logic branches. `scripts/check-rust.sh` therefore built, tested and linted the workspace a
second time with the feature. That pass's tests took about 127 s
([DEV-local-gate-scopes-affected-crates](DEV-local-gate-scopes-affected-crates.md)), and the run
left about
150 GB in `target/debug`, which made the `pre-push` hook fail twice on 2026-12-09.

The products' logic branches ask one question of the build: does it carry ML-DSA-65. Whether the
provider offers X25519MLKEM768 and verifies ML-DSA-65 in TLS has no product site; it lies wholly
inside `hivevm_tls::provider()`. No product names `X25519MLKEM768` or `libcrux`. `hivevm-pki`
holds the ML-DSA-65 key, verification, requests, `Authority` and `Leaf`. The human decided on
2026-12-10 that the products ask `hivevm-tls` and `hivevm-pki` at run time, that the product
tests run once in one build, that a default binary recognises no ML-DSA CA or CSR, and that
`x509-cert` stays optional in `hivevm-pki`. On 2026-12-12 the human dropped a `cargo check` of
the binaries without the feature: the plain `cargo build` of `scripts/check-rust.sh` takes
no development dependency and already compiles them without it. The human keeps the local gate
full, and discarded moving the `post-quantum` pass or the feature matrix to CI on 2026-12-09.

Cargo's feature resolver version 2, which the workspace sets, activates the features a
development dependency asks for only in a build of a target that needs it, such as a test. So the
development dependencies of clause 6 leave a release build and `cargo tree -e normal,build` as
they are. Inside a test build of the whole workspace, they turn the feature on in `hivevm-tls`
and `hivevm-pki` for every crate. That is why those two crates also need a test run of their own
without it.

### The records it shapes

Other records state in their own clauses what holds there, and point here for the feature, the
group and the ML-DSA chains:

- [SEC-tls13-transports-bounded §5](SEC-tls13-transports-bounded.md): TLS 1.3
  alone, rustls, the three suites, `ring` for everything but the hybrid group and ML-DSA, no
  OpenSSL and no `aws-lc-rs`;
- [DEV-shared-communication-libraries §2](DEV-shared-communication-libraries.md),
  [DEV-crates-cut-by-concern §7](DEV-crates-cut-by-concern.md),
  [DEV-shared-communication-libraries §10](DEV-shared-communication-libraries.md),
  [DEV-shared-communication-libraries §11](DEV-shared-communication-libraries.md): the feature
  sets of the crates, `ml_dsa` of `hivevm-pki` and of `hivevm-tls`, the group behind the feature of
  `hivevm-tls`, and the listener's second identity;
- [DEV-local-gate-scopes-affected-crates §6, §10 and §11](DEV-local-gate-scopes-affected-crates.md):
  the one
  pass and the runs beside it;
- [SEC-admission-bootstrap-ca-optional §5 and §8](SEC-admission-bootstrap-ca-optional.md) and
  [SEC-admission-bootstrap-ca-optional §37 and §41](SEC-admission-bootstrap-ca-optional.md);
- [SEC-enrolment-bootstrap-or-token §6, §14 and §16](SEC-enrolment-bootstrap-or-token.md) and
  [SEC-enrolment-bootstrap-or-token §17, §18 and §24](SEC-enrolment-bootstrap-or-token.md);
- [SRV-state-stores-contract-pair §8 and §9](SRV-state-stores-contract-pair.md);
- [OPS-operator-program-fleetctl §5, §6, §7, §8 and §9](OPS-operator-program-fleetctl.md) and
  [OPS-operator-program-fleetctl §11, §13, §16, §21 and §22](OPS-operator-program-fleetctl.md);
- [CLT-modes-and-gateway-bounds §4, §11 and §18](CLT-modes-and-gateway-bounds.md).

Checked and left as they stand: "`hivevm-tls` names no workspace crate but `hivevm-pki`. It names
that one only behind `post-quantum`"
([DEV-crates-cut-by-concern §8](DEV-crates-cut-by-concern.md)) stays true. The run-time
answer of `hivevm-tls`, the issuer of a certificate and the choice of a chain take rustls and DER
alone.

## Decision

We will add, in a build with `post-quantum` whose code lives in `hivevm-tls` and `hivevm-pki`
alone, the hybrid key exchange X25519MLKEM768, ML-DSA-65 package and floor signatures beside
Ed25519, and pure ML-DSA-65 chains on the Agent plane.

### Where the code lives

1. **Two crates carry the post-quantum code.**
   - `hivevm-pki` and `hivevm-tls` are the only crates whose code changes with `post-quantum`.
   - In `hivevm-pki`, only `post-quantum` may bring `ml-dsa` and `x509-cert` into the graph.
   - In `hivevm-tls`, only `post-quantum` may bring `libcrux-ml-kem` and the feature of
     `hivevm-pki`.
   - `x509-cert` must stay an optional dependency of `hivevm-pki`.
2. **The products carry no post-quantum code switch.** The products are `hivevm-opamp`,
   `hivevm-opamp-connect`, `hivevm-transport`, `hivevm-nofollow`, `hivevm-archive`, `fleet-core`,
   `fleet-server`, `fleet-server-ha`, `fleet-agent` and `fleet-tools`.
   - No source, test, example or build script of a product may name `feature = "post-quantum"`,
     in `cfg`, `cfg!` or `cfg_attr`.
   - `hivevm-opamp`, `hivevm-opamp-connect`, `hivevm-transport`, `hivevm-nofollow`,
     `hivevm-archive` and `fleet-core` must declare no `post-quantum` feature.
   - No product may name `ml-dsa`, `x509-cert` or `libcrux-ml-kem` as a normal or build
     dependency.
   - No test target of a product may carry `required-features` with `post-quantum`.
3. **The binaries select the feature.**
   - `fleet-agent`, `fleet-server`, `fleet-server-ha` and `fleet-tools` must each declare exactly
     `post-quantum = ["hivevm-pki/post-quantum", "hivevm-tls/post-quantum"]`.
   - That feature forwards and gates no code of its own crate.
   - Each release build of the four programs must pass `--features post-quantum`.
   - The `PQ=` list of the SBOM runs must name the four binaries' features and no other crate's.
   - A default build carries no ML-KEM and no ML-DSA code.
4. **`hivevm-tls` and `hivevm-pki` answer at run time.**
   - Every public item of each must stand in a build with and without `post-quantum`, with the
     same signature.
   - `hivevm-pki` must answer whether the build carries ML-DSA-65.
   - `hivevm-tls` must answer whether its provider offers X25519MLKEM768, and whether it verifies
     and loads ML-DSA-65.
   - Without the feature, an operation that needs ML-DSA-65 must return an error saying the build
     carries no ML-DSA-65. A verification must fail.
   - `hivevm-pki` must own the types of a subject and of a subject alternative name that its
     ML-DSA-65 `Authority` and `Leaf` take, and the PEM of what they build. No product may name a
     type of `x509-cert`.
5. **The products decide by the answer, and every build behaves as today.**
   - A product's check that differs with a capability must take the capability as a parameter.
   - Production code must pass the answer of `hivevm-pki` or `hivevm-tls`.
   - Each refusal of a key or an option in a build without the feature must keep its text, which
     names the feature.
   - A Server without ML-DSA-65 must still store, offer and serve ML-DSA-65 signatures as bytes,
     each reported `unchecked` ([SEC-post-quantum-hybrid §29](SEC-post-quantum-hybrid.md)).
   - Without ML-DSA-65, the Server must not tell an ML-DSA CA in `client_ca_file` or an ML-DSA CSR
     apart by its OID. It must treat each as a build without the feature treats it today.
6. **One test build.**
   - Each product must turn on `post-quantum` of `hivevm-tls` and of `hivevm-pki` in its
     development dependencies, where it depends on that crate.
   - A product must test a refusal of a default build by passing the capability as absent.
   - `scripts/check-rust.sh` must test `hivevm-tls` and `hivevm-pki` without `post-quantum`.
   - The plain build of `scripts/check-rust.sh` must take no development dependency, so it
     compiles `fleet-agent`, `fleet-server`, `fleet-server-ha` and `fleet-tools` without
     `post-quantum` where they are in scope. In a whole run it unifies the normal features of every
     member, wider than a program's own build; no member turns `post-quantum` on there. No
     `cargo check` of them runs besides.
   - `scripts/check-rust.sh` must not build, test or lint the workspace a second time with the
     feature.
   - Its dependency graph checks stay. The default normal and build graph names no `ml-dsa` and
     no `libcrux-ml-kem`. The graph with the four binaries' feature names both.

### The key exchange

7. **X25519MLKEM768, codepoint `0x11EC`, in TLS 1.3 alone.** RFC 10024 defines it.
   `hivevm_tls::provider()` must offer the group for TLS 1.3 only.
8. **The wire format puts ML-KEM first, as RFC 10024 orders it for this group.**
   - The client's share is the ML-KEM-768 encapsulation key (1 184 bytes), then the X25519 share
     (32 bytes): 1 216 bytes.
   - The server's share is the ML-KEM-768 ciphertext (1 088 bytes), then the server's X25519 share
     (32 bytes): 1 120 bytes.
   - The shared secret is the ML-KEM-768 shared secret (32 bytes), then the X25519 shared secret
     (32 bytes): 64 bytes. TLS 1.3 takes it as the input of its key schedule.
9. **A malformed share fails the handshake.**
   - A share of another length must fail it, on either side.
   - The server must check the encapsulation key as section 7.2 of FIPS 203 asks, before it
     encapsulates. A key that fails the check must fail the handshake.
   - An X25519 half that yields the all-zero secret must fail the handshake.
   - rustls answers each of these with an `illegal_parameter` alert.
   - ML-KEM decapsulation does not fail: a tampered ciphertext yields another secret. The
     handshake then fails at the first message the peers protect with it.
10. **ML-KEM-768 comes from Cryspen's `libcrux-ml-kem`, X25519 from `ring`.**
    - `libcrux-ml-kem` must be built with its default features off and `mlkem768` alone.
    - Every build must take the formally verified code: AVX2 or portable on x86_64, portable on
      aarch64. `.cargo/config.toml` must set `LIBCRUX_DISABLE_SIMD128` to `1` for every cargo
      command run in the checkout, forced over the environment. The human decided this on
      2026-12-05.
    - X25519 is the group of rustls' `ring` provider, so its checks stay those of every classical
      handshake.
    - The randomness of the key pair and of the encapsulation must come from `ring`'s system
      random source, as every other key of a handshake does.
    - The group must live in the `hivevm-tls` crate, beside `provider()`.
    - The code must hold the ML-KEM private key, the seeds and the ML-KEM shared secret in buffers
      wiped on drop. rustls wipes the combined secret.
    - The copies at the boundary of `libcrux-ml-kem` are not wiped, because its types offer no
      wiping. These copies are:
      - the seed passed by value;
      - the private key struct it returns, and the one built to decapsulate;
      - the shared secret's slot in the tuple it returns;
      - what it copies inside its calls.
    - No C library may enter the build. `deny.toml` must keep banning `aws-lc-rs` and
      `aws-lc-sys`.
11. **The hybrid group is offered first, X25519 stays beside it, and a server offers no P-384.**
    - **The client's groups.** `provider()`, from which every client is built, must list
      X25519MLKEM768 with `post-quantum`, then X25519, P-256 and P-384.
    - **The server's groups.** Every rustls server configuration of production code must be built
      by `hivevm_tls::server_builder()`. It must list X25519MLKEM768 with `post-quantum`, then
      X25519 and P-256, and no other group.
    - **The client's shares.** A client with the feature must send two key shares: the hybrid one
      and a plain X25519 one, by rustls' hybrid component. A server that takes X25519 needs no
      HelloRetryRequest. A server that takes only P-256 or P-384 asks for one.
    - **What a server takes.** From a server with the feature, a peer that offers the hybrid gets
      it, wherever it stands in the peer's list. Any other peer gets X25519 or P-256, whichever it
      lists first. A peer that offers no group the server offers is refused.
    - An update of rustls must not add a group to either list.
    - No configuration may choose a group, and no peer may be refused for lacking the hybrid.
12. **The group covers every connection built from `provider()`.** That is the Agent plane, the
    Operator plane, the Gateway, the Client's `wss://` and `https://`, the Server's outbound
    connections and its stores, and the operator program's fetches.
13. **The build decides whether ML-KEM is in it.**
    - The `hivevm-tls` crate has a Cargo feature, `post-quantum`, off by default and linted alone
      and with `client`. Only with it does `libcrux-ml-kem` enter the dependency graph.
    - `hivevm-transport` and `hivevm-opamp-connect` have no such feature. They ask `hivevm-tls`
      at run time whether its provider offers the group
      ([SEC-post-quantum-hybrid §4](SEC-post-quantum-hybrid.md)).
    - The `post-quantum` feature of `fleet-agent`, `fleet-server`, `fleet-server-ha` and
      `fleet-tools` turns it on, beside the ML-DSA of
      [SEC-post-quantum-hybrid §29](SEC-post-quantum-hybrid.md).
    - A default build offers the classical groups of clause 11 and carries no ML-KEM code.
    - The published release artifacts must be built with the feature, as
      [SEC-post-quantum-hybrid §29](SEC-post-quantum-hybrid.md) builds them.
14. **The ClientHello grows by about 1.2 KB.** A client with the feature sends 1 248 bytes of key
    shares in place of 32. rustls then remembers the group a server took, per client
    configuration, and sends that group's share alone to it. A server with the feature sends
    1 120 bytes where it took the hybrid. Each such handshake costs one ML-KEM-768 key generation,
    encapsulation and decapsulation beside the X25519 one. No bound of
    [SEC-tls13-transports-bounded](SEC-tls13-transports-bounded.md) changes.
15. **`cargo deny` checks the targets the project ships.**
    - `deny.toml` must name in `[graph] targets` exactly the targets of the release build matrix
      in `.github/workflows/release.yml`.
    - A dependency only reachable under a `cfg` none of them sets, such as `cfg(hax)`, is not
      gated.

### Package and floor signatures

16. **ML-DSA-65 of FIPS 204, from RustCrypto's `ml-dsa`, no older than 0.1.1.**
    - It is the pure variant with an empty context string. The hedged signing of FIPS 204 is used,
      so signing twice gives two different signatures. Both are valid.
    - No C library may enter the build. `deny.toml` must keep banning `aws-lc-rs` and
      `aws-lc-sys`.
17. **Both algorithms sign the same statements.**
    - A package entry: `statement(agent_type, version, content_hash)`, prefix
      `opamp-fleet-package-v1`
      ([PKG-signed-packages-and-delivery §52](PKG-signed-packages-and-delivery.md)).
    - A floor: `floor_statement(agent_type, version)`, prefix `opamp-fleet-floor-v1`
      ([PKG-versions-high-water-mark-floor §14](PKG-versions-high-water-mark-floor.md)).
    - The prefixes keep a package and a floor apart for ML-DSA as they do for Ed25519.
18. **Valid means both verify.** Where an ML-DSA-65 key is set, a signature pair is valid only when
    the Ed25519 signature and the ML-DSA-65 signature each verify over the statement. One without
    the other is invalid. No reading may accept either alone.
19. **The operator holds a second package key pair.**
    - `opamp-fleetctl package keygen --ml-dsa --out <file>` must write the private key as its
      32-byte FIPS 204 seed and print the public key in hex.
    - The Ed25519 key and its file stay as they are.
20. **The Client's package key is host-local, beside the first.**
    - `supervisor.toml` may name `[packages] verification_key_ml_dsa`, the hex ML-DSA-65 public
      key. A malformed key must fail the start, naming it.
    - It takes effect only together with `verification_key`. Set alone, it must fail the start.
    - The fleet files carry it as `package-signing-key-ml-dsa.pub`. The installers must write it
      into `supervisor.toml` as they write `package-signing-key.pub`.
    - `opamp-fleetctl pki init --ml-dsa` must make the ML-DSA-65 key pair as it makes the Ed25519
      one. It writes the seed and `package-signing-key-ml-dsa.pub` into the offline directory, and
      the public key into `supervisor.toml.fragment`. The same flag makes the ML-DSA CAs and
      server certificate too ([SEC-post-quantum-hybrid §45](SEC-post-quantum-hybrid.md)).
    - The Server must never set, offer or change it. A host gets it by an install or by an edit
      of its own file. Removing it is the host operator's decision and returns that host to
      Ed25519 alone.
21. **The Server may hold the package key too, and only reports.**
    - `server.toml` may name `[packages] verification_key_ml_dsa`. With it, the Server must check
      each ML-DSA signature:
      - an entry's when it is written and when the store is loaded, as
        [PKG-signed-packages-and-delivery §19](PKG-signed-packages-and-delivery.md) does for
        Ed25519;
      - a floor's when it is written and when the floors are listed.
    - It must store an invalid one and warn. The Client decides.
22. **A Client with both keys says so in its description.** Every Agent of such a Client must
    report the non-identifying attribute `opamp_fleet.package.signature` with the value
    `ed25519+ml-dsa-65`. A Client without the ML-DSA key reports no such attribute. The attribute
    only tells the Server which signature to send; it grants nothing.
23. **An offer to such a Client carries both signatures, Ed25519 first.**
    - `DownloadableFile.signature` is exactly 3 373 bytes: the 64 of Ed25519, then the 3 309 of
      ML-DSA-65, as [PKG-signed-packages-and-delivery §18](PKG-signed-packages-and-delivery.md)
      lays it out. The sizes are fixed, so the split needs no length field.
    - The Client must refuse any other length, an Ed25519 signature alone included, before a byte
      is downloaded, with a status that names the ML-DSA key as the reason.
    - Both signatures must verify on the staged bytes before the artifact is opened, as
      [PKG-signed-packages-and-delivery §52](PKG-signed-packages-and-delivery.md) orders for one.
    - The self-update must check the same way.
24. **Such a Client keeps a floor only when both verify.**
    - The Client fetches `GET /v1/package-floors/ml-dsa-65` in place of `GET /v1/package-floors`.
      Its body maps an Agent type to `version`, `signature` and `signature_ml_dsa`.
    - A floor whose pair does not verify must not be kept.
    - The kept file `package-floors.json` keeps its format: a floor is verified when it is kept and
      not again when read
      ([PKG-versions-high-water-mark-floor §17](PKG-versions-high-water-mark-floor.md)), so a
      Client rolled back to a version without the ML-DSA check still reads it.
25. **A package entry on the Server holds both signatures.**
    - `PUT …/entries/{os}/{arch}/signature` takes `{signature, signature_ml_dsa}`
      ([PKG-signed-packages-and-delivery §18](PKG-signed-packages-and-delivery.md)). `signature`
      stays required; `signature_ml_dsa` is optional and is the hex ML-DSA-65 signature. The pair
      is written as given, so a write without `signature_ml_dsa` removes a stored one.
    - Writing new bytes to an entry must remove both.
    - Each entry reports `signature_state` for Ed25519 and `signature_ml_dsa_state` with the same
      four values.
26. **The offer follows the attribute.**
    - An Agent that reports `opamp_fleet.package.signature = ed25519+ml-dsa-65` must receive both
      signatures as [SEC-post-quantum-hybrid §23](SEC-post-quantum-hybrid.md) lays them out. An
      entry without an ML-DSA signature is no candidate for it, and the fleet view says the ML-DSA
      signature is missing.
    - Every other Agent must receive the Ed25519 signature alone.
27. **The floors are served twice.**
    - A floor holds an optional `signature_ml_dsa`. `PUT /api/v1/package-floors/{agent_type}`
      takes it beside the signature.
    - `GET /v1/package-floors` must answer exactly as before the ML-DSA signature, so an installed
      Client still parses it.
    - `GET /v1/package-floors/ml-dsa-65` answers the same floors with both signatures, a floor
      without an ML-DSA signature left out. It must stand behind the same admission.
    - A Gateway must fetch and serve both routes as it serves the first.
28. **The signing file gains a second version.**
    - `opamp-fleet-signing-v2` is `opamp-fleet-signing-v1` with `signature_ml_dsa` beside
      `signature` in each entry.
    - `package sign --key <file> --ml-dsa-key <file> --signing-info <file>` fills both and writes
      v2. Without `--ml-dsa-key` it reads and writes v1 as before.
    - `package floor` signs a floor with both keys when given both.
    - The Packages tab imports v1 and v2 and shows both states.
29. **The build decides whether the ML-DSA package check is in it.**
    - `fleet-agent`, `fleet-server`, `fleet-server-ha` and `fleet-tools` have a Cargo feature
      `post-quantum`, off by default, which turns on the same feature of `hivevm-pki` and
      `hivevm-tls` ([SEC-post-quantum-hybrid §3](SEC-post-quantum-hybrid.md)). Only with it does
      `ml-dsa` enter the dependency graph; a default build is classical and carries no ML-DSA code.
    - A Client built without it must refuse `verification_key_ml_dsa` at the start, naming the
      feature. It never reports the attribute and fetches `GET /v1/package-floors` alone.
    - A Server built without it must refuse `verification_key_ml_dsa` at the start, naming the
      feature. It still stores, offers and serves ML-DSA-65 signatures as bytes, since that takes
      no ML-DSA code, so a host with both keys keeps working behind it; each such signature
      reports `unchecked`.
    - The feature also brings the ML-DSA certificates of clauses 30 to 50. A Gateway that relays
      bytes needs no feature. A Gateway with an ML-DSA pair needs it
      ([SEC-post-quantum-hybrid §36](SEC-post-quantum-hybrid.md)).
    - `opamp-fleetctl` built without it must refuse every ML-DSA option, naming the feature.
    - With the feature, clauses 16 to 28 hold as written: the build makes ML-DSA possible, and the
      host's key decides whether it is required.
    - The published release artifacts must be built with the feature. The checks test as
      [SEC-post-quantum-hybrid §6](SEC-post-quantum-hybrid.md) says: one test build with the
      feature, each refusal of a default build tested by passing the capability as absent.

### The Agent plane's ML-DSA chains: the algorithm

30. **ML-DSA-65 alone.**
    - Every ML-DSA key this project makes must be ML-DSA-65 of FIPS 204. That covers the CAs, the
      server and host certificates, and the CertificateVerify of a handshake.
    - Every verifier must take ML-DSA-65 alone. A certificate, a request, a proof or a
      CertificateVerify with ML-DSA-44 or ML-DSA-87 must be refused.
    - ML-DSA is the pure variant with an empty context. A signature is hedged with randomness from
      `ring`'s system random source.
    - A certificate and a request must name the algorithm by the identifier of RFC 9881, with
      absent parameters.
    - A TLS 1.3 handshake must name it by the codepoint `0x0905` of the IETF draft for ML-DSA in
      TLS.
31. **A chain is pure.**
    - An ML-DSA CA certifies ML-DSA-65 keys alone. A classical CA certifies classical keys alone.
    - No CA may certify another CA. No certificate may carry a composite or a second signature.
    - The authentication of a connection over an ML-DSA chain rests on ML-DSA alone. Its
      confidentiality rests on the hybrid key exchange of clauses 7 to 15.
32. **The code is `ml-dsa`, `x509-cert` and rustls' public traits, on `ring`.**
    - `hivevm_tls::provider()` must add a `SignatureVerificationAlgorithm` for ML-DSA-65 to the
      algorithms of `ring`, mapped to `0x0905`.
    - Its `KeyProvider` must load an ML-DSA-65 PKCS#8 key that holds the `seed` form into a
      signing key. Every other key goes to `ring`'s key provider.
    - The key provider loads two more PKCS#8 forms on purpose, each from its seed:
      - the v2 form of RFC 5958, whose `[1]` public key it ignores;
      - the v1 form with `[0]` attributes.
    - So every configuration built from `provider()` verifies and signs ML-DSA-65. That includes
      every reqwest client of a process that installed it.
    - The `post-quantum` feature of `hivevm-pki` adds `ml-dsa` and `x509-cert`. That of
      `hivevm-tls` turns on `hivevm-pki`'s, and so links `ml-dsa`. No other crate may carry ML-DSA
      code ([SEC-post-quantum-hybrid §1](SEC-post-quantum-hybrid.md) and
      [SEC-post-quantum-hybrid §2](SEC-post-quantum-hybrid.md)). `hivevm-opamp-connect` takes
      `x509-cert` and `ml-dsa` for its tests alone.
    - `x509-cert` must build every ML-DSA certificate and read every ML-DSA CSR. `rcgen` keeps the
      classical ones.
    - An ML-DSA private key, its seed and its PEM must be held in buffers wiped on drop
      ([SEC-client-secrets-kept-close](SEC-client-secrets-kept-close.md)).
    - Only a build with `post-quantum` carries this code. A default build carries no ML-DSA code
      and verifies and signs as today. The release artifacts are built with the feature
      ([SEC-post-quantum-hybrid §29](SEC-post-quantum-hybrid.md)).
    - `deny.toml` must keep refusing `aws-lc-rs` and `aws-lc-sys`. No C may enter the build.

### The Agent plane's ML-DSA chains: the CAs and their files

33. **Two ML-DSA CAs stand beside the classical ones, and the bootstrap CA stays classical.**
    - The ML-DSA server CA is `CN=<product> ML-DSA Server CA`. Its key stays offline with the
      operator, as the classical server CA's does.
    - The ML-DSA client CA is `CN=<product> ML-DSA Client CA`. The Server signs host
      certificates with it.
    - The bootstrap CA, the bootstrap certificates, their PKCS#12 files and the bootstrap proof
      stay classical.
    - The ML-DSA CAs, the ML-DSA server certificates and the ML-DSA host certificates live as
      their classical twins do
      ([OPS-operator-program-fleetctl §13](OPS-operator-program-fleetctl.md)).
    - The Server and a Gateway must refuse at startup an ML-DSA CA in `client_ca_file` that shares
      its subject with a classical CA there. The refusal names the file.
    - The revocation list names a certificate by its issuer's name, and an ML-DSA CA must stay its
      own authority. Two classical CAs of one subject stay allowed, as the move to new CA keys
      needs them
      ([SEC-admission-bootstrap-ca-optional §40](SEC-admission-bootstrap-ca-optional.md)).
34. **An ML-DSA CA key is a file.**
    - The key of the ML-DSA client CA is a PKCS#8 PEM file in the `seed` form.
    - No setting may name an ML-DSA key by a label on the `[pkcs11]` token.
    - The classical client CA and the bootstrap CA may stay on the token
      ([SEC-admission-bootstrap-ca-optional §36](SEC-admission-bootstrap-ca-optional.md)).
35. **`server.toml` names the ML-DSA material beside the classical.**
    - `[tls] cert_file_ml_dsa` and `key_file_ml_dsa`, both or neither, are the Agent plane's
      ML-DSA chain and key. The Operator plane must never serve them.
    - `[client_ca] cert_file_ml_dsa` and `key_file_ml_dsa`, both or neither, are the ML-DSA client
      CA. `validity_days` holds for both CAs.
    - `[client_ca]` must name a classical key (`key_file` or `key_label`) always, and the ML-DSA
      pair beside it or not. The pair in place of the classical key waits for the fleet's move to
      ML-DSA, which is deferred; the Server refuses a section without a classical key (human,
      2026-12-10).
    - `[tls] client_ca_file` holds every client CA the handshake trusts, the ML-DSA one included.
    - The Server must refuse at startup, naming the keys:
      - an ML-DSA pair whose key is not ML-DSA-65, or whose certificate the key does not match;
      - `[tls] cert_file_ml_dsa` while `client_ca_file` holds no ML-DSA CA, as a Gateway refuses
        its pair (clause 36);
      - `[tls] cert_file_ml_dsa` while `[client_ca]` is set without its ML-DSA pair. A Server
        that serves the ML-DSA chain also signs ML-DSA requests. A Gateway signs nothing, so it
        has no such refusal;
      - while `[client_ca]` names its ML-DSA pair, a CA it signs with that `client_ca_file` does
        not hold. A configuration without an ML-DSA pair starts as today;
      - any `_ml_dsa` key in a build without the feature, naming the feature.
36. **`supervisor.toml` names a Gateway's ML-DSA pair, and nothing new for a Client.**
    - `[gateway.tls] cert_file_ml_dsa` and `key_file_ml_dsa`, both or neither, are the Gateway's
      downstream ML-DSA chain and key.
    - The Gateway must refuse at startup, naming the keys:
      - an ML-DSA pair whose key is not ML-DSA-65, or whose certificate the key does not match;
      - the pair while its `client_ca_file` holds no ML-DSA CA;
      - the pair in a build without the feature.
    - A Client's `[tls] ca_file` may hold the ML-DSA server CA beside the classical one. No other
      key changes.
37. **Revocation is unchanged.**
    - The authority `client` covers every CA of `client_ca_file`, the ML-DSA one included
      ([SEC-admission-bootstrap-ca-optional §27](SEC-admission-bootstrap-ca-optional.md)).
    - The Gateways' list names each certificate by the hash of its issuer's name and its serial,
      whichever kind it is.

### The Agent plane's ML-DSA chains: the handshake

38. **A listener chooses its chain by the `certificate_authorities` extension.**
    - A listener with an ML-DSA pair is the Server's Agent plane or a Gateway's downstream
      endpoint.
    - It must present the ML-DSA chain to a peer whose ClientHello names the CA that issued that
      chain in `certificate_authorities` and offers `0x0905`.
    - It must present the classical chain to every other peer.
    - The offered signature schemes alone must never choose the ML-DSA chain. A foreign stack that
      offers ML-DSA without holding this fleet's anchor therefore still gets a chain it can
      verify.
39. **A listener verifies both kinds of client certificate.**
    - Its roots are every CA of `client_ca_file`, and the bootstrap CA where one is set.
    - Its CertificateRequest offers `0x0905` beside the classical schemes, and names its roots.
    - A connection is a member's when a CA of `client_ca_file` issued its certificate directly,
      as [SEC-admission-bootstrap-ca-optional §6](SEC-admission-bootstrap-ca-optional.md) and
      [SEC-admission-bootstrap-ca-optional §17](SEC-admission-bootstrap-ca-optional.md) decide.
      The check verifies ML-DSA-65 signatures as it verifies classical ones.
40. **A Client with an ML-DSA anchor accepts only an ML-DSA chain from its Server.**
    - The rule covers these connections a Client or a Gateway verifies against `[tls] ca_file`:
      - OpAMP on both transports, to the endpoint in force and to every candidate endpoint of a
        connection-settings offer;
      - a package download or a fetch of the floors from the Server's origin, the scheme, host and
        port of the endpoint in force
        ([SEC-admission-bootstrap-ca-optional §18](SEC-admission-bootstrap-ca-optional.md));
      - a Gateway's fetches from the Server for its package cache, of the revocation list and of
        the floors.
    - On such a connection, a Client whose `[tls] ca_file` holds an ML-DSA CA must do three
      things:
      - name that file's ML-DSA CAs in `certificate_authorities`;
      - offer `0x0905` alone;
      - accept only a chain that ends at an ML-DSA anchor and is signed with ML-DSA-65
        throughout.
    - Two connections verified against the same file are exempt and offer and accept what they do
      today:
      - the Client's own telemetry, which only sends outward;
      - a package download from another origin, a third-party mirror. The package's own hybrid
        signatures protect what it fetches (clauses 16 to 29).
    - A Client without an ML-DSA anchor offers and accepts what it does today.
    - A connection verified against another CA, or against the built-in roots, offers and accepts
      what it does today.
    - A Client with an ML-DSA anchor therefore cannot reach a Server or Gateway that serves the
      classical chain alone. The Server takes its ML-DSA pair first, then each Gateway, then the
      hosts take the anchor.
    - A Client built without the feature offers and accepts the classical chain alone, whatever
      its file holds.
41. **A Client presents the one identity it holds.**
    - The issued pair stays one certificate and one key in the state directory
      ([SEC-admission-bootstrap-ca-optional §7](SEC-admission-bootstrap-ca-optional.md)). It is
      classical or ML-DSA-65, and the Client presents it to a listener of either kind.
    - A Client that holds an ML-DSA pair it cannot load must refuse to start. The message names
      the pair and, in a build without the feature, the feature.
    - A self-update to a build that cannot load the pair so fails its start, and its probation
      rolls it back ([CLT-self-update-one-lifecycle](CLT-self-update-one-lifecycle.md)).

### The Agent plane's ML-DSA chains: moving a host

42. **A Client moves at its next ordinary renewal once its trust file holds an ML-DSA anchor.**
    - A Client built with the feature must make an ML-DSA-65 key for its next request when an
      ML-DSA CA is in its trust.
    - That trust is the one it loaded for the connection the request travels on. The same trust
      decides clause 40 on that connection.
    - That covers its first request at enrolment and every renewal. Without such a CA it makes a
      classical key, as today.
    - An installed host takes the anchor in the copy of `server-ca.pem` its install wrote beside
      its configuration. An edit of that copy, or `service config`, followed by a restart, moves
      it.
    - It must not renew early for this. It asks at two thirds of the life
      ([SEC-admission-bootstrap-ca-optional §10](SEC-admission-bootstrap-ca-optional.md)).
    - The key in force signs the renewal proof, classical or ML-DSA-65
      ([CLT-modes-and-gateway-bounds §18](CLT-modes-and-gateway-bounds.md)).
    - The Client must prove the new certificate by connecting with it before it replaces the old
      one. On failure the old one stays in force, and the Client reports the offer `FAILED`.
    - Its log and the fingerprint the pending queue lists name the key as they do today. The
      fingerprint is the SHA-256 of the public key.
43. **The Server signs by key kind, and a Host moves at once only once, from an approved
    enrolment.**
    - The Gateway exception of [CLT-modes-and-gateway-bounds §18](CLT-modes-and-gateway-bounds.md)
      comes first. Through a Gateway, a request without a renewal or bootstrap proof is answered
      `BadRequest`.
    - The Server must sign a request for an ML-DSA-65 key with the ML-DSA client CA. It must sign
      a request for a classical key with the classical client CA.
    - It must answer `BadRequest` to a request whose kind has no CA configured, naming the missing
      CA, and sign nothing. It must answer `BadRequest` to a request for any other ML-DSA key.
    - It must verify the self-signature of an ML-DSA request with ML-DSA-65.
    - It must verify a renewal proof with the key of the proof's certificate, ML-DSA-65 included.
      A renewal proof's certificate may come from any CA of `client_ca_file`, of either kind.
    - A bootstrap proof stays classical, as its certificate is (clause 33).
    - The certificate an ML-DSA request renews is the proof's, or the connection's for a request
      without a proof. The Server looks it up in its register of signed certificates by issuer,
      serial and the SHA-256 of its public key
      ([SRV-state-stores-contract-pair §9](SRV-state-stores-contract-pair.md)).
    - Every renewal follows three rules, classical ones included and in every build:
      - a renewal whose renewed certificate's issuer and serial the register holds with another
        key fingerprint must be refused with `BadRequest`, and nothing signed;
      - a renewal of a certificate the register holds must take its Host and subject values from
        that register entry, never from the certificate;
      - a renewal of a certificate the register does not hold must take the Host derived from its
        issuer and serial, never the Host its SAN names. A minted certificate that names a real
        Host therefore neither lands under it nor counts toward its bound of three valid
        certificates
        ([SEC-enrolment-bootstrap-or-token §17](SEC-enrolment-bootstrap-or-token.md)).
    - An ML-DSA request that renews an ML-DSA certificate is a renewal. The Server signs it at
      once when the register holds that certificate. Otherwise it must answer `BadRequest` and
      sign nothing.
    - A **move** is an ML-DSA request that renews a classical certificate. The Server signs a move
      at once when all of these hold:
      - the register holds the renewed certificate;
      - its chain of predecessors in the register goes back to an enrolment an operator approved,
        the root of the chain of
        [SRV-state-stores-contract-pair §9](SRV-state-stores-contract-pair.md);
      - the register holds no ML-DSA certificate of that Host, and no move of it waits;
      - every other rule of signing holds.
    - Every other move waits in the pending queue for an operator. Until the fleet's move to
      ML-DSA, which the human deferred on 2026-12-06, the Server must answer such a move
      `BadRequest` instead, and no queue holds it. These are:
      - a move from a certificate the register does not hold;
      - a move from a chain rooted in a certificate the Server did not sign, such as one an
        operator provisioned. Its first move waits once for an approval;
      - every further move of a Host that has moved, or whose move waits.
    - A pending move is filed under a Host:
      - a further move of a Host whose chain is rooted in an approved enrolment, under that Host;
      - any other move, under the Host derived from the issuer and serial of its chain's root
        ([SEC-enrolment-bootstrap-or-token §17](SEC-enrolment-bootstrap-or-token.md)),
        never under the Host a certificate names. For a certificate the register does not hold,
        the root is that certificate.
    - Such a move does not count toward the check of a Host whose chain is rooted in an approved
      enrolment. So a holder of the classical client CA's key can neither block nor replace that
      Host's move.
    - A Host holds one entry, and a newer move of it replaces the older one. An approval or a
      rejection of a replaced entry must be answered `404`.
    - It waits whether or not an enrolment window is open, and counts toward the queue's overall
      bound.
    - It expires when the certificate it renews ends, is revoked, or no longer chains to a CA of
      `client_ca_file`. It also expires when a newer move replaces it.
    - An approval must check again that the renewed certificate is valid, not revoked, and issued
      by a CA of `client_ca_file`. It then signs with the ML-DSA client CA and carries the host and
      subject values a renewal carries.
    - `GET /api/v1/enrolments` and the Enrolments tab must list a pending move with these fields:
      - the `kind` `move`, where an enrolment's entry carries the `kind` `enrolment`;
      - `renews_serial` and `renews_fingerprint`, the serial and the SHA-256 of the renewed
        certificate, and `renews_not_after_ms`, its end;
      - the Host, and the subject values the approval carries;
      - the request's own key fingerprint, as for an enrolment.
    - A move carries no `bootstrap_serial` and no `bootstrap_fingerprint`.
    - The audit names an approval `enrolment.approved` and a rejection `enrolment.rejected`, each
      with its `kind`.
    - The Server must answer a rejected move `BadRequest` on that request. It must not close the
      member's connection, and the member keeps its certificate.
    - A Client re-sends the same request and keeps its pending key while its move waits. After a
      rejection it drops the pending key and makes a new one no sooner than its next renewal
      check.
    - Every other rule of signing stands. That covers the claims, the carried subject values, the
      leaf's shape, the random serial, the host's SAN and the audit
      ([SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md),
      [SEC-enrolment-bootstrap-or-token §17](SEC-enrolment-bootstrap-or-token.md)).
44. **A Gateway moves on both legs.**
    - Upstream it is a Client (clauses 40 to 42).
    - Downstream it chooses its chain and verifies its peers as clauses 38 and 39 decide. It tells
      a member from an enrolling peer over ML-DSA CAs as over classical ones.
    - It refuses what the Server revoked, as today.

### The Agent plane's ML-DSA chains: the operator program

45. **`pki init --ml-dsa` makes the ML-DSA certificates too.**
    - The flag makes the ML-DSA package key (clause 20). It also makes the ML-DSA server CA, the
      ML-DSA client CA and the ML-DSA server certificate.
    - An ML-DSA file is named as its classical twin with `-ml-dsa` before the extension, such as
      `client-ca-ml-dsa.pem` and `client-ca-ml-dsa-key.pem`.
    - `server-ca.pem` holds both server CAs, the classical one first. `client-cas.pem` in
      `--server-dir` holds both client CAs and is the fragment's `client_ca_file`.
    - The fragments name the `_ml_dsa` keys of clauses 35 and 36.
    - With `--ca-keys-on-token`, `init` makes no client CA. `pki token-init --ml-dsa` then makes
      the classical client CA on the token and the ML-DSA client CA as files in `--out`. It also
      writes `client-cas.pem` there, and its fragment names the files.
    - Without the flag, `init` and `token-init` make what they make today.
46. **`pki server-cert --ml-dsa` signs an ML-DSA server certificate** with the ML-DSA server CA,
    for the Server or for a Gateway, as
    [OPS-operator-program-fleetctl §11](OPS-operator-program-fleetctl.md) decides for the
    classical one.
47. **`pki add-ml-dsa` adds the ML-DSA set to an existing fleet.**
    - It makes the ML-DSA server CA in the offline directory, and the ML-DSA client CA and the
      ML-DSA server certificate for the Server host.
    - It writes `server-cas.pem` and `client-cas.pem`, each with the existing CAs and the new one,
      and the fragments that name them.
    - It must overwrite nothing
      ([OPS-operator-program-fleetctl §15](OPS-operator-program-fleetctl.md)).
    - A host takes `server-cas.pem` as its `server-ca.pem`, by an edit or a reinstall
      (clause 42).
48. **The operator retires the classical client CA, and nothing retires it automatically.**
    - This clause waits for the fleet's move to ML-DSA, which the human deferred on 2026-12-06.
      Until then `server pki status` prints no summary of the move, `retire-classical-client-ca`
      is not built, and `[client_ca]` keeps its classical key (clause 35).
    - `server pki status` opens the configured store read-only and reads the register of signed
      certificates.
    - For each client CA it prints the number of valid host certificates it issued.
    - For each classical client CA it also names each Host that still holds a valid certificate of
      it, with the Agents that Host speaks for.
    - It tells the Hosts whose newest valid certificate is ML-DSA from those whose newest is
      classical.
    - It names each pending move with the end of the certificate it renews, and marks every
      further move of a Host that has moved.
    - A further move means the Host's key, or the classical certificate it renews, may be in
      another's hands. The operator then revokes the ML-DSA certificate of the earlier move and
      approves the move whose key fingerprint the real host logged (clause 42).
    - It says that a certificate the Server did not sign, such as one an operator provisioned, is
      not in the register and not counted.
    - A Host still on a classical certificate, and a pending move, change no exit code. They are
      states of the move, not endings.
    - When the store cannot be read, it still prints the certificates' ends and warns naming the
      store. It then exits `1` at least, as an ending certificate does
      ([OPS-operator-program-fleetctl §22](OPS-operator-program-fleetctl.md)).
    - `opamp-fleetctl pki retire-classical-client-ca` writes a client CA file without the
      classical client CAs, and a fragment of `[client_ca]` without the classical key. It must
      overwrite nothing.
    - The operator names that file in the Server's `[tls] client_ca_file` and in every Gateway's
      `[gateway.tls] client_ca_file`, and removes the classical key from `[client_ca]`.
    - From then on a classical client certificate fails the handshake, and a classical request
      is answered `BadRequest` (clause 43).
    - A foreign agent without an ML-DSA certificate then loses access. A foreign agent keeps it
      only when it moved before, by an ML-DSA-65 request the Server signed. Whether a Go agent
      can make one was not checked.
    - Putting the classical CA back reverses the retirement.

### The Agent plane's ML-DSA chains: what stays open, and the cost

49. **The classical CAs and the Operator plane stay doors.**
    - Until the operator retires the classical client CA, an adversary with a quantum computer
      can recover its key and mint member certificates. Admission is membership alone, so such a
      certificate opens the fleet.
    - A certificate so minted cannot move to ML-DSA unseen:
      - one with a serial the register does not hold roots a chain of its own, even after a
        classical renewal the Server signs at once. Its move waits for an operator under a Host of
        its own (clause 43);
      - one with an issuer and serial the register holds is a twin under the adversary's key. It
        is refused at its first renewal, so no chain inherits the real certificate's root.
    - A twin renewed before the release that brought the register's key check, if any, stays in
      the register as it was entered. Its chain keeps the root it inherited. Nothing in this
      record finds it.
    - The retirement shuts every minted certificate out of the handshake.
    - Such an adversary can also recover a Host's classical key from its certificate. With it, the
      adversary can renew that certificate and move first, before the real host. The real host's
      own move is then a further move of its Host, which waits for an operator and shows in
      `server pki status`.
    - The retirement closes the classical client CA alone. The Operator plane stays classical, so
      such an adversary can stand in for it and take an operator's credential. With it, the
      adversary can still admit itself after the retirement:
      - by issuing a bootstrap certificate and approving its own enrolment;
      - or by approving its own pending move.
    - The classical server CA has no retirement here, because foreign agents verify it. A Client
      without the ML-DSA anchor, and every foreign agent, can be shown a forged classical server
      chain.
    - A forged bootstrap certificate reaches only the pending queue, which waits for an operator
      ([SEC-enrolment-bootstrap-or-token §14](SEC-enrolment-bootstrap-or-token.md)).
    - Each minted member certificate roots a Host of its own. Minted certificates can therefore
      fill the queue's overall bound of 1024 with moves. Forged bootstrap certificates can too.
      They neither block nor replace the move of a Host rooted in an approved enrolment.
    - An adversary's earlier move of a Host can leave the real host's move waiting. The real host
      is then cut off once its classical certificate ends, unless an operator approves first.
      `server pki status` shows each waiting move with that end.
    - The register never holds a provisioned certificate, so a twin of one is not refused. The
      twin renews under the same derived Host, and its move files under that Host. It can keep
      replacing the provisioned host's waiting move until the provisioned certificate ends. The
      operator sees both entries in turn, and `server pki status` names the Host.
    - A provisioned host whose move waits past the end of its certificate is cut off until an
      operator approves the move or provisions it again. `server pki status` shows the waiting
      move.
50. **The handshake grows, and no bound changes.**
    - An ML-DSA-65 certificate is about 5.5 KB, and a CertificateVerify 3 309 bytes.
    - A mutual handshake over ML-DSA chains carries about 17 KB more than a classical one.
    - It costs an ML-DSA signature and two verifications on each side.
    - A renewal request carries its predecessor's certificate and an ML-DSA-65 signature in its
      proof, about 24 KB as PEM.
    - No bound of
      [SEC-tls13-transports-bounded](SEC-tls13-transports-bounded.md) and no bound
      of the pending queue changes.

**Out of scope:**

- whether ML-DSA-65 or ML-KEM enters a default build, which waits on an independent audit;
- what CI runs beyond `scripts/check-rust.sh`, and the platforms of
  `scripts/check-client-platform.sh`;
- where the products' tests take their ML-DSA-65 keys from, through `hivevm-pki` or a development
  dependency of their own;
- ML-KEM-1024 and the pure ML-KEM groups, and a hybrid on P-256 or P-384;
- the curves of certificates and their signatures, so an ECDSA P-384 certificate verifies as before;
- a setting that requires the hybrid key exchange or refuses a classical peer;
- a fleet-wide rule that refuses an Agent without the package signature attribute, or a Server
  that stops sending Ed25519 alone;
- rotating or revoking either package signing key, and replacing Ed25519 rather than standing
  beside it;
- composite certificates;
- the Operator plane and browsers;
- ML-DSA bootstrap certificates, and ML-DSA keys on a PKCS#11 token;
- retiring the classical server CA;
- a Server-side rule that refuses a classical certificate to a Host that held an ML-DSA one;
- a fleet-wide rule that requires ML-DSA;
- delivering a trust anchor through the Server;
- ML-DSA-44 and ML-DSA-87.

## Latitude

None.

## Alternatives considered

- **`aws-lc-rs` as the provider, for the key exchange and for ML-DSA.** rustls and webpki ship
  X25519MLKEM768 and ML-DSA with it, from audited and FIPS-validated code, and one provider would
  carry every step. It brings AWS-LC's C, assembly and cmake into every build, which
  [SEC-tls13-transports-bounded](SEC-tls13-transports-bounded.md) keeps out. The
  human declined it on 2026-12-04 and again on 2026-12-05.
- **RustCrypto's `ml-kem` 0.3.** Pure Rust and maintained beside the `ml-dsa` this project already
  uses. It is neither audited nor formally verified. The human chose the crate with proofs.
- **A third-party rustls provider: `rustls-pq-rustcrypto`, `rustls-pure` or
  `rustls-provider-libcrux-pq`.** Each replaces the whole provider, the suites and the signatures
  included, with a small project's code. Here `ring` keeps everything but one group and ML-DSA.
  The human rejected them.
- **Waiting until rustls offers the hybrid and ML-DSA on `ring` or on a pure-Rust provider.** No
  code of this project's own, and nothing changes in the build. Every connection recorded until
  then stays open to a later quantum computer, and every certificate until then stays forgeable.
  The human rejected waiting.
- **The post-quantum code in every build, or always compiled in and switched off by default.** One
  build and one test run, nothing to choose at compile time, the simplest form. Every default
  binary would then carry the unaudited ML-KEM and ML-DSA code, whether its operator uses it or
  not. The human chose the feature on 2026-12-05.
- **The hybrid group alone, or a setting that requires it.** A quantum computer would then gain
  nothing from a downgrade. Every classical peer would fail: an older Client, a browser without the
  group, a store or a mirror. The human kept the hybrid optional.
- **The server takes the first group in the client's order**, as clause 11 said until 2026-12-16.
  Our list could keep P-384 at no cost to a peer that preferred X25519, but a peer that listed P-384
  first made the server compute it. rustls 0.23.49 ended that order.
- **Accept the rank of rustls.** Every group stays, nobody is refused, and no code changes. A client
  without the hybrid then costs the server six times the time and a retry, and gains nothing this
  project asks for.
- **P-384 only for a client that offers nothing else.** The listener would read the client's groups
  first and choose between two configurations. It refuses nobody and costs no other client
  anything. It adds a choice to every listener for a client nobody knows of. On 2026-12-16 the human
  knew of no client of the Agent plane or the Operator plane that may offer P-384 alone, and planned
  none.
- **Drop P-384 from the client too.** One list would serve both ends. A client would then no longer
  reach a server that takes P-384 alone, such as an operator's store or mirror, and would gain
  nothing: the server chooses.
- **Stay on rustls 0.23.48.** Nothing changes. The fixes of later releases then stay out, any
  security fix among them.
- **A fork of rustls with the old order.** The project would maintain a TLS library.
- **Ask rustls for a setting.** It would allow the old order without a fork. Whether and when it
  comes is open, and this decision does not stand in its way.
- **Superseding the records whose clauses this decision shapes**, such as
  SEC-tls13-transports-bounded. Each successor would restate dozens of clauses to change a
  few, and their clauses still hold for everything but the post-quantum parts. The human chose to
  narrow them and to consolidate at a normalization.
- **An ignore of RUSTSEC-2026-0173 in `deny.toml`.** It keeps the gate on every target. The
  advisory stands for a crate no build compiles. When it was weighed, an ignore that
  matches nothing failed the second run too, the one on `fuzz/Cargo.lock`, which carries no
  `libcrux`; `scripts/check-deny.sh` allows one there since. The human chose the targets.
- **`fips204` (integritychain) for ML-DSA.** Also pure Rust and written against the final FIPS
  204, and also unaudited, with fewer users. RustCrypto's crate shares its maintainers and review
  with the hashes this project already uses. The human chose `ml-dsa`.
- **ML-DSA-87, for the package signatures or for the CAs.** Category 5, the level CNSA 2.0 asks
  for, at 4 627 bytes a signature and about 1.3 KB more in every certificate. Nothing in the
  specification asks for category 5. The human chose ML-DSA-65, the general-purpose level,
  everywhere.
- **SLH-DSA (FIPS 205) for the package signatures.** Rests on hash functions alone, the most
  conservative assumption, and an operator signs rarely enough to bear its slow signing. Its
  signature is 7 856 bytes at the smallest, and RustCrypto's `slh-dsa` is no more audited than
  `ml-dsa`. The human chose ML-DSA.
- **ML-DSA alone, in place of Ed25519.** Its security would be that of a young, unaudited crate
  with a verification CVE in its first year. With both required, a defect in either leaves the
  other standing.
- **Either package signature suffices.** The fleet would be as strong as the weaker algorithm: a
  quantum computer forges Ed25519 and the ML-DSA signature then adds nothing.
- **A build with the feature requires both package signatures always.** The build alone would
  decide, with no key to forget. The release artifacts could then not serve classical hosts, and
  every operator would need two builds. The human kept the key as the switch.
- **The feature on by default, or two release variants.** On by default makes the classical build
  the one that needs a flag; two variants double the artifacts, the installers and the winget
  entries. The human chose off by default and releases built with it.
- **A bridge release.** One release accepts both signature forms, the next requires both, and the
  Server sends both to everyone. Simpler on the Server. Every Client older than the bridge refuses
  each offer, its own update included, and has to be reinstalled by hand. The human chose the
  opt-in.
- **An ML-DSA package key endorsed by the Ed25519 key and pinned by the Client.** No host would
  have to be touched. It adds a mechanism and state that delivers trust through the Server, which
  [CLT-supervisor-set-and-log-level](CLT-supervisor-set-and-log-level.md) keeps host-local,
  and a host that pins only after a quantum computer exists can be fooled. The human chose the
  host-local key.
- **Hosts marked by the operator on the Server.** No new attribute. A wrongly marked host is
  offered packages it refuses, or stays on Ed25519 unnoticed. The Client knows its own key; the
  human chose the attribute.
- **One more field in `GET /v1/package-floors`.** One route instead of two. Every installed Client
  reads the body with `deny_unknown_fields` and would then refuse every package offer.
- **A composite package signature after the IETF LAMPS draft.** Its encoding and domain separation
  are made for X.509 and are still a draft. Here both algorithms sign a statement whose prefix
  already separates the domains, and a stripped ML-DSA half leaves an Ed25519 signature that an
  Ed25519-only Client would have accepted anyway.
- **Composite certificates (RFC 10073), an ML-DSA and a classical signature in one.** A defect in
  either algorithm would leave the other standing. TLS has no codepoints for a composite yet, and
  neither rustls nor webpki reads one. The human chose pure chains now and composite as a
  follow-up.
- **Cross-signing the ML-DSA CA with the classical one.** One anchor would serve both kinds of
  peer. The chain would end in a classical signature, so a quantum computer could still forge it.
  Not pure.
- **One client CA, moved to ML-DSA by the rotation of
  [SEC-admission-bootstrap-ca-optional §40](SEC-admission-bootstrap-ca-optional.md).** It would
  sign classical leaves of foreign agents too, and the classical client CA would go at once. A
  foreign agent's chain would no longer be classical, and a Server or Gateway built without the
  feature would admit nobody. The human chose a second CA.
- **Switch by the hop's CertificateRequest.** A Client would make an ML-DSA key once the hop it
  reaches names an ML-DSA client CA. One Server edit would move the fleet, with no host touched.
  The move would then rest on what the hop says, not on the host's own file. The human chose the
  anchor in the host's file.
- **Switch by a `supervisor.toml` key per host.** Explicit, and independent of the server CA. A
  second setting would have to agree with the anchor, or the Client would ask for a certificate
  it cannot reach the Server with. The human chose the anchor.
- **The anchor rule on every connection the trust file verifies.** One rule, no exemption. Every
  package mirror would need an ML-DSA chain before any host moves, and the Client's own telemetry
  would depend on a collector's certificate. The human exempted telemetry, which only sends, and
  mirrors, whose packages carry their own hybrid signatures.
- **Moves counted per renewed certificate.** One certificate, one automatic move. A minted
  certificate renewed once at once would then be registered, and its move would follow unseen.
  An adversary with a Host's recovered key would renew it once and move, and the real host's
  move from the original certificate would be signed beside it unseen. The human chose to count
  moves per Host and to root the chain in an approved enrolment.
- **A predecessor matched by issuer and serial alone.** A certificate minted with a recovered
  classical CA key can reuse a registered serial. The register's key fingerprint tells them
  apart.
- **Choose the chain by the offered signature schemes.** No extension needed. A foreign stack
  that offers ML-DSA by default without holding the fleet's anchor would be shown a chain it
  cannot verify.
- **A second Agent-plane listener that serves the ML-DSA chain alone.** No certificate choice in
  the handshake. It doubles the listener settings, the firewall rules and the endpoints the hosts
  are pointed at.
- **ML-DSA-44 and ML-DSA-87 in the verifiers.** A peer of another parameter set would connect.
  No peer of this fleet makes one, and each set is code to keep and to fuzz. The human chose
  ML-DSA-65 alone.
- **A move to ML-DSA from any certificate a CA of `client_ca_file` issued.** No queue, no
  operator. A certificate minted with a recovered classical key could move before the retirement
  and outlive it. The human chose a chain in the register rooted in an approved enrolment.
- **A Server-side pin: a Host that held an ML-DSA certificate gets no classical one again.** It
  does not stop an adversary who holds the classical client CA's key: that adversary mints a
  certificate for a new host. The human left it as a follow-up.
- **ML-DSA CA keys on the token, or waiting for a token that holds them.** A file is weaker than
  a token. Waiting would hold back the whole step for one key. The human chose files.
- **ML-DSA bootstrap certificates.** The PKCS#12 path and the install would have to carry ML-DSA
  keys. A bootstrap certificate opens nothing without an operator's approval and lives at most
  90 days. The human kept it classical.
- **Shorter lifetimes for the ML-DSA certificates.** The risk of a young crate lies in its code,
  which an update fixes, not in the age of a key. The human kept the lifetimes.
- **`rcgen` for ML-DSA.** It signs ML-DSA only with `aws-lc-rs`, and it cannot read an ML-DSA
  CSR.
- **Every certificate through `x509-cert`, `rcgen` dropped.** One issuance path. It rewrites the
  classical path, which works and is tested, in the same change. Left for later.
- **An automatic retirement once no Host holds a classical certificate.** No step to forget. A
  foreign agent that has not connected for a while would lose access without an operator's
  decision. The human kept it an operator's step.
- **A second build with end-to-end targets that require the feature.** Product tests run on the
  default build, and the tests that need ML-DSA-65 become targets with
  `required-features = ["post-quantum"]`. The human rejected it on 2026-12-10. Every dependent of
  `hivevm-tls` is built a second time, and the disk and the time of that build remain.
- **A default binary that recognises ML-DSA CAs and CSRs by OID** and refuses them with a clearer
  message. Recognition needs no ML-DSA code. The human rejected it on 2026-12-10: it changes what
  a default build does.
- **`x509-cert` as a normal dependency of `hivevm-pki`.** It carries no ML-DSA, and the subject
  and SAN types could stay those of `x509-cert`. The human rejected it on 2026-12-10: it adds a
  dependency to every default build, and clause 32 would change.
- **One new crate for all post-quantum code.** It splits the provider of `hivevm-tls` and the key
  code of `hivevm-pki` across a third crate, and adds an eleventh crate. `hivevm-tls` and
  `hivevm-pki` already hold that code.
- **No feature on the binaries.** The release would name the features of `hivevm-tls` and
  `hivevm-pki` on its command lines. The refusal texts name the program's feature
  `post-quantum`, which an operator builds with, and the release commands and their test would
  change for no gain. Not tried with Cargo here.
- **A `cargo check` of the binaries without the feature.** The human chose it on 2026-12-10, so
  that something would compile the default binaries in the local gate, and dropped it on
  2026-12-12: the plain build of the workspace already compiles them without development
  dependencies, so the check compiled the same code a second time. The check unified the
  features of the programs alone, the plain build those of the whole selection; neither
  turns on `post-quantum`.
- **Keep the check and drop the plain build.** The plain build compiles every affected crate, not
  only the programs, and its absence would leave the default code of the other crates to the
  tests, which carry the feature.
- **The `post-quantum` pass or the feature matrix in CI only.** The human discarded it on
  2026-12-09. The local gate stays full.
- **No decision on where the code lives.** The 209 places of `cfg(feature = "post-quantum")` and
  the second pass stay, and so does the disk the second pass fills.

## Sources / Prior art

- FIPS 203, [Module-Lattice-Based Key-Encapsulation Mechanism
  Standard](https://csrc.nist.gov/pubs/fips/203/final) (NIST, August 2024): ML-KEM-768 and its
  input checks.
- FIPS 204,
  [Module-Lattice-Based Digital Signature Standard](https://csrc.nist.gov/pubs/fips/204/final)
  (NIST, August 2024): the parameter sets, the sizes, the hedged and deterministic variants, the
  pure variant and the context string.
- [RFC 10024](https://www.rfc-editor.org/rfc/rfc10024.html), *Post-Quantum Traditional (PQ/T)
  Hybrid Key Agreement Mechanisms for TLS 1.3* (August 2026): the codepoint `0x11EC`, the order and
  the lengths of both shares and of the secret, the encapsulation key check of section 7.2 of
  FIPS 203, and the alerts.
- RFC 9881, *Algorithm Identifiers for ML-DSA in the Internet X.509 PKI*: the identifiers and
  the private key forms. Named by an earlier agent session. Its content was read through
  `rustls-pki-types` 1.15.1 and `ml-dsa` 0.1.2, not in the RFC.
- IETF draft *ML-DSA in TLS 1.3* (`draft-ietf-tls-mldsa`): the codepoint `0x0905`, as rustls
  0.23.46 names it and cites the draft in `enums.rs`.
- [RFC 8446, section 4.2.4](https://www.rfc-editor.org/rfc/rfc8446.html#section-4.2.4): the
  `certificate_authorities` extension. Recalled, and its use read in the rustls source.
- RFC 10073, composite ML-DSA: named by an earlier agent session, not reread.
- IETF LAMPS, *Composite ML-DSA for use in X.509 PKI and CMS* (Internet-Draft): the composite
  encoding considered and not taken for package signatures. Recalled, not reread.
- [`libcrux-ml-kem` 0.0.12](https://docs.rs/libcrux-ml-kem/0.0.12), its README and its
  `Cargo.toml`: the API with caller-provided randomness, the features, the verified scope
  (portable and AVX2), constant time as best-effort, the build scripts and
  `LIBCRUX_DISABLE_SIMD128`, and the `cfg(hax)` dependency of `libcrux-intrinsics`. A
  `cargo check` for `aarch64-unknown-linux-gnu` showed the three build scripts emit the NEON
  `cfg` without the setting, and none with it.
- Cryspen, [Verifying Libcrux's ML-KEM](https://cryspen.com/post/ml-kem-verification/) (January
  2024) and [RWC 2025 slides](https://cryspen.com/post/rwc-2025/RWC_2025_Slides.pdf): the hax and
  F\* proofs of panic freedom and functional correctness, and the deployments Cryspen names,
  OpenSSH, NSS and Signal among them. Whether those use the Rust crate or C extracted from it was
  not checked.
- NIST ACVP vectors for FIPS 203,
  [usnistgov/ACVP-Server](https://github.com/usnistgov/ACVP-Server/tree/master/gen-val/json-files):
  `ML-KEM-keyGen-FIPS203` and `ML-KEM-encapDecap-FIPS203`, the independent vectors the tests
  check the group against.
- [`ml-dsa` 0.1.1 on docs.rs](https://docs.rs/crate/ml-dsa/latest): pure Rust, and its README's
  statement that it was never independently audited.
- `ml-dsa` 0.1.2, `pkcs8.rs`: the PKCS#8 `seed` form, and the `SignatureAlgorithmIdentifier`
  impls `x509-cert` uses. Read in the local cargo registry.
- [CVE-2026-24850](https://nvd.nist.gov/vuln/detail/CVE-2026-24850): duplicate hint indices
  accepted in `ml-dsa`'s verification, versions 0.0.4 to 0.1.0-rc.4.
- [`fips204` 0.5.0 on docs.rs](https://docs.rs/crate/fips204/0.5.0): the alternative crate.
- `x509-cert` 0.3.0, `builder.rs`, `request/builder.rs` and `Cargo.toml`: the builder from a
  RustCrypto signer and its `builder` feature. Read in the local cargo registry.
- `rcgen` 0.14.10, `sign_algo.rs` and `csr.rs`: ML-DSA under `aws_lc_rs` alone, and the CSR
  reader's signature check. Read in the local cargo registry.
- [rustls 0.23.46](https://docs.rs/rustls/0.23.46/rustls/crypto/trait.ActiveKeyExchange.html),
  read in its source in the local cargo registry: `SupportedKxGroup`,
  `ActiveKeyExchange::hybrid_component`, the server's choice of a group, which
  then followed the client's order, `enums.rs`, `verify.rs` (`root_hint_subjects`), `client/hs.rs`
  (the extension sent),
  `server/server_conn.rs` (`ClientHello::certificate_authorities` and `signature_schemes`), the
  `KeyProvider` of `crypto/ring/mod.rs`, and the ML-DSA wiring of `crypto/aws_lc_rs/`.
- rustls 0.23.48, `src/crypto/mod.rs`: `CryptoProvider` with public fields `kx_groups`,
  `signature_verification_algorithms` and `key_provider`, read in the vendored source.
- [Release notes of rustls 0.23.49](https://github.com/rustls/rustls/releases/tag/v%2F0.23.49) and
  [rustls #3507](https://github.com/rustls/rustls/pull/3507): the server's preference, and the
  client's key shares.
- rustls 0.23.49, read in its source: `NamedGroup::rank` in `src/msgs/enums.rs`, the choice in
  `src/server/hs.rs`, `PostQuantumAndClassical` in `src/client/client_conn.rs`, and the hybrid
  component in `src/client/tls13.rs`.
- Go 1.23.4 and 1.24.0, read in their source: `crypto/tls/defaults.go` for the default groups, and
  `crypto/tls/handshake_client.go` for the key shares.
- The handshake times in the Context: the median of the server's calls over 4 000 full handshakes
  in one process, without a network, a release build without the hybrid, a P-256 certificate and no
  client certificate, rustls 0.23.49 and `ring` 0.17.14 on an Intel Core Ultra 7 265H. The program
  is not kept in the repository.
- rustls issue #3214 on `signature_algorithms_cert`: found by an earlier agent session, not
  reread.
- `rustls-pki-types` 1.15.1, `alg_id.rs`: `ML_DSA_65`. Read in the local cargo registry.
- `rustls-webpki` 0.103.16, `lib.rs`: the ML-DSA verifiers under `aws-lc-rs` alone. Read in the
  local cargo registry.
- reqwest 0.13.5, `async_impl/client.rs` and `tls.rs`: the process provider,
  `with_client_auth_cert`, and `use_preconfigured_tls`. Read in the local cargo registry.
- [aws-lc-rs platform support](https://aws.github.io/aws-lc-rs/platform_support.html) and
  [requirements](https://aws.github.io/aws-lc-rs/requirements/index.html): what the declined
  provider would bring into the build.
- [Go 1.24 release notes](https://go.dev/doc/go1.24), `crypto/tls`: X25519MLKEM768 on by default
  when `Config.CurvePreferences` is nil.
- Go 1.27 and ML-DSA in `crypto/x509` and `crypto/tls`: found by an earlier agent session, not
  reread.
- Google Security Blog, [A new path for Kyber on the
  web](https://security.googleblog.com/2024/09/a-new-path-for-kyber-on-web.html) (September 2024):
  Chrome 131 moves from Kyber to ML-KEM, codepoint `0x11EC`.
- [tldr.fail](https://tldr.fail/): servers that read a ClientHello with one `read()` fail when a
  post-quantum share splits it.
- [RUSTSEC-2026-0173](https://rustsec.org/advisories/RUSTSEC-2026-0173): `proc-macro-error2`
  unmaintained.
- `cargo-deny` 0.20.2 on a scratch crate with this project's `deny.toml`: without `[graph]
  targets` the advisory fails the gate; with the release targets all four checks pass.
- CNSA 2.0 and its ML-DSA-87: recalled, not reread.
- The OpAMP specification at the Baseline: `DownloadableFile.signature` left to the Agent, and
  free-form non-identifying attributes in `AgentDescription`.
- The Cargo Book, *Features*, section *Feature resolver version 2*
  (<https://doc.rust-lang.org/cargo/reference/features.html>): a development dependency activates
  features only in a build of a target that needs it. Read on 2026-12-10.
- The backlog entry
  [`docs/backlog/post-quantum-in-one-place.md`](https://github.com/mbrigl/opamp-fleet/blob/0d020bca9/docs/backlog/post-quantum-in-one-place.md):
  the count of 2026-12-09, the test counts, and the direction the human agreed with.
- A research session on commit b1b0f63af, 2026-12-10, read-only: the sites per crate and class,
  the capabilities, the dependencies, the tests of the products under the feature, and the
  scripts and the release. Its notes stay outside the tree.
- [DEV-local-gate-scopes-affected-crates](DEV-local-gate-scopes-affected-crates.md): the time of the
  tests of
  the `post-quantum` pass.
- The code read for the certificates: the client CA, the listener material and the CSR flow of
  the Server, the Client's CSR, renewal, trust and the copy of `server-ca.pem` its install writes,
  the Gateway's admission and fetches, `hivevm_tls`, and the `pki` commands.
- [`docs/HARDENING.md`](../HARDENING.md), **H20**: the three steps and their cost.

## Consequences

- Positive: a connection between two builds with the feature, or between such a Server and a
  Chrome or Go client, stays confidential against a later quantum computer (Q-1).
- Positive: a Client with both package keys installs nothing, itself included, that a quantum
  computer alone could forge (Q-1), and keeps no floor such a computer could lower (Q-6).
- Positive: between this project's Client, Gateway and Server, a connection over ML-DSA chains
  cannot be impersonated by a quantum computer from either end, once the classical client CA is
  retired (G-17). Q-1 is served on the Agent plane alone: an operator's credential taken over the
  classical Operator plane still admits a host (clause 49).
- Positive: no installed Client breaks, and no peer but one that offers P-384 alone. A classical
  peer that sends a share of X25519 negotiates it without a HelloRetryRequest. A Client without the
  ML-DSA package key sees the same offers and the same floor body, and can take the update that
  brings the new check. A foreign agent, a Client without the ML-DSA anchor, and a build without the
  feature see the classical chain.
- Positive: no peer can make a server compute P-384 for a key exchange, so the cost of a handshake
  no longer depends on the order the peer lists.
- Positive: a defect in the young ML-DSA code opens no package while Ed25519 holds, and the
  opposite holds once a quantum computer exists. A defect in either half of the key exchange
  leaves the other standing, as RFC 10024 intends.
- Positive: a host moves to an ML-DSA certificate without a step of its own beyond its trust file,
  at a renewal it makes anyway, and a failed move leaves the old certificate in force.
- Positive: `ring` keeps the suites, the classical signatures and X25519. No C library enters the
  build. A default build carries no ML-KEM and no ML-DSA code; whoever builds it themselves
  decides.
- Positive: the products carry no `cfg` branches. Their tests run once, in one build, and the
  refusals of a default build are tested in every run. The second build, test run and lint of the
  workspace are gone from the local gate and from CI.
- Positive: `fleet-core` takes `ml-dsa` for its tests alone, `fleet-server` and `fleet-tools` take
  no `x509-cert`, and the ML-DSA name building lives once, in `hivevm-pki`.
- Negative: a client that offers P-384 alone cannot connect to the Server or to a Gateway.
- Negative: the two ends list different groups, which a reader can take for a mistake. The code
  cites clause 11 at both lists.
- Negative: the confidentiality of a hybrid connection rests on young, unaudited ML-KEM code
  beside X25519.
- Negative: authentication over an ML-DSA chain rests on ML-DSA alone, in the young `ml-dsa`
  crate. It has never been independently audited, and its verification accepted signatures it
  had to refuse in its first year (CVE-2026-24850). The human accepted this. The package check
  depends on the same crate, which this project mitigates only by requiring Ed25519 beside it.
- Negative: a peer that cannot read a ClientHello split over several reads fails, as
  [tldr.fail](https://tldr.fail/) describes. No setting turns the hybrid off; a build without the
  feature does.
- Negative: a ClientHello of a build with the feature is about 1.2 KB larger until rustls
  remembers the server's group, and a hybrid handshake costs one ML-KEM operation on each side.
- Negative: the aarch64 builds forgo libcrux's NEON speed for the verified portable code, and a
  build run outside the checkout, without its `.cargo/config.toml`, takes the NEON code.
- Negative: the project holds a key exchange group of its own, an ML-DSA verifier and signer for
  rustls, and two issuance paths, `rcgen` and `x509-cert`. A rustls update can break them.
- Negative: `cargo deny` no longer gates a crate only reachable on a target the project does not
  ship. A new release target has to be added to `deny.toml` with the matrix.
- Negative: the operator keeps and protects two package signing keys, and signs every entry and
  floor with both.
- Negative: the ML-DSA package key reaches an installed host only by a reinstall or an edit of its
  file. A host whose file nobody edits stays on Ed25519 alone, and only the fleet view's attribute
  shows it.
- Negative: an offer to a Client with both package keys carries 3 373 bytes of signature, and a
  signed floor about 6.7 KB of hex. The floor body's one-mebibyte bound then holds about 150 Agent
  types, not thousands.
- Negative: the Server and the Gateway serve a second floor route, and the signing file has two
  versions.
- Negative: a Server rolled back to 0.8.10 on the filesystem store fails to open a store or a
  floors file that holds an ML-DSA-65 signature. The operator removes those signatures first. On
  PostgreSQL, such a Server ignores the new columns.
- Negative: until the operator retires the classical client CA, a quantum adversary can mint
  member certificates through it (clause 49). The classical server CA stays forgeable for every
  peer that still accepts it. The Operator plane's credentials can be taken, and with them an
  adversary admits itself after the retirement too.
- Negative: a Client's own telemetry and a third-party mirror still accept a classical chain. A
  forged one can read the telemetry or serve a package, which the package's hybrid signatures
  then refuse.
- Negative: retiring the classical client CA locks out every foreign agent without an ML-DSA
  certificate.
- Negative: a host given the ML-DSA anchor before its Server and Gateway serve the ML-DSA chain
  cannot connect. The order of the move is the operator's.
- Negative: rolling the Server back to a release without the ML-DSA keys cuts off every host that
  holds the anchor, and strands every host that holds an ML-DSA certificate until it enrols
  again.
- Negative: the classical renewal changes in every build, the default one included. A renewal of
  a registered certificate under another key is refused, and the Host and subject values come
  from the register. A renewal of a certificate the register does not hold lands under the Host
  derived from its issuer and serial. An offline-provisioned or externally issued certificate
  that names a Host in its SAN therefore lands under a new Host after its first renewal, a new
  entry in the fleet view. A Gateway on such a certificate leaves its mark behind with the old
  Host and admits nobody until an operator marks the new one. Its connection still counts as a
  Gateway's while it presents the old certificate, so a request without a proof over it stays
  refused. A Client of this project renews with its own key and is not affected; a twin minted
  with a recovered classical CA key is.
- Negative: a move from a chain the Server did not root in an approved enrolment, and every
  further move of a Host, wait for an operator. Minted certificates can fill the queue. A
  provisioned host whose certificate ends while its move waits is cut off. `server pki status`
  does not count certificates the Server did not sign.
- Negative: a mutual handshake over ML-DSA chains carries about 17 KB more and costs more
  computation, which counts against a reconnect storm. The speed of RustCrypto's ML-DSA was not
  measured.
- Negative: the ML-DSA client CA's key is a file, where the classical one may sit on a token.
- Negative: a key from another tool in the `expandedKey` or `both` form of RFC 9881 does not
  load.
- Negative: the public API of `hivevm-tls` and `hivevm-pki` holds ML-DSA-65 items in a build that
  cannot use them. A caller learns at run time, not at compile time, that the build lacks the
  capability. The release workflows must pass the feature.
- Negative: no test runs a default binary's wiring of the run-time answer. The tests with the
  capability passed as absent, the tests of `hivevm-tls` and `hivevm-pki` without the feature,
  and the plain build of the binaries hold it between them. That no-feature test run is a small
  build of its own.
- Negative: the saving on the disk is not measured. The 127 s of tests of the dropped second pass
  are the only evidenced number.
- Follow-ups:
  - a larger hybrid group, should a requirement ask for one;
  - post-quantum authentication of the Operator plane, once browsers offer it;
  - the interop checks that a Go client negotiates the hybrid with a Server built with the
    feature, and that a Go agent moves to an ML-DSA client certificate;
  - moving to rustls' own hybrid group and ML-DSA once it ships them without `aws-lc-rs`;
  - a rule that makes the ML-DSA package key required fleet-wide once every host has it;
  - rotating either package key, and rotating the ML-DSA client CA;
  - composite certificates once TLS has codepoints for them;
  - a Server-side pin per Host;
  - retiring the classical server CA;
  - ML-DSA keys on a token;
  - the H20 entry, the manual's pages on signing, the fleet files and `supervisor.toml`, and the
    attribute in [`docs/CONFORMANCE.md`](../CONFORMANCE.md).

## Enforcement

The tests below carry `Verifies: SEC-post-quantum-hybrid`.

Where the code lives:

- A structural test in `crates/fleet-protocol/tests/dependency_direction.rs` fails when:
  - a source, test, example or build script of a product names `feature = "post-quantum"`
    (clause 2);
  - a product other than the four binaries declares a `post-quantum` feature (clause 2);
  - the `post-quantum` feature of a binary names anything but `hivevm-pki/post-quantum` and
    `hivevm-tls/post-quantum` (clause 3);
  - a product names `ml-dsa`, `x509-cert` or `libcrux-ml-kem` as a normal or build dependency
    (clause 2);
  - a test target of a product requires `post-quantum` (clause 2).
- The refusal tests of the products, each with the capability passed as absent (clauses 5, 29,
  35 and 36):
  - the Client's start and install refusing `verification_key_ml_dsa`, and its floors fetched
    from `GET /v1/package-floors` alone;
  - the Server's start refusing each `_ml_dsa` key, its pairs offered as bytes and reported
    `unchecked`, and an ML-DSA CA and CSR treated as today;
  - `opamp-fleetctl` refusing every ML-DSA option.
- In `hivevm-tls` and `hivevm-pki`, tests run without the feature that their run-time answer is
  "absent" and each ML-DSA-65 operation fails as clause 4 says.
- `crates/fleet-tools/tests/release_workflow.rs` holds:
  - the release builds of the Client, the operator tool and both Server programs with
    `post-quantum`, and the `PQ=` list of both SBOM runs (clauses 3, 13 and 29);
  - that the `post-quantum` feature of each shipped crate turns on that of `hivevm-tls`
    (clause 13);
  - that `deny.toml` names the targets of the release matrix (clause 15);
  - that `.cargo/config.toml` forces `LIBCRUX_DISABLE_SIMD128` while the release runs cargo from
    the checkout's root (clause 10).
- `scripts/check-rust.sh` holds clause 6, and the dependency graph of the default build to name no
  `ml-dsa` and no `libcrux-ml-kem`, and that of the build with the feature to name both
  (clauses 1, 3, 6, 13, 29 and 32). Its self-test `scripts/test-check-rust.sh` fails when the
  script does one of these:
  - runs a second workspace pass with the feature;
  - omits the test run of `hivevm-tls` and `hivevm-pki` without the feature;
  - runs a `cargo check` of the binaries;
  - leaves a program in scope out of its plain build, or builds it with a flag that takes
    development dependencies.
- `deny.toml` keeps refusing `aws-lc-rs` and `aws-lc-sys` (clauses 10, 16 and 32).

The key exchange:

- in `crates/hivevm-tls/src/x25519_mlkem768.rs`, compiled with the feature:
  - that the group is offered for TLS 1.3 alone (clause 7);
  - that an encapsulation to a client share and its decapsulation give one 64-byte secret, ML-KEM
    first, and that the shares have the lengths of clause 8;
  - that a share of another length, an encapsulation key that fails the FIPS 203 check, and an
    all-zero X25519 half are refused (clause 9);
  - that a client with the feature and a server with the feature negotiate X25519MLKEM768
    (clause 11);
  - that a client with the feature and a server without the group negotiate X25519 without a
    HelloRetryRequest (clause 11);
  - that a client without the group and a server with the feature negotiate X25519 without a
    HelloRetryRequest (clause 11);
  - that a client that lists the hybrid last still gets it, that a client without it gets the first
    it lists of X25519 and P-256, that a client that offers P-384 alone is refused, and that a
    client reaches a server that offers P-384 alone (clause 11);
  - that a tampered server share fails the handshake (clause 9);
  - that the group's key generation and encapsulation give the keys, ciphertext and secret of NIST
    ACVP vectors, and that its decapsulation gives the secret back (clauses 8 and 10);
- in `crates/hivevm-tls/src/lib.rs`, that `provider()` and `server_builder()` list exactly the
  groups of clause 11, with and without the feature (clauses 11 and 13).

**Not mechanically decidable:** that production code builds no server configuration beside
`server_builder()` (clause 11). The review judges it; on 2026-12-16 only tests do.

Package and floor signatures:

- in `crates/fleet-agent/src/packages/mod.rs`, that a Client with both keys takes an offer whose
  two signatures verify, refuses one where either fails, and refuses an Ed25519 signature alone
  before downloading (clauses 18 and 23);
- in `crates/fleet-agent/src/packages/floors.rs`, that such a Client keeps a floor only when both
  verify, and that the kept file keeps its format (clause 24);
- in `crates/fleet-agent/src/config/mod.rs`, that an ML-DSA key without an Ed25519 key, or a
  malformed one, fails the start (clause 20);
- in the Client's description, that the attribute is reported with both keys and absent without
  (clause 22);
- in `crates/fleet-server/src/domain/packages.rs`, that an Agent with the attribute is offered both
  signatures, an entry without an ML-DSA signature is no candidate for it, and any other Agent is
  offered the Ed25519 signature alone (clause 26);
- in `crates/fleet-server/tests/packages.rs`, that `GET /v1/package-floors` answers exactly the
  body it answered before and `GET /v1/package-floors/ml-dsa-65` the floors with both signatures,
  and in `crates/fleet-server/tests/mutual_tls.rs`, that the second route stands behind the
  admission of the first (clause 27);
- in `crates/fleet-tools/src/signing.rs`, that a v2 file signed with both keys verifies with both
  and a v1 file is read and written as before (clause 28);
- in `crates/fleet-agent/src/config/mod.rs` and `crates/fleet-server/src/config.rs`, with the
  capability passed as absent, that `verification_key_ml_dsa` fails the start naming the feature
  (clauses 5 and 29).

The Agent plane's ML-DSA chains:

- in `crates/hivevm-tls/src/ml_dsa.rs`, `crates/hivevm-pki/src/ml_dsa.rs`,
  `crates/hivevm-pki/src/key.rs`, `crates/hivevm-opamp-connect/tests/ml_dsa_handshake.rs` and
  `crates/hivevm-opamp-connect/tests/client_connection.rs`, compiled with the feature:
  - that an ML-DSA-65 signature from a known key verifies, a tampered one does not, and an
    ML-DSA-44 or ML-DSA-87 key or signature is refused (clause 30);
  - that the key provider loads an ML-DSA-65 PKCS#8 key and signs with `0x0905` (clause 32);
  - that a v2 key and a v1 key with attributes load from their seed, the v2 key's public key
    ignored (clause 32);
  - that a listener with both chains presents the ML-DSA chain to a client that names its CA and
    offers `0x0905` (clause 38);
  - that it presents the classical chain to a client that offers `0x0905` without naming its CA
    (clause 38);
  - that a client and a listener with ML-DSA identities complete a mutual handshake over ML-DSA
    chains on both sides (clauses 39 and 41);
  - that a client with an ML-DSA anchor refuses a listener that serves the classical chain alone,
    on `wss://` and on `https://` (clause 40);
  - that a client built without the feature and given an ML-DSA anchor connects over the
    classical chain (clause 40);
  - that an ML-DSA key's buffers are wiped on drop (clause 32);
- in `crates/hivevm-tls/src/lib.rs`, that a default build's `provider()` has no ML-DSA algorithm
  and loads no ML-DSA key (clause 32);
- in `crates/fleet-protocol/tests/ml_dsa.rs` (clauses 39 and 43):
  - that a certificate an ML-DSA CA issued is recognised as its issue;
  - that a renewal proof signed with an ML-DSA-65 key verifies;
  - that an ML-DSA request is read and its self-signature checked;
- in `crates/fleet-server/src/trust/ca.rs` (clause 43):
  - that a request is signed by the CA of its key's kind;
  - that a request whose kind has no CA, or for an ML-DSA-44 or ML-DSA-87 key, is answered
    `BadRequest`;
- in `crates/fleet-server/src/fleet/approval.rs`, in both builds (clause 43):
  - that a classical renewal of a twin is refused, and no move can follow from it. A twin holds
    an issuer and serial the register holds, under another key fingerprint;
  - that a renewal of a registered certificate takes its Host and subject values from the
    register, whatever the certificate names;
  - that a renewal of a certificate outside the register that names a registered Host lands under
    the Host derived from its issuer and serial;
  - that such a renewal does not count toward the named Host's bound;
- in `crates/fleet-server/src/fleet/approval.rs`, with the feature (clauses 43 and 49):
  - that a Host's first move from a chain rooted in an approved enrolment is signed at once;
  - that a move from a certificate outside the register waits in the queue;
  - that a move from a certificate with a registered issuer and serial but another public key is
    refused;
  - that a move from a minted certificate renewed once at once still waits in the queue, under
    the Host of its root;
  - that such a move leaves a registered Host's own move signed at once;
  - that a move after a classical renewal made with a Host's recovered key is signed;
  - that the real host's move then waits as a further move of the Host;
  - that an ML-DSA renewal of an ML-DSA certificate the register does not hold is answered
    `BadRequest`;
  - that a rejected move is answered `BadRequest` and the member's connection stays open;
  - that an approval of a move whose certificate was revoked meanwhile signs nothing;
- in `crates/fleet-server/src/trust/enrolment.rs` and the shared store contract tests
  (clause 43):
  - that a newer move of a Host replaces the older entry, and an approval of the replaced id is
    answered `404`;
  - that a pending move outlives a window's close and expires with the certificate it renews;
  - that an entry keeps its `kind` and renewed certificate across a restart on either store;
- in `crates/fleet-server/src/config.rs` and `crates/fleet-agent/src/config/mod.rs`:
  - that each startup refusal of clauses 33, 35 and 36 holds;
  - that two classical CAs of one subject still start (clause 33);
  - that the `_ml_dsa` keys fail the start of a build without the feature (clauses 35 and 36);
- in `crates/fleet-agent/src/connection/csr.rs` (clauses 41 and 42):
  - that a Client with an ML-DSA anchor makes an ML-DSA-65 key at its renewal;
  - that one without makes a classical key;
  - that an ML-DSA pair it cannot load fails its start;
- in `crates/fleet-agent/tests/certificate_renewal_e2e.rs`, that a Client renews from a classical
  certificate to an ML-DSA one and again to an ML-DSA one through the real Server (clauses 42 and
  43);
- in `crates/fleet-agent/tests/packages_download.rs`, with a Client that holds an ML-DSA anchor
  (clause 40):
  - that it downloads from the Server over the ML-DSA chain;
  - that it refuses a Server with the classical chain alone;
  - that it still downloads from a mirror with the classical chain;
- in `crates/fleet-agent/src/observability/telemetry.rs`, that the Client's own telemetry with an
  ML-DSA anchor still accepts a collector's classical chain (clause 40);
- in `crates/fleet-agent/tests/gateway_e2e.rs`, that an Agent behind a Gateway moves on both legs
  (clause 44);
- in `crates/fleet-agent/tests/gateway_package_cache.rs`, that a Gateway with the anchor fetches
  for its cache over the ML-DSA chain (clauses 40 and 44);
- in `crates/fleet-agent/tests/gateway_revocation_e2e.rs`, that a revoked ML-DSA certificate is
  refused by the Gateway, and that the Gateway refuses a classical certificate after the
  retirement (clauses 37, 44 and 48);
- in `crates/fleet-agent/tests/interop_opamp_go.rs`, that the Go agent still connects over the
  classical chain (clause 38);
- in `crates/fleet-server/tests/pki_cli.rs`, that `server pki status` names the Hosts that hold a
  classical certificate and keeps its exit code (clause 48), and in `crates/fleet-tools/`, that
  `pki init --ml-dsa`, `pki token-init --ml-dsa`, `pki add-ml-dsa` and
  `pki retire-classical-client-ca` write their files and overwrite none (clauses 45, 47 and 48);
- in `crates/fleet-server/tests/mutual_tls.rs`, that after the retirement a classical client
  certificate fails the handshake and a classical request is refused (clause 48).

Fuzz targets, added with the code they read, read ML-DSA keys and signatures, requests,
certificates with their issuer check, and renewal proofs (clauses 30, 32 and 43).
