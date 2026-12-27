//! The Client's own log on disk, while it runs as a service (CLT-installed-service-and-layout).
//!
//! The Windows SCM discards a service's stderr, so a Client installed there had no readable log at
//! all; systemd and launchd do capture it, and the file is written on those platforms too so that
//! "where are the logs" has one answer everywhere — including in a container, where neither is
//! present. In the foreground nothing is written: somebody is reading stderr there.
//!
//! This is not the OTLP own-logs bridge (CLT-client-measures) under another name. That one needs a
//! Server that is already reachable, which is exactly what a bad `supervisor.toml`, an unusable
//! certificate, or a refused endpoint is not.
//!
//! **The destination is not known when logging starts.** `tracing` takes one subscriber per process
//! and `main` installs it before the command line is parsed, so the instance — and with it the
//! state directory — does not exist yet. Rather than a second reloadable layer, the file layer is
//! installed from the start with [`LogFile`] as its writer, which discards everything until
//! [`open`] hands it somewhere to write. Events logged before that still reach stderr.
//!
//! **The file is bounded by days, by its own size and by the size of all files**
//! (CLT-installed-service-and-layout §20). `tracing-appender` rotates by time alone, so the file
//! itself is [`CappedFile`], a writer of the Client's own behind `tracing-appender`'s non-blocking
//! writer. A Client in an error loop logs on every attempt, and a day bounded by time alone could
//! fill the disk of its log directory.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use tracing_appender::non_blocking::{NonBlocking, WorkerGuard};
use tracing_subscriber::fmt::writer::{EitherWriter, MakeWriter};

/// The base name of the log file; the writer appends the date and, past the first, the part.
const FILE_STEM: &str = "supervisor";
const FILE_SUFFIX: &str = "log";

/// The open file, once there is one. Set at most once per process.
static FILE: OnceLock<NonBlocking> = OnceLock::new();

/// The non-blocking writer's worker lives as long as the process: dropping this guard flushes and
/// stops it, so it is parked here rather than returned to a caller who would have to hold it. The
/// panic hook takes it and drops it, the one flush the writer offers ([`install_panic_hook`]).
static GUARD: Mutex<Option<WorkerGuard>> = Mutex::new(None);

/// The state directory once a run knows it, where the panic hook records a panic
/// (CLT-panic-logged-ended-reported §3). Set at most once per process.
static STATE_DIR: OnceLock<PathBuf> = OnceLock::new();

/// The name of the record of the last panic in the state directory.
pub const LAST_PANIC_FILE: &str = "last-panic.json";

/// The bytes of a panic's message the record keeps (CLT-panic-logged-ended-reported §3).
pub const LAST_PANIC_MESSAGE_BYTES: usize = 256;

/// The exit code of a process the panic hook ends: the code the Rust runtime uses when the main
/// thread panics (CLT-panic-logged-ended-reported §4).
pub const EXIT_PANIC: i32 = 101;

/// The `fmt` layer's writer: the log file once [`open`] succeeded, and a sink until then.
///
/// A sink rather than an error, because this writer is consulted for every event from the first
/// line of `main` — long before there is an instance, a configuration, or a directory to write in.
pub struct LogFile;

impl<'a> MakeWriter<'a> for LogFile {
    type Writer = EitherWriter<NonBlocking, std::io::Sink>;

    fn make_writer(&'a self) -> Self::Writer {
        match FILE.get() {
            Some(file) => EitherWriter::A(file.clone()),
            None => EitherWriter::B(std::io::sink()),
        }
    }
}

/// The bounds of the log (CLT-installed-service-and-layout §20), as `[logging]` gives them.
///
/// `ClientConfig` refuses a zero in any of them and a total below a file at load, so each is a
/// bound the caller cannot escape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bounds {
    /// The days kept, the current one included; a day's parts count as one day.
    pub keep_days: usize,
    /// The size at which a day's file goes on in its next part.
    pub max_file_bytes: u64,
    /// The size of all the Client's log files beyond which the oldest are deleted.
    pub max_total_bytes: u64,
}

/// Starts writing the log file in `dir`, within `bounds`.
///
/// Returns the directory in use, for the one line that tells an operator where to look. Calling it
/// a second time is a no-op: one process writes one log.
///
/// The bounds are ones the caller cannot escape — `ClientConfig` refuses `0` at load rather than
/// reading it as "keep everything", which is the setting that fills a disk on a host nobody
/// watches.
///
/// With `private`, the directory and the Client's log files in it are kept the Client's alone
/// ([`keep_private`]); without, the directory is only created where it is missing.
pub fn open(dir: &Path, bounds: Bounds, private: bool) -> Result<PathBuf, String> {
    if FILE.get().is_some() {
        return Ok(dir.to_path_buf());
    }
    prepare(dir, private)
        .map_err(|e| format!("cannot create the log directory {}: {e}", dir.display()))?;
    let capped = CappedFile::open(dir, bounds, &today())
        .map_err(|e| format!("cannot open the log file in {}: {e}", dir.display()))?;
    let (file, guard) = tracing_appender::non_blocking(capped);
    let _ = FILE.set(file);
    *GUARD.lock().unwrap_or_else(PoisonError::into_inner) = Some(guard);
    Ok(dir.to_path_buf())
}

/// The log file of one process: a day's file, split into numbered parts at
/// [`Bounds::max_file_bytes`], with the oldest files deleted beyond [`Bounds::keep_days`] and
/// [`Bounds::max_total_bytes`] (CLT-installed-service-and-layout §20).
///
/// A day's first part is `supervisor.<date>.log`, the name `tracing-appender` gave it, so the
/// files of an earlier version count as well; the next are `supervisor.<date>.<n>.log`, with `n`
/// counting from 1. The date is UTC's, as `tracing-appender`'s was.
///
/// The bounds are applied whenever a part is opened: at the start, at a new day and at a full
/// part. Between two openings the files hold at most the total plus one part. Only the Client's
/// own log files count and are deleted; another file in the directory is left as it is.
struct CappedFile {
    dir: PathBuf,
    bounds: Bounds,
    part: Part,
    /// Where a failed opening or write of a part is said: stderr, outside `tracing`, which would
    /// hand the line back to this writer.
    stderr: Box<dyn Write + Send>,
    /// Whether the last opening or write of a part failed. Only the first failure of a streak is
    /// said.
    failing: bool,
}

/// The part being written: its day and number, the open file and its size.
struct Part {
    day: String,
    n: u32,
    file: Box<dyn Write + Send>,
    size: u64,
}

