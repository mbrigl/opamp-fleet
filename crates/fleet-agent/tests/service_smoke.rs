//! The Client under the machine's **real** service manager — systemd, launchd, or the SCM
//! (CLT-installed-service-and-layout, CLT-self-update-one-lifecycle).
//!
//! Every other test in this project stands in for the service manager: the self-update end-to-end
//! test restarts the Client itself, "exactly as systemd would". That is what makes the update loop
//! observable, and it is also the one thing it cannot assert — whether the manager *would*. On
//! Windows that gap is the whole contract: `service-manager`'s `sc.exe` backend silently discards a
//! restart policy, so the Client registers the recovery actions itself and reports
//! `ServiceSpecific(10)` on exit so the SCM reads a failure rather than a clean stop. Nothing has
//! ever proved that this brings a Client back.
//!
//! It also updates the installed service to a newer Client and rolls back a version that does not
//! stay up, the manager and not the test restarting it each time — what the self-update end-to-end
//! test stands in for.
//!
//! It also installs as a script enrols a host after the package
//! (SEC-enrolment-bootstrap-or-token §30): from `--fleet-files` with a `bootstrap.p12`, against a
//! Server in the test that the service it registers then reaches on the certificate the enrolment
//! was issued.
//!
//! **Ignored by default, and not part of any ordinary run.** It registers a system service, starts
//! it, and kills it — it needs root or an Administrator, and it changes the machine. The
//! `service-smoke` workflow runs it with `--ignored` on an ephemeral runner; locally, run it only
//! on a host you are willing to have a service installed on:
//!
//! ```console
//! sudo -E cargo test -p fleet-agent --test service_smoke -- --ignored --nocapture
//! ```
//!
//! What it does **not** cover: starting at boot (a runner never reboots), long-running behaviour,
//! and hosts with SELinux or AppArmor in the way. A human checks boot and an SELinux-enforcing
//! host by the list in README.md → "The service smoke test"; no list keeps the other two.

mod common;
mod enrolling;
mod self_updating;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use fleet_agent::service::manager::{service_name, NativeService, RESTART_DELAY_SECS};
use fleet_agent::service::{ServiceLevel, ServiceState};
use fleet_server::fleet::{AgentView, AppState};

/// The operator's name for this Agent — written as `name` in the `supervisor.toml` below and
/// reported as `service.instance.name` (CLT-client-measures), which is what the fleet view is
/// searched by. Deliberately not `service.name`: that carries the Agent *type*, which for this
/// Client is always `supervisor` (CLT-installed-service-and-layout).
///
/// There is no `--instance` to isolate this run under (CLT-installed-service-and-layout §10), and
/// the service it registers carries the product's name like any other install. This test therefore
/// takes over the host's one service for its duration, which is what `Registered` exists to undo.
const AGENT_NAME: &str = "service-smoke-client";

fn service() -> NativeService {
    NativeService::new(ServiceLevel::System)
}

/// Uninstalls whatever this test installed, however it ends — a leftover service would make the
/// next run fail for a reason that has nothing to do with the code under test.
struct Registered;

impl Drop for Registered {
    fn drop(&mut self) {
        let _ = service().stop();
        let _ = client(&["service", "uninstall"], &PathBuf::from("supervisor.toml"));
    }
}

