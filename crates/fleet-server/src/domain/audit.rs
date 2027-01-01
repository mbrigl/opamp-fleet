//! The audit record's port (SEC-audit-records-chained): what a security decision records, and the
//! trait it is recorded through, with the ports and the rules behind it
//! (SRV-groups-ranked-stores-behind-ports): the store's port, the line an entry is written as and
//! its hash, the refusals counted rather than written, what a chain holds, and a checkpoint as its
//! entry holds it. The writer that runs them — its thread, its channel, the signing thread — is the
//! adapter `stores::audit_log`, and the stores behind the port are adapters beside it.

use std::collections::BTreeMap;
use std::net::IpAddr;

mod chain;
mod chains;
mod check;
mod checkpoint;
mod line;
mod refusals;
mod store;
mod walk;

pub use self::chain::{read_again_on_break, READ_AGAIN_AFTER};
pub use self::chains::*;
pub use self::check::*;
pub use self::checkpoint::*;
pub use self::line::*;
pub use self::refusals::*;
pub use self::store::*;
pub use self::walk::*;

/// One field of an entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Field {
    Text(String),
    Unsigned(u64),
    Signed(i64),
    /// A yes or no, written as JSON's `true` or `false`.
    Flag(bool),
    /// A JSON value as its text, written as that value: what the writer builds itself, such as the
    /// heads a checkpoint names; never what a peer sent.
    Json(String),
}

/// What can be a field; `None` is no field at all.
pub trait IntoField {
    fn into_field(self) -> Option<Field>;
}

/// The longest text a field keeps, in bytes. A user name or a path can come from a peer that was
/// not admitted; cut short, a flood of them cannot fill the record or rotate it away.
pub const MAX_TEXT: usize = 256;

fn bounded(text: &str) -> String {
    if text.len() <= MAX_TEXT {
        return text.to_string();
    }
    let mut end = MAX_TEXT;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &text[..end])
}

impl IntoField for String {
    fn into_field(self) -> Option<Field> {
        Some(Field::Text(bounded(&self)))
    }
}

impl IntoField for &str {
    fn into_field(self) -> Option<Field> {
        Some(Field::Text(bounded(self)))
    }
}

macro_rules! unsigned {
    ($($t:ty),*) => {$(
        impl IntoField for $t {
            fn into_field(self) -> Option<Field> {
                Some(Field::Unsigned(self as u64))
            }
        }
    )*};
}
unsigned!(u64, u32, u16, usize);

macro_rules! signed {
    ($($t:ty),*) => {$(
        impl IntoField for $t {
            fn into_field(self) -> Option<Field> {
                Some(Field::Signed(i64::from(self)))
            }
        }
    )*};
}
signed!(i64, i32);

impl IntoField for bool {
    fn into_field(self) -> Option<Field> {
        Some(Field::Flag(self))
    }
}

impl<T: IntoField> IntoField for Option<T> {
    fn into_field(self) -> Option<Field> {
        self.and_then(IntoField::into_field)
    }
}

/// One decision, before it has a place in the record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub event: String,
    pub outcome: String,
    pub fields: BTreeMap<String, Field>,
}

impl Entry {
    #[must_use]
    pub fn new(event: &str, outcome: &str) -> Self {
        Entry {
            event: event.to_string(),
            outcome: outcome.to_string(),
            fields: BTreeMap::new(),
        }
    }

    /// Adds a field; `None` adds nothing.
    #[must_use]
    pub fn with(mut self, key: &str, value: impl IntoField) -> Self {
        if let Some(value) = value.into_field() {
            self.fields.insert(key.to_string(), value);
        }
        self
    }

    /// The peer address, where one is known.
    #[must_use]
    pub fn peer(self, peer: Option<IpAddr>) -> Self {
        self.with("peer", peer.map(|ip| ip.to_string()))
    }

    /// Whether the entry records a refusal — what the record aggregates past a rate. A connection
    /// cut below the write floor is one (SEC-tls13-transports-bounded §31).
    #[must_use]
    pub fn is_refusal(&self) -> bool {
        matches!(self.outcome.as_str(), "refused" | "throttled" | "cut")
    }
}

/// Recording is not possible right now; the caller refuses what it was about to allow.
#[derive(Debug, PartialEq, Eq)]
pub struct Unavailable;

/// A place held in the record for the entry of one act, whose fields are known only once the act
/// has run: the act runs only with the place held, and writes into it what it did. Dropped
/// unwritten, as by an act that failed, it gives the place back
/// (SEC-audit-records-chained §5).
pub struct Permit(Box<dyn FnOnce(Entry) + Send>);

impl Permit {
    /// A place that `write` fills; whatever `write` holds is dropped with it when it is not.
    #[must_use]
    pub fn new(write: impl FnOnce(Entry) + Send + 'static) -> Self {
        Permit(Box::new(write))
    }

    /// Writes into the place what the act did.
    pub fn write(self, entry: Entry) {
        (self.0)(entry);
    }
}

/// The record every security decision goes to (SEC-audit-records-chained §5).
pub trait Audit: Send + Sync {
    /// Records one decision; without a record the caller does not take it.
    ///
    /// # Errors
    /// Answers [`Unavailable`] while recording is not possible.
    fn record(&self, entry: Entry) -> Result<(), Unavailable>;

    /// Holds a place for the entry of an act that is about to run; without one the act does not
    /// run.
    ///
    /// # Errors
    /// Answers [`Unavailable`] while recording is not possible.
    fn reserve(&self) -> Result<Permit, Unavailable>;

    /// Records a refusal; the caller refuses either way.
    fn refusal(&self, entry: Entry) {
        let _ = self.record(entry);
    }
}