/// One of the Client's log files in the directory.
#[derive(Debug)]
struct LogPart {
    day: String,
    n: u32,
    size: u64,
}

impl CappedFile {
    /// Opens `day`'s last part in `dir`, or its first, and applies the bounds.
    fn open(dir: &Path, bounds: Bounds, day: &str) -> std::io::Result<Self> {
        Ok(CappedFile {
            dir: dir.to_path_buf(),
            bounds,
            part: last_part(dir, &bounds, day)?,
            stderr: Box::new(std::io::stderr()),
            failing: false,
        })
    }

    /// Writes `buf` whole into `day`'s file, after opening the next part where the current one is
    /// of another day or `buf` would take it past its cap. An empty part takes `buf` whatever its
    /// size, so that one line longer than the cap is written rather than lost.
    ///
    /// A part that cannot be opened loses `buf`, and so does a write that fails, as on a full disk
    /// (CLT-installed-service-and-layout §21). The first failure of a streak is said on stderr,
    /// naming the directory and the error; a write that succeeds ends the streak.
    fn write_on(&mut self, day: &str, buf: &[u8]) -> std::io::Result<()> {
        let full = self.part.size > 0
            && self.part.size.saturating_add(buf.len() as u64) > self.bounds.max_file_bytes;
        let next = if self.part.day != day {
            Some(last_part(&self.dir, &self.bounds, day))
        } else if full {
            Some(open_part(&self.dir, &self.bounds, day, self.part.n + 1))
        } else {
            None
        };
        match next {
            Some(Ok(part)) => self.part = part,
            Some(Err(e)) => return Err(self.failed("open a new log part", e)),
            None => {}
        }
        if let Err(e) = self.part.file.write_all(buf) {
            return Err(self.failed("write the log", e));
        }
        self.part.size += buf.len() as u64;
        self.failing = false;
        Ok(())
    }

    /// Says `e` on stderr where it begins a streak of failures, and hands it back.
    fn failed(&mut self, what: &str, e: std::io::Error) -> std::io::Error {
        if !self.failing {
            self.failing = true;
            let _ = writeln!(self.stderr, "cannot {what} in {}: {e}", self.dir.display());
        }
        e
    }
}

impl Write for CappedFile {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.write_on(&today(), buf)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.part.file.flush()
    }
}

/// Opens `day`'s last part in `dir`, or its first, and applies the bounds.
fn last_part(dir: &Path, bounds: &Bounds, day: &str) -> std::io::Result<Part> {
    let n = log_parts(dir)?
        .iter()
        .filter(|part| part.day == day)
        .map(|part| part.n)
        .max()
        .unwrap_or(0);
    open_part(dir, bounds, day, n)
}

/// Opens part `n` of `day` in `dir` for appending, then deletes the files the bounds no longer
/// hold, never this part.
fn open_part(dir: &Path, bounds: &Bounds, day: &str, n: u32) -> std::io::Result<Part> {
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(part_name(day, n)))?;
    let size = file.metadata()?.len();
    prune(dir, bounds, day, n)?;
    Ok(Part {
        day: day.to_string(),
        n,
        file: Box::new(file),
        size,
    })
}

/// Deletes the Client's log files beyond the bounds, never part `n` of `day`, the one being
/// written:
///
/// - every file of a day older than the newest [`Bounds::keep_days`] days, the current one
///   included;
/// - then the oldest files, by day and part, while all files exceed [`Bounds::max_total_bytes`].
///
/// A file that cannot be deleted is left; the next part tries again.
fn prune(dir: &Path, bounds: &Bounds, day: &str, n: u32) -> std::io::Result<()> {
    let mut parts = log_parts(dir)?;
    let mut days: Vec<&str> = parts.iter().map(|part| part.day.as_str()).collect();
    days.push(day);
    days.sort_unstable_by(|a, b| b.cmp(a));
    days.dedup();
    let oldest_kept = days[days.len().min(bounds.keep_days.max(1)) - 1].to_string();
    let current = |part: &LogPart| part.day == day && part.n == n;
    let mut total: u64 = parts.iter().map(|part| part.size).sum();
    parts.retain(|part| {
        if current(part) || part.day >= oldest_kept {
            return true;
        }
        if std::fs::remove_file(dir.join(part_name(&part.day, part.n))).is_ok() {
            total -= part.size;
        }
        false
    });
    for part in parts.iter().filter(|part| !current(part)) {
        if total <= bounds.max_total_bytes {
            break;
        }
        if std::fs::remove_file(dir.join(part_name(&part.day, part.n))).is_ok() {
            total -= part.size;
        }
    }
    Ok(())
}

/// The Client's log files in `dir`, oldest first by day and part: regular files named as
/// [`part_name`] names them.
fn log_parts(dir: &Path) -> std::io::Result<Vec<LogPart>> {
    let mut parts = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let Some((day, n)) = entry.file_name().to_str().and_then(parse_part_name) else {
            continue;
        };
        // Not `entry.metadata()`: on Windows that is the directory's cached entry, whose size lags
        // behind a file still open for writing, such as the part just closed by a new one.
        let meta = std::fs::symlink_metadata(entry.path())?;
        if meta.is_file() {
            parts.push(LogPart {
                day,
                n,
                size: meta.len(),
            });
        }
    }
    parts.sort_by(|a, b| (&a.day, a.n).cmp(&(&b.day, b.n)));
    Ok(parts)
}

/// The file name of part `n` of `day`: `supervisor.<date>.log` for the first, part 0, and
/// `supervisor.<date>.<n>.log` for the next.
fn part_name(day: &str, n: u32) -> String {
    match n {
        0 => format!("{FILE_STEM}.{day}.{FILE_SUFFIX}"),
        n => format!("{FILE_STEM}.{day}.{n}.{FILE_SUFFIX}"),
    }
}

/// The day and part a file name of [`part_name`] carries, or `None` for any other name.
fn parse_part_name(name: &str) -> Option<(String, u32)> {
    let rest = name
        .strip_prefix(&format!("{FILE_STEM}."))?
        .strip_suffix(&format!(".{FILE_SUFFIX}"))?;
    let (day, n) = match rest.split_once('.') {
        None => (rest, 0),
        Some((day, n)) => (day, n.parse().ok().filter(|&n| n > 0)?),
    };
    let is_day = day.len() == 10
        && day.bytes().enumerate().all(|(i, b)| {
            if i == 4 || i == 7 {
                b == b'-'
            } else {
                b.is_ascii_digit()
            }
        });
    (is_day && part_name(day, n) == name).then(|| (day.to_string(), n))
}

