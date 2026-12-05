//! Package delivery end to end (PKG-signed-packages-and-delivery): the real Server armed with a package store,
//! the real Client binary running a `command` Supervisor that consents to package updates — which
//! artifact it gets is the Server's choice, not this configuration's. The Client downloads the
//! offered artifact, verifies its content hash and Ed25519 signature, swaps it over the managed
//! binary, health-gates the restart, and reports `Installed` — visible in the fleet view.

mod common;

use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;

use fleet_server::fleet::{AgentView, AppState, PackageOffering};
use fleet_server::packages::{PackageStore, Platform};
use ring::signature::{Ed25519KeyPair, KeyPair};

/// Puts a Package into a ring aimed at the Agent type it is built for, with the artifact's signature
/// on the ring — where a signature lives (PKG-signed-packages-and-delivery) — and hands back the ring's name. A Package
/// reaches nobody by itself, so a test that wants one delivered has to say which ring the host is
/// in, and a Client installs nothing unsigned (PKG-signed-packages-and-delivery).
fn ring_holding_signed(
    state: &fleet_server::fleet::AppState,
    id: &fleet_server::packages::PackageId,
    signature: Option<(&fleet_server::packages::Platform, Vec<u8>)>,
) -> String {
    let deployments = state.deployment_store().expect("deployments are armed");
    let selector =
        std::collections::BTreeMap::from([("service.name".to_string(), id.agent_type.clone())]);
    deployments.put("stable", selector).expect("ring");
    // `replace`: a ring holds one Package per Agent type, so pointing it at another
    // version is a swap, which is exactly what a test walking through versions is doing.
    deployments
        .put_package("stable", id, true)
        .expect("package into the ring");
    // The signature is the entry's own (PKG-signed-packages-and-delivery).
    if let Some((platform, bytes)) = signature {
        state
            .packages()
            .expect("package delivery")
            .put_signature(id, platform, bytes)
            .expect("signature onto the entry");
    }
    "stable".to_string()
}

/// The Platform this test's Client will report about itself (PKG-signed-packages-and-delivery) — an artifact stored for
/// any other one would not fit it, and would rightly never be offered. `std::env::consts` is the
/// same source the Client reports from, and the store canonicalises both the same way.
fn this_host() -> Platform {
    Platform::new(std::env::consts::OS, std::env::consts::ARCH).expect("this host has a platform")
}

struct ClientUnderTest(Child);

impl Drop for ClientUnderTest {
    fn drop(&mut self) {
        common::stop_client(&mut self.0);
    }
}

async fn spawn_server(
    store: PackageStore,
) -> (std::net::SocketAddr, Arc<AppState>, tempfile::TempDir) {
    spawn_server_with(store, None).await
}

/// [`spawn_server`], serving `floors` to the fleet (PKG-versions-high-water-mark-floor).
async fn spawn_server_with(
    store: PackageStore,
    floors: Option<fleet_server::floors::PackageFloors>,
) -> (std::net::SocketAddr, Arc<AppState>, tempfile::TempDir) {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = Arc::new(
        AppState::new(dir.path().join("fleet-configs"))
            .expect("configs")
            .with_packages(Some(
                PackageOffering::new(dir.path(), store).expect("deployments"),
            ))
            .with_floors(floors.map(Arc::new)),
    );
    let app = fleet_server::agent_app(state.clone(), fleet_server::agent_cases::Admission::open());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        axum::serve(listener, app).await.expect("serve");
    });
    (addr, state, dir)
}

fn spawn_client(config_path: &Path) -> ClientUnderTest {
    ClientUnderTest(
        Command::new(env!("CARGO_BIN_EXE_supervisor"))
            .arg("--config")
            .arg(config_path)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn the client"),
    )
}

/// Finds an Agent by the operator's name for it — `service.instance.name` (CLT-agent-and-gateway-measures), which is the
/// `[[supervisor]]` block's `name`. The block below is deliberately named something other than its
/// program, so looking up by `service.name` would find nothing: that attribute is the Agent type,
/// and with no `service_name` set it falls back to the program's file name.
fn view<'a>(agents: &'a [AgentView], name: &str) -> Option<&'a AgentView> {
    agents.iter().find(|a| a.service_instance_name == name)
}

