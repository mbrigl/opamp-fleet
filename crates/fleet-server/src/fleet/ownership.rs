//! What one instance holds of the Agents it carries on a shared store (SRV-peer-is-host-or-certificate §8): the
//! take and the release of an Agent, the presence it writes, the re-keys whose
//! answer was lost, the restarts kept for retry, the take-up of what other instances announced, and
//! the per-Agent locks. Its entry points are methods of `AppState`.
//!
//! It also holds three helpers of the contexts ranked above it
//! (SRV-groups-ranked-stores-behind-ports):
//! - `take_labels`, which takes labels into a held record, called by `rollout` and by `ownership`'s
//!   own take-up;
//! - `end_session`, which notes the end of a forgotten Agent's session, called by `session` and
//!   by `ownership`'s own take-up;
//! - `persist_if_dirty`, which writes a record when its durable content changed, called by
//!   `approval` and `session`.
//!
//! What it keeps of each Agent (`Kept` and its parts) and the count of locks are parts of the
//! state and stand in the module root, which names no context.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::atomic::Ordering;
use std::sync::Mutex;
use std::time::Duration;

use hivevm_opamp::proto::{ServerToAgent, TlsCertificate};
use hivevm_opamp::uid::InstanceUid;
use tracing::{debug, info, warn};

use crate::domain::agent_store::{PersistedAgent, Presence};
use crate::domain::commands::{CommandState, LastCommand};
use crate::trust::revocation::CertId;

use super::placement::Elsewhere;
use super::{
    placement, AgentRecord, AppState, Backoff, ConnId, Kept, PendingRekey, PresenceWritten,
    Processed, AGENT_LOCKS,
};

/// What became of an Agent found gone from the store: dropped as forgotten, or kept, as its row
/// moved through a re-key of this instance's own whose answer was lost, or as that is not known.
#[derive(Debug)]
pub(super) enum Gone {
    Forgotten,
    Moved,
    Unknown(String),
}

/// What a take written before the fleet lock answered
/// ([`take_row`](AppState::take_row)).
pub(super) enum Took {
    /// None was made: no shared store, no lease, or no record.
    Nothing,
    /// Taken under `holder`, with the count of takes the store answered.
    Taken { holder: String, take: u64 },
    /// Made under `holder`, its answer lost.
    Lost { holder: String },
}

/// Which connection carries an Agent a WebSocket report arrives for, as the duplicate detection
/// sees it
/// (SRV-peer-is-host-or-certificate §8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Carried {
    /// None, or the connection the report arrived on.
    Not,
    /// An older connection of the peer the report's connection presented: the report's connection
    /// takes the Agent.
    ByOlder,
    /// A newer connection of that peer: the report is taken up, and does not take the Agent.
    ByNewer,
    /// A newer connection of that peer that carried no report of it for a heartbeat interval: the
    /// report's connection takes the Agent back.
    ByStale,
    /// A connection of another peer, or one where either has no peer: a duplicate.
    ByAnotherPeer,
}

impl Carried {
    /// Who carries `record` for a report on `conn` at `now_ms`, a carrier that has carried no
    /// report of it for `interval` being stale. The peer of `conn` is `host`, the host its checked
    /// certificate names, or else `certificate`, that certificate where it names none; a
    /// connection whose certificate was not checked has neither.
    /// Connection ids grow, so the higher one is the newer connection. The host and the
    /// certificate `record` names are the ones the connection that carries it presented.
    pub(super) fn of(
        record: &AgentRecord,
        conn: ConnId,
        host: Option<&str>,
        certificate: Option<&CertId>,
        now_ms: u64,
        interval: Duration,
    ) -> Self {
        match record.owner {
            Some(owner) if record.connected && owner != conn => {
                let interval_ms = u64::try_from(interval.as_millis()).unwrap_or(u64::MAX);
                let same_peer = match (host, certificate) {
                    (Some(host), _) => record.host.as_deref() == Some(host),
                    (None, Some(certificate)) => record.certificate.as_ref() == Some(certificate),
                    (None, None) => false,
                };
                if !same_peer {
                    Carried::ByAnotherPeer
                } else if owner < conn {
                    Carried::ByOlder
                } else if now_ms.saturating_sub(record.carried_ms) >= interval_ms {
                    Carried::ByStale
                } else {
                    Carried::ByNewer
                }
            }
            _ => Carried::Not,
        }
    }
}

/// An Agent in [`AppState::taking`] while a report makes its take, until the report ends.
pub(super) struct Taking<'a> {
    taking: &'a Mutex<HashSet<InstanceUid>>,
    uid: InstanceUid,
}

impl<'a> Taking<'a> {
    pub(super) fn of(taking: &'a Mutex<HashSet<InstanceUid>>, uid: InstanceUid) -> Self {
        taking.lock().expect("taking lock").insert(uid);
        Taking { taking, uid }
    }
}

impl Drop for Taking<'_> {
    fn drop(&mut self) {
        self.taking.lock().expect("taking lock").remove(&self.uid);
    }
}

/// A report's end decided under the fleet lock.
pub(super) enum Settled {
    /// The reply, and what the record held, to persist before it goes out.
    Done(Box<(Processed, PersistedAgent)>),
    /// A queued restart goes out instead once its clear is written; the certificate issued goes
    /// with the reply where it does not.
    Restart(Option<TlsCertificate>),
}

/// What became of a re-key of this instance whose answer was lost and whose read back failed, read
/// back again at the Agent's next report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum UnsureRekey {
    /// None is pending for the identity, or the one that was did not move the record.
    None,
    /// It moved the record to this identity.
    Moved(InstanceUid),
    /// It is still not known.
    Unknown,
}

impl PresenceWritten {
    /// Whether a take of `uid` was answered with a count this instance holds.
    pub(super) fn counted(&self, uid: &InstanceUid) -> bool {
        self.takes.contains_key(uid)
    }

    /// The count of takes each Agent is flushed under: the one last answered, or where that was
    /// lost, the one before it.
    pub(super) fn flushed_takes(&self) -> HashMap<InstanceUid, u64> {
        let mut takes = self.before_lost.clone();
        takes.extend(self.takes.iter().map(|(uid, take)| (*uid, *take)));
        takes
    }

    /// Starts over under `holder`, where it names another: every presence is written again, and
    /// the counts of takes are kept, since only the database raises them, under any holder.
    pub(super) fn under(&mut self, holder: &str) {
        if self.holder.as_deref() != Some(holder) {
            self.holder = Some(holder.to_string());
            self.agents.clear();
            self.unsure.clear();
        }
    }

    /// The generation of what is kept of `uid`.
    pub(super) fn generation(&self, uid: &InstanceUid) -> u64 {
        self.generations.get(uid).copied().unwrap_or(0)
    }

    /// Moves the generation of `uid`: what is kept of it changed.
    pub(super) fn changed(&mut self, uid: InstanceUid) {
        self.generation += 1;
        self.generations.insert(uid, self.generation);
    }

    /// Keeps `take` as the count of takes of `uid` a take answered, whatever was kept: the take
    /// holds the Agent's own lock, which every take of this instance holds too, so its answer is the
    /// latest, also where the record was forgotten and created again with a count that starts over;
    /// and the generation moves, so a batch in flight drops its answer.
    pub(super) fn taken(&mut self, uid: InstanceUid, presence: Presence, take: u64) {
        self.agents.insert(uid, presence);
        self.takes.insert(uid, take);
        self.unsure.remove(&uid);
        self.changed(uid);
    }

    /// Notes that the take of `uid` may have been written, though its answer was lost: no count is
    /// known for it any more, so a batch names this instance over a row no live instance holds
    /// whatever its count, and its disconnect waits for a count read back. The count answered
    /// before is kept for the shutdown flush.
    pub(super) fn lost(&mut self, uid: InstanceUid) {
        if let Some(take) = self.takes.remove(&uid) {
            self.before_lost.insert(uid, take);
        }
        self.unsure.insert(uid);
        self.changed(uid);
    }

    /// Forgets what was written of `uid`, which left what this instance holds.
    pub(super) fn remove(&mut self, uid: &InstanceUid) {
        self.agents.remove(uid);
        self.takes.remove(uid);
        self.unsure.remove(uid);
        self.before_lost.remove(uid);
        self.changed(*uid);
    }

    /// Moves what was written of `old` to `new`, as a re-key moves the stored row whole.
    pub(super) fn rekey(&mut self, old: &InstanceUid, new: InstanceUid) {
        if let Some(presence) = self.agents.remove(old) {
            self.agents.insert(new, presence);
        }
        if let Some(take) = self.takes.remove(old) {
            self.takes.insert(new, take);
        }
        if let Some(take) = self.before_lost.remove(old) {
            self.before_lost.insert(new, take);
        }
        if self.unsure.remove(old) {
            self.unsure.insert(new);
        }
        self.changed(*old);
        self.changed(new);
    }

    /// Takes up what a re-key of this instance's own whose answer was lost left in the row it
    /// moved to: the old row copied whole, which named this instance as connected, as nothing
    /// wrote the old row since the re-key took it. What a batch wrote of the old identity
    /// meanwhile found no row, so it is not what the new row holds. The entry makes the next
    /// batch write the new row: a disconnected Agent differs from it, so its disconnect is
    /// written there.
    pub(super) fn moved_connected(&mut self, new: InstanceUid) {
        self.agents.insert(
            new,
            Presence {
                connected: true,
                last_seen_ms: 0,
            },
        );
        self.changed(new);
    }

    /// Keeps only what concerns an Agent of `fleet`.
    pub(super) fn retain(&mut self, fleet: &HashMap<InstanceUid, AgentRecord>) {
        self.agents.retain(|uid, _| fleet.contains_key(uid));
        self.takes.retain(|uid, _| fleet.contains_key(uid));
        self.unsure.retain(|uid| fleet.contains_key(uid));
        self.before_lost.retain(|uid, _| fleet.contains_key(uid));
        self.generations.retain(|uid, _| fleet.contains_key(uid));
    }

    /// Whether anything written of `uid` is kept. The generation is not: it outlives the Agent
    /// until the next batch, so a batch in flight drops its answer for it.
    #[cfg(any(test, feature = "testing"))]
    fn keeps(&self, uid: &InstanceUid) -> bool {
        let PresenceWritten {
            holder: _,
            agents,
            takes,
            unsure,
            before_lost,
            generations: _,
            generation: _,
        } = self;
        agents.contains_key(uid)
            || takes.contains_key(uid)
            || unsure.contains(uid)
            || before_lost.contains_key(uid)
    }
}

impl Kept {
    /// Drops everything kept of `uid`, which left what this instance holds. That includes each
    /// pending re-key from `uid` and each pending re-key to `uid`.
    pub(super) fn forget(&self, uid: &InstanceUid) {
        let Kept {
            written,
            presence_written,
            unsure_rekeys,
            unput_restarts,
        } = self;
        written.lock().expect("written lock").remove(uid);
        presence_written.lock().expect("presence lock").remove(uid);
        unsure_rekeys
            .lock()
            .expect("rekeys lock")
            .retain(|old, pending| old != uid && pending.new != *uid);
        unput_restarts.lock().expect("restarts lock").remove(uid);
    }

    /// Moves what is kept of `old` to `new`, as a re-key moves the stored row whole: what was
    /// written of its presence and a restart kept for retry move, so the retry queues the restart
    /// on the new identity (SRV-peer-is-host-or-certificate §8). The digest does not: the record is written whole
    /// under `new` at the report's end. A pending re-key of `old` is the caller's, which knows
    /// whether this re-key is the one it names: the report that made it drops it, and the read
    /// back that found it moved marks it so.
    pub(super) fn rekey(&self, old: &InstanceUid, new: InstanceUid) {
        let Kept {
            written,
            presence_written,
            unsure_rekeys: _,
            unput_restarts,
        } = self;
        written.lock().expect("written lock").remove(old);
        presence_written
            .lock()
            .expect("presence lock")
            .rekey(old, new);
        let mut kept = unput_restarts.lock().expect("restarts lock");
        if let Some(backoff) = kept.remove(old) {
            kept.insert(new, backoff);
        }
    }

    /// Whether anything is kept of `uid`.
    #[cfg(any(test, feature = "testing"))]
    pub(super) fn keeps(&self, uid: &InstanceUid) -> bool {
        !self.keeping(uid).is_empty()
    }

    /// The names of the parts that keep something of `uid`, so a test can show its setup reached
    /// each part before it checks that none is left.
    #[cfg(any(test, feature = "testing"))]
    pub(super) fn keeping(&self, uid: &InstanceUid) -> Vec<&'static str> {
        let Kept {
            written,
            presence_written,
            unsure_rekeys,
            unput_restarts,
        } = self;
        [
            (
                "written",
                written.lock().expect("written lock").contains_key(uid),
            ),
            (
                "presence_written",
                presence_written.lock().expect("presence lock").keeps(uid),
            ),
            (
                "unsure_rekeys",
                unsure_rekeys
                    .lock()
                    .expect("rekeys lock")
                    .iter()
                    .any(|(old, pending)| old == uid || pending.new == *uid),
            ),
            (
                "unput_restarts",
                unput_restarts
                    .lock()
                    .expect("restarts lock")
                    .contains_key(uid),
            ),
        ]
        .into_iter()
        .filter_map(|(part, keeps)| keeps.then_some(part))
        .collect()
    }
}

impl AppState {
    /// Writes where the last command of `uid` stands, as [`AgentStore::update_command`] does: not
    /// over a command another Server queued meanwhile. A write that fails is logged; the command
    /// stands in memory as it is.
    ///
    /// [`AgentStore::update_command`]: crate::domain::agent_store::AgentStore::update_command
    pub(super) fn write_command(&self, uid: &InstanceUid, command: Option<&LastCommand>) -> bool {
        let Some(command) = command else {
            return false;
        };
        match self.agent_store.update_command(uid, command) {
            Ok(wrote) => wrote,
            Err(e) => {
                warn!(agent = %uid, command = %command.id, error = %e, "cannot write where the command stands");
                false
            }
        }
    }

