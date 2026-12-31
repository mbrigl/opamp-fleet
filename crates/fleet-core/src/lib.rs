//! What the Server and the Client implement identically that is this project's own rather than
//! OpAMP's (DEV-client-server-own-repositories): the `supervisor.*` attribute keys (`attributes`),
//! the version this build reports, when a certificate counts as ending and what a certificate is
//! called (OPS-operator-program-fleetctl), and the bootstrap
//! certificate's PKCS#12 file (SEC-enrolment-bootstrap-or-token), what a package signature and a
//! floor signature cover (PKG-signed-packages-and-delivery, PKG-versions-high-water-mark-floor),
//! the token buckets a sender is counted in (SEC-tls13-transports-bounded,
//! CLT-modes-and-gateway-bounds), and the link of an audit record's hash chain with the read once
//! more and the check of a torn end's repair that both verify commands share (`audit_chain`). What
//! a certificate request proves, the host a certificate names and the Gateways' revocation list
//! are `fleet-protocol`'s. It also holds what only the Client and the
//! operator tool share: the reading of a password file (`password`) and a bootstrap identity opened
//! from a PKCS#12 file (`identity`) (DEV-client-server-own-repositories §4). The protocol is in
//! `hivevm-opamp`, its drivers in `hivevm-opamp-connect`, the connections below it in
//! `hivevm-transport`, TLS in `hivevm-tls`, and keys, requests and certificates in `hivevm-pki`
//! (DEV-client-server-own-repositories).

#![forbid(unsafe_code)]

pub mod attributes;
pub mod audit_chain;
pub mod ending;
pub mod error;
pub mod identity;
pub mod naming;
pub mod package;
pub mod password;
#[cfg(feature = "pkcs11")]
pub mod pkcs11;
pub mod pkcs12;
pub mod rate;
pub mod version;
