//! The Client's record of its own security decisions (SEC-audit-records-chained).
//!
//! Each decision appends one JSON line to `<state dir>/audit/audit.<n>.jsonl`. The line names the
//! SHA-256 of the line before it as written, so an edited, removed or cut-off line shows when the
//! chain is walked ([`verify`], `supervisor audit verify`). A file past [`MAX_FILE_BYTES`] is
//! closed and the next entry starts the next file; the last [`KEEP_FILES`] files are kept, and the
//! removal of an older one is an entry of its own. A last line a crash cut short is kept, closed
//! with a newline, and named by the `audit.chain_broken` entry after it.
//!
//! The chain has no key, so the walk proves the record only up to its newest line. Removing the
//! newest entries or files, or the whole directory, is not detected: what is left is a whole
//! chain, and an empty record is a whole one too.
//!
//! Every file operation goes through a held directory and follows no link: the enrolment of
//! `service config` writes its entry as root into a directory the service's account owns
//! (CLT-service-accounts-sysusers-network §11). A write that fails is a warning, and the decision
//! stands ([`record`]).

use std::collections::HashMap;
use std::io::{self, Read as _, Seek as _, SeekFrom, Write as _};
use std::path::Path;
use std::sync::{Mutex, PoisonError};

use fleet_core::audit_chain::{
    check_repair, line_hash, read_again_on_break, Repair, RepairFault, GENESIS, READ_AGAIN_AFTER,
};
use hivevm_nofollow::{HeldDir, Kind};
use serde_json::{Map, Value};

/// The record's directory in the state directory.
pub const DIR: &str = "audit";

/// The size past which a file is closed and the next entry starts the next one.
pub const MAX_FILE_BYTES: u64 = 10 * 1024 * 1024;

/// How many files the record keeps.
pub const KEEP_FILES: usize = 10;

/// The most bytes a text field of an entry holds.
pub const TEXT_BYTES: usize = 256;

/// The Agent an entry concerns when it is the Client itself.
pub const CLIENT: &str = "client";

/// The tail of a file read to find where the record left off: far above any entry.
const TAIL_BYTES: u64 = 1024 * 1024;

/// One decision, as the caller states it. The writer adds `seq`, `time` and `prev`.
#[derive(Debug, Clone)]
pub struct Entry {
    event: &'static str,
    outcome: &'static str,
    agent: String,
    fields: Vec<(&'static str, Value)>,
}

impl Entry {
    /// A decision `event`, such as `package.refused`, with its `outcome`, about the Client itself.
    #[must_use]
    pub fn new(event: &'static str, outcome: &'static str) -> Self {
        Entry {
            event,
            outcome,
            agent: CLIENT.to_string(),
            fields: Vec::new(),
        }
    }

    /// The entry about the Supervisor `name` rather than the Client.
    #[must_use]
    pub fn agent(mut self, name: &str) -> Self {
        crate::observability::logging::cut(name, TEXT_BYTES).clone_into(&mut self.agent);
        self
    }

    /// Adds the text field `key`, cut at [`TEXT_BYTES`] on a character's boundary.
    #[must_use]
    pub fn text(mut self, key: &'static str, value: &str) -> Self {
        let value = crate::observability::logging::cut(value, TEXT_BYTES);
        self.fields.push((key, Value::from(value)));
        self
    }

    /// Adds the number field `key`.
    #[must_use]
    pub fn number(mut self, key: &'static str, value: u64) -> Self {
        self.fields.push((key, Value::from(value)));
        self
    }
}

/// The record of the state directory, as the port the Agents' decisions reach it through
/// (SEC-audit-records-chained §18).
#[derive(Debug, Clone)]
pub struct AuditFile {
    state_dir: std::path::PathBuf,
}

impl AuditFile {
    /// The record of `state_dir`.
    #[must_use]
    pub fn new(state_dir: &Path) -> Self {
        AuditFile {
            state_dir: state_dir.to_path_buf(),
        }
    }

    fn entry(event: &'static str, agent: Option<&str>) -> Entry {
        let entry = Entry::new(event, "refused");
        match agent {
            Some(name) => entry.agent(name),
            None => entry,
        }
    }
}

impl crate::supervisor::ports::AuditRecord for AuditFile {
    fn package_refused(
        &self,
        agent: Option<&str>,
        check: &str,
        package: &str,
        version: &str,
        reason: &str,
    ) {
        record(
            &self.state_dir,
            Self::entry("package.refused", agent)
                .text("check", check)
                .text("package", package)
                .text("version", version)
                .text("reason", reason),
        );
    }

