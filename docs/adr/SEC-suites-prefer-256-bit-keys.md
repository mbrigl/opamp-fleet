# SEC-suites-prefer-256-bit-keys: Every TLS 1.3 connection prefers the suites with 256-bit keys, AES-256-GCM first, and a listener chooses by its own order

- **Status:** 🟢 accepted
- **Date:** 2026-12-05
- **Deciders:** Markus Brigl
- **Applies to:** the order of the cipher suites of `hivevm_tls::provider()` in `crates/hivevm-tls/src/lib.rs`, how a listener chooses the suite in `ServerTls::rustls_config` and `Listener::with_tls` in `crates/hivevm-transport/src/server/listen.rs`, and every document that names the TLS 1.3 suites or their order

## Context

The [specification](../SPECIFICATION.md) puts the security of the fleet first (**Q-1**), and its
threat model counts a recorded connection as exposed. [`docs/HARDENING.md`](../HARDENING.md)
records the move of the link's cryptography to post-quantum algorithms as **H20**.
[SEC-key-exchange-hybrid-ml-kem](SEC-key-exchange-hybrid-ml-kem.md) takes its first step, the key
exchange. This record takes the symmetric part of the same link.

[SEC-tls13-bounded-input-capped-waits §5](SEC-tls13-bounded-input-capped-waits.md) fixes the three
TLS 1.3 suites of the `ring` provider and nothing else: `TLS13_AES_256_GCM_SHA384`,
`TLS13_AES_128_GCM_SHA256` and `TLS13_CHACHA20_POLY1305_SHA256`. It fixes no order. This record
narrows it by an order and by who applies it. It removes no suite.

Five facts shape the decision:

- **Grover's algorithm halves the strength of a key against exhaustive search.** A 128-bit key
  keeps about 64 bits of that strength against a large quantum computer, a 256-bit key about 128.
  AES-256-GCM and ChaCha20-Poly1305 both take a 256-bit key; AES-128-GCM takes a 128-bit one.
- **CNSA 2.0 requires AES-256.** NSA's Commercial National Security Algorithm Suite 2.0 names AES
  with 256-bit keys, by its TLS profile and public summaries; NSA's own documents were not read
  first-hand. The profile is an Internet-Draft from NSA's Center for Cybersecurity Standards. It
  requires a client to offer `TLS_AES_256_GCM_SHA384` first, and a server to select it when the
  client offers it.
- **NIST holds AES-128 to be safe for decades.** Its post-quantum FAQ argues that Grover's search
  parallelizes badly, so the speed-up is far smaller than the square root suggests. NIST asks for
  no move to longer keys today. This is the counterpoint, and it is why the record keeps AES-128
  rather than dropping it.
- **A rustls server honours the client's order by default.** rustls 0.23.46 picks the first suite
  of the client's list that it supports, unless `ServerConfig::ignore_client_order` is set. The
  first of a third-party client's list is often AES-128. Go's `crypto/tls` offers
  `TLS_AES_128_GCM_SHA256` first on hardware with AES instructions. opamp-go, and the OpenTelemetry
  Collector's OpAMP extension through it, speak Go's TLS. Without a server order, the preference
  would hold only between this project's own two ends.
- **The suites stood in this order in part before this record.** `hivevm_tls::provider()` listed
  AES-256-GCM first, because `ring`'s own default list does. No test held the order, and no record
  explained it, so a reader could reorder it to the common AES-128-first form without noticing a
  loss.

The order costs no dependency. The `post-quantum` feature gates `libcrux-ml-kem` and the ML-DSA
code of `hivevm-pki`, and the order needs neither. So the order holds in every build, with the
feature and without.

## Decision

We will order the TLS 1.3 suites as AES-256-GCM, ChaCha20-Poly1305, AES-128-GCM in every build,
and every listener will choose by that order.

1. **The order is AES-256-GCM, then ChaCha20-Poly1305, then AES-128-GCM.**
   - `hivevm_tls::provider()` must list `TLS13_AES_256_GCM_SHA384`,
     `TLS13_CHACHA20_POLY1305_SHA256` and `TLS13_AES_128_GCM_SHA256`, in this order.
   - The two suites with a 256-bit key stand before the one with a 128-bit key.
   - AES-256-GCM stands first, because CNSA 2.0 names it and ChaCha20-Poly1305 is not in CNSA 2.0.
