//! End to end (CLT-plugins-act-through-the-core): the real Server in-process, the real Client
//! binary with two Supervisors — a Collector-type on the stub and a command-type Foreign Agent —
//! over one WebSocket connection. A configuration change reaches both Agents, restarts their
//! processes on the written files, and comes back `APPLIED` and in sync. A Configuration typed for
//! the Client itself then changes its Supervisor set at runtime (CLT-supervisor-set-and-log-level):
//! an added block starts and appears as a new Agent, unchanged ones ride through untouched, a
//! removed one stops, says goodbye, and its directory is purged (CLT-supervisor-set-and-log-level)
//! — and `supervisor.toml` is rewritten around the operator's globals each time.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use common::ClientUnderTest;
use fleet_server::fleet::{AgentView, AppState};

/// Starts the real Server on a runtime of its own and answers its address, its state, the
/// directory beside it, and the runtime, which ends the Server when it drops.
///
/// The test calls the state synchronously, and the stores sync some of those writes to disk, which
/// takes a second and more on a loaded host. On the test's own runtime that held the Server and the
/// relay with it, and a Client with a heartbeat of one second leaves a connection that stays
/// silent for one (SEC-tls13-transports-bounded).
fn spawn_server() -> (
    std::net::SocketAddr,
    Arc<AppState>,
    tempfile::TempDir,
    ServerRuntime,
) {
    let runtime = ServerRuntime(Some(
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("the server's runtime"),
    ));
    let (addr, state, dir) = {
        let _entered = runtime.handle().enter();
        let dir = tempfile::tempdir().expect("tempdir");
        let state = Arc::new(common::fleet_state(dir.path()));
        let app = fleet_server::agent_app(
            state.clone(),
            fleet_server::agent_plane::agent_cases::Admission::open(),
        );
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind the server");
        listener
            .set_nonblocking(true)
            .expect("a non-blocking listener");
        let addr = listener.local_addr().expect("local addr");
        let listener = tokio::net::TcpListener::from_std(listener).expect("the server's listener");
        tokio::spawn(async move {
            axum::serve(listener, app).await.expect("serve");
        });
        (addr, state, dir)
    };
    (addr, state, dir, runtime)
}

/// The runtime the Server and its relay run on, apart from the test's: it ends them when it drops.
struct ServerRuntime(Option<tokio::runtime::Runtime>);

impl ServerRuntime {
    fn handle(&self) -> &tokio::runtime::Handle {
        self.0.as_ref().expect("the runtime runs").handle()
    }
}

impl Drop for ServerRuntime {
    fn drop(&mut self) {
        // Inside the test's runtime, a runtime may not be dropped where it would block.
        if let Some(runtime) = self.0.take() {
            runtime.shutdown_background();
        }
    }
}

/// A loopback relay between the Client and the Server that holds back the OpAMP messages the
/// Server sends while `held` is true, and lets everything the Client sends through. Closed across
/// a rollout, it delays the Server's push past the heartbeats the Client sends meanwhile, which
/// still name the old hash and which the Server answers with the offer again: the race of a loaded
/// host, made certain. WebSocket control frames pass while it holds, so the Client's pings are
/// answered and it keeps the connection (SEC-tls13-transports-bounded).
///
/// It runs on the Server's runtime `runtime`, so that a test holding its own thread holds neither.
fn spawn_relay(
    server: std::net::SocketAddr,
    runtime: &ServerRuntime,
) -> (std::net::SocketAddr, tokio::sync::watch::Sender<bool>) {
    let _entered = runtime.handle().enter();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind the relay");
    listener
        .set_nonblocking(true)
        .expect("a non-blocking listener");
    let addr = listener.local_addr().expect("the relay's address");
    let listener = tokio::net::TcpListener::from_std(listener).expect("the relay's listener");
    let (held, _) = tokio::sync::watch::channel(false);
    let gate = held.clone();
    tokio::spawn(async move {
        while let Ok((client, _)) = listener.accept().await {
            let Ok(upstream) = tokio::net::TcpStream::connect(server).await else {
                continue;
            };
            let (mut from_client, to_client) = client.into_split();
            let (from_server, mut to_server) = upstream.into_split();
            tokio::spawn(async move {
                let _ = tokio::io::copy(&mut from_client, &mut to_server).await;
            });
            tokio::spawn(relay_from_server(from_server, to_client, gate.subscribe()));
        }
    });
    (addr, held)
}

/// The Server's half of [`spawn_relay`]: the upgrade response as it comes, then frame by frame,
/// the data frames queued while `held` says so and sent in order once it no longer does.
async fn relay_from_server(
    mut from_server: tokio::net::tcp::OwnedReadHalf,
    mut to_client: tokio::net::tcp::OwnedWriteHalf,
    mut held: tokio::sync::watch::Receiver<bool>,
) {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    let mut buf = vec![0u8; 64 * 1024];
    let mut unread: Vec<u8> = Vec::new();
    let mut queued: Vec<u8> = Vec::new();
    let mut upgraded = false;
    let mut gate_open = true;
    loop {
        tokio::select! {
            read = from_server.read(&mut buf) => match read {
                Ok(0) | Err(_) => break,
                Ok(n) => unread.extend_from_slice(&buf[..n]),
            },
            changed = held.changed(), if gate_open => gate_open = changed.is_ok(),
        }
        let holding = gate_open && *held.borrow_and_update();
        let mut out = Vec::new();
        if !upgraded {
            let Some(end) = unread.windows(4).position(|w| w == b"\r\n\r\n") else {
                continue;
            };
            out.extend(unread.drain(..end + 4));
            upgraded = true;
        }
        if !holding {
            out.append(&mut queued);
        }
        while let Some(len) = frame_len(&unread) {
            let frame: Vec<u8> = unread.drain(..len).collect();
            let control = (frame[0] & 0x0f) >= 0x8;
            if holding && !control {
                queued.extend(frame);
            } else {
                out.extend(frame);
            }
        }
        if to_client.write_all(&out).await.is_err() {
            break;
        }
    }
    let _ = to_client.shutdown().await;
}