/// Verifies: PKG-signed-packages-and-delivery, G-10
#[tokio::test]
async fn a_signed_package_is_downloaded_verified_swapped_and_reported_installed() {
    // The artifact is the stub binary itself — a real executable that stays up when swapped in.
    let artifact = std::fs::read(env!("CARGO_BIN_EXE_stub_agent")).expect("read stub");
    let rng = ring::rand::SystemRandom::new();
    let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).expect("keygen");
    let keypair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).expect("keypair");
    let public_key_hex = hex::encode(keypair.public_key().as_ref());
    let signature = keypair
        .sign(&fleet_core::package::statement(
            "managed-agent",
            "2.0.0",
            &<sha2::Sha256 as sha2::Digest>::digest(&artifact),
        ))
        .as_ref()
        .to_vec();

    let store_dir = tempfile::tempdir().expect("store dir");
    let store = PackageStore::open(store_dir.path().to_path_buf()).expect("store");
    // The Set's identity states the Agent type it is built for (PKG-signed-packages-and-delivery): the
    // Supervisor below names its program `managed-agent` and sets no `service_name`, so that file
    // name is the type it reports.
    let set = fleet_server::packages::PackageId::new("managed-agent", "2.0.0").expect("package id");
    store.create(&set).expect("create package");
    store
        .put_entry(&set, &this_host(), artifact.clone())
        .expect("put entry");

    let (addr, state, dir) = spawn_server(store).await;

    // The managed binary starts as a copy of the stub, in the Supervisor's own `program/`
    // directory — which is what a bare `command` names, and what consents to the update
    // (CLT-plugins-act-through-the-core). The package swap replaces it there.
    let state_dir = dir.path().join("client-state");
    let program_dir = state_dir.join("supervisors/myagent/program");
    std::fs::create_dir_all(&program_dir).expect("create the program dir");
    let managed = program_dir.join("managed-agent");
    std::fs::copy(env!("CARGO_BIN_EXE_stub_agent"), &managed).expect("copy stub");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&managed, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    let marker = dir.path().join("marker");
    let toml = format!(
        concat!(
            "endpoint = \"ws://{addr}/v1/opamp\"\n",
            "state_dir = {state:?}\n",
            "heartbeat_interval_secs = 1\n\n",
            "[packages]\n",
            "verification_key = \"{key}\"\n\n",
            "[[supervisor]]\n",
            "type = \"command\"\n",
            "name = \"myagent\"\n",
            "apply_grace_secs = 1\n",
            "command = \"managed-agent\"\n",
            "args = [\"--touch\", {marker:?}]\n",
        ),
        addr = addr,
        state = state_dir.to_string_lossy(),
        key = public_key_hex,
        marker = marker.to_string_lossy(),
    );
    let config_path = dir.path().join("supervisor.toml");
    std::fs::write(&config_path, toml + &common::client_identity(dir.path()))
        .expect("write supervisor.toml");

    let _client = spawn_client(&config_path);

    // A saved Set reaches nobody (SRV-deployments-and-pinned-rollouts): the rollout act releases it, retried until the
    // Agent has reported and can be assigned — which is the decision, not an accident of the
    // test.
    common::wait_until("the rollout act to reach the agent", || {
        state
            .rollout_deployment(&ring_holding_signed(
                &state,
                &set,
                Some((&this_host(), signature.clone())),
            ))
            .ok()
            .filter(|assigned| *assigned >= 1)
            .map(|_| ())
    })
    .await;

    // The Agent connects, is offered the package, downloads and verifies it, swaps the binary,
    // and reports Installed at the offered version.
    common::wait_until("the package to be reported Installed", || {
        let snapshot = state.snapshot();
        let agent = view(&snapshot, "myagent")?;
        // The wire name is the Agent type (PKG-signed-packages-and-delivery §9) — the program's file name here, since
        // the block states no `service_name`, not the Supervisor's own name `myagent`.
        let package = agent.packages.iter().find(|p| p.name == "managed-agent")?;
        (package.status == "Installed" && package.version == "2.0.0").then_some(())
    })
    .await;

    // Name and type are the two things this block states separately, and they differ here: the
    // operator called the Supervisor `myagent`, its program is `managed-agent`, and with no
    // `service_name` set the program's file name is what the Agent reports as its type (CLT-agent-and-gateway-measures).
    let agent = view(&state.snapshot(), "myagent")
        .expect("the agent is found by the operator's name for it")
        .service_name
        .clone();
    assert_eq!(agent, "managed-agent");

    // The managed process ran the swapped-in binary (the marker exists) and the persisted record
    // survives — a restart is not re-offered the same package.
    assert!(marker.exists(), "the swapped binary ran");
    assert!(state_dir
        .join("supervisors/myagent/installed-package.json")
        .exists());
}

