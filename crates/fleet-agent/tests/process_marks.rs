//! The marks every process of the Client sets on itself at its start
//! (SEC-client-secrets-kept-close): not dumpable on Linux, and a soft core limit of zero on Linux
//! and macOS.
//!
//! On Linux the test reads both from outside, of the real program: a process that is not dumpable
//! has its files under `/proc/<pid>` owned by root, and `/proc/<pid>/limits` holds its core limit.
//! macOS offers no way to read another process's limits, so there a child of this test sets the
//! marks as `main` does and reads its own limit back.

#![cfg(any(target_os = "linux", target_os = "macos"))]

#[cfg(target_os = "linux")]
mod common;

/// The soft and the hard core limit in a `/proc/<pid>/limits`, as written there.
#[cfg(target_os = "linux")]
fn core_limits(limits: &str) -> Option<(String, String)> {
    let line = limits
        .lines()
        .find(|line| line.starts_with("Max core file size"))?;
    let mut values = line["Max core file size".len()..].split_whitespace();
    Some((values.next()?.to_string(), values.next()?.to_string()))
}

/// The Client, started the way a service manager starts it, is not dumpable and has a soft core
/// limit of zero, with the hard limit it was started with: the marks come before anything else,
/// whatever the subcommand (SEC-client-secrets-kept-close §8 to §10).
/// Verifies: SEC-client-secrets-kept-close
#[cfg(target_os = "linux")]
#[test]
fn the_client_process_is_not_dumpable_and_has_no_core_limit() {
    use std::os::unix::fs::MetadataExt as _;
    use std::process::Command;
    use std::time::{Duration, Instant};

    // SAFETY: geteuid(2) cannot fail and touches no memory.
    if unsafe { libc::geteuid() } == 0 {
        // Run as root, a process that is dumpable has its /proc files owned by root as well.
        eprintln!("skipped: under root the owner of /proc/<pid> says nothing about the mark");
        return;
    }
    let own = core_limits(&std::fs::read_to_string("/proc/self/limits").expect("own limits"))
        .expect("this test's core limit");

    let dir = tempfile::tempdir().expect("tempdir");
    let config = dir.path().join("supervisor.toml");
    std::fs::write(
        &config,
        // Port 1 answers nothing, so the Client stays in its reconnect loop for the whole test.
        format!(
            "endpoint = \"ws://127.0.0.1:1/v1/opamp\"\nstate_dir = {:?}\n{}",
            dir.path().join("state").to_string_lossy(),
            common::client_identity(dir.path())
        ),
    )
    .expect("write config");
    let mut child = common::ClientUnderTest::spawn(
        Command::new(env!("CARGO_BIN_EXE_supervisor"))
            .arg("run")
            .arg("--config")
            .arg(&config),
        &dir.path().join("client.log"),
    );
    let proc_dir = std::path::PathBuf::from(format!("/proc/{}", child.id()));

    // Between fork and exec the child is a copy of this test, with this test's limits: what the
    // program sets shows once it runs. A soft limit of 0 alone says nothing, since it may be the
    // one this test started with, so the wait is for both marks: the dumpable mark, which `main`
    // sets first, and the limit.
    let deadline = Instant::now() + Duration::from_secs(20);
    let (limits, status_owner) = loop {
        let limits = std::fs::read_to_string(proc_dir.join("limits"))
            .ok()
            .and_then(|limits| core_limits(&limits));
        let status_owner = std::fs::metadata(proc_dir.join("status")).map(|m| m.uid());
        let marked = status_owner.as_ref().is_ok_and(|owner| *owner == 0)
            && limits.as_ref().is_some_and(|(soft, _)| soft == "0");
        if marked || Instant::now() > deadline {
            break (limits, status_owner);
        }
        // timed: the poll of a file another process changes, which no event announces.
        std::thread::sleep(Duration::from_millis(20));
    };
    let _ = child.kill();
    let _ = child.wait();

    assert_eq!(
        limits,
        Some(("0".to_string(), own.1)),
        "the soft core limit is zero, the hard one as found"
    );
    assert_eq!(
        status_owner.expect("the Client's status"),
        0,
        "the Client's /proc files belong to root: it is not dumpable"
    );
}

/// The environment variable that turns [`marking_child`] into the child of
/// [`the_client_has_no_core_limit`].
#[cfg(target_os = "macos")]
const CHILD: &str = "FLEET_PROCESS_MARKS_CHILD";

/// A process of the Client on macOS has a soft core limit of zero, with the hard limit it was
/// started with (SEC-client-secrets-kept-close §8 and §10). The child sets the marks as `main`
/// does.
/// Verifies: SEC-client-secrets-kept-close
#[cfg(target_os = "macos")]
#[test]
fn the_client_has_no_core_limit() {
    let own = core_limit();
    let output = std::process::Command::new(std::env::current_exe().expect("this test"))
        .args([
            "--exact",
            // Named from the function, so a rename does not compile rather than run nothing.
            {
                let _ = marking_child;
                stringify!(marking_child)
            },
            "--nocapture",
        ])
        .env(CHILD, "1")
        .output()
        .expect("run the child");
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains(&format!("core limit 0 {}\n", own.rlim_max)),
        "{stdout}"
    );
}

/// Not a test of its own: the child [`the_client_has_no_core_limit`] runs, which sets the marks
/// and writes its core limit. Without the variable it does nothing.
#[cfg(target_os = "macos")]
#[test]
fn marking_child() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    fleet_agent::platform::process_marks::mark();
    let limit = core_limit();
    println!("core limit {} {}", limit.rlim_cur, limit.rlim_max);
}

/// This process's core limit.
#[cfg(target_os = "macos")]
fn core_limit() -> libc::rlimit {
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: getrlimit(2) writes the struct it is handed, which lives across the call.
    assert_eq!(
        unsafe { libc::getrlimit(libc::RLIMIT_CORE, &mut limit) },
        0,
        "getrlimit"
    );
    limit
}