/// Today's date in UTC, `YYYY-MM-DD`, the day of the file being written.
fn today() -> String {
    let date = time::OffsetDateTime::now_utc().date();
    format!(
        "{:04}-{:02}-{:02}",
        date.year(),
        u8::from(date.month()),
        date.day()
    )
}

/// Creates the log directory: with `private`, kept the Client's alone ([`keep_private`]); without,
/// only created where it is missing, and what it holds left as it is.
fn prepare(dir: &Path, private: bool) -> std::io::Result<()> {
    if private {
        keep_private(dir)
    } else {
        std::fs::create_dir_all(dir)
    }
}

/// Creates the log directory owner-only, `0700`, and narrows one that exists, with the Client's
/// log files already in it, to the Client alone: `0700` and `0600`
/// (CLT-service-accounts-sysusers-network §21). For a log
/// directory beneath a state directory that the process account's group passes through, which
/// [`is_private`] decides: the log is never among what that group reads. The writer creates each
/// part at the umask; the directory is what keeps it.
///
/// Only a regular file the Client owns, with one name, and named as the writer names its files
/// is narrowed; anything else there is left as it is.
fn keep_private(dir: &Path) -> std::io::Result<()> {
    crate::platform::storage::private_dir(dir)?;
    #[cfg(unix)]
    for entry in std::fs::read_dir(dir)? {
        use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _, PermissionsExt as _};
        let entry = entry?;
        let name = entry.file_name();
        if !name.to_string_lossy().starts_with(&format!("{FILE_STEM}."))
            || !entry.file_type()?.is_file()
        {
            continue;
        }
        let Ok(file) = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(entry.path())
        else {
            continue;
        };
        let meta = file.metadata()?;
        // SAFETY: geteuid(2) cannot fail and touches no memory.
        let own = meta.uid() == unsafe { libc::geteuid() };
        if own && meta.is_file() && meta.nlink() == 1 && meta.mode() & 0o077 != 0 {
            file.set_permissions(std::fs::Permissions::from_mode(meta.mode() & 0o700))?;
        }
    }
    Ok(())
}

/// Whether the log directory `dir` is kept the Client's alone ([`keep_private`]): where a process
/// account is registered and `dir` lies beneath the state directory `state_dir`, which its group
/// passes through. A directory an operator chose elsewhere is the operator's, and is left as it is.
///
/// # Errors
/// Where a process account is registered, refuses a `dir` that narrowing would take from the
/// process account's group, or that would put the log where that group reads or writes: one
/// named with `..`, the state directory itself, the Supervisors' root `supervisors_root` or one
/// it lies beneath, and the directory of one of `supervisors` or one beneath it
/// (CLT-service-accounts-sysusers-network §21). Another directory beneath the Supervisors' root is
/// not refused: `<state_dir>/logs`, the
/// default, lies there where the Supervisors' root is the state directory itself.
pub fn is_private(
    dir: &Path,
    state_dir: &Path,
    supervisors_root: &Path,
    supervisors: &[&str],
    process_account: bool,
) -> Result<bool, String> {
    if !process_account {
        return Ok(false);
    }
    let refused = |why: &str| {
        Err(format!(
            "the log directory {} {why}, which the process account's group passes through or \
             writes; name another [logging] dir",
            dir.display()
        ))
    };
    if dir
        .components()
        .any(|component| component == std::path::Component::ParentDir)
    {
        return refused("is named with '..', and may be the state directory or above it");
    }
    if dir == state_dir {
        return refused("is the state directory");
    }
    if supervisors_root.starts_with(dir) {
        return refused("is the Supervisors' root or holds it");
    }
    let supervisor = dir
        .strip_prefix(supervisors_root)
        .ok()
        .and_then(|beneath| beneath.components().next())
        .and_then(|first| first.as_os_str().to_str())
        .filter(|first| supervisors.contains(first));
    if let Some(supervisor) = supervisor {
        return refused(&format!(
            "is the directory of the Supervisor {supervisor} or lies beneath it"
        ));
    }
    Ok(dir.starts_with(state_dir))
}

/// Installs the panic hook of every process of the Client (CLT-panic-logged-ended-reported): a
/// panic on any thread, the runtime's workers included, is written with its message, its place and
/// its thread, and ends the process with [`EXIT_PANIC`]. The service manager restarts the Client
/// then, as after any failure exit, and a run on probation counts as a failed attempt. A Client
/// that ran on without the task that panicked would be worse than one that restarts.
///
/// The hook writes the panic to stderr as Rust's own hook does, and to the log file once [`open`]
/// opened one. Once [`record_panics_in`] named the state directory, it also records the panic
/// there in [`LAST_PANIC_FILE`], for the next run to report (CLT-panic-logged-ended-reported). It
/// flushes the log file before the process ends: it drops the non-blocking
/// writer's guard, which waits for the worker to write what it holds.
///
/// `main` calls this first, before it parses its command line.
pub fn install_panic_hook() {
    let to_stderr = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        to_stderr(info);
        if let Some(file) = FILE.get() {
            use std::io::Write as _;
            let _ = file.clone().write_all(panic_line(info).as_bytes());
        }
        if let Some(dir) = STATE_DIR.get() {
            // A failed write is let go: the process ends with 101 all the same.
            let _ = LastPanic::of(info).write(dir);
        }
        drop(GUARD.lock().unwrap_or_else(PoisonError::into_inner).take());
        std::process::exit(EXIT_PANIC);
    }));
}

/// Names the state directory the panic hook records a panic in from now on
/// (CLT-panic-logged-ended-reported §3). The first call wins: one process has one state directory.
pub fn record_panics_in(state_dir: &Path) {
    let _ = STATE_DIR.set(state_dir.to_path_buf());
}

/// The record of the last panic, `last-panic.json` in the state directory
/// (CLT-panic-logged-ended-reported): what the hook wrote, and whether a run has counted it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LastPanic {
    /// When the panic happened, in UTC, as `YYYY-MM-DDTHH:MM:SSZ`.
    pub time: String,
    /// The version that panicked.
    pub version: String,
    /// The file, line and column of the panic.
    pub place: String,
    /// The thread that panicked.
    pub thread: String,
    /// The panic's message, cut at [`LAST_PANIC_MESSAGE_BYTES`].
    pub message: String,
    /// Whether a run has counted the panic already.
    #[serde(default)]
    pub counted: bool,
}