    /// Takes up what another instance wrote to the records of Agents this one holds
    /// (SRV-peer-is-host-or-certificate §8 and §9):
    /// the record of each Agent of `uids` this instance holds is read again from
    /// the store. Its assignment, its labels and
    /// its queued restart are taken into what is held, its group is placed again for its labels,
    /// and one the store no longer holds, forgotten through another instance, is dropped. The
    /// WebSocket loops are woken, so a connected Agent is offered what it was released, or sent the
    /// restart requested, at once. The records are read before the fleet lock is taken, in one
    /// read of all of them, so no report waits for the read and a take-up of many Agents costs one
    /// round trip, not one per Agent; one that differs from what is held is read again under the
    /// lock and taken up from that read, since an act of this instance made after the first read,
    /// which it never hears announced, wrote the store and what is held together under that lock.
    /// That second read is one read of every record that differs, so the lock is held for one
    /// round trip however many differ.
    ///
    /// # Errors
    /// Returns an error when the store cannot be read; what is held is then kept.
    ///
    /// On a shared store an Agent of `uids` this instance does not hold may be the Client Agent of
    /// a Host whose Agents it holds, carried by another instance: those groups are placed again,
    /// so what they inherit follows its labels, or its forgetting.
    pub fn take_up_agents(&self, uids: &HashSet<InstanceUid>) -> Result<(), String> {
        if self.agent_store.is_shared() {
            self.place_again_for(uids);
        }
        let held: Vec<InstanceUid> = {
            let fleet = self.fleet.lock().expect("fleet lock");
            uids.iter()
                .filter(|uid| fleet.contains_key(uid))
                .copied()
                .collect()
        };
        if held.is_empty() {
            return Ok(());
        }
        let stored = self.agent_store.get_many(&held)?;
        let mut fleet = self.fleet.lock().expect("fleet lock");
        let differing: Vec<InstanceUid> = held
            .into_iter()
            .filter(|uid| {
                fleet.get(uid).is_some_and(|record| {
                    stored.get(uid).is_none_or(|persisted| {
                        record.assignment != persisted.assignment
                            || record.restart_pending != persisted.restart_pending
                            || another_command(
                                record.last_command.as_ref(),
                                persisted.last_command.as_ref(),
                            )
                            || record.labels != persisted.labels
                    })
                })
            })
            .collect();
        if differing.is_empty() {
            return Ok(());
        }
        let mut again = self.agent_store.get_many(&differing)?;
        let mut moved = 0usize;
        let mut unknown = None;
        for uid in differing {
            let Some(record) = fleet.get_mut(&uid) else {
                continue;
            };
            let Some(persisted) = again.remove(&uid) else {
                // A re-key's read back that fails is tried again with this read.
                if let Gone::Unknown(e) = self.drop_forgotten(&mut fleet, &uid) {
                    unknown = Some(e);
                }
                moved += 1;
                continue;
            };
            let mut changed = false;
            if record.assignment != persisted.assignment {
                record.assignment = persisted.assignment;
                changed = true;
            }
            if record.restart_pending != persisted.restart_pending {
                record.restart_pending = persisted.restart_pending;
                changed = true;
            }
            if another_command(
                record.last_command.as_ref(),
                persisted.last_command.as_ref(),
            ) {
                record.last_command = persisted.last_command;
                changed = true;
            }
            if changed {
                self.kept.written.lock().expect("written lock").remove(&uid);
            }
            if record.labels != persisted.labels {
                self.take_labels(&mut fleet, &uid, persisted.labels);
                changed = true;
            }
            moved += usize::from(changed);
        }
        drop(fleet);
        if moved > 0 {
            self.push.send_modify(|rev| *rev += 1);
            debug!(
                agents = moved,
                "took up what another instance wrote to the agents' records"
            );
        }
        match unknown {
            Some(e) => Err(format!(
                "cannot read back a re-key whose answer was lost: {e}"
            )),
            None => Ok(()),
        }
    }

    /// Takes `labels` into the record of `uid` this Server holds, if it holds one, and places its
    /// group again. What the store holds of it is no longer what was last written whole.
    ///
    /// Here, not in `rollout`, which sets labels, because the take-up of what another instance
    /// wrote takes them too, and `ownership` ranks below `rollout`
    /// (SRV-groups-ranked-stores-behind-ports).
    pub(super) fn take_labels(
        &self,
        fleet: &mut HashMap<InstanceUid, AgentRecord>,
        uid: &InstanceUid,
        labels: BTreeMap<String, String>,
    ) {
        let Some(record) = fleet.get_mut(uid) else {
            return;
        };
        record.labels = labels;
        self.kept.written.lock().expect("written lock").remove(uid);
        if let Some(group) = record.placement.group.clone() {
            self.place_group_now(fleet, &group);
        }
    }

    /// Catches up after a missed notification, which counts as every notification
    /// (SRV-peer-is-host-or-certificate §10):
    /// what other instances changed of the Agents this instance holds is taken up from
    /// one read of their records and one of their holders, whatever kinds of state it keeps of
    /// them. From these two reads:
    ///
    /// - each record's assignment, queued restart and labels are taken into what is held, and an
    ///   Agent whose record the store no longer holds, forgotten through another instance, is
    ///   dropped, or kept where a re-key of this instance's own whose answer was lost moved it
    ///   ([`drop_forgotten`](Self::drop_forgotten));
    /// - a put-back of a restart kept for retry is dropped where its record shows a restart queued;
    /// - an Agent carried here whose row names another holder is carried no more
    ///   ([`release_taken`](Self::release_taken));
    /// - on a shared store every group is placed again (clause 8): the Client Agents of a Host's
    ///   group that the host register binds to it are among the records read, and those behind a
    ///   Gateway are read through the Agents that arrived over its Host, once per Gateway, before
    ///   the fleet lock is taken. A group that came to be meanwhile is read and placed once the
    ///   locks are let go.
    ///
    /// The holders are read under the own locks of the Agents held or being taken, which every
    /// take of this instance holds. The records are read under those locks and the fleet lock: a
    /// delivery clears a restart in the store under the Agent's own lock before it takes the clear
    /// into memory, and an act of this instance, which it never hears announced, writes the store
    /// and what is held together under the fleet lock. The fleet lock thus waits for one round
    /// trip, however many Agents this instance holds. The WebSocket loops are woken where anything
    /// moved, so a connected Agent is offered what it was released, or sent the restart requested.
    ///
    /// # Errors
    /// Returns an error when the store cannot be read, and then keeps what is held. Returns one
    /// too when a re-key whose answer was lost cannot be read back, once everything else is taken
    /// up; that Agent is then kept under its old identity.
    pub fn catch_up(&self) -> Result<(), String> {
        let shared = self.agent_store.is_shared();
        let holder = if shared {
            self.lease.get().and_then(|lease| lease.borrow().clone())
        } else {
            None
        };
        let mut concerned: HashSet<InstanceUid> = self
            .fleet
            .lock()
            .expect("fleet lock")
            .keys()
            .copied()
            .collect();
        if holder.is_some() {
            concerned.extend(self.taking.lock().expect("taking lock").iter().copied());
        }
        let agents = self.agent_locks_of(&concerned);
        let holders = match &holder {
            Some(_) => {
                let carried: Vec<InstanceUid> = {
                    let fleet = self.fleet.lock().expect("fleet lock");
                    concerned
                        .iter()
                        .filter(|uid| fleet.get(uid).is_some_and(|record| record.connected))
                        .copied()
                        .collect()
                };
                if carried.is_empty() {
                    HashMap::new()
                } else {
                    self.agent_store.holders(&carried)?
                }
            }
            None => HashMap::new(),
        };
        // The Client Agents behind each Gateway, read before the fleet lock, as a report's
        // placement reads them, and sifted of what is held as each group is placed.
        let behind = if shared {
            self.read_behind_gateways()
        } else {
            HashMap::new()
        };

        let mut fleet = self.fleet.lock().expect("fleet lock");
        // Only the Agents whose own locks are held: one that arrived since was read at its report.
        let held: Vec<InstanceUid> = concerned
            .into_iter()
            .filter(|uid| fleet.contains_key(uid))
            .collect();
        let bound = if shared {
            self.bound_to_hosts()
        } else {
            HashMap::new()
        };
        let mut wanted: HashSet<InstanceUid> = held.iter().copied().collect();
        wanted.extend(
            self.kept
                .unput_restarts
                .lock()
                .expect("restarts lock")
                .keys()
                .copied(),
        );
        wanted.extend(bound.values().flatten().copied());
        let mut stored = if wanted.is_empty() {
            HashMap::new()
        } else {
            self.agent_store
                .get_many(&wanted.into_iter().collect::<Vec<_>>())?
        };

        // What every group's Client Agents held elsewhere are, sifted of what is held as each group
        // is placed. A Gateway's group not read before the lock is placed once it is let go.
        let mut elsewhere = placement::elsewhere_from(behind, &bound, &stored);

        let mut moved = 0usize;
        self.kept
            .unput_restarts
            .lock()
            .expect("restarts lock")
            .retain(|uid, _| !stored.get(uid).is_some_and(|record| record.restart_pending));
        let mut unknown = None;
        for uid in held {
            let Some(persisted) = stored.remove(&uid) else {
                let unsure = self.read_unsure_rekey(&uid);
                if let Gone::Unknown(e) =
                    self.drop_forgotten_read(&mut fleet, &uid, unsure, &mut elsewhere)
                {
                    unknown = Some(e);
                }
                moved += 1;
                continue;
            };
            let Some(record) = fleet.get_mut(&uid) else {
                continue;
            };
            let mut changed = false;
            if record.assignment != persisted.assignment {
                record.assignment = persisted.assignment;
                changed = true;
            }
            if record.restart_pending != persisted.restart_pending {
                record.restart_pending = persisted.restart_pending;
                changed = true;
            }
            if record.last_command != persisted.last_command {
                record.last_command = persisted.last_command;
                changed = true;
            }
            if record.labels != persisted.labels {
                record.labels = persisted.labels;
                changed = true;
            }
            if changed {
                self.kept.written.lock().expect("written lock").remove(&uid);
                moved += 1;
            }
        }
        if let Some(holder) = &holder {
            let taken = holders
                .into_iter()
                .filter(|(_, stored)| stored.as_deref() != Some(holder.as_str()))
                .map(|(uid, _)| uid);
            self.stop_carrying(&mut fleet, holder, taken);
        }
        if shared {
            self.place_every_group(&mut fleet, &mut elsewhere);
        }
        drop(fleet);
        drop(agents);
        // A group the reads did not cover, one that came to be meanwhile, is read and placed again.
        self.place_again(elsewhere);
        if moved > 0 {
            self.push.send_modify(|rev| *rev += 1);
            debug!(
                agents = moved,
                "caught up with what other instances wrote to the agents' records"
            );
        }
        match unknown {
            Some(e) => Err(format!(
                "cannot read back a re-key whose answer was lost: {e}"
            )),
            None => Ok(()),
        }
    }

    /// Whether this instance holds anything of `uid`: its record, a place in a group, or anything
    /// [`Kept`] of it. What waits for a connection's loop to end its session is not counted, nor
    /// the presence's generation, each of which outlives the Agent on purpose.
    #[cfg(any(test, feature = "testing"))]
    pub(super) fn holds_anything_of(&self, uid: &InstanceUid) -> bool {
        let fleet = self.fleet.lock().expect("fleet lock");
        fleet.contains_key(uid) || self.groups.hold(uid) || self.kept.keeps(uid)
    }

    /// Re-keys the stored record of `old` to `new`. Where the store answers an error, the move may
    /// have committed all the same, so it is read back before the Agent is answered: moved, it
    /// stands. A read back that fails leaves the pair for the Agent's next report to read back
    /// (SRV-peer-is-host-or-certificate §10).
    pub(super) fn rekey_reading_back(
        &self,
        old: &InstanceUid,
        new: &InstanceUid,
        record: &PersistedAgent,
    ) -> Result<(), (String, bool)> {
        let Err(e) = self.agent_store.rekey(old, new, record) else {
            return Ok(());
        };
        match self.agent_store.moved(old, new) {
            Ok(true) => {
                info!(%old, %new, error = %e, "the re-key committed though its answer was lost");
                Ok(())
            }
            Ok(false) => Err((e, false)),
            Err(read) => {
                self.kept.unsure_rekeys.lock().expect("rekeys lock").insert(
                    *old,
                    PendingRekey {
                        new: *new,
                        moved: false,
                    },
                );
                Err((
                    format!(
                        "{e}; it could not be read back either, so the Agent's next report reads \
                         it back: {read}"
                    ),
                    true,
                ))
            }
        }
    }

    /// Reads back the re-key of `old` whose answer was lost and whose read back failed, if one
    /// is pending: once the store answers, it is pending no more. One a notification's read found
    /// moved is answered moved without a read. The read runs before the fleet lock is taken, under
    /// the Agent's own lock, as the re-key does, and may wait for the share lock up to the
    /// database's `lock_timeout` within the call's bound.
    pub(super) fn read_back_unsure_rekey(&self, old: &InstanceUid) -> UnsureRekey {
        let pending = self
            .kept
            .unsure_rekeys
            .lock()
            .expect("rekeys lock")
            .get(old)
            .copied();
        let Some(PendingRekey { new, moved }) = pending else {
            return UnsureRekey::None;
        };
        if moved {
            self.kept
                .unsure_rekeys
                .lock()
                .expect("rekeys lock")
                .remove(old);
            return UnsureRekey::Moved(new);
        }
        match self.agent_store.moved(old, &new) {
            Ok(moved) => {
                self.kept
                    .unsure_rekeys
                    .lock()
                    .expect("rekeys lock")
                    .remove(old);
                if moved {
                    info!(%old, %new, "a re-key whose answer was lost committed; assigning its identity");
                    UnsureRekey::Moved(new)
                } else {
                    UnsureRekey::None
                }
            }
            Err(e) => {
                warn!(agent = %old, error = %e, "cannot read back a re-key whose answer was lost");
                UnsureRekey::Unknown
            }
        }
    }

