# Ticket: `fleet-tls` holds the TLS and every HTTPS client, on `fleet-pki`'s ML-DSA-65 key

## What to build

A new crate `fleet-tls` takes `opamp`'s TLS module with its two post-quantum modules, and the
client TLS, the timeouts and the HTTPS client builder from `opamp`'s client connection, as
[DEV-eight-crates-tls-pki-apart §25](../../adr/DEV-eight-crates-tls-pki-apart.md) lists them. It
has the features `client` and `post-quantum`. Its ML-DSA-65 key provider loads and signs with
`fleet-pki`'s key and its system-random adapter; its own copy of both goes, and the backlog entry
`docs/backlog/ml-dsa-key-code-twice.md` is deleted in the same commit. `opamp` depends on
`fleet-tls` and keeps the `Connection` description, the transports, the listener and the probe.
The operator tool drops `opamp`. Every caller names the new paths, and no module re-exports the
old ones. The structural test gains the rules for `fleet-tls`, the Rust check lints it per feature
and refuses a classical `opamp` that links `fleet-pki`, and the architecture overview, `opamp`'s
README and the security hardening guide name the new paths. The commit that moves the TLS module
repoints the link targets of the two accepted ADRs that link it, and changes no text of them, as
the human instructed on 2026-12-07. It is a pure move: no existing
assertion changes, and the hand-off lists every mechanical change the spec allows.

## Acceptance criteria

- [ ] Given the workspace after this ticket, when the Rust check runs with and without
      `post-quantum`, then every test passes, none of them with a changed assertion, and the fuzz
      workspace compiles.
- [ ] Given `opamp`, when its manifest and sources are read, then it has no TLS module, names
      neither `ml-dsa`, `libcrux-ml-kem`, `webpki-roots` nor `zeroize`, and depends on no
      workspace crate but `fleet-tls`.
- [ ] Given `fleet-tls`, when its shipped code is read, then it names no `urn:opamp-fleet:` URI,
      no product name and no workspace crate but `fleet-pki`, and that one only behind
      `post-quantum`.
- [ ] Given `fleet-tls` with `post-quantum`, when its ML-DSA-65 key provider loads a key in the
      `seed` form, signs, and refuses a key of ML-DSA-44 or ML-DSA-87, then it does so through
      `fleet-pki`'s key, and the TLS tests that pin it pass unchanged.
- [ ] Given the tree after this ticket, when it is searched, then the system-random adapter and
      the loading of an ML-DSA-65 PKCS#8 key stand once, in `fleet-pki`, and the backlog entry is
      gone.
- [ ] Given `opamp` with `client,server` and without `post-quantum`, when the Rust check reads
      its graph, then it links no `fleet-pki`; given a manifest that makes it link one, the check
      fails.
- [ ] Given `opamp` and `fleet-tls`, when each is linted with every feature set
      [DEV-eight-crates-tls-pki-apart §3](../../adr/DEV-eight-crates-tls-pki-apart.md) names, then
      each lint is clean.
- [ ] Given the operator tool, when its manifest is read, then it names no `opamp`, and its
      dependency test fails on one; its `package fetch` and `pki` tests pass unchanged.
- [ ] Given every HTTPS client of the Client, the Gateway and the operator tool, when the tests of
      the TLS 1.3 floor, the refused redirect and the timeouts run, then they pass unchanged.
- [ ] Given the two accepted ADRs that link the moved TLS module, when the documentation check
      runs, then it passes: the commit that moves the file repoints the link targets alone, and
      says the human instructed it on 2026-12-07.
- [ ] Given the architecture overview, when the structural test's overview check runs, then
      every module of `fleet-tls` is named.

## Read first

- Touches (old paths, for the sensor): `crates/opamp/src/tls.rs`, `crates/opamp/src/tls/`,
  `crates/opamp/src/client/connection.rs`, `crates/opamp/src/client/mod.rs`,
  `crates/opamp/src/lib.rs`, `crates/opamp/Cargo.toml`, `crates/opamp/README.md`.
