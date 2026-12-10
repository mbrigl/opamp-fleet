# Ticket: `opamp-fleetctl`'s package keys and `pki` commands on `fleet-pki`, without `ml-dsa` or `x509-cert`

## What to build

`opamp-fleetctl` asks `fleet-pki` at run time, and `fleet-tools` drops its normal `ml-dsa` and
`x509-cert`:

- `fleet-pki` makes an ML-DSA-65 package key from a 32-byte seed, gives its public key, and signs
  with it; without the feature each fails saying the build carries no ML-DSA-65. The seed form on
  disk is the one `keygen --ml-dsa` writes today.
- `keygen --ml-dsa`, `sign` and `floor` with `--ml-dsa-key` make their keys and signatures
  through `fleet-pki`. The local key type that stands without the feature goes.
- `pki init --ml-dsa`, `pki add-ml-dsa`, `pki server-cert --ml-dsa` and `pki token-init --ml-dsa`
  build their CAs and certificates on `fleet-pki`'s subject and SAN types of ticket 03, and their
  own name, SAN and PEM helpers collapse into `fleet-pki`.
- Every ML-DSA option is refused, with today's text naming the feature, where `fleet-pki`
  answers that ML-DSA-65 is absent; the check takes the capability as a parameter.
- The package, signing and `pki` tests, and the end-to-end `pki` and token tests, lose their
  `cfg`.
- `fleet-tools`' feature becomes exactly
  `post-quantum = ["fleet-pki/post-quantum", "fleet-tls/post-quantum"]`. It leaves the
  `post-quantum` pass and the platform check. The pass then covers `fleet-pki` and `fleet-tls`
  alone.
- State after ticket 03: `fleet_pki::ml_dsa` owns `Subject` (`push_utf8`, `push_printable`) and
  `AltName { Dns, Uri, Ip }`. The human decided on 2026-12-10 that `AltName` carries an IP address
  (`std::net::IpAddr`), since `server-cert --ml-dsa` always names both loopback addresses
  (OPS-operator-program-fleetctl). `AltName::encodable` answers the `x509-cert` text for a DNS name
  outside ASCII in every build. `certificate_pem` and `request_pem` give the PEM. Ticket 03
  switched `pki/ml_dsa.rs`'s `name` and `general_name` to return these types, keeping the `--name`
  refusal verbatim; `pem` there still uses `x509-cert`, and `fleet-tools`' feature still names
  `dep:ml-dsa` and `dep:x509-cert`. The test
  `pki::tests::an_ml_dsa_server_certificate_keeps_the_encoding_of_its_names` pins the subject and
  SAN DER of a server certificate and of its CA; it carries the feature's `cfg` until this ticket.
- `fleet-core` takes `x509-cert` 0.3.1, the version `fleet-pki` uses, through `p12-keystore`
  (`cms`, `pkcs12`) into every build of `fleet-tools`. The criterion below therefore reads
  DEV-post-quantum-in-tls-pki §2 as written: `fleet-tools` names no `x509-cert` of its own, and
  the graph reaches it through no edge of `fleet-pki` (decided 2026-12-10 after ticket 03).

## Acceptance criteria

- [ ] Given a build of `fleet-pki` without the feature, when a package key is made from a seed or
  signs, then it fails saying the build carries no ML-DSA-65; the no-feature run holds it.
- [ ] Given the one test build, when `keygen --ml-dsa` writes a seed and `sign` makes a pair,
  then the Client's pair check accepts it, and `sign` and `floor` with both keys write both
  signatures, as today's tests hold, without `cfg`.
- [ ] Given the one test build, when `pki init --ml-dsa`, `add-ml-dsa`, `server-cert --ml-dsa` and
  `token-init --ml-dsa` run, then they write today's files with today's subjects and names, a
  Server starts on their fragments and serves both chains, and nothing is overwritten.
- [ ] Given the capability passed as absent, when any ML-DSA option of `opamp-fleetctl` is given,
  then it is refused before any file is touched, with today's text naming the feature.
- [ ] Given the workspace, when `cargo tree -p fleet-tools -e normal,build` runs with each feature
  set but `post-quantum`, then it names no `ml-dsa`, `fleet-tools` declares no `x509-cert`,
  and no path to `x509-cert` runs through `fleet-pki`; and no source of `fleet-tools` names a type
  of `ml-dsa` or `x509-cert`.
- [ ] Given SoftHSM2 in the Dev Container, when the ML-DSA token test runs in the one build, then
  it runs rather than skips; the pre-push gate passes.

## Read first

- Touches: `crates/fleet-pki/src/ml_dsa.rs`, `crates/fleet-pki/README.md`,
  `crates/fleet-tools/src/package.rs`, `crates/fleet-tools/src/signing.rs`,
  `crates/fleet-tools/src/pki.rs`, `crates/fleet-tools/src/pki/ml_dsa.rs`,
  `crates/fleet-tools/src/main.rs`, `crates/fleet-tools/tests/pki_ml_dsa_e2e.rs`,
  `crates/fleet-tools/tests/token_init_e2e.rs`, `crates/fleet-tools/Cargo.toml`,
  `scripts/check-rust.sh`, `scripts/test-check-rust.sh`, `scripts/check-client-platform.sh`,
  `docs/ARCHITECTURE.md` (the `fleet-tools` entry).
- `docs/adr/DEV-post-quantum-in-tls-pki.md`: Decision clauses 2 to 5.
- PKG-signatures-hybrid-ml-dsa §14 (the refusal of every ML-DSA option) and
  `docs/adr/OPS-operator-program-fleetctl.md` for the commands.
- Golden path: ticket 03's subject and SAN types and the Server's name building moved into
  `fleet-pki`, which `pki` reuses; ticket 01's capability passed as absent.
- Test seam: the tests in `crates/fleet-tools/src/package.rs` and
  `crates/fleet-tools/src/pki.rs`, the two tests compiled only without the feature (in
  `crates/fleet-tools/src/main.rs` and `crates/fleet-tools/src/pki.rs`), and
  `crates/fleet-tools/tests/pki_ml_dsa_e2e.rs`.

## Blocked by

- docs/plan/pq-one-place/03-server-ca-on-fleet-pki-types.md

## Mode

with the human. DEV-maintainer-decides-agents-implement §5 sets the cap on open unattended agent
work at zero, so no ticket may run unattended. Otherwise the criteria are decided by tests, the
scope is one revert, and no decision of the human is open. Stop: a key file or certificate whose
form would differ from what today's `opamp-fleetctl` writes, or a seed key `fleet-pki` cannot
derive as `ml-dsa` does today, hands off with the state written here.