/// The length of the WebSocket frame `bytes` start with (RFC 6455, section 5.2), once all of it
/// is there.
fn frame_len(bytes: &[u8]) -> Option<usize> {
    let second = *bytes.get(1)?;
    let (payload, header) = match second & 0x7f {
        126 => (
            usize::from(u16::from_be_bytes(bytes.get(2..4)?.try_into().ok()?)),
            4,
        ),
        127 => (
            usize::try_from(u64::from_be_bytes(bytes.get(2..10)?.try_into().ok()?)).ok()?,
            10,
        ),
        short => (usize::from(short), 2),
    };
    let mask = if second & 0x80 == 0 { 0 } else { 4 };
    let total = header + mask + payload;
    (bytes.len() >= total).then_some(total)
}

/// Starts the Client on `config_path`, its output appended to a file beside it.
fn spawn_client(config_path: &Path) -> ClientUnderTest {
    ClientUnderTest::spawn(
        Command::new(env!("CARGO_BIN_EXE_supervisor"))
            .arg("--config")
            .arg(config_path),
        &config_path.with_extension("log"),
    )
}

fn stub_pid(marker: &Path) -> Option<u32> {
    std::fs::read_to_string(marker)
        .ok()?
        .lines()
        .find_map(|l| l.strip_prefix("pid=").and_then(|p| p.parse().ok()))
}

/// Finds an Agent by the operator's name for it — `service.instance.name`, the `[[supervisor]]`
/// block's `name` (CLT-client-measures). Deliberately not `service.name`: that is the Agent *type*,
/// and both Supervisors below run the same stub program, so it does not tell them apart.
fn view<'a>(agents: &'a [AgentView], name: &str) -> Option<&'a AgentView> {
    agents.iter().find(|a| a.service_instance_name == name)
}

/// What this Client presents: its two Supervisors, plus itself (CLT-self-update-one-lifecycle).
const AGENTS: usize = 3;

/// The stub binary's own file name — what a **bare** program name resolves to inside a Supervisor's
/// owned `program/` directory. Blocks below name their program bare (not by absolute path), because
/// a Server-delivered Supervisor set may run only a program this Client owns
/// (CLT-supervisor-set-and-log-level), and the operator-local blocks use the same shape so the
/// delivered set can restate them verbatim.
fn stub_program_name() -> String {
    Path::new(env!("CARGO_BIN_EXE_stub_agent"))
        .file_name()
        .expect("the stub binary has a file name")
        .to_string_lossy()
        .into_owned()
}

/// Places the stub binary where a bare program name resolves — `<state_dir>/supervisors/<name>/
/// program/<program>` (CLT-plugins-act-through-the-core) — standing in for the package install that
/// would normally put it there. A Supervisor whose owned program is present starts it; one whose
/// program is absent waits for a package, which is not what this test exercises.
fn stage_owned_program(state_dir: &Path, supervisor: &str, program: &str) {
    let program_dir = state_dir
        .join("supervisors")
        .join(supervisor)
        .join("program");
    std::fs::create_dir_all(&program_dir).expect("create the owned program directory");
    let dest = program_dir.join(program);
    std::fs::copy(env!("CARGO_BIN_EXE_stub_agent"), &dest).expect("stage the stub binary");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o755))
            .expect("make the staged program executable");
    }
}