impl LastPanic {
    /// The record of the panic `info` describes, in the running version.
    fn of(info: &std::panic::PanicHookInfo<'_>) -> Self {
        let message = info.payload_as_str().unwrap_or("a panic without a message");
        LastPanic {
            time: now_utc(),
            version: fleet_core::version::current().to_string(),
            place: info
                .location()
                .map_or_else(|| "an unknown place".to_string(), ToString::to_string),
            thread: std::thread::current()
                .name()
                .unwrap_or("<unnamed>")
                .to_string(),
            message: cut(message, LAST_PANIC_MESSAGE_BYTES).to_string(),
            counted: false,
        }
    }

    /// The record in `state_dir`, if there is one that reads. It is read without following a
    /// link and within [`hivevm_nofollow::MAX_READ_BYTES`]. A record that does not read, a
    /// link at its name included, is warned about and removed: it would otherwise stay for good.
    pub fn read(state_dir: &Path) -> Option<Self> {
        let path = state_dir.join(LAST_PANIC_FILE);
        let read = hivevm_nofollow::read(&path, hivevm_nofollow::MAX_READ_BYTES)
            .map_err(std::io::Error::from)
            .and_then(|bytes| serde_json::from_slice(&bytes).map_err(std::io::Error::other));
        match read {
            Ok(record) => Some(record),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => {
                tracing::warn!(
                    file = %path.display(), error = %e,
                    "the record of an earlier panic is unreadable; removing it"
                );
                if let Err(e) = Self::remove(state_dir) {
                    tracing::warn!(error = %e, "cannot remove the unreadable record of a panic");
                }
                None
            }
        }
    }

    /// Writes the record into `state_dir`, replacing the one there: owner-only, as the Client's
    /// other private state (CLT-service-accounts-sysusers-network §21), to a temporary name renamed
    /// over it, and never through a link at the name. The panic hook calls it too, so it neither
    /// panics nor allocates more than the JSON and the names it writes.
    pub fn write(&self, state_dir: &Path) -> std::io::Result<()> {
        let json = serde_json::to_vec(self).map_err(std::io::Error::other)?;
        hivevm_nofollow::write(&state_dir.join(LAST_PANIC_FILE), &json, 0o600)
            .map_err(std::io::Error::from)
    }

    /// Removes the record from `state_dir`; a link at its name is removed as a link. A record
    /// that is gone already is no failure.
    pub fn remove(state_dir: &Path) -> std::io::Result<()> {
        let removed = hivevm_nofollow::held_parent(&state_dir.join(LAST_PANIC_FILE))
            .and_then(|(dir, name)| dir.remove(name));
        match removed {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }
}

/// `text` cut to at most `bytes` bytes, on a character's boundary.
pub(crate) fn cut(text: &str, bytes: usize) -> &str {
    if text.len() <= bytes {
        return text;
    }
    let mut end = bytes;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// The time now in UTC, `YYYY-MM-DDTHH:MM:SSZ`.
pub(crate) fn now_utc() -> String {
    let now = time::OffsetDateTime::now_utc();
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        now.year(),
        u8::from(now.month()),
        now.day(),
        now.hour(),
        now.minute(),
        now.second()
    )
}

/// The log file's line for a panic: its time, its level, the thread, the place and the message, as
/// the file's other lines are written.
fn panic_line(info: &std::panic::PanicHookInfo<'_>) -> String {
    use tracing_subscriber::fmt::time::FormatTime as _;
    let mut line = String::new();
    let _ = tracing_subscriber::fmt::time::SystemTime
        .format_time(&mut tracing_subscriber::fmt::format::Writer::new(&mut line));
    let thread = std::thread::current();
    let message = info.payload_as_str().unwrap_or("a panic without a message");
    let place = info
        .location()
        .map_or_else(|| "an unknown place".to_string(), ToString::to_string);
    line.push_str(&format!(
        " ERROR the Client panicked and ends with exit code {EXIT_PANIC}: thread '{}' panicked \
         at {place}: {message}\n",
        thread.name().unwrap_or("<unnamed>")
    ));
    line
}

/// Where the log goes for a given state directory, unless `[logging] dir` names somewhere else.
///
/// The state directory is the right home: it survives a self-update and `uninstall` deliberately
/// does not delete it (CLT-installed-service-and-layout), so a log explaining a failed install is
/// still there afterwards.
pub fn default_dir(state_dir: &Path) -> PathBuf {
    state_dir.join(DIR_NAME)
}

/// The name of the default log directory in the state directory ([`default_dir`]).
pub(crate) const DIR_NAME: &str = "logs";

/// The levels an offer may raise the log to (CLT-supervisor-set-and-log-level §36), exactly as
/// written.
pub const LEVELS: [&str; 5] = ["error", "warn", "info", "debug", "trace"];

/// The filter the process starts with: `RUST_LOG` where it parses, `info` otherwise. Returns the
/// filter and its directives, which [`RemoteLevel`] falls back to (CLT-supervisor-set-and-log-level
/// §38).
pub fn start_filter() -> (tracing_subscriber::EnvFilter, String) {
    use tracing_subscriber::EnvFilter;
    match EnvFilter::try_from_default_env() {
        Ok(filter) => {
            let directives = std::env::var(EnvFilter::DEFAULT_ENV).unwrap_or_default();
            (filter, directives)
        }
        Err(_) => (EnvFilter::new("info"), "info".to_string()),
    }
}

/// The log level the Server raised for a bounded time (CLT-supervisor-set-and-log-level).
///
/// It swaps the process's one filter, so the level applies to the log file and to standard error
/// alike. It never touches a file, and a new process starts without it.
#[derive(Clone)]
pub struct RemoteLevel(Arc<LevelState>);

/// Replaces the filter with the given directives.
type SetFilter = Box<dyn Fn(&str) -> Result<(), String> + Send + Sync>;

struct LevelState {
    set: SetFilter,
    /// The directives the process started with.
    start: String,
    /// The raised level and the timer that ends it, while one is raised.
    raised: Mutex<Option<Raised>>,
}

struct Raised {
    /// Tells the timer of this raise from the timer of a later one.
    id: u64,
    timer: tokio::task::AbortHandle,
}

static REMOTE_LEVEL: OnceLock<RemoteLevel> = OnceLock::new();

/// Keeps the reload handle of the process's filter, so that [`remote_level`] raises it. `main`
/// calls it once, with the directives of [`start_filter`].
pub fn hold_filter<S: 'static>(
    handle: tracing_subscriber::reload::Handle<tracing_subscriber::EnvFilter, S>,
    start: String,
) {
    let set = move |directives: &str| {
        handle
            .reload(tracing_subscriber::EnvFilter::new(directives))
            .map_err(|e| e.to_string())
    };
    let _ = REMOTE_LEVEL.set(RemoteLevel::new(set, start));
}