/// A Client holding both keys reports that it requires both signatures, is offered the pair the
/// Server builds from the entry's two signatures, verifies both on the staged bytes and installs
/// the package (PKG-signatures-hybrid-ml-dsa §7, §8 and §11).
/// Verifies: PKG-signatures-hybrid-ml-dsa
#[cfg(feature = "post-quantum")]
#[tokio::test]
async fn a_package_signed_with_both_keys_is_installed_by_a_client_holding_both() {
    let artifact = std::fs::read(env!("CARGO_BIN_EXE_stub_agent")).expect("read stub");
    let rng = ring::rand::SystemRandom::new();
    let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).expect("keygen");
    let keypair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).expect("keypair");
    let mut seed = [0u8; 32];
    ring::rand::SecureRandom::fill(&rng, &mut seed).expect("seed");
    let ml_dsa = ml_dsa::SigningKey::<ml_dsa::MlDsa65>::from_seed(&seed.into());
    let statement = fleet_core::package::statement(
        "managed-agent",
        "2.0.0",
        &<sha2::Sha256 as sha2::Digest>::digest(&artifact),
    );
    let signature = keypair.sign(&statement).as_ref().to_vec();
    let signature_ml_dsa = ml_dsa
        .expanded_key()
        .sign_randomized(&statement, b"", &mut ml_dsa::common::getrandom::SysRng)
        .expect("sign")
        .encode()
        .to_vec();

    let store_dir = tempfile::tempdir().expect("store dir");
    let store = PackageStore::open(store_dir.path().to_path_buf()).expect("store");
    let set = fleet_server::packages::PackageId::new("managed-agent", "2.0.0").expect("package id");
    store.create(&set).expect("create package");
    store
        .put_entry(&set, &this_host(), artifact.clone())
        .expect("put entry");
    let (addr, state, dir) = spawn_server(store).await;

    let state_dir = dir.path().join("client-state");
    let program_dir = state_dir.join("supervisors/myagent/program");
    std::fs::create_dir_all(&program_dir).expect("create the program dir");
    let managed = program_dir.join("managed-agent");
    std::fs::copy(env!("CARGO_BIN_EXE_stub_agent"), &managed).expect("copy stub");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&managed, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    let marker = dir.path().join("marker");
    let toml = format!(
        concat!(
            "endpoint = \"ws://{addr}/v1/opamp\"\n",
            "state_dir = {state:?}\n",
            "heartbeat_interval_secs = 1\n\n",
            "[packages]\n",
            "verification_key = \"{key}\"\n",
            "verification_key_ml_dsa = \"{ml_dsa_key}\"\n\n",
            "[[supervisor]]\n",
            "type = \"command\"\n",
            "name = \"myagent\"\n",
            "apply_grace_secs = 1\n",
            "command = \"managed-agent\"\n",
            "args = [\"--touch\", {marker:?}]\n",
        ),
        addr = addr,
        state = state_dir.to_string_lossy(),
        key = hex::encode(keypair.public_key().as_ref()),
        ml_dsa_key = hex::encode(ml_dsa.expanded_key().verifying_key().encode()),
        marker = marker.to_string_lossy(),
    );
    let config_path = dir.path().join("supervisor.toml");
    std::fs::write(&config_path, toml + &common::client_identity(dir.path()))
        .expect("write supervisor.toml");

    let _client = spawn_client(&config_path);

    let deployment = ring_holding_signed(&state, &set, None);
    state
        .packages()
        .expect("package delivery")
        .put_signatures(&set, &this_host(), signature, Some(signature_ml_dsa))
        .expect("the pair onto the entry");
    common::wait_until("the rollout act to reach the agent", || {
        state
            .rollout_deployment(&deployment)
            .ok()
            .filter(|assigned| *assigned >= 1)
            .map(|_| ())
    })
    .await;

    common::wait_until("the package to be reported Installed", || {
        let snapshot = state.snapshot();
        let agent = view(&snapshot, "myagent")?;
        let package = agent.packages.iter().find(|p| p.name == "managed-agent")?;
        (package.status == "Installed" && package.version == "2.0.0").then_some(())
    })
    .await;
    let snapshot = state.snapshot();
    let agent = view(&snapshot, "myagent").expect("the agent");
    assert_eq!(
        agent
            .non_identifying_attributes
            .get(fleet_core::package::SIGNATURE_ATTRIBUTE)
            .map(String::as_str),
        Some(fleet_core::package::SIGNATURE_HYBRID),
        "the Agent says it requires both signatures"
    );
    assert!(marker.exists(), "the swapped binary ran");
}

