# PKG-signatures-hybrid-ml-dsa: Packages and floors are signed with ML-DSA-65 beside Ed25519, and a Client holding both keys requires both

- **Status:** 🟢 accepted
- **Date:** 2026-12-05
- **Deciders:** Markus Brigl
- **Applies to:** the signature check of a package offer in `crates/fleet-agent/src/packages/mod.rs`, the floors' fetch and check in `crates/fleet-agent/src/packages/floors.rs`, the self-update's check in `crates/fleet-agent/src/packages/update/`, the `[packages]` section of `supervisor.toml` in `crates/fleet-agent/src/config/mod.rs` and the fleet files read in `crates/fleet-agent/src/config/init.rs`, the Agent description a Client reports, the entry signatures and the offer in `crates/fleet-server/src/domain/packages.rs` and its stores, the floors in `crates/fleet-server/src/domain/floors.rs` and its stores, the signature and floor routes of `crates/fleet-server/src/operator_plane/api/packages.rs` and `crates/fleet-server/src/agent_plane/transport.rs`, the `[packages]` section of `server.toml`, the Gateway's floor routes in `crates/fleet-agent/src/gateway/`, the Packages tab of `crates/fleet-server/static/index.html`, the signing files and the `package keygen`, `package sign` and `package floor` commands in `crates/fleet-tools/`, the fleet files written in `crates/fleet-tools/src/pki.rs`, the `post-quantum` feature in the `Cargo.toml` of `fleet-agent`, `fleet-server` and `fleet-tools` and the workflows that build and release them, `deny.toml`, and every document that tells an operator how to make, distribute or check a signing key

## Context

The [specification](../SPECIFICATION.md) puts the security of the fleet first: **Q-1** *Secure by
default* installs no package without a valid signature, and **Q-6** *No downgrade* rests on a floor
only the operator can sign. Both rest on one Ed25519 key
([PKG-signed-packages-and-delivery §52](PKG-signed-packages-and-delivery.md),
[PKG-versions-high-water-mark-floor §14](PKG-versions-high-water-mark-floor.md)), and the
self-update rests on the same check
([CLT-self-update-one-lifecycle](CLT-self-update-one-lifecycle.md)). A large quantum computer
forges Ed25519. Whoever then holds the Server, or the path to it, can sign a package every Client
installs, its own binary included. [`docs/HARDENING.md`](../HARDENING.md) records this as **H20**
and cuts the move into three hybrid steps: the TLS key exchange, these signatures, the
certificates. This record is the second step, taken first, for four reasons:

- **It is pure Rust.** A post-quantum TLS key exchange needs a provider other than `ring`. The one
  rustls ships with it is `aws-lc-rs`, a C library that
  [SEC-tls13-bounded-input-capped-waits](SEC-tls13-bounded-input-capped-waits.md) rejects and
  `deny.toml` bans, and the human declined it again on 2026-12-04. RustCrypto's `ml-dsa` signs
  and verifies FIPS 204 in Rust alone.
- **Both ends are this project's.** No other OpAMP implementation verifies a package signature
  of this project, so no peer has to support anything. OpAMP leaves the signature to the Agent
  (`DownloadableFile.signature`, *Code Signing*).
- **It guards the path that puts code on a host.** A forged package signature runs code as the
  Client's service account. That is worse than reading recorded traffic.
- **It can be ready before it is needed.** A signature can only be forged once the computer
  exists. A key pinned on every host before then cannot be talked around afterwards.

Five facts shape the decision:

- **The code is young.** `ml-dsa` stands at 0.1.1 and has never been independently audited. In
  January 2026 its verification accepted signatures it should have refused (CVE-2026-24850, fixed
  in 0.1.0-rc.4). A check that rests on ML-DSA alone would rest on that code.
- **An installed Client checks exactly 64 bytes.** `ring` verifies Ed25519 over a 64-byte signature,
  and the Server refused any other length before this record
  ([PKG-signed-packages-and-delivery §18](PKG-signed-packages-and-delivery.md)). A Client already in
  the field refuses a longer signature, the self-update that would bring it the new check included.
- **An installed Client refuses an unknown floor field.** `Floor` is read with
  `deny_unknown_fields`, and a body that does not parse refuses every package offer
  ([PKG-versions-high-water-mark-floor §17](PKG-versions-high-water-mark-floor.md)). One more field
  in `GET /v1/package-floors` would stop every installed Client from taking a package.
