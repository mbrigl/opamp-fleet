//! Enrolment tokens (SEC-enrolment-bootstrap-or-token §10, §11 and §13): permission to ask for
//! enrolment on the enrolment listener without a certificate, never admission. An operator issues
//! one for a rollout with the subject values its hosts take; the Server shows it once and keeps
//! only the SHA-256 of its secret, beside its id, its subject values, its end and `max_hosts`,
//! through the [`EnrolmentTokenStore`] port. A request on the enrolment listener carries it as
//! `Authorization: Bearer ofe1.<id>.<secret>`, and [`EnrolmentTokens::admit`] reads it.
//!
//! No log line and no audit entry carries a secret: the issued token lives in a buffer wiped when
//! it is dropped, and nothing here formats it.

use std::sync::Arc;

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use zeroize::Zeroizing;

use crate::domain::time::Clock;
use crate::trust::bootstrap::Subject;
use crate::trust::revocation::SubjectValues;

/// What every token starts with: its format's name and version.
pub const PREFIX: &str = "ofe1";

/// The random bytes of a token's id.
pub const ID_BYTES: usize = 12;

/// The random bytes of a token's secret.
pub const SECRET_BYTES: usize = 32;

/// The longest `Authorization` value the enrolment listener reads; a longer one is refused unread
/// (SEC-enrolment-bootstrap-or-token §12).
pub const MAX_HEADER_BYTES: usize = 256;

/// The days a token lives where the operator names none (SEC-enrolment-bootstrap-or-token §11).
pub const DEFAULT_VALIDITY_DAYS: u32 = 10;

/// The keys a token files where the operator names no bound (SEC-enrolment-bootstrap-or-token §11).
pub const DEFAULT_MAX_HOSTS: u32 = 1;

/// The first release that files a request by token. A release before it reads a pending request
/// by bootstrap certificate alone, so while an instance of one serves the database, requests by
/// token wait (SRV-instances-share-one-database §16).
pub const FIRST_RELEASE: &str = "0.8.11";

/// The most days a token lives (SEC-enrolment-bootstrap-or-token §11).
pub const MAX_VALIDITY_DAYS: u32 = 90;

/// The most keys a token files (SEC-enrolment-bootstrap-or-token §11).
pub const MAX_MAX_HOSTS: u32 = 1024;

const DAY_MS: u64 = 24 * 60 * 60 * 1000;

/// One token as the Server keeps it: never its secret.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Token {
    /// The id, base64url without padding: what the operator, the queue and the audit name.
    pub id: String,
    /// The SHA-256 of the secret's 32 bytes, hex.
    pub secret_sha256: String,
    /// The values an approval of a request by this token carries into the host certificate.
    pub subject: SubjectValues,
    pub issued_ms: u64,
    /// From this instant on the token admits nothing.
    pub not_after_ms: u64,
    pub max_hosts: u32,
    /// The keys the token has filed, by their fingerprints.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filed: Vec<String>,
}

/// The tokens as `enrolment-tokens.json` holds them (SEC-enrolment-bootstrap-or-token §13).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Persisted {
    #[serde(default)]
    pub tokens: Vec<Token>,
}

/// What filing a key under a token came to (SEC-enrolment-bootstrap-or-token §12, §15 and §13).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filing {
    /// The key is filed now, and counts toward `max_hosts`.
    Filed,
    /// The token filed the key before: a re-sent request, which counts nothing more.
    Held,
    /// The token has filed `max_hosts` keys, and this one is not among them.
    Full,
    /// No such token, or it has ended.
    Gone,
}

/// The randomness a token's id and secret are drawn from, and the comparison a presented
/// secret's hash is held to: the port that keeps the technology of both at the edge
/// (DEV-ports-and-adapters). [`SystemSecrets`](crate::trust::token_secrets::SystemSecrets) is its
/// adapter.
pub trait TokenSecrets: Send + Sync {
    /// Fills `bytes` from the system's secure randomness.
    ///
    /// # Errors
    /// Returns an error when the system yields no random bytes.
    fn fill(&self, bytes: &mut [u8]) -> Result<(), String>;

    /// Whether `a` and `b` are equal, compared in a time that does not tell where they differ.
    fn equal(&self, a: &[u8], b: &[u8]) -> bool;
}

