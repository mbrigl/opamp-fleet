//! The Packages tab of the bundled UI, its JavaScript run in headless Chromium against the real
//! Operator plane (DEV-tests-nextest-sensor-chromium §20): a Package created and an Entry
//! uploaded from the file input, the signing file the page writes, an `opamp-fleet-signing-v1`
//! and an `opamp-fleet-signing-v2` file imported, and the states of both signatures the page
//! shows. Each test fails on an error the page recorded (§18).

mod browser;
mod support;

use std::sync::Arc;

use browser::Ui;
use fleet_server::domain::packages::PackageStore;
use fleet_server::fleet::{AppState, PackageOffering};
use support::{TestServer, AGENT_TYPE};

/// The SHA-256 of `bytes`.
fn sha256(bytes: &[u8]) -> Vec<u8> {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes).to_vec()
}

/// The two keys an operator signs with, whose public halves the Server checks with.
struct Keys {
    ed25519: ring::signature::Ed25519KeyPair,
    ml_dsa: ml_dsa::SigningKey<ml_dsa::MlDsa65>,
}

impl Keys {
    fn new() -> Self {
        use ring::rand::SecureRandom as _;
        let rng = ring::rand::SystemRandom::new();
        let pkcs8 = ring::signature::Ed25519KeyPair::generate_pkcs8(&rng).expect("keygen");
        let mut seed = [0u8; 32];
        rng.fill(&mut seed).expect("seed");
        Keys {
            ed25519: ring::signature::Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).expect("key"),
            ml_dsa: ml_dsa::SigningKey::<ml_dsa::MlDsa65>::from_seed(&seed.into()),
        }
    }

    /// The hex Ed25519 signature over the statement of `version`'s artifact of SHA-256 `hash`.
    fn ed25519(&self, version: &str, hash: &[u8]) -> String {
        let statement = fleet_protocol::package::statement(AGENT_TYPE, version, hash);
        hex::encode(self.ed25519.sign(&statement).as_ref())
    }

    /// The hex ML-DSA-65 signature over the same statement.
    fn ml_dsa(&self, version: &str, hash: &[u8]) -> String {
        let statement = fleet_protocol::package::statement(AGENT_TYPE, version, hash);
        hex::encode(
            self.ml_dsa
                .expanded_key()
                .sign_randomized(&statement, b"", &mut ml_dsa::common::getrandom::SysRng)
                .expect("sign")
                .encode(),
        )
    }
}

/// The real Operator plane, its package store checking both signatures against `keys`, as
/// `[packages] verification_key` and `verification_key_ml_dsa` arm it.
async fn spawn_checking(keys: &Keys) -> TestServer {
    hivevm_tls::install_ring_provider();
    let dir = tempfile::tempdir().expect("tempdir");
    let ed25519 = ring::signature::KeyPair::public_key(&keys.ed25519)
        .as_ref()
        .to_vec();
    let ml_dsa = fleet_protocol::package::pair::MlDsa65Key::from_bytes(
        &keys.ml_dsa.expanded_key().verifying_key().encode(),
    )
    .expect("public key");
    let store = PackageStore::open(dir.path().join("packages"))
        .expect("store")
        .with_verifier(Some(Box::new(fleet_server::config::Ed25519Verifier::new(
            ed25519,
        ))))
        .with_ml_dsa_verifier(Some(Box::new(fleet_server::config::MlDsa65Verifier::new(
            ml_dsa,
        ))));
    let state = Arc::new(
        AppState::new(dir.path().join("fleet-configs"))
            .expect("configs")
            .with_packages(Some(
                PackageOffering::new(&dir.path().join("packages"), store).expect("deployments"),
            )),
    );
    let (addr, rest_addr) = support::serve(
        state.clone(),
        fleet_server::agent_plane::agent_cases::Admission::open(),
    )
    .await;
    TestServer {
        addr,
        rest_addr,
        state,
        _dir: dir,
    }
}

/// The URL of `version`'s Package on the REST API.
fn package_url(server: &TestServer, version: &str) -> String {
    format!(
        "http://{}/api/v1/packages/{AGENT_TYPE}/{version}",
        server.rest_addr
    )
}

