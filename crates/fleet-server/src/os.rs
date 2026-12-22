//! The calls on the operating system a program of the Server makes itself, each in documented
//! `unsafe`: the library holds none. `server` and `server-ha` both compile this one file.

use fleet_server::clock::Elapsed;

/// The most malloc arenas the Server's process uses on glibc, unless `MALLOC_ARENA_MAX` names
/// another count.
///
/// glibc gives a thread that finds every arena in use an arena of its own, up to eight for each
/// CPU, and an arena keeps most of what is freed in it for its own later use. The Server's work
/// moves from thread to thread, the runtime's workers and the blocking pool that calls the store,
/// and a read of the whole fleet, as a rollout makes, allocates and frees on whichever thread runs
/// it. With an arena for each thread, an instance's resident memory grows with each such read on a
/// thread whose arena has not held one yet, long after the memory in use has levelled off: in the
/// G-20 load test, an instance with 205 MiB in use held 1.3 GiB after 15 minutes, and still grew.
/// With two arenas it no longer grows with each such read. What still grows under a steady fleet
/// is memory in use, to a bound: the database connections' buffers, at the size of the largest
/// statement each has sent. A presence batch is written in pieces of about 1 000 Agents, so that
/// bound no longer follows the Agents the instance holds; its size was not measured again.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
const MALLOC_ARENAS: libc::c_int = 2;

/// Caps glibc's malloc arenas at [`MALLOC_ARENAS`], unless the environment names a count in
/// `MALLOC_ARENA_MAX`, which glibc reads itself. Called first in `main`, before any other thread
/// starts, so that no thread holds an arena past the cap.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
pub fn cap_malloc_arenas() {
    if std::env::var_os("MALLOC_ARENA_MAX").is_some() {
        return;
    }
    // SAFETY: mallopt only sets a parameter of glibc's allocator; it is called before this
    // process starts a thread of its own.
    if unsafe { libc::mallopt(libc::M_ARENA_MAX, MALLOC_ARENAS) } != 1 {
        eprintln!("cannot cap the malloc arenas at {MALLOC_ARENAS}");
    }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
pub fn cap_malloc_arenas() {}

/// `CLOCK_BOOTTIME`, which counts the time the host was suspended, as the clock a lease and a sweep
/// measure on: on Linux, where the Server ships, once a first reading succeeds. A later reading
/// that fails reads as the end of time, so a lease measured on it lapses rather than holds.
#[cfg(target_os = "linux")]
pub fn since_boot() -> Option<Elapsed> {
    fn read() -> Option<std::time::Duration> {
        let mut now = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: clock_gettime writes only the timespec this function owns.
        let read = unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut now) };
        (read == 0).then(|| {
            std::time::Duration::new(
                u64::try_from(now.tv_sec).unwrap_or(0),
                u32::try_from(now.tv_nsec).unwrap_or(0),
            )
        })
    }
    read()?;
    Some(Elapsed::new(|| read().unwrap_or(std::time::Duration::MAX)))
}

/// Elsewhere the clock of `std::time::Instant`.
#[cfg(not(target_os = "linux"))]
pub fn since_boot() -> Option<Elapsed> {
    None
}

/// Switches the echo of the terminal on standard input off, until what it answers is dropped.
pub fn echo_off() -> Option<Box<dyn std::any::Any>> {
    EchoOff::new().map(|echo| Box::new(echo) as Box<dyn std::any::Any>)
}

/// Terminal echo switched off for as long as it lives.
struct EchoOff {
    #[cfg(unix)]
    saved: libc::termios,
}

impl EchoOff {
    #[cfg(unix)]
    fn new() -> Option<Self> {
        // SAFETY: tcgetattr/tcsetattr on standard input with a termios this function owns.
        unsafe {
            let mut saved: libc::termios = std::mem::zeroed();
            if libc::tcgetattr(libc::STDIN_FILENO, &mut saved) != 0 {
                return None;
            }
            let mut silent = saved;
            silent.c_lflag &= !libc::ECHO;
            (libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &silent) == 0)
                .then_some(EchoOff { saved })
        }
    }

    #[cfg(not(unix))]
    fn new() -> Option<Self> {
        None
    }
}

