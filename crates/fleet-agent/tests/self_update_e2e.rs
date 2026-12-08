//! The Client updating itself, end to end (CLT-self-update-one-lifecycle, CLT-installed-service-capped-log, CLT-accounts-network-and-sysusers) — the one path in this
//! project whose failure takes a host out of the fleet's reach for good, and the only major
//! feature that had no test across the process boundary.
//!
//! Everything real except the service manager: the real Server armed with a package store, the
//! real Client binary running from a real CLT-accounts-network-and-sysusers install layout, installing a real artifact over
//! itself. The restart the Client asks for by exiting is performed *here* — that is precisely the
//! step no CI can delegate to systemd, launchd, or the SCM, and standing in for it is what makes
//! the rest observable.
//!
//! The contract under test is the fleet's, not the mechanism's: whatever number of restarts it
//! takes, the Server must end up being told the new version is `Installed`. Asserting the step
//! count instead would freeze an implementation detail that CLT-self-update-one-lifecycle deliberately leaves open.
//!
//! Runs on all three platforms, because the pointer is the part of CLT-accounts-network-and-sysusers that differs between
//! them — a symlink on Unix, a junction on Windows — and it is precisely what a self-update moves
//! while the Client is running through it. A test that only ever moved the symlink would leave the
//! platform whose mechanism is the unusual one entirely unasserted.

mod common;
mod self_updating;

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use fleet_server::fleet::{AgentView, AppState, PackageOffering};
use fleet_server::packages::PackageStore;
use self_updating::{
    failing_client, file_url, newer_client, next_client, ring_holding, ring_holding_signed,
    signing_key, this_host, version_of, NEWER_VERSION,
};

// What the Client exits with to ask its service manager for a restart, and its file name inside a
// version directory. Imported rather than restated (DEV-nine-crates-transport-apart §21): a copied constant is a
// correctness risk that no comment can remove.
use fleet_agent::service::layout::BINARY_FILENAME as CLIENT_BINARY;
use fleet_agent::update::EXIT_RESTART_FOR_UPDATE;

/// The version directory laid out before the update. Joined one component at a time, never as
/// `versions/<name>`: this test builds the Windows pointer with `mklink`, a `cmd` builtin that
/// reads an embedded `/` as the start of a switch.
const PREVIOUS_VERSION_DIR: &str = "supervisor-0.0.0-previous";

/// The tests of this file, one at a time. Two of them build a newer Client — a whole workspace,
/// minutes of every core — and the others wait on a running Client with a deadline; side by side
/// on a small runner the build starved them past it. A lock file rather than a mutex, so the tests
/// stay one at a time where a runner starts a process per test, as cargo-nextest does.
async fn one_at_a_time() -> std::fs::File {
    tokio::task::spawn_blocking(|| self_updating::held_lock("self-update-e2e.lock"))
        .await
        .expect("wait for the other tests of this file")
}

/// The deadline of this file's waits, twice the shared one: a Client that restarts into a newer
/// version comes up behind the build of [`one_at_a_time`]'s neighbours on a small runner.
const SLOW_DEADLINE: Duration = Duration::from_secs(60); // timed: a deadline, not a wait

async fn spawn_server(store: PackageStore) -> (std::net::SocketAddr, Arc<AppState>) {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = Arc::new(
        AppState::new(dir.path().join("fleet-configs"))
            .expect("configs")
            .with_packages(Some(
                PackageOffering::new(dir.path(), store).expect("deployments"),
            )),
    );
    // The configuration directory only has to outlive the Server, which outlives the test.
    std::mem::forget(dir);
    let app = fleet_server::agent_app(state.clone(), fleet_server::agent_cases::Admission::open());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        axum::serve(listener, app).await.expect("serve");
    });
    (addr, state)
}

/// The three spellings this has to survive: a Unix path, and a Windows one with and without the
/// extended-length prefix `std::fs::canonicalize` puts in front of it.
#[test]
fn a_local_path_becomes_a_file_url_git_accepts() {
    assert_eq!(file_url(Path::new("/workspace")), "file:///workspace");
    assert_eq!(
        file_url(Path::new(r"\\?\C:\a\opamp-fleet")),
        "file:///C:/a/opamp-fleet"
    );
    assert_eq!(
        file_url(Path::new(r"C:\a\opamp-fleet")),
        "file:///C:/a/opamp-fleet"
    );
}

/// Lays out `<root>/versions/<dir>/<client>` + `<root>/current` the way `service install` would,
/// and returns the path the "service" runs — through the pointer, which is how the service manager
/// is registered and therefore the only way this is worth starting.
///
/// The version directory is deliberately **not** named after the version this binary reports:
/// installing a package resolves its target directory from the offered version, and a Client
/// already running from that directory is told the version it was offered is the one it runs. A
/// host that installed by hand and one that arrived by package differ exactly here, and the
/// interesting case is the one where the two names differ.
fn install_layout(root: &Path, client: &Path) -> PathBuf {
    let version_dir = root.join("versions").join(PREVIOUS_VERSION_DIR);
    std::fs::create_dir_all(&version_dir).expect("create the version directory");
    let binary = version_dir.join(CLIENT_BINARY);
    std::fs::copy(client, &binary).expect("copy the client");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    point_current_at(root, &version_dir);
    root.join("current").join(CLIENT_BINARY)
}

/// Creates `<root>/current` pointing at `version_dir`, by the mechanism `service install` uses on
/// this platform (`layout::set_current`): a symbolic link on Unix, a directory junction on Windows.
///
/// Restated here rather than called, for the reason the exit code above is: `client` is a binary
/// crate. Restating it is also what makes the Windows run worth having — a junction is created by
/// `mklink /J` and needs no privilege, and if that stopped being true this test would say so.
fn point_current_at(root: &Path, version_dir: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(version_dir, root.join("current")).expect("point current");
    #[cfg(windows)]
    {
        let status = Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(root.join("current"))
            .arg(version_dir)
            .status()
            .expect("run mklink");
        assert!(status.success(), "mklink /J failed with {status}");
    }
}

/// A Client under a stand-in service manager: it is restarted whenever it exits, exactly as
/// systemd would, and every exit code it produced is kept for the assertions.
struct Supervised {
    program: PathBuf,
    config: PathBuf,
    child: Child,
    exits: Vec<i32>,
}

impl Supervised {
    fn start(program: &Path, config: &Path) -> Self {
        Supervised {
            program: program.to_path_buf(),
            config: config.to_path_buf(),
            child: Self::spawn(program, config),
            exits: Vec::new(),
        }
    }

    fn spawn(program: &Path, config: &Path) -> Child {
        // The Client logs to stdout; keeping it beside the configuration makes a failing run
        // readable instead of silent.
        let log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(config.with_extension("log"))
            .expect("open the client log");
        Command::new(program)
            .arg("--config")
            .arg(config)
            .stdout(Stdio::from(log))
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn the client")
    }

    /// Restarts the process if it has exited. Call it from the polling loop — this is the service
    /// manager's whole job in this test.
    fn tend(&mut self) {
        self.tend_then(|_| {});
    }

    /// [`tend`](Self::tend), with `before_restart` given the exits so far before the process is
    /// started again: a test changes the host between two runs there, as an outage would.
    fn tend_then(&mut self, before_restart: impl FnOnce(&[i32])) {
        if let Some(status) = self.child.try_wait().expect("wait on the client") {
            self.exits.push(status.code().unwrap_or(-1));
            assert!(
                self.exits.len() <= 8,
                "the Client keeps restarting without settling: exits {:?}",
                self.exits
            );
            before_restart(&self.exits);
            self.child = Self::spawn(&self.program, &self.config);
        }
    }
}