- **The verification key is the host's trust anchor.** The Server never sets `[packages]`
  ([CLT-server-manages-set-and-logging](CLT-server-manages-set-and-logging.md)), so a second key
  reaches a host the way the first one does.
- **The sizes grow by fifty.** An ML-DSA-65 signature is 3 309 bytes and its public key 1 952,
  where Ed25519 takes 64 and 32.

## Decision

We will sign every package entry and every floor with ML-DSA-65 beside Ed25519, and a Client whose
`[packages]` names an ML-DSA-65 key will install a package, take its own update, or keep a floor
only when both signatures verify.

### The algorithm and what it signs

1. **ML-DSA-65 of FIPS 204, from RustCrypto's `ml-dsa`, no older than 0.1.1.**
   - It is the pure variant with an empty context string. The hedged signing of FIPS 204 is used,
     so signing twice gives two different signatures. Both are valid.
   - No C library enters the build. `deny.toml` keeps banning `aws-lc-rs` and `aws-lc-sys`.
2. **Both algorithms sign the same statements as today.**
   - A package entry: `statement(agent_type, version, content_hash)`, prefix
     `opamp-fleet-package-v1`
     ([PKG-signed-packages-and-delivery §52](PKG-signed-packages-and-delivery.md)).
   - A floor: `floor_statement(agent_type, version)`, prefix `opamp-fleet-floor-v1`
     ([PKG-versions-high-water-mark-floor §14](PKG-versions-high-water-mark-floor.md)).
   - The prefixes keep a package and a floor apart for ML-DSA as they do for Ed25519.
3. **Valid means both verify.** Where an ML-DSA-65 key is set, a signature pair is valid only when
   the Ed25519 signature and the ML-DSA-65 signature each verify over the statement. One without
   the other is invalid. No reading accepts either alone.

### The keys

4. **The operator holds a second key pair.**
   - `opamp-fleetctl package keygen --ml-dsa --out <file>` writes the private key as its 32-byte
     FIPS 204 seed and prints the public key in hex.
   - The Ed25519 key and its file stay as they are.
5. **The Client's key is host-local, beside the first.**
   - `supervisor.toml` may name `[packages] verification_key_ml_dsa`, the hex ML-DSA-65 public
     key. A malformed key fails the start naming it.
   - It takes effect only together with `verification_key`. Set alone, it fails the start.
   - The fleet files carry it as `package-signing-key-ml-dsa.pub`. The installers write it into
     `supervisor.toml` as they write `package-signing-key.pub`.
   - `opamp-fleetctl pki init --ml-dsa` makes the ML-DSA-65 key pair as it makes the Ed25519 one. It
     writes the seed and `package-signing-key-ml-dsa.pub` into the offline directory, and the public
     key into `supervisor.toml.fragment`. The same flag makes the ML-DSA CAs and server certificate
     too ([SEC-agent-plane-ml-dsa-chains §16](SEC-agent-plane-ml-dsa-chains.md)).
   - The Server never sets, offers or changes it. A host gets it by an install or by an edit of
     its own file. Removing it is the host operator's decision and returns that host to Ed25519
     alone.
6. **The Server may hold it too, and only reports.**
   - `server.toml` may name `[packages] verification_key_ml_dsa`. With it, the Server checks each
     ML-DSA signature:
     - an entry's when it is written and when the store is loaded, as
       [PKG-signed-packages-and-delivery §19](PKG-signed-packages-and-delivery.md) does for
       Ed25519;
     - a floor's when it is written and when the floors are listed.
   - It stores an invalid one and warns. The Client decides.

### What the Client does with both keys

7. **It says so in its description.** Every Agent of a Client with both keys reports the
   non-identifying attribute `opamp_fleet.package.signature` with the value `ed25519+ml-dsa-65`.
   A Client without the ML-DSA key reports no such attribute. The attribute only tells the Server
   which signature to send; it grants nothing.
8. **An offer carries both signatures, Ed25519 first.**
   - `DownloadableFile.signature` is exactly 3 373 bytes: the 64 of Ed25519, then the 3 309 of
     ML-DSA-65, as [PKG-signed-packages-and-delivery §18](PKG-signed-packages-and-delivery.md) lays
     it out. The sizes are fixed, so the split needs no length field.
   - Any other length, an Ed25519 signature alone included, is refused before a byte is
     downloaded, with a status that names the ML-DSA key as the reason.
   - Both signatures verify on the staged bytes before the artifact is opened, as
     [PKG-signed-packages-and-delivery §52](PKG-signed-packages-and-delivery.md) orders for one.
   - The self-update checks the same way.