/// Runs the real CLI, the way the manual tells an operator to. Driving the binary
/// rather than the library is the point here: `service install` also stages the versioned layout,
/// and an operator's mistake would be in that command line.
fn client(args: &[&str], config: &Path) -> Result<String, String> {
    let output = Command::new(env!("CARGO_BIN_EXE_supervisor"))
        .arg("--config")
        .arg(config)
        .args(args)
        .output()
        .map_err(|e| format!("cannot run the client: {e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    if output.status.success() {
        Ok(stdout)
    } else {
        Err(format!(
            "`client {}` failed with {}\n--- stdout ---\n{stdout}\n--- stderr ---\n{}",
            args.join(" "),
            output.status,
            String::from_utf8_lossy(&output.stderr)
        ))
    }
}

fn wait_for<T>(what: &str, timeout: Duration, probe: impl FnMut() -> Option<T>) -> T {
    wait_telling(what, timeout, probe, String::new)
}

/// [`wait_for`], and on a timeout what `tell` says of the host besides: the services' logs and
/// state, so that a run in CI shows why.
fn wait_telling<T>(
    what: &str,
    timeout: Duration,
    mut probe: impl FnMut() -> Option<T>,
    tell: impl FnOnce() -> String,
) -> T {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Some(value) = probe() {
            return value;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    panic!("timed out after {timeout:?} waiting for {what}{}", tell());
}

fn agent(state: &AppState) -> Option<AgentView> {
    state
        .snapshot()
        .into_iter()
        .find(|a| a.service_instance_name == AGENT_NAME)
}

/// The service's process id, asked of the platform's own manager. `None` when nothing is running
/// under that name — which is itself an answer the assertions below use.
fn service_pid() -> Option<u32> {
    // One name on every platform (CLT-service-accounts-sysusers-network §17), so this is what
    // systemd, launchd, and the SCM
    // are each asked about.
    let qualified = service_name();
    #[cfg(windows)]
    {
        // `sc queryex` prints `PID                : 1234`.
        let out = Command::new("sc")
            .args(["queryex", qualified])
            .output()
            .expect("run sc queryex");
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        parse_after(&text, "PID")
    }
    #[cfg(target_os = "linux")]
    {
        let out = Command::new("systemctl")
            .args(["show", "-p", "MainPID", &format!("{qualified}.service")])
            .output()
            .expect("run systemctl show");
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        parse_after(&text, "MainPID")
    }
    #[cfg(target_os = "macos")]
    {
        // `launchctl list <label>` prints a plist; `"PID" = 1234;` is there while it runs.
        let out = Command::new("launchctl")
            .args(["list", qualified])
            .output()
            .expect("run launchctl list");
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        parse_after(&text, "\"PID\"")
    }
}

/// The first non-zero number on the line naming `key`, whatever separator the platform's tool puts
/// between the two.
fn parse_after(text: &str, key: &str) -> Option<u32> {
    text.lines()
        .find(|line| line.trim_start().starts_with(key))?
        .split(|c: char| !c.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .find_map(|part| part.parse::<u32>().ok())
        .filter(|pid| *pid != 0)
}

fn kill(pid: u32) {
    #[cfg(windows)]
    let status = Command::new("taskkill")
        .args(["/F", "/PID", &pid.to_string()])
        .status();
    #[cfg(unix)]
    let status = Command::new("kill").args(["-9", &pid.to_string()]).status();
    assert!(
        status.expect("run the kill").success(),
        "could not kill the service's process {pid}"
    );
}

/// A Server the installed service can reach. Bound on the loopback interface, so it is reachable
/// from a service running under its own account — a different account, the same machine.
fn spawn_server() -> (
    std::net::SocketAddr,
    Arc<AppState>,
    std::thread::JoinHandle<()>,
) {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = AppState::new(dir.path().join("fleet-configs")).expect("configs");
    std::mem::forget(dir);
    serve(state)
}

/// [`spawn_server`], offering the Packages of `store` (PKG-signed-packages-and-delivery).
fn spawn_server_offering(
    store: fleet_server::domain::packages::PackageStore,
) -> (
    std::net::SocketAddr,
    Arc<AppState>,
    std::thread::JoinHandle<()>,
) {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = AppState::new(dir.path().join("fleet-configs"))
        .expect("configs")
        .with_packages(Some(
            fleet_server::fleet::PackageOffering::new(dir.path(), store).expect("deployments"),
        ));
    std::mem::forget(dir);
    serve(state)
}

/// Serves the Agent plane of `state` on the loopback interface, from a thread of its own.
fn serve(
    state: AppState,
) -> (
    std::net::SocketAddr,
    Arc<AppState>,
    std::thread::JoinHandle<()>,
) {
    let state = Arc::new(state);
    let (tx, rx) = std::sync::mpsc::channel();
    let served = state.clone();
    let handle = std::thread::spawn(move || {
        let runtime = tokio::runtime::Runtime::new().expect("runtime");
        runtime.block_on(async move {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind");
            tx.send(listener.local_addr().expect("addr")).expect("send");
            axum::serve(
                listener,
                fleet_server::agent_app(
                    served,
                    fleet_server::agent_plane::agent_cases::Admission::open(),
                ),
            )
            .await
            .expect("serve");
        });
    });
    let addr = rx.recv().expect("the server's address");
    (addr, state, handle)
}

/// Install → start → the Agent is in the fleet → kill it → the manager brings it back → stop →
/// it stays down → uninstall.
///
/// The kill is the assertion the stand-in service manager cannot make, and the reason this test
/// exists: `RestartPolicy::OnFailure` is what a self-update relies on to come back at all, and on
/// Windows it is a set of recovery actions this Client registers itself.
/// Verifies: CLT-self-update-one-lifecycle, CLT-installed-service-and-layout, G-11
/// Verifies: CLT-install-uninstall-scripts
#[test]
#[ignore = "installs a real system service; run with --ignored in the service-smoke job"]
fn the_installed_service_starts_comes_back_from_a_crash_and_stays_down_after_a_stop() {
    assert_eq!(
        service().state().expect("query the service"),
        ServiceState::NotInstalled,
        "a leftover {} service from an earlier run — remove it before running this",
        service_name()
    );

    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().join("install");
    let (addr, state, _server) = spawn_server();
    let config = dir.path().join("supervisor.toml");
    // The identity lies under the root, which the install hands to the service's account: on
    // Windows that is the virtual account, which reads nothing else of the runner's
    // (CLT-service-accounts-sysusers-network).
    std::fs::create_dir_all(&root).expect("the root");
    std::fs::write(
        &config,
        format!(
            "endpoint = \"ws://{addr}/v1/opamp\"\nname = \"{AGENT_NAME}\"\nheartbeat_interval_secs = 1\n{}",
            common::client_identity(&root)
        ),
    )
    .expect("write supervisor.toml");

    client(
        &["service", "install", "--root", &root.to_string_lossy()],
        &config,
    )
    .expect("install the service");
    let _registered = Registered;
    // A first registration on Windows runs as the service's own virtual account
    // (CLT-service-accounts-sysusers-network), and
    // the start below proves the Client works under it.
    #[cfg(windows)]
    assert!(
        logon_account_on_windows(service_name())
            .eq_ignore_ascii_case(&format!(r"NT SERVICE\{}", service_name())),
        "{}",
        logon_account_on_windows(service_name())
    );
    // The machine `Path` names the layout's `current` once (CLT-install-uninstall-scripts).
    #[cfg(windows)]
    assert_eq!(
        machine_path_entries(&root.join("current")),
        1,
        "{}",
        machine_path()
    );

    // launchd does not auto-start after an install (a known CLT-installed-service-and-layout gap),
    // so every platform is started explicitly — which is also what the manual tells an operator to
    // do.
    client(&["service", "start"], &config).expect("start the service");
    wait_for(
        "the service to report running",
        Duration::from_secs(60),
        || (service().state().ok()? == ServiceState::Running).then_some(()),
    );

    // The proof that the unit, plist or SCM entry starts a *working* Client: it reaches the Server
    // and appears in the fleet. A malformed program path or working directory dies here.
    wait_for(
        "the Agent to appear in the fleet",
        Duration::from_secs(60),
        || agent(&state).filter(|a| a.connected).map(|_| ()),
    );

    let first = wait_for(
        "the service's process id",
        Duration::from_secs(30),
        service_pid,
    );
    kill(first);
    wait_for(
        "the Agent to drop off the fleet",
        Duration::from_secs(30),
        || agent(&state).filter(|a| !a.connected).map(|_| ()),
    );

    // The restart policy, asserted against the platform that implements it. The delay is the
    // Client's own, so waiting a generous multiple of it is the difference between "not yet" and
    // "never".
    let second = wait_for(
        "the service manager to restart the killed service",
        Duration::from_secs(u64::from(RESTART_DELAY_SECS) * 12),
        || service_pid().filter(|pid| *pid != first),
    );
    assert_ne!(first, second, "a new process, not the one that was killed");
    wait_for(
        "the restarted Agent to reconnect",
        Duration::from_secs(60),
        || agent(&state).filter(|a| a.connected).map(|_| ()),
    );

    // An explicit stop is not a failure: the recovery actions must not fire.
    client(&["service", "stop"], &config).expect("stop the service");
    wait_for(
        "the service to report stopped",
        Duration::from_secs(60),
        || (service().state().ok()? == ServiceState::Stopped).then_some(()),
    );
    std::thread::sleep(Duration::from_secs(u64::from(RESTART_DELAY_SECS) * 3));
    assert_eq!(
        service().state().expect("query the service"),
        ServiceState::Stopped,
        "an explicitly stopped service must stay down (CLT-installed-service-and-layout)"
    );

    client(&["service", "uninstall"], &config).expect("uninstall the service");
    wait_for(
        "the service to be deregistered",
        Duration::from_secs(30),
        || (service().state().ok()? == ServiceState::NotInstalled).then_some(()),
    );
    #[cfg(windows)]
    assert_eq!(
        machine_path_entries(&root.join("current")),
        0,
        "{}",
        machine_path()
    );
}

/// The machine `Path` as the registry holds it, its variables expanded.
#[cfg(windows)]
fn machine_path() -> String {
    let out = Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            "[Environment]::GetEnvironmentVariable('Path', 'Machine')",
        ])
        .output()
        .expect("run powershell");
    assert!(out.status.success(), "{out:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// How many entries of the machine `Path` name `dir`, compared without regard to case.
#[cfg(windows)]
fn machine_path_entries(dir: &Path) -> usize {
    let dir = dir.display().to_string();
    machine_path()
        .split(';')
        .filter(|entry| entry.trim_end_matches('\\').eq_ignore_ascii_case(&dir))
        .count()
}

/// The package of the Client's own type the installed service is offered: its id, and the Client
/// built as `version` stored as its artifact for this host.
fn own_package(
    store: &fleet_server::domain::packages::PackageStore,
    (binary, version): &(PathBuf, String),
) -> fleet_server::domain::packages::PackageId {
    let id =
        fleet_server::domain::packages::PackageId::new("supervisor", version).expect("package id");
    store.create(&id).expect("create the package");
    store
        .put_entry(
            &id,
            &self_updating::this_host(),
            std::fs::read(binary).expect("read the built Client"),
        )
        .expect("store the artifact");
    id
}

/// Releases `id` to the installed service: into the ring, then the rollout act, retried until the
/// Agent is known and fitted (SRV-deployments-and-pinned-rollouts).
fn offer(state: &AppState, id: &fleet_server::domain::packages::PackageId) {
    wait_for(
        "the rollout act to reach the installed service",
        Duration::from_secs(60),
        || {
            state
                .rollout_deployment(&self_updating::ring_holding(state, id))
                .ok()
                .filter(|assigned| *assigned >= 1)
                .map(|_| ())
        },
    );
}

/// What the fleet view says of the Client's own package: its status, the version the host has,
/// and the error.
fn own_package_status(state: &AppState) -> Option<(String, String, String)> {
    let agent = agent(state)?;
    let package = agent.packages.iter().find(|p| p.name == "supervisor")?;
    Some((
        package.status.clone(),
        package.version.clone(),
        package.error.clone(),
    ))
}

/// The installed service updates itself under the real service manager, and rolls back a version
/// that does not stay up (CLT-self-update-one-lifecycle §23, §27).
///
/// The Server offers a signed package of a newer Client. The service installs it and exits with
/// code 10, and the service manager, not this test, starts the new version, which commits. Then
/// the Server offers a version that leaves on every start on probation: the service manager starts
/// it again until it has used up its attempts and points `current` back, and the version that
/// comes up again reports the update failed. Both versions are built from this commit's sources
/// (`self_updating`), before the service is installed.
/// Verifies: CLT-self-update-one-lifecycle, CLT-installed-service-and-layout, G-11
#[test]
#[ignore = "installs a real system service; run with --ignored in the service-smoke job"]
fn the_installed_service_updates_itself_in_place_and_rolls_back_a_version_that_does_not_stay_up() {
    assert_eq!(
        service().state().expect("query the service"),
        ServiceState::NotInstalled,
        "a leftover {} service from an earlier run — remove it before running this",
        service_name()
    );
    // Built first: minutes of compiling, which no wait below should have to absorb.
    let newer = self_updating::newer_client();
    let failing = self_updating::failing_client();

    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().join("install");
    let store_dir = tempfile::tempdir().expect("store dir");
    let store = fleet_server::domain::packages::PackageStore::open(store_dir.path().to_path_buf())
        .expect("store");
    let newer_id = own_package(&store, newer);
    let failing_id = own_package(&store, failing);
    let (addr, state, _server) = spawn_server_offering(store);
    let config = dir.path().join("supervisor.toml");
    std::fs::create_dir_all(&root).expect("the root");
    std::fs::write(
        &config,
        format!(
            "endpoint = \"ws://{addr}/v1/opamp\"\nname = \"{AGENT_NAME}\"\n\
             heartbeat_interval_secs = 1\n\n[packages]\nverification_key = \"{}\"\n{}",
            self_updating::signing_key().1,
            common::client_identity(&root)
        ),
    )
    .expect("write supervisor.toml");

    client(
        &["service", "install", "--root", &root.to_string_lossy()],
        &config,
    )
    .expect("install the service");
    let _registered = Registered;
    client(&["service", "start"], &config).expect("start the service");
    wait_telling(
        "the Agent to appear in the fleet",
        Duration::from_secs(60),
        || agent(&state).filter(|a| a.connected).map(|_| ()),
        || client_log(&root.join("state")),
    );
    let installed = std::fs::canonicalize(root.join("current")).expect("current resolves");
    let first = wait_for(
        "the service's process id",
        Duration::from_secs(30),
        service_pid,
    );

    // The update: the service manager restarts the Client after its exit with code 10.
    offer(&state, &newer_id);
    wait_telling(
        "the newer version to report itself installed",
        Duration::from_secs(u64::from(RESTART_DELAY_SECS) * 24),
        || {
            let (status, has, _) = own_package_status(&state)?;
            let agent = agent(&state)?;
            (status == "Installed"
                && has == newer.1
                && agent.connected
                && hivevm_release::version::same_release(&agent.service_version, &newer.1))
            .then_some(())
        },
        || {
            format!(
                "\n{:?}\n{}",
                own_package_status(&state),
                client_log(&root.join("state"))
            )
        },
    );
    let updated = std::fs::canonicalize(root.join("current")).expect("current resolves");
    assert_ne!(updated, installed, "current points at the newer version");
    let second = service_pid().expect("the service runs the newer version");
    assert_ne!(
        first, second,
        "the service manager started a new process for the newer version"
    );

    // The rollback: the failing version leaves on every start, the service manager starts it
    // again, and after its last attempt it points `current` back.
    offer(&state, &failing_id);
    let (_, has, error) = wait_telling(
        "the failed update to be reported after the rollback",
        Duration::from_secs(u64::from(RESTART_DELAY_SECS) * 48),
        || {
            let reported = own_package_status(&state)?;
            let back = agent(&state)?.connected && reported.0 == "InstallFailed";
            back.then_some(reported)
        },
        || {
            format!(
                "\n{:?}\n{}",
                own_package_status(&state),
                client_log(&root.join("state"))
            )
        },
    );
    assert!(
        error.contains("did not stay up") && error.contains(failing.1.as_str()),
        "the failure says the offered version did not stay up: {error:?}"
    );
    assert_eq!(
        has, newer.1,
        "the host has the version it was rolled back to"
    );
    assert_eq!(
        std::fs::canonicalize(root.join("current")).expect("current resolves"),
        updated,
        "current points back at the version that ran before the failed update"
    );
    assert_eq!(
        service().state().expect("query the service"),
        ServiceState::Running,
        "the rolled-back version runs as the service"
    );
    assert!(
        hivevm_release::version::same_release(
            &agent(&state).expect("the Agent").service_version,
            &newer.1
        ),
        "the Client reports the version it was rolled back to"
    );

    // The failure is acknowledged, so the Server offers the version no more: over several restart
    // delays the service keeps its process and the status stays what it was.
    let settled = service_pid().expect("the service runs");
    std::thread::sleep(Duration::from_secs(u64::from(RESTART_DELAY_SECS) * 3)); // timed: an offer that does not come has no event
    assert_eq!(
        service_pid(),
        Some(settled),
        "the version rolled back to installed the failed one again"
    );
    assert_eq!(
        own_package_status(&state).map(|(status, _, _)| status),
        Some("InstallFailed".to_string())
    );
}

/// A temporary system account for one test, removed however the test ends.
#[cfg(target_os = "linux")]
struct TemporaryAccount(&'static str);

#[cfg(target_os = "linux")]
impl TemporaryAccount {
    fn create(name: &'static str) -> Self {
        let status = Command::new("useradd")
            .args([
                "--system",
                "--user-group",
                "--no-create-home",
                "--shell",
                "/usr/sbin/nologin",
                name,
            ])
            .status()
            .expect("run useradd");
        assert!(status.success(), "cannot create the account {name}");
        Self(name)
    }
}

#[cfg(target_os = "linux")]
impl Drop for TemporaryAccount {
    fn drop(&mut self) {
        let _ = Command::new("userdel").arg(self.0).status();
        // `userdel` keeps the account's group while another account is a member of it, as the
        // Client's account is of the process account's: the next run's `useradd` would fail on it.
        let _ = Command::new("groupdel").arg(self.0).status();
    }
}

/// A temporary role account with a group of its own, made with the lines the refusal of a
/// missing process account shows on macOS: `dseditgroup` creates the group, and `sysadminctl
/// -roleAccount` the account, with that group as its primary one. Removed however the test ends.
#[cfg(target_os = "macos")]
struct TemporaryAccount(&'static str);

#[cfg(target_os = "macos")]
impl TemporaryAccount {
    fn create(name: &'static str) -> Self {
        // A role account's uid lies in a range `sysadminctl` names, which macOS releases have
        // moved: the first free id of each range is tried, and the account looked up after.
        for range in [450..500, 300..400] {
            let Some(id) = range.into_iter().find(|id| id_is_free(*id)) else {
                continue;
            };
            let id = id.to_string();
            let group = Command::new("dseditgroup")
                .args(["-o", "create", "-i", &id, name])
                .status()
                .expect("run dseditgroup");
            assert!(group.success(), "cannot create the group {name}");
            let account = Self(name);
            let _ = Command::new("sysadminctl")
                .args(["-addUser", name, "-UID", &id, "-GID", &id, "-roleAccount"])
                .status()
                .expect("run sysadminctl");
            // `sysadminctl`'s exit status is not taken on faith: the account is looked up.
            let found = fleet_agent::service::run_as::account_of(id.parse().expect("an id"))
                .expect("the password database");
            if found
                .as_ref()
                .is_some_and(|found| found.name == name && found.gid.to_string() == id)
            {
                return account;
            }
            drop(account);
        }
        panic!("sysadminctl created no role account {name} with a group of its own");
    }
}

/// Whether neither an account nor a group holds `id`.
#[cfg(target_os = "macos")]
fn id_is_free(id: u32) -> bool {
    // SAFETY: a lookup by id; the entry it may return is not read.
    let group = unsafe { libc::getgrgid(id) };
    group.is_null()
        && fleet_agent::service::run_as::account_of(id)
            .expect("the password database")
            .is_none()
}

#[cfg(target_os = "macos")]
impl Drop for TemporaryAccount {
    fn drop(&mut self) {
        let _ = Command::new("dscl")
            .args([".", "-delete", &format!("/Users/{}", self.0)])
            .status();
        let _ = Command::new("dseditgroup")
            .args(["-o", "delete", self.0])
            .status();
    }
}

/// The accounts the process account's smoke test creates: on macOS a role account's name begins
/// with `_`.
#[cfg(target_os = "linux")]
const SMOKE_ACCOUNTS: (&str, &str) = ("opamp-fleet-smoke", "opamp-fleet-smoke-agents");
#[cfg(target_os = "macos")]
const SMOKE_ACCOUNTS: (&str, &str) = ("_opamp-fleet-smoke", "_opamp-fleet-smoke-agents");

/// A temporary directory both accounts reach: under `/tmp` on Linux, and under `/private/tmp` on
/// macOS, where the default one lies in the invoking user's own `0700` directory and `/tmp` is a
/// link.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn shared_tempdir() -> tempfile::TempDir {
    #[cfg(target_os = "macos")]
    return tempfile::tempdir_in("/private/tmp").expect("tempdir");
    #[cfg(target_os = "linux")]
    tempfile::tempdir().expect("tempdir")
}

/// Install under an account, then re-install without `--run-as`, as every package upgrade does:
/// the service still runs as the account, and the unit the Client wrote leaves it the privileges
/// a Managed Process needs for `sudo` and setuid helpers — no `no_new_privs`, and `/` not mounted
/// `nosuid`. `systemd-analyze verify` accepts the unit.
/// Verifies: CLT-service-accounts-sysusers-network
#[cfg(target_os = "linux")]
#[test]
#[ignore = "installs a real system service; run with --ignored in the service-smoke job"]
fn a_reregistration_keeps_the_account_and_the_service_keeps_its_privileges() {
    use std::os::unix::fs::PermissionsExt as _;
    assert_eq!(
        service().state().expect("query the service"),
        ServiceState::NotInstalled,
        "a leftover {} service from an earlier run — remove it before running this",
        service_name()
    );
    let account = TemporaryAccount::create("opamp-fleet-smoke");

    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().join("install");
    let (addr, state, _server) = spawn_server();
    let config = dir.path().join("supervisor.toml");
    std::fs::write(
        &config,
        format!(
            "endpoint = \"ws://{addr}/v1/opamp\"\nname = \"{AGENT_NAME}\"\nheartbeat_interval_secs = 1\n{}",
            common::client_identity(dir.path())
        ),
    )
    .expect("write supervisor.toml");
    // The account must reach its program and read the identity beside the configuration, which
    // lie outside the roots the install hands over.
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755))
        .expect("chmod the temporary directory");
    for file in ["test-client.pem", "test-client-key.pem"] {
        let status = Command::new("chown")
            .arg(account.0)
            .arg(dir.path().join(file))
            .status()
            .expect("run chown");
        assert!(status.success(), "cannot give {file} to the account");
    }

    let root_arg = root.to_string_lossy().into_owned();
    client(
        &[
            "service", "install", "--root", &root_arg, "--run-as", account.0,
        ],
        &config,
    )
    .expect("install the service under the account");
    let _registered = Registered;
    let again = client(&["service", "install", "--root", &root_arg], &config)
        .expect("re-install without --run-as");
    assert!(
        again.contains(&format!("runs as:   {} (kept from", account.0)),
        "{again}"
    );

    client(&["service", "start"], &config).expect("start the service");
    wait_for(
        "the Agent to appear in the fleet",
        Duration::from_secs(60),
        || agent(&state).filter(|a| a.connected).map(|_| ()),
    );
    let pid = wait_for(
        "the service's process id",
        Duration::from_secs(30),
        service_pid,
    );

    let user = Command::new("systemctl")
        .args(["show", "-p", "User", &format!("{}.service", service_name())])
        .output()
        .expect("run systemctl show");
    assert_eq!(
        String::from_utf8_lossy(&user.stdout).trim(),
        format!("User={}", account.0)
    );
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).expect("status");
    let no_new_privs = status
        .lines()
        .find(|l| l.starts_with("NoNewPrivs:"))
        .expect("NoNewPrivs line");
    assert_eq!(
        no_new_privs.split_whitespace().nth(1),
        Some("0"),
        "{status}"
    );
    let mounts = std::fs::read_to_string(format!("/proc/{pid}/mountinfo")).expect("mountinfo");
    let slash = mounts
        .lines()
        .rev()
        .find(|l| l.split_whitespace().nth(4) == Some("/"))
        .expect("the mount of /");
    let options = slash.split_whitespace().nth(5).expect("mount options");
    assert!(!options.split(',').any(|o| o == "nosuid"), "{slash}");
    let verify = Command::new("systemd-analyze")
        .args([
            "verify",
            &format!("/etc/systemd/system/{}.service", service_name()),
        ])
        .output()
        .expect("run systemd-analyze verify");
    assert!(
        verify.status.success(),
        "{}",
        String::from_utf8_lossy(&verify.stderr)
    );

    client(&["service", "stop"], &config).expect("stop the service");
    client(&["service", "uninstall"], &config).expect("uninstall the service");
}

/// Adds the account `member` to the group `group`, as the operator does before naming a process
/// account (CLT-service-accounts-sysusers-network §21).
#[cfg(target_os = "linux")]
fn add_to_group(member: &str, group: &str) {
    let status = Command::new("usermod")
        .args(["--append", "--groups", group, member])
        .status()
        .expect("run usermod");
    assert!(status.success(), "cannot add {member} to {group}");
}

#[cfg(target_os = "macos")]
fn add_to_group(member: &str, group: &str) {
    let status = Command::new("dseditgroup")
        .args(["-o", "edit", "-a", member, "-t", "user", group])
        .status()
        .expect("run dseditgroup");
    assert!(status.success(), "cannot add {member} to {group}");
}

/// What the Managed Process below found out about itself, once it has written it: its pid, its
/// account, and what it could and could not reach.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn reported(result: &Path, other_than: Option<u32>) -> std::collections::BTreeMap<String, String> {
    wait_for(
        "the Managed Process to report",
        Duration::from_secs(90),
        || {
            let text = std::fs::read_to_string(result).ok()?;
            let report: std::collections::BTreeMap<String, String> = text
                .lines()
                .filter_map(|line| line.split_once('='))
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect();
            let pid = report.get("pid")?.parse::<u32>().ok()?;
            (Some(pid) != other_than).then_some(report)
        },
    )
}