/// The enrolment tokens' port (DEV-ports-and-adapters, SRV-state-stores-contract-pair): where the
/// tokens persist. The filesystem adapter
/// ([`FsEnrolmentTokenStore`](crate::stores::fs::FsEnrolmentTokenStore)) keeps them in
/// `enrolment-tokens.json`, the PostgreSQL adapter `PgEnrolmentTokenStore` of `fleet-server-ha` in
/// the table `enrolment_tokens`. On PostgreSQL each act reads the table, so every instance on one
/// database admits the same tokens and sees a deletion at once; the filesystem adapter, the file's
/// only writer, answers from memory.
pub trait EnrolmentTokenStore: Send + Sync {
    /// Every token, the oldest issue first, ties by id.
    ///
    /// # Errors
    /// Returns an error when the record cannot be read.
    fn list(&self) -> Result<Vec<Token>, String>;

    /// The token `id`, `None` when there is none.
    ///
    /// # Errors
    /// Returns an error when the record cannot be read.
    fn get(&self, id: &str) -> Result<Option<Token>, String>;

    /// Keeps `token`, before its issue is answered.
    ///
    /// # Errors
    /// Returns an error when it cannot be written; the issue is then refused.
    fn insert(&self, token: &Token) -> Result<(), String>;

    /// Deletes the token `id`, and answers whether there was one.
    ///
    /// # Errors
    /// Returns an error when the record cannot be written; the token then stays.
    fn remove(&self, id: &str) -> Result<bool, String>;

    /// Files `key` under the token `id` at `now_ms`, checking the token's end and `max_hosts`
    /// and counting the key in one atomic step (SEC-enrolment-bootstrap-or-token §13).
    ///
    /// # Errors
    /// Returns an error when the record cannot be read or written; nothing is then filed.
    fn file(&self, id: &str, key: &str, now_ms: u64) -> Result<Filing, String>;

    /// Takes `key` back out of what the token `id` filed: what a filing the queue did not take
    /// in leaves. A key or a token not there is fine.
    ///
    /// # Errors
    /// Returns an error when the record cannot be written.
    fn unfile(&self, id: &str, key: &str) -> Result<(), String>;

    /// Why requests by token wait now, `None` when they need not: an instance of a release before
    /// [`FIRST_RELEASE`] serving the same records, which could not read such a request in the
    /// queue. A store no other release shares answers `None`.
    ///
    /// # Errors
    /// Returns an error when it cannot be asked.
    fn held_back(&self) -> Result<Option<String>, String> {
        Ok(None)
    }
}

/// A token just issued: the one answer that holds its secret.
pub struct Issued {
    pub id: String,
    /// `ofe1.<id>.<secret>`, wiped when it is dropped (SEC-client-secrets-kept-close).
    pub token: Zeroizing<String>,
    pub subject: SubjectValues,
    pub not_after_ms: u64,
    pub max_hosts: u32,
}

impl std::fmt::Debug for Issued {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Issued")
            .field("id", &self.id)
            .field("token", &"<secret>")
            .field("not_after_ms", &self.not_after_ms)
            .field("max_hosts", &self.max_hosts)
            .finish_non_exhaustive()
    }
}

/// Why a token is not issued.
#[derive(Debug, PartialEq, Eq)]
pub enum IssueError {
    /// The request breaks a rule; the `400` text, naming the field.
    Invalid(String),
    /// The token cannot be made or persisted.
    Failed(String),
}

/// Why a token is not deleted.
#[derive(Debug, PartialEq, Eq)]
pub enum DeleteError {
    /// No token of that id.
    NotFound,
    /// Its deletion could not be put on the audit record; it stays.
    Unrecorded,
    /// The record cannot be read or written.
    Failed(String),
}

/// What admitted a request on the enrolment listener: the token by its id, and the values an
/// approval carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Admitted {
    pub id: String,
    pub subject: SubjectValues,
}

/// The `400` text for a `validity_days` or `max_hosts` out of its bounds, naming the field
/// (SEC-enrolment-bootstrap-or-token §11).
#[must_use]
pub fn out_of_bounds(field: &str) -> String {
    let max = if field == "max_hosts" {
        MAX_MAX_HOSTS
    } else {
        MAX_VALIDITY_DAYS
    };
    format!("{field} must be a whole number from 1 to {max}")
}

