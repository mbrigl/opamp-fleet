# Spec: Packages and floors signed with ML-DSA-65 beside Ed25519

## Problem

Every package a Client installs, its own update included, and every floor it keeps rest on one
Ed25519 signature. A large quantum computer forges it. Whoever then holds the Server, or the path to
it, can make every Client install code of their choosing. The operator has no way today to make a
host require a signature such a computer cannot forge.

## Solution

The operator makes a second, ML-DSA-65 key pair and signs every package entry and every floor with
both keys. A host whose `supervisor.toml` names the ML-DSA public key beside the Ed25519 one
installs a package, takes its own update, or keeps a floor only when both signatures verify. It
says so in its Agent description, and the Server sends it both signatures. A host without the new
key sees exactly what it sees today and can take the update that brings the new check. The
decision and its reasons are
[PKG-signatures-hybrid-ml-dsa](../../adr/PKG-signatures-hybrid-ml-dsa.md).

## Existing behaviour

- **What changes:** the Client's check of a package offer, of its own update and of a fetched
  floor when the ML-DSA key is set; what the Server stores per entry and per floor and what it
  offers an Agent that reports the attribute; the signature and floor routes on the Operator plane;
  a second floor route on the Agent plane, at the Server and at a Gateway; `opamp-fleetctl package
  keygen`, `sign` and `floor`; the signing file; the fleet files and the installers; the Packages
  tab.
- **What must stay:** everything a Client without the ML-DSA key sees and does. The Ed25519
  signature an Agent without the attribute is offered, the body of `GET /v1/package-floors`, the
  format of the kept `package-floors.json`, the signing file `opamp-fleet-signing-v1`, and the
  Server's `signature_state`. The tests that pin them today are the package-offer and signature
  tests of the Client's package module and of the Server's package module, the floor tests of the
  Client, the Server and the Gateway, and the signing-file tests of `opamp-fleetctl`. They must
  pass unchanged; a test that has to change is a sign the slice broke a host in the field.
- **Migration:** none for stored data. An entry or a floor without an ML-DSA signature is read as
  one without; both stores gain an optional field. A host moves by getting the key, by a reinstall
  with the new fleet file or by an edit of its `supervisor.toml`.
- **Rolling update and rollback:** the PostgreSQL migration names the release before as its oldest
  Server, as every migration does. An instance of that release ignores the column. When it
  replaces an entry's bytes or Ed25519 signature, it leaves the ML-DSA half as it was. A host with
  both keys then refuses that install, and the operator writes the pair again after the update. A
  row with an ML-DSA half but no Ed25519 signature is read without the half. The filesystem store
  writes `signature_ml_dsa_hex` only when an entry carries one, and an older Server refuses that
  unknown field when it opens the store.

## Goals served

- Q-1 — no package installs without a valid signature, now one a quantum computer cannot forge on
  a host that holds both keys.
- Q-6 — a floor such a computer could lower is not kept on such a host.
- G-10 and G-11 — package delivery and the self-update keep working for every host, with or
  without the new key.

## User stories

1. As an operator, I want to make an ML-DSA-65 key pair with the tool I already use, so that I hold
   the second key the way I hold the first.
2. As an operator, I want one signing step to fill both signatures of every entry, so that signing a
   release does not double my work.
3. As an operator, I want to sign a floor with both keys, so that a host with both keys keeps it.
4. As an operator, I want the Packages tab to show for each entry whether its ML-DSA signature is
   missing, valid, invalid or unchecked, so that I see which entries a hybrid host will refuse.
5. As an operator, I want the fleet view to show which Agents require both signatures, so that I
   know which hosts still rest on Ed25519 alone.
6. As an operator installing a new host, I want the fleet files to carry the ML-DSA key, so that the
   host requires both signatures from its first start.
7. As an operator of an existing host, I want to add one key to `supervisor.toml`, so that the host
   moves without a reinstall.
8. As a host with both keys, I want to refuse an offer that carries Ed25519 alone before
   downloading anything, so that no one can strip the second signature.
