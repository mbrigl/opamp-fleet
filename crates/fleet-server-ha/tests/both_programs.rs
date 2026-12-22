//! `server` and `server-ha` are one Server on files (SRV-ha-server-own-crate §4), on the real
//! programs: each serves what the other left, and every command they share answers alike.
//! `server-ha` alone takes a lease on PostgreSQL and copies a data directory into a shared store
//! (§5); what `server` answers there is tested in its crate. Cargo builds `server` here as an
//! example of this crate, from the one source of `fleet-server`, since a crate's tests see only its
//! own programs. A run of one target alone (`--test`) builds no example, so run the crate's tests
//! whole.
//!
//! The tests on PostgreSQL skip, saying so, where no database is named.
#![cfg(unix)]

#[path = "../../fleet-server/tests/ports/mod.rs"]
mod ports;
mod role;

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use role::Role;

/// The two programs, by the name each prints.
const PROGRAMS: [&str; 2] = ["server", "server-ha"];

fn program(name: &str) -> Command {
    let ha = Path::new(env!("CARGO_BIN_EXE_server-ha"));
    let path = match name {
        "server-ha" => ha.to_path_buf(),
        _ => ha.with_file_name("examples").join(name),
    };
    assert!(path.is_file(), "{} is not built", path.display());
    let mut command = Command::new(path);
    command
        .env_remove("FLEET_SERVER_CONFIG")
        .env("RUST_LOG", "info")
        .stdin(Stdio::null());
    command
}

/// The files of one Server's TLS, and a Client's certificate from its client CA.
struct Pki {
    server: String,
    client: String,
}

impl Pki {
    fn new(dir: &Path) -> Self {
        let server = rcgen::generate_simple_self_signed(vec!["127.0.0.1".to_string()])
            .expect("the server's certificate");
        let ca_key = rcgen::KeyPair::generate().expect("key");
        let mut ca = rcgen::CertificateParams::new(Vec::new()).expect("params");
        ca.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        let ca_pem = ca.self_signed(&ca_key).expect("the client CA").pem();
        let ca = rcgen::Issuer::new(ca, ca_key);
        let key = rcgen::KeyPair::generate().expect("key");
        let mut params = rcgen::CertificateParams::new(Vec::new()).expect("params");
        params.subject_alt_names.push(rcgen::SanType::URI(
            "urn:opamp-fleet:host:h1".try_into().expect("uri"),
        ));
        params.extended_key_usages = vec![rcgen::ExtendedKeyUsagePurpose::ClientAuth];
        let client = params.signed_by(&key, &ca).expect("a client certificate");
        std::fs::write(dir.join("cert.pem"), server.cert.pem()).expect("write");
        std::fs::write(dir.join("key.pem"), server.signing_key.serialize_pem()).expect("write");
        std::fs::write(dir.join("ca.pem"), ca_pem).expect("write");
        Pki {
            server: server.cert.pem(),
            client: format!("{}{}", client.pem(), key.serialize_pem()),
        }
    }

    /// An HTTPS client of both planes.
    fn client(&self) -> reqwest::Client {
        hivevm_tls::install_ring_provider();
        reqwest::Client::builder()
            .tls_certs_only([
                reqwest::Certificate::from_pem(self.server.as_bytes()).expect("the root")
            ])
            .identity(reqwest::Identity::from_pem(self.client.as_bytes()).expect("the identity"))
            .timeout(Duration::from_secs(30))
            .build()
            .expect("client")
    }
}

/// Writes `server.toml` into `dir`, with `stores` after its own keys: its path, and the ports of
/// the Agent and the Operator plane.
fn configured(dir: &Path, stores: &str) -> (PathBuf, u16, u16) {
    let (agent, operator) = (ports::spare_port(), ports::spare_port());
    let config = dir.join("server.toml");
    std::fs::write(
        &config,
        format!(
            "listen = \"127.0.0.1:{agent}\"\ndata_dir = {data:?}\n\
             [tls]\ncert_file = {cert:?}\nkey_file = {key:?}\nclient_ca_file = {ca:?}\n\
             [rest]\nlisten = \"127.0.0.1:{operator}\"\n{stores}",
            data = dir.join("data"),
            cert = dir.join("cert.pem"),
            key = dir.join("key.pem"),
            ca = dir.join("ca.pem"),
        ),
    )
    .expect("write the configuration");
    (config, agent, operator)
}

