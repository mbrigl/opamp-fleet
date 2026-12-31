//! Enrolment and the renewals after it, end to end (SEC-admission-bootstrap-ca-optional §8 and §10
//! and SEC-enrolment-bootstrap-or-token §14 and §16): the real Client binary enrols with a
//! bootstrap certificate over mutual TLS, an operator approves its request, and it renews what it
//! was issued — each step costing the register exactly one certificate.

mod common;
#[path = "../../hivevm-transport/src/client/connect_proxy.rs"]
mod connect_proxy;
mod enrolling;

use std::path::Path;
use std::time::Duration;

use connect_proxy::{Answer, RecordingProxy};
use enrolling::Served;
use fleet_server::fleet::AppState;
use rcgen::KeyPair;

/// The heartbeat of a Client that enrols. A Server silent for one interval loses its connection,
/// and an enrolling Client may wait longer than a test does before it connects again. At one second
/// a loaded Windows runner lost it twice on 2026-12-20.
const HEARTBEAT: &str = "heartbeat_interval_secs = 3\n";

/// The serial of the certificate the Client holds, if it holds one.
fn held(state_dir: &Path) -> Option<Vec<u8>> {
    let pem = std::fs::read(state_dir.join("client-cert.pem")).ok()?;
    let (_, block) = x509_parser::pem::parse_x509_pem(&pem).ok()?;
    let cert = block.parse_x509().ok()?;
    Some(cert.raw_serial().to_vec())
}

/// The newest message the Server has taken from the Agent, once it is an Agent of the fleet.
fn last_message(state: &AppState) -> Option<u64> {
    state.snapshot().first().map(|agent| agent.sequence_num)
}

/// Waits until the Server has taken a message after `after`: one connection's messages are taken
/// in order, so everything `after` caused — a certificate signed on it included — is done.
async fn past(state: &AppState, after: u64) {
    // timed: a deadline, not a wait: two heartbeats, and room for a loaded runner.
    common::wait_until_within(Duration::from_secs(20), "a later message", || {
        last_message(state).filter(|seq| *seq > after)
    })
    .await;
}

/// A host enrols with a bootstrap certificate and an operator's approval, and then renews, over the
/// WebSocket transport: the approval issues one certificate and the renewal one more. The request
/// proves the bootstrap certificate it is queued under.
/// Verifies: SEC-admission-bootstrap-ca-optional, CLT-modes-and-gateway-bounds
/// Verifies: DEV-communication-libraries-count-senders
#[tokio::test]
async fn an_enrolment_and_a_renewal_each_issue_one_certificate_over_websocket() {
    enrol_and_renew("wss").await;
}

/// The same over plain HTTP polling.
/// Verifies: SEC-admission-bootstrap-ca-optional, CLT-modes-and-gateway-bounds
/// Verifies: DEV-communication-libraries-count-senders
#[tokio::test(flavor = "multi_thread")]
async fn an_enrolment_and_a_renewal_each_issue_one_certificate_over_http() {
    enrol_and_renew("https").await;
}

/// A Client with `[proxy] url` and a `wss://` endpoint off the loopback reaches its Server through
/// the proxy, which is asked for the endpoint's host as written and its port: its enrolment
/// request arrives, and once approved, the Server admits it by the certificate it was issued and
/// keeps its messages (CLT-proxy-tunnel-in-fleet-transport §1, §2, §5).
/// Verifies: CLT-proxy-tunnel-in-fleet-transport
#[tokio::test]
async fn a_client_with_a_proxy_reaches_its_server_through_it() {
    let served = Served::start(600).await;
    let proxy = RecordingProxy::start(Answer::Tunnel).await;
    let _client = served.client(
        "wss",
        &format!("{HEARTBEAT}[proxy]\nurl = {:?}\n", proxy.url()),
    );
    let id = common::wait_until_within(Duration::from_secs(20), "an enrolment request", || {
        served
            .enrolment
            .pending()
            .first()
            .map(|pending| pending.id.clone())
    })
    .await;
    let before = proxy.targets().len();
    assert!(before > 0, "the enrolment went around the proxy");
    served.state.approve_enrolment(&id).expect("approve");
    // timed: a deadline, not a wait, as long as the enrolment's own above.
    common::wait_until_within(Duration::from_secs(20), "the issued certificate", || {
        held(&served.state_dir)
    })
    .await;
    // An enrolling host is no Agent of the fleet: a message the Server keeps came on a connection
    // it admitted by the issued certificate, and that connection went through the proxy too.
    past(&served.state, 0).await;
    let targets = proxy.targets();
    assert!(
        targets.len() > before,
        "the admitted connection went around the proxy: {targets:?}"
    );
    assert!(!targets.is_empty(), "the Client went around the proxy");
    for target in targets {
        assert_eq!(target, format!("localhost:{}", served.port));
    }
}

/// Every file under `dir`, but `skip`, read whole: what a run left behind.
fn files_under(dir: &Path, skip: &Path, into: &mut Vec<(std::path::PathBuf, Vec<u8>)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path == skip {
            continue;
        }
        if path.is_dir() {
            files_under(&path, skip, into);
        } else if let Ok(bytes) = std::fs::read(&path) {
            into.push((path, bytes));
        }
    }
}

