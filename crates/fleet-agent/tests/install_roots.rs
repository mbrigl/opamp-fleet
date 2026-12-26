//! `service install` against a `supervisor.toml` the service's account rewrote
//! (CLT-installed-service-and-layout, CLT-service-accounts-sysusers-network §1):
//! driven through the real command line, because the refusal is only worth anything
//! if it comes before the install has created, restricted or handed over a thing.
//!
//! Linux only: the command is run at `--user` scope with every per-user location in a temporary
//! directory, so that it can never register anything on the host running the test. On macOS a
//! user-scope install would load a job into the real user session, and Windows has no user-scope
//! service at all.
#![cfg(target_os = "linux")]

use std::path::Path;
use std::process::{Command, Output};

/// Runs `service install --user --root <root>` against `config`, with every per-user location
/// pointed into `home` so that nothing outside the test's directory is touched.
fn install(config: &Path, root: &Path, home: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_supervisor"))
        .arg("--config")
        .arg(config)
        .args(["service", "install", "--user", "--root"])
        .arg(root)
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("XDG_DATA_HOME", home.join(".local/share"))
        .env_remove("XDG_RUNTIME_DIR")
        .env_remove("DBUS_SESSION_BUS_ADDRESS")
        .output()
        .expect("run the client")
}

/// A state directory the file names outside the install's roots is refused, naming it and
/// `--state-dir`, and the install has created nothing: not the root, not that directory.
/// Verifies: CLT-installed-service-and-layout, CLT-service-accounts-sysusers-network
#[test]
fn an_install_refuses_a_state_directory_the_file_names_outside_its_roots_before_any_change() {
    let dir = tempfile::tempdir().expect("tempdir");
    let home = dir.path().join("home");
    let root = dir.path().join("root");
    let outside = dir.path().join("elsewhere");
    let config = dir.path().join("supervisor.toml");
    std::fs::create_dir_all(&home).expect("home");
    std::fs::write(&config, format!("state_dir = '{}'\n", outside.display())).expect("write");

    let output = install(&config, &root, &home);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "the install went ahead: {stderr}");
    assert!(
        stderr.contains("refusing the state directory")
            && stderr.contains(&outside.display().to_string())
            && stderr.contains("--state-dir"),
        "{stderr}"
    );
    assert!(
        !root.exists(),
        "the install created its root before refusing"
    );
    assert!(
        !outside.exists(),
        "the install created the refused directory"
    );
}

/// `service install --endpoint` with `--proxy`, `--no-proxy`, `--proxy-username` and
/// `--proxy-password-file` writes `[proxy]` into the file it creates and the password file's first
/// line into a copy in the data root, readable by its owner alone, which `password_file` names. No
/// command line holds the password, since every flag takes a path, and nothing the install prints
/// holds it either (CLT-proxy-tunnel-in-fleet-transport §10).
///
/// The fleet's files hold a bootstrap pair that is no certificate, so the install stops at its
/// enrolment, after it wrote the file and the copy and before it stages or registers anything.
/// Verifies: CLT-proxy-tunnel-in-fleet-transport
#[test]
fn an_install_with_the_proxy_options_copies_the_password_file_and_prints_no_password() {
    const PASSWORD: &str = "pr0xy-cli-password";
    let dir = tempfile::tempdir().expect("tempdir");
    let home = dir.path().join("home");
    let root = dir.path().join("root");
    let fleet = dir.path().join("fleet");
    let password_file = dir.path().join("proxy.pass");
    std::fs::create_dir_all(&home).expect("home");
    std::fs::create_dir_all(&fleet).expect("fleet files");
    for name in ["bootstrap.pem", "bootstrap-key.pem"] {
        std::fs::write(fleet.join(name), "no certificate\n").expect("write");
    }
    std::fs::write(&password_file, format!("{PASSWORD}\nsecond line\n")).expect("write");
    let args = [
        "service".into(),
        "install".into(),
        "--user".into(),
        "--root".into(),
        root.clone().into_os_string(),
        "--endpoint".into(),
        "wss://127.0.0.1:9/v1/opamp".into(),
        "--fleet-files".into(),
        fleet.into_os_string(),
        "--proxy".into(),
        "http://127.0.0.1:3128".into(),
        "--no-proxy".into(),
        "fleet.lan, 10.0.0.0/8".into(),
        "--proxy-username".into(),
        "fleet".into(),
        "--proxy-password-file".into(),
        password_file.into_os_string(),
    ];
    assert!(
        !args
            .iter()
            .any(|arg| arg.to_string_lossy().contains(PASSWORD)),
        "the command line holds the password"
    );
    let output = Command::new(env!("CARGO_BIN_EXE_supervisor"))
        .args(&args)
        .env("HOME", &home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("XDG_DATA_HOME", home.join(".local/share"))
        .env_remove("XDG_RUNTIME_DIR")
        .env_remove("DBUS_SESSION_BUS_ADDRESS")
        .output()
        .expect("run the client");
    let printed = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !output.status.success() && printed.contains("no certificates"),
        "the install did not stop at its enrolment: {printed}"
    );
    assert!(!printed.contains(PASSWORD), "{printed}");
    assert!(!root.join("versions").exists(), "nothing was staged");

    let copy = root.join("proxy-password");
    assert_eq!(
        std::fs::read_to_string(&copy).expect("the copy"),
        format!("{PASSWORD}\n")
    );
    use std::os::unix::fs::PermissionsExt as _;
    let mode = std::fs::metadata(&copy).expect("meta").permissions().mode();
    assert_eq!(mode & 0o777, 0o600, "readable by its owner alone");
    let text = std::fs::read_to_string(root.join("supervisor.toml")).expect("the file");
    assert!(!text.contains(PASSWORD), "{text}");
    let written: toml::Table = text.parse().expect("TOML");
    let proxy = written["proxy"].as_table().expect("[proxy]");
    assert_eq!(proxy["url"].as_str(), Some("http://127.0.0.1:3128"));
    assert_eq!(
        proxy["no_proxy"].as_array().map(|list| list
            .iter()
            .filter_map(toml::Value::as_str)
            .collect::<Vec<_>>()),
        Some(vec!["fleet.lan", "10.0.0.0/8"])
    );
    assert_eq!(proxy["username"].as_str(), Some("fleet"));
    assert_eq!(
        proxy["password_file"].as_str(),
        Some(copy.to_str().expect("UTF-8"))
    );
}
