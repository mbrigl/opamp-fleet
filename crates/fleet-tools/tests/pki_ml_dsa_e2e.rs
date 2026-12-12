//! The ML-DSA set `opamp-fleetctl pki` makes is what a Server serves both chains with
//! (SEC-agent-plane-ml-dsa-chains §16 and §18): a Server configured from the fragments, read as
//! `server.toml` is read, starts and presents the ML-DSA chain to a client that trusts the new
//! bundle, and the classical chain to one that trusts the classical server CA alone. The program
//! is run as an operator runs it; the Server runs in this process. The one test build carries
//! ML-DSA-65 (DEV-post-quantum-in-tls-pki §6).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use fleet_server::config::ServerConfig;
use fleet_server::fleet::AppState;
use fleet_server::trust::revocation::Revocations;
use hivevm_tls::client::{ClientTls, Timeouts};
use hivevm_tls::Identity;

fn os(arg: &str) -> &std::ffi::OsStr {
    arg.as_ref()
}

/// Runs `opamp-fleetctl` with `args`, which must succeed.
fn fleetctl(args: &[&std::ffi::OsStr]) {
    let made = Command::new(env!("CARGO_BIN_EXE_opamp-fleetctl"))
        .args(args)
        .output()
        .expect("run opamp-fleetctl");
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
}

/// `server.toml` from `data_dir` and the fragments, each later fragment's keys replacing the
/// earlier's section by section, loaded as the Server loads its file.
fn load(dir: &Path, fragments: &[PathBuf]) -> ServerConfig {
    let mut merged = toml::Table::new();
    merged.insert(
        "data_dir".to_string(),
        toml::Value::String(dir.join("data").display().to_string()),
    );
    for fragment in fragments {
        let table: toml::Table = toml::from_str(&std::fs::read_to_string(fragment).expect("read"))
            .expect("a fragment is TOML");
        for (section, values) in table {
            let toml::Value::Table(values) = values else {
                panic!("{section} is no section");
            };
            match merged
                .entry(section)
                .or_insert_with(|| toml::Value::Table(toml::Table::new()))
            {
                toml::Value::Table(into) => into.extend(values),
                _ => unreachable!(),
            }
        }
    }
    let file = dir.join("server.toml");
    std::fs::write(&file, toml::to_string(&merged).expect("toml")).expect("write");
    ServerConfig::load(&file).expect("the Server takes the configuration")
}

/// A Server serving the Agent plane from `config`, as `main` builds it; its port.
fn serve(config: &ServerConfig) -> (u16, fleet_server::trust::ca::ClientCa) {
    let tls = config.tls.as_ref().expect("[tls]");
    let client_ca = config.client_ca.as_ref().expect("[client_ca]");
    let ca = || {
        fleet_server::trust::ca::ClientCa::for_server(client_ca, tls, None, true)
            .expect("client CA")
    };
    let planes =
        fleet_server::listeners::tls::server_tls(tls, None, config.enrolment.as_ref(), true)
            .expect("the Server accepts the material");
    let data_dir = config.data_dir.clone().expect("data_dir");
    let revocations = Arc::new(
        Revocations::open(
            Box::new(fleet_server::stores::fs::FsLedgerStore::open(&data_dir).expect("ledger")),
            Arc::new(fleet_server::clock::SystemClock),
            planes.authorities.clone(),
        )
        .expect("revocations"),
    );
    let state = Arc::new(
        AppState::new(data_dir)
            .expect("state")
            .with_client_ca(Some(ca()))
            .with_revocations(Some(revocations.clone())),
    );
    let admission = fleet_server::agent_plane::agent_cases::Admission::new(true)
        .with_enrolment(planes.issuers, None)
        .with_revocations(Some(revocations));
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    tokio::spawn(
        fleet_server::listeners::listen::plane(
            listener,
            Some(
                planes
                    .agent
                    .rustls_config(true)
                    .expect("agent plane config"),
            ),
            64,
            hivevm_transport::server::listen::Handle::new(),
        )
        .serve(fleet_server::agent_app(state, admission)),
    );
    (port, ca())
}

/// A classical member certificate the client CA signed, and its key.
fn member(ca: &fleet_server::trust::ca::ClientCa) -> (String, String) {
    let key = rcgen::KeyPair::generate().expect("key");
    let csr = rcgen::CertificateParams::new(Vec::<String>::new())
        .expect("params")
        .serialize_request(&key)
        .expect("csr")
        .pem()
        .expect("pem");
    let signed = ca
        .sign(
            &csr,
            "host-1",
            &fleet_server::trust::revocation::SubjectValues::default(),
            fleet_server::trust::ca::UseCase::MemberCsr,
        )
        .expect("signed");
    (signed.pem, key.serialize_pem())
}