// Verifies: CLT-plugins-act-through-the-core, CLT-modes-and-gateway-bounds, G-1, G-6, G-7, G-14
// Verifies: CLT-plugins-act-through-the-core, CLT-supervisor-set-and-log-level
#[tokio::test]
async fn a_config_change_reaches_both_supervised_agents_over_one_connection() {
    let (server_addr, state, dir, server) = spawn_server();
    // The Client reaches the Server through a relay that can hold back the Server's push.
    let (addr, push_held) = spawn_relay(server_addr, &server);
    let state_dir: PathBuf = dir.path().join("client-state");
    let stub_marker = dir.path().join("stub-marker");
    // Every run of the stub, one line each: how often its process was started.
    let stub_runs = dir.path().join("stub-runs");
    let otelcol_marker = dir.path().join("otelcol-marker");

    let program = stub_program_name();
    let otelcol_block = format!(
        concat!(
            "[[supervisor]]\n",
            "type = \"collector\"\n",
            "name = \"otelcol\"\n",
            "binary = {program:?}\n",
            "args = [\"--touch\", {otelcol_marker:?}]\n",
        ),
        program = program,
        otelcol_marker = otelcol_marker.to_string_lossy(),
    );
    let stub_block = format!(
        concat!(
            "[[supervisor]]\n",
            "type = \"command\"\n",
            "name = \"stub\"\n",
            "command = {program:?}\n",
            "args = [\"--touch\", {stub_marker:?}, \"--log-pid\", {stub_runs:?}]\n",
            "version_args = [\"--version\"]\n",
        ),
        program = program,
        stub_marker = stub_marker.to_string_lossy(),
        stub_runs = stub_runs.to_string_lossy(),
    );
    let toml = format!(
        concat!(
            "endpoint = \"ws://{addr}/v1/opamp\"\n",
            "state_dir = {state:?}\n",
            "heartbeat_interval_secs = 1\n\n",
            "[attributes]\n",
            "env = \"prod\"\n\n",
            // The set the Server delivers below carries arguments; the operator consents to that
            // here, where the Server cannot (CLT-supervisor-set-and-log-level §5).
            "[supervisors]\n",
            "delivered_args = true\n\n",
            "{otelcol_block}\n",
            "{stub_block}",
        ),
        addr = addr,
        state = state_dir.to_string_lossy(),
        otelcol_block = otelcol_block,
        stub_block = stub_block,
    );
    let config_path = dir.path().join("supervisor.toml");
    std::fs::write(&config_path, toml + &common::client_identity(dir.path()))
        .expect("write supervisor.toml");

    // Both owned Supervisors have their program staged before the Client starts, so they run at
    // once rather than waiting for a package (CLT-plugins-act-through-the-core makes the delivery
    // path owned-only).
    stage_owned_program(&state_dir, "otelcol", &program);
    stage_owned_program(&state_dir, "stub", &program);

    let _client = spawn_client(&config_path);

    // Both Supervisors appear as their own connected Agents — over the one WebSocket connection
    // this Client maintains (CLT-modes-and-gateway-bounds: routed by instance_uid alone) — and so
    // does the Client itself, which is an Agent (CLT-self-update-one-lifecycle) whether or not it
    // supervises anything.
    let agents = common::wait_until("every agent connected", || {
        let snapshot = state.snapshot();
        (snapshot.len() == AGENTS && snapshot.iter().all(|a| a.connected)).then_some(snapshot)
    })
    .await;
    assert!(view(&agents, "otelcol").is_some());
    assert!(view(&agents, "stub").is_some());
    assert!(
        view(&agents, "Supervisor Agent").is_some(),
        "the Client is its own Agent (CLT-self-update-one-lifecycle)"
    );
    // The two Supervisors run the *same* stub program, so they report the same Agent type — which
    // is what a type is for, and exactly why it cannot double as the name (CLT-client-measures).
    // They stay apart because the operator's name is its own attribute, out of reach of the fold.
    let otelcol_type = &view(&agents, "otelcol").expect("otelcol view").service_name;
    let stub_type = &view(&agents, "stub").expect("stub view").service_name;
    assert_eq!(
        otelcol_type, stub_type,
        "one program, one type — both blocks name the same stub binary"
    );
    assert!(
        !otelcol_type.is_empty(),
        "a type is reported even though neither block sets `service_name`: \
         the program's file name is the fallback"
    );
    let uids: std::collections::HashSet<_> = agents.iter().map(|a| &a.instance_uid).collect();
    assert_eq!(uids.len(), AGENTS, "each Agent has its own identity");

    // The Foreign Agent runs from the start; the Collector awaits its first configuration. Its
    // first report may still say it is starting, so the wait is for the report that follows.
    let first_stub_pid = common::wait_until("the stub to run", || stub_pid(&stub_marker)).await;
    common::wait_until("the collector awaiting configuration", || {
        let snapshot = state.snapshot();
        view(&snapshot, "otelcol")
            .is_some_and(|a| !a.healthy && a.health_status == "awaiting configuration")
            .then_some(())
    })
    .await;
    assert!(!otelcol_marker.exists(), "no config, no collector");

    // The operator distributes a Configuration for the supervised type, and a YAML one typed for
    // the Client itself — saved, put into a Deployment claiming all three, then rolled out,
    // because saving alone distributes nothing (SRV-deployments-and-pinned-rollouts); the act
    // assigns every Agent the Deployment claims, fits each Configuration to its type, and the
    // Server pushes the release over the socket.
    //
    // The push is held back until each Supervisor's Agent has sent a heartbeat after the rollout.
    // Those heartbeats still name the old hash, so the Server answers them with the offer again,
    // and the same hash reaches each Agent twice: the second is a report, not a second apply
    // (CLT-supervisor-set-and-log-level §15).
    common::save(&state, "fleet", "receivers: {}\n", otelcol_type);
    common::save(&state, "client-yaml", "receivers: {}\n", "supervisor");
    push_held.send_replace(true);
    common::release_to_every_agent(&state, &["fleet", "client-yaml"]);
    let rolled_out: Vec<(String, u64)> = state
        .snapshot()
        .iter()
        .filter(|a| ["otelcol", "stub"].contains(&a.service_instance_name.as_str()))
        .map(|a| (a.instance_uid.clone(), a.sequence_num))
        .collect();
    common::wait_until(
        "a heartbeat from each supervised agent after the rollout",
        || {
            let snapshot = state.snapshot();
            rolled_out
                .iter()
                .all(|(uid, seq)| {
                    snapshot
                        .iter()
                        .any(|a| &a.instance_uid == uid && a.sequence_num > *seq)
                })
                .then_some(())
        },
    )
    .await;
    push_held.send_replace(false);

    // Both Supervisors acknowledge APPLIED and are in sync; the processes restarted on the
    // files. The Client's own Agent receives the one typed for it — its configuration is its
    // Supervisor set (CLT-supervisor-set-and-log-level), and a YAML body is not one: the Client
    // refuses it loudly rather than pretend it took effect.
    common::wait_until("the supervised agents in sync, the client refusing", || {
        let snapshot = state.snapshot();
        let supervised = ["otelcol", "stub"].iter().all(|name| {
            view(&snapshot, name).is_some_and(|a| a.in_sync && a.remote_config_status == "APPLIED")
        });
        let refused =
            view(&snapshot, "Supervisor Agent").is_some_and(|a| a.remote_config_status == "FAILED");
        (supervised && refused).then_some(())
    })
    .await;
    let collector_pid = common::wait_until("the collector to start on the new config", || {
        stub_pid(&otelcol_marker)
    })
    .await;
    assert!(collector_pid > 0);
    let restarted_stub_pid = common::wait_until("the stub to restart", || {
        stub_pid(&stub_marker).filter(|pid| *pid != first_stub_pid)
    })
    .await;
    assert_ne!(restarted_stub_pid, first_stub_pid);

    // The written entry files carry the Configuration's name (SRV-configurations-compose-one-map)
    // and are what the processes were pointed at.
    let collector_argv = std::fs::read_to_string(&otelcol_marker).expect("collector marker");
    assert!(collector_argv.contains("--config"));
    let stub_config = state_dir.join("supervisors/stub/config/fleet");
    assert_eq!(
        std::fs::read_to_string(stub_config).expect("the stub's written config"),
        "receivers: {}\n"
    );

    // Both Agents report healthy now.
    common::wait_until("both agents healthy", || {
        let snapshot = state.snapshot();
        snapshot.iter().all(|a| a.healthy).then_some(())
    })
    .await;

    // The probed process version arrived for both *supervised* Agents: the collector plugin
    // probes `--version` by itself, the command plugin because the block sets `version_args`. The
    // stub prints its SemVer inside free text ("stub_agent version 9.9.9 (test build)").
    common::wait_until("both supervised agents report the probed version", || {
        let snapshot = state.snapshot();
        ["otelcol", "stub"]
            .iter()
            .all(|name| view(&snapshot, name).is_some_and(|a| a.service_version == "9.9.9"))
            .then_some(())
    })
    .await;

    // The Client's own Agent reports the Client's version instead — never a Managed Process's,
    // because it has none (CLT-self-update-one-lifecycle makes it visible;
    // OPS-each-program-stamps-its-version supplies the version).
    let snapshot = state.snapshot();
    let client_agent = view(&snapshot, "Supervisor Agent").expect("the client's own agent");
    assert_ne!(client_agent.service_version, "9.9.9");
    assert!(
        !client_agent.service_version.is_empty(),
        "the Client reports its own baked version"
    );

    // The Client-wide attributes arrived — they describe the *host*, so both Agents carry them
    // (SRV-configurations-compose-one-map).
    let agents = state.snapshot();
    let stub = view(&agents, "stub").expect("stub view");
    let otelcol = view(&agents, "otelcol").expect("otelcol view");
    for agent in [stub, otelcol] {
        assert_eq!(
            agent
                .non_identifying_attributes
                .get("env")
                .map(String::as_str),
            Some("prod"),
            "the host's own tag reaches every Agent on it"
        );
        assert!(
            !agent.non_identifying_attributes.contains_key("role"),
            "no block tags one Agent any more (CLT-plugins-act-through-the-core)"
        );
    }

    // Tagging *one* Agent among several is the fleet's job now: one label, keyed by the Agent's
    // uid, matched by the same Selectors — and it takes effect without touching the host's file
    // (SRV-fleet-record-agents-hosts, CLT-plugins-act-through-the-core).
    let uid = hivevm_opamp::uid::InstanceUid::parse(&stub.instance_uid)
        .expect("the uid the Server holds");
    assert!(state
        .set_labels(&uid, [("role".to_string(), "edge".to_string())].into())
        .is_ok());
    let agents = state.snapshot();
    assert_eq!(
        view(&agents, "stub")
            .expect("stub view")
            .labels
            .get("role")
            .map(String::as_str),
        Some("edge")
    );
    assert!(!view(&agents, "otelcol")
        .expect("otelcol view")
        .labels
        .contains_key("role"));

    // …and a Deployment aimed at it reaches that Agent and no other. The label replaced the
    // Agent's labels, so the stub has left the fleet-wide channel: an Agent belongs to one
    // Deployment, and this one holds both Configurations (SRV-deployments-and-pinned-rollouts).
    common::save(&state, "edge-extra", "processors: {}\n", otelcol_type);
    assert_eq!(
        common::release(
            &state,
            "edge",
            &[("role", "edge")],
            &["fleet", "edge-extra"]
        ),
        1,
        "the edge Deployment claims the stub alone"
    );
    common::wait_until("the stub to apply both entries", || {
        let snapshot = state.snapshot();
        let stub = view(&snapshot, "stub")?;
        (stub.in_sync
            && stub.matched_configurations == ["edge-extra", "fleet"]
            && stub.remote_config_status == "APPLIED")
            .then_some(())
    })
    .await;
    common::wait_until("the collector to stay on the fleet configuration", || {
        let snapshot = state.snapshot();
        let otelcol = view(&snapshot, "otelcol")?;
        (otelcol.in_sync && otelcol.matched_configurations == ["fleet"]).then_some(())
    })
    .await;
    // The stub ran three times: at the start, on the fleet configuration offered twice, and on
    // the edge one. The edge apply waits in the process adapter's queue behind any apply before
    // it, so a second apply of the fleet configuration would have started the stub by now.
    let runs = std::fs::read_to_string(&stub_runs).expect("the stub's runs");
    assert_eq!(
        runs.lines().count(),
        3,
        "a configuration offered twice is applied once: {runs}"
    );
    let stub_extra = state_dir.join("supervisors/stub/config/edge-extra");
    assert_eq!(
        std::fs::read_to_string(stub_extra).expect("the stub's second entry file"),
        "processors: {}\n"
    );

    // Heartbeats (ReportsHeartbeat, 1 s in this test): with nothing left to change, every
    // Agent's sequence number keeps advancing and the description survives — routine reports,
    // not ReportFullState churn.
    let quiesced: Vec<(String, u64)> = state
        .snapshot()
        .iter()
        .map(|a| (a.instance_uid.clone(), a.sequence_num))
        .collect();
    assert!(state
        .snapshot()
        .iter()
        .all(|a| a.capabilities.iter().any(|c| c == "ReportsHeartbeat")));
    common::wait_until(
        "heartbeats to advance every agent's sequence number",
        || {
            let snapshot = state.snapshot();
            quiesced
                .iter()
                .all(|(uid, seq)| {
                    snapshot.iter().any(|a| {
                        &a.instance_uid == uid
                            && a.sequence_num > *seq
                            && !a.service_name.is_empty()
                    })
                })
                .then_some(())
        },
    )
    .await;

    // ——— The Server manages the Client's own Supervisor set (CLT-supervisor-set-and-log-level) ———

    // The YAML Configuration typed for the Client keeps poisoning its composed map. A pinned
    // Configuration cannot be deleted (SRV-deployments-and-pinned-rollouts), and taking it out of
    // the Deployment withdraws nothing already rolled out (SRV-deployments-and-pinned-rollouts) —
    // the Client keeps its pinned assignment until the next press. So the recovery is to take it
    // out and press the Deployments again: the Client's release drops it, while the Supervisors'
    // revision — body and role unchanged — keeps its hash.
    assert!(
        state.delete_configuration("client-yaml").is_err(),
        "a pinned Configuration is not deleted"
    );
    state
        .remove_deployment_configuration(common::FLEET_DEPLOYMENT, "client-yaml")
        .expect("take it out of the Deployment");
    for deployment in [common::FLEET_DEPLOYMENT, "edge"] {
        state
            .rollout_deployment(deployment)
            .expect("roll out without it");
    }
    common::wait_until("the supervised agents to settle on the fleet map", || {
        let snapshot = state.snapshot();
        ["otelcol", "stub"]
            .iter()
            .all(|name| {
                view(&snapshot, name).is_some_and(|a| {
                    a.in_sync
                        && a.remote_config_status == "APPLIED"
                        && a.assigned_configurations.iter().any(|c| c == "fleet")
                })
            })
            .then_some(())
    })
    .await;

    // A Configuration typed for the Client itself carries `[[supervisor]]` blocks: the running
    // two, verbatim, plus a third. Unchanged blocks ride through — the stub must keep its pid.
    let added_marker = dir.path().join("added-marker");
    let added_block = format!(
        concat!(
            "[[supervisor]]\n",
            "type = \"command\"\n",
            "name = \"added\"\n",
            "command = {program:?}\n",
            "args = [\"--touch\", {added_marker:?}]\n",
        ),
        program = program,
        added_marker = added_marker.to_string_lossy(),
    );
    // The added Supervisor is owned too (CLT-supervisor-set-and-log-level): stage its program
    // before the set is delivered, so the block the Server pushes starts a process instead of
    // waiting for a package.
    stage_owned_program(&state_dir, "added", &program);
    let stub_pid_before = stub_pid(&stub_marker).expect("the stub runs");
    common::save(
        &state,
        "client-supervisors",
        &format!("{otelcol_block}\n{stub_block}\n{added_block}"),
        "supervisor",
    );
    common::release(
        &state,
        common::FLEET_DEPLOYMENT,
        &[common::CHANNEL],
        &["client-supervisors"],
    );

    common::wait_until("the added supervisor to connect, the set applied", || {
        let snapshot = state.snapshot();
        let added = view(&snapshot, "added").is_some_and(|a| a.connected);
        let applied = view(&snapshot, "Supervisor Agent")
            .is_some_and(|a| a.in_sync && a.remote_config_status == "APPLIED");
        (added && applied).then_some(())
    })
    .await;
    let _ = common::wait_until("the added stub to run", || stub_pid(&added_marker)).await;
    let rewritten = std::fs::read_to_string(&config_path).expect("read back supervisor.toml");
    assert!(rewritten.contains("name = \"added\""), "{rewritten}");
    assert!(
        rewritten.contains("env = \"prod\"") && rewritten.contains("heartbeat_interval_secs = 1"),
        "the operator's globals survive the rewrite: {rewritten}"
    );
    assert_eq!(
        stub_pid(&stub_marker),
        Some(stub_pid_before),
        "an unchanged supervisor rides through the apply untouched"
    );

    // Removing the block stops its Supervisor and retires its Agent: the goodbye arrives, the
    // file no longer names it — and the unchanged neighbours still ride through.
    common::save(
        &state,
        "client-supervisors",
        &format!("{otelcol_block}\n{stub_block}"),
        "supervisor",
    );
    state
        .rollout_deployment(common::FLEET_DEPLOYMENT)
        .expect("roll out the shrunken set");

    common::wait_until("the added supervisor to say goodbye", || {
        let snapshot = state.snapshot();
        let gone = view(&snapshot, "added").is_some_and(|a| !a.connected);
        let applied = view(&snapshot, "Supervisor Agent")
            .is_some_and(|a| a.in_sync && a.remote_config_status == "APPLIED");
        (gone && applied).then_some(())
    })
    .await;
    let rewritten = std::fs::read_to_string(&config_path).expect("read back supervisor.toml");
    assert!(!rewritten.contains("\"added\""), "{rewritten}");
    assert_eq!(
        stub_pid(&stub_marker),
        Some(stub_pid_before),
        "the unchanged supervisors ride through the removal too"
    );

    // A removed Supervisor is purged (CLT-plugins-act-through-the-core): its whole directory —
    // identity, program, written configuration — goes with it, while the supervisors that stay keep
    // theirs.
    common::wait_until("the removed supervisor's directory to be purged", || {
        (!state_dir.join("supervisors/added").exists()).then_some(())
    })
    .await;
    assert!(
        state_dir.join("supervisors/stub/instance-uid").is_file(),
        "a supervisor that stays keeps its directory and identity"
    );
}

