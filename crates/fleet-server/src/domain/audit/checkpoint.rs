//! A signed checkpoint as its entry holds it (SEC-audit-records-chained §11): the heads it
//! names, the port that tells the writer which heads to name, the digest the audit key signs, and
//! the reading of its line (SRV-groups-ranked-stores-behind-ports §15, §16). The check of its
//! signature is the adapter's.

use base64::Engine as _;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::{Entry, Field};

/// The entry a checkpoint is.
pub const CHECKPOINT: &str = "audit.checkpoint";

/// The entry a checkpoint that could not be signed or written leaves instead.
pub const CHECKPOINT_FAILED: &str = "audit.checkpoint_failed";

/// The head of one chain, as a checkpoint names it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Head {
    pub chain: String,
    /// The `seq` of its last entry, 0 for a chain that holds none.
    pub seq: u64,
    /// That entry's hash, 64 zeros for a chain that holds none.
    pub hash: String,
    pub closed: bool,
}

impl Head {
    fn to_json(&self) -> Value {
        json!({"chain": self.chain, "seq": self.seq, "hash": self.hash, "closed": self.closed})
    }

    fn from_json(value: &Value) -> Option<Head> {
        Some(Head {
            chain: value.get("chain")?.as_str()?.to_string(),
            seq: value.get("seq")?.as_u64()?,
            hash: value.get("hash")?.as_str()?.to_string(),
            closed: value.get("closed")?.as_bool()?,
        })
    }
}

/// The newest checkpoint, as the signer goes on from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tip {
    pub checkpoint_seq: u64,
    /// The hash of its line as written.
    pub hash: String,
    /// The line, where the store still holds it: a pruned or rotated one is known by its
    /// `checkpoint_seq` and hash alone.
    pub line: Option<String>,
}

impl Tip {
    /// The heads the line names; none when the line is gone.
    #[must_use]
    pub fn heads(&self) -> Option<Vec<Head>> {
        self.line
            .as_deref()
            .and_then(|line| parse_checkpoint(line).ok())
            .map(|parsed| parsed.heads)
    }
}

/// What the signer found before a checkpoint: the newest one, and the heads of the chains the
/// store holds besides the signer's own, which the writer adds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Prepared {
    pub tip: Option<Tip>,
    pub heads: Vec<Head>,
}

/// Where the signer reads what a checkpoint names, and whether this process signs now.
pub trait CheckpointSource: Send {
    /// The newest checkpoint and the heads of every chain to name, or `None` when this process
    /// does not sign now.
    ///
    /// # Errors
    /// Returns an error when the store cannot be read.
    fn prepare(&mut self) -> Result<Option<Prepared>, String>;

    /// Told once a checkpoint is written, as `tip`.
    fn written(&mut self, tip: Tip) {
        let _ = tip;
    }
}

/// The checkpoint entry before it is signed: it gets its `seq`, `time`, `prev` and, on
/// PostgreSQL, `chain` as every entry does.
#[must_use]
pub fn unsigned_entry(
    checkpoint_seq: u64,
    checkpoint_prev: &str,
    heads: &[Head],
    label: &str,
    key_sha256: &str,
) -> Entry {
    let mut entry = Entry::new(CHECKPOINT, "signed")
        .with("checkpoint_seq", checkpoint_seq)
        .with("checkpoint_prev", checkpoint_prev.to_string());
    entry.fields.insert(
        "heads".into(),
        Field::Json(Value::Array(heads.iter().map(Head::to_json).collect()).to_string()),
    );
    entry.fields.insert(
        "key".into(),
        Field::Json(json!({"label": label, "sha256": key_sha256}).to_string()),
    );
    entry
}

/// The entry a checkpoint that was not written leaves, naming why.
#[must_use]
pub fn checkpoint_failed_entry(error: &str) -> Entry {
    Entry::new(CHECKPOINT_FAILED, "failed").with("error", error.to_string())
}

/// The SHA-256 a checkpoint's `sig` signs: of its line as written, without `sig`.
///
/// # Errors
/// Returns an error when the line is no JSON object.
pub fn signed_digest(line: &str) -> Result<[u8; 32], String> {
    let mut value: Value =
        serde_json::from_str(line).map_err(|e| format!("not an audit entry: {e}"))?;
    let object = value
        .as_object_mut()
        .ok_or_else(|| "not an audit entry: no JSON object".to_string())?;
    object.remove("sig");
    Ok(Sha256::digest(value.to_string().as_bytes()).into())
}

/// A checkpoint as its line holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedCheckpoint {
    pub checkpoint_seq: u64,
    pub checkpoint_prev: String,
    pub heads: Vec<Head>,
    pub key_label: String,
    pub key_sha256: String,
    pub sig: Vec<u8>,
    /// When it was written, in milliseconds since the epoch.
    pub time_ms: u64,
}

/// Reads a checkpoint's line.
///
/// # Errors
/// Names the first field that is missing or malformed.
pub fn parse_checkpoint(line: &str) -> Result<ParsedCheckpoint, String> {
    let value: Value =
        serde_json::from_str(line).map_err(|e| format!("not an audit entry: {e}"))?;
    if value.get("event").and_then(Value::as_str) != Some(CHECKPOINT) {
        return Err(format!("not an {CHECKPOINT}"));
    }
    let missing = |key: &str| format!("the checkpoint has no valid {key}");
    let text = |key: &str| value.get(key).and_then(Value::as_str);
    let heads = value
        .get("heads")
        .and_then(Value::as_array)
        .ok_or_else(|| missing("heads"))?
        .iter()
        .map(|head| Head::from_json(head).ok_or_else(|| missing("head")))
        .collect::<Result<Vec<_>, _>>()?;
    let key = value.get("key").ok_or_else(|| missing("key"))?;
    Ok(ParsedCheckpoint {
        checkpoint_seq: value
            .get("checkpoint_seq")
            .and_then(Value::as_u64)
            .ok_or_else(|| missing("checkpoint_seq"))?,
        checkpoint_prev: text("checkpoint_prev")
            .ok_or_else(|| missing("checkpoint_prev"))?
            .to_string(),
        heads,
        key_label: key
            .get("label")
            .and_then(Value::as_str)
            .ok_or_else(|| missing("key label"))?
            .to_string(),
        key_sha256: key
            .get("sha256")
            .and_then(Value::as_str)
            .ok_or_else(|| missing("key sha256"))?
            .to_string(),
        sig: text("sig")
            .and_then(|sig| base64::engine::general_purpose::STANDARD.decode(sig).ok())
            .ok_or_else(|| missing("sig"))?,
        time_ms: entry_time_ms(&value).ok_or_else(|| missing("time"))?,
    })
}

/// The `time` of an entry, in milliseconds since the epoch.
#[must_use]
pub fn entry_time_ms(value: &Value) -> Option<u64> {
    let time = value.get("time").and_then(Value::as_str)?;
    let parsed =
        time::OffsetDateTime::parse(time, &time::format_description::well_known::Rfc3339).ok()?;
    u64::try_from(parsed.unix_timestamp_nanos() / 1_000_000).ok()
}

/// The `checkpoint_seq` and `checkpoint_hash` an `audit.rotated` or `audit.pruned` names as the
/// last checkpoint it removed.
#[must_use]
pub fn removed_checkpoint(value: &Value) -> Option<(u64, String)> {
    Some((
        value.get("checkpoint_seq")?.as_u64()?,
        value.get("checkpoint_hash")?.as_str()?.to_string(),
    ))
}
