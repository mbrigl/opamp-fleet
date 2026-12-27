//! What a chain holds (SEC-audit-records-chained §3, §7, §8): `verify` over the file store's one
//! chain and `ChainWalk` over a chain of a lease (SRV-groups-ranked-stores-behind-ports §16).

use serde_json::Value;

use fleet_core::audit_chain::{check_repair, Repair, RepairFault};

use super::{line_hash, GENESIS};

/// A chain [`verify`] found to hold.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Held {
    /// How many entries it holds.
    pub entries: u64,
    /// Where each repair without a link is: an `audit.chain_broken` after a torn line that names
    /// no `last_whole`, so the entries before it are not bound by those after it.
    pub unlinked: Vec<String>,
}

impl Held {
    /// One line per repair without a link, for a report.
    #[must_use]
    pub fn unlinked_lines(&self) -> Vec<String> {
        self.unlinked
            .iter()
            .map(|place| {
                format!(
                    "{place}: a repair without a link — the audit.chain_broken after a torn line \
                     names no last_whole, so the entries before it are not bound by those after it"
                )
            })
            .collect()
    }
}

/// Walks lines in order and names the first whose `prev` does not match the line before it
/// (SEC-audit-records-chained §3); [`Held`] when the whole chain holds. Lines that are not entries
/// hold when the file store repaired them: the torn pieces crashes left, the repair's own among
/// them, followed by one `audit.chain_broken` chained on the last of them and naming as
/// `last_whole` the hash of the entry before the first. Torn lines nothing follows do not hold. A
/// repair of one torn line that names no `last_whole` holds and is named in [`Held::unlinked`]; a
/// repair of more than one must name it.
///
/// # Errors
/// Returns the position of the first break.
pub fn verify<'a>(lines: impl IntoIterator<Item = (String, &'a str)>) -> Result<Held, String> {
    /// A run of lines that are not entries, which the next entry must record as broken.
    struct Torn {
        /// Where the run starts.
        place: String,
        /// Why its first line is not an entry.
        why: String,
        /// The hash of its last line, which the repair chains on.
        hash: String,
        /// How many lines it holds.
        lines: usize,
    }
    let mut prev: Option<String> = None;
    let mut torn: Option<Torn> = None;
    let mut held = Held::default();
    for (place, line) in lines {
        let value: Value = match serde_json::from_str(line) {
            Ok(value) => value,
            Err(e) => {
                match &mut torn {
                    Some(run) => {
                        run.hash = line_hash(line);
                        run.lines += 1;
                    }
                    None => {
                        torn = Some(Torn {
                            place,
                            why: e.to_string(),
                            hash: line_hash(line),
                            lines: 1,
                        });
                    }
                }
                continue;
            }
        };
        let stated = value
            .get("prev")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("{place}: no prev"))?;
        if let Some(run) = torn.take() {
            let torn_place = &run.place;
            // Nothing before the torn line is held where no entry comes before it, as the first
            // line's `prev` is not checked either (§3: "wherever the files hold one").
            match check_repair(
                value.get("event").and_then(Value::as_str),
                stated,
                &run.hash,
                value.get("last_whole").and_then(Value::as_str),
                prev.as_deref(),
            ) {
                Err(RepairFault::NotARepair) => {
                    return Err(format!(
                        "{torn_place}: not an audit entry: {}, and the entry after it does not \
                         record it as audit.chain_broken",
                        run.why
                    ));
                }
                Err(RepairFault::LastWhole { named }) => {
                    return Err(format!(
                        "{place}: the repair of the torn line {torn_place} names last_whole \
                         {named}, not the entry before the torn line ({})",
                        prev.as_deref().unwrap_or_default()
                    ));
                }
                Ok(Repair::Unlinked) if run.lines > 1 => {
                    return Err(format!(
                        "{torn_place}: {} torn lines in a row, and the repair after them, {place}, \
                         names no last_whole",
                        run.lines
                    ));
                }
                Ok(Repair::Unlinked) => held.unlinked.push(place.clone()),
                Ok(Repair::Linked) => {}
            }
        } else if let Some(prev) = &prev {
            if stated != prev {
                return Err(format!(
                    "{place}: prev {stated} does not match the entry before it ({prev})"
                ));
            }
        }
        prev = Some(line_hash(line));
        held.entries += 1;
    }
    if let Some(run) = torn {
        return Err(format!(
            "{}: not an audit entry: {} — a torn last line a crash left, and no \
             audit.chain_broken follows it",
            run.place, run.why
        ));
    }
    Ok(held)
}

