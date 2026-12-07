# Ticket: Tests pin the PKCS#8 forms an ML-DSA-65 key loads from

## What to build

`fleet_pki::ml_dsa::MlDsaKey::from_pkcs8_der` loads an ML-DSA-65 key from its PKCS#8 seed form,
and it loads the Client's CSR key (`fleet_pki::key`). Since ticket 02 of `crate-split-tls-pki`
(#279), the TLS key provider of every end (`fleet_tls::ml_dsa`) loads with it too. So the provider
accepts two forms that its old 22-byte prefix match refused. The loader itself did not change:

- a v2 `OneAsymmetricKey` (RFC 5958) with a `[1]` public key beside the seed, which it ignores;
- a v1 key with `[0]` attributes.

The human decided on 2026-12-07 to keep this behaviour and to pin it. No test asserts either form
today. This ticket adds a test for each form. It changes no shipped code.

## Acceptance criteria

- [ ] Given a v2 PKCS#8 ML-DSA-65 key whose `[1]` public key is that of another ML-DSA-65 key,
      when `MlDsaKey::from_pkcs8_der` reads it, then it loads, and its `spki()` equals the SPKI
      of the key that `ml_dsa::SigningKey::from_seed` derives from the same seed, not the
      embedded one.
- [ ] Given a v1 PKCS#8 ML-DSA-65 key in the seed form with `[0]` attributes, when
      `MlDsaKey::from_pkcs8_der` reads it, then it loads, and its `spki()` equals the SPKI
      derived from its seed.
- [ ] Given a mutation that refuses a form, when that form's test runs, then it fails. Show this
      once per form, and revert each mutation:
  - the v2 form: `&& info.public_key.is_none()` added to `seed_form` in `from_pkcs8_der`;
  - the attributes form: no seed-form check reads the attributes, so the mutation is a check
    added to `from_pkcs8_der` that refuses the form, for example on the raw DER.
- [ ] `cargo test -p fleet-pki --features post-quantum` and
      `cargo clippy -p fleet-pki --all-targets --features post-quantum -- -D warnings` pass.

## Read first

- Touches: `crates/fleet-pki/src/ml_dsa.rs`, its test module only. The ADRs of the old path
  `crates/fleet-core/src/x509/` bind it too
  ([DEV-eight-crates-tls-pki-apart §28](../../adr/DEV-eight-crates-tls-pki-apart.md)).
- [SEC-agent-plane-ml-dsa-chains §3](../../adr/SEC-agent-plane-ml-dsa-chains.md), for the
  key provider that loads the seed form of RFC 9881. The new tests carry the marker
  `Verifies: SEC-agent-plane-ml-dsa-chains`, as the neighbouring tests do.
- The golden path: the existing tests of `crates/fleet-pki/src/ml_dsa.rs`, and the key tests of
  `crates/fleet-tls/src/ml_dsa.rs`, which build a seed-form key from a seed. The v2 form can be
  built with `ml_dsa::pkcs8::PrivateKeyInfoRef` and its `public_key` field. The v1 form with
  attributes has to be built as DER by hand: `pkcs8` 0.11's `PrivateKeyInfo` has no attributes
  field, and its decoder drops `[0]` attributes.
- The doubt "Key loading through `fleet-pki` accepts slightly more than the old prefix match" in
  the hand-off of #279.

## Blocked by

- None (can start immediately)

## Mode

with the human.
[DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)
caps open unattended work at zero. Without that cap, the ticket would qualify: a test decides
it, and one revert undoes it. Stop and hand off if either form is refused, because that
contradicts the human's decision. Stop also if pinning a form needs a change to shipped code.