/// A delivered Supervisor set with one block the Client refuses is refused whole: the running
/// Supervisor keeps its process, `supervisor.toml` keeps every byte, and the Client's own Agent
/// reports the refusal.
/// Verifies: CLT-supervisor-set-and-log-level
#[tokio::test]
async fn a_refused_supervisor_set_leaves_the_running_supervisors_untouched() {
    let (addr, state, dir, _server) = spawn_server();
    let state_dir: PathBuf = dir.path().join("client-state");
    let marker = dir.path().join("stub-marker");
    let program = stub_program_name();
    let toml = format!(
        concat!(
            "endpoint = \"ws://{addr}/v1/opamp\"\n",
            "state_dir = {state:?}\n",
            "heartbeat_interval_secs = 1\n\n",
            // Consent to delivered arguments, so the one refusal is the unknown kind.
            "[supervisors]\n",
            "delivered_args = true\n\n",
            "[[supervisor]]\n",
            "type = \"command\"\n",
            "name = \"stub\"\n",
            "command = {program:?}\n",
            "args = [\"--touch\", {marker:?}]\n",
        ),
        addr = addr,
        state = state_dir.to_string_lossy(),
        program = program,
        marker = marker.to_string_lossy(),
    );
    let config_path = dir.path().join("supervisor.toml");
    std::fs::write(&config_path, toml + &common::client_identity(dir.path())).expect("write");
    let written = std::fs::read(&config_path).expect("read");
    stage_owned_program(&state_dir, "stub", &program);
    let _client = spawn_client(&config_path);

    let pid = common::wait_until("the stub to run", || stub_pid(&marker)).await;
    common::wait_until("the Client's own Agent", || {
        view(&state.snapshot(), "Supervisor Agent").map(|_| ())
    })
    .await;

    // The stub with other arguments — applied, it would restart — beside a kind no Client has.
    let offered = format!(
        concat!(
            "[[supervisor]]\n",
            "type = \"command\"\n",
            "name = \"stub\"\n",
            "command = {program:?}\n",
            "args = [\"--touch\", {marker:?}, \"--changed\"]\n\n",
            "[[supervisor]]\n",
            "type = \"shell\"\n",
            "name = \"intruder\"\n",
            "command = \"sh\"\n",
        ),
        program = program,
        marker = marker.to_string_lossy(),
    );
    common::save(&state, "supervisor-set", &offered, "supervisor");
    common::release_to_every_agent(&state, &["supervisor-set"]);

    let refusal = common::wait_until("the Client to refuse the set", || {
        view(&state.snapshot(), "Supervisor Agent")
            .filter(|agent| agent.remote_config_status == "FAILED")
            .map(|agent| agent.remote_config_error.clone())
    })
    .await;
    assert!(
        refusal.contains("shell"),
        "the refusal names the kind: {refusal}"
    );

    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(
        stub_pid(&marker),
        Some(pid),
        "the running Supervisor was restarted"
    );
    assert_eq!(
        std::fs::read(&config_path).expect("read"),
        written,
        "supervisor.toml changed"
    );
    assert!(
        view(&state.snapshot(), "intruder").is_none(),
        "the refused block started"
    );
}

