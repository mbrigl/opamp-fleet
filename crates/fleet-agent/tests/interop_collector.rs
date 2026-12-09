//! The Collector as the second oracle (API-protocol-checked-by-two-oracles §9, §18 to §21): a
//! released `otelcol-contrib` with its `opampextension`, run by a Collector Supervisor of the real
//! Client against the real Server, reports through the Supervisor Endpoint as G-16 asks.
//!
//! `collector_extension_e2e.rs` holds the same path with the test in the extension's place, on
//! every run. This test puts the extension itself there: its own reading of the protocol, its
//! configuration as `docs/manual/client-supervisors.md` shows it, read from the manual, and the token
//! expanded from its environment. The test needs the pinned `otelcol-contrib`
//! (`scripts/lib/otelcol.sh`), so it is `#[ignore]`d and runs in the interop job:
//!
//! ```text
//! OTELCOL_CONTRIB=/path/to/otelcol-contrib \
//!   cargo test -p fleet-agent --test interop_collector -- --ignored --nocapture
//! ```
//!
//! Without `OTELCOL_CONTRIB` it looks for `otelcol-contrib` on the `PATH`.
//!
//! Not structural: it reads the manual's extension block to run the Collector on it, and decides
//! what the Collector reports, a behaviour; scripts/check-interop.sh runs it, in the interop job and
//! wherever `otelcol-contrib` is at hand.

mod common;

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use fleet_server::fleet::AgentView;

/// Stops the Client on drop, and with it the Collector it started, so a failing assertion never
/// leaks either.
struct ClientUnderTest(Child);

impl Drop for ClientUnderTest {
    fn drop(&mut self) {
        common::stop_client(&mut self.0);
    }
}

/// A Collector starts a pipeline and its extension before it reports, and the release binary is
/// large to load on a busy runner: past the shared deadline, but bounded.
const COLLECTOR_DEADLINE: Duration = Duration::from_secs(120); // timed: the bound of a wait_until_within

/// The port the manual's example pins, which the test swaps for a free one.
const MANUAL_PORT: &str = "4321";

/// The `otelcol-contrib` the test runs: `OTELCOL_CONTRIB`, else the first on the `PATH`.
fn otelcol_contrib() -> PathBuf {
    if let Some(path) = std::env::var_os("OTELCOL_CONTRIB") {
        return PathBuf::from(path);
    }
    std::env::var_os("PATH")
        .and_then(|paths| {
            std::env::split_paths(&paths)
                .map(|dir| dir.join("otelcol-contrib"))
                .find(|candidate| candidate.is_file())
        })
        .unwrap_or_else(|| {
            panic!(
                "no otelcol-contrib: set OTELCOL_CONTRIB or put the binary scripts/lib/otelcol.sh \
                 pins on the PATH"
            )
        })
}

/// The extension's configuration exactly as the manual shows it: the first YAML block after its
/// paragraph on the `opampextension`, with the pinned port the test cannot use swapped out.
fn manual_extension_block(port: u16) -> String {
    let manual =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/manual/client-supervisors.md");
    let text = std::fs::read_to_string(&manual).expect("read the manual's Supervisors page");
    let from = text
        .find("**With the `opampextension`**")
        .expect("the manual's paragraph on the opampextension");
    let rest = &text[from..];
    let start = rest.find("```yaml\n").expect("its YAML block") + "```yaml\n".len();
    let end = rest[start..]
        .find("```")
        .expect("the end of its YAML block");
    let block = &rest[start..start + end];
    assert!(
        block.contains(&format!(":{MANUAL_PORT}/")),
        "the manual's block no longer pins port {MANUAL_PORT}; update the test"
    );
    block.replace(&format!(":{MANUAL_PORT}/"), &format!(":{port}/"))
}

/// The `service.version` the Collector states of itself, which its `--version` cannot print, so
/// only the extension's description can carry it to the Server.
const MARKER_VERSION: &str = "interop-marker";

/// The rest a Collector needs to run: one pipeline that reaches nothing, no listener of its own
/// telemetry, so the test opens no port beside the endpoint, and the marker version in the
/// resource the extension describes.
fn pipeline() -> String {
    format!(
        "\
receivers:
  nop:
exporters:
  nop:
service:
  pipelines:
    traces:
      receivers: [nop]
      exporters: [nop]
  telemetry:
    metrics:
      level: none
    resource:
      service.version: {MARKER_VERSION}
"
    )
}

fn view<'a>(agents: &'a [AgentView], name: &str) -> Option<&'a AgentView> {
    agents.iter().find(|a| a.service_instance_name == name)
}

/// Places the Collector where the Supervisor's bare program name resolves, as a package would.
fn stage_owned_program(state_dir: &Path, supervisor: &str, source: &Path) {
    let program_dir = state_dir
        .join("supervisors")
        .join(supervisor)
        .join("program");
    std::fs::create_dir_all(&program_dir).expect("create the owned program directory");
    let dest = program_dir.join("otelcol-contrib");
    std::fs::copy(source, &dest).expect("stage otelcol-contrib");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o755))
            .expect("make the staged program executable");
    }
}