impl Drop for Supervised {
    fn drop(&mut self) {
        common::stop_client(&mut self.child);
    }
}

/// Finds an Agent by the operator's name for it — `service.instance.name` (CLT-agent-and-gateway-measures). The Client's
/// configured `name` is its *instance* name; its `service.name` is the constant type `supervisor`
/// (CLT-installed-service-capped-log), the same on every host in the fleet, which is what a Selector aiming the Client's own
/// package matches on.
fn view<'a>(agents: &'a [AgentView], name: &str) -> Option<&'a AgentView> {
    agents.iter().find(|a| a.service_instance_name == name)
}

/// Whether the self-update record in `state_dir`, `self-update.json`, holds a probation. A
/// record that does not parse holds none, as the Client reads it.
fn on_probation(state_dir: &Path) -> bool {
    std::fs::read(state_dir.join("self-update.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .is_some_and(|record| record.get("probation").is_some())
}

fn config_toml(addr: std::net::SocketAddr, state_dir: &Path) -> String {
    format!(
        concat!(
            "endpoint = \"ws://{addr}/v1/opamp\"\n",
            "name = \"self-updating-client\"\n",
            "state_dir = {state:?}\n",
            "heartbeat_interval_secs = 1\n\n",
            "[packages]\n",
            "verification_key = \"{key}\"\n",
        ),
        addr = addr,
        state = state_dir.to_string_lossy(),
        key = signing_key().1,
    )
}

/// The whole loop: the Server offers the Client a version of itself, the Client stages it beside
/// the running one, proves it with `self-check`, moves `current`, and asks to be restarted — and
/// whatever comes up afterwards owes the Server a terminal status, which must be `Installed`. The
/// new version says so only once it has committed.
/// Verifies: CLT-self-update-one-lifecycle, OPS-cargo-decides-product-version, G-10, G-11
#[tokio::test]
async fn the_client_installs_a_version_of_itself_and_reports_it_installed() {
    let _serial = one_at_a_time().await;
    let dir = tempfile::tempdir().expect("tempdir");
    let client = PathBuf::from(env!("CARGO_BIN_EXE_supervisor"));
    // The artifact is a Client built as a greater version — the only thing that will pass the
    // staged binary's own self-check, which requires it to *be* an OpAMP Fleet Client at the
    // offered version, and the only thing the fleet will offer a Client at all (SRV-deployments-and-pinned-rollouts).
    //
    // Offered the way an operator uploads a release: the number on the archive, without the commit
    // the build carries (OPS-cargo-decides-product-version). The staged binary reports the full string and must still be
    // recognised as this release — the failure that ADR exists for.
    let (newer, version) = newer_client();
    let artifact = std::fs::read(newer).expect("read the newer client binary");
    let store_dir = tempfile::tempdir().expect("store dir");
    let store = PackageStore::open(store_dir.path().to_path_buf()).expect("store");
    // The Client's own Agent reports the constant type `supervisor` (CLT-agent-and-gateway-measures, CLT-installed-service-capped-log), and a Set
    // reaches only Agents of its type — the type is part of its identity (PKG-signed-packages-and-delivery). Its name is
    // the same string, which is what the consent below is narrowed to.
    let set = fleet_server::packages::PackageId::new("supervisor", version).expect("package id");
    store.create(&set).expect("create package");
    store
        .put_entry(&set, &this_host(), artifact)
        .expect("put entry");

    let (addr, state) = spawn_server(store).await;
    let root = dir.path().join("install");
    let program = install_layout(&root, &client);
    let state_dir = dir.path().join("client-state");
    let config = dir.path().join("supervisor.toml");
    std::fs::write(
        &config,
        config_toml(addr, &state_dir) + &common::client_identity(dir.path()),
    )
    .expect("write config");

    let mut service = Supervised::start(&program, &config);

    // A saved Package reaches nobody (SRV-deployments-and-pinned-rollouts): the rollout act releases it, and it needs the
    // Client's Agent to be known and fitted — so it is retried until the first report arrived.
    common::wait_until_within(SLOW_DEADLINE, "the rollout act to reach the agent", || {
        service.tend();
        state
            .rollout_deployment(&ring_holding(&state, &set))
            .ok()
            .filter(|assigned| *assigned >= 1)
            .map(|_| ())
    })
    .await;

    // The contract: however many restarts it takes, the Server is told the new version is in.
    common::wait_until_within(
        SLOW_DEADLINE,
        "the self-update to be reported Installed",
        || {
            service.tend();
            let snapshot = state.snapshot();
            let agent = view(&snapshot, "self-updating-client")?;
            let package = agent.packages.iter().find(|p| p.name == "supervisor")?;
            (package.status == "Installed" && package.version == *version).then_some(())
        },
    )
    .await;

    // The configured `name` names this instance; the type is the constant `supervisor`, the same
    // for every Client in the fleet, so one Selector aims the Client's package at all of them
    // without naming a host (CLT-agent-and-gateway-measures, CLT-installed-service-capped-log).
    assert_eq!(
        view(&state.snapshot(), "self-updating-client")
            .expect("the client's own agent")
            .service_name,
        "supervisor"
    );

    assert!(
        service.exits.contains(&EXIT_RESTART_FOR_UPDATE),
        "the Client asked its service manager for the restart rather than restarting itself: \
         exits {:?}",
        service.exits
    );

    // `current` moved to a directory named after the offered version, and the previous one is
    // still there — a rollback needs somewhere to go back to.
    let current = std::fs::canonicalize(root.join("current")).expect("current resolves");
    assert_ne!(
        current,
        std::fs::canonicalize(root.join("versions").join(PREVIOUS_VERSION_DIR))
            .expect("the previous version"),
        "current still points at the version that was running before the update"
    );
    assert!(
        current.join(CLIENT_BINARY).is_file(),
        "the new version is staged"
    );
    assert!(
        root.join("versions")
            .join(PREVIOUS_VERSION_DIR)
            .join(CLIENT_BINARY)
            .is_file(),
        "the version it replaced is kept, so a rollback has a target"
    );
    // A regression check, not the test that decides the order: a version on probation reports
    // `Installing` until its commit, and the commit ends the probation before the report that
    // says `Installed` (CLT-self-update-one-lifecycle §31, §32). With no Supervisor
    // named, the first reply commits at once, so the old order would rarely show here.
    // `a_version_offered_again_on_probation_reports_installing_until_the_commit` decides it.
    assert!(
        !on_probation(&state_dir),
        "the new version was reported Installed before its commit"
    );
}

/// A new version that does not stay up is rolled back: the Client installs it and exits for the
/// restart, the new version leaves on every start on probation, and once it has used up its
/// attempts it points `current` back and exits for the restart again. The version that comes up
/// is the one that ran before, and it tells the Server the update failed.
/// Verifies: CLT-self-update-one-lifecycle
#[tokio::test]
async fn a_new_version_that_does_not_stay_up_is_rolled_back_and_reported_failed() {
    let _serial = one_at_a_time().await;
    let dir = tempfile::tempdir().expect("tempdir");
    let client = PathBuf::from(env!("CARGO_BIN_EXE_supervisor"));
    let (failing, version) = failing_client();
    let artifact = std::fs::read(failing).expect("read the failing client binary");
    let store_dir = tempfile::tempdir().expect("store dir");
    let store = PackageStore::open(store_dir.path().to_path_buf()).expect("store");
    let set = fleet_server::packages::PackageId::new("supervisor", version).expect("package id");
    store.create(&set).expect("create package");
    store
        .put_entry(&set, &this_host(), artifact)
        .expect("put entry");

    let (addr, state) = spawn_server(store).await;
    let root = dir.path().join("install");
    let program = install_layout(&root, &client);
    let previous = std::fs::canonicalize(root.join("current")).expect("current resolves");
    let state_dir = dir.path().join("client-state");
    let config = dir.path().join("supervisor.toml");
    std::fs::write(
        &config,
        config_toml(addr, &state_dir) + &common::client_identity(dir.path()),
    )
    .expect("write config");

    let mut service = Supervised::start(&program, &config);
    common::wait_until_within(SLOW_DEADLINE, "the rollout act to reach the agent", || {
        service.tend();
        state
            .rollout_deployment(&ring_holding(&state, &set))
            .ok()
            .filter(|assigned| *assigned >= 1)
            .map(|_| ())
    })
    .await;

    let error = common::wait_until_within(
        SLOW_DEADLINE,
        "the rolled-back update to be reported InstallFailed",
        || {
            service.tend();
            let snapshot = state.snapshot();
            let agent = view(&snapshot, "self-updating-client")?;
            let package = agent.packages.iter().find(|p| p.name == "supervisor")?;
            // `version` is what the host has, the version it was rolled back to.
            (package.status == "InstallFailed")
                .then(|| (package.error.clone(), package.version.clone()))
        },
    )
    .await;
    let (error, has) = error;
    assert!(
        error.contains("did not stay up") && error.contains(version.as_str()),
        "the failure says the offered version did not stay up: {error:?}"
    );
    assert!(
        fleet_core::version::same_release(&has, &version_of(&client)),
        "the host has the version that ran before the update: {has:?}"
    );
    assert!(
        service.exits.contains(&1) && service.exits.last() == Some(&EXIT_RESTART_FOR_UPDATE),
        "the new version left on its own, and the rollback asked for the restart: exits {:?}",
        service.exits
    );
    assert_eq!(
        std::fs::canonicalize(root.join("current")).expect("current resolves"),
        previous,
        "current points back at the version that ran before the update"
    );
    assert!(!on_probation(&state_dir), "no longer on probation");
    // The self-update record is in use: the write that ended the probation set the echo of the
    // offer, and no marker of 0.8.8's name is written.
    let record: serde_json::Value = serde_json::from_slice(
        &std::fs::read(state_dir.join("self-update.json")).expect("the self-update record"),
    )
    .expect("a record");
    assert!(
        record["echo"]["all_packages_hash_hex"]
            .as_str()
            .is_some_and(|hex| !hex.is_empty()),
        "the record holds the echo of the failed offer: {record}"
    );
    assert!(!state_dir.join("update-marker.json").exists());

    // The failure is acknowledged, so the Server offers the version no more: over several
    // heartbeats nothing is installed again, and the status stays what it was.
    let settled = service.exits.clone();
    let quiet = tokio::time::Instant::now() + Duration::from_secs(5); // timed: an offer that does not come has no event
    while tokio::time::Instant::now() < quiet {
        service.tend();
        tokio::time::sleep(Duration::from_millis(250)).await; // timed: the poll of the quiet window
    }
    assert_eq!(
        service.exits, settled,
        "the version rolled back to installed the failed one again"
    );
    assert!(!on_probation(&state_dir), "no update is in flight again");
    let snapshot = state.snapshot();
    let package = view(&snapshot, "self-updating-client")
        .and_then(|agent| agent.packages.iter().find(|p| p.name == "supervisor"))
        .expect("the Client's own package");
    assert_eq!(package.status, "InstallFailed", "{}", package.error);
}

/// The probation deadline of the test below: short, so the test does not wait half an hour, and
/// long enough that the new version starts well within it on a slow runner. A start past it would
/// roll back too, but by the start's path, not the run's.
const PROBATION_DEADLINE_SECS: u64 = 20;

/// A new version that never reaches the Server rolls back at its probation deadline. The Client
/// installs it and exits for the restart. The host then loses the Server: the stand-in service
/// manager points the configuration at an endpoint that drops every connection before it starts
/// the new version. No reply commits that version, so its run shuts down at the deadline, points
/// `current` back and exits for the restart. The Server is back for the version that comes up,
/// which reports the update failed and names the deadline.
/// Verifies: CLT-self-update-one-lifecycle
#[tokio::test]
async fn a_new_version_that_never_reaches_the_server_rolls_back_at_its_deadline() {
    let _serial = one_at_a_time().await;
    let dir = tempfile::tempdir().expect("tempdir");
    let client = PathBuf::from(env!("CARGO_BIN_EXE_supervisor"));
    let (newer, version) = newer_client();
    let artifact = std::fs::read(newer).expect("read the newer client binary");
    let store_dir = tempfile::tempdir().expect("store dir");
    let store = PackageStore::open(store_dir.path().to_path_buf()).expect("store");
    let set = fleet_server::packages::PackageId::new("supervisor", version).expect("package id");
    store.create(&set).expect("create package");
    store
        .put_entry(&set, &this_host(), artifact)
        .expect("put entry");

    let (addr, state) = spawn_server(store).await;
    // The endpoint the new version meets: it accepts each connection and drops it at once, so no
    // reply ever comes. Held for the whole test, so no other process can take its port.
    let refusing = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let unreachable = refusing.local_addr().expect("addr");
    tokio::spawn(async move {
        while let Ok((connection, _)) = refusing.accept().await {
            drop(connection);
        }
    });

    let root = dir.path().join("install");
    let program = install_layout(&root, &client);
    let previous = std::fs::canonicalize(root.join("current")).expect("current resolves");
    let state_dir = dir.path().join("client-state");
    let config = dir.path().join("supervisor.toml");
    let identity = common::client_identity(dir.path());
    let config_at = |endpoint: std::net::SocketAddr| {
        let text = config_toml(endpoint, &state_dir)
            + &format!("probation_deadline_secs = {PROBATION_DEADLINE_SECS}\n")
            + &identity;
        std::fs::write(&config, text).expect("write config");
    };
    config_at(addr);

    let mut service = Supervised::start(&program, &config);
    // The first exit for the restart is the install's: the new version starts without the
    // Server. The second is the rollback's: the version that ran before finds the Server again.
    let tend = |service: &mut Supervised| {
        service.tend_then(|exits| {
            let restarts = exits
                .iter()
                .filter(|&&code| code == EXIT_RESTART_FOR_UPDATE)
                .count();
            match restarts {
                1 => config_at(unreachable),
                2 => config_at(addr),
                _ => {}
            }
        });
    };
    common::wait_until_within(SLOW_DEADLINE, "the rollout act to reach the agent", || {
        tend(&mut service);
        state
            .rollout_deployment(&ring_holding(&state, &set))
            .ok()
            .filter(|assigned| *assigned >= 1)
            .map(|_| ())
    })
    .await;

    let (error, has) = common::wait_until_within(
        SLOW_DEADLINE + Duration::from_secs(PROBATION_DEADLINE_SECS),
        "the update rolled back at its deadline to be reported InstallFailed",
        || {
            tend(&mut service);
            let snapshot = state.snapshot();
            let agent = view(&snapshot, "self-updating-client")?;
            let package = agent.packages.iter().find(|p| p.name == "supervisor")?;
            (package.status == "InstallFailed")
                .then(|| (package.error.clone(), package.version.clone()))
        },
    )
    .await;
    assert!(
        error.contains(&format!(
            "did not reach the Server within {PROBATION_DEADLINE_SECS} s"
        )) && error.contains(version.as_str()),
        "the failure says the offered version did not reach the Server in time: {error:?}"
    );
    assert!(
        fleet_core::version::same_release(&has, &version_of(&client)),
        "the host has the version that ran before the update: {has:?}"
    );
    assert_eq!(
        service.exits,
        [EXIT_RESTART_FOR_UPDATE, EXIT_RESTART_FOR_UPDATE],
        "the install and the rollback each asked for a restart, and nothing else ended a run"
    );
    // The run on probation ended at its deadline. A start past the deadline would roll back
    // without this line.
    let log = std::fs::read_to_string(config.with_extension("log")).expect("read the client log");
    assert!(
        log.contains("no reply committed this Client version within its probation deadline"),
        "the new version's run ended at its deadline, not a start past it:\n{log}"
    );
    assert_eq!(
        std::fs::canonicalize(root.join("current")).expect("current resolves"),
        previous,
        "current points back at the version that ran before the update"
    );
    assert!(!on_probation(&state_dir), "no longer on probation");
}

/// CLT-self-update-one-lifecycle: exiting for the self-update restart is a *graceful* shutdown — the Managed Processes
/// are stopped, not abandoned. Before the fix the restart path returned before that shutdown, so on
/// a service manager that does not reap the process group the Collector was orphaned and the next
/// Client spawned a duplicate. Here every managed process that ran before a restart is dead
/// afterwards. Linux-only: it reads `/proc/<pid>` to tell a process apart from its successor.
/// Verifies: CLT-self-update-one-lifecycle, OPS-cargo-decides-product-version
#[cfg(target_os = "linux")]
#[tokio::test]
async fn managed_processes_stop_cleanly_on_the_self_update_restart() {
    let _serial = one_at_a_time().await;
    let dir = tempfile::tempdir().expect("tempdir");
    let client = PathBuf::from(env!("CARGO_BIN_EXE_supervisor"));

    // Offer the Client a newer version of itself, exactly as the test above does.
    let (newer, version) = newer_client();
    let artifact = std::fs::read(newer).expect("read the newer client binary");
    let store_dir = tempfile::tempdir().expect("store dir");
    let store = PackageStore::open(store_dir.path().to_path_buf()).expect("store");
    let set = fleet_server::packages::PackageId::new("supervisor", version).expect("package id");
    store.create(&set).expect("create package");
    store
        .put_entry(&set, &this_host(), artifact)
        .expect("put entry");

    let (addr, state) = spawn_server(store).await;
    let root = dir.path().join("install");
    let program = install_layout(&root, &client);
    let state_dir = dir.path().join("client-state");
    let config = dir.path().join("supervisor.toml");

    // A supervised Managed Process that stays up and records its pid — rewritten with a fresh one
    // every time it is (re)started. Placed in the Supervisor's own `program/` directory and named
    // by a bare file name, the only shape a block may carry (CLT-plugins-act-through-the-core): a Managed Process is always
    // one this Client installed.
    let stub = {
        let program_dir = state_dir.join("supervisors/managed/program");
        std::fs::create_dir_all(&program_dir).expect("create the supervisor's program directory");
        let target = program_dir.join("stub-agent");
        std::fs::copy(env!("CARGO_BIN_EXE_stub_agent"), &target).expect("place the stub");
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755))
            .expect("make the stub executable");
        "stub-agent"
    };
    let pids = dir.path().join("managed.pids");
    std::fs::write(
        &config,
        format!(
            concat!(
                "endpoint = \"ws://{addr}/v1/opamp\"\n",
                "name = \"self-updating-client\"\n",
                "state_dir = {state:?}\n",
                "heartbeat_interval_secs = 1\n\n",
                "[packages]\n",
                "verification_key = \"{key}\"\n\n",
                "[[supervisor]]\n",
                "type = \"command\"\n",
                "name = \"managed\"\n",
                "command = {stub:?}\n",
                "args = [\"--log-pid\", {pids:?}]\n",
            ),
            addr = addr,
            state = state_dir.to_string_lossy(),
            key = signing_key().1,
            stub = stub,
            pids = pids.to_string_lossy(),
        ) + &common::client_identity(dir.path()),
    )
    .expect("write config");

    let mut service = Supervised::start(&program, &config);

    // A saved Set reaches nobody (SRV-deployments-and-pinned-rollouts): the rollout act releases it, and it needs the
    // Client's Agent to be known and fitted — so it is retried until the first report arrived.
    common::wait_until_within(SLOW_DEADLINE, "the rollout act to reach the agent", || {
        service.tend();
        state
            .rollout_deployment(&ring_holding(&state, &set))
            .ok()
            .filter(|assigned| *assigned >= 1)
            .map(|_| ())
    })
    .await;

    common::wait_until_within(
        SLOW_DEADLINE,
        "the self-update to be reported Installed",
        || {
            service.tend();
            let snapshot = state.snapshot();
            let agent = view(&snapshot, "self-updating-client")?;
            let package = agent.packages.iter().find(|p| p.name == "supervisor")?;
            (package.status == "Installed" && package.version == *version).then_some(())
        },
    )
    .await;

    // Every managed pid, in the order the runs began, each run appending its own: the last is the
    // one running once the update has settled, and all before it were superseded by a restart and
    // must have been stopped. The Client that came up after the restart starts its program on its
    // own time, which may follow its report.
    let seen = common::wait_until_within(
        SLOW_DEADLINE,
        "the update to restart the Client, and the managed process with it",
        || {
            service.tend();
            let text = std::fs::read_to_string(&pids).ok()?;
            let seen: Vec<u32> = text
                .lines()
                .filter_map(|line| line.strip_prefix("pid=")?.trim().parse().ok())
                .collect();
            (seen.len() >= 2).then_some(seen)
        },
    )
    .await;
    let alive = |pid: u32| Path::new(&format!("/proc/{pid}")).exists();
    for pid in &seen[..seen.len() - 1] {
        assert!(
            !alive(*pid),
            "a managed process from before a restart (pid {pid}) was orphaned, not stopped: {seen:?}"
        );
    }
}

