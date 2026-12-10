//! A Server that enrols, for the tests that enrol the real Client binary against it: the end-to-end
//! enrolment test, and the service smoke test that installs with a bootstrap certificate.

use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::Arc;

use fleet_server::fleet::AppState;
use fleet_server::revocation::Revocations;
use rcgen::{CertificateParams, IsCa, Issuer, KeyPair};

/// The Client binary, and the file its output goes to where the test does not read it itself:
/// printed when the test fails, so a failure on a runner shows what the Client did.
pub struct ClientUnderTest(Child, Option<PathBuf>);

impl Drop for ClientUnderTest {
    fn drop(&mut self) {
        crate::common::stop_client(&mut self.0);
        if let (true, Some(output)) = (std::thread::panicking(), &self.1) {
            let output = std::fs::read_to_string(output).unwrap_or_else(|e| e.to_string());
            eprintln!("--- the client's output ---\n{output}--- end ---");
        }
    }
}

/// A throwaway CA, written into `dir` as `<name>.pem` and `<name>-key.pem`.
struct Ca {
    pem: String,
    key_pem: String,
}

impl Ca {
    fn new(dir: &Path, name: &str) -> Self {
        let key = KeyPair::generate().expect("ca key");
        let mut params = CertificateParams::new(Vec::<String>::new()).expect("ca params");
        params
            .distinguished_name
            .push(rcgen::DnType::CommonName, name);
        params.is_ca = IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        let cert = params.self_signed(&key).expect("ca");
        let ca = Ca {
            pem: cert.pem(),
            key_pem: key.serialize_pem(),
        };
        std::fs::write(dir.join(format!("{name}.pem")), &ca.pem).expect("write");
        std::fs::write(dir.join(format!("{name}-key.pem")), &ca.key_pem).expect("write");
        ca
    }

    /// A leaf certificate and its key, written into `dir` as `<name>.pem` and `<name>-key.pem`.
    fn issue(&self, dir: &Path, name: &str) {
        let issuer =
            Issuer::from_ca_cert_pem(&self.pem, KeyPair::from_pem(&self.key_pem).expect("ca key"))
                .expect("issuer");
        let key = KeyPair::generate().expect("key");
        let cert = CertificateParams::new(vec![name.to_string()])
            .expect("params")
            .signed_by(&key, &issuer)
            .expect("signed");
        std::fs::write(dir.join(format!("{name}.pem")), cert.pem()).expect("write");
        std::fs::write(dir.join(format!("{name}-key.pem")), key.serialize_pem()).expect("write");
    }

    /// A bootstrap certificate and its key like [`issue`](Self::issue), naming the customer and
    /// the site an approval requires of every bootstrap certificate (CLT-modes-and-gateway §23).
    fn issue_bootstrap(&self, dir: &Path, name: &str) {
        let issuer =
            Issuer::from_ca_cert_pem(&self.pem, KeyPair::from_pem(&self.key_pem).expect("ca key"))
                .expect("issuer");
        let key = KeyPair::generate().expect("key");
        let mut params = CertificateParams::new(vec![name.to_string()]).expect("params");
        params
            .distinguished_name
            .push(rcgen::DnType::OrganizationName, "Kunde GmbH");
        params
            .distinguished_name
            .push(rcgen::DnType::OrganizationalUnitName, "Werk Nord");
        let cert = params.signed_by(&key, &issuer).expect("signed");
        std::fs::write(dir.join(format!("{name}.pem")), cert.pem()).expect("write");
        std::fs::write(dir.join(format!("{name}-key.pem")), key.serialize_pem()).expect("write");
    }

    fn authority(&self, role: &str) -> fleet_server::revocation::Authority {
        let der = fleet_tls::certificates(self.pem.as_bytes()).expect("pem");
        let facts = fleet_server::ca::facts(der[0].as_ref()).expect("facts");
        fleet_server::revocation::Authority {
            role: role.to_string(),
            subject: facts.id.issuer,
            name: facts.issuer_name,
        }
    }
}