2. **The order holds in every build.** The `post-quantum` feature must not change it.
3. **A listener chooses by its own order.**
   - `Listener::with_tls` must set `ignore_client_order` on every configuration it is handed, so
     every TLS listener holds it by construction.
   - `ServerTls::rustls_config` must set it too, so its configuration says what the listener does.
   - So a Server plane and a Gateway take AES-256-GCM from every client that offers it, whatever
     order the client gives.
   - A client that offers no AES-256-GCM takes ChaCha20-Poly1305 when it offers it, and AES-128-GCM
     otherwise.
4. **Every suite stays.** A peer that offers only AES-128-GCM, or only ChaCha20-Poly1305, must
   still connect. This record removes no suite of
   [SEC-tls13-bounded-input-capped-waits §5](SEC-tls13-bounded-input-capped-waits.md).
5. **As a client, this project offers the order and leaves the choice to the server.** Every rustls
   client configuration built from the provider offers it, `reqwest`'s included. A third-party
   server that honours the client's order takes AES-256-GCM. One that applies its own order takes
   what that order gives.

**Out of scope:**

- removing AES-128-GCM or ChaCha20-Poly1305, which would lock out a peer and needs a record of its
  own;
- the key exchange, which [SEC-key-exchange-hybrid-ml-kem](SEC-key-exchange-hybrid-ml-kem.md)
  decides;
- the certificates.

## Latitude

None.

## Alternatives considered

- **Keep the order and honour the client's order on the listener.** The two ends of this project
  would agree on AES-256-GCM already. A Go client, every opamp-go Agent among them, would get
  AES-128-GCM. The preference would then hold for the peers this project controls and fail for the
  ones it does not.
- **AES-256-GCM, AES-128-GCM, ChaCha20-Poly1305, `ring`'s default.** It puts a 128-bit key before a
  256-bit one. Against the reason of this record, ChaCha20-Poly1305 has the same 256-bit margin as
  AES-256-GCM.
- **ChaCha20-Poly1305 first.** It keeps the 256-bit margin and runs faster on hardware without AES
  instructions. CNSA 2.0 does not name it. On hardware with AES instructions, most of the fleet,
  AES-256-GCM is the faster of the two.
- **AES-256-GCM alone, as the CNSA 2.0 profile asks of a CNSA server.** It would lock out a peer
  that offers no AES-256-GCM. NIST's position, that AES-128 is safe for decades, does not warrant
  that loss. The order gives every peer that can the stronger suite, and leaves the others
  connected.
- **Server order, but honour a client whose first suite is ChaCha20-Poly1305.** Such a client
  signals hardware without AES instructions; Go orders ChaCha20-Poly1305 first exactly then. rustls
  0.23.46 has no such setting, and a `ResolvesServerCert` sees the ClientHello but chooses only the
  certificate, never the suite. The change would sit in one place, the single TLS acceptor in
  `Listener::serve`, which both planes and the Gateway share. It would cost:
  - swapping `axum-server`'s `RustlsAcceptor` for `tokio_rustls::LazyConfigAcceptor`, which reads
    the ClientHello before it picks a configuration;
  - a direct dependency on `tokio-rustls`, today only beneath `axum-server`;
  - holding the handshake deadline again, which `RustlsAcceptor` holds today.

  That cost is not warranted before a fleet reports such hosts.
- **The order only with the `post-quantum` feature.** The feature exists to keep a dependency out
  of a default build. The order adds none. Tying it to the feature would make a default build and a
  release artifact disagree on the suite for no saving.

## Sources / Prior art

