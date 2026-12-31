//! What the Server and the Client implement identically that is this project's own rather than
//! OpAMP's (DEV-client-server-own-repositories): the version this build reports (`version`), when a
//! certificate counts as ending (`ending`), the token buckets a sender is counted in (`rate`)
//! (SEC-tls13-transports-bounded, CLT-modes-and-gateway-bounds), the link of an audit record's hash
//! chain with the read once more and the check of a torn end's repair that both verify commands
//! share (`audit_chain`), a library's error printed with its causes (`error`), and what the Server
//! and the operator tool do alike on a PKCS#11 token (`pkcs11`). It also holds what only the Client
//! and the operator tool share: the reading of a password file (`password`)
//! (DEV-client-server-own-repositories §4), and what both say of an archive they cannot open
//! (`archive`). The contract beside OpAMP is `fleet-protocol`'s. The protocol is in `hivevm-opamp`,
//! its drivers in `hivevm-opamp-connect`, the connections below it in `hivevm-transport`, TLS in
//! `hivevm-tls`, and keys, requests and certificates in `hivevm-pki`
//! (DEV-client-server-own-repositories).

#![forbid(unsafe_code)]

pub mod archive;
pub mod audit_chain;
pub mod ending;
pub mod error;
pub mod password;
#[cfg(feature = "pkcs11")]
pub mod pkcs11;
pub mod rate;
pub mod version;