/// A Client with Basic to a proxy on the loopback enrols and is admitted through it over
/// `https://` and over `wss://`: every `CONNECT` asks for the endpoint and carries
/// `Proxy-Authorization: Basic` of the username and the password file's first line, and neither
/// the password nor the header value stands in the Client's log, its state, or the effective
/// configuration it reports (CLT-proxy-tunnel-in-fleet-transport §2, §5, §7).
/// Verifies: CLT-proxy-tunnel-in-fleet-transport
#[tokio::test(flavor = "multi_thread")]
async fn a_client_with_basic_reaches_its_server_through_the_proxy_on_both_transports() {
    // `Basic` of `fleet:pr0xy-pw-e2e`. The files are searched for its whole Base64 token, never a
    // prefix: `ZmxlZXQ6` alone is `fleet:` in Base64, which the PEM of the issued certificate
    // carries now and then, as its name `urn:opamp-fleet:host:…` falls on a 3-byte boundary when
    // the certificate's random serial is one byte shorter.
    let value = "Basic ZmxlZXQ6cHIweHktcHctZTJl";
    let token = value.trim_start_matches("Basic ");
    for scheme in ["https", "wss"] {
        let served = Served::start(600).await;
        let proxy = RecordingProxy::start(Answer::Tunnel).await;
        let password = served.dir.path().join("proxy-password");
        std::fs::write(&password, "pr0xy-pw-e2e\n").expect("write");
        let client = served.client(
            scheme,
            &format!(
                "{HEARTBEAT}poll_interval_secs = 1\n[proxy]\nurl = {:?}\n\
                 username = \"fleet\"\npassword_file = {:?}\n",
                proxy.url(),
                password.display().to_string()
            ),
        );
        // timed: a deadline, not a wait, as long as the enrolment's of the test above.
        let id = common::wait_until_within(Duration::from_secs(20), "an enrolment request", || {
            served
                .enrolment
                .pending()
                .first()
                .map(|pending| pending.id.clone())
        })
        .await;
        served.state.approve_enrolment(&id).expect("approve");
        // timed: a deadline, not a wait, as long as the enrolment's own above.
        common::wait_until_within(Duration::from_secs(20), "the issued certificate", || {
            held(&served.state_dir)
        })
        .await;
        past(&served.state, 0).await;
        drop(client);
        let targets = proxy.targets();
        assert!(
            !targets.is_empty(),
            "{scheme}: the Client went around the proxy"
        );
        for target in targets {
            assert_eq!(target, format!("localhost:{}", served.port), "{scheme}");
        }
        for carried in proxy.authorizations() {
            assert_eq!(carried.as_deref(), Some(value), "{scheme}");
        }
        let mut files = Vec::new();
        files_under(served.dir.path(), &password, &mut files);
        assert!(
            files.iter().any(|(path, _)| path.ends_with("client.log")),
            "{scheme}: the Client's log was read"
        );
        for (path, bytes) in files {
            let text = String::from_utf8_lossy(&bytes);
            assert!(
                !text.contains("pr0xy-pw-e2e") && !text.contains(token),
                "{scheme}: {} holds the credential",
                path.display()
            );
        }
        for agent in served.state.snapshot() {
            assert!(
                !agent.effective_config.contains("pr0xy-pw-e2e")
                    && !agent.effective_config.contains(token),
                "{scheme}: the reported configuration holds the credential"
            );
        }
    }
}

/// With heartbeats off, the request still reaches the queue at once: it never waits for a message
/// that would carry it, and the certificate is pushed to the host on approval.
/// Verifies: SEC-admission-bootstrap-ca-optional
#[tokio::test]
async fn an_enrolment_needs_no_heartbeat() {
    let served = Served::start(60).await;
    let _client = served.client("wss", "heartbeat_interval_secs = 0\n");
    let id = common::wait_until_within(Duration::from_secs(10), "an enrolment request", || {
        served
            .enrolment
            .pending()
            .first()
            .map(|pending| pending.id.clone())
    })
    .await;
    served.state.approve_enrolment(&id).expect("approve");
    common::wait_until_within(Duration::from_secs(10), "the issued certificate", || {
        held(&served.state_dir)
    })
    .await;
}

/// The questionnaire's enrolment (SEC-enrolment-bootstrap-or-token §27) carries a host to its first
/// certificate with the bootstrap pair where it lies: it returns once an operator approved the
/// request, the issued certificate is in the state directory, and nothing was copied beside the
/// configuration.
/// Verifies: CLT-installed-service-and-layout, SEC-enrolment-bootstrap-or-token
#[tokio::test]
async fn the_questionnaires_enrolment_stores_the_issued_certificate_and_copies_nothing() {
    let served = Served::start(600).await;
    let pki = served.dir.path();
    let data_root = pki.join("data");
    std::fs::create_dir_all(&data_root).expect("data root");
    let config_path = data_root.join("supervisor.toml");
    std::fs::write(
        &config_path,
        format!(
            "endpoint = \"wss://localhost:{}/v1/opamp\"\nstate_dir = {:?}\n\
             [tls]\nca_file = {:?}\n",
            served.port,
            served.state_dir.display().to_string(),
            pki.join("client-ca.pem").display().to_string(),
        ),
    )
    .expect("write");
    let config = fleet_agent::config::ClientConfig::load(&config_path).expect("load");
    assert!(!config.is_enrolled());

    let (_stop, shutdown) = fleet_agent::shutdown::shutdown_channel();
    let enrolling = tokio::spawn(fleet_agent::service::enrol::enrol(
        config,
        fleet_agent::config::init::Bootstrap::Pair {
            cert: pki.join("bootstrap.pem"),
            key: pki.join("bootstrap-key.pem"),
        },
        shutdown,
    ));
    let id = common::wait_until_within(Duration::from_secs(20), "an enrolment request", || {
        served
            .enrolment
            .pending()
            .first()
            .map(|pending| pending.id.clone())
    })
    .await;
    assert_eq!(
        fleet_agent::connection::csr::pending_fingerprint(&served.state_dir).as_deref(),
        Some(id.as_str()),
        "a resumed enrolment prints the id the operator approves by"
    );
    served.state.approve_enrolment(&id).expect("approve");
    tokio::time::timeout(Duration::from_secs(20), enrolling)
        .await
        .expect("the enrolment ends once the certificate is stored")
        .expect("task")
        .expect("enrolled");

    assert!(held(&served.state_dir).is_some(), "the issued certificate");
    let config = fleet_agent::config::ClientConfig::load(&config_path).expect("load");
    assert!(config.is_enrolled());
    config
        .check_admission()
        .expect("the service starts on the issued certificate alone");
    let beside: Vec<_> = std::fs::read_dir(&data_root)
        .expect("list")
        .map(|entry| entry.expect("entry").file_name())
        .collect();
    assert_eq!(beside, ["supervisor.toml"], "nothing copied beside it");
}

