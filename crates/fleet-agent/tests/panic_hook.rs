//! A panic ends the Client's process, logged first (CLT-panic-ends-the-client).
//!
//! The program under test is this test binary, run again as a child: [`panicking_client`] sets up
//! what `main` sets up first, the panic hook and the log file, on the daemon's runtime, and panics
//! in a spawned task. A Client that carried on would leave the child running until it gave up and
//! ended with a success code.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// The environment variable that turns [`panicking_client`] into the child, naming its directory.
const CHILD: &str = "FLEET_PANIC_HOOK_CHILD";

/// The environment variable that names the child's state directory, where it starts as the Client
/// does after a self-update.
const STATE: &str = "FLEET_PANIC_HOOK_STATE";

/// The message the child panics with.
const MESSAGE: &str = "a deliberate panic in a spawned task";

/// Runs `program`, a copy of this test binary, as the child, with its log in `dir/logs`.
fn run_child(program: &Path, dir: &Path, state: Option<&Path>) -> Output {
    let mut command = Command::new(program);
    command
        .args([
            "--exact",
            "panicking_client",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(CHILD, dir);
    if let Some(state) = state {
        command.env(STATE, state);
    }
    command.output().expect("run the child")
}

/// What the child's log file says.
fn log_of(dir: &Path) -> String {
    let logs = dir.join("logs");
    std::fs::read_dir(&logs)
        .unwrap_or_else(|e| panic!("no log directory {}: {e}", logs.display()))
        .flatten()
        .map(|entry| std::fs::read_to_string(entry.path()).expect("read the log"))
        .collect()
}

/// A panic in a task the runtime runs is written to the log file with its message, its place and
/// its thread, and ends the process with exit code 101 at once: the Client does not run on without
/// the task (CLT-panic-ends-the-client §1 to §3).
/// Verifies: CLT-panic-ends-the-client
#[test]
fn a_panic_in_a_spawned_task_is_logged_and_ends_the_process_with_101() {
    let dir = tempfile::tempdir().expect("tempdir");
    let output = run_child(
        &std::env::current_exe().expect("this test"),
        dir.path(),
        None,
    );
    assert_eq!(
        output.status.code(),
        Some(fleet_agent::logging::EXIT_PANIC),
        "{output:?}"
    );
    assert_eq!(fleet_agent::logging::EXIT_PANIC, 101);
    let log = log_of(dir.path());
    assert!(log.contains(MESSAGE), "the message: {log}");
    // The place is the file's path as the compiler names it, with the platform's separator.
    let place = format!("tests{}panic_hook.rs:", std::path::MAIN_SEPARATOR);
    assert!(log.contains(&place), "the place: {log}");
    assert!(log.contains("thread 'tokio-"), "the thread: {log}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains(MESSAGE), "on stderr too: {stderr}");
}

/// A Client on probation after a self-update that panics ends without committing the new
/// version, and the next start counts the run as a failed attempt: the marker's attempts go up
/// with each run that panics (CLT-panic-ends-the-client §3, CLT-self-update-commits-with-supervisors §9).
/// Verifies: CLT-panic-ends-the-client, CLT-self-update-commits-with-supervisors
#[test]
fn a_panic_on_probation_counts_as_a_failed_attempt() {
    // Beside this test binary, so that the new version's program is a hard link to it.
    let root = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).expect("tempdir");
    let new_dir = root.path().join("versions").join("new");
    let previous_dir = root.path().join("versions").join("previous");
    std::fs::create_dir_all(&new_dir).expect("new version");
    std::fs::create_dir_all(&previous_dir).expect("previous version");
    let program = new_dir.join(fleet_agent::service::layout::BINARY_FILENAME);
    std::fs::hard_link(std::env::current_exe().expect("this test"), &program)
        .expect("link the new version");
    let state = root.path().join("state");
    std::fs::create_dir_all(&state).expect("state");
    let marker = state.join("update-marker.json");
    std::fs::write(
        &marker,
        serde_json::json!({
            "previous_dir": previous_dir,
            "new_dir": new_dir,
            "version": fleet_core::version::current(),
            "package_hash_hex": "abcd",
            "all_packages_hash_hex": "ef01",
            "attempts": 0,
        })
        .to_string(),
    )
    .expect("write the marker");
    let attempts = || -> u64 {
        let marker: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&marker).expect("the marker stays"))
                .expect("a marker");
        marker["attempts"].as_u64().expect("attempts")
    };

    for attempt in 1..=2 {
        let dir = root.path().join(format!("run-{attempt}"));
        let output = run_child(&program, &dir, Some(&state));
        assert_eq!(output.status.code(), Some(101), "run {attempt}: {output:?}");
        assert!(log_of(&dir).contains(MESSAGE), "run {attempt} panicked");
        assert_eq!(attempts(), attempt, "run {attempt} is counted");
    }
}

/// Not a test of its own: the child the tests above run. Without [`CHILD`] it does nothing.
///
/// It sets up what `main` sets up first, the panic hook and then the log file, and, given a state
/// directory, starts as the Client does after a self-update. Then a task on the daemon's runtime
/// panics while the run goes on.
#[test]
fn panicking_client() {
    let Some(dir) = std::env::var_os(CHILD).map(PathBuf::from) else {
        return;
    };
    fleet_agent::logging::install_panic_hook();
    let bounds = fleet_agent::logging::Bounds {
        keep_days: 1,
        max_file_bytes: 1 << 20,
        max_total_bytes: 1 << 30,
    };
    fleet_agent::logging::open(&dir.join("logs"), bounds, false).expect("open the log");
    if let Some(state) = std::env::var_os(STATE) {
        let startup = fleet_agent::update::installer::on_start(
            Path::new(&state),
            std::time::Duration::from_secs(1_800),
        );
        if !matches!(
            startup,
            Ok(fleet_agent::update::installer::Startup::OnProbation(_))
        ) {
            // Not a panic: the hook would end this child with 101 for it too.
            eprintln!("the child did not start on probation: {startup:?}");
            std::process::exit(3);
        }
    }
    let runtime = fleet_agent::service::runtime::daemon_runtime().expect("runtime");
    runtime.block_on(async {
        tokio::spawn(async { panic!("{MESSAGE}") });
        // timed: a Client without the hook runs on without the task; this bounds how long.
        tokio::time::sleep(std::time::Duration::from_secs(10)).await;
    });
}