    /// Reads back, wherever `old` is found gone from the store, the re-key of it whose answer was
    /// lost and whose read back failed, if one is pending: the identity it moved to, and whether
    /// the store holds it moved. Made without the fleet lock where a report finds the row gone;
    /// [`apply_unsure_rekey`](Self::apply_unsure_rekey) takes it up.
    pub(super) fn read_unsure_rekey(
        &self,
        old: &InstanceUid,
    ) -> Option<(InstanceUid, Result<bool, String>)> {
        let pending = self
            .kept
            .unsure_rekeys
            .lock()
            .expect("rekeys lock")
            .get(old)
            .copied();
        let PendingRekey { new, .. } = pending?;
        Some((new, self.agent_store.moved(old, &new)))
    }

    /// Takes up what [`read_unsure_rekey`](Self::read_unsure_rekey) read of `old`. Moved, what is
    /// held moves to the new identity, the Agent's session stays, and the new identity is assigned
    /// at the next report under `old`; a session that ended meanwhile has its disconnect written to
    /// the new row by the next presence batch, since what is held moves disconnected. Not known,
    /// `old` is kept.
    pub(super) fn apply_unsure_rekey(
        &self,
        fleet: &mut HashMap<InstanceUid, AgentRecord>,
        old: &InstanceUid,
        read: Option<(InstanceUid, Result<bool, String>)>,
        elsewhere: &mut Elsewhere,
    ) -> Gone {
        let Some((new, moved)) = read else {
            return Gone::Forgotten;
        };
        match moved {
            Ok(true) => {
                self.rekey_held(fleet, old, new, elsewhere);
                self.kept
                    .presence_written
                    .lock()
                    .expect("presence lock")
                    .moved_connected(new);
                self.kept
                    .unsure_rekeys
                    .lock()
                    .expect("rekeys lock")
                    .insert(*old, PendingRekey { new, moved: true });
                info!(%old, %new, "a re-key whose answer was lost committed; its identity is assigned at the next report");
                Gone::Moved
            }
            Ok(false) => {
                self.kept
                    .unsure_rekeys
                    .lock()
                    .expect("rekeys lock")
                    .remove(old);
                Gone::Forgotten
            }
            Err(e) => {
                warn!(agent = %old, error = %e, "cannot read back a re-key whose answer was lost; keeping the agent");
                Gone::Unknown(e)
            }
        }
    }

    /// Moves what this instance holds of `old` to `new`, as a re-key moves the stored row: the
    /// labels go with it (SRV-fleet-record-agents-hosts §21), the old identity leaves its group, and what was
    /// written of its presence moves with the row. A put-back of its restart kept for retry moves
    /// too, so the retry queues the restart on the row's new identity
    /// (SRV-peer-is-host-or-certificate §8).
    pub(super) fn rekey_held(
        &self,
        fleet: &mut HashMap<InstanceUid, AgentRecord>,
        old: &InstanceUid,
        new: InstanceUid,
        elsewhere: &mut Elsewhere,
    ) {
        if let Some(mut record) = fleet.remove(old) {
            let group = record.placement.group.take();
            fleet.insert(new, record);
            self.unplace(fleet, old, group, elsewhere);
            self.kept.rekey(old, new);
        }
    }

    /// A message its connection did not take. A restart command among them is queued again, so
    /// the Agent's next exchange is sent it: on a WebSocket a restart is delivered at least once
    /// wherever the send is seen to fail. That holds on a lease that lapsed meanwhile too, since
    /// setting it again only restores what the Operator asked for. A put-back the store does not
    /// take is kept and tried again by [`retry_restarts`](Self::retry_restarts)
    /// (SRV-peer-is-host-or-certificate §8).
    pub fn unsent(&self, message: &ServerToAgent) {
        let restart = hivevm_opamp::proto::CommandType::Restart as i32;
        if message.command.as_ref().map(|c| c.r#type) != Some(restart) {
            return;
        }
        let Some(uid) = InstanceUid::from_wire(&message.instance_uid) else {
            return;
        };
        self.put_back(&uid, false);
    }

    /// Tries again each put-back of a restart that is due, and answers how many are still kept.
    /// One that fails again waits twice as many calls, up to [`Backoff::MAX_WAIT`]; one that holds
    /// is dropped, and so is one whose Agent's row is gone, forgotten or re-keyed through another
    /// instance, with a warning naming the Agent. One whose row moved through a re-key of this
    /// instance's own not read back yet waits for the read back. The composition root calls this every second, so
    /// the intervals grow to a minute; a process that ends first loses the restarts still kept
    /// (SRV-peer-is-host-or-certificate §8).
    pub fn retry_restarts(&self) -> usize {
        for uid in self.due_restarts() {
            self.put_back(&uid, true);
        }
        self.kept
            .unput_restarts
            .lock()
            .expect("restarts lock")
            .len()
    }

    /// Counts each kept put-back down one call, and answers those whose try is due.
    pub(super) fn due_restarts(&self) -> Vec<InstanceUid> {
        let mut kept = self.kept.unput_restarts.lock().expect("restarts lock");
        kept.iter_mut()
            .filter_map(|(uid, backoff)| backoff.tick().then_some(*uid))
            .collect()
    }

    /// Sets the restart of `uid` queued again in the store and in the record this instance holds,
    /// and tells the sessions, under the Agent's own lock, which requests, deliveries and forgets
    /// take too. A `retry` is made only while its put-back is still kept, so one a request, a delivery
    /// or a forget dropped since it was found due is not tried; any put-back drops what is kept
    /// once the store answers.
    /// One the store does not take is kept, or waits longer, for
    /// [`retry_restarts`](Self::retry_restarts). An Agent forgotten meanwhile has nothing to
    /// restart; one whose record the store does not hold, forgotten or re-keyed through another
    /// instance, is logged and dropped, and one whose record a re-key of this instance's own whose
    /// answer was lost may have moved stays kept, for the read back to move it
    /// (SRV-peer-is-host-or-certificate §8).
    pub(super) fn put_back(&self, uid: &InstanceUid, retry: bool) {
        let _agent = self.agent_lock(uid);
        let mut fleet = self.fleet.lock().expect("fleet lock");
        if retry
            && !self
                .kept
                .unput_restarts
                .lock()
                .expect("restarts lock")
                .contains_key(uid)
        {
            return;
        }
        let answered = self.agent_store.set_restart_pending(uid, true);
        // A re-key of this instance's own whose answer was lost may have moved the row: until its
        // read back moves what is held, and this put-back with it, the put-back stays kept.
        let unsure = matches!(answered, Ok(None))
            && self
                .kept
                .unsure_rekeys
                .lock()
                .expect("rekeys lock")
                .get(uid)
                .is_some_and(|pending| !pending.moved);
        let mut kept = self.kept.unput_restarts.lock().expect("restarts lock");
        match answered {
            Ok(None) if unsure => {
                let backoff = kept.entry(*uid).or_insert_with(Backoff::first);
                if retry {
                    backoff.failed();
                }
                info!(agent = %uid, "a re-key of the agent is not read back yet; its restart is tried again after it");
            }
            Ok(held) => {
                kept.remove(uid);
                drop(kept);
                if held.is_none() {
                    // Forgotten, or re-keyed through another instance meanwhile: not seen apart.
                    warn!(agent = %uid, "the restart is no longer tried, the Agent's row is gone");
                    return;
                }
                // A command that was not sent stands queued again.
                let unsent = fleet.get_mut(uid).and_then(|record| {
                    record.restart_pending = true;
                    self.kept.written.lock().expect("written lock").remove(uid);
                    let command = record
                        .last_command
                        .as_mut()
                        .filter(|command| command.state == CommandState::Sent)?;
                    command.state = CommandState::Queued;
                    command.at_ms = self.clock.now_ms();
                    Some(command.clone())
                });
                drop(fleet);
                self.write_command(uid, unsent.as_ref());
                self.push.send_modify(|rev| *rev += 1);
                info!(agent = %uid, "the restart command was not sent; it stays queued");
            }
            Err(e) => {
                let backoff = kept.entry(*uid).or_insert_with(Backoff::first);
                if retry {
                    backoff.failed();
                }
                warn!(agent = %uid, error = %e, "cannot queue an unsent restart again yet");
            }
        }
    }

    /// Takes up what another instance announced of the restarts of `uids`: a request there is this
    /// restart now, so a put-back still kept is dropped
    /// (SRV-peer-is-host-or-certificate §8).
    ///
    /// A request of an Agent held here is read under the Agent's own lock and held: a delivery
    /// clears a restart in the store under that lock before it takes the clear into memory, and a
    /// request committed between the two is otherwise taken out of memory with it. The records are
    /// read in one read, so the locks are held for one round trip.
    ///
    /// # Errors
    /// Returns an error when a record cannot be read; what is kept stays kept.
    pub fn take_up_restarts(&self, uids: &HashSet<InstanceUid>) -> Result<(), String> {
        let held: HashSet<InstanceUid> = {
            let fleet = self.fleet.lock().expect("fleet lock");
            uids.iter()
                .filter(|uid| fleet.contains_key(uid))
                .copied()
                .collect()
        };
        if !held.is_empty() {
            let _agents = self.agent_locks_of(&held);
            let queued: Vec<(InstanceUid, PersistedAgent)> = self
                .agent_store
                .get_many(&held.into_iter().collect::<Vec<_>>())?
                .into_iter()
                .filter(|(_, stored)| stored.restart_pending)
                .collect();
            let mut fleet = self.fleet.lock().expect("fleet lock");
            let mut moved = false;
            for (uid, stored) in queued {
                if let Some(record) = fleet.get_mut(&uid) {
                    // The request's command, with the identifier the restart is sent with.
                    record.last_command = stored.last_command;
                    if !record.restart_pending {
                        record.restart_pending = true;
                        self.kept.written.lock().expect("written lock").remove(&uid);
                        moved = true;
                    }
                }
            }
            drop(fleet);
            if moved {
                self.push.send_modify(|rev| *rev += 1);
            }
        }
        self.drop_kept_restarts(uids);
        Ok(())
    }

    /// Drops the put-backs kept for retry of the Agents of `uids`, whose restart another instance
    /// requested: that request is the restart now, whether or not its record still queues it
    /// (SRV-peer-is-host-or-certificate §8).
    pub fn drop_kept_restarts(&self, uids: &HashSet<InstanceUid>) {
        let _fleet = self.fleet.lock().expect("fleet lock");
        self.kept
            .unput_restarts
            .lock()
            .expect("restarts lock")
            .retain(|uid, _| !uids.contains(uid));
    }

    /// Drops the put-back of `uid`'s restart kept for retry, if one is: what a request, a delivery
    /// and a forget of the Agent do
    /// (SRV-peer-is-host-or-certificate §8).
    pub(super) fn drop_kept_restart(&self, uid: &InstanceUid) {
        self.kept
            .unput_restarts
            .lock()
            .expect("restarts lock")
            .remove(uid);
    }

    /// Answers a report of an Agent whose record another instance forgot while this one wrote it:
    /// the Agent is dropped here too and its session ended, and the reply offers nothing
    /// (SRV-fleet-record-agents-hosts §10).
    ///
    /// Made after the report's write found no row, so what it reads is read before the fleet lock
    /// is taken: the re-key read back, and the Client Agents of the group the Agent leaves.
    pub(super) fn forgotten_elsewhere(
        &self,
        uid: &InstanceUid,
        reported: &InstanceUid,
    ) -> Processed {
        let (held, group) = {
            let fleet = self.fleet.lock().expect("fleet lock");
            let record = fleet.get(uid);
            (
                record.is_some(),
                record.and_then(|record| record.placement.group.clone()),
            )
        };
        let unsure = if held {
            self.read_unsure_rekey(uid)
        } else {
            None
        };
        let mut elsewhere = self.elsewhere_of(group.as_slice());
        let gone = {
            let mut fleet = self.fleet.lock().expect("fleet lock");
            self.drop_forgotten_read(&mut fleet, uid, unsure, &mut elsewhere)
        };
        self.place_again(elsewhere);
        // Kept where its row moved through a re-key of this instance's own: the connection goes
        // on carrying it under the identity it reported.
        let kept = !matches!(gone, Gone::Forgotten);
        self.push.send_modify(|rev| *rev += 1);
        Processed {
            reply: ServerToAgent {
                instance_uid: reported.as_bytes().to_vec(),
                capabilities: self.capabilities(),
                ..Default::default()
            },
            uid: kept.then_some(*uid),
            disconnected: false,
        }
    }

    /// Drops an Agent another instance forgot from what this one holds, and ends its session. One
    /// whose row moved through a re-key of this instance's own whose answer was lost is read back
    /// first ([`read_unsure_rekey`](Self::read_unsure_rekey)), and kept where it moved or
    /// where that is not known. A dropped Agent takes everything kept of it along
    /// ([`Kept::forget`]), each pending re-key from it or to it included.
    pub(super) fn drop_forgotten(
        &self,
        fleet: &mut HashMap<InstanceUid, AgentRecord>,
        uid: &InstanceUid,
    ) -> Gone {
        if !fleet.contains_key(uid) {
            return Gone::Forgotten;
        }
        let read = self.read_unsure_rekey(uid);
        self.drop_forgotten_read(fleet, uid, read, &mut Elsewhere::Now)
    }