    fn remote_config_refused(&self, agent: Option<&str>, hash: &[u8], reason: &str) {
        record(
            &self.state_dir,
            Self::entry("remote_config.refused", agent)
                .text("hash", &hex::encode(hash))
                .text("reason", reason),
        );
    }
}

/// The bounds of the record's files.
#[derive(Debug, Clone, Copy)]
struct Limits {
    max_file_bytes: u64,
    keep_files: usize,
}

const LIMITS: Limits = Limits {
    max_file_bytes: MAX_FILE_BYTES,
    keep_files: KEEP_FILES,
};

/// One writer at a time in this process: each reads where the record left off, then appends.
static WRITING: Mutex<()> = Mutex::new(());

/// Records `entry` in the record of the state directory `state_dir`. A failed write logs a
/// warning and returns all the same: the decision stands (SEC-audit-records-chained §23).
pub fn record(state_dir: &Path, entry: Entry) {
    write_or_warn(state_dir, LIMITS, Some(entry));
}

/// Takes the record up at the Client's start: a torn last line is closed and named by an
/// `audit.chain_broken` entry now (SEC-audit-records-chained §21). Nothing is written
/// otherwise.
pub fn open(state_dir: &Path) {
    write_or_warn(state_dir, LIMITS, None);
}

fn write_or_warn(state_dir: &Path, limits: Limits, entry: Option<Entry>) {
    let event = entry.as_ref().map_or("audit.open", |entry| entry.event);
    if let Err(e) = append(state_dir, limits, entry) {
        tracing::warn!(
            event,
            error = %e,
            dir = %state_dir.join(DIR).display(),
            "cannot write to the audit record; the decision stands"
        );
    }
}

/// The name of file `n` of the record.
fn file_name(n: u64) -> String {
    format!("audit.{n}.jsonl")
}

/// The name of the record's first file.
#[must_use]
pub fn first_file() -> String {
    file_name(1)
}

/// The number in a file name of the record, written in canonical decimal: no sign and no
/// leading zero, so no two names stand for one file.
fn number_of(name: &str) -> Option<u64> {
    let n = name
        .strip_prefix("audit.")?
        .strip_suffix(".jsonl")?
        .parse()
        .ok()?;
    (file_name(n) == name).then_some(n)
}

/// The numbers of the record's files in `dir`, oldest first.
fn files_in(dir: &HeldDir) -> io::Result<Vec<u64>> {
    let mut files: Vec<u64> = dir
        .list()?
        .into_iter()
        .filter(|(_, kind)| *kind == Kind::File)
        .filter_map(|(name, _)| number_of(&name))
        .collect();
    files.sort_unstable();
    Ok(files)
}

/// The `seq` of `line` when it is a whole entry: a JSON object with a number `seq` and a text
/// `prev`.
fn seq_of(line: &[u8]) -> Option<u64> {
    let value: Value = serde_json::from_slice(line).ok()?;
    value.get("prev")?.as_str()?;
    value.get("seq")?.as_u64()
}

/// The lines of `bytes`, without their newlines. A chunk that does not start at the start of its
/// file drops its first piece, which may be the end of a line.
fn lines_of(bytes: &[u8], from_start: bool) -> Vec<&[u8]> {
    let bytes = bytes.strip_suffix(b"\n").unwrap_or(bytes);
    if bytes.is_empty() {
        return Vec::new();
    }
    let mut lines: Vec<&[u8]> = bytes.split(|byte| *byte == b'\n').collect();
    if !from_start {
        lines.remove(0);
    }
    lines
}

/// The end of file `n`, and whether it reaches back to the start of the file. A missing file is
/// empty.
fn tail_of_file(dir: &HeldDir, n: u64) -> io::Result<(Vec<u8>, bool)> {
    let mut file = match dir.open_file(&file_name(n)) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok((Vec::new(), true)),
        Err(e) => return Err(e.into()),
    };
    let size = file.metadata()?.len();
    let mut start = size.saturating_sub(TAIL_BYTES);
    let mut bytes = Vec::new();
    file.seek(SeekFrom::Start(start))?;
    file.read_to_end(&mut bytes)?;
    if start > 0 && !bytes.contains(&b'\n') {
        // One line longer than the tail: only the whole file says where it starts.
        start = 0;
        bytes.clear();
        file.seek(SeekFrom::Start(0))?;
        file.read_to_end(&mut bytes)?;
    }
    Ok((bytes, start == 0))
}

/// Where the record left off.
struct Tail {
    /// The `seq` of the last whole entry; 0 for a record without one.
    seq: u64,
    /// The hash of the last line as it stands, whole or torn.
    prev: String,
    /// Whether the newest file ends without a newline.
    unterminated: bool,
    /// The hash of the last whole entry, when the last line is torn.
    torn: Option<String>,
}

