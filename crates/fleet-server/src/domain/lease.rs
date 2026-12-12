//! The lease an instance holds, as the planes and the stores see it
//! (SRV-peer-is-host-or-certificate §3); [`crate::instance`] takes and renews it.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::watch;

use crate::domain::time::Elapsed;

/// The lease an instance holds, as the planes see it: its instance id while it can prove one,
/// `None` while it cannot.
pub type Held = watch::Receiver<Option<String>>;

/// Whether the lease is still held by the clock it is measured on, read at the moment of asking:
/// what each request on either plane and each message of an Agent checks before it is answered
/// (SRV-peer-is-host-or-certificate §3).
/// The lease thread of `instance` reads the clock only every `CHECKED_EVERY`, and after a
/// suspend this answers at once.
#[derive(Clone)]
pub struct Proof {
    clock: Elapsed,
    /// When the lease lapses, in nanoseconds on `clock`; 0 while none is held.
    deadline: Arc<AtomicU64>,
}
impl Proof {
    /// A lease that lapses at `deadline` on `clock`.
    #[must_use]
    pub fn until(clock: Elapsed, deadline: Duration) -> Self {
        let proof = Proof {
            clock,
            deadline: Arc::new(AtomicU64::new(0)),
        };
        proof.lapses_at(deadline);
        proof
    }

    /// Whether the lease is held now.
    #[must_use]
    pub fn holds(&self) -> bool {
        nanos(self.clock.now()) < self.deadline.load(Ordering::SeqCst)
    }

    pub(crate) fn lapses_at(&self, deadline: Duration) {
        self.deadline.store(nanos(deadline), Ordering::SeqCst);
    }

    pub(crate) fn lost(&self) {
        self.deadline.store(0, Ordering::SeqCst);
    }
}

/// `time` in whole nanoseconds, as far as they fit.
fn nanos(time: Duration) -> u64 {
    u64::try_from(time.as_nanos()).unwrap_or(u64::MAX)
}

/// The planes an instance opens, never none (SRV-peer-is-host-or-certificate §22): what
/// `planes` names, and what a lease records of its instance (clause 26).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpenPlanes {
    /// The Agent plane: the OpAMP endpoint, the package downloads and the Gateways' revocation
    /// list, on `listen`.
    pub agent: bool,
    /// The Operator plane: the REST API, its docs and the UI, on `[rest] listen`.
    pub operator: bool,
}

impl Default for OpenPlanes {
    fn default() -> Self {
        Self::BOTH
    }
}

impl OpenPlanes {
    /// Both planes: what an instance opens where `planes` is not set, and what a lease written by
    /// a release that records no planes counts as (SRV-peer-is-host-or-certificate §26).
    pub const BOTH: OpenPlanes = OpenPlanes {
        agent: true,
        operator: true,
    };

    /// The planes `names` names, each `"agent"` or `"operator"`.
    ///
    /// # Errors
    /// Returns an error naming `planes` when `names` is empty, names a plane twice, or names
    /// another word.
    pub fn named(names: &[String]) -> Result<Self, String> {
        let mut planes = OpenPlanes {
            agent: false,
            operator: false,
        };
        for name in names {
            let opened = match name.as_str() {
                "agent" => &mut planes.agent,
                "operator" => &mut planes.operator,
                other => {
                    return Err(format!(
                        "planes names {other:?}, which is no plane — name \"agent\", \
                         \"operator\", or both"
                    ))
                }
            };
            if *opened {
                return Err(format!(
                    "planes names {name:?} twice — name each plane once"
                ));
            }
            *opened = true;
        }
        if planes.is_none() {
            return Err(
                "planes is empty — an instance opens at least one plane; name \"agent\", \
                 \"operator\", or both, or remove the key for both"
                    .to_string(),
            );
        }
        Ok(planes)
    }

    /// The planes the names a lease records serve, each name it knows: a name of a later release
    /// is passed over.
    #[must_use]
    pub fn recorded(names: &[String]) -> Self {
        OpenPlanes {
            agent: names.iter().any(|name| name == "agent"),
            operator: names.iter().any(|name| name == "operator"),
        }
    }

    /// Whether neither plane is named.
    #[must_use]
    pub fn is_none(self) -> bool {
        !self.agent && !self.operator
    }

    /// Whether both planes are named.
    #[must_use]
    pub fn both(self) -> bool {
        self.agent && self.operator
    }

    /// The names of the planes, as `planes` and a lease write them.
    #[must_use]
    pub fn names(self) -> Vec<&'static str> {
        let mut names = Vec::new();
        if self.agent {
            names.push("agent");
        }
        if self.operator {
            names.push("operator");
        }
        names
    }

    /// The planes as the log names them, each with its name in prose.
    #[must_use]
    pub fn each(self) -> Vec<(bool, &'static str)> {
        vec![
            (self.agent, "the Agent plane"),
            (self.operator, "the Operator plane"),
        ]
    }

    /// What the startup log says of the planes: the ones the instance opens, and any it leaves
    /// closed (SRV-peer-is-host-or-certificate §25).
    #[must_use]
    pub fn startup_line(self) -> String {
        let opened: Vec<&str> = self
            .each()
            .into_iter()
            .filter_map(|(open, name)| open.then_some(name))
            .collect();
        let closed: Vec<&str> = self
            .each()
            .into_iter()
            .filter_map(|(open, name)| (!open).then_some(name))
            .collect();
        match closed.as_slice() {
            [] => format!("opening {}", opened.join(" and ")),
            closed => format!(
                "opening {}; {} stays closed",
                opened.join(" and "),
                closed.join(" and ")
            ),
        }
    }
}
