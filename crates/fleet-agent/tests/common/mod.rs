//! Support shared by the integration tests that start the Client binary.

use std::path::Path;
use std::time::Duration;

/// Writes a throwaway self-signed client certificate and key into `dir` and returns the `[tls]`
/// table that names them, to be appended at the end of a `supervisor.toml`.
///
/// The Client refuses to start without a client certificate (SEC-admission-bootstrap-ca-optional).
/// The test Servers serve plaintext with an open admission and do not check it, so the files only
/// have to exist and parse.
#[allow(dead_code)] // each integration-test binary uses a different subset of this support
pub fn client_identity(dir: &Path) -> String {
    let key = rcgen::KeyPair::generate().expect("generate a key");
    let cert = rcgen::CertificateParams::new(vec!["test-agent".into()])
        .expect("certificate parameters")
        .self_signed(&key)
        .expect("self-sign the certificate");
    let cert_file = dir.join("test-client.pem");
    let key_file = dir.join("test-client-key.pem");
    std::fs::write(&cert_file, cert.pem()).expect("write the client certificate");
    std::fs::write(&key_file, key.serialize_pem()).expect("write the client key");
    format!(
        "\n[tls]\ncert_file = {:?}\nkey_file = {:?}\n",
        cert_file.display().to_string(),
        key_file.display().to_string(),
    )
}

/// The fleet state on `dir` with the Deployments armed, as the binary wires it: the Configuration
/// store under `fleet-configs`, and an empty package store under `packages`, which arms the
/// Deployments that release Configurations and Packages alike
/// (SRV-deployments-and-pinned-rollouts).
#[allow(dead_code)] // each integration-test binary uses a different subset of this support
pub fn fleet_state(dir: &Path) -> fleet_server::fleet::AppState {
    let packages = fleet_server::domain::packages::PackageStore::open(dir.join("packages"))
        .expect("package store");
    fleet_server::fleet::AppState::new(dir.join("fleet-configs"))
        .expect("open the configuration store")
        .with_packages(Some(
            fleet_server::fleet::PackageOffering::new(&dir.join("packages"), packages)
                .expect("deployments"),
        ))
}

/// Saves a top-level Configuration for the Agent type `service_name` — content only, distributed
/// to nobody (SRV-deployments-and-pinned-rollouts).
#[allow(dead_code)] // each integration-test binary uses a different subset of this support
pub fn save(state: &fleet_server::fleet::AppState, name: &str, body: &str, service_name: &str) {
    state
        .save_configuration(
            name,
            fleet_server::domain::configs::Revision {
                body: body.to_string(),
                role: String::new(),
                service_name: service_name.to_string(),
            },
        )
        .expect("save the configuration");
}

/// The label [`release_to_every_agent`] puts every Agent it finds into, and the Selector of the
/// Deployment it rolls out.
#[allow(dead_code)] // each integration-test binary uses a different subset of this support
pub const CHANNEL: (&str, &str) = ("channel", "e2e");

/// The Deployment [`release_to_every_agent`] rolls out.
#[allow(dead_code)] // each integration-test binary uses a different subset of this support
pub const FLEET_DEPLOYMENT: &str = "fleet";

/// Aims the Deployment `deployment` at `selector`, puts `configurations` into it beside what it
/// already holds, and rolls it out (SRV-deployments-and-pinned-rollouts) — answering how many
/// Agents the press moved.
#[allow(dead_code)] // each integration-test binary uses a different subset of this support
pub fn release(
    state: &fleet_server::fleet::AppState,
    deployment: &str,
    selector: &[(&str, &str)],
    configurations: &[&str],
) -> usize {
    state
        .deployment_store()
        .expect("deployments are armed")
        .put(
            deployment,
            selector
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        )
        .expect("aim the deployment");
    for configuration in configurations {
        state
            .put_deployment_configuration(deployment, configuration)
            .expect("hold the configuration");
    }
    state
        .rollout_deployment(deployment)
        .expect("roll the deployment out")
}

