//! The listener and the connect every end of a connection shares, below any protocol, named by
//! nothing of any product that uses them (DEV-nine-crates-transport-apart §27, §29).
//!
//! - `loopback`, in every build, holds the rule that plaintext goes to the loopback IP literals
//!   `127.0.0.1` and `::1` alone. A build without a feature is this rule and has no dependency.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![forbid(unsafe_code)]

pub mod loopback;
