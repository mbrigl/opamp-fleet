//! Which chain the next line goes into (SEC-audit-records-chained §7,
//! SRV-groups-ranked-stores-behind-ports §16): a store of one chain per lease writes into the chain
//! of the lease held now, takes it up where it ends, and gives the lines not yet written their
//! place in it again; and the entries that open, close and resume a chain.

use super::{line_hash, Chain, Entry, Tail, GENESIS};

/// The event that closes a chain.
pub const CHAIN_CLOSED: &str = "audit.chain_closed";

/// The event that opens a chain.
pub const CHAIN_OPENED: &str = "audit.chain_opened";

/// Why a chain was closed: its own writer at an orderly shutdown.
pub const CLOSED_SHUTDOWN: &str = "shutdown";

/// Why a chain was closed: its lease lapsed, and the instance that took it over closed it.
pub const CLOSED_LEASE_LAPSED: &str = "lease_lapsed";

/// Why a chain was closed: its holder is gone, and another instance closed it.
pub const CLOSED_HOLDER_GONE: &str = "holder_gone";

/// Where the next lines go, in a store of one chain per lease.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Next {
    /// Into the chain the lines were placed in.
    Stay,
    /// Into the chain of the lease held now, taken up where it ends, the lines placed again.
    Switch(String),
    /// Nowhere: no lease is held, so there is no chain to write into.
    NoChain,
}

/// Where the next lines go, when they were placed in the chain `placed` and the store names
/// `held` as the chain of the lease held now.
#[must_use]
pub fn next_chain(placed: Option<&str>, held: &Chain) -> Next {
    match held {
        Chain::Unleased => Next::NoChain,
        Chain::Lease(chain) if placed != Some(chain.as_str()) => Next::Switch(chain.clone()),
        Chain::Lease(_) | Chain::One => Next::Stay,
    }
}

/// The `seq` and the hash a chain goes on from: those of its last line, or 0 and the 64 zeros of
/// a chain that holds none.
#[must_use]
pub fn chain_start(tail: Option<&Tail>) -> (u64, String) {
    tail.map_or_else(
        || (0, GENESIS.to_string()),
        |tail| (tail.last_seq, line_hash(&tail.last_line)),
    )
}

/// How many of `placed`, in order, the old chain holds already as `stored` holds them: a write
/// whose answer was lost may have landed, and those lines are written, never written twice.
#[must_use]
pub fn landed<'a>(placed: impl IntoIterator<Item = &'a str>, stored: &[String]) -> usize {
    placed
        .into_iter()
        .zip(stored)
        .take_while(|(line, stored)| *line == stored.as_str())
        .count()
}

/// The entry that opens the chain `chain` of an instance on `host`.
#[must_use]
pub fn chain_opened_entry(chain: &str, host: &str) -> Entry {
    Entry::new(CHAIN_OPENED, "recorded")
        .with("chain", chain)
        .with("host", host)
}

/// The opening entry of the first chain, naming as its predecessor the archive's last entry, its
/// `seq` and its hash (SEC-audit-records-chained §9).
#[must_use]
pub fn after_predecessor(opened: Entry, seq: u64, hash: String) -> Entry {
    opened
        .with("predecessor_seq", seq)
        .with("predecessor_hash", hash)
}

/// The entry that closes a chain, naming why: `shutdown` from its own writer, or the reason the
/// instance that closes another's chain names.
#[must_use]
pub fn chain_closed_entry(reason: &str) -> Entry {
    Entry::new(CHAIN_CLOSED, "recorded").with("reason", reason)
}

/// The entry that says the record is written again after a write failed; the decisions that went
/// unrecorded meanwhile are told in it.
#[must_use]
pub fn resumed_entry() -> Entry {
    Entry::new("audit.resumed", "recorded")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Verifies: SEC-audit-records-chained
    #[test]
    fn the_next_lines_follow_the_lease_held_now() {
        let lease = |id: &str| Chain::Lease(id.to_string());
        assert_eq!(next_chain(Some("a"), &lease("a")), Next::Stay);
        assert_eq!(next_chain(Some("a"), &lease("b")), Next::Switch("b".into()));
        assert_eq!(next_chain(None, &lease("a")), Next::Switch("a".into()));
        assert_eq!(next_chain(Some("a"), &Chain::Unleased), Next::NoChain);
        assert_eq!(next_chain(None, &Chain::One), Next::Stay);
    }

    /// Verifies: SEC-audit-records-chained
    #[test]
    fn a_chain_goes_on_from_its_last_line_or_from_genesis() {
        assert_eq!(chain_start(None), (0, GENESIS.to_string()));
        let tail = Tail {
            last_line: "{\"seq\":7}".to_string(),
            last_seq: 7,
            torn: false,
            last_whole: None,
        };
        assert_eq!(chain_start(Some(&tail)), (7, line_hash("{\"seq\":7}")));
    }

    /// Verifies: SEC-audit-records-chained
    #[test]
    fn only_the_lines_the_old_chain_holds_in_order_have_landed() {
        let stored = vec!["a".to_string(), "b".to_string(), "x".to_string()];
        assert_eq!(landed(["a", "b", "c"], &stored), 2);
        assert_eq!(landed(["b", "a"], &stored), 0);
        assert_eq!(landed(["a"], &[]), 0);
    }
}
