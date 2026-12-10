# SEC-agent-plane-ml-dsa-chains: A build with `post-quantum` authenticates the Agent plane with pure ML-DSA-65 chains beside the classical ones, and the operator retires the classical client CA

- **Status:** 🟢 accepted
- **Date:** 2026-12-05
- **Deciders:** Markus Brigl
- **Applies to:** the signature verification algorithms, the key provider and the certificate choice of `opamp::tls` in `crates/opamp/src/tls.rs` and `crates/opamp/src/tls/`, the listener's identities in `crates/opamp/src/server/listen.rs` and the Client's trust and identity in `crates/opamp/src/client/connection.rs`, the `ml-dsa` dependency of `opamp` and the `x509-cert` dependency in `Cargo.toml`, the reading and verification of certificates, CSRs and proofs in `crates/fleet-core/src/x509.rs`, `crates/fleet-core/src/x509/`, `crates/fleet-core/src/csr.rs` and `crates/fleet-core/src/renewal.rs`, the Server's listener material in `crates/fleet-server/src/tls.rs` and the listeners it builds in `crates/fleet-server/src/listen.rs`, its signing CAs in `crates/fleet-server/src/ca.rs`, the renewal and move paths in `crates/fleet-server/src/fleet/approval.rs`, the pending queue in `crates/fleet-server/src/enrolment.rs` with its adapters in `crates/fleet-server/src/fs/enrolment.rs`, `crates/fleet-server/src/postgres/enrolment.rs` and `crates/fleet-server/src/postgres/schema.rs`, the CSR's handling in `crates/fleet-server/src/agent_cases.rs`, its listing `GET /api/v1/enrolments` in `crates/fleet-server/src/api.rs` and the Enrolments tab in `crates/fleet-server/static/index.html`, the register of signed certificates in `crates/fleet-server/src/revocation.rs`, its `pki status` and certificate watch in `crates/fleet-server/src/pki.rs`, `crates/fleet-server/src/main.rs` and `crates/fleet-core/src/ending/read.rs`, the `[tls]` and `[client_ca]` sections of `server.toml` and their parsing in `crates/fleet-server/src/config.rs`, the Client's key and CSR in `crates/fleet-agent/src/connection/csr.rs`, its trust in `crates/fleet-agent/src/connection/tls.rs`, its OpAMP connections, its downloads from the Server and the exemption of its own telemetry in `crates/fleet-agent/src/observability/telemetry.rs`, the Gateway's downstream listener and admission in `crates/fleet-agent/src/gateway/mod.rs`, its fetches in `crates/fleet-agent/src/gateway/cache.rs`, `revocations.rs` and `floors.rs`, its `[gateway.tls]` section in `crates/fleet-agent/src/config/mod.rs`, the `pki` commands in `crates/fleet-tools/src/pki.rs`, the fuzz targets under `fuzz/` that read ML-DSA keys, certificates and CSRs, and every document that tells an operator how a host or a Gateway moves to ML-DSA certificates or how the classical client CA is retired

## Context

[`docs/HARDENING.md`](../HARDENING.md) records **H20**: the link's cryptography moves to
post-quantum algorithms in three steps. The key exchange is taken
([SEC-key-exchange-hybrid-ml-kem](SEC-key-exchange-hybrid-ml-kem.md)), and so are the package
and floor signatures ([PKG-signatures-hybrid-ml-dsa](PKG-signatures-hybrid-ml-dsa.md)). This
record takes the third step: the certificates. A large quantum computer recovers an ECDSA private
key from its public key. Whoever holds such a computer can then sign as the client CA, and so
mint a member certificate, or as the server CA, and so stand in for the Server. Admission on the
Agent plane is membership alone
([SEC-admission-by-client-certificate §6](SEC-admission-by-client-certificate.md)). A forged
member certificate therefore opens the fleet. The specification puts security first (**Q-1**),
and **G-17** requires every connection to authenticate both ends.

The human decided the shape on 2026-12-05:

- This project's Clients, Gateways and Server must authenticate one another with ML-DSA. Foreign
  OpAMP agents keep the classical chain. The Operator plane keeps its classical certificate.
  Browsers are out of scope.
- A chain is pure ML-DSA-65, with the TLS 1.3 codepoint of the IETF draft for ML-DSA in TLS and
  the X.509 identifier of RFC 9881. A composite signature waits until TLS has codepoints for one.
- The authentication of such a connection then rests on ML-DSA alone. No classical signature
  stands beside it. The human accepts that, and this record states it.
- The code is RustCrypto's `ml-dsa`, already in the workspace, and RustCrypto's `x509-cert`
  builder for issuing. Verification and signing plug into rustls through its public traits, on
  top of the `ring` provider. Everything is behind the Cargo feature `post-quantum`.
- No custom protocol extension, no `aws-lc-rs`, no new C.
- The verifiers take ML-DSA-65 alone. ML-DSA-44 and ML-DSA-87 are refused.
- A Host moves to ML-DSA at once only from a chain the Server signed back to an enrolment an
  operator approved, and only once. Any other move, and every further move of the same Host,
  waits for an operator.
- The strict anchor rule covers OpAMP, downloads from the Server, and a Gateway's fetches from
  the Server. A Client's own telemetry and third-party package mirrors keep accepting the
  classical chain: telemetry flows outward only, and a package carries its own hybrid signatures.
- The Operator plane stays classical. Its post-quantum authentication waits for browsers.
- The operator retires the classical client CA, and this plan carries that step.

Facts that shape the decision. Each says where it was read:

- **rustls and webpki ship ML-DSA only with `aws-lc-rs`.** rustls 0.23.46 names the scheme
  `ML_DSA_65` as `0x0905` in `enums.rs`. `rustls-pki-types` 1.15.1 names its algorithm
  identifier in `alg_id.rs`. `rustls-webpki` 0.103.16 lists its ML-DSA verifiers in `lib.rs`
  under `aws-lc-rs` alone. Read in the sources in the local cargo registry.
- **The traits are public.** A `CryptoProvider` takes its signature verification algorithms as a
  `WebPkiSupportedAlgorithms` and its key loading as a `KeyProvider`. A listener takes a
  `ResolvesServerCert`, a client a `ServerCertVerifier` and a `ResolvesClientCert`. Read in the
  rustls source.
- **A client can name its trust anchors, and a listener can read them.** A `ServerCertVerifier`
  returns `root_hint_subjects` (`verify.rs`). rustls sends them as the `certificate_authorities`
  extension of RFC 8446, section 4.2.4 (`client/hs.rs`). A listener reads them as
  `ClientHello::certificate_authorities()` (`server/server_conn.rs`). Read in the rustls source.
- **rustls does not show the listener `signature_algorithms_cert`.** rustls issue #3214, found by
  an earlier agent session and not reread for this record.