    /// [`drop_forgotten`](Self::drop_forgotten) from the re-key read back `unsure` read already.
    pub(super) fn drop_forgotten_read(
        &self,
        fleet: &mut HashMap<InstanceUid, AgentRecord>,
        uid: &InstanceUid,
        unsure: Option<(InstanceUid, Result<bool, String>)>,
        elsewhere: &mut Elsewhere,
    ) -> Gone {
        if !fleet.contains_key(uid) {
            return Gone::Forgotten;
        }
        match self.apply_unsure_rekey(fleet, uid, unsure, elsewhere) {
            Gone::Forgotten => {}
            kept => return kept,
        }
        let Some(record) = fleet.remove(uid) else {
            return Gone::Forgotten;
        };
        self.end_session(uid, &record);
        self.kept.forget(uid);
        self.unplace(fleet, uid, record.placement.group.clone(), elsewhere);
        info!(agent = %uid, "dropped an agent forgotten through another instance");
        Gone::Forgotten
    }

    /// Persists one record when — and only when — its durable content changed since it was last
    /// written (SRV-fleet-record-agents-hosts). `last_seen_ms` and `sequence_num` are outside the comparison and ride
    /// along on whatever write happens, so the common heartbeat reaches no storage backend at
    /// all; [`flush_agents`](Self::flush_agents) is what makes them current on a graceful stop.
    /// A write that fails is logged, never fatal: a fleet that keeps running on a full disk beats
    /// one that refuses reports. Answers whether the record is still stored: on a shared store
    /// one forgotten through another instance is not, and is not written again.
    ///
    /// Here, not in `session`, whose round it ends, because `approval` persists a report whose
    /// certificate it refused and ranks below `session`, and `ownership` ranks below both
    /// (SRV-groups-ranked-stores-behind-ports).
    pub(super) fn persist_if_dirty(&self, uid: &InstanceUid, persisted: &PersistedAgent) -> bool {
        match self.persist(uid, persisted) {
            Ok(stored) => stored,
            Err(e) => {
                warn!(agent = %uid, error = %e, "cannot persist the agent record");
                true
            }
        }
    }

    /// Writes one record when its durable content changed since it was last written, and says
    /// whether the write failed — for an operator's act that must not be answered unwritten — or
    /// found no record to write, as of an Agent forgotten through another instance. The record was
    /// created or read before (SRV-fleet-record-agents-hosts §14), so only what a report decides is written of
    /// it, and nothing creates it again.
    ///
    /// `persisted` is what the record held when the report let the fleet lock go, and it is written
    /// after: no other report waits for the write. Two writes of one record do not race, so an
    /// older state never lands after a newer one, since the Agent's own lock, which every report of
    /// it holds from its start to its answer, is held across the write; and a report is answered
    /// only once its record is written (SRV-fleet-record-agents-hosts §4). What a store's write may
    /// take is bounded: a call of `fleet-server-ha` to PostgreSQL fails after its `CALL_TIMEOUT`
    /// (SRV-state-stores-contract-pair §24).
    ///
    /// On a shared store, an Agent this instance was answered no count of takes for, its take not
    /// written or its answer lost, has its record written at every report and no digest kept: a
    /// shutdown flush of another instance with a higher sequence number, as of an Agent that started
    /// again, may have written over it, and the next report writes it again. Once a count is
    /// answered, a report that changes nothing durable writes nothing again
    /// (SRV-peer-is-host-or-certificate §8).
    fn persist(&self, uid: &InstanceUid, persisted: &PersistedAgent) -> Result<bool, String> {
        let digest = persisted.durable_digest();
        let counted = !self.agent_store.is_shared()
            || self
                .kept
                .presence_written
                .lock()
                .expect("presence lock")
                .counted(uid);
        if counted && self.kept.written.lock().expect("written lock").get(uid) == Some(&digest) {
            return Ok(true);
        }
        if !self.agent_store.write_report(uid, persisted)? {
            return Ok(false);
        }
        if !counted {
            self.kept.written.lock().expect("written lock").remove(uid);
            return Ok(true);
        }
        self.kept
            .written
            .lock()
            .expect("written lock")
            .insert(*uid, digest);
        Ok(true)
    }

    /// Notes that `record`, just forgotten as `uid`, was carried by a live WebSocket, whose loop
    /// then ends its session.
    ///
    /// Here, not in `session`, which forgets, because dropping an Agent forgotten through another
    /// instance ends its session too, and `ownership` ranks below `session`
    /// (SRV-groups-ranked-stores-behind-ports).
    pub(super) fn end_session(&self, uid: &InstanceUid, record: &AgentRecord) {
        if let (true, Some(conn)) = (record.connected, record.owner) {
            self.forgotten
                .lock()
                .expect("forgotten lock")
                .entry(conn)
                .or_default()
                .push(*uid);
        }
    }

    /// Writes the presence of the Agents this instance carries that moved since the last batch, in
    /// one batch naming `holder`, the instance id of the lease it serves under
    /// (SRV-fleet-record-agents-hosts §4): a heartbeat reaches the store at
    /// most once per batch and Agent. An Agent it holds and never carried under `holder`, one
    /// restored at startup among them, is written only once it is connected here, so the first
    /// batch writes the Agents carried and not the fleet; under a new holder the connected ones
    /// are written again. An Agent whose take's answer was lost and that disconnected since has its
    /// holder and count of takes read first, and its disconnect is written under that count where
    /// the row names `holder` and the Agent was not taken here again since it was looked at
    /// (SRV-peer-is-host-or-certificate §8).
    /// Read under the fleet lock and written after it is released, so no report waits
    /// for the batch; its answers are kept only of the Agents nothing was kept of anew meanwhile. A
    /// batch that fails is written again with the next one. Answers how many it wrote.
    ///
    /// # Errors
    /// Returns an error when the batch cannot be written.
    pub fn write_presence(&self, holder: &str) -> Result<usize, String> {
        type Entry = (InstanceUid, Presence, Option<u64>);
        let (mut batch, mut generations, unsure): (Vec<Entry>, HashMap<InstanceUid, u64>, Vec<_>) = {
            let fleet = self.fleet.lock().expect("fleet lock");
            let mut written = self.kept.presence_written.lock().expect("presence lock");
            written.under(holder);
            written.retain(&fleet);
            let mut batch = Vec::new();
            let mut unsure = Vec::new();
            for (uid, record) in fleet.iter() {
                let presence = record.presence();
                if !presence.connected && written.unsure.contains(uid) {
                    unsure.push((*uid, written.generation(uid)));
                    continue;
                }
                let moved = match written.agents.get(uid) {
                    Some(written) => *written != presence,
                    None => presence.connected,
                };
                if moved {
                    batch.push((*uid, presence, written.takes.get(uid).copied()));
                }
            }
            let generations = batch
                .iter()
                .map(|(uid, ..)| (*uid, written.generation(uid)))
                .collect();
            (batch, generations, unsure)
        };
        let mut read = HashSet::new();
        if !unsure.is_empty() {
            let uids: Vec<InstanceUid> = unsure.iter().map(|(uid, _)| *uid).collect();
            let stored = self.agent_store.takes(&uids)?;
            let fleet = self.fleet.lock().expect("fleet lock");
            let mut written = self.kept.presence_written.lock().expect("presence lock");
            for (uid, generation) in unsure {
                let Some(presence) = fleet.get(&uid).map(AgentRecord::presence) else {
                    continue;
                };
                if written.generation(&uid) != generation || presence.connected {
                    continue;
                }
                match stored.get(&uid) {
                    Some((Some(stored), take)) if stored == holder => {
                        batch.push((uid, presence, Some(*take)));
                        generations.insert(uid, generation);
                        read.insert(uid);
                    }
                    // The row names another holder or none, or is gone: nothing of it is ours.
                    _ => {
                        written.unsure.remove(&uid);
                        written.agents.insert(uid, presence);
                        written.changed(uid);
                    }
                }
            }
        }
        if batch.is_empty() {
            return Ok(0);
        }
        batch.sort_by_key(|(uid, ..)| uid.0);
        let takes = self.agent_store.write_presence(holder, &batch)?;
        let mut written = self.kept.presence_written.lock().expect("presence lock");
        // Under another holder since, the presence is written again anyway; the counts are kept,
        // since they outlive the holder they were answered under.
        let same_holder = written.holder.as_deref() == Some(holder);
        for (uid, presence, take) in &batch {
            if generations.get(uid) != Some(&written.generation(uid)) {
                continue;
            }
            if same_holder {
                written.agents.insert(*uid, *presence);
            }
            if let Some(answered) = takes.get(uid) {
                written.takes.insert(*uid, *answered);
                written.unsure.remove(uid);
            } else if read.contains(uid) {
                written.takes.insert(*uid, take.expect("a count read"));
                written.unsure.remove(uid);
            }
            written.changed(*uid);
        }
        Ok(batch.len())
    }

    /// On a shared store, takes `uid` at once as connected here, naming this instance as its
    /// holder, so that no other instance forgets it as not connected while the next batch is due
    /// (SRV-fleet-record-agents-hosts §11), and so that an instance that
    /// carried it before stops carrying it
    /// (SRV-peer-is-host-or-certificate §8):
    /// one write per connect, never per heartbeat. A take that makes the Agent's holder
    /// change more than ten times within a minute is logged as a likely duplicate. Without a lease
    /// nothing is written. One that fails is logged, and the next batch writes it, where no other
    /// instance took the Agent meanwhile.
    ///
    /// Written before the fleet lock is taken, under the Agent's own lock, which
    /// [`release_taken`](Self::release_taken) takes too; its answer is taken up with the record
    /// ([`took`](Self::took)).
    pub(super) fn take_row(&self, uid: &InstanceUid, last_seen_ms: u64) -> Took {
        if !self.agent_store.is_shared() {
            return Took::Nothing;
        }
        let Some(holder) = self.lease.get().and_then(|lease| lease.borrow().clone()) else {
            return Took::Nothing;
        };
        match self.agent_store.take(uid, &holder, last_seen_ms) {
            Ok(Some(taken)) => {
                if let Some(from) = &taken.from {
                    debug!(agent = %uid, from = %from, "took the agent from another instance");
                }
                if taken.likely_duplicate {
                    warn!(
                        agent = %uid,
                        "the agent's holder changed more than ten times within a minute; \
                         likely a duplicate instance_uid on two connections"
                    );
                }
                Took::Taken {
                    holder,
                    take: taken.take,
                }
            }
            // Forgotten through another instance: this exchange's write finds no record, and
            // drops it.
            Ok(None) => Took::Nothing,
            Err(e) => {
                warn!(agent = %uid, error = %e, "cannot write that the agent is connected here");
                Took::Lost { holder }
            }
        }
    }

    /// Takes up what [`take_row`](Self::take_row) answered, with the presence the record holds
    /// once the report is taken into it. A take whose answer was lost may have been written: its
    /// disconnect is written only under the count read back then, and its record flushed at the
    /// shutdown only under the count answered before, 0 where `created` this record.
    pub(super) fn took(&self, uid: &InstanceUid, took: Took, presence: Presence, created: bool) {
        let mut written = self.kept.presence_written.lock().expect("presence lock");
        match took {
            Took::Nothing => {}
            Took::Taken { holder, take } => {
                written.under(&holder);
                written.taken(*uid, presence, take);
            }
            Took::Lost { holder } => {
                written.under(&holder);
                written.lost(*uid);
                // The record this instance created counted no take then.
                if created {
                    written.before_lost.insert(*uid, 0);
                }
            }
        }
    }

    /// Stops carrying each Agent of `uids` this instance carries whose
    /// stored presence no longer names this instance as its holder: another instance took it
    /// (SRV-peer-is-host-or-certificate §8).
    /// It is held as on a closed connection, and its disconnect is not written, since
    /// the row is the other instance's. An Agent the row still names is kept, so of two instances
    /// that take one Agent at once only the one the row does not name stops carrying it. The
    /// holders are read under the own locks of the Agents this instance carries or is taking,
    /// which every take of this instance holds until its report holds the Agent in memory: a take
    /// made here before the read is seen, and one another instance's take overtook before this
    /// instance held the Agent is read once it is held. On a store that keeps no presence, or
    /// without a lease, nothing is read.
    ///
    /// # Errors
    /// Returns an error when the holders cannot be read; what is held is then kept.
    pub fn release_taken(&self, uids: &HashSet<InstanceUid>) -> Result<(), String> {
        if !self.agent_store.is_shared() {
            return Ok(());
        }
        let Some(holder) = self.lease.get().and_then(|lease| lease.borrow().clone()) else {
            return Ok(());
        };
        let named = |uid: &InstanceUid| uids.contains(uid);
        let carried = |fleet: &HashMap<InstanceUid, AgentRecord>| -> HashSet<InstanceUid> {
            fleet
                .iter()
                .filter(|(uid, record)| record.connected && named(uid))
                .map(|(uid, _)| *uid)
                .collect()
        };
        let mut concerned = carried(&self.fleet.lock().expect("fleet lock"));
        concerned.extend(
            self.taking
                .lock()
                .expect("taking lock")
                .iter()
                .filter(|uid| named(uid))
                .copied(),
        );
        if concerned.is_empty() {
            return Ok(());
        }
        let _agents = self.agent_locks_of(&concerned);
        let held: Vec<InstanceUid> = {
            let fleet = self.fleet.lock().expect("fleet lock");
            let carried = carried(&fleet);
            concerned
                .into_iter()
                .filter(|uid| carried.contains(uid))
                .collect()
        };
        if held.is_empty() {
            return Ok(());
        }
        let taken: Vec<InstanceUid> = self
            .agent_store
            .holders(&held)?
            .into_iter()
            .filter(|(_, stored)| stored.as_deref() != Some(holder.as_str()))
            .map(|(uid, _)| uid)
            .collect();
        if taken.is_empty() {
            return Ok(());
        }
        let mut fleet = self.fleet.lock().expect("fleet lock");
        self.stop_carrying(&mut fleet, &holder, taken);
        Ok(())
    }

