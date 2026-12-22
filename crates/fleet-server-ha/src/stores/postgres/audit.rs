//! The audit record on PostgreSQL, one hash chain per lease
//! (SEC-audit-records-chained): the adapter
//! behind [`AuditStore`], the opening and closing of chains that a lease's take and renewal do in
//! their own transactions, and `server-ha audit-verify --config`.
//!
//! A chain is named by the instance id of the lease that opened it, a random UUID drawn with each
//! lease. Its record and its first entry, `audit.chain_opened`, are written in the transaction that
//! takes the lease; the instance's writer appends every other entry of it. An orderly shutdown
//! closes the chain with `audit.chain_closed`; the instance that takes over a lapsed lease closes
//! that lease's chain in the transaction that removes the lease. The store refuses an entry to a
//! closed chain and to the chain of a lease that is no longer live, so an instance that was cut off
//! cannot extend its chain afterwards.

use std::path::Path;
use std::sync::Arc;

use super::Cached as GenericClient;

use super::{client, sql, Database};
use fleet_server::domain::audit::{line_hash, render, AuditStore, Chain, ChainWalk, Tail, GENESIS};

/// The entries read in one round trip while a chain is walked.
const PAGE: i64 = 5000;

/// The chain of the lease held, in the database.
pub struct PgAuditStore {
    database: Arc<Database>,
    held: fleet_server::domain::lease::Held,
    /// The chain [`chain`](AuditStore::chain) answered last.
    chain: Option<String>,
}

impl PgAuditStore {
    /// The store on `database`, writing into the chain of the lease `held` names.
    #[must_use]
    pub fn new(database: Arc<Database>, held: fleet_server::domain::lease::Held) -> Self {
        PgAuditStore {
            database,
            held,
            chain: None,
        }
    }

    /// Writes `lines` from `seq` on into the chain of the lease held, closing it with `closing`.
    /// A `checkpoint`, its `checkpoint_seq` and the hash of the checkpoint before, is the one line
    /// written: it is inserted only while the newest checkpoint is that one, and the head row moves
    /// to it in the same transaction
    /// (SEC-audit-records-chained §11).
    fn write(
        &mut self,
        seq: u64,
        lines: &[&str],
        closing: bool,
        checkpoint: Option<(u64, String)>,
    ) -> Result<(), String> {
        let Some(chain) = self.chain.clone() else {
            return Err("no lease is held, so there is no chain to write into".to_string());
        };
        let lines: Vec<String> = lines.iter().map(|line| (*line).to_string()).collect();
        let first = super::signed(seq);
        self.database
            .run_writing(lines.len(), move |pool| async move {
                let mut client = client(&pool).await?;
                let transaction = client.transaction().await.map_err(sql)?;
                let closed = transaction
                    .query_opt(
                        "SELECT closed_hash FROM audit_chains WHERE id = $1::text::uuid \
                         FOR UPDATE",
                        &[&chain],
                    )
                    .await
                    .map_err(sql)?;
                let count = i64::try_from(lines.len()).unwrap_or(i64::MAX);
                match closed.map(|row| row.get::<_, Option<String>>(0)) {
                    None => return Err(format!("the audit chain {chain} does not exist")),
                    Some(Some(_)) => return Err(format!("the audit chain {chain} is closed")),
                    Some(None) => {}
                }
                let live = transaction
                    .query_opt(
                        "SELECT 1 FROM leases WHERE instance_id = $1::text::uuid \
                         AND expires_at > now()",
                        &[&chain],
                    )
                    .await
                    .map_err(sql)?;
                if live.is_none() {
                    return Err(format!(
                        "the lease of the audit chain {chain} is no longer held"
                    ));
                }
                let last: i64 = transaction
                    .query_one(
                        "SELECT coalesce(max(seq), 0) FROM audit_entries \
                         WHERE chain = $1::text::uuid",
                        &[&chain],
                    )
                    .await
                    .map_err(sql)?
                    .get(0);
                // A write whose answer was lost may have landed, and lines queued since joined the
                // batch: the lines already stored are the batch's first ones, and only the rest is
                // written.
                let landed = last - (first - 1);
                if !(0..=count).contains(&landed) {
                    return Err(format!(
                        "the audit chain {chain} ends at entry {last}, not at {}",
                        first - 1
                    ));
                }
                if landed > 0 {
                    let stored: Option<String> = transaction
                        .query_opt(
                            "SELECT line FROM audit_entries WHERE chain = $1::text::uuid \
                             AND seq = $2",
                            &[&chain, &last],
                        )
                        .await
                        .map_err(sql)?
                        .map(|row| row.get(0));
                    let index = usize::try_from(landed - 1).unwrap_or(usize::MAX);
                    if stored.as_deref() != lines.get(index).map(String::as_str) {
                        return Err(format!(
                            "the audit chain {chain} ends at entry {last} on a line this \
                             instance did not write there, so the database was restored or \
                             changed behind it: run server-ha audit-verify --config to see where \
                             the chain breaks, and restart this instance so that it writes into \
                             a chain of a new lease"
                        ));
                    }
                }
                let all_last = lines.last().cloned();
                let rest = usize::try_from(landed).unwrap_or(usize::MAX);
                let lines = lines[rest..].to_vec();
                let first = first + landed;
                let seqs: Vec<i64> = (first..first + count - landed).collect();
                match (&checkpoint, lines.as_slice()) {
                    (Some((checkpoint_seq, checkpoint_prev)), [line]) => {
                        let newest = transaction
                            .query_one(
                                "SELECT seq, hash FROM audit_checkpoint_head FOR UPDATE",
                                &[],
                            )
                            .await
                            .map_err(sql)?;
                        let (newest_seq, newest_hash) =
                            (newest.get::<_, i64>(0), newest.get::<_, String>(1));
                        let checkpoint_seq = super::signed(*checkpoint_seq);
                        if newest_seq != checkpoint_seq - 1 || newest_hash != *checkpoint_prev {
                            return Err(format!(
                                "checkpoint {checkpoint_seq} does not follow the newest \
                                 checkpoint, {newest_seq}: another instance signed first"
                            ));
                        }
                        transaction
                            .execute(
                                "INSERT INTO audit_entries (chain, seq, line, checkpoint_seq) \
                                 VALUES ($1::text::uuid, $2, $3, $4)",
                                &[&chain, &first, line, &checkpoint_seq],
                            )
                            .await
                            .map_err(sql)?;
                        transaction
                            .execute(
                                "UPDATE audit_checkpoint_head SET seq = $1, hash = $2",
                                &[&checkpoint_seq, &line_hash(line)],
                            )
                            .await
                            .map_err(sql)?;
                        // The closed chains it names are named once.
                        let closed: Vec<String> =
                            fleet_server::domain::audit::parse_checkpoint(line)
                                .map(|parsed| parsed.heads)
                                .unwrap_or_default()
                                .into_iter()
                                .filter(|head| head.closed)
                                .map(|head| head.chain)
                                .collect();
                        transaction
                            .execute(
                                "UPDATE audit_chains SET named_closed_by = $1 \
                                 WHERE id::text = ANY($2) AND named_closed_by IS NULL",
                                &[&checkpoint_seq, &closed],
                            )
                            .await
                            .map_err(sql)?;
                    }
                    _ => {
                        transaction
                            .execute(
                                "INSERT INTO audit_entries (chain, seq, line) \
                                 SELECT $1::text::uuid, seq, line \
                                 FROM unnest($2::bigint[], $3::text[]) AS entry (seq, line)",
                                &[&chain, &seqs, &lines],
                            )
                            .await
                            .map_err(sql)?;
                    }
                }
                if closing {
                    let hash = all_last.map(|line| line_hash(&line)).unwrap_or_default();
                    transaction
                        .execute(
                            "UPDATE audit_chains SET closed_at = now(), closed_hash = $2 \
                             WHERE id = $1::text::uuid",
                            &[&chain, &hash],
                        )
                        .await
                        .map_err(sql)?;
                }
                transaction.commit().await.map_err(sql)
            })
    }
}

impl AuditStore for PgAuditStore {
    fn chain(&mut self) -> Chain {
        self.chain = self.held.borrow().clone();
        self.chain.clone().map_or(Chain::Unleased, Chain::Lease)
    }

    fn tail(&mut self) -> Result<Option<Tail>, String> {
        let Some(chain) = self.chain.clone() else {
            return Ok(None);
        };
        let last = self.database.run(move |pool| async move {
            let client = client(&pool).await?;
            Ok(client
                .query_opt(
                    "SELECT seq, line FROM audit_entries WHERE chain = $1::text::uuid \
                     ORDER BY seq DESC LIMIT 1",
                    &[&chain],
                )
                .await
                .map_err(sql)?
                .map(|row| (row.get::<_, i64>(0), row.get::<_, String>(1))))
        })?;
        Ok(last.map(|(seq, last_line)| Tail {
            last_line,
            last_seq: super::unsigned(seq),
            torn: false,
            last_whole: None,
        }))
    }

    fn append(&mut self, seq: u64, lines: &[&str]) -> Result<(), String> {
        self.write(seq, lines, false, None)
    }

    fn append_checkpoint(
        &mut self,
        seq: u64,
        line: &str,
        checkpoint_seq: u64,
        checkpoint_prev: &str,
    ) -> Result<(), String> {
        self.write(
            seq,
            &[line],
            false,
            Some((checkpoint_seq, checkpoint_prev.to_string())),
        )
    }

    fn close(&mut self, seq: u64, lines: &[&str]) -> Result<(), String> {
        self.write(seq, lines, true, None)
    }

    fn stored(&mut self, chain: &str, seq: u64) -> Result<Vec<String>, String> {
        let (chain, from) = (chain.to_string(), super::signed(seq));
        self.database.run(move |pool| async move {
            let client = client(&pool).await?;
            Ok(client
                .query(
                    "SELECT line FROM audit_entries WHERE chain = $1::text::uuid AND seq >= $2 \
                     ORDER BY seq",
                    &[&chain, &from],
                )
                .await
                .map_err(sql)?
                .iter()
                .map(|row| row.get(0))
                .collect())
        })
    }