- **`rcgen` 0.14 signs ML-DSA only with `aws-lc-rs`, and cannot read an ML-DSA CSR.** Its
  `sign_algo.rs` names the ML-DSA algorithms under `aws_lc_rs` alone. Its CSR reader verifies the
  request's signature through `x509-parser` with `ring`. Read in the `rcgen` 0.14.10 source.
- **`x509-cert` 0.3 builds certificates and requests from a signer of the RustCrypto `signature`
  traits.** Its `builder.rs` takes a `Keypair` with `DynSignatureAlgorithmIdentifier` and a
  `Signer` or `RandomizedSigner`, and its `request/builder.rs` builds a request. Read in the
  `x509-cert` 0.3.0 source. It shares `der` 0.8 and `spki` 0.8 with `ml-dsa` 0.1.2 in `Cargo.lock`.
- **`ml-dsa` 0.1.2 writes and reads its PKCS#8 key in the `seed` form.** A key in the
  `expandedKey` or `both` form of RFC 9881 does not load. Read in its `pkcs8.rs`.
- **reqwest builds from the process provider.** reqwest 0.13.5 takes
  `CryptoProvider::get_default()` for its verifier and for a client identity. It also takes a
  rustls configuration built elsewhere. Read in its source.
- **Trust anchors reach a host through its files alone.** A Client refuses offered TLS settings
  ([SEC-connection-settings-never-plaintext §8](SEC-connection-settings-never-plaintext.md)).
  The server CA reaches a host as `server-ca.pem` among the fleet's files
  ([SEC-bootstrap-certificates-and-enrolment §6](SEC-bootstrap-certificates-and-enrolment.md)).
  An install copies it beside the configuration, and the Client reads that copy.
- **The verifier of a client certificate is always this project's.** The Server and a Gateway
  verify it. Foreign software only verifies a server chain.
- **Go is reported to support ML-DSA in `crypto/x509` and `crypto/tls` from 1.27.** An earlier
  agent session found it, and this record did not reread it. Whether a Go agent offers ML-DSA by
  default, or makes an ML-DSA key for its own request, was not checked.
- **The PKCS#11 token signs ECDSA P-256 alone**
  ([SEC-admission-by-client-certificate §37](SEC-admission-by-client-certificate.md)). Whether
  SoftHSM2 or `cryptoki` handle ML-DSA was not checked.

### The clauses this record narrows

This record narrows clauses of seven records and supersedes none, after the precedent of
[SEC-key-exchange-hybrid-ml-kem](SEC-key-exchange-hybrid-ml-kem.md). The human chose that reading
on 2026-12-05. The next normalization consolidates them. Each clause stays in force for
everything named under it as staying.

- [SEC-tls13-bounded-input-capped-waits §5](SEC-tls13-bounded-input-capped-waits.md) reads "TLS
  is TLS 1.3 alone, on rustls with the `ring` provider, everywhere". In a build with the feature,
  the provider also verifies and signs ML-DSA-65 with `ml-dsa`. TLS 1.3 alone, rustls, the
  suites, `ring` for every other signature and no `aws-lc-rs` stay.
- [DEV-six-crates-tokio-axum-socket2 §3](DEV-six-crates-tokio-axum-socket2.md) lists what each
  feature of `opamp` adds. Its `post-quantum` feature adds `ml-dsa` beside `libcrux-ml-kem`, and
  `x509-cert` as a dependency of its tests. Off by default and linted alone stays.
- [DEV-six-crates-tokio-axum-socket2 §4](DEV-six-crates-tokio-axum-socket2.md) reads "It
  installs the ring provider". With the feature that provider carries the ML-DSA algorithm and
  key loading of clause 3. Everything else of the clause stays.
- [SEC-admission-by-client-certificate §5](SEC-admission-by-client-certificate.md) reads "Its
  roots are the client CA and, while `[enrolment]` is configured, the bootstrap CA". The client
  CA may be a classical and an ML-DSA CA in one file. A required certificate and the refusal
  before any handler stay.
- [SEC-admission-by-client-certificate §8](SEC-admission-by-client-certificate.md) reads
  "`[client_ca]` names `cert_file`, `validity_days` and the CA's key" and "The key is exactly one
  of `key_file` … or `key_label`". `[client_ca]` may name an ML-DSA pair beside or in place of the
  classical key (clause 6). It also reads "The Server signs a CSR at once on a connection whose
  certificate chains to the client CA". A move to ML-DSA from a chain not rooted in an approved
  enrolment, and every further move of a Host, waits for an operator instead (clause 14). A
  renewal of either kind whose renewed certificate the register holds under another key is
  refused, in every build. The human chose this on 2026-12-05. Its other rules stay.
- [SEC-admission-by-client-certificate §37](SEC-admission-by-client-certificate.md) reads "Each
  signature is one `C_Sign` with `CKM_ECDSA`". That holds for every token key. No ML-DSA key is on
  the token.
- [SEC-bootstrap-certificates-and-enrolment §6](SEC-bootstrap-certificates-and-enrolment.md)
  reads "`server-ca.pem` is the trust anchor". It may hold the classical and the ML-DSA server CA.
  Its origin in the offline directory stays.
- [SEC-bootstrap-certificates-and-enrolment §9](SEC-bootstrap-certificates-and-enrolment.md)
  decides the pending queue for enrolment connections. It reads "The Server admits an enrolment
  connection only while the window is open" and "On rejection the Server answers the CSR
  `BadRequest` and closes the connection". The queue also holds the moves of clause 14, which
  arrive from members on their own connections, outside a window too. A rejected move closes no
  connection. The moves of one Host hold at most one entry, beside the share per bootstrap
  certificate. The overall bound of 1024 stays.
- [SEC-bootstrap-certificates-and-enrolment §10](SEC-bootstrap-certificates-and-enrolment.md)
  reads "Renewal by an Agent that holds a certificate from the client CA stays automatic … and
  never enters the queue". A move of clause 14 that is not signed at once is the exception.
  `GET /api/v1/enrolments` and the Enrolments tab show its fields of clause 14. An enrolment's
  entry gains the `kind` `enrolment` and keeps its fields. The routes that decide an entry stay.
- [SEC-bootstrap-certificates-and-enrolment §11](SEC-bootstrap-certificates-and-enrolment.md)
  reads "A certificate an operator provisioned without one is given a host derived from its
  issuer and serial when it is first renewed". A certificate the register does not hold gets
  that derived Host at its first renewal whether or not its SAN names one, in every build. The
  human chose this on 2026-12-05. A move to ML-DSA from a chain rooted in such a certificate
  waits for an operator (clause 14).
- [SRV-state-stores-contract-pair §8](SRV-state-stores-contract-pair.md) reads "When the window
  closes … Every pending request expires". A pending move outlives the window and expires as
  clause 14 decides. Its entry is persisted with its `kind`, the renewed certificate and that
  certificate's end, in `data_dir/enrolment.json` and in the PostgreSQL table. The table's
  migration names the release before as the oldest Server that understands it
  ([SRV-instance-opens-chosen-planes §16](SRV-instance-opens-chosen-planes.md)). The window and
  the enrolment entries stay as they are.