/// The enrolment `service install` runs with `--proxy`, `--no-proxy`, `--proxy-username` and
/// `--proxy-password-file` goes through the proxy with Basic: the install writes `[proxy]` and the
/// copy of the password file into the data root, and every `CONNECT` of the enrolment asks for the
/// endpoint and carries the credential from the password held in memory
/// (CLT-proxy-tunnel-in-fleet-transport §10).
/// Verifies: CLT-proxy-tunnel-in-fleet-transport
#[tokio::test(flavor = "multi_thread")]
async fn an_install_with_the_proxy_options_enrols_through_the_proxy() {
    let served = Served::start(600).await;
    let proxy = RecordingProxy::start(Answer::Tunnel).await;
    let pki = served.dir.path();
    let fleet = pki.join("fleet");
    let data = pki.join("data");
    std::fs::create_dir_all(&fleet).expect("fleet files");
    std::fs::create_dir_all(&data).expect("data root");
    std::fs::copy(
        pki.join("client-ca.pem"),
        fleet.join(fleet_agent::config::init::SERVER_CA_FILE),
    )
    .expect("the Server's CA");
    let password_file = pki.join("proxy.pass");
    std::fs::write(&password_file, "pr0xy-install\n").expect("password");
    let config_path = data.join(fleet_agent::config::init::FILE_NAME);

    let mut written = fleet_agent::config::init::run_given(
        &config_path,
        &format!("wss://localhost:{}/v1/opamp", served.port),
        true,
        Some(&fleet_agent::config::init::ProxyAnswer {
            url: proxy.url(),
            no_proxy: vec!["fleet.invalid".to_string()],
            basic: Some(("fleet".to_string(), password_file.clone())),
        }),
        None,
        &fleet_agent::config::init::Beside::in_dir(&fleet, true),
        &data,
        &[&data],
    )
    .expect("the install writes the file");
    written.bootstrap = Some(fleet_agent::config::init::Bootstrap::Pair {
        cert: pki.join("bootstrap.pem"),
        key: pki.join("bootstrap-key.pem"),
    });
    let mut config =
        fleet_agent::config::ClientConfig::load_held(&config_path).expect("the file loads");
    config.state_dir.clone_from(&served.state_dir);

    let (_stop, shutdown) = fleet_agent::shutdown::shutdown_channel();
    let enrolling = tokio::spawn(async move {
        fleet_agent::service::enrol::run_until(&config, &written, &[&data], shutdown).await
    });
    let id = common::wait_until_within(Duration::from_secs(20), "an enrolment request", || {
        served
            .enrolment
            .pending()
            .first()
            .map(|pending| pending.id.clone())
    })
    .await;
    served.state.approve_enrolment(&id).expect("approve");
    // timed: a deadline, not a wait, as long as the enrolment's own above.
    tokio::time::timeout(Duration::from_secs(20), enrolling)
        .await
        .expect("the enrolment ends once the certificate is stored")
        .expect("task")
        .expect("enrolled");

    assert!(held(&served.state_dir).is_some(), "the issued certificate");
    let targets = proxy.targets();
    assert!(!targets.is_empty(), "the enrolment went around the proxy");
    for target in targets {
        assert_eq!(target, format!("localhost:{}", served.port));
    }
    // `Basic` of `fleet:pr0xy-install`.
    for authorization in proxy.authorizations() {
        assert_eq!(
            authorization.as_deref(),
            Some("Basic ZmxlZXQ6cHIweHktaW5zdGFsbA==")
        );
    }
    let copy = pki
        .join("data")
        .join(fleet_agent::config::init::PROXY_PASSWORD_FILE);
    assert_eq!(
        std::fs::read_to_string(&copy).expect("the copy"),
        "pr0xy-install\n"
    );
    let text = std::fs::read_to_string(&config_path).expect("the file");
    // Read as TOML: the writer quotes a path as a literal string where it holds a backslash.
    let written: toml::Table = text.parse().expect("TOML");
    assert_eq!(
        written
            .get("proxy")
            .and_then(|proxy| proxy.get("password_file"))
            .and_then(toml::Value::as_str),
        Some(copy.display().to_string().as_str()),
        "{text}"
    );
    assert!(!text.contains("pr0xy-install"), "{text}");
}

/// A `bootstrap.p12` enrols as the pair does, from memory: the questionnaire's enrolment opens it
/// under its password and stores the issued certificate, and the bootstrap key it decrypted is in
/// no file it writes (SEC-enrolment-bootstrap-or-token §26 and §27).
/// Verifies: SEC-enrolment-bootstrap-or-token
#[tokio::test]
async fn a_bootstrap_p12_enrols_and_its_key_is_never_written() {
    const PASSWORD: &str = "a password of the operator";
    let served = Served::start(600).await;
    let pki = served.dir.path();
    let key_pem = std::fs::read_to_string(pki.join("bootstrap-key.pem")).expect("key");
    let cert_pem = std::fs::read(pki.join("bootstrap.pem")).expect("cert");
    let key = KeyPair::from_pem(&key_pem).expect("key");
    let cert_der = hivevm_tls::certificates(&cert_pem).expect("cert")[0].to_vec();
    let p12_dir = pki.join("fleet-files");
    std::fs::create_dir_all(&p12_dir).expect("dir");
    let p12 = p12_dir.join("bootstrap.p12");
    std::fs::write(
        &p12,
        fleet_protocol::pkcs12::file::seal(&cert_der, &key.serialize_der(), PASSWORD)
            .expect("seal"),
    )
    .expect("write");
    // The key leaves the file: the PEM files a pair would use are gone.
    std::fs::remove_file(pki.join("bootstrap-key.pem")).expect("remove");

    let data_root = pki.join("data");
    std::fs::create_dir_all(&data_root).expect("data root");
    let config_path = data_root.join("supervisor.toml");
    std::fs::write(
        &config_path,
        format!(
            "endpoint = \"wss://localhost:{}/v1/opamp\"\nstate_dir = {:?}\n\
             [tls]\nca_file = {:?}\n",
            served.port,
            served.state_dir.display().to_string(),
            pki.join("client-ca.pem").display().to_string(),
        ),
    )
    .expect("write");
    let config = fleet_agent::config::ClientConfig::load(&config_path).expect("load");
    let beside = fleet_agent::config::init::Beside::in_named_dir(&p12_dir).expect("dir");
    let bootstrap = beside
        .unasked_enrolment(&config, Some(PASSWORD), &[])
        .expect("opens")
        .expect("taken");

    let (_stop, shutdown) = fleet_agent::shutdown::shutdown_channel();
    let enrolling = tokio::spawn(fleet_agent::service::enrol::enrol(
        config, bootstrap, shutdown,
    ));
    let id = common::wait_until_within(Duration::from_secs(20), "an enrolment request", || {
        served
            .enrolment
            .pending()
            .first()
            .map(|pending| pending.id.clone())
    })
    .await;
    served.state.approve_enrolment(&id).expect("approve");
    tokio::time::timeout(Duration::from_secs(20), enrolling)
        .await
        .expect("the enrolment ends once the certificate is stored")
        .expect("task")
        .expect("enrolled");
    assert!(held(&served.state_dir).is_some(), "the issued certificate");

    let key_body: String = key_pem
        .lines()
        .filter(|line| !line.starts_with("-----"))
        .collect();
    for dir in [data_root.as_path(), served.state_dir.as_path()] {
        for entry in std::fs::read_dir(dir).expect("list") {
            let path = entry.expect("entry").path();
            if path.is_file() {
                let text: String = std::fs::read_to_string(&path)
                    .unwrap_or_default()
                    .lines()
                    .collect();
                assert!(
                    !text.contains(&key_body),
                    "{} holds the bootstrap key",
                    path.display()
                );
            }
        }
    }
}

