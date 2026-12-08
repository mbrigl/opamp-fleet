//! Ports for a Server binary a test starts, which binds them itself.

/// A loopback port for the Server under test to bind itself, nobody's at the moment.
///
/// A port handed out by binding port 0 and released goes back to the range the system assigns
/// every other bind to port 0 and every outgoing connection from, so a parallel test may hold it
/// by the time the Server binds it. These come from below that range on Linux, macOS and Windows,
/// which only an explicit bind takes. Each is handed out once per machine while its process runs:
/// a runner such as cargo-nextest runs a process per test, so a counter in one process is not
/// enough. The process reserves the port by an exclusive lock on a file of its own under the
/// system's temporary directory, one directory per user, which it holds until it ends, and the
/// operating system releases the lock then. fleet-agent's and fleet-server's tests share the
/// directory, as they share the range.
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