/// CLT-plugins-act-through-the-core over one connection: a released Configuration reaches the
/// unlisted Supervisor and not the listed one, whose Agent declares neither remote-configuration
/// capability. Switched back on, the next start declares both, is offered what is released, and the
/// stored offer replaces every file in `config/`, the operator's included
/// (CLT-supervisor-set-and-log-level §35).
/// Verifies: CLT-supervisor-set-and-log-level
#[tokio::test]
async fn a_server_offers_no_configuration_to_a_listed_supervisor() {
    let (addr, state, dir, _server) = spawn_server();
    let state_dir: PathBuf = dir.path().join("client-state");
    let program = stub_program_name();
    let block = |name: &str| {
        format!(
            "[[supervisor]]\ntype = \"command\"\nname = {name:?}\ncommand = {program:?}\n\
             args = [\"--touch\", {marker:?}]\n\n",
            marker = dir.path().join(format!("{name}-marker")).to_string_lossy(),
        )
    };
    let write_config = |listed: &str| {
        let toml = format!(
            "endpoint = \"ws://{addr}/v1/opamp\"\nstate_dir = {state:?}\n\
             heartbeat_interval_secs = 1\n\n[supervisors]\nremote_config_disabled = {listed}\n\n\
             {open}{closed}",
            state = state_dir.to_string_lossy(),
            open = block("open"),
            closed = block("closed"),
        );
        let path = dir.path().join("supervisor.toml");
        std::fs::write(&path, toml + &common::client_identity(dir.path()))
            .expect("write supervisor.toml");
        path
    };
    stage_owned_program(&state_dir, "open", &program);
    stage_owned_program(&state_dir, "closed", &program);
    let operators_file = state_dir.join("supervisors/closed/config/local.conf");
    std::fs::create_dir_all(operators_file.parent().expect("config/")).expect("config/");
    std::fs::write(&operators_file, "mine\n").expect("the operator's file");

    let client = spawn_client(&write_config("[\"closed\"]"));
    common::wait_until("every agent connected", || {
        let snapshot = state.snapshot();
        (snapshot.len() == AGENTS && snapshot.iter().all(|a| a.connected)).then_some(())
    })
    .await;
    let declares = |name: &str, capability: &str| {
        view(&state.snapshot(), name)
            .is_some_and(|a| a.capabilities.iter().any(|c| c == capability))
    };
    assert!(declares("open", "AcceptsRemoteConfig"));
    for capability in ["AcceptsRemoteConfig", "ReportsRemoteConfig"] {
        assert!(
            !declares("closed", capability),
            "closed declares {capability}"
        );
    }
    assert!(declares("closed", "ReportsEffectiveConfig"));

    // Both run the same program, so they report one Agent type, which the Configuration is for.
    let supervised_type = view(&state.snapshot(), "open")
        .expect("open view")
        .service_name
        .clone();
    common::save(&state, "fleet", "receivers: {}\n", &supervised_type);
    common::release_to_every_agent(&state, &["fleet"]);
    common::wait_until("the unlisted Supervisor in sync", || {
        view(&state.snapshot(), "open")
            .filter(|a| a.in_sync && a.remote_config_status == "APPLIED")
            .map(|_| ())
    })
    .await;
    // Over the same connection, a few exchanges later: still nothing for the listed one.
    tokio::time::sleep(Duration::from_secs(2)).await;
    let snapshot = state.snapshot();
    let closed = view(&snapshot, "closed").expect("closed view");
    assert_eq!(
        closed.remote_config_status, "UNSET",
        "no status from the listed Supervisor"
    );
    assert!(!state_dir.join("supervisors/closed/config/fleet").exists());
    assert!(!state_dir
        .join("supervisors/closed/remote-config.pb")
        .exists());
    assert!(operators_file.is_file());

    // Switched back on: the next start declares both and takes what is released.
    drop(client);
    let _client = spawn_client(&write_config("[]"));
    common::wait_until(
        "the formerly listed Supervisor to apply the release",
        || {
            view(&state.snapshot(), "closed")
                .filter(|a| {
                    a.connected
                        && a.remote_config_status == "APPLIED"
                        && a.capabilities.iter().any(|c| c == "AcceptsRemoteConfig")
                })
                .map(|_| ())
        },
    )
    .await;
    assert_eq!(
        std::fs::read_to_string(state_dir.join("supervisors/closed/config/fleet"))
            .expect("the stored entry"),
        "receivers: {}\n"
    );
    assert!(
        !operators_file.exists(),
        "the first stored offer replaces every file in config/"
    );
}