/// Whether a client trusting `ca_pem` and presenting the member's pair completes the handshake
/// with the Agent plane on `port` and is answered. A trust that holds an ML-DSA CA accepts only
/// the ML-DSA chain.
async fn answered(port: u16, ca_pem: &[u8], member: &(String, String)) -> bool {
    let tls = ClientTls {
        ca_pem: Some(ca_pem.to_vec()),
        identity: Some(Identity {
            cert_pem: member.0.as_bytes().to_vec(),
            key_pem: member.1.as_bytes().to_vec().into(),
        }),
        exempt: false,
    };
    let client = tls
        .https_client(Timeouts::Total(std::time::Duration::from_secs(10)))
        .expect("client");
    client
        .post(format!("https://localhost:{port}/v1/opamp"))
        .header("content-type", "application/x-protobuf")
        .body(Vec::new())
        .send()
        .await
        .is_ok()
}

/// The first certificate of `file`, PEM.
fn first_pem(file: &Path) -> Vec<u8> {
    let pem = std::fs::read_to_string(file).expect("read");
    let end = "-----END CERTIFICATE-----";
    let first = pem.find(end).expect("a certificate") + end.len();
    format!("{}\n", &pem[..first]).into_bytes()
}

/// `pki init --ml-dsa`: a Server configured from its fragment presents the ML-DSA chain to a
/// client that trusts the new `server-ca.pem`, and the classical one to a client that trusts the
/// classical server CA alone.
/// Verifies: SEC-agent-plane-ml-dsa-chains
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_server_from_the_init_fragment_presents_the_ml_dsa_chain() {
    hivevm_tls::install_ring_provider();
    let dir = tempfile::tempdir().expect("tempdir");
    let (server_dir, offline_dir) = (dir.path().join("server"), dir.path().join("offline"));
    fleetctl(&[
        os("pki"),
        os("init"),
        os("--ml-dsa"),
        os("--name"),
        os("localhost"),
        os("--server-dir"),
        server_dir.as_os_str(),
        os("--offline-dir"),
        offline_dir.as_os_str(),
    ]);
    let config = load(dir.path(), &[server_dir.join("server.toml.fragment")]);
    let (port, ca) = serve(&config);
    let member = member(&ca);
    let bundle = std::fs::read(offline_dir.join("server-ca.pem")).expect("bundle");
    assert!(
        answered(port, &bundle, &member).await,
        "the ML-DSA chain to the bundle"
    );
    let classical = first_pem(&offline_dir.join("server-ca.pem"));
    assert!(
        answered(port, &classical, &member).await,
        "the classical chain to the classical server CA"
    );
    let ml_dsa = std::fs::read(offline_dir.join("server-ca-ml-dsa.pem")).expect("ML-DSA CA");
    assert!(answered(port, &ml_dsa, &member).await);
}

/// `pki add-ml-dsa` over a fleet `pki init` made: a Server configured from both fragments starts
/// and serves both chains.
/// Verifies: SEC-agent-plane-ml-dsa-chains
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_server_from_the_add_ml_dsa_fragment_serves_both_chains() {
    hivevm_tls::install_ring_provider();
    let dir = tempfile::tempdir().expect("tempdir");
    let (server_dir, offline_dir) = (dir.path().join("server"), dir.path().join("offline"));
    let with_dirs = |command: &'static str| {
        vec![
            os("pki"),
            os(command),
            os("--server-dir"),
            server_dir.as_os_str(),
            os("--offline-dir"),
            offline_dir.as_os_str(),
            os("--name"),
            os("localhost"),
        ]
    };
    fleetctl(&with_dirs("init"));
    fleetctl(&with_dirs("add-ml-dsa"));
    let config = load(
        dir.path(),
        &[
            server_dir.join("server.toml.fragment"),
            server_dir.join("server-ml-dsa.toml.fragment"),
        ],
    );
    let (port, ca) = serve(&config);
    let member = member(&ca);
    let classical = std::fs::read(offline_dir.join("server-ca.pem")).expect("classical");
    assert!(
        answered(port, &classical, &member).await,
        "the classical chain"
    );
    let bundle = std::fs::read(offline_dir.join("server-cas.pem")).expect("bundle");
    assert!(answered(port, &bundle, &member).await, "the ML-DSA chain");
}