    /// Stops carrying each Agent of `taken` still connected here, whose row names another holder
    /// than `holder`: it is held as on a closed connection, and its disconnect is not written.
    fn stop_carrying(
        &self,
        fleet: &mut HashMap<InstanceUid, AgentRecord>,
        holder: &str,
        taken: impl IntoIterator<Item = InstanceUid>,
    ) {
        let mut written = self.kept.presence_written.lock().expect("presence lock");
        for uid in taken {
            let Some(record) = fleet.get_mut(&uid).filter(|record| record.connected) else {
                continue;
            };
            record.connected = false;
            record.owner = None;
            if written.holder.as_deref() == Some(holder) {
                written.agents.insert(uid, record.presence());
            }
            written.unsure.remove(&uid);
            written.changed(uid);
            debug!(agent = %uid, "another instance took the agent; this one no longer carries it");
        }
    }

    /// The Agents forgotten while connection `conn` carried them, taken once: its loop ends their
    /// session (SRV-fleet-record-agents-hosts §10).
    pub fn take_forgotten(&self, conn: ConnId) -> Vec<InstanceUid> {
        self.forgotten
            .lock()
            .expect("forgotten lock")
            .remove(&conn)
            .unwrap_or_default()
    }

    /// The index of `uid`'s own lock among [`AGENT_LOCKS`].
    pub(super) fn agent_lock_index(uid: &InstanceUid) -> usize {
        use std::hash::{Hash as _, Hasher as _};
        let mut hasher = std::hash::DefaultHasher::new();
        uid.0.hash(&mut hasher);
        (hasher.finish() % AGENT_LOCKS as u64) as usize
    }

    /// Takes the lock at `index` among the Agents' own locks, counting a wait.
    pub(super) fn agent_lock_at(&self, index: usize) -> std::sync::MutexGuard<'_, ()> {
        let lock = &self.agent_locks[index];
        match lock.try_lock() {
            Ok(guard) => guard,
            Err(std::sync::TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => {
                self.agent_lock_waits.fetch_add(1, Ordering::SeqCst);
                lock.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
            }
        }
    }

    /// Takes `uid`'s own lock. Never taken while the fleet lock is held.
    pub(super) fn agent_lock(&self, uid: &InstanceUid) -> std::sync::MutexGuard<'_, ()> {
        self.agent_lock_at(Self::agent_lock_index(uid))
    }

    /// Takes the own locks of the Agents of `uids`, in the order of their index.
    pub(super) fn agent_locks_of(
        &self,
        uids: &HashSet<InstanceUid>,
    ) -> Vec<std::sync::MutexGuard<'_, ()>> {
        let indexes: BTreeSet<usize> = uids.iter().map(Self::agent_lock_index).collect();
        indexes
            .into_iter()
            .map(|index| self.agent_lock_at(index))
            .collect()
    }

    /// How often an Agent's own lock was found taken and waited for.
    pub fn agent_lock_waits(&self) -> u64 {
        self.agent_lock_waits.load(Ordering::SeqCst)
    }
}

/// Whether `stored` holds another command than `held`, one given through another instance. Where
/// the store holds the one held, this instance moved it last: it writes the store after it lets
/// the fleet lock go, so a take-up without the Agent's lock may read the store from before.
fn another_command(held: Option<&LastCommand>, stored: Option<&LastCommand>) -> bool {
    held.map(|command| &command.id) != stored.map(|command| &command.id)
}

impl Backoff {
    /// The longest wait between two tries: a minute, at one call a second.
    const MAX_WAIT: u32 = 60;

    /// After the first failure: tried again at the next call.
    fn first() -> Self {
        Backoff { left: 1, wait: 2 }
    }

    /// Counts one call down, and answers whether a try is due.
    fn tick(&mut self) -> bool {
        self.left = self.left.saturating_sub(1);
        self.left == 0
    }

    /// The try failed: the next waits twice as long, up to the bound.
    fn failed(&mut self) {
        self.left = self.wait;
        self.wait = (self.wait * 2).min(Self::MAX_WAIT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::agent_store::Transport;
    use crate::domain::agent_store::{AgentStore, Pin};
    use crate::fleet::fixtures::*;
    use crate::fleet::{ConnectionOffer, DEFAULT_HEARTBEAT};
    use crate::trust::revocation::{Presented, Revocations};
    use hivevm_opamp::proto::{AgentToServer, ServerToAgentFlags};
    use std::collections::BTreeMap;
    use std::sync::atomic::AtomicU64;
    use std::sync::{Arc, OnceLock};

    /// Verifies: SRV-peer-is-host-or-certificate
    #[test]
    fn a_restart_whose_send_failed_is_queued_again_on_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = AppState::new(dir.path().to_path_buf()).expect("state");
        let stored = crate::stores::fs::FsAgentStore::open(dir.path()).expect("open");
        a_restart_whose_send_failed_is_queued_again(&state, &stored);
    }

    /// Verifies: SRV-state-stores-contract-pair, SRV-fleet-record-agents-hosts
    #[test]
    fn a_restart_request_the_store_refuses_queues_nothing_on_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (state, failing, stored) = with_failing_restarts(dir.path());
        a_restart_request_the_store_refuses_queues_nothing(&state, &failing, &stored);
    }

