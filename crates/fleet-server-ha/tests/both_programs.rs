//! `server` and `server-ha` are one Server (SRV-ha-server-own-crate §4), on the real programs: each
//! serves what the other left, `server-ha` takes a lease on PostgreSQL, and every command answers
//! alike. Cargo builds `server` here as an example of this crate, from the one source of
//! `fleet-server`, since a crate's tests see only its own programs. A run of one
//! target alone (`--test`) builds no example, so run the crate's tests whole.
//!
//! The test on PostgreSQL skips, saying so, where no database is named.
#![cfg(unix)]

#[path = "../../fleet-server/tests/ports/mod.rs"]
mod ports;
#[path = "../../fleet-server/tests/role/mod.rs"]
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

/// `server`, `server-ha` and `server` again on one configuration: each serves both planes, with
/// every Agent and Configuration the ones before it left. What each logged.
fn take_turns(config: &Path, agent: u16, operator: u16, client: &reqwest::Client) -> Vec<String> {
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    let turns = [("server", 1u8), ("server-ha", 2), ("server", 3)];
    let mut logs = Vec::new();
    for (name, turn) in turns {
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
    take_turns(&config, agent, operator, &pki.client());
}

/// On PostgreSQL `server-ha` takes a lease, serves what `server` left there and gives the lease
/// back, and `server` after it; the commands on the database answer alike.
/// Verifies: SRV-ha-server-own-crate
#[test]
fn both_programs_serve_one_database_under_a_lease() {
    let Some(role) = Role::named() else { return };
    let dir = tempfile::tempdir().expect("tempdir");
    let pki = Pki::new(dir.path());
    let stores = format!(
        "[database]\nstore = \"postgres\"\n{}",
        role.section(dir.path())
    );
    let (config, agent, operator) = configured(dir.path(), &stores);
    for log in take_turns(&config, agent, operator, &pki.client()) {
        assert!(log.contains("took a lease"), "{log}");
        assert!(log.contains("released the lease"), "{log}");
    }
    assert_eq!(role.count("leases"), 0, "every lease is given back");

    let config = config.display().to_string();
    let verified = alike(dir.path(), &["audit-verify", "--config", &config], None);
    assert_eq!(verified.status.code(), Some(0), "{verified:?}");
}

/// `migrate-to-postgres` copies a `data_dir` into a database of its own alike.
/// Verifies: SRV-ha-server-own-crate
#[test]
fn both_programs_copy_a_data_dir_into_postgresql_alike() {
    let mut copied = Vec::new();
    for name in PROGRAMS {
        let Some(role) = Role::named() else { return };
        let dir = tempfile::tempdir().expect("tempdir");
        Pki::new(dir.path());
        let (files, _, _) = configured(dir.path(), "");
        Serving::start("server", &files).stop();
        let stores = format!(
            "[database]\nstore = \"postgres\"\n{}",
            role.section(dir.path())
        );
        let (config, _, _) = configured(dir.path(), &stores);
        let output = program(name)
            .current_dir(dir.path())
            .args(["migrate-to-postgres", "--from", "data", "--data-dir", "new"])
            .arg("--config")
            .arg(&config)
            .output()
            .expect("run");
        assert!(output.status.success(), "{name}: {output:?}");
        let files: Vec<PathBuf> = tree(&dir.path().join("new")).into_keys().collect();
        copied.push((text(&output.stdout), files, role.count("audit_chains")));
    }
    assert_eq!(copied[0], copied[1]);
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
            let named = if server.starts_with("Usage: ") || args == ["--version"] {
                server.replace("server ", "server-ha ")
            } else {
                server
            };
            assert_eq!(ha, named, "{args:?}");
        }
    }
    server.0
}

/// Every command with what it needs and without, and the two the programs share no store for here.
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

    let fails: [(i32, &[&str]); 15] = [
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
        (2, &["migrate-to-postgres"]),
        (
            1,
            &["migrate-to-postgres", "--from", "data", "--data-dir", "out"],
        ),
        (2, &["blobs-to-s3"]),
        (1, &["blobs-to-s3", "--data-dir", "data"]),
    ];
    for (code, args) in fails {
        let output = alike(dir, args, None);
        assert_eq!(output.status.code(), Some(code), "{args:?}: {output:?}");
        assert!(!output.stderr.is_empty(), "{args:?}");
    }
}
