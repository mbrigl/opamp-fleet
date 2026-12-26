//! The Agents tab of the bundled UI, laid out in headless Chromium against the real Operator plane
//! (DEV-tests-nextest-sensor-chromium): the heads of the fleet's table at the widths an
//! operator's browser has.

mod browser;
mod support;

use browser::Ui;

/// Each head of the Agents table whose label is wider than its column, by the label and the
/// widths, as the page lays them out.
const OVERFLOWING_HEADS: &str = "JSON.stringify([...document.querySelectorAll('#head-row th')]
   .filter((th) => th.scrollWidth > th.clientWidth)
   .map((th) => `${th.textContent.trim()}: ${th.scrollWidth} > ${th.clientWidth}`))";

/// At a desktop browser's widths, every head of the Agents table fits its column, so no label is
/// written across its neighbour's; from 1440 px on the table fits the page without scrolling,
/// and below it the table scrolls rather than squeeze its columns.
/// Verifies: DEV-tests-nextest-sensor-chromium
#[tokio::test]
async fn every_head_of_the_agents_table_fits_its_column() {
    let server = support::spawn().await;
    let ui = Ui::open(&format!("http://{}/", server.rest_addr)).await;
    for width in [1280, 1440, 1920] {
        ui.resize(width, 900).await;
        assert_eq!(
            ui.eval::<i64>("window.innerWidth").await,
            width,
            "the window's width"
        );
        let overflowing: Vec<String> =
            serde_json::from_str(&ui.eval::<String>(OVERFLOWING_HEADS).await).expect("json");
        assert!(
            overflowing.is_empty(),
            "at {width} px, heads wider than their columns: {overflowing:?}"
        );
        let scrolls: bool = ui
            .eval(
                "(() => { const w = document.querySelector('#head-row').closest('.table-wrap'); \
                   return w.scrollWidth > w.clientWidth; })()",
            )
            .await;
        assert_eq!(
            scrolls,
            width < 1440,
            "at {width} px, the table scrolls: {scrolls}"
        );
    }
    // Only the Agents table keeps a width of its own; the others still take their container's.
    let floored: Vec<String> = serde_json::from_str(
        &ui.eval::<String>(
            "JSON.stringify([...document.querySelectorAll('table:not(.agents)')]
               .map((t) => getComputedStyle(t).minWidth).filter((w) => w !== '0px' && w !== 'auto'))",
        )
        .await,
    )
    .expect("json");
    assert!(
        floored.is_empty(),
        "other tables with a minimum width: {floored:?}"
    );
    ui.finish().await;
}

/// The text and the hover title of each package chip on the Agents tab.
const PACKAGE_CHIPS: &str = "JSON.stringify([...document.querySelectorAll('span.pill')]
   .filter((s) => s.textContent.startsWith('pkg: '))
   .map((s) => [s.textContent, s.title, s.className]))";

/// The package chips of the page, each as its text, title and classes.
async fn chips(ui: &Ui) -> Vec<(String, String, String)> {
    serde_json::from_str(&ui.eval::<String>(PACKAGE_CHIPS).await).expect("json")
}

/// An Agent reports a package uninstalling, then failing to uninstall (opamp-spec v0.21.0). The
/// Agents tab says so on the chip itself, apart from an install, and the failure's title names
/// the status beside its reason.
/// Verifies: PKG-signed-packages-and-delivery, DEV-tests-nextest-sensor-chromium
#[tokio::test]
async fn an_uninstall_reads_apart_from_an_install_on_the_agents_tab() {
    use hivevm_opamp::proto::{
        AgentCapabilities, AgentToServer, PackageStatus, PackageStatusEnum, PackageStatuses,
    };
    use prost::Message as _;

    let server = support::spawn().await;
    let uid = hivevm_opamp::uid::InstanceUid::default();
    let report = |sequence: u64, status: PackageStatusEnum, error: &str| -> AgentToServer {
        let mut report = support::full_report(&uid, "collector", sequence);
        report.capabilities |= AgentCapabilities::ReportsPackageStatuses as u64;
        report.package_statuses = Some(PackageStatuses {
            packages: [(
                "otelcol".to_string(),
                PackageStatus {
                    name: "otelcol".to_string(),
                    agent_has_version: "1.2.3".to_string(),
                    status: status as i32,
                    error_message: error.to_string(),
                    ..Default::default()
                },
            )]
            .into(),
            ..Default::default()
        });
        report
    };
    let send = |msg: AgentToServer| {
        let addr = server.addr;
        async move {
            let response = reqwest::Client::new()
                .post(format!("http://{addr}/v1/opamp"))
                .header("content-type", "application/x-protobuf")
                .body(msg.encode_to_vec())
                .send()
                .await
                .expect("post");
            assert_eq!(response.status(), 200);
        }
    };
    send(report(1, PackageStatusEnum::Uninstalling, "")).await;
    let ui = Ui::open(&format!("http://{}/", server.rest_addr)).await;
    // Only the current Agent shows its details, the package chips among them.
    ui.wait_for(
        "the Agent's row",
        "!!document.querySelector('tr.agent a.name')",
    )
    .await;
    ui.click("tr.agent a.name").await;
    ui.wait_for(
        "the uninstalling chip",
        "[...document.querySelectorAll('span.pill')].some((s) => s.textContent.includes('⌫ uninstalling'))",
    )
    .await;
    let shown = chips(&ui).await;
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert_eq!(shown[0].0, "pkg: otelcol 1.2.3 ⌫ uninstalling");
    assert!(shown[0].2.contains("amber"), "{shown:?}");

    send(report(
        2,
        PackageStatusEnum::UninstallFailed,
        "the files are busy",
    ))
    .await;
    ui.finish().await;
    let ui = Ui::open(&format!("http://{}/", server.rest_addr)).await;
    ui.wait_for(
        "the Agent's row",
        "!!document.querySelector('tr.agent a.name')",
    )
    .await;
    ui.click("tr.agent a.name").await;
    ui.wait_for(
        "the failed uninstall chip",
        "[...document.querySelectorAll('span.pill')].some((s) => s.textContent.includes('⌫ uninstall failed'))",
    )
    .await;
    let shown = chips(&ui).await;
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert_eq!(shown[0].0, "pkg: otelcol 1.2.3 ⌫ uninstall failed");
    assert_eq!(shown[0].1, "UninstallFailed: the files are busy");
    assert!(shown[0].2.contains("red"), "{shown:?}");
    ui.finish().await;
}

