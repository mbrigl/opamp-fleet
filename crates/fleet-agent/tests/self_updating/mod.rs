//! What a test of the Client's self-update needs besides the Client under test
//! (CLT-self-update-one-lifecycle): the operator's signing key, a Package of the Client's own type
//! in a ring, and a Client built as a newer version to offer it. The end-to-end self-update test
//! and the service smoke test share it.

use std::path::{Path, PathBuf};
use std::process::Command;

use fleet_agent::service::layout::BINARY_FILENAME as CLIENT_BINARY;
use fleet_server::domain::packages::{PackageId, Platform};

/// The Platform this test's Client will report about itself (PKG-signed-packages-and-delivery) —
/// the Server offers only the artifact that fits the machine, so a self-update test has to store
/// one for this one.
#[allow(dead_code)] // each integration-test binary uses a different subset of this support
pub fn this_host() -> Platform {
    Platform::new(std::env::consts::OS, std::env::consts::ARCH).expect("this host has a platform")
}

/// The operator's signing key for these tests, and its public half in hex as `[packages]
/// verification_key` takes it. A Client updates itself only from a signed package
/// (CLT-self-update-one-lifecycle).
#[allow(dead_code)] // each integration-test binary uses a different subset of this support
pub fn signing_key() -> &'static (ring::signature::Ed25519KeyPair, String) {
    static KEY: std::sync::OnceLock<(ring::signature::Ed25519KeyPair, String)> =
        std::sync::OnceLock::new();
    KEY.get_or_init(|| {
        use ring::signature::KeyPair as _;
        let rng = ring::rand::SystemRandom::new();
        let pkcs8 = ring::signature::Ed25519KeyPair::generate_pkcs8(&rng).expect("keygen");
        let keypair = ring::signature::Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).expect("keypair");
        let public = hex::encode(keypair.public_key().as_ref());
        (keypair, public)
    })
}

/// Puts a Package into a ring aimed at the Agent type it is built for, signed with
/// [`signing_key`], and hands back the ring's name. A Package reaches nobody by itself, so a test
/// that wants one delivered has to say which ring the host is in — which is the model.
#[allow(dead_code)] // each integration-test binary uses a different subset of this support
pub fn ring_holding(state: &fleet_server::fleet::AppState, id: &PackageId) -> String {
    let (sha256, _) = state
        .packages()
        .expect("packages are armed")
        .artifact(id, &this_host())
        .expect("the artifact is stored");
    let signature = signing_key()
        .0
        .sign(&fleet_protocol::package::statement(
            &id.agent_type,
            &id.version,
            &sha256,
        ))
        .as_ref()
        .to_vec();
    ring_holding_signed(state, id, Some((&this_host(), signature)))
}

