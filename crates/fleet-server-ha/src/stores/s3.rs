//! The tests of the artifacts in a bucket that open a database, or the Packages as
//! [`open_packages`] wires them. The store itself is `fleet_server::stores::s3`.

use std::sync::Arc;

use fleet_server::clock::Elapsed;
use fleet_server::config::{BlobsConfig, S3BlobsConfig};
use fleet_server::domain::packages::{PackageId, PackageStore, Platform};
use fleet_server::stores::s3::tests::{again, clear, keys, named_store, plant, read_all, sha256};
use fleet_server::stores::s3::{LiveLeases, S3BlobStore, StagingCleanup};
use fleet_server::FileRecords;

use crate::shared::{open_packages, Records};

/// The Packages with their records in files under `dir` and their bytes where `blobs` says.
fn open_with(dir: &std::path::Path, blobs: &BlobsConfig) -> Result<PackageStore, String> {
    open_packages(
        &Records::Files(FileRecords::in_dir(dir)),
        Some(dir),
        blobs,
        Elapsed::monotonic(),
    )
    .map(|(store, _)| store)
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
    use crate::stores::postgres::testing::TestDatabase;
    use fleet_server::domain::packages::{PackageId, PackageStore, Platform};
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
        use fleet_server::RecordStores as _;
        let records = crate::shared::Records::Postgres(database);
        let packages = PackageStore::with_backend(
            records.packages().expect("the Packages"),
            Box::new(store),
            fleet_server::clock::Elapsed::monotonic(),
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
        let store = open_with(dir.path(), blobs).expect("open the store");
        store.create(&id).expect("create");
        store
            .put_entry(&id, &linux, artifact.clone())
            .expect("entry");
        assert_eq!(downloaded(&store), artifact);
    }
    let reopened = open_with(dir.path(), blobs).expect("open it again");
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

    let store = open_with(dir.path(), &blobs(&config)).expect("switch to s3");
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
    open_with(dir.path(), &blobs(&config)).expect("a second start copies nothing and opens");

    let bucket = S3BlobStore::open(&config).expect("open");
    std::fs::remove_file(&file).expect("the operator removes data_dir/blobs");
    let mut elsewhere = again(&config);
    elsewhere.prefix = format!("{}elsewhere/", config.prefix);
    let err = open_with(dir.path(), &blobs(&elsewhere))
        .err()
        .expect("a blob neither store holds");
    assert!(
        err.contains("otelcol@1.0.0") || err.contains("otelcol"),
        "{err}"
    );
    assert!(err.contains(&sha256), "{err}");
    clear(&bucket);
}