/// A chain of a lease as [`ChainWalk`] found it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Walked {
    /// How many entries it holds.
    pub entries: u64,
    /// Its last entry: `seq`, `event` and `time`.
    pub last_seq: u64,
    pub last_event: String,
    pub last_time: String,
    /// Whether it is closed: it ends with `audit.chain_closed` on the hash its record holds.
    pub closed: bool,
    /// The `seq` and the hash of the archive's last entry, where its `audit.chain_opened` names
    /// them as its predecessor
    /// (SEC-audit-records-chained §9).
    pub predecessor: Option<(u64, String)>,
}

/// Walks one chain of a lease in `seq` order
/// (SEC-audit-records-chained §7 and §8):
/// it starts with `audit.chain_opened` and 64 zeros as `prev`, or, once pruned, after an entry an
/// `audit.pruned` names as the last it removed; every entry names the chain, carries the `seq`
/// after the one before and the hash of the one before as its `prev`, and nothing follows an
/// `audit.chain_closed`. Every error names the chain and the first entry that fails.
pub struct ChainWalk {
    chain: String,
    entries: u64,
    last: Option<(u64, String, String, String)>,
    closed_at: Option<u64>,
    predecessor: Option<(u64, String)>,
    /// The `last_seq` and `last_hash` of every retained `audit.pruned` that names this chain.
    pruned: std::collections::BTreeSet<(u64, String)>,
}

impl ChainWalk {
    #[must_use]
    pub fn new(chain: &str) -> Self {
        ChainWalk {
            chain: chain.to_string(),
            entries: 0,
            last: None,
            closed_at: None,
            predecessor: None,
            pruned: std::collections::BTreeSet::new(),
        }
    }

    /// The walk, knowing the `last_seq` and `last_hash` each retained `audit.pruned` names for
    /// this chain: where the chain may begin once its first entries were pruned.
    #[must_use]
    pub fn pruned_after(mut self, links: impl IntoIterator<Item = (u64, String)>) -> Self {
        self.pruned.extend(links);
        self
    }

    /// Takes the entry the store keeps as `seq`, the next in order.
    ///
    /// # Errors
    /// Names the chain and the entry when it does not follow the one before.
    pub fn step(&mut self, seq: u64, line: &str) -> Result<(), String> {
        let chain = self.chain.clone();
        let fail = |what: String| format!("chain {chain}, entry {seq}: {what}");
        let value: Value =
            serde_json::from_str(line).map_err(|e| fail(format!("not an audit entry: {e}")))?;
        let text = |key: &str| value.get(key).and_then(Value::as_str);
        if value.get("seq").and_then(Value::as_u64) != Some(seq) {
            return Err(fail(
                "its seq is not the one it is stored under".to_string(),
            ));
        }
        if text("chain") != Some(chain.as_str()) {
            return Err(fail("it does not name this chain".to_string()));
        }
        if let Some(closed) = self.closed_at {
            return Err(fail(format!(
                "it follows the audit.chain_closed of entry {closed}"
            )));
        }
        let event = text("event").unwrap_or_default().to_string();
        let prev = text("prev").ok_or_else(|| fail("no prev".to_string()))?;
        match &self.last {
            None if seq != 1 => {
                if !self.pruned.contains(&(seq - 1, prev.to_string())) {
                    return Err(fail(format!(
                        "the chain does not begin with its audit.chain_opened, and no \
                         audit.pruned names entry {} with hash {prev} as the last it removed \
                         from it — entries before this one are missing",
                        seq - 1
                    )));
                }
            }
            None => {
                if event != "audit.chain_opened" {
                    return Err(fail(
                        "the chain does not begin with its audit.chain_opened — entries before \
                         this one are missing"
                            .to_string(),
                    ));
                }
                if prev != GENESIS {
                    return Err(fail("its prev is not 64 zeros".to_string()));
                }
                if let (Some(seq), Some(hash)) = (
                    value.get("predecessor_seq").and_then(Value::as_u64),
                    text("predecessor_hash"),
                ) {
                    self.predecessor = Some((seq, hash.to_string()));
                }
            }
            Some((last_seq, last_hash, _, _)) => {
                if seq != last_seq + 1 {
                    return Err(fail(format!(
                        "it follows entry {last_seq} — the entries between are missing"
                    )));
                }
                if prev != last_hash {
                    return Err(fail(format!(
                        "its prev {prev} does not match the entry before it ({last_hash})"
                    )));
                }
            }
        }
        if event == "audit.chain_closed" {
            self.closed_at = Some(seq);
        }
        let time = text("time").unwrap_or_default().to_string();
        self.last = Some((seq, line_hash(line), event, time));
        self.entries += 1;
        Ok(())
    }

