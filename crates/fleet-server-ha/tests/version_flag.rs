//! `server-ha --version` states the version this build is (OPS-each-program-stamps-its-version), as
//! `server --version` does.

use std::process::Command;

/// Verifies: OPS-each-program-stamps-its-version
#[test]
fn the_version_flag_prints_the_baked_version_and_nothing_of_its_own() {
    let out = Command::new(env!("CARGO_BIN_EXE_server-ha"))
        .arg("--version")
        .output()
        .expect("run the server-ha binary");
    assert!(out.status.success(), "--version exited {:?}", out.status);
    let printed = String::from_utf8(out.stdout).expect("utf-8 output");
    assert_eq!(
        printed.trim(),
        format!("server-ha {}", fleet_server_ha::version::current())
    );
}
