//! Which CAs a client trusts, what it presents, and every HTTPS client built from that. Behind the
//! `client` feature.
//!
//! The application says *what* to connect with: the trust anchors and the identity as PEM, in a
//! [`ClientTls`]. This module builds the rustls configuration a WebSocket takes, and the HTTP
//! clients: TLS 1.3 alone, no redirect followed, bounded by their [`Timeouts`].

// DEV-ten-crates-drivers-apart §25.

use std::sync::Arc;
use std::time::Duration;

use crate::{certificates, client_builder, private_key, Identity, PemError};

/// Why the TLS of a client cannot be built from its [`ClientTls`].
///
/// Each variant names the part that cannot be used: its message reads `the CA`,
/// `the client certificate` or `the client key` for what the PEM did not hold. Why is the
/// [`source`](std::error::Error::source), left out of the message so that a chain of errors names
/// it once.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ClientTlsError {
    /// The CA's PEM holds no certificate, a malformed one, or one that cannot be an anchor.
    #[error("the CA")]
    Ca(#[source] PemError),
    /// An ML-DSA-65 CA cannot be a trust anchor.
    #[error("the CA: cannot trust an ML-DSA certificate")]
    MlDsaCa(#[source] rustls::Error),
    /// The verifier over the ML-DSA-65 CAs cannot be built.
    #[error("the CA: cannot verify against the ML-DSA CAs")]
    MlDsaVerifier(#[source] rustls::client::VerifierBuilderError),
    /// The identity's certificate PEM holds no certificate or a malformed one.
    #[error("the client certificate")]
    Certificate(#[source] PemError),
    /// The identity's key PEM holds no key or a malformed one.
    #[error("the client key")]
    Key(#[source] PemError),
    /// rustls refuses the identity's certificate and key as a pair.
    #[error("cannot present the client certificate")]
    Present(#[source] rustls::Error),
    /// reqwest refuses the identity's certificate and key.
    #[error("cannot present the client certificate")]
    PresentHttps(#[source] reqwest::Error),
    /// reqwest cannot build the client.
    #[error("cannot build the HTTPS client")]
    Build(#[source] reqwest::Error),
}

/// How long an HTTPS client may take over one request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Timeouts {
    /// One bound on the whole request, from its start to the end of its body.
    Total(Duration),
    /// A bound on connecting and one on each read, for a body whose transfer legitimately takes
    /// longer than any fixed bound on the whole would allow.
    PerOperation {
        /// How long the connection, its TLS handshake included, may take.
        connect: Duration,
        /// How long a single read may wait.
        read: Duration,
    },
}

/// What every HTTPS client of this module starts from: rustls, no redirect followed, no proxy, and
/// `timeouts`. A redirect is never followed by the client itself: a caller that may go to another
/// address checks each hop where it knows which addresses are allowed. No proxy is read from the
/// environment (`ALL_PROXY`, `HTTPS_PROXY`, `HTTP_PROXY`, `NO_PROXY`) or the platform; a caller
/// that goes through a proxy sets it on the builder itself. It carries no trust and no TLS 1.3
/// floor yet: [`ClientTls::https_builder`] adds both.
fn base_builder(timeouts: Timeouts) -> reqwest::ClientBuilder {
    let builder = reqwest::Client::builder()
        .use_rustls_tls()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none());
    match timeouts {
        Timeouts::Total(total) => builder.timeout(total),
        Timeouts::PerOperation { connect, read } => {
            builder.connect_timeout(connect).read_timeout(read)
        }
    }
}

/// Which CAs a client trusts and what it presents, as PEM.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClientTls {
    /// The CA certificates to trust. They *replace* the built-in roots, so a private deployment
    /// trusts its own CA and nobody else. `None` trusts the built-in web roots.
    ///
    /// In a build with `post-quantum`, a file that holds an ML-DSA-65 CA makes the client strict:
    /// it names the file's ML-DSA CAs in `certificate_authorities`, offers `0x0905` alone, and
    /// accepts only a chain that ends at one of them and is signed with ML-DSA-65 throughout. A
    /// file without one, and a default build, trust every CA of the file as before.
    // SEC-agent-plane-ml-dsa-chains §11.
    pub ca_pem: Option<Vec<u8>>,
    /// The client certificate a server demanding mutual TLS asks for.
    pub identity: Option<Identity>,
    /// Whether this is the exempt form, which offers and accepts what a client without an ML-DSA
    /// anchor does, whatever `ca_pem` holds: the form for a peer outside the ML-DSA trust, such as
    /// a telemetry backend, a third-party mirror, or a server that serves a classical chain alone.
    // SEC-agent-plane-ml-dsa-chains §11; SEC-agent-plane-ml-dsa-chains §20.
    pub exempt: bool,
}

impl ClientTls {
    /// The rustls configuration for `wss://`, always built here — never the transport's default,
    /// which would take whatever provider the process happens to have, TLS 1.2 included. Nothing
    /// configured means the web roots and no client certificate. Always `Some`; the `Option` keeps
    /// the callers' shape.
    ///
    /// # Errors
    /// Returns an error naming the part — CA, certificate or key — that cannot be used.
    // DEV-ten-crates-drivers-apart.
    pub fn rustls_config(&self) -> Result<Option<Arc<rustls::ClientConfig>>, ClientTlsError> {
        Ok(Some(Arc::new(self.config(self.identity.as_ref())?)))
    }

    /// The configuration of [`ClientTls::rustls_config`], presenting `identity`.
    fn config(&self, identity: Option<&Identity>) -> Result<rustls::ClientConfig, ClientTlsError> {
        let builder = self.verifier()?;
        match identity {
            None => Ok(builder.with_no_client_auth()),
            Some(identity) => builder
                .with_client_auth_cert(
                    certificates(&identity.cert_pem).map_err(ClientTlsError::Certificate)?,
                    private_key(&identity.key_pem).map_err(ClientTlsError::Key)?,
                )
                .map_err(ClientTlsError::Present),
        }
    }

    /// The builder with the server's certificate verified as `ca_pem` decides.
    fn verifier(
        &self,
    ) -> Result<
        rustls::ConfigBuilder<rustls::ClientConfig, rustls::client::WantsClientCert>,
        ClientTlsError,
    > {
        let builder = client_builder();
        let Some(pem) = &self.ca_pem else {
            // An identity does not imply a private CA: presenting a client certificate to a
            // server with a publicly trusted one is an ordinary deployment.
            return Ok(builder.with_root_certificates(rustls::RootCertStore {
                roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
            }));
        };
        let anchors = certificates(pem).map_err(ClientTlsError::Ca)?;
        let mut roots = rustls::RootCertStore::empty();
        for anchor in &anchors {
            roots
                .add(anchor.clone())
                .map_err(|e| ClientTlsError::Ca(PemError::Anchor(e)))?;
        }
        #[cfg(feature = "post-quantum")]
        if !self.exempt {
            if let Some(verifier) = crate::ml_dsa::anchored_verifier(&anchors)? {
                return Ok(builder
                    .dangerous()
                    .with_custom_certificate_verifier(verifier));
            }
        }
        Ok(builder.with_root_certificates(roots))
    }

    /// The rustls configuration of `wss://` as an HTTP client takes it, presenting `identity`:
    /// offering HTTP/1.1 alone, as reqwest does in a build without its `http2` feature, the build
    /// the programs that use this crate take. reqwest takes a configuration it is handed as it is,
    /// and a server that chose a protocol reqwest's build does not speak made it panic.
    // commit 3e490ed10.
    fn https_config(
        &self,
        identity: Option<&Identity>,
    ) -> Result<rustls::ClientConfig, ClientTlsError> {
        let mut config = self.config(identity)?;
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        Ok(config)
    }

    /// Applies `self` to an HTTP client, presenting `identity`.
    ///
    /// With a CA file, the client takes the rustls configuration of `wss://`
    /// ([`ClientTls::https_config`]), so the rule of an ML-DSA anchor holds for reqwest too.
    /// Without one, reqwest verifies against the platform's roots as before, which no ML-DSA anchor
    /// concerns.
    // SEC-agent-plane-ml-dsa-chains §11.
    fn https(
        &self,
        builder: reqwest::ClientBuilder,
        identity: Option<&Identity>,
    ) -> Result<reqwest::ClientBuilder, ClientTlsError> {
        if self.ca_pem.is_some() {
            return Ok(builder.tls_backend_preconfigured(self.https_config(identity)?));
        }
        // The floor holds even should a process provider other than `crate::provider` be installed.
        let builder = builder.tls_version_min(reqwest::tls::Version::TLS_1_3);
        let Some(identity) = identity else {
            return Ok(builder);
        };
        // reqwest's rustls backend takes key and certificate as one PEM buffer, key first. The
        // buffer holds the key, so it is wiped on drop and sized up front: a reallocation would
        // free a copy of the key unwiped (DEV-ten-crates-drivers-apart §4).
        let key = &identity.key_pem;
        let mut pem =
            zeroize::Zeroizing::new(Vec::with_capacity(key.len() + 1 + identity.cert_pem.len()));
        pem.extend_from_slice(key);
        if !pem.ends_with(b"\n") {
            pem.push(b'\n');
        }
        pem.extend_from_slice(&identity.cert_pem);
        let identity = reqwest::Identity::from_pem(&pem).map_err(ClientTlsError::PresentHttps)?;
        Ok(builder.identity(identity))
    }

    /// Applies the trust anchors alone to an HTTP client: what a download from a host that is not
    /// the server needs, since an identity is for the server and not for whoever hosts a file.
    ///
    /// # Errors
    /// Returns an error when the CA cannot be parsed.
    pub fn trust(
        &self,
        builder: reqwest::ClientBuilder,
    ) -> Result<reqwest::ClientBuilder, ClientTlsError> {
        self.https(builder, None)
    }

    /// Applies the trust anchors and the identity to an HTTP client: what talking to the server
    /// over `https://` needs.
    ///
    /// # Errors
    /// Returns an error when the CA or the identity cannot be used.
    pub fn apply(
        &self,
        builder: reqwest::ClientBuilder,
    ) -> Result<reqwest::ClientBuilder, ClientTlsError> {
        self.https(builder, self.identity.as_ref())
    }

    /// The builder of an HTTPS client with this trust and identity, TLS 1.3 only, following no
    /// redirect, through no proxy, bounded by `timeouts`: for a caller that adds to it before it builds, such as
    /// default headers.
    ///
    /// # Errors
    /// Returns an error when the CA or the identity cannot be used.
    pub fn https_builder(
        &self,
        timeouts: Timeouts,
    ) -> Result<reqwest::ClientBuilder, ClientTlsError> {
        self.apply(base_builder(timeouts))
    }

    /// An HTTPS client with this trust and identity, TLS 1.3 only, following no redirect, through
    /// no proxy, bounded by `timeouts`.
    ///
    /// # Errors
    /// Returns an error when the CA or the identity cannot be used, or the client cannot be built.
    pub fn https_client(&self, timeouts: Timeouts) -> Result<reqwest::Client, ClientTlsError> {
        self.https_builder(timeouts)?
            .build()
            .map_err(ClientTlsError::Build)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Verifies: DEV-ten-crates-drivers-apart
    #[test]
    fn no_tls_material_still_offers_tls_1_3_alone() {
        let config = ClientTls::default()
            .rustls_config()
            .expect("config")
            .expect("always built here");
        assert!(config
            .crypto_provider()
            .cipher_suites
            .iter()
            .all(|suite| suite.version() == &rustls::version::TLS13));
    }

    /// The protocols of `offered` that a reqwest built with `features` does not speak, by name.
    /// Over TLS on TCP, reqwest 0.13 speaks HTTP/1.1 in every build and `h2` only with its
    /// `http2` feature.
    fn unspoken(offered: &[Vec<u8>], features: &[String]) -> Vec<String> {
        let http2 = features.iter().any(|feature| feature == "http2");
        offered
            .iter()
            .map(|protocol| String::from_utf8_lossy(protocol).into_owned())
            .filter(|protocol| !(protocol == "http/1.1" || (protocol == "h2" && http2)))
            .collect()
    }

    /// The features of reqwest in the workspace's `[workspace.dependencies]`, with `http2` when
    /// its default features are left on, which carry it. A member only adds to them, so they are
    /// the fewest any program of the workspace builds reqwest with. The manifest is the
    /// workspace's: a test run from the published package, which ships `src/` alone, finds none.
    fn workspace_reqwest_features() -> Vec<String> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.toml");
        let manifest: toml::Table = std::fs::read_to_string(&path)
            .expect("the workspace's manifest")
            .parse()
            .expect("TOML");
        let reqwest = &manifest["workspace"]["dependencies"]["reqwest"];
        let mut features: Vec<String> = reqwest
            .get("features")
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
            .map(|feature| feature.as_str().expect("a feature's name").to_string())
            .collect();
        if reqwest
            .get("default-features")
            .and_then(toml::Value::as_bool)
            != Some(false)
        {
            features.push("http2".to_string());
        }
        features
    }

    /// The configuration an HTTP client takes offers only what the workspace's reqwest speaks: a
    /// reqwest built without `http2` that was offered `h2` panicked in `opamp-fleetctl --cacert`
    /// (3e490ed10).
    #[test]
    fn the_https_configuration_offers_only_what_reqwest_speaks() {
        let key = rcgen::KeyPair::generate().expect("a key");
        let mut ca = rcgen::CertificateParams::new(Vec::<String>::new()).expect("params");
        ca.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        let tls = ClientTls {
            ca_pem: Some(ca.self_signed(&key).expect("a CA").pem().into_bytes()),
            identity: None,
            exempt: false,
        };
        let config = tls.https_config(None).expect("a config");
        assert!(!config.alpn_protocols.is_empty(), "it offers a protocol");
        let features = workspace_reqwest_features();
        let unspoken = unspoken(&config.alpn_protocols, &features);
        assert!(
            unspoken.is_empty(),
            "the HTTPS configuration offers {unspoken:?}, which reqwest with the workspace's \
             features {features:?} does not speak"
        );
    }

    /// The test above names `h2` offered to a reqwest without `http2`, and lets it pass with it.
    #[test]
    fn h2_is_unspoken_without_http2() {
        let offered = [b"h2".to_vec(), b"http/1.1".to_vec()];
        assert_eq!(unspoken(&offered, &["gzip".to_string()]), ["h2"]);
        assert!(unspoken(&offered, &["http2".to_string()]).is_empty());
    }

    #[test]
    fn unusable_tls_material_names_the_part() {
        let tls = ClientTls {
            ca_pem: Some(b"not pem".to_vec()),
            identity: None,
            exempt: false,
        };
        let error = tls.rustls_config().expect_err("no CA in it");
        assert_eq!(error.to_string(), "the CA");
        assert!(
            std::error::Error::source(&error).is_some(),
            "the PEM's error is the source"
        );
    }

    /// A self-signed ML-DSA-65 CA, PEM: an anchor of the kind that makes a client strict in a
    /// build with `post-quantum`.
    fn ml_dsa_ca_pem() -> String {
        use std::str::FromStr as _;

        use ml_dsa::signature::Keypair as _;
        use x509_cert::builder::profile::cabf::Root;
        use x509_cert::builder::{Builder as _, CertificateBuilder};
        use x509_cert::der::EncodePem as _;

        let key = ml_dsa::SigningKey::<ml_dsa::MlDsa65>::from_seed(&[7u8; 32].into());
        let subject =
            x509_cert::name::Name::from_str("CN=ML-DSA Server CA,O=Fleet,C=DE").expect("a name");
        let spki = x509_cert::spki::SubjectPublicKeyInfoOwned::from_key(&key.verifying_key())
            .expect("the public key");
        CertificateBuilder::new(
            Root::new(false, subject).expect("a profile"),
            x509_cert::serial_number::SerialNumber::new(&[1]).expect("a serial"),
            x509_cert::time::Validity::from_now(std::time::Duration::from_secs(3600))
                .expect("a validity"),
            spki,
        )
        .expect("a builder")
        .build::<_, ml_dsa::Signature<ml_dsa::MlDsa65>>(&key)
        .expect("a certificate")
        .to_pem(x509_cert::der::pem::LineEnding::LF)
        .expect("PEM")
    }

    /// Whether a client of `config` completes a TLS 1.3 handshake, in memory, with a server of
    /// this crate's provider presenting `chain` and `key` for `localhost`.
    fn completes(config: Arc<rustls::ClientConfig>, chain: &str, key: &rcgen::KeyPair) -> bool {
        use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer, ServerName};
        let server = crate::server_builder()
            .with_no_client_auth()
            .with_single_cert(
                certificates(chain.as_bytes()).expect("chain"),
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der())),
            )
            .expect("a server config");
        let name = ServerName::try_from("localhost").expect("a name");
        let mut client = rustls::ClientConnection::new(config, name).expect("a client");
        let mut server = rustls::ServerConnection::new(server.into()).expect("a server");
        // A TLS 1.3 handshake takes two flights each way; a few more rounds change nothing.
        for _ in 0..10 {
            let mut bytes = Vec::new();
            client.write_tls(&mut bytes).expect("write");
            server.read_tls(&mut bytes.as_slice()).expect("read");
            if server.process_new_packets().is_err() {
                return false;
            }
            let mut bytes = Vec::new();
            server.write_tls(&mut bytes).expect("write");
            client.read_tls(&mut bytes.as_slice()).expect("read");
            if client.process_new_packets().is_err() {
                return false;
            }
            if !client.is_handshaking() && !server.is_handshaking() {
                return true;
            }
        }
        false
    }

    /// A build without the feature trusts an ML-DSA anchor beside the classical CA as one more CA
    /// of the file: it offers no `0x0905`, and it accepts the classical chain. A build with the
    /// feature offers `0x0905` and refuses that chain (SEC-agent-plane-ml-dsa-chains §11), as
    /// `ml_dsa::available` answers. A client without the ML-DSA anchor accepts the classical chain
    /// in either build.
    /// Verifies: SEC-agent-plane-ml-dsa-chains, DEV-post-quantum-in-tls-pki
    #[test]
    fn an_ml_dsa_anchor_leaves_the_classical_chain_only_without_the_feature() {
        let ca_key = rcgen::KeyPair::generate().expect("a key");
        let mut ca = rcgen::CertificateParams::new(Vec::<String>::new()).expect("params");
        ca.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        ca.distinguished_name
            .push(rcgen::DnType::CommonName, "Classical Server CA");
        let ca_pem = ca.self_signed(&ca_key).expect("a CA").pem();
        let issuer = rcgen::Issuer::new(ca, ca_key);
        let leaf_key = rcgen::KeyPair::generate().expect("a key");
        let leaf = rcgen::CertificateParams::new(vec!["localhost".to_string()])
            .expect("params")
            .signed_by(&leaf_key, &issuer)
            .expect("a leaf")
            .pem();
        let strict = crate::ml_dsa::available();
        for (anchors, anchored) in [
            (format!("{ca_pem}{}", ml_dsa_ca_pem()), true),
            (ca_pem.clone(), false),
        ] {
            let config = ClientTls {
                ca_pem: Some(anchors.into_bytes()),
                identity: None,
                exempt: false,
            }
            .rustls_config()
            .expect("a config")
            .expect("built here");
            assert_eq!(
                config
                    .crypto_provider()
                    .signature_verification_algorithms
                    .mapping
                    .iter()
                    .any(|(scheme, _)| *scheme == rustls::SignatureScheme::ML_DSA_65),
                strict
            );
            assert_eq!(
                completes(config, &leaf, &leaf_key),
                !(strict && anchored),
                "the classical chain, anchored: {anchored}"
            );
        }
    }
}