9. **A floor is kept only when both verify.**
   - The Client fetches `GET /v1/package-floors/ml-dsa-65` in place of `GET /v1/package-floors`.
     Its body maps an Agent type to `version`, `signature` and `signature_ml_dsa`.
   - A floor whose pair does not verify is not kept.
   - The kept file `package-floors.json` keeps its format: a floor is verified when it is kept and
     not again when read
     ([PKG-versions-high-water-mark-floor §17](PKG-versions-high-water-mark-floor.md)),
     so a Client rolled back to a version without this record still reads it.

### What the Server does

10. **An entry holds both signatures.**
    - `PUT …/entries/{os}/{arch}/signature` takes `{signature, signature_ml_dsa}`
      ([PKG-signed-packages-and-delivery §18](PKG-signed-packages-and-delivery.md)). `signature`
      stays required; `signature_ml_dsa` is optional and is the hex ML-DSA-65 signature. The pair is
      written as given, so a write without `signature_ml_dsa` removes a stored one.
    - Writing new bytes to an entry removes both.
    - Each entry reports `signature_state` for Ed25519, as today, and `signature_ml_dsa_state`
      with the same four values.
11. **The offer follows the attribute.**
    - An Agent that reports `opamp_fleet.package.signature = ed25519+ml-dsa-65` receives both
      signatures as clause 8 lays them out. An entry without an ML-DSA signature is no candidate
      for it, and the fleet view says the ML-DSA signature is missing.
    - Every other Agent receives the Ed25519 signature alone, as today.
12. **The floors are served twice.**
    - A floor holds an optional `signature_ml_dsa`. `PUT /api/v1/package-floors/{agent_type}`
      takes it beside the signature.
    - `GET /v1/package-floors` answers exactly as today, so an installed Client still parses it.
    - `GET /v1/package-floors/ml-dsa-65` answers the same floors with both signatures, a floor
      without an ML-DSA signature left out. It stands behind the same admission.
    - A Gateway fetches and serves both routes as it serves the first today.

### The operator tool and the UI

13. **The signing file gains a second version.**
    - `opamp-fleet-signing-v2` is `opamp-fleet-signing-v1` with `signature_ml_dsa` beside
      `signature` in each entry.
    - `package sign --key <file> --ml-dsa-key <file> --signing-info <file>` fills both and writes
      v2. Without `--ml-dsa-key` it reads and writes v1 as today.
    - `package floor` signs a floor with both keys when given both.
    - The Packages tab imports v1 and v2 and shows both states.

### The build

14. **The build decides whether ML-DSA is in it.**
    - `fleet-agent`, `fleet-server` and `fleet-tools` have a Cargo feature `post-quantum`, off by
      default, which turns on the same feature of `hivevm-pki` and `hivevm-tls`
      ([DEV-post-quantum-in-tls-pki §3](DEV-post-quantum-in-tls-pki.md)). Only with it does
      `ml-dsa` enter the dependency graph; a default build is classical and carries no ML-DSA
      code.
    - A Client built without it refuses `verification_key_ml_dsa` at the start, naming the
      feature. It never reports the attribute and fetches `GET /v1/package-floors` alone.
    - A Server built without it refuses `verification_key_ml_dsa` at the start, naming the feature.
      It still stores, offers and serves ML-DSA-65 signatures as bytes, since that takes no ML-DSA
      code, so a host with both keys keeps working behind it; each such signature reports
      `unchecked`.
    - The feature also brings the ML-DSA certificates of
      [SEC-agent-plane-ml-dsa-chains](SEC-agent-plane-ml-dsa-chains.md). A Gateway that relays bytes
      needs no feature. A Gateway with an ML-DSA pair needs it
      ([SEC-agent-plane-ml-dsa-chains §7](SEC-agent-plane-ml-dsa-chains.md)).
    - `opamp-fleetctl` built without it refuses every ML-DSA option, naming the feature.
    - With the feature, clauses 1 to 13 hold as written: the build makes ML-DSA possible, and the
      host's key decides whether it is required.
    - The published release artifacts are built with the feature. The checks test as
      [DEV-post-quantum-in-tls-pki §6](DEV-post-quantum-in-tls-pki.md) says: one test build with
      the feature, each refusal of a default build tested by passing the capability as absent.