/// CLT-plugins-act-through-the-core §33's preflight, reached through the `command` kind's own configuration: `version_args`
/// is the arguments an operator has declared safe to invoke the program with, so they are also
/// what proves a *staged* program runs before the running one is stopped.
///
/// The stub is asked to exit non-zero on them — what a binary this host's libc cannot satisfy
/// does, with the dynamic linker's message in place of the stub's silence. The package must be
/// refused with that message and nothing may be recorded as installed. Without the wiring the
/// swap itself would be the first thing to try the new binary, and this would report `Installed`.
/// Verifies: CLT-plugins-act-through-the-core
#[tokio::test]
async fn a_package_that_fails_the_configured_version_check_is_refused() {
    let artifact = std::fs::read(env!("CARGO_BIN_EXE_stub_agent")).expect("read stub");
    // Signed, as everything a Client installs is (PKG-signed-packages-and-delivery): the refusal under test is the version
    // check's, not the signature policy's.
    let rng = ring::rand::SystemRandom::new();
    let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).expect("keygen");
    let keypair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).expect("keypair");
    let public_key_hex = hex::encode(keypair.public_key().as_ref());
    let signature = keypair
        .sign(&fleet_core::package::statement(
            "managed-agent",
            "2.0.0",
            &<sha2::Sha256 as sha2::Digest>::digest(&artifact),
        ))
        .as_ref()
        .to_vec();

    let store_dir = tempfile::tempdir().expect("store dir");
    let store = PackageStore::open(store_dir.path().to_path_buf()).expect("store");
    let set = fleet_server::packages::PackageId::new("managed-agent", "2.0.0").expect("package id");
    store.create(&set).expect("create package");
    store
        .put_entry(&set, &this_host(), artifact)
        .expect("put entry");

    let (addr, state, dir) = spawn_server(store).await;

    let state_dir = dir.path().join("client-state");
    let program_dir = state_dir.join("supervisors/myagent/program");
    std::fs::create_dir_all(&program_dir).expect("create the program dir");
    let managed = program_dir.join("managed-agent");
    std::fs::copy(env!("CARGO_BIN_EXE_stub_agent"), &managed).expect("copy stub");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&managed, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    let marker = dir.path().join("marker");
    // `--exit-code 1` is both the version check and the refusal: the same arguments the probe
    // already runs after every swap, failing the way an unrunnable build fails. The supervised
    // process itself is started with `--touch` and is untouched by any of it.
    let toml = format!(
        concat!(
            "endpoint = \"ws://{addr}/v1/opamp\"\n",
            "state_dir = {state:?}\n",
            "heartbeat_interval_secs = 1\n\n",
            "[packages]\n",
            "verification_key = \"{key}\"\n\n",
            "[[supervisor]]\n",
            "type = \"command\"\n",
            "name = \"myagent\"\n",
            "apply_grace_secs = 1\n",
            "command = \"managed-agent\"\n",
            "args = [\"--touch\", {marker:?}]\n",
            "version_args = [\"--exit-code\", \"1\"]\n",
        ),
        addr = addr,
        state = state_dir.to_string_lossy(),
        key = public_key_hex,
        marker = marker.to_string_lossy(),
    );
    let config_path = dir.path().join("supervisor.toml");
    std::fs::write(&config_path, toml + &common::client_identity(dir.path()))
        .expect("write supervisor.toml");

    let _client = spawn_client(&config_path);

    common::wait_until("the rollout act to reach the agent", || {
        state
            .rollout_deployment(&ring_holding_signed(
                &state,
                &set,
                Some((&this_host(), signature.clone())),
            ))
            .ok()
            .filter(|assigned| *assigned >= 1)
            .map(|_| ())
    })
    .await;

    let error = common::wait_until("the package to be reported InstallFailed", || {
        let snapshot = state.snapshot();
        let agent = view(&snapshot, "myagent")?;
        // The wire name is the Agent type (PKG-signed-packages-and-delivery §9) — the program's file name here, since
        // the block states no `service_name`, not the Supervisor's own name `myagent`.
        let package = agent.packages.iter().find(|p| p.name == "managed-agent")?;
        (package.status == "InstallFailed").then(|| package.error.clone())
    })
    .await;

    // The refusal carries what the program said rather than an exit status: a real one names the
    // library or the symbol version, which is the whole reason the check runs the program at all.
    assert!(
        error.contains("does not run on this host"),
        "the refusal names the preflight: {error:?}"
    );

    // Nothing was installed, and the process the operator configured ran throughout.
    assert!(
        !state_dir
            .join("supervisors/myagent/installed-package.json")
            .exists(),
        "a refused package records no installation"
    );
    assert!(marker.exists(), "the configured process kept running");
}