/// A Client that is not enrolled, started with the bootstrap identity an install left it, enrols
/// with it: its request waits for the operator, who finds its key fingerprint in the Client's log,
/// and the identity left stays until the issued certificate is stored. Then it is deleted, and
/// only then does its Supervisor start: the stub it runs touches its marker
/// (CLT-install-uninstall-scripts §14).
///
/// The marker's absence while the request waits is read once the fingerprint is logged, which the
/// connection writes after the Engine would have started a Supervisor. A start before the
/// certificate would most often have touched it by then; one slower than the connection would
/// slip past this read.
/// Verifies: CLT-install-uninstall-scripts
#[tokio::test]
async fn a_service_left_a_bootstrap_identity_enrols_with_it_and_deletes_it() {
    let served = Served::start(600).await;
    let output = served.dir.path().join("client.log");
    let marker = served.dir.path().join("stub-marker");
    let program = Path::new(env!("CARGO_BIN_EXE_stub_agent"))
        .file_name()
        .expect("the stub has a file name")
        .to_string_lossy()
        .into_owned();
    // Staged where a bare program name resolves, as a package would put it.
    let program_dir = served.state_dir.join("supervisors/stub/program");
    std::fs::create_dir_all(&program_dir).expect("program dir");
    std::fs::copy(env!("CARGO_BIN_EXE_stub_agent"), program_dir.join(&program)).expect("stage");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(
            program_dir.join(&program),
            std::fs::Permissions::from_mode(0o755),
        )
        .expect("executable");
    }
    let _client = served.client_left_an_identity(
        &format!(
            "[[supervisor]]\ntype = \"command\"\nname = \"stub\"\ncommand = {program:?}\n\
             args = [\"--touch\", {:?}]\nversion_args = [\"--version\"]\n",
            marker.to_string_lossy()
        ),
        &output,
    );
    let left = [
        served
            .state_dir
            .join(fleet_agent::connection::tls::LEFT_CERT_FILE),
        served
            .state_dir
            .join(fleet_agent::connection::tls::LEFT_KEY_FILE),
    ];

    let id = common::wait_until_within(Duration::from_secs(20), "an enrolment request", || {
        served
            .enrolment
            .pending()
            .first()
            .map(|pending| pending.id.clone())
    })
    .await;
    common::wait_until_within(
        Duration::from_secs(20),
        "the key fingerprint logged",
        || {
            std::fs::read_to_string(&output)
                .ok()
                .filter(|log| log.contains(&id))
        },
    )
    .await;
    assert!(held(&served.state_dir).is_none());
    assert!(
        !marker.exists(),
        "no Supervisor runs while the request waits"
    );
    for file in &left {
        assert!(file.exists(), "{} kept while it waits", file.display());
    }

    served.state.approve_enrolment(&id).expect("approve");
    common::wait_until_within(Duration::from_secs(20), "the issued certificate", || {
        held(&served.state_dir)
    })
    .await;
    common::wait_until_within(Duration::from_secs(20), "the left identity deleted", || {
        left.iter().all(|file| !file.exists()).then_some(())
    })
    .await;
    common::wait_until_within(Duration::from_secs(20), "the Supervisor started", || {
        marker.exists().then_some(())
    })
    .await;
}