impl Drop for EchoOff {
    fn drop(&mut self) {
        #[cfg(unix)]
        // SAFETY: restores the termios read in `new`.
        unsafe {
            libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &self.saved);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    use std::sync::Arc;

    /// On glibc the Server's process allocates from at most [`MALLOC_ARENAS`] arenas, however many
    /// of its threads allocate at once. Run in a process of its own, which caps its arenas as
    /// `main` does, since the test harness's threads have arenas of their own by then.
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    #[test]
    fn the_process_allocates_from_a_capped_number_of_arenas() {
        const CHILD: &str = "FLEET_TEST_MALLOC_ARENAS_CHILD";
        // The path libtest knows this test by, from the code, so a move cannot leave a filter
        // that matches no test.
        let _ = the_process_allocates_from_a_capped_number_of_arenas;
        let name = format!(
            "{}::{}",
            module_path!().split_once("::").map_or("", |(_, path)| path),
            stringify!(the_process_allocates_from_a_capped_number_of_arenas)
        );
        if std::env::var_os(CHILD).is_some() {
            cap_malloc_arenas();
            let start = Arc::new(std::sync::Barrier::new(16));
            let threads: Vec<_> = (0..16)
                .map(|_| {
                    let start = start.clone();
                    std::thread::spawn(move || {
                        start.wait();
                        for _ in 0..2_000 {
                            let held: Vec<Vec<u8>> =
                                (0..64).map(|i| vec![0; 64 + i * 64]).collect();
                            std::hint::black_box(held);
                        }
                    })
                })
                .collect();
            for thread in threads {
                thread.join().expect("an allocating thread");
            }
            println!("malloc arenas: {}", malloc_arenas());
            return;
        }
        let child = std::process::Command::new(std::env::current_exe().expect("the test binary"))
            .args(["--exact", &name, "--nocapture", "--test-threads=1"])
            .env(CHILD, "1")
            .env_remove("MALLOC_ARENA_MAX")
            .output()
            .expect("run the test in a process of its own");
        let out = String::from_utf8_lossy(&child.stdout);
        assert!(child.status.success(), "{out}");
        let arenas: libc::c_int = out
            .lines()
            .find_map(|line| line.split("malloc arenas: ").nth(1))
            .unwrap_or_else(|| panic!("the arenas counted: {out}"))
            .trim()
            .parse()
            .expect("a count");
        assert!(
            (1..=MALLOC_ARENAS).contains(&arenas),
            "{arenas} arenas, at most {MALLOC_ARENAS}"
        );
    }

    /// How many arenas glibc's malloc has, as `malloc_info` lists them.
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    fn malloc_arenas() -> libc::c_int {
        let dir = tempfile::tempdir().expect("a directory");
        let path = dir.path().join("malloc-info.xml");
        let name = std::ffi::CString::new(path.to_str().expect("a path")).expect("a C path");
        // SAFETY: a file this function opens, writes through malloc_info and closes.
        unsafe {
            let file = libc::fopen(name.as_ptr(), c"w".as_ptr());
            assert!(!file.is_null(), "open {}", path.display());
            assert_eq!(libc::malloc_info(0, file), 0, "malloc_info");
            libc::fclose(file);
        }
        let info = std::fs::read_to_string(&path).expect("read malloc_info");
        libc::c_int::try_from(info.matches("<heap nr=").count()).expect("a count")
    }

    /// On Linux the lease's clock is `CLOCK_BOOTTIME`: it reads, it moves on as time passes, and it
    /// counts at least as much as the monotonic clock, which a suspend would leave behind.
    /// Verifies: SRV-instances-share-one-database
    #[cfg(target_os = "linux")]
    #[test]
    fn the_leases_clock_is_the_one_that_counts_a_suspend() {
        let clock = since_boot().expect("CLOCK_BOOTTIME reads");
        let (first, started) = (clock.now(), std::time::Instant::now());
        std::thread::sleep(std::time::Duration::from_millis(20));
        let (passed, monotonic) = (clock.now() - first, started.elapsed());
        assert!(passed >= std::time::Duration::from_millis(20), "{passed:?}");
        assert!(
            passed + std::time::Duration::from_millis(5) >= monotonic,
            "{passed:?}"
        );
        let boottime = || {
            let mut now = libc::timespec {
                tv_sec: 0,
                tv_nsec: 0,
            };
            // SAFETY: clock_gettime writes only the timespec this closure owns.
            assert_eq!(
                unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut now) },
                0
            );
            std::time::Duration::new(
                u64::try_from(now.tv_sec).expect("seconds"),
                u32::try_from(now.tv_nsec).expect("nanoseconds"),
            )
        };
        let (before, read, after) = (boottime(), clock.now(), boottime());
        assert!(
            before <= read && read <= after,
            "the clock reads CLOCK_BOOTTIME: {read:?}, not between {before:?} and {after:?}"
        );
    }
}
