//! Command status (opamp-spec v0.21.0): the Server gives a restart an identifier, keeps the
//! Agent's last command, takes up the statuses the Agent reports of it, shows it, and audits its
//! end. Both transports, against the real planes.

mod support;

use std::sync::Arc;

use fleet_server::fleet::AppState;
use futures_util::{SinkExt, StreamExt};
use hivevm_opamp::frame;
use hivevm_opamp::proto::{
    AgentCapabilities, AgentToServer, CommandStatus, CommandStatuses, CommandType, ServerToAgent,
};
use hivevm_opamp::uid::InstanceUid;
use prost::Message;
use support::{compressed_report, full_report, TestServer};
use tokio_tungstenite::tungstenite::Message as Frame;

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn connect(addr: std::net::SocketAddr) -> Socket {
    tokio_tungstenite::connect_async(format!("ws://{addr}/v1/opamp"))
        .await
        .expect("connect")
        .0
}

async fn send(socket: &mut Socket, msg: &AgentToServer) {
    let bytes = frame::encode_within(msg, frame::DEFAULT_MAX_MESSAGE_SIZE).expect("within");
    socket
        .send(Frame::Binary(bytes.into()))
        .await
        .expect("send");
}

async fn recv(socket: &mut Socket) -> ServerToAgent {
    loop {
        let message = tokio::time::timeout(std::time::Duration::from_secs(5), socket.next())
            .await
            .expect("a message within five seconds")
            .expect("an open connection")
            .expect("a frame");
        if let Frame::Binary(data) = message {
            return frame::decode(&data, frame::DEFAULT_MAX_MESSAGE_SIZE).expect("decode");
        }
    }
}

/// The audit entries a test Server records.
#[derive(Default)]
struct Recorded(Arc<std::sync::Mutex<Vec<fleet_server::domain::audit::Entry>>>);

impl fleet_server::domain::audit::Audit for Recorded {
    fn record(
        &self,
        entry: fleet_server::domain::audit::Entry,
    ) -> Result<(), fleet_server::domain::audit::Unavailable> {
        self.0.lock().expect("lock").push(entry);
        Ok(())
    }

    fn reserve(
        &self,
    ) -> Result<fleet_server::domain::audit::Permit, fleet_server::domain::audit::Unavailable> {
        let entries = self.0.clone();
        Ok(fleet_server::domain::audit::Permit::new(move |entry| {
            entries.lock().expect("lock").push(entry);
        }))
    }
}

/// A Server recording its audit entries into what it answers.
async fn spawn_recording() -> (
    TestServer,
    Arc<std::sync::Mutex<Vec<fleet_server::domain::audit::Entry>>>,
) {
    hivevm_tls::install_ring_provider();
    let dir = tempfile::tempdir().expect("tempdir");
    let recorded = Recorded::default();
    let entries = recorded.0.clone();
    let state: Arc<AppState> =
        Arc::new(support::state_on(dir.path()).with_audit(Some(Arc::new(recorded))));
    let (addr, rest_addr) = support::serve(
        state.clone(),
        fleet_server::agent_plane::agent_cases::Admission::open(),
    )
    .await;
    (
        TestServer {
            addr,
            rest_addr,
            state,
            _dir: dir,
        },
        entries,
    )
}

/// One report over plain HTTP.
async fn exchange(server: &TestServer, msg: &AgentToServer) -> ServerToAgent {
    let response = reqwest::Client::new()
        .post(format!("http://{}/v1/opamp", server.addr))
        .header("content-type", "application/x-protobuf")
        .body(msg.encode_to_vec())
        .send()
        .await
        .expect("post");
    assert_eq!(response.status(), 200);
    ServerToAgent::decode(response.bytes().await.expect("body").as_ref()).expect("decode")
}