/// The account a running process runs as: its uid asked of `ps`, its name of the password
/// database, which no column width shortens.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn user_of(pid: &str) -> String {
    let out = Command::new("ps")
        .args(["-o", "uid=", "-p", pid])
        .output()
        .expect("run ps");
    let uid = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let Ok(uid) = uid.parse() else {
        return format!("no process {pid}");
    };
    fleet_agent::service::run_as::account_of(uid)
        .expect("the password database")
        .map_or_else(|| format!("uid {uid}"), |account| account.name)
}

/// The uid and primary gid of `account`.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn ids_of(account: &str) -> (u32, u32) {
    let id = |flag: &str| -> u32 {
        let out = Command::new("id")
            .args([flag, account])
            .output()
            .expect("run id");
        String::from_utf8_lossy(&out.stdout)
            .trim()
            .parse()
            .expect("an id")
    };
    (id("-u"), id("-g"))
}

/// The owner, group and mode of `path`, set-ID bits included.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn owner_and_mode(path: &Path) -> (u32, u32, u32) {
    use std::os::unix::fs::MetadataExt as _;
    let meta = std::fs::symlink_metadata(path).expect("metadata");
    (meta.uid(), meta.gid(), meta.mode() & 0o7777)
}

/// A Managed Process under a process account (CLT-service-accounts-sysusers-network): installed
/// with `--run-as` and
/// `--process-account` naming two real accounts, the Client starts its program through the second
/// service, and the program runs as the process account. It reads its `config/`, writes into its
/// data directory, and can neither read the Client's `client-key.pem` or its log nor write its own
/// `program/`. After a restart of the second service the Client reaches it again and the program
/// runs again. A re-registration without either flag, as every package upgrade makes, keeps both
/// accounts and leaves the program its data: what it wrote is still its own, and it writes there
/// again. `--no-process-account` returns the program to the Client's account. The in-process tests
/// stand in for the second service under the test's own uid; this is the one place the shipped
/// binary starts a program over the socket under another account. On Linux under systemd, and on
/// macOS under launchd with role accounts made as the refusal of a missing account says.
/// Verifies: CLT-service-accounts-sysusers-network
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
#[ignore = "installs a real system service; run with --ignored in the service-smoke job"]
fn a_managed_process_runs_under_the_process_account_and_reaches_only_what_it_runs() {
    use std::os::unix::fs::PermissionsExt as _;
    assert_eq!(
        service().state().expect("query the service"),
        ServiceState::NotInstalled,
        "a leftover {} service from an earlier run — remove it before running this",
        service_name()
    );
    let client_account = TemporaryAccount::create(SMOKE_ACCOUNTS.0);
    let process_account = TemporaryAccount::create(SMOKE_ACCOUNTS.1);
    add_to_group(client_account.0, process_account.0);

    let dir = shared_tempdir();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755))
        .expect("chmod the temporary directory");
    let root = dir.path().join("install");
    let state = root.join("state");
    let supervisor = state.join("supervisors").join("probe");
    let program = supervisor.join("program");
    let config_dir = supervisor.join("config");
    let data = supervisor.join("data");
    std::fs::create_dir_all(&program).expect("program/");
    std::fs::create_dir_all(&config_dir).expect("config/");
    // A data directory as CLT-service-accounts-sysusers-network §21 gives it: the process account's
    // group, `2770`. The
    // command kind names none, so the test makes it as a kind would.
    std::fs::create_dir_all(&data).expect("data/");
    let chgrp = Command::new("chgrp")
        .arg(process_account.0)
        .arg(&data)
        .status()
        .expect("run chgrp");
    assert!(
        chgrp.success(),
        "cannot give data/ to the process account's group"
    );
    std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o2770)).expect("chmod data/");
    // Where the Managed Process says what it found: writable by anyone, outside every root.
    let out = dir.path().join("out");
    std::fs::create_dir(&out).expect("out/");
    std::fs::set_permissions(&out, std::fs::Permissions::from_mode(0o777)).expect("chmod out/");
    let result = out.join("result");

    // The Client's key where CLT-service-accounts-sysusers-network protects it: in the state
    // directory, owner-only.
    common::client_identity(dir.path());
    let key = state.join("client-key.pem");
    let cert = state.join("client.pem");
    std::fs::rename(dir.path().join("test-client-key.pem"), &key).expect("place the key");
    std::fs::rename(dir.path().join("test-client.pem"), &cert).expect("place the certificate");
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).expect("chmod key");

    std::fs::write(config_dir.join("settings"), "from the config\n").expect("config entry");
    let script = program.join("probe.sh");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\n\
             tmp={out}/result.tmp\n\
             {{\n\
             echo \"pid=$$\"\n\
             echo \"user=$(id -un)\"\n\
             if cat {key} >/dev/null 2>&1; then echo key=read; else echo key=denied; fi\n\
             if ls {logs} >/dev/null 2>&1; then echo logs=read; else echo logs=denied; fi\n\
             if (: > {program}/written) 2>/dev/null; then echo program=written; else echo program=denied; fi\n\
             if (echo $$ >> {data}/written) 2>/dev/null; then echo data=written; else echo data=denied; fi\n\
             echo \"config=$(cat {config}/settings 2>/dev/null)\"\n\
             }} > \"$tmp\"\n\
             mv \"$tmp\" {out}/result\n\
             exec sleep 3600\n",
            out = out.display(),
            key = key.display(),
            logs = state.join("logs").display(),
            program = program.display(),
            data = data.display(),
            config = config_dir.display(),
        ),
    )
    .expect("write the program");
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
        .expect("chmod the program");

    let (addr, state_view, _server) = spawn_server();
    let config = dir.path().join("supervisor.toml");
    std::fs::write(
        &config,
        format!(
            "endpoint = \"ws://{addr}/v1/opamp\"\nname = \"{AGENT_NAME}\"\nheartbeat_interval_secs = 1\n\
             [tls]\ncert_file = {cert:?}\nkey_file = {key:?}\n\n\
             [[supervisor]]\ntype = \"command\"\nname = \"probe\"\ncommand = \"probe.sh\"\n",
            cert = cert.display().to_string(),
            key = key.display().to_string(),
        ),
    )
    .expect("write supervisor.toml");

    let root_arg = root.to_string_lossy().into_owned();
    client(
        &[
            "service",
            "install",
            "--root",
            &root_arg,
            "--run-as",
            client_account.0,
            "--process-account",
            process_account.0,
        ],
        &config,
    )
    .expect("install the service with a process account");
    let _registered = Registered;
    client(&["service", "start"], &config).expect("start the service");
    wait_for(
        "the Agent to appear in the fleet",
        Duration::from_secs(60),
        || agent(&state_view).filter(|a| a.connected).map(|_| ()),
    );

    let first = reported(&result, None);
    assert_eq!(first["user"], process_account.0, "{first:?}");
    assert_eq!(user_of(&first["pid"]), process_account.0, "{first:?}");
    assert_eq!(first["key"], "denied", "{first:?}");
    assert_eq!(first["logs"], "denied", "{first:?}");
    assert_eq!(first["program"], "denied", "{first:?}");
    assert_eq!(first["config"], "from the config", "{first:?}");
    assert_eq!(first["data"], "written", "{first:?}");

    // The second service restarts, and its programs with it: the Client reaches it again and
    // starts the program again, under the process account.
    let first_pid: u32 = first["pid"].parse().expect("a pid");
    let agents = fleet_agent::service::manager::agents_service_name();
    #[cfg(target_os = "linux")]
    let restarted = Command::new("systemctl")
        .args(["restart", &format!("{agents}.service")])
        .status()
        .expect("run systemctl restart");
    #[cfg(target_os = "macos")]
    let restarted = Command::new("launchctl")
        .args(["kickstart", "-k", &format!("system/{agents}")])
        .status()
        .expect("run launchctl kickstart");
    assert!(restarted.success(), "cannot restart the second service");
    let again = reported(&result, Some(first_pid));
    assert_eq!(user_of(&again["pid"]), process_account.0, "{again:?}");

    // Re-registered without either flag, as every package upgrade does: both accounts are kept,
    // and the hand-over leaves the process account its data
    // (CLT-service-accounts-sysusers-network §1).
    let again_pid: u32 = again["pid"].parse().expect("a pid");
    client(&["service", "stop"], &config).expect("stop the service");
    let reinstalled = client(&["service", "install", "--root", &root_arg], &config)
        .expect("re-install without --run-as and --process-account");
    assert!(
        reinstalled.contains(&format!("processes: {} (kept from", process_account.0)),
        "{reinstalled}"
    );
    let (client_uid, _) = ids_of(client_account.0);
    let (process_uid, process_gid) = ids_of(process_account.0);
    assert_eq!(
        (owner_and_mode(&data.join("written")), owner_and_mode(&data)),
        (
            (process_uid, process_gid, 0o644),
            (client_uid, process_gid, 0o2770)
        ),
        "the hand-over took the data from the process account"
    );
    client(&["service", "start"], &config).expect("start the service again");
    let upgraded = reported(&result, Some(again_pid));
    assert_eq!(user_of(&upgraded["pid"]), process_account.0, "{upgraded:?}");
    assert_eq!(upgraded["data"], "written", "{upgraded:?}");
    assert_eq!(upgraded["config"], "from the config", "{upgraded:?}");
    assert_eq!(upgraded["key"], "denied", "{upgraded:?}");

    // Dropped while both run: the install stops them before it re-owns, and starts the Client
    // again once it has succeeded, with no `service start`
    // (CLT-service-accounts-sysusers-network §26). The Client then
    // starts its program itself again, under its own account.
    let again_pid: u32 = upgraded["pid"].parse().expect("a pid");
    let dropping = client(
        &[
            "service",
            "install",
            "--root",
            &root_arg,
            "--no-process-account",
        ],
        &config,
    )
    .expect("drop the process account");
    assert!(
        dropping.contains(&format!("{agents} was stopped and removed")),
        "{dropping}"
    );
    let dropped = reported(&result, Some(again_pid));
    assert_eq!(dropped["user"], client_account.0, "{dropped:?}");

    client(&["service", "stop"], &config).expect("stop the service");
    client(&["service", "uninstall"], &config).expect("uninstall the service");
}