- NSA, *Announcing the Commercial National Security Algorithm Suite 2.0* (CSA, September 2022) and
  *The Commercial National Security Algorithm Suite 2.0 and Quantum Computing FAQ* (CSI, version of
  December 2024),
  [media.defense.gov](https://media.defense.gov/2022/Sep/07/2003071836/-1/-1/0/CSI_CNSA_2.0_FAQ_.PDF).
  The server refused the automated fetch on 2026-12-05 (HTTP 403), so neither was read
  first-hand. That CNSA 2.0 asks for AES with 256-bit keys at every classification level is taken
  from the TLS profile below and from the suite's public summaries, not from NSA's wording.
- A. Becker (contributed while employed at NSA's Center for Cybersecurity Standards), M. Jenkins
  (NSA Center for Cybersecurity Standards),
  [*Commercial National Security Algorithm (CNSA) Suite Profile for TLS 1.3*](https://www.ietf.org/archive/id/draft-becker-cnsa2-tls-profile-06.html),
  draft-becker-cnsa2-tls-profile-06, 30 October 2026, Informational, read 2026-12-05. Section 4
  names AES with 256-bit keys in GCM. Section 7.1: a client must offer `TLS_AES_256_GCM_SHA384`
  first, and a server must select it when the client offers it. A CNSA server accepts no other
  suite.
- NIST,
  [Post-Quantum Cryptography FAQs](https://csrc.nist.gov/projects/post-quantum-cryptography/faqs),
  "should we double the key length for AES now?", read 2026-12-05: Grover's speed-up parallelizes
  badly, "AES 128 will remain secure for decades to come", and current applications can keep
  128, 192 or 256-bit keys.
- [RFC 8446](https://www.rfc-editor.org/rfc/rfc8446): section 4.1.2 lists the client's suites
  "in descending order of client preference", and section 4.1.3 has the server select one.
  Section 9.1: an application must implement AES-128-GCM and should implement AES-256-GCM and
  ChaCha20-Poly1305.
- rustls 0.23.46, read in the registry source: `ServerConfig::ignore_client_order`, `false` by
  default (`src/server/builder.rs`), and the suite selection in `src/server/hs.rs`, which walks the
  client's list unless the flag is set. `ring`'s `DEFAULT_CIPHER_SUITES` list AES-256-GCM,
  AES-128-GCM, ChaCha20-Poly1305 for TLS 1.3 (`src/crypto/ring/mod.rs`).
- Go,
  [`crypto/tls/defaults.go`](https://github.com/golang/go/blob/master/src/crypto/tls/defaults.go),
  read 2026-12-05: TLS 1.3 offers AES-128-GCM, AES-256-GCM, ChaCha20-Poly1305 with AES hardware,
  and ChaCha20-Poly1305 first without it. [`crypto/aes`](https://pkg.go.dev/crypto/aes): "The AES
  operations in this package are not implemented using constant-time algorithms", except on
  hardware with AES support.
- ring 0.17.14, read in the registry source: without AES instructions it uses vector-permutation
  AES or `aes_nohw.c`, "a constant-time implementation of AES, bitsliced".

## Consequences

- Positive: every connection between this project's ends, and every connection a third-party client
  makes to a listener of this project, keeps a 128-bit margin against Grover's search when the peer
  offers AES-256-GCM. The link meets the symmetric part of CNSA 2.0 without a new dependency.
- Positive: every peer that connected before still connects. No suite leaves.
- Negative / trade-offs: AES-256 runs 14 rounds to AES-128's 10, about 40 % more work per byte of
  AES. On hardware with AES instructions this is far below the cost of the handshake for the
  traffic of an Agent.
- Negative / trade-offs: a Go client on hardware without AES instructions prefers ChaCha20-Poly1305
  and now gets AES-256-GCM. Go's software AES is not constant time, so such a client is open to a
  timing side channel on its own host that ChaCha20-Poly1305 would have avoided. This project's own
  Client uses `ring`'s constant-time software AES on such hardware, and so is not affected. The
  human chose the listener's own order on 2026-12-05 and accepted this trade-off.
- Follow-ups: whether a listener honours a client whose first suite is ChaCha20-Poly1305, once
  rustls offers such a setting or a fleet reports hosts without AES instructions. Whether the
  CNSA 2.0 profile, once it is a standard, warrants a mode that offers AES-256-GCM alone.

## Enforcement

Tests that cite this record with `Verifies: SEC-suites-prefer-256-bit-keys`:

- in `crates/hivevm-tls/src/lib.rs`, that `provider()` lists AES-256-GCM, ChaCha20-Poly1305 and
  AES-128-GCM in this order, in a build with the feature and without;
- in `crates/hivevm-transport/src/server/listen.rs`, each with this project's client configuration
  or a client of a given suite list against a listener of `ServerTls::rustls_config`, the
  handshake run in memory:
  - that this project's client and listener negotiate `TLS13_AES_256_GCM_SHA384`;
  - that a client offering AES-128-GCM first, as Go does, still gets `TLS13_AES_256_GCM_SHA384`;
  - that a client offering ChaCha20-Poly1305 and AES-128-GCM gets ChaCha20-Poly1305;
  - that a client offering only AES-128-GCM connects with `TLS13_AES_128_GCM_SHA256`;
  - that a listener served by `Listener::with_tls` with a configuration that follows the client's
    order still gives a client in Go's order `TLS13_AES_256_GCM_SHA384`, over TCP.
