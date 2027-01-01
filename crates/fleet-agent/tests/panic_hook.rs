//! A panic ends the Client's process, logged first (CLT-panic-logged-ended-reported).
//!
//! The program under test is this test binary, run again as a child: [`panicking_client`] sets up
//! what `main` sets up first, the panic hook and the log file, on the daemon's runtime, and panics
//! in a spawned task. A Client that carried on would leave the child running until it gave up and
//! ended with a success code. One test runs the Client binary itself, so that `main` installing
//! the hook is decided too.

mod common;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// The environment variable that turns [`panicking_client`] into the child, naming its directory.
const CHILD: &str = "FLEET_PANIC_HOOK_CHILD";

/// The environment variable that names the child's state directory, where it starts as the Client
/// does after a self-update.
const STATE: &str = "FLEET_PANIC_HOOK_STATE";

/// The environment variable that names the state directory the child records its panic in.
const RECORD: &str = "FLEET_PANIC_HOOK_RECORD";

/// The message the child panics with.
const MESSAGE: &str = "a deliberate panic in a spawned task";

/// The message the child panics with when it records its panic: [`MESSAGE`], a space, and
/// two-byte characters, so that byte 256 falls inside a character.
fn long_message() -> String {
    format!("{MESSAGE} {}", "é".repeat(200))
}

/// Runs `program`, a copy of this test binary, as the child, with its log in `dir/logs`.
fn run_child(program: &Path, dir: &Path, state: Option<&Path>) -> Output {
    run_child_with(program, dir, state, None)
}

/// [`run_child`], with the child recording its panic in `record`, if given.
fn run_child_with(
    program: &Path,
    dir: &Path,
    state: Option<&Path>,
    record: Option<&Path>,
) -> Output {
    let mut command = Command::new(program);
    command
        .args([
            "--exact",
            // Named from the function, so a rename does not compile rather than run nothing.
            {
                let _ = panicking_client;
                stringify!(panicking_client)
            },
            "--nocapture",
            "--test-threads=1",
        ])
        .env(CHILD, dir);
    if let Some(state) = state {
        command.env(STATE, state);
    }
    if let Some(record) = record {
        command.env(RECORD, record);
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
/// the task (CLT-panic-logged-ended-reported §1, §2 and §4).
/// Verifies: CLT-panic-logged-ended-reported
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
        Some(fleet_agent::observability::logging::EXIT_PANIC),
        "{output:?}"
    );
    assert_eq!(fleet_agent::observability::logging::EXIT_PANIC, 101);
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
/// with each run that panics (CLT-panic-logged-ended-reported §4, CLT-self-update-one-lifecycle
/// §27).
/// Verifies: CLT-panic-logged-ended-reported, CLT-self-update-one-lifecycle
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
    let record = state.join("self-update.json");
    std::fs::write(
        &record,
        serde_json::json!({
            "probation": {
                "previous_dir": previous_dir,
                "new_dir": new_dir,
                "version": fleet_agent::version::current(),
                "package_hash_hex": "abcd",
                "all_packages_hash_hex": "ef01",
                "attempts": 0,
            }
        })
        .to_string(),
    )
    .expect("write the self-update record");
    let attempts = || -> u64 {
        let record: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&record).expect("the record stays"))
                .expect("a record");
        record["probation"]["attempts"].as_u64().expect("attempts")
    };

    for attempt in 1..=2 {
        let dir = root.path().join(format!("run-{attempt}"));
        let output = run_child(&program, &dir, Some(&state));
        assert_eq!(output.status.code(), Some(101), "run {attempt}: {output:?}");
        assert!(log_of(&dir).contains(MESSAGE), "run {attempt} panicked");
        assert_eq!(attempts(), attempt, "run {attempt} is counted");
    }
}

/// A run that knows its state directory leaves a record of its panic there: the time, the
/// version, the place, the thread, and the message cut at 256 bytes on a character's boundary.
/// It replaces an earlier record. A record that cannot be written does not keep the process from
/// ending with 101 (CLT-panic-logged-ended-reported §3, §8).
/// Verifies: CLT-panic-logged-ended-reported
#[test]
fn a_panic_leaves_a_record_in_the_state_directory() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = dir.path().join("state");
    std::fs::create_dir_all(&state).expect("state");
    // An earlier panic's record, which the new one replaces.
    std::fs::write(
        state.join(fleet_agent::observability::logging::LAST_PANIC_FILE),
        br#"{"message":"an earlier panic","counted":true}"#,
    )
    .expect("an earlier record");
    let this = std::env::current_exe().expect("this test");
    let output = run_child_with(&this, &dir.path().join("run"), None, Some(&state));
    assert_eq!(output.status.code(), Some(101), "{output:?}");

    let record: serde_json::Value = serde_json::from_slice(
        &std::fs::read(state.join(fleet_agent::observability::logging::LAST_PANIC_FILE))
            .expect("the record"),
    )
    .expect("a record");
    let field = |name: &str| record[name].as_str().unwrap_or_default().to_string();
    assert_eq!(field("version"), fleet_agent::version::current());
    // The place is the file's path as the compiler names it, with the platform's separator.
    let place = format!("tests{}panic_hook.rs:", std::path::MAIN_SEPARATOR);
    assert!(field("place").contains(&place), "the place: {record}");
    assert!(
        field("thread").starts_with("tokio-"),
        "the thread: {record}"
    );
    let time = field("time");
    assert!(
        time.len() == 20 && time.ends_with('Z') && time.as_bytes()[10] == b'T',
        "the time: {record}"
    );
    let message = field("message");
    // 255 bytes: byte 256 falls inside a two-byte character, which the cut leaves out whole.
    assert_eq!(message.len(), 255, "cut at 256 bytes: {message}");
    assert!(
        long_message().starts_with(&message),
        "the message's start: {message}"
    );
    assert_eq!(record["counted"], serde_json::json!(false), "{record}");

    // A state directory beneath a regular file cannot take the record.
    let blocked = dir.path().join("a-file");
    std::fs::write(&blocked, b"").expect("a file");
    let output = run_child_with(
        &this,
        &dir.path().join("blocked"),
        None,
        Some(&blocked.join("state")),
    );
    assert_eq!(output.status.code(), Some(101), "{output:?}");
}

