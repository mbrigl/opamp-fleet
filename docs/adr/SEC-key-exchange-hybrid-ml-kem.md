# SEC-key-exchange-hybrid-ml-kem: A build with `post-quantum` offers the TLS 1.3 key exchange X25519MLKEM768 first, with ML-KEM-768 from libcrux beside X25519 from ring

- **Status:** 🟡 proposed
- **Date:** 2026-12-05
- **Deciders:** Markus Brigl
- **Applies to:** the key exchange groups of `opamp::tls::provider()` in `crates/opamp/src/tls.rs` and the group X25519MLKEM768 in `crates/opamp/src/tls/`, the `post-quantum` feature in the `Cargo.toml` of `opamp`, `fleet-agent`, `fleet-server` and `fleet-tools` and the workflows that build and release them, the `libcrux-ml-kem` dependency in `Cargo.toml`, the `[graph] targets` of `deny.toml`, the dependency graph check of `scripts/check-rust.sh`, and every document that names the TLS key exchange

## Context

The [specification](../SPECIFICATION.md) puts the security of the fleet first (**Q-1**), and its
threat model counts a recorded connection as exposed. Every connection of this project negotiates
X25519, P-256 or P-384 today. A large quantum computer breaks all three. Traffic recorded now can
then be decrypted: the configurations a Server delivers, the CSRs and certificates of enrolment, the
Operator plane's credentials, and what the Server sends to its stores. This is *harvest now, decrypt
later*. [`docs/HARDENING.md`](../HARDENING.md) records it as **H20** and cuts the move into three
hybrid steps: the TLS key exchange, the package and floor signatures, the certificates. The second
step is taken ([PKG-signatures-hybrid-ml-dsa](PKG-signatures-hybrid-ml-dsa.md)). This record takes
the first.

Five facts shape the decision:

- **ring has no ML-KEM.** The `ring` provider of rustls offers X25519, P-256 and P-384 alone.
- **rustls ships the hybrid only with `aws-lc-rs`.** That provider brings AWS-LC's C, assembly and
  cmake into every build.
  [SEC-tls13-bounded-input-capped-waits §5](SEC-tls13-bounded-input-capped-waits.md) keeps it out,
  `deny.toml` bans it, and the human declined it again on 2026-12-04.
- **rustls takes a key exchange group from outside.** A `CryptoProvider` lists its groups as
  `SupportedKxGroup` values, and a crate may add one. So the `ring` provider can stay for the
  suites and the signatures, and gain one group.
- **The group is a standard, and the peers speak it.** RFC 10024 names X25519MLKEM768 with the
  codepoint `0x11EC`. Current browsers offer it first, and Go 1.24 and later offer it by default.
- **Cryspen's `libcrux-ml-kem` is the pure-Rust ML-KEM with proofs.** Cryspen proves its code
  panic free and functionally correct against the FIPS 203 specification with hax and F\*. It has
  not been independently audited. Its version 0.0.12 compiles no C: its build scripts only choose
  SIMD code paths.

This record narrows
[SEC-tls13-bounded-input-capped-waits §5](SEC-tls13-bounded-input-capped-waits.md). That clause
reads "TLS 1.3 alone, on rustls with the `ring` provider, everywhere". It stays in force: TLS 1.3
alone, rustls, the three suites, `ring` for everything but one group, no OpenSSL, no `aws-lc-rs`.
This record adds one key exchange group from another crate, in a build with the feature, and does
not supersede that record. The human chose that reading on 2026-12-05, after the precedent of
[PKG-resume-bound-counts-waits](PKG-resume-bound-counts-waits.md).

It narrows two clauses of
[DEV-six-crates-tokio-axum-socket2](DEV-six-crates-tokio-axum-socket2.md) the same way, without
superseding that record:

- [DEV-six-crates-tokio-axum-socket2 §3](DEV-six-crates-tokio-axum-socket2.md) gives `opamp` two
  features and lists what each adds. This record adds a third, `post-quantum`, which adds
  `libcrux-ml-kem` alone. Like the other two, it is off by default and linted alone.