    fn current_bytes(&self) -> u64 {
        0
    }

    fn rotate(&mut self, _keep: usize) -> Result<Vec<(String, String)>, String> {
        Ok(Vec::new())
    }
}

/// A line written into a chain inside a lease's transaction, emitted as the `tracing` copy once
/// that transaction commits.
#[derive(Clone, Debug)]
pub(crate) struct Written {
    seq: u64,
    event: &'static str,
    line: String,
    time_ms: u64,
}

impl Written {
    /// Emits the `tracing` copy of the line (SEC-audit-records-chained §6), and hands it to `export` where
    /// `[audit.export]` names a receiver
    /// (SEC-audit-records-chained §15).
    pub(crate) fn emit(&self, export: Option<&fleet_server::stores::audit_export::Sink>) {
        fleet_server::stores::audit_log::emit(self.seq, self.event, "recorded", &self.line);
        if let Some(export) = export {
            export.offer(self.event, &self.line, self.time_ms);
        }
    }
}

fn now_ms() -> u64 {
    u64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis(),
    )
    .unwrap_or(u64::MAX)
}

/// Opens the chain of the lease `chain`, held on `host`: its record, and its first entry
/// `audit.chain_opened`, with 64 zeros as `prev`. The first chain the store ever opens names the
/// archive's last entry as its predecessor, where a move from files recorded one.
///
/// `files` is the end of the file record a Server on PostgreSQL kept under `data_dir/audit/`
/// before its record moved into the database
/// ([`Terms::archive`](super::lease::Terms::archive)): with no chain and no archive recorded yet,
/// it is recorded as the archive here, as `server-ha migrate-to-postgres` records one, and named as
/// the predecessor.
pub(crate) async fn open_chain(
    transaction: &impl GenericClient,
    chain: &str,
    host: &str,
    files: Option<&(u64, String)>,
) -> Result<Written, String> {
    let first: bool = transaction
        .query_one("SELECT NOT EXISTS (SELECT 1 FROM audit_chains)", &[])
        .await
        .map_err(sql)?
        .get(0);
    let mut entry = fleet_server::domain::audit::chain_opened_entry(chain, host);
    if first {
        if let Some((seq, hash)) = files {
            transaction
                .execute(
                    "INSERT INTO audit_archive (seq, hash) VALUES ($1, $2) \
                     ON CONFLICT (singleton) DO NOTHING",
                    &[&super::signed(*seq), hash],
                )
                .await
                .map_err(sql)?;
        }
        if let Some(row) = transaction
            .query_opt("SELECT seq, hash FROM audit_archive", &[])
            .await
            .map_err(sql)?
        {
            entry = fleet_server::domain::audit::after_predecessor(
                entry,
                super::unsigned(row.get::<_, i64>(0)),
                row.get::<_, String>(1),
            );
        }
    }
    let time_ms = now_ms();
    let line = render(1, time_ms, &entry, GENESIS);
    transaction
        .execute(
            "INSERT INTO audit_chains (id, host, opened_at) VALUES ($1::text::uuid, $2, now())",
            &[&chain, &host],
        )
        .await
        .map_err(sql)?;
    transaction
        .execute(
            "INSERT INTO audit_entries (chain, seq, line) VALUES ($1::text::uuid, 1, $2)",
            &[&chain, &line],
        )
        .await
        .map_err(sql)?;
    Ok(Written {
        seq: 1,
        event: "audit.chain_opened",
        line,
        time_ms,
    })
}

/// Why the chain of a lease taken over is closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ended {
    /// The lease lapsed: `reason` `lease_lapsed`.
    Lapsed,
    /// The lease had not lapsed, but its holder had to be alone and its lock is free, so its
    /// process is gone: `reason` `holder_gone`.
    HolderGone,
}

impl Ended {
    fn reason(self) -> &'static str {
        match self {
            Ended::Lapsed => fleet_server::domain::audit::CLOSED_LEASE_LAPSED,
            Ended::HolderGone => fleet_server::domain::audit::CLOSED_HOLDER_GONE,
        }
    }
}

/// Closes the chain of the lease `chain` taken over, for the instance whose own chain is
/// `closed_by`
/// (SRV-instances-share-one-database §18):
/// `audit.chain_closed` with the `reason` `ended` names after its last entry, and that
/// entry's hash and the time in its record
/// (SEC-audit-records-chained §7).
/// A chain already closed, or a lease that opened none, is left as it is.
pub(crate) async fn close_lapsed(
    transaction: &impl GenericClient,
    chain: &str,
    closed_by: &str,
    ended: Ended,
) -> Result<Option<Written>, String> {
    let open = transaction
        .query_opt(
            "SELECT closed_hash IS NULL FROM audit_chains WHERE id = $1::text::uuid FOR UPDATE",
            &[&chain],
        )
        .await
        .map_err(sql)?
        .is_some_and(|row| row.get::<_, bool>(0));
    if !open {
        return Ok(None);
    }
    let tail = transaction
        .query_opt(
            "SELECT seq, line FROM audit_entries WHERE chain = $1::text::uuid \
             ORDER BY seq DESC LIMIT 1",
            &[&chain],
        )
        .await
        .map_err(sql)?
        .map(|row| Tail {
            last_line: row.get::<_, String>(1),
            last_seq: super::unsigned(row.get::<_, i64>(0)),
            torn: false,
            last_whole: None,
        });
    let (seq, prev) = fleet_server::domain::audit::chain_start(tail.as_ref());
    let seq = super::signed(seq);
    let entry = fleet_server::domain::audit::chain_closed_entry(ended.reason())
        .with("chain", chain)
        .with("closed_by", closed_by);
    let time_ms = now_ms();
    let line = render(super::unsigned(seq + 1), time_ms, &entry, &prev);
    transaction
        .execute(
            "INSERT INTO audit_entries (chain, seq, line) VALUES ($1::text::uuid, $2, $3)",
            &[&chain, &(seq + 1), &line],
        )
        .await
        .map_err(sql)?;
    transaction
        .execute(
            "UPDATE audit_chains SET closed_at = now(), closed_hash = $2 WHERE id = $1::text::uuid",
            &[&chain, &line_hash(&line)],
        )
        .await
        .map_err(sql)?;
    Ok(Some(Written {
        seq: super::unsigned(seq + 1),
        event: "audit.chain_closed",
        line,
        time_ms,
    }))
}

/// What `server-ha audit-verify --config` found: a line for each chain and for the predecessor, and
/// whether anything failed.
#[derive(Debug, Default)]
pub struct Verified {
    pub lines: Vec<String>,
    pub failed: bool,
    /// The newest checkpoint's line, where the record was checked against its checkpoints.
    pub newest_checkpoint: Option<String>,
}

/// What one snapshot of the record holds, walked: each chain with its host and what its walk
/// found, the archive the database records, and the chain that names a predecessor.
struct Snapshot {
    chains: Vec<(
        String,
        String,
        Result<fleet_server::domain::audit::Walked, String>,
    )>,
    archive: Option<(u64, String)>,
    /// Every chain that names a predecessor, by its `audit.chain_opened` or by an `audit.pruned`
    /// that carries it on, each once.
    named: Vec<(String, (u64, String))>,
    /// What the check against the checkpoints found, where there was one.
    checked: Option<fleet_server::domain::audit::Report>,
}