/// A report of an Agent that takes a restart and reports command status.
fn report(uid: &InstanceUid, sequence: u64, status: Option<CommandStatus>) -> AgentToServer {
    let mut report = if sequence == 1 {
        full_report(uid, "restartable", 1)
    } else {
        compressed_report(uid, sequence)
    };
    report.capabilities |= AgentCapabilities::AcceptsRestartCommand as u64
        | AgentCapabilities::ReportsCommandStatus as u64;
    report.command_status = status;
    report
}

/// The status `state` of the command `id`, as an Agent reports it.
fn status(id: &[u8], state: CommandStatuses, error: &str) -> CommandStatus {
    CommandStatus {
        command_id: id.to_vec(),
        r#type: CommandType::Restart as i32,
        status: state as i32,
        error_message: error.to_string(),
    }
}

/// Asks for a restart, and answers the identifier the call answered.
async fn restart(server: &TestServer, uid: &InstanceUid) -> String {
    let response = reqwest::Client::new()
        .post(format!(
            "http://{}/api/v1/agents/{uid}/restart",
            server.rest_addr
        ))
        .send()
        .await
        .expect("post");
    assert_eq!(response.status(), 202);
    let body: serde_json::Value = response.json().await.expect("json");
    body["command_id"]
        .as_str()
        .expect("an identifier")
        .to_string()
}

/// The last command the REST API shows of the one Agent of the fleet.
async fn shown(server: &TestServer) -> serde_json::Value {
    let agents: Vec<serde_json::Value> = reqwest::Client::new()
        .get(format!("http://{}/api/v1/agents", server.rest_addr))
        .send()
        .await
        .expect("agents")
        .json()
        .await
        .expect("json");
    agents[0]["last_command"].clone()
}

/// The audit entries of the ends of commands.
fn outcomes(entries: &std::sync::Mutex<Vec<fleet_server::domain::audit::Entry>>) -> Vec<String> {
    entries
        .lock()
        .expect("lock")
        .iter()
        .filter(|entry| entry.event == "command.outcome")
        .map(|entry| format!("{entry:?}"))
        .collect()
}

/// A restart gets a fresh UUID the call answers and the command carries; the view shows it
/// queued, then sent once a poll took it, then each status the Agent reports by that identifier,
/// and one audit entry records its end. A status of another identifier changes nothing, and
/// nothing is sent again.
/// Verifies: SRV-fleet-record-agents-hosts, G-2
#[tokio::test]
async fn a_restart_is_identified_followed_and_audited_once_over_http() {
    let (server, entries) = spawn_recording().await;
    let uid = InstanceUid::default();
    exchange(&server, &report(&uid, 1, None)).await;

    let id = restart(&server, &uid).await;
    let parsed = uuid::Uuid::parse_str(&id).expect("a UUID");
    assert_eq!(parsed.get_version_num(), 7, "a UUID v7");
    let queued = shown(&server).await;
    assert_eq!(queued["id"], id.as_str());
    assert_eq!(queued["kind"], "restart");
    assert_eq!(queued["state"], "queued");

    let reply = exchange(&server, &report(&uid, 2, None)).await;
    let command = reply.command.expect("the restart");
    assert_eq!(
        command.command_id,
        parsed.as_bytes().to_vec(),
        "its identifier travels"
    );
    let sent = shown(&server).await;
    assert_eq!(sent["state"], "sent");
    assert!(sent["at_ms"].as_u64() >= queued["at_ms"].as_u64());

    let wire = parsed.as_bytes().to_vec();
    exchange(
        &server,
        &report(&uid, 3, Some(status(&wire, CommandStatuses::Executing, ""))),
    )
    .await;
    assert_eq!(shown(&server).await["state"], "executing");

    let other = uuid::Uuid::now_v7().as_bytes().to_vec();
    exchange(
        &server,
        &report(
            &uid,
            4,
            Some(status(&other, CommandStatuses::Failed, "not this one")),
        ),
    )
    .await;
    assert_eq!(
        shown(&server).await["state"],
        "executing",
        "another identifier"
    );

    let reply = exchange(
        &server,
        &report(
            &uid,
            5,
            Some(status(&wire, CommandStatuses::Failed, "it did not start")),
        ),
    )
    .await;
    assert!(reply.command.is_none(), "nothing is sent again");
    let failed = shown(&server).await;
    assert_eq!(failed["state"], "failed");
    assert_eq!(failed["error"], "it did not start");

    // The same end reported again is no second end.
    exchange(
        &server,
        &report(
            &uid,
            6,
            Some(status(&wire, CommandStatuses::Failed, "it did not start")),
        ),
    )
    .await;
    let ended = outcomes(&entries);
    assert_eq!(ended.len(), 1, "{ended:?}");
    for expected in [
        uid.to_string().as_str(),
        "restart",
        id.as_str(),
        "failed",
        "it did not start",
    ] {
        assert!(ended[0].contains(expected), "{expected} in {}", ended[0]);
    }
}