/// The Client binary itself installs the hook: a panic on its main thread, once the run knows its
/// state directory, leaves its record there. The panic is the program's own: its last line of
/// stderr goes to a pipe nobody reads, and printing it panics. Without the hook the process ends
/// with 101 all the same, and leaves no record (CLT-panic-logged-ended-reported §1,
/// CLT-panic-logged-ended-reported §3).
/// Verifies: CLT-panic-logged-ended-reported
#[test]
fn the_client_binary_records_a_panic_of_its_own() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = dir.path().join("state");
    std::fs::create_dir_all(&state).expect("state");
    let config = dir.path().join("supervisor.toml");
    // No `[tls]`: the run names its state directory, then ends with an error to print.
    std::fs::write(
        &config,
        format!(
            "endpoint = \"ws://127.0.0.1:1/v1/opamp\"\nstate_dir = {:?}\n",
            state.to_string_lossy()
        ),
    )
    .expect("write the configuration");
    // The reading end is gone before the Client starts, so its first write to stderr fails.
    let (reader, writer) = std::io::pipe().expect("a pipe");
    drop(reader);
    // Stdout goes nowhere and stderr into the broken pipe: nothing is left to read, and so
    // nothing the wait below could block on.
    let mut client = Command::new(env!("CARGO_BIN_EXE_supervisor"))
        .arg("run")
        .arg("--config")
        .arg(&config)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(writer)
        .spawn()
        .expect("start the Client");
    let deadline = std::time::Instant::now() + common::WAIT_DEADLINE;
    let status = loop {
        if let Some(status) = client.try_wait().expect("wait for the Client") {
            break status;
        }
        if std::time::Instant::now() > deadline {
            let _ = client.kill();
            let _ = client.wait();
            panic!("the Client did not end within {:?}", common::WAIT_DEADLINE);
        }
        // timed: the waiter's poll of a child that announces its end by no event to await.
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    assert_eq!(status.code(), Some(101), "{status:?}");

    let record = std::fs::read(state.join(fleet_agent::observability::logging::LAST_PANIC_FILE))
        .expect("the hook records the panic");
    let record: serde_json::Value = serde_json::from_slice(&record).expect("a record");
    assert_eq!(record["thread"], "main", "{record}");
    // The rest of the message is std's wording, which a toolchain may change.
    assert!(
        record["message"]
            .as_str()
            .is_some_and(|message| message.contains("stderr")),
        "{record}"
    );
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
    fleet_agent::observability::logging::install_panic_hook();
    let bounds = fleet_agent::observability::logging::Bounds {
        keep_days: 1,
        max_file_bytes: 1 << 20,
        max_total_bytes: 1 << 30,
    };
    fleet_agent::observability::logging::open(&dir.join("logs"), bounds, false)
        .expect("open the log");
    let message = match std::env::var_os(RECORD) {
        Some(record) => {
            fleet_agent::observability::logging::record_panics_in(Path::new(&record));
            long_message()
        }
        None => MESSAGE.to_string(),
    };
    if let Some(state) = std::env::var_os(STATE) {
        let startup = fleet_agent::packages::update::installer::on_start(
            Path::new(&state),
            std::time::Duration::from_secs(1_800),
        );
        if !matches!(
            startup,
            Ok((
                fleet_agent::packages::update::installer::Startup::OnProbation(_),
                _
            ))
        ) {
            // Not a panic: the hook would end this child with 101 for it too.
            eprintln!("the child did not start on probation: {startup:?}");
            std::process::exit(3);
        }
    }
    let runtime = fleet_agent::service::runtime::daemon_runtime().expect("runtime");
    runtime.block_on(async {
        tokio::spawn(async move { panic!("{message}") });
        // timed: a Client without the hook runs on without the task; this bounds how long.
        tokio::time::sleep(std::time::Duration::from_secs(10)).await;
    });
}