/// Creates `version`'s Package through the REST API and uploads an Entry of `bytes` for each
/// platform `os/arch`.
async fn store_package(server: &TestServer, version: &str, entries: &[(&str, &[u8])]) {
    let client = reqwest::Client::new();
    let created = client
        .put(package_url(server, version))
        .json(&serde_json::json!({}))
        .send()
        .await
        .expect("create the package");
    assert_eq!(created.status(), 200);
    for (platform, bytes) in entries {
        let uploaded = client
            .put(format!(
                "{}/entries/{platform}",
                package_url(server, version)
            ))
            .header("content-type", "application/octet-stream")
            .body(bytes.to_vec())
            .send()
            .await
            .expect("upload an entry");
        assert_eq!(uploaded.status(), 200, "{platform}");
    }
}

/// `version`'s Package as the REST API answers it.
async fn package(server: &TestServer, version: &str) -> serde_json::Value {
    reqwest::get(package_url(server, version))
        .await
        .expect("get the package")
        .json()
        .await
        .expect("json")
}

/// The Entry `os/arch` of `package`.
fn entry<'a>(package: &'a serde_json::Value, platform: &str) -> &'a serde_json::Value {
    package["entries"]
        .as_array()
        .expect("entries")
        .iter()
        .find(|e| {
            format!(
                "{}/{}",
                e["os"].as_str().unwrap(),
                e["arch"].as_str().unwrap()
            ) == platform
        })
        .unwrap_or_else(|| panic!("no entry {platform} in {package}"))
}

/// The page's expression of the entries of the current Package: each as its platform followed
/// by the text of its signature pills.
const ENTRY_PILLS: &str = "JSON.stringify([...document.querySelectorAll('#set-entries > .chip')]
    .map((c) => [c.querySelector('.platform').textContent,
                 ...[...c.querySelectorAll('.sig .pill')].map((p) => p.textContent)]))";

/// The page's expression of the text of the row of `version`'s Package in the table.
fn row(version: &str) -> String {
    format!(
        "(document.querySelector('#sets tr[data-key=\"{AGENT_TYPE}@{version}\"]') || {{}}).innerText"
    )
}

/// Opens the Packages tab of `server`'s UI, waits for the row of `version`, and selects it.
async fn select_package(server: &TestServer, version: &str) -> Ui {
    let ui = Ui::open(&format!("http://{}/#packages", server.rest_addr)).await;
    ui.wait_for(
        &format!("the row of {version} the API lists"),
        &format!("{} !== undefined", row(version)),
    )
    .await;
    ui.click(&format!(
        "#sets tr[data-key=\"{AGENT_TYPE}@{version}\"] a.name"
    ))
    .await;
    ui.wait_for(
        "the form of the selected package",
        "document.getElementById('set-detail').style.display === 'block' \
         && !document.getElementById('set-sig-import').disabled",
    )
    .await;
    ui
}

/// Chooses a signing file holding `file` and imports it, then waits until the entries show
/// `pills`, as [`ENTRY_PILLS`] reads them, and answers the import's result.
async fn import(ui: &Ui, file: &serde_json::Value, pills: &serde_json::Value) -> String {
    import_text(ui, &file.to_string(), pills).await
}

/// [`import`] of a signing file of the bytes `text`.
async fn import_text(ui: &Ui, text: &str, pills: &serde_json::Value) -> String {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("signed.json");
    std::fs::write(&path, text).expect("write the signing file");
    ui.choose_file("#set-sig-file", &path).await;
    ui.click("#set-sig-import").await;
    ui.wait_for(
        "the import's result",
        "document.getElementById('set-sig-result').textContent !== ''",
    )
    .await;
    ui.wait_for(
        &format!("the entries showing {pills}"),
        &format!("{ENTRY_PILLS} === JSON.stringify({pills})"),
    )
    .await;
    ui.eval("document.getElementById('set-sig-result').textContent")
        .await
}