/// A self-update that arrives while a Supervisor installs waits for that install: the Supervisor's
/// package is offered first and installs under a long apply grace, the Client's own is offered
/// while it does, and the Client restarts into its new version only after the Supervisor's
/// outcome. Both end `Installed` (CLT-self-update-one-lifecycle §7, §11).
///
/// The order is read from the Client's log, which one process writes in the order things happen:
/// the Server's view is a snapshot that a restart races.
/// Verifies: CLT-self-update-one-lifecycle
#[tokio::test]
async fn a_self_update_offered_with_a_supervisor_package_installs_after_it() {
    let _serial = one_at_a_time().await;
    let dir = tempfile::tempdir().expect("tempdir");
    let client = PathBuf::from(env!("CARGO_BIN_EXE_supervisor"));

    let (newer, version) = newer_client();
    let store_dir = tempfile::tempdir().expect("store dir");
    let store = PackageStore::open(store_dir.path().to_path_buf()).expect("store");
    let own = fleet_server::packages::PackageId::new("supervisor", version).expect("package id");
    store.create(&own).expect("create package");
    store
        .put_entry(
            &own,
            &this_host(),
            std::fs::read(newer).expect("the newer client"),
        )
        .expect("put entry");
    // The Supervisor's package is the stub itself, which stays up once swapped in.
    let managed =
        fleet_server::packages::PackageId::new("managed-agent", "2.0.0").expect("package id");
    store.create(&managed).expect("create package");
    store
        .put_entry(
            &managed,
            &this_host(),
            std::fs::read(env!("CARGO_BIN_EXE_stub_agent")).expect("the stub"),
        )
        .expect("put entry");

    let (addr, state) = spawn_server(store).await;
    let root = dir.path().join("install");
    let program = install_layout(&root, &client);
    let state_dir = dir.path().join("client-state");
    let program_dir = state_dir.join("supervisors/myagent/program");
    std::fs::create_dir_all(&program_dir).expect("the supervisor's program directory");
    let stub = program_dir.join("managed-agent");
    std::fs::copy(env!("CARGO_BIN_EXE_stub_agent"), &stub).expect("place the stub");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    let config = dir.path().join("supervisor.toml");
    std::fs::write(
        &config,
        format!(
            concat!(
                "endpoint = \"ws://{addr}/v1/opamp\"\n",
                "name = \"self-updating-client\"\n",
                "state_dir = {state:?}\n",
                "heartbeat_interval_secs = 1\n\n",
                "[packages]\n",
                "verification_key = \"{key}\"\n\n",
                "[[supervisor]]\n",
                "type = \"command\"\n",
                "name = \"myagent\"\n",
                // timed: the window in which the Client's own rollout, download and verification
                // must end while this install runs; locally they take about a second, a Windows
                // runner took more than 20 s on 2026-12-05 and 2026-12-06, and a runner starved
                // past this fails loudly on the missing wait, never passes falsely.
                "apply_grace_secs = 60\n",
                "command = \"managed-agent\"\n",
            ),
            addr = addr,
            state = state_dir.to_string_lossy(),
            key = signing_key().1,
        ) + &common::client_identity(dir.path()),
    )
    .expect("write config");

    let mut service = Supervised::start(&program, &config);

    // The Supervisor's package first, until its install is under way.
    common::wait_until_within(SLOW_DEADLINE, "the supervisor's rollout", || {
        service.tend();
        state
            .rollout_deployment(&ring_holding(&state, &managed))
            .ok()
            .filter(|assigned| *assigned >= 1)
            .map(|_| ())
    })
    .await;
    let package_status = |agent: &str, package: &str| {
        let snapshot = state.snapshot();
        let view = snapshot.iter().find(|a| a.service_instance_name == agent)?;
        view.packages
            .iter()
            .find(|p| p.name == package)
            .map(|p| (p.status.clone(), p.version.clone()))
    };
    common::wait_until_within(SLOW_DEADLINE, "the supervisor's install to start", || {
        service.tend();
        package_status("myagent", "managed-agent")
            .filter(|(status, _)| status == "Installing")
            .map(|_| ())
    })
    .await;

    // Then the Client's own, from a ring of its own, while the Supervisor still installs.
    let deployments = state.deployment_store().expect("deployments are armed");
    deployments
        .put(
            "clients",
            std::collections::BTreeMap::from([(
                "service.name".to_string(),
                "supervisor".to_string(),
            )]),
        )
        .expect("ring");
    deployments
        .put_package("clients", &own, true)
        .expect("package into the ring");
    let (sha256, _) = state
        .packages()
        .expect("packages are armed")
        .artifact(&own, &this_host())
        .expect("the artifact is stored");
    let signature = signing_key()
        .0
        .sign(&fleet_core::package::statement(
            "supervisor",
            version,
            &sha256,
        ))
        .as_ref()
        .to_vec();
    state
        .packages()
        .expect("packages are armed")
        .put_signature(&own, &this_host(), signature)
        .expect("signature");
    common::wait_until_within(SLOW_DEADLINE, "the client's rollout", || {
        service.tend();
        state
            .rollout_deployment("clients")
            .ok()
            .filter(|assigned| *assigned >= 1)
            .map(|_| ())
    })
    .await;

    common::wait_until_within(
        // timed: a deadline, not a wait; the rest of the 60 s grace above runs inside it.
        SLOW_DEADLINE * 2,
        "both packages to be reported Installed",
        || {
            service.tend();
            let own = package_status("self-updating-client", "supervisor")?;
            let theirs = package_status("myagent", "managed-agent")?;
            (own == ("Installed".to_string(), version.clone())
                && theirs == ("Installed".to_string(), "2.0.0".to_string()))
                .then_some(())
        },
    )
    .await;
    assert!(
        service.exits.contains(&EXIT_RESTART_FOR_UPDATE),
        "the Client restarted into its new version: exits {:?}",
        service.exits
    );

    let log = std::fs::read_to_string(config.with_extension("log")).expect("the client log");
    let line = |needle: &dyn Fn(&str) -> bool| log.lines().position(needle);
    let waited = line(&|l| l.contains("a self-update waits for a Supervisor's install"))
        .expect("the self-update waited for the Supervisor's install");
    let theirs = line(&|l| l.contains("package installed") && l.contains("2.0.0"))
        .expect("the Supervisor's install ended");
    let staged =
        line(&|l| l.contains("staged a new Client version")).expect("the self-update was staged");
    assert!(
        waited < theirs && theirs < staged,
        "waited at line {waited}, the Supervisor installed at {theirs}, the self-update staged at \
         {staged}"
    );
}