/// A Server on mutual TLS with a client CA whose certificates live `life` seconds, a bootstrap CA
/// unless it enrols by token alone, the register, and an open enrolment window, as `main` builds
/// them from `server.toml`.
pub struct Served {
    pub dir: tempfile::TempDir,
    pub port: u16,
    pub state: Arc<AppState>,
    pub enrolment: Arc<fleet_server::enrolment::Enrolment>,
    pub revocations: Arc<Revocations>,
    pub state_dir: PathBuf,
    /// The enrolment tokens and the port of the enrolment listener, where the Server serves one
    /// ([`start_with_tokens`](Self::start_with_tokens)).
    pub tokens: Option<(Arc<fleet_server::enrolment_token::EnrolmentTokens>, u16)>,
    /// The runtime it is served on, when it owns one ([`start_on_its_own`](Self::start_on_its_own)).
    _runtime: Option<tokio::runtime::Runtime>,
}

impl Served {
    /// Started on the runtime the caller runs on.
    pub async fn start(life: i64) -> Self {
        Self::start_with(life, false, true).await
    }

    /// [`start`](Self::start), with the enrolment listener and its tokens
    /// (SEC-enrolment-by-token §1), as `[enrolment] token_listen` serves them.
    #[allow(dead_code)] // each integration-test binary uses a different subset of this support
    pub async fn start_with_tokens(life: i64) -> Self {
        Self::start_with(life, true, true).await
    }

    /// [`start_with_tokens`](Self::start_with_tokens) without a bootstrap CA, as an `[enrolment]`
    /// with `token_listen` and no `bootstrap_ca_file` serves it
    /// (SEC-admission-bootstrap-ca-optional §17): the Agent plane trusts the client CA alone.
    #[allow(dead_code)] // each integration-test binary uses a different subset of this support
    pub async fn start_with_tokens_alone(life: i64) -> Self {
        Self::start_with(life, true, false).await
    }

    async fn start_with(life: i64, with_tokens: bool, with_bootstrap_ca: bool) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let pki = dir.path();
        let client_ca = Ca::new(pki, "client-ca");
        client_ca.issue(pki, "localhost");
        let bootstrap_ca = with_bootstrap_ca.then(|| {
            let bootstrap_ca = Ca::new(pki, "bootstrap-ca");
            bootstrap_ca.issue_bootstrap(pki, "bootstrap");
            bootstrap_ca
        });

        let clock: Arc<dyn fleet_server::fleet::Clock> = Arc::new(fleet_server::clock::SystemClock);
        let enrolment = Arc::new(fleet_server::enrolment::Enrolment::new(clock.clone()));
        let revocations = Arc::new(
            Revocations::open(
                Box::new(
                    fleet_server::fs::FsLedgerStore::open(&pki.join("fleet-configs"))
                        .expect("ledger"),
                ),
                clock,
                std::iter::once(client_ca.authority("client"))
                    .chain(bootstrap_ca.as_ref().map(|ca| ca.authority("bootstrap")))
                    .collect(),
            )
            .expect("revocations"),
        );
        let signer = fleet_server::ca::ClientCa::from_config(
            &toml::from_str::<fleet_server::config::ClientCaConfig>(&format!(
                "cert_file = {:?}\nkey_file = {:?}\n",
                pki.join("client-ca.pem").display().to_string(),
                pki.join("client-ca-key.pem").display().to_string(),
            ))
            .expect("client_ca config"),
            true,
        )
        .expect("client ca")
        .with_validity(time::Duration::seconds(life));
        let tokens = with_tokens.then(|| {
            std::fs::create_dir_all(pki.join("fleet-configs")).expect("data directory");
            Arc::new(
                fleet_server::enrolment_token::EnrolmentTokens::open_on(
                    Arc::new(fleet_server::clock::SystemClock),
                    Arc::new(fleet_server::token_secrets::SystemSecrets),
                    Box::new(fleet_server::fs::FsEnrolmentTokenStore::open(
                        &pki.join("fleet-configs"),
                    )),
                )
                .expect("tokens"),
            )
        });
        let state = Arc::new(
            AppState::new(pki.join("fleet-configs"))
                .expect("state")
                .with_enrolment_tokens(tokens.clone())
                .with_client_ca(Some(signer))
                .with_enrolment(Some(enrolment.clone()))
                .with_revocations(Some(revocations.clone())),
        );