- Touches (new and callers): `crates/fleet-tls/`, `Cargo.toml`, `crates/fleet-pki/src/ml_dsa.rs`,
  `crates/opamp/src/server/listen.rs`, `crates/opamp/src/client/http.rs`,
  `crates/opamp/src/client/ws.rs`, `crates/opamp/tests/`, every file of `crates/fleet-server/`,
  `crates/fleet-agent/` and `crates/fleet-tools/` that names `opamp::tls` or the client TLS (about
  60), `crates/fleet-tools/Cargo.toml`, `crates/fleet-tools/tests/depends_on_neither_end.rs`,
  `fuzz/Cargo.toml`, `fuzz/fuzz_targets/ml_dsa_verify.rs`, `fuzz/fuzz_targets/pem.rs`,
  `crates/fleet-core/tests/dependency_direction.rs`, `scripts/check-rust.sh`,
  `scripts/check-client-platform.sh`, `scripts/check-build-hardening.sh`,
  `scripts/sensor-changelog.sh`, their self-tests, `.github/workflows/release.yml`,
  `docs/backlog/ml-dsa-key-code-twice.md`,
  `docs/backlog/long-lived-secrets-reach-swap-and-core-dumps.md`, `docs/HARDENING.md`,
  `docs/ARCHITECTURE.md`, and the two ADRs the spec names for the TLS module under *The links that
  the move breaks*.
- The record: [DEV-eight-crates-tls-pki-apart](../../adr/DEV-eight-crates-tls-pki-apart.md), above
  all [DEV-eight-crates-tls-pki-apart §3](../../adr/DEV-eight-crates-tls-pki-apart.md),
  [DEV-eight-crates-tls-pki-apart §4](../../adr/DEV-eight-crates-tls-pki-apart.md),
  [DEV-eight-crates-tls-pki-apart §8](../../adr/DEV-eight-crates-tls-pki-apart.md),
  [DEV-eight-crates-tls-pki-apart §22](../../adr/DEV-eight-crates-tls-pki-apart.md),
  [DEV-eight-crates-tls-pki-apart §25](../../adr/DEV-eight-crates-tls-pki-apart.md),
  [DEV-eight-crates-tls-pki-apart §26](../../adr/DEV-eight-crates-tls-pki-apart.md),
  [DEV-eight-crates-tls-pki-apart §27](../../adr/DEV-eight-crates-tls-pki-apart.md) and
  [DEV-eight-crates-tls-pki-apart §28](../../adr/DEV-eight-crates-tls-pki-apart.md);
  [SEC-tls13-bounded-input-capped-waits](../../adr/SEC-tls13-bounded-input-capped-waits.md),
  [SEC-suites-prefer-256-bit-keys](../../adr/SEC-suites-prefer-256-bit-keys.md),
  [SEC-key-exchange-hybrid-ml-kem](../../adr/SEC-key-exchange-hybrid-ml-kem.md),
  [SEC-agent-plane-ml-dsa-chains](../../adr/SEC-agent-plane-ml-dsa-chains.md) (above all
  [SEC-agent-plane-ml-dsa-chains §11](../../adr/SEC-agent-plane-ml-dsa-chains.md), the anchor
  rule) and
  [SEC-secrets-wiped-client-copies-locked](../../adr/SEC-secrets-wiped-client-copies-locked.md),
  whose rules the moved code keeps;
  [NUC-large-work-is-planned §8](../../adr/NUC-large-work-is-planned.md) for the backlog entry.
- Golden path: ticket 01 for the crate, its roles, its rules and its link check.
- Seam: the existing suites; the TLS unit tests and `opamp`'s client-connection tests for the key
  provider and the HTTPS clients.

## Blocked by

- docs/plan/crate-split-tls-pki/01-fleet-pki-from-fleet-core-x509.md

## Mode

with the human — nothing runs unattended
([DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)),
and this ticket moves the TLS floor every connection of both ends rests on, the publishable crate's
public API and the checks that gate every merge. Stop: if an existing assertion would have to
change, if loading the ML-DSA-65 key through `fleet-pki` changes an asserted error or refusal, or if
`opamp`'s public `Connection` cannot name `fleet-tls`'s `ClientTls` without a re-export, or if a
moved file is linked from an accepted ADR beyond the two the spec names, the session
hands off with a note under `.scratch/`. In the first case it may land the move without the key
dedupe, leave the backlog entry, and say so.
