//! Artifact bytes in one bucket of an S3-compatible object store (SRV-state-stores-contract-pair): the second adapter
//! behind [`BlobStore`](crate::domain::blobs::BlobStore), beside the filesystem's.
//!
//! The port is synchronous and `object_store` is not, so the adapter bridges inside itself
//! (SRV-state-stores-contract-pair §13) through a [`Bridge`]: a small Tokio runtime of its own, onto which every
//! operation is spawned while the calling thread waits on a plain channel. The callers stay as they
//! are — the upload and the download stream run on blocking threads, the rest on whatever thread
//! calls.

use std::collections::{BTreeMap, HashSet};
use std::io::Read;
use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use axum::body::Bytes;
use futures_util::{StreamExt as _, TryStreamExt as _};
use object_store::aws::{AmazonS3, AmazonS3Builder, AmazonS3ConfigKey};
use object_store::client::{HttpClient, HttpConnector};
use object_store::path::Path as Key;
use object_store::{
    BackoffConfig, ClientConfigKey, ClientOptions, ObjectStore, ObjectStoreExt as _, PutPayload,
    RetryConfig,
};
use sha2::{Digest, Sha256};

use crate::domain::blobs::{is_hash, BlobStore};
use crate::stores::bridge::Bridge;
use crate::stores::sections::S3BlobsConfig;

/// The bytes of one part of a multipart upload. S3 takes no part below 5 MiB but the last, so an
/// upload holds this much in memory while it is streamed.
const PART_SIZE: usize = 8 * 1024 * 1024;

/// The only `AWS_*` variables the Server reads (SRV-state-stores-contract-pair §18): those of its platform's
/// workload identity, each with the setting it feeds. None of them names an endpoint, a bucket, a
/// region or whether plaintext is allowed.
const WORKLOAD_IDENTITY: [(&str, AmazonS3ConfigKey); 5] = [
    (
        "AWS_WEB_IDENTITY_TOKEN_FILE",
        AmazonS3ConfigKey::WebIdentityTokenFile,
    ),
    ("AWS_ROLE_ARN", AmazonS3ConfigKey::RoleArn),
    (
        "AWS_CONTAINER_CREDENTIALS_RELATIVE_URI",
        AmazonS3ConfigKey::ContainerCredentialsRelativeUri,
    ),
    (
        "AWS_CONTAINER_CREDENTIALS_FULL_URI",
        AmazonS3ConfigKey::ContainerCredentialsFullUri,
    ),
    // EKS Pod Identity: the token that goes with the full URI above.
    (
        "AWS_CONTAINER_AUTHORIZATION_TOKEN_FILE",
        AmazonS3ConfigKey::ContainerAuthorizationTokenFile,
    ),
];

/// How long an S3 request may wait (SRV-state-stores-contract-pair §17), so a store that stops answering fails the
/// one call that needs it instead of holding it — and whatever lock its caller holds — forever.
#[derive(Clone, Copy, Debug)]
struct Limits {
    /// A connection, TLS included.
    connect: Duration,
    /// Silence: from the request until its answer begins — the upload of one part included —
    /// and then between two pieces of the answer, so a download of any size runs as long as
    /// bytes keep coming.
    silence: Duration,
    /// Retries of a request that failed or fell silent, and how long after the first attempt
    /// one may still start.
    retries: usize,
    retry_for: Duration,
}

/// The limits the Server runs with: a stalled store fails a call within about two minutes at
/// most — the last retry's silence after `retry_for` — and a single silent request within 30
/// seconds.
const LIMITS: Limits = Limits {
    connect: Duration::from_secs(10),
    silence: Duration::from_secs(30),
    retries: 2,
    retry_for: Duration::from_secs(60),
};

/// The largest object one copy in the bucket moves, as S3 bounds `CopyObject`: what a staged upload
/// is placed under its name with, so no larger artifact can be stored.
pub(crate) const LARGEST_COPY: u64 = 5 * 1024 * 1024 * 1024;

/// The longest a call to the store may take under [`LIMITS`]: a retry started at the end of
/// `retry_for`, its connection, and its silence.
pub(crate) const LONGEST_CALL: Duration = Duration::from_secs(
    LIMITS.retry_for.as_secs() + LIMITS.connect.as_secs() + LIMITS.silence.as_secs(),
);

/// Whose uploads a store's staging keys are
/// (SRV-state-stores-contract-pair §16): `<prefix>staging/<lease>/<random>`.
#[derive(Clone)]
pub enum Uploader {
    /// The one Server on the filesystem record store, which holds no lease: `<lease>` is `fs`.
    Alone,
    /// An instance on PostgreSQL: `<lease>` is the lease it holds when the upload starts. While it
    /// holds none it takes no upload, as its planes are closed then.
    Lease(crate::domain::lease::Held),
}

/// The leases that are live, as the database answers at the moment of the call.
pub type LiveLeases = Arc<dyn Fn() -> Result<HashSet<String>, String> + Send + Sync>;

/// One object per blob at `<prefix>blobs/<sha256>`, an upload in progress at
/// `<prefix>staging/<lease>/<random>`, and no key outside `<prefix>` (SRV-state-stores-contract-pair §16).
#[derive(Clone)]
pub struct S3BlobStore {
    store: Arc<AmazonS3>,
    bucket: String,
    /// Empty, or ending in `/` ([`S3BlobsConfig`] checks it).
    prefix: String,
    bridge: Arc<Bridge>,
    /// Set once, and shared by every clone: an instance on PostgreSQL opens the store before it
    /// takes its lease and names the lease afterwards, and takes no upload until then.
    uploader: Arc<OnceLock<Uploader>>,
    /// The leases that are live, for the cleanup every sweep runs
    /// ([`BlobStore::clean_staging`]); `None` with the filesystem record store, whose one Server
    /// cleans up at startup alone, as every upload in progress is its own.
    live: Option<LiveLeases>,
    /// Called once an upload is staged and before it is copied to its blob's key: where a test
    /// holds an upload in progress.
    #[cfg(test)]
    staged: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl S3BlobStore {
    /// Connects to the bucket `config` names and checks that it can be listed. Nothing is created:
    /// a bucket that does not exist fails here, naming it (SRV-state-stores-contract-pair §16).
    ///
    /// # Errors
    /// Returns an error naming the key when the secret or the CA file cannot be read, and naming
    /// the bucket when it does not exist or cannot be listed.
    pub fn open(config: &S3BlobsConfig) -> Result<Self, String> {
        Self::open_within(config, LIMITS)
    }

    /// [`open`](Self::open) with `limits` rather than [`LIMITS`]: what the tests of a store that
    /// stops answering wait for.
    fn open_within(config: &S3BlobsConfig, limits: Limits) -> Result<Self, String> {
        let builder = builder(config, &|name| std::env::var(name).ok(), limits)?;
        let store = builder
            .build()
            .map_err(|e| format!("[blobs.s3]: cannot build the S3 client: {e}"))?;
        let s3 = S3BlobStore {
            store: Arc::new(store),
            bucket: config.bucket.clone(),
            prefix: config.prefix.clone(),
            bridge: Arc::new(Bridge::new("blobs-s3")?),
            uploader: Arc::new(OnceLock::from(Uploader::Alone)),
            live: None,
            #[cfg(test)]
            staged: None,
        };
        let root = s3.root();
        let store = s3.store.clone();
        s3.bridge
            .run(async move { store.list_with_delimiter(root.as_ref()).await })
            .map_err(|e| {
                format!(
                    "[blobs.s3] bucket {}: it does not exist or cannot be listed: {e}",
                    s3.bucket
                )
            })?;
        tracing::info!(
            endpoint = %config.endpoint,
            bucket = %s3.bucket,
            prefix = %s3.prefix,
            "keeping the package artifacts in an S3 bucket"
        );
        Ok(s3)
    }

    /// The store, its uploads staged under `uploader`'s lease.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn staged_by(mut self, uploader: Uploader) -> Self {
        self.uploader = Arc::new(OnceLock::from(uploader));
        self
    }