/// The process's [`RemoteLevel`]. Without [`hold_filter`], as in a test, it changes no filter.
pub fn remote_level() -> RemoteLevel {
    REMOTE_LEVEL
        .get_or_init(|| RemoteLevel::new(|_| Ok(()), "info".to_string()))
        .clone()
}

impl RemoteLevel {
    /// A level over the filter `set` replaces, which started as `start`.
    pub fn new(
        set: impl Fn(&str) -> Result<(), String> + Send + Sync + 'static,
        start: String,
    ) -> Self {
        RemoteLevel(Arc::new(LevelState {
            set: Box::new(set),
            start,
            raised: Mutex::new(None),
        }))
    }

    /// Applies the level of an applied offer (CLT-supervisor-set-and-log-level §37 and §38).
    ///
    /// - `Some(level)` raises the filter to `level` for `hold`, then falls back to the start
    ///   level. A raise replaces the one before it, and its time.
    /// - `None` falls back to the start level at once, when a level is raised.
    ///
    /// Each change is logged at `info`, with the level and the time left, and is on the audit
    /// record of `state_dir` (SEC-audit-records-chained §18). Needs a Tokio runtime for the
    /// timer.
    pub fn apply(&self, level: Option<&str>, hold: std::time::Duration, state_dir: &Path) {
        static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let mut raised = self.0.raised.lock().unwrap_or_else(PoisonError::into_inner);
        let was_raised = raised.take().map(|before| before.timer.abort()).is_some();
        let Some(level) = level else {
            if was_raised {
                self.fall_back("the last applied offer carries no level", state_dir);
            }
            return;
        };
        // Logged before the swap, so that a level below `info` still shows the change.
        tracing::info!(
            level,
            secs_left = hold.as_secs(),
            "the Server set the log level for a bounded time"
        );
        if let Err(error) = (self.0.set)(level) {
            tracing::warn!(error = %error, level, "cannot set the log level");
            return;
        }
        crate::observability::audit::record(
            state_dir,
            crate::observability::audit::Entry::new("log_level.raised", "raised")
                .text("level", level)
                .number("secs", hold.as_secs()),
        );
        let id = NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let this = self.clone();
        let state_dir = state_dir.to_path_buf();
        let timer = tokio::spawn(async move {
            tokio::time::sleep(hold).await;
            let mut raised = this.0.raised.lock().unwrap_or_else(PoisonError::into_inner);
            if raised.as_ref().is_some_and(|r| r.id == id) {
                *raised = None;
                this.fall_back("the time of the raised level ran out", &state_dir);
            }
        });
        *raised = Some(Raised {
            id,
            timer: timer.abort_handle(),
        });
    }

    /// Restores the start level and logs it, after the swap, so that the line shows. The caller
    /// holds the lock of `raised`, so that no raise slips in between.
    fn fall_back(&self, why: &str, state_dir: &Path) {
        if let Err(error) = (self.0.set)(&self.0.start) {
            tracing::warn!(error = %error, "cannot restore the start log level");
            return;
        }
        crate::observability::audit::record(
            state_dir,
            crate::observability::audit::Entry::new("log_level.fell_back", "fell_back")
                .text("level", &self.0.start)
                .text("reason", why),
        );
        tracing::info!(
            level = %self.0.start,
            secs_left = 0,
            "the log level is back at the start level: {why}"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A level the Server raises, and its fall back when the time runs out, are each on the audit
    /// record, with the level.
    /// Verifies: SEC-audit-records-chained
    #[tokio::test(start_paused = true)]
    async fn a_raised_level_and_its_fall_back_are_on_the_audit_record() {
        let state = tempfile::tempdir().expect("tempdir");
        let level = RemoteLevel::new(|_| Ok(()), "info".to_string());

        level.apply(
            Some("debug"),
            std::time::Duration::from_secs(60),
            state.path(),
        );
        tokio::time::sleep(std::time::Duration::from_secs(61)).await;

        let entries = crate::observability::audit::entries(state.path());
        let seen: Vec<(&str, &str)> = entries
            .iter()
            .map(|e| {
                (
                    e["event"].as_str().unwrap_or(""),
                    e["level"].as_str().unwrap_or(""),
                )
            })
            .collect();
        assert_eq!(
            seen,
            [
                ("log_level.raised", "debug"),
                ("log_level.fell_back", "info")
            ]
        );
        assert_eq!(entries[0]["secs"], 60);
    }

    /// A message is cut on a character's boundary, never inside one.
    #[test]
    fn a_message_is_cut_on_a_character_boundary() {
        assert_eq!(cut("short", 256), "short");
        assert_eq!(cut("abcé", 4), "abc");
        assert_eq!(cut("abcé", 5), "abcé");
    }

    /// A record of a panic, as the hook writes it.
    fn panic_record() -> LastPanic {
        LastPanic {
            time: "2026-11-30T08:15:00Z".to_string(),
            version: "1.0.0".to_string(),
            place: "src/engine.rs:42:7".to_string(),
            thread: "main".to_string(),
            message: "index out of bounds".to_string(),
            counted: false,
        }
    }

    /// The record of a panic is the Client's alone, `0600`, whatever the umask: the state
    /// directory is passed through by the process account's group where one is registered.
    /// Rewriting it to mark it counted keeps it so.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[cfg(unix)]
    #[test]
    fn the_record_of_a_panic_is_owner_only() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().expect("tempdir");
        let mode = || {
            std::fs::metadata(dir.path().join(LAST_PANIC_FILE))
                .expect("the record")
                .permissions()
                .mode()
                & 0o777
        };
        let mut record = panic_record();
        record.write(dir.path()).expect("write");
        assert_eq!(mode(), 0o600);
        record.counted = true;
        record.write(dir.path()).expect("mark");
        assert_eq!(mode(), 0o600);
        assert_eq!(LastPanic::read(dir.path()), Some(record));
    }

    /// A link at the record's name is never followed: a write replaces the link and leaves
    /// what it pointed at alone, and a read refuses it, says so and removes it.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[cfg(unix)]
    #[test]
    fn the_record_of_a_panic_follows_no_link() {
        let dir = tempfile::tempdir().expect("tempdir");
        let elsewhere = dir.path().join("elsewhere.json");
        let record = panic_record();
        std::fs::write(&elsewhere, serde_json::to_vec(&record).expect("json")).expect("target");
        let name = dir.path().join(LAST_PANIC_FILE);

        std::os::unix::fs::symlink(&elsewhere, &name).expect("link");
        assert_eq!(LastPanic::read(dir.path()), None, "a link is not read");
        assert!(name.symlink_metadata().is_err(), "and it is removed");

        std::os::unix::fs::symlink(&elsewhere, &name).expect("link");
        let mut counted = record.clone();
        counted.counted = true;
        counted.write(dir.path()).expect("write");
        assert!(!name.symlink_metadata().expect("record").is_symlink());
        assert_eq!(
            serde_json::from_slice::<LastPanic>(&std::fs::read(&elsewhere).expect("target"))
                .expect("json"),
            record,
            "what the link pointed at is untouched"
        );
    }

    /// A record that cannot be read is removed, so it does not stay for good: one that is no
    /// record, and one past the bound of a read, though it parses.
    /// Verifies: CLT-panic-logged-ended-reported
    #[test]
    fn an_unreadable_record_of_a_panic_is_removed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let name = dir.path().join(LAST_PANIC_FILE);
        std::fs::write(&name, b"{\"time\": \"2026-11-30T08").expect("torn");
        assert_eq!(LastPanic::read(dir.path()), None);
        assert!(!name.exists(), "the torn record is removed");

        let bound = usize::try_from(hivevm_nofollow::MAX_READ_BYTES).expect("bound");
        let mut padded = serde_json::to_vec(&panic_record()).expect("json");
        padded.resize(bound + 1, b' ');
        std::fs::write(&name, padded).expect("large");
        assert_eq!(LastPanic::read(dir.path()), None);
        assert!(!name.exists(), "the oversized record is removed");

        assert_eq!(LastPanic::read(dir.path()), None, "none is no failure");
    }

