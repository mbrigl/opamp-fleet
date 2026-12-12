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