- [SEC-bootstrap-certificates-and-enrolment §13](SEC-bootstrap-certificates-and-enrolment.md)
  names the issuance crates. `x509-cert` and `ml-dsa` join them for ML-DSA. The others stay.
- [OPS-operator-program-fleetctl §5](OPS-operator-program-fleetctl.md) reads "Every key is ECDSA
  P-256". The ML-DSA keys of clause 4 are ML-DSA-65. Every other key stays ECDSA P-256.
- [OPS-operator-program-fleetctl §6](OPS-operator-program-fleetctl.md) reads "Four commands
  make" and "That function reads the first certificate each program reads from the file". Two
  more commands make files: `add-ml-dsa` and `retire-classical-client-ca` (clauses 18 and 19).
  For a CA file the function reads every certificate in it, so a bundle's second CA is watched
  too. One rule for both programs stays.
- [OPS-operator-program-fleetctl §7](OPS-operator-program-fleetctl.md),
  [OPS-operator-program-fleetctl §8](OPS-operator-program-fleetctl.md),
  [OPS-operator-program-fleetctl §9](OPS-operator-program-fleetctl.md) and
  [OPS-operator-program-fleetctl §11](OPS-operator-program-fleetctl.md) name the files, the
  three CAs, and `token-init`'s rule "It writes no key to a file". They gain the ML-DSA files and
  CAs of clauses 16 to 18. `token-init --ml-dsa` writes the ML-DSA client CA's key to a file. The
  split between the directories and the other files stay.
- [OPS-operator-program-fleetctl §13](OPS-operator-program-fleetctl.md) decides the lifetimes.
  They hold for the ML-DSA CAs and certificates as for their classical twins (clause 4).
- [OPS-operator-program-fleetctl §16](OPS-operator-program-fleetctl.md) reads "The secrets left
  on the Server's host are the PIN file and the TLS listener's key". The ML-DSA client CA's key
  file and the ML-DSA listener's key join them. The rest of the clause stays.
- [OPS-operator-program-fleetctl §21](OPS-operator-program-fleetctl.md) decides what the Server
  watches. It gains the ML-DSA files and every CA of a bundle.
