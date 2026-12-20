//! The adapters of the storage ports on shared stores (SRV-ha-server-own-crate §2).

pub mod postgres;
#[cfg(test)]
mod s3;