/// The released Collector, configured as the manual says, reports its `service.*` description, its
/// health, its effective configuration and its available components through the Supervisor
/// Endpoint, and they reach the Server on its Supervisor's Agent, which keeps its identity.
/// Verifies: API-protocol-checked-by-two-oracles
// Verifies: G-16, CLT-modes-and-gateway
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs the pinned otelcol-contrib; run with --ignored in the interop job"]
async fn otelcol_contrib_reports_through_the_supervisor_endpoint() {
    fleet_tls::install_ring_provider();
    let collector = otelcol_contrib();
    let dir = tempfile::tempdir().expect("tempdir");
    let state = Arc::new(common::fleet_state(dir.path()));
    let app = fleet_server::agent_app(state.clone(), fleet_server::agent_cases::Admission::open());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind the server");
    let addr = listener.local_addr().expect("local addr");
    tokio::spawn(async move {
        axum::serve(listener, app).await.expect("serve");
    });

    // The block of the manual, with the free port in place of the one it pins.
    let state_dir = dir.path().join("client-state");
    stage_owned_program(&state_dir, "otelcol-contrib", &collector);
    let port = common::spare_port();
    let config_path = dir.path().join("supervisor.toml");
    std::fs::write(
        &config_path,
        format!(
            concat!(
                "endpoint = \"ws://{addr}/v1/opamp\"\n",
                "state_dir = {state_dir:?}\n",
                "heartbeat_interval_secs = 1\n",
                "[[supervisor]]\n",
                "type = \"collector\"\n",
                "name = \"otelcol-contrib\"\n",
                "binary = \"otelcol-contrib\"\n",
                "endpoint_port = {port}\n",
                "{identity}",
            ),
            addr = addr,
            state_dir = state_dir.to_string_lossy(),
            port = port,
            identity = common::client_identity(dir.path()),
        ),
    )
    .expect("write supervisor.toml");
    let _client = ClientUnderTest(
        Command::new(env!("CARGO_BIN_EXE_supervisor"))
            .arg("--config")
            .arg(&config_path)
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("spawn the client"),
    );

    let (collector_type, supervisor_uid) =
        common::wait_until("the Collector's Supervisor to appear as an Agent", || {
            view(&state.snapshot(), "otelcol-contrib")
                .map(|a| (a.service_name.clone(), a.instance_uid.clone()))
        })
        .await;

    // Two Configurations, each its own `--config`, which the Collector merges: the manual's block
    // as it stands, and a pipeline. The comment marks what the Supervisor would echo as its own
    // effective configuration; the Collector's rendering of what it runs carries no comment.
    common::save(
        &state,
        "opamp",
        &format!("# delivered\n{}", manual_extension_block(port)),
        &collector_type,
    );
    common::save(&state, "pipeline", &pipeline(), &collector_type);
    common::release_to_every_agent(&state, &["opamp", "pipeline"]);

    // What only the extension reports: the version the Collector states of itself, its own
    // health, the configuration it runs as it renders it, and the components it was built with.
    let (uid, agent_type, components, effective) = common::wait_until_within(
        COLLECTOR_DEADLINE,
        "the extension's report to reach the Server",
        || {
            let agents = state.snapshot();
            let agent = view(&agents, "otelcol-contrib")?;
            // The Supervisor itself reports only `running`, healthy, or `starting`, unhealthy, so
            // a healthy report with another status is the Collector's own.
            let reached = !agent.available_components.is_empty()
                && agent.service_version == MARKER_VERSION
                && agent.effective_config.contains("opamp")
                && !agent.effective_config.contains("# delivered")
                && agent.healthy
                && !["running", "starting"].contains(&agent.health_status.as_str());
            reached.then(|| {
                (
                    agent.instance_uid.clone(),
                    agent.service_name.clone(),
                    agent.available_components.clone(),
                    agent.effective_config.clone(),
                )
            })
        },
    )
    .await;
    assert!(
        components.iter().any(|c| c == "extensions"),
        "the Collector's components name no extensions: {components:?}"
    );
    assert!(
        effective.contains("nop"),
        "the effective configuration is not the one the Collector runs: {effective}"
    );

    // Content, not identity: the report lands on the Supervisor's own Agent, which keeps its
    // instance_uid and its type, and the extension is no Agent of its own.
    assert_eq!(
        uid, supervisor_uid,
        "the report moved the Supervisor's identity"
    );
    assert_eq!(
        agent_type, collector_type,
        "the type stays the block's, not the process's"
    );
    assert_eq!(
        state.snapshot().len(),
        2,
        "the Client and its one Supervisor, and no Agent for the extension"
    );
}