    /// The store, `staged` called once each upload is staged and before it is copied: where a
    /// test outside this module holds an upload in progress.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn holding_at_staged(mut self, staged: Arc<dyn Fn() + Send + Sync>) -> Self {
        self.staged = Some(staged);
        self
    }

    /// The store whose every sweep deletes the staging objects of the leases `live` does not name
    /// ([`BlobStore::clean_staging`]).
    #[must_use]
    pub fn with_live(mut self, live: LiveLeases) -> Self {
        self.live = Some(live);
        self
    }

    /// The store of an instance on PostgreSQL that holds no lease yet: it takes no upload until
    /// [`StagingCleanup::stage_under`] names the lease, and never stages one under `fs`.
    #[must_use]
    pub(crate) fn awaiting_a_lease(mut self) -> Self {
        self.uploader = Arc::new(OnceLock::new());
        self
    }

    /// Deletes the staging objects of every lease that is not live, and never those of a live one
    /// (SRV-state-stores-contract-pair §16): what a starting instance does, and
    /// one that takes over a lapsed lease. Answers how many it deleted.
    ///
    /// The keys are listed before `live` is asked. A key is written only under a lease its writer
    /// holds, so every key listed belongs to a lease that existed before the listing; one that is
    /// not live after it has lapsed or been released, and an instance id is never taken again. An
    /// instance starting meanwhile writes under a lease the listing did not see. Asking first would
    /// delete the upload of an instance that took its lease between the question and the listing.
    ///
    /// # Errors
    /// Returns an error when the staging keys cannot be listed or deleted, or `live` fails.
    pub fn clean_staging_with(
        &self,
        live: &dyn Fn() -> Result<HashSet<String>, String>,
    ) -> Result<usize, String> {
        let store = self.store.clone();
        let staging = Key::from(format!("{}staging", self.prefix).as_str());
        let staged = self
            .bridge
            .run(async move { store.list(Some(&staging)).try_collect::<Vec<_>>().await })
            .map_err(|e| format!("cannot list bucket {}: {e}", self.bucket))?;
        if staged.is_empty() {
            return Ok(0);
        }
        let live = live()?;
        let mut deleted = 0;
        for object in staged {
            let key = object.location.to_string();
            let lease = key
                .strip_prefix(&format!("{}staging/", self.prefix))
                .and_then(|rest| rest.split_once('/'))
                .map(|(lease, _)| lease);
            if lease.is_some_and(|lease| live.contains(lease)) {
                continue;
            }
            self.delete_key(object.location)?;
            deleted += 1;
        }
        if deleted > 0 {
            tracing::info!(
                bucket = %self.bucket,
                deleted,
                "deleted the staging objects of uploads whose lease is no longer live"
            );
        }
        Ok(deleted)
    }

    /// `<prefix>` as a key, `None` for the whole bucket.
    fn root(&self) -> Option<Key> {
        let prefix = self.prefix.trim_end_matches('/');
        (!prefix.is_empty()).then(|| Key::from(prefix))
    }

    fn blob_key(&self, sha256: &str) -> Result<Key, String> {
        if !is_hash(sha256) {
            return Err(format!("{sha256:?} is not the SHA-256 of a blob"));
        }
        Key::parse(format!("{}blobs/{sha256}", self.prefix)).map_err(|e| e.to_string())
    }

    fn staging_key(&self) -> Result<Key, String> {
        let lease =
            match self.uploader.get() {
                Some(Uploader::Alone) => "fs".to_string(),
                Some(Uploader::Lease(held)) => held.borrow().clone().ok_or_else(|| {
                    "this instance holds no lease, so it takes no upload until it holds one again"
                        .to_string()
                })?,
                None => return Err(
                    "this instance holds no lease yet, so it takes no upload until it holds one"
                        .to_string(),
                ),
            };
        let mut random = [0u8; 16];
        ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut random)
            .map_err(|_| "no randomness for a staging key".to_string())?;
        Key::parse(format!(
            "{}staging/{lease}/{}",
            self.prefix,
            hex::encode(random)
        ))
        .map_err(|e| e.to_string())
    }

    /// What a key under `<prefix>` is: a blob, a staging object, or neither.
    fn classify(&self, key: &str) -> Kind {
        let Some(rest) = key.strip_prefix(&self.prefix) else {
            return Kind::Unknown;
        };
        if let Some(name) = rest.strip_prefix("blobs/") {
            if is_hash(name) {
                return Kind::Blob(name.to_string());
            }
        } else if rest.starts_with("staging/") {
            return Kind::Staging;
        }
        Kind::Unknown
    }

    fn delete_key(&self, key: Key) -> Result<(), String> {
        let store = self.store.clone();
        let named = key.to_string();
        match self.bridge.run(async move { store.delete(&key).await }) {
            Ok(()) | Err(object_store::Error::NotFound { .. }) => Ok(()),
            Err(e) => Err(format!(
                "cannot delete {named} in bucket {}: {e}",
                self.bucket
            )),
        }
    }

    /// Streams `bytes` into a multipart upload at `staging`, hashing them on the way, and answers
    /// their hash and size. A stream that fails aborts the upload, so nothing is left of it.
    fn stage(&self, staging: &Key, bytes: &mut dyn Read) -> Result<(String, u64), String> {
        let store = self.store.clone();
        let key = staging.clone();
        let mut upload = self
            .bridge
            .run(async move { store.put_multipart(&key).await })
            .map_err(|e| format!("cannot start an upload to bucket {}: {e}", self.bucket))?;
        let mut hasher = Sha256::new();
        let mut size = 0u64;
        let streamed = loop {
            let part = match read_part(bytes) {
                Ok(part) => part,
                Err(e) => break Err(format!("the upload failed: {e}")),
            };
            if part.is_empty() {
                break Ok(());
            }
            hasher.update(&part);
            size += part.len() as u64;
            let last = part.len() < PART_SIZE;
            let sent = upload.put_part(PutPayload::from(part));
            if let Err(e) = self.bridge.run(sent) {
                break Err(format!("cannot upload to bucket {}: {e}", self.bucket));
            }
            if last {
                break Ok(());
            }
        };
        let (upload, result) = match streamed {
            Ok(()) => {
                let (upload, completed) = self.bridge.run(async move {
                    let completed = upload.complete().await;
                    (upload, completed)
                });
                (
                    upload,
                    completed.map(|_| ()).map_err(|e| {
                        format!("cannot complete an upload to bucket {}: {e}", self.bucket)
                    }),
                )
            }
            Err(e) => (upload, Err(e)),
        };
        if result.is_err() {
            // Neither the parts nor the staging object outlive a failed stream.
            let mut upload = upload;
            let _ = self.bridge.run(async move { upload.abort().await });
        }
        result.map(|()| (hex::encode(hasher.finalize()), size))
    }
}

/// How the blob store's lock is held alone
/// (SRV-state-stores-contract-pair §14).
pub type HoldBlobs = Arc<dyn Fn() -> Result<crate::domain::blobs::BlobHold, String> + Send + Sync>;

/// The cleanup of the staging objects of leases that are no longer live, kept for an instance to
/// run again whenever it takes over a lapsed lease
/// (SRV-state-stores-contract-pair §16).
#[derive(Clone)]
pub struct StagingCleanup {
    store: S3BlobStore,
    live: LiveLeases,
    hold: HoldBlobs,
}

impl StagingCleanup {
    /// The cleanup of `store`'s staging objects, `live` naming the leases that are live, run while
    /// `hold` holds the blob store's lock alone.
    #[must_use]
    pub fn new(store: S3BlobStore, live: LiveLeases, hold: HoldBlobs) -> Self {
        StagingCleanup { store, live, hold }
    }

    /// Stages the store's uploads under the lease `held` from now on, on every clone of the store.
    /// Only the first call names it: an instance holds one lease handle for its whole run, and the
    /// lease it names may change behind it.
    pub fn stage_under(&self, held: crate::domain::lease::Held) {
        let _ = self.store.uploader.set(Uploader::Lease(held));
    }

    /// Runs it once, under the blob store's lock; answers how many staging objects it deleted.
    ///
    /// # Errors
    /// As [`S3BlobStore::clean_staging_with`], and when the lock is not had in time.
    pub fn run(&self) -> Result<usize, String> {
        let _hold = (self.hold)()?;
        self.store.clean_staging_with(&*self.live)
    }
}

/// A key under `<prefix>`, as [`S3BlobStore::classify`] reads it.
enum Kind {
    Blob(String),
    Staging,
    Unknown,
}

