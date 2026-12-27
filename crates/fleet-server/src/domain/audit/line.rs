//! An entry as its line (SEC-audit-records-chained, SRV-groups-ranked-stores-behind-ports §16): the
//! line and its hash, the lease a decision was taken under and how the line names it, and the
//! entries the record writes of its own.

use serde_json::{Map, Value};

use super::{Entry, Field};

/// What `taken_under` names for a decision taken while the instance held no lease.
pub const TAKEN_UNDER_NO_LEASE: &str = "none";

/// The hash a chain starts from.
pub use fleet_core::audit_chain::GENESIS;

/// The lease a decision was taken under, as its entry names it where the store keeps one chain
/// per lease
/// (SEC-audit-records-chained §7).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Under {
    /// No lease to name: the store keeps one chain, or the writer adds the entry of its own.
    Unmarked,
    /// The lease whose chain this is.
    Lease(String),
    /// No lease was held: `taken_under` `none` in whichever chain the entry goes into.
    NoLease,
}

/// The lease a decision taken now is taken under, by what `held` names and its proof.
#[must_use]
pub fn under(
    held: Option<&(
        crate::domain::lease::Held,
        Option<crate::domain::lease::Proof>,
    )>,
) -> Under {
    let Some((held, proof)) = held else {
        return Under::Unmarked;
    };
    if proof.as_ref().is_some_and(|proof| !proof.holds()) {
        return Under::NoLease;
    }
    held.borrow().clone().map_or(Under::NoLease, Under::Lease)
}

/// The SHA-256 of a line as written, hex.
#[must_use]
pub fn line_hash(line: &str) -> String {
    fleet_core::audit_chain::line_hash(line.as_bytes())
}

/// An entry as the line it is written as: `seq`, `time` (RFC 3339, UTC, from `time_ms`), `event`,
/// `outcome`, its fields, and `prev`, one JSON object.
#[must_use]
pub fn render(seq: u64, time_ms: u64, entry: &Entry, prev: &str) -> String {
    let mut line = Map::new();
    line.insert("seq".into(), seq.into());
    line.insert("time".into(), rfc3339(time_ms).into());
    line.insert("event".into(), entry.event.clone().into());
    line.insert("outcome".into(), entry.outcome.clone().into());
    for (key, value) in &entry.fields {
        let value = match value {
            Field::Text(text) => Value::from(text.clone()),
            Field::Unsigned(n) => Value::from(*n),
            Field::Signed(n) => Value::from(*n),
            Field::Flag(flag) => Value::from(*flag),
            Field::Json(text) => {
                serde_json::from_str(text).unwrap_or_else(|_| Value::from(text.clone()))
            }
        };
        line.insert(key.clone(), value);
    }
    line.insert("prev".into(), prev.into());
    Value::Object(line).to_string()
}

fn rfc3339(ms: u64) -> String {
    let nanos = i128::from(ms) * 1_000_000;
    time::OffsetDateTime::from_unix_timestamp_nanos(nanos)
        .ok()
        .and_then(|t| {
            t.format(&time::format_description::well_known::Rfc3339)
                .ok()
        })
        .unwrap_or_default()
}

/// The entry as it is placed in the chain: with `unrecorded_before` where decisions went
/// unrecorded before it, and, in a chain of a lease, the chain it is in and, when its decision was
/// taken under another lease, that lease's chain as `taken_under`, or `none` when it was taken
/// under no lease (SEC-audit-records-chained §7).
#[must_use]
pub fn mark(entry: &Entry, unrecorded: u64, chain: Option<&str>, under: &Under) -> Entry {
    let mut entry = entry.clone();
    if unrecorded > 0 {
        entry
            .fields
            .insert("unrecorded_before".into(), Field::Unsigned(unrecorded));
    }
    if let Some(chain) = chain {
        entry
            .fields
            .insert("chain".into(), Field::Text(chain.to_string()));
        let taken_under = match under {
            Under::Lease(under) if under != chain => Some(under.clone()),
            Under::NoLease => Some(TAKEN_UNDER_NO_LEASE.to_string()),
            Under::Lease(_) | Under::Unmarked => None,
        };
        if let Some(under) = taken_under {
            entry
                .fields
                .insert("taken_under".into(), Field::Text(under));
        }
    }
    entry
}

/// The entry that records a deleted file: the hash of its last line, and the last checkpoint it
/// held, which a verifier goes on from (SEC-audit-records-chained §10).
#[must_use]
pub fn rotated_entry(file: String, last_line: &str, checkpoint: Option<(u64, String)>) -> Entry {
    let mut entry =
        Entry::new("audit.rotated", "recorded").with("deleted_last_hash", line_hash(last_line));
    if let Some((seq, hash)) = checkpoint {
        entry = entry
            .with("checkpoint_seq", seq)
            .with("checkpoint_hash", hash);
    }
    entry.with("deleted", file)
}

/// The entry that repairs a torn last line: `last_whole` binds what follows to the entries
/// before it, since the torn piece holds no `prev` of its own.
#[must_use]
pub fn chain_broken_entry(last_whole: String) -> Entry {
    Entry::new("audit.chain_broken", "recorded").with("last_whole", last_whole)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Verifies: SEC-audit-records-chained
    #[test]
    fn a_line_in_a_chain_of_a_lease_names_its_chain_and_where_its_decision_was_taken() {
        let entry = Entry::new("operator.act", "allowed");
        let same = mark(&entry, 0, Some("a"), &Under::Lease("a".into()));
        assert_eq!(same.fields.get("chain"), Some(&Field::Text("a".into())));
        assert_eq!(same.fields.get("taken_under"), None);
        let lapsed = mark(&entry, 2, Some("b"), &Under::Lease("a".into()));
        assert_eq!(
            lapsed.fields.get("taken_under"),
            Some(&Field::Text("a".into()))
        );
        assert_eq!(
            lapsed.fields.get("unrecorded_before"),
            Some(&Field::Unsigned(2))
        );
        let none = mark(&entry, 0, Some("b"), &Under::NoLease);
        assert_eq!(
            none.fields.get("taken_under"),
            Some(&Field::Text(TAKEN_UNDER_NO_LEASE.into()))
        );
        let one_chain = mark(&entry, 0, None, &Under::NoLease);
        assert_eq!(one_chain.fields.get("chain"), None);
        assert_eq!(one_chain.fields.get("taken_under"), None);
    }

    /// The line as the record has always written it: one JSON object, its keys in the order
    /// `serde_json` writes them, which every hash of the chain covers
    /// (SRV-groups-ranked-stores-behind-ports §19).
    /// Verifies: SEC-audit-records-chained, Q-9
    #[test]
    fn a_line_is_one_json_object_chained_to_the_one_before() {
        let entry = Entry::new("admission.admitted", "admitted").with("n", 3u32);
        let line = render(1, 0, &entry, GENESIS);
        assert_eq!(
            line,
            format!(
                "{{\"event\":\"admission.admitted\",\"n\":3,\"outcome\":\"admitted\",\
                 \"prev\":\"{GENESIS}\",\"seq\":1,\"time\":\"1970-01-01T00:00:00Z\"}}"
            )
        );
        assert_eq!(line_hash(&line).len(), 64);
    }
}
