# The self-update tests clone the repository and build the Client a second time

**Kind:** idea. Large gain, but close to a security decision; not a quick change.

**Observed.** The 21 tests of `crates/fleet-agent/tests/self_update_e2e.rs` run one at a time
behind a lock file, so they set the length of the test phase of `scripts/check-rust.sh`, about two
minutes on 2026-12-09. Two of them take a newer Client from
`crates/fleet-agent/tests/self_updating/mod.rs`, which clones the repository and runs
`cargo build -p fleet-agent --bin supervisor` with `OPAMP_PRODUCT_VERSION` set and a target
directory of its own. The file's own comment calls it "a whole workspace, minutes of every
core". It also explains part of `target/tmp`, 3.9 GB that day.

**Ideas, to weigh.**

- Build the newer Client once per run and share it between the tests and the passes.
- Derive the newer Client from the binary already built, for example from a version mark of
  fixed length that the test rewrites in a copy.

**Constraint.** The product version is baked in at build time
([OPS-cargo-decides-product-version](../adr/OPS-cargo-decides-product-version.md)), and the floor
against a downgrade rests on it (Q-6). No idea here may add a version the running binary reads
from its environment or its configuration.

**Not verified.** Whether a rewritten mark survives the checks the binary makes of itself, and how
much of the two minutes the build accounts for.
