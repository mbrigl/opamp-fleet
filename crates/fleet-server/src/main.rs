//! `server`: the Server's start and commands ([`fleet_server::program`]) with the stores this
//! program can open: the files under `data_dir`. A configuration that names PostgreSQL or S3 is
//! refused, naming `server-ha` (SRV-ha-server-own-crate §5).

mod os;

use fleet_server::files;
use fleet_server::program::{run, Program, SharedIn};

/// The version this build reports, e.g. `1.2.3+a1b2c3d` or `1.2.3-dev+b4e5f6a`: the one place
/// this program reads the `OPAMP_PRODUCT_RELEASE` its build script bakes in
/// (OPS-each-program-stamps-its-version §5). The library bakes none and takes it in [`Program`].
fn version() -> &'static str {
    env!("OPAMP_PRODUCT_RELEASE")
}

fn main() {
    // Before any other thread starts.
    os::cap_malloc_arenas();
    run(&Program {
        name: "server",
        version: version(),
        since_boot: os::since_boot,
        echo_off: os::echo_off,
        open: files::open,
        verify_audit: None,
        commands: &[],
        shared_in: Some(SharedIn {
            program: "server-ha",
            commands: &["migrate-to-postgres", "blobs-to-s3"],
        }),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The baked string has the shape OPS-each-program-stamps-its-version prescribes, checked with
    /// the parser the rest of the project judges it by rather than a second grammar.
    // Verifies: OPS-each-program-stamps-its-version
    #[test]
    fn the_baked_version_has_the_prescribed_shape() {
        let full = version();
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
