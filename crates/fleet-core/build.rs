// The version this build reports (OPS-each-program-stamps-its-version), baked in as
// `OPAMP_PRODUCT_RELEASE` and read back through `fleet_core::version::current`.
//
// The resolution is `hivevm_release::build::stamp`'s, which every program's build script calls and
// none restates (OPS-each-program-stamps-its-version §4). It stays in the crate both binaries
// depend on until each program takes a build script of its own, before step 2 of
// DEV-client-server-own-repositories §17 is done (OPS-each-program-stamps-its-version §15):
// `cargo:rustc-env` reaches only the crate whose script emitted it.

use std::error::Error;

fn main() {
    // The base is `[workspace.package] version` of `Cargo.toml`, which Cargo hands a build script
    // as `CARGO_PKG_VERSION`; `OPAMP_PRODUCT_VERSION` overrides it
    // (OPS-each-program-stamps-its-version §1).
    let base = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
    let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
    if let Err(error) = hivevm_release::build::stamp(
        &base,
        &dir,
        "OPAMP_PRODUCT_VERSION",
        "OPAMP_PRODUCT_RELEASE",
    ) {
        let mut message = error.to_string();
        let mut cause = error.source();
        while let Some(next) = cause {
            message.push_str(&format!(": {next}"));
            cause = next.source();
        }
        eprintln!("cannot resolve the build version: {message}");
        std::process::exit(1);
    }
}