        let tls = toml::from_str::<fleet_server::config::TlsConfig>(&format!(
            "cert_file = {:?}\nkey_file = {:?}\nclient_ca_file = {:?}\n",
            pki.join("localhost.pem").display().to_string(),
            pki.join("localhost-key.pem").display().to_string(),
            pki.join("client-ca.pem").display().to_string(),
        ))
        .expect("tls config");
        let planes = fleet_server::tls::server_tls(
            &tls,
            None,
            Some(&fleet_server::config::EnrolmentConfig {
                bootstrap_ca_file: bootstrap_ca.is_some().then(|| pki.join("bootstrap-ca.pem")),
                bootstrap_ca_key_file: None,
                bootstrap_ca_key_label: None,
                max_pending_per_bootstrap:
                    fleet_server::enrolment::DEFAULT_MAX_PENDING_PER_BOOTSTRAP,
                // The listener below is bound here; `server_tls` reads no address.
                token_listen: with_tokens.then(|| "127.0.0.1:0".parse().expect("address")),
            }),
            true,
        )
        .expect("server material");
        let admission = fleet_server::agent_cases::Admission::new(true)
            .with_enrolment(planes.issuers, Some(enrolment.clone()))
            .with_revocations(Some(revocations.clone()));
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        tokio::spawn(
            fleet_server::listen::plane(
                listener,
                Some(
                    planes
                        .agent
                        .rustls_config(true)
                        .expect("agent plane config"),
                ),
                64,
                fleet_transport::server::listen::Handle::new(),
            )
            .serve(fleet_server::agent_app(state.clone(), admission)),
        );
        // The enrolment listener, as an instance with the Agent plane opens it: the Agent plane's
        // certificate, no client certificate asked, `/v1/opamp` alone.
        let tokens = match tokens {
            Some(tokens) => {
                let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
                let port = listener.local_addr().expect("addr").port();
                tokio::spawn(
                    fleet_server::listen::plane(
                        listener,
                        Some(
                            planes
                                .enrolment
                                .rustls_config(true)
                                .expect("enrolment listener config"),
                        ),
                        64,
                        fleet_transport::server::listen::Handle::new(),
                    )
                    .serve(fleet_server::enrolment_app(
                        state.clone(),
                        fleet_server::agent_cases::Admission::new(false).with_enrolment(
                            fleet_server::tls::Issuers::default(),
                            Some(enrolment.clone()),
                        ),
                    )),
                );
                Some((tokens, port))
            }
            None => None,
        };
        enrolment.open(600).expect("open the window");
        let state_dir = pki.join("client-state");
        Served {
            dir,
            port,
            state,
            enrolment,
            revocations,
            state_dir,
            tokens,
            _runtime: None,
        }
    }

    /// Issues an enrolment token for `max_hosts` hosts, with the customer and the site an approval
    /// requires, and answers it: `ofe1.<id>.<secret>`.
    #[allow(dead_code)] // each integration-test binary uses a different subset of this support
    pub fn issue_token(&self, max_hosts: u32) -> String {
        let (tokens, _) = self.tokens.as_ref().expect("a Server with tokens");
        let subject = fleet_server::bootstrap::Subject {
            organization: Some("Kunde GmbH".to_string()),
            organizational_unit: Some("Werk Nord".to_string()),
            ..fleet_server::bootstrap::Subject::default()
        };
        tokens
            .issue(&subject, None, Some(max_hosts))
            .expect("issue")
            .token
            .to_string()
    }

    /// The enrolment listener's endpoint, over `scheme`.
    #[allow(dead_code)] // each integration-test binary uses a different subset of this support
    pub fn enrolment_endpoint(&self, scheme: &str) -> String {
        let (_, port) = self.tokens.as_ref().expect("a Server with tokens");
        format!("{scheme}://localhost:{port}/v1/opamp")
    }

    /// The real Client with an enrolment token in `token_file` and no client certificate, over
    /// `scheme` to both the Agent plane and the enrolment listener, with `settings` after its
    /// top-level keys. Its output goes to `client.log` beside the PKI.
    #[allow(dead_code)] // each integration-test binary uses a different subset of this support
    pub fn client_by_token(
        &self,
        scheme: &str,
        token_file: &Path,
        settings: &str,
    ) -> ClientUnderTest {
        let pki = self.dir.path();
        let config_path = pki.join("supervisor.toml");
        std::fs::write(
            &config_path,
            format!(
                "endpoint = \"{scheme}://localhost:{}/v1/opamp\"\nstate_dir = {:?}\n{settings}\n\
                 [tls]\nca_file = {:?}\n[enrolment]\ntoken_file = {:?}\nendpoint = {:?}\n",
                self.port,
                self.state_dir.display().to_string(),
                pki.join("client-ca.pem").display().to_string(),
                token_file.display().to_string(),
                self.enrolment_endpoint(scheme),
            ),
        )
        .expect("write");
        let output = pki.join("client.log");
        let log = std::fs::File::create(&output).expect("output");
        ClientUnderTest(
            Command::new(env!("CARGO_BIN_EXE_supervisor"))
                .arg("--config")
                .arg(&config_path)
                .stdout(log.try_clone().expect("output"))
                .stderr(log)
                .spawn()
                .expect("spawn the client"),
            Some(output),
        )
    }

    /// Started on a runtime of its own, for a test that runs on none; served as long as it lives.
    #[allow(dead_code)] // each integration-test binary uses a different subset of this support
    pub fn start_on_its_own(life: i64) -> Self {
        let runtime = tokio::runtime::Runtime::new().expect("runtime");
        let served = runtime.block_on(Self::start(life));
        Served {
            _runtime: Some(runtime),
            ..served
        }
    }

    /// The real Client with no client certificate in its `supervisor.toml`, over `wss`, and the
    /// bootstrap pair left in its state directory as `service install --no-wait` leaves it
    /// (CLT-msi-enrols-in-one-step §3), with `settings` after its top-level keys. What it writes
    /// to stdout and stderr goes to `output`.
    #[allow(dead_code)] // each integration-test binary uses a different subset of this support
    pub fn client_left_an_identity(&self, settings: &str, output: &Path) -> ClientUnderTest {
        let pki = self.dir.path();
        let config_path = pki.join("supervisor.toml");
        std::fs::write(
            &config_path,
            format!(
                "endpoint = \"wss://localhost:{}/v1/opamp\"\nstate_dir = {:?}\n{settings}\n\
                 [tls]\nca_file = {:?}\n",
                self.port,
                self.state_dir.display().to_string(),
                pki.join("client-ca.pem").display().to_string(),
            ),
        )
        .expect("write");
        std::fs::create_dir_all(&self.state_dir).expect("state dir");
        for (from, to) in [
            (
                "bootstrap.pem",
                fleet_agent::connection::tls::LEFT_CERT_FILE,
            ),
            (
                "bootstrap-key.pem",
                fleet_agent::connection::tls::LEFT_KEY_FILE,
            ),
        ] {
            std::fs::copy(pki.join(from), self.state_dir.join(to)).expect("leave");
        }
        let log = std::fs::File::create(output).expect("output");
        ClientUnderTest(
            Command::new(env!("CARGO_BIN_EXE_supervisor"))
                .arg("--config")
                .arg(&config_path)
                .stdout(log.try_clone().expect("output"))
                .stderr(log)
                .spawn()
                .expect("spawn the client"),
            None,
        )
    }

    /// The real Client on its bootstrap certificate, over `scheme`, with `settings` added to the
    /// top of its `supervisor.toml`.
    #[allow(dead_code)] // each integration-test binary uses a different subset of this support
    pub fn client(&self, scheme: &str, settings: &str) -> ClientUnderTest {
        let pki = self.dir.path();
        let config_path = pki.join("supervisor.toml");
        std::fs::write(
            &config_path,
            format!(
                "endpoint = \"{scheme}://localhost:{}/v1/opamp\"\nstate_dir = {:?}\n{settings}\n\
                 [tls]\nca_file = {:?}\ncert_file = {:?}\nkey_file = {:?}\n",
                self.port,
                self.state_dir.display().to_string(),
                pki.join("client-ca.pem").display().to_string(),
                pki.join("bootstrap.pem").display().to_string(),
                pki.join("bootstrap-key.pem").display().to_string(),
            ),
        )
        .expect("write");
        let output = pki.join("client.log");
        let log = std::fs::File::create(&output).expect("output");
        ClientUnderTest(
            Command::new(env!("CARGO_BIN_EXE_supervisor"))
                .arg("--config")
                .arg(&config_path)
                .stdout(log.try_clone().expect("output"))
                .stderr(log)
                .spawn()
                .expect("spawn the client"),
            Some(output),
        )
    }
}
