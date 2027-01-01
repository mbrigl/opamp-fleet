// The version `opamp-fleetctl` reports, baked in as `OPAMP_PRODUCT_RELEASE`
// (OPS-each-program-stamps-its-version §4 and §5). `cargo:rustc-env` reaches only the targets of
// the crate whose script emitted it, so each program stamps its own.

fn main() {
    stamp_version();
}

/// Stamps the version this build reports as `OPAMP_PRODUCT_RELEASE`, through the one function
/// every program's build script calls and none restates (OPS-each-program-stamps-its-version §4).
/// The base is `[workspace.package] version` of `Cargo.toml`, which Cargo hands a build script as
/// `CARGO_PKG_VERSION`; `OPAMP_PRODUCT_VERSION` overrides it (OPS-each-program-stamps-its-version
/// §1).
fn stamp_version() {
    let base = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
    let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
    if let Err(error) = hivevm_release::build::stamp(
        &base,
        &dir,
        "OPAMP_PRODUCT_VERSION",
        "OPAMP_PRODUCT_RELEASE",
    ) {
        let mut message = error.to_string();
        let mut cause = std::error::Error::source(&error);
        while let Some(next) = cause {
            message.push_str(&format!(": {next}"));
            cause = next.source();
        }
        eprintln!("cannot resolve the build version: {message}");
        std::process::exit(1);
    }
}
