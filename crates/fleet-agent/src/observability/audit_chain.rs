//! The link of the Client's audit chain (SEC-audit-records-chained): each entry names the SHA-256
//! of the line before it as written and the first entry of a chain names 64 zeros; the read once
//! more of a record a running program may be writing; and the check of the entry that closes a
//! torn end (§3 and §21). The Server holds its own, which reads a record of the same shape
//! (DEV-libraries-packaged-before-published §10).

use std::time::Duration;

use sha2::{Digest, Sha256};

/// The `prev` of the first entry of a chain: no line comes before it.
pub const GENESIS: &str = "0000000000000000000000000000000000000000000000000000000000000000";

/// The SHA-256 of a line as written, its newline left out, in lowercase hex: the `prev` of the
/// entry after it.
#[must_use]
pub fn line_hash(line: &[u8]) -> String {
    hex::encode(Sha256::digest(line))
}

/// How long a verify waits before it reads a record again that broke: longer than a running
/// program takes for the one write that ends a line.
pub const READ_AGAIN_AFTER: Duration = Duration::from_millis(100);

/// Reads a record that a running program may be writing as it is read, without a lock: `read`
/// once, and where `breaks` says that read broke, `pause`, then `read` once more. What the second
/// read finds is returned. Which result breaks is the record's to say: the Server's is a broken
/// chain, the Client's also a file it listed and could not read.
pub fn read_again_on_break<T>(
    mut read: impl FnMut() -> T,
    breaks: impl Fn(&T) -> bool,
    pause: impl FnOnce(),
) -> T {
    let first = read();
    if !breaks(&first) {
        return first;
    }
    pause();
    read()
}

/// The event of the entry that closes a torn end.
const CHAIN_BROKEN: &str = "audit.chain_broken";

/// How the entry after a run of torn lines closes it, as [`check_repair`] finds it.
#[derive(Debug, PartialEq, Eq)]
pub enum Repair {
    /// It names the expected `last_whole`, or names one where none is expected.
    Linked,
    /// It names no `last_whole`, so the entries after it do not bind those before it. Whether
    /// that holds is the record's to say.
    Unlinked,
}

/// Why the entry after a run of torn lines does not close it.
#[derive(Debug, PartialEq, Eq)]
pub enum RepairFault {
    /// It is no `audit.chain_broken` chained on the last torn line by its `prev`.
    NotARepair,
    /// It names as `last_whole` another hash than the last whole entry before the run.
    LastWhole {
        /// The hash it names.
        named: String,
    },
}

/// Checks the entry after a run of torn lines, whose last line hashes to `torn_hash`: its `event`,
/// its `prev`, and the `last_whole` it `named`. `expected` is the hash the record requires as
/// `last_whole`, or `None` where it requires none, such as where no whole entry comes before the
/// run (SEC-audit-records-chained §3 and §21).
///
/// # Errors
/// [`RepairFault`] when the entry does not close the run.
pub fn check_repair(
    event: Option<&str>,
    prev: &str,
    torn_hash: &str,
    named: Option<&str>,
    expected: Option<&str>,
) -> Result<Repair, RepairFault> {
    if event != Some(CHAIN_BROKEN) || prev != torn_hash {
        return Err(RepairFault::NotARepair);
    }
    match (named, expected) {
        (None, _) => Ok(Repair::Unlinked),
        (Some(named), Some(expected)) if named != expected => Err(RepairFault::LastWhole {
            named: named.to_owned(),
        }),
        (Some(_), _) => Ok(Repair::Linked),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    /// A record that breaks on the first read is read once more after the pause, and what the
    /// second read finds is returned; one that holds is read once, without the pause.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn a_read_that_breaks_is_made_once_more_after_the_pause() {
        let reads = Cell::new(0);
        let paused = Cell::new(false);
        let read = || {
            reads.set(reads.get() + 1);
            if reads.get() == 1 {
                Err("torn")
            } else {
                Ok("whole")
            }
        };
        let found = read_again_on_break(read, Result::is_err, || paused.set(true));
        assert_eq!(found, Ok("whole"));
        assert_eq!(reads.get(), 2);
        assert!(paused.get());

        let reads = Cell::new(0);
        let held = read_again_on_break(
            || {
                reads.set(reads.get() + 1);
                Ok::<_, ()>(())
            },
            Result::is_err,
            || panic!("a whole read is not made again"),
        );
        assert_eq!(held, Ok(()));
        assert_eq!(reads.get(), 1);
    }

    /// The entry after a torn run closes it only as an `audit.chain_broken` chained on its last
    /// line; it is linked when it names the expected `last_whole`, or any where none is expected,
    /// unlinked when it names none, and refused when it names another.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn the_entry_after_a_torn_run_closes_it_only_as_a_chained_repair() {
        let broken = Some(CHAIN_BROKEN);
        assert_eq!(
            check_repair(broken, "t", "t", Some("w"), Some("w")),
            Ok(Repair::Linked)
        );
        assert_eq!(
            check_repair(broken, "t", "t", Some("x"), None),
            Ok(Repair::Linked)
        );
        assert_eq!(
            check_repair(broken, "t", "t", None, Some("w")),
            Ok(Repair::Unlinked)
        );
        assert_eq!(
            check_repair(broken, "t", "t", Some("x"), Some("w")),
            Err(RepairFault::LastWhole {
                named: "x".to_owned()
            })
        );
        assert_eq!(
            check_repair(broken, "u", "t", Some("w"), Some("w")),
            Err(RepairFault::NotARepair)
        );
        assert_eq!(
            check_repair(Some("audit.other"), "t", "t", Some("w"), Some("w")),
            Err(RepairFault::NotARepair)
        );
        assert_eq!(
            check_repair(None, "t", "t", Some("w"), Some("w")),
            Err(RepairFault::NotARepair)
        );
    }

    /// The genesis is as long as a hash, and a line hashes to the SHA-256 of its bytes.
    /// Verifies: SEC-audit-records-chained, Q-9
    #[test]
    fn a_line_hashes_to_its_sha256_and_the_genesis_is_as_long() {
        assert_eq!(GENESIS.len(), line_hash(b"").len());
        assert_eq!(
            line_hash(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