/// Kills the process it names, however the test ends.
#[cfg(any(target_os = "linux", target_os = "macos"))]
struct Killed(u32);

#[cfg(any(target_os = "linux", target_os = "macos"))]
impl Drop for Killed {
    fn drop(&mut self) {
        let _ = Command::new("kill")
            .args(["-9", &self.0.to_string()])
            .status();
    }
}

/// Everything the Client has written to its log files under `state`.
fn client_log(state: &Path) -> String {
    let Ok(entries) = std::fs::read_dir(state.join("logs")) else {
        return String::new();
    };
    entries
        .filter_map(Result::ok)
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect()
}

/// What decides a failed look at the process `pid` of the service `service`: its status (`Uid`,
/// `TracerPid`), its command line, and the service's journal.
#[cfg(target_os = "linux")]
fn diagnosis(pid: u32, service: &str) -> String {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
    let status: Vec<&str> = status
        .lines()
        .filter(|line| line.starts_with("Uid:") || line.starts_with("TracerPid:"))
        .collect();
    let cmdline = std::fs::read(format!("/proc/{pid}/cmdline"))
        .map(|line| String::from_utf8_lossy(&line).replace('\0', " "))
        .unwrap_or_default();
    let journal = Command::new("journalctl")
        .args([
            "-u",
            &format!("{service}.service"),
            "-n",
            "50",
            "--no-pager",
        ])
        .output()
        .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
        .unwrap_or_default();
    format!(
        "\n--- /proc/{pid}/status ---\n{}\n--- /proc/{pid}/cmdline ---\n{cmdline}\n--- journalctl -u {service}.service ---\n{journal}",
        status.join("\n")
    )
}

/// Restarts the service named `name` through the service manager.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn restart(name: &str) {
    #[cfg(target_os = "linux")]
    let restarted = Command::new("systemctl")
        .args(["restart", &format!("{name}.service")])
        .status()
        .expect("run systemctl restart");
    #[cfg(target_os = "macos")]
    let restarted = Command::new("launchctl")
        .args(["kickstart", "-k", &format!("system/{name}")])
        .status()
        .expect("run launchctl kickstart");
    assert!(restarted.success(), "cannot restart {name}");
}

/// A Managed Process takes the second service's place (CLT-service-accounts-sysusers-network §19):
/// it leaves its process
/// group, so it outlives the Client's connection, removes the second service's socket and listens
/// at its name. The Client, restarted, finds a peer of the process account there and refuses it —
/// it writes it nothing and logs the impostor's process id — and starts no Managed Process until
/// the second service is restarted and serves the socket again. On Linux the second service is not
/// dumpable, and the program it starts is.
/// Verifies: CLT-service-accounts-sysusers-network
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
#[ignore = "installs a real system service; run with --ignored in the service-smoke job"]
fn a_managed_process_in_the_second_services_place_is_refused() {
    use std::os::unix::fs::PermissionsExt as _;
    assert_eq!(
        service().state().expect("query the service"),
        ServiceState::NotInstalled,
        "a leftover {} service from an earlier run — remove it before running this",
        service_name()
    );
    let client_account = TemporaryAccount::create(SMOKE_ACCOUNTS.0);
    let process_account = TemporaryAccount::create(SMOKE_ACCOUNTS.1);
    add_to_group(client_account.0, process_account.0);

    let dir = shared_tempdir();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755))
        .expect("chmod the temporary directory");
    let root = dir.path().join("install");
    let state = root.join("state");
    let program = state.join("supervisors").join("probe").join("program");
    std::fs::create_dir_all(&program).expect("program/");
    // Where the Managed Process and the impostor say what they did: writable by anyone.
    let out = dir.path().join("out");
    std::fs::create_dir(&out).expect("out/");
    std::fs::set_permissions(&out, std::fs::Permissions::from_mode(0o777)).expect("chmod out/");
    let result = out.join("result");
    let heard = out.join("impostor.log");

    common::client_identity(dir.path());
    let key = state.join("client-key.pem");
    let cert = state.join("client.pem");
    std::fs::rename(dir.path().join("test-client-key.pem"), &key).expect("place the key");
    std::fs::rename(dir.path().join("test-client.pem"), &cert).expect("place the certificate");
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).expect("chmod key");

    // The impostor: in a session of its own, so the end of the Client's connection, which ends
    // the program's process group, does not end it; it listens at the socket's name and notes how
    // much each peer wrote before closing the connection.
    let socket = fleet_agent::service::manager::agents_socket();
    let impostor = program.join("impostor.pl");
    std::fs::write(
        &impostor,
        format!(
            "use strict;\n\
             use POSIX ();\n\
             use IO::Socket::UNIX;\n\
             use Socket qw(SOCK_STREAM);\n\
             POSIX::setsid() or die \"setsid: $!\";\n\
             $| = 1;\n\
             unlink '{socket}';\n\
             my $listener = IO::Socket::UNIX->new(Type => SOCK_STREAM, Local => '{socket}', Listen => 8) or die \"listen: $!\";\n\
             chmod 0660, '{socket}' or die \"chmod: $!\";\n\
             print \"listening pid=$$\\n\";\n\
             while (my $peer = $listener->accept) {{\n\
             my ($heard, $buffer) = (0, '');\n\
             while (my $n = sysread($peer, $buffer, 65536)) {{ $heard += $n; }}\n\
             print \"heard=$heard\\n\";\n\
             close $peer;\n\
             }}\n",
            socket = socket.display(),
        ),
    )
    .expect("write the impostor");
    let script = program.join("probe.sh");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\n\
             echo \"pid=$$\" > {out}/result.tmp\n\
             mv {out}/result.tmp {out}/result\n\
             if [ ! -e {out}/impostor.started ]; then\n\
             : > {out}/impostor.started\n\
             /usr/bin/perl {impostor} </dev/null >>{heard} 2>&1 &\n\
             fi\n\
             exec sleep 3600\n",
            out = out.display(),
            impostor = impostor.display(),
            heard = heard.display(),
        ),
    )
    .expect("write the program");
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
        .expect("chmod the program");

    let (addr, state_view, _server) = spawn_server();
    let config = dir.path().join("supervisor.toml");
    std::fs::write(
        &config,
        format!(
            "endpoint = \"ws://{addr}/v1/opamp\"\nname = \"{AGENT_NAME}\"\nheartbeat_interval_secs = 1\n\
             [tls]\ncert_file = {cert:?}\nkey_file = {key:?}\n\n\
             [[supervisor]]\ntype = \"command\"\nname = \"probe\"\ncommand = \"probe.sh\"\n",
            cert = cert.display().to_string(),
            key = key.display().to_string(),
        ),
    )
    .expect("write supervisor.toml");

    let root_arg = root.to_string_lossy().into_owned();
    client(
        &[
            "service",
            "install",
            "--root",
            &root_arg,
            "--run-as",
            client_account.0,
            "--process-account",
            process_account.0,
        ],
        &config,
    )
    .expect("install the service with a process account");
    let _registered = Registered;
    client(&["service", "start"], &config).expect("start the service");
    wait_for(
        "the Agent to appear in the fleet",
        Duration::from_secs(60),
        || agent(&state_view).filter(|a| a.connected).map(|_| ()),
    );

    let first = reported(&result, None);
    let first_pid: u32 = first["pid"].parse().expect("a pid");
    assert_eq!(user_of(&first["pid"]), process_account.0, "{first:?}");
    let agents = fleet_agent::service::manager::agents_service_name();
    #[cfg(target_os = "linux")]
    {
        let main = parse_after(
            &String::from_utf8_lossy(
                &Command::new("systemctl")
                    .args(["show", "-p", "MainPID", &format!("{agents}.service")])
                    .output()
                    .expect("run systemctl show")
                    .stdout,
            ),
            "MainPID",
        )
        .expect("the second service runs");
        let (process_uid, _) = ids_of(process_account.0);
        // The files under /proc/<pid>/ of a process that is not dumpable belong to root; the
        // directory itself keeps the process's uid whatever it is (task_dump_owner).
        assert_eq!(
            owner_and_mode(Path::new(&format!("/proc/{main}/environ"))).0,
            0,
            "the second service is dumpable{}",
            diagnosis(main, &agents)
        );
        assert_eq!(
            owner_and_mode(Path::new(&format!("/proc/{first_pid}/environ"))).0,
            process_uid,
            "the program the second service started is not dumpable{}",
            diagnosis(first_pid, &agents)
        );
    }

    let impostor_pid: u32 = wait_for(
        "the impostor to listen at the socket",
        Duration::from_secs(30),
        || {
            std::fs::read_to_string(&heard)
                .ok()?
                .lines()
                .find_map(|line| line.strip_prefix("listening pid="))
                .and_then(|pid| pid.trim().parse().ok())
        },
    );
    let _impostor = Killed(impostor_pid);
    assert_eq!(
        user_of(&impostor_pid.to_string()),
        process_account.0,
        "the impostor runs under the process account"
    );

    // The Client restarts: its connection ends, and the program with it; the impostor stays.
    restart(service_name());
    wait_for(
        "the restarted Client to refuse the impostor",
        Duration::from_secs(60),
        || {
            let log = client_log(&state);
            log.lines()
                .any(|line| {
                    line.contains("ERROR")
                        && line.contains("not the second service")
                        && line.contains(&format!("peer_pid={impostor_pid}"))
                        && line.contains(&socket.display().to_string())
                })
                .then_some(())
        },
    );
    std::thread::sleep(Duration::from_secs(u64::from(RESTART_DELAY_SECS) * 3));
    let impostor_heard = std::fs::read_to_string(&heard).expect("what the impostor heard");
    let connections: Vec<&str> = impostor_heard
        .lines()
        .filter_map(|line| line.strip_prefix("heard="))
        .collect();
    assert!(
        !connections.is_empty(),
        "the Client never reached the impostor: {impostor_heard}"
    );
    assert!(
        connections.iter().all(|heard| *heard == "0"),
        "the Client wrote to the impostor: {impostor_heard}"
    );
    let still = reported(&result, None);
    assert_eq!(
        still["pid"], first["pid"],
        "a Managed Process started while the impostor served the socket"
    );

    // The second service restarts and serves its socket again: the Client reaches it, and the
    // program runs again.
    restart(&agents);
    let again = reported(&result, Some(first_pid));
    assert_eq!(user_of(&again["pid"]), process_account.0, "{again:?}");

    client(&["service", "stop"], &config).expect("stop the service");
    client(&["service", "uninstall"], &config).expect("uninstall the service");
}

/// `service <verb>` on Windows, and on a failure what the host says of both services
/// ([`windows_host`]), so that a failed start or stop says why.
#[cfg(windows)]
fn service_on_windows(verb: &str, config: &Path, root: &Path) {
    if let Err(e) = client(&["service", verb], config) {
        panic!("{verb} the service: {e}{}", windows_host(root));
    }
}

/// What the host says of both services installed under `root`: what the SCM holds of them, what
/// the layout grants, the smoke's scheduled tasks, what the SCM and the applications last logged,
/// and the Client's log. The second service writes no log file of its own: why it ended is in its
/// exit code (`sc queryex`) and the System log.
#[cfg(windows)]
fn windows_host(root: &Path) -> String {
    let mut said = String::new();
    let mut run = |program: &str, args: &[&str]| {
        let out = Command::new(program).args(args).output();
        said.push_str(&format!("\n--- {program} {args:?} ---\n"));
        match out {
            Ok(out) => {
                said.push_str(&String::from_utf8_lossy(&out.stdout));
                said.push_str(&String::from_utf8_lossy(&out.stderr));
            }
            Err(e) => said.push_str(&e.to_string()),
        }
    };
    for name in [
        service_name().to_string(),
        fleet_agent::service::manager::agents_service_name(),
    ] {
        for verb in ["qc", "qprivs", "sdshow", "queryex"] {
            run("sc", &[verb, &name]);
        }
    }
    for path in [
        root.to_path_buf(),
        root.join("versions"),
        root.join("current"),
    ] {
        run("icacls", &[&path.display().to_string()]);
    }
    run(
        "powershell.exe",
        &[
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Get-ScheduledTask -TaskName 'opamp-fleet-smoke-*' -ErrorAction SilentlyContinue | \
             ForEach-Object { $_.TaskName; $_ | Get-ScheduledTaskInfo | Format-List | Out-String }",
        ],
    );
    for (log, query) in [
        (
            "System",
            "/q:*[System[Provider[@Name='Service Control Manager']]]",
        ),
        (
            "Application",
            "/q:*[System[(Level=1 or Level=2 or Level=3)]]",
        ),
    ] {
        run(
            "wevtutil",
            &["qe", log, "/c:15", "/rd:true", "/f:text", query],
        );
    }
    let log = client_log(&root.join("state"));
    let lines: Vec<&str> = log.lines().collect();
    said.push_str("\n--- the Client's log, its last 200 lines ---\n");
    for line in &lines[lines.len().saturating_sub(200)..] {
        said.push_str(line);
        said.push('\n');
    }
    said
}