/// A version offered while the running one is on probation installs only after that one commits.
/// The Server offers a first version, and the Client restarts into it. The stand-in service
/// manager takes the Supervisor's program away before that restart, so the Supervisor the marker
/// names stays down, and the first version stays on probation after the Server's reply. The Server
/// then offers a second version, which waits. The program comes back with a restart the Server
/// commands. The first version commits, and only then does the second install
/// (CLT-self-update-one-lifecycle §10, §12).
///
/// The order is read from the Client's log, which one process writes at a time, in the order things
/// happen.
/// Verifies: CLT-self-update-one-lifecycle
#[tokio::test]
async fn a_version_offered_on_probation_installs_after_the_commit() {
    let _serial = one_at_a_time().await;
    let dir = tempfile::tempdir().expect("tempdir");
    let client = PathBuf::from(env!("CARGO_BIN_EXE_supervisor"));

    let (first_binary, first) = newer_client();
    let (second_binary, second) = next_client();
    let store_dir = tempfile::tempdir().expect("store dir");
    let store = PackageStore::open(store_dir.path().to_path_buf()).expect("store");
    let package = |binary: &Path, version: &str| {
        let id = fleet_server::packages::PackageId::new("supervisor", version).expect("package id");
        store.create(&id).expect("create package");
        store
            .put_entry(
                &id,
                &this_host(),
                std::fs::read(binary).expect("the built client"),
            )
            .expect("put entry");
        id
    };
    let first_id = package(first_binary, first);
    let second_id = package(second_binary, second);

    let (addr, state) = spawn_server(store).await;
    let root = dir.path().join("install");
    let program = install_layout(&root, &client);
    let state_dir = dir.path().join("client-state");
    let program_dir = state_dir.join("supervisors/myagent/program");
    std::fs::create_dir_all(&program_dir).expect("the supervisor's program directory");
    let stub = program_dir.join("managed-agent");
    let away = dir.path().join("managed-agent.away");
    std::fs::copy(env!("CARGO_BIN_EXE_stub_agent"), &stub).expect("place the stub");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    let config = dir.path().join("supervisor.toml");
    std::fs::write(
        &config,
        format!(
            concat!(
                "endpoint = \"ws://{addr}/v1/opamp\"\n",
                "name = \"self-updating-client\"\n",
                "state_dir = {state:?}\n",
                "heartbeat_interval_secs = 1\n\n",
                "[packages]\n",
                "verification_key = \"{key}\"\n\n",
                "[[supervisor]]\n",
                "type = \"command\"\n",
                "name = \"myagent\"\n",
                "command = \"managed-agent\"\n",
            ),
            addr = addr,
            state = state_dir.to_string_lossy(),
            key = signing_key().1,
        ) + &common::client_identity(dir.path()),
    )
    .expect("write config");
    let snapshot_of = |name: &str| {
        let snapshot = state.snapshot();
        view(&snapshot, name).map(|agent| {
            (
                agent.instance_uid.clone(),
                agent.healthy,
                agent
                    .packages
                    .iter()
                    .find(|p| p.name == "supervisor")
                    .map(|p| (p.status.clone(), p.version.clone())),
            )
        })
    };

    let mut service = Supervised::start(&program, &config);
    // The marker names the Supervisors healthy at the switch, so the first offer waits for it.
    common::wait_until_within(SLOW_DEADLINE, "the supervisor to run", || {
        service.tend();
        snapshot_of("myagent")
            .filter(|(_, healthy, _)| *healthy)
            .map(|_| ())
    })
    .await;
    common::wait_until_within(SLOW_DEADLINE, "the first version's rollout", || {
        service.tend();
        state
            .rollout_deployment(&ring_holding(&state, &first_id))
            .ok()
            .filter(|assigned| *assigned >= 1)
            .map(|_| ())
    })
    .await;

    // The program goes before the first version starts, so its Supervisor cannot start it.
    let log_path = config.with_extension("log");
    let log_has =
        |needle: &str| std::fs::read_to_string(&log_path).is_ok_and(|log| log.contains(needle));
    common::wait_until_within(SLOW_DEADLINE, "the restart into the first version", || {
        let mut restarted = false;
        service.tend_then(|exits| {
            if exits.last() == Some(&EXIT_RESTART_FOR_UPDATE) {
                std::fs::rename(&stub, &away).expect("take the program away");
                restarted = true;
            }
        });
        restarted.then_some(())
    })
    .await;
    common::wait_until_within(SLOW_DEADLINE, "the first version on probation", || {
        service.tend();
        log_has("running a freshly installed Client version on probation").then_some(())
    })
    .await;

    // The second version, while the first is on probation.
    common::wait_until_within(SLOW_DEADLINE, "the second version's rollout", || {
        service.tend();
        state
            .rollout_deployment(&ring_holding(&state, &second_id))
            .ok()
            .filter(|assigned| *assigned >= 1)
            .map(|_| ())
    })
    .await;
    common::wait_until_within(SLOW_DEADLINE, "the second version to wait", || {
        service.tend();
        log_has("a self-update waits for the probation of this version").then_some(())
    })
    .await;
    assert!(
        !log_has("the new Client version committed itself"),
        "the first version must not commit while its Supervisor is down"
    );

    // The program comes back, and a restart the Server commands starts it.
    std::fs::rename(&away, &stub).expect("bring the program back");
    let (uid, _, _) = snapshot_of("myagent").expect("the supervisor's agent");
    let uid = opamp::uid::InstanceUid::parse(&uid).expect("a uid");
    assert!(
        state.request_restart(&uid).is_ok(),
        "the Server queues a restart of the supervisor"
    );

    common::wait_until_within(
        SLOW_DEADLINE,
        "the second version to be reported Installed",
        || {
            service.tend();
            snapshot_of("self-updating-client")
                .and_then(|(_, _, package)| package)
                .filter(|package| *package == ("Installed".to_string(), second.clone()))
                .map(|_| ())
        },
    )
    .await;

    let log = std::fs::read_to_string(&log_path).expect("the client log");
    let line = |needle: &dyn Fn(&str) -> bool| log.lines().position(needle);
    let waited = line(&|l| l.contains("a self-update waits for the probation of this version"))
        .expect("the second version waited for the probation");
    let committed = line(&|l| l.contains("the new Client version committed itself"))
        .expect("the first version committed");
    let staged =
        line(&|l| l.contains("staged a new Client version") && l.contains(second.as_str()))
            .expect("the second version was staged");
    assert!(
        waited < committed && committed < staged,
        "waited at line {waited}, the first version committed at {committed}, the second \
         staged at {staged}"
    );
    assert!(
        service
            .exits
            .iter()
            .filter(|code| **code == EXIT_RESTART_FOR_UPDATE)
            .count()
            >= 2,
        "the Client restarted into each version: exits {:?}",
        service.exits
    );
}

