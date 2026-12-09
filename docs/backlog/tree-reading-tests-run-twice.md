# The tests that read the tree run twice in a scoped check

**Kind:** idea. Moderate gain; it touches the order the checks rely on, so not a quick change.

**Observed.** On 2026-12-09, 17 test files of `crates/*/tests/` read the tree through
`CARGO_MANIFEST_DIR`, 11 of them marked `//! Structural:`. Under `--changed`,
`scripts/check-rust.sh` runs each of them on its own with `cargo test --workspace --test <name>`:
the structural ones first, so a refusal comes before the build, and the others in every scope
([DEV-local-checks-scope-affected-crates §7](../adr/DEV-local-checks-scope-affected-crates.md)).
Where their crate is affected, the nextest run of the default pass runs them again. Each call
builds with the feature unification of the whole workspace, which differs from that of a `-p`
selection, so the run builds the shared crates one more time.

**Idea.** Keep the early run of the structural tests. Run the other tree-reading tests inside the
nextest run of the default pass, added to its selection where their crate is not affected, instead
of one `cargo test --workspace` call each.

**Where.** `scripts/check-rust.sh` and its self-test; the clause 7 of the ADR above.

**Not verified.** How long the 17 calls take apart from the build they share with the rest.