/// An end that comes in a report which changes more of the record, here the Agent's health once
/// its process runs again, is audited once like any other: the store writing the report does not
/// take the end ahead of the command's own write.
/// Verifies: SRV-fleet-record-agents-hosts
#[tokio::test]
async fn an_end_reported_with_a_health_change_is_audited_once() {
    let (server, entries) = spawn_recording().await;
    let uid = InstanceUid::default();
    exchange(&server, &report(&uid, 1, None)).await;
    let id = restart(&server, &uid).await;
    let wire = uuid::Uuid::parse_str(&id)
        .expect("a UUID")
        .as_bytes()
        .to_vec();
    exchange(&server, &report(&uid, 2, None)).await;
    assert_eq!(shown(&server).await["state"], "sent");

    let mut ended = report(&uid, 3, Some(status(&wire, CommandStatuses::Completed, "")));
    ended.health = Some(hivevm_opamp::proto::ComponentHealth {
        healthy: false,
        status: "starting again".to_string(),
        ..Default::default()
    });
    exchange(&server, &ended).await;
    assert_eq!(shown(&server).await["state"], "completed");
    let audited = outcomes(&entries);
    assert_eq!(audited.len(), 1, "{audited:?}");
    assert!(audited[0].contains(id.as_str()), "{}", audited[0]);
}

/// Over WebSocket the command is pushed with its identifier and shown sent; a connection lost
/// before the outcome sends nothing again on the next, and the view keeps what it learned.
/// Verifies: SRV-fleet-record-agents-hosts, G-2
#[tokio::test]
async fn a_pushed_restart_is_shown_sent_and_not_sent_again_after_a_reconnect() {
    let (server, entries) = spawn_recording().await;
    let uid = InstanceUid::default();
    let mut socket = connect(server.addr).await;
    send(&mut socket, &report(&uid, 1, None)).await;
    recv(&mut socket).await;
    let id = restart(&server, &uid).await;
    let pushed = recv(&mut socket).await.command.expect("the pushed restart");
    let wire = uuid::Uuid::parse_str(&id)
        .expect("uuid")
        .as_bytes()
        .to_vec();
    assert_eq!(pushed.command_id, wire);
    assert_eq!(shown(&server).await["state"], "sent");
    send(
        &mut socket,
        &report(&uid, 2, Some(status(&wire, CommandStatuses::Executing, ""))),
    )
    .await;
    recv(&mut socket).await;
    drop(socket);

    let mut socket = connect(server.addr).await;
    send(&mut socket, &report(&uid, 3, None)).await;
    let reply = recv(&mut socket).await;
    assert!(reply.command.is_none(), "nothing is sent again");
    assert_eq!(shown(&server).await["state"], "executing");
    send(
        &mut socket,
        &report(&uid, 4, Some(status(&wire, CommandStatuses::Completed, ""))),
    )
    .await;
    recv(&mut socket).await;
    assert_eq!(shown(&server).await["state"], "completed");
    assert_eq!(outcomes(&entries).len(), 1);
}