    /// The chain, once every entry was taken; `closed_hash` is the hash its record holds as its
    /// closing entry's, if it was closed.
    ///
    /// # Errors
    /// Names the chain when it holds no entry, when entries are missing from the end of a closed
    /// chain or its last entry is not the recorded one, and when an entry closes a chain whose
    /// record is not closed.
    pub fn finish(self, closed_hash: Option<&str>) -> Result<Walked, String> {
        let Some((last_seq, last_hash, last_event, last_time)) = self.last else {
            // Pruned whole: a closed chain keeps its record, and an `audit.pruned` names its
            // closing entry as the last it removed.
            if let Some(recorded) = closed_hash {
                if let Some((seq, _)) = self.pruned.iter().find(|(_, hash)| hash == recorded) {
                    return Ok(Walked {
                        entries: 0,
                        last_seq: *seq,
                        last_event: String::new(),
                        last_time: String::new(),
                        closed: true,
                        predecessor: None,
                    });
                }
                return Err(format!(
                    "chain {}: it holds no entry, and no audit.pruned names its closing hash \
                     {recorded} as the last it removed from it",
                    self.chain
                ));
            }
            return Err(format!("chain {}: it holds no entry", self.chain));
        };
        match (closed_hash, self.closed_at) {
            (Some(recorded), _) if recorded != last_hash || last_event != "audit.chain_closed" => {
                return Err(format!(
                    "chain {}, entry {last_seq}: the chain was closed on {recorded}, and its last \
                     entry is not that one — entries are missing from its end",
                    self.chain
                ));
            }
            (None, Some(closing)) => {
                return Err(format!(
                    "chain {}, entry {closing}: it closes the chain, whose record is not closed",
                    self.chain
                ));
            }
            _ => {}
        }
        Ok(Walked {
            entries: self.entries,
            last_seq,
            last_event,
            last_time,
            closed: closed_hash.is_some(),
            predecessor: self.predecessor,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::audit::{render, Entry};

    /// `audit-verify` holds the file store's repair (a torn line, then `audit.chain_broken` chained
    /// on its hash and naming the entry before it as `last_whole`), and refuses a torn line nothing
    /// records as broken, in the middle or at the end, and a repair whose `last_whole` is not the
    /// entry before the torn line.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn a_torn_line_holds_only_when_the_next_entry_records_it_as_broken() {
        let first = format!("{{\"seq\":1,\"prev\":\"{GENESIS}\",\"event\":\"a\"}}");
        let fragment = "{\"seq\":2,\"pr".to_string();
        let broken = |event: &str, prev: &str, last_whole: &str| {
            format!(
                "{{\"seq\":2,\"last_whole\":\"{last_whole}\",\"prev\":\"{prev}\",\
                 \"event\":\"{event}\"}}"
            )
        };
        let repaired = broken(
            "audit.chain_broken",
            &line_hash(&fragment),
            &line_hash(&first),
        );
        let after = format!(
            "{{\"seq\":3,\"prev\":\"{}\",\"event\":\"a\"}}",
            line_hash(&repaired)
        );
        assert_eq!(
            check(&[first.clone(), fragment.clone(), repaired.clone(), after]),
            Ok(Held {
                entries: 3,
                unlinked: Vec::new()
            })
        );
        let err = check(&[first.clone(), fragment.clone()]).expect_err("torn at the end");
        assert!(err.starts_with("1:") && err.contains("torn"), "{err}");
        let other = broken(
            "admission.admitted",
            &line_hash(&fragment),
            &line_hash(&first),
        );
        let err = check(&[first.clone(), fragment.clone(), other]).expect_err("not broken");
        assert!(err.starts_with("1:"), "{err}");
        let elsewhere = broken("audit.chain_broken", &line_hash(&first), &line_hash(&first));
        let err = check(&[first.clone(), fragment.clone(), elsewhere]).expect_err("other prev");
        assert!(err.starts_with("1:"), "{err}");
        // A crash during the repair: a run of torn lines closed by one linked repair holds; one
        // closed by a repair without a link, or by nothing, does not.
        let torn_repair = "{\"seq\":2,\"last_wh".to_string();
        let closing = broken(
            "audit.chain_broken",
            &line_hash(&torn_repair),
            &line_hash(&first),
        );
        assert_eq!(
            check(&[
                first.clone(),
                fragment.clone(),
                torn_repair.clone(),
                closing
            ])
            .map(|held| held.entries),
            Ok(2)
        );
        let unlinked = format!(
            "{{\"seq\":2,\"prev\":\"{}\",\"event\":\"audit.chain_broken\"}}",
            line_hash(&torn_repair)
        );
        let err = check(&[
            first.clone(),
            fragment.clone(),
            torn_repair.clone(),
            unlinked,
        ])
        .expect_err("a run without a link");
        assert!(
            err.starts_with("1:") && err.contains("2 torn lines"),
            "{err}"
        );
        let err = check(&[first.clone(), fragment.clone(), torn_repair.clone()])
            .expect_err("a run at the end");
        assert!(err.starts_with("1:") && err.contains("torn"), "{err}");
        let elsewhere = broken(
            "audit.chain_broken",
            &line_hash(&torn_repair),
            &line_hash(&fragment),
        );
        let err = check(&[first.clone(), fragment.clone(), torn_repair, elsewhere])
            .expect_err("linked into the run");
        assert!(err.starts_with("3:") && err.contains("last_whole"), "{err}");

        // A chain of its own from 64 zeros in place of the entries before the torn line: the
        // repair still chains on the torn line, but its link names an entry that is gone.
        let forged = format!("{{\"seq\":1,\"prev\":\"{GENESIS}\",\"event\":\"forged\"}}");
        let err = check(&[forged, fragment.clone(), repaired.clone()]).expect_err("forged");
        assert!(err.starts_with("2:") && err.contains("last_whole"), "{err}");
        // Nothing held before the torn line, as after a rotation: the link has nothing to name.
        assert_eq!(check(&[fragment, repaired]).map(|held| held.entries), Ok(1));
    }

    /// A repair that names no `last_whole` holds and is named by its place, as a repair without a
    /// link.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn a_repair_without_a_link_holds_and_is_named() {
        let first = format!("{{\"seq\":1,\"prev\":\"{GENESIS}\",\"event\":\"a\"}}");
        let fragment = "{\"seq\":2,\"pr".to_string();
        let repaired = format!(
            "{{\"seq\":2,\"prev\":\"{}\",\"event\":\"audit.chain_broken\"}}",
            line_hash(&fragment)
        );
        let held = check(&[first, fragment, repaired]).expect("held");
        assert_eq!(held.entries, 2);
        assert_eq!(held.unlinked, vec!["2".to_string()]);
        let lines = held.unlinked_lines();
        assert!(
            lines.len() == 1 && lines[0].starts_with("2: a repair without a link"),
            "{lines:?}"
        );
    }

    fn check(lines: &[String]) -> Result<Held, String> {
        verify(
            lines
                .iter()
                .enumerate()
                .map(|(i, l)| (i.to_string(), l.as_str())),
        )
    }

    /// A chain of a lease as its writer and a closing instance write it: `audit.chain_opened`,
    /// `entries` decisions and, with `closed`, `audit.chain_closed`.
    fn lease_chain(entries: u64, closed: bool) -> Vec<String> {
        let mut prev = GENESIS.to_string();
        let mut lines = Vec::new();
        let mut push = |entry: Entry| {
            let line = render(
                lines.len() as u64 + 1,
                0,
                &entry.with("chain", "c-1"),
                &prev,
            );
            prev = line_hash(&line);
            lines.push(line);
        };
        push(Entry::new("audit.chain_opened", "recorded"));
        for n in 0..entries {
            push(Entry::new("admission.admitted", "admitted").with("n", n));
        }
        if closed {
            push(Entry::new("audit.chain_closed", "recorded").with("reason", "shutdown"));
        }
        lines
    }

    fn walked(lines: &[String], closed_hash: Option<&str>) -> Result<Walked, String> {
        let mut walk = ChainWalk::new("c-1");
        for line in lines {
            let seq = serde_json::from_str::<Value>(line).expect("json")["seq"]
                .as_u64()
                .expect("seq");
            walk.step(seq, line)?;
        }
        walk.finish(closed_hash)
    }

    /// A pruned chain holds when its first retained entry follows the entry an `audit.pruned` names
    /// as the last it removed, and a closed chain pruned whole when one names its closing hash;
    /// a first retained entry no `audit.pruned` links, and a closed empty chain whose closing hash
    /// none names, fail naming the chain.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn a_pruned_chain_holds_only_where_an_audit_pruned_links_it() {
        let chain = lease_chain(4, true);
        let closing = line_hash(chain.last().expect("closing"));
        let walk = |links: Vec<(u64, String)>, from: usize| {
            let mut walk = ChainWalk::new("c-1").pruned_after(links);
            for line in &chain[from..] {
                let seq = serde_json::from_str::<Value>(line).expect("json")["seq"]
                    .as_u64()
                    .expect("seq");
                walk.step(seq, line)?;
            }
            walk.finish(Some(&closing))
        };
        let removed = |seq: u64| {
            (
                seq,
                line_hash(&chain[usize::try_from(seq).expect("seq") - 1]),
            )
        };

        let held = walk(vec![removed(3)], 3).expect("linked by audit.pruned");
        assert!(held.closed);
        assert_eq!(held.entries, 3);
        let err = walk(vec![removed(2)], 3).expect_err("linked to another entry");
        assert!(err.contains("chain c-1, entry 4"), "{err}");
        assert!(err.contains("audit.pruned"), "{err}");
        let err = walk(Vec::new(), 3).expect_err("linked by nothing");
        assert!(err.contains("chain c-1, entry 4"), "{err}");

        let all = u64::try_from(chain.len()).expect("len");
        let empty = walk(vec![removed(all)], chain.len()).expect("pruned whole");
        assert!(empty.closed);
        assert_eq!(empty.entries, 0);
        let err = walk(vec![removed(all - 1)], chain.len())
            .expect_err("a closing hash no audit.pruned names");
        assert!(err.contains("chain c-1"), "{err}");
        assert!(err.contains(&closing), "{err}");
    }