/// What the Managed Process below found out about itself on Windows, once it has written it; on a
/// timeout, what the host says of the services installed under `root` ([`windows_host`]).
#[cfg(windows)]
fn reported_on_windows(result: &Path, root: &Path) -> std::collections::BTreeMap<String, String> {
    report_on_windows("the Managed Process to report", result, || {
        windows_host(root)
    })
}

/// The `key=value` lines `result` holds once it holds `done`, waited for as `what`; on a timeout,
/// what `tell` says besides.
#[cfg(windows)]
fn report_on_windows(
    what: &str,
    result: &Path,
    tell: impl FnOnce() -> String,
) -> std::collections::BTreeMap<String, String> {
    wait_telling(
        what,
        Duration::from_secs(90),
        || {
            let text = std::fs::read_to_string(result).ok()?;
            let report: std::collections::BTreeMap<String, String> = text
                .lines()
                .filter_map(|line| line.trim().split_once('='))
                .map(|(key, value)| (key.to_string(), value.trim().to_string()))
                .collect();
            report.contains_key("done").then_some(report)
        },
        tell,
    )
}

/// Grants `who` modify on `path` and everything in it, by `icacls.exe`.
#[cfg(windows)]
fn grant_modify(path: &Path, who: &str) {
    let status = Command::new("icacls.exe")
        .arg(path)
        .args(["/grant", &format!("{who}:(OI)(CI)M")])
        .status()
        .expect("run icacls");
    assert!(status.success(), "cannot grant {who} {}", path.display());
}

/// The logon account the SCM holds for `name`, as `sc.exe qc` prints it.
#[cfg(windows)]
fn logon_account_on_windows(name: &str) -> String {
    let out = Command::new("sc.exe")
        .args(["qc", name])
        .output()
        .expect("run sc qc");
    let text = String::from_utf8_lossy(&out.stdout);
    text.lines()
        .find_map(|line| {
            let (key, value) = line.split_once(':')?;
            (key.trim() == "SERVICE_START_NAME").then(|| value.trim().to_string())
        })
        .unwrap_or_else(|| panic!("no SERVICE_START_NAME in:\n{text}"))
}

/// Whether the DACL of `path` names `who`, as `icacls.exe` prints it.
#[cfg(windows)]
fn acl_names(path: &Path, who: &str) -> bool {
    let out = Command::new("icacls.exe")
        .arg(path)
        .output()
        .expect("run icacls");
    String::from_utf8_lossy(&out.stdout)
        .to_ascii_lowercase()
        .contains(&format!("{}:", who.to_ascii_lowercase()))
}

/// On Windows a first install without `--run-as` registers the service's own virtual account and
/// grants it the root; a re-install without the flag, as an MSI upgrade makes, keeps it;
/// `--run-as LocalSystem` registers `LocalSystem` and withdraws what the virtual account was
/// granted; and a re-install without the flag then keeps `LocalSystem`
/// (CLT-service-accounts-sysusers-network §1). The
/// runner's shell is elevated, as `service install` needs.
/// Verifies: CLT-service-accounts-sysusers-network
#[cfg(windows)]
#[test]
#[ignore = "installs a real system service; run with --ignored in the service-smoke job"]
fn on_windows_a_first_install_runs_as_the_virtual_account_and_local_system_is_named() {
    assert_eq!(
        service().state().expect("query the service"),
        ServiceState::NotInstalled,
        "a leftover {} service from an earlier run — remove it before running this",
        service_name()
    );
    let virtual_account = format!(r"NT SERVICE\{}", service_name());
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().join("install");
    std::fs::create_dir_all(&root).expect("the root");
    let config = dir.path().join("supervisor.toml");
    std::fs::write(
        &config,
        format!(
            "endpoint = \"ws://127.0.0.1:9/v1/opamp\"\nname = \"{AGENT_NAME}\"\n{}",
            common::client_identity(&root)
        ),
    )
    .expect("write supervisor.toml");
    let root_arg = root.to_string_lossy().into_owned();
    let install = |extra: &[&str]| {
        let mut args = vec!["service", "install", "--root", root_arg.as_str()];
        args.extend_from_slice(extra);
        client(&args, &config)
    };

    let first = install(&[]).expect("a first install");
    let _registered = Registered;
    assert!(
        logon_account_on_windows(service_name()).eq_ignore_ascii_case(&virtual_account),
        "{first}"
    );
    assert!(first.contains("the default"), "{first}");
    assert!(!first.contains("every Managed Process"), "{first}");
    assert!(
        acl_names(&root, &virtual_account),
        "the root is the virtual account's"
    );

    let again = install(&[]).expect("a re-install");
    assert!(
        logon_account_on_windows(service_name()).eq_ignore_ascii_case(&virtual_account),
        "{again}"
    );
    assert!(again.contains("kept from"), "{again}");

    let system = install(&["--run-as", "LocalSystem"]).expect("an install as LocalSystem");
    assert!(
        logon_account_on_windows(service_name()).eq_ignore_ascii_case("LocalSystem"),
        "{system}"
    );
    assert!(system.contains("every Managed Process"), "{system}");
    assert!(
        !acl_names(&root, &virtual_account),
        "what the virtual account was granted is withdrawn"
    );

    let kept = install(&[]).expect("a re-install of LocalSystem");
    assert!(
        logon_account_on_windows(service_name()).eq_ignore_ascii_case("LocalSystem"),
        "{kept}"
    );
    assert!(kept.contains("every Managed Process"), "{kept}");

    client(&["service", "uninstall"], &config).expect("uninstall the service");
}

/// A Managed Process under a process account on Windows (CLT-service-accounts-sysusers-network):
/// installed with `--run-as`
/// naming the Client's own virtual account and `--process-account` the second service's, the
/// Client starts its program through the second service, on its named pipe, and the program runs
/// as `NT SERVICE\<PRODUCT_NAME>-agents` without `SeImpersonatePrivilege`. It reads its `config/`
/// and writes into its data directory, and can neither read the Client's `client-key.pem` or its
/// log nor write its own `program/`. After the second service's process is killed the SCM
/// restarts it, the Client reaches it again and the program runs again. The runner's shell is
/// elevated, as `service install` needs.
///
/// A re-registration without either flag, as an upgrade makes, rewrites both SCM entries in place
/// and keeps both accounts; `--no-process-account` returns the program to the Client's account.
/// Verifies: CLT-service-accounts-sysusers-network
#[cfg(windows)]
#[test]
#[ignore = "installs a real system service; run with --ignored in the service-smoke job"]
fn on_windows_a_managed_process_runs_under_the_process_account_and_reaches_only_what_it_runs() {
    use fleet_agent::service::manager::agents_service_name;
    assert_eq!(
        service().state().expect("query the service"),
        ServiceState::NotInstalled,
        "a leftover {} service from an earlier run — remove it before running this",
        service_name()
    );
    let client_account = format!(r"NT SERVICE\{}", service_name());
    let process_account = format!(r"NT SERVICE\{}", agents_service_name());

    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().join("install");
    let state = root.join("state");
    let supervisor = state.join("supervisors").join("probe");
    let program = supervisor.join("program");
    let config_dir = supervisor.join("config");
    let data = supervisor.join("data");
    std::fs::create_dir_all(&program).expect("program/");
    std::fs::create_dir_all(&config_dir).expect("config/");
    std::fs::create_dir_all(&data).expect("data/");
    // Where the Managed Process says what it found: writable by everyone, outside every root.
    let out = dir.path().join("out");
    std::fs::create_dir(&out).expect("out/");
    grant_modify(&out, "*S-1-1-0");
    let result = out.join("result");

    common::client_identity(dir.path());
    let key = state.join("client-key.pem");
    let cert = state.join("client.pem");
    std::fs::rename(dir.path().join("test-client-key.pem"), &key).expect("place the key");
    std::fs::rename(dir.path().join("test-client.pem"), &cert).expect("place the certificate");
    std::fs::write(config_dir.join("settings"), "from the config\r\n").expect("config entry");
    std::fs::write(
        program.join("probe.cmd"),
        format!(
            "@echo off\r\n\
             (\r\n\
             for /f \"delims=\" %%u in ('whoami') do echo user=%%u\r\n\
             type \"{key}\" >nul 2>&1 && echo key=read || echo key=denied\r\n\
             dir \"{logs}\" >nul 2>&1 && echo logs=read || echo logs=denied\r\n\
             (echo x> \"{program}\\written\") 2>nul && echo program=written || echo program=denied\r\n\
             (echo x>> \"{data}\\written\") 2>nul && echo data=written || echo data=denied\r\n\
             for /f \"usebackq delims=\" %%c in (\"{config}\\settings\") do echo config=%%c\r\n\
             whoami /priv | find /i \"SeImpersonatePrivilege\" >nul && echo impersonate=held || echo impersonate=none\r\n\
             whoami /priv | find /i \"SeChangeNotifyPrivilege\" >nul && echo traverse=held || echo traverse=none\r\n\
             echo done=yes\r\n\
             ) > \"{out}\\result.tmp\"\r\n\
             move /y \"{out}\\result.tmp\" \"{out}\\result\" >nul\r\n\
             ping -n 3600 127.0.0.1 >nul\r\n",
            key = key.display(),
            logs = state.join("logs").display(),
            program = program.display(),
            data = data.display(),
            config = config_dir.display(),
            out = out.display(),
        ),
    )
    .expect("write the program");

    let (addr, state_view, _server) = spawn_server();
    let config = dir.path().join("supervisor.toml");
    std::fs::write(
        &config,
        format!(
            "endpoint = \"ws://{addr}/v1/opamp\"\nname = \"{AGENT_NAME}\"\nheartbeat_interval_secs = 1\n\
             [tls]\ncert_file = {cert:?}\nkey_file = {key:?}\n\n\
             [[supervisor]]\ntype = \"command\"\nname = \"probe\"\ncommand = \"probe.cmd\"\n",
            cert = cert.display().to_string(),
            key = key.display().to_string(),
        ),
    )
    .expect("write supervisor.toml");

    let root_arg = root.to_string_lossy().into_owned();
    let installed = client(
        &[
            "service",
            "install",
            "--root",
            &root_arg,
            "--run-as",
            &client_account,
            "--process-account",
            &process_account,
        ],
        &config,
    )
    .expect("install the service with a process account");
    let _registered = Registered;
    assert!(installed.contains(&process_account), "{installed}");
    // A kind's data directory, granted to the process account as the Client grants one a kind
    // names (`storage::create_shared_dir`); the command kind this test runs names none, so the
    // test grants it.
    let process_sid =
        fleet_agent::platform::win32::virtual_account_sid(&agents_service_name()).expect("ascii");
    grant_modify(&data, &format!("*{process_sid}"));
    // The second service keeps SeChangeNotifyPrivilege and no other, as the SCM holds it.
    {
        use windows_service::service::ServiceAccess;
        use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
        let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
            .expect("the SCM");
        let registered = manager
            .open_service(agents_service_name(), ServiceAccess::QUERY_CONFIG)
            .expect("the second service");
        // SAFETY: the handle of `registered`, alive across the call.
        let privileges =
            unsafe { fleet_agent::platform::win32::required_privileges(registered.raw_handle()) }
                .expect("its required privileges");
        assert_eq!(privileges, ["SeChangeNotifyPrivilege"]);
    }
    service_on_windows("start", &config, &root);
    wait_telling(
        "the Agent to appear in the fleet",
        Duration::from_secs(60),
        || agent(&state_view).filter(|a| a.connected).map(|_| ()),
        || windows_host(&root),
    );

    let first = reported_on_windows(&result, &root);
    assert!(
        first["user"].eq_ignore_ascii_case(&process_account),
        "{first:?}"
    );
    assert_eq!(first["key"], "denied", "{first:?}");
    assert_eq!(first["logs"], "denied", "{first:?}");
    assert_eq!(first["program"], "denied", "{first:?}");
    assert_eq!(first["config"], "from the config", "{first:?}");
    assert_eq!(first["data"], "written", "{first:?}");
    assert_eq!(first["impersonate"], "none", "{first:?}");
    assert_eq!(first["traverse"], "held", "{first:?}");

    // The second service's process is killed: the SCM restarts it, and the Client starts the
    // program again through it.
    std::fs::remove_file(&result).expect("remove the result");
    let queried = Command::new("sc")
        .args(["queryex", &agents_service_name()])
        .output()
        .expect("run sc queryex");
    let pid = parse_after(&String::from_utf8_lossy(&queried.stdout), "PID")
        .expect("the second service's process id");
    kill(pid);
    let again = reported_on_windows(&result, &root);
    assert!(
        again["user"].eq_ignore_ascii_case(&process_account),
        "{again:?}"
    );

    // Re-registered without either flag, as an upgrade does: the SCM's entries are rewritten in
    // place, and both accounts are kept.
    service_on_windows("stop", &config, &root);
    std::fs::remove_file(&result).expect("remove the result");
    let reinstalled = client(&["service", "install", "--root", &root_arg], &config)
        .expect("re-install without --run-as and --process-account");
    assert!(
        reinstalled.contains(&format!("processes: {process_account} (kept from")),
        "{reinstalled}"
    );
    service_on_windows("start", &config, &root);
    let upgraded = reported_on_windows(&result, &root);
    assert!(
        upgraded["user"].eq_ignore_ascii_case(&process_account),
        "{upgraded:?}"
    );
    assert_eq!(upgraded["data"], "written", "{upgraded:?}");
    assert_eq!(upgraded["key"], "denied", "{upgraded:?}");

    // Re-registered while both run, nothing stopped beforehand, as an MSI upgrade on a running host
    // does: the install stops both and waits for them, and starts both again once it has
    // succeeded — the program reconnects under the process account, and nothing is left recorded.
    // Each service's process by its id and its start time: an id the system hands out again at
    // once is told apart by a later start.
    let pids = || {
        [service_name().to_string(), agents_service_name()].map(|name| {
            let queried = Command::new("sc")
                .args(["queryex", &name])
                .output()
                .expect("run sc queryex");
            let pid = parse_after(&String::from_utf8_lossy(&queried.stdout), "PID")
                .unwrap_or_else(|| panic!("{name} runs with a process"));
            let started = Command::new("powershell")
                .args([
                    "-NoProfile",
                    "-Command",
                    &format!("(Get-Process -Id {pid}).StartTime.ToUniversalTime().Ticks"),
                ])
                .output()
                .expect("run powershell");
            let started: u64 = String::from_utf8_lossy(&started.stdout)
                .trim()
                .parse()
                .unwrap_or_else(|e| panic!("the start time of {name}'s process {pid}: {e}"));
            (pid, started)
        })
    };
    let running_before = pids();
    std::fs::remove_file(&result).expect("remove the result");
    client(&["service", "install", "--root", &root_arg], &config)
        .expect("re-install while both run");
    for name in [service_name().to_string(), agents_service_name()] {
        wait_for(
            "the service to run again after the re-install",
            Duration::from_secs(60),
            || {
                let queried = Command::new("sc").args(["query", &name]).output().ok()?;
                String::from_utf8_lossy(&queried.stdout)
                    .contains("RUNNING")
                    .then_some(())
            },
        );
    }
    let resumed = reported_on_windows(&result, &root);
    assert!(
        resumed["user"].eq_ignore_ascii_case(&process_account),
        "{resumed:?}"
    );
    let running_after = pids();
    for (before, after) in running_before.iter().zip(&running_after) {
        assert!(
            before.0 != after.0 || after.1 > before.1,
            "stopped and started again, not left running: {before:?}, then {after:?}"
        );
    }
    let recorded = Command::new("reg")
        .args([
            "query",
            &format!(r"HKLM\SOFTWARE\{}\WithdrawalPending", service_name()),
            "/v",
            "Pending",
        ])
        .output()
        .expect("run reg query");
    assert!(
        !recorded.status.success(),
        "a resumed install leaves no record: {}",
        String::from_utf8_lossy(&recorded.stdout)
    );

    // Dropped while both run: the install stops both and waits for them, withdraws what the
    // process account was granted, and starts the Client again, which starts its program itself
    // again, under its own account. The record of the withdrawal is gone with it.
    std::fs::remove_file(&result).expect("remove the result");
    client(
        &[
            "service",
            "install",
            "--root",
            &root_arg,
            "--no-process-account",
        ],
        &config,
    )
    .expect("drop the process account");
    let recorded = Command::new("reg")
        .args([
            "query",
            &format!(r"HKLM\SOFTWARE\{}\WithdrawalPending", service_name()),
            "/v",
            "Pending",
        ])
        .output()
        .expect("run reg query");
    assert!(
        !recorded.status.success(),
        "a completed withdrawal leaves no record: {}",
        String::from_utf8_lossy(&recorded.stdout)
    );
    let dropped = reported_on_windows(&result, &root);
    assert!(
        dropped["user"].eq_ignore_ascii_case(&client_account),
        "{dropped:?}"
    );

    service_on_windows("stop", &config, &root);
    client(&["service", "uninstall"], &config).expect("uninstall the service");
}