/// A version on probation that the Server offers again reports `Installing`, with its deadline,
/// until it commits, and `Installed` only after. The Server offers a version, and the Client
/// restarts into it. The stand-in service manager takes the Supervisor's program away before that
/// restart, so the Supervisor the marker names stays down. The Server offers the version again,
/// and the Client's log says it answered that offer on probation. The program comes back with a
/// restart the Server commands, and the version commits
/// (CLT-self-update-one-lifecycle §31, §32). The Server's view shows no echo, so the
/// Engine's tests decide that nothing is echoed until the commit.
/// Verifies: CLT-self-update-one-lifecycle
#[tokio::test]
async fn a_version_offered_again_on_probation_reports_installing_until_the_commit() {
    let _serial = one_at_a_time().await;
    let dir = tempfile::tempdir().expect("tempdir");
    let client = PathBuf::from(env!("CARGO_BIN_EXE_supervisor"));

    let (binary, version) = newer_client();
    let store_dir = tempfile::tempdir().expect("store dir");
    let store = PackageStore::open(store_dir.path().to_path_buf()).expect("store");
    let id = fleet_server::packages::PackageId::new("supervisor", version).expect("package id");
    store.create(&id).expect("create package");
    store
        .put_entry(
            &id,
            &this_host(),
            std::fs::read(binary).expect("the built client"),
        )
        .expect("put entry");

    let (addr, state) = spawn_server(store).await;
    let root = dir.path().join("install");
    let program = install_layout(&root, &client);
    let state_dir = dir.path().join("client-state");
    let program_dir = state_dir.join("supervisors/myagent/program");
    std::fs::create_dir_all(&program_dir).expect("the supervisor's program directory");
    let stub = program_dir.join("managed-agent");
    let away = dir.path().join("managed-agent.away");
    std::fs::copy(env!("CARGO_BIN_EXE_stub_agent"), &stub).expect("place the stub");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    let config = dir.path().join("supervisor.toml");
    std::fs::write(
        &config,
        config_toml(addr, &state_dir)
            + concat!(
                "\n[[supervisor]]\n",
                "type = \"command\"\n",
                "name = \"myagent\"\n",
                "command = \"managed-agent\"\n",
            )
            + &common::client_identity(dir.path()),
    )
    .expect("write config");
    // The status, the version and the text of the Client's own package, as the Server records it.
    let own_package = || {
        let snapshot = state.snapshot();
        view(&snapshot, "self-updating-client").and_then(|agent| {
            agent
                .packages
                .iter()
                .find(|p| p.name == "supervisor")
                .map(|p| (p.status.clone(), p.version.clone(), p.error.clone()))
        })
    };

    let mut service = Supervised::start(&program, &config);
    common::wait_until_within(SLOW_DEADLINE, "the supervisor to run", || {
        service.tend();
        view(&state.snapshot(), "myagent")
            .filter(|agent| agent.healthy)
            .map(|_| ())
    })
    .await;
    common::wait_until_within(SLOW_DEADLINE, "the rollout", || {
        service.tend();
        state
            .rollout_deployment(&ring_holding(&state, &id))
            .ok()
            .filter(|assigned| *assigned >= 1)
            .map(|_| ())
    })
    .await;

    // The program goes before the new version starts, so its Supervisor cannot start it.
    let log_path = config.with_extension("log");
    let log_has =
        |needle: &str| std::fs::read_to_string(&log_path).is_ok_and(|log| log.contains(needle));
    common::wait_until_within(SLOW_DEADLINE, "the restart into the new version", || {
        let mut restarted = false;
        service.tend_then(|exits| {
            if exits.last() == Some(&EXIT_RESTART_FOR_UPDATE) {
                std::fs::rename(&stub, &away).expect("take the program away");
                restarted = true;
            }
        });
        restarted.then_some(())
    })
    .await;

    // The Server offers the version again, and the Client answers it on probation.
    common::wait_until_within(
        SLOW_DEADLINE,
        "the offer of the version on probation",
        || {
            service.tend();
            log_has("offered the version on probation").then_some(())
        },
    )
    .await;
    // The Server records the new version `Installing`, with its deadline.
    let (status, text) =
        common::wait_until_within(SLOW_DEADLINE, "the version on probation to report", || {
            service.tend();
            own_package()
                .filter(|(_, reported, _)| reported == version)
                .map(|(status, _, text)| (status, text))
        })
        .await;
    assert_eq!(status, "Installing", "{text}");
    assert!(text.starts_with("on probation until "), "{text}");
    assert!(text.ends_with('Z'), "the deadline is stated in UTC: {text}");
    assert!(on_probation(&state_dir), "the version has not committed");
    assert!(
        !log_has("the new Client version committed itself"),
        "the version must not commit while its Supervisor is down"
    );

    // The program comes back, and a restart the Server commands starts it.
    std::fs::rename(&away, &stub).expect("bring the program back");
    let uid = view(&state.snapshot(), "myagent")
        .expect("the supervisor's agent")
        .instance_uid
        .clone();
    let uid = opamp::uid::InstanceUid::parse(&uid).expect("a uid");
    assert!(
        state.request_restart(&uid).is_ok(),
        "the Server queues a restart of the supervisor"
    );
    common::wait_until_within(
        SLOW_DEADLINE,
        "the version to be reported Installed",
        || {
            service.tend();
            own_package()
                .filter(|(status, reported, _)| status == "Installed" && reported == version)
                .map(|_| ())
        },
    )
    .await;
    // `Installed` comes only with the commit.
    assert!(!on_probation(&state_dir), "Installed before the commit");
    assert!(log_has("the new Client version committed itself"));
}