/// Enrols the real Client and lets it renew once, checking after each step that the register holds
/// one certificate per step, and that the one an approval issued is registered under the key
/// fingerprint the request was listed and approved by.
async fn enrol_and_renew(scheme: &str) {
    const LIFE: i64 = 20;
    let served = Served::start(LIFE).await;
    let _client = served.client(scheme, &format!("{HEARTBEAT}poll_interval_secs = 1\n"));
    let (state, revocations, state_dir) = (&served.state, &served.revocations, &served.state_dir);

    let id = common::wait_until_within(Duration::from_secs(20), "an enrolment request", || {
        served
            .enrolment
            .pending()
            .first()
            .map(|pending| pending.id.clone())
    })
    .await;
    // The request proves the bootstrap certificate it was queued under
    // (CLT-modes-and-gateway-bounds).
    let csr =
        std::fs::read(state_dir.join(fleet_agent::connection::tls::PENDING_CSR_FILE)).expect("csr");
    assert!(
        hivevm_pki::csr::requested_uri(
            &hivevm_pki::csr::der(&csr).expect("one PEM block"),
            fleet_protocol::bootstrap_proof::URI_PREFIX
        )
        .expect("a request")
        .is_some(),
        "the enrolment request carries no bootstrap proof"
    );
    assert_eq!(
        match &served.enrolment.pending()[0].requester {
            fleet_server::trust::enrolment::Requester::Bootstrap(bootstrap) => {
                bootstrap.bootstrap_fingerprint.clone()
            }
            other => panic!("not a bootstrap certificate's request: {other:?}"),
        },
        {
            use sha2::Digest as _;
            let pem = std::fs::read(served.dir.path().join("bootstrap.pem")).expect("bootstrap");
            hex::encode(sha2::Sha256::digest(
                hivevm_tls::certificates(&pem).expect("pem")[0].as_ref(),
            ))
        },
        "queued under the bootstrap certificate it proves"
    );
    state.approve_enrolment(&id).expect("approve");
    // timed: a deadline, not a wait; as long as the request's own, which a loaded Windows runner
    // needed past 10 s for the certificate on 2026-12-06.
    let first =
        common::wait_until_within(Duration::from_secs(20), "the issued certificate", || {
            held(state_dir)
        })
        .await;
    // An enrolling host is no Agent of the fleet, so the first message the Server keeps is the
    // first on a member connection: the one a request answered already would ride.
    // timed: a deadline, not a wait, as the certificate's above.
    let first_member =
        common::wait_until_within(Duration::from_secs(20), "a member connection", || {
            last_message(state)
        })
        .await;
    past(state, first_member).await;
    let issued = revocations.issued();
    assert_eq!(issued.len(), 1, "an approval issued {}", issued.len());
    assert_eq!(
        issued[0].facts.key_fingerprint, id,
        "the register knows the key by another fingerprint than the approved request"
    );

    let second = common::wait_until_within(Duration::from_secs(LIFE as u64), "a renewal", || {
        held(state_dir).filter(|serial| *serial != first)
    })
    .await;
    // The renewed certificate is stored before the Client reconnects with it, so the message after
    // this one is the first on the new connection, and the one after that proves it was taken.
    let stored = last_message(state).expect("an Agent");
    past(state, stored + 1).await;
    let issued = revocations.issued();
    assert_eq!(
        issued.len(),
        2,
        "enrolment and one renewal issued {}",
        issued.len()
    );
    assert_eq!(
        held(state_dir),
        Some(second),
        "the Client stays on its renewal"
    );
}

/// An enrolment token file, owner-only, holding `token` and a line break.
fn token_file(dir: &Path, token: &str) -> std::path::PathBuf {
    let file = dir.join("enrolment-token");
    std::fs::write(&file, format!("{token}\n")).expect("write the token");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).expect("chmod");
    }
    file
}

/// A Client whose `supervisor.toml` names an enrolment token file and the enrolment listener
/// enrols with the token, over `wss://` and over `https://`: its request is filed under the token,
/// and once an operator approves it, the Client connects to the Agent plane with its issued
/// certificate, its Agent appears in the fleet, and the token file is gone. The token never
/// stands in the Client's log or state (SEC-enrolment-bootstrap-or-token §31).
/// Verifies: SEC-enrolment-bootstrap-or-token
#[tokio::test(flavor = "multi_thread")]
async fn a_client_enrols_by_its_token_and_then_connects_with_its_certificate() {
    for scheme in ["wss", "https"] {
        let served = Served::start_with_tokens(600).await;
        let token = served.issue_token(1);
        let file = token_file(served.dir.path(), &token);
        let client = served.client_by_token(
            scheme,
            &file,
            &format!("{HEARTBEAT}poll_interval_secs = 1\n"),
        );
        // timed: a deadline, not a wait, as long as the enrolment's of the tests above.
        let pending = common::wait_until_within(Duration::from_secs(20), "a request", || {
            served.enrolment.pending().first().cloned()
        })
        .await;
        let id = token.split('.').nth(1).expect("the token's id");
        assert_eq!(pending.requester.token(), Some(id), "{scheme}");
        assert!(pending.requester.bootstrap().is_none(), "{scheme}");
        served
            .state
            .approve_enrolment(&pending.id)
            .expect("approve");
        // timed: a deadline, not a wait, as long as the enrolment's own above.
        common::wait_until_within(Duration::from_secs(20), "the issued certificate", || {
            held(&served.state_dir)
        })
        .await;
        // An enrolling host is no Agent of the fleet: a message the Server keeps came on the
        // Agent plane, admitted by the issued certificate.
        past(&served.state, 0).await;
        // timed: a deadline, not a wait, as long as the enrolment's own above.
        common::wait_until_within(Duration::from_secs(20), "the token file deleted", || {
            (!file.exists()).then_some(())
        })
        .await;
        drop(client);
        let mut files = Vec::new();
        files_under(
            served.dir.path(),
            &served.dir.path().join("none"),
            &mut files,
        );
        let secret = token.rsplit('.').next().expect("the secret");
        for (path, bytes) in files {
            if path.ends_with("enrolment-tokens.json") {
                continue;
            }
            assert!(
                !String::from_utf8_lossy(&bytes).contains(secret),
                "{scheme}: {} holds the token's secret",
                path.display()
            );
        }
    }
}

/// A token file the Client cannot delete stays, and the Client says so in a warning naming it,
/// and runs on with its issued certificate (SEC-enrolment-bootstrap-or-token §31).
/// Verifies: SEC-enrolment-bootstrap-or-token
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_token_file_the_client_cannot_delete_is_named_in_a_warning() {
    use std::os::unix::fs::PermissionsExt as _;
    let served = Served::start_with_tokens(600).await;
    let token = served.issue_token(1);
    let kept = served.dir.path().join("kept");
    std::fs::create_dir(&kept).expect("dir");
    let file = token_file(&kept, &token);
    // A directory the Client reads and cannot change.
    std::fs::set_permissions(&kept, std::fs::Permissions::from_mode(0o500)).expect("chmod");
    let client = served.client_by_token("wss", &file, HEARTBEAT);
    // timed: a deadline, not a wait, as long as the enrolment's of the tests above.
    let id = common::wait_until_within(Duration::from_secs(20), "a request", || {
        served
            .enrolment
            .pending()
            .first()
            .map(|pending| pending.id.clone())
    })
    .await;
    served.state.approve_enrolment(&id).expect("approve");
    past(&served.state, 0).await;
    let log = served.dir.path().join("client.log");
    // timed: a deadline, not a wait, as long as the enrolment's of the tests above.
    let warning = common::wait_until_within(Duration::from_secs(20), "the warning", || {
        std::fs::read_to_string(&log)
            .ok()?
            .lines()
            .find(|line| line.contains("WARN") && line.contains("enrolment token file"))
            .map(str::to_string)
    })
    .await;
    drop(client);
    std::fs::set_permissions(&kept, std::fs::Permissions::from_mode(0o700)).expect("chmod");
    assert!(warning.contains(&file.display().to_string()), "{warning}");
    assert!(file.exists(), "the file stays");
}