/// CLT-supervisor-set-and-log-level over one connection: a host that keeps its Supervisor set is
/// offered none. A released set that would add a block reaches neither `supervisor.toml` nor the
/// running Supervisors, and the Client's own Agent declares neither remote-configuration capability
/// and reports no status. Switched back on, the next start is offered the released set, and it
/// replaces the `[[supervisor]]` array, the operator's block included
/// (CLT-supervisor-set-and-log-level §27).
/// Verifies: CLT-supervisor-set-and-log-level
#[tokio::test]
async fn a_server_offers_no_supervisor_set_to_a_host_that_keeps_it() {
    let (addr, state, dir, _server) = spawn_server();
    let state_dir: PathBuf = dir.path().join("client-state");
    let marker = dir.path().join("stub-marker");
    let program = stub_program_name();
    let config_path = dir.path().join("supervisor.toml");
    let write_config = |server_manages_set: bool| {
        let toml = format!(
            concat!(
                "endpoint = \"ws://{addr}/v1/opamp\"\n",
                "state_dir = {state:?}\n",
                "heartbeat_interval_secs = 1\n\n",
                "[supervisors]\n",
                "server_manages_set = {manages}\n\n",
                "[[supervisor]]\n",
                "type = \"command\"\n",
                "name = \"stub\"\n",
                "command = {program:?}\n",
                "args = [\"--touch\", {marker:?}]\n",
            ),
            addr = addr,
            state = state_dir.to_string_lossy(),
            manages = server_manages_set,
            program = program,
            marker = marker.to_string_lossy(),
        );
        std::fs::write(&config_path, toml + &common::client_identity(dir.path()))
            .expect("write supervisor.toml");
        std::fs::read(&config_path).expect("read")
    };
    let written = write_config(false);
    stage_owned_program(&state_dir, "stub", &program);
    let client = spawn_client(&config_path);

    let pid = common::wait_until("the stub to run", || stub_pid(&marker)).await;
    let capabilities = common::wait_until("the Client's own Agent", || {
        view(&state.snapshot(), "Supervisor Agent")
            .filter(|a| a.connected)
            .map(|a| a.capabilities.clone())
    })
    .await;
    for capability in ["AcceptsRemoteConfig", "ReportsRemoteConfig"] {
        assert!(
            !capabilities.iter().any(|c| c == capability),
            "the Client's own Agent declares {capability}"
        );
    }
    assert!(capabilities.iter().any(|c| c == "ReportsEffectiveConfig"));

    common::save(
        &state,
        "supervisor-set",
        &format!("[[supervisor]]\ntype = \"command\"\nname = \"added\"\ncommand = {program:?}\n"),
        "supervisor",
    );
    common::release_to_every_agent(&state, &["supervisor-set"]);

    // A few exchanges later: nothing reached the host.
    tokio::time::sleep(Duration::from_secs(3)).await;
    let snapshot = state.snapshot();
    let own = view(&snapshot, "Supervisor Agent").expect("own view");
    assert_eq!(own.remote_config_status, "UNSET", "a status from the host");
    assert!(
        view(&snapshot, "added").is_none(),
        "the released block started"
    );
    assert_eq!(
        std::fs::read(&config_path).expect("read"),
        written,
        "supervisor.toml changed"
    );
    assert_eq!(
        stub_pid(&marker),
        Some(pid),
        "the running Supervisor was restarted"
    );
    assert!(!state_dir.join("remote-config.pb").exists());

    // Switched back on: the next start takes the released set, which replaces the operator's.
    drop(client);
    write_config(true);
    let _client = spawn_client(&config_path);
    common::wait_until("the Client to apply the released set", || {
        view(&state.snapshot(), "Supervisor Agent")
            .filter(|a| {
                a.connected
                    && a.remote_config_status == "APPLIED"
                    && a.capabilities.iter().any(|c| c == "AcceptsRemoteConfig")
            })
            .map(|_| ())
    })
    .await;
    let rewritten = std::fs::read_to_string(&config_path).expect("read");
    assert!(rewritten.contains("name = \"added\""), "{rewritten}");
    assert!(!rewritten.contains("name = \"stub\""), "{rewritten}");
    assert!(
        rewritten.contains("server_manages_set = true"),
        "{rewritten}"
    );
}

