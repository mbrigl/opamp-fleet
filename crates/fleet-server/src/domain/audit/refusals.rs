//! The refusals the record counts rather than writes (SEC-audit-records-chained §4, §5): ten a
//! second per event and peer, the rest as one aggregate, and the share of the writer's channel
//! they may take (SRV-groups-ranked-stores-behind-ports §16).

use std::collections::HashMap;

use super::{Entry, Field};

/// The entries waiting for the writer at most, the places held for entries counted among them
/// (SEC-audit-records-chained §5).
pub const CHANNEL_CAPACITY: usize = 10_000;

/// The refusals of one event from one peer written per second before the rest are counted.
pub const REFUSALS_PER_SECOND: u32 = 10;

/// The entries of the channel refusals may take at once; the rest is kept for every other
/// decision.
pub const REFUSAL_SHARE: usize = CHANNEL_CAPACITY / 2;

/// Which refusals are aggregated together: the event and the peer, an IPv6 peer by its /64.
pub type RefusalKey = (String, Option<String>);

/// The refusals counted per event and peer, shared by [`Audit::record`](super::Audit::record) of
/// the writer, which counts them before they are queued, and the writer's task, which writes the
/// aggregates.
#[derive(Default)]
pub struct Refusals {
    /// Each event and peer heard from, at most [`REFUSAL_KEYS`] of them.
    window: HashMap<RefusalKey, Slot>,
}

/// The refusals of one event and peer the writer has not yet accounted for.
#[derive(Clone, Copy)]
struct Slot {
    /// The second `count` belongs to.
    second: u64,
    count: u32,
    /// Refusals past the allowance of earlier seconds, not yet written as an aggregate.
    carried: u32,
}

/// The events and peers counted at once at most. Only the writer's tick lets go of them, so while
/// it is stalled a refusal of yet another event or peer finds no room and goes unrecorded.
pub const REFUSAL_KEYS: usize = CHANNEL_CAPACITY;

/// What becomes of one refusal.
#[derive(Debug, PartialEq, Eq)]
pub enum Counted {
    /// Among the first [`REFUSALS_PER_SECOND`] of its second: written as it is.
    Queue,
    /// Past them: counted for the aggregate.
    Aggregated,
    /// No room to count it.
    NoRoom,
}

impl Refusals {
    /// Counts one refusal.
    pub fn admit(&mut self, key: RefusalKey, second: u64) -> Counted {
        if !self.window.contains_key(&key) && self.window.len() >= REFUSAL_KEYS {
            return Counted::NoRoom;
        }
        let slot = self.window.entry(key).or_insert(Slot {
            second,
            count: 0,
            carried: 0,
        });
        if slot.second != second {
            slot.carried = slot
                .carried
                .saturating_add(slot.count.saturating_sub(REFUSALS_PER_SECOND));
            slot.second = second;
            slot.count = 0;
        }
        slot.count = slot.count.saturating_add(1);
        if slot.count <= REFUSALS_PER_SECOND {
            Counted::Queue
        } else {
            Counted::Aggregated
        }
    }

    /// How many events and peers are counted now.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.window.len()
    }

    /// Sets the count of `key` to `count` in its second `second`, as refusals counted past every
    /// check before the shutdown's close are.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn set(&mut self, key: RefusalKey, second: u64, count: u32) {
        self.window.insert(
            key,
            Slot {
                second,
                count,
                carried: 0,
            },
        );
    }

    /// Takes the unwritten counts of every second before `second`, letting go of the events and
    /// peers that have nothing left in the current one.
    pub fn take_passed(&mut self, second: u64) -> Vec<(RefusalKey, u32)> {
        let mut passed = Vec::new();
        self.window.retain(|key, slot| {
            let current = slot.second >= second;
            let unwritten = if current {
                slot.carried
            } else {
                slot.carried
                    .saturating_add(slot.count.saturating_sub(REFUSALS_PER_SECOND))
            };
            if unwritten > 0 {
                passed.push((key.clone(), unwritten));
            }
            slot.carried = 0;
            current
        });
        passed
    }
}

#[must_use]
pub fn refusal_key(entry: &Entry) -> RefusalKey {
    (
        entry.event.clone(),
        // Counted as the throttle counts it: an IPv6 peer by its /64, so new addresses from one
        // block do not each get ten lines a second.
        match entry.fields.get("peer") {
            Some(Field::Text(peer)) => Some(peer.parse::<std::net::IpAddr>().map_or_else(
                |_| peer.clone(),
                |ip| hivevm_transport::rate::peer_key(ip).to_string(),
            )),
            _ => None,
        },
    )
}

/// The entry that tells `count` refusals of `event` from `peer` past their second's allowance.
#[must_use]
pub fn aggregate_entry((event, peer): &RefusalKey, count: u32) -> Entry {
    Entry::new(&format!("{event}.aggregated"), "refused")
        .with("peer", peer.clone())
        .with("count", count)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Verifies: SEC-audit-records-chained
    #[test]
    fn ten_a_second_are_written_and_the_rest_counted_for_the_aggregate() {
        let mut refusals = Refusals::default();
        let key = (
            "admission.refused".to_string(),
            Some("192.0.2.1".to_string()),
        );
        for _ in 0..REFUSALS_PER_SECOND {
            assert_eq!(refusals.admit(key.clone(), 5), Counted::Queue);
        }
        assert_eq!(refusals.admit(key.clone(), 5), Counted::Aggregated);
        assert_eq!(refusals.admit(key.clone(), 5), Counted::Aggregated);
        assert!(
            refusals.take_passed(5).is_empty(),
            "the second has not passed"
        );
        assert_eq!(refusals.take_passed(6), vec![(key.clone(), 2)]);
        assert!(
            refusals.take_passed(7).is_empty(),
            "each aggregate is taken once"
        );
    }

    /// Verifies: SEC-audit-records-chained
    #[test]
    fn an_ipv6_peer_is_counted_by_its_64() {
        let one = Entry::new("admission.refused", "refused").with("peer", "2001:db8::1");
        let other = Entry::new("admission.refused", "refused").with("peer", "2001:db8::ffff");
        assert_eq!(refusal_key(&one), refusal_key(&other));
    }

    /// Verifies: SEC-audit-records-chained
    #[test]
    fn a_new_peer_finds_no_room_past_the_bound() {
        let mut refusals = Refusals::default();
        for n in 0..REFUSAL_KEYS {
            refusals.admit(("e".to_string(), Some(n.to_string())), 1);
        }
        assert_eq!(
            refusals.admit(("e".to_string(), Some("new".into())), 1),
            Counted::NoRoom
        );
        assert_eq!(
            refusals.admit(("e".to_string(), Some("0".into())), 1),
            Counted::Queue
        );
    }
}