/// Walks every chain of the record on `database` without changing anything
/// (SEC-audit-records-chained §8 and §9); with `archive`, checks that the file record there ends on the entry
/// the first chain names as its predecessor; and with `check`, checks every chain against the
/// checkpoints (SEC-audit-records-chained §13). The chain records and every entry are read in one read-only
/// snapshot, so a chain an instance closes meanwhile is seen either open or closed, never half of
/// each. `server audit-verify` opens the database with the Server's own credentials, touching
/// nothing ([`Opening::migrations`](super::Opening::migrations)).
///
/// # Errors
/// Returns an error when the database cannot be read.
pub fn verify(
    database: &Database,
    archive: Option<&Path>,
    mut check: Option<fleet_server::domain::audit::Check>,
) -> Result<Verified, String> {
    let snapshot = database.run_within(super::IMPORT_TIMEOUT, |pool| async move {
        let mut client = client(&pool).await?;
        let transaction = super::snapshot(&mut client).await?;
        // What every retained `audit.pruned` names, by the chain it stands in: where each chain may
        // begin, and the predecessor it carries on once the first chain's opening is pruned.
        let mut links: Vec<(String, super::audit_prune::Link)> = Vec::new();
        let mut named = Vec::new();
        let mut carried = Vec::new();
        for row in transaction
            .query(
                "SELECT chain::text, line FROM audit_entries \
                 WHERE line LIKE '%\"event\":\"audit.pruned\"%'",
                &[],
            )
            .await
            .map_err(sql)?
        {
            if let Some((link, predecessor)) =
                super::audit_prune::read_pruned(&row.get::<_, String>(1))
            {
                let source: String = row.get(0);
                carried.extend(
                    predecessor
                        .map(|named| (source.clone(), (named.chain, (named.seq, named.hash)))),
                );
                links.push((source, link));
            }
        }
        let records: Vec<(String, String, Option<String>)> = transaction
            .query(
                "SELECT id::text, host, closed_hash FROM audit_chains ORDER BY opened_at, id",
                &[],
            )
            .await
            .map_err(sql)?
            .iter()
            .map(|row| (row.get(0), row.get(1), row.get(2)))
            .collect();
        // The checkpoints, the failed ones and what removed checkpoints first, then every entry
        // as the chains are walked
        // (SEC-audit-records-chained §13).
        if let Some(check) = check.as_mut() {
            for row in transaction
                .query(
                    "SELECT chain::text, seq, line FROM audit_entries \
                     WHERE line LIKE '%\"event\":\"audit.checkpoint%' \
                     OR line LIKE '%\"event\":\"audit.rotated\"%' \
                     OR line LIKE '%\"event\":\"audit.pruned\"%'",
                    &[],
                )
                .await
                .map_err(sql)?
            {
                check.collect(
                    &row.get::<_, String>(0),
                    super::unsigned(row.get::<_, i64>(1)),
                    &row.get::<_, String>(2),
                );
            }
            check.plan();
        }
        // An `audit.pruned` links only from a chain that holds: each chain is walked with the links
        // of its own entries and of the chains found holding, and the chains that failed are
        // walked again until no further one holds. The newest first, as a prune links older
        // chains from a newer one.
        let mut holding = std::collections::HashSet::new();
        let mut walks: Vec<Option<Result<fleet_server::domain::audit::Walked, String>>> =
            vec![None; records.len()];
        loop {
            let before = holding.len();
            for (index, (chain, _, closed_hash)) in records.iter().enumerate().rev() {
                if holding.contains(chain) {
                    continue;
                }
                let pruned: Vec<(u64, String)> = links
                    .iter()
                    .filter(|(source, link)| {
                        link.chain == *chain && (source == chain || holding.contains(source))
                    })
                    .map(|(_, link)| (link.last_seq, link.last_hash.clone()))
                    .collect();
                let walked = walk(&transaction, chain, pruned, check.as_mut())
                    .await?
                    .and_then(|walk| walk.finish(closed_hash.as_deref()));
                if walked.is_ok() {
                    holding.insert(chain.clone());
                }
                walks[index] = Some(walked);
            }
            if holding.len() == before {
                break;
            }
        }
        // A carried predecessor counts, as a link does, only from a chain that holds.
        named.extend(
            carried
                .into_iter()
                .filter(|(source, _)| holding.contains(source))
                .map(|(_, named)| named),
        );
        let chains: Vec<(
            String,
            String,
            Result<fleet_server::domain::audit::Walked, String>,
        )> = records
            .into_iter()
            .zip(walks)
            .map(|((chain, host, _), walked)| {
                (
                    chain,
                    host,
                    walked.unwrap_or_else(|| Err("not walked".to_string())),
                )
            })
            .collect();
        let archive = transaction
            .query_opt("SELECT seq, hash FROM audit_archive", &[])
            .await
            .map_err(sql)?
            .map(|row| {
                (
                    super::unsigned(row.get::<_, i64>(0)),
                    row.get::<_, String>(1),
                )
            });
        // Read from the first entries themselves, so a chain whose walk fails still says what it
        // names.
        for row in transaction
            .query(
                "SELECT chain::text, line FROM audit_entries WHERE seq = 1 \
                 AND line LIKE '%\"predecessor_hash\"%'",
                &[],
            )
            .await
            .map_err(sql)?
        {
            let line: String = row.get(1);
            let value: serde_json::Value = serde_json::from_str(&line).unwrap_or_default();
            if let (Some(seq), Some(hash)) = (
                value
                    .get("predecessor_seq")
                    .and_then(serde_json::Value::as_u64),
                value
                    .get("predecessor_hash")
                    .and_then(serde_json::Value::as_str),
            ) {
                named.push((row.get::<_, String>(0), (seq, hash.to_string())));
            }
        }
        transaction.commit().await.map_err(sql)?;
        named.sort();
        named.dedup();
        let present: std::collections::HashSet<&str> =
            chains.iter().map(|(chain, _, _)| chain.as_str()).collect();
        let checked = check.map(|check| check.finish(|chain| present.contains(chain)));
        Ok(Snapshot {
            chains,
            archive,
            named,
            checked,
        })
    })?;
    let mut verified = Verified::default();
    if let Some(checked) = snapshot.checked {
        verified.failed |= checked.failed;
        verified.lines.extend(checked.lines);
        verified.newest_checkpoint = checked.newest;
    }
    // Two names of a predecessor that differ cannot both be the archive's end.
    if let [first, second, ..] = snapshot.named.as_slice() {
        verified.failed = true;
        verified.lines.push(format!(
            "chain {} names entry {} as its predecessor, and chain {} names entry {}",
            first.0, first.1 .0, second.0, second.1 .0
        ));
    }
    let named = snapshot.named.into_iter().next();
    let mut open = 0;
    for (chain, host, walked) in &snapshot.chains {
        match walked {
            Ok(walked) if walked.closed => verified.lines.push(format!(
                "chain {chain} on {host}: {} entries, closed",
                walked.entries
            )),
            Ok(walked) => {
                open += 1;
                verified.lines.push(format!(
                    "chain {chain} on {host}: {} entries, open — its last entry is {} {} at {}",
                    walked.entries, walked.last_seq, walked.last_event, walked.last_time
                ));
            }
            Err(e) => {
                verified.failed = true;
                verified.lines.push(format!("the chain breaks: {e}"));
            }
        }
    }
    match (&named, &snapshot.archive) {
        (None, Some((seq, _))) => {
            verified.failed = true;
            verified.lines.push(format!(
                "the database records an archive that ends on entry {seq}, and no chain names it \
                 as its predecessor — the first chain is gone"
            ));
        }
        (Some((chain, (seq, _))), None) => {
            verified.failed = true;
            verified.lines.push(format!(
                "chain {chain} names entry {seq} of an archive as its predecessor, and the \
                 database records no archive"
            ));
        }
        (Some((chain, named)), Some(recorded)) if named != recorded => {
            verified.failed = true;
            verified.lines.push(format!(
                "chain {chain} names entry {} as its predecessor, and the database records the \
                 archive's end as entry {}",
                named.0, recorded.0
            ));
        }
        _ => {}
    }
    match (named, archive) {
        (None, Some(dir)) => {
            verified.failed = true;
            verified.lines.push(format!(
                "no chain names a predecessor, so nothing links the record to {}",
                dir.display()
            ));
        }
        (None, None) => {}
        (Some((chain, (seq, _))), None) => verified.lines.push(format!(
            "the predecessor chain {chain} names, entry {seq} of the archive, was not checked — \
             name the archive with --archive <dir>"
        )),
        (Some((chain, (seq, hash))), Some(dir)) => match archive_checked(dir) {
            Ok(Some(Archive {
                end: (end_seq, end_hash),
                unlinked,
            })) if end_seq == seq && end_hash == hash => {
                verified.lines.extend(unlinked);
                verified.lines.push(format!(
                    "the archive {} holds, and ends on entry {seq}, the predecessor chain {chain} \
                     names",
                    dir.display()
                ));
            }
            Ok(end) => {
                let end = end.map(|archive| archive.end);
                verified.failed = true;
                verified.lines.push(format!(
                    "the predecessor chain {chain} names, entry {seq} with hash {hash}, is not \
                     where the archive {} ends ({})",
                    dir.display(),
                    end.map_or("it holds no entry".to_string(), |(seq, hash)| format!(
                        "entry {seq} with hash {hash}"
                    ))
                ));
            }
            Err(e) => {
                verified.failed = true;
                verified.lines.push(format!(
                    "the predecessor chain {chain} names, entry {seq}, cannot be checked: {e}"
                ));
            }
        },
    }
    verified.lines.push(format!(
        "{} chains, {open} open: {}",
        snapshot.chains.len(),
        if verified.failed {
            "the record does not hold"
        } else {
            "the record holds"
        }
    ));
    Ok(verified)
}

/// Walks the entries of `chain` in `seq` order, a page at a time, in the snapshot `transaction`
/// reads. The outer error is the database's; the inner one the chain's first entry that fails.
async fn walk(
    transaction: &impl GenericClient,
    chain: &str,
    pruned: Vec<(u64, String)>,
    mut check: Option<&mut fleet_server::domain::audit::Check>,
) -> Result<Result<ChainWalk, String>, String> {
    let mut walk = ChainWalk::new(chain).pruned_after(pruned);
    let mut after = 0i64;
    loop {
        let page = transaction
            .query(
                "SELECT seq, line FROM audit_entries WHERE chain = $1::text::uuid \
                 AND seq > $2 ORDER BY seq LIMIT $3",
                &[&chain, &after, &PAGE],
            )
            .await
            .map_err(sql)?;
        let Some(last) = page.last() else {
            return Ok(Ok(walk));
        };
        after = last.get(0);
        for row in &page {
            let (seq, line) = (super::unsigned(row.get::<_, i64>(0)), row.get::<_, &str>(1));
            if let Some(check) = check.as_deref_mut() {
                check.observe(chain, seq, line);
            }
            if let Err(e) = walk.step(seq, line) {
                return Ok(Err(e));
            }
        }
    }
}

/// The end of the file record in `dir`, a Server's `data_dir/audit/` from before its record moved
/// into the database, as the archive the first chain names
/// ([`Terms::archive`](super::lease::Terms::archive), SEC-audit-records-chained §9), while the database holds
/// no chain; once it holds one, the archive would be moot, and `dir` is not read.
///
/// # Errors
/// As [`archive_end`], and when the database cannot be asked whether it holds a chain.
pub fn archive_in(database: &Database, dir: &Path) -> Result<Option<(u64, String)>, String> {
    let first = database.run(|pool| async move {
        let client = client(&pool).await?;
        let row = client
            .query_one("SELECT NOT EXISTS (SELECT 1 FROM audit_chains)", &[])
            .await
            .map_err(sql)?;
        Ok(row.get::<_, bool>(0))
    })?;
    if first {
        archive_end(dir)
    } else {
        Ok(None)
    }
}

/// The `seq` and the hash of the last entry of the file record in `dir`, once its whole chain
/// holds: what a move from files records as the archive's end, and what `audit-verify --archive`
/// checks the predecessor against. `None` when `dir` does not exist or holds no entry. Each repair
/// without a link the archive holds is logged at `warn`; [`archive_checked`] returns them.
///
/// # Errors
/// As [`archive_checked`].
pub fn archive_end(dir: &Path) -> Result<Option<(u64, String)>, String> {
    Ok(archive_checked(dir)?.map(|Archive { end, unlinked }| {
        for line in unlinked {
            tracing::warn!(archive = %dir.display(), "{line}");
        }
        end
    }))
}

/// The archive in a directory as [`archive_checked`] found it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Archive {
    /// The `seq` and the hash of its last entry.
    pub end: (u64, String),
    /// A line for each repair without a link it holds.
    pub unlinked: Vec<String>,
}