/// The hazard this guards against: a Server holding the 0.4.0 package offering it to Clients
/// already running 0.4.0, and to one running 0.4.1-dev — a downgrade of the host that manages the
/// host.
///
/// SRV-deployments-and-pinned-rollouts holds a Set against what the Agent reports installed, and a Client that arrived by
/// `.deb`, `.rpm`, MSI or by hand has installed no *package*, so it reports the version it runs —
/// which is what this asserts across the process boundary, together with what the Server then does
/// with it: an equal Set and an older one reach nobody, a greater one reaches this Client.
/// Verifies: CLT-self-update-one-lifecycle
#[tokio::test]
async fn a_set_at_the_running_version_reaches_nobody() {
    let _serial = one_at_a_time().await;
    let dir = tempfile::tempdir().expect("tempdir");
    let client = PathBuf::from(env!("CARGO_BIN_EXE_supervisor"));
    let full = version_of(&client);
    let running = fleet_core::version::identity(&full)
        .unwrap_or_else(|| panic!("{full:?} is not a version"))
        .to_string();

    // Three Sets differing only in their version. What is *in* them never matters here: no offer
    // is expected to reach the Client at all, and the one that may is asserted at the rollout act
    // rather than on the host.
    let store_dir = tempfile::tempdir().expect("store dir");
    let store = PackageStore::open(store_dir.path().to_path_buf()).expect("store");
    let set_of = |version: &str| {
        let id = fleet_server::packages::PackageId::new("supervisor", version).expect("package id");
        store.create(&id).expect("create package");
        store
            .put_entry(&id, &this_host(), b"not a client".to_vec())
            .expect("put entry");
        id
    };
    let same = set_of(&running);
    let older = set_of("0.0.1");
    let newer = set_of("9.9.9");

    let (addr, state) = spawn_server(store).await;
    let root = dir.path().join("install");
    let program = install_layout(&root, &client);
    let state_dir = dir.path().join("client-state");
    let config = dir.path().join("supervisor.toml");
    std::fs::write(
        &config,
        config_toml(addr, &state_dir) + &common::client_identity(dir.path()),
    )
    .expect("write config");

    // A Client installed the way a package manager installs one: a layout, a binary, and no record
    // of any package ever having been installed over it.
    assert!(
        !state_dir.join("installed-package.json").exists(),
        "this Client must start without an install record for the test to mean anything"
    );
    let mut service = Supervised::start(&program, &config);

    let (reported_version, reported_status) =
        common::wait_until_within(SLOW_DEADLINE, "the Client to report what it runs", || {
            service.tend();
            let snapshot = state.snapshot();
            let agent = view(&snapshot, "self-updating-client")?;
            let package = agent.packages.iter().find(|p| p.name == "supervisor")?;
            (!package.version.is_empty()).then(|| (package.version.clone(), package.status.clone()))
        })
        .await;
    assert_eq!(
        reported_version, running,
        "a Client states the version it runs, whatever put it there"
    );
    assert_eq!(reported_status, "Installed");

    assert_eq!(
        state
            .rollout_deployment(&ring_holding(&state, &same))
            .expect("the act runs"),
        0,
        "a Set at the version this Client already runs must reach nobody (SRV-deployments-and-pinned-rollouts)"
    );
    assert_eq!(
        state
            .rollout_deployment(&ring_holding(&state, &older))
            .expect("the act runs"),
        0,
        "and an older one must never be installed over a newer Client"
    );
    // The control: what the gate refuses is the version, not this Client — a greater Set still
    // reaches it, which is the whole point of being able to update a fleet at all.
    assert_eq!(
        state
            .rollout_deployment(&ring_holding(&state, &newer))
            .expect("the act runs"),
        1,
        "a greater Set still reaches this Client"
    );

    assert!(
        service.exits.is_empty(),
        "nothing was installed and nothing restarted: exits {:?}",
        service.exits
    );
}