**Out of scope:** the TLS key exchange and the certificates, the first and third steps of H20; a
fleet-wide rule that refuses an Agent without the attribute, or a Server that stops sending
Ed25519 alone; rotating or revoking either key; replacing Ed25519 rather than standing beside it.

## Latitude

None.

## Alternatives considered

- **`aws-lc-rs` for ML-DSA.** Audited and FIPS-validated code, and the same provider would later
  carry the TLS key exchange. It brings AWS-LC's C and assembly and its build tools into every
  build, which [SEC-tls13-bounded-input-capped-waits](SEC-tls13-bounded-input-capped-waits.md)
  keeps out. The human declined it on 2026-12-04.
- **`fips204` (integritychain).** Also pure Rust and written against the final FIPS 204, and also
  unaudited, with fewer users. RustCrypto's crate shares its maintainers and review with the
  hashes this project already uses. The human chose `ml-dsa`.
- **ML-DSA-87.** Category 5 and the level CNSA 2.0 asks for, at 4 627 bytes a signature. Nothing
  in the specification asks for category 5. The human chose ML-DSA-65, the general-purpose level.
- **SLH-DSA (FIPS 205).** Rests on hash functions alone, the most conservative assumption, and an
  operator signs rarely enough to bear its slow signing. Its signature is 7 856 bytes at the
  smallest, and RustCrypto's `slh-dsa` is no more audited than `ml-dsa`. The human chose ML-DSA.
- **ML-DSA alone, in place of Ed25519.** Its security would be that of a young, unaudited crate
  with a verification CVE in its first year. With both required, a defect in either leaves the
  other standing.
- **Either signature suffices.** The fleet would be as strong as the weaker algorithm: a quantum
  computer forges Ed25519 and the ML-DSA signature then adds nothing.
- **The host's key alone, with ML-DSA in every build.** One build, nothing to choose at compile
  time. Every build would carry the unaudited crate, whether its operator uses it or not. The
  human chose the Cargo feature on 2026-12-05.
- **A build with the feature requires both signatures always.** The build alone would decide, with
  no key to forget. The release artifacts could then not serve classical hosts, and every
  operator would need two builds. The human kept the key as the switch.
- **The feature on by default, or two release variants.** On by default makes the classical build
  the one that needs a flag; two variants double the artifacts, the installers and the winget
  entries. The human chose off by default and releases built with it.
- **A bridge release.** One release accepts both forms, the next requires both, and the Server
  sends both to everyone. Simpler on the Server. Every Client older than the bridge refuses each
  offer, its own update included, and has to be reinstalled by hand. The human chose the opt-in.
- **An ML-DSA key endorsed by the Ed25519 key and pinned by the Client.** No host would have to be
  touched. It adds a mechanism and state that delivers trust through the Server, which
  [CLT-server-manages-set-and-logging](CLT-server-manages-set-and-logging.md) keeps host-local, and
  a host that pins only after a quantum computer exists can be fooled. The human chose the
  host-local key.
- **Hosts marked by the operator on the Server.** No new attribute. A wrongly marked host is
  offered packages it refuses, or stays on Ed25519 unnoticed. The Client knows its own key; the
  human chose the attribute.
- **One more field in `GET /v1/package-floors`.** One route instead of two. Every installed Client
  reads the body with `deny_unknown_fields` and would then refuse every package offer.
- **A composite signature after the IETF LAMPS draft.** Its encoding and domain separation are
  made for X.509 and are still a draft. Here both algorithms sign a statement whose prefix already
  separates the domains, and a stripped ML-DSA half leaves an Ed25519 signature that an Ed25519-only
  Client would have accepted anyway.

## Sources / Prior art

