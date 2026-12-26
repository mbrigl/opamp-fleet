//! The marks every process of the Client sets on itself at its start, which keep its memory out of
//! core dumps and out of reach of its account's processes (SEC-client-secrets-kept-close).
//!
//! - On Linux the process is not dumpable: it writes no core dump, and no process of its account
//!   without `CAP_SYS_PTRACE` attaches to it or reads its memory under `/proc`.
//! - On Linux and macOS its soft core limit is zero. The hard limit stays as it was found, so that
//!   a Managed Process gets back the soft limit the Client found ([`keep_their_core_limit`]).
//!
//! `main` sets both right after the panic hook, before it parses the command line, for every
//! subcommand alike. A mark that fails is logged once the log is up ([`log_failures`]), and the
//! process runs on.

use std::sync::OnceLock;

/// The calls of [`mark`] that failed, each with its error, for [`log_failures`] to name.
static FAILED: OnceLock<Vec<String>> = OnceLock::new();

/// The core limit this process found at its start, before [`mark`] set the soft one to zero.
#[cfg(unix)]
static FOUND: OnceLock<libc::rlimit> = OnceLock::new();

/// Marks this process not dumpable on Linux and sets its soft core limit to zero on Linux and
/// macOS (SEC-client-secrets-kept-close §8 to §10). What fails is kept for [`log_failures`]: the
/// log is not up yet when `main` calls this. Nothing on Windows, which writes no dump of a service
/// unless an administrator turns it on.
pub fn mark() {
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut failed = Vec::new();
    #[cfg(target_os = "linux")]
    if let Err(e) = mark_not_dumpable() {
        failed.push(format!("prctl(PR_SET_DUMPABLE, 0): {e}"));
    }
    #[cfg(unix)]
    if let Err(e) = zero_the_core_limit() {
        failed.push(format!("setrlimit(RLIMIT_CORE) to a soft limit of 0: {e}"));
    }
    let _ = FAILED.set(failed);
}

/// Logs a warning for each mark that failed at the start (SEC-client-secrets-kept-close §11).
pub fn log_failures() {
    for call in FAILED.get().into_iter().flatten() {
        tracing::warn!(
            call = %call,
            "this process is not kept out of core dumps as it should be; running on"
        );
    }
}

/// Marks this process not dumpable (SEC-client-secrets-kept-close §9): no core dump, and no process
/// of its account without `CAP_SYS_PTRACE` attaches to it, reads or writes its memory, or takes its
/// descriptors, whatever `kernel.yama.ptrace_scope` says. The programs it starts are dumpable as
/// usual, since `execve(2)` resets the mark. The second service checks the mark before it listens
/// (CLT-service-accounts-sysusers-network §19).
#[cfg(target_os = "linux")]
fn mark_not_dumpable() -> std::io::Result<()> {
    // SAFETY: prctl(2) with an integer argument; no memory is touched.
    if unsafe { libc::prctl(libc::PR_SET_DUMPABLE, libc::c_ulong::from(0u8)) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// Sets the soft core limit to zero and leaves the hard one as found (SEC-client-secrets-kept-close
/// §10), keeping what it found for the programs this process starts.
#[cfg(unix)]
fn zero_the_core_limit() -> std::io::Result<()> {
    let found = core_limit()?;
    let _ = FOUND.set(found);
    let zero = libc::rlimit {
        rlim_cur: 0,
        rlim_max: found.rlim_max,
    };
    // SAFETY: setrlimit(2) reads the struct it is handed, which lives across the call.
    if unsafe { libc::setrlimit(libc::RLIMIT_CORE, &zero) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// This process's core limit.
#[cfg(unix)]
fn core_limit() -> std::io::Result<libc::rlimit> {
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: getrlimit(2) writes the struct it is handed, which lives across the call.
    if unsafe { libc::getrlimit(libc::RLIMIT_CORE, &mut limit) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(limit)
}

/// Starts the program of `command`, a Managed Process, with the soft core limit this process found
/// at its start rather than the zero [`mark`] set (SEC-client-secrets-kept-close §12). Nothing
/// where that limit was zero already or nothing was found: the program then inherits it as it is.
///
/// The limit is set between `fork` and `exec`, never above the hard limit. A call that fails there
/// leaves the program the zero limit and starts it all the same: a core limit is no reason to keep
/// a Managed Process from running.
#[cfg(unix)]
pub(crate) fn keep_their_core_limit(command: &mut tokio::process::Command) {
    let Some(soft) = FOUND
        .get()
        .map(|found| found.rlim_cur)
        .filter(|&soft| soft != 0)
    else {
        return;
    };
    // SAFETY: the closure runs in the child between fork and exec. It allocates nothing, takes no
    // lock, and calls only getrlimit(2) and setrlimit(2), which are async-signal-safe.
    unsafe {
        command.pre_exec(move || {
            if let Ok(mut limit) = core_limit() {
                limit.rlim_cur = soft.min(limit.rlim_max);
                // SAFETY: as in `zero_the_core_limit`.
                libc::setrlimit(libc::RLIMIT_CORE, &limit);
            }
            Ok(())
        });
    }
}

/// What `ulimit -c` of the platform's `/bin/sh` prints for a soft core limit of `bytes`. POSIX
/// counts it in blocks of 512 bytes, as Linux's shells do; the `/bin/sh` of macOS counts in KiB.
#[cfg(all(test, unix))]
pub(crate) fn ulimit_c_for_tests(bytes: libc::rlim_t) -> String {
    let block: libc::rlim_t = if cfg!(target_os = "macos") { 1024 } else { 512 };
    format!("{}\n", bytes / block)
}

/// Records, for the unit tests, a found soft core limit other than this process's own and other
/// than zero, and returns it: what a program the tests start must get back. The same value for
/// every test of the binary, since a process finds its limit once.
#[cfg(all(test, unix))]
pub(crate) fn found_for_tests() -> libc::rlim_t {
    const MIB: libc::rlim_t = 1024 * 1024;
    let found = FOUND.get_or_init(|| {
        let own = core_limit().expect("read this test's core limit");
        // A multiple of 1 KiB, so `ulimit -c` reads it whole in either unit a shell counts in.
        let soft = if own.rlim_cur == 3 * MIB {
            MIB
        } else {
            3 * MIB
        };
        let soft = soft.min(own.rlim_max - own.rlim_max % 1024);
        assert!(
            soft != 0 && soft != own.rlim_cur,
            "this host's core limits leave no other soft limit to restore: {} {}",
            own.rlim_cur,
            own.rlim_max
        );
        libc::rlimit {
            rlim_cur: soft,
            rlim_max: own.rlim_max,
        }
    });
    found.rlim_cur
}
