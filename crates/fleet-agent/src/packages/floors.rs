//! The floor of each Agent type on this Client (PKG-versions-high-water-mark-floor §17): fetched
//! from the endpoint — the Server, or the Gateway this Client sits behind — verified against
//! `[packages] verification_key`, and kept, the highest version per type, in
//! `<state_dir>/package-floors.json`. Every package offer is held to it, the Client's own included
//! (PKG-versions-high-water-mark-floor §18 and §21).
//!
//! A floor only rises here. A floor that does not verify, or that orders below the one kept, is
//! ignored; a failed fetch keeps what is held; and nothing the Server sends lowers a floor — only
//! the host does, by editing or deleting the file while the Client is stopped
//! (PKG-versions-high-water-mark-floor §20).

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tracing::{error, info, warn};

use fleet_protocol::floors::{FloorPair, FloorPairs, PATH, PATH_ML_DSA};

use crate::config::ClientConfig;

/// The file under `state_dir` that holds the floors. Like the high-water marks
/// (PKG-versions-high-water-mark-floor §8) it sits outside `supervisor_dir`, and its name holds a
/// `.`, which no Supervisor name can: no purge of a Supervisor's directory deletes it.
pub const FILE: &str = "package-floors.json";

/// How often the floors are fetched while nothing is offered.
pub const REFRESH: Duration = Duration::from_secs(3600);

/// How old the last fetch may be when a package offer is decided.
pub const FRESH: Duration = Duration::from_secs(60);

/// How long one fetch may take. Shorter than a download's: it runs between the reply and the
/// offer it decides, and a Server that does not answer leaves the floors held to decide it.
const FETCH_TIMEOUT: Duration = Duration::from_secs(10);

/// The largest body of floors read, on either route. One floor is an Agent type of at most 64
/// characters, a version of at most 64 and 128 hex digits: a megabyte holds thousands of Agent
/// types. With the 6 618 hex digits of an ML-DSA-65 signature beside, it holds about 150.
const MAX_BYTES: usize = 1 << 20;

/// One floor as this Client keeps it: the version, and the operator's signature over its
/// statement in hex (`fleet_protocol::package::floor_statement`). The file is the Client's own
/// and no part of the contract, so it refuses a field it does not know
/// (DEV-libraries-packaged-before-published §15); a served floor is
/// `fleet_protocol::floors::Floor`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Floor {
    pub version: String,
    pub signature: String,
}

/// Floors by Agent type, as kept.
pub type Floors = BTreeMap<String, Floor>;

/// Whether `floor` is the operator's for `agent_type` by both keys: its version SemVer, its
/// Ed25519 signature one `key` verifies and its ML-DSA-65 signature one `ml_dsa_key` verifies,
/// both over the floor statement (SEC-post-quantum-hybrid §18 and §24).
#[must_use]
pub fn verifies_pair(
    key: &[u8],
    ml_dsa_key: &fleet_protocol::package::pair::MlDsa65Key,
    agent_type: &str,
    floor: &FloorPair,
) -> bool {
    let (Ok(ed25519), Ok(ml_dsa)) = (
        hex::decode(&floor.signature),
        hex::decode(&floor.signature_ml_dsa),
    ) else {
        return false;
    };
    // Each half by its own length, as the Server takes them: two halves of other lengths that
    // add up to a pair's are no pair.
    if ed25519.len() != fleet_protocol::package::ED25519_SIGNATURE_LEN
        || ml_dsa.len() != hivevm_pki::ML_DSA_65_SIGNATURE_LEN
    {
        return false;
    }
    hivevm_release::version::is_semver(&floor.version)
        && fleet_protocol::package::pair::verify_pair(
            &fleet_protocol::package::floor_statement(agent_type, &floor.version),
            &[ed25519, ml_dsa].concat(),
            key,
            ml_dsa_key,
        )
        .is_ok()
}

/// Whether `floor` is the operator's for `agent_type`: its version SemVer
/// (PKG-versions-high-water-mark-floor §2) and its signature one `key` verifies over the floor
/// statement (PKG-versions-high-water-mark-floor §14).
#[must_use]
pub fn verifies(key: &[u8], agent_type: &str, floor: &fleet_protocol::floors::Floor) -> bool {
    let Ok(signature) = hex::decode(&floor.signature) else {
        return false;
    };
    hivevm_release::version::is_semver(&floor.version)
        && hivevm_pki::read::ed25519_verifies(
            key,
            &fleet_protocol::package::floor_statement(agent_type, &floor.version),
            &signature,
        )
}

