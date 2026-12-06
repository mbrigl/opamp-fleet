# The ML-DSA-65 key code stands twice, in opamp and in fleet-core

**Kind:** idea.

**Observed.** On 2026-12-06, ticket 03 of `certificates-ml-dsa` gave `fleet-core` its own copy of
two pieces of `opamp`'s ML-DSA-65 code:

- the adapter that makes `ring`'s system random source a `rand_core` 0.10 `TryCryptoRng`, which
  hedges every ML-DSA signature (`SystemRandom` and `Unavailable`, about 30 lines);
- the loading of a PKCS#8 key in the `seed` form. `opamp` matches the 22-byte prefix of the seed
  form by hand, and `fleet-core` reads the key with `ml-dsa`'s own PKCS#8 decoder.

`fleet-core` does not depend on `opamp`, and `opamp` does not depend on `fleet-core`, so neither
copy can call the other. A fix in one copy can miss the other. A home both crates depend on, or a
dependency of one on the other, would remove the second copy.

**Where.** `crates/opamp/src/tls/ml_dsa.rs` (`SystemRandom`, `seed_of`, `SEED_PKCS8_PREFIX`) and
`crates/fleet-core/src/x509/ml_dsa.rs` (`SystemRandom`, `MlDsaKey::from_pkcs8_der`).
