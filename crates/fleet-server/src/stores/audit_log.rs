//! The audit record on disk (SEC-audit-records-chained), the adapter behind
//! [`crate::domain::audit::Audit`]: one JSON line per security decision, each carrying the SHA-256
//! of the line before it, written by one task in the order the decisions were taken. What is queued
//! together is written and synced together, up to [`WRITE_BATCH`] lines, so how fast the channel
//! empties is not bound by how often the disk syncs.
//!
//! A decision is recorded through [`AuditLog::record`], which never waits on the disk: the entry goes
//! through a bounded channel to the writer task. When the channel is full, or the last write failed,
//! the call answers [`Unavailable`], and the caller refuses what it was about to allow — a security
//! decision is never taken without its record (SEC-audit-records-chained §5). Refusals are aggregated per
//! event and peer past ten a second, never dropped (SEC-audit-records-chained §4), and counted before they
//! reach the channel, where they may take no more than [`REFUSAL_SHARE`] of it: a flood of refusals
//! from however many peers cannot leave an admission or an operator act without room for its
//! record. The store behind the writer is a port; the filesystem adapter is
//! [`crate::stores::fs::FsAuditStore`], one chain in files that rotate by size.
//!
//! On PostgreSQL the record is one chain per lease (SEC-audit-records-chained), the adapter
//! `PgAuditStore` of `fleet-server-ha`. Each entry is marked with the lease it was
//! decided under. The writer writes into the chain of the lease held now: entries decided under a
//! lease that lapsed before they were written go into the next chain, marked `taken_under` the old
//! one, those decided while no lease was held are marked `taken_under` `none`, and a write that
//! fails keeps its lines for the next attempt instead of counting them lost. An orderly shutdown
//! closes the chain with `audit.chain_closed` ([`AuditLog::close`]), and nothing is recorded after
//! it.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tracing::{error, info, warn};

use crate::domain::audit::{
    aggregate_entry, chain_broken_entry, line_hash, mark, refusal_key, render, rotated_entry,
    under, Audit, AuditStore, Chain, CheckpointSource, Counted, Entry, Field, Limits, Permit,
    Prepared, RefusalKey, Refusals, Tip, Unavailable, Under, CHANNEL_CAPACITY, GENESIS,
    REFUSAL_SHARE,
};
use crate::domain::audit::{
    chain_closed_entry, chain_start, landed, next_chain, resumed_entry, Next, CHAIN_CLOSED,
    CLOSED_SHUTDOWN,
};
use crate::domain::time::Clock;

/// The room the channel keeps beyond [`CHANNEL_CAPACITY`] for the writer's requests, a drain or
/// the shutdown's close: they find room even while entries and places fill the 10 000, and never
/// make the send of a place held fail. A request queued below the 10 000 takes one of them until
/// the writer takes it.
const CONTROL_ROOM: usize = 64;

/// The lines the writer hands the store at most in one append, and so syncs together.
pub const WRITE_BATCH: usize = 1024;

/// What the writer is sent: an entry, or a request to write out everything before it.
enum Message {
    /// An entry, with the lease it was decided under.
    Entry(Entry, Under),
    /// Answered once every entry queued before it was taken, its second's aggregates included:
    /// `true` when all of them were written, `false` when the record was failing.
    Drain(std::sync::mpsc::SyncSender<bool>),
    /// [`Drain`](Self::Drain), and then the chain closed, where the store keeps one per lease:
    /// `true` once it is.
    Close(std::sync::mpsc::SyncSender<bool>),
}

