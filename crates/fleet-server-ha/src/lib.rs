//! The Server on shared stores (SRV-ha-server-own-crate §2): the records in PostgreSQL, the lease
//! of an instance and what it takes up from the others, and the opening of the stores
//! [`fleet_server::program`] starts on.
//!
//! A library beside the program `server-ha`, so that the integration tests run instances in their
//! own process. No crate of this workspace depends on it (SRV-ha-server-own-crate §3).

#![forbid(unsafe_code)]

pub mod instance;
pub mod shared;
pub mod stores;
pub mod version;

#[cfg(test)]
mod fleet_tests;