/// Reads where the record of `files` in `dir` left off, from the end of the newest file that
/// holds a line. A record without one starts from [`GENESIS`].
fn tail_in(dir: &HeldDir, files: &[u64]) -> io::Result<Tail> {
    for (index, n) in files.iter().enumerate().rev() {
        let (bytes, from_start) = tail_of_file(dir, *n)?;
        let lines = lines_of(&bytes, from_start);
        let Some(last) = lines.last() else {
            continue;
        };
        let unterminated = index + 1 == files.len() && !bytes.ends_with(b"\n");
        if let Some(seq) = seq_of(last) {
            return Ok(Tail {
                seq,
                prev: line_hash(last),
                unterminated,
                torn: None,
            });
        }
        let whole = match last_whole(&lines) {
            Some(whole) => Some(whole),
            None => last_whole_before(dir, &files[..index])?,
        };
        let (seq, whole) = whole.unwrap_or_else(|| (0, GENESIS.to_string()));
        return Ok(Tail {
            seq,
            prev: line_hash(last),
            unterminated,
            torn: Some(whole),
        });
    }
    Ok(Tail {
        seq: 0,
        prev: GENESIS.to_string(),
        unterminated: false,
        torn: None,
    })
}

/// The `seq` and the hash of the last whole entry among `lines`.
fn last_whole(lines: &[&[u8]]) -> Option<(u64, String)> {
    lines
        .iter()
        .rev()
        .find_map(|line| seq_of(line).map(|seq| (seq, line_hash(line))))
}

/// The `seq` and the hash of the last whole entry in the newest of `files` that holds one.
fn last_whole_before(dir: &HeldDir, files: &[u64]) -> io::Result<Option<(u64, String)>> {
    for n in files.iter().rev() {
        let (bytes, from_start) = tail_of_file(dir, *n)?;
        if let Some(whole) = last_whole(&lines_of(&bytes, from_start)) {
            return Ok(Some(whole));
        }
    }
    Ok(None)
}

/// The chain as the next entries extend it.
struct Chain {
    seq: u64,
    prev: String,
}

impl Chain {
    /// Renders `entry` as the next line into `out`, and emits it as a `tracing` event with the
    /// target `audit` (SEC-audit-records-chained §23).
    fn push(&mut self, out: &mut Vec<u8>, entry: Entry) {
        self.seq += 1;
        let mut line = Map::new();
        line.insert("seq".into(), self.seq.into());
        line.insert(
            "time".into(),
            crate::observability::logging::now_utc().into(),
        );
        line.insert("event".into(), entry.event.into());
        line.insert("outcome".into(), entry.outcome.into());
        line.insert("agent".into(), entry.agent.into());
        for (key, value) in entry.fields {
            line.insert(key.into(), value);
        }
        line.insert("prev".into(), self.prev.clone().into());
        let line = Value::Object(line).to_string();
        tracing::info!(
            target: "audit",
            seq = self.seq,
            event = entry.event,
            outcome = entry.outcome,
            "{line}"
        );
        self.prev = line_hash(line.as_bytes());
        out.extend_from_slice(line.as_bytes());
        out.push(b'\n');
    }
}