    /// Until a directory is named, the writer swallows everything rather than failing: it is
    /// consulted from the first line of `main`, before any instance exists.
    /// Verifies: CLT-installed-service-and-layout
    #[test]
    fn the_writer_discards_until_a_file_is_opened() {
        // `FILE` is process-global and another test may have opened it, so this asserts the
        // mapping rather than the global's state.
        let writer = LogFile.make_writer();
        match (FILE.get(), writer) {
            (None, EitherWriter::B(_)) | (Some(_), EitherWriter::A(_)) => {}
            _ => panic!("the writer must follow whether a file is open"),
        }
    }

    /// Verifies: CLT-installed-service-and-layout
    #[test]
    fn the_log_directory_hangs_off_the_state_directory() {
        assert_eq!(
            default_dir(Path::new("/var/lib/opamp/state")),
            Path::new("/var/lib/opamp/state/logs")
        );
    }

    /// Opening has to produce a writable file, named after the stem and the day, in a directory
    /// it creates; writing through the layer is covered by the integration test, which drives a
    /// real run.
    #[test]
    fn opening_creates_the_directory_and_a_writable_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let logs = dir.path().join("nested").join("logs");
        let used = open(&logs, BOUNDS, false).expect("open");
        assert_eq!(used, logs);
        assert!(logs.is_dir(), "the directory is created");