/// The operator creates a Package on the Packages tab and uploads its Entry from the file input:
/// the artifact's name fills the agent type, the version and the platform, and OK writes the
/// Package and `PUT`s the file's bytes, which the Server stores under their SHA-256. The list
/// then shows the Package from the API, unsigned.
/// Verifies: DEV-tests-nextest-sensor-chromium, PKG-signed-packages-and-delivery, G-10
#[tokio::test]
async fn the_packages_tab_creates_a_package_and_uploads_an_entry_from_the_file_input() {
    let server = support::spawn().await;
    let ui = Ui::open(&format!("http://{}/#packages", server.rest_addr)).await;

    ui.click("#set-create").await;
    ui.wait_for(
        "the form of a new package",
        "document.getElementById('set-detail').style.display === 'block'",
    )
    .await;
    let dir = tempfile::tempdir().expect("tempdir");
    let artifact = dir
        .path()
        .join(format!("{AGENT_TYPE}_1.2.3_linux_amd64.7z"));
    let bytes = b"the artifact's bytes, \x00\xff binary";
    std::fs::write(&artifact, bytes).expect("write the artifact");
    ui.choose_file("#entry-file", &artifact).await;
    ui.wait_for(
        "the fields the artifact's name fills",
        &format!(
            "document.getElementById('set-type').value === '{AGENT_TYPE}' \
             && document.getElementById('set-version').value === '1.2.3' \
             && document.getElementById('entry-os').value === 'linux' \
             && document.getElementById('entry-arch').value === 'amd64'"
        ),
    )
    .await;
    ui.click("#set-ok").await;
    ui.wait_for(
        "the new package in the list, its form closed",
        &format!(
            "({}).includes('linux-amd64') \
             && document.getElementById('set-detail').style.display === 'none'",
            row("1.2.3")
        ),
    )
    .await;

    let row_text: String = ui.eval(&row("1.2.3")).await;
    assert!(row_text.contains("1 of 1 unsigned"), "{row_text:?}");
    let count: String = ui
        .eval("document.getElementById('package-count').textContent")
        .await;
    assert_eq!(count, "1");
    let error: String = ui
        .eval("document.getElementById('set-error').textContent")
        .await;
    assert_eq!(error, "", "OK reported a refusal");
    let stored = package(&server, "1.2.3").await;
    let entry = entry(&stored, "linux/amd64");
    assert_eq!(
        entry["content_hash"],
        hex::encode(sha256(bytes)),
        "the bytes as uploaded"
    );
    assert_eq!(entry["size"], bytes.len());
    assert_eq!(entry["signature_state"], "missing");
    ui.finish().await;
}

/// The operator uninstalls a Package from a Deployment on the Deployments tab: the button asks
/// first, then marks the Deployment, which lists no Package for the type and shows that it
/// uninstalls it (PKG-uninstall-explicit-until-put-back §1 and §3). Declining the question changes
/// nothing.
/// Verifies: DEV-tests-nextest-sensor-chromium, PKG-uninstall-explicit-until-put-back, G-10
#[tokio::test]
async fn the_deployments_tab_uninstalls_a_package_after_asking() {
    let server = support::spawn().await;
    store_package(&server, "1.2.3", &[("linux/amd64", b"bytes")]).await;
    let client = reqwest::Client::new();
    let deployment = format!("http://{}/api/v1/deployments/stable", server.rest_addr);
    let put = client
        .put(&deployment)
        .json(&serde_json::json!({ "selector": { "channel": "stable" } }))
        .send()
        .await
        .expect("put the deployment");
    assert_eq!(put.status(), 200);
    let held = client
        .put(format!("{deployment}/packages/{AGENT_TYPE}/1.2.3"))
        .send()
        .await
        .expect("put the package");
    assert_eq!(held.status(), 200);

    let ui = Ui::open(&format!("http://{}/#deployments", server.rest_addr)).await;
    ui.wait_for(
        "the row of the deployment",
        "!!document.querySelector('#deps tr[data-name=\"stable\"]')",
    )
    .await;
    ui.click("#deps tr[data-name=\"stable\"] a.name").await;
    ui.wait_for(
        "the uninstall button of the package",
        "!!document.querySelector('#dep-packages .dep-pkg-uninstall')",
    )
    .await;
    let _: bool = ui.eval("(window.confirm = () => false, true)").await;
    ui.click("#dep-packages .dep-pkg-uninstall").await;
    let kept: serde_json::Value = client
        .get(&deployment)
        .send()
        .await
        .expect("get")
        .json()
        .await
        .expect("json");
    assert_eq!(
        kept["removals"],
        serde_json::json!([]),
        "declined: nothing changed"
    );

    let _: bool = ui.eval("(window.confirm = () => true, true)").await;
    ui.click("#dep-packages .dep-pkg-uninstall").await;
    ui.wait_for(
        "the mark on the deployment's row",
        &format!(
            "(document.querySelector('#deps tr[data-name=\"stable\"]') || {{}}).innerText \
             .includes('uninstalls {AGENT_TYPE}')"
        ),
    )
    .await;
    let marked: serde_json::Value = client
        .get(&deployment)
        .send()
        .await
        .expect("get")
        .json()
        .await
        .expect("json");
    assert_eq!(marked["packages"], serde_json::json!([]));
    assert_eq!(marked["removals"], serde_json::json!([AGENT_TYPE]));
    let error: String = ui
        .eval("document.getElementById('dep-error').textContent")
        .await;
    assert_eq!(error, "");
    ui.finish().await;
}

