//! The version `opamp-fleetctl` reports (OPS-each-program-stamps-its-version §5): the value its
//! build script bakes in, which every surface that states a version reads rather than
//! `CARGO_PKG_VERSION`, which knows nothing of tags or commits. Its grammar, its ordering and its
//! identity are `hivevm_release::version`'s.

/// The version this build reports, e.g. `1.2.3+a1b2c3d` or `1.2.3-dev+b4e5f6a`: the one place
/// this program reads `OPAMP_PRODUCT_RELEASE`.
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