impl BlobStore for S3BlobStore {
    /// The upload goes to a staging key; once its hash is known it is copied to its blob's key
    /// unless that is stored already, and the staging object is deleted (SRV-state-stores-contract-pair §16). A
    /// stream that fails leaves no object under `blobs/`.
    fn put(&self, bytes: &mut dyn Read) -> Result<(String, u64), String> {
        let staging = self.staging_key()?;
        let (sha256, size) = self.stage(&staging, bytes)?;
        #[cfg(test)]
        if let Some(staged) = &self.staged {
            staged();
        }
        let copied = self.blob_key(&sha256).and_then(|blob| {
            if self.exists(&sha256)? {
                // The same bytes are stored already: once is enough.
                return Ok(());
            }
            let store = self.store.clone();
            let from = staging.clone();
            self.bridge
                .run(async move { store.copy(&from, &blob).await })
                .map_err(|e| format!("cannot store blob {sha256} in bucket {}: {e}", self.bucket))
        });
        let removed = self.delete_key(staging);
        copied?;
        if let Err(e) = removed {
            // The blob is stored, and the staging object is a stray. The cleanup deletes it once
            // this lease is no longer live, with the next sweep on any instance or when an
            // instance takes the lease over. It costs storage only until then: no Package entry
            // names it, and the store's listing passes over it.
            tracing::warn!(error = %e, "cannot delete an upload's staging object");
        }
        Ok((sha256, size))
    }

    fn get(&self, sha256: &str, from: u64) -> Result<Box<dyn Read + Send>, String> {
        let key = self.blob_key(sha256)?;
        let store = self.store.clone();
        // A read from an offset asks the bucket for that range alone: a resumed download fetches
        // only what it lacks (PKG-resume-bound-counts-waits §5).
        let options = object_store::GetOptions {
            range: (from > 0).then_some(object_store::GetRange::Offset(from)),
            ..Default::default()
        };
        let result = self
            .bridge
            .run(async move { store.get_opts(&key, options).await })
            .map_err(|e| format!("cannot read blob {sha256} from bucket {}: {e}", self.bucket))?;
        Ok(Box::new(ObjectReader {
            stream: Some(result.into_stream()),
            current: Bytes::new(),
            bridge: self.bridge.clone(),
        }))
    }

    fn exists(&self, sha256: &str) -> Result<bool, String> {
        let Ok(key) = self.blob_key(sha256) else {
            return Ok(false);
        };
        let store = self.store.clone();
        match self.bridge.run(async move { store.head(&key).await }) {
            Ok(_) => Ok(true),
            Err(object_store::Error::NotFound { .. }) => Ok(false),
            Err(e) => Err(format!(
                "cannot ask bucket {} for blob {sha256}: {e}",
                self.bucket
            )),
        }
    }

    fn delete(&self, sha256: &str) -> Result<(), String> {
        self.delete_key(self.blob_key(sha256)?)
    }

    /// The staging objects of every lease that is not live, with PostgreSQL; nothing with the
    /// filesystem record store, whose one Server cleans up at startup.
    fn clean_staging(&self) -> Result<usize, String> {
        match &self.live {
            Some(live) => self.clean_staging_with(&**live),
            None => Ok(0),
        }
    }

    /// Every blob with its size, from the listing alone: nothing is downloaded (SRV-state-stores-contract-pair §16).
    /// A staging object is passed over, as it may be an upload another instance is still writing
    /// ([`clean_staging_with`](S3BlobStore::clean_staging_with) deletes those of leases that are
    /// not live);
    /// any other key under `<prefix>` fails, naming it.
    fn list(&self) -> Result<Vec<(String, u64)>, String> {
        let store = self.store.clone();
        let root = self.root();
        let objects = self
            .bridge
            .run(async move { store.list(root.as_ref()).try_collect::<Vec<_>>().await })
            .map_err(|e| format!("cannot list bucket {}: {e}", self.bucket))?;
        let mut blobs = BTreeMap::new();
        for object in objects {
            let key = object.location.to_string();
            match self.classify(&key) {
                Kind::Blob(sha256) => {
                    blobs.insert(sha256, object.size);
                }
                Kind::Staging => {}
                Kind::Unknown => {
                    return Err(format!(
                        "{key} in bucket {} is not part of the store's layout — the Server keeps \
                         only <prefix>blobs/<sha256> and <prefix>staging/ under [blobs.s3] prefix \
                         {:?}; move it out of the prefix",
                        self.bucket, self.prefix
                    ))
                }
            }
        }
        Ok(blobs.into_iter().collect())
    }
}

/// Fills one part: up to [`PART_SIZE`] bytes, fewer only at the end of the stream.
fn read_part(bytes: &mut dyn Read) -> std::io::Result<Vec<u8>> {
    let mut part = vec![0u8; PART_SIZE];
    let mut filled = 0;
    while filled < PART_SIZE {
        match bytes.read(&mut part[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    part.truncate(filled);
    Ok(part)
}

/// An object's bytes as the port hands them out: each chunk of the response fetched on the
/// adapter's runtime when the reader asks for it.
struct ObjectReader {
    stream: Option<futures_util::stream::BoxStream<'static, object_store::Result<Bytes>>>,
    current: Bytes,
    bridge: Arc<Bridge>,
}

impl Read for ObjectReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        while self.current.is_empty() {
            let Some(mut stream) = self.stream.take() else {
                return Ok(0);
            };
            let (stream, next) = self.bridge.run(async move {
                let next = stream.next().await;
                (stream, next)
            });
            match next {
                None => return Ok(0),
                Some(Ok(chunk)) => {
                    self.current = chunk;
                    self.stream = Some(stream);
                }
                Some(Err(e)) => return Err(std::io::Error::other(e)),
            }
        }
        let n = buf.len().min(self.current.len());
        buf[..n].copy_from_slice(&self.current.split_to(n));
        Ok(n)
    }
}

/// The S3 client for `config`, with the credentials of SRV-state-stores-contract-pair §18 and the HTTP client of
/// SRV-state-stores-contract-pair §17. `variable` reads the environment, and is asked for the names of
/// [`WORKLOAD_IDENTITY`] alone.
fn builder(
    config: &S3BlobsConfig,
    variable: &dyn Fn(&str) -> Option<String>,
    limits: Limits,
) -> Result<AmazonS3Builder, String> {
    let mut builder = AmazonS3Builder::new()
        .with_endpoint(config.endpoint.clone())
        .with_bucket_name(config.bucket.clone())
        .with_region(config.region.clone())
        .with_allow_http(config.allows_http())
        .with_retry(RetryConfig {
            backoff: BackoffConfig::default(),
            max_retries: limits.retries,
            retry_timeout: limits.retry_for,
        })
        .with_http_connector(TlsConnector::new(config.ca_file.as_deref(), limits)?);
    match (&config.access_key_id, &config.secret_access_key_file) {
        (Some(key_id), Some(file)) => {
            let secret = crate::trust::sections::read_secret_file(
                "[blobs.s3] secret_access_key_file",
                file,
            )?;
            // `object_store` takes the key as its own `String`: the copy is made at this call, and
            // the one read is wiped when it is dropped (SEC-client-secrets-kept-close §3
            // and §4).
            builder = builder
                .with_access_key_id(key_id.clone())
                .with_secret_access_key(secret.as_str());
        }
        _ => {
            for (name, key) in WORKLOAD_IDENTITY {
                if let Some(value) = variable(name) {
                    builder = builder.with_config(key, value);
                }
            }
        }
    }
    Ok(builder)
}

/// The HTTP client `object_store` is handed: the project's TLS 1.3, *ring*-only configuration with
/// the public roots and the optional `ca_file` root (SRV-state-stores-contract-pair §17). Plaintext only where the
/// client's own options allow it: the loopback endpoint `[blobs.s3]` checked, and the platform's
/// credential endpoints on their link-local addresses. No proxy and no other setting is taken from
/// the environment.
///
/// The client is built here, so `object_store`'s own timeouts in its `ClientOptions` never reach
/// it: the timeouts of [`Limits`] are set on it instead.
#[derive(Debug)]
struct TlsConnector {
    tls: rustls::ClientConfig,
    limits: Limits,
}

impl TlsConnector {
    fn new(ca_file: Option<&Path>, limits: Limits) -> Result<Self, String> {
        let mut roots = rustls::RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        };
        if let Some(path) = ca_file {
            let pem = std::fs::read(path)
                .map_err(|e| format!("[blobs.s3] ca_file {}: {e}", path.display()))?;
            for certificate in hivevm_tls::certificates(&pem)
                .map_err(|e| crate::trust::error::with_causes(&e))
                .map_err(|e| format!("[blobs.s3] ca_file {}: {e}", path.display()))?
            {
                roots
                    .add(certificate)
                    .map_err(|e| format!("[blobs.s3] ca_file {}: {e}", path.display()))?;
            }
        }
        let tls = hivevm_tls::client_builder()
            .with_root_certificates(roots)
            .with_no_client_auth();
        Ok(TlsConnector { tls, limits })
    }
}