- [OPS-operator-program-fleetctl §22](OPS-operator-program-fleetctl.md) reads "Each exits `0`
  when no certificate is ending …, `1` when one is, and `2` when one has ended". `server pki
  status` also prints the register's summary of clause 19. A Host still on a classical
  certificate changes no exit code. A store it cannot read makes it exit `1` at least, the code
  of an ending certificate. The codes for the certificates' ends stay.
- [CLT-modes-and-gateway §4](CLT-modes-and-gateway.md) is the table of `[gateway]`.
  `[gateway.tls]` gains an ML-DSA pair (clause 7). The other keys stay.
- [CLT-modes-and-gateway §11](CLT-modes-and-gateway.md) reads "The handshake requires a client
  certificate that chains to `client_ca_file`". The downstream listener chooses its chain and
  verifies ML-DSA-65 (clauses 9 and 10). The Gateway holds no policy of its own, as before.
- [CLT-modes-and-gateway §18](CLT-modes-and-gateway.md) reads "The Server accepts the proof only
  when the certificate meets all of these" and "The Server then issues the new certificate to
  that certificate's host". Its key may be ML-DSA-65. When the register holds the certificate's
  issuer and serial, the certificate must also carry the key the register holds, or the renewal
  is refused. The Host is then the register entry's, not the one the certificate names. It also
  reads "A CSR without a renewal proof … renews the certificate its connection presented, and its
  host". For a certificate the register does not hold, the Host is the one derived from its
  issuer and serial, never the one its SAN names. A move follows clause 14. The human chose this
  on 2026-12-05, for every build. The proof's form stays.
- [SEC-admission-by-client-certificate §41](SEC-admission-by-client-certificate.md) reads
  "Instances on several hosts need a network HSM, or no CA key on the Server at all, the
  certificates then being issued outside it". Such a certificate is not in the register. Its
  first renewal by the Server lands under the Host derived from its issuer and serial, whatever
  Host its SAN names. The human chose this on 2026-12-05. The clause's other rules stay.
- [SRV-state-stores-contract-pair §9](SRV-state-stores-contract-pair.md) reads "The predecessor
  is the certificate the CSR's renewal proof names". The register names a registered certificate
  as a predecessor only when the renewed certificate carries the key the entry holds. A new
  entry's Host and subject values come from the predecessor's entry. The human chose this on
  2026-12-05. The register's fields and its other rules stay.
- [SEC-bootstrap-certificates-and-enrolment §12](SEC-bootstrap-certificates-and-enrolment.md)
  reads "A renewal … copies the six attributes from the certificate it renews, and only from it".
  For a certificate the register holds, the attributes come from its register entry. They stay
  unchanged across a renewal.
- [PKG-signatures-hybrid-ml-dsa §5](PKG-signatures-hybrid-ml-dsa.md) reads "`opamp-fleetctl pki
  init --ml-dsa` makes the ML-DSA-65 key pair as it makes the Ed25519 one". The flag now also
  makes the ML-DSA CAs and server certificate (clause 16). The package key it makes stays.
- [PKG-signatures-hybrid-ml-dsa §14](PKG-signatures-hybrid-ml-dsa.md) decides what the feature
  brings, and reads "A Gateway relays bytes and needs no feature". The feature also brings the
  certificates of this record, and a Gateway with an ML-DSA pair needs it (clause 7). A Gateway
  without the pair still needs none.

## Decision

We will authenticate both ends of the Agent plane with pure ML-DSA-65 chains beside classical
ones, and let the operator retire the classical client CA.

### The algorithm

1. **ML-DSA-65 alone.**
   - Every ML-DSA key this project makes is ML-DSA-65 of FIPS 204. That covers the CAs, the
     server and host certificates, and the CertificateVerify of a handshake.
   - Every verifier takes ML-DSA-65 alone. A certificate, a request, a proof or a
     CertificateVerify with ML-DSA-44 or ML-DSA-87 is refused.
   - ML-DSA is the pure variant with an empty context. A signature is hedged with randomness from
     `ring`'s system random source.
   - A certificate and a request name the algorithm by the identifier of RFC 9881, with absent
     parameters.
   - A TLS 1.3 handshake names it by the codepoint `0x0905` of the IETF draft for ML-DSA in TLS.
2. **A chain is pure.**
   - An ML-DSA CA certifies ML-DSA-65 keys alone. A classical CA certifies classical keys alone.
   - No CA certifies another CA. No certificate carries a composite or a second signature.
   - The authentication of a connection over an ML-DSA chain rests on ML-DSA alone. Its
     confidentiality rests on the hybrid key exchange of
     [SEC-key-exchange-hybrid-ml-kem](SEC-key-exchange-hybrid-ml-kem.md).
3. **The code is `ml-dsa`, `x509-cert` and rustls' public traits, on `ring`.**
   - `opamp::tls::provider()` adds a `SignatureVerificationAlgorithm` for ML-DSA-65 to the
     algorithms of `ring`, mapped to `0x0905`.
   - Its `KeyProvider` loads an ML-DSA-65 PKCS#8 key in the `seed` form into a signing key. Every
     other key goes to `ring`'s key provider.
   - So every configuration built from `provider()` verifies and signs ML-DSA-65. That includes
     every reqwest client of a process that installed it.
   - The `post-quantum` feature of `opamp` adds `ml-dsa`. That of `fleet-core` adds `ml-dsa` and
     `x509-cert`. `opamp` takes `x509-cert` for its tests alone.
   - `x509-cert` builds every ML-DSA certificate and reads every ML-DSA CSR. `rcgen` keeps the
     classical ones.
   - An ML-DSA private key, its seed and its PEM are held in buffers wiped on drop
     ([SEC-secrets-wiped-client-copies-locked](SEC-secrets-wiped-client-copies-locked.md)).
   - Only a build with `post-quantum` carries this code. A default build carries no ML-DSA code
     and verifies and signs as today. The release artifacts are built with the feature
     ([PKG-signatures-hybrid-ml-dsa §14](PKG-signatures-hybrid-ml-dsa.md)).
   - `deny.toml` keeps refusing `aws-lc-rs` and `aws-lc-sys`. No C enters the build.

### The CAs and their files

4. **Two ML-DSA CAs stand beside the classical ones, and the bootstrap CA stays classical.**
   - The ML-DSA server CA is `CN=<product> ML-DSA Server CA`. Its key stays offline with the
     operator, as the classical server CA's does.
   - The ML-DSA client CA is `CN=<product> ML-DSA Client CA`. The Server signs host
     certificates with it.
   - The bootstrap CA, the bootstrap certificates, their PKCS#12 files and the bootstrap proof
     stay classical.
   - The ML-DSA CAs, the ML-DSA server certificates and the ML-DSA host certificates live as their
     classical twins do ([OPS-operator-program-fleetctl §13](OPS-operator-program-fleetctl.md)).
   - The Server and a Gateway refuse at startup an ML-DSA CA in `client_ca_file` that shares its
     subject with a classical CA there. The refusal names the file.
   - The revocation list names a certificate by its issuer's name, and an ML-DSA CA must stay its
     own authority. Two classical CAs of one subject stay allowed, as the move to new CA keys
     needs them
     ([SEC-admission-by-client-certificate §40](SEC-admission-by-client-certificate.md)).
5. **An ML-DSA CA key is a file.**
   - The key of the ML-DSA client CA is a PKCS#8 PEM file in the `seed` form.
   - No setting names an ML-DSA key by a label on the `[pkcs11]` token.
   - The classical client CA and the bootstrap CA may stay on the token
     ([SEC-admission-by-client-certificate §36](SEC-admission-by-client-certificate.md)).
6. **`server.toml` names the ML-DSA material beside the classical.**
   - `[tls] cert_file_ml_dsa` and `key_file_ml_dsa`, both or neither, are the Agent plane's
     ML-DSA chain and key. The Operator plane never serves them.
   - `[client_ca] cert_file_ml_dsa` and `key_file_ml_dsa`, both or neither, are the ML-DSA client
     CA. `validity_days` holds for both CAs.
   - `[client_ca]` names a classical key (`key_file` or `key_label`, as today), the ML-DSA pair,
     or both. It names at least one.
   - `[tls] client_ca_file` holds every client CA the handshake trusts, the ML-DSA one included.
   - The Server refuses at startup, naming the keys:
     - an ML-DSA pair whose key is not ML-DSA-65, or whose certificate the key does not match;
     - `[tls] cert_file_ml_dsa` while `client_ca_file` holds no ML-DSA CA, as a Gateway refuses
       its pair (clause 7);
     - `[tls] cert_file_ml_dsa` while `[client_ca]` is set without its ML-DSA pair. A Server
       that serves the ML-DSA chain also signs ML-DSA requests. A Gateway signs nothing, so it
       has no such refusal;
     - while `[client_ca]` names its ML-DSA pair, a CA it signs with that `client_ca_file` does
       not hold. A configuration without an ML-DSA pair starts as today;
     - any `_ml_dsa` key in a build without the feature, naming the feature.
7. **`supervisor.toml` names a Gateway's ML-DSA pair, and nothing new for a Client.**
   - `[gateway.tls] cert_file_ml_dsa` and `key_file_ml_dsa`, both or neither, are the Gateway's
     downstream ML-DSA chain and key.
   - The Gateway refuses at startup, naming the keys:
     - an ML-DSA pair whose key is not ML-DSA-65, or whose certificate the key does not match;
     - the pair while its `client_ca_file` holds no ML-DSA CA;
     - the pair in a build without the feature.
   - A Client's `[tls] ca_file` may hold the ML-DSA server CA beside the classical one. No other
     key changes.
8. **Revocation is unchanged.**
   - The authority `client` covers every CA of `client_ca_file`, the ML-DSA one included
     ([SEC-admission-by-client-certificate §27](SEC-admission-by-client-certificate.md)).
   - The Gateways' list names each certificate by the hash of its issuer's name and its serial,
     whichever kind it is.

### The handshake

9. **A listener chooses its chain by the `certificate_authorities` extension.**
   - A listener with an ML-DSA pair is the Server's Agent plane or a Gateway's downstream
     endpoint.
   - It presents the ML-DSA chain to a peer whose ClientHello names the CA that issued that chain
     in `certificate_authorities` and offers `0x0905`.
   - It presents the classical chain to every other peer.
   - The offered signature schemes alone never choose the ML-DSA chain. A foreign stack that
     offers ML-DSA without holding this fleet's anchor therefore still gets a chain it can verify.
10. **A listener verifies both kinds of client certificate.**
    - Its roots are every CA of `client_ca_file`, and the bootstrap CA where one is set.
    - Its CertificateRequest offers `0x0905` beside the classical schemes, and names its roots.
    - A connection is a member's when a CA of `client_ca_file` issued its certificate directly,
      as [SEC-admission-by-client-certificate §6](SEC-admission-by-client-certificate.md) and
      [SEC-admission-by-client-certificate §17](SEC-admission-by-client-certificate.md) decide.
      The check verifies ML-DSA-65 signatures as it verifies classical ones.
11. **A Client with an ML-DSA anchor accepts only an ML-DSA chain from its Server.**
    - The rule covers these connections a Client or a Gateway verifies against `[tls] ca_file`:
      - OpAMP on both transports, to the endpoint in force and to every candidate endpoint of a
        connection-settings offer;
      - a package download or a fetch of the floors from the Server's origin, the scheme, host and
        port of the endpoint in force
        ([SEC-admission-by-client-certificate §18](SEC-admission-by-client-certificate.md));
      - a Gateway's fetches from the Server for its package cache, of the revocation list and of
        the floors.
    - On such a connection, a Client whose `[tls] ca_file` holds an ML-DSA CA does three things:
      - it names that file's ML-DSA CAs in `certificate_authorities`;
      - it offers `0x0905` alone;
      - it accepts only a chain that ends at an ML-DSA anchor and is signed with ML-DSA-65
        throughout.
    - Two connections verified against the same file are exempt and offer and accept what they do
      today:
      - the Client's own telemetry, which only sends outward;
      - a package download from another origin, a third-party mirror. The package's own hybrid
        signatures protect what it fetches
        ([PKG-signatures-hybrid-ml-dsa](PKG-signatures-hybrid-ml-dsa.md)).
    - A Client without an ML-DSA anchor offers and accepts what it does today.
    - A connection verified against another CA, or against the built-in roots, offers and accepts
      what it does today.
    - A Client with an ML-DSA anchor therefore cannot reach a Server or Gateway that serves the
      classical chain alone. The Server takes its ML-DSA pair first, then each Gateway, then the
      hosts take the anchor.
    - A Client built without the feature offers and accepts the classical chain alone, whatever
      its file holds.
12. **A Client presents the one identity it holds.**
    - The issued pair stays one certificate and one key in the state directory
      ([SEC-admission-by-client-certificate §7](SEC-admission-by-client-certificate.md)). It is
      classical or ML-DSA-65, and the Client presents it to a listener of either kind.
    - A Client that holds an ML-DSA pair it cannot load refuses to start. The message names the
      pair and, in a build without the feature, the feature.
    - A self-update to a build that cannot load the pair so fails its start, and its probation
      rolls it back ([CLT-self-update-one-lifecycle](CLT-self-update-one-lifecycle.md)).

### Moving a host

13. **A Client moves at its next ordinary renewal once its trust file holds an ML-DSA anchor.**
    - A Client built with the feature makes an ML-DSA-65 key for its next request when an
      ML-DSA CA is in its trust.
    - That trust is the one it loaded for the connection the request travels on. The same trust
      decides clause 11 on that connection.
    - That covers its first request at enrolment and every renewal. Without such a CA it makes a
      classical key, as today.
    - An installed host takes the anchor in the copy of `server-ca.pem` its install wrote beside
      its configuration. An edit of that copy, or `service config`, followed by a restart, moves
      it.
    - It does not renew early for this. It asks at two thirds of the life
      ([SEC-admission-by-client-certificate §10](SEC-admission-by-client-certificate.md)).
    - The key in force signs the renewal proof, classical or ML-DSA-65
      ([CLT-modes-and-gateway §18](CLT-modes-and-gateway.md)).
    - The Client proves the new certificate by connecting with it before it replaces the old one.
      On failure the old one stays in force, and the Client reports the offer `FAILED`.
    - Its log and the fingerprint the pending queue lists name the key as they do today. The
      fingerprint is the SHA-256 of the public key.
14. **The Server signs by key kind, and a Host moves at once only once, from an approved
    enrolment.**
    - The Gateway exception of [CLT-modes-and-gateway §18](CLT-modes-and-gateway.md) comes first.
      Through a Gateway, a request without a renewal or bootstrap proof is answered `BadRequest`.
    - The Server signs a request for an ML-DSA-65 key with the ML-DSA client CA. It signs a
      request for a classical key with the classical client CA.
    - It answers `BadRequest` to a request whose kind has no CA configured, naming the missing
      CA, and signs nothing. It answers `BadRequest` to a request for any other ML-DSA key.
    - It verifies the self-signature of an ML-DSA request with ML-DSA-65.
    - It verifies a renewal proof with the key of the proof's certificate, ML-DSA-65 included. A
      renewal proof's certificate may come from any CA of `client_ca_file`, of either kind.
    - A bootstrap proof stays classical, as its certificate is (clause 4).
    - The certificate an ML-DSA request renews is the proof's, or the connection's for a request
      without a proof. The Server looks it up in its register of signed certificates by issuer,
      serial and the SHA-256 of its public key
      ([SRV-state-stores-contract-pair §9](SRV-state-stores-contract-pair.md)).
    - Every renewal follows three rules, classical ones included and in every build:
      - a renewal whose renewed certificate's issuer and serial the register holds with another
        key fingerprint is refused with `BadRequest`, and nothing is signed;
      - a renewal of a certificate the register holds takes its Host and subject values from that
        register entry, never from the certificate;
      - a renewal of a certificate the register does not hold takes the Host derived from its
        issuer and serial, never the Host its SAN names. A minted certificate that
        names a real Host therefore neither lands under it nor counts toward its bound of three
        valid certificates
        ([SEC-bootstrap-certificates-and-enrolment §11](SEC-bootstrap-certificates-and-enrolment.md)).
    - An ML-DSA request that renews an ML-DSA certificate is a renewal. The Server signs it at
      once when the register holds that certificate. Otherwise it answers `BadRequest` and signs
      nothing.
    - A **move** is an ML-DSA request that renews a classical certificate. The Server signs a move
      at once when all of these hold:
      - the register holds the renewed certificate;
      - its chain of predecessors in the register goes back to an enrolment an operator approved,
        the root of the chain of
        [SRV-state-stores-contract-pair §9](SRV-state-stores-contract-pair.md);
      - the register holds no ML-DSA certificate of that Host, and no move of it waits;
      - every other rule of signing holds.
    - Every other move waits in the pending queue for an operator. These are:
      - a move from a certificate the register does not hold;
      - a move from a chain rooted in a certificate the Server did not sign, such as one an
        operator provisioned. Its first move waits once for an approval;
      - every further move of a Host that has moved, or whose move waits.
    - A pending move is filed under a Host:
      - a further move of a Host whose chain is rooted in an approved enrolment, under that Host;
      - any other move, under the Host derived from the issuer and serial of its chain's root
        ([SEC-bootstrap-certificates-and-enrolment §11](SEC-bootstrap-certificates-and-enrolment.md)),
        never under the Host a certificate names. For a certificate the register does not hold,
        the root is that certificate.
    - Such a move does not count toward the check of a Host whose chain is rooted in an approved
      enrolment. So a holder of the classical client CA's key can neither block nor replace that
      Host's move.
    - A Host holds one entry, and a newer move of it replaces the older one. An approval or a
      rejection of a replaced entry is answered `404`.
    - It waits whether or not an enrolment window is open, and counts toward the queue's overall
      bound.
    - It expires when the certificate it renews ends, is revoked, or no longer chains to a CA of
      `client_ca_file`. It also expires when a newer move replaces it.
    - An approval checks again that the renewed certificate is valid, not revoked, and issued by a
      CA of `client_ca_file`. It then signs with the ML-DSA client CA and carries the host and
      subject values a renewal carries.
    - `GET /api/v1/enrolments` and the Enrolments tab list a pending move with these fields:
      - the `kind` `move`, where an enrolment's entry carries the `kind` `enrolment`;
      - `renews_serial` and `renews_fingerprint`, the serial and the SHA-256 of the renewed
        certificate, and `renews_not_after_ms`, its end;
      - the Host, and the subject values the approval carries;
      - the request's own key fingerprint, as for an enrolment.
    - A move carries no `bootstrap_serial` and no `bootstrap_fingerprint`.
    - The audit names an approval `enrolment.approved` and a rejection `enrolment.rejected`, each
      with its `kind`.
    - The Server answers a rejected move `BadRequest` on that request. It does not close the
      member's connection, and the member keeps its certificate.
    - A Client re-sends the same request and keeps its pending key while its move waits. After a
      rejection it drops the pending key and makes a new one no sooner than its next renewal
      check.
    - Every other rule of signing stands. That covers the claims, the carried subject values, the
      leaf's shape, the random serial, the host's SAN and the audit
      ([SEC-admission-by-client-certificate](SEC-admission-by-client-certificate.md),
      [SEC-bootstrap-certificates-and-enrolment §11](SEC-bootstrap-certificates-and-enrolment.md)).
15. **A Gateway moves on both legs.**
    - Upstream it is a Client (clauses 11 to 13).
    - Downstream it chooses its chain and verifies its peers as clauses 9 and 10 decide. It tells
      a member from an enrolling peer over ML-DSA CAs as over classical ones.
    - It refuses what the Server revoked, as today.

### The operator program

16. **`pki init --ml-dsa` makes the ML-DSA certificates too.**
    - The flag already makes the ML-DSA package key
      ([PKG-signatures-hybrid-ml-dsa](PKG-signatures-hybrid-ml-dsa.md)). It now also makes the
      ML-DSA server CA, the ML-DSA client CA and the ML-DSA server certificate.
    - An ML-DSA file is named as its classical twin with `-ml-dsa` before the extension, such as
      `client-ca-ml-dsa.pem` and `client-ca-ml-dsa-key.pem`.
    - `server-ca.pem` holds both server CAs, the classical one first. `client-cas.pem` in
      `--server-dir` holds both client CAs and is the fragment's `client_ca_file`.
    - The fragments name the `_ml_dsa` keys of clauses 6 and 7.
    - With `--ca-keys-on-token`, `init` makes no client CA. `pki token-init --ml-dsa` then makes
      the classical client CA on the token and the ML-DSA client CA as files in `--out`. It also
      writes `client-cas.pem` there, and its fragment names the files.
    - Without the flag, `init` and `token-init` make what they make today.
17. **`pki server-cert --ml-dsa` signs an ML-DSA server certificate** with the ML-DSA server CA,
    for the Server or for a Gateway, as
    [OPS-operator-program-fleetctl §11](OPS-operator-program-fleetctl.md) decides for the
    classical one.
18. **`pki add-ml-dsa` adds the ML-DSA set to an existing fleet.**
    - It makes the ML-DSA server CA in the offline directory, and the ML-DSA client CA and the
      ML-DSA server certificate for the Server host.
    - It writes `server-cas.pem` and `client-cas.pem`, each with the existing CAs and the new one,
      and the fragments that name them.
    - It overwrites nothing
      ([OPS-operator-program-fleetctl §15](OPS-operator-program-fleetctl.md)).
    - A host takes `server-cas.pem` as its `server-ca.pem`, by an edit or a reinstall (clause 13).
19. **The operator retires the classical client CA, and nothing retires it automatically.**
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
      approves the move whose key fingerprint the real host logged (clause 13).
    - It says that a certificate the Server did not sign, such as one an operator provisioned, is
      not in the register and not counted.
    - A Host still on a classical certificate, and a pending move, change no exit code. They are
      states of the move, not endings.
    - When the store cannot be read, it still prints the certificates' ends and warns naming the
      store. It then exits `1` at least, as an ending certificate does
      ([OPS-operator-program-fleetctl §22](OPS-operator-program-fleetctl.md)).
    - `opamp-fleetctl pki retire-classical-client-ca` writes a client CA file without the
      classical client CAs, and a fragment of `[client_ca]` without the classical key. It
      overwrites nothing.
    - The operator names that file in the Server's `[tls] client_ca_file` and in every Gateway's
      `[gateway.tls] client_ca_file`, and removes the classical key from `[client_ca]`.
    - From then on a classical client certificate fails the handshake, and a classical request
      is answered `BadRequest` (clause 14).
    - A foreign agent without an ML-DSA certificate then loses access. A foreign agent keeps it
      only when it moved before, by an ML-DSA-65 request the Server signed. Whether a Go agent
      can make one was not checked.
    - Putting the classical CA back reverses the retirement.

### What stays open, and the cost

20. **The classical CAs and the Operator plane stay doors.**
    - Until the operator retires the classical client CA, an adversary with a quantum computer
      can recover its key and mint member certificates. Admission is membership alone, so such a
      certificate opens the fleet.
    - A certificate so minted cannot move to ML-DSA unseen:
      - one with a serial the register does not hold roots a chain of its own, even after a
        classical renewal the Server signs at once. Its move waits for an operator under a Host of
        its own (clause 14);
      - one with an issuer and serial the register holds is a twin under the adversary's key. It
        is refused at its first renewal, so no chain inherits the real certificate's root.
    - A twin renewed before this release, if any, stays in the register as it was entered. Its
      chain keeps the root it inherited. Nothing in this record finds it.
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
      ([SEC-bootstrap-certificates-and-enrolment §9](SEC-bootstrap-certificates-and-enrolment.md)).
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
21. **The handshake grows, and no bound changes.**
    - An ML-DSA-65 certificate is about 5.5 KB, and a CertificateVerify 3 309 bytes.
    - A mutual handshake over ML-DSA chains carries about 17 KB more than a classical one.
    - It costs an ML-DSA signature and two verifications on each side.
    - A renewal request carries its predecessor's certificate and an ML-DSA-65 signature in its
      proof, about 24 KB as PEM.
    - No bound of
      [SEC-tls13-bounded-input-capped-waits](SEC-tls13-bounded-input-capped-waits.md) and no bound
      of the pending queue changes.

**Out of scope:**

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

- **Composite certificates (RFC 10073), an ML-DSA and a classical signature in one.** A defect in
  either algorithm would leave the other standing. TLS has no codepoints for a composite yet, and
  neither rustls nor webpki reads one. The human chose pure chains now and composite as a
  follow-up.
- **Cross-signing the ML-DSA CA with the classical one.** One anchor would serve both kinds of
  peer. The chain would end in a classical signature, so a quantum computer could still forge it.
  Not pure.
- **One client CA, moved to ML-DSA by the rotation of
  [SEC-admission-by-client-certificate §40](SEC-admission-by-client-certificate.md).** It would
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
- **ML-DSA-87 for the CAs.** Category 5, the level CNSA 2.0 asks for. It adds about 1.3 KB to
  every certificate. Nothing in the specification asks for category 5. The human chose
  ML-DSA-65 everywhere.
- **ML-DSA CA keys on the token, or waiting for a token that holds them.** A file is weaker than
  a token. Waiting would hold back the whole step for one key. The human chose files.
- **ML-DSA bootstrap certificates.** The PKCS#12 path and the install would have to carry ML-DSA
  keys. A bootstrap certificate opens nothing without an operator's approval and lives at most
  90 days. The human kept it classical.
- **Shorter lifetimes for the ML-DSA certificates.** The risk of a young crate lies in its code,
  which an update fixes, not in the age of a key. The human kept the lifetimes.
- **`rcgen` for ML-DSA.** It signs ML-DSA only with `aws-lc-rs`, and it cannot read an ML-DSA
  CSR.
- **`aws-lc-rs` as the provider.** rustls and webpki ship ML-DSA with it. It brings AWS-LC's C
  and its build tools, which
  [SEC-tls13-bounded-input-capped-waits](SEC-tls13-bounded-input-capped-waits.md) keeps out.
- **Waiting until rustls and webpki ship ML-DSA without `aws-lc-rs`.** No code of this project's
  own. Every certificate until then stays forgeable by a quantum computer. The human chose to act.
- **Every certificate through `x509-cert`, `rcgen` dropped.** One issuance path. It rewrites the
  classical path, which works and is tested, in the same change. Left for later.
- **An automatic retirement once no Host holds a classical certificate.** No step to forget. A
  foreign agent that has not connected for a while would lose access without an operator's
  decision. The human kept it an operator's step.
- **Superseding the narrowed records.** Each successor would restate dozens of clauses to change
  a few. The human chose to narrow them and to consolidate at the next normalization.

## Sources / Prior art

- FIPS 204,
  [Module-Lattice-Based Digital Signature Standard](https://csrc.nist.gov/pubs/fips/204/final)
  (NIST, August 2024): the parameter sets, the sizes, the pure variant and the context. Recalled
  from [PKG-signatures-hybrid-ml-dsa](PKG-signatures-hybrid-ml-dsa.md), not reread.
- RFC 9881, *Algorithm Identifiers for ML-DSA in the Internet X.509 PKI*: the identifiers and
  the private key forms. Named by an earlier agent session. Its content was read through
  `rustls-pki-types` 1.15.1 and `ml-dsa` 0.1.2, not in the RFC.
- IETF draft *ML-DSA in TLS 1.3* (`draft-ietf-tls-mldsa`): the codepoint `0x0905`, as rustls
  0.23.46 names it and cites the draft in `enums.rs`.
- [RFC 8446, section 4.2.4](https://www.rfc-editor.org/rfc/rfc8446.html#section-4.2.4): the
  `certificate_authorities` extension. Recalled, and its use read in the rustls source.
- RFC 10073, composite ML-DSA: named by an earlier agent session, not reread.
- rustls 0.23.46, read in the local cargo registry: `enums.rs`, `verify.rs`
  (`root_hint_subjects`), `client/hs.rs` (the extension sent), `server/server_conn.rs`
  (`ClientHello::certificate_authorities` and `signature_schemes`), the `KeyProvider` of
  `crypto/ring/mod.rs`, and the ML-DSA wiring of `crypto/aws_lc_rs/`.
- rustls issue #3214 on `signature_algorithms_cert`: found by an earlier agent session, not
  reread.
- `rustls-pki-types` 1.15.1, `alg_id.rs`: `ML_DSA_65`. Read in the local cargo registry.
- `rustls-webpki` 0.103.16, `lib.rs`: the ML-DSA verifiers under `aws-lc-rs` alone. Read in the
  local cargo registry.
- `rcgen` 0.14.10, `sign_algo.rs` and `csr.rs`: ML-DSA under `aws_lc_rs` alone, and the CSR
  reader's signature check. Read in the local cargo registry.
- `ml-dsa` 0.1.2, `pkcs8.rs`: the PKCS#8 `seed` form, and the `SignatureAlgorithmIdentifier`
  impls `x509-cert` uses. Read in the local cargo registry.
- `x509-cert` 0.3.0 `Cargo.toml`: its `builder` feature. Read in the local cargo registry.
- reqwest 0.13.5, `async_impl/client.rs` and `tls.rs`: the process provider,
  `with_client_auth_cert`, and `use_preconfigured_tls`. Read in the local cargo registry.
- [CVE-2026-24850](https://nvd.nist.gov/vuln/detail/CVE-2026-24850): duplicate hint indices
  accepted in `ml-dsa`'s verification, as
  [PKG-signatures-hybrid-ml-dsa](PKG-signatures-hybrid-ml-dsa.md) cites it.
- Go 1.27 and ML-DSA in `crypto/x509` and `crypto/tls`: found by an earlier agent session, not
  reread.
- CNSA 2.0 and its ML-DSA-87: recalled, not reread for this record.
- [`docs/HARDENING.md`](../HARDENING.md), **H20**: the three steps and their cost.
- The code read for this record: the client CA, the listener material and the CSR flow of the
  Server, the Client's CSR, renewal, trust and the copy of `server-ca.pem` its install writes,
  the Gateway's admission and fetches, `opamp::tls`, and the `pki` commands.

## Consequences

- Positive: between this project's Client, Gateway and Server, a connection over ML-DSA chains
  cannot be impersonated by a quantum computer from either end, once the classical client CA is
  retired (G-17). Q-1 is served on the Agent plane alone: an operator's credential taken over the
  classical Operator plane still admits a host (clause 20).
- Positive: no correct peer breaks. A foreign agent, a Client without the anchor, and a build
  without the feature see the classical chain as today.
- Positive: a host moves without a step of its own beyond its trust file, at a renewal it makes
  anyway, and a failed move leaves the old certificate in force.
- Negative: authentication over an ML-DSA chain rests on ML-DSA alone, in the young `ml-dsa`
  crate. It has never been independently audited, and its verification accepted signatures it
  had to refuse in its first year (CVE-2026-24850). The human accepted this.
- Negative: until the operator retires the classical client CA, a quantum adversary can mint
  member certificates through it (clause 20). The classical server CA stays forgeable for every
  peer that still accepts it. The Operator plane's credentials can be taken, and with them an
  adversary admits itself after the retirement too.
- Negative: a Client's own telemetry and a third-party mirror still accept a classical chain. A
  forged one can read the telemetry or serve a package, which the package's hybrid signatures
  then refuse.
- Negative: retiring the classical client CA locks out every foreign agent without an ML-DSA
  certificate.
- Negative: a host given the ML-DSA anchor before its Server and Gateway serve the ML-DSA chain
  cannot connect. The order of the move is the operator's.
- Negative: rolling the Server back to a release without these keys cuts off every host that
  holds the anchor, and strands every host that holds an ML-DSA certificate until it enrols
  again.
- Negative: today's classical renewal changes in every build, the default one included. A
  renewal of a registered certificate under another key is refused, and the Host and subject
  values come from the register. A renewal of a certificate the register does not hold lands
  under the Host derived from its issuer and serial. An offline-provisioned or externally
  issued certificate that names a Host in its SAN therefore lands under a new Host after its
  first renewal, a new entry in the fleet view. A Gateway on such a certificate leaves its mark
  behind with the old Host and admits nobody until an operator marks the new one. Its connection
  still counts as a Gateway's while it presents the old certificate, so a request without a proof
  over it stays refused. A Client of this project renews with its own key
  and is not affected; a twin minted with a recovered classical CA key is.
- Negative: a move from a chain the Server did not root in an approved enrolment, and every
  further move of a Host, wait for an operator. Minted certificates can fill the queue. A
  provisioned host whose certificate ends while its move waits is cut off. `server pki status`
  does not count certificates the Server did not sign.
- Negative: a mutual handshake over ML-DSA chains carries about 17 KB more and costs more
  computation, which counts against a reconnect storm. The speed of RustCrypto's ML-DSA was not
  measured.
- Negative: the ML-DSA client CA's key is a file, where the classical one may sit on a token.
- Negative: the project holds its own ML-DSA verifier and signer for rustls, which a rustls
  update can break, and two issuance paths, `rcgen` and `x509-cert`.
- Negative: a key from another tool in the `expandedKey` or `both` form of RFC 9881 does not
  load.
- Follow-ups: post-quantum authentication of the Operator plane, once browsers offer it;
  rotating the ML-DSA client CA; composite certificates once TLS has codepoints for them; a
  Server-side pin per Host; retiring the classical server CA; ML-DSA keys on a token; moving to
  rustls' own ML-DSA once it ships one without `aws-lc-rs`; an interop check that a Go agent
  moves to an ML-DSA client certificate; consolidating the narrowed clauses at the next
  normalization; the H20
  entry, the manual and [`docs/CONFORMANCE.md`](../CONFORMANCE.md).

## Enforcement

Tests that will cite this record with `Verifies: SEC-agent-plane-ml-dsa-chains`:

- in `crates/opamp/src/tls/`, compiled with the feature:
  - that an ML-DSA-65 signature from a known key verifies, a tampered one does not, and an
    ML-DSA-44 or ML-DSA-87 key or signature is refused;
  - that the key provider loads an ML-DSA-65 PKCS#8 key and signs with `0x0905`;
  - that a listener with both chains presents the ML-DSA chain to a client that names its CA and
    offers `0x0905`;
  - that it presents the classical chain to a client that offers `0x0905` without naming its CA;
  - that a client and a listener with ML-DSA identities complete a mutual handshake over ML-DSA
    chains on both sides;
  - that a client with an ML-DSA anchor refuses a listener that serves the classical chain alone,
    on `wss://` and on `https://`;
  - that a client built without the feature and given an ML-DSA anchor connects over the
    classical chain;
  - that an ML-DSA key's buffers are wiped on drop;