/// The tokens the Server issued, asked of their store on every act and kept in no copy of their
/// own, so a token issued or deleted through another instance counts at once.
pub struct EnrolmentTokens {
    clock: Arc<dyn Clock>,
    secrets: Arc<dyn TokenSecrets>,
    store: Box<dyn EnrolmentTokenStore>,
}

impl EnrolmentTokens {
    /// The tokens `store` holds, their secrets drawn and compared through `secrets`; a record
    /// that cannot be read fails here, at startup.
    ///
    /// # Errors
    /// Returns an error when the store cannot be read.
    pub fn open_on(
        clock: Arc<dyn Clock>,
        secrets: Arc<dyn TokenSecrets>,
        store: Box<dyn EnrolmentTokenStore>,
    ) -> Result<Self, String> {
        store.list()?;
        Ok(EnrolmentTokens {
            clock,
            secrets,
            store,
        })
    }

    /// Issues a token for `subject`, living `validity_days` (10 where absent, 1 to 90) and filing
    /// at most `max_hosts` keys (1 where absent, 1 to 1024), persisted before it is answered.
    ///
    /// # Errors
    /// Returns [`IssueError::Invalid`] for a subject that breaks
    /// SEC-enrolment-bootstrap-or-token §1, naming the attribute, or a bound out of its
    /// range, naming the field; and [`IssueError::Failed`] when it cannot be made or persisted.
    pub fn issue(
        &self,
        subject: &Subject,
        validity_days: Option<u32>,
        max_hosts: Option<u32>,
    ) -> Result<Issued, IssueError> {
        // The rules of a bootstrap certificate's subject, the common name aside: the approval sets
        // it.
        subject.attributes("").map_err(IssueError::Invalid)?;
        let days = validity_days.unwrap_or(DEFAULT_VALIDITY_DAYS);
        if !(1..=MAX_VALIDITY_DAYS).contains(&days) {
            return Err(IssueError::Invalid(out_of_bounds("validity_days")));
        }
        let max_hosts = max_hosts.unwrap_or(DEFAULT_MAX_HOSTS);
        if !(1..=MAX_MAX_HOSTS).contains(&max_hosts) {
            return Err(IssueError::Invalid(out_of_bounds("max_hosts")));
        }
        let values = SubjectValues {
            country: subject.country.clone().unwrap_or_default(),
            state: subject.state.clone().unwrap_or_default(),
            locality: subject.locality.clone().unwrap_or_default(),
            organization: subject.organization.clone().unwrap_or_default(),
            organizational_unit: subject.organizational_unit.clone().unwrap_or_default(),
            organization_identifier: subject.organization_identifier.clone().unwrap_or_default(),
        };
        let mut id = [0u8; ID_BYTES];
        let mut secret = Zeroizing::new([0u8; SECRET_BYTES]);
        self.secrets
            .fill(&mut id)
            .and_then(|()| self.secrets.fill(secret.as_mut()))
            .map_err(|_| IssueError::Failed("no random bytes for a token".to_string()))?;
        let id = encode(&id);
        let issued_ms = self.clock.now_ms();
        let token = Token {
            id: id.clone(),
            secret_sha256: hex::encode(Sha256::digest(secret.as_ref())),
            subject: values.clone(),
            issued_ms,
            not_after_ms: issued_ms.saturating_add(u64::from(days) * DAY_MS),
            max_hosts,
            filed: Vec::new(),
        };
        self.store.insert(&token).map_err(IssueError::Failed)?;
        let secret = Zeroizing::new(encode(secret.as_ref()));
        Ok(Issued {
            token: Zeroizing::new(format!("{PREFIX}.{id}.{}", secret.as_str())),
            id,
            subject: values,
            not_after_ms: token.not_after_ms,
            max_hosts: token.max_hosts,
        })
    }

    /// Takes back the token `id`, issued a moment ago and never handed out: what an issue whose
    /// audit entry cannot be written leaves.
    ///
    /// # Errors
    /// Returns an error when the store cannot be written; the token then stays.
    pub fn withdraw(&self, id: &str) -> Result<(), String> {
        self.store.remove(id).map(|_| ())
    }