/// The floors kept on the filesystem, and their fetch.
///
/// Read once, when the Client starts, and not verified again then: a floor was verified when it
/// was kept, so a later change of the key does not undo it. A file that exists but does not parse,
/// or maps a type to a version that is not SemVer, is never read as empty: every floor then
/// answers the reason, which refuses every package offer until the operator repairs or deletes the
/// file (PKG-versions-high-water-mark-floor §17).
pub struct FloorFile {
    path: PathBuf,
    /// `[packages] verification_key`: without it nothing verifies, so nothing is fetched or kept —
    /// and no package is taken anyway (PKG-signed-packages-and-delivery).
    key: Option<Vec<u8>>,
    /// `[packages] verification_key_ml_dsa`: with it, a floor is fetched from [`PATH_ML_DSA`] and
    /// kept only when both signatures verify (SEC-post-quantum-hybrid §24).
    ml_dsa_key: Option<Vec<u8>>,
    /// Whether the build carries ML-DSA-65: without it, the floors with both signatures are never
    /// fetched (SEC-post-quantum-hybrid §29, SEC-post-quantum-hybrid §5).
    ml_dsa_65: bool,
    kept: Mutex<Result<Floors, String>>,
    /// When a fetch was last tried, whatever came of it.
    fetched: Mutex<Option<Instant>>,
}

impl FloorFile {
    /// The floors kept under `state_dir`, checked against `key` when new ones are fetched. No file
    /// is no floor; an unreadable one is logged as an error naming it.
    #[must_use]
    pub fn open(state_dir: &Path, key: Option<Vec<u8>>) -> Self {
        let path = state_dir.join(FILE);
        let kept = match hivevm_nofollow::read(&path, hivevm_nofollow::MAX_READ_BYTES) {
            Ok(bytes) => parse_kept(&bytes),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Floors::new()),
            Err(e) => Err(e.to_string()),
        }
        .map_err(|why| {
            let reason = format!(
                "the package floors file {} cannot be read ({why}) — every package offer, the \
                 Client's own included, is refused until it is repaired or deleted",
                path.display()
            );
            error!("{reason}");
            reason
        });
        FloorFile {
            path,
            key,
            ml_dsa_key: None,
            ml_dsa_65: false,
            kept: Mutex::new(kept),
            fetched: Mutex::new(None),
        }
    }

    /// Requires both signatures of every floor kept from now on: `key` is the raw ML-DSA-65
    /// public key of `[packages] verification_key_ml_dsa` (SEC-post-quantum-hybrid §24), and
    /// `ml_dsa_65` whether the build carries ML-DSA-65, as `hivevm_pki::ml_dsa::available` answers
    /// (SEC-post-quantum-hybrid §5).
    #[must_use]
    pub fn with_ml_dsa_key(mut self, key: Option<Vec<u8>>, ml_dsa_65: bool) -> Self {
        self.ml_dsa_key = key;
        self.ml_dsa_65 = ml_dsa_65;
        self
    }

    /// Keeps, per Agent type, each served floor that verifies and orders above the one kept, and
    /// writes the file when one was kept. One that does not verify, or orders below the one kept,
    /// is ignored and logged. An unreadable file stays as the operator finds it.
    pub fn take(&self, served: fleet_protocol::floors::Floors) {
        let Some(key) = &self.key else {
            return;
        };
        if self.ml_dsa_key.is_some() {
            warn!(
                floors = served.len(),
                "ignoring package floors with an Ed25519 signature alone: [packages] \
                 verification_key_ml_dsa is set, so a floor is kept only with both signatures"
            );
            return;
        }
        self.keep(served.into_iter().filter_map(|(agent_type, floor)| {
            if !verifies(key, &agent_type, &floor) {
                warn!(
                    agent_type, version = %floor.version,
                    "ignoring a package floor that does not verify against [packages] \
                     verification_key"
                );
                return None;
            }
            Some((
                agent_type,
                Floor {
                    version: floor.version,
                    signature: floor.signature,
                },
            ))
        }));
    }

    /// Keeps, per Agent type, each served floor whose two signatures both verify and that orders
    /// above the one kept, as [`take`](Self::take) does for one signature. The file keeps its
    /// format: the version and the Ed25519 signature, so a Client of the release before reads it
    /// (SEC-post-quantum-hybrid §24). Nothing is kept without both keys.
    pub fn take_pairs(&self, served: FloorPairs) {
        let (Some(key), Some(ml_dsa_key)) = (&self.key, &self.ml_dsa_key) else {
            return;
        };
        let ml_dsa_key = match fleet_protocol::package::pair::MlDsa65Key::from_bytes(ml_dsa_key) {
            Ok(ml_dsa_key) => ml_dsa_key,
            Err(e) => {
                error!(
                    error = %crate::error::with_causes(&e),
                    "ignoring the package floors: [packages] verification_key_ml_dsa is no key"
                );
                return;
            }
        };
        self.keep(served.into_iter().filter_map(|(agent_type, floor)| {
            if !verifies_pair(key, &ml_dsa_key, &agent_type, &floor) {
                warn!(
                    agent_type, version = %floor.version,
                    "ignoring a package floor whose Ed25519 and ML-DSA-65 signatures do not both \
                     verify against [packages] verification_key and verification_key_ml_dsa"
                );
                return None;
            }
            Some((
                agent_type,
                Floor {
                    version: floor.version,
                    signature: floor.signature,
                },
            ))
        }));
    }

    /// Keeps, per Agent type, each verified floor that orders above the one kept, and writes the
    /// file when one was kept. One below the one kept is ignored and logged.
    fn keep(&self, verified: impl Iterator<Item = (String, Floor)>) {
        let mut guard = self.kept.lock().expect("floors lock");
        let Ok(kept) = &mut *guard else {
            return;
        };
        let mut raised = false;
        for (agent_type, floor) in verified {
            match kept.get(&agent_type).map(|held| {
                (
                    hivevm_release::version::precedence(&floor.version, &held.version),
                    held.version.clone(),
                )
            }) {
                Some((Some(std::cmp::Ordering::Less), held)) => {
                    warn!(
                        agent_type, version = %floor.version, kept = %held,
                        "ignoring a package floor below the one kept"
                    );
                }
                Some((Some(std::cmp::Ordering::Greater), _)) | None => {
                    info!(agent_type, version = %floor.version, "package floor raised");
                    kept.insert(agent_type, floor);
                    raised = true;
                }
                Some(_) => {}
            }
        }
        if raised {
            if let Err(e) = self.write(kept) {
                warn!(
                    file = %self.path.display(), error = %e,
                    "cannot write the package floors; they are kept in memory, and fetched again \
                     after the next start"
                );
            }
        }
    }

    fn write(&self, floors: &Floors) -> io::Result<()> {
        let mut json = serde_json::to_vec_pretty(floors).expect("floors serialize");
        json.push(b'\n');
        crate::platform::storage::write_private(&self.path, &json)
    }

    /// Fetches the floors from `config`'s endpoint and keeps what verifies
    /// (PKG-versions-high-water-mark-floor §17). A failed fetch keeps the floors held, and is
    /// logged. Nothing is fetched without a key. With the ML-DSA-65 key too, the floors with both
    /// signatures are fetched from [`PATH_ML_DSA`] (SEC-post-quantum-hybrid §24). A build without
    /// ML-DSA-65, the `post-quantum` feature, fetches the floors with one signature alone
    /// (SEC-post-quantum-hybrid §29).
    pub async fn update(&self, config: &ClientConfig) {
        if self.key.is_none() {
            return;
        }
        *self.fetched.lock().expect("fetched lock") = Some(Instant::now());
        let fetched = match self.ml_dsa_key {
            Some(_) if self.ml_dsa_65 => fetch_from(config, PATH_ML_DSA)
                .await
                .and_then(|body| {
                    fleet_protocol::floors::read_pairs(&body).map_err(|e| e.to_string())
                })
                .map(|served| self.take_pairs(served)),
            _ => fetch(config)
                .await
                .and_then(|body| fleet_protocol::floors::read(&body).map_err(|e| e.to_string()))
                .map(|served| self.take(served)),
        };
        if let Err(e) = fetched {
            warn!(
                error = %e,
                "cannot fetch the package floors; deciding offers against the floors held"
            );
        }
    }

    /// [`update`](Self::update), when the last fetch was tried `age` ago or longer, or never.
    pub async fn update_older_than(&self, config: &ClientConfig, age: Duration) {
        let due = self
            .fetched
            .lock()
            .expect("fetched lock")
            .is_none_or(|fetched| fetched.elapsed() >= age);
        if due {
            self.update(config).await;
        }
    }
}

