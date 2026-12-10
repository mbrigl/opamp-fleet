//! What the Client's runtime wires in at its start, decided through the real binary: the echo of a
//! failed self-update loaded from the state directory (CLT-self-update-one-lifecycle),
//! and the audit record handed to the Agents (SEC-client-audit-record-chained). The seams have
//! tests of their own; these fail when the runtime stops calling them.
//!
//! The Server is the test's own: it records every report the Client sends, and makes the offer a
//! test asks for.

mod common;

use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::{Arc, Mutex};

use opamp::proto::{
    AgentToServer, DownloadableFile, PackageAvailable, PackageType, PackagesAvailable,
    ServerToAgent,
};
use opamp_connect::server::{Handler, NoOutbound, Rejection, Reply, RequestInfo, Settings};

/// The test's Server: the reports it received, in order, and the offer it answers the first one
/// with, if any.
#[derive(Default)]
struct Recording {
    reports: Mutex<Vec<AgentToServer>>,
    offer: Option<PackagesAvailable>,
}

impl Handler for Recording {
    type Connection = ();
    type Outbound = NoOutbound;

    fn on_connecting(&self, _: &RequestInfo<'_>) -> Result<((), Option<NoOutbound>), Rejection> {
        Ok(((), None))
    }

    async fn on_message(&self, _: &mut (), report: AgentToServer) -> Reply {
        let first = {
            let mut reports = self.reports.lock().expect("reports");
            reports.push(report.clone());
            reports.len() == 1
        };
        Reply::Send(ServerToAgent {
            instance_uid: report.instance_uid,
            packages_available: self.offer.clone().filter(|_| first),
            ..Default::default()
        })
    }

    fn on_outbound(&self, _: &mut (), item: std::convert::Infallible) -> Vec<ServerToAgent> {
        match item {}
    }
}

/// Serves `server` on an ephemeral loopback port, plaintext WebSocket.
async fn spawn_server(server: Arc<Recording>) -> std::net::SocketAddr {
    let app = opamp_connect::server::router(
        server,
        Settings::new(opamp::frame::DEFAULT_MAX_MESSAGE_SIZE),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move { axum::serve(listener, app).await.expect("serve") });
    addr
}

/// The Client binary, stopped when the test ends, and the file its output goes to, printed when
/// the test fails.
struct ClientUnderTest(Child, PathBuf);

impl Drop for ClientUnderTest {
    fn drop(&mut self) {
        common::stop_client(&mut self.0);
        if std::thread::panicking() {
            let output = std::fs::read_to_string(&self.1).unwrap_or_else(|e| e.to_string());
            eprintln!("--- the client's output ---\n{output}--- end ---");
        }
    }
}

/// Starts the Client against `server` with its state in `dir/state`, self-update armed: a
/// verification key is set and `[packages] self_update` is left at its default.
fn spawn_client(dir: &Path, server: std::net::SocketAddr) -> ClientUnderTest {
    let config = dir.join("supervisor.toml");
    std::fs::write(
        &config,
        format!(
            "endpoint = \"ws://{server}/v1/opamp\"\nstate_dir = {:?}\n\n[packages]\n\
             verification_key = \"{}\"\n{}",
            state_dir(dir).to_string_lossy(),
            hex::encode([7u8; 32]),
            common::client_identity(dir),
        ),
    )
    .expect("write the configuration");
    let log = dir.join("supervisor.log");
    let output = std::fs::File::create(&log).expect("create the client's log");
    let errors = output.try_clone().expect("share the client's log");
    ClientUnderTest(
        Command::new(env!("CARGO_BIN_EXE_supervisor"))
            .arg("run")
            .arg("--config")
            .arg(&config)
            .stdout(output)
            .stderr(errors)
            .spawn()
            .expect("spawn the client"),
        log,
    )
}

fn state_dir(dir: &Path) -> PathBuf {
    dir.join("state")
}

/// The aggregate a report of the Client's own Agent echoes, if it carries package statuses.
fn echoed(report: &AgentToServer) -> Option<Vec<u8>> {
    report
        .package_statuses
        .as_ref()
        .map(|statuses| statuses.server_provided_all_packages_hash.clone())
}

/// A Client that starts with the echo of a failed self-update in its state directory echoes it
/// in its first report (CLT-self-update-one-lifecycle §39).
/// Verifies: CLT-self-update-one-lifecycle
#[tokio::test(flavor = "multi_thread")]
async fn the_client_echoes_the_recorded_failure_from_its_first_report() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir_all(state_dir(dir.path())).expect("state");
    let aggregate = b"the aggregate of a failed offer".to_vec();
    std::fs::write(
        state_dir(dir.path()).join("self-update.json"),
        serde_json::json!({ "echo": { "all_packages_hash_hex": hex::encode(&aggregate) } })
            .to_string(),
    )
    .expect("record the echo");
    let server = Arc::new(Recording::default());
    let addr = spawn_server(server.clone()).await;
    let _client = spawn_client(dir.path(), addr);

    let first = common::wait_until("the first report", || {
        server.reports.lock().expect("reports").first().cloned()
    })
    .await;
    assert_eq!(
        echoed(&first),
        Some(aggregate),
        "{:?}",
        first.package_statuses
    );
}

/// The Client's own Agent puts an offer it refuses on the audit record: the runtime hands it the
/// record (SEC-client-audit-record-chained §1).
/// Verifies: SEC-client-audit-record-chained
#[tokio::test(flavor = "multi_thread")]
async fn the_client_records_a_refused_offer_on_its_audit_record() {
    let dir = tempfile::tempdir().expect("tempdir");
    let aggregate = b"an offer of another package".to_vec();
    let package = PackageAvailable {
        r#type: PackageType::TopLevel as i32,
        version: "1.0.0".to_string(),
        file: Some(DownloadableFile {
            download_url: "http://127.0.0.1:1/never-fetched".to_string(),
            content_hash: vec![1; 32],
            signature: vec![2; 64],
            ..Default::default()
        }),
        hash: vec![3; 32],
    };
    let server = Arc::new(Recording {
        offer: Some(PackagesAvailable {
            packages: [("not-the-client".to_string(), package)].into(),
            all_packages_hash: aggregate.clone(),
        }),
        ..Default::default()
    });
    let addr = spawn_server(server.clone()).await;
    let _client = spawn_client(dir.path(), addr);

    // The refusal is recorded before the report that echoes the offer is built.
    common::wait_until("the report of the refusal", || {
        let reports = server.reports.lock().expect("reports");
        reports
            .iter()
            .any(|report| echoed(report).as_ref() == Some(&aggregate))
            .then_some(())
    })
    .await;
    let entries = audit_entries(&state_dir(dir.path()));
    assert!(
        entries
            .iter()
            .any(|entry| entry["event"] == "package.refused"
                && entry["check"] == "name"
                && entry["package"] == "not-the-client"),
        "{entries:#?}"
    );
}

/// Every entry of the audit record in `state_dir`, in no particular order.
fn audit_entries(state_dir: &Path) -> Vec<serde_json::Value> {
    let Ok(files) = std::fs::read_dir(state_dir.join(fleet_agent::observability::audit::DIR))
    else {
        return Vec::new();
    };
    files
        .flatten()
        .flat_map(|file| {
            std::fs::read_to_string(file.path())
                .expect("read the record")
                .lines()
                .filter_map(|line| serde_json::from_str(line).ok())
                .collect::<Vec<_>>()
        })
        .collect()
}