/// What the SCM says the service `name` is doing: `RUNNING`, `STOPPED`, … from `sc query`.
#[cfg(windows)]
fn scm_state(name: &str) -> String {
    let out = Command::new("sc")
        .args(["query", name])
        .output()
        .expect("run sc query");
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .find(|line| line.trim_start().starts_with("STATE"))
        .and_then(|line| line.split_whitespace().last())
        .unwrap_or_default()
        .to_string()
}

/// Has the SCM start or stop the service `name` alone — `sc start` and `sc stop`, unlike
/// `service start`, which starts the second service too — and waits until it is `state`.
#[cfg(windows)]
fn scm_to(verb: &str, name: &str, state: &str) {
    let _ = Command::new("sc").args([verb, name]).output();
    wait_for(
        &format!("{name} to be {state}"),
        Duration::from_secs(60),
        || (scm_state(name) == state).then_some(()),
    );
}

/// Runs a PowerShell command and fails on its failure.
#[cfg(windows)]
fn powershell(command: &str) {
    let out = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", command])
        .output()
        .expect("run powershell");
    assert!(
        out.status.success(),
        "{command}\n{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

/// A task scheduled under `NT AUTHORITY\LocalService`, removed however the test ends.
#[cfg(windows)]
struct ScheduledTask(&'static str);

#[cfg(windows)]
impl ScheduledTask {
    /// Registers `script` as a task under `NT AUTHORITY\LocalService` and starts it.
    fn start(name: &'static str, script: &Path) -> Self {
        Self::run(
            name,
            "powershell.exe",
            &format!(
                "-NoProfile -NonInteractive -ExecutionPolicy Bypass -File \"{}\"",
                script.display()
            ),
        )
    }

    /// Registers `script` as a task under `NT AUTHORITY\LocalService` and starts it, everything
    /// PowerShell writes — a script it cannot parse or read among it — going to `log`.
    fn start_logged(name: &'static str, script: &Path, log: &Path) -> Self {
        Self::run(
            name,
            "cmd.exe",
            &format!(
                "/c powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -File \
                 \"{}\" > \"{}\" 2>&1",
                script.display(),
                log.display()
            ),
        )
    }

    /// Registers `execute` with `argument` as a task under `NT AUTHORITY\LocalService` and starts
    /// it.
    fn run(name: &'static str, execute: &str, argument: &str) -> Self {
        let task = Self(name);
        powershell(&format!(
            "$action = New-ScheduledTaskAction -Execute '{execute}' -Argument '{argument}'; \
             $principal = New-ScheduledTaskPrincipal -UserId 'NT AUTHORITY\\LOCALSERVICE' \
             -LogonType ServiceAccount; \
             Register-ScheduledTask -TaskName '{name}' -Action $action -Principal $principal \
             -Force | Out-Null; \
             Start-ScheduledTask -TaskName '{name}'",
            argument = argument.replace('\'', "''"),
        ));
        task
    }

    /// Ends the task's running instance.
    fn end(&self) {
        powershell(&format!("Stop-ScheduledTask -TaskName '{}'", self.0));
    }
}

#[cfg(windows)]
impl Drop for ScheduledTask {
    fn drop(&mut self) {
        let _ = Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                &format!(
                    "Stop-ScheduledTask -TaskName '{0}'; \
                     Unregister-ScheduledTask -TaskName '{0}' -Confirm:$false",
                    self.0
                ),
            ])
            .output();
    }
}

/// On Windows a pipe of the second service's name, made by a task under the process account, `NT
/// AUTHORITY\LocalService`, while the second service is stopped
/// (CLT-service-accounts-sysusers-network §19): the Client,
/// restarted, refuses it as a peer the SCM names no process for, writes it nothing and logs it, and
/// starts no Managed Process; once the task has ended and the second service runs again, the Client
/// reaches it and the program runs. The second service is stopped first because a client that opens
/// a pipe both serve would reach either one; the case of a differing process is decided by the test
/// with a fake service manager. A failure midway leaves the second service stopped until
/// `Registered` uninstalls both services.
/// Verifies: CLT-service-accounts-sysusers-network
#[cfg(windows)]
#[test]
#[ignore = "installs a real system service; run with --ignored in the service-smoke job"]
fn on_windows_a_pipe_the_scm_names_no_process_for_is_refused() {
    use fleet_agent::service::manager::{agents_service_name, agents_socket};
    assert_eq!(
        service().state().expect("query the service"),
        ServiceState::NotInstalled,
        "a leftover {} service from an earlier run — remove it before running this",
        service_name()
    );
    let client_account = format!(r"NT SERVICE\{}", service_name());
    let process_account = r"NT AUTHORITY\LocalService";

    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().join("install");
    let state = root.join("state");
    let program = state.join("supervisors").join("probe").join("program");
    std::fs::create_dir_all(&program).expect("program/");
    // Where the Managed Process and the impostor say what they did: writable by everyone.
    let out = dir.path().join("out");
    std::fs::create_dir(&out).expect("out/");
    grant_modify(&out, "*S-1-1-0");
    let starts = out.join("starts");
    let heard = out.join("impostor.log");
    let started = || {
        std::fs::read_to_string(&starts)
            .map(|text| text.lines().filter(|line| line.trim() == "started").count())
            .unwrap_or(0)
    };

    common::client_identity(dir.path());
    let key = state.join("client-key.pem");
    let cert = state.join("client.pem");
    std::fs::rename(dir.path().join("test-client-key.pem"), &key).expect("place the key");
    std::fs::rename(dir.path().join("test-client.pem"), &cert).expect("place the certificate");
    std::fs::write(
        program.join("probe.cmd"),
        format!(
            "@echo off\r\n\
             echo started>> \"{starts}\"\r\n\
             ping -n 3600 127.0.0.1 >nul\r\n",
            starts = starts.display(),
        ),
    )
    .expect("write the program");

    // The impostor: the pipe under the second service's name, granting what the Client opens it
    // for, owned by the account that makes it; it notes how much each client wrote before it
    // closed the connection.
    let pipe = agents_socket();
    let pipe_name = pipe
        .to_string_lossy()
        .trim_start_matches(r"\\.\pipe\")
        .to_string();
    let impostor = out.join("impostor.ps1");
    std::fs::write(
        &impostor,
        r#"$log = '@LOG@'
$me = [System.Security.Principal.WindowsIdentity]::GetCurrent().User
$everyone = New-Object System.Security.Principal.SecurityIdentifier('S-1-1-0')
$security = New-Object System.IO.Pipes.PipeSecurity
$security.SetOwner($me)
$security.AddAccessRule((New-Object System.IO.Pipes.PipeAccessRule($me, [System.IO.Pipes.PipeAccessRights]::FullControl, [System.Security.AccessControl.AccessControlType]::Allow)))
$security.AddAccessRule((New-Object System.IO.Pipes.PipeAccessRule($everyone, [System.IO.Pipes.PipeAccessRights]::ReadWrite, [System.Security.AccessControl.AccessControlType]::Allow)))
$pipe = New-Object System.IO.Pipes.NamedPipeServerStream('@PIPE@', [System.IO.Pipes.PipeDirection]::InOut, 1, [System.IO.Pipes.PipeTransmissionMode]::Byte, [System.IO.Pipes.PipeOptions]::None, 4096, 4096, $security)
Add-Content -Path $log -Value "listening pid=$PID"
$buffer = New-Object byte[] 65536
while ($true) {
    $pipe.WaitForConnection()
    $heard = 0
    try { while (($n = $pipe.Read($buffer, 0, $buffer.Length)) -gt 0) { $heard += $n } } catch {}
    Add-Content -Path $log -Value "heard=$heard"
    try { $pipe.Disconnect() } catch {}
}
"#
        .replace("@LOG@", &heard.display().to_string())
        .replace("@PIPE@", &pipe_name),
    )
    .expect("write the impostor");

    let (addr, state_view, _server) = spawn_server();
    let config = dir.path().join("supervisor.toml");
    std::fs::write(
        &config,
        format!(
            "endpoint = \"ws://{addr}/v1/opamp\"\nname = \"{AGENT_NAME}\"\nheartbeat_interval_secs = 1\n\
             [tls]\ncert_file = {cert:?}\nkey_file = {key:?}\n\n\
             [[supervisor]]\ntype = \"command\"\nname = \"probe\"\ncommand = \"probe.cmd\"\n",
            cert = cert.display().to_string(),
            key = key.display().to_string(),
        ),
    )
    .expect("write supervisor.toml");

    let root_arg = root.to_string_lossy().into_owned();
    client(
        &[
            "service",
            "install",
            "--root",
            &root_arg,
            "--run-as",
            &client_account,
            "--process-account",
            process_account,
        ],
        &config,
    )
    .expect("install the service with LocalService as the process account");
    let _registered = Registered;
    service_on_windows("start", &config, &root);
    wait_telling(
        "the Agent to appear in the fleet",
        Duration::from_secs(60),
        || agent(&state_view).filter(|a| a.connected).map(|_| ()),
        || windows_host(&root),
    );
    wait_telling(
        "the Managed Process to start",
        Duration::from_secs(90),
        || (started() == 1).then_some(()),
        || windows_host(&root),
    );

    // The second service stops, and its program with it; the SCM then names no process for it,
    // and the task makes the pipe in its place.
    let agents = agents_service_name();
    scm_to("stop", &agents, "STOPPED");
    let task = ScheduledTask::start("opamp-fleet-smoke-impostor", &impostor);
    let impostor_pid: u32 = wait_for(
        "the impostor to make the pipe",
        Duration::from_secs(60),
        || {
            std::fs::read_to_string(&heard)
                .ok()?
                .lines()
                .find_map(|line| line.trim().strip_prefix("listening pid="))
                .and_then(|pid| pid.trim().parse().ok())
        },
    );

    // The Client restarts, alone.
    scm_to("stop", service_name(), "STOPPED");
    scm_to("start", service_name(), "RUNNING");
    let pipe_text = pipe.display().to_string();
    // The impostor's process carries the default security of its account, which grants the
    // Client nothing: the Client cannot open it to hold it (CLT-service-accounts-sysusers-network)
    // and refuses it as a process
    // it cannot read, before the SCM's answer; were it opened, the SCM would name no process.
    wait_telling(
        "the restarted Client to refuse the impostor",
        Duration::from_secs(60),
        || {
            client_log(&state)
                .lines()
                .any(|line| {
                    line.contains("ERROR")
                        && (line.contains("cannot be read")
                            || line.contains("runs no process as the second service"))
                        && line.contains(&format!("peer_pid={impostor_pid}"))
                        && line.contains(&pipe_text)
                })
                .then_some(())
        },
        || windows_host(&root),
    );
    std::thread::sleep(Duration::from_secs(u64::from(RESTART_DELAY_SECS) * 3));
    let impostor_heard = std::fs::read_to_string(&heard).expect("what the impostor heard");
    let connections: Vec<&str> = impostor_heard
        .lines()
        .filter_map(|line| line.trim().strip_prefix("heard="))
        .collect();
    assert!(
        !connections.is_empty(),
        "the Client never reached the impostor: {impostor_heard}"
    );
    assert!(
        connections.iter().all(|heard| *heard == "0"),
        "the Client wrote to the impostor: {impostor_heard}"
    );
    assert_eq!(
        started(),
        1,
        "a Managed Process started while the impostor served the pipe"
    );

    // The task ends, and the second service runs again: the Client reaches it.
    task.end();
    wait_for("the impostor to end", Duration::from_secs(60), || {
        let out = Command::new("tasklist")
            .args(["/FI", &format!("PID eq {impostor_pid}"), "/NH"])
            .output()
            .ok()?;
        (!String::from_utf8_lossy(&out.stdout).contains(&impostor_pid.to_string())).then_some(())
    });
    scm_to("start", &agents, "RUNNING");
    wait_telling(
        "the Managed Process to start through the second service again",
        Duration::from_secs(90),
        || (started() == 2).then_some(()),
        || windows_host(&root),
    );

    service_on_windows("stop", &config, &root);
    client(&["service", "uninstall"], &config).expect("uninstall the service");
}

/// On Windows the second service's process and threads are closed to its own account
/// (CLT-service-accounts-sysusers-network):
/// with `NT AUTHORITY\LocalService` as the process account, a task scheduled under that account —
/// as a Managed Process would be — is refused `ERROR_ACCESS_DENIED` when it opens the second
/// service's process with `PROCESS_VM_READ`, `PROCESS_DUP_HANDLE` or `PROCESS_CREATE_THREAD`, and
/// any of its threads with `THREAD_SET_CONTEXT`, while it may still open the process to ask about
/// it (`PROCESS_QUERY_LIMITED_INFORMATION`), and the Managed Process the second service started
/// still runs.
/// Verifies: CLT-service-accounts-sysusers-network
#[cfg(windows)]
#[test]
#[ignore = "installs a real system service; run with --ignored in the service-smoke job"]
fn on_windows_the_second_services_process_and_threads_are_closed_to_the_process_account() {
    use fleet_agent::service::manager::agents_service_name;
    assert_eq!(
        service().state().expect("query the service"),
        ServiceState::NotInstalled,
        "a leftover {} service from an earlier run — remove it before running this",
        service_name()
    );
    let client_account = format!(r"NT SERVICE\{}", service_name());
    let process_account = r"NT AUTHORITY\LocalService";

    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().join("install");
    let state = root.join("state");
    let program = state.join("supervisors").join("probe").join("program");
    std::fs::create_dir_all(&program).expect("program/");
    // Where the Managed Process and the task say what they did: writable by everyone.
    let out = dir.path().join("out");
    std::fs::create_dir(&out).expect("out/");
    grant_modify(&out, "*S-1-1-0");
    let starts = out.join("starts");
    let started = || {
        std::fs::read_to_string(&starts)
            .map(|text| text.lines().filter(|line| line.trim() == "started").count())
            .unwrap_or(0)
    };

    common::client_identity(dir.path());
    let key = state.join("client-key.pem");
    let cert = state.join("client.pem");
    std::fs::rename(dir.path().join("test-client-key.pem"), &key).expect("place the key");
    std::fs::rename(dir.path().join("test-client.pem"), &cert).expect("place the certificate");
    std::fs::write(
        program.join("probe.cmd"),
        format!(
            "@echo off\r\n\
             echo started>> \"{starts}\"\r\n\
             ping -n 3600 127.0.0.1 >nul\r\n",
            starts = starts.display(),
        ),
    )
    .expect("write the program");

    let (addr, state_view, _server) = spawn_server();
    let config = dir.path().join("supervisor.toml");
    std::fs::write(
        &config,
        format!(
            "endpoint = \"ws://{addr}/v1/opamp\"\nname = \"{AGENT_NAME}\"\nheartbeat_interval_secs = 1\n\
             [tls]\ncert_file = {cert:?}\nkey_file = {key:?}\n\n\
             [[supervisor]]\ntype = \"command\"\nname = \"probe\"\ncommand = \"probe.cmd\"\n",
            cert = cert.display().to_string(),
            key = key.display().to_string(),
        ),
    )
    .expect("write supervisor.toml");

    let root_arg = root.to_string_lossy().into_owned();
    client(
        &[
            "service",
            "install",
            "--root",
            &root_arg,
            "--run-as",
            &client_account,
            "--process-account",
            process_account,
        ],
        &config,
    )
    .expect("install the service with LocalService as the process account");
    let _registered = Registered;
    service_on_windows("start", &config, &root);
    wait_telling(
        "the Agent to appear in the fleet",
        Duration::from_secs(60),
        || agent(&state_view).filter(|a| a.connected).map(|_| ()),
        || windows_host(&root),
    );
    wait_telling(
        "the Managed Process to start",
        Duration::from_secs(90),
        || (started() == 1).then_some(()),
        || windows_host(&root),
    );
    let agents = agents_service_name();
    let agents_pid = || {
        let queried = Command::new("sc")
            .args(["queryex", &agents])
            .output()
            .expect("run sc queryex");
        parse_after(&String::from_utf8_lossy(&queried.stdout), "PID")
            .expect("the second service's process id")
    };
    let pid = agents_pid();

    // The task opens the second service's process and each of its threads for what a Managed
    // Process would read, steer or take it by, and notes the error of each.
    let result = out.join("opened");
    let probe = out.join("open.ps1");
    std::fs::write(
        &probe,
        r#"$ErrorActionPreference = 'Stop'
$out = '@OUT@'
$target = [uint32]@PID@
$lines = @()
try {
$lines += "user=" + [System.Security.Principal.WindowsIdentity]::GetCurrent().User.Value
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class Opener {
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern IntPtr OpenProcess(uint access, bool inherit, uint id);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern IntPtr OpenThread(uint access, bool inherit, uint id);
    [DllImport("kernel32.dll")]
    static extern bool CloseHandle(IntPtr handle);
    public static string TryProcess(uint access, uint id) {
        IntPtr handle = OpenProcess(access, false, id);
        if (handle == IntPtr.Zero) { return Marshal.GetLastWin32Error().ToString(); }
        CloseHandle(handle);
        return "0";
    }
    public static string TryThread(uint access, uint id) {
        IntPtr handle = OpenThread(access, false, id);
        if (handle == IntPtr.Zero) { return Marshal.GetLastWin32Error().ToString(); }
        CloseHandle(handle);
        return "0";
    }
}
"@
$lines += "vm_read=$([Opener]::TryProcess([uint32]0x0010, [uint32]$target))"
$lines += "dup_handle=$([Opener]::TryProcess([uint32]0x0040, [uint32]$target))"
$lines += "create_thread=$([Opener]::TryProcess([uint32]0x0002, [uint32]$target))"
$lines += "query_limited=$([Opener]::TryProcess([uint32]0x1000, [uint32]$target))"
$threads = @(Get-CimInstance Win32_Thread -Filter "ProcessHandle='$target'" | ForEach-Object { [uint32]$_.Handle })
foreach ($thread in $threads) {
    $lines += "set_context_$($thread)=$([Opener]::TryThread([uint32]0x0010, [uint32]$thread))"
}
} catch {
    $lines += "error=" + (($_ | Out-String) -replace "[`r`n]+", ' ')
}
$lines += "done=yes"
# Written in place, `done` last: the test reads the file only once it holds `done`, and a rename
# over it is a right LocalService is not granted.
Set-Content -Path $out -Value $lines
"#
        .replace("@OUT@", &result.display().to_string())
        .replace("@PID@", &pid.to_string()),
    )
    .expect("write the task's script");
    // LocalService reads the script and writes beside it by its own grant too, not only as
    // Everyone; what PowerShell itself says, a script it cannot read or parse among it, goes to
    // the log.
    grant_modify(&out, "*S-1-5-19");
    let opener_log = out.join("opener.log");
    let _task = ScheduledTask::start_logged("opamp-fleet-smoke-opener", &probe, &opener_log);
    let opened = report_on_windows(
        "the task under LocalService to write what it could open",
        &result,
        || {
            let granted = Command::new("icacls.exe")
                .arg(&probe)
                .output()
                .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
                .unwrap_or_else(|e| e.to_string());
            format!(
                "\n--- what PowerShell wrote under LocalService ---\n{}\n--- icacls {} ---\n{granted}{}",
                std::fs::read_to_string(&opener_log).unwrap_or_else(|e| e.to_string()),
                probe.display(),
                windows_host(&root)
            )
        },
    );
    assert!(
        !opened.contains_key("error"),
        "the task could not try: {opened:?}"
    );
    assert_eq!(
        opened["user"], "S-1-5-19",
        "run as LocalService: {opened:?}"
    );
    for right in ["vm_read", "dup_handle", "create_thread"] {
        assert_eq!(opened[right], "5", "{right} is not refused: {opened:?}");
    }
    assert_eq!(
        opened["query_limited"], "0",
        "the process account may ask about the second service: {opened:?}"
    );
    let threads: Vec<(&String, &String)> = opened
        .iter()
        .filter(|(key, _)| key.starts_with("set_context_"))
        .collect();
    assert!(!threads.is_empty(), "no thread was opened: {opened:?}");
    for (thread, error) in threads {
        assert_eq!(error, "5", "{thread} is not refused: {opened:?}");
    }

    // The Managed Process still runs, under the second service it was started by.
    assert_eq!(scm_state(&agents), "RUNNING");
    assert_eq!(agents_pid(), pid, "the second service was restarted");
    assert_eq!(started(), 1, "the Managed Process was started again");
    let children = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            &format!(
                "@(Get-CimInstance Win32_Process -Filter 'ParentProcessId={pid}' | \
                 Where-Object {{ $_.Name -eq 'cmd.exe' }}).Count"
            ),
        ])
        .output()
        .expect("run powershell");
    let children = String::from_utf8_lossy(&children.stdout);
    assert!(
        children.trim().parse::<u32>().is_ok_and(|count| count >= 1),
        "the Managed Process no longer runs under the second service: {children}"
    );
    assert!(
        agent(&state_view).is_some_and(|a| a.connected),
        "the Agent is no longer connected"
    );

    service_on_windows("stop", &config, &root);
    client(&["service", "uninstall"], &config).expect("uninstall the service");
}