/// A self-update whose signature does not verify against `[packages] verification_key` fails with
/// `InstallFailed` naming the signature, nothing is staged, and the Client keeps running the
/// version it runs. The Server never offers an unsigned Package (PKG-signed-packages-and-delivery), so a signature over
/// other bytes is the case that reaches the Client.
/// Verifies: CLT-self-update-one-lifecycle
#[tokio::test]
async fn a_self_update_whose_signature_does_not_verify_is_refused_and_the_client_keeps_running() {
    let _serial = one_at_a_time().await;
    let dir = tempfile::tempdir().expect("tempdir");
    let client = PathBuf::from(env!("CARGO_BIN_EXE_supervisor"));

    let artifact = std::fs::read(&client).expect("read the client binary");
    let store_dir = tempfile::tempdir().expect("store dir");
    let store = PackageStore::open(store_dir.path().to_path_buf()).expect("store");
    let set =
        fleet_server::packages::PackageId::new("supervisor", NEWER_VERSION).expect("package id");
    store.create(&set).expect("create package");
    store
        .put_entry(&set, &this_host(), artifact)
        .expect("put entry");

    let (addr, state) = spawn_server(store).await;
    let root = dir.path().join("install");
    let program = install_layout(&root, &client);
    let previous = std::fs::canonicalize(root.join("current")).expect("current resolves");
    let state_dir = dir.path().join("client-state");
    let config = dir.path().join("supervisor.toml");
    std::fs::write(
        &config,
        config_toml(addr, &state_dir) + &common::client_identity(dir.path()),
    )
    .expect("write config");

    let mut service = Supervised::start(&program, &config);

    // Signed with the operator's key, over bytes that are not the artifact.
    let signature = signing_key()
        .0
        .sign(&fleet_core::package::statement(
            &set.agent_type,
            &set.version,
            &<sha2::Sha256 as sha2::Digest>::digest(b"another artifact"),
        ))
        .as_ref()
        .to_vec();
    let ring = ring_holding_signed(&state, &set, Some((&this_host(), signature)));
    common::wait_until_within(SLOW_DEADLINE, "the rollout act to reach the agent", || {
        service.tend();
        state
            .rollout_deployment(&ring)
            .ok()
            .filter(|assigned| *assigned >= 1)
            .map(|_| ())
    })
    .await;

    let error = common::wait_until_within(
        SLOW_DEADLINE,
        "the self-update to be reported InstallFailed",
        || {
            service.tend();
            let snapshot = state.snapshot();
            let agent = view(&snapshot, "self-updating-client")?;
            let package = agent.packages.iter().find(|p| p.name == "supervisor")?;
            (package.status == "InstallFailed").then(|| package.error.clone())
        },
    )
    .await;
    assert!(
        error.contains("signature"),
        "the failure names the signature: {error:?}"
    );
    assert!(
        service.exits.is_empty(),
        "a refused package is not a reason to restart: exits {:?}",
        service.exits
    );
    assert_eq!(
        std::fs::canonicalize(root.join("current")).expect("current resolves"),
        previous,
        "nothing was pointed anywhere else"
    );
    let staged: Vec<_> = std::fs::read_dir(root.join("versions"))
        .expect("versions")
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().contains(NEWER_VERSION))
        .collect();
    assert!(staged.is_empty(), "nothing was staged: {staged:?}");
}