/// The page writes the signing file `opamp-fleet-signing-v1` from what it read, and imports it
/// signed with Ed25519 alone: the entry whose SHA-256 the file names gets its signature, valid,
/// and an entry of another SHA-256 is skipped and named. No entry carries ML-DSA-65, so no
/// "no ML-DSA-65" pill shows.
/// Verifies: DEV-tests-nextest-sensor-chromium, PKG-signed-packages-and-delivery, G-10
#[tokio::test]
async fn the_packages_tab_writes_the_signing_file_and_imports_it_signed_with_ed25519() {
    let keys = Keys::new();
    let server = spawn_checking(&keys).await;
    let linux: &[u8] = b"linux artifact";
    let windows: &[u8] = b"windows artifact";
    store_package(
        &server,
        "1.0.0",
        &[("linux/amd64", linux), ("windows/amd64", windows)],
    )
    .await;
    let mut ui = select_package(&server, "1.0.0").await;
    let row_text: String = ui.eval(&row("1.0.0")).await;
    assert!(row_text.contains("2 of 2 unsigned"), "{row_text:?}");

    let written: serde_json::Value =
        serde_json::from_slice(&ui.download("#set-signing").await).expect("the signing file");
    assert_eq!(
        written,
        serde_json::json!({
            "format": "opamp-fleet-signing-v1",
            "agent_type": AGENT_TYPE,
            "version": "1.0.0",
            "entries": [
                { "os": "linux", "arch": "amd64", "sha256": hex::encode(sha256(linux)) },
                { "os": "windows", "arch": "amd64", "sha256": hex::encode(sha256(windows)) },
            ],
        })
    );

    // The operator signs the file; its Windows entry names other bytes than the stored ones.
    let mut signed = written.clone();
    let other = sha256(b"other windows bytes");
    signed["entries"][0]["signature"] = keys.ed25519("1.0.0", &sha256(linux)).into();
    signed["entries"][1]["sha256"] = hex::encode(&other).into();
    signed["entries"][1]["signature"] = keys.ed25519("1.0.0", &other).into();
    let result = import(
        &ui,
        &signed,
        &serde_json::json!([["linux-amd64", "🔏 valid"], ["windows-amd64", "unsigned"]]),
    )
    .await;

    assert_eq!(
        result,
        format!(
            "{AGENT_TYPE}@1.0.0\n\
             linux/amd64: recorded — Ed25519 valid, ML-DSA-65 missing\n\
             windows/amd64: the SHA-256 is not this entry's — skipped"
        )
    );
    let row_text: String = ui.eval(&row("1.0.0")).await;
    assert!(row_text.contains("1 of 2 unsigned"), "{row_text:?}");
    let stored = package(&server, "1.0.0").await;
    assert_eq!(entry(&stored, "linux/amd64")["signature_state"], "valid");
    assert_eq!(
        entry(&stored, "linux/amd64")["signature_ml_dsa_state"],
        "missing"
    );
    assert_eq!(
        entry(&stored, "windows/amd64")["signature_state"],
        "missing"
    );
    ui.finish().await;
}