/// The same with the signature given — where a signature lives (PKG-signed-packages-and-delivery).
#[allow(dead_code)] // each integration-test binary uses a different subset of this support
pub fn ring_holding_signed(
    state: &fleet_server::fleet::AppState,
    id: &PackageId,
    signature: Option<(&Platform, Vec<u8>)>,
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

/// The version this Client binary reports for itself (OPS-each-program-stamps-its-version, baked in
/// at build time). The package must be offered under exactly this version, because the staged
/// binary is this same binary and the self-check compares the two.
#[allow(dead_code)] // each integration-test binary uses a different subset of this support
pub fn version_of(binary: &Path) -> String {
    let output = Command::new(binary)
        .arg("--version")
        .output()
        .expect("run --version");
    let text = String::from_utf8_lossy(&output.stdout);
    text.split_whitespace()
        .last()
        .expect("a version in the output")
        .to_string()
}

/// A `file://` URL for a local path, spelled the way git wants it on every platform.
///
/// `file://` rather than a plain path, for two reasons that only bite in CI: git ignores `--depth`
/// on a local path, and it refuses the local-clone optimisation against a *shallow* source — which
/// is what `actions/checkout` leaves behind at its default depth of one. Windows then needs the
/// spelling fixed twice over: canonicalisation there yields an extended-length path (`\\?\C:\…`)
/// and native separators, and neither belongs in a URL. Getting this wrong is what `exit code: 128`
/// on the Windows runner looked like, so the shape is pinned by a test that runs everywhere.
#[allow(dead_code)] // each integration-test binary uses a different subset of this support
pub fn file_url(path: &Path) -> String {
    let text = path.display().to_string();
    let text = text
        .strip_prefix(r"\\?\")
        .unwrap_or(&text)
        .replace('\\', "/");
    // `file://` plus a path that already starts with `/` gives the three slashes a URL needs; a
    // Windows path starts with its drive letter and has to be given the third.
    if text.starts_with('/') {
        format!("file://{text}")
    } else {
        format!("file:///{text}")
    }
}

/// The version the artifact under offer is built as — greater than anything this repository has
/// released, so it is an upgrade for whatever the test runs.
pub const NEWER_VERSION: &str = "9.9.9";

/// A version above [`NEWER_VERSION`], for [`failing_client`]: an upgrade for a host that took the
/// newer one.
#[allow(dead_code)] // each integration-test binary uses a different subset of this support
pub const FAILING_VERSION: &str = "9.9.10";

/// A Client binary that is a *newer version* than the one this test runs, built once per test
/// binary with the override the build script documents (`OPAMP_PRODUCT_VERSION`,
/// OPS-each-program-stamps-its-version), and its version as an operator would type it.
///
/// A second build, rather than offering the running binary back to itself, because the fleet
/// does not make that offer: a Set reaches an Agent only as an **upgrade**
/// (SRV-deployments-and-pinned-rollouts), and a Client reports the version it runs whether or not a
/// package put it there — so a Set at the running version reaches nobody, which is what
/// `a_set_at_the_running_version_reaches_nobody` asserts. What is left to test here is the update
/// itself, and an update needs something newer to install.
#[allow(dead_code)] // each integration-test binary uses a different subset of this support
pub fn newer_client() -> &'static (PathBuf, String) {
    static NEWER: std::sync::OnceLock<(PathBuf, String)> = std::sync::OnceLock::new();
    NEWER.get_or_init(|| build_client(NEWER_VERSION, None))
}

/// A version above [`FAILING_VERSION`], for [`next_client`]: an upgrade for a host that runs
/// [`NEWER_VERSION`].
#[allow(dead_code)] // each integration-test binary uses a different subset of this support
pub const NEXT_VERSION: &str = "9.9.11";

/// A Client built as [`NEXT_VERSION`], as [`newer_client`] is built: a second version to offer a
/// host that runs the newer one, while that one is still on probation
/// (CLT-self-update-one-lifecycle).
#[allow(dead_code)] // each integration-test binary uses a different subset of this support
pub fn next_client() -> &'static (PathBuf, String) {
    static NEXT: std::sync::OnceLock<(PathBuf, String)> = std::sync::OnceLock::new();
    NEXT.get_or_init(|| build_client(NEXT_VERSION, None))
}

/// The line of the Client's run that resolves the update in flight, which [`failing_client`] puts
/// its exit behind.
const ON_START: &str = "let (startup, record) =\n        \
                        crate::packages::update::installer::on_start(&config.state_dir, deadline)?;";

/// A Client built as [`FAILING_VERSION`] that does not stay up: it answers the self-check as any
/// Client does, so the running one installs it, and on every start on probation it exits with
/// code 1 before it reaches the Server. Its service manager starts it again until it has used up
/// its attempts and points `current` back (CLT-self-update-one-lifecycle §27).
///
/// The fault is put into the built sources of the clone, behind the line that resolves the
/// marker, so the Client itself counts each attempt and rolls back. Nothing of it is in the Client
/// under test.
#[allow(dead_code)] // each integration-test binary uses a different subset of this support
pub fn failing_client() -> &'static (PathBuf, String) {
    static FAILING: std::sync::OnceLock<(PathBuf, String)> = std::sync::OnceLock::new();
    FAILING.get_or_init(|| {
        build_client(
            FAILING_VERSION,
            Some(&|checkout: &Path| {
                let runtime = checkout.join("crates/fleet-agent/src/service/runtime.rs");
                let text = std::fs::read_to_string(&runtime).expect("read the Client's run");
                assert_eq!(
                    text.matches(ON_START).count(),
                    1,
                    "the failing Client hooks the line that resolves the update in flight, and \
                     {} no longer holds it once: {ON_START}",
                    runtime.display()
                );
                let fault = format!(
                    "{ON_START}\n    if matches!(startup, \
                     crate::packages::update::installer::Startup::OnProbation(_)) {{\n        \
                     std::process::exit(1);\n    }}"
                );
                std::fs::write(&runtime, text.replace(ON_START, &fault))
                    .expect("write the failing Client's run");
            }),
        )
    })
}

