//! The adapters of the storage ports on shared stores (SRV-ha-server-own-crate §2).

pub(crate) mod bridge;
pub mod postgres;
pub mod s3;
