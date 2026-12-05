# SEC-agent-plane-ml-dsa-chains: A build with `post-quantum` authenticates the Agent plane with pure ML-DSA-65 chains beside the classical ones, and the operator retires the classical client CA

- **Status:** 🟡 proposed
- **Date:** 2026-12-05
- **Deciders:** Markus Brigl
- **Applies to:** the signature verification algorithms, the key provider and the certificate choice of `opamp::tls` in `crates/opamp/src/tls.rs` and `crates/opamp/src/tls/`, the listener's identities in `crates/opamp/src/server/listen.rs` and the Client's trust and identity in `crates/opamp/src/client/connection.rs`, the reading and verification of certificates, CSRs and proofs in `crates/fleet-core/src/x509.rs`, `crates/fleet-core/src/x509/`, `crates/fleet-core/src/csr.rs` and `crates/fleet-core/src/renewal.rs`, the Server's listener material in `crates/fleet-server/src/tls.rs`, its signing CAs in `crates/fleet-server/src/ca.rs`, its `pki status` in `crates/fleet-server/src/pki.rs` and `crates/fleet-server/src/main.rs`, the `[tls]` and `[client_ca]` sections of `server.toml` and their parsing in `crates/fleet-server/src/config.rs`, the Client's key and CSR in `crates/fleet-agent/src/csr.rs` and its trust in `crates/fleet-agent/src/tls.rs`, the Gateway's downstream listener and admission in `crates/fleet-agent/src/gateway/mod.rs` and its `[gateway.tls]` section in `crates/fleet-agent/src/config.rs`, the `pki` commands in `crates/fleet-tools/src/pki.rs`, the `ml-dsa` dependency of `opamp` and the `x509-cert` dependency in `Cargo.toml`, the fuzz targets under `fuzz/` that read ML-DSA certificates and CSRs, and every document that tells an operator how a host or a Gateway moves to ML-DSA certificates or how the classical client CA is retired

## Context

[`docs/HARDENING.md`](../HARDENING.md) records **H20**: the link's cryptography moves to
post-quantum algorithms in three steps. The key exchange is taken
([SEC-key-exchange-hybrid-ml-kem](SEC-key-exchange-hybrid-ml-kem.md)), and so are the package
and floor signatures ([PKG-signatures-hybrid-ml-dsa](PKG-signatures-hybrid-ml-dsa.md)). This
record takes the third step: the certificates. A large quantum computer recovers an ECDSA private
key from its public key. Whoever holds such a computer can then sign as the client CA, and so
mint a member certificate, or as the server CA, and so stand in for the Server. Admission on the
Agent plane is membership alone
([SEC-admission-by-client-certificate §12](SEC-admission-by-client-certificate.md)). A forged
member certificate therefore opens the fleet. The specification puts security first (**Q-1**),
and **G-17** requires every connection to authenticate both ends.

The human decided the shape on 2026-12-05:

- This project's Clients, Gateways and Server must authenticate one another with ML-DSA. Foreign
  OpAMP agents keep the classical chain. The Operator plane keeps its classical certificate.
  Browsers are out of scope.
- A chain is pure ML-DSA-65, with the TLS 1.3 codepoints of the IETF draft for ML-DSA in TLS and
  the X.509 identifiers of RFC 9881. A composite signature waits until TLS has codepoints for one.
- The authentication of such a connection then rests on ML-DSA alone. No classical signature
  stands beside it. The human accepts that, and this record states it.
- The code is RustCrypto's `ml-dsa`, already in the workspace, and RustCrypto's `x509-cert`
  builder for issuing. Verification and signing plug into rustls through its public traits, on
  top of the `ring` provider. Everything is behind the Cargo feature `post-quantum`.
- No custom protocol extension, no `aws-lc-rs`, no new C.

Facts that shape the decision, read in the sources unless marked:

- **rustls and webpki ship ML-DSA only with `aws-lc-rs`.** rustls 0.23.46 names the schemes
  `ML_DSA_44`, `ML_DSA_65` and `ML_DSA_87` as `0x0904` to `0x0906`. `rustls-pki-types` 1.16
  names their algorithm identifiers. Only the `aws-lc-rs` provider wires them to code.