/// An exclusive lock on the file `name` under `CARGO_TARGET_TMPDIR`, held until the returned file
/// drops: what serialises a step across the processes that run tests, as a mutex does within one.
/// The operating system releases it when the process ends, so a test that panics or is killed
/// leaves no lock behind.
fn held_lock(name: &str) -> std::fs::File {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"));
    std::fs::create_dir_all(dir).expect("create the directory of the lock");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(name))
        .unwrap_or_else(|e| panic!("open the lock {name}: {e}"));
    file.lock()
        .unwrap_or_else(|e| panic!("take the lock {name}: {e}"));
    file
}

/// Builds the Client as `version` from a **tagless clone** of this repository, changed by `alter`
/// where one is given, and returns a copy of the binary that later builds do not overwrite, and
/// its version as an operator would type it.
///
/// A clone rather than the checkout itself, and that is the whole reason a clone appears in a test:
/// `build.rs` refuses a build whose `OPAMP_PRODUCT_VERSION` disagrees with a `version/*` tag on
/// HEAD (OPS-each-program-stamps-its-version's drift rule), so this helper broke on precisely the
/// commits a release is cut from. The clone carries no tags, so the override is the only version
/// statement there is and the build is an ordinary `-dev` one.
///
/// A Client kept from the same commit, version and profile is taken without a build. The version
/// names the `alter` that goes with it, so a change to an `alter` takes effect once it is
/// committed, as a change to the Client's sources does.
///
/// What that costs: the artifact is built from the **committed** state. Uncommitted changes to the
/// Client are in the binary under test but not in the one it installs, which for what these tests
/// assert — a program that self-checks at the offered version, comes up, and reports `Installed` —
/// is a difference that does not show. Cheap after the first run: the clone is refreshed to HEAD
/// before every build, which also undoes what an earlier `alter` changed, and both it and its
/// target directory are kept under `CARGO_TARGET_TMPDIR`, without debug info. One build at a time,
/// across processes too: the builds share the clone, and a runner that starts a process per test,
/// or a second checkout on the same target directory, would otherwise race on it.
fn build_client(version: &str, alter: Option<&dyn Fn(&Path)>) -> (PathBuf, String) {
    let _one = held_lock("newer-client.lock");

    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("newer-client");
    let checkout = root.join("checkout");
    let target = root.join("target");
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("the workspace root resolves");
    let url = file_url(&workspace);

    let git = |args: &[&str], what: &str| {
        let out = Command::new("git")
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("cannot run git to {what}: {e}"));
        // stderr, not just the code: this runs on three platforms in CI, where `exit code:
        // 128` on its own says nothing about which of them git objected to.
        assert!(
            out.status.success(),
            "cannot {what}: {}\n{}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        );
    };
    // A Client this helper built before from the same commit, as the same version and profile,
    // is taken as it stands: the version lives in `fleet-core`'s build script, so every build at
    // another version than the last rebuilds `fleet-core` and what depends on it, and the tests
    // ask for three versions in no fixed order. Keyed by the commit, so a change to the sources
    // still reaches the binary; the version names the `alter` that goes with it. Asked before the
    // clone follows HEAD: every test of a file asks for every Client it offers, one process
    // after another under this lock, and a kept one needs no clone.
    let release = !cfg!(debug_assertions);
    let head = Command::new("git")
        .args(["-C", &workspace.to_string_lossy(), "rev-parse", "HEAD"])
        .output()
        .expect("read the commit under test");
    assert!(head.status.success(), "cannot read the commit under test");
    let stamp_text = format!(
        "{} {}\n",
        String::from_utf8_lossy(&head.stdout).trim(),
        if release { "release" } else { "debug" }
    );
    let kept = root.join("built").join(version);
    let binary = kept.join(CLIENT_BINARY);
    let stamp = kept.join("built-from");
    if binary.exists() && std::fs::read_to_string(&stamp).ok().as_deref() == Some(&stamp_text) {
        return identity_of(binary, version);
    }

    // A clone that did not finish leaves a directory git will not clone into again ("already
    // exists and is not an empty directory") while `Cargo.toml` is still missing, so the two
    // branches below cannot be chosen by the presence of a file the reuse path needs. Ask
    // instead whether there is a repository to fetch into, and clear anything else out of the
    // way -- `target/` survives between CI runs, which is what makes a half-written clone here
    // outlive the run that abandoned it.
    let reusable = checkout.join(".git").exists() && checkout.join("Cargo.toml").exists();
    if !reusable && checkout.exists() {
        std::fs::remove_dir_all(&checkout).expect("clear an unusable checkout");
    }
    if reusable {
        // Kept between runs, so it has to follow HEAD rather than stay where it was cloned.
        let dir = checkout.to_string_lossy().to_string();
        git(
            &[
                "-C",
                &dir,
                "fetch",
                "--no-tags",
                "--depth",
                "1",
                &url,
                "HEAD",
            ],
            "fetch the sources to build the newer Client from",
        );
        git(
            &["-C", &dir, "reset", "--hard", "FETCH_HEAD"],
            "move the newer Client's sources to HEAD",
        );
    } else {
        std::fs::create_dir_all(&root).expect("create the build directory");
        git(
            &[
                "clone",
                "--no-tags",
                "--depth",
                "1",
                &url,
                &checkout.to_string_lossy(),
            ],
            "clone the sources to build the newer Client from",
        );
    }

    // `--no-tags` is the intent; this is the guarantee. The whole point of the clone is a HEAD
    // no `version/*` tag points at, and a tag that arrived anyway — by a git that copies refs
    // on a local optimisation, or by a source whose refs moved — would put the drift rule back
    // in the way with a message nobody would connect to this helper.
    let dir = checkout.to_string_lossy().to_string();
    let listed = Command::new("git")
        .args(["-C", &dir, "tag", "-l"])
        .output()
        .expect("list the clone's tags");
    for tag in String::from_utf8_lossy(&listed.stdout).lines() {
        let tag = tag.trim();
        if !tag.is_empty() {
            git(&["-C", &dir, "tag", "-d", tag], "drop a tag from the clone");
        }
    }
    if let Some(alter) = alter {
        alter(&checkout);
    }

    let mut build = Command::new(env!("CARGO"));
    build
        .current_dir(&checkout)
        .args(["build", "-p", "fleet-agent", "--bin", "supervisor"])
        .env("OPAMP_PRODUCT_VERSION", version)
        .env("CARGO_TARGET_DIR", &target)
        // Nothing here is debugged; the binary only has to run and to say what it is.
        .env("CARGO_PROFILE_DEV_DEBUG", "0");
    if release {
        build.arg("--release");
    }
    let status = build.status().expect("run cargo");
    assert!(
        status.success(),
        "building the Client as {version} failed: {status}"
    );

    let built = target
        .join(if release { "release" } else { "debug" })
        .join(CLIENT_BINARY);
    std::fs::create_dir_all(&kept).expect("create the directory of the built Client");
    // Copied beside it and renamed into place, so a process that reads the kept binary outside
    // the lock never reads one half written.
    let copying = kept.join(format!("{CLIENT_BINARY}.{}", std::process::id()));
    std::fs::copy(&built, &copying).expect("keep the built Client");
    std::fs::rename(&copying, &binary).expect("put the built Client in place");
    // After the binary, so a stamp never names a binary that is not in place.
    std::fs::write(&stamp, &stamp_text).expect("record the commit the Client was built from");
    identity_of(binary, version)
}

/// The kept Client at `binary` and its version as an operator would type it, checked to be the
/// version it was built as.
fn identity_of(binary: PathBuf, version: &str) -> (PathBuf, String) {
    let full = version_of(&binary);
    let identity = hivevm_release::version::identity(&full)
        .unwrap_or_else(|| panic!("{full:?} is not a version"))
        .to_string();
    assert!(
        identity.starts_with(version),
        "the override did not reach the build: {full:?}"
    );
    (binary, identity)
}
