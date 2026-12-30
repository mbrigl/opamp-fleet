//! What the Server and the Client implement identically that is this project's own rather than
//! OpAMP's (DEV-client-server-own-repositories): the `supervisor.*` attribute keys (`attributes`),
//! the
//! version this build reports and its grammar, the platform vocabulary, when a certificate counts
//! as ending and what a certificate is called (OPS-operator-program-fleetctl), and the bootstrap
//! certificate's PKCS#12 file (SEC-enrolment-bootstrap-or-token), and the host a
//! certificate that names none is taken for (CLT-modes-and-gateway-bounds), and the proofs a
//! renewal and an enrolment request carry in their CSR (CLT-modes-and-gateway-bounds §18, §20 and
//! §21), what a package signature and a floor signature cover (PKG-signed-packages-and-delivery,
//! PKG-versions-high-water-mark-floor), the token buckets a sender is counted in
//! (SEC-tls13-transports-bounded, CLT-modes-and-gateway-bounds), where the Server serves
//! the Gateways' revocation list and the shape of its body (SEC-admission-bootstrap-ca-optional
//! §34), the URI that names a client certificate's host and its reading (`host`), and the link of
//! an audit record's hash chain with the read once more and the check of a torn end's repair that
//! both verify commands share (`audit_chain`). It also holds what only the Client and the
//! operator tool share: the reading of a password file (`password`) and a bootstrap identity opened
//! from a PKCS#12 file (`identity`) (DEV-client-server-own-repositories §4). The protocol is in
//! `hivevm-opamp`, its drivers in `hivevm-opamp-connect`, the connections below it in
//! `hivevm-transport`, TLS in `hivevm-tls`, and keys, requests and certificates in `hivevm-pki`
//! (DEV-client-server-own-repositories).

#![forbid(unsafe_code)]

pub mod attributes;
pub mod audit_chain;
pub mod bootstrap_proof;
pub mod csr;
pub mod ending;
pub mod error;
pub mod host;
pub mod identity;
pub mod naming;
pub mod package;
pub mod password;
#[cfg(feature = "pkcs11")]
pub mod pkcs11;
pub mod pkcs12;
pub mod platform;
pub mod rate;
pub mod renewal;
pub mod revocation_list;
pub mod version;