    /// Every token, the oldest issue first: what the operator lists, never with a secret, which
    /// the store does not hold.
    ///
    /// # Errors
    /// Returns an error when the store cannot be read.
    pub fn list(&self) -> Result<Vec<Token>, String> {
        self.store.list()
    }

    /// Deletes the token `id` at once (SEC-enrolment-bootstrap-or-token §11), once `recorded` has
    /// put its deletion on the audit record. Requests it filed stay in the queue.
    ///
    /// # Errors
    /// Returns [`DeleteError::NotFound`] for no such token, [`DeleteError::Unrecorded`] when
    /// `recorded` answers `false`, and [`DeleteError::Failed`] when the store fails.
    pub fn delete(
        &self,
        id: &str,
        recorded: impl FnOnce(&Token) -> bool,
    ) -> Result<Token, DeleteError> {
        let token = self
            .store
            .get(id)
            .map_err(DeleteError::Failed)?
            .ok_or(DeleteError::NotFound)?;
        if !recorded(&token) {
            return Err(DeleteError::Unrecorded);
        }
        self.store.remove(id).map_err(DeleteError::Failed)?;
        Ok(token)
    }

    /// The token an `Authorization` value names, when it exists, its secret matches, and it has
    /// not ended (SEC-enrolment-bootstrap-or-token §12). A value longer than [`MAX_HEADER_BYTES`]
    /// is not read. `None` says nothing of which check failed. A token that has filed `max_hosts`
    /// keys still admits: its request may re-send a key it filed, which [`file`](Self::file)
    /// decides.
    ///
    /// # Errors
    /// Returns an error when the store cannot be read.
    pub fn admit(&self, authorization: Option<&[u8]>) -> Result<Option<Admitted>, String> {
        let Some((id, secret)) = authorization.and_then(bearer) else {
            return Ok(None);
        };
        let digest = Sha256::digest(secret.as_slice());
        let Some(token) = self.store.get(&id)? else {
            return Ok(None);
        };
        let matches = hex::decode(&token.secret_sha256)
            .is_ok_and(|stored| self.secrets.equal(&stored, digest.as_slice()));
        Ok(matches.then(|| self.in_force(&token)).flatten())
    }

    /// The token `id` while it exists and has not ended: what a request it admitted is checked
    /// against again before it is filed.
    ///
    /// # Errors
    /// Returns an error when the store cannot be read.
    pub fn valid(&self, id: &str) -> Result<Option<Admitted>, String> {
        Ok(self.store.get(id)?.and_then(|token| self.in_force(&token)))
    }

    /// Files `key` under the token `id` now (SEC-enrolment-bootstrap-or-token §15 and §13).
    ///
    /// # Errors
    /// Returns an error when the store cannot be read or written; nothing is then filed.
    pub fn file(&self, id: &str, key: &str) -> Result<Filing, String> {
        self.store.file(id, key, self.clock.now_ms())
    }

    /// Why requests by token wait now, `None` when they need not
    /// ([`EnrolmentTokenStore::held_back`]).
    ///
    /// # Errors
    /// Returns an error when the store cannot be asked.
    pub fn held_back(&self) -> Result<Option<String>, String> {
        self.store.held_back()
    }

    /// Takes back a key [`file`](Self::file) filed a moment ago, which the queue did not take in.
    ///
    /// # Errors
    /// Returns an error when the store cannot be written.
    pub fn unfile(&self, id: &str, key: &str) -> Result<(), String> {
        self.store.unfile(id, key)
    }

    fn in_force(&self, token: &Token) -> Option<Admitted> {
        (self.clock.now_ms() < token.not_after_ms).then(|| Admitted {
            id: token.id.clone(),
            subject: token.subject.clone(),
        })
    }
}

/// What filing a key comes to on a record that is the whole list of tokens: the acts' rule, for a
/// store that reads and writes the whole.
pub(crate) fn file_in(tokens: &mut [Token], id: &str, key: &str, now_ms: u64) -> Filing {
    let Some(token) = tokens.iter_mut().find(|token| token.id == id) else {
        return Filing::Gone;
    };
    if now_ms >= token.not_after_ms {
        return Filing::Gone;
    }
    if token.filed.iter().any(|filed| filed == key) {
        return Filing::Held;
    }
    if token.filed.len() >= usize::try_from(token.max_hosts).unwrap_or(usize::MAX) {
        return Filing::Full;
    }
    token.filed.push(key.to_string());
    Filing::Filed
}