- [DEV-six-crates-tokio-axum-socket2 §4](DEV-six-crates-tokio-axum-socket2.md) has `opamp::tls`
  install the ring provider. With the feature, that provider carries one group from
  `libcrux-ml-kem` in front of ring's.

One more fact came up while checking the crate. `cargo deny` checks every target by default.
`libcrux-intrinsics` names `core-models` 0.0.7 as a dependency under `cfg(hax)`. Through
`hax-lib` 0.3.7 and `hax-lib-macros` 0.3.7 it pulls `proc-macro-error2`, unmaintained under
RUSTSEC-2026-0173. Only the hax verification toolchain sets `cfg(hax)`. No `cargo build` compiles
that code, but it stands in `Cargo.lock`, and the gate fails on it. The human chose on 2026-12-05
to gate the targets the project ships.

## Decision

We will add the hybrid key exchange X25519MLKEM768 of RFC 10024 to `opamp::tls::provider()` in a
build with the Cargo feature `post-quantum`, offered first and beside the classical groups, with
ML-KEM-768 from `libcrux-ml-kem` and X25519 from `ring`.

### The group

1. **X25519MLKEM768, codepoint `0x11EC`, in TLS 1.3 alone.** RFC 10024 defines it. The group is
   usable for TLS 1.3 only.
2. **The wire format puts ML-KEM first, as RFC 10024 orders it for this group.**
   - The client's share is the ML-KEM-768 encapsulation key (1 184 bytes), then the X25519 share
     (32 bytes): 1 216 bytes.
   - The server's share is the ML-KEM-768 ciphertext (1 088 bytes), then the server's X25519 share
     (32 bytes): 1 120 bytes.
   - The shared secret is the ML-KEM-768 shared secret (32 bytes), then the X25519 shared secret
     (32 bytes): 64 bytes. TLS 1.3 takes it as the input of its key schedule.
3. **A malformed share fails the handshake.**
   - A share of another length fails it, on either side.
   - The server checks the encapsulation key as section 7.2 of FIPS 203 asks, before it
     encapsulates. A key that fails the check fails the handshake.
   - An X25519 half that yields the all-zero secret fails the handshake.
   - rustls answers each of these with an `illegal_parameter` alert.
   - ML-KEM decapsulation does not fail: a tampered ciphertext yields another secret. The
     handshake then fails at the first message the peers protect with it.

### The implementation

4. **ML-KEM-768 comes from Cryspen's `libcrux-ml-kem`, X25519 from `ring`.**
   - `libcrux-ml-kem` is built with its default features off and `mlkem768` alone.
   - X25519 is the group of rustls' `ring` provider, so its checks stay those of every classical
     handshake.
   - The randomness of the key pair and of the encapsulation comes from `ring`'s system random
     source, as every other key of a handshake does.
   - The group lives in the `opamp` crate, beside `provider()`.
   - The code holds the ML-KEM private key, the seeds and the ML-KEM shared secret in buffers
     wiped on drop. rustls wipes the combined secret.
   - The copies `libcrux-ml-kem` makes inside its own calls are not wiped. Its types offer no
     wiping.
   - No C library enters the build. `deny.toml` keeps banning `aws-lc-rs` and `aws-lc-sys`.

### The order and the classical peer

5. **The hybrid group is offered first, and X25519 stays beside it.**
   - With the feature, `provider()` lists X25519MLKEM768, then X25519, P-256 and P-384.
   - A client sends two key shares: the hybrid one and a plain X25519 one, by rustls' hybrid
     component. A classical server takes the X25519 share without a HelloRetryRequest.
   - A server takes the first group in the client's order that it supports, as rustls does. A
     client that offers the hybrid first, such as a current browser, Go, or a Client built with the
     feature, negotiates it.
   - A classical client negotiates X25519, P-256 or P-384 as today.
   - No configuration chooses a group, and no peer is refused for lacking the hybrid.
6. **This covers every connection built from `provider()`.** That is the Agent plane, the Operator
   plane, the Gateway, the Client's `wss://` and `https://`, the Server's outbound connections and
   its stores, and the operator program's fetches.

### The build