/// The last command's chip of the page, as its text, title and classes.
const COMMAND_CHIP: &str = "JSON.stringify([...document.querySelectorAll('span.pill.last-command')]
   .map((s) => [s.textContent, s.title, s.className]))";

/// The last command's chip of the one Agent, once its details are open.
async fn command_chip(ui: &Ui) -> Vec<(String, String, String)> {
    ui.wait_for(
        "the Agent's row",
        "!!document.querySelector('tr.agent a.name')",
    )
    .await;
    ui.click("tr.agent a.name").await;
    ui.wait_for(
        "the command chip",
        "!!document.querySelector('span.pill.last-command')",
    )
    .await;
    serde_json::from_str(&ui.eval::<String>(COMMAND_CHIP).await).expect("json")
}

/// A restart, queued and then failed (opamp-spec v0.21.0): the Agents tab shows the last command
/// and where it stands on a chip, and its failure's title names the identifier and the reason.
/// Verifies: SRV-fleet-record-agents-hosts, DEV-tests-nextest-sensor-chromium
#[tokio::test]
async fn the_last_command_and_its_status_show_on_the_agents_tab() {
    use hivevm_opamp::proto::{
        AgentCapabilities, AgentToServer, CommandStatus, CommandStatuses, CommandType,
    };
    use prost::Message as _;

    let server = support::spawn().await;
    let uid = hivevm_opamp::uid::InstanceUid::default();
    let send = |status: Option<CommandStatus>, sequence: u64| {
        let addr = server.addr;
        let mut report: AgentToServer = support::full_report(&uid, "collector", sequence);
        report.capabilities |= AgentCapabilities::AcceptsRestartCommand as u64
            | AgentCapabilities::ReportsCommandStatus as u64;
        report.command_status = status;
        async move {
            let response = reqwest::Client::new()
                .post(format!("http://{addr}/v1/opamp"))
                .header("content-type", "application/x-protobuf")
                .body(report.encode_to_vec())
                .send()
                .await
                .expect("post");
            assert_eq!(response.status(), 200);
        }
    };
    send(None, 1).await;
    let response = reqwest::Client::new()
        .post(format!(
            "http://{}/api/v1/agents/{uid}/restart",
            server.rest_addr
        ))
        .send()
        .await
        .expect("restart");
    assert_eq!(response.status(), 202);
    let id = response.json::<serde_json::Value>().await.expect("json")["command_id"]
        .as_str()
        .expect("identifier")
        .to_string();

    let ui = Ui::open(&format!("http://{}/", server.rest_addr)).await;
    let queued = command_chip(&ui).await;
    assert_eq!(queued.len(), 1, "{queued:?}");
    assert_eq!(queued[0].0, "⟳ restart: queued");
    assert!(queued[0].2.contains("amber"), "{queued:?}");
    ui.finish().await;

    let wire = uuid::Uuid::parse_str(&id)
        .expect("uuid")
        .as_bytes()
        .to_vec();
    send(None, 2).await; // takes the restart
    send(
        Some(CommandStatus {
            command_id: wire,
            r#type: CommandType::Restart as i32,
            status: CommandStatuses::Failed as i32,
            error_message: "no process to restart".to_string(),
        }),
        3,
    )
    .await;
    let ui = Ui::open(&format!("http://{}/", server.rest_addr)).await;
    let failed = command_chip(&ui).await;
    assert_eq!(failed[0].0, "⟳ restart: failed");
    assert!(failed[0].2.contains("red"), "{failed:?}");
    assert!(
        failed[0].1.contains(&id) && failed[0].1.ends_with(": no process to restart"),
        "{failed:?}"
    );
    ui.finish().await;
}