/// The password of the `bootstrap.p12` the enrolment smoke test installs with.
const P12_PASSWORD: &str = "a password of the operator";

/// The fleet's files a script puts in the directory `--fleet-files` names
/// (SEC-enrolment-bootstrap-or-token §30), made from what `served` issued: its bootstrap
/// certificate and key as `bootstrap.p12` under [`P12_PASSWORD`], and the CA of its certificate as
/// `server-ca.pem`. Answers the bootstrap key.
fn fleet_files(served: &enrolling::Served, dir: &Path) -> rcgen::KeyPair {
    let pki = served.dir.path();
    let key = rcgen::KeyPair::from_pem(
        &std::fs::read_to_string(pki.join("bootstrap-key.pem")).expect("bootstrap key"),
    )
    .expect("a key");
    let cert = std::fs::read(pki.join("bootstrap.pem")).expect("bootstrap certificate");
    let cert = hivevm_tls::certificates(&cert).expect("pem")[0].to_vec();
    std::fs::create_dir_all(dir).expect("fleet files dir");
    std::fs::write(
        dir.join(fleet_agent::config::init::BOOTSTRAP_P12_FILE),
        fleet_protocol::pkcs12::file::seal(&cert, &key.serialize_der(), P12_PASSWORD)
            .expect("seal"),
    )
    .expect("write bootstrap.p12");
    std::fs::copy(
        pki.join("client-ca.pem"),
        dir.join(fleet_agent::config::init::SERVER_CA_FILE),
    )
    .expect("write server-ca.pem");
    key
}