- in `crates/opamp/src/tls.rs`, that a default build's `provider()` has no ML-DSA algorithm and
  loads no ML-DSA key;
- in `crates/fleet-core/`:
  - that a certificate an ML-DSA CA issued is recognised as its issue;
  - that a renewal proof signed with an ML-DSA-65 key verifies;
  - that an ML-DSA request is read and its self-signature checked;
- in `crates/fleet-server/src/ca.rs`:
  - that a request is signed by the CA of its key's kind;
  - that a request whose kind has no CA, or for an ML-DSA-44 or ML-DSA-87 key, is answered
    `BadRequest`;
- in `crates/fleet-server/src/fleet/approval.rs`, in both builds:
  - that a classical renewal of a twin is refused, and no move can follow from it. A twin holds
    an issuer and serial the register holds, under another key fingerprint;
  - that a renewal of a registered certificate takes its Host and subject values from the
    register, whatever the certificate names;
  - that a renewal of a certificate outside the register that names a registered Host lands under
    the Host derived from its issuer and serial;
  - that such a renewal does not count toward the named Host's bound;
- in `crates/fleet-server/src/fleet/approval.rs`, with the feature:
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
- in `crates/fleet-server/src/enrolment.rs` and the shared store contract tests:
  - that a newer move of a Host replaces the older entry, and an approval of the replaced id is
    answered `404`;
  - that a pending move outlives a window's close and expires with the certificate it renews;
  - that an entry keeps its `kind` and renewed certificate across a restart on either store;