/// [`archive_end`], with a line for each repair without a link the archive holds.
///
/// # Errors
/// Returns an error when the files cannot be read, when the chain breaks, and when the record ends
/// in a torn line — a crash mid-write — naming the file: an end recorded there could never be
/// verified.
pub fn archive_checked(dir: &Path) -> Result<Option<Archive>, String> {
    if !dir.is_dir() {
        return Ok(None);
    }
    let files = fleet_server::stores::fs::audit_files(dir)?;
    let lines = fleet_server::stores::fs::audit_lines(&files)?;
    let Some(tail) = fleet_server::stores::fs::audit_tail(dir)? else {
        return Ok(None);
    };
    if tail.torn {
        let newest = files
            .iter()
            .rev()
            .find(|file| std::fs::metadata(file).is_ok_and(|meta| meta.len() > 0))
            .map_or_else(
                || dir.display().to_string(),
                |file| file.display().to_string(),
            );
        return Err(format!(
            "the audit record in {} ends in a torn line, in {newest}: a crash cut it mid-write, \
             and an end recorded there could never be verified — keep a copy of the file, cut \
             the torn line from it so the record ends on its last whole entry, and try again",
            dir.display()
        ));
    }
    let held = fleet_server::domain::audit::verify(
        lines
            .iter()
            .map(|(place, line)| (place.clone(), line.as_str())),
    )
    .map_err(|e| format!("the archive's chain breaks at {e}"))?;
    Ok(Some(Archive {
        end: (tail.last_seq, line_hash(&tail.last_line)),
        unlinked: held.unlinked_lines(),
    }))
}

#[cfg(test)]
mod tests {
    use crate::stores::postgres::lease::Terms;
    use crate::stores::postgres::Opening;
    use fleet_server::domain::audit::Entry;
    use std::time::Duration;

    use tokio::sync::watch;

    use super::super::testing::TestDatabase;
    use super::*;
    use fleet_server::domain::audit::Audit as _;
    use fleet_server::domain::audit::Limits;
    use fleet_server::stores::audit_log::AuditLog;

    const LAPSE: Duration = Duration::from_secs(30);

    fn shared(test: &TestDatabase) -> Arc<Database> {
        Database::open(
            &test.config(),
            Opening {
                schema: Some(&test.schema),
                ..Opening::default()
            },
        )
        .expect("shared")
    }

    /// An instance as the Server composes its record: a lease, and the writer on its chain.
    struct Writing {
        database: Arc<Database>,
        held: watch::Sender<Option<String>>,
        audit: AuditLog,
        chain: String,
    }

    fn writing(test: &TestDatabase, host: &str) -> Writing {
        writing_proved(test, host, None)
    }

    /// [`writing`], each decision checked against `proof` as the Server checks it against the
    /// lease's clock.
    fn writing_proved(
        test: &TestDatabase,
        host: &str,
        proof: Option<fleet_server::domain::lease::Proof>,
    ) -> Writing {
        let database = shared(test);
        let chain = database
            .take_lease(host, LAPSE, &Terms::default())
            .expect("lease")
            .instance_id;
        let (held, watched) = watch::channel(Some(chain.clone()));
        let audit = AuditLog::start_under(
            Box::new(PgAuditStore::new(database.clone(), watched.clone())),
            Limits::default(),
            Arc::new(fleet_server::clock::SystemClock),
            watched,
            proof,
        )
        .expect("start");
        Writing {
            database,
            held,
            audit,
            chain,
        }
    }

    fn lines(test: &TestDatabase, chain: &str) -> Vec<String> {
        test.rows(&format!(
            "SELECT line FROM audit_entries WHERE chain = '{chain}' ORDER BY seq"
        ))
        .into_iter()
        .map(|row| row[0].clone().expect("line"))
        .collect()
    }

    fn lapse(test: &TestDatabase, id: &str) {
        test.sql(&format!(
            "UPDATE leases SET expires_at = now() WHERE instance_id = '{id}'"
        ));
    }

    fn admitted(n: u32) -> Entry {
        Entry::new("admission.admitted", "admitted").with("n", n)
    }