/// The floors a kept file holds, or why they cannot be read: a JSON object of floors, each version
/// SemVer.
fn parse_kept(bytes: &[u8]) -> Result<Floors, String> {
    let floors: Floors = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    if let Some((agent_type, floor)) = floors
        .iter()
        .find(|(_, floor)| !hivevm_release::version::is_semver(&floor.version))
    {
        return Err(format!(
            "the floor of {agent_type:?} is {:?}, which is not SemVer",
            floor.version
        ));
    }
    Ok(floors)
}

impl crate::supervisor::ports::PackageFloors for FloorFile {
    fn floor(&self, agent_type: &str) -> Result<Option<String>, String> {
        match &*self.kept.lock().expect("floors lock") {
            Ok(floors) => Ok(floors.get(agent_type).map(|floor| floor.version.clone())),
            Err(reason) => Err(reason.clone()),
        }
    }
}

/// One fetch of the floors from `config`'s endpoint, with this Client's own certificate and no
/// `Authorization` (SEC-admission-bootstrap-ca-optional §3): the body, bounded, or why there is
/// none.
///
/// # Errors
/// Returns an error naming the URL when the endpoint cannot be reached, answers anything but a
/// success, or sends a body larger than a body of floors can be.
pub async fn fetch(config: &ClientConfig) -> Result<Vec<u8>, String> {
    fetch_from(config, PATH).await
}