/// Whether the certificate the Client holds names the client CA in `dir` as its issuer and
/// carries the CA's signature.
fn issued_by_the_client_ca(state_dir: &Path, dir: &Path) -> bool {
    let held = std::fs::read(state_dir.join("client-cert.pem")).expect("the held certificate");
    let ca = std::fs::read(dir.join("client-ca.pem")).expect("the client CA");
    let (_, held) = x509_parser::pem::parse_x509_pem(&held).expect("PEM");
    let (_, ca) = x509_parser::pem::parse_x509_pem(&ca).expect("PEM");
    let held = held.parse_x509().expect("a certificate");
    let ca = ca.parse_x509().expect("a certificate");
    held.issuer().as_raw() == ca.subject().as_raw()
        && held.verify_signature(Some(ca.public_key())).is_ok()
}

/// A Server whose `[enrolment]` names `token_listen` and no `bootstrap_ca_file`
/// (SEC-admission-bootstrap-ca-optional §17) enrols a Client by its token: once an operator
/// approves, the Client holds a certificate of the client CA, and its next connection on the Agent
/// plane is admitted as a member's (SEC-enrolment-bootstrap-or-token §15).
/// Verifies: SEC-admission-bootstrap-ca-optional, SEC-enrolment-bootstrap-or-token
#[tokio::test(flavor = "multi_thread")]
async fn a_fleet_without_a_bootstrap_ca_enrols_by_token_and_admits_the_issued_certificate() {
    let served = Served::start_with_tokens_alone(600).await;
    assert!(
        !served.dir.path().join("bootstrap-ca.pem").exists(),
        "no bootstrap CA"
    );
    let token = served.issue_token(1);
    let file = token_file(served.dir.path(), &token);
    let _client = served.client_by_token(
        "wss",
        &file,
        &format!("{HEARTBEAT}poll_interval_secs = 1\n"),
    );
    // timed: a deadline, not a wait, as long as the enrolment's of the tests above.
    let pending = common::wait_until_within(Duration::from_secs(20), "a request", || {
        served.enrolment.pending().first().cloned()
    })
    .await;
    let id = token.split('.').nth(1).expect("the token's id");
    assert_eq!(pending.requester.token(), Some(id));
    served
        .state
        .approve_enrolment(&pending.id)
        .expect("approve");
    // timed: a deadline, not a wait, as long as the enrolment's own above.
    common::wait_until_within(Duration::from_secs(20), "the issued certificate", || {
        held(&served.state_dir)
    })
    .await;
    assert!(
        issued_by_the_client_ca(&served.state_dir, served.dir.path()),
        "the Client holds a certificate the client CA did not issue"
    );
    // An enrolling host is no Agent of the fleet: a message the Server keeps came on the Agent
    // plane, admitted by the issued certificate as a member's.
    past(&served.state, 0).await;
    let issued = served.revocations.issued();
    assert_eq!(issued.len(), 1, "an approval issued {}", issued.len());
    assert_eq!(issued[0].facts.key_fingerprint, pending.id);
}

/// On the same Server, a Client whose token request an operator rejects holds no certificate,
/// and the Agent plane refuses it: no certificate is issued, no Agent appears, and a connection
/// with what the Client holds — no client certificate — is refused in the handshake
/// (SEC-admission-bootstrap-ca-optional §17). Over `https://`, whose poll of a second brings the
/// rejection; the Server ends an enrolling WebSocket on its rejection, and the Client reconnects
/// after a random delay of up to 30 s.
/// Verifies: SEC-admission-bootstrap-ca-optional, SEC-enrolment-bootstrap-or-token
#[tokio::test(flavor = "multi_thread")]
async fn a_fleet_without_a_bootstrap_ca_admits_nothing_of_a_rejected_token_request() {
    let served = Served::start_with_tokens_alone(600).await;
    let token = served.issue_token(1);
    let file = token_file(served.dir.path(), &token);
    let client = served.client_by_token(
        "https",
        &file,
        &format!("{HEARTBEAT}poll_interval_secs = 1\n"),
    );
    // timed: a deadline, not a wait, as long as the enrolment's of the tests above.
    let id = common::wait_until_within(Duration::from_secs(20), "a request", || {
        served
            .enrolment
            .pending()
            .first()
            .map(|pending| pending.id.clone())
    })
    .await;
    served.enrolment.reject(&id).expect("reject");
    let log = served.dir.path().join("client.log");
    // The Client has its answer once it says so: every request after it is answered alike.
    // timed: a deadline, not a wait, as long as the enrolment's of the tests above.
    common::wait_until_within(Duration::from_secs(20), "the rejection", || {
        std::fs::read_to_string(&log)
            .ok()?
            .contains("an operator rejected this enrolment request")
            .then_some(())
    })
    .await;
    drop(client);
    assert_eq!(
        held(&served.state_dir),
        None,
        "the Client holds a certificate"
    );
    assert!(
        served.revocations.issued().is_empty(),
        "a certificate issued"
    );
    assert_eq!(last_message(&served.state), None, "an Agent of the fleet");
    hivevm_tls::install_ring_provider();
    let ca = std::fs::read(served.dir.path().join("client-ca.pem")).expect("client CA");
    let config = std::sync::Arc::new(
        hivevm_tls::client_builder()
            .with_root_certificates(hivevm_tls::root_store(&ca).expect("roots"))
            .with_no_client_auth(),
    );
    let port = served.port;
    // Under TLS 1.3 a peer ends its half of the handshake before the Server judges its empty
    // certificate. A peer that then sent a request would leave it unread at the Server, whose
    // alert would go out with a reset that Windows and macOS report in its place; this peer sends
    // nothing and reads, so the alert reaches it on every platform.
    let read = tokio::task::spawn_blocking(move || -> std::io::Result<usize> {
        use std::io::Read as _;
        let name = rustls::pki_types::ServerName::try_from("localhost").expect("name");
        let connection = rustls::ClientConnection::new(config, name).expect("tls");
        let tcp = std::net::TcpStream::connect(("127.0.0.1", port))?;
        tcp.set_read_timeout(Some(Duration::from_secs(5)))?;
        let mut tls = rustls::StreamOwned::new(connection, tcp);
        while tls.conn.is_handshaking() {
            tls.conn.complete_io(&mut tls.sock)?;
        }
        tls.read(&mut [0u8; 1])
    })
    .await
    .expect("the peer");
    let error = read.expect_err("the Agent plane answered a connection without a certificate");
    assert!(
        format!("{error:?}").contains("CertificateRequired"),
        "{error:?}"
    );
}