/// A program that serves. Killed on drop, so a failing assertion never leaks the process.
struct Serving {
    child: Child,
    logged: mpsc::Receiver<String>,
    /// What it logged until it served.
    log: Vec<String>,
}

impl Drop for Serving {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Serving {
    /// Starts `name` on `config` and waits until both planes are served.
    fn start(name: &str, config: &Path) -> Self {
        let mut child = program(name)
            .arg("--config")
            .arg(config)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start the program");
        let (lines, logged) = mpsc::channel();
        let stderr = child.stderr.take().expect("stderr");
        // Read to the end: once its reader is gone, the program's log cannot be written.
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                let _ = lines.send(line);
            }
        });
        let mut serving = Serving {
            child,
            logged,
            log: Vec::new(),
        };
        loop {
            match serving.logged.recv_timeout(Duration::from_secs(60)) {
                Ok(line) => {
                    let serves = line.contains("serving the REST API");
                    serving.log.push(line);
                    if serves {
                        return serving;
                    }
                }
                Err(_) => panic!("{name} never came up:\n{}", serving.log.join("\n")),
            }
        }
    }

    /// Stops it as a service manager does: what it logged, from its start to its end.
    fn stop(mut self) -> String {
        let pid = libc::pid_t::try_from(self.child.id()).expect("a pid");
        // SAFETY: signals the child this test started and has not waited for.
        assert_eq!(unsafe { libc::kill(pid, libc::SIGTERM) }, 0, "SIGTERM");
        while let Ok(line) = self.logged.recv_timeout(Duration::from_secs(60)) {
            self.log.push(line);
        }
        let log = self.log.join("\n");
        let status = self.child.wait().expect("the exit status");
        assert!(status.success(), "{status}:\n{log}");
        log
    }
}

