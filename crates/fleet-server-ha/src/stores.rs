//! The adapters of the storage ports on shared stores (SRV-ha-server-own-crate §2).

pub mod postgres;
#[cfg(test)]
#[path = "stores/s3/wired.rs"]
mod s3;