/// Whether `pid` names a process that still runs. A program the Client left behind is reparented
/// and reaped once it ends, so it does not linger as a zombie.
#[cfg(unix)]
fn running(pid: u32) -> bool {
    let pid = libc::pid_t::try_from(pid).expect("a pid");
    // SAFETY: signal 0 only checks that the process exists; nothing is delivered.
    unsafe { libc::kill(pid, 0) == 0 }
}

/// Dropping the Client under test stops it as its service manager would, so the programs it
/// started itself end with it: a kill alone left them running after every test.
/// Verifies: CLT-plugins-act-through-the-core
#[cfg(unix)]
#[tokio::test]
async fn a_dropped_client_leaves_none_of_its_programs_running() {
    let (addr, _state, dir, _server) = spawn_server();
    let state_dir: PathBuf = dir.path().join("client-state");
    let marker = dir.path().join("stub-marker");
    let program = stub_program_name();
    let config_path = dir.path().join("supervisor.toml");
    let toml = format!(
        concat!(
            "endpoint = \"ws://{addr}/v1/opamp\"\n",
            "state_dir = {state:?}\n\n",
            "[[supervisor]]\n",
            "type = \"command\"\n",
            "name = \"stub\"\n",
            "command = {program:?}\n",
            "args = [\"--touch\", {marker:?}]\n",
        ),
        addr = addr,
        state = state_dir.to_string_lossy(),
        program = program,
        marker = marker.to_string_lossy(),
    );
    std::fs::write(&config_path, toml + &common::client_identity(dir.path()))
        .expect("write supervisor.toml");
    stage_owned_program(&state_dir, "stub", &program);
    let client = spawn_client(&config_path);
    let pid = common::wait_until("the stub to run", || stub_pid(&marker)).await;
    assert!(running(pid), "the stub runs when the Client is dropped");

    drop(client);
    assert_eq!(
        stub_pid(&marker),
        Some(pid),
        "no other stub was started, so this one's ending is the Client's doing"
    );

    common::wait_until("the stub to end with the Client", || {
        (!running(pid)).then_some(())
    })
    .await;
}