/// The size of file `n`; 0 for a missing one.
fn size_of(dir: &HeldDir, n: u64) -> io::Result<u64> {
    match dir.open_file(&file_name(n)) {
        Ok(file) => Ok(file.metadata()?.len()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(0),
        Err(e) => Err(e.into()),
    }
}

/// Appends `bytes` to file `n`, created owner-only where it is missing, as every private file of
/// the state directory is (CLT-service-accounts-sysusers-network §21).
fn write_to(dir: &HeldDir, n: u64, bytes: &[u8]) -> io::Result<()> {
    let mut file = dir.open_for_appending(&file_name(n), 0o600)?;
    let created = file.metadata()?.len() == 0;
    file.write_all(bytes)?;
    // On Windows a file opened to append only lacks the write access a flush asks for; NTFS
    // journals what was written.
    #[cfg(unix)]
    file.sync_data()?;
    if created {
        // The new file's name is durable only once its directory is.
        dir.sync()?;
    }
    Ok(())
}

/// Repairs a torn end, closes a full file, drops the oldest files past the bound, and appends
/// `entry`, in that order (SEC-audit-records-chained §20 and §21).
fn append(state_dir: &Path, limits: Limits, entry: Option<Entry>) -> io::Result<()> {
    let _writing = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
    let dir = HeldDir::open(state_dir)?.dir(DIR, 0o700)?;
    let mut files = files_in(&dir)?;
    let tail = tail_in(&dir, &files)?;
    let mut current = files.last().copied().unwrap_or(1);
    if files.is_empty() {
        files.push(current);
    }
    let mut chain = Chain {
        seq: tail.seq,
        prev: tail.prev,
    };
    let mut out = Vec::new();
    if tail.unterminated {
        out.push(b'\n');
    }
    if let Some(last_whole) = tail.torn {
        chain.push(
            &mut out,
            Entry::new("audit.chain_broken", "repaired").text("last_whole", &last_whole),
        );
    }
    let Some(entry) = entry else {
        return if out.is_empty() {
            Ok(())
        } else {
            write_to(&dir, current, &out)
        };
    };
    let mut dropped = Vec::new();
    if size_of(&dir, current)? + out.len() as u64 > limits.max_file_bytes {
        if !out.is_empty() {
            write_to(&dir, current, &out)?;
            out.clear();
        }
        current += 1;
        files.push(current);
        while files.len() > limits.keep_files {
            let oldest = files.remove(0);
            let (bytes, from_start) = tail_of_file(&dir, oldest)?;
            let last = lines_of(&bytes, from_start)
                .last()
                .map_or_else(|| GENESIS.to_string(), |line| line_hash(line));
            chain.push(
                &mut out,
                Entry::new("audit.file_dropped", "dropped")
                    .text("file", &file_name(oldest))
                    .text("last_hash", &last),
            );
            dropped.push(oldest);
        }
    }
    chain.push(&mut out, entry);
    write_to(&dir, current, &out)?;
    // Removed once their removal is on the record.
    for oldest in &dropped {
        dir.remove(&file_name(*oldest))?;
    }
    if !dropped.is_empty() {
        dir.sync()?;
    }
    Ok(())
}

/// The last whole entry of the record in `state_dir` whose event starts with `prefix`, searched
/// from the end of the newest file back. None when the record holds none, or cannot be read.
#[must_use]
pub fn last_entry(state_dir: &Path, prefix: &str) -> Option<Value> {
    let _writing = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
    let dir = HeldDir::open(state_dir)
        .and_then(|held| held.open_dir(DIR))
        .ok()?;
    for n in files_in(&dir).ok()?.into_iter().rev() {
        let (bytes, from_start) = tail_of_file(&dir, n).ok()?;
        let found = lines_of(&bytes, from_start)
            .into_iter()
            .rev()
            .find_map(|line| {
                let entry: Value = serde_json::from_slice(line).ok()?;
                entry
                    .get("event")?
                    .as_str()?
                    .starts_with(prefix)
                    .then_some(entry)
            });
        if found.is_some() {
            return found;
        }
    }
    None
}

/// What [`verify`] found in a record that holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Verified {
    /// How many files it read.
    pub files: usize,
    /// How many whole entries they hold.
    pub entries: u64,
}

/// Walks the record of the state directory `state_dir` from the first file kept
/// (SEC-audit-records-chained §22). A record not yet written holds, with no entry. It takes no
/// lock, so a running Client may be writing the last line, or dropping old files, as they are
/// read: a record that breaks, or that lists a file it then cannot read, is read once more,
/// [`READ_AGAIN_AFTER`] later, by [`read_again_on_break`], and what the second read finds is
/// returned.
///
/// # Errors
/// Names the first file and line that break the chain, or the file that cannot be read.
pub fn verify(state_dir: &Path) -> Result<Verified, String> {
    verify_after(state_dir, || std::thread::sleep(READ_AGAIN_AFTER))
}

/// [`verify`], with `pause` run between the first read and the second.
fn verify_after(state_dir: &Path, pause: impl FnOnce()) -> Result<Verified, String> {
    read_again_on_break(|| read_and_walk(state_dir), Result::is_err, pause)
}

/// One read of the record of `state_dir`, walked.
fn read_and_walk(state_dir: &Path) -> Result<Verified, String> {
    let held = HeldDir::open(state_dir).map_err(|e| format!("{}: {e}", state_dir.display()))?;
    let dir = match held.open_dir(DIR) {
        Ok(dir) => dir,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Ok(Verified {
                files: 0,
                entries: 0,
            })
        }
        Err(e) => return Err(format!("{}: {e}", state_dir.join(DIR).display())),
    };
    let numbers = files_in(&dir).map_err(|e| format!("{}: {e}", dir.path().display()))?;
    let mut files = Vec::with_capacity(numbers.len());
    for n in numbers {
        let mut bytes = Vec::new();
        dir.open_file(&file_name(n))
            .map_err(io::Error::from)
            .and_then(|mut file| file.read_to_end(&mut bytes))
            .map_err(|e| format!("{}: {e}", dir.path().join(file_name(n)).display()))?;
        files.push((n, bytes));
    }
    let entries = walk(&files)?;
    Ok(Verified {
        files: files.len(),
        entries,
    })
}

/// A whole entry as [`walk`] reads it.
struct Read {
    seq: u64,
    prev: String,
    event: String,
    value: Value,
}