- FIPS 204,
  [Module-Lattice-Based Digital Signature Standard](https://csrc.nist.gov/pubs/fips/204/final)
  (NIST, August 2024): the parameter sets, the sizes, the hedged and deterministic variants, the
  context string.
- [`ml-dsa` 0.1.1 on docs.rs](https://docs.rs/crate/ml-dsa/latest): pure Rust, and its README's
  statement that it was never independently audited.
- [CVE-2026-24850](https://nvd.nist.gov/vuln/detail/CVE-2026-24850): duplicate hint indices
  accepted in verification, versions 0.0.4 to 0.1.0-rc.4.
- [`fips204` 0.5.0 on docs.rs](https://docs.rs/crate/fips204/0.5.0): the alternative crate.
- [aws-lc-rs platform support](https://aws.github.io/aws-lc-rs/platform_support.html) and
  [requirements](https://aws.github.io/aws-lc-rs/requirements/index.html): what the declined
  provider would bring into the build.
- The OpAMP specification at the Baseline: `DownloadableFile.signature` left to the Agent, and
  free-form non-identifying attributes in `AgentDescription`.
- IETF LAMPS, *Composite ML-DSA for use in X.509 PKI and CMS* (Internet-Draft): the composite
  encoding considered and not taken. Recalled, not reread for this record.
- [`docs/HARDENING.md`](../HARDENING.md), **H20**: the three steps and their cost.

## Consequences

- Positive: a Client with both keys installs nothing, itself included, that a quantum computer
  alone could forge (Q-1), and keeps no floor such a computer could lower (Q-6).
- Positive: a defect in the young ML-DSA code opens nothing while Ed25519 holds, and the opposite
  holds once a quantum computer exists.
- Positive: no installed Client breaks. One without the new key sees the same offers and the same
  floor body as before, and can take the update that brings the new check.
- Negative: the operator keeps and protects two private keys, and signs every entry and floor with
  both.
- Negative: the ML-DSA key reaches an installed host only by a reinstall or an edit of its file. A
  host whose file nobody edits stays on Ed25519 alone, and only the fleet view's attribute shows
  it.
- Negative: an offer to such a Client carries 3 373 bytes of signature, and a signed floor about
  6.7 KB of hex. The floor body's one-mebibyte bound then holds about 150 Agent types, not
  thousands.
- Negative: the Server and the Gateway serve a second floor route, and the signing file has two
  versions.
- Negative: the check depends on an unaudited crate, which this project can only mitigate by
  requiring Ed25519 beside it.
- Negative: a Server rolled back to 0.8.10 on the filesystem store fails to open a store or a floors
  file that holds an ML-DSA-65 signature. The operator removes those signatures first. On
  PostgreSQL, such a Server ignores the new columns.
- Positive: a default build carries no ML-DSA code; whoever builds it themselves decides.
- Negative: the release workflows must pass the feature, and a default build learns at run time
  that it lacks ML-DSA-65.
- Follow-ups: the TLS key exchange in Rust alone, and what has to be true before it; a rule that
  makes the ML-DSA key required fleet-wide once every host has it; rotating either key; the
  certificates; the H20 entry to be updated to say this step is taken; the manual's pages on
  signing, the fleet files and `supervisor.toml`; the attribute in
  [`docs/CONFORMANCE.md`](../CONFORMANCE.md).

## Enforcement

Tests that cite this record with `Verifies: PKG-signatures-hybrid-ml-dsa`:

- in `crates/fleet-agent/src/packages/mod.rs`, that a Client with both keys takes an offer whose two
  signatures verify, refuses one where either fails, and refuses an Ed25519 signature alone before
  downloading;
- in `crates/fleet-agent/src/packages/floors.rs`, that such a Client keeps a floor only when both
  verify, and that the kept file keeps the format of today;
- in `crates/fleet-agent/src/config/mod.rs`, that an ML-DSA key without an Ed25519 key, or a
  malformed one, fails the start;
- in the Client's description, that the attribute is reported with both keys and absent without;
- in `crates/fleet-server/src/domain/packages.rs`, that an Agent with the attribute is offered both
  signatures, an entry without an ML-DSA signature is no candidate for it, and any other Agent is
  offered the Ed25519 signature alone;
- in `crates/fleet-server/tests/packages.rs`, that `GET /v1/package-floors` answers exactly the
  body of today and `GET /v1/package-floors/ml-dsa-65` the floors with both signatures, and in
  `crates/fleet-server/tests/mutual_tls.rs`, that the second route stands behind the admission of
  the first;
- in `crates/fleet-tools/src/signing.rs`, that a v2 file signed with both keys verifies with both
  and a v1 file is read and written as today;
- in `crates/fleet-agent/src/config/mod.rs` and `crates/fleet-server/src/config.rs`, with the
  capability passed as absent, that `verification_key_ml_dsa` fails the start naming the feature;
- in `crates/fleet-tools/tests/release_workflow.rs`, that the release builds the Client, the
  operator tool and the Server with `post-quantum`, and that both SBOM runs name the feature.

The checks run the tests once, with `post-quantum` turned on through the development
dependencies, and `cargo tree` of the default build names no `ml-dsa`. `deny.toml` keeps refusing
`aws-lc-rs` and `aws-lc-sys`.
