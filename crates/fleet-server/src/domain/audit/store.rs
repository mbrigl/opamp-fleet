//! The audit record's storage port (SRV-groups-ranked-stores-behind-ports §15): where the lines go,
//! what a store answers about where its chain left off, and the limits a store of files rotates by.

/// Where the record left off.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tail {
    /// The last non-empty line, whatever it holds: the next entry chains to it.
    pub last_line: String,
    /// The highest `seq` an entry near the end carries; the next entry takes the one after it.
    pub last_seq: u64,
    /// Whether the record ends in a line that is not a whole entry — a crash mid-write.
    pub torn: bool,
    /// With a torn last line, the hash of the last whole entry before it, which the repair names
    /// as `last_whole`; `None` when the record holds no whole entry before it, or is not torn.
    pub last_whole: Option<String>,
}

/// Which chain a store writes the next lines into.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Chain {
    /// The store's one chain: the filesystem's, which rotates and is never closed.
    One,
    /// The chain of the lease held now, by its identifier: one chain per lease.
    Lease(String),
    /// No lease is held, so there is no chain to write into until one is.
    Unleased,
}

/// The record's port (DEV-ports-and-adapters): where the lines go.
pub trait AuditStore: Send {
    /// The chain the next lines go into, as of now; [`tail`](Self::tail), [`append`](Self::append)
    /// and [`close`](Self::close) act on it until this is asked again. A store of one chain
    /// answers [`Chain::One`].
    fn chain(&mut self) -> Chain {
        Chain::One
    }

    /// Appends `lines` as [`append`](Self::append) does, the last of them the chain's closing
    /// entry, and records the chain as closed on that entry's hash, in one write. Only a store of
    /// one chain per lease closes one.
    ///
    /// # Errors
    /// Returns an error when the lines cannot be written or the chain cannot be closed; then none
    /// of them is in the store.
    fn close(&mut self, seq: u64, lines: &[&str]) -> Result<(), String> {
        let _ = (seq, lines);
        Err("this record is one chain, which is never closed".to_string())
    }

    /// The lines the chain of the lease `chain` holds from `seq` on, in order, whether or not it is
    /// closed: what a write whose answer was lost left there. A store of one chain holds none to
    /// ask for.
    ///
    /// # Errors
    /// Returns an error when the store cannot be read.
    fn stored(&mut self, chain: &str, seq: u64) -> Result<Vec<String>, String> {
        let _ = (chain, seq);
        Ok(Vec::new())
    }

    /// Where the record left off, if it holds anything.
    ///
    /// # Errors
    /// Returns an error when the store cannot be read.
    fn tail(&mut self) -> Result<Option<Tail>, String>;

    /// Appends `lines` in order, each with its newline, to the current file, starting one named
    /// after `seq`, the first line's, when there is none; flushed to disk once for all of them.
    ///
    /// # Errors
    /// Returns an error when the lines cannot be written and flushed; then none of them is in the
    /// store.
    fn append(&mut self, seq: u64, lines: &[&str]) -> Result<(), String>;

    /// The size of the current file.
    fn current_bytes(&self) -> u64;

    /// Closes the current file so the next append starts one named after its `seq`, and deletes
    /// the oldest files past `keep`; answers each deleted file's name and its last line.
    ///
    /// # Errors
    /// Returns an error when a file cannot be deleted.
    fn rotate(&mut self, keep: usize) -> Result<Vec<(String, String)>, String>;

    /// The `checkpoint_seq` and hash of the last checkpoint the file `file`, which the last
    /// [`rotate`](Self::rotate) deleted, held or named as removed, if any
    /// (SEC-audit-records-chained §10).
    fn removed_checkpoint(&mut self, file: &str) -> Option<(u64, String)> {
        let _ = file;
        None
    }

    /// Appends the checkpoint `line`, numbered `checkpoint_seq` after the checkpoint whose hash
    /// is `checkpoint_prev`, alone, as [`append`](Self::append) does. A store several processes
    /// write holds at most one checkpoint per `checkpoint_seq` and takes one only while
    /// `checkpoint_prev` names its newest
    /// (SEC-audit-records-chained §11).
    ///
    /// # Errors
    /// Returns an error when the line cannot be written, or another checkpoint came first; then
    /// it is not in the store.
    fn append_checkpoint(
        &mut self,
        seq: u64,
        line: &str,
        checkpoint_seq: u64,
        checkpoint_prev: &str,
    ) -> Result<(), String> {
        let _ = (checkpoint_seq, checkpoint_prev);
        self.append(seq, &[line])
    }
}

/// How large a file grows and how many are kept (`[audit]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub max_file_bytes: u64,
    pub keep_files: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_file_bytes: 64 * 1024 * 1024,
            keep_files: 16,
        }
    }
}

impl Limits {
    /// Whether a file of `bytes` is full, so that the record rotates before it writes on
    /// (SRV-groups-ranked-stores-behind-ports §16).
    #[must_use]
    pub fn full(&self, bytes: u64) -> bool {
        bytes >= self.max_file_bytes
    }
}