/// A Client holding both keys checks its own update as it checks any package: offered a pair
/// whose ML-DSA-65 half does not verify, it fails the self-update with `InstallFailed` naming the
/// ML-DSA-65 signature, stages nothing and keeps running the version it runs
/// (PKG-signatures-hybrid-ml-dsa §8).
/// Verifies: PKG-signatures-hybrid-ml-dsa
#[cfg(feature = "post-quantum")]
#[tokio::test]
async fn a_self_update_to_a_client_with_both_keys_requires_both_signatures() {
    let _serial = one_at_a_time().await;
    let dir = tempfile::tempdir().expect("tempdir");
    let client = PathBuf::from(env!("CARGO_BIN_EXE_supervisor"));

    let artifact = std::fs::read(&client).expect("read the client binary");
    let content_hash = <sha2::Sha256 as sha2::Digest>::digest(&artifact);
    let store_dir = tempfile::tempdir().expect("store dir");
    let store = PackageStore::open(store_dir.path().to_path_buf()).expect("store");
    let set =
        fleet_server::packages::PackageId::new("supervisor", NEWER_VERSION).expect("package id");
    store.create(&set).expect("create package");
    store
        .put_entry(&set, &this_host(), artifact)
        .expect("put entry");

    let (addr, state) = spawn_server(store).await;
    let root = dir.path().join("install");
    let program = install_layout(&root, &client);
    let previous = std::fs::canonicalize(root.join("current")).expect("current resolves");
    let state_dir = dir.path().join("client-state");
    let config = dir.path().join("supervisor.toml");
    let mut seed = [0u8; 32];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut seed).expect("seed");
    let ml_dsa = ml_dsa::SigningKey::<ml_dsa::MlDsa65>::from_seed(&seed.into());
    std::fs::write(
        &config,
        config_toml(addr, &state_dir)
            + &format!(
                "verification_key_ml_dsa = \"{}\"\n",
                hex::encode(ml_dsa.expanded_key().verifying_key().encode())
            )
            + &common::client_identity(dir.path()),
    )
    .expect("write config");

    let mut service = Supervised::start(&program, &config);

    // The Ed25519 half is the operator's over this artifact; the ML-DSA-65 half is over other
    // bytes.
    let statement = fleet_core::package::statement(&set.agent_type, &set.version, &content_hash);
    let other = fleet_core::package::statement(
        &set.agent_type,
        &set.version,
        &<sha2::Sha256 as sha2::Digest>::digest(b"another artifact"),
    );
    let signature = signing_key().0.sign(&statement).as_ref().to_vec();
    let signature_ml_dsa = ml_dsa
        .expanded_key()
        .sign_randomized(&other, b"", &mut ml_dsa::common::getrandom::SysRng)
        .expect("sign")
        .encode()
        .to_vec();
    let ring = ring_holding_signed(&state, &set, None);
    state
        .packages()
        .expect("package delivery")
        .put_signatures(&set, &this_host(), signature, Some(signature_ml_dsa))
        .expect("the pair onto the entry");
    common::wait_until_within(SLOW_DEADLINE, "the rollout act to reach the agent", || {
        service.tend();
        state
            .rollout_deployment(&ring)
            .ok()
            .filter(|assigned| *assigned >= 1)
            .map(|_| ())
    })
    .await;

    let error = common::wait_until_within(
        SLOW_DEADLINE,
        "the self-update to be reported InstallFailed",
        || {
            service.tend();
            let snapshot = state.snapshot();
            let agent = view(&snapshot, "self-updating-client")?;
            let package = agent.packages.iter().find(|p| p.name == "supervisor")?;
            (package.status == "InstallFailed").then(|| package.error.clone())
        },
    )
    .await;
    assert!(
        error.contains("ML-DSA-65 signature is invalid"),
        "the failure names the ML-DSA-65 signature: {error:?}"
    );
    assert!(
        service.exits.is_empty(),
        "a refused package is not a reason to restart: exits {:?}",
        service.exits
    );
    assert_eq!(
        std::fs::canonicalize(root.join("current")).expect("current resolves"),
        previous,
        "nothing was pointed anywhere else"
    );
    let staged: Vec<_> = std::fs::read_dir(root.join("versions"))
        .expect("versions")
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().contains(NEWER_VERSION))
        .collect();
    assert!(staged.is_empty(), "nothing was staged: {staged:?}");
}