/// The page imports an `opamp-fleet-signing-v2` file and writes each entry's pair: the entries
/// show the state of each signature, valid or invalid, and a v2 entry without its ML-DSA-65
/// signature is written with Ed25519 alone, named in the result, and shows the "no ML-DSA-65"
/// pill now that the fleet uses ML-DSA-65.
/// Verifies: DEV-tests-nextest-sensor-chromium, SEC-post-quantum-hybrid, G-10
#[tokio::test]
async fn the_packages_tab_imports_a_v2_signing_file_and_shows_both_signatures_states() {
    let keys = Keys::new();
    let server = spawn_checking(&keys).await;
    let amd64: &[u8] = b"amd64 artifact";
    let arm64: &[u8] = b"arm64 artifact";
    let windows: &[u8] = b"windows artifact";
    store_package(
        &server,
        "2.0.0",
        &[
            ("linux/amd64", amd64),
            ("linux/arm64", arm64),
            ("windows/amd64", windows),
        ],
    )
    .await;
    let ui = select_package(&server, "2.0.0").await;

    let line = |os: &str, arch: &str, bytes: &[u8]| {
        serde_json::json!({
            "os": os, "arch": arch,
            "sha256": hex::encode(sha256(bytes)),
            "signature": keys.ed25519("2.0.0", &sha256(bytes)),
        })
    };
    let mut both = line("linux", "amd64", amd64);
    both["signature_ml_dsa"] = keys.ml_dsa("2.0.0", &sha256(amd64)).into();
    let lone = line("linux", "arm64", arm64);
    let mut wrong = line("windows", "amd64", windows);
    wrong["signature_ml_dsa"] = keys.ml_dsa("2.0.0", &sha256(b"the bytes before")).into();
    let file = serde_json::json!({
        "format": "opamp-fleet-signing-v2",
        "agent_type": AGENT_TYPE,
        "version": "2.0.0",
        "entries": [both, lone, wrong],
    });
    let result = import(
        &ui,
        &file,
        &serde_json::json!([
            ["linux-amd64", "🔏 valid", "ML-DSA-65 valid"],
            ["linux-arm64", "🔏 valid", "no ML-DSA-65"],
            ["windows-amd64", "🔏 valid", "⚠ ML-DSA-65 invalid"],
        ]),
    )
    .await;

    assert_eq!(
        result,
        format!(
            "{AGENT_TYPE}@2.0.0\n\
             linux/amd64: recorded — Ed25519 valid, ML-DSA-65 valid\n\
             linux/arm64: recorded — Ed25519 valid, ML-DSA-65 missing — the file carries no \
             signature_ml_dsa for linux/arm64, so it was written with Ed25519 alone\n\
             windows/amd64: recorded — Ed25519 valid, ML-DSA-65 invalid"
        )
    );
    let row_text: String = ui.eval(&row("2.0.0")).await;
    assert!(row_text.contains("⚠ 1 ML-DSA-65 invalid"), "{row_text:?}");
    let stored = package(&server, "2.0.0").await;
    for (platform, state) in [
        ("linux/amd64", "valid"),
        ("linux/arm64", "missing"),
        ("windows/amd64", "invalid"),
    ] {
        assert_eq!(
            entry(&stored, platform)["signature_state"],
            "valid",
            "{platform}"
        );
        assert_eq!(
            entry(&stored, platform)["signature_ml_dsa_state"],
            state,
            "{platform}"
        );
    }
    ui.finish().await;
}

/// The page imports each fixed example of `fleet-protocol` and writes its signatures: the v1
/// example with Ed25519 alone, the v2 example with both. The Server holds no key, so each is
/// `unchecked` (DEV-libraries-packaged-before-published §16).
/// Verifies: DEV-tests-nextest-sensor-chromium, DEV-libraries-packaged-before-published, G-10
#[tokio::test]
async fn the_packages_tab_imports_each_fixed_example() {
    let server = support::spawn().await;
    let artifact: &[u8] = b"the artifact of the example";
    store_package(&server, "1.2.3", &[("linux/amd64", artifact)]).await;
    let ui = select_package(&server, "1.2.3").await;

    let v1 = include_str!("../../fleet-protocol/examples/signing-file-v1.json");
    let result = import_text(&ui, v1, &serde_json::json!([["linux-amd64", "🔏 signed"]])).await;
    assert_eq!(
        result,
        format!(
            "{AGENT_TYPE}@1.2.3\n\
             linux/amd64: recorded — Ed25519 unchecked, ML-DSA-65 missing"
        )
    );

    let v2 = include_str!("../../fleet-protocol/examples/signing-file-v2.json");
    let result = import_text(
        &ui,
        v2,
        &serde_json::json!([["linux-amd64", "🔏 signed", "ML-DSA-65 signed"]]),
    )
    .await;
    assert_eq!(
        result,
        format!(
            "{AGENT_TYPE}@1.2.3\n\
             linux/amd64: recorded — Ed25519 unchecked, ML-DSA-65 unchecked"
        )
    );
    let stored = package(&server, "1.2.3").await;
    let example: serde_json::Value = serde_json::from_str(v2).expect("json");
    assert_eq!(
        entry(&stored, "linux/amd64")["signature"],
        example["entries"][0]["signature"]
    );
    ui.finish().await;
}