fn read_entry(line: &[u8]) -> Option<Read> {
    let value: Value = serde_json::from_slice(line).ok()?;
    let seq = value.get("seq")?.as_u64()?;
    let prev = value.get("prev")?.as_str()?.to_string();
    let event = value
        .get("event")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    Some(Read {
        seq,
        prev,
        event,
        value,
    })
}

/// Walks the lines of `files`, each by its number and its bytes, oldest first, and counts the
/// whole entries.
///
/// - Each entry names the hash of the line before it as `prev`, and carries the `seq` after the
///   last whole entry's.
/// - The first entry of `audit.1.jsonl` carries `seq` 1 and 64 zeros. The first entry of a later
///   first file names the last hash an `audit.file_dropped` gives for the file before it.
/// - A run of lines that are no entries holds when an `audit.chain_broken` follows it, chained on
///   its last line, naming as `last_whole` the last whole entry before it.
///
/// # Errors
/// Names the first file and line that break the chain.
fn walk(files: &[(u64, Vec<u8>)]) -> Result<u64, String> {
    let mut dropped: HashMap<String, String> = HashMap::new();
    for (_, bytes) in files {
        for line in lines_of(bytes, true) {
            let Some(read) = read_entry(line).filter(|read| read.event == "audit.file_dropped")
            else {
                continue;
            };
            let text = |key: &str| read.value.get(key).and_then(Value::as_str);
            if let (Some(file), Some(hash)) = (text("file"), text("last_hash")) {
                dropped.insert(file.to_string(), hash.to_string());
            }
        }
    }
    let first_file = files.first().map_or(1, |(n, _)| *n);
    let mut prev: Option<(String, String)> = None;
    let mut whole: Option<(u64, String)> = None;
    let mut torn: Option<String> = None;
    let mut entries = 0;
    for (n, bytes) in files {
        for (index, line) in lines_of(bytes, true).into_iter().enumerate() {
            let place = format!("{}:{}", file_name(*n), index + 1);
            let Some(read) = read_entry(line) else {
                torn.get_or_insert_with(|| place.clone());
                prev = Some((place, line_hash(line)));
                continue;
            };
            match (&prev, torn.take()) {
                (None, _) => {
                    let expected = if first_file == 1 {
                        Some(GENESIS)
                    } else {
                        dropped.get(&file_name(first_file - 1)).map(String::as_str)
                    };
                    match expected {
                        None => {
                            return Err(format!(
                                "{place}: the record starts at {} and no audit.file_dropped \
                                 names the last hash of {}",
                                file_name(first_file),
                                file_name(first_file - 1)
                            ))
                        }
                        Some(expected) if read.prev != expected => {
                            return Err(format!(
                                "{place}: prev {} is not {expected}, where the record starts",
                                read.prev
                            ))
                        }
                        Some(_) => {}
                    }
                    if first_file == 1 && read.seq != 1 {
                        return Err(format!("{place}: the first entry has seq {}", read.seq));
                    }
                }
                (Some((before, hash)), Some(torn_place)) => {
                    let named = read.value.get("last_whole").and_then(Value::as_str);
                    let expected = whole.as_ref().map(|(_, hash)| hash.as_str());
                    // The Client's record names 64 zeros where audit.1 holds no whole entry
                    // before the torn line.
                    let expected = expected.or((first_file == 1).then_some(GENESIS));
                    let last_whole = |named: &str| {
                        format!(
                            "{place}: last_whole {named} is not the last whole entry before the \
                             torn line {torn_place}"
                        )
                    };
                    match check_repair(Some(&read.event), &read.prev, hash, named, expected) {
                        Err(RepairFault::NotARepair) => {
                            return Err(format!(
                                "{torn_place}: not an audit entry, and no audit.chain_broken \
                                 chained on {before} follows it"
                            ))
                        }
                        Err(RepairFault::LastWhole { named }) => return Err(last_whole(&named)),
                        // The Client's repair always names last_whole (§21), so one that names
                        // none holds only where nothing is expected.
                        Ok(Repair::Unlinked) if expected.is_some() => {
                            return Err(last_whole("(none)"))
                        }
                        Ok(_) => {}
                    }
                }
                (Some((before, hash)), None) => {
                    if read.prev != *hash {
                        return Err(format!(
                            "{place}: prev {} does not match the line before it, {before}",
                            read.prev
                        ));
                    }
                }
            }
            if let Some((seq, _)) = &whole {
                if read.seq != seq + 1 {
                    return Err(format!("{place}: seq {} follows seq {seq}", read.seq));
                }
            } else if prev.is_some() && first_file == 1 && read.seq != 1 {
                return Err(format!("{place}: the first entry has seq {}", read.seq));
            }
            let hash = line_hash(line);
            whole = Some((read.seq, hash.clone()));
            prev = Some((place, hash));
            entries += 1;
        }
    }
    if let Some(torn_place) = torn {
        return Err(format!(
            "{torn_place}: not an audit entry, and no audit.chain_broken follows it"
        ));
    }
    Ok(entries)
}