7. **The build decides whether ML-KEM is in it.**
   - The `opamp` crate has a third Cargo feature, `post-quantum`, off by default and linted alone,
     with `client` and with `server`. Only with it does `libcrux-ml-kem` enter the dependency
     graph.
   - The `post-quantum` feature of `fleet-agent`, `fleet-server` and `fleet-tools` turns it on,
     beside the ML-DSA of [PKG-signatures-hybrid-ml-dsa §14](PKG-signatures-hybrid-ml-dsa.md).
   - A default build offers the groups of today and carries no ML-KEM code.
   - The published release artifacts are built with the feature, as
     [PKG-signatures-hybrid-ml-dsa §14](PKG-signatures-hybrid-ml-dsa.md) builds them.
8. **The ClientHello grows by about 1.2 KB.** A client with the feature sends 1 248 bytes of key
   shares in place of 32. A server with the feature sends 1 120 bytes where it took the hybrid.
   Each such handshake costs one ML-KEM-768 key generation, encapsulation and decapsulation beside
   the X25519 one. No bound of
   [SEC-tls13-bounded-input-capped-waits](SEC-tls13-bounded-input-capped-waits.md) changes.

### The supply-chain gate

9. **`cargo deny` checks the targets the project ships.**
   - `deny.toml` names in `[graph] targets` exactly the targets of the release build matrix in
     `.github/workflows/release.yml`.
   - A dependency only reachable under a `cfg` none of them sets, such as `cfg(hax)`, is no
     longer gated.

**Out of scope:** the certificates, the third step of H20; ML-KEM-1024 and the pure ML-KEM groups;
a setting that requires the hybrid or refuses a classical peer; a hybrid on P-256 or P-384.

## Latitude

None.

## Alternatives considered

- **`aws-lc-rs` as the provider.** rustls ships X25519MLKEM768 with it, from audited and
  FIPS-validated code. It brings AWS-LC's C, assembly and cmake into every build, which
  [SEC-tls13-bounded-input-capped-waits](SEC-tls13-bounded-input-capped-waits.md) keeps out. The
  human declined it on 2026-12-04 and again on 2026-12-05.
- **RustCrypto's `ml-kem` 0.3.** Pure Rust and maintained beside the `ml-dsa` this project already
  uses. It is neither audited nor formally verified. The human chose the crate with proofs.
- **A third-party rustls provider: `rustls-pq-rustcrypto`, `rustls-pure` or
  `rustls-provider-libcrux-pq`.** Each replaces the whole provider, the suites and the signatures
  included, with a small project's code. Here `ring` keeps everything but one group. The human
  rejected them.
- **Waiting until rustls offers the hybrid on `ring` or on a pure-Rust provider.** Nothing changes
  in the build. Every connection recorded until then stays open to a later quantum computer. The
  human rejected waiting.
- **The group in every build.** One build, nothing to choose at compile time. Every build would
  carry the unaudited crate. The human chose the feature, as for ML-DSA.
- **The hybrid group alone, or a setting that requires it.** A quantum computer would then gain
  nothing from a downgrade. Every classical peer would fail: an older Client, a browser without the
  group, a store or a mirror. The human kept the hybrid optional.
- **Superseding SEC-tls13-bounded-input-capped-waits.** A successor of that large record would
  restate dozens of clauses to add one group. Its clause 5 still holds for everything but the
  group. The human chose to narrow it.
- **An ignore of RUSTSEC-2026-0173 in `deny.toml`.** It keeps the gate on every target. The
  advisory stands for a crate no build compiles. `deny.toml` denies an ignore that matches nothing,
  and the second run on `fuzz/Cargo.lock`, which carries no `libcrux`, would then fail. The human
  chose the targets.

## Sources / Prior art