/// The page refuses a signing file with a field it does not know, at the top or in an entry, and
/// a v1 file whose entry carries `signature_ml_dsa`, as `opamp-fleetctl` refuses them: it names
/// the field and sends no request, so the entry stays unsigned
/// (DEV-libraries-packaged-before-published §12, SEC-post-quantum-hybrid §28).
/// Verifies: DEV-tests-nextest-sensor-chromium, DEV-libraries-packaged-before-published, G-10
#[tokio::test]
async fn the_packages_tab_refuses_a_field_it_does_not_know_and_sends_nothing() {
    let server = support::spawn().await;
    let artifact: &[u8] = b"the artifact of the example";
    store_package(&server, "1.2.3", &[("linux/amd64", artifact)]).await;
    let ui = select_package(&server, "1.2.3").await;

    let example: serde_json::Value = serde_json::from_str(include_str!(
        "../../fleet-protocol/examples/signing-file-v1.json"
    ))
    .expect("json");
    let v2: serde_json::Value = serde_json::from_str(include_str!(
        "../../fleet-protocol/examples/signing-file-v2.json"
    ))
    .expect("json");
    let mut top = example.clone();
    top["deployment"] = "edge".into();
    let mut in_an_entry = example.clone();
    in_an_entry["entries"][0]["size"] = 7.into();
    let mut ml_dsa_in_v1 = example.clone();
    ml_dsa_in_v1["entries"][0]["signature_ml_dsa"] = v2["entries"][0]["signature_ml_dsa"].clone();
    for (case, file, expected) in [
        (
            "top",
            &top,
            "signed.json: the field \"deployment\" is not one of a signing file — nothing imported",
        ),
        (
            "entry",
            &in_an_entry,
            "signed.json: linux/amd64: the field \"size\" is not one of a signing file's entry — \
             nothing imported",
        ),
        (
            "signature_ml_dsa in v1",
            &ml_dsa_in_v1,
            "signed.json: linux/amd64: signature_ml_dsa belongs to \"opamp-fleet-signing-v2\", \
             not \"opamp-fleet-signing-v1\" — nothing imported",
        ),
    ] {
        let result = import(&ui, file, &serde_json::json!([["linux-amd64", "unsigned"]])).await;
        assert_eq!(result, expected, "{case}");
        let stored = package(&server, "1.2.3").await;
        assert_eq!(
            entry(&stored, "linux/amd64")["signature_state"],
            "missing",
            "{case}: no request was sent"
        );
        ui.eval::<bool>("(document.getElementById('set-sig-result').textContent = '', true)")
            .await;
    }
    ui.finish().await;
}

/// With `CHROME` naming a path where no browser is, the start fails and names the command that
/// installs Chromium; it does not skip (DEV-tests-nextest-sensor-chromium §17).
/// Verifies: DEV-tests-nextest-sensor-chromium
#[tokio::test]
async fn with_chrome_naming_a_missing_path_the_start_fails_and_names_the_install_command() {
    let dir = tempfile::tempdir().expect("tempdir");
    let missing = dir.path().join("no-chromium-here");
    let Err(why) = Ui::open_with(Some(missing.clone().into()), "about:blank").await else {
        panic!("a browser started from {}", missing.display());
    };
    assert!(why.contains(browser::INSTALL), "{why}");
    assert!(why.contains(&missing.display().to_string()), "{why}");
}
