# Post-quantum code in one place, chosen at run time by the products

**Kind:** idea.

**Observed.** The `post-quantum` feature is a compile switch that runs through eight crates. On
2026-12-09, `cfg(feature = "post-quantum")` stood at 209 places, 186 in `src/` and 23 in
`tests/`:

| Crate | Places |
|---|---|
| fleet-server | 84 |
| fleet-tools | 50 |
| fleet-agent | 33 |
| fleet-pki | 14 |
| opamp | 11 |
| fleet-tls | 9 |
| fleet-transport | 6 |
| fleet-core | 2 |

So `scripts/check-rust.sh` builds, tests and lints the workspace a second time with the feature.
In a full run that day, the default pass ran 3079 tests and the `post-quantum` pass 3106. Only 27
of the tests are its own, yet the second pass cost about two minutes of tests and much of the
build and lint time. It also cost about half of the ~150 GB that the run left in
`target/debug`. That fill of the disk made the pre-push hook fail twice the same day.

The feature itself stays the product's. It carries the decisions of
[PKG-signatures-hybrid-ml-dsa](../adr/PKG-signatures-hybrid-ml-dsa.md),
[SEC-agent-plane-ml-dsa-chains](../adr/SEC-agent-plane-ml-dsa-chains.md) and
[SEC-key-exchange-hybrid-ml-kem](../adr/SEC-key-exchange-hybrid-ml-kem.md). A default build
carries no ML-KEM code because `libcrux-ml-kem` has had no independent audit and its NEON code is
not verified. What the human questioned on 2026-12-09 is the form: a switch spread through the
products, rather than an element of its own.

**The direction the human agreed with.**

1. **One place for the post-quantum cryptography.** The ML-KEM group and ML-DSA signing and
   verification live in one crate, or in `fleet-tls` and `fleet-pki` alone. Only that place
   names `libcrux` and the ML-DSA code.
2. **The products choose at run time.** `fleet-server`, `fleet-agent`, `fleet-tools`, `opamp`
   and `fleet-core` name an interface: which signature schemes and which key exchange groups are
   on offer. They carry no `cfg` branch of their own for it. Configuration, or the provider
   handed in, decides whether post-quantum is on.
3. **The feature stays, at the binary and the post-quantum place only.** A default build still
   carries no ML-KEM code, as SEC-key-exchange-hybrid-ml-kem decides. Only the build of the
   binaries and of the one place differ, not the code of the products.
4. **Tests where the code is.** The post-quantum tests run in its own crate, plus a few
   end-to-end tests with the feature on. The products' tests run once. The second pass of the
   whole workspace falls away without leaving the local gate.

**Weighed and left.**

- **Post-quantum always compiled in, switched off by default.** One build and one test run, the
  simplest form. A default binary would then carry the unaudited ML-KEM code, against
  SEC-key-exchange-hybrid-ml-kem.
- **The second pass in CI only.** Proposed on 2026-12-09 as an ADR and discarded by the human the
  same day. It moves the cost and leaves the spread.

**Where.**

- the 186 places in `src/` and the 23 in `tests/` named above;
- the `post-quantum` features in the `Cargo.toml` of the eight crates;
- the `post-quantum` pass, the dependency graph checks and the lints per feature set of
  `scripts/check-rust.sh`, and the post-quantum list of the release workflow;
- an ADR that supersedes the parts of the three ADRs above and of
  [DEV-nine-crates-transport-apart](../adr/DEV-nine-crates-transport-apart.md) that name the
  feature per crate.

**Not verified.**

- How many of the 186 places in `src/` are logic, and how many are imports, test modules or
  documentation. The effort depends on it.
- Whether rustls lets a provider pass the hybrid group at run time without a second build of the
  products.
- How much of `target/debug` the post-quantum pass alone accounts for. The "about half" above is
  an estimate from the two passes, not a measurement.
