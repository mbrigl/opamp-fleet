//! Which CAs a client trusts, what it presents, and every HTTPS client built from that
//! (DEV-nine-crates-transport-apart §25). Behind the `client` feature.
//!
//! The application says *what* to connect with: the trust anchors and the identity as PEM, in a
//! [`ClientTls`]. This module builds the rustls configuration a WebSocket takes, and the HTTP
//! clients: TLS 1.3 alone, no redirect followed, bounded by their [`Timeouts`].

use std::sync::Arc;
use std::time::Duration;

use crate::{certificates, client_builder, private_key, Identity};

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

/// What every HTTPS client of a Client starts from: rustls, no redirect followed, no proxy, and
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
    /// In a build with `post-quantum`, a file that holds an ML-DSA-65 CA makes the client strict
    /// (SEC-agent-plane-ml-dsa-chains §11): it names the file's ML-DSA CAs in
    /// `certificate_authorities`, offers `0x0905` alone, and accepts only a chain that ends at one
    /// of them and is signed with ML-DSA-65 throughout. A file without one, and a default build,
    /// trust every CA of the file as before.
    pub ca_pem: Option<Vec<u8>>,
    /// The client certificate a server demanding mutual TLS asks for.
    pub identity: Option<Identity>,
    /// Whether this is the exempt form, which offers and accepts what a client without an ML-DSA
    /// anchor does, whatever `ca_pem` holds: the form of the Client's own telemetry and of a
    /// download from a third-party mirror (SEC-agent-plane-ml-dsa-chains §11), and of a
    /// connection to the Operator plane, which serves the classical chain alone
    /// (SEC-agent-plane-ml-dsa-chains §20).
    pub exempt: bool,
}

impl ClientTls {
    /// The rustls configuration for `wss://`, always built here — never the transport's default,
    /// which would take whatever provider the process happens to have, TLS 1.2 included
    /// (DEV-nine-crates-transport-apart). Nothing configured means the web roots and no client
    /// certificate. Always `Some`; the `Option` keeps the callers' shape.
    ///
    /// # Errors
    /// Returns an error naming the part — CA, certificate or key — that cannot be used.
    pub fn rustls_config(&self) -> Result<Option<Arc<rustls::ClientConfig>>, String> {
        Ok(Some(Arc::new(self.config(self.identity.as_ref())?)))
    }

    /// The configuration of [`ClientTls::rustls_config`], presenting `identity`.
    fn config(&self, identity: Option<&Identity>) -> Result<rustls::ClientConfig, String> {
        let builder = self.verifier()?;
        match identity {
            None => Ok(builder.with_no_client_auth()),
            Some(identity) => builder
                .with_client_auth_cert(
                    certificates(&identity.cert_pem)
                        .map_err(|e| format!("the client certificate: {e}"))?,
                    private_key(&identity.key_pem).map_err(|e| format!("the client key: {e}"))?,
                )
                .map_err(|e| format!("cannot present the client certificate: {e}")),
        }
    }

    /// The builder with the server's certificate verified as `ca_pem` decides.
    fn verifier(
        &self,
    ) -> Result<rustls::ConfigBuilder<rustls::ClientConfig, rustls::client::WantsClientCert>, String>
    {
        let builder = client_builder();
        let Some(pem) = &self.ca_pem else {
            // An identity does not imply a private CA: presenting a client certificate to a
            // server with a publicly trusted one is an ordinary deployment.
            return Ok(builder.with_root_certificates(rustls::RootCertStore {
                roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
            }));
        };
        let anchors = certificates(pem).map_err(|e| format!("the CA: {e}"))?;
        let mut roots = rustls::RootCertStore::empty();
        for anchor in &anchors {
            roots
                .add(anchor.clone())
                .map_err(|e| format!("the CA: cannot trust a certificate: {e}"))?;
        }
        #[cfg(feature = "post-quantum")]
        if !self.exempt {
            if let Some(verifier) =
                crate::ml_dsa::anchored_verifier(&anchors).map_err(|e| format!("the CA: {e}"))?
            {
                return Ok(builder
                    .dangerous()
                    .with_custom_certificate_verifier(verifier));
            }
        }
        Ok(builder.with_root_certificates(roots))
    }

