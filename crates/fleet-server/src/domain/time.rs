//! The ports of time (DEV-ports-and-adapters): the wall clock and the time that has passed. Their
//! adapters are in [`crate::clock`].

use std::sync::Arc;
use std::time::Duration;

/// The wall clock's port (DEV-ports-and-adapters): when an Agent was last heard from, and how long
/// ago that is (SRV-fleet-record-agents-hosts). The system clock
/// ([`SystemClock`](crate::clock::SystemClock)) is what the composition root wires.
pub trait Clock: Send + Sync {
    /// Milliseconds since the Unix epoch.
    fn now_ms(&self) -> u64;
}

/// The port of the time that has passed, as a lease and a sweep measure it
/// (SRV-instances-share-one-database §3, SRV-state-stores-contract-pair §14): a clock that counts
/// the time the host was suspended, which the binary hands the lease and the package store (on
/// Linux `CLOCK_BOOTTIME`). A reading is the time since an origin of the clock's own: two readings
/// of one clock compare, readings of two clocks do not. The adapters' constructors are in
/// [`crate::clock`].
#[derive(Clone)]
pub struct Elapsed(Arc<dyn Fn() -> Duration + Send + Sync>);
impl Elapsed {
    /// A clock that reads `read`.
    pub fn new(read: impl Fn() -> Duration + Send + Sync + 'static) -> Self {
        Elapsed(Arc::new(read))
    }

    /// The time since this clock's origin.
    #[must_use]
    pub fn now(&self) -> Duration {
        (self.0)()
    }
}
