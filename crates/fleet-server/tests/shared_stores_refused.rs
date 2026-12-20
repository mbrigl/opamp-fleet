//! `server` keeps its state in files alone (SRV-ha-server-own-crate §5), on the real program: a
//! configuration that names PostgreSQL or S3, and each command on those stores, is refused naming
//! the key and `server-ha`, before the program writes or opens anything.

use std::path::Path;
use std::process::{Command, Output, Stdio};

/// What a Server on files needs. None of the files it names exists, so a start that read one would
/// name it.
const FILES: &str = "listen = \"127.0.0.1:0\"\ndata_dir = \"data\"\n\
                     [tls]\ncert_file = \"cert.pem\"\nkey_file = \"key.pem\"\n\
                     client_ca_file = \"ca.pem\"\n";

/// Runs `server` in `dir` on `server.toml` there, with `variables` in its environment.
fn server(dir: &Path, args: &[&str], variables: &[(&str, &str)]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_server"))
        .current_dir(dir)
        .args(args)
        .env_remove("FLEET_SERVER_CONFIG")
        .env("RUST_LOG", "info")
        .envs(variables.iter().copied())
        .stdin(Stdio::null())
        .output()
        .expect("run server")
}

/// Holds `output` to a refusal in one line that names `key` and `server-ha`, and `dir` to its one
/// file.
fn refused(dir: &Path, output: &Output, key: &str) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{key}: {stderr}");
    assert!(stderr.contains(key), "{key}: {stderr}");
    assert!(stderr.contains("server-ha"), "{key}: {stderr}");
    assert_eq!(stderr.lines().count(), 1, "nothing before it: {stderr}");
    let left: Vec<_> = std::fs::read_dir(dir)
        .expect("the directory")
        .map(|entry| entry.expect("entry").file_name())
        .collect();
    assert_eq!(left, ["server.toml"], "{key}: nothing is written");
}

/// Every way a document names PostgreSQL or S3, complete or not, beside the right store or not.
const SHARED: [(&str, &str); 8] = [
    (
        "[database] store = \"postgres\"",
        "[database]\nstore = \"postgres\"\n[database.postgres]\nhost = \"127.0.0.1\"\n\
         dbname = \"fleet\"\nuser = \"fleet\"\npassword_file = \"password\"\ntls = false\n",
    ),
    (
        "[database] store = \"postgres\"",
        "[database]\nstore = \"postgres\"\n",
    ),
    ("[database.postgres]", "[database.postgres]\n"),
    (
        "[database.postgres]",
        "[database]\nstore = \"fs\"\n[database.postgres]\nno_such_key = 1\n",
    ),
    (
        "[blobs] store = \"s3\"",
        "[blobs]\nstore = \"s3\"\n[blobs.s3]\nendpoint = \"https://s3.example\"\n\
         bucket = \"fleet\"\nregion = \"eu\"\n",
    ),
    ("[blobs] store = \"s3\"", "[blobs]\nstore = \"s3\"\n"),
    ("[blobs.s3]", "[blobs.s3]\n"),
    (
        "[blobs.s3]",
        "[blobs]\nstore = \"fs\"\n[blobs.s3]\nbucket = \"fleet\"\n",
    ),
];

/// Verifies: SRV-ha-server-own-crate
#[test]
fn a_file_that_names_a_shared_store_stops_server_naming_server_ha() {
    for (key, stores) in SHARED {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("server.toml"), format!("{FILES}{stores}")).expect("write");
        for args in [
            &[][..],
            &["--config", "server.toml"],
            &["audit-verify", "--config", "server.toml"],
            &["pki", "status"],
        ] {
            refused(dir.path(), &server(dir.path(), args, &[]), key);
        }
    }
}

/// Verifies: SRV-ha-server-own-crate
#[test]
fn an_environment_that_names_a_shared_store_stops_server_naming_server_ha() {
    for (key, name, value) in [
        (
            "[database] store = \"postgres\"",
            "FLEET_SERVER__DATABASE__STORE",
            "postgres",
        ),
        (
            "[database.postgres]",
            "FLEET_SERVER__DATABASE__POSTGRES__HOST",
            "127.0.0.1",
        ),
        (
            "[database] store = \"postgres\"",
            "FLEET_SERVER__DATABASE",
            "{store = \"postgres\"}",
        ),
        ("[blobs] store = \"s3\"", "FLEET_SERVER__BLOBS__STORE", "s3"),
        ("[blobs.s3]", "FLEET_SERVER__BLOBS__S3__BUCKET", "fleet"),
    ] {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("server.toml"), FILES).expect("write");
        refused(dir.path(), &server(dir.path(), &[], &[(name, value)]), key);

        // A container has no file, and all of it in its environment.
        let alone = tempfile::tempdir().expect("tempdir");
        let output = server(alone.path(), &[], &[(name, value)]);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{key}: {stderr}");
        assert!(stderr.contains(key), "{key}: {stderr}");
        assert!(stderr.contains("server-ha"), "{key}: {stderr}");
        assert_eq!(
            std::fs::read_dir(alone.path())
                .expect("the directory")
                .count(),
            0,
            "{key}: nothing is written"
        );
    }
}

/// Verifies: SRV-ha-server-own-crate
#[test]
fn a_key_of_a_shared_store_beside_files_is_refused_naming_server_ha() {
    for (key, before, after) in [
        (
            "lease_renew_secs",
            "",
            "[database]\nlease_renew_secs = 10\n",
        ),
        ("lease_secs", "", "[database]\nlease_secs = 30\n"),
        (
            "presence_interval_secs",
            "",
            "[database]\npresence_interval_secs = 30\n",
        ),
        ("pool_size", "", "[database]\npool_size = 16\n"),
        ("[audit] retain_days", "", "[audit]\nretain_days = 30\n"),
        (
            "[database] store must be",
            "",
            "[database]\nstore = \"Postgres\"\n",
        ),
        ("[blobs] store must be", "", "[blobs]\nstore = \"S3\"\n"),
        ("planes names the Agent plane", "planes = [\"agent\"]\n", ""),
        (
            "planes names the Operator plane",
            "planes = [\"operator\"]\n",
            "",
        ),
    ] {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(
            dir.path().join("server.toml"),
            format!("{before}{FILES}{after}"),
        )
        .expect("write");
        refused(dir.path(), &server(dir.path(), &[], &[]), key);
    }
}

/// The commands that copy into a shared store are `server-ha`'s: `server` names it, whatever their
/// arguments, and its usage lists none of them.
/// Verifies: SRV-ha-server-own-crate
#[test]
fn a_command_on_a_shared_store_is_refused_naming_server_ha() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("server.toml"), FILES).expect("write");
    for command in ["migrate-to-postgres", "blobs-to-s3"] {
        for args in [&[command][..], &[command, "--config", "server.toml"]] {
            refused(dir.path(), &server(dir.path(), args, &[]), command);
        }
    }
    let usage = server(dir.path(), &["--help"], &[]);
    assert_eq!(usage.status.code(), Some(2), "{usage:?}");
    let usage = String::from_utf8_lossy(&usage.stderr);
    for other in ["postgres", "s3", "server-ha", "audit-verify --config"] {
        assert!(!usage.contains(other), "{usage}");
    }
}
