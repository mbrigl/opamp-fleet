//! What the Server and the Client implement identically that is this project's own rather than
//! OpAMP's (DEV-client-server-own-repositories): the version this build reports (`version`), when a
//! certificate counts as ending (`ending`), the link of an audit record's hash chain with the read
//! once more and the check of a torn end's repair that both verify commands share (`audit_chain`),
//! and a library's error printed with its causes (`error`). It also holds what only the Client and
//! the operator tool say of an archive they cannot open (`archive`). The contract beside OpAMP is
//! `fleet-protocol`'s. The protocol is in `hivevm-opamp`, its drivers in `hivevm-opamp-connect`,
//! the connections below it and the token buckets a sender is counted in in `hivevm-transport`, the
//! reading of a password file in `hivevm-nofollow`, TLS in `hivevm-tls`, and keys, requests,
//! certificates and a key on a PKCS#11 token in `hivevm-pki` (DEV-client-server-own-repositories).

#![forbid(unsafe_code)]

pub mod archive;
pub mod audit_chain;
pub mod ending;
pub mod error;
pub mod version;