/// What the real Client says when it refuses to start on `config`: it must exit, unsuccessfully,
/// within the bound.
fn refused_start(config: &str, dir: &Path) -> String {
    let path = dir.join("refused.toml");
    std::fs::write(&path, config).expect("write");
    let output = dir.join("refused.log");
    let log = std::fs::File::create(&output).expect("output");
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_supervisor"))
        .arg("--config")
        .arg(&path)
        .stdout(log.try_clone().expect("output"))
        .stderr(log)
        .spawn()
        .expect("spawn the client");
    // timed: a deadline, not a wait; a refusal at the start takes milliseconds.
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    let status = loop {
        if let Some(status) = child.try_wait().expect("wait") {
            break status;
        }
        if std::time::Instant::now() > deadline {
            common::stop_client(&mut child);
            panic!("the Client started on {config}");
        }
        std::thread::sleep(Duration::from_millis(50)); // timed: the waiter's poll
    };
    assert!(!status.success(), "the Client started on {config}");
    std::fs::read_to_string(output).expect("the output")
}

/// The Client refuses to start on a token beside a bootstrap pair, naming the keys; on a token
/// file over 256 bytes, or one others can read, naming the file; and on a plaintext enrolment
/// endpoint off the loopback, naming `[enrolment] endpoint` (SEC-enrolment-bootstrap-or-token §31).
/// Verifies: SEC-enrolment-bootstrap-or-token
#[test]
fn the_client_refuses_a_token_it_must_not_use_naming_why() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = dir.path().join("state");
    let file = token_file(dir.path(), "ofe1.aWQ.c2VjcmV0");
    let config = |token_file: &Path, endpoint: &str, extra: &str| {
        format!(
            "endpoint = \"wss://localhost:9/v1/opamp\"\nstate_dir = {:?}\n{extra}\
             [enrolment]\ntoken_file = {:?}\nendpoint = {endpoint:?}\n",
            state.display().to_string(),
            token_file.display().to_string(),
        )
    };

    let both = refused_start(
        &config(
            &file,
            "wss://localhost:9/v1/opamp",
            "[tls]\ncert_file = \"bootstrap.pem\"\nkey_file = \"bootstrap-key.pem\"\n",
        ),
        dir.path(),
    );
    assert!(both.contains("[enrolment] token_file"), "{both}");
    assert!(both.contains("[tls] cert_file and key_file"), "{both}");

    for endpoint in [
        "ws://192.0.2.7:4321/v1/opamp",
        "http://fleet.example/v1/opamp",
    ] {
        let plaintext = refused_start(&config(&file, endpoint, ""), dir.path());
        assert!(plaintext.contains("[enrolment] endpoint"), "{plaintext}");
        assert!(plaintext.contains(endpoint), "{plaintext}");
    }

    let large = dir.path().join("large-token");
    std::fs::write(&large, format!("ofe1.aWQ.{}\n", "a".repeat(260))).expect("write");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&large, std::fs::Permissions::from_mode(0o600)).expect("chmod");
    }
    let refused = refused_start(
        &config(&large, "wss://localhost:9/v1/opamp", ""),
        dir.path(),
    );
    assert!(refused.contains(&large.display().to_string()), "{refused}");
    assert!(refused.contains("256 bytes"), "{refused}");
    assert!(
        !refused.contains("aaaaaaaa"),
        "the token is shown: {refused}"
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let opened = dir.path().join("opened");
        std::fs::create_dir(&opened).expect("dir");
        let open = token_file(&opened, "ofe1.aWQ.b3Blbg");
        std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o644)).expect("chmod");
        let refused = refused_start(&config(&open, "wss://localhost:9/v1/opamp", ""), dir.path());
        assert!(refused.contains(&open.display().to_string()), "{refused}");
        assert!(refused.contains("chmod 600"), "{refused}");
        assert!(!refused.contains("b3Blbg"), "the token is shown: {refused}");
    }
}