    /// Verifies: SRV-peer-is-host-or-certificate, SRV-fleet-record-agents-hosts
    /// Verifies: SRV-status-ends-put-back-restart
    #[test]
    fn a_status_of_a_put_back_restart_clears_it_on_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (state, failing, stored) = with_failing_restarts(dir.path());
        a_status_of_a_put_back_restart_clears_it(&state, &failing, &stored);
    }

    /// A kept put-back is one restart with a request made meanwhile, and with a delivery of a
    /// restart another instance queued meanwhile: once that one is delivered, retrying queues no
    /// second.
    /// Verifies: SRV-peer-is-host-or-certificate
    #[test]
    fn a_kept_put_back_is_dropped_by_a_request_or_a_delivery_meanwhile() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (state, failing, stored) = with_failing_restarts(dir.path());
        let uid = InstanceUid([0x33; 16]);
        kept_put_back(&state, &failing, &uid);
        assert!(state.request_restart(&uid).is_ok(), "requested again");
        assert!(state.restart_command_for(&uid, 1).is_some(), "delivered");
        assert_eq!(state.retry_restarts(), 0, "nothing is kept");
        assert!(
            state.restart_command_for(&uid, 1).is_none(),
            "no second restart"
        );

        kept_put_back(&state, &failing, &uid);
        assert_eq!(
            stored.set_restart_pending(&uid, true),
            Ok(Some(false)),
            "requested through another instance"
        );
        state.catch_up().expect("taken up");
        assert!(state.restart_command_for(&uid, 1).is_some(), "delivered");
        assert_eq!(state.retry_restarts(), 0, "nothing is kept");
        assert!(
            state.restart_command_for(&uid, 1).is_none(),
            "no second restart"
        );

        // Requested here and delivered through another instance.
        kept_put_back(&state, &failing, &uid);
        assert!(state.request_restart(&uid).is_ok(), "requested again");
        assert_eq!(
            stored.set_restart_pending(&uid, false),
            Ok(Some(true)),
            "delivered through another instance"
        );
        assert_eq!(state.retry_restarts(), 0, "nothing is kept");
        assert!(
            !stored
                .get(&uid)
                .expect("get")
                .expect("stored")
                .restart_pending,
            "no second restart"
        );
    }

    /// A kept put-back goes with its Agent's forget, through this instance or one heard of from
    /// another: an Agent that comes back under the same identity is not restarted for it.
    /// Verifies: SRV-peer-is-host-or-certificate
    #[test]
    fn a_kept_put_back_goes_with_its_agents_forget() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (state, failing, stored) = with_failing_restarts(dir.path());
        let (here, elsewhere) = (InstanceUid([0x34; 16]), InstanceUid([0x35; 16]));
        kept_put_back(&state, &failing, &here);
        kept_put_back(&state, &failing, &elsewhere);
        state.mark_disconnected(&[here, elsewhere], 1);
        assert!(state.forget_agent(&here).is_ok(), "forgotten here");
        stored.remove(&elsewhere).expect("forgotten elsewhere");
        state.catch_up().expect("taken up");
        for (uid, conn) in [(here, 2), (elsewhere, 3)] {
            state.process(restartable(&uid, 1), Transport::WebSocket, Some(conn));
        }
        assert_eq!(state.retry_restarts(), 0, "nothing is kept");
        for uid in [here, elsewhere] {
            assert!(
                !stored
                    .get(&uid)
                    .expect("get")
                    .expect("stored")
                    .restart_pending,
                "the Agent that came back is not restarted"
            );
        }
    }

    /// A try found due is not made once a request and its delivery dropped the put-back before
    /// the try took the fleet lock, so the Agent is not restarted a second time.
    /// Verifies: SRV-peer-is-host-or-certificate
    #[test]
    fn a_try_found_due_is_not_made_once_a_request_and_its_delivery_dropped_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (state, failing, stored) = with_failing_restarts(dir.path());
        let uid = InstanceUid([0x36; 16]);
        kept_put_back(&state, &failing, &uid);
        let due = state.due_restarts();
        assert_eq!(due, [uid], "due at the next call");
        // Between finding it due and trying it: requested and delivered.
        assert!(state.request_restart(&uid).is_ok(), "requested again");
        assert!(state.restart_command_for(&uid, 1).is_some(), "delivered");
        for uid in &due {
            state.put_back(uid, true);
        }
        assert!(
            !stored
                .get(&uid)
                .expect("get")
                .expect("stored")
                .restart_pending,
            "no second restart"
        );
        assert_eq!(state.retry_restarts(), 0, "nothing is kept");
    }

    /// A request through another instance, taken up from its announcement, drops a put-back kept
    /// here, so its delivery there is the one restart; after a missed notification one whose
    /// record shows a restart queued is dropped, and one whose record shows none is kept.
    /// Verifies: SRV-peer-is-host-or-certificate
    #[test]
    fn a_request_announced_by_another_instance_drops_a_kept_put_back() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (state, failing, stored) = with_failing_restarts(dir.path());
        let (announced, queued, other) = (
            InstanceUid([0x37; 16]),
            InstanceUid([0x38; 16]),
            InstanceUid([0x39; 16]),
        );
        for uid in [&announced, &queued, &other] {
            kept_put_back(&state, &failing, uid);
        }
        assert_eq!(
            stored.set_restart_pending(&announced, true),
            Ok(Some(false))
        );
        state
            .take_up_restarts(&HashSet::from([announced]))
            .expect("taken up");
        assert_eq!(
            stored.set_restart_pending(&announced, false),
            Ok(Some(true)),
            "delivered there"
        );

        assert_eq!(stored.set_restart_pending(&queued, true), Ok(Some(false)));
        state.catch_up().expect("taken up");
        assert_eq!(
            stored.set_restart_pending(&queued, false),
            Ok(Some(true)),
            "delivered there"
        );

        let mut kept = usize::MAX;
        for _ in 0..4 {
            kept = state.retry_restarts();
        }
        assert_eq!(kept, 0, "every put-back held or was dropped");
        for uid in [announced, queued] {
            assert!(
                !stored
                    .get(&uid)
                    .expect("get")
                    .expect("stored")
                    .restart_pending,
                "no second restart"
            );
        }
        assert!(
            stored
                .get(&other)
                .expect("get")
                .expect("stored")
                .restart_pending,
            "the put-back nothing announced is queued again"
        );
    }

    /// A put-back the store does not take is kept and tried again, at intervals that double, until
    /// it holds; the Agent's next connection is then sent the restart. One whose Agent is
    /// forgotten meanwhile is dropped.
    /// Verifies: SRV-peer-is-host-or-certificate
    #[test]
    fn a_put_back_the_store_refuses_is_tried_again_until_it_holds() {
        let dir = tempfile::tempdir().expect("tempdir");
        let hooked = Hooked::new(Box::new(
            crate::stores::fs::FsAgentStore::open(dir.path()).expect("open"),
        ));
        let (failing, set) = (hooked.failing_restarts.clone(), hooked.restarts_set.clone());
        let state = AppState::with_stores(
            Box::new(hooked),
            Box::new(crate::stores::fs::FsConfigBackend::open(dir.path()).expect("configs")),
            Box::new(crate::clock::SystemClock),
        )
        .expect("state");
        let stored = crate::stores::fs::FsAgentStore::open(dir.path()).expect("open");
        let (uid, gone) = (InstanceUid([0x31; 16]), InstanceUid([0x32; 16]));
        let restartable = |uid: &InstanceUid, sequence_num| {
            let mut msg = report(uid, sequence_num);
            msg.capabilities |=
                hivevm_opamp::proto::AgentCapabilities::AcceptsRestartCommand as u64;
            msg
        };
        for uid in [&uid, &gone] {
            state.process(restartable(uid, 1), Transport::WebSocket, Some(1));
            assert!(state.request_restart(uid).is_ok(), "queued");
        }
        let command = state.restart_command_for(&uid, 1).expect("sent");
        let other = state.restart_command_for(&gone, 1).expect("sent");
        let tries = || set.load(Ordering::SeqCst);
        let base = tries();

        failing.store(true, Ordering::SeqCst);
        state.unsent(&command);
        state.unsent(&other);
        assert_eq!(tries(), base + 2, "each put back once");
        assert!(
            !stored
                .get(&uid)
                .expect("get")
                .expect("stored")
                .restart_pending
        );
        // Tried at the next call, then after two calls, then after four.
        let mut seen = Vec::new();
        for _ in 0..7 {
            state.retry_restarts();
            seen.push(tries() - base);
        }
        assert_eq!(seen, [4, 4, 6, 6, 6, 6, 8], "the intervals double");

        state.mark_disconnected(&[uid, gone], 1);
        assert!(state.forget_agent(&gone).is_ok(), "forgotten");
        failing.store(false, Ordering::SeqCst);
        let mut kept = usize::MAX;
        for _ in 0..8 {
            kept = state.retry_restarts();
            if kept == 0 {
                break;
            }
        }
        assert_eq!(kept, 0, "it held, and the forgotten Agent's was dropped");
        assert!(
            stored
                .get(&uid)
                .expect("get")
                .expect("stored")
                .restart_pending,
            "queued again"
        );
        let reply = state
            .process(restartable(&uid, 2), Transport::WebSocket, Some(2))
            .reply;
        assert_eq!(
            reply.command.map(|c| c.r#type),
            Some(hivevm_opamp::proto::CommandType::Restart as i32),
            "the next connection is sent it"
        );
    }

    /// What an instance keeps of an Agent moves whole with a re-key on the same instance: a
    /// restart kept for retry and what was written of its presence go to the new identity, and
    /// nothing of them stays with the old. The digest goes with neither, so the record is written
    /// whole under the new identity, and a pending re-key of the old one is left to the caller,
    /// which knows whether this re-key is the one it names.
    /// Verifies: SRV-peer-is-host-or-certificate, Q-2
    #[test]
    fn what_is_kept_of_an_agent_moves_whole_with_a_rekey() {
        let (old, new, pending) = (
            InstanceUid([0x51; 16]),
            InstanceUid([0x52; 16]),
            InstanceUid([0x53; 16]),
        );
        let kept = Kept::with_written(HashMap::from([(old, [7; 32])]));
        let presence = Presence {
            connected: true,
            last_seen_ms: 5,
        };
        kept.presence_written
            .lock()
            .expect("presence lock")
            .taken(old, presence, 3);
        kept.unput_restarts
            .lock()
            .expect("restarts lock")
            .insert(old, Backoff::first());
        kept.unsure_rekeys.lock().expect("rekeys lock").insert(
            old,
            PendingRekey {
                new: pending,
                moved: false,
            },
        );

        kept.rekey(&old, new);

        let restarts = kept.unput_restarts.lock().expect("restarts lock");
        assert!(restarts.contains_key(&new), "the kept restart moved");
        assert!(!restarts.contains_key(&old));
        drop(restarts);
        let written = kept.presence_written.lock().expect("presence lock");
        assert_eq!(
            written.agents.get(&new),
            Some(&presence),
            "the presence moved"
        );
        assert_eq!(
            written.takes.get(&new),
            Some(&3),
            "the count of takes moved"
        );
        assert!(!written.agents.contains_key(&old) && !written.takes.contains_key(&old));
        drop(written);
        let digests = kept.written.lock().expect("written lock");
        assert!(digests.is_empty(), "written whole under the new identity");
        drop(digests);
        assert_eq!(
            kept.unsure_rekeys
                .lock()
                .expect("rekeys lock")
                .get(&old)
                .map(|pending| pending.new),
            Some(pending),
            "the caller's to resolve"
        );
    }

    /// Verifies: SRV-peer-is-host-or-certificate
    #[test]
    fn a_rekey_on_the_same_instance_leaves_nothing_under_the_old_identity_on_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (state, failing, stored) = with_failing_restarts(dir.path());
        a_rekey_on_the_same_instance_leaves_nothing_under_the_old_identity(
            &state, &failing, &stored,
        );
    }

    /// Verifies: SRV-peer-is-host-or-certificate, Q-2
    #[test]
    fn a_forgotten_agent_leaves_nothing_behind_on_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let hooked = Hooked::new(Box::new(
            crate::stores::fs::FsAgentStore::open(dir.path()).expect("open"),
        ));
        let hooks = (
            hooked.failing_restarts.clone(),
            hooked.failing_rekeys.clone(),
            hooked.failing_moved.clone(),
        );
        let state = AppState::with_stores(
            Box::new(hooked),
            Box::new(crate::stores::fs::FsConfigBackend::open(dir.path()).expect("configs")),
            Box::new(crate::clock::SystemClock),
        )
        .expect("state");
        a_forgotten_agent_leaves_nothing_behind(&state, [&hooks.0, &hooks.1, &hooks.2], false);
    }

    /// Verifies: SRV-peer-is-host-or-certificate
    #[test]
    fn a_kept_put_back_follows_a_rekey_the_agent_asks_for_on_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (state, failing, stored) = with_failing_restarts(dir.path());
        a_kept_put_back_follows_a_rekey_the_agent_asks_for(&state, &failing, &stored);
    }

    /// A put-back whose Agent was re-keyed through another instance while this one retried finds
    /// its record gone: the restart is not tried again, and a warning names the Agent.
    /// Verifies: SRV-peer-is-host-or-certificate
    #[test]
    fn a_kept_put_back_whose_row_another_instance_rekeyed_is_logged() {
        crate::test_support::logged();
        let dir = tempfile::tempdir().expect("tempdir");
        let (state, failing, stored) = with_failing_restarts(dir.path());
        let uid = InstanceUid([0x3e; 16]);
        kept_put_back(&state, &failing, &uid);
        state.mark_disconnected(&[uid], 1);
        let new = InstanceUid([0x3f; 16]);
        let record = stored.get(&uid).expect("get").expect("stored");
        stored
            .rekey(&uid, &new, &record)
            .expect("re-keyed through another instance");
        assert_eq!(state.retry_restarts(), 0, "not tried again");
        assert_eq!(queued(&stored, &new), Some(false), "not seen");
        assert_eq!(
            crate::test_support::lines_with(&[
                "the restart is no longer tried, the Agent's row is gone",
                &uid.to_string(),
            ])
            .len(),
            1,
            "a warning names the Agent"
        );
    }

    /// The re-key of a duplicate newcomer moves no row: a put-back kept for the Agent stays with
    /// it, the retry queues the restart on its identity, and the newcomer is sent none.
    /// Verifies: SRV-peer-is-host-or-certificate
    #[test]
    fn a_kept_put_back_stays_with_its_agent_when_a_duplicate_is_rekeyed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (state, failing, stored) = with_failing_restarts(dir.path());
        let uid = InstanceUid([0x3d; 16]);
        kept_put_back(&state, &failing, &uid);
        let duplicate = state.process(restartable(&uid, 1), Transport::WebSocket, Some(2));
        let newcomer = duplicate.uid.expect("carried");
        assert_ne!(newcomer, uid, "the newcomer is re-keyed");
        assert!(duplicate.reply.agent_identification.is_some());
        assert!(duplicate.reply.command.is_none());
        assert_eq!(state.retry_restarts(), 0, "the retry held");
        assert_eq!(queued(&stored, &uid), Some(true), "queued on the Agent");
        assert_ne!(
            queued(&stored, &newcomer),
            Some(true),
            "not on the newcomer"
        );
        let reply = state
            .process(restartable(&newcomer, 2), Transport::WebSocket, Some(2))
            .reply;
        assert!(reply.command.is_none(), "the newcomer is sent no restart");
        let reply = state
            .process(restartable(&uid, 2), Transport::WebSocket, Some(1))
            .reply;
        assert_eq!(
            reply.command.map(|c| c.r#type),
            Some(hivevm_opamp::proto::CommandType::Restart as i32),
            "the Agent is sent it"
        );
    }

    /// A store that counts what reaches it: the record writes, and each presence batch as it is
    /// written.
    struct Counted {
        inner: crate::stores::fs::FsAgentStore,
        puts: Arc<AtomicU64>,
        batches: Arc<Mutex<Vec<Batch>>>,
    }

    /// One presence batch as it reached the store.
    type Batch = Vec<(InstanceUid, Presence, Option<u64>)>;

    impl AgentStore for Counted {
        fn load(&self) -> Result<HashMap<InstanceUid, PersistedAgent>, String> {
            self.inner.load()
        }
        fn put(&self, uid: &InstanceUid, record: &PersistedAgent) -> Result<(), String> {
            self.puts.fetch_add(1, Ordering::SeqCst);
            self.inner.put(uid, record)
        }
        fn set_labels(
            &self,
            uid: &InstanceUid,
            labels: &BTreeMap<String, String>,
        ) -> Result<bool, String> {
            self.inner.set_labels(uid, labels)
        }
        fn set_restart_pending(
            &self,
            uid: &InstanceUid,
            pending: bool,
        ) -> Result<Option<bool>, String> {
            self.inner.set_restart_pending(uid, pending)
        }
        fn queue_restart(
            &self,
            uid: &InstanceUid,
            command: &crate::domain::commands::LastCommand,
        ) -> Result<bool, String> {
            self.inner.queue_restart(uid, command)
        }
        fn clear_restart_of(&self, uid: &InstanceUid, command_id: &str) -> Result<bool, String> {
            self.inner.clear_restart_of(uid, command_id)
        }
        fn update_command(
            &self,
            uid: &InstanceUid,
            command: &crate::domain::commands::LastCommand,
        ) -> Result<bool, String> {
            self.inner.update_command(uid, command)
        }
        fn remove(&self, uid: &InstanceUid) -> Result<(), String> {
            self.inner.remove(uid)
        }
        fn write_presence(
            &self,
            _holder: &str,
            presence: &[(InstanceUid, Presence, Option<u64>)],
        ) -> Result<HashMap<InstanceUid, u64>, String> {
            self.batches
                .lock()
                .expect("batches lock")
                .push(presence.to_vec());
            Ok(HashMap::new())
        }
        fn release(
            &self,
            revisions: &[crate::domain::configs::Pinned],
            agents: &[(InstanceUid, PersistedAgent)],
        ) -> Result<Vec<InstanceUid>, String> {
            self.inner.release(revisions, agents)
        }
        fn pinning(&self, pin: Pin<'_>) -> usize {
            self.inner.pinning(pin)
        }
        fn referenced_revisions(&self, name: &str) -> BTreeSet<String> {
            self.inner.referenced_revisions(name)
        }
    }

    /// An instance carrying 1 000 Agents at a 30-second heartbeat writes their presence in
    /// batches: no heartbeat writes a record or a presence, each batch writes every presence that
    /// moved since the last one, in the order of the `instance_uid`, and nothing when none moved.
    /// A disconnect is written in the next batch, and under a new holder every presence again.
    /// Verifies: SRV-fleet-record-agents-hosts
    #[test]
    fn presence_is_written_in_batches_and_never_once_per_heartbeat() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (puts, batches) = (
            Arc::new(AtomicU64::new(0)),
            Arc::new(Mutex::new(Vec::new())),
        );
        let now = Arc::new(AtomicU64::new(1_000_000));
        let state = AppState::with_stores(
            Box::new(Counted {
                inner: crate::stores::fs::FsAgentStore::open(dir.path()).expect("agents"),
                puts: puts.clone(),
                batches: batches.clone(),
            }),
            Box::new(crate::stores::fs::FsConfigBackend::open(dir.path()).expect("configs")),
            Box::new(Manual(now.clone())),
        )
        .expect("state")
        .with_presence_interval(Duration::from_secs(30));
        let uids: Vec<InstanceUid> = (0..1000).map(|_| InstanceUid::default()).collect();
        for (conn, uid) in (1..).zip(&uids) {
            state.process(report(uid, 1), Transport::WebSocket, Some(conn));
        }
        let first_reports = puts.load(Ordering::SeqCst);
        assert!(
            batches.lock().expect("batches").is_empty(),
            "no report wrote a presence"
        );
        assert_eq!(state.write_presence("a"), Ok(1000));
        {
            let batches = batches.lock().expect("batches");
            let mut ordered = uids.clone();
            ordered.sort_by_key(|uid| uid.0);
            let batch: Vec<InstanceUid> = batches[0].iter().map(|(uid, ..)| *uid).collect();
            assert_eq!(batch, ordered, "in the order of the instance_uid");
            assert!(batches[0].iter().all(|(_, presence, _)| presence.connected));
        }

        for beat in 2..=4u64 {
            now.fetch_add(30_000, Ordering::SeqCst);
            for (conn, uid) in (1..).zip(&uids) {
                let heartbeat = AgentToServer {
                    instance_uid: uid.as_bytes().to_vec(),
                    sequence_num: beat,
                    ..Default::default()
                };
                state.process(heartbeat, Transport::WebSocket, Some(conn));
            }
            assert_eq!(
                puts.load(Ordering::SeqCst),
                first_reports,
                "no heartbeat writes a record"
            );
            assert_eq!(
                batches.lock().expect("batches").len() as u64,
                beat - 1,
                "no heartbeat writes a presence"
            );
            assert_eq!(
                state.write_presence("a"),
                Ok(1000),
                "one batch for the round"
            );
            let batches = batches.lock().expect("batches");
            let last = batches.last().expect("a batch");
            assert!(last
                .iter()
                .all(|(_, presence, _)| presence.last_seen_ms == now.load(Ordering::SeqCst)));
        }
        assert_eq!(state.write_presence("a"), Ok(0), "nothing moved");

        state.mark_disconnected(&uids[..1], 1);
        assert_eq!(state.write_presence("a"), Ok(1), "the disconnect");
        assert!(
            !batches.lock().expect("batches").last().expect("a batch")[0]
                .1
                .connected
        );
        assert_eq!(
            state.write_presence("b"),
            Ok(999),
            "a new holder writes every connected one"
        );
    }

    /// What is kept of an Agent's presence: a take's answer replaces the count, also a lower one,
    /// as a record forgotten and created again counts from the start, and moves the generation; a
    /// new holder writes every presence again and keeps the counts; a lost answer leaves no count
    /// and makes the Agent unsure until a take answers; a re-key moves all of it to the new
    /// identity.
    /// Verifies: SRV-fleet-record-agents-hosts
    #[test]
    fn what_is_kept_of_an_agents_presence_follows_its_takes() {
        let (uid, new) = (InstanceUid([1; 16]), InstanceUid([2; 16]));
        let presence = Presence {
            connected: true,
            last_seen_ms: 1,
        };
        let mut written = PresenceWritten::default();
        written.under("a");
        written.taken(uid, presence, 3);
        let first = written.generation(&uid);
        written.taken(uid, presence, 1);
        assert_eq!(written.takes.get(&uid), Some(&1), "a take's answer");
        assert_ne!(
            written.generation(&uid),
            first,
            "a take moves the generation"
        );
        written.under("b");
        assert!(
            written.agents.is_empty(),
            "a new holder writes every presence again"
        );
        assert_eq!(written.takes.get(&uid), Some(&1), "and keeps the counts");
        written.lost(uid);
        assert!(written.unsure.contains(&uid), "a lost answer");
        assert_eq!(written.takes.get(&uid), None, "leaves no count");
        written.agents.insert(uid, presence);
        written.rekey(&uid, new);
        assert_eq!(
            (
                written.agents.get(&new),
                written.takes.get(&new),
                written.unsure.contains(&new)
            ),
            (Some(&presence), None, true),
            "a re-key moves it"
        );
        written.taken(new, presence, 1);
        written.rekey(&new, uid);
        assert_eq!(written.takes.get(&uid), Some(&1), "and its count");
        assert!(!written.takes.contains_key(&new) && !written.unsure.contains(&uid));
        written.lost(uid);
        written.taken(uid, presence, 2);
        assert!(!written.unsure.contains(&uid), "a take answers");
    }

    /// The first presence batch of an instance writes the Agents it carries, not the fleet it
    /// restored: a restored Agent is written once it is connected here.
    /// Verifies: SRV-fleet-record-agents-hosts
    #[test]
    fn the_first_presence_batch_writes_only_the_agents_carried() {
        let dir = tempfile::tempdir().expect("tempdir");
        let restored: Vec<InstanceUid> = (0..100).map(|_| InstanceUid::default()).collect();
        {
            let store = crate::stores::fs::FsAgentStore::open(dir.path()).expect("agents");
            for uid in &restored {
                store
                    .put(uid, &crate::domain::agent_store::tests::record())
                    .expect("put");
            }
        }
        let batches = Arc::new(Mutex::new(Vec::new()));
        let state = AppState::with_stores(
            Box::new(Counted {
                inner: crate::stores::fs::FsAgentStore::open(dir.path()).expect("agents"),
                puts: Arc::new(AtomicU64::new(0)),
                batches: batches.clone(),
            }),
            Box::new(crate::stores::fs::FsConfigBackend::open(dir.path()).expect("configs")),
            Box::new(crate::clock::SystemClock),
        )
        .expect("state");
        assert_eq!(state.write_presence("a"), Ok(0), "none is carried");
        state.process(report(&restored[0], 8), Transport::WebSocket, Some(1));
        assert_eq!(state.write_presence("a"), Ok(1), "the one connected here");
        assert_eq!(batches.lock().expect("batches")[0][0].0, restored[0]);
    }

    /// An Agent that comes back on a new connection of its host keeps its identity, the newest
    /// connection carries it and the move is logged; a report of the older connection is taken up
    /// and leaves it there, so the older one's close leaves it connected. On a connection of
    /// another host the same identity is a duplicate, re-keyed.
    /// Verifies: SRV-peer-is-host-or-certificate
    #[test]
    fn an_agent_on_a_new_connection_of_its_host_is_carried_by_it_and_not_rekeyed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let revocations = Arc::new(
            Revocations::open(
                Box::new(crate::stores::fs::FsLedgerStore::open(dir.path()).expect("ledger")),
                Arc::new(crate::clock::SystemClock),
                Vec::new(),
            )
            .expect("revocations"),
        );
        let state = AppState::new(dir.path().join("configs"))
            .expect("state")
            .with_revocations(Some(revocations));
        let uid = InstanceUid::default();
        let (old, new, other) = (
            state.connection_id(),
            state.connection_id(),
            state.connection_id(),
        );
        let carrier = |state: &AppState| {
            state
                .fleet
                .lock()
                .expect("fleet lock")
                .get(&uid)
                .map(|record| (record.connected, record.owner))
        };
        crate::test_support::logged();
        {
            let host = of_host("edge-1");
            let first = state.process_presented(
                report(&uid, 1),
                Transport::WebSocket,
                Some(old),
                Some(&host),
            );
            assert!(first.reply.agent_identification.is_none());
            let back = state.process_presented(
                report(&uid, 2),
                Transport::WebSocket,
                Some(new),
                Some(&host),
            );
            assert!(
                back.reply.agent_identification.is_none(),
                "not a duplicate of itself"
            );
            assert_eq!(carrier(&state), Some((true, Some(new))));
            let late = state.process_presented(
                report(&uid, 3),
                Transport::WebSocket,
                Some(old),
                Some(&host),
            );
            assert!(late.reply.agent_identification.is_none());
            assert!(late.reply.error_response.is_none(), "taken up");
            assert_eq!(
                carrier(&state),
                Some((true, Some(new))),
                "the older one takes it no more"
            );
            state.mark_disconnected(&[uid], old);
            assert_eq!(carrier(&state), Some((true, Some(new))));

            let clone = state.process_presented(
                report(&uid, 1),
                Transport::WebSocket,
                Some(other),
                Some(&of_host("edge-2")),
            );
            let new_uid = clone
                .reply
                .agent_identification
                .expect("another host's is re-keyed");
            assert_ne!(new_uid.new_instance_uid, uid.as_bytes().to_vec());
        }
        let came_back = crate::test_support::lines_with(&[
            "came back on a new connection of its host",
            &uid.to_string(),
        ]);
        assert_eq!(
            came_back.len(),
            1,
            "the move to the new connection is logged once: {came_back:?}"
        );
    }

    /// One Agent whose certificate names no host comes back on a new connection before its old
    /// connection's end reached the Server. It keeps its identity and its labels, and the newest
    /// connection carries it. Another certificate that names no host is another peer, so the same
    /// identity on it is a duplicate, re-keyed.
    /// Verifies: SRV-peer-is-host-or-certificate
    #[test]
    fn an_agent_whose_certificate_names_no_host_keeps_its_identity_on_an_early_reconnect() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = hosted_fleet(dir.path());
        let uid = InstanceUid::default();
        let (old, new, other) = (
            state.connection_id(),
            state.connection_id(),
            state.connection_id(),
        );
        // An operator-provisioned certificate without `urn:opamp-fleet:host:`: one and the same
        // on both connections.
        let provisioned = Presented {
            host: None,
            ..of_host("provisioned")
        };
        let first = state.process_presented(
            report(&uid, 1),
            Transport::WebSocket,
            Some(old),
            Some(&provisioned),
        );
        assert!(first.reply.agent_identification.is_none());
        label(&state, &uid, &[("site", "berlin")]);

        let back = state.process_presented(
            report(&uid, 2),
            Transport::WebSocket,
            Some(new),
            Some(&provisioned),
        );
        assert!(
            back.reply.agent_identification.is_none(),
            "not a duplicate of itself"
        );
        assert_eq!(carrier_of(&state, &uid), Some((true, Some(new))));
        assert_eq!(view(&state, &uid).labels.len(), 1, "it keeps its labels");

        let another = Presented {
            host: None,
            ..of_host("another")
        };
        let clone = state.process_presented(
            report(&uid, 3),
            Transport::WebSocket,
            Some(other),
            Some(&another),
        );
        assert!(
            clone.reply.agent_identification.is_some(),
            "another certificate is another peer"
        );
        assert_eq!(carrier_of(&state, &uid), Some((true, Some(new))));
    }

    /// Who carries `uid` in `state`'s memory: whether connected, and on which connection.
    fn carrier_of(state: &AppState, uid: &InstanceUid) -> Option<(bool, Option<ConnId>)> {
        state
            .fleet
            .lock()
            .expect("fleet lock")
            .get(uid)
            .map(|record| (record.connected, record.owner))
    }

    /// A goodbye the older connection of a host delivers while a newer one carries the Agent does
    /// not end the Agent's connection: it stays connected on the newer one.
    /// Verifies: SRV-peer-is-host-or-certificate
    #[test]
    fn a_goodbye_on_an_older_connection_of_the_host_leaves_the_agent_with_the_newer() {
        let dir = tempfile::tempdir().expect("tempdir");
        let of = Arc::new(OnceLock::new());
        let state = with_probed_register(dir.path(), Arc::new(|_, _| {}), &of);
        let uid = InstanceUid::default();
        let (old, new) = (state.connection_id(), state.connection_id());
        let host = of_host("edge-1");
        state.process_presented(
            report(&uid, 1),
            Transport::WebSocket,
            Some(old),
            Some(&host),
        );
        state.process_presented(
            report(&uid, 3),
            Transport::WebSocket,
            Some(new),
            Some(&host),
        );
        let mut goodbye = report(&uid, 2);
        goodbye.agent_disconnect = Some(hivevm_opamp::proto::AgentDisconnect {});
        let answered =
            state.process_presented(goodbye, Transport::WebSocket, Some(old), Some(&host));
        assert!(
            answered.disconnected,
            "the older connection lets the Agent go"
        );
        assert_eq!(carrier_of(&state, &uid), Some((true, Some(new))));
    }

    /// A queued restart is not sent on an older connection of the host while a newer one carries
    /// the Agent: it stays queued, and the newer connection's next report is sent it.
    /// Verifies: SRV-peer-is-host-or-certificate
    #[test]
    fn a_queued_restart_is_not_sent_on_an_older_connection_of_the_host() {
        let dir = tempfile::tempdir().expect("tempdir");
        let of = Arc::new(OnceLock::new());
        let state = with_probed_register(dir.path(), Arc::new(|_, _| {}), &of);
        let uid = InstanceUid::default();
        let (old, new) = (state.connection_id(), state.connection_id());
        let host = of_host("edge-1");
        let restartable = |sequence_num| {
            let mut msg = report(&uid, sequence_num);
            msg.capabilities |=
                hivevm_opamp::proto::AgentCapabilities::AcceptsRestartCommand as u64;
            msg
        };
        state.process_presented(restartable(1), Transport::WebSocket, Some(old), Some(&host));
        state.process_presented(restartable(2), Transport::WebSocket, Some(new), Some(&host));
        assert!(state.request_restart(&uid).is_ok(), "queued");
        let late =
            state.process_presented(restartable(3), Transport::WebSocket, Some(old), Some(&host));
        assert!(
            late.reply.command.is_none(),
            "not sent on the older connection"
        );
        assert!(state.fleet.lock().expect("fleet lock")[&uid].restart_pending);
        let next =
            state.process_presented(restartable(4), Transport::WebSocket, Some(new), Some(&host));
        assert!(next.reply.command.is_some(), "sent on the newer one");
    }

    /// A report of an older connection of the host does not use up the demand for the component
    /// map: the newer connection is asked for it.
    /// Verifies: SRV-peer-is-host-or-certificate
    #[test]
    fn an_older_connection_of_the_host_is_not_asked_for_the_component_map() {
        let dir = tempfile::tempdir().expect("tempdir");
        let of = Arc::new(OnceLock::new());
        let state = with_probed_register(dir.path(), Arc::new(|_, _| {}), &of);
        let uid = InstanceUid::default();
        let (old, new) = (state.connection_id(), state.connection_id());
        let host = of_host("edge-1");
        let hashed = |sequence_num| {
            let mut msg = report(&uid, sequence_num);
            msg.capabilities |=
                hivevm_opamp::proto::AgentCapabilities::ReportsAvailableComponents as u64;
            msg.available_components = Some(hivevm_opamp::proto::AvailableComponents {
                hash: vec![sequence_num as u8],
                ..Default::default()
            });
            msg
        };
        let asked = |processed: &Processed| {
            processed.reply.flags & ServerToAgentFlags::ReportAvailableComponents as u64 != 0
        };
        state.process_presented(hashed(1), Transport::WebSocket, Some(old), Some(&host));
        state.process_presented(hashed(2), Transport::WebSocket, Some(new), Some(&host));
        let late = state.process_presented(hashed(3), Transport::WebSocket, Some(old), Some(&host));
        assert!(!asked(&late), "not asked on the older connection");
        let next = state.process_presented(hashed(3), Transport::WebSocket, Some(new), Some(&host));
        assert!(asked(&next), "asked on the newer one");
    }

    /// A state on files whose clock the test moves, with a host register in which `gw-1` is a
    /// Gateway's Host; beside it the clock and a certificate of that Gateway.
    fn with_a_gateway(
        dir: &std::path::Path,
        offer: Option<ConnectionOffer>,
    ) -> (AppState, Arc<AtomicU64>, Presented) {
        let now = Arc::new(AtomicU64::new(1_000_000));
        let revocations = Arc::new(
            Revocations::open(
                Box::new(crate::stores::fs::FsLedgerStore::open(dir).expect("ledger")),
                Arc::new(crate::clock::SystemClock),
                Vec::new(),
            )
            .expect("revocations"),
        );
        let state = AppState::with_stores(
            Box::new(crate::stores::fs::FsAgentStore::open(dir).expect("agents")),
            Box::new(crate::stores::fs::FsConfigBackend::open(dir).expect("configs")),
            Box::new(Manual(now.clone())),
        )
        .expect("state")
        .with_revocations(Some(revocations.clone()))
        .with_connection_offer(offer);
        let gateway = of_host("gw-1");
        // Its first report makes its Host; the mark makes it a Gateway's.
        let first = state.connection_id();
        state.process_presented(
            report(&InstanceUid::default(), 1),
            Transport::WebSocket,
            Some(first),
            Some(&gateway),
        );
        assert!(revocations.set_gateway("gw-1", true).expect("mark"));
        (state, now, gateway)
    }

    /// An Agent behind a Gateway that its pool moved from the newer of two open connections to the
    /// older one is taken by its report there once the newer one has carried none of its reports
    /// for a heartbeat interval: it is asked for its component map there, and its goodbye there
    /// ends it.
    /// Verifies: SRV-peer-is-host-or-certificate
    #[test]
    fn a_gateway_s_agent_moved_to_an_older_connection_is_taken_there_after_an_interval() {
        crate::test_support::logged();
        let dir = tempfile::tempdir().expect("tempdir");
        let (state, now, gateway) = with_a_gateway(dir.path(), None);
        let uid = InstanceUid::default();
        let (older, newer) = (state.connection_id(), state.connection_id());
        let hashed = |sequence_num: u64| {
            let mut msg = report(&uid, sequence_num);
            msg.capabilities |=
                hivevm_opamp::proto::AgentCapabilities::ReportsAvailableComponents as u64;
            msg.available_components = Some(hivevm_opamp::proto::AvailableComponents {
                hash: vec![7],
                ..Default::default()
            });
            msg
        };
        let asked = |processed: &Processed| {
            processed.reply.flags & ServerToAgentFlags::ReportAvailableComponents as u64 != 0
        };
        state.process_presented(hashed(1), Transport::WebSocket, Some(newer), Some(&gateway));
        assert_eq!(carrier_of(&state, &uid), Some((true, Some(newer))));
        // The Agent restarts, and the pool places it on the older connection; the newer one,
        // carrying other Agents, stays open and carries none of its reports from now on.
        now.fetch_add(DEFAULT_HEARTBEAT.as_millis() as u64, Ordering::SeqCst);
        let taken =
            state.process_presented(hashed(1), Transport::WebSocket, Some(older), Some(&gateway));
        assert_eq!(
            carrier_of(&state, &uid),
            Some((true, Some(older))),
            "the older connection carries it"
        );
        assert!(asked(&taken), "asked for its component map there");
        assert_eq!(
            crate::test_support::lines_with(&["carried none of its reports", &uid.to_string()])
                .len(),
            1,
            "the move to the stale carrier's older connection is logged"
        );
        let mut goodbye = report(&uid, 2);
        goodbye.agent_disconnect = Some(hivevm_opamp::proto::AgentDisconnect {});
        state.process_presented(goodbye, Transport::WebSocket, Some(older), Some(&gateway));
        assert_eq!(
            carrier_of(&state, &uid),
            Some((false, None)),
            "its goodbye ends it"
        );
    }

    /// Within a heartbeat interval of the newer connection's last report of an Agent, a report on
    /// an older connection of the same Gateway does not take the Agent back.
    /// Verifies: SRV-peer-is-host-or-certificate
    #[test]
    fn within_an_interval_an_older_connection_of_a_gateway_does_not_take_the_agent_back() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (state, now, gateway) = with_a_gateway(dir.path(), None);
        let uid = InstanceUid::default();
        let (older, newer) = (state.connection_id(), state.connection_id());
        state.process_presented(
            report(&uid, 1),
            Transport::WebSocket,
            Some(newer),
            Some(&gateway),
        );
        now.fetch_add(DEFAULT_HEARTBEAT.as_millis() as u64 - 1, Ordering::SeqCst);
        state.process_presented(
            report(&uid, 2),
            Transport::WebSocket,
            Some(older),
            Some(&gateway),
        );
        assert_eq!(carrier_of(&state, &uid), Some((true, Some(newer))));
        // A report on the newer connection carries it on, so a heartbeat later the older one
        // still does not take it.
        state.process_presented(
            report(&uid, 3),
            Transport::WebSocket,
            Some(newer),
            Some(&gateway),
        );
        now.fetch_add(DEFAULT_HEARTBEAT.as_millis() as u64 - 1, Ordering::SeqCst);
        state.process_presented(
            report(&uid, 4),
            Transport::WebSocket,
            Some(older),
            Some(&gateway),
        );
        assert_eq!(carrier_of(&state, &uid), Some((true, Some(newer))));
    }

    /// The interval this Server offers decides when a Gateway's newer connection is stale: at an
    /// offered 60 seconds, a report on the older connection 30 seconds after the newer one's last
    /// does not take the Agent, and one 60 seconds after does.
    /// Verifies: SRV-peer-is-host-or-certificate
    #[test]
    fn the_offered_heartbeat_interval_decides_when_a_carrier_is_stale() {
        let dir = tempfile::tempdir().expect("tempdir");
        let offer = ConnectionOffer::from_config(
            &toml::from_str::<crate::config::ConnectionOfferConfig>(
                "heartbeat_interval_secs = 60\n",
            )
            .expect("offer config"),
        );
        let (state, now, gateway) = with_a_gateway(dir.path(), Some(offer));
        let uid = InstanceUid::default();
        let (older, newer) = (state.connection_id(), state.connection_id());
        state.process_presented(
            report(&uid, 1),
            Transport::WebSocket,
            Some(newer),
            Some(&gateway),
        );
        now.fetch_add(30_000, Ordering::SeqCst);
        state.process_presented(
            report(&uid, 2),
            Transport::WebSocket,
            Some(older),
            Some(&gateway),
        );
        assert_eq!(
            carrier_of(&state, &uid),
            Some((true, Some(newer))),
            "30 s is within the offered interval"
        );
        now.fetch_add(30_000, Ordering::SeqCst);
        state.process_presented(
            report(&uid, 3),
            Transport::WebSocket,
            Some(older),
            Some(&gateway),
        );
        assert_eq!(
            carrier_of(&state, &uid),
            Some((true, Some(older))),
            "60 s is one offered interval"
        );
    }

    /// A newer connection whose report waited on the store for a heartbeat interval is as fresh as
    /// its report once it took the Agent: the older connection's next report does not take the
    /// Agent back.
    /// Verifies: SRV-peer-is-host-or-certificate
    #[test]
    fn a_carrier_whose_report_waited_an_interval_is_not_stale_once_it_took_the_agent() {
        let dir = tempfile::tempdir().expect("tempdir");
        let now = Arc::new(AtomicU64::new(1_000_000));
        let armed = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let probe: Probe = {
            let (now, armed) = (now.clone(), armed.clone());
            Arc::new(move |call, _| {
                if call == "save_hosts" && armed.swap(false, Ordering::SeqCst) {
                    // The newer connection's round waits an interval on the store.
                    now.fetch_add(DEFAULT_HEARTBEAT.as_millis() as u64, Ordering::SeqCst);
                }
            })
        };
        let revocations = Arc::new(
            Revocations::open(
                Box::new(ProbedLedger {
                    inner: Box::new(
                        crate::stores::fs::FsLedgerStore::open(dir.path()).expect("ledger"),
                    ),
                    probe,
                }),
                Arc::new(crate::clock::SystemClock),
                Vec::new(),
            )
            .expect("revocations"),
        );
        let state = AppState::with_stores(
            Box::new(crate::stores::fs::FsAgentStore::open(dir.path()).expect("agents")),
            Box::new(crate::stores::fs::FsConfigBackend::open(dir.path()).expect("configs")),
            Box::new(Manual(now.clone())),
        )
        .expect("state")
        .with_revocations(Some(revocations));
        let uid = InstanceUid::default();
        let (old, new) = (state.connection_id(), state.connection_id());
        let until = |not_after_ms| Presented {
            not_after_ms,
            key_fingerprint: String::new(),
            ..of_host("edge-1")
        };
        state.process_presented(
            report(&uid, 1),
            Transport::WebSocket,
            Some(old),
            Some(&until(1)),
        );
        armed.store(true, Ordering::SeqCst);
        state.process_presented(
            report(&uid, 2),
            Transport::WebSocket,
            Some(new),
            Some(&until(2)),
        );
        assert!(
            !armed.load(Ordering::SeqCst),
            "the newer connection's round waited"
        );
        assert_eq!(carrier_of(&state, &uid), Some((true, Some(new))));
        state.process_presented(
            report(&uid, 3),
            Transport::WebSocket,
            Some(old),
            Some(&until(2)),
        );
        assert_eq!(
            carrier_of(&state, &uid),
            Some((true, Some(new))),
            "the older connection's backlog does not take it back"
        );
    }

    /// A report of an older connection of the host whose newer connection closes while the report
    /// is taken up is not left without a connection: the older one carries the Agent again.
    /// Verifies: SRV-peer-is-host-or-certificate
    #[test]
    fn an_older_connection_takes_the_agent_back_when_the_newer_closes_meanwhile() {
        let dir = tempfile::tempdir().expect("tempdir");
        let of: Arc<OnceLock<std::sync::Weak<AppState>>> = Arc::new(OnceLock::new());
        let uid = InstanceUid::default();
        let armed = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let closing = Arc::new(Mutex::new(None::<ConnId>));
        let probe: Probe = {
            let (of, armed, closing) = (of.clone(), armed.clone(), closing.clone());
            Arc::new(move |call, _| {
                if call == "save_hosts" && armed.swap(false, Ordering::SeqCst) {
                    // The newer connection closes while the older one's report moves its Host's
                    // valid until.
                    let state = of.get().and_then(std::sync::Weak::upgrade).expect("state");
                    let conn = closing.lock().expect("closing").expect("a connection");
                    state.mark_disconnected(&[uid], conn);
                }
            })
        };
        let state = with_probed_register(dir.path(), probe, &of);
        let (old, new) = (state.connection_id(), state.connection_id());
        *closing.lock().expect("closing") = Some(new);
        let until = |not_after_ms| Presented {
            not_after_ms,
            key_fingerprint: String::new(),
            ..of_host("edge-1")
        };
        state.process_presented(
            report(&uid, 1),
            Transport::WebSocket,
            Some(old),
            Some(&until(1)),
        );
        state.process_presented(
            report(&uid, 2),
            Transport::WebSocket,
            Some(new),
            Some(&until(1)),
        );
        assert_eq!(carrier_of(&state, &uid), Some((true, Some(new))));
        armed.store(true, Ordering::SeqCst);
        let late = state.process_presented(
            report(&uid, 3),
            Transport::WebSocket,
            Some(old),
            Some(&until(2)),
        );
        assert!(
            !armed.load(Ordering::SeqCst),
            "the newer connection closed meanwhile"
        );
        assert!(late.reply.error_response.is_none());
        assert_eq!(carrier_of(&state, &uid), Some((true, Some(old))));
    }

    /// The wait between two tries of a put-back doubles and stops at a minute of calls.
    #[test]
    fn the_wait_between_tries_of_a_put_back_grows_to_a_minute() {
        let mut backoff = Backoff::first();
        let mut waits = Vec::new();
        for _ in 0..8 {
            let mut calls = 1;
            while !backoff.tick() {
                calls += 1;
            }
            waits.push(calls);
            backoff.failed();
        }
        assert_eq!(waits, [1, 2, 4, 8, 16, 32, 60, 60]);
    }

    /// A take-up without the Agent's lock leaves the command held where this instance moved it
    /// when the store still reads it from before, and takes up another command given elsewhere.
    /// Verifies: SRV-peer-is-host-or-certificate
    #[test]
    fn a_take_up_moves_no_command_back_and_takes_up_another() {
        use crate::domain::commands::{CommandKind, LastCommand};
        let dir = tempfile::tempdir().expect("tempdir");
        let uid = InstanceUid::default();
        let state = hosted_fleet(dir.path());
        report_over(&state, "h1", organization("Kunde GmbH"), uid, &[]);
        let other =
            crate::stores::fs::FsAgentStore::open(&dir.path().join("configs")).expect("open");
        let first = LastCommand::queued(CommandKind::Restart, 1_000);
        assert_eq!(other.queue_restart(&uid, &first), Ok(true));
        let ended = LastCommand {
            state: CommandState::Completed,
            ..first.clone()
        };
        state
            .fleet
            .lock()
            .expect("fleet")
            .get_mut(&uid)
            .expect("held")
            .last_command = Some(ended.clone());
        let labels = BTreeMap::from([("site".to_string(), "wien".to_string())]);
        assert!(other.set_labels(&uid, &labels).expect("labels"));

        state
            .take_up_agents(&HashSet::from([uid]))
            .expect("take up");
        let held = |state: &AppState| {
            state.fleet.lock().expect("fleet")[&uid]
                .last_command
                .clone()
        };
        assert_eq!(view(&state, &uid).labels, labels);
        assert_eq!(held(&state), Some(ended), "not moved back to queued");

        let second = LastCommand::queued(CommandKind::Restart, 2_000);
        assert_eq!(other.queue_restart(&uid, &second), Ok(true));
        state
            .take_up_agents(&HashSet::from([uid]))
            .expect("take up");
        assert_eq!(held(&state), Some(second));
    }

    /// What another Server wrote to a held record is taken up from the store: a Client Agent's
    /// labels place its Client's other Agent again, so it inherits them, a queued restart is held,
    /// and a record the store no longer holds is dropped.
    /// Verifies: SRV-peer-is-host-or-certificate
    #[test]
    fn what_another_server_wrote_is_taken_up_and_places_the_group_again() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (client, supervisor) = (InstanceUid::default(), InstanceUid::default());
        let state = hosted_fleet(dir.path());
        report_over(
            &state,
            "h1",
            organization("Kunde GmbH"),
            client,
            &[("supervisor.kind.collector", "true")],
        );
        report_over(&state, "h1", organization("Kunde GmbH"), supervisor, &[]);
        let other =
            crate::stores::fs::FsAgentStore::open(&dir.path().join("configs")).expect("open");
        let labels = BTreeMap::from([("site".to_string(), "wien".to_string())]);
        assert!(other.set_labels(&client, &labels).expect("labels"));
        assert_eq!(
            other.set_restart_pending(&supervisor, true),
            Ok(Some(false))
        );
        assert!(view(&state, &supervisor).inherited_labels.is_empty());

        state
            .take_up_agents(&HashSet::from([client, supervisor]))
            .expect("take up");
        assert_eq!(view(&state, &client).labels, labels);
        assert_eq!(view(&state, &supervisor).inherited_labels, labels);
        assert!(state.fleet.lock().expect("fleet")[&supervisor].restart_pending);

        other.remove(&client).expect("forget");
        state.catch_up().expect("take up");
        assert!(!state.fleet.lock().expect("fleet").contains_key(&client));
        assert!(
            view(&state, &supervisor).inherited_labels.is_empty(),
            "a forgotten Client Agent's labels are inherited no more"
        );
    }
}