        let mut file = CappedFile::open(&logs, BOUNDS, &today()).expect("open");
        file.write_all(b"line\n").expect("write");
        file.flush().expect("flush");
        let name = format!("supervisor.{}.log", today());
        assert!(
            std::fs::read_to_string(logs.join(&name))
                .expect("the day's file")
                .ends_with("line\n"),
            "{name}"
        );
    }

    /// Bounds that no test reaches unless it means to.
    const BOUNDS: Bounds = Bounds {
        keep_days: 7,
        max_file_bytes: 1 << 20,
        max_total_bytes: 1 << 30,
    };

    /// The names of the Client's log files in `dir`, sorted.
    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .expect("read_dir")
            .map(|entry| {
                entry
                    .expect("entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        names.sort();
        names
    }

    /// A day's file that reaches `max_file_bytes` goes on in `supervisor.<date>.1.log`, then
    /// `.2.log`; a line is never split between two parts, and a restart writes on in the day's
    /// last part (CLT-installed-service-and-layout §20).
    /// Verifies: CLT-installed-service-and-layout
    #[test]
    fn a_file_that_reaches_its_cap_goes_on_in_a_numbered_part() {
        let dir = tempfile::tempdir().expect("tempdir");
        let bounds = Bounds {
            max_file_bytes: 10,
            ..BOUNDS
        };
        let day = "2026-11-29";
        let mut file = CappedFile::open(dir.path(), bounds, day).expect("open");
        file.write_on(day, b"0123456789").expect("write");
        file.write_on(day, b"abcd\n").expect("write");
        file.write_on(day, b"efgh\n").expect("write");
        file.write_on(day, b"ijk\n").expect("write");
        assert_eq!(
            names(dir.path()),
            [
                "supervisor.2026-11-29.1.log",
                "supervisor.2026-11-29.2.log",
                "supervisor.2026-11-29.log",
            ]
        );
        let read = |name: &str| std::fs::read_to_string(dir.path().join(name)).expect("read");
        assert_eq!(read("supervisor.2026-11-29.log"), "0123456789");
        assert_eq!(read("supervisor.2026-11-29.1.log"), "abcd\nefgh\n");
        assert_eq!(read("supervisor.2026-11-29.2.log"), "ijk\n");

        drop(file);
        let mut file = CappedFile::open(dir.path(), bounds, day).expect("reopen");
        file.write_on(day, b"l\n").expect("write");
        assert_eq!(read("supervisor.2026-11-29.2.log"), "ijk\nl\n");
        file.write_on("2026-11-30", b"m\n").expect("write");
        assert_eq!(
            read("supervisor.2026-11-30.log"),
            "m\n",
            "a new day starts at its first"
        );
    }

    /// What a writer under test says on stderr.
    #[derive(Clone, Default)]
    struct Said(Arc<Mutex<Vec<u8>>>);

    impl Write for Said {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Said {
        fn lines(&self) -> Vec<String> {
            let bytes = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            String::from_utf8_lossy(&bytes)
                .lines()
                .map(str::to_string)
                .collect()
        }
    }

    /// A part that cannot be opened, and a write that fails as on a full disk, are said on stderr
    /// once per streak of failures, naming the directory and the error. A write that succeeds
    /// ends the streak (CLT-installed-service-and-layout §21). A directory where the next part
    /// goes makes the opening fail on every platform; a writer that always fails stands in for
    /// the full disk.
    /// Verifies: CLT-installed-service-and-layout
    #[test]
    fn a_part_that_cannot_be_opened_is_said_once_per_streak_on_stderr() {
        let dir = tempfile::tempdir().expect("tempdir");
        let bounds = Bounds {
            max_file_bytes: 4,
            ..BOUNDS
        };
        let day = "2026-11-30";
        let said = Said::default();
        let mut file = CappedFile::open(dir.path(), bounds, day).expect("open");
        file.stderr = Box::new(said.clone());
        file.write_on(day, b"full").expect("write");

        let blocked = dir.path().join(part_name(day, 1));
        std::fs::create_dir(&blocked).expect("block the next part");
        assert!(file.write_on(day, b"lost").is_err(), "the part cannot open");
        assert!(file.write_on(day, b"lost").is_err(), "nor on the next line");
        let lines = said.lines();
        assert_eq!(lines.len(), 1, "one line for the streak: {lines:?}");
        let prefix = format!("cannot open a new log part in {}: ", dir.path().display());
        assert!(
            lines[0]
                .strip_prefix(&prefix)
                .is_some_and(|error| !error.is_empty()),
            "the line names the directory and the error: {lines:?}"
        );

        std::fs::remove_dir(&blocked).expect("unblock the next part");
        file.write_on(day, b"back").expect("the part opens again");
        std::fs::create_dir(dir.path().join(part_name(day, 2))).expect("block the part after it");
        assert!(file.write_on(day, b"lost").is_err(), "the part cannot open");
        assert_eq!(said.lines().len(), 2, "a new streak is said again");

        std::fs::remove_dir(dir.path().join(part_name(day, 2))).expect("unblock");
        file.write_on(day, b"back").expect("the part opens again");
        file.bounds.max_file_bytes = 1 << 20;
        file.part.file = Box::new(Full);
        assert!(file.write_on(day, b"x").is_err(), "the disk is full");
        assert!(file.write_on(day, b"x").is_err(), "and stays full");
        let lines = said.lines();
        assert_eq!(lines.len(), 3, "one line for the full disk: {lines:?}");
        assert_eq!(
            lines[2],
            format!(
                "cannot write the log in {}: {}",
                dir.path().display(),
                full_disk()
            )
        );
    }

    /// The error of a full disk.
    fn full_disk() -> std::io::Error {
        std::io::Error::new(std::io::ErrorKind::StorageFull, "no space left on device")
    }

    /// A part on a full disk: every write fails.
    struct Full;

    impl Write for Full {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(full_disk())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// When a part is opened and the Client's log files exceed `max_total_bytes`, the oldest are
    /// deleted, by day and part, until they fit; a file the writer did not name is neither
    /// counted nor deleted (CLT-installed-service-and-layout §20).
    /// Verifies: CLT-installed-service-and-layout
    #[test]
    fn the_oldest_files_are_deleted_beyond_the_total() {
        let dir = tempfile::tempdir().expect("tempdir");
        for name in [
            "supervisor.2026-11-26.log",
            "supervisor.2026-11-27.1.log",
            "supervisor.2026-11-27.log",
            "supervisor.2026-11-28.log",
            "other.log",
        ] {
            std::fs::write(dir.path().join(name), b"0123456789").expect("write");
        }
        let bounds = Bounds {
            max_file_bytes: 10,
            max_total_bytes: 25,
            ..BOUNDS
        };
        let day = "2026-11-29";
        let mut file = CappedFile::open(dir.path(), bounds, day).expect("open");
        assert_eq!(
            names(dir.path()),
            [
                "other.log",
                "supervisor.2026-11-27.1.log",
                "supervisor.2026-11-28.log",
                "supervisor.2026-11-29.log",
            ]
        );
        file.write_on(day, b"0123456789").expect("write");
        file.write_on(day, b"x").expect("write");
        assert_eq!(
            names(dir.path()),
            [
                "other.log",
                "supervisor.2026-11-28.log",
                "supervisor.2026-11-29.1.log",
                "supervisor.2026-11-29.log",
            ]
        );
    }

    /// The part being written is never deleted, not even one that alone exceeds
    /// `max_total_bytes`, as a day's file an earlier version wrote can
    /// (CLT-installed-service-and-layout §20).
    /// Verifies: CLT-installed-service-and-layout
    #[test]
    fn the_file_being_written_is_never_deleted() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("supervisor.2026-11-28.log"), b"01234").expect("write");
        std::fs::write(dir.path().join("supervisor.2026-11-29.log"), [b'x'; 30]).expect("write");
        let bounds = Bounds {
            max_file_bytes: 20,
            max_total_bytes: 20,
            ..BOUNDS
        };
        let day = "2026-11-29";
        let mut file = CappedFile::open(dir.path(), bounds, day).expect("open");
        assert_eq!(names(dir.path()), ["supervisor.2026-11-29.log"]);
        file.write_on(day, b"y").expect("write");
        assert_eq!(names(dir.path()), ["supervisor.2026-11-29.1.log"]);
    }

    /// The days kept count a day's parts as one day: opening a part deletes every part of a day
    /// older than the newest `keep_days`, the current day included
    /// (CLT-installed-service-and-layout §20).
    /// Verifies: CLT-installed-service-and-layout
    #[test]
    fn the_days_kept_count_a_days_parts_as_one() {
        let dir = tempfile::tempdir().expect("tempdir");
        for name in [
            "supervisor.2026-11-27.log",
            "supervisor.2026-11-27.1.log",
            "supervisor.2026-11-28.log",
            "supervisor.2026-11-28.1.log",
            "supervisor.2026-11-28.2.log",
        ] {
            std::fs::write(dir.path().join(name), b"line\n").expect("write");
        }
        let bounds = Bounds {
            keep_days: 2,
            ..BOUNDS
        };
        CappedFile::open(dir.path(), bounds, "2026-11-29").expect("open");
        assert_eq!(
            names(dir.path()),
            [
                "supervisor.2026-11-28.1.log",
                "supervisor.2026-11-28.2.log",
                "supervisor.2026-11-28.log",
                "supervisor.2026-11-29.log",
            ]
        );
    }

    /// Only the names the writer gives are its files: a part number of 0, with a leading zero or
    /// a date of another shape is another file.
    #[test]
    fn only_the_writers_names_are_its_files() {
        assert_eq!(
            parse_part_name("supervisor.2026-11-29.log"),
            Some(("2026-11-29".to_string(), 0))
        );
        assert_eq!(
            parse_part_name("supervisor.2026-11-29.12.log"),
            Some(("2026-11-29".to_string(), 12))
        );
        for name in [
            "supervisor.2026-11-29.0.log",
            "supervisor.2026-11-29.01.log",
            "supervisor.2026-1-29.log",
            "supervisor.2026-11-29.log.gz",
            "supervisor.log",
            "other.2026-11-29.log",
        ] {
            assert_eq!(parse_part_name(name), None, "{name}");
        }
    }

    /// The log is the Client's alone (CLT-service-accounts-sysusers-network §21) where a process
    /// account passes through
    /// the state directory it lies in: its directory is made `0700`, and one that exists — made at
    /// the umask by an earlier version — is narrowed to `0700` with the Client's log files in it
    /// `0600`. A file there that the writer did not name is left as it is.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[cfg(unix)]
    #[test]
    fn the_log_directory_and_its_files_are_the_clients_alone() {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = |p: &Path| std::fs::metadata(p).expect("metadata").permissions().mode() & 0o7777;
        let dir = tempfile::tempdir().expect("tempdir");

        let fresh = dir.path().join("fresh").join("logs");
        prepare(&fresh, true).expect("created");
        assert_eq!(mode(&fresh), 0o700);

        let earlier = dir.path().join("earlier");
        std::fs::create_dir(&earlier).expect("mkdir");
        std::fs::set_permissions(&earlier, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        let log = earlier.join("supervisor.2026-10-21.log");
        std::fs::write(&log, b"line\n").expect("write");
        std::fs::set_permissions(&log, std::fs::Permissions::from_mode(0o644)).expect("chmod");
        let other = earlier.join("other.log");
        std::fs::write(&other, b"line\n").expect("write");
        std::fs::set_permissions(&other, std::fs::Permissions::from_mode(0o644)).expect("chmod");
        prepare(&earlier, true).expect("narrowed");
        assert_eq!(mode(&earlier), 0o700);
        assert_eq!(mode(&log), 0o600);
        assert_eq!(mode(&other), 0o644, "not the writer's");
    }

    /// Where a process account is registered, a log directory narrowing would take from its group
    /// is refused: the state directory itself, the Supervisors' root or a directory above it, a
    /// Supervisor's directory or one beneath it, and a path that reaches any of them through `..`.
    /// A real subdirectory of the state directory is narrowed, and so is one beside a Supervisors'
    /// root the operator moved out of it (CLT-service-accounts-sysusers-network §21).
    /// Verifies: CLT-service-accounts-sysusers-network
    #[test]
    fn a_log_directory_the_process_accounts_group_passes_through_is_refused() {
        let state = Path::new("/var/lib/opamp-fleet/state");
        let supervisors = state.join("supervisors");
        for dir in [
            state.to_path_buf(),
            supervisors.clone(),
            supervisors.join("agent"),
            supervisors.join("agent").join("logs"),
            state.join("logs").join("..").join("x"),
            state.join("..").join("x"),
        ] {
            assert!(
                is_private(&dir, state, &supervisors, &["agent"], true).is_err(),
                "{}",
                dir.display()
            );
            assert_eq!(
                is_private(&dir, state, &supervisors, &["agent"], false),
                Ok(false)
            );
        }
        let moved = Path::new("/srv/supervisors");
        assert!(is_private(Path::new("/srv"), state, moved, &["agent"], true).is_err());
        assert_eq!(
            is_private(&state.join("logs"), state, moved, &["agent"], true),
            Ok(true)
        );
        assert_eq!(
            is_private(
                &state.join("logs").join("client"),
                state,
                &supervisors,
                &["agent"],
                true
            ),
            Ok(true)
        );
    }

    /// Where the Supervisors' root is the state directory itself, the default log directory
    /// `<state_dir>/logs` is the Client's and narrowed, unless a Supervisor is named `logs`; a
    /// Supervisor's directory there is refused as anywhere
    /// (CLT-service-accounts-sysusers-network §21).
    /// Verifies: CLT-service-accounts-sysusers-network
    #[test]
    fn the_default_log_directory_is_kept_where_the_supervisors_root_is_the_state_directory() {
        let state = Path::new("/var/lib/opamp-fleet/state");
        assert_eq!(
            is_private(&default_dir(state), state, state, &["agent"], true),
            Ok(true)
        );
        assert!(is_private(&default_dir(state), state, state, &["logs"], true).is_err());
        assert!(is_private(&state.join("agent"), state, state, &["agent"], true).is_err());
    }

    /// A log directory is kept private only beneath the state directory and only where a process
    /// account is registered; otherwise — and in a directory the operator chose elsewhere, such
    /// as `/var/log` — the directory and what it holds stay as they are
    /// (CLT-service-accounts-sysusers-network §21).
    /// Verifies: CLT-service-accounts-sysusers-network
    #[cfg(unix)]
    #[test]
    fn a_log_directory_elsewhere_or_without_a_process_account_is_left_as_it_is() {
        use std::os::unix::fs::PermissionsExt as _;
        let state = Path::new("/var/lib/opamp-fleet/state");
        let supervisors = state.join("supervisors");
        assert_eq!(
            is_private(&default_dir(state), state, &supervisors, &["agent"], true),
            Ok(true)
        );
        assert_eq!(
            is_private(&default_dir(state), state, &supervisors, &["agent"], false),
            Ok(false)
        );
        assert_eq!(
            is_private(Path::new("/var/log"), state, &supervisors, &["agent"], true),
            Ok(false)
        );

        let mode = |p: &Path| std::fs::metadata(p).expect("metadata").permissions().mode() & 0o7777;
        let dir = tempfile::tempdir().expect("tempdir");
        let chosen = dir.path().join("log");
        std::fs::create_dir(&chosen).expect("mkdir");
        std::fs::set_permissions(&chosen, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        let foreign = chosen.join("syslog");
        let log = chosen.join("supervisor.2026-10-21.log");
        for file in [&foreign, &log] {
            std::fs::write(file, b"line\n").expect("write");
            std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o644)).expect("chmod");
        }
        prepare(&chosen, false).expect("left");
        assert_eq!(mode(&chosen), 0o755);
        assert_eq!(mode(&foreign), 0o644);
        assert_eq!(mode(&log), 0o644);
    }
}