/// The handle every decision is recorded through.
pub struct AuditLog {
    tx: std::sync::mpsc::SyncSender<Message>,
    failing: Arc<AtomicBool>,
    /// Decisions refused because they could not be recorded, told in the next entry.
    unrecorded: Arc<AtomicU64>,
    clock: Arc<dyn Clock>,
    refusals: Arc<Mutex<Refusals>>,
    /// Refusals in the channel right now, bounded by [`REFUSAL_SHARE`].
    queued_refusals: Arc<AtomicUsize>,
    /// The lease each decision is taken under, where the store keeps one chain per lease, and
    /// whether it is held by its clock.
    held: Option<(
        crate::domain::lease::Held,
        Option<crate::domain::lease::Proof>,
    )>,
    /// Set once the shutdown closed the chain: nothing is recorded after it.
    closed: Arc<AtomicBool>,
    /// The messages in the channel and the places held for entries not yet written: entries and
    /// places are given one while the count is below [`CHANNEL_CAPACITY`], requests of the writer
    /// while it is below [`CONTROL_ROOM`] more, so a message given its place is never refused by
    /// the channel.
    pending: Arc<AtomicUsize>,
    /// The places held and not yet written or given back, which the shutdown's close waits for.
    places: Arc<AtomicUsize>,
    /// Set once the shutdown's close began: no place is given after it.
    closing: Arc<AtomicBool>,
    /// The thread `audit-sign`, where this process signs, until the shutdown's close joins it.
    signer: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl AuditLog {
    /// Opens the chain where `store` left it and starts the writer task.
    ///
    /// # Errors
    /// Returns an error when the store cannot be read.
    pub fn start(
        store: Box<dyn AuditStore>,
        limits: Limits,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, String> {
        Self::start_with(store, limits, clock, None, None, None)
    }

    /// [`start`](Self::start) for a store of one chain per lease: each decision is marked with
    /// the lease `held` names when it is recorded, or as taken under no lease while `held` names
    /// none or `proof` does not hold, and the writer writes into the chain of the lease held when
    /// it writes.
    ///
    /// # Errors
    /// Returns an error when the store cannot be read.
    pub fn start_under(
        store: Box<dyn AuditStore>,
        limits: Limits,
        clock: Arc<dyn Clock>,
        held: crate::domain::lease::Held,
        proof: Option<crate::domain::lease::Proof>,
    ) -> Result<Self, String> {
        Self::start_with(store, limits, clock, Some((held, proof)), None, None)
    }

    /// [`start`](Self::start), or with `held` [`start_under`](Self::start_under), and every line
    /// the store accepts handed to `export` as well
    /// (SEC-audit-records-chained §15).
    ///
    /// # Errors
    /// Returns an error when the store cannot be read.
    pub fn start_exporting(
        store: Box<dyn AuditStore>,
        limits: Limits,
        clock: Arc<dyn Clock>,
        held: Option<(
            crate::domain::lease::Held,
            Option<crate::domain::lease::Proof>,
        )>,
        export: Option<crate::stores::audit_export::Sink>,
    ) -> Result<Self, String> {
        Self::start_with(store, limits, clock, held, export, None)
    }

    /// [`start_exporting`](Self::start_exporting), and, with `signing`, a checkpoint of the heads
    /// of every chain signed at every interval and at the shutdown's close
    /// (SEC-audit-records-chained §11).
    ///
    /// # Errors
    /// Returns an error when the store cannot be read.
    pub fn start_signing(
        store: Box<dyn AuditStore>,
        limits: Limits,
        clock: Arc<dyn Clock>,
        held: Option<(
            crate::domain::lease::Held,
            Option<crate::domain::lease::Proof>,
        )>,
        export: Option<crate::stores::audit_export::Sink>,
        signing: Option<Signing>,
    ) -> Result<Self, String> {
        Self::start_with(store, limits, clock, held, export, signing)
    }

    fn start_with(
        mut store: Box<dyn AuditStore>,
        limits: Limits,
        clock: Arc<dyn Clock>,
        held: Option<(
            crate::domain::lease::Held,
            Option<crate::domain::lease::Proof>,
        )>,
        export: Option<crate::stores::audit_export::Sink>,
        signing: Option<Signing>,
    ) -> Result<Self, String> {
        let chain = store.chain();
        let per_lease = chain != Chain::One;
        let tail = store.tail()?;
        let (seq, prev) = chain_start(tail.as_ref());
        let torn = tail.and_then(|tail| {
            tail.torn
                .then(|| tail.last_whole.unwrap_or_else(|| GENESIS.to_string()))
        });
        let (tx, rx) = std::sync::mpsc::sync_channel(CHANNEL_CAPACITY + CONTROL_ROOM);
        let pending = Arc::new(AtomicUsize::new(0));
        let failing = Arc::new(AtomicBool::new(false));
        let unrecorded = Arc::new(AtomicU64::new(0));
        let refusals = Arc::new(Mutex::new(Refusals::default()));
        let queued_refusals = Arc::new(AtomicUsize::new(0));
        let closed = Arc::new(AtomicBool::new(false));
        let (signing, signer) = signing.map(Signing::start).transpose()?.unzip();
        let mut writer = Writer {
            store,
            limits,
            clock: clock.clone(),
            seq,
            prev,
            refusals: refusals.clone(),
            queued_refusals: queued_refusals.clone(),
            failing: failing.clone(),
            unrecorded: unrecorded.clone(),
            batch: Vec::new(),
            batch_bytes: 0,
            batch_start_prev: String::new(),
            per_lease,
            closed: closed.clone(),
            pending: pending.clone(),
            export,
            chain: match chain {
                Chain::Lease(id) => Some(id),
                Chain::One | Chain::Unleased => None,
            },
            signing,
        };
        if let Some(last_whole) = torn {
            // The torn piece holds no `prev` of its own; `last_whole` binds what follows to the
            // entries before it.
            writer.write(chain_broken_entry(last_whole), Under::Unmarked);
            writer.commit();
        }
        // A thread of its own: the writes are blocking file I/O, and must not hold a runtime
        // worker that admission needs.
        std::thread::Builder::new()
            .name("audit".to_string())
            .spawn(move || writer.run(&rx))
            .map_err(|e| format!("cannot start the audit writer: {e}"))?;
        Ok(AuditLog {
            tx,
            failing,
            unrecorded,
            clock,
            refusals,
            queued_refusals,
            held,
            closed,
            pending,
            places: Arc::new(AtomicUsize::new(0)),
            closing: Arc::new(AtomicBool::new(false)),
            signer: Mutex::new(signer),
        })
    }

    /// Waits until every entry queued so far is written, for at most `timeout`; `false` when it
    /// was not, in time or at all because the record is failing. The process exits after this at shutdown, and the writer thread with it, so what
    /// is still queued would otherwise be lost without a trace (SEC-audit-records-chained).
    #[must_use]
    pub fn drain(&self, timeout: Duration) -> bool {
        self.ask(timeout, Message::Drain)
    }

    /// [`drain`](Self::drain) at an orderly shutdown, and then, where the store keeps one chain
    /// per lease, the chain closed with `audit.chain_closed` and `reason` `shutdown`
    /// (SEC-audit-records-chained §7).
    /// A closing write whose answer was lost counts as written when the chain holds its
    /// closing entry. Once the chain is closed every decision is refused and counted
    /// ([`unrecorded_count`](Self::unrecorded_count)).
    /// From its start no place is given ([`Audit::reserve`]), and it waits within `timeout` for
    /// the places held to be written or given back.
    /// The signing ends with it, and what is left of `timeout` waits for the thread that signs: a
    /// token's module can crash a process that exits while a thread is still in it.
    /// `false` when something queued was not written, a place was still held when `timeout` ran
    /// out, or the chain could not be closed: its lease is then left to lapse, so the instance that
    /// takes it over closes the chain. A signer that does not end in time is logged, unless a
    /// place was still held then, and changes nothing of the answer. The signing ends whatever the
    /// answer is, so a second close writes no last checkpoint.
    #[must_use]
    pub fn close(&self, timeout: Duration) -> bool {
        let deadline = std::time::Instant::now() + timeout;
        self.closing.store(true, Ordering::SeqCst);
        while self.places.load(Ordering::SeqCst) > 0 {
            if std::time::Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let closed = self.ask(
            deadline.saturating_duration_since(std::time::Instant::now()),
            Message::Close,
        );
        self.join_signer(deadline);
        closed
    }

    /// Waits until `deadline` for the thread `audit-sign` to end, which the writer's
    /// [`Close`](Message::Close) asked it to.
    fn join_signer(&self, deadline: std::time::Instant) {
        let mut signer = self.signer.lock().expect("signer lock");
        while signer.as_ref().is_some_and(|thread| !thread.is_finished()) {
            if std::time::Instant::now() >= deadline {
                warn!("the audit signer is still at work at the shutdown's close");
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        if signer.take().is_some_and(|thread| thread.join().is_err()) {
            error!("the audit signer panicked");
        }
    }

    /// Sends the writer the request `message` makes of an answer channel, and waits for its answer
    /// for at most `timeout`.
    fn ask(
        &self,
        timeout: Duration,
        message: fn(std::sync::mpsc::SyncSender<bool>) -> Message,
    ) -> bool {
        let deadline = std::time::Instant::now() + timeout;
        let (done, written) = std::sync::mpsc::sync_channel(1);
        while !place(&self.pending, CHANNEL_CAPACITY + CONTROL_ROOM) {
            if std::time::Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        // Given its place, the request finds room; only a writer that is gone refuses it.
        if self.tx.try_send(message(done)).is_err() {
            self.pending.fetch_sub(1, Ordering::SeqCst);
            return false;
        }
        written
            .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
            .unwrap_or(false)
    }

    /// The decisions not recorded and not yet told by an entry: after the shutdown's close, those
    /// that went unrecorded for good, which the shutdown logs.
    #[must_use]
    pub fn unrecorded_count(&self) -> u64 {
        self.unrecorded.load(Ordering::SeqCst)
    }

    fn unrecorded(&self) -> Unavailable {
        self.unrecorded.fetch_add(1, Ordering::SeqCst);
        Unavailable
    }

    /// The lease a decision recorded now is taken under.
    fn under(&self) -> Under {
        under(self.held.as_ref())
    }

    /// Queues `entry`, decided under `under`, in a place of the channel's entries; `Err` when none
    /// is free.
    fn queue(&self, entry: Entry, under: Under) -> Result<(), ()> {
        if !place(&self.pending, CHANNEL_CAPACITY) {
            return Err(());
        }
        self.tx.try_send(Message::Entry(entry, under)).map_err(|_| {
            self.pending.fetch_sub(1, Ordering::SeqCst);
        })
    }

    /// Counts `count` refusals of `event` past their second's allowance, as a refusal that passed
    /// every check of [`record`](Audit::record) just before the shutdown's close is counted.
    #[cfg(any(test, feature = "testing"))]
    pub fn aggregate_past_the_checks(&self, event: &str, count: u32) {
        self.refusals.lock().expect("audit refusals lock").set(
            (event.to_string(), None),
            0,
            crate::domain::audit::REFUSALS_PER_SECOND + count,
        );
    }

    /// Queues `entry` as decided under no lease past every check of [`record`](Audit::record):
    /// what a decision that passed them just before the shutdown's close does.
    #[cfg(any(test, feature = "testing"))]
    pub fn queue_past_the_checks(&self, entry: Entry) {
        self.queue(entry, Under::NoLease)
            .expect("room in the channel");
    }

    /// The messages in the channel and the places held, as the writer has not yet taken them.
    #[cfg(test)]
    pub(crate) fn pending(&self) -> usize {
        self.pending.load(Ordering::SeqCst)
    }
}

/// Takes a place of `pending` below `bound`; `false` when every one is taken.
fn place(pending: &AtomicUsize, bound: usize) -> bool {
    pending
        .try_update(Ordering::SeqCst, Ordering::SeqCst, |taken| {
            (taken < bound).then_some(taken + 1)
        })
        .is_ok()
}

/// A place held in the channel for the entry of one act ([`Audit::reserve`]): given back when it
/// is dropped unwritten, or when the writer is gone.
struct Place {
    tx: std::sync::mpsc::SyncSender<Message>,
    pending: Arc<AtomicUsize>,
    places: Arc<AtomicUsize>,
    queued_refusals: Arc<AtomicUsize>,
    unrecorded: Arc<AtomicU64>,
    held: Option<(
        crate::domain::lease::Held,
        Option<crate::domain::lease::Proof>,
    )>,
    /// Set once the entry is in the channel, whose place the writer gives back when it takes it.
    sent: bool,
}

impl Place {
    /// Queues `entry` into the place, decided under the lease held now, as the act it records
    /// has just been taken.
    fn write(mut self, entry: Entry) {
        let refusal = entry.is_refusal();
        if refusal {
            // The writer counts every refusal it takes out of the refusals' share.
            self.queued_refusals.fetch_add(1, Ordering::SeqCst);
        }
        let under = under(self.held.as_ref());
        if self.tx.try_send(Message::Entry(entry, under)).is_ok() {
            self.sent = true;
            return;
        }
        if refusal {
            self.queued_refusals.fetch_sub(1, Ordering::SeqCst);
        }
        self.unrecorded.fetch_add(1, Ordering::SeqCst);
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        self.places.fetch_sub(1, Ordering::SeqCst);
        if !self.sent {
            self.pending.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

impl Audit for AuditLog {
    /// Records one decision. Answers [`Unavailable`] while the last write failed or the channel is
    /// full; the decision is then counted and told in the next entry that is written. A refusal
    /// past the per-second allowance of its event and peer is counted for its aggregate and never
    /// queued; one that finds the refusals' share of the channel taken, or no room to be counted
    /// ([`REFUSAL_KEYS`](crate::domain::audit::REFUSAL_KEYS)), is counted as unrecorded.
    fn record(&self, entry: Entry) -> Result<(), Unavailable> {
        if self.failing.load(Ordering::SeqCst) || self.closed.load(Ordering::SeqCst) {
            return Err(self.unrecorded());
        }
        let under = self.under();
        if !entry.is_refusal() {
            return self.queue(entry, under).map_err(|()| self.unrecorded());
        }
        let second = self.clock.now_ms() / 1000;
        let counted = self
            .refusals
            .lock()
            .expect("audit refusals lock")
            .admit(refusal_key(&entry), second);
        match counted {
            Counted::Queue => {}
            Counted::Aggregated => return Ok(()),
            Counted::NoRoom => return Err(self.unrecorded()),
        }
        if self.queued_refusals.fetch_add(1, Ordering::SeqCst) >= REFUSAL_SHARE {
            self.queued_refusals.fetch_sub(1, Ordering::SeqCst);
            return Err(self.unrecorded());
        }
        self.queue(entry, under).map_err(|()| {
            self.queued_refusals.fetch_sub(1, Ordering::SeqCst);
            self.unrecorded()
        })
    }

    /// Holds a place among the channel's entries for the entry of an act. Answers
    /// [`Unavailable`], and counts the act as unrecorded, where [`record`](Audit::record) would,
    /// and once the shutdown's close began.
    fn reserve(&self) -> Result<Permit, Unavailable> {
        if self.failing.load(Ordering::SeqCst) || self.closed.load(Ordering::SeqCst) {
            return Err(self.unrecorded());
        }
        // Counted before `closing` is read, as the close sets `closing` before it reads the count,
        // so a place is either refused or waited for.
        self.places.fetch_add(1, Ordering::SeqCst);
        if self.closing.load(Ordering::SeqCst) || !place(&self.pending, CHANNEL_CAPACITY) {
            self.places.fetch_sub(1, Ordering::SeqCst);
            return Err(self.unrecorded());
        }
        let place = Place {
            tx: self.tx.clone(),
            pending: self.pending.clone(),
            places: self.places.clone(),
            queued_refusals: self.queued_refusals.clone(),
            unrecorded: self.unrecorded.clone(),
            held: self.held.clone(),
            sent: false,
        };
        Ok(Permit::new(move |entry| place.write(entry)))
    }
}

/// Emits a line written to the record as the `tracing` event every entry is also (SEC-audit-records-chained §6).
pub fn emit(seq: u64, event: &str, outcome: &str, text: &str) {
    info!(target: "audit", seq, event = %event, outcome = %outcome, "{}", text);
}

/// What follows once the store has accepted `line`: its `tracing` event, and its export where
/// there is one.
fn accepted(export: Option<&crate::stores::audit_export::Sink>, line: &Line) {
    emit(line.seq, &line.entry.event, &line.entry.outcome, &line.text);
    if let Some(export) = export {
        export.offer(&line.entry.event, &line.text, line.time_ms);
    }
}

/// The writer task's state.
struct Writer {
    store: Box<dyn AuditStore>,
    limits: Limits,
    clock: Arc<dyn Clock>,
    /// The `seq` and the hash of the last line given its place, the batch's included.
    seq: u64,
    prev: String,
    refusals: Arc<Mutex<Refusals>>,
    queued_refusals: Arc<AtomicUsize>,
    failing: Arc<AtomicBool>,
    unrecorded: Arc<AtomicU64>,
    /// The lines given their place in the chain and not yet handed to the store.
    batch: Vec<Line>,
    /// Their size in the file, newlines included.
    batch_bytes: u64,
    /// The hash of the line before the batch, which the chain goes back to when the batch fails.
    batch_start_prev: String,
    /// Whether the store keeps one chain per lease: then a batch that fails is kept, not lost, and
    /// written into the chain of the next lease where its own lapsed.
    per_lease: bool,
    /// Set once the shutdown closed the chain: what comes after it is counted, not written.
    closed: Arc<AtomicBool>,
    /// What [`AuditLog`] counts in the channel, which each message taken out of it gives back.
    pending: Arc<AtomicUsize>,
    /// The chain the batch's lines are given their place in, where the store keeps one per lease.
    chain: Option<String>,
    /// Where each line the store accepted is exported to, where `[audit.export]` names a receiver.
    export: Option<crate::stores::audit_export::Sink>,
    /// The checkpoints' signing, where `[audit] key_label` names the audit key.
    signing: Option<Signer>,
}

/// One line of the batch.
struct Line {
    seq: u64,
    text: String,
    /// The decision, as it was queued.
    entry: Entry,
    /// When the line was first given its place.
    time_ms: u64,
    /// The decisions that went unrecorded before it, which it tells.
    unrecorded: u64,
    /// The lease the decision was taken under.
    decided_under: Under,
    /// What goes unrecorded when the line is lost: its decision and the count it carries.
    lost: u64,
}

impl Writer {
    fn run(mut self, rx: &std::sync::mpsc::Receiver<Message>) {
        use std::sync::mpsc::RecvTimeoutError;
        let mut last_tick = std::time::Instant::now();
        loop {
            let wait = self
                .signing
                .as_ref()
                .map_or(Duration::from_secs(1), Signer::wait)
                .min(Duration::from_secs(1));
            match rx.recv_timeout(wait) {
                Ok(message) => {
                    self.handle(message);
                    // What is queued already joins the batch, and the whole batch is synced once.
                    for _ in 1..WRITE_BATCH {
                        match rx.try_recv() {
                            Ok(message) => self.handle(message),
                            Err(_) => break,
                        }
                    }
                    self.commit();
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    self.flush_window(u64::MAX);
                    self.commit();
                    return;
                }
            }
            if last_tick.elapsed() >= Duration::from_secs(1) {
                last_tick = std::time::Instant::now();
                self.tick(rx);
            }
            self.poll_checkpoint();
        }
    }

    fn tick(&mut self, rx: &std::sync::mpsc::Receiver<Message>) {
        let second = self.clock.now_ms() / 1000;
        // What was queued before the second ended is written before its aggregates, so they
        // follow the refusals they count.
        for _ in 0..CHANNEL_CAPACITY {
            match rx.try_recv() {
                Ok(message) => self.handle(message),
                Err(_) => break,
            }
        }
        self.flush_window(second);
        self.commit();
        // While writing fails nothing is let through, so the writer itself tries again; the first
        // entry that lands says how much went unrecorded. A store of one chain per lease kept the
        // batch that failed, which is tried again first.
        if self.failing.load(Ordering::SeqCst) {
            if !self.per_lease || self.batch.is_empty() {
                self.append(resumed_entry(), Under::Unmarked);
            }
            self.commit();
            if self.per_lease
                && !self.failing.load(Ordering::SeqCst)
                && self.unrecorded.load(Ordering::SeqCst) > 0
            {
                self.append(resumed_entry(), Under::Unmarked);
                self.commit();
            }
        }
    }

    fn handle(&mut self, message: Message) {
        // Taken out of the channel, the message gives its place back.
        self.pending.fetch_sub(1, Ordering::SeqCst);
        match message {
            Message::Entry(entry, under) => self.take(entry, under),
            Message::Drain(done) => {
                self.flush_window(u64::MAX);
                self.commit();
                let _ = done.send(!self.failing.load(Ordering::SeqCst));
            }
            Message::Close(done) => {
                self.flush_window(u64::MAX);
                self.commit();
                if !self.failing.load(Ordering::SeqCst) {
                    self.last_checkpoint();
                }
                let written = !self.failing.load(Ordering::SeqCst);
                let closed = written && (!self.per_lease || self.close_chain());
                if closed && self.per_lease {
                    self.closed.store(true, Ordering::SeqCst);
                }
                // The thread that signs ends once nobody can ask it any more.
                self.signing = None;
                let _ = done.send(closed);
            }
        }
    }

    /// Writes `audit.chain_closed` with `reason` `shutdown` into the chain and closes it; `true`
    /// once it is. A closing entry that could not be written is taken back, so the chain stays
    /// open for the instance that takes over the lease to close.
    fn close_chain(&mut self) -> bool {
        // Into the chain of the lease held now, so that a closing entry taken back leaves the
        // writer where that chain ends.
        if self.follow_chain().is_err() {
            return false;
        }
        let (seq, prev) = (self.seq, self.prev.clone());
        self.append(chain_closed_entry(CLOSED_SHUTDOWN), Under::Unmarked);
        self.commit_as(true);
        if self.failing.load(Ordering::SeqCst) {
            if self
                .batch
                .last()
                .is_some_and(|line| line.entry.event == CHAIN_CLOSED)
            {
                if self.close_landed() {
                    return true;
                }
                self.batch.pop();
                self.seq = seq;
                self.prev = prev;
            }
            return false;
        }
        true
    }

    /// Whether the closing write whose answer was lost landed: the chain holds its closing entry
    /// where it was placed, written in the one transaction that closed the chain. Then the batch
    /// counts as written.
    fn close_landed(&mut self) -> bool {
        let (Some(chain), Some(closing)) = (self.chain.clone(), self.batch.last()) else {
            return false;
        };
        let landed = self
            .store
            .stored(&chain, closing.seq)
            .is_ok_and(|stored| stored.first() == Some(&closing.text));
        if landed {
            self.batch_bytes = 0;
            self.failing.store(false, Ordering::SeqCst);
            for line in std::mem::take(&mut self.batch) {
                accepted(self.export.as_ref(), &line);
            }
        }
        landed
    }

    /// Writes an entry that came through the channel; after the shutdown's close, counts it as
    /// unrecorded instead.
    fn take(&mut self, entry: Entry, under: Under) {
        if entry.is_refusal() {
            self.queued_refusals.fetch_sub(1, Ordering::SeqCst);
        }
        if self.closed.load(Ordering::SeqCst) {
            self.unrecorded.fetch_add(1, Ordering::SeqCst);
            return;
        }
        self.write(entry, under);
    }

    /// Writes one aggregate per event and peer whose second has passed.
    fn flush_window(&mut self, second: u64) {
        let passed = self
            .refusals
            .lock()
            .expect("audit refusals lock")
            .take_passed(second);
        for (key, count) in passed {
            self.write_aggregate(&key, count);
        }
    }

    /// Writes the aggregate of `count` refusals; after the shutdown's close, counts them as
    /// unrecorded instead.
    fn write_aggregate(&mut self, key: &RefusalKey, count: u32) {
        if self.closed.load(Ordering::SeqCst) {
            self.unrecorded
                .fetch_add(u64::from(count), Ordering::SeqCst);
            return;
        }
        self.write(aggregate_entry(key, count), Under::Unmarked);
    }

    /// Gives the entry its place in the chain and adds it to the batch; rotates first when the file
    /// is full. A store of one chain per lease does not rotate.
    fn write(&mut self, entry: Entry, under: Under) {
        if self.per_lease {
            self.append(entry, under);
            return;
        }
        if self
            .limits
            .full(self.store.current_bytes() + self.batch_bytes)
        {
            // The batch goes into the file it was counted against; whether that file is full is
            // then up to what landed.
            self.commit();
        }
        if self.limits.full(self.store.current_bytes()) {
            match self.store.rotate(self.limits.keep_files) {
                Ok(deleted) => {
                    for (file, last) in deleted {
                        let checkpoint = self.store.removed_checkpoint(&file);
                        self.append(rotated_entry(file, &last, checkpoint), Under::Unmarked);
                    }
                }
                Err(e) => error!(error = %e, "cannot rotate the audit record"),
            }
        }
        self.append(entry, under);
    }

    fn append(&mut self, entry: Entry, under: Under) {
        let unrecorded = self.unrecorded.swap(0, Ordering::SeqCst);
        let mut line = Line {
            seq: 0,
            text: String::new(),
            // A retry that fails was no decision; the entries it carried the count of were.
            lost: u64::from(entry.event != "audit.resumed") + unrecorded,
            entry,
            time_ms: self.clock.now_ms(),
            unrecorded,
            decided_under: under,
        };
        if self.batch.is_empty() {
            self.batch_start_prev = self.prev.clone();
        }
        self.place(&mut line);
        self.batch_bytes += line.text.len() as u64 + 1;
        self.batch.push(line);
        // While writing fails, a store of one chain per lease keeps the batch for the writer's
        // own retry rather than trying again with every line.
        if self.batch.len() >= WRITE_BATCH
            && !(self.per_lease && self.failing.load(Ordering::SeqCst))
        {
            self.commit();
        }
    }

    /// Gives `line` the next place in the chain: its `seq`, and its text chained to the line
    /// before. In a chain of a lease the line names the chain, and, when its decision was taken
    /// under another lease, that lease's chain as `taken_under`, or `none` when it was taken under
    /// no lease.
    fn place(&mut self, line: &mut Line) {
        let entry = mark(
            &line.entry,
            line.unrecorded,
            self.chain.as_deref(),
            &line.decided_under,
        );
        line.seq = self.seq + 1;
        line.text = render(line.seq, line.time_ms, &entry, &self.prev);
        self.prev = line_hash(&line.text);
        self.seq = line.seq;
    }

    /// Takes up the chain `chain` where the store says it ends, and gives every line of the batch
    /// its place in it again.
    ///
    /// A write into the old chain whose answer was lost may have landed: the lines of the batch the
    /// old chain holds are written already, and are dropped rather than written twice.
    fn switch_to(&mut self, chain: String) -> Result<(), String> {
        if let (Some(old), Some(first)) = (self.chain.clone(), self.batch.first().map(|l| l.seq)) {
            let stored = self.store.stored(&old, first)?;
            let landed = landed(self.batch.iter().map(|line| line.text.as_str()), &stored);
            for line in self.batch.drain(..landed) {
                accepted(self.export.as_ref(), &line);
            }
        }
        let (seq, prev) = chain_start(self.store.tail()?.as_ref());
        self.chain = Some(chain);
        (self.seq, self.prev) = (seq, prev);
        self.batch_start_prev = self.prev.clone();
        let mut batch = std::mem::take(&mut self.batch);
        self.batch_bytes = 0;
        for line in &mut batch {
            self.place(line);
            self.batch_bytes += line.text.len() as u64 + 1;
        }
        self.batch = batch;
        Ok(())
    }

    fn commit(&mut self) {
        self.commit_as(false);
    }

    /// Where the store keeps one chain per lease: takes up the chain of the lease held now, if it
    /// is not the one the batch was placed in. An error while no lease is held.
    fn follow_chain(&mut self) -> Result<(), String> {
        if !self.per_lease {
            return Ok(());
        }
        match next_chain(self.chain.as_deref(), &self.store.chain()) {
            Next::NoChain => Err("no lease is held, so there is no chain to write into".into()),
            Next::Switch(chain) => self.switch_to(chain),
            Next::Stay => Ok(()),
        }
    }

    /// Hands the batch to the store in one append, or, with `closing`, closes the chain on its
    /// last line. A line counts as written only once the store has synced it. When the append
    /// fails, every line of the batch is lost as a single one is, and the chain goes on from the
    /// line before the batch; a store of one chain per lease keeps the batch for the next attempt
    /// instead, in the chain of the lease held then.
    fn commit_as(&mut self, closing: bool) {
        if self.batch.is_empty() {
            return;
        }
        let ready = self.follow_chain();
        if self.batch.is_empty() {
            // Every line had landed in the chain it was written into.
            if ready.is_ok() {
                self.failing.store(false, Ordering::SeqCst);
            }
            return;
        }
        let batch = std::mem::take(&mut self.batch);
        let first = batch.first().map_or(0, |line| line.seq);
        let written = ready.and_then(|()| {
            let lines: Vec<&str> = batch.iter().map(|line| line.text.as_str()).collect();
            if closing {
                self.store.close(first, &lines)
            } else {
                self.store.append(first, &lines)
            }
        });
        match written {
            Ok(()) => {
                self.batch_bytes = 0;
                self.failing.store(false, Ordering::SeqCst);
                for line in &batch {
                    accepted(self.export.as_ref(), line);
                }
            }
            Err(e) => {
                if self.per_lease {
                    self.batch = batch;
                } else {
                    self.batch_bytes = 0;
                    self.seq = first - 1;
                    self.prev = std::mem::take(&mut self.batch_start_prev);
                    let lost: u64 = batch.iter().map(|line| line.lost).sum();
                    self.unrecorded.fetch_add(lost, Ordering::SeqCst);
                }
                if !self.failing.swap(true, Ordering::SeqCst) {
                    error!(error = %e, "cannot write the audit record — refusing what needs one");
                }
            }
        }
    }
}

/// The checkpoints' signing
/// (SEC-audit-records-chained §11): the
/// audit key, where the heads come from, and how often.
pub struct Signing {
    pub signer: Arc<dyn crate::trust::signing::CheckpointSigner>,
    pub source: Box<dyn CheckpointSource>,
    /// How often a checkpoint is signed: [`crate::domain::audit::INTERVAL`], shorter in tests.
    pub interval: Duration,
    /// How long the writer waits for a signature: [`crate::stores::checkpoint::SIGN_WAIT`].
    pub sign_wait: Duration,
}

impl Signing {
    /// Signing with `signer`, the heads read from `source`, at the interval and wait the ADR
    /// sets.
    #[must_use]
    pub fn new(
        signer: Arc<dyn crate::trust::signing::CheckpointSigner>,
        source: Box<dyn CheckpointSource>,
    ) -> Self {
        Signing {
            signer,
            source,
            interval: crate::domain::audit::INTERVAL,
            sign_wait: crate::stores::checkpoint::SIGN_WAIT,
        }
    }

    /// Starts the thread `audit-sign`, which reads the heads and asks the token, beside the
    /// writer. It ends, and lets go of the signer and the source, once the [`Signer`] is dropped.
    fn start(self) -> Result<(Signer, std::thread::JoinHandle<()>), String> {
        let Signing {
            signer,
            mut source,
            interval,
            sign_wait,
        } = self;
        let (jobs, rx) = std::sync::mpsc::sync_channel::<Job>(1);
        let worker = signer.clone();
        let thread = std::thread::Builder::new()
            .name("audit-sign".to_string())
            .spawn(move || {
                for job in rx {
                    match job {
                        Job::Prepare(answer) => {
                            let _ = answer.send(source.prepare());
                        }
                        Job::Sign(digest, answer) => {
                            let _ = answer.send(worker.sign_digest(&digest));
                        }
                    }
                }
            })
            .map_err(|e| format!("cannot start the audit signer: {e}"))?;
        let spki = signer.public_key_der();
        let signer = Signer {
            jobs,
            asked: None,
            next: std::time::Instant::now(),
            interval,
            sign_wait,
            label: signer.label().to_string(),
            key_sha256: crate::trust::signing::key_sha256(&spki),
            tip: None,
        };
        Ok((signer, thread))
    }
}

/// What the writer asks the thread `audit-sign`.
enum Job {
    /// The newest checkpoint and the heads to name, or `None` where this process does not sign.
    Prepare(std::sync::mpsc::SyncSender<Result<Option<Prepared>, String>>),
    /// The signature over a checkpoint's digest.
    Sign(
        [u8; 32],
        std::sync::mpsc::SyncSender<Result<Vec<u8>, String>>,
    ),
}

/// The writer's side of the signing.
struct Signer {
    jobs: std::sync::mpsc::SyncSender<Job>,
    /// The heads asked for and not yet answered.
    asked: Option<std::sync::mpsc::Receiver<Result<Option<Prepared>, String>>>,
    /// When the next checkpoint is due.
    next: std::time::Instant,
    interval: Duration,
    sign_wait: Duration,
    label: String,
    key_sha256: String,
    /// The newest checkpoint this writer wrote.
    tip: Option<Tip>,
}

impl Signer {
    /// How long the writer may wait for a message before it looks at the signing again.
    fn wait(&self) -> Duration {
        if self.asked.is_some() {
            return Duration::from_millis(20);
        }
        self.next
            .saturating_duration_since(std::time::Instant::now())
            .max(Duration::from_millis(1))
    }
}

impl Writer {
    /// Asks for the heads when a checkpoint is due, and signs one once they are answered.
    fn poll_checkpoint(&mut self) {
        use std::sync::mpsc::{TryRecvError, TrySendError};
        if self.closed.load(Ordering::SeqCst) {
            return;
        }
        let Some(signer) = self.signing.as_mut() else {
            return;
        };
        if let Some(asked) = &signer.asked {
            match asked.try_recv() {
                Ok(prepared) => {
                    signer.asked = None;
                    let wait = signer.sign_wait;
                    self.prepared(prepared, std::time::Instant::now() + wait);
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => signer.asked = None,
            }
            return;
        }
        let now = std::time::Instant::now();
        if now < signer.next {
            return;
        }
        signer.next = now + signer.interval;
        let (answer, asked) = std::sync::mpsc::sync_channel(1);
        match signer.jobs.try_send(Job::Prepare(answer)) {
            Ok(()) => signer.asked = Some(asked),
            Err(TrySendError::Full(_)) => {
                self.checkpoint_failed("the token is still signing the checkpoint before");
            }
            Err(TrySendError::Disconnected(_)) => {
                self.checkpoint_failed("the audit signer is gone");
            }
        }
    }

    /// At the shutdown's close, before the chain is closed: a last checkpoint, within the wait
    /// for one signature.
    fn last_checkpoint(&mut self) {
        let Some(signer) = self.signing.as_mut() else {
            return;
        };
        let deadline = std::time::Instant::now() + signer.sign_wait;
        let asked = match signer.asked.take() {
            Some(asked) => asked,
            None => {
                let (answer, asked) = std::sync::mpsc::sync_channel(1);
                if signer.jobs.try_send(Job::Prepare(answer)).is_err() {
                    self.checkpoint_failed("the token is still signing the checkpoint before");
                    return;
                }
                asked
            }
        };
        match asked.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now())) {
            Ok(prepared) => self.prepared(prepared, deadline),
            Err(_) => self.checkpoint_failed("timeout"),
        }
    }

    /// Writes `audit.checkpoint_failed` naming `error`, and logs it at `error`.
    fn checkpoint_failed(&mut self, error: &str) {
        error!(error = %error, "the heads of the audit chains were not signed");
        self.write(
            crate::domain::audit::checkpoint_failed_entry(error),
            Under::Unmarked,
        );
        self.commit();
    }

    /// Signs and writes the checkpoint `prepared` makes possible, the signature awaited until
    /// `deadline`.
    fn prepared(
        &mut self,
        prepared: Result<Option<Prepared>, String>,
        deadline: std::time::Instant,
    ) {
        match prepared {
            Err(e) => self.checkpoint_failed(&e),
            // Another process signs.
            Ok(None) => {}
            Ok(Some(prepared)) => self.checkpoint(prepared, deadline),
        }
    }

    /// The checkpoint itself: placed after everything written so far, signed, and written alone.
    /// One that is not signed by `deadline`, or not written, is taken back and never written
    /// again, as its signature covers its place.
    fn checkpoint(&mut self, prepared: Prepared, deadline: std::time::Instant) {
        use crate::domain::audit::Head;
        use crate::domain::audit::FS_CHAIN;
        if self.closed.load(Ordering::SeqCst) {
            return;
        }
        // The chain's head is what the store holds: everything before is written first.
        self.commit();
        if self.failing.load(Ordering::SeqCst) || !self.batch.is_empty() {
            return;
        }
        if self.follow_chain().is_err() {
            return;
        }
        let Some((label, key_sha256, jobs, mine)) = self.signing.as_ref().map(|signer| {
            (
                signer.label.clone(),
                signer.key_sha256.clone(),
                signer.jobs.clone(),
                signer.tip.clone(),
            )
        }) else {
            return;
        };
        let own = self.chain.clone().unwrap_or_else(|| FS_CHAIN.to_string());
        let tip = match (prepared.tip, mine) {
            (Some(read), Some(mine)) if mine.checkpoint_seq > read.checkpoint_seq => Some(mine),
            (None, mine) => mine,
            (read, _) => read,
        };
        let mut heads: Vec<Head> = prepared
            .heads
            .into_iter()
            .filter(|head| head.chain != own)
            .collect();
        let own_head = Head {
            chain: own.clone(),
            seq: self.seq,
            hash: self.prev.clone(),
            closed: false,
        };
        // Skipped when no chain grew since the newest checkpoint but by that checkpoint itself.
        if let Some((tip, named)) = tip.as_ref().and_then(|tip| tip.heads().map(|h| (tip, h))) {
            let own_unchanged = self.prev == tip.hash || named.contains(&own_head);
            if own_unchanged && heads.iter().all(|head| named.contains(head)) {
                return;
            }
        }
        heads.push(own_head);
        heads.sort();
        let (checkpoint_seq, checkpoint_prev) = tip.as_ref().map_or_else(
            || (1, GENESIS.to_string()),
            |tip| (tip.checkpoint_seq + 1, tip.hash.clone()),
        );
        let entry = crate::domain::audit::unsigned_entry(
            checkpoint_seq,
            &checkpoint_prev,
            &heads,
            &label,
            &key_sha256,
        );
        let (seq, prev) = (self.seq, self.prev.clone());
        let mut line = Line {
            seq: 0,
            text: String::new(),
            entry,
            time_ms: self.clock.now_ms(),
            unrecorded: 0,
            decided_under: Under::Unmarked,
            lost: 0,
        };
        self.place(&mut line);
        let signed = crate::domain::audit::signed_digest(&line.text).and_then(|digest| {
            let (answer, signature) = std::sync::mpsc::sync_channel(1);
            jobs.try_send(Job::Sign(digest, answer))
                .map_err(|_| "the token is still signing the checkpoint before".to_string())?;
            match signature
                .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
            {
                Ok(signed) => signed,
                Err(_) => Err("timeout".to_string()),
            }
        });
        (self.seq, self.prev) = (seq, prev.clone());
        let sig = match signed {
            Ok(sig) => sig,
            Err(e) => {
                self.checkpoint_failed(&e);
                return;
            }
        };
        line.entry.fields.insert(
            "sig".into(),
            Field::Text(base64::Engine::encode(
                &base64::engine::general_purpose::STANDARD,
                sig,
            )),
        );
        self.place(&mut line);
        let written = self
            .store
            .append_checkpoint(line.seq, &line.text, checkpoint_seq, &checkpoint_prev)
            .or_else(|e| {
                // A write whose answer was lost may have landed: then the chain holds it.
                let landed = self.chain.clone().is_some_and(|chain| {
                    self.store
                        .stored(&chain, line.seq)
                        .is_ok_and(|stored| stored.first() == Some(&line.text))
                });
                if landed {
                    Ok(())
                } else {
                    Err(e)
                }
            });
        match written {
            Ok(()) => {
                accepted(self.export.as_ref(), &line);
                if let Some(signer) = self.signing.as_mut() {
                    signer.tip = Some(Tip {
                        checkpoint_seq,
                        hash: self.prev.clone(),
                        line: Some(line.text),
                    });
                }
            }
            Err(e) => {
                (self.seq, self.prev) = (seq, prev);
                self.checkpoint_failed(&e);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::audit::{verify, Tail, REFUSALS_PER_SECOND, REFUSAL_KEYS};
    use serde_json::Value;
    use std::sync::Mutex;

    struct Manual(AtomicU64);

    impl Clock for Manual {
        fn now_ms(&self) -> u64 {
            self.0.load(Ordering::SeqCst)
        }
    }

    /// Files in memory: each a name and its lines.
    type Files = Arc<Mutex<Vec<(String, Vec<String>)>>>;

    #[derive(Clone, Default)]
    struct Memory(Files, Arc<AtomicBool>);

    impl AuditStore for Memory {
        fn tail(&mut self) -> Result<Option<Tail>, String> {
            let files = self.0.lock().expect("lock");
            Ok(files.iter().rev().find_map(|(_, lines)| {
                let last_line = lines.last()?.clone();
                let seq = |line: &String| {
                    serde_json::from_str::<Value>(line)
                        .ok()
                        .and_then(|value| value["seq"].as_u64())
                };
                let torn = seq(&last_line).is_none();
                Some(Tail {
                    last_seq: lines.iter().filter_map(seq).max().unwrap_or(0),
                    last_whole: lines
                        .iter()
                        .rev()
                        .find(|line| seq(line).is_some())
                        .filter(|_| torn)
                        .map(|line| line_hash(line)),
                    torn,
                    last_line,
                })
            }))
        }
        fn append(&mut self, seq: u64, lines: &[&str]) -> Result<(), String> {
            if self.1.load(Ordering::SeqCst) {
                return Err("disk full".into());
            }
            let mut files = self.0.lock().expect("lock");
            if files.is_empty() || files.last().is_some_and(|(name, _)| name.is_empty()) {
                files.retain(|(name, _)| !name.is_empty());
                files.push((format!("audit-{seq}.jsonl"), Vec::new()));
            }
            let file = &mut files.last_mut().expect("a file").1;
            file.extend(lines.iter().map(|line| (*line).to_string()));
            Ok(())
        }
        fn current_bytes(&self) -> u64 {
            let files = self.0.lock().expect("lock");
            files.last().map_or(0, |(_, lines)| {
                lines.iter().map(|l| l.len() as u64 + 1).sum()
            })
        }
        fn rotate(&mut self, keep: usize) -> Result<Vec<(String, String)>, String> {
            let mut files = self.0.lock().expect("lock");
            let mut deleted = Vec::new();
            while files.len() >= keep {
                let (name, lines) = files.remove(0);
                deleted.push((name, lines.last().cloned().unwrap_or_default()));
            }
            files.push((String::new(), Vec::new()));
            Ok(deleted)
        }
    }

    impl Memory {
        fn lines(&self) -> Vec<String> {
            self.0
                .lock()
                .expect("lock")
                .iter()
                .flat_map(|(_, lines)| lines.clone())
                .collect()
        }
    }

    fn clock() -> Arc<Manual> {
        Arc::new(Manual(AtomicU64::new(1_790_000_000_000)))
    }

    /// Waits until every entry queued so far is written; only a defect takes ten seconds.
    fn written(audit: &AuditLog) {
        assert!(
            audit.drain(Duration::from_secs(10)),
            "the queued entries were not written"
        );
    }

    /// Waits until `done` holds, for ten seconds at most; only a defect takes that long.
    fn until(what: &str, mut done: impl FnMut() -> bool) {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(std::time::Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn chain_of(memory: &Memory) -> Result<u64, String> {
        let lines = memory.lines();
        verify(
            lines
                .iter()
                .enumerate()
                .map(|(i, l)| (i.to_string(), l.as_str())),
        )
        .map(|held| held.entries)
    }

    /// A store that takes its time over every line, as a disk under load does.
    #[derive(Clone, Default)]
    struct Slow(Memory);

    impl AuditStore for Slow {
        fn tail(&mut self) -> Result<Option<Tail>, String> {
            self.0.tail()
        }
        fn append(&mut self, seq: u64, lines: &[&str]) -> Result<(), String> {
            std::thread::sleep(Duration::from_millis(2));
            self.0.append(seq, lines)
        }
        fn current_bytes(&self) -> u64 {
            self.0.current_bytes()
        }
        fn rotate(&mut self, keep: usize) -> Result<Vec<(String, String)>, String> {
            self.0.rotate(keep)
        }
    }

    /// Draining returns only once every entry queued before it is written, so the shutdown that
    /// follows it loses none of them.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn a_drain_returns_once_everything_queued_is_written() {
        let slow = Slow::default();
        let audit =
            AuditLog::start(Box::new(slow.clone()), Limits::default(), clock()).expect("start");
        for n in 0..50 {
            audit
                .record(Entry::new("admission.admitted", "admitted").with("n", n))
                .expect("record");
        }
        assert!(audit.drain(Duration::from_secs(10)));
        assert_eq!(slow.0.lines().len(), 50, "an entry was still queued");
        assert_eq!(chain_of(&slow.0), Ok(50));
    }

    /// A drain over a failing record says so, so the shutdown that follows does not pass the lost
    /// entries over in silence.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn a_drain_over_a_failing_record_answers_false() {
        let memory = Memory::default();
        let audit =
            AuditLog::start(Box::new(memory.clone()), Limits::default(), clock()).expect("start");
        memory.1.store(true, Ordering::SeqCst);
        audit
            .record(Entry::new("admission.admitted", "admitted"))
            .expect("queued");
        assert!(!audit.drain(Duration::from_secs(10)));
    }

    /// A store that counts its appends, each one sync to disk.
    #[derive(Clone, Default)]
    struct Counting(Memory, Arc<AtomicUsize>);

    impl AuditStore for Counting {
        fn tail(&mut self) -> Result<Option<Tail>, String> {
            self.0.tail()
        }
        fn append(&mut self, seq: u64, lines: &[&str]) -> Result<(), String> {
            self.1.fetch_add(1, Ordering::SeqCst);
            self.0.append(seq, lines)
        }
        fn current_bytes(&self) -> u64 {
            self.0.current_bytes()
        }
        fn rotate(&mut self, keep: usize) -> Result<Vec<(String, String)>, String> {
            self.0.rotate(keep)
        }
    }

    /// Entries that queue while the store is busy are synced together, in the order they were
    /// queued, so a flood empties the channel at more than the disk's sync rate.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn entries_queued_together_are_synced_together_in_order() {
        let counting = Counting::default();
        let audit =
            AuditLog::start(Box::new(counting.clone()), Limits::default(), clock()).expect("start");
        // The writer waits on the store while the test holds it, and the entries queue.
        let held = counting.0 .0.lock().expect("lock");
        for n in 0..100 {
            audit
                .record(Entry::new("admission.admitted", "admitted").with("n", n))
                .expect("record");
        }
        drop(held);
        assert!(audit.drain(Duration::from_secs(10)));
        // The writer may already be in an append of the first entry when the rest queue; the
        // rest go together. A sync per line would be a hundred.
        assert!(
            counting.1.load(Ordering::SeqCst) <= 2,
            "a hundred queued entries took a sync each"
        );
        let lines = counting.0.lines();
        let order: Vec<(u64, u64)> = lines
            .iter()
            .map(|l| {
                let value = serde_json::from_str::<Value>(l).expect("json");
                (
                    value["seq"].as_u64().expect("seq"),
                    value["n"].as_u64().expect("n"),
                )
            })
            .collect();
        assert_eq!(order, (1..=100).zip(0..100).collect::<Vec<_>>());
        assert_eq!(chain_of(&counting.0), Ok(100));
    }

    /// A batch is counted against the file it goes into: a file full before the batch ends is
    /// closed there, never filled past its limit by more than the line that reached it.
    /// Verifies: SEC-audit-records-chained, SRV-state-stores-contract-pair
    #[test]
    fn a_batch_rotates_where_a_single_line_would() {
        const MAX: u64 = 1_000;
        let memory = Memory::default();
        let limits = Limits {
            max_file_bytes: MAX,
            keep_files: 100,
        };
        let audit = AuditLog::start(Box::new(memory.clone()), limits, clock()).expect("start");
        let held = memory.0.lock().expect("lock");
        for n in 0..50 {
            audit
                .record(Entry::new("issuance.signed", "issued").with("n", n))
                .expect("record");
        }
        drop(held);
        assert!(audit.drain(Duration::from_secs(10)));
        let files = memory.0.lock().expect("lock").clone();
        let longest = files
            .iter()
            .flat_map(|(_, lines)| lines.iter().map(|l| l.len() as u64 + 1))
            .max()
            .expect("a line");
        assert!(files.len() > 1, "the record never rotated");
        for (name, lines) in &files {
            let bytes: u64 = lines.iter().map(|l| l.len() as u64 + 1).sum();
            assert!(bytes <= MAX + longest, "{name} holds {bytes} bytes");
        }
        assert_eq!(chain_of(&memory), Ok(50));
    }

    /// An append that fails loses every line of its batch, as it loses a single one: none of them
    /// is kept, each is counted unrecorded, and the chain goes on from the line before them.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn a_failed_append_loses_every_line_of_its_batch() {
        let memory = Memory::default();
        let audit =
            AuditLog::start(Box::new(memory.clone()), Limits::default(), clock()).expect("start");
        audit
            .record(Entry::new("admission.admitted", "admitted"))
            .expect("record");
        assert!(audit.drain(Duration::from_secs(10)));
        let held = memory.0.lock().expect("lock");
        for n in 0..5 {
            audit
                .record(Entry::new("admission.admitted", "admitted").with("n", n))
                .expect("record");
        }
        memory.1.store(true, Ordering::SeqCst);
        drop(held);
        assert!(!audit.drain(Duration::from_secs(10)));
        assert_eq!(
            memory.lines().len(),
            1,
            "a line of the failed batch was kept"
        );
        memory.1.store(false, Ordering::SeqCst);
        until("the writer never retried", || memory.lines().len() >= 2);
        let lines = memory.lines();
        assert!(lines[1].contains("audit.resumed"), "{lines:#?}");
        assert!(lines[1].contains("\"seq\":2"), "{}", lines[1]);
        assert!(lines[1].contains("\"unrecorded_before\":5"), "{}", lines[1]);
        assert_eq!(chain_of(&memory), Ok(2));
    }

    /// The export is handed every line once the store has accepted it, as the store holds it, in
    /// the order of the chain; the lines of a batch the store refused are lost, and none of them is
    /// exported.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn the_export_is_handed_each_line_the_store_accepted_as_it_holds_it() {
        let memory = Memory::default();
        let (sink, taken) = crate::stores::audit_export::test_sink();
        let audit = AuditLog::start_exporting(
            Box::new(memory.clone()),
            Limits::default(),
            clock(),
            None,
            Some(sink),
        )
        .expect("start");
        audit
            .record(Entry::new("admission.admitted", "admitted"))
            .expect("record");
        written(&audit);
        assert_eq!(taken.lines(), memory.lines());

        let held = memory.0.lock().expect("lock");
        for n in 0..3 {
            audit
                .record(Entry::new("admission.admitted", "admitted").with("n", n))
                .expect("record");
        }
        memory.1.store(true, Ordering::SeqCst);
        drop(held);
        assert!(!audit.drain(Duration::from_secs(10)));
        assert!(taken.lines().is_empty(), "a refused line was exported");

        memory.1.store(false, Ordering::SeqCst);
        until("the writer never retried", || memory.lines().len() >= 2);
        audit
            .record(Entry::new("admission.admitted", "admitted").with("n", 9))
            .expect("record");
        written(&audit);
        assert_eq!(taken.lines(), memory.lines()[1..].to_vec());
    }

    /// Verifies: SEC-audit-records-chained
    #[test]
    fn each_entry_carries_the_hash_of_the_one_before() {
        let memory = Memory::default();
        let audit =
            AuditLog::start(Box::new(memory.clone()), Limits::default(), clock()).expect("start");
        for n in 0..3 {
            audit
                .record(Entry::new("admission.admitted", "admitted").with("n", n))
                .expect("record");
        }
        written(&audit);
        let lines = memory.lines();
        assert_eq!(lines.len(), 3);
        assert!(
            lines[0].contains(&format!("\"prev\":\"{GENESIS}\"")),
            "{}",
            lines[0]
        );
        assert_eq!(chain_of(&memory), Ok(3));
        let mut tampered = lines.clone();
        tampered[1] = tampered[1].replace("\"n\":1", "\"n\":9");
        assert!(verify(
            tampered
                .iter()
                .enumerate()
                .map(|(i, l)| (i.to_string(), l.as_str()))
        )
        .is_err());
    }

    /// Verifies: SEC-audit-records-chained
    #[test]
    fn the_chain_survives_a_restart_and_a_rotation() {
        let memory = Memory::default();
        let limits = Limits {
            max_file_bytes: 300,
            keep_files: 2,
        };
        {
            let audit = AuditLog::start(Box::new(memory.clone()), limits, clock()).expect("start");
            for n in 0..4 {
                audit
                    .record(Entry::new("issuance.signed", "issued").with("n", n))
                    .expect("record");
            }
            written(&audit);
        }
        let audit = AuditLog::start(Box::new(memory.clone()), limits, clock()).expect("restart");
        for n in 4..8 {
            audit
                .record(Entry::new("issuance.signed", "issued").with("n", n))
                .expect("record");
        }
        written(&audit);
        let lines = memory.lines();
        assert!(
            lines.iter().any(|l| l.contains("audit.rotated")),
            "{lines:#?}"
        );
        let seqs: Vec<u64> = lines
            .iter()
            .map(|l| {
                serde_json::from_str::<Value>(l).expect("json")["seq"]
                    .as_u64()
                    .expect("seq")
            })
            .collect();
        assert!(seqs.windows(2).all(|w| w[1] == w[0] + 1), "{seqs:?}");
        // What is kept chains on from what was deleted.
        assert!(chain_of(&memory).is_ok(), "{lines:#?}");
    }

    /// Verifies: SEC-audit-records-chained
    #[test]
    fn a_truncated_file_is_recorded_as_a_broken_chain() {
        let memory = Memory::default();
        memory.0.lock().expect("lock").push((
            "audit-1.jsonl".into(),
            vec![
                "{\"seq\":7,\"prev\":\"00\"}".into(),
                "{\"seq\":8,\"prev\":\"00".into(),
            ],
        ));
        let audit =
            AuditLog::start(Box::new(memory.clone()), Limits::default(), clock()).expect("start");
        audit
            .record(Entry::new("admission.admitted", "admitted"))
            .expect("record");
        written(&audit);
        let lines = memory.lines();
        assert!(lines[2].contains("audit.chain_broken"), "{lines:#?}");
        assert!(
            lines[2].contains(&format!("\"prev\":\"{}\"", line_hash(&lines[1]))),
            "it chains on from the torn line"
        );
        assert!(
            lines[2].contains(&format!("\"last_whole\":\"{}\"", line_hash(&lines[0]))),
            "it names the last whole entry before the torn line: {}",
            lines[2]
        );
        assert!(
            lines[2].contains("\"seq\":8"),
            "it counts on from the last whole entry, never from 1: {}",
            lines[2]
        );
    }

    /// Verifies: SEC-audit-records-chained
    #[test]
    fn refusals_beyond_ten_a_second_are_aggregated_with_their_count() {
        ten_a_second_then_aggregated("admission.refused", "refused");
    }

    /// A connection cut below the write floor is recorded as a refusal: past ten a second from
    /// one peer, it is counted into its aggregate (SEC-tls13-transports-bounded §31).
    /// Verifies: SEC-tls13-transports-bounded, Q-2
    #[test]
    fn cuts_below_the_write_floor_are_aggregated_as_refusals() {
        ten_a_second_then_aggregated("write.stalled", "cut");
    }

    /// 25 entries of `event` with `outcome` from one peer within a second: ten are written, and an
    /// aggregate counts the other 15 once the second has passed.
    fn ten_a_second_then_aggregated(event: &str, outcome: &str) {
        let memory = Memory::default();
        let clock = clock();
        let audit = AuditLog::start(Box::new(memory.clone()), Limits::default(), clock.clone())
            .expect("start");
        for _ in 0..25 {
            audit.refusal(Entry::new(event, outcome).peer(Some("192.0.2.1".parse().expect("ip"))));
        }
        let named = format!("\"{event}\"");
        let aggregated = format!("{event}.aggregated");
        let refused =
            |memory: &Memory| memory.lines().iter().filter(|l| l.contains(&named)).count();
        until("the refusals queued were not written", || {
            refused(&memory) >= 10
        });
        // The aggregate is written once its second has passed, by the writer's own tick.
        clock.0.fetch_add(1_000, Ordering::SeqCst);
        until("no aggregate", || {
            memory.lines().iter().any(|l| l.contains(&aggregated))
        });
        let lines = memory.lines();
        let written = lines.iter().filter(|l| l.contains(&named)).count();
        assert_eq!(written, 10);
        let aggregate = lines
            .iter()
            .find(|l| l.contains(&aggregated))
            .expect("an aggregate");
        assert!(aggregate.contains("\"count\":15"), "{aggregate}");
    }

    /// A refusal of the rate limit never waits for its entry: one that finds the channel full is
    /// counted, and the next entry written says so in `unrecorded_before`.
    /// Verifies: SEC-tls13-transports-bounded, SEC-audit-records-chained, Q-2
    #[test]
    fn a_throttle_refusal_that_finds_the_channel_full_is_counted_unrecorded() {
        let memory = Memory::default();
        let audit =
            AuditLog::start(Box::new(memory.clone()), Limits::default(), clock()).expect("start");
        // The writer waits on the store while the test holds it, and the channel fills.
        let held = memory.0.lock().expect("lock");
        // It waits there with an entry it took: one it had not yet taken it could take out of the
        // channel between the admission refused below and the refusal, which would find room.
        audit
            .record(Entry::new("admission.admitted", "admitted"))
            .expect("room");
        until("the writer took no entry", || audit.pending() == 0);
        let mut queued = 0;
        while audit
            .record(Entry::new("admission.admitted", "admitted"))
            .is_ok()
        {
            queued += 1;
            assert!(queued <= CHANNEL_CAPACITY, "the channel never filled");
        }
        audit.refusal(
            Entry::new("agent_rate.throttled", "throttled")
                .peer(Some("192.0.2.1".parse().expect("ip")))
                .with("bucket", "host"),
        );
        drop(held);
        written(&audit);
        let lines = memory.lines();
        assert_eq!(lines.len(), queued + 1, "every admission queued is written");
        assert!(
            !lines.iter().any(|l| l.contains("agent_rate.throttled")),
            "the refusal found no room"
        );
        assert!(
            lines.iter().any(|l| l.contains("\"unrecorded_before\":2")),
            "the admission that found no room and the refusal are counted"
        );
    }

    /// A place held for an act's entry counts against the channel from the moment it is held: the
    /// entries queued after it find one place less, a place dropped unwritten gives it back, one
    /// written is queued though the channel is full by then, a place asked for while the channel
    /// is full is refused and counted, a drain waiting in the channel leaves the place held its
    /// room, and once the writer has taken everything no place is left counted.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn a_held_place_counts_against_the_channel_until_it_is_written_or_given_back() {
        let memory = Memory::default();
        let audit =
            AuditLog::start(Box::new(memory.clone()), Limits::default(), clock()).expect("start");
        let kept = audit.reserve().expect("a place");
        let given_back = audit.reserve().expect("a place");
        // The writer waits on the store while the test holds it, and the channel fills.
        let held = memory.0.lock().expect("lock");
        // It waits there with an entry it took: one it had not yet taken it could take out of the
        // channel at any later moment, and each count below would be one off.
        audit
            .record(Entry::new("admission.admitted", "admitted"))
            .expect("room");
        until("the writer took no entry", || audit.pending() == 2);
        let mut queued = 0;
        while audit
            .record(Entry::new("admission.admitted", "admitted"))
            .is_ok()
        {
            queued += 1;
            assert!(queued <= CHANNEL_CAPACITY, "the channel never filled");
        }
        assert_eq!(audit.pending(), CHANNEL_CAPACITY, "two places held");
        assert!(
            audit.reserve().is_err(),
            "a place while the channel is full"
        );
        drop(given_back);
        assert_eq!(audit.pending(), CHANNEL_CAPACITY - 1, "given back");
        audit
            .record(Entry::new("admission.admitted", "admitted"))
            .expect("the place given back is taken");
        assert!(audit
            .record(Entry::new("admission.admitted", "admitted"))
            .is_err());
        std::thread::scope(|scope| {
            // A drain waiting in the channel takes the room beyond the entries, not the place held.
            // It waits for a full channel to be written, which takes this store seconds on a
            // loaded host; only a defect takes a minute.
            let drained = scope.spawn(|| audit.drain(Duration::from_secs(60)));
            until("the drain was not queued", || {
                audit.pending() == CHANNEL_CAPACITY + 1
            });
            kept.write(Entry::new("revocation.revoked", "revoked").with("serial", "abc123"));
            drop(held);
            assert!(drained.join().expect("drain"), "written");
        });
        written(&audit);
        let lines = memory.lines();
        assert!(
            lines.iter().any(|l| l.contains("\"revocation.revoked\"")),
            "the held place was written"
        );
        assert_eq!(audit.pending(), 0, "every place given back");
        audit
            .record(Entry::new("admission.admitted", "admitted"))
            .expect("room again");
        written(&audit);
        let told: Vec<String> = memory
            .lines()
            .into_iter()
            .filter(|l| l.contains("unrecorded_before"))
            .collect();
        assert!(
            told.len() == 1 && told[0].contains("\"unrecorded_before\":3"),
            "the place refused and the two admissions refused are counted: {told:?}"
        );
    }

    /// The shutdown's close gives no place once it began, fails while a place is still held when
    /// its bound runs out, and otherwise waits for the place to be written before it closes.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn the_close_waits_for_the_places_held_and_gives_none_once_it_began() {
        let memory = Memory::default();
        let audit =
            AuditLog::start(Box::new(memory.clone()), Limits::default(), clock()).expect("start");
        let kept = audit.reserve().expect("a place");
        assert!(
            !audit.close(Duration::from_millis(50)),
            "closed with a place held"
        );
        assert!(audit.reserve().is_err(), "a place once the close began");
        std::thread::scope(|scope| {
            let closing = scope.spawn(|| audit.close(Duration::from_secs(10)));
            kept.write(Entry::new("revocation.revoked", "revoked").with("serial", "abc123"));
            assert!(closing.join().expect("close"), "closed");
        });
        assert!(
            memory
                .lines()
                .iter()
                .any(|l| l.contains("\"revocation.revoked\"")),
            "the place was written before the close ended"
        );
    }

    /// A flood of refusals — from one peer, and from as many peers as the channel holds entries —
    /// never leaves an admission without room for its record, even while the writer is stalled.
    /// Verifies: SEC-audit-records-chained, Q-2
    #[test]
    fn a_flood_of_refusals_leaves_room_for_every_other_record() {
        let memory = Memory::default();
        let clock = clock();
        let audit = AuditLog::start(Box::new(memory.clone()), Limits::default(), clock.clone())
            .expect("start");
        // The writer waits on the store while the test holds it, as it would on a slow disk.
        let held = memory.0.lock().expect("lock");
        for _ in 0..CHANNEL_CAPACITY * 2 {
            audit.refusal(
                Entry::new("operator.refused", "refused")
                    .peer(Some("192.0.2.1".parse().expect("ip"))),
            );
        }
        for n in 0..u32::try_from(CHANNEL_CAPACITY * 2).expect("fits") {
            audit.refusal(
                Entry::new("operator.refused", "refused")
                    .peer(Some(std::net::Ipv4Addr::from(0x0a00_0000 + n).into())),
            );
        }
        assert_eq!(
            audit.record(Entry::new("admission.admitted", "admitted")),
            Ok(()),
            "an admission found the channel full of refusals"
        );
        drop(held);
        // Once the second has passed, the one peer's flood is ten lines and an aggregate.
        clock.0.fetch_add(1_000, Ordering::SeqCst);
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let aggregate = loop {
            let lines = memory.lines();
            if let Some(aggregate) = lines
                .iter()
                .find(|l| l.contains("operator.refused.aggregated") && l.contains("192.0.2.1"))
            {
                break aggregate.clone();
            }
            assert!(std::time::Instant::now() < deadline, "no aggregate");
            std::thread::sleep(Duration::from_millis(20));
        };
        assert!(
            aggregate.contains(&format!("\"count\":{}", CHANNEL_CAPACITY * 2 - 10)),
            "{aggregate}"
        );
        let written = memory
            .lines()
            .iter()
            .filter(|l| l.contains("\"operator.refused\"") && l.contains("\"192.0.2.1\""))
            .count();
        assert_eq!(written, REFUSALS_PER_SECOND as usize);
    }

    /// While the writer is stalled, the refusals it has yet to account for are counted for a
    /// bounded number of events and peers; a refusal of one more is unrecorded, not remembered.
    /// The bound is on memory, which no interface shows, so the table is looked at directly.
    /// Verifies: SEC-audit-records-chained, Q-2
    #[test]
    fn a_stalled_writer_counts_refusals_for_a_bounded_number_of_peers() {
        let memory = Memory::default();
        let audit =
            AuditLog::start(Box::new(memory.clone()), Limits::default(), clock()).expect("start");
        let held = memory.0.lock().expect("lock");
        for n in 0..u32::try_from(REFUSAL_KEYS * 3).expect("fits") {
            audit.refusal(
                Entry::new("operator.refused", "refused")
                    .peer(Some(std::net::Ipv4Addr::from(0x0a00_0000 + n).into())),
            );
        }
        assert!(
            audit.refusals.lock().expect("lock").len() <= REFUSAL_KEYS,
            "every peer of a stalled writer is remembered"
        );
        drop(held);
    }

    /// Verifies: SEC-audit-records-chained
    #[test]
    fn a_write_that_fails_refuses_until_one_succeeds() {
        let memory = Memory::default();
        let audit =
            AuditLog::start(Box::new(memory.clone()), Limits::default(), clock()).expect("start");
        memory.1.store(true, Ordering::SeqCst);
        audit
            .record(Entry::new("admission.admitted", "admitted"))
            .expect("queued");
        assert!(
            !audit.drain(Duration::from_secs(10)),
            "the failed write went unnoticed"
        );
        assert_eq!(
            audit.record(Entry::new("admission.admitted", "admitted")),
            Err(Unavailable)
        );
        memory.1.store(false, Ordering::SeqCst);
        // The writer tries again on its own tick, and its first line that lands resumes the record.
        until("the writer never retried", || {
            memory.lines().iter().any(|l| l.contains("audit.resumed"))
        });
        // The line is in the store a moment before the writer clears its failure; a drain is
        // answered after that, on the writer's own thread.
        written(&audit);
        audit
            .record(Entry::new("admission.admitted", "admitted"))
            .expect("recording works again once the store does");
        written(&audit);
        let resumed = memory
            .lines()
            .into_iter()
            .find(|l| l.contains("audit.resumed"))
            .expect("a resumption entry");
        assert!(resumed.contains("\"unrecorded_before\":2"), "{resumed}");
    }

    /// A signer for the writer's tests: its signature is no real one, it may refuse, and it may
    /// take its time.
    struct Fake {
        refuse: bool,
        delay: Duration,
        signed: Arc<AtomicU64>,
    }

    impl crate::trust::signing::CheckpointSigner for Fake {
        fn label(&self) -> &str {
            "audit"
        }
        fn public_key_der(&self) -> Vec<u8> {
            vec![1, 2, 3]
        }
        fn sign_digest(&self, _: &[u8]) -> Result<Vec<u8>, String> {
            std::thread::sleep(self.delay);
            self.signed.fetch_add(1, Ordering::SeqCst);
            if self.refuse {
                return Err("CKR_DEVICE_ERROR".to_string());
            }
            Ok(vec![0x30, 0x00])
        }
    }

    fn signing_with(fake: Fake, interval: Duration) -> Signing {
        Signing {
            signer: Arc::new(fake),
            source: Box::new(crate::stores::checkpoint::OneChain::new(None)),
            interval,
            sign_wait: Duration::from_millis(300),
        }
    }

    fn events(memory: &Memory, event: &str) -> Vec<Value> {
        memory
            .lines()
            .iter()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter(|value| value["event"] == event)
            .collect()
    }

    /// A checkpoint is written once an interval has passed, naming the head of the chain, the
    /// entry before it, and following the one before; none is written while nothing grew; and the
    /// shutdown's close writes a last one.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn a_checkpoint_names_the_head_each_interval_and_at_the_close() {
        let memory = Memory::default();
        let signed = Arc::new(AtomicU64::new(0));
        let fake = Fake {
            refuse: false,
            delay: Duration::ZERO,
            signed: signed.clone(),
        };
        let audit = AuditLog::start_signing(
            Box::new(memory.clone()),
            Limits::default(),
            clock(),
            None,
            None,
            Some(signing_with(fake, Duration::from_millis(200))),
        )
        .expect("start");
        audit
            .record(Entry::new("host.admitted", "admitted"))
            .expect("record");
        until("a checkpoint after the entry", || {
            events(&memory, crate::domain::audit::CHECKPOINT).len() == 1
        });
        let lines = memory.lines();
        let at = lines
            .iter()
            .position(|line| line.contains("\"event\":\"audit.checkpoint\""))
            .expect("the checkpoint");
        let parsed = crate::domain::audit::parse_checkpoint(&lines[at]).expect("checkpoint");
        assert_eq!(parsed.checkpoint_seq, 1);
        assert_eq!(parsed.checkpoint_prev, GENESIS);
        assert_eq!(
            parsed.heads,
            vec![crate::domain::audit::Head {
                chain: crate::domain::audit::FS_CHAIN.to_string(),
                seq: u64::try_from(at).expect("seq"),
                hash: line_hash(&lines[at - 1]),
                closed: false,
            }],
            "the head is the entry before the checkpoint"
        );
        assert_eq!(parsed.key_label, "audit");
        // Nothing grew: several intervals pass without another checkpoint.
        std::thread::sleep(Duration::from_millis(700));
        assert_eq!(events(&memory, crate::domain::audit::CHECKPOINT).len(), 1);
        audit
            .record(Entry::new("host.admitted", "admitted"))
            .expect("record");
        until("a checkpoint after the next entry", || {
            events(&memory, crate::domain::audit::CHECKPOINT).len() == 2
        });
        audit
            .record(Entry::new("host.admitted", "admitted"))
            .expect("record");
        assert!(audit.close(Duration::from_secs(5)));
        let checkpoints = events(&memory, crate::domain::audit::CHECKPOINT);
        assert_eq!(checkpoints.len(), 3, "the close wrote a last one");
        let last = memory.lines().last().cloned().expect("a line");
        assert!(last.contains("\"event\":\"audit.checkpoint\""), "{last}");
        let lines = memory.lines();
        let second = lines
            .iter()
            .filter(|line| line.contains("\"event\":\"audit.checkpoint\""))
            .nth(1)
            .expect("the second");
        let parsed = crate::domain::audit::parse_checkpoint(&last).expect("checkpoint");
        assert_eq!(parsed.checkpoint_seq, 3);
        let second = crate::domain::audit::parse_checkpoint(second).expect("second");
        assert_eq!(second.checkpoint_seq, 2);
        assert_eq!(chain_of(&memory).map(|_| ()), Ok(()));
    }

    /// A token that refuses to sign, or does not sign in time, leaves `audit.checkpoint_failed`
    /// naming why, and decisions are recorded meanwhile.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn a_token_that_does_not_sign_leaves_checkpoint_failed_and_decisions_go_on() {
        for (refuse, delay, why) in [
            (true, Duration::ZERO, "CKR_DEVICE_ERROR"),
            (false, Duration::from_secs(2), "timeout"),
        ] {
            let memory = Memory::default();
            let fake = Fake {
                refuse,
                delay,
                signed: Arc::default(),
            };
            let audit = AuditLog::start_signing(
                Box::new(memory.clone()),
                Limits::default(),
                clock(),
                None,
                None,
                Some(signing_with(fake, Duration::from_secs(60))),
            )
            .expect("start");
            audit
                .record(Entry::new("host.admitted", "admitted"))
                .expect("record");
            until("checkpoint_failed", || {
                !events(&memory, crate::domain::audit::CHECKPOINT_FAILED).is_empty()
            });
            for _ in 0..20 {
                audit
                    .record(Entry::new("host.admitted", "admitted"))
                    .expect("a decision is recorded while the token does not sign");
            }
            written(&audit);
            let failed = events(&memory, crate::domain::audit::CHECKPOINT_FAILED);
            assert_eq!(failed[0]["error"], why, "{failed:?}");
            assert!(events(&memory, crate::domain::audit::CHECKPOINT).is_empty());
            assert_eq!(chain_of(&memory).map(|_| ()), Ok(()));
        }
    }

    /// A signer whose end takes a moment, as the last session of a token closed does.
    struct Leaving {
        gone: Arc<AtomicBool>,
        /// Set once the token was asked for a signature.
        asked: Arc<AtomicBool>,
        /// Held by the test while the token is to stay at work.
        at_work: Arc<Mutex<()>>,
    }

    impl crate::trust::signing::CheckpointSigner for Leaving {
        fn label(&self) -> &str {
            "audit"
        }
        fn public_key_der(&self) -> Vec<u8> {
            vec![1, 2, 3]
        }
        fn sign_digest(&self, _: &[u8]) -> Result<Vec<u8>, String> {
            self.asked.store(true, Ordering::SeqCst);
            drop(self.at_work.lock());
            Ok(vec![0x30, 0x00])
        }
    }

    impl Drop for Leaving {
        fn drop(&mut self) {
            // timed: the signer's end must outlast a close that does not wait for it
            std::thread::sleep(Duration::from_millis(200));
            self.gone.store(true, Ordering::SeqCst);
        }
    }

    /// The shutdown's close returns once the thread that signs has let go of the signer, so no
    /// thread is in the token's module when the process exits. One the token holds past the
    /// timeout does not hold the close, and what the close answers is the record's alone.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn the_shutdowns_close_waits_for_the_signer_to_end() {
        let start = |at_work: &Arc<Mutex<()>>| {
            let gone = Arc::new(AtomicBool::new(false));
            let asked = Arc::new(AtomicBool::new(false));
            let signing = Signing {
                signer: Arc::new(Leaving {
                    gone: gone.clone(),
                    asked: asked.clone(),
                    at_work: at_work.clone(),
                }),
                source: Box::new(crate::stores::checkpoint::OneChain::new(None)),
                interval: Duration::from_secs(60),
                // timed: the close gives the last checkpoint up after it, while the token is at work
                sign_wait: Duration::from_millis(500),
            };
            let memory = Memory::default();
            let audit = AuditLog::start_signing(
                Box::new(memory),
                Limits::default(),
                clock(),
                None,
                None,
                Some(signing),
            )
            .expect("start");
            audit
                .record(Entry::new("host.admitted", "admitted"))
                .expect("record");
            until("a signature asked of the token", || {
                asked.load(Ordering::SeqCst)
            });
            (audit, gone)
        };
        let at_work = Arc::new(Mutex::new(()));
        let (audit, gone) = start(&at_work);
        assert!(audit.close(Duration::from_secs(30)));
        assert!(gone.load(Ordering::SeqCst), "the signer is let go of");

        let held = at_work.lock().expect("at work");
        let (audit, gone) = start(&at_work);
        assert!(audit.close(Duration::from_secs(2)), "the record is closed");
        assert!(!gone.load(Ordering::SeqCst), "the token is still at work");
        drop(held);
    }

    /// A rotation that deletes a file holding checkpoints names the last of them, and the writer
    /// started on what is left goes on from it.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn a_rotation_names_the_last_checkpoint_it_deleted() {
        let dir = tempfile::tempdir().expect("dir");
        let limits = Limits {
            max_file_bytes: 2048,
            keep_files: 2,
        };
        let fake = || Fake {
            refuse: false,
            delay: Duration::ZERO,
            signed: Arc::default(),
        };
        let audit = AuditLog::start_signing(
            Box::new(crate::stores::fs::FsAuditStore::open(dir.path()).expect("store")),
            limits,
            clock(),
            None,
            None,
            Some(signing_with(fake(), Duration::from_millis(50))),
        )
        .expect("start");
        let audit_dir = dir.path().join(crate::stores::fs::AUDIT);
        let rotated = || {
            crate::stores::fs::audit_lines(
                &crate::stores::fs::audit_files(&audit_dir).expect("files"),
            )
            .expect("lines")
            .into_iter()
            .filter_map(|(_, line)| serde_json::from_str::<Value>(&line).ok())
            .filter(|value| {
                value["event"] == "audit.rotated" && value.get("checkpoint_seq").is_some()
            })
            .collect::<Vec<_>>()
        };
        let mut n = 0u64;
        until("a rotation that deleted a checkpoint", || {
            n += 1;
            audit
                .record(Entry::new("host.admitted", "admitted").with("n", n))
                .expect("record");
            std::thread::sleep(Duration::from_millis(20));
            !rotated().is_empty()
        });
        assert!(audit.close(Duration::from_secs(5)));
        drop(audit);
        let tip = crate::stores::fs::last_audit_checkpoint(&audit_dir)
            .expect("read")
            .expect("a checkpoint");
        let named = rotated();
        let last = named.last().expect("named");
        assert!(tip.checkpoint_seq > last["checkpoint_seq"].as_u64().expect("seq"));
    }
}