9. As a host with both keys, I want my own update checked the same way, so that the path that
   replaces my binary is no weaker than the one that replaces a Collector.
10. As a host without the ML-DSA key, I want nothing to change, so that a Server that signs with
    both keys cannot break me.
11. As a Gateway, I want to serve both floor routes from what I fetched, so that the hosts behind me
    move as the direct ones do.

## Implementation decisions

- The ML-DSA-65 verification of a pair over a statement is one function in the core crate, used by
  the Client's package check, its self-update, its floor check, the Server's reporting check and
  the operator tool, so the four agree by construction. Ed25519 stays where it is.
- `ml-dsa` enters the workspace as the one new crypto dependency. `cargo deny` must admit it and
  keep banning `aws-lc-rs` and `aws-lc-sys`; if its MSRV or its dependency tree does not fit, the
  tracer bullet stops and asks.
- The private ML-DSA key file holds the 32-byte seed; the operator tool derives the key pair from
  it. The public key travels in hex, as the Ed25519 one does.
- The attribute is reported by every Agent of a Client that holds both keys, the Client's own Agent
  included. The Server reads it from the Agent description it already stores; no protocol message
  changes.
- On the wire to a hybrid Agent the signature is the fixed 3 373 bytes of the record. The Server
  builds it from the two stored signatures when it builds the offer.
- Both stores, the filesystem and PostgreSQL, gain the optional ML-DSA signature on an entry and on
  a floor. The PostgreSQL schema gains nullable columns.
- The REST contract grows, it does not change: optional fields on the signature and floor writes,
  `signature_ml_dsa_state` beside `signature_state`, the new Agent-plane route. The OpenAPI
  description says so.
- The clarifications of the human from 2026-12-04 stand in the record: ML-DSA-65, both required,
  opt-in per host-local key, RustCrypto's crate, the attribute as the signal, the one-mebibyte bound
  of the floor body kept for the new route.

## Testing decisions

- The Client's package check is tested where its Ed25519 check is tested today, through the same
  offer fixtures, with a second key pair generated in the test.
- The Server's offer is tested at the use-case seam the existing offer tests use, with an Agent
  description carrying the attribute and one without.
- The floor routes are tested at the transport seam the existing floor route test uses, both stores
  through the shared store contract tests.
- The operator tool is tested as the signing-file tests do today, round-tripping a v2 file.
- One end-to-end test drives a real Client against a real Server with both keys through a package
  install, as the existing package end-to-end test does with one.

## Out of scope

- The TLS key exchange and the certificates, the other steps of H20.
- A fleet-wide rule that refuses Agents without the attribute.
- Rotating or revoking either key.
- Raising the floor body's bound.

## ADR impact

Binding: [PKG-signatures-hybrid-ml-dsa](../../adr/PKG-signatures-hybrid-ml-dsa.md) (proposed; it
binds the work implementing it),
[PKG-signed-packages-and-delivery](../../adr/PKG-signed-packages-and-delivery.md),
[PKG-versions-high-water-mark-floor](../../adr/PKG-versions-high-water-mark-floor.md),
[CLT-self-update-one-lifecycle](../../adr/CLT-self-update-one-lifecycle.md),
[CLT-server-manages-set-and-logging](../../adr/CLT-server-manages-set-and-logging.md),
[OPS-operator-program-fleetctl](../../adr/OPS-operator-program-fleetctl.md),
[SRV-state-stores-contract-pair](../../adr/SRV-state-stores-contract-pair.md),
[SRV-two-use-case-layers](../../adr/SRV-two-use-case-layers.md),
[SEC-secrets-wiped-client-copies-locked](../../adr/SEC-secrets-wiped-client-copies-locked.md) for
the private key in the operator tool,
[DEV-six-crates-tokio-axum-socket2](../../adr/DEV-six-crates-tokio-axum-socket2.md), and the `NUC-`
ADRs as the sensor lists them. No further ADR is needed before implementation starts; the record
must be accepted before the last ticket merges.
