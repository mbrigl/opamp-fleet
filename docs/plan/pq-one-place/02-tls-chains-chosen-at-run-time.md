# Ticket: The ML-DSA-65 TLS chain chosen at run time, `fleet-transport` and `opamp-connect` without the feature

## What to build

The TLS side asks `fleet-tls` at run time, and two more crates lose their `post-quantum` feature:

- `fleet-tls` answers whether its provider offers X25519MLKEM768, and whether it verifies and
  loads ML-DSA-65. Its `ml_dsa` module stands in every build: the issuer of a certificate, read
  from DER, and its other public items, with the same signatures. The hybrid group, the ML-DSA-65
  algorithm and key provider, and the strict anchor rule stay behind the feature.
- `fleet-pki`'s key items the Server's TLS identity reads (the ML-DSA-65 variant of a key and the
  key type) stand in every build.
- A listener of `fleet-transport` serves the second, ML-DSA identity where `fleet-tls` answers
  that ML-DSA-65 is in the build, and refuses it otherwise with today's text naming the feature;
  the capability is a parameter its test can pass as absent.
- The Server's `[tls]` ML-DSA pair, its check that the pair needs the `[client_ca]` ML-DSA pair,
  the start's refusal of each `[tls]` and `[client_ca]` `_ml_dsa` key (one test holds both), and
  its recognition of an ML-DSA CA among the trust anchors carry no `cfg`. Recognition by OID
  waits on the run-time answer, so a default Server treats such a CA as today.
- `fleet-transport` and `opamp-connect` declare no `post-quantum` feature, carry no `cfg` on it,
  and their test target needs no `required-features` with it. The Client's telemetry tests and
  the interop test's Server with both chains lose their `cfg` where the Server's CA is not needed.
- Every product that depends on `fleet-tls` turns on its `post-quantum` in its development
  dependencies. The two tests that assert `fleet-tls`'s default behaviour (the transport's ML-DSA
  identity without the feature, and an ML-DSA anchor leaving the classical chain without it) move
  to `fleet-tls` and run in the gate's no-feature run, which now covers `fleet-tls` beside
  `fleet-pki`.
- The binaries' features stop forwarding to `fleet-transport` and `opamp-connect`. Both leave the
  `post-quantum` pass and the platform check, and so does `fleet-agent` once it names the feature
  in no code. The lint sets of both lose their `post-quantum` sets, and the graph check of
  `opamp-connect` becomes "never links `fleet-pki`".

## Acceptance criteria

- [ ] Given a build of `fleet-tls` without the feature, when its answers are asked, then the
  hybrid group and ML-DSA-65 are absent, its provider offers X25519, P-256 and P-384 alone, an
  ML-DSA anchor leaves the classical chain, and the no-feature run of the gate runs these tests.
- [ ] Given the one test build, when the ML-DSA handshake tests and the client connection tests
  of `opamp-connect` run, then both ends authenticate over ML-DSA-65 chains and the anchor rule
  decides as today on both transports, without `required-features` or `cfg`.
- [ ] Given the capability passed as absent, when a listener is given an ML-DSA identity, then
  it refuses it naming the feature; and when a Server starts with any `[tls]` or `[client_ca]`
  `cert_file_ml_dsa` or `key_file_ml_dsa`, then it refuses with today's text.
- [ ] Given the capability passed as absent and an ML-DSA CA among the Server's anchors, when the
  Server reads it, then it is not told apart as ML-DSA, as in a default build today.
- [ ] Given the workspace, when `cargo tree -p opamp-connect -e normal --features client,server`
  runs, then it names no `fleet-pki`; and neither `fleet-transport` nor `opamp-connect` declares
  `post-quantum`.
- [ ] Given `scripts/check-rust.sh` and its self-test, when the self-test runs, then the lint sets
  of `opamp-connect` and `fleet-transport` name no `post-quantum` and the no-feature run covers
  `fleet-tls`; the pre-push gate passes.

## Read first

- Touches: `crates/fleet-tls/src/lib.rs`, `crates/fleet-tls/src/ml_dsa.rs`,
  `crates/fleet-tls/src/client.rs`, `crates/fleet-tls/Cargo.toml`, `crates/fleet-tls/README.md`,
  `crates/fleet-pki/src/key.rs`, `crates/fleet-pki/src/read.rs`,
  `crates/fleet-transport/src/server/listen.rs`, `crates/fleet-transport/Cargo.toml`,
  `crates/fleet-transport/tests/server_listen.rs`, `crates/fleet-transport/README.md`,
  `crates/opamp-connect/Cargo.toml`, `crates/opamp-connect/tests/client_connection.rs`,
  `crates/opamp-connect/tests/ml_dsa_handshake.rs`, `crates/opamp-connect/README.md`,
  `crates/fleet-server/src/tls.rs`, `crates/fleet-server/src/config.rs` (the `_ml_dsa` keys),
  `crates/fleet-server/Cargo.toml`, `crates/fleet-agent/Cargo.toml`,
  `crates/fleet-agent/src/observability/telemetry.rs`,
  `crates/fleet-agent/tests/interop_opamp_go.rs`, `crates/fleet-tools/Cargo.toml`,
  `scripts/check-rust.sh`, `scripts/test-check-rust.sh`, `scripts/check-client-platform.sh`,
  `README.md` (Build, Test & Run), `docs/ARCHITECTURE.md` (the `opamp-connect`,
  `fleet-transport` and `fleet-tls` entries).
- `docs/adr/DEV-post-quantum-in-tls-pki.md`: Decision clauses 4 to 6, and the narrowed clauses
  DEV-ten-crates-drivers-apart §3, DEV-ten-crates-drivers-apart §25,
  DEV-ten-crates-drivers-apart §29 and SEC-key-exchange-hybrid-ml-kem §7.
- SEC-agent-plane-ml-dsa-chains §6 and SEC-agent-plane-ml-dsa-chains §9, for what the chain
  choice decides.
- Golden path: ticket 01's run-time answer of `fleet-pki` and its tests with the capability
  passed as absent; `fleet_tls::provider()`, which already carries the capability as run-time
  data.
- Test seam: `crates/fleet-transport/tests/server_listen.rs` and
  `crates/opamp-connect/tests/client_connection.rs` (the tests compiled only without the feature
  move to `fleet-tls`), `crates/opamp-connect/tests/ml_dsa_handshake.rs`, the tests compiled only
  without the feature in `crates/fleet-server/src/tls.rs` (a lone ML-DSA key) and
  `crates/fleet-server/src/config.rs` (an ML-DSA key fails the start).
- Check while working: the interop test's Server with both chains reads an ML-DSA CA into
  `client_ca_file`, which the Server's CA still keeps behind its own feature until ticket 03;
  what needs it keeps its `cfg` until then, and `scripts/check-interop.sh` keeps its
  post-quantum build until ticket 05.

## Blocked by

- docs/plan/pq-one-place/01-package-pairs-verified-through-fleet-pki.md

## Mode

with the human. DEV-maintainer-decides-agents-implement §5 sets the cap on open unattended agent
work at zero, so no ticket may run unattended. Otherwise the criteria are decided by tests, the
scope is one revert, and no decision of the human is open. Stop: a listener or Server whose
behaviour without the capability would differ from a default build's today, or a handshake test
that fails twice on the same cause, hands off with the state written here.
