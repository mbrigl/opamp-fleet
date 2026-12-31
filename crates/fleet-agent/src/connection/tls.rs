//! Which TLS material the Client uses (SEC-tls13-transports-bounded,
//! SEC-admission-bootstrap-ca-optional), read from disk and handed to `hivevm-opamp` as
//! [`ClientTls`] (DEV-communication-libraries-count-senders).
//!
//! The decisions are the Client's: an optional CA file that *replaces* the built-in roots, and the
//! identity in force — the one the Server issued, else the one the operator configured. Building a
//! rustls configuration or an HTTP client from that material is `hivevm-opamp`'s.

use std::path::Path;

use hivevm_tls::client::ClientTls;
use hivevm_tls::Identity;
use zeroize::Zeroizing;

use crate::config::ClientConfig;

/// The Server-issued client certificate, in the state directory beside the connection settings —
/// it belongs to the Client's one upstream connection, not to any single Agent
/// (SEC-admission-bootstrap-ca-optional).
pub const ISSUED_CERT_FILE: &str = "client-cert.pem";
/// The private key of [`ISSUED_CERT_FILE`]. Generated on this host and never sent anywhere: what
/// leaves is a CSR over its public half.
pub const ISSUED_KEY_FILE: &str = "client-key.pem";
/// The key a request in flight asks to be certified, kept apart from [`ISSUED_KEY_FILE`] so the
/// certificate in force keeps its own key until the new one is proved
/// (SEC-admission-bootstrap-ca-optional §10).
pub const PENDING_KEY_FILE: &str = "client-key.pending.pem";
/// An issued certificate staged beside [`PENDING_KEY_FILE`] while the two are put in force, so a
/// swap cut short is completed at the next start rather than leaving a mismatched pair.
pub const PENDING_CERT_FILE: &str = "client-cert.pending.pem";
/// The request in flight, re-sent unchanged until it is answered — the enrolment queue knows a
/// request by its public key (SEC-enrolment-bootstrap-or-token §14).
pub const PENDING_CSR_FILE: &str = "client-csr.pending.pem";
/// The certificate of the bootstrap identity `service install --no-wait` opened and left the
/// service to enrol with (CLT-install-uninstall-scripts §13), deleted once the issued certificate
/// is
/// stored.
pub const LEFT_CERT_FILE: &str = "bootstrap-cert.left.pem";
/// The private key of [`LEFT_CERT_FILE`], with the access of [`ISSUED_KEY_FILE`].
pub const LEFT_KEY_FILE: &str = "bootstrap-key.left.pem";

/// The trust and the identity in force.
///
/// # Errors
/// Returns an error naming the file that cannot be read.
pub fn client_tls(config: &ClientConfig) -> Result<ClientTls, String> {
    client_tls_for(config, None)
}

/// The same, for a **candidate** identity: an offered certificate is proved by connecting with it
/// before it is stored (SEC-connection-settings-never-plaintext's MUST, applied to the certificate
/// in SEC-admission-bootstrap-ca-optional), so the certificate under test comes from the offer
/// while its key is the pending one on disk.
///
/// # Errors
/// Returns an error naming the file that cannot be read, or the missing key of a candidate.
pub fn client_tls_for(
    config: &ClientConfig,
    candidate_cert: Option<&[u8]>,
) -> Result<ClientTls, String> {
    let ca_pem = trust_pem(config)?;
    let identity = match candidate_cert {
        Some(cert) => {
            // An offered certificate belongs to the key this Client generated for its request;
            // without that key there is nothing to prove possession with.
            // The key of the request in flight, or — for a certificate offered over a key already
            // in force — that one.
            let pending = config.state_dir.join(PENDING_KEY_FILE);
            let key = if pending.exists() {
                pending
            } else {
                config.state_dir.join(ISSUED_KEY_FILE)
            };
            if !key.exists() {
                return Err(format!(
                    "an offered certificate has no key to go with it — {} is missing",
                    key.display()
                ));
            }
            Some(Identity {
                cert_pem: cert.to_vec(),
                key_pem: key_in(&key, state_file(&key)?)?,
            })
        }
        // An identity opened from a `bootstrap.p12` stands in for the configured one until the
        // Server's certificate is stored (SEC-enrolment-bootstrap-or-token §26); the issued one
        // outranks both.
        None => match (&config.bootstrap_identity, config.is_enrolled()) {
            // `hivevm-opamp` takes the key as its own buffer: the copy is made here, and it is not
            // locked (SEC-client-secrets-kept-close).
            (Some(bootstrap), false) => Some(Identity {
                cert_pem: bootstrap.cert_pem.clone(),
                key_pem: Zeroizing::new(bootstrap.key_pem.to_vec()),
            }),
            _ => match config.client_identity() {
                // The pair the Server issued lies in the state directory, read without following a
                // link; a pair the operator named in `[tls]` may be reached through one.
                Some((cert, key)) if cert.parent() == Some(config.state_dir.as_path()) => {
                    Some(Identity {
                        cert_pem: certificates_in(&cert, state_file(&cert)?)?,
                        key_pem: key_in(&key, state_file(&key)?)?,
                    })
                }
                Some((cert, key)) => Some(Identity {
                    cert_pem: certificates_file(&cert)?,
                    key_pem: key_file(&key)?,
                }),
                None => None,
            },
        },
    };
    // The end of the certificate in force, kept as it is loaded; a candidate is not in force yet
    // (CLT-client-measures §27).
    if let (None, Some(identity)) = (candidate_cert, &identity) {
        crate::connection::csr::keep_end(
            &crate::observability::telemetry::CERTIFICATES,
            crate::observability::telemetry::CertificateRole::Client,
            &identity.cert_pem,
        );
    }
    Ok(ClientTls {
        ca_pem,
        identity,
        exempt: false,
    })
}

