//! Helpers the unit tests of this crate and of `fleet-server-ha` share: what they log, read back
//! from one global subscriber of the test process.
//!
//! A subscriber set for one test with `tracing::subscriber::with_default` misses lines another test
//! reached first on a thread with none: `tracing` caches whether a line is wanted when it is first
//! reached. The global one is wanted everywhere, so every line reaches it, whichever thread logs
//! it; a test tells its own lines apart by what they name.

use std::sync::{Arc, Mutex, OnceLock};

/// Every line logged since the first call, on any thread.
pub fn logged() -> &'static Mutex<Vec<u8>> {
    static LOG: OnceLock<Arc<Mutex<Vec<u8>>>> = OnceLock::new();
    LOG.get_or_init(|| {
        let log = Arc::new(Mutex::new(Vec::new()));
        let writer = log.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(move || LogBuffer(writer.clone()))
            .with_ansi(false)
            .finish();
        // Setting it asks every line reached before again whether it is wanted.
        let _ = tracing::subscriber::set_global_default(subscriber);
        log
    })
}

/// The lines logged so far that contain every one of `parts`.
pub fn lines_with(parts: &[&str]) -> Vec<String> {
    String::from_utf8_lossy(&logged().lock().expect("log"))
        .lines()
        .filter(|line| parts.iter().all(|part| line.contains(part)))
        .map(str::to_string)
        .collect()
}

/// The variable that names the file a test which skips for want of a store records itself in.
pub const SKIPPED_FILE: &str = "FLEET_TEST_SKIPPED";

/// Says why the running test skips, for want of the store `store` (`s3` or `postgres`), and
/// records it for the runner to count: where [`SKIPPED_FILE`] names a file, the line
/// `<store><TAB><test>` is appended to it. `scripts/check-rust.sh` prints how many skipped, and
/// `scripts/check-store.sh` fails naming each that skipped where a store is named. The test is
/// named by its thread, as the test harness names it.
pub fn skipped(store: &str, why: &str) {
    use std::io::Write as _;
    eprintln!("{why}");
    let Some(file) = std::env::var_os(SKIPPED_FILE) else {
        return;
    };
    let thread = std::thread::current();
    let line = format!("{store}\t{}\n", thread.name().unwrap_or("an unnamed test"));
    let recorded = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(&file)
        .and_then(|mut record| record.write_all(line.as_bytes()));
    if let Err(e) = recorded {
        eprintln!("cannot record the skip in {}: {e}", file.to_string_lossy());
    }
}

/// A `tracing` writer into a shared buffer.
struct LogBuffer(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for LogBuffer {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("log").extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// What the log writes, collected.
#[derive(Clone, Default)]
pub struct Collected(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Collected {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("log").extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Collected {
    /// The lines written so far.
    ///
    /// # Panics
    /// Panics when what was written is not UTF-8.
    #[must_use]
    pub fn lines(&self) -> Vec<String> {
        String::from_utf8(self.0.lock().expect("log").clone())
            .expect("utf-8")
            .lines()
            .map(str::to_string)
            .collect()
    }
}

/// ML-DSA-65 CAs, certificates and requests, shared with the integration tests
/// (SEC-post-quantum-hybrid §32). The one test build's `hivevm-pki` carries ML-DSA-65
/// (SEC-post-quantum-hybrid §6).
#[cfg(test)]
#[path = "../tests/support/ml_dsa.rs"]
pub(crate) mod ml_dsa_pki;

/// The path libtest knows the test `$name` of the calling module by, for a test that runs its own
/// binary again with `--exact`: the module's path without the crate's name, and the function's
/// name. Both follow the code, so a moved module or a renamed function cannot leave a filter that
/// matches no test, which a child then passes by running nothing; a renamed function does not
/// compile.
#[macro_export]
macro_rules! test_path {
    ($name:ident) => {{
        let _ = $name;
        format!(
            "{}::{}",
            module_path!().split_once("::").map_or("", |(_, path)| path),
            stringify!($name)
        )
    }};
}
pub use crate::test_path;
