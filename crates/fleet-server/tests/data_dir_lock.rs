//! One Server per data directory (SRV-one-server-per-data-dir), on the real binary: a second one on
//! the same directory fails its start and changes nothing, the offline commands fail beside a
//! running Server, and the lock ends with the process that held it.

mod ports;

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::mpsc;
use std::time::Duration;

/// Kills the server on drop, so a failing assertion never leaks the process.
struct ServerUnderTest(Child);

impl Drop for ServerUnderTest {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Writes `<name>.toml` for a Server on `data`, on ports of its own: its path, and the port of its
/// Operator plane.
fn configured(dir: &Path, name: &str, data: &Path) -> (PathBuf, u16) {
    let (cert, key) = (dir.join("cert.pem"), dir.join("key.pem"));
    if !cert.exists() {
        let made = rcgen::generate_simple_self_signed(vec!["127.0.0.1".to_string()])
            .expect("a self-signed certificate");
        std::fs::write(&cert, made.cert.pem()).expect("write cert");
        std::fs::write(&key, made.signing_key.serialize_pem()).expect("write key");
    }
    let operator = ports::spare_port();
    let config = dir.join(format!("{name}.toml"));
    std::fs::write(
        &config,
        format!(
            "listen = \"127.0.0.1:{agent}\"\ndata_dir = {data:?}\n\
             [tls]\ncert_file = {cert:?}\nkey_file = {key:?}\nclient_ca_file = {cert:?}\n\
             [rest]\nlisten = \"127.0.0.1:{operator}\"\n",
            agent = ports::spare_port(),
        ),
    )
    .expect("write the configuration");
    (config, operator)
}

fn server() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_server"));
    command
        .env_remove("FLEET_SERVER_CONFIG")
        .env("RUST_LOG", "info")
        .stdin(Stdio::null());
    command
}

/// Starts the Server on `config` and waits until it serves.
fn serving(config: &Path) -> ServerUnderTest {
    let mut server = ServerUnderTest(
        server()
            .arg("--config")
            .arg(config)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start the server"),
    );
    let (lines, logged) = mpsc::channel();
    let stderr = server.0.stderr.take().expect("stderr");
    // Read to the end: once its reader is gone, the Server's log cannot be written.
    std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            let _ = lines.send(line);
        }
    });
    let mut seen = Vec::new();
    loop {
        match logged.recv_timeout(Duration::from_secs(60)) {
            Ok(line) if line.contains("serving the REST API") => return server,
            Ok(line) => seen.push(line),
            Err(_) => panic!("the server never came up:\n{}", seen.join("\n")),
        }
    }
}

/// Runs the Server on `config`, whose start has to fail: what it wrote on stderr. One that serves
/// instead is stopped after a minute and fails the test.
fn refused(config: &Path) -> String {
    let mut server = ServerUnderTest(
        server()
            .arg("--config")
            .arg(config)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start the server"),
    );
    let mut stderr = server.0.stderr.take().expect("stderr");
    let (text, read) = mpsc::channel();
    std::thread::spawn(move || {
        let mut all = String::new();
        let _ = std::io::Read::read_to_string(&mut stderr, &mut all);
        let _ = text.send(all);
    });
    let stderr = read
        .recv_timeout(Duration::from_secs(60))
        .expect("the server ends");
    let status = server.0.wait().expect("the exit status");
    assert_eq!(status.code(), Some(1), "{stderr}");
    assert!(!stderr.contains("serving the"), "{stderr}");
    stderr
}

/// Every path under `root` with a file's bytes, but those of the locked `server.lock`, which
/// Windows lets nobody read.
fn tree(root: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut found = BTreeMap::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).expect("read") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                dirs.push(path.clone());
                found.insert(path, None);
            } else if path.ends_with("server.lock") {
                found.insert(path, None);
            } else {
                let bytes = std::fs::read(&path).expect("read");
                found.insert(path, Some(bytes));
            }
        }
    }
    found
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// A second Server on one data directory, with ports of its own, ends naming the directory and
/// changes no file there, while the first serves on. Once the first was killed, the next starts,
/// with `server.lock` still there.
/// Verifies: SRV-one-server-per-data-dir
#[test]
fn a_second_server_on_one_data_dir_fails_its_start() {
    let dir = tempfile::tempdir().expect("tempdir");
    let data = dir.path().join("data");
    let (first, operator) = configured(dir.path(), "first", &data);
    let (second, _) = configured(dir.path(), "second", &data);

    let mut running = serving(&first);
    let before = tree(&data);
    let error = refused(&second);
    assert!(error.contains("held by another process"), "{error}");
    assert!(error.contains(&data.display().to_string()), "{error}");
    assert_eq!(tree(&data), before, "the second changed the directory");
    assert!(running.0.try_wait().expect("status").is_none());
    std::net::TcpStream::connect(("127.0.0.1", operator)).expect("the first serves on");

    drop(running);
    assert!(data.join("server.lock").is_file(), "the file stays");
    let _next = serving(&second);
}

