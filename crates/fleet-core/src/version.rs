//! The version this build reports (OPS-each-program-stamps-its-version).
//!
//! A version this project produces looks like `1.2.3`, `1.2.3+a1b2c3d`, or `1.2.3-dev+a1b2c3d`
//! (OPS-each-program-stamps-its-version). Its grammar, its ordering and its identity are
//! `hivevm_release::version`'s (DEV-client-server-own-repositories §10). What stays here until step
//! 2 of DEV-client-server-own-repositories §17 is the value `build.rs` bakes in, which every
//! surface on either end reads rather than `CARGO_PKG_VERSION`, which knows nothing of tags or
//! commits.

/// The version this build reports, e.g. `1.2.3+a1b2c3d` or `1.2.3-dev+b4e5f6a`.
///
/// The one place either binary states its version (OPS-each-program-stamps-its-version): the OpAMP
/// `service.version` attribute, both CLIs' `--version` output, and the install layout of
/// CLT-service-accounts-sysusers-network all call this.
///
/// It is resolved at compile time by this crate's `build.rs` — the base from `Cargo.toml`
/// (OPS-each-program-stamps-its-version), the `-dev` marker and the commit short-hash from git — so
/// a binary carries the answer rather than looking for a repository that is not there when it runs.
#[must_use]
pub fn current() -> &'static str {
    env!("OPAMP_PRODUCT_RELEASE")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The baked string has the shape OPS-each-program-stamps-its-version prescribes, checked with
    /// the parser the rest of the project judges it by rather than a second grammar.
    // Verifies: OPS-each-program-stamps-its-version
    #[test]
    fn the_baked_version_has_the_prescribed_shape() {
        let full = current();
        let parsed = hivevm_release::version::parse(full)
            .unwrap_or_else(|| panic!("{full:?} is not a version"));
        assert!(
            matches!(parsed.prerelease, None | Some("dev")),
            "{full:?}: an unexpected pre-release"
        );
        // Builds inside a repository (all local and CI builds) carry the commit short-hash.
        if let Some(metadata) = parsed.build {
            assert_eq!(metadata.len(), 7, "{full:?}: metadata is not a short hash");
            assert!(metadata.bytes().all(|b| b.is_ascii_hexdigit()));
        }
    }
}