/// Releases `configurations` to every Agent the Server knows now, the way an operator does since
/// SRV-deployments-and-pinned-rollouts: each Agent is labelled into the [`CHANNEL`] (beside the
/// labels it has), and the [`FLEET_DEPLOYMENT`] aimed at that channel holds the Configurations and
/// is rolled out. An Agent that appears later waits, as it would for any press.
#[allow(dead_code)] // each integration-test binary uses a different subset of this support
pub fn release_to_every_agent(
    state: &fleet_server::fleet::AppState,
    configurations: &[&str],
) -> usize {
    for agent in state.snapshot() {
        let uid = hivevm_opamp::uid::InstanceUid::parse(&agent.instance_uid).expect("a uid");
        let mut labels = agent.labels.clone();
        labels.insert(CHANNEL.0.to_string(), CHANNEL.1.to_string());
        assert!(
            state.set_labels(&uid, labels).is_ok(),
            "label {} into the channel",
            agent.instance_uid
        );
    }
    release(state, FLEET_DEPLOYMENT, &[CHANNEL], configurations)
}

/// The deadline of [`wait_until`]: one only a defect reaches, never a time the test waits out.
#[allow(dead_code)] // each integration-test binary uses a different subset of this support
pub const WAIT_DEADLINE: Duration = Duration::from_secs(30); // timed: the waiter's own deadline

/// Waits for the event `probe` answers with a value, and returns that value; it panics with
/// `what` once [`WAIT_DEADLINE`] has passed without it (`docs/CONVENTIONS.md`, "A test waits for
/// its event, never for a time").
#[allow(dead_code)] // each integration-test binary uses a different subset of this support
pub async fn wait_until<T>(what: &str, probe: impl FnMut() -> Option<T>) -> T {
    wait_until_within(WAIT_DEADLINE, what, probe).await
}

/// [`wait_until`] under the deadline `deadline`, for a test whose event a loaded host is known to
/// hold back further.
#[allow(dead_code)] // each integration-test binary uses a different subset of this support
pub async fn wait_until_within<T>(
    deadline: Duration,
    what: &str,
    mut probe: impl FnMut() -> Option<T>,
) -> T {
    let deadline = std::time::Instant::now() + deadline;
    while std::time::Instant::now() < deadline {
        if let Some(value) = probe() {
            return value;
        }
        tokio::time::sleep(Duration::from_millis(100)).await; // timed: the waiter's poll
    }
    panic!("timed out waiting for {what}");
}

/// How long [`stop_client`] waits for the Client to exit on `SIGTERM` before it kills it: well
/// above the Client's own default `stop_timeout_secs` of 10, within which it stops its programs
/// before it says goodbye.
#[allow(dead_code)] // each integration-test binary uses a different subset of this support
const STOP_GRACE: std::time::Duration = std::time::Duration::from_secs(30);

/// Stops the Client the way its service manager does: `SIGTERM`, on which it stops the programs it
/// started itself before it exits, and a kill only once it has not exited within [`STOP_GRACE`].
/// A kill alone leaves those programs running without it, one set per test run. On Windows it is a
/// kill only, and the programs a Client started itself outlive it there.
///
/// A Client already reaped is left alone: its pid is no longer its own. On a multi-thread runtime
/// the wait gives up its worker, so a Server in the same test keeps answering the Client's
/// goodbyes; a current-thread runtime blocks while it waits, which holds a Server that a plain-HTTP
/// Client's goodbye waits on, so such a test runs on a multi-thread runtime.
#[allow(dead_code)] // each integration-test binary uses a different subset of this support
pub fn stop_client(child: &mut std::process::Child) {
    if let Ok(Some(_)) = child.try_wait() {
        return;
    }
    match tokio::runtime::Handle::try_current() {
        Ok(handle) if handle.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread => {
            tokio::task::block_in_place(|| stop(child));
        }
        _ => stop(child),
    }
}