/// A `server.lock` that cannot be opened, as a directory stands in its place, fails the start
/// naming the data directory.
/// Verifies: SRV-one-server-per-data-dir
#[test]
fn a_lock_that_cannot_be_taken_fails_the_start() {
    let dir = tempfile::tempdir().expect("tempdir");
    let data = dir.path().join("data");
    std::fs::create_dir_all(data.join("server.lock")).expect("in the way");
    let (config, _) = configured(dir.path(), "server", &data);
    let error = refused(&config);
    assert!(
        error.contains(&format!("cannot lock {}", data.display())),
        "{error}"
    );
}

/// Beside a running Server every command that writes its data directory or copies from it fails
/// and changes nothing there, and `server audit-verify`, which takes no lock, reads its record. No
/// store is reached. A command that reads is refused by the lock. One that writes already finds the
/// directory not empty; that it takes the lock is decided on an empty one, by
/// `a_migration_takes_the_lock_of_an_empty_data_dir` and, with a database,
/// `a_copy_that_fails_leaves_the_database_without_the_servers_tables`.
/// Verifies: SRV-one-server-per-data-dir
#[test]
fn the_offline_commands_fail_beside_a_running_server() {
    let dir = tempfile::tempdir().expect("tempdir");
    let data = dir.path().join("data");
    let (config, _) = configured(dir.path(), "server", &data);
    let password = dir.path().join("password");
    std::fs::write(&password, "secret").expect("password");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&password, std::fs::Permissions::from_mode(0o600)).expect("chmod");
    }
    let files = format!(
        "[tls]\ncert_file = \"cert.pem\"\nkey_file = \"key.pem\"\nclient_ca_file = \"ca.pem\"\n\
         [database]\nstore = \"postgres\"\n[database.postgres]\nhost = \"127.0.0.1\"\nport = 1\n\
         dbname = \"fleet\"\nuser = \"fleet\"\npassword_file = {password:?}\ntls = false\n"
    );
    let on_files = dir.path().join("postgres.toml");
    std::fs::write(&on_files, &files).expect("write");
    let on_bucket = dir.path().join("bucket.toml");
    std::fs::write(
        &on_bucket,
        format!(
            "{files}[blobs]\nstore = \"s3\"\n[blobs.s3]\nendpoint = \"http://127.0.0.1:1\"\n\
             bucket = \"fleet\"\nregion = \"us-east-1\"\n"
        ),
    )
    .expect("write");
    let old = dir.path().join("old");
    std::fs::create_dir(&old).expect("old");
    let new = dir.path().join("new");
    let from_to = |from: &Path, to: &Path| {
        server()
            .arg("migrate-to-postgres")
            .arg("--from")
            .arg(from)
            .arg("--data-dir")
            .arg(to)
            .arg("--config")
            .arg(&on_files)
            .output()
            .expect("run")
    };

    let _running = serving(&config);
    let before = tree(&data);

    for reads in [
        from_to(&data, &new),
        server()
            .arg("blobs-to-s3")
            .arg("--data-dir")
            .arg(&data)
            .arg("--config")
            .arg(&on_bucket)
            .output()
            .expect("run"),
    ] {
        assert_eq!(reads.status.code(), Some(1), "{reads:?}");
        assert!(
            stderr(&reads).contains("held by another process"),
            "{reads:?}"
        );
    }
    for writes in [
        from_to(&old, &data),
        server()
            .arg("migrate")
            .arg("--config-dir")
            .arg(&old)
            .arg("--packages-dir")
            .arg(&old)
            .arg("--data-dir")
            .arg(&data)
            .output()
            .expect("run"),
    ] {
        assert_eq!(writes.status.code(), Some(1), "{writes:?}");
        assert!(
            stderr(&writes).contains(&data.display().to_string()),
            "{writes:?}"
        );
    }
    let verified = server()
        .arg("audit-verify")
        .arg(data.join("audit"))
        .output()
        .expect("run");
    assert!(verified.status.success(), "{verified:?}");
    assert_eq!(tree(&data), before, "a command changed the directory");

    // A directory without `server.lock` is read without one, and left without one.
    let unreachable = from_to(&old, &new);
    assert!(
        stderr(&unreachable).contains("127.0.0.1:1"),
        "{unreachable:?}"
    );
    assert_eq!(tree(&old), BTreeMap::new());
}