/// The trust anchors alone, in the exempt form: it accepts a classical chain whatever ML-DSA
/// anchor the trust holds. Only a connection that SEC-post-quantum-hybrid §40 exempts may take it:
/// the Client's own telemetry, which only sends outward, and a package download from a third-party
/// mirror, whose package the hybrid signatures protect; the Client has no mirror path yet
/// (SEC-post-quantum-hybrid §40). A connection to the Server's origin takes
/// [`client_tls`]. Reads no identity, so a client certificate that cannot be read does not stop it.
///
/// # Errors
/// Returns an error naming the CA file that cannot be read or holds no certificate.
pub fn exempt_trust(config: &ClientConfig) -> Result<ClientTls, String> {
    Ok(ClientTls {
        ca_pem: trust_pem(config)?,
        identity: None,
        exempt: true,
    })
}

/// The certificates of `[tls] ca_file`: those an enrolment read into memory, else the file's.
fn trust_pem(config: &ClientConfig) -> Result<Option<Vec<u8>>, String> {
    match &config.ca_pem {
        Some(pem) => Ok(Some(pem.clone())),
        None => config.ca_file().map(certificates_file).transpose(),
    }
}

/// A PEM file of certificates, parsed here so that a bad one is named by its path.
pub(crate) fn certificates_file(path: &Path) -> Result<Vec<u8>, String> {
    certificates_in(path, read(path)?)
}

pub(crate) fn certificates_in(path: &Path, pem: Vec<u8>) -> Result<Vec<u8>, String> {
    hivevm_tls::certificates(&pem)
        .map_err(|e| crate::error::with_causes(&e))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(pem)
}

/// A PEM file holding a private key, parsed here so that a bad one is named by its path. The key
/// is held, and parsed, in buffers wiped when they are dropped
/// (SEC-client-secrets-kept-close).
pub(crate) fn key_file(path: &Path) -> Result<Zeroizing<Vec<u8>>, String> {
    key_in(path, read(path)?)
}

pub(crate) fn key_in(path: &Path, pem: Vec<u8>) -> Result<Zeroizing<Vec<u8>>, String> {
    let pem = Zeroizing::new(pem);
    hivevm_tls::private_key(&pem)
        .map(Zeroizing::new)
        .map_err(|_| format!("{} contains no private key", path.display()))?;
    Ok(pem)
}

/// A file `[tls]` names, read by its path: the run-time Client's own files, which its operator
/// may reach through a link. A privileged enrolment reads them through
/// [`hivevm_nofollow::read_privileged`] instead, and never by this path
/// (CLT-service-accounts-sysusers-network §11).
fn read(path: &Path) -> Result<Vec<u8>, String> {
    read_bounded(path)
        .map(|mut bytes| std::mem::take(&mut *bytes))
        .map_err(|why| format!("cannot read {}: {why}", path.display()))
}

/// The most a PEM file of certificates or a key may hold: a bundle of many certificates is far
/// below it.
pub(crate) const MAX_PEM_BYTES: u64 = 1 << 20;

/// The bytes of the regular file at `path`, of at most [`MAX_PEM_BYTES`], in a buffer wiped when
/// it is dropped (SEC-client-secrets-kept-close). The error says why, and leaves naming
/// the file to the caller.
///
/// Anything but a regular file is refused before it is opened, and again by what was opened, so
/// a FIFO or a device at the name — `/dev/zero` — is never read. On Unix the open does not block,
/// so a FIFO swapped in between the two looks is refused as well.
///
/// # Errors
/// Returns why the file was not read.
pub(crate) fn read_bounded(path: &Path) -> Result<Zeroizing<Vec<u8>>, String> {
    let before = std::fs::metadata(path).map_err(|e| e.to_string())?;
    check_regular(&before)?;
    let mut open = std::fs::OpenOptions::new();
    open.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut open, libc::O_NONBLOCK);
    hivevm_nofollow::read_opened(open.open(path).map_err(|e| e.to_string())?, MAX_PEM_BYTES)
        .map_err(|e| e.to_string())
}