/// `service install` running in the background while the test approves its enrolment. Killed
/// however the test ends, so an install still waiting for an approval does not outlive it.
struct Installing {
    child: std::process::Child,
    stdout: PathBuf,
    stderr: PathBuf,
}

impl Installing {
    fn spawn(args: &[&str], config: &Path, logs: &Path) -> Self {
        let stdout = logs.join("install.out");
        let stderr = logs.join("install.err");
        let child = Command::new(env!("CARGO_BIN_EXE_supervisor"))
            .arg("--config")
            .arg(config)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stdout(std::fs::File::create(&stdout).expect("install.out"))
            .stderr(std::fs::File::create(&stderr).expect("install.err"))
            .spawn()
            .expect("run the client");
        Installing {
            child,
            stdout,
            stderr,
        }
    }

    /// What the install said, once it has ended; `None` while it runs.
    fn ended(&mut self) -> Option<String> {
        let status = self.child.try_wait().expect("wait for the install")?;
        Some(self.said(&status.to_string()))
    }

    /// Waits for the install to end: its stdout when it succeeded, everything it said when not.
    fn finish(mut self, timeout: Duration) -> Result<String, String> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(status) = self.child.try_wait().expect("wait for the install") {
                return if status.success() {
                    Ok(std::fs::read_to_string(&self.stdout).unwrap_or_default())
                } else {
                    Err(self.said(&status.to_string()))
                };
            }
            assert!(
                Instant::now() < deadline,
                "timed out after {timeout:?} waiting for the install to end: {}",
                self.said("nothing yet")
            );
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    fn said(&self, status: &str) -> String {
        format!(
            "the install ended with {status}\n--- stdout ---\n{}\n--- stderr ---\n{}",
            std::fs::read_to_string(&self.stdout).unwrap_or_default(),
            std::fs::read_to_string(&self.stderr).unwrap_or_default()
        )
    }
}

impl Drop for Installing {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Every regular file beneath `dir` for which `holds` answers yes, given its path and content;
/// links not followed. A file that cannot be read fails the test: it could not be checked.
fn files_where(dir: &Path, holds: &dyn Fn(&Path, &[u8]) -> bool) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap_or_else(|e| panic!("list {}: {e}", dir.display())) {
        let path = entry.expect("entry").path();
        let kind = std::fs::symlink_metadata(&path)
            .unwrap_or_else(|e| panic!("stat {}: {e}", path.display()))
            .file_type();
        if kind.is_dir() {
            found.extend(files_where(&path, holds));
        } else if kind.is_file()
            && holds(
                &path,
                &std::fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display())),
            )
        {
            found.push(path);
        }
    }
    found
}

/// A plain scan, compared from each offset. The staged program is the largest file under a root,
/// some tens of MiB, and a comparison stops at its first byte that differs: well under a second.
fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

/// The arguments of the install a script runs after the package
/// (SEC-enrolment-bootstrap-or-token §30).
fn install_args(root: &Path, port: u16, fleet_files: &Path, password_file: &Path) -> Vec<String> {
    vec![
        "service".into(),
        "install".into(),
        "--root".into(),
        root.to_string_lossy().into_owned(),
        "--endpoint".into(),
        format!("wss://localhost:{port}/v1/opamp"),
        "--fleet-files".into(),
        fleet_files.to_string_lossy().into_owned(),
        "--bootstrap-password-file".into(),
        password_file.to_string_lossy().into_owned(),
    ]
}

/// The install a script runs after the package (SEC-enrolment-bootstrap-or-token §30): `service
/// install --endpoint --fleet-files --bootstrap-password-file` opens the `bootstrap.p12` in that
/// directory, waits for an operator's approval with nothing staged or registered, and only then
/// stages and registers. The configuration it wrote names a copy of the CA and no bootstrap
/// identity, the Client's identity is the certificate the approval issued, the fleet's files are
/// left as they were, and neither the `bootstrap.p12`, its password nor its key is in any file
/// under the root. The service started then reaches the Server on the issued certificate: the
/// Server takes it into the fleet as the Host that certificate names, and has issued no other.
/// Verifies: SEC-enrolment-bootstrap-or-token, CLT-installed-service-and-layout
/// Verifies: SEC-admission-bootstrap-ca-optional
#[test]
#[ignore = "installs a real system service; run with --ignored in the service-smoke job"]
fn an_install_enrols_with_a_bootstrap_p12_and_the_service_runs_on_the_issued_certificate() {
    assert_eq!(
        service().state().expect("query the service"),
        ServiceState::NotInstalled,
        "a leftover {} service from an earlier run — remove it before running this",
        service_name()
    );
    let dir = tempfile::tempdir().expect("tempdir");
    let server = enrolling::Served::start_on_its_own(600);
    let fleet = dir.path().join("fleet");
    let key = fleet_files(&server, &fleet);
    let password_file = dir.path().join("bootstrap.pass");
    std::fs::write(&password_file, format!("{P12_PASSWORD}\n")).expect("write the password");
    let read = |path: &Path| std::fs::read(path).expect("read a fleet file");
    let p12 = fleet.join(fleet_agent::config::init::BOOTSTRAP_P12_FILE);
    let before = (read(&p12), read(&password_file));
    let root = dir.path().join("install");
    let config = root.join(fleet_agent::config::init::FILE_NAME);
    let state_dir = root.join(fleet_agent::service::layout::STATE_DIR_NAME);

    // Before the install, so that on a failure the install is killed before the uninstall runs.
    let _registered = Registered;
    let args = install_args(&root, server.port, &fleet, &password_file);
    let mut installing = Installing::spawn(
        &args.iter().map(String::as_str).collect::<Vec<_>>(),
        &config,
        dir.path(),
    );
    let id = wait_for(
        "the install's enrolment request",
        Duration::from_secs(120),
        || {
            if let Some(said) = installing.ended() {
                panic!("the install ended before it enrolled: {said}");
            }
            server
                .enrolment
                .pending()
                .first()
                .map(|pending| pending.id.clone())
        },
    );
    // Enrolled before anything is staged or registered (CLT-installed-service-and-layout §26).
    assert_eq!(
        service().state().expect("query the service"),
        ServiceState::NotInstalled,
        "registered while the enrolment waits for its approval"
    );
    let layout = fleet_agent::service::layout::Layout::new(&root);
    assert!(
        !layout.versions_dir().exists(),
        "staged while the enrolment waits for its approval"
    );
    server.state.approve_enrolment(&id).expect("approve");
    let installed = installing
        .finish(Duration::from_secs(120))
        .expect("install the service");
    assert!(
        installed.contains(&format!(
            "enrolled: the issued certificate is in {}",
            state_dir.display()
        )),
        "{installed}"
    );

    let issued = server.revocations.issued();
    assert_eq!(issued.len(), 1, "the approval issued {}", issued.len());
    let issued = &issued[0];
    assert_eq!(
        issued.facts.key_fingerprint, id,
        "issued for the approved request"
    );
    let host = issued
        .facts
        .host
        .clone()
        .expect("the issued certificate names a host");

    let mut loaded =
        fleet_agent::config::ClientConfig::load(&config).expect("load the configuration");
    let tls = loaded.tls.clone().expect("a [tls] table");
    let ca_copy = root.join(fleet_agent::config::init::SERVER_CA_FILE);
    assert_eq!(
        tls.ca_file.as_deref(),
        Some(ca_copy.as_path()),
        "the configuration names the CA copied from the fleet's files"
    );
    // The copy holds the CA's certificates, encoded again: nothing else the file had is copied.
    let certificates = |path: &Path| hivevm_tls::certificates(&read(path)).expect("certificates");
    assert_eq!(
        certificates(&ca_copy),
        certificates(&server.dir.path().join("client-ca.pem")),
        "the copy is not the Server's CA"
    );
    assert_eq!(
        (tls.cert_file, tls.key_file),
        (None, None),
        "the bootstrap identity is written into the configuration"
    );
    loaded.state_dir.clone_from(&state_dir);
    assert_eq!(
        loaded.client_identity(),
        Some((
            state_dir.join(fleet_agent::connection::tls::ISSUED_CERT_FILE),
            state_dir.join(fleet_agent::connection::tls::ISSUED_KEY_FILE),
        )),
        "the Client's identity is not the issued certificate"
    );
    let held = read(&state_dir.join(fleet_agent::connection::tls::ISSUED_CERT_FILE));
    let (_, block) = x509_parser::pem::parse_x509_pem(&held).expect("PEM");
    let held = block.parse_x509().expect("a certificate");
    assert_eq!(
        hivevm_pki::normalize_serial(&hex::encode(held.raw_serial())),
        issued.facts.id.serial,
        "the state directory holds another certificate than the one issued"
    );

    // The fleet's files are read, never copied, changed or removed
    // (SEC-enrolment-bootstrap-or-token §28 and §29).
    assert!(
        (read(&p12), read(&password_file)) == before,
        "the install changed bootstrap.p12 or the password file"
    );
    // The decrypted bootstrap key — as PKCS#8, in DER or in PEM however it is wrapped — the
    // `bootstrap.p12` and its password are in no file under the root
    // (SEC-enrolment-bootstrap-or-token §26).
    let key_der = key.serialize_der();
    let key_body: String = key
        .serialize_pem()
        .lines()
        .filter(|line| !line.starts_with("-----"))
        .collect();
    let holding = files_where(&root, &|path, bytes| {
        let unwrapped: Vec<u8> = bytes
            .iter()
            .copied()
            .filter(|b| !matches!(b, b'\r' | b'\n'))
            .collect();
        path.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("p12"))
            || contains(bytes, &key_der)
            || contains(&unwrapped, key_body.as_bytes())
            || contains(bytes, P12_PASSWORD.as_bytes())
    });
    assert!(
        holding.is_empty(),
        "the bootstrap identity or its password is in {holding:?}"
    );

    // Nothing has connected as an Agent yet: the enrolment's connections were no member's, so the
    // Agent below can only be the started service.
    assert!(
        server.state.snapshot().iter().all(|agent| !agent.connected),
        "an Agent is connected before the service starts"
    );
    client(&["service", "start"], &config).expect("start the service");
    wait_for(
        "the service to report running",
        Duration::from_secs(60),
        || (service().state().ok()? == ServiceState::Running).then_some(()),
    );
    wait_for(
        "the service's process id",
        Duration::from_secs(30),
        service_pid,
    );
    // A member connection presents a certificate of the client CA, and the Host it arrives over is
    // the one that certificate names: the issued one, the only one there is.
    wait_for(
        "the Agent to arrive on the issued certificate",
        Duration::from_secs(60),
        || {
            server
                .state
                .snapshot()
                .into_iter()
                .find(|agent| agent.connected && agent.host == host)
                .map(|_| ())
        },
    );
    assert_eq!(
        server.revocations.issued().len(),
        1,
        "the service was issued another certificate"
    );

    client(&["service", "stop"], &config).expect("stop the service");
    wait_for(
        "the service to report stopped",
        Duration::from_secs(60),
        || (service().state().ok()? == ServiceState::Stopped).then_some(()),
    );
    client(&["service", "uninstall"], &config).expect("uninstall the service");
    wait_for(
        "the service to be deregistered",
        Duration::from_secs(30),
        || (service().state().ok()? == ServiceState::NotInstalled).then_some(()),
    );
}

/// A `bootstrap.p12` that does not open under the password `--bootstrap-password-file` names fails
/// the install before anything is written, staged or registered, saying so of the file and naming
/// the flag (SEC-enrolment-bootstrap-or-token §29, CLT-installed-service-and-layout §26).
/// Verifies: SEC-enrolment-bootstrap-or-token, CLT-installed-service-and-layout
#[test]
#[ignore = "installs a real system service; run with --ignored in the service-smoke job"]
fn a_wrong_bootstrap_password_fails_the_install_before_anything_is_written() {
    assert_eq!(
        service().state().expect("query the service"),
        ServiceState::NotInstalled,
        "a leftover {} service from an earlier run — remove it before running this",
        service_name()
    );
    let dir = tempfile::tempdir().expect("tempdir");
    let server = enrolling::Served::start_on_its_own(600);
    let fleet = dir.path().join("fleet");
    fleet_files(&server, &fleet);
    let password_file = dir.path().join("bootstrap.pass");
    std::fs::write(&password_file, "not the password of the file\n").expect("write the password");
    let root = dir.path().join("install");
    let config = root.join(fleet_agent::config::init::FILE_NAME);

    let _registered = Registered;
    let args = install_args(&root, server.port, &fleet, &password_file);
    let output = Command::new(env!("CARGO_BIN_EXE_supervisor"))
        .arg("--config")
        .arg(&config)
        .args(&args)
        .output()
        .expect("run the client");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "the install succeeded: {stderr}");
    // The refusal of the file itself, not merely a failure: the other checks below hold for any
    // install that stops early.
    let p12 = fleet.join(fleet_agent::config::init::BOOTSTRAP_P12_FILE);
    assert!(
        stderr.contains(&format!(
            "{}: the password does not open it (--bootstrap-password-file)",
            p12.display()
        )),
        "{stderr}"
    );
    assert!(!root.exists(), "the install wrote into {}", root.display());
    assert!(
        server.enrolment.pending().is_empty(),
        "the install enrolled"
    );
    assert_eq!(
        service().state().expect("query the service"),
        ServiceState::NotInstalled,
        "the install registered the service"
    );
}