    /// Applies `self` to an HTTP client, presenting `identity`.
    ///
    /// With a CA file, the client takes the rustls configuration of `wss://`, so the rule of an
    /// ML-DSA anchor holds for reqwest too. It offers HTTP/1.1 alone, as reqwest does in a build
    /// without its `http2` feature, the build of every released program. Without one,
    /// reqwest verifies against the platform's roots as before, which no ML-DSA anchor concerns
    /// (SEC-agent-plane-ml-dsa-chains §11).
    fn https(
        &self,
        builder: reqwest::ClientBuilder,
        identity: Option<&Identity>,
    ) -> Result<reqwest::ClientBuilder, String> {
        if self.ca_pem.is_some() {
            let mut config = self.config(identity)?;
            config.alpn_protocols = vec![b"http/1.1".to_vec()];
            return Ok(builder.tls_backend_preconfigured(config));
        }
        // The floor holds even should a process provider other than `crate::provider` be installed.
        let builder = builder.tls_version_min(reqwest::tls::Version::TLS_1_3);
        let Some(identity) = identity else {
            return Ok(builder);
        };
        // reqwest's rustls backend takes key and certificate as one PEM buffer, key first. The
        // buffer holds the key, so it is wiped on drop and sized up front: a reallocation would
        // free a copy of the key unwiped (DEV-nine-crates-transport-apart §4).
        let key = &identity.key_pem;
        let mut pem =
            zeroize::Zeroizing::new(Vec::with_capacity(key.len() + 1 + identity.cert_pem.len()));
        pem.extend_from_slice(key);
        if !pem.ends_with(b"\n") {
            pem.push(b'\n');
        }
        pem.extend_from_slice(&identity.cert_pem);
        let identity = reqwest::Identity::from_pem(&pem)
            .map_err(|e| format!("cannot present the client certificate: {e}"))?;
        Ok(builder.identity(identity))
    }

    /// Applies the trust anchors alone to an HTTP client: what a download from a host that is not
    /// the server needs, since an identity is for the server and not for whoever hosts a file.
    ///
    /// # Errors
    /// Returns an error when the CA cannot be parsed.
    pub fn trust(&self, builder: reqwest::ClientBuilder) -> Result<reqwest::ClientBuilder, String> {
        self.https(builder, None)
    }

    /// Applies the trust anchors and the identity to an HTTP client: what talking to the server
    /// over `https://` needs.
    ///
    /// # Errors
    /// Returns an error when the CA or the identity cannot be used.
    pub fn apply(&self, builder: reqwest::ClientBuilder) -> Result<reqwest::ClientBuilder, String> {
        self.https(builder, self.identity.as_ref())
    }

    /// The builder of an HTTPS client with this trust and identity, TLS 1.3 only, following no
    /// redirect, through no proxy, bounded by `timeouts`: for a caller that adds to it before it builds, such as
    /// default headers.
    ///
    /// # Errors
    /// Returns an error when the CA or the identity cannot be used.
    pub fn https_builder(&self, timeouts: Timeouts) -> Result<reqwest::ClientBuilder, String> {
        self.apply(base_builder(timeouts))
    }

    /// An HTTPS client with this trust and identity, TLS 1.3 only, following no redirect, through
    /// no proxy, bounded by `timeouts`: the way a Client builds every HTTPS client but the OpAMP plane's, which
    /// starts from the same builder.
    ///
    /// # Errors
    /// Returns an error when the CA or the identity cannot be used, or the client cannot be built.
    pub fn https_client(&self, timeouts: Timeouts) -> Result<reqwest::Client, String> {
        self.https_builder(timeouts)?
            .build()
            .map_err(|e| format!("cannot build the HTTPS client: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Verifies: DEV-nine-crates-transport-apart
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

    #[test]
    fn unusable_tls_material_names_the_part() {
        let tls = ClientTls {
            ca_pem: Some(b"not pem".to_vec()),
            identity: None,
            exempt: false,
        };
        let error = tls.rustls_config().expect_err("no CA in it");
        assert!(error.starts_with("the CA:"), "{error}");
    }
}