- **The traits are public.** A `CryptoProvider` takes its signature verification algorithms as a
  `WebPkiSupportedAlgorithms` and its key loading as a `KeyProvider`. A listener takes a
  `ResolvesServerCert`, a client a `ServerCertVerifier` and a `ResolvesClientCert`.
- **A client can name its trust anchors, and a listener can read them.** A `ServerCertVerifier`
  returns `root_hint_subjects`, which rustls sends as the `certificate_authorities` extension of
  RFC 8446, section 4.2.4. A listener reads it as `ClientHello::certificate_authorities()`.
  rustls does not expose `signature_algorithms_cert` to the listener (rustls issue #3214).
- **`rcgen` 0.14 signs ML-DSA only with `aws-lc-rs`, and cannot read an ML-DSA CSR.** The Server
  reads every CSR through `rcgen` today. `x509-cert` 0.3 builds certificates and requests from a
  signer of the RustCrypto `signature` traits. It shares `der` 0.8 and `spki` 0.8 with `ml-dsa`
  0.1.2 in `Cargo.lock`.
- **`ml-dsa` 0.1.2 writes and reads its PKCS#8 key in the `seed` form.** A key in the
  `expandedKey` or `both` form of RFC 9881 does not load.
- **reqwest builds from the process provider.** reqwest 0.13.5 takes
  `CryptoProvider::get_default()` for its verifier and for a client identity. It also takes a
  rustls configuration built elsewhere.
- **Trust anchors reach a host through its files alone.** A Client refuses offered TLS settings
  ([SEC-connection-settings-never-plaintext §8](SEC-connection-settings-never-plaintext.md)).
  The server CA reaches a host as `server-ca.pem` among the fleet's files
  ([SEC-bootstrap-certificates-and-enrolment §6](SEC-bootstrap-certificates-and-enrolment.md)).
- **The verifier of a client certificate is always this project's.** The Server and a Gateway
  verify it. Foreign software only verifies a server chain.
- **Go 1.27 supports ML-DSA in `crypto/x509` and `crypto/tls`.** Reported by the human's
  research, not reread for this record. Whether a Go client offers the ML-DSA schemes by default
  was not checked.
- **The PKCS#11 token signs ECDSA P-256 alone**
  ([SEC-admission-by-client-certificate §37](SEC-admission-by-client-certificate.md)). Whether
  SoftHSM2 or `cryptoki` handle ML-DSA was not checked.

This record narrows several clauses and supersedes no record, after the precedent of
[SEC-key-exchange-hybrid-ml-kem](SEC-key-exchange-hybrid-ml-kem.md). Each clause named stays in
force for everything this record does not change:

- [SEC-tls13-bounded-input-capped-waits §5](SEC-tls13-bounded-input-capped-waits.md): the
  provider verifies and signs ML-DSA beside `ring`, in a build with the feature.
- [DEV-six-crates-tokio-axum-socket2 §3](DEV-six-crates-tokio-axum-socket2.md) and
  [DEV-six-crates-tokio-axum-socket2 §4](DEV-six-crates-tokio-axum-socket2.md): the
  `post-quantum` feature of `opamp` adds `ml-dsa` beside `libcrux-ml-kem`. The provider `opamp::tls`
  installs carries the ML-DSA algorithms and key loading of clause 3.
- [SEC-admission-by-client-certificate §5](SEC-admission-by-client-certificate.md) and
  [SEC-admission-by-client-certificate §8](SEC-admission-by-client-certificate.md): the client
  CA may be two CAs, a classical and an ML-DSA one. The Server signs with the one of the
  request's key kind.
- [SEC-admission-by-client-certificate §37](SEC-admission-by-client-certificate.md): an ML-DSA CA
  key is a file, never on the token.
- [SEC-bootstrap-certificates-and-enrolment §6](SEC-bootstrap-certificates-and-enrolment.md) and
  [SEC-bootstrap-certificates-and-enrolment §13](SEC-bootstrap-certificates-and-enrolment.md):
  `server-ca.pem` may hold two server CAs, and issuance adds `x509-cert`.
- [OPS-operator-program-fleetctl §5](OPS-operator-program-fleetctl.md): not every key is ECDSA
  P-256. Its clauses 6, 7, 9, 11 and 22 gain the commands and files of clauses 16 to 19 below.
- [CLT-modes-and-gateway §18](CLT-modes-and-gateway.md) and
  [CLT-modes-and-gateway §20](CLT-modes-and-gateway.md): a proof may be signed with an ML-DSA-65
  key. The Gateway's `[gateway.tls]` gains an ML-DSA pair.
- [PKG-signatures-hybrid-ml-dsa §14](PKG-signatures-hybrid-ml-dsa.md): the feature also brings
  the certificates of this record.

## Decision

We will authenticate both ends of the Agent plane with pure ML-DSA-65 chains beside the
classical ones, and let the operator retire the classical client CA.

### The algorithms

1. **ML-DSA-65 signs, and ML-DSA-44, -65 and -87 verify.**
   - Every ML-DSA key this project makes is ML-DSA-65 of FIPS 204: the CAs, the server and host
     certificates, and the CertificateVerify of a handshake.
   - The verifiers take ML-DSA-44, ML-DSA-65 and ML-DSA-87, in certificates and in a
     CertificateVerify.
   - ML-DSA is the pure variant with an empty context. A signature is hedged with randomness from
     `ring`'s system random source.
   - A certificate and a request name the algorithm by the identifiers of RFC 9881, with absent
     parameters.
   - A TLS 1.3 handshake names it by the codepoints `0x0904`, `0x0905` and `0x0906` of the IETF
     draft for ML-DSA in TLS.
2. **A chain is pure.**
   - An ML-DSA CA certifies ML-DSA-65 keys alone. A classical CA certifies classical keys alone.
   - No CA certifies another CA. No certificate carries a composite or a second signature.
   - The authentication of a connection over an ML-DSA chain rests on ML-DSA alone. Its
     confidentiality rests on the hybrid key exchange of
     [SEC-key-exchange-hybrid-ml-kem](SEC-key-exchange-hybrid-ml-kem.md).
3. **The code is `ml-dsa`, `x509-cert` and rustls' public traits, on `ring`.**
   - `opamp::tls::provider()` adds a `SignatureVerificationAlgorithm` for each of the three
     parameter sets to the algorithms of `ring`, mapped to its codepoint.
   - Its `KeyProvider` loads an ML-DSA-65 PKCS#8 key in the `seed` form into a signing key. Every
     other key goes to `ring`'s key provider.
   - So every configuration built from `provider()` verifies and signs ML-DSA. That includes
     every reqwest client of a process that installed it.
   - The `post-quantum` feature of `opamp` adds `ml-dsa`, and that of `fleet-core` adds
     `x509-cert` beside it.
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
   - The bootstrap CA, the bootstrap certificates and their PKCS#12 files stay classical.
   - The Server and a Gateway refuse at startup a `client_ca_file` that holds two CAs with one
     subject, naming the file. The revocation list names a certificate by its issuer's name. Two
     CAs of one name are then one authority on the list.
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
   - `[tls] client_ca_file` holds every client CA the handshake trusts. Each CA `[client_ca]`
     signs with must stand in it.
   - The Server refuses at startup, naming the keys:
     - an ML-DSA pair whose key is not ML-DSA-65, or whose certificate the key does not match;
     - `[tls] cert_file_ml_dsa` while `[client_ca]` is set without its ML-DSA pair. A Server that
       serves the ML-DSA chain also signs ML-DSA requests;
     - a CA `[client_ca]` signs with that `client_ca_file` does not hold;
     - any `_ml_dsa` key in a build without the feature, naming the feature.
7. **`supervisor.toml` names a Gateway's ML-DSA pair, and nothing new for a Client.**
   - `[gateway.tls] cert_file_ml_dsa` and `key_file_ml_dsa`, both or neither, are the Gateway's
     downstream ML-DSA chain and key.
   - The Gateway refuses the pair at startup while its `client_ca_file` holds no ML-DSA CA, and
     in a build without the feature, naming the keys.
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
    - Its CertificateRequest offers the ML-DSA schemes beside the classical ones, and names its
      roots.
    - A connection is a member's when a CA of `client_ca_file` issued its certificate directly,
      as [SEC-admission-by-client-certificate §6](SEC-admission-by-client-certificate.md) and
      [SEC-admission-by-client-certificate §17](SEC-admission-by-client-certificate.md) decide.
      The check verifies ML-DSA signatures as it verifies classical ones.
11. **A Client with an ML-DSA anchor accepts only the ML-DSA chain from its Server's origin.**
    - The origin is the scheme, host and port of the OpAMP endpoint in force.
    - The rule covers every connection a Client or a Gateway opens to that origin.
    - These are OpAMP on both transports, the package download, and a Gateway's fetches of the
      revocation list and the floors.
    - On such a connection, a Client whose `[tls] ca_file` holds an ML-DSA CA does three things:
      - it names that file's ML-DSA CAs in `certificate_authorities`;
      - it offers the ML-DSA schemes alone;
      - it accepts only a chain that ends at an ML-DSA anchor and is signed with ML-DSA
        throughout.
    - A Client without an ML-DSA anchor offers and accepts what it does today.
    - A connection to another origin offers and accepts what it does today.
    - A Client with an ML-DSA anchor therefore cannot reach a hop that serves the classical chain
      alone. The Server takes its ML-DSA pair first, then each Gateway, then the hosts take the
      anchor.
    - A Client built without the feature offers and accepts the classical chain alone, whatever
      its file holds.
12. **A Client presents the one identity it holds.** The issued pair stays one certificate and
    one key in the state directory
    ([SEC-admission-by-client-certificate §7](SEC-admission-by-client-certificate.md)). It is
    classical or ML-DSA-65, and the Client presents it to a listener of either kind.

### Moving a host

13. **A Client moves at its next ordinary renewal once its trust file holds an ML-DSA anchor.**
    - A Client built with the feature makes an ML-DSA-65 key for every CSR while its
      `[tls] ca_file` holds an ML-DSA CA. That covers its first CSR at enrolment and every
      renewal.
    - Without such a CA it makes a classical key, as today.
    - It does not renew early for this. It asks at two thirds of the life
      ([SEC-admission-by-client-certificate §10](SEC-admission-by-client-certificate.md)).
    - The key in force signs the renewal proof, classical or ML-DSA-65
      ([CLT-modes-and-gateway §18](CLT-modes-and-gateway.md)).
    - The Client proves the new certificate by connecting with it before it replaces the old one.
      On failure the old one stays in force, and the Client reports the offer `FAILED`.
    - Its log and the fingerprint the enrolment queue lists name the key as they do today. The
      fingerprint is the SHA-256 of the public key.
14. **The Server signs a request with the CA of its key's kind.**
    - It signs a request for an ML-DSA-65 key with the ML-DSA client CA.
    - It signs a request for a classical key with the classical client CA.
    - It answers `BadRequest` to a request whose kind has no CA configured, naming the missing
      CA, and signs nothing.
    - It answers `BadRequest` to a request for an ML-DSA-44 or ML-DSA-87 key.
    - It verifies the self-signature of an ML-DSA request with ML-DSA-65.
    - It verifies a renewal or bootstrap proof with the key of the proof's certificate, ML-DSA-65
      included. A renewal proof's certificate may come from any CA of `client_ca_file`, of
      either kind.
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
    - `server-ca.pem` then holds both server CAs, and the Server's client CA file holds both
      client CAs.
    - The fragments name the `_ml_dsa` keys of clauses 6 and 7.
    - The ML-DSA client CA is a file in `--server-dir`, with `--ca-keys-on-token` too.
    - Without the flag, `init` makes what it makes today.
17. **`pki server-cert --ml-dsa` signs an ML-DSA server certificate** with the ML-DSA server CA,
    for the Server or for a Gateway, as
    [OPS-operator-program-fleetctl §11](OPS-operator-program-fleetctl.md) decides for the
    classical one.
18. **`pki add-ml-dsa` adds the ML-DSA set to an existing fleet.**
    - It makes the ML-DSA server CA in the offline directory, and the ML-DSA client CA and the
      ML-DSA server certificate for the Server host.
    - It writes new trust files that hold the existing CAs and the new ones, and the fragments
      that name them.
    - It overwrites nothing
      ([OPS-operator-program-fleetctl §15](OPS-operator-program-fleetctl.md)).
    - A host takes the new `server-ca.pem` by an edit of its files or a reinstall. It then moves
      at its next renewal (clause 13).
19. **The operator retires the classical client CA, and nothing retires it automatically.**
    - `server pki status` reads the register of signed certificates. For each client CA it
      prints the number of valid host certificates it issued.
    - For each classical client CA it also names each Host that still holds a valid certificate
      of it, with the Agents that Host speaks for.
    - `opamp-fleetctl pki retire-classical-client-ca` writes a client CA file without the
      classical client CAs, and a fragment of `[client_ca]` without the classical key. It
      overwrites nothing.
    - The operator names that file in the Server's `[tls] client_ca_file` and in every Gateway's
      `[gateway.tls] client_ca_file`. The operator then removes the classical key from
      `[client_ca]`.
    - From then on a classical client certificate fails the handshake, and a classical request
      is answered `BadRequest` (clause 14).
    - A foreign agent without ML-DSA then loses access. One that sends an ML-DSA-65 request
      before the retirement, such as an agent on Go 1.27 or later, keeps it.
    - Putting the classical CA back reverses the retirement.

### What stays open, and the cost

20. **The classical CAs stay a door until they go.**
    - Until the operator retires the classical client CA, an adversary with a quantum computer
      can recover its key and mint member certificates. Admission is membership alone, so such a
      certificate opens the fleet.
    - The classical server CA has no retirement here, because foreign agents verify it. A Client
      without the ML-DSA anchor, and every foreign agent, can be shown a forged classical server
      chain.
    - A forged bootstrap certificate reaches only the enrolment queue, which waits for an
      operator
      ([SEC-bootstrap-certificates-and-enrolment §9](SEC-bootstrap-certificates-and-enrolment.md)).
21. **The handshake grows, and no bound changes.**
    - An ML-DSA-65 certificate is about 5.5 KB, and a CertificateVerify 3 309 bytes.
    - A mutual handshake over ML-DSA chains carries about 17 KB more than a classical one.
    - It costs an ML-DSA signature and two verifications on each side.
    - A renewal request carries its predecessor's certificate and an ML-DSA-65 signature in its
      proof, about 24 KB as PEM.
    - No bound of
      [SEC-tls13-bounded-input-capped-waits](SEC-tls13-bounded-input-capped-waits.md) and no bound
      of the enrolment queue changes.

**Out of scope:**

- composite certificates;
- the Operator plane and browsers;
- ML-DSA bootstrap certificates, and ML-DSA keys on a PKCS#11 token;
- retiring the classical server CA;
- a Server-side rule that refuses a classical certificate to a Host that held an ML-DSA one;
- a fleet-wide rule that requires ML-DSA;
- delivering a trust anchor through the Server;
- ML-DSA-44 or ML-DSA-87 keys made by this project.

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
  sign classical leaves of foreign agents too, and the classical client CA could go at once. A
  foreign agent's chain would no longer be classical, and a Server or Gateway built without the
  feature could admit nobody. The human chose a second CA.
- **Switch by the hop's CertificateRequest.** A Client would make an ML-DSA key once the hop it
  reaches names an ML-DSA client CA. One Server edit would move the fleet, with no host touched.
  The move would then rest on what the hop says, not on the host's own file. The human chose the
  anchor in the host's file.
- **Switch by a `supervisor.toml` key per host.** Explicit, and independent of the server CA. A
  second setting would have to agree with the anchor, or the Client would ask for a certificate
  it cannot reach the Server with. The human chose the anchor.
- **Choose the chain by the offered signature schemes.** No extension needed. A foreign stack
  that offers ML-DSA by default without holding the fleet's anchor would be shown a chain it
  cannot verify.
- **A second Agent-plane listener that serves the ML-DSA chain alone.** No certificate choice in
  the handshake. It doubles the listener settings, the firewall rules and the endpoints the hosts
  are pointed at.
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

## Sources / Prior art

- FIPS 204,
  [Module-Lattice-Based Digital Signature Standard](https://csrc.nist.gov/pubs/fips/204/final)
  (NIST, August 2024): the parameter sets, the sizes, the pure variant and the context.
- RFC 9881, *Algorithm Identifiers for ML-DSA in the Internet X.509 PKI*: the identifiers and
  the private key forms. Named by the human's research. Its content was read through
  `rustls-pki-types` 1.16 and `ml-dsa` 0.1.2, not reread for this record.
- IETF draft *ML-DSA in TLS 1.3* (`draft-ietf-tls-mldsa`): the codepoints `0x0904` to `0x0906`,
  as rustls 0.23.46 names them in its source.
- [RFC 8446, section 4.2.4](https://www.rfc-editor.org/rfc/rfc8446.html#section-4.2.4): the
  `certificate_authorities` extension.
- RFC 10073, composite ML-DSA: named by the human's research, not reread for this record.
- [rustls 0.23.46](https://docs.rs/rustls/0.23.46/rustls/), read in its source:
  `ServerCertVerifier::root_hint_subjects`, `ClientHello::certificate_authorities` and
  `signature_schemes`, `ResolvesClientCert::resolve`, the `KeyProvider` of the `ring` provider,
  and the ML-DSA wiring of its `aws-lc-rs` provider. rustls issue #3214 on
  `signature_algorithms_cert`, named by the human's research.
- `rustls-pki-types` 1.16, `alg_id::ML_DSA_44`, `ML_DSA_65` and `ML_DSA_87`.
- [`ml-dsa` 0.1.2](https://docs.rs/ml-dsa/0.1.2), read in its source: the PKCS#8 encoding in the
  `seed` form, and the `SignatureAlgorithmIdentifier` impls `x509-cert` uses.
- [`x509-cert` 0.3](https://docs.rs/x509-cert/0.3.0): its `builder` feature.
- reqwest 0.13.5, read in its source: the process provider, `with_client_auth_cert`, and
  `use_preconfigured_tls`.
- `rcgen` 0.14 and `rustls-webpki` 0.103.16: ML-DSA only with `aws-lc-rs`. Named by the human's
  research.
- Go 1.27 release notes: ML-DSA in `crypto/x509` and `crypto/tls`. Named by the human's
  research, not reread.
- CNSA 2.0 and its ML-DSA-87: recalled, not reread for this record.
- [`docs/HARDENING.md`](../HARDENING.md), **H20**: the three steps and their cost.
- The code read for this record: the client CA, the listener material and the CSR flow of the
  Server, the Client's CSR, renewal and trust, the Gateway's admission, `opamp::tls`, and the
  `pki` commands.

## Consequences

- Positive: between this project's Client, Gateway and Server, a connection over ML-DSA chains
  cannot be impersonated by a quantum computer, from either end, once the classical client CA is
  retired (Q-1, G-17).
- Positive: no correct peer breaks. A foreign agent, a Client without the anchor, and a build
  without the feature see the classical chain as today.
- Positive: a host moves without a step of its own beyond its trust file, at a renewal it makes
  anyway, and a failed move leaves the old certificate in force.
- Negative: authentication over an ML-DSA chain rests on ML-DSA alone, in the young `ml-dsa`
  crate, which has never been independently audited and had a verification defect in its first
  year (CVE-2026-24850). The human accepted this.
- Negative: until the operator retires the classical client CA, a quantum adversary can mint
  member certificates through it (clause 20). The classical server CA stays forgeable for every
  peer that still accepts it.
- Negative: retiring the classical client CA locks out every foreign agent without ML-DSA.
- Negative: a host given the ML-DSA anchor before its hop serves the ML-DSA chain cannot connect.
  The order of the move is the operator's.
- Negative: a mutual handshake over ML-DSA chains carries about 17 KB more and costs more
  computation, which counts against a reconnect storm. The speed of RustCrypto's ML-DSA was not
  measured.
- Negative: the ML-DSA client CA's key is a file, where the classical one may sit on a token.
- Negative: the project holds its own ML-DSA verifier and signer for rustls, which a rustls
  update can break, and two issuance paths, `rcgen` and `x509-cert`.
- Negative: a key from another tool in the `expandedKey` or `both` form of RFC 9881 does not
  load.
- Follow-ups: composite certificates once TLS has codepoints for them; a Server-side pin per
  Host; retiring the classical server CA; ML-DSA keys on a token; moving to rustls' own ML-DSA
  once it ships one without `aws-lc-rs`; an interop check that a Go 1.27 agent moves to an
  ML-DSA client certificate; the H20 entry, the manual and
  [`docs/CONFORMANCE.md`](../CONFORMANCE.md).

## Enforcement

Tests that will cite this record with `Verifies: SEC-agent-plane-ml-dsa-chains`:

- in `crates/opamp/src/tls/`, compiled with the feature:
  - that ML-DSA-44, -65 and -87 signatures from known keys verify, and a tampered one does not;
  - that the key provider loads an ML-DSA-65 PKCS#8 key and signs with `0x0905`;
  - that a listener with both chains presents the ML-DSA chain to a client that names its CA and
    offers `0x0905`;
  - that it presents the classical chain to a client that offers `0x0905` without naming its CA;
  - that a client and a listener with ML-DSA identities complete a mutual handshake over ML-DSA
    chains on both sides;
  - that a client with an ML-DSA anchor refuses a listener that serves the classical chain alone;
- in `crates/opamp/src/tls.rs`, that a default build's `provider()` has no ML-DSA algorithm and
  loads no ML-DSA key;
- in `crates/fleet-core/`:
  - that a certificate an ML-DSA CA issued is recognised as its issue;
  - that a renewal proof signed with an ML-DSA-65 key verifies;
  - that an ML-DSA request is read and its self-signature checked;
- in `crates/fleet-server/src/ca.rs`, that a request is signed by the CA of its key's kind, and
  that a request whose kind has no CA is answered `BadRequest`;
- in `crates/fleet-server/src/config.rs`, that each startup refusal of clause 6 holds, and that
  the `_ml_dsa` keys fail the start of a build without the feature;
- in `crates/fleet-agent/src/csr.rs`, that a Client with an ML-DSA anchor makes an ML-DSA-65 key
  at its renewal, and one without makes a classical key;
- in `crates/fleet-agent/tests/certificate_renewal_e2e.rs`, that a Client renews from a classical
  certificate to an ML-DSA one and again to an ML-DSA one through the real Server;
- in `crates/fleet-agent/tests/gateway_e2e.rs`, that an Agent behind a Gateway moves on both legs,
  and in `crates/fleet-agent/tests/gateway_revocation_e2e.rs`, that a revoked ML-DSA certificate
  is refused by the Gateway;
- in `crates/fleet-agent/tests/interop_opamp_go.rs`, that the Go agent still connects over the
  classical chain;
- in `crates/fleet-server/tests/pki_cli.rs`, that `server pki status` names the Hosts that hold a
  classical certificate, and in `crates/fleet-tools/`, that `pki init --ml-dsa`, `pki add-ml-dsa`
  and `pki retire-classical-client-ca` write their files and overwrite none;
- in `crates/fleet-server/tests/mutual_tls.rs`, that after the retirement a classical client
  certificate fails the handshake and a classical request is refused.

The fuzz targets read ML-DSA certificates, requests and renewal proofs. `scripts/check-rust.sh`
holds the dependency graph of the default build to name no `ml-dsa`. `deny.toml` keeps refusing
`aws-lc-rs` and `aws-lc-sys`.