- in `crates/fleet-server/src/config.rs` and `crates/fleet-agent/src/config/mod.rs`:
  - that each startup refusal of clauses 4, 6 and 7 holds;
  - that two classical CAs of one subject still start;
  - that the `_ml_dsa` keys fail the start of a build without the feature;
- in `crates/fleet-agent/src/connection/csr.rs`:
  - that a Client with an ML-DSA anchor makes an ML-DSA-65 key at its renewal;
  - that one without makes a classical key;
  - that an ML-DSA pair it cannot load fails its start;
- in `crates/fleet-agent/tests/certificate_renewal_e2e.rs`, that a Client renews from a classical
  certificate to an ML-DSA one and again to an ML-DSA one through the real Server;
- in `crates/fleet-agent/tests/packages_download.rs`, with a Client that holds an ML-DSA
  anchor:
  - that it downloads from the Server over the ML-DSA chain;
  - that it refuses a Server with the classical chain alone;
  - that it still downloads from a mirror with the classical chain;
- in `crates/fleet-agent/src/observability/telemetry.rs`, that the Client's own telemetry with an
  ML-DSA anchor still accepts a collector's classical chain;
- in `crates/fleet-agent/tests/gateway_e2e.rs`, that an Agent behind a Gateway moves on both legs;
- in `crates/fleet-agent/tests/gateway_package_cache.rs`, that a Gateway with the anchor fetches
  for its cache over the ML-DSA chain;
- in `crates/fleet-agent/tests/gateway_revocation_e2e.rs`, that a revoked ML-DSA certificate is
  refused by the Gateway, and that the Gateway refuses a classical certificate after the
  retirement;
- in `crates/fleet-agent/tests/interop_opamp_go.rs`, that the Go agent still connects over the
  classical chain;
- in `crates/fleet-server/tests/pki_cli.rs`, that `server pki status` names the Hosts that hold a
  classical certificate and keeps its exit code, and in `crates/fleet-tools/`, that
  `pki init --ml-dsa`, `pki token-init --ml-dsa`, `pki add-ml-dsa` and
  `pki retire-classical-client-ca` write their files and overwrite none;
- in `crates/fleet-server/tests/mutual_tls.rs`, that after the retirement a classical client
  certificate fails the handshake and a classical request is refused.

Fuzz targets, added with the code they read, read ML-DSA keys and signatures, requests,
certificates with their issuer check, and renewal proofs. `scripts/check-rust.sh` holds the
dependency graph of the default build to name no `ml-dsa`. `deny.toml` keeps refusing `aws-lc-rs`
and `aws-lc-sys`.