    /// Two instances on one database each write their own chain, every entry naming it, and
    /// `audit-verify` passes over both and lists both as open.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn two_instances_each_write_their_own_chain_and_both_verify() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let (a, b) = (writing(&test, "host-a"), writing(&test, "host-b"));
        for n in 0..3 {
            a.audit.record(admitted(n)).expect("record");
            b.audit.record(admitted(n)).expect("record");
        }
        assert!(a.audit.drain(Duration::from_secs(10)));
        assert!(b.audit.drain(Duration::from_secs(10)));
        for writer in [&a, &b] {
            let chain = lines(&test, &writer.chain);
            assert_eq!(chain.len(), 4, "{chain:#?}");
            assert!(chain[0].contains("audit.chain_opened"), "{}", chain[0]);
            for line in &chain {
                assert!(
                    line.contains(&format!("\"chain\":\"{}\"", writer.chain)),
                    "{line}"
                );
            }
        }
        let verified = verify(&a.database, None, None).expect("verify");
        assert!(!verified.failed, "{:?}", verified.lines);
        for writer in [&a, &b] {
            assert!(
                verified
                    .lines
                    .iter()
                    .any(|line| line.contains(&writer.chain) && line.contains("4 entries, open")),
                "{:?}",
                verified.lines
            );
        }
        assert!(
            verified
                .lines
                .iter()
                .any(|line| line == "2 chains, 2 open: the record holds"),
            "{:?}",
            verified.lines
        );
    }

    /// A revocation the Operator plane answers `201` on PostgreSQL leaves, in the instance's chain,
    /// an entry naming its certificate by `authority` and `serial`.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn a_revocation_is_recorded_with_its_certificate() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let Writing {
            database,
            held: _held,
            audit,
            chain,
        } = writing(&test, "host-a");
        let audit = Arc::new(audit);
        let revocations = fleet_server::trust::revocation::Revocations::open(
            Box::new(super::super::ledger::PgLedgerStore::new(database.clone())),
            Arc::new(fleet_server::clock::SystemClock),
            vec![fleet_server::trust::revocation::Authority {
                role: "client".to_string(),
                subject: "0".repeat(64),
                name: "client CA".to_string(),
            }],
        )
        .expect("revocations");
        hivevm_tls::install_ring_provider();
        let runtime = tokio::runtime::Runtime::new().expect("runtime");
        let status = runtime.block_on(async {
            let state = fleet_server::fleet::AppState::on(&crate::shared::Records::Postgres(
                database.clone(),
            ))
            .expect("state")
            .with_revocations(Some(Arc::new(revocations)))
            .with_audit(Some(
                audit.clone() as Arc<dyn fleet_server::domain::audit::Audit>
            ));
            let router = fleet_server::operator_app(Arc::new(state), None);
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind");
            let address = listener.local_addr().expect("address");
            tokio::spawn(async move { axum::serve(listener, router).await });
            reqwest::Client::new()
                .post(format!("http://{address}/api/v1/revocations"))
                .json(&serde_json::json!({
                    "certificate": { "authority": "client", "serial": "abc123" }
                }))
                .timeout(Duration::from_secs(10))
                .send()
                .await
                .expect("revoke")
                .status()
        });
        assert_eq!(status, 201);
        assert!(audit.drain(Duration::from_secs(10)), "written");
        let revoked: Vec<String> = lines(&test, &chain)
            .into_iter()
            .filter(|line| line.contains("\"revocation.revoked\""))
            .collect();
        assert_eq!(revoked.len(), 1, "{revoked:#?}");
        assert!(
            revoked[0].contains("\"authority\":\"client\"")
                && revoked[0].contains("\"serial\":\"abc123\""),
            "{}",
            revoked[0]
        );
    }

    /// An orderly shutdown closes the chain with `audit.chain_closed`, `reason` `shutdown`, and
    /// its record holds that entry's hash.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn an_orderly_shutdown_closes_the_chain() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let a = writing(&test, "host-a");
        a.audit.record(admitted(1)).expect("record");
        assert!(
            a.audit.close(Duration::from_secs(10)),
            "the chain was not closed"
        );
        let chain = lines(&test, &a.chain);
        let last = chain.last().expect("entries");
        assert!(last.contains("audit.chain_closed"), "{last}");
        assert!(last.contains("\"reason\":\"shutdown\""), "{last}");
        assert_eq!(
            test.rows(&format!(
                "SELECT closed_hash FROM audit_chains WHERE id = '{}'",
                a.chain
            )),
            vec![vec![Some(line_hash(last))]]
        );
        let verified = verify(&a.database, None, None).expect("verify");
        assert!(!verified.failed, "{:?}", verified.lines);
        assert!(
            verified
                .lines
                .iter()
                .any(|line| line.contains("3 entries, closed")),
            "{:?}",
            verified.lines
        );
    }

    /// `server audit-verify` reads the record in one snapshot: a close committed after its first
    /// read and before it reads the chains' records is not seen, so the chain is reported open with
    /// the entries it had, and the record holds. The chains' records are read through a view that
    /// holds a read-only transaction, the verification's, at a gate, and lets every other read and
    /// write through; the close commits meanwhile.
    /// Verifies: SEC-audit-records-chained, SRV-instances-share-one-database
    #[test]
    fn a_close_committed_during_audit_verify_is_not_seen_by_it() {
        const KEY: i64 = 0x29_0005;
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let a = writing(&test, "host-a");
        a.audit.record(admitted(1)).expect("record");
        assert!(a.audit.drain(Duration::from_secs(10)), "written");
        test.sql(&format!(
            "CREATE FUNCTION fleet_test_gate() RETURNS boolean LANGUAGE plpgsql AS $$ BEGIN \
                 IF current_setting('transaction_read_only') = 'on' THEN \
                     PERFORM set_config('lock_timeout', '0', true); \
                     PERFORM pg_advisory_lock_shared({KEY}); \
                     PERFORM pg_advisory_unlock_shared({KEY}); \
                 END IF; RETURN true; END $$; \
             ALTER TABLE audit_chains RENAME TO fleet_test_audit_chains; \
             CREATE VIEW audit_chains AS SELECT * FROM fleet_test_audit_chains \
                 WHERE fleet_test_gate();"
        ));
        let gate = test.gate(KEY);
        let (config, schema) = (test.config(), test.schema.clone());
        let verifying = std::thread::spawn(move || {
            verify(
                &crate::stores::postgres::Database::open(
                    &config,
                    Opening {
                        schema: Some(&schema),
                        migrations: None,
                        ..Opening::default()
                    },
                )
                .expect("open"),
                None,
                None,
            )
        });
        let deadline = std::time::Instant::now() + Duration::from_secs(60);
        while !test.waits_for(KEY) {
            assert!(
                std::time::Instant::now() < deadline,
                "the verification reaches the chains' records"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            a.audit.close(Duration::from_secs(10)),
            "the chain was not closed"
        );
        assert!(
            lines(&test, &a.chain)
                .last()
                .is_some_and(|line| line.contains("audit.chain_closed")),
            "the close committed while the verification waits"
        );
        gate.open();
        let verified = verifying
            .join()
            .expect("the verification's thread")
            .expect("verify");
        assert!(!verified.failed, "{:?}", verified.lines);
        assert!(
            verified
                .lines
                .iter()
                .any(|line| line.contains(&a.chain) && line.contains("2 entries, open")),
            "the chain as it was in the snapshot: {:?}",
            verified.lines
        );
        let after = verify(&a.database, None, None).expect("verify again");
        assert!(
            after
                .lines
                .iter()
                .any(|line| line.contains(&a.chain) && line.contains("3 entries, closed")),
            "the close, read afterwards: {:?}",
            after.lines
        );
    }

    /// An instance killed without a shutdown leaves its chain open; the instance that takes over
    /// its lapsed lease, at a take or at a renewal, closes it with `audit.chain_closed`, `reason`
    /// `lease_lapsed` and `closed_by` its own chain, and from then on the store refuses the dead
    /// chain an entry. Two instances that try at once take it over once.
    /// Verifies: SEC-audit-records-chained, SRV-instances-share-one-database
    #[test]
    fn the_instance_that_takes_over_a_lapsed_lease_closes_its_chain() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let dead = writing(&test, "host-a");
        dead.audit.record(admitted(1)).expect("record");
        assert!(dead.audit.drain(Duration::from_secs(10)));
        let Writing {
            database: dead_database,
            held: dead_held,
            audit,
            chain: dead_chain,
        } = dead;
        drop(audit);
        lapse(&test, &dead_chain);

        // The next take closes it.
        let (b, c) = (writing(&test, "host-b"), writing(&test, "host-c"));
        let closed_at_take = lines(&test, &dead_chain);
        assert!(
            closed_at_take
                .last()
                .is_some_and(|line| line.contains("audit.chain_closed")),
            "a take closes a lapsed lease's chain: {closed_at_take:#?}"
        );

        // Another instance killed: the two that run race for its lease at their renewals.
        let gone = writing(&test, "host-d");
        gone.audit.record(admitted(2)).expect("record");
        assert!(gone.audit.drain(Duration::from_secs(10)));
        let gone_chain = gone.chain.clone();
        drop(gone);
        lapse(&test, &gone_chain);
        let (bd, cd) = (b.database.clone(), c.database.clone());
        let (b_chain, c_chain) = (b.chain.clone(), c.chain.clone());
        let racing =
            std::thread::spawn(move || bd.take_over_lapsed(&b_chain, LAPSE, &Terms::default()));
        let other = cd
            .take_over_lapsed(&c_chain, LAPSE, &Terms::default())
            .expect("c");
        let one = racing.join().expect("b").expect("b");
        let mut taken: Vec<String> = one.iter().chain(other.iter()).cloned().collect();
        taken.sort();
        assert_eq!(taken, vec![gone_chain.clone()], "taken over once");
        let chain = lines(&test, &gone_chain);
        let closings: Vec<&String> = chain
            .iter()
            .filter(|line| line.contains("audit.chain_closed"))
            .collect();
        assert_eq!(closings.len(), 1, "{chain:#?}");
        let closing = closings[0];
        assert!(closing.contains("\"reason\":\"lease_lapsed\""), "{closing}");
        let by = if one.is_empty() { &c.chain } else { &b.chain };
        assert!(
            closing.contains(&format!("\"closed_by\":\"{by}\"")),
            "{closing}"
        );
        assert_eq!(
            chain.last(),
            Some(closing),
            "the closing entry ends the chain"
        );

        // The cut-off instance cannot extend its chain.
        let mut store = PgAuditStore::new(dead_database, dead_held.subscribe());
        assert_eq!(store.chain(), Chain::Lease(dead_chain.clone()));
        let err = store
            .append(4, &["{}"])
            .expect_err("a closed chain takes no entry");
        assert!(err.contains("is closed"), "{err}");

        let verified = verify(&b.database, None, None).expect("verify");
        assert!(!verified.failed, "{:?}", verified.lines);
    }

    /// Entries queued under a lease that lapses before they are written go into the chain of the
    /// instance's next lease, after its `audit.chain_opened`, each marked `taken_under` the old
    /// chain; the old chain, closed by the take, holds none of them, and both chains verify.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn entries_queued_when_a_lease_lapses_land_in_the_next_chain_marked_with_the_old() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let a = writing(&test, "host-a");
        a.audit.record(admitted(1)).expect("record");
        assert!(a.audit.drain(Duration::from_secs(10)));
        let old = a.chain.clone();

        // The lease lapses before the instance noticed: what it queued now cannot be written.
        lapse(&test, &old);
        a.audit.record(admitted(2)).expect("queued");
        assert!(
            !a.audit.drain(Duration::from_secs(10)),
            "a write under a lapsed lease landed"
        );
        assert_eq!(lines(&test, &old).len(), 2, "the old chain took an entry");

        // The instance takes its next lease, which closes the old chain.
        let new = a
            .database
            .take_lease("host-a", LAPSE, &Terms::default())
            .expect("new lease")
            .instance_id;
        a.held.send_replace(Some(new.clone()));
        assert!(
            a.audit.drain(Duration::from_secs(10)),
            "the kept entry was not written"
        );
        let chain = lines(&test, &new);
        assert!(chain[0].contains("audit.chain_opened"), "{chain:#?}");
        let moved = &chain[1];
        assert!(moved.contains("\"n\":2"), "{moved}");
        assert!(
            moved.contains(&format!("\"taken_under\":\"{old}\"")),
            "{moved}"
        );
        assert!(moved.contains(&format!("\"chain\":\"{new}\"")), "{moved}");
        let old_chain = lines(&test, &old);
        assert_eq!(old_chain.len(), 3, "{old_chain:#?}");
        assert!(old_chain[2].contains("lease_lapsed"), "{}", old_chain[2]);
        assert!(!old_chain.iter().any(|line| line.contains("\"n\":2")));

        // Decided under the new lease: no mark.
        a.audit.record(admitted(3)).expect("record");
        assert!(a.audit.drain(Duration::from_secs(10)));
        let chain = lines(&test, &new);
        let last = chain.last().expect("entries");
        assert!(
            last.contains("\"n\":3") && !last.contains("taken_under"),
            "{last}"
        );

        let verified = verify(&a.database, None, None).expect("verify");
        assert!(!verified.failed, "{:?}", verified.lines);
    }

    /// On PostgreSQL the export is handed every line once it is in a chain: the lines a lease's
    /// transaction writes, `audit.chain_opened` and the closing of a lapsed chain, as well as the
    /// writer's. An entry held to try again after its lease lapsed is exported once, as it is
    /// written into the next chain, and not before.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn the_export_is_handed_every_line_once_it_is_in_a_chain() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let (sink, taken) = fleet_server::stores::audit_export::test_sink();
        let database = shared(&test);
        let terms = Terms {
            export: Some(sink.clone()),
            ..Terms::default()
        };
        let old = database
            .take_lease("host-a", LAPSE, &terms)
            .expect("lease")
            .instance_id;
        let (held, watched) = watch::channel(Some(old.clone()));
        let audit = AuditLog::start_exporting(
            Box::new(PgAuditStore::new(database.clone(), watched.clone())),
            Limits::default(),
            Arc::new(fleet_server::clock::SystemClock),
            Some((watched, None)),
            Some(sink),
        )
        .expect("start");
        audit.record(admitted(1)).expect("record");
        assert!(audit.drain(Duration::from_secs(10)));
        assert_eq!(taken.lines(), lines(&test, &old));

        lapse(&test, &old);
        audit.record(admitted(2)).expect("queued");
        assert!(!audit.drain(Duration::from_secs(10)));
        assert!(
            taken.lines().is_empty(),
            "a line no chain holds was exported"
        );

        let new = database
            .take_lease("host-a", LAPSE, &terms)
            .expect("new lease")
            .instance_id;
        held.send_replace(Some(new.clone()));
        assert!(audit.drain(Duration::from_secs(10)));
        let mut exported = taken.lines();
        let mut stored = lines(&test, &old)[2..].to_vec();
        stored.extend(lines(&test, &new));
        assert!(
            stored.iter().any(|line| line.contains("\"n\":2")),
            "{stored:#?}"
        );
        exported.sort();
        stored.sort();
        assert_eq!(exported, stored);
    }

    /// A decision recorded while the instance holds no lease — none named, or the one named lapsed
    /// by the lease's clock — is marked `taken_under` `none`, in the next chain and in the chain
    /// of the lease whose clock ran out alike; the writer's own closing entry carries no mark, and
    /// the record verifies.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn a_decision_taken_under_no_lease_is_marked_taken_under_none() {
        use std::sync::atomic::{AtomicU64, Ordering};
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let now_ms = Arc::new(AtomicU64::new(0));
        let clock = fleet_server::clock::Elapsed::new({
            let now_ms = now_ms.clone();
            move || Duration::from_millis(now_ms.load(Ordering::SeqCst))
        });
        let proof = fleet_server::domain::lease::Proof::until(clock, Duration::from_secs(1));
        let a = writing_proved(&test, "host-a", Some(proof));
        a.audit.record(admitted(1)).expect("record");
        assert!(a.audit.drain(Duration::from_secs(10)));
        let old = a.chain.clone();
        assert!(!lines(&test, &old)[1].contains("taken_under"));

        // No lease held: decided now, written into the next chain.
        lapse(&test, &old);
        a.held.send_replace(None);
        a.audit.record(admitted(2)).expect("queued");
        assert!(
            !a.audit.drain(Duration::from_secs(10)),
            "written without a lease"
        );
        let new = a
            .database
            .take_lease("host-a", LAPSE, &Terms::default())
            .expect("new lease")
            .instance_id;
        a.held.send_replace(Some(new.clone()));
        assert!(a.audit.drain(Duration::from_secs(10)), "not written");
        let chain = lines(&test, &new);
        let moved = &chain[1];
        assert!(
            moved.contains("\"n\":2") && moved.contains("\"taken_under\":\"none\""),
            "{chain:#?}"
        );

        // The lease is named still, and the database holds it, but its clock ran out.
        now_ms.store(2000, Ordering::SeqCst);
        a.audit.record(admitted(3)).expect("queued");
        assert!(a.audit.drain(Duration::from_secs(10)), "not written");
        let chain = lines(&test, &new);
        let late = chain.last().expect("entries");
        assert!(
            late.contains("\"n\":3")
                && late.contains("\"taken_under\":\"none\"")
                && late.contains(&format!("\"chain\":\"{new}\"")),
            "{late}"
        );

        assert!(a.audit.close(Duration::from_secs(10)), "not closed");
        let chain = lines(&test, &new);
        let closing = chain.last().expect("entries");
        assert!(
            closing.contains("audit.chain_closed") && !closing.contains("taken_under"),
            "{closing}"
        );
        let verified = verify(&a.database, None, None).expect("verify");
        assert!(!verified.failed, "{:?}", verified.lines);
    }

    /// After the shutdown's close nothing more is recorded: a decision is refused and counted, and
    /// one that passed the checks just before the close is counted by the writer rather than
    /// written; the closed chain still ends on its closing entry and verifies.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn a_decision_after_the_shutdowns_close_is_refused_and_counted() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let a = writing(&test, "host-a");
        a.audit.record(admitted(1)).expect("record");
        assert!(a.audit.close(Duration::from_secs(10)), "not closed");
        assert_eq!(a.audit.unrecorded_count(), 0);
        assert!(
            a.audit.record(admitted(2)).is_err(),
            "recorded after the close"
        );
        assert_eq!(a.audit.unrecorded_count(), 1);
        a.audit.queue_past_the_checks(admitted(3));
        assert!(
            a.audit.drain(Duration::from_secs(10)),
            "the writer failed on what came after the close"
        );
        assert_eq!(a.audit.unrecorded_count(), 2);
        let chain = lines(&test, &a.chain);
        assert!(
            chain
                .last()
                .is_some_and(|line| line.contains("audit.chain_closed")),
            "{chain:#?}"
        );
        let verified = verify(&a.database, None, None).expect("verify");
        assert!(!verified.failed, "{:?}", verified.lines);
    }

    /// An entry removed from the middle of a chain fails `audit-verify`, which names the chain and
    /// the entry that no longer follows; the other chains are still walked.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn an_entry_removed_from_the_middle_of_a_chain_fails_naming_it() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let (a, b) = (writing(&test, "host-a"), writing(&test, "host-b"));
        for n in 0..4 {
            a.audit.record(admitted(n)).expect("record");
        }
        b.audit.record(admitted(0)).expect("record");
        assert!(a.audit.drain(Duration::from_secs(10)));
        assert!(b.audit.drain(Duration::from_secs(10)));
        test.sql(&format!(
            "DELETE FROM audit_entries WHERE chain = '{}' AND seq = 3",
            a.chain
        ));
        let verified = verify(&a.database, None, None).expect("verify");
        assert!(verified.failed, "{:?}", verified.lines);
        assert!(
            verified.lines.iter().any(|line| line
                .contains(&format!("chain {}, entry 4:", a.chain))
                && line.contains("missing")),
            "{:?}",
            verified.lines
        );
        assert!(
            verified
                .lines
                .iter()
                .any(|line| line.contains(&b.chain) && line.contains("open")),
            "{:?}",
            verified.lines
        );
    }

    /// The audit files of `root`, written as a Server on the filesystem record writes them.
    fn file_record(root: &Path, entries: u32) {
        let audit = AuditLog::start(
            Box::new(fleet_server::stores::fs::FsAuditStore::open(root).expect("open")),
            Limits::default(),
            Arc::new(fleet_server::clock::SystemClock),
        )
        .expect("audit");
        for n in 0..entries {
            audit.record(admitted(n)).expect("record");
        }
        assert!(audit.drain(Duration::from_secs(10)));
    }

    /// A Server that was on PostgreSQL before its record moved into the database kept it in
    /// `data_dir/audit/`: at its first start the take that opens the first chain records those
    /// files' last entry as the archive and names it as the predecessor, so `audit-verify
    /// --archive` checks the link. A later chain names none, and an archive recorded already is
    /// kept.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn the_first_chain_names_the_files_a_server_on_postgresql_wrote_before() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let dir = tempfile::tempdir().expect("tempdir");
        file_record(dir.path(), 3);
        let archive = dir.path().join(fleet_server::stores::fs::AUDIT);
        let end = archive_end(&archive).expect("tail").expect("entries");
        assert_eq!(end.0, 3);

        let database = shared(&test);
        let first = database
            .take_lease(
                "host-a",
                LAPSE,
                &Terms {
                    archive: Some(end.clone()),
                    ..Terms::default()
                },
            )
            .expect("lease");
        assert_eq!(
            test.rows("SELECT seq::text, hash FROM audit_archive"),
            vec![vec![Some("3".to_string()), Some(end.1.clone())]]
        );
        let opened = lines(&test, &first.instance_id).remove(0);
        assert!(opened.contains("\"predecessor_seq\":3"), "{opened}");
        assert!(opened.contains(&end.1), "{opened}");
        let verified = verify(&database, Some(&archive), None).expect("verify");
        assert!(!verified.failed, "{:?}", verified.lines);

        // Offered again by a later start, over files that went on: nothing more is recorded.
        file_record(dir.path(), 1);
        let later = database
            .take_lease(
                "host-a",
                LAPSE,
                &Terms {
                    archive: archive_end(&archive).expect("tail"),
                    ..Terms::default()
                },
            )
            .expect("lease");
        assert!(!lines(&test, &later.instance_id)[0].contains("predecessor"));
        assert_eq!(
            test.rows("SELECT seq::text FROM audit_archive"),
            vec![vec![Some("3".to_string())]]
        );
    }

    /// A first start with an empty or no `data_dir/audit/` records no archive and names no
    /// predecessor.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn a_first_start_without_audit_files_records_no_archive() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert_eq!(
            archive_end(&dir.path().join("missing")).expect("missing"),
            None
        );
        std::fs::create_dir(dir.path().join("empty")).expect("mkdir");
        assert_eq!(archive_end(&dir.path().join("empty")).expect("empty"), None);
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let database = shared(&test);
        let first = database
            .take_lease(
                "host-a",
                LAPSE,
                &Terms {
                    archive: archive_end(&dir.path().join("empty")).expect("empty"),
                    ..Terms::default()
                },
            )
            .expect("lease");
        assert!(test.rows("SELECT seq FROM audit_archive").is_empty());
        assert!(!lines(&test, &first.instance_id)[0].contains("predecessor"));
    }

    /// A store whose first append lands in the database and then answers an error, as a commit
    /// whose answer was lost does. It says when the lines landed, and answers only once the test
    /// lets it: a gate, so what the test does in between happens while the answer is awaited.
    struct LostAnswer {
        inner: PgAuditStore,
        landed: Option<std::sync::mpsc::Sender<()>>,
        gate: std::sync::mpsc::Receiver<()>,
    }

    impl AuditStore for LostAnswer {
        fn chain(&mut self) -> Chain {
            self.inner.chain()
        }
        fn tail(&mut self) -> Result<Option<Tail>, String> {
            self.inner.tail()
        }
        fn append(&mut self, seq: u64, lines: &[&str]) -> Result<(), String> {
            self.inner.append(seq, lines)?;
            let Some(landed) = self.landed.take() else {
                return Ok(());
            };
            landed.send(()).expect("the test listens");
            self.gate
                .recv_timeout(Duration::from_secs(10))
                .expect("the test opens the gate");
            Err("the commit's answer was lost".to_string())
        }
        fn close(&mut self, seq: u64, lines: &[&str]) -> Result<(), String> {
            self.inner.close(seq, lines)
        }
        fn stored(&mut self, chain: &str, seq: u64) -> Result<Vec<String>, String> {
            self.inner.stored(chain, seq)
        }
        fn current_bytes(&self) -> u64 {
            0
        }
        fn rotate(&mut self, _keep: usize) -> Result<Vec<(String, String)>, String> {
            Ok(Vec::new())
        }
    }

    /// An instance whose writer writes through [`LostAnswer`]; the channels say when the first
    /// write landed and let its answer go.
    fn losing(
        test: &TestDatabase,
    ) -> (
        Writing,
        std::sync::mpsc::Receiver<()>,
        std::sync::mpsc::Sender<()>,
    ) {
        let database = shared(test);
        let chain = database
            .take_lease("host-a", LAPSE, &Terms::default())
            .expect("lease")
            .instance_id;
        let (held, watched) = watch::channel(Some(chain.clone()));
        let (landed, has_landed) = std::sync::mpsc::channel();
        let (open, gate) = std::sync::mpsc::channel();
        let audit = AuditLog::start_under(
            Box::new(LostAnswer {
                inner: PgAuditStore::new(database.clone(), watched.clone()),
                landed: Some(landed),
                gate,
            }),
            Limits::default(),
            Arc::new(fleet_server::clock::SystemClock),
            watched,
            None,
        )
        .expect("start");
        (
            Writing {
                database,
                held,
                audit,
                chain,
            },
            has_landed,
            open,
        )
    }

    fn count(lines: &[String], needle: &str) -> usize {
        lines.iter().filter(|line| line.contains(needle)).count()
    }

    /// Refusals that passed the checks just before the shutdown's close and were counted for their
    /// aggregate are counted as unrecorded when the aggregate falls due, and the count of a decision
    /// refused after the close stays: no line is written past the closing entry.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn an_aggregate_past_the_shutdowns_close_is_counted_and_keeps_the_count() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let a = writing(&test, "host-a");
        a.audit.record(admitted(1)).expect("record");
        assert!(a.audit.close(Duration::from_secs(10)), "not closed");
        assert!(
            a.audit.record(admitted(2)).is_err(),
            "recorded after the close"
        );
        a.audit.aggregate_past_the_checks("admission.refused", 5);
        assert!(
            a.audit.drain(Duration::from_secs(10)),
            "the writer failed on the aggregate"
        );
        assert_eq!(a.audit.unrecorded_count(), 6);
        let chain = lines(&test, &a.chain);
        assert!(
            chain
                .last()
                .is_some_and(|line| line.contains("audit.chain_closed")),
            "{chain:#?}"
        );
    }

    /// A store whose closing write is answered with an error, as a commit whose answer was lost
    /// is: after it landed, with `lands`, or without it.
    struct LostClose {
        inner: PgAuditStore,
        lands: bool,
    }

    impl AuditStore for LostClose {
        fn chain(&mut self) -> Chain {
            self.inner.chain()
        }
        fn tail(&mut self) -> Result<Option<Tail>, String> {
            self.inner.tail()
        }
        fn append(&mut self, seq: u64, lines: &[&str]) -> Result<(), String> {
            self.inner.append(seq, lines)
        }
        fn close(&mut self, seq: u64, lines: &[&str]) -> Result<(), String> {
            if self.lands {
                self.inner.close(seq, lines)?;
            }
            Err("the commit's answer was lost".to_string())
        }
        fn stored(&mut self, chain: &str, seq: u64) -> Result<Vec<String>, String> {
            self.inner.stored(chain, seq)
        }
        fn current_bytes(&self) -> u64 {
            0
        }
        fn rotate(&mut self, _keep: usize) -> Result<Vec<(String, String)>, String> {
            Ok(Vec::new())
        }
    }

    /// A shutdown's close whose answer was lost counts as written when the chain holds its closing
    /// entry, so the lease can be released, and the record verifies; one that did not land is
    /// not, and leaves the chain open for the instance that takes over its lease.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn a_close_whose_answer_was_lost_counts_as_written_once_the_chain_holds_it() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        for lands in [true, false] {
            let database = shared(&test);
            let chain = database
                .take_lease("host-a", LAPSE, &Terms::default())
                .expect("lease")
                .instance_id;
            let (_held, watched) = watch::channel(Some(chain.clone()));
            let audit = AuditLog::start_under(
                Box::new(LostClose {
                    inner: PgAuditStore::new(database.clone(), watched.clone()),
                    lands,
                }),
                Limits::default(),
                Arc::new(fleet_server::clock::SystemClock),
                watched,
                None,
            )
            .expect("start");
            audit.record(admitted(1)).expect("record");
            assert_eq!(
                audit.close(Duration::from_secs(10)),
                lands,
                "a close that {} landed",
                if lands { "had" } else { "had not" }
            );
            let closed = test.rows(&format!(
                "SELECT closed_hash FROM audit_chains WHERE id = '{chain}'"
            ));
            assert_eq!(closed[0][0].is_some(), lands, "{closed:?}");
            let entries = lines(&test, &chain);
            assert_eq!(
                count(&entries, "audit.chain_closed"),
                usize::from(lands),
                "{entries:#?}"
            );
            assert_eq!(count(&entries, "\"n\":1"), 1, "{entries:#?}");
        }
        let verified = verify(&shared(&test), None, None).expect("verify");
        assert!(!verified.failed, "{:?}", verified.lines);
    }

    /// A write that landed although its answer was lost is recognised as landed: alone, it is not
    /// written again, and with an entry queued while the answer was awaited, only that entry is
    /// written after it. The writer recovers, and each decision is in the chain once.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn a_write_whose_answer_was_lost_is_not_written_again() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        // Alone.
        let (a, landed, open) = losing(&test);
        a.audit.record(admitted(1)).expect("record");
        landed
            .recv_timeout(Duration::from_secs(10))
            .expect("landed");
        open.send(()).expect("open");
        assert!(
            a.audit.drain(Duration::from_secs(10)),
            "the writer did not recover"
        );
        let chain = lines(&test, &a.chain);
        assert_eq!(count(&chain, "\"n\":1"), 1, "{chain:#?}");

        // With an entry queued while the answer was awaited.
        let (b, landed, open) = losing(&test);
        b.audit.record(admitted(1)).expect("record");
        landed
            .recv_timeout(Duration::from_secs(10))
            .expect("landed");
        b.audit
            .record(admitted(2))
            .expect("queued while the answer is awaited");
        open.send(()).expect("open");
        assert!(
            b.audit.drain(Duration::from_secs(10)),
            "the writer stayed failing"
        );
        let chain = lines(&test, &b.chain);
        assert_eq!(count(&chain, "\"n\":1"), 1, "{chain:#?}");
        assert_eq!(count(&chain, "\"n\":2"), 1, "{chain:#?}");
        let verified = verify(&b.database, None, None).expect("verify");
        assert!(!verified.failed, "{:?}", verified.lines);
    }

    /// A write into a chain whose answer was lost, and then a new lease: the lines that landed in
    /// the old chain stay there alone, and only the rest is written into the new one, so no
    /// decision is recorded twice.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn a_landed_write_is_not_written_again_into_the_next_chain() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let (a, landed, open) = losing(&test);
        a.audit.record(admitted(1)).expect("record");
        landed
            .recv_timeout(Duration::from_secs(10))
            .expect("landed");
        lapse(&test, &a.chain);
        let next = a
            .database
            .take_lease("host-a", LAPSE, &Terms::default())
            .expect("new lease")
            .instance_id;
        a.held.send_replace(Some(next.clone()));
        open.send(()).expect("open");
        assert!(
            a.audit.drain(Duration::from_secs(10)),
            "the writer stayed failing"
        );
        a.audit.record(admitted(2)).expect("record");
        assert!(a.audit.drain(Duration::from_secs(10)));
        let (old, new) = (lines(&test, &a.chain), lines(&test, &next));
        assert_eq!(count(&old, "\"n\":1"), 1, "{old:#?}");
        assert_eq!(count(&new, "\"n\":1"), 0, "written twice: {new:#?}");
        assert_eq!(count(&new, "\"n\":2"), 1, "{new:#?}");
        let verified = verify(&a.database, None, None).expect("verify");
        assert!(!verified.failed, "{:?}", verified.lines);
    }

    /// A writer that reaches its chain while a take is closing it waits for the take's
    /// transaction, on the chain's row, and then finds the chain closed: it never writes past the
    /// closing entry. The take's transaction is held open by the test until the writer is seen
    /// waiting.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn a_writer_waits_for_a_closing_take_and_then_finds_the_chain_closed() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let a = writing(&test, "host-a");
        let chain = a.chain.clone();
        let closer = shared(&test);
        let (locked, is_locked) = std::sync::mpsc::channel();
        let (release, released) = tokio::sync::oneshot::channel::<()>();
        let closing = {
            let chain = chain.clone();
            std::thread::spawn(move || {
                closer.run_within(Duration::from_secs(30), move |pool| async move {
                    let mut client = client(&pool).await?;
                    let transaction = client.transaction().await.map_err(sql)?;
                    close_lapsed(&transaction, &chain, "test-closer", Ended::Lapsed)
                        .await?
                        .expect("an open chain");
                    locked.send(()).expect("the test listens");
                    released.await.map_err(|e| e.to_string())?;
                    transaction.commit().await.map_err(sql)
                })
            })
        };
        is_locked
            .recv_timeout(Duration::from_secs(10))
            .expect("the take closed the chain in its transaction");
        let (_held, watched) = watch::channel(Some(chain.clone()));
        let database = a.database.clone();
        let writer = std::thread::spawn(move || {
            let mut store = PgAuditStore::new(database, watched);
            store.chain();
            let line = render(2, 0, &admitted(1).with("chain", chain.as_str()), "unused");
            store.append(2, &[&line])
        });
        let waiting = || {
            test.sessions(
                "wait_event_type = 'Lock' \
                 AND query LIKE 'SELECT closed_hash FROM audit_chains%FOR UPDATE'",
            ) > 0
        };
        let deadline = std::time::Instant::now() + Duration::from_secs(4);
        while !waiting() {
            assert!(
                std::time::Instant::now() < deadline,
                "the writer did not wait for the chain's row"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        release.send(()).expect("release");
        closing.join().expect("closer").expect("the take committed");
        let err = writer
            .join()
            .expect("writer")
            .expect_err("a chain closed meanwhile takes no entry");
        assert!(err.contains("is closed"), "{err}");
        let chain = lines(&test, &a.chain);
        assert!(
            chain
                .last()
                .expect("entries")
                .contains("audit.chain_closed"),
            "{chain:#?}"
        );
    }

    /// An archive that ends in a torn line, a crash mid-write, is refused, naming the file, rather
    /// than recorded as an end that could never verify; one whose chain breaks is refused too.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn an_archive_that_ends_in_a_torn_line_is_refused_naming_the_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        file_record(dir.path(), 3);
        let archive = dir.path().join(fleet_server::stores::fs::AUDIT);
        assert!(archive_end(&archive).expect("whole").is_some());
        let file = fleet_server::stores::fs::audit_files(&archive)
            .expect("files")
            .pop()
            .expect("a file");
        let mut text = std::fs::read_to_string(&file).expect("read");
        let whole = text.clone();
        text.push_str("{\"seq\":4,\"pr");
        std::fs::write(&file, &text).expect("write");
        let err = archive_end(&archive).expect_err("a torn end");
        assert!(
            err.contains("torn") && err.contains(&file.display().to_string()),
            "{err}"
        );

        let broken = whole.replacen("\"n\":1", "\"n\":7", 1);
        std::fs::write(&file, broken).expect("write");
        let err = archive_end(&archive).expect_err("a broken chain");
        assert!(err.contains("chain breaks"), "{err}");
    }

    /// An archive the file store repaired after a crash (the torn line kept, then
    /// `audit.chain_broken` chained on it) is taken as the archive and its link verifies; only a
    /// torn line still at the end is refused.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn an_archive_the_file_store_repaired_after_a_crash_is_linked() {
        let dir = tempfile::tempdir().expect("tempdir");
        file_record(dir.path(), 3);
        let archive = dir.path().join(fleet_server::stores::fs::AUDIT);
        let file = fleet_server::stores::fs::audit_files(&archive)
            .expect("files")
            .pop()
            .expect("a file");
        // A crash mid-write: the last entry is cut short.
        let text = std::fs::read_to_string(&file).expect("read");
        std::fs::write(&file, &text[..text.len() - 20]).expect("tear");
        assert!(archive_end(&archive).expect_err("torn").contains("torn"));
        // The file store's next start repairs it.
        file_record(dir.path(), 1);
        let repaired = std::fs::read_to_string(&file).expect("read");
        assert!(
            repaired.contains("audit.chain_broken") && repaired.contains("\"last_whole\""),
            "{repaired}"
        );
        let end = archive_end(&archive)
            .expect("a repaired archive")
            .expect("entries");
        assert_eq!(end.0, 4, "two whole entries, the broken mark and one more");

        let Some(test) = TestDatabase::named() else {
            return;
        };
        let database = shared(&test);
        let first = database
            .take_lease(
                "host-a",
                LAPSE,
                &Terms {
                    archive: Some(end.clone()),
                    ..Terms::default()
                },
            )
            .expect("lease");
        assert!(lines(&test, &first.instance_id)[0].contains(&end.1));
        let verified = verify(&database, Some(&archive), None).expect("verify");
        assert!(!verified.failed, "{:?}", verified.lines);
    }

    /// An archive the file store repaired after a crash: three entries, the last torn, then a
    /// start that repairs it and one entry more.
    fn repaired_archive(root: &Path) -> std::path::PathBuf {
        file_record(root, 3);
        let file =
            fleet_server::stores::fs::audit_files(&root.join(fleet_server::stores::fs::AUDIT))
                .expect("files")
                .pop()
                .expect("a file");
        let text = std::fs::read_to_string(&file).expect("read");
        std::fs::write(&file, &text[..text.len() - 20]).expect("tear");
        file_record(root, 1);
        file
    }

    /// The archive's lines, one per line of `file`.
    fn archive_lines(file: &Path) -> Vec<String> {
        std::fs::read_to_string(file)
            .expect("read")
            .lines()
            .map(str::to_string)
            .collect()
    }

    /// Lines before a genuine repair replaced by a chain of their own from 64 zeros: the repair
    /// still chains on the torn line and the archive still ends where the predecessor names, but
    /// the repair's `last_whole` names an entry that is gone, so `audit-verify --archive` fails.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn an_archive_whose_entries_before_a_repair_were_replaced_fails_audit_verify() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = repaired_archive(dir.path());
        let archive = dir.path().join(fleet_server::stores::fs::AUDIT);
        let end = archive_end(&archive).expect("genuine").expect("entries");
        let kept = archive_lines(&file);
        assert!(kept[3].contains("audit.chain_broken"), "{kept:#?}");
        let first = render(1, 0, &admitted(7), GENESIS);
        let second = render(2, 0, &admitted(8), &line_hash(&first));
        let forged = [first, second]
            .into_iter()
            .chain(kept[2..].iter().cloned())
            .map(|line| line + "\n")
            .collect::<String>();
        std::fs::write(&file, forged).expect("forge");
        let err = archive_end(&archive).expect_err("forged");
        assert!(err.contains("last_whole"), "{err}");

        let Some(test) = TestDatabase::named() else {
            return;
        };
        let database = shared(&test);
        let first = database
            .take_lease(
                "host-a",
                LAPSE,
                &Terms {
                    archive: Some(end.clone()),
                    ..Terms::default()
                },
            )
            .expect("lease");
        assert!(lines(&test, &first.instance_id)[0].contains(&end.1));
        let verified = verify(&database, Some(&archive), None).expect("verify");
        assert!(verified.failed, "{:?}", verified.lines);
        assert!(
            verified
                .lines
                .iter()
                .any(|line| line.contains("last_whole")),
            "{:?}",
            verified.lines
        );
    }

    /// An archive whose repair names no `last_whole` holds, and `audit-verify --archive` names it
    /// as a repair without a link.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn an_archive_with_a_repair_without_a_link_holds_and_names_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = repaired_archive(dir.path());
        let archive = dir.path().join(fleet_server::stores::fs::AUDIT);
        let mut lines = archive_lines(&file);
        let mut broken: serde_json::Value = serde_json::from_str(&lines[3]).expect("json");
        broken
            .as_object_mut()
            .expect("object")
            .remove("last_whole")
            .expect("a link");
        lines[3] = broken.to_string();
        let mut after: serde_json::Value = serde_json::from_str(&lines[4]).expect("json");
        after["prev"] = line_hash(&lines[3]).into();
        lines[4] = after.to_string();
        std::fs::write(&file, lines.join("\n") + "\n").expect("write");
        let Some(archive_end) = archive_checked(&archive).expect("held") else {
            panic!("entries");
        };
        assert!(
            archive_end.unlinked.len() == 1
                && archive_end.unlinked[0].contains(&format!("{}:4", file.display()))
                && archive_end.unlinked[0].contains("a repair without a link"),
            "{:?}",
            archive_end.unlinked
        );

        let Some(test) = TestDatabase::named() else {
            return;
        };
        let database = shared(&test);
        database
            .take_lease(
                "host-a",
                LAPSE,
                &Terms {
                    archive: Some(archive_end.end),
                    ..Terms::default()
                },
            )
            .expect("lease");
        let verified = verify(&database, Some(&archive), None).expect("verify");
        assert!(!verified.failed, "{:?}", verified.lines);
        assert!(
            verified
                .lines
                .iter()
                .any(|line| line.contains("a repair without a link")),
            "{:?}",
            verified.lines
        );
    }

    /// A batch whose first lines are stored, but stored differently than this instance wrote
    /// them, is refused, and the refusal says what to do: check the record, and restart onto a
    /// new lease.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn a_line_stored_where_this_instance_wrote_another_is_refused_naming_the_next_step() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let database = shared(&test);
        let chain = database
            .take_lease("host-a", LAPSE, &Terms::default())
            .expect("lease")
            .instance_id;
        let (_held, watched) = watch::channel(Some(chain.clone()));
        let mut store = PgAuditStore::new(database, watched);
        store.chain();
        let line = render(1, 0, &admitted(1).with("chain", chain.as_str()), GENESIS);
        let err = store
            .append(1, &[&line])
            .expect_err("entry 1 is chain_opened");
        assert!(
            err.contains("did not write there")
                && err.contains("server-ha audit-verify --config")
                && err.contains("restart this instance"),
            "{err}"
        );
    }

    /// The archive is read and offered only while the database holds no chain: a later start
    /// neither reads `data_dir/audit/` nor stops on it, and the first chain names nothing new.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn the_archive_is_offered_only_before_the_first_chain() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let dir = tempfile::tempdir().expect("tempdir");
        file_record(dir.path(), 3);
        let archive = dir.path().join(fleet_server::stores::fs::AUDIT);
        let file = fleet_server::stores::fs::audit_files(&archive)
            .expect("files")
            .pop()
            .expect("a file");
        let whole = std::fs::read_to_string(&file).expect("read");
        std::fs::write(&file, format!("{whole}{{\"seq\":4,\"pr")).expect("tear");
        let database = shared(&test);
        let err = archive_in(&database, &archive).expect_err("no chain yet: it is read");
        assert!(err.contains("torn"), "{err}");

        std::fs::write(&file, &whole).expect("mend");
        let terms = Terms {
            archive: archive_in(&database, &archive).expect("offer"),
            ..Terms::default()
        };
        assert!(terms.archive.is_some());
        database.take_lease("host-a", LAPSE, &terms).expect("lease");

        std::fs::write(&file, format!("{whole}{{\"seq\":4,\"pr")).expect("tear");
        assert_eq!(
            archive_in(&database, &archive).expect("a chain exists: it is not read"),
            None
        );
    }

    /// A chain that names a predecessor while the database records no archive fails
    /// `audit-verify`, with or without `--archive`: the archive's row is gone.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn a_predecessor_whose_archive_row_is_gone_fails_verification() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let dir = tempfile::tempdir().expect("tempdir");
        file_record(dir.path(), 3);
        let archive = dir.path().join(fleet_server::stores::fs::AUDIT);
        let database = shared(&test);
        let terms = Terms {
            archive: archive_in(&database, &archive).expect("offer"),
            ..Terms::default()
        };
        database.take_lease("host-a", LAPSE, &terms).expect("lease");
        test.sql("DELETE FROM audit_archive");
        for checked in [None, Some(archive.as_path())] {
            let verified = verify(&database, checked, None).expect("verify");
            assert!(verified.failed, "{:?}", verified.lines);
            assert!(
                verified
                    .lines
                    .iter()
                    .any(|line| line.contains("records no archive")),
                "{:?}",
                verified.lines
            );
        }
    }

    /// An archive the database records that no chain names as its predecessor fails
    /// `audit-verify`, with or without `--archive`: the first chain is gone.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn an_archive_no_chain_names_fails_verification() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let database = shared(&test);
        database
            .take_lease("host-a", LAPSE, &Terms::default())
            .expect("lease");
        test.sql("INSERT INTO audit_archive (seq, hash) VALUES (3, 'abc')");
        let verified = verify(&database, None, None).expect("verify");
        assert!(verified.failed, "{:?}", verified.lines);
        assert!(
            verified
                .lines
                .iter()
                .any(|line| line.contains("no chain names it")),
            "{:?}",
            verified.lines
        );
    }
}