/// The Server answers while the test holds its own thread, as a store's write synced to disk holds
/// it on a loaded host: the Client's one connection stands through a hold longer than its silence
/// bound of one heartbeat interval (SEC-tls13-transports-bounded). A Server that fell silent with
/// the test was left, and the Client came back only after a wait of up to 30 s, past the deadline
/// of a test's next wait.
#[tokio::test]
async fn the_server_answers_while_the_test_holds_its_thread() {
    let (addr, state, dir, _server) = spawn_server();
    let config_path = dir.path().join("supervisor.toml");
    let toml = format!(
        "endpoint = \"ws://{addr}/v1/opamp\"\nstate_dir = {state:?}\nheartbeat_interval_secs = 1\n",
        state = dir.path().join("client-state").to_string_lossy(),
    );
    std::fs::write(&config_path, toml + &common::client_identity(dir.path()))
        .expect("write supervisor.toml");
    let _client = spawn_client(&config_path);
    common::wait_until("the Client's own Agent connected", || {
        view(&state.snapshot(), "Supervisor Agent")
            .is_some_and(|agent| agent.connected)
            .then_some(())
    })
    .await;

    // timed: the hold under test, twice the Client's silence bound
    std::thread::sleep(Duration::from_secs(2));

    // A report sent after the hold: a connection the Client left is in its output by then.
    let held = view(&state.snapshot(), "Supervisor Agent")
        .expect("the Client's own Agent")
        .sequence_num;
    common::wait_until("a report after the hold", || {
        view(&state.snapshot(), "Supervisor Agent")
            .is_some_and(|agent| agent.connected && agent.sequence_num > held)
            .then_some(())
    })
    .await;
    let output =
        std::fs::read_to_string(config_path.with_extension("log")).expect("the Client's output");
    assert!(
        !output.contains("connection lost"),
        "the Client left the Server during the hold"
    );
}