/// The entries of the record in `state_dir`, oldest first, for the tests of the places that
/// record a decision.
#[cfg(test)]
pub(crate) fn entries(state_dir: &Path) -> Vec<Value> {
    let Ok(dir) = HeldDir::open(state_dir).and_then(|held| held.open_dir(DIR)) else {
        return Vec::new();
    };
    files_in(&dir)
        .expect("list the record")
        .into_iter()
        .flat_map(|n| {
            let mut bytes = Vec::new();
            dir.open_file(&file_name(n))
                .map_err(io::Error::from)
                .and_then(|mut file| file.read_to_end(&mut bytes))
                .expect("read the record");
            lines_of(&bytes, true)
                .into_iter()
                .filter_map(|line| serde_json::from_slice(line).ok())
                .collect::<Vec<Value>>()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SMALL: Limits = Limits {
        max_file_bytes: 1,
        keep_files: 2,
    };

    fn lines(path: &Path) -> Vec<String> {
        std::fs::read_to_string(path)
            .expect("read")
            .lines()
            .map(str::to_string)
            .collect()
    }

    fn parse(line: &str) -> Value {
        serde_json::from_str(line).expect("an entry")
    }

    /// Each entry holds its `seq`, its time, its event, its outcome and its Agent, and names the
    /// hash of the line before it; the first names 64 zeros. A text field is cut at 256 bytes.
    /// Verifies: SEC-audit-records-chained, Q-9
    #[test]
    fn each_entry_chains_on_the_one_before() {
        let state = tempfile::tempdir().expect("tempdir");
        record(
            state.path(),
            Entry::new("package.refused", "refused")
                .agent("collector")
                .text("check", "signature"),
        );
        record(
            state.path(),
            Entry::new("self_update.committed", "committed").text("reason", &"x".repeat(300)),
        );

        let written = lines(&state.path().join(DIR).join("audit.1.jsonl"));
        assert_eq!(written.len(), 2, "{written:#?}");
        let (first, second) = (parse(&written[0]), parse(&written[1]));
        assert_eq!(first["seq"], 1);
        assert_eq!(first["prev"], GENESIS);
        assert_eq!(first["event"], "package.refused");
        assert_eq!(first["outcome"], "refused");
        assert_eq!(first["agent"], "collector");
        assert_eq!(first["check"], "signature");
        assert!(
            first["time"].as_str().is_some_and(|t| t.ends_with('Z')),
            "{first}"
        );
        assert_eq!(second["seq"], 2);
        assert_eq!(second["agent"], CLIENT);
        assert_eq!(second["prev"], line_hash(written[0].as_bytes()));
        assert_eq!(second["reason"].as_str().map(str::len), Some(TEXT_BYTES));
        assert_eq!(
            verify(state.path()),
            Ok(Verified {
                files: 1,
                entries: 2
            })
        );
    }

    /// Only a name in canonical decimal is a file of the record: a stray copy whose number has a
    /// leading zero or a sign is not read as the file of that number a second time.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn a_name_with_a_leading_zero_or_a_sign_is_no_file_of_the_record() {
        let state = tempfile::tempdir().expect("tempdir");
        record(state.path(), Entry::new("package.refused", "refused"));
        let dir = state.path().join(DIR);
        for stray in ["audit.01.jsonl", "audit.+1.jsonl"] {
            std::fs::copy(dir.join("audit.1.jsonl"), dir.join(stray)).expect("stray");
        }
        assert_eq!(
            verify(state.path()),
            Ok(Verified {
                files: 1,
                entries: 1
            })
        );
        assert_eq!(number_of("audit.10.jsonl"), Some(10));
    }

    /// A file past the bound is closed, and the next entry starts the next file, chained on the
    /// last line of the one before.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn a_full_file_hands_the_chain_to_the_next() {
        let state = tempfile::tempdir().expect("tempdir");
        let limits = Limits {
            max_file_bytes: 1,
            keep_files: KEEP_FILES,
        };
        write_or_warn(state.path(), limits, Some(Entry::new("a", "ok")));
        write_or_warn(state.path(), limits, Some(Entry::new("b", "ok")));

        let dir = state.path().join(DIR);
        let first = lines(&dir.join("audit.1.jsonl"));
        let second = lines(&dir.join("audit.2.jsonl"));
        assert_eq!((first.len(), second.len()), (1, 1));
        let next = parse(&second[0]);
        assert_eq!(next["seq"], 2);
        assert_eq!(next["prev"], line_hash(first[0].as_bytes()));
        assert_eq!(verify(state.path()).map(|v| v.files), Ok(2));
    }

    /// Past the bound on the files, the oldest goes, and its removal is an entry that names the
    /// file and its last hash; the record still verifies from the first file kept.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn dropping_the_oldest_file_is_on_the_record() {
        let state = tempfile::tempdir().expect("tempdir");
        let dir = state.path().join(DIR);
        write_or_warn(state.path(), SMALL, Some(Entry::new("a", "ok")));
        let last_of_first = line_hash(lines(&dir.join("audit.1.jsonl"))[0].as_bytes());
        write_or_warn(state.path(), SMALL, Some(Entry::new("b", "ok")));
        write_or_warn(state.path(), SMALL, Some(Entry::new("c", "ok")));

        assert!(
            !dir.join("audit.1.jsonl").exists(),
            "the oldest file is gone"
        );
        let third = lines(&dir.join("audit.3.jsonl"));
        let dropped = parse(&third[0]);
        assert_eq!(dropped["event"], "audit.file_dropped");
        assert_eq!(dropped["file"], "audit.1.jsonl");
        assert_eq!(dropped["last_hash"], last_of_first);
        assert_eq!(parse(&third[1])["event"], "c");
        assert_eq!(
            verify(state.path()),
            Ok(Verified {
                files: 2,
                entries: 3
            })
        );
    }

    /// A record the Client wrote on 2027-01-01, with a line a crash cut short and the
    /// `audit.chain_broken` entry that closes it, verifies as it did when it was written: the
    /// link of the chain and the check of the repair are the Client's still.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn a_fixed_record_of_the_client_verifies() {
        let state = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(state.path().join(DIR)).expect("dir");
        std::fs::write(
            state.path().join(DIR).join("audit.1.jsonl"),
            include_str!("../../tests/fixtures/audit-record.jsonl"),
        )
        .expect("write");
        assert_eq!(
            verify(state.path()),
            Ok(Verified {
                files: 1,
                entries: 4
            })
        );
    }

    /// A last line a crash cut short is kept and closed with a newline at the start, and the
    /// entry after it records `audit.chain_broken`, chained on the torn line and naming the last
    /// whole entry; the record verifies.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn a_torn_last_line_is_kept_and_closed_by_a_chain_broken_entry() {
        let state = tempfile::tempdir().expect("tempdir");
        record(state.path(), Entry::new("a", "ok"));
        record(state.path(), Entry::new("b", "ok"));
        let file = state.path().join(DIR).join("audit.1.jsonl");
        let torn = "{\"seq\":3,\"ti";
        std::fs::OpenOptions::new()
            .append(true)
            .open(&file)
            .and_then(|mut f| f.write_all(torn.as_bytes()))
            .expect("tear");

        open(state.path());

        let written = lines(&file);
        assert_eq!(written.len(), 4, "{written:#?}");
        assert_eq!(written[2], torn, "the torn line is kept as it was");
        let repair = parse(&written[3]);
        assert_eq!(repair["event"], "audit.chain_broken");
        assert_eq!(repair["seq"], 3);
        assert_eq!(repair["prev"], line_hash(torn.as_bytes()));
        assert_eq!(repair["last_whole"], line_hash(written[1].as_bytes()));
        assert_eq!(verify(state.path()).map(|v| v.entries), Ok(3));

        open(state.path());
        assert_eq!(lines(&file).len(), 4, "a whole end is left as it is");
    }

    /// A record read while a running Client writes its last line, or drops a file the read has
    /// listed, is no break: it is read once more, and what that read finds is reported. A line
    /// still cut short on the second read is reported, and a record that holds is read once.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn a_record_that_changes_while_it_is_read_is_read_again_before_a_break_is_reported() {
        let state = tempfile::tempdir().expect("tempdir");
        let a_file_per_entry = Limits {
            max_file_bytes: 1,
            keep_files: KEEP_FILES,
        };
        for event in ["a", "b", "c"] {
            write_or_warn(
                state.path(),
                a_file_per_entry,
                Some(Entry::new(event, "ok")),
            );
        }
        let dir = state.path().join(DIR);
        let file = |n: u64| dir.join(file_name(n));
        let held = |verified: Result<Verified, String>| verified.expect("the chain holds");
        let read_once = verify_after(state.path(), || panic!("a whole record is read once"));
        assert_eq!(
            held(read_once),
            Verified {
                files: 3,
                entries: 3
            }
        );

        // The last file's line half written.
        let whole = std::fs::read(file(3)).expect("read");
        std::fs::write(file(3), &whole[..whole.len() - 10]).expect("tear");
        let again = verify_after(state.path(), || {
            std::fs::write(file(3), &whole).expect("the rest of the line");
        });
        assert_eq!(
            held(again),
            Verified {
                files: 3,
                entries: 3
            }
        );

        // The oldest file, listed by the first read, gone before it is read: the Client drops it.
        let oldest = std::fs::read(file(1)).expect("read");
        std::fs::remove_file(file(1)).expect("gone");
        std::fs::create_dir(file(1)).expect("a name the read lists and cannot read");
        let again = verify_after(state.path(), || {
            std::fs::remove_dir(file(1)).expect("gone");
            std::fs::write(file(1), &oldest).expect("back for the Client to drop");
            let keep_three = Limits {
                keep_files: 3,
                ..a_file_per_entry
            };
            write_or_warn(state.path(), keep_three, Some(Entry::new("d", "ok")));
        });
        assert!(!file(1).exists(), "the Client dropped the oldest file");
        let after_the_drop = held(again);
        assert_eq!(after_the_drop.files, 3);

        let last = std::fs::read(file(4)).expect("read");
        std::fs::write(file(4), &last[..last.len() - 10]).expect("tear");
        let broken = verify_after(state.path(), || {}).expect_err("a crash left the line torn");
        assert!(broken.contains("audit.4.jsonl"), "{broken}");
    }

    /// An edited line, a removed line, and a torn line no repair follows each break the chain,
    /// and the walk names the file and the line where it breaks.
    /// Verifies: SEC-audit-records-chained, Q-9
    #[test]
    fn verify_names_the_first_line_that_breaks_the_chain() {
        let state = tempfile::tempdir().expect("tempdir");
        for event in ["a", "b", "c", "d"] {
            record(state.path(), Entry::new(event, "ok"));
        }
        let file = state.path().join(DIR).join("audit.1.jsonl");
        let original = lines(&file);
        let write = |lines: &[String]| {
            std::fs::write(
                &file,
                lines.iter().map(|l| format!("{l}\n")).collect::<String>(),
            )
            .expect("write");
        };

        let mut edited = original.clone();
        edited[1] = edited[1].replace("\"ok\"", "\"refused\"");
        write(&edited);
        let broken = verify(state.path()).expect_err("an edited line");
        assert!(broken.starts_with("audit.1.jsonl:3:"), "{broken}");
        assert!(broken.contains("audit.1.jsonl:2"), "{broken}");

        let mut removed = original.clone();
        removed.remove(2);
        write(&removed);
        let broken = verify(state.path()).expect_err("a removed line");
        assert!(broken.starts_with("audit.1.jsonl:3:"), "{broken}");

        let mut torn = original.clone();
        torn.push("{\"seq\":5".to_string());
        write(&torn);
        let broken = verify(state.path()).expect_err("a torn line without a repair");
        assert!(broken.starts_with("audit.1.jsonl:5:"), "{broken}");

        write(&original);
        assert_eq!(verify(state.path()).map(|v| v.entries), Ok(4));
    }

    /// A record that cannot be written logs a warning, and the caller goes on.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn a_failed_write_is_a_warning() {
        let state = tempfile::tempdir().expect("tempdir");
        // A file where the record's directory belongs: nothing can be written.
        std::fs::write(state.path().join(DIR), b"").expect("block");
        let ((), logged) = crate::test_support::capture_logs(|| {
            record(state.path(), Entry::new("package.refused", "refused"));
        });
        assert!(
            logged.contains("WARN") && logged.contains("cannot write to the audit record"),
            "{logged}"
        );
        assert!(logged.contains("package.refused"), "{logged}");
    }

    /// The port an Agent's decisions reach the record through writes each refusal as an entry,
    /// naming the Supervisor, or the Client where it names none.
    /// Verifies: SEC-audit-records-chained, Q-9
    #[test]
    fn an_agents_refusals_are_written_through_the_port() {
        use crate::supervisor::ports::AuditRecord as _;
        let state = tempfile::tempdir().expect("tempdir");
        let file = AuditFile::new(state.path());
        file.package_refused(
            Some("collector"),
            "floor",
            "otelcol",
            "1.0.0",
            "below the floor",
        );
        file.remote_config_refused(None, b"hash", "an entry name no host can hold");

        let entries = entries(state.path());
        assert_eq!(entries.len(), 2, "{entries:#?}");
        assert_eq!(entries[0]["event"], "package.refused");
        assert_eq!(entries[0]["outcome"], "refused");
        assert_eq!(entries[0]["agent"], "collector");
        assert_eq!(entries[0]["check"], "floor");
        assert_eq!(entries[0]["package"], "otelcol");
        assert_eq!(entries[0]["version"], "1.0.0");
        assert_eq!(entries[0]["reason"], "below the floor");
        assert_eq!(entries[1]["event"], "remote_config.refused");
        assert_eq!(entries[1]["agent"], CLIENT);
        assert_eq!(entries[1]["hash"], hex::encode(b"hash"));
        assert_eq!(entries[1]["reason"], "an entry name no host can hold");
    }
}