/// [`stop_client`]'s signal and wait.
#[allow(dead_code)] // each integration-test binary uses a different subset of this support
fn stop(child: &mut std::process::Child) {
    #[cfg(unix)]
    if let Ok(pid) = libc::pid_t::try_from(child.id()) {
        // SAFETY: signals the child, which `try_wait` found running and which has not been reaped
        // since, so its pid is still its own.
        if unsafe { libc::kill(pid, libc::SIGTERM) } == 0 {
            let deadline = std::time::Instant::now() + STOP_GRACE;
            while std::time::Instant::now() < deadline {
                if let Ok(Some(_)) = child.try_wait() {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// The Client binary started by a test, its stdout and stderr appended to a file. It is stopped
/// by [`stop_client`] when it drops, and the file is printed when it drops during a panic, so a
/// failing test shows what the Client did. The output of the programs it supervises is in the
/// file too: the Client logs it under each Supervisor's name. It derefs to its [`Child`], for a
/// test that signals, kills or waits for it itself.
///
/// [`Child`]: std::process::Child
#[allow(dead_code)] // each integration-test binary uses a different subset of this support
pub struct ClientUnderTest {
    child: std::process::Child,
    output: std::path::PathBuf,
}

#[allow(dead_code)] // each integration-test binary uses a different subset of this support
impl ClientUnderTest {
    /// Starts `command` with its stdout and stderr appended to `output`. Appending lets a second
    /// Client on the same file follow the first's output instead of erasing it.
    pub fn spawn(command: &mut std::process::Command, output: &Path) -> Self {
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(output)
            .expect("open the client's output");
        let errors = file.try_clone().expect("share the client's output");
        ClientUnderTest {
            child: command
                .stdout(file)
                .stderr(errors)
                .spawn()
                .expect("spawn the client"),
            output: output.to_path_buf(),
        }
    }
}

impl std::ops::Deref for ClientUnderTest {
    type Target = std::process::Child;

    fn deref(&self) -> &Self::Target {
        &self.child
    }
}

impl std::ops::DerefMut for ClientUnderTest {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.child
    }
}

impl Drop for ClientUnderTest {
    fn drop(&mut self) {
        stop_client(&mut self.child);
        if std::thread::panicking() {
            let output = std::fs::read_to_string(&self.output).unwrap_or_else(|e| e.to_string());
            eprintln!("--- the client's output ---\n{output}--- end ---");
        }
    }
}

/// A loopback port for the Client under test to bind itself, nobody's at the moment.
///
/// A port handed out by binding port 0 and released goes back to the range the system assigns
/// every other bind to port 0 and every outgoing connection from, so a parallel test may hold it
/// by the time the Client binds it. These come from below that range on Linux, macOS and Windows,
/// which only an explicit bind takes. Each is handed out once per machine while its process runs:
/// a runner such as cargo-nextest runs a process per test, so a counter in one process is not
/// enough. The process reserves the port by an exclusive lock on a file of its own under the
/// system's temporary directory, one directory per user, which it holds until it ends, and the
/// operating system releases the lock then. fleet-agent's and fleet-server's tests share the
/// directory, as they share the range.
#[allow(dead_code)] // each integration-test binary uses a different subset of this support
pub fn spare_port() -> u16 {
    use std::sync::atomic::{AtomicU32, Ordering};
    const FIRST: u16 = 20_000;
    const SPAN: u16 = 12_000;
    static NEXT: AtomicU32 = AtomicU32::new(0);
    static HELD: std::sync::Mutex<Vec<std::fs::File>> = std::sync::Mutex::new(Vec::new());
    // The reservations of every test process of this user, of either crate's helper, in one
    // directory: a port is this process's while it holds the lock on the port's file. One
    // directory per user, since another account's directory is not this one's to write.
    #[cfg(unix)]
    // SAFETY: `geteuid` has no preconditions and cannot fail.
    let user = unsafe { libc::geteuid() }.to_string();
    #[cfg(not(unix))]
    let user = std::env::var("USERNAME").unwrap_or_default();
    let reserved = std::env::temp_dir().join(format!("opamp-fleet-test-ports-{user}"));
    std::fs::create_dir_all(&reserved).expect("create the directory of the port reservations");
    // Processes apart start at different offsets, so they seldom try the same port first.
    let start = std::process::id() % u32::from(SPAN);
    for _ in 0..SPAN {
        let offset = (start + NEXT.fetch_add(1, Ordering::Relaxed)) % u32::from(SPAN);
        let port = FIRST + u16::try_from(offset).expect("below SPAN");
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(reserved.join(port.to_string()))
            .expect("open a port reservation");
        match file.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => continue,
            Err(std::fs::TryLockError::Error(e)) => panic!("lock a port reservation: {e}"),
        }
        if std::net::TcpListener::bind(("127.0.0.1", port)).is_ok() {
            HELD.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(file);
            return port;
        }
    }
    panic!("no spare loopback port below the ephemeral range");
}