    /// A chain of a lease holds when it begins with its `audit.chain_opened` and every entry
    /// follows the one before; an altered entry, one removed from the end of a closed chain, an
    /// entry after its `audit.chain_closed`, and a closing the record does not hold each fail,
    /// naming the chain and the entry; an open chain is reported open with its last entry.
    /// Verifies: SEC-audit-records-chained, Q-9
    #[test]
    fn a_chain_of_a_lease_fails_where_it_was_cut_or_changed() {
        let open = lease_chain(3, false);
        let walked_open = walked(&open, None).expect("an open chain holds");
        assert!(!walked_open.closed);
        assert_eq!((walked_open.entries, walked_open.last_seq), (4, 4));
        assert_eq!(walked_open.last_event, "admission.admitted");

        let closed = lease_chain(3, true);
        let hash = line_hash(closed.last().expect("closing"));
        assert!(walked(&closed, Some(&hash)).expect("holds").closed);

        let mut altered = closed.clone();
        altered[2] = altered[2].replace("\"n\":1", "\"n\":7");
        let err = walked(&altered, Some(&hash)).expect_err("altered");
        assert!(err.starts_with("chain c-1, entry 4:"), "{err}");

        let cut = &closed[..closed.len() - 1];
        let err = walked(cut, Some(&hash)).expect_err("cut at the end");
        assert!(
            err.contains("chain c-1, entry 4:") && err.contains("missing"),
            "{err}"
        );

        let mut after = closed.clone();
        after.push(render(
            6,
            0,
            &Entry::new("admission.admitted", "admitted").with("chain", "c-1"),
            &hash,
        ));
        let err = walked(&after, Some(&hash)).expect_err("after the close");
        assert!(
            err.contains("entry 6:") && err.contains("chain_closed"),
            "{err}"
        );

        let err = walked(&closed, None).expect_err("a closing the record does not hold");
        assert!(err.contains("entry 5:"), "{err}");

        let err = walked(&open[1..], None).expect_err("its beginning removed");
        assert!(
            err.contains("entry 2:") && err.contains("chain_opened"),
            "{err}"
        );

        let mut other = open.clone();
        other[1] = other[1].replace("c-1", "c-2");
        assert!(walked(&other, None)
            .expect_err("another chain's")
            .contains("entry 2:"));
    }
}