/// One fetch of the floors from `path` on `config`'s endpoint, as [`fetch`] fetches [`PATH`].
///
/// # Errors
/// As [`fetch`].
pub async fn fetch_from(config: &ClientConfig, path: &str) -> Result<Vec<u8>, String> {
    let url = crate::packages::resolve_url(path, &config.endpoint)?;
    let client = hivevm_transport::client::https::client(
        &crate::connection::tls::client_tls(config)?,
        hivevm_tls::client::Timeouts::Total(FETCH_TIMEOUT),
        config.http_proxy(),
    )
    .map_err(|e| crate::error::with_causes(&e))?;
    let response = client
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("{url}: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("{url} answered {}", response.status()));
    }
    hivevm_transport::response::read_within(response, MAX_BYTES)
        .await
        .map_err(|e| {
            format!(
                "{url}: an unreadable body: {}",
                crate::gateway::revocations::unreadable(&e)
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::supervisor::ports::PackageFloors as _;
    use axum::response::IntoResponse as _;
    use fleet_protocol::floors::{Floor as Served, Floors as ServedFloors};
    use ring::signature::{Ed25519KeyPair, KeyPair as _};

    fn keypair() -> Ed25519KeyPair {
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new()).expect("key");
        Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).expect("keypair")
    }

    /// A floor as a Server serves it, signed by `keypair`.
    fn signed(keypair: &Ed25519KeyPair, agent_type: &str, version: &str) -> Served {
        Served {
            version: version.to_string(),
            signature: hex::encode(keypair.sign(&fleet_protocol::package::floor_statement(
                agent_type, version,
            ))),
        }
    }

    fn file(dir: &Path, keypair: &Ed25519KeyPair) -> FloorFile {
        FloorFile::open(dir, Some(keypair.public_key().as_ref().to_vec()))
    }

    /// A served floor that verifies is kept and written owner-only; a higher one raises it; one
    /// that does not verify — signed by another key, over another type, or a package signature —
    /// or that orders below the one kept is ignored, and the file keeps the highest.
    /// Verifies: PKG-versions-high-water-mark-floor
    #[test]
    fn a_floor_that_does_not_verify_or_orders_below_the_kept_one_is_ignored() {
        let dir = tempfile::tempdir().expect("tempdir");
        let operator = keypair();
        let floors = file(dir.path(), &operator);
        floors.take(ServedFloors::from([(
            "otelcol".to_string(),
            signed(&operator, "otelcol", "2.0.0"),
        )]));
        assert_eq!(floors.floor("otelcol"), Ok(Some("2.0.0".to_string())));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(dir.path().join(FILE))
                .expect("meta")
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }

        let package = Served {
            version: "3.0.0".to_string(),
            signature: hex::encode(operator.sign(&fleet_protocol::package::statement(
                "otelcol", "3.0.0", &[0; 32],
            ))),
        };
        for (why, floor) in [
            ("another key", signed(&keypair(), "otelcol", "3.0.0")),
            ("another type", signed(&operator, "promtail", "3.0.0")),
            ("a package signature", package),
            ("below the kept one", signed(&operator, "otelcol", "1.9.4")),
        ] {
            floors.take(ServedFloors::from([("otelcol".to_string(), floor)]));
            assert_eq!(
                floors.floor("otelcol"),
                Ok(Some("2.0.0".to_string())),
                "{why} is ignored"
            );
        }
        floors.take(ServedFloors::from([(
            "otelcol".to_string(),
            signed(&operator, "otelcol", "2.1.0"),
        )]));
        assert_eq!(floors.floor("otelcol"), Ok(Some("2.1.0".to_string())));
        assert_eq!(floors.floor("promtail"), Ok(None));
        assert_eq!(
            file(dir.path(), &operator).floor("otelcol"),
            Ok(Some("2.1.0".to_string())),
            "the file holds the highest"
        );
    }

    /// A floor is verified when it is kept, not again when the file is read: a Client whose key
    /// changed keeps it.
    /// Verifies: PKG-versions-high-water-mark-floor
    #[test]
    fn a_kept_floor_is_not_verified_again_when_the_file_is_read() {
        let dir = tempfile::tempdir().expect("tempdir");
        let operator = keypair();
        file(dir.path(), &operator).take(ServedFloors::from([(
            "otelcol".to_string(),
            signed(&operator, "otelcol", "2.0.0"),
        )]));
        assert_eq!(
            file(dir.path(), &keypair()).floor("otelcol"),
            Ok(Some("2.0.0".to_string()))
        );
    }

    /// A file that does not parse, maps a type to a version that is not SemVer, or holds a field
    /// the Client does not know, is never read as empty: every floor answers a reason naming the
    /// file, and nothing fetched replaces it.
    /// Verifies: PKG-versions-high-water-mark-floor, DEV-libraries-packaged-before-published
    #[test]
    fn an_unreadable_floors_file_answers_every_floor_with_its_name() {
        let operator = keypair();
        for (what, content) in [
            ("unparsable", "{".to_string()),
            (
                "not SemVer",
                serde_json::json!({"otelcol": {"version": "1.19", "signature": "00"}}).to_string(),
            ),
            // The kept file is the Client's own, so it stays strict where the served body is not
            // (DEV-libraries-packaged-before-published §15).
            (
                "with a field it does not know",
                serde_json::json!({"otelcol": {"version": "2.0.0", "signature": "00", "x": 1}})
                    .to_string(),
            ),
        ] {
            let dir = tempfile::tempdir().expect("tempdir");
            std::fs::write(dir.path().join(FILE), &content).expect("write");
            let floors = file(dir.path(), &operator);
            for agent_type in ["otelcol", "opamp-fleet-supervisor"] {
                let why = floors.floor(agent_type).expect_err(what);
                assert!(why.contains(FILE), "{what}: {why}");
            }
            floors.take(ServedFloors::from([(
                "otelcol".to_string(),
                signed(&operator, "otelcol", "2.0.0"),
            )]));
            assert!(floors.floor("otelcol").is_err(), "{what} stays refused");
            assert_eq!(
                std::fs::read_to_string(dir.path().join(FILE)).expect("read"),
                content,
                "{what}: the file is the operator's to repair"
            );
        }
    }

    /// A body of the floors past [`MAX_BYTES`] is refused, before it is read when its
    /// `Content-Length` states more and at the first chunk past the limit otherwise, though the
    /// server holds the connection open; in the words of the Gateway's list.
    /// Verifies: Q-2
    #[tokio::test]
    async fn a_body_of_the_floors_past_the_limit_is_refused_without_waiting_for_its_end() {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        hivevm_tls::install_ring_provider();
        for stated in [true, false] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind");
            let server = listener.local_addr().expect("addr");
            tokio::spawn(async move {
                let (mut stream, _) = listener.accept().await.expect("accept");
                let mut scratch = [0u8; 4096];
                let _ = stream.read(&mut scratch).await;
                if stated {
                    let head = format!(
                        "HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n",
                        MAX_BYTES + 1
                    );
                    let _ = stream.write_all(head.as_bytes()).await;
                } else {
                    let _ = stream
                        .write_all(b"HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n")
                        .await;
                    // Chunks of 64 KiB, one more than the limit holds.
                    for _ in 0..=MAX_BYTES / 0x1_0000 {
                        let _ = stream.write_all(b"10000\r\n").await;
                        let _ = stream.write_all(&[b' '; 0x1_0000]).await;
                        let _ = stream.write_all(b"\r\n").await;
                    }
                }
                let _ = stream.flush().await;
                // Held open: a read that waited for the body's end would never return.
                let _ = stream.read(&mut scratch).await;
            });
            let dir = tempfile::tempdir().expect("tempdir");
            let path = dir.path().join(crate::config::init::FILE_NAME);
            std::fs::write(&path, format!("endpoint = \"ws://{server}/v1/opamp\"\n"))
                .expect("write");
            let config = ClientConfig::load(&path).expect("config");
            // timed: a deadline only a defect reaches, since the body never ends.
            let fetched = tokio::time::timeout(Duration::from_secs(10), fetch(&config))
                .await
                .expect("refused without the body's end");
            assert_eq!(
                fetched,
                Err(format!(
                    "http://{server}{PATH}: an unreadable body: it exceeds {MAX_BYTES} bytes"
                )),
                "stated: {stated}"
            );
        }
    }

    /// A fetch that fails keeps the floors held; one that succeeds keeps what verifies; and a
    /// fetch is due again only once the last try is older than asked.
    /// Verifies: PKG-versions-high-water-mark-floor
    #[tokio::test]
    async fn a_failed_fetch_keeps_the_kept_floors() {
        hivevm_tls::install_ring_provider();
        let operator = keypair();
        let served = std::sync::Arc::new(Mutex::new(Some(ServedFloors::from([(
            "otelcol".to_string(),
            signed(&operator, "otelcol", "2.0.0"),
        )]))));
        let answer = served.clone();
        let app = axum::Router::new().route(
            PATH,
            axum::routing::get(move || {
                let answer = answer.clone();
                async move {
                    match answer.lock().expect("lock").clone() {
                        Some(floors) => axum::Json(floors).into_response(),
                        None => axum::http::StatusCode::SERVICE_UNAVAILABLE.into_response(),
                    }
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let server = listener.local_addr().expect("addr");
        tokio::spawn(async move { axum::serve(listener, app).await.expect("serve") });
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(crate::config::init::FILE_NAME);
        std::fs::write(&path, format!("endpoint = \"ws://{server}/v1/opamp\"\n")).expect("write");
        let config = ClientConfig::load(&path).expect("config");

        let floors = file(dir.path(), &operator);
        floors.update_older_than(&config, FRESH).await;
        assert_eq!(floors.floor("otelcol"), Ok(Some("2.0.0".to_string())));

        *served.lock().expect("lock") = None;
        floors.update(&config).await;
        assert_eq!(
            floors.floor("otelcol"),
            Ok(Some("2.0.0".to_string())),
            "a failed fetch keeps what is held"
        );

        *served.lock().expect("lock") = Some(ServedFloors::from([(
            "otelcol".to_string(),
            signed(&operator, "otelcol", "3.0.0"),
        )]));
        floors.update_older_than(&config, FRESH).await;
        assert_eq!(
            floors.floor("otelcol"),
            Ok(Some("2.0.0".to_string())),
            "tried within the minute: not fetched again"
        );
        floors.update_older_than(&config, Duration::ZERO).await;
        assert_eq!(floors.floor("otelcol"), Ok(Some("3.0.0".to_string())));
    }

    /// Fetches the floors once from a stub endpoint that answers `body` on [`PATH`], into a
    /// file under `dir` that holds `kept` first, and returns what it logged.
    fn update_from(dir: &Path, operator: &Ed25519KeyPair, kept: &str, body: String) -> String {
        hivevm_tls::install_ring_provider();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let floors = file(dir, operator);
        if !kept.is_empty() {
            floors.take(ServedFloors::from([(
                "otelcol".to_string(),
                signed(operator, "otelcol", kept),
            )]));
        }
        let ((), logged) = crate::test_support::capture_logs(|| {
            runtime.block_on(async {
                let app = axum::Router::new().route(
                    PATH,
                    axum::routing::get(move || {
                        let body = body.clone();
                        async move { ([("content-type", "application/json")], body) }
                    }),
                );
                let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                    .await
                    .expect("bind");
                let server = listener.local_addr().expect("addr");
                tokio::spawn(async move { axum::serve(listener, app).await.expect("serve") });
                let path = dir.join(crate::config::init::FILE_NAME);
                std::fs::write(&path, format!("endpoint = \"ws://{server}/v1/opamp\"\n"))
                    .expect("write");
                floors
                    .update(&ClientConfig::load(&path).expect("config"))
                    .await;
            });
        });
        logged
    }

    /// A Server of a later release serves a raised floor with a field this Client does not know:
    /// the Client keeps the raised floor, so it refuses an offer below it, where it dropped the
    /// whole body before (DEV-libraries-packaged-before-published §15).
    /// Verifies: DEV-libraries-packaged-before-published, PKG-versions-high-water-mark-floor
    #[test]
    fn a_raised_floor_served_with_a_field_of_a_later_release_is_kept() {
        let dir = tempfile::tempdir().expect("tempdir");
        let operator = keypair();
        let raised = signed(&operator, "otelcol", "3.0.0");
        let body = serde_json::json!({
            "otelcol": {
                "published": "2027-01-04",
                "signature": raised.signature,
                "version": raised.version,
            }
        })
        .to_string();
        let logged = update_from(dir.path(), &operator, "2.0.0", body);
        assert_eq!(
            file(dir.path(), &operator).floor("otelcol"),
            Ok(Some("3.0.0".to_string())),
            "the raised floor is kept: {logged}"
        );
        assert!(
            !logged.contains("cannot fetch the package floors"),
            "{logged}"
        );
    }

    /// Floors with a field missing, or of another type, are no floors: the Client logs why and
    /// decides by the floors it holds.
    /// Verifies: PKG-versions-high-water-mark-floor
    #[test]
    fn floors_with_a_field_missing_or_of_another_type_keep_the_floors_held() {
        let operator = keypair();
        let raised = signed(&operator, "otelcol", "3.0.0");
        for (what, body) in [
            (
                "missing",
                serde_json::json!({"otelcol": {"version": "3.0.0"}}).to_string(),
            ),
            (
                "of another type",
                serde_json::json!({"otelcol": {"signature": raised.signature, "version": 3}})
                    .to_string(),
            ),
        ] {
            let dir = tempfile::tempdir().expect("tempdir");
            let logged = update_from(dir.path(), &operator, "2.0.0", body);
            assert_eq!(
                file(dir.path(), &operator).floor("otelcol"),
                Ok(Some("2.0.0".to_string())),
                "a field {what}: the floor held decides"
            );
            assert!(
                logged.contains(
                    "cannot fetch the package floors; deciding offers against the \
                     floors held"
                ),
                "a field {what}: the Client logs why: {logged}"
            );
        }
    }

    /// A fresh ML-DSA-65 key pair: the expanded signing key and the raw public key.
    fn ml_dsa_keypair() -> (ml_dsa::ExpandedSigningKey<ml_dsa::MlDsa65>, Vec<u8>) {
        use ring::rand::SecureRandom as _;
        let mut seed = [0u8; 32];
        ring::rand::SystemRandom::new()
            .fill(&mut seed)
            .expect("seed");
        let signing = ml_dsa::SigningKey::<ml_dsa::MlDsa65>::from_seed(&seed.into());
        let public = signing.expanded_key().verifying_key().encode().to_vec();
        (signing.expanded_key().clone(), public)
    }

    /// The floor of `agent_type` at `version` with both signatures, as [`PATH_ML_DSA`] serves it.
    fn signed_pair(
        keypair: &Ed25519KeyPair,
        ml_dsa: &ml_dsa::ExpandedSigningKey<ml_dsa::MlDsa65>,
        agent_type: &str,
        version: &str,
    ) -> FloorPair {
        let statement = fleet_protocol::package::floor_statement(agent_type, version);
        let second = ml_dsa
            .sign_randomized(&statement, b"", &mut ml_dsa::common::getrandom::SysRng)
            .expect("sign")
            .encode();
        FloorPair {
            version: version.to_string(),
            signature: signed(keypair, agent_type, version).signature,
            signature_ml_dsa: hex::encode(second),
        }
    }

    fn hybrid_file(dir: &Path, keypair: &Ed25519KeyPair, ml_dsa_public: &[u8]) -> FloorFile {
        file(dir, keypair).with_ml_dsa_key(Some(ml_dsa_public.to_vec()), true)
    }

    /// A Client with both keys keeps a floor whose two signatures verify, and not one where either
    /// fails, nor one with an Ed25519 signature alone. The kept file holds the version and the
    /// Ed25519 signature, as the release before writes it, so that release reads it.
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn a_client_with_both_keys_keeps_a_floor_only_when_both_signatures_verify() {
        let dir = tempfile::tempdir().expect("tempdir");
        let operator = keypair();
        let (ml_dsa, ml_dsa_public) = ml_dsa_keypair();
        let floors = hybrid_file(dir.path(), &operator, &ml_dsa_public);
        let good = signed_pair(&operator, &ml_dsa, "otelcol", "2.0.0");
        floors.take_pairs(FloorPairs::from([("otelcol".to_string(), good.clone())]));
        assert_eq!(floors.floor("otelcol"), Ok(Some("2.0.0".to_string())));

        let (other_ml_dsa, _) = ml_dsa_keypair();
        let mut ed25519_fails = signed_pair(&operator, &ml_dsa, "otelcol", "3.0.0");
        ed25519_fails.signature = signed(&keypair(), "otelcol", "3.0.0").signature;
        let mut not_hex = signed_pair(&operator, &ml_dsa, "otelcol", "3.0.0");
        not_hex.signature_ml_dsa = "zz".to_string();
        for (why, floor) in [
            (
                "another ML-DSA-65 key",
                signed_pair(&operator, &other_ml_dsa, "otelcol", "3.0.0"),
            ),
            ("another Ed25519 key", ed25519_fails),
            (
                "another type",
                signed_pair(&operator, &ml_dsa, "promtail", "3.0.0"),
            ),
            ("an ML-DSA-65 signature not hex", not_hex),
        ] {
            floors.take_pairs(FloorPairs::from([("otelcol".to_string(), floor)]));
            assert_eq!(
                floors.floor("otelcol"),
                Ok(Some("2.0.0".to_string())),
                "{why} is ignored"
            );
        }
        floors.take(ServedFloors::from([(
            "otelcol".to_string(),
            signed(&operator, "otelcol", "3.0.0"),
        )]));
        assert_eq!(
            floors.floor("otelcol"),
            Ok(Some("2.0.0".to_string())),
            "an Ed25519 signature alone is ignored"
        );

        // The kept file is the release before's: it parses as `Floors`, whose `Floor` refuses
        // any field it does not know, and holds the Ed25519 signature.
        let bytes = std::fs::read(dir.path().join(FILE)).expect("read");
        let before: Floors = serde_json::from_slice(&bytes).expect("the format of before");
        assert_eq!(
            before,
            Floors::from([(
                "otelcol".to_string(),
                Floor {
                    version: "2.0.0".to_string(),
                    signature: good.signature,
                },
            )])
        );
        assert_eq!(
            file(dir.path(), &operator).floor("otelcol"),
            Ok(Some("2.0.0".to_string())),
            "a Client without the ML-DSA-65 key reads it"
        );
    }

    /// Each half is held to its own length: a valid pair split at another byte, which adds up to
    /// the same bytes, does not verify.
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn a_floor_pair_split_at_another_byte_does_not_verify() {
        let operator = keypair();
        let (ml_dsa, ml_dsa_public) = ml_dsa_keypair();
        let key =
            fleet_protocol::package::pair::MlDsa65Key::from_bytes(&ml_dsa_public).expect("key");
        let good = signed_pair(&operator, &ml_dsa, "otelcol", "2.0.0");
        assert!(verifies_pair(
            operator.public_key().as_ref(),
            &key,
            "otelcol",
            &good
        ));
        let bytes = [
            hex::decode(&good.signature).expect("hex"),
            hex::decode(&good.signature_ml_dsa).expect("hex"),
        ]
        .concat();
        for at in [63, 65, 0] {
            let shifted = FloorPair {
                version: good.version.clone(),
                signature: hex::encode(&bytes[..at]),
                signature_ml_dsa: hex::encode(&bytes[at..]),
            };
            assert!(
                !verifies_pair(operator.public_key().as_ref(), &key, "otelcol", &shifted),
                "split at {at}"
            );
        }
    }

    /// A Client with both keys fetches [`PATH_ML_DSA`], not [`PATH`], and keeps what verifies
    /// there; a Client with the Ed25519 key alone fetches [`PATH`] as before.
    /// Verifies: SEC-post-quantum-hybrid
    #[tokio::test]
    async fn a_client_with_both_keys_fetches_the_floors_with_both_signatures() {
        hivevm_tls::install_ring_provider();
        let operator = keypair();
        let (ml_dsa, ml_dsa_public) = ml_dsa_keypair();
        let alone =
            ServedFloors::from([("otelcol".to_string(), signed(&operator, "otelcol", "3.0.0"))]);
        let pairs = FloorPairs::from([(
            "otelcol".to_string(),
            signed_pair(&operator, &ml_dsa, "otelcol", "2.0.0"),
        )]);
        let app = axum::Router::new()
            .route(
                PATH,
                axum::routing::get(move || {
                    let alone = alone.clone();
                    async move { axum::Json(alone) }
                }),
            )
            .route(
                PATH_ML_DSA,
                axum::routing::get(move || {
                    let pairs = pairs.clone();
                    async move { axum::Json(pairs) }
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let server = listener.local_addr().expect("addr");
        tokio::spawn(async move { axum::serve(listener, app).await.expect("serve") });
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(crate::config::init::FILE_NAME);
        std::fs::write(&path, format!("endpoint = \"ws://{server}/v1/opamp\"\n")).expect("write");
        let config = ClientConfig::load(&path).expect("config");

        let hybrid_dir = tempfile::tempdir().expect("tempdir");
        let hybrid = hybrid_file(hybrid_dir.path(), &operator, &ml_dsa_public);
        hybrid.update(&config).await;
        assert_eq!(hybrid.floor("otelcol"), Ok(Some("2.0.0".to_string())));

        let alone_dir = tempfile::tempdir().expect("tempdir");
        let floors = file(alone_dir.path(), &operator);
        floors.update(&config).await;
        assert_eq!(floors.floor("otelcol"), Ok(Some("3.0.0".to_string())));
    }

    /// Without ML-DSA-65 in the build, the capability passed as absent, a floor file handed an
    /// ML-DSA-65 key all the same never fetches [`PATH_ML_DSA`]: it fetches [`PATH`], and keeps
    /// nothing from it with that key (SEC-post-quantum-hybrid §29).
    /// Verifies: SEC-post-quantum-hybrid
    #[tokio::test]
    async fn without_ml_dsa_65_the_floors_with_both_signatures_are_never_fetched() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        hivevm_tls::install_ring_provider();
        let operator = keypair();
        let alone =
            ServedFloors::from([("otelcol".to_string(), signed(&operator, "otelcol", "3.0.0"))]);
        let hits = std::sync::Arc::new([AtomicUsize::new(0), AtomicUsize::new(0)]);
        let (plain, pairs) = (std::sync::Arc::clone(&hits), std::sync::Arc::clone(&hits));
        let app = axum::Router::new()
            .route(
                PATH,
                axum::routing::get(move || {
                    plain[0].fetch_add(1, Ordering::SeqCst);
                    let alone = alone.clone();
                    async move { axum::Json(alone) }
                }),
            )
            .route(
                PATH_ML_DSA,
                axum::routing::get(move || {
                    pairs[1].fetch_add(1, Ordering::SeqCst);
                    async move { axum::Json(FloorPairs::new()) }
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let server = listener.local_addr().expect("addr");
        tokio::spawn(async move { axum::serve(listener, app).await.expect("serve") });
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(crate::config::init::FILE_NAME);
        std::fs::write(&path, format!("endpoint = \"ws://{server}/v1/opamp\"\n")).expect("write");
        let config = ClientConfig::load(&path).expect("config");

        let floors = file(dir.path(), &operator).with_ml_dsa_key(
            Some(vec![0xab; hivevm_pki::ML_DSA_65_PUBLIC_KEY_LEN]),
            false,
        );
        floors.update(&config).await;
        assert_eq!(
            hits[0].load(Ordering::SeqCst),
            1,
            "the floors with one signature"
        );
        assert_eq!(hits[1].load(Ordering::SeqCst), 0, "never the pairs");
        assert_eq!(floors.floor("otelcol"), Ok(None));
    }
}