impl HttpConnector for TlsConnector {
    fn connect(&self, options: &ClientOptions) -> object_store::Result<HttpClient> {
        let allow_http = options
            .get_config_value(&ClientConfigKey::AllowHttp)
            .is_some_and(|value| value == "true");
        let client = reqwest::Client::builder()
            .use_preconfigured_tls(self.tls.clone())
            .https_only(!allow_http)
            .no_proxy()
            // A compressed response would not be the bytes its `Content-Length` counts.
            .no_gzip()
            .connect_timeout(self.limits.connect)
            // reqwest's read timeout runs from the request until its answer begins and then
            // again between two chunks of the answer.
            .read_timeout(self.limits.silence)
            .build()
            .map_err(|e| object_store::Error::Generic {
                store: "S3",
                source: Box::new(e),
            })?;
        Ok(HttpClient::new(client))
    }
}

/// Copies what the bucket lacks from `data_dir/blobs/` (SRV-state-stores-contract-pair §19): every blob of
/// `referenced` that `store` does not hold and `dir` does, hashed again on the way — a file whose
/// content does not match its name fails, naming it — and uploaded as `put` does. Each is logged.
/// `dir` is only read: removing it is the operator's. Answers how many it uploaded.
///
/// # Errors
/// Returns an error naming the file when it cannot be read or does not match its name, or when
/// the upload fails.
pub fn copy_from_filesystem<'a>(
    dir: &Path,
    referenced: impl IntoIterator<Item = &'a str>,
    store: &dyn BlobStore,
) -> Result<usize, String> {
    let mut uploaded = 0;
    for sha256 in referenced {
        let path = dir.join(sha256);
        if !is_hash(sha256) || !path.is_file() || store.exists(sha256)? {
            // Not there to copy: the package store names the entry whose blob is missing.
            continue;
        }
        let mut file = std::fs::File::open(&path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            match file.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => hasher.update(&buf[..n]),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
            }
        }
        if hex::encode(hasher.finalize()) != sha256 {
            return Err(format!(
                "{} does not match its name — the blob is corrupt; restore it from a backup or \
                 upload the artifact again",
                path.display()
            ));
        }
        let mut file = std::fs::File::open(&path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let (stored, size) = store
            .put(&mut file)
            .map_err(|e| format!("cannot copy {} into the bucket: {e}", path.display()))?;
        if stored != sha256 {
            return Err(format!(
                "{} changed while it was copied into the bucket — stop whatever writes to it and \
                 start the Server again",
                path.display()
            ));
        }
        tracing::info!(
            blob = %sha256,
            bytes = size,
            "copied an artifact from {} into the bucket; the file is left in place",
            dir.display()
        );
        uploaded += 1;
    }
    Ok(uploaded)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::config::BlobsConfig;
    use crate::domain::packages::{PackageId, PackageStore, Platform};
    use crate::stores::fs::FsBlobStore;

    /// The store the S3 tests run against (SRV-state-stores-contract-pair §20), under a prefix of its own so that
    /// tests running at once never see each other's keys; `None`, said aloud, where none is named.
    pub(crate) fn named_store() -> Option<S3BlobsConfig> {
        let variable = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
        let (Some(endpoint), Some(bucket)) = (
            variable("FLEET_TEST_S3_ENDPOINT"),
            variable("FLEET_TEST_S3_BUCKET"),
        ) else {
            eprintln!(
                "skipped: no S3 store is named — set FLEET_TEST_S3_ENDPOINT, \
                 FLEET_TEST_S3_BUCKET, FLEET_TEST_S3_ACCESS_KEY_ID and \
                 FLEET_TEST_S3_SECRET_ACCESS_KEY_FILE to run the S3 store's tests"
            );
            return None;
        };
        let mut random = [0u8; 8];
        ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut random)
            .expect("random");
        Some(S3BlobsConfig {
            endpoint,
            bucket,
            region: variable("FLEET_TEST_S3_REGION").unwrap_or_else(|| "us-east-1".to_string()),
            prefix: format!("test-{}/", hex::encode(random)),
            ca_file: variable("FLEET_TEST_S3_CA_FILE").map(Into::into),
            access_key_id: variable("FLEET_TEST_S3_ACCESS_KEY_ID"),
            secret_access_key_file: variable("FLEET_TEST_S3_SECRET_ACCESS_KEY_FILE")
                .map(Into::into),
        })
    }

    /// The same settings again — a second Server start on the same prefix.
    pub(crate) fn again(config: &S3BlobsConfig) -> S3BlobsConfig {
        S3BlobsConfig {
            endpoint: config.endpoint.clone(),
            bucket: config.bucket.clone(),
            region: config.region.clone(),
            prefix: config.prefix.clone(),
            ca_file: config.ca_file.clone(),
            access_key_id: config.access_key_id.clone(),
            secret_access_key_file: config.secret_access_key_file.clone(),
        }
    }

    /// Writes an object at `key` under the store's prefix, past the port — what another writer, or
    /// an interrupted upload, would leave.
    fn plant(store: &S3BlobStore, key: &str) {
        let key = Key::parse(format!("{}{key}", store.prefix)).expect("key");
        let raw = store.store.clone();
        store
            .bridge
            .run(async move { raw.put(&key, PutPayload::from_static(b"x")).await })
            .expect("plant");
    }

    /// Every key under the store's prefix, past the port.
    pub(crate) fn keys(store: &S3BlobStore) -> Vec<String> {
        let raw = store.store.clone();
        let root = store.root();
        let mut keys: Vec<String> = store
            .bridge
            .run(async move { raw.list(root.as_ref()).try_collect::<Vec<_>>().await })
            .expect("list")
            .into_iter()
            .map(|object| object.location.to_string())
            .collect();
        keys.sort();
        keys
    }

    /// Leaves the bucket as the test found it.
    pub(crate) fn clear(store: &S3BlobStore) {
        for key in keys(store) {
            store.delete_key(Key::from(key)).expect("clear");
        }
    }

    fn sha256(bytes: &[u8]) -> String {
        hex::encode(Sha256::digest(bytes))
    }

    fn read_all(mut bytes: Box<dyn Read + Send>) -> Vec<u8> {
        let mut read = Vec::new();
        bytes.read_to_end(&mut read).expect("read");
        read
    }

    /// A stream that yields some bytes and then fails, as a cut-off upload does.
    struct CutOff(usize);

    impl Read for CutOff {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.0 == 0 {
                return Err(std::io::Error::other("cut off"));
            }
            let n = buf.len().min(self.0);
            buf[..n].fill(1);
            self.0 -= n;
            Ok(n)
        }
    }

    /// The blob port's contract, which every store keeps (SRV-state-stores-contract-pair §13): identical bytes are
    /// one blob named by their hash; what was stored reads back, an upload of several parts and an
    /// empty one included; `list` names every blob with its size; deleting an absent blob is no
    /// error; and a stream that fails stores nothing.
    fn contract(store: &dyn BlobStore) {
        assert_eq!(store.list().expect("list"), Vec::new(), "starts empty");
        let (artifact, size) = store.put(&mut &b"artifact"[..]).expect("put");
        let (again, _) = store.put(&mut &b"artifact"[..]).expect("put again");
        assert_eq!((artifact.as_str(), size), (sha256(b"artifact").as_str(), 8));
        assert_eq!(again, artifact, "identical bytes are one blob");
        let large: Vec<u8> = (0..PART_SIZE + 4321).map(|i| (i % 251) as u8).collect();
        let (parts, large_size) = store.put(&mut large.as_slice()).expect("put large");
        assert_eq!(
            (parts.clone(), large_size),
            (sha256(&large), large.len() as u64)
        );
        let (empty, empty_size) = store.put(&mut &b""[..]).expect("put empty");
        assert_eq!((empty.clone(), empty_size), (sha256(b""), 0));

        let mut expected = vec![
            (artifact.clone(), 8),
            (parts.clone(), large.len() as u64),
            (empty.clone(), 0),
        ];
        expected.sort();
        assert_eq!(store.list().expect("list"), expected);
        assert_eq!(read_all(store.get(&artifact, 0).expect("get")), b"artifact");
        assert!(read_all(store.get(&parts, 0).expect("get large")) == large);
        assert!(read_all(store.get(&empty, 0).expect("get empty")).is_empty());

        assert!(store.exists(&artifact).expect("exists"));
        store.delete(&artifact).expect("delete");
        assert!(!store.exists(&artifact).expect("exists"));
        assert!(store.get(&artifact, 0).is_err());
        store
            .delete(&artifact)
            .expect("deleting the absent is no error");
        assert!(store.get("../x", 0).is_err(), "only a hash names a blob");
        assert!(!store.exists("../x").expect("no hash, no blob"));

        assert!(store.put(&mut CutOff(PART_SIZE + 10)).is_err());
        assert!(store.put(&mut CutOff(10)).is_err());
        expected.retain(|(sha256, _)| *sha256 != artifact);
        assert_eq!(
            store.list().expect("list"),
            expected,
            "a failed stream stores nothing"
        );
    }

    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn the_blob_port_contract_holds_on_the_filesystem() {
        let dir = tempfile::tempdir().expect("tempdir");
        contract(&FsBlobStore::open(dir.path()).expect("open"));
        assert_eq!(
            std::fs::read_dir(dir.path().join("blobs"))
                .expect("dir")
                .count(),
            2,
            "no staging file is left"
        );
    }

    /// Run from inside a runtime's own thread, as the Server's handlers call the port: the bridge
    /// neither panics there nor waits on the runtime it blocks, and the store is dropped there too.
    /// Verifies: SRV-state-stores-contract-pair
    #[tokio::test(flavor = "current_thread")]
    async fn the_blob_port_contract_holds_on_s3() {
        let Some(config) = named_store() else { return };
        let store = S3BlobStore::open(&config).expect("open");
        contract(&store);
        assert!(
            keys(&store)
                .iter()
                .all(|key| key.starts_with(&format!("{}blobs/", config.prefix))),
            "no staging object is left: {:?}",
            keys(&store)
        );
        clear(&store);
    }

    /// A blob reads from an offset: the rest of it and nothing before, across the parts of an
    /// upload of several, up to its last byte (PKG-resume-bound-counts-waits §5).
    fn reads_from_an_offset(store: &dyn BlobStore) {
        let large: Vec<u8> = (0..PART_SIZE + 4321).map(|i| (i % 251) as u8).collect();
        let (sha256, _) = store.put(&mut large.as_slice()).expect("put");
        for from in [1, 4000, PART_SIZE, large.len() - 1] {
            let rest = read_all(store.get(&sha256, from as u64).expect("get from an offset"));
            assert!(rest == large[from..], "from {from}: {} bytes", rest.len());
        }
    }

    /// Verifies: PKG-resume-bound-counts-waits
    #[test]
    fn a_blob_reads_from_an_offset_on_the_filesystem() {
        let dir = tempfile::tempdir().expect("tempdir");
        reads_from_an_offset(&FsBlobStore::open(dir.path()).expect("open"));
    }

    /// Run as the Server's handlers call the port, from inside a runtime's own thread.
    /// Verifies: PKG-resume-bound-counts-waits
    #[tokio::test(flavor = "current_thread")]
    async fn a_blob_reads_from_an_offset_on_s3() {
        let Some(config) = named_store() else { return };
        let store = S3BlobStore::open(&config).expect("open");
        reads_from_an_offset(&store);
        clear(&store);
    }

    /// A failed upload leaves nothing under `blobs/`; the listing passes a staging object over, and
    /// with the filesystem record store, which holds no lease, the cleanup at startup deletes every
    /// one; any other key under the prefix fails startup, naming the key (SRV-state-stores-contract-pair §16).
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn leftover_staging_objects_go_and_unknown_keys_fail_startup_on_s3() {
        let Some(config) = named_store() else { return };
        let store = S3BlobStore::open(&config).expect("open");
        assert!(store.put(&mut CutOff(10)).is_err());
        assert_eq!(
            keys(&store),
            Vec::<String>::new(),
            "a failed stream leaves nothing"
        );

        let (sha256, _) = store.put(&mut &b"artifact"[..]).expect("put");
        plant(&store, "staging/0123456789abcdef");
        plant(&store, "staging/fs/0123456789abcdef");
        let reopened = S3BlobStore::open(&again(&config)).expect("reopen");
        assert_eq!(reopened.list().expect("list"), vec![(sha256.clone(), 8)]);
        assert_eq!(keys(&store).len(), 3, "the listing deletes nothing");
        let none = || Ok(HashSet::new());
        assert_eq!(reopened.clean_staging_with(&none).expect("clean"), 2);
        assert_eq!(
            keys(&store),
            vec![format!("{}blobs/{sha256}", config.prefix)],
            "the staging objects are gone"
        );

        for stray in ["otelcol.bin", "blobs/not-a-hash", "blobs/nested/key"] {
            plant(&store, stray);
            let err = store.list().expect_err(stray);
            assert!(err.contains(&format!("{}{stray}", config.prefix)), "{err}");
            store
                .delete_key(Key::parse(format!("{}{stray}", config.prefix)).expect("key"))
                .expect("remove");
        }
        clear(&store);
    }

    /// A lease as an instance holds it.
    fn lease(id: &str) -> Uploader {
        Uploader::Lease(tokio::sync::watch::channel(Some(id.to_string())).1)
    }

    /// An upload in progress on instance A, staged under A's lease, survives B's start, whose
    /// cleanup deletes the staging objects of a lease that lapsed and keeps those of every live
    /// one; A's upload then completes. An instance that holds no lease takes no upload
    /// (SRV-state-stores-contract-pair §16).
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn the_cleanup_leaves_the_staging_objects_of_a_live_lease_and_deletes_a_lapsed_ones() {
        let Some(config) = named_store() else { return };
        let (staged, held_at) = std::sync::mpsc::channel();
        let (go, released) = std::sync::mpsc::channel::<()>();
        let released = std::sync::Mutex::new(released);
        let mut a = S3BlobStore::open(&config)
            .expect("open A")
            .staged_by(lease("lease-a"));
        a.staged = Some(Arc::new(move || {
            staged.send(()).expect("staged");
            released.lock().expect("lock").recv().expect("released");
        }));
        let uploading = std::thread::spawn({
            let a = a.clone();
            move || a.put(&mut &b"an artifact A uploads"[..])
        });
        held_at.recv().expect("A's upload is staged");
        let a_staged = keys(&a);
        assert_eq!(a_staged.len(), 1, "{a_staged:?}");
        assert!(
            a_staged[0].starts_with(&format!("{}staging/lease-a/", config.prefix)),
            "staged under A's lease: {a_staged:?}"
        );
        plant(&a, "staging/lease-lapsed/0123456789abcdef");

        let b = S3BlobStore::open(&again(&config))
            .expect("B starts")
            .staged_by(lease("lease-b"));
        let live = || {
            Ok(HashSet::from([
                "lease-a".to_string(),
                "lease-b".to_string(),
            ]))
        };
        assert_eq!(b.clean_staging_with(&live).expect("B's cleanup"), 1);
        assert_eq!(
            keys(&b),
            a_staged,
            "A's staging object survives, the lapsed one goes"
        );

        go.send(()).expect("go on");
        let (sha256, _) = uploading
            .join()
            .expect("A's upload")
            .expect("A's upload completes");
        assert_eq!(sha256, super::tests::sha256(b"an artifact A uploads"));
        assert_eq!(
            keys(&b),
            vec![format!("{}blobs/{sha256}", config.prefix)],
            "the blob is stored and its staging object gone"
        );

        let without = S3BlobStore::open(&again(&config))
            .expect("open")
            .staged_by(Uploader::Lease(tokio::sync::watch::channel(None).1));
        let err = without
            .put(&mut &b"x"[..])
            .expect_err("no lease, no upload");
        assert!(err.contains("holds no lease"), "{err}");
        clear(&b);
    }

    /// A staging object whose lease was released at an orderly shutdown goes with the next sweep
    /// on any instance, and once: two instances on one database and one bucket each delete a
    /// Package's entry at once, and each act's sweep runs. The second waits for the first's hold on
    /// the blob store's lock, so the staging object is deleted by the sweep that held the lock
    /// first, and each sweep deletes the blob its act let go (SRV-state-stores-contract-pair §13, §14 and §16). Which
    /// sweep found staging objects to delete is counted where it asks which leases are live, which
    /// a sweep does only once its listing found one.
    /// Verifies: SRV-state-stores-contract-pair, SRV-peer-is-host-or-certificate
    #[test]
    fn the_next_sweep_on_any_instance_deletes_a_released_leases_staging_object_once() {
        use crate::domain::packages::{PackageId, PackageStore, Platform};
        use crate::stores::postgres::testing::TestDatabase;
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let Some(config) = named_store() else { return };
        let released = "0b5e2f1c-9d4a-4e7b-8c3f-6a1d2e9b7c40";
        let leases = [
            "7c1d6a52-3f0e-4b8e-9a51-0d2c6e4f8a10",
            "3e8a4b61-2c7d-4f9e-8b15-9d0c7e6f5a21",
        ];
        // The first open applies the schema, whose table the leases below are rows of. Each
        // names this release, so the opens below take them for leases of instances beside them.
        drop(test.shared());
        let release = crate::stores::postgres::server_version();
        for lease in leases {
            test.sql(&format!(
                "INSERT INTO leases (instance_id, host, must_be_alone, taken_at, renewed_at, \
                 expires_at, release) VALUES ('{lease}', 'here', false, now(), now(), \
                 now() + interval '1 hour', '{release}')"
            ));
        }
        let bucket = S3BlobStore::open(&again(&config)).expect("open");
        // The sweep of A, once armed, stops where it asks which leases are live, holding the
        // blob store's lock, until it is let go.
        let armed = Arc::new(AtomicBool::new(false));
        let (listed, lists) = std::sync::mpsc::channel::<()>();
        let (go, goes) = std::sync::mpsc::channel::<()>();
        let (listed, goes) = (std::sync::Mutex::new(listed), std::sync::Mutex::new(goes));
        let pause: Arc<dyn Fn() + Send + Sync> = {
            let armed = armed.clone();
            Arc::new(move || {
                if armed.swap(false, Ordering::SeqCst) {
                    let _ = listed.lock().expect("listed").send(());
                    goes.lock().expect("go").recv().expect("go");
                }
            })
        };
        let instance = |lease: &str, pause: Arc<dyn Fn() + Send + Sync>| {
            let database = test.shared();
            let found = Arc::new(AtomicUsize::new(0));
            let live: LiveLeases = Arc::new({
                let (database, found) = (database.clone(), found.clone());
                move || {
                    found.fetch_add(1, Ordering::SeqCst);
                    pause();
                    database.live_leases()
                }
            });
            let store = S3BlobStore::open(&again(&config))
                .expect("open")
                .awaiting_a_lease()
                .with_live(live.clone());
            let cleanup = StagingCleanup::new(
                store.clone(),
                live,
                Arc::new({
                    let database = database.clone();
                    move || database.hold_blobs()
                }),
            );
            let (_named, held) = tokio::sync::watch::channel(Some(lease.to_string()));
            cleanup.stage_under(held);
            use crate::RecordStores as _;
            let records = crate::Records::Postgres(database);
            let packages = PackageStore::with_backend(
                records.packages().expect("the Packages"),
                Box::new(store),
                crate::clock::Elapsed::monotonic(),
            )
            .expect("open");
            (packages, found)
        };
        let (a, a_found) = instance(leases[0], pause);
        let (b, b_found) = instance(leases[1], Arc::new(|| {}));
        let linux = Platform::new("linux", "amd64").expect("platform");
        let (a_id, b_id) = (
            PackageId::new("otelcol", "1.0.0").expect("id"),
            PackageId::new("otelcol", "2.0.0").expect("id"),
        );
        for (store, id, bytes) in [
            (&a, &a_id, &b"an artifact A uploads"[..]),
            (&b, &b_id, &b"an artifact B uploads"[..]),
        ] {
            store.create(id).expect("create");
            store
                .put_entry(id, &linux, bytes.to_vec())
                .expect("an entry");
        }
        plant(&bucket, &format!("staging/{released}/0123456789abcdef"));
        plant(&bucket, &format!("staging/{released}/fedcba9876543210"));
        assert_eq!(keys(&bucket).len(), 4, "two blobs and two staging objects");
        a_found.store(0, Ordering::SeqCst);
        b_found.store(0, Ordering::SeqCst);
        armed.store(true, Ordering::SeqCst);

        let (a, b) = (Arc::new(a), Arc::new(b));
        let first = std::thread::spawn({
            let (a, a_id, linux) = (a.clone(), a_id.clone(), linux.clone());
            move || a.delete_entry(&a_id, &linux)
        });
        lists
            .recv_timeout(std::time::Duration::from_secs(120))
            .expect("A's sweep has listed the staging objects, holding the lock");
        let second = std::thread::spawn({
            let (b, b_id, linux) = (b.clone(), b_id.clone(), linux.clone());
            move || b.delete_entry(&b_id, &linux)
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while !(test.waits_for_the_blob_lock() || second.is_finished()) {
            assert!(
                std::time::Instant::now() < deadline,
                "B's sweep neither waits nor ends"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        go.send(()).expect("go on");
        assert_eq!(first.join().expect("A"), Ok(true));
        assert_eq!(second.join().expect("B"), Ok(true));
        assert_eq!(
            (
                a_found.load(Ordering::SeqCst),
                b_found.load(Ordering::SeqCst)
            ),
            (1, 0),
            "the staging objects were found, and deleted, by the sweep that had the lock first"
        );
        assert_eq!(
            keys(&bucket),
            Vec::<String>::new(),
            "each sweep deleted its act's blob, and the staging objects are gone"
        );
        clear(&bucket);
    }

    /// Two instances whose staging cleanups, the ones each runs when it takes over a lapsed lease,
    /// run at once delete a staging object of a released lease once: the second waits for the
    /// first's hold on the blob store's lock and then finds nothing (SRV-state-stores-contract-pair §14 and §16).
    /// Verifies: SRV-state-stores-contract-pair, SRV-peer-is-host-or-certificate
    #[test]
    fn two_staging_cleanups_at_once_delete_a_released_leases_staging_object_once() {
        use crate::stores::postgres::testing::TestDatabase;
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let Some(config) = named_store() else { return };
        let released = "0b5e2f1c-9d4a-4e7b-8c3f-6a1d2e9b7c40";
        // One open of the test database: the holds below are sessions of their own on it, as
        // each instance's would be.
        let database = test.open();
        let bucket = S3BlobStore::open(&again(&config)).expect("open");
        plant(&bucket, &format!("staging/{released}/fedcba9876543210"));
        let (listed, lists) = std::sync::mpsc::channel();
        let (go, goes) = std::sync::mpsc::channel::<()>();
        let goes = std::sync::Mutex::new(goes);
        let (a_database, b_database) = (database.clone(), database);
        let a = StagingCleanup::new(
            bucket.clone(),
            Arc::new({
                let database = a_database.clone();
                move || {
                    let _ = listed.send(());
                    goes.lock().expect("go").recv().expect("go");
                    database.live_leases()
                }
            }),
            Arc::new({
                let database = a_database.clone();
                move || database.hold_blobs()
            }),
        );
        let b = StagingCleanup::new(
            bucket.clone(),
            Arc::new({
                let database = b_database.clone();
                move || database.live_leases()
            }),
            Arc::new(move || b_database.hold_blobs()),
        );
        let first = std::thread::spawn(move || a.run());
        lists.recv().expect("A has listed, holding the lock");
        let second = std::thread::spawn(move || b.run());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while !(test.waits_for_the_blob_lock() || second.is_finished()) {
            assert!(
                std::time::Instant::now() < deadline,
                "B neither waits nor ends"
            );
            std::thread::yield_now();
        }
        go.send(()).expect("go on");
        let deleted = (
            first.join().expect("A").expect("A cleans up"),
            second.join().expect("B").expect("B cleans up"),
        );
        assert_eq!(
            deleted,
            (1, 0),
            "deleted once, by the instance that had the lock first"
        );
        assert_eq!(keys(&bucket), Vec::<String>::new());
        clear(&bucket);
    }

    /// An instance on PostgreSQL opens the store before it takes its lease: until the lease is
    /// named it takes no upload, and never stages one under `fs`, which every instance's cleanup
    /// deletes on sight; once named, every clone of the store stages under it
    /// (SRV-state-stores-contract-pair §16).
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn a_store_opened_before_its_lease_takes_no_upload_until_the_lease_is_named() {
        let Some(config) = named_store() else { return };
        let store = S3BlobStore::open(&config).expect("open").awaiting_a_lease();
        let cleanup = StagingCleanup::new(
            store.clone(),
            Arc::new(|| Ok(HashSet::new())),
            Arc::new(|| Ok(crate::domain::blobs::BlobHold::none())),
        );
        let err = store.put(&mut &b"x"[..]).expect_err("no lease yet");
        assert!(err.contains("holds no lease yet"), "{err}");
        assert_eq!(keys(&store), Vec::<String>::new(), "nothing is staged");

        let (named, held) = tokio::sync::watch::channel(Some("lease-named".to_string()));
        cleanup.stage_under(held);
        let mut hold = store.clone();
        let (staged, at) = std::sync::mpsc::channel();
        let seen = store.clone();
        hold.staged = Some(Arc::new(move || {
            staged.send(keys(&seen)).expect("staged");
        }));
        let (sha256, _) = hold.put(&mut &b"x"[..]).expect("put under the lease");
        let staged = at.recv().expect("staged once");
        assert_eq!(staged.len(), 1, "{staged:?}");
        assert!(
            staged[0].starts_with(&format!("{}staging/lease-named/", config.prefix)),
            "staged under the lease named after the store opened: {staged:?}"
        );
        assert_eq!(
            keys(&store),
            vec![format!("{}blobs/{sha256}", config.prefix)],
            "the blob is stored"
        );
        drop(named);
        clear(&store);
    }

    /// The cleanup lists the staging keys before it asks which leases are live, so an upload staged
    /// in between survives whether or not the answer names its lease: one under a lease the
    /// answer names live, and one under a lease taken after the question, which it cannot name.
    /// Asked first, the cleanup would list that second key and delete it
    /// (SRV-state-stores-contract-pair §16).
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn the_cleanup_lists_the_staging_keys_before_it_asks_which_leases_are_live() {
        let Some(config) = named_store() else { return };
        let store = S3BlobStore::open(&config).expect("open");
        plant(&store, "staging/lease-lapsed/0123456789abcdef");
        let live = || {
            plant(&store, "staging/lease-live/0123456789abcdef");
            plant(&store, "staging/lease-taken-after/0123456789abcdef");
            Ok(HashSet::from(["lease-live".to_string()]))
        };
        assert_eq!(store.clean_staging_with(&live).expect("cleanup"), 1);
        assert_eq!(
            keys(&store),
            vec![
                format!("{}staging/lease-live/0123456789abcdef", config.prefix),
                format!(
                    "{}staging/lease-taken-after/0123456789abcdef",
                    config.prefix
                ),
            ],
            "the lapsed lease's key goes, and both keys staged while the cleanup ran stay"
        );
        clear(&store);
    }

    /// The Server does not create its bucket: one that does not exist fails startup naming it
    /// (SRV-state-stores-contract-pair §16).
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn a_bucket_that_does_not_exist_fails_startup_naming_it() {
        let Some(mut config) = named_store() else {
            return;
        };
        config.bucket = format!("fleet-missing-{}", &config.prefix[5..13]);
        let err = S3BlobStore::open(&config).err().expect("no such bucket");
        assert!(err.contains(&config.bucket), "{err}");
    }

    /// What an upload stored, the download reads back from the store the operator names: the
    /// same bytes, of the hash and size the entry records, and again after the Server reopens it.
    /// The Agent fetches from the Server alone, so the store behind it changes nothing it gets.
    fn the_download_reads_what_the_upload_stored(blobs: &BlobsConfig) {
        let dir = tempfile::tempdir().expect("tempdir");
        let id = PackageId::new("otelcol", "1.0.0").expect("id");
        let linux = Platform::new("linux", "amd64").expect("platform");
        let artifact = b"an artifact the fleet runs".to_vec();
        let downloaded = |store: &PackageStore| {
            let (hash, size) = store.artifact(&id, &linux).expect("an entry");
            let bytes = read_all(store.open_artifact(&hash, 0).expect("artifact"));
            assert_eq!(
                hex::encode(&hash),
                sha256(&bytes),
                "the bytes the entry names"
            );
            assert_eq!(size, bytes.len() as u64);
            bytes
        };
        {
            let store =
                PackageStore::open_with(dir.path().to_path_buf(), blobs).expect("open the store");
            store.create(&id).expect("create");
            store
                .put_entry(&id, &linux, artifact.clone())
                .expect("entry");
            assert_eq!(downloaded(&store), artifact);
        }
        let reopened =
            PackageStore::open_with(dir.path().to_path_buf(), blobs).expect("open it again");
        assert_eq!(downloaded(&reopened), artifact);
    }

    /// Verifies: G-19, SRV-state-stores-contract-pair
    #[test]
    fn the_download_reads_what_the_upload_stored_on_the_filesystem() {
        the_download_reads_what_the_upload_stored(&BlobsConfig::default());
    }

    /// Verifies: G-19, SRV-state-stores-contract-pair
    #[test]
    fn the_download_reads_what_the_upload_stored_on_s3() {
        let Some(config) = named_store() else { return };
        the_download_reads_what_the_upload_stored(&BlobsConfig {
            store: "s3".to_string(),
            s3: Some(again(&config)),
        });
        clear(&S3BlobStore::open(&config).expect("open"));
    }

    /// Switching to S3 copies every referenced artifact the bucket lacks, verified against its
    /// name, and leaves the file where it is; the reverse — an entry whose blob neither the bucket
    /// nor the copy can supply — fails startup naming the entry (SRV-state-stores-contract-pair §19).
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn switching_to_s3_copies_what_the_bucket_lacks_and_leaves_the_file() {
        let Some(config) = named_store() else { return };
        let dir = tempfile::tempdir().expect("tempdir");
        let id = PackageId::new("otelcol", "1.0.0").expect("id");
        let linux = Platform::new("linux", "amd64").expect("platform");
        {
            let store = PackageStore::open(dir.path().to_path_buf()).expect("fs store");
            store.create(&id).expect("create");
            store
                .put_entry(&id, &linux, b"artifact".to_vec())
                .expect("entry");
        }
        let sha256 = sha256(b"artifact");
        let file = dir.path().join("blobs").join(&sha256);
        let blobs = |config: &S3BlobsConfig| BlobsConfig {
            store: "s3".to_string(),
            s3: Some(again(config)),
        };

        let store = PackageStore::open_with(dir.path().to_path_buf(), &blobs(&config))
            .expect("switch to s3");
        assert_eq!(
            read_all(
                store
                    .open_artifact(&hex::decode(&sha256).expect("hex"), 0)
                    .expect("artifact")
            ),
            b"artifact"
        );
        assert_eq!(std::fs::read(&file).expect("left in place"), b"artifact");
        drop(store);
        PackageStore::open_with(dir.path().to_path_buf(), &blobs(&config))
            .expect("a second start copies nothing and opens");

        let bucket = S3BlobStore::open(&config).expect("open");
        std::fs::remove_file(&file).expect("the operator removes data_dir/blobs");
        let mut elsewhere = again(&config);
        elsewhere.prefix = format!("{}elsewhere/", config.prefix);
        let err = PackageStore::open_with(dir.path().to_path_buf(), &blobs(&elsewhere))
            .err()
            .expect("a blob neither store holds");
        assert!(
            err.contains("otelcol@1.0.0") || err.contains("otelcol"),
            "{err}"
        );
        assert!(err.contains(&sha256), "{err}");
        clear(&bucket);
    }

    /// The copy of SRV-state-stores-contract-pair §19 reads `data_dir/blobs/` and nothing else: a referenced file
    /// the target lacks is hashed and uploaded, the file stays, a second run copies nothing, and a
    /// file whose content does not match its name fails, naming it. Run against a filesystem
    /// target, so it needs no store.
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn the_copy_from_the_filesystem_verifies_each_file_and_leaves_it() {
        let source = tempfile::tempdir().expect("tempdir");
        let blobs = source.path().join("blobs");
        std::fs::create_dir(&blobs).expect("blobs");
        let (one, two) = (sha256(b"one"), sha256(b"two"));
        std::fs::write(blobs.join(&one), b"one").expect("one");
        std::fs::write(blobs.join(&two), b"two").expect("two");
        let unreferenced = sha256(b"three");
        std::fs::write(blobs.join(&unreferenced), b"three").expect("three");

        let target = tempfile::tempdir().expect("tempdir");
        let store = FsBlobStore::open(target.path()).expect("target");
        let missing = sha256(b"missing");
        copy_from_filesystem(
            &blobs,
            [one.as_str(), two.as_str(), missing.as_str()],
            &store,
        )
        .expect("copy");
        let mut expected = vec![(one.clone(), 3), (two.clone(), 3)];
        expected.sort();
        assert_eq!(
            store.list().expect("list"),
            expected,
            "the referenced, and only them"
        );
        assert_eq!(
            std::fs::read_dir(&blobs).expect("dir").count(),
            3,
            "left in place"
        );
        copy_from_filesystem(&blobs, [one.as_str()], &store).expect("nothing to copy");

        std::fs::write(blobs.join(&two), b"tampered").expect("tamper");
        let target = tempfile::tempdir().expect("tempdir");
        let store = FsBlobStore::open(target.path()).expect("target");
        let err = copy_from_filesystem(&blobs, [two.as_str()], &store).expect_err("refused");
        assert!(err.contains(&two), "{err}");
        assert_eq!(store.list().expect("list"), Vec::new(), "nothing copied");
    }

    fn config(endpoint: &str) -> S3BlobsConfig {
        S3BlobsConfig {
            endpoint: endpoint.to_string(),
            bucket: "fleet".to_string(),
            region: "eu-central-1".to_string(),
            prefix: String::new(),
            ca_file: None,
            access_key_id: None,
            secret_access_key_file: None,
        }
    }

    /// A `ca_file` that holds no certificate fails startup naming the key, as one that cannot be
    /// read does, rather than leaving the store verified against the public roots alone (SRV-state-stores-contract-pair §17).
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn a_ca_file_without_a_certificate_fails_startup() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("ca.pem");
        for content in ["", "not a certificate\n"] {
            std::fs::write(&path, content).expect("write");
            let mut config = config("https://s3.example");
            config.ca_file = Some(path.clone());
            let err = S3BlobStore::open(&config).err().expect("refused");
            assert!(err.contains("[blobs.s3] ca_file"), "{err}");
            assert!(err.contains("no certificates"), "{err}");
        }
    }

    /// The marker that makes [`aws_variables_child`] check the environment it was started with.
    const CHILD: &str = "FLEET_TEST_AWS_VARIABLES_CHILD";

    /// `AWS_ENDPOINT`, `AWS_ALLOW_HTTP` and their kin, set in the Server's environment, change
    /// neither the endpoint nor whether plaintext is allowed; the only `AWS_*` variables read are
    /// those of the workload identity (SRV-state-stores-contract-pair §17 and §18). The environment is the real one
    /// of a child process, so whatever reads it — this module or the S3 client — is held to it.
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn aws_variables_change_neither_the_endpoint_nor_plaintext() {
        let asked = std::cell::RefCell::new(Vec::new());
        builder(
            &config("https://s3.example"),
            &|name| {
                asked.borrow_mut().push(name.to_string());
                Some("x".to_string())
            },
            LIMITS,
        )
        .expect("builder");
        let identity: Vec<&str> = WORKLOAD_IDENTITY.iter().map(|(name, _)| *name).collect();
        assert_eq!(asked.into_inner(), identity);

        let output = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args([
                &crate::test_support::test_path!(aws_variables_child),
                "--exact",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env("AWS_ENDPOINT", "http://203.0.113.9:9000")
            .env("AWS_ENDPOINT_URL", "http://203.0.113.9:9000")
            .env("AWS_ENDPOINT_URL_S3", "http://203.0.113.9:9000")
            .env("AWS_ALLOW_HTTP", "true")
            .env("AWS_BUCKET", "elsewhere")
            .env("AWS_DEFAULT_REGION", "us-west-2")
            .env("AWS_REGION", "us-west-2")
            .env("AWS_ACCESS_KEY_ID", "AKIDELSEWHERE")
            .env("AWS_SECRET_ACCESS_KEY", "elsewhere")
            .output()
            .expect("run the child");
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && stdout.contains("1 passed"),
            "{stdout}\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    /// The child of [`aws_variables_change_neither_the_endpoint_nor_plaintext`]; it passes
    /// trivially when run by itself.
    #[test]
    fn aws_variables_child() {
        if std::env::var_os(CHILD).is_none() {
            return;
        }
        let builder = builder(
            &config("https://s3.example"),
            &|name| std::env::var(name).ok(),
            LIMITS,
        )
        .expect("builder");
        assert_eq!(
            builder
                .get_config_value(&AmazonS3ConfigKey::Endpoint)
                .as_deref(),
            Some("https://s3.example")
        );
        assert_eq!(
            builder
                .get_config_value(&AmazonS3ConfigKey::Bucket)
                .as_deref(),
            Some("fleet")
        );
        assert_eq!(
            builder
                .get_config_value(&AmazonS3ConfigKey::Region)
                .as_deref(),
            Some("eu-central-1")
        );
        assert_eq!(
            builder
                .get_config_value(&AmazonS3ConfigKey::Client(ClientConfigKey::AllowHttp))
                .as_deref(),
            Some("false")
        );
        for key in [
            AmazonS3ConfigKey::S3Endpoint,
            AmazonS3ConfigKey::AccessKeyId,
            AmazonS3ConfigKey::SecretAccessKey,
        ] {
            assert_eq!(builder.get_config_value(&key), None, "{key:?}");
        }
        let built = format!("{:?}", builder.build().expect("build"));
        assert!(built.contains("https://s3.example/fleet"), "{built}");
        assert!(!built.contains("203.0.113.9"), "{built}");
    }

    /// A store that takes the connection and never answers fails the call within the limits —
    /// the silence of each attempt, retried — rather than holding it, and whatever lock its caller
    /// holds, forever (SRV-state-stores-contract-pair §17). The call is the listing at startup; every request goes
    /// through the same client. Needs no store.
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn a_store_that_never_answers_fails_the_call_within_the_limits() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        std::thread::spawn(move || {
            let mut held = Vec::new();
            for stream in listener.incoming() {
                // Kept open, read from never, answered never.
                held.push(stream);
            }
        });
        let limits = Limits {
            connect: Duration::from_secs(1),
            silence: Duration::from_millis(300),
            retries: 1,
            retry_for: Duration::from_millis(500),
        };
        // A key pair, so that the request goes to the store rather than to a credential source.
        let dir = tempfile::tempdir().expect("tempdir");
        let secret = dir.path().join("secret");
        std::fs::write(&secret, "the-secret").expect("write");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o600))
                .expect("chmod");
        }
        let mut silent = config(&format!("http://127.0.0.1:{port}"));
        silent.access_key_id = Some("fleet-test".to_string());
        silent.secret_access_key_file = Some(secret);
        let started = std::time::Instant::now();
        let err = S3BlobStore::open_within(&silent, limits)
            .err()
            .expect("no answer");
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "{:?}: {err}",
            started.elapsed()
        );
        assert!(err.contains("bucket fleet"), "{err}");
        assert!(
            err.contains(&format!("GET http://127.0.0.1:{port}/")) && err.contains("1 retries"),
            "the store itself fell silent, and was asked again: {err}"
        );
    }

    /// A static key pair's secret comes from its file, which its owner and group alone may read
    /// (SRV-state-stores-contract-pair §18).
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn the_secret_file_is_read_and_must_be_the_servers_alone() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("secret");
        std::fs::write(&path, "the-secret\n").expect("write");
        let mut keyed = config("http://127.0.0.1:9100");
        keyed.access_key_id = Some("fleet-dev".to_string());
        keyed.secret_access_key_file = Some(path.clone());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).expect("chmod");
            let err = builder(&keyed, &|_| None, LIMITS).expect_err("readable by others");
            assert!(err.contains("[blobs.s3] secret_access_key_file"), "{err}");
            // Its group may read it, as an orchestrator's secret mount lets it.
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).expect("chmod");
        }
        let builder = builder(
            &keyed,
            &|_| panic!("no AWS_* variable beside a key pair"),
            LIMITS,
        )
        .expect("builder");
        assert_eq!(
            builder
                .get_config_value(&AmazonS3ConfigKey::SecretAccessKey)
                .as_deref(),
            Some("the-secret")
        );
        assert_eq!(
            builder
                .get_config_value(&AmazonS3ConfigKey::Client(ClientConfigKey::AllowHttp))
                .as_deref(),
            Some("true"),
            "plaintext on the loopback endpoint"
        );
    }
}