- [RFC 10024](https://www.rfc-editor.org/rfc/rfc10024.html), *Post-Quantum Traditional (PQ/T)
  Hybrid Key Agreement Mechanisms for TLS 1.3* (August 2026): the codepoint `0x11EC`, the order and
  the lengths of both shares and of the secret, the encapsulation key check of section 7.2 of
  FIPS 203, and the alerts.
- FIPS 203, [Module-Lattice-Based Key-Encapsulation Mechanism
  Standard](https://csrc.nist.gov/pubs/fips/203/final) (NIST, August 2024): ML-KEM-768 and its
  input checks.
- [`libcrux-ml-kem` 0.0.12](https://docs.rs/libcrux-ml-kem/0.0.12), its README and its
  `Cargo.toml`: the API with caller-provided randomness, the features, the build scripts, and the
  `cfg(hax)` dependency of `libcrux-intrinsics`.
- Cryspen, [Verifying Libcrux's ML-KEM](https://cryspen.com/post/ml-kem-verification/) (January
  2024) and [RWC 2025 slides](https://cryspen.com/post/rwc-2025/RWC_2025_Slides.pdf): the hax and
  F\* proofs of panic freedom and functional correctness, and the deployments Cryspen names,
  OpenSSH, NSS and Signal among them. Whether those use the Rust crate or C extracted from it was
  not checked.
- [rustls 0.23.46](https://docs.rs/rustls/0.23.46/rustls/crypto/trait.ActiveKeyExchange.html):
  `SupportedKxGroup`, `ActiveKeyExchange::hybrid_component`, and the server's choice of a group in
  the client's order, read in its source.
- [RUSTSEC-2026-0173](https://rustsec.org/advisories/RUSTSEC-2026-0173): `proc-macro-error2`
  unmaintained.
- `cargo-deny` 0.20.2 on a scratch crate with this project's `deny.toml`: without `[graph]
  targets` the advisory fails the gate; with the release targets all four checks pass.
- [`docs/HARDENING.md`](../HARDENING.md), **H20**: the three steps and their cost.

## Consequences

- Positive: a connection between two builds with the feature, or between such a Server and a
  current browser or Go client, stays confidential against a later quantum computer (Q-1).
- Positive: no peer breaks. A classical peer negotiates X25519 as today, without a
  HelloRetryRequest.
- Positive: `ring` keeps the suites, the signatures and X25519. No C library enters the build.
- Negative: the confidentiality of such a connection rests on young, unaudited ML-KEM code beside
  X25519. A defect in either half leaves the other standing, as RFC 10024 intends.
- Negative: every ClientHello of a build with the feature is about 1.2 KB larger, and a handshake
  costs one ML-KEM operation on each side.
- Negative: the project holds a key exchange group of its own, which a rustls update can break.
- Negative: `cargo deny` no longer gates a crate only reachable on a target the project does not
  ship. A new release target has to be added to `deny.toml` with the matrix.
- Follow-ups: the certificates, the third step of H20; the interop check that a Go client
  negotiates the hybrid with a Server built with the feature; moving to the group of rustls once it
  ships one without `aws-lc-rs`.

## Enforcement

Tests that will cite this record with `Verifies: SEC-key-exchange-hybrid-ml-kem`:

- in `crates/opamp/src/tls/`, compiled with the feature:
  - that the group is offered for TLS 1.3 alone;
  - that an encapsulation to a client share and its decapsulation give one 64-byte secret, ML-KEM
    first, and that the shares have the lengths of clause 2;
  - that a share of another length, an encapsulation key that fails the FIPS 203 check, and an
    all-zero X25519 half are refused;
  - that a client with the feature and a server with the feature negotiate X25519MLKEM768;
  - that a client with the feature and a server without the group negotiate X25519 without a
    HelloRetryRequest;
  - that a client without the group and a server with the feature negotiate X25519;
  - that a tampered server share fails the handshake;
- in `crates/opamp/src/tls.rs`, that a default build's `provider()` offers no hybrid group, and
  that a build with the feature offers it first and X25519 beside it;
- in `crates/fleet-tools/tests/release_workflow.rs`, that the `post-quantum` feature of each
  shipped crate turns on that of `opamp`, and that `deny.toml` names the targets of the release
  matrix.

`scripts/check-rust.sh` holds the dependency graph of the default build to name no
`libcrux-ml-kem`, and that of the build with the feature to name it. `deny.toml` keeps refusing
`aws-lc-rs` and `aws-lc-sys`.