fn check_regular(meta: &std::fs::Metadata) -> Result<(), String> {
    if meta.is_file() && meta.len() <= MAX_PEM_BYTES {
        Ok(())
    } else {
        Err(not_regular())
    }
}

fn not_regular() -> String {
    format!("not a regular file of at most {MAX_PEM_BYTES} bytes")
}

/// A file of the state directory, never read through a link: an install reads it as root, and the
/// directory belongs to the service's account (CLT-service-accounts-sysusers-network).
fn state_file(path: &Path) -> Result<Vec<u8>, String> {
    hivevm_nofollow::read(path, MAX_PEM_BYTES)
        .map(|mut bytes| std::mem::take(&mut *bytes))
        .map_err(|e| format!("cannot read {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The run-time Client reads a `[tls]` file only as a regular file within the bound: a file
    /// over it is refused, naming it, and so is a FIFO, without waiting for a writer.
    #[test]
    fn a_tls_file_is_read_only_as_a_regular_file_within_the_bound() {
        let dir = tempfile::tempdir().expect("tempdir");
        let large = dir.path().join("large.pem");
        std::fs::File::create(&large)
            .expect("large")
            .set_len(MAX_PEM_BYTES + 1)
            .expect("size");
        let refused = certificates_file(&large).expect_err("over the bound");
        assert!(refused.contains("large.pem"), "{refused}");
        assert!(refused.contains("at most"), "{refused}");

        #[cfg(unix)]
        {
            let fifo = dir.path().join("fifo.pem");
            let name = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).expect("name");
            // SAFETY: `name` is a valid NUL-terminated path.
            assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0, "mkfifo");
            let (done, wait) = std::sync::mpsc::channel();
            std::thread::spawn(move || done.send(key_file(&fifo).err()));
            let refused = wait
                .recv_timeout(std::time::Duration::from_secs(10))
                .expect("the FIFO held the read up")
                .expect("refused");
            assert!(refused.contains("not a regular file"), "{refused}");
        }
    }

    /// A `bootstrap.p12` opens to PEM in memory and stands in for the configured identity until
    /// the Server's certificate is stored (SEC-enrolment-bootstrap-or-token §26). The bound its
    /// read is held to is `config::init`'s, tested there.
    /// Verifies: SEC-enrolment-bootstrap-or-token
    #[test]
    fn an_opened_bootstrap_p12_is_presented_until_the_client_is_enrolled() {
        use fleet_protocol::identity::pkcs12::OpenError;
        let dir = tempfile::tempdir().expect("tempdir");
        let key = rcgen::KeyPair::generate().expect("key");
        let cert = rcgen::CertificateParams::new(vec!["bootstrap".to_string()])
            .expect("params")
            .self_signed(&key)
            .expect("cert");
        let p12 = dir.path().join("bootstrap.p12");
        std::fs::write(
            &p12,
            fleet_protocol::pkcs12::file::seal(cert.der(), &key.serialize_der(), "twelve chars")
                .expect("sealed"),
        )
        .expect("write");
        let bytes = std::fs::read(&p12).expect("read");
        assert!(matches!(
            fleet_protocol::identity::pkcs12::open(&p12, &bytes, "not the password"),
            Err(OpenError::WrongPassword)
        ));
        let identity =
            fleet_protocol::identity::pkcs12::open(&p12, &bytes, "twelve chars").expect("opens");
        assert_eq!(
            hivevm_tls::certificates(&identity.cert_pem).expect("pem")[0].as_ref(),
            cert.der().as_ref()
        );

        let config = ClientConfig {
            state_dir: dir.path().join("state"),
            bootstrap_identity: Some(identity.clone().into()),
            ..ClientConfig::default()
        };
        std::fs::create_dir_all(&config.state_dir).expect("state");
        assert_eq!(
            client_tls(&config).expect("tls").identity,
            Some(Identity {
                cert_pem: identity.cert_pem.clone(),
                key_pem: identity.key_pem.clone(),
            })
        );

        let issued = rcgen::KeyPair::generate().expect("key");
        let issued_cert = rcgen::CertificateParams::new(vec!["issued".to_string()])
            .expect("params")
            .self_signed(&issued)
            .expect("cert");
        std::fs::write(config.state_dir.join(ISSUED_CERT_FILE), issued_cert.pem()).expect("w");
        std::fs::write(
            config.state_dir.join(ISSUED_KEY_FILE),
            issued.serialize_pem(),
        )
        .expect("w");
        let presented = client_tls(&config).expect("tls").identity.expect("one");
        assert_eq!(
            presented.cert_pem,
            issued_cert.pem().into_bytes(),
            "the issued certificate outranks the bootstrap identity"
        );
    }

    /// The Client's secrets are held in buffers wiped when they are dropped: the key a
    /// `bootstrap.p12` opens to, a key file and a bootstrap password.
    /// Were any of them a plain buffer again, this would not compile.
    /// Verifies: SEC-client-secrets-kept-close
    #[test]
    fn the_clients_secrets_are_held_in_zeroizing_buffers() {
        use fleet_protocol::identity::BootstrapIdentity;
        fn bootstrap_key(identity: BootstrapIdentity) -> Zeroizing<Vec<u8>> {
            identity.key_pem
        }
        let reads_key: fn(&Path) -> Result<Zeroizing<Vec<u8>>, String> = key_file;
        let reads_password = |path: &Path| -> Result<Zeroizing<String>, String> {
            crate::platform::storage::read_password_file(path, "--flag", &[])
        };

        let dir = tempfile::tempdir().expect("tempdir");
        let key = rcgen::KeyPair::generate().expect("key");
        let key_path = dir.path().join("key.pem");
        std::fs::write(&key_path, key.serialize_pem()).expect("write");
        assert_eq!(
            *reads_key(&key_path).expect("a key"),
            key.serialize_pem().into_bytes()
        );
        let password_path = dir.path().join("password");
        std::fs::write(&password_path, "twelve chars\n").expect("write");
        assert_eq!(
            reads_password(&password_path).expect("a password").as_str(),
            "twelve chars"
        );
        let identity = BootstrapIdentity {
            cert_pem: Vec::new(),
            key_pem: Zeroizing::new(b"key".to_vec()),
        };
        assert_eq!(*bootstrap_key(identity), b"key");
    }

    /// The Client's long-lived secrets are held in the locked buffer: the key of the bootstrap
    /// identity it holds until it is enrolled, `[packages] archive_key` wherever it is passed on,
    /// the Supervisor Endpoint token from the Endpoint to the Runner, the `[proxy]` password, and
    /// the enrolment token the running Client reads.
    /// Were any of them a plain `Zeroizing` buffer again, this would not compile.
    /// Verifies: SEC-client-secrets-kept-close
    #[test]
    fn the_clients_long_lived_secrets_are_held_locked() {
        use crate::config::HeldBootstrapIdentity;
        use crate::platform::locked::Locked;
        use crate::supervisor::endpoint::Endpoint;
        use crate::supervisor::ports::SupervisorContext;
        use crate::supervisor::process::Runner;
        use fleet_protocol::identity::BootstrapIdentity;
        fn bootstrap_key(config: crate::config::ClientConfig) -> Option<Locked<Vec<u8>>> {
            config.bootstrap_identity.map(|identity| identity.key_pem)
        }
        fn archive_key(packages: crate::config::PackagesConfig) -> Option<Locked<String>> {
            packages.archive_key
        }
        fn proxy_password(proxy: crate::config::ProxyConfig) -> Option<Locked<String>> {
            proxy.password
        }
        fn enrolment_token(enrolment: crate::config::EnrolmentConfig) -> Option<Locked<String>> {
            enrolment.token
        }
        fn handed_on(ctx: SupervisorContext) -> (Locked<String>, Option<Locked<String>>) {
            (ctx.endpoint_token, ctx.archive_key)
        }
        fn kept(runner: Runner) -> (Locked<String>, Option<Locked<String>>) {
            (runner.endpoint_token, runner.archive_key)
        }
        let _: fn(Endpoint, Locked<String>) -> Endpoint = Endpoint::with_token;
        let _: fn(
            std::path::PathBuf,
            Option<Locked<String>>,
            Option<crate::packages::update::installer::UpdateMarker>,
            std::time::Duration,
        ) -> crate::packages::update::installer::Installer =
            crate::packages::update::installer::Installer::new;
        let _ = (
            handed_on,
            kept,
            bootstrap_key,
            proxy_password,
            enrolment_token,
        );
        let makes_token: fn() -> Result<Locked<String>, String> =
            crate::supervisor::endpoint::new_token;

        let token = makes_token().expect("a token");
        assert_eq!(token.len(), 64);
        let held = HeldBootstrapIdentity::from(BootstrapIdentity {
            cert_pem: Vec::new(),
            key_pem: Zeroizing::new(b"key".to_vec()),
        });
        assert_eq!(*held.key_pem, b"key");
        let packages: crate::config::PackagesConfig =
            toml::from_str("archive_key = \"a-long-secret\"\n").expect("parses");
        let archive = archive_key(packages).expect("a key");
        assert_eq!(archive.as_str(), "a-long-secret");
        #[cfg(target_os = "linux")]
        assert!(token.is_locked() && held.key_pem.is_locked() && archive.is_locked());
    }
}