/// The Client fetches the floor its Server serves, keeps it in `package-floors.json`, and refuses
/// a validly signed package below it before downloading anything: the Supervisor reports it
/// `InstallFailed`, naming the version and the floor, and the program it runs keeps running.
/// Verifies: PKG-versions-high-water-mark-floor
#[tokio::test]
async fn a_signed_package_below_the_floor_the_server_serves_is_refused() {
    let artifact = std::fs::read(env!("CARGO_BIN_EXE_stub_agent")).expect("read stub");
    let rng = ring::rand::SystemRandom::new();
    let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).expect("keygen");
    let keypair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).expect("keypair");
    let public_key_hex = hex::encode(keypair.public_key().as_ref());
    let signature = keypair
        .sign(&fleet_core::package::statement(
            "managed-agent",
            "2.0.0",
            &<sha2::Sha256 as sha2::Digest>::digest(&artifact),
        ))
        .as_ref()
        .to_vec();
    let floor = keypair
        .sign(&fleet_core::package::floor_statement(
            "managed-agent",
            "3.0.0",
        ))
        .as_ref()
        .to_vec();

    let store_dir = tempfile::tempdir().expect("store dir");
    let store = PackageStore::open(store_dir.path().to_path_buf()).expect("store");
    let set = fleet_server::packages::PackageId::new("managed-agent", "2.0.0").expect("package id");
    store.create(&set).expect("create package");
    store
        .put_entry(&set, &this_host(), artifact)
        .expect("put entry");
    let floors_dir = tempfile::tempdir().expect("floors dir");
    let floors = fleet_server::floors::PackageFloors::open(Box::new(
        fleet_server::fs::FsFloorStore::open(floors_dir.path()),
    ))
    .expect("floors");
    floors
        .put("managed-agent", "3.0.0", floor.clone())
        .expect("floor");

    let (addr, state, dir) = spawn_server_with(store, Some(floors)).await;

    let state_dir = dir.path().join("client-state");
    let program_dir = state_dir.join("supervisors/myagent/program");
    std::fs::create_dir_all(&program_dir).expect("create the program dir");
    let managed = program_dir.join("managed-agent");
    std::fs::copy(env!("CARGO_BIN_EXE_stub_agent"), &managed).expect("copy stub");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&managed, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    let marker = dir.path().join("marker");
    let toml = format!(
        concat!(
            "endpoint = \"ws://{addr}/v1/opamp\"\n",
            "state_dir = {state:?}\n",
            "heartbeat_interval_secs = 1\n\n",
            "[packages]\n",
            "verification_key = \"{key}\"\n\n",
            "[[supervisor]]\n",
            "type = \"command\"\n",
            "name = \"myagent\"\n",
            "apply_grace_secs = 1\n",
            "command = \"managed-agent\"\n",
            "args = [\"--touch\", {marker:?}]\n",
        ),
        addr = addr,
        state = state_dir.to_string_lossy(),
        key = public_key_hex,
        marker = marker.to_string_lossy(),
    );
    let config_path = dir.path().join("supervisor.toml");
    std::fs::write(&config_path, toml + &common::client_identity(dir.path()))
        .expect("write supervisor.toml");

    let _client = spawn_client(&config_path);

    common::wait_until("the rollout act to reach the agent", || {
        state
            .rollout_deployment(&ring_holding_signed(
                &state,
                &set,
                Some((&this_host(), signature.clone())),
            ))
            .ok()
            .filter(|assigned| *assigned >= 1)
            .map(|_| ())
    })
    .await;

    let error = common::wait_until("the package to be reported InstallFailed", || {
        let snapshot = state.snapshot();
        let agent = view(&snapshot, "myagent")?;
        let package = agent.packages.iter().find(|p| p.name == "managed-agent")?;
        (package.status == "InstallFailed").then(|| package.error.clone())
    })
    .await;
    assert!(
        error.contains("2.0.0") && error.contains("3.0.0"),
        "the reason names the version and the floor: {error}"
    );
    let kept: serde_json::Value = serde_json::from_slice(
        &std::fs::read(state_dir.join("package-floors.json")).expect("the floors file"),
    )
    .expect("json");
    assert_eq!(
        kept["managed-agent"],
        serde_json::json!({ "version": "3.0.0", "signature": hex::encode(&floor) })
    );
    assert!(
        !state_dir
            .join("supervisors/myagent/installed-package.json")
            .exists(),
        "nothing was installed"
    );
    assert!(marker.exists(), "the program it runs keeps running");
}