fn encode(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// The id and the secret of `Bearer ofe1.<id>.<secret>`, or `None` for a value that is longer
/// than [`MAX_HEADER_BYTES`] or not of that form. The scheme's name is matched without regard to
/// case (RFC 9110 §11.1).
fn bearer(value: &[u8]) -> Option<(String, Zeroizing<Vec<u8>>)> {
    if value.len() > MAX_HEADER_BYTES {
        return None;
    }
    let value = std::str::from_utf8(value).ok()?;
    let (scheme, token) = value.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("Bearer") {
        return None;
    }
    let mut parts = token.trim_matches(' ').split('.');
    let (Some(PREFIX), Some(id), Some(secret), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return None;
    };
    let engine = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    if engine.decode(id).ok()?.len() != ID_BYTES {
        return None;
    }
    let secret = Zeroizing::new(engine.decode(secret).ok()?);
    (secret.len() == SECRET_BYTES).then(|| (id.to_string(), secret))
}

/// The port's contract on any store (SRV-state-stores-contract-pair): what is kept reads back
/// from a store opened again, in issue order; a filing counts a key once, stops at `max_hosts`,
/// files nothing under an ended or absent token, and gives a place back when the key is taken
/// back; a deleted token is gone.
#[cfg(any(test, feature = "testing"))]
pub fn contract(open: &dyn Fn() -> Box<dyn EnrolmentTokenStore>) {
    use tests::token;
    let store = open();
    assert_eq!(store.list().expect("empty"), []);
    let (later, earlier) = (token("a", 2, 2), token("b", 1, 1));
    store.insert(&later).expect("insert");
    store.insert(&earlier).expect("insert");
    assert_eq!(
        open().list().expect("list"),
        [earlier.clone(), later.clone()]
    );
    assert_eq!(open().get("a").expect("get"), Some(later.clone()));
    assert_eq!(open().get("z").expect("get"), None);

    let now = 10;
    assert_eq!(store.file("a", "k1", now), Ok(Filing::Filed));
    assert_eq!(open().file("a", "k1", now), Ok(Filing::Held));
    assert_eq!(store.file("a", "k2", now), Ok(Filing::Filed));
    assert_eq!(store.file("a", "k3", now), Ok(Filing::Full));
    assert_eq!(
        open().get("a").expect("get").expect("a").filed,
        ["k1", "k2"]
    );
    store.unfile("a", "k2").expect("unfile");
    store.unfile("a", "absent").expect("an absent key is fine");
    store.unfile("z", "k1").expect("an absent token is fine");
    assert_eq!(store.file("a", "k3", now), Ok(Filing::Filed));
    assert_eq!(store.file("a", "k1", later.not_after_ms), Ok(Filing::Gone));
    assert_eq!(store.file("z", "k1", now), Ok(Filing::Gone));

    let replaced = Token {
        max_hosts: 5,
        ..open().get("b").expect("get").expect("b")
    };
    store.insert(&replaced).expect("replace");
    assert_eq!(open().get("b").expect("get"), Some(replaced));

    assert_eq!(store.remove("a"), Ok(true));
    assert_eq!(store.remove("a"), Ok(false));
    assert_eq!(open().get("a").expect("get"), None);
    assert_eq!(store.file("a", "k1", now), Ok(Filing::Gone));
    assert_eq!(open().list().expect("list").len(), 1);
}

#[cfg(any(test, feature = "testing"))]
#[cfg_attr(not(test), allow(dead_code, unused_imports))]
pub mod tests {
    use super::*;

    /// A token `id` issued at `issued_ms`, ending 1 000 000 ms later, filing at most `max_hosts`.
    pub fn token(id: &str, issued_ms: u64, max_hosts: u32) -> Token {
        Token {
            id: id.to_string(),
            secret_sha256: "00".repeat(32),
            subject: SubjectValues {
                organization: "Acme".to_string(),
                organizational_unit: "Plant 7".to_string(),
                ..SubjectValues::default()
            },
            issued_ms,
            not_after_ms: issued_ms + 1_000_000,
            max_hosts,
            filed: Vec::new(),
        }
    }

    struct At(std::sync::atomic::AtomicU64);
    impl Clock for At {
        fn now_ms(&self) -> u64 {
            self.0.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    #[derive(Default)]
    struct Kept(std::sync::Mutex<Persisted>);
    impl EnrolmentTokenStore for Arc<Kept> {
        fn list(&self) -> Result<Vec<Token>, String> {
            Ok(self.0.lock().expect("lock").tokens.clone())
        }
        fn get(&self, id: &str) -> Result<Option<Token>, String> {
            Ok(self.list()?.into_iter().find(|token| token.id == id))
        }
        fn insert(&self, token: &Token) -> Result<(), String> {
            self.0.lock().expect("lock").tokens.push(token.clone());
            Ok(())
        }
        fn remove(&self, id: &str) -> Result<bool, String> {
            let tokens = &mut self.0.lock().expect("lock").tokens;
            let before = tokens.len();
            tokens.retain(|token| token.id != id);
            Ok(tokens.len() < before)
        }
        fn file(&self, id: &str, key: &str, now_ms: u64) -> Result<Filing, String> {
            Ok(file_in(
                &mut self.0.lock().expect("lock").tokens,
                id,
                key,
                now_ms,
            ))
        }
        fn unfile(&self, id: &str, key: &str) -> Result<(), String> {
            for token in &mut self.0.lock().expect("lock").tokens {
                if token.id == id {
                    token.filed.retain(|filed| filed != key);
                }
            }
            Ok(())
        }
    }

    fn admit(tokens: &EnrolmentTokens, authorization: Option<&[u8]>) -> Option<Admitted> {
        tokens.admit(authorization).expect("the store reads")
    }

    /// The system's secrets, as the Server draws them.
    pub fn secrets() -> Arc<dyn TokenSecrets> {
        Arc::new(crate::trust::token_secrets::SystemSecrets)
    }

    fn subject() -> Subject {
        Subject {
            organization: Some("Acme".to_string()),
            organizational_unit: Some("Plant 7".to_string()),
            ..Subject::default()
        }
    }

    fn authorization(token: &str) -> Vec<u8> {
        format!("Bearer {token}").into_bytes()
    }

    /// The fixed example of a token has the form the Server reads: its id and its secret of 12
    /// and 32 bytes (DEV-client-server-own-repositories §16).
    /// Verifies: DEV-client-server-own-repositories, SEC-enrolment-bootstrap-or-token
    #[test]
    fn the_fixed_example_of_a_token_reads_as_its_id_and_secret() {
        let example = include_str!("../../../fleet-protocol/examples/enrolment-token.txt");
        let (id, secret) = bearer(&authorization(example)).expect("the example reads");
        assert_eq!(id, "ZXhhbXBsZSBpZCEh");
        assert_eq!(secret.as_slice(), b"a secret made for the example...");
    }

    /// A token is `ofe1.<id>.<secret>` of 12 and 32 random bytes; it admits while it has not
    /// ended, by its secret alone; the store keeps the hash of its secret and never the secret.
    /// Verifies: SEC-enrolment-bootstrap-or-token
    #[test]
    fn a_token_admits_by_its_secret_and_is_kept_as_a_hash() {
        let clock = Arc::new(At(1_000.into()));
        let kept = Arc::new(Kept::default());
        let tokens = EnrolmentTokens::open_on(clock.clone(), secrets(), Box::new(kept.clone()))
            .expect("open");
        let issued = tokens.issue(&subject(), None, None).expect("issue");
        let parts: Vec<&str> = issued.token.split('.').collect();
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[0], PREFIX);
        assert_eq!(parts[1], issued.id);
        assert_eq!(parts[1].len(), 16);
        assert_eq!(parts[2].len(), 43);
        assert_eq!(issued.not_after_ms, 1_000 + 10 * DAY_MS);
        assert_eq!(issued.max_hosts, 1);

        let admitted = admit(&tokens, Some(&authorization(&issued.token))).expect("admitted");
        assert_eq!(admitted.id, issued.id);
        assert_eq!(admitted.subject.organization, "Acme");
        assert_eq!(admitted.subject.organizational_unit, "Plant 7");
        assert!(admit(
            &tokens,
            Some(format!("bearer  {}", issued.token.as_str()).as_bytes())
        )
        .is_some());

        let stored = serde_json::to_string(&*kept.0.lock().expect("lock")).expect("json");
        assert!(!stored.contains(parts[2]), "{stored}");
        let secret = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(parts[2])
            .expect("secret");
        assert!(
            stored.contains(&hex::encode(Sha256::digest(&secret))),
            "{stored}"
        );

        // A wrong secret, an unknown id, another form or none at all admits nothing.
        let other = encode(&[7u8; SECRET_BYTES]);
        let unknown = encode(&[9u8; ID_BYTES]);
        for refused in [
            format!("{PREFIX}.{}.{other}", issued.id),
            format!("{PREFIX}.{unknown}.{}", parts[2]),
            format!("ofe2.{}.{}", issued.id, parts[2]),
            format!("{PREFIX}.{}.{}.x", issued.id, parts[2]),
            format!("{PREFIX}.{}", issued.id),
        ] {
            assert!(
                admit(&tokens, Some(&authorization(&refused))).is_none(),
                "{refused}"
            );
        }
        assert!(admit(
            &tokens,
            Some(format!("Basic {}", issued.token.as_str()).as_bytes())
        )
        .is_none());
        assert!(admit(&tokens, None).is_none());

        // An ended token admits nothing.
        clock
            .0
            .store(issued.not_after_ms, std::sync::atomic::Ordering::SeqCst);
        assert!(admit(&tokens, Some(&authorization(&issued.token))).is_none());
        assert!(tokens.valid(&issued.id).expect("read").is_none());
    }

    /// An `Authorization` value longer than 256 bytes is not read, however it ends.
    /// Verifies: SEC-enrolment-bootstrap-or-token, Q-2
    #[test]
    fn a_header_past_256_bytes_is_not_read() {
        let tokens = EnrolmentTokens::open_on(
            Arc::new(At(1_000.into())),
            secrets(),
            Box::new(Arc::new(Kept::default())),
        )
        .expect("open");
        let issued = tokens.issue(&subject(), None, None).expect("issue");
        let mut long = format!("Bearer {}", issued.token.as_str());
        long.push_str(&" ".repeat(MAX_HEADER_BYTES - long.len()));
        assert!(admit(&tokens, Some(long.as_bytes())).is_some());
        long.push(' ');
        assert!(admit(&tokens, Some(long.as_bytes())).is_none());
    }

    /// A subject that breaks the rules of a bootstrap certificate's is refused, naming the field,
    /// and nothing is kept.
    /// Verifies: SEC-enrolment-bootstrap-or-token
    #[test]
    fn a_subject_without_organization_is_refused() {
        let kept = Arc::new(Kept::default());
        let tokens = EnrolmentTokens::open_on(
            Arc::new(At(1_000.into())),
            secrets(),
            Box::new(kept.clone()),
        )
        .expect("open");
        let refused = tokens
            .issue(
                &Subject {
                    organization: None,
                    ..subject()
                },
                None,
                None,
            )
            .expect_err("refused");
        assert!(
            matches!(&refused, IssueError::Invalid(e) if e.contains("subject.organization")),
            "{refused:?}"
        );
        assert!(kept.0.lock().expect("lock").tokens.is_empty());
    }

    /// A token withdrawn is gone from the store and admits nothing.
    /// Verifies: SEC-enrolment-bootstrap-or-token
    #[test]
    fn a_withdrawn_token_admits_nothing() {
        let kept = Arc::new(Kept::default());
        let tokens = EnrolmentTokens::open_on(
            Arc::new(At(1_000.into())),
            secrets(),
            Box::new(kept.clone()),
        )
        .expect("open");
        let issued = tokens.issue(&subject(), Some(1), Some(2)).expect("issue");
        assert_eq!(issued.max_hosts, 2);
        tokens.withdraw(&issued.id).expect("withdraw");
        assert!(admit(&tokens, Some(&authorization(&issued.token))).is_none());
        assert!(kept.0.lock().expect("lock").tokens.is_empty());
    }
}