/// The Agent whose `instance_uid` is sixteen times `byte` reports on the Agent plane, and the
/// Operator plane saves the Configuration `name`.
async fn write(client: &reqwest::Client, agent: u16, operator: u16, byte: u8, name: &str) {
    // `AgentToServer` with its `instance_uid`, field 1, alone.
    let mut report = vec![0x0a, 16];
    report.extend([byte; 16]);
    let reported = client
        .post(format!("https://127.0.0.1:{agent}/v1/opamp"))
        .header("content-type", "application/x-protobuf")
        .body(report)
        .send()
        .await
        .expect("report");
    assert_eq!(reported.status(), 200, "the Agent plane");
    let saved = client
        .put(format!(
            "https://127.0.0.1:{operator}/api/v1/configurations/{name}"
        ))
        .header("content-type", "application/json")
        .body(r#"{"service_name":"otelcol","body":"receivers: {}"}"#)
        .send()
        .await
        .expect("save");
    let status = saved.status();
    assert!(status.is_success(), "{status}: {:?}", saved.text().await);
}

/// What the Operator plane answers for the Agents and the Configurations.
async fn read(client: &reqwest::Client, operator: u16) -> String {
    let mut all = String::new();
    for what in ["agents", "configurations"] {
        let answer = client
            .get(format!("https://127.0.0.1:{operator}/api/v1/{what}"))
            .send()
            .await
            .expect("read");
        assert_eq!(answer.status(), 200, "{what}");
        all.push_str(&answer.text().await.expect("the body"));
    }
    all
}

/// The programs `turns` names, one after the other on one configuration: each serves both planes,
/// with every Agent and Configuration the ones before it left. What each logged.
fn take_turns(
    turns: &[&str],
    config: &Path,
    agent: u16,
    operator: u16,
    client: &reqwest::Client,
) -> Vec<String> {
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    let mut logs = Vec::new();
    for (name, turn) in turns.iter().zip(1u8..) {
        let serving = Serving::start(name, config);
        runtime.block_on(write(
            client,
            agent,
            operator,
            turn,
            &format!("turn-{turn}"),
        ));
        let held = runtime.block_on(read(client, operator));
        for before in 1..=turn {
            let uid = uuid::Uuid::from_bytes([before; 16]);
            for record in [uid.to_string(), format!("turn-{before}")] {
                assert!(held.contains(&record), "{name} lacks {record}: {held}");
            }
        }
        logs.push(serving.stop());
    }
    logs
}

/// Verifies: SRV-ha-server-own-crate
#[test]
fn each_program_serves_the_data_dir_the_other_left() {
    let dir = tempfile::tempdir().expect("tempdir");
    let pki = Pki::new(dir.path());
    let (config, agent, operator) = configured(dir.path(), "");
    let turns = ["server", "server-ha", "server"];
    take_turns(&turns, &config, agent, operator, &pki.client());
}

/// On PostgreSQL `server-ha` takes a lease, serves what an instance before it left there and gives
/// the lease back; `audit-verify --config` then finds the record whole.
/// Verifies: SRV-ha-server-own-crate
#[test]
fn server_ha_serves_a_database_under_a_lease() {
    let Some(role) = Role::named() else { return };
    let dir = tempfile::tempdir().expect("tempdir");
    let pki = Pki::new(dir.path());
    let stores = format!(
        "[database]\nstore = \"postgres\"\n{}",
        role.section(dir.path())
    );
    let (config, agent, operator) = configured(dir.path(), &stores);
    for log in take_turns(&["server-ha"; 2], &config, agent, operator, &pki.client()) {
        assert!(log.contains("took a lease"), "{log}");
        assert!(log.contains("released the lease"), "{log}");
    }
    assert_eq!(role.count("leases"), 0, "every lease is given back");

    let verified = program("server-ha")
        .args(["audit-verify", "--config"])
        .arg(&config)
        .output()
        .expect("run");
    assert_eq!(verified.status.code(), Some(0), "{verified:?}");
}

/// On PostgreSQL a `server-ha` whose Agent plane's port is taken after it took its lease exits with
/// code 1 and its reason, and first closes its chain of the audit record and gives the lease back,
/// which it does only once the chain is closed: no lease is left to lapse, and the chain ends in
/// its closing entry (SEC-audit-records-chained §11).
/// Verifies: SEC-audit-records-chained, SRV-ha-server-own-crate
#[test]
fn server_ha_that_fails_to_start_closes_its_chain_and_gives_the_lease_back() {
    let Some(role) = Role::named() else { return };
    let dir = tempfile::tempdir().expect("tempdir");
    Pki::new(dir.path());
    let stores = format!(
        "[database]\nstore = \"postgres\"\n{}",
        role.section(dir.path())
    );
    let (config, agent, _) = configured(dir.path(), &stores);
    let taken = std::net::TcpListener::bind(("127.0.0.1", agent)).expect("take the port");

    let output = program("server-ha")
        .arg("--config")
        .arg(&config)
        .output()
        .expect("run");
    drop(taken);

    let log = text(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{log}");
    assert!(log.contains("cannot bind the Agent plane"), "{log}");
    assert!(
        log.contains("took a lease") && log.contains("released the lease"),
        "{log}"
    );
    assert_eq!(role.count("leases"), 0, "the lease is given back:\n{log}");
    assert_eq!(
        role.query(
            "",
            Some(
                "SELECT count(*) FROM audit_entries e WHERE e.seq = \
                 (SELECT max(seq) FROM audit_entries WHERE chain = e.chain) \
                 AND e.line LIKE '%\"event\":\"audit.chain_closed\"%'"
                    .to_string()
            )
        ),
        Some(1),
        "its chain ends in its closing entry:\n{log}"
    );
}

/// `server-ha migrate-to-postgres` copies the `data_dir` a `server` left into a database.
/// Verifies: SRV-ha-server-own-crate
#[test]
fn server_ha_copies_the_data_dir_of_a_server_into_postgresql() {
    let Some(role) = Role::named() else { return };
    let dir = tempfile::tempdir().expect("tempdir");
    let pki = Pki::new(dir.path());
    let (files, agent, operator) = configured(dir.path(), "");
    take_turns(&["server"], &files, agent, operator, &pki.client());
    let stores = format!(
        "[database]\nstore = \"postgres\"\n{}",
        role.section(dir.path())
    );
    let (config, _, _) = configured(dir.path(), &stores);
    let output = program("server-ha")
        .current_dir(dir.path())
        .args(["migrate-to-postgres", "--from", "data", "--data-dir", "new"])
        .arg("--config")
        .arg(&config)
        .output()
        .expect("run");
    assert!(output.status.success(), "{output:?}");
    assert!(
        text(&output.stdout).contains("copied into the database"),
        "{output:?}"
    );
    assert!(dir.path().join("new/blobs").is_dir(), "{output:?}");
    assert_eq!(role.count("agents"), 1, "the Agent that reported");
    assert_eq!(role.count("configurations"), 1, "the Configuration saved");
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Every path under `root`, relative to it, with a file's bytes.
fn tree(root: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut found = BTreeMap::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries {
            let path = entry.expect("entry").path();
            let bytes = if path.is_dir() {
                dirs.push(path.clone());
                None
            } else {
                Some(std::fs::read(&path).expect("read"))
            };
            found.insert(path.strip_prefix(root).expect("below").to_path_buf(), bytes);
        }
    }
    found
}

/// Runs both programs with `args` in `dir`, `input` on their standard input, and holds
/// `server-ha` to what `server` answered, its own name aside: the answer of `server`. `out` under
/// `dir` is what a command writes: each program starts without it, and leaves the same there.
fn alike(dir: &Path, args: &[&str], input: Option<&str>) -> Output {
    let out = dir.join("out");
    let [server, ha] = PROGRAMS.map(|name| {
        if out.exists() {
            std::fs::remove_dir_all(&out).expect("clear");
        }
        let mut child = program(name)
            .current_dir(dir)
            .args(args)
            // A log line carries its time, and no command's result is in one.
            .env("RUST_LOG", "off")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("run");
        let mut stdin = child.stdin.take().expect("stdin");
        // A command that reads no input may be gone by now.
        let _ = stdin.write_all(input.unwrap_or_default().as_bytes());
        drop(stdin);
        (child.wait_with_output().expect("output"), tree(&out))
    });
    assert_eq!(ha.0.status, server.0.status, "{args:?}");
    assert_eq!(ha.1, server.1, "{args:?}: the files");
    if args.first() == Some(&"hash-credential") && server.0.status.success() {
        // Each hash has a salt of its own.
        assert_eq!(ha.0.stdout.len(), server.0.stdout.len(), "{args:?}");
    } else {
        for (ha, server) in [
            (&ha.0.stdout, &server.0.stdout),
            (&ha.0.stderr, &server.0.stderr),
        ] {
            let (ha, server) = (text(ha), text(server));
            let named = if args == ["--version"] || args.starts_with(&["audit-verify", "--config"])
            {
                server.replace("server ", "server-ha ")
            } else {
                server
            };
            if let Some(shared) = named.strip_prefix("Usage: ") {
                // What `server-ha` has beyond `server` follows what both have.
                let shared = format!("Usage: {}", shared.replace("server ", "server-ha "));
                assert!(ha.starts_with(shared.trim_end()), "{args:?}: {ha}");
                continue;
            }
            assert_eq!(ha, named, "{args:?}");
        }
    }
    server.0
}

/// Every command both programs have, with what it needs and without.
/// Verifies: SRV-ha-server-own-crate
#[test]
fn every_command_answers_alike() {
    let dir = tempfile::tempdir().expect("tempdir");
    let dir = dir.path();
    Pki::new(dir);
    let (config, _, _) = configured(dir, "");
    Serving::start("server", &config).stop();
    // The state of an older Server, with one list to carry.
    std::fs::create_dir_all(dir.join("old/revocation")).expect("dir");
    std::fs::write(dir.join("old/revocation/revocations.json"), "[]").expect("list");

    let succeeds: [&[&str]; 5] = [
        &["--version"],
        &["audit-verify", "data/audit"],
        &["pki", "status"],
        &["pki", "status", "--config", "server.toml"],
        &[
            "migrate",
            "--config-dir",
            "old",
            "--packages-dir",
            "old",
            "--data-dir",
            "out",
        ],
    ];
    for args in succeeds {
        let output = alike(dir, args, None);
        assert!(output.status.success(), "{args:?}: {output:?}");
        assert!(!output.stdout.is_empty(), "{args:?}");
    }
    let hashed = alike(dir, &["hash-credential", "--basic"], Some("s3cret\n"));
    assert!(hashed.status.success(), "{hashed:?}");

    let fails: [(i32, &[&str]); 11] = [
        (2, &["--help"]),
        (2, &["--config"]),
        (2, &["hash-credential"]),
        (2, &["audit-verify"]),
        (1, &["audit-verify", "nowhere"]),
        (1, &["audit-verify", "--config", "server.toml"]),
        (2, &["audit-verify", "data/audit", "--since", "server.toml"]),
        (
            2,
            &["audit-verify", "data/audit", "--archive", "data/audit"],
        ),
        (1, &["audit-verify", "data/audit", "--audit-key", "ca.pem"]),
        (2, &["pki"]),
        (2, &["migrate", "--config-dir", "old"]),
    ];
    for (code, args) in fails {
        let output = alike(dir, args, None);
        assert_eq!(output.status.code(), Some(code), "{args:?}: {output:?}");
        assert!(!output.stderr.is_empty(), "{args:?}");
    }
}

/// A start both programs refuse names the command that mends it and no program: the code is one,
/// and a host of `server-ha` may have no `server`.
/// Verifies: SRV-ha-server-own-crate
#[test]
fn a_refused_start_names_a_command_both_programs_have() {
    let dir = tempfile::tempdir().expect("tempdir");
    let dir = dir.path();
    let pki = Pki::new(dir);
    let (config, agent, operator) = configured(dir, "");
    // One Agent record and one Configuration, for the cases that spoil them.
    take_turns(&["server"], &config, agent, operator, &pki.client());
    // `reason` is what one refusal alone says.
    let refused = |reason: &str, command: &str| {
        let output = alike(dir, &["--config", "server.toml"], None);
        let stderr = text(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{reason}: {stderr}");
        assert!(stderr.contains(reason), "{reason}: {stderr}");
        assert!(
            stderr.contains(&format!("this program's command `{command}")),
            "{reason}: {stderr}"
        );
        assert!(!stderr.contains("`server"), "{reason}: {stderr}");
    };

    let sound = std::fs::read_to_string(&config).expect("the configuration");
    for key in ["config_dir", "packages_dir"] {
        std::fs::write(&config, format!("{key} = \"old\"\n{sound}")).expect("write");
        refused(
            &format!("{key} is removed"),
            "migrate --config-dir <old> --packages-dir <old> --data-dir <new>`",
        );
    }
    let salt = "MDEyMzQ1Njc4OWFiY2RlZg";
    for (reason, entry) in [
        ("kept in clear", "plain-password".to_string()),
        (
            "cheaper than",
            format!("$argon2id$v=19$m=4096,t=1,p=1${salt}${}", "A".repeat(43)),
        ),
        (
            "shorter than",
            format!("$argon2id$v=19$m=19456,t=2,p=1${salt}${}", "A".repeat(16)),
        ),
    ] {
        std::fs::write(
            &config,
            format!("{sound}[rest.auth.basic_users]\nops = {entry:?}\n"),
        )
        .expect("write");
        refused(reason, "hash-credential --basic`");
    }
    std::fs::write(&config, &sound).expect("write");

    let stray = dir.join("data/labels");
    std::fs::create_dir(&stray).expect("a path the layout does not name");
    refused("data/labels is not part of", "migrate`");
    std::fs::remove_dir(&stray).expect("clean");
    for (records, key, value, reason) in [
        (
            "agents",
            "version",
            serde_json::json!(1),
            "envelope version 1",
        ),
        (
            "configurations",
            "selector",
            serde_json::json!({}),
            "carries a selector",
        ),
    ] {
        let record = std::fs::read_dir(dir.join("data").join(records))
            .expect("the records")
            .map(|entry| entry.expect("entry").path())
            .find(|path| path.extension().is_some_and(|e| e == "json"))
            .expect("a record");
        let whole = std::fs::read(&record).expect("read");
        let mut spoiled: serde_json::Value = serde_json::from_slice(&whole).expect("JSON");
        spoiled[key] = value;
        std::fs::write(&record, spoiled.to_string()).expect("write");
        refused(reason, "migrate`");
        std::fs::write(&record, whole).expect("restore");
    }
}

/// The usage of `server-ha` lists its commands on the shared stores, and each of them refuses a
/// call without its arguments and a configuration without the store. What it refuses beside the
/// filesystem store it refuses without the name of a program.
/// Verifies: SRV-ha-server-own-crate
#[test]
fn server_ha_answers_for_the_shared_stores_itself() {
    let dir = tempfile::tempdir().expect("tempdir");
    let dir = dir.path();
    Pki::new(dir);
    configured(dir, "");
    let run = |args: &[&str]| {
        let output = program("server-ha")
            .current_dir(dir)
            .args(args)
            .output()
            .expect("run");
        (output.status.code(), text(&output.stderr))
    };
    let (_, usage) = run(&["--help"]);
    for command in [
        "migrate-to-postgres",
        "blobs-to-s3",
        "audit-verify --config",
    ] {
        assert!(usage.contains(&format!("server-ha {command}")), "{usage}");
    }
    let copy = ["migrate-to-postgres", "--from", "data", "--data-dir", "out"];
    for (code, args) in [
        (2, &["migrate-to-postgres"][..]),
        (1, &copy),
        (2, &["blobs-to-s3"]),
        (1, &["blobs-to-s3", "--data-dir", "data"]),
    ] {
        let (status, stderr) = run(args);
        assert_eq!(status, Some(code), "{args:?}: {stderr}");
    }
    for (key, stores) in [
        ("lease_secs", "[database]\nlease_secs = 30\n"),
        ("retain_days", "[audit]\nretain_days = 30\n"),
        (
            "[database.postgres]",
            "[database.postgres]\nhost = \"127.0.0.1\"\n",
        ),
    ] {
        configured(dir, stores);
        let (status, stderr) = run(&[]);
        assert_eq!(status, Some(1), "{key}: {stderr}");
        assert!(!stderr.contains("server-ha"), "{key}: {stderr}");
    }
}

/// A configuration on a PostgreSQL nothing answers for, its password file under `dir`.
fn unreachable_database(dir: &Path) -> String {
    use std::os::unix::fs::PermissionsExt as _;
    let password = dir.join("database-password");
    std::fs::write(&password, "secret").expect("password");
    std::fs::set_permissions(&password, std::fs::Permissions::from_mode(0o600)).expect("chmod");
    format!(
        "[tls]\ncert_file = \"cert.pem\"\nkey_file = \"key.pem\"\nclient_ca_file = \"ca.pem\"\n\
         [database]\nstore = \"postgres\"\n[database.postgres]\nhost = \"127.0.0.1\"\nport = 1\n\
         dbname = \"fleet\"\nuser = \"fleet\"\npassword_file = {password:?}\ntls = false\n"
    )
}

/// The sections that put the artifacts into a bucket nothing answers for.
const UNREACHABLE_BUCKET: &str = "[blobs]\nstore = \"s3\"\n[blobs.s3]\n\
                                  endpoint = \"http://127.0.0.1:1\"\nbucket = \"fleet\"\n\
                                  region = \"us-east-1\"\n";

/// Beside a running Server each copy into a shared store that reads its data directory or writes it
/// fails and changes nothing there. No store is reached. A command that reads is refused by the
/// lock. One that writes already finds the directory not empty; that it takes the lock is decided
/// on an empty one, by `a_copy_that_fails_leaves_the_database_without_the_servers_tables`.
/// Verifies: SRV-one-server-per-data-dir
#[test]
fn the_copies_into_a_shared_store_fail_beside_a_running_server() {
    let dir = tempfile::tempdir().expect("tempdir");
    let dir = dir.path();
    Pki::new(dir);
    let (config, _, _) = configured(dir, "");
    let data = dir.join("data");
    let files = unreachable_database(dir);
    let on_files = dir.join("postgres.toml");
    std::fs::write(&on_files, &files).expect("write");
    let on_bucket = dir.join("bucket.toml");
    std::fs::write(&on_bucket, format!("{files}{UNREACHABLE_BUCKET}")).expect("write");
    let old = dir.join("old");
    std::fs::create_dir(&old).expect("old");
    let new = dir.join("new");
    let from_to = |from: &Path, to: &Path| {
        program("server-ha")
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

    let _running = Serving::start("server", &config);
    let before = tree(&data);

    for reads in [
        from_to(&data, &new),
        program("server-ha")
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
            text(&reads.stderr).contains("held by another process"),
            "{reads:?}"
        );
    }
    let writes = from_to(&old, &data);
    assert_eq!(writes.status.code(), Some(1), "{writes:?}");
    assert!(
        text(&writes.stderr).contains(&data.display().to_string()),
        "{writes:?}"
    );
    assert_eq!(tree(&data), before, "a command changed the directory");

    // A directory without `server.lock` is read without one, and left without one.
    let unreachable = from_to(&old, &new);
    assert!(
        text(&unreachable.stderr).contains("127.0.0.1:1"),
        "{unreachable:?}"
    );
    assert_eq!(tree(&old), BTreeMap::new());
}

/// `server-ha migrate-to-postgres` takes no `--data-dir` when the configuration names S3, as a
/// Server on PostgreSQL and S3 keeps nothing on its disk, and refuses one before it reaches the
/// database or the bucket, naming the flag; with the filesystem blob store a call without it is a
/// usage error (SRV-state-stores-contract-pair §27).
/// Verifies: SRV-state-stores-contract-pair
#[test]
fn migrate_to_postgres_takes_a_data_dir_with_the_filesystem_blob_store_alone() {
    let dir = tempfile::tempdir().expect("tempdir");
    let database = unreachable_database(dir.path());
    let from = dir.path().join("fleet-data");
    std::fs::create_dir(&from).expect("from");
    let run = |config: &str, data_dir: Option<&str>| {
        let path = dir.path().join("server.toml");
        std::fs::write(&path, config).expect("server.toml");
        let mut command = program("server-ha");
        command
            .arg("migrate-to-postgres")
            .arg("--from")
            .arg(&from)
            .arg("--config")
            .arg(&path);
        if let Some(data_dir) = data_dir {
            command.arg("--data-dir").arg(dir.path().join(data_dir));
        }
        command.output().expect("run server-ha")
    };

    let refused = run(&format!("{database}{UNREACHABLE_BUCKET}"), Some("new"));
    let stderr = String::from_utf8_lossy(&refused.stderr);
    assert_eq!(refused.status.code(), Some(1), "{refused:?}");
    assert!(stderr.starts_with("--data-dir: "), "{stderr}");
    assert!(!dir.path().join("new").exists(), "nothing is created");

    let usage = run(&database, None);
    assert_eq!(usage.status.code(), Some(2), "{usage:?}");
}
