//! The section of the Server's configuration that `listeners` reads
//! (SRV-configuration-toml-and-environment, SRV-groups-ranked-stores-behind-ports §1): the Operator
//! plane's TLS. [`crate::config`] composes it.

use std::path::PathBuf;

use serde::Deserialize;

/// The `[rest.tls]` section (SEC-tls13-transports-bounded): the certificate the Operator plane
/// serves in place of `[tls]`'s, typically from the operator's own PKI so that browsers trust it as
/// they are. Nothing else: the Operator plane asks for no client certificate, so a `client_ca_file`
/// here is refused.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RestTlsConfig {
    /// PEM certificate chain, the leaf first.
    pub cert_file: PathBuf,
    /// PEM private key of the leaf.
    pub key_file: PathBuf,
}