/// `service install --endpoint … --enrolment-token-file … --enrolment-endpoint …` on a fresh host
/// writes `[enrolment]` naming the enrolment listener and the copy of the token in the state
/// directory, writes the copy there readable by its owner alone, leaves the file given as it is,
/// prints no token, and starts no service (CLT-service-accounts-sysusers-network §9). The Client
/// then
/// started as the operator's start of the service starts it enrols with the token, and deletes the
/// copy once connected with its issued certificate (SEC-enrolment-bootstrap-or-token §31).
/// Verifies: SEC-enrolment-bootstrap-or-token
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn an_install_with_a_token_copies_it_and_the_service_enrols_with_it() {
    use std::os::unix::fs::PermissionsExt as _;
    let served = Served::start_with_tokens(600).await;
    let token = served.issue_token(1);
    let secret = token.rsplit('.').next().expect("the secret").to_string();
    let dir = served.dir.path();
    let home = dir.join("home");
    let root = dir.join("root");
    let fleet = dir.join("fleet");
    std::fs::create_dir_all(&home).expect("home");
    std::fs::create_dir_all(&fleet).expect("fleet files");
    std::fs::copy(dir.join("client-ca.pem"), fleet.join("server-ca.pem")).expect("the CA");
    let given = token_file(&dir.join("fleet"), &token);
    let args = [
        "service".into(),
        "install".into(),
        "--user".into(),
        "--root".into(),
        root.clone().into_os_string(),
        "--endpoint".into(),
        format!("wss://localhost:{}/v1/opamp", served.port).into(),
        "--fleet-files".into(),
        fleet.clone().into_os_string(),
        "--enrolment-token-file".into(),
        given.clone().into_os_string(),
        "--enrolment-endpoint".into(),
        served.enrolment_endpoint("wss").into(),
    ];
    assert!(
        !args
            .iter()
            .any(|arg: &std::ffi::OsString| arg.to_string_lossy().contains(&secret)),
        "the command line holds the token"
    );
    // The registration itself has no user session to reach here, and may fail: what the
    // install wrote before it is what this test reads.
    let output = tokio::task::block_in_place(|| {
        std::process::Command::new(env!("CARGO_BIN_EXE_supervisor"))
            .args(&args)
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("XDG_DATA_HOME", home.join(".local/share"))
            .env_remove("XDG_RUNTIME_DIR")
            .env_remove("DBUS_SESSION_BUS_ADDRESS")
            .output()
            .expect("run the install")
    });
    let printed = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!printed.contains(&secret), "{printed}");
    let state_dir = root.join("state");
    let copy = state_dir.join("enrolment-token");
    assert!(printed.contains("copied the enrolment token"), "{printed}");
    // The install starts no service for a token (CLT-service-accounts-sysusers-network §9): the
    // operator starts it, as below.
    assert!(
        printed.contains("the service enrols with it once it is started"),
        "{printed}"
    );
    assert!(!printed.contains("which enrols this host"), "{printed}");
    assert_eq!(
        std::fs::read_to_string(&copy).expect("the copy"),
        format!("{token}\n")
    );
    let mode = std::fs::metadata(&copy).expect("meta").permissions().mode();
    assert_eq!(mode & 0o777, 0o600, "readable by its owner alone");
    assert_eq!(
        std::fs::read_to_string(&given).expect("the file given"),
        format!("{token}\n"),
        "the file given is left as it is"
    );
    let text = std::fs::read_to_string(root.join("supervisor.toml")).expect("the file");
    assert!(!text.contains(&secret), "{text}");
    let written: toml::Table = text.parse().expect("TOML");
    let enrolment = written["enrolment"].as_table().expect("[enrolment]");
    assert_eq!(
        enrolment["token_file"].as_str(),
        Some(copy.to_str().expect("UTF-8"))
    );
    assert_eq!(
        enrolment["endpoint"].as_str(),
        Some(served.enrolment_endpoint("wss").as_str())
    );

    // The service: the program with the configuration and the state directory its unit names.
    let mut service = common::ClientUnderTest::spawn(
        std::process::Command::new(env!("CARGO_BIN_EXE_supervisor"))
            .arg("--config")
            .arg(root.join("supervisor.toml"))
            .arg("--state-dir")
            .arg(&state_dir),
        &dir.join("service.log"),
    );
    // timed: a deadline, not a wait, as long as the enrolment's of the tests above.
    let pending = common::wait_until_within(Duration::from_secs(20), "a request", || {
        served.enrolment.pending().first().cloned()
    })
    .await;
    assert_eq!(
        pending.requester.token(),
        token.split('.').nth(1),
        "filed under the token"
    );
    served
        .state
        .approve_enrolment(&pending.id)
        .expect("approve");
    // timed: a deadline, not a wait, as long as the enrolment's own above.
    common::wait_until_within(Duration::from_secs(20), "the issued certificate", || {
        held(&state_dir)
    })
    .await;
    past(&served.state, 0).await;
    // timed: a deadline, not a wait, as long as the enrolment's own above.
    common::wait_until_within(Duration::from_secs(20), "the copy deleted", || {
        (!copy.exists()).then_some(())
    })
    .await;
    common::stop_client(&mut service);
}

/// `service install` with an enrolment token and a bootstrap identity among the fleet's files
/// fails before anything is written, naming the option and the bootstrap identity: the two are two
/// ways in, and the install takes one (SEC-enrolment-bootstrap-or-token §31).
/// Verifies: SEC-enrolment-bootstrap-or-token
#[cfg(unix)]
#[test]
fn an_install_with_a_token_and_a_bootstrap_identity_writes_nothing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let home = dir.path().join("home");
    let root = dir.path().join("root");
    let fleet = dir.path().join("fleet");
    std::fs::create_dir_all(&home).expect("home");
    std::fs::create_dir_all(&fleet).expect("fleet files");
    for name in ["server-ca.pem", "bootstrap.pem", "bootstrap-key.pem"] {
        std::fs::write(fleet.join(name), "not read").expect("a fleet file");
    }
    let given = token_file(&dir.path().join("fleet"), "ofe1.aWQ.c2VjcmV0");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_supervisor"))
        .args(["service", "install", "--user", "--root"])
        .arg(&root)
        .args(["--endpoint", "wss://localhost:9/v1/opamp", "--fleet-files"])
        .arg(&fleet)
        .arg("--enrolment-token-file")
        .arg(&given)
        .args(["--enrolment-endpoint", "wss://localhost:9/v1/opamp"])
        .env("HOME", &home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("XDG_DATA_HOME", home.join(".local/share"))
        .env_remove("XDG_RUNTIME_DIR")
        .env_remove("DBUS_SESSION_BUS_ADDRESS")
        .output()
        .expect("run the install");
    let printed = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!output.status.success(), "{printed}");
    assert!(printed.contains("--enrolment-token-file"), "{printed}");
    assert!(printed.contains("bootstrap"), "{printed}");
    assert!(printed.contains("two ways in"), "{printed}");
    let mut written = Vec::new();
    files_under(&root, &dir.path().join("none"), &mut written);
    assert!(written.is_empty(), "the install wrote {written:?}");
    assert_eq!(
        std::fs::read_to_string(&given).expect("the file given"),
        "ofe1.aWQ.c2VjcmV0\n"
    );
}
